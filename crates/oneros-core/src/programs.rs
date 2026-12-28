//! The installed applications as their entries describe them, and our own.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::PathBuf;

use crate::entry::Entry;

/// Our file manager.
pub const FILES: &str = "oneros-files";
const MAX_ENTRY: u64 = 256 * 1024;
/// Our own programs: file name, name, comment, category and icon in a theme.
const OWN: [[&str; 5]; 3] = [
    [
        FILES,
        "Pliki",
        "Menedżer plików, folderów i dysków",
        "FileManager",
        "system-file-manager",
    ],
    [
        "oneros-logs",
        "Dzienniki",
        "Logi systemu i pulpitu",
        "Monitor",
        "utilities-log-viewer",
    ],
    [
        "oneros-tasks",
        "Menedżer zadań",
        "Procesy, aplikacje i zasoby systemu",
        "TaskManager",
        "utilities-system-monitor",
    ],
];

/// Entries for our own programs, as far as they are installed.
pub fn own() -> Vec<Entry> {
    let entry = |[id, name, comment, category, icon]: [&str; 5]| {
        Some(Entry {
            id: id.to_owned(),
            name: name.to_owned(),
            comment: comment.to_owned(),
            command: vec![crate::program(id)?],
            categories: vec!["System".to_owned(), category.to_owned()],
            icon: Some(icon.to_owned()),
            ..Entry::default()
        })
    };
    OWN.into_iter().filter_map(entry).collect()
}

pub fn language() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
        .and_then(|v| v.split(['_', '.', '@']).next().map(str::to_owned))
        .unwrap_or_default()
}

/// Directories with entries, the most important first.
pub fn directories() -> Vec<PathBuf> {
    crate::settings::data_directories()
        .into_iter()
        .map(|path| path.join("applications"))
        .collect()
}

/// Entries by file name. The first directory wins, also when it hides one.
pub fn entries(directories: &[PathBuf], language: &str) -> Vec<Entry> {
    let mut found: BTreeMap<String, Option<Entry>> = BTreeMap::new();
    for directory in directories {
        let Ok(files) = std::fs::read_dir(directory) else {
            continue;
        };
        for file in files.flatten() {
            let name = file.file_name();
            let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".desktop")) else {
                continue;
            };
            if found.contains_key(id) {
                continue;
            }
            let mut text = String::new();
            let read = std::fs::File::open(file.path())
                .and_then(|f| f.take(MAX_ENTRY).read_to_string(&mut text));
            if read.is_ok() {
                found.insert(id.to_owned(), Entry::parse(id, &text, language));
            }
        }
    }
    found.into_values().flatten().collect()
}
