//! Takes notifications of other programs, as `org.freedesktop.Notifications` on
//! the D-Bus of the session.
//!
//! A thread listens as long as the shell runs, and sleeps until there is
//! something. Programs wait for its answer, and never for the shell.

use std::collections::HashMap;
use std::io::{ErrorKind, Read as _, Write as _};
use std::os::fd::{AsFd, AsRawFd as _, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use nix::errno::Errno;
use nix::fcntl::{FcntlArg, FdFlag, fcntl};
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use oneros_core::bus::refusal;
use oneros_core::folders::from_uri;
use oneros_draw::Pixmap;
use rustbus::connection::Timeout;
use rustbus::message_builder::{DynamicHeader, MarshalledMessage};
use rustbus::wire::errors::UnmarshalError;
use rustbus::wire::marshal::traits::SignatureBuffer;
use rustbus::wire::unmarshal::traits::Variant;
use rustbus::wire::unmarshal::{UnmarshalContext, UnmarshalResult};
use rustbus::{MessageBuilder, RpcConn, Signature, Unmarshal, signature, standard_messages};

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const ANSWER: Timeout = Timeout::Duration(Duration::from_secs(2));
/// Do not wait behind another program that shows notifications.
const DO_NOT_QUEUE: u32 = 4;
/// The bus may still know the shell before us, after a restart.
const ATTEMPTS: u32 = 10;
const AGAIN: Duration = Duration::from_millis(200);
/// Pixels of a picture, enough for a double scale.
const PICTURE: u32 = 96;
const LONGEST_TITLE: usize = 200;
const LONGEST_BODY: usize = 1000;
const LONGEST_NAME: usize = 256;
/// Buttons that fit below a text.
const MOST_BUTTONS: usize = 3;
const DESCRIPTION: &str = r#"<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd">
<node><interface name="org.freedesktop.Notifications">
<method name="Notify"><arg type="s" direction="in"/><arg type="u" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="as" direction="in"/><arg type="a{sv}" direction="in"/><arg type="i" direction="in"/><arg type="u" direction="out"/></method>
<method name="CloseNotification"><arg type="u" direction="in"/></method>
<method name="GetCapabilities"><arg type="as" direction="out"/></method>
<method name="GetServerInformation"><arg type="s" direction="out"/><arg type="s" direction="out"/><arg type="s" direction="out"/><arg type="s" direction="out"/></method>
<signal name="NotificationClosed"><arg type="u"/><arg type="u"/></signal>
<signal name="ActionInvoked"><arg type="u"/><arg type="s"/></signal>
</interface></node>"#;

type Error = Box<dyn std::error::Error + Send + Sync>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Urgency {
    Low,
    #[default]
    Normal,
    Critical,
}

/// How long to show it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stay {
    /// As long as the user wants in the settings.
    #[default]
    Usual,
    For(Duration),
    Always,
}

#[derive(Clone, Debug, Default)]
pub struct Notice {
    pub id: u32,
    /// The name of the program, and that of its entry among the applications.
    pub app: String,
    pub entry: Option<String>,
    pub title: String,
    pub body: String,
    pub picture: Option<Arc<Pixmap>>,
    /// The name of an icon in the theme.
    pub icon: Option<String>,
    pub urgency: Urgency,
    /// Key and text of each button.
    pub buttons: Vec<(String, String)>,
    /// A click on the text does something.
    pub opens: bool,
    pub stay: Stay,
    /// Do not keep it.
    pub transient: bool,
    /// It stays after one of its buttons was used.
    pub resident: bool,
}

/// The key of a click on the text.
pub const OPEN: &str = "default";

#[derive(Debug)]
pub enum News {
    /// One that is new, or takes the place of the one with the same number.
    Come(Box<Notice>),
    /// The program takes it back.
    Gone(u32),
}

/// Why a notification is closed, in the numbers of the specification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Expired = 1,
    Dismissed = 2,
    TakenBack = 3,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Word {
    Closed(u32, Reason),
    /// A button, or the text itself.
    Chosen(u32, String),
}

/// The thread, as the shell sees it. It ends when this is dropped.
pub struct Post {
    words: Sender<Word>,
    news: Receiver<News>,
    wake: UnixStream,
}

impl Post {
    pub fn listen() -> std::io::Result<Self> {
        let (wake, end) = UnixStream::pair()?;
        wake.set_nonblocking(true)?;
        end.set_nonblocking(true)?;
        let (words, orders) = channel();
        let (tell, news) = channel();
        let thread = std::thread::Builder::new().name("post".to_owned());
        thread.spawn(move || {
            if let Err(error) = listen(end, &orders, &tell) {
                oneros_core::note!("oneros-panel: notifications: {error}");
            }
        })?;
        Ok(Self { words, news, wake })
    }

    pub fn tell(&mut self, word: Word) {
        // Fails only when the thread has ended, which `news` finds out.
        if self.words.send(word).is_ok() {
            let _ = self.wake.write(&[1]);
        }
    }

    /// What came since the last time, and whether there can be more.
    pub fn news(&mut self) -> (Vec<News>, bool) {
        let open = drain(&mut self.wake);
        (self.news.try_iter().collect(), open)
    }
}

impl AsFd for Post {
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

fn listen(mut end: UnixStream, orders: &Receiver<Word>, tell: &Sender<News>) -> Result<(), Error> {
    let conn = match RpcConn::session_conn(ANSWER) {
        Ok(conn) => conn,
        Err(
            rustbus::connection::Error::PathDoesNotExist(_)
            | rustbus::connection::Error::NoAddressFound,
        ) => return Err("there is no D-Bus for the session".into()),
        Err(error) => return Err(error.into()),
    };
    // SAFETY: the connection outlives every use of this borrow, all in here.
    let socket = unsafe { BorrowedFd::borrow_raw(conn.conn().as_raw_fd()) };
    // Programs that the shell starts must not get it.
    fcntl(socket, FcntlArg::F_SETFD(FdFlag::FD_CLOEXEC))?;
    let mut bus = Bus { conn, next: 1 };
    bus.take_name()?;
    loop {
        for mut answer in bus.conn.refill_all()? {
            bus.send(&mut answer)?;
        }
        while bus.conn.try_get_signal().is_some() {}
        let mut told = false;
        while let Some(call) = bus.conn.try_get_call() {
            if let Some(news) = bus.called(&call)? {
                if tell.send(news).is_err() {
                    return Ok(());
                }
                told = true;
            }
        }
        if told {
            let _ = end.write(&[1]);
        }
        let mut sources = [
            PollFd::new(socket, PollFlags::POLLIN),
            PollFd::new(end.as_fd(), PollFlags::POLLIN),
        ];
        match poll(&mut sources, PollTimeout::NONE) {
            Ok(_) | Err(Errno::EINTR) => {}
            Err(error) => return Err(error.into()),
        }
        if sources[1].any() == Some(true) {
            if !drain(&mut end) {
                return Ok(());
            }
            for word in orders.try_iter() {
                bus.say(&word)?;
            }
        }
    }
}

struct Bus {
    conn: RpcConn,
    /// The number of the next notification.
    next: u32,
}

impl Bus {
    fn send(&mut self, message: &mut MarshalledMessage) -> Result<u32, Error> {
        let sent = self.conn.send_message(message)?;
        Ok(sent.write_all().map_err(|(_, error)| error)?)
    }

    fn take_name(&mut self) -> Result<(), Error> {
        for attempt in 1.. {
            let serial = self.send(&mut standard_messages::request_name(NAME, DO_NOT_QUEUE))?;
            let answer = self.conn.wait_response(serial, ANSWER)?;
            let result: u32 = answer.body.parser().get()?;
            // It is ours now, or was before.
            if [1, 4].contains(&result) {
                return Ok(());
            }
            if attempt == ATTEMPTS {
                break;
            }
            std::thread::sleep(AGAIN);
        }
        Err("another program shows them".into())
    }

    fn say(&mut self, word: &Word) -> Result<(), Error> {
        let signal = |name: &str| MessageBuilder::new().signal(NAME, name, PATH).build();
        let mut message = match word {
            Word::Closed(id, reason) => {
                let mut message = signal("NotificationClosed");
                message.body.push_param2(*id, *reason as u32)?;
                message
            }
            Word::Chosen(id, key) => {
                let mut message = signal("ActionInvoked");
                message.body.push_param2(*id, key.as_str())?;
                message
            }
        };
        self.send(&mut message)?;
        Ok(())
    }

    fn called(&mut self, call: &MarshalledMessage) -> Result<Option<News>, Error> {
        let header = &call.dynheader;
        let mut answer = header.make_response();
        let member = header.member.as_deref().unwrap_or_default();
        let mut news = None;
        match (header.interface.as_deref().unwrap_or(NAME), member) {
            (NAME, "Notify") => {
                let Ok(mut notice) = read(call) else {
                    self.refuse(header, "InvalidArgs")?;
                    return Ok(None);
                };
                if notice.id == 0 {
                    notice.id = self.next;
                }
                // Never the number of one that was replaced, and never zero.
                self.next = self.next.max(notice.id).checked_add(1).unwrap_or(1);
                answer.body.push_param(notice.id)?;
                news = Some(News::Come(Box::new(notice)));
            }
            (NAME, "CloseNotification") => {
                let Ok(id) = call.body.parser().get::<u32>() else {
                    self.refuse(header, "InvalidArgs")?;
                    return Ok(None);
                };
                news = Some(News::Gone(id));
            }
            (NAME, "GetCapabilities") => {
                let can = ["actions", "body", "icon-static", "persistence"];
                answer.body.push_param(can.as_slice())?;
            }
            (NAME, "GetServerInformation") => {
                let version = oneros_core::VERSION;
                answer
                    .body
                    .push_param4("oneros-panel", "OnerOS", version, "1.2")?;
            }
            ("org.freedesktop.DBus.Introspectable", "Introspect") => {
                answer.body.push_param(DESCRIPTION)?;
            }
            ("org.freedesktop.DBus.Peer", "Ping") => {}
            _ => {
                self.refuse(header, "UnknownMethod")?;
                return Ok(None);
            }
        }
        self.send(&mut answer)?;
        Ok(news)
    }

    fn refuse(&mut self, header: &DynamicHeader, problem: &str) -> Result<(), Error> {
        let serial = self.conn.alloc_serial();
        let name = format!("org.freedesktop.DBus.Error.{problem}");
        let to = (header.serial.unwrap_or_default(), header.sender.as_deref());
        let message = refusal(to, &name, serial);
        // SAFETY: the connection outlives this borrow.
        let bus = unsafe { BorrowedFd::borrow_raw(self.conn.conn().as_raw_fd()) };
        // Everything before it has been sent completely.
        let mut rest = message.as_slice();
        while !rest.is_empty() {
            match nix::unistd::write(bus, rest) {
                Ok(count) => rest = &rest[count..],
                Err(Errno::EINTR) => {}
                Err(Errno::EAGAIN) => {
                    let mut bus = [PollFd::new(bus, PollFlags::POLLOUT)];
                    poll(&mut bus, PollTimeout::NONE)?;
                }
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }
}

/// A picture inside a message.
struct Raw<'buf> {
    size: (i32, i32),
    stride: i32,
    bits: i32,
    channels: i32,
    data: &'buf [u8],
}

impl Signature for Raw<'_> {
    fn signature() -> signature::Type {
        // Always valid, which a test checks.
        let mut types = signature::Type::parse_description("(iiibiiay)").unwrap_or_default();
        types.pop().unwrap_or_else(i32::signature)
    }

    fn alignment() -> usize {
        8
    }

    fn sig_str(text: &mut SignatureBuffer) {
        text.push_static("(iiibiiay)");
    }

    fn has_sig(signature: &str) -> bool {
        signature == "(iiibiiay)"
    }
}

impl<'buf, 'fds> Unmarshal<'buf, 'fds> for Raw<'buf> {
    fn unmarshal(ctx: &mut UnmarshalContext<'fds, 'buf>) -> UnmarshalResult<Self> {
        fn next<'buf, 'fds, T: Unmarshal<'buf, 'fds>>(
            ctx: &mut UnmarshalContext<'fds, 'buf>,
        ) -> Result<T, UnmarshalError> {
            ctx.align_to(T::alignment())?;
            Ok(T::unmarshal(ctx)?.1)
        }
        let start = ctx.offset;
        ctx.align_to(8)?;
        let size = (next(ctx)?, next(ctx)?);
        let stride = next(ctx)?;
        // The number of channels says the same.
        next::<bool>(ctx)?;
        let raw = Self {
            size,
            stride,
            bits: next(ctx)?,
            channels: next(ctx)?,
            data: next(ctx)?,
        };
        Ok((ctx.offset - start, raw))
    }
}

impl Raw<'_> {
    fn picture(&self) -> Option<Pixmap> {
        let size = (self.size.0.try_into().ok()?, self.size.1.try_into().ok()?);
        let (stride, channels) = (self.stride.try_into().ok()?, self.channels.try_into().ok()?);
        if self.bits != 8 {
            return None;
        }
        let image = oneros_image::raw(size, stride, channels, self.data, PICTURE);
        image.ok().map(|image| image.small)
    }
}

/// What a name of a picture stands for: a file, or an icon of the theme.
enum Named {
    File(PathBuf),
    Icon(String),
}

fn named(name: &str) -> Option<Named> {
    if name.is_empty() || name.len() > 4096 {
        None
    } else if name.starts_with("file:") {
        from_uri(name).map(Named::File)
    } else if name.starts_with('/') {
        Some(Named::File(name.into()))
    } else {
        // It must not lead out of the folders of the theme.
        let harmless = name.len() <= LONGEST_NAME && !name.contains('/');
        harmless.then(|| Named::Icon(name.to_owned()))
    }
}

fn load(path: &PathBuf) -> Option<Pixmap> {
    // Opening something else, such as a pipe, could take forever.
    let is_file = std::fs::metadata(path).is_ok_and(|about| about.is_file());
    let image = is_file.then(|| oneros_image::load(path, PICTURE).ok())??;
    Some(image.small)
}

fn read(call: &MarshalledMessage) -> Result<Notice, Error> {
    let mut parser = call.body.parser();
    let (app, id, icon) = parser.get3::<&str, u32, &str>()?;
    let (title, body, actions) = parser.get3::<&str, &str, Vec<&str>>()?;
    let hints: HashMap<&str, Variant<'_, '_>> = parser.get()?;
    let time: i32 = parser.get()?;
    let text = |name: &str| hints.get(name)?.get::<&str>().ok();
    let flag = |name: &str| hints.get(name).and_then(|h| h.get::<bool>().ok()) == Some(true);

    let mut notice = Notice {
        id,
        app: line(app, LONGEST_NAME),
        entry: text("desktop-entry").map(|name| line(name, LONGEST_NAME)),
        title: line(title, LONGEST_TITLE),
        body: plain(body),
        urgency: match hints.get("urgency").and_then(|hint| hint.get::<u8>().ok()) {
            Some(0) => Urgency::Low,
            Some(2) => Urgency::Critical,
            _ => Urgency::Normal,
        },
        stay: match time {
            0 => Stay::Always,
            1.. => Stay::For(Duration::from_millis(time.unsigned_abs().into())),
            _ => Stay::Usual,
        },
        transient: flag("transient"),
        resident: flag("resident"),
        ..Notice::default()
    };
    for [key, name] in actions.as_chunks::<2>().0 {
        if *key == OPEN {
            notice.opens = true;
        } else if notice.buttons.len() < MOST_BUTTONS && key.len() <= LONGEST_NAME {
            notice.buttons.push(((*key).to_owned(), line(name, 60)));
        }
    }
    // In the order of the specification; the last two are names of old versions.
    let mut picture = ["image-data", "image_data"]
        .iter()
        .find_map(|name| hints.get(name)?.get::<Raw<'_>>().ok()?.picture());
    let names = [text("image-path"), text("image_path"), Some(icon)];
    for name in names.into_iter().flatten() {
        if picture.is_some() || notice.icon.is_some() {
            break;
        }
        match named(name) {
            Some(Named::File(path)) => picture = load(&path),
            Some(Named::Icon(name)) => notice.icon = Some(name),
            None => {}
        }
    }
    if picture.is_none() && notice.icon.is_none() {
        let old = hints
            .get("icon_data")
            .and_then(|hint| hint.get::<Raw<'_>>().ok());
        picture = old.and_then(|old| old.picture());
    }
    notice.picture = picture.map(Arc::new);
    Ok(notice)
}

/// Text of others for one line.
fn line(text: &str, longest: usize) -> String {
    let visible = |c: char| if c.is_control() { ' ' } else { c };
    let text: String = text.chars().take(longest).map(visible).collect();
    text.trim().to_owned()
}

/// A text without the markup that some programs send although we do not offer
/// to show it. What only looks similar stays.
fn plain(text: &str) -> String {
    const TAGS: [&str; 6] = ["b", "i", "u", "a", "img", "br"];
    const NAMES: [(&str, char); 6] = [
        ("&lt;", '<'),
        ("&gt;", '>'),
        ("&quot;", '"'),
        ("&apos;", '\''),
        ("&#39;", '\''),
        ("&amp;", '&'),
    ];
    let mut plain = String::new();
    let mut rest = text;
    let mut count = 0;
    while let Some(next) = rest.chars().next() {
        if count == LONGEST_BODY {
            break;
        }
        if next == '<'
            && let Some(end) = rest.find('>')
        {
            let inside = rest[1..end].trim_start_matches('/');
            let name = inside.split([' ', '/']).next().unwrap_or_default();
            if TAGS.contains(&name.to_ascii_lowercase().as_str()) {
                if name.eq_ignore_ascii_case("br") {
                    plain.push('\n');
                }
                rest = &rest[end + 1..];
                continue;
            }
        }
        let known = NAMES.iter().find(|name| rest.starts_with(name.0));
        let (length, letter) = known.map_or((next.len_utf8(), next), |k| (k.0.len(), k.1));
        if letter == '\n' || !letter.is_control() {
            plain.push(letter);
            count += 1;
        }
        rest = &rest[length..];
    }
    plain.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustbus::Marshal;
    use rustbus::wire::marshal::MarshalContext;

    impl Marshal for Raw<'_> {
        fn marshal(
            &self,
            ctx: &mut MarshalContext<'_, '_>,
        ) -> Result<(), rustbus::wire::errors::MarshalError> {
            ctx.align_to(8);
            self.size.0.marshal(ctx)?;
            self.size.1.marshal(ctx)?;
            self.stride.marshal(ctx)?;
            (self.channels == 4).marshal(ctx)?;
            self.bits.marshal(ctx)?;
            self.channels.marshal(ctx)?;
            self.data.marshal(ctx)
        }
    }

    #[derive(Clone, Copy)]
    enum Hint<'a> {
        Byte(u8),
        Flag(bool),
        Text(&'a str),
        Picture(&'a [u8]),
    }

    impl Signature for Hint<'_> {
        fn signature() -> signature::Type {
            <Variant<'_, '_> as Signature>::signature()
        }
        fn alignment() -> usize {
            1
        }
        fn sig_str(text: &mut SignatureBuffer) {
            text.push_static("v");
        }
        fn has_sig(signature: &str) -> bool {
            signature == "v"
        }
    }

    impl Marshal for Hint<'_> {
        fn marshal(
            &self,
            ctx: &mut MarshalContext<'_, '_>,
        ) -> Result<(), rustbus::wire::errors::MarshalError> {
            match *self {
                Self::Byte(v) => v.marshal_as_variant(ctx),
                Self::Flag(v) => v.marshal_as_variant(ctx),
                Self::Text(v) => v.marshal_as_variant(ctx),
                Self::Picture(data) => Raw {
                    size: (2, 2),
                    stride: 6,
                    bits: 8,
                    channels: 3,
                    data,
                }
                .marshal_as_variant(ctx),
            }
        }
    }

    fn call(icon: &str, body: &str, hints: &[(&str, Hint<'_>)], time: i32) -> MarshalledMessage {
        let mut call = MessageBuilder::new().call("Notify").on(PATH).build();
        call.body.push_param3("poczta", 0_u32, icon).unwrap();
        let actions = ["default", "Otwórz", "later", "Później", "odd"];
        call.body
            .push_param3("Tytuł\nw liniach", body, actions.as_slice())
            .unwrap();
        let hints: HashMap<&str, Hint<'_>> = hints.iter().copied().collect();
        call.body.push_param(&hints).unwrap();
        call.body.push_param(time).unwrap();
        call
    }

    #[test]
    fn notifications_are_understood() {
        let hints = [
            ("urgency", Hint::Byte(2)),
            ("transient", Hint::Flag(true)),
            ("desktop-entry", Hint::Text("org.example.Mail")),
            ("unknown", Hint::Text("?")),
        ];
        let notice = read(&call("mail-unread", "a <b>b</b> &amp; c", &hints, -1)).unwrap();
        assert_eq!(notice.title, "Tytuł w liniach");
        assert_eq!(notice.body, "a b & c");
        assert_eq!(notice.urgency, Urgency::Critical);
        assert_eq!(notice.stay, Stay::Usual);
        assert_eq!(notice.entry.as_deref(), Some("org.example.Mail"));
        assert_eq!(notice.icon.as_deref(), Some("mail-unread"));
        assert!(notice.transient && !notice.resident && notice.opens);
        assert_eq!(notice.buttons, [("later".to_owned(), "Później".to_owned())]);
        assert_eq!(read(&call("", "", &[], 0)).unwrap().stay, Stay::Always);
        // Of another type than it should have.
        let notice = read(&call("", "", &[("urgency", Hint::Text("2"))], 50)).unwrap();
        assert_eq!(notice.urgency, Urgency::Normal);
        assert_eq!(notice.stay, Stay::For(Duration::from_millis(50)));
        let empty = MessageBuilder::new().call("Notify").on(PATH).build();
        assert!(read(&empty).is_err());
    }

    #[test]
    fn pictures_come_with_the_message_or_from_files() {
        let rows = [255, 0, 0, 255, 0, 0, 0, 0, 255, 0, 0, 255];
        let hints = [("image-data", Hint::Picture(&rows))];
        let notice = read(&call("mail", "", &hints, -1)).unwrap();
        assert!(notice.icon.is_none(), "the picture comes first");
        let picture = notice.picture.unwrap();
        assert_eq!((picture.width(), picture.height()), (2, 2));
        assert_eq!(picture.data()[..4], [255, 0, 0, 255]);
        // One that ends early.
        let hints = [("image-data", Hint::Picture(&rows[..7]))];
        let notice = read(&call("mail", "", &hints, -1)).unwrap();
        assert!(notice.picture.is_none() && notice.icon.is_some());
        // Neither devices nor names that lead elsewhere.
        for name in ["/dev/zero", "/nowhere", "../../secret", ""] {
            let notice = read(&call(name, "", &[], -1)).unwrap();
            assert!(notice.picture.is_none() && notice.icon.is_none(), "{name}");
        }
    }

    #[test]
    fn only_markup_is_left_out() {
        assert_eq!(plain("1 < 2 > 0 & <x>"), "1 < 2 > 0 & <x>");
        assert_eq!(plain(r#"<a href="x">y</a><br/>&lt;b&gt;"#), "y\n<b>");
        assert_eq!(plain("a\u{7}\r\nb<"), "a\nb<");
        assert_eq!(plain("&amp;lt;"), "&lt;");
        assert_eq!(plain(&"ż".repeat(5000)).chars().count(), LONGEST_BODY);
    }
}
