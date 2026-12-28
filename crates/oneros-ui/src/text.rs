//! A line of text that is typed: with a cursor, and a selection for the keyboard
//! and the pointer.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use oneros_draw::{Fonts, Ink, NORMAL, Painter, TextStyle};

use crate::look::{Look, TEXT};
use crate::{Held, Key};

const LONGEST: usize = 1024;

/// Where the letters were drawn last, for the pointer.
#[derive(Clone, Debug, Default)]
struct Drawn {
    left: f32,
    /// From there to where the pointer is counted from.
    shift: f32,
    /// What is left out at the start, in pixels.
    hidden: f32,
    /// Places in the text and how far from its start they are.
    stops: Vec<(usize, f32)>,
}

/// What was typed into a field.
#[derive(Clone, Debug, Default)]
pub struct Text {
    text: String,
    cursor: usize,
    /// The other end of the selection.
    anchor: usize,
    /// The pointer is held down.
    dragging: bool,
    /// A copy that is drawn elsewhere tells this one too.
    drawn: Rc<RefCell<Drawn>>,
    /// How many letters it may have, or 0 for the usual limit.
    most: usize,
}

impl PartialEq for Text {
    /// Whether both look the same.
    fn eq(&self, other: &Self) -> bool {
        let state = |text: &Self| (text.cursor, text.anchor);
        self.text == other.text && state(self) == state(other)
    }
}

impl Eq for Text {}

impl Text {
    /// With the cursor at the end.
    pub fn new(text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            cursor: text.len(),
            anchor: text.len(),
            text,
            ..Self::default()
        }
    }

    /// Take at most this many letters.
    pub fn with_most(mut self, most: usize) -> Self {
        self.most = most;
        self
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn clear(&mut self) {
        *self = Self {
            most: self.most,
            ..Self::default()
        };
    }

    fn range(&self) -> Range<usize> {
        self.cursor.min(self.anchor)..self.cursor.max(self.anchor)
    }

    pub fn selected(&self) -> Option<&str> {
        Some(&self.text[self.range()]).filter(|text| !text.is_empty())
    }

    pub fn select_all(&mut self) {
        self.select(self.text.len());
    }

    /// Select the first bytes of the text.
    pub fn select(&mut self, end: usize) {
        self.anchor = 0;
        self.cursor = self.text.floor_char_boundary(end);
    }

    /// Put this in place of the selection. Lines after the first are left out.
    pub fn insert(&mut self, text: &str) {
        let range = self.range();
        let mut room = LONGEST.saturating_sub(self.text.len() - range.len());
        let kept = self.text.chars().count() - self.text[range.clone()].chars().count();
        let most = match self.most {
            0 => usize::MAX,
            most => most.saturating_sub(kept),
        };
        let letters = text.lines().next().unwrap_or_default().chars();
        let new: String = letters
            .filter(|letter| !letter.is_control())
            .take(most)
            .take_while(|letter| {
                let fits = letter.len_utf8() <= room;
                room = room.saturating_sub(letter.len_utf8());
                fits
            })
            .collect();
        self.text.replace_range(range.clone(), &new);
        self.cursor = range.start + new.len();
        self.anchor = self.cursor;
    }

    /// The next place in one direction, by letters or by words.
    fn next(&self, forward: bool, words: bool) -> usize {
        let letters: Box<dyn Iterator<Item = char>> = if forward {
            Box::new(self.text[self.cursor..].chars())
        } else {
            Box::new(self.text[..self.cursor].chars().rev())
        };
        let (mut passed, mut inside) = (0, false);
        for letter in letters {
            // Spaces and slashes, and then the word behind them.
            if inside && !letter.is_alphanumeric() {
                break;
            }
            inside |= letter.is_alphanumeric();
            passed += letter.len_utf8();
            if !words {
                break;
            }
        }
        if forward {
            self.cursor + passed
        } else {
            self.cursor - passed
        }
    }

    fn move_to(&mut self, at: usize, extend: bool) {
        self.cursor = at;
        if !extend {
            self.anchor = at;
        }
    }

    /// Returns whether the key belongs to a field.
    pub fn key(&mut self, key: Key, held: Held) -> bool {
        let range = self.range();
        let step = matches!(key, Key::Left | Key::Right) && !range.is_empty();
        match key {
            Key::Character(letter) if !letter.is_control() => {
                self.insert(letter.encode_utf8(&mut [0; 4]));
            }
            Key::Backspace | Key::Delete => {
                if range.is_empty() {
                    self.anchor = self.next(key == Key::Delete, held.control);
                }
                self.insert("");
            }
            // The first step only leaves the selection.
            Key::Left if step && !held.shift => self.move_to(range.start, false),
            Key::Right if step && !held.shift => self.move_to(range.end, false),
            Key::Left | Key::Right => {
                let at = self.next(key == Key::Right, held.control);
                self.move_to(at, held.shift);
            }
            Key::Home => self.move_to(0, held.shift),
            Key::End => self.move_to(self.text.len(), held.shift),
            Key::Command('a') => self.select_all(),
            // As in terminals and browsers.
            Key::Command('u') => self.clear(),
            _ => return false,
        }
        true
    }

    /// As [`Text::key`]. Returns whether the text is another one now, or `None`
    /// if the key does not belong to a field.
    pub fn typed(&mut self, key: Key, held: Held) -> Option<bool> {
        let before = self.text.clone();
        self.key(key, held).then(|| self.text != before)
    }

    /// It is drawn in another window than the one whose pointer it gets. This
    /// is how far the places there are from those here.
    pub fn shift(&self, by: f32) {
        self.drawn.borrow_mut().shift = by;
    }

    /// The place in the text that was drawn closest to the pointer.
    fn near(&self, x: f32) -> usize {
        let drawn = self.drawn.borrow();
        let x = x - drawn.left - drawn.shift + drawn.hidden;
        let distance = |stop: &(usize, f32)| (stop.1 - x).abs();
        let stops = drawn.stops.iter();
        let near = stops.min_by(|a, b| distance(a).total_cmp(&distance(b)));
        self.text.floor_char_boundary(near.map_or(0, |stop| stop.0))
    }

    /// A press on the field. The second of two selects everything.
    pub fn press(&mut self, x: f32, twice: bool, extend: bool) {
        if twice {
            return self.select_all();
        }
        self.dragging = true;
        self.move_to(self.near(x), extend);
    }

    /// The pointer moved. Returns whether to draw.
    pub fn drag(&mut self, x: f32) -> bool {
        self.dragging && {
            let at = self.near(x);
            std::mem::replace(&mut self.cursor, at) != at
        }
    }

    pub fn release(&mut self) {
        self.dragging = false;
    }

    /// Draw it with its cursor, which is always seen.
    pub fn draw(
        &self,
        painter: &mut Painter,
        fonts: &mut Fonts,
        look: &Look,
        at: (f32, f32),
        room: f32,
    ) {
        self.draw_as(painter, fonts, look, at, room, NORMAL);
    }

    pub fn draw_as(
        &self,
        painter: &mut Painter,
        fonts: &mut Fonts,
        look: &Look,
        (left, middle): (f32, f32),
        room: f32,
        style: TextStyle,
    ) {
        let mut drawn = self.drawn.borrow_mut();
        drawn.left = left;
        drawn.stops = fonts.stops(&self.text, style, painter.scale());
        let place = |at: usize| {
            let stop = drawn.stops.iter().find(|stop| stop.0 >= at);
            stop.or(drawn.stops.last()).map_or(0.0, |stop| stop.1)
        };
        let (cursor, end) = (place(self.cursor), place(self.text.len()));
        let most = (end - room).max(0.0);
        let hidden = drawn
            .hidden
            .clamp((cursor - room).max(0.0), cursor)
            .min(most);
        // Only whole letters, because nothing cuts them off.
        let shown = |stop: &&(usize, f32)| stop.1 >= hidden - 0.01;
        let first = drawn.stops.iter().find(shown).copied().unwrap_or_default();
        let until = |stop: &&(usize, f32)| stop.1 <= first.1 + room + 0.01;
        let last = drawn.stops.iter().rev().find(until).copied();
        let last = last.unwrap_or(first);
        let spot = |x: f32| left + x.clamp(first.1, last.1.max(first.1)) - first.1;
        let range = self.range();
        if !range.is_empty() {
            let (from, to) = (spot(place(range.start)), spot(place(range.end)));
            let ink = Ink {
                color: look.accent,
                alpha: 0.45,
            };
            painter.rounded(from, middle - 10.0, (to - from).max(1.0), 20.0, 3.0, ink);
        }
        let seen = &self.text[first.0..last.0.max(first.0)];
        painter.text_within(fonts, seen, left, middle, style, TEXT, room + 8.0);
        let x = spot(cursor);
        painter.fill(x, middle - 8.0, 1.0, 16.0, TEXT);
        drawn.hidden = first.1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Held = Held {
        control: false,
        shift: false,
        alt: false,
    };
    const SHIFT: Held = Held {
        shift: true,
        ..NONE
    };
    const CONTROL: Held = Held {
        control: true,
        ..NONE
    };

    #[test]
    fn letters_go_where_the_cursor_is() {
        let mut text = Text::new("łódź");
        text.key(Key::Left, NONE);
        text.key(Key::Character('x'), NONE);
        assert_eq!(text.as_str(), "łódxź");
        text.key(Key::Home, NONE);
        text.key(Key::Delete, NONE);
        text.key(Key::Backspace, NONE);
        assert_eq!(text.as_str(), "ódxź");
        text.key(Key::Right, SHIFT);
        assert_eq!(text.selected(), Some("ó"));
        text.insert("a\u{7}b\nsecond line");
        assert_eq!(text.as_str(), "abdxź");
        assert!(!text.key(Key::Up, NONE));
    }

    #[test]
    fn words_end_at_slashes() {
        let mut text = Text::new("/home/ala kot");
        text.key(Key::Left, CONTROL);
        text.key(Key::Left, CONTROL);
        assert_eq!(text.cursor, 6);
        text.key(Key::Right, CONTROL);
        assert_eq!(text.cursor, 9);
        text.key(Key::Backspace, CONTROL);
        assert_eq!(text.as_str(), "/home/ kot");
        text.key(Key::Home, NONE);
        text.key(Key::Left, CONTROL);
        assert_eq!(text.cursor, 0);
    }

    #[test]
    fn a_selection_is_left_before_the_cursor_moves() {
        let mut text = Text::new("abc");
        text.key(Key::Command('a'), NONE);
        assert_eq!(text.selected(), Some("abc"));
        text.key(Key::Left, NONE);
        assert_eq!((text.cursor, text.selected()), (0, None));
        text.select(2);
        text.key(Key::Character('x'), NONE);
        assert_eq!(text.as_str(), "xc");
    }

    #[test]
    fn it_has_an_end() {
        let mut text = Text::new("a".repeat(LONGEST - 1));
        text.insert("ł");
        assert_eq!(text.as_str().len(), LONGEST - 1);
        text.insert("bc");
        assert_eq!(text.as_str().len(), LONGEST);
    }

    #[test]
    fn it_can_be_short() {
        let mut text = Text::default().with_most(5);
        text.insert("18:00:30");
        assert_eq!(text.as_str(), "18:00");
        assert_eq!(text.typed(Key::Character('1'), NONE), Some(false));
        text.select(2);
        text.insert("łąki");
        assert_eq!(text.as_str(), "łą:00");
        text.clear();
        text.insert("1234567");
        assert_eq!(text.as_str().len(), 5);
    }

    #[test]
    fn the_pointer_selects() {
        let mut painter = Painter::new(1.0, (200, 40)).unwrap();
        let mut fonts = Fonts::default();
        let look = Look::new(&oneros_core::appearance::Appearance::default(), None);
        let mut text = Text::new("mmmmm");
        let mut draw = |text: &Text| {
            text.draw(&mut painter, &mut fonts, &look, (10.0, 20.0), 100.0);
        };
        draw(&text);
        let wide = text.drawn.borrow().stops[1].1;
        text.press(10.0 + wide, false, false);
        assert_eq!(text.cursor, 1);
        assert!(text.drag(12.0 + 3.0 * wide));
        assert_eq!(text.selected(), Some("mm"));
        text.release();
        assert!(!text.drag(10.0));
        text.press(10.0, true, false);
        assert_eq!(text.selected(), Some("mmmmm"));
        // Of a long text the end is seen, and the start once the cursor is there.
        let mut text = Text::new("m".repeat(80));
        draw(&text);
        assert!(text.drawn.borrow().hidden > 0.0);
        text.press(12.0, false, false);
        assert!(text.cursor > 60);
        text.key(Key::Home, NONE);
        draw(&text);
        assert_eq!(text.drawn.borrow().hidden, 0.0);
    }
}
