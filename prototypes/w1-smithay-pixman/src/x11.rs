//! The host side: one X11 window that shows pixels and reports input.

use std::collections::VecDeque;
use std::error::Error;
use std::os::fd::{AsFd, OwnedFd};

use pixman::Image;
use smithay::utils::{Physical, Rectangle};
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xkb::{BoolCtrl, ConnectionExt as _, ID, PerClientFlag};
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

/// Upper bound for one PutImage; the core protocol limit is 256 KiB.
const MAX_CHUNK: usize = 240 * 1024;

pub enum Input {
    Key {
        code: u8,
        pressed: bool,
        time: u32,
    },
    Motion {
        x: f64,
        y: f64,
        time: u32,
    },
    Button {
        button: u8,
        pressed: bool,
        time: u32,
    },
}

pub enum HostEvent {
    Closed,
    Resized,
    Exposed(Rectangle<i32, Physical>),
    Input(Input),
}

pub struct HostWindow {
    conn: RustConnection,
    window: Window,
    gc: Gcontext,
    delete: Atom,
    size: (u16, u16),
    /// Keys that are down, to tell autorepeat from a new press.
    pressed: [bool; 256],
}

impl HostWindow {
    pub fn open(width: u16, height: u16) -> Result<Self> {
        let (conn, screen) = x11rb::connect(None)?;
        let screen = &conn.setup().roots[screen];
        let deep_enough = conn
            .setup()
            .pixmap_formats
            .iter()
            .any(|f| f.depth == screen.root_depth && f.bits_per_pixel == 32);
        if screen.root_depth != 24
            || !deep_enough
            || conn.setup().image_byte_order != ImageOrder::LSB_FIRST
        {
            return Err("the prototype needs a 24-bit little-endian X11 screen".into());
        }

        // Without this, holding a key looks like pressing it again and again.
        // With it, a release always means that the key really went up.
        conn.xkb_use_extension(1, 0)?.reply()?;
        let repeat = PerClientFlag::DETECTABLE_AUTO_REPEAT;
        let none = BoolCtrl::default();
        let flags = conn
            .xkb_per_client_flags(ID::USE_CORE_KBD.into(), repeat, repeat, none, none, none)?
            .reply()?;
        if !flags.value.contains(repeat) {
            return Err("the X server cannot report key autorepeat".into());
        }

        let window = conn.generate_id()?;
        // No background: the server then never clears what we are about to draw.
        let aux = CreateWindowAux::new().event_mask(
            EventMask::EXPOSURE
                | EventMask::STRUCTURE_NOTIFY
                | EventMask::KEY_PRESS
                | EventMask::KEY_RELEASE
                | EventMask::BUTTON_PRESS
                | EventMask::BUTTON_RELEASE
                | EventMask::POINTER_MOTION,
        );
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            window,
            screen.root,
            0,
            0,
            width,
            height,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &aux,
        )?;
        let title = b"OnerOS W1 (nested Wayland)";
        conn.change_property8(
            PropMode::REPLACE,
            window,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            title,
        )?;
        let protocols = conn.intern_atom(false, b"WM_PROTOCOLS")?.reply()?.atom;
        let delete = conn.intern_atom(false, b"WM_DELETE_WINDOW")?.reply()?.atom;
        conn.change_property32(
            PropMode::REPLACE,
            window,
            protocols,
            AtomEnum::ATOM,
            &[delete],
        )?;
        let gc = conn.generate_id()?;
        conn.create_gc(gc, window, &CreateGCAux::new().graphics_exposures(0))?;
        conn.map_window(window)?;
        conn.flush()?;
        Ok(Self {
            conn,
            window,
            gc,
            delete,
            size: (width, height),
            pressed: [false; 256],
        })
    }

    pub fn fd(&self) -> std::io::Result<OwnedFd> {
        self.conn.stream().as_fd().try_clone_to_owned()
    }

    pub fn size(&self) -> (u16, u16) {
        self.size
    }

    pub fn flush(&self) -> Result<()> {
        Ok(self.conn.flush()?)
    }

    /// Everything that has arrived, without blocking.
    pub fn poll(&mut self) -> Result<Vec<HostEvent>> {
        let mut raw = VecDeque::new();
        while let Some(event) = self.conn.poll_for_event()? {
            raw.push_back(event);
        }
        let mut out = Vec::new();
        while let Some(event) = raw.pop_front() {
            match event {
                Event::ClientMessage(e) if e.data.as_data32()[0] == self.delete => {
                    out.push(HostEvent::Closed);
                }
                Event::DestroyNotify(_) => out.push(HostEvent::Closed),
                Event::ConfigureNotify(e) => {
                    let size = (e.width.max(1), e.height.max(1));
                    if size != self.size {
                        self.size = size;
                        out.push(HostEvent::Resized);
                    }
                }
                Event::Expose(e) => out.push(HostEvent::Exposed(Rectangle::new(
                    (i32::from(e.x), i32::from(e.y)).into(),
                    (i32::from(e.width), i32::from(e.height)).into(),
                ))),
                Event::KeyPress(e) => {
                    // Wayland clients repeat held keys themselves.
                    if !std::mem::replace(&mut self.pressed[usize::from(e.detail)], true) {
                        out.push(HostEvent::Input(Input::Key {
                            code: e.detail,
                            pressed: true,
                            time: e.time,
                        }));
                    }
                }
                Event::KeyRelease(e) => {
                    self.pressed[usize::from(e.detail)] = false;
                    out.push(HostEvent::Input(Input::Key {
                        code: e.detail,
                        pressed: false,
                        time: e.time,
                    }));
                }
                Event::ButtonPress(e) => out.push(HostEvent::Input(Input::Button {
                    button: e.detail,
                    pressed: true,
                    time: e.time,
                })),
                Event::ButtonRelease(e) => out.push(HostEvent::Input(Input::Button {
                    button: e.detail,
                    pressed: false,
                    time: e.time,
                })),
                Event::MotionNotify(e) => {
                    if !matches!(raw.front(), Some(Event::MotionNotify(_))) {
                        out.push(HostEvent::Input(Input::Motion {
                            x: f64::from(e.event_x),
                            y: f64::from(e.event_y),
                            time: e.time,
                        }));
                    }
                }
                Event::Error(e) => return Err(format!("X11 error: {e:?}").into()),
                _ => {}
            }
        }
        Ok(out)
    }

    /// Copy the given parts of `image` to the window.
    pub fn present(
        &self,
        image: &Image<'static, 'static>,
        areas: &[Rectangle<i32, Physical>],
    ) -> Result<()> {
        let (width, height) = (image.width(), image.height());
        let stride = image.stride();
        // SAFETY: Pixman owns `stride * height` bytes at this address for as long
        // as `image` lives, and we hold a shared borrow of it for this function.
        // Nothing draws meanwhile: rendering needs `&mut` and happens on this thread.
        let pixels =
            unsafe { std::slice::from_raw_parts(image.data().cast::<u8>(), stride * height) };
        let bounds = Rectangle::from_size((width as i32, height as i32).into());

        for area in areas {
            let Some(area) = area.intersection(bounds).filter(|a| !a.is_empty()) else {
                continue;
            };
            // Non-negative and below u16::MAX: clipped to a u16-sized image.
            let (x, y) = (area.loc.x as usize, area.loc.y as usize);
            let (w, h) = (area.size.w as usize, area.size.h as usize);
            let rows_per_chunk = (MAX_CHUNK / (w * 4)).max(1);
            let mut row = y;
            while row < y + h {
                let rows = rows_per_chunk.min(y + h - row);
                let mut data = Vec::with_capacity(w * 4 * rows);
                for line in row..row + rows {
                    let start = line * stride + x * 4;
                    data.extend_from_slice(&pixels[start..start + w * 4]);
                }
                self.conn.put_image(
                    ImageFormat::Z_PIXMAP,
                    self.window,
                    self.gc,
                    w as u16,
                    rows as u16,
                    x as i16,
                    row as i16,
                    0,
                    24,
                    &data,
                )?;
                row += rows;
            }
        }
        Ok(())
    }
}
