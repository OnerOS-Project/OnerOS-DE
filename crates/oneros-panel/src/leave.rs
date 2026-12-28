//! Power and account: what to do, and the question before doing it.

use oneros_draw::{Fonts, Icon, NORMAL, Painter, STRONG, TextStyle};

use crate::menu::Action;
use crate::system::Power;
use oneros_ui::Key;
use oneros_ui::look::{Look, SOFT, TEXT};

const LIST: (f32, f32) = (232.0, 144.0);
const QUESTION: (f32, f32) = (320.0, 150.0);
const PADDING: f32 = 18.0;
const ROW: f32 = 44.0;
const ANSWER: (f32, f32) = (76.0, 36.0);
const SMALL: TextStyle = TextStyle::normal(11.0);

/// What this session allows.
#[derive(Clone, Copy, Debug, Default)]
pub struct Abilities {
    /// Whether the computer is ours to switch off.
    pub power: bool,
    pub log_out: bool,
    pub lock: bool,
    /// Open windows, which would close.
    pub windows: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Power,
    Account,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Deed {
    Suspend,
    Restart,
    Off,
    Lock,
    SwitchUser,
    LogOut,
}

impl Deed {
    /// Name, icon, question and the word on the button.
    fn texts(self) -> (&'static str, Icon, &'static str, &'static str) {
        match self {
            Self::Suspend => ("Uśpij", Icon::Sleep, "Uśpić komputer?", "Uśpij"),
            Self::Restart => (
                "Uruchom ponownie",
                Icon::Restart,
                "Uruchomić ponownie?",
                "Uruchom ponownie",
            ),
            Self::Off => ("Wyłącz", Icon::Power, "Wyłączyć komputer?", "Wyłącz"),
            Self::Lock => ("Zablokuj", Icon::Lock, "", ""),
            Self::SwitchUser => ("Przełącz użytkownika", Icon::Switch, "", ""),
            Self::LogOut => ("Wyloguj", Icon::LogOut, "Wylogować się?", "Wyloguj"),
        }
    }

    /// Why this cannot be done here.
    fn obstacle(self, abilities: Abilities) -> Option<&'static str> {
        match self {
            Self::Suspend | Self::Restart | Self::Off => {
                (!abilities.power).then_some("Niedostępne w sesji w oknie")
            }
            Self::Lock => (!abilities.lock).then_some("Brak pliku /etc/pam.d/oneros-lock"),
            Self::SwitchUser => Some("Dostępne na ekranie blokady"),
            Self::LogOut => (!abilities.log_out).then_some("Brak sesji do zakończenia"),
        }
    }

    fn action(self) -> Option<Action> {
        match self {
            Self::Suspend => Some(Action::Power(Power::Suspend)),
            Self::Restart => Some(Action::Power(Power::Restart)),
            Self::Off => Some(Action::Power(Power::Off)),
            Self::LogOut => Some(Action::LogOut),
            Self::Lock => Some(Action::Lock),
            Self::SwitchUser => None,
        }
    }
}

/// What came of a click or key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// Go back to the start menu.
    Close,
    Redraw,
    Do(Action),
    Nothing,
}

pub struct Leave {
    pub group: Group,
    abilities: Abilities,
    asking: Option<Deed>,
    /// Chosen row, or answer: 0 cancels and 1 agrees.
    current: usize,
}

impl Leave {
    pub fn new(group: Group, abilities: Abilities) -> Self {
        Self {
            group,
            abilities,
            asking: None,
            current: 0,
        }
    }

    fn deeds(&self) -> [Deed; 3] {
        match self.group {
            Group::Power => [Deed::Suspend, Deed::Restart, Deed::Off],
            Group::Account => [Deed::Lock, Deed::SwitchUser, Deed::LogOut],
        }
    }

    fn size(&self) -> (f32, f32) {
        if self.asking.is_some() {
            QUESTION
        } else {
            LIST
        }
    }

    /// Width of the button that agrees.
    fn agree(deed: Deed) -> f32 {
        if deed == Deed::Restart { 142.0 } else { 84.0 }
    }

    /// Row or answer at a position from the top left corner.
    fn at(&self, x: f32, y: f32) -> Option<usize> {
        let (width, height) = self.size();
        if !(0.0..width).contains(&x) || !(0.0..height).contains(&y) {
            return None;
        }
        let Some(deed) = self.asking else {
            let row = ((y - 6.0) / ROW).floor();
            return (0.0..3.0).contains(&row).then_some(row as usize);
        };
        let top = height - PADDING - ANSWER.1;
        let agree = width - PADDING - Self::agree(deed);
        let cancel = agree - 8.0 - ANSWER.0;
        if !(top..top + ANSWER.1).contains(&y) || x >= width - PADDING {
            None
        } else if x >= agree {
            Some(1)
        } else {
            (cancel..agree - 8.0).contains(&x).then_some(0)
        }
    }

    /// Position from the corner at the lower right, where this is drawn.
    fn local(&self, x: f32, y: f32, corner: (f32, f32)) -> (f32, f32) {
        let (width, height) = self.size();
        (x - corner.0 + width, y - corner.1 + height)
    }

    /// The pointer moved. Returns whether to draw.
    pub fn point(&mut self, x: f32, y: f32, corner: (f32, f32)) -> bool {
        let (x, y) = self.local(x, y, corner);
        self.at(x, y)
            .is_some_and(|at| std::mem::replace(&mut self.current, at) != at)
    }

    pub fn click(&mut self, x: f32, y: f32, corner: (f32, f32)) -> Reply {
        let (x, y) = self.local(x, y, corner);
        let (width, height) = self.size();
        if !(0.0..width).contains(&x) || !(0.0..height).contains(&y) {
            return Reply::Close;
        }
        self.at(x, y).map_or(Reply::Nothing, |at| self.choose(at))
    }

    fn choose(&mut self, at: usize) -> Reply {
        if let Some(deed) = self.asking {
            let action = deed.action().filter(|_| at == 1);
            return action.map_or(Reply::Close, Reply::Do);
        }
        let deed = self.deeds()[at];
        if deed.obstacle(self.abilities).is_some() {
            return Reply::Nothing;
        }
        // Nothing is lost by locking.
        if deed == Deed::Lock {
            return Reply::Do(Action::Lock);
        }
        (self.asking, self.current) = (Some(deed), 1);
        Reply::Redraw
    }

    pub fn key(&mut self, key: Key) -> Reply {
        let count = if self.asking.is_some() { 2 } else { 3 };
        match key {
            Key::Escape => return Reply::Close,
            Key::Enter | Key::Character(' ') => return self.choose(self.current),
            Key::Down | Key::Right | Key::Tab => self.current = (self.current + 1) % count,
            Key::Up | Key::Left => self.current = (self.current + count - 1) % count,
            _ => return Reply::Nothing,
        }
        Reply::Redraw
    }

    pub fn draw(&self, painter: &mut Painter, fonts: &mut Fonts, look: &Look, corner: (f32, f32)) {
        let (width, height) = self.size();
        let (left, top) = (corner.0 - width, corner.1 - height);
        painter.rounded(left, top, width, height, 12.0, look.raised);
        painter.outline(left, top, width, height, 12.0, look.line);
        if let Some(deed) = self.asking {
            return self.draw_question(painter, fonts, look, (left, top), deed);
        }
        for (row, deed) in self.deeds().into_iter().enumerate() {
            let (name, icon, ..) = deed.texts();
            let y = top + 6.0 + row as f32 * ROW;
            let middle = y + ROW / 2.0;
            let obstacle = deed.obstacle(self.abilities);
            if row == self.current {
                painter.rounded(left + 6.0, y, width - 12.0, ROW, 8.0, look.line);
            }
            let (x, room) = (left + 48.0, width - 60.0);
            let style = TextStyle::normal(14.0);
            if let Some(obstacle) = obstacle {
                painter.icon(icon, left + 18.0, middle - 9.0, 18.0, look.muted);
                painter.text_within(fonts, name, x, middle - 8.0, style, look.muted, room);
                painter.text_within(fonts, obstacle, x, middle + 9.0, SMALL, look.muted, room);
            } else {
                painter.icon(icon, left + 18.0, middle - 9.0, 18.0, TEXT);
                painter.text_within(fonts, name, x, middle, style, TEXT, room);
            }
        }
    }

    fn draw_question(
        &self,
        painter: &mut Painter,
        fonts: &mut Fonts,
        look: &Look,
        (left, top): (f32, f32),
        deed: Deed,
    ) {
        let (_, icon, question, agree) = deed.texts();
        let dark = look.accent.foreground();
        let (x, y) = (left + PADDING, top + PADDING);
        painter.rounded(x, y, 60.0, 60.0, 30.0, look.accent);
        painter.icon(icon, x + 15.0, y + 15.0, 30.0, dark);
        let (x, room) = (x + 76.0, QUESTION.0 - 2.0 * PADDING - 76.0);
        let title = TextStyle::strong(16.0);
        painter.text_within(fonts, question, x, y + 11.0, title, TEXT, room);
        let windows = format!("Otwarte okna: {}.", self.abilities.windows);
        let note = match (deed, self.abilities.windows) {
            (Deed::Suspend, _) => ["Programy zostaną otwarte.", ""],
            (_, 0) => ["Nie ma otwartych okien.", ""],
            _ => [windows.as_str(), "Zapisz w nich zmiany."],
        };
        for (line, text) in note.into_iter().enumerate() {
            let middle = y + 33.0 + line as f32 * 18.0;
            painter.text_within(fonts, text, x, middle, NORMAL, SOFT, room);
        }
        let y = top + QUESTION.1 - PADDING - ANSWER.1;
        let width = Self::agree(deed);
        let x = left + QUESTION.0 - PADDING - width;
        painter.rounded(x, y, width, ANSWER.1, 8.0, look.accent);
        let middle = y + ANSWER.1 / 2.0;
        painter.centered(fonts, agree, x + width / 2.0, middle, STRONG, dark);
        let cancel = x - 8.0 - ANSWER.0;
        painter.outline(cancel, y, ANSWER.0, ANSWER.1, 8.0, look.line);
        let center = cancel + ANSWER.0 / 2.0;
        painter.centered(fonts, "Anuluj", center, middle, NORMAL, TEXT);
        let (x, width) = if self.current == 1 {
            (x, width)
        } else {
            (cancel, ANSWER.0)
        };
        painter.outline(x, y, width, ANSWER.1, 8.0, TEXT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CORNER: (f32, f32) = (400.0, 500.0);
    const ALL: Abilities = Abilities {
        power: true,
        log_out: true,
        lock: true,
        windows: 3,
    };

    #[test]
    fn everything_that_ends_programs_asks_first() {
        for (group, row, action) in [
            (Group::Power, 0, Action::Power(Power::Suspend)),
            (Group::Power, 1, Action::Power(Power::Restart)),
            (Group::Power, 2, Action::Power(Power::Off)),
            (Group::Account, 2, Action::LogOut),
        ] {
            let mut leave = Leave::new(group, ALL);
            let y = 500.0 - LIST.1 + 6.0 + (row as f32 + 0.5) * ROW;
            assert_eq!(leave.click(300.0, y, CORNER), Reply::Redraw);
            let answers = 500.0 - PADDING - 10.0;
            assert_eq!(leave.click(370.0, answers, CORNER), Reply::Do(action));
            let agree = 400.0 - PADDING - Leave::agree(leave.asking.unwrap());
            assert_eq!(leave.click(agree - 20.0, answers, CORNER), Reply::Close);
            assert_eq!(leave.click(370.0, 400.0, CORNER), Reply::Nothing);
            assert_eq!(leave.click(10.0, 10.0, CORNER), Reply::Close);
            // Enter agrees, unless the other answer was chosen.
            assert_eq!(leave.key(Key::Enter), Reply::Do(action));
            leave.key(Key::Left);
            assert_eq!(leave.key(Key::Enter), Reply::Close);
        }
    }

    #[test]
    fn what_cannot_be_done_does_nothing() {
        let nothing = Abilities::default();
        for group in [Group::Power, Group::Account] {
            let mut leave = Leave::new(group, nothing);
            assert_eq!(leave.key(Key::Enter), Reply::Nothing);
            leave.key(Key::Down);
            assert_eq!(leave.key(Key::Enter), Reply::Nothing);
            assert_eq!(leave.key(Key::Escape), Reply::Close);
        }
    }

    #[test]
    fn locking_needs_no_question() {
        let mut leave = Leave::new(Group::Account, ALL);
        assert_eq!(leave.key(Key::Enter), Reply::Do(Action::Lock));
        leave.key(Key::Down);
        assert_eq!(leave.key(Key::Enter), Reply::Nothing, "switching the user");
    }
}
