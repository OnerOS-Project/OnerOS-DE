//! Notifications: the ones on the screen, and those that wait in the action
//! center.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use chrono::{DateTime, Local};
use oneros_draw::{Fonts, Icon, NORMAL, Painter, Pixmap, STRONG};
use oneros_icons::Shelf;
use oneros_ui::controls::wrap;
use oneros_ui::look::{Look, Place, SOFT, TEXT};

use crate::post::{Notice, Reason, Stay, Urgency, Word};

/// Older ones go when there are more.
const MOST: usize = 50;
/// On the screen at once.
const SHOWN: usize = 3;
/// What programs may ask for.
const SHORTEST: Duration = Duration::from_secs(2);
const LONGEST: Duration = Duration::from_secs(60);
const WIDTH: f32 = 360.0;
pub const RADIUS: f32 = 12.0;
const TILE: f32 = 38.0;
const LEFT: f32 = 62.0;
const LINE: f32 = 17.0;
/// Lines of text on the screen, and of an opened one in the action center.
const LINES: usize = 3;
pub const MORE_LINES: usize = 6;
const BUTTON: f32 = 30.0;
/// Pixels of an icon from the theme.
const PICTURE: u32 = 64;

pub struct Kept {
    pub notice: Notice,
    pub when: DateTime<Local>,
}

struct Shown {
    id: u32,
    until: Option<Instant>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    /// The whole card.
    Open(u32),
    Close(u32),
    /// Position among the buttons.
    Button(u32, usize),
}

/// All of them, the newest first.
#[derive(Default)]
pub struct Notices {
    list: VecDeque<Kept>,
    shown: Vec<Shown>,
    /// The pointer rests on them since then, so they stay.
    held: Option<Instant>,
    /// Something came that nobody has looked at.
    pub unread: bool,
    controls: Vec<(Control, Place)>,
    hover: Option<Control>,
}

impl Notices {
    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn is_shown(&self) -> bool {
        !self.shown.is_empty()
    }

    fn get(&self, id: u32) -> Option<&Kept> {
        self.list.iter().find(|kept| kept.notice.id == id)
    }

    /// Something new. `quiet` keeps it off the screen, unless it is critical;
    /// on a `locked` one nothing appears. Returns what to tell the programs.
    pub fn add(
        &mut self,
        notice: Notice,
        usual: Duration,
        (quiet, locked): (bool, bool),
        now: Instant,
    ) -> Vec<Word> {
        let id = notice.id;
        let time = match notice.stay {
            _ if notice.urgency == Urgency::Critical => None,
            Stay::Always => None,
            Stay::Usual => Some(usual),
            Stay::For(time) => Some(time.clamp(SHORTEST, LONGEST)),
        };
        let visible = !locked && (!quiet || notice.urgency == Urgency::Critical);
        // The same number again takes the place of the old one.
        self.list.retain(|kept| kept.notice.id != id);
        self.shown.retain(|shown| shown.id != id);
        let mut words = Vec::new();
        if !visible && notice.transient {
            // It is not worth keeping, and nobody can see it.
            return vec![Word::Closed(id, Reason::Expired)];
        }
        self.list.push_front(Kept {
            notice,
            when: Local::now(),
        });
        self.unread = true;
        if visible {
            let until = time.map(|time| now + time);
            self.shown.insert(0, Shown { id, until });
            while self.shown.len() > SHOWN {
                // Critical ones and those without a time go last.
                let at = self.shown.iter().rposition(|shown| shown.until.is_some());
                let shown = self.shown.remove(at.unwrap_or(SHOWN));
                words.extend(self.leave(shown.id));
            }
        }
        while self.list.len() > MOST {
            if let Some(old) = self.list.pop_back() {
                self.shown.retain(|shown| shown.id != old.notice.id);
                words.push(Word::Closed(old.notice.id, Reason::Expired));
            }
        }
        words
    }

    /// It has left the screen. Those that nobody wants to keep are gone.
    fn leave(&mut self, id: u32) -> Option<Word> {
        let transient = self.get(id)?.notice.transient;
        transient.then(|| self.remove(id, Reason::Expired))?
    }

    pub fn remove(&mut self, id: u32, reason: Reason) -> Option<Word> {
        let before = self.list.len();
        self.list.retain(|kept| kept.notice.id != id);
        self.shown.retain(|shown| shown.id != id);
        self.unread &= !self.list.is_empty();
        (self.list.len() < before).then_some(Word::Closed(id, reason))
    }

    pub fn clear(&mut self) -> Vec<Word> {
        self.shown.clear();
        self.unread = false;
        let ids = self.list.drain(..).map(|kept| kept.notice.id);
        ids.map(|id| Word::Closed(id, Reason::Dismissed)).collect()
    }

    /// Take all of them off the screen, such as when it is locked.
    pub fn hide(&mut self) -> Vec<Word> {
        self.held = None;
        let shown = std::mem::take(&mut self.shown);
        shown.iter().filter_map(|s| self.leave(s.id)).collect()
    }

    /// When the next one leaves the screen.
    pub fn deadline(&self) -> Option<Instant> {
        if self.held.is_some() {
            return None;
        }
        self.shown.iter().filter_map(|shown| shown.until).min()
    }

    pub fn expire(&mut self, now: Instant) -> Vec<Word> {
        let over = |shown: &Shown| shown.until.is_some_and(|until| until <= now);
        let ids: Vec<u32> = self
            .shown
            .iter()
            .filter(|shown| over(shown))
            .map(|shown| shown.id)
            .collect();
        self.shown.retain(|shown| !over(shown));
        ids.into_iter().filter_map(|id| self.leave(id)).collect()
    }

    /// The pointer is here, or has left. Returns whether to draw.
    pub fn point(&mut self, at: Option<(f32, f32)>, now: Instant) -> bool {
        if at.is_some() {
            self.held.get_or_insert(now);
        } else if let Some(held) = self.held.take() {
            for until in self.shown.iter_mut().filter_map(|s| s.until.as_mut()) {
                *until += now - held;
            }
        }
        let hover = at.and_then(|at| self.at(at));
        std::mem::replace(&mut self.hover, hover) != hover
    }

    fn at(&self, (x, y): (f32, f32)) -> Option<Control> {
        // The parts of a card come before the card.
        let mut all = self.controls.iter();
        all.find(|(_, place)| place.has(x, y)).map(|c| c.0)
    }

    pub fn click(&mut self, at: (f32, f32)) -> Vec<Word> {
        match self.at(at) {
            Some(Control::Close(id)) => self.remove(id, Reason::Dismissed).into_iter().collect(),
            Some(Control::Open(id)) => self.open(id),
            Some(Control::Button(id, at)) => {
                let kept = self.get(id).and_then(|kept| kept.notice.buttons.get(at));
                let Some((key, _)) = kept.cloned() else {
                    return Vec::new();
                };
                self.choose(id, key)
            }
            None => Vec::new(),
        }
    }

    /// The text was clicked: do what the program offers, or only put it away.
    pub fn open(&mut self, id: u32) -> Vec<Word> {
        if self.get(id).is_some_and(|kept| kept.notice.opens) {
            return self.choose(id, crate::post::OPEN.to_owned());
        }
        self.shown.retain(|shown| shown.id != id);
        self.leave(id).into_iter().collect()
    }

    fn choose(&mut self, id: u32, key: String) -> Vec<Word> {
        let mut words = vec![Word::Chosen(id, key)];
        if self.get(id).is_some_and(|kept| kept.notice.resident) {
            self.shown.retain(|shown| shown.id != id);
        } else {
            words.extend(self.remove(id, Reason::Dismissed));
        }
        words
    }

    /// Draw the ones on the screen, as large as they need it.
    pub fn draw(
        &mut self,
        fonts: &mut Fonts,
        look: &Look,
        shelf: &Shelf,
        scale: f32,
    ) -> Option<Pixmap> {
        let mut controls = Vec::new();
        struct Card {
            id: u32,
            lines: Vec<String>,
            height: f32,
        }
        let room = WIDTH - LEFT - 16.0;
        let mut cards = Vec::new();
        for shown in &self.shown {
            let Some(notice) = self.get(shown.id).map(|kept| &kept.notice) else {
                continue;
            };
            let lines = lines(&notice.body, fonts, scale, room, LINES);
            let text = 34.0 + LINE * lines.len() as f32 + 8.0;
            let buttons = if notice.buttons.is_empty() {
                0.0
            } else {
                BUTTON + 10.0
            };
            cards.push(Card {
                id: shown.id,
                lines,
                height: text.max(TILE + 20.0) + buttons,
            });
        }
        let height: f32 = cards.iter().map(|card| card.height).sum();
        let size = |v: f32| (v * scale).round() as u32;
        let mut painter = Painter::new(scale, (size(WIDTH), size(height)))?;
        painter.fill(0.0, 0.0, WIDTH, height, look.solid);
        let mut y = 0.0;
        for card in cards {
            let kept = self.get(card.id)?;
            let notice = &kept.notice;
            let close = Place::new(WIDTH - 40.0, y + 6.0, 32.0, 28.0);
            if y > 0.0 {
                painter.fill(12.0, y, WIDTH - 24.0, 1.0, look.line);
            }
            let warn = notice.urgency == Urgency::Critical;
            if warn {
                painter.rounded(5.0, y + 12.0, 3.0, card.height - 24.0, 1.5, look.accent);
            }
            draw_picture(&mut painter, look, shelf, notice, (12.0, y + 10.0));
            let title = title(notice);
            let wide = WIDTH - LEFT - 46.0;
            painter.text_within(fonts, title, LEFT, y + 20.0, STRONG, TEXT, wide);
            for (at, line) in card.lines.iter().enumerate() {
                let middle = y + 40.0 + LINE * at as f32;
                painter.text_within(fonts, line, LEFT, middle, NORMAL, SOFT, room);
            }
            let pointed = self.hover == Some(Control::Close(card.id));
            if pointed {
                painter.rounded(close.x, close.y, close.w, close.h, 7.0, look.line);
            }
            let color = if pointed { TEXT } else { SOFT };
            painter.icon(Icon::Close, close.x + 10.0, close.y + 8.0, 12.0, color);
            controls.push((Control::Close(card.id), close));
            let count = notice.buttons.len() as f32;
            let wide = (WIDTH - 24.0 - 8.0 * (count - 1.0)) / count;
            let mut buttons = Vec::new();
            for (at, (_, text)) in notice.buttons.iter().enumerate() {
                let x = 12.0 + at as f32 * (wide + 8.0);
                let place = Place::new(x, y + card.height - BUTTON - 10.0, wide, BUTTON);
                let control = Control::Button(card.id, at);
                let back = if self.hover == Some(control) {
                    look.line
                } else {
                    look.raised
                };
                painter.rounded(place.x, place.y, place.w, place.h, 8.0, back);
                let used = fonts.width(text, NORMAL, scale).min(wide - 16.0);
                let (x, middle) = (place.x + (wide - used) / 2.0, place.y + BUTTON / 2.0);
                painter.text_within(fonts, text, x, middle, NORMAL, TEXT, wide - 16.0);
                buttons.push((control, place));
            }
            controls.extend(buttons);
            let whole = Place::new(0.0, y, WIDTH, card.height);
            controls.push((Control::Open(card.id), whole));
            y += card.height;
        }
        self.controls = controls;
        painter.outline(0.0, 0.0, WIDTH, height, RADIUS, look.line);
        Some(painter.pixmap().clone())
    }

    /// For the action center.
    pub fn rows(&self, fonts: &mut Fonts, shelf: &Shelf, scale: f32, room: f32) -> Vec<Row> {
        let row = |kept: &Kept| {
            let notice = &kept.notice;
            Row {
                id: notice.id,
                title: title(notice).to_owned(),
                app: notice.app.clone(),
                lines: lines(&notice.body, fonts, scale, room, MORE_LINES),
                when: kept.when,
                picture: picture(notice, shelf),
                opens: notice.opens,
            }
        };
        self.list.iter().map(row).collect()
    }
}

/// One in the action center.
#[derive(Clone)]
pub struct Row {
    pub id: u32,
    pub title: String,
    pub app: String,
    pub lines: Vec<String>,
    pub when: DateTime<Local>,
    pub picture: Option<Pixmap>,
    pub opens: bool,
}

impl Row {
    /// How long ago it came.
    pub fn age(&self, now: &DateTime<Local>) -> String {
        let passed = now.signed_duration_since(self.when);
        match (passed.num_minutes(), passed.num_hours()) {
            (..1, _) => "teraz".to_owned(),
            (minutes, 0) => format!("{minutes} min"),
            _ if self.when.date_naive() == now.date_naive() => {
                self.when.format("%H:%M").to_string()
            }
            _ => self.when.format("%d.%m").to_string(),
        }
    }
}

fn title(notice: &Notice) -> &str {
    if notice.title.is_empty() {
        &notice.app
    } else {
        &notice.title
    }
}

fn lines(text: &str, fonts: &mut Fonts, scale: f32, room: f32, most: usize) -> Vec<String> {
    let mut width = |text: &str| fonts.width(text, NORMAL, scale);
    let mut lines = wrap(text, room, most, &mut width);
    // Empty lines take room away from the others.
    lines.retain(|line| !line.trim().is_empty());
    lines
}

/// What the program sent, the icon that it names, or that of its entry.
fn picture(notice: &Notice, shelf: &Shelf) -> Option<Pixmap> {
    if let Some(picture) = &notice.picture {
        return Some(picture.as_ref().clone());
    }
    let names = [&notice.icon, &notice.entry];
    let mut names = names.into_iter().flatten();
    names.find_map(|name| Some(shelf.get(name, PICTURE)?.as_ref().clone()))
}

fn draw_picture(
    painter: &mut Painter,
    look: &Look,
    shelf: &Shelf,
    notice: &Notice,
    at: (f32, f32),
) {
    let icon = if notice.urgency == Urgency::Critical {
        Icon::Warning
    } else {
        Icon::Info
    };
    let picture = picture(notice, shelf);
    draw_tile(painter, look, picture.as_ref(), icon, at, TILE);
}

/// A picture in a tile, or this icon.
pub fn draw_tile(
    painter: &mut Painter,
    look: &Look,
    picture: Option<&Pixmap>,
    icon: Icon,
    (x, y): (f32, f32),
    side: f32,
) {
    painter.rounded(x, y, side, side, 9.0, look.raised);
    if let Some(picture) = picture {
        let (w, h) = (picture.width() as f32, picture.height() as f32);
        let part = (side - 8.0) / w.max(h);
        let (w, h) = (w * part, h * part);
        let (x, y) = (x + (side - w) / 2.0, y + (side - h) / 2.0);
        painter.thumbnail(x, y, w, h, 5.0, picture);
    } else {
        let size = side * 0.52;
        let edge = (side - size) / 2.0;
        painter.icon(icon, x + edge, y + edge, size, look.accent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oneros_core::appearance::Appearance;

    const USUAL: Duration = Duration::from_secs(6);
    const OPEN: (bool, bool) = (false, false);

    fn notice(id: u32) -> Notice {
        Notice {
            id,
            app: "poczta".to_owned(),
            title: format!("Wiadomość {id}"),
            body: "Bardzo długa treść wiadomości, która nie mieści się w jednym wierszu".to_owned(),
            ..Notice::default()
        }
    }

    fn draw(notices: &mut Notices) -> Pixmap {
        let look = Appearance::default();
        let shelf = Shelf::new(&look);
        let look = Look::new(&look, None);
        notices
            .draw(&mut Fonts::default(), &look, &shelf, 1.0)
            .unwrap()
    }

    fn click(notices: &mut Notices, wanted: Control) -> Vec<Word> {
        let place = notices.controls.iter().find(|c| c.0 == wanted).unwrap().1;
        notices.click((place.x + place.w / 2.0, place.y + 4.0))
    }

    #[test]
    fn they_leave_the_screen_and_wait_in_the_list() {
        let (mut notices, now) = (Notices::default(), Instant::now());
        assert!(notices.add(notice(1), USUAL, OPEN, now).is_empty());
        let passing = Notice {
            transient: true,
            ..notice(2)
        };
        let later = now + Duration::from_secs(1);
        notices.add(passing, USUAL, OPEN, later);
        assert_eq!(notices.deadline(), Some(now + USUAL));
        // The pointer on them stops the time.
        assert!(!notices.point(Some((900.0, 0.0)), now + USUAL / 2));
        assert_eq!(notices.deadline(), None);
        notices.point(None, now + USUAL);
        assert_eq!(notices.deadline(), Some(now + USUAL + USUAL / 2));
        assert!(notices.expire(now + USUAL).is_empty());
        let words = notices.expire(now + 3 * USUAL);
        assert_eq!(words, [Word::Closed(2, Reason::Expired)]);
        assert!(!notices.is_shown() && notices.unread);
        assert_eq!(notices.list.len(), 1);
        assert_eq!(notices.clear(), [Word::Closed(1, Reason::Dismissed)]);
        assert!(notices.is_empty() && !notices.unread);
    }

    #[test]
    fn some_are_not_shown() {
        let (mut notices, now) = (Notices::default(), Instant::now());
        notices.add(notice(1), USUAL, (true, false), now);
        assert!(!notices.is_shown() && notices.unread);
        let critical = |id| Notice {
            urgency: Urgency::Critical,
            ..notice(id)
        };
        notices.add(critical(2), USUAL, (true, false), now);
        assert!(notices.is_shown() && notices.deadline().is_none());
        // Nothing comes before the lock screen.
        assert!(notices.hide().is_empty());
        notices.add(critical(3), USUAL, (false, true), now);
        assert!(!notices.is_shown());
        let passing = Notice {
            transient: true,
            ..notice(4)
        };
        let words = notices.add(passing, USUAL, (false, true), now);
        assert_eq!(words, [Word::Closed(4, Reason::Expired)]);
    }

    #[test]
    fn there_is_an_end_to_them() {
        let (mut notices, now) = (Notices::default(), Instant::now());
        let staying = Notice {
            stay: Stay::Always,
            ..notice(1)
        };
        notices.add(staying, USUAL, OPEN, now);
        for id in 2..=5 {
            notices.add(notice(id), USUAL, OPEN, now);
        }
        let ids: Vec<u32> = notices.shown.iter().map(|shown| shown.id).collect();
        assert_eq!(ids, [5, 4, 1]);
        // The same one again.
        notices.add(notice(4), USUAL, OPEN, now);
        let ids: Vec<u32> = notices.shown.iter().map(|shown| shown.id).collect();
        assert_eq!((ids, notices.list.len()), (vec![4, 5, 1], 5));
        for id in 6..200 {
            notices.add(notice(id), USUAL, (true, false), now);
        }
        assert_eq!(notices.list.len(), MOST);
        assert!(!notices.is_shown(), "gone from both");
    }

    #[test]
    fn clicks_reach_the_program() {
        let (mut notices, now) = (Notices::default(), Instant::now());
        let asks = |id| Notice {
            buttons: vec![
                ("yes".to_owned(), "Tak".to_owned()),
                (
                    "no".to_owned(),
                    "Bardzo długi napis na przycisku, który się nie mieści".to_owned(),
                ),
            ],
            opens: true,
            ..notice(id)
        };
        notices.add(asks(1), USUAL, OPEN, now);
        notices.add(asks(2), USUAL, OPEN, now);
        notices.add(notice(3), USUAL, OPEN, now);
        let picture = draw(&mut notices);
        assert_eq!(picture.width(), 360);
        for (control, p) in &notices.controls {
            let (right, bottom) = (p.x + p.w, p.y + p.h);
            assert!(
                right <= 360.0 && bottom <= picture.height() as f32,
                "{control:?}"
            );
        }
        let closed = |id| Word::Closed(id, Reason::Dismissed);
        let words = click(&mut notices, Control::Button(1, 1));
        assert_eq!(words, [Word::Chosen(1, "no".to_owned()), closed(1)]);
        let words = click(&mut notices, Control::Open(2));
        assert_eq!(words, [Word::Chosen(2, "default".to_owned()), closed(2)]);
        // Nothing to open: it only leaves the screen.
        assert!(click(&mut notices, Control::Open(3)).is_empty());
        assert!(!notices.is_shown() && notices.list.len() == 1);
        assert_eq!(
            notices.remove(3, Reason::TakenBack),
            Some(Word::Closed(3, Reason::TakenBack))
        );
        assert_eq!(notices.remove(3, Reason::TakenBack), None);
        let resident = Notice {
            resident: true,
            ..asks(4)
        };
        notices.add(resident, USUAL, OPEN, now);
        assert_eq!(notices.open(4).len(), 1);
        assert!(!notices.is_empty());
    }

    #[test]
    fn the_age_is_short() {
        let rows = |passed| {
            let now = Local::now();
            let row = Row {
                id: 1,
                title: String::new(),
                app: String::new(),
                lines: Vec::new(),
                when: now - chrono::Duration::minutes(passed),
                picture: None,
                opens: false,
            };
            row.age(&now)
        };
        assert_eq!(rows(0), "teraz");
        assert_eq!(rows(59), "59 min");
        assert_eq!(rows(3 * 24 * 60).len(), 5);
    }
}
