//! A bar in the middle of the screen that chooses which monitors show what,
//! opened with Win+P.

use oneros_core::displays::{Display, Show, shown};
use oneros_draw::{Fonts, Ink, NORMAL, Painter, Pixmap, STRONG};
use oneros_ui::Key;
use oneros_ui::controls::SMALL;
use oneros_ui::look::{Look, TEXT};
use oneros_x11::Backdrop;

use crate::menu::Action;

pub const RADIUS: f32 = 16.0;
const MARGIN: f32 = 12.0;
const TILE: (f32, f32) = (132.0, 112.0);
const GAP: f32 = 8.0;
/// Opacity of the bar. White text is readable on it above any wallpaper.
const CLEAR: f32 = 0.72;
const HINT: f32 = 26.0;
pub const SIZE: (f32, f32) = (
    2.0 * MARGIN + 4.0 * TILE.0 + 3.0 * GAP,
    2.0 * MARGIN + TILE.1 + HINT,
);

pub fn name(show: Show) -> &'static str {
    match show {
        Show::First => "Tylko ekran 1",
        Show::Mirror => "Duplikuj",
        Show::Extend => "Rozszerz",
        Show::Second => "Tylko ekran 2",
    }
}

pub struct Project {
    painter: Painter,
    scale: f32,
    /// What is used now.
    used: Option<Show>,
    chosen: usize,
    /// Without a second monitor there is nothing to choose.
    alone: bool,
}

impl Project {
    pub fn new(scale: f32, displays: &[Display]) -> Option<Self> {
        let size = |logical: f32| (logical * scale).round() as u32;
        let used = shown(displays);
        let chosen = Show::ALL.iter().position(|show| Some(*show) == used);
        Some(Self {
            painter: Painter::new(scale, (size(SIZE.0), size(SIZE.1)))?,
            scale,
            used,
            chosen: chosen.unwrap_or(0),
            alone: displays.len() < 2,
        })
    }

    pub fn picture(&self) -> &Pixmap {
        self.painter.pixmap()
    }

    fn left(at: usize) -> f32 {
        MARGIN + at as f32 * (TILE.0 + GAP)
    }

    fn at(&self, x: i16, y: i16) -> Option<usize> {
        let (x, y) = (f32::from(x) / self.scale, f32::from(y) / self.scale);
        let inside = |at: &usize| (Self::left(*at)..Self::left(*at) + TILE.0).contains(&x);
        let mut all = 0..Show::ALL.len();
        all.find(inside)
            .filter(|_| !self.alone && (MARGIN..MARGIN + TILE.1).contains(&y))
    }

    fn choose(&self, at: usize) -> Action {
        if self.alone || self.used == Some(Show::ALL[at]) {
            return Action::Close;
        }
        Action::Project(Show::ALL[at])
    }

    pub fn point(&mut self, x: i16, y: i16) -> bool {
        self.at(x, y)
            .is_some_and(|at| std::mem::replace(&mut self.chosen, at) != at)
    }

    pub fn click(&self, x: i16, y: i16) -> Option<Action> {
        self.at(x, y).map(|at| self.choose(at))
    }

    /// The letter of the shortcut goes on to the next one, as Tab does.
    pub fn key(&mut self, key: Key) -> Option<Action> {
        let count = Show::ALL.len();
        let step = match key {
            Key::Escape => return Some(Action::Close),
            Key::Enter => return Some(self.choose(self.chosen)),
            _ if self.alone => return None,
            Key::Tab | Key::Right | Key::Character('p' | 'P') => 1,
            Key::Left => count - 1,
            _ => return None,
        };
        self.chosen = (self.chosen + step) % count;
        Some(Action::Redraw)
    }

    pub fn prepare(&mut self, look: &Look, backdrop: Option<&Backdrop>) {
        // The blurred wallpaper shines through with every look.
        let ground = Ink {
            alpha: look.sheet.alpha.min(CLEAR),
            ..look.sheet
        };
        look.floating(&mut self.painter, SIZE, RADIUS, ground, backdrop);
        self.painter.keep_as_base();
    }

    pub fn draw(&mut self, fonts: &mut Fonts, look: &Look) {
        let painter = &mut self.painter;
        painter.clear(0.0, 0.0, SIZE.0, SIZE.1);
        for (at, show) in Show::ALL.into_iter().enumerate() {
            let (x, y) = (Self::left(at), MARGIN);
            let usable = !self.alone || show == Show::First;
            let chosen = at == self.chosen;
            if chosen {
                painter.rounded(x, y, TILE.0, TILE.1, 10.0, look.highlight);
                painter.outline(x, y, TILE.0, TILE.1, 10.0, look.accent);
            }
            // Two small monitors, with colour where there is a picture.
            let lit = match show {
                Show::First => [true, false],
                Show::Second => [false, true],
                Show::Mirror | Show::Extend => [true, true],
            };
            // The same picture lies behind itself.
            let step = if show == Show::Mirror {
                (14.0, 8.0)
            } else {
                (42.0, 0.0)
            };
            let left = x + (TILE.0 - 38.0 - step.0) / 2.0;
            for (index, lit) in lit.into_iter().enumerate().rev() {
                let n = index as f32;
                let (x, y) = (left + n * step.0, y + 26.0 + n * step.1);
                painter.rounded(x, y, 38.0, 26.0, 4.0, look.solid);
                if lit && usable {
                    painter.rounded(x + 3.0, y + 3.0, 32.0, 20.0, 2.0, look.accent);
                }
                painter.outline(x, y, 38.0, 26.0, 4.0, look.muted);
            }
            let style = if chosen { STRONG } else { NORMAL };
            let color = if usable { TEXT } else { look.muted };
            let middle = x + TILE.0 / 2.0;
            painter.centered(fonts, name(show), middle, y + 88.0, style, color);
        }
        let hint = if self.alone {
            "Podłączony jest jeden ekran."
        } else {
            "Win + P albo strzałki wybierają, Enter zatwierdza."
        };
        let y = SIZE.1 - MARGIN - HINT / 2.0 + 6.0;
        painter.centered(fonts, hint, SIZE.0 / 2.0, y, SMALL, TEXT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screens::tests::sample;

    #[test]
    fn every_kind_can_be_chosen() {
        let displays = sample(&["A", "B"]);
        let mut bar = Project::new(1.5, &displays).unwrap();
        assert_eq!(bar.used, Some(Show::Extend));
        assert_eq!(bar.key(Key::Enter), Some(Action::Close));
        bar.key(Key::Character('p'));
        assert_eq!(bar.key(Key::Enter), Some(Action::Project(Show::Second)));
        bar.key(Key::Right);
        assert_eq!(bar.key(Key::Enter), Some(Action::Project(Show::First)));
        let x = ((Project::left(1) + 5.0) * 1.5) as i16;
        assert_eq!(bar.click(x, 60), Some(Action::Project(Show::Mirror)));
        assert_eq!(bar.click(x, 2), None);
        let look = Look::new(&Default::default(), None);
        bar.prepare(&look, None);
        bar.draw(&mut Fonts::default(), &look);
    }

    #[test]
    fn one_monitor_leaves_nothing_to_choose() {
        let mut bar = Project::new(1.0, &sample(&["A"])).unwrap();
        assert_eq!(bar.key(Key::Right), None);
        assert_eq!(bar.key(Key::Enter), Some(Action::Close));
        assert_eq!(bar.click(200, 60), None);
    }
}
