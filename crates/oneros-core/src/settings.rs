//! Finding and loading the user's settings.

use std::io::{self, ErrorKind, Read as _};
use std::path::{Path, PathBuf};

use crate::appearance::Appearance;

const MAX_BYTES: u64 = 64 * 1024;

/// The directory of our settings.
pub fn directory() -> Option<PathBuf> {
    Some(base_directory("XDG_CONFIG_HOME", ".config")?.join("oneros"))
}

/// A directory of the XDG specification: the variable, or this place at home.
pub(crate) fn base_directory(variable: &str, default: &str) -> Option<PathBuf> {
    let set = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    set(variable).or_else(|| Some(set("HOME")?.join(default)))
}

/// Where programs keep data of the user.
pub fn data_home() -> Option<PathBuf> {
    base_directory("XDG_DATA_HOME", ".local/share")
}

/// Where our events are kept.
pub fn calendar() -> Option<PathBuf> {
    Some(data_home()?.join("oneros/calendar.ics"))
}

/// Directories with data of applications, such as icons, the most important
/// first.
pub fn data_directories() -> Vec<PathBuf> {
    let system = std::env::var_os("XDG_DATA_DIRS")
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    data_home()
        .into_iter()
        .chain(std::env::split_paths(&system))
        .filter(|path| path.is_absolute())
        .collect()
}

/// The file with the look, unless the user names another.
pub fn appearance_file() -> Option<PathBuf> {
    Some(directory()?.join("appearance.conf"))
}

/// Load the given file, or the user's. A mistake is reported in the name of
/// `component` and leads to the default look: it must not take anything away.
pub fn appearance(component: &str, file: Option<&Path>) -> Appearance {
    let Some(path) = file.map(Path::to_owned).or_else(appearance_file) else {
        return Appearance::default();
    };
    load(&path).unwrap_or_else(|problem| {
        eprintln!(
            "{component}: {}: {problem}; using the default look",
            path.display()
        );
        Appearance::default()
    })
}

/// Write the look to the file. Comments stay; a file with mistakes is kept as
/// `NAME.bad`.
pub fn save_appearance(path: &Path, appearance: &Appearance) -> io::Result<()> {
    // Follow a link instead of replacing it.
    let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let old = match std::fs::read(&path) {
        Ok(old) => String::from_utf8_lossy(&old).into_owned(),
        Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    let mut text = appearance.update(&old);
    if Appearance::parse(&text).as_ref() != Ok(appearance) {
        std::fs::copy(&path, path.with_extension("conf.bad"))?;
        text = appearance.update("");
    }
    replace(&path, &text)
}

/// Replace a file as a whole, so that a crash cannot leave half of it.
pub fn replace(path: &Path, text: &str) -> io::Result<()> {
    if let Some(directory) = path.parent() {
        std::fs::create_dir_all(directory)?;
    }
    let new = path.with_extension("new");
    std::fs::write(&new, text)?;
    std::fs::rename(&new, path)
}

fn load(path: &Path) -> Result<Appearance, String> {
    let mut text = String::new();
    let read =
        std::fs::File::open(path).and_then(|file| file.take(MAX_BYTES).read_to_string(&mut text));
    match read {
        Ok(_) => Appearance::parse(&text).map_err(|e| e.to_string()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Appearance::default()),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_settings_fall_back_to_the_default_look() {
        let file = std::env::temp_dir().join(format!("oneros-settings-{}", std::process::id()));
        let look = |file: &Path| appearance("test", Some(file));
        assert_eq!(look(&file), Appearance::default(), "missing");
        for (content, expected) in [
            (&b"accent = green"[..], "#47b895"),
            (b"\xff\xfe", "#47b895"),
            (b"accent = #60a5fa", "#60a5fa"),
        ] {
            std::fs::write(&file, content).unwrap();
            let accent = look(&file).accent().to_string();
            std::fs::remove_file(&file).unwrap();
            assert_eq!(accent, expected);
        }
    }

    #[test]
    fn saves_and_sets_a_broken_file_aside() {
        let directory = std::env::temp_dir().join(format!("oneros-save-{}", std::process::id()));
        let file = directory.join("sub/appearance.conf");
        let mut look = Appearance::default();
        look.set_glass(80);
        save_appearance(&file, &look).unwrap();
        assert_eq!(appearance("test", Some(&file)), look);
        std::fs::write(&file, "colour = red\n").unwrap();
        save_appearance(&file, &look).unwrap();
        assert_eq!(appearance("test", Some(&file)), look);
        let bad = std::fs::read_to_string(directory.join("sub/appearance.conf.bad"));
        std::fs::remove_dir_all(&directory).unwrap();
        assert_eq!(bad.unwrap(), "colour = red\n");
    }
}
