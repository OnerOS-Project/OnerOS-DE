//! Finder: applications, files and settings in one search, with a preview.

use std::io::Read as _;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};
use oneros_draw::{Fonts, Icon, NORMAL, Painter, Pixmap, STRONG, TextStyle};
use oneros_x11::Backdrop;

use crate::apps::{App, Apps};
use crate::files;
use crate::look::{Look, SOFT, TEXT};
use crate::menu::{Action, Key};
use crate::search::Found;

const PADDING: f32 = 14.0;
pub const RADIUS: f32 = 12.0;
const FIELD: f32 = 40.0;
const TAB: (f32, f32) = (112.0, 28.0);
const ROW: f32 = 36.0;
const FOOT: f32 = 34.0;
const BUTTON: (f32, f32) = (96.0, 32.0);
const SMALL: TextStyle = TextStyle::normal(11.0);
/// What each key does, shown before the first letter.
const KEYS: [(&str, &str); 4] = [
    ("↑ ↓", "wybór"),
    ("Tab", "zakres"),
    ("Enter", "otwiera"),
    ("Esc", "zamyka"),
];
const MAX_QUERY: usize = 100;
/// Shorter texts match nearly every file.
pub const LEAST_FOR_FILES: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    All,
    Apps,
    Files,
    Settings,
}

const SCOPES: [(Scope, &str); 4] = [
    (Scope::All, "Wszystko"),
    (Scope::Apps, "Aplikacje"),
    (Scope::Files, "Pliki"),
    (Scope::Settings, "Ustawienia"),
];

/// Name, further words that find it, icon and action.
const SETTINGS: [(&str, &str, Icon, Action); 2] = [
    (
        "Personalizacja",
        "akcent kolor tapeta styl glass motyw wyglad",
        Icon::Palette,
        Action::Personalize,
    ),
    (
        "Szybkie akcje",
        "glosnosc dzwiek siec wifi zrzut ekranu wylacz wyloguj bateria",
        Icon::Settings,
        Action::OpenQuick,
    ),
];

/// A result. Numbers are positions in the lists they come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    App(usize),
    Setting(usize),
    File(usize),
}

/// What to open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chosen {
    App(usize),
    Path(PathBuf),
    Setting(Action),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Tab(usize),
    Row(usize),
    /// An example, shown before the first letter.
    Example(usize),
    Open,
}

/// Details of the selected result.
struct Preview {
    item: Item,
    icon: Option<Icon>,
    name: String,
    /// Kind, size and date.
    facts: Vec<String>,
    text: Vec<String>,
    place: String,
}

pub struct Finder {
    painter: Painter,
    scale: f32,
    size: (f32, f32),
    /// Whether the text is shown here, because the panel has no room for it.
    own_field: bool,
    query: String,
    scope: Scope,
    /// Icon, text to type and what it finds.
    examples: Vec<(Icon, String, &'static str)>,
    apps: Vec<usize>,
    settings: Vec<usize>,
    files: Vec<Found>,
    searching: bool,
    selected: usize,
    first: usize,
    hover: Option<Spot>,
    preview: Option<Preview>,
}

impl Finder {
    /// `available` is the logical space below the panel.
    pub fn new(scale: f32, available: (f32, f32), apps: &Apps, own_field: bool) -> Option<Self> {
        let width = available.0.min(680.0);
        let list = list_top(own_field);
        let space = available.1.min(360.0 + list) - list - FOOT;
        let height = list + (space / ROW).floor().max(1.0) * ROW + FOOT;
        let pixels = |v: f32| (v * scale).round().max(0.0) as u32;
        let mut finder = Self {
            painter: Painter::new(scale, (pixels(width), pixels(height)))?,
            scale,
            size: (width, height),
            own_field,
            query: String::new(),
            scope: Scope::All,
            examples: examples(apps),
            apps: Vec::new(),
            settings: Vec::new(),
            files: Vec::new(),
            searching: false,
            selected: 0,
            first: 0,
            hover: None,
            preview: None,
        };
        finder.filter(&apps.list);
        Some(finder)
    }

    pub fn picture(&self) -> &Pixmap {
        self.painter.pixmap()
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    /// What the search field says before the first letter.
    pub fn hint(&self) -> &'static str {
        match self.scope {
            Scope::All => "Szukaj w OnerOS",
            Scope::Apps => "Szukaj w aplikacjach",
            Scope::Files => "Szukaj w plikach",
            Scope::Settings => "Szukaj w ustawieniach",
        }
    }

    /// Replace the text. The caller then looks for files.
    pub fn type_text(&mut self, text: &str, apps: &[App]) {
        self.query = text.chars().take(MAX_QUERY).collect();
        self.filter(apps);
    }

    /// Nothing is typed yet, so examples take the place of results.
    fn is_empty(&self) -> bool {
        self.query.trim().is_empty()
    }

    fn list(&self) -> f32 {
        list_top(self.own_field)
    }

    fn tabs(&self) -> f32 {
        self.list() - TAB.1 - 10.0
    }

    /// Whether the text is long enough to look for files.
    pub fn wants_files(&self) -> bool {
        self.query.trim().chars().count() >= LEAST_FOR_FILES
    }

    fn filter(&mut self, apps: &[App]) {
        let query = oneros_core::entry::fold(self.query.trim());
        self.apps = (0..apps.len())
            .filter(|index| apps[*index].entry.matches(&self.query))
            .collect();
        // Names that begin with the text come first.
        let begins =
            |index: &usize| oneros_core::entry::fold(&apps[*index].entry.name).starts_with(&query);
        self.apps.sort_by_key(|index| !begins(index));
        self.settings = (0..SETTINGS.len())
            .filter(|index| {
                let (name, words, ..) = SETTINGS[*index];
                oneros_core::entry::fold(name).contains(&query) || words.contains(&query)
            })
            .collect();
        if query.is_empty() {
            self.apps.clear();
            self.settings.clear();
        }
        self.files.clear();
        self.searching = self.wants_files();
        (self.selected, self.first) = (0, 0);
        self.look_at_selected(apps);
    }

    pub fn add(&mut self, found: Vec<Found>, apps: &[App]) {
        self.files.extend(found);
        self.look_at_selected(apps);
    }

    pub fn done(&mut self) {
        self.searching = false;
    }

    fn count(&self, scope: Scope) -> usize {
        match scope {
            Scope::All => self.apps.len() + self.settings.len() + self.files.len(),
            Scope::Apps => self.apps.len(),
            Scope::Files => self.files.len(),
            Scope::Settings => self.settings.len(),
        }
    }

    fn item(&self, position: usize) -> Option<Item> {
        let app = |at: usize| self.apps.get(at).map(|app| Item::App(*app));
        let setting = |at: usize| self.settings.get(at).map(|at| Item::Setting(*at));
        let file = |at: usize| (at < self.files.len()).then_some(Item::File(at));
        match self.scope {
            Scope::Apps => app(position),
            Scope::Files => file(position),
            Scope::Settings => setting(position),
            Scope::All => {
                let (settings, apps) = (self.settings.len(), self.apps.len());
                if position < settings {
                    setting(position)
                } else if position < settings + apps {
                    app(position - settings)
                } else {
                    file(position - settings - apps)
                }
            }
        }
    }

    pub fn chosen(&self) -> Option<Chosen> {
        Some(match self.item(self.selected)? {
            Item::App(app) => Chosen::App(app),
            Item::Setting(at) => Chosen::Setting(SETTINGS[at].3),
            Item::File(at) => Chosen::Path(self.files[at].path.clone()),
        })
    }

    fn rows(&self) -> usize {
        ((self.size.1 - self.list() - FOOT) / ROW).round() as usize
    }

    /// Right edge of the list. The preview needs some room.
    fn split(&self) -> f32 {
        (self.size.0 * 0.52).round()
    }

    fn open_button(&self) -> (f32, f32) {
        let bottom = self.size.1 - FOOT - 8.0;
        (self.size.0 - PADDING - BUTTON.0, bottom - BUTTON.1)
    }

    fn spot(&self, x: i16, y: i16) -> Option<Spot> {
        let (x, y) = (f32::from(x) / self.scale, f32::from(y) / self.scale);
        let within = |at: f32, from: f32, length: f32| (from..from + length).contains(&at);
        if within(y, self.tabs(), TAB.1) && x >= PADDING {
            let tab = ((x - PADDING) / (TAB.0 + 6.0)) as usize;
            return (tab < SCOPES.len()).then_some(Spot::Tab(tab));
        }
        let (left, top) = self.open_button();
        if within(x, left, BUTTON.0) && within(y, top, BUTTON.1) && self.preview.is_some() {
            return Some(Spot::Open);
        }
        let list = self.list();
        if self.is_empty() {
            let at = ((y - list - ROW) / ROW).floor();
            let inside = within(x, PADDING, self.size.0 - 2.0 * PADDING);
            let found = inside && at >= 0.0 && (at as usize) < self.shown_examples();
            return found.then_some(Spot::Example(at as usize));
        }
        if within(x, PADDING, self.split() - PADDING) && within(y, list, self.rows() as f32 * ROW) {
            let row = self.first + ((y - list) / ROW) as usize;
            return (row < self.count(self.scope)).then_some(Spot::Row(row));
        }
        None
    }

    /// As many as fit below their title.
    fn shown_examples(&self) -> usize {
        self.examples.len().min(self.rows().saturating_sub(1))
    }

    pub fn point(&mut self, x: i16, y: i16) -> bool {
        let spot = self.spot(x, y);
        let changed = spot != self.hover;
        self.hover = spot;
        changed
    }

    /// A click selects a result, another one opens it.
    pub fn click(&mut self, x: i16, y: i16, apps: &[App]) -> Option<Action> {
        match self.spot(x, y)? {
            Spot::Open => return Some(Action::OpenFound),
            Spot::Row(row) if row == self.selected => return Some(Action::OpenFound),
            Spot::Row(row) => self.selected = row,
            Spot::Tab(tab) => self.show(SCOPES[tab].0),
            Spot::Example(at) => {
                let text = self.examples[at].1.clone();
                self.hover = None;
                self.type_text(&text, apps);
                return Some(Action::Find);
            }
        }
        self.look_at_selected(apps);
        Some(Action::Redraw)
    }

    fn show(&mut self, scope: Scope) {
        self.scope = scope;
        (self.selected, self.first) = (0, 0);
    }

    pub fn scroll(&mut self, down: bool) -> Option<Action> {
        let last = self.count(self.scope).saturating_sub(self.rows());
        let first = if down {
            (self.first + 3).min(last)
        } else {
            self.first.saturating_sub(3)
        };
        if first == self.first {
            return None;
        }
        self.first = first;
        self.hover = None;
        Some(Action::Redraw)
    }

    pub fn key(&mut self, key: Key, apps: &[App]) -> Option<Action> {
        let last = self.count(self.scope).saturating_sub(1);
        let page = self.rows();
        match key {
            Key::Up => self.selected = self.selected.checked_sub(1).unwrap_or(last),
            Key::Down if self.selected >= last => self.selected = 0,
            Key::Down => self.selected += 1,
            Key::PageUp => self.selected = self.selected.saturating_sub(page),
            Key::PageDown => self.selected = (self.selected + page).min(last),
            Key::Home => self.selected = 0,
            Key::End => self.selected = last,
            Key::Left | Key::Right => return None,
            Key::Tab => {
                let at = SCOPES.iter().position(|s| s.0 == self.scope).unwrap_or(0);
                self.show(SCOPES[(at + 1) % SCOPES.len()].0);
            }
            Key::Enter => return self.chosen().map(|_| Action::OpenFound),
            Key::Escape => return Some(Action::Close),
            Key::Backspace => {
                self.query.pop()?;
                self.filter(apps);
                return Some(Action::Find);
            }
            Key::Character(c) => {
                if c.is_control() || self.query.chars().count() >= MAX_QUERY {
                    return None;
                }
                self.query.push(c);
                self.filter(apps);
                return Some(Action::Find);
            }
        }
        self.first = self
            .first
            .clamp((self.selected + 1).saturating_sub(page), self.selected);
        self.look_at_selected(apps);
        Some(Action::Redraw)
    }

    /// Read the details of the selected result, if they are not known yet.
    fn look_at_selected(&mut self, apps: &[App]) {
        let Some(item) = self.item(self.selected) else {
            self.preview = None;
            return;
        };
        // Files keep their number only while the search goes on.
        let place = |finder: &Self| match item {
            Item::File(at) => files::short(&finder.files[at].path),
            Item::App(_) => "Aplikacje".to_owned(),
            Item::Setting(_) => "Ustawienia".to_owned(),
        };
        let place = place(self);
        let known = self.preview.as_ref();
        if known.is_some_and(|preview| preview.item == item && preview.place == place) {
            return;
        }
        let preview = |icon, name: &str, facts, text| Preview {
            item,
            icon,
            name: name.to_owned(),
            facts,
            text,
            place,
        };
        self.preview = Some(match item {
            Item::App(at) => {
                let entry = &apps[at].entry;
                let mut facts = vec!["Aplikacja".to_owned()];
                facts.extend(Some(entry.comment.clone()).filter(|c| !c.is_empty()));
                preview(apps[at].icon, &entry.name, facts, Vec::new())
            }
            Item::Setting(at) => {
                let (name, _, icon, _) = SETTINGS[at];
                preview(Some(icon), name, vec!["Ustawienia".to_owned()], Vec::new())
            }
            Item::File(at) => {
                let found = &self.files[at];
                let (icon, kind) = kind(&found.path, found.folder);
                let facts = facts(&found.path, found.folder, kind);
                preview(
                    Some(icon),
                    &name(&found.path),
                    facts,
                    beginning(&found.path),
                )
            }
        });
    }

    pub fn prepare(&mut self, look: &Look, backdrop: Option<&Backdrop>) {
        look.floating(&mut self.painter, self.size, RADIUS, look.sheet, backdrop);
        let (width, height) = self.size;
        self.painter
            .fill(1.0, height - FOOT, width - 2.0, 1.0, look.line);
        self.painter.keep_as_base();
    }

    pub fn draw(&mut self, fonts: &mut Fonts, look: &Look, apps: &Apps) {
        let (width, height) = self.size;
        self.painter.clear(0.0, 0.0, width, height);
        if self.own_field {
            self.draw_field(fonts, look);
        }
        let (tabs, list, empty) = (self.tabs(), self.list(), self.is_empty());
        for (index, (scope, label)) in SCOPES.into_iter().enumerate() {
            let x = PADDING + index as f32 * (TAB.0 + 6.0);
            let chosen = scope == self.scope;
            let text = if empty {
                label.to_owned()
            } else {
                format!("{label} {}", self.count(scope))
            };
            let (color, text_color) = if chosen {
                (look.accent.into(), look.accent.foreground())
            } else if self.hover == Some(Spot::Tab(index)) {
                (look.highlight, TEXT)
            } else {
                (look.field, SOFT)
            };
            let painter = &mut self.painter;
            painter.rounded(x, tabs, TAB.0, TAB.1, TAB.1 / 2.0, color);
            let (center, middle) = (x + TAB.0 / 2.0, tabs + TAB.1 / 2.0);
            painter.centered(fonts, &text, center, middle, NORMAL, text_color);
        }
        if empty {
            return self.draw_examples(fonts, look);
        }
        let count = self.count(self.scope);
        let split = self.split();
        self.painter.fill(
            split + 8.0,
            list,
            1.0,
            height - FOOT - list - 8.0,
            look.line,
        );
        if count == 0 {
            let text = match (self.scope, self.searching, self.wants_files()) {
                (Scope::Files, _, false) => "Wpisz co najmniej 2 znaki",
                (_, true, _) => "Szukam…",
                _ => "Brak wyników",
            };
            let center = f32::midpoint(PADDING, split);
            self.painter
                .centered(fonts, text, center, list + ROW / 2.0, NORMAL, look.muted);
        }
        for row in self.first..count.min(self.first + self.rows()) {
            self.draw_row(fonts, look, apps, row);
        }
        if count > self.rows() {
            let track = self.rows() as f32 * ROW;
            let length = (track * self.rows() as f32 / count as f32).max(24.0);
            let share = self.first as f32 / (count - self.rows()) as f32;
            let top = list + share * (track - length);
            self.painter
                .rounded(split + 1.0, top, 4.0, length, 2.0, look.line);
        }
        self.draw_preview(fonts, look);
        let place = match &self.preview {
            Some(preview) => preview.place.as_str(),
            None => "",
        };
        let middle = height - FOOT / 2.0;
        let room = width - 2.0 * PADDING - 90.0;
        self.painter
            .text_within(fonts, place, PADDING, middle, SMALL, look.muted, room);
        if self.searching {
            let x = width - PADDING - 50.0;
            self.painter
                .text(fonts, "Szukam…", x, middle, SMALL, look.muted);
        }
    }

    fn draw_field(&mut self, fonts: &mut Fonts, look: &Look) {
        let hint = self.hint();
        let width = self.size.0 - 2.0 * PADDING;
        let middle = PADDING + FIELD / 2.0;
        let painter = &mut self.painter;
        painter.rounded(PADDING, PADDING, width, FIELD, 8.0, look.field);
        painter.outline(PADDING, PADDING, width, FIELD, 8.0, look.accent);
        painter.icon(Icon::Search, PADDING + 12.0, middle - 8.0, 16.0, look.muted);
        let (x, room) = (PADDING + 38.0, width - 52.0);
        let style = TextStyle::normal(15.0);
        let mut cursor = x;
        if self.query.is_empty() {
            painter.text(fonts, hint, x + 4.0, middle, style, look.muted);
        } else {
            cursor += 1.0 + painter.text_within(fonts, &self.query, x, middle, style, TEXT, room);
        }
        painter.fill(cursor, middle - 9.0, 1.0, 18.0, TEXT);
    }

    fn draw_examples(&mut self, fonts: &mut Fonts, look: &Look) {
        let (width, height) = self.size;
        let (list, shown) = (self.list(), self.shown_examples());
        let painter = &mut self.painter;
        let title = "Zacznij pisać, na przykład:";
        let middle = list + ROW / 2.0;
        painter.text(fonts, title, PADDING + 10.0, middle, NORMAL, look.muted);
        for (at, (icon, text, about)) in self.examples[..shown].iter().enumerate() {
            let top = list + (at + 1) as f32 * ROW;
            let middle = top + ROW / 2.0;
            if self.hover == Some(Spot::Example(at)) {
                let width = width - 2.0 * PADDING;
                painter.rounded(PADDING, top, width, ROW, 8.0, look.highlight);
            }
            painter.icon(*icon, PADDING + 12.0, middle - 9.0, 18.0, SOFT);
            let (x, second) = (PADDING + 42.0, PADDING + 150.0);
            painter.text_within(fonts, text, x, middle, STRONG, TEXT, second - x - 8.0);
            let room = width - PADDING - second;
            painter.text_within(fonts, about, second, middle, NORMAL, look.muted, room);
        }
        let (mut x, middle) = (PADDING, height - FOOT / 2.0);
        for (key, what) in KEYS {
            x += painter.text(fonts, key, x, middle, SMALL, TEXT) + 6.0;
            x += painter.text(fonts, what, x, middle, SMALL, look.muted) + 20.0;
        }
    }

    fn draw_row(&mut self, fonts: &mut Fonts, look: &Look, apps: &Apps, row: usize) {
        let Some(item) = self.item(row) else { return };
        let (name, icon, detail) = match item {
            Item::App(at) => (
                apps.list[at].entry.name.clone(),
                apps.list[at].icon,
                String::new(),
            ),
            Item::Setting(at) => (
                SETTINGS[at].0.to_owned(),
                Some(SETTINGS[at].2),
                String::new(),
            ),
            Item::File(at) => {
                let found = &self.files[at];
                let folder = found.path.parent().map(files::short).unwrap_or_default();
                let icon = kind(&found.path, found.folder).0;
                (self::name(&found.path), Some(icon), folder)
            }
        };
        let top = self.list() + (row - self.first) as f32 * ROW;
        let middle = top + ROW / 2.0;
        let width = self.split() - PADDING - 4.0;
        let painter = &mut self.painter;
        if row == self.selected {
            painter.rounded(PADDING, top, width, ROW, 8.0, look.highlight);
            painter.rounded(PADDING, top + 9.0, 3.0, ROW - 18.0, 1.5, look.accent);
        } else if self.hover == Some(Spot::Row(row)) {
            painter.outline(PADDING, top, width, ROW, 8.0, look.line);
        }
        let center = PADDING + 22.0;
        if let Some(icon) = icon {
            painter.icon(icon, center - 9.0, middle - 9.0, 18.0, SOFT);
        } else {
            let letter = name
                .chars()
                .next()
                .unwrap_or('?')
                .to_uppercase()
                .to_string();
            painter.centered(fonts, &letter, center, middle, STRONG, SOFT);
        }
        let (x, room) = (PADDING + 42.0, width - 50.0);
        if detail.is_empty() {
            painter.text_within(fonts, &name, x, middle, NORMAL, TEXT, room);
        } else {
            painter.text_within(fonts, &name, x, middle - 7.0, NORMAL, TEXT, room);
            painter.text_within(fonts, &detail, x, middle + 8.0, SMALL, look.muted, room);
        }
    }

    fn draw_preview(&mut self, fonts: &mut Fonts, look: &Look) {
        let Some(preview) = &self.preview else { return };
        let left = self.split() + 24.0;
        let room = self.size.0 - PADDING - left;
        let (button_x, button_y) = self.open_button();
        let mut y = self.list() + 4.0;
        let painter = &mut self.painter;
        if let Some(icon) = preview.icon {
            painter.icon(icon, left, y, 48.0, look.accent);
        } else {
            let letter = preview.name.chars().next().unwrap_or('?').to_uppercase();
            let style = TextStyle::strong(36.0);
            painter.centered(
                fonts,
                &letter.to_string(),
                left + 24.0,
                y + 24.0,
                style,
                look.accent,
            );
        }
        y += 68.0;
        painter.text_within(
            fonts,
            &preview.name,
            left,
            y,
            TextStyle::strong(15.0),
            TEXT,
            room,
        );
        for fact in &preview.facts {
            y += 20.0;
            painter.text_within(fonts, fact, left, y, NORMAL, look.muted, room);
        }
        y += 14.0;
        let lines = ((button_y - 10.0 - y - 12.0) / 15.0).max(0.0) as usize;
        let lines = lines.min(preview.text.len());
        if lines > 0 {
            let height = lines as f32 * 15.0 + 12.0;
            painter.rounded(left, y, room, height, 6.0, look.field);
            for (index, line) in preview.text[..lines].iter().enumerate() {
                let middle = y + 13.5 + index as f32 * 15.0;
                painter.text_within(fonts, line, left + 8.0, middle, SMALL, SOFT, room - 16.0);
            }
        }
        let (center, middle) = (button_x + BUTTON.0 / 2.0, button_y + BUTTON.1 / 2.0);
        painter.rounded(button_x, button_y, BUTTON.0, BUTTON.1, 8.0, look.accent);
        painter.centered(
            fonts,
            "Otwórz",
            center,
            middle,
            STRONG,
            look.accent.foreground(),
        );
        if self.hover == Some(Spot::Open) {
            painter.outline(button_x, button_y, BUTTON.0, BUTTON.1, 8.0, TEXT);
        }
    }
}

/// Top of the list of results.
fn list_top(own_field: bool) -> f32 {
    let field = if own_field { FIELD + 10.0 } else { 0.0 };
    PADDING + field + TAB.1 + 10.0
}

/// Texts that find something: the first is the beginning of an application.
fn examples(apps: &Apps) -> Vec<(Icon, String, &'static str)> {
    let known = apps.docked.first().and_then(|index| apps.list.get(*index));
    let begin = known.or(apps.list.first()).map(|app| {
        let name = oneros_core::entry::fold(&app.entry.name);
        let word = name.split_whitespace().next().unwrap_or_default();
        let text = word.chars().take(4).collect();
        let about = "Początek nazwy aplikacji wystarczy";
        (app.icon.unwrap_or(Icon::Window), text, about)
    });
    let others = [
        (Icon::Files, ".pdf", "Pliki i foldery z katalogu domowego"),
        (
            Icon::Settings,
            "dzwiek",
            "Ustawienia; polskie znaki nie są potrzebne",
        ),
    ];
    let others = others.map(|(icon, text, about)| (icon, text.to_owned(), about));
    begin.into_iter().chain(others).collect()
}

fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// Icon and description by the end of the name.
fn kind(path: &Path, folder: bool) -> (Icon, &'static str) {
    if folder {
        return (Icon::Files, "Folder");
    }
    let end = path.extension().unwrap_or_default().to_string_lossy();
    match end.to_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "xcf" => (Icon::Picture, "Obraz"),
        "mp3" | "ogg" | "opus" | "flac" | "wav" | "m4a" => (Icon::Music, "Dźwięk"),
        "mp4" | "mkv" | "webm" | "avi" | "mov" => (Icon::Video, "Film"),
        "rs" | "c" | "h" | "py" | "js" | "ts" | "sh" | "html" | "css" | "json" | "toml" => {
            (Icon::Code, "Kod źródłowy")
        }
        "odt" | "ods" | "odp" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "pdf" => {
            (Icon::Office, "Dokument")
        }
        "txt" | "md" | "log" | "conf" | "ini" => (Icon::Editor, "Tekst"),
        _ => (Icon::NewFile, "Plik"),
    }
}

fn facts(path: &Path, folder: bool, kind: &str) -> Vec<String> {
    let mut facts = vec![kind.to_owned()];
    let Ok(data) = std::fs::metadata(path) else {
        return facts;
    };
    if !folder {
        facts.push(size(data.len()));
    }
    if let Ok(changed) = data.modified() {
        let changed: DateTime<Local> = changed.into();
        facts.push(format!("Zmieniono {}", changed.format("%d.%m.%Y %H:%M")));
    }
    facts
}

fn size(bytes: u64) -> String {
    let units = ["B", "kB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < units.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", units[unit]).replace('.', ",")
    }
}

/// The first lines of a text file. Only ordinary files are opened, because a
/// pipe or device could block.
fn beginning(path: &Path) -> Vec<String> {
    let text = matches!(kind(path, false).0, Icon::Editor | Icon::Code);
    let ordinary = std::fs::metadata(path).is_ok_and(|data| data.is_file());
    if !text || !ordinary {
        return Vec::new();
    }
    let mut bytes = Vec::new();
    let read = std::fs::File::open(path).and_then(|file| file.take(4096).read_to_end(&mut bytes));
    if read.is_err() || bytes.contains(&0) {
        return Vec::new();
    }
    String::from_utf8_lossy(&bytes)
        .lines()
        .take(20)
        .map(|line| line.replace('\t', "    ").replace(char::is_control, ""))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::tests::sample;

    fn typed(finder: &mut Finder, apps: &Apps, text: &str) {
        for c in text.chars() {
            assert_eq!(
                finder.key(Key::Character(c), &apps.list),
                Some(Action::Find)
            );
        }
    }

    #[test]
    fn finds_in_all_scopes() {
        let apps = sample(&[
            ("Sieć", "WebBrowser"),
            ("Kolorowanka", "Game"),
            ("Akolada", ""),
        ]);
        let mut finder = Finder::new(1.0, (1280.0, 760.0), &apps, false).unwrap();
        assert!(!finder.wants_files());
        assert_eq!(finder.count(Scope::All), 0);
        assert_eq!(finder.key(Key::Enter, &apps.list), None);
        typed(&mut finder, &apps, "kol");
        assert!(finder.wants_files() && finder.searching);
        let path = PathBuf::from("/nie/ma/kolejka.txt");
        let found = Found {
            path: path.clone(),
            folder: false,
        };
        finder.add(vec![found], &apps.list);
        // The settings are found by their further words.
        let counts = SCOPES.map(|(scope, _)| finder.count(scope));
        assert_eq!(counts, [4, 2, 1, 1]);
        assert_eq!(finder.chosen(), Some(Chosen::Setting(Action::Personalize)));
        finder.key(Key::Down, &apps.list);
        let Some(Chosen::App(app)) = finder.chosen() else {
            panic!()
        };
        assert_eq!(
            apps.list[app].entry.name, "Kolorowanka",
            "begins with the text"
        );
        finder.key(Key::End, &apps.list);
        assert_eq!(finder.chosen(), Some(Chosen::Path(path)));
        finder.key(Key::Tab, &apps.list);
        assert!(matches!(finder.chosen(), Some(Chosen::App(_))));
        assert_eq!(finder.hint(), "Szukaj w aplikacjach");
        assert_eq!(finder.key(Key::Escape, &apps.list), Some(Action::Close));
    }

    #[test]
    fn a_second_click_opens() {
        let apps = sample(&[("ka", ""), ("kb", "")]);
        let mut finder = Finder::new(1.0, (800.0, 556.0), &apps, true).unwrap();
        // Personalization, by its further words, and both applications.
        typed(&mut finder, &apps, "k");
        let list = finder.list();
        let row = |n: f32| (60, (list + (n + 0.5) * ROW) as i16);
        let (x, y) = row(2.0);
        assert_eq!(finder.click(x, y, &apps.list), Some(Action::Redraw));
        assert!(matches!(finder.chosen(), Some(Chosen::App(_))));
        assert_eq!(finder.click(x, y, &apps.list), Some(Action::OpenFound));
        assert_eq!(finder.click(x, row(4.0).1, &apps.list), None);
        let look = Look::new(&Default::default(), None);
        finder.prepare(&look, None);
        finder.draw(&mut Fonts::default(), &look, &apps);
    }

    #[test]
    fn examples_find_something() {
        let apps = sample(&[("Środowisko pracy", "Game")]);
        for own_field in [false, true] {
            let mut finder = Finder::new(1.0, (800.0, 556.0), &apps, own_field).unwrap();
            let look = Look::new(&Default::default(), None);
            finder.prepare(&look, None);
            finder.draw(&mut Fonts::default(), &look, &apps);
            assert_eq!(finder.shown_examples(), 3);
            for (at, scope) in [(0, Scope::Apps), (2, Scope::Settings)] {
                finder.type_text("", &apps.list);
                let y = finder.list() + (at as f32 + 1.5) * ROW;
                let click = finder.click(60, y as i16, &apps.list);
                assert_eq!(click, Some(Action::Find));
                assert_eq!(finder.query(), finder.examples[at].1);
                assert_eq!(finder.count(scope), 1, "{at}");
            }
        }
        // Without any application, and with hardly any room.
        let mut finder = Finder::new(1.0, (300.0, 100.0), &sample(&[]), false).unwrap();
        assert_eq!(finder.shown_examples(), 0);
        assert_eq!(finder.click(60, 90, &[]), None);
    }

    #[test]
    fn describes_files() {
        assert_eq!(size(999), "999 B");
        assert_eq!(size(1_250_000), "1,2 MB");
        assert_eq!(kind(Path::new("a/B.JPG"), false).1, "Obraz");
        assert_eq!(kind(Path::new("a.png"), true).1, "Folder");
        assert!(beginning(Path::new("/dev/zero")).is_empty());
    }
}
