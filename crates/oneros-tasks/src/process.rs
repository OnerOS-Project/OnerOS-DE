//! Processes, read from `/proc`.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::Read as _;
use std::os::unix::fs::MetadataExt as _;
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
    /// Pages that were touched for the first time, and those in memory. As long
    /// as they stay the same, the use of memory does too.
    pages: (u64, u64),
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
        pages: (number(10)?, number(24).unwrap_or(0)),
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

/// Everything is read again after this many looks, in case it changed without
/// a sign.
const RENEW: u32 = 16;

/// What is known from the last look, to read as little as possible: most
/// processes sleep, and each file in `/proc` costs time.
struct Known {
    start: u64,
    short: String,
    name: String,
    uid: u32,
    ticks: u64,
    pages: (u64, u64),
    memory: u64,
    /// `None` if we may not know.
    bytes: Option<u64>,
    /// When the ticks were read, and the bytes.
    seen: Instant,
    counted: Instant,
}

/// Reads small files into the same memory again and again.
struct Reader {
    path: String,
    bytes: Vec<u8>,
}

impl Reader {
    /// The kernel hands out such a file at once if there is room for it.
    const ROOM: usize = 8192;

    fn read(&mut self, pid: u32, name: &str) -> Option<&[u8]> {
        self.path.clear();
        // Writing to a string cannot fail.
        write!(self.path, "/proc/{pid}/{name}").ok()?;
        let mut file = File::open(&self.path).ok()?;
        self.bytes.resize(Self::ROOM, 0);
        let length = file.read(&mut self.bytes).ok()?;
        Some(&self.bytes[..length])
    }

    fn text(&mut self, pid: u32, name: &str) -> Option<std::borrow::Cow<'_, str>> {
        self.read(pid, name).map(String::from_utf8_lossy)
    }
}

pub struct Processes {
    known: HashMap<u32, Known>,
    /// Threads of the kernel. They stay, and are never shown.
    kernel: HashSet<u32>,
    looks: u32,
    reader: Reader,
    ticks_per_second: f32,
    page: u64,
    processors: f32,
}

impl Processes {
    pub fn new(processors: usize) -> Self {
        let ask = |what| sysconf(what).ok().flatten().filter(|n| *n > 0);
        Self {
            known: HashMap::new(),
            kernel: HashSet::new(),
            looks: 0,
            reader: Reader {
                path: String::new(),
                bytes: Vec::new(),
            },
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
        self.looks = self.looks.wrapping_add(1);
        let renew = self.looks.is_multiple_of(RENEW);
        if renew {
            self.kernel.clear();
        }
        let mut found = Vec::with_capacity(self.known.len());
        let mut known = HashMap::with_capacity(self.known.len());
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(pid) = name.to_str().and_then(|name| name.parse().ok()) else {
                continue;
            };
            if self.kernel.contains(&pid) {
                continue;
            }
            let old = self.known.remove(&pid);
            // It may end at any time.
            if let Some((process, new)) = self.one(pid, old, renew, advanced) {
                known.insert(pid, new);
                found.push(process);
            }
        }
        self.known = known;
        found
    }

    fn one(
        &mut self,
        pid: u32,
        old: Option<Known>,
        renew: bool,
        advanced: bool,
    ) -> Option<(Process, Known)> {
        let reader = &mut self.reader;
        let stat = stat(&reader.text(pid, "stat")?)?;
        let now = Instant::now();
        // Threads of the kernel hang on this one.
        if pid == 2 || stat.parent == 2 {
            self.kernel.insert(pid);
            return None;
        }
        let old = old.filter(|old| old.start == stat.start);
        let same = old
            .as_ref()
            .filter(|old| !renew && old.short == stat.name)
            .map(|old| (old.name.clone(), old.uid));
        let (name, uid) = if let Some(same) = same {
            same
        } else {
            // A new program, or one that began another.
            let command = if stat.name.len() >= 15 {
                reader.read(pid, "cmdline").unwrap_or_default()
            } else {
                &[]
            };
            let name = full_name(&stat.name, command);
            (name, fs::metadata(format!("/proc/{pid}")).ok()?.uid())
        };
        // Without time on a processor nothing else can have happened.
        let still = old
            .as_ref()
            .filter(|old| !renew && old.ticks == stat.ticks && old.pages == stat.pages);
        let mut cpu = 0.0;
        let (memory, bytes, disk, counted);
        if let Some(old) = still {
            (memory, bytes, counted) = (old.memory, old.bytes, old.counted);
            disk = bytes.map(|_| 0);
        } else {
            memory = self::memory(&reader.text(pid, "statm").unwrap_or_default(), self.page);
            // What was refused once is not asked for each time.
            let refused = old.as_ref().is_some_and(|old| old.bytes.is_none()) && !renew;
            let text = if refused {
                None
            } else {
                reader.text(pid, "io")
            };
            bytes = text.map(|text| transferred(&text));
            counted = now;
            let since = |then| now.duration_since(then).as_secs_f32().max(0.001);
            if let Some(old) = &old {
                let ticks = stat.ticks.saturating_sub(old.ticks) as f32;
                cpu = ticks / self.ticks_per_second / since(old.seen) / self.processors * 100.0;
            }
            disk = bytes.map(|new| match &old {
                Some(Known {
                    bytes: Some(old),
                    counted,
                    ..
                }) => (new.saturating_sub(*old) as f32 / since(*counted)) as u64,
                _ => 0,
            });
        }
        let mut process = Process {
            id: Id {
                pid,
                start: stat.start,
            },
            parent: stat.parent,
            name: name.clone(),
            state: stat.state,
            uid,
            cpu: cpu.min(100.0),
            memory,
            disk,
            nice: stat.nice,
            unit: String::new(),
            waits: String::new(),
        };
        if advanced {
            process.unit = unit(&reader.text(pid, "cgroup").unwrap_or_default());
            let waits = reader.text(pid, "wchan").unwrap_or_default();
            process.waits = waits.trim_matches(['0', '\0', '\n']).to_owned();
        }
        let known = Known {
            start: stat.start,
            short: stat.name,
            name,
            uid,
            ticks: stat.ticks,
            pages: stat.pages,
            memory,
            bytes,
            seen: now,
            counted,
        };
        Some((process, known))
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
                pages: (3, 11),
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
