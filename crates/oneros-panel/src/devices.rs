//! Watches network, battery, brightness and Bluetooth, and changes them, on a
//! thread of its own: the shell never waits for a program or a service.
//!
//! Services tell over the D-Bus of the computer that something changed; only then
//! it is read again. In a session that runs in a window the computer belongs to
//! the desktop around it: there only files are read, and nothing is changed.

use std::time::{Duration, Instant};

use rustbus::message_builder::MarshalledMessage;
use rustbus::{MessageBuilder, standard_messages};

use crate::bluetooth::{self, Blue, Order, Radio};
use crate::service::{Bus, End, Error, Line};
use crate::system::{self, State, Toggle};

/// Changes often come together.
const PAUSE: Duration = Duration::from_millis(200);
/// A search for devices takes energy, and disturbs what is connected.
const SEARCH: Duration = Duration::from_secs(60);

const NETWORK: &str = "org.freedesktop.NetworkManager";
const NETWORK_PATH: &str = "/org/freedesktop/NetworkManager";
const POWER_PATH: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
const PROFILES_PATH: &str = "/net/hadess/PowerProfiles";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    /// Read everything again: someone looks.
    Look,
    /// Read what costs nothing. Comes once a minute.
    Glance,
    Switch(Toggle, bool),
    /// Percent, of the screen and of the keys.
    Light(u8),
    Keys(u8),
    Blue(Order),
}

#[derive(Debug)]
pub enum News {
    State(Box<State>),
    /// `None` without BlueZ or a radio.
    Blue(Option<Blue>),
}

pub type Devices = Line<Word, News>;

pub fn listen(guest: bool) -> std::io::Result<Devices> {
    Line::start("devices", "devices", move |end| work(end, guest))
}

/// What to read again.
#[derive(Clone, Copy, Default)]
struct Due {
    network: bool,
    saver: bool,
    blue: bool,
    at: Option<Instant>,
}

impl Due {
    fn all() -> Self {
        Self {
            network: true,
            saver: true,
            blue: true,
            at: Some(Instant::now()),
        }
    }
}

struct Watch {
    guest: bool,
    bus: Option<Bus>,
    state: State,
    radio: Radio,
    due: Due,
    /// When to end the search for devices.
    search: Option<Instant>,
    /// Tell the state even if it is the same: the shell shows what it asked for.
    again: bool,
}

fn open(guest: bool) -> Option<Bus> {
    if guest {
        return None;
    }
    let bus = Bus::open_system().and_then(|mut bus| {
        let changed = "interface='org.freedesktop.DBus.Properties',member='PropertiesChanged'";
        for rule in [
            format!("type='signal',sender='{NETWORK}',path='{NETWORK_PATH}',{changed}"),
            format!("type='signal',path='{POWER_PATH}',{changed}"),
            format!("type='signal',path='{PROFILES_PATH}',{changed}"),
            format!("type='signal',sender='{}'", bluetooth::NAME),
            "type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',\
             arg0='org.bluez'"
                .to_owned(),
            format!(
                "type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',\
                 arg0='{NETWORK}'"
            ),
        ] {
            bus.send_only(&mut standard_messages::add_match(&rule))?;
        }
        Ok(bus)
    });
    match bus {
        Ok(bus) => Some(bus),
        Err(error) => {
            oneros_core::note!("oneros-panel: devices: {error}");
            None
        }
    }
}

fn work(end: &End<Word, News>, guest: bool) -> Result<(), Error> {
    let mut watch = Watch {
        guest,
        bus: open(guest),
        state: State::default(),
        radio: Radio::default(),
        due: Due::all(),
        search: None,
        again: false,
    };
    let (mut state, mut blue) = (None, None);
    loop {
        if let Err(error) = watch.listen() {
            // Files can still be read.
            oneros_core::note!("oneros-panel: devices: {error}");
            watch.bus = None;
            watch.radio = Radio::default();
            watch.due = Due::all();
            continue;
        }
        let again = watch.due.at.is_none() && std::mem::take(&mut watch.again);
        if again || state.as_ref() != Some(&watch.state) {
            state = Some(watch.state.clone());
            if !end.tell(News::State(Box::new(watch.state.clone()))) {
                return Ok(());
            }
        }
        let now = watch.radio.is_there().then(|| watch.radio.blue.clone());
        if blue.as_ref() != Some(&now) {
            blue = Some(now.clone());
            if !end.tell(News::Blue(now)) {
                return Ok(());
            }
        }
        let next = [watch.due.at, watch.search].into_iter().flatten().min();
        let rest = next.map(|at| at.saturating_duration_since(Instant::now()));
        let told = match &watch.bus {
            Some(bus) => bus.wait(end, rest)?,
            None => end.wait(None, rest)?,
        };
        if told {
            let Some(words) = end.orders() else {
                return Ok(());
            };
            for word in latest(words) {
                if let Err(error) = watch.obey(word) {
                    oneros_core::note!("oneros-panel: devices: {error}");
                }
            }
        }
    }
}

/// Of several changes of the same light in a row only the last one matters.
fn latest(words: Vec<Word>) -> Vec<Word> {
    let mut list: Vec<Word> = Vec::new();
    for word in words {
        let same = |last: &Word| {
            matches!(
                (last, &word),
                (Word::Light(_), Word::Light(_)) | (Word::Keys(_), Word::Keys(_))
            )
        };
        if list.last().is_some_and(same) {
            list.pop();
        }
        list.push(word);
    }
    list
}

impl Watch {
    /// Take in what arrived, and read what is due.
    fn listen(&mut self) -> Result<(), Error> {
        let now = Instant::now();
        if let Some(bus) = &mut self.bus {
            bus.read()?;
            while let Some(call) = bus.conn.try_get_call() {
                self.radio.called(bus, &call)?;
            }
            if self.radio.take_answers(bus)? {
                self.due.blue = true;
                self.due.at = Some(now);
            }
            if self.search.is_some_and(|at| at <= now) {
                self.search = None;
                self.radio.obey(bus, Order::Search(false))?;
            }
        }
        if self.due.at.is_some_and(|at| at <= now) {
            let due = std::mem::take(&mut self.due);
            self.read(due)?;
        }
        // Also those that came in the meantime.
        while let Some(signal) = self.bus.as_mut().and_then(|bus| bus.conn.try_get_signal()) {
            self.heard(&signal);
        }
        Ok(())
    }

    fn heard(&mut self, signal: &MarshalledMessage) {
        let header = &signal.dynheader;
        let path = header.object.as_deref().unwrap_or_default();
        if header.member.as_deref() == Some("NameOwnerChanged") {
            (self.due.blue, self.due.network) = (true, true);
        } else if path == NETWORK_PATH {
            self.due.network = true;
        } else if path == PROFILES_PATH {
            self.due.saver = true;
        } else if path == "/" || path.starts_with("/org/bluez") {
            if !bluetooth::matters(signal) {
                return;
            }
            self.due.blue = true;
        } else if path != POWER_PATH {
            // Such as the greeting of the bus.
            return;
        }
        self.due.at.get_or_insert_with(|| Instant::now() + PAUSE);
    }

    fn read(&mut self, due: Due) -> Result<(), Error> {
        let before = self.state.clone();
        self.state.read_files(self.guest);
        if self.guest {
            return Ok(());
        }
        if due.blue
            && let Some(bus) = &mut self.bus
        {
            self.radio.read(bus)?;
        }
        if self.radio.is_there() {
            self.state.bluetooth = Some(self.radio.blue.on);
        }
        if due.saver {
            self.state.saver = system::saver();
        } else {
            self.state.saver = before.saver;
        }
        if due.network {
            self.read_network()?;
        } else {
            (self.state.network, self.state.hotspot) = (before.network, before.hotspot);
        }
        Ok(())
    }

    fn read_network(&mut self) -> Result<(), Error> {
        let has_radio = self.state.network.wifi.is_some();
        let Some(bus) = &mut self.bus else {
            self.state.network.wifi = None;
            return Ok(());
        };
        let mut question = MessageBuilder::new()
            .call("GetAll")
            .on(NETWORK_PATH)
            .at(NETWORK)
            .with_interface("org.freedesktop.DBus.Properties")
            .build();
        question.body.push_param(NETWORK)?;
        let Some(answer) = bus.ask(&mut question)? else {
            // The files say whether there is a connection, but not more.
            self.state.network.wifi = None;
            self.state.hotspot = None;
            return Ok(());
        };
        self.state.network.understand(&answer, has_radio);
        self.state.hotspot = if has_radio { system::hotspot() } else { None };
        Ok(())
    }

    fn light(&mut self, light: system::Light, percent: u8) {
        if let Err(error) = system::set_light(self.bus.as_mut(), light, percent) {
            oneros_core::note!("oneros-panel: devices: {error}");
        }
        self.state.read_files_of_light();
        self.again = true;
    }

    fn obey(&mut self, word: Word) -> Result<(), Error> {
        if self.guest {
            self.due.at = Some(Instant::now());
            return Ok(());
        }
        self.again |= matches!(word, Word::Switch(..));
        match word {
            Word::Look => self.due = Due::all(),
            Word::Glance => self.due.at = Some(Instant::now()),
            Word::Light(percent) => {
                self.light(system::Light::Screen, percent);
            }
            Word::Keys(percent) => {
                self.light(system::Light::Keys, percent);
            }
            Word::Switch(Toggle::Bluetooth, on) => {
                if on {
                    system::switch(Toggle::Bluetooth, true);
                }
                let done = match &mut self.bus {
                    Some(bus) => self.radio.set_power(bus, on)?,
                    None => false,
                };
                if !done && !on {
                    system::switch(Toggle::Bluetooth, false);
                }
                self.due.blue = true;
                self.due.at = Some(Instant::now() + PAUSE);
            }
            Word::Switch(toggle, on) => {
                system::switch(toggle, on);
                self.due = Due::all();
                self.due.at = Some(Instant::now() + PAUSE);
            }
            Word::Blue(order) => {
                if let Order::Search(on) = order {
                    self.search = on.then(|| Instant::now() + SEARCH);
                }
                if let Some(bus) = &mut self.bus {
                    self.radio.obey(bus, order)?;
                }
                if matches!(order, Order::Forget(_)) {
                    self.due.blue = true;
                    self.due.at = Some(Instant::now() + PAUSE);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_step_of_a_slider_counts() {
        let words = vec![Word::Light(3), Word::Light(4), Word::Look, Word::Light(5)];
        assert_eq!(latest(words), [Word::Light(4), Word::Look, Word::Light(5)]);
    }

    #[test]
    fn a_guest_only_reads_files() {
        let devices = listen(true).unwrap();
        let mut news = Vec::new();
        let end = Instant::now() + Duration::from_secs(5);
        while news.len() < 2 && Instant::now() < end {
            news.extend(devices.news().0);
            std::thread::sleep(Duration::from_millis(5));
        }
        let [News::State(state), News::Blue(None)] = &news[..] else {
            panic!("{news:?}");
        };
        assert_eq!(
            (state.hotspot, state.saver, state.bluetooth),
            (None, None, None)
        );
        assert_eq!(state.network.wifi, None);
    }
}
