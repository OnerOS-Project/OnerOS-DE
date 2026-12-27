//! The menu that a right click on the desktop opens.

use oneros_draw::{Fonts, Icon, NORMAL, Painter, Pixmap, STRONG};
use oneros_x11::Backdrop;

use crate::files::Kind;
use crate::look::{Look, SOFT, TEXT};
use crate::menu::{Action, Key};

const WIDTH: f32 = 250.0;
const PADDING: f32 = 6.0;
const ROW: f32 = 36.0;
const RADIUS: f32 = 10.0;

const SEPARATOR: f32 = 9.0;

struct Entry {
    label: &'static str,
    icon: Icon,
    action: Action,
    top: f32,
}

pub struct Context {
    painter: Painter,
    scale: f32,
    height: f32,
    entries: Vec<Entry>,
    /// Middle of the line between creating and the rest.
    separator: f32,
    selected: Option<usize>,
}

impl Context {
    /// `terminal` is the index of the terminal application. `can_quit` adds the
    /// way out of a session that runs in a window.
    pub fn new(scale: f32, terminal: Option<usize>, can_quit: bool) -> Option<Self> {
        let create = [
            ("Nowy plik", Icon::NewFile, Action::Create(Kind::File)),
            ("Nowy folder", Icon::NewFolder, Action::Create(Kind::Folder)),
        ];
        let terminal = terminal.map(|index| {
            let action = Action::Start(index);
            ("Otwórz terminal", Icon::Terminal, action)
        });
        let personal = ("Personalizacja", Icon::Palette, Action::Personalize);
        let quit = can_quit.then_some(("Quit", Icon::Close, Action::LogOut));

        let separator = PADDING + create.len() as f32 * ROW + SEPARATOR / 2.0;
        let rest = terminal.into_iter().chain([personal]).chain(quit);
        let entries: Vec<Entry> = create
            .into_iter()
            .chain(rest)
            .enumerate()
            .map(|(index, (label, icon, action))| {
                let shift = if index < create.len() { 0.0 } else { SEPARATOR };
                Entry {
                    label,
                    icon,
                    action,
                    top: PADDING + index as f32 * ROW + shift,
                }
            })
            .collect();
        let height = 2.0 * PADDING + entries.len() as f32 * ROW + SEPARATOR;
        let size = |v: f32| (v * scale).round() as u32;
        Some(Self {
            painter: Painter::new(scale, (size(WIDTH), size(height)))?,
            scale,
            height,
            entries,
            separator,
            selected: None,
        })
    }

    pub fn picture(&self) -> &Pixmap {
        self.painter.pixmap()
    }

    fn at(&self, x: i16, y: i16) -> Option<usize> {
        let (x, y) = (f32::from(x) / self.scale, f32::from(y) / self.scale);
        if !(0.0..WIDTH).contains(&x) {
            return None;
        }
        self.entries
            .iter()
            .position(|entry| (entry.top..entry.top + ROW).contains(&y))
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
        let size = (WIDTH, self.height);
        look.floating(&mut self.painter, size, RADIUS, look.sheet, backdrop);
        let width = WIDTH - 2.0 * PADDING;
        self.painter
            .fill(PADDING, self.separator.floor(), width, 1.0, look.line);
        self.painter.keep_as_base();
    }

    pub fn draw(&mut self, fonts: &mut Fonts, look: &Look) {
        let painter = &mut self.painter;
        painter.clear(0.0, 0.0, 1e6, 1e6);
        for (index, entry) in self.entries.iter().enumerate() {
            let top = entry.top;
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

/// Two lines that stay until the next click or key.
pub struct Notice {
    painter: Painter,
    title: String,
    detail: String,
}

impl Notice {
    const SIZE: (f32, f32) = (340.0, 64.0);

    pub fn new(scale: f32, title: String, detail: String) -> Option<Self> {
        let size = |v: f32| (v * scale).round() as u32;
        Some(Self {
            painter: Painter::new(scale, (size(Self::SIZE.0), size(Self::SIZE.1)))?,
            title,
            detail,
        })
    }

    pub fn picture(&self) -> &Pixmap {
        self.painter.pixmap()
    }

    pub fn prepare(&mut self, look: &Look, backdrop: Option<&Backdrop>) {
        look.floating(&mut self.painter, Self::SIZE, RADIUS, look.sheet, backdrop);
        self.painter.keep_as_base();
    }

    pub fn draw(&mut self, fonts: &mut Fonts, look: &Look) {
        let (x, room) = (16.0, Self::SIZE.0 - 32.0);
        let painter = &mut self.painter;
        painter.clear(0.0, 0.0, 1e6, 1e6);
        painter.text_within(fonts, &self.title, x, 22.0, STRONG, TEXT, room);
        painter.text_within(fonts, &self.detail, x, 43.0, NORMAL, look.muted, room);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actions(menu: &Context) -> Vec<Action> {
        menu.entries.iter().map(|entry| entry.action).collect()
    }

    #[test]
    fn offers_what_is_possible() {
        let create = [Action::Create(Kind::File), Action::Create(Kind::Folder)];
        let nested = Context::new(1.0, Some(4), true).unwrap();
        let rest = [Action::Start(4), Action::Personalize, Action::LogOut];
        assert_eq!(actions(&nested), [&create[..], &rest].concat());
        let real = Context::new(1.0, None, false).unwrap();
        assert_eq!(
            actions(&real),
            [&create[..], &[Action::Personalize]].concat()
        );
    }

    #[test]
    fn clicks_reach_the_entries_but_not_the_separator() {
        let menu = Context::new(2.0, Some(4), true).unwrap();
        for entry in &menu.entries {
            let y = ((entry.top + ROW / 2.0) * 2.0) as i16;
            assert_eq!(menu.click(40, y), Some(entry.action));
        }
        assert_eq!(menu.click(40, (menu.separator * 2.0) as i16), None);
        assert_eq!(menu.click(-5, 40), None);
        assert_eq!(menu.click(40, 1), None);
    }

    #[test]
    fn works_with_the_keyboard() {
        let mut menu = Context::new(2.0, Some(0), true).unwrap();
        assert_eq!(menu.key(Key::Enter), None);
        assert_eq!(menu.key(Key::Up), Some(Action::Redraw));
        assert_eq!(menu.key(Key::Enter), Some(Action::LogOut));
        menu.key(Key::Down);
        assert_eq!(menu.key(Key::Enter), Some(Action::Create(Kind::File)));
        assert_eq!(menu.key(Key::Escape), Some(Action::Close));
    }
}
