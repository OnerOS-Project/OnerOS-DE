//! The start menu: filter, categories, applications, quick launch, account and
//! power.

use chrono::NaiveDate;
use oneros_core::color::Rgb;
use oneros_core::displays::Show;
use oneros_draw::{Fonts, Icon, Ink, NORMAL, Painter, Pixmap, TextStyle};
use oneros_x11::Backdrop;

use crate::apps::{App, Apps, MAX_PINS};
use crate::categories::{self, Strip};
use crate::files::Kind;
use crate::leave::{Abilities, Group, Leave, Reply};
use crate::preferences::Page;
use crate::system::{Power, Toggle};
use oneros_ui::look::{Look, Place, TEXT};
use oneros_ui::{Editing, Fields, Held, Key, Text};

const PADDING: f32 = 6.0;
const WIDTH: f32 = 420.0;
const FIELD: f32 = 44.0;
const LIST: f32 = FIELD + categories::HEIGHT + PADDING;
const ROW: f32 = 48.0;
const TILE: f32 = 36.0;
const BAR: f32 = 46.0;
/// Quick launch, and the buttons at the right.
const BUTTON: (f32, f32) = (40.0, 44.0);
const SIDE: f32 = 44.0;
pub const RADIUS: f32 = 14.0;
/// Width of the scroll bar, and the least length of its handle.
const SCROLLBAR: (f32, f32) = (4.0, 28.0);
const MAX_QUERY: usize = 100;
const NAME: TextStyle = TextStyle::medium(14.0);
const COMMENT: TextStyle = TextStyle::normal(12.0);
const VEIL: Ink = Ink {
    color: Rgb::new(0x0c, 0x0e, 0x12),
    alpha: 0.55,
};

/// What a click or a key asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Close,
    Start(usize),
    TogglePin(usize),
    Create(Kind),
    Settings(Page),
    /// Put a link to the application on the desktop.
    AddToDesktop(usize),
    /// Open an icon of the desktop, allow it to start its program, remove it.
    OpenIcon(usize),
    TrustIcon(usize),
    RemoveIcon(usize),
    /// Ask for another name, and use what was typed.
    AskName(usize),
    Rename,
    /// Forget where icons were put by hand.
    TidyIcons,
    /// Pin to the dock, or take away.
    ToggleDocked(usize),
    /// Close every window of the application that this window belongs to.
    CloseAll(u32),
    /// For the overview of windows.
    ShowWindow(u32),
    CloseWindow(u32),
    /// To a workspace.
    MoveWindow(u32, u32),
    /// Put a window into the half that is offered.
    Fill(u32),
    GoToWorkspace(u32),
    /// Take over what was chosen about the look.
    ApplyLook,
    LogOut,
    /// Restart the shell. Applications stay open.
    RefreshSession,
    /// Let the monitors show this.
    Project(Show),
    /// Open the start menu with this list.
    Leave(Group),
    Redraw,
    /// The text in Finder changed.
    Find,
    /// Look for the text of the start menu everywhere.
    FindAll,
    /// Open what is selected in Finder.
    OpenFound,
    OpenQuick,
    /// Use the planned arrangement of monitors, then ask whether to keep it.
    ArrangeScreens,
    KeepScreens,
    RestoreScreens,
    StoreProfiles,
    SetVolume,
    SetMuted,
    /// For what plays music.
    Play(crate::player::Command),
    SetWifi,
    SetBluetooth,
    /// For the sound server and for Bluetooth.
    Sound(crate::sound::Word),
    Blue(crate::bluetooth::Order),
    /// Fill the screen around a nested session, or no longer.
    SetFilling,
    SetBrightness,
    /// Switch something of the action center, which knows the new state.
    Switch(Toggle),
    Screenshot,
    /// Open the calendar at a day.
    Calendar(NaiveDate),
    /// One in the action center: use it, or throw it or all of them away.
    OpenNotice(u32),
    ForgetNotice(u32),
    ClearNotices,
    /// An icon of a program that has no room in the panel; what is inside an entry
    /// of its menu, from this place on; such an entry itself.
    UseTray(u32),
    OpenTray(i32, usize),
    ChooseTray(i32),
    /// Show the screensaver until somebody moves.
    TrySaver,
    /// Lock the screen.
    Lock,
    /// The surface has another size now.
    Resize,
    Power(Power),
}

/// A row after the applications.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Extra {
    /// Leave the category, which has no match.
    AllCategories,
    /// Look for the text everywhere.
    Everywhere,
}

/// What is below the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Category(categories::Spot),
    /// Position in the list of matches.
    Row(usize),
    Extra(Extra),
    Pin(usize),
    Quick(usize),
    Scrollbar,
    Leave(Group),
}

pub struct Menu {
    painter: Painter,
    scale: f32,
    width: f32,
    height: f32,
    query: Text,
    editing: Editing,
    strip: Strip,
    /// Whether the wheel turns above the categories.
    over_strip: bool,
    /// Indices of the applications that match.
    matches: Vec<usize>,
    /// Matches in other categories, if there are none in this one.
    elsewhere: usize,
    selected: usize,
    /// First visible position.
    first: usize,
    hover: Option<Spot>,
    /// Where the pointer holds the handle of the scroll bar, from its top.
    holding: Option<f32>,
    abilities: Abilities,
    leave: Option<Leave>,
}

impl Fields for Menu {
    fn editing(&mut self) -> &mut Editing {
        &mut self.editing
    }

    fn room(&self) -> (f32, f32) {
        (self.width, self.height)
    }

    fn field_at(&mut self, at: (f32, f32)) -> Option<&mut Text> {
        let here = Place::new(0.0, 0.0, self.width, FIELD).has(at.0, at.1);
        self.field().filter(|_| here)
    }

    fn field(&mut self) -> Option<&mut Text> {
        self.leave.is_none().then_some(&mut self.query)
    }

    fn is_mostly_text(&self) -> bool {
        true
    }
}

impl Menu {
    /// `available` is the logical space for the menu.
    pub fn new(
        fonts: &mut Fonts,
        scale: f32,
        available: (f32, f32),
        apps: &[App],
        abilities: Abilities,
    ) -> Option<Self> {
        let width = available.0.min(WIDTH);
        // Only whole rows.
        let space = available.1.min(536.0) - LIST - PADDING - BAR;
        let height = LIST + (space / ROW).floor().max(1.0) * ROW + PADDING + BAR;
        let size = |v: f32| (v * scale).round().max(0.0) as u32;
        Some(Self {
            painter: Painter::new(scale, (size(width), size(height)))?,
            scale,
            width,
            height,
            query: Text::default().with_most(MAX_QUERY),
            editing: Editing::default(),
            strip: Strip::new(fonts, scale, width, apps.iter().map(|app| &app.entry)),
            over_strip: false,
            matches: (0..apps.len()).collect(),
            elsewhere: 0,
            selected: 0,
            first: 0,
            hover: None,
            holding: None,
            abilities,
            leave: None,
        })
    }

    pub fn picture(&self) -> &Pixmap {
        self.painter.pixmap()
    }

    pub fn query(&self) -> &str {
        self.query.as_str()
    }

    fn extras(&self) -> impl Iterator<Item = Extra> {
        let all = (self.elsewhere > 0).then_some(Extra::AllCategories);
        let everywhere = (!self.query.as_str().trim().is_empty()).then_some(Extra::Everywhere);
        all.into_iter().chain(everywhere)
    }

    /// Rows in all: the matches and what comes after them.
    fn count(&self) -> usize {
        self.matches.len() + self.extras().count()
    }

    fn extra_at(&self, row: usize) -> Option<Extra> {
        self.extras().nth(row.checked_sub(self.matches.len())?)
    }

    fn rows(&self) -> usize {
        ((self.height - LIST - PADDING - BAR) / ROW).round() as usize
    }

    fn logical(&self, x: i16, y: i16) -> (f32, f32) {
        (f32::from(x) / self.scale, f32::from(y) / self.scale)
    }

    fn spot(&self, x: i16, y: i16, pins: usize) -> Option<Spot> {
        let (x, y) = self.logical(x, y);
        if (0.0..PADDING).contains(&(self.width - x))
            && (LIST..self.height - BAR).contains(&y)
            && self.handle().is_some()
        {
            return Some(Spot::Scrollbar);
        }
        if let Some(spot) = self.strip.spot(x, y - FIELD) {
            return Some(Spot::Category(spot));
        }
        if !(PADDING..self.width - PADDING).contains(&x) {
            return None;
        }
        if (LIST..LIST + self.rows() as f32 * ROW).contains(&y) {
            let row = self.first + ((y - LIST) / ROW) as usize;
            if let Some(extra) = self.extra_at(row) {
                return Some(Spot::Extra(extra));
            }
            return (row < self.matches.len()).then_some(if x >= self.pin_left() {
                Spot::Pin(row)
            } else {
                Spot::Row(row)
            });
        }
        if !(self.height - BAR..self.height).contains(&y) {
            return None;
        }
        for group in [Group::Power, Group::Account] {
            if (0.0..SIDE).contains(&(x - self.side(group))) {
                return Some(Spot::Leave(group));
            }
        }
        let quick = ((x - PADDING) / BUTTON.0) as usize;
        (quick < pins).then_some(Spot::Quick(quick))
    }

    /// Left edge of a button at the right.
    fn side(&self, group: Group) -> f32 {
        let count = if group == Group::Power { 1.0 } else { 2.0 };
        self.width - PADDING - count * SIDE
    }

    /// Lower right corner of what opens above these buttons.
    fn corner(&self) -> (f32, f32) {
        (self.width - 8.0, self.height - BAR - 8.0)
    }

    fn pin_left(&self) -> f32 {
        self.width - PADDING - 44.0
    }

    /// Top and length of the scroll bar's handle, if there is more to see.
    fn handle(&self) -> Option<(f32, f32)> {
        let (rows, count) = (self.rows(), self.count());
        if count <= rows {
            return None;
        }
        let track = rows as f32 * ROW;
        let length = (track * rows as f32 / count as f32).max(SCROLLBAR.1);
        let share = self.first as f32 / (count - rows) as f32;
        Some((LIST + share * (track - length), length))
    }

    /// Scroll so that the handle begins here. Returns whether to draw.
    fn move_handle(&mut self, top: f32) -> bool {
        let Some((_, length)) = self.handle() else {
            return false;
        };
        let last = self.count() - self.rows();
        let share = (top - LIST) / (self.rows() as f32 * ROW - length);
        self.show_from((share.clamp(0.0, 1.0) * last as f32).round() as usize)
    }

    fn show_from(&mut self, first: usize) -> bool {
        if first == self.first {
            return false;
        }
        self.first = first;
        self.selected = self.selected.clamp(first, first + self.rows() - 1);
        true
    }

    /// Whether the pointer holds the scroll bar, also outside the menu.
    pub fn is_scrolling(&self) -> bool {
        self.holding.is_some()
    }

    /// The button was released. Returns whether to draw.
    pub fn release(&mut self) -> bool {
        self.holding.take().is_some()
    }

    /// The pointer moved. Returns whether to draw.
    pub fn point(&mut self, x: i16, y: i16, apps: &Apps) -> bool {
        if let Some(held) = self.holding {
            return self.move_handle(f32::from(y) / self.scale - held);
        }
        let at = self.logical(x, y);
        let corner = self.corner();
        if let Some(leave) = &mut self.leave {
            return leave.point(at.0, at.1, corner);
        }
        self.over_strip = (FIELD..FIELD + categories::HEIGHT).contains(&at.1);
        let spot = self.spot(x, y, apps.pins.len());
        if spot == self.hover {
            return false;
        }
        self.hover = spot;
        if let Some(Spot::Row(row) | Spot::Pin(row)) = spot {
            self.selected = row;
        } else if let Some(Spot::Extra(extra)) = spot {
            let after = self.extras().position(|e| e == extra).unwrap_or(0);
            self.selected = self.matches.len() + after;
        }
        true
    }

    /// The application at a position.
    pub fn app_at(&self, x: i16, y: i16, apps: &Apps) -> Option<usize> {
        if self.leave.is_some() {
            return None;
        }
        match self.spot(x, y, apps.pins.len())? {
            Spot::Row(row) | Spot::Pin(row) => Some(self.matches[row]),
            Spot::Quick(quick) => Some(apps.pins[quick]),
            _ => None,
        }
    }

    fn reply(&mut self, reply: Reply) -> Option<Action> {
        match reply {
            Reply::Close => self.leave = None,
            Reply::Redraw => {}
            Reply::Do(action) => return Some(action),
            Reply::Nothing => return None,
        }
        Some(Action::Redraw)
    }

    /// Open the list for power or for the account.
    pub fn ask_to_leave(&mut self, group: Group) {
        self.leave = Some(Leave::new(group, self.abilities));
    }

    pub fn click(&mut self, x: i16, y: i16, apps: &Apps) -> Option<Action> {
        let spot = self.spot(x, y, apps.pins.len());
        let (at, corner) = (self.logical(x, y), self.corner());
        if let Some(leave) = &mut self.leave {
            // The buttons below stay in use: the same one closes.
            let other = match spot {
                Some(Spot::Leave(group)) => Some(group).filter(|g| *g != leave.group),
                _ => {
                    let reply = leave.click(at.0, at.1, corner);
                    return self.reply(reply);
                }
            };
            self.leave = other.map(|group| Leave::new(group, self.abilities));
            return Some(Action::Redraw);
        }
        match spot? {
            Spot::Category(spot) => {
                self.strip.click(spot);
                if matches!(spot, categories::Spot::Pill(_)) {
                    self.filter(&apps.list);
                }
                self.hover = None;
                Some(Action::Redraw)
            }
            Spot::Leave(group) => {
                self.leave = Some(Leave::new(group, self.abilities));
                self.hover = None;
                Some(Action::Redraw)
            }
            Spot::Extra(extra) => self.choose_extra(extra, &apps.list),
            Spot::Row(row) => Some(Action::Start(self.matches[row])),
            Spot::Pin(row) => Some(Action::TogglePin(self.matches[row])),
            Spot::Quick(quick) => Some(Action::Start(apps.pins[quick])),
            Spot::Scrollbar => {
                let (top, length) = self.handle()?;
                let at = f32::from(y) / self.scale;
                // Next to the handle, its middle jumps to the pointer.
                let held = Some(at - top).filter(|held| (0.0..length).contains(held));
                self.holding = Some(held.unwrap_or(length / 2.0));
                self.move_handle(at - held.unwrap_or(length / 2.0));
                Some(Action::Redraw)
            }
        }
    }

    fn choose_extra(&mut self, extra: Extra, apps: &[App]) -> Option<Action> {
        match extra {
            Extra::Everywhere => Some(Action::FindAll),
            Extra::AllCategories => {
                self.strip.show_all();
                self.filter(apps);
                Some(Action::Redraw)
            }
        }
    }

    pub fn scroll(&mut self, down: bool) -> Option<Action> {
        if self.leave.is_some() {
            return None;
        }
        if self.over_strip {
            self.hover = None;
            return self.strip.scroll(down).then_some(Action::Redraw);
        }
        let last = self.count().saturating_sub(self.rows());
        let first = if down {
            (self.first + 3).min(last)
        } else {
            self.first.saturating_sub(3)
        };
        self.hover = None;
        self.show_from(first).then_some(Action::Redraw)
    }

    pub fn key(&mut self, key: Key, apps: &[App]) -> Option<Action> {
        if let Some(leave) = &mut self.leave {
            let reply = leave.key(key);
            return self.reply(reply);
        }
        let last = self.count().saturating_sub(1);
        let page = self.rows();
        match key {
            Key::Up => self.selected = self.selected.checked_sub(1).unwrap_or(last),
            Key::Down if self.selected >= last => self.selected = 0,
            Key::Down => self.selected += 1,
            Key::PageUp => self.selected = self.selected.saturating_sub(page),
            Key::PageDown => self.selected = (self.selected + page).min(last),
            Key::Home => self.selected = 0,
            Key::End => self.selected = last,
            Key::Left | Key::Right | Key::Tab => {
                self.strip.step(key != Key::Left);
                self.filter(apps);
            }
            Key::Enter => {
                if let Some(app) = self.matches.get(self.selected) {
                    return Some(Action::Start(*app));
                }
                let extra = self.extra_at(self.selected)?;
                return self.choose_extra(extra, apps);
            }
            Key::Escape if self.query.is_empty() => return Some(Action::Close),
            Key::Escape => {
                self.query.clear();
                self.filter(apps);
            }
            Key::Backspace | Key::Character(_) => {
                if !self.query.typed(key, Held::default())? {
                    return None;
                }
                self.filter(apps);
            }
            Key::BackTab | Key::Delete | Key::Function(_) | Key::Command(_) | Key::Adjust(_) => {
                return None;
            }
        }
        // Keep the selection visible.
        self.first = self
            .first
            .clamp((self.selected + 1).saturating_sub(page), self.selected);
        Some(Action::Redraw)
    }

    /// Look again what matches the text.
    pub fn filter(&mut self, apps: &[App]) {
        let found = |category| -> Vec<usize> {
            let fits = |index: &usize| {
                let entry = &apps[*index].entry;
                entry.matches(self.query.as_str()) && categories::holds(category, entry)
            };
            (0..apps.len()).filter(fits).collect()
        };
        let category = self.strip.category();
        self.matches = found(category);
        self.elsewhere = match category {
            Some(_) if self.matches.is_empty() => found(None).len(),
            _ => 0,
        };
        self.selected = 0;
        self.first = 0;
        self.hover = None;
    }

    /// Draw the background, which stays while the menu is open.
    pub fn prepare(&mut self, look: &Look, backdrop: Option<&Backdrop>) {
        let size = (self.width, self.height);
        look.floating(&mut self.painter, size, RADIUS, look.sheet, backdrop);
        for line in [FIELD + categories::HEIGHT - 1.0, self.height - BAR] {
            self.painter.fill(1.0, line, size.0 - 2.0, 1.0, look.line);
        }
        self.painter.keep_as_base();
    }

    pub fn draw(&mut self, fonts: &mut Fonts, look: &Look, apps: &Apps) {
        self.painter.clear(0.0, 0.0, self.width, self.height);
        self.draw_field(fonts, look);
        let hover = match self.hover {
            Some(Spot::Category(spot)) => Some(spot),
            _ => None,
        };
        self.strip
            .draw(&mut self.painter, fonts, look, FIELD, hover);
        if self.matches.is_empty() {
            // Below the rows that lead elsewhere.
            let row = self.count() as f32;
            let (center, middle) = (self.width / 2.0, LIST + (row + 0.5) * ROW);
            let text = if self.strip.category().is_some() {
                "Brak takiej aplikacji w tej kategorii"
            } else {
                "Brak aplikacji o takiej nazwie"
            };
            self.painter
                .centered(fonts, text, center, middle, NORMAL, look.muted);
        }
        for row in self.first..self.count().min(self.first + self.rows()) {
            match self.extra_at(row) {
                Some(extra) => self.draw_extra(fonts, look, row, extra),
                None => self.draw_row(fonts, look, apps, row),
            }
        }
        if let Some((top, length)) = self.handle() {
            let active = self.holding.is_some() || self.hover == Some(Spot::Scrollbar);
            let color = if active { look.muted.into() } else { look.line };
            let left = self.width - SCROLLBAR.0 - 2.0;
            self.painter
                .rounded(left, top, SCROLLBAR.0, length, SCROLLBAR.0 / 2.0, color);
        }
        if self.leave.is_some() {
            // Down into the bar, which comes back below, to get straight corners.
            let (width, height) = (self.width, self.height - BAR + RADIUS);
            self.painter.rounded(0.0, 0.0, width, height, RADIUS, VEIL);
            let top = self.height - BAR;
            self.painter.clear(0.0, top, width, BAR);
        }
        self.draw_bar(fonts, look, apps);
        if let Some(leave) = &self.leave {
            let corner = self.corner();
            leave.draw(&mut self.painter, fonts, look, corner);
        }
        self.editing.draw(&mut self.painter, fonts, look);
    }

    fn draw_field(&mut self, fonts: &mut Fonts, look: &Look) {
        let middle = FIELD / 2.0 + 1.0;
        let painter = &mut self.painter;
        painter.icon(Icon::Search, 14.0, middle - 8.0, 16.0, look.muted);
        let (x, room) = (40.0, self.width - 56.0);
        let style = TextStyle::normal(14.0);
        if self.query.is_empty() {
            let hint = "Znajdź aplikacje";
            painter.text(fonts, hint, x + 4.0, middle, style, look.muted);
        }
        self.query
            .draw_as(painter, fonts, look, (x, middle), room, style);
    }

    fn draw_row(&mut self, fonts: &mut Fonts, look: &Look, apps: &Apps, row: usize) {
        let index = self.matches[row];
        let app = &apps.list[index];
        let top = LIST + (row - self.first) as f32 * ROW;
        let middle = top + ROW / 2.0;
        let width = self.width - 2.0 * PADDING;
        let pin_left = self.pin_left();
        let painter = &mut self.painter;
        let chosen = row == self.selected;
        if chosen {
            painter.rounded(PADDING, top, width, ROW, 8.0, look.highlight);
        }
        let (left, size) = (PADDING + 8.0, TILE);
        let tile = if chosen { look.line } else { look.highlight };
        painter.rounded(left, middle - size / 2.0, size, size, 8.0, tile);
        let center = left + size / 2.0;
        app.face()
            .draw(painter, fonts, (center, middle), 20.0, TEXT);
        let x = left + size + 12.0;
        let room = pin_left - x;
        let (name, comment) = (&app.entry.name, &app.entry.comment);
        if comment.is_empty() {
            painter.text_within(fonts, name, x, middle, NAME, TEXT, room);
        } else {
            painter.text_within(fonts, name, x, middle - 8.0, NAME, TEXT, room);
            painter.text_within(fonts, comment, x, middle + 9.0, COMMENT, look.muted, room);
        }
        let pinned = apps.pins.contains(&index);
        // Others only offer the pin while there is room.
        if pinned || apps.pins.len() < MAX_PINS {
            let x = self.pin_left() + 14.0;
            let hovered = self.hover == Some(Spot::Pin(row));
            let color = match (pinned, hovered) {
                (true, _) => look.accent,
                (_, true) => TEXT,
                _ => look.muted,
            };
            self.painter.icon(Icon::Pin, x, middle - 8.0, 16.0, color);
        }
    }

    fn draw_extra(&mut self, fonts: &mut Fonts, look: &Look, row: usize, extra: Extra) {
        let top = LIST + (row - self.first) as f32 * ROW;
        let middle = top + ROW / 2.0;
        let width = self.width - 2.0 * PADDING;
        let painter = &mut self.painter;
        if row == self.selected {
            painter.rounded(PADDING, top, width, ROW, 8.0, look.highlight);
        }
        // The text that was typed comes last, where it may be cut off.
        let (icon, text) = match extra {
            Extra::AllCategories => (
                Icon::Apps,
                format!("Pokaż w całej liście: {}", self.elsewhere),
            ),
            Extra::Everywhere => (
                Icon::Search,
                format!("Szukaj wszędzie: „{}”", self.query.as_str().trim()),
            ),
        };
        painter.icon(icon, PADDING + 18.0, middle - 8.0, 16.0, look.muted);
        let (x, room) = (PADDING + 56.0, width - 90.0);
        painter.text_within(fonts, &text, x, middle, NORMAL, TEXT, room);
        let x = self.width - PADDING - 24.0;
        painter.icon(Icon::Right, x, middle - 6.0, 12.0, look.muted);
    }

    fn draw_bar(&mut self, fonts: &mut Fonts, look: &Look, apps: &Apps) {
        let top = self.height - BAR + 1.0;
        let middle = top + BUTTON.1 / 2.0;
        for (n, pin) in apps.pins.iter().enumerate() {
            let app = &apps.list[*pin];
            let left = PADDING + n as f32 * BUTTON.0;
            if self.hover == Some(Spot::Quick(n)) {
                let (y, h) = (middle - 18.0, 36.0);
                self.painter
                    .rounded(left + 2.0, y, 36.0, h, 8.0, look.highlight);
            }
            let center = left + BUTTON.0 / 2.0;
            let at = (center, middle);
            app.face().draw(&mut self.painter, fonts, at, 15.0, TEXT);
        }
        let open = self.leave.as_ref().map(|leave| leave.group);
        for (group, icon) in [(Group::Account, Icon::Lock), (Group::Power, Icon::Power)] {
            let left = self.side(group);
            let ink = if open == Some(group) {
                Some(look.line)
            } else {
                (self.hover == Some(Spot::Leave(group))).then_some(look.highlight)
            };
            if let Some(ink) = ink {
                self.painter
                    .rounded(left + 4.0, middle - 18.0, 36.0, 36.0, 8.0, ink);
            }
            self.painter
                .icon(icon, left + 14.0, middle - 8.0, 16.0, TEXT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::tests::sample;
    use oneros_ui::{Button, Clip, Input, Outcome, Request};

    const NAMES: [(&str, &str); 14] = [
        ("Sieć", "WebBrowser"),
        ("Pliki", "FileManager"),
        ("a1", ""),
        ("a2", ""),
        ("a3", ""),
        ("a4", ""),
        ("a5", ""),
        ("a6", ""),
        ("a7", ""),
        ("a8", ""),
        ("a9", ""),
        ("b1", ""),
        ("b2", ""),
        ("b3", ""),
    ];

    fn menu(apps: &Apps) -> Menu {
        with_abilities(apps, Abilities::default())
    }

    fn with_abilities(apps: &Apps, abilities: Abilities) -> Menu {
        let space = (1000.0, 400.0);
        Menu::new(&mut Fonts::default(), 1.0, space, &apps.list, abilities).unwrap()
    }

    #[test]
    fn typing_filters_and_enter_starts() {
        let apps = sample(&NAMES);
        let mut menu = menu(&apps);
        for c in "siec".chars() {
            assert_eq!(
                menu.key(Key::Character(c), &apps.list),
                Some(Action::Redraw)
            );
        }
        assert_eq!(menu.matches.len(), 1);
        let index = menu.matches[0];
        assert_eq!(apps.list[index].entry.name, "Sieć");
        assert_eq!(menu.key(Key::Enter, &apps.list), Some(Action::Start(index)));
        // After the matches comes the search everywhere.
        menu.key(Key::Down, &apps.list);
        assert_eq!(menu.key(Key::Enter, &apps.list), Some(Action::FindAll));
        menu.key(Key::Character('x'), &apps.list);
        assert!(menu.matches.is_empty());
        assert_eq!(menu.key(Key::Enter, &apps.list), Some(Action::FindAll));
        let y = (LIST + ROW / 2.0) as i16;
        assert_eq!(menu.click(60, y, &apps), Some(Action::FindAll));
        assert_eq!(menu.app_at(60, y, &apps), None);
        for key in [Key::Up, Key::Down, Key::PageDown, Key::End, Key::PageUp] {
            menu.key(key, &apps.list);
        }
        // The first Escape clears the text, the second closes.
        assert_eq!(menu.key(Key::Escape, &apps.list), Some(Action::Redraw));
        assert_eq!(menu.matches.len(), NAMES.len());
        assert_eq!(menu.key(Key::Escape, &apps.list), Some(Action::Close));
    }

    #[test]
    fn the_selection_stays_visible_and_wraps_around() {
        let apps = sample(&NAMES);
        let mut menu = menu(&apps);
        let last = NAMES.len() - 1;
        let mut visible = |key: Key| {
            menu.key(key, &apps.list);
            let shown = menu.first..menu.first + menu.rows();
            assert!(shown.contains(&menu.selected), "{key:?} {shown:?}");
            menu.selected
        };
        assert_eq!(visible(Key::Up), last);
        assert_eq!(visible(Key::Down), 0);
        for expected in 1..=last {
            assert_eq!(visible(Key::Down), expected);
        }
        assert_eq!(visible(Key::Home), 0);
        assert!(visible(Key::PageDown) > 1);
        assert_eq!(visible(Key::End), last);
    }

    #[test]
    fn clicks_reach_rows_pins_and_quick_launch() {
        let mut apps = sample(&NAMES);
        apps.pins = vec![3];
        let mut menu = menu(&apps);
        let row = (LIST + ROW + 5.0) as i16;
        let bar = (menu.height - 20.0) as i16;
        assert_eq!(menu.click(100, row, &apps), Some(Action::Start(1)));
        let pin = (menu.width - PADDING - 10.0) as i16;
        assert_eq!(menu.click(pin, row, &apps), Some(Action::TogglePin(1)));
        assert_eq!(menu.click(20, bar, &apps), Some(Action::Start(3)));
        assert_eq!(menu.click(70, bar, &apps), None);
        for outside in [(-5, row), (100, -5), (100, 20), (2000, 2000)] {
            assert_eq!(menu.click(outside.0, outside.1, &apps), None);
        }
        assert_eq!(menu.scroll(false), None);
        assert_eq!(menu.scroll(true), Some(Action::Redraw));
        assert_eq!(menu.click(100, row, &apps), Some(Action::Start(4)));
    }

    #[test]
    fn categories_narrow_the_list_and_offer_a_way_back() {
        let apps = sample(&NAMES);
        let mut menu = menu(&apps);
        // Right goes to Internet, which has one application, the last by name.
        assert_eq!(menu.key(Key::Right, &apps.list), Some(Action::Redraw));
        assert_eq!(menu.matches, [NAMES.len() - 1]);
        menu.key(Key::Character('b'), &apps.list);
        assert!(menu.matches.is_empty() && menu.elsewhere == 3);
        assert_eq!(menu.extra_at(0), Some(Extra::AllCategories));
        assert_eq!(menu.extra_at(1), Some(Extra::Everywhere));
        assert_eq!(menu.key(Key::Enter, &apps.list), Some(Action::Redraw));
        assert_eq!((menu.matches.len(), menu.elsewhere), (3, 0));
        assert_eq!(menu.strip.category(), None);
        // By pointer: the second pill, and once more to leave it.
        menu.key(Key::Escape, &apps.list);
        let y = (FIELD + 20.0) as i16;
        let x = (0..400).find(|x| {
            let spot = menu.spot(*x, y, 0);
            spot == Some(Spot::Category(categories::Spot::Pill(1)))
        });
        for count in [1, NAMES.len()] {
            assert_eq!(menu.click(x.unwrap(), y, &apps), Some(Action::Redraw));
            assert_eq!(menu.matches.len(), count);
        }
    }

    #[test]
    fn logging_out_needs_a_question() {
        let apps = sample(&NAMES);
        let all = Abilities {
            power: true,
            log_out: true,
            lock: true,
            windows: 2,
        };
        let mut menu = with_abilities(&apps, all);
        let bar = (menu.height - 20.0) as i16;
        let button = |group, menu: &Menu| (menu.side(group) + 20.0) as i16;
        let (account, power) = (button(Group::Account, &menu), button(Group::Power, &menu));
        assert_eq!(menu.click(account, bar, &apps), Some(Action::Redraw));
        // Typing and the list wait meanwhile.
        assert_eq!(menu.key(Key::Character('a'), &apps.list), None);
        assert_eq!(menu.app_at(100, (LIST + 5.0) as i16, &apps), None);
        menu.key(Key::Up, &apps.list);
        assert_eq!(menu.key(Key::Enter, &apps.list), Some(Action::Redraw));
        assert_eq!(menu.key(Key::Enter, &apps.list), Some(Action::LogOut));
        // The other button changes the group, the same one closes.
        menu.click(power, bar, &apps);
        assert_eq!(menu.leave.as_ref().unwrap().group, Group::Power);
        menu.click(power, bar, &apps);
        assert!(menu.leave.is_none());
        menu.click(power, bar, &apps);
        assert_eq!(menu.click(20, 20, &apps), Some(Action::Redraw));
        assert!(menu.leave.is_none());
        menu.click(power, bar, &apps);
        assert_eq!(menu.key(Key::Escape, &apps.list), Some(Action::Redraw));
        assert_eq!(menu.key(Key::Escape, &apps.list), Some(Action::Close));
    }

    #[test]
    fn draws_in_little_space() {
        let apps = sample(&NAMES);
        let look = Look::new(&Default::default(), None);
        for (space, scale) in [((300.0, 100.0), 1.0), ((784.0, 480.0), 2.0)] {
            let mut fonts = Fonts::default();
            let abilities = Abilities::default();
            let menu = Menu::new(&mut fonts, scale, space, &apps.list, abilities);
            let mut menu = menu.unwrap();
            menu.prepare(&look, None);
            menu.leave = Some(Leave::new(Group::Account, abilities));
            menu.draw(&mut fonts, &look, &apps);
            assert!(menu.rows() >= 1);
            assert!(menu.picture().pixels().iter().all(|p| p.is_opaque()));
        }
    }

    #[test]
    fn the_text_has_a_menu() {
        let apps = sample(&NAMES);
        let mut menu = menu(&apps);
        let mut requests = Vec::new();
        for c in "kot".chars() {
            menu.key(Key::Character(c), &apps.list);
        }
        let press = |at| Input::Press {
            at,
            button: Button::Menu,
            twice: false,
            held: Held::default(),
        };
        assert_eq!(
            menu.edit(&press((60.0, 300.0)), &mut requests),
            Outcome::Ignored,
            "the applications have their own"
        );
        let mut key =
            |menu: &mut Menu, key| menu.edit(&Input::Key(key, Held::default()), &mut requests);
        assert_eq!(key(&mut menu, Key::Command('a')), Outcome::Redraw);
        assert_eq!(key(&mut menu, Key::Command('x')), Outcome::Edited);
        assert_eq!(menu.query(), "");
        assert_eq!(
            menu.edit(&press((60.0, 20.0)), &mut requests),
            Outcome::Redraw
        );
        assert!(menu.editing.is_open());
        let escape = Input::Key(Key::Escape, Held::default());
        menu.edit(&escape, &mut requests);
        assert!(!menu.editing.is_open());
        let cut = Request::Copy(Clip::Text("kot".to_owned()));
        assert_eq!(requests, [cut]);
    }

    #[test]
    fn the_scroll_bar_can_be_dragged() {
        let apps = sample(&NAMES);
        let mut menu = menu(&apps);
        let (top, length) = menu.handle().unwrap();
        assert_eq!(top, LIST);
        let x = (menu.width - 3.0) as i16;
        let y = (top + length / 2.0) as i16;
        assert_eq!(menu.click(x, y, &apps), Some(Action::Redraw));
        assert!(menu.is_scrolling() && menu.first == 0);
        // Down to the end, and beyond it.
        assert!(menu.point(x, 2000, &apps));
        assert_eq!(menu.first, NAMES.len() - menu.rows());
        let (top, length) = menu.handle().unwrap();
        assert!((top + length - (menu.height - BAR - PADDING)).abs() < 0.1);
        assert!(menu.point(-500, -500, &apps) && menu.first == 0);
        assert!(menu.release() && !menu.is_scrolling());
        // A click beside the handle goes there.
        menu.click(x, (menu.height - BAR - PADDING - 2.0) as i16, &apps);
        assert_eq!(menu.first, NAMES.len() - menu.rows());
        menu.release();
        // Without more to see there is no scroll bar.
        menu.key(Key::Character('b'), &apps.list);
        assert_eq!(menu.handle(), None);
        assert_eq!(menu.click(x, y, &apps), None);
    }
}
