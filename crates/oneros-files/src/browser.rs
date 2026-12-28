//! What the window does. How it looks is in `draw.rs`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::io::Read as _;
use std::os::fd::{AsFd as _, BorrowedFd};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use nix::sys::inotify::{AddWatchFlags, InitFlags, Inotify, WatchDescriptor};
use nix::unistd::{Uid, User};
use oneros_core::appearance::Appearance;
use oneros_core::folders::{create, first_free, home, short};
use oneros_core::mime::Openers;
use oneros_core::programs::FILES;
use oneros_draw::{Fonts, Icon, Painter};
use oneros_icons::Shelf;
use oneros_ui::parts::{Answer, Popup, Question, Scroll};
use oneros_ui::{App, Button, Clip, Held, Input, Key, Look, Place, Request};
use oneros_ui::{Editing, Fields, Outcome, Text};

use crate::drives::{self, Change, Drive};
use crate::job::{Job, Work, explain};
use crate::kept;
use crate::listing::Order;
use crate::ops;
use crate::places::{self, Disk, Location};
use crate::tab::{Layout, Tab, View};
use crate::thumbs::Thumbs;
use crate::trash;

/// Several changes in a folder lead to one look at it.
const SETTLE: Duration = Duration::from_millis(200);
/// How long the pointer rests on a button until it offers more.
const REST: Duration = Duration::from_millis(250);
const OPENER: &str = "xdg-open";
const MOST_TABS: usize = 12;
/// Files that are opened at once.
const MOST_OPENED: usize = 10;
const MOST_OPENERS: usize = 14;
/// How much of a text the details show.
const PREVIEW: u64 = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// The filter, in the place of the path.
    Filter,
    Tab(usize),
    CloseTab(usize),
    NewTab,
    Back,
    Forward,
    Up,
    New,
    Crumb(usize),
    /// The rest of the field with the path.
    Path,
    More,
    Place(usize),
    Disk(usize),
    Pinned(usize),
    Drive(usize),
    /// The button that offers layouts.
    Layouts,
    Entry(usize),
    /// Free space between and below the entries.
    Ground,
    Do(Action),
}

/// What can also be reached by a menu or a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Open,
    OpenTab,
    /// Offer the applications that can open it.
    OpenWith,
    With(usize),
    Refresh,
    Cut,
    Copy,
    CopyPath,
    Paste,
    Rename,
    Trash,
    NewFolder,
    NewFile,
    SelectAll,
    Hidden,
    Filter,
    Layout(Layout),
    Details,
    /// Keep a folder at the side, or no longer.
    Pin,
    Unpin(usize),
    Mount(usize),
    Unmount(usize),
    Sort(Order),
    Restore,
    Delete,
    Empty,
    Stop,
}

/// What a question is about.
#[derive(Clone, Debug)]
pub enum Subject {
    Create { folder: bool },
    Rename(PathBuf),
    Trash(Vec<PathBuf>),
    Delete(Vec<PathBuf>),
}

pub struct Browser {
    pub tabs: Vec<Tab>,
    pub tab: usize,
    pub view: View,
    pub places: Vec<places::Place>,
    pub disks: Vec<Disk>,
    /// Folders that the user keeps at the side.
    pub pins: Vec<PathBuf>,
    pub drives: Vec<Drive>,
    /// Names of applications for what was chosen last with the right button,
    /// and what they run for it.
    openers: Vec<Opener>,
    context_at: (f32, f32),
    /// A drive is being mounted or let go.
    pub change: Option<Change>,
    /// Names of the owners of files.
    owners: RefCell<HashMap<u32, String>>,
    /// Scrolls the side bar.
    pub side: Scroll,
    /// When to offer the layouts, while the pointer rests on their button.
    offer_at: Option<Instant>,
    /// The popup goes away with the pointer.
    offered: bool,
    /// Where the settings are kept.
    kept: Option<PathBuf>,
    pub size: (f32, f32),
    /// Where everything was drawn last, the topmost at the end.
    pub spots: Vec<(Control, Place)>,
    /// Folders in the field with the path, as drawn last.
    pub crumbs: Vec<PathBuf>,
    pub hover: Option<Control>,
    pub focus: Option<Control>,
    /// The path that is being typed.
    pub path: Option<Text>,
    /// Keys that mark or remove are for the filter, not for the files.
    filtering: bool,
    pub editing: Editing,
    pub popup: Option<Popup<Action>>,
    pub question: Option<Question<Subject>>,
    pub job: Option<Job>,
    /// Something went wrong.
    pub message: Option<String>,
    /// The start of the selected text file.
    pub preview: Option<(PathBuf, Vec<String>)>,
    /// Icons of the theme.
    pub shelf: Shelf,
    pub thumbs: Thumbs,
    watcher: Inotify,
    watched: Option<(PathBuf, WatchDescriptor)>,
    read_at: Option<Instant>,
}

/// An application for what is chosen.
struct Opener {
    name: String,
    icon: Option<String>,
    /// One for each file.
    commands: Vec<Vec<String>>,
}

/// Size to load icons of applications in, enough for twice the scale.
const APP: u32 = 48;

impl Browser {
    /// Show a folder, or the folder of a file.
    pub fn new(path: PathBuf) -> oneros_x11::Result<Self> {
        let view = View::default();
        let (folder, file) = match path.parent() {
            Some(parent) if path.is_file() => (parent.to_owned(), Some(path)),
            _ => (path, None),
        };
        let mut tab = Tab::new(Location::Folder(folder), view);
        tab.select_paths(file.as_slice());
        let flags = InitFlags::IN_NONBLOCK | InitFlags::IN_CLOEXEC;
        let mut browser = Self {
            tabs: vec![tab],
            tab: 0,
            view,
            places: places::places(),
            disks: places::disks(),
            pins: Vec::new(),
            drives: drives::drives(),
            openers: Vec::new(),
            context_at: (0.0, 0.0),
            change: None,
            owners: RefCell::default(),
            side: Scroll::default(),
            offer_at: None,
            offered: false,
            kept: None,
            size: (0.0, 0.0),
            spots: Vec::new(),
            crumbs: Vec::new(),
            hover: None,
            focus: None,
            path: None,
            filtering: false,
            editing: Editing::default(),
            popup: None,
            question: None,
            job: None,
            message: None,
            preview: None,
            shelf: Shelf::new(&Appearance::default()),
            thumbs: Thumbs::new()?,
            watcher: Inotify::init(flags)?,
            watched: None,
            read_at: None,
        };
        // Drives come and go. Without it, F5 still works.
        let flags = AddWatchFlags::IN_MOVED_TO | AddWatchFlags::IN_DELETE;
        browser.watcher.add_watch(drives::UDEV, flags).ok();
        browser.watch();
        browser.look();
        Ok(browser)
    }

    /// Use the settings in this file, and keep changes there.
    pub fn remember(&mut self, path: PathBuf) {
        self.pins = kept::load(&path, &mut self.view);
        self.kept = Some(path);
        self.arrange();
    }

    fn keep(&self) {
        if let Some(path) = &self.kept {
            kept::save(path, self.view, &self.pins);
        }
    }

    /// Name of the user with this number.
    pub fn owner(&self, number: u32) -> String {
        let find = || {
            let user = User::from_uid(Uid::from_raw(number)).ok().flatten();
            user.map_or_else(|| number.to_string(), |user| user.name)
        };
        let mut owners = self.owners.borrow_mut();
        owners.entry(number).or_insert_with(find).clone()
    }

    /// The folder that a command for the side bar is about: the selected one,
    /// or the one that is shown.
    fn pinnable(&self) -> Option<PathBuf> {
        let tab = self.now();
        match tab.single() {
            Some(entry) => entry.is_folder.then(|| entry.path.clone()),
            None if tab.selected.is_empty() => tab.folder().map(Path::to_owned),
            None => None,
        }
    }

    fn is_pinned(&self) -> bool {
        self.pinnable()
            .is_some_and(|path| self.pins.contains(&path))
    }

    /// Mount a drive, or let a disk go.
    fn change_drive(&mut self, device: &Path, name: &str, mount: bool) {
        if self.change.is_some() {
            return;
        }
        self.message = None;
        match Change::start(device, name, mount) {
            Ok(change) => self.change = Some(change),
            Err(problem) => self.message = Some(problem),
        }
    }

    pub fn now(&self) -> &Tab {
        &self.tabs[self.tab]
    }

    fn now_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.tab]
    }

    pub fn in_trash(&self) -> bool {
        self.now().location == Location::Trash
    }

    /// Hear of changes in the folder that is shown.
    fn watch(&mut self) {
        let path = match &self.now().location {
            Location::Folder(path) => Some(path.clone()),
            Location::Trash => trash::home().ok().map(|trash| trash.join("files")),
        };
        if self.watched.as_ref().map(|w| &w.0) == path.as_ref() {
            return;
        }
        if let Some((_, old)) = self.watched.take() {
            // Fails if the folder is gone.
            self.watcher.rm_watch(old).ok();
        }
        let flags = AddWatchFlags::IN_CREATE
            | AddWatchFlags::IN_DELETE
            | AddWatchFlags::IN_MOVE
            | AddWatchFlags::IN_CLOSE_WRITE
            | AddWatchFlags::IN_ATTRIB
            | AddWatchFlags::IN_ONLYDIR;
        // Without it, F5 still works.
        self.watched = path.and_then(|path| {
            let watch = self.watcher.add_watch(&path, flags).ok()?;
            Some((path, watch))
        });
    }

    fn read(&mut self) {
        let view = self.view;
        self.now_mut().read(view);
        self.disks = places::disks();
        self.drives = drives::drives();
        self.preview = None;
        self.look();
    }

    fn arrange(&mut self) {
        let view = self.view;
        for tab in &mut self.tabs {
            tab.arrange(view);
        }
    }

    pub fn go(&mut self, location: Location) {
        let view = self.view;
        self.now_mut().go(location, view);
        self.arrived();
    }

    /// Another folder is shown now.
    fn arrived(&mut self) {
        self.path = None;
        self.message = None;
        self.watch();
        self.look();
    }

    fn turn_to(&mut self, tab: usize) {
        self.tab = tab.min(self.tabs.len() - 1);
        // It may have changed while another was shown.
        self.arrived();
        self.read();
    }

    fn open_tab(&mut self, location: Location) {
        if self.tabs.len() < MOST_TABS {
            self.tabs
                .insert(self.tab + 1, Tab::new(location, self.view));
            self.turn_to(self.tab + 1);
        }
    }

    fn close_tab(&mut self, tab: usize, requests: &mut Vec<Request>) {
        if self.tabs.len() == 1 {
            requests.push(Request::Close);
            return;
        }
        self.tabs.remove(tab);
        let next = if tab < self.tab {
            self.tab - 1
        } else {
            self.tab
        };
        self.turn_to(next);
    }

    /// Read the start of the selected file for the details.
    fn look(&mut self) {
        let entry = self.now().single();
        let file =
            entry.filter(|e| e.size.is_some() && matches!(e.kind().0, Icon::Text | Icon::Code));
        let Some(path) = file.map(|e| e.path.clone()) else {
            self.preview = None;
            return;
        };
        if self.preview.as_ref().is_some_and(|p| p.0 == path) {
            return;
        }
        let mut data = Vec::new();
        let read = fs::File::open(&path).and_then(|file| file.take(PREVIEW).read_to_end(&mut data));
        let lines = String::from_utf8_lossy(&data);
        // Documents have the same icon, but are no text.
        let is_text = read.is_ok() && !data.contains(&0);
        let lines = lines.lines().take(7).filter(|_| is_text);
        self.preview = Some((path, lines.map(|line| line.replace('\t', "    ")).collect()));
    }

    fn start(&mut self, work: Work, paths: Vec<PathBuf>, folder: PathBuf) {
        if paths.is_empty() {
            return;
        }
        if self.job.is_some() {
            self.message = Some("Poczekaj, aż skończy się to, co trwa.".to_owned());
            return;
        }
        self.message = None;
        match Job::start(work, paths, folder) {
            Ok(job) => self.job = Some(job),
            Err(error) => self.message = Some(error.to_string()),
        }
    }

    /// Open a file with the application that is used for its kind.
    fn open_file(&mut self, path: &Path, openers: &Openers) {
        match openers.command(path) {
            Some(words) => self.run(&words),
            // It may know a way that we do not.
            None => {
                let path = path.to_string_lossy().into_owned();
                self.run(&[OPENER.to_owned(), path]);
            }
        }
    }

    fn run(&mut self, words: &[String]) {
        let mut command = Command::new(&words[0]);
        command
            .args(&words[1..])
            .stdin(Stdio::null())
            .env_remove("ONEROS_SESSION_PID");
        // Its own group, so that it stays when we close.
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        match command.spawn() {
            // Waits for its end; some programs only end with their window.
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
            }
            Err(_) => self.message = Some(format!("Brak programu {}.", words[0])),
        }
    }

    fn open(&mut self, in_tab: bool) {
        if self.in_trash() {
            self.message = Some("Najpierw przywróć to z Kosza.".to_owned());
            return;
        }
        let tab = self.now();
        let chosen: Vec<(PathBuf, bool)> = tab
            .all()
            .filter(|entry| tab.selected.contains(&entry.path))
            .map(|entry| (entry.path.clone(), entry.is_folder))
            .collect();
        if let [(path, true)] = &chosen[..] {
            let location = Location::Folder(path.clone());
            if in_tab {
                self.open_tab(location);
            } else {
                self.go(location);
            }
            return;
        }
        if chosen.len() > MOST_OPENED {
            self.message = Some("Zaznacz najwyżej 10 plików, żeby je otworzyć.".to_owned());
            return;
        }
        let openers = Openers::load();
        for (path, is_folder) in chosen {
            if !is_folder {
                self.open_file(&path, &openers);
            }
        }
    }

    /// Find what can open all that is chosen, if it is of one kind.
    fn find_openers(&mut self) {
        self.openers.clear();
        let chosen = self.now().chosen();
        if self.in_trash() || chosen.is_empty() || chosen.len() > MOST_OPENED {
            return;
        }
        let openers = Openers::load();
        let mut kinds = chosen.iter().map(|path| openers.kinds.of(path));
        let Some(kind) = kinds.next().filter(|kind| kinds.all(|one| one == *kind)) else {
            return;
        };
        // We are one of them for folders, and shown already.
        let able = openers
            .able(&kind)
            .into_iter()
            .filter(|app| app.id != FILES);
        let terminal = openers.terminal();
        self.openers = able
            .take(MOST_OPENERS)
            .filter_map(|app| {
                let commands = chosen
                    .iter()
                    .map(|path| app.opening(path.to_str()?, terminal));
                Some(Opener {
                    name: app.name.clone(),
                    icon: app.icon.clone(),
                    commands: commands.collect::<Option<_>>()?,
                })
            })
            .collect();
    }

    fn offer_openers(&mut self) {
        let names = self.openers.iter().enumerate();
        let items = names.map(|(at, app)| (Icon::Apps, app.name.clone(), Action::With(at)));
        let picture = |app: &Opener| self.shelf.get(app.icon.as_ref()?, APP);
        let pictures = self.openers.iter().map(picture).collect();
        self.offered = false;
        let popup = Popup::new(self.context_at, self.size, items.collect());
        self.popup = Some(popup.with_pictures(pictures));
    }

    fn open_with(&mut self, at: usize) {
        for words in self.openers[at].commands.clone() {
            self.run(&words);
        }
    }

    fn go_up(&mut self) {
        let parent = self.now().folder().and_then(Path::parent);
        if let Some(parent) = parent.map(Path::to_owned) {
            self.go(Location::Folder(parent));
        }
    }

    /// Whether a command makes sense now.
    pub fn can(&self, command: Action) -> bool {
        let trash = self.in_trash();
        let chosen = self.now().selected.len();
        match command {
            Action::Cut | Action::Copy | Action::Trash => !trash && chosen > 0,
            Action::CopyPath => !trash && chosen > 0,
            Action::Open => !trash && chosen > 0,
            Action::OpenWith => !trash && !self.openers.is_empty(),
            Action::With(at) => at < self.openers.len(),
            Action::OpenTab => !trash && self.now().single().is_some_and(|entry| entry.is_folder),
            Action::Rename => !trash && chosen == 1,
            Action::Paste | Action::NewFolder | Action::NewFile => {
                !trash && self.now().problem.is_none()
            }
            Action::Pin => !trash && self.pinnable().is_some(),
            Action::Mount(_) => self.change.is_none(),
            Action::Unmount(at) => {
                self.change.is_none() && self.disks.get(at).is_some_and(|disk| disk.removable)
            }
            Action::Restore | Action::Delete => trash && chosen > 0,
            Action::Empty => trash && !self.now().entries.is_empty(),
            Action::Stop => self.job.is_some(),
            _ => true,
        }
    }

    pub fn act(&mut self, command: Action, requests: &mut Vec<Request>) {
        if !self.can(command) {
            return;
        }
        let chosen = self.now().chosen();
        match command {
            Action::Open => self.open(false),
            Action::OpenTab => self.open(true),
            Action::OpenWith => self.offer_openers(),
            Action::With(at) => self.open_with(at),
            Action::Refresh => {
                self.places = places::places();
                self.read();
            }
            Action::Cut | Action::Copy => {
                let cut = command == Action::Cut;
                requests.push(Request::Copy(Clip::Files { paths: chosen, cut }));
            }
            Action::CopyPath => {
                let paths: Vec<_> = chosen.iter().map(|p| p.display().to_string()).collect();
                requests.push(Request::Copy(Clip::Text(paths.join("\n"))));
            }
            Action::Paste => requests.push(Request::Paste),
            Action::Trash => self.ask_trash(chosen),
            Action::Restore => self.start(Work::Restore, chosen, PathBuf::new()),
            Action::Rename => self.ask_name(),
            Action::NewFolder | Action::NewFile => {
                let folder = command == Action::NewFolder;
                let (title, name) = if folder {
                    ("Nowy folder", "Nowy folder")
                } else {
                    ("Nowy plik", "Nowy plik.txt")
                };
                let place = self.now().folder().map(short).unwrap_or_default();
                let detail = format!("W folderze {place}");
                let subject = Subject::Create { folder };
                let question = Question::new(title.to_owned(), detail, "Utwórz", subject);
                self.question = Some(question.with_text(name.to_owned()));
            }
            Action::Delete => self.ask_delete(chosen),
            Action::Empty => {
                let all = self.now().entries.iter().map(|e| e.path.clone()).collect();
                self.ask_delete(all);
            }
            Action::SelectAll => self.now_mut().select_all(),
            Action::Hidden => {
                self.view.hidden = !self.view.hidden;
                self.keep();
                self.arrange();
            }
            Action::Filter => {
                let tab = self.now_mut();
                tab.filter = match tab.filter {
                    Some(_) => None,
                    None => Some(Text::default()),
                };
                self.filtering = true;
                self.arrange();
            }
            Action::Layout(layout) => {
                self.view.layout = layout;
                self.keep();
                let (seen, total) = (self.list().h, self.total());
                self.now_mut().scroll.by(0.0, seen, total);
                self.show_current();
            }
            Action::Details => {
                self.view.details = !self.view.details;
                self.keep();
            }
            Action::Pin => {
                if let Some(path) = self.pinnable() {
                    match self.pins.iter().position(|pin| *pin == path) {
                        Some(at) => drop(self.pins.remove(at)),
                        None => self.pins.push(path),
                    }
                    self.keep();
                }
            }
            Action::Unpin(at) => {
                if at < self.pins.len() {
                    self.pins.remove(at);
                    self.keep();
                }
            }
            Action::Mount(at) => {
                if let Some(drive) = self.drives.get(at).cloned() {
                    self.change_drive(&drive.device, &drive.name, true);
                }
            }
            Action::Unmount(at) => {
                if let Some(disk) = self.disks.get(at) {
                    let (device, name, path) =
                        (disk.device.clone(), disk.name.clone(), disk.path.clone());
                    // Looking at it would keep it busy.
                    if self.now().folder().is_some_and(|f| f.starts_with(&path))
                        && let Ok(home) = home()
                    {
                        self.go(Location::Folder(home));
                    }
                    self.change_drive(&device, &name, false);
                }
            }
            Action::Sort(order) => {
                self.view.backwards = self.view.order == order && !self.view.backwards;
                self.view.order = order;
                self.arrange();
            }
            Action::Stop => {
                if let Some(job) = &self.job {
                    job.stop();
                }
            }
        }
    }

    fn ask_name(&mut self) {
        let Some(entry) = self.now().single() else {
            return;
        };
        // Typing would write a name that is not in UTF-8 differently.
        if entry.path.file_name().is_some_and(|n| n.to_str().is_none()) {
            self.message = Some("Tej nazwy nie da się tu wpisać.".to_owned());
            return;
        }
        let (path, name) = (entry.path.clone(), entry.name.clone());
        let title = "Zmień nazwę".to_owned();
        let question = Question::new(title, name.clone(), "Zmień", Subject::Rename(path));
        let question = question.with_name(name, entry.path.is_dir());
        self.question = Some(question);
    }

    fn ask_trash(&mut self, paths: Vec<PathBuf>) {
        let title = match self.now().single() {
            Some(entry) => format!("Przenieść do Kosza „{}”?", entry.name),
            None => format!(
                "Przenieść do Kosza: {}?",
                crate::listing::count(paths.len())
            ),
        };
        let detail = "Z Kosza można to przywrócić.".to_owned();
        let question = Question::new(title, detail, "Przenieś", Subject::Trash(paths));
        self.question = Some(question.ready());
    }

    fn ask_delete(&mut self, paths: Vec<PathBuf>) {
        let title = match &paths[..] {
            [_] => match self.now().single() {
                Some(entry) => format!("Usunąć na zawsze „{}”?", entry.name),
                None => "Usunąć na zawsze?".to_owned(),
            },
            _ => format!("Usunąć na zawsze: {}?", crate::listing::count(paths.len())),
        };
        let detail = "Tego nie da się cofnąć.".to_owned();
        self.question = Some(Question::new(title, detail, "Usuń", Subject::Delete(paths)));
    }

    /// The question was answered with yes.
    fn agree(&mut self) {
        let Some(mut question) = self.question.take() else {
            return;
        };
        let name = question.text.as_ref().map(|t| t.as_str().trim().to_owned());
        let result = match (&question.subject, name) {
            (Subject::Trash(paths), _) => {
                self.start(Work::Trash, paths.clone(), PathBuf::new());
                return;
            }
            (Subject::Delete(paths), _) => {
                self.start(Work::Delete, paths.clone(), PathBuf::new());
                return;
            }
            (Subject::Create { folder }, Some(name)) => {
                let place = self.now().folder().map(Path::to_owned);
                self.make(place, &name, |path| create(path, *folder))
            }
            (Subject::Rename(from), Some(name)) => {
                let place = from.parent().map(Path::to_owned);
                if from.file_name().is_some_and(|old| old == name.as_str()) {
                    return;
                }
                self.make(place, &name, |to| ops::rename(from, to))
            }
            (_, None) => return,
        };
        match result {
            Ok(path) => {
                self.read();
                self.now_mut().select_paths(&[path]);
                self.look();
                self.show_current();
            }
            Err(problem) => {
                // Ask again, with what was typed.
                question.problem = Some(problem);
                self.question = Some(question);
            }
        }
    }

    fn make(
        &self,
        folder: Option<PathBuf>,
        name: &str,
        act: impl Fn(&Path) -> std::io::Result<()>,
    ) -> Result<PathBuf, String> {
        ops::check_name(name)?;
        let path = folder.ok_or("Tu nie można nic utworzyć.")?.join(name);
        match act(&path) {
            Ok(()) => Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                Err("Taka nazwa już jest.".to_owned())
            }
            Err(error) => Err(explain(&path, &error)),
        }
    }

    /// The field that is being typed into.
    fn typing(&mut self) -> Option<&mut Text> {
        if self.question.is_some() {
            return self.question.as_mut()?.text.as_mut();
        }
        let tab = &mut self.tabs[self.tab];
        self.path.as_mut().or(tab.filter.as_mut())
    }

    fn paste(&mut self, clip: Clip) {
        let text = match &clip {
            Clip::Text(text) => Some(text.clone()),
            // Files are pasted into the folder, but not in the middle of typing.
            Clip::Files { paths, .. } if self.path.is_some() || self.question.is_some() => {
                paths.first().map(|path| path.display().to_string())
            }
            Clip::Files { .. } => None,
        };
        if let Some(text) = text
            && let Some(field) = self.typing()
        {
            field.insert(&text);
            return self.arrange();
        }
        // Not behind a question.
        if self.question.is_some() {
            return;
        }
        let Some(folder) = self.now().folder().map(Path::to_owned) else {
            return;
        };
        match clip {
            Clip::Files { paths, cut } => {
                let work = if cut { Work::Move } else { Work::Copy };
                self.start(work, paths, folder);
            }
            Clip::Text(text) => {
                // Text becomes a new file, like in other file managers.
                let result = first_free(|number| {
                    let name = "Wklejony tekst.txt".as_ref();
                    let path = folder.join(ops::numbered(name, number, false));
                    create(&path, false)?;
                    fs::write(&path, &text)?;
                    Ok(path)
                });
                match result {
                    Ok(path) => {
                        self.read();
                        self.now_mut().select_paths(&[path]);
                        self.look();
                    }
                    Err(error) => self.message = Some(explain(&folder, &error)),
                }
            }
        }
    }

    /// Go to what was typed into the field with the path.
    fn go_to_typed(&mut self) {
        let Some(text) = self.path.take() else {
            return;
        };
        let text = text.as_str().trim();
        let path = match (text.strip_prefix('~'), home()) {
            (Some(rest), Ok(home)) => home.join(rest.trim_start_matches('/')),
            _ => match self.now().folder() {
                Some(folder) => folder.join(text),
                None => text.into(),
            },
        };
        if path.is_dir() {
            self.go(Location::Folder(path));
        } else {
            self.message = Some(format!("Nie ma folderu {}", short(&path)));
        }
    }

    // The keyboard

    /// Move the selection by entries.
    fn step(&mut self, by: isize, shift: bool) {
        let tab = self.now_mut();
        let Some(last) = tab.shown.len().checked_sub(1) else {
            return;
        };
        if shift {
            // The end of the range that is not the start.
            let start = tab.current.unwrap_or(0);
            let chosen: Vec<usize> = (0..=last)
                .filter(|at| {
                    tab.entry(*at)
                        .is_some_and(|e| tab.selected.contains(&e.path))
                })
                .collect();
            let end = match (chosen.first(), chosen.last()) {
                (Some(first), Some(_)) if *first < start => *first,
                (_, Some(end)) => *end,
                _ => start,
            };
            let next = end.saturating_add_signed(by).min(last);
            tab.select(next, false, true);
            self.show(next);
            return;
        }
        let next = match tab.current {
            Some(at) => at.saturating_add_signed(by).min(last),
            None if by == isize::MAX => last,
            None => 0,
        };
        tab.select(next, false, false);
        self.show_current();
    }

    fn show_current(&mut self) {
        if let Some(at) = self.now().current {
            self.show(at);
        }
    }

    /// Scroll until an entry is seen.
    fn show(&mut self, at: usize) {
        let place = self.entry_place(at);
        let (seen, total) = (self.list().h, self.total());
        self.now_mut().scroll.show(place, seen, total);
    }

    /// Controls that the Tab key goes through.
    fn focusable(&self) -> Vec<Control> {
        let skip = |control: &Control| {
            matches!(
                control,
                Control::Entry(_) | Control::Ground | Control::CloseTab(_) | Control::Filter
            ) || matches!(control, Control::Do(command) if !self.can(*command))
        };
        let spots = self.spots.iter().map(|spot| spot.0);
        spots.filter(|control| !skip(control)).collect()
    }

    fn next_focus(&mut self, forward: bool) {
        let list = self.focusable();
        let at = self.focus.and_then(|f| list.iter().position(|c| *c == f));
        self.focus = match (at, forward) {
            (None, true) => list.first(),
            (None, false) => list.last(),
            (Some(at), true) => list.get(at + 1),
            (Some(at), false) => at.checked_sub(1).and_then(|at| list.get(at)),
        }
        .copied();
    }

    fn key(&mut self, key: Key, held: Held, requests: &mut Vec<Request>) {
        if let Some(question) = &mut self.question {
            match question.key(key, held) {
                Answer::Yes => self.agree(),
                Answer::No => self.question = None,
                Answer::Open => {}
            }
            return;
        }
        if let Some(popup) = &mut self.popup {
            if key == Key::Escape {
                self.popup = None;
            } else if let Some(command) = popup.key(key) {
                self.popup = None;
                self.act(command, requests);
            }
            return;
        }
        if let Some(text) = &mut self.path {
            match key {
                Key::Enter => self.go_to_typed(),
                Key::Escape => self.path = None,
                key => {
                    text.key(key, held);
                }
            }
            return;
        }
        let key = key.plain();
        let columns = self.columns() as isize;
        let page = columns * (self.list().h / self.row_height()).floor().max(1.0) as isize;
        let shift = held.shift;
        match key {
            Key::Left if held.alt => self.now_go(Tab::go_back),
            Key::Right if held.alt => self.now_go(Tab::go_forward),
            Key::Up if held.alt => self.go_up(),
            Key::Up | Key::Down | Key::Tab if std::mem::take(&mut self.filtering) => {
                self.key(key, held, requests);
            }
            Key::Up => self.step(-columns, shift),
            Key::Down => self.step(columns, shift),
            // Shift and Tab arrive as this too.
            Key::Left if self.focus.is_some() => self.next_focus(false),
            Key::Right if self.focus.is_some() => self.next_focus(true),
            Key::Left if !self.view.layout.is_list() => self.step(-1, shift),
            Key::Right if !self.view.layout.is_list() => self.step(1, shift),
            Key::PageUp => self.step(-page, shift),
            Key::PageDown => self.step(page, shift),
            Key::Home => self.step(isize::MIN, shift),
            Key::End => self.step(isize::MAX, shift),
            Key::Tab => self.next_focus(true),
            Key::Enter | Key::Character(' ') if self.focus.is_some() => {
                if let Some(control) = self.focus {
                    self.activate(control, requests);
                }
            }
            Key::Enter => {
                if self.now().selected.is_empty() {
                    self.step(0, false);
                }
                self.open(false);
            }
            Key::Escape if self.focus.is_some() => self.focus = None,
            Key::Escape if self.now().filter.is_some() => {
                self.act(Action::Filter, requests);
            }
            Key::Escape => {
                self.now_mut().selected.clear();
                self.message = None;
            }
            Key::Delete if self.in_trash() => self.act(Action::Delete, requests),
            Key::Delete => self.act(Action::Trash, requests),
            Key::Function(2) => self.act(Action::Rename, requests),
            Key::Function(5) => self.act(Action::Refresh, requests),
            Key::Backspace if self.now().filter.is_none() => self.go_up(),
            Key::Command(letter) => self.command(letter, requests),
            Key::Backspace | Key::Character(_) => {
                self.filtering = true;
                self.now_mut().filter.get_or_insert_default().key(key, held);
                let view = self.view;
                let tab = self.now_mut();
                tab.arrange(view);
                tab.scroll.offset = 0.0;
                if tab.selected.is_empty() && !tab.shown.is_empty() {
                    tab.select(0, false, false);
                }
            }
            Key::Left | Key::Right | Key::BackTab | Key::Function(_) | Key::Adjust(_) => {}
        }
    }

    fn command(&mut self, letter: char, requests: &mut Vec<Request>) {
        let command = match letter {
            'a' => Action::SelectAll,
            'c' => Action::Copy,
            'x' => Action::Cut,
            'v' => Action::Paste,
            'f' => Action::Filter,
            'h' => Action::Hidden,
            'r' => Action::Refresh,
            'n' => Action::NewFolder,
            'l' => {
                self.edit_path();
                if let Some(text) = &mut self.path {
                    text.select_all();
                }
                return;
            }
            't' => return self.open_tab(self.now().location.clone()),
            'w' => return self.close_tab(self.tab, requests),
            '1'..='9' => {
                let tab = letter as usize - '1' as usize;
                if tab < self.tabs.len() {
                    self.turn_to(tab);
                }
                return;
            }
            _ => return,
        };
        self.act(command, requests);
    }

    fn edit_path(&mut self) {
        let path = self.now().folder().map(|p| p.display().to_string());
        self.path = Some(Text::new(path.unwrap_or_default()));
    }

    fn now_go(&mut self, go: fn(&mut Tab, View)) {
        let view = self.view;
        go(self.now_mut(), view);
        self.arrived();
    }

    // The pointer

    fn at(&self, (x, y): (f32, f32)) -> Option<Control> {
        let spots = self.spots.iter().rev();
        spots.into_iter().find(|s| s.1.has(x, y)).map(|s| s.0)
    }

    fn place_of(&self, control: Control) -> (f32, f32) {
        let spot = self.spots.iter().find(|spot| spot.0 == control);
        spot.map_or((0.0, 0.0), |(_, p)| (p.x, p.y + p.h + 4.0))
    }

    fn open_popup(&mut self, at: (f32, f32), commands: &[(Icon, &str, Action)]) {
        let commands = commands.iter().filter(|c| self.can(c.2));
        let items: Vec<_> = commands
            .map(|(icon, text, command)| (*icon, (*text).to_owned(), *command))
            .collect();
        self.offered = false;
        if !items.is_empty() {
            self.popup = Some(Popup::new(at, self.size, items));
        }
    }

    fn activate(&mut self, control: Control, requests: &mut Vec<Request>) {
        match control {
            Control::Tab(tab) => self.turn_to(tab),
            Control::CloseTab(tab) => self.close_tab(tab, requests),
            Control::NewTab => self.open_tab(self.now().location.clone()),
            Control::Back => self.now_go(Tab::go_back),
            Control::Forward => self.now_go(Tab::go_forward),
            Control::Up => self.go_up(),
            Control::New => {
                let at = self.place_of(control);
                let commands = [
                    (Icon::NewFolder, "Folder", Action::NewFolder),
                    (Icon::NewFile, "Plik", Action::NewFile),
                ];
                self.open_popup(at, &commands);
            }
            Control::Crumb(at) => {
                if let Some(path) = self.crumbs.get(at) {
                    self.go(Location::Folder(path.clone()));
                }
            }
            Control::Filter => {}
            Control::Path => self.edit_path(),
            Control::More => {
                let hidden = if self.view.hidden {
                    "Schowaj ukryte"
                } else {
                    "Pokaż ukryte"
                };
                let commands = [
                    (Icon::Check, "Zaznacz wszystko", Action::SelectAll),
                    (Icon::Eye, hidden, Action::Hidden),
                    (Icon::Text, "Według nazwy", Action::Sort(Order::Name)),
                    (Icon::Clock, "Według daty", Action::Sort(Order::Changed)),
                    (Icon::Drive, "Według rozmiaru", Action::Sort(Order::Size)),
                    (Icon::Document, "Według rodzaju", Action::Sort(Order::Kind)),
                    (Icon::Restart, "Odśwież", Action::Refresh),
                    (Icon::Trash, "Opróżnij Kosz", Action::Empty),
                ];
                let at = self.place_of(control);
                self.open_popup(at, &commands);
            }
            Control::Place(at) => {
                if let Some(place) = self.places.get(at) {
                    self.go(place.location.clone());
                }
            }
            Control::Disk(at) => {
                if let Some(disk) = self.disks.get(at) {
                    self.go(Location::Folder(disk.path.clone()));
                }
            }
            Control::Pinned(at) => {
                if let Some(path) = self.pins.get(at) {
                    self.go(Location::Folder(path.clone()));
                }
            }
            Control::Drive(at) => self.act(Action::Mount(at), requests),
            Control::Layouts => self.offer_layouts(),
            Control::Do(command) => self.act(command, requests),
            Control::Entry(_) | Control::Ground => {}
        }
    }

    fn offer_layouts(&mut self) {
        let at = self.place_of(Control::Layouts);
        let items = Layout::ALL.map(|layout| {
            let icon = if layout == self.view.layout {
                Icon::Check
            } else {
                layout.icon()
            };
            (icon, layout.name(), Action::Layout(layout))
        });
        self.open_popup(at, &items);
    }

    /// The menu of something in the side bar.
    fn side_context(&mut self, at: (f32, f32), control: Control) {
        let command = match control {
            Control::Pinned(at) => (Icon::Pin, "Odepnij", Action::Unpin(at)),
            Control::Drive(at) => (Icon::Drive, "Zamontuj", Action::Mount(at)),
            Control::Disk(at) => (Icon::Up, "Odmontuj", Action::Unmount(at)),
            _ => return,
        };
        self.open_popup(at, &[command]);
    }

    fn context(&mut self, at: (f32, f32), entry: Option<usize>) {
        if let Some(entry) = entry {
            let tab = self.now_mut();
            let path = tab.entry(entry).map(|entry| entry.path.clone());
            if path.is_some_and(|path| !tab.selected.contains(&path)) {
                tab.select(entry, false, false);
            }
            self.context_at = at;
            self.find_openers();
            let pin = self.pin_word();
            let commands = [
                (Icon::Forward, "Otwórz", Action::Open),
                (Icon::Apps, "Otwórz w innej aplikacji", Action::OpenWith),
                (Icon::Plus, "Otwórz w nowej karcie", Action::OpenTab),
                (Icon::Cut, "Wytnij", Action::Cut),
                (Icon::Copy, "Kopiuj", Action::Copy),
                (Icon::Text, "Kopiuj ścieżkę", Action::CopyPath),
                (Icon::Pin, pin, Action::Pin),
                (Icon::Rename, "Zmień nazwę", Action::Rename),
                (Icon::Trash, "Przenieś do Kosza", Action::Trash),
                (Icon::Restart, "Przywróć", Action::Restore),
                (Icon::Trash, "Usuń na zawsze", Action::Delete),
            ];
            self.open_popup(at, &commands);
        } else {
            self.now_mut().selected.clear();
            let pin = self.pin_word();
            let commands = [
                (Icon::NewFolder, "Nowy folder", Action::NewFolder),
                (Icon::NewFile, "Nowy plik", Action::NewFile),
                (Icon::Paste, "Wklej", Action::Paste),
                (Icon::Check, "Zaznacz wszystko", Action::SelectAll),
                (Icon::Pin, pin, Action::Pin),
                (Icon::Trash, "Opróżnij Kosz", Action::Empty),
            ];
            self.open_popup(at, &commands);
        }
    }

    fn pin_word(&self) -> &'static str {
        if self.is_pinned() {
            "Odepnij z paska"
        } else {
            "Przypnij do paska"
        }
    }

    fn press(
        &mut self,
        at: (f32, f32),
        (button, twice): (Button, bool),
        held: Held,
        requests: &mut Vec<Request>,
    ) {
        if let Some(question) = &mut self.question {
            match question.press(at, self.size, (twice, held.shift)) {
                Answer::Yes => self.agree(),
                Answer::No => self.question = None,
                Answer::Open => {}
            }
            return;
        }
        // The pointer came to click, and the menu was faster.
        if self.popup.is_some() && self.offered && self.near_layouts(at) {
            self.offered = false;
            return;
        }
        if let Some(popup) = self.popup.take() {
            // A click elsewhere only closes it.
            if let Some(command) = popup.at(at.0, at.1) {
                self.act(command, requests);
            }
            return;
        }
        self.focus = None;
        self.filtering = false;
        let mut control = self.at(at);
        if (button, control) == (Button::Menu, Some(Control::Path)) && self.now().folder().is_some()
        {
            // The menu of the text, which is there from now on.
            self.edit_path();
            let press = Input::Press {
                at,
                button,
                twice,
                held,
            };
            self.edit(&press, requests);
            control = None;
        }
        if !matches!(control, Some(Control::Path) | None) {
            self.path = None;
        }
        match (button, control) {
            (Button::Back, _) => self.now_go(Tab::go_back),
            (Button::Forward, _) => self.now_go(Tab::go_forward),
            (Button::Main, _) if self.press_scroll(at) => {}
            (Button::Main, Some(Control::Entry(entry))) if twice && !held.control => {
                self.now_mut().select(entry, false, false);
                self.open(false);
            }
            (Button::Main, Some(Control::Entry(entry))) => {
                self.now_mut().select(entry, held.control, held.shift);
            }
            (Button::Main, Some(Control::Path)) => {
                let new = self.path.is_none();
                if new {
                    self.edit_path();
                    self.editing.press(at);
                }
                if let Some(text) = self.path.as_mut().filter(|_| twice || !new) {
                    text.press(at.0, twice, held.shift);
                }
            }
            (Button::Main, Some(Control::Ground)) => self.now_mut().selected.clear(),
            (Button::Main, Some(control)) => self.activate(control, requests),
            (Button::Menu, Some(Control::Entry(entry))) => self.context(at, Some(entry)),
            (Button::Menu, Some(Control::Ground)) => self.context(at, None),
            (Button::Menu, Some(control)) => self.side_context(at, control),
            _ => {}
        }
    }

    fn press_scroll(&mut self, at: (f32, f32)) -> bool {
        let (track, total) = (self.side_track(), self.side_total());
        if self.side.press(at, track, total) {
            return true;
        }
        let (track, total) = (self.track(), self.total());
        self.now_mut().scroll.press(at, track, total)
    }

    fn point(&mut self, at: Option<(f32, f32)>) -> bool {
        if let (Some(question), Some(at)) = (&mut self.question, at) {
            return question.point(at, self.size);
        }
        if let (Some(popup), Some((x, y))) = (&mut self.popup, at) {
            let changed = popup.point(x, y);
            if self.offered && !popup.has(x, y) && !self.near_layouts((x, y)) {
                self.popup = None;
                self.hover = self.at((x, y));
                return true;
            }
            return changed;
        }
        if let (Some(text), Some((x, _))) = (&mut self.path, at)
            && text.drag(x)
        {
            return true;
        }
        let (track, total) = (self.side_track(), self.side_total());
        if let Some((_, y)) = at
            && self.side.drag(y, track, total)
        {
            return true;
        }
        let (track, total) = (self.track(), self.total());
        if let Some((_, y)) = at
            && self.now_mut().scroll.drag(y, track, total)
        {
            return true;
        }
        let hover = at.and_then(|at| self.at(at));
        if hover != self.hover {
            let rests = hover == Some(Control::Layouts) && self.question.is_none();
            self.offer_at = rests.then(|| Instant::now() + REST);
        }
        std::mem::replace(&mut self.hover, hover) != hover
    }
}

impl Browser {
    /// On the button for the layouts, or in the gap below it.
    fn near_layouts(&self, (x, y): (f32, f32)) -> bool {
        let spot = self.spots.iter().find(|spot| spot.0 == Control::Layouts);
        spot.is_some_and(|(_, p)| Place::new(p.x, p.y, p.w, p.h + 6.0).has(x, y))
    }
}

impl Fields for Browser {
    fn editing(&mut self) -> &mut Editing {
        &mut self.editing
    }

    fn room(&self) -> (f32, f32) {
        self.size
    }

    fn field_at(&mut self, at: (f32, f32)) -> Option<&mut Text> {
        if self.question.is_some() {
            return self.question.as_mut()?.field_at(at, self.size);
        }
        match self.at(at) {
            Some(Control::Path) if self.path.is_some() => self.field(),
            Some(Control::Filter) => {
                self.filtering = true;
                self.field()
            }
            _ => None,
        }
    }

    fn is_mostly_text(&self) -> bool {
        self.question.is_none() && self.path.is_none() && self.filtering
    }

    fn field(&mut self) -> Option<&mut Text> {
        // The other menus are for files.
        if self.popup.is_some() && self.question.is_none() {
            return None;
        }
        self.typing()
    }
}

impl App for Browser {
    fn title(&self) -> String {
        self.now().title()
    }

    fn styled(&mut self, appearance: &Appearance) {
        if !self.shelf.is_for(appearance) {
            self.shelf = Shelf::new(appearance);
        }
    }

    fn resized(&mut self, size: (f32, f32)) {
        self.size = size;
        self.popup = None;
        let (seen, total) = (self.list().h, self.total());
        self.now_mut().scroll.by(0.0, seen, total);
    }

    fn input(&mut self, input: Input, requests: &mut Vec<Request>) -> bool {
        match self.edit(&input, requests) {
            Outcome::Ignored => {}
            Outcome::Edited => {
                self.arrange();
                return true;
            }
            outcome => return outcome == Outcome::Redraw,
        }
        match input {
            Input::Point(at) => return self.point(at),
            Input::Release => {
                self.now_mut().scroll.release();
                self.side.release();
                if let Some(text) = self.typing() {
                    text.release();
                }
                return false;
            }
            Input::Scroll { at, down } => {
                if self.popup.is_some() || self.question.is_some() {
                    return false;
                }
                let step = if down { 114.0 } else { -114.0 };
                let (side, all) = (self.side_place(), self.side_total());
                if side.has(at.0, at.1) {
                    return self.side.by(step, side.h, all);
                }
                let (seen, total) = (self.list().h, self.total());
                return self.now_mut().scroll.by(step, seen, total);
            }
            Input::Key(key, held) => self.key(key, held, requests),
            Input::Press {
                at,
                button,
                twice,
                held,
            } => {
                self.offer_at = None;
                self.press(at, (button, twice), held, requests);
            }
            Input::Pasted(clip) => self.paste(clip),
        }
        self.look();
        true
    }

    fn draw(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        self.paint(painter, fonts, look);
        self.editing.draw(painter, fonts, look);
    }

    fn sources(&self) -> Vec<BorrowedFd<'_>> {
        let job = self.job.iter().map(Job::as_fd);
        let own = [self.watcher.as_fd(), self.thumbs.as_fd()];
        let change = self.change.iter().filter_map(Change::source);
        own.into_iter().chain(job).chain(change).collect()
    }

    fn deadline(&self) -> Option<Instant> {
        let own = [self.read_at, self.offer_at, self.editing.deadline()];
        own.into_iter().flatten().min()
    }

    fn wake(&mut self) -> bool {
        let mut changed = self.thumbs.hear() | self.hold();
        if let Some(outcome) = self.job.as_mut().and_then(Job::hear) {
            self.job = None;
            self.message = match &outcome.problems[..] {
                [] => None,
                [problem] => Some(problem.clone()),
                [problem, others @ ..] => Some(format!("{problem} (i {} więcej)", others.len())),
            };
            self.read();
            if !self.in_trash() {
                self.now_mut().select_paths(&outcome.made);
            }
            self.look();
            changed = true;
        }
        if let Some(ended) = self.change.as_mut().and_then(Change::hear) {
            self.change = None;
            self.read();
            match ended {
                Ok(Some(location)) => self.go(location),
                Ok(None) => {}
                Err(problem) => self.message = Some(problem),
            }
            changed = true;
        }
        let now = Instant::now();
        if self.offer_at.take_if(|at| *at <= now).is_some() && self.popup.is_none() {
            self.offer_layouts();
            self.offered = true;
            changed = true;
        }
        while let Ok(events) = self.watcher.read_events() {
            if !events.is_empty() {
                self.read_at.get_or_insert(Instant::now() + SETTLE);
            }
        }
        if self.read_at.take_if(|at| *at <= Instant::now()).is_some() {
            self.read();
            changed = true;
        }
        // The progress is in the status bar.
        changed || self.job.is_some()
    }

    fn may_close(&mut self) -> bool {
        const WARNING: &str = "Praca trwa. Zamknij jeszcze raz, żeby ją przerwać.";
        if self.job.is_none() || self.message.as_deref() == Some(WARNING) {
            return true;
        }
        self.message = Some(WARNING.to_owned());
        false
    }
}
