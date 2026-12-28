//! Event handling. Handlers change the shared [`Desktop`] model; once all
//! pending events are handled, [`Wm::sync`] makes the screen match it.

use std::collections::{HashMap, VecDeque};
use std::os::fd::AsFd as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use nix::errno::Errno;
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use oneros_core::appearance::Appearance;
use oneros_core::desktop::{self, Desktop, Monitor, Switch};
use oneros_core::geometry::{Extents, Rect, Sides, SizeLimits, Strut, place, work_area};
use oneros_core::settings;
use oneros_core::snap::{Direction, Place, Zone};
use x11rb::connection::{Connection, RequestConnection as _};
use x11rb::protocol::randr::{self, ConnectionExt as _};
use x11rb::protocol::xproto::*;
use x11rb::protocol::{ErrorKind, Event};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::Result;
use crate::cutout::Cutouts;
use crate::frame::{self, Around, Decoration, Kind, Look, Painter, Part};
use crate::idle::Idle;
use crate::keys::{Action, Keys, Step};
use crate::launch::Launcher;
use crate::popups::{self, Popups};
use crate::props::{Atoms, Props};
use crate::scene::Scene;

const WORKSPACES: usize = 4;
const DOUBLE_CLICK_MS: u32 = 400;
/// Pointer movement, in pixels, that turns a click into a drag.
const DRAG_THRESHOLD: i32 = 4;
/// How long the windows behind may take to draw themselves again before the
/// corners of frames are matched with them for good.
const SETTLE: Duration = Duration::from_millis(80);
/// The same for applications that are slow to draw their window at the start.
const LAST_LOOK: Duration = Duration::from_secs(1);
/// Smallest content of a framed window, so that its title bar stays usable.
const MIN_CONTENT: (i32, i32) = (80, 20);

const NORMAL_STATE: u32 = 1;
const ICONIC_STATE: u32 = 3;

/// Property values as last written, to avoid writing them again.
type Written = HashMap<Atom, Vec<u32>>;

struct Client {
    window: Window,
    frame: Window,
    /// Lie in the frame above the content, see [`Painter::shape`].
    corners: [Window; 2],
    /// Invisible and larger than the frame, so that its thin edges can be
    /// grabbed.
    grip: Window,
    /// Whether the edges can be grabbed and the corners are round.
    grabbed: bool,
    title: String,
    limits: SizeLimits,
    static_gravity: bool,
    decoration: Decoration,
    /// `_NET_WM_STATE` entries that this window manager does not act on.
    other_states: Vec<Atom>,

    // What the X server was last told:
    rect: Rect,
    extents: Option<Extents>,
    look: Option<Look>,
    visible: Option<bool>,
    window_mapped: bool,
    cursor: Part,
    written: Written,

    /// Unmap events still to come that we caused ourselves.
    expected_unmaps: u32,
    /// The application asked for a geometry and must be told the outcome.
    answer: bool,
    /// Whether the server keeps the whole content, for pictures of it.
    kept: bool,
    /// Colours at the corners, as last seen.
    around: Around,
}

/// A window that stays where it is, without a frame: a panel, dock or wallpaper.
struct Fixture {
    window: Window,
    background: bool,
    struts: Vec<Strut>,
    /// Place of a panel that goes out of the way of windows.
    bar: Option<Rect>,
    /// Whether a window needs it, as last told.
    touched: Option<bool>,
}

enum DragKind {
    Move,
    Resize(Sides),
}

struct Drag {
    window: Window,
    kind: DragKind,
    /// Zero if unknown.
    button: Button,
    pointer: (i32, i32),
    /// Where the pointer is now.
    at: (i32, i32),
    /// Frame geometry at the start.
    start: Rect,
    moving: bool,
    /// Where the window goes if it is dropped now.
    target: Option<Place>,
}

pub struct Wm {
    conn: RustConnection,
    root: Window,
    /// Proves to applications that a window manager runs; also holds the focus
    /// when no window does.
    check: Window,
    atoms: Atoms,
    painter: Painter,
    settings: Option<PathBuf>,
    keys: Keys,
    has_monitors: bool,

    desktop: Desktop<Window>,
    /// In the order in which they appeared.
    clients: Vec<Client>,
    fixtures: Vec<Fixture>,
    cutouts: Cutouts,
    popups: Popups,
    launcher: Launcher,
    /// Until the screen is locked, and until the screensaver starts.
    idle: Idle,
    saver: Idle,
    /// Something moved, so the corners need another look, now and once more.
    moved: bool,
    settled_at: Option<Instant>,
    /// Whether to look once more after that.
    last_look: bool,

    queue: VecDeque<Event>,
    drag: Option<Drag>,
    pressed: Option<(Window, Part)>,
    last_click: Option<(Window, Timestamp)>,
    /// What the switch started with, which says which key is held.
    switching: Option<Switch>,
    switch_everywhere: bool,
    snapping: bool,
    /// A window that was just snapped with the keyboard. Once the key is up, the
    /// other half is offered.
    offering: Option<Window>,
    /// Shows where a dragged window would go.
    scene: Scene,

    focused: Option<Window>,
    stacking: Vec<Window>,
    written: Written,
}

fn publish(
    props: &Props,
    written: &mut Written,
    window: Window,
    property: Atom,
    kind: impl Into<Atom>,
    values: Vec<u32>,
) -> Result<()> {
    if written.get(&property) != Some(&values) {
        props.write32(window, property, kind, &values)?;
        written.insert(property, values);
    }
    Ok(())
}

/// Limit a geometry to what X11 can express.
fn sane(rect: Rect) -> Rect {
    let limit = i32::from(i16::MAX);
    Rect {
        x: rect.x.clamp(-limit, limit),
        y: rect.y.clamp(-limit, limit),
        width: rect.width.clamp(1, limit),
        height: rect.height.clamp(1, limit),
    }
}

fn appearance(settings: Option<&Path>) -> Appearance {
    settings::appearance("oneros-wm", settings)
}

impl Wm {
    /// `settings` is the file with the accent, unless it is the user's own.
    pub fn new(settings: Option<PathBuf>) -> Result<Self> {
        let (conn, screen) = x11rb::connect(None)?;
        let root = conn.setup().roots[screen].root;
        let atoms = Atoms::new(&conn)?.reply()?;
        let mask = EventMask::SUBSTRUCTURE_REDIRECT
            | EventMask::SUBSTRUCTURE_NOTIFY
            | EventMask::STRUCTURE_NOTIFY
            | EventMask::PROPERTY_CHANGE;
        conn.change_window_attributes(root, &ChangeWindowAttributesAux::new().event_mask(mask))?
            .check()
            .map_err(|_| "another window manager is already running")?;

        let has_monitors = conn
            .extension_information(randr::X11_EXTENSION_NAME)?
            .is_some()
            && conn
                .randr_query_version(1, 5)?
                .reply()
                .is_ok_and(|v| (v.major_version, v.minor_version) >= (1, 5));
        if has_monitors {
            conn.randr_select_input(root, randr::NotifyMask::SCREEN_CHANGE)?;
        }

        let check = conn.generate_id()?;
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
            &CreateWindowAux::new()
                .override_redirect(1)
                .event_mask(EventMask::PROPERTY_CHANGE),
        )?;
        conn.map_window(check)?;

        let look = appearance(settings.as_deref());
        let painter = Painter::new(&conn, root, &look)?;
        conn.change_window_attributes(
            root,
            &ChangeWindowAttributesAux::new().cursor(painter.cursor(Part::Nothing)),
        )?;
        let keys = Keys::read(&conn, WORKSPACES)?;
        keys.grab(&conn, root)?;
        let cutouts = Cutouts::new(&conn, screen)?;
        let idle = Idle::new(&conn, look.lock_after)?;
        let saver = Idle::new(&conn, look.saver_after)?;
        let mut wm = Self {
            scene: Scene::new(&conn, &conn.setup().roots[screen])?,
            offering: None,
            switch_everywhere: look.switch_everywhere,
            snapping: look.snapping,
            conn,
            root,
            check,
            atoms,
            painter,
            settings,
            keys,
            has_monitors,
            desktop: Desktop::new(WORKSPACES, Vec::new()),
            clients: Vec::new(),
            fixtures: Vec::new(),
            cutouts,
            popups: Popups::default(),
            launcher: Launcher::default(),
            idle,
            saver,
            moved: false,
            settled_at: None,
            last_look: false,
            queue: VecDeque::new(),
            drag: None,
            pressed: None,
            last_click: None,
            switching: None,
            focused: None,
            stacking: Vec::new(),
            written: Written::new(),
        };
        wm.update_monitors()?;
        wm.adopt_existing()?;
        wm.uncover()?;
        wm.announce()?;
        wm.sync()?;
        Ok(wm)
    }

    /// After the shortcut for a shell that hangs, nothing may cover the screen:
    /// perhaps it was an application that did not let go of it.
    fn uncover(&mut self) -> Result<()> {
        let (name, kind) = (self.atoms._ONEROS_RESCUED, AtomEnum::ANY);
        let rescued = self
            .conn
            .get_property(true, self.root, name, kind, 0, 1)?
            .reply()?;
        if rescued.type_ != x11rb::NONE {
            let covers = |id: &Window| self.desktop.window(*id).is_some_and(|w| w.fullscreen);
            let all: Vec<Window> = self.clients.iter().map(|c| c.window).collect();
            for window in all.into_iter().filter(covers).collect::<Vec<_>>() {
                self.desktop.minimize(window);
            }
        }
        Ok(())
    }

    pub fn run(mut self) -> Result<()> {
        self.conn.flush()?;
        oneros_core::note!("oneros-wm: ready, {} window(s)", self.clients.len());
        loop {
            while let Some(event) = self.conn.poll_for_event()? {
                self.queue.push_back(event);
            }
            if self.queue.is_empty() {
                self.wait()?;
            }
            while let Some(event) = self.queue.pop_front() {
                // Only the newest pointer position in a burst matters.
                if matches!(event, Event::MotionNotify(_))
                    && matches!(self.queue.front(), Some(Event::MotionNotify(_)))
                {
                    continue;
                }
                self.handle(event)?;
            }
            if self
                .idle
                .again
                .take_if(|at| *at <= Instant::now())
                .is_some()
                && self.idle.lasts(&self.conn)?
            {
                self.nobody_there();
            }
            let again = self.saver.again.take_if(|at| *at <= Instant::now());
            if again.is_some() && self.saver.lasts(&self.conn)? {
                self.start_saver();
            }
            self.sync()?;
            self.cutouts.update(&self.conn)?;
            self.match_corners()?;
            self.conn.flush()?;
        }
    }

    /// Smooth the corners of frames with what lies behind them now.
    fn match_corners(&mut self) -> Result<()> {
        let settled = self
            .settled_at
            .take_if(|at| *at <= Instant::now())
            .is_some();
        if std::mem::take(&mut self.moved) {
            self.settled_at = Some(Instant::now() + SETTLE);
            self.last_look = true;
        } else if !settled {
            return Ok(());
        } else if std::mem::take(&mut self.last_look) {
            self.settled_at = Some(Instant::now() + LAST_LOOK);
        }
        let screen = self.conn.get_geometry(self.root)?.reply()?;
        let screen = (screen.width.into(), screen.height.into());
        for client in &mut self.clients {
            if client.visible != Some(true) || !client.grabbed {
                continue;
            }
            let around = self
                .painter
                .look_around(&self.conn, self.root, screen, client.rect)?;
            if around != client.around
                && let Some(look) = &mut client.look
            {
                client.around = around;
                look.around = around;
                let windows = (client.frame, client.corners);
                let size = (client.rect.width, client.rect.height);
                self.painter.draw(&self.conn, windows, size, look)?;
            }
        }
        Ok(())
    }

    /// Sleep until the server has something to say. There is only a time limit
    /// while a transparent window is changing, or a full screen puts off locking.
    fn wait(&self) -> Result<()> {
        let ours = self.settled_at.into_iter().chain(self.idle.again);
        let ours = ours.chain(self.saver.again);
        let due = self.cutouts.due().into_iter().chain(ours).min();
        let timeout = due.map_or(PollTimeout::NONE, |due| {
            // Rounded up, or we would wake just before the time.
            let wait = due.saturating_duration_since(Instant::now()) + Duration::from_millis(1);
            PollTimeout::try_from(wait).unwrap_or(PollTimeout::MAX)
        });
        let mut sources = [PollFd::new(self.conn.stream().as_fd(), PollFlags::POLLIN)];
        match poll(&mut sources, timeout) {
            Ok(_) | Err(Errno::EINTR) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    fn lock_screen(&mut self) {
        match oneros_core::lock::command() {
            Ok(words) => self.launcher.run(&words),
            Err(problem) => oneros_core::note!("oneros-wm: cannot lock: {problem}"),
        }
    }

    fn watches(&self) -> bool {
        let active = self.desktop.active().and_then(|w| self.desktop.window(w));
        active.is_some_and(|window| window.fullscreen)
    }

    /// Lock, but not in the middle of a film.
    fn nobody_there(&mut self) {
        if self.watches() {
            self.idle.put_off();
        } else {
            self.lock_screen();
        }
    }

    fn start_saver(&mut self) {
        if self.watches() {
            return self.saver.put_off();
        }
        match oneros_core::lock::saver_command() {
            Ok(words) => self.launcher.run(&words),
            Err(problem) => oneros_core::note!("oneros-wm: no screensaver: {problem}"),
        }
    }

    fn props(&self) -> Props<'_> {
        Props {
            conn: &self.conn,
            atoms: &self.atoms,
        }
    }

    /// Tell applications what this window manager supports.
    fn announce(&mut self) -> Result<()> {
        let props = self.props();
        for window in [self.root, self.check] {
            let property = self.atoms._NET_SUPPORTING_WM_CHECK;
            props.write32(window, property, AtomEnum::WINDOW, &[self.check])?;
        }
        self.conn.change_property8(
            PropMode::REPLACE,
            self.check,
            self.atoms._NET_WM_NAME,
            self.atoms.UTF8_STRING,
            b"OnerOS",
        )?;
        for (property, kind, values) in [
            (
                self.atoms._NET_SUPPORTED,
                AtomEnum::ATOM,
                self.atoms.supported(),
            ),
            (
                self.atoms._NET_NUMBER_OF_DESKTOPS,
                AtomEnum::CARDINAL,
                vec![WORKSPACES as u32],
            ),
            (
                self.atoms._NET_DESKTOP_VIEWPORT,
                AtomEnum::CARDINAL,
                vec![0; 2 * WORKSPACES],
            ),
        ] {
            props.write32(self.root, property, kind, &values)?;
        }
        Ok(())
    }

    /// Take over the windows left by a previous window manager. Its properties
    /// say how they were arranged.
    fn adopt_existing(&mut self) -> Result<()> {
        let props = self.props();
        let workspace = props.read32(self.root, self.atoms._NET_CURRENT_DESKTOP, 1)?;
        let active = props.read32(self.root, self.atoms._NET_ACTIVE_WINDOW, 1)?;
        let order = props.read32(self.root, self.atoms._NET_CLIENT_LIST_STACKING, 4096)?;
        let mut windows = self.conn.query_tree(self.root)?.reply()?.children;
        windows.sort_by_key(|w| order.iter().position(|o| o == w));

        if let Some(&workspace) = workspace.first() {
            self.desktop.switch_workspace(workspace as usize);
        }
        for window in windows {
            // Windows can vanish between the two requests; skip those.
            let Ok(attributes) = self.conn.get_window_attributes(window)?.reply() else {
                continue;
            };
            let state = self.props().read32(window, self.atoms.WM_STATE, 1)?;
            let wanted =
                attributes.map_state != MapState::UNMAPPED || state.first() == Some(&ICONIC_STATE);
            if wanted {
                self.manage(window, &attributes)?;
            }
        }
        if let Some(&active) = active.first()
            && self.desktop.visible(active)
        {
            self.desktop.activate(active);
        }
        Ok(())
    }

    fn client(&mut self, window: Window) -> Option<&mut Client> {
        self.clients
            .iter_mut()
            .find(|c| c.window == window || c.frame == window)
    }

    fn manage(&mut self, window: Window, attributes: &GetWindowAttributesReply) -> Result<()> {
        if attributes.override_redirect {
            if attributes.map_state != MapState::UNMAPPED {
                self.cutouts.add(&self.conn, window, window)?;
            }
            return Ok(());
        }
        if self.client(window).is_some() || self.fixtures.iter().any(|f| f.window == window) {
            return Ok(());
        }
        let props = self.props();
        let kinds = props.read32(window, self.atoms._NET_WM_WINDOW_TYPE, 16)?;
        let background = kinds.contains(&self.atoms._NET_WM_WINDOW_TYPE_DESKTOP);
        if background || kinds.contains(&self.atoms._NET_WM_WINDOW_TYPE_DOCK) {
            return self.add_fixture(window, background);
        }
        let Ok(geometry) = self.conn.get_geometry(window)?.reply() else {
            return Ok(());
        };

        // Before reading, so that no later change is missed.
        self.conn.change_window_attributes(
            window,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )?;
        let normal = props.normal(window)?;
        let states = props.read32(window, self.atoms._NET_WM_STATE, 32)?;
        let known = [
            self.atoms._NET_WM_STATE_FULLSCREEN,
            self.atoms._NET_WM_STATE_HIDDEN,
            self.atoms._NET_WM_STATE_MAXIMIZED_HORZ,
            self.atoms._NET_WM_STATE_MAXIMIZED_VERT,
        ];
        let decoration = if kinds.contains(&self.atoms._NET_WM_WINDOW_TYPE_SPLASH) {
            Decoration::None
        } else {
            props.decoration(window)?
        };
        let extents = decoration.extents(self.painter.kind, false);

        let parent = props.transient_for(window)?.filter(|&p| p != window);
        let content = Rect::new(
            geometry.x.into(),
            geometry.y.into(),
            geometry.width.into(),
            geometry.height.into(),
        );
        let restored = props.read32(window, self.atoms._ONEROS_FLOATING, 5)?;
        let floating = if let [x, y, width, height, ..] = restored[..] {
            Rect::new(
                x.cast_signed(),
                y.cast_signed(),
                width.cast_signed(),
                height.cast_signed(),
            )
        } else {
            let positioned = normal.positioned || attributes.map_state != MapState::UNMAPPED;
            let mut wanted = extents.outer(content);
            if positioned && !normal.static_gravity {
                (wanted.x, wanted.y) = (content.x, content.y);
            }
            self.choose_place(wanted, positioned, parent, normal.limits.resizable())?
        };

        let workspace = match parent.and_then(|p| self.desktop.window(p)) {
            Some(parent) => Some(parent.workspace),
            None => props
                .read32(window, self.atoms._NET_WM_DESKTOP, 1)?
                .first()
                .map(|&w| w as usize)
                .filter(|&w| w < WORKSPACES),
        };
        let minimized = states.contains(&self.atoms._NET_WM_STATE_HIDDEN)
            || (attributes.map_state == MapState::UNMAPPED && props.starts_minimized(window)?);
        let model = desktop::Window {
            maximized: states.contains(&self.atoms._NET_WM_STATE_MAXIMIZED_HORZ)
                && states.contains(&self.atoms._NET_WM_STATE_MAXIMIZED_VERT),
            fullscreen: states.contains(&self.atoms._NET_WM_STATE_FULLSCREEN),
            minimized,
            parent,
            // Counted from one; zero means none.
            snapped: restored
                .get(4)
                .and_then(|number| Zone::ALL.into_iter().find(|z| z.number() == *number)),
            application: props.application(window)?,
            ..desktop::Window::new(
                window,
                sane(floating),
                workspace.unwrap_or(self.desktop.workspace()),
            )
        };

        let title = props.title(window)?;
        let frame = self.conn.generate_id()?;
        // Everything visible about the frame is set by the next sync.
        self.conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            frame,
            self.root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new(),
        )?;
        // If this process dies, the server puts saved windows back on the root
        // window and maps them. This is what keeps applications alive.
        self.conn.change_save_set(SetMode::INSERT, window)?;
        self.conn
            .configure_window(window, &ConfigureWindowAux::new().border_width(0))?;
        self.conn.reparent_window(window, frame, 0, 0)?;
        let corners = [self.conn.generate_id()?, self.conn.generate_id()?];
        for corners in corners {
            self.conn.create_window(
                x11rb::COPY_DEPTH_FROM_PARENT,
                corners,
                frame,
                0,
                0,
                1,
                1,
                0,
                WindowClass::INPUT_OUTPUT,
                0,
                &CreateWindowAux::new(),
            )?;
        }
        let grip = self.conn.generate_id()?;
        let pointer =
            EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
        self.conn.create_window(
            0,
            grip,
            self.root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            0,
            &CreateWindowAux::new()
                .override_redirect(1)
                .event_mask(pointer),
        )?;
        // Selected only now, so that the unmap caused by reparenting is not
        // mistaken for the application withdrawing its window.
        self.conn.change_window_attributes(
            frame,
            &ChangeWindowAttributesAux::new().event_mask(
                EventMask::SUBSTRUCTURE_REDIRECT
                    | EventMask::SUBSTRUCTURE_NOTIFY
                    | pointer
                    | EventMask::EXPOSURE,
            ),
        )?;
        self.conn.change_window_attributes(
            window,
            &ChangeWindowAttributesAux::new()
                .event_mask(EventMask::PROPERTY_CHANGE)
                // Otherwise every movement over the content would wake us up.
                .do_not_propogate_mask(EventMask::POINTER_MOTION),
        )?;
        // Lets a click activate the window first and still reach the application.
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

        self.clients.push(Client {
            window,
            frame,
            corners,
            grip,
            grabbed: false,
            title,
            limits: normal.limits,
            static_gravity: normal.static_gravity,
            decoration,
            other_states: states.into_iter().filter(|s| !known.contains(s)).collect(),
            rect: Rect::default(),
            extents: None,
            look: None,
            visible: None,
            window_mapped: attributes.map_state != MapState::UNMAPPED,
            cursor: Part::Nothing,
            written: Written::new(),
            expected_unmaps: 0,
            answer: true,
            kept: false,
            around: Around::default(),
        });
        self.desktop.add(model);
        if decoration == Decoration::None {
            self.cutouts.add(&self.conn, window, frame)?;
        }
        Ok(())
    }

    /// Frame geometry for a window that is new to us.
    fn choose_place(
        &self,
        wanted: Rect,
        positioned: bool,
        parent: Option<Window>,
        resizable: bool,
    ) -> Result<Rect> {
        let size = (wanted.width, wanted.height);
        let parent = parent.and_then(|p| self.desktop.geometry(p));
        let (area, spot) = if positioned {
            (self.desktop.monitor(wanted).work, wanted)
        } else if let Some(parent) = parent {
            let (x, y) = parent.center();
            let spot = Rect::new(x - size.0 / 2, y - size.1 / 2, size.0, size.1);
            (self.desktop.monitor(parent).work, spot)
        } else {
            let pointer = self.conn.query_pointer(self.root)?.reply()?;
            let pointer = Rect::new(pointer.root_x.into(), pointer.root_y.into(), 1, 1);
            let area = self.desktop.monitor(pointer).work;
            let existing: Vec<_> = self
                .desktop
                .windows()
                .filter(|w| self.desktop.visible(w.id))
                .map(|w| w.floating)
                .collect();
            (area, place(size, area, &existing))
        };
        let fitted = spot.fit_into(area);
        Ok(if resizable {
            fitted
        } else {
            // It would not accept another size, so parts may be off screen.
            Rect {
                width: size.0,
                height: size.1,
                ..fitted
            }
        })
    }

    fn unmanage(&mut self, window: Window, destroyed: bool) -> Result<()> {
        let Some(index) = self.clients.iter().position(|c| c.window == window) else {
            return Ok(());
        };
        let client = self.clients.remove(index);
        self.cutouts.remove(&self.conn, window)?;
        if !destroyed {
            let content = client.extents.unwrap_or_default().inner(client.rect);
            let (x, y) = (content.x as i16, content.y as i16);
            self.conn.reparent_window(window, self.root, x, y)?;
            self.conn.change_save_set(SetMode::DELETE, window)?;
            self.conn
                .ungrab_button(ButtonIndex::ANY, window, ModMask::ANY)?;
            // A withdrawn window starts afresh when it is shown again.
            for property in [
                self.atoms.WM_STATE,
                self.atoms._NET_WM_STATE,
                self.atoms._NET_WM_DESKTOP,
                self.atoms._ONEROS_FLOATING,
            ] {
                self.conn.delete_property(window, property)?;
            }
        }
        self.conn.destroy_window(client.frame)?;
        self.conn.destroy_window(client.grip)?;
        if self.drag.as_ref().is_some_and(|d| d.window == window) {
            self.end_drag()?;
        }
        self.desktop.remove(window);
        if self.focused == Some(window) {
            self.focused = None;
        }
        Ok(())
    }

    fn add_fixture(&mut self, window: Window, background: bool) -> Result<()> {
        self.conn.change_window_attributes(
            window,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )?;
        if background {
            self.scene.keep(&self.conn, window, true)?;
        }
        let struts = self.props().struts(window)?;
        self.fixtures.push(Fixture {
            window,
            background,
            struts,
            bar: self.read_bar(window)?,
            touched: None,
        });
        self.conn.map_window(window)?;
        self.update_monitors()
    }

    fn read_bar(&self, window: Window) -> Result<Option<Rect>> {
        let area = self
            .props()
            .read32(window, self.atoms._ONEROS_BAR_AREA, 4)?;
        Ok(match area[..] {
            [x, y, width, height] => {
                let [x, y, width, height] = [x, y, width, height].map(u32::cast_signed);
                Some(Rect::new(x, y, width, height))
            }
            _ => None,
        })
    }

    fn remove_fixture(&mut self, window: Window) -> Result<()> {
        self.fixtures.retain(|f| f.window != window);
        self.update_monitors()
    }

    /// Read the monitors and take off the space reserved by panels.
    fn update_monitors(&mut self) -> Result<()> {
        let geometry = self.conn.get_geometry(self.root)?.reply()?;
        let size = (i32::from(geometry.width), i32::from(geometry.height));
        let screen = Rect::new(0, 0, size.0, size.1);
        let mut areas = Vec::new();
        if self.has_monitors {
            let reply = self.conn.randr_get_monitors(self.root, true)?.reply()?;
            let mut monitors = reply.monitors;
            monitors.sort_by_key(|m| !m.primary);
            areas.extend(
                monitors
                    .iter()
                    .filter(|m| m.width > 0 && m.height > 0)
                    .map(|m| Rect::new(m.x.into(), m.y.into(), m.width.into(), m.height.into())),
            );
        }
        if areas.is_empty() {
            areas.push(screen);
        }
        let struts: Vec<_> = self
            .fixtures
            .iter()
            .flat_map(|f| f.struts.iter().copied())
            .collect();
        self.desktop.set_monitors(
            areas
                .into_iter()
                .map(|area| Monitor {
                    area,
                    work: work_area(area, size, &struts),
                })
                .collect(),
        );

        let work = work_area(screen, size, &struts);
        let work = [work.x, work.y, work.width, work.height].map(i32::cast_unsigned);
        let props = Props {
            conn: &self.conn,
            atoms: &self.atoms,
        };
        for (property, values) in [
            (self.atoms._NET_WORKAREA, work.repeat(WORKSPACES)),
            (
                self.atoms._NET_DESKTOP_GEOMETRY,
                vec![geometry.width.into(), geometry.height.into()],
            ),
        ] {
            publish(
                &props,
                &mut self.written,
                self.root,
                property,
                AtomEnum::CARDINAL,
                values,
            )?;
        }
        Ok(())
    }

    fn handle(&mut self, event: Event) -> Result<()> {
        match event {
            Event::SyncAlarmNotify(e) if self.idle.is_ours(e.alarm) => self.nobody_there(),
            Event::SyncAlarmNotify(e) if self.saver.is_ours(e.alarm) => self.start_saver(),
            Event::MapRequest(e) => {
                if self.clients.iter().any(|c| c.window == e.window) {
                    // How applications ask to leave the minimized state.
                    self.desktop.activate(e.window);
                } else {
                    let attributes = self.conn.get_window_attributes(e.window)?.reply();
                    if let Ok(attributes) = attributes {
                        self.manage(e.window, &attributes)?;
                    }
                }
            }
            Event::ConfigureRequest(e) => self.configure_request(&e)?,
            Event::CreateNotify(e) if e.override_redirect && e.parent == self.root => {
                self.cutouts.popup_created(&self.conn, e.window)?;
            }
            Event::MapNotify(e) if e.event == self.root && e.override_redirect => {
                let menu = popups::is_menu(&self.conn, &self.atoms, e.window)?;
                self.cutouts.popup_mapped(&self.conn, e.window, menu)?;
                if menu {
                    self.popups.mapped(&self.conn, e.window)?;
                }
            }
            Event::DamageNotify(e) => self.cutouts.changed(e.drawable),
            Event::UnmapNotify(e) => {
                if e.event == self.root {
                    self.cutouts.popup_unmapped(&self.conn, e.window)?;
                }
                let synthetic = e.response_type & 0x80 != 0;
                if self.fixtures.iter().any(|f| f.window == e.window) {
                    self.remove_fixture(e.window)?;
                } else if let Some(client) = self.clients.iter_mut().find(|c| c.window == e.window)
                {
                    if synthetic {
                        self.unmanage(e.window, false)?;
                    } else if e.event == client.frame {
                        if client.expected_unmaps > 0 {
                            client.expected_unmaps -= 1;
                        } else {
                            self.unmanage(e.window, false)?;
                        }
                    }
                }
            }
            Event::DestroyNotify(e) => {
                self.cutouts.remove(&self.conn, e.window)?;
                self.popups.remove(e.window);
                self.launcher.reap();
                if self.fixtures.iter().any(|f| f.window == e.window) {
                    self.remove_fixture(e.window)?;
                }
                self.unmanage(e.window, true)?;
            }
            Event::ConfigureNotify(e) if e.window == self.root => self.update_monitors()?,
            Event::ConfigureNotify(e) => {
                self.cutouts
                    .resized(&self.conn, e.window, (e.width, e.height))?;
                self.popups
                    .resized(&self.conn, e.window, (e.width, e.height))?;
            }
            Event::RandrScreenChangeNotify(_) => self.update_monitors()?,
            Event::PropertyNotify(e) => self.property_changed(e.window, e.atom)?,
            Event::Expose(e) if e.count == 0 => {
                if let Some(client) = self.clients.iter().find(|c| c.frame == e.window)
                    && let Some(look) = &client.look
                {
                    self.painter.draw(
                        &self.conn,
                        (client.frame, client.corners),
                        (client.rect.width, client.rect.height),
                        look,
                    )?;
                }
            }
            Event::ButtonPress(e) => self.button_press(&e)?,
            Event::ButtonRelease(e) => self.button_release(&e)?,
            Event::MotionNotify(e) => self.pointer_motion(&e)?,
            Event::KeyPress(e) => self.key_press(&e)?,
            Event::KeyRelease(e) => {
                let held = |kind| self.keys.holds(kind, e.detail);
                if self.switching.is_some_and(held) {
                    self.end_switching(true)?;
                } else if self.offering.is_some() && held(Switch::Windows) {
                    self.finish_offering()?;
                }
            }
            Event::MappingNotify(e) if e.request != Mapping::POINTER => {
                // Also sent when another keyboard with the same layout is used.
                let keys = Keys::read(&self.conn, WORKSPACES)?;
                if keys != self.keys {
                    keys.grab(&self.conn, self.root)?;
                    self.keys = keys;
                }
            }
            Event::ClientMessage(e) if e.format == 32 => {
                self.client_message(e.window, e.type_, e.data.as_data32())?;
            }
            // Expected when a window disappears while we are talking about it.
            Event::Error(e)
                if matches!(
                    e.error_kind,
                    ErrorKind::Window | ErrorKind::Drawable | ErrorKind::Match
                ) => {}
            Event::Error(e) => oneros_core::note!("oneros-wm: X11 error: {e:?}"),
            _ => {}
        }
        Ok(())
    }

    fn property_changed(&mut self, window: Window, property: Atom) -> Result<()> {
        if property == self.atoms._XROOTPMAP_ID {
            // Another wallpaper shows at the corners.
            self.moved = true;
            return Ok(());
        }
        if let Some(index) = self.fixtures.iter().position(|f| f.window == window) {
            if [self.atoms._NET_WM_STRUT, self.atoms._NET_WM_STRUT_PARTIAL].contains(&property) {
                self.fixtures[index].struts = self.props().struts(window)?;
                self.update_monitors()?;
            } else if property == self.atoms._ONEROS_BAR_AREA {
                let bar = self.read_bar(window)?;
                let fixture = &mut self.fixtures[index];
                (fixture.bar, fixture.touched) = (bar, None);
            }
            return Ok(());
        }
        let Some(index) = self.clients.iter().position(|c| c.window == window) else {
            return Ok(());
        };
        if property == self.atoms._NET_WM_NAME || property == AtomEnum::WM_NAME.into() {
            self.clients[index].title = self.props().title(window)?;
        } else if property == AtomEnum::WM_CLASS.into() {
            let name = self.props().application(window)?;
            self.desktop.set_application(window, name);
        } else if property == AtomEnum::WM_NORMAL_HINTS.into() {
            let normal = self.props().normal(window)?;
            self.clients[index].limits = normal.limits;
            self.clients[index].static_gravity = normal.static_gravity;
        } else if property == AtomEnum::WM_TRANSIENT_FOR.into() {
            let parent = self.props().transient_for(window)?;
            self.desktop.set_parent(window, parent);
        } else if [
            self.atoms._MOTIF_WM_HINTS,
            // GTK may set these only after its window has appeared.
            self.atoms._GTK_THEME_VARIANT,
            self.atoms._GTK_FRAME_EXTENTS,
            self.atoms._NET_WM_WINDOW_TYPE,
        ]
        .contains(&property)
        {
            let decoration = self.props().decoration(window)?;
            let client = &mut self.clients[index];
            if decoration != client.decoration {
                let frames = self.painter.kind;
                let old = client.decoration.extents(frames, false);
                let new = decoration.extents(frames, false);
                client.decoration = decoration;
                if decoration == Decoration::None {
                    self.cutouts.add(&self.conn, window, client.frame)?;
                } else {
                    self.cutouts.remove(&self.conn, window)?;
                }
                if let Some(model) = self.desktop.window(window) {
                    // The content keeps its place unless the title would be lost.
                    let mut rect = new.outer(old.inner(model.floating));
                    rect.y = rect.y.max(self.desktop.monitor(rect).work.y);
                    self.desktop.set_floating(window, rect);
                }
            }
        }
        Ok(())
    }

    fn configure_request(&mut self, e: &ConfigureRequestEvent) -> Result<()> {
        let Some(client) = self.clients.iter_mut().find(|c| c.window == e.window) else {
            // Not shown yet, or a panel: these choose for themselves.
            let mut aux = ConfigureWindowAux::from_configure_request(e);
            if self.fixtures.iter().any(|f| f.window == e.window) {
                (aux.sibling, aux.stack_mode) = (None, None);
            }
            self.conn.configure_window(e.window, &aux)?;
            return Ok(());
        };
        client.answer = true;
        let Some(model) = self.desktop.window(e.window) else {
            return Ok(());
        };
        let dragging = self.drag.as_ref().is_some_and(|d| d.window == e.window);
        if dragging || model.maximized || model.snapped.is_some() || model.fullscreen {
            return Ok(());
        }
        let extents = client.decoration.extents(self.painter.kind, false);
        let mut content = extents.inner(model.floating);
        if e.value_mask.contains(ConfigWindow::WIDTH) {
            content.width = e.width.into();
        }
        if e.value_mask.contains(ConfigWindow::HEIGHT) {
            content.height = e.height.into();
        }
        // The position normally means the corner of the frame (ICCCM 4.1.2.3).
        let shift = if client.static_gravity {
            (0, 0)
        } else {
            (extents.left, extents.top)
        };
        let moved = |axis| e.value_mask.contains(axis);
        if moved(ConfigWindow::X) {
            content.x = i32::from(e.x) + shift.0;
        }
        if moved(ConfigWindow::Y) {
            content.y = i32::from(e.y) + shift.1;
        }
        let mut rect = extents.outer(content);
        if moved(ConfigWindow::X) || moved(ConfigWindow::Y) {
            let work = self.desktop.monitor(rect).work;
            let title = frame::REACH;
            let left = work.x + 2 * title - rect.width;
            rect.x = rect.x.clamp(left, (work.right() - 2 * title).max(left));
            rect.y = rect.y.clamp(work.y, (work.bottom() - title).max(work.y));
        }
        self.desktop.set_floating(e.window, sane(rect));
        Ok(())
    }

    fn client_message(&mut self, window: Window, kind: Atom, data: [u32; 5]) -> Result<()> {
        if kind == self.atoms._ONEROS_APPEARANCE_CHANGED {
            let look = appearance(self.settings.as_deref());
            let kind = Kind::new(&look);
            let old = std::mem::replace(&mut self.painter.kind, kind);
            self.painter.accent = look.accent();
            self.switch_everywhere = look.switch_everywhere;
            self.snapping = look.snapping;
            self.idle.set(&self.conn, look.lock_after)?;
            self.saver.set(&self.conn, look.saver_after)?;
            for client in &mut self.clients {
                // Drawn again at the next synchronisation.
                client.look = None;
                if old != kind
                    && let Some(model) = self.desktop.window(client.window)
                {
                    // The content keeps its place unless the title would be lost.
                    let old = client.decoration.extents(old, false);
                    let new = client.decoration.extents(kind, false);
                    let mut rect = new.outer(old.inner(model.floating));
                    rect.y = rect.y.max(self.desktop.monitor(rect).work.y);
                    self.desktop.set_floating(client.window, rect);
                }
            }
        } else if kind == self.atoms._ONEROS_LAUNCH {
            let kind = AtomEnum::ANY;
            let request = self.conn.get_property(
                true,
                window,
                self.atoms._ONEROS_LAUNCH,
                kind,
                0,
                1 << 18,
            )?;
            if let Ok(reply) = request.reply() {
                self.launcher.start(&reply.value);
            }
        } else if kind == self.atoms._NET_CURRENT_DESKTOP {
            self.desktop.switch_workspace(data[0] as usize);
        } else if kind == self.atoms._NET_REQUEST_FRAME_EXTENTS {
            // Asked before the window is shown, to plan its size.
            let decoration = self.props().decoration(window)?;
            let extents = decoration.extents(self.painter.kind, false);
            self.write_extents(window, extents)?;
        }
        if !self.clients.iter().any(|c| c.window == window) {
            return Ok(());
        }
        if kind == self.atoms._NET_ACTIVE_WINDOW {
            // A click on the switcher chooses too.
            if self.switching.is_some() {
                self.end_switching(false)?;
            }
            self.desktop.activate(window);
        } else if kind == self.atoms._ONEROS_SNAP {
            let zone = Zone::ALL.into_iter().find(|zone| zone.number() == data[0]);
            let floating = self.desktop.window(window).map(|w| w.floating);
            if let (Some(zone), Some(floating)) = (zone, floating) {
                let at = (data[1].cast_signed(), data[2].cast_signed());
                self.fill(window, Place::Zone(zone), floating, at);
                self.desktop.activate(window);
            }
        } else if kind == self.atoms._NET_CLOSE_WINDOW {
            self.close(window)?;
        } else if kind == self.atoms._NET_WM_DESKTOP {
            self.desktop.send_to_workspace(window, data[0] as usize);
        } else if kind == self.atoms.WM_CHANGE_STATE && data[0] == ICONIC_STATE {
            self.desktop.minimize(window);
        } else if kind == self.atoms._NET_WM_STATE {
            let change = |current: bool| match data[0] {
                0 => false,
                1 => true,
                2 => !current,
                _ => current,
            };
            let named = &data[1..3];
            if named.contains(&self.atoms._NET_WM_STATE_FULLSCREEN)
                && let Some(model) = self.desktop.window(window)
            {
                let fullscreen = change(model.fullscreen);
                self.set_fullscreen(window, fullscreen);
            }
            if (named.contains(&self.atoms._NET_WM_STATE_MAXIMIZED_HORZ)
                || named.contains(&self.atoms._NET_WM_STATE_MAXIMIZED_VERT))
                && let Some(model) = self.desktop.window(window)
            {
                let maximized = change(model.maximized);
                self.set_maximized(window, maximized);
            }
        } else if kind == self.atoms._NET_WM_MOVERESIZE {
            self.requested_drag(window, data)?;
        }
        Ok(())
    }

    fn set_maximized(&mut self, window: Window, maximized: bool) {
        let resizable = self.client(window).is_some_and(|c| c.limits.resizable());
        if resizable || !maximized {
            self.desktop.set_maximized(window, maximized);
        }
        self.cancel_drag_of(window);
    }

    fn set_fullscreen(&mut self, window: Window, fullscreen: bool) {
        self.desktop.set_fullscreen(window, fullscreen);
        self.cancel_drag_of(window);
    }

    /// A drag remembers a geometry that no longer applies.
    fn cancel_drag_of(&mut self, window: Window) {
        if self.drag.as_ref().is_some_and(|d| d.window == window) {
            self.drag = None;
        }
    }

    fn close(&self, window: Window) -> Result<()> {
        let protocols = self.props().read32(window, self.atoms.WM_PROTOCOLS, 64)?;
        if protocols.contains(&self.atoms.WM_DELETE_WINDOW) {
            self.send_protocol(window, self.atoms.WM_DELETE_WINDOW, x11rb::CURRENT_TIME)
        } else {
            self.conn.kill_client(window)?;
            Ok(())
        }
    }

    fn send_protocol(&self, window: Window, protocol: Atom, time: Timestamp) -> Result<()> {
        let data = [protocol, time, 0, 0, 0];
        let event = ClientMessageEvent::new(32, window, self.atoms.WM_PROTOCOLS, data);
        self.conn
            .send_event(false, window, EventMask::NO_EVENT, event)?;
        Ok(())
    }

    fn key_press(&mut self, e: &KeyPressEvent) -> Result<()> {
        if self.switching.is_some() {
            let Some(step) = self.keys.step(e.detail) else {
                return Ok(());
            };
            match step {
                Step::Tab => self.desktop.step(!e.state.contains(KeyButMask::SHIFT)),
                Step::Left | Step::Right => self.desktop.step(step == Step::Right),
                Step::Down => self.desktop.switch_to(Switch::Windows),
                Step::Up => self.desktop.switch_to(Switch::Applications),
                Step::Accept | Step::Cancel => self.end_switching(step == Step::Accept)?,
            }
            return Ok(());
        }
        let Some(action) = self.keys.action(e) else {
            return Ok(());
        };
        match action {
            Action::Switch { kind, forward } => return self.start_switching(kind, forward),
            Action::Overview => return self.ask_panel(self.atoms._ONEROS_OVERVIEW),
            Action::Finder => return self.ask_panel(self.atoms._ONEROS_FINDER),
            Action::Project => return self.ask_panel(self.atoms._ONEROS_PROJECT),
            Action::Adjust(adjust) => {
                // The keyboard stays ours while the key is down, so that it repeats.
                return self.tell_panel(self.atoms._ONEROS_ADJUST, adjust.number());
            }
            Action::Desktop => {
                self.desktop.toggle_desktop();
                return Ok(());
            }
            Action::MinimizeAll => {
                self.desktop.minimize_all(None);
                return Ok(());
            }
            Action::RestoreAll => {
                self.desktop.restore_all();
                return Ok(());
            }
            Action::LockScreen => {
                self.lock_screen();
                return Ok(());
            }
            Action::Workspace(index) => {
                self.desktop.switch_workspace(index);
                return Ok(());
            }
            Action::Beside { forward, carry } => {
                self.desktop.go_beside(forward, carry);
                return Ok(());
            }
            _ => {}
        }
        let Some(window) = self.desktop.active() else {
            return Ok(());
        };
        let Some(model) = self.desktop.window(window) else {
            return Ok(());
        };
        let fullscreen = model.fullscreen;
        match action {
            Action::Close => self.close(window)?,
            Action::Snap(direction) => self.snap(window, direction)?,
            Action::ToggleFullscreen => self.set_fullscreen(window, !fullscreen),
            Action::SendToWorkspace(index) => self.desktop.send_to_workspace(window, index),
            Action::MinimizeOthers => self.desktop.minimize_all(Some(window)),
            Action::Switch { .. }
            | Action::Overview
            | Action::Project
            | Action::Finder
            | Action::Desktop
            | Action::MinimizeAll
            | Action::RestoreAll
            | Action::LockScreen
            | Action::Adjust(_)
            | Action::Beside { .. }
            | Action::Workspace(_) => {}
        }
        Ok(())
    }

    /// Move a window with an arrow key.
    fn snap(&mut self, window: Window, direction: Direction) -> Result<()> {
        let Some(model) = self.desktop.window(window) else {
            return Ok(());
        };
        let (maximized, fullscreen) = (model.maximized, model.fullscreen);
        let resizable = self.client(window).is_some_and(|c| c.limits.resizable());
        match direction {
            Direction::Down if fullscreen || !resizable => self.desktop.minimize(window),
            _ if fullscreen || !resizable => {}
            _ if self.snapping => {
                self.desktop.snap(window, direction);
                self.cancel_drag_of(window);
            }
            Direction::Down => self.desktop.minimize(window),
            Direction::Up => self.set_maximized(window, !maximized),
            Direction::Left | Direction::Right => {}
        }
        if self.desktop.free_half(window).is_none() {
            self.offering = None;
            self.conn.ungrab_keyboard(x11rb::CURRENT_TIME)?;
        } else if self.offering.replace(window).is_none() && !self.hold(Switch::Windows)? {
            self.finish_offering()?;
        }
        Ok(())
    }

    /// The key is up, so the choice does not get in the way of another arrow.
    fn finish_offering(&mut self) -> Result<()> {
        self.conn.ungrab_keyboard(x11rb::CURRENT_TIME)?;
        match self.offering.take() {
            Some(window) => self.offer_half(window),
            None => Ok(()),
        }
    }

    /// Ask the panel to show what could fill the other half of the screen.
    fn offer_half(&mut self, window: Window) -> Result<()> {
        let Some((zone, area)) = self.desktop.free_half(window) else {
            return Ok(());
        };
        let resizable = |id: &Window| {
            let client = self.clients.iter().find(|c| c.window == *id);
            client.is_some_and(|c| c.limits.resizable())
        };
        let mut windows = self.desktop.could_fill(window);
        windows.retain(resizable);
        if windows.is_empty() {
            return Ok(());
        }
        let place = [area.x, area.y, area.width, area.height].map(i32::cast_unsigned);
        let mut values = vec![zone.number()];
        values.extend(place);
        values.extend(windows);
        // The panel deletes it, so that the same offer can be made again.
        let (offer, kind) = (self.atoms._ONEROS_SNAP_OFFER, AtomEnum::CARDINAL);
        self.props().write32(self.root, offer, kind, &values)
    }

    /// Put a window into a part of the monitor that holds this point.
    fn fill(&mut self, window: Window, place: Place, floating: Rect, at: (i32, i32)) {
        let monitor = self.desktop.monitor(Rect::new(at.0, at.1, 1, 1));
        // From there it returns to where it was, unless that is another monitor.
        let floating = if self.desktop.monitor(floating) == monitor {
            floating
        } else {
            let work = monitor.work;
            Rect::new(work.x, work.y, floating.width, floating.height).fit_into(work)
        };
        self.desktop.set_floating(window, sane(floating));
        self.desktop.move_to(window, place);
    }

    /// Ask the panel to show all windows, or the choice of monitors. It needs the keyboard, which belongs
    /// to us as long as the keys of the shortcut are down.
    fn ask_panel(&self, kind: Atom) -> Result<()> {
        self.conn.ungrab_keyboard(x11rb::CURRENT_TIME)?;
        self.tell_panel(kind, 0)
    }

    fn tell_panel(&self, kind: Atom, number: u32) -> Result<()> {
        let message = ClientMessageEvent::new(32, self.root, kind, [number, 0, 0, 0, 0]);
        self.conn
            .send_event(false, self.root, EventMask::STRUCTURE_NOTIFY, message)?;
        Ok(())
    }

    /// Switch windows until the user lets go of the key held for it.
    fn start_switching(&mut self, kind: Switch, forward: bool) -> Result<()> {
        let everywhere = self.switch_everywhere;
        if !self.desktop.start_switching(kind, everywhere, forward) {
            return Ok(());
        }
        self.switching = Some(kind);
        if !self.hold(kind)? {
            self.end_switching(true)?;
        }
        Ok(())
    }

    /// Take the keyboard while the key for this is held. Returns whether it is.
    fn hold(&mut self, kind: Switch) -> Result<bool> {
        // Not the time of the key press: a second quick Tab grabs the keyboard
        // for its shortcut later than that, and the server would refuse ours.
        let now = x11rb::CURRENT_TIME;
        let grab = self
            .conn
            .grab_keyboard(false, self.root, now, GrabMode::ASYNC, GrabMode::ASYNC)?
            .reply()?;
        // The key may have been released before the grab, and we would never know.
        let keymap = self.conn.query_keymap()?.reply()?.keys;
        let held = (0..=u8::MAX)
            .filter(|&code| keymap[usize::from(code / 8)] & (1 << (code % 8)) != 0)
            .any(|code| self.keys.holds(kind, code));
        Ok(grab.status == GrabStatus::SUCCESS && held)
    }

    fn end_switching(&mut self, accept: bool) -> Result<()> {
        self.switching = None;
        self.desktop.end_switching(accept);
        self.conn.ungrab_keyboard(x11rb::CURRENT_TIME)?;
        Ok(())
    }

    fn button_press(&mut self, e: &ButtonPressEvent) -> Result<()> {
        let left = e.detail == u8::from(ButtonIndex::M1);
        let right = e.detail == u8::from(ButtonIndex::M3);
        let scrolling = e.detail > u8::from(ButtonIndex::M3);
        let Some(client) = self
            .clients
            .iter()
            .find(|c| [c.window, c.frame, c.grip].contains(&e.event))
        else {
            return Ok(());
        };
        let (window, rect) = (client.window, client.rect);
        let pointer = (i32::from(e.root_x), i32::from(e.root_y));
        let resizable = client.limits.resizable();

        if e.event == window {
            let alt = e.state.contains(KeyButMask::MOD1) && (left || right);
            // Release the frozen pointer; pass on every click we do not use.
            let mode = if alt {
                Allow::ASYNC_POINTER
            } else {
                Allow::REPLAY_POINTER
            };
            self.conn.allow_events(mode, e.time)?;
            if scrolling || self.drag.is_some() {
                return Ok(());
            }
            self.desktop.activate(window);
            // The application may have moved the focus elsewhere meanwhile.
            self.focused = None;
            if alt && left {
                self.start_drag(window, DragKind::Move, e.detail, pointer);
            } else if alt && resizable {
                let (x, y) = rect.center();
                let sides = Sides {
                    left: pointer.0 < x,
                    right: pointer.0 >= x,
                    top: pointer.1 < y,
                    bottom: pointer.1 >= y,
                };
                self.start_drag(window, DragKind::Resize(sides), e.detail, pointer);
            }
            return Ok(());
        }

        if scrolling || self.drag.is_some() {
            return Ok(());
        }
        let position = (pointer.0 - rect.x, pointer.1 - rect.y);
        let extents = client.extents.unwrap_or_default();
        let part = frame::part_at(position, (rect.width, rect.height), extents);
        self.pressed = None;
        match part {
            Part::Close | Part::Maximize | Part::Minimize => {
                if left {
                    self.pressed = Some((window, part));
                }
                return Ok(());
            }
            Part::Title if left => {
                let again = self.last_click.take().is_some_and(|(w, time)| {
                    w == window && e.time.wrapping_sub(time) <= DOUBLE_CLICK_MS
                });
                if again {
                    let maximized = self.desktop.window(window).is_some_and(|w| w.maximized);
                    self.set_maximized(window, !maximized);
                } else {
                    self.last_click = Some((window, e.time));
                    self.start_drag(window, DragKind::Move, e.detail, pointer);
                }
            }
            Part::Edge(sides) if left && resizable => {
                self.start_drag(window, DragKind::Resize(sides), e.detail, pointer);
            }
            _ => {}
        }
        self.desktop.activate(window);
        Ok(())
    }

    fn button_release(&mut self, e: &ButtonReleaseEvent) -> Result<()> {
        if let Some(drag) = &self.drag {
            if drag.button == 0 || drag.button == e.detail {
                // The server may have left out the last movements.
                self.drag_to((e.root_x.into(), e.root_y.into()));
                let dropped = self.drop_window((e.root_x.into(), e.root_y.into()));
                self.end_drag()?;
                if let Some(window) = dropped {
                    self.offer_half(window)?;
                }
            }
            return Ok(());
        }
        // Buttons act on release, so that a press can be taken back.
        let Some((window, part)) = self.pressed.take() else {
            return Ok(());
        };
        let Some(client) = self.client(window) else {
            return Ok(());
        };
        let rect = client.rect;
        let position = (i32::from(e.root_x) - rect.x, i32::from(e.root_y) - rect.y);
        let size = (rect.width, rect.height);
        if frame::part_at(position, size, client.extents.unwrap_or_default()) != part {
            return Ok(());
        }
        match part {
            Part::Close => self.close(window)?,
            Part::Minimize => self.desktop.minimize(window),
            _ => {
                let maximized = self.desktop.window(window).is_some_and(|w| w.maximized);
                self.set_maximized(window, !maximized);
                self.desktop.activate(window);
            }
        }
        Ok(())
    }

    fn start_drag(&mut self, window: Window, kind: DragKind, button: Button, at: (i32, i32)) {
        let Some(model) = self.desktop.window(window) else {
            return;
        };
        let resizing = matches!(kind, DragKind::Resize(_));
        if model.fullscreen || (resizing && model.maximized) {
            return;
        }
        if let Some(start) = self.desktop.geometry(window) {
            self.drag = Some(Drag {
                window,
                kind,
                button,
                pointer: at,
                at,
                start,
                moving: false,
                target: None,
            });
        }
    }

    /// `_NET_WM_MOVERESIZE`: a drag that starts on the application's own title
    /// bar or edge.
    fn requested_drag(&mut self, window: Window, data: [u32; 5]) -> Result<()> {
        const MOVE: u32 = 8;
        const CANCEL: u32 = 11;
        let [x, y, direction, button, _] = data;
        let kind = match direction {
            0..=7 => DragKind::Resize(Sides {
                left: [0, 6, 7].contains(&direction),
                right: [2, 3, 4].contains(&direction),
                top: [0, 1, 2].contains(&direction),
                bottom: [4, 5, 6].contains(&direction),
            }),
            MOVE => DragKind::Move,
            CANCEL => return self.end_drag(),
            // Moving and resizing by keyboard is not supported.
            _ => return Ok(()),
        };
        let resizable = self.client(window).is_some_and(|c| c.limits.resizable());
        if self.drag.is_some() || (direction != MOVE && !resizable) {
            return Ok(());
        }
        let grab = self
            .conn
            .grab_pointer(
                false,
                self.root,
                EventMask::BUTTON_RELEASE | EventMask::BUTTON_MOTION,
                GrabMode::ASYNC,
                GrabMode::ASYNC,
                x11rb::NONE,
                x11rb::NONE,
                x11rb::CURRENT_TIME,
            )?
            .reply()?;
        // The button may be up already; the drag would then never end.
        let state = self.conn.query_pointer(self.root)?.reply()?.mask;
        let held = state.contains(KeyButMask::BUTTON1)
            || state.contains(KeyButMask::BUTTON2)
            || state.contains(KeyButMask::BUTTON3);
        if grab.status == GrabStatus::SUCCESS && held {
            let button = u8::try_from(button).unwrap_or(0);
            let at = (x.cast_signed(), y.cast_signed());
            self.start_drag(window, kind, button, at);
        }
        if self.drag.is_none() {
            self.conn.ungrab_pointer(x11rb::CURRENT_TIME)?;
        }
        Ok(())
    }

    fn end_drag(&mut self) -> Result<()> {
        if self.drag.take().is_some() {
            self.conn.ungrab_pointer(x11rb::CURRENT_TIME)?;
        }
        Ok(())
    }

    fn pointer_motion(&mut self, e: &MotionNotifyEvent) -> Result<()> {
        let pointer = (i32::from(e.root_x), i32::from(e.root_y));
        if self.drag.is_none() {
            // Show what a press would do here.
            if let Some(client) = self
                .clients
                .iter_mut()
                .find(|c| [c.frame, c.grip].contains(&e.event))
            {
                let (rect, extents) = (client.rect, client.extents.unwrap_or_default());
                let position = (pointer.0 - rect.x, pointer.1 - rect.y);
                let mut part = frame::part_at(position, (rect.width, rect.height), extents);
                if !client.limits.resizable() || !matches!(part, Part::Edge(_)) {
                    part = Part::Nothing;
                }
                if part != client.cursor {
                    client.cursor = part;
                    let aux = ChangeWindowAttributesAux::new().cursor(self.painter.cursor(part));
                    for window in [client.frame, client.grip] {
                        self.conn.change_window_attributes(window, &aux)?;
                    }
                }
            }
            return Ok(());
        }
        self.drag_to(pointer);
        Ok(())
    }

    /// Move or resize the window that is being dragged.
    fn drag_to(&mut self, pointer: (i32, i32)) {
        let Some(drag) = &mut self.drag else { return };
        drag.at = pointer;
        let delta = (
            pointer.0.saturating_sub(drag.pointer.0),
            pointer.1.saturating_sub(drag.pointer.1),
        );
        if !drag.moving && delta.0.abs().max(delta.1.abs()) < DRAG_THRESHOLD {
            return;
        }
        let window = drag.window;
        let Some(model) = self.desktop.window(window) else {
            return;
        };
        if !drag.moving {
            drag.moving = true;
            self.last_click = None;
            if matches!(drag.kind, DragKind::Resize(_)) {
                self.desktop.move_to(window, Place::Free);
            } else if model.maximized || model.snapped.is_some() {
                // Dragging restores the size, with the pointer still on the title.
                let share = f64::from(drag.pointer.0 - drag.start.x) / f64::from(drag.start.width);
                let floating = model.floating;
                drag.start.x = drag.pointer.0 - (share * f64::from(floating.width)) as i32;
                drag.start.width = floating.width;
                drag.start.height = floating.height;
                self.desktop.move_to(window, Place::Free);
            }
        }
        let resizable = |c: &Client| c.window == window && c.limits.resizable();
        let moves = matches!(drag.kind, DragKind::Move);
        drag.target = None;
        if moves && self.snapping && self.clients.iter().any(resizable) {
            let monitor = self.desktop.monitor(Rect::new(pointer.0, pointer.1, 1, 1));
            drag.target = Place::at(pointer, monitor.area, monitor.work);
        }
        let rect = match drag.kind {
            DragKind::Move => {
                let at = Rect::new(pointer.0, pointer.1, 1, 1);
                let work = self.desktop.monitor(at).work;
                let lowest = (work.bottom() - frame::REACH).max(work.y);
                Rect {
                    x: drag.start.x + delta.0,
                    // The title bar must stay within reach.
                    y: (drag.start.y + delta.1).clamp(work.y, lowest),
                    ..drag.start
                }
            }
            DragKind::Resize(sides) => {
                let Some(client) = self.clients.iter().find(|c| c.window == window) else {
                    return;
                };
                let extents = client.extents.unwrap_or_default();
                let mut limits = client.limits;
                if client.decoration == Decoration::Full {
                    limits.min.0 = limits.min.0.max(MIN_CONTENT.0);
                    limits.min.1 = limits.min.1.max(MIN_CONTENT.1);
                }
                extents.outer(sides.resize(extents.inner(drag.start), delta, &limits))
            }
        };
        self.desktop.set_floating(window, sane(rect));
    }

    /// Let the dragged window take the place that was shown, if there is one.
    fn drop_window(&mut self, pointer: (i32, i32)) -> Option<Window> {
        let Some(Drag {
            window,
            start,
            target: Some(place),
            ..
        }) = self.drag
        else {
            return None;
        };
        self.fill(window, place, start, pointer);
        Some(window)
    }

    /// Show where the dragged window would go.
    fn sync_preview(&mut self) -> Result<()> {
        let target = self.drag.as_ref().and_then(|drag| {
            let at = Rect::new(drag.at.0, drag.at.1, 1, 1);
            let work = self.desktop.monitor(at).work;
            match drag.target? {
                Place::Zone(zone) => Some(zone.area(work)),
                Place::Maximized => Some(work),
                _ => None,
            }
        });
        if !self.scene.is_new(target) {
            return Ok(());
        }
        // What it covered shows at the corners again.
        self.moved = true;
        let (Some(area), Some(drag)) = (target, &self.drag) else {
            return self.scene.hide(&self.conn);
        };
        // Icons on the desktop, then windows, both from the bottom.
        let icons = self.fixtures.iter().filter(|f| f.background);
        let icons = icons.map(|f| Ok((f.window, self.conn.get_geometry(f.window)?)));
        let icons: Vec<_> = icons.collect::<Result<_>>()?;
        let mut windows = Vec::new();
        for (window, geometry) in icons {
            if let Ok(g) = geometry.reply() {
                let at = Rect::new(g.x.into(), g.y.into(), g.width.into(), g.height.into());
                windows.push((window, at));
            }
        }
        let mut dragged = None;
        for window in &self.stacking {
            match self.clients.iter().find(|c| c.frame == *window) {
                Some(client) if client.window == drag.window => dragged = Some(client.frame),
                Some(client) if client.visible == Some(true) => {
                    windows.push((client.frame, client.rect));
                }
                _ => {}
            }
        }
        let Some(dragged) = dragged else {
            return Ok(());
        };
        let wallpaper = self
            .props()
            .read32(self.root, self.atoms._XROOTPMAP_ID, 1)?;
        let (wallpaper, accent) = (wallpaper.first().copied(), self.painter.accent);
        self.scene
            .show(&self.conn, area, accent, wallpaper, &windows, dragged)
    }

    fn write_extents(&self, window: Window, extents: Extents) -> Result<()> {
        let values = [extents.left, extents.right, extents.top, extents.bottom];
        self.props().write32(
            window,
            self.atoms._NET_FRAME_EXTENTS,
            AtomEnum::CARDINAL,
            &values.map(i32::cast_unsigned),
        )
    }

    /// Make the screen match the model, sending only what has changed.
    fn sync(&mut self) -> Result<()> {
        for index in 0..self.clients.len() {
            self.sync_client(index)?;
        }
        self.sync_stacking()?;
        self.sync_preview()?;
        // Hide only after the windows below have been shown, to avoid flicker.
        for client in &mut self.clients {
            let highlighted = self.desktop.highlighted() == Some(client.window);
            let visible = highlighted || self.desktop.visible(client.window);
            if !visible && client.visible != Some(false) {
                client.visible = Some(false);
                self.moved = true;
                self.conn.unmap_window(client.frame)?;
                self.conn.unmap_window(client.grip)?;
                client.grabbed = false;
                if client.window_mapped {
                    client.window_mapped = false;
                    client.expected_unmaps += 1;
                    self.conn.unmap_window(client.window)?;
                }
                let state = self.atoms.WM_STATE;
                let props = Props {
                    conn: &self.conn,
                    atoms: &self.atoms,
                };
                props.write32(client.window, state, state, &[ICONIC_STATE, x11rb::NONE])?;
            }
        }
        self.sync_focus()?;
        self.sync_root()
    }

    fn sync_client(&mut self, index: usize) -> Result<()> {
        let window = self.clients[index].window;
        let (Some(model), Some(rect)) =
            (self.desktop.window(window), self.desktop.geometry(window))
        else {
            return Ok(());
        };
        let highlighted = self.desktop.highlighted() == Some(window);
        let visible = highlighted || self.desktop.visible(window);
        let client = &mut self.clients[index];
        // Games and films, which gain nothing from it, get the screen directly.
        if client.kept == model.fullscreen {
            client.kept = !model.fullscreen;
            self.scene.keep(&self.conn, client.frame, client.kept)?;
        }
        let extents = if model.fullscreen {
            Decoration::None.extents(self.painter.kind, false)
        } else {
            client
                .decoration
                .extents(self.painter.kind, model.maximized)
        };
        let rect = sane(rect);

        let resized = client.extents != Some(extents)
            || (client.rect.width, client.rect.height) != (rect.width, rect.height);
        let new_extents = client.extents != Some(extents);
        let content = extents.inner(rect);
        if resized || client.rect != rect {
            self.moved = true;
            self.conn.configure_window(
                client.frame,
                &ConfigureWindowAux::new()
                    .x(rect.x)
                    .y(rect.y)
                    .width(rect.width.cast_unsigned())
                    .height(rect.height.cast_unsigned()),
            )?;
            let around = frame::GRIP;
            self.conn.configure_window(
                client.grip,
                &ConfigureWindowAux::new()
                    .x(rect.x - around)
                    .y(rect.y - around)
                    .width((rect.width + 2 * around).cast_unsigned())
                    .height((rect.height + 2 * around).cast_unsigned()),
            )?;
            client.answer = true;
        }
        // Not of windows that fill the screen or want no decoration.
        let edges = client.decoration != Decoration::None && !model.maximized && !model.fullscreen;
        if resized || client.look.as_ref().is_none_or(|look| look.round != edges) {
            let (frame, size) = (client.frame, (rect.width, rect.height));
            self.painter
                .shape(&self.conn, frame, client.corners, size, extents, edges)?;
        }
        if resized {
            self.conn.configure_window(
                window,
                &ConfigureWindowAux::new()
                    .x(extents.left)
                    .y(extents.top)
                    .width(content.width.cast_unsigned())
                    .height(content.height.cast_unsigned()),
            )?;
        }
        (client.rect, client.extents) = (rect, Some(extents));
        if std::mem::take(&mut client.answer) {
            // Applications see positions relative to the frame, so tell them the
            // real one.
            let event = ConfigureNotifyEvent {
                response_type: CONFIGURE_NOTIFY_EVENT,
                sequence: 0,
                event: window,
                window,
                above_sibling: x11rb::NONE,
                x: content.x as i16,
                y: content.y as i16,
                width: content.width as u16,
                height: content.height as u16,
                border_width: 0,
                override_redirect: false,
            };
            self.conn
                .send_event(false, window, EventMask::STRUCTURE_NOTIFY, event)?;
        }

        let look = Look {
            extents,
            title: client.title.clone(),
            active: highlighted,
            maximized: model.maximized,
            round: edges,
            around: client.around,
        };
        if client.look.as_ref() != Some(&look) {
            self.painter.draw(
                &self.conn,
                (client.frame, client.corners),
                (rect.width, rect.height),
                &look,
            )?;
            client.look = Some(look);
        }

        if visible && edges != client.grabbed {
            client.grabbed = edges;
            if edges {
                self.conn.map_window(client.grip)?;
            } else {
                self.conn.unmap_window(client.grip)?;
            }
        }

        let props = Props {
            conn: &self.conn,
            atoms: &self.atoms,
        };
        if visible && client.visible != Some(true) {
            client.visible = Some(true);
            self.moved = true;
            client.window_mapped = true;
            self.conn.map_window(window)?;
            self.conn.map_window(client.frame)?;
            let state = self.atoms.WM_STATE;
            props.write32(window, state, state, &[NORMAL_STATE, x11rb::NONE])?;
        }

        let mut states = client.other_states.clone();
        if model.fullscreen {
            states.push(self.atoms._NET_WM_STATE_FULLSCREEN);
        }
        if model.maximized {
            states.push(self.atoms._NET_WM_STATE_MAXIMIZED_HORZ);
            states.push(self.atoms._NET_WM_STATE_MAXIMIZED_VERT);
        }
        if model.minimized {
            states.push(self.atoms._NET_WM_STATE_HIDDEN);
        }
        let written = &mut client.written;
        publish(
            &props,
            written,
            window,
            self.atoms._NET_WM_STATE,
            AtomEnum::ATOM,
            states,
        )?;
        publish(
            &props,
            written,
            window,
            self.atoms._NET_WM_DESKTOP,
            AtomEnum::CARDINAL,
            vec![model.workspace as u32],
        )?;
        if self.drag.is_none() {
            // For the next window manager, should this one crash.
            let r = model.floating;
            let zone = model.snapped.map_or(0, |zone| zone.number().cast_signed());
            let values = [r.x, r.y, r.width, r.height, zone].map(i32::cast_unsigned);
            publish(
                &props,
                written,
                window,
                self.atoms._ONEROS_FLOATING,
                AtomEnum::CARDINAL,
                values.to_vec(),
            )?;
        }
        if new_extents {
            self.write_extents(window, extents)?;
        }
        Ok(())
    }

    /// From the top: active fullscreen windows, panels, windows, wallpaper.
    fn sync_stacking(&mut self) -> Result<()> {
        let frame = |id: Window| {
            self.clients
                .iter()
                .find(|c| c.window == id)
                .map(|c| [c.grip, c.frame])
        };
        let fixtures = |background| {
            self.fixtures
                .iter()
                .filter(move |f| f.background == background)
                .map(|f| f.window)
        };
        let (above, below): (Vec<_>, Vec<_>) = self
            .desktop
            .stacking()
            .into_iter()
            .partition(|&id| self.desktop.above_panels(id));
        let order: Vec<_> = fixtures(true)
            .chain(below.into_iter().filter_map(frame).flatten())
            .chain(fixtures(false))
            .chain(above.into_iter().filter_map(frame).flatten())
            .collect();
        if order == self.stacking {
            return Ok(());
        }
        if let Some(&top) = order.last()
            && self.stacking.last() != Some(&top)
        {
            let aux = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
            self.conn.configure_window(top, &aux)?;
        }
        for pair in order.windows(2).rev() {
            let aux = ConfigureWindowAux::new()
                .sibling(pair[1])
                .stack_mode(StackMode::BELOW);
            self.conn.configure_window(pair[0], &aux)?;
        }
        self.stacking = order;
        self.moved = true;
        Ok(())
    }

    fn sync_focus(&mut self) -> Result<()> {
        let target = self.desktop.active();
        let current = target.unwrap_or(self.check);
        if self.focused == Some(current) {
            return Ok(());
        }
        let time = self.server_time()?;
        let accepts = target.is_none() || self.props().accepts_focus(current)?;
        if accepts {
            self.conn
                .set_input_focus(InputFocus::POINTER_ROOT, current, time)?;
        }
        if target.is_some() {
            let protocols = self.props().read32(current, self.atoms.WM_PROTOCOLS, 64)?;
            if protocols.contains(&self.atoms.WM_TAKE_FOCUS) {
                self.send_protocol(current, self.atoms.WM_TAKE_FOCUS, time)?;
            }
        }
        self.focused = Some(current);
        Ok(())
    }

    /// The server ignores focus changes that carry an outdated time, so ask it
    /// for the current one: every property change event has it.
    fn server_time(&mut self) -> Result<Timestamp> {
        let marker = self.atoms._NET_SUPPORTING_WM_CHECK;
        self.conn
            .change_property32(PropMode::APPEND, self.check, marker, AtomEnum::WINDOW, &[])?;
        self.conn.flush()?;
        loop {
            match self.conn.wait_for_event()? {
                Event::PropertyNotify(e) if e.window == self.check => return Ok(e.time),
                other => self.queue.push_back(other),
            }
        }
    }

    fn sync_root(&mut self) -> Result<()> {
        let clients = self.clients.iter().map(|c| c.window).collect();
        let active = self.desktop.active().unwrap_or(x11rb::NONE);
        let workspace = self.desktop.workspace() as u32;
        // For the panel, which shows it: the kind, the position, the windows.
        let switcher = self.desktop.switching().map(|switching| {
            let windows = u32::from(switching.kind == Switch::Windows);
            let mut values = vec![windows, switching.index as u32];
            values.extend(&switching.candidates);
            values
        });
        let props = Props {
            conn: &self.conn,
            atoms: &self.atoms,
        };
        for (property, kind, values) in [
            (self.atoms._NET_CLIENT_LIST, AtomEnum::WINDOW, clients),
            (
                self.atoms._NET_CLIENT_LIST_STACKING,
                AtomEnum::WINDOW,
                self.desktop.stacking(),
            ),
            (
                self.atoms._NET_ACTIVE_WINDOW,
                AtomEnum::WINDOW,
                vec![active],
            ),
            (
                self.atoms._NET_CURRENT_DESKTOP,
                AtomEnum::CARDINAL,
                vec![workspace],
            ),
            (
                self.atoms._ONEROS_SWITCHER,
                AtomEnum::CARDINAL,
                switcher.unwrap_or_default(),
            ),
        ] {
            publish(&props, &mut self.written, self.root, property, kind, values)?;
        }
        for fixture in &mut self.fixtures {
            let Some(bar) = fixture.bar else { continue };
            let touched = self.desktop.is_needed(bar);
            if fixture.touched != Some(touched) {
                fixture.touched = Some(touched);
                let (property, kind) = (self.atoms._ONEROS_BAR_TOUCHED, AtomEnum::CARDINAL);
                props.write32(fixture.window, property, kind, &[touched.into()])?;
            }
        }
        // Our own applications rest while nobody can see them. Windows without
        // our frame may have holes or a shadow, so they hide nothing.
        let solid = |id| {
            let mut clients = self.clients.iter();
            clients.any(|c| c.window == id && c.decoration != Decoration::None)
        };
        let covered = self.desktop.covered(solid);
        for client in &mut self.clients {
            let value = u32::from(covered.contains(&client.window));
            let (window, written) = (client.window, &mut client.written);
            let (property, kind) = (self.atoms._ONEROS_COVERED, AtomEnum::CARDINAL);
            publish(&props, written, window, property, kind, vec![value])?;
        }
        Ok(())
    }
}
