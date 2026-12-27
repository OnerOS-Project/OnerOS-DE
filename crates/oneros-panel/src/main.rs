//! Top panel of OnerOS DE: workspaces, search field, status and clock.
//!
//! Usage: oneros-panel [--scale N] [--appearance FILE]
//!
//! Only X11 is supported so far. See `OnerOS-DE-docs/docs/PANEL-AND-DOCK.md`.

mod clock;
mod view;
mod x11;

use std::error::Error;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use oneros_core::appearance::{Appearance, Style};

pub type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

const USAGE: &str = "usage: oneros-panel [--scale N] [--appearance FILE]";
const MAX_SETTINGS: u64 = 64 * 1024;

fn arguments() -> Result<(f32, Option<PathBuf>)> {
    let (mut scale, mut appearance) = (1.0, None);
    let mut arguments = std::env::args_os().skip(1);
    while let Some(name) = arguments.next() {
        let value = arguments.next().ok_or(USAGE)?;
        match name.to_str() {
            Some("--scale") => {
                scale = value
                    .to_str()
                    .and_then(|v| v.parse().ok())
                    .filter(|v| (1.0..=4.0).contains(v))
                    .ok_or("--scale is a number from 1 to 4")?;
            }
            Some("--appearance") => appearance = Some(value.into()),
            _ => return Err(USAGE.into()),
        }
    }
    Ok((scale, appearance))
}

fn settings_file() -> Option<PathBuf> {
    let set = |name| std::env::var_os(name).filter(|v| Path::new(v).is_absolute());
    let config = set("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| set("HOME").map(|home| Path::new(&home).join(".config")))?;
    Some(config.join("oneros/appearance.conf"))
}

/// A mistake in the settings must not take the panel away.
fn load_appearance(path: &Path) -> Appearance {
    let mut text = String::new();
    let read = std::fs::File::open(path)
        .and_then(|file| file.take(MAX_SETTINGS).read_to_string(&mut text));
    let problem = match read {
        Ok(_) => match Appearance::parse(&text) {
            Ok(appearance) => return appearance,
            Err(error) => error.to_string(),
        },
        Err(error) if error.kind() == ErrorKind::NotFound => return Appearance::default(),
        Err(error) => error.to_string(),
    };
    eprintln!(
        "oneros-panel: {}: {problem}; using the default look",
        path.display()
    );
    Appearance::default()
}

fn run() -> Result<()> {
    let (scale, file) = arguments()?;
    let appearance = file
        .or_else(settings_file)
        .map_or_else(Appearance::default, |path| load_appearance(&path));
    if appearance.style == Style::Glass {
        // Glass shows the blurred wallpaper, which nothing provides yet.
        eprintln!("oneros-panel: glass is not available yet, drawing opaque");
    }
    x11::run(scale, &appearance)
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("oneros-panel: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_settings_fall_back_to_the_default_look() {
        let file = std::env::temp_dir().join(format!("oneros-panel-{}", std::process::id()));
        assert_eq!(load_appearance(&file), Appearance::default(), "missing");
        for (content, expected) in [
            (&b"accent = green"[..], "#47b895"),
            (b"\xff\xfe", "#47b895"),
            (b"accent = #60a5fa", "#60a5fa"),
        ] {
            std::fs::write(&file, content).unwrap();
            let accent = load_appearance(&file).accent().to_string();
            std::fs::remove_file(&file).unwrap();
            assert_eq!(accent, expected);
        }
    }
}
