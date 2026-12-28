//! Runs an application in a window of its own on X11.

use std::os::fd::AsFd as _;
use std::time::Instant;

use nix::errno::Errno;
use nix::poll::{PollFd, PollFlags, poll};
use oneros_core::settings;
use oneros_draw::{Fonts, Painter};
use oneros_ui::{App, Button, Held, Input, Look, Request, timeout};
use x11rb::connection::Connection as _;
use x11rb::properties::WmSizeHints;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::clipboard::Clipboard;
use crate::{Area, Result, create_window, place, read_key, upload, whole};

/// Two clicks within this many milliseconds and pixels are one double click.
const TWICE: (u32, f32) = (400, 6.0);

/// Rows of pixels that are compared and sent together.
const STRIP: u32 = 16;

/// A number that is another one for another picture, as good as always.
fn sum(bytes: &[u8]) -> u64 {
    const FACTOR: u64 = 0x9e37_79b9_7f4a_7c15;
    let words = bytes.as_chunks::<8>();
    let rest = words.1.iter().map(|byte| u64::from(*byte));
    let words = words.0.iter().map(|word| u64::from_le_bytes(*word));
    words.chain(rest).fold(FACTOR, |sum, word| {
        (sum.rotate_left(5) ^ word).wrapping_mul(FACTOR)
    })
}

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        UTF8_STRING,
        WM_DELETE_WINDOW,
        WM_PROTOCOLS,
        _NET_WM_NAME,
        _NET_WM_PID,
        _ONEROS_APPEARANCE_CHANGED,
        _ONEROS_COVERED,
    }
}

/// Name for messages and the class of the window, and its sizes in logical
/// pixels: the wanted one and the least.
pub struct Frame {
    pub name: &'static str,
    pub size: (f32, f32),
    pub least: (f32, f32),
}

struct Host<'a, A> {
    conn: RustConnection,
    window: Window,
    gc: Gcontext,
    atoms: Atoms,
    clipboard: Clipboard,
    app: &'a mut A,
    name: &'static str,
    painter: Painter,
    fonts: Fonts,
    look: Look,
    title: String,
    last_click: Option<(u32, (f32, f32))>,
    changed: bool,
    /// Whether any part of the window can be seen.
    visible: bool,
    /// What the server has, as one number for each strip.
    sent: Vec<u64>,
    closed: bool,
}

fn held(state: KeyButMask) -> Held {
    let state = u16::from(state);
    let has = |mask: ModMask| state & u16::from(mask) != 0;
    Held {
        control: has(ModMask::CONTROL),
        shift: has(ModMask::SHIFT),
        alt: has(ModMask::M1),
    }
}

/// Returns when the window is closed.
pub fn run<A: App>(app: &mut A, frame: &Frame) -> Result<()> {
    let (conn, number) = x11rb::connect(None)?;
    let screen = &conn.setup().roots[number];
    let (root, room) = (
        screen.root,
        (
            f32::from(screen.width_in_pixels) - 32.0,
            f32::from(screen.height_in_pixels) - 160.0,
        ),
    );
    let atoms = Atoms::new(&conn)?.reply()?;
    let size = (
        frame.size.0.min(room.0).max(frame.least.0) as u32,
        frame.size.1.min(room.1).max(frame.least.1) as u32,
    );
    let events = EventMask::EXPOSURE
        | EventMask::KEY_PRESS
        | EventMask::BUTTON_PRESS
        | EventMask::BUTTON_RELEASE
        | EventMask::POINTER_MOTION
        | EventMask::LEAVE_WINDOW
        | EventMask::PROPERTY_CHANGE
        | EventMask::STRUCTURE_NOTIFY;
    let window = create_window(&conn, root, frame.name, events, false)?;
    let area = Area {
        x: 0,
        y: 0,
        width: size.0,
        height: size.1,
    };
    place(&conn, window, area)?;
    let (replace, atom) = (PropMode::REPLACE, AtomEnum::ATOM);
    let close = [atoms.WM_DELETE_WINDOW];
    conn.change_property32(replace, window, atoms.WM_PROTOCOLS, atom, &close)?;
    let pid = [std::process::id()];
    let number = AtomEnum::CARDINAL;
    conn.change_property32(replace, window, atoms._NET_WM_PID, number, &pid)?;
    WmSizeHints {
        min_size: Some((frame.least.0 as i32, frame.least.1 as i32)),
        ..WmSizeHints::new()
    }
    .set_normal_hints(&conn, window)?;
    // Changes of the look are announced there.
    let watch = ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY);
    conn.change_window_attributes(root, &watch)?;
    let gc = conn.generate_id()?;
    conn.create_gc(gc, window, &CreateGCAux::new().graphics_exposures(0))?;

    app.resized((size.0 as f32, size.1 as f32));
    let appearance = settings::appearance(frame.name, None);
    app.styled(&appearance);
    let mut host = Host {
        clipboard: Clipboard::new(&conn, window)?,
        conn,
        window,
        gc,
        atoms,
        app,
        name: frame.name,
        painter: Painter::new(1.0, size).ok_or("invalid window size")?,
        fonts: Fonts::default(),
        look: Look::new(&appearance, None),
        title: String::new(),
        last_click: None,
        changed: true,
        visible: true,
        sent: Vec::new(),
        closed: false,
    };
    host.show()?;
    host.conn.map_window(window)?;
    host.watch()
}

impl<A: App> Host<'_, A> {
    fn show(&mut self) -> Result<()> {
        self.changed = false;
        let title = self.app.title();
        if title != self.title {
            let (window, replace) = (self.window, PropMode::REPLACE);
            let (name, utf8) = (self.atoms._NET_WM_NAME, self.atoms.UTF8_STRING);
            let string = AtomEnum::STRING.into();
            for (property, kind) in [(name, utf8), (AtomEnum::WM_NAME.into(), string)] {
                let title = title.as_bytes();
                self.conn
                    .change_property8(replace, window, property, kind, title)?;
            }
            self.title = title;
        }
        self.app
            .draw(&mut self.painter, &mut self.fonts, &self.look);
        self.send()
    }

    /// Send the strips of the picture that are not the same as before.
    fn send(&mut self) -> Result<()> {
        let picture = self.painter.pixmap();
        let strip = picture.width() as usize * 4 * STRIP as usize;
        let sums: Vec<u64> = picture.data().chunks(strip).map(sum).collect();
        if self.sent.len() != sums.len() {
            self.sent = sums;
            return upload(&self.conn, self.window, self.gc, picture, whole(picture));
        }
        for (at, (old, new)) in self.sent.iter_mut().zip(sums).enumerate() {
            if std::mem::replace(old, new) != new {
                let area = Area {
                    y: at as i32 * STRIP as i32,
                    height: STRIP,
                    ..whole(picture)
                };
                upload(&self.conn, self.window, self.gc, picture, area)?;
            }
        }
        Ok(())
    }

    /// Nothing is read or drawn while the window cannot be seen.
    fn see(&mut self, visible: bool) {
        if std::mem::replace(&mut self.visible, visible) != visible {
            self.app.shown(visible);
            self.changed |= visible;
        }
    }

    fn watch(&mut self) -> Result<()> {
        while !self.closed {
            while let Some(event) = self.conn.poll_for_event()? {
                self.handle(&event)?;
            }
            if self.app.deadline().is_some_and(|at| at <= Instant::now()) {
                self.changed |= self.app.wake();
            }
            // Drawn once after all events that wait, such as fast typing.
            if self.changed && self.visible && !self.closed {
                self.show()?;
            }
            self.conn.flush()?;
            if self.closed {
                break;
            }
            // Sending the picture can also have received events. They wait in
            // the connection, where `poll` does not see them.
            if let Some(event) = self.conn.poll_for_event()? {
                self.handle(&event)?;
                continue;
            }
            let server = PollFd::new(self.conn.stream().as_fd(), PollFlags::POLLIN);
            let mut sources = vec![server];
            for source in self.app.sources() {
                sources.push(PollFd::new(source, PollFlags::POLLIN));
            }
            match poll(&mut sources, timeout([self.app.deadline()])) {
                Ok(_) | Err(Errno::EINTR) => {}
                Err(error) => return Err(error.into()),
            }
            let ready = sources[1..].iter().any(|s| s.any() == Some(true));
            if ready {
                self.changed |= self.app.wake();
            }
        }
        Ok(())
    }

    fn input(&mut self, input: Input) -> Result<()> {
        let mut requests = Vec::new();
        self.changed |= self.app.input(input, &mut requests);
        for request in requests {
            match request {
                Request::Copy(clip) => self.clipboard.keep(&self.conn, clip)?,
                Request::Paste => {
                    if let Some(clip) = self.clipboard.ask(&self.conn)? {
                        self.input(Input::Pasted(clip))?;
                    }
                }
                Request::Close => self.close(),
            }
        }
        Ok(())
    }

    fn close(&mut self) {
        self.closed = self.app.may_close();
        self.changed = true;
    }

    fn press(&mut self, e: &ButtonPressEvent) -> Result<()> {
        let at = (f32::from(e.event_x), f32::from(e.event_y));
        let button = match e.detail {
            1 => Button::Main,
            3 => Button::Menu,
            4 | 5 => {
                let down = e.detail == 5;
                return self.input(Input::Scroll { at, down });
            }
            8 => Button::Back,
            9 => Button::Forward,
            _ => return Ok(()),
        };
        let mut twice = false;
        if button == Button::Main {
            twice = self.last_click.take().is_some_and(|(time, old)| {
                let far = (old.0 - at.0).abs().max((old.1 - at.1).abs());
                e.time.wrapping_sub(time) <= TWICE.0 && far <= TWICE.1
            });
            if !twice {
                self.last_click = Some((e.time, at));
            }
        }
        self.input(Input::Press {
            at,
            button,
            twice,
            held: held(e.state),
        })
    }

    fn handle(&mut self, event: &Event) -> Result<()> {
        match event {
            Event::Expose(e) => {
                let area = Area {
                    x: e.x.into(),
                    y: e.y.into(),
                    width: e.width.into(),
                    height: e.height.into(),
                };
                let picture = self.painter.pixmap();
                upload(&self.conn, self.window, self.gc, picture, area)?;
            }
            Event::ConfigureNotify(e) if e.window == self.window => {
                let size = (u32::from(e.width), u32::from(e.height));
                let picture = self.painter.pixmap();
                if (picture.width(), picture.height()) != size
                    && let Some(painter) = Painter::new(1.0, size)
                {
                    self.painter = painter;
                    self.sent.clear();
                    self.app.resized((size.0 as f32, size.1 as f32));
                    self.changed = true;
                }
            }
            Event::UnmapNotify(e) if e.window == self.window => self.see(false),
            Event::MapNotify(e) if e.window == self.window => self.see(true),
            // The server cannot tell, because our window manager redirects windows.
            Event::PropertyNotify(e)
                if e.window == self.window && e.atom == self.atoms._ONEROS_COVERED =>
            {
                let (window, name) = (self.window, self.atoms._ONEROS_COVERED);
                let covered = crate::read32(&self.conn, window, name)?;
                self.see(covered.first() != Some(&1));
            }
            Event::ClientMessage(e) if e.type_ == self.atoms._ONEROS_APPEARANCE_CHANGED => {
                let appearance = settings::appearance(self.name, None);
                self.look = Look::new(&appearance, None);
                self.app.styled(&appearance);
                self.changed = true;
            }
            Event::ClientMessage(e)
                if e.type_ == self.atoms.WM_PROTOCOLS
                    && e.data.as_data32()[0] == self.atoms.WM_DELETE_WINDOW =>
            {
                self.close();
            }
            Event::KeyPress(e) => {
                if let Some(key) = read_key(&self.conn, e)? {
                    self.input(Input::Key(key, held(e.state)))?;
                }
            }
            Event::ButtonPress(e) => self.press(e)?,
            Event::ButtonRelease(e) if e.detail == 1 => self.input(Input::Release)?,
            Event::MotionNotify(e) => {
                let at = (f32::from(e.event_x), f32::from(e.event_y));
                self.input(Input::Point(Some(at)))?;
            }
            Event::LeaveNotify(_) => self.input(Input::Point(None))?,
            Event::MappingNotify(_) => {}
            Event::SelectionClear(_) => self.clipboard.lost(),
            Event::SelectionRequest(e) => self.clipboard.hand_out(&self.conn, e)?,
            Event::SelectionNotify(e) => {
                if let Some(clip) = self.clipboard.answered(&self.conn, e)? {
                    self.input(Input::Pasted(clip))?;
                }
            }
            Event::Error(error) => eprintln!("{}: X11 error: {error:?}", self.name),
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_changes_are_noticed() {
        let mut picture = vec![24; 1080 * 4 * 16 + 4];
        let before = sum(&picture);
        for at in [0, 5000, 1080 * 4 * 16 + 3] {
            picture[at] ^= 1;
            assert_ne!(sum(&picture), before);
            picture[at] ^= 1;
        }
        // The same two pixels, but in another order.
        picture[8] = 1;
        let one = sum(&picture);
        (picture[8], picture[16]) = (24, 1);
        assert_ne!(sum(&picture), one);
    }
}
