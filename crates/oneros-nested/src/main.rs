//! Lets a nested session take over the screen of the desktop around it. Only
//! for development; it is no part of a real session.
//!
//! ```text
//! oneros-nested NAME DISPLAY AUTHORITY
//! ```
//!
//! NAME is the instance name of the window with the nested session. It runs on
//! the outer desktop, holds its keyboard while the window fills the screen, and
//! passes every key on. The outer window manager then sees none of them.
//! Ctrl+Alt+Shift+F11 always leads back, even when the nested desktop hangs.
//! See `OnerOS-DE-docs/docs/DEVELOPMENT.md`.

use std::os::fd::AsFd as _;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use nix::errno::Errno;
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use oneros_x11::{Result, read32};
use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::protocol::Event;
use x11rb::protocol::xproto::*;
use x11rb::protocol::xtest::{self, ConnectionExt as _};
use x11rb::rust_connection::{DefaultStream, RustConnection};
use x11rb::wrapper::ConnectionExt as _;

/// F11, which leads back together with Control, Alt and Shift.
const BACK: u32 = 0xffc8;
/// The outer window manager needs a moment for the window.
const PATIENCE: Duration = Duration::from_secs(2);
const STEP: Duration = Duration::from_millis(50);

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_ACTIVE_WINDOW,
        _NET_WM_STATE,
        _NET_WM_STATE_FULLSCREEN,
        _ONEROS_HOST,
    }
}

struct Host {
    outer: RustConnection,
    inner: RustConnection,
    outer_root: Window,
    inner_root: Window,
    outer_atoms: Atoms,
    inner_atoms: Atoms,
    window: Window,
    back: Vec<Keycode>,
    /// Keys that are down in the nested session because of us.
    down: Vec<Keycode>,
    full: bool,
}

/// The window with this instance name, wherever a window manager put it.
fn find(conn: &RustConnection, root: Window, name: &[u8]) -> Result<Option<Window>> {
    let mut windows = vec![root];
    while let Some(window) = windows.pop() {
        let (property, kind) = (AtomEnum::WM_CLASS, AtomEnum::STRING);
        let class = conn.get_property(false, window, property, kind, 0, 64)?;
        // Windows can go away meanwhile.
        let Ok(class) = class.reply() else { continue };
        if class.value.split(|byte| *byte == 0).next() == Some(name) {
            return Ok(Some(window));
        }
        if let Ok(tree) = conn.query_tree(window)?.reply() {
            windows.extend(tree.children);
        }
    }
    Ok(None)
}

fn keys(conn: &RustConnection, symbol: u32) -> Result<Vec<Keycode>> {
    let (min, max) = (conn.setup().min_keycode, conn.setup().max_keycode);
    let map = conn.get_keyboard_mapping(min, max - min + 1)?.reply()?;
    let per_key = usize::from(map.keysyms_per_keycode).max(1);
    let codes = (min..=max).zip(map.keysyms.chunks(per_key));
    let codes = codes.filter(|(_, symbols)| symbols.contains(&symbol));
    Ok(codes.map(|(code, _)| code).collect())
}

/// The nested display, whose key is not the one in our environment.
fn connect(display: &str, authority: &str) -> Result<RustConnection> {
    let number: u16 = display.trim_start_matches(':').parse()?;
    let file = std::fs::read(authority)?;
    // The runner writes one entry, which ends with the 16 bytes of the key.
    let key = file.last_chunk::<16>().ok_or("no key for the display")?;
    let path = format!("/tmp/.X11-unix/X{number}");
    let stream = std::os::unix::net::UnixStream::connect(path)?;
    let (stream, _) = DefaultStream::from_unix_stream(stream)?;
    let name = b"MIT-MAGIC-COOKIE-1".to_vec();
    let conn = RustConnection::connect_to_stream_with_auth_info(stream, 0, name, key.to_vec())?;
    Ok(conn)
}

impl Host {
    fn new(name: &str, display: &str, authority: &str) -> Result<Self> {
        let (outer, screen) = x11rb::connect(None)?;
        let inner = connect(display, authority)?;
        let (outer_root, inner_root) = (
            outer.setup().roots[screen].root,
            inner.setup().roots[0].root,
        );
        if inner
            .extension_information(xtest::X11_EXTENSION_NAME)?
            .is_none()
        {
            return Err("the nested display has no XTEST".into());
        }
        let window = find(&outer, outer_root, name.as_bytes())?;
        let window = window.ok_or("there is no such window")?;
        let watch = |events| ChangeWindowAttributesAux::new().event_mask(events);
        let structure = watch(EventMask::STRUCTURE_NOTIFY);
        outer
            .change_window_attributes(window, &structure)?
            .check()?;
        inner
            .change_window_attributes(inner_root, &structure)?
            .check()?;
        let outer_atoms = Atoms::new(&outer)?.reply()?;
        let inner_atoms = Atoms::new(&inner)?.reply()?;
        let host = Self {
            back: keys(&outer, BACK)?,
            outer_atoms,
            inner_atoms,
            outer,
            inner,
            outer_root,
            inner_root,
            window,
            down: Vec::new(),
            full: false,
        };
        host.tell()?;
        Ok(host)
    }

    /// The settings offer it because of this property.
    fn tell(&self) -> Result<()> {
        let (name, kind) = (self.inner_atoms._ONEROS_HOST, AtomEnum::CARDINAL);
        let value = [u32::from(self.full)];
        let replace = PropMode::REPLACE;
        self.inner
            .change_property32(replace, self.inner_root, name, kind, &value)?;
        Ok(())
    }

    fn ask_manager(&self, kind: Atom, data: [u32; 5]) -> Result<()> {
        let message = ClientMessageEvent::new(32, self.window, kind, data);
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        self.outer
            .send_event(false, self.outer_root, mask, message)?;
        Ok(())
    }

    fn is_full(&self) -> Result<bool> {
        let state = read32(&self.outer, self.window, self.outer_atoms._NET_WM_STATE)?;
        Ok(state.contains(&self.outer_atoms._NET_WM_STATE_FULLSCREEN))
    }

    fn fill(&mut self, full: bool) -> Result<()> {
        if self.full == full {
            return Ok(());
        }
        let atoms = &self.outer_atoms;
        if !full {
            self.outer.ungrab_keyboard(x11rb::CURRENT_TIME)?;
            for key in std::mem::take(&mut self.down) {
                self.pass(KEY_RELEASE_EVENT, key)?;
            }
        }
        let state = [u32::from(full), atoms._NET_WM_STATE_FULLSCREEN, 0, 1, 0];
        self.ask_manager(atoms._NET_WM_STATE, state)?;
        if full {
            self.ask_manager(atoms._NET_ACTIVE_WINDOW, [2, 0, 0, 0, 0])?;
            // Without the whole screen there is no reason to take the keyboard.
            let until = Instant::now() + PATIENCE;
            while !(self.is_full()? && self.hold()?) {
                if Instant::now() > until {
                    let state = [0, atoms._NET_WM_STATE_FULLSCREEN, 0, 1, 0];
                    self.ask_manager(atoms._NET_WM_STATE, state)?;
                    oneros_core::note!("oneros-nested: the desktop around does not allow it");
                    return self.tell();
                }
                std::thread::sleep(STEP);
            }
        }
        self.full = full;
        self.tell()
    }

    fn hold(&self) -> Result<bool> {
        let mode = GrabMode::ASYNC;
        let time = x11rb::CURRENT_TIME;
        let reply = self
            .outer
            .grab_keyboard(false, self.window, time, mode, mode)?
            .reply()?;
        Ok(reply.status == GrabStatus::SUCCESS)
    }

    /// Both servers count the keys the same way: Xephyr copies the keyboard.
    fn pass(&self, kind: u8, key: Keycode) -> Result<()> {
        self.inner
            .xtest_fake_input(kind, key, x11rb::CURRENT_TIME, x11rb::NONE, 0, 0, 0)?;
        Ok(())
    }

    fn press(&mut self, e: &KeyPressEvent) -> Result<()> {
        let held = KeyButMask::CONTROL | KeyButMask::MOD1 | KeyButMask::SHIFT;
        if e.state & held == held && self.back.contains(&e.detail) {
            return self.fill(false);
        }
        if !self.down.contains(&e.detail) {
            self.down.push(e.detail);
        }
        self.pass(KEY_PRESS_EVENT, e.detail)
    }

    /// Something on the outer desktop. Returns whether the window is still there.
    fn outer_event(&mut self, event: &Event) -> Result<bool> {
        match event {
            Event::KeyPress(e) => self.press(e)?,
            // Keys that were down before belong to the outer desktop.
            Event::KeyRelease(e) if self.down.contains(&e.detail) => {
                self.down.retain(|key| *key != e.detail);
                self.pass(KEY_RELEASE_EVENT, e.detail)?;
            }
            Event::MappingNotify(_) => self.back = keys(&self.outer, BACK)?,
            Event::DestroyNotify(e) if e.window == self.window => return Ok(false),
            _ => {}
        }
        Ok(true)
    }

    fn inner_event(&mut self, event: &Event) -> Result<()> {
        match event {
            Event::ClientMessage(e) if e.type_ == self.inner_atoms._ONEROS_HOST => {
                self.fill(e.data.as_data32()[0] == 1)
            }
            _ => Ok(()),
        }
    }

    fn watch(&mut self) -> Result<()> {
        loop {
            let mut idle = true;
            while let Some(event) = self.outer.poll_for_event()? {
                idle = false;
                if !self.outer_event(&event)? {
                    return Ok(());
                }
            }
            while let Some(event) = self.inner.poll_for_event()? {
                idle = false;
                self.inner_event(&event)?;
            }
            if !idle {
                // Sending can also have received events.
                self.outer.flush()?;
                self.inner.flush()?;
                continue;
            }
            let mut sources = [&self.outer, &self.inner]
                .map(|conn| PollFd::new(conn.stream().as_fd(), PollFlags::POLLIN));
            match poll(&mut sources, PollTimeout::NONE) {
                Ok(_) | Err(Errno::EINTR) => {}
                Err(error) => return Err(error.into()),
            }
        }
    }
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let [name, display, authority] = &words[..] else {
        eprintln!("usage: oneros-nested NAME DISPLAY AUTHORITY");
        return ExitCode::FAILURE;
    };
    // The grab ends with the connection, whatever happens to us.
    let result = Host::new(name, display, authority).and_then(|mut host| {
        host.inner.flush()?;
        host.outer.flush()?;
        host.watch()
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            oneros_core::note!("oneros-nested: {error}");
            ExitCode::FAILURE
        }
    }
}
