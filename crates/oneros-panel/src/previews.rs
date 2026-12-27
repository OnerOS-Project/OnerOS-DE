//! Small pictures of an application's windows above the dock.

use std::rc::Rc;

use oneros_draw::{Fonts, Icon, NORMAL, Painter, Pixmap, STRONG};
use oneros_x11::Backdrop;

use crate::capture::SIZE;
use crate::look::{Look, SOFT, TEXT};

const PADDING: f32 = 8.0;
const INNER: f32 = 6.0;
const TITLE: f32 = 26.0;
const TILE: (f32, f32) = (SIZE.0 + 2.0 * INNER, SIZE.1 + TITLE + 2.0 * INNER);
const CLOSE: f32 = 24.0;
pub const RADIUS: f32 = 12.0;

/// One window.
pub struct Preview {
    pub window: u32,
    pub title: String,
    pub active: bool,
    /// Missing if the window was never seen in front.
    pub picture: Option<Rc<Pixmap>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Show(u32),
    Close(u32),
}

pub struct Previews {
    painter: Painter,
    scale: f32,
    size: (f32, f32),
    windows: Vec<Preview>,
    icon: Icon,
    hover: Option<Hit>,
}

impl Previews {
    /// `room` is the logical width of the screen. Windows beyond it are left out.
    pub fn new(
        scale: f32,
        room: f32,
        icon: Option<Icon>,
        mut windows: Vec<Preview>,
    ) -> Option<Self> {
        let fitting = ((room - 4.0 * PADDING) / TILE.0).max(1.0) as usize;
        windows.truncate(fitting);
        if windows.is_empty() {
            return None;
        }
        let size = (
            windows.len() as f32 * TILE.0 + 2.0 * PADDING,
            TILE.1 + 2.0 * PADDING,
        );
        let pixels = |v: f32| (v * scale).round() as u32;
        Some(Self {
            painter: Painter::new(scale, (pixels(size.0), pixels(size.1)))?,
            scale,
            size,
            windows,
            icon: icon.unwrap_or(Icon::Window),
            hover: None,
        })
    }

    pub fn picture(&self) -> &Pixmap {
        self.painter.pixmap()
    }

    pub fn shows(&self, window: u32) -> bool {
        self.windows.iter().any(|preview| preview.window == window)
    }

    fn hit(&self, x: i16, y: i16) -> Option<Hit> {
        let x = f32::from(x) / self.scale - PADDING;
        let y = f32::from(y) / self.scale - PADDING;
        if x < 0.0 || !(0.0..TILE.1).contains(&y) {
            return None;
        }
        let window = self.windows.get((x / TILE.0) as usize)?.window;
        let close = x % TILE.0 >= TILE.0 - INNER - CLOSE && y < INNER + TITLE;
        Some(if close {
            Hit::Close(window)
        } else {
            Hit::Show(window)
        })
    }

    /// The pointer moved, or left if there is no position. Returns whether to
    /// draw.
    pub fn point(&mut self, at: Option<(i16, i16)>) -> bool {
        let hover = at.and_then(|(x, y)| self.hit(x, y));
        let changed = hover != self.hover;
        self.hover = hover;
        changed
    }

    pub fn click(&self, x: i16, y: i16) -> Option<Hit> {
        self.hit(x, y)
    }

    pub fn prepare(&mut self, look: &Look, backdrop: Option<&Backdrop>) {
        look.floating(&mut self.painter, self.size, RADIUS, look.sheet, backdrop);
        self.painter.keep_as_base();
    }

    pub fn draw(&mut self, fonts: &mut Fonts, look: &Look) {
        let painter = &mut self.painter;
        painter.clear(0.0, 0.0, self.size.0, self.size.1);
        for (index, preview) in self.windows.iter().enumerate() {
            let (x, y) = (PADDING + index as f32 * TILE.0, PADDING);
            let close = self.hover == Some(Hit::Close(preview.window));
            let hovered = close || self.hover == Some(Hit::Show(preview.window));
            if hovered {
                painter.rounded(x, y, TILE.0, TILE.1, 8.0, look.highlight);
            }
            let (left, middle) = (x + INNER, y + INNER + TITLE / 2.0 - 2.0);
            let style = if preview.active { STRONG } else { NORMAL };
            let room = SIZE.0 - CLOSE - 4.0;
            painter.text_within(fonts, &preview.title, left + 2.0, middle, style, TEXT, room);
            if hovered {
                let button = left + SIZE.0 - CLOSE;
                if close {
                    painter.rounded(button, middle - 12.0, CLOSE, CLOSE, 6.0, look.line);
                }
                painter.icon(Icon::Close, button + 5.0, middle - 7.0, 14.0, TEXT);
            }

            let top = y + INNER + TITLE;
            let (center, half) = (left + SIZE.0 / 2.0, top + SIZE.1 / 2.0);
            if let Some(picture) = &preview.picture {
                let width = (picture.width() as f32 / self.scale).min(SIZE.0);
                let height = (picture.height() as f32 / self.scale).min(SIZE.1);
                let (x, y) = (center - width / 2.0, half - height / 2.0);
                painter.thumbnail(x, y, width, height, 4.0, picture);
                let line = if preview.active {
                    look.accent.into()
                } else {
                    look.line
                };
                painter.outline(x, y, width, height, 4.0, line);
            } else {
                painter.rounded(left, top, SIZE.0, SIZE.1, 4.0, look.field);
                painter.icon(self.icon, center - 16.0, half - 16.0, 32.0, SOFT);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn previews(count: u32, room: f32) -> Option<Previews> {
        let windows = (1..=count)
            .map(|window| Preview {
                window,
                title: "Okno".to_owned(),
                active: window == 1,
                picture: Pixmap::new(100 * window, 125).map(Rc::new),
            })
            .collect();
        Previews::new(1.0, room, None, windows)
    }

    #[test]
    fn finds_windows_and_their_close_buttons() {
        let previews = previews(3, 1280.0).unwrap();
        let second = (PADDING + TILE.0 + 40.0) as i16;
        assert_eq!(previews.click(second, 80), Some(Hit::Show(2)));
        let corner = (PADDING + 2.0 * TILE.0 - INNER - 5.0) as i16;
        assert_eq!(previews.click(corner, 24), Some(Hit::Close(2)));
        assert_eq!(previews.click(corner, 80), Some(Hit::Show(2)));
        for outside in [(2, 80), (second, 3), (2000, 80), (second, 500)] {
            assert_eq!(previews.click(outside.0, outside.1), None);
        }
    }

    #[test]
    fn stays_on_the_screen() {
        let mut few = previews(9, 800.0).unwrap();
        assert!(few.size.0 <= 800.0 && few.windows.len() == 3);
        assert!(few.shows(3) && !few.shows(4));
        few.point(Some((50, 50)));
        let look = Look::new(&Default::default(), None);
        few.prepare(&look, None);
        few.draw(&mut Fonts::default(), &look);
        assert!(few.picture().pixels().iter().all(|p| p.is_opaque()));
        assert_eq!(previews(2, 100.0).unwrap().windows.len(), 1);
        assert!(previews(0, 800.0).is_none());
    }
}
