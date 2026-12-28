//! Covers the screen, holds the keyboard and pointer, and lets go only after a
//! check has succeeded. It knows no fonts, pictures or settings, so that as
//! little as possible can make it fail: when it ends, the screen is open.

use std::io::{ErrorKind, Read as _, Write as _};
use std::os::fd::{AsFd as _, OwnedFd};
use std::os::unix::net::UnixStream;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use nix::errno::Errno;
use nix::poll::{PollFd, PollFlags, poll};
use oneros_ui::{due, timeout};
use oneros_x11::{Result, grab, lock_owner, read_key, set_class};
use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

use crate::wire::{Input, Wire};

const GROUND: u32 = 0x0018_1818;
/// An open menu holds the keyboard for a moment, and so does a shortcut.
const PATIENCE: Duration = Duration::from_secs(3);
const RETRY: Duration = Duration::from_millis(50);
/// A face that ends sooner counts as failed. After some of those in a row, the
/// next one waits for a key.
const HEALTHY: Duration = Duration::from_secs(10);
const PAUSE: Duration = Duration::from_millis(500);
const MOST_FAILURES: u32 = 5;
const LONGEST_CHECK: Duration = Duration::from_secs(60);

struct Face {
    child: Child,
    wire: Wire,
    since: Instant,
}

struct Check {
    child: Child,
    /// Ends when the process does.
    output: ChildStdout,
}

struct Guard {
    conn: RustConnection,
    root: Window,
    cover: Window,
    preview: bool,
    face: Option<Face>,
    check: Option<Check>,
    failures: u32,
    caps: bool,
    /// Start the face again.
    restart: Option<Instant>,
    /// Give up on a check.
    give_up: Option<Instant>,
}

/// This program in another role.
fn role(preview: bool, words: &[&str]) -> Command {
    // Still right after the file has been replaced by an update.
    let mut command = Command::new("/proc/self/exe");
    command.args(words);
    if preview {
        command.arg("--preview");
    }
    command
}

fn end(mut child: Child) {
    // It may have ended already.
    child.kill().ok();
    if let Err(error) = child.wait() {
        eprintln!("oneros-lock: {error}");
    }
}

pub fn run(preview: bool) -> Result<()> {
    if !preview && let Some(problem) = oneros_core::lock::missing_service() {
        return Err(problem.into());
    }
    let (conn, number) = x11rb::connect(None)?;
    if lock_owner(&conn, None)? {
        eprintln!("oneros-lock: the screen is locked already");
        return Ok(());
    }
    let screen = &conn.setup().roots[number];
    let (root, size) = (
        screen.root,
        (screen.width_in_pixels, screen.height_in_pixels),
    );
    let events = EventMask::KEY_PRESS
        | EventMask::BUTTON_PRESS
        | EventMask::POINTER_MOTION
        | EventMask::VISIBILITY_CHANGE;
    let cover = conn.generate_id()?;
    let aux = CreateWindowAux::new()
        .event_mask(events)
        .background_pixel(GROUND)
        .override_redirect(1);
    let (depth, kind) = (x11rb::COPY_DEPTH_FROM_PARENT, WindowClass::INPUT_OUTPUT);
    conn.create_window(depth, cover, root, 0, 0, size.0, size.1, 0, kind, 0, &aux)?;
    set_class(&conn, cover, "oneros-lock")?;
    let watch = ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY);
    conn.change_window_attributes(root, &watch)?;
    let front = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
    conn.map_window(cover)?;
    conn.configure_window(cover, &front)?;

    let started = Instant::now();
    while !grab(&conn, cover, false)? {
        if started.elapsed() > PATIENCE {
            // The cover goes with the connection.
            return Err("another program holds the keyboard; the screen is NOT locked".into());
        }
        std::thread::sleep(RETRY);
    }
    // Tells the shell, and vanishes with us.
    if !lock_owner(&conn, Some(cover))? {
        return Err("another program locks the screen".into());
    }
    let mut guard = Guard {
        conn,
        root,
        cover,
        preview,
        face: None,
        check: None,
        failures: 0,
        caps: false,
        restart: Some(started),
        give_up: None,
    };
    let result = guard.watch();
    if let Some(face) = guard.face.take() {
        end(face.child);
    }
    result
}

impl Guard {
    /// Returns when the screen may be opened. The connection to the X server is
    /// the only thing whose failure ends this otherwise.
    fn watch(&mut self) -> Result<()> {
        loop {
            while let Some(event) = self.conn.poll_for_event()? {
                self.handle(&event)?;
            }
            if due(&mut self.restart)
                && let Err(error) = self.start_face()
            {
                eprintln!("oneros-lock: {error}");
                self.failed();
            }
            if due(&mut self.give_up)
                && let Some(check) = self.check.take()
            {
                eprintln!("oneros-lock: the check takes too long");
                end(check.child);
                self.tell(Input::Refused);
            }
            self.conn.flush()?;
            // Sending can also have received events. They wait in the connection,
            // where `poll` does not see them.
            if let Some(event) = self.conn.poll_for_event()? {
                self.handle(&event)?;
                continue;
            }
            let mut sources = vec![PollFd::new(self.conn.stream().as_fd(), PollFlags::POLLIN)];
            let face = self.face.as_ref().map(|face| {
                sources.push(PollFd::new(face.wire.stream().as_fd(), PollFlags::POLLIN));
                sources.len() - 1
            });
            let check = self.check.as_ref().map(|check| {
                sources.push(PollFd::new(check.output.as_fd(), PollFlags::POLLIN));
                sources.len() - 1
            });
            match poll(&mut sources, timeout([self.restart, self.give_up])) {
                Ok(_) | Err(Errno::EINTR) => {}
                Err(error) => return Err(error.into()),
            }
            let ready = |at: Option<usize>| at.is_some_and(|at| sources[at].any() == Some(true));
            let (face, check) = (ready(face), ready(check));
            if check && self.finish_check() {
                return Ok(());
            }
            if face {
                self.listen();
            }
        }
    }

    fn handle(&mut self, event: &Event) -> Result<()> {
        match event {
            Event::KeyPress(e) => {
                // Typing also brings back a face that keeps failing.
                if self.face.is_none() && self.restart.is_none() {
                    self.restart = Some(Instant::now());
                }
                let caps = u16::from(e.state) & u16::from(ModMask::LOCK) != 0;
                if std::mem::replace(&mut self.caps, caps) != caps {
                    self.tell(Input::Caps(caps));
                }
                if let Some(key) = read_key(&self.conn, e)? {
                    self.tell(Input::Key(key));
                }
            }
            Event::ButtonPress(e) if e.detail == 1 => {
                self.tell(Input::Click(e.root_x, e.root_y));
            }
            Event::MotionNotify(e) => self.tell(Input::Move(e.root_x, e.root_y)),
            Event::VisibilityNotify(e) if e.state != Visibility::UNOBSCURED => self.raise()?,
            Event::ConfigureNotify(e) if e.window == self.root => {
                let size = ConfigureWindowAux::new()
                    .width(u32::from(e.width))
                    .height(u32::from(e.height));
                self.conn.configure_window(self.cover, &size)?;
                self.raise()?;
            }
            _ => {}
        }
        Ok(())
    }

    fn raise(&self) -> Result<()> {
        let front = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
        self.conn.configure_window(self.cover, &front)?;
        Ok(())
    }

    fn start_face(&mut self) -> Result<()> {
        let (ours, theirs) = UnixStream::pair()?;
        let child = role(self.preview, &["face", &self.cover.to_string()])
            .stdin(Stdio::from(OwnedFd::from(theirs)))
            .stdout(Stdio::null())
            .spawn()?;
        self.face = Some(Face {
            child,
            wire: Wire::new(ours)?,
            since: Instant::now(),
        });
        if self.caps {
            self.tell(Input::Caps(true));
        }
        Ok(())
    }

    /// The face did not start, or ended. The cover stays.
    fn failed(&mut self) {
        let lived = self.face.as_ref().map(|face| face.since.elapsed());
        if let Some(face) = self.face.take() {
            end(face.child);
        }
        if lived.is_some_and(|lived| lived > HEALTHY) {
            self.failures = 0;
        }
        self.failures += 1;
        if self.failures > MOST_FAILURES {
            eprintln!("oneros-lock: the face keeps failing; the next key starts it again");
        } else {
            eprintln!("oneros-lock: the face ended; starting it again");
            self.restart = Some(Instant::now() + PAUSE);
        }
    }

    fn tell(&mut self, input: Input) {
        if let Some(face) = &mut self.face
            && face.wire.send(input).is_err()
        {
            self.failed();
        }
    }

    fn listen(&mut self) {
        let Some(face) = &mut self.face else {
            return;
        };
        match face.wire.receive() {
            Ok(lines) => {
                for line in lines {
                    if let Some(password) = line.strip_prefix("check ") {
                        self.start_check(password);
                    }
                }
            }
            Err(_) => self.failed(),
        }
    }

    fn start_check(&mut self, password: &str) {
        // One after the other.
        if self.check.is_some() {
            return;
        }
        let started = role(self.preview, &["check"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn();
        let child = started.and_then(|mut child| {
            let input = child.stdin.take();
            let output = child.stdout.take();
            let (Some(mut input), Some(output)) = (input, output) else {
                return Err(ErrorKind::BrokenPipe.into());
            };
            // Shorter than what a pipe holds, so this cannot block.
            input.write_all(password.as_bytes())?;
            Ok(Check { child, output })
        });
        match child {
            Ok(check) => {
                self.check = Some(check);
                self.give_up = Some(Instant::now() + LONGEST_CHECK);
            }
            Err(error) => {
                eprintln!("oneros-lock: cannot check the password: {error}");
                self.tell(Input::Refused);
            }
        }
    }

    /// The check has ended, or wrote something. Returns whether to unlock.
    fn finish_check(&mut self) -> bool {
        let Some(mut check) = self.check.take() else {
            return false;
        };
        // What a module writes does not count; only the end does.
        let mut ignored = [0; 256];
        if matches!(check.output.read(&mut ignored), Ok(1..)) {
            self.check = Some(check);
            return false;
        }
        self.give_up = None;
        // Everything but success is a refusal, also a crash.
        let right = check.child.wait().is_ok_and(|status| status.success());
        if !right {
            self.tell(Input::Refused);
        }
        right
    }
}
