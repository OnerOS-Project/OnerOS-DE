//! From processes to the rows of the table.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use oneros_core::entry::fold;
use oneros_draw::Icon;

use crate::names::Application;
use crate::process::{Id, Process};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Applications,
    All,
    Tree,
    Resources,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Column {
    Name,
    State,
    Processor,
    Nice,
    Number,
    Memory,
    Disk,
    Unit,
    Waits,
    Priority,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub process: Process,
    /// As the user knows it.
    pub name: String,
    /// The name for sorting and searching.
    folded: String,
    pub icon: Icon,
    /// Has windows of its own.
    pub application: bool,
    pub windows: Vec<u32>,
    /// Ending it is not offered.
    pub locked: bool,
    pub depth: usize,
    /// Whether its children are shown, if it has any.
    pub open: Option<bool>,
}

/// Which processes may be ended.
pub struct Guard {
    pub uid: u32,
    /// In a session inside a window: its session manager. Everything else
    /// belongs to the host. The number is zero if it was not found.
    pub session: Option<u32>,
}

/// Without these the session ends or loses parts, so it is left to other ways
/// to stop them.
const NEEDED: [&str; 14] = [
    "oneros-session",
    "oneros-wm",
    "oneros-panel",
    "oneros-wallpaper",
    "oneros-lock",
    "systemd",
    "(sd-pam)",
    "Xorg",
    "X",
    "Xwayland",
    "Xephyr",
    "Xvfb",
    "dbus-daemon",
    "dbus-broker",
];

impl Guard {
    fn locks(&self, process: &Process, parents: &HashMap<u32, u32>) -> bool {
        if process.uid != self.uid || NEEDED.contains(&process.name.as_str()) {
            return true;
        }
        let Some(session) = self.session else {
            return false;
        };
        !above(process.id.pid, parents).any(|pid| pid == session)
    }
}

/// The parent of a process, its parent, and so on.
fn above(pid: u32, parents: &HashMap<u32, u32>) -> impl Iterator<Item = u32> + '_ {
    let next = |pid: &u32| parents.get(pid).copied().filter(|parent| *parent > 0);
    // Read one after the other, so a circle is possible.
    std::iter::successors(next(&pid), next).take(64)
}

pub fn parents(processes: &[Process]) -> HashMap<u32, u32> {
    processes.iter().map(|p| (p.id.pid, p.parent)).collect()
}

/// What decides which rows there are.
pub struct Order<'a> {
    pub view: View,
    pub column: Column,
    pub down: bool,
    /// Already folded.
    pub words: &'a str,
    pub closed: &'a HashSet<Id>,
}

impl Order<'_> {
    fn compare(&self, a: &Row, b: &Row) -> Ordering {
        let by_name = || a.folded.cmp(&b.folded);
        let (one, two) = (&a.process, &b.process);
        let order = match self.column {
            Column::Name => by_name(),
            Column::State => one.state.cmp(&two.state),
            Column::Processor => one.cpu.total_cmp(&two.cpu),
            Column::Nice | Column::Priority => one.nice.cmp(&two.nice),
            Column::Number => one.id.pid.cmp(&two.id.pid),
            Column::Memory => one.memory.cmp(&two.memory),
            Column::Disk => one.disk.cmp(&two.disk),
            Column::Unit => one.unit.cmp(&two.unit),
            Column::Waits => one.waits.cmp(&two.waits),
        };
        let order = if self.down { order.reverse() } else { order };
        // Always the same order for equal ones, so that rows do not jump.
        order.then_with(by_name).then(one.id.pid.cmp(&two.id.pid))
    }

    fn fits(&self, row: &Row) -> bool {
        self.words.is_empty()
            || row.folded.contains(self.words)
            || fold(&row.process.name).contains(self.words)
            || row.process.id.pid.to_string().starts_with(self.words)
    }

    pub fn rows(
        &self,
        processes: &[Process],
        applications: &HashMap<u32, Application>,
        guard: &Guard,
    ) -> Vec<Row> {
        let parents = parents(processes);
        // The application that a process works for, itself included.
        let owner = |pid: u32| {
            let mut line = std::iter::once(pid).chain(above(pid, &parents));
            line.find(|pid| applications.contains_key(pid))
        };
        let row = |process: &Process| {
            let own = applications.get(&process.id.pid);
            let icon = owner(process.id.pid).map(|pid| applications[&pid].icon);
            let name = own.map_or(&process.name, |a| &a.name);
            Row {
                folded: fold(name),
                name: name.clone(),
                icon: icon.unwrap_or(Icon::Process),
                application: own.is_some(),
                windows: own.map(|a| a.windows.clone()).unwrap_or_default(),
                locked: guard.locks(process, &parents),
                depth: 0,
                open: None,
                process: process.clone(),
            }
        };
        match self.view {
            View::Resources => Vec::new(),
            View::Applications => {
                let mut rows: Vec<Row> = processes
                    .iter()
                    .filter(|p| applications.contains_key(&p.id.pid))
                    .map(row)
                    .collect();
                // With everything that works for them.
                for process in processes {
                    if let Some(owner) = owner(process.id.pid)
                        && owner != process.id.pid
                        && let Some(row) = rows.iter_mut().find(|r| r.process.id.pid == owner)
                    {
                        let sum = &mut row.process;
                        sum.cpu += process.cpu;
                        sum.memory += process.memory;
                        sum.disk = match (sum.disk, process.disk) {
                            (Some(a), Some(b)) => Some(a + b),
                            (a, b) => a.or(b),
                        };
                    }
                }
                rows.retain(|row| self.fits(row));
                rows.sort_by(|a, b| self.compare(a, b));
                rows
            }
            View::All => {
                let mut rows: Vec<Row> = processes.iter().map(row).collect();
                rows.retain(|row| self.fits(row));
                rows.sort_by(|a, b| self.compare(a, b));
                rows
            }
            View::Tree => self.tree(processes.iter().map(row).collect()),
        }
    }

    fn tree(&self, mut rows: Vec<Row>) -> Vec<Row> {
        rows.sort_by(|a, b| self.compare(a, b));
        let known: HashSet<u32> = rows.iter().map(|row| row.process.id.pid).collect();
        let mut children: HashMap<u32, Vec<usize>> = HashMap::new();
        let mut wanted = HashSet::new();
        let line: HashMap<u32, u32> = rows
            .iter()
            .map(|row| (row.process.id.pid, row.process.parent))
            .collect();
        for (at, row) in rows.iter().enumerate() {
            // Those whose parent is unknown stand at the left.
            let parent = Some(row.process.parent).filter(|pid| known.contains(pid));
            children.entry(parent.unwrap_or(0)).or_default().push(at);
            if self.fits(row) {
                let pid = row.process.id.pid;
                wanted.insert(pid);
                wanted.extend(above(pid, &line));
            }
        }
        let mut order = Vec::with_capacity(rows.len());
        let mut waiting: Vec<(usize, usize)> = Vec::new();
        let below = |pid: u32, depth: usize, waiting: &mut Vec<(usize, usize)>| {
            let list = children.get(&pid).into_iter().flatten().rev();
            let list = list.filter(|at| wanted.contains(&rows[**at].process.id.pid));
            let before = waiting.len();
            waiting.extend(list.map(|at| (*at, depth)));
            waiting.len() > before
        };
        below(0, 0, &mut waiting);
        while let Some((at, depth)) = waiting.pop() {
            let id = rows[at].process.id;
            let kept = waiting.len();
            let has_children = below(id.pid, depth + 1, &mut waiting);
            // Searching looks into closed branches too.
            let open = !self.closed.contains(&id) || !self.words.is_empty();
            if !open {
                waiting.truncate(kept);
            }
            order.push((at, depth, has_children.then_some(open)));
        }
        let mut rows: Vec<Option<Row>> = rows.into_iter().map(Some).collect();
        let place = |(at, depth, open): (usize, usize, Option<bool>)| {
            let row = rows[at].take()?;
            Some(Row { depth, open, ..row })
        };
        order.into_iter().filter_map(place).collect()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn process(pid: u32, parent: u32, name: &str, cpu: f32) -> Process {
        Process {
            id: Id { pid, start: 1 },
            parent,
            name: name.to_owned(),
            state: 'S',
            uid: 1000,
            cpu,
            memory: u64::from(pid) << 20,
            disk: Some(0),
            nice: 0,
            unit: "session-2".to_owned(),
            waits: "poll".to_owned(),
        }
    }

    pub fn some() -> (Vec<Process>, HashMap<u32, Application>) {
        let mut processes = vec![
            process(1, 0, "systemd", 0.0),
            process(20, 1, "oneros-session", 0.0),
            process(21, 20, "oneros-wm", 0.1),
            process(30, 21, "web", 4.0),
            process(31, 30, "Web Content", 6.0),
            process(32, 31, "sandbox", 1.0),
            process(40, 21, "xterm", 0.2),
            process(50, 1, "backup", 9.0),
        ];
        processes[0].uid = 0;
        let application = |name: &str, icon, window| Application {
            name: name.to_owned(),
            icon,
            windows: vec![window],
        };
        let applications = HashMap::from([
            (30, application("Przeglądarka", Icon::Web, 5)),
            (40, application("Terminal", Icon::Terminal, 6)),
        ]);
        (processes, applications)
    }

    fn rows(view: View, words: &str, closed: &[u32], session: Option<u32>) -> Vec<Row> {
        let (processes, applications) = some();
        let closed = closed.iter().map(|pid| Id {
            pid: *pid,
            start: 1,
        });
        let order = Order {
            view,
            column: Column::Processor,
            down: true,
            words,
            closed: &closed.collect(),
        };
        let guard = Guard { uid: 1000, session };
        order.rows(&processes, &applications, &guard)
    }

    fn numbers(rows: &[Row]) -> Vec<u32> {
        rows.iter().map(|row| row.process.id.pid).collect()
    }

    #[test]
    fn applications_count_their_helpers() {
        let rows = rows(View::Applications, "", &[], None);
        assert_eq!(numbers(&rows), [30, 40]);
        assert_eq!(rows[0].process.cpu, 11.0);
        assert_eq!(rows[0].process.memory, (30 + 31 + 32) << 20);
        assert_eq!(rows[0].name, "Przeglądarka");
    }

    #[test]
    fn the_tree_keeps_families_together() {
        let all = rows(View::Tree, "", &[], None);
        assert_eq!(numbers(&all), [1, 50, 20, 21, 30, 31, 32, 40]);
        let depths: Vec<usize> = all.iter().map(|row| row.depth).collect();
        assert_eq!(depths, [0, 1, 1, 2, 3, 4, 5, 3]);
        assert_eq!((all[4].open, all[6].open), (Some(true), None));
        let closed = rows(View::Tree, "", &[30], None);
        assert_eq!(numbers(&closed), [1, 50, 20, 21, 30, 40]);
        assert_eq!(closed[4].open, Some(false));
        // Finds what is in a closed branch, and shows where it belongs.
        let found = rows(View::Tree, "sand", &[30], None);
        assert_eq!(numbers(&found), [1, 20, 21, 30, 31, 32]);
    }

    #[test]
    fn the_filter_knows_names_and_numbers() {
        assert_eq!(numbers(&rows(View::All, "przeg", &[], None)), [30]);
        assert_eq!(numbers(&rows(View::All, "5", &[], None)), [50]);
        assert!(rows(View::All, "nic takiego", &[], None).is_empty());
    }

    #[test]
    fn needed_and_foreign_processes_are_locked() {
        let locked = |session| -> Vec<u32> {
            let rows = rows(View::Tree, "", &[], session);
            let locked: Vec<Row> = rows.into_iter().filter(|row| row.locked).collect();
            numbers(&locked)
        };
        assert_eq!(locked(None), [1, 20, 21]);
        // Nothing of the host from a session in a window.
        assert_eq!(locked(Some(20)), [1, 50, 20, 21]);
        assert_eq!(locked(Some(0)).len(), 8);
    }

    #[test]
    fn a_circle_of_parents_ends() {
        let line = HashMap::from([(1, 2), (2, 1)]);
        assert_eq!(above(1, &line).count(), 64);
    }
}
