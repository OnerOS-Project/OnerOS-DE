//! What the window does. How it looks is in `draw.rs`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use nix::errno::Errno;
use nix::sys::signal::{Signal, kill};
use nix::unistd::{Pid, getuid};
use oneros_core::appearance::Appearance;
use oneros_core::entry::fold;
use oneros_draw::{Fonts, Painter};
use oneros_ui::parts::Scroll;
use oneros_ui::{App, Button, Clip, Held, Input, Key, Look, Place, Pointer, Request};
use oneros_ui::{Editing, Fields, Outcome, Text};

use crate::names::{Application, Names};
use crate::process::{Id, Process, Processes, is_alive};
use crate::resources::{Resource, Resources};
use crate::rows::{Column, Guard, Order, Row, View};
use crate::widths::{self, Widths};

/// Seconds between two looks. Old computers may want fewer of them.
const PACES: [u64; 4] = [2, 5, 10, 1];
/// The first look has nothing to compare with, so the second comes soon.
const SOON: Duration = Duration::from_millis(500);
/// How long the result of an action is shown.
const MESSAGE: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    View(View),
    Advanced,
    Collapse,
    Filter,
    Column(Column),
    /// Between a column and the one before.
    Edge(Column),
    Row(Id),
    Branch(Id),
    Resource(Resource),
    Pace,
    Force,
    End,
    Cancel,
    Agree,
}

/// Something that ends a process, and waits for the answer of the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub id: Id,
    pub name: String,
    pub windows: Vec<u32>,
    pub force: bool,
}

pub struct Manager {
    pub view: View,
    pub advanced: bool,
    pub column: Column,
    pub down: bool,
    pub filter: Text,
    pub editing: Editing,
    pub closed: HashSet<Id>,
    pub resource: Resource,
    pub resources: Resources,
    processes: Processes,
    all: Vec<Process>,
    pub names: Names,
    pub applications: HashMap<u32, Application>,
    guard: Guard,
    pub rows: Vec<Row>,
    pub selected: Option<Id>,
    pub ask: Option<Ask>,
    pub message: Option<(String, Instant)>,
    pub scroll: Scroll,
    pub widths: Widths,
    /// The edge that is moved, and where in it the pointer holds it.
    held_edge: Option<(Column, f32)>,
    kept: Option<PathBuf>,
    pub pace: usize,
    next: Option<Instant>,
    pub size: (f32, f32),
    pub spots: Vec<(Control, Place)>,
    pub hover: Option<Control>,
    pub focus: Option<Control>,
    /// Where the pointer is, for the chart.
    pub pointer: Option<(f32, f32)>,
}

/// The session manager above us.
fn session(all: &[Process]) -> Option<u32> {
    let mut pid = std::process::id();
    for _ in 0..64 {
        let process = all.iter().find(|process| process.id.pid == pid)?;
        if process.name == "oneros-session" {
            return Some(pid);
        }
        pid = process.parent;
    }
    None
}

impl Manager {
    pub fn new() -> Self {
        let mut manager = Self::empty(Names::load());
        manager.kept = widths::path();
        if let Some(path) = &manager.kept {
            manager.widths = Widths::load(path);
        }
        manager.look();
        if oneros_core::lock::is_nested() {
            manager.guard.session = Some(session(&manager.all).unwrap_or(0));
            manager.arrange();
        }
        manager.next = Some(Instant::now() + SOON);
        manager
    }

    fn empty(names: Names) -> Self {
        let mut resources = Resources::new();
        resources.read();
        Self {
            view: View::Applications,
            advanced: false,
            column: Column::Processor,
            down: true,
            filter: Text::default(),
            editing: Editing::default(),
            closed: HashSet::new(),
            resource: Resource::Processor,
            processes: Processes::new(resources.processors.len()),
            resources,
            all: Vec::new(),
            names,
            applications: HashMap::new(),
            guard: Guard {
                uid: getuid().as_raw(),
                session: None,
            },
            rows: Vec::new(),
            selected: None,
            ask: None,
            message: None,
            scroll: Scroll::default(),
            widths: Widths::default(),
            held_edge: None,
            kept: None,
            pace: 0,
            next: None,
            size: (0.0, 0.0),
            spots: Vec::new(),
            hover: None,
            focus: None,
            pointer: None,
        }
    }

    pub fn seconds(&self) -> u64 {
        PACES[self.pace]
    }

    /// Read everything again.
    fn look(&mut self) {
        self.resources.read();
        self.all = self.processes.read(self.advanced);
        self.applications = self.names.applications();
        let alive: HashSet<Id> = self.all.iter().map(|process| process.id).collect();
        self.closed.retain(|id| alive.contains(id));
        self.ask = self.ask.take().filter(|ask| alive.contains(&ask.id));
        let old = self.message.take();
        self.message = old.filter(|(_, since)| since.elapsed() < MESSAGE);
        self.arrange();
    }

    /// Make the rows again from what is known.
    pub fn arrange(&mut self) {
        let words = fold(self.filter.as_str().trim());
        let order = Order {
            view: self.view,
            column: self.column,
            down: self.down,
            words: &words,
            closed: &self.closed,
        };
        self.rows = order.rows(&self.all, &self.applications, &self.guard);
        let alive = |id: &Id| self.rows.iter().any(|row| row.process.id == *id);
        self.selected = self.selected.filter(alive);
        self.scroll.by(0.0, self.list().h, self.total());
    }

    /// Processes, and those among them that are applications.
    pub fn counts(&self) -> (usize, usize) {
        let has = |process: &&Process| self.applications.contains_key(&process.id.pid);
        (self.all.len(), self.all.iter().filter(has).count())
    }

    pub fn chosen(&self) -> Option<&Row> {
        let row = |row: &&Row| Some(row.process.id) == self.selected;
        self.rows.iter().find(row)
    }

    fn say(&mut self, text: String) {
        self.message = Some((text, Instant::now()));
    }

    fn ask(&mut self, force: bool) {
        let Some(row) = self.chosen().filter(|row| !row.locked) else {
            return;
        };
        self.ask = Some(Ask {
            id: row.process.id,
            name: row.name.clone(),
            windows: row.windows.clone(),
            force,
        });
        self.focus = Some(Control::Cancel);
    }

    fn end(&mut self) {
        let Some(ask) = self.ask.take() else {
            return;
        };
        self.focus = None;
        let name = &ask.name;
        // The number could belong to another process by now.
        if !is_alive(ask.id) {
            self.say(format!("{name}: już nie działa"));
            return;
        }
        // A window can still ask whether to save.
        if !ask.force && self.names.close(&ask.windows) {
            self.say(format!("{name}: poproszono o zamknięcie"));
        } else {
            let signal = if ask.force {
                Signal::SIGKILL
            } else {
                Signal::SIGTERM
            };
            let result = i32::try_from(ask.id.pid)
                .map_err(|_| Errno::ESRCH)
                .and_then(|pid| kill(Pid::from_raw(pid), signal));
            let text = match result {
                Ok(()) if ask.force => format!("{name}: zakończono siłą"),
                Ok(()) => format!("{name}: poproszono o zakończenie"),
                Err(Errno::ESRCH) => format!("{name}: już nie działa"),
                Err(Errno::EPERM) => format!("{name}: brak uprawnień"),
                Err(error) => format!("{name}: {error}"),
            };
            self.say(text);
        }
        self.next = Some(Instant::now() + SOON);
    }

    fn step(&mut self, by: isize) {
        let Some(last) = self.rows.len().checked_sub(1) else {
            return;
        };
        let chosen = |row: &Row| Some(row.process.id) == self.selected;
        let next = match self.rows.iter().position(chosen) {
            Some(at) => at.saturating_add_signed(by).min(last),
            None if by == isize::MAX => last,
            None => 0,
        };
        self.selected = Some(self.rows[next].process.id);
        let height = self.row_height();
        let (seen, total) = (self.list().h, self.total());
        self.scroll
            .show((next as f32 * height, height), seen, total);
    }

    fn toggle_branch(&mut self, id: Id) {
        if !self.closed.remove(&id) {
            self.closed.insert(id);
        }
        self.arrange();
    }

    /// Open or close the selected branch. Returns whether there was one.
    fn branch(&mut self, open: bool) -> bool {
        let row = self.chosen().map(|row| (row.process.id, row.open));
        match row {
            Some((id, Some(now))) if now != open => {
                self.toggle_branch(id);
                true
            }
            _ => false,
        }
    }

    fn show(&mut self, view: View) {
        self.view = view;
        self.ask = None;
        self.scroll = Scroll::default();
        self.arrange();
    }

    fn activate(&mut self, control: Control) {
        match control {
            Control::View(view) => self.show(view),
            Control::Advanced => {
                self.advanced = !self.advanced;
                // Those columns are only read while they are shown.
                self.look();
            }
            Control::Collapse => {
                let open = |row: &&Row| row.open == Some(true);
                let ids: Vec<Id> = self
                    .rows
                    .iter()
                    .filter(open)
                    .map(|r| r.process.id)
                    .collect();
                if self.closed.is_empty() {
                    self.closed.extend(ids);
                } else {
                    self.closed.clear();
                }
                self.arrange();
            }
            Control::Column(column) => {
                if self.column == column {
                    self.down = !self.down;
                } else {
                    self.column = column;
                    // Large numbers first, but names from A.
                    self.down = matches!(
                        column,
                        Column::Processor | Column::Memory | Column::Disk | Column::Nice
                    );
                }
                self.arrange();
            }
            Control::Row(id) => {
                if self.ask.as_ref().is_some_and(|ask| ask.id != id) {
                    self.ask = None;
                }
                self.selected = Some(id);
            }
            Control::Branch(id) => self.toggle_branch(id),
            Control::Resource(resource) => {
                self.resource = resource;
                if self.view != View::Resources {
                    self.show(View::Resources);
                }
            }
            Control::Pace => {
                self.pace = (self.pace + 1) % PACES.len();
                self.next = Some(Instant::now() + Duration::from_secs(self.seconds()));
            }
            Control::Force => self.ask(true),
            Control::End => self.ask(false),
            Control::Cancel => {
                self.ask = None;
                self.focus = None;
            }
            Control::Agree => self.end(),
            Control::Filter | Control::Edge(_) => {}
        }
    }

    fn keep_widths(&self) {
        if let Some(path) = &self.kept {
            self.widths.save(path);
        }
    }

    /// Whether the pointer is on an edge that can be moved, or moves one.
    pub fn is_edge(&self, column: Column) -> bool {
        match self.held_edge {
            Some((held, _)) => held == column,
            None => self.hover == Some(Control::Edge(column)),
        }
    }

    fn next_focus(&mut self, forward: bool) {
        let skip = |c: &Control| {
            !matches!(
                c,
                Control::Row(_) | Control::Branch(_) | Control::Filter | Control::Edge(_)
            ) && (self.ask.is_none() || matches!(c, Control::Cancel | Control::Agree))
        };
        let list: Vec<Control> = self.spots.iter().map(|spot| spot.0).filter(skip).collect();
        let at = self.focus.and_then(|f| list.iter().position(|c| *c == f));
        self.focus = match (at, forward) {
            (None, true) => list.first(),
            (None, false) => list.last(),
            (Some(at), true) => list.get(at + 1),
            (Some(at), false) => at.checked_sub(1).and_then(|at| list.get(at)),
        }
        .copied();
        // The question keeps the keyboard.
        if self.ask.is_some() && self.focus.is_none() {
            let around = if forward { list.first() } else { list.last() };
            self.focus = around.copied();
        }
    }

    fn key(&mut self, key: Key, held: Held, requests: &mut Vec<Request>) {
        let key = key.plain();
        let page = (self.list().h / self.row_height()).floor().max(1.0) as isize;
        match key {
            Key::Tab => self.next_focus(!held.shift),
            Key::Left if self.focus.is_some() => self.next_focus(false),
            Key::Right if self.focus.is_some() => self.next_focus(true),
            Key::Enter | Key::Character(' ') if self.focus.is_some() => {
                if let Some(control) = self.focus {
                    self.activate(control);
                }
            }
            Key::Escape if self.ask.is_some() => self.activate(Control::Cancel),
            // Nothing else until the question is answered.
            _ if self.ask.is_some() => {}
            Key::Up => self.step(-1),
            Key::Down => self.step(1),
            Key::PageUp => self.step(-page),
            Key::PageDown => self.step(page),
            Key::Home => self.step(isize::MIN),
            Key::End => self.step(isize::MAX),
            Key::Left => {
                self.branch(false);
            }
            Key::Right => {
                self.branch(true);
            }
            Key::Delete => self.ask(held.shift),
            Key::Escape if self.focus.is_some() => self.focus = None,
            Key::Escape if !self.filter.is_empty() => {
                self.filter.clear();
                self.arrange();
            }
            Key::Escape => self.selected = None,
            Key::Command('w') => requests.push(Request::Close),
            Key::Command('c') => {
                if let Some(row) = self.chosen() {
                    let number = row.process.id.pid.to_string();
                    requests.push(Request::Copy(Clip::Text(number)));
                }
            }
            Key::Command('r') | Key::Function(5) => self.look(),
            key => {
                if self.view != View::Resources && self.filter.key(key, held) {
                    self.arrange();
                }
            }
        }
    }

    fn at(&self, (x, y): (f32, f32)) -> Option<Control> {
        let spot = self.spots.iter().rev().find(|spot| spot.1.has(x, y));
        spot.map(|spot| spot.0)
    }
}

impl Fields for Manager {
    /// With a process chosen, Delete ends it.
    fn is_mostly_text(&self) -> bool {
        self.selected.is_none() && !self.filter.is_empty()
    }

    fn editing(&mut self) -> &mut Editing {
        &mut self.editing
    }

    fn room(&self) -> (f32, f32) {
        self.size
    }

    fn field_at(&mut self, at: (f32, f32)) -> Option<&mut Text> {
        let here = self.at(at) == Some(Control::Filter);
        self.field().filter(|_| here)
    }

    fn field(&mut self) -> Option<&mut Text> {
        let usable = self.ask.is_none() && self.view != View::Resources;
        usable.then_some(&mut self.filter)
    }
}

impl App for Manager {
    fn pointer(&self) -> Pointer {
        if self.held_edge.is_some() || matches!(self.hover, Some(Control::Edge(_))) {
            Pointer::Sideways
        } else {
            Pointer::Arrow
        }
    }

    fn title(&self) -> String {
        "Menedżer zadań".to_owned()
    }

    fn resized(&mut self, size: (f32, f32)) {
        self.size = size;
        self.scroll.by(0.0, self.list().h, self.total());
    }

    fn styled(&mut self, appearance: &Appearance) {
        self.names.style(appearance);
    }

    fn shown(&mut self, shown: bool) {
        // Nobody sees it, so nothing is read.
        self.next = shown.then(|| self.next.unwrap_or_else(Instant::now));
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
        let (track, total, seen) = (self.track(), self.total(), self.list().h);
        match input {
            Input::Point(at) => {
                if let Some((_, y)) = at
                    && self.scroll.drag(y, track, total)
                {
                    return true;
                }
                if let (Some((x, _)), Some((column, grip))) = (at, self.held_edge) {
                    return self.move_edge(column, x - grip);
                }
                let hover = at.and_then(|at| self.at(at));
                let chart = |at: Option<(f32, f32)>| {
                    at.filter(|(x, y)| self.view == View::Resources && self.chart().has(*x, *y))
                };
                let (old, new) = (chart(self.pointer), chart(at));
                self.pointer = at;
                let moved = old != new;
                return std::mem::replace(&mut self.hover, hover) != hover || moved;
            }
            Input::Release => {
                self.scroll.release();
                if self.held_edge.take().is_some() {
                    self.keep_widths();
                    return true;
                }
                return false;
            }
            Input::Scroll { down, .. } => {
                let step = 3.0 * self.row_height();
                let step = if down { step } else { -step };
                return self.scroll.by(step, seen, total);
            }
            Input::Press {
                at,
                button: Button::Main,
                twice,
                ..
            } => {
                self.focus = None;
                if self.scroll.press(at, track, total) {
                    return true;
                }
                let control = self.at(at);
                if let Some(Control::Edge(column)) = control {
                    if twice {
                        self.widths.reset(self.advanced);
                        self.keep_widths();
                    } else {
                        self.held_edge = Some((column, at.0 - self.edge(column)));
                    }
                } else if let Some(control) = control {
                    self.activate(control);
                }
                if let (Some(Control::Row(id)), true, View::Tree) = (control, twice, self.view)
                    && self.chosen().is_some_and(|row| row.open.is_some())
                {
                    self.toggle_branch(id);
                }
            }
            Input::Press { .. } => return false,
            Input::Key(key, held) => self.key(key, held, requests),
            Input::Pasted(Clip::Text(text)) => {
                self.filter.insert(&text);
                self.arrange();
            }
            Input::Pasted(_) => return false,
        }
        true
    }

    fn draw(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        self.paint(painter, fonts, look);
        self.editing.draw(painter, fonts, look);
    }

    fn deadline(&self) -> Option<Instant> {
        self.next.into_iter().chain(self.editing.deadline()).min()
    }

    fn wake(&mut self) -> bool {
        let held = self.hold();
        if self.next.is_none_or(|next| next > Instant::now()) {
            return held;
        }
        self.look();
        self.next = Some(Instant::now() + Duration::from_secs(self.seconds()));
        true
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// With processes that do not exist, so that no test can end a real one.
    pub fn manager(size: (f32, f32)) -> Manager {
        let mut manager = Manager::empty(Names::none());
        let (all, applications) = crate::rows::tests::some();
        manager.all = all;
        for process in &mut manager.all {
            // Never the number of a process.
            process.id.start = u64::MAX;
        }
        manager.applications = applications;
        manager.guard.uid = 1000;
        manager.resized(size);
        manager.arrange();
        manager
    }

    pub fn press(manager: &mut Manager, key: Key) -> Vec<Request> {
        let mut requests = Vec::new();
        manager.input(Input::Key(key, Held::default()), &mut requests);
        requests
    }

    #[test]
    fn ending_asks_first_and_stays_with_its_process() {
        let mut manager = manager((1080.0, 660.0));
        press(&mut manager, Key::Down);
        let id = manager.selected.expect("a row");
        press(&mut manager, Key::Delete);
        assert_eq!(manager.ask.as_ref().map(|ask| ask.id), Some(id));
        // Enter does not agree by itself.
        press(&mut manager, Key::Enter);
        assert!(manager.ask.is_none() && manager.message.is_none());
        press(&mut manager, Key::Delete);
        manager.activate(Control::Agree);
        let (text, _) = manager.message.clone().expect("a message");
        assert_eq!(text, "Przeglądarka: już nie działa");
    }

    #[test]
    fn the_keyboard_reaches_the_answer() {
        let mut manager = manager((1080.0, 660.0));
        let mut painter = Painter::new(1.0, (1080, 660)).unwrap();
        let look = Look::new(&oneros_core::appearance::Appearance::default(), None);
        press(&mut manager, Key::Down);
        press(&mut manager, Key::Delete);
        manager.draw(&mut painter, &mut Fonts::default(), &look);
        assert_eq!(manager.focus, Some(Control::Cancel));
        press(&mut manager, Key::Tab);
        assert_eq!(manager.focus, Some(Control::Agree));
        press(&mut manager, Key::Tab);
        assert_eq!(manager.focus, Some(Control::Cancel));
    }

    #[test]
    fn needed_processes_cannot_be_ended() {
        let mut manager = manager((1080.0, 660.0));
        manager.activate(Control::View(View::All));
        for character in "oneros-wm".chars() {
            press(&mut manager, Key::Character(character));
        }
        press(&mut manager, Key::Down);
        assert!(manager.chosen().expect("a row").locked);
        press(&mut manager, Key::Delete);
        manager.activate(Control::Force);
        assert!(manager.ask.is_none());
    }

    #[test]
    fn branches_close_with_the_keyboard() {
        let mut manager = manager((1080.0, 660.0));
        manager.activate(Control::View(View::Tree));
        assert_eq!(manager.rows.len(), 8);
        press(&mut manager, Key::Home);
        press(&mut manager, Key::Left);
        assert_eq!(manager.rows.len(), 1);
        press(&mut manager, Key::Right);
        manager.activate(Control::Collapse);
        assert_eq!(manager.rows.len(), 1);
        manager.activate(Control::Collapse);
        assert_eq!(manager.rows.len(), 8);
    }

    #[test]
    fn edges_of_columns_can_be_moved() {
        let mut manager = manager((1080.0, 660.0));
        let mut painter = Painter::new(1.0, (1080, 660)).unwrap();
        let look = Look::new(&oneros_core::appearance::Appearance::default(), None);
        manager.draw(&mut painter, &mut Fonts::default(), &look);
        let edge = |manager: &Manager| manager.edge(Column::Memory);
        let (old, next) = (edge(&manager), manager.edge(Column::Disk));
        let input = |manager: &mut Manager, input| manager.input(input, &mut Vec::new());
        let y = manager.list().y - 10.0;
        let press = |x, twice| Input::Press {
            at: (x, y),
            button: Button::Main,
            twice,
            held: Held::default(),
        };
        input(&mut manager, press(old - 6.0, false));
        assert!(input(&mut manager, Input::Point(Some((old - 36.0, 0.0)))));
        assert_eq!(
            (edge(&manager), manager.edge(Column::Disk)),
            (old - 30.0, next)
        );
        // Nothing disappears.
        input(&mut manager, Input::Point(Some((0.0, 0.0))));
        assert!(edge(&manager) > manager.edge(Column::Processor) + 40.0);
        input(&mut manager, Input::Release);
        assert!(!input(&mut manager, Input::Point(Some((old, 0.0)))));
        assert_eq!(manager.column, Column::Processor, "not sorted anew");
        // Everything still fits into a small window.
        manager.widths.set(false, Column::Processor, 900.0);
        manager.resized((640.0, 420.0));
        assert!(manager.edge(Column::Processor) >= 100.0);
        assert!(manager.edge(Column::Memory) < 600.0);
        manager.widths.reset(false);
        manager.resized((1080.0, 660.0));
        assert_eq!(edge(&manager), old);
    }

    #[test]
    fn nothing_is_read_while_hidden() {
        let mut manager = manager((1080.0, 660.0));
        manager.shown(false);
        assert!(manager.deadline().is_none());
        manager.shown(true);
        assert!(manager.deadline().is_some());
    }
}
