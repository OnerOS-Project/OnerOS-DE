//! What the computer as a whole does, and did in the last minute.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How far back the charts go.
pub const SPAN: Duration = Duration::from_secs(60);
/// Bytes in a sector of `/proc/diskstats`, whatever the disk itself uses.
const SECTOR: u64 = 512;
/// Counters are too coarse to compare them sooner.
const LEAST: Duration = Duration::from_millis(300);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resource {
    Processor,
    Memory,
    Disk,
    Network,
}

impl Resource {
    pub const ALL: [Self; 4] = [Self::Processor, Self::Memory, Self::Disk, Self::Network];

    pub fn name(self) -> &'static str {
        match self {
            Self::Processor => "Procesor",
            Self::Memory => "Pamięć",
            Self::Disk => "Dysk",
            Self::Network => "Sieć",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    pub total: u64,
    pub available: u64,
    pub cached: u64,
    pub swap_total: u64,
    pub swap_free: u64,
}

impl Memory {
    pub fn used(self) -> u64 {
        self.total.saturating_sub(self.available)
    }
}

fn memory(text: &str) -> Memory {
    let value = |name: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))
            .and_then(|rest| rest.trim().strip_suffix(" kB")?.parse::<u64>().ok())
            .map_or(0, |kilobytes| kilobytes * 1024)
    };
    Memory {
        total: value("MemTotal"),
        available: value("MemAvailable"),
        cached: value("Cached"),
        swap_total: value("SwapTotal"),
        swap_free: value("SwapFree"),
    }
}

/// Working and all ticks: of everything, then of each processor.
fn ticks(text: &str) -> Vec<(u64, u64)> {
    let lines = text.lines().take_while(|line| line.starts_with("cpu"));
    let count = |line: &str| {
        // Time for guests is part of the first two fields.
        let fields = line.split_whitespace().skip(1).take(8);
        let fields: Vec<u64> = fields.filter_map(|n| n.parse().ok()).collect();
        let all: u64 = fields.iter().sum();
        // Waiting for a disk is idle time as well.
        let idle: u64 = fields.iter().skip(3).take(2).sum();
        (all - idle, all)
    };
    lines.map(count).collect()
}

/// Bytes read and written by whole disks. `is_disk` leaves out partitions and
/// what lies on other disks.
fn disks(text: &str, is_disk: impl Fn(&str) -> bool) -> (u64, u64) {
    let mut sum = (0, 0);
    for line in text.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let number = |at: usize| fields.get(at).and_then(|n| n.parse::<u64>().ok());
        if let (Some(name), Some(read), Some(written)) = (fields.get(2), number(5), number(9))
            && is_disk(name)
        {
            sum = (sum.0 + read * SECTOR, sum.1 + written * SECTOR);
        }
    }
    sum
}

/// Bytes received and sent by real devices.
fn network(text: &str, is_device: impl Fn(&str) -> bool) -> (u64, u64) {
    let mut sum = (0, 0);
    for line in text.lines() {
        let Some((name, rest)) = line.split_once(':') else {
            continue;
        };
        let fields: Vec<u64> = rest
            .split_whitespace()
            .filter_map(|n| n.parse().ok())
            .collect();
        if let (Some(received), Some(sent)) = (fields.first(), fields.get(8))
            && is_device(name.trim())
        {
            sum = (sum.0 + received, sum.1 + sent);
        }
    }
    sum
}

/// The sensor of the processor, among those of other parts.
fn sensor() -> Option<PathBuf> {
    const KNOWN: [&str; 5] = [
        "coretemp",
        "k10temp",
        "zenpower",
        "cpu_thermal",
        "cpu-thermal",
    ];
    let folders = fs::read_dir("/sys/class/hwmon").ok()?.flatten();
    folders
        .map(|folder| folder.path())
        .find(|path| {
            let name = fs::read_to_string(path.join("name")).unwrap_or_default();
            KNOWN.contains(&name.trim())
        })
        .map(|path| path.join("temp1_input"))
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Counters {
    disk: (u64, u64),
    network: (u64, u64),
}

/// Two directions, in bytes per second.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flow {
    pub into: u64,
    pub out: u64,
}

impl Flow {
    pub fn sum(self) -> u64 {
        self.into + self.out
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub at: Instant,
    /// Percent, bytes, or bytes per second. In the order of [`Resource`].
    values: [f32; 4],
}

impl Point {
    pub fn value(&self, resource: Resource) -> f32 {
        self.values[resource as usize]
    }
}

#[derive(Default)]
pub struct Resources {
    /// Percent.
    pub processor: f32,
    pub processors: Vec<f32>,
    pub memory: Memory,
    /// Read, and written.
    pub disk: Flow,
    /// Received, and sent.
    pub network: Flow,
    pub load: String,
    /// Degrees Celsius.
    pub temperature: Option<f32>,
    /// Of the first processor, in gigahertz.
    pub speed: Option<f32>,
    pub history: VecDeque<Point>,
    sensor: Option<PathBuf>,
    ticks: Vec<(u64, u64)>,
    counters: Option<(Instant, Counters)>,
}

impl Resources {
    pub fn new() -> Self {
        Self {
            sensor: sensor(),
            ..Self::default()
        }
    }

    pub fn read(&mut self) {
        let now = Instant::now();
        let then = self.counters.as_ref().map(|counters| counters.0);
        if then.is_some_and(|then| now.duration_since(then) < LEAST) {
            return;
        }
        let text = |path: &str| fs::read_to_string(path).unwrap_or_default();
        let ticks = ticks(&text("/proc/stat"));
        let shares: Vec<f32> = ticks
            .iter()
            .enumerate()
            .map(|(at, new)| {
                let old = self.ticks.get(at).copied().unwrap_or(*new);
                let all = new.1.saturating_sub(old.1).max(1);
                new.0.saturating_sub(old.0) as f32 / all as f32 * 100.0
            })
            .collect();
        self.ticks = ticks;
        self.processor = shares.first().copied().unwrap_or_default();
        self.processors = shares.into_iter().skip(1).collect();
        self.memory = memory(&text("/proc/meminfo"));

        let has = |base: &str, name: &str, part: &str| {
            Path::new(base).join(name).join(part).exists() && !name.contains('/')
        };
        let counters = Counters {
            // What has a device behind it is neither made up nor a partition.
            disk: disks(&text("/proc/diskstats"), |name| {
                has("/sys/block", name, "device")
            }),
            network: network(&text("/proc/net/dev"), |name| {
                has("/sys/class/net", name, "device")
            }),
        };
        if let Some((then, old)) = self.counters.replace((now, counters)) {
            let time = now.duration_since(then).as_secs_f32().max(0.001);
            let rate = |new: (u64, u64), old: (u64, u64)| Flow {
                into: (new.0.saturating_sub(old.0) as f32 / time) as u64,
                out: (new.1.saturating_sub(old.1) as f32 / time) as u64,
            };
            self.disk = rate(counters.disk, old.disk);
            self.network = rate(counters.network, old.network);
        }
        let load = text("/proc/loadavg");
        let load: Vec<String> = load
            .split(' ')
            .take(3)
            .map(|n| n.replace('.', ","))
            .collect();
        self.load = load.join(", ");
        let number = |path: &Path| {
            let text = fs::read_to_string(path).ok()?;
            text.trim().parse::<f32>().ok()
        };
        self.temperature = self
            .sensor
            .as_deref()
            .and_then(number)
            .map(|milli| milli / 1000.0);
        let speed = Path::new("/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq");
        self.speed = number(speed).map(|kilo| kilo / 1_000_000.0);
        // The first look has nothing to compare with.
        if then.is_some() {
            self.remember(now);
        }
    }

    fn remember(&mut self, at: Instant) {
        self.history.push_back(Point {
            at,
            values: [
                self.processor,
                self.memory.used() as f32,
                self.disk.sum() as f32,
                self.network.sum() as f32,
            ],
        });
        // One older point, for the line at the left edge.
        while self
            .history
            .get(1)
            .is_some_and(|point| at.duration_since(point.at) > SPAN)
        {
            self.history.pop_front();
        }
    }

    /// The highest value of a chart.
    pub fn top(&self, resource: Resource) -> f32 {
        match resource {
            Resource::Processor => 100.0,
            Resource::Memory => (self.memory.total as f32).max(1.0),
            Resource::Disk | Resource::Network => {
                let values = self.history.iter().map(|point| point.value(resource));
                round_up(values.fold(0.0, f32::max))
            }
        }
    }
}

/// The next round number of kilobytes, megabytes and so on, at least 10 kB.
fn round_up(value: f32) -> f32 {
    let least = 10.0 * 1024.0;
    let mut unit = 1024.0;
    loop {
        for count in [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0] {
            if unit * count >= value.max(least) {
                return unit * count;
            }
        }
        unit *= 1024.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_memory_and_processors() {
        let text = "MemTotal: 2000 kB\nMemFree: 1 kB\nMemAvailable:    500 kB\nSwapCached: 9 kB\nCached: 3 kB\n";
        let memory = memory(text);
        assert_eq!(memory.used(), 1500 * 1024);
        assert_eq!(memory.cached, 3 * 1024);
        let text = "cpu  10 0 10 70 10 0 0 0 5 0\ncpu0 1 2 3 4\nintr 5\n";
        assert_eq!(ticks(text), [(20, 100), (6, 10)]);
    }

    #[test]
    fn only_devices_count() {
        let text = " 8 0 sda 1 0 10 1 2 0 20 2 0 0 0\n 8 1 sda1 1 0 10 1 2 0 20 2 0 0 0\n";
        assert_eq!(disks(text, |name| name == "sda"), (5120, 10240));
        let text = "Inter-| Receive\n face |bytes\n    lo: 5 0 0 0 0 0 0 0 5 0\n eth0:7 0 0 0 0 0 0 0 9 0\n";
        assert_eq!(network(text, |name| name == "eth0"), (7, 9));
        assert_eq!(network("bad: x", |_| true), (0, 0));
    }

    #[test]
    fn the_history_covers_a_minute() {
        let mut resources = Resources::default();
        let start = Instant::now();
        for second in 0..200 {
            resources.remember(start + Duration::from_secs(second));
        }
        assert_eq!(resources.history.len(), 62);
    }

    #[test]
    fn charts_have_round_tops() {
        assert_eq!(round_up(0.0), 10.0 * 1024.0);
        assert_eq!(round_up(10_241.0), 20.0 * 1024.0);
        assert_eq!(round_up(600.0 * 1024.0), 1024.0 * 1024.0);
    }
}
