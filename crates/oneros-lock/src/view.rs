//! What the lock screen shows, and what clicks and keys do to it.

use std::path::Path;
use std::time::{Duration, Instant};

use oneros_core::appearance::Saver;
use oneros_core::lock::Session;
use oneros_draw::{Backdrop, Fonts, Icon, Ink, NORMAL, Painter, Pixmap, STRONG, TextStyle};
use oneros_ui::controls::{SMALL, Touch, WARNING, button};
use oneros_ui::look::{SOFT, TEXT};
use oneros_ui::{Button, Editing, Fields, Held, Input, Key, Look, Outcome, Place, Text};

use crate::PREVIEW;
use crate::wire::MAX_PASSWORD;

const BLACK: oneros_core::color::Rgb = oneros_core::color::Rgb::new(0, 0, 0);
const CARD: (f32, f32) = (390.0, 268.0);
const ACTIONS: (f32, f32) = (400.0, 56.0);
/// Height of clock, card and actions together.
const COLUMN: f32 = 490.0;
const QUESTION: (f32, f32) = (440.0, 176.0);
const CIRCLE: f32 = 146.0;
const LAYOUTS: (f32, f32) = (340.0, 60.0);
const MARGIN: f32 = 18.0;
const CORNER: f32 = 44.0;
/// Two clicks within this time and distance select everything.
const TWICE: (Duration, u16) = (Duration::from_millis(400), 6);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deed {
    Sleep,
    SwitchUser,
    Off,
}

impl Deed {
    pub const ALL: [Self; 3] = [Self::Sleep, Self::SwitchUser, Self::Off];

    /// Name, icon, width of the button, question, and what follows from it.
    fn texts(self) -> (&'static str, Icon, f32, &'static str, &'static str) {
        match self {
            Self::Sleep => (
                "Uśpij",
                Icon::Sleep,
                90.0,
                "Czy na pewno chcesz uśpić komputer?",
                "Ekran pozostanie zablokowany.",
            ),
            Self::SwitchUser => (
                "Zmień użytkownika",
                Icon::Users,
                178.0,
                "Czy na pewno chcesz zmienić użytkownika?",
                "Ta sesja pozostanie zablokowana.",
            ),
            Self::Off => (
                "Wyłącz",
                Icon::Power,
                100.0,
                "Czy na pewno chcesz wyłączyć komputer?",
                "Niezapisane zmiany w otwartych programach przepadną.",
            ),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub short: String,
    pub name: String,
}

/// What people are asked about first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    Deed(Deed),
    /// Change to one of the other desktops.
    Desktop(usize),
    /// The same once more, because it ends the session. Not in a preview.
    Sure(usize),
}

/// What does not change while the screen is locked.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub user: String,
    pub deeds: Vec<Deed>,
    pub layouts: Vec<Layout>,
    /// Other desktop environments that can be chosen.
    pub desktops: Vec<Session>,
    /// The password is known to everyone, and actions do nothing.
    pub preview: bool,
    pub saver: Saver,
}

/// What a click or key asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Redraw,
    /// Is this the password?
    Check,
    Layout(usize),
    Do(Deed),
    /// Bring what is in the clipboard to [`View::paste`].
    Paste,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Screen {
    /// Clock and hint.
    Clock,
    Password,
    /// The question before an action, and whether the answer yes is chosen.
    Question(Ask, bool),
    /// Black, with a dim clock.
    Saver,
}

/// What opens above a lower corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum List {
    Layouts,
    Desktops,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    Reveal,
    Submit,
    Deed(Deed),
    Layouts,
    Layout(usize),
    Desktops,
    /// `None` is the one that is locked.
    Desktop(Option<usize>),
    Cancel,
    Agree,
}

/// What stands before the name in a list.
enum Mark {
    Text(String),
    Icon(Icon),
}

pub struct View {
    painter: Painter,
    backdrop: Option<Backdrop>,
    look: Look,
    scale: f32,
    size: (f32, f32),
    /// The monitor with the clock.
    stage: Place,
    facts: Facts,
    screen: Screen,
    password: Text,
    /// Some of it came from the clipboard, which others must not see.
    pasted: bool,
    editing: Editing,
    clicked: Option<(Instant, i16, i16)>,
    /// The last click was the second of two.
    twice: bool,
    reveal: bool,
    checking: bool,
    wrong: bool,
    pub caps: bool,
    pub layout: usize,
    /// Where to go after the right password.
    desktop: Option<usize>,
    list_open: Option<List>,
    hover: Option<Control>,
    focus: Option<Control>,
    time: String,
    date: String,
    minute: u32,
    battery: Option<u8>,
    /// More than the card has to be drawn again.
    whole: bool,
}

impl Fields for View {
    fn editing(&mut self) -> &mut Editing {
        &mut self.editing
    }

    fn room(&self) -> (f32, f32) {
        self.size
    }

    fn field_at(&mut self, at: (f32, f32)) -> Option<&mut Text> {
        let place = self.password_place();
        // A list may lie above it on a small screen.
        if self.list_open.is_some() || !place.has(at.0, at.1) {
            return None;
        }
        self.focus = None;
        self.field()
    }

    fn field(&mut self) -> Option<&mut Text> {
        let usable = self.screen == Screen::Password && !self.checking;
        usable.then_some(&mut self.password)
    }

    fn is_mostly_text(&self) -> bool {
        self.screen == Screen::Password
    }
}

impl View {
    /// The field without the button that shows the password.
    fn password_place(&self) -> Place {
        let Place { x, y, w, .. } = self.card();
        Place::new(x + 26.0, y + 164.0, w - 52.0 - 46.0 - 8.0 - 44.0, 46.0)
    }

    /// `size` and `stage` are in device pixels.
    pub fn new(
        scale: f32,
        size: (u32, u32),
        stage: Place,
        look: Look,
        backdrop: Option<Backdrop>,
        facts: Facts,
    ) -> Option<Self> {
        let mut painter = Painter::new(scale, size)?;
        let whole = (size.0 as f32 / scale, size.1 as f32 / scale);
        painter.fill(0.0, 0.0, whole.0, whole.1, look.solid);
        if let Some(backdrop) = &backdrop {
            painter.replace(&backdrop.sharp);
        }
        // White text has to be readable on any wallpaper.
        let veil = Ink {
            color: BLACK,
            alpha: 0.28,
        };
        painter.fill(0.0, 0.0, whole.0, whole.1, veil);
        painter.keep_as_base();
        // As many as fit above the corner. Few people have more than one.
        let mut facts = facts;
        let room = stage.h / scale - 2.0 * MARGIN - CORNER - 12.0 - 54.0;
        let fits = ((room / LAYOUTS.1) as usize).saturating_sub(1);
        facts.desktops.truncate(fits);
        Some(Self {
            painter,
            backdrop,
            look,
            scale,
            size: whole,
            stage: Place::new(
                stage.x / scale,
                stage.y / scale,
                stage.w / scale,
                stage.h / scale,
            ),
            facts,
            screen: Screen::Clock,
            password: Text::secret(MAX_PASSWORD),
            pasted: false,
            editing: Editing::default(),
            clicked: None,
            twice: false,
            reveal: false,
            checking: false,
            wrong: false,
            caps: false,
            layout: 0,
            desktop: None,
            list_open: None,
            hover: None,
            focus: None,
            time: String::new(),
            date: String::new(),
            minute: 0,
            battery: None,
            whole: true,
        })
    }

    pub fn picture(&self) -> &Pixmap {
        self.painter.pixmap()
    }

    pub fn password(&self) -> &str {
        self.password.as_str()
    }

    /// What was chosen to go to, or nothing.
    pub fn desktop(&self) -> &str {
        self.other().map_or("", |session| &session.id)
    }

    fn other(&self) -> Option<&Session> {
        self.facts.desktops.get(self.desktop?)
    }

    pub fn set_time(&mut self, time: String, date: String, minute: u32) {
        (self.time, self.date, self.minute) = (time, date, minute);
        self.battery = oneros_core::battery::percent(Path::new("/sys/class/power_supply"));
        self.whole = true;
    }

    /// Draw everything next time.
    pub fn refresh(&mut self) {
        self.whole = true;
    }

    /// The password was wrong.
    pub fn refuse(&mut self) {
        self.checking = false;
        self.wrong = true;
        self.forget();
    }

    fn forget(&mut self) {
        self.password.clear();
        (self.reveal, self.pasted) = (false, false);
    }

    fn turn(&mut self, screen: Screen) {
        self.screen = screen;
        self.whole = true;
        self.list_open = None;
        if matches!(self.screen, Screen::Clock | Screen::Saver) {
            // The next person at the keyboard should not be surprised.
            self.desktop = None;
        }
        (self.hover, self.focus) = (None, None);
        self.editing = Editing::default();
        self.password.release();
    }

    /// Begin with the screensaver.
    pub fn sleep(&mut self) {
        self.turn(Screen::Saver);
    }

    pub fn saver(&self) -> Saver {
        self.facts.saver
    }

    pub fn sleeps(&self) -> bool {
        self.screen == Screen::Saver
    }

    /// Nobody was here for a while. Returns whether to draw.
    pub fn rest(&mut self) -> bool {
        if self.checking || self.screen == Screen::Saver {
            return false;
        }
        self.wrong = false;
        self.forget();
        let next = if self.screen == Screen::Clock {
            Screen::Saver
        } else {
            Screen::Clock
        };
        self.turn(next);
        true
    }

    fn column(&self) -> f32 {
        let spare = (self.stage.h - COLUMN).max(0.0);
        (self.stage.y + spare * 0.35).round()
    }

    fn centered(&self, y: f32, (w, h): (f32, f32)) -> Place {
        let x = self.stage.x + (self.stage.w - w) / 2.0;
        Place::new(x.round(), y, w, h)
    }

    fn card(&self) -> Place {
        self.centered(self.column() + 126.0, CARD)
    }

    fn question(&self) -> Place {
        let whole = CIRCLE + 28.0 + QUESTION.1;
        let top = self.stage.y + (self.stage.h - whole) / 2.0;
        self.centered((top + CIRCLE + 28.0).round(), QUESTION)
    }

    fn corner(&self) -> f32 {
        self.stage.y + self.stage.h - MARGIN - CORNER
    }

    fn list(&self, list: List) -> Place {
        let (count, x) = match list {
            List::Layouts => (self.facts.layouts.len(), MARGIN),
            List::Desktops => (
                self.facts.desktops.len() + 1,
                self.stage.w - MARGIN - LAYOUTS.0,
            ),
        };
        let height = 48.0 + count as f32 * LAYOUTS.1 + 6.0;
        let y = self.corner() - 12.0 - height;
        Place::new(self.stage.x + x, y, LAYOUTS.0, height)
    }

    /// The button for the desktops, which is only there if there is a choice.
    fn desktops(&self) -> Option<Place> {
        if self.facts.desktops.is_empty() || self.screen != Screen::Password {
            return None;
        }
        let letters = self.desktop_name(self.desktop).chars().count();
        let width = (60.0 + 7.6 * letters as f32).min(LAYOUTS.0);
        let x = self.stage.x + self.stage.w - MARGIN - width;
        Some(Place::new(x, self.corner(), width, CORNER))
    }

    fn desktop_name(&self, at: Option<usize>) -> &str {
        let session = at.and_then(|at| self.facts.desktops.get(at));
        session.map_or("OnerOS", |session| &session.name)
    }

    /// Everything that can be used, in the order of the keyboard. What lies
    /// above comes first.
    fn controls(&self) -> Vec<(Control, Place)> {
        let mut list = Vec::new();
        match self.screen {
            Screen::Saver => return list,
            Screen::Clock => {}
            Screen::Question(..) => {
                let Place { x, y, w, h } = self.question();
                let wide = (w - 48.0 - 10.0) / 2.0;
                let y = y + h - 24.0 - 44.0;
                let place = |x| Place::new(x, y, wide, 44.0);
                list.push((Control::Cancel, place(x + 24.0)));
                list.push((Control::Agree, place(x + 34.0 + wide)));
                return list;
            }
            Screen::Password => {}
        }
        if let Some(open) = self.list_open {
            let Place { x, y, w, .. } = self.list(open);
            let entries: Vec<Control> = match open {
                List::Layouts => (0..self.facts.layouts.len()).map(Control::Layout).collect(),
                List::Desktops => std::iter::once(None)
                    .chain((0..self.facts.desktops.len()).map(Some))
                    .map(Control::Desktop)
                    .collect(),
            };
            for (at, control) in entries.into_iter().enumerate() {
                let y = y + 48.0 + at as f32 * LAYOUTS.1;
                let place = Place::new(x + 14.0, y, w - 28.0, LAYOUTS.1 - 8.0);
                list.push((control, place));
            }
        }
        if self.screen == Screen::Password {
            let Place { x, y, w, .. } = self.card();
            let field = y + 164.0;
            list.push((
                Control::Reveal,
                Place::new(x + w - 26.0 - 46.0 - 8.0 - 44.0, field, 44.0, 46.0),
            ));
            list.push((
                Control::Submit,
                Place::new(x + w - 26.0 - 46.0, field, 46.0, 46.0),
            ));
            let bar = self.actions();
            let mut x = bar.x + 8.0;
            for deed in &self.facts.deeds {
                let width = deed.texts().2;
                let place = Place::new(x, bar.y + 8.0, width, bar.h - 16.0);
                list.push((Control::Deed(*deed), place));
                x += width + 8.0;
            }
        }
        if let Some(layout) = self.facts.layouts.get(self.layout) {
            let width = 60.0 + 7.4 * layout.name.chars().count() as f32;
            let place = Place::new(self.stage.x + MARGIN, self.corner(), width, CORNER);
            list.push((Control::Layouts, place));
        }
        if let Some(place) = self.desktops() {
            list.push((Control::Desktops, place));
        }
        list
    }

    fn actions(&self) -> Place {
        let deeds = self.facts.deeds.iter();
        let width = deeds.map(|deed| deed.texts().2 + 8.0).sum::<f32>() + 8.0;
        let card = self.card();
        self.centered(card.y + card.h + 26.0, (width.min(ACTIONS.0 + 40.0), 56.0))
    }

    fn at(&self, x: i16, y: i16) -> Option<Control> {
        let (x, y) = (f32::from(x) / self.scale, f32::from(y) / self.scale);
        let list = self.controls();
        list.iter().find(|(_, p)| p.has(x, y)).map(|c| c.0)
    }

    /// Returns whether to draw.
    pub fn point(&mut self, x: i16, y: i16) -> bool {
        if self.screen == Screen::Saver {
            self.turn(Screen::Clock);
            return true;
        }
        let at = (f32::from(x) / self.scale, f32::from(y) / self.scale);
        match self.edit(&Input::Point(Some(at)), &mut Vec::new()) {
            Outcome::Ignored => {}
            outcome => {
                self.whole = true;
                return outcome != Outcome::Taken;
            }
        }
        let hover = self.at(x, y);
        let changed = std::mem::replace(&mut self.hover, hover) != hover;
        self.whole |= changed;
        changed
    }

    /// Pass something on to the field. `None` if it is not for it.
    fn type_in(&mut self, input: &Input) -> Option<Option<Request>> {
        let menu = self.editing.is_open();
        let mut wishes = Vec::new();
        let outcome = self.edit(input, &mut wishes);
        // The menu reaches out of the card.
        self.whole |= menu || self.editing.is_open();
        // Nothing can be copied, so this is all it can ask for.
        if !wishes.is_empty() {
            return Some(Some(Request::Paste));
        }
        match outcome {
            Outcome::Ignored => return None,
            Outcome::Taken => return Some(None),
            Outcome::Redraw => {}
            Outcome::Edited => self.edited(),
        }
        Some(Some(Request::Redraw))
    }

    fn edited(&mut self) {
        (self.wrong, self.focus) = (false, None);
        self.pasted &= !self.password.is_empty();
    }

    pub fn paste(&mut self, text: &str) -> bool {
        let Some(password) = self.field() else {
            return false;
        };
        password.insert(text);
        self.edited();
        self.pasted = !self.password.is_empty();
        self.reveal = false;
        self.whole = true;
        true
    }

    /// When to call [`Fields::hold`].
    pub fn deadline(&self) -> Option<Instant> {
        self.editing.deadline()
    }

    pub fn hold(&mut self) -> bool {
        let opened = Fields::hold(self);
        self.whole |= opened;
        opened
    }

    pub fn release(&mut self) {
        self.edit(&Input::Release, &mut Vec::new());
    }

    fn press(&mut self, x: i16, y: i16, button: Button, held: Held) -> Option<Option<Request>> {
        let now = Instant::now();
        let twice = button == Button::Main
            && self
                .clicked
                .replace((now, x, y))
                .is_some_and(|(then, a, b)| {
                    now - then <= TWICE.0 && a.abs_diff(x).max(b.abs_diff(y)) <= TWICE.1
                });
        self.twice = twice;
        self.type_in(&Input::Press {
            at: (f32::from(x) / self.scale, f32::from(y) / self.scale),
            button,
            twice,
            held,
        })
    }

    /// The second button.
    pub fn menu(&mut self, x: i16, y: i16) -> Option<Request> {
        self.press(x, y, Button::Menu, Held::default()).flatten()
    }

    pub fn click(&mut self, x: i16, y: i16, held: Held) -> Option<Request> {
        if let Some(request) = self.press(x, y, Button::Main, held) {
            return request;
        }
        self.whole = true;
        self.focus = None;
        match self.at(x, y) {
            Some(control) => self.activate(control),
            None if self.list_open.take().is_some() => Some(Request::Redraw),
            None if matches!(self.screen, Screen::Clock | Screen::Saver) => {
                self.turn(Screen::Password);
                Some(Request::Redraw)
            }
            None => None,
        }
    }

    fn activate(&mut self, control: Control) -> Option<Request> {
        match control {
            Control::Reveal => self.reveal = !self.reveal && !self.pasted,
            Control::Submit => return self.submit(),
            Control::Deed(deed) => self.turn(Screen::Question(Ask::Deed(deed), false)),
            Control::Layouts => self.toggle(List::Layouts),
            Control::Desktops => self.toggle(List::Desktops),
            Control::Desktop(Some(at)) if self.desktop != Some(at) => {
                self.turn(Screen::Question(Ask::Desktop(at), false));
            }
            Control::Desktop(at) => {
                self.desktop = at;
                self.list_open = None;
                self.focus = None;
            }
            Control::Layout(at) => {
                self.list_open = None;
                return Some(Request::Layout(at));
            }
            Control::Cancel => self.turn(Screen::Password),
            Control::Agree => {
                let deed = match self.screen {
                    // A double click must not answer both questions.
                    Screen::Question(Ask::Sure(_), _) if self.twice => return None,
                    Screen::Question(Ask::Deed(deed), _) => deed,
                    Screen::Question(Ask::Desktop(at), _) if !self.facts.preview => {
                        self.turn(Screen::Question(Ask::Sure(at), false));
                        return Some(Request::Redraw);
                    }
                    Screen::Question(Ask::Desktop(at) | Ask::Sure(at), _) => {
                        self.turn(Screen::Password);
                        self.desktop = Some(at);
                        return Some(Request::Redraw);
                    }
                    _ => return None,
                };
                self.turn(Screen::Clock);
                self.forget();
                return Some(if self.facts.preview {
                    Request::Redraw
                } else {
                    Request::Do(deed)
                });
            }
        }
        Some(Request::Redraw)
    }

    fn toggle(&mut self, list: List) {
        self.list_open = (self.list_open != Some(list)).then_some(list);
    }

    fn submit(&mut self) -> Option<Request> {
        if self.password.is_empty() || self.checking {
            return None;
        }
        (self.checking, self.wrong) = (true, false);
        Some(Request::Check)
    }

    pub fn key(&mut self, key: Key, held: Held) -> Option<Request> {
        self.twice = false;
        if let Some(request) = self.type_in(&Input::Key(key, held)) {
            return request;
        }
        let types = matches!(key, Key::Character(_) | Key::Backspace);
        self.whole |= !types || self.focus.is_some() || self.screen != Screen::Password;
        match self.screen {
            Screen::Clock | Screen::Saver => {
                if key == Key::Escape && self.screen == Screen::Clock {
                    return None;
                }
                self.turn(Screen::Password);
                // The first letter already belongs to the password.
                match key {
                    Key::Character(_) => self.type_key(key, held),
                    _ => Some(Request::Redraw),
                }
            }
            Screen::Question(ask, yes) => match key {
                Key::Escape => self.activate(Control::Cancel),
                Key::Enter if yes => self.activate(Control::Agree),
                Key::Enter => self.activate(Control::Cancel),
                Key::Tab | Key::BackTab | Key::Left | Key::Right => {
                    self.screen = Screen::Question(ask, !yes);
                    Some(Request::Redraw)
                }
                _ => None,
            },
            Screen::Password => self.type_key(key, held),
        }
    }

    fn type_key(&mut self, key: Key, held: Held) -> Option<Request> {
        // Within the password once there is one, and not on a button.
        let within = self.focus.is_none() && !self.password.is_empty();
        let sideways = matches!(key, Key::Left | Key::Right | Key::Home | Key::End);
        if within && sideways && !self.checking {
            return self.password.key(key, held).then_some(Request::Redraw);
        }
        match (key, self.focus) {
            (Key::Enter | Key::Character(' '), Some(control)) => return self.activate(control),
            (Key::Enter, None) => return self.submit(),
            (Key::Escape, _) if self.list_open.is_some() || self.focus.is_some() => {
                self.list_open = None;
                self.focus = None;
            }
            (Key::Escape, _) if !self.checking => {
                self.wrong = false;
                self.forget();
                self.turn(Screen::Clock);
            }
            (Key::Tab, _) if held.shift => self.step(-1),
            (Key::Tab | Key::Right | Key::Down, _) => self.step(1),
            (Key::BackTab | Key::Left | Key::Up, _) => self.step(-1),
            // The answer to the last one is still missing.
            _ if self.checking => return None,
            (Key::Backspace | Key::Character(_), _) => {
                if !self.password.typed(key, held)? {
                    return None;
                }
                self.edited();
            }
            _ => return None,
        }
        Some(Request::Redraw)
    }

    /// Move the focus through the field, which is `None`, and all controls.
    fn step(&mut self, by: isize) {
        let list = self.controls();
        let at = list.iter().position(|(c, _)| Some(*c) == self.focus);
        let at = at.map_or(0, |at| at as isize + 1);
        let next = (at + by).rem_euclid(list.len() as isize + 1);
        self.focus = usize::try_from(next - 1)
            .ok()
            .and_then(|at| list.get(at))
            .map(|c| c.0);
    }

    // Drawing

    /// Returns the part that has changed.
    pub fn draw(&mut self, fonts: &mut Fonts) -> Place {
        let whole = Place::new(0.0, 0.0, self.size.0, self.size.1);
        if !std::mem::take(&mut self.whole) && self.screen == Screen::Password {
            let card = self.card();
            self.painter.clear(card.x, card.y, card.w, card.h);
            self.draw_card(fonts);
            return card;
        }
        self.painter.clear(whole.x, whole.y, whole.w, whole.h);
        match self.screen {
            Screen::Saver => {
                self.draw_saver(fonts);
                return whole;
            }
            Screen::Clock => {
                let stage = self.stage;
                let (center, top) = (stage.x + stage.w / 2.0, stage.y + stage.h * 0.36);
                self.draw_clock(fonts, center, top, 118.0, 17.0);
                let text = if self.facts.preview {
                    format!("Podgląd – hasło to „{PREVIEW}”. Naciśnij klawisz lub kliknij")
                } else {
                    "Naciśnij klawisz lub kliknij, aby odblokować".to_owned()
                };
                let middle = self.corner() - 24.0;
                let used = fonts.width(&text, NORMAL, self.scale) + 26.0;
                let left = center - used / 2.0;
                let accent = self.look.accent;
                let painter = &mut self.painter;
                painter.icon(Icon::Lock, left, middle - 8.0, 16.0, accent);
                painter.text(fonts, &text, left + 26.0, middle, NORMAL, TEXT);
            }
            Screen::Password => {
                let center = self.stage.x + self.stage.w / 2.0;
                self.draw_clock(fonts, center, self.column() + 40.0, 72.0, 14.0);
                self.draw_card(fonts);
                self.draw_actions(fonts);
            }
            Screen::Question(ask, yes) => self.draw_question(fonts, ask, yes),
        }
        self.draw_corners(fonts);
        self.editing.draw(&mut self.painter, fonts, &self.look);
        whole
    }

    fn draw_clock(&mut self, fonts: &mut Fonts, center: f32, middle: f32, size: f32, small: f32) {
        let (big, date) = (TextStyle::light(size), TextStyle::normal(small));
        let painter = &mut self.painter;
        painter.centered(fonts, &self.time, center, middle, big, TEXT);
        let below = middle + size * 0.56 + small;
        painter.centered(fonts, &self.date, center, below, date, TEXT);
    }

    fn draw_saver(&mut self, fonts: &mut Fonts) {
        let (width, height) = self.size;
        let stage = self.stage;
        let painter = &mut self.painter;
        painter.fill(0.0, 0.0, width, height, BLACK);
        if self.facts.saver != Saver::Clock {
            return;
        }
        // Another place each minute, so that nothing burns in.
        let share = |step: u32| (self.minute.wrapping_mul(step) % 97) as f32 / 96.0;
        let x = stage.x + 40.0 + share(37) * (stage.w - 380.0).max(0.0);
        let y = stage.y + 70.0 + share(59) * (stage.h - 200.0).max(0.0);
        let dim = oneros_core::color::Rgb::new(0x8a, 0x90, 0x9c);
        let faint = oneros_core::color::Rgb::new(0x6a, 0x70, 0x7c);
        painter.text(fonts, &self.time, x, y, TextStyle::light(100.0), dim);
        painter.fill(x + 4.0, y + 74.0, 28.0, 2.0, self.look.accent);
        let small = TextStyle::normal(16.0);
        painter.text(fonts, &self.date, x + 44.0, y + 75.0, small, faint);
    }

    /// A card or list, translucent with Glass.
    fn surface(&mut self, place: Place, radius: f32) {
        let Place { x, y, w, h } = place;
        let look = self.look;
        if look.sheet.alpha < 1.0
            && let Some(backdrop) = &self.backdrop
        {
            self.painter
                .rounded_picture(x, y, w, h, radius, &backdrop.blurred);
        }
        self.painter.rounded(x, y, w, h, radius, look.sheet);
        self.painter.outline(x, y, w, h, radius, look.line);
    }

    fn touch(&self, control: Control) -> Touch {
        Touch {
            hover: self.hover == Some(control),
            focus: self.focus == Some(control),
        }
    }

    fn draw_card(&mut self, fonts: &mut Fonts) {
        let card = self.card();
        self.surface(card, 14.0);
        let Place { x, y, w, .. } = card;
        let (look, center) = (self.look, x + w / 2.0);
        let painter = &mut self.painter;
        painter.rounded(center - 41.0, y + 26.0, 82.0, 82.0, 41.0, look.accent);
        painter.rounded(center - 39.0, y + 28.0, 78.0, 78.0, 39.0, look.solid);
        painter.icon(Icon::User, center - 18.0, y + 49.0, 36.0, TEXT);
        let name = TextStyle::strong(16.0);
        painter.centered(fonts, &self.facts.user, center, y + 134.0, name, TEXT);

        let (left, top) = (x + 26.0, y + 164.0);
        let width = w - 52.0 - 46.0 - 8.0;
        let middle = top + 23.0;
        painter.rounded(left, top, width, 46.0, 9.0, look.solid);
        let line = match (self.wrong, self.focus) {
            (true, _) => WARNING.into(),
            (_, None) => look.accent.into(),
            _ => look.line,
        };
        painter.outline(left, top, width, 46.0, 9.0, line);
        painter.outline(left + 1.0, top + 1.0, width - 2.0, 44.0, 8.0, line);
        let (start, room) = (left + 16.0, width - 68.0);
        if self.password.is_empty() && !self.checking {
            painter.text(fonts, "Hasło", start + 6.0, middle, NORMAL, look.muted);
        }
        self.password.reveal(self.reveal);
        let at = (start, middle);
        if self.checking {
            self.password.draw_still(painter, fonts, at, room);
        } else {
            self.password.draw(painter, fonts, &look, at, room);
        }

        for control in [Control::Reveal, Control::Submit] {
            let touch = self.touch(control);
            let place = self.controls().into_iter().find(|c| c.0 == control);
            let Some((_, Place { x, y, w, h })) = place else {
                continue;
            };
            let painter = &mut self.painter;
            let (center, middle) = (x + w / 2.0, y + h / 2.0);
            if control == Control::Submit {
                painter.rounded(x, y, w, h, 9.0, look.accent);
                let color = look.accent.foreground();
                painter.icon(Icon::Forward, center - 9.0, middle - 9.0, 18.0, color);
            } else {
                let color = if self.pasted {
                    look.muted
                } else if self.reveal || touch.hover {
                    look.accent
                } else {
                    SOFT
                };
                painter.icon(Icon::Eye, center - 9.0, middle - 9.0, 18.0, color);
            }
            if touch.focus || (touch.hover && control == Control::Submit) {
                painter.outline(x, y, w, h, 9.0, TEXT);
            }
        }

        let (text, color) = if self.wrong {
            ("Błędne hasło. Spróbuj ponownie.", WARNING)
        } else if self.checking {
            ("Sprawdzam…", SOFT)
        } else if self.caps {
            ("Caps Lock jest włączony", WARNING)
        } else if self.desktop.is_some() {
            (
                "Ta sesja się zakończy, niezapisane zmiany przepadną",
                WARNING,
            )
        } else {
            ("Enter odblokowuje, Esc wraca do zegara", look.muted)
        };
        let painter = &mut self.painter;
        let middle = y + 236.0;
        if color == WARNING {
            let used = fonts.width(text, SMALL, painter.scale());
            let left = center - (used + 24.0) / 2.0;
            painter.icon(Icon::Warning, left, middle - 8.0, 16.0, WARNING);
            painter.text(fonts, text, left + 24.0, middle, SMALL, WARNING);
        } else {
            painter.centered(fonts, text, center, middle, SMALL, color);
        }
    }

    fn draw_actions(&mut self, fonts: &mut Fonts) {
        if self.facts.deeds.is_empty() {
            return;
        }
        self.surface(self.actions(), 12.0);
        for (control, Place { x, y, w, h }) in self.controls() {
            let Control::Deed(deed) = control else {
                continue;
            };
            let (touch, look) = (self.touch(control), self.look);
            let painter = &mut self.painter;
            if touch.hover {
                painter.rounded(x, y, w, h, 8.0, look.raised);
            }
            if touch.focus {
                painter.outline(x, y, w, h, 8.0, look.accent);
            }
            let (name, icon, ..) = deed.texts();
            let middle = y + h / 2.0;
            painter.icon(icon, x + 12.0, middle - 9.0, 18.0, TEXT);
            painter.text(fonts, name, x + 40.0, middle, NORMAL, TEXT);
        }
    }

    fn draw_question(&mut self, fonts: &mut Fonts, ask: Ask, yes: bool) {
        let place = self.question();
        let (word, icon, question, detail) = match ask {
            Ask::Deed(deed) => {
                let (word, icon, _, question, detail) = deed.texts();
                (word, icon, question.to_owned(), detail)
            }
            Ask::Desktop(at) => (
                "Zmień",
                Icon::Monitors,
                format!("Zmienić środowisko na {}?", self.desktop_name(Some(at))),
                "Po haśle ta sesja się zakończy, niezapisane zmiany przepadną.",
            ),
            Ask::Sure(_) => (
                "Tak, zmień",
                Icon::Monitors,
                "Na pewno zakończyć tę sesję?".to_owned(),
                "Wszystkie otwarte aplikacje zostaną zamknięte.",
            ),
        };
        let (look, center) = (self.look, place.x + place.w / 2.0);
        let (left, top) = (center - CIRCLE / 2.0, place.y - 28.0 - CIRCLE);
        let painter = &mut self.painter;
        painter.rounded(left, top, CIRCLE, CIRCLE, CIRCLE / 2.0, look.accent);
        let inner = CIRCLE - 6.0;
        let (x, y) = (left + 3.0, top + 3.0);
        painter.rounded(x, y, inner, inner, inner / 2.0, look.solid);
        painter.icon(icon, center - 32.0, top + CIRCLE / 2.0 - 32.0, 64.0, TEXT);
        self.surface(place, 14.0);
        let painter = &mut self.painter;
        let title = TextStyle::strong(18.0);
        let used = fonts.width(&question, title, painter.scale());
        let left = center - used.min(place.w - 40.0) / 2.0;
        let middle = place.y + 36.0;
        painter.text_within(fonts, &question, left, middle, title, TEXT, place.w - 40.0);
        let detail = if self.facts.preview {
            "To tylko podgląd, nic się nie stanie."
        } else {
            detail
        };
        painter.centered(fonts, detail, center, place.y + 70.0, SMALL, SOFT);
        for (control, place) in self.controls() {
            let main = control == Control::Agree;
            let mut touch = self.touch(control);
            touch.focus = main == yes;
            let name = if main { word } else { "Anuluj" };
            button(&mut self.painter, fonts, &look, name, place, main, touch);
        }
    }

    fn draw_corners(&mut self, fonts: &mut Fonts) {
        let look = self.look;
        let middle = self.corner() + CORNER / 2.0;
        if let Some(percent) = self.battery {
            let right = match self.desktops() {
                Some(place) => place.x - 8.0,
                None => self.stage.x + self.stage.w - MARGIN,
            };
            let painter = &mut self.painter;
            let text = format!("{percent}%");
            painter.icon(Icon::Battery, right - 66.0, middle - 9.0, 18.0, TEXT);
            painter.text(fonts, &text, right - 40.0, middle, NORMAL, TEXT);
        }
        if matches!(self.screen, Screen::Question(..)) {
            return;
        }
        if let Some(open) = self.list_open {
            let title = match open {
                List::Layouts => "Układ klawiatury",
                List::Desktops => "Środowisko po odblokowaniu",
            };
            let list = self.list(open);
            self.surface(list, 14.0);
            let (x, y) = (list.x + 18.0, list.y + 26.0);
            self.painter.text(fonts, title, x, y, STRONG, TEXT);
        }
        for (control, place) in self.controls() {
            let Place { x, y, w, h } = place;
            let (touch, middle) = (self.touch(control), y + h / 2.0);
            let ring = if touch.focus { TEXT.into() } else { look.line };
            let entry = match control {
                Control::Layout(at) => {
                    let layout = &self.facts.layouts[at];
                    let mark = Mark::Text(layout.short.clone());
                    Some((mark, layout.name.clone(), at == self.layout))
                }
                Control::Desktop(at) => {
                    let mark = Mark::Icon(Icon::Monitors);
                    let name = self.desktop_name(at).to_owned();
                    Some((mark, name, at == self.desktop))
                }
                _ => None,
            };
            let button = match control {
                Control::Layouts => Some((
                    Icon::Keyboard,
                    self.facts.layouts[self.layout].name.clone(),
                    self.list_open == Some(List::Layouts),
                )),
                Control::Desktops => Some((
                    Icon::Monitors,
                    self.desktop_name(self.desktop).to_owned(),
                    self.list_open == Some(List::Desktops),
                )),
                _ => None,
            };
            let painter = &mut self.painter;
            match (button, entry) {
                (Some((icon, name, open)), _) => {
                    // No border, unlike the other buttons.
                    if touch.hover || open {
                        painter.rounded(x, y, w, h, 9.0, look.raised);
                    }
                    if touch.focus {
                        painter.outline(x, y, w, h, 9.0, ring);
                    }
                    painter.icon(icon, x + 14.0, middle - 9.0, 18.0, TEXT);
                    let room = w - 50.0;
                    painter.text_within(fonts, &name, x + 42.0, middle, NORMAL, TEXT, room);
                }
                (_, Some((mark, name, current))) => {
                    painter.rounded(x, y, w, h, 9.0, look.raised);
                    let ring = if current { look.accent.into() } else { ring };
                    painter.outline(x, y, w, h, 9.0, ring);
                    if touch.hover {
                        painter.outline(x, y, w, h, 9.0, SOFT);
                    }
                    let (back, color) = if current {
                        (look.accent.into(), look.accent.foreground())
                    } else {
                        (look.line, TEXT)
                    };
                    painter.rounded(x + 9.0, middle - 17.0, 34.0, 34.0, 8.0, back);
                    match mark {
                        Mark::Text(text) => {
                            painter.centered(fonts, &text, x + 26.0, middle, STRONG, color);
                        }
                        Mark::Icon(icon) => {
                            painter.icon(icon, x + 17.0, middle - 9.0, 18.0, color);
                        }
                    }
                    let room = w - 100.0;
                    painter.text_within(fonts, &name, x + 56.0, middle, NORMAL, TEXT, room);
                    if current {
                        painter.icon(Icon::Check, x + w - 30.0, middle - 8.0, 16.0, look.accent);
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oneros_core::appearance::Appearance;

    const NONE: Held = Held {
        control: false,
        shift: false,
        alt: false,
    };

    fn view(size: (u32, u32)) -> View {
        let layout = |short: &str, name: &str| Layout {
            short: short.to_owned(),
            name: name.to_owned(),
        };
        let facts = Facts {
            user: "Użytkownik".to_owned(),
            deeds: Deed::ALL.to_vec(),
            layouts: vec![layout("PL", "Polski"), layout("EN", "Angielski (USA)")],
            desktops: Vec::new(),
            preview: false,
            saver: Saver::Clock,
        };
        show(size, facts)
    }

    fn show(size: (u32, u32), facts: Facts) -> View {
        let stage = Place::new(0.0, 0.0, size.0 as f32, size.1 as f32);
        let look = Look::new(&Appearance::default(), None);
        let mut view = View::new(1.0, size, stage, look, None, facts).unwrap();
        view.set_time("20:45".to_owned(), "poniedziałek, 28 grudnia".to_owned(), 7);
        view
    }

    fn with_desktops(size: (u32, u32), count: usize) -> View {
        let desktop = |at: usize| Session {
            id: format!("d{at}"),
            name: format!("Środowisko {at}"),
            wayland: false,
        };
        let mut facts = view(size).facts;
        facts.desktops = (0..count).map(desktop).collect();
        show(size, facts)
    }

    fn type_text(view: &mut View, text: &str) {
        for c in text.chars() {
            assert_eq!(view.key(Key::Character(c), NONE), Some(Request::Redraw));
        }
    }

    fn click(view: &mut View, control: Control) -> Option<Request> {
        let place = view
            .controls()
            .into_iter()
            .find(|c| c.0 == control)
            .unwrap()
            .1;
        view.click((place.x + 5.0) as i16, (place.y + 5.0) as i16, NONE)
    }

    #[test]
    fn everything_fits_on_small_screens() {
        let mut fonts = Fonts::default();
        for size in [(800, 600), (1280, 800), (1920, 1080)] {
            let mut view = with_desktops(size, 30);
            let open = |view: &mut View| {
                view.turn(Screen::Password);
                view.list_open = Some(List::Layouts);
            };
            for step in [
                (|_: &mut View| {}) as fn(&mut View),
                open,
                |view| view.list_open = Some(List::Desktops),
                |view| view.turn(Screen::Question(Ask::Deed(Deed::SwitchUser), true)),
                |view| view.turn(Screen::Question(Ask::Sure(0), false)),
                |view| view.turn(Screen::Saver),
            ] {
                step(&mut view);
                view.draw(&mut fonts);
                for (control, p) in view.controls() {
                    let (right, bottom) = (p.x + p.w, p.y + p.h);
                    assert!(p.x >= 0.0 && right <= size.0 as f32, "{control:?}");
                    assert!(p.y >= 0.0 && bottom <= size.1 as f32, "{control:?}");
                }
            }
            view.turn(Screen::Password);
            let actions = view.actions();
            assert!(actions.y + actions.h <= view.corner() + 0.1, "{size:?}");
        }
    }

    #[test]
    fn typing_starts_with_the_first_key() {
        let mut view = view((1280, 800));
        type_text(&mut view, "zażółć");
        assert_eq!(view.password(), "zażółć");
        let all = view.draw(&mut Fonts::default());
        assert_eq!(all.w, 1280.0, "also after several keys at once");
        let card = view.card();
        view.key(Key::Character(' '), NONE);
        assert_eq!(view.draw(&mut Fonts::default()).w, card.w, "only the card");
        assert_eq!(view.key(Key::Enter, NONE), Some(Request::Check));
        assert_eq!(view.key(Key::Enter, NONE), None, "one check at a time");
        assert_eq!(view.key(Key::Character('x'), NONE), None);
        view.refuse();
        assert!(view.wrong && view.password().is_empty());
        assert_eq!(view.key(Key::Enter, NONE), None, "nothing to check");
        type_text(&mut view, "a");
        assert!(!view.wrong);
        view.key(Key::Escape, NONE);
        assert_eq!((view.screen, view.password()), (Screen::Clock, ""));
        assert_eq!(view.key(Key::Escape, NONE), None);
    }

    #[test]
    fn a_password_never_moves_in_memory() {
        let mut view = view((800, 600));
        view.key(Key::Enter, NONE);
        let place = view.password().as_ptr();
        for _ in 0..2 {
            for _ in 0..MAX_PASSWORD + 5 {
                view.key(Key::Character('x'), NONE);
            }
            assert_eq!(view.password().len(), MAX_PASSWORD);
            assert_eq!(view.password().as_ptr(), place);
            view.refuse();
        }
    }

    #[test]
    fn actions_ask_first() {
        let mut view = view((1280, 800));
        view.click(5, 5, NONE);
        type_text(&mut view, "tajne");
        click(&mut view, Control::Deed(Deed::Off));
        // Enter alone does not switch anything off.
        view.key(Key::Enter, NONE);
        assert_eq!(view.screen, Screen::Password);
        click(&mut view, Control::Deed(Deed::Off));
        view.key(Key::Right, NONE);
        assert_eq!(view.key(Key::Enter, NONE), Some(Request::Do(Deed::Off)));
        assert_eq!((view.screen, view.password()), (Screen::Clock, ""));
        view.facts.preview = true;
        view.click(5, 5, NONE);
        click(&mut view, Control::Deed(Deed::Off));
        assert_eq!(click(&mut view, Control::Agree), Some(Request::Redraw));
    }

    #[test]
    fn rest_hides_what_was_typed() {
        let mut view = view((1280, 800));
        type_text(&mut view, "tajne");
        assert!(view.rest());
        assert_eq!((view.screen, view.password()), (Screen::Clock, ""));
        assert!(view.rest() && view.screen == Screen::Saver);
        assert!(!view.rest());
        assert!(view.point(3, 3) && view.screen == Screen::Clock);
    }

    #[test]
    fn the_keyboard_reaches_everything() {
        let mut view = view((1280, 800));
        view.key(Key::Enter, NONE);
        let mut seen = Vec::new();
        for _ in 0..7 {
            view.key(Key::Tab, NONE);
            seen.push(view.focus);
        }
        let deeds = Deed::ALL.map(|deed| Some(Control::Deed(deed)));
        assert_eq!(seen[..2], [Some(Control::Reveal), Some(Control::Submit)]);
        assert_eq!(seen[2..5], deeds);
        assert_eq!(seen[5..], [Some(Control::Layouts), None]);
        view.key(Key::Left, NONE);
        view.key(Key::Enter, NONE);
        assert_eq!(view.list_open, Some(List::Layouts));
        assert_eq!(
            click(&mut view, Control::Layout(1)),
            Some(Request::Layout(1))
        );
        assert_eq!(view.list_open, None);
    }

    #[test]
    fn another_desktop_is_chosen_for_one_attempt() {
        let mut view = with_desktops((1280, 800), 2);
        assert!(view.desktops().is_none(), "not beside the clock");
        view.key(Key::Enter, NONE);
        assert_eq!(view.desktop(), "");
        click(&mut view, Control::Desktops);
        click(&mut view, Control::Desktop(Some(1)));
        // Enter alone keeps this one.
        view.key(Key::Enter, NONE);
        assert_eq!((view.screen, view.desktop()), (Screen::Password, ""));
        click(&mut view, Control::Desktops);
        click(&mut view, Control::Desktop(Some(1)));
        click(&mut view, Control::Agree);
        let sure = Screen::Question(Ask::Sure(1), false);
        assert_eq!((view.screen, view.desktop()), (sure, ""));
        // The second half of a double click is no second answer.
        click(&mut view, Control::Agree);
        assert_eq!((view.screen, view.desktop()), (sure, ""));
        view.key(Key::Right, NONE);
        view.key(Key::Enter, NONE);
        assert_eq!((view.desktop(), view.list_open), ("d1", None));
        type_text(&mut view, "źle");
        assert_eq!(view.key(Key::Enter, NONE), Some(Request::Check));
        view.refuse();
        assert_eq!(view.desktop(), "d1", "a slip of the finger");
        click(&mut view, Control::Desktops);
        click(&mut view, Control::Desktop(None));
        assert_eq!(view.desktop(), "");
        view.desktop = Some(0);
        assert!(view.rest());
        assert_eq!(view.desktop(), "", "whoever comes next");
        let view = self::view((1280, 800));
        assert!(view.controls().iter().all(|c| c.0 != Control::Desktops));
    }

    #[test]
    fn the_password_can_be_marked_and_pasted_but_not_read() {
        let mut view = view((1280, 800));
        type_text(&mut view, "tajne");
        let place = view.password_place();
        let at = ((place.x + 20.0) as i16, (place.y + 20.0) as i16);
        assert_eq!(view.menu(at.0, at.1), Some(Request::Redraw));
        assert!(view.editing.is_open());
        view.draw(&mut Fonts::default());
        view.key(Key::Escape, NONE);
        assert_eq!((view.editing.is_open(), view.password()), (false, "tajne"));
        // Nothing gets out.
        view.key(Key::Command('a'), NONE);
        assert_ne!(view.key(Key::Command('c'), NONE), Some(Request::Paste));
        view.key(Key::Command('x'), NONE);
        assert_eq!(view.password(), "tajne");
        assert_eq!(view.key(Key::Command('v'), NONE), Some(Request::Paste));
        assert!(view.paste("ze schowka\ndalej"));
        assert_eq!(view.password(), "ze schowka");
        // Whoever stands here must not see what was copied.
        click(&mut view, Control::Reveal);
        assert!(!view.reveal);
        type_text(&mut view, "x");
        click(&mut view, Control::Reveal);
        assert!(!view.reveal);
        view.key(Key::Command('a'), NONE);
        view.key(Key::Backspace, NONE);
        type_text(&mut view, "y");
        click(&mut view, Control::Reveal);
        assert!(view.reveal);
        view.turn(Screen::Clock);
        assert!(!view.paste("x"), "only into the field");
    }
}
