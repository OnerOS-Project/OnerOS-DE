//! The panel as an X11 dock window.

use nix::errno::Errno;
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use oneros_core::appearance::Appearance;
use x11rb::connection::{Connection, RequestConnection as _};
use x11rb::protocol::Event;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use std::os::fd::AsFd as _;

use crate::Result;
use crate::clock::MinuteTimer;
use crate::view::{Span, View, Workspaces};

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_CLIENT_LIST,
        _NET_CURRENT_DESKTOP,
        _NET_NUMBER_OF_DESKTOPS,
        _NET_WM_DESKTOP,
        _NET_WM_STRUT_PARTIAL,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DOCK,
    }
}

struct Panel {
    conn: RustConnection,
    root: Window,
    window: Window,
    gc: Gcontext,
    atoms: Atoms,
    view: View,
}

/// Show the panel until the display goes away.
pub fn run(scale: f32, appearance: &Appearance) -> Result<()> {
    let timer = MinuteTimer::new()?;
    let mut panel = Panel::new(scale, appearance)?;
    panel.view.set_workspaces(panel.read_workspaces()?);
    panel.view.set_clock(timer.next()?);
    panel.view.draw_all();
    // Drawn before it is shown; the first expose event sends the picture.
    panel.conn.map_window(panel.window)?;
    eprintln!("oneros-panel: ready, font {}", panel.view.font());

    loop {
        let mut changed = false;
        while let Some(event) = panel.conn.poll_for_event()? {
            changed |= panel.handle(&event)?;
        }
        if changed {
            let workspaces = panel.read_workspaces()?;
            if let Some(span) = panel.view.set_workspaces(workspaces) {
                panel.upload(span)?;
            }
            // Replies read here may have brought events along with them.
            continue;
        }
        panel.conn.flush()?;
        let mut sources = [
            PollFd::new(panel.conn.stream().as_fd(), PollFlags::POLLIN),
            PollFd::new(timer.as_fd(), PollFlags::POLLIN),
        ];
        match poll(&mut sources, PollTimeout::NONE) {
            Ok(_) | Err(Errno::EINTR) => {}
            Err(error) => return Err(error.into()),
        }
        if sources[1].any() == Some(true)
            && let Some(span) = panel.view.set_clock(timer.next()?)
        {
            panel.upload(span)?;
        }
    }
}

impl Panel {
    fn new(scale: f32, appearance: &Appearance) -> Result<Self> {
        let (conn, screen) = x11rb::connect(None)?;
        let screen = &conn.setup().roots[screen];
        if screen.root_depth != 24 {
            return Err("only 24-bit screens are supported".into());
        }
        let root = screen.root;
        let pixels = screen.width_in_pixels.into();
        let view = View::new(pixels, scale, appearance).ok_or("invalid screen size")?;
        let (width, height) = view.size();
        let atoms = Atoms::new(&conn)?.reply()?;

        let window = conn.generate_id()?;
        let aux = CreateWindowAux::new()
            .event_mask(EventMask::EXPOSURE | EventMask::BUTTON_PRESS)
            // Keeps the content on the server when the window is not resized.
            .bit_gravity(Gravity::NORTH_WEST);
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            window,
            root,
            0,
            0,
            width.try_into()?,
            height.try_into()?,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &aux,
        )?;
        let gc = conn.generate_id()?;
        conn.create_gc(gc, window, &CreateGCAux::new().graphics_exposures(0))?;
        let dock = [atoms._NET_WM_WINDOW_TYPE_DOCK];
        let kind = atoms._NET_WM_WINDOW_TYPE;
        conn.change_property32(PropMode::REPLACE, window, kind, AtomEnum::ATOM, &dock)?;
        conn.change_property8(
            PropMode::REPLACE,
            window,
            AtomEnum::WM_CLASS,
            AtomEnum::STRING,
            b"oneros-panel\0oneros-panel\0",
        )?;
        let events = EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY;
        let watch = ChangeWindowAttributesAux::new().event_mask(events);
        conn.change_window_attributes(root, &watch)?;
        let panel = Self {
            conn,
            root,
            window,
            gc,
            atoms,
            view,
        };
        panel.reserve_space()?;
        Ok(panel)
    }

    fn reserve_space(&self) -> Result<()> {
        let (width, height) = self.view.size();
        let mut strut = [0; 12];
        (strut[2], strut[9]) = (height, width - 1);
        self.conn.change_property32(
            PropMode::REPLACE,
            self.window,
            self.atoms._NET_WM_STRUT_PARTIAL,
            AtomEnum::CARDINAL,
            &strut,
        )?;
        Ok(())
    }

    /// Returns whether the workspaces may have changed.
    fn handle(&mut self, event: &Event) -> Result<bool> {
        match event {
            Event::Expose(e) => self.upload(Span {
                x: e.x.into(),
                width: e.width.into(),
            })?,
            Event::ConfigureNotify(e) if e.window == self.root => {
                if u32::from(e.width) != self.view.size().0 {
                    self.view
                        .resize(e.width.into())
                        .ok_or("invalid screen size")?;
                    let (width, height) = self.view.size();
                    let size = ConfigureWindowAux::new().width(width).height(height);
                    self.conn.configure_window(self.window, &size)?;
                    self.reserve_space()?;
                    let all = self.view.draw_all();
                    self.upload(all)?;
                }
            }
            Event::ButtonPress(e) => {
                let Some(index) = self.view.workspace_at(e.event_x) else {
                    return Ok(false);
                };
                let Workspaces { count, current, .. } = *self.view.workspaces();
                let target = match e.detail {
                    1 => index,
                    4 => current.saturating_sub(1),
                    5 => (current + 1).min(count - 1),
                    _ => return Ok(false),
                };
                let data = [target, e.time, 0, 0, 0];
                let property = self.atoms._NET_CURRENT_DESKTOP;
                let message = ClientMessageEvent::new(32, self.root, property, data);
                let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
                self.conn.send_event(false, self.root, mask, message)?;
            }
            Event::PropertyNotify(e) => {
                return Ok([
                    self.atoms._NET_CLIENT_LIST,
                    self.atoms._NET_CURRENT_DESKTOP,
                    self.atoms._NET_NUMBER_OF_DESKTOPS,
                    self.atoms._NET_WM_DESKTOP,
                ]
                .contains(&e.atom));
            }
            _ => {}
        }
        Ok(false)
    }

    fn read(&self, window: Window, property: Atom) -> Result<Vec<u32>> {
        let request = self
            .conn
            .get_property(false, window, property, AtomEnum::ANY, 0, 1024)?;
        // Windows may vanish at any time.
        let reply = request.reply().ok();
        Ok(reply
            .and_then(|r| r.value32().map(Iterator::collect))
            .unwrap_or_default())
    }

    fn read_workspaces(&self) -> Result<Workspaces> {
        let first = |v: Vec<u32>| v.first().copied();
        let mut occupied = Vec::new();
        for client in self.read(self.root, self.atoms._NET_CLIENT_LIST)? {
            let watch = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
            self.conn
                .change_window_attributes(client, &watch)?
                .ignore_error();
            occupied.extend(first(self.read(client, self.atoms._NET_WM_DESKTOP)?));
        }
        occupied.sort_unstable();
        occupied.dedup();
        let count = first(self.read(self.root, self.atoms._NET_NUMBER_OF_DESKTOPS)?);
        let current = first(self.read(self.root, self.atoms._NET_CURRENT_DESKTOP)?);
        Ok(Workspaces {
            count: count.unwrap_or(1).clamp(1, 9),
            current: current.unwrap_or(0),
            occupied,
        })
    }

    /// Send part of the finished picture to the server.
    fn upload(&self, span: Span) -> Result<()> {
        let (total, height) = self.view.size();
        let (x, height) = (span.x as usize, height as usize);
        let width = span.width.min(total.saturating_sub(span.x)) as usize;
        let stride = total as usize * 4;
        // Requests are limited in size, so large areas go in strips.
        let rows = (self.conn.maximum_request_bytes() - 64) / (width * 4).max(1);
        let mut data = Vec::with_capacity(width * 4 * rows.min(height));
        for first in (0..height).step_by(rows.max(1)) {
            let count = rows.min(height - first);
            data.clear();
            for row in first..first + count {
                let start = row * stride + x * 4;
                for pixel in self.view.pixels()[start..start + width * 4]
                    .as_chunks::<4>()
                    .0
                {
                    data.extend([pixel[2], pixel[1], pixel[0], 0]);
                }
            }
            self.conn.put_image(
                ImageFormat::Z_PIXMAP,
                self.window,
                self.gc,
                width as u16,
                count as u16,
                x as i16,
                first as i16,
                0,
                24,
                &data,
            )?;
        }
        Ok(())
    }
}
