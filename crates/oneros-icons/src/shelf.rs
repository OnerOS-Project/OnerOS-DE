//! Icons that were loaded already.

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use oneros_core::appearance::Appearance;
use oneros_core::settings::data_directories;
use oneros_core::toolkit::icon_theme;
use oneros_draw::{Icon, Pixmap};

use crate::theme::Pictures;

/// Name and size of an icon.
type Key = (String, u32);

/// Icons of the chosen theme, each loaded when it is first shown: looking for
/// one takes time, and most are never seen.
pub struct Shelf {
    theme: Option<String>,
    /// Whether icons of the theme come before our own symbols.
    first: bool,
    /// The same for our own programs and what they show.
    own_first: bool,
    pictures: OnceCell<Pictures>,
    kept: RefCell<HashMap<Key, Option<Rc<Pixmap>>>>,
}

impl Shelf {
    pub fn new(appearance: &Appearance) -> Self {
        Self {
            theme: icon_theme(appearance.icons.as_deref()),
            first: appearance.theme_icons,
            own_first: appearance.theme_own_icons,
            pictures: OnceCell::new(),
            kept: RefCell::default(),
        }
    }

    /// Whether the theme comes first for one of our programs, or for another.
    pub fn is_first(&self, ours: bool) -> bool {
        if ours { self.own_first } else { self.first }
    }

    /// Whether these settings lead to the same icons.
    pub fn is_for(&self, appearance: &Appearance) -> bool {
        self.first == appearance.theme_icons
            && self.own_first == appearance.theme_own_icons
            && self.theme == icon_theme(appearance.icons.as_deref())
    }

    /// An icon by its name in a theme or its absolute path.
    pub fn get(&self, name: &str, side: u32) -> Option<Rc<Pixmap>> {
        let key = (name.to_owned(), side);
        if let Some(known) = self.kept.borrow().get(&key) {
            return known.clone();
        }
        let load = || Pictures::new(&data_directories(), self.theme.as_deref());
        let pictures = self.pictures.get_or_init(load);
        let picture = pictures.load(name, side).map(Rc::new);
        self.kept.borrow_mut().insert(key, picture.clone());
        picture
    }

    /// The first of these names that there is, if the theme comes
    /// first for what is ours.
    pub fn instead(&self, names: &[&str], side: u32) -> Option<Rc<Pixmap>> {
        let mut names = names.iter().filter(|_| self.own_first);
        names.find_map(|name| self.get(name, side))
    }
}

/// Names for a place in the file manager, by our own symbol for it.
pub fn place_names(icon: Icon) -> &'static [&'static str] {
    match icon {
        Icon::Home => &["user-home", "folder-home", "folder"],
        Icon::Desktop => &["user-desktop", "folder-desktop", "folder"],
        Icon::Document => &["folder-documents", "folder"],
        Icon::Download => &["folder-download", "folder-downloads", "folder"],
        Icon::Picture => &["folder-pictures", "folder"],
        Icon::Music => &["folder-music", "folder"],
        Icon::Video => &["folder-videos", "folder-video", "folder"],
        Icon::Trash => &["user-trash"],
        Icon::Drive => &["drive-harddisk"],
        Icon::Save => &["drive-removable-media", "drive-harddisk"],
        _ => &["folder"],
    }
}

/// Names for a kind of file.
pub fn file_names(ending: &str) -> &'static [&'static str] {
    match ending {
        "pdf" => &["application-pdf", "x-office-document"],
        "odt" | "doc" | "docx" | "rtf" => &["x-office-document"],
        "ods" | "xls" | "xlsx" | "csv" => &["x-office-spreadsheet"],
        "odp" | "ppt" | "pptx" => &["x-office-presentation"],
        "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "bmp" => &["image-x-generic"],
        "mp3" | "ogg" | "flac" | "wav" | "opus" | "m4a" => &["audio-x-generic"],
        "mp4" | "mkv" | "webm" | "avi" | "mov" => &["video-x-generic"],
        "zip" | "tar" | "gz" | "xz" | "zst" | "7z" | "rar" | "bz2" => &["package-x-generic"],
        "html" => &["text-html", "text-x-generic"],
        "rs" | "c" | "h" | "py" | "js" | "ts" | "sh" | "css" | "json" | "toml" | "nix" => {
            &["text-x-script", "text-x-generic"]
        }
        "desktop" => &["application-x-desktop", "application-x-executable"],
        _ => &["text-x-generic"],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_symbols_stay_unless_the_theme_comes_first() {
        let mut look = Appearance::default();
        let shelf = Shelf::new(&look);
        assert!(shelf.is_for(&look) && shelf.instead(&["folder"], 16).is_none());
        look.theme_icons = true;
        assert!(!shelf.is_for(&look));
        let shelf = Shelf::new(&look);
        assert!(shelf.is_first(false) && !shelf.is_first(true));
        look.theme_own_icons = true;
        assert!(!shelf.is_for(&look));
        assert!(shelf.get("no/such/icon", 16).is_none());
        assert!(shelf.get("no/such/icon", 16).is_none(), "remembered");
    }
}
