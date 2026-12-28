//! The tray: icons that programs show in the panel, through
//! `org.kde.StatusNotifierItem` and `com.canonical.dbusmenu`. The shell is both
//! the watcher, where programs register, and the host, which shows them.
//!
//! No program is waited for: answers are taken when they come.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use oneros_draw::Pixmap;
use rustbus::message_builder::{MarshalledMessage, MessageType};
use rustbus::params::{validate_busname, validate_object_path};
use rustbus::wire::ObjectPath;
use rustbus::wire::errors::UnmarshalError;
use rustbus::wire::marshal::traits::SignatureBuffer;
use rustbus::wire::unmarshal::traits::Variant;
use rustbus::wire::unmarshal::{UnmarshalContext, UnmarshalResult};
use rustbus::{MessageBuilder, Signature, Unmarshal, signature, standard_messages};

use crate::post::line;
use crate::service::{Bus, End, Error, Line};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU: &str = "com.canonical.dbusmenu";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const DAEMON: &str = "org.freedesktop.DBus";
/// Programs cannot fill the panel, the memory or a menu without end.
const MOST_ITEMS: usize = 32;
const MOST_WAITING: usize = 128;
const MOST_CHOICES: usize = 300;
const DEEPEST: usize = 6;
const LONGEST: usize = 120;
/// Some programs change their icon many times in a second.
const PAUSE: Duration = Duration::from_millis(250);
/// Pixels of a picture that is enough for a double scale.
const PICTURE: u32 = 48;
const DESCRIPTION: &str = r#"<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd">
<node><interface name="org.kde.StatusNotifierWatcher">
<method name="RegisterStatusNotifierItem"><arg type="s" direction="in"/></method>
<method name="RegisterStatusNotifierHost"><arg type="s" direction="in"/></method>
<property name="RegisteredStatusNotifierItems" type="as" access="read"/>
<property name="IsStatusNotifierHostRegistered" type="b" access="read"/>
<property name="ProtocolVersion" type="i" access="read"/>
<signal name="StatusNotifierItemRegistered"><arg type="s"/></signal>
<signal name="StatusNotifierItemUnregistered"><arg type="s"/></signal>
<signal name="StatusNotifierHostRegistered"/>
</interface></node>"#;

/// An icon in the panel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    pub key: u32,
    pub title: String,
    /// The name of an icon in the theme, or the path of a file.
    pub icon: Option<String>,
    pub picture: Option<Arc<Pixmap>>,
    /// It wants to be looked at.
    pub urgent: bool,
}

/// An entry in the menu of a program.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    pub id: i32,
    pub label: String,
    pub enabled: bool,
    /// Only a line between others.
    pub line: bool,
    /// Whether it is switched on, for those that can be.
    pub checked: Option<bool>,
    pub inside: Vec<Choice>,
}

#[derive(Debug)]
pub enum News {
    /// All icons, in the order in which they came.
    Icons(Vec<Shown>),
    /// The menu that was asked for.
    Menu(u32, Vec<Choice>),
}

/// Where the pointer is on the screen.
pub type At = (i32, i32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    Use(u32, At),
    UseOther(u32, At),
    Menu(u32, At),
    Scroll(u32, i32),
    /// An entry of the menu, by its number.
    Choose(u32, i32),
}

pub type Tray = Line<Word, News>;

pub fn listen() -> std::io::Result<Tray> {
    Line::start("tray", "icons of programs", work)
}

struct Item {
    key: u32,
    /// Where calls go, and the unique name of that program.
    name: String,
    owner: String,
    path: String,
    menu: Option<String>,
    /// A click opens the menu.
    only_menu: bool,
    /// `None` until it has told, or while it does not want to be seen.
    shown: Option<Shown>,
    /// An answer is on the way.
    asking: bool,
    /// Ask at this time.
    ask: Option<Instant>,
}

impl Item {
    /// How others know it.
    fn service(&self) -> String {
        format!("{}{}", self.name, self.path)
    }

    fn call(&self, member: &str) -> MarshalledMessage {
        call(&self.name, &self.path, ITEM, member)
    }
}

/// What an answer is for.
enum Asked {
    Owner {
        name: String,
        path: String,
    },
    Look(u32),
    /// Its menu is ready to be read.
    Ready(u32),
    Menu(u32),
    /// If it refuses, it only has a menu.
    Use(u32, At),
}

struct Service {
    bus: Bus,
    items: Vec<Item>,
    next: u32,
    waiting: HashMap<u32, Asked>,
    told: Vec<Shown>,
}

fn call(to: &str, path: &str, interface: &str, member: &str) -> MarshalledMessage {
    let call = MessageBuilder::new().call(member);
    call.on(path).at(to).with_interface(interface).build()
}

fn work(end: &End<Word, News>) -> Result<(), Error> {
    let mut service = Service {
        bus: Bus::open()?,
        items: Vec::new(),
        next: 1,
        waiting: HashMap::new(),
        told: Vec::new(),
    };
    service.bus.take_name(WATCHER)?;
    service.announce("StatusNotifierHostRegistered", None)?;
    loop {
        service.bus.read()?;
        while let Some(call) = service.bus.conn.try_get_call() {
            service.called(&call)?;
        }
        while let Some(signal) = service.bus.conn.try_get_signal() {
            service.heard(&signal)?;
        }
        let answered: Vec<u32> = service.waiting.keys().copied().collect();
        for serial in answered {
            if let Some(answer) = service.bus.conn.try_get_response(serial)
                && let Some(asked) = service.waiting.remove(&serial)
                && let Some(news) = service.answered(asked, &answer)?
                && !end.tell(news)
            {
                return Ok(());
            }
        }
        let rest = service.ask_again()?;
        let icons: Vec<Shown> = service
            .items
            .iter()
            .filter_map(|i| i.shown.clone())
            .collect();
        if icons != service.told {
            service.told.clone_from(&icons);
            if !end.tell(News::Icons(icons)) {
                return Ok(());
            }
        }
        if service.bus.wait(end, rest)? {
            let Some(words) = end.orders() else {
                return Ok(());
            };
            for word in words {
                service.obey(word)?;
            }
        }
    }
}

impl Service {
    fn announce(&mut self, name: &str, item: Option<&str>) -> Result<(), Error> {
        let mut signal = MessageBuilder::new()
            .signal(WATCHER, name, WATCHER_PATH)
            .build();
        if let Some(item) = item {
            signal.body.push_param(item)?;
        }
        self.bus.send(&mut signal)?;
        Ok(())
    }

    fn ask(&mut self, message: &mut MarshalledMessage, asked: Asked) -> Result<(), Error> {
        // Those that never answer must not add up.
        if self.waiting.len() < MOST_WAITING {
            let serial = self.bus.send(message)?;
            self.waiting.insert(serial, asked);
        }
        Ok(())
    }

    fn called(&mut self, call: &MarshalledMessage) -> Result<(), Error> {
        let header = &call.dynheader;
        let mut answer = header.make_response();
        let member = header.member.as_deref().unwrap_or_default();
        match (header.interface.as_deref().unwrap_or(WATCHER), member) {
            (WATCHER, "RegisterStatusNotifierItem") => {
                let sender = header.sender.as_deref().unwrap_or_default();
                let named = call.body.parser().get::<&str>().ok();
                let Some((name, path)) = named.and_then(|text| place(text, sender)) else {
                    return self.bus.refuse(header, "InvalidArgs");
                };
                let mut question =
                    self::call(DAEMON, "/org/freedesktop/DBus", DAEMON, "GetNameOwner");
                question.body.push_param(name.as_str())?;
                self.ask(&mut question, Asked::Owner { name, path })?;
            }
            // We are the only one that shows them.
            (WATCHER, "RegisterStatusNotifierHost") | ("org.freedesktop.DBus.Peer", "Ping") => {}
            (PROPERTIES, "GetAll") => {
                let items: Vec<String> = self.items.iter().map(Item::service).collect();
                answer.body.push_param(properties(&items))?;
            }
            (PROPERTIES, "Get") => {
                let name = call.body.parser().get2::<&str, &str>();
                let items: Vec<String> = self.items.iter().map(Item::service).collect();
                let mut all = properties(&items);
                let Some(value) = name.ok().and_then(|(_, name)| all.remove(name)) else {
                    return self.bus.refuse(header, "InvalidArgs");
                };
                answer.body.push_param(value)?;
            }
            ("org.freedesktop.DBus.Introspectable", "Introspect") => {
                answer.body.push_param(DESCRIPTION)?;
            }
            _ => return self.bus.refuse(header, "UnknownMethod"),
        }
        self.bus.send(&mut answer)?;
        Ok(())
    }

    fn rules(owner: &str) -> [String; 2] {
        [
            format!("type='signal',sender='{owner}',interface='{ITEM}'"),
            format!("type='signal',sender='{DAEMON}',member='NameOwnerChanged',arg0='{owner}'"),
        ]
    }

    fn add(&mut self, name: String, owner: String, path: String) -> Result<(), Error> {
        let known = |item: &Item| item.owner == owner && item.path == path;
        if let Some(item) = self.items.iter_mut().find(|item| known(item)) {
            item.ask = Some(Instant::now());
            return Ok(());
        }
        if self.items.len() >= MOST_ITEMS {
            return Ok(());
        }
        // Several icons of one program share these; the bus counts them.
        for rule in Self::rules(&owner) {
            self.bus
                .send_only(&mut standard_messages::add_match(&rule))?;
        }
        let item = Item {
            key: self.next,
            name,
            owner,
            path,
            menu: None,
            only_menu: false,
            shown: None,
            asking: false,
            ask: Some(Instant::now()),
        };
        self.next = self.next.wrapping_add(1);
        let service = item.service();
        self.items.push(item);
        self.announce("StatusNotifierItemRegistered", Some(&service))
    }

    /// The program has ended.
    fn remove(&mut self, owner: &str) -> Result<(), Error> {
        while let Some(at) = self.items.iter().position(|item| item.owner == owner) {
            let item = self.items.remove(at);
            for rule in Self::rules(owner) {
                self.bus
                    .send_only(&mut standard_messages::remove_match(&rule))?;
            }
            self.announce("StatusNotifierItemUnregistered", Some(&item.service()))?;
        }
        Ok(())
    }

    fn heard(&mut self, signal: &MarshalledMessage) -> Result<(), Error> {
        let header = &signal.dynheader;
        let sender = header.sender.as_deref().unwrap_or_default();
        match header.interface.as_deref() {
            Some(DAEMON) if sender == DAEMON => {
                if header.member.as_deref() == Some("NameOwnerChanged")
                    && let Ok((name, _, "")) = signal.body.parser().get3::<&str, &str, &str>()
                {
                    self.remove(name)?;
                }
            }
            Some(ITEM) => {
                let path = header.object.as_deref().unwrap_or_default();
                let known = |item: &&mut Item| item.owner == sender && item.path == path;
                if let Some(item) = self.items.iter_mut().find(known) {
                    // Several of them often come together.
                    item.ask.get_or_insert_with(|| Instant::now() + PAUSE);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Ask those that changed. Returns when to do it again.
    fn ask_again(&mut self) -> Result<Option<Duration>, Error> {
        let now = Instant::now();
        let mut due = Vec::new();
        for item in &mut self.items {
            if !item.asking && item.ask.is_some_and(|at| at <= now) {
                item.ask = None;
                item.asking = true;
                due.push((item.key, call(&item.name, &item.path, PROPERTIES, "GetAll")));
            }
        }
        for (key, mut question) in due {
            question.body.push_param(ITEM)?;
            self.ask(&mut question, Asked::Look(key))?;
        }
        let open = self.items.iter().filter(|item| !item.asking);
        let next = open.filter_map(|item| item.ask).min();
        Ok(next.map(|at| at.saturating_duration_since(now)))
    }

    fn item(&mut self, key: u32) -> Option<&mut Item> {
        self.items.iter_mut().find(|item| item.key == key)
    }

    fn ask_for_menu(&mut self, key: u32, at: At) -> Result<(), Error> {
        let Some(item) = self.item(key) else {
            return Ok(());
        };
        let Some(menu) = &item.menu else {
            // It draws a menu of its own.
            let mut message = item.call("ContextMenu");
            message.body.push_param2(at.0, at.1)?;
            return self.bus.send_only(&mut message);
        };
        let mut question = call(&item.name, menu, MENU, "AboutToShow");
        question.body.push_param(0_i32)?;
        self.ask(&mut question, Asked::Ready(key))
    }

    fn obey(&mut self, word: Word) -> Result<(), Error> {
        let (Word::Use(key, _)
        | Word::UseOther(key, _)
        | Word::Menu(key, _)
        | Word::Scroll(key, _)
        | Word::Choose(key, _)) = word;
        let Some(item) = self.item(key) else {
            return Ok(());
        };
        match word {
            Word::Use(_, at) if item.only_menu => self.ask_for_menu(key, at),
            Word::Use(_, at) => {
                let mut message = item.call("Activate");
                message.body.push_param2(at.0, at.1)?;
                self.ask(&mut message, Asked::Use(key, at))
            }
            Word::UseOther(_, at) => {
                let mut message = item.call("SecondaryActivate");
                message.body.push_param2(at.0, at.1)?;
                self.bus.send_only(&mut message)
            }
            Word::Menu(_, at) => self.ask_for_menu(key, at),
            Word::Scroll(_, by) => {
                let mut message = item.call("Scroll");
                message.body.push_param2(by, "vertical")?;
                self.bus.send_only(&mut message)
            }
            Word::Choose(_, id) => {
                let Some(menu) = &item.menu else {
                    return Ok(());
                };
                let mut message = call(&item.name, menu, MENU, "Event");
                message.body.push_param2(id, "clicked")?;
                message.body.push_variant(0_i32)?;
                message.body.push_param(0_u32)?;
                self.bus.send_only(&mut message)
            }
        }
    }

    fn answered(
        &mut self,
        asked: Asked,
        answer: &MarshalledMessage,
    ) -> Result<Option<News>, Error> {
        let fine = answer.typ == MessageType::Reply;
        match asked {
            Asked::Owner { name, path } => {
                if fine && let Ok(owner) = answer.body.parser().get::<&str>() {
                    self.add(name, owner.to_owned(), path)?;
                }
            }
            Asked::Look(key) => {
                if let Some(item) = self.item(key) {
                    item.asking = false;
                    // One that stops answering keeps its icon.
                    if fine && let Ok(all) = answer.body.parser().get::<Properties<'_, '_>>() {
                        item.menu = text(&all, "Menu").filter(|path| {
                            // Some name this if they have none.
                            path != "/NO_DBUSMENU" && path != "/"
                        });
                        item.only_menu = flag(&all, "ItemIsMenu") == Some(true);
                        item.shown = look(key, &all);
                    }
                }
            }
            // It may refuse because it does not know the question.
            Asked::Ready(key) => {
                if let Some(item) = self.item(key)
                    && let Some(menu) = &item.menu
                {
                    let mut question = call(&item.name, menu, MENU, "GetLayout");
                    let all: &[&str] = &[];
                    question.body.push_param3(0_i32, -1_i32, all)?;
                    self.ask(&mut question, Asked::Menu(key))?;
                }
            }
            Asked::Menu(key) => {
                if fine && let Ok((_, root)) = answer.body.parser().get2::<u32, Node<'_, '_>>() {
                    let mut left = MOST_CHOICES;
                    return Ok(Some(News::Menu(key, choices(&root, DEEPEST, &mut left))));
                }
            }
            Asked::Use(key, at) if !fine => self.ask_for_menu(key, at)?,
            Asked::Use(..) => {}
        }
        Ok(None)
    }
}

/// Where the item is, from what a program registers: its path, or the name of a
/// service.
fn place(text: &str, sender: &str) -> Option<(String, String)> {
    let (name, path) = if text.starts_with('/') {
        (sender, text)
    } else {
        (text, ITEM_PATH)
    };
    let fine = validate_busname(name).is_ok() && validate_object_path(path).is_ok();
    fine.then(|| (name.to_owned(), path.to_owned()))
}

/// A value of ours, inside a variant.
enum Value<'a> {
    Yes,
    Version,
    Items(&'a [String]),
}

impl Signature for Value<'_> {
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

impl rustbus::Marshal for Value<'_> {
    fn marshal(
        &self,
        ctx: &mut rustbus::wire::marshal::MarshalContext<'_, '_>,
    ) -> Result<(), rustbus::wire::errors::MarshalError> {
        match self {
            Self::Yes => true.marshal_as_variant(ctx),
            Self::Version => 0_i32.marshal_as_variant(ctx),
            Self::Items(items) => items.marshal_as_variant(ctx),
        }
    }
}

fn properties(items: &[String]) -> HashMap<&'static str, Value<'_>> {
    HashMap::from([
        ("IsStatusNotifierHostRegistered", Value::Yes),
        ("ProtocolVersion", Value::Version),
        ("RegisteredStatusNotifierItems", Value::Items(items)),
    ])
}

type Properties<'buf, 'fds> = HashMap<&'buf str, Variant<'fds, 'buf>>;

/// A text or the path of an object, unless it is empty.
fn text(all: &Properties<'_, '_>, name: &str) -> Option<String> {
    let value = all.get(name)?;
    let text = value.get::<&str>().map(str::to_owned);
    let path = || {
        value
            .get::<ObjectPath<&str>>()
            .map(|p| p.as_ref().to_owned())
    };
    text.or_else(|_| path())
        .ok()
        .filter(|text| !text.is_empty())
}

fn flag(all: &Properties<'_, '_>, name: &str) -> Option<bool> {
    all.get(name)?.get().ok()
}

fn number(all: &Properties<'_, '_>, name: &str) -> Option<i32> {
    all.get(name)?.get().ok()
}

/// Width, height and pixels: alpha, red, green and blue.
type Raw<'buf> = (i32, i32, &'buf [u8]);

/// The smallest that is large enough, or else the largest.
fn picture(all: &Properties<'_, '_>, name: &str) -> Option<Arc<Pixmap>> {
    let mut list = all.get(name)?.get::<Vec<Raw<'_>>>().ok()?;
    list.sort_by_key(|(width, ..)| *width);
    let enough = |raw: &&Raw<'_>| raw.0 >= PICTURE as i32;
    let (width, height, data) = *list.iter().find(enough).or(list.last())?;
    let size = (width.try_into().ok()?, height.try_into().ok()?);
    let stride = usize::try_from(width).ok()?.checked_mul(4)?;
    // Far more than any icon needs.
    if data.len() > 4 * 512 * 512 {
        return None;
    }
    let pixels = data.as_chunks::<4>().0.iter();
    let data: Vec<u8> = pixels.flat_map(|[a, r, g, b]| [*r, *g, *b, *a]).collect();
    let image = oneros_image::raw(size, stride, 4, &data, PICTURE).ok()?;
    Some(Arc::new(image.small))
}

fn look(key: u32, all: &Properties<'_, '_>) -> Option<Shown> {
    let status = text(all, "Status").unwrap_or_default();
    if status == "Passive" {
        return None;
    }
    let urgent = status == "NeedsAttention";
    let folder = text(all, "IconThemePath").map(PathBuf::from);
    let icon = |name: &str| {
        let name = text(all, name).filter(|name| name.len() <= 4096)?;
        let own = folder.as_deref().and_then(|folder| own_icon(folder, &name));
        Some(own.unwrap_or(name))
    };
    let title = text(all, "Title").or_else(|| text(all, "Id"));
    let (mut name, mut pixels) = (None, None);
    if urgent {
        name = icon("AttentionIconName");
        pixels = picture(all, "AttentionIconPixmap");
    }
    if name.is_none() && pixels.is_none() {
        name = icon("IconName");
        pixels = picture(all, "IconPixmap");
    }
    Some(Shown {
        key,
        title: line(&title.unwrap_or_default(), LONGEST),
        icon: name,
        picture: pixels,
        urgent,
    })
}

/// The file of an icon that a program brings along, either right in its folder or
/// in one that is made like a theme.
fn own_icon(folder: &Path, name: &str) -> Option<String> {
    if !folder.is_absolute() || name.contains('/') {
        return None;
    }
    let files = [format!("{name}.svg"), format!("{name}.png")];
    let within = |folder: &Path| {
        let mut paths = files.iter().map(|file| folder.join(file));
        paths.find(|path| path.is_file())
    };
    let themed = || {
        let sizes = std::fs::read_dir(folder.join("hicolor")).ok()?;
        let mut kinds = sizes
            .flatten()
            .take(32)
            .flat_map(|size| ["status", "apps", "panel"].map(|kind| size.path().join(kind)));
        kinds.find_map(|kind| within(&kind))
    };
    let found = within(folder).or_else(themed)?;
    found.into_os_string().into_string().ok()
}

/// An entry as it comes: number, properties and what is inside.
struct Node<'buf, 'fds> {
    id: i32,
    all: Properties<'buf, 'fds>,
    inside: Vec<Variant<'fds, 'buf>>,
}

impl Signature for Node<'_, '_> {
    fn signature() -> signature::Type {
        // Always valid, which a test checks.
        let mut types = signature::Type::parse_description("(ia{sv}av)").unwrap_or_default();
        types.pop().unwrap_or_else(i32::signature)
    }

    fn alignment() -> usize {
        8
    }

    fn sig_str(text: &mut SignatureBuffer) {
        text.push_static("(ia{sv}av)");
    }

    fn has_sig(signature: &str) -> bool {
        signature == "(ia{sv}av)"
    }
}

impl<'buf, 'fds> Unmarshal<'buf, 'fds> for Node<'buf, 'fds> {
    fn unmarshal(ctx: &mut UnmarshalContext<'fds, 'buf>) -> UnmarshalResult<Self> {
        fn next<'buf, 'fds, T: Unmarshal<'buf, 'fds>>(
            ctx: &mut UnmarshalContext<'fds, 'buf>,
        ) -> Result<T, UnmarshalError> {
            ctx.align_to(T::alignment())?;
            Ok(T::unmarshal(ctx)?.1)
        }
        let start = ctx.offset;
        ctx.align_to(8)?;
        let node = Self {
            id: next(ctx)?,
            all: next(ctx)?,
            inside: next(ctx)?,
        };
        Ok((ctx.offset - start, node))
    }
}

/// What is inside an entry and can be seen, `left` entries at most in all.
fn choices(node: &Node<'_, '_>, depth: usize, left: &mut usize) -> Vec<Choice> {
    let mut list: Vec<Choice> = Vec::new();
    for value in &node.inside {
        if *left == 0 || depth == 0 {
            break;
        }
        let Ok(node) = value.get::<Node<'_, '_>>() else {
            continue;
        };
        if flag(&node.all, "visible") == Some(false) {
            continue;
        }
        *left -= 1;
        let line = text(&node.all, "type").as_deref() == Some("separator");
        // Neither at the top nor two in a row.
        if line && list.last().is_none_or(|last| last.line) {
            continue;
        }
        let toggle = text(&node.all, "toggle-type").is_some();
        let on = number(&node.all, "toggle-state") == Some(1);
        list.push(Choice {
            id: node.id,
            label: label(&text(&node.all, "label").unwrap_or_default()),
            enabled: flag(&node.all, "enabled") != Some(false),
            line,
            checked: toggle.then_some(on),
            inside: choices(&node, depth - 1, left),
        });
    }
    if list.last().is_some_and(|last| last.line) {
        list.pop();
    }
    list
}

/// Without the underscore before the letter for the keyboard; two of them stand
/// for one.
fn label(text: &str) -> String {
    let mut label = String::new();
    let mut letters = text.chars();
    while let Some(letter) = letters.next() {
        if letter == '_' {
            label.extend(letters.next());
        } else {
            label.push(letter);
        }
    }
    self::line(&label, LONGEST)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use rustbus::Marshal;
    use rustbus::wire::errors::MarshalError;
    use rustbus::wire::marshal::MarshalContext;

    /// A value of any kind, inside a variant.
    #[derive(Clone)]
    pub enum Any {
        Text(&'static str),
        Path(&'static str),
        Flag(bool),
        Number(i32),
        Long(u32),
        Pixels(Vec<(i32, i32, Vec<u8>)>),
        Node(Entry),
    }

    #[derive(Clone)]
    pub struct Entry(i32, Vec<(&'static str, Any)>, Vec<Entry>);

    impl Signature for Any {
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

    impl Marshal for Any {
        fn marshal(&self, ctx: &mut MarshalContext<'_, '_>) -> Result<(), MarshalError> {
            match self {
                Self::Text(v) => v.marshal_as_variant(ctx),
                Self::Path(v) => ObjectPath::new(*v)?.marshal_as_variant(ctx),
                Self::Flag(v) => v.marshal_as_variant(ctx),
                Self::Number(v) => v.marshal_as_variant(ctx),
                Self::Long(v) => v.marshal_as_variant(ctx),
                Self::Pixels(v) => v.marshal_as_variant(ctx),
                Self::Node(v) => v.marshal_as_variant(ctx),
            }
        }
    }

    impl Signature for Entry {
        fn signature() -> signature::Type {
            Node::signature()
        }
        fn alignment() -> usize {
            8
        }
        fn sig_str(text: &mut SignatureBuffer) {
            Node::sig_str(text);
        }
        fn has_sig(signature: &str) -> bool {
            Node::has_sig(signature)
        }
    }

    impl Marshal for Entry {
        fn marshal(&self, ctx: &mut MarshalContext<'_, '_>) -> Result<(), MarshalError> {
            ctx.align_to(8);
            self.0.marshal(ctx)?;
            let all: HashMap<&str, Any> = self.1.iter().cloned().collect();
            all.marshal(ctx)?;
            let inside: Vec<Any> = self.2.iter().cloned().map(Any::Node).collect();
            inside.marshal(ctx)
        }
    }

    fn message(all: &[(&'static str, Any)]) -> MarshalledMessage {
        let mut message = MessageBuilder::new().call("X").on("/").build();
        let all: HashMap<&str, Any> = all.iter().cloned().collect();
        message.body.push_param(&all).unwrap();
        message
    }

    fn seen(all: &[(&'static str, Any)]) -> Option<Shown> {
        let message = message(all);
        look(7, &message.body.parser().get().unwrap())
    }

    #[test]
    fn programs_register_in_two_ways() {
        let own = Some((":1.5".to_owned(), "/a/b".to_owned()));
        assert_eq!(place("/a/b", ":1.5"), own);
        let named = Some(("org.x-1".to_owned(), ITEM_PATH.to_owned()));
        assert_eq!(place("org.x-1", ":1.5"), named);
        for wrong in ["", "a b.c", "/a//b", "x'y.z", "/a b"] {
            assert_eq!(place(wrong, ":1.5"), None, "{wrong}");
        }
    }

    #[test]
    fn icons_are_understood() {
        let all = [
            ("Id", Any::Text("chat")),
            ("Status", Any::Text("Active")),
            ("IconName", Any::Text("chat-tray")),
            ("AttentionIconName", Any::Text("chat-new")),
        ];
        let icon = seen(&all).unwrap();
        assert_eq!((icon.key, icon.title.as_str()), (7, "chat"));
        assert_eq!(icon.icon.as_deref(), Some("chat-tray"));
        assert!(!icon.urgent);
        let mut urgent = all.to_vec();
        urgent[1].1 = Any::Text("NeedsAttention");
        let icon = seen(&urgent).unwrap();
        assert!(icon.urgent && icon.icon.as_deref() == Some("chat-new"));
        urgent[1].1 = Any::Text("Passive");
        assert_eq!(seen(&urgent), None);
        // Nothing at all still gets a place, with a letter.
        assert!(seen(&[]).is_some());
    }

    #[test]
    fn pictures_have_alpha_first() {
        let small = (1, 1, vec![255, 9, 9, 9]);
        let good = (48, 48, [255, 1, 2, 3].repeat(48 * 48));
        let large = (64, 64, [255, 9, 9, 9].repeat(64 * 64));
        let pixels = |list: Vec<_>| seen(&[("IconPixmap", Any::Pixels(list))]).unwrap().picture;
        let picture = pixels(vec![large, small.clone(), good]).unwrap();
        assert_eq!(picture.width(), 48);
        assert_eq!(picture.data()[..4], [1, 2, 3, 255]);
        assert_eq!(pixels(vec![small]).unwrap().width(), 1);
        // Wrong sizes and missing pixels.
        for wrong in [(-1, 1), (0, 0), (9, 9), (i32::MAX, i32::MAX)] {
            assert_eq!(
                pixels(vec![(wrong.0, wrong.1, vec![1; 8])]),
                None,
                "{wrong:?}"
            );
        }
        assert_eq!(pixels(Vec::new()), None);
    }

    #[test]
    fn menus_are_read_with_all_that_is_inside() {
        let entry = |id, label| Entry(id, vec![("label", Any::Text(label))], vec![]);
        let line = |id| Entry(id, vec![("type", Any::Text("separator"))], vec![]);
        let mut off = entry(3, "_Wyłączone");
        off.1.push(("enabled", Any::Flag(false)));
        off.1.push(("toggle-type", Any::Text("checkmark")));
        off.1.push(("toggle-state", Any::Number(1)));
        let mut hidden = entry(4, "Ukryte");
        hidden.1.push(("visible", Any::Flag(false)));
        let mut more = entry(5, "Wię_cej");
        more.2 = vec![entry(6, "a__b")];
        let all = vec![
            line(1),
            entry(2, "O_twórz"),
            line(8),
            line(9),
            off,
            hidden,
            more,
            line(7),
        ];
        let read = |root: &Entry, most: usize| {
            let mut message = MessageBuilder::new().call("X").on("/").build();
            message.body.push_param2(1_u32, root).unwrap();
            let mut parser = message.body.parser();
            let (_, root) = parser.get2::<u32, Node<'_, '_>>().unwrap();
            choices(&root, DEEPEST, &mut { most })
        };
        let list = read(&Entry(0, vec![], all.clone()), MOST_CHOICES);
        let labels: Vec<&str> = list.iter().map(|one| one.label.as_str()).collect();
        assert_eq!(labels, ["Otwórz", "", "Wyłączone", "Więcej"]);
        assert!(list[0].enabled && list[1].line && !list[2].enabled);
        assert_eq!((list[0].checked, list[2].checked), (None, Some(true)));
        assert_eq!(list[3].inside[0].label, "a_b");
        assert_eq!(read(&Entry(0, vec![], all), 2).len(), 1);
        // One inside the other, deeper than anybody goes.
        let deep = (0..20).fold(entry(1, "x"), |inside, _| Entry(1, vec![], vec![inside]));
        let mut list = read(&deep, MOST_CHOICES);
        let mut depth = 0;
        while let Some(one) = list.pop() {
            (list, depth) = (one.inside, depth + 1);
        }
        assert_eq!(depth, DEEPEST);
    }

    #[test]
    fn the_path_of_a_menu_is_of_its_own_type() {
        let message = message(&[("Menu", Any::Path("/MenuBar")), ("Id", Any::Text(""))]);
        let all = message.body.parser().get().unwrap();
        assert_eq!(text(&all, "Menu").as_deref(), Some("/MenuBar"));
        assert_eq!((text(&all, "Id"), text(&all, "None")), (None, None));
    }

    #[test]
    fn own_icons_stay_in_their_folder() {
        assert_eq!(own_icon(Path::new("relative"), "x"), None);
        assert_eq!(own_icon(Path::new("/"), "etc/passwd"), None);
        assert_eq!(own_icon(Path::new("/nowhere"), "x"), None);
    }
}
