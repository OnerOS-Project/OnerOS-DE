//! Draws the lock screen inside the window of the guard. The guard sends all
//! input, so this process holds nothing whose loss would open the screen.

use std::os::fd::{AsFd as _, FromRawFd as _, OwnedFd};
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use chrono::{Local, Timelike as _};
use nix::errno::Errno;
use nix::poll::{PollFd, PollFlags, poll};
use nix::unistd::{Uid, User};
use oneros_core::appearance::Saver;
use oneros_core::{lock, settings};
use oneros_draw::Fonts;
use oneros_ui::clock::{MinuteTimer, day_month, weekday_name};
use oneros_ui::{Clip, Look, Place, due, timeout};
use oneros_x11::clipboard::Clipboard;
use oneros_x11::{
    Area, Result, Wallpaper, WallpaperAtoms, create_window, next_event, place, read_layouts,
    set_layout, upload,
};
use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use zeroize::Zeroize as _;

use crate::view::{Deed, Facts, Layout, Request, View};
use crate::wire::{Input, Wire};
use crate::{Role, leave};

/// Without input, the password goes away, and later the light.
const REST: Duration = Duration::from_secs(60);
/// Lets another user log in with LightDM.
const SWITCHER: &str = "dm-tool";

fn user_name() -> String {
    let Ok(Some(user)) = User::from_uid(Uid::current()) else {
        return "Użytkownik".to_owned();
    };
    // The full name is the first part, if there is one.
    let about = user.gecos.to_string_lossy();
    let full = about.split(',').next().unwrap_or("").trim();
    if full.is_empty() {
        user.name
    } else {
        full.to_owned()
    }
}

fn installed(program: &str) -> bool {
    let paths = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&paths).any(|path| path.join(program).is_file())
}

fn deeds(preview: bool) -> Vec<Deed> {
    let can = |deed: &Deed| {
        preview
            || match deed {
                Deed::Sleep | Deed::Off => installed("systemctl"),
                Deed::SwitchUser => {
                    installed(SWITCHER) && std::env::var_os("XDG_SEAT_PATH").is_some()
                }
            }
    };
    Deed::ALL.into_iter().filter(can).collect()
}

fn carry_out(deed: Deed) {
    let (program, word) = match deed {
        Deed::Sleep => ("systemctl", "suspend"),
        Deed::Off => ("systemctl", "poweroff"),
        Deed::SwitchUser => (SWITCHER, "switch-to-greeter"),
    };
    let mut command = Command::new(program);
    command.arg(word).stdin(Stdio::null()).stdout(Stdio::null());
    // It may take long, and the clock goes on meanwhile.
    std::thread::spawn(move || match command.status() {
        Ok(status) if status.success() => {}
        Ok(status) => oneros_core::note!("oneros-lock: {program} {word}: {status}"),
        Err(error) => oneros_core::note!("oneros-lock: {program}: {error}"),
    });
}

/// A program made for XScreenSaver, in a window of its own above ours. Input
/// still goes to the guard only.
struct Program {
    child: Child,
    window: Window,
}

struct Face {
    conn: RustConnection,
    root: Window,
    window: Window,
    gc: Gcontext,
    size: (u32, u32),
    fonts: Fonts,
    view: View,
    wire: Wire,
    stage: Place,
    program: Option<Program>,
    clipboard: Clipboard,
}

/// The first monitor, or everything.
fn stage(conn: &RustConnection, root: Window, size: (u32, u32)) -> Place {
    let whole = Place::new(0.0, 0.0, size.0 as f32, size.1 as f32);
    let monitors = conn.randr_get_monitors(root, true).ok();
    let Some(monitors) = monitors.and_then(|request| request.reply().ok()) else {
        return whole;
    };
    let primary = monitors.monitors.iter().find(|m| m.primary);
    primary
        .or(monitors.monitors.first())
        .map_or(whole, |monitor| {
            let (x, y) = (f32::from(monitor.x), f32::from(monitor.y));
            Place::new(x, y, f32::from(monitor.width), f32::from(monitor.height))
        })
}

fn view(
    conn: &RustConnection,
    root: Window,
    size: (u32, u32),
    mut facts: Facts,
) -> Result<(View, Place)> {
    let atoms = WallpaperAtoms::new(conn)?.reply()?;
    let wallpaper = Wallpaper::read(conn, root, &atoms)?;
    let area = Area {
        x: 0,
        y: 0,
        width: size.0,
        height: size.1,
    };
    let backdrop = match wallpaper {
        Some(wallpaper) => wallpaper.below(conn, size, area)?,
        None => None,
    };
    let least = backdrop.as_ref().map(|backdrop| backdrop.least_opacity);
    let settings = settings::appearance("oneros-lock", None);
    facts.saver = settings.saver;
    if !settings.lock_desktops {
        facts.desktops.clear();
    }
    let look = Look::new(&settings, least);
    let stage = stage(conn, root, size);
    let view = View::new(settings.scale(), size, stage, look, backdrop, facts);
    Ok((view.ok_or("invalid screen size")?, stage))
}

pub fn run(cover: Window, role: Role) -> Result<()> {
    let Role { preview, saver, .. } = role;
    let leaves = preview || (role.session.is_some() && installed(leave::PROGRAM));
    // SAFETY: the guard starts us with one end of a socket pair as the standard
    // input, and nothing else in this process uses that.
    let stream = UnixStream::from(unsafe { OwnedFd::from_raw_fd(0) });
    let wire = Wire::new(stream)?;
    let (conn, number) = x11rb::connect(None)?;
    let root = conn.setup().roots[number].root;
    let geometry = conn.get_geometry(cover)?.reply()?;
    let size = (geometry.width.into(), geometry.height.into());
    let (layouts, layout) = read_layouts(&conn, root)?;
    // From a third layout, back to one that we can read.
    set_layout(&conn, layout)?;
    let facts = Facts {
        user: user_name(),
        deeds: deeds(preview),
        layouts: layouts
            .into_iter()
            .map(|(short, name)| Layout { short, name })
            .collect(),
        desktops: if leaves { lock::sessions() } else { Vec::new() },
        preview,
        saver: Saver::Clock,
    };
    let (mut view, stage) = view(&conn, root, size, facts)?;
    if saver {
        view.sleep();
    }
    view.layout = layout;

    let window = create_window(&conn, cover, "oneros-lock", EventMask::EXPOSURE, true)?;
    let area = Area {
        x: 0,
        y: 0,
        width: size.0,
        height: size.1,
    };
    place(&conn, window, area)?;
    let resized = ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY);
    conn.change_window_attributes(cover, &resized)?;
    let gc = conn.generate_id()?;
    conn.create_gc(gc, window, &CreateGCAux::new())?;
    let mut face = Face {
        clipboard: Clipboard::new(&conn, window)?,
        conn,
        root,
        window,
        gc,
        size,
        fonts: Fonts::default(),
        view,
        wire,
        stage,
        program: None,
    };
    let result = face.watch();
    face.end_program();
    result
}

impl Face {
    /// Programs run only while the screensaver is seen.
    fn match_program(&mut self) -> Result<()> {
        if !self.view.sleeps() {
            self.end_program();
        } else if self.program.is_none() && self.view.saver() == Saver::Programs {
            let savers = lock::savers();
            // Another one each time; the time is random enough for that.
            let time = Local::now().timestamp_subsec_micros() as usize;
            let Some(path) = savers.get(time % savers.len().max(1)) else {
                return Ok(());
            };
            let window = self.conn.generate_id()?;
            let Place { x, y, w, h } = self.stage;
            let black = CreateWindowAux::new().background_pixel(0);
            let (depth, kind) = (x11rb::COPY_DEPTH_FROM_PARENT, WindowClass::INPUT_OUTPUT);
            let (x, y, w, h) = (x as i16, y as i16, w as u16, h as u16);
            self.conn
                .create_window(depth, window, self.window, x, y, w, h, 0, kind, 0, &black)?;
            self.conn.map_window(window)?;
            // The program looks for it right away.
            self.conn.get_input_focus()?.reply()?;
            let child = Command::new(path)
                .arg("-root")
                .env("XSCREENSAVER_WINDOW", format!("{window:#x}"))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .spawn();
            match child {
                Ok(child) => self.program = Some(Program { child, window }),
                Err(error) => {
                    oneros_core::note!("oneros-lock: {}: {error}", path.display());
                    self.conn.destroy_window(window)?;
                }
            }
        }
        Ok(())
    }

    fn end_program(&mut self) {
        let Some(mut program) = self.program.take() else {
            return;
        };
        // It may have ended already.
        program.child.kill().ok();
        if let Err(error) = program.child.wait() {
            oneros_core::note!("oneros-lock: {error}");
        }
        // If the connection is gone, so is the window.
        self.conn.destroy_window(program.window).ok();
    }

    fn tick(&mut self, timer: &MinuteTimer) -> Result<()> {
        let clock = timer.next()?;
        let now = Local::now();
        let today = now.date_naive();
        let date = format!("{}, {}", weekday_name(today), day_month(today));
        let minute = now.hour() * 60 + now.minute();
        self.view.set_time(clock.time, date, minute);
        Ok(())
    }

    fn watch(&mut self) -> Result<()> {
        let timer = MinuteTimer::new()?;
        self.tick(&timer)?;
        let mut changed = true;
        let mut shown = false;
        let mut rest = Some(Instant::now() + REST);
        let mut waiting = None;
        loop {
            while let Some(event) = next_event(&self.conn, &mut waiting)? {
                match event {
                    Event::Expose(e) => {
                        let area = Area {
                            x: e.x.into(),
                            y: e.y.into(),
                            width: e.width.into(),
                            height: e.height.into(),
                        };
                        upload(&self.conn, self.window, self.gc, self.view.picture(), area)?;
                    }
                    Event::SelectionNotify(e) => {
                        if let Some(clip) = self.clipboard.answered(&self.conn, &e)? {
                            changed |= self.paste(clip);
                        }
                    }
                    Event::ConfigureNotify(e) => {
                        // The guard starts us again, with the new size.
                        if (u32::from(e.width), u32::from(e.height)) != self.size {
                            return Ok(());
                        }
                    }
                    _ => {}
                }
            }
            if due(&mut rest) && self.view.rest() {
                changed = true;
                rest = Some(Instant::now() + REST);
            }
            changed |= self.view.hold();
            if std::mem::take(&mut changed) {
                self.show()?;
                if !shown {
                    self.conn.map_window(self.window)?;
                    shown = true;
                }
                self.match_program()?;
            }
            self.conn.flush()?;
            // Sending can also have received events. They wait in the connection,
            // where `poll` does not see them.
            waiting = self.conn.poll_for_event()?;
            if waiting.is_some() {
                continue;
            }
            let mut sources = [
                PollFd::new(self.conn.stream().as_fd(), PollFlags::POLLIN),
                PollFd::new(self.wire.stream().as_fd(), PollFlags::POLLIN),
                PollFd::new(timer.as_fd(), PollFlags::POLLIN),
            ];
            match poll(&mut sources, timeout([rest, self.view.deadline()])) {
                Ok(_) | Err(Errno::EINTR) => {}
                Err(error) => return Err(error.into()),
            }
            let [_, wire, clock] = sources.map(|source| source.any() == Some(true));
            if clock {
                self.tick(&timer)?;
                changed = true;
            }
            if wire {
                // The guard has unlocked, or is gone.
                let Ok(lines) = self.wire.receive() else {
                    return Ok(());
                };
                for line in lines {
                    if let Some(input) = Input::read(&line) {
                        changed |= self.take(input)?;
                    }
                }
                rest = Some(Instant::now() + REST);
            }
        }
    }

    /// Returns whether to draw.
    fn take(&mut self, input: Input) -> Result<bool> {
        let request = match input {
            Input::Key(key, held) => {
                // A shortcut may have switched it.
                let layout = read_layouts(&self.conn, self.root)?.1;
                let switched = std::mem::replace(&mut self.view.layout, layout) != layout;
                let request = self.view.key(key, held);
                if switched {
                    self.view.refresh();
                }
                request
            }
            Input::Click(x, y, held) => self.view.click(x, y, held),
            Input::Menu(x, y) => self.view.menu(x, y),
            Input::Release => {
                self.view.release();
                None
            }
            Input::Move(x, y) => return Ok(self.view.point(x, y)),
            Input::Caps(on) => {
                self.view.caps = on;
                Some(Request::Redraw)
            }
            Input::Refused => {
                self.view.refuse();
                Some(Request::Redraw)
            }
        };
        match request {
            None => return Ok(false),
            Some(Request::Redraw) => {}
            Some(Request::Check) => {
                let sent = self
                    .wire
                    .send_password(self.view.password(), self.view.desktop());
                sent.map_err(|_| "the guard does not listen")?;
            }
            Some(Request::Layout(at)) => {
                set_layout(&self.conn, at)?;
                self.view.layout = read_layouts(&self.conn, self.root)?.1;
            }
            Some(Request::Do(deed)) => carry_out(deed),
            Some(Request::Paste) => {
                if let Some(clip) = self.clipboard.ask(&self.conn)? {
                    self.paste(clip);
                }
            }
        }
        Ok(true)
    }

    /// Returns whether to draw.
    fn paste(&mut self, clip: Clip) -> bool {
        let Clip::Text(mut text) = clip else {
            return false;
        };
        let pasted = self.view.paste(&text);
        text.zeroize();
        pasted
    }

    fn show(&mut self) -> Result<()> {
        let Place { x, y, w, h } = self.view.draw(&mut self.fonts);
        let area = Area {
            x: x.floor() as i32,
            y: y.floor() as i32,
            width: w.ceil() as u32 + 1,
            height: h.ceil() as u32 + 1,
        };
        upload(&self.conn, self.window, self.gc, self.view.picture(), area)
    }
}
