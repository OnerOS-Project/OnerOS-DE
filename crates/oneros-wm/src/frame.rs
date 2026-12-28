//! Window frames: their shape, what is where on them, and drawing.

use oneros_core::appearance::{Appearance, Frames};
use oneros_core::color::Rgb;
use oneros_core::geometry::{Extents, Rect, Sides};
use oneros_draw::{Fonts, Icon, Painter as Canvas, TextStyle};
use oneros_x11::{Area, coverage, inset, round_corners, upload};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

use crate::Result;

/// Thickness of the line in large and small frames.
const BORDERS: (i32, i32) = (2, 1);
/// How far around a window its edges can be grabbed.
pub const GRIP: i32 = 5;
/// Height of the title bar, line included.
const TITLES: (i32, i32) = (32, 24);
/// This much of a window always stays on the screen.
pub const REACH: i32 = TITLES.0;
/// Space to the right of the buttons.
const MARGIN: i32 = 6;
const RADIUS: i32 = 8;
/// How far along an edge a corner reaches.
const CORNER: i32 = 16;
/// The title bar.
const BAR: Rgb = Rgb::new(0x22, 0x25, 0x2d);
const LINE: Rgb = Rgb::new(0x3a, 0x3e, 0x49);
const TEXT: Rgb = Rgb::new(0xff, 0xff, 0xff);
const MUTED: Rgb = Rgb::new(0xa3, 0xad, 0xbd);

const NONE: Extents = Extents {
    left: 0,
    right: 0,
    top: 0,
    bottom: 0,
};

/// Which frames, and how large.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kind {
    frames: Frames,
    percent: u16,
}

impl Kind {
    pub fn new(look: &Appearance) -> Self {
        Self {
            frames: look.frames,
            percent: look.percent(),
        }
    }

    fn scale(self) -> f32 {
        f32::from(self.percent) / 100.0
    }

    fn pixels(self, logical: i32) -> i32 {
        logical * i32::from(self.percent) / 100
    }
}

/// What we draw around a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decoration {
    Full,
    Line,
    None,
}

impl Decoration {
    pub fn extents(self, kind: Kind, maximized: bool) -> Extents {
        let (border, title) = match kind.frames {
            Frames::Large => (BORDERS.0, TITLES.0),
            Frames::Small => (BORDERS.1, TITLES.1),
            Frames::None => (0, TITLES.0),
        };
        // The corners do not grow, and the line has to fit into them.
        let (border, title) = (kind.pixels(border).min(4), kind.pixels(title));
        // Maximized windows need no edges to grab.
        let border = if maximized { 0 } else { border };
        let top = match self {
            Self::Full => title,
            Self::Line => border,
            Self::None => return NONE,
        };
        Extents {
            left: border,
            right: border,
            top,
            bottom: border,
        }
    }
}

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

/// Whether there is a title bar, and not only the line.
fn has_title(extents: Extents) -> bool {
    extents.top > RADIUS
}

/// Size of the square buttons.
fn button_size(extents: Extents) -> i32 {
    extents.top - 4
}

fn button_count(width: i32, button: i32) -> i32 {
    (width / button - 1).clamp(1, BUTTONS.len() as i32)
}

/// What lies at a position on a frame of the given size.
pub fn part_at((x, y): (i32, i32), (width, height): (i32, i32), extents: Extents) -> Part {
    // Only the grip reaches beyond the frame.
    let outside = x < 0 || x >= width || y < 0 || y >= height;
    if extents.top == 0 && !outside {
        return Part::Nothing;
    }
    if extents.bottom > 0 || outside {
        let border = extents.left;
        let on_edge = x < border || x >= width - border || y < border || y >= height - border;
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
    let button = button_size(extents);
    let from_right = (width - MARGIN - 1 - x) / button;
    if from_right < button_count(width, button) {
        BUTTONS[from_right.max(0) as usize]
    } else {
        Part::Title
    }
}

/// Cursors and drawing resources shared by all frames.
pub struct Painter {
    /// Background of the active window's frame.
    pub accent: Rgb,
    pub kind: Kind,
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
    /// Whether the corners are round.
    pub round: bool,
    pub around: Around,
}

pub fn pixel(color: Rgb) -> u32 {
    u32::from_be_bytes([0, color.r, color.g, color.b])
}

impl Painter {
    pub fn new(conn: &RustConnection, root: Window, look: &Appearance) -> Result<Self> {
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
            accent: look.accent(),
            kind: Kind::new(look),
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

    /// Round the corners of a frame, or make them square again.
    ///
    /// The content reaches into the lower corners, and into the upper ones if we
    /// draw no title. `corners` lie above it and show the line there.
    pub fn shape(
        &self,
        conn: &RustConnection,
        frame: Window,
        [upper, lower]: [Window; 2],
        (width, height): (i32, i32),
        extents: Extents,
        round: bool,
    ) -> Result<()> {
        if !self.rounded {
            return Ok(());
        }
        let kind = shape::SK::BOUNDING;
        if !round || width < 2 * RADIUS || height < 2 * RADIUS {
            conn.shape_mask(shape::SO::SET, kind, frame, 0, 0, x11rb::NONE)?;
            conn.unmap_window(upper)?;
            conn.unmap_window(lower)?;
            return Ok(());
        }
        round_corners(conn, frame, (width, height), RADIUS)?;
        let line = |upper: bool| -> Vec<_> {
            let rows = (0..RADIUS).flat_map(|y| {
                let row = if upper { y } else { RADIUS - 1 - y };
                let (start, end) = drawn_part(row, extents.left);
                [start, width - end].map(|x| Rectangle {
                    x: x as i16,
                    y: y as i16,
                    width: (end - start) as u16,
                    height: 1,
                })
            });
            rows.collect()
        };
        for (corners, is_upper, y) in [(upper, true, 0), (lower, false, height - RADIUS)] {
            if is_upper && has_title(extents) {
                conn.unmap_window(corners)?;
                continue;
            }
            let (order, line) = (ClipOrdering::UNSORTED, line(is_upper));
            conn.shape_rectangles(shape::SO::SET, kind, order, corners, 0, 0, &line)?;
            conn.configure_window(
                corners,
                &ConfigureWindowAux::new()
                    .y(y)
                    .width(width as u32)
                    .height(RADIUS as u32),
            )?;
            conn.map_window(corners)?;
        }
        Ok(())
    }

    pub fn draw(
        &mut self,
        conn: &RustConnection,
        (frame, [upper, lower]): (Window, [Window; 2]),
        (width, height): (i32, i32),
        look: &Look,
    ) -> Result<()> {
        let extents = look.extents;
        conn.change_window_attributes(
            frame,
            &ChangeWindowAttributesAux::new().background_pixel(pixel(BAR)),
        )?;
        if extents.top == 0 && !look.round {
            return Ok(());
        }
        let (border, title) = (extents.left, extents.top);
        let line = match border {
            // Also where nothing is known about what lies behind a corner.
            0 => BAR,
            _ if look.active => self.accent,
            _ => LINE,
        };
        let has_title = has_title(extents);
        if has_title
            && self.pictures
            && let Some(bar) = self.title_bar(width, look, line)
        {
            let area = Area {
                x: 0,
                y: 0,
                width: width as u32,
                height: title as u32,
            };
            upload(conn, frame, self.gc, bar.pixmap(), area)?;
        }
        if !look.round {
            return Ok(());
        }
        let rectangle = |x: i32, y: i32, width: i32, height: i32| Rectangle {
            x: x as i16,
            y: y as i16,
            width: width.max(0) as u16,
            height: height.max(0) as u16,
        };
        let top = if has_title { title } else { 0 };
        let side = height - top;
        conn.change_gc(self.gc, &ChangeGCAux::new().foreground(pixel(line)))?;
        let outline = [
            rectangle(0, top, border, side),
            rectangle(width - border, top, border, side),
            rectangle(0, height - border, width, border),
            rectangle(0, 0, width, if has_title { 0 } else { border }),
        ];
        conn.poly_fill_rectangle(frame, self.gc, &outline)?;
        if self.pictures {
            let [a, b, c, d] = &look.around.0;
            self.draw_corners(conn, lower, false, (width, border), line, [c, d])?;
            if !has_title {
                self.draw_corners(conn, upper, true, (width, border), line, [a, b])?;
            }
        }
        Ok(())
    }

    /// A picture that the server shows by itself whenever it has to.
    fn draw_corners(
        &self,
        conn: &RustConnection,
        corners: Window,
        upper: bool,
        (width, border): (i32, i32),
        line: Rgb,
        around: [&Corner; 2],
    ) -> Result<()> {
        let Some(mut canvas) = Canvas::new(1.0, (width as u32, RADIUS as u32)) else {
            return Ok(());
        };
        canvas.fill(0.0, 0.0, width as f32, RADIUS as f32, line);
        for (side, corner) in around.into_iter().enumerate() {
            for (x, y) in square() {
                let color = corner.mix(x, y, line, border);
                let across = if side == 0 { x } else { width - 1 - x };
                let down = if upper { y } else { RADIUS - 1 - y };
                canvas.fill(across as f32, down as f32, 1.0, 1.0, color);
            }
        }
        let pixmap = conn.generate_id()?;
        conn.create_pixmap(24, pixmap, corners, width as u16, RADIUS as u16)?;
        let area = Area {
            x: 0,
            y: 0,
            width: width as u32,
            height: RADIUS as u32,
        };
        upload(conn, pixmap, self.gc, canvas.pixmap(), area)?;
        let aux = ChangeWindowAttributesAux::new().background_pixmap(pixmap);
        conn.change_window_attributes(corners, &aux)?;
        conn.free_pixmap(pixmap)?;
        conn.clear_area(false, corners, 0, 0, 0, 0)?;
        Ok(())
    }

    /// Look at the screen around the corners of a visible window, so that their
    /// edge can be mixed with it. The pixels that are cut off show what lies
    /// behind.
    pub fn look_around(
        &self,
        conn: &RustConnection,
        root: Window,
        screen: (i32, i32),
        rect: Rect,
    ) -> Result<Around> {
        let mut around = Around::default();
        if !self.pictures || !self.rounded {
            return Ok(around);
        }
        let places = [
            (rect.x, rect.y),
            (rect.right() - RADIUS, rect.y),
            (rect.x, rect.bottom() - RADIUS),
            (rect.right() - RADIUS, rect.bottom() - RADIUS),
        ];
        let mut requests = Vec::new();
        for (x, y) in places {
            let on_screen = x >= 0 && y >= 0 && x + RADIUS <= screen.0 && y + RADIUS <= screen.1;
            requests.push(if on_screen {
                let (size, format) = (RADIUS as u16, ImageFormat::Z_PIXMAP);
                let (x, y) = (x as i16, y as i16);
                Some(conn.get_image(format, root, x, y, size, size, u32::MAX)?)
            } else {
                None
            });
        }
        let little = conn.setup().image_byte_order == ImageOrder::LSB_FIRST;
        for (index, request) in requests.into_iter().enumerate() {
            let Some(Ok(image)) = request.map(|r| r.reply()) else {
                continue;
            };
            let (right, bottom) = (index % 2 == 1, index >= 2);
            // Coordinates from here on count from the corner.
            let at = |x: i32, y: i32| {
                let x = if right { RADIUS - 1 - x } else { x };
                let y = if bottom { RADIUS - 1 - y } else { y };
                let start = ((y * RADIUS + x) * 4) as usize;
                let part = image.data.get(start..start + 4)?;
                Some(if little {
                    Rgb::new(part[2], part[1], part[0])
                } else {
                    Rgb::new(part[1], part[2], part[3])
                })
            };
            let corner = &mut around.0[index];
            for (place, (x, y)) in corner.behind.iter_mut().zip(square()) {
                // The nearest pixel outside, on the way to the corner.
                *place = (0..RADIUS)
                    .map(|step| (x - step, y - step))
                    .find(|(x, y)| *x < 0 || *y < 0 || *x < inset(*y, RADIUS))
                    .and_then(|(x, y)| at(x.max(0), y.max(0)));
            }
            // At the lower corners the line also borders on the content. Above, it
            // borders on a title bar: ours, or one that has its colour from us.
            if bottom {
                corner.content = at(RADIUS - 1, RADIUS - 1);
            }
        }
        Ok(around)
    }

    /// Title, buttons and the top of the outline.
    fn title_bar(&mut self, width: i32, look: &Look, line: Rgb) -> Option<Canvas> {
        let (border, title_height) = (look.extents.left, look.extents.top);
        let button_size = button_size(look.extents);
        let scale = self.kind.scale();
        let size = if self.kind.frames == Frames::Small {
            12.0
        } else {
            14.0
        };
        let style = TextStyle::medium(size * scale);
        let mut canvas = Canvas::new(1.0, (u32::try_from(width).ok()?, title_height as u32))?;
        let whole = width as f32;
        canvas.fill(0.0, 0.0, whole, title_height as f32, BAR);
        canvas.fill(0.0, title_height as f32 - 1.0, whole, 1.0, LINE);

        let color = if look.active { TEXT } else { MUTED };
        let count = button_count(width, button_size);
        let middle = title_height as f32 / 2.0;
        let start = 12.0;
        let end = (width - MARGIN - count * button_size - 8) as f32;
        // Control characters would be drawn as boxes.
        let title: String = look.title.chars().filter(|c| !c.is_control()).collect();
        let used = self.fonts.width(&title, style, 1.0);
        if used <= end - start {
            // Centred on the window, but never below the buttons.
            let x = ((whole - used) / 2.0).min(end - used).max(start);
            canvas.text(&mut self.fonts, &title, x.round(), middle, style, color);
        } else if end > start + 16.0 {
            let room = end - start;
            canvas.text_within(&mut self.fonts, &title, start, middle, style, color, room);
        }

        for (index, button) in (1..=count).zip(BUTTONS) {
            // Icons are 10 logical pixels wide in the middle of a button.
            let wide = (10.0 * scale).round();
            let line = scale.floor();
            let x = (width - MARGIN - index * button_size) as f32;
            let x = x + ((button_size as f32 - wide) / 2.0).floor();
            let y = (title_height / 2) as f32 - (wide / 2.0).floor();
            match button {
                Part::Close => {
                    let edge = 3.0 * scale;
                    canvas.icon(Icon::Close, x - edge, y - edge, 16.0 * scale, color);
                }
                Part::Maximize if look.maximized => {
                    let (back, side) = ((3.0 * scale).round(), (7.0 * scale).round());
                    canvas.fill(x + back, y, side, line, color);
                    canvas.fill(x + wide - line, y, line, side, color);
                    canvas.outline(x, y + back, side, side, line, color);
                }
                Part::Maximize => {
                    canvas.outline(x, y, wide, wide, line, color);
                    canvas.fill(x, y + 2.0 * line, wide, line, color);
                }
                _ => canvas.fill(x, y + (wide / 2.0).floor(), wide, line, color),
            }
        }

        if look.round {
            let (radius, thick) = (RADIUS as f32, border as f32);
            canvas.fill(radius, 0.0, whole - 2.0 * radius, thick, line);
            canvas.fill(0.0, radius, thick, title_height as f32 - radius, line);
            canvas.fill(
                whole - thick,
                radius,
                thick,
                title_height as f32 - radius,
                line,
            );
            for (side, corner) in look.around.0[..2].iter().enumerate() {
                for (x, y) in square() {
                    let across = if side == 0 { x } else { width - 1 - x };
                    let color = corner.mix(x, y, line, border);
                    canvas.fill(across as f32, y as f32, 1.0, 1.0, color);
                }
            }
        }
        Some(canvas)
    }
}

/// The pixels of a corner, row by row, counted from the corner itself.
fn square() -> impl Iterator<Item = (i32, i32)> {
    (0..RADIUS * RADIUS).map(|n| (n % RADIUS, n / RADIUS))
}

/// First pixel and end of the line in a row of a corner.
fn drawn_part(row: i32, border: i32) -> (i32, i32) {
    let end = (0..RADIUS)
        .rev()
        .find(|x| coverage(x - border, row - border, RADIUS - border) < 1.0)
        .map_or(border, |x| x + 1);
    (inset(row, RADIUS), end)
}

/// Colours around one corner of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Corner {
    /// What lies behind each pixel of [`square`], where the screen shows it.
    behind: [Option<Rgb>; (RADIUS * RADIUS) as usize],
    /// The content of the window; the title bar if there is none.
    content: Option<Rgb>,
}

impl Default for Corner {
    fn default() -> Self {
        Self {
            behind: [None; (RADIUS * RADIUS) as usize],
            content: None,
        }
    }
}

impl Corner {
    /// Colour of a pixel, with the line smoothed on both sides.
    fn mix(&self, x: i32, y: i32, line: Rgb, border: i32) -> Rgb {
        let outside = self.behind[(y * RADIUS + x) as usize].unwrap_or(line);
        let inside = self.content.unwrap_or(BAR);
        let window = coverage(x, y, RADIUS);
        let content = coverage(x - border, y - border, RADIUS - border);
        // The content's share is taken of the part that the window covers.
        let share = if window > 0.0 { content / window } else { 0.0 };
        inside
            .over(line, f64::from(share.min(1.0)))
            .over(outside, f64::from(window))
    }
}

/// Colours around the corners: upper left, upper right, lower left, lower right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Around([Corner; 4]);

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(frames: Frames) -> Kind {
        Kind {
            frames,
            percent: 100,
        }
    }

    const SIZE: (i32, i32) = (300, 200);
    const BORDER: i32 = BORDERS.0;

    fn normal() -> Extents {
        Decoration::Full.extents(kind(Frames::Large), false)
    }

    fn maximized() -> Extents {
        Decoration::Full.extents(kind(Frames::Large), true)
    }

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
            ((298, 100), edge(false, true, false, false)),
            ((150, 1), edge(false, false, true, false)),
            ((150, 203), edge(false, false, false, true)),
            ((10, 198), edge(true, false, false, true)),
            ((301, 5), edge(false, true, true, false)),
        ] {
            assert_eq!(part_at(position, SIZE, normal()), expected, "{position:?}");
        }
    }

    #[test]
    fn maximized_windows_have_no_edges() {
        // The top right pixel closes the window, so that it is easy to hit.
        assert_eq!(part_at((299, 0), SIZE, maximized()), Part::Close);
        assert_eq!(part_at((0, 0), SIZE, maximized()), Part::Title);
        assert_eq!(part_at((5, 5), SIZE, NONE), Part::Nothing);
        // Windows without a line are resized from the outside.
        let left = edge(true, false, false, false);
        assert_eq!(part_at((-1, 100), SIZE, NONE), left);
    }

    #[test]
    fn small_frames_have_the_same_parts() {
        let small = Decoration::Full.extents(kind(Frames::Small), false);
        assert!(small.top < normal().top && small.left == 1);
        assert_eq!(part_at((299 - MARGIN - 5, 12), SIZE, small), Part::Close);
        assert_eq!(
            part_at((299 - MARGIN - 25, 12), SIZE, small),
            Part::Maximize
        );
        assert_eq!(part_at((100, 23), SIZE, small), Part::Title);
        assert_eq!(part_at((100, 24), SIZE, small), Part::Nothing);
        assert_eq!(
            part_at((0, 100), SIZE, small),
            edge(true, false, false, false)
        );
        // Without the line, the title bar stays.
        let bare = Decoration::Full.extents(kind(Frames::None), false);
        assert_eq!((bare.top, bare.left, bare.bottom), (normal().top, 0, 0));
        assert_eq!(part_at((0, 10), SIZE, bare), Part::Title);
        assert_eq!(Decoration::Line.extents(kind(Frames::None), false), NONE);
    }

    #[test]
    fn a_line_alone_is_only_an_edge() {
        let extents = Decoration::Line.extents(kind(Frames::Large), false);
        assert_eq!(
            part_at((100, 1), SIZE, extents),
            edge(false, false, true, false)
        );
        assert_eq!(part_at((100, 12), SIZE, extents), Part::Nothing);
        assert_eq!(
            part_at((299, 199), SIZE, extents),
            edge(false, true, false, true)
        );
        assert_eq!(Decoration::Line.extents(kind(Frames::Large), true), NONE);
    }

    #[test]
    fn narrow_windows_keep_the_close_button() {
        assert_eq!(part_at((60 - 10, 12), (60, 50), normal()), Part::Close);
        assert_eq!(part_at((20, 12), (60, 50), normal()), Part::Title);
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
    fn corners_are_smooth() {
        let white = Rgb::new(0xff, 0xff, 0xff);
        let corner = Corner {
            behind: [Some(white); (RADIUS * RADIUS) as usize],
            content: None,
        };
        let line = Rgb::new(0, 0, 0);
        let last = RADIUS - 1;
        assert_eq!(corner.mix(0, 0, line, BORDER), white);
        assert_eq!(corner.mix(last, 0, line, BORDER), line);
        assert_eq!(corner.mix(last, last, line, BORDER), BAR);
        // Some pixels lie between the colours on both sides of the line.
        let colors: Vec<_> = square()
            .map(|(x, y)| corner.mix(x, y, line, BORDER).r)
            .collect();
        assert!(colors.iter().filter(|r| (0x40..0xf0).contains(*r)).count() >= 4);
        for row in 0..RADIUS {
            let (start, end) = drawn_part(row, BORDER);
            assert!(start < end && end - start >= BORDER, "row {row}");
        }
    }
}
