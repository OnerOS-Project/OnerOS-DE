//! Sound: outputs, inputs and programs that play, with their volumes.
//!
//! This speaks the native protocol of PulseAudio, which PipeWire answers too, so
//! one implementation serves both and no program has to be started. A thread
//! sleeps until the server says that something changed.
//!
//! The oldest version of the protocol that has all we need is asked for, which
//! keeps the records short.

use std::collections::VecDeque;
use std::io::{ErrorKind, Read as _, Write as _};
use std::os::fd::AsFd as _;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::post::line;
use crate::service::{End, Error, Line};

const VERSION: u32 = 13;
/// 100 percent.
const FULL: u32 = 0x10000;
/// Our volumes end here. Other programs can go further.
const MOST: u8 = 100;
const NONE: u32 = u32::MAX;
const HEADER: usize = 20;
/// No answer that we ask for comes near this.
const LONGEST: usize = 1 << 20;
const MOST_ENTRIES: usize = 64;
const MOST_CHANNELS: usize = 32;
const PATIENCE: Duration = Duration::from_secs(2);
/// A server that starts anew is looked for at these times, and then no more
/// until someone wants to change something.
const RETRIES: [u64; 6] = [1, 2, 4, 8, 16, 32];
/// What both servers offer when there is nothing.
const NOTHING: &str = "auto_null";

mod command {
    pub const ERROR: u32 = 0;
    pub const REPLY: u32 = 2;
    pub const AUTH: u32 = 8;
    pub const SET_CLIENT_NAME: u32 = 9;
    pub const SERVER: u32 = 20;
    pub const OUTPUTS: u32 = 22;
    pub const INPUTS: u32 = 24;
    pub const PROGRAMS: u32 = 30;
    pub const SUBSCRIBE: u32 = 35;
    pub const EVENT: u32 = 66;
    /// For an output, a program and an input.
    pub const VOLUME: [u32; 3] = [36, 37, 38];
    pub const MUTE: [u32; 3] = [39, 69, 40];
    pub const USE_OUTPUT: u32 = 44;
    pub const USE_INPUT: u32 = 45;
}

/// Outputs, inputs, programs that play, and which devices are in use.
const EVENTS: u32 = 1 | 2 | 4 | 0x80;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Output,
    Program,
    Input,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    pub index: u32,
    /// For the server.
    name: String,
    /// For people.
    pub title: String,
    /// Of each channel.
    levels: Vec<u32>,
    pub muted: bool,
}

impl Device {
    pub fn percent(&self) -> u8 {
        let most = u64::from(self.levels.iter().copied().max().unwrap_or(0));
        let percent = (most * 100 + u64::from(FULL) / 2) / u64::from(FULL);
        percent.min(200) as u8
    }

    /// The channels keep their balance.
    pub fn set_percent(&mut self, percent: u8) {
        let wanted = u64::from(percent.min(MOST)) * u64::from(FULL) / 100;
        let most = u64::from(self.levels.iter().copied().max().unwrap_or(0));
        for level in &mut self.levels {
            let share = (u64::from(*level) * wanted).checked_div(most);
            *level = share.unwrap_or(wanted) as u32;
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sound {
    pub outputs: Vec<Device>,
    pub inputs: Vec<Device>,
    pub programs: Vec<Device>,
    /// Names of the devices in use.
    output: String,
    input: String,
}

impl Sound {
    pub fn list(&self, kind: Kind) -> &[Device] {
        match kind {
            Kind::Output => &self.outputs,
            Kind::Input => &self.inputs,
            Kind::Program => &self.programs,
        }
    }

    pub fn find(&mut self, kind: Kind, index: u32) -> Option<&mut Device> {
        let list = match kind {
            Kind::Output => &mut self.outputs,
            Kind::Input => &mut self.inputs,
            Kind::Program => &mut self.programs,
        };
        list.iter_mut().find(|device| device.index == index)
    }

    pub fn choose(&mut self, kind: Kind, index: u32) {
        let Some(name) = self.find(kind, index).map(|device| device.name.clone()) else {
            return;
        };
        match kind {
            Kind::Output => self.output = name,
            Kind::Input => self.input = name,
            Kind::Program => {}
        }
    }

    /// The device in use.
    pub fn used(&self, kind: Kind) -> Option<&Device> {
        let name = match kind {
            Kind::Output => &self.output,
            Kind::Input => &self.input,
            Kind::Program => return None,
        };
        self.list(kind).iter().find(|device| device.name == *name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    /// Percent, of the device or program with this number.
    Volume(Kind, u32, u8),
    Muted(Kind, u32, bool),
    /// Play or record there from now on.
    Use(Kind, u32),
    /// Someone looks: try again to find a server.
    Look,
}

/// `None` while there is no server.
pub type News = Option<Sound>;
pub type Mixer = Line<Word, News>;

pub fn listen() -> std::io::Result<Mixer> {
    Line::start("sound", "sound", work)
}

fn work(end: &End<Word, News>) -> Result<(), Error> {
    let mut tries = RETRIES.iter();
    let mut told = false;
    loop {
        match Server::connect() {
            Ok(mut server) => {
                tries = RETRIES.iter();
                match server.serve(end) {
                    // The shell is gone.
                    Ok(()) => return Ok(()),
                    Err(error) => oneros_core::note!("oneros-panel: sound: {error}"),
                }
                told = false;
            }
            Err(error) if !told => {
                oneros_core::note!("oneros-panel: no sound server: {error}");
                told = true;
            }
            Err(_) => {}
        }
        if !end.tell(None) {
            return Ok(());
        }
        let pause = tries.next().map(|seconds| Duration::from_secs(*seconds));
        if end.wait(None, pause)? && end.orders().is_none() {
            return Ok(());
        }
    }
}

/// `unix:/path`, or only the path, as `PULSE_SERVER` has it.
fn address(server: Option<String>, runtime: Option<PathBuf>) -> Option<PathBuf> {
    let Some(server) = server.filter(|server| !server.is_empty()) else {
        return Some(runtime?.join("pulse/native"));
    };
    // Behind the name of a computer in braces, and the first of several.
    let first = server.split_whitespace().next()?;
    let first = first.rsplit('}').next()?;
    let path = first.strip_prefix("unix:").unwrap_or(first);
    path.starts_with('/').then(|| path.into())
}

/// Proves to PulseAudio that we are the same user, where it cannot see that.
fn cookie() -> Vec<u8> {
    let own = std::env::var_os("PULSE_COOKIE").map(PathBuf::from);
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let config = config.or(home.map(|home| home.join(".config")));
    let path = own.or(config.map(|config| config.join("pulse/cookie")));
    let mut cookie = Vec::new();
    if let Some(file) = path.and_then(|path| std::fs::File::open(path).ok()) {
        // Without it the server decides by the user.
        let _ = file.take(256).read_to_end(&mut cookie);
    }
    cookie.resize(256, 0);
    cookie
}

struct Server {
    stream: UnixStream,
    /// Bytes that arrived but make no whole message yet.
    rest: Vec<u8>,
    next: u32,
    /// Something changed since it was read.
    changed: bool,
    /// Requests whose answers do not matter.
    loose: VecDeque<u32>,
}

impl Server {
    fn connect() -> Result<Self, Error> {
        let var = |name| std::env::var(name).ok();
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        let path = address(var("PULSE_SERVER"), runtime).ok_or("its address is not known")?;
        Self::greet(UnixStream::connect(path)?)
    }

    fn greet(stream: UnixStream) -> Result<Self, Error> {
        stream.set_write_timeout(Some(PATIENCE))?;
        stream.set_read_timeout(Some(PATIENCE))?;
        let mut server = Self {
            stream,
            rest: Vec::new(),
            next: 1,
            changed: true,
            loose: VecDeque::new(),
        };
        let answer = server.ask(command::AUTH, |m| {
            m.number(VERSION);
            m.bytes(&cookie());
        })?;
        let version = Record::new(&answer).number()? & 0xffff;
        if version < VERSION {
            return Err(format!("version {version} of the protocol is too old").into());
        }
        server.ask(command::SET_CLIENT_NAME, |m| {
            m.properties(&[("application.name", "OnerOS DE")]);
        })?;
        server.ask(command::SUBSCRIBE, |m| m.number(EVENTS))?;
        Ok(server)
    }

    /// Returns when the shell is gone.
    fn serve(&mut self, end: &End<Word, News>) -> Result<(), Error> {
        let mut told = None;
        loop {
            if self.changed {
                self.changed = false;
                let sound = self.read()?;
                if told.as_ref() != Some(&sound) {
                    if !end.tell(Some(sound.clone())) {
                        return Ok(());
                    }
                    told = Some(sound);
                }
                // More may have come along with the answers.
                continue;
            }
            if end.wait(Some(self.stream.as_fd()), None)? {
                let Some(words) = end.orders() else {
                    return Ok(());
                };
                for word in words {
                    if let Some(sound) = &mut told {
                        self.obey(word, sound)?;
                    }
                }
            }
            while self.take_event()? {}
        }
    }

    fn send(&mut self, command: u32, fill: impl FnOnce(&mut Message)) -> Result<u32, Error> {
        let number = self.next;
        self.next = self.next.wrapping_add(1) & 0x7fff_ffff;
        let mut message = Message(vec![0; HEADER]);
        message.number(command);
        message.number(number);
        fill(&mut message);
        let length = (message.0.len() - HEADER) as u32;
        message.0[..4].copy_from_slice(&length.to_be_bytes());
        // Not a stream of sound but a command.
        message.0[4..8].copy_from_slice(&NONE.to_be_bytes());
        self.stream.write_all(&message.0)?;
        Ok(number)
    }

    fn ask(&mut self, command: u32, fill: impl FnOnce(&mut Message)) -> Result<Vec<u8>, Error> {
        let number = self.send(command, fill)?;
        let end = Instant::now() + PATIENCE;
        while Instant::now() < end {
            let Some(message) = self.receive(true)? else {
                break;
            };
            let mut record = Record::new(&message);
            let (kind, about) = (record.number()?, record.number()?);
            match kind {
                command::REPLY if about == number => return Ok(record.0.to_vec()),
                command::ERROR if about == number => {
                    let code = record.number()?;
                    return Err(format!("the server refuses {command}: {code}").into());
                }
                _ => self.notice(kind, about),
            }
        }
        Err("the server does not answer".into())
    }

    fn notice(&mut self, kind: u32, about: u32) {
        match kind {
            command::EVENT => self.changed = true,
            command::REPLY | command::ERROR => {
                if let Some(at) = self.loose.iter().position(|number| *number == about) {
                    self.loose.remove(at);
                    // What was refused must not stay on display.
                    self.changed |= kind == command::ERROR;
                }
            }
            _ => {}
        }
    }

    /// Returns whether there may be more.
    fn take_event(&mut self) -> Result<bool, Error> {
        let Some(message) = self.receive(false)? else {
            return Ok(false);
        };
        let mut record = Record::new(&message);
        let (kind, about) = (record.number()?, record.number()?);
        self.notice(kind, about);
        Ok(true)
    }

    /// The next command, if one is there or comes in time.
    fn receive(&mut self, wait: bool) -> Result<Option<Vec<u8>>, Error> {
        loop {
            if let Some(header) = self.rest.first_chunk::<HEADER>() {
                let number = |at: usize| {
                    let part = [header[at], header[at + 1], header[at + 2], header[at + 3]];
                    u32::from_be_bytes(part)
                };
                let (length, channel) = (number(0) as usize, number(4));
                if length > LONGEST {
                    return Err("a message is too long".into());
                }
                if self.rest.len() >= HEADER + length {
                    let message = self.rest[HEADER..HEADER + length].to_vec();
                    self.rest.drain(..HEADER + length);
                    if channel == NONE {
                        return Ok(Some(message));
                    }
                    continue;
                }
            }
            let mut bytes = [0; 4096];
            self.stream.set_nonblocking(!wait)?;
            let read = self.stream.read(&mut bytes);
            self.stream.set_nonblocking(false)?;
            match read {
                Ok(0) => return Err("the server has ended".into()),
                Ok(count) => self.rest.extend(&bytes[..count]),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error)
                    if [ErrorKind::WouldBlock, ErrorKind::TimedOut].contains(&error.kind()) =>
                {
                    return Ok(None);
                }
                Err(error) => return Err(error.into()),
            }
        }
    }

    fn read(&mut self) -> Result<Sound, Error> {
        let server = self.ask(command::SERVER, |_| {})?;
        let (output, input) = in_use(&server)?;
        Ok(Sound {
            outputs: devices(&self.ask(command::OUTPUTS, |_| {})?, false)?,
            inputs: devices(&self.ask(command::INPUTS, |_| {})?, true)?,
            programs: programs(&self.ask(command::PROGRAMS, |_| {})?)?,
            output,
            input,
        })
    }

    /// Several changes of a slider may follow each other, so nobody waits for the
    /// answers.
    fn obey(&mut self, word: Word, sound: &mut Sound) -> Result<(), Error> {
        let number = match word {
            Word::Volume(kind, index, percent) => {
                let Some(device) = sound.find(kind, index) else {
                    return Ok(());
                };
                device.set_percent(percent);
                let levels = device.levels.clone();
                self.send(command::VOLUME[kind as usize], |m| {
                    m.number(index);
                    if kind != Kind::Program {
                        m.no_text();
                    }
                    m.levels(&levels);
                })?
            }
            Word::Muted(kind, index, muted) => {
                if let Some(device) = sound.find(kind, index) {
                    device.muted = muted;
                }
                self.send(command::MUTE[kind as usize], |m| {
                    m.number(index);
                    if kind != Kind::Program {
                        m.no_text();
                    }
                    m.flag(muted);
                })?
            }
            Word::Use(kind, index) => {
                let Some(name) = sound.find(kind, index).map(|device| device.name.clone()) else {
                    return Ok(());
                };
                let command = match kind {
                    Kind::Output => command::USE_OUTPUT,
                    Kind::Input => command::USE_INPUT,
                    Kind::Program => return Ok(()),
                };
                self.send(command, |m| m.text(&name))?
            }
            Word::Look => return Ok(()),
        };
        self.loose.push_back(number);
        // The server may answer some of them never.
        if self.loose.len() > MOST_ENTRIES {
            self.loose.pop_front();
        }
        Ok(())
    }
}

/// A message on its way out: values, each behind a letter for its type.
struct Message(Vec<u8>);

impl Message {
    fn number(&mut self, number: u32) {
        self.0.push(b'L');
        self.0.extend(number.to_be_bytes());
    }

    fn flag(&mut self, on: bool) {
        self.0.push(if on { b'1' } else { b'0' });
    }

    fn text(&mut self, text: &str) {
        self.0.push(b't');
        self.0.extend(text.bytes().filter(|byte| *byte != 0));
        self.0.push(0);
    }

    fn no_text(&mut self) {
        self.0.push(b'N');
    }

    fn bytes(&mut self, bytes: &[u8]) {
        self.0.push(b'x');
        self.0.extend((bytes.len() as u32).to_be_bytes());
        self.0.extend(bytes);
    }

    fn levels(&mut self, levels: &[u32]) {
        self.0.push(b'v');
        self.0.push(levels.len() as u8);
        for level in levels {
            self.0.extend(level.to_be_bytes());
        }
    }

    fn properties(&mut self, list: &[(&str, &str)]) {
        self.0.push(b'P');
        for (name, value) in list {
            self.text(name);
            let value = [value.as_bytes(), &[0]].concat();
            self.number(value.len() as u32);
            self.bytes(&value);
        }
        self.no_text();
    }
}

/// Values of a message that arrived.
struct Record<'a>(&'a [u8]);

impl<'a> Record<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self(data)
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], Error> {
        let (first, rest) = self
            .0
            .split_at_checked(count)
            .ok_or("a message is cut off")?;
        self.0 = rest;
        Ok(first)
    }

    fn tag(&mut self, wanted: u8) -> Result<(), Error> {
        let tag = self.take(1)?[0];
        if tag == wanted {
            Ok(())
        } else {
            let [tag, wanted] = [tag, wanted].map(char::from);
            Err(format!("{tag:?} in a message in place of {wanted:?}").into())
        }
    }

    fn plain(&mut self) -> Result<u32, Error> {
        let bytes = self.take(4)?;
        Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn number(&mut self) -> Result<u32, Error> {
        self.tag(b'L')?;
        self.plain()
    }

    fn flag(&mut self) -> Result<bool, Error> {
        Ok(self.take(1)?[0] == b'1')
    }

    fn time(&mut self) -> Result<(), Error> {
        self.tag(b'U')?;
        self.take(8).map(drop)
    }

    /// Empty if there is none.
    fn text(&mut self) -> Result<String, Error> {
        if self.0.first() == Some(&b'N') {
            self.take(1)?;
            return Ok(String::new());
        }
        self.tag(b't')?;
        let end = self.0.iter().position(|byte| *byte == 0);
        let text = self.take(end.ok_or("a text without an end")?)?;
        self.take(1)?;
        Ok(String::from_utf8_lossy(text).into_owned())
    }

    /// Format, channels and rate; places of the channels.
    fn format(&mut self) -> Result<(), Error> {
        self.tag(b'a')?;
        self.take(6)?;
        self.places()
    }

    fn places(&mut self) -> Result<(), Error> {
        self.tag(b'm')?;
        let count = self.take(1)?[0];
        self.take(count.into()).map(drop)
    }

    fn levels(&mut self) -> Result<Vec<u32>, Error> {
        self.tag(b'v')?;
        let count = usize::from(self.take(1)?[0]);
        if count > MOST_CHANNELS {
            return Err("too many channels".into());
        }
        (0..count).map(|_| self.plain()).collect()
    }

    /// The value with this name.
    fn property(&mut self, wanted: &str) -> Result<Option<String>, Error> {
        self.tag(b'P')?;
        let mut found = None;
        while self.0.first() != Some(&b'N') {
            let name = self.text()?;
            self.number()?;
            self.tag(b'x')?;
            let length = self.plain()? as usize;
            let value = self.take(length)?;
            if name == wanted {
                let value = value.strip_suffix(&[0]).unwrap_or(value);
                found = Some(String::from_utf8_lossy(value).into_owned());
            }
        }
        self.take(1)?;
        Ok(found)
    }
}

/// Names of the output and the input in use.
fn in_use(answer: &[u8]) -> Result<(String, String), Error> {
    let mut record = Record::new(answer);
    // Server, version, user and computer.
    for _ in 0..4 {
        record.text()?;
    }
    record.tag(b'a')?;
    record.take(6)?;
    Ok((record.text()?, record.text()?))
}

fn devices(answer: &[u8], inputs: bool) -> Result<Vec<Device>, Error> {
    let mut record = Record::new(answer);
    let mut list = Vec::new();
    while !record.0.is_empty() && list.len() < MOST_ENTRIES {
        let index = record.number()?;
        let (name, title) = (record.text()?, record.text()?);
        record.format()?;
        record.number()?;
        let levels = record.levels()?;
        let muted = record.flag()?;
        // For an input: the output that it listens to.
        let monitor = record.number()?;
        record.text()?;
        record.time()?;
        record.text()?;
        record.number()?;
        record.property("")?;
        record.time()?;
        if name == NOTHING || (inputs && monitor != NONE) {
            continue;
        }
        let title = line(if title.is_empty() { &name } else { &title }, 80);
        list.push(Device {
            index,
            name,
            title,
            levels,
            muted,
        });
    }
    list.sort_by(|a, b| a.title.cmp(&b.title).then(a.index.cmp(&b.index)));
    Ok(list)
}

fn programs(answer: &[u8]) -> Result<Vec<Device>, Error> {
    let mut record = Record::new(answer);
    let mut list = Vec::new();
    while !record.0.is_empty() && list.len() < MOST_ENTRIES {
        let index = record.number()?;
        let name = record.text()?;
        for _ in 0..3 {
            record.number()?;
        }
        record.format()?;
        let levels = record.levels()?;
        record.time()?;
        record.time()?;
        record.text()?;
        record.text()?;
        let muted = record.flag()?;
        let program = record.property("application.name")?;
        let title = program
            .filter(|name| !name.is_empty())
            .unwrap_or(name.clone());
        list.push(Device {
            index,
            title: line(&title, 80),
            name,
            levels,
            muted,
        });
    }
    list.sort_by_key(|program| program.index);
    Ok(list)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn device(index: u32, title: &str, percent: u32) -> Device {
        Device {
            index,
            name: format!("device.{index}"),
            title: title.to_owned(),
            levels: vec![FULL * percent / 100; 2],
            muted: false,
        }
    }

    pub fn sample() -> Sound {
        Sound {
            outputs: vec![device(1, "Głośniki", 40), device(2, "Słuchawki", 70)],
            inputs: vec![device(3, "Mikrofon", 90)],
            programs: vec![device(9, "Przeglądarka", 100)],
            output: "device.1".to_owned(),
            input: "device.3".to_owned(),
        }
    }

    fn record(m: &mut Message, device: &Device, monitor: u32) {
        m.number(device.index);
        m.text(&device.name);
        m.text(&device.title);
        m.0.extend(b"a\x03\x02\0\0\xbb\x80m\x02\x01\x02");
        m.number(7);
        m.levels(&device.levels);
        m.flag(device.muted);
        m.number(monitor);
        m.no_text();
        m.0.extend(b"U\0\0\0\0\0\0\0\0");
        m.text("driver");
        m.number(0);
        m.properties(&[("device.class", "sound"), ("a", "")]);
        m.0.extend(b"U\0\0\0\0\0\0\0\0");
    }

    #[test]
    fn devices_are_understood_and_damage_is_not_fatal() {
        let mut m = Message(Vec::new());
        let (first, second) = (device(5, "B", 50), device(6, "A", 130));
        record(&mut m, &first, NONE);
        record(&mut m, &second, 5);
        let list = devices(&m.0, false).unwrap();
        assert_eq!(list, [second, first.clone()]);
        assert_eq!((list[0].percent(), list[1].percent()), (130, 50));
        // One that only listens to an output is no input.
        assert_eq!(devices(&m.0, true).unwrap(), [first]);
        for end in 1..m.0.len() {
            let _ = devices(&m.0[..end], false);
        }
        for at in 0..m.0.len() {
            let mut damaged = m.0.clone();
            damaged[at] ^= 0xff;
            let _ = (
                devices(&damaged, false),
                programs(&damaged),
                in_use(&damaged),
            );
        }
    }

    #[test]
    fn channels_keep_their_balance() {
        let mut device = device(1, "x", 50);
        device.levels = vec![FULL / 2, FULL / 4];
        device.set_percent(100);
        assert_eq!(device.levels, [FULL, FULL / 2]);
        device.set_percent(0);
        assert_eq!(device.percent(), 0);
        device.set_percent(30);
        assert_eq!(device.percent(), 30);
        device.set_percent(250);
        assert_eq!(device.percent(), 100);
    }

    #[test]
    fn the_server_is_found_where_programs_look_for_it() {
        let run = || Some(PathBuf::from("/run/u"));
        let of = |text: &str| address(Some(text.to_owned()), run());
        assert_eq!(address(None, run()), Some("/run/u/pulse/native".into()));
        assert_eq!(address(None, None), None);
        assert_eq!(of("unix:/a/b"), Some("/a/b".into()));
        assert_eq!(of("{0123}unix:/a/b tcp:x"), Some("/a/b".into()));
        assert_eq!(of("tcp:elsewhere"), None);
    }
}
