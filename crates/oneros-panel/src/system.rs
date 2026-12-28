//! State of the computer for the quick actions, and changing it. The thread of
//! `devices.rs` does both.
//!
//! Everything is optional: what is not there is not offered.

use std::collections::HashMap;
use std::io::Read as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use rustbus::MessageBuilder;
use rustbus::message_builder::MarshalledMessage;
use rustbus::wire::unmarshal::traits::Variant;

use crate::service::{Bus, Error};

/// The name NetworkManager gives to a connection for others.
const HOTSPOT: &str = "Hotspot";
/// The property of power-profiles-daemon with the profile in use.
const PROFILE: [&str; 4] = [
    "net.hadess.PowerProfiles",
    "/net/hadess/PowerProfiles",
    "net.hadess.PowerProfiles",
    "ActiveProfile",
];
const SAVER: &str = "power-saver";
/// Longer than any of these programs needs.
const PATIENCE: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Volume {
    /// Ours end at 100, other programs can go further.
    pub percent: u8,
    pub muted: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Network {
    pub connected: bool,
    /// The connection in use goes through the air.
    pub wireless: bool,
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
    pub charging: bool,
    /// Of the built-in screen, 1 to 100.
    pub brightness: Option<u8>,
    /// Of the light below the keys, 0 to 100.
    pub keys: Option<u8>,
    /// Least change of these two that can be seen, in percent.
    pub steps: (u8, u8),
    /// These only show what they would look like, see [`crate::quick::Reach`].
    pub sample_volume: bool,
    pub sample_light: bool,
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
    /// Read what the kernel tells in files. The rest is asked elsewhere, and the
    /// volume comes from the sound server.
    pub fn read_files(&mut self, guest: bool) {
        self.network = network(Path::new("/sys/class/net"));
        let power = Path::new("/sys/class/power_supply");
        self.battery = oneros_core::battery::percent(power);
        self.charging = oneros_core::battery::is_charging(power);
        if guest {
            self.network.wifi = None;
            return;
        }
        (self.bluetooth, self.airplane) = radios(Path::new("/sys/class/rfkill"));
        self.read_files_of_light();
    }

    pub fn read_files_of_light(&mut self) {
        let find = |light: Light| light.find(Path::new("/sys/class"));
        let (screen, keys) = (find(Light::Screen), find(Light::Keys));
        let step = |lamp: &Option<Lamp>| lamp.as_ref().map_or(1, Lamp::step);
        self.steps = (step(&screen), step(&keys));
        self.brightness = screen.map(|lamp| lamp.percent.max(1));
        self.keys = keys.map(|lamp| lamp.percent);
    }
}

impl Network {
    /// Take over what NetworkManager says about itself.
    pub fn understand(&mut self, answer: &MarshalledMessage, has_radio: bool) {
        type Values<'buf, 'fds> = HashMap<&'buf str, Variant<'fds, 'buf>>;
        let Ok(values) = answer.body.parser().get::<Values<'_, '_>>() else {
            return;
        };
        let flag = |name| values.get(name).and_then(|v| v.get::<bool>().ok());
        let state = values.get("State").and_then(|v| v.get::<u32>().ok());
        // From "connected to this network" to "to the whole Internet".
        self.connected = state.map_or(self.connected, |state| state >= 50);
        let kind = values.get("PrimaryConnectionType");
        let kind = kind.and_then(|v| v.get::<&str>().ok());
        self.wireless = kind == Some("802-11-wireless");
        self.wifi = flag("WirelessEnabled").filter(|_| has_radio);
    }
}

pub fn hotspot() -> Option<bool> {
    let active = ["-t", "-f", "NAME", "connection", "show", "--active"];
    let text = output("nmcli", &active)?;
    Some(text.lines().any(|name| name == HOTSPOT))
}

/// Whether the computer saves energy.
pub fn saver() -> Option<bool> {
    let text = output("busctl", &[&["get-property"], &PROFILE[..]].concat())?;
    Some(text.contains(SAVER))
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

fn at_once(program: &str, arguments: &[&str]) {
    if output(program, arguments).is_none() {
        oneros_core::note!("oneros-panel: {program} did not succeed in time");
    }
}

/// Lights whose brightness can be changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    Screen,
    /// Below the keys.
    Keys,
}

struct Lamp {
    name: String,
    percent: u8,
    most: u32,
}

impl Light {
    fn class(self) -> &'static str {
        match self {
            Self::Screen => "backlight",
            Self::Keys => "leds",
        }
    }

    /// `classes` is `/sys/class`.
    fn find(self, classes: &Path) -> Option<Lamp> {
        let mut lamps: Vec<_> = std::fs::read_dir(classes.join(self.class()))
            .ok()?
            .flatten()
            .filter_map(|lamp| {
                let name = lamp.file_name().into_string().ok()?;
                let ours = self == Self::Screen || name.contains("kbd_backlight");
                let read = |file| std::fs::read_to_string(lamp.path().join(file)).ok();
                // Of several for one screen, this is the order the kernel advises.
                let kinds = ["firmware", "platform", "raw"];
                let kind = read("type").unwrap_or_default();
                let place = kinds.iter().position(|k| *k == kind.trim());
                ours.then(|| (place.unwrap_or(kinds.len()), name, lamp.path()))
            })
            .collect();
        lamps.sort();
        lamps.into_iter().find_map(|(_, name, path)| {
            let read = |file| -> Option<u32> {
                std::fs::read_to_string(path.join(file))
                    .ok()?
                    .trim()
                    .parse()
                    .ok()
            };
            let most = read("max_brightness").filter(|most| *most > 0)?;
            let now = u64::from(read("brightness")?);
            let share = (now * 100 + u64::from(most) / 2) / u64::from(most);
            Some(Lamp {
                name,
                percent: share.min(100) as u8,
                most,
            })
        })
    }
}

impl Lamp {
    fn step(&self) -> u8 {
        100_u32.div_ceil(self.most).min(100) as u8
    }

    fn value(&self, light: Light, percent: u8) -> u32 {
        let percent = u64::from(percent.min(100));
        let value = ((u64::from(self.most) * percent + 50) / 100) as u32;
        // The screen never gets completely dark.
        value.max(u32::from(light == Light::Screen))
    }
}

/// The login manager may change lights; their files belong to root.
pub fn set_light(bus: Option<&mut Bus>, light: Light, percent: u8) -> Result<(), Error> {
    let (Some(bus), Some(lamp)) = (bus, light.find(Path::new("/sys/class"))) else {
        return Ok(());
    };
    let mut message = MessageBuilder::new()
        .call("SetBrightness")
        .on("/org/freedesktop/login1/session/auto")
        .at("org.freedesktop.login1")
        .with_interface("org.freedesktop.login1.Session")
        .build();
    let value = lamp.value(light, percent);
    message
        .body
        .push_param3(light.class(), lamp.name.as_str(), value)?;
    match bus.ask(&mut message)? {
        Some(_) => Ok(()),
        None => Err("the login manager does not change the brightness".into()),
    }
}

/// Switch something that belongs to the computer. The others belong to the shell.
pub fn switch(toggle: Toggle, on: bool) {
    let radio = if on { "unblock" } else { "block" };
    match toggle {
        Toggle::Wifi => at_once("nmcli", &["radio", "wifi", if on { "on" } else { "off" }]),
        Toggle::Bluetooth => at_once("rfkill", &[radio, "bluetooth"]),
        Toggle::Airplane => {
            let all = if on { "block" } else { "unblock" };
            at_once("rfkill", &[all, "all"]);
        }
        Toggle::Saver => {
            let profile = if on { SAVER } else { "balanced" };
            let words = [&["set-property"], &PROFILE[..], &["s", profile]].concat();
            at_once("busctl", &words);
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
        Ok(status) => oneros_core::note!("oneros-panel: {program}: {status}"),
        Err(error) => oneros_core::note!("oneros-panel: {program}: {error}"),
    });
}

pub fn power(action: Power) {
    let verb = match action {
        Power::Suspend => "suspend",
        Power::Restart => "reboot",
        Power::Off => "poweroff",
    };
    if output("systemctl", &[verb]).is_none() {
        oneros_core::note!("oneros-panel: systemctl {verb} did not succeed in time");
    }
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
        let up = state.is_ok_and(|state| state.trim() == "up");
        let radio = path.join("wireless").exists();
        network.connected |= up;
        network.wireless |= up && radio;
        if radio {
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
    fn asks_network_manager() {
        use crate::tray::tests::Any;
        let values = HashMap::from([
            ("State", Any::Long(70)),
            ("WirelessEnabled", Any::Flag(true)),
            ("PrimaryConnectionType", Any::Text("802-3-ethernet")),
        ]);
        let mut message = MessageBuilder::new().call("X").on("/").build();
        message.body.push_param(&values).unwrap();
        let mut network = Network::default();
        network.understand(&message, true);
        assert!(network.connected && !network.wireless);
        assert_eq!(network.wifi, Some(true));
        network.understand(&message, false);
        assert_eq!(network.wifi, None);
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
            ("backlight/panel/type", "raw\n"),
            ("backlight/panel/brightness", "3\n"),
            ("backlight/panel/max_brightness", "10\n"),
            ("backlight/video/type", "firmware\n"),
            ("backlight/video/brightness", "30\n"),
            ("backlight/video/max_brightness", "120\n"),
            ("leds/capslock/brightness", "1\n"),
            ("leds/capslock/max_brightness", "1\n"),
            ("leds/tp::kbd_backlight/brightness", "1\n"),
            ("leds/tp::kbd_backlight/max_brightness", "2\n"),
            ("power/BAT0/type", "Battery\n"),
            ("power/BAT0/capacity", "84\n"),
        ] {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let seen = (
            network(&root.join("net")),
            oneros_core::battery::percent(&root.join("power")),
        );
        assert_eq!(radios(&root.join("radio")), (Some(true), Some(false)));
        std::fs::write(root.join("radio/1/soft"), "1\n").unwrap();
        assert_eq!(radios(&root.join("radio")), (Some(false), Some(true)));
        let light = Light::Screen.find(&root).unwrap();
        assert_eq!((light.name.as_str(), light.percent), ("video", 25));
        let values = [0, 50, 100].map(|percent| light.value(Light::Screen, percent));
        assert_eq!(values, [1, 60, 120]);
        let light = Light::Keys.find(&root).unwrap();
        assert_eq!(
            (light.name.as_str(), light.percent),
            ("tp::kbd_backlight", 50)
        );
        assert_eq!((light.value(Light::Keys, 0), light.step()), (0, 50));
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(radios(&root), (None, None));
        let expected = Network {
            connected: false,
            wireless: false,
            wifi: Some(false),
        };
        assert_eq!(seen, (expected, Some(84)));
        assert_eq!(oneros_core::battery::percent(&root), None);
    }
}
