//! New files and folders on the desktop.

use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

const MAX_ATTEMPTS: u32 = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
}

/// The desktop folder named in `user-dirs.dirs`, usually translated.
fn named(text: &str, home: &Path) -> Option<PathBuf> {
    let value = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("XDG_DESKTOP_DIR="))?
        .trim_matches('"');
    match value.strip_prefix("$HOME") {
        Some(rest) => Some(home.join(rest.trim_start_matches('/'))),
        None => Some(PathBuf::from(value)).filter(|path| path.is_absolute()),
    }
}

fn desktop() -> io::Result<PathBuf> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| io::Error::new(ErrorKind::NotFound, "HOME is not set"))?;
    let names = oneros_core::settings::directory()
        .and_then(|ours| fs::read_to_string(ours.parent()?.join("user-dirs.dirs")).ok());
    let path = names.and_then(|text| named(&text, &home));
    Ok(path.unwrap_or_else(|| home.join("Desktop")))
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

/// Create an empty file or folder on the desktop, under a name that is free.
pub fn create(kind: Kind) -> io::Result<PathBuf> {
    create_in(&desktop()?, kind)
}

fn create_in(directory: &Path, kind: Kind) -> io::Result<PathBuf> {
    fs::create_dir_all(directory)?;
    let name = match kind {
        Kind::File => "Nowy plik",
        Kind::Folder => "Nowy folder",
    };
    for number in 1..=MAX_ATTEMPTS {
        let path = directory.join(match number {
            1 => name.to_owned(),
            _ => format!("{name} {number}"),
        });
        // Both fail if the name is taken, so nothing is ever overwritten.
        let created = match kind {
            Kind::File => File::create_new(&path).map(drop),
            Kind::Folder => fs::create_dir(&path),
        };
        match created {
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            result => return result.map(|()| path),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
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
    fn finds_the_translated_desktop() {
        let home = Path::new("/home/me");
        let find = |text| named(text, home);
        let text = "# x\nXDG_DESKTOP_DIR=\"$HOME/Pulpit\"\n";
        assert_eq!(find(text), Some("/home/me/Pulpit".into()));
        assert_eq!(find("XDG_DESKTOP_DIR=\"/data/d\""), Some("/data/d".into()));
        assert_eq!(find("XDG_DESKTOP_DIR=\"d\""), None);
        assert_eq!(find(""), None);
    }
}
