//! The panel, dock and start menu as X11 windows.

use std::os::fd::AsFd as _;
use std::path::PathBuf;

use nix::errno::Errno;
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use oneros_core::appearance::Appearance;
use oneros_core::settings;
use oneros_draw::{Fonts, Pixmap};
use oneros_x11::{Area, Backdrop, Wallpaper, WallpaperAtoms, download, read32, upload};
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use xkeysym::Keysym;

use crate::Result;
use crate::apps::Apps;
use crate::clock::MinuteTimer;
use crate::context::{Context, Notice};
use crate::dock::{self, Dock, Target, Task};
use crate::files::{self, Kind};
use crate::look::Look;
use crate::menu::{Action, Key, Menu};
use crate::personal::Personal;
use crate::view::{Span, View, Workspaces};

/// `WM_CHANGE_STATE` value that asks to minimize.
const ICONIC: u32 = 3;
/// Says that a request comes from a panel, not from an application.
const FROM_PAGER: u32 = 2;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        WM_CHANGE_STATE,
        _NET_ACTIVE_WINDOW,
        _NET_CLIENT_LIST,
        _NET_CURRENT_DESKTOP,
        _NET_NUMBER_OF_DESKTOPS,
        _NET_WM_DESKTOP,
        _NET_WM_STATE,
        _NET_WM_STATE_HIDDEN,
        _NET_WM_STRUT_PARTIAL,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DOCK,
        _ONEROS_APPEARANCE_CHANGED,
    }
}

enum Content {
    Start(Menu),
    Desktop(Context),
    Notice(Notice),
    Personal(Personal),
}

impl Content {
    fn picture(&self) -> &Pixmap {
        match self {
            Self::Start(menu) => menu.picture(),
            Self::Desktop(menu) => menu.picture(),
            Self::Notice(menu) => menu.picture(),
            Self::Personal(menu) => menu.picture(),
        }
    }

    fn prepare(&mut self, look: &Look, backdrop: Option<&Backdrop>) {
        match self {
            Self::Start(menu) => menu.prepare(look, backdrop),
            Self::Desktop(menu) => menu.prepare(look, backdrop),
            Self::Notice(menu) => menu.prepare(look, backdrop),
            Self::Personal(menu) => menu.prepare(look, backdrop),
        }
    }

    fn draw(&mut self, fonts: &mut Fonts, look: &Look, apps: &Apps) {
        match self {
            Self::Start(menu) => menu.draw(fonts, look, apps),
            Self::Desktop(menu) => menu.draw(fonts, look),
            Self::Notice(menu) => menu.draw(fonts, look),
            Self::Personal(menu) => menu.draw(fonts, look),
        }
    }

    fn point(&mut self, x: i16, y: i16, apps: &Apps) -> bool {
        match self {
            Self::Start(menu) => menu.point(x, y, apps),
            Self::Desktop(menu) => menu.point(x, y),
            Self::Notice(_) => false,
            Self::Personal(menu) => menu.point(x, y),
        }
    }

    fn click(&mut self, x: i16, y: i16, apps: &Apps) -> Option<Action> {
        match self {
            Self::Start(menu) => menu.click(x, y, apps),
            Self::Desktop(menu) => menu.click(x, y),
            Self::Notice(_) => Some(Action::Close),
            Self::Personal(menu) => menu.click(x, y),
        }
    }

    fn scroll(&mut self, down: bool) -> Option<Action> {
        match self {
            Self::Start(menu) => menu.scroll(down),
            _ => None,
        }
    }

    fn key(&mut self, key: Key, apps: &Apps) -> Option<Action> {
        match self {
            Self::Start(menu) => menu.key(key, &apps.list),
            Self::Desktop(menu) => menu.key(key),
            Self::Notice(_) => Some(Action::Close),
            Self::Personal(menu) => menu.key(key),
        }
    }
}

struct Popup {
    window: Window,
    area: Area,
    menu: Content,
}

struct Shell {
    conn: RustConnection,
    root: Window,
    screen: (u32, u32),
    scale: f32,
    gc: Gcontext,
    atoms: Atoms,
    wallpaper_atoms: WallpaperAtoms,
    wallpaper: Option<Wallpaper>,
    /// Where the look is stored.
    settings: Option<PathBuf>,
    appearance: Appearance,
    look: Look,
    fonts: Fonts,
    apps: Apps,
    tasks: Vec<Task>,
    view: View,
    panel_window: Window,
    dock: Dock,
    dock_window: Window,
    dock_area: Area,
    popup: Option<Popup>,
    /// The session manager, if it started us.
    session: Option<Pid>,
}

#[derive(Default)]
struct Changes {
    windows: bool,
    wallpaper: bool,
}

/// Show the shell until the display goes away.
pub fn run(scale: f32, settings: Option<PathBuf>, session: Option<Pid>) -> Result<()> {
    let timer = MinuteTimer::new()?;
    let mut shell = Shell::new(scale, settings, session)?;
    shell.view.set_clock(&mut shell.fonts, timer.next()?);
    shell.read_windows()?;
    shell.refresh()?;
    // Drawn before they are shown; the first expose events send the pictures.
    shell.conn.map_window(shell.panel_window)?;
    shell.conn.map_window(shell.dock_window)?;
    eprintln!(
        "oneros-panel: ready, font {}, {} applications",
        shell.fonts.family(),
        shell.apps.list.len()
    );

    loop {
        let mut changes = Changes::default();
        while let Some(event) = shell.conn.poll_for_event()? {
            shell.handle(&event, &mut changes)?;
        }
        if changes.wallpaper {
            shell.refresh()?;
        }
        if changes.windows {
            shell.read_windows()?;
        }
        if changes.windows || changes.wallpaper {
            // Replies read here may have brought events along with them.
            continue;
        }
        shell.conn.flush()?;
        let mut sources = [
            PollFd::new(shell.conn.stream().as_fd(), PollFlags::POLLIN),
            PollFd::new(timer.as_fd(), PollFlags::POLLIN),
        ];
        match poll(&mut sources, PollTimeout::NONE) {
            Ok(_) | Err(Errno::EINTR) => {}
            Err(error) => return Err(error.into()),
        }
        if sources[1].any() == Some(true) {
            shell.apps.reap();
            if let Some(span) = shell.view.set_clock(&mut shell.fonts, timer.next()?) {
                shell.show_panel(span)?;
            }
        }
    }
}

fn whole(picture: &Pixmap) -> Area {
    Area {
        x: 0,
        y: 0,
        width: picture.width(),
        height: picture.height(),
    }
}

/// Create a window that is not shown yet. Its position is set later.
fn window(conn: &RustConnection, root: Window, events: EventMask, popup: bool) -> Result<Window> {
    let window = conn.generate_id()?;
    let aux = CreateWindowAux::new()
        .event_mask(events)
        .override_redirect(u32::from(popup))
        // Keeps the content on the server when the window is not resized.
        .bit_gravity(Gravity::NORTH_WEST);
    let (depth, class) = (x11rb::COPY_DEPTH_FROM_PARENT, WindowClass::INPUT_OUTPUT);
    conn.create_window(depth, window, root, 0, 0, 1, 1, 0, class, 0, &aux)?;
    conn.change_property8(
        PropMode::REPLACE,
        window,
        AtomEnum::WM_CLASS,
        AtomEnum::STRING,
        b"oneros-panel\0oneros-panel\0",
    )?;
    Ok(window)
}

impl Shell {
    fn new(scale: f32, settings: Option<PathBuf>, session: Option<Pid>) -> Result<Self> {
        let appearance = settings::appearance("oneros-panel", settings.as_deref());
        let (conn, screen) = x11rb::connect(None)?;
        let screen = &conn.setup().roots[screen];
        if screen.root_depth != 24 {
            return Err("only 24-bit screens are supported".into());
        }
        let root = screen.root;
        let size = (
            screen.width_in_pixels.into(),
            screen.height_in_pixels.into(),
        );
        let atoms = Atoms::new(&conn)?.reply()?;
        let wallpaper_atoms = WallpaperAtoms::new(&conn)?.reply()?;
        let events = EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY;
        let watch = ChangeWindowAttributesAux::new().event_mask(events);
        conn.change_window_attributes(root, &watch)?;
        // Only one program may have the clicks on the desktop.
        let watch = watch.event_mask(events | EventMask::BUTTON_PRESS);
        if conn
            .change_window_attributes(root, &watch)?
            .check()
            .is_err()
        {
            eprintln!("oneros-panel: another program handles clicks on the desktop");
        }

        let clicks = EventMask::EXPOSURE | EventMask::BUTTON_PRESS;
        let hover = EventMask::POINTER_MOTION | EventMask::LEAVE_WINDOW;
        let panel_window = window(&conn, root, clicks, false)?;
        let dock_window = window(&conn, root, clicks | hover, false)?;
        for window in [panel_window, dock_window] {
            let kind = atoms._NET_WM_WINDOW_TYPE;
            let dock = [atoms._NET_WM_WINDOW_TYPE_DOCK];
            conn.change_property32(PropMode::REPLACE, window, kind, AtomEnum::ATOM, &dock)?;
        }
        let gc = conn.generate_id()?;
        let aux = CreateGCAux::new().graphics_exposures(0);
        conn.create_gc(gc, panel_window, &aux)?;

        let look = Look::new(&appearance, None);
        let view = View::new(size.0, scale, look).ok_or("invalid screen size")?;
        let dock = Dock::new(scale, (1.0, 1.0), Vec::new()).ok_or("invalid screen size")?;
        Ok(Self {
            dock_area: whole(dock.picture()),
            conn,
            root,
            screen: size,
            scale,
            gc,
            atoms,
            wallpaper_atoms,
            wallpaper: None,
            settings,
            appearance,
            look,
            fonts: Fonts::default(),
            apps: Apps::load(),
            tasks: Vec::new(),
            view,
            panel_window,
            dock,
            dock_window,
            popup: None,
            session,
        })
    }

    fn pixels(&self, logical: f32) -> u32 {
        (logical * self.scale).round() as u32
    }

    // Drawing

    /// Take over the screen size and wallpaper, and draw everything.
    fn refresh(&mut self) -> Result<()> {
        // Personalization stays, to show what it changes.
        let personal = matches!(&self.popup, Some(p) if matches!(p.menu, Content::Personal(_)));
        if !personal {
            self.close_menu()?;
        }
        self.wallpaper = Wallpaper::read(&self.conn, self.root, &self.wallpaper_atoms)?;
        let least = self.wallpaper.map(|w| f64::from(w.least_opacity) / 100.0);
        self.look = Look::new(&self.appearance, least);

        let panel = Area {
            x: 0,
            y: 0,
            width: self.screen.0,
            height: View::height(self.screen.0, self.scale).min(self.screen.1),
        };
        // The panel covers its whole area, so opaque needs nothing from below.
        let backdrop = if self.look.bar.alpha < 1.0 {
            self.below(panel)?
        } else {
            None
        };
        let span = self
            .view
            .adapt(&mut self.fonts, self.screen.0, self.look, backdrop.as_ref())
            .ok_or("invalid screen size")?;
        let (width, height) = self.view.size();
        let size = ConfigureWindowAux::new().width(width).height(height);
        self.conn.configure_window(self.panel_window, &size)?;
        let mut strut = [0; 12];
        (strut[2], strut[9]) = (height, width - 1);
        self.reserve(self.panel_window, &strut)?;
        self.show_panel(span)?;
        self.update_dock(true)?;
        if let Some(mut popup) = self.popup.take() {
            // The resolution may have changed.
            popup.area = self.fit(popup.area);
            self.place(popup.window, popup.area)?;
            let backdrop = self.below(popup.area)?;
            popup.menu.prepare(&self.look, backdrop.as_ref());
            self.popup = Some(popup);
            self.show_menu()?;
        }
        Ok(())
    }

    fn below(&self, area: Area) -> Result<Option<Backdrop>> {
        match self.wallpaper {
            Some(wallpaper) => wallpaper.below(&self.conn, self.screen, area),
            None => Ok(None),
        }
    }

    fn reserve(&self, window: Window, strut: &[u32; 12]) -> Result<()> {
        self.conn.change_property32(
            PropMode::REPLACE,
            window,
            self.atoms._NET_WM_STRUT_PARTIAL,
            AtomEnum::CARDINAL,
            strut,
        )?;
        Ok(())
    }

    fn show_panel(&self, span: Span) -> Result<()> {
        let mut area = whole(self.view.picture());
        (area.x, area.width) = (span.x as i32, span.width);
        let picture = self.view.picture();
        upload(&self.conn, self.panel_window, self.gc, picture, area)
    }

    fn show_dock(&mut self) -> Result<()> {
        self.dock.draw(&mut self.fonts, &self.look);
        let picture = self.dock.picture();
        let area = whole(picture);
        upload(&self.conn, self.dock_window, self.gc, picture, area)
    }

    /// Show the current windows in the dock. `background` tells that what lies
    /// below may have changed.
    fn update_dock(&mut self, background: bool) -> Result<()> {
        let items = dock::items(&self.apps.list, &self.apps.docked, &self.tasks);
        let (width, height) = self.screen;
        let screen = (width as f32 / self.scale, height as f32 / self.scale);
        let mut dock = Dock::new(self.scale, screen, items).ok_or("invalid screen size")?;
        if !background && dock.items() == self.dock.items() {
            return Ok(());
        }
        dock.hover = self.dock.hover;
        dock.menu_open = self.dock.menu_open;
        let size = whole(dock.picture());
        let gap = self.pixels(dock::GAP);
        let area = Area {
            x: (width.saturating_sub(size.width) / 2) as i32,
            y: height.saturating_sub(size.height + gap) as i32,
            ..size
        };
        let backdrop = self.below(area)?;
        dock.prepare(&self.look, backdrop.as_ref());
        self.dock = dock;
        if area != self.dock_area {
            // The menu hangs on the dock's edge; the pointer may be elsewhere now.
            self.dock.hover = None;
            self.dock_area = area;
            self.place(self.dock_window, area)?;
            let mut strut = [0; 12];
            strut[3] = area.height + gap;
            (strut[10], strut[11]) = (area.x as u32, area.x as u32 + area.width - 1);
            self.reserve(self.dock_window, &strut)?;
        }
        self.show_dock()
    }

    fn place(&self, window: Window, area: Area) -> Result<()> {
        let place = ConfigureWindowAux::new()
            .x(area.x)
            .y(area.y)
            .width(area.width)
            .height(area.height);
        self.conn.configure_window(window, &place)?;
        Ok(())
    }

    // Events

    fn handle(&mut self, event: &Event, changes: &mut Changes) -> Result<()> {
        match event {
            Event::Expose(e) => {
                let area = Area {
                    x: e.x.into(),
                    y: e.y.into(),
                    width: e.width.into(),
                    height: e.height.into(),
                };
                let picture = match &self.popup {
                    _ if e.window == self.panel_window => self.view.picture(),
                    _ if e.window == self.dock_window => self.dock.picture(),
                    Some(popup) if e.window == popup.window => popup.menu.picture(),
                    _ => return Ok(()),
                };
                upload(&self.conn, e.window, self.gc, picture, area)?;
            }
            Event::ClientMessage(e) if e.type_ == self.atoms._ONEROS_APPEARANCE_CHANGED => {
                let look = settings::appearance("oneros-panel", self.settings.as_deref());
                // Usually we sent this ourselves and know it already.
                if look != self.appearance {
                    self.appearance = look;
                    changes.wallpaper = true;
                }
            }
            Event::ConfigureNotify(e) if e.window == self.root => {
                let screen = (e.width.into(), e.height.into());
                if screen != self.screen {
                    self.screen = screen;
                    changes.wallpaper = true;
                }
            }
            Event::PropertyNotify(e) => {
                changes.wallpaper |=
                    e.window == self.root && e.atom == self.wallpaper_atoms._ONEROS_WALLPAPER;
                changes.windows |= [
                    self.atoms._NET_ACTIVE_WINDOW,
                    self.atoms._NET_CLIENT_LIST,
                    self.atoms._NET_CURRENT_DESKTOP,
                    self.atoms._NET_NUMBER_OF_DESKTOPS,
                    self.atoms._NET_WM_DESKTOP,
                    self.atoms._NET_WM_STATE,
                    AtomEnum::WM_CLASS.into(),
                ]
                .contains(&e.atom);
            }
            Event::ButtonPress(e) if e.event == self.panel_window => self.panel_click(e)?,
            Event::ButtonPress(e) if e.event == self.dock_window => {
                let target = self.dock.target(e.event_x);
                self.dock_click(target, e.detail, e.time)?;
            }
            Event::ButtonPress(e) => self.menu_click(e)?,
            Event::MotionNotify(e) if e.event == self.dock_window => {
                self.hover_dock(self.dock.target(e.event_x))?;
            }
            Event::LeaveNotify(e) if e.event == self.dock_window => self.hover_dock(None)?,
            Event::MotionNotify(e) => {
                if let Some(popup) = &mut self.popup
                    && popup.window == e.event
                    && popup.menu.point(e.event_x, e.event_y, &self.apps)
                {
                    self.show_menu()?;
                }
            }
            Event::KeyPress(e) => {
                if let Some(key) = self.key(e)?
                    && let Some(popup) = &mut self.popup
                    && let Some(action) = popup.menu.key(key, &self.apps)
                {
                    self.act(action)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn hover_dock(&mut self, target: Option<Target>) -> Result<()> {
        if self.dock.hover == target {
            return Ok(());
        }
        self.dock.hover = target;
        self.show_dock()
    }

    fn panel_click(&mut self, e: &ButtonPressEvent) -> Result<()> {
        let was_open = self.popup.is_some();
        if e.detail == 1 {
            self.close_menu()?;
        }
        if let Some(index) = self.view.workspace_at(e.event_x) {
            let Workspaces { count, current, .. } = *self.view.workspaces();
            let target = match e.detail {
                1 => index,
                4 => current.saturating_sub(1),
                5 => (current + 1).min(count - 1),
                _ => return Ok(()),
            };
            let data = [target, e.time, 0, 0, 0];
            self.ask(self.root, self.atoms._NET_CURRENT_DESKTOP, data)?;
        } else if e.detail == 1 && !was_open && self.view.search_at(e.event_x) {
            self.open_menu()?;
        }
        Ok(())
    }

    fn dock_click(&mut self, target: Option<Target>, button: u8, time: Timestamp) -> Result<()> {
        let was_open = self.popup.is_some();
        self.close_menu()?;
        let index = match target {
            Some(Target::Launcher) if button == 1 && !was_open => return self.open_menu(),
            Some(Target::Item(index)) => index,
            _ => return Ok(()),
        };
        let Some(item) = self.dock.items().get(index) else {
            return Ok(());
        };
        match (button, item.next(), item.app) {
            (1, Some(task), _) if task.active => {
                let data = [ICONIC, 0, 0, 0, 0];
                self.ask(task.window, self.atoms.WM_CHANGE_STATE, data)?;
            }
            (1, Some(task), _) => {
                let data = [FROM_PAGER, time, 0, 0, 0];
                self.ask(task.window, self.atoms._NET_ACTIVE_WINDOW, data)?;
            }
            (1 | 2, _, Some(app)) => self.apps.start(app),
            _ => {}
        }
        Ok(())
    }

    /// Send a request to the window manager.
    fn ask(&self, window: Window, kind: Atom, data: [u32; 5]) -> Result<()> {
        let message = ClientMessageEvent::new(32, window, kind, data);
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        self.conn.send_event(false, self.root, mask, message)?;
        Ok(())
    }

    // Start menu

    fn open_menu(&mut self) -> Result<()> {
        if self.apps.refresh() {
            self.update_dock(true)?;
        }
        let gap = self.pixels(dock::GAP);
        let top = self.view.size().1 + gap;
        let bottom = (self.dock_area.y as u32).saturating_sub(gap);
        let available = (
            self.screen.0.saturating_sub(2 * gap) as f32 / self.scale,
            bottom.saturating_sub(top) as f32 / self.scale,
        );
        let log_out = self.session.is_some();
        let Some(menu) = Menu::new(self.scale, available, &self.apps.list, log_out) else {
            return Ok(());
        };
        let size = whole(menu.picture());
        // Above the left edge of the dock, but on the screen.
        let right = self.screen.0.saturating_sub(size.width + gap);
        let area = Area {
            x: (self.dock_area.x as u32).min(right) as i32,
            y: bottom.saturating_sub(size.height) as i32,
            ..size
        };
        self.dock.menu_open = true;
        self.open_popup(Content::Start(menu), area)
    }

    /// Open the menu of the desktop at the pointer.
    fn open_context(&mut self, x: i16, y: i16) -> Result<()> {
        let can_quit = self.session.is_some() && std::env::var_os("ONEROS_NESTED").is_some();
        let Some(menu) = Context::new(self.scale, self.apps.terminal(), can_quit) else {
            return Ok(());
        };
        let area = Area {
            x: x.into(),
            y: y.into(),
            ..whole(menu.picture())
        };
        self.open_popup(Content::Desktop(menu), self.fit(area))
    }

    /// Move an area onto the screen.
    fn fit(&self, area: Area) -> Area {
        let fit =
            |at: i32, size: u32, screen: u32| at.min(screen.saturating_sub(size) as i32).max(0);
        Area {
            x: fit(area.x, area.width, self.screen.0),
            y: fit(area.y, area.height, self.screen.1),
            ..area
        }
    }

    /// An area of this size in the middle of the space between panel and dock.
    fn middle(&self, picture: &Pixmap) -> Area {
        let size = whole(picture);
        let (top, bottom) = (self.view.size().1 as i32, self.dock_area.y);
        self.fit(Area {
            x: (self.screen.0 as i32 - size.width as i32) / 2,
            y: top + (bottom - top - size.height as i32) / 2,
            ..size
        })
    }

    fn create(&mut self, kind: Kind) -> Result<()> {
        let at = self.popup.as_ref().map(|popup| popup.area);
        self.close_menu()?;
        let (title, detail) = match files::create(kind) {
            Ok(path) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let place = path.parent().unwrap_or(&path).display().to_string();
                (format!("Utworzono „{name}”"), place)
            }
            Err(error) => {
                eprintln!("oneros-panel: cannot create on the desktop: {error}");
                ("Nie udało się utworzyć".to_owned(), error.to_string())
            }
        };
        let Some(notice) = Notice::new(self.scale, title, detail) else {
            return Ok(());
        };
        let size = whole(notice.picture());
        let area = at.map_or_else(
            || self.middle(notice.picture()),
            |at| {
                self.fit(Area {
                    width: size.width,
                    height: size.height,
                    ..at
                })
            },
        );
        self.open_popup(Content::Notice(notice), area)
    }

    fn open_personal(&mut self) -> Result<()> {
        self.close_menu()?;
        let Some(personal) = Personal::new(self.scale, self.appearance.clone()) else {
            return Ok(());
        };
        let area = self.middle(personal.picture());
        self.open_popup(Content::Personal(personal), area)
    }

    /// Store what was chosen, tell the other components and draw with it.
    fn apply_look(&mut self) -> Result<()> {
        let Some(Popup {
            menu: Content::Personal(personal),
            ..
        }) = &self.popup
        else {
            return Ok(());
        };
        self.appearance = personal.appearance.clone();
        if let Some(path) = &self.settings {
            match settings::save_appearance(path, &self.appearance) {
                Ok(()) => {
                    let kind = self.atoms._ONEROS_APPEARANCE_CHANGED;
                    let message = ClientMessageEvent::new(32, self.root, kind, [0; 5]);
                    // The window manager listens for the first, others for the second.
                    let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::STRUCTURE_NOTIFY;
                    self.conn.send_event(false, self.root, mask, message)?;
                }
                Err(error) => eprintln!("oneros-panel: {}: {error}", path.display()),
            }
        }
        self.refresh()
    }

    fn open_popup(&mut self, mut menu: Content, area: Area) -> Result<()> {
        let mut backdrop = self.below(area)?;
        // Windows may show at the rounded corners.
        if let (Some(backdrop), Some(screen)) =
            (&mut backdrop, download(&self.conn, self.root, area)?)
        {
            backdrop.sharp = screen;
        }
        menu.prepare(&self.look, backdrop.as_ref());

        let events = EventMask::EXPOSURE
            | EventMask::BUTTON_PRESS
            | EventMask::POINTER_MOTION
            | EventMask::KEY_PRESS;
        // With both grabs, typing goes to the menu and a click elsewhere closes it.
        // They come first, so that nothing is lost once the menu is visible.
        if !self.grab()? {
            eprintln!("oneros-panel: another program holds the keyboard or pointer");
            self.dock.menu_open = false;
            return self.ungrab();
        }
        let window = window(&self.conn, self.root, events, true)?;
        self.place(window, area)?;
        self.conn.map_window(window)?;
        self.popup = Some(Popup { window, area, menu });
        self.show_dock()?;
        self.show_menu()
    }

    fn grab(&self) -> Result<bool> {
        let (now, free) = (x11rb::CURRENT_TIME, GrabMode::ASYNC);
        let events = EventMask::BUTTON_PRESS | EventMask::POINTER_MOTION;
        let none = x11rb::NONE;
        let conn = &self.conn;
        let keyboard = conn.grab_keyboard(false, self.root, now, free, free)?;
        // Events in our own windows still arrive there, all others at the root.
        let pointer = conn.grab_pointer(true, self.root, events, free, free, none, none, now)?;
        let (keyboard, pointer) = (keyboard.reply()?.status, pointer.reply()?.status);
        Ok(keyboard == GrabStatus::SUCCESS && pointer == GrabStatus::SUCCESS)
    }

    fn ungrab(&self) -> Result<()> {
        self.conn.ungrab_keyboard(x11rb::CURRENT_TIME)?;
        self.conn.ungrab_pointer(x11rb::CURRENT_TIME)?;
        Ok(())
    }

    fn close_menu(&mut self) -> Result<()> {
        if let Some(popup) = self.popup.take() {
            self.ungrab()?;
            self.conn.destroy_window(popup.window)?;
            self.dock.menu_open = false;
            self.show_dock()?;
        }
        Ok(())
    }

    fn show_menu(&mut self) -> Result<()> {
        if let Some(popup) = &mut self.popup {
            popup.menu.draw(&mut self.fonts, &self.look, &self.apps);
            let picture = popup.menu.picture();
            let area = whole(picture);
            upload(&self.conn, popup.window, self.gc, picture, area)?;
        }
        Ok(())
    }

    fn menu_click(&mut self, e: &ButtonPressEvent) -> Result<()> {
        // Not on a window that lies on the desktop.
        let desktop = e.event == self.root && e.child == x11rb::NONE;
        if e.detail == 3 && desktop {
            self.close_menu()?;
            return self.open_context(e.root_x, e.root_y);
        }
        let Some(popup) = &mut self.popup else {
            return Ok(());
        };
        let inside = e.event == popup.window;
        let action = match e.detail {
            1..=3 if !inside => Some(Action::Close),
            1 => popup.menu.click(e.event_x, e.event_y, &self.apps),
            4 | 5 if inside => popup.menu.scroll(e.detail == 5),
            _ => None,
        };
        action.map_or(Ok(()), |action| self.act(action))
    }

    fn act(&mut self, action: Action) -> Result<()> {
        match action {
            Action::Close => self.close_menu(),
            Action::Redraw => self.show_menu(),
            Action::Start(app) => {
                self.close_menu()?;
                self.apps.start(app);
                Ok(())
            }
            Action::Create(kind) => self.create(kind),
            Action::Personalize => self.open_personal(),
            Action::ApplyLook => self.apply_look(),
            Action::TogglePin(app) => {
                if self.apps.toggle_pin(app) {
                    self.apps.save_pins();
                    self.show_menu()?;
                }
                Ok(())
            }
            Action::LogOut => {
                self.close_menu()?;
                if let Some(session) = self.session {
                    kill(session, Signal::SIGTERM)?;
                }
                Ok(())
            }
        }
    }

    /// What a key press means on the current layout.
    fn key(&self, e: &KeyPressEvent) -> Result<Option<Key>> {
        let map = self.conn.get_keyboard_mapping(e.detail, 1)?.reply()?;
        let state = u16::from(e.state);
        let shift = usize::from(state & u16::from(ModMask::SHIFT) != 0);
        let level3 = usize::from(state & u16::from(ModMask::M5) != 0);
        let group = usize::from(state >> 13 & 1);
        // Groups 1 and 2 with two levels each, then the levels reached by AltGr.
        let columns = [2 * group + 4 * level3 + shift, 2 * group + shift, shift, 0];
        let Some(symbol) = columns
            .into_iter()
            .filter_map(|column| map.keysyms.get(column).copied())
            .find(|symbol| *symbol != x11rb::NO_SYMBOL)
        else {
            return Ok(None);
        };
        let commands = u16::from(ModMask::CONTROL | ModMask::M1 | ModMask::M4);
        Ok(match Keysym::from(symbol) {
            Keysym::Up => Some(Key::Up),
            Keysym::Down => Some(Key::Down),
            Keysym::Left => Some(Key::Left),
            Keysym::Right => Some(Key::Right),
            Keysym::Tab => Some(Key::Tab),
            Keysym::ISO_Left_Tab => Some(Key::Left),
            Keysym::Prior => Some(Key::PageUp),
            Keysym::Next => Some(Key::PageDown),
            Keysym::Home => Some(Key::Home),
            Keysym::End => Some(Key::End),
            Keysym::Return | Keysym::KP_Enter => Some(Key::Enter),
            Keysym::Escape => Some(Key::Escape),
            Keysym::BackSpace => Some(Key::Backspace),
            _ if state & commands != 0 => None,
            symbol => symbol.key_char().map(Key::Character),
        })
    }

    // Windows

    /// Read the state of windows and workspaces, and show what changed.
    fn read_windows(&mut self) -> Result<()> {
        let read = |window, property| read32(&self.conn, window, property);
        let first = |values: Vec<u32>| values.first().copied();
        let active = first(read(self.root, self.atoms._NET_ACTIVE_WINDOW)?);
        let mut occupied = Vec::new();
        let mut tasks = Vec::new();
        for window in read(self.root, self.atoms._NET_CLIENT_LIST)? {
            if !self.tasks.iter().any(|task| task.window == window) {
                let watch = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
                self.conn
                    .change_window_attributes(window, &watch)?
                    .ignore_error();
            }
            occupied.extend(first(read(window, self.atoms._NET_WM_DESKTOP)?));
            let state = read(window, self.atoms._NET_WM_STATE)?;
            tasks.push(Task {
                window,
                class: self.class(window)?,
                hidden: state.contains(&self.atoms._NET_WM_STATE_HIDDEN),
                active: active == Some(window),
            });
        }
        occupied.sort_unstable();
        occupied.dedup();
        let count = first(read(self.root, self.atoms._NET_NUMBER_OF_DESKTOPS)?);
        let current = first(read(self.root, self.atoms._NET_CURRENT_DESKTOP)?);
        let workspaces = Workspaces {
            count: count.unwrap_or(1).clamp(1, 9),
            current: current.unwrap_or(0),
            occupied,
        };
        if let Some(span) = self.view.set_workspaces(&mut self.fonts, workspaces) {
            self.show_panel(span)?;
        }
        if tasks != self.tasks {
            self.tasks = tasks;
            self.update_dock(false)?;
        }
        Ok(())
    }

    /// The class of a window, or its instance name if the class is empty.
    fn class(&self, window: Window) -> Result<String> {
        let (property, kind) = (AtomEnum::WM_CLASS, AtomEnum::STRING);
        let request = self
            .conn
            .get_property(false, window, property, kind, 0, 256)?;
        let value = request.reply().map(|r| r.value).unwrap_or_default();
        let mut parts = value.split(|byte| *byte == 0);
        let instance = parts.next().unwrap_or_default();
        let class = parts.next().filter(|c| !c.is_empty()).unwrap_or(instance);
        Ok(String::from_utf8_lossy(class).into_owned())
    }
}
