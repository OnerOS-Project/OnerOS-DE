//! Larger parts of applications: bars, fields, menus and questions.

use std::rc::Rc;

use oneros_core::color::Rgb;
use oneros_draw::{Fonts, Icon, NORMAL, Painter, Pixmap, TextStyle};

use crate::controls::{SMALL, Touch, WARNING, button};
use crate::look::{Look, Place, SOFT, TEXT};
use crate::{Held, Key, Text};

/// Behind the content of an application.
pub use crate::look::GROUND;
/// A field with one line. `icon` stands at its start.
pub fn field(
    painter: &mut Painter,
    fonts: &mut Fonts,
    look: &Look,
    place: Place,
    (icon, text, hint): (Icon, &Text, &str),
    active: bool,
) {
    let Place { x, y, w, h } = place;
    let middle = y + h / 2.0;
    painter.rounded(x, y, w, h, 8.0, look.well);
    let line = if active {
        look.accent.into()
    } else {
        look.line
    };
    painter.outline(x, y, w, h, 8.0, line);
    painter.icon(icon, x + 11.0, middle - 8.0, 16.0, look.muted);
    let (left, room) = (x + 36.0, (w - 48.0).max(1.0));
    if text.is_empty() {
        painter.text_within(fonts, hint, left + 3.0, middle, NORMAL, look.muted, room);
    }
    if active {
        text.draw(painter, fonts, look, (left, middle), room);
    } else if !text.is_empty() {
        painter.text_within(fonts, text.as_str(), left, middle, NORMAL, TEXT, room);
    }
}

/// How a button with an icon looks.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tool {
    pub enabled: bool,
    pub active: bool,
    pub touch: Touch,
}

pub fn tool(painter: &mut Painter, look: &Look, icon: Icon, place: Place, state: Tool) {
    let Place { x, y, w, h } = place;
    if state.active || (state.enabled && state.touch.hover) {
        painter.rounded(x, y, w, h, 8.0, look.raised);
    }
    if state.touch.focus {
        painter.outline(x, y, w, h, 8.0, look.accent);
    }
    let color = if state.enabled {
        TEXT
    } else {
        Rgb::new(0x5a, 0x61, 0x6e)
    };
    let (x, y) = (x + w / 2.0 - 9.0, y + h / 2.0 - 9.0);
    painter.icon(icon, x, y, 18.0, color);
}

/// One of the places in a side bar.
pub fn side_row(
    painter: &mut Painter,
    fonts: &mut Fonts,
    look: &Look,
    place: Place,
    (icon, text): (Icon, &str),
    chosen: bool,
    touch: Touch,
) {
    let Place { x, y, w, h } = place;
    let middle = y + h / 2.0;
    if chosen || touch.hover {
        painter.rounded(x, y, w, h, 8.0, look.raised);
    }
    if chosen {
        painter.rounded(x, middle - 8.0, 3.0, 16.0, 1.5, look.accent);
    }
    let color = if chosen { TEXT } else { SOFT };
    painter.icon(icon, x + 11.0, middle - 9.0, 18.0, color);
    painter.text_within(fonts, text, x + 41.0, middle, NORMAL, color, w - 49.0);
}

/// The part of something long that is seen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scroll {
    pub offset: f32,
    /// Where in the thumb the pointer holds it.
    held: Option<f32>,
}

impl Scroll {
    /// Returns whether anything moves.
    pub fn to(&mut self, offset: f32, seen: f32, total: f32) -> bool {
        let offset = offset.clamp(0.0, (total - seen).max(0.0)).round();
        std::mem::replace(&mut self.offset, offset) != offset
    }

    pub fn by(&mut self, step: f32, seen: f32, total: f32) -> bool {
        self.to(self.offset + step, seen, total)
    }

    /// Move just far enough to show a part.
    pub fn show(&mut self, (top, height): (f32, f32), seen: f32, total: f32) -> bool {
        let offset = self.offset.min(top).max(top + height - seen);
        self.to(offset, seen, total)
    }

    /// Position and length of the thumb in a track, if there is more to see.
    fn thumb(&self, track: Place, total: f32) -> Option<(f32, f32)> {
        if total <= track.h {
            return None;
        }
        let length = (track.h * track.h / total).max(28.0).min(track.h);
        let way = track.h - length;
        Some((track.y + way * self.offset / (total - track.h), length))
    }

    /// The button went down. Returns whether that was on the scroll bar.
    pub fn press(&mut self, (x, y): (f32, f32), track: Place, total: f32) -> bool {
        let Some((top, length)) = self.thumb(track, total) else {
            return false;
        };
        if !track.has(x, y) {
            return false;
        }
        let inside = (top..top + length).contains(&y);
        self.held = Some(if inside { y - top } else { length / 2.0 });
        self.drag(y, track, total);
        true
    }

    /// Follow the pointer while the thumb is held. Returns whether it is.
    pub fn drag(&mut self, y: f32, track: Place, total: f32) -> bool {
        let (Some(held), Some((_, length))) = (self.held, self.thumb(track, total)) else {
            return false;
        };
        let way = (track.h - length).max(1.0);
        let share = (y - held - track.y) / way;
        self.to(share * (total - track.h), track.h, total);
        true
    }

    pub fn release(&mut self) {
        self.held = None;
    }

    pub fn draw(&self, painter: &mut Painter, track: Place, total: f32) {
        if let Some((top, length)) = self.thumb(track, total) {
            let color = Rgb::new(0x4a, 0x4f, 0x5c);
            let x = track.x + (track.w - 6.0) / 2.0;
            painter.rounded(x, top, 6.0, length, 3.0, color);
        }
    }
}

/// A menu inside the window. `T` is what an entry does.
#[derive(Clone, Debug)]
pub struct Popup<T> {
    place: Place,
    items: Vec<(Icon, String, T)>,
    /// In place of the symbols, where there is one.
    pictures: Vec<Option<Rc<Pixmap>>>,
    /// The entry that is in use now.
    chosen: Option<usize>,
    /// Entries that cannot be used now.
    missing: Vec<bool>,
    current: Option<usize>,
}

const MENU_ROW: f32 = 34.0;

impl<T: Clone> Popup<T> {
    /// Open at a point, moved so that it fits into the window.
    pub fn new(at: (f32, f32), window: (f32, f32), items: Vec<(Icon, String, T)>) -> Self {
        let (w, h) = (224.0, 12.0 + items.len() as f32 * MENU_ROW);
        let x = at.0.min(window.0 - w - 6.0).max(6.0);
        let y = at.1.min(window.1 - h - 6.0).max(6.0);
        Self {
            place: Place::new(x, y, w, h),
            items,
            pictures: Vec::new(),
            chosen: None,
            missing: Vec::new(),
            current: None,
        }
    }

    /// Show these pictures in place of the symbols, in the order of the entries.
    pub fn with_pictures(mut self, pictures: Vec<Option<Rc<Pixmap>>>) -> Self {
        self.pictures = pictures;
        self
    }

    /// Mark the entry that is in use now.
    pub fn with_chosen(mut self, at: usize) -> Self {
        self.chosen = Some(at);
        self
    }

    /// Which entries cannot be used now, in their order.
    pub fn with_missing(mut self, missing: Vec<bool>) -> Self {
        self.missing = missing;
        self
    }

    fn is_missing(&self, at: usize) -> bool {
        self.missing.get(at) == Some(&true)
    }

    /// The entry at a point. `None` outside.
    pub fn at(&self, x: f32, y: f32) -> Option<T> {
        self.index(x, y).map(|at| self.items[at].2.clone())
    }

    pub fn has(&self, x: f32, y: f32) -> bool {
        self.place.has(x, y)
    }

    fn index(&self, x: f32, y: f32) -> Option<usize> {
        let row = ((y - self.place.y - 6.0) / MENU_ROW).floor();
        let inside = self.place.has(x, y) && row >= 0.0;
        let row = Some(row as usize).filter(|row| inside && *row < self.items.len());
        row.filter(|row| !self.is_missing(*row))
    }

    pub fn point(&mut self, x: f32, y: f32) -> bool {
        let current = self.index(x, y);
        current.is_some() && std::mem::replace(&mut self.current, current) != current
    }

    /// Move with the keyboard, or choose with Enter.
    pub fn key(&mut self, key: Key) -> Option<T> {
        let usable = |at: &usize| !self.is_missing(*at);
        let list: Vec<usize> = (0..self.items.len()).filter(usable).collect();
        let last = list.len().checked_sub(1)?;
        let at = self
            .current
            .and_then(|at| list.iter().position(|i| *i == at));
        match key {
            Key::Down | Key::Tab => {
                self.current = Some(list[at.map_or(0, |at| (at + 1) % list.len())]);
            }
            Key::Up => {
                self.current = Some(list[at.map_or(last, |at| (at + last) % list.len())]);
            }
            Key::Enter => return self.current.map(|at| self.items[at].2.clone()),
            _ => {}
        }
        None
    }

    pub fn draw(&self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        let Place { x, y, w, h } = self.place;
        painter.rounded(x, y, w, h, 10.0, look.solid);
        painter.outline(x, y, w, h, 10.0, look.line);
        for (row, (icon, text, _)) in self.items.iter().enumerate() {
            let top = y + 6.0 + row as f32 * MENU_ROW;
            let middle = top + MENU_ROW / 2.0;
            let color = if self.is_missing(row) {
                look.muted
            } else {
                TEXT
            };
            if self.current == Some(row) {
                painter.rounded(x + 6.0, top, w - 12.0, MENU_ROW, 7.0, look.raised);
            }
            match self.pictures.get(row).and_then(Option::as_ref) {
                Some(picture) => {
                    painter.thumbnail(x + 14.0, middle - 11.0, 22.0, 22.0, 0.0, picture);
                }
                None => painter.icon(*icon, x + 17.0, middle - 8.0, 16.0, color),
            }
            let mut room = w - 57.0;
            if self.chosen == Some(row) {
                painter.icon(Icon::Check, x + w - 30.0, middle - 7.0, 14.0, look.accent);
                room -= 24.0;
            }
            painter.text_within(fonts, text, x + 45.0, middle, NORMAL, color, room);
        }
    }
}

/// A question over the window, with a field if something has to be typed.
#[derive(Clone, Debug)]
pub struct Question<T> {
    pub title: String,
    pub detail: String,
    pub text: Option<Text>,
    /// Why the answer was not accepted.
    pub problem: Option<String>,
    agree: &'static str,
    pub subject: T,
    yes: bool,
    hover: Option<bool>,
    alone: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    /// Still open. Draw it again.
    Open,
}

const QUESTION: f32 = 420.0;

impl<T> Question<T> {
    pub fn new(title: String, detail: String, agree: &'static str, subject: T) -> Self {
        Self {
            title,
            detail,
            text: None,
            problem: None,
            agree,
            subject,
            yes: false,
            hover: None,
            alone: false,
        }
    }

    /// Ask for a text. Enter then agrees at once.
    pub fn with_text(mut self, text: String) -> Self {
        self.text = Some(Text::new(text));
        self.ready()
    }

    /// Ask for the name of a file. Its ending is kept unless somebody wants to
    /// change it too, so it is not selected.
    pub fn with_name(self, name: String, is_folder: bool) -> Self {
        let ending = std::path::Path::new(&name).extension();
        let ending = ending.filter(|_| !is_folder).map_or(0, |e| e.len() + 1);
        let stem = name.len() - ending;
        let mut question = self.with_text(name);
        if let Some(text) = &mut question.text {
            text.select(stem);
        }
        question
    }

    /// It has a window of its own, with a background.
    pub fn alone(mut self) -> Self {
        self.alone = true;
        self
    }

    /// Enter agrees at once, for what can be taken back.
    pub fn ready(mut self) -> Self {
        self.yes = true;
        self
    }

    fn place(&self, window: (f32, f32)) -> Place {
        if self.alone {
            return Place::new(0.0, 0.0, window.0, window.1);
        }
        let h = if self.text.is_some() { 200.0 } else { 156.0 };
        let w = QUESTION.min(window.0 - 24.0);
        let (x, y) = ((window.0 - w) / 2.0, (window.1 - h) / 2.0);
        Place::new(x.round(), y.round(), w, h)
    }

    /// Of the field, if there is one.
    fn field(&self, window: (f32, f32)) -> Place {
        let Place { x, y, w, .. } = self.place(window);
        Place::new(x + 24.0, y + 82.0, w - 48.0, 40.0)
    }

    /// No on the left, yes on the right.
    fn buttons(&self, window: (f32, f32)) -> [(bool, Place); 2] {
        let Place { x, y, w, h } = self.place(window);
        let (wide, top) = ((w - 58.0) / 2.0, y + h - 62.0);
        [
            (false, Place::new(x + 24.0, top, wide, 40.0)),
            (true, Place::new(x + 34.0 + wide, top, wide, 40.0)),
        ]
    }

    fn at(&self, (x, y): (f32, f32), window: (f32, f32)) -> Option<bool> {
        let buttons = self.buttons(window);
        buttons.iter().find(|b| b.1.has(x, y)).map(|b| b.0)
    }

    /// The text at a place, if there is a field.
    pub fn field_at(&mut self, at: (f32, f32), window: (f32, f32)) -> Option<&mut Text> {
        let inside = self.field(window).has(at.0, at.1);
        self.text.as_mut().filter(|_| inside)
    }

    pub fn point(&mut self, at: (f32, f32), window: (f32, f32)) -> bool {
        if self.text.as_mut().is_some_and(|text| text.drag(at.0)) {
            return true;
        }
        let hover = self.at(at, window);
        std::mem::replace(&mut self.hover, hover) != hover
    }

    pub fn release(&mut self) {
        if let Some(text) = &mut self.text {
            text.release();
        }
    }

    /// `twice` and `extend` select in the field.
    pub fn press(
        &mut self,
        at: (f32, f32),
        window: (f32, f32),
        (twice, extend): (bool, bool),
    ) -> Answer {
        let inside = self.field(window).has(at.0, at.1);
        if let Some(text) = self.text.as_mut().filter(|_| inside) {
            text.press(at.0, twice, extend);
        }
        match self.at(at, window) {
            Some(true) => Answer::Yes,
            Some(false) => Answer::No,
            None => Answer::Open,
        }
    }

    pub fn key(&mut self, key: Key, held: Held) -> Answer {
        match key {
            Key::Escape => return Answer::No,
            Key::Enter if self.yes => return Answer::Yes,
            Key::Enter => return Answer::No,
            Key::Tab => self.yes = !self.yes,
            Key::Left | Key::Right | Key::BackTab if self.text.is_none() => self.yes = !self.yes,
            key => {
                if let Some(text) = &mut self.text
                    && text.key(key, held)
                {
                    self.problem = None;
                    self.yes = true;
                }
            }
        }
        Answer::Open
    }

    pub fn draw(&self, painter: &mut Painter, fonts: &mut Fonts, look: &Look, window: (f32, f32)) {
        let veil = oneros_draw::Ink {
            color: Rgb::new(0, 0, 0),
            alpha: 0.45,
        };
        let Place { x, y, w, h } = self.place(window);
        if !self.alone {
            painter.fill(0.0, 0.0, window.0, window.1, veil);
            painter.rounded(x, y, w, h, 14.0, look.solid);
            painter.outline(x, y, w, h, 14.0, look.line);
        }
        let (left, room) = (x + 24.0, w - 48.0);
        let title = TextStyle::strong(16.0);
        painter.text_within(fonts, &self.title, left, y + 32.0, title, TEXT, room);
        let (detail, color) = match &self.problem {
            Some(problem) => (problem, WARNING),
            None => (&self.detail, look.muted),
        };
        painter.text_within(fonts, detail, left, y + 60.0, SMALL, color, room);
        if let Some(text) = &self.text {
            let place = self.field(window);
            field(painter, fonts, look, place, (Icon::Editor, text, ""), true);
        }
        for (yes, place) in self.buttons(window) {
            let touch = Touch {
                hover: self.hover == Some(yes),
                focus: self.yes == yes,
            };
            let text = if yes { self.agree } else { "Anuluj" };
            button(painter, fonts, look, text, place, yes, touch);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrolling_stays_inside() {
        let mut scroll = Scroll::default();
        assert!(!scroll.by(-10.0, 100.0, 500.0));
        assert!(scroll.by(1000.0, 100.0, 500.0));
        assert_eq!(scroll.offset, 400.0);
        assert!(scroll.show((50.0, 30.0), 100.0, 500.0));
        assert_eq!(scroll.offset, 50.0);
        assert!(scroll.show((200.0, 30.0), 100.0, 500.0));
        assert_eq!(scroll.offset, 130.0);
        let track = Place::new(90.0, 0.0, 10.0, 100.0);
        assert!(scroll.press((95.0, 99.0), track, 500.0));
        assert!(scroll.drag(500.0, track, 500.0));
        assert_eq!(scroll.offset, 400.0);
        scroll.release();
        assert!(!scroll.drag(0.0, track, 500.0));
        assert!(!scroll.press((95.0, 5.0), track, 80.0), "nothing to scroll");
    }

    #[test]
    fn menus_fit_into_the_window() {
        let items = |count| vec![(Icon::Check, "x".to_owned(), 7); count];
        let mut menu = Popup::new((790.0, 590.0), (800.0, 600.0), items(3));
        assert_eq!(menu.at(700.0, 560.0), Some(7));
        assert_eq!(menu.at(10.0, 10.0), None);
        assert_eq!(menu.key(Key::Enter), None);
        menu.key(Key::Up);
        assert_eq!(menu.key(Key::Enter), Some(7));
    }

    #[test]
    fn enter_does_not_agree_to_a_warning() {
        let ask = || Question::new("?".to_owned(), String::new(), "Usuń", ());
        let mut question = ask();
        assert_eq!(question.key(Key::Enter, Held::default()), Answer::No);
        question.key(Key::Right, Held::default());
        assert_eq!(question.key(Key::Enter, Held::default()), Answer::Yes);
        let mut named = ask().with_text("a".to_owned());
        named.key(Key::Character('b'), Held::default());
        assert_eq!(named.text.as_ref().map(Text::as_str), Some("ab"));
        assert_eq!(named.key(Key::Enter, Held::default()), Answer::Yes);
        assert_eq!(named.key(Key::Escape, Held::default()), Answer::No);
    }
}
