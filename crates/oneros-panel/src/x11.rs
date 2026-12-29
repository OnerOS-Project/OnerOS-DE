//! The panel, dock and start menu as X11 windows.

mod calendar;
mod desktop;
mod hardware;
mod monitors;
pub mod motion;
mod notices;
mod preferences;
mod screen;
mod stages;
mod tray;
mod typing;
mod windows;

use std::collections::HashMap;
use std::os::fd::AsFd as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::time::{Duration, Instant};

use nix::errno::Errno;
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use oneros_core::adjust::Adjust;
use oneros_core::appearance::Appearance;
use oneros_core::color::Rgb;
use oneros_core::lock::{self, is_nested};
use oneros_core::mime::Openers;
use oneros_core::programs;
use oneros_core::settings;
use oneros_core::toolkit;
use oneros_draw::{Fonts, Icon, Pixmap};
use oneros_ui::clock::MinuteTimer;
use oneros_ui::{Fields, Held, Key, Look, due, timeout};
use oneros_x11::clipboard::Clipboard;
use oneros_x11::{
    Area, Backdrop, Wallpaper, WallpaperAtoms, create_window, displays, download, grab,
    keep_picture, next_event, place, read_digit, read_key, read32, round_corners, show_popup,
    ungrab, upload, whole,
};
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use self::tray::Corner;
use crate::Result;
use crate::agenda::Agenda;
use crate::apps::{self, Apps};
use crate::calendar::{Calendar, Reminder};
use crate::capture::Capture;
use crate::context::{self, Context, Notice};
use crate::devices;
use crate::dock::{self, Dock, Target, Task};
use crate::files::{self, Kind};
use crate::finder::{self, Chosen, Finder};
use crate::inbox::{self, Inbox};
use crate::leave::Abilities;
use crate::menu::{self, Action, Menu};
use crate::naming::{self, Naming};
use crate::notices::Notices;
use crate::offer::{self, Offer};
use crate::overview::Overview;
use crate::player::Player;
use crate::post::Post;
use crate::preferences::{Page, Preferences};
use crate::previews::{self, Hit, Preview, Previews};
use crate::project::{self, Project};
use crate::quick::{self, Quick, Switch};
use crate::search::{self, News, Search};
use crate::switcher::Switcher;
use crate::system::{self, State, Toggle};
use crate::view::{Span, Typing, View, Workspaces};
use crate::xsettings::Settings;
use desktop::Icons;
use hardware::Hardware;
use monitors::Question;
use motion::{Bar, Side, Slide};
use stages::{Route, Stage};
use typing::Surface;

/// `WM_CHANGE_STATE` value that asks to minimize.
const ICONIC: u32 = 3;
/// Says that a request comes from a panel, not from an application.
const FROM_PAGER: u32 = 2;
/// Pointer movement, in logical pixels, that turns a click into a drag.
const DRAG_THRESHOLD: f32 = 6.0;
const DOUBLE_CLICK_MS: u32 = 400;
/// Shows the screen on a television.
const CASTER: &str = "gnome-network-displays";
/// How long the pointer rests on the dock before pictures of windows appear,
/// and how long it may be away before they go.
const HOVER: Duration = Duration::from_millis(300);
/// Time for windows to draw themselves, and for changes in a folder to end.
const SETTLE: Duration = Duration::from_millis(400);

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        UTF8_STRING,
        WM_CHANGE_STATE,
        WM_DELETE_WINDOW,
        WM_PROTOCOLS,
        _NET_ACTIVE_WINDOW,
        _NET_CLIENT_LIST,
        _NET_CLIENT_LIST_STACKING,
        _NET_CLOSE_WINDOW,
        _NET_CURRENT_DESKTOP,
        _NET_NUMBER_OF_DESKTOPS,
        _NET_SUPPORTED,
        _NET_SUPPORTING_WM_CHECK,
        _NET_WM_DESKTOP,
        _NET_WM_NAME,
        _NET_WM_STATE,
        _NET_WM_STATE_HIDDEN,
        _NET_WM_STRUT_PARTIAL,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DESKTOP,
        _NET_WM_WINDOW_TYPE_DOCK,
        _ONEROS_ADJUST,
        _ONEROS_APPEARANCE_CHANGED,
        _ONEROS_BAR_AREA,
        _ONEROS_BAR_TOUCHED,
        _ONEROS_FINDER,
        _ONEROS_HOST,
        _ONEROS_LAUNCH,
        _ONEROS_OVERVIEW,
        _ONEROS_PROJECT,
        _ONEROS_SNAP,
        _ONEROS_SNAP_OFFER,
        _ONEROS_SWITCHER,
    }
}

enum Content {
    Start(Menu),
    Desktop(Context),
    Notice(Notice),
    Finder(Finder),
    Quick(Quick),
    Overview(Overview),
    Offer(Offer),
    Project(Project),
    Naming(Naming),
    Inbox(Inbox),
}

impl Content {
    fn picture(&self) -> &Pixmap {
        match self {
            Self::Start(menu) => menu.picture(),
            Self::Desktop(menu) => menu.picture(),
            Self::Notice(menu) => menu.picture(),
            Self::Finder(menu) => menu.picture(),
            Self::Quick(menu) => menu.picture(),
            Self::Overview(menu) => menu.picture(),
            Self::Offer(menu) => menu.picture(),
            Self::Project(menu) => menu.picture(),
            Self::Naming(menu) => menu.picture(),
            Self::Inbox(menu) => menu.picture(),
        }
    }

    fn radius(&self) -> f32 {
        match self {
            Self::Start(_) => menu::RADIUS,
            Self::Desktop(_) | Self::Notice(_) => context::RADIUS,
            Self::Finder(_) => finder::RADIUS,
            Self::Quick(_) => quick::RADIUS,
            Self::Overview(_) => 0.0,
            Self::Offer(_) => offer::RADIUS,
            Self::Project(_) => project::RADIUS,
            Self::Naming(_) => naming::RADIUS,
            Self::Inbox(_) => inbox::RADIUS,
        }
    }

    fn prepare(&mut self, look: &Look, backdrop: Option<&Backdrop>) {
        match self {
            Self::Start(menu) => menu.prepare(look, backdrop),
            Self::Desktop(menu) => menu.prepare(look, backdrop),
            Self::Notice(menu) => menu.prepare(look, backdrop),
            Self::Finder(menu) => menu.prepare(look, backdrop),
            Self::Quick(menu) => menu.prepare(look, backdrop),
            Self::Overview(menu) => menu.prepare(look, backdrop),
            Self::Offer(menu) => menu.prepare(look, backdrop),
            Self::Project(menu) => menu.prepare(look, backdrop),
            Self::Naming(menu) => menu.prepare(look, backdrop),
            Self::Inbox(menu) => menu.prepare(look, backdrop),
        }
    }

    fn draw(&mut self, fonts: &mut Fonts, look: &Look, apps: &Apps) {
        match self {
            Self::Start(menu) => menu.draw(fonts, look, apps),
            Self::Desktop(menu) => menu.draw(fonts, look),
            Self::Notice(menu) => menu.draw(fonts, look),
            Self::Finder(menu) => menu.draw(fonts, look, apps),
            Self::Quick(menu) => menu.draw(fonts, look, &chrono::Local::now()),
            Self::Overview(menu) => menu.draw(fonts, look),
            Self::Offer(menu) => menu.draw(fonts, look),
            Self::Project(menu) => menu.draw(fonts, look),
            Self::Naming(menu) => menu.draw(fonts, look),
            Self::Inbox(menu) => menu.draw(fonts, look, &chrono::Local::now()),
        }
    }

    fn point(&mut self, x: i16, y: i16, apps: &Apps) -> bool {
        match self {
            Self::Start(menu) => menu.point(x, y, apps),
            Self::Desktop(menu) => menu.point(x, y),
            Self::Notice(_) => false,
            Self::Finder(menu) => menu.point(x, y),
            Self::Quick(menu) => menu.point(x, y),
            Self::Overview(menu) => menu.point(x, y),
            Self::Offer(menu) => menu.point(x, y),
            Self::Project(menu) => menu.point(x, y),
            Self::Naming(menu) => menu.point(x, y),
            Self::Inbox(menu) => menu.point(x, y),
        }
    }

    fn click(&mut self, x: i16, y: i16, apps: &Apps) -> Option<Action> {
        match self {
            Self::Start(menu) => menu.click(x, y, apps),
            Self::Desktop(menu) => menu.click(x, y),
            Self::Notice(_) => Some(Action::Close),
            Self::Finder(menu) => menu.click(x, y, &apps.list),
            Self::Quick(menu) => menu.click(x, y),
            Self::Overview(menu) => Some(menu.click(x, y)),
            Self::Offer(menu) => Some(menu.click(x, y)),
            Self::Project(menu) => menu.click(x, y),
            Self::Naming(menu) => Some(menu.click(x, y)),
            Self::Inbox(menu) => menu.click(x, y),
        }
    }

    fn scroll(&mut self, down: bool) -> Option<Action> {
        match self {
            Self::Start(menu) => menu.scroll(down),
            Self::Finder(menu) => menu.scroll(down),
            Self::Quick(menu) => menu.scroll(!down),
            Self::Inbox(menu) => menu.scroll(!down),
            _ => None,
        }
    }

    fn key(&mut self, key: Key, held: Held, apps: &Apps) -> Option<Action> {
        match self {
            Self::Start(menu) => menu.key(key, &apps.list),
            Self::Desktop(menu) => menu.key(key),
            Self::Notice(_) => Some(Action::Close),
            Self::Finder(menu) => menu.key(key, &apps.list),
            Self::Quick(menu) => menu.key(key),
            Self::Overview(menu) => menu.key(key),
            Self::Offer(menu) => menu.key(key),
            Self::Project(menu) => menu.key(key),
            Self::Naming(menu) => Some(menu.key(key, held)),
            Self::Inbox(menu) => menu.key(key),
        }
    }

    fn fields(&mut self) -> Option<&mut dyn Fields> {
        match self {
            Self::Start(menu) => Some(menu),
            Self::Finder(menu) => Some(menu),
            Self::Naming(menu) => Some(menu),
            _ => None,
        }
    }

    /// Whether the pointer holds something that follows it everywhere.
    fn is_held(&self) -> bool {
        match self {
            Self::Start(menu) => menu.is_scrolling(),
            Self::Quick(menu) => menu.is_held(),
            Self::Overview(menu) => menu.is_held(),
            _ => false,
        }
    }

    fn release(&mut self) -> Option<Action> {
        match self {
            Self::Start(menu) => menu.release().then_some(Action::Redraw),
            Self::Quick(menu) => menu.release(),
            Self::Overview(menu) => menu.release(),
            Self::Naming(menu) => {
                menu.release();
                None
            }
            _ => None,
        }
    }

    /// The look as chosen in this surface, which stays open to show it.
    fn appearance(&self) -> Option<&Appearance> {
        match self {
            Self::Quick(menu) => Some(&menu.appearance),
            _ => None,
        }
    }
}

struct Popup {
    window: Window,
    area: Area,
    menu: Content,
}

/// A press on an item of the dock, which becomes a click or a drag.
struct Press {
    target: Target,
    app: Option<usize>,
    x: i16,
    /// Where the item is held, from its left edge.
    grip: f32,
    moving: bool,
}

/// What applications were last told.
struct Toolkits {
    settings: Option<Settings>,
    /// Accent and icon theme.
    look: Option<(Rgb, Option<String>)>,
}

/// Things to do later. Each happens once, so nothing runs while idle.
#[derive(Default)]
struct Deadlines {
    /// Show the windows of the item below the pointer.
    show: Option<Instant>,
    /// Hide them.
    hide: Option<Instant>,
    /// Store a picture of the screen.
    screenshot: Option<Instant>,
    /// Read the folder of the desktop again.
    icons: Option<Instant>,
    /// Show what is being switched.
    switcher: Option<Instant>,
    /// Count the seconds until the former arrangement of monitors comes back.
    question: Option<Instant>,
    /// Show the next step of a changing layout.
    frame: Option<Instant>,
    /// See whether panel and dock go out of the way.
    bars: Option<Instant>,
    /// Move them, or a popup, one step further.
    slide: Option<Instant>,
    /// Let the icons of the dock rise or sink one step further.
    lift: Option<Instant>,
    /// The next step from one page of the settings to another.
    turn: Option<Instant>,
    /// Open the menu of a field that is pressed for long.
    hold: Option<Instant>,
    /// Show another second of what plays.
    music: Option<Instant>,
    /// A notification leaves the screen.
    notices: Option<Instant>,
    /// See how much the desktop takes, while the settings show it.
    usage: Option<Instant>,
    /// See whether our windows still show the glass of their place.
    ground: Option<Instant>,
    /// The card for a key goes.
    card: Option<Instant>,
}

impl Deadlines {
    fn timeout(&self) -> PollTimeout {
        timeout([
            self.show,
            self.hide,
            self.screenshot,
            self.icons,
            self.switcher,
            self.question,
            self.frame,
            self.bars,
            self.slide,
            self.ground,
            self.lift,
            self.turn,
            self.usage,
            self.music,
            self.hold,
            self.notices,
            self.card,
        ])
    }
}

struct Shell {
    conn: RustConnection,
    root: Window,
    /// Everything together, and the monitors in use, the primary one first.
    screen: (u32, u32),
    monitors: Vec<Area>,
    /// The monitor whose panel and dock are in use. Popups open there.
    stage: Area,
    /// Whether that is the primary one.
    primary: bool,
    /// Whether it has a panel and a dock.
    shown: [bool; 2],
    /// Panels and docks of the other monitors.
    others: Vec<Stage>,
    /// Connected monitors, and the question whether to keep a new arrangement.
    connected: Vec<String>,
    question: Option<Question>,
    scale: f32,
    /// The scale does not follow the settings.
    fixed: bool,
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
    icons: Icons,
    tasks: Vec<Task>,
    /// The current workspace.
    workspace: u32,
    view: View,
    panel_window: Window,
    dock: Dock,
    dock_window: Window,
    dock_area: Area,
    popup: Option<Popup>,
    /// The popup on its way to its place.
    slide: Option<Slide>,
    /// How panel and dock go out of the way, in this order.
    bars: [Bar; 2],
    /// The start menu, while the menu of an application lies above it.
    under: Option<Popup>,
    press: Option<Press>,
    /// For GTK applications.
    toolkits: Option<Toolkits>,
    capture: Option<Capture>,
    pictures: HashMap<Window, Rc<Pixmap>>,
    previews: Option<(Window, Previews)>,
    switcher: Option<(Window, Switcher)>,
    preferences: Option<(Window, Preferences)>,
    calendar: Option<(Window, Calendar)>,
    /// Whether it has to be drawn.
    calendar_changed: bool,
    agenda: Rc<Agenda>,
    reminder: Option<(Window, Reminder)>,
    /// When events were last looked through for reminders.
    reminded: Option<chrono::NaiveDateTime>,
    /// Whether the screen has the warm colours of the night light.
    warm: bool,
    /// Last click on the number of the current workspace.
    workspace_click: Option<Timestamp>,
    deadlines: Deadlines,
    search: Search,
    clipboard: Clipboard,
    /// Which of our surfaces wants what is in the clipboard.
    pasting: Option<Surface>,
    text_click: Option<(Timestamp, i16, i16)>,
    /// What plays music, while the action center is open.
    player: Option<Player>,
    /// Notifications: where they come from, all of them, and their window.
    post: Option<Post>,
    notices: Notices,
    notices_window: Option<Window>,
    tray: Corner,
    hardware: Hardware,
    /// The session manager, if it started us.
    session: Option<Pid>,
}

#[derive(Default)]
struct Changes {
    windows: bool,
    switcher: bool,
    offer: bool,
    wallpaper: bool,
    monitors: bool,
}

/// How the panel was started.
#[derive(Default)]
pub struct Options {
    /// Device pixels for each logical one, in place of the settings.
    pub scale: Option<f32>,
    pub settings: Option<PathBuf>,
    pub session: Option<Pid>,
    /// Begin with the settings of the monitors.
    pub displays: bool,
}

/// Start anew in the same process, for another scale. The session manager does
/// not notice, and no window that is not ours is touched.
fn start_anew() -> std::io::Error {
    let mut arguments: Vec<_> = std::env::args_os().skip(1).collect();
    if !arguments.iter().any(|argument| argument == "--open") {
        arguments.extend(["--open".into(), "displays".into()]);
    }
    match std::env::current_exe() {
        Ok(program) => Command::new(program).args(arguments).exec(),
        Err(error) => error,
    }
}

/// Show the shell until the display goes away.
pub fn run(options: Options) -> Result<()> {
    let timer = MinuteTimer::new()?;
    let displays = options.displays;
    let mut shell = Shell::new(options)?;
    shell.set_clock(timer.next()?)?;
    shell.restore_screens()?;
    shell.read_windows()?;
    shell.refresh()?;
    // Drawn before they are shown; the first expose events send the pictures.
    shell.on_all(|shell| shell.map_bars())?;
    shell.read_desktop()?;
    shell.on_minute()?;
    shell.listen_for_notices();
    shell.listen_to_tray();
    shell.listen_to_hardware();
    if displays {
        shell.open_settings(Page::Displays)?;
    }
    oneros_core::note!(
        "oneros-panel: ready, font {}, {} applications",
        shell.fonts.family(),
        shell.apps.list.len()
    );

    let mut waiting = None;
    loop {
        let mut changes = Changes::default();
        while let Some(event) = next_event(&shell.conn, &mut waiting)? {
            shell.handle(&event, &mut changes)?;
        }
        if changes.monitors {
            changes.wallpaper |= shell.read_monitors()?;
        }
        if changes.wallpaper {
            shell.refresh()?;
        }
        if changes.windows {
            shell.read_windows()?;
        }
        if changes.switcher {
            shell.read_switcher()?;
        }
        if changes.offer {
            shell.read_offer()?;
        }
        if changes.windows
            || changes.wallpaper
            || changes.switcher
            || changes.offer
            || changes.monitors
        {
            // Replies read here may have brought events along with them.
            continue;
        }
        shell.on_time()?;
        shell.conn.flush()?;
        // Sending can also have received events. They wait in the connection,
        // where `poll` does not see them.
        waiting = shell.conn.poll_for_event()?;
        if waiting.is_some() {
            continue;
        }
        let mut sources = vec![
            PollFd::new(shell.conn.stream().as_fd(), PollFlags::POLLIN),
            PollFd::new(timer.as_fd(), PollFlags::POLLIN),
            PollFd::new(shell.search.as_fd(), PollFlags::POLLIN),
            PollFd::new(shell.icons.as_fd(), PollFlags::POLLIN),
        ];
        // Its place is that of the player if there is none.
        let post = shell.post.as_ref().map(|post| {
            sources.push(PollFd::new(post.as_fd(), PollFlags::POLLIN));
            sources.len() - 1
        });
        let tray = shell.tray.line.as_ref().map(|tray| {
            sources.push(PollFd::new(tray.as_fd(), PollFlags::POLLIN));
            sources.len() - 1
        });
        let mixer = shell.hardware.mixer.as_ref().map(|mixer| {
            sources.push(PollFd::new(mixer.as_fd(), PollFlags::POLLIN));
            sources.len() - 1
        });
        let devices = shell.hardware.devices.as_ref().map(|devices| {
            sources.push(PollFd::new(devices.as_fd(), PollFlags::POLLIN));
            sources.len() - 1
        });
        let music = sources.len();
        if let Some(player) = &shell.player {
            sources.push(PollFd::new(player.as_fd(), PollFlags::POLLIN));
        }
        match poll(&mut sources, shell.deadlines.timeout()) {
            Ok(_) | Err(Errno::EINTR) => {}
            Err(error) => return Err(error.into()),
        }
        let ready = |at: usize| sources.get(at).is_some_and(|s| s.any() == Some(true));
        let [clock, search, icons, music] = [1, 2, 3, music].map(ready);
        let [post, tray, mixer, devices] =
            [post, tray, mixer, devices].map(|at| at.is_some_and(ready));
        if post {
            shell.read_post()?;
        }
        if tray {
            shell.read_tray()?;
        }
        if mixer {
            shell.read_mixer()?;
        }
        if devices {
            shell.read_devices()?;
        }
        if music {
            shell.show_player()?;
        }
        if icons {
            shell.desktop_changed();
        }
        if search {
            shell.show_found()?;
        }
        if clock {
            shell.apps.reap();
            shell.set_clock(timer.next()?)?;
            if matches!(&shell.popup, Some(p) if matches!(p.menu, Content::Quick(_) | Content::Inbox(_)))
            {
                shell.show_menu()?;
            }
            shell.on_minute()?;
            shell.tell_devices(devices::Word::Glance);
        }
    }
}

fn window(conn: &RustConnection, root: Window, events: EventMask, popup: bool) -> Result<Window> {
    create_window(conn, root, "oneros-panel", events, popup)
}

impl Shell {
    fn new(options: Options) -> Result<Self> {
        let (settings, session) = (options.settings, options.session);
        let appearance = settings::appearance("oneros-panel", settings.as_deref());
        let scale = options.scale.unwrap_or(appearance.scale());
        let (conn, screen) = x11rb::connect(None)?;
        let number = screen;
        let screen = &conn.setup().roots[screen];
        if screen.root_depth != 24 {
            return Err("only 24-bit screens are supported".into());
        }
        let (root, visual) = (screen.root, screen.root_visual);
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
            oneros_core::note!("oneros-panel: another program handles clicks on the desktop");
        }

        let (panel_window, dock_window, bars) = stages::windows(&conn, root, &atoms)?;
        displays::watch(&conn, root)?;
        let monitors = displays::monitors(&conn, root)?;
        let stage = monitors[0];
        let clipboard = Clipboard::new(&conn, panel_window)?;
        let gc = conn.generate_id()?;
        let aux = CreateGCAux::new().graphics_exposures(0);
        conn.create_gc(gc, panel_window, &aux)?;

        // Only a session makes applications look for these.
        let toolkits = if session.is_some() {
            Some(Toolkits {
                settings: Settings::new(&conn, number, root)?,
                look: None,
            })
        } else {
            None
        };
        let capture = Capture::new(&conn, root, visual, scale)?;
        let look = Look::new(&appearance, None);
        let view = View::new(stage.width, scale, look).ok_or("invalid screen size")?;
        let dock = Dock::new(scale, (1.0, 1.0), Vec::new()).ok_or("invalid screen size")?;
        Ok(Self {
            dock_area: whole(dock.picture()),
            conn,
            root,
            screen: size,
            monitors,
            stage,
            primary: true,
            shown: [true; 2],
            others: Vec::new(),
            connected: Vec::new(),
            question: None,
            scale,
            fixed: options.scale.is_some(),
            gc,
            atoms,
            wallpaper_atoms,
            wallpaper: None,
            settings,
            appearance,
            look,
            fonts: Fonts::default(),
            apps: Apps::load(),
            icons: Icons::new()?,
            tasks: Vec::new(),
            workspace: 0,
            view,
            panel_window,
            dock,
            dock_window,
            popup: None,
            slide: None,
            bars,
            under: None,
            press: None,
            toolkits,
            capture,
            pictures: HashMap::new(),
            previews: None,
            switcher: None,
            preferences: None,
            calendar: None,
            calendar_changed: false,
            agenda: Rc::new(Agenda::new(oneros_core::settings::calendar())),
            reminder: None,
            reminded: None,
            warm: false,
            workspace_click: None,
            deadlines: Deadlines::default(),
            search: Search::new()?,
            clipboard,
            pasting: None,
            text_click: None,
            player: None,
            post: None,
            notices: Notices::default(),
            notices_window: None,
            tray: Corner::default(),
            hardware: Hardware::default(),
            session,
        })
    }

    fn pixels(&self, logical: f32) -> u32 {
        (logical * self.scale).round() as u32
    }

    // Drawing

    /// Take over the screen size and wallpaper, and draw everything.
    /// Give applications the look, if it is new.
    fn update_toolkits(&mut self) -> Result<()> {
        let accent = self.appearance.accent();
        let Some(toolkits) = &mut self.toolkits else {
            return Ok(());
        };
        let icons = toolkit::icon_theme(self.appearance.icons.as_deref());
        let look = (accent, icons.clone());
        if toolkits.look.as_ref() == Some(&look) {
            return Ok(());
        }
        toolkits.look = Some(look);
        let font = self.fonts.family();
        if let Err(error) = toolkit::write(accent, font, icons.as_deref()) {
            oneros_core::note!("oneros-panel: cannot write the look of applications: {error}");
            return Ok(());
        }
        if let Some(settings) = &mut toolkits.settings {
            let percent = self.appearance.percent();
            settings.publish(&self.conn, accent, font, icons.as_deref(), percent)?;
            if percent != 100 {
                crate::xsettings::write_resources(&self.conn, self.root, percent)?;
            }
        }
        Ok(())
    }

    fn refresh(&mut self) -> Result<()> {
        self.update_toolkits()?;
        self.arrange_stages()?;
        if self.apps.style(&self.appearance) {
            self.forget_tiles()?;
            self.deadlines.icons = Some(Instant::now());
        }
        self.apply_night_light()?;
        self.hide_previews()?;
        // What changes the look stays, to show it.
        let stays = |popup: &Popup| popup.menu.appearance().is_some();
        if !self.popup.as_ref().is_some_and(stays) {
            self.close_menu()?;
        }
        self.wallpaper = Wallpaper::read(&self.conn, self.root, &self.wallpaper_atoms)?;
        let least = self.wallpaper.map(|w| f64::from(w.least_opacity) / 100.0);
        self.look = Look::new(&self.appearance, least);

        self.on_all(Self::refresh_panel)?;
        self.update_dock(true)?;
        self.arrange_icons()?;
        if let Some(mut popup) = self.popup.take() {
            // The resolution may have changed.
            popup.area = self.fit(popup.area);
            self.place(popup.window, popup.area)?;
            let backdrop = self.below(popup.area)?;
            popup.menu.prepare(&self.look, backdrop.as_ref());
            self.popup = Some(popup);
            self.show_menu()?;
        }
        if let Some((_, view)) = &mut self.preferences {
            view.appearance = self.appearance.clone();
        }
        if let Some((_, view)) = &mut self.calendar {
            view.appearance = self.appearance.clone();
        }
        self.show_notices()?;
        // The icon theme may be another one.
        self.show_tray()?;
        self.show_ground()
    }

    /// Draw the panel of this monitor again.
    fn refresh_panel(&mut self) -> Result<()> {
        let panel = Area {
            height: View::height(self.stage.width, self.scale).min(self.stage.height),
            ..self.stage
        };
        // The panel covers its whole area, so opaque needs nothing from below.
        let backdrop = if self.look.bar.alpha < 1.0 {
            self.below(panel)?
        } else {
            None
        };
        let span = self
            .view
            .adapt(
                &mut self.fonts,
                self.stage.width,
                self.look,
                backdrop.as_ref(),
            )
            .ok_or("invalid screen size")?;
        let (width, height) = self.view.size();
        self.place_bar(Side::Panel)?;
        let (left, top) = (self.stage.x as u32, self.stage.y as u32);
        let mut strut = [0; 12];
        strut[2] = top + height;
        (strut[8], strut[9]) = (left, left + width - 1);
        self.reserve_bar(Side::Panel, strut)?;
        self.announce_bar(Side::Panel)?;
        self.show_panel(span)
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

    /// Show the current windows in every dock. `background` tells that what lies
    /// below may have changed.
    fn update_dock(&mut self, background: bool) -> Result<()> {
        self.on_all(|shell| shell.update_this_dock(background))
    }

    fn update_this_dock(&mut self, background: bool) -> Result<()> {
        let tasks = if self.appearance.dock_all_workspaces {
            self.tasks.clone()
        } else {
            dock::here(&self.tasks, self.workspace)
        };
        let items = dock::items(&self.apps.list, &self.apps.docked, &tasks);
        let Area { width, height, .. } = self.stage;
        let screen = (width as f32 / self.scale, height as f32 / self.scale);
        let mut dock = Dock::new(self.scale, screen, items).ok_or("invalid screen size")?;
        if !background && dock.items() == self.dock.items() {
            return Ok(());
        }
        dock.zoom = f32::from(self.appearance.dock_zoom_size()) / 100.0;
        dock.hover = self.dock.hover;
        dock.raised = std::mem::take(&mut self.dock.raised);
        dock.menu_open = self.dock.menu_open;
        dock.bell_open = self.dock.bell_open;
        dock.unread = self.notices.unread;
        dock.quiet = self.appearance.do_not_disturb;
        dock.dragged = self.dock.dragged;
        let size = whole(dock.picture());
        let gap = self.pixels(dock::GAP);
        let area = Area {
            x: self.stage.x + (width.saturating_sub(size.width) / 2) as i32,
            y: self.stage.y + height.saturating_sub(size.height + gap) as i32,
            ..size
        };
        let backdrop = self.below(area)?;
        dock.prepare(&self.look, backdrop.as_ref());
        self.dock = dock;
        let moved = area != self.dock_area;
        if moved {
            // The menu hangs on the dock's edge; the pointer may be elsewhere now.
            self.dock.hover = None;
            self.dock_area = area;
            self.place_bar(Side::Dock)?;
            self.round(self.dock_window, area, dock::RADIUS)?;
        }
        if moved || background {
            let mut strut = [0; 12];
            strut[3] = self.screen.1.saturating_sub(area.y as u32);
            (strut[10], strut[11]) = (area.x as u32, area.x as u32 + area.width - 1);
            self.reserve_bar(Side::Dock, strut)?;
            self.announce_bar(Side::Dock)?;
        }
        self.show_dock()
    }

    fn place(&self, window: Window, area: Area) -> Result<()> {
        place(&self.conn, window, area)
    }

    // Events

    fn handle(&mut self, event: &Event, changes: &mut Changes) -> Result<()> {
        match self.route(event)? {
            Route::Here => self.handle_here(event, changes),
            Route::There(at) => self.on(at, |shell| shell.handle_here(event, changes)),
            Route::Nowhere => Ok(()),
        }
    }

    fn handle_here(&mut self, event: &Event, changes: &mut Changes) -> Result<()> {
        if self.type_event(event)? {
            return Ok(());
        }
        if self.notices_event(event)? {
            return Ok(());
        }
        if self.calendar_event(event)? {
            return Ok(());
        }
        match event {
            Event::Expose(e) => {
                let area = Area {
                    x: e.x.into(),
                    y: e.y.into(),
                    width: e.width.into(),
                    height: e.height.into(),
                };
                if self.is_settings(e.window) {
                    return self.expose_settings(area);
                }
                let picture = match &self.popup {
                    _ if e.window == self.panel_window => self.view.picture(),
                    _ if e.window == self.dock_window => self.dock.picture(),
                    Some(popup) if e.window == popup.window => popup.menu.picture(),
                    _ if self.is_under(e.window) => return Ok(()),
                    _ => match &self.previews {
                        Some((window, view)) if e.window == *window => view.picture(),
                        _ => match &self.switcher {
                            Some((window, view)) if e.window == *window => view.picture(),
                            _ => return Ok(()),
                        },
                    },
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
            Event::ClientMessage(e) if e.type_ == self.atoms._ONEROS_ADJUST => {
                if let Some(adjust) = Adjust::from_number(e.data.as_data32()[0]) {
                    self.adjust(adjust)?;
                }
            }
            Event::ClientMessage(e) if e.type_ == self.atoms._ONEROS_OVERVIEW => {
                self.go_to_pointer()?;
                self.open_overview()?;
            }
            Event::ClientMessage(e) if e.type_ == self.atoms._ONEROS_FINDER => {
                self.go_to_pointer()?;
                self.open_finder()?;
            }
            Event::ClientMessage(e) if e.type_ == self.atoms._ONEROS_PROJECT => {
                self.open_project()?;
            }
            Event::ClientMessage(e)
                if e.type_ == self.atoms.WM_PROTOCOLS && self.is_settings(e.window) =>
            {
                if e.data.as_data32()[0] == self.atoms.WM_DELETE_WINDOW {
                    self.close_settings()?;
                }
            }
            Event::ConfigureNotify(e) if self.is_settings(e.window) => {
                let size = (e.width.into(), e.height.into());
                let another = |p: &mut (Window, Preferences)| p.1.resize(size);
                if self.preferences.as_mut().is_some_and(another) {
                    self.ground_settings()?;
                    self.show_settings()?;
                }
                self.window_moved();
                self.resized(e.window, (e.width, e.height))?;
            }
            Event::ConfigureNotify(e) if e.window == self.root => {
                let screen = (e.width.into(), e.height.into());
                if screen != self.screen {
                    self.screen = screen;
                    changes.wallpaper = true;
                    if is_nested() {
                        // Xephyr follows its window, but tells the new size of
                        // its monitor, to everybody, only when it is asked.
                        displays::probe(&self.conn, self.root)?;
                    }
                }
                changes.monitors = true;
            }
            Event::RandrScreenChangeNotify(_) | Event::RandrNotify(_) => {
                changes.monitors = true;
            }
            Event::ConfigureNotify(e) => self.resized(e.window, (e.width, e.height))?,
            Event::PropertyNotify(e) if e.atom == self.atoms._ONEROS_HOST => {
                self.read_filling()?;
                self.show_settings()?;
            }
            Event::PropertyNotify(e) if e.atom == self.atoms._ONEROS_BAR_TOUCHED => {
                if let Some(side) = self.bar_side(e.window) {
                    self.read_touched(side)?;
                }
            }
            Event::EnterNotify(e) if self.bars.iter().any(|bar| bar.edge == e.event) => {
                if let Some(side) = self.bar_side(e.event) {
                    self.hide_bar(side, false)?;
                }
            }
            Event::LeaveNotify(e)
                if e.event != self.dock_window && self.bar_side(e.event).is_some() =>
            {
                self.leave_bars();
            }
            Event::PropertyNotify(e) => {
                changes.wallpaper |=
                    e.window == self.root && e.atom == self.wallpaper_atoms._ONEROS_WALLPAPER;
                changes.switcher |= e.atom == self.atoms._ONEROS_SWITCHER;
                changes.offer |=
                    e.atom == self.atoms._ONEROS_SNAP_OFFER && e.state == Property::NEW_VALUE;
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
            // With a menu open, a click here only closes that.
            Event::ButtonPress(e) if self.is_settings(e.event) && self.popup.is_none() => {
                self.in_settings(|view| match e.detail {
                    1 => view.click(e.event_x, e.event_y),
                    4 | 5 => view.scroll(e.detail == 5),
                    _ => None,
                })?;
            }
            Event::ButtonRelease(e) if e.detail == 1 && self.is_settings(e.event) => {
                self.in_settings(Preferences::release)?;
            }
            Event::MotionNotify(e) if self.is_settings(e.event) => {
                let at = Some((e.event_x, e.event_y));
                self.in_settings(|view| view.point(at).then_some(Action::Redraw))?;
            }
            Event::LeaveNotify(e) if self.is_settings(e.event) => {
                self.in_settings(|view| view.point(None).then_some(Action::Redraw))?;
            }
            Event::KeyPress(e) if self.is_settings(e.event) => {
                if let Some(key) = self.key(e)? {
                    self.in_settings(|view| view.key(key))?;
                }
            }
            Event::ButtonPress(e) if e.event == self.panel_window => self.panel_click(e)?,
            Event::ButtonPress(e) if e.event == self.dock_window => {
                match self.dock.target(e.event_x) {
                    // Decided on release: it may become a drag.
                    Some(target @ Target::Item(index)) if e.detail == 1 => {
                        self.press = Some(Press {
                            target,
                            app: self.dock.items()[index].app,
                            x: e.event_x,
                            grip: self.dock.grip(index, e.event_x),
                            moving: false,
                        });
                    }
                    target => self.dock_click(target, e.detail, e.time)?,
                }
            }
            Event::ButtonRelease(e) if e.detail == 1 && self.icons.has(e.event) => {
                self.drop_icon(e)?;
            }
            Event::MotionNotify(e) if self.icons.has(e.event) => self.drag_icon(e)?,
            Event::ButtonRelease(e) if e.detail == 1 => self.release(e)?,
            Event::ButtonPress(e) if self.is_preview(e.event) => self.preview_click(e)?,
            Event::ButtonPress(e) if self.is_switcher(e.event) => self.switcher_click(e)?,
            Event::ButtonPress(e) if self.icons.has(e.event) => self.icon_click(e)?,
            Event::ButtonPress(e) => self.menu_click(e)?,
            Event::MotionNotify(e) if e.event == self.dock_window && self.press.is_some() => {
                self.drag_item(e.event_x)?;
            }
            Event::MotionNotify(e) if e.event == self.dock_window => {
                self.hover_dock(self.dock.target(e.event_x))?;
            }
            Event::EnterNotify(e) if e.event == self.dock_window => {
                self.hover_dock(self.dock.target(e.event_x))?;
            }
            Event::LeaveNotify(e) if e.event == self.dock_window => {
                self.leave_bars();
                self.hover_dock(None)?;
            }
            Event::EnterNotify(e) if self.icons.has(e.event) => self.hover_icon(Some(e.event))?,
            Event::LeaveNotify(e) if self.icons.has(e.event) => self.hover_icon(None)?,
            Event::EnterNotify(e) if self.is_preview(e.event) => {
                self.deadlines.hide = None;
                self.point_previews(Some((e.event_x, e.event_y)))?;
            }
            Event::MotionNotify(e) if self.is_preview(e.event) => {
                self.point_previews(Some((e.event_x, e.event_y)))?;
            }
            Event::LeaveNotify(e) if self.is_preview(e.event) => {
                self.deadlines.hide = Some(Instant::now() + HOVER);
                self.point_previews(None)?;
            }
            Event::MotionNotify(e) => {
                if let Some(popup) = &mut self.popup {
                    let held = popup.menu.is_held();
                    let (x, y) = (
                        e.root_x - popup.area.x as i16,
                        e.root_y - popup.area.y as i16,
                    );
                    if (popup.window == e.event || held) && popup.menu.point(x, y, &self.apps) {
                        self.show_menu()?;
                    }
                }
            }
            // As outside of the overview, with or without Super.
            Event::KeyPress(e)
                if e.state.contains(KeyButMask::SHIFT)
                    && let Some(Content::Overview(view)) = self.popup.as_ref().map(|p| &p.menu)
                    && let Some(digit) = read_digit(&self.conn, e)? =>
            {
                if let Some(action) = view.send(digit) {
                    self.act(action)?;
                }
            }
            Event::KeyPress(e) => {
                let mut e = *e;
                let menu = self.popup.as_ref().map(|popup| &popup.menu);
                if matches!(menu, Some(Content::Project(_) | Content::Finder(_))) {
                    // The key of the shortcut may still be held.
                    let held = e.state.contains(KeyButMask::MOD4);
                    let finder = matches!(menu, Some(Content::Finder(_)));
                    e.state = (u16::from(e.state) & !u16::from(KeyButMask::MOD4)).into();
                    // The shortcut again closes it.
                    if held && finder && self.key(&e)? == Some(Key::Character('s')) {
                        return self.close_menu();
                    }
                }
                let held = oneros_x11::app::held(e.state);
                let key = self.key(&e)?;
                // A popup holds the keyboard, so the window manager does not get them.
                if let Some(Key::Adjust(adjust)) = key {
                    return self.adjust(adjust);
                }
                if let Some(key) = key
                    && let Some(popup) = &mut self.popup
                    && let Some(action) = popup.menu.key(key, held, &self.apps)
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
        self.show_dock()?;
        if self.appearance.dock_zoom {
            self.deadlines.lift.get_or_insert(Instant::now());
        } else {
            self.dock.raised.clear();
        }
        let running = |item: &dock::Item| !item.tasks.is_empty();
        let wanted = match target {
            Some(Target::Item(index)) => self.dock.items().get(index).is_some_and(running),
            _ => false,
        };
        let now = Instant::now();
        self.deadlines.show = None;
        self.deadlines.hide = None;
        if wanted && self.popup.is_none() {
            // From one item to the next there is no waiting.
            let wait = if self.previews.is_some() {
                Duration::ZERO
            } else {
                HOVER
            };
            self.deadlines.show = Some(now + wait);
        } else if self.previews.is_some() {
            self.deadlines.hide = Some(now + HOVER);
        }
        Ok(())
    }

    // Pictures of windows

    fn on_time(&mut self) -> Result<()> {
        if due(&mut self.deadlines.screenshot) {
            self.screenshot()?;
        }
        if due(&mut self.deadlines.icons) {
            self.read_desktop()?;
        }
        if due(&mut self.deadlines.question) {
            self.count_down()?;
        }
        if due(&mut self.deadlines.switcher) {
            self.show_switcher()?;
        }
        if self.calendar_changed {
            self.show_calendar()?;
        }
        if due(&mut self.deadlines.frame) {
            self.show_frame()?;
        }
        if due(&mut self.deadlines.ground) {
            self.show_ground()?;
        }
        if due(&mut self.deadlines.bars) {
            self.check_bars()?;
        }
        if due(&mut self.deadlines.slide) {
            self.move_on()?;
        }
        if due(&mut self.deadlines.lift) {
            self.lift_icons()?;
        }
        if due(&mut self.deadlines.turn) {
            self.turn_page()?;
        }
        if due(&mut self.deadlines.hold) {
            self.hold_text()?;
        }
        if due(&mut self.deadlines.music) {
            self.play_on()?;
            self.show_menu()?;
        }
        if due(&mut self.deadlines.notices) {
            self.expire_notices()?;
        }
        if due(&mut self.deadlines.card) {
            self.hide_card()?;
        }
        if due(&mut self.deadlines.usage) {
            self.measure()?;
        }
        if due(&mut self.deadlines.hide) {
            self.hide_previews()?;
        }
        if due(&mut self.deadlines.show)
            && let Some(Target::Item(index)) = self.dock.hover
        {
            self.show_previews(index)?;
        }
        Ok(())
    }

    /// Take new pictures of those of these windows that are shown. The others
    /// keep the one from the moment they were hidden.
    fn take_pictures(&mut self, tasks: &[Task]) -> Result<()> {
        let Some(capture) = &self.capture else {
            return Ok(());
        };
        for task in tasks {
            // Under another window manager only the window in front is whole.
            if (capture.is_kept(task.window) || task.active)
                && let Some(picture) = capture.take(&self.conn, task.window)?
            {
                self.pictures.insert(task.window, Rc::new(picture));
            }
        }
        Ok(())
    }

    fn resized(&mut self, window: Window, size: (u16, u16)) -> Result<()> {
        match &mut self.capture {
            Some(capture) => capture.resized(&self.conn, window, size),
            None => Ok(()),
        }
    }

    fn is_preview(&self, window: Window) -> bool {
        self.previews
            .as_ref()
            .is_some_and(|(own, _)| *own == window)
    }

    /// Show the windows of an item in the dock above it.
    fn show_previews(&mut self, index: usize) -> Result<()> {
        self.hide_previews()?;
        let Some(item) = self.dock.items().get(index) else {
            return Ok(());
        };
        let (tasks, face) = (item.tasks.clone(), item.face.clone());
        self.take_pictures(&tasks)?;
        let mut windows = Vec::new();
        for task in &tasks {
            windows.push(Preview {
                window: task.window,
                title: self.title(task.window)?,
                active: task.active,
                picture: self.pictures.get(&task.window).cloned(),
            });
        }
        let room = self.stage.width as f32 / self.scale;
        let Some(mut view) = Previews::new(self.scale, room, face, windows) else {
            return Ok(());
        };
        let area = self.above_item(index, view.picture());
        let backdrop = self.behind(area)?;
        view.prepare(&self.look, backdrop.as_ref());
        view.draw(&mut self.fonts, &self.look);
        let events = EventMask::EXPOSURE
            | EventMask::BUTTON_PRESS
            | EventMask::POINTER_MOTION
            | EventMask::ENTER_WINDOW
            | EventMask::LEAVE_WINDOW;
        let window = self.show_window(events, area, view.picture(), previews::RADIUS)?;
        self.previews = Some((window, view));
        Ok(())
    }

    fn hide_previews(&mut self) -> Result<()> {
        self.deadlines.show = None;
        self.deadlines.hide = None;
        if let Some((window, _)) = self.previews.take() {
            self.conn.destroy_window(window)?;
            self.leave_bars();
        }
        Ok(())
    }

    fn point_previews(&mut self, at: Option<(i16, i16)>) -> Result<()> {
        if let Some((window, view)) = &mut self.previews
            && view.point(at)
        {
            view.draw(&mut self.fonts, &self.look);
            let picture = view.picture();
            upload(&self.conn, *window, self.gc, picture, whole(picture))?;
        }
        Ok(())
    }

    fn preview_click(&mut self, e: &ButtonPressEvent) -> Result<()> {
        let Some((_, view)) = &self.previews else {
            return Ok(());
        };
        match (e.detail, view.click(e.event_x, e.event_y)) {
            (1, Some(Hit::Show(window))) => {
                self.bring(window, e.time)?;
                self.hide_previews()
            }
            (1, Some(Hit::Close(window))) | (2, Some(Hit::Show(window))) => {
                self.ask_to_close(window, e.time)
            }
            _ => Ok(()),
        }
    }

    fn ask_to_close(&self, window: Window, time: Timestamp) -> Result<()> {
        let data = [time, FROM_PAGER, 0, 0, 0];
        self.ask(window, self.atoms._NET_CLOSE_WINDOW, data)
    }

    /// Forget closed windows, and show the others again if they are on display.
    fn update_previews(&mut self) -> Result<()> {
        let tasks = &self.tasks;
        self.pictures
            .retain(|window, _| tasks.iter().any(|task| task.window == *window));
        let Some((_, view)) = &self.previews else {
            return Ok(());
        };
        let shown = |item: &dock::Item| item.tasks.iter().any(|task| view.shows(task.window));
        match self.dock.items().iter().position(shown) {
            Some(index) => self.show_previews(index),
            None => self.hide_previews(),
        }
    }

    /// Place for something of this size, centred above an item of the dock.
    fn above_item(&self, index: usize, picture: &Pixmap) -> Area {
        self.above_dock(self.dock.middle(index), picture)
    }

    /// The same above this device pixel of the dock.
    fn above_dock(&self, middle: i32, picture: &Pixmap) -> Area {
        let size = whole(picture);
        let gap = self.pixels(dock::GAP) as i32;
        self.fit(Area {
            x: self.dock_area.x + middle - size.width as i32 / 2,
            y: self.dock_area.y - gap - size.height as i32,
            ..size
        })
    }

    fn title(&self, window: Window) -> Result<String> {
        for property in [self.atoms._NET_WM_NAME, AtomEnum::WM_NAME.into()] {
            let request = self
                .conn
                .get_property(false, window, property, AtomEnum::ANY, 0, 256)?;
            let value = request.reply().map(|r| r.value).unwrap_or_default();
            if !value.is_empty() {
                let title = String::from_utf8_lossy(&value);
                return Ok(title.chars().filter(|c| !c.is_control()).collect());
            }
        }
        Ok(String::new())
    }

    fn panel_click(&mut self, e: &ButtonPressEvent) -> Result<()> {
        // While the search is open, its field is for typing.
        let typing = matches!(&self.popup, Some(p) if matches!(p.menu, Content::Finder(_)));
        if typing && self.view.search_at(e.event_x) && !self.view.cross_at(e.event_x) {
            return Ok(());
        }
        let was_open = self.popup.is_some();
        let tray = self.view.tray_at(e.event_x);
        if e.detail == 1 || (e.detail == 3 && tray.is_some()) {
            self.close_menu()?;
        }
        if let Some(spot) = tray {
            return if was_open {
                Ok(())
            } else {
                self.tray_click(spot, e)
            };
        }
        if let Some(index) = self.view.workspace_at(e.event_x) {
            let Workspaces { count, current, .. } = *self.view.workspaces();
            let target = match e.detail {
                1 => index,
                4 => current.saturating_sub(1),
                5 => (current + 1).min(count - 1),
                _ => return Ok(()),
            };
            // The second of two clicks on the current number shows all windows.
            let own = (e.detail == 1 && index == current && !was_open).then_some(e.time);
            let before = std::mem::replace(&mut self.workspace_click, own);
            if let (Some(now), Some(before)) = (own, before)
                && now.wrapping_sub(before) <= DOUBLE_CLICK_MS
            {
                self.workspace_click = None;
                return self.open_overview();
            }
            let data = [target, e.time, 0, 0, 0];
            self.ask(self.root, self.atoms._NET_CURRENT_DESKTOP, data)?;
        } else if e.detail == 1 && !was_open && self.view.search_at(e.event_x) {
            self.open_finder()?;
        } else if e.detail == 1 && !was_open && self.view.status_at(e.event_x) {
            self.open_quick()?;
        }
        Ok(())
    }

    /// The first button was released.
    fn release(&mut self, e: &ButtonReleaseEvent) -> Result<()> {
        if let Some(press) = self.press.take() {
            if !press.moving {
                return self.dock_click(Some(press.target), e.detail, e.time);
            }
            self.dock.dragged = None;
            self.apps.save_docked();
            return self.show_dock();
        }
        let action = self.popup.as_mut().and_then(|popup| popup.menu.release());
        action.map_or(Ok(()), |action| self.act(action))
    }

    /// Move the pressed application in the dock. The others make room at once.
    fn drag_item(&mut self, x: i16) -> Result<()> {
        let far = DRAG_THRESHOLD * self.scale;
        let Some(press) = &mut self.press else {
            return Ok(());
        };
        let distance = (f32::from(x) - f32::from(press.x)).abs();
        // Programs without an entry have no place of their own.
        let Some(app) = press.app else { return Ok(()) };
        if !press.moving && distance < far {
            return Ok(());
        }
        let grip = press.grip;
        if !std::mem::replace(&mut press.moving, true) {
            self.close_menu()?;
            self.hide_previews()?;
            self.dock.hover = None;
        }
        let position = self.dock.drag(app, x, grip);
        if self.apps.move_docked(app, position) {
            self.update_dock(true)
        } else {
            self.show_dock()
        }
    }

    fn dock_click(&mut self, target: Option<Target>, button: u8, time: Timestamp) -> Result<()> {
        let was_open = self.popup.is_some();
        self.close_menu()?;
        self.hide_previews()?;
        let index = match target {
            Some(Target::Launcher) if button == 1 && !was_open => return self.open_menu(),
            Some(Target::Bell) if button == 1 && !was_open => return self.open_inbox(),
            Some(Target::Item(index)) => index,
            _ => return Ok(()),
        };
        let Some(item) = self.dock.items().get(index) else {
            return Ok(());
        };
        if button == 3 {
            let pinned = item.app.is_some_and(|app| self.apps.docked.contains(&app));
            let file = item.app.is_some_and(|app| self.apps.file(app).is_some());
            let entries = context::docked(item, pinned, file);
            let Some(menu) = Context::new(self.scale, entries) else {
                return Ok(());
            };
            let area = self.above_item(index, menu.picture());
            return self.open_popup(Content::Desktop(menu), area);
        }
        match (button, item.next(), item.app) {
            (1, Some(task), _) if task.active => {
                let data = [ICONIC, 0, 0, 0, 0];
                self.ask(task.window, self.atoms.WM_CHANGE_STATE, data)?;
            }
            (1, Some(task), _) => {
                self.bring(task.window, time)?;
            }
            (1 | 2, _, Some(app)) => self.start(app)?,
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

    fn start(&mut self, app: usize) -> Result<()> {
        if self.apps.list[app].entry.id == apps::SETTINGS {
            return self.open_settings(Page::Look);
        }
        if self.apps.list[app].entry.id == apps::CALENDAR {
            return self.open_calendar(Self::today());
        }
        match self.apps.words(&self.apps.list[app].entry) {
            Some(words) => self.launch(words),
            None => Ok(()),
        }
    }

    /// Start a program through the window manager, so that applications do not
    /// belong to the panel. If it cannot, the panel does it.
    fn launch(&mut self, words: Vec<String>) -> Result<()> {
        if !self.manager_launches()? {
            self.apps.spawn(&words);
            return Ok(());
        }
        let mut data = format!("{}\0", words.len());
        for word in &words {
            data += word;
            data.push('\0');
        }
        let (kind, window) = (self.atoms._ONEROS_LAUNCH, self.panel_window);
        // Appended: the last request may not have been read yet.
        self.conn
            .change_property8(PropMode::APPEND, window, kind, kind, data.as_bytes())?;
        self.ask(window, kind, [0; 5])
    }

    /// Whether a window manager runs that starts programs for us.
    fn manager_launches(&self) -> Result<bool> {
        let check = self.atoms._NET_SUPPORTING_WM_CHECK;
        let Some(window) = read32(&self.conn, self.root, check)?.first().copied() else {
            return Ok(false);
        };
        // The window goes away with its owner, unlike the properties.
        let alive = read32(&self.conn, window, check)?.first() == Some(&window);
        let supported = read32(&self.conn, self.root, self.atoms._NET_SUPPORTED)?;
        Ok(alive && supported.contains(&self.atoms._ONEROS_LAUNCH))
    }

    /// Open a file or folder with the application chosen for it.
    fn open_path(&mut self, path: &Path) -> Result<()> {
        const OPENER: &str = "xdg-open";
        if let Some(words) = Openers::load().command(path) {
            return self.launch(words);
        }
        match path.to_str() {
            Some(path) if programs::installed(OPENER) => {
                self.launch(vec![OPENER.to_owned(), path.to_owned()])
            }
            Some(_) => self.notify(
                "Nie udało się otworzyć".to_owned(),
                format!("Brak programu {OPENER}"),
                None,
            ),
            None => self.notify(
                "Nie udało się otworzyć".to_owned(),
                "Nazwa pliku nie jest w UTF-8".to_owned(),
                None,
            ),
        }
    }

    // Start menu

    fn open_menu(&mut self) -> Result<()> {
        if self.apps.refresh() {
            self.update_dock(true)?;
            self.read_desktop()?;
        }
        let gap = self.pixels(dock::GAP);
        let top = self.stage.y as u32 + self.view.size().1 + gap;
        let bottom = (self.dock_area.y as u32).saturating_sub(gap);
        let available = (
            self.stage.width.saturating_sub(2 * gap) as f32 / self.scale,
            bottom.saturating_sub(top) as f32 / self.scale,
        );
        let log_out = self.session.is_some();
        let abilities = Abilities {
            power: log_out && !is_nested(),
            lock: lock::command().is_ok(),
            log_out,
            windows: self.tasks.len(),
        };
        let (fonts, apps) = (&mut self.fonts, &self.apps.list);
        let Some(menu) = Menu::new(fonts, self.scale, available, apps, abilities) else {
            return Ok(());
        };
        let size = whole(menu.picture());
        // Above the left edge of the dock, but on the screen.
        let right = self.stage.width.saturating_sub(size.width + gap);
        let right = self.stage.x as u32 + right;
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
        let can_quit = self.session.is_some() && is_nested();
        let can = (self.session.is_some(), can_quit);
        let entries = context::desktop(self.apps.terminal(), self.has_spots(), can);
        self.open_entries(entries, x, y)
    }

    /// Move an area onto the monitor where it begins.
    fn fit(&self, area: Area) -> Area {
        let has = |m: &&Area| {
            let (x, y) = (area.x - m.x, area.y - m.y);
            (0..m.width as i32).contains(&x) && (0..m.height as i32).contains(&y)
        };
        let on = self.monitors.iter().find(has).unwrap_or(&self.stage);
        let fit = |at: i32, size: u32, from: i32, room: u32| {
            at.min(from + room.saturating_sub(size) as i32).max(from)
        };
        Area {
            x: fit(area.x, area.width, on.x, on.width),
            y: fit(area.y, area.height, on.y, on.height),
            ..area
        }
    }

    fn lock(&mut self) -> Result<()> {
        self.close_menu()?;
        match lock::command() {
            Ok(words) => self.launch(words),
            Err(problem) => self.notify("Nie można zablokować ekranu".to_owned(), problem, None),
        }
    }

    /// Left edge of something in the middle of the stage.
    fn center(&self, width: u32) -> i32 {
        self.stage.x + (self.stage.width.saturating_sub(width) / 2) as i32
    }

    /// An area of this size in the middle of the space between panel and dock.
    fn middle(&self, picture: &Pixmap) -> Area {
        let size = whole(picture);
        let top = self.stage.y + self.view.size().1 as i32;
        let bottom = self.dock_area.y;
        self.fit(Area {
            x: self.center(size.width),
            y: top + (bottom - top - size.height as i32) / 2,
            ..size
        })
    }

    fn create(&mut self, kind: Kind) -> Result<()> {
        let at = self.popup.as_ref().map(|popup| popup.area);
        self.close_menu()?;
        let (title, detail) = match files::create(kind) {
            Ok(path) => {
                self.read_desktop()?;
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let place = oneros_core::folders::short(path.parent().unwrap_or(&path));
                (format!("Utworzono „{name}”"), place)
            }
            Err(error) => {
                oneros_core::note!("oneros-panel: cannot create on the desktop: {error}");
                ("Nie udało się utworzyć".to_owned(), error.to_string())
            }
        };
        self.notify(title, detail, at)
    }

    /// Say something, at this place or in the middle.
    fn notify(&mut self, title: String, detail: String, at: Option<Area>) -> Result<()> {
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

    /// Logical space between the panel and the lower edge of the screen, and
    /// where it begins.
    fn space_below(&self) -> ((f32, f32), i32) {
        let gap = self.pixels(dock::GAP);
        let top = self.view.size().1 + gap;
        let size = (
            self.stage.width.saturating_sub(2 * gap) as f32 / self.scale,
            self.stage.height.saturating_sub(top + gap) as f32 / self.scale,
        );
        (size, self.stage.y + top as i32)
    }

    fn open_finder(&mut self) -> Result<()> {
        self.close_menu()?;
        if self.apps.refresh() {
            self.update_dock(true)?;
            self.read_desktop()?;
        }
        let (space, top) = self.space_below();
        let own_field = !self.view.has_search_text();
        let Some(finder) = Finder::new(self.scale, space, &self.apps, own_field) else {
            return Ok(());
        };
        let size = whole(finder.picture());
        let area = self.fit(Area {
            x: self.center(size.width),
            y: top,
            ..size
        });
        self.open_popup(Content::Finder(finder), area)?;
        self.show_typing()
    }

    /// Look everywhere for what was typed in the start menu.
    fn find_all(&mut self) -> Result<()> {
        let text = match &self.popup {
            Some(Popup {
                menu: Content::Start(menu),
                ..
            }) => menu.query().to_owned(),
            _ => return Ok(()),
        };
        self.open_finder()?;
        if let Some(Popup {
            menu: Content::Finder(finder),
            ..
        }) = &mut self.popup
        {
            finder.type_text(&text, &self.apps.list);
        }
        self.find()
    }

    /// Show in the panel what is typed for the search.
    fn show_typing(&mut self) -> Result<()> {
        if let Some(Popup {
            menu: Content::Finder(finder),
            area,
            ..
        }) = &self.popup
        {
            // It is drawn in the panel, and gets the pointer as seen from here.
            let by = (self.stage.x - area.x) as f32 / self.scale;
            finder
                .text()
                .shift(if self.view.has_search_text() { by } else { 0.0 });
        }
        let typing = match &self.popup {
            Some(Popup {
                menu: Content::Finder(finder),
                ..
            }) => Some(Typing {
                text: finder.text().clone(),
                hint: finder.hint(),
            }),
            _ => None,
        };
        match self.view.set_typing(&mut self.fonts, typing) {
            Some(span) => self.show_panel(span),
            None => Ok(()),
        }
    }

    /// Look for files with the text that is now in Finder.
    fn find(&mut self) -> Result<()> {
        self.search.stop();
        if let Some(Popup {
            menu: Content::Finder(finder),
            ..
        }) = &mut self.popup
            && finder.wants_files()
        {
            let started = search::home().map(|home| self.search.start(home, finder.query()));
            if let Some(Err(error)) = &started {
                oneros_core::note!("oneros-panel: cannot search: {error}");
            }
            if !matches!(started, Some(Ok(()))) {
                finder.done();
            }
        }
        self.show_menu()
    }

    fn show_found(&mut self) -> Result<()> {
        let news = self.search.news();
        let Some(Popup {
            menu: Content::Finder(finder),
            ..
        }) = &mut self.popup
        else {
            return Ok(());
        };
        if news.is_empty() {
            return Ok(());
        }
        for news in news {
            match news {
                News::Found(found) => finder.add(found, &self.apps.list),
                News::Done => finder.done(),
            }
        }
        self.show_menu()
    }

    fn open_found(&mut self) -> Result<()> {
        let Some(Popup {
            menu: Content::Finder(finder),
            ..
        }) = &self.popup
        else {
            return Ok(());
        };
        match finder.chosen() {
            Some(Chosen::App(app)) => self.act(Action::Start(app)),
            Some(Chosen::Setting(action)) => self.act(action),
            Some(Chosen::Path(path)) => {
                self.close_menu()?;
                self.open_path(&path)
            }
            None => Ok(()),
        }
    }

    fn open_quick(&mut self) -> Result<()> {
        self.close_menu()?;
        self.look_at_hardware();
        let state = self.computer();
        let switches = self.switches(&state)?;
        let look = self.appearance.clone();
        let ((_, room), top) = self.space_below();
        let today = chrono::Local::now().date_naive();
        let agenda = self.agenda.clone();
        let quick = Quick::new(self.scale, room, state, switches, look, (today, agenda));
        let Some(mut quick) = quick else {
            return Ok(());
        };
        quick.set_notices(self.see_notices()?);
        let size = whole(quick.picture());
        let area = self.fit(Area {
            x: self.stage.x + self.stage.width as i32
                - size.width as i32
                - self.pixels(dock::GAP) as i32,
            y: top,
            ..size
        });
        self.open_popup(Content::Quick(quick), area)?;
        match Player::listen() {
            Ok(player) => self.player = Some(player),
            Err(error) => oneros_core::note!("oneros-panel: music: {error}"),
        }
        Ok(())
    }

    /// The player has something new, or none is left.
    fn show_player(&mut self) -> Result<()> {
        let Some(player) = &mut self.player else {
            return Ok(());
        };
        let (news, more) = player.news();
        let news = if more {
            news
        } else {
            // Its thread has ended.
            self.player = None;
            Some(None)
        };
        let (Some(track), Some(popup)) = (news, &mut self.popup) else {
            return Ok(());
        };
        let Content::Quick(quick) = &mut popup.menu else {
            return Ok(());
        };
        let action = quick.set_track(track);
        self.play_on()?;
        match action {
            Some(Action::Resize) => self.resize_menu(),
            _ => self.show_menu(),
        }
    }

    /// Plan the next second of the player.
    fn play_on(&mut self) -> Result<()> {
        self.deadlines.music = match &self.popup {
            Some(Popup {
                menu: Content::Quick(quick),
                ..
            }) => quick.next_second(),
            _ => None,
        };
        Ok(())
    }

    /// The switches of the action center, in their order.
    fn switches(&self, state: &State) -> Result<Vec<Switch>> {
        let guest = self.is_guest();
        let night = self.can_be_warm()?.then_some(self.appearance.night_light);
        let states = [
            (Toggle::Wifi, state.network.wifi),
            (Toggle::Bluetooth, state.bluetooth),
            (Toggle::Airplane, state.airplane),
            (Toggle::NightLight, night),
            (Toggle::Saver, state.saver),
            (Toggle::Cast, programs::installed(CASTER).then_some(false)),
            (Toggle::Rotation, self.turned()?),
            (Toggle::Hotspot, state.hotspot),
            (Toggle::Quiet, Some(self.appearance.do_not_disturb)),
        ];
        let switches = states.map(|(toggle, on)| Switch::new(toggle, on, guest));
        Ok(switches.to_vec())
    }

    /// Something was switched in the action center.
    fn switch(&mut self, toggle: Toggle) -> Result<()> {
        let on = match &self.popup {
            Some(Popup {
                menu: Content::Quick(quick),
                ..
            }) => quick.switches.iter().any(|s| s.toggle == toggle && s.on),
            _ => return Ok(()),
        };
        match toggle {
            Toggle::Cast => {
                self.close_menu()?;
                return self.launch(vec![CASTER.to_owned()]);
            }
            Toggle::Rotation => {
                // Everything moves, and opens again where it belongs.
                self.close_menu()?;
                return self.turn(on);
            }
            _ => self.tell_devices(devices::Word::Switch(toggle, on)),
        }
        self.show_menu()
    }

    /// Pass on what was changed in the quick actions, and show it.
    fn change_system(&mut self, action: Action) -> Result<()> {
        let Some(Popup {
            menu: Content::Quick(quick),
            ..
        }) = &self.popup
        else {
            return Ok(());
        };
        let (volume, light) = (quick.state.volume, quick.state.brightness);
        match (action, volume, light) {
            (Action::SetVolume | Action::SetMuted, Some(volume), _) => self.set_volume(volume),
            (Action::SetBrightness, _, Some(light)) => self.set_light(light),
            _ => {}
        }
        self.hardware_changed()?;
        self.show_menu()
    }

    /// Give the open surface the size it asks for. Its upper edge stays.
    fn resize_menu(&mut self) -> Result<()> {
        if let Some(mut popup) = self.popup.take() {
            let size = whole(popup.menu.picture());
            // This one stands on the dock.
            let lower = if matches!(popup.menu, Content::Inbox(_)) {
                popup.area.height as i32 - size.height as i32
            } else {
                0
            };
            popup.area = self.fit(Area {
                x: popup.area.x,
                y: popup.area.y + lower,
                ..size
            });
            self.place(popup.window, popup.area)?;
            self.round(popup.window, popup.area, popup.menu.radius())?;
            let backdrop = self.below(popup.area)?;
            popup.menu.prepare(&self.look, backdrop.as_ref());
            self.popup = Some(popup);
        }
        self.show_menu()
    }

    fn screenshot(&mut self) -> Result<()> {
        let screen = Area {
            x: 0,
            y: 0,
            width: self.screen.0,
            height: self.screen.1,
        };
        let Some(picture) = download(&self.conn, self.root, screen)? else {
            return Ok(());
        };
        let saved = picture
            .encode_png()
            .map_err(std::io::Error::other)
            .and_then(|png| files::save_screenshot(&png));
        let (title, detail) = match saved {
            Ok(path) => (
                "Zapisano zrzut ekranu".to_owned(),
                oneros_core::folders::short(&path),
            ),
            Err(error) => {
                oneros_core::note!("oneros-panel: cannot store the screenshot: {error}");
                ("Nie udało się zapisać".to_owned(), error.to_string())
            }
        };
        self.notify(title, detail, None)
    }

    /// Store what was chosen, tell the other components and draw with it.
    fn apply_look(&mut self, appearance: Appearance) -> Result<()> {
        self.appearance = appearance;
        if let Some(path) = &self.settings {
            match settings::save_appearance(path, &self.appearance) {
                Ok(()) => {
                    let kind = self.atoms._ONEROS_APPEARANCE_CHANGED;
                    let message = ClientMessageEvent::new(32, self.root, kind, [0; 5]);
                    // The window manager listens for the first, others for the second.
                    let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::STRUCTURE_NOTIFY;
                    self.conn.send_event(false, self.root, mask, message)?;
                    if !self.fixed && self.appearance.scale() != self.scale {
                        let percent = self.appearance.percent();
                        crate::xsettings::write_resources(&self.conn, self.root, percent)?;
                        // Arrives before the connection is closed.
                        self.conn.get_input_focus()?.reply()?;
                        oneros_core::note!("oneros-panel: cannot start anew: {}", start_anew());
                    }
                }
                Err(error) => oneros_core::note!("oneros-panel: {}: {error}", path.display()),
            }
        }
        self.refresh()
    }

    fn open_popup(&mut self, mut menu: Content, area: Area) -> Result<()> {
        self.hide_previews()?;
        // The overview covers the windows, so it shows the wallpaper behind them.
        let backdrop = match menu {
            Content::Overview(_) => self.below(area)?,
            _ => self.behind(area)?,
        };
        menu.prepare(&self.look, backdrop.as_ref());

        let events = EventMask::EXPOSURE
            | EventMask::BUTTON_PRESS
            | EventMask::BUTTON_RELEASE
            | EventMask::POINTER_MOTION
            | EventMask::KEY_PRESS;
        // With both grabs, typing goes to the menu and a click elsewhere closes it.
        // They come first, so that nothing is lost once the menu is visible.
        if !self.grab()? {
            oneros_core::note!("oneros-panel: another program holds the keyboard or pointer");
            self.dock.menu_open = false;
            return self.ungrab();
        }
        self.dock.bell_open = matches!(menu, Content::Inbox(_));
        menu.draw(&mut self.fonts, &self.look, &self.apps);
        self.show_bar_for(&menu)?;
        let start = self.slide_from(&menu, area);
        let window = self.show_window(events, start, menu.picture(), menu.radius())?;
        let popup = Popup { window, area, menu };
        self.slide(&popup, start);
        self.popup = Some(popup);
        self.show_dock()
    }

    /// The wallpaper for glass, and the screen as it is for the soft edge of the
    /// rounded corners.
    fn behind(&self, area: Area) -> Result<Option<Backdrop>> {
        let mut backdrop = self.below(area)?;
        if let Some(screen) = download(&self.conn, self.root, area)? {
            if let Some(backdrop) = &mut backdrop {
                backdrop.sharp = screen;
            } else {
                // Surfaces are opaque without a wallpaper.
                backdrop = Some(Backdrop {
                    blurred: screen.clone(),
                    sharp: screen,
                    least_opacity: 1.0,
                });
            }
        }
        Ok(backdrop)
    }

    /// Open a window that shows its picture from the first moment: the server
    /// has it as the background before the window appears.
    fn show_window(
        &self,
        events: EventMask,
        area: Area,
        picture: &Pixmap,
        radius: f32,
    ) -> Result<Window> {
        let (on, radius) = ((self.root, self.gc), self.pixels(radius) as i32);
        show_popup(
            &self.conn,
            on,
            "oneros-panel",
            events,
            area,
            picture,
            radius,
        )
    }

    /// Give a window its picture as the background, which the server then draws
    /// without asking us.
    fn keep_picture(&self, window: Window, picture: &Pixmap) -> Result<()> {
        keep_picture(&self.conn, window, self.gc, picture)
    }

    fn round(&self, window: Window, area: Area, radius: f32) -> Result<()> {
        let size = (area.width as i32, area.height as i32);
        round_corners(&self.conn, window, size, self.pixels(radius) as i32)
    }

    fn grab(&self) -> Result<bool> {
        // Events in our own windows still arrive there, all others at the root.
        grab(&self.conn, self.root, true)
    }

    fn ungrab(&self) -> Result<()> {
        ungrab(&self.conn)
    }

    fn close_menu(&mut self) -> Result<()> {
        if let Some(popup) = self.popup.take() {
            self.search.stop();
            self.player = None;
            self.deadlines.music = None;
            self.ungrab()?;
            self.conn.destroy_window(popup.window)?;
            if let Some(under) = self.under.take() {
                self.conn.destroy_window(under.window)?;
            }
            self.dock.menu_open = false;
            self.dock.bell_open = false;
            self.leave_bars();
            self.show_dock()?;
            self.show_typing()?;
        }
        Ok(())
    }

    fn is_under(&self, window: Window) -> bool {
        self.under.as_ref().is_some_and(|u| u.window == window)
    }

    /// Close only the menu in front.
    fn close_front(&mut self) -> Result<()> {
        let Some(under) = self.under.take() else {
            return self.close_menu();
        };
        if let Some(front) = self.popup.replace(under) {
            self.conn.destroy_window(front.window)?;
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
        self.show_typing()
    }

    fn menu_click(&mut self, e: &ButtonPressEvent) -> Result<()> {
        // Not on a window that lies on the desktop.
        let desktop = e.event == self.root && e.child == x11rb::NONE;
        if desktop {
            self.select_icon(None)?;
        }
        let in_start = self.popup.as_ref().and_then(|popup| match &popup.menu {
            Content::Start(menu) if popup.window == e.event => {
                menu.app_at(e.event_x, e.event_y, &self.apps)
            }
            _ => None,
        });
        if let (3, Some(app)) = (e.detail, in_start) {
            // It is uncovered later as it looks now.
            if let Some(start) = &self.popup {
                self.keep_picture(start.window, start.menu.picture())?;
            }
            self.under = self.popup.take();
            let icon = self.apps.list[app].icon.unwrap_or(Icon::Window);
            let (docked, file) = (self.apps.docked.contains(&app), self.apps.file(app));
            let entries = context::application(app, "Uruchom", icon, docked, file.is_some());
            self.open_entries(vec![entries], e.root_x, e.root_y)?;
            if self.popup.is_none() {
                self.popup = self.under.take();
                return self.close_menu();
            }
            return Ok(());
        }
        if matches!(e.detail, 1..=3) && self.is_under(e.event) {
            self.close_front()?;
            // Another application may be meant.
            return if e.detail == 3 {
                self.menu_click(e)
            } else {
                Ok(())
            };
        }
        if e.detail == 3 && desktop {
            self.close_menu()?;
            return self.open_context(e.root_x, e.root_y);
        }
        let Some(popup) = &mut self.popup else {
            return Ok(());
        };
        let inside = e.event == popup.window;
        let action = match e.detail {
            1..=3 if !inside => return self.close_menu(),
            1 => popup.menu.click(e.event_x, e.event_y, &self.apps),
            3 => match &popup.menu {
                Content::Quick(quick) => quick.more(e.event_x, e.event_y),
                _ => None,
            },
            4 | 5 if inside => popup.menu.scroll(e.detail == 5),
            _ => None,
        };
        action.map_or(Ok(()), |action| self.act(action))
    }

    fn act(&mut self, action: Action) -> Result<()> {
        match action {
            Action::Close => self.close_front(),
            Action::Redraw => self.show_menu(),
            Action::Find => self.find(),
            Action::FindAll => self.find_all(),
            Action::OpenFound => self.open_found(),
            Action::OpenQuick => self.open_quick(),
            Action::Play(command) => {
                if let Some(player) = &mut self.player {
                    player.tell(command);
                }
                Ok(())
            }
            Action::SetVolume | Action::SetMuted | Action::SetBrightness => {
                self.change_system(action)
            }
            Action::Switch(toggle) => self.switch(toggle),
            Action::Screenshot => {
                self.close_menu()?;
                // Windows need a moment to draw what was covered.
                self.deadlines.screenshot = Some(Instant::now() + SETTLE);
                Ok(())
            }
            Action::Calendar(day) => self.open_calendar(day),
            Action::OpenNotice(id) => self.open_notice(id),
            Action::ForgetNotice(id) => self.forget_notice(id),
            Action::ClearNotices => self.clear_notices(),
            Action::UseTray(key) => self.use_tray(key),
            Action::OpenTray(id, from) => self.open_tray(id, from),
            Action::ChooseTray(id) => self.choose_tray(id),
            Action::Resize => self.resize_menu(),
            Action::Lock => self.lock(),
            Action::Power(power) => {
                self.close_menu()?;
                // The start menu offers it only outside of a window.
                if !is_nested() {
                    system::power(power);
                }
                Ok(())
            }
            Action::Start(app) => {
                self.close_menu()?;
                self.start(app)
            }
            Action::Create(kind) => self.create(kind),
            Action::Settings(page) => self.open_settings(page),
            Action::Project(show) => self.project(show),
            // Only the settings offer these, and handle them there.
            Action::ArrangeScreens
            | Action::Sound(_)
            | Action::Blue(_)
            | Action::SetBluetooth
            | Action::SetWifi
            | Action::TrySaver
            | Action::SetFilling
            | Action::KeepScreens
            | Action::RestoreScreens
            | Action::StoreProfiles => Ok(()),
            Action::ApplyLook => {
                let chosen = self.popup.as_ref().and_then(|p| p.menu.appearance());
                chosen.cloned().map_or(Ok(()), |look| self.apply_look(look))
            }
            Action::AddToDesktop(app) => self.add_icon(app),
            Action::OpenIcon(index) => self.open_icon(index),
            Action::TrustIcon(index) => self.trust_icon(index),
            Action::RemoveIcon(index) => self.remove_icon(index),
            Action::AskName(index) => self.ask_name(index),
            Action::Rename => self.rename_icon(),
            Action::TidyIcons => self.tidy_icons(),
            Action::ToggleDocked(app) => {
                self.close_front()?;
                self.apps.toggle_docked(app);
                self.update_dock(true)
            }
            Action::CloseAll(window) => {
                self.close_menu()?;
                let has = |item: &&dock::Item| item.tasks.iter().any(|t| t.window == window);
                let item = self.dock.items().iter().find(has);
                for task in item.into_iter().flat_map(|item| &item.tasks) {
                    self.ask_to_close(task.window, x11rb::CURRENT_TIME)?;
                }
                Ok(())
            }
            Action::ShowWindow(window) => {
                self.close_menu()?;
                self.bring(window, x11rb::CURRENT_TIME)
            }
            Action::Fill(window) => self.fill_half(window),
            Action::CloseWindow(window) => self.ask_to_close(window, x11rb::CURRENT_TIME),
            Action::MoveWindow(window, index) => {
                self.ask(
                    window,
                    self.atoms._NET_WM_DESKTOP,
                    [index, FROM_PAGER, 0, 0, 0],
                )?;
                self.show_menu()
            }
            Action::GoToWorkspace(index) => {
                self.close_menu()?;
                let data = [index, x11rb::CURRENT_TIME, 0, 0, 0];
                self.ask(self.root, self.atoms._NET_CURRENT_DESKTOP, data)
            }
            Action::TogglePin(app) => {
                if self.apps.toggle_pin(app) {
                    self.apps.save_pins();
                    self.show_menu()?;
                }
                Ok(())
            }
            Action::RefreshSession => {
                self.close_menu()?;
                if let Some(session) = self.session {
                    kill(session, Signal::SIGUSR1)?;
                }
                Ok(())
            }
            Action::Leave(group) => {
                self.close_menu()?;
                self.open_menu()?;
                if let Some(Popup {
                    menu: Content::Start(menu),
                    ..
                }) = &mut self.popup
                {
                    menu.ask_to_leave(group);
                }
                self.show_menu()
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

    fn key(&self, e: &KeyPressEvent) -> Result<Option<Key>> {
        Ok(read_key(&self.conn, e)?.map(Key::plain))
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
            // Our own window tells us more already.
            if !self.tasks.iter().any(|task| task.window == window) && !self.is_own(window) {
                let events = EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY;
                let watch = ChangeWindowAttributesAux::new().event_mask(events);
                self.conn
                    .change_window_attributes(window, &watch)?
                    .ignore_error();
            }
            let workspace = first(read(window, self.atoms._NET_WM_DESKTOP)?);
            occupied.extend(workspace);
            let state = read(window, self.atoms._NET_WM_STATE)?;
            tasks.push(Task {
                window,
                class: self.class(window)?,
                workspace: workspace.unwrap_or_default(),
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
        if let Some(capture) = &mut self.capture {
            let windows: Vec<Window> = tasks.iter().map(|task| task.window).collect();
            for (window, picture) in capture.follow(&self.conn, &windows)? {
                self.pictures.insert(window, Rc::new(picture));
            }
        }
        self.on_all(|shell| {
            let new = workspaces.clone();
            match shell.view.set_workspaces(&mut shell.fonts, new) {
                Some(span) => shell.show_panel(span),
                None => Ok(()),
            }
        })?;
        let before = std::mem::replace(&mut self.workspace, current.unwrap_or(0));
        if tasks != self.tasks || before != self.workspace {
            self.tasks = tasks;
            self.update_dock(false)?;
            self.update_previews()?;
            self.update_overview()?;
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
