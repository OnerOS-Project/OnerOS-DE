//! What is in a folder, and how it is written for people.

use std::cmp::Ordering;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, Datelike as _, Local, NaiveDate, NaiveDateTime};
use oneros_core::entry::fold;
use oneros_draw::Icon;
use oneros_ui::clock::day_month;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    /// For sorting and searching, without case and accents.
    folded: String,
    pub is_folder: bool,
    pub is_link: bool,
    /// Bytes; `None` for folders and everything that is not a file.
    pub size: Option<u64>,
    pub changed: Option<NaiveDateTime>,
    /// Who may do what, and whose it is.
    pub mode: u32,
    pub owner: u32,
}

fn local(time: SystemTime) -> NaiveDateTime {
    DateTime::<Local>::from(time).naive_local()
}

impl Entry {
    pub fn new(path: PathBuf, name: String) -> Self {
        // Of the target; a link that leads nowhere has nothing.
        let about = fs::metadata(&path).ok();
        let is_link = path.is_symlink();
        Self {
            folded: fold(&name),
            is_folder: about.as_ref().is_some_and(fs::Metadata::is_dir),
            is_link,
            size: about
                .as_ref()
                .filter(|a| a.is_file())
                .map(fs::Metadata::len),
            mode: about.as_ref().map_or(0, MetadataExt::mode),
            owner: about.as_ref().map_or(0, MetadataExt::uid),
            changed: about.and_then(|a| a.modified().ok()).map(local),
            path,
            name,
        }
    }

    pub fn is_hidden(&self) -> bool {
        self.name.starts_with('.')
    }

    pub fn matches(&self, folded: &str) -> bool {
        self.folded.contains(folded)
    }

    /// What follows the last full stop of the name, in lower case.
    pub fn ending(&self) -> &str {
        let parts = self.folded.rsplit_once('.');
        parts.map_or("", |(_, ending)| ending)
    }

    /// Icon and name of the kind, by the ending of the name.
    pub fn kind(&self) -> (Icon, &'static str) {
        if self.is_folder {
            return (Icon::Files, "Folder");
        }
        if self.size.is_none() {
            return if self.is_link {
                (Icon::Document, "Link donikąd")
            } else {
                (Icon::Document, "Plik specjalny")
            };
        }
        match self.ending() {
            "txt" | "md" | "log" | "conf" | "ini" | "csv" => (Icon::Text, "Tekst"),
            "pdf" => (Icon::Document, "PDF"),
            "odt" | "doc" | "docx" | "rtf" => (Icon::Text, "Dokument"),
            "ods" | "xls" | "xlsx" => (Icon::Table, "Arkusz"),
            "odp" | "ppt" | "pptx" => (Icon::Desktop, "Prezentacja"),
            "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "bmp" => (Icon::Picture, "Obraz"),
            "mp3" | "ogg" | "flac" | "wav" | "opus" | "m4a" => (Icon::Music, "Dźwięk"),
            "mp4" | "mkv" | "webm" | "avi" | "mov" => (Icon::Video, "Wideo"),
            "zip" | "tar" | "gz" | "xz" | "zst" | "7z" | "rar" | "bz2" => {
                (Icon::Briefcase, "Archiwum")
            }
            "rs" | "c" | "h" | "py" | "js" | "ts" | "sh" | "html" | "css" | "json" | "toml"
            | "nix" => (Icon::Code, "Kod"),
            "desktop" => (Icon::Apps, "Program"),
            _ => (Icon::Document, "Plik"),
        }
    }
}

pub fn read(folder: &Path) -> io::Result<Vec<Entry>> {
    fs::read_dir(folder)?
        .map(|entry| {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            Ok(Entry::new(entry.path(), name))
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Name,
    Changed,
    Size,
    Kind,
}

impl Order {
    pub fn text(self) -> &'static str {
        match self {
            Self::Name => "nazwa",
            Self::Changed => "data zmiany",
            Self::Size => "rozmiar",
            Self::Kind => "rodzaj",
        }
    }
}

/// Folders always come first.
pub fn sort(entries: &mut [Entry], order: Order, backwards: bool) {
    let by_name = |a: &Entry, b: &Entry| (&a.folded, &a.name).cmp(&(&b.folded, &b.name));
    entries.sort_by(|a, b| {
        let result = match order {
            Order::Name => by_name(a, b),
            Order::Changed => a.changed.cmp(&b.changed),
            Order::Size => a.size.cmp(&b.size),
            Order::Kind => (a.kind().1, a.ending()).cmp(&(b.kind().1, b.ending())),
        };
        let result = if backwards { result.reverse() } else { result };
        b.is_folder
            .cmp(&a.is_folder)
            .then(result)
            .then_with(|| match order {
                Order::Name => Ordering::Equal,
                _ => by_name(a, b),
            })
    });
}

/// As `ls` writes it, such as `rwxr-x---`.
pub fn rights(mode: u32) -> String {
    let letter = |(at, letter)| {
        if mode >> (8 - at) & 1 == 1 {
            letter
        } else {
            '-'
        }
    };
    "rwxrwxrwx".chars().enumerate().map(letter).collect()
}

pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["kB", "MB", "GB", "TB", "PB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 0;
    while value >= 999.5 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    let text = if value < 9.95 && unit > 0 {
        format!("{value:.1}").replace('.', ",")
    } else {
        format!("{value:.0}")
    };
    format!("{text} {}", UNITS[unit])
}

pub fn date(time: NaiveDateTime, today: NaiveDate) -> String {
    let day = time.date();
    let clock = time.format("%H:%M");
    if day == today {
        format!("dziś, {clock}")
    } else if Some(day) == today.pred_opt() {
        format!("wczoraj, {clock}")
    } else if day.year() == today.year() {
        day_month(day)
    } else {
        format!("{} {}", day_month(day), day.year())
    }
}

/// "1 element", "2 elementy", "5 elementów".
pub fn count(number: usize) -> String {
    let word = match (number, number % 10, number % 100) {
        (1, ..) => "element",
        (_, 2..=4, hundred) if !(12..=14).contains(&hundred) => "elementy",
        _ => "elementów",
    };
    format!("{number} {word}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, size: Option<u64>) -> Entry {
        Entry {
            path: name.into(),
            name: name.to_owned(),
            folded: fold(name),
            is_folder: size.is_none(),
            is_link: false,
            size,
            changed: None,
            mode: 0,
            owner: 0,
        }
    }

    #[test]
    fn folders_come_first_in_every_order() {
        let mut list = [
            entry("żaba.txt", Some(5)),
            entry("Zebra", None),
            entry("ara.txt", Some(9)),
            entry("Łąka", None),
        ];
        let names =
            |list: &[Entry]| -> Vec<String> { list.iter().map(|e| e.name.clone()).collect() };
        sort(&mut list, Order::Name, false);
        assert_eq!(names(&list), ["Łąka", "Zebra", "ara.txt", "żaba.txt"]);
        sort(&mut list, Order::Name, true);
        assert_eq!(names(&list), ["Zebra", "Łąka", "żaba.txt", "ara.txt"]);
        sort(&mut list, Order::Size, false);
        assert_eq!(names(&list), ["Łąka", "Zebra", "żaba.txt", "ara.txt"]);
        assert_eq!(rights(0o100_754), "rwxr-xr--");
    }

    #[test]
    fn writes_for_people() {
        let sizes = [0, 999, 1000, 51_200, 999_600, 6_400_000_000, 61_000_000_000];
        assert_eq!(
            sizes.map(size),
            ["0 B", "999 B", "1 kB", "51 kB", "1,0 MB", "6,4 GB", "61 GB"]
        );
        let today = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
        let at = |y, m, d| {
            let day = NaiveDate::from_ymd_opt(y, m, d).unwrap();
            date(day.and_hms_opt(9, 15, 0).unwrap(), today)
        };
        assert_eq!(at(2026, 12, 28), "dziś, 09:15");
        assert_eq!(at(2026, 12, 27), "wczoraj, 09:15");
        assert_eq!(at(2026, 10, 3), "3 października");
        assert_eq!(at(2025, 10, 3), "3 października 2025");
        assert_eq!(
            [1, 2, 5, 12, 22].map(count),
            [
                "1 element",
                "2 elementy",
                "5 elementów",
                "12 elementów",
                "22 elementy"
            ]
        );
    }
}
