//! Loading, fitting and blurring the picture.

use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use oneros_core::appearance::Fit;
use oneros_core::color::Rgb;
use oneros_draw::Pixmap;
use tiny_skia::{Color, FilterQuality, PixmapPaint, Transform};

use crate::Result;

/// Largest picture we decode: 256 MB of memory while it is being fitted.
const MAX_PIXELS: u64 = 64 << 20;
/// Glass uses a picture this many times smaller in each direction.
const REDUCTION: u32 = 4;
/// Distance of the blur in pixels of the small picture.
const BLUR: usize = 3;

/// Width and height from the header of a PNG file.
fn dimensions(path: &Path) -> Result<(u32, u32)> {
    let mut header = [0; 24];
    fs::File::open(path)?.read_exact(&mut header)?;
    if !header.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("not a PNG file".into());
    }
    let number = |at: usize| u32::from_be_bytes([0, 1, 2, 3].map(|i| header[at + i]));
    Ok((number(16), number(20)))
}

/// The best size of a supplied wallpaper, `NAME-WIDTH.png`: the smallest that
/// covers the screen, else the largest.
fn supplied(directory: &Path, name: &str, screen: (u32, u32)) -> Result<PathBuf> {
    let mut sizes = Vec::new();
    for file in fs::read_dir(directory)? {
        let path = file?.path();
        let width = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| {
                n.strip_prefix(name)?
                    .strip_prefix('-')?
                    .strip_suffix(".png")
            })
            .and_then(|n| n.parse::<u32>().ok());
        if width.is_some() {
            sizes.push((dimensions(&path)?, path));
        }
    }
    sizes.sort();
    let covers = |size: (u32, u32)| size.0 >= screen.0 && size.1 >= screen.1;
    let best = sizes.iter().position(|(size, _)| covers(*size));
    let index = best.unwrap_or(sizes.len().saturating_sub(1));
    if index < sizes.len() {
        Ok(sizes.swap_remove(index).1)
    } else {
        Err(format!("no wallpaper '{name}' in {}", directory.display()).into())
    }
}

/// Load a wallpaper and fit it to the screen.
pub fn load(
    directory: &Path,
    wallpaper: &str,
    fit: Fit,
    color: Rgb,
    screen: (u32, u32),
) -> Result<Pixmap> {
    let path = if wallpaper.starts_with('/') {
        PathBuf::from(wallpaper)
    } else {
        supplied(directory, wallpaper, screen)?
    };
    let (width, height) = dimensions(&path)?;
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(format!("{}: larger than 64 megapixels", path.display()).into());
    }
    let picture = Pixmap::load_png(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    if (picture.width(), picture.height()) == screen
        && picture.pixels().iter().all(|p| p.is_opaque())
    {
        return Ok(picture);
    }
    fitted(&picture, fit, color, screen).ok_or_else(|| "invalid screen size".into())
}

fn fitted(picture: &Pixmap, fit: Fit, color: Rgb, screen: (u32, u32)) -> Option<Pixmap> {
    let mut result = Pixmap::new(screen.0, screen.1)?;
    result.fill(Color::from_rgba8(color.r, color.g, color.b, 255));
    let ratio = |screen: u32, picture: u32| screen as f32 / picture as f32;
    let (across, down) = (
        ratio(screen.0, picture.width()),
        ratio(screen.1, picture.height()),
    );
    let scale = match fit {
        Fit::Fill => across.max(down),
        Fit::Fit => across.min(down),
    };
    let left = (screen.0 as f32 - picture.width() as f32 * scale) / 2.0;
    let top = (screen.1 as f32 - picture.height() as f32 * scale) / 2.0;
    let paint = PixmapPaint {
        quality: FilterQuality::Bilinear,
        ..PixmapPaint::default()
    };
    let transform = Transform::from_row(scale, 0.0, 0.0, scale, left, top);
    result.draw_pixmap(0, 0, picture.as_ref(), &paint, transform, None);
    Some(result)
}

/// A small blurred copy, and its brightest colour.
pub fn blurred(picture: &Pixmap) -> Option<(Pixmap, Rgb)> {
    let (width, height) = (
        picture.width().div_ceil(REDUCTION),
        picture.height().div_ceil(REDUCTION),
    );
    let mut small = Pixmap::new(width, height)?;
    let source = picture.data().as_chunks::<4>().0;
    let stride = picture.width() as usize;
    let pixels = small.data_mut().as_chunks_mut::<4>().0;
    for (index, pixel) in (0..).zip(pixels) {
        let (x, y) = (index % width * REDUCTION, index / width * REDUCTION);
        let (mut sum, mut count) = ([0_u32; 3], 0);
        for row in y..(y + REDUCTION).min(picture.height()) {
            for column in x..(x + REDUCTION).min(picture.width()) {
                let from = source[row as usize * stride + column as usize];
                (0..3).for_each(|c| sum[c] += u32::from(from[c]));
                count += 1;
            }
        }
        let average = |c: usize| (sum[c] / count) as u8;
        *pixel = [average(0), average(1), average(2), 255];
    }
    // Three box blurs come close to a Gaussian one.
    let (columns, rows) = (width as usize, height as usize);
    let pixels = small.data_mut().as_chunks_mut::<4>().0;
    for _ in 0..3 {
        for row in 0..rows {
            box_blur(pixels, row * columns, 1, columns);
        }
        for column in 0..columns {
            box_blur(pixels, column, columns, rows);
        }
    }
    let brightest = small
        .pixels()
        .iter()
        .map(|p| Rgb::new(p.red(), p.green(), p.blue()))
        .max_by(|a, b| a.luminance().total_cmp(&b.luminance()))?;
    Some((small, brightest))
}

/// Average each pixel of a row or column with its neighbours. The edge pixels
/// count for what lies beyond.
fn box_blur(pixels: &mut [[u8; 4]], start: usize, step: usize, length: usize) {
    let line: Vec<[u8; 4]> = (0..length).map(|i| pixels[start + i * step]).collect();
    let at = |index: isize| line[index.clamp(0, length as isize - 1) as usize];
    let reach = BLUR as isize;
    let size = 2 * BLUR as u32 + 1;
    let mut sums = [0; 3];
    for index in -reach..=reach {
        add(&mut sums, at(index));
    }
    for index in 0..length {
        let [r, g, b] = sums.map(|sum| ((sum + size / 2) / size) as u8);
        pixels[start + index * step] = [r, g, b, 255];
        let index = index as isize;
        add(&mut sums, at(index + reach + 1));
        let [r, g, b, _] = at(index - reach);
        sums = [
            sums[0] - u32::from(r),
            sums[1] - u32::from(g),
            sums[2] - u32::from(b),
        ];
    }
}

fn add(sums: &mut [u32; 3], pixel: [u8; 4]) {
    for (sum, value) in sums.iter_mut().zip(pixel) {
        *sum += u32::from(value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oneros_core::appearance::least_glass_opacity;

    const BLACK: Rgb = Rgb::new(0, 0, 0);

    fn wallpapers() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/wallpapers")
    }

    fn plain(width: u32, height: u32, color: Color) -> Pixmap {
        let mut picture = Pixmap::new(width, height).unwrap();
        picture.fill(color);
        picture
    }

    #[test]
    fn supplied_wallpapers_cover_common_screens() {
        for (screen, expected) in [
            ((800, 600), "hills-960.png"),
            ((960, 600), "hills-960.png"),
            ((1024, 768), "hills-1920.png"),
            ((3840, 2160), "hills-1920.png"),
        ] {
            let path = supplied(&wallpapers(), "hills", screen).unwrap();
            assert!(path.ends_with(expected), "{screen:?} {path:?}");
        }
        assert!(supplied(&wallpapers(), "lake", (800, 600)).is_err());
    }

    #[test]
    fn every_supplied_wallpaper_loads_and_allows_glass() {
        for name in ["lake-sunset", "aurora", "misty-forest", "dunes", "hills"] {
            let picture = load(&wallpapers(), name, Fit::Fill, BLACK, (800, 600)).unwrap();
            assert_eq!((picture.width(), picture.height()), (800, 600));
            let (small, brightest) = blurred(&picture).unwrap();
            assert_eq!((small.width(), small.height()), (200, 150));
            assert!(least_glass_opacity(brightest) <= 80, "{name}");
        }
    }

    #[test]
    fn fill_crops_and_fit_shows_everything() {
        let white = plain(100, 50, Color::WHITE);
        let corner = |fit| {
            let picture = fitted(&white, fit, BLACK, (80, 80)).unwrap();
            let red = |x, y| picture.pixel(x, y).unwrap().red();
            (red(0, 0), red(40, 40))
        };
        assert_eq!(corner(Fit::Fill), (255, 255));
        assert_eq!(corner(Fit::Fit), (0, 255));
    }

    #[test]
    fn blurring_keeps_one_colour_and_softens_edges() {
        let (small, brightest) = blurred(&plain(33, 9, Color::WHITE)).unwrap();
        assert_eq!((small.width(), small.height()), (9, 3));
        assert_eq!(brightest, Rgb::new(255, 255, 255));

        let mut halves = plain(160, 40, Color::BLACK);
        let white = tiny_skia::Rect::from_xywh(80.0, 0.0, 80.0, 40.0).unwrap();
        let mut paint = tiny_skia::Paint::default();
        paint.set_color(Color::WHITE);
        halves.fill_rect(white, &paint, Transform::identity(), None);
        let (small, _) = blurred(&halves).unwrap();
        let row: Vec<u8> = (0..40).map(|x| small.pixel(x, 5).unwrap().red()).collect();
        assert!(row.is_sorted() && row[0] == 0 && row[39] == 255, "{row:?}");
        assert!(row[17] > 20 && row[22] < 235, "{row:?}");
    }

    #[test]
    fn refuses_other_files() {
        for file in ["Cargo.toml", "missing.png", "src"] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
            let path = path.to_str().unwrap();
            assert!(
                load(&wallpapers(), path, Fit::Fill, BLACK, (80, 60)).is_err(),
                "{file}"
            );
        }
    }
}
