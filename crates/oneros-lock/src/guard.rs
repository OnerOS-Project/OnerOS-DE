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
use nix::unistd::Pid;
use oneros_core::adjust::Adjust;
use oneros_ui::{Key, due, timeout};
use oneros_x11::app::held;
use oneros_x11::{Result, grab, lock_owner, read_key, set_class};
use x11rb::connection::Connection as _;
use x11rb::errors::ReplyError;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::wire::{Input, Wire};
use crate::{Role, leave};

const GROUND: u32 = 0x0018_1818;
/// An open menu holds the keyboard for a moment, and so does a shortcut.
const PATIENCE: Duration = Duration::from_secs(3);
const RETRY: Duration = Duration::from_millis(50);
/// A face that ends sooner counts as failed. After some of those in a row, the
/// next one waits for a key.
const HEALTHY: Duration = Duration::from_secs(10);
const PAUSE: Duration = Duration::from_millis(500);
const MOST_FAILURES: u32 = 5;
/// A nudge of the table does not end the screensaver.
const SLACK: i32 = 8;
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
    /// Where to go if it succeeds. Empty for staying.
    desktop: String,
}

struct Guard {
    conn: RustConnection,
    root: Window,
    cover: Window,
    preview: bool,
    session: Option<Pid>,
    /// The choice that came with the last password.
    desktop: String,
    /// Anyone may open it. Never set again once it is off.
    saver: bool,
    /// Where the pointer was when the screensaver started.
    pointer: (i16, i16),
    /// Someone has ended the screensaver.
    awake: bool,
    atom: Atom,
    /// For the keys of volume and lights.
    adjust: Atom,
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
        oneros_core::note!("oneros-lock: {error}");
    }
}

/// Marks a window of ours as one that holds the screen locked.
fn mark(conn: &RustConnection, cover: Window, atom: Atom) -> Result<()> {
    let kind = AtomEnum::CARDINAL;
    conn.change_property32(PropMode::REPLACE, cover, atom, kind, &[1])?;
    conn.flush()?;
    Ok(())
}

/// Another one covers the screen. Make sure that it is locked. Returns whether
/// it is; the other one may also have ended just now.
fn hand_over(conn: &RustConnection, atom: Atom) -> Result<bool> {
    let owner = conn.get_selection_owner(atom)?.reply()?.owner;
    let message = ClientMessageEvent::new(32, owner, atom, [0; 5]);
    conn.send_event(false, owner, EventMask::NO_EVENT, message)?;
    let started = Instant::now();
    while started.elapsed() < PATIENCE {
        let marked = conn.get_property(false, owner, atom, AtomEnum::CARDINAL, 0, 1)?;
        match marked.reply() {
            Ok(marked) if marked.value_len > 0 => return Ok(true),
            Ok(_) => {}
            Err(ReplyError::X11Error(_)) => return Ok(false),
            Err(error) => return Err(error.into()),
        }
        std::thread::sleep(RETRY);
    }
    Err("the screensaver does not lock; the screen is NOT locked".into())
}

/// For whoever started us and waits.
fn report(tell: bool) {
    if tell {
        let mut output = std::io::stdout();
        if let Err(error) = writeln!(output, "locked").and_then(|()| output.flush()) {
            oneros_core::note!("oneros-lock: cannot tell that the screen is locked: {error}");
        }
    }
}

pub fn run(role: Role, tell: bool) -> Result<()> {
    let Role {
        preview,
        saver,
        session,
    } = role;
    if !preview
        && !saver
        && let Some(problem) = oneros_core::lock::missing_service()
    {
        return Err(problem.into());
    }
    let (conn, number) = x11rb::connect(None)?;
    let atom = conn.intern_atom(false, b"_ONEROS_LOCK")?.reply()?.atom;
    let adjust = conn.intern_atom(false, b"_ONEROS_ADJUST")?.reply()?.atom;
    let taken = || -> Result<bool> {
        if !lock_owner(&conn, None)? {
            return Ok(false);
        }
        if saver {
            return Ok(true);
        }
        let locked = hand_over(&conn, atom)?;
        if locked {
            report(tell);
        }
        Ok(locked)
    };
    if taken()? {
        return Ok(());
    }
    let screen = &conn.setup().roots[number];
    let (root, size) = (
        screen.root,
        (screen.width_in_pixels, screen.height_in_pixels),
    );
    let events = EventMask::KEY_PRESS
        | EventMask::BUTTON_PRESS
        | EventMask::BUTTON_RELEASE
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
        // Another one was faster, and holds the keyboard.
        if taken()? {
            return Ok(());
        }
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
    if !saver {
        // The cover is there once the server has answered.
        mark(&conn, cover, atom)?;
        conn.get_input_focus()?.reply()?;
        report(tell);
    }
    let pointer = conn.query_pointer(root)?.reply()?;
    let mut guard = Guard {
        conn,
        root,
        cover,
        preview,
        session,
        desktop: String::new(),
        saver,
        pointer: (pointer.root_x, pointer.root_y),
        awake: false,
        atom,
        adjust,
        face: None,
        check: None,
        failures: 0,
        caps: false,
        restart: Some(started),
        give_up: None,
    };
    let result = guard.watch();
    if result.is_ok() {
        guard.leave();
    }
    if let Some(face) = guard.face.take() {
        end(face.child);
    }
    result
}

impl Guard {
    /// Go to the chosen desktop, if there is one. The cover is still there.
    /// If that fails, this session stays.
    fn leave(&self) {
        let desktop = &self.desktop;
        if desktop.is_empty() || self.awake {
            return;
        }
        let Some(session) = self.session.filter(|_| !self.preview) else {
            oneros_core::note!("oneros-lock: a preview does not change to {desktop}");
            return;
        };
        if let Err(error) = leave::change_to(desktop, session) {
            oneros_core::note!("oneros-lock: cannot change to {desktop}: {error}");
        }
    }

    /// Returns when the screen may be opened. The connection to the X server is
    /// the only thing whose failure ends this otherwise.
    fn watch(&mut self) -> Result<()> {
        loop {
            while let Some(event) = self.conn.poll_for_event()? {
                self.handle(&event)?;
            }
            if self.awake {
                return Ok(());
            }
            if due(&mut self.restart)
                && let Err(error) = self.start_face()
            {
                oneros_core::note!("oneros-lock: {error}");
                self.failed();
            }
            if due(&mut self.give_up)
                && let Some(check) = self.check.take()
            {
                oneros_core::note!("oneros-lock: the check takes too long");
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

    /// Whether this ends the screensaver.
    fn wakes(&self, event: &Event) -> bool {
        match event {
            Event::KeyPress(_) | Event::ButtonPress(_) => true,
            Event::MotionNotify(e) => {
                let far = |a: i16, b: i16| (i32::from(a) - i32::from(b)).abs() > SLACK;
                far(e.root_x, self.pointer.0) || far(e.root_y, self.pointer.1)
            }
            _ => false,
        }
    }

    fn handle(&mut self, event: &Event) -> Result<()> {
        if self.saver {
            match event {
                // Any program may ask for this; it only makes us stricter.
                Event::ClientMessage(e) if e.type_ == self.atom => {
                    (self.saver, self.awake) = (false, false);
                    mark(&self.conn, self.cover, self.atom)?;
                }
                Event::ConfigureNotify(_) | Event::VisibilityNotify(_) => {}
                event => {
                    self.awake |= self.wakes(event);
                    return Ok(());
                }
            }
        }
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
                let key = read_key(&self.conn, e)?;
                if let Some(Key::Adjust(adjust)) = key {
                    return self.adjust(adjust);
                }
                if let Some(key) = key {
                    self.tell(Input::Key(key, held(e.state)));
                }
            }
            Event::ButtonPress(e) if e.detail == 1 => {
                self.tell(Input::Click(e.root_x, e.root_y, held(e.state)));
            }
            Event::ButtonPress(e) if e.detail == 3 => {
                self.tell(Input::Menu(e.root_x, e.root_y));
            }
            Event::ButtonRelease(e) if e.detail == 1 => self.tell(Input::Release),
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

    /// The window manager does not get the keys now, so we tell the panel in its
    /// place. It changes the volume or the light, and shows nothing.
    fn adjust(&self, adjust: Adjust) -> Result<()> {
        let data = [adjust.number(), 0, 0, 0, 0];
        let message = ClientMessageEvent::new(32, self.root, self.adjust, data);
        let mask = EventMask::STRUCTURE_NOTIFY;
        self.conn.send_event(false, self.root, mask, message)?;
        Ok(())
    }

    fn raise(&self) -> Result<()> {
        let front = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
        self.conn.configure_window(self.cover, &front)?;
        Ok(())
    }

    fn start_face(&mut self) -> Result<()> {
        let (ours, theirs) = UnixStream::pair()?;
        let mut command = role(self.preview, &["face", &self.cover.to_string()]);
        if self.saver {
            command.arg("--saver");
        }
        if let Some(session) = self.session {
            command.args(["--session", &session.to_string()]);
        }
        let child = command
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
            oneros_core::note!("oneros-lock: the face keeps failing; the next key starts it again");
        } else {
            oneros_core::note!("oneros-lock: the face ended; starting it again");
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
                    if let Some(desktop) = line.strip_prefix("desktop ") {
                        desktop.clone_into(&mut self.desktop);
                    } else if let Some(password) = line.strip_prefix("check ") {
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
        let desktop = self.desktop.clone();
        let child = started.and_then(|mut child| {
            let input = child.stdin.take();
            let output = child.stdout.take();
            let (Some(mut input), Some(output)) = (input, output) else {
                return Err(ErrorKind::BrokenPipe.into());
            };
            // Shorter than what a pipe holds, so this cannot block.
            input.write_all(password.as_bytes())?;
            Ok(Check {
                child,
                output,
                desktop,
            })
        });
        match child {
            Ok(check) => {
                self.check = Some(check);
                self.give_up = Some(Instant::now() + LONGEST_CHECK);
            }
            Err(error) => {
                oneros_core::note!("oneros-lock: cannot check the password: {error}");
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
        // What came later belongs to no right password.
        self.desktop = check.desktop;
        if !right {
            self.tell(Input::Refused);
        }
        right
    }
}
