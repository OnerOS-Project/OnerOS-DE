//! Window frames: their shape, what is where on them, and drawing.

use oneros_core::color::Rgb;
use oneros_core::geometry::{Extents, Sides};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

use crate::Result;

const BORDER: i32 = 4;
const TITLE: i32 = 24;
/// How far along an edge a corner reaches.
const CORNER: i32 = 16;
const INACTIVE: Rgb = Rgb::new(0x33, 0x33, 0x33);

pub const NORMAL: Extents = Extents {
    left: BORDER,
    right: BORDER,
    top: TITLE,
    bottom: BORDER,
};
/// Maximized windows need no edges to grab.
pub const MAXIMIZED: Extents = Extents {
    left: 0,
    right: 0,
    top: TITLE,
    bottom: 0,
};
pub const NONE: Extents = Extents {
    left: 0,
    right: 0,
    top: 0,
    bottom: 0,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Title,
    Minimize,
    Maximize,
    Close,
    Edge(Sides),
    Nothing,
}

/// Buttons from the right. Narrow windows show only the first ones.
const BUTTONS: [Part; 3] = [Part::Close, Part::Maximize, Part::Minimize];

fn button_count(width: i32) -> i32 {
    (width / TITLE - 1).clamp(1, BUTTONS.len() as i32)
}

/// What lies at a position on a frame of the given size.
pub fn part_at((x, y): (i32, i32), (width, height): (i32, i32), extents: Extents) -> Part {
    if extents.top == 0 {
        return Part::Nothing;
    }
    if extents.bottom > 0 {
        let on_edge = x < BORDER || x >= width - BORDER || y < BORDER || y >= height - BORDER;
        if on_edge {
            // Near a corner, an edge moves both of its sides.
            return Part::Edge(Sides {
                left: x < CORNER,
                right: x >= width - CORNER,
                top: y < CORNER,
                bottom: y >= height - CORNER,
            });
        }
    }
    if y >= extents.top {
        return Part::Nothing;
    }
    let from_right = (width - extents.right - 1 - x) / TITLE;
    if from_right < button_count(width) {
        BUTTONS[from_right.max(0) as usize]
    } else {
        Part::Title
    }
}

/// Cursors and drawing resources shared by all frames.
pub struct Painter {
    /// Background of the active window's frame.
    pub accent: Rgb,
    gc: Gcontext,
    /// Whether the font covers Unicode rather than only Latin-1.
    unicode: bool,
    character_width: i32,
    baseline: i32,
    /// The normal pointer first, then one for each direction of resizing.
    cursors: [Cursor; 9],
}

/// Glyphs of the standard X11 cursor font, in the order of [`cursor_index`].
const CURSOR_GLYPHS: [u16; 9] = [68, 134, 14, 138, 16, 12, 70, 96, 136];

fn cursor_index(part: Part) -> usize {
    let Part::Edge(sides) = part else { return 0 };
    match (sides.left, sides.right, sides.top, sides.bottom) {
        (true, _, true, _) => 1,
        (_, true, _, true) => 2,
        (true, _, _, true) => 5,
        (_, true, true, _) => 8,
        (_, _, true, _) => 3,
        (_, _, _, true) => 4,
        (true, ..) => 6,
        (_, true, ..) => 7,
        _ => 0,
    }
}

/// Everything besides its width that decides how a frame is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    pub extents: Extents,
    pub title: String,
    pub active: bool,
    pub maximized: bool,
}

pub fn pixel(color: Rgb) -> u32 {
    u32::from_be_bytes([0, color.r, color.g, color.b])
}

impl Painter {
    pub fn new(conn: &RustConnection, root: Window, accent: Rgb) -> Result<Self> {
        let font = conn.generate_id()?;
        let unicode = conn
            .open_font(
                font,
                b"-misc-fixed-medium-r-normal--13-*-*-*-*-*-iso10646-1",
            )?
            .check()
            .is_ok();
        if !unicode {
            conn.open_font(font, b"fixed")?.check()?;
        }
        let metrics = conn.query_font(font)?.reply()?;
        let gc = conn.generate_id()?;
        let aux = CreateGCAux::new().font(font).graphics_exposures(0);
        conn.create_gc(gc, root, &aux)?;

        let cursor_font = conn.generate_id()?;
        conn.open_font(cursor_font, b"cursor")?;
        let mut cursors = [x11rb::NONE; 9];
        for (cursor, glyph) in cursors.iter_mut().zip(CURSOR_GLYPHS) {
            *cursor = conn.generate_id()?;
            let (white, black) = (u16::MAX, 0);
            conn.create_glyph_cursor(
                *cursor,
                cursor_font,
                cursor_font,
                glyph,
                glyph + 1,
                white,
                white,
                white,
                black,
                black,
                black,
            )?;
        }
        conn.close_font(cursor_font)?;
        let height = i32::from(metrics.font_ascent) + i32::from(metrics.font_descent);
        Ok(Self {
            accent,
            gc,
            unicode,
            character_width: i32::from(metrics.max_bounds.character_width).max(1),
            baseline: (TITLE - height) / 2 + i32::from(metrics.font_ascent),
            cursors,
        })
    }

    pub fn cursor(&self, part: Part) -> Cursor {
        self.cursors[cursor_index(part)]
    }

    pub fn draw(
        &self,
        conn: &RustConnection,
        frame: Window,
        width: i32,
        look: &Look,
    ) -> Result<()> {
        let extents = look.extents;
        let background = if look.active { self.accent } else { INACTIVE };
        conn.change_window_attributes(
            frame,
            &ChangeWindowAttributesAux::new().background_pixel(pixel(background)),
        )?;
        conn.clear_area(false, frame, 0, 0, 0, 0)?;
        if extents.top == 0 {
            return Ok(());
        }
        conn.change_gc(
            self.gc,
            &ChangeGCAux::new()
                .foreground(pixel(background.foreground()))
                .background(pixel(background)),
        )?;

        let buttons = button_count(width);
        let left = extents.left + 6;
        let room = width - extents.right - buttons * TITLE - left - 4;
        let text = shorten(
            &look.title,
            (room / self.character_width).clamp(0, 255) as usize,
        );
        let baseline = self.baseline as i16;
        if self.unicode {
            conn.image_text16(frame, self.gc, left as i16, baseline, &text)?;
        } else {
            let latin: Vec<u8> = text
                .iter()
                .map(|c| if c.byte1 == 0 { c.byte2 } else { b'?' })
                .collect();
            conn.image_text8(frame, self.gc, left as i16, baseline, &latin)?;
        }

        for (index, button) in (1..=buttons).zip(BUTTONS) {
            // Icons are 9 pixels wide in the middle of a square button.
            let x = (width - extents.right - index * TITLE + 7) as i16;
            let y = 7i16;
            let line = |x1, y1, x2, y2| Segment {
                x1: x + x1,
                y1: y + y1,
                x2: x + x2,
                y2: y + y2,
            };
            let rectangle = |dx, dy, side| Rectangle {
                x: x + dx,
                y: y + dy,
                width: side,
                height: side,
            };
            match button {
                Part::Close => {
                    let cross = [line(0, 0, 9, 9), line(0, 9, 9, 0)];
                    conn.poly_segment(frame, self.gc, &cross)?;
                }
                Part::Maximize if look.maximized => {
                    conn.poly_segment(frame, self.gc, &[line(3, 0, 9, 0), line(9, 0, 9, 6)])?;
                    conn.poly_rectangle(frame, self.gc, &[rectangle(0, 3, 6)])?;
                }
                Part::Maximize => {
                    conn.poly_rectangle(frame, self.gc, &[rectangle(0, 0, 9)])?;
                }
                _ => {
                    conn.poly_segment(frame, self.gc, &[line(0, 9, 9, 9)])?;
                }
            }
        }
        Ok(())
    }
}

/// The title as two-byte characters, cut to `limit` of them.
fn shorten(title: &str, limit: usize) -> Vec<Char2b> {
    title
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| {
            // Core X11 text only reaches the Basic Multilingual Plane.
            let [byte1, byte2] = u16::try_from(u32::from(c))
                .unwrap_or(u16::from(b'?'))
                .to_be_bytes();
            Char2b { byte1, byte2 }
        })
        .take(limit)
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (i32, i32) = (300, 200);

    fn edge(left: bool, right: bool, top: bool, bottom: bool) -> Part {
        Part::Edge(Sides {
            left,
            right,
            top,
            bottom,
        })
    }

    #[test]
    fn finds_the_parts_of_a_frame() {
        for (position, expected) in [
            ((100, 12), Part::Title),
            ((295 - 12, 12), Part::Close),
            ((295 - 36, 12), Part::Maximize),
            ((295 - 60, 12), Part::Minimize),
            ((150, 100), Part::Nothing),
            ((1, 100), edge(true, false, false, false)),
            ((298, 100), edge(false, true, false, false)),
            ((150, 1), edge(false, false, true, false)),
            ((150, 198), edge(false, false, false, true)),
            ((10, 198), edge(true, false, false, true)),
            ((298, 5), edge(false, true, true, false)),
        ] {
            assert_eq!(part_at(position, SIZE, NORMAL), expected, "{position:?}");
        }
    }

    #[test]
    fn maximized_windows_have_no_edges() {
        // The top right pixel closes the window, so that it is easy to hit.
        assert_eq!(part_at((299, 0), SIZE, MAXIMIZED), Part::Close);
        assert_eq!(part_at((0, 0), SIZE, MAXIMIZED), Part::Title);
        assert_eq!(part_at((5, 5), SIZE, NONE), Part::Nothing);
    }

    #[test]
    fn narrow_windows_keep_the_close_button() {
        assert_eq!(part_at((60 - 10, 12), (60, 50), NORMAL), Part::Close);
        assert_eq!(part_at((20, 12), (60, 50), NORMAL), Part::Title);
    }

    #[test]
    fn every_edge_has_its_own_cursor() {
        let edges = [
            edge(true, false, true, false),
            edge(false, false, true, false),
            edge(false, true, true, false),
            edge(true, false, false, false),
            edge(false, true, false, false),
            edge(true, false, false, true),
            edge(false, false, false, true),
            edge(false, true, false, true),
        ];
        let mut indices: Vec<_> = edges.into_iter().map(cursor_index).collect();
        indices.sort_unstable();
        assert_eq!(indices, (1..=8).collect::<Vec<_>>());
    }
}
