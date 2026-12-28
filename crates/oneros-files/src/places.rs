//! The side bar: folders of the user, the trash, and disks.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use nix::sys::statvfs::statvfs;
use oneros_core::folders::{folder, home};
use oneros_draw::Icon;

/// What a tab shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Location {
    Folder(PathBuf),
    Trash,
}

pub struct Place {
    pub icon: Icon,
    pub name: String,
    pub location: Location,
}

pub struct Disk {
    pub name: String,
    pub path: PathBuf,
    pub device: PathBuf,
    pub removable: bool,
    /// Bytes.
    pub free: u64,
    pub total: u64,
}

pub fn places() -> Vec<Place> {
    let mut places = Vec::new();
    let mut add = |icon, name: &str, path: PathBuf| {
        places.push(Place {
            icon,
            name: name.to_owned(),
            location: Location::Folder(path),
        });
    };
    let home = home().unwrap_or_else(|_| "/".into());
    add(Icon::Home, "Katalog domowy", home.clone());
    for (icon, name, key, default) in [
        (Icon::Desktop, "Pulpit", "DESKTOP", "Desktop"),
        (Icon::Document, "Dokumenty", "DOCUMENTS", "Documents"),
        (Icon::Download, "Pobrane", "DOWNLOAD", "Downloads"),
        (Icon::Picture, "Obrazy", "PICTURES", "Pictures"),
        (Icon::Music, "Muzyka", "MUSIC", "Music"),
        (Icon::Video, "Wideo", "VIDEOS", "Videos"),
    ] {
        let path = folder(&format!("XDG_{key}_DIR"), default).ok();
        // The home directory stands for "no such folder".
        if let Some(path) = path.filter(|path| path.is_dir() && *path != home) {
            add(icon, name, path);
        }
    }
    places.push(Place {
        icon: Icon::Trash,
        name: "Kosz".to_owned(),
        location: Location::Trash,
    });
    places
}

/// Undo `\040` and the like.
pub fn unescape(text: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((byte, after)) = rest.split_first() {
        let code = after
            .get(..3)
            .filter(|_| *byte == b'\\')
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 8).ok());
        bytes.push(code.unwrap_or(*byte));
        rest = &after[if code.is_some() { 3 } else { 0 }..];
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Mounted disks, each once, without what belongs to the system.
fn mounts(text: &str) -> Vec<(PathBuf, PathBuf)> {
    let mut seen = HashSet::new();
    let mut paths = Vec::new();
    for line in text.lines() {
        let mut words = line.split(' ');
        let (Some(device), Some(path)) = (words.next(), words.next()) else {
            continue;
        };
        let path = PathBuf::from(unescape(path));
        // Others, such as network disks, could keep us waiting.
        let ours = device.starts_with("/dev/") && !device.starts_with("/dev/loop");
        let shown = path == Path::new("/")
            || ["/home", "/media", "/mnt", "/run/media"]
                .iter()
                .any(|start| path.starts_with(start));
        if ours && shown && seen.insert(device.to_owned()) {
            paths.push((unescape(device).into(), path));
        }
    }
    paths
}

pub fn disks() -> Vec<Disk> {
    let text = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    let disk = |(device, path): (PathBuf, PathBuf)| {
        let about = statvfs(&path).ok()?;
        let unit = about.fragment_size();
        let removable = path.starts_with("/media") || path.starts_with("/run/media");
        let name = match path.file_name() {
            None => "System".to_owned(),
            Some(name) => name.to_string_lossy().into_owned(),
        };
        Some(Disk {
            name,
            device,
            path,
            removable,
            free: about.blocks_available() * unit,
            total: about.blocks() * unit,
        })
    };
    mounts(&text).into_iter().filter_map(disk).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_disks_only() {
        let text = "/dev/sda1 / ext4 rw 0 0\n/dev/sda1 /nix/store ext4 ro 0 0\n\
            proc /proc proc rw 0 0\n/dev/sda2 /boot vfat rw 0 0\n\
            /dev/sdb1 /run/media/me/Moje\\040pliki vfat rw 0 0\n\
            server:/x /mnt/x nfs rw 0 0\n/dev/loop0 /mnt/y squashfs ro 0 0\nx\n";
        let expected: [PathBuf; 2] = ["/".into(), "/run/media/me/Moje pliki".into()];
        let found: Vec<_> = mounts(text).into_iter().map(|m| m.1).collect();
        assert_eq!(found, expected);
        assert_eq!(unescape("a\\"), "a\\");
    }
}
