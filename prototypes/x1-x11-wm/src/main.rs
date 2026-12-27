//! Prototype X1: a floating X11 window manager on x11rb.
//!
//! It answers one question: can the window manager die and come back without
//! taking applications with it? See `prototypes/README.md` for what is missing.

use std::collections::VecDeque;
use std::error::Error;

use oneros_core::color::{DEFAULT_ACCENT, Rgb};
use x11rb::CURRENT_TIME;
use x11rb::connection::Connection;
use x11rb::properties::{WmHints, WmSizeHints};
use x11rb::protocol::Event;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

const BORDER: u16 = 4;
const TITLE: u16 = 24;
/// Side of the square in the bottom right corner that starts a resize.
const GRIP: i16 = 16;
const MIN_SIZE: (u16, u16) = (80, 40);
const INACTIVE: Rgb = Rgb::new(0x33, 0x33, 0x33);

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        UTF8_STRING,
        WM_DELETE_WINDOW,
        WM_PROTOCOLS,
        WM_STATE,
        WM_TAKE_FOCUS,
        _NET_ACTIVE_WINDOW,
        _NET_CLIENT_LIST,
        _NET_CLOSE_WINDOW,
        _NET_FRAME_EXTENTS,
        _NET_SUPPORTED,
        _NET_SUPPORTING_WM_CHECK,
        _NET_WM_NAME,
    }
}

struct Client {
    window: Window,
    frame: Window,
    /// Position of the frame on the root window.
    x: i16,
    y: i16,
    /// Size of the client area.
    width: u16,
    height: u16,
    min: (u16, u16),
    title: Vec<u8>,
    can_delete: bool,
    take_focus: bool,
    /// ICCCM input hint: whether the window manager may set focus directly.
    input: bool,
}

impl Client {
    fn frame_size(&self) -> (u16, u16) {
        (self.width + 2 * BORDER, self.height + TITLE + BORDER)
    }
}

#[derive(Clone, Copy)]
enum DragKind {
    Move,
    Resize,
}

struct Drag {
    window: Window,
    kind: DragKind,
    pointer: (i16, i16),
    origin: (i16, i16),
    size: (u16, u16),
}

struct Wm {
    conn: RustConnection,
    root: Window,
    screen_size: (u16, u16),
    atoms: Atoms,
    gc: Gcontext,
    font: Font,
    clients: Vec<Client>,
    active: Option<Window>,
    drag: Option<Drag>,
}

fn pixel(color: Rgb) -> u32 {
    u32::from_be_bytes([0, color.r, color.g, color.b])
}

fn main() -> Result<()> {
    let (conn, screen) = x11rb::connect(None)?;
    let mut wm = Wm::new(conn, screen)?;
    wm.adopt_existing()?;
    println!("x1: ready, adopted {} window(s)", wm.clients.len());

    let mut queue = VecDeque::new();
    loop {
        wm.conn.flush()?;
        // Blocks until the server has something to say; there are no timers.
        queue.push_back(wm.conn.wait_for_event()?);
        while let Some(event) = wm.conn.poll_for_event()? {
            queue.push_back(event);
        }
        while let Some(event) = queue.pop_front() {
            // Only the newest pointer position in a burst matters.
            if matches!(event, Event::MotionNotify(_))
                && matches!(queue.front(), Some(Event::MotionNotify(_)))
            {
                continue;
            }
            wm.handle(event)?;
        }
    }
}

impl Wm {
    fn new(conn: RustConnection, screen: usize) -> Result<Self> {
        let atoms = Atoms::new(&conn)?.reply()?;
        let screen = &conn.setup().roots[screen];
        let (root, screen_size) = (
            screen.root,
            (screen.width_in_pixels, screen.height_in_pixels),
        );

        let mask = EventMask::SUBSTRUCTURE_REDIRECT
            | EventMask::SUBSTRUCTURE_NOTIFY
            | EventMask::STRUCTURE_NOTIFY;
        conn.change_window_attributes(root, &ChangeWindowAttributesAux::new().event_mask(mask))?
            .check()
            .map_err(|_| "another window manager is already running")?;

        let font = conn.generate_id()?;
        conn.open_font(font, b"fixed")?.check()?;
        let gc = conn.generate_id()?;
        let gc_aux = CreateGCAux::new().font(font).graphics_exposures(0);
        conn.create_gc(gc, root, &gc_aux)?;

        // EWMH: a child window that proves a window manager is alive.
        let check = conn.generate_id()?;
        let aux = CreateWindowAux::new().override_redirect(1);
        conn.create_window(
            0,
            check,
            root,
            -1,
            -1,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            0,
            &aux,
        )?;
        for window in [root, check] {
            conn.change_property32(
                PropMode::REPLACE,
                window,
                atoms._NET_SUPPORTING_WM_CHECK,
                AtomEnum::WINDOW,
                &[check],
            )?;
        }
        conn.change_property8(
            PropMode::REPLACE,
            check,
            atoms._NET_WM_NAME,
            atoms.UTF8_STRING,
            b"OnerOS X1",
        )?;
        conn.change_property32(
            PropMode::REPLACE,
            root,
            atoms._NET_SUPPORTED,
            AtomEnum::ATOM,
            &[
                atoms._NET_ACTIVE_WINDOW,
                atoms._NET_CLIENT_LIST,
                atoms._NET_CLOSE_WINDOW,
                atoms._NET_FRAME_EXTENTS,
                atoms._NET_SUPPORTING_WM_CHECK,
                atoms._NET_WM_NAME,
            ],
        )?;

        Ok(Self {
            conn,
            root,
            screen_size,
            atoms,
            gc,
            font,
            clients: Vec::new(),
            active: None,
            drag: None,
        })
    }

    /// Take over windows left by a previous window manager.
    fn adopt_existing(&mut self) -> Result<()> {
        let children = self.conn.query_tree(self.root)?.reply()?.children;
        for window in children {
            // Windows can vanish between the two requests; skip those.
            let Ok(attributes) = self.conn.get_window_attributes(window)?.reply() else {
                continue;
            };
            if !attributes.override_redirect && attributes.map_state == MapState::VIEWABLE {
                self.manage(window, true)?;
            }
        }
        Ok(())
    }

    fn index(&self, window: Window) -> Option<usize> {
        self.clients
            .iter()
            .position(|c| c.window == window || c.frame == window)
    }

    fn manage(&mut self, window: Window, adopting: bool) -> Result<()> {
        if self.index(window).is_some() {
            return Ok(());
        }
        let Ok(geometry) = self.conn.get_geometry(window)?.reply() else {
            return Ok(());
        };
        let hints = WmSizeHints::get_normal_hints(&self.conn, window)?
            .reply()
            .ok()
            .flatten();
        let min = hints.and_then(|h| h.min_size).map_or(MIN_SIZE, |(w, h)| {
            let clamp = |v: i32, low| u16::try_from(v).unwrap_or(low).max(low);
            (clamp(w, MIN_SIZE.0), clamp(h, MIN_SIZE.1))
        });
        let input = WmHints::get(&self.conn, window)?
            .reply()
            .ok()
            .flatten()
            .and_then(|h| h.input)
            .unwrap_or(true);
        let protocols = self.atoms_property(window, self.atoms.WM_PROTOCOLS)?;

        // Keep an existing or requested position; otherwise cascade.
        let placed = adopting || hints.is_some_and(|h| h.position.is_some());
        let (x, y) = if placed {
            (
                geometry.x.saturating_sub(BORDER as i16),
                geometry.y.saturating_sub(TITLE as i16),
            )
        } else {
            let step = 32 * (self.clients.len() % 8) as i16;
            (48 + step, 48 + step)
        };

        let mut client = Client {
            window,
            frame: self.conn.generate_id()?,
            x,
            y,
            width: geometry.width.max(1),
            height: geometry.height.max(1),
            min,
            title: self.title(window)?,
            can_delete: protocols.contains(&self.atoms.WM_DELETE_WINDOW),
            take_focus: protocols.contains(&self.atoms.WM_TAKE_FOCUS),
            input,
        };
        // Keep the title bar reachable.
        client.x = client.x.clamp(0, (self.screen_size.0 as i16 - 64).max(0));
        client.y = client
            .y
            .clamp(0, (self.screen_size.1 as i16 - TITLE as i16).max(0));

        let (frame_width, frame_height) = client.frame_size();
        self.conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            client.frame,
            self.root,
            client.x,
            client.y,
            frame_width,
            frame_height,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new().background_pixel(pixel(INACTIVE)),
        )?;
        // If this process dies, the server puts saved windows back on the root
        // window and maps them. This is what keeps applications alive.
        self.conn.change_save_set(SetMode::INSERT, window)?;
        self.conn
            .configure_window(window, &ConfigureWindowAux::new().border_width(0))?;
        self.conn
            .reparent_window(window, client.frame, BORDER as i16, TITLE as i16)?;
        // Selected only now, so that the unmap caused by reparenting is not
        // mistaken for the client withdrawing its window.
        self.conn.change_window_attributes(
            client.frame,
            &ChangeWindowAttributesAux::new().event_mask(
                EventMask::SUBSTRUCTURE_REDIRECT
                    | EventMask::SUBSTRUCTURE_NOTIFY
                    | EventMask::BUTTON_PRESS
                    | EventMask::BUTTON_RELEASE
                    | EventMask::BUTTON_MOTION
                    | EventMask::EXPOSURE,
            ),
        )?;
        self.conn.change_window_attributes(
            window,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )?;
        // Lets a click focus the window first and still reach the application.
        self.conn.grab_button(
            false,
            window,
            EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::BUTTON_MOTION,
            GrabMode::SYNC,
            GrabMode::ASYNC,
            x11rb::NONE,
            x11rb::NONE,
            ButtonIndex::ANY,
            ModMask::ANY,
        )?;
        self.conn.change_property32(
            PropMode::REPLACE,
            window,
            self.atoms._NET_FRAME_EXTENTS,
            AtomEnum::CARDINAL,
            &[BORDER, BORDER, TITLE, BORDER].map(u32::from),
        )?;
        self.set_wm_state(window, 1)?;
        self.conn.map_window(window)?;
        self.conn.map_window(client.frame)?;
        self.send_configure_notify(&client)?;
        self.clients.push(client);
        self.update_client_list()?;
        self.focus(window, CURRENT_TIME)
    }

    fn unmanage(&mut self, index: usize, destroyed: bool) -> Result<()> {
        let client = self.clients.remove(index);
        if !destroyed {
            let (x, y) = (client.x + BORDER as i16, client.y + TITLE as i16);
            self.conn.reparent_window(client.window, self.root, x, y)?;
            self.conn.change_save_set(SetMode::DELETE, client.window)?;
            self.set_wm_state(client.window, 0)?;
        }
        self.conn.destroy_window(client.frame)?;
        if self
            .drag
            .as_ref()
            .is_some_and(|d| d.window == client.window)
        {
            self.drag = None;
        }
        self.update_client_list()?;
        if self.active == Some(client.window) {
            self.active = None;
            match self.clients.last().map(|c| c.window) {
                Some(next) => self.focus(next, CURRENT_TIME)?,
                None => {
                    self.conn.set_input_focus(
                        InputFocus::POINTER_ROOT,
                        InputFocus::POINTER_ROOT,
                        CURRENT_TIME,
                    )?;
                    self.set_active_property(x11rb::NONE)?;
                }
            }
        }
        Ok(())
    }

    fn focus(&mut self, window: Window, time: Timestamp) -> Result<()> {
        let Some(index) = self.index(window) else {
            return Ok(());
        };
        let previous = self.active.replace(window);
        // The list is kept in stacking and focus order, most recent last.
        let client = self.clients.remove(index);
        self.conn.configure_window(
            client.frame,
            &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
        )?;
        if client.input {
            self.conn
                .set_input_focus(InputFocus::POINTER_ROOT, window, time)?;
        }
        if client.take_focus {
            self.send_protocol(window, self.atoms.WM_TAKE_FOCUS, time)?;
        }
        self.clients.push(client);
        if previous != Some(window) {
            if let Some(previous) = previous {
                self.draw(previous)?;
            }
            self.draw(window)?;
            self.set_active_property(window)?;
        }
        Ok(())
    }

    fn close(&self, window: Window) -> Result<()> {
        let Some(client) = self.index(window).map(|i| &self.clients[i]) else {
            return Ok(());
        };
        if client.can_delete {
            self.send_protocol(client.window, self.atoms.WM_DELETE_WINDOW, CURRENT_TIME)
        } else {
            self.conn.kill_client(client.window)?;
            Ok(())
        }
    }

    fn draw(&self, window: Window) -> Result<()> {
        let Some(client) = self.index(window).map(|i| &self.clients[i]) else {
            return Ok(());
        };
        let background = if self.active == Some(client.window) {
            DEFAULT_ACCENT
        } else {
            INACTIVE
        };
        self.conn.change_window_attributes(
            client.frame,
            &ChangeWindowAttributesAux::new().background_pixel(pixel(background)),
        )?;
        self.conn.clear_area(false, client.frame, 0, 0, 0, 0)?;
        let foreground = pixel(background.foreground());
        self.conn.change_gc(
            self.gc,
            &ChangeGCAux::new()
                .foreground(foreground)
                .background(pixel(background))
                .font(self.font),
        )?;
        let room = usize::from(client.width.saturating_sub(TITLE + 8) / 6).min(255);
        let text = &client.title[..client.title.len().min(room)];
        self.conn.image_text8(client.frame, self.gc, 8, 16, text)?;
        let right = client.frame_size().0 as i16;
        let line = |x1, y1, x2, y2| Segment { x1, y1, x2, y2 };
        self.conn.poly_segment(
            client.frame,
            self.gc,
            &[
                line(right - 17, 7, right - 8, 16),
                line(right - 17, 16, right - 8, 7),
            ],
        )?;
        Ok(())
    }

    fn handle(&mut self, event: Event) -> Result<()> {
        match event {
            Event::MapRequest(e) => {
                let attributes = self.conn.get_window_attributes(e.window)?.reply();
                if attributes.is_ok_and(|a| !a.override_redirect) {
                    self.manage(e.window, false)?;
                }
            }
            Event::ConfigureRequest(e) => self.configure_request(&e)?,
            Event::UnmapNotify(e) => {
                // From the frame: the window was really unmapped. From the root
                // window: only a synthetic event means withdrawal (ICCCM 4.1.4).
                let synthetic = e.response_type & 0x80 != 0;
                if (e.event != self.root || synthetic)
                    && let Some(i) = self.clients.iter().position(|c| c.window == e.window)
                {
                    self.unmanage(i, false)?;
                }
            }
            Event::DestroyNotify(e) => {
                if let Some(i) = self.clients.iter().position(|c| c.window == e.window) {
                    self.unmanage(i, true)?;
                }
            }
            Event::ConfigureNotify(e) if e.window == self.root => {
                self.screen_size = (e.width, e.height);
            }
            Event::PropertyNotify(e) => {
                if (e.atom == self.atoms._NET_WM_NAME || e.atom == AtomEnum::WM_NAME.into())
                    && let Some(i) = self.index(e.window)
                {
                    self.clients[i].title = self.title(e.window)?;
                    self.draw(e.window)?;
                }
            }
            Event::Expose(e) if e.count == 0 => self.draw(e.window)?,
            Event::ButtonPress(e) => self.button_press(&e)?,
            Event::MotionNotify(e) => self.pointer_motion(e.root_x, e.root_y)?,
            Event::ButtonRelease(_) => {
                if let Some(drag) = self.drag.take()
                    && let Some(i) = self.index(drag.window)
                {
                    self.send_configure_notify(&self.clients[i])?;
                }
            }
            Event::ClientMessage(e) => {
                if e.type_ == self.atoms._NET_ACTIVE_WINDOW {
                    self.focus(e.window, CURRENT_TIME)?;
                } else if e.type_ == self.atoms._NET_CLOSE_WINDOW {
                    self.close(e.window)?;
                }
            }
            // Expected when a window disappears while we are talking about it.
            Event::Error(e) => eprintln!("x1: X11 error: {e:?}"),
            _ => {}
        }
        Ok(())
    }

    fn configure_request(&mut self, e: &ConfigureRequestEvent) -> Result<()> {
        let Some(i) = self.index(e.window) else {
            let aux = ConfigureWindowAux::from_configure_request(e);
            self.conn.configure_window(e.window, &aux)?;
            return Ok(());
        };
        let client = &mut self.clients[i];
        if e.value_mask.contains(ConfigWindow::X) {
            client.x = e.x.saturating_sub(BORDER as i16);
        }
        if e.value_mask.contains(ConfigWindow::Y) {
            client.y = e.y.saturating_sub(TITLE as i16);
        }
        if e.value_mask.contains(ConfigWindow::WIDTH) {
            client.width = e.width.max(1);
        }
        if e.value_mask.contains(ConfigWindow::HEIGHT) {
            client.height = e.height.max(1);
        }
        self.apply_geometry(i)
    }

    fn button_press(&mut self, e: &ButtonPressEvent) -> Result<()> {
        let Some(i) = self.index(e.event) else {
            return Ok(());
        };
        let client = &self.clients[i];
        let (window, on_frame) = (client.window, e.event == client.frame);
        let (width, height) = client.frame_size();
        let (origin, size) = ((client.x, client.y), (client.width, client.height));
        self.focus(window, e.time)?;

        let alt_drag = !on_frame && e.state.contains(KeyButMask::MOD1);
        if !on_frame {
            // Release the frozen pointer; pass on every click we do not use.
            let mode = if alt_drag {
                Allow::ASYNC_POINTER
            } else {
                Allow::REPLAY_POINTER
            };
            self.conn.allow_events(mode, e.time)?;
        }
        if e.detail != u8::from(ButtonIndex::M1) || !(on_frame || alt_drag) {
            return Ok(());
        }
        let in_title = on_frame && e.event_y < TITLE as i16;
        if in_title && e.event_x >= width as i16 - TITLE as i16 {
            return self.close(window);
        }
        let in_grip =
            on_frame && e.event_x >= width as i16 - GRIP && e.event_y >= height as i16 - GRIP;
        if in_title || in_grip || alt_drag {
            self.drag = Some(Drag {
                window,
                kind: if in_grip {
                    DragKind::Resize
                } else {
                    DragKind::Move
                },
                pointer: (e.root_x, e.root_y),
                origin,
                size,
            });
        }
        Ok(())
    }

    fn pointer_motion(&mut self, x: i16, y: i16) -> Result<()> {
        let Some(drag) = &self.drag else {
            return Ok(());
        };
        let Some(i) = self.index(drag.window) else {
            return Ok(());
        };
        let (dx, dy) = (
            x.saturating_sub(drag.pointer.0),
            y.saturating_sub(drag.pointer.1),
        );
        let client = &mut self.clients[i];
        match drag.kind {
            DragKind::Move => {
                client.x = drag.origin.0.saturating_add(dx);
                client.y = drag.origin.1.saturating_add(dy);
            }
            DragKind::Resize => {
                client.width = drag.size.0.saturating_add_signed(dx).max(client.min.0);
                client.height = drag.size.1.saturating_add_signed(dy).max(client.min.1);
            }
        }
        self.apply_geometry(i)
    }

    fn apply_geometry(&self, index: usize) -> Result<()> {
        let client = &self.clients[index];
        let (width, height) = client.frame_size();
        self.conn.configure_window(
            client.frame,
            &ConfigureWindowAux::new()
                .x(i32::from(client.x))
                .y(i32::from(client.y))
                .width(u32::from(width))
                .height(u32::from(height)),
        )?;
        self.conn.configure_window(
            client.window,
            &ConfigureWindowAux::new()
                .width(u32::from(client.width))
                .height(u32::from(client.height)),
        )?;
        self.send_configure_notify(client)
    }

    /// Clients see positions relative to the frame, so tell them the real one.
    fn send_configure_notify(&self, client: &Client) -> Result<()> {
        let event = ConfigureNotifyEvent {
            response_type: CONFIGURE_NOTIFY_EVENT,
            sequence: 0,
            event: client.window,
            window: client.window,
            above_sibling: x11rb::NONE,
            x: client.x.saturating_add(BORDER as i16),
            y: client.y.saturating_add(TITLE as i16),
            width: client.width,
            height: client.height,
            border_width: 0,
            override_redirect: false,
        };
        self.conn
            .send_event(false, client.window, EventMask::STRUCTURE_NOTIFY, event)?;
        Ok(())
    }

    fn send_protocol(&self, window: Window, protocol: Atom, time: Timestamp) -> Result<()> {
        let event = ClientMessageEvent::new(
            32,
            window,
            self.atoms.WM_PROTOCOLS,
            [protocol, time, 0, 0, 0],
        );
        self.conn
            .send_event(false, window, EventMask::NO_EVENT, event)?;
        Ok(())
    }

    fn atoms_property(&self, window: Window, property: Atom) -> Result<Vec<Atom>> {
        let reply = self
            .conn
            .get_property(false, window, property, AtomEnum::ATOM, 0, 64)?
            .reply();
        Ok(reply
            .ok()
            .and_then(|r| r.value32().map(Iterator::collect))
            .unwrap_or_default())
    }

    /// Window title as Latin-1, which is all that core X11 fonts can draw.
    fn title(&self, window: Window) -> Result<Vec<u8>> {
        for (property, utf8) in [
            (self.atoms._NET_WM_NAME, true),
            (AtomEnum::WM_NAME.into(), false),
        ] {
            let reply = self
                .conn
                .get_property(false, window, property, AtomEnum::ANY, 0, 256)?
                .reply();
            if let Ok(reply) = reply
                && !reply.value.is_empty()
            {
                return Ok(if utf8 {
                    String::from_utf8_lossy(&reply.value)
                        .chars()
                        .map(|c| u8::try_from(c).unwrap_or(b'?'))
                        .collect()
                } else {
                    reply.value
                });
            }
        }
        Ok(b"(untitled)".to_vec())
    }

    fn set_wm_state(&self, window: Window, state: u32) -> Result<()> {
        let property = self.atoms.WM_STATE;
        self.conn.change_property32(
            PropMode::REPLACE,
            window,
            property,
            property,
            &[state, x11rb::NONE],
        )?;
        Ok(())
    }

    fn set_active_property(&self, window: Window) -> Result<()> {
        self.conn.change_property32(
            PropMode::REPLACE,
            self.root,
            self.atoms._NET_ACTIVE_WINDOW,
            AtomEnum::WINDOW,
            &[window],
        )?;
        Ok(())
    }

    fn update_client_list(&self) -> Result<()> {
        let windows: Vec<_> = self.clients.iter().map(|c| c.window).collect();
        self.conn.change_property32(
            PropMode::REPLACE,
            self.root,
            self.atoms._NET_CLIENT_LIST,
            AtomEnum::WINDOW,
            &windows,
        )?;
        Ok(())
    }
}
