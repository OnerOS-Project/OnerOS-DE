//! Finding and loading the user's settings.

use std::io::{ErrorKind, Read as _};
use std::path::{Path, PathBuf};

use crate::appearance::Appearance;

const MAX_BYTES: u64 = 64 * 1024;

/// The directory of our settings.
pub fn directory() -> Option<PathBuf> {
    let set = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let config = set("XDG_CONFIG_HOME").or_else(|| Some(set("HOME")?.join(".config")))?;
    Some(config.join("oneros"))
}

/// Load the given file, or the user's. A mistake is reported in the name of
/// `component` and leads to the default look: it must not take anything away.
pub fn appearance(component: &str, file: Option<PathBuf>) -> Appearance {
    let Some(path) = file.or_else(|| Some(directory()?.join("appearance.conf"))) else {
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
        let look = |file: &Path| appearance("test", Some(file.to_owned()));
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
}
