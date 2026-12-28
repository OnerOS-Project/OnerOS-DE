//! All windows of a workspace side by side, with the workspaces above them.

use oneros_core::color::Rgb;
use oneros_draw::{Fonts, Icon, Ink, Painter, Pixmap, TextStyle};
use oneros_x11::Backdrop;

use crate::menu::Action;
use crate::windows::{self, CAPTION, SHAPE, Shown};
use oneros_ui::Key;
use oneros_ui::look::{Look, SOFT, TEXT};

pub const VEIL: Ink = Ink {
    color: Rgb::new(0x0c, 0x0e, 0x12),
    alpha: 0.72,
};
const LARGEST: f32 = 290.0;
const CLOSE: f32 = 28.0;
const LABEL: f32 = 24.0;
/// How far a pressed window moves before it is carried, and how wide it is then.
const FAR: f32 = 8.0;
const CARRIED: f32 = 150.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Workspace(u32),
    /// Position among the windows shown.
    Window(usize),
    Close(usize),
}

/// A window under the pressed button.
struct Held {
    window: u32,
    from: (f32, f32),
    /// Where the pointer is, once it has moved far enough.
    at: Option<(f32, f32)>,
}

pub struct Overview {
    painter: Painter,
    scale: f32,
    size: (f32, f32),
    /// Most recently used first.
    windows: Vec<Shown>,
    workspaces: u32,
    /// The workspace whose windows are shown.
    look: u32,
    selected: usize,
    hover: Option<Spot>,
    held: Option<Held>,
}

/// Columns, and width of a tile, for so many windows in this space.
pub fn grid(count: usize, (width, height): (f32, f32), gap: f32) -> (usize, f32) {
    let tile = |columns: usize| {
        let rows = count.div_ceil(columns) as f32;
        let across = (width + gap) / columns as f32 - gap;
        let down = ((height + gap) / rows - gap - CAPTION) / SHAPE;
        across.min(down).min(LARGEST)
    };
    (1..=count.max(1))
        .map(|columns| (columns, tile(columns)))
        // Of equal ones the widest, which fills the screen from the top.
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map_or((1, 1.0), |(columns, tile)| (columns, tile.max(24.0)))
}

impl Overview {
    /// `size` is the logical space below the panel.
    pub fn new(
        scale: f32,
        size: (f32, f32),
        windows: Vec<Shown>,
        workspaces: u32,
        current: u32,
    ) -> Option<Self> {
        let pixels = |v: f32| (v * scale).round().max(0.0) as u32;
        Some(Self {
            painter: Painter::new(scale, (pixels(size.0), pixels(size.1)))?,
            scale,
            size,
            windows,
            workspaces,
            look: current,
            selected: 0,
            hover: None,
            held: None,
        })
    }

    pub fn picture(&self) -> &Pixmap {
        self.painter.pixmap()
    }

    /// Take over what changed while the overview is open.
    pub fn update(&mut self, windows: Vec<Shown>) {
        self.windows = windows;
        let there = |held: &Held| self.windows.iter().any(|w| w.window == held.window);
        if !self.held.as_ref().is_some_and(there) {
            self.held = None;
        }
        self.selected = self.selected.min(self.shown().len().saturating_sub(1));
        self.hover = None;
    }

    fn is_small(&self) -> bool {
        self.size.0 <= 800.0
    }

    fn shown(&self) -> Vec<&Shown> {
        let here = |w: &&Shown| w.workspace == self.look;
        self.windows.iter().filter(here).collect()
    }

    /// Position and size of a workspace's picture.
    fn workspace(&self, index: u32) -> (f32, f32, f32, f32) {
        let (gap, wanted) = (14.0, if self.is_small() { 104.0 } else { 144.0 });
        let count = self.workspaces as f32;
        let width = f32::min(wanted, (self.size.0 - 32.0 + gap) / count - gap);
        let left = (self.size.0 - count * (width + gap) + gap) / 2.0;
        let top = if self.is_small() { 12.0 } else { 18.0 };
        let x = left + index as f32 * (width + gap);
        (x, top, width, width * SHAPE)
    }

    /// Columns, and position and width of the first tile, and their distance.
    fn grid(&self) -> (usize, f32, f32, f32, f32) {
        let (margin, gap) = if self.is_small() {
            (16.0, 12.0)
        } else {
            (48.0, 22.0)
        };
        let (_, y, _, height) = self.workspace(0);
        let top = y + height + LABEL + gap;
        let space = (self.size.0 - 2.0 * margin, self.size.1 - top - 12.0);
        let (columns, tile) = grid(self.shown().len(), space, gap);
        let used = columns as f32 * (tile + gap) - gap;
        (columns, (self.size.0 - used) / 2.0, top, tile, gap)
    }

    fn tile(&self, at: usize) -> (f32, f32, f32) {
        let (columns, left, top, tile, gap) = self.grid();
        let (column, row) = ((at % columns) as f32, (at / columns) as f32);
        let step = (tile + gap, tile * SHAPE + CAPTION + gap);
        (left + column * step.0, top + row * step.1, tile)
    }

    fn spot(&self, x: i16, y: i16) -> Option<Spot> {
        let (x, y) = (f32::from(x) / self.scale, f32::from(y) / self.scale);
        let within = |left: f32, top: f32, w: f32, h: f32| {
            (left..left + w).contains(&x) && (top..top + h).contains(&y)
        };
        for index in 0..self.workspaces {
            let (left, top, w, h) = self.workspace(index);
            if within(left, top, w, h + LABEL) {
                return Some(Spot::Workspace(index));
            }
        }
        (0..self.shown().len()).find_map(|at| {
            let (left, top, w) = self.tile(at);
            if within(left + w - CLOSE - 6.0, top + 6.0, CLOSE, CLOSE) {
                Some(Spot::Close(at))
            } else {
                within(left, top, w, w * SHAPE + CAPTION).then_some(Spot::Window(at))
            }
        })
    }

    /// Whether the pointer carries a window, or is about to.
    pub fn is_held(&self) -> bool {
        self.held.is_some()
    }

    pub fn point(&mut self, x: i16, y: i16) -> bool {
        let at = (f32::from(x) / self.scale, f32::from(y) / self.scale);
        if let Some(held) = &mut self.held {
            let far = (at.0 - held.from.0).hypot(at.1 - held.from.1) > FAR;
            if held.at.is_none() && !far {
                return false;
            }
            held.at = Some(at);
            let workspace = self.spot(x, y).filter(|s| matches!(s, Spot::Workspace(_)));
            self.hover = workspace;
            return true;
        }
        let hover = self.spot(x, y);
        if hover == self.hover {
            return false;
        }
        self.hover = hover;
        if let Some(Spot::Window(at) | Spot::Close(at)) = hover {
            self.selected = at;
        }
        true
    }

    pub fn click(&mut self, x: i16, y: i16) -> Action {
        match self.spot(x, y) {
            Some(Spot::Workspace(index)) => self.look_at(index),
            Some(Spot::Window(at)) => {
                // Decided on release: it may be carried to a workspace.
                self.held = Some(Held {
                    window: self.shown()[at].window,
                    from: (f32::from(x) / self.scale, f32::from(y) / self.scale),
                    at: None,
                });
                Action::Redraw
            }
            Some(Spot::Close(at)) => Action::CloseWindow(self.shown()[at].window),
            None => Action::Close,
        }
    }

    /// The button was released.
    pub fn release(&mut self) -> Option<Action> {
        let held = self.held.take()?;
        if held.at.is_none() {
            return Some(Action::ShowWindow(held.window));
        }
        Some(match self.hover.take() {
            Some(Spot::Workspace(index)) => Action::MoveWindow(held.window, index),
            _ => Action::Redraw,
        })
    }

    /// Send the chosen window to a workspace, counted from one.
    pub fn send(&self, number: u32) -> Option<Action> {
        let window = self.shown().get(self.selected)?.window;
        let there = (1..=self.workspaces).contains(&number);
        there.then(|| Action::MoveWindow(window, number - 1))
    }

    /// Show the windows of a workspace, or go there the second time.
    fn look_at(&mut self, index: u32) -> Action {
        if index == self.look {
            return Action::GoToWorkspace(index);
        }
        (self.look, self.selected, self.hover) = (index, 0, None);
        Action::Redraw
    }

    pub fn key(&mut self, key: Key) -> Option<Action> {
        let (count, columns) = (self.shown().len(), self.grid().0);
        let last = count.saturating_sub(1);
        match key {
            Key::Escape if self.held.take().is_some() => self.hover = None,
            Key::Escape => return Some(Action::Close),
            Key::Enter => {
                let window = self.shown().get(self.selected).map(|w| w.window);
                let there = Action::GoToWorkspace(self.look);
                return Some(window.map_or(there, Action::ShowWindow));
            }
            Key::Character(c) => {
                let digit = c.to_digit(10).filter(|d| (1..=self.workspaces).contains(d));
                return digit.map(|digit| self.look_at(digit - 1));
            }
            Key::Tab | Key::Right if self.selected >= last => self.selected = 0,
            Key::Tab | Key::Right => self.selected += 1,
            Key::Left => self.selected = self.selected.checked_sub(1).unwrap_or(last),
            Key::Down if self.selected + columns <= last => self.selected += columns,
            Key::Up if self.selected >= columns => self.selected -= columns,
            Key::Home => self.selected = 0,
            Key::End => self.selected = last,
            _ => return None,
        }
        Some(Action::Redraw)
    }

    pub fn prepare(&mut self, look: &Look, backdrop: Option<&Backdrop>) {
        let (width, height) = self.size;
        self.painter.fill(0.0, 0.0, width, height, look.solid);
        if let Some(backdrop) = backdrop {
            self.painter.replace(&backdrop.sharp);
        }
        self.painter.fill(0.0, 0.0, width, height, VEIL);
        self.painter.keep_as_base();
    }

    pub fn draw(&mut self, fonts: &mut Fonts, look: &Look) {
        let (width, height) = self.size;
        self.painter.clear(0.0, 0.0, width, height);
        for index in 0..self.workspaces {
            self.draw_workspace(fonts, look, index);
        }
        let shown = self.shown();
        if shown.is_empty() {
            let (center, middle) = (width / 2.0, self.grid().2 + 60.0);
            let style = TextStyle::normal(15.0);
            self.painter
                .centered(fonts, "Ten obszar jest pusty", center, middle, style, SOFT);
            return;
        }
        let tiles: Vec<_> = (0..shown.len()).map(|at| self.tile(at)).collect();
        let painter = &mut self.painter;
        let here = self.windows.iter().filter(|w| w.workspace == self.look);
        for ((at, shown), (x, y, w)) in here.enumerate().zip(tiles) {
            let chosen = at == self.selected;
            windows::draw_tile(painter, fonts, look, shown, (x, y, w), chosen);
            if chosen {
                let (left, top) = (x + w - CLOSE - 6.0, y + 6.0);
                let hovered = self.hover == Some(Spot::Close(at));
                let line = if hovered { TEXT.into() } else { look.line };
                painter.rounded(left, top, CLOSE, CLOSE, CLOSE / 2.0, look.solid);
                painter.outline(left, top, CLOSE, CLOSE, CLOSE / 2.0, line);
                painter.icon(Icon::Close, left + 8.0, top + 8.0, 12.0, TEXT);
            }
        }
        self.draw_carried(fonts, look);
    }

    /// The window that follows the pointer.
    fn draw_carried(&mut self, fonts: &mut Fonts, look: &Look) {
        let Some((held, (x, y))) = self.held.as_ref().and_then(|h| Some((h, h.at?))) else {
            return;
        };
        let Some(shown) = self.windows.iter().find(|w| w.window == held.window) else {
            return;
        };
        let place = (x - CARRIED / 2.0, y - CARRIED * SHAPE / 2.0);
        let painter = &mut self.painter;
        windows::draw_picture(painter, fonts, look, shown, place, CARRIED);
        let (w, h) = (CARRIED, CARRIED * SHAPE);
        painter.outline(place.0, place.1, w, h, 6.0, look.accent);
        painter.outline(
            place.0 - 1.0,
            place.1 - 1.0,
            w + 2.0,
            h + 2.0,
            7.0,
            look.accent,
        );
    }

    fn draw_workspace(&mut self, fonts: &mut Fonts, look: &Look, index: u32) {
        let (x, y, w, h) = self.workspace(index);
        let target = self.hover == Some(Spot::Workspace(index)) && self.is_held();
        let chosen = index == self.look;
        let painter = &mut self.painter;
        painter.rounded(x, y, w, h, 8.0, look.solid);
        // The window used last is drawn last.
        for shown in self.windows.iter().rev().filter(|s| s.workspace == index) {
            let [left, top, width, height] = shown.place;
            let (left, top) = (left.clamp(0.0, 0.95), top.clamp(0.0, 0.95));
            let size = (w * width.min(1.0 - left), h * height.min(1.0 - top));
            let place = (x + w * left, y + h * top);
            let Some(picture) = &shown.picture else {
                painter.rounded(place.0, place.1, size.0, size.1, 2.0, look.highlight);
                painter.outline(place.0, place.1, size.0, size.1, 2.0, look.line);
                continue;
            };
            painter.thumbnail(place.0, place.1, size.0, size.1, 2.0, picture);
        }
        if target {
            let veil = Ink {
                color: look.accent,
                alpha: 0.3,
            };
            painter.rounded(x, y, w, h, 8.0, veil);
        }
        let line = if chosen || target {
            look.accent.into()
        } else {
            look.line
        };
        painter.outline(x, y, w, h, 8.0, line);
        painter.outline(x + 1.0, y + 1.0, w - 2.0, h - 2.0, 7.0, line);
        let label = format!("Obszar {}", index + 1);
        let color = if chosen || self.hover == Some(Spot::Workspace(index)) {
            TEXT
        } else {
            SOFT
        };
        let style = TextStyle::normal(12.0);
        painter.centered(fonts, &label, x + w / 2.0, y + h + 13.0, style, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::tests::sample;

    fn overview(windows: &[u32], size: (f32, f32)) -> Overview {
        Overview::new(1.0, size, sample(windows), 4, 0).unwrap()
    }

    #[test]
    fn every_number_of_windows_fits() {
        for size in [(1280.0, 760.0), (800.0, 564.0)] {
            for count in 1..=30 {
                let view = overview(&vec![0; count], size);
                for at in 0..count {
                    let (x, y, w) = view.tile(at);
                    assert!(x >= 0.0 && x + w <= size.0, "{count} {at}");
                    assert!(y + w * SHAPE + CAPTION <= size.1, "{count} {at}");
                }
            }
        }
    }

    #[test]
    fn clicks_choose_close_and_look_elsewhere() {
        let mut view = overview(&[0, 1, 0], (1280.0, 760.0));
        let (x, y, w) = view.tile(1);
        let at = |x: f32, y: f32| (x as i16, y as i16);
        let (inside, close) = (at(x + 20.0, y + 60.0), at(x + w - 15.0, y + 15.0));
        assert!(view.point(inside.0, inside.1) && view.selected == 1);
        assert_eq!(view.click(inside.0, inside.1), Action::Redraw);
        assert_eq!(view.release(), Some(Action::ShowWindow(3)));
        assert_eq!(view.release(), None);
        assert_eq!(view.click(close.0, close.1), Action::CloseWindow(3));
        assert_eq!(view.click(5, 755), Action::Close);
        let (x, y, ..) = view.workspace(1);
        let second = at(x + 10.0, y + 10.0);
        assert_eq!(view.click(second.0, second.1), Action::Redraw);
        assert_eq!(view.key(Key::Enter), Some(Action::ShowWindow(2)));
        assert_eq!(view.click(second.0, second.1), Action::GoToWorkspace(1));
        view.key(Key::Character('4'));
        assert_eq!(view.key(Key::Enter), Some(Action::GoToWorkspace(3)));
        assert_eq!(view.key(Key::Character('9')), None);
    }

    #[test]
    fn windows_are_carried_to_workspaces() {
        let mut view = overview(&[0, 1, 0], (1280.0, 760.0));
        let at = |(x, y, ..): (f32, f32, f32, f32)| (x as i16 + 10, y as i16 + 10);
        let (first, third) = (at(view.workspace(0)), at(view.workspace(2)));
        let (x, y, _) = view.tile(0);
        let start = (x as i16 + 20, y as i16 + 60);
        view.click(start.0, start.1);
        assert!(view.is_held() && !view.point(start.0 + 3, start.1));
        assert!(view.point(third.0, third.1));
        assert_eq!(view.release(), Some(Action::MoveWindow(1, 2)));
        // Beside the workspaces nothing happens, and Escape gives up.
        view.click(start.0, start.1);
        view.point(start.0 + 300, start.1 + 100);
        assert_eq!(view.release(), Some(Action::Redraw));
        view.click(start.0, start.1);
        view.point(first.0, first.1);
        assert_eq!(view.key(Key::Escape), Some(Action::Redraw));
        assert_eq!(view.release(), None);
        // The window may close while it is carried.
        view.click(start.0, start.1);
        view.update(sample(&[]));
        assert!(!view.is_held());
        view.update(sample(&[0, 0]));
        view.key(Key::End);
        assert_eq!(view.send(4), Some(Action::MoveWindow(2, 3)));
        assert_eq!(view.send(5), None);
        assert_eq!(view.send(0), None);
    }

    #[test]
    fn arrows_move_in_the_grid() {
        let mut view = overview(&[0; 7], (1280.0, 760.0));
        let columns = view.grid().0;
        assert!(columns > 1 && columns < 7);
        view.key(Key::Down);
        assert_eq!(view.selected, columns);
        view.key(Key::Up);
        view.key(Key::Left);
        assert_eq!(view.selected, 6);
        view.key(Key::Tab);
        assert_eq!(view.selected, 0);
        view.key(Key::End);
        view.update(sample(&[0, 0]));
        assert_eq!(view.selected, 1);
        view.update(Vec::new());
        for key in [Key::Up, Key::Down, Key::Left, Key::Right, Key::End] {
            view.key(key);
        }
        assert_eq!(view.selected, 0);
        let look = Look::new(&Default::default(), None);
        view.update(sample(&[0, 0, 1]));
        view.prepare(&look, None);
        view.draw(&mut Fonts::default(), &look);
        assert!(view.picture().pixels().iter().all(|p| p.is_opaque()));
    }
}
