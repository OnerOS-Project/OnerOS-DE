//! Bluetooth through BlueZ: what there is, and pairing. The thread of
//! `devices.rs` does the talking.

use std::collections::HashMap;
use std::io::Read as _;

use oneros_draw::Icon;
use rustbus::MessageBuilder;
use rustbus::message_builder::{DynamicHeader, MarshalledMessage, MessageType};
use rustbus::wire::ObjectPath;
use rustbus::wire::unmarshal::traits::Variant;

use crate::post::line;
use crate::service::{Bus, Error};

pub const NAME: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const BATTERY: &str = "org.bluez.Battery1";
const MANAGER: &str = "org.bluez.AgentManager1";
const AGENT: &str = "org.bluez.Agent1";
const AGENT_PATH: &str = "/org/oneros/agent";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const MOST: usize = 40;

/// Something with Bluetooth.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Gadget {
    /// Stays the same as long as the panel runs.
    pub key: u32,
    path: String,
    pub name: String,
    /// The name of an icon, which says what it is.
    kind: String,
    pub paired: bool,
    pub connected: bool,
    /// Percent.
    pub battery: Option<u8>,
    /// We asked for something and wait.
    pub busy: bool,
}

impl Gadget {
    pub fn icon(&self) -> Icon {
        match self.kind.as_str() {
            kind if kind.starts_with("audio") => Icon::Headphones,
            "phone" => Icon::Phone,
            "input-keyboard" => Icon::Keyboard,
            "input-mouse" | "input-tablet" => Icon::Mouse,
            "computer" => Icon::Monitor,
            _ => Icon::Bluetooth,
        }
    }
}

/// What the user has to do while two devices get to know each other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Question {
    /// Both show this number.
    Same(String),
    /// Has to be typed on the other one.
    Type(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Blue {
    pub on: bool,
    pub searching: bool,
    pub gadgets: Vec<Gadget>,
    /// The device it is about, and what to do.
    pub question: Option<(String, Question)>,
    pub problem: Option<String>,
}

/// Devices are named by their key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Search(bool),
    Connect(u32),
    Disconnect(u32),
    Pair(u32),
    Forget(u32),
    /// Whether both show the same number.
    Answer(bool),
}

/// What an answer is for: the device by its path.
enum Asked {
    Connect(String),
    Disconnect(String),
    Pair(String),
}

#[derive(Default)]
pub struct Radio {
    pub blue: Blue,
    adapter: Option<String>,
    keys: HashMap<String, u32>,
    waiting: HashMap<u32, Asked>,
    /// The device that is being paired, and the question that waits.
    pairing: Option<String>,
    held: Option<DynamicHeader>,
    /// The unique name of BlueZ, the only one that may ask us.
    owner: Option<String>,
}

type Values<'buf, 'fds> = HashMap<&'buf str, Variant<'fds, 'buf>>;
type Objects<'buf, 'fds> = HashMap<ObjectPath<&'buf str>, HashMap<&'buf str, Values<'buf, 'fds>>>;

fn call(path: &str, interface: &str, member: &str) -> MarshalledMessage {
    let call = MessageBuilder::new().call(member).on(path);
    call.at(NAME).with_interface(interface).build()
}

fn flag(values: &Values<'_, '_>, name: &str) -> bool {
    values.get(name).and_then(|value| value.get().ok()) == Some(true)
}

fn text<'buf>(values: &Values<'buf, '_>, name: &str) -> Option<&'buf str> {
    values.get(name)?.get().ok()
}

/// Whether a change says more than how strong the signal is, which changes all
/// the time during a search.
pub fn matters(signal: &MarshalledMessage) -> bool {
    if signal.dynheader.member.as_deref() != Some("PropertiesChanged") {
        return true;
    }
    let boring = [
        "RSSI",
        "TxPower",
        "ManufacturerData",
        "ServiceData",
        "AdvertisingFlags",
    ];
    let changes = signal.body.parser().get2::<&str, Values<'_, '_>>();
    changes.is_ok_and(|(_, values)| values.keys().any(|name| !boring.contains(name)))
}

fn number() -> Option<String> {
    let mut bytes = [0; 4];
    let mut source = std::fs::File::open("/dev/urandom").ok()?;
    source.read_exact(&mut bytes).ok()?;
    Some(format!("{:06}", u32::from_ne_bytes(bytes) % 1_000_000))
}

impl Radio {
    /// Whether there is one that BlueZ can use.
    pub fn is_there(&self) -> bool {
        self.adapter.is_some()
    }

    /// Look again at all there is.
    pub fn read(&mut self, bus: &mut Bus) -> Result<(), Error> {
        let mut question = MessageBuilder::new()
            .call("GetNameOwner")
            .on("/org/freedesktop/DBus")
            .at("org.freedesktop.DBus")
            .with_interface("org.freedesktop.DBus")
            .build();
        question.body.push_param(NAME)?;
        let owner = bus.ask(&mut question)?;
        self.owner = owner.and_then(|owner| owner.body.parser().get().ok());
        let mut question = call(
            "/",
            "org.freedesktop.DBus.ObjectManager",
            "GetManagedObjects",
        );
        let answer = if self.owner.is_some() {
            bus.ask(&mut question)?
        } else {
            None
        };
        let objects = answer.as_ref().map(|answer| answer.body.parser().get());
        match objects {
            Some(Ok(objects)) => self.understand(&objects),
            _ => {
                self.adapter = None;
                self.blue = Blue::default();
            }
        }
        Ok(())
    }

    fn understand(&mut self, objects: &Objects<'_, '_>) {
        // The first of several, always the same one.
        let mut adapters: Vec<_> = objects
            .iter()
            .filter_map(|(path, all)| Some((path.as_ref(), all.get(ADAPTER)?)))
            .collect();
        adapters.sort_by_key(|(path, _)| *path);
        let first = adapters.first();
        self.adapter = first.map(|(path, _)| (*path).to_owned());
        self.blue.on = first.is_some_and(|(_, values)| flag(values, "Powered"));
        self.blue.searching = first.is_some_and(|(_, values)| flag(values, "Discovering"));
        let mut gadgets = Vec::new();
        for (path, all) in objects {
            let path = path.as_ref();
            let Some(values) = all.get(DEVICE) else {
                continue;
            };
            let ours = self.adapter.as_ref().is_some_and(|a| path.starts_with(a));
            let paired = flag(values, "Paired");
            // Without a name nobody knows what it is.
            let name = text(values, "Alias").filter(|_| paired);
            let Some(name) = text(values, "Name").or(name).filter(|_| ours) else {
                continue;
            };
            let next = self.keys.len() as u32 + 1;
            let key = *self.keys.entry(path.to_owned()).or_insert(next);
            let battery = all
                .get(BATTERY)
                .and_then(|b| b.get("Percentage")?.get().ok());
            gadgets.push(Gadget {
                key,
                path: path.to_owned(),
                name: line(name, 60),
                kind: text(values, "Icon").unwrap_or_default().to_owned(),
                paired,
                connected: flag(values, "Connected"),
                battery,
                busy: false,
            });
        }
        let order = |g: &Gadget| (!g.connected, !g.paired, g.name.to_lowercase(), g.key);
        gadgets.sort_by_key(order);
        gadgets.truncate(MOST);
        self.blue.gadgets = gadgets;
        self.mark_busy();
    }

    fn mark_busy(&mut self) {
        let busy: Vec<&String> = self
            .waiting
            .values()
            .map(|asked| match asked {
                Asked::Connect(path) | Asked::Disconnect(path) | Asked::Pair(path) => path,
            })
            .collect();
        for gadget in &mut self.blue.gadgets {
            gadget.busy = busy.contains(&&gadget.path);
        }
    }

    fn name(&self, path: &str) -> String {
        let mut gadgets = self.blue.gadgets.iter();
        let found = gadgets.find(|gadget| gadget.path == path);
        found.map_or_else(|| "urządzenie".to_owned(), |gadget| gadget.name.clone())
    }

    pub fn set_power(&mut self, bus: &mut Bus, on: bool) -> Result<bool, Error> {
        let Some(adapter) = &self.adapter else {
            return Ok(false);
        };
        self.set(bus, &adapter.clone(), (ADAPTER, "Powered"), on)
    }

    fn set(&self, bus: &mut Bus, path: &str, what: (&str, &str), on: bool) -> Result<bool, Error> {
        let mut message = call(path, PROPERTIES, "Set");
        message.body.push_param2(what.0, what.1)?;
        message.body.push_variant(on)?;
        Ok(bus.ask(&mut message)?.is_some())
    }

    fn ask(&mut self, bus: &mut Bus, member: &str, asked: Asked) -> Result<(), Error> {
        let (Asked::Connect(path) | Asked::Disconnect(path) | Asked::Pair(path)) = &asked;
        let serial = bus.send(&mut call(path, DEVICE, member))?;
        self.waiting.insert(serial, asked);
        self.mark_busy();
        Ok(())
    }

    pub fn obey(&mut self, bus: &mut Bus, order: Order) -> Result<(), Error> {
        let Some(adapter) = self.adapter.clone() else {
            return Ok(());
        };
        let path = |key: u32| {
            let mut gadgets = self.blue.gadgets.iter();
            gadgets.find(|g| g.key == key).map(|g| g.path.clone())
        };
        if !matches!(order, Order::Answer(_)) {
            self.blue.problem = None;
        }
        match order {
            Order::Search(on) => {
                if on != self.blue.searching {
                    let member = if on {
                        "StartDiscovery"
                    } else {
                        "StopDiscovery"
                    };
                    let done = bus.ask(&mut call(&adapter, ADAPTER, member))?.is_some();
                    // Another program may still be searching.
                    self.blue.searching = on && done;
                    if on && !done {
                        self.blue.problem = Some("Nie udało się rozpocząć szukania".to_owned());
                    }
                }
            }
            Order::Connect(key) => {
                if let Some(path) = path(key) {
                    self.ask(bus, "Connect", Asked::Connect(path))?;
                }
            }
            Order::Disconnect(key) => {
                if let Some(path) = path(key) {
                    self.ask(bus, "Disconnect", Asked::Disconnect(path))?;
                }
            }
            Order::Pair(key) => {
                if let Some(path) = path(key).filter(|_| self.pairing.is_none()) {
                    // A search disturbs what follows.
                    if self.blue.searching {
                        bus.ask(&mut call(&adapter, ADAPTER, "StopDiscovery"))?;
                    }
                    // Only for what we start ourselves; for others there may be
                    // another program.
                    let mut register = call("/org/bluez", MANAGER, "RegisterAgent");
                    register.body.push_param(ObjectPath::new(AGENT_PATH)?)?;
                    register.body.push_param("DisplayYesNo")?;
                    bus.ask(&mut register)?;
                    self.pairing = Some(path.clone());
                    self.ask(bus, "Pair", Asked::Pair(path))?;
                }
            }
            Order::Forget(key) => {
                if let Some(path) = path(key) {
                    let mut message = call(&adapter, ADAPTER, "RemoveDevice");
                    message.body.push_param(ObjectPath::new(path.as_str())?)?;
                    if bus.ask(&mut message)?.is_none() {
                        self.blue.problem = Some("Nie udało się usunąć urządzenia".to_owned());
                    }
                }
            }
            Order::Answer(yes) => {
                self.blue.question = None;
                if let Some(header) = self.held.take() {
                    if yes {
                        bus.send(&mut header.make_response())?;
                    } else {
                        bus.refuse(&header, "AuthFailed")?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Returns whether something came.
    pub fn take_answers(&mut self, bus: &mut Bus) -> Result<bool, Error> {
        let serials: Vec<u32> = self.waiting.keys().copied().collect();
        let mut some = false;
        for serial in serials {
            let Some(answer) = bus.conn.try_get_response(serial) else {
                continue;
            };
            let Some(asked) = self.waiting.remove(&serial) else {
                continue;
            };
            some = true;
            let fine = answer.typ == MessageType::Reply;
            match asked {
                Asked::Connect(path) if !fine => {
                    let name = self.name(&path);
                    self.blue.problem = Some(format!("Nie udało się połączyć: {name}"));
                }
                Asked::Pair(path) => {
                    (self.pairing, self.held, self.blue.question) = (None, None, None);
                    let mut leave = call("/org/bluez", MANAGER, "UnregisterAgent");
                    leave.body.push_param(ObjectPath::new(AGENT_PATH)?)?;
                    bus.send_only(&mut leave)?;
                    if fine {
                        // From now on it may connect by itself.
                        self.set(bus, &path, (DEVICE, "Trusted"), true)?;
                        self.ask(bus, "Connect", Asked::Connect(path))?;
                    } else {
                        let name = self.name(&path);
                        self.blue.problem = Some(format!("Nie udało się sparować: {name}"));
                    }
                }
                Asked::Connect(_) | Asked::Disconnect(_) => {}
            }
        }
        if some {
            self.mark_busy();
        }
        Ok(some)
    }

    /// BlueZ asks something while a device is being paired.
    pub fn called(&mut self, bus: &mut Bus, message: &MarshalledMessage) -> Result<(), Error> {
        let header = &message.dynheader;
        let known = header.sender.is_some() && header.sender == self.owner;
        if !known || header.interface.as_deref() != Some(AGENT) {
            return bus.refuse(header, "UnknownMethod");
        }
        let mut parser = message.body.parser();
        let member = header.member.as_deref().unwrap_or_default();
        if matches!(member, "Release" | "Cancel") {
            (self.held, self.blue.question) = (None, None);
            bus.send(&mut header.make_response())?;
            return Ok(());
        }
        let device = parser.get::<ObjectPath<&str>>().ok();
        let device = device.map(|path| path.as_ref().to_owned());
        // Nobody else can pair with this computer through us.
        let Some(device) = device.filter(|device| self.pairing.as_ref() == Some(device)) else {
            return bus.refuse(header, "AccessDenied");
        };
        let name = self.name(&device);
        let mut answer = header.make_response();
        match member {
            "RequestConfirmation" => {
                let Ok(number) = parser.get::<u32>() else {
                    return bus.refuse(header, "InvalidArgs");
                };
                let same = Question::Same(format!("{number:06}"));
                self.blue.question = Some((name, same));
                self.held = Some(header.clone());
                return Ok(());
            }
            "DisplayPasskey" => {
                if let Ok(number) = parser.get::<u32>() {
                    self.blue.question = Some((name, Question::Type(format!("{number:06}"))));
                }
            }
            "DisplayPinCode" => {
                if let Ok(code) = parser.get::<&str>() {
                    self.blue.question = Some((name, Question::Type(line(code, 16))));
                }
            }
            // Old ones without keys all have the same number.
            "RequestPinCode" => {
                let mut gadgets = self.blue.gadgets.iter();
                let types = |g: &Gadget| {
                    g.path == device && !g.kind.starts_with("audio") && g.kind != "input-mouse"
                };
                let code = if gadgets.any(types) { number() } else { None };
                if let Some(code) = &code {
                    self.blue.question = Some((name, Question::Type(code.clone())));
                }
                answer.body.push_param(code.as_deref().unwrap_or("0000"))?;
            }
            "RequestAuthorization" | "AuthorizeService" => {}
            _ => return bus.refuse(header, "NotSupported"),
        }
        bus.send(&mut answer)?;
        Ok(())
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::tray::tests::Any;

    pub fn sample() -> Blue {
        let gadget = |key, name: &str, kind: &str, paired, connected| Gadget {
            key,
            path: format!("/org/bluez/hci0/dev_{key}"),
            name: name.to_owned(),
            kind: kind.to_owned(),
            paired,
            connected,
            battery: connected.then_some(80),
            busy: false,
        };
        Blue {
            on: true,
            gadgets: vec![
                gadget(1, "Słuchawki", "audio-headset", true, true),
                gadget(2, "Mysz", "input-mouse", true, false),
                gadget(3, "Telefon", "phone", false, false),
            ],
            ..Blue::default()
        }
    }

    #[test]
    fn devices_are_read_and_sorted() {
        type Entry = (&'static str, Any);
        let device = |name: Option<&'static str>, paired: bool, connected: bool| {
            let mut all: Vec<Entry> = vec![
                ("Alias", Any::Text("AA-BB")),
                ("Paired", Any::Flag(paired)),
                ("Connected", Any::Flag(connected)),
            ];
            all.extend(name.map(|name| ("Name", Any::Text(name))));
            HashMap::from([(DEVICE, all.into_iter().collect::<HashMap<_, _>>())])
        };
        let adapter = HashMap::from([("Powered", Any::Flag(true))]);
        let adapter = HashMap::from([(ADAPTER, adapter)]);
        let path = |path: &'static str| ObjectPath::new(path).unwrap();
        let mut message = MessageBuilder::new().call("X").on("/").build();
        let objects = HashMap::from([
            (path("/org/bluez/hci0"), adapter),
            (
                path("/org/bluez/hci0/a"),
                device(Some("Zegarek"), true, false),
            ),
            (
                path("/org/bluez/hci0/b"),
                device(Some("Radio"), false, false),
            ),
            (path("/org/bluez/hci0/c"), device(None, false, false)),
            (path("/org/bluez/hci0/d"), device(None, true, true)),
            (path("/org/bluez/hci1/e"), device(Some("Obce"), true, true)),
        ]);
        message.body.push_param(&objects).unwrap();
        let mut radio = Radio::default();
        for _ in 0..2 {
            radio.understand(&message.body.parser().get().unwrap());
            let names: Vec<&str> = radio.blue.gadgets.iter().map(|g| g.name.as_str()).collect();
            assert_eq!(names, ["AA-BB", "Zegarek", "Radio"]);
        }
        assert!(radio.blue.on && radio.is_there());
        assert_eq!(radio.keys.len(), 3, "each keeps its number");
    }

    #[test]
    fn a_changing_signal_is_ignored() {
        let changed = |name: &'static str| {
            let mut signal = MessageBuilder::new()
                .signal(PROPERTIES, "PropertiesChanged", "/org/bluez/hci0/a")
                .build();
            let values = HashMap::from([(name, Any::Number(1))]);
            signal.body.push_param2(DEVICE, &values).unwrap();
            matters(&signal)
        };
        assert!(changed("Connected"));
        assert!(!changed("RSSI"));
    }

    #[test]
    fn numbers_have_six_digits() {
        let number = number().unwrap();
        assert!(number.len() == 6 && number.bytes().all(|b| b.is_ascii_digit()));
    }
}
