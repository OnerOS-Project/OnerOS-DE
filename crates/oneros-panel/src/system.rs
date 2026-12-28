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
/// The name NetworkManager gives to a connection for others.
const HOTSPOT: &str = "Hotspot";
const BACKLIGHT: &str = "/sys/class/backlight";
/// The property of power-profiles-daemon with the profile in use.
const PROFILE: [&str; 4] = [
    "net.hadess.PowerProfiles",
    "/net/hadess/PowerProfiles",
    "net.hadess.PowerProfiles",
    "ActiveProfile",
];
const SAVER: &str = "power-saver";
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
    /// Of the built-in screen, 1 to 100.
    pub brightness: Option<u8>,
    pub bluetooth: Option<bool>,
    /// Whether every radio is off.
    pub airplane: Option<bool>,
    /// Whether the computer saves energy.
    pub saver: Option<bool>,
    /// Whether others can use our connection.
    pub hotspot: Option<bool>,
}

/// What the action center can switch on and off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    Wifi,
    Bluetooth,
    Airplane,
    NightLight,
    Saver,
    Cast,
    Rotation,
    Hotspot,
    Quiet,
}

impl State {
    pub fn read(nested: bool) -> Self {
        let get_volume = || output("wpctl", &["get-volume", SINK]).and_then(|text| volume(&text));
        let mut state = Self {
            network: network(Path::new("/sys/class/net")),
            battery: battery(Path::new("/sys/class/power_supply")),
            ..Self::default()
        };
        if nested {
            state.volume = get_volume();
            state.network.wifi = None;
            return state;
        }
        (state.bluetooth, state.airplane) = radios(Path::new("/sys/class/rfkill"));
        state.brightness = backlight(Path::new(BACKLIGHT)).map(|light| light.percent);
        let has_wifi = state.network.wifi.is_some();
        // Side by side, because each of them takes a moment.
        std::thread::scope(|scope| {
            let sound = scope.spawn(get_volume);
            let wifi = scope.spawn(|| {
                let text = output("nmcli", &["-t", "radio", "wifi"]).filter(|_| has_wifi)?;
                Some(text.trim() == "enabled")
            });
            let hotspot = scope.spawn(|| {
                let active = ["-t", "-f", "NAME", "connection", "show", "--active"];
                let text = output("nmcli", &active).filter(|_| has_wifi)?;
                Some(text.lines().any(|name| name == HOTSPOT))
            });
            let saver = scope.spawn(|| {
                let text = output("busctl", &[&["get-property"], &PROFILE[..]].concat())?;
                Some(text.contains(SAVER))
            });
            state.volume = sound.join().ok().flatten();
            state.network.wifi = wifi.join().ok().flatten();
            state.hotspot = hotspot.join().ok().flatten();
            state.saver = saver.join().ok().flatten();
        });
        state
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

pub fn set_brightness(percent: u8) {
    if let Some(light) = backlight(Path::new(BACKLIGHT)) {
        // Never completely dark.
        let value = (light.most * u32::from(percent.clamp(1, 100)) / 100).max(1);
        // The login manager may change it; the file belongs to root.
        let words = [
            "call",
            "org.freedesktop.login1",
            "/org/freedesktop/login1/session/auto",
            "org.freedesktop.login1.Session",
            "SetBrightness",
            "ssu",
            "backlight",
            &light.name,
            &value.to_string(),
        ];
        aside("busctl", &words);
    }
}

/// Switch something that belongs to the computer. The others belong to the shell.
pub fn switch(toggle: Toggle, on: bool) {
    let radio = if on { "unblock" } else { "block" };
    match toggle {
        Toggle::Wifi => set_wifi(on),
        Toggle::Bluetooth => aside("rfkill", &[radio, "bluetooth"]),
        Toggle::Airplane => aside("rfkill", &[if on { "block" } else { "unblock" }, "all"]),
        Toggle::Saver => {
            let profile = if on { SAVER } else { "balanced" };
            let words = [&["set-property"], &PROFILE[..], &["s", profile]].concat();
            aside("busctl", &words);
        }
        Toggle::Hotspot if on => aside("nmcli", &["device", "wifi", "hotspot"]),
        Toggle::Hotspot => aside("nmcli", &["connection", "down", HOTSPOT]),
        Toggle::NightLight | Toggle::Cast | Toggle::Rotation | Toggle::Quiet => {}
    }
}

/// Run a program that may take long without waiting for it.
fn aside(program: &'static str, arguments: &[&str]) {
    let mut command = Command::new(program);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    std::thread::spawn(move || match command.status() {
        Ok(status) if status.success() => {}
        Ok(status) => eprintln!("oneros-panel: {program}: {status}"),
        Err(error) => eprintln!("oneros-panel: {program}: {error}"),
    });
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

/// Whether Bluetooth is on, and whether all radios are off. `None` without any.
fn radios(directory: &Path) -> (Option<bool>, Option<bool>) {
    let (mut bluetooth, mut airplane) = (None, None);
    for radio in std::fs::read_dir(directory).into_iter().flatten().flatten() {
        let read = |name| std::fs::read_to_string(radio.path().join(name)).unwrap_or_default();
        let on = read("soft").trim() == "0" && read("hard").trim() != "1";
        airplane = Some(airplane.unwrap_or(true) && !on);
        if read("type").trim() == "bluetooth" {
            bluetooth = Some(bluetooth.unwrap_or(false) || on);
        }
    }
    (bluetooth, airplane)
}

struct Backlight {
    name: String,
    percent: u8,
    most: u32,
}

fn backlight(directory: &Path) -> Option<Backlight> {
    let light = std::fs::read_dir(directory).ok()?.flatten().next()?;
    let read = |name| -> Option<u32> {
        let text = std::fs::read_to_string(light.path().join(name)).ok()?;
        text.trim().parse().ok()
    };
    let most = read("max_brightness").filter(|most| *most > 0)?;
    let share = u64::from(read("brightness")?) * 100 / u64::from(most);
    Some(Backlight {
        name: light.file_name().into_string().ok()?,
        percent: share.clamp(1, 100) as u8,
        most,
    })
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
            ("radio/0/type", "wlan\n"),
            ("radio/0/soft", "1\n"),
            ("radio/1/type", "bluetooth\n"),
            ("radio/1/soft", "0\n"),
            ("light/panel/brightness", "30\n"),
            ("light/panel/max_brightness", "120\n"),
            ("power/BAT0/type", "Battery\n"),
            ("power/BAT0/capacity", "84\n"),
        ] {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let seen = (network(&root.join("net")), battery(&root.join("power")));
        assert_eq!(radios(&root.join("radio")), (Some(true), Some(false)));
        std::fs::write(root.join("radio/1/soft"), "1\n").unwrap();
        assert_eq!(radios(&root.join("radio")), (Some(false), Some(true)));
        let light = backlight(&root.join("light")).unwrap();
        assert_eq!((light.name.as_str(), light.percent), ("panel", 25));
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(radios(&root), (None, None));
        let expected = Network {
            connected: false,
            wifi: Some(false),
        };
        assert_eq!(seen, (expected, Some(84)));
        assert_eq!(battery(&root), None);
    }
}
