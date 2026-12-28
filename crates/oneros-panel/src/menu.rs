//! The start menu: filter, applications, quick launch and log out.

use oneros_draw::{Fonts, Icon, NORMAL, Painter, Pixmap, STRONG, TextStyle};
use oneros_x11::Backdrop;

use crate::apps::{App, Apps, MAX_PINS};
use crate::files::Kind;
use crate::look::{Look, SOFT, TEXT};
use crate::system::Power;

const PADDING: f32 = 12.0;
const FIELD: f32 = 40.0;
const LIST: f32 = PADDING + FIELD + 8.0;
const ROW: f32 = 44.0;
const BAR: f32 = 56.0;
const BUTTON: (f32, f32) = (40.0, 44.0);
pub const RADIUS: f32 = 12.0;
/// Width of the scroll bar, and the least length of its handle.
const SCROLLBAR: (f32, f32) = (4.0, 28.0);
const MAX_QUERY: usize = 100;
const SMALL_TEXT: TextStyle = TextStyle::normal(11.0);

/// What a click or a key asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Close,
    Start(usize),
    TogglePin(usize),
    Create(Kind),
    Personalize,
    /// Put a link to the application on the desktop.
    AddToDesktop(usize),
    /// Open an icon of the desktop, allow it to start its program, remove it.
    OpenIcon(usize),
    TrustIcon(usize),
    RemoveIcon(usize),
    /// Pin to the dock, or take away.
    ToggleDocked(usize),
    /// Close every window of the application that this window belongs to.
    CloseAll(u32),
    /// For the overview of windows.
    ShowWindow(u32),
    CloseWindow(u32),
    GoToWorkspace(u32),
    /// Take over what was chosen in Personalization.
    ApplyLook,
    LogOut,
    Redraw,
    /// The text in Finder changed.
    Find,
    /// Look for the text of the start menu everywhere.
    FindAll,
    /// Open what is selected in Finder.
    OpenFound,
    OpenQuick,
    SetVolume,
    SetMuted,
    SetWifi,
    Screenshot,
    Power(Power),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Tab,
    PageUp,
    PageDown,
    Home,
    End,
    Enter,
    Escape,
    Backspace,
    Character(char),
}

/// What is below the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    /// Position in the list of matches.
    Row(usize),
    /// The row after them, which looks for the text everywhere.
    Everywhere,
    Pin(usize),
    Quick(usize),
    Scrollbar,
    LogOut,
    Confirm,
    Cancel,
}

pub struct Menu {
    painter: Painter,
    scale: f32,
    width: f32,
    height: f32,
    query: String,
    /// Indices of the applications that match.
    matches: Vec<usize>,
    selected: usize,
    /// First visible position.
    first: usize,
    hover: Option<Spot>,
    /// Where the pointer holds the handle of the scroll bar, from its top.
    holding: Option<f32>,
    can_log_out: bool,
    confirming: bool,
}

impl Menu {
    /// `available` is the logical space for the menu.
    pub fn new(scale: f32, available: (f32, f32), apps: &[App], can_log_out: bool) -> Option<Self> {
        let width = available.0.min(380.0);
        // Only whole rows.
        let space = available.1.min(560.0) - LIST - BAR;
        let height = LIST + (space / ROW).floor().max(1.0) * ROW + BAR;
        let size = |v: f32| (v * scale).round().max(0.0) as u32;
        Some(Self {
            painter: Painter::new(scale, (size(width), size(height)))?,
            scale,
            width,
            height,
            query: String::new(),
            matches: (0..apps.len()).collect(),
            selected: 0,
            first: 0,
            hover: None,
            holding: None,
            can_log_out,
            confirming: false,
        })
    }

    pub fn picture(&self) -> &Pixmap {
        self.painter.pixmap()
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    /// Rows in all: the matches, and one to look everywhere for a text.
    fn count(&self) -> usize {
        self.matches.len() + usize::from(!self.query.trim().is_empty())
    }

    fn rows(&self) -> usize {
        ((self.height - LIST - BAR) / ROW).round() as usize
    }

    /// The buttons of the question before logging out, from left to right.
    fn answers(&self) -> [(Spot, f32, &'static str); 2] {
        let right = self.width - PADDING;
        [
            (Spot::Cancel, right - 184.0, "Anuluj"),
            (Spot::Confirm, right - 88.0, "Wyloguj"),
        ]
    }

    fn spot(&self, x: i16, y: i16, pins: usize) -> Option<Spot> {
        let (x, y) = (f32::from(x) / self.scale, f32::from(y) / self.scale);
        if x >= self.width - PADDING
            && (LIST..self.height - BAR).contains(&y)
            && self.handle().is_some()
        {
            return Some(Spot::Scrollbar);
        }
        if !(PADDING..self.width - PADDING).contains(&x) {
            return None;
        }
        if (LIST..self.height - BAR).contains(&y) {
            let row = self.first + ((y - LIST) / ROW) as usize;
            if row == self.matches.len() && row < self.count() {
                return Some(Spot::Everywhere);
            }
            return (row < self.matches.len()).then_some(if x >= self.pin_left() {
                Spot::Pin(row)
            } else {
                Spot::Row(row)
            });
        }
        let top = self.bar_top();
        if !(top..top + BUTTON.1).contains(&y) {
            return None;
        }
        if self.confirming {
            return self
                .answers()
                .into_iter()
                .find(|(_, left, _)| (*left..left + 88.0).contains(&x))
                .map(|(spot, ..)| spot);
        }
        if self.can_log_out && x >= self.width - PADDING - BUTTON.0 {
            return Some(Spot::LogOut);
        }
        let quick = ((x - PADDING) / BUTTON.0) as usize;
        (quick < pins).then_some(Spot::Quick(quick))
    }

    fn pin_left(&self) -> f32 {
        self.width - PADDING - 36.0
    }

    fn bar_top(&self) -> f32 {
        self.height - BAR + (BAR - BUTTON.1) / 2.0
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
        let spot = self.spot(x, y, apps.pins.len());
        if spot == self.hover {
            return false;
        }
        self.hover = spot;
        if let Some(Spot::Row(row) | Spot::Pin(row)) = spot {
            self.selected = row;
        } else if spot == Some(Spot::Everywhere) {
            self.selected = self.matches.len();
        }
        true
    }

    /// The application at a position.
    pub fn app_at(&self, x: i16, y: i16, apps: &Apps) -> Option<usize> {
        match self.spot(x, y, apps.pins.len())? {
            Spot::Row(row) | Spot::Pin(row) => Some(self.matches[row]),
            Spot::Quick(quick) => Some(apps.pins[quick]),
            _ => None,
        }
    }

    pub fn click(&mut self, x: i16, y: i16, apps: &Apps) -> Option<Action> {
        match self.spot(x, y, apps.pins.len())? {
            Spot::Row(row) => Some(Action::Start(self.matches[row])),
            Spot::Everywhere => Some(Action::FindAll),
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
            Spot::Confirm => Some(Action::LogOut),
            spot @ (Spot::LogOut | Spot::Cancel) => {
                self.confirming = spot == Spot::LogOut;
                self.hover = None;
                Some(Action::Redraw)
            }
        }
    }

    pub fn scroll(&mut self, down: bool) -> Option<Action> {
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
        if self.confirming {
            return match key {
                Key::Enter => Some(Action::LogOut),
                Key::Escape => {
                    self.confirming = false;
                    Some(Action::Redraw)
                }
                _ => None,
            };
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
            Key::Left | Key::Right | Key::Tab => return None,
            Key::Enter => {
                let everywhere = (self.selected < self.count()).then_some(Action::FindAll);
                let app = self.matches.get(self.selected);
                return app.map(|i| Action::Start(*i)).or(everywhere);
            }
            Key::Escape if self.query.is_empty() => return Some(Action::Close),
            Key::Escape => {
                self.query.clear();
                self.filter(apps);
            }
            Key::Backspace => {
                self.query.pop()?;
                self.filter(apps);
            }
            Key::Character(c) => {
                if c.is_control() || self.query.chars().count() >= MAX_QUERY {
                    return None;
                }
                self.query.push(c);
                self.filter(apps);
            }
        }
        // Keep the selection visible.
        self.first = self
            .first
            .clamp((self.selected + 1).saturating_sub(page), self.selected);
        Some(Action::Redraw)
    }

    fn filter(&mut self, apps: &[App]) {
        self.matches = (0..apps.len())
            .filter(|index| apps[*index].entry.matches(&self.query))
            .collect();
        self.selected = 0;
        self.first = 0;
        self.hover = None;
    }

    /// Draw the background, which stays while the menu is open.
    pub fn prepare(&mut self, look: &Look, backdrop: Option<&Backdrop>) {
        let size = (self.width, self.height);
        look.floating(&mut self.painter, size, RADIUS, look.sheet, backdrop);
        let line = self.height - BAR;
        self.painter.fill(1.0, line, size.0 - 2.0, 1.0, look.line);
        self.painter.keep_as_base();
    }

    pub fn draw(&mut self, fonts: &mut Fonts, look: &Look, apps: &Apps) {
        self.painter.clear(0.0, 0.0, self.width, self.height);
        self.draw_field(fonts, look);
        if self.matches.is_empty() {
            // Below the row that looks everywhere.
            let row = self.count() as f32;
            let (center, middle) = (self.width / 2.0, LIST + (row + 0.5) * ROW);
            let text = "Brak aplikacji o takiej nazwie";
            self.painter
                .centered(fonts, text, center, middle, NORMAL, look.muted);
        }
        for row in self.first..self.matches.len().min(self.first + self.rows()) {
            self.draw_row(fonts, look, apps, row);
        }
        let last = self.matches.len();
        if (self.first..self.first + self.rows()).contains(&last) && self.count() > last {
            self.draw_everywhere(fonts, look);
        }
        if let Some((top, length)) = self.handle() {
            let active = self.holding.is_some() || self.hover == Some(Spot::Scrollbar);
            let color = if active { look.muted.into() } else { look.line };
            let left = self.width - (PADDING + SCROLLBAR.0) / 2.0;
            self.painter
                .rounded(left, top, SCROLLBAR.0, length, SCROLLBAR.0 / 2.0, color);
        }
        self.draw_bar(fonts, look, apps);
    }

    fn draw_field(&mut self, fonts: &mut Fonts, look: &Look) {
        let width = self.width - 2.0 * PADDING;
        let middle = PADDING + FIELD / 2.0;
        let painter = &mut self.painter;
        painter.rounded(PADDING, PADDING, width, FIELD, 8.0, look.field);
        painter.outline(PADDING, PADDING, width, FIELD, 8.0, look.accent);
        painter.icon(Icon::Search, PADDING + 12.0, middle - 8.0, 16.0, look.muted);
        let (x, room) = (PADDING + 38.0, width - 52.0);
        if self.query.is_empty() {
            painter.text(
                fonts,
                "Znajdź aplikacje",
                x + 4.0,
                middle,
                NORMAL,
                look.muted,
            );
            painter.fill(x, middle - 9.0, 1.0, 18.0, TEXT);
        } else {
            let used = painter.text_within(fonts, &self.query, x, middle, NORMAL, TEXT, room);
            painter.fill(x + used + 1.0, middle - 9.0, 1.0, 18.0, TEXT);
        }
    }

    fn draw_row(&mut self, fonts: &mut Fonts, look: &Look, apps: &Apps, row: usize) {
        let index = self.matches[row];
        let app = &apps.list[index];
        let top = LIST + (row - self.first) as f32 * ROW;
        let middle = top + ROW / 2.0;
        let width = self.width - 2.0 * PADDING;
        let painter = &mut self.painter;
        if row == self.selected {
            painter.rounded(PADDING, top, width, ROW, 8.0, look.highlight);
        }
        let center = PADDING + 22.0;
        if let Some(icon) = app.icon {
            painter.icon(icon, center - 10.0, middle - 10.0, 20.0, SOFT);
        } else {
            let letter = app.entry.name.chars().next().unwrap_or('?').to_uppercase();
            let letter = letter.to_string();
            painter.centered(
                fonts,
                &letter,
                center,
                middle,
                TextStyle::strong(17.0),
                SOFT,
            );
        }
        let x = PADDING + 44.0;
        let room = self.width - PADDING - 40.0 - x;
        let name = &app.entry.name;
        if app.entry.comment.is_empty() {
            painter.text_within(fonts, name, x, middle, NORMAL, TEXT, room);
        } else {
            let comment = &app.entry.comment;
            painter.text_within(fonts, name, x, middle - 8.0, NORMAL, TEXT, room);
            painter.text_within(
                fonts,
                comment,
                x,
                middle + 9.0,
                SMALL_TEXT,
                look.muted,
                room,
            );
        }
        let pinned = apps.pins.contains(&index);
        // An unpinned application only offers the pin while there is room.
        if pinned || (row == self.selected && apps.pins.len() < MAX_PINS) {
            let x = self.width - PADDING - 26.0;
            let hovered = self.hover == Some(Spot::Pin(row));
            let color = match (pinned, hovered) {
                (true, _) => look.accent,
                (_, true) => TEXT,
                _ => look.muted,
            };
            self.painter.icon(Icon::Pin, x, middle - 8.0, 16.0, color);
        }
    }

    fn draw_everywhere(&mut self, fonts: &mut Fonts, look: &Look) {
        let row = self.matches.len();
        let top = LIST + (row - self.first) as f32 * ROW;
        let middle = top + ROW / 2.0;
        let width = self.width - 2.0 * PADDING;
        let painter = &mut self.painter;
        if row == self.selected {
            painter.rounded(PADDING, top, width, ROW, 8.0, look.highlight);
        }
        painter.icon(Icon::Search, PADDING + 14.0, middle - 8.0, 16.0, look.muted);
        // The text comes last, where it may be cut off.
        let text = format!("Szukaj wszędzie: „{}”", self.query.trim());
        let (x, room) = (PADDING + 44.0, width - 52.0);
        painter.text_within(fonts, &text, x, middle, NORMAL, TEXT, room);
    }

    fn draw_bar(&mut self, fonts: &mut Fonts, look: &Look, apps: &Apps) {
        let top = self.bar_top();
        let middle = top + BUTTON.1 / 2.0;
        if self.confirming {
            let question = "Wylogować się?";
            self.painter
                .text(fonts, question, PADDING + 4.0, middle, STRONG, TEXT);
            for (spot, left, label) in self.answers() {
                let (color, text) = if spot == Spot::Confirm {
                    (look.accent.into(), look.accent.foreground())
                } else {
                    (look.highlight, TEXT)
                };
                self.painter
                    .rounded(left, middle - 17.0, 88.0, 34.0, 8.0, color);
                self.painter
                    .centered(fonts, label, left + 44.0, middle, STRONG, text);
                if self.hover == Some(spot) {
                    self.painter
                        .outline(left, middle - 17.0, 88.0, 34.0, 8.0, TEXT);
                }
            }
            return;
        }
        let quick = apps.pins.iter().enumerate().map(|(n, pin)| {
            let app = &apps.list[*pin];
            let left = PADDING + n as f32 * BUTTON.0;
            (
                Spot::Quick(n),
                left,
                app.icon,
                app.entry.name.chars().next(),
            )
        });
        let right = self.width - PADDING - BUTTON.0;
        let log_out = self
            .can_log_out
            .then_some((Spot::LogOut, right, Some(Icon::LogOut), None));
        for (spot, left, icon, letter) in quick.chain(log_out) {
            if self.hover == Some(spot) {
                self.painter
                    .rounded(left, top, BUTTON.0, BUTTON.1, 8.0, look.highlight);
            }
            let center = left + BUTTON.0 / 2.0;
            if let Some(icon) = icon {
                self.painter
                    .icon(icon, center - 7.5, middle - 7.5, 15.0, TEXT);
            } else {
                let letter = letter.unwrap_or('?').to_uppercase().to_string();
                self.painter
                    .centered(fonts, &letter, center, middle, STRONG, TEXT);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::tests::sample;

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
        Menu::new(1.0, (1000.0, 400.0), &apps.list, true).unwrap()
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
        let bar = (menu.bar_top() + 5.0) as i16;
        assert_eq!(menu.click(100, row, &apps), Some(Action::Start(1)));
        let pin = (menu.width - PADDING - 10.0) as i16;
        assert_eq!(menu.click(pin, row, &apps), Some(Action::TogglePin(1)));
        assert_eq!(menu.click(20, bar, &apps), Some(Action::Start(3)));
        assert_eq!(menu.click(70, bar, &apps), None);
        for outside in [(-5, row), (100, -5), (2000, 2000)] {
            assert_eq!(menu.click(outside.0, outside.1, &apps), None);
        }
        assert_eq!(menu.scroll(false), None);
        assert_eq!(menu.scroll(true), Some(Action::Redraw));
        assert_eq!(menu.click(100, row, &apps), Some(Action::Start(4)));
    }

    #[test]
    fn logging_out_needs_a_second_click() {
        let apps = sample(&NAMES);
        let mut menu = menu(&apps);
        let bar = (menu.bar_top() + 20.0) as i16;
        let button = (menu.width - PADDING - 10.0) as i16;
        assert_eq!(menu.click(button, bar, &apps), Some(Action::Redraw));
        assert_eq!(menu.key(Key::Escape, &apps.list), Some(Action::Redraw));
        assert_eq!(menu.click(button, bar, &apps), Some(Action::Redraw));
        assert_eq!(menu.click(button, bar, &apps), Some(Action::LogOut));
        // Without a session to end there is no button.
        menu.can_log_out = false;
        menu.confirming = false;
        assert_eq!(menu.click(button, bar, &apps), None);
    }

    #[test]
    fn draws_in_little_space() {
        let apps = sample(&NAMES);
        let look = Look::new(&Default::default(), None);
        for (space, scale) in [((300.0, 100.0), 1.0), ((784.0, 480.0), 2.0)] {
            let mut menu = Menu::new(scale, space, &apps.list, true).unwrap();
            menu.prepare(&look, None);
            menu.draw(&mut Fonts::default(), &look, &apps);
            assert!(menu.rows() >= 1);
            assert!(menu.picture().pixels().iter().all(|p| p.is_opaque()));
        }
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
        assert!((top + length - (menu.height - BAR)).abs() < 0.1);
        assert!(menu.point(-500, -500, &apps) && menu.first == 0);
        assert!(menu.release() && !menu.is_scrolling());
        // A click beside the handle goes there.
        menu.click(x, (menu.height - BAR - 2.0) as i16, &apps);
        assert_eq!(menu.first, NAMES.len() - menu.rows());
        menu.release();
        // Without more to see there is no scroll bar.
        menu.key(Key::Character('b'), &apps.list);
        assert_eq!(menu.handle(), None);
        assert_eq!(menu.click(x, y, &apps), None);
    }
}
