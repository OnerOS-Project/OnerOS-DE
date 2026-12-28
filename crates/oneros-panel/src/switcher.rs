//! Shows the applications or windows that Alt+Tab and Super+Tab go through. The
//! window manager has the keyboard and says what is selected.

use oneros_draw::{Fonts, NORMAL, Painter, Pixmap, STRONG, TextStyle};
use oneros_x11::Backdrop;

use crate::windows::{self, SHAPE, Shown};
use oneros_ui::look::{Look, SOFT, TEXT};

const PADDING: f32 = 14.0;
/// Space between a tile's edge and what it holds.
const INNER: f32 = 7.0;
const STEP: f32 = 4.0;
const HEAD: f32 = 32.0;
const FOOT: f32 = 28.0;
const BADGE: f32 = 36.0;
pub const RADIUS: f32 = 14.0;
const SMALL: TextStyle = TextStyle::normal(12.0);

pub struct Switcher {
    painter: Painter,
    scale: f32,
    size: (f32, f32),
    /// Whether these are the windows of one application.
    of_one: bool,
    windows: Vec<Shown>,
    index: usize,
    /// Width of a picture.
    picture: f32,
    /// First tile and how many fit.
    first: usize,
    shown: usize,
}

impl Switcher {
    /// `room` is the logical width of the screen.
    pub fn new(
        scale: f32,
        room: f32,
        of_one: bool,
        windows: Vec<Shown>,
        index: usize,
    ) -> Option<Self> {
        if windows.is_empty() {
            return None;
        }
        let room = room - 2.0 * PADDING - 16.0;
        let tile = |picture: f32| picture + 2.0 * INNER + STEP;
        let sizes = if of_one {
            [250.0, 180.0]
        } else {
            [144.0, 96.0]
        };
        let fits = |picture: &f32| tile(*picture) * windows.len() as f32 <= room;
        let picture = sizes.into_iter().find(fits).unwrap_or(sizes[1]);
        let shown = ((room / tile(picture)) as usize).clamp(1, windows.len());
        // The line at the bottom needs some width too.
        let width = (tile(picture) * shown as f32 - STEP).max(270.0) + 2.0 * PADDING;
        let mut height = 2.0 * PADDING + FOOT + Self::tile_height(of_one, picture);
        if of_one {
            height += HEAD;
        }
        let pixels = |v: f32| (v * scale).round() as u32;
        let mut switcher = Self {
            painter: Painter::new(scale, (pixels(width), pixels(height)))?,
            scale,
            size: (width, height),
            of_one,
            windows,
            index: 0,
            picture,
            first: 0,
            shown,
        };
        switcher.select(index);
        Some(switcher)
    }

    fn tile_height(of_one: bool, picture: f32) -> f32 {
        let texts = if of_one { 26.0 } else { 52.0 };
        2.0 * INNER + picture * SHAPE + texts
    }

    pub fn picture(&self) -> &Pixmap {
        self.painter.pixmap()
    }

    pub fn has(&self, of_one: bool, windows: &[u32]) -> bool {
        of_one == self.of_one
            && self
                .windows
                .iter()
                .map(|w| w.window)
                .eq(windows.iter().copied())
    }

    pub fn select(&mut self, index: usize) {
        self.index = index.min(self.windows.len() - 1);
        let least = (self.index + 1).saturating_sub(self.shown);
        self.first = self.first.clamp(least, self.index);
    }

    /// Position and size of a tile, counted from the first one shown.
    fn tile(&self, at: usize) -> (f32, f32, f32, f32) {
        let width = self.picture + 2.0 * INNER;
        let all = self.shown as f32 * (width + STEP) - STEP;
        let left = (self.size.0 - all) / 2.0;
        let top = PADDING + if self.of_one { HEAD } else { 0.0 };
        let height = Self::tile_height(self.of_one, self.picture);
        (left + at as f32 * (width + STEP), top, width, height)
    }

    /// The window at this device pixel.
    pub fn click(&self, x: i16, y: i16) -> Option<u32> {
        let (x, y) = (f32::from(x) / self.scale, f32::from(y) / self.scale);
        let hit = |at: &usize| {
            let (left, top, w, h) = self.tile(*at);
            (left..left + w).contains(&x) && (top..top + h).contains(&y)
        };
        let at = (0..self.shown).find(hit)?;
        Some(self.windows[self.first + at].window)
    }

    pub fn prepare(&mut self, look: &Look, backdrop: Option<&Backdrop>) {
        look.floating(&mut self.painter, self.size, RADIUS, look.sheet, backdrop);
        self.painter.keep_as_base();
    }

    pub fn draw(&mut self, fonts: &mut Fonts, look: &Look) {
        let (width, height) = self.size;
        self.painter.clear(0.0, 0.0, width, height);
        let chosen = &self.windows[self.index];
        if self.of_one {
            let middle = PADDING + 10.0;
            let at = (PADDING + 16.0, middle);
            chosen
                .face
                .draw(&mut self.painter, fonts, at, 20.0, look.accent);
            let (name, title) = (&chosen.application, TextStyle::strong(15.0));
            let room = width - 2.0 * PADDING - 40.0;
            self.painter
                .text_within(fonts, name, PADDING + 36.0, middle, title, TEXT, room);
        }
        for at in 0..self.shown {
            self.draw_tile(fonts, look, at);
        }
        let middle = height - PADDING - 7.0;
        let hint = if self.of_one {
            "↑ wszystkie aplikacje"
        } else {
            "↓ okna aplikacji"
        };
        let used = fonts.width(hint, SMALL, self.scale);
        let left = width - PADDING - 6.0 - used;
        let painter = &mut self.painter;
        painter.text(fonts, hint, left, middle, SMALL, look.muted);
        let (x, title) = (PADDING + 6.0, &self.windows[self.index].title);
        let room = left - x - 16.0;
        painter.text_within(fonts, title, x, middle, SMALL, look.muted, room);
    }

    fn draw_tile(&mut self, fonts: &mut Fonts, look: &Look, at: usize) {
        let (x, y, w, h) = self.tile(at);
        let (shown, chosen) = (
            &self.windows[self.first + at],
            self.first + at == self.index,
        );
        let painter = &mut self.painter;
        if chosen {
            painter.rounded(x, y, w, h, 10.0, look.highlight);
            painter.outline(x, y, w, h, 10.0, look.accent);
        }
        let place = (x + INNER, y + INNER);
        windows::draw_picture(painter, fonts, look, shown, place, self.picture);
        let (center, room) = (x + w / 2.0, self.picture);
        let bottom = y + INNER + self.picture * SHAPE;
        let color = if chosen { TEXT } else { SOFT };
        let mut centered = |painter: &mut Painter, text: &str, middle, style, color| {
            let width = fonts.width(text, style, self.scale).min(room);
            let left = center - width / 2.0;
            painter.text_within(fonts, text, left, middle, style, color, room);
        };
        if self.of_one {
            centered(painter, &shown.title, bottom + 17.0, NORMAL, color);
            return;
        }
        centered(painter, &shown.application, bottom + 25.0, STRONG, color);
        if shown.count > 1 {
            let count = windows::count(shown.count);
            centered(painter, &count, bottom + 42.0, SMALL, look.muted);
        }
        let (left, top) = (center - BADGE / 2.0, bottom - BADGE + 12.0);
        // Under it the picture must not show through glass.
        painter.rounded(left, top, BADGE, BADGE, 9.0, look.solid);
        painter.outline(left, top, BADGE, BADGE, 9.0, look.line);
        let middle = (center, top + BADGE / 2.0);
        shown.face.draw(painter, fonts, middle, 20.0, look.accent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::tests::sample;

    #[test]
    fn the_selected_tile_stays_visible() {
        let mut switcher = Switcher::new(1.0, 800.0, false, sample(&[0; 20]), 0).unwrap();
        assert!(switcher.size.0 <= 800.0 && switcher.shown < 20);
        for index in (0..20).chain([19, 3, 0, 99]) {
            switcher.select(index);
            let visible = switcher.first..switcher.first + switcher.shown;
            assert!(visible.contains(&switcher.index) && visible.end <= 20);
        }
        assert!(Switcher::new(1.0, 800.0, false, Vec::new(), 0).is_none());
    }

    #[test]
    fn a_click_finds_the_window() {
        let mut switcher = Switcher::new(2.0, 1280.0, false, sample(&[0, 0, 0]), 1).unwrap();
        for at in 0..3 {
            let (x, y, w, h) = switcher.tile(at);
            let middle = ((x + w / 2.0) * 2.0, (y + h / 2.0) * 2.0);
            let found = switcher.click(middle.0 as i16, middle.1 as i16);
            assert_eq!(found, Some(at as u32 + 1));
        }
        assert_eq!(switcher.click(3, 3), None);
        assert!(switcher.has(false, &[1, 2, 3]));
        assert!(!switcher.has(true, &[1, 2, 3]) && !switcher.has(false, &[1, 2]));
        let look = Look::new(&Default::default(), None);
        switcher.prepare(&look, None);
        switcher.draw(&mut Fonts::default(), &look);
        assert!(switcher.picture().pixels().iter().all(|p| p.is_opaque()));
    }
}
