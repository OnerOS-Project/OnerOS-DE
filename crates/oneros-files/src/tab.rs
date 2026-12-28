//! One tab: a place, what is in it, and what is selected.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use oneros_core::entry::fold;
use oneros_draw::Icon;
use oneros_ui::Text;
use oneros_ui::parts::Scroll;

use crate::job::explain;
use crate::listing::{self, Entry, Order};
use crate::places::Location;
use crate::trash;

/// How entries are arranged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    List,
    /// The list with more columns.
    Details,
    /// Low rows, side by side.
    Compact,
    Grid,
    /// Icon and facts side by side.
    Tiles,
    /// The grid with large pictures.
    Large,
}

impl Layout {
    pub const ALL: [Self; 6] = [
        Self::List,
        Self::Details,
        Self::Compact,
        Self::Grid,
        Self::Tiles,
        Self::Large,
    ];

    /// Name in the settings, name for people, and icon.
    fn about(self) -> (&'static str, &'static str, Icon) {
        match self {
            Self::List => ("list", "Lista", Icon::List),
            Self::Details => ("details", "Szczegóły", Icon::Table),
            Self::Compact => ("compact", "Zwarta", Icon::Columns),
            Self::Grid => ("grid", "Siatka", Icon::Apps),
            Self::Tiles => ("tiles", "Kafelki", Icon::Windows),
            Self::Large => ("large", "Duże ikony", Icon::Picture),
        }
    }

    pub fn id(self) -> &'static str {
        self.about().0
    }

    pub fn name(self) -> &'static str {
        self.about().1
    }

    pub fn icon(self) -> Icon {
        self.about().2
    }

    /// One entry in each row, with columns.
    pub fn is_list(self) -> bool {
        matches!(self, Self::List | Self::Details)
    }
}

/// How the lists of all tabs are shown.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub order: Order,
    pub backwards: bool,
    pub hidden: bool,
    pub layout: Layout,
    pub details: bool,
}

impl Default for View {
    fn default() -> Self {
        Self {
            order: Order::Name,
            backwards: false,
            hidden: false,
            layout: Layout::List,
            details: true,
        }
    }
}

pub struct Tab {
    pub location: Location,
    pub back: Vec<Location>,
    pub forward: Vec<Location>,
    pub entries: Vec<Entry>,
    /// Indices of the entries that are shown.
    pub shown: Vec<usize>,
    pub filter: Option<Text>,
    pub selected: HashSet<PathBuf>,
    /// Where the keyboard is, as an index of `shown`.
    pub current: Option<usize>,
    pub scroll: Scroll,
    /// Why there is nothing to see.
    pub problem: Option<String>,
}

fn read_trash() -> std::io::Result<Vec<Entry>> {
    let entry = |item: trash::Item| {
        let name = item.from.file_name().or(item.path.file_name());
        let name = name.unwrap_or_default().to_string_lossy().into_owned();
        let mut entry = Entry::new(item.path, name);
        entry.changed = item.deleted;
        entry
    };
    let items = trash::list(&trash::home()?)?;
    Ok(items.into_iter().map(entry).collect())
}

impl Tab {
    pub fn new(location: Location, view: View) -> Self {
        let mut tab = Self {
            location,
            back: Vec::new(),
            forward: Vec::new(),
            entries: Vec::new(),
            shown: Vec::new(),
            filter: None,
            selected: HashSet::new(),
            current: None,
            scroll: Scroll::default(),
            problem: None,
        };
        tab.read(view);
        tab
    }

    pub fn folder(&self) -> Option<&Path> {
        match &self.location {
            Location::Folder(path) => Some(path),
            Location::Trash => None,
        }
    }

    pub fn title(&self) -> String {
        match &self.location {
            Location::Trash => "Kosz".to_owned(),
            Location::Folder(path) => match path.file_name() {
                None => "System".to_owned(),
                Some(name) => name.to_string_lossy().into_owned(),
            },
        }
    }

    /// Read the place again. The selection stays where it can.
    pub fn read(&mut self, view: View) {
        let current = self.current_path();
        // Indices of what is about to be replaced.
        self.shown.clear();
        let result = match &self.location {
            Location::Folder(path) => listing::read(path).map_err(|e| explain(path, &e)),
            Location::Trash => read_trash().map_err(|e| format!("Kosz: {e}")),
        };
        (self.entries, self.problem) = match result {
            Ok(entries) => (entries, None),
            Err(problem) => (Vec::new(), Some(problem)),
        };
        let there: HashSet<&PathBuf> = self.entries.iter().map(|e| &e.path).collect();
        self.selected.retain(|path| there.contains(path));
        self.show(view, current);
    }

    /// Sort and filter what has been read.
    pub fn arrange(&mut self, view: View) {
        let current = self.current_path();
        self.show(view, current);
    }

    fn show(&mut self, view: View, current: Option<PathBuf>) {
        listing::sort(&mut self.entries, view.order, view.backwards);
        let words = self.filter.as_ref().map(|f| fold(f.as_str().trim()));
        let shows = |entry: &Entry| {
            (view.hidden || !entry.is_hidden())
                && words.as_ref().is_none_or(|words| entry.matches(words))
        };
        self.shown = (0..self.entries.len())
            .filter(|at| shows(&self.entries[*at]))
            .collect();
        // What cannot be seen must not be deleted by accident.
        let seen: HashSet<PathBuf> = self.all().map(|entry| entry.path.clone()).collect();
        self.selected.retain(|path| seen.contains(path));
        self.current = current.and_then(|path| self.position(&path));
    }

    pub fn all(&self) -> impl Iterator<Item = &Entry> {
        self.shown.iter().map(|at| &self.entries[*at])
    }

    pub fn entry(&self, at: usize) -> Option<&Entry> {
        self.shown.get(at).map(|at| &self.entries[*at])
    }

    fn current_path(&self) -> Option<PathBuf> {
        let entry = self.current.and_then(|at| self.entry(at))?;
        Some(entry.path.clone())
    }

    fn position(&self, path: &Path) -> Option<usize> {
        self.all().position(|entry| entry.path == path)
    }

    /// In the order in which they are shown.
    pub fn chosen(&self) -> Vec<PathBuf> {
        let chosen = self.all().filter(|e| self.selected.contains(&e.path));
        chosen.map(|entry| entry.path.clone()).collect()
    }

    /// The only selected entry.
    pub fn single(&self) -> Option<&Entry> {
        if self.selected.len() != 1 {
            return None;
        }
        self.all().find(|e| self.selected.contains(&e.path))
    }

    /// Select one, add or take away one, or everything from the last one.
    pub fn select(&mut self, at: usize, control: bool, shift: bool) {
        let Some(path) = self.entry(at).map(|entry| entry.path.clone()) else {
            return;
        };
        if shift {
            let from = self.current.unwrap_or(at);
            let range = from.min(at)..=from.max(at);
            self.selected = range
                .filter_map(|at| Some(self.entry(at)?.path.clone()))
                .collect();
            // The start stays, so that the range can still change.
            self.current.get_or_insert(at);
            return;
        }
        if !control {
            self.selected.clear();
            self.selected.insert(path);
        } else if !self.selected.remove(&path) {
            self.selected.insert(path);
        }
        self.current = Some(at);
    }

    pub fn select_all(&mut self) {
        self.selected = self.all().map(|entry| entry.path.clone()).collect();
    }

    pub fn select_paths(&mut self, paths: &[PathBuf]) {
        let found: Vec<usize> = paths.iter().filter_map(|p| self.position(p)).collect();
        if let Some(first) = found.first() {
            self.current = Some(*first);
            self.selected = paths.iter().cloned().collect();
            let there: HashSet<PathBuf> = self.all().map(|e| e.path.clone()).collect();
            self.selected.retain(|path| there.contains(path));
        }
    }

    fn turn_to(&mut self, location: Location, view: View) -> Location {
        self.filter = None;
        self.selected.clear();
        self.current = None;
        self.scroll = Scroll::default();
        let old = std::mem::replace(&mut self.location, location);
        self.read(view);
        old
    }

    pub fn go(&mut self, location: Location, view: View) {
        if location == self.location {
            return self.read(view);
        }
        let old = self.turn_to(location, view);
        if let Location::Folder(path) = &old {
            // On the way up, show where we came from.
            self.select_paths(std::slice::from_ref(path));
        }
        self.back.push(old);
        self.forward.clear();
    }

    pub fn go_back(&mut self, view: View) {
        if let Some(location) = self.back.pop() {
            let old = self.turn_to(location, view);
            self.forward.push(old);
        }
    }

    pub fn go_forward(&mut self, view: View) {
        if let Some(location) = self.forward.pop() {
            let old = self.turn_to(location, view);
            self.back.push(old);
        }
    }
}
