//! What lies on the desktop: the files of its folder, their places and icons.

use std::io::Read as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use oneros_core::color::Rgb;
use oneros_core::entry::{Entry, fold};
use oneros_draw::{Fonts, Icon, Ink, Painter, Pixmap, TextStyle};

use crate::apps::{self, App};
use oneros_ui::look::{Look, SOFT, TEXT};

/// Size of the area of one icon.
pub const TILE: (f32, f32) = (96.0, 88.0);
/// Free space at the edges and between icons.
const GAP: f32 = 8.0;
pub const PICTURE: f32 = 48.0;
const TOP: f32 = 8.0;
const LABEL: TextStyle = TextStyle::normal(12.0);
/// More would cover any screen, and reading them would take long.
const MAX_ITEMS: usize = 300;
const MAX_ENTRY: u64 = 256 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    File,
    Program(Box<Entry>),
    /// Could start anything, and nobody has allowed it.
    Untrusted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub path: PathBuf,
    pub name: String,
    pub kind: Kind,
    /// Only a link, so nothing is lost when it goes.
    pub link: bool,
}

/// The files on the desktop: programs, then folders, then the rest.
pub fn read(folder: &Path, known: &[App]) -> Vec<Item> {
    let Ok(files) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut items: Vec<Item> = files
        .flatten()
        .filter_map(|file| item(file.path(), known))
        .take(MAX_ITEMS)
        .collect();
    items.sort_by_cached_key(|item| {
        let rank = match item.kind {
            Kind::Program(_) => 0,
            Kind::Folder => 1,
            Kind::File | Kind::Untrusted => 2,
        };
        (rank, fold(&item.name), item.path.clone())
    });
    items
}

fn item(path: PathBuf, known: &[App]) -> Option<Item> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    if name.starts_with('.') || name.ends_with('~') {
        return None;
    }
    let link = path.symlink_metadata().is_ok_and(|m| m.is_symlink());
    // Broken links are shown too, so that they can be removed.
    let data = path.metadata().ok();
    let mut item = Item {
        path,
        name,
        kind: Kind::File,
        link,
    };
    let Some(data) = data else {
        return Some(item);
    };
    if data.is_dir() {
        item.kind = Kind::Folder;
    } else if data.is_file()
        && let Some(id) = item.name.strip_suffix(".desktop")
        && let Some(entry) = entry(&item.path, id)
    {
        // As in other desktops, a file has to be executable to start something,
        // unless it only starts what is installed anyway.
        let installed =
            |app: &App| app.entry.command == entry.command && app.entry.terminal == entry.terminal;
        if data.permissions().mode() & 0o111 != 0 || known.iter().any(installed) {
            item.name.clone_from(&entry.name);
            item.kind = Kind::Program(Box::new(entry));
        } else {
            item.kind = Kind::Untrusted;
        }
    }
    Some(item)
}

fn entry(path: &Path, id: &str) -> Option<Entry> {
    let mut text = String::new();
    let file = std::fs::File::open(path).ok()?;
    file.take(MAX_ENTRY).read_to_string(&mut text).ok()?;
    Entry::parse(id, &text, &apps::language())
}

/// Places in columns from the top left, between `top` and `bottom`. Those that
/// do not fit are left out.
pub fn places(count: usize, width: f32, top: f32, bottom: f32) -> Vec<(f32, f32)> {
    let rows = ((bottom - top - GAP) / (TILE.1 + GAP)).max(1.0) as usize;
    let columns = ((width - GAP) / (TILE.0 + GAP)).max(1.0) as usize;
    (0..count.min(rows * columns))
        .map(|index| {
            let x = GAP + (index / rows) as f32 * (TILE.0 + GAP);
            let y = top + GAP + (index % rows) as f32 * (TILE.1 + GAP);
            (x, y)
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub hover: bool,
    pub selected: bool,
}

/// Draw one icon. `below` is the wallpaper there.
pub fn draw(
    fonts: &mut Fonts,
    look: &Look,
    scale: f32,
    item: &Item,
    picture: Option<&Pixmap>,
    below: Option<&Pixmap>,
    state: State,
) -> Option<Painter> {
    let size = |v: f32| (v * scale).round() as u32;
    let mut painter = Painter::new(scale, (size(TILE.0), size(TILE.1)))?;
    match below {
        Some(below) => painter.replace(below),
        None => painter.fill(0.0, 0.0, TILE.0, TILE.1, Rgb::new(0x18, 0x18, 0x18)),
    }
    if state.selected || state.hover {
        let ink = Ink {
            color: if state.selected { look.accent } else { TEXT },
            alpha: if state.selected { 0.35 } else { 0.14 },
        };
        painter.rounded(0.0, 0.0, TILE.0, TILE.1, 10.0, ink);
    }
    let left = (TILE.0 - PICTURE) / 2.0;
    match picture {
        Some(picture) => painter.thumbnail(left, TOP, PICTURE, PICTURE, 0.0, picture),
        None => {
            painter.rounded(
                left,
                TOP,
                PICTURE,
                PICTURE,
                12.0,
                Rgb::new(0x22, 0x25, 0x2d),
            );
            painter.outline(left, TOP, PICTURE, PICTURE, 12.0, look.line);
            let (icon, color) = match &item.kind {
                Kind::Folder => (Some(Icon::Files), look.accent),
                Kind::Program(entry) => (apps::icon(entry), look.accent),
                Kind::File | Kind::Untrusted => (Some(Icon::Editor), SOFT),
            };
            let (center, middle) = (TILE.0 / 2.0, TOP + PICTURE / 2.0);
            match icon {
                Some(icon) => painter.icon(icon, center - 13.0, middle - 13.0, 26.0, color),
                None => {
                    let letter: String = item.name.chars().take(1).collect();
                    let style = TextStyle::strong(22.0);
                    painter.centered(fonts, &letter.to_uppercase(), center, middle, style, color);
                }
            }
        }
    }
    let room = TILE.0 - 8.0;
    let middle = TOP + PICTURE + 17.0;
    let used = fonts.width(&item.name, LABEL, scale);
    let x = ((TILE.0 - used) / 2.0).max(4.0);
    // A dark edge keeps the name readable on any wallpaper.
    let dark = Rgb::new(0, 0, 0);
    for (across, down) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0), (1.0, 1.0)] {
        painter.text_within(
            fonts,
            &item.name,
            x + across,
            middle + down,
            LABEL,
            dark,
            room,
        );
    }
    painter.text_within(fonts, &item.name, x, middle, LABEL, TEXT, room);
    Some(painter)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::apps::tests::sample;

    #[test]
    fn programs_need_permission_unless_installed() {
        let root = std::env::temp_dir().join(format!("oneros-desktop-{}", std::process::id()));
        std::fs::create_dir_all(root.join("Folder")).unwrap();
        let write = |name: &str, command: &str, mode: u32| {
            let text =
                format!("[Desktop Entry]\nType=Application\nName=X {name}\nExec={command}\n");
            let path = root.join(name);
            std::fs::write(&path, text).unwrap();
            std::fs::set_permissions(&path, PermissionsExt::from_mode(mode)).unwrap();
        };
        write("a.desktop", "true", 0o644); // the command of the sample
        write("b.desktop", "evil", 0o644);
        write("c.desktop", "mine", 0o755);
        write(".hidden", "x", 0o644);
        write("notes.txt", "x", 0o644);
        std::os::unix::fs::symlink("/nowhere", root.join("broken")).unwrap();
        let items = read(&root, &sample(&[("Known", "")]).list);
        std::fs::remove_dir_all(&root).unwrap();
        let names: Vec<_> = items.iter().map(|item| item.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "X a.desktop",
                "X c.desktop",
                "Folder",
                "b.desktop",
                "broken",
                "notes.txt"
            ]
        );
        assert_eq!(items[3].kind, Kind::Untrusted);
        assert!(items[4].link && !items[0].link);
        assert!(read(&root, &[]).is_empty());
    }

    #[test]
    fn icons_fill_columns_and_stay_on_the_screen() {
        let list = places(1000, 640.0, 40.0, 420.0);
        assert_eq!(list[..2], [(8.0, 48.0), (8.0, 144.0)]);
        assert!(
            list.iter()
                .all(|(x, y)| x + TILE.0 <= 640.0 && y + TILE.1 <= 420.0)
        );
        assert_eq!(list[3], (112.0, 48.0));
        // Even a tiny screen shows one.
        assert_eq!(places(5, 50.0, 40.0, 60.0).len(), 1);
    }
}
