//! How much memory and processor time the desktop itself takes, without the
//! applications that run on it.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

/// How often to look while somebody watches.
pub const EVERY: Duration = Duration::from_secs(2);
/// Ticks in a second: what Linux tells programs, whatever the kernel uses.
const TICKS: f64 = 100.0;

#[derive(Clone, Debug)]
pub struct Usage {
    at: Instant,
    /// Kilobytes. What several processes share is divided among them.
    memory: u64,
    /// Of each process since it began, in ticks.
    ticks: HashMap<i32, u64>,
    /// Percent of all processors together, once there are two looks.
    processor: Option<f64>,
}

struct Process {
    id: i32,
    parent: i32,
    name: String,
    ticks: u64,
}

/// A line of `/proc/ID/stat`. The name can hold spaces and parentheses.
fn parse(id: i32, stat: &str) -> Option<Process> {
    let (begin, end) = (stat.find('(')?, stat.rfind(')')?);
    let fields: Vec<&str> = stat.get(end + 1..)?.split_whitespace().collect();
    let number = |at: usize| fields.get(at)?.parse::<u64>().ok();
    Some(Process {
        id,
        parent: fields.get(1)?.parse().ok()?,
        name: stat.get(begin + 1..end)?.to_owned(),
        ticks: number(11)? + number(12)?,
    })
}

/// Components and applications of ours that this session has started.
fn ours(processes: &[Process], session: i32) -> Vec<&Process> {
    let parents: HashMap<i32, i32> = processes.iter().map(|p| (p.id, p.parent)).collect();
    let belongs = |process: &Process| {
        let mut id = process.id;
        // Never in a circle, even if ids were used again meanwhile.
        for _ in 0..64 {
            if id == session {
                return true;
            }
            match parents.get(&id) {
                Some(parent) => id = *parent,
                None => return false,
            }
        }
        false
    };
    let own = |process: &&Process| process.name.starts_with("oneros-") && belongs(process);
    processes.iter().filter(own).collect()
}

fn memory(id: i32) -> Option<u64> {
    let rollup = std::fs::read_to_string(format!("/proc/{id}/smaps_rollup")).ok()?;
    let line = rollup.lines().find_map(|line| line.strip_prefix("Pss:"))?;
    line.trim().strip_suffix("kB")?.trim().parse().ok()
}

impl Usage {
    /// `before` is the last look, to see what happened since.
    pub fn read(session: i32, before: Option<&Self>) -> Self {
        let folders = std::fs::read_dir(Path::new("/proc")).into_iter().flatten();
        let processes: Vec<Process> = folders
            .flatten()
            .filter_map(|folder| {
                let id = folder.file_name().to_str()?.parse().ok()?;
                let stat = std::fs::read_to_string(folder.path().join("stat")).ok()?;
                parse(id, &stat)
            })
            .collect();
        let ours = ours(&processes, session);
        let mut usage = Self {
            at: Instant::now(),
            // The lock screen and the dialog for passwords do not tell.
            memory: ours.iter().filter_map(|process| memory(process.id)).sum(),
            ticks: ours
                .iter()
                .map(|process| (process.id, process.ticks))
                .collect(),
            processor: None,
        };
        usage.processor = before.and_then(|before| usage.since(before));
        usage
    }

    fn since(&self, before: &Self) -> Option<f64> {
        let passed = (self.at - before.at).as_secs_f64();
        if passed < 0.2 {
            return before.processor;
        }
        let used = |(id, ticks): (&i32, &u64)| {
            let old = before.ticks.get(id).copied().unwrap_or(0);
            ticks.saturating_sub(old)
        };
        let used: u64 = self.ticks.iter().map(used).sum();
        let count = std::thread::available_parallelism().map_or(1, usize::from);
        Some(100.0 * used as f64 / TICKS / passed / count as f64)
    }

    /// Memory and processor, for people.
    pub fn texts(&self) -> (String, String) {
        let memory = format!(
            "{:.1} MB · procesy: {}",
            self.memory as f64 / 1024.0,
            self.ticks.len()
        );
        let processor = self
            .processor
            .map_or("…".to_owned(), |percent| format!("{percent:.1}%"));
        (memory.replace('.', ","), processor.replace('.', ","))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_processes_count() {
        let line = |parent: i32, name: &str, ticks: u64| {
            format!("1 ({name}) S {parent} 1 1 0 -1 0 0 0 0 0 {ticks} 1 0 0 20 0 1 0 5")
        };
        let list = [
            (10, line(1, "oneros-session", 1)),
            (11, line(10, "oneros-wm", 5)),
            (12, line(11, "a) (b", 100)),
            (13, line(12, "oneros-files", 7)),
            // Of another session.
            (20, line(1, "oneros-panel", 50)),
        ];
        let processes: Vec<Process> = list
            .iter()
            .map(|(id, stat)| parse(*id, stat).unwrap())
            .collect();
        assert_eq!(processes[2].name, "a) (b");
        let ours = ours(&processes, 10);
        let found: Vec<_> = ours.iter().map(|p| (p.id, p.ticks)).collect();
        assert_eq!(found, [(10, 2), (11, 6), (13, 8)]);
        assert!(parse(1, "nonsense").is_none());
    }

    #[test]
    fn processor_time_is_a_share() {
        let now = Instant::now();
        let look = |seconds, ticks: &[(i32, u64)]| Usage {
            at: now + Duration::from_secs(seconds),
            memory: 2048,
            ticks: ticks.iter().copied().collect(),
            processor: None,
        };
        let before = look(0, &[(1, 100), (2, 900)]);
        let mut after = look(2, &[(1, 300)]);
        let share = after.since(&before).unwrap();
        let count = std::thread::available_parallelism().map_or(1, usize::from);
        assert!((share * count as f64 - 100.0).abs() < 0.01, "{share}");
        after.processor = Some(1.25);
        assert_eq!(after.texts().0, "2,0 MB · procesy: 1");
    }
}
