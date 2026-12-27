//! Software drawing for shell components: shapes with tiny-skia, text with
//! cosmic-text (decision D-018). Knows nothing about X11 or Wayland.
//!
//! Positions and sizes are in logical pixels; [`Painter`] applies the scale.

use cosmic_text::{
    Attrs, Buffer, CacheKeyFlags, Color as TextColor, Family, FontSystem, Metrics, Shaping,
    SwashCache, Weight, fontdb,
};
use oneros_core::color::Rgb;
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform,
};

/// The first installed family is used.
const SANS: [&str; 5] = ["Segoe UI", "Roboto", "Oxygen", "Ubuntu", "Cantarell"];
/// Size of interface text.
const TEXT_SIZE: f32 = 13.0;
/// Weights the interface uses.
pub const NORMAL: Weight = Weight::NORMAL;
pub const STRONG: Weight = Weight::SEMIBOLD;

pub struct Painter {
    fonts: FontSystem,
    glyphs: SwashCache,
    family: String,
    pixmap: Pixmap,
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

fn paint(color: Rgb) -> Paint<'static> {
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    paint.set_color(Color::from_rgba8(color.r, color.g, color.b, 255));
    paint
}

impl Painter {
    /// `size` is in device pixels. Fails if it is empty or too large.
    pub fn new(scale: f32, size: (u32, u32)) -> Option<Self> {
        let (db, family) = installed_fonts();
        Some(Self {
            fonts: FontSystem::new_with_locale_and_db("pl-PL".to_owned(), db),
            glyphs: SwashCache::new(),
            family,
            pixmap: Pixmap::new(size.0, size.1)?,
            scale,
        })
    }

    /// Change the size in device pixels. The content is lost.
    pub fn resize(&mut self, size: (u32, u32)) -> Option<()> {
        self.pixmap = Pixmap::new(size.0, size.1)?;
        Some(())
    }

    /// The finished picture.
    pub fn pixmap(&self) -> &Pixmap {
        &self.pixmap
    }

    /// Font family in use.
    pub fn family(&self) -> &str {
        &self.family
    }

    fn transform(&self) -> Transform {
        Transform::from_scale(self.scale, self.scale)
    }

    pub fn fill(&mut self, x: f32, y: f32, width: f32, height: f32, color: Rgb) {
        let transform = self.transform();
        if let Some(rect) = Rect::from_xywh(x, y, width, height) {
            self.pixmap.fill_rect(rect, &paint(color), transform, None);
        }
    }

    pub fn rounded(&mut self, x: f32, y: f32, width: f32, height: f32, radius: f32, color: Rgb) {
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
        if let Some(path) = path.finish() {
            let transform = self.transform();
            self.pixmap
                .fill_path(&path, &paint(color), FillRule::Winding, transform, None);
        }
    }

    /// Draw an icon made of lines on a 24 by 24 grid at the given size.
    pub fn icon(&mut self, path: &Path, x: f32, y: f32, size: f32, color: Rgb) {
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
        self.pixmap
            .stroke_path(path, &paint(color), &stroke, transform, None);
    }

    fn line_height(&self) -> f32 {
        (TEXT_SIZE * self.scale * 1.4).round()
    }

    fn shape(&mut self, text: &str, weight: Weight) -> Buffer {
        let metrics = Metrics::new(TEXT_SIZE * self.scale, self.line_height());
        let mut buffer = Buffer::new(&mut self.fonts, metrics);
        let attrs = Attrs::new()
            .family(Family::Name(&self.family))
            .weight(weight)
            // Hinting closes gaps in bold digits at this size.
            .cache_key_flags(CacheKeyFlags::DISABLE_HINTING);
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.fonts, false);
        buffer
    }

    /// Draw one line of text centred on `(center, middle)`.
    pub fn centered(&mut self, text: &str, center: f32, middle: f32, weight: Weight, color: Rgb) {
        let mut buffer = self.shape(text, weight);
        let x = center - width(&buffer) / self.scale / 2.0;
        self.draw_text(&mut buffer, x, middle, color);
    }

    /// Draw one line of text, vertically centred on `middle`. Returns its width.
    pub fn text(&mut self, text: &str, x: f32, middle: f32, weight: Weight, color: Rgb) -> f32 {
        let mut buffer = self.shape(text, weight);
        self.draw_text(&mut buffer, x, middle, color);
        width(&buffer) / self.scale
    }

    fn draw_text(&mut self, buffer: &mut Buffer, x: f32, middle: f32, color: Rgb) {
        let left = (x * self.scale).round() as i32;
        let top = (middle * self.scale - self.line_height() / 2.0).round() as i32;
        let (columns, rows) = (self.pixmap.width() as i32, self.pixmap.height() as i32);
        let pixels = self.pixmap.data_mut();
        let color = TextColor::rgb(color.r, color.g, color.b);
        buffer.draw(
            &mut self.fonts,
            &mut self.glyphs,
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

/// Line icons on a 24 by 24 grid, for [`Painter::icon`].
pub struct Icons {
    pub search: Option<Path>,
    pub network: Option<Path>,
    pub volume: Option<Path>,
    pub battery: Option<Path>,
}

fn lines(points: &[&[(f32, f32)]]) -> PathBuilder {
    let mut path = PathBuilder::new();
    for line in points {
        for (index, &(x, y)) in line.iter().enumerate() {
            if index == 0 {
                path.move_to(x, y);
            } else {
                path.line_to(x, y);
            }
        }
    }
    path
}

impl Default for Icons {
    fn default() -> Self {
        let mut search = lines(&[&[(16.0, 16.0), (21.0, 21.0)]]);
        search.push_circle(11.0, 11.0, 6.0);
        let mut network = PathBuilder::new();
        for (x, y, rise) in [(3.0, 9.0, 5.5), (6.5, 13.0, 3.5), (10.0, 17.0, 1.5)] {
            network.move_to(x, y);
            network.quad_to(12.0, y - rise * 1.4, 24.0 - x, y);
        }
        let mut volume = lines(&[&[
            (8.0, 9.0),
            (4.0, 9.0),
            (4.0, 15.0),
            (8.0, 15.0),
            (13.0, 19.0),
            (13.0, 5.0),
            (8.0, 9.0),
        ]]);
        volume.move_to(17.0, 9.0);
        volume.quad_to(20.0, 12.0, 17.0, 15.0);
        let mut battery = lines(&[&[(21.0, 11.0), (21.0, 13.0)], &[(7.0, 12.0), (12.0, 12.0)]]);
        battery.move_to(3.0, 8.0);
        battery.line_to(18.0, 8.0);
        battery.line_to(18.0, 16.0);
        battery.line_to(3.0, 16.0);
        battery.close();
        Self {
            search: search.finish(),
            network: network.finish(),
            volume: volume.finish(),
            battery: battery.finish(),
        }
    }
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
        painter.centered("88", 100.0, 50.0, NORMAL, LIGHT);
        let (left, top, right, bottom) = drawn(&painter).expect("a font is installed");
        assert!((left + right).abs_diff(200) <= 3, "{left} {right}");
        assert!((top + bottom).abs_diff(100) <= 4, "{top} {bottom}");
        // Text past the edges must not panic.
        painter.text("Zażółć gęślą jaźń", 190.0, 0.0, STRONG, LIGHT);
        painter.text("Zażółć gęślą jaźń", -50.0, 99.0, STRONG, LIGHT);
    }

    #[test]
    fn refuses_an_empty_picture() {
        assert!(Painter::new(1.0, (0, 40)).is_none());
        assert!(painter(1.0).resize((10, 0)).is_none());
    }

    #[test]
    fn every_icon_is_valid() {
        let icons = Icons::default();
        for icon in [icons.search, icons.network, icons.volume, icons.battery] {
            let bounds = icon.expect("a path").bounds();
            assert!(bounds.left() >= 0.0 && bounds.right() <= 24.0);
            assert!(bounds.top() >= 0.0 && bounds.bottom() <= 24.0);
        }
    }

    #[test]
    fn bold_digits_keep_their_gaps() {
        // Going down the middle of these digits crosses three strokes.
        for digit in ["3", "6", "8", "9"] {
            let mut painter = painter(1.0);
            painter.centered(digit, 100.0, 50.0, STRONG, LIGHT);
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
