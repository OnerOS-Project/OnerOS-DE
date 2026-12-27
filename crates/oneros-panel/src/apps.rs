//! The installed applications: finding, pinning and starting them.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::SystemTime;

use oneros_core::entry::{Entry, fold};
use oneros_draw::Icon;

/// Pinned to the start menu at most.
pub const MAX_PINS: usize = 5;
const MAX_ENTRY: u64 = 256 * 1024;

pub struct App {
    pub entry: Entry,
    pub icon: Option<Icon>,
}

pub struct Apps {
    /// Sorted by name.
    pub list: Vec<App>,
    /// Indices of what the dock always shows.
    pub docked: Vec<usize>,
    /// Indices of quick launch in the start menu.
    pub pins: Vec<usize>,
    terminal: Option<String>,
    running: Vec<Child>,
    /// Where the list was read from, to notice changes.
    sources: Sources,
}

/// Directories and when they last changed. Links are followed, because some
/// systems replace the target instead of changing it.
type Sources = Vec<(PathBuf, Option<SystemTime>)>;

fn sources() -> Sources {
    directories()
        .into_iter()
        .map(|path| {
            let path = path.canonicalize().unwrap_or(path);
            let changed = path.metadata().and_then(|m| m.modified()).ok();
            (path, changed)
        })
        .collect()
}

/// Icon for the kind of application. The first match counts, from the more
/// specific category to the more general.
fn icon(entry: &Entry) -> Option<Icon> {
    [
        ("FileManager", Icon::Files),
        ("WebBrowser", Icon::Web),
        ("Email", Icon::Mail),
        ("TerminalEmulator", Icon::Terminal),
        ("IDE", Icon::Code),
        ("Development", Icon::Code),
        ("TextEditor", Icon::Editor),
        ("Game", Icon::Game),
        ("Office", Icon::Office),
        ("Graphics", Icon::Picture),
        ("Player", Icon::Music),
        ("Music", Icon::Music),
        ("Audio", Icon::Music),
        ("AudioVideo", Icon::Video),
        ("Settings", Icon::Settings),
    ]
    .into_iter()
    .find_map(|(category, icon)| entry.is(category).then_some(icon))
}

fn executable(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn installed(program: &str) -> bool {
    if program.contains('/') {
        return executable(Path::new(program));
    }
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| executable(&dir.join(program))))
}

fn language() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
        .and_then(|v| v.split(['_', '.', '@']).next().map(str::to_owned))
        .unwrap_or_default()
}

/// Directories with entries, the most important first.
fn directories() -> Vec<PathBuf> {
    let home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")));
    let system = std::env::var_os("XDG_DATA_DIRS")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    home.into_iter()
        .chain(std::env::split_paths(&system))
        .filter(|path| path.is_absolute())
        .map(|path| path.join("applications"))
        .collect()
}

/// Entries by file name. The first directory wins, also when it hides one.
fn entries(directories: &[PathBuf], language: &str) -> Vec<Entry> {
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

fn pins_file() -> Option<PathBuf> {
    Some(oneros_core::settings::directory()?.join("pins.conf"))
}

impl Apps {
    pub fn load() -> Self {
        let sources = sources();
        let directories: Vec<PathBuf> = sources.iter().map(|s| s.0.clone()).collect();
        let mut found = entries(&directories, &language());
        found.retain(|entry| installed(entry.try_exec.as_ref().unwrap_or(&entry.command[0])));
        // xterm often comes without an entry of its own.
        if installed("xterm") && !found.iter().any(|e| e.owns("xterm")) {
            found.push(Entry {
                id: "xterm".to_owned(),
                name: "Terminal".to_owned(),
                comment: "Wiersz poleceń".to_owned(),
                command: vec!["xterm".to_owned()],
                categories: vec!["TerminalEmulator".to_owned()],
                ..Entry::default()
            });
        }
        let mut apps = Self::new(found);
        apps.sources = sources;
        if let Some(pins) = pins_file().and_then(|path| std::fs::read_to_string(path).ok()) {
            apps.pins = pins
                .lines()
                .filter_map(|id| apps.list.iter().position(|app| app.entry.id == id.trim()))
                .take(MAX_PINS)
                .collect();
        }
        apps
    }

    fn new(mut entries: Vec<Entry>) -> Self {
        entries.sort_by_cached_key(|entry| (fold(&entry.name), entry.id.clone()));
        let list: Vec<App> = entries
            .into_iter()
            .map(|entry| App {
                icon: icon(&entry),
                entry,
            })
            .collect();
        // One application of each kind.
        let first = |icon: Icon| list.iter().position(|app| app.icon == Some(icon));
        // xterm is sure to work on X11, without graphics acceleration too.
        let terminal = list.iter().position(|app| app.entry.owns("xterm"));
        let choose = |icons: &[Icon]| {
            icons
                .iter()
                .filter_map(|icon| match icon {
                    Icon::Terminal => terminal.or_else(|| first(*icon)),
                    _ => first(*icon),
                })
                .collect()
        };
        let docked = choose(&[
            Icon::Files,
            Icon::Web,
            Icon::Mail,
            Icon::Editor,
            Icon::Terminal,
        ]);
        let pins = choose(&[Icon::Files, Icon::Web, Icon::Terminal, Icon::Music]);
        Self {
            terminal: terminal.map(|index| list[index].entry.command[0].clone()),
            list,
            docked,
            pins,
            running: Vec::new(),
            sources: Vec::new(),
        }
    }

    /// Read the list again if applications were installed or removed.
    /// Returns whether it did; indices are then no longer valid.
    pub fn refresh(&mut self) -> bool {
        if sources() == self.sources {
            return false;
        }
        let running = std::mem::take(&mut self.running);
        *self = Self::load();
        self.running = running;
        true
    }

    /// Pin or unpin. Returns whether anything changed.
    pub fn toggle_pin(&mut self, index: usize) -> bool {
        if let Some(at) = self.pins.iter().position(|pin| *pin == index) {
            self.pins.remove(at);
        } else if self.pins.len() < MAX_PINS {
            self.pins.push(index);
        } else {
            return false;
        }
        true
    }

    pub fn save_pins(&self) {
        let Some(path) = pins_file() else {
            return;
        };
        let text: String = self
            .pins
            .iter()
            .map(|pin| format!("{}\n", self.list[*pin].entry.id))
            .collect();
        // Replaced as a whole, so that a crash cannot leave half a file.
        let new = path.with_extension("new");
        let saved = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&new, text))
            .and_then(|()| std::fs::rename(&new, &path));
        if let Err(error) = saved {
            eprintln!("oneros-panel: {}: {error}", path.display());
        }
    }

    /// The terminal that the dock offers.
    pub fn terminal(&self) -> Option<usize> {
        let is_terminal = |index: &&usize| self.list[**index].icon == Some(Icon::Terminal);
        self.docked.iter().find(is_terminal).copied()
    }

    pub fn start(&mut self, index: usize) {
        self.reap();
        let entry = &self.list[index].entry;
        let mut words = entry.command.clone();
        if entry.terminal {
            let Some(terminal) = &self.terminal else {
                eprintln!("oneros-panel: {}: no terminal found", entry.id);
                return;
            };
            words.splice(0..0, [terminal.clone(), "-e".to_owned()]);
        }
        let mut command = Command::new(&words[0]);
        // Its own group, so that it outlives a restart of the panel.
        command
            .args(&words[1..])
            .env_remove("ONEROS_SESSION_PID")
            .stdin(Stdio::null())
            .process_group(0);
        match command.spawn() {
            Ok(child) => self.running.push(child),
            Err(error) => eprintln!("oneros-panel: {}: {error}", entry.id),
        }
    }

    /// Let go of applications that have ended. Called when the panel is awake
    /// anyway.
    pub fn reap(&mut self) {
        self.running
            .retain_mut(|child| matches!(child.try_wait(), Ok(None)));
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn sample(names: &[(&str, &str)]) -> Apps {
        let entry = |(name, category): &(&str, &str)| Entry {
            id: fold(name),
            name: (*name).to_owned(),
            comment: "Opis".to_owned(),
            command: vec!["true".to_owned()],
            categories: vec![(*category).to_owned()],
            ..Entry::default()
        };
        Apps::new(names.iter().map(entry).collect())
    }

    #[test]
    fn sorts_and_chooses_one_of_each_kind() {
        let apps = sample(&[
            ("Żaba", "Game"),
            ("Pliki", "FileManager"),
            ("Łącze", "WebBrowser"),
            ("Zebra", "WebBrowser"),
            ("Kod", "Other"),
        ]);
        let names: Vec<_> = apps.list.iter().map(|a| a.entry.name.as_str()).collect();
        assert_eq!(names, ["Kod", "Łącze", "Pliki", "Żaba", "Zebra"]);
        assert_eq!(apps.docked, [2, 1]);
        assert_eq!(apps.list[0].icon, None);
    }

    #[test]
    fn at_most_five_pins() {
        let mut apps = sample(&[
            ("a", ""),
            ("b", ""),
            ("c", ""),
            ("d", ""),
            ("e", ""),
            ("f", ""),
        ]);
        for index in 0..5 {
            assert!(apps.toggle_pin(index));
        }
        assert!(!apps.toggle_pin(5));
        assert!(apps.toggle_pin(0) && apps.toggle_pin(5));
        assert_eq!(apps.pins, [1, 2, 3, 4, 5]);
    }

    #[test]
    fn the_first_directory_wins() {
        let root = std::env::temp_dir().join(format!("oneros-apps-{}", std::process::id()));
        let (user, system) = (root.join("user"), root.join("system"));
        let write = |directory: &Path, name: &str, extra: &str| {
            std::fs::create_dir_all(directory).unwrap();
            let text = format!("[Desktop Entry]\nType=Application\nExec=true\n{extra}\n");
            std::fs::write(directory.join(name), text).unwrap();
        };
        write(&user, "a.desktop", "Name=Mine");
        write(&system, "a.desktop", "Name=Theirs");
        write(&user, "b.desktop", "Name=B\nHidden=true");
        write(&system, "b.desktop", "Name=B");
        write(&system, "c.txt", "Name=C");
        let found = entries(&[user, system, root.join("missing")], "pl");
        std::fs::remove_dir_all(&root).unwrap();
        let names: Vec<_> = found.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Mine"]);
    }
}
