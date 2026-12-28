//! Windows that could fill the free half of the screen, shown there after
//! another window was snapped to the other half.

use oneros_draw::{Fonts, Painter, Pixmap, TextStyle};
use oneros_x11::Backdrop;

use crate::menu::Action;
use crate::overview::{VEIL, grid};
use crate::windows::{self, CAPTION, SHAPE, Shown};
use oneros_ui::Key;
use oneros_ui::look::{Look, TEXT};

pub const RADIUS: f32 = 10.0;
const MARGIN: f32 = 24.0;
const GAP: f32 = 18.0;
const HEAD: f32 = 60.0;

pub struct Offer {
    painter: Painter,
    scale: f32,
    size: (f32, f32),
    /// What the window manager calls this half.
    pub zone: u32,
    /// Most recently used first.
    windows: Vec<Shown>,
    selected: usize,
}

impl Offer {
    /// `size` is in device pixels.
    pub fn new(scale: f32, size: (u32, u32), zone: u32, windows: Vec<Shown>) -> Option<Self> {
        if windows.is_empty() {
            return None;
        }
        Some(Self {
            painter: Painter::new(scale, size)?,
            scale,
            size: (size.0 as f32 / scale, size.1 as f32 / scale),
            zone,
            windows,
            selected: 0,
        })
    }

    pub fn picture(&self) -> &Pixmap {
        self.painter.pixmap()
    }

    fn grid(&self) -> (usize, f32) {
        let space = (self.size.0 - 2.0 * MARGIN, self.size.1 - HEAD - MARGIN);
        grid(self.windows.len(), space, GAP)
    }

    /// Left, top and width of a window's picture.
    fn tile(&self, at: usize) -> (f32, f32, f32) {
        let (columns, tile) = self.grid();
        let rows = self.windows.len().div_ceil(columns) as f32;
        let step = (tile + GAP, tile * SHAPE + CAPTION + GAP);
        let left = (self.size.0 - columns as f32 * step.0 + GAP) / 2.0;
        let spare = self.size.1 - HEAD - MARGIN - rows * step.1 + GAP;
        let (column, row) = ((at % columns) as f32, (at / columns) as f32);
        let top = HEAD + (spare / 2.0).max(0.0);
        (left + column * step.0, top + row * step.1, tile)
    }

    fn at(&self, x: i16, y: i16) -> Option<usize> {
        let (x, y) = (f32::from(x) / self.scale, f32::from(y) / self.scale);
        (0..self.windows.len()).find(|at| {
            let (left, top, w) = self.tile(*at);
            (left..left + w).contains(&x) && (top..top + w * SHAPE + CAPTION).contains(&y)
        })
    }

    pub fn point(&mut self, x: i16, y: i16) -> bool {
        match self.at(x, y) {
            Some(at) => std::mem::replace(&mut self.selected, at) != at,
            None => false,
        }
    }

    pub fn click(&self, x: i16, y: i16) -> Action {
        self.at(x, y)
            .map_or(Action::Close, |at| Action::Fill(self.windows[at].window))
    }

    pub fn key(&mut self, key: Key) -> Option<Action> {
        let (last, columns) = (self.windows.len() - 1, self.grid().0);
        let at = self.selected;
        self.selected = match key {
            Key::Escape => return Some(Action::Close),
            Key::Enter => return Some(Action::Fill(self.windows[at].window)),
            Key::Tab | Key::Right if at >= last => 0,
            Key::Tab | Key::Right => at + 1,
            Key::Left => at.checked_sub(1).unwrap_or(last),
            Key::Down if at + columns <= last => at + columns,
            Key::Up if at >= columns => at - columns,
            Key::Home => 0,
            Key::End => last,
            _ => return None,
        };
        Some(Action::Redraw)
    }

    pub fn prepare(&mut self, look: &Look, backdrop: Option<&Backdrop>) {
        let (width, height) = self.size;
        self.painter.fill(0.0, 0.0, width, height, look.solid);
        if let Some(backdrop) = backdrop {
            self.painter.replace(&backdrop.sharp);
        }
        self.painter.rounded(0.0, 0.0, width, height, RADIUS, VEIL);
        self.painter
            .outline(0.0, 0.0, width, height, RADIUS, look.line);
        self.painter.keep_as_base();
    }

    pub fn draw(&mut self, fonts: &mut Fonts, look: &Look) {
        let (width, height) = self.size;
        self.painter.clear(0.0, 0.0, width, height);
        let (text, style) = ("Wybierz okno na wolną połowę", TextStyle::strong(15.0));
        self.painter
            .centered(fonts, text, width / 2.0, HEAD / 2.0, style, TEXT);
        for at in 0..self.windows.len() {
            let tile = self.tile(at);
            let chosen = at == self.selected;
            let shown = &self.windows[at];
            windows::draw_tile(&mut self.painter, fonts, look, shown, tile, chosen);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::tests::sample;

    #[test]
    fn every_window_can_be_chosen() {
        assert!(Offer::new(1.0, (500, 600), 2, Vec::new()).is_none());
        for (count, size) in [(1, (380, 480)), (5, (628, 660)), (12, (380, 480))] {
            let mut offer = Offer::new(1.0, size, 2, sample(&vec![0; count])).unwrap();
            for at in 0..count {
                let (x, y, w) = offer.tile(at);
                assert!(x >= 0.0 && x + w <= offer.size.0, "{count}");
                assert!(
                    y >= HEAD && y + w * SHAPE + CAPTION <= offer.size.1,
                    "{count}"
                );
                let chosen = Action::Fill(at as u32 + 1);
                assert_eq!(offer.click(x as i16 + 5, y as i16 + 5), chosen);
                assert_eq!(offer.key(Key::Enter), Some(chosen));
                offer.key(Key::Tab);
            }
            assert_eq!(offer.selected, 0);
            assert_eq!(offer.click(2, 2), Action::Close);
            let look = Look::new(&Default::default(), None);
            offer.prepare(&look, None);
            offer.draw(&mut Fonts::default(), &look);
        }
    }
}
