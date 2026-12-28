//! Which application opens what: kinds of files by their names, and the lists
//! of the freedesktop.org MIME Applications Associations specification.
//!
//! Choices made in our settings go to `oneros-mimeapps.list`, which `xdg-open`,
//! GTK and Qt read before the common list while our desktop runs. Other desktops
//! of the user keep theirs.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use crate::entry::Entry;
use crate::programs;
use crate::settings::{base_directory, data_directories, replace};

const FOLDER: &str = "inode/directory";
const TEXT: &str = "text/plain";
const UNKNOWN: &str = "application/octet-stream";
const LISTS: [&str; 2] = ["oneros-mimeapps.list", "mimeapps.list"];
/// Ways from a kind to more general ones.
const MOST_PARENTS: usize = 32;

/// Kinds of things that people choose an application for. The first type is
/// the one whose choice is shown.
pub const USES: [(&str, &[&str]); 9] = [
    (
        "Przeglądarka",
        &[
            "x-scheme-handler/https",
            "x-scheme-handler/http",
            "text/html",
            "application/xhtml+xml",
        ],
    ),
    ("Poczta", &["x-scheme-handler/mailto"]),
    ("Foldery", &[FOLDER]),
    ("Tekst", &[TEXT]),
    (
        "Obrazy",
        &[
            "image/png",
            "image/jpeg",
            "image/gif",
            "image/webp",
            "image/bmp",
            "image/tiff",
            "image/svg+xml",
        ],
    ),
    (
        "Muzyka",
        &[
            "audio/mpeg",
            "audio/flac",
            "audio/ogg",
            "audio/x-vorbis+ogg",
            "audio/x-opus+ogg",
            "audio/mp4",
            "audio/x-wav",
        ],
    ),
    (
        "Filmy",
        &[
            "video/mp4",
            "video/x-matroska",
            "video/webm",
            "video/x-msvideo",
            "video/quicktime",
            "video/mpeg",
        ],
    ),
    ("PDF", &["application/pdf"]),
    (
        "Archiwa",
        &[
            "application/zip",
            "application/x-compressed-tar",
            "application/x-xz-compressed-tar",
            "application/x-tar",
            "application/x-7z-compressed",
            "application/vnd.rar",
        ],
    ),
];

/// The database of kinds.
#[derive(Default)]
pub struct Kinds {
    /// By what a name ends with, in lower case and without the first dot.
    endings: HashMap<String, (u32, String)>,
    names: HashMap<String, String>,
    parents: HashMap<String, Vec<String>>,
}

impl Kinds {
    pub fn load() -> Self {
        let mut kinds = Self::default();
        for directory in data_directories() {
            let read = |file: &str| fs::read(directory.join("mime").join(file));
            if let Ok(globs) = read("globs2") {
                kinds.add_globs(&String::from_utf8_lossy(&globs));
            }
            if let Ok(parents) = read("subclasses") {
                kinds.add_parents(&String::from_utf8_lossy(&parents));
            }
        }
        kinds
    }

    /// Lines such as `50:image/png:*.png`. Earlier directories win.
    fn add_globs(&mut self, text: &str) {
        for line in text.lines().filter(|line| !line.starts_with('#')) {
            let mut parts = line.splitn(4, ':');
            let (Some(weight), Some(kind), Some(glob)) = (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let weight = weight.parse().unwrap_or(0);
            let special = |text: &str| text.contains(['*', '?', '[']);
            if let Some(ending) = glob.strip_prefix("*.").filter(|e| !special(e)) {
                let ending = ending.to_lowercase();
                let known = self.endings.get(&ending);
                if known.is_none_or(|(old, _)| *old < weight) {
                    self.endings.insert(ending, (weight, kind.to_owned()));
                }
            } else if !special(glob) {
                let name = glob.to_lowercase();
                self.names.entry(name).or_insert_with(|| kind.to_owned());
            }
        }
    }

    fn add_parents(&mut self, text: &str) {
        for (kind, parent) in text.lines().filter_map(|line| line.split_once(' ')) {
            let parents = self.parents.entry(kind.to_owned()).or_default();
            parents.push(parent.to_owned());
        }
    }

    /// The kind by the name alone.
    fn named(&self, name: &str) -> Option<&str> {
        let name = name.to_lowercase();
        if let Some(kind) = self.names.get(&name) {
            return Some(kind);
        }
        // The longest ending first, so `tar.gz` before `gz`.
        let endings = name.match_indices('.').map(|(at, _)| &name[at + 1..]);
        let mut known = endings.filter_map(|ending| self.endings.get(ending));
        known.next().map(|(_, kind)| kind.as_str())
    }

    /// The kind of a file or folder. Unknown names are only looked into to tell
    /// text from other data.
    pub fn of(&self, path: &Path) -> String {
        if path.is_dir() {
            return FOLDER.to_owned();
        }
        let name = path.file_name().map(|name| name.to_string_lossy());
        if let Some(kind) = name.and_then(|name| self.named(&name).map(str::to_owned)) {
            return kind;
        }
        let mut start = Vec::new();
        // Reading a pipe or a device could wait for ever.
        let read = path.is_file()
            && fs::File::open(path)
                .and_then(|file| file.take(512).read_to_end(&mut start))
                .is_ok();
        let is_text = match std::str::from_utf8(&start) {
            Ok(text) => !text.contains('\0'),
            // Cut within a character.
            Err(error) => error.error_len().is_none() && error.valid_up_to() > 0,
        };
        if read && is_text { TEXT } else { UNKNOWN }.to_owned()
    }

    /// The kind itself and more general ones, the closest first.
    fn family(&self, kind: &str) -> Vec<String> {
        let mut family = vec![kind.to_owned()];
        let mut at = 0;
        while at < family.len().min(MOST_PARENTS) {
            for parent in self.parents.get(&family[at]).into_iter().flatten() {
                if !family.contains(parent) {
                    family.push(parent.clone());
                }
            }
            at += 1;
        }
        // The specification says this of all texts.
        if kind.starts_with("text/") && !family.iter().any(|one| one == TEXT) {
            family.push(TEXT.to_owned());
        }
        // Everything is one; that says nothing.
        family.retain(|one| one == kind || one != UNKNOWN);
        family
    }
}

/// One list of associations.
#[derive(Default)]
struct List {
    defaults: Vec<(String, Vec<String>)>,
    added: Vec<(String, Vec<String>)>,
    removed: Vec<(String, Vec<String>)>,
}

impl List {
    fn parse(text: &str) -> Self {
        let mut list = Self::default();
        let mut group = "";
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                group = line;
                continue;
            }
            let Some((kind, names)) = line.split_once('=') else {
                continue;
            };
            let into = match group {
                "[Default Applications]" => &mut list.defaults,
                "[Added Associations]" => &mut list.added,
                "[Removed Associations]" => &mut list.removed,
                _ => continue,
            };
            let names = names.split(';').map(str::trim);
            let names = names.filter_map(|name| name.strip_suffix(".desktop"));
            let names = names.map(str::to_owned).collect();
            into.push((kind.trim().to_owned(), names));
        }
        list
    }
}

fn names<'a>(list: &'a [(String, Vec<String>)], kind: &str) -> impl Iterator<Item = &'a String> {
    let of = move |(one, _): &&(String, Vec<String>)| one == kind;
    list.iter().filter(of).flat_map(|(_, names)| names)
}

/// The installed applications and what they open.
pub struct Openers {
    pub kinds: Kinds,
    apps: Vec<Entry>,
    lists: Vec<List>,
}

impl Openers {
    pub fn load() -> Self {
        let mut apps = programs::own();
        let language = programs::language();
        apps.extend(programs::entries(&programs::directories(), &language));
        if programs::installed("xterm") && !apps.iter().any(|app| app.owns("xterm")) {
            apps.push(programs::xterm());
        }
        let program = |app: &Entry| app.try_exec.clone().unwrap_or(app.command[0].clone());
        apps.retain(|app| programs::installed(&program(app)));
        let read = |path: PathBuf| Some(List::parse(&fs::read_to_string(path).ok()?));
        Self {
            kinds: Kinds::load(),
            apps,
            lists: list_files().into_iter().filter_map(read).collect(),
        }
    }

    fn app(&self, id: &str) -> Option<&Entry> {
        self.apps.iter().find(|app| app.id == id)
    }

    /// What was chosen for a kind, by the user or the distribution.
    fn chosen(&self, kind: &str) -> Option<&Entry> {
        let mut all = self.lists.iter().flat_map(|l| names(&l.defaults, kind));
        all.find_map(|id| self.app(id))
    }

    /// Applications that can open a kind, the one that is used first.
    pub fn able(&self, kind: &str) -> Vec<&Entry> {
        let mut found: Vec<&Entry> = Vec::new();
        for kind in &self.kinds.family(kind) {
            let removed = |id: &String| {
                let mut all = self.lists.iter().flat_map(|l| names(&l.removed, kind));
                all.any(|one| one == id)
            };
            let chosen = self.chosen(kind);
            let added = self.lists.iter().flat_map(|l| names(&l.added, kind));
            let added = added.filter_map(|id| self.app(id));
            let made_for = self.apps.iter().filter(|app| app.types.contains(kind));
            let made_for = made_for.filter(|app| !removed(&app.id));
            for app in chosen.into_iter().chain(added).chain(made_for) {
                if !found.iter().any(|one| one.id == app.id) {
                    found.push(app);
                }
            }
        }
        found
    }

    /// Program and arguments that open this. `None` if nothing is known for it.
    pub fn command(&self, path: &Path) -> Option<Vec<String>> {
        let able = self.able(&self.kinds.of(path));
        able.first()?.opening(path.to_str()?, self.terminal())
    }

    /// Terminals, the one that is used first.
    pub fn terminals(&self) -> Vec<&Entry> {
        let is_one = |app: &&Entry| app.is("TerminalEmulator") && !app.terminal;
        let mut all: Vec<&Entry> = self.apps.iter().filter(is_one).collect();
        let chosen = terminal();
        all.sort_by_key(|app| Some(&app.id) != chosen.as_ref());
        all
    }

    pub fn terminal(&self) -> Option<&Entry> {
        let chosen = terminal();
        let all = self.terminals();
        let chosen = all.iter().find(|app| Some(&app.id) == chosen.as_ref());
        let xterm = || all.iter().find(|app| app.owns("xterm"));
        chosen.or_else(xterm).or(all.first()).copied()
    }
}

/// Files with associations, the most important first.
fn list_files() -> Vec<PathBuf> {
    let mut directories: Vec<PathBuf> = base_directory("XDG_CONFIG_HOME", ".config")
        .into_iter()
        .collect();
    let system = std::env::var_os("XDG_CONFIG_DIRS").unwrap_or_else(|| "/etc/xdg".into());
    directories.extend(std::env::split_paths(&system).filter(|path| path.is_absolute()));
    directories.extend(programs::directories());
    let files = directories.iter();
    files
        .flat_map(|directory| LISTS.map(|name| directory.join(name)))
        .collect()
}

/// Let an application open all of these kinds.
pub fn choose(kinds: &[&str], id: &str) -> io::Result<()> {
    let path = base_directory("XDG_CONFIG_HOME", ".config").map(|path| path.join(LISTS[0]));
    let path = path.ok_or(io::ErrorKind::NotFound)?;
    let old = match fs::read_to_string(&path) {
        Ok(old) => old,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    // Follow a link instead of replacing it.
    let path = path.canonicalize().unwrap_or(path);
    replace(&path, &with_defaults(&old, kinds, id))
}

/// Put choices into the text of a list. All else stays.
fn with_defaults(old: &str, kinds: &[&str], id: &str) -> String {
    const GROUP: &str = "[Default Applications]";
    let mut lines: Vec<String> = Vec::new();
    let mut inside = false;
    for line in old.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            inside = trimmed == GROUP;
        }
        let kind = trimmed.split_once('=').map(|(kind, _)| kind.trim());
        if !(inside && kind.is_some_and(|kind| kinds.contains(&kind))) {
            lines.push(line.to_owned());
        }
    }
    let at = match lines.iter().position(|line| line.trim() == GROUP) {
        Some(at) => at + 1,
        None => {
            lines.push(GROUP.to_owned());
            lines.len()
        }
    };
    let new = kinds.iter().map(|kind| format!("{kind}={id}.desktop"));
    lines.splice(at..at, new);
    lines.join("\n") + "\n"
}

/// The list of terminals that other programs know too, as `xdg-terminal-exec`.
fn terminal_file() -> Option<PathBuf> {
    Some(base_directory("XDG_CONFIG_HOME", ".config")?.join("xdg-terminals.list"))
}

/// The chosen terminal, by the name of its entry.
pub fn terminal() -> Option<String> {
    let text = fs::read_to_string(terminal_file()?).ok()?;
    let mut lines = text.lines().map(str::trim);
    lines.find_map(|line| Some(line.strip_suffix(".desktop")?.to_owned()))
}

pub fn choose_terminal(id: &str) -> io::Result<()> {
    let path = terminal_file().ok_or(io::ErrorKind::NotFound)?;
    let old = fs::read_to_string(&path).unwrap_or_default();
    let new = format!("{id}.desktop");
    let others = old.lines().filter(|line| line.trim() != new);
    let lines: Vec<&str> = std::iter::once(new.as_str()).chain(others).collect();
    replace(&path, &(lines.join("\n") + "\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn openers() -> Openers {
        let mut kinds = Kinds::default();
        kinds.add_globs(
            "# comment\n50:image/png:*.png\n50:application/gzip:*.gz\n\
             50:application/x-compressed-tar:*.tar.gz\n50:text/x-makefile:makefile\n\
             50:text/rust:*.rs\n10:text/odd:*.rs\n50:text/x-c:*.[ch]\nbroken\n",
        );
        kinds.add_parents("application/x-compressed-tar application/gzip\na b\nb a\n");
        let app = |id: &str, types: &str| {
            let text = format!(
                "[Desktop Entry]\nType=Application\nName={id}\nExec={id} --in %f -x\nMimeType={types}"
            );
            Entry::parse(id, &text, "pl").unwrap()
        };
        Openers {
            kinds,
            apps: vec![
                app("viewer", "image/png;"),
                app("paint", "image/png;image/jpeg"),
                app("editor", "text/plain;"),
                app("packer", "application/gzip"),
            ],
            lists: vec![
                List::parse("[Default Applications]\nimage/png=gone.desktop;paint.desktop\n"),
                List::parse(
                    "[Added Associations]\ntext/rust=paint.desktop;\n\
                     [Removed Associations]\nimage/jpeg=paint.desktop\nnonsense",
                ),
            ],
        }
    }

    fn ids(found: &[&Entry]) -> Vec<String> {
        found.iter().map(|app| app.id.clone()).collect()
    }

    #[test]
    fn names_tell_the_kind() {
        let kinds = openers().kinds;
        for (name, kind) in [
            ("a.PNG", Some("image/png")),
            ("my.old.tar.gz", Some("application/x-compressed-tar")),
            ("x.gz", Some("application/gzip")),
            ("Makefile", Some("text/x-makefile")),
            ("main.rs", Some("text/rust")),
            ("main.c", None),
            ("png", None),
        ] {
            assert_eq!(kinds.named(name), kind, "{name}");
        }
        assert_eq!(kinds.of(Path::new("/")), FOLDER);
        assert_eq!(kinds.of(Path::new("/missing")), UNKNOWN);
        assert_eq!(kinds.family("a"), ["a", "b"]);
    }

    #[test]
    fn choices_come_first_and_general_kinds_last() {
        let openers = openers();
        assert_eq!(ids(&openers.able("image/png")), ["paint", "viewer"]);
        assert_eq!(ids(&openers.able("image/jpeg")), [""; 0]);
        assert_eq!(ids(&openers.able("text/rust")), ["paint", "editor"]);
        assert_eq!(
            ids(&openers.able("application/x-compressed-tar")),
            ["packer"]
        );
        let command = openers.command(Path::new("/tmp/a b.png")).unwrap();
        assert_eq!(command, ["paint", "--in", "/tmp/a b.png", "-x"]);
    }

    #[test]
    fn a_choice_changes_only_its_own_lines() {
        let old = "# mine\n[Added Associations]\na/b=x.desktop\n[Default Applications]\na/b=y.desktop;\nc/d=z.desktop\n";
        let new = with_defaults(old, &["a/b"], "new");
        assert_eq!(
            new,
            "# mine\n[Added Associations]\na/b=x.desktop\n[Default Applications]\na/b=new.desktop\nc/d=z.desktop\n"
        );
        assert_eq!(with_defaults(&new, &["a/b"], "new"), new);
        let fresh = with_defaults("", &["a/b", "c/d"], "new");
        assert_eq!(
            fresh,
            "[Default Applications]\na/b=new.desktop\nc/d=new.desktop\n"
        );
    }
}
