//! Software drawing for shell components: shapes with tiny-skia, text with
//! cosmic-text (decision D-018). Knows nothing about X11 or Wayland.
//!
//! Positions and sizes are in logical pixels; [`Painter`] applies the scale.

mod icon;

use cosmic_text::{
    Attrs, Buffer, CacheKeyFlags, Color as TextColor, Family, FontSystem, Metrics, Shaping,
    SwashCache, Weight, fontdb,
};
use oneros_core::color::Rgb;
use tiny_skia::{
    Color, FillRule, FilterQuality, GradientStop, LineCap, LineJoin, LinearGradient, Paint, Path,
    PathBuilder, Pattern, Point, Rect, SpreadMode, Stroke, Transform,
};

pub use icon::Icon;
pub use tiny_skia::Pixmap;

/// The first installed family is used.
const SANS: [&str; 5] = ["Segoe UI", "Roboto", "Oxygen", "Ubuntu", "Cantarell"];
/// Size in logical pixels and weight of a text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    size: f32,
    weight: Weight,
}

impl TextStyle {
    pub const fn light(size: f32) -> Self {
        Self {
            size,
            weight: Weight::LIGHT,
        }
    }

    pub const fn normal(size: f32) -> Self {
        Self {
            size,
            weight: Weight::NORMAL,
        }
    }

    pub const fn medium(size: f32) -> Self {
        Self {
            size,
            weight: Weight::MEDIUM,
        }
    }

    pub const fn strong(size: f32) -> Self {
        Self {
            size,
            weight: Weight::SEMIBOLD,
        }
    }
}

/// The usual text of the interface.
pub const NORMAL: TextStyle = TextStyle::normal(13.0);
pub const STRONG: TextStyle = TextStyle::strong(13.0);

/// What lies below one surface, both as large as the surface.
pub struct Backdrop {
    pub sharp: Pixmap,
    pub blurred: Pixmap,
    /// Least opacity of glass, 0.0 to 1.0.
    pub least_opacity: f64,
}

/// A colour that may be translucent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ink {
    pub color: Rgb,
    /// From 0.0 to 1.0.
    pub alpha: f32,
}

impl From<Rgb> for Ink {
    fn from(color: Rgb) -> Self {
        Self { color, alpha: 1.0 }
    }
}

/// The installed fonts. Loading them is costly, so share one between surfaces.
pub struct Fonts {
    system: FontSystem,
    glyphs: SwashCache,
    family: String,
}

impl Default for Fonts {
    fn default() -> Self {
        let (db, family) = installed_fonts();
        Self {
            system: FontSystem::new_with_locale_and_db("pl-PL".to_owned(), db),
            glyphs: SwashCache::new(),
            family,
        }
    }
}

impl Fonts {
    /// Font family in use.
    pub fn family(&self) -> &str {
        &self.family
    }

    /// Width of one line in logical pixels.
    pub fn width(&mut self, text: &str, style: TextStyle, scale: f32) -> f32 {
        width(&self.shape(text, style, scale)) / scale
    }

    /// Every place in one line where a cursor can be: the byte in the text and
    /// how far it is from the start, in logical pixels.
    pub fn stops(&mut self, text: &str, style: TextStyle, scale: f32) -> Vec<(usize, f32)> {
        let buffer = self.shape(text, style, scale);
        let mut stops = vec![(0, 0.0)];
        for run in buffer.layout_runs() {
            let ends = run.glyphs.iter().map(|g| (g.end, (g.x + g.w) / scale));
            stops.extend(ends);
        }
        stops.sort_by_key(|stop| stop.0);
        stops.dedup_by_key(|stop| stop.0);
        stops
    }

    fn shape(&mut self, text: &str, style: TextStyle, scale: f32) -> Buffer {
        let size = style.size * scale;
        let mut buffer = Buffer::new(&mut self.system, Metrics::new(size, line_height(size)));
        let attrs = Attrs::new()
            .family(Family::Name(&self.family))
            .weight(style.weight)
            // Hinting closes gaps in bold digits at this size.
            .cache_key_flags(CacheKeyFlags::DISABLE_HINTING);
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.system, false);
        buffer
    }
}

fn line_height(size: f32) -> f32 {
    (size * 1.4).round()
}

/// One picture, usually the content of one window.
pub struct Painter {
    pixmap: Pixmap,
    /// What [`Painter::clear`] brings back.
    base: Pixmap,
    scale: f32,
}

/// Registers every installed font, so that any script can be shown.
fn installed_fonts() -> (fontdb::Database, String) {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    let family = SANS
        .into_iter()
        .find(|name| {
            db.faces()
                .any(|f| f.families.iter().any(|(n, _)| n == name))
        })
        .unwrap_or("sans-serif");
    (db, family.to_owned())
}

fn paint(ink: Ink) -> Paint<'static> {
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    let Rgb { r, g, b } = ink.color;
    let alpha = (ink.alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    paint.set_color(Color::from_rgba8(r, g, b, alpha));
    paint
}

fn rounded_path(x: f32, y: f32, width: f32, height: f32, radius: f32) -> Option<Path> {
    // Distance of the control points that makes a cubic curve nearly circular.
    let k = radius * 0.4477;
    let (r, b) = (x + width, y + height);
    let mut path = PathBuilder::new();
    path.move_to(x + radius, y);
    path.line_to(r - radius, y);
    path.cubic_to(r - k, y, r, y + k, r, y + radius);
    path.line_to(r, b - radius);
    path.cubic_to(r, b - k, r - k, b, r - radius, b);
    path.line_to(x + radius, b);
    path.cubic_to(x + k, b, x, b - k, x, b - radius);
    path.line_to(x, y + radius);
    path.cubic_to(x, y + k, x + k, y, x + radius, y);
    path.close();
    path.finish()
}

impl Painter {
    /// `size` is in device pixels. Fails if it is empty or too large.
    pub fn new(scale: f32, size: (u32, u32)) -> Option<Self> {
        let pixmap = Pixmap::new(size.0, size.1)?;
        Some(Self {
            base: pixmap.clone(),
            pixmap,
            scale,
        })
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// The finished picture.
    pub fn pixmap(&self) -> &Pixmap {
        &self.pixmap
    }

    /// Remember the current picture as the background for [`Painter::clear`].
    pub fn keep_as_base(&mut self) {
        self.base.data_mut().copy_from_slice(self.pixmap.data());
    }

    /// Bring back the background in this area, rounded out to whole pixels.
    pub fn clear(&mut self, x: f32, y: f32, width: f32, height: f32) {
        let (columns, rows) = (self.pixmap.width() as usize, self.pixmap.height() as usize);
        let first = |v: f32, end: usize| ((v * self.scale).floor().max(0.0) as usize).min(end);
        let last = |v: f32, end: usize| ((v * self.scale).ceil().max(0.0) as usize).min(end);
        let (left, right) = (first(x, columns), last(x + width, columns));
        for row in first(y, rows)..last(y + height, rows) {
            let part = 4 * (row * columns + left)..4 * (row * columns + right.max(left));
            self.pixmap.data_mut()[part.clone()].copy_from_slice(&self.base.data()[part]);
        }
    }

    /// Let the background come through more and more, up to an edge of this area:
    /// the right one, or else the left.
    pub fn fade(&mut self, x: f32, y: f32, width: f32, height: f32, right: bool) {
        let (columns, rows) = (self.pixmap.width() as usize, self.pixmap.height() as usize);
        let pixel = |v: f32, end: usize| ((v * self.scale).round().max(0.0) as usize).min(end);
        let (from, to) = (pixel(x, columns), pixel(x + width, columns));
        let length = (to - from).max(1) as u32;
        for row in pixel(y, rows)..pixel(y + height, rows) {
            for column in from..to {
                let part = 4 * (row * columns + column)..4 * (row * columns + column + 1);
                let passed = (column - from) as u32 + 1;
                let near = if right { passed } else { length + 1 - passed };
                // The half at the edge is background alone.
                let share = (near * 2 * 256 / length).min(256);
                let base = &self.base.data()[part.clone()];
                for (value, base) in self.pixmap.data_mut()[part].iter_mut().zip(base) {
                    let mixed = u32::from(*value) * (256 - share) + u32::from(*base) * share;
                    *value = (mixed / 256) as u8;
                }
            }
        }
    }

    /// Cover everything with a picture of the same size in device pixels.
    pub fn replace(&mut self, picture: &Pixmap) {
        if picture.data().len() == self.pixmap.data().len() {
            self.pixmap.data_mut().copy_from_slice(picture.data());
        }
    }

    /// Fill a rounded rectangle with the matching part of a picture that is as
    /// large as this one.
    #[allow(clippy::too_many_arguments)]
    pub fn rounded_picture(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, from: &Pixmap) {
        let whole = Transform::from_scale(1.0 / self.scale, 1.0 / self.scale);
        let pattern = Pattern::new(
            from.as_ref(),
            SpreadMode::Pad,
            FilterQuality::Nearest,
            1.0,
            whole,
        );
        let paint = Paint {
            shader: pattern,
            anti_alias: true,
            ..Paint::default()
        };
        if let Some(path) = rounded_path(x, y, w, h, radius) {
            let transform = self.transform();
            self.pixmap
                .fill_path(&path, &paint, FillRule::Winding, transform, None);
        }
    }

    /// Fill a rounded rectangle with a whole picture, scaled to its size.
    #[allow(clippy::too_many_arguments)]
    pub fn thumbnail(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, picture: &Pixmap) {
        let (across, down) = (w / picture.width() as f32, h / picture.height() as f32);
        let paint = Paint {
            shader: Pattern::new(
                picture.as_ref(),
                SpreadMode::Pad,
                FilterQuality::Bilinear,
                1.0,
                Transform::from_row(across, 0.0, 0.0, down, x, y),
            ),
            anti_alias: true,
            ..Paint::default()
        };
        if let Some(path) = rounded_path(x, y, w, h, radius) {
            let transform = self.transform();
            self.pixmap
                .fill_path(&path, &paint, FillRule::Winding, transform, None);
        }
    }

    fn transform(&self) -> Transform {
        Transform::from_scale(self.scale, self.scale)
    }

    pub fn fill(&mut self, x: f32, y: f32, width: f32, height: f32, ink: impl Into<Ink>) {
        let transform = self.transform();
        if let Some(rect) = Rect::from_xywh(x, y, width, height) {
            self.pixmap
                .fill_rect(rect, &paint(ink.into()), transform, None);
        }
    }

    /// Light that falls on a rounded surface from above and fades out downwards.
    #[allow(clippy::too_many_arguments)]
    pub fn sheen(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, alpha: f32) {
        let white = |alpha: f32| {
            let alpha = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
            Color::from_rgba8(255, 255, 255, alpha)
        };
        let stops = vec![
            GradientStop::new(0.0, white(alpha)),
            GradientStop::new(1.0, white(0.0)),
        ];
        let (from, to) = (Point::from_xy(x, y), Point::from_xy(x, y + h));
        let shader = LinearGradient::new(from, to, stops, SpreadMode::Pad, Transform::identity());
        if let (Some(shader), Some(path)) = (shader, rounded_path(x, y, w, h, radius)) {
            let paint = Paint {
                shader,
                anti_alias: true,
                ..Paint::default()
            };
            let transform = self.transform();
            self.pixmap
                .fill_path(&path, &paint, FillRule::Winding, transform, None);
        }
    }

    pub fn rounded(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, ink: impl Into<Ink>) {
        if let Some(path) = rounded_path(x, y, w, h, radius) {
            let transform = self.transform();
            let paint = paint(ink.into());
            self.pixmap
                .fill_path(&path, &paint, FillRule::Winding, transform, None);
        }
    }

    /// A line one logical pixel wide just inside a rounded rectangle.
    pub fn outline(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, ink: impl Into<Ink>) {
        if let Some(path) = rounded_path(x + 0.5, y + 0.5, w - 1.0, h - 1.0, radius - 0.5) {
            let transform = self.transform();
            let stroke = Stroke::default();
            self.pixmap
                .stroke_path(&path, &paint(ink.into()), &stroke, transform, None);
        }
    }

    /// Draw a line through points, and fill what lies between it and `bottom`.
    pub fn area(&mut self, points: &[(f32, f32)], bottom: f32, color: Rgb) {
        let (Some(first), Some(last)) = (points.first(), points.last()) else {
            return;
        };
        let transform = self.transform();
        let trace = |path: &mut PathBuilder| {
            for (x, y) in &points[1..] {
                path.line_to(*x, *y);
            }
        };
        let mut below = PathBuilder::new();
        below.move_to(first.0, bottom);
        below.line_to(first.0, first.1);
        trace(&mut below);
        below.line_to(last.0, bottom);
        below.close();
        if let Some(path) = below.finish() {
            let ink = Ink { color, alpha: 0.16 };
            self.pixmap
                .fill_path(&path, &paint(ink), FillRule::Winding, transform, None);
        }
        let mut line = PathBuilder::new();
        line.move_to(first.0, first.1);
        trace(&mut line);
        if let Some(path) = line.finish() {
            let stroke = Stroke {
                width: 1.5,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            self.pixmap
                .stroke_path(&path, &paint(color.into()), &stroke, transform, None);
        }
    }

    /// Draw an icon with its top left corner at `(x, y)`.
    pub fn icon(&mut self, icon: Icon, x: f32, y: f32, size: f32, color: Rgb) {
        let stroke = Stroke {
            width: 2.0,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        let transform = self
            .transform()
            .pre_translate(x, y)
            .pre_scale(size / 24.0, size / 24.0);
        if let Some(path) = icon.path() {
            self.pixmap
                .stroke_path(&path, &paint(color.into()), &stroke, transform, None);
        }
    }

    /// Draw one line of text centred on `(center, middle)`.
    #[allow(clippy::too_many_arguments)]
    pub fn centered(
        &mut self,
        fonts: &mut Fonts,
        text: &str,
        center: f32,
        middle: f32,
        style: TextStyle,
        color: Rgb,
    ) {
        let mut buffer = fonts.shape(text, style, self.scale);
        let x = center - width(&buffer) / self.scale / 2.0;
        self.draw_text(fonts, &mut buffer, x, middle, color);
    }

    /// Draw one line of text, vertically centred on `middle`. Returns its width.
    #[allow(clippy::too_many_arguments)]
    pub fn text(
        &mut self,
        fonts: &mut Fonts,
        text: &str,
        x: f32,
        middle: f32,
        style: TextStyle,
        color: Rgb,
    ) -> f32 {
        let mut buffer = fonts.shape(text, style, self.scale);
        self.draw_text(fonts, &mut buffer, x, middle, color);
        width(&buffer) / self.scale
    }

    /// Like [`Painter::text`], but shortened with "…" to at most `limit` wide.
    #[allow(clippy::too_many_arguments)]
    pub fn text_within(
        &mut self,
        fonts: &mut Fonts,
        text: &str,
        x: f32,
        middle: f32,
        style: TextStyle,
        color: Rgb,
        limit: f32,
    ) -> f32 {
        // Far more than ever fits; keeps absurdly long names cheap.
        let mut short: String = text.chars().take(200).collect();
        let mut buffer = fonts.shape(&short, style, self.scale);
        while width(&buffer) / self.scale > limit && !short.is_empty() {
            // Skip most of the way at once, then go one by one.
            let excess = 1.0 - limit * self.scale / width(&buffer);
            let count = short.chars().count();
            let drop = ((count as f32 * excess * 0.8) as usize).max(1);
            short = short.chars().take(count.saturating_sub(drop)).collect();
            buffer = fonts.shape(&format!("{}…", short.trim_end()), style, self.scale);
        }
        self.draw_text(fonts, &mut buffer, x, middle, color);
        width(&buffer) / self.scale
    }

    fn draw_text(
        &mut self,
        fonts: &mut Fonts,
        buffer: &mut Buffer,
        x: f32,
        middle: f32,
        color: Rgb,
    ) {
        let line = buffer.metrics().line_height;
        let left = (x * self.scale).round() as i32;
        let top = (middle * self.scale - line / 2.0).round() as i32;
        let (columns, rows) = (self.pixmap.width() as i32, self.pixmap.height() as i32);
        let pixels = self.pixmap.data_mut();
        let color = TextColor::rgb(color.r, color.g, color.b);
        buffer.draw(
            &mut fonts.system,
            &mut fonts.glyphs,
            color,
            |x, y, w, h, color| {
                let alpha = u32::from(color.a());
                if alpha == 0 {
                    return;
                }
                for y in (top + y).max(0)..(top + y + h as i32).min(rows) {
                    for x in (left + x).max(0)..(left + x + w as i32).min(columns) {
                        let index = 4 * (y * columns + x) as usize;
                        // Surfaces are opaque, so plain mixing is enough.
                        for (old, new) in pixels[index..index + 3].iter_mut().zip([
                            color.r(),
                            color.g(),
                            color.b(),
                        ]) {
                            let mixed = u32::from(new) * alpha + u32::from(*old) * (255 - alpha);
                            *old = ((mixed + 127) / 255) as u8;
                        }
                    }
                }
            },
        );
    }
}

/// Width of the widest line in device pixels.
fn width(buffer: &Buffer) -> f32 {
    buffer.layout_runs().map(|r| r.line_w).fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DARK: Rgb = Rgb::new(0x15, 0x17, 0x1c);
    const LIGHT: Rgb = Rgb::new(0xff, 0xff, 0xff);

    fn painter(scale: f32) -> Painter {
        let mut painter = Painter::new(scale, (200, 100)).unwrap();
        painter.fill(0.0, 0.0, 200.0, 100.0, DARK);
        painter
    }

    /// Bounds of everything that is not the background: left, top, right, bottom.
    fn drawn(painter: &Painter) -> Option<(u32, u32, u32, u32)> {
        let pixmap = painter.pixmap();
        let background = [DARK.r, DARK.g, DARK.b, 255];
        let mut bounds: Option<(u32, u32, u32, u32)> = None;
        for (index, pixel) in (0..).zip(pixmap.data().as_chunks::<4>().0) {
            if *pixel != background {
                let (x, y) = (index % pixmap.width(), index / pixmap.width());
                let (l, t, r, b) = bounds.unwrap_or((x, y, x, y));
                bounds = Some((l.min(x), t.min(y), r.max(x), b.max(y)));
            }
        }
        bounds
    }

    #[test]
    fn shapes_follow_the_scale() {
        for (scale, expected) in [(1.0, (10, 20, 39, 29)), (2.0, (20, 40, 79, 59))] {
            let mut painter = painter(scale);
            painter.fill(10.0, 20.0, 30.0, 10.0, LIGHT);
            assert_eq!(drawn(&painter), Some(expected));
        }
    }

    #[test]
    fn rounded_corners_stay_empty() {
        let mut painter = painter(1.0);
        painter.rounded(10.0, 10.0, 40.0, 40.0, 12.0, LIGHT);
        assert_eq!(drawn(&painter), Some((10, 10, 49, 49)));
        let corner = painter.pixmap().pixel(10, 10).unwrap();
        assert_eq!((corner.red(), corner.alpha()), (DARK.r, 255));
    }

    #[test]
    fn text_is_centred_and_clipped() {
        let mut painter = painter(1.0);
        painter.centered(&mut Fonts::default(), "88", 100.0, 50.0, NORMAL, LIGHT);
        let (left, top, right, bottom) = drawn(&painter).expect("a font is installed");
        assert!((left + right).abs_diff(200) <= 3, "{left} {right}");
        assert!((top + bottom).abs_diff(100) <= 4, "{top} {bottom}");
        let mut fonts = Fonts::default();
        // Text past the edges must not panic.
        painter.text(&mut fonts, "Zażółć gęślą jaźń", 190.0, 0.0, STRONG, LIGHT);
        painter.text(&mut fonts, "Zażółć gęślą jaźń", -50.0, 99.0, STRONG, LIGHT);
    }

    #[test]
    fn refuses_an_empty_picture() {
        assert!(Painter::new(1.0, (0, 40)).is_none());
    }

    #[test]
    fn clearing_brings_the_background_back() {
        let mut painter = painter(1.5);
        painter.rounded(
            5.0,
            5.0,
            50.0,
            30.0,
            8.0,
            Ink {
                color: LIGHT,
                alpha: 0.3,
            },
        );
        painter.keep_as_base();
        let before = painter.pixmap().data().to_vec();
        painter.fill(10.3, 10.3, 20.0, 20.0, LIGHT);
        assert!(painter.pixmap().data() != before);
        painter.clear(10.3, 10.3, 20.0, 20.0);
        assert!(painter.pixmap().data() == before);
        // Areas outside the picture must not panic.
        painter.clear(-10.0, -10.0, 1000.0, 1000.0);
        painter.clear(500.0, 0.0, 10.0, 10.0);
    }

    #[test]
    fn a_picture_fills_only_the_rounded_area() {
        let mut painter = painter(2.0);
        let mut picture = Pixmap::new(200, 100).unwrap();
        picture.fill(Color::from_rgba8(200, 100, 50, 255));
        painter.rounded_picture(10.0, 10.0, 40.0, 30.0, 6.0, &picture);
        assert_eq!(drawn(&painter), Some((20, 20, 99, 79)));
        let middle = painter.pixmap().pixel(60, 50).unwrap();
        assert_eq!(
            (middle.red(), middle.green(), middle.blue()),
            (200, 100, 50)
        );
    }

    #[test]
    fn long_text_is_shortened() {
        let mut fonts = Fonts::default();
        let mut painter = painter(1.0);
        let name = "Menedżer ustawień wyświetlania i kolorów";
        let whole = painter.text(&mut fonts, name, 0.0, 50.0, NORMAL, LIGHT);
        let mut within =
            |limit| painter.text_within(&mut fonts, name, 0.0, 50.0, NORMAL, LIGHT, limit);
        assert!((within(whole + 1.0) - whole).abs() < 0.01);
        assert!((60.0..=100.0).contains(&within(100.0)));
        assert!(within(0.0) >= 0.0);
    }

    #[test]
    fn bold_digits_keep_their_gaps() {
        // Going down the middle of these digits crosses three strokes.
        let mut fonts = Fonts::default();
        for digit in ["3", "6", "8", "9"] {
            let mut painter = painter(1.0);
            painter.centered(&mut fonts, digit, 100.0, 50.0, STRONG, LIGHT);
            let (left, top, right, bottom) = drawn(&painter).expect("a font is installed");
            let column = (left + right) / 2;
            let levels: Vec<u8> = (top - 1..=bottom + 1)
                .map(|y| painter.pixmap().pixel(column, y).unwrap().red())
                .collect();
            let strokes = levels.windows(2).filter(|w| w[0] < 160 && w[1] >= 160);
            assert_eq!(strokes.count(), 3, "{digit}: {levels:?}");
        }
    }
}
