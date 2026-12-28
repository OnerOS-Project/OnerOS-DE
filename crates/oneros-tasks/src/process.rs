//! Processes, read from `/proc`.

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt as _;
use std::path::Path;
use std::time::Instant;

use nix::unistd::{SysconfVar, sysconf};

/// What tells a process from a later one with the same number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Id {
    pub pid: u32,
    /// Ticks after the computer started.
    pub start: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Process {
    pub id: Id,
    pub parent: u32,
    pub name: String,
    /// The letter of the kernel.
    pub state: char,
    pub uid: u32,
    /// Share of all processors together, in percent.
    pub cpu: f32,
    /// Bytes that only this process uses.
    pub memory: u64,
    /// Bytes per second, read and written. `None` if we may not know.
    pub disk: Option<u64>,
    pub nice: i32,
    /// Unit of systemd. Only read for the advanced columns.
    pub unit: String,
    /// Where in the kernel it sleeps. Only read for the advanced columns.
    pub waits: String,
}

/// The parts of `/proc/PID/stat` that we need.
#[derive(Debug, PartialEq, Eq)]
struct Stat {
    name: String,
    state: char,
    parent: u32,
    ticks: u64,
    nice: i32,
    start: u64,
}

fn stat(text: &str) -> Option<Stat> {
    // The name may contain spaces and brackets, so look for the last one.
    let (before, after) = text.rsplit_once(')')?;
    let name = before.split_once('(')?.1.to_owned();
    let fields: Vec<&str> = after.split_whitespace().collect();
    // Counted from the third field, the state.
    let number = |at: usize| fields.get(at - 3)?.parse::<u64>().ok();
    Some(Stat {
        name,
        state: fields.first()?.chars().next()?,
        parent: u32::try_from(number(4)?).ok()?,
        ticks: number(14)?.saturating_add(number(15)?),
        nice: fields.get(16)?.parse().ok()?,
        start: number(22)?,
    })
}

/// Bytes of a process that it does not share, from `/proc/PID/statm`.
fn memory(text: &str, page: u64) -> u64 {
    let mut pages = text.split(' ').skip(1).map_while(|n| n.parse::<u64>().ok());
    let (resident, shared) = (pages.next().unwrap_or(0), pages.next().unwrap_or(0));
    resident.saturating_sub(shared) * page
}

/// Bytes read from and written to disks, from `/proc/PID/io`.
fn transferred(text: &str) -> u64 {
    text.lines()
        .filter_map(|line| line.split_once(": "))
        .filter(|(key, _)| matches!(*key, "read_bytes" | "write_bytes"))
        .filter_map(|(_, value)| value.trim().parse::<u64>().ok())
        .sum()
}

/// The kernel keeps 15 bytes of a name. The program that was started has all
/// of it.
fn full_name(short: &str, command: &[u8]) -> String {
    let first = command.split(|byte| *byte == 0).next().unwrap_or_default();
    let first = String::from_utf8_lossy(first);
    // Some programs write a whole line there.
    let program = first.split(' ').next().unwrap_or_default();
    let base = program.rsplit('/').next().unwrap_or_default();
    let name = if short.len() >= 15 && base.starts_with(short) {
        base
    } else {
        short
    };
    // How Nix calls what a wrapper starts, sometimes cut off.
    let Some(inner) = name.strip_prefix('.') else {
        return name.to_owned();
    };
    let wrapped = inner.rfind("-wr").filter(|at| {
        let end = &inner[*at..];
        *at > 0 && "-wrapped".starts_with(end)
    });
    wrapped.map_or(name, |at| &inner[..at]).to_owned()
}

/// The last part of a control group, without its kind.
fn unit(text: &str) -> String {
    let path = text.lines().find_map(|line| line.strip_prefix("0::"));
    let last = path.unwrap_or_default().trim_end();
    let last = last.rsplit('/').next().unwrap_or_default();
    let name = last
        .strip_suffix(".service")
        .or_else(|| last.strip_suffix(".scope"))
        .unwrap_or(last);
    // Names in units write some characters as `\x2d`.
    name.replace("\\x2d", "-")
}

/// What was counted the last time.
#[derive(Clone, Copy)]
struct Count {
    ticks: u64,
    bytes: Option<u64>,
    seen: Instant,
}

pub struct Processes {
    counts: HashMap<Id, Count>,
    ticks_per_second: f32,
    page: u64,
    processors: f32,
}

impl Processes {
    pub fn new(processors: usize) -> Self {
        let ask = |what| sysconf(what).ok().flatten().filter(|n| *n > 0);
        Self {
            counts: HashMap::new(),
            ticks_per_second: ask(SysconfVar::CLK_TCK).unwrap_or(100) as f32,
            page: ask(SysconfVar::PAGE_SIZE).unwrap_or(4096) as u64,
            processors: processors.max(1) as f32,
        }
    }

    /// All processes but those of the kernel itself.
    pub fn read(&mut self, advanced: bool) -> Vec<Process> {
        let Ok(entries) = fs::read_dir("/proc") else {
            return Vec::new();
        };
        let mut found = Vec::new();
        let mut counts = HashMap::with_capacity(self.counts.len());
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(pid) = name.to_str().and_then(|name| name.parse().ok()) else {
                continue;
            };
            // It may end at any time.
            if let Some((process, count)) = self.one(pid, &entry.path(), advanced) {
                counts.insert(process.id, count);
                found.push(process);
            }
        }
        self.counts = counts;
        found
    }

    fn one(&self, pid: u32, path: &Path, advanced: bool) -> Option<(Process, Count)> {
        let read = |name: &str| fs::read(path.join(name)).ok();
        let text = |name: &str| read(name).map(|b| String::from_utf8_lossy(&b).into_owned());
        let stat = stat(&text("stat")?)?;
        // Threads of the kernel hang on this one.
        if pid == 2 || stat.parent == 2 {
            return None;
        }
        let id = Id {
            pid,
            start: stat.start,
        };
        let count = Count {
            ticks: stat.ticks,
            bytes: text("io").map(|text| transferred(&text)),
            seen: Instant::now(),
        };
        let (mut cpu, mut disk) = (0.0, count.bytes.map(|_| 0));
        if let Some(old) = self.counts.get(&id) {
            let time = count.seen.duration_since(old.seen).as_secs_f32().max(0.001);
            let ticks = count.ticks.saturating_sub(old.ticks) as f32;
            cpu = ticks / self.ticks_per_second / time / self.processors * 100.0;
            if let (Some(new), Some(old)) = (count.bytes, old.bytes) {
                disk = Some((new.saturating_sub(old) as f32 / time) as u64);
            }
        }
        let long = stat.name.len() >= 15;
        let command = if long { read("cmdline") } else { None };
        let mut process = Process {
            id,
            parent: stat.parent,
            name: full_name(&stat.name, &command.unwrap_or_default()),
            state: stat.state,
            uid: fs::metadata(path).ok()?.uid(),
            cpu: cpu.min(100.0),
            memory: memory(&text("statm").unwrap_or_default(), self.page),
            disk,
            nice: stat.nice,
            unit: String::new(),
            waits: String::new(),
        };
        if advanced {
            process.unit = unit(&text("cgroup").unwrap_or_default());
            let waits = text("wchan").unwrap_or_default();
            process.waits = waits.trim_matches(['0', '\0', '\n']).to_owned();
        }
        Some((process, count))
    }
}

/// The start time of a process now, to be sure that it is still the same one.
pub fn is_alive(id: Id) -> bool {
    let text = fs::read(format!("/proc/{}/stat", id.pid)).unwrap_or_default();
    stat(&String::from_utf8_lossy(&text)).is_some_and(|stat| stat.start == id.start)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_odd_names() {
        let text = "42 (a) b (c)) S 7 1 1 0 -1 4 3 0 0 0 10 5 0 0 20 -5 1 0 9799605 20 11 184";
        assert_eq!(
            stat(text),
            Some(Stat {
                name: "a) b (c)".to_owned(),
                state: 'S',
                parent: 7,
                ticks: 15,
                nice: -5,
                start: 9_799_605,
            })
        );
        assert_eq!(stat("42 (cut off) S 7"), None);
        assert_eq!(stat(""), None);
    }

    #[test]
    fn names_are_whole_and_without_wrappers() {
        let name = |short: &str, command: &str| full_name(short, command.as_bytes());
        assert_eq!(name("bash", "/bin/sh\0-c"), "bash");
        assert_eq!(
            name("oneros-wallpape", "/x/oneros-wallpaper\0--x"),
            "oneros-wallpaper"
        );
        assert_eq!(
            name("Web Content 123", "/usr/lib/firefox"),
            "Web Content 123"
        );
        assert_eq!(name(".gedit-wrapped", ""), "gedit");
        assert_eq!(name(".evolution-wrap", ""), "evolution");
        assert_eq!(name(".hidden", ""), ".hidden");
    }

    #[test]
    fn other_files_are_read() {
        assert_eq!(memory("4937 1254 1066 255 0 705 0\n", 4096), 188 * 4096);
        assert_eq!(memory("", 4096), 0);
        let io = "rchar: 9\nread_bytes: 10\nwrite_bytes: 4096\ncancelled_write_bytes: 1\n";
        assert_eq!(transferred(io), 4106);
        let group = "0::/user.slice/app-a\\x2db.scope\n";
        assert_eq!(unit(group), "app-a-b");
        assert_eq!(unit("0::/\n"), "");
    }

    #[test]
    fn finds_this_process() {
        let mut processes = Processes::new(1);
        let own = |list: Vec<Process>| list.into_iter().find(|p| p.id.pid == std::process::id());
        let first = own(processes.read(true)).expect("we run");
        assert!(first.memory > 0 && first.cpu == 0.0);
        assert!(is_alive(first.id));
        assert!(!is_alive(Id {
            start: first.id.start + 1,
            ..first.id
        }));
        assert_eq!(own(processes.read(false)).expect("we run").id, first.id);
    }
}
