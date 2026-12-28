//! Runs an application in a window of its own on X11.

use std::os::fd::AsFd as _;
use std::time::{Duration, Instant};

use nix::errno::Errno;
use nix::poll::{PollFd, PollFlags, poll};
use oneros_core::appearance::{Appearance, Style};
use oneros_core::settings;
use oneros_draw::{Fonts, Painter};
use oneros_ui::{App, Button, Held, Input, Look, Pointer, Request, timeout};
use x11rb::connection::Connection as _;
use x11rb::properties::WmSizeHints;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::clipboard::Clipboard;
use crate::wallpaper::{Wallpaper, WallpaperAtoms};
use crate::{Area, Result, create_window, place, read_key, upload, whole};

/// Two clicks within this many milliseconds and pixels are one double click.
const TWICE: (u32, f32) = (400, 6.0);

/// The arrow for both sides in the standard X11 cursor font.
const SIDEWAYS: u16 = 108;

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
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DIALOG,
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
    /// A question that keeps its size.
    pub dialog: bool,
}

/// How long a window rests until its glass is made anew.
const REST: Duration = Duration::from_millis(120);

/// What glass needs to know. Without a compositing manager it shows the blurred
/// wallpaper, so it depends on where the window is.
#[derive(Default)]
struct Glass {
    /// Something to show, if the settings want glass.
    wallpaper: Option<Wallpaper>,
    /// Where the background was made for.
    at: Option<(i32, i32)>,
    /// When to look where the window is now.
    look_at: Option<Instant>,
    /// The background has to be made before anything is drawn.
    stale: bool,
}

struct Host<'a, A> {
    conn: RustConnection,
    root: Window,
    window: Window,
    gc: Gcontext,
    atoms: Atoms,
    wallpaper_atoms: WallpaperAtoms,
    clipboard: Clipboard,
    app: &'a mut A,
    name: &'static str,
    painter: Painter,
    /// Device pixels for each logical one.
    scale: f32,
    least: (f32, f32),
    /// Whether it keeps its size.
    fixed: bool,
    fonts: Fonts,
    look: Look,
    glass: Glass,
    title: String,
    last_click: Option<(u32, (f32, f32))>,
    changed: bool,
    /// Whether any part of the window can be seen.
    visible: bool,
    /// What the server has, as one number for each strip.
    sent: Vec<u64>,
    closed: bool,
    pointer: Pointer,
    /// Made when it is needed first.
    sideways: Option<Cursor>,
}

pub fn held(state: KeyButMask) -> Held {
    let state = u16::from(state);
    let has = |mask: ModMask| state & u16::from(mask) != 0;
    Held {
        control: has(ModMask::CONTROL),
        shift: has(ModMask::SHIFT),
        alt: has(ModMask::M1),
    }
}

/// Tell the window manager the least size, and whether it is the only one.
fn hint(
    conn: &RustConnection,
    window: Window,
    (least, fixed): ((f32, f32), bool),
    scale: f32,
) -> Result<()> {
    let least = ((least.0 * scale) as i32, (least.1 * scale) as i32);
    let hints = WmSizeHints {
        min_size: Some(least),
        max_size: fixed.then_some(least),
        ..WmSizeHints::new()
    };
    hints.set_normal_hints(conn, window)?;
    Ok(())
}

/// Returns when the window is closed.
pub fn run<A: App>(app: &mut A, frame: &Frame) -> Result<()> {
    let (conn, number) = x11rb::connect(None)?;
    let appearance = settings::appearance(frame.name, None);
    let scale = appearance.scale();
    let screen = &conn.setup().roots[number];
    let (root, room) = (
        screen.root,
        (
            f32::from(screen.width_in_pixels) / scale - 32.0,
            f32::from(screen.height_in_pixels) / scale - 160.0,
        ),
    );
    let atoms = Atoms::new(&conn)?.reply()?;
    let wallpaper_atoms = WallpaperAtoms::new(&conn)?.reply()?;
    let size = (
        (frame.size.0.min(room.0).max(frame.least.0) * scale) as u32,
        (frame.size.1.min(room.1).max(frame.least.1) * scale) as u32,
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
    hint(&conn, window, (frame.least, frame.dialog), scale)?;
    if frame.dialog {
        let (name, kind) = (atoms._NET_WM_WINDOW_TYPE, atoms._NET_WM_WINDOW_TYPE_DIALOG);
        conn.change_property32(replace, window, name, atom, &[kind])?;
    }
    let gc = conn.generate_id()?;
    conn.create_gc(gc, window, &CreateGCAux::new().graphics_exposures(0))?;

    app.resized((size.0 as f32 / scale, size.1 as f32 / scale));
    app.styled(&appearance);
    let mut host = Host {
        clipboard: Clipboard::new(&conn, window)?,
        conn,
        root,
        window,
        gc,
        atoms,
        wallpaper_atoms,
        app,
        name: frame.name,
        painter: Painter::new(scale, size).ok_or("invalid window size")?,
        scale,
        least: frame.least,
        fixed: frame.dialog,
        fonts: Fonts::default(),
        look: Look::for_window(&appearance, None),
        glass: Glass::default(),
        title: String::new(),
        last_click: None,
        changed: true,
        visible: true,
        sent: Vec::new(),
        closed: false,
        pointer: Pointer::Arrow,
        sideways: None,
    };
    host.restyle(&appearance)?;
    host.show()?;
    host.conn.map_window(window)?;
    host.watch()
}

impl<A: App> Host<'_, A> {
    /// Take over the settings of the look, or another wallpaper.
    fn restyle(&mut self, appearance: &Appearance) -> Result<()> {
        let glass = appearance.style == Style::Glass;
        // Changes of the look are announced there. Changes of the wallpaper are
        // told by a property, which costs waking up for others too.
        let mut events = EventMask::STRUCTURE_NOTIFY;
        if glass {
            events |= EventMask::PROPERTY_CHANGE;
        }
        let watch = ChangeWindowAttributesAux::new().event_mask(events);
        self.conn.change_window_attributes(self.root, &watch)?;
        self.glass.wallpaper = if glass {
            Wallpaper::read(&self.conn, self.root, &self.wallpaper_atoms)?
        } else {
            None
        };
        let least = self.glass.wallpaper.map(|w| w.least_opacity);
        self.look = Look::for_window(appearance, least.map(|least| f64::from(least) / 100.0));
        self.glass.stale = true;
        self.changed = true;
        Ok(())
    }

    /// Take over another scale. The window grows with it.
    fn rescale(&mut self, scale: f32) -> Result<()> {
        let old = std::mem::replace(&mut self.scale, scale);
        if old == scale {
            return Ok(());
        }
        hint(&self.conn, self.window, (self.least, self.fixed), scale)?;
        let picture = self.painter.pixmap();
        let grown = |side: u32| (side as f32 / old * scale).round() as u32;
        let size = (grown(picture.width()), grown(picture.height()));
        self.resize((picture.width(), picture.height()));
        let aux = ConfigureWindowAux::new().width(size.0).height(size.1);
        self.conn.configure_window(self.window, &aux)?;
        Ok(())
    }

    fn resize(&mut self, size: (u32, u32)) {
        let Some(painter) = Painter::new(self.scale, size) else {
            return;
        };
        self.painter = painter;
        self.glass.stale = true;
        self.sent.clear();
        let logical = |side: u32| side as f32 / self.scale;
        self.app.resized((logical(size.0), logical(size.1)));
        self.changed = true;
    }

    /// From device pixels of an event.
    fn at(&self, x: i16, y: i16) -> (f32, f32) {
        (f32::from(x) / self.scale, f32::from(y) / self.scale)
    }

    /// Where the window is on the screen.
    fn position(&self) -> Result<(i32, i32)> {
        let at = self
            .conn
            .translate_coordinates(self.window, self.root, 0, 0)?;
        let at = at.reply()?;
        Ok((at.dst_x.into(), at.dst_y.into()))
    }

    fn prepare(&mut self) -> Result<()> {
        self.glass.stale = false;
        let mut below = None;
        if let Some(wallpaper) = self.glass.wallpaper {
            let (x, y) = self.position()?;
            let area = Area {
                x,
                y,
                ..whole(self.painter.pixmap())
            };
            let screen = self.conn.get_geometry(self.root)?.reply()?;
            let screen = (screen.width.into(), screen.height.into());
            below = wallpaper.blurred(&self.conn, screen, area)?;
            self.glass.at = Some((x, y));
        }
        self.look.ground(&mut self.painter, below.as_ref());
        Ok(())
    }

    /// The window may have moved, and its glass with it.
    fn settle(&mut self) -> Result<()> {
        self.glass.look_at = None;
        if self.glass.wallpaper.is_some() && Some(self.position()?) != self.glass.at {
            self.glass.stale = true;
            self.changed = true;
        }
        Ok(())
    }

    fn show(&mut self) -> Result<()> {
        self.changed = false;
        if self.glass.stale {
            self.prepare()?;
        }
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
            if self.glass.look_at.is_some_and(|at| at <= Instant::now()) {
                self.settle()?;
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
            match poll(
                &mut sources,
                timeout([self.app.deadline(), self.glass.look_at]),
            ) {
                Ok(_) | Err(Errno::EINTR) => {}
                Err(error) => return Err(error.into()),
            }
            let ready = sources[1..].iter().any(|s| s.any() == Some(true));
            if ready {
                self.changed |= self.app.wake();
                self.closed |= self.app.done();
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
        self.point()
    }

    /// Give the pointer the look that the application wants.
    fn point(&mut self) -> Result<()> {
        let pointer = self.app.pointer();
        if std::mem::replace(&mut self.pointer, pointer) == pointer {
            return Ok(());
        }
        let cursor = match (pointer, self.sideways) {
            // The one of the window around ours.
            (Pointer::Arrow, _) => x11rb::NONE,
            (Pointer::Sideways, Some(cursor)) => cursor,
            (Pointer::Sideways, None) => {
                let font = self.conn.generate_id()?;
                self.conn.open_font(font, b"cursor")?;
                let cursor = self.conn.generate_id()?;
                let (glyph, white) = (SIDEWAYS, u16::MAX);
                self.conn.create_glyph_cursor(
                    cursor,
                    font,
                    font,
                    glyph,
                    glyph + 1,
                    white,
                    white,
                    white,
                    0,
                    0,
                    0,
                )?;
                self.conn.close_font(font)?;
                self.sideways = Some(cursor);
                cursor
            }
        };
        let aux = ChangeWindowAttributesAux::new().cursor(cursor);
        self.conn.change_window_attributes(self.window, &aux)?;
        Ok(())
    }

    fn close(&mut self) {
        self.closed = self.app.may_close();
        self.changed = true;
    }

    fn press(&mut self, e: &ButtonPressEvent) -> Result<()> {
        let at = self.at(e.event_x, e.event_y);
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
                if (picture.width(), picture.height()) != size {
                    self.resize(size);
                } else if self.glass.wallpaper.is_some() {
                    self.glass.look_at = Some(Instant::now() + REST);
                }
            }
            Event::UnmapNotify(e) if e.window == self.window => self.see(false),
            Event::MapNotify(e) if e.window == self.window => {
                self.settle()?;
                self.see(true);
            }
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
                self.rescale(appearance.scale())?;
                self.restyle(&appearance)?;
                self.app.styled(&appearance);
            }
            Event::PropertyNotify(e)
                if e.window == self.root && e.atom == self.wallpaper_atoms._ONEROS_WALLPAPER =>
            {
                self.restyle(&settings::appearance(self.name, None))?;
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
                let at = self.at(e.event_x, e.event_y);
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
            Event::Error(error) => oneros_core::note!("{}: X11 error: {error:?}", self.name),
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
