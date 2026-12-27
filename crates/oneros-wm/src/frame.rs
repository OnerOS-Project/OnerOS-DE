//! Window frames: their shape, what is where on them, and drawing.

use oneros_core::color::Rgb;
use oneros_core::geometry::{Extents, Sides};
use oneros_draw::{Fonts, Icon, Painter as Canvas, TextStyle};
use oneros_x11::{Area, upload};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

use crate::Result;

const BORDER: i32 = 1;
/// How far around a window its edges can be grabbed.
pub const GRIP: i32 = 5;
const TITLE: i32 = 32;
/// Size of the square buttons, and the space to their right.
const BUTTON: i32 = 28;
const MARGIN: i32 = 6;
const RADIUS: i32 = 8;
/// How far along an edge a corner reaches.
const CORNER: i32 = 16;
/// The title bar.
const BAR: Rgb = Rgb::new(0x22, 0x25, 0x2d);
const LINE: Rgb = Rgb::new(0x3a, 0x3e, 0x49);
const TEXT: Rgb = Rgb::new(0xff, 0xff, 0xff);
const MUTED: Rgb = Rgb::new(0xa3, 0xad, 0xbd);
const TITLE_TEXT: TextStyle = TextStyle::medium(14.0);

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
    (width / BUTTON - 1).clamp(1, BUTTONS.len() as i32)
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
    let from_right = (width - MARGIN - 1 - x) / BUTTON;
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
    fonts: Fonts,
    /// Whether the server can cut the corners off.
    rounded: bool,
    /// Pictures are only sent to screens of 24 bits; others show no title.
    pictures: bool,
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
        let gc = conn.generate_id()?;
        let aux = CreateGCAux::new().graphics_exposures(0);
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
        Ok(Self {
            accent,
            gc,
            fonts: Fonts::default(),
            rounded: conn
                .extension_information(shape::X11_EXTENSION_NAME)?
                .is_some(),
            pictures: conn
                .setup()
                .roots
                .iter()
                .any(|screen| screen.root == root && screen.root_depth == 24),
            cursors,
        })
    }

    pub fn cursor(&self, part: Part) -> Cursor {
        self.cursors[cursor_index(part)]
    }

    /// Round the corners of a frame that has edges, and only of such.
    ///
    /// The content reaches into the lower corners. `corners` lies above it and
    /// has the shape of the line there.
    pub fn shape(
        &self,
        conn: &RustConnection,
        frame: Window,
        corners: Window,
        (width, height): (i32, i32),
        extents: Extents,
    ) -> Result<()> {
        if !self.rounded {
            return Ok(());
        }
        let kind = shape::SK::BOUNDING;
        if extents.bottom == 0 || width < 2 * RADIUS || height < 2 * RADIUS {
            conn.shape_mask(shape::SO::SET, kind, frame, 0, 0, x11rb::NONE)?;
            conn.unmap_window(corners)?;
            return Ok(());
        }
        let row = |y: i32, inset: i32, height: i32| Rectangle {
            x: inset as i16,
            y: y as i16,
            width: (width - 2 * inset) as u16,
            height: height as u16,
        };
        let mut rows = Vec::with_capacity(2 * RADIUS as usize + 1);
        rows.extend((0..RADIUS).map(|y| row(y, inset(y), 1)));
        rows.push(row(RADIUS, 0, height - 2 * RADIUS));
        rows.extend((0..RADIUS).rev().map(|y| row(height - 1 - y, inset(y), 1)));
        conn.shape_rectangles(
            shape::SO::SET,
            kind,
            ClipOrdering::YX_BANDED,
            frame,
            0,
            0,
            &rows,
        )?;

        let line: Vec<_> = corner_line()
            .flat_map(|(y, start, length)| {
                [start, width - start - length].map(|x| Rectangle {
                    x: x as i16,
                    y: (RADIUS - 1 - y) as i16,
                    width: length as u16,
                    height: 1,
                })
            })
            .collect();
        let order = ClipOrdering::UNSORTED;
        conn.shape_rectangles(shape::SO::SET, kind, order, corners, 0, 0, &line)?;
        conn.configure_window(
            corners,
            &ConfigureWindowAux::new()
                .y(height - RADIUS)
                .width(width as u32)
                .height(RADIUS as u32),
        )?;
        conn.map_window(corners)?;
        Ok(())
    }

    pub fn draw(
        &mut self,
        conn: &RustConnection,
        (frame, corners): (Window, Window),
        (width, height): (i32, i32),
        look: &Look,
    ) -> Result<()> {
        let extents = look.extents;
        conn.change_window_attributes(
            frame,
            &ChangeWindowAttributesAux::new().background_pixel(pixel(BAR)),
        )?;
        if extents.top == 0 {
            return Ok(());
        }
        let line = if look.active { self.accent } else { LINE };
        if self.pictures
            && let Some(bar) = self.title_bar(width, look, line)
        {
            let area = Area {
                x: 0,
                y: 0,
                width: width as u32,
                height: TITLE as u32,
            };
            upload(conn, frame, self.gc, bar.pixmap(), area)?;
        }
        if extents.bottom == 0 {
            return Ok(());
        }
        let rectangle = |x: i32, y: i32, width: i32, height: i32| Rectangle {
            x: x as i16,
            y: y as i16,
            width: width.max(0) as u16,
            height: height.max(0) as u16,
        };
        let side = height - TITLE;
        conn.change_gc(self.gc, &ChangeGCAux::new().foreground(pixel(line)))?;
        let outline = [
            rectangle(0, TITLE, BORDER, side),
            rectangle(width - BORDER, TITLE, BORDER, side),
            rectangle(0, height - BORDER, width, BORDER),
        ];
        conn.poly_fill_rectangle(frame, self.gc, &outline)?;
        let aux = ChangeWindowAttributesAux::new().background_pixel(pixel(line));
        conn.change_window_attributes(corners, &aux)?;
        conn.clear_area(false, corners, 0, 0, 0, 0)?;
        Ok(())
    }

    /// Title, buttons and the top of the outline.
    fn title_bar(&mut self, width: i32, look: &Look, line: Rgb) -> Option<Canvas> {
        let mut canvas = Canvas::new(1.0, (u32::try_from(width).ok()?, TITLE as u32))?;
        let whole = width as f32;
        canvas.fill(0.0, 0.0, whole, TITLE as f32, BAR);
        canvas.fill(0.0, TITLE as f32 - 1.0, whole, 1.0, LINE);

        let color = if look.active { TEXT } else { MUTED };
        let count = button_count(width);
        let middle = TITLE as f32 / 2.0;
        let start = 12.0;
        let end = (width - MARGIN - count * BUTTON - 8) as f32;
        // Control characters would be drawn as boxes.
        let title: String = look.title.chars().filter(|c| !c.is_control()).collect();
        let used = self.fonts.width(&title, TITLE_TEXT, 1.0);
        if used <= end - start {
            // Centred on the window, but never below the buttons.
            let x = ((whole - used) / 2.0).min(end - used).max(start);
            canvas.text(
                &mut self.fonts,
                &title,
                x.round(),
                middle,
                TITLE_TEXT,
                color,
            );
        } else if end > start + 16.0 {
            let room = end - start;
            canvas.text_within(
                &mut self.fonts,
                &title,
                start,
                middle,
                TITLE_TEXT,
                color,
                room,
            );
        }

        for (index, button) in (1..=count).zip(BUTTONS) {
            // Icons are 10 pixels wide in the middle of a button.
            let x = (width - MARGIN - index * BUTTON + 9) as f32;
            let y = (TITLE / 2 - 5) as f32;
            match button {
                Part::Close => canvas.icon(Icon::Close, x - 3.0, y - 3.0, 16.0, color),
                Part::Maximize if look.maximized => {
                    canvas.fill(x + 3.0, y, 7.0, 1.0, color);
                    canvas.fill(x + 9.0, y, 1.0, 7.0, color);
                    canvas.outline(x, y + 3.0, 7.0, 7.0, 1.0, color);
                }
                Part::Maximize => {
                    canvas.outline(x, y, 10.0, 10.0, 1.0, color);
                    canvas.fill(x, y + 2.0, 10.0, 1.0, color);
                }
                _ => canvas.fill(x, y + 5.0, 10.0, 1.0, color),
            }
        }

        if look.extents.bottom > 0 {
            let radius = RADIUS as f32;
            canvas.fill(radius, 0.0, whole - 2.0 * radius, 1.0, line);
            canvas.fill(0.0, radius, 1.0, TITLE as f32 - radius, line);
            canvas.fill(whole - 1.0, radius, 1.0, TITLE as f32 - radius, line);
            for (y, start, length) in corner_line() {
                let (y, start, length) = (y as f32, start as f32, length as f32);
                canvas.fill(start, y, length, 1.0, line);
                canvas.fill(whole - start - length, y, length, 1.0, line);
            }
        }
        Some(canvas)
    }
}

/// How many pixels the round corner takes off a row, counted from the edge.
fn inset(row: i32) -> i32 {
    let radius = RADIUS as f32;
    let up = radius - row as f32 - 0.5;
    (radius - (radius * radius - up * up).max(0.0).sqrt()).round() as i32
}

/// The line along the corner: row from the edge, first pixel and length.
fn corner_line() -> impl Iterator<Item = (i32, i32, i32)> {
    (0..RADIUS).map(|row| {
        let start = inset(row);
        // Reaches to where the row outside it begins, so that no gap remains.
        let end = if row == 0 { RADIUS } else { inset(row - 1) };
        (row, start, (end - start).max(1))
    })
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
            ((-3, 100), edge(true, false, false, false)),
            ((299, 100), edge(false, true, false, false)),
            ((150, 0), edge(false, false, true, false)),
            ((150, 203), edge(false, false, false, true)),
            ((10, 199), edge(true, false, false, true)),
            ((301, 5), edge(false, true, true, false)),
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

    #[test]
    fn corners_are_round_and_their_line_has_no_gaps() {
        let insets: Vec<i32> = (0..RADIUS).map(inset).collect();
        assert!(insets.is_sorted_by(|a, b| a >= b), "{insets:?}");
        assert!(insets[0] >= 4 && insets[RADIUS as usize - 1] == 0);
        let mut below = RADIUS;
        for (row, start, length) in corner_line() {
            assert_eq!(start, inset(row));
            assert!(start + length >= below, "row {row}");
            below = start;
        }
    }
}
