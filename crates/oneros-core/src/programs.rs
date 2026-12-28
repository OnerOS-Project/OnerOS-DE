//! The installed applications as their entries describe them, and our own.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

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

/// Whether a program belongs to the desktop, by the name of its entry or process.
pub fn is_ours(name: &str) -> bool {
    name.starts_with("oneros-")
}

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
            types: if id == FILES {
                vec!["inode/directory".to_owned()]
            } else {
                Vec::new()
            },
            ..Entry::default()
        })
    };
    OWN.into_iter().filter_map(entry).collect()
}

/// xterm often comes without an entry of its own.
pub fn xterm() -> Entry {
    Entry {
        id: "xterm".to_owned(),
        name: "Terminal".to_owned(),
        comment: "Wiersz poleceń".to_owned(),
        command: vec!["xterm".to_owned()],
        categories: vec!["TerminalEmulator".to_owned()],
        ..Entry::default()
    }
}

/// The file that tells other programs about one of ours.
pub(crate) fn file(entry: &Entry) -> String {
    let list = |values: &[String]| values.iter().map(|v| format!("{v};")).collect::<String>();
    let mut program = entry.command[0].replace('%', "%%");
    let plain = |c: char| c.is_alphanumeric() || "/-_.+%".contains(c);
    // `xdg-mime` does not find programs in quotes, so only where it is needed.
    if !program.chars().all(plain) {
        program = program.replace('\\', r"\\").replace('"', r#"\""#);
        // Quoted for the format, and then escaped as all of its values are.
        program = format!("\"{}\"", program.replace('\\', r"\\"));
    }
    format!(
        "[Desktop Entry]\nType=Application\nName={}\nComment={}\nExec={program} %f\n\
         Icon={}\nCategories={}\nMimeType={}\n",
        entry.name,
        entry.comment,
        entry.icon.as_deref().unwrap_or_default(),
        list(&entry.categories),
        list(&entry.types),
    )
}

/// Whether a program can be started, by its path or its name.
pub fn installed(program: &str) -> bool {
    if program.contains('/') {
        return executable(Path::new(program));
    }
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| executable(&dir.join(program))))
}

fn executable(path: &Path) -> bool {
    let bits = std::fs::metadata(path).map_or(0, |data| {
        if data.is_file() {
            data.permissions().mode()
        } else {
            0
        }
    });
    bits & 0o111 != 0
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
            // Ours describe themselves, see `own`.
            if found.contains_key(id) || OWN.iter().any(|own| own[0] == id) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_files_can_be_read_back() {
        for program in ["/opt/oneros/oneros-files", r#"/a b/50% "c\d$"#] {
            let entry = Entry {
                id: FILES.to_owned(),
                name: "Pliki".to_owned(),
                command: vec![program.to_owned()],
                categories: vec!["System".to_owned()],
                types: vec!["inode/directory".to_owned()],
                icon: Some("folder".to_owned()),
                file_at: Some(1),
                ..Entry::default()
            };
            assert_eq!(Entry::parse(FILES, &file(&entry), "pl"), Some(entry));
        }
    }
}
