//! Thumbnails on the disk, shared with other desktops: the FreeDesktop.org
//! Thumbnail Managing Standard.

use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{BufReader, BufWriter, Write as _};
use std::os::unix::fs::{
    DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _,
};
use std::path::{Path, PathBuf};

use oneros_core::folders::to_uri;
use oneros_draw::Pixmap;

use oneros_image::{self as image, Image};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Size {
    /// For rows and tiles.
    Normal,
    /// For the details.
    Large,
}

impl Size {
    fn pixels(self) -> u32 {
        match self {
            Self::Normal => 128,
            Self::Large => 256,
        }
    }

    fn folder(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Large => "large",
        }
    }
}

const URI: &str = "Thumb::URI";
const CHANGED: &str = "Thumb::MTime";
const WIDTH: &str = "Thumb::Image::Width";
const HEIGHT: &str = "Thumb::Image::Height";

/// Where all thumbnails are.
pub fn folder() -> Option<PathBuf> {
    let absolute = |path: PathBuf| path.is_absolute().then_some(path);
    let cache = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
    let cache = cache.and_then(absolute).or_else(|| {
        let home = oneros_core::folders::home().ok()?;
        Some(home.join(".cache"))
    })?;
    Some(cache.join("thumbnails"))
}

/// The thumbnail of a file, from the cache or a new one.
pub fn thumbnail(path: &Path, size: Size, cache: Option<&Path>) -> Option<Image> {
    let changed = fs::metadata(path).ok()?.mtime().to_string();
    let uri = to_uri(path);
    // Thumbnails of thumbnails would never end.
    let cache = cache.filter(|cache| !path.starts_with(cache));
    let kept = cache.map(|cache| {
        let name = format!("{}.png", hex(&md5(uri.as_bytes())));
        cache.join(size.folder()).join(name)
    });
    if let Some(image) = kept.as_ref().and_then(|kept| read(kept, &uri, &changed)) {
        return Some(image);
    }
    let image = image::load(path, size.pixels()).ok()?;
    if let Some(kept) = kept
        // Small pictures are read as quickly as their thumbnails.
        && image.size.0.max(image.size.1) > size.pixels()
        && let Err(error) = write(&kept, &image, &uri, &changed)
    {
        oneros_core::note!("oneros-files: {}: {error}", kept.display());
    }
    Some(image)
}

/// `None` if it is missing, damaged or about an older file.
fn read(kept: &Path, uri: &str, changed: &str) -> Option<Image> {
    let mut reader = png::Decoder::new(BufReader::new(File::open(kept).ok()?))
        .read_info()
        .ok()?;
    let (mut same, mut size) = ((false, false), (0, 0));
    let info = reader.info();
    if info.width.max(info.height) > 1024 {
        return None;
    }
    for text in &info.uncompressed_latin1_text {
        match text.keyword.as_str() {
            URI => same.0 = text.text == uri,
            CHANGED => same.1 = text.text == changed,
            WIDTH => size.0 = text.text.parse().unwrap_or(0),
            HEIGHT => size.1 = text.text.parse().unwrap_or(0),
            _ => {}
        }
    }
    if same != (true, true) {
        return None;
    }
    // Reads the rest of it only now.
    reader.finish().ok()?;
    let small = Pixmap::load_png(kept).ok()?;
    Some(Image { small, size })
}

fn write(kept: &Path, image: &Image, uri: &str, changed: &str) -> std::io::Result<()> {
    let folder = kept.parent().unwrap_or(Path::new("/"));
    if !folder.is_dir() {
        // They show what may be private.
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)?;
    }
    // Other programs never see half of it.
    let id = format!("{:?}", std::thread::current().id());
    let id: String = id.chars().filter(char::is_ascii_digit).collect();
    let new = folder.join(format!("oneros-{}-{id}.tmp", std::process::id()));
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&new)?;
    file.set_permissions(Permissions::from_mode(0o600))?;
    let result = encode(file, image, uri, changed).and_then(|()| fs::rename(&new, kept));
    if result.is_err() {
        // The first problem is the one to report.
        fs::remove_file(&new).ok();
    }
    result
}

fn encode(file: File, image: &Image, uri: &str, changed: &str) -> std::io::Result<()> {
    let mut file = BufWriter::new(file);
    let small = &image.small;
    let mut encoder = png::Encoder::new(&mut file, small.width(), small.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    for (name, value) in [
        (URI, uri),
        (CHANGED, changed),
        (WIDTH, &image.size.0.to_string()),
        (HEIGHT, &image.size.1.to_string()),
        ("Software", "OnerOS DE"),
    ] {
        encoder.add_text_chunk(name.to_owned(), value.to_owned())?;
    }
    let plain = small.pixels().iter().flat_map(|pixel| {
        let color = pixel.demultiply();
        [color.red(), color.green(), color.blue(), color.alpha()]
    });
    let data: Vec<u8> = plain.collect();
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&data)?;
    writer.finish()?;
    file.flush()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// RFC 1321. Only for the names of files that the standard asks for, so it is
/// not worth a dependency.
fn md5(text: &[u8]) -> [u8; 16] {
    const TURNS: [[u32; 4]; 4] = [
        [7, 12, 17, 22],
        [5, 9, 14, 20],
        [4, 11, 16, 23],
        [6, 10, 15, 21],
    ];
    let table: Vec<u32> = (1..=64)
        .map(|i| (f64::from(i).sin().abs() * 4_294_967_296.0) as u32)
        .collect();
    let mut data = text.to_vec();
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend((text.len() as u64 * 8).to_le_bytes());
    let mut state = [0x6745_2301_u32, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    for block in data.as_chunks::<64>().0 {
        let words: Vec<u32> = block
            .as_chunks::<4>()
            .0
            .iter()
            .map(|word| u32::from_le_bytes(*word))
            .collect();
        let [mut a, mut b, mut c, mut d] = state;
        for step in 0..64 {
            let (mixed, word) = match step / 16 {
                0 => ((b & c) | (!b & d), step),
                1 => ((d & b) | (!d & c), (5 * step + 1) % 16),
                2 => (b ^ c ^ d, (3 * step + 5) % 16),
                _ => (c ^ (b | !d), (7 * step) % 16),
            };
            let sum = a
                .wrapping_add(mixed)
                .wrapping_add(table[step])
                .wrapping_add(words[word]);
            (a, d, c) = (d, c, b);
            b = b.wrapping_add(sum.rotate_left(TURNS[step / 16][step % 4]));
        }
        for (state, new) in state.iter_mut().zip([a, b, c, d]) {
            *state = state.wrapping_add(new);
        }
    }
    let mut result = [0; 16];
    for (bytes, word) in result.as_chunks_mut::<4>().0.iter_mut().zip(state) {
        *bytes = word.to_le_bytes();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_the_standard() {
        assert_eq!(hex(&md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(hex(&md5(b"abc")), "900150983cd24fb0d6963f7d28e17f72");
        // The example in the standard.
        let uri = b"file:///home/jens/photos/me.png";
        assert_eq!(hex(&md5(uri)), "c6ee772d9e49320e97ec29a7eb5b1697");
        let long = [b'a'; 119];
        assert_eq!(hex(&md5(&long)), "8a7bd0732ed6a28ce75f6dabc90e1613");
    }

    #[test]
    fn a_thumbnail_is_kept_until_the_file_changes() {
        let folder = std::env::temp_dir().join(format!("oneros-cache-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (path, cache) = (folder.join("zdjęcie.png"), folder.join("thumbnails"));
        let picture = |red: u8| {
            let mut picture = Pixmap::new(400, 200).unwrap();
            for pixel in picture.data_mut().as_chunks_mut::<4>().0 {
                *pixel = [red, 0, 0, 255];
            }
            picture.save_png(&path).unwrap();
        };
        let look = || {
            let image = thumbnail(&path, Size::Normal, Some(&cache)).unwrap();
            let small = &image.small;
            assert_eq!((small.width(), small.height()), (128, 64));
            assert_eq!(image.size, (400, 200));
            small.data()[0]
        };
        picture(10);
        assert_eq!(look(), 10);
        let kept: Vec<_> = fs::read_dir(cache.join("normal"))
            .unwrap()
            .flatten()
            .collect();
        assert_eq!(kept.len(), 1);
        let kept = kept[0].path();
        assert_eq!(kept.metadata().unwrap().mode() & 0o777, 0o600);
        // From the cache: the file itself is no picture any more.
        let time = path.metadata().unwrap().modified().unwrap();
        let set = |time| {
            let file = OpenOptions::new().write(true).open(&path).unwrap();
            file.set_modified(time).unwrap();
        };
        fs::write(&path, "x").unwrap();
        set(time);
        assert_eq!(look(), 10);
        picture(20);
        set(time + std::time::Duration::from_secs(5));
        assert_eq!(look(), 20);
        // A damaged one is made again.
        fs::write(&kept, "x").unwrap();
        assert_eq!(look(), 20);
        fs::remove_dir_all(&folder).unwrap();
    }
}
