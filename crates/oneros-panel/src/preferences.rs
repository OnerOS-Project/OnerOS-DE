//! The settings: pages at the left, their rows at the right. Every choice
//! applies at once. This is an ordinary window with a frame.

use std::borrow::Cow;
use std::cell::OnceCell;
use std::rc::Rc;
use std::time::Instant;

use crate::x11::motion::{LENGTH, ease};
use oneros_core::appearance::{Appearance, Fit, Frames, Hiding, SCALES, Saver, Style};
use oneros_core::color::Rgb;
use oneros_core::entry::Entry;
use oneros_core::entry::fold;
use oneros_core::mime::{self, Openers, USES};
use oneros_core::settings::data_directories;
use oneros_core::toolkit::icon_theme;
use oneros_draw::{Fonts, Icon, Ink, NORMAL, Painter, Pixmap, STRONG, TextStyle};

use crate::menu::Action;
use crate::screens::{self, Hit, Screens};
use crate::system::State;
use crate::usage::Usage;
use oneros_icons::{Pictures, Shelf};
use oneros_ui::controls::{Touch, button};
use oneros_ui::look::{Look, Place, SOFT, TEXT};
use oneros_ui::parts::{Answer, Popup};
use oneros_ui::{Editing, Fields, Held, Key, Text};

/// Largest size, and the least that window managers should allow.
pub const SIZE: (f32, f32) = (980.0, 648.0);
pub const LEAST: (f32, f32) = (640.0, 360.0);
const HEAD: f32 = 56.0;
const EDGE: f32 = 8.0;
const FIELD: f32 = 34.0;
const PAGE: f32 = 36.0;
/// Top of the first page in the list.
const PAGES: f32 = EDGE + 52.0;
const ROW: f32 = 46.0;
/// The small pictures of a choice, and the row that holds them.
const CARD: (f32, f32) = (96.0, 58.0);
const CARDS: f32 = 104.0;
const SLIDER: f32 = 180.0;
const STEP: u8 = 5;
const MAX_QUERY: usize = 60;
const SMALL: TextStyle = TextStyle::normal(12.0);

const ACCENTS: [Rgb; 6] = [
    Rgb::new(0x47, 0xb8, 0x95),
    Rgb::new(0x60, 0xa5, 0xfa),
    Rgb::new(0xa7, 0x8b, 0xfa),
    Rgb::new(0xf4, 0x72, 0xb6),
    Rgb::new(0xf8, 0x71, 0x71),
    Rgb::new(0xf5, 0x9e, 0x0b),
];

macro_rules! thumbnail {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../assets/wallpapers/thumbnails/",
            $name,
            ".png"
        ))
    };
}

/// Name in the settings, name in the interface, picture.
const WALLPAPERS: [(&str, &str, &[u8]); 6] = [
    (
        "lake-sunset",
        "Zachód nad jeziorem",
        thumbnail!("lake-sunset"),
    ),
    ("aurora", "Zorza", thumbnail!("aurora")),
    ("misty-forest", "Mglisty las", thumbnail!("misty-forest")),
    ("dunes", "Wydmy", thumbnail!("dunes")),
    ("hills", "Wzgórza", thumbnail!("hills")),
    ("graphite", "Grafit", &[]),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Look,
    Wallpaper,
    Icons,
    Windows,
    Displays,
    Openers,
    Network,
    Sound,
    Notices,
    Lock,
    Saver,
    Keys,
    About,
}

impl Page {
    pub const ALL: [Self; 13] = [
        Self::Look,
        Self::Wallpaper,
        Self::Icons,
        Self::Windows,
        Self::Displays,
        Self::Openers,
        Self::Network,
        Self::Sound,
        Self::Notices,
        Self::Lock,
        Self::Saver,
        Self::Keys,
        Self::About,
    ];

    /// Title, further words that find it (without accents), and icon.
    pub const fn about(self) -> (&'static str, &'static str, Icon) {
        match self {
            Self::Look => (
                "Wygląd",
                "personalizacja akcent kolor styl glass motyw ramki okien animacje",
                Icon::Look,
            ),
            Self::Wallpaper => (
                "Tapeta",
                "tlo obraz pulpit dopasowanie siatka",
                Icon::Picture,
            ),
            Self::Icons => ("Ikony", "motyw paczka papirus symbole", Icon::Apps),
            Self::Windows => (
                "Okna",
                "przyciaganie krawedzie przelaczanie alt tab obszary pulpity panel dok pasek zadan ukrywanie ikony powiekszanie animacja",
                Icon::Windows,
            ),
            Self::Displays => (
                "Ekrany",
                "monitor wyswietlacz rozdzielczosc obrot odswiezanie profil uklad xrandr",
                Icon::Monitors,
            ),
            Self::Openers => (
                "Aplikacje domyślne",
                "otwieranie plikow przegladarka poczta terminal edytor xdg-open mime",
                Icon::Document,
            ),
            Self::Network => ("Sieć", "wifi wi-fi internet polaczenie", Icon::Network),
            Self::Sound => ("Dźwięk", "glosnosc wyciszenie", Icon::Volume),
            Self::Notices => (
                "Powiadomienia",
                "nie przeszkadzac cisza dymki czas komunikaty",
                Icon::Quiet,
            ),
            Self::Lock => (
                "Blokada ekranu",
                "haslo bezczynnosc zablokuj uspienie",
                Icon::Lock,
            ),
            Self::Saver => (
                "Wygaszacz ekranu",
                "screensaver zegar czarny ekran testuj bezczynnosc xscreensaver",
                Icon::Clock,
            ),
            Self::Keys => (
                "Klawiatura i skróty",
                "klawisze win super alt",
                Icon::Keyboard,
            ),
            Self::About => (
                "O systemie",
                "wersja procesor pamiec ekran rozdzielczosc",
                Icon::Info,
            ),
        }
    }

    pub fn matches(self, query: &str) -> bool {
        let (title, words, _) = self.about();
        fold(title).contains(query) || words.contains(query)
    }
}

/// One of several.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    Style,
    Frames,
    Fit,
    Switcher,
    Panel,
    Dock,
    LockAfter,
    SaverAfter,
    Saver,
    /// The same, with programs installed.
    AnySaver,
    Scale,
    ZoomSize,
    ZoomTime,
    NoticeTime,
}

/// Minutes until the screen is locked.
const LOCK_AFTER: [u8; 4] = [0, 5, 10, 30];
/// How much icons of the dock grow, in percent, and for how many milliseconds.
const ZOOM_SIZES: [u8; 4] = [10, 20, 35, 50];
const NOTICE_TIMES: [u8; 4] = [4, 6, 10, 20];
const ZOOM_TIMES: [u16; 4] = [80, 160, 250, 400];
const FRAMES: [Frames; 3] = [Frames::Large, Frames::Small, Frames::None];

impl Choice {
    fn options(self) -> &'static [&'static str] {
        match self {
            Self::Style => &["Zwykły", "Glass"],
            Self::Frames => &["Duża", "Mała", "Brak"],
            Self::Fit => &["Wypełnij", "Zmieść"],
            Self::Panel | Self::Dock => &["Widoczny", "Unika okien", "Ukrywa się"],
            Self::Switcher => &["Ten obszar", "Wszystkie obszary"],
            Self::LockAfter | Self::SaverAfter => &["Nigdy", "5 min", "10 min", "30 min"],
            Self::Saver => &["Zegar", "Czarny ekran"],
            Self::Scale => &["100%", "125%", "150%", "175%", "200%"],
            Self::AnySaver => &["Zegar", "Czarny ekran", "Programy"],
            Self::ZoomSize => &["10%", "20%", "35%", "50%"],
            Self::NoticeTime => &["4 s", "6 s", "10 s", "20 s"],
            Self::ZoomTime => &["80 ms", "160 ms", "250 ms", "400 ms"],
        }
    }

    fn chosen(self, look: &Appearance) -> usize {
        match self {
            Self::Style => usize::from(look.style == Style::Glass),
            Self::Frames => FRAMES.iter().position(|f| *f == look.frames).unwrap_or(0),
            Self::Fit => usize::from(look.fit == Fit::Fit),
            Self::Panel => look.panel_hiding as usize,
            Self::Dock => look.dock_hiding as usize,
            Self::Switcher => usize::from(look.switch_everywhere),
            Self::Scale => {
                let mut all = SCALES.iter();
                all.position(|percent| *percent == look.percent())
                    .unwrap_or(SCALES.len())
            }
            // Another number can only come from the file. None is then marked.
            Self::LockAfter | Self::SaverAfter => {
                let chosen = if self == Self::LockAfter {
                    look.lock_after
                } else {
                    look.saver_after
                };
                let mut all = LOCK_AFTER.iter();
                all.position(|minutes| *minutes == chosen)
                    .unwrap_or(LOCK_AFTER.len())
            }
            Self::ZoomSize => {
                let mut all = ZOOM_SIZES.iter();
                all.position(|size| *size == look.dock_zoom_size())
                    .unwrap_or(ZOOM_SIZES.len())
            }
            Self::NoticeTime => {
                let mut all = NOTICE_TIMES.iter();
                all.position(|time| *time == look.notice_time())
                    .unwrap_or(NOTICE_TIMES.len())
            }
            Self::ZoomTime => {
                let mut all = ZOOM_TIMES.iter();
                all.position(|time| *time == look.dock_zoom_time())
                    .unwrap_or(ZOOM_TIMES.len())
            }
            Self::Saver | Self::AnySaver => {
                let mut all = Saver::ALL.iter();
                all.position(|saver| *saver == look.saver).unwrap_or(0)
            }
        }
    }

    /// Whether it means anything with the other settings.
    fn is_open(self, look: &Appearance) -> bool {
        !matches!(self, Self::ZoomSize | Self::ZoomTime) || look.dock_zoom
    }

    fn choose(self, look: &mut Appearance, option: usize) {
        match self {
            Self::Style => look.style = [Style::Opaque, Style::Glass][option],
            Self::Frames => look.frames = FRAMES[option],
            Self::Scale => look.set_scale(SCALES[option]),
            Self::ZoomSize => look.set_dock_zoom_size(ZOOM_SIZES[option]),
            Self::NoticeTime => look.set_notice_time(NOTICE_TIMES[option]),
            Self::ZoomTime => look.set_dock_zoom_time(ZOOM_TIMES[option]),
            Self::Fit => look.fit = [Fit::Fill, Fit::Fit][option],
            Self::Panel => look.panel_hiding = Hiding::ALL[option],
            Self::Dock => look.dock_hiding = Hiding::ALL[option],
            Self::Switcher => look.switch_everywhere = option == 1,
            Self::LockAfter => look.lock_after = LOCK_AFTER[option],
            Self::SaverAfter => look.saver_after = LOCK_AFTER[option],
            Self::Saver | Self::AnySaver => look.saver = Saver::ALL[option],
        }
    }

    /// Width of an option without a picture.
    fn width(self) -> f32 {
        match self {
            Self::Switcher => 132.0,
            Self::LockAfter
            | Self::SaverAfter
            | Self::Scale
            | Self::ZoomSize
            | Self::ZoomTime
            | Self::NoticeTime => 64.0,
            Self::Saver | Self::AnySaver | Self::Panel | Self::Dock => 104.0,
            _ => 84.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Switch {
    Animations,
    ThemeIcons,
    ThemeOwnIcons,
    LockOnSleep,
    LockDesktops,
    Snapping,
    DesktopGrid,
    Muted,
    Wifi,
    Filling,
    PanelEverywhere,
    DockEverywhere,
    AllWorkspaces,
    DockZoom,
    Quiet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slider {
    Glass,
    Volume,
}

#[derive(Clone, Debug, PartialEq)]
enum Row {
    Cards(&'static str, &'static str, Choice),
    Options(&'static str, &'static str, Choice),
    Accents,
    Wallpapers,
    Switch(&'static str, &'static str, Switch),
    Slider(&'static str, Slider),
    Fact(&'static str, String),
    Keys(&'static str, &'static [&'static str]),
    Screens(screens::Row),
    /// An icon theme. The first is the automatic choice.
    Theme(usize),
    /// What opens one of [`USES`]; the terminal comes after them.
    Opener(usize),
    /// Start the screensaver now.
    TrySaver,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    Page(Page),
    Back,
    Forward,
    Accent(usize),
    Wallpaper(usize),
    Option(Choice, usize),
    Switch(Switch),
    Slider(Slider),
    Screens(Hit),
    Theme(usize),
    Opener(usize),
    TrySaver,
}

/// Rows with one background, and the title above them.
struct Group {
    title: Option<Cow<'static, str>>,
    rows: Vec<Row>,
}

/// Where everything of a page is, with the scrolling taken off.
struct Layout {
    titles: Vec<(Cow<'static, str>, f32)>,
    groups: Vec<Place>,
    rows: Vec<(Row, Place)>,
    controls: Vec<(Control, Place)>,
    height: f32,
}

pub struct Preferences {
    painter: Painter,
    scale: f32,
    size: (f32, f32),
    pub appearance: Appearance,
    look: Look,
    pub state: State,
    facts: Vec<(&'static str, String)>,
    query: Text,
    editing: Editing,
    page: Page,
    back: Vec<Page>,
    forward: Vec<Page>,
    scroll: f32,
    hover: Option<Control>,
    /// Reached with the keyboard.
    focus: Option<Control>,
    holding: Option<Slider>,
    thumbnails: Vec<Option<Pixmap>>,
    pub screens: Screens,
    themes: Vec<Choices>,
    /// Read when their page is shown.
    openers: Option<Openers>,
    /// Applications for one use, by the names of their entries.
    offer: Option<(usize, Popup<String>)>,
    problem: Option<String>,
    shelf: Shelf,
    /// Whether the window of a nested session fills the screen around it.
    /// `None` where it cannot.
    pub filling: Option<bool>,
    /// What the desktop itself takes, while that is shown.
    pub usage: Option<Usage>,
    /// The page is another one than the picture shows.
    turned: bool,
    turn: Option<Turn>,
}

/// From one page to another: the old one fades while the new one rises.
struct Turn {
    old: Pixmap,
    mixed: Pixmap,
    since: Instant,
}

/// How far a new page rises, in logical pixels.
const RISE: f32 = 12.0;

/// Size to load icons of applications in, enough for twice the scale.
const APP: u32 = 48;

/// Applications that are offered for one use.
const MOST_OPENERS: usize = 14;

/// An icon theme with some of its icons.
struct Choices {
    /// `None` for the automatic choice.
    id: Option<String>,
    name: String,
    /// Loaded when they are first seen.
    samples: OnceCell<Vec<Rc<Pixmap>>>,
}

/// What themes are shown by, each with other names for the same.
const SAMPLES: [&[&str]; 6] = [
    &["folder"],
    &["internet-web-browser", "web-browser", "firefox"],
    &["utilities-terminal", "terminal"],
    &["accessories-text-editor", "text-editor"],
    &["multimedia-audio-player", "audio-x-generic"],
    &["image-x-generic"],
];
const SAMPLE: f32 = 26.0;

impl Choices {
    fn all() -> Vec<Self> {
        let automatic = Self {
            id: None,
            name: "Automatycznie".to_owned(),
            samples: OnceCell::new(),
        };
        let themes = oneros_icons::themes(&data_directories());
        let themes = themes.into_iter().map(|theme| Self {
            id: Some(theme.id),
            name: theme.name,
            samples: OnceCell::new(),
        });
        std::iter::once(automatic).chain(themes).collect()
    }

    fn samples(&self, side: u32) -> &[Rc<Pixmap>] {
        self.samples.get_or_init(|| {
            let Some(theme) = icon_theme(self.id.as_deref()) else {
                return Vec::new();
            };
            let pictures = Pictures::only(&data_directories(), &theme);
            let load = |names: &&[&str]| names.iter().find_map(|name| pictures.load(name, side));
            SAMPLES.iter().filter_map(load).map(Rc::new).collect()
        })
    }
}

impl Fields for Preferences {
    fn editing(&mut self) -> &mut Editing {
        &mut self.editing
    }

    fn room(&self) -> (f32, f32) {
        self.size
    }

    fn field_at(&mut self, at: (f32, f32)) -> Option<&mut Text> {
        if self.screens.asking.is_some() {
            return self.screens.asking.as_mut()?.field_at(at, self.size);
        }
        let place = if self.is_naming() {
            self.screens.naming_place.get()?
        } else {
            Place::new(EDGE + 10.0, EDGE + 10.0, self.side() - 20.0, FIELD)
        };
        self.field().filter(|_| place.has(at.0, at.1))
    }

    fn field(&mut self) -> Option<&mut Text> {
        if self.offer.is_some() {
            return None;
        }
        if self.is_naming() && self.screens.asking.is_none() {
            return self.screens.naming.as_mut();
        }
        match &mut self.screens.asking {
            Some(question) => question.text.as_mut(),
            None => Some(&mut self.query),
        }
    }

    fn is_mostly_text(&self) -> bool {
        true
    }
}

impl Preferences {
    /// `size` is in device pixels.
    pub fn new(
        scale: f32,
        size: (u32, u32),
        page: Page,
        appearance: Appearance,
        state: State,
    ) -> Option<Self> {
        let screen = "X11".to_owned();
        let mut facts = vec![
            (
                "Środowisko",
                format!("OnerOS DE {}", env!("CARGO_PKG_VERSION")),
            ),
            ("Serwer ekranu", screen),
            ("Licencja", "GNU GPL, wersja 3".to_owned()),
        ];
        facts.extend(crate::system::facts());
        let decode = |(_, _, png): &(_, _, &[u8])| Pixmap::decode_png(png).ok();
        let mut view = Self {
            painter: Painter::new(scale, size)?,
            scale,
            size: (size.0 as f32 / scale, size.1 as f32 / scale),
            look: Look::for_window(&appearance, None),
            shelf: Shelf::new(&appearance),
            appearance,
            state,
            facts,
            query: Text::default().with_most(MAX_QUERY),
            editing: Editing::default(),
            page,
            back: Vec::new(),
            forward: Vec::new(),
            scroll: 0.0,
            hover: None,
            focus: None,
            holding: None,
            thumbnails: WALLPAPERS.iter().map(decode).collect(),
            screens: Screens::default(),
            themes: Choices::all(),
            openers: None,
            offer: None,
            problem: None,
            filling: None,
            usage: None,
            turned: false,
            turn: None,
        };
        view.turn_to(page);
        view.turned = false;
        view.restyle(None, None);
        Some(view)
    }

    pub fn picture(&self) -> &Pixmap {
        let turning = self.turn.as_ref().map(|turn| &turn.mixed);
        turning.unwrap_or(self.painter.pixmap())
    }

    pub fn shows_usage(&self) -> bool {
        self.page == Page::About
    }

    pub fn is_turning(&self) -> bool {
        self.turn.is_some()
    }

    /// Show how far the change of the page is. Returns whether it goes on.
    pub fn turn(&mut self, now: Instant) -> bool {
        let Some(turn) = &mut self.turn else {
            return false;
        };
        if now >= turn.since + LENGTH {
            self.turn = None;
            return false;
        }
        let share = ease(turn.since, now);
        let new = self.painter.pixmap();
        let row = 4 * new.width() as usize;
        let side = if self.size.0 < 900.0 { 196.0 } else { 232.0 };
        let left = (4 * ((EDGE + side) * self.scale) as usize).min(row);
        let low = ((1.0 - share) * RISE * self.scale) as usize;
        let weight = (share * 256.0) as u32;
        turn.mixed.data_mut().copy_from_slice(new.data());
        let rows = turn.mixed.data_mut().chunks_exact_mut(row);
        let head = (HEAD * self.scale) as usize;
        for (y, (mixed, old)) in rows.zip(turn.old.data().chunks_exact(row)).enumerate() {
            // The title stays where it is.
            let from = if y >= head {
                (y - low.min(y - head)) * row
            } else {
                y * row
            };
            let new = &new.data()[from + left..from + row];
            for ((mixed, old), new) in mixed[left..].iter_mut().zip(&old[left..]).zip(new) {
                let sum = u32::from(*new) * weight + u32::from(*old) * (256 - weight);
                *mixed = (sum >> 8) as u8;
            }
        }
        true
    }

    /// Take over the look. `least_opacity` and `below`, the blurred wallpaper
    /// under the window, are there if glass has something to show.
    pub fn restyle(&mut self, least_opacity: Option<f64>, below: Option<&Pixmap>) {
        self.look = Look::for_window(&self.appearance, least_opacity);
        if !self.shelf.is_for(&self.appearance) {
            self.shelf = Shelf::new(&self.appearance);
        }
        self.look.ground(&mut self.painter, below);
    }

    /// The window has another size. Returns whether to draw.
    pub fn resize(&mut self, size: (u32, u32)) -> bool {
        let picture = self.painter.pixmap();
        if (picture.width(), picture.height()) == size {
            return false;
        }
        let Some(painter) = Painter::new(self.scale, size) else {
            return false;
        };
        self.painter = painter;
        self.turn = None;
        self.turned = false;
        self.restyle(None, None);
        self.size = (size.0 as f32 / self.scale, size.1 as f32 / self.scale);
        self.move_to(self.scroll);
        true
    }

    /// Go to a page, which the back button undoes.
    pub fn show(&mut self, page: Page) {
        if page != self.page {
            self.back.push(self.page);
            self.forward.clear();
            self.turn_to(page);
        }
    }

    fn turn_to(&mut self, page: Page) {
        self.page = page;
        self.turned = true;
        self.offer = None;
        self.problem = None;
        self.openers = (page == Page::Openers).then(Openers::load);
        self.scroll = 0.0;
        self.holding = None;
    }

    /// Pages that match what was typed.
    fn pages(&self) -> Vec<Page> {
        let query = fold(self.query.as_str().trim());
        let mut pages = Page::ALL.to_vec();
        pages.retain(|page| page.matches(&query));
        pages
    }

    fn side(&self) -> f32 {
        if self.size.0 < 900.0 { 196.0 } else { 232.0 }
    }

    /// In a very low window the pages move closer together.
    fn page_height(&self) -> f32 {
        let room = self.size.1 - PAGES - 2.0 * EDGE;
        PAGE.min(room / Page::ALL.len() as f32).max(3.0)
    }

    /// Room beside the title, for buttons of the page.
    fn bar(&self) -> Option<Place> {
        let (left, width) = self.content();
        let title = 172.0;
        let place = Place::new(left + title, 0.0, (width - title).max(1.0), HEAD);
        (self.page == Page::Displays).then_some(place)
    }

    /// Left edge and width of the rows.
    fn content(&self) -> (f32, f32) {
        let margin = if self.size.0 < 900.0 { 14.0 } else { 24.0 };
        let left = EDGE + self.side() + margin;
        (left, (self.size.0 - left - margin).max(1.0))
    }

    fn groups(&self) -> Vec<Group> {
        let group = |title: Option<&'static str>, rows| Group {
            title: title.map(Cow::Borrowed),
            rows,
        };
        let fact = |name, text: &str| Row::Fact(name, text.to_owned());
        match self.page {
            Page::Look => {
                let hint = "Zwykły działa szybciej na starszych komputerach.";
                let style = Row::Cards("Styl", hint, Choice::Style);
                let animations = Row::Switch(
                    "Animacje",
                    "Krótkie: menu, panel, dok, kalendarz i strony ustawień.",
                    Switch::Animations,
                );
                let frames = Row::Cards("Ramka", "", Choice::Frames);
                let glass = Row::Slider("Ilość Glass", Slider::Glass);
                vec![
                    group(None, vec![style, glass, animations]),
                    group(Some("Motyw"), vec![Row::Accents]),
                    group(Some("Okna"), vec![frames]),
                ]
            }
            Page::Wallpaper => {
                let fit = Row::Options("Dopasowanie", "", Choice::Fit);
                let hint = "Przeciągnięta ikona wskakuje na najbliższe wolne miejsce.";
                let grid = Row::Switch("Układaj ikony w siatce", hint, Switch::DesktopGrid);
                vec![
                    group(None, vec![Row::Wallpapers]),
                    group(None, vec![fit]),
                    group(Some("Ikony na pulpicie"), vec![grid]),
                ]
            }
            Page::Icons => {
                let hint = "Programy w menu, doku i zadaniach. Inaczej najpierw symbole OnerOS.";
                let first = Row::Switch("Najpierw ikony z paczki", hint, Switch::ThemeIcons);
                let hint = "Pliki, Ustawienia i inne, a w nich foldery. Inaczej własne symbole.";
                let ours = Row::Switch("Także aplikacje OnerOS", hint, Switch::ThemeOwnIcons);
                let themes = (0..self.themes.len()).map(Row::Theme).collect();
                vec![
                    group(None, vec![first, ours]),
                    group(Some("Paczka ikon"), themes),
                ]
            }
            Page::Windows => {
                let hint = "Do krawędzi i rogów ekranu, także klawiszem Win i strzałkami.";
                let snap = Row::Switch("Przyciągaj okna", hint, Switch::Snapping);
                let hint = "Wraca po dotknięciu krawędzi ekranu.";
                let panel = Row::Options("Panel", hint, Choice::Panel);
                let dock = Row::Options("Dok", hint, Choice::Dock);
                let hint = "Inaczej tylko te z bieżącego obszaru roboczego.";
                let all = Row::Switch(
                    "Pokazuj aplikacje z innych pulpitów",
                    hint,
                    Switch::AllWorkspaces,
                );
                let hint = "Ikona rośnie pod wskaźnikiem.";
                let zoom = Row::Switch("Powiększaj ikony", hint, Switch::DockZoom);
                let size = Row::Options("O ile", "", Choice::ZoomSize);
                let hint = "Bez animacji w Wyglądzie rośnie od razu.";
                let time = Row::Options("Czas animacji", hint, Choice::ZoomTime);
                let tab = Row::Options("Alt i Tab pokazuje", "", Choice::Switcher);
                vec![
                    group(Some("Przyciąganie"), vec![snap]),
                    group(Some("Przełączanie"), vec![tab]),
                    group(Some("Panel i dok"), vec![panel, dock]),
                    group(Some("Pasek zadań (dok)"), vec![all, zoom, size, time]),
                ]
            }
            Page::Displays => {
                let groups = self.screens.groups();
                let hint = "Tekst, przyciski i okna na wszystkich ekranach.";
                let scale = Row::Options("Skala", hint, Choice::Scale);
                let scale = group(Some("Rozmiar interfejsu"), vec![scale]);
                let hint = "Obszary robocze, wyszukiwarka i zegar.";
                let panel = Row::Switch("Panel", hint, Switch::PanelEverywhere);
                let hint = "Menu otwiera się na ekranie, na którym je klikniesz.";
                let dock = Row::Switch("Dok", hint, Switch::DockEverywhere);
                let others = group(Some("Także na pozostałych ekranach"), vec![panel, dock]);
                let hint = "Wszystkie klawisze trafiają tutaj. Wyjście: Ctrl+Alt+Shift+F11.";
                let filling = Row::Switch("Pełny ekran", hint, Switch::Filling);
                let nested = self
                    .filling
                    .map(|_| group(Some("Sesja w oknie"), vec![filling]));
                if groups.is_empty() {
                    let none = fact("Ekrany", "Serwer ich nie podaje");
                    let first = nested.into_iter();
                    return first.chain([group(None, vec![none]), scale]).collect();
                }
                let rows = |rows: Vec<_>| rows.into_iter().map(Row::Screens).collect();
                let groups = groups.into_iter().map(|(title, all)| Group {
                    title: title.map(Cow::Owned),
                    rows: rows(all),
                });
                {
                    let first = nested.into_iter().chain(groups);
                    first.chain([others, scale]).collect()
                }
            }
            Page::Openers => {
                let rows = (0..USES.len()).map(Row::Opener).collect();
                let mut groups = vec![
                    group(Some("Otwieraj w"), rows),
                    group(None, vec![Row::Opener(USES.len())]),
                ];
                if let Some(problem) = &self.problem {
                    groups.push(group(None, vec![fact("Nie udało się zapisać", problem)]));
                }
                groups
            }
            Page::Network => {
                let network = self.state.network;
                let connected = if network.connected {
                    "Połączono"
                } else {
                    "Brak"
                };
                let mut rows = vec![fact("Połączenie", connected)];
                if network.wifi.is_some() {
                    rows.push(Row::Switch("Wi-Fi", "", Switch::Wifi));
                }
                vec![group(None, rows)]
            }
            Page::Sound if self.state.volume.is_none() => {
                vec![group(
                    None,
                    vec![fact("Głośność", "Niedostępna w tej sesji")],
                )]
            }
            Page::Sound => {
                let volume = Row::Slider("Głośność", Slider::Volume);
                let muted = Row::Switch("Wyciszenie", "", Switch::Muted);
                vec![group(None, vec![volume, muted])]
            }
            Page::Lock => {
                let after = Row::Options(
                    "Zablokuj po",
                    "Bez ruchu myszą i klawiszy",
                    Choice::LockAfter,
                );
                let now = Row::Keys("Zablokuj teraz", &["Win", "L"]);
                let sleep = Row::Switch("Zablokuj przed uśpieniem", "", Switch::LockOnSleep);
                let desktops = Row::Switch(
                    "Zmiana środowiska na ekranie blokady",
                    "W prawym dolnym rogu. Po haśle kończy tę sesję.",
                    Switch::LockDesktops,
                );
                let mut rows = vec![after, sleep, desktops, now];
                if let Err(problem) = oneros_core::lock::command() {
                    rows.push(Row::Fact("Nie działa", problem));
                }
                vec![group(None, rows)]
            }
            Page::Notices => {
                let hint = "Tylko ważne pokażą się na ekranie, reszta czeka w centrum akcji.";
                let quiet = Row::Switch("Nie przeszkadzać", hint, Switch::Quiet);
                let hint = "Jeśli program nie poda innego czasu.";
                let time = Row::Options("Pokazuj przez", hint, Choice::NoticeTime);
                vec![group(None, vec![quiet, time])]
            }
            Page::Saver => {
                let kind = if oneros_core::lock::savers().is_empty() {
                    Choice::Saver
                } else {
                    Choice::AnySaver
                };
                let hint = "Bez ruchu myszą i klawiszy. Sam wygaszacz nie pyta o hasło.";
                let rows = vec![
                    Row::Options("Włącz po", hint, Choice::SaverAfter),
                    Row::Options("Pokazuje", "", kind),
                    Row::TrySaver,
                ];
                vec![group(None, rows)]
            }
            Page::Keys => vec![
                group(
                    Some("Okna"),
                    vec![
                        Row::Keys("Przełącz aplikację", &["Alt", "Tab"]),
                        Row::Keys("Przełącz okno aplikacji", &["Win", "Tab"]),
                        Row::Keys("Wszystkie okna", &["Ctrl", "Alt", "Tab"]),
                        Row::Keys("Lewa połowa", &["Win", "←"]),
                        Row::Keys("Prawa połowa", &["Win", "→"]),
                        Row::Keys("Maksymalizuj", &["Win", "↑"]),
                        Row::Keys("Przywróć albo minimalizuj", &["Win", "↓"]),
                        Row::Keys("Pełny ekran", &["Win", "F"]),
                        Row::Keys("Pokaż pulpit", &["Win", "D"]),
                        Row::Keys("Minimalizuj wszystkie", &["Win", "M"]),
                        Row::Keys("Przywróć wszystkie", &["Win", "Shift", "M"]),
                        Row::Keys("Minimalizuj pozostałe", &["Win", "Home"]),
                        Row::Keys("Zamknij", &["Alt", "F4"]),
                        Row::Keys("Zablokuj ekran", &["Win", "L"]),
                        Row::Keys("Wybierz ekrany", &["Win", "P"]),
                        Row::Keys("Szukaj wszędzie", &["Win", "S"]),
                        Row::Keys(
                            "Odśwież, gdy coś się zawiesi",
                            &["Ctrl", "Alt", "Shift", "End"],
                        ),
                    ],
                ),
                group(
                    Some("Obszary robocze"),
                    vec![
                        Row::Keys("Przejdź do obszaru", &["Win", "1–4"]),
                        Row::Keys("Przenieś okno do obszaru", &["Win", "Shift", "1–4"]),
                    ],
                ),
            ],
            Page::About => {
                let facts = self.facts.iter();
                let facts = facts.map(|(name, text)| fact(name, text)).collect();
                let (memory, processor) = match &self.usage {
                    Some(usage) => usage.texts(),
                    None => ("…".to_owned(), "…".to_owned()),
                };
                let usage = vec![Row::Fact("RAM", memory), Row::Fact("CPU", processor)];
                vec![
                    group(None, facts),
                    group(Some("Aktualne użycie środowiska"), usage),
                ]
            }
        }
    }

    fn layout(&self) -> Layout {
        let (left, width) = self.content();
        let top = HEAD - self.scroll;
        let mut y = top + 2.0;
        let mut layout = Layout {
            titles: Vec::new(),
            groups: Vec::new(),
            rows: Vec::new(),
            controls: Vec::new(),
            height: 0.0,
        };
        for group in self.groups() {
            if let Some(title) = group.title {
                layout.titles.push((title, y + 11.0));
                y += 28.0;
            }
            let start = y;
            for row in group.rows {
                let height = match &row {
                    Row::Screens(row) => self.screens.height(row, width),
                    Row::Cards(..) => CARDS,
                    Row::Wallpapers => 2.0 * (picture(width).1 + 32.0) + 12.0,
                    _ => ROW,
                };
                let place = Place::new(left, y, width, height);
                if let Row::Screens(row) = &row {
                    let hits = self.screens.controls(row, place).into_iter();
                    let hits = hits.map(|(hit, place)| (Control::Screens(hit), place));
                    layout.controls.extend(hits);
                }
                row_controls(&row, place, &mut layout.controls);
                layout.rows.push((row, place));
                y += height;
            }
            let height = y - start;
            layout.groups.push(Place::new(left, start, width, height));
            y += 18.0;
        }
        layout.height = y - top;
        layout
    }

    /// Everything that can be used, in the order of the keyboard.
    fn controls(&self) -> Vec<(Control, Place)> {
        let mut list = Vec::new();
        let high = self.page_height();
        for (row, page) in self.pages().into_iter().enumerate() {
            let y = PAGES + row as f32 * high;
            let place = Place::new(EDGE + 8.0, y, self.side() - 16.0, high - 2.0);
            list.push((Control::Page(page), place));
        }
        let left = self.content().0;
        for (control, x, some) in [
            (Control::Back, left, !self.back.is_empty()),
            (Control::Forward, left + 36.0, !self.forward.is_empty()),
        ] {
            if some {
                list.push((control, Place::new(x, 12.0, 36.0, 32.0)));
            }
        }
        if let Some(bar) = self.bar() {
            let hits = self.screens.bar(bar).into_iter();
            list.extend(hits.map(|(hit, place)| (Control::Screens(hit), place)));
        }
        list.extend(self.layout().controls);
        list.retain(|(control, _)| match control {
            Control::Screens(hit) => self.screens.is_usable(*hit),
            control => self.is_usable(*control),
        });
        list
    }

    fn is_usable(&self, control: Control) -> bool {
        match control {
            Control::Slider(Slider::Glass) => self.appearance.style == Style::Glass,
            Control::Option(choice, _) => choice.is_open(&self.appearance),
            _ => true,
        }
    }

    fn at(&self, x: f32, y: f32) -> Option<(Control, Place)> {
        self.controls().into_iter().find(|(control, place)| {
            // Rows that are scrolled away lie below the title.
            let fixed = matches!(
                control,
                Control::Page(_)
                    | Control::Back
                    | Control::Forward
                    | Control::Screens(Hit::Discard | Hit::Apply | Hit::Restore | Hit::Keep)
            );
            (fixed || y >= HEAD) && place.has(x, y)
        })
    }

    fn move_to(&mut self, scroll: f32) -> bool {
        let last = (self.layout().height - (self.size.1 - HEAD)).max(0.0);
        let scroll = scroll.clamp(0.0, last);
        std::mem::replace(&mut self.scroll, scroll) != scroll
    }

    /// The pointer moved, or left the window. Returns whether to draw.
    pub fn point(&mut self, at: Option<(i16, i16)>) -> bool {
        let at = at.map(|(x, y)| (f32::from(x) / self.scale, f32::from(y) / self.scale));
        if let Some(question) = &mut self.screens.asking {
            return at.is_some_and(|at| question.point(at, self.size));
        }
        if let Some((_, popup)) = &mut self.offer {
            return at.is_some_and(|(x, y)| popup.point(x, y));
        }
        if self.screens.is_dragging() {
            return at.is_some_and(|at| self.screens.drag(at));
        }
        if let (Some(slider), Some((x, _))) = (self.holding, at) {
            return self.slide(slider, x);
        }
        let hover = at.and_then(|(x, y)| self.at(x, y)).map(|c| c.0);
        std::mem::replace(&mut self.hover, hover) != hover
    }

    fn value(&self, slider: Slider) -> u8 {
        match slider {
            Slider::Glass => self.appearance.glass(),
            Slider::Volume => self.state.volume.map_or(0, |v| v.percent),
        }
    }

    fn set(&mut self, slider: Slider, percent: u8) -> bool {
        let old = self.value(slider);
        match (slider, &mut self.state.volume) {
            (Slider::Glass, _) => self.appearance.set_glass(percent),
            (Slider::Volume, Some(volume)) => volume.percent = percent.min(100),
            _ => {}
        }
        self.value(slider) != old
    }

    fn slide(&mut self, slider: Slider, x: f32) -> bool {
        let control = Control::Slider(slider);
        let Some((_, place)) = self.controls().into_iter().find(|c| c.0 == control) else {
            return false;
        };
        let steps = 100.0 / f32::from(STEP);
        let share = ((x - place.x) / place.w).clamp(0.0, 1.0);
        self.set(slider, ((share * steps).round() * f32::from(STEP)) as u8)
    }

    fn apply(slider: Slider) -> Action {
        match slider {
            Slider::Glass => Action::ApplyLook,
            Slider::Volume => Action::SetVolume,
        }
    }

    /// The button was released: use the value chosen last.
    pub fn release(&mut self) -> Option<Action> {
        if self.screens.is_dragging() {
            return self.screens.drop();
        }
        self.holding.take().map(Self::apply)
    }

    pub fn click(&mut self, x: i16, y: i16) -> Option<Action> {
        let (x, y) = (f32::from(x) / self.scale, f32::from(y) / self.scale);
        if let Some(question) = &mut self.screens.asking {
            let answer = question.press((x, y), self.size, (false, false));
            return Some(self.answered(answer));
        }
        if let Some((at, popup)) = self.offer.take() {
            // A click elsewhere only closes it.
            if let Some(id) = popup.at(x, y) {
                self.choose_opener(at, &id);
            }
            return Some(Action::Redraw);
        }
        self.focus = None;
        let control = self.at(x, y)?.0;
        if let Control::Slider(slider) = control {
            self.holding = Some(slider);
            self.slide(slider, x);
            return Some(Action::Redraw);
        }
        if let Control::Screens(Hit::Monitor(at)) = control {
            let map = Row::Screens(screens::Row::Map);
            let rows = self.layout().rows;
            let (_, place) = rows.into_iter().find(|(row, _)| *row == map)?;
            self.screens.grab(at, (x, y), place);
            return Some(Action::Redraw);
        }
        self.activate(control)
    }

    /// Applications for a use, the one in use first.
    fn able(&self, at: usize) -> Vec<&Entry> {
        let Some(openers) = &self.openers else {
            return Vec::new();
        };
        match USES.get(at) {
            Some((_, kinds)) => openers.able(kinds[0]),
            None => {
                let used = openers.terminal().map(|app| &app.id);
                let mut all = openers.terminals();
                all.sort_by_key(|app| Some(&app.id) != used);
                all
            }
        }
    }

    fn face(&self, app: &Entry) -> Option<Rc<Pixmap>> {
        self.shelf.get(app.icon.as_ref()?, APP)
    }

    fn offer(&mut self, at: usize) {
        let mut rows = self.layout().rows.into_iter();
        let place = rows.find(|(row, _)| *row == Row::Opener(at));
        let able = self.able(at).into_iter().take(MOST_OPENERS);
        let mut pictures = Vec::new();
        let items: Vec<_> = able
            .map(|app| {
                pictures.push(self.face(app));
                (Icon::Apps, app.name.clone(), app.id.clone())
            })
            .collect();
        if let Some((_, place)) = place.filter(|_| !items.is_empty()) {
            let corner = (place.x + place.w - 238.0, place.y + place.h - 6.0);
            let popup = Popup::new(corner, self.size, items).with_pictures(pictures);
            self.offer = Some((at, popup.with_chosen(0)));
        }
    }

    fn choose_opener(&mut self, at: usize, id: &str) {
        let done = match USES.get(at) {
            Some((_, kinds)) => {
                // Only kinds that it says it can open, and the one shown.
                let openers = self.openers.as_ref();
                let opens = |kind: &str| {
                    openers.is_some_and(|all| all.able(kind).iter().any(|app| app.id == id))
                };
                let kinds: Vec<&str> = kinds.iter().copied().filter(|kind| opens(kind)).collect();
                mime::choose(&kinds, id)
            }
            None => mime::choose_terminal(id),
        };
        self.problem = done.err().map(|error| error.to_string());
        self.openers = Some(Openers::load());
    }

    fn answered(&mut self, answer: Answer) -> Action {
        match answer {
            Answer::Yes => self.screens.agree(),
            Answer::No => self.screens.asking = None,
            Answer::Open => {}
        }
        Action::Redraw
    }

    fn activate(&mut self, control: Control) -> Option<Action> {
        let old = self.appearance.clone();
        match control {
            Control::Page(page) => {
                self.show(page);
                return Some(Action::Redraw);
            }
            Control::Back => {
                let page = self.back.pop()?;
                self.forward.push(self.page);
                self.turn_to(page);
                return Some(Action::Redraw);
            }
            Control::Forward => {
                let page = self.forward.pop()?;
                self.back.push(self.page);
                self.turn_to(page);
                return Some(Action::Redraw);
            }
            Control::Accent(at) => self.appearance.choose_accent(ACCENTS[at]),
            Control::Wallpaper(at) => {
                WALLPAPERS[at].0.clone_into(&mut self.appearance.wallpaper);
            }
            Control::Option(choice, option) => choice.choose(&mut self.appearance, option),
            Control::Switch(Switch::Animations) => {
                self.appearance.animations = !self.appearance.animations;
            }
            Control::Switch(Switch::ThemeIcons) => {
                self.appearance.theme_icons = !self.appearance.theme_icons;
            }
            Control::TrySaver => return Some(Action::TrySaver),
            Control::Opener(at) => {
                self.offer(at);
                return Some(Action::Redraw);
            }
            Control::Theme(at) => self.appearance.icons = self.themes.get(at)?.id.clone(),
            Control::Switch(Switch::ThemeOwnIcons) => {
                self.appearance.theme_own_icons = !self.appearance.theme_own_icons;
            }
            Control::Switch(Switch::LockOnSleep) => {
                self.appearance.lock_on_sleep = !self.appearance.lock_on_sleep;
            }
            Control::Switch(Switch::LockDesktops) => {
                self.appearance.lock_desktops = !self.appearance.lock_desktops;
            }
            Control::Switch(Switch::Snapping) => {
                self.appearance.snapping = !self.appearance.snapping;
            }
            Control::Switch(Switch::DesktopGrid) => {
                self.appearance.desktop_grid = !self.appearance.desktop_grid;
            }
            Control::Switch(Switch::PanelEverywhere) => {
                self.appearance.panel_everywhere = !self.appearance.panel_everywhere;
            }
            Control::Switch(Switch::AllWorkspaces) => {
                self.appearance.dock_all_workspaces = !self.appearance.dock_all_workspaces;
            }
            Control::Switch(Switch::Quiet) => {
                self.appearance.do_not_disturb = !self.appearance.do_not_disturb;
            }
            Control::Switch(Switch::DockZoom) => {
                self.appearance.dock_zoom = !self.appearance.dock_zoom;
            }
            Control::Switch(Switch::DockEverywhere) => {
                self.appearance.dock_everywhere = !self.appearance.dock_everywhere;
            }
            Control::Switch(Switch::Filling) => {
                let filling = self.filling.as_mut()?;
                *filling = !*filling;
                return Some(Action::SetFilling);
            }
            Control::Switch(Switch::Muted) => {
                let volume = self.state.volume.as_mut()?;
                volume.muted = !volume.muted;
                return Some(Action::SetMuted);
            }
            Control::Switch(Switch::Wifi) => {
                let wifi = self.state.network.wifi.as_mut()?;
                *wifi = !*wifi;
                return Some(Action::SetWifi);
            }
            Control::Screens(hit) => {
                let action = self.screens.activate(hit);
                self.move_to(self.scroll);
                return action;
            }
            Control::Slider(_) => return None,
        }
        (self.appearance != old).then_some(Action::ApplyLook)
    }

    pub fn scroll(&mut self, down: bool) -> Option<Action> {
        self.hover = None;
        self.move_to(self.scroll + if down { ROW } else { -ROW })
            .then_some(Action::Redraw)
    }

    /// The text of the field in use was changed by its menu.
    pub fn edited(&mut self) {
        if self.screens.asking.is_none() && !self.is_naming() {
            self.type_text();
        }
    }

    fn is_naming(&self) -> bool {
        self.page == Page::Displays && self.screens.naming.is_some()
    }

    fn type_text(&mut self) -> Action {
        self.focus = None;
        let pages = self.pages();
        if let Some(first) = pages.first()
            && !pages.contains(&self.page)
        {
            // Not a step to go back to.
            self.turn_to(*first);
        }
        Action::Redraw
    }

    pub fn key(&mut self, key: Key) -> Option<Action> {
        if let Some(question) = &mut self.screens.asking {
            let answer = question.key(key, Held::default());
            return Some(self.answered(answer));
        }
        if let Some((at, popup)) = &mut self.offer {
            let (at, id) = (*at, popup.key(key));
            if key == Key::Escape || id.is_some() {
                self.offer = None;
            }
            if let Some(id) = id {
                self.choose_opener(at, &id);
            }
            return Some(Action::Redraw);
        }
        if self.page == Page::Displays
            && let Some(action) = self.screens.key(key)
        {
            return action;
        }
        if let Some(Control::Screens(Hit::Monitor(at))) = self.focus
            && self.screens.push(at, key)
        {
            return Some(Action::Redraw);
        }
        let list = self.controls();
        let at = list.iter().position(|(c, _)| Some(*c) == self.focus);
        let last = list.len().checked_sub(1);
        let next = match (key, at) {
            (Key::Left | Key::Right, _) if let Some(Control::Slider(slider)) = self.focus => {
                let value = self.value(slider);
                let value = if key == Key::Right {
                    value.saturating_add(STEP)
                } else {
                    value.saturating_sub(STEP)
                };
                return self.set(slider, value).then(|| Self::apply(slider));
            }
            (Key::Enter | Key::Character(' '), Some(at)) => return self.activate(list[at].0),
            (Key::Enter, None) => {
                let page = *self.pages().first()?;
                return self.activate(Control::Page(page));
            }
            (Key::Escape, _) => {
                self.query.clear();
                return Some(self.type_text());
            }
            (Key::Backspace | Key::Character(_), _) => {
                let changed = self.query.typed(key, Held::default())?;
                return changed.then(|| self.type_text());
            }
            (Key::PageUp | Key::PageDown, _) => return self.scroll(key == Key::PageDown),
            (Key::Tab | Key::Right | Key::Down, Some(at)) if Some(at) != last => at + 1,
            (Key::Tab | Key::Right | Key::Down | Key::Home, _) => 0,
            (Key::Left | Key::Up, Some(at)) if at > 0 => at - 1,
            (Key::Left | Key::Up | Key::End, _) => last?,
            (
                Key::BackTab | Key::Delete | Key::Function(_) | Key::Command(_) | Key::Adjust(_),
                _,
            ) => return None,
        };
        let (control, place) = *list.get(next)?;
        self.focus = Some(control);
        if self.layout().controls.iter().any(|c| c.0 == control) {
            // Bring it into view, with some space around it.
            let (above, below) = (place.y - HEAD - 16.0, place.y + place.h + 30.0);
            if above < 0.0 {
                self.move_to(self.scroll + above);
            } else if below > self.size.1 {
                self.move_to(self.scroll + below - self.size.1);
            }
        }
        Some(Action::Redraw)
    }

    pub fn draw(&mut self, fonts: &mut Fonts) {
        let turned = std::mem::take(&mut self.turned);
        if turned && self.appearance.animations {
            let old = self.picture().clone();
            self.turn = Some(Turn {
                mixed: old.clone(),
                old,
                since: Instant::now(),
            });
        }
        self.draw_page(fonts);
        // Drawing takes time too, which should not be missing.
        let now = Instant::now();
        if let Some(turn) = self.turn.as_mut().filter(|_| turned) {
            turn.since = now;
        }
        self.turn(now);
    }

    fn draw_page(&mut self, fonts: &mut Fonts) {
        let look = &self.look.clone();
        let (width, height) = self.size;
        self.painter.clear(0.0, 0.0, width, height);
        let layout = self.layout();
        let (left, room) = self.content();
        for (title, middle) in &layout.titles {
            self.painter.text(fonts, title, left, *middle, STRONG, TEXT);
        }
        for Place { x, y, w, h } in &layout.groups {
            self.painter.rounded(*x, *y, *w, *h, 12.0, look.side);
        }
        for (row, place) in &layout.rows {
            let first = layout.groups.iter().any(|group| group.y == place.y);
            if !first {
                self.painter.fill(place.x, place.y, place.w, 1.0, look.line);
            }
            self.draw_row(fonts, look, row, *place);
        }
        for (control, place) in &layout.controls {
            self.draw_control(fonts, look, *control, *place);
        }
        let seen = height - HEAD;
        if layout.height > seen {
            let length = (seen - 8.0) * seen / layout.height;
            let share = self.scroll / (layout.height - seen);
            let top = HEAD + share * (seen - 8.0 - length);
            self.painter
                .rounded(width - 8.0, top, 4.0, length, 2.0, look.line);
        }

        // The title and the list cover what is scrolled away.
        self.painter.clear(0.0, 0.0, width, HEAD);
        self.painter
            .rounded(left, 11.0, 74.0, 34.0, 17.0, look.side);
        self.painter
            .outline(left, 11.0, 74.0, 34.0, 17.0, look.line);
        for (control, icon, x, some) in [
            (Control::Back, Icon::Back, left, !self.back.is_empty()),
            (
                Control::Forward,
                Icon::Forward,
                left + 36.0,
                !self.forward.is_empty(),
            ),
        ] {
            let current = [self.hover, self.focus].contains(&Some(control));
            let color = match (some, current) {
                (true, true) => look.accent,
                (true, false) => TEXT,
                _ => Rgb::new(0x5c, 0x62, 0x70),
            };
            self.painter.icon(icon, x + 11.0, 20.0, 16.0, color);
        }
        let title = TextStyle::strong(18.0);
        let name = self.page.about().0;
        self.painter
            .text_within(fonts, name, left + 88.0, 28.0, title, TEXT, room - 88.0);
        if let Some(bar) = self.bar() {
            self.screens.draw_bar(&mut self.painter, fonts, bar);
            for (hit, place) in self.screens.bar(bar) {
                self.draw_control(fonts, look, Control::Screens(hit), place);
            }
        }
        self.draw_side(fonts, look);
        if let Some(question) = &self.screens.asking {
            question.draw(&mut self.painter, fonts, look, self.size);
        }
        if let Some((_, popup)) = &self.offer {
            popup.draw(&mut self.painter, fonts, look);
        }
        self.editing.draw(&mut self.painter, fonts, look);
    }

    fn draw_side(&mut self, fonts: &mut Fonts, look: &Look) {
        let (side, height) = (self.side(), self.size.1 - 2.0 * EDGE);
        let pages = self.pages();
        let high = self.page_height();
        let painter = &mut self.painter;
        painter.clear(0.0, HEAD, EDGE + side, self.size.1);
        painter.rounded(EDGE, EDGE, side, height, 12.0, look.side);
        painter.outline(EDGE, EDGE, side, height, 12.0, look.line);

        let (x, middle) = (EDGE + 10.0, EDGE + 10.0 + FIELD / 2.0);
        painter.rounded(x, EDGE + 10.0, side - 20.0, FIELD, 6.0, look.highlight);
        painter.icon(Icon::Search, x + 12.0, middle - 7.0, 14.0, look.muted);
        let (x, room) = (x + 32.0, side - 56.0);
        if self.query.is_empty() {
            let hint = "Szukaj w ustawieniach";
            painter.text_within(fonts, hint, x, middle, NORMAL, look.muted, room);
        } else {
            self.query.draw(painter, fonts, look, (x, middle), room);
        }
        if pages.is_empty() {
            let middle = PAGES + PAGE / 2.0;
            painter.text(
                fonts,
                "Brak wyników",
                EDGE + 18.0,
                middle,
                NORMAL,
                look.muted,
            );
        }
        for (row, page) in pages.into_iter().enumerate() {
            let (name, _, icon) = page.about();
            let y = PAGES + row as f32 * high;
            let (x, w, h) = (EDGE + 8.0, side - 16.0, high - 2.0);
            let chosen = page == self.page;
            let is = |control: Option<Control>| control == Some(Control::Page(page));
            let (tile, color) = if chosen {
                painter.rounded(x, y, w, h, 8.0, look.accent);
                let tile = Ink {
                    color: TEXT,
                    alpha: 0.3,
                };
                (tile, look.accent.foreground())
            } else {
                if is(self.hover) {
                    painter.rounded(x, y, w, h, 8.0, look.highlight);
                }
                let raised = is(self.hover);
                (if raised { look.line } else { look.highlight }, TEXT)
            };
            if is(self.focus) {
                painter.outline(x, y, w, h, 8.0, TEXT);
            }
            let middle = y + h / 2.0;
            painter.rounded(x + 7.0, middle - 13.0, 26.0, 26.0, 7.0, tile);
            painter.icon(icon, x + 13.0, middle - 7.0, 14.0, color);
            painter.text_within(fonts, name, x + 44.0, middle, NORMAL, color, w - 52.0);
        }
    }

    fn draw_row(&mut self, fonts: &mut Fonts, look: &Look, row: &Row, place: Place) {
        let Place { x, y, w, h } = place;
        let (left, right, middle) = (x + 14.0, x + w - 14.0, y + h / 2.0);
        let (name, hint) = match row {
            Row::Cards(name, hint, _) | Row::Options(name, hint, _) => (*name, *hint),
            Row::Switch(name, hint, _) => (*name, *hint),
            Row::Slider(name, _) | Row::Fact(name, _) | Row::Keys(name, _) => (*name, ""),
            Row::Accents => ("Kolor akcentu", ""),
            Row::Wallpapers => return,
            Row::Theme(at) => return self.draw_theme(fonts, look, *at, place),
            Row::Opener(at) => return self.draw_opener(fonts, look, *at, place),
            Row::TrySaver => ("Sprawdź wygaszacz", "Ruch myszą albo klawisz go kończy."),
            Row::Screens(row) => {
                let painter = &mut self.painter;
                return self.screens.draw_row(painter, fonts, look, row, place);
            }
        };
        let painter = &mut self.painter;
        let used = match row {
            Row::Cards(_, _, choice) => choice.options().len() as f32 * (CARD.0 + 14.0),
            Row::Options(_, _, choice) => choice.options().len() as f32 * choice.width(),
            Row::Fact(..) => w * 0.62,
            Row::Slider(..) => SLIDER + 50.0,
            _ => 50.0,
        };
        let room = (w - 40.0 - used).max(60.0);
        let faint = match row {
            Row::Slider(_, Slider::Glass) => self.appearance.style != Style::Glass,
            Row::Options(_, _, choice) => !choice.is_open(&self.appearance),
            _ => false,
        };
        let color = if faint { look.muted } else { TEXT };
        if hint.is_empty() {
            painter.text_within(fonts, name, left, middle, NORMAL, color, room);
        } else {
            painter.text_within(fonts, name, left, middle - 8.0, NORMAL, color, room);
            painter.text_within(fonts, hint, left, middle + 9.0, SMALL, look.muted, room);
        }
        match row {
            Row::Fact(_, text) => {
                let wide = fonts.width(text, NORMAL, self.scale).min(used);
                let x = right - wide;
                painter.text_within(fonts, text, x, middle, NORMAL, look.muted, used);
            }
            Row::Keys(_, keys) => {
                let mut end = right;
                for key in keys.iter().rev() {
                    let wide = (fonts.width(key, SMALL, self.scale) + 16.0).max(28.0);
                    let (x, y) = (end - wide, middle - 13.0);
                    painter.rounded(x, y, wide, 26.0, 6.0, look.highlight);
                    painter.outline(x, y, wide, 26.0, 6.0, look.line);
                    painter.centered(fonts, key, x + wide / 2.0, middle, SMALL, TEXT);
                    end = x - 5.0;
                }
            }
            Row::Slider(_, slider) => {
                let value = self.value(*slider);
                let text = format!("{value}%");
                let center = right - 18.0;
                self.painter
                    .centered(fonts, &text, center, middle, NORMAL, look.muted);
                if faint {
                    let (x, w) = (right - SLIDER - 46.0, SLIDER);
                    self.painter
                        .rounded(x, middle - 3.0, w, 6.0, 3.0, look.highlight);
                }
            }
            Row::Options(..) => {
                let wide = used + 6.0;
                painter.rounded(right - wide, middle - 17.0, wide, 34.0, 9.0, look.well);
            }
            _ => {}
        }
    }

    fn draw_control(&mut self, fonts: &mut Fonts, look: &Look, control: Control, place: Place) {
        if !self.is_usable(control) {
            return;
        }
        let Place { x, y, w, h } = place;
        let (center, middle) = (x + w / 2.0, y + h / 2.0);
        let hover = self.hover == Some(control);
        let focus = self.focus == Some(control);
        let dark = look.accent.foreground();
        match control {
            Control::Accent(at) => {
                let accent = ACCENTS[at];
                let chosen = accent == self.appearance.chosen_accent();
                let painter = &mut self.painter;
                painter.rounded(center - 12.0, middle - 12.0, 24.0, 24.0, 12.0, accent);
                if chosen || hover || focus {
                    let ring = if chosen || focus {
                        TEXT.into()
                    } else {
                        look.line
                    };
                    painter.outline(x, y, w, h, 16.0, ring);
                    painter.outline(x + 0.5, y + 0.5, w - 1.0, h - 1.0, 15.5, ring);
                }
                if chosen {
                    let dark = accent.foreground();
                    painter.icon(Icon::Check, center - 7.0, middle - 7.0, 14.0, dark);
                }
            }
            Control::Wallpaper(at) => {
                let (name, label, _) = WALLPAPERS[at];
                let chosen = self.appearance.wallpaper == name;
                let height = h - 24.0;
                self.draw_picture(at, Place::new(x, y, w, height));
                self.frame(look, Place::new(x, y, w, height), chosen, hover || focus);
                let style = if chosen {
                    TextStyle::strong(12.0)
                } else {
                    SMALL
                };
                let middle = y + height + 14.0;
                self.painter
                    .centered(fonts, label, center, middle, style, TEXT);
            }
            Control::Option(choice @ (Choice::Style | Choice::Frames), at) => {
                let chosen = choice.chosen(&self.appearance) == at;
                let card = Place::new(x, y, w, CARD.1);
                self.draw_card(look, choice, at, card);
                self.frame(look, card, chosen, hover || focus);
                let style = if chosen {
                    TextStyle::strong(12.0)
                } else {
                    SMALL
                };
                let (label, middle) = (choice.options()[at], y + CARD.1 + 14.0);
                self.painter
                    .centered(fonts, label, center, middle, style, TEXT);
            }
            Control::Option(choice, at) => {
                let chosen = choice.chosen(&self.appearance) == at;
                let faint = !choice.is_open(&self.appearance);
                let painter = &mut self.painter;
                if chosen {
                    let back = if faint { look.line } else { look.accent.into() };
                    painter.rounded(x, y, w, h, 7.0, back);
                } else if hover {
                    painter.rounded(x, y, w, h, 7.0, look.highlight);
                }
                if focus {
                    painter.outline(x, y, w, h, 7.0, TEXT);
                }
                let (color, style) = if faint {
                    (look.muted, NORMAL)
                } else if chosen {
                    (dark, STRONG)
                } else {
                    (TEXT, NORMAL)
                };
                painter.centered(fonts, choice.options()[at], center, middle, style, color);
            }
            Control::Switch(switch) => {
                let on = match switch {
                    Switch::Animations => self.appearance.animations,
                    Switch::ThemeIcons => self.appearance.theme_icons,
                    Switch::ThemeOwnIcons => self.appearance.theme_own_icons,
                    Switch::LockOnSleep => self.appearance.lock_on_sleep,
                    Switch::LockDesktops => self.appearance.lock_desktops,
                    Switch::Snapping => self.appearance.snapping,
                    Switch::DesktopGrid => self.appearance.desktop_grid,
                    Switch::Muted => self.state.volume.is_some_and(|v| v.muted),
                    Switch::Wifi => self.state.network.wifi == Some(true),
                    Switch::PanelEverywhere => self.appearance.panel_everywhere,
                    Switch::AllWorkspaces => self.appearance.dock_all_workspaces,
                    Switch::Quiet => self.appearance.do_not_disturb,
                    Switch::DockZoom => self.appearance.dock_zoom,
                    Switch::DockEverywhere => self.appearance.dock_everywhere,
                    Switch::Filling => self.filling == Some(true),
                };
                let back = if on { look.accent.into() } else { look.line };
                let painter = &mut self.painter;
                painter.rounded(x, y, w, h, h / 2.0, back);
                let knob = if on { x + w - 21.0 } else { x + 3.0 };
                painter.rounded(knob, y + 3.0, 18.0, 18.0, 9.0, TEXT);
                if focus || hover {
                    let ring = if focus { TEXT.into() } else { look.line };
                    painter.outline(x - 3.0, y - 3.0, w + 6.0, h + 6.0, 15.0, ring);
                }
            }
            Control::Slider(slider) => {
                let used = w * f32::from(self.value(slider)) / 100.0;
                let painter = &mut self.painter;
                painter.rounded(x, middle - 3.0, w, 6.0, 3.0, look.line);
                if used >= 6.0 {
                    painter.rounded(x, middle - 3.0, used, 6.0, 3.0, look.accent);
                }
                painter.rounded(x + used - 8.0, middle - 8.0, 16.0, 16.0, 8.0, TEXT);
                if focus || self.holding == Some(slider) {
                    let (x, y) = (x + used - 11.0, middle - 11.0);
                    painter.outline(x, y, 22.0, 22.0, 11.0, look.accent);
                }
            }
            Control::Screens(hit) => {
                let touch = Touch { hover, focus };
                let painter = &mut self.painter;
                let spot = (hit, place);
                self.screens.draw_control(painter, fonts, look, spot, touch);
            }
            Control::TrySaver => {
                let touch = Touch { hover, focus };
                button(
                    &mut self.painter,
                    fonts,
                    look,
                    "Testuj",
                    place,
                    false,
                    touch,
                );
            }
            Control::Theme(_) | Control::Opener(_) => {
                if focus {
                    let (x, w) = (x + 4.0, w - 8.0);
                    self.painter.outline(x, y + 4.0, w, h - 8.0, 8.0, TEXT);
                }
            }
            Control::Page(_) | Control::Back | Control::Forward => {}
        }
    }

    fn draw_opener(&mut self, fonts: &mut Fonts, look: &Look, at: usize, place: Place) {
        let Place { x, y, w, h } = place;
        let middle = y + h / 2.0;
        let used = self.able(at).into_iter().next();
        let picture = used.and_then(|app| self.face(app));
        let used = used.map(|app| app.name.clone());
        let painter = &mut self.painter;
        if self.hover == Some(Control::Opener(at)) {
            painter.rounded(x + 4.0, y + 4.0, w - 8.0, h - 8.0, 8.0, look.highlight);
        }
        let name = USES.get(at).map_or("Terminal", |(name, _)| name);
        painter.text_within(fonts, name, x + 14.0, middle, NORMAL, TEXT, w / 2.0);
        let color = if used.is_some() { TEXT } else { look.muted };
        let used = used.unwrap_or_else(|| "Brak aplikacji".to_owned());
        let room = w / 2.0 - 90.0;
        let wide = fonts.width(&used, NORMAL, painter.scale()).min(room);
        let left = x + w - 40.0 - wide;
        painter.text_within(fonts, &used, left, middle, NORMAL, color, room);
        if let Some(picture) = picture {
            painter.thumbnail(left - 32.0, middle - 11.0, 22.0, 22.0, 0.0, &picture);
        }
        painter.icon(Icon::Down, x + w - 30.0, middle - 8.0, 16.0, look.muted);
    }

    fn draw_theme(&mut self, fonts: &mut Fonts, look: &Look, at: usize, place: Place) {
        let Place { x, y, w, h } = place;
        // Loading icons takes time.
        if y + h < HEAD || y > self.size.1 {
            return;
        }
        let Some(theme) = self.themes.get(at) else {
            return;
        };
        let painter = &mut self.painter;
        let middle = y + h / 2.0;
        if self.hover == Some(Control::Theme(at)) {
            painter.rounded(x + 4.0, y + 4.0, w - 8.0, h - 8.0, 8.0, look.highlight);
        }
        if theme.id == self.appearance.icons {
            painter.icon(Icon::Check, x + 14.0, middle - 7.0, 14.0, look.accent);
        }
        let wide = SAMPLE + 10.0;
        let used = SAMPLES.len() as f32 * wide;
        let room = (w - used - 60.0).max(40.0);
        painter.text_within(fonts, &theme.name, x + 38.0, middle, NORMAL, TEXT, room);
        for (at, sample) in theme
            .samples((SAMPLE * self.scale) as u32)
            .iter()
            .enumerate()
        {
            let left = x + w - 14.0 - used + at as f32 * wide;
            painter.thumbnail(left, middle - SAMPLE / 2.0, SAMPLE, SAMPLE, 0.0, sample);
        }
    }

    /// The line around a picture that can be chosen.
    fn frame(&mut self, look: &Look, place: Place, chosen: bool, current: bool) {
        let Place { x, y, w, h } = place;
        let ink: Ink = match (chosen, current) {
            (true, _) => look.accent.into(),
            (_, true) => SOFT.into(),
            _ => return,
        };
        for wide in [3.0, 4.0] {
            let (w, h) = (w + 2.0 * wide, h + 2.0 * wide);
            self.painter
                .outline(x - wide, y - wide, w, h, 7.0 + wide, ink);
        }
    }

    fn draw_picture(&mut self, at: usize, place: Place) {
        let Place { x, y, w, h } = place;
        match &self.thumbnails[at] {
            Some(picture) => self.painter.thumbnail(x, y, w, h, 7.0, picture),
            None => self
                .painter
                .rounded(x, y, w, h, 7.0, Rgb::new(0x24, 0x26, 0x2c)),
        }
    }

    /// The desktop in small, as this option makes it.
    fn draw_card(&mut self, look: &Look, choice: Choice, option: usize, card: Place) {
        let name = &self.appearance.wallpaper;
        let known = WALLPAPERS.iter().position(|w| w.0 == name);
        self.draw_picture(known.unwrap_or(0), card);
        let Place { x, y, w, .. } = card;
        let (left, top, wide, high) = (x + 21.0, y + 16.0, w - 42.0, 32.0);
        let glass = choice == Choice::Style && option == 1;
        let ink = |color| Ink {
            color,
            alpha: if glass { 0.55 } else { 1.0 },
        };
        let painter = &mut self.painter;
        painter.fill(x + 6.0, y, w - 12.0, 7.0, ink(Rgb::new(0x15, 0x17, 0x1c)));
        let border: Option<(f32, Ink)> = match (choice, option) {
            (Choice::Frames, 0) => Some((3.0, look.accent.into())),
            (Choice::Frames, 1) => Some((1.0, look.accent.into())),
            (Choice::Frames, _) => None,
            _ => Some((1.0, if glass { SOFT.into() } else { look.line })),
        };
        painter.rounded(left, top, wide, high, 5.0, ink(look.solid));
        if let Some((width, ink)) = border {
            let mut inset = 0.0;
            while inset < width {
                let (w, h) = (wide - 2.0 * inset, high - 2.0 * inset);
                painter.outline(left + inset, top + inset, w, h, 5.0 - inset, ink);
                inset += 1.0;
            }
        }
    }
}

/// Size of a wallpaper among rows of this width.
fn picture(width: f32) -> (f32, f32) {
    let wide = (width - 28.0 - 2.0 * 14.0) / 3.0;
    (wide, (wide * 0.5).round())
}

/// What can be used in a row.
fn row_controls(row: &Row, place: Place, controls: &mut Vec<(Control, Place)>) {
    let Place { x, y, w, h } = place;
    let (right, middle) = (x + w - 14.0, y + h / 2.0);
    match row {
        Row::Cards(_, _, choice) => {
            let count = choice.options().len();
            for option in 0..count {
                let before = (count - option) as f32 * (CARD.0 + 14.0) - 14.0;
                let place = Place::new(right - 4.0 - before, y + 12.0, CARD.0, h - 20.0);
                controls.push((Control::Option(*choice, option), place));
            }
        }
        Row::Options(_, _, choice) => {
            let (count, wide) = (choice.options().len(), choice.width());
            for option in 0..count {
                let x = right - 3.0 - (count - option) as f32 * wide;
                let place = Place::new(x, middle - 14.0, wide, 28.0);
                controls.push((Control::Option(*choice, option), place));
            }
        }
        Row::Accents => {
            for at in 0..ACCENTS.len() {
                let x = right - (ACCENTS.len() - at) as f32 * 38.0 + 6.0;
                let place = Place::new(x, middle - 16.0, 32.0, 32.0);
                controls.push((Control::Accent(at), place));
            }
        }
        Row::Wallpapers => {
            let (wide, high) = picture(w);
            for at in 0..WALLPAPERS.len() {
                let x = x + 14.0 + (at % 3) as f32 * (wide + 14.0);
                let y = y + 14.0 + (at / 3) as f32 * (high + 32.0);
                let place = Place::new(x, y, wide, high + 24.0);
                controls.push((Control::Wallpaper(at), place));
            }
        }
        Row::Switch(_, _, switch) => {
            let place = Place::new(right - 44.0, middle - 12.0, 44.0, 24.0);
            controls.push((Control::Switch(*switch), place));
        }
        Row::Slider(_, slider) => {
            let x = right - SLIDER - 46.0;
            let place = Place::new(x, middle - 14.0, SLIDER, 28.0);
            controls.push((Control::Slider(*slider), place));
        }
        Row::Theme(at) => controls.push((Control::Theme(*at), place)),
        Row::Opener(at) => controls.push((Control::Opener(*at), place)),
        Row::TrySaver => {
            let Place { x, y, w, h } = place;
            let place = Place::new(x + w - 114.0, y + (h - 32.0) / 2.0, 100.0, 32.0);
            controls.push((Control::TrySaver, place));
        }
        Row::Fact(..) | Row::Keys(..) | Row::Screens(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::{Network, Volume};

    #[test]
    fn pages_change_in_steps() {
        let mut fonts = Fonts::default();
        let mut window = preferences((980, 680), Page::Look);
        window.draw(&mut fonts);
        assert!(!window.is_turning(), "the first page is just there");
        let old = window.picture().clone();
        window.show(Page::About);
        window.draw(&mut fonts);
        let since = Instant::now();
        assert!(window.turn(since));
        let middle = window.picture().clone();
        assert!(!window.turn(since + LENGTH));
        assert!(middle != old && middle != *window.picture());
        window.appearance.animations = false;
        window.show(Page::Look);
        window.draw(&mut fonts);
        assert!(!window.is_turning());
    }

    #[test]
    fn another_application_can_be_offered() {
        let mut window = preferences((980, 680), Page::Openers);
        let openers = |window: &Preferences| {
            let controls = window.controls().into_iter();
            controls
                .filter(|(control, _)| matches!(control, Control::Opener(_)))
                .count()
        };
        assert_eq!(openers(&window), USES.len() + 1);
        let offer = |window: &mut Preferences| {
            let items = vec![(Icon::Apps, "Inna".to_owned(), "other".to_owned())];
            window.offer = Some((0, Popup::new((600.0, 200.0), window.size, items)));
        };
        offer(&mut window);
        assert_eq!(window.key(Key::Escape), Some(Action::Redraw));
        assert!(window.offer.is_none());
        // A click elsewhere closes it and does nothing else.
        offer(&mut window);
        window.click(30, 150);
        assert!(window.offer.is_none() && window.page == Page::Openers);
    }

    fn preferences(size: (u32, u32), page: Page) -> Preferences {
        let state = State {
            volume: Some(Volume {
                percent: 40,
                muted: false,
            }),
            network: Network {
                connected: true,
                wifi: Some(true),
            },
            ..State::default()
        };
        let mut window = Preferences::new(1.0, size, page, Appearance::default(), state).unwrap();
        let displays = screens::tests::sample(&["A", "B", "C"]);
        window.screens = Screens::new(displays, Default::default());
        window
    }

    fn click(preferences: &mut Preferences, wanted: Control) -> Option<Action> {
        let list = preferences.controls();
        let (_, p) = list.into_iter().find(|c| c.0 == wanted).unwrap();
        preferences.click((p.x + p.w / 2.0) as i16, (p.y + p.h / 2.0) as i16)
    }

    #[test]
    fn every_choice_changes_the_settings_once() {
        let mut window = preferences((980, 648), Page::Look);
        for (page, control) in [
            (Page::Look, Control::Accent(3)),
            (Page::Look, Control::Option(Choice::Style, 1)),
            (Page::Look, Control::Option(Choice::Frames, 2)),
            (Page::Wallpaper, Control::Wallpaper(4)),
            (Page::Wallpaper, Control::Option(Choice::Fit, 1)),
            (Page::Notices, Control::Option(Choice::NoticeTime, 2)),
            (Page::Windows, Control::Option(Choice::Switcher, 1)),
            (Page::Windows, Control::Option(Choice::Panel, 2)),
            (Page::Windows, Control::Option(Choice::Dock, 1)),
        ] {
            click(&mut window, Control::Page(page));
            let first = click(&mut window, control);
            assert_eq!(first, Some(Action::ApplyLook), "{control:?}");
            assert_eq!(click(&mut window, control), None, "{control:?}");
        }
        let mut large = preferences((980, 1400), Page::Windows);
        let size = Control::Option(Choice::ZoomSize, 3);
        assert_eq!(click(&mut large, size), Some(Action::ApplyLook));
        click(&mut large, Control::Option(Choice::ZoomTime, 2));
        let look = &large.appearance;
        assert_eq!((look.dock_zoom_size(), look.dock_zoom_time()), (50, 250));
        click(&mut large, Control::Switch(Switch::DockZoom));
        click(&mut large, Control::Switch(Switch::AllWorkspaces));
        let look = &large.appearance;
        assert!(!look.dock_zoom && look.dock_all_workspaces);
        assert!(large.controls().iter().all(|c| c.0 != size), "no use now");
        let snapping = Control::Switch(Switch::Snapping);
        assert_eq!(click(&mut window, snapping), Some(Action::ApplyLook));
        let look = &window.appearance;
        assert_eq!((look.style, look.frames), (Style::Glass, Frames::None));
        assert_eq!((look.wallpaper.as_str(), look.fit), ("hills", Fit::Fit));
        assert_eq!(look.chosen_accent(), ACCENTS[3]);
        assert!(look.switch_everywhere && !look.snapping);
        let hiding = (look.panel_hiding, look.dock_hiding);
        assert_eq!(hiding, (Hiding::Always, Hiding::Overlap));
    }

    #[test]
    fn everything_fits_and_can_be_drawn() {
        for size in [(980, 648), (784, 462), (640, 360), (200, 90)] {
            let mut window = preferences(size, Page::Look);
            window.appearance.style = Style::Glass;
            for page in Page::ALL {
                window.show(page);
                window.draw(&mut Fonts::default());
                while window.scroll(true).is_some() {}
                window.draw(&mut Fonts::default());
                if size.0 < 640 {
                    continue;
                }
                let (left, width) = window.content();
                for (control, p) in window.layout().controls {
                    let fits = p.x >= left && p.x + p.w <= left + width;
                    assert!(fits, "{control:?} at {size:?}");
                }
            }
        }
    }

    #[test]
    fn the_keyboard_reaches_everything_and_brings_it_into_view() {
        for page in Page::ALL {
            let mut window = preferences((640, 360), page);
            for _ in 0..window.controls().len() {
                assert_eq!(window.key(Key::Tab), Some(Action::Redraw));
                let focus = window.focus.unwrap();
                let list = window.controls();
                let (_, p) = list.iter().find(|c| c.0 == focus).unwrap();
                assert!(p.y >= 0.0 && p.y + p.h <= 360.0, "{focus:?}");
            }
            let last = window.controls().last().unwrap().0;
            assert_eq!(window.focus, Some(last));
        }
    }

    #[test]
    fn typing_finds_pages_and_back_returns() {
        let mut window = preferences((980, 648), Page::Look);
        for c in "głoś".chars() {
            window.key(Key::Character(c));
        }
        assert_eq!(
            (window.pages(), window.page),
            (vec![Page::Sound], Page::Sound)
        );
        assert_eq!(window.key(Key::Enter), Some(Action::Redraw));
        window.key(Key::Escape);
        assert_eq!(window.pages().len(), Page::ALL.len());
        assert_eq!(
            click(&mut window, Control::Page(Page::Keys)),
            Some(Action::Redraw)
        );
        click(&mut window, Control::Back);
        assert_eq!(window.page, Page::Sound);
        click(&mut window, Control::Forward);
        assert_eq!(window.page, Page::Keys);
        window.query = Text::new("qqq");
        assert_eq!(window.key(Key::Enter), None);
        window.draw(&mut Fonts::default());
    }

    #[test]
    fn sliders_follow_the_pointer_and_the_keys() {
        let mut window = preferences((980, 648), Page::Sound);
        let volume = Control::Slider(Slider::Volume);
        assert_eq!(click(&mut window, volume), Some(Action::Redraw));
        assert_eq!(window.state.volume.unwrap().percent, 50);
        assert!(window.point(Some((2000, -5))));
        assert_eq!(window.release(), Some(Action::SetVolume));
        assert_eq!(window.state.volume.unwrap().percent, 100);
        assert_eq!(window.release(), None);
        window.focus = Some(volume);
        assert_eq!(window.key(Key::Right), None);
        assert_eq!(window.key(Key::Left), Some(Action::SetVolume));
        assert_eq!(window.state.volume.unwrap().percent, 95);
        // Glass has an amount only where there is glass.
        window.show(Page::Look);
        let glass = Control::Slider(Slider::Glass);
        assert!(!window.controls().iter().any(|c| c.0 == glass));
    }

    #[test]
    fn names_and_pictures_are_valid() {
        let window = preferences((980, 648), Page::Look);
        let missing: Vec<_> = window.thumbnails.iter().map(Option::is_none).collect();
        assert_eq!(missing, [false, false, false, false, false, true]);
        for (name, ..) in WALLPAPERS {
            assert!(Appearance::parse(&format!("wallpaper = {name}")).is_ok());
        }
    }
}
