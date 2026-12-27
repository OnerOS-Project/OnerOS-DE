//! Software drawing: shapes with tiny-skia, text with cosmic-text.

use std::process::Command;

use cosmic_text::{
    Attrs, Buffer, Color as TextColor, Family, FontSystem, Metrics, Shaping, SwashCache, Weight,
    fontdb,
};
use oneros_core::color::Rgb;
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform,
};

/// The first installed family is used.
const SANS: [&str; 5] = ["Segoe UI", "Roboto", "Oxygen", "Ubuntu", "Cantarell"];
/// Weights the interface uses.
pub const NORMAL: Weight = Weight::NORMAL;
pub const STRONG: Weight = Weight::SEMIBOLD;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FontSource {
    /// Load only the files of the interface font, found with `fc-list`.
    Chosen,
    /// Register every installed font, which allows fallback to any script.
    All,
}

pub struct Painter {
    fonts: FontSystem,
    glyphs: SwashCache,
    pub family: String,
    pub pixmap: Pixmap,
    scale: f32,
}

fn chosen_fonts() -> Option<(fontdb::Database, String)> {
    SANS.into_iter().find_map(|family| {
        let output = Command::new("fc-list")
            .args(["-f", "%{file}\n", family])
            .output()
            .ok()?;
        let mut db = fontdb::Database::new();
        for file in String::from_utf8_lossy(&output.stdout).lines() {
            if let Err(error) = db.load_font_file(file) {
                eprintln!("p1: {file}: {error}");
            }
        }
        (!db.is_empty()).then(|| (db, family.to_owned()))
    })
}

fn all_fonts() -> (fontdb::Database, String) {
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
    pub fn new(source: FontSource, scale: f32, size: (u32, u32)) -> Option<Self> {
        let chosen = match source {
            FontSource::Chosen => chosen_fonts(),
            FontSource::All => None,
        };
        let (db, family) = chosen.unwrap_or_else(all_fonts);
        Some(Self {
            fonts: FontSystem::new_with_locale_and_db("pl-PL".to_owned(), db),
            glyphs: SwashCache::new(),
            family,
            pixmap: Pixmap::new(size.0, size.1)?,
            scale,
        })
    }

    pub fn faces(&self) -> usize {
        self.fonts.db().len()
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

    /// Draw one line of text, vertically centred on `middle`. Returns its width.
    pub fn text(&mut self, text: &str, x: f32, middle: f32, weight: Weight, color: Rgb) -> f32 {
        let size = 13.0 * self.scale;
        let line = (size * 1.4).round();
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(size, line));
        let attrs = Attrs::new()
            .family(Family::Name(&self.family))
            .weight(weight);
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.fonts, false);
        let width = buffer.layout_runs().map(|r| r.line_w).fold(0.0, f32::max);

        let left = (x * self.scale).round() as i32;
        let top = (middle * self.scale - line / 2.0).round() as i32;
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
                        // The panel is opaque, so plain mixing is enough.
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
        width / self.scale
    }
}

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

impl Icons {
    pub fn new() -> Self {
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
