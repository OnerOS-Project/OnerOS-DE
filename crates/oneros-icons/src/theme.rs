//! The icons of applications, as named by `Icon=` in their entries.
//!
//! A simplified lookup: PNG and SVG files in every installed theme, in the
//! directories that themes usually have. Of `index.theme` only the names are
//! read.

use std::ffi::OsString;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use oneros_draw::Pixmap;
use resvg::tiny_skia::Transform;
use resvg::usvg::{ImageHrefResolver, Options, Resolvers, Tree};

/// Directories of sizes to look in, the best for a large icon first.
const SIZES: [&str; 10] = [
    "48", "64", "96", "128", "scalable", "256", "72", "512", "32", "24",
];
const GROUPS: [&str; 6] = [
    "apps",
    "categories",
    "devices",
    "places",
    "actions",
    "mimetypes",
];
const MAX_FILE: u64 = 4 * 1024 * 1024;
const MAX_SIDE: u32 = 1024;

/// Reads no more of `index.theme`, which can be long.
const MAX_INDEX: u64 = 256 * 1024;
/// Themes that a theme builds on, counted together.
const MAX_CHAIN: usize = 16;

/// An installed theme that can be chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    /// Name of its directory, which settings and toolkits use.
    pub id: String,
    pub name: String,
}

/// What `index.theme` says.
#[derive(Default)]
struct Index {
    name: Option<String>,
    parents: Vec<String>,
    /// Themes with pointers only have none.
    has_icons: bool,
    hidden: bool,
}

impl Index {
    fn read(theme: &Path) -> Option<Self> {
        let file = std::fs::File::open(theme.join("index.theme")).ok()?;
        let mut data = Vec::new();
        file.take(MAX_INDEX).read_to_end(&mut data).ok()?;
        Some(Self::parse(&String::from_utf8_lossy(&data)))
    }

    fn parse(text: &str) -> Self {
        let mut index = Self::default();
        // Only the first group is about the theme as a whole.
        let lines = text
            .lines()
            .skip_while(|line| line.trim() != "[Icon Theme]");
        for line in lines.skip(1).take_while(|line| !line.starts_with('[')) {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "Name" => index.name = Some(value.to_owned()).filter(|name| !name.is_empty()),
                "Inherits" => {
                    let names = value.split(',').map(|name| name.trim().to_owned());
                    index.parents = names.filter(|name| !name.is_empty()).collect();
                }
                "Directories" => index.has_icons = !value.is_empty(),
                "Hidden" => index.hidden = value == "true",
                _ => {}
            }
        }
        index
    }
}

/// The installed themes that have icons, by name.
pub fn themes(data: &[PathBuf]) -> Vec<Theme> {
    let mut found: Vec<Theme> = Vec::new();
    for directory in data {
        let Ok(entries) = std::fs::read_dir(directory.join("icons")) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(id) = entry.file_name().into_string() else {
                continue;
            };
            // Every theme falls back to this one, which is not complete.
            if id == "hicolor" || found.iter().any(|theme| theme.id == id) {
                continue;
            }
            if let Some(index) = Index::read(&entry.path())
                && index.has_icons
                && !index.hidden
            {
                let name = index.name.unwrap_or_else(|| id.clone());
                found.push(Theme { id, name });
            }
        }
    }
    found.sort_by_cached_key(|theme| (theme.name.to_lowercase(), theme.id.clone()));
    found
}

pub struct Pictures {
    /// Themes in the order in which they are searched.
    themes: Vec<PathBuf>,
    /// Directories with icons outside of any theme.
    plain: Vec<PathBuf>,
}

impl Pictures {
    /// Search the chosen theme, those it builds on, and then all others. `data`
    /// are the data directories, the most important first.
    pub fn new(data: &[PathBuf], chosen: Option<&str>) -> Self {
        let own = chosen.map_or_else(Vec::new, |chosen| chain(data, chosen));
        let mut themes: Vec<(usize, OsString, PathBuf)> = Vec::new();
        for directory in data {
            let Ok(found) = std::fs::read_dir(directory.join("icons")) else {
                continue;
            };
            for theme in found.flatten() {
                let name = theme.file_name().to_ascii_lowercase();
                let text = name.to_string_lossy();
                let chosen = own.iter().position(|c| c.eq_ignore_ascii_case(&text));
                let rank = match (chosen, text.as_ref()) {
                    (Some(at), _) => at,
                    // Where applications put their own icon.
                    (_, "hicolor") => MAX_CHAIN,
                    // Black on white, only for those who ask for it.
                    (_, text) if text.contains("contrast") => MAX_CHAIN + 2,
                    _ => MAX_CHAIN + 1,
                };
                themes.push((rank, name, theme.path()));
            }
        }
        // Stable, so that the more important directory stays first.
        themes.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        Self {
            themes: themes.into_iter().map(|theme| theme.2).collect(),
            plain: data.iter().map(|d| d.join("pixmaps")).collect(),
        }
    }

    /// Search only this theme and those it builds on, to show what it has.
    pub fn only(data: &[PathBuf], theme: &str) -> Self {
        let paths = |name: String| data.iter().map(move |d| d.join("icons").join(&name));
        let themes = chain(data, theme).into_iter().flat_map(paths);
        Self {
            themes: themes.filter(|path| path.is_dir()).collect(),
            plain: Vec::new(),
        }
    }

    /// The picture for an `Icon=` value, no more than twice as large as `side`.
    pub fn load(&self, name: &str, side: u32) -> Option<Pixmap> {
        let path = self.find(name)?;
        let data = read(&path)?;
        if path.extension().is_some_and(|extension| extension == "svg") {
            return draw(&data, side.max(1));
        }
        let mut picture = decode(&data)?;
        while picture.width().min(picture.height()) >= 2 * side.max(1) {
            picture = halved(&picture)?;
        }
        Some(picture)
    }

    fn find(&self, name: &str) -> Option<PathBuf> {
        let path = Path::new(name);
        if path.is_absolute() {
            return path.is_file().then(|| path.to_owned());
        }
        if name.is_empty() || name.contains('/') {
            return None;
        }
        // Some entries wrongly name the file.
        let name = [".png", ".svg"]
            .into_iter()
            .find_map(|end| name.strip_suffix(end))
            .unwrap_or(name);
        let files = [format!("{name}.png"), format!("{name}.svg")];
        self.themes
            .iter()
            .find_map(|theme| in_theme(theme, &files))
            .or_else(|| {
                self.plain
                    .iter()
                    .find_map(|plain| in_directory(plain, &files))
            })
    }
}

/// The theme and those it builds on, the closest first.
fn chain(data: &[PathBuf], theme: &str) -> Vec<String> {
    let mut chain = vec![theme.to_owned()];
    let mut at = 0;
    while let Some(name) = chain.get(at) {
        let found = data.iter().map(|d| d.join("icons").join(name));
        let index = found.filter_map(|path| Index::read(&path)).next();
        for parent in index.unwrap_or_default().parents {
            // This one comes after all of them.
            let known = chain.contains(&parent) || parent == "hicolor";
            if !known && !parent.contains('/') && chain.len() < MAX_CHAIN {
                chain.push(parent);
            }
        }
        at += 1;
    }
    chain
}

fn in_theme(theme: &Path, files: &[String]) -> Option<PathBuf> {
    SIZES.into_iter().find_map(|size| {
        let square = match size {
            "scalable" => theme.join(size),
            _ => theme.join(format!("{size}x{size}")),
        };
        // Both layouts are common.
        GROUPS.into_iter().find_map(|group| {
            in_directory(&square.join(group), files)
                .or_else(|| in_directory(&theme.join(group).join(size), files))
        })
    })
}

fn in_directory(directory: &Path, files: &[String]) -> Option<PathBuf> {
    files
        .iter()
        .map(|file| directory.join(file))
        .find(|path| path.is_file())
}

fn read(path: &Path) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    let file = std::fs::File::open(path).ok()?;
    file.take(MAX_FILE).read_to_end(&mut data).ok()?;
    Some(data)
}

fn decode(png: &[u8]) -> Option<Pixmap> {
    // The size stands at a fixed place; a huge picture is never decoded.
    let side = |at: usize| Some(u32::from_be_bytes(png.get(at..at + 4)?.try_into().ok()?));
    let sizes = 1..=MAX_SIDE;
    if !sizes.contains(&side(16)?) || !sizes.contains(&side(20)?) {
        return None;
    }
    Pixmap::decode_png(png).ok()
}

/// Draw an SVG file in the middle of a square.
fn draw(svg: &[u8], side: u32) -> Option<Pixmap> {
    // An icon has no reason to load other files, which is allowed by default.
    let resolvers = Resolvers {
        image_href: ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|_, _, _| None),
        },
    };
    let tree = Tree::from_data(svg, &Options::default(), &resolvers).ok()?;
    let (size, side_length) = (tree.size(), side as f32);
    let scale = side_length / size.width().max(size.height());
    let transform = Transform::from_scale(scale, scale).post_translate(
        (side_length - size.width() * scale) / 2.0,
        (side_length - size.height() * scale) / 2.0,
    );
    let mut picture = Pixmap::new(side, side)?;
    resvg::render(&tree, transform, &mut picture.as_mut());
    Some(picture)
}

/// Half as large, each pixel the average of four.
fn halved(picture: &Pixmap) -> Option<Pixmap> {
    let mut small = Pixmap::new(picture.width() / 2, picture.height() / 2)?;
    let (width, stride) = (small.width() as usize, picture.width() as usize * 4);
    let from = picture.data();
    for (index, pixel) in small
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let at = index / width * 2 * stride + index % width * 8;
        for (channel, value) in pixel.iter_mut().enumerate() {
            let sum: u16 = [at, at + 4, at + stride, at + stride + 4]
                .into_iter()
                .map(|at| u16::from(from[at + channel]))
                .sum();
            *value = (sum / 4) as u8;
        }
    }
    Some(small)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_icons_in_every_theme_and_makes_them_small() {
        let root = std::env::temp_dir().join(format!("oneros-pictures-{}", std::process::id()));
        let write = |path: &str, side: u32| {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let mut picture = Pixmap::new(side, side).unwrap();
            picture.data_mut().fill(255);
            std::fs::write(path, picture.encode_png().unwrap()).unwrap();
        };
        write("icons/hicolor/256x256/apps/app.png", 256);
        write("icons/Other/apps/48/app.png", 48);
        write("icons/Other/categories/48/tools.png", 48);
        write("icons/HighContrast/48x48/apps/tools.png", 32);
        write("pixmaps/old.png", 40);
        std::fs::create_dir_all(root.join("icons/hicolor/scalable/apps")).unwrap();
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"/>"#;
        std::fs::write(root.join("icons/hicolor/scalable/apps/drawn.svg"), svg).unwrap();
        std::fs::write(root.join("pixmaps/bad.png"), "no picture").unwrap();
        let data = [root.clone()];
        let side = |chosen: Option<&str>, name: &str| {
            let picture = Pictures::new(&data, chosen).load(name, 48);
            picture.map(|picture| picture.width())
        };
        let absolute = root.join("pixmaps/old.png");
        let results = [
            side(None, "app"),
            side(None, "app.png"),
            side(Some("other"), "app"),
            side(None, "tools"),
            side(None, "old"),
            side(None, "drawn"),
            side(None, absolute.to_str().unwrap()),
            side(None, "bad"),
            side(None, "missing"),
            side(None, "../pixmaps/old"),
        ];
        std::fs::remove_dir_all(&root).unwrap();
        // 256 is halved to 64, which is less than twice the size.
        let expected = [64, 64, 48, 48, 40, 48, 40].map(Some);
        assert_eq!(results[..7], expected);
        assert_eq!(results[7..], [None; 3]);
    }

    #[test]
    fn themes_build_on_others() {
        let root = std::env::temp_dir().join(format!("oneros-themes-{}", std::process::id()));
        let theme = |id: &str, index: &str| {
            let path = root.join("icons").join(id);
            std::fs::create_dir_all(path.join("48x48/apps")).unwrap();
            std::fs::write(path.join("index.theme"), index).unwrap();
        };
        let index = "[Icon Theme]\nName=Zielony\nInherits=Base, hicolor\nDirectories=48x48/apps\n[48x48/apps]\nName=No\n";
        theme("Green", index);
        theme("Base", "[Icon Theme]\nInherits=Green\nDirectories=x\n");
        theme("Pointer", "[Icon Theme]\nName=Pointer\n");
        theme("Aaa", "[Icon Theme]\nHidden=true\nDirectories=x\n");
        let picture = |id: &str, side| {
            let path = root.join(format!("icons/{id}/48x48/apps/app.png"));
            let png = Pixmap::new(side, side).unwrap().encode_png().unwrap();
            std::fs::write(path, png).unwrap();
        };
        picture("Aaa", 40);
        picture("Base", 48);
        let data = [root.clone()];
        let found: Vec<_> = themes(&data).into_iter().map(|t| (t.id, t.name)).collect();
        let wide = |pictures: Pictures| pictures.load("app", 48).map(|p| p.width());
        let results = [
            wide(Pictures::new(&data, Some("Green"))),
            wide(Pictures::new(&data, None)),
            wide(Pictures::only(&data, "Green")),
            wide(Pictures::only(&data, "Pointer")),
        ];
        std::fs::remove_dir_all(&root).unwrap();
        let expected = [("Base", "Base"), ("Green", "Zielony")];
        assert_eq!(found, expected.map(|(a, b)| (a.to_owned(), b.to_owned())));
        assert_eq!(results, [Some(48), Some(40), Some(48), None]);
    }

    #[test]
    fn halving_averages() {
        let mut picture = Pixmap::new(2, 2).unwrap();
        picture.data_mut()[..8].fill(200);
        assert_eq!(halved(&picture).unwrap().data(), [100; 4]);
    }

    #[test]
    fn svg_files_are_scaled_and_centred_without_loading_others() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10">
            <rect width="20" height="10" fill="#ff0000"/>
            <image width="20" height="10" href="/etc/passwd"/></svg>"##;
        let picture = draw(svg.as_bytes(), 40).unwrap();
        let pixel = |x: usize, y: usize| picture.data()[(y * 40 + x) * 4..][..4].to_vec();
        assert_eq!(pixel(20, 20), [255, 0, 0, 255]);
        assert_eq!(pixel(1, 11), [255, 0, 0, 255]);
        assert_eq!(pixel(20, 5), [0; 4]);
        assert!(draw(b"<svg", 40).is_none());
    }
}
