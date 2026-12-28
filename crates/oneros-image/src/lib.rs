//! Reads pictures only as large as they are shown.

use std::fs::File;
use std::io::{BufRead, BufReader, Read as _, Seek, SeekFrom};
use std::path::Path;

use oneros_draw::Pixmap;

/// Larger files are no photos, and would take long to read.
const LARGEST_FILE: u64 = 200 << 20;
/// Where the whole picture has to be in memory: 96 MB.
const MOST_PIXELS: u64 = 24 << 20;
/// Where only a row at a time is, or the picture is decoded smaller.
const MOST_IN_ROWS: u64 = 400 << 20;

type Error = Box<dyn std::error::Error + Send + Sync>;
type Result<T> = std::result::Result<T, Error>;

pub struct Image {
    pub small: Pixmap,
    /// Width and height of the original, as it is shown.
    pub size: (u32, u32),
}

/// A size with the same shape that fits into a square. Never larger.
fn fit((width, height): (u32, u32), most: u32) -> (u32, u32) {
    let longest = width.max(height).max(1);
    if longest <= most {
        return (width, height);
    }
    let part = |side: u32| {
        let side = u64::from(side) * u64::from(most) / u64::from(longest);
        (side as u32).max(1)
    };
    (part(width), part(height))
}

/// Averages the pixels of a large picture into a small one, row by row.
struct Shrink {
    from: (u32, u32),
    to: (u32, u32),
    /// Red, green and blue multiplied with alpha, alpha, and how many.
    sums: Vec<[u32; 5]>,
    small: Pixmap,
    row: u32,
}

impl Shrink {
    fn new(from: (u32, u32), most: u32) -> Result<Self> {
        let to = fit(from, most);
        Ok(Self {
            from,
            to,
            sums: vec![[0; 5]; to.0 as usize],
            small: Pixmap::new(to.0, to.1).ok_or("empty picture")?,
            row: 0,
        })
    }

    /// Which row of the small picture one of the large belongs to.
    fn target(&self, row: u32) -> u32 {
        (u64::from(row) * u64::from(self.to.1) / u64::from(self.from.1)) as u32
    }

    /// Rows come in order, each pixel as red, green, blue and alpha.
    fn add(&mut self, pixels: impl Iterator<Item = [u8; 4]>) {
        if self.row >= self.from.1 {
            return;
        }
        let (wide, narrow) = (self.from.0 as usize, self.to.0 as usize);
        for (x, [r, g, b, a]) in pixels.take(wide).enumerate() {
            let sum = &mut self.sums[x * narrow / wide];
            let alpha = u32::from(a);
            // A sum has room for 16 million pixels, more than a small one can
            // stand for within our limits.
            for (sum, value) in sum.iter_mut().zip([r, g, b]) {
                *sum += (u32::from(value) * alpha + 127) / 255;
            }
            sum[3] += alpha;
            sum[4] += 1;
        }
        let at = self.target(self.row);
        self.row += 1;
        if self.row == self.from.1 || self.target(self.row) != at {
            let start = at as usize * narrow;
            let row = &mut self.small.data_mut().as_chunks_mut::<4>().0[start..start + narrow];
            for (pixel, sum) in row.iter_mut().zip(&mut self.sums) {
                let count = sum[4].max(1);
                *pixel = [0, 1, 2, 3].map(|c| (sum[c] / count) as u8);
                *sum = [0; 5];
            }
        }
    }
}

fn check((width, height): (u32, u32), most: u64) -> Result<()> {
    if u64::from(width) * u64::from(height) > most || width.max(height) > 60_000 {
        return Err("too large".into());
    }
    Ok(())
}

/// Read a picture so that its longer side has at most this many pixels.
pub fn load(path: &Path, most: u32) -> Result<Image> {
    let file = File::open(path)?;
    let about = file.metadata()?;
    if !about.is_file() || about.len() > LARGEST_FILE {
        return Err("no picture to show".into());
    }
    let mut file = BufReader::new(file);
    let mut start = [0; 12];
    file.read_exact(&mut start)?;
    file.seek(SeekFrom::Start(0))?;
    // The ending of a name can be wrong.
    match &start {
        [0xff, 0xd8, ..] => jpeg(file, most),
        [0x89, b'P', b'N', b'G', ..] => png(file, most),
        [b'G', b'I', b'F', b'8', ..] => gif(file, most),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P'] => webp(file, most),
        _ => Err("unknown kind of picture".into()),
    }
}

/// A picture that is in memory already: rows of red, green, blue and, with four
/// channels, alpha. `stride` is the number of bytes from one row to the next.
pub fn raw(
    size: (u32, u32),
    stride: usize,
    channels: usize,
    data: &[u8],
    most: u32,
) -> Result<Image> {
    check(size, MOST_PIXELS)?;
    let wide = size.0 as usize * channels;
    if size.0 == 0 || size.1 == 0 || !(3..=4).contains(&channels) || stride < wide {
        return Err("no picture".into());
    }
    let mut shrink = Shrink::new(size, most)?;
    // The last row may end early.
    let mut rows = data.chunks(stride);
    for _ in 0..size.1 {
        let row = rows.next().and_then(|row| row.get(..wide));
        let row = row.ok_or("the picture ends early")?;
        let pixel = |p: &[u8]| [p[0], p[1], p[2], p.get(3).copied().unwrap_or(255)];
        shrink.add(row.chunks_exact(channels).map(pixel));
    }
    Ok(Image {
        small: shrink.small,
        size,
    })
}

fn jpeg(file: impl BufRead, most: u32) -> Result<Image> {
    use jpeg_decoder::{Decoder, PixelFormat};
    let mut decoder = Decoder::new(file);
    decoder.read_info()?;
    let info = decoder.info().ok_or("no picture")?;
    let whole = (u32::from(info.width), u32::from(info.height));
    check(whole, MOST_IN_ROWS)?;
    let turn = decoder.exif_data().map_or(1, orientation);
    let (width, height) = fit(whole, most);
    let least = |side: u32| u16::try_from(side).unwrap_or(u16::MAX);
    let size = decoder.scale(least(width), least(height))?;
    let size = (u32::from(size.0), u32::from(size.1));
    check(size, MOST_PIXELS)?;
    let data = decoder.decode()?;
    let mut shrink = Shrink::new(size, most)?;
    let wide = size.0 as usize;
    match info.pixel_format {
        PixelFormat::L8 => {
            for row in data.chunks_exact(wide) {
                shrink.add(row.iter().map(|v| [*v, *v, *v, 255]));
            }
        }
        PixelFormat::L16 => {
            for row in data.chunks_exact(2 * wide) {
                let high = |v: &[u8; 2]| u16::from_ne_bytes(*v).to_be_bytes()[0];
                let pixels = row.as_chunks::<2>().0.iter();
                shrink.add(pixels.map(|v| [high(v), high(v), high(v), 255]));
            }
        }
        PixelFormat::RGB24 => {
            for row in data.chunks_exact(3 * wide) {
                let pixels = row.as_chunks::<3>().0.iter();
                shrink.add(pixels.map(|[r, g, b]| [*r, *g, *b, 255]));
            }
        }
        PixelFormat::CMYK32 => {
            for row in data.chunks_exact(4 * wide) {
                let mix = |ink: u8, black: u8| {
                    (u16::from(255 - ink) * u16::from(255 - black) / 255) as u8
                };
                let pixels = row.as_chunks::<4>().0.iter();
                shrink.add(pixels.map(|[c, m, y, k]| [mix(*c, *k), mix(*m, *k), mix(*y, *k), 255]));
            }
        }
    }
    let size = if turn >= 5 { (whole.1, whole.0) } else { whole };
    Ok(Image {
        small: turned(shrink.small, turn).ok_or("empty picture")?,
        size,
    })
}

fn png(file: impl BufRead + Seek, most: u32) -> Result<Image> {
    use png::{BitDepth, ColorType, Transformations};
    let mut decoder = png::Decoder::new(file);
    decoder.set_transformations(Transformations::EXPAND | Transformations::STRIP_16);
    let mut reader = decoder.read_info()?;
    let (size, interlaced) = {
        let info = reader.info();
        ((info.width, info.height), info.interlaced)
    };
    // Rows of those do not come from the top to the bottom.
    check(
        size,
        if interlaced {
            MOST_PIXELS
        } else {
            MOST_IN_ROWS
        },
    )?;
    let (color, depth) = reader.output_color_type();
    if depth != BitDepth::Eight {
        return Err("unknown colours".into());
    }
    let mut shrink = Shrink::new(size, most)?;
    let samples = color.samples();
    let mut add = |row: &[u8]| match color {
        ColorType::Grayscale => shrink.add(row.iter().map(|v| [*v, *v, *v, 255])),
        ColorType::GrayscaleAlpha => {
            let pixels = row.as_chunks::<2>().0.iter();
            shrink.add(pixels.map(|[v, a]| [*v, *v, *v, *a]));
        }
        ColorType::Rgb => {
            let pixels = row.as_chunks::<3>().0.iter();
            shrink.add(pixels.map(|[r, g, b]| [*r, *g, *b, 255]));
        }
        ColorType::Rgba => shrink.add(row.as_chunks::<4>().0.iter().copied()),
        ColorType::Indexed => {}
    };
    if interlaced {
        let length = reader.output_buffer_size().ok_or("too large")?;
        let mut data = vec![0; length];
        reader.next_frame(&mut data)?;
        for row in data.chunks_exact(size.0 as usize * samples) {
            add(row);
        }
    } else {
        while let Some(row) = reader.next_row()? {
            add(row.data());
        }
    }
    Ok(Image {
        small: shrink.small,
        size,
    })
}

/// The first picture of an animation.
fn gif(file: impl BufRead, most: u32) -> Result<Image> {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    let mut decoder = options.read_info(file)?;
    let size = (u32::from(decoder.width()), u32::from(decoder.height()));
    check(size, MOST_PIXELS)?;
    let frame = decoder.read_next_frame()?.ok_or("no picture")?;
    let (left, top) = (usize::from(frame.left), usize::from(frame.top));
    let (wide, high) = (usize::from(frame.width), usize::from(frame.height));
    let data = frame.buffer.as_chunks::<4>().0;
    let mut shrink = Shrink::new(size, most)?;
    for y in 0..size.1 as usize {
        // It may cover only a part.
        shrink.add((0..size.0 as usize).map(|x| {
            let inside = (left..left + wide).contains(&x) && (top..top + high).contains(&y);
            let pixel = inside.then(|| data.get((y - top) * wide + x - left));
            pixel.flatten().copied().unwrap_or_default()
        }));
    }
    Ok(Image {
        small: shrink.small,
        size,
    })
}

fn webp(file: impl BufRead + Seek, most: u32) -> Result<Image> {
    let mut decoder = image_webp::WebPDecoder::new(file)?;
    let size = decoder.dimensions();
    check(size, MOST_PIXELS)?;
    let length = decoder.output_buffer_size().ok_or("too large")?;
    let mut data = vec![0; length];
    decoder.read_image(&mut data)?;
    let mut shrink = Shrink::new(size, most)?;
    let wide = size.0 as usize;
    if decoder.has_alpha() {
        for row in data.chunks_exact(4 * wide) {
            shrink.add(row.as_chunks::<4>().0.iter().copied());
        }
    } else {
        for row in data.chunks_exact(3 * wide) {
            let pixels = row.as_chunks::<3>().0.iter();
            shrink.add(pixels.map(|[r, g, b]| [*r, *g, *b, 255]));
        }
    }
    Ok(Image {
        small: shrink.small,
        size,
    })
}

/// How a camera was held, 1 to 8, from the Exif data of a photo.
fn orientation(exif: &[u8]) -> u16 {
    let read = || {
        let big = match exif.get(..4)? {
            b"II*\0" => false,
            b"MM\0*" => true,
            _ => return None,
        };
        let short = |at: usize| {
            let bytes = exif.get(at..at.checked_add(2)?)?.try_into().ok()?;
            Some(if big {
                u16::from_be_bytes(bytes)
            } else {
                u16::from_le_bytes(bytes)
            })
        };
        let long = |at: usize| {
            let bytes = exif.get(at..at.checked_add(4)?)?.try_into().ok()?;
            Some(if big {
                u32::from_be_bytes(bytes)
            } else {
                u32::from_le_bytes(bytes)
            })
        };
        let table = long(4)? as usize;
        let entries = usize::from(short(table)?);
        (0..entries).find_map(|entry| {
            let at = table.checked_add(2 + 12 * entry)?;
            (short(at)? == 0x0112).then(|| short(at + 8))?
        })
    };
    read().filter(|turn| (1..=8).contains(turn)).unwrap_or(1)
}

/// Turn and mirror a picture as an Exif orientation says.
fn turned(picture: Pixmap, turn: u16) -> Option<Pixmap> {
    if turn <= 1 {
        return Some(picture);
    }
    let (w, h) = (picture.width(), picture.height());
    let size = if turn >= 5 { (h, w) } else { (w, h) };
    let mut result = Pixmap::new(size.0, size.1)?;
    let from = picture.data().as_chunks::<4>().0;
    let to = result.data_mut().as_chunks_mut::<4>().0;
    for (at, pixel) in to.iter_mut().enumerate() {
        let (x, y) = (at as u32 % size.0, at as u32 / size.0);
        let (x, y) = match turn {
            2 => (w - 1 - x, y),
            3 => (w - 1 - x, h - 1 - y),
            4 => (x, h - 1 - y),
            5 => (y, x),
            6 => (y, h - 1 - x),
            7 => (w - 1 - y, h - 1 - x),
            _ => (w - 1 - y, x),
        };
        *pixel = from[(y * w + x) as usize];
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_keep_their_shape() {
        assert_eq!(fit((4000, 3000), 128), (128, 96));
        assert_eq!(fit((10, 60_000), 128), (1, 128));
        assert_eq!(fit((20, 10), 128), (20, 10));
    }

    #[test]
    fn shrinking_averages() {
        let mut shrink = Shrink::new((4, 4), 2).unwrap();
        for row in 0..4 {
            let left = if row % 2 == 0 { 0 } else { 100 };
            shrink.add((0..4).map(|x| {
                if x < 2 {
                    [left, 0, 0, 255]
                } else {
                    [200, 200, 200, 0]
                }
            }));
        }
        let data = shrink.small.data().as_chunks::<4>().0;
        // What cannot be seen has no colour.
        assert_eq!(data, [[50, 0, 0, 255], [0; 4], [50, 0, 0, 255], [0; 4]]);
    }

    #[test]
    fn photos_are_turned() {
        let little = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0";
        assert_eq!(orientation(little), 6);
        let big = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x08\0\0";
        assert_eq!(orientation(big), 8);
        for broken in [
            &b""[..],
            b"II*\0\xff\xff\xff\xff",
            b"II*\0\x08\0\0\0\xff\xff",
        ] {
            assert_eq!(orientation(broken), 1);
        }
        // One row, black then white. Held to the right, the first is on top.
        let picture = || {
            let mut picture = Pixmap::new(2, 1).unwrap();
            picture.data_mut()[4] = 255;
            picture
        };
        let red = |turn: u16| -> Vec<u8> {
            let result = turned(picture(), turn).unwrap();
            result.data().chunks(4).map(|p| p[0]).collect()
        };
        let all: Vec<Vec<u8>> = (1..=8).map(red).collect();
        let (first, last) = (vec![0, 255], vec![255, 0]);
        let expected = [&first, &last, &last, &first, &first, &first, &last, &last];
        assert!(all.iter().eq(expected), "{all:?}");
        assert_eq!(turned(picture(), 6).unwrap().height(), 2);
    }

    #[test]
    fn pictures_in_memory_are_read() {
        // Rows of one pixel with two bytes that mean nothing.
        let data = [9, 8, 7, 0, 0, 6, 5, 4];
        let image = raw((1, 2), 5, 3, &data, 8).unwrap();
        assert_eq!(image.small.data(), [9, 8, 7, 255, 6, 5, 4, 255]);
        for (size, stride, channels) in [
            ((1, 3), 5, 3),
            ((0, 1), 5, 3),
            ((2, 1), 5, 3),
            ((1, 1), 5, 5),
            ((60_000, 60_000), 180_000, 3),
        ] {
            assert!(raw(size, stride, channels, &data, 8).is_err(), "{size:?}");
        }
    }

    #[test]
    fn broken_files_are_refused() {
        let folder = std::env::temp_dir().join(format!("oneros-image-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for (name, data) in [
            ("empty", &b""[..]),
            ("text", b"no picture at all, only text"),
            ("jpeg", b"\xff\xd8\xff\xe0\0\x10JFIF\0\x01\x01"),
            ("png", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\xff\xff"),
            ("webp", b"RIFF\0\0\0\0WEBPVP8 "),
            ("gif", b"GIF89a\xff\xff\xff\xff\0\0\0\0"),
        ] {
            let path = folder.join(name);
            std::fs::write(&path, data).unwrap();
            assert!(load(&path, 128).is_err(), "{name}");
        }
        assert!(load(&folder, 128).is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
