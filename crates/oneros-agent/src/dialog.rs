//! The window that asks for a password.

use std::io;
use std::os::fd::BorrowedFd;
use std::time::Instant;

use nix::unistd::{Uid, User, getuid};
use oneros_draw::{Fonts, Icon, NORMAL, Painter, TextStyle};
use oneros_ui::controls::{SMALL, Touch, WARNING, button, wrap};
use oneros_ui::look::{SOFT, TEXT};
use oneros_ui::{
    App, Button, Clip, Editing, Fields, Held, Input, Key, Look, Outcome, Place, Request as Wish,
    Text,
};
use zeroize::Zeroize as _;

use crate::helper::{Event, Helper};
use crate::request::Request;

pub const SIZE: (f32, f32) = (480.0, 292.0);
/// PAM takes no more than 512 bytes with the end of the line.
const MAX_PASSWORD: usize = 500;
/// Wrong passwords until we give up, as elsewhere.
const TRIES: u32 = 3;
const FIELD: Place = Place::new(84.0, 158.0, 372.0, 40.0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    /// Another user whose password would do.
    User,
    Cancel,
    Submit,
}

/// Begins to check a user, for a cookie.
type Start = fn(&str, &str) -> io::Result<Helper>;

pub struct Dialog {
    request: Request,
    start: Start,
    /// Name of the program that asks.
    asker: Option<String>,
    /// Name for the system and for people. Ours is the first, if it would do.
    users: Vec<(String, String)>,
    own: bool,
    user: usize,
    helper: Option<Helper>,
    /// What the helper asked for, until it is told.
    prompt: Option<String>,
    answer: Text,
    editing: Editing,
    /// Enter was pressed. The helper may not have asked yet.
    submitted: bool,
    /// Whether this helper has got an answer.
    answered: bool,
    wrong: u32,
    /// The last answer was not right.
    refused: bool,
    note: Option<String>,
    problem: Option<String>,
    outcome: Option<bool>,
    hover: Option<Control>,
    /// `None` is the field.
    focus: Option<Control>,
}

fn names(ids: &[u32]) -> Vec<(String, String)> {
    let own = getuid().as_raw();
    let mut ids = ids.to_vec();
    // Then root, who can do everything.
    ids.sort_by_key(|id| (*id != own, *id != 0));
    ids.dedup();
    let find = |id: u32| User::from_uid(Uid::from_raw(id)).ok().flatten();
    ids.into_iter()
        .filter_map(find)
        .map(|user| {
            let full = user.gecos.to_string_lossy();
            let full = full.split(',').next().unwrap_or_default().trim();
            let shown = if full.is_empty() { &user.name } else { full };
            let shown = shown.to_owned();
            (user.name, shown)
        })
        .collect()
}

impl Dialog {
    pub fn new(request: Request, start: Start) -> Self {
        let asker = request.asker.and_then(|asker| {
            let name = std::fs::read_to_string(format!("/proc/{asker}/comm")).ok()?;
            Some(name.trim().to_owned())
        });
        let mut dialog = Self {
            asker,
            users: names(&request.users),
            own: request.users.contains(&getuid().as_raw()),
            request,
            start,
            user: 0,
            helper: None,
            prompt: None,
            answer: Text::secret(MAX_PASSWORD),
            editing: Editing::default(),
            submitted: false,
            answered: false,
            wrong: 0,
            refused: false,
            note: None,
            problem: None,
            outcome: None,
            hover: None,
            focus: None,
        };
        dialog.begin();
        dialog
    }

    /// `None` if nobody has decided.
    pub fn outcome(&self) -> Option<bool> {
        self.outcome
    }

    fn begin(&mut self) {
        (self.helper, self.prompt) = (None, None);
        (self.submitted, self.answered) = (false, false);
        let Some((name, _)) = self.users.get(self.user) else {
            self.problem = Some("Nie ma użytkownika, który mógłby to potwierdzić.".to_owned());
            return;
        };
        match (self.start)(name, &self.request.cookie) {
            Ok(helper) => self.helper = Some(helper),
            Err(error) => {
                oneros_core::note!("oneros-agent: no helper of polkit: {error}");
                self.problem = Some("Brak programu, który sprawdza hasło (polkit).".to_owned());
            }
        }
    }

    fn give_answer(&mut self) {
        let (Some(helper), true) = (&mut self.helper, self.submitted) else {
            return;
        };
        if self.prompt.take().is_none() {
            return;
        }
        // If it is gone, that is heard next.
        helper.answer(self.answer.as_str()).ok();
        self.answer.clear();
        self.answered = true;
    }

    fn submit(&mut self) {
        if self.problem.is_some() {
            return;
        }
        (self.submitted, self.refused, self.note) = (true, false, None);
        self.focus = None;
        self.give_answer();
    }

    fn heard(&mut self, event: Event) {
        match event {
            Event::Prompt { seen, text } => {
                // A second question, such as a code after the password.
                if self.answered {
                    self.submitted = false;
                }
                // Such as a code, which is no secret.
                self.answer.reveal(seen);
                self.prompt = Some(text);
                self.give_answer();
            }
            Event::Note(text) => self.note = Some(text).filter(|text| !text.is_empty()),
            Event::Ended(true) => self.outcome = Some(true),
            Event::Ended(false) if !self.answered => {
                self.helper = None;
                self.submitted = false;
                self.problem = Some("Nie udało się sprawdzić hasła.".to_owned());
            }
            Event::Ended(false) => {
                self.wrong += 1;
                self.refused = true;
                if self.wrong >= TRIES {
                    self.outcome = Some(false);
                } else {
                    self.begin();
                }
            }
        }
    }

    fn controls(&self) -> Vec<(Control, Place)> {
        let mut controls = Vec::new();
        if self.users.len() > 1 {
            controls.push((Control::User, Place::new(376.0, 118.0, 80.0, 30.0)));
        }
        controls.push((Control::Cancel, Place::new(226.0, 240.0, 110.0, 34.0)));
        controls.push((Control::Submit, Place::new(346.0, 240.0, 110.0, 34.0)));
        controls
    }

    fn find(&self, (x, y): (f32, f32)) -> Option<Control> {
        let place = self.controls().into_iter().find(|c| c.1.has(x, y));
        place.map(|c| c.0)
    }

    fn act(&mut self, control: Control, wishes: &mut Vec<Wish>) {
        match control {
            Control::User if !self.submitted => {
                self.user = (self.user + 1) % self.users.len();
                self.answer.clear();
                (self.note, self.problem, self.refused) = (None, None, false);
                self.focus = None;
                self.begin();
            }
            Control::User => {}
            Control::Cancel => wishes.push(Wish::Close),
            Control::Submit => self.submit(),
        }
    }

    /// Through the field and the controls.
    fn step(&mut self, back: bool) {
        let mut stops = vec![None];
        stops.extend(self.controls().into_iter().map(|c| Some(c.0)));
        let at = stops.iter().position(|stop| *stop == self.focus);
        let step = if back { stops.len() - 1 } else { 1 };
        self.focus = stops[(at.unwrap_or(0) + step) % stops.len()];
    }

    fn key(&mut self, key: Key, held: Held, wishes: &mut Vec<Wish>) -> bool {
        match (key, self.focus) {
            (Key::Escape, _) => wishes.push(Wish::Close),
            (Key::Tab | Key::BackTab, _) => self.step(key == Key::BackTab || held.shift),
            (Key::Enter | Key::Character(' '), Some(control)) => self.act(control, wishes),
            (Key::Enter, None) => self.submit(),
            // The answer is on its way.
            _ if self.submitted => return false,
            _ => {
                if !self.answer.key(key, held) {
                    return false;
                }
                self.edited();
            }
        }
        true
    }

    fn edited(&mut self) {
        (self.focus, self.refused) = (None, false);
    }

    fn draw_field(&self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        let Place { x, y, w, h } = FIELD;
        painter.rounded(x, y, w, h, 8.0, look.field);
        let line = match (self.refused, self.focus) {
            (true, _) => WARNING.into(),
            (_, None) => look.accent.into(),
            _ => look.line,
        };
        painter.outline(x, y, w, h, 8.0, line);
        let (left, middle, room) = (x + 14.0, y + h / 2.0, w - 32.0);
        if self.answer.is_empty() && !self.submitted {
            {
                let asked = self.prompt.as_deref();
                let asked = asked.unwrap_or_default().trim_end_matches([':', ' ']);
                let usual = ["", "Password", "Hasło"].contains(&asked);
                let hint = if usual { "Hasło" } else { asked };
                painter.text_within(fonts, hint, left + 6.0, middle, NORMAL, look.muted, room);
            }
        }
        let at = (left, middle);
        if self.submitted {
            self.answer.draw_still(painter, fonts, at, room);
        } else {
            self.answer.draw(painter, fonts, look, at, room);
        }
    }

    /// The line below the field.
    fn status(&self) -> Option<(&str, bool)> {
        if let Some(problem) = &self.problem {
            return Some((problem, true));
        }
        if self.submitted {
            return Some(("Sprawdzam…", false));
        }
        // PAM tells better what is wrong, such as a locked account.
        if let Some(note) = &self.note {
            return Some((note, self.refused));
        }
        self.refused
            .then_some(("Błędne hasło. Spróbuj ponownie.", true))
    }
}

impl Fields for Dialog {
    fn editing(&mut self) -> &mut Editing {
        &mut self.editing
    }

    fn room(&self) -> (f32, f32) {
        SIZE
    }

    fn field_at(&mut self, at: (f32, f32)) -> Option<&mut Text> {
        if !FIELD.has(at.0, at.1) || self.submitted {
            return None;
        }
        self.focus = None;
        Some(&mut self.answer)
    }

    fn field(&mut self) -> Option<&mut Text> {
        (!self.submitted).then_some(&mut self.answer)
    }

    fn is_mostly_text(&self) -> bool {
        true
    }
}

impl App for Dialog {
    fn title(&self) -> String {
        "Wymagane hasło".to_owned()
    }

    fn resized(&mut self, _size: (f32, f32)) {}

    fn input(&mut self, input: Input, wishes: &mut Vec<Wish>) -> bool {
        match self.edit(&input, wishes) {
            Outcome::Ignored => {}
            Outcome::Edited => {
                self.edited();
                return true;
            }
            outcome => return outcome == Outcome::Redraw,
        }
        match input {
            Input::Pasted(Clip::Text(mut text)) => {
                if let Some(answer) = self.field() {
                    answer.insert(&text);
                    self.edited();
                }
                text.zeroize();
                true
            }
            Input::Key(key, held) => self.key(key, held, wishes),
            Input::Press {
                at,
                button: Button::Main,
                ..
            } => {
                if let Some(control) = self.find(at) {
                    self.act(control, wishes);
                }
                true
            }
            Input::Point(at) => {
                let hover = at.and_then(|at| self.find(at));
                std::mem::replace(&mut self.hover, hover) != hover
            }
            _ => false,
        }
    }

    fn draw(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        painter.clear(0.0, 0.0, SIZE.0, SIZE.1);
        painter.rounded(24.0, 24.0, 44.0, 44.0, 22.0, look.raised);
        painter.icon(Icon::Lock, 35.0, 35.0, 22.0, look.accent);
        let title = if self.own {
            "Potwierdź hasłem"
        } else {
            "Potrzebne hasło administratora"
        };
        let (left, room) = (84.0, 372.0);
        painter.text(fonts, title, left, 34.0, TextStyle::strong(15.0), TEXT);
        let scale = painter.scale();
        let mut width = |text: &str| fonts.width(text, NORMAL, scale);
        let lines = wrap(&self.request.message, room, 2, &mut width);
        for (at, line) in lines.iter().enumerate() {
            let middle = 58.0 + at as f32 * 18.0;
            painter.text_within(fonts, line, left, middle, NORMAL, SOFT, room);
        }
        let mut origin = self.request.action.clone();
        if let Some(asker) = &self.asker {
            origin = format!("{asker} · {origin}");
        }
        painter.text_within(fonts, &origin, left, 98.0, SMALL, look.muted, room);

        if let Some((_, name)) = self.users.get(self.user) {
            painter.icon(Icon::User, left, 125.0, 16.0, SOFT);
            painter.text_within(fonts, name, left + 24.0, 133.0, NORMAL, TEXT, 250.0);
        }
        self.draw_field(painter, fonts, look);
        if let Some((text, warning)) = self.status() {
            let color = if warning { WARNING } else { SOFT };
            painter.text_within(fonts, text, left, 216.0, SMALL, color, room);
        }
        for (control, place) in self.controls() {
            let touch = Touch {
                hover: self.hover == Some(control),
                focus: self.focus == Some(control),
            };
            let (word, main) = match control {
                Control::User => ("Zmień", false),
                Control::Cancel => ("Anuluj", false),
                Control::Submit => ("Potwierdź", self.problem.is_none()),
            };
            button(painter, fonts, look, word, place, main, touch);
        }
        self.editing.draw(painter, fonts, look);
    }

    fn deadline(&self) -> Option<Instant> {
        self.editing.deadline()
    }

    fn sources(&self) -> Vec<BorrowedFd<'_>> {
        self.helper.iter().map(Helper::source).collect()
    }

    fn wake(&mut self) -> bool {
        let events = self.helper.as_mut().map(Helper::hear).unwrap_or_default();
        let changed = self.hold() || !events.is_empty();
        for event in events {
            self.heard(event);
        }
        changed
    }

    fn done(&self) -> bool {
        self.outcome.is_some()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::os::unix::net::UnixStream;

    use super::*;
    use oneros_core::appearance::Appearance;

    thread_local! {
        /// The other ends of the helpers that were started.
        static STARTED: RefCell<Vec<UnixStream>> = const { RefCell::new(Vec::new()) };
    }

    fn start(user: &str, cookie: &str) -> io::Result<Helper> {
        let (ours, theirs) = UnixStream::pair()?;
        STARTED.with_borrow_mut(|started| started.push(theirs));
        Helper::new(ours, &format!("{user}\n{cookie}\n"))
    }

    fn dialog(start: Start) -> Dialog {
        let request = Request {
            action: "org.example.act".to_owned(),
            message: "Długie zdanie o tym, co się stanie. ".repeat(20),
            asker: Some(std::process::id()),
            cookie: "7-abc".to_owned(),
            users: vec![0],
        };
        Dialog::new(request, start)
    }

    fn typing(dialog: &mut Dialog, text: &str) {
        for c in text.chars() {
            dialog.input(Input::Key(Key::Character(c), Held::default()), &mut vec![]);
        }
        dialog.input(Input::Key(Key::Enter, Held::default()), &mut vec![]);
    }

    fn say(text: &str) {
        STARTED.with_borrow_mut(|started| {
            started
                .last_mut()
                .unwrap()
                .write_all(text.as_bytes())
                .unwrap();
        });
    }

    /// What the newest helper was told, without the lines at its start.
    fn told(lines: usize) -> Vec<String> {
        STARTED.with_borrow(|started| {
            let reader = BufReader::new(started.last().unwrap());
            reader.lines().take(lines).map(Result::unwrap).collect()
        })
    }

    #[test]
    fn a_password_is_checked() {
        let mut dialog = dialog(start);
        // Faster than the helper.
        typing(&mut dialog, "źle");
        assert_eq!(dialog.answer.as_str(), "źle");
        say("PAM_PROMPT_ECHO_OFF Password: \n");
        assert!(dialog.wake());
        assert_eq!(told(3), ["root", "7-abc", "źle"]);
        assert!(dialog.answer.is_empty() && !dialog.done());

        say("FAILURE\n");
        dialog.wake();
        assert!(dialog.refused && !dialog.done());
        // Another helper asks again, and then for a code.
        say("PAM_PROMPT_ECHO_OFF Password: \n");
        dialog.wake();
        typing(&mut dialog, "dobrze");
        assert_eq!(told(3), ["root", "7-abc", "dobrze"]);
        say("PAM_PROMPT_ECHO_ON Code: \n");
        dialog.wake();
        assert!(!dialog.submitted);
        typing(&mut dialog, "123");
        assert_eq!(told(1), ["123"]);
        say("SUCCESS\n");
        dialog.wake();
        assert_eq!((dialog.done(), dialog.outcome()), (true, Some(true)));
    }

    #[test]
    fn three_wrong_passwords_are_enough() {
        let mut dialog = dialog(start);
        for _ in 0..TRIES {
            assert!(!dialog.done());
            say("PAM_PROMPT_ECHO_OFF Password: \n");
            dialog.wake();
            typing(&mut dialog, "źle");
            say("FAILURE\n");
            dialog.wake();
        }
        assert_eq!(dialog.outcome(), Some(false));
    }

    #[test]
    fn a_broken_helper_is_not_started_for_ever() {
        let mut broken = dialog(start);
        say("FAILURE\n");
        broken.wake();
        assert!(broken.problem.is_some() && broken.sources().is_empty());
        let before = STARTED.with_borrow(Vec::len);
        typing(&mut broken, "x");
        assert_eq!(STARTED.with_borrow(Vec::len), before);

        let missing = dialog(|_, _| Err(io::ErrorKind::NotFound.into()));
        assert!(missing.problem.is_some() && !missing.done());
    }

    #[test]
    fn passwords_never_move_in_memory() {
        let mut dialog = dialog(start);
        let place = dialog.answer.as_str().as_ptr();
        for _ in 0..2 * MAX_PASSWORD {
            dialog.input(
                Input::Key(Key::Character('x'), Held::default()),
                &mut vec![],
            );
        }
        assert_eq!(dialog.answer.as_str().len(), MAX_PASSWORD);
        assert_eq!(dialog.answer.as_str().as_ptr(), place);
    }

    #[test]
    fn a_password_can_be_pasted_but_not_copied() {
        let mut dialog = dialog(start);
        let mut wishes = Vec::new();
        let command = |letter| Input::Key(Key::Command(letter), Held::default());
        dialog.input(command('v'), &mut wishes);
        assert_eq!(wishes, [Wish::Paste]);
        let clip = Clip::Text("tajne hasło\n".to_owned());
        dialog.input(Input::Pasted(clip), &mut wishes);
        assert_eq!(dialog.answer.as_str(), "tajne hasło");
        for letter in ['a', 'c', 'x'] {
            dialog.input(command(letter), &mut wishes);
        }
        assert_eq!((dialog.answer.as_str(), wishes.len()), ("tajne hasło", 1));
        let press = Input::Press {
            at: (FIELD.x + 40.0, FIELD.y + 10.0),
            button: Button::Menu,
            twice: false,
            held: Held::default(),
        };
        assert!(dialog.input(press, &mut wishes) && dialog.editing.is_open());
        // Escape closes the menu, not the question.
        dialog.input(Input::Key(Key::Escape, Held::default()), &mut wishes);
        assert!(!dialog.editing.is_open() && wishes.len() == 1);
    }

    #[test]
    fn everything_fits_and_can_be_left() {
        let mut dialog = dialog(start);
        dialog.users.push(("anna".to_owned(), "Anna".to_owned()));
        for (control, p) in dialog.controls() {
            assert!(p.x + p.w <= SIZE.0 && p.y + p.h <= SIZE.1, "{control:?}");
        }
        let mut painter = Painter::new(1.0, (SIZE.0 as u32, SIZE.1 as u32)).unwrap();
        let look = Look::for_window(&Appearance::default(), None);
        dialog.draw(&mut painter, &mut Fonts::default(), &look);

        let mut wishes = Vec::new();
        for _ in 0..2 {
            dialog.input(Input::Key(Key::Tab, Held::default()), &mut wishes);
        }
        assert_eq!(dialog.focus, Some(Control::Cancel));
        dialog.input(Input::Key(Key::Enter, Held::default()), &mut wishes);
        dialog.input(Input::Key(Key::Escape, Held::default()), &mut wishes);
        assert_eq!(wishes, [Wish::Close, Wish::Close]);
        assert_eq!(dialog.outcome(), None);
    }
}
