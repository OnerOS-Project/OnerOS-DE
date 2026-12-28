//! The installed applications: finding, pinning and starting them.

use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::io::Read as _;
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::time::SystemTime;

use oneros_core::entry::{Entry, fold};
use oneros_draw::{Icon, Pixmap};

use crate::face::Face;
use crate::pictures::Pictures;

/// Pinned to the start menu at most.
pub const MAX_PINS: usize = 5;
/// Our own window with the settings, by this name and class.
pub const SETTINGS: &str = "oneros-settings";
pub const CALENDAR: &str = "oneros-calendar";
/// Our own programs.
pub const FILES: &str = "oneros-files";
const LOGS: &str = "oneros-logs";
const MAX_ENTRY: u64 = 256 * 1024;
/// Pixels of a picture from an icon theme, enough for a double scale.
const PICTURE: u32 = 64;

pub struct App {
    pub entry: Entry,
    /// Ours, for a kind of application that we know.
    pub icon: Option<Icon>,
    /// From the icon themes. Loaded when it is first shown: looking for it
    /// takes time, and most are never seen.
    picture: OnceCell<Option<Rc<Pixmap>>>,
    themes: Rc<OnceCell<Pictures>>,
}

impl App {
    pub fn face(&self) -> Face {
        if let Some(icon) = self.icon {
            return Face::Icon(icon);
        }
        let load = || {
            let name = self.entry.icon.as_ref()?;
            let picture = self.themes.get_or_init(pictures).load(name, PICTURE)?;
            Some(Rc::new(picture))
        };
        match self.picture.get_or_init(load) {
            Some(picture) => Face::Picture(picture.clone()),
            None => Face::letter(&self.entry.name),
        }
    }
}

/// The installed icon themes, the chosen one first.
pub fn pictures() -> Pictures {
    let data = oneros_core::settings::data_directories();
    Pictures::new(&data, oneros_core::toolkit::icon_theme().as_deref())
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
pub fn icon(entry: &Entry) -> Option<Icon> {
    [
        ("FileManager", Icon::Files),
        ("Monitor", Icon::Log),
        ("WebBrowser", Icon::Web),
        ("Email", Icon::Mail),
        ("Calendar", Icon::Calendar),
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

pub fn installed(program: &str) -> bool {
    if program.contains('/') {
        return executable(Path::new(program));
    }
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| executable(&dir.join(program))))
}

pub fn language() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
        .and_then(|v| v.split(['_', '.', '@']).next().map(str::to_owned))
        .unwrap_or_default()
}

/// Directories with entries, the most important first.
fn directories() -> Vec<PathBuf> {
    oneros_core::settings::data_directories()
        .into_iter()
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

/// Application names in one of our files, one per line. `None` if the file does
/// not exist, so that the defaults apply.
fn read_names(file: &str) -> Option<Vec<String>> {
    let path = oneros_core::settings::directory()?.join(file);
    let text = std::fs::read_to_string(path).ok()?;
    Some(text.lines().map(|line| line.trim().to_owned()).collect())
}

/// The terminal itself, rather than another application that runs in it.
fn xterm(apps: &[App]) -> Option<usize> {
    let find = |by: fn(&Entry, &str) -> bool| apps.iter().position(|app| by(&app.entry, "xterm"));
    find(Entry::is_named).or_else(|| find(Entry::owns))
}

const PINS: &str = "pins.conf";
const DOCK: &str = "dock.conf";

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
        for (id, name, comment, category) in [
            (FILES, "Pliki", "Foldery, dyski i Kosz", "FileManager"),
            (LOGS, "Dzienniki", "Wpisy systemu i pulpitu", "Monitor"),
        ] {
            // An installed entry could describe it as well.
            let Some(program) = oneros_core::program(id) else {
                continue;
            };
            found.retain(|entry| entry.id != id);
            found.push(Entry {
                id: id.to_owned(),
                name: name.to_owned(),
                comment: comment.to_owned(),
                command: vec![program],
                categories: vec!["System".to_owned(), category.to_owned()],
                ..Entry::default()
            });
        }
        // There are no such programs: the shell opens the windows itself.
        found.push(Entry {
            id: CALENDAR.to_owned(),
            name: "Kalendarz".to_owned(),
            comment: "Dni, wydarzenia i przypomnienia".to_owned(),
            command: vec![CALENDAR.to_owned()],
            categories: vec!["Office".to_owned(), "Calendar".to_owned()],
            ..Entry::default()
        });
        found.push(Entry {
            id: SETTINGS.to_owned(),
            name: "Ustawienia".to_owned(),
            comment: "Wygląd, okna i urządzenia".to_owned(),
            command: vec![SETTINGS.to_owned()],
            categories: vec!["Settings".to_owned()],
            ..Entry::default()
        });
        let mut apps = Self::new(found);
        apps.sources = sources;
        let known = |names: Vec<String>| -> Vec<usize> {
            names
                .iter()
                .filter_map(|id| apps.list.iter().position(|app| app.entry.id == *id))
                .collect()
        };
        let (pins, docked) = (read_names(PINS).map(known), read_names(DOCK).map(known));
        if let Some(mut pins) = pins {
            pins.truncate(MAX_PINS);
            apps.pins = pins;
        }
        apps.docked = docked.unwrap_or(apps.docked);
        apps
    }

    fn new(mut entries: Vec<Entry>) -> Self {
        entries.sort_by_cached_key(|entry| (fold(&entry.name), entry.id.clone()));
        let themes = Rc::default();
        let list: Vec<App> = entries
            .into_iter()
            .map(|entry| App {
                icon: icon(&entry),
                entry,
                picture: OnceCell::new(),
                themes: Rc::clone(&themes),
            })
            .collect();
        // One application of each kind.
        let first = |icon: Icon| {
            let ours = list.iter().position(|app| app.entry.id == FILES);
            let any = || list.iter().position(|app| app.icon == Some(icon));
            ours.filter(|_| icon == Icon::Files).or_else(any)
        };
        // xterm is sure to work on X11, without graphics acceleration too.
        let terminal = xterm(&list);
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
        self.save(PINS, &self.pins);
    }

    /// Pin an application to the dock, or take it away, and remember that.
    pub fn toggle_docked(&mut self, index: usize) {
        match self.docked.iter().position(|app| *app == index) {
            Some(at) => drop(self.docked.remove(at)),
            None => self.docked.push(index),
        }
        self.save_docked();
    }

    /// Move an application within the dock, where `position` counts the docked
    /// ones. One that only runs is docked when it is moved between them.
    /// Returns whether anything changed; [`Self::save_docked`] keeps it.
    pub fn move_docked(&mut self, app: usize, position: usize) -> bool {
        let old = self.docked.iter().position(|docked| *docked == app);
        if old.is_none() && position >= self.docked.len() {
            return false;
        }
        if let Some(old) = old {
            self.docked.remove(old);
        }
        let new = position.min(self.docked.len());
        self.docked.insert(new, app);
        old != Some(new)
    }

    pub fn save_docked(&self) {
        self.save(DOCK, &self.docked);
    }

    fn save(&self, file: &str, apps: &[usize]) {
        let Some(directory) = oneros_core::settings::directory() else {
            return;
        };
        let path = directory.join(file);
        let text: String = apps
            .iter()
            .map(|app| format!("{}\n", self.list[*app].entry.id))
            .collect();
        if let Err(error) = oneros_core::settings::replace(&path, &text) {
            eprintln!("oneros-panel: {}: {error}", path.display());
        }
    }

    /// The terminal for the desktop menu, also if it is not in the dock.
    pub fn terminal(&self) -> Option<usize> {
        let is_terminal = |app: &App| app.icon == Some(Icon::Terminal);
        xterm(&self.list).or_else(|| self.list.iter().position(is_terminal))
    }

    /// The file that describes an application.
    pub fn file(&self, index: usize) -> Option<PathBuf> {
        let name = format!("{}.desktop", self.list[index].entry.id);
        // Not from `sources`: a link has to survive updates, which may move
        // what the directories point to.
        let mut files = directories().into_iter().map(|path| path.join(&name));
        files.find(|path| path.is_file())
    }

    /// Program and arguments that start an application, in a terminal if it
    /// needs one.
    pub fn words(&self, entry: &Entry) -> Option<Vec<String>> {
        let mut words = entry.command.clone();
        if entry.terminal {
            let Some(terminal) = &self.terminal else {
                eprintln!("oneros-panel: {}: no terminal found", entry.id);
                return None;
            };
            words.splice(0..0, [terminal.clone(), "-e".to_owned()]);
        }
        Some(words)
    }

    /// Start a program as our own child, for when the window manager cannot.
    pub fn spawn(&mut self, words: &[String]) {
        self.reap();
        let mut command = Command::new(&words[0]);
        // Its own group, so that it outlives a restart of the panel.
        command
            .args(&words[1..])
            .env_remove("ONEROS_SESSION_PID")
            .stdin(Stdio::null())
            .process_group(0);
        match command.spawn() {
            Ok(child) => self.running.push(child),
            Err(error) => eprintln!("oneros-panel: {}: {error}", words[0]),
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

    #[test]
    fn docked_applications_can_be_moved() {
        let mut apps = sample(&[("a", ""), ("b", ""), ("c", ""), ("d", "")]);
        apps.docked = vec![0, 1, 2];
        assert!(apps.move_docked(0, 2));
        assert_eq!(apps.docked, [1, 2, 0]);
        assert!(!apps.move_docked(0, 9), "already last");
        // One that only runs stays at the end or gets docked.
        assert!(!apps.move_docked(3, 3));
        assert!(apps.move_docked(3, 1));
        assert_eq!(apps.docked, [1, 3, 2, 0]);
    }
}
