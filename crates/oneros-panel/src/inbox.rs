//! The list of notifications: in the action center, and by itself above the bell
//! in the dock.

use chrono::{DateTime, Local};
use oneros_draw::{Fonts, Icon, NORMAL, Painter, Pixmap, STRONG, TextStyle};
use oneros_ui::Key;
use oneros_ui::look::{Look, Place, SOFT, TEXT};
use oneros_x11::Backdrop;

use crate::menu::Action;
use crate::notices::{Row, draw_tile};

const WIDTH: f32 = 352.0;
const PADDING: f32 = 14.0;
pub const RADIUS: f32 = 14.0;
/// Without anything to show.
const EMPTY: f32 = 104.0;
/// The line above the notifications, and each of them.
const HEADER: f32 = 38.0;
const ROW: f32 = 54.0;
/// Another line of a text.
const LINE: f32 = 17.0;
/// Below the last one.
const FOOT: f32 = 4.0;
/// Left of the text.
const BESIDE: f32 = 52.0;
pub const TEXT_WIDTH: f32 = WIDTH - 2.0 * PADDING - BESIDE - 40.0;
const SMALL: TextStyle = TextStyle::normal(12.0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// Throw all away, or one, or use it.
    Clear,
    Forget(u32),
    Notice(u32),
}

pub struct List {
    rows: Vec<Row>,
    /// How many there are at once.
    most: usize,
    /// The first of them on display, and the one with all of its text.
    first: usize,
    opened: Option<u32>,
}

/// `place` is always the room for the whole list, which may use less of it.
impl List {
    pub fn new(most: usize) -> Self {
        Self {
            rows: Vec::new(),
            most,
            first: 0,
            opened: None,
        }
    }

    /// Those on display, as many as there is room for.
    fn listed(&self, place: Place) -> Vec<(&Row, Place)> {
        let mut y = place.y + HEADER;
        let mut list = Vec::new();
        for row in self.rows.iter().skip(self.first).take(self.most) {
            let more = if self.opened == Some(row.id) {
                row.lines.len().saturating_sub(1)
            } else {
                0
            };
            let h = ROW + LINE * more as f32;
            if y + h + FOOT > place.y + place.h {
                break;
            }
            list.push((row, Place::new(place.x, y, place.w, h)));
            y += h;
        }
        list
    }

    /// What it uses, or `None` if there is nothing to show.
    pub fn height(&self, place: Place) -> Option<f32> {
        let list = self.listed(place);
        let (_, last) = list.last()?;
        Some(last.y + last.h + FOOT - place.y)
    }

    pub fn set(&mut self, rows: Vec<Row>, place: Place) {
        self.rows = rows;
        self.settle(place);
    }

    /// Scroll no further than to where the last one is in sight.
    fn settle(&mut self, place: Place) {
        let wanted = self.first.min(self.rows.len().saturating_sub(1));
        for first in 0..=wanted {
            self.first = first;
            if first + self.listed(place).len() >= self.rows.len() {
                break;
            }
        }
    }

    pub fn controls(&self, place: Place) -> Vec<(Spot, Place)> {
        let mut list = Vec::new();
        let rows = self.listed(place);
        if !rows.is_empty() {
            let (x, y) = (place.x + place.w - 78.0, place.y + 5.0);
            list.push((Spot::Clear, Place::new(x, y, 72.0, 28.0)));
        }
        for (row, place) in rows {
            let close = Place::new(place.x + place.w - 36.0, place.y + 26.0, 30.0, 24.0);
            list.push((Spot::Forget(row.id), close));
            list.push((Spot::Notice(row.id), place));
        }
        list
    }

    /// Returns what the shell has to do. Without that, one shows more of its text
    /// or less.
    pub fn click(&mut self, spot: Spot, place: Place) -> Option<Action> {
        let id = match spot {
            Spot::Clear => return Some(Action::ClearNotices),
            Spot::Forget(id) => return Some(Action::ForgetNotice(id)),
            Spot::Notice(id) => id,
        };
        if self.rows.iter().any(|row| row.id == id && row.opens) {
            return Some(Action::OpenNotice(id));
        }
        self.opened = (self.opened != Some(id)).then_some(id);
        self.settle(place);
        None
    }

    /// Returns whether it moved.
    pub fn scroll(&mut self, up: bool, place: Place) -> bool {
        if up {
            let before = self.first;
            self.first = before.saturating_sub(1);
            return before > 0;
        }
        let more = self.first + self.listed(place).len() < self.rows.len();
        self.first += usize::from(more);
        more
    }

    pub fn hint(&self, spot: Spot) -> String {
        match spot {
            Spot::Clear => "Usuń wszystkie powiadomienia".to_owned(),
            Spot::Forget(_) => "Usuń powiadomienie".to_owned(),
            Spot::Notice(id) => {
                let row = self.rows.iter().find(|row| row.id == id);
                row.map(|row| row.app.clone()).unwrap_or_default()
            }
        }
    }

    pub fn draw(
        &self,
        painter: &mut Painter,
        fonts: &mut Fonts,
        look: &Look,
        (now, scale): (&DateTime<Local>, f32),
        place: Place,
        current: Option<Spot>,
    ) {
        let list = self.listed(place);
        let Some(height) = self.height(place) else {
            return;
        };
        let top = place.y;
        painter.rounded(place.x, top, place.w, height, 10.0, look.highlight);
        let (x, middle) = (place.x + 12.0, top + 19.0);
        let count = self.rows.len();
        let title = if count > list.len() {
            format!("Powiadomienia ({count})")
        } else {
            "Powiadomienia".to_owned()
        };
        painter.text(fonts, &title, x, middle, STRONG, TEXT);
        let clear = place.x + place.w - 78.0;
        if current == Some(Spot::Clear) {
            painter.rounded(clear, top + 5.0, 72.0, 28.0, 7.0, look.line);
        }
        painter.centered(fonts, "Wyczyść", clear + 36.0, middle, SMALL, SOFT);
        for (row, Place { x, y, w, h }) in list {
            let forget = current == Some(Spot::Forget(row.id));
            let pointed = forget || current == Some(Spot::Notice(row.id));
            if pointed {
                painter.rounded(x + 4.0, y, w - 8.0, h, 8.0, look.line);
            }
            let picture = row.picture.as_ref();
            draw_tile(
                painter,
                look,
                picture,
                Icon::Info,
                (x + 10.0, y + 10.0),
                32.0,
            );
            let age = row.age(now);
            let used = fonts.width(&age, SMALL, scale);
            let end = x + w - 14.0;
            painter.text(fonts, &age, end - used, y + 16.0, SMALL, look.muted);
            let left = x + BESIDE;
            let room = end - used - 8.0 - left;
            painter.text_within(fonts, &row.title, left, y + 16.0, STRONG, TEXT, room);
            let all = self.opened == Some(row.id);
            let lines = if all { row.lines.len() } else { 1 };
            for (at, line) in row.lines.iter().take(lines).enumerate() {
                let middle = y + 36.0 + 17.0 * at as f32;
                // The first of several says that there is more.
                let line = if !all && row.lines.len() > 1 {
                    &format!("{line} …")
                } else {
                    line
                };
                painter.text_within(fonts, line, left, middle, NORMAL, SOFT, TEXT_WIDTH);
            }
            if pointed {
                let (x, y) = (x + w - 36.0, y + 26.0);
                let color = if forget { TEXT } else { look.muted };
                painter.icon(Icon::Close, x + 9.0, y + 6.0, 12.0, color);
            }
        }
    }
}

/// The list by itself.
pub struct Inbox {
    painter: Painter,
    scale: f32,
    /// The greatest height.
    room: f32,
    list: List,
    current: Option<Spot>,
}

impl Inbox {
    pub fn new(scale: f32, room: f32, rows: Vec<Row>) -> Option<Self> {
        let room = room.max(EMPTY);
        let mut list = List::new(8);
        list.set(rows, Self::place(room));
        let mut inbox = Self {
            painter: Painter::new(scale, (1, 1))?,
            scale,
            room,
            list,
            current: None,
        };
        inbox.fit()?;
        Some(inbox)
    }

    fn place(room: f32) -> Place {
        let inner = WIDTH - 2.0 * PADDING;
        Place::new(PADDING, PADDING, inner, room - 2.0 * PADDING)
    }

    fn height(&self) -> f32 {
        let list = self.list.height(Self::place(self.room));
        list.map_or(EMPTY, |height| height + 2.0 * PADDING)
    }

    fn fit(&mut self) -> Option<()> {
        let size = |v: f32| (v * self.scale).round() as u32;
        self.painter = Painter::new(self.scale, (size(WIDTH), size(self.height())))?;
        Some(())
    }

    pub fn picture(&self) -> &Pixmap {
        self.painter.pixmap()
    }

    fn settle(&mut self, before: f32) -> Option<Action> {
        if self.height() == before {
            return Some(Action::Redraw);
        }
        self.fit()?;
        Some(Action::Resize)
    }

    pub fn set_notices(&mut self, rows: Vec<Row>) -> Option<Action> {
        let before = self.height();
        self.list.set(rows, Self::place(self.room));
        self.settle(before)
    }

    fn controls(&self) -> Vec<(Spot, Place)> {
        self.list.controls(Self::place(self.room))
    }

    fn at(&self, x: i16, y: i16) -> Option<Spot> {
        let (x, y) = (f32::from(x) / self.scale, f32::from(y) / self.scale);
        let mut controls = self.controls().into_iter();
        controls.find(|(_, place)| place.has(x, y)).map(|c| c.0)
    }

    pub fn point(&mut self, x: i16, y: i16) -> bool {
        let current = self.at(x, y);
        std::mem::replace(&mut self.current, current) != current
    }

    fn activate(&mut self, spot: Spot) -> Option<Action> {
        let before = self.height();
        let action = self.list.click(spot, Self::place(self.room));
        action.or_else(|| self.settle(before))
    }

    pub fn click(&mut self, x: i16, y: i16) -> Option<Action> {
        self.at(x, y).and_then(|spot| self.activate(spot))
    }

    pub fn scroll(&mut self, up: bool) -> Option<Action> {
        let before = self.height();
        let moved = self.list.scroll(up, Self::place(self.room));
        self.current = None;
        moved.then(|| self.settle(before))?
    }

    pub fn key(&mut self, key: Key) -> Option<Action> {
        if key == Key::Escape {
            return Some(Action::Close);
        }
        let list = self.controls();
        let last = list.len().checked_sub(1)?;
        let at = list
            .iter()
            .position(|(spot, _)| Some(*spot) == self.current);
        let next = match (key, at) {
            (Key::Enter | Key::Character(' '), _) => return self.activate(self.current?),
            (Key::Delete, _) => match self.current? {
                Spot::Notice(id) => return Some(Action::ForgetNotice(id)),
                _ => return None,
            },
            (Key::PageUp | Key::PageDown, _) => return self.scroll(key == Key::PageUp),
            (Key::Tab | Key::Down | Key::Right, Some(at)) if at < last => at + 1,
            // The rest is above or below.
            (Key::Down, Some(_)) => return self.scroll(false),
            (Key::Tab | Key::Down | Key::Right | Key::Home, _) => 0,
            (Key::Up | Key::Left, Some(at)) if at > 0 => at - 1,
            (Key::Up, Some(_)) => return self.scroll(true),
            (Key::Up | Key::Left | Key::End, _) => last,
            _ => return None,
        };
        self.current = Some(list[next].0);
        Some(Action::Redraw)
    }

    pub fn prepare(&mut self, look: &Look, backdrop: Option<&Backdrop>) {
        let size = (WIDTH, self.height());
        look.floating(&mut self.painter, size, RADIUS, look.sheet, backdrop);
        self.painter.keep_as_base();
    }

    pub fn draw(&mut self, fonts: &mut Fonts, look: &Look, now: &DateTime<Local>) {
        let place = Self::place(self.room);
        let painter = &mut self.painter;
        painter.clear(0.0, 0.0, 1e6, 1e6);
        if self.list.rows.is_empty() {
            let middle = WIDTH / 2.0;
            painter.icon(Icon::Bell, middle - 12.0, 24.0, 24.0, look.muted);
            painter.centered(fonts, "Brak powiadomień", middle, 70.0, NORMAL, SOFT);
        }
        let when = (now, self.scale);
        self.list
            .draw(painter, fonts, look, when, place, self.current);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use oneros_core::appearance::Appearance;

    pub fn row(id: u32) -> Row {
        Row {
            id,
            title: format!("Wiadomość {id}"),
            app: "poczta".to_owned(),
            lines: vec!["Pierwszy wiersz".to_owned(), "drugi".to_owned()],
            when: Local::now(),
            picture: None,
            opens: id == 1,
        }
    }

    #[test]
    fn the_wheel_goes_through_all_of_them() {
        let place = Place::new(14.0, 100.0, 324.0, 400.0);
        let mut list = List::new(4);
        assert_eq!(list.height(place), None);
        list.set((1..=9).map(row).collect(), place);
        assert_eq!(list.height(place), Some(HEADER + 4.0 * ROW + FOOT));
        for _ in 0..5 {
            assert!(list.scroll(false, place));
        }
        assert!(!list.scroll(false, place), "and no further");
        assert_eq!(list.listed(place).last().unwrap().0.id, 9);
        list.set((1..=2).map(row).collect(), place);
        assert_eq!((list.first, list.listed(place).len()), (0, 2));
        assert_eq!(
            list.click(Spot::Notice(1), place),
            Some(Action::OpenNotice(1))
        );
        assert_eq!(list.click(Spot::Notice(2), place), None);
        assert_eq!(list.height(place), Some(HEADER + 2.0 * ROW + LINE + FOOT));
    }

    #[test]
    fn the_list_by_itself_fits_and_takes_keys() {
        let look = Look::new(&Appearance::default(), None);
        for count in [0, 1, 5, 40] {
            for room in [50.0, 300.0, 700.0] {
                let rows = (1..=count).map(row).collect();
                let mut inbox = Inbox::new(1.5, room, rows).unwrap();
                inbox.prepare(&look, None);
                inbox.draw(&mut Fonts::default(), &look, &Local::now());
                assert!(inbox.height() <= room.max(EMPTY), "{count} in {room}");
            }
        }
        let mut inbox = Inbox::new(1.0, 700.0, (1..=3).map(row).collect()).unwrap();
        assert_eq!(inbox.key(Key::Enter), None);
        inbox.key(Key::Down);
        assert_eq!(inbox.key(Key::Enter), Some(Action::ClearNotices));
        inbox.key(Key::Down);
        inbox.key(Key::Down);
        assert_eq!(inbox.key(Key::Delete), Some(Action::ForgetNotice(1)));
        assert_eq!(inbox.set_notices(Vec::new()), Some(Action::Resize));
        assert_eq!(inbox.key(Key::Down), None);
        assert_eq!(inbox.key(Key::Escape), Some(Action::Close));
    }
}
