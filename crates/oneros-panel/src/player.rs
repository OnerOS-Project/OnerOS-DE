//! What plays music, while somebody looks: every player that speaks MPRIS, over
//! the D-Bus of the session.
//!
//! A thread listens from the time the action center opens until it closes.
//! Whatever a player does, the shell never waits for it.

use std::io::{ErrorKind, Read as _, Write as _};
use std::os::fd::{AsFd, AsRawFd as _, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use nix::fcntl::{FcntlArg, FdFlag, fcntl};
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use oneros_core::folders::from_uri;
use oneros_draw::Pixmap;
use rustbus::connection::Timeout;
use rustbus::message_builder::MarshalledMessage;
use rustbus::params::{Base, Container, Param};
use rustbus::wire::ObjectPath;
use rustbus::{MessageBuilder, RpcConn};

const NAMES: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const RULES: [&str; 3] = [
    "type='signal',interface='org.freedesktop.DBus.Properties',\
     member='PropertiesChanged',path='/org/mpris/MediaPlayer2'",
    "type='signal',interface='org.mpris.MediaPlayer2.Player',member='Seeked'",
    "type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',\
     arg0namespace='org.mpris.MediaPlayer2'",
];
/// A player that needs longer is passed over.
const ANSWER: Timeout = Timeout::Duration(Duration::from_millis(500));
/// Several things change at once when a new title starts.
const TOGETHER: Duration = Duration::from_millis(60);
/// Larger than on any screen it is shown on.
const COVER: u32 = 192;
/// Nobody has more, and each is asked.
const MOST_PLAYERS: usize = 12;
/// Texts of others end up in one line.
const LONGEST_TEXT: usize = 200;

type Error = Box<dyn std::error::Error + Send + Sync>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    No,
    All,
    One,
}

impl Repeat {
    fn next(self) -> Self {
        match self {
            Self::No => Self::All,
            Self::All => Self::One,
            Self::One => Self::No,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::No => "None",
            Self::All => "Playlist",
            Self::One => "Track",
        }
    }
}

/// What a player plays, or would play.
#[derive(Clone, Debug)]
pub struct Track {
    /// Its name on the bus.
    player: String,
    id: String,
    pub title: String,
    pub artist: String,
    pub cover: Option<Arc<Pixmap>>,
    pub playing: bool,
    pub length: Option<Duration>,
    /// Where it was at that time.
    position: Duration,
    at: Instant,
    rate: f64,
    pub shuffle: Option<bool>,
    pub repeat: Option<Repeat>,
    pub previous: bool,
    pub next: bool,
    pub seek: bool,
}

impl Track {
    pub fn position(&self, now: Instant) -> Duration {
        let mut position = self.position;
        if self.playing {
            position += now.saturating_duration_since(self.at).mul_f64(self.rate);
        }
        self.length.map_or(position, |length| position.min(length))
    }

    /// When the clock shows another second.
    pub fn next_second(&self, now: Instant) -> Option<Instant> {
        if !self.playing || self.rate <= 0.0 {
            return None;
        }
        let rest = 1_000_000_000 - self.position(now).subsec_nanos();
        let rest = Duration::from_nanos(rest.into()).div_f64(self.rate);
        Some(now + rest.max(Duration::from_millis(200)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Toggle,
    Previous,
    Next,
    Shuffle,
    Repeat,
    /// To this part of the whole, 0 to 1000.
    Seek(u16),
}

/// The thread, as the shell sees it. It ends when this is dropped.
pub struct Player {
    commands: Sender<Command>,
    news: Receiver<Option<Track>>,
    wake: UnixStream,
}

impl Player {
    pub fn listen() -> std::io::Result<Self> {
        let (wake, end) = UnixStream::pair()?;
        wake.set_nonblocking(true)?;
        end.set_nonblocking(true)?;
        let (commands, orders) = channel();
        let (tell, news) = channel();
        let thread = std::thread::Builder::new().name("player".to_owned());
        thread.spawn(move || {
            // Without a bus there is nothing to show.
            if let Err(error) = listen(end, &orders, &tell) {
                oneros_core::note!("oneros-panel: music: {error}");
            }
        })?;
        Ok(Self {
            commands,
            news,
            wake,
        })
    }

    pub fn tell(&mut self, command: Command) {
        // Fails only when the thread has ended, which `news` finds out.
        if self.commands.send(command).is_ok() {
            let _ = self.wake.write(&[1]);
        }
    }

    /// The latest news, and whether there can be more.
    pub fn news(&mut self) -> (Option<Option<Track>>, bool) {
        let open = drain(&mut self.wake);
        (self.news.try_iter().last(), open)
    }
}

impl AsFd for Player {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.wake.as_fd()
    }
}

/// Returns whether the other end is still there.
fn drain(stream: &mut UnixStream) -> bool {
    let mut bytes = [0; 64];
    loop {
        match stream.read(&mut bytes) {
            Ok(0) => return false,
            Ok(_) => {}
            Err(error) => return error.kind() == ErrorKind::WouldBlock,
        }
    }
}

fn listen(
    mut end: UnixStream,
    orders: &Receiver<Command>,
    tell: &Sender<Option<Track>>,
) -> Result<(), Error> {
    let conn = match RpcConn::session_conn(ANSWER) {
        Ok(conn) => conn,
        // A computer without it has no players either.
        Err(
            rustbus::connection::Error::PathDoesNotExist(_)
            | rustbus::connection::Error::NoAddressFound,
        ) => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    // SAFETY: the connection outlives every use of this borrow, all in here.
    let socket = unsafe { BorrowedFd::borrow_raw(conn.conn().as_raw_fd()) };
    // Programs that the shell starts must not get it.
    fcntl(socket, FcntlArg::F_SETFD(FdFlag::FD_CLOEXEC))?;
    let mut bus = Bus {
        conn,
        cover: None,
        last: String::new(),
    };
    for rule in RULES {
        bus.call(&mut rustbus::standard_messages::add_match(rule))?;
    }
    let mut shown = false;
    loop {
        while bus.conn.try_get_signal().is_some() {}
        let track = bus.look()?;
        if track.is_some() || shown {
            shown = track.is_some();
            if tell.send(track.clone()).is_err() {
                return Ok(());
            }
            let _ = end.write(&[1]);
        }
        // Until something changes.
        while bus.conn.try_get_signal().is_none() {
            let mut sources = [
                PollFd::new(socket, PollFlags::POLLIN),
                PollFd::new(end.as_fd(), PollFlags::POLLIN),
            ];
            poll(&mut sources, PollTimeout::NONE)?;
            let [heard, asked] = sources.map(|source| source.any() == Some(true));
            if asked {
                if !drain(&mut end) {
                    return Ok(());
                }
                for order in orders.try_iter() {
                    if let Some(track) = &track
                        && let Err(error) = bus.order(track, order)
                    {
                        oneros_core::note!("oneros-panel: music: {error}");
                    }
                }
                // Not every player says what has changed.
                break;
            }
            if heard {
                match bus.conn.refill_once(ANSWER) {
                    Ok(_) | Err(rustbus::connection::Error::TimedOut) => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }
        std::thread::sleep(TOGETHER);
        loop {
            match bus.conn.try_refill_once(Timeout::Nonblock) {
                Ok(Some(_)) => {}
                Ok(None) | Err(rustbus::connection::Error::TimedOut) => break,
                Err(error) => return Err(error.into()),
            }
        }
    }
}

struct Bus {
    conn: RpcConn,
    /// The picture that was read last, and where it is from.
    cover: Option<(PathBuf, Option<Arc<Pixmap>>)>,
    /// The player that was shown last.
    last: String,
}

impl Bus {
    fn call(&mut self, message: &mut MarshalledMessage) -> Result<MarshalledMessage, Error> {
        let sent = self.conn.send_message(message)?;
        let serial = sent.write_all().map_err(|(_, error)| error)?;
        let answer = self.conn.wait_response(serial, ANSWER)?;
        if matches!(answer.typ, rustbus::MessageType::Error) {
            let name = answer.dynheader.error_name.unwrap_or_default();
            return Err(format!("the bus answers {name}").into());
        }
        Ok(answer)
    }

    /// The player to show: one that plays, or else the last one, or any.
    fn look(&mut self) -> Result<Option<Track>, Error> {
        let answer = self.call(&mut rustbus::standard_messages::list_names())?;
        let names: Vec<String> = answer.body.parser().get()?;
        let players = names.into_iter().filter(|name| name.starts_with(NAMES));
        let mut best: Option<(u8, Track, Option<PathBuf>)> = None;
        for player in players.take(MOST_PLAYERS) {
            // One that does not answer must not hide the others.
            let Ok((track, art)) = self.ask(player) else {
                continue;
            };
            let rank = 2 * u8::from(track.playing) + u8::from(track.player == self.last);
            if !track.title.is_empty() && best.as_ref().is_none_or(|b| rank > b.0) {
                best = Some((rank, track, art));
            }
        }
        let Some((_, mut track, art)) = best else {
            return Ok(None);
        };
        self.last.clone_from(&track.player);
        track.cover = art.and_then(|path| self.picture(path));
        Ok(Some(track))
    }

    fn ask(&mut self, player: String) -> Result<(Track, Option<PathBuf>), Error> {
        let mut call = MessageBuilder::new()
            .call("GetAll")
            .on(PATH)
            .with_interface(PROPERTIES)
            .at(player.as_str())
            .build();
        call.body.push_param(PLAYER)?;
        let answer = self.call(&mut call)?.unmarshall_all()?;
        let all = answer.params.first().ok_or("an empty answer")?;
        read(player, all).ok_or_else(|| "no properties".into())
    }

    fn picture(&mut self, path: PathBuf) -> Option<Arc<Pixmap>> {
        if self.cover.as_ref().is_none_or(|cover| cover.0 != path) {
            let picture = oneros_image::load(&path, COVER).ok();
            self.cover = Some((path, picture.map(|image| Arc::new(image.small))));
        }
        self.cover.as_ref()?.1.clone()
    }

    fn order(&mut self, track: &Track, command: Command) -> Result<(), Error> {
        let name = match command {
            Command::Toggle => "PlayPause",
            Command::Previous => "Previous",
            Command::Next => "Next",
            Command::Seek(_) => "SetPosition",
            Command::Shuffle | Command::Repeat => "Set",
        };
        let set = name == "Set";
        let mut call = MessageBuilder::new()
            .call(name)
            .on(PATH)
            .with_interface(if set { PROPERTIES } else { PLAYER })
            .at(track.player.as_str())
            .build();
        match command {
            Command::Seek(part) => {
                let length = track.length.ok_or("no length")?;
                let to = (length * u32::from(part.min(1000)) / 1000).as_micros();
                let id = ObjectPath::new(track.id.as_str()).map_err(|_| "no track")?;
                call.body.push_param2(id, i64::try_from(to)?)?;
            }
            Command::Shuffle => {
                let on = !track.shuffle.unwrap_or(false);
                call.body.push_param2(PLAYER, "Shuffle")?;
                call.body.push_variant(on)?;
            }
            Command::Repeat => {
                let next = track.repeat.unwrap_or_default().next().name();
                call.body.push_param2(PLAYER, "LoopStatus")?;
                call.body.push_variant(next)?;
            }
            _ => {}
        }
        self.call(&mut call).map(drop)
    }
}

/// What is inside of a variant.
fn inner<'p, 'a, 'e>(param: &'p Param<'a, 'e>) -> &'p Param<'a, 'e> {
    match param {
        Param::Container(Container::Variant(variant)) => &variant.value,
        other => other,
    }
}

fn entry<'p, 'a, 'e>(dict: &'p Param<'a, 'e>, key: &str) -> Option<&'p Param<'a, 'e>> {
    match dict {
        Param::Container(Container::Dict(dict)) => {
            dict.map.get(&Base::String(key.to_owned())).map(inner)
        }
        _ => None,
    }
}

/// In one line, and not too long.
fn text(param: &Param) -> Option<String> {
    let text = match param {
        Param::Base(Base::String(text) | Base::ObjectPath(text)) => text,
        _ => return None,
    };
    let text = text.chars().take(LONGEST_TEXT);
    let text = text.map(|c| if c.is_control() { ' ' } else { c });
    Some(text.collect::<String>().trim().to_owned())
}

fn flag(param: &Param) -> Option<bool> {
    match param {
        Param::Base(Base::Boolean(on)) => Some(*on),
        _ => None,
    }
}

/// Players do not agree on the kind of number.
fn time(param: &Param) -> Option<Duration> {
    let micros = match param {
        Param::Base(Base::Int64(value)) => u64::try_from(*value).ok()?,
        Param::Base(Base::Uint64(value)) => *value,
        Param::Base(Base::Int32(value)) => u64::try_from(*value).ok()?,
        Param::Base(Base::Uint32(value)) => (*value).into(),
        Param::Base(Base::Double(bits)) => f64::from_bits(*bits) as u64,
        _ => return None,
    };
    // Streams without an end say so with the largest number.
    let day = Duration::from_secs(24 * 3600);
    Some(Duration::from_micros(micros)).filter(|time| *time <= day)
}

/// Understand the properties of a player. The second is where the picture is,
/// if it is on this computer: nothing is loaded from the Internet.
fn read(player: String, all: &Param) -> Option<(Track, Option<PathBuf>)> {
    let status = text(entry(all, "PlaybackStatus")?)?;
    let about = entry(all, "Metadata");
    let about = |key: &str| about.and_then(|about| entry(about, key));
    let artist = match about("xesam:artist") {
        Some(Param::Container(Container::Array(list))) => {
            let names: Vec<_> = list.values.iter().take(4).filter_map(text).collect();
            names.join(", ")
        }
        Some(other) => text(other).unwrap_or_default(),
        None => String::new(),
    };
    let can = |name: &str| entry(all, name).and_then(flag).unwrap_or(false);
    let length = about("mpris:length").and_then(time);
    let art = about("mpris:artUrl").and_then(|url| match url {
        Param::Base(Base::String(url)) => from_uri(url),
        _ => None,
    });
    let rate = match entry(all, "Rate") {
        Some(Param::Base(Base::Double(bits))) => f64::from_bits(*bits),
        _ => 1.0,
    };
    let track = Track {
        player,
        id: about("mpris:trackid").and_then(text).unwrap_or_default(),
        title: about("xesam:title").and_then(text).unwrap_or_default(),
        artist,
        cover: None,
        playing: status == "Playing",
        length: length.filter(|length| !length.is_zero()),
        position: entry(all, "Position").and_then(time).unwrap_or_default(),
        at: Instant::now(),
        rate: if rate.is_finite() {
            rate.clamp(0.0, 16.0)
        } else {
            1.0
        },
        shuffle: entry(all, "Shuffle").and_then(flag),
        repeat: entry(all, "LoopStatus")
            .and_then(text)
            .map(|name| match name.as_str() {
                "Playlist" => Repeat::All,
                "Track" => Repeat::One,
                _ => Repeat::No,
            }),
        previous: can("CanGoPrevious"),
        next: can("CanGoNext"),
        seek: can("CanSeek"),
    };
    Some((track, art))
}

#[cfg(test)]
pub fn sample(title: &str, playing: bool) -> Track {
    Track {
        player: format!("{NAMES}test"),
        id: "/track/1".to_owned(),
        title: title.to_owned(),
        artist: "OnerOS Sounds".to_owned(),
        cover: None,
        playing,
        length: Some(Duration::from_secs(240)),
        position: Duration::from_millis(84_400),
        at: Instant::now(),
        rate: 1.0,
        shuffle: Some(false),
        repeat: Some(Repeat::No),
        previous: true,
        next: true,
        seek: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustbus::params::{Array, Dict, DictMap, Variant as Value};
    use rustbus::signature;

    // Nothing changes inside of the keys.
    #[allow(clippy::mutable_key_type)]
    fn dict(entries: Vec<(&str, Param<'static, 'static>)>) -> Param<'static, 'static> {
        let map: DictMap = entries
            .into_iter()
            .map(|(key, value)| {
                let sig = value.sig();
                let value = Param::Container(Container::Variant(Box::new(Value { sig, value })));
                (Base::String(key.to_owned()), value)
            })
            .collect();
        Param::Container(Container::Dict(Dict {
            key_sig: signature::Base::String,
            value_sig: signature::Type::Container(signature::Container::Variant),
            map,
        }))
    }

    fn string(text: &str) -> Param<'static, 'static> {
        Param::Base(Base::String(text.to_owned()))
    }

    #[test]
    fn players_are_understood() {
        let artists = Param::Container(Container::Array(Array {
            element_sig: signature::Type::Base(signature::Base::String),
            values: vec![string("A"), string("B")],
        }));
        let about = dict(vec![
            ("xesam:title", string("Nocna\njazda")),
            ("xesam:artist", artists),
            ("mpris:length", Param::Base(Base::Uint64(240_000_000))),
            ("mpris:artUrl", string("file:///a%20b.png")),
        ]);
        let all = dict(vec![
            ("PlaybackStatus", string("Paused")),
            ("Metadata", about),
            ("Position", Param::Base(Base::Int64(84_000_000))),
            ("LoopStatus", string("Track")),
            ("CanGoNext", Param::Base(Base::Boolean(true))),
        ]);
        let (track, art) = read("x".to_owned(), &all).unwrap();
        assert_eq!((&*track.title, &*track.artist), ("Nocna jazda", "A, B"));
        assert_eq!(art, Some("/a b.png".into()));
        assert_eq!(track.length, Some(Duration::from_secs(240)));
        assert_eq!(track.position(Instant::now()), Duration::from_secs(84));
        assert_eq!((track.repeat, track.shuffle), (Some(Repeat::One), None));
        assert!(track.next && !track.previous && !track.playing);
    }

    #[test]
    fn nonsense_is_no_track() {
        assert!(read(String::new(), &string("x")).is_none());
        assert!(read(String::new(), &dict(Vec::new())).is_none());
        let endless = Param::Base(Base::Int64(i64::MAX));
        assert_eq!(time(&endless), None);
        assert_eq!(time(&Param::Base(Base::Int64(-1))), None);
        let web = dict(vec![("mpris:artUrl", string("https://example.org/a.png"))]);
        let all = dict(vec![
            ("PlaybackStatus", string("Playing")),
            ("Metadata", web),
        ]);
        assert_eq!(read(String::new(), &all).unwrap().1, None);
    }

    #[test]
    fn time_goes_on_only_while_it_plays() {
        let now = Instant::now();
        let later = now + Duration::from_secs(10);
        let paused = sample("a", false);
        assert_eq!(paused.position(later), Duration::from_millis(84_400));
        assert_eq!(paused.next_second(now), None);
        let mut playing = sample("a", true);
        playing.at = now;
        assert_eq!(playing.position(later), Duration::from_millis(94_400));
        assert_eq!(
            playing.next_second(now),
            Some(now + Duration::from_millis(600))
        );
        let end = now + Duration::from_secs(1000);
        assert_eq!(playing.position(end), Duration::from_secs(240));
    }
}
