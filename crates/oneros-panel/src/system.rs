//! State of the computer for the quick actions, and changing it.
//!
//! Everything is optional: what is not there is not offered. In a session that
//! runs in a window only the sound can be changed, and only if its server can
//! be reached, because network and power belong to the host.

use std::io::Read as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SINK: &str = "@DEFAULT_AUDIO_SINK@";
/// Longer than any of these programs needs. The shell waits for them.
const PATIENCE: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Volume {
    /// 0 to 100.
    pub percent: u8,
    pub muted: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Network {
    pub connected: bool,
    /// State of the radio, if there is one that can be switched.
    pub wifi: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Suspend,
    Restart,
    Off,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub volume: Option<Volume>,
    pub network: Network,
    /// Percent.
    pub battery: Option<u8>,
}

impl State {
    pub fn read(nested: bool) -> Self {
        let own_computer = !nested;
        let mut network = network(Path::new("/sys/class/net"));
        if own_computer && network.wifi.is_some() {
            network.wifi = output("nmcli", &["-t", "radio", "wifi"]).map(|t| t.trim() == "enabled");
        } else {
            network.wifi = None;
        }
        Self {
            volume: output("wpctl", &["get-volume", SINK]).and_then(|text| volume(&text)),
            network,
            battery: battery(Path::new("/sys/class/power_supply")),
        }
    }
}

/// What there is to say about the computer.
pub fn facts() -> Vec<(&'static str, String)> {
    let read = |path: &str| std::fs::read_to_string(path).unwrap_or_default();
    let kernel = read("/proc/sys/kernel/osrelease");
    [
        ("System", value(&read("/etc/os-release"), "PRETTY_NAME")),
        ("Jądro", Some(format!("Linux {}", kernel.trim()))),
        ("Procesor", value(&read("/proc/cpuinfo"), "model name")),
        ("Pamięć", memory(&read("/proc/meminfo"))),
    ]
    .into_iter()
    .filter_map(|(name, text)| Some((name, text?)))
    .collect()
}

/// The first value with this name, in lines like `name = "value"` or `name: value`.
fn value(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (key, value) = line.split_once(['=', ':'])?;
        let value = value.trim().trim_matches('"');
        (key.trim() == name && !value.is_empty()).then(|| value.to_owned())
    })
}

/// `MemTotal:       16316412 kB`
fn memory(text: &str) -> Option<String> {
    let total = value(text, "MemTotal")?;
    let kilobytes: f64 = total.split_whitespace().next()?.parse().ok()?;
    let gigabytes = format!("{:.1} GB", kilobytes / 1024.0 / 1024.0);
    Some(gigabytes.replace('.', ","))
}

pub fn set_volume(percent: u8) {
    let percent = format!("{}%", percent.min(100));
    let _ = output("wpctl", &["set-volume", SINK, &percent]);
}

pub fn set_muted(muted: bool) {
    let _ = output("wpctl", &["set-mute", SINK, if muted { "1" } else { "0" }]);
}

pub fn set_wifi(on: bool) {
    let _ = output("nmcli", &["radio", "wifi", if on { "on" } else { "off" }]);
}

pub fn power(action: Power) {
    let verb = match action {
        Power::Suspend => "suspend",
        Power::Restart => "reboot",
        Power::Off => "poweroff",
    };
    if output("systemctl", &[verb]).is_none() {
        eprintln!("oneros-panel: systemctl {verb} did not succeed in time");
    }
}

/// `Volume: 0.45 [MUTED]`
fn volume(text: &str) -> Option<Volume> {
    let rest = text.trim().strip_prefix("Volume:")?.trim();
    let number: f32 = rest.split_whitespace().next()?.parse().ok()?;
    Some(Volume {
        percent: (number * 100.0).round().clamp(0.0, 100.0) as u8,
        muted: rest.contains("[MUTED]"),
    })
}

/// Looks only at real devices, not at bridges and tunnels.
fn network(directory: &Path) -> Network {
    let mut network = Network::default();
    for device in std::fs::read_dir(directory).into_iter().flatten().flatten() {
        let path = device.path();
        if !path.join("device").exists() {
            continue;
        }
        let state = std::fs::read_to_string(path.join("operstate"));
        network.connected |= state.is_ok_and(|state| state.trim() == "up");
        if path.join("wireless").exists() {
            network.wifi = Some(false);
        }
    }
    network
}

fn battery(directory: &Path) -> Option<u8> {
    let entries = std::fs::read_dir(directory).ok()?;
    entries.flatten().find_map(|supply| {
        let read = |name| std::fs::read_to_string(supply.path().join(name)).ok();
        // Mice and headphones have batteries too.
        let ours = read("type")?.trim() == "Battery"
            && read("scope").is_none_or(|scope| scope.trim() != "Device");
        ours.then(|| read("capacity")?.trim().parse().ok())?
    })
}

/// What a program prints. `None` if it is missing, fails or takes too long.
fn output(program: &str, arguments: &[&str]) -> Option<String> {
    let mut child = Command::new(program)
        .args(arguments)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let end = Instant::now() + PATIENCE;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(2)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let mut text = String::new();
    child
        .stdout
        .take()?
        .take(4096)
        .read_to_string(&mut text)
        .ok()?;
    status.success().then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn understands_the_volume() {
        let of = |percent, muted| Some(Volume { percent, muted });
        assert_eq!(volume("Volume: 0.45\n"), of(45, false));
        assert_eq!(volume("Volume: 1.30 [MUTED]\n"), of(100, true));
        assert_eq!(volume("Could not connect"), None);
    }

    #[test]
    fn describes_the_computer() {
        let text = "NAME=X\nPRETTY_NAME=\"Coś 1.0\"\n";
        assert_eq!(value(text, "PRETTY_NAME").as_deref(), Some("Coś 1.0"));
        assert_eq!(value("a : b c\na: d", "a").as_deref(), Some("b c"));
        assert_eq!(value(text, "NIC"), None);
        let memory = memory("MemTotal:       2097152 kB\nMemFree: 1 kB\n");
        assert_eq!(memory.as_deref(), Some("2,0 GB"));
    }

    #[test]
    fn slow_and_missing_programs_do_not_hold_the_shell_up() {
        let start = Instant::now();
        assert_eq!(output("sleep", &["5"]), None);
        assert!(start.elapsed() < Duration::from_secs(2));
        assert_eq!(output("/nie/ma", &[]), None);
        assert_eq!(output("false", &[]), None);
        assert_eq!(output("echo", &["a"]).as_deref(), Some("a\n"));
    }

    #[test]
    fn reads_devices() {
        let root = std::env::temp_dir().join(format!("oneros-system-{}", std::process::id()));
        for (path, text) in [
            ("net/lo/operstate", "up"),
            ("net/wlan0/operstate", "down\n"),
            ("net/wlan0/device/x", ""),
            ("net/wlan0/wireless/x", ""),
            ("power/mouse/type", "Battery\n"),
            ("power/mouse/scope", "Device\n"),
            ("power/mouse/capacity", "3\n"),
            ("power/BAT0/type", "Battery\n"),
            ("power/BAT0/capacity", "84\n"),
        ] {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let seen = (network(&root.join("net")), battery(&root.join("power")));
        std::fs::remove_dir_all(&root).unwrap();
        let expected = Network {
            connected: false,
            wifi: Some(false),
        };
        assert_eq!(seen, (expected, Some(84)));
        assert_eq!(battery(&root), None);
    }
}
