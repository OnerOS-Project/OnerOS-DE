//! What the file manager remembers: `files.conf` among our settings.
//!
//! ```text
//! view = tiles
//! hidden = off
//! details = on
//! pin = /home/me/Projekty
//! ```

use std::path::{Path, PathBuf};

use oneros_core::settings;

use crate::tab::{Layout, View};

const FILE: &str = "files.conf";
const MOST_PINS: usize = 32;

/// The file, if there is a place for settings.
pub fn path() -> Option<PathBuf> {
    Some(settings::directory()?.join(FILE))
}

/// Lines that make no sense are left out: none of this is worth an error.
fn parse(text: &str, view: &mut View) -> Vec<PathBuf> {
    let mut pins = Vec::new();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        // Names of folders may end with a space.
        let (key, value) = (key.trim(), value.strip_prefix(' ').unwrap_or(value));
        match key {
            "view" => {
                let mut all = Layout::ALL.into_iter();
                view.layout = all.find(|l| l.id() == value).unwrap_or(view.layout);
            }
            "hidden" => view.hidden = value == "on",
            "details" => view.details = value == "on",
            "pin" if value.starts_with('/') && pins.len() < MOST_PINS => pins.push(value.into()),
            _ => {}
        }
    }
    pins
}

fn write(view: View, pins: &[PathBuf]) -> String {
    let word = |on| if on { "on" } else { "off" };
    let mut text = format!(
        "view = {}\nhidden = {}\ndetails = {}\n",
        view.layout.id(),
        word(view.hidden),
        word(view.details)
    );
    // A line cannot hold every name.
    let names = pins.iter().filter_map(|pin| pin.to_str());
    for pin in names.filter(|pin| !pin.contains('\n')) {
        text += &format!("pin = {pin}\n");
    }
    text
}

pub fn load(path: &Path, view: &mut View) -> Vec<PathBuf> {
    parse(&std::fs::read_to_string(path).unwrap_or_default(), view)
}

pub fn save(path: &Path, view: View, pins: &[PathBuf]) {
    if let Err(error) = settings::replace(path, &write(view, pins)) {
        oneros_core::note!("oneros-files: {}: {error}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_what_was_written() {
        let view = View {
            layout: Layout::Tiles,
            hidden: true,
            details: false,
            ..View::default()
        };
        let pins = ["/a b", "/x=y", "/z "].map(PathBuf::from);
        let mut read = View::default();
        assert_eq!(parse(&write(view, &pins), &mut read), pins);
        assert_eq!(
            (read.layout, read.hidden, read.details),
            (Layout::Tiles, true, false)
        );
        let odd = "view = x\npin = here\nsomething\n";
        assert!(parse(odd, &mut read).is_empty());
        assert_eq!(read.layout, Layout::Tiles);
    }
}
