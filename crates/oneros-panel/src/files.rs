//! New files, folders and links on the desktop.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Write as _};
use std::path::{Path, PathBuf};

const MAX_ATTEMPTS: u32 = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
}

/// A folder named in `user-dirs.dirs`, usually translated.
fn named(text: &str, key: &str, home: &Path) -> Option<PathBuf> {
    let value = text
        .lines()
        .find_map(|line| line.trim().strip_prefix(key)?.strip_prefix('='))?
        .trim_matches('"');
    match value.strip_prefix("$HOME") {
        Some(rest) => Some(home.join(rest.trim_start_matches('/'))),
        None => Some(PathBuf::from(value)).filter(|path| path.is_absolute()),
    }
}

fn folder(key: &str, default: &str) -> io::Result<PathBuf> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| io::Error::new(ErrorKind::NotFound, "HOME is not set"))?;
    let names = oneros_core::settings::directory()
        .and_then(|ours| fs::read_to_string(ours.parent()?.join("user-dirs.dirs")).ok());
    let path = names.and_then(|text| named(&text, key, &home));
    Ok(path.unwrap_or_else(|| home.join(default)))
}

/// The path for people to read, with `~` for the home directory.
pub fn short(path: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match home
        .as_deref()
        .and_then(|home| path.strip_prefix(home).ok())
    {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// The folder whose files the desktop shows.
pub fn desktop() -> io::Result<PathBuf> {
    let path = folder("XDG_DESKTOP_DIR", "Desktop")?;
    // The home directory stands for "no desktop folder".
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if home.is_some_and(|home| home == path) {
        return Err(io::Error::new(ErrorKind::NotFound, "no desktop folder"));
    }
    Ok(path)
}

/// Put a link to this file on the desktop.
pub fn link(file: &Path) -> io::Result<()> {
    let directory = desktop()?;
    fs::create_dir_all(&directory)?;
    // Fails if the name is taken.
    std::os::unix::fs::symlink(file, directory.join(file.file_name().unwrap_or_default()))
}

/// Remove a link, and nothing but a link.
pub fn remove_link(path: &Path) -> io::Result<()> {
    if !path.symlink_metadata()?.is_symlink() {
        return Err(io::Error::new(ErrorKind::InvalidInput, "not a link"));
    }
    fs::remove_file(path)
}

/// Create an empty file or folder on the desktop, under a name that is free.
pub fn create(kind: Kind) -> io::Result<PathBuf> {
    create_in(&folder("XDG_DESKTOP_DIR", "Desktop")?, kind)
}

/// Store a picture of the screen in the folder for pictures.
pub fn save_screenshot(png: &[u8]) -> io::Result<PathBuf> {
    save_in(&folder("XDG_PICTURES_DIR", "Pictures")?, png)
}

fn save_in(directory: &Path, png: &[u8]) -> io::Result<PathBuf> {
    fs::create_dir_all(directory)?;
    let time = chrono::Local::now().format("%Y-%m-%d %H.%M.%S");
    let (path, mut file) = first_free(|number| {
        let path = directory.join(match number {
            1 => format!("Zrzut ekranu {time}.png"),
            _ => format!("Zrzut ekranu {time} {number}.png"),
        });
        // Fails if the name is taken, so nothing is ever overwritten.
        File::create_new(&path).map(|file| (path, file))
    })?;
    file.write_all(png)?;
    Ok(path)
}

/// Try names until one is free.
fn first_free<T>(mut create: impl FnMut(u32) -> io::Result<T>) -> io::Result<T> {
    for number in 1..=MAX_ATTEMPTS {
        match create(number) {
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            result => return result,
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

fn create_in(directory: &Path, kind: Kind) -> io::Result<PathBuf> {
    fs::create_dir_all(directory)?;
    let name = match kind {
        Kind::File => "Nowy plik",
        Kind::Folder => "Nowy folder",
    };
    first_free(|number| {
        let path = directory.join(match number {
            1 => name.to_owned(),
            _ => format!("{name} {number}"),
        });
        // Both fail if the name is taken, so nothing is ever overwritten.
        match kind {
            Kind::File => File::create_new(&path).map(drop)?,
            Kind::Folder => fs::create_dir(&path)?,
        }
        Ok(path)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_overwrites() {
        let root = std::env::temp_dir().join(format!("oneros-files-{}", std::process::id()));
        let desktop = root.join("Pulpit");
        let first = create_in(&desktop, Kind::File).unwrap();
        fs::write(&first, "text").unwrap();
        let second = create_in(&desktop, Kind::File).unwrap();
        let folder = create_in(&desktop, Kind::Folder).unwrap();
        let kept = fs::read_to_string(&first).unwrap();
        let is_folder = folder.is_dir();
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(kept, "text");
        assert!(first.ends_with("Nowy plik") && second.ends_with("Nowy plik 2"));
        assert!(folder.ends_with("Nowy folder") && is_folder);
    }

    #[test]
    fn two_screenshots_in_a_second_are_kept() {
        let root = std::env::temp_dir().join(format!("oneros-shots-{}", std::process::id()));
        let paths = [b"1", b"2"].map(|png| save_in(&root, png).unwrap());
        let texts = paths.clone().map(|path| fs::read(path).unwrap());
        fs::remove_dir_all(&root).unwrap();
        assert_ne!(paths[0], paths[1]);
        assert_eq!(texts, [b"1", b"2"]);
    }

    #[test]
    fn only_links_can_be_removed() {
        let root = std::env::temp_dir().join(format!("oneros-links-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let (file, link) = (root.join("file"), root.join("link"));
        fs::write(&file, "text").unwrap();
        std::os::unix::fs::symlink(&file, &link).unwrap();
        let results = [remove_link(&file), remove_link(&link), remove_link(&link)];
        let kept = file.exists() && !link.exists();
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(results.map(|r| r.is_ok()), [false, true, false]);
        assert!(kept);
    }

    #[test]
    fn finds_the_translated_desktop() {
        let home = Path::new("/home/me");
        let find = |text| named(text, "XDG_DESKTOP_DIR", home);
        let text = "# x\nXDG_DESKTOP_DIR=\"$HOME/Pulpit\"\n";
        assert_eq!(find(text), Some("/home/me/Pulpit".into()));
        assert_eq!(find("XDG_DESKTOP_DIR=\"/data/d\""), Some("/data/d".into()));
        assert_eq!(find("XDG_DESKTOP_DIR=\"d\""), None);
        assert_eq!(find(""), None);
    }
}
