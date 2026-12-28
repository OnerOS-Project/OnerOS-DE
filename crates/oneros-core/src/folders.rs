//! The folders of the user, new files in them, and addresses of files.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Path, PathBuf};

use nix::errno::Errno;
use nix::fcntl::{AT_FDCWD, RenameFlags, renameat2};

const MAX_ATTEMPTS: u32 = 1000;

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

pub fn home() -> io::Result<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(|| io::Error::new(ErrorKind::NotFound, "HOME is not set"))
}

/// Such as `XDG_DESKTOP_DIR`, or the default inside the home directory.
pub fn folder(key: &str, default: &str) -> io::Result<PathBuf> {
    let home = home()?;
    let names = crate::settings::directory()
        .and_then(|ours| fs::read_to_string(ours.parent()?.join("user-dirs.dirs")).ok());
    let path = names.and_then(|text| named(&text, key, &home));
    Ok(path.unwrap_or_else(|| home.join(default)))
}

/// The path for people to read, with `~` for the home directory.
pub fn short(path: &Path) -> String {
    match home().ok().and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// Whether a name can be given to a file.
pub fn check_name(name: &str) -> Result<(), &'static str> {
    match name {
        "" => Err("Nazwa nie może być pusta."),
        "." | ".." => Err("Ta nazwa jest zajęta przez system."),
        _ if name.contains(['/', '\0']) => Err("Nazwa nie może zawierać ukośnika."),
        _ if name.len() > 255 => Err("Nazwa jest za długa."),
        _ => Ok(()),
    }
}

/// Give a file another place on the same disk. Fails if the name is taken.
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    match renameat2(AT_FDCWD, from, AT_FDCWD, to, RenameFlags::RENAME_NOREPLACE) {
        Ok(()) => Ok(()),
        // Some file systems do not know this flag. Then there is a moment
        // between looking and renaming, which is as good as it gets.
        Err(Errno::EINVAL | Errno::ENOSYS) => {
            if to.symlink_metadata().is_ok() {
                return Err(ErrorKind::AlreadyExists.into());
            }
            fs::rename(from, to)
        }
        Err(error) => Err(error.into()),
    }
}

/// Try names until one is free. `create` must fail if a name is taken.
pub fn first_free<T>(mut create: impl FnMut(u32) -> io::Result<T>) -> io::Result<T> {
    for number in 1..=MAX_ATTEMPTS {
        match create(number) {
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            result => return result,
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

/// An empty file, or a folder. Fails if the name is taken, so nothing is ever
/// overwritten.
pub fn create(path: &Path, folder: bool) -> io::Result<()> {
    if folder {
        fs::create_dir(path)
    } else {
        File::create_new(path).map(drop)
    }
}

/// Write bytes other than letters, digits and `-_.~/` as `%XX`.
pub fn escape(path: &Path) -> String {
    let mut text = String::new();
    for byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~/".contains(byte) {
            text.push(char::from(*byte));
        } else {
            text += &format!("%{byte:02X}");
        }
    }
    text
}

pub fn unescape(text: &str) -> Option<PathBuf> {
    let mut bytes = text.bytes();
    let mut path = Vec::new();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let digits = [bytes.next()?, bytes.next()?];
            let digits = std::str::from_utf8(&digits).ok()?;
            path.push(u8::from_str_radix(digits, 16).ok()?);
        } else {
            path.push(byte);
        }
    }
    (!path.contains(&0)).then(|| OsString::from_vec(path).into())
}

pub fn to_uri(path: &Path) -> String {
    format!("file://{}", escape(path))
}

/// Only files of this computer.
pub fn from_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.trim_end().strip_prefix("file://")?;
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    unescape(path).filter(|path| path.is_absolute())
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn addresses_keep_every_byte() {
        let odd = PathBuf::from(OsString::from_vec(b"/a b/\xff%\n\xc5\xbc".to_vec()));
        assert_eq!(to_uri(&odd), "file:///a%20b/%FF%25%0A%C5%BC");
        assert_eq!(from_uri(&to_uri(&odd)), Some(odd));
        assert_eq!(from_uri("file://localhost/a\r"), Some("/a".into()));
        for bad in [
            "http://a/b",
            "file://host/a",
            "file:///%4",
            "file:///%zz",
            "file:///%00",
        ] {
            assert_eq!(from_uri(bad), None, "{bad}");
        }
    }
}
