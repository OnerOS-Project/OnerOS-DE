//! The menu that a right click on the desktop opens.

use oneros_draw::{Fonts, Icon, NORMAL, Painter, Pixmap};
use oneros_x11::Backdrop;

use crate::look::{Look, SOFT, TEXT};
use crate::menu::{Action, Key};

const WIDTH: f32 = 250.0;
const PADDING: f32 = 6.0;
const ROW: f32 = 36.0;
const RADIUS: f32 = 10.0;

struct Entry {
    label: &'static str,
    icon: Icon,
    action: Action,
}

pub struct Context {
    painter: Painter,
    scale: f32,
    entries: Vec<Entry>,
    selected: Option<usize>,
}

impl Context {
    /// `terminal` is the index of the terminal application. `can_quit` adds the
    /// way out of a session that runs in a window.
    pub fn new(scale: f32, terminal: Option<usize>, can_quit: bool) -> Option<Self> {
        let terminal = terminal.map(|index| Entry {
            label: "Otwórz terminal",
            icon: Icon::Terminal,
            action: Action::Start(index),
        });
        let programs = Entry {
            label: "Wszystkie programy",
            icon: Icon::Search,
            action: Action::AllPrograms,
        };
        let quit = can_quit.then_some(Entry {
            label: "Zakończ sesję w oknie",
            icon: Icon::LogOut,
            action: Action::LogOut,
        });
        let entries: Vec<Entry> = terminal.into_iter().chain([programs]).chain(quit).collect();
        let height = 2.0 * PADDING + entries.len() as f32 * ROW;
        let size = |v: f32| (v * scale).round() as u32;
        Some(Self {
            painter: Painter::new(scale, (size(WIDTH), size(height)))?,
            scale,
            entries,
            selected: None,
        })
    }

    pub fn picture(&self) -> &Pixmap {
        self.painter.pixmap()
    }

    fn at(&self, x: i16, y: i16) -> Option<usize> {
        let (x, y) = (f32::from(x) / self.scale, f32::from(y) / self.scale);
        if !(0.0..WIDTH).contains(&x) || y < PADDING {
            return None;
        }
        let index = ((y - PADDING) / ROW) as usize;
        (index < self.entries.len()).then_some(index)
    }

    /// The pointer moved. Returns whether to draw.
    pub fn point(&mut self, x: i16, y: i16) -> bool {
        let selected = self.at(x, y);
        let changed = selected != self.selected;
        self.selected = selected;
        changed
    }

    pub fn click(&self, x: i16, y: i16) -> Option<Action> {
        self.at(x, y).map(|index| self.entries[index].action)
    }

    pub fn key(&mut self, key: Key) -> Option<Action> {
        let last = self.entries.len() - 1;
        self.selected = Some(match (key, self.selected) {
            (Key::Escape, _) => return Some(Action::Close),
            (Key::Enter, selected) => return selected.map(|index| self.entries[index].action),
            (Key::Down, Some(index)) if index < last => index + 1,
            (Key::Down | Key::Home, _) => 0,
            (Key::Up, Some(index)) if index > 0 => index - 1,
            (Key::Up | Key::End, _) => last,
            _ => return None,
        });
        Some(Action::Redraw)
    }

    /// Draw the background, which stays while the menu is open.
    pub fn prepare(&mut self, look: &Look, backdrop: Option<&Backdrop>) {
        let height = 2.0 * PADDING + self.entries.len() as f32 * ROW;
        let size = (WIDTH, height);
        look.floating(&mut self.painter, size, RADIUS, look.sheet, backdrop);
        self.painter.keep_as_base();
    }

    pub fn draw(&mut self, fonts: &mut Fonts, look: &Look) {
        let painter = &mut self.painter;
        painter.clear(0.0, 0.0, 1e6, 1e6);
        for (index, entry) in self.entries.iter().enumerate() {
            let top = PADDING + index as f32 * ROW;
            let middle = top + ROW / 2.0;
            if self.selected == Some(index) {
                let width = WIDTH - 2.0 * PADDING;
                painter.rounded(PADDING, top, width, ROW, 6.0, look.highlight);
            }
            painter.icon(entry.icon, PADDING + 10.0, middle - 8.0, 16.0, SOFT);
            painter.text(fonts, entry.label, PADDING + 38.0, middle, NORMAL, TEXT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quitting_is_offered_only_in_a_window() {
        let bottom = (PADDING + 2.5 * ROW) as i16;
        let with = Context::new(1.0, Some(4), true).unwrap();
        assert_eq!(with.click(20, 20), Some(Action::Start(4)));
        assert_eq!(with.click(20, bottom), Some(Action::LogOut));
        let without = Context::new(1.0, Some(4), false).unwrap();
        assert_eq!(without.click(20, bottom), None);
        let least = Context::new(1.0, None, false).unwrap();
        assert_eq!(least.click(20, 20), Some(Action::AllPrograms));
        assert_eq!(least.click(-5, 20), None);
        assert_eq!(least.click(20, 1), None);
    }

    #[test]
    fn works_with_the_keyboard() {
        let mut menu = Context::new(2.0, Some(0), true).unwrap();
        assert_eq!(menu.key(Key::Enter), None);
        assert_eq!(menu.key(Key::Up), Some(Action::Redraw));
        assert_eq!(menu.key(Key::Enter), Some(Action::LogOut));
        menu.key(Key::Down);
        assert_eq!(menu.key(Key::Enter), Some(Action::Start(0)));
        assert_eq!(menu.key(Key::Escape), Some(Action::Close));
    }
}
