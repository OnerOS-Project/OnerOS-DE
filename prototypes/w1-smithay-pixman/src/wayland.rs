//! The guest side: Wayland protocol state, windows and focus.
//!
//! The handler structure follows Smithay's `smallvil` sample (MIT, Copyright (c)
//! 2017 Victor Berger and Victoria Brekenfeld).

use std::error::Error;
use std::ffi::OsString;
use std::sync::Arc;
use std::time::Instant;

use smithay::backend::input::{Axis, AxisSource, ButtonState, KeyState};
use smithay::backend::renderer::utils::on_commit_buffer_handler;
use smithay::desktop::{PopupKind, PopupManager, Space, Window, WindowSurfaceType};
use smithay::input::keyboard::{FilterResult, KeyboardHandle, XkbConfig};
use smithay::input::pointer::{
    AxisFrame, ButtonEvent, CursorImageStatus, MotionEvent, PointerHandle,
};
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::output::Output;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, LoopHandle, Mode, PostAction};
use smithay::reexports::wayland_server::backend::{ClientData, ClientId, DisconnectReason};
use smithay::reexports::wayland_server::protocol::{
    wl_buffer::WlBuffer, wl_seat::WlSeat, wl_surface::WlSurface,
};
use smithay::reexports::wayland_server::{Client, Display, DisplayHandle, Resource};
use smithay::utils::{Logical, Point, SERIAL_COUNTER, Serial};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    CompositorClientState, CompositorHandler, CompositorState, get_parent, is_sync_subsurface,
};
use smithay::wayland::output::{OutputHandler, OutputManagerState};
use smithay::wayland::selection::SelectionHandler;
use smithay::wayland::selection::data_device::{
    ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler,
    set_data_device_focus,
};
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState,
};
use smithay::wayland::shm::{ShmHandler, ShmState};
use smithay::wayland::socket::ListeningSocketSource;

use crate::App;
use crate::x11::Input;

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

pub struct Wayland {
    display: DisplayHandle,
    start: Instant,
    pub space: Space<Window>,
    popups: PopupManager,
    /// Something visible may have changed since the last frame.
    pub dirty: bool,
    pending: Vec<Input>,
    _seat: Seat<App>,
    keyboard: KeyboardHandle<App>,
    pointer: PointerHandle<App>,
    compositor: CompositorState,
    xdg_shell: XdgShellState,
    shm: ShmState,
    seats: SeatState<App>,
    data_device: DataDeviceState,
    _outputs: OutputManagerState,
}

#[derive(Default)]
struct ClientState(CompositorClientState);

impl ClientData for ClientState {
    fn initialized(&self, _: ClientId) {}
    fn disconnected(&self, _: ClientId, _: DisconnectReason) {}
}

impl Wayland {
    pub fn new(handle: &LoopHandle<'static, App>, output: &Output) -> Result<(Self, OsString)> {
        let display: Display<App> = Display::new()?;
        let dh = display.handle();
        let mut seats = SeatState::new();
        let mut seat = seats.new_wl_seat(&dh, "nested");
        let keyboard = seat.add_keyboard(XkbConfig::default(), 400, 25)?;
        let pointer = seat.add_pointer();
        output.create_global::<App>(&dh);
        let mut space = Space::default();
        space.map_output(output, (0, 0));

        let listener = ListeningSocketSource::new_auto()?;
        let socket = listener.socket_name().to_os_string();
        handle
            .insert_source(listener, |stream, _, app| {
                let data = Arc::new(ClientState::default());
                if let Err(error) = app.wayland.display.insert_client(stream, data) {
                    eprintln!("w1: client rejected: {error}");
                }
            })
            .map_err(|e| e.error)?;
        handle
            .insert_source(
                Generic::new(display, Interest::READ, Mode::Level),
                |_, display, app| {
                    // SAFETY: the display is only used through this reference and is
                    // not dropped before the event source that owns it.
                    unsafe { display.get_mut() }.dispatch_clients(app)?;
                    Ok(PostAction::Continue)
                },
            )
            .map_err(|e| e.error)?;

        let wayland = Self {
            start: Instant::now(),
            space,
            popups: PopupManager::default(),
            dirty: true,
            pending: Vec::new(),
            _seat: seat,
            keyboard,
            pointer,
            compositor: CompositorState::new::<App>(&dh),
            xdg_shell: XdgShellState::new::<App>(&dh),
            shm: ShmState::new::<App>(&dh, []),
            seats,
            data_device: DataDeviceState::new::<App>(&dh),
            _outputs: OutputManagerState::new_with_xdg_output::<App>(&dh),
            display: dh,
        };
        Ok((wayland, socket))
    }

    pub fn input(&mut self, input: Input) {
        self.pending.push(input);
    }

    pub fn flush(&mut self) {
        // A client that cannot be written to is disconnected by the library.
        if let Err(error) = self.display.flush_clients() {
            eprintln!("w1: flush failed: {error}");
        }
    }

    /// Tell clients that their last frame is on screen and they may draw again.
    pub fn frame_done(&mut self, output: &Output) {
        let time = self.start.elapsed();
        for window in self.space.elements() {
            window.send_frame(output, time, None, |_, _| Some(output.clone()));
        }
        self.space.refresh();
        self.popups.cleanup();
    }

    fn window_of(&self, surface: &WlSurface) -> Option<Window> {
        self.space
            .elements()
            .find(|w| w.toplevel().is_some_and(|t| t.wl_surface() == surface))
            .cloned()
    }

    fn surface_at(
        &self,
        position: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        let (window, location) = self.space.element_under(position)?;
        let (surface, offset) =
            window.surface_under(position - location.to_f64(), WindowSurfaceType::ALL)?;
        Some((surface, (offset + location).to_f64()))
    }
}

impl App {
    /// Deliver queued host input. Smithay needs the whole state for this.
    pub fn dispatch_input(&mut self) {
        for input in std::mem::take(&mut self.wayland.pending) {
            let serial = SERIAL_COUNTER.next_serial();
            match input {
                Input::Key {
                    code,
                    pressed,
                    time,
                } => {
                    let state = if pressed {
                        KeyState::Pressed
                    } else {
                        KeyState::Released
                    };
                    let keyboard = self.wayland.keyboard.clone();
                    // X11 and XKB number keys the same way.
                    let code = u32::from(code).into();
                    keyboard.input::<(), _>(self, code, state, serial, time, |_, _, _| {
                        FilterResult::Forward
                    });
                }
                Input::Motion { x, y, time } => {
                    let location = (x, y).into();
                    let under = self.wayland.surface_at(location);
                    let pointer = self.wayland.pointer.clone();
                    let event = MotionEvent {
                        location,
                        serial,
                        time,
                    };
                    pointer.motion(self, under, &event);
                    pointer.frame(self);
                }
                Input::Button {
                    button,
                    pressed,
                    time,
                } => self.button(button, pressed, serial, time),
            }
        }
    }

    fn button(&mut self, button: u8, pressed: bool, serial: Serial, time: u32) {
        let pointer = self.wayland.pointer.clone();
        // Linux input event codes for left, middle, right; X11 4 to 7 are scrolling.
        let code = match button {
            1 => 0x110,
            2 => 0x112,
            3 => 0x111,
            4..=7 => {
                if pressed {
                    let axis = if button < 6 {
                        Axis::Vertical
                    } else {
                        Axis::Horizontal
                    };
                    let sign = if button % 2 == 0 { -1 } else { 1 };
                    let frame = AxisFrame::new(time)
                        .source(AxisSource::Wheel)
                        .value(axis, f64::from(15 * sign))
                        .v120(axis, 120 * sign);
                    pointer.axis(self, frame);
                    pointer.frame(self);
                }
                return;
            }
            _ => return,
        };
        if pressed && !pointer.is_grabbed() {
            let window = self
                .wayland
                .space
                .element_under(pointer.current_location())
                .map(|(w, _)| w.clone());
            self.focus(window, serial);
        }
        let state = if pressed {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        };
        let event = ButtonEvent {
            button: code,
            state,
            serial,
            time,
        };
        pointer.button(self, &event);
        pointer.frame(self);
    }

    fn focus(&mut self, window: Option<Window>, serial: Serial) {
        match &window {
            Some(window) => self.wayland.space.raise_element(window, true),
            None => {
                for window in self.wayland.space.elements() {
                    window.set_activated(false);
                }
            }
        }
        for toplevel in self.wayland.space.elements().filter_map(Window::toplevel) {
            // The first configure must answer the client's first commit instead.
            if toplevel.is_initial_configure_sent() {
                toplevel.send_pending_configure();
            }
        }
        let surface = window.and_then(|w| w.toplevel().map(|t| t.wl_surface().clone()));
        let keyboard = self.wayland.keyboard.clone();
        keyboard.set_focus(self, surface, serial);
        self.wayland.dirty = true;
    }
}

impl CompositorHandler for App {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.wayland.compositor
    }

    #[expect(
        clippy::expect_used,
        reason = "every client is inserted with ClientState"
    )]
    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client
            .get_data::<ClientState>()
            .expect("client without ClientState")
            .0
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);
        self.wayland.dirty = true;
        if !is_sync_subsurface(surface) {
            let mut root = surface.clone();
            while let Some(parent) = get_parent(&root) {
                root = parent;
            }
            if let Some(window) = self.wayland.window_of(&root) {
                window.on_commit();
            }
        }
        if let Some(window) = self.wayland.window_of(surface)
            && let Some(toplevel) = window.toplevel()
            && !toplevel.is_initial_configure_sent()
        {
            toplevel.send_configure();
        }
        self.wayland.popups.commit(surface);
        if let Some(PopupKind::Xdg(popup)) = self.wayland.popups.find_popup(surface)
            && !popup.is_initial_configure_sent()
            && let Err(error) = popup.send_configure()
        {
            eprintln!("w1: popup configure failed: {error}");
        }
    }
}

impl XdgShellHandler for App {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.wayland.xdg_shell
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        let step = 32 * (self.wayland.space.elements().count() % 8) as i32;
        let window = Window::new_wayland_window(surface);
        self.wayland
            .space
            .map_element(window.clone(), (32 + step, 32 + step), true);
        self.focus(Some(window), SERIAL_COUNTER.next_serial());
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.wayland.window_of(surface.wl_surface()) {
            self.wayland.space.unmap_elem(&window);
        }
        let next = self.wayland.space.elements().next_back().cloned();
        self.focus(next, SERIAL_COUNTER.next_serial());
    }

    fn new_popup(&mut self, surface: PopupSurface, positioner: PositionerState) {
        surface.with_pending_state(|state| state.geometry = positioner.get_geometry());
        if let Err(error) = self.wayland.popups.track_popup(PopupKind::Xdg(surface)) {
            eprintln!("w1: popup ignored: {error}");
        }
    }

    fn reposition_request(
        &mut self,
        surface: PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        surface.with_pending_state(|state| {
            state.geometry = positioner.get_geometry();
            state.positioner = positioner;
        });
        surface.send_repositioned(token);
    }

    fn grab(&mut self, _: PopupSurface, _: WlSeat, _: Serial) {}
}

impl SeatHandler for App {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.wayland.seats
    }

    fn cursor_image(&mut self, _: &Seat<Self>, _: CursorImageStatus) {}

    fn focus_changed(&mut self, seat: &Seat<Self>, focused: Option<&WlSurface>) {
        let client = focused.and_then(|s| self.wayland.display.get_client(s.id()).ok());
        set_data_device_focus(&self.wayland.display, seat, client);
    }
}

impl BufferHandler for App {
    fn buffer_destroyed(&mut self, _: &WlBuffer) {}
}

impl ShmHandler for App {
    fn shm_state(&self) -> &ShmState {
        &self.wayland.shm
    }
}

impl SelectionHandler for App {
    type SelectionUserData = ();
}

impl DataDeviceHandler for App {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.wayland.data_device
    }
}

impl ClientDndGrabHandler for App {}
impl ServerDndGrabHandler for App {}
impl OutputHandler for App {}

smithay::delegate_compositor!(App);
smithay::delegate_shm!(App);
smithay::delegate_xdg_shell!(App);
smithay::delegate_seat!(App);
smithay::delegate_data_device!(App);
smithay::delegate_output!(App);
