//! The calendar: days, months or years at the left, the chosen day at the
//! right, and a card for new events.

use std::time::{Duration, Instant};

use chrono::{Datelike, Months, NaiveDate, NaiveTime, TimeDelta};
use oneros_core::appearance::Appearance;
use oneros_core::color::Rgb;
use oneros_draw::{Fonts, Icon, Ink, NORMAL, Painter, Pixmap, STRONG, TextStyle};

use crate::agenda::{Agenda, Event, holiday, is_free, weeks};
use oneros_ui::clock::{day_month, month_name, weekday_name};
use oneros_ui::controls::WARNING;
use oneros_ui::look::{Look, Place, SOFT, TEXT};
use oneros_ui::{Editing, Fields, Held, Key, Text};

pub const SIZE: (f32, f32) = (980.0, 584.0);
pub const LEAST: (f32, f32) = (640.0, 440.0);
const EDGE: f32 = 12.0;
const GAP: f32 = 5.0;
/// From the top to the days, and to the months or years.
const DAYS: f32 = 80.0;
const CARDS: f32 = 58.0;
/// From the top of the side to its events, and the height of one.
const EVENTS: f32 = 68.0;
const EVENT: f32 = 46.0;
const FIELD: f32 = 40.0;
const MODAL: (f32, f32) = (440.0, 412.0);
/// Left edge of the values in the card for new events.
const VALUES: f32 = 134.0;
const MAX_TEXT: usize = 80;
const SMALL: TextStyle = TextStyle::normal(12.0);
/// How long the old layout shines through, and the time between two pictures.
const FADE: Duration = Duration::from_millis(150);
pub const FRAME: Duration = Duration::from_millis(25);
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
/// Names and minutes before the start.
const REMINDERS: [(&str, Option<u32>, f32); 4] = [
    ("Brak", None, 48.0),
    ("10 min", Some(10), 58.0),
    ("1 godz.", Some(60), 62.0),
    ("1 dzień", Some(24 * 60), 62.0),
];
const UNREADABLE: &str = "Nie można zapisać kalendarza.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    Days,
    Months,
    Years,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    Title,
    /// Show 6 months, or 12.
    Half(bool),
    Today,
    Back,
    Next,
    Day(NaiveDate),
    Month(NaiveDate),
    Year(i32),
    /// Position among the events of the day.
    Remove(usize),
    Field,
    Add,
    // The card for new events
    Name,
    DayBefore,
    DayAfter,
    WholeDay,
    From,
    To,
    Remind(usize),
    Cancel,
    Save,
}

/// A new event that is being described.
struct Draft {
    day: NaiveDate,
    name: Text,
    whole_day: bool,
    from: Text,
    to: Text,
    remind: usize,
    problem: &'static str,
}

pub struct Calendar {
    painter: Painter,
    scale: f32,
    size: (f32, f32),
    pub appearance: Appearance,
    look: Look,
    pub today: NaiveDate,
    view: View,
    /// The first day of the month that is shown.
    month: NaiveDate,
    /// The first of the years that are shown.
    year: i32,
    half: bool,
    selected: NaiveDate,
    text: Text,
    editing: Editing,
    problem: &'static str,
    /// Events that are scrolled away.
    skip: usize,
    draft: Option<Draft>,
    hover: Option<Control>,
    /// Reached with the keyboard.
    focus: Option<Control>,
    clicked: Option<(Instant, i16, i16)>,
    fading: Option<(Pixmap, Instant)>,
}

/// A time such as 18:00 or 9.30.
fn time(text: &str) -> Option<NaiveTime> {
    let (hour, minute) = text.trim().split_once([':', '.'])?;
    let number = |text: &str, least: usize| {
        let fits = (least..=2).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
        fits.then(|| text.parse().ok()).flatten()
    };
    NaiveTime::from_hms_opt(number(hour, 1)?, number(minute, 2)?, 0)
}

/// An hour later, but on the same day.
fn hour_after(from: NaiveTime) -> NaiveTime {
    let (to, days) = from.overflowing_add_signed(TimeDelta::hours(1));
    if days == 0 {
        to
    } else {
        NaiveTime::from_hms_opt(23, 59, 0).unwrap_or(from)
    }
}

fn first(day: NaiveDate) -> NaiveDate {
    day.with_day(1).unwrap_or(day)
}

fn shifted(day: NaiveDate, days: i64) -> NaiveDate {
    day.checked_add_signed(TimeDelta::days(days)).unwrap_or(day)
}

/// How far a day is from today, in words.
fn distance(day: NaiveDate, today: NaiveDate) -> String {
    match day.signed_duration_since(today).num_days() {
        0 => "dziś".to_owned(),
        1 => "jutro".to_owned(),
        -1 => "wczoraj".to_owned(),
        days if days > 0 => format!("za {days} dni"),
        days => format!("{} dni temu", -days),
    }
}

impl Fields for Calendar {
    fn editing(&mut self) -> &mut Editing {
        &mut self.editing
    }

    fn room(&self) -> (f32, f32) {
        self.size
    }

    fn field_at(&mut self, at: (f32, f32)) -> Option<&mut Text> {
        let list = match &self.draft {
            Some(draft) => self.draft_controls(draft),
            None => vec![(Control::Field, self.field_place())],
        };
        let fields = [Control::Field, Control::Name, Control::From, Control::To];
        let here = |c: &(Control, Place)| c.1.has(at.0, at.1) && fields.contains(&c.0);
        self.focus = Some(list.into_iter().find(here)?.0);
        self.typing()
    }

    fn field(&mut self) -> Option<&mut Text> {
        self.typing()
    }

    fn is_mostly_text(&self) -> bool {
        true
    }
}

impl Calendar {
    /// `size` is in device pixels.
    pub fn new(
        scale: f32,
        size: (u32, u32),
        appearance: Appearance,
        today: NaiveDate,
        day: NaiveDate,
    ) -> Option<Self> {
        let mut view = Self {
            painter: Painter::new(scale, size)?,
            scale,
            size: (size.0 as f32 / scale, size.1 as f32 / scale),
            look: Look::for_window(&appearance, None),
            appearance,
            today,
            view: View::Days,
            month: first(day),
            year: day.year() - 6,
            half: false,
            selected: day,
            text: Text::default().with_most(MAX_TEXT),
            editing: Editing::default(),
            problem: "",
            skip: 0,
            draft: None,
            hover: None,
            focus: None,
            clicked: None,
            fading: None,
        };
        view.restyle(None, None);
        Some(view)
    }

    /// Take over the look. `least_opacity` and `below`, the blurred wallpaper
    /// under the window, are there if glass has something to show.
    pub fn restyle(&mut self, least_opacity: Option<f64>, below: Option<&Pixmap>) {
        self.look = Look::for_window(&self.appearance, least_opacity);
        self.look.ground(&mut self.painter, below);
    }

    /// The window has another size. Returns whether to draw.
    pub fn resize(&mut self, size: (u32, u32)) -> bool {
        let picture = self.painter.pixmap();
        if (picture.width(), picture.height()) == size {
            return false;
        }
        let Some(painter) = Painter::new(self.scale, size) else {
            return false;
        };
        self.painter = painter;
        self.restyle(None, None);
        self.size = (size.0 as f32 / self.scale, size.1 as f32 / self.scale);
        self.fading = None;
        true
    }

    pub fn picture(&self) -> &Pixmap {
        self.painter.pixmap()
    }

    /// While the layout changes, a mixture of the old and the new one.
    pub fn frame(&mut self) -> Option<Pixmap> {
        let (old, since) = self.fading.as_ref()?;
        let share = (since.elapsed().as_secs_f32() / FADE.as_secs_f32() * 256.0) as u32;
        let mut frame = self.painter.pixmap().clone();
        if share >= 256 || old.data().len() != frame.data().len() {
            self.fading = None;
            return None;
        }
        for (new, old) in frame.data_mut().iter_mut().zip(old.data()) {
            *new = ((u32::from(*new) * share + u32::from(*old) * (256 - share)) >> 8) as u8;
        }
        Some(frame)
    }

    /// Another layout follows: let the old one fade out.
    fn change(&mut self) {
        self.hover = None;
        if self.appearance.animations {
            self.fading = Some((self.painter.pixmap().clone(), Instant::now()));
        }
    }

    /// Choose a day and show its month.
    pub fn show(&mut self, day: NaiveDate) {
        if self.view != View::Days || self.month != first(day) {
            self.change();
        }
        self.view = View::Days;
        self.month = first(day);
        self.select(day);
    }

    fn select(&mut self, day: NaiveDate) {
        self.selected = day;
        self.skip = 0;
        self.problem = "";
    }

    fn side(&self) -> f32 {
        if self.size.0 < 860.0 { 214.0 } else { 276.0 }
    }

    /// Left edge of the side.
    fn split(&self) -> f32 {
        self.size.0 - self.side()
    }

    /// Places in a grid that fills the left part below `top`.
    fn grid(
        &self,
        top: f32,
        columns: usize,
        rows: usize,
        gap: f32,
    ) -> impl Fn(usize) -> Place + use<> {
        let wide = self.split() - 2.0 * EDGE + gap;
        let high = self.size.1 - top - EDGE + gap;
        let step = (wide / columns as f32, high / rows as f32);
        move |at| {
            let (column, row) = ((at % columns) as f32, (at / columns) as f32);
            let (x, y) = (EDGE + column * step.0, top + row * step.1);
            Place::new(x, y, step.0 - gap, step.1 - gap)
        }
    }

    fn months(&self) -> Vec<NaiveDate> {
        let year = self.month.with_month(1).unwrap_or(self.month);
        let from = if self.half && self.month.month() > 6 {
            6
        } else {
            0
        };
        let count = if self.half { 6 } else { 12 };
        let month = |n| year.checked_add_months(Months::new(n)).unwrap_or(year);
        (from..from + count).map(month).collect()
    }

    /// How many events fit at the right.
    fn room(&self) -> usize {
        let height = self.size.1 - EVENTS - FIELD - 2.0 * EDGE - 26.0;
        ((height / EVENT) as usize).max(1)
    }

    /// Where a new event is typed.
    fn field_place(&self) -> Place {
        let y = self.size.1 - EDGE - FIELD;
        Place::new(self.split() + 16.0, y, self.side() - 72.0, FIELD)
    }

    fn event_place(&self, row: usize) -> Place {
        let y = EVENTS + row as f32 * EVENT;
        Place::new(self.split() + 16.0, y, self.side() - 32.0, EVENT)
    }

    /// Where the card for new events begins.
    fn modal(&self) -> Place {
        let (w, h) = MODAL;
        let (x, y) = ((self.size.0 - w) / 2.0, (self.size.1 - h) / 2.0);
        Place::new(x.max(0.0).round(), y.max(0.0).round(), w, h)
    }

    fn draft_controls(&self, draft: &Draft) -> Vec<(Control, Place)> {
        let Place { x, y, w, h } = self.modal();
        let value = x + VALUES;
        let mut list = vec![
            (
                Control::Name,
                Place::new(x + 22.0, y + 58.0, w - 44.0, 42.0),
            ),
            (Control::DayBefore, Place::new(value, y + 116.0, 36.0, 36.0)),
            (
                Control::DayAfter,
                Place::new(x + w - 58.0, y + 116.0, 36.0, 36.0),
            ),
            (Control::WholeDay, Place::new(value, y + 174.0, 46.0, 24.0)),
        ];
        if !draft.whole_day {
            list.push((Control::From, Place::new(value, y + 218.0, 88.0, 38.0)));
            list.push((
                Control::To,
                Place::new(value + 128.0, y + 218.0, 88.0, 38.0),
            ));
        }
        let mut left = value;
        for (at, (_, _, width)) in REMINDERS.into_iter().enumerate() {
            list.push((
                Control::Remind(at),
                Place::new(left, y + 274.0, width, 32.0),
            ));
            left += width + 6.0;
        }
        let (right, bottom) = (x + w - 22.0, y + h - 58.0);
        let cancel = Place::new(right - 76.0 - 8.0 - 80.0, bottom, 80.0, 38.0);
        list.push((Control::Cancel, cancel));
        list.push((Control::Save, Place::new(right - 76.0, bottom, 76.0, 38.0)));
        list
    }

    /// Everything that can be used, in the order of the keyboard.
    fn controls(&self, agenda: &Agenda) -> Vec<(Control, Place)> {
        if let Some(draft) = &self.draft {
            return self.draft_controls(draft);
        }
        let split = self.split();
        let taken = if self.view == View::Months {
            232.0
        } else {
            148.0
        };
        let title = (split - EDGE - taken).min(260.0);
        let mut list = vec![(Control::Title, Place::new(EDGE, 11.0, title, 36.0))];
        if self.view == View::Months {
            for (half, x) in [(false, split - 226.0), (true, split - 188.0)] {
                list.push((Control::Half(half), Place::new(x, 13.0, 36.0, 32.0)));
            }
        }
        list.push((Control::Today, Place::new(split - 142.0, 11.0, 54.0, 36.0)));
        list.push((Control::Back, Place::new(split - 84.0, 11.0, 34.0, 36.0)));
        list.push((Control::Next, Place::new(split - 46.0, 11.0, 34.0, 36.0)));
        match self.view {
            View::Days => {
                let days = weeks(self.month);
                let place = self.grid(DAYS, 7, days.len() / 7, GAP);
                let days = days.into_iter().enumerate();
                list.extend(days.map(|(at, day)| (Control::Day(day), place(at))));
            }
            View::Months => {
                let (columns, rows) = if self.half { (3, 2) } else { (4, 3) };
                let place = self.grid(CARDS, columns, rows, 8.0);
                let months = self.months().into_iter().enumerate();
                list.extend(months.map(|(at, month)| (Control::Month(month), place(at))));
            }
            View::Years => {
                let place = self.grid(CARDS, 4, 3, 8.0);
                let years = (self.year..self.year + 12).enumerate();
                list.extend(years.map(|(at, year)| (Control::Year(year), place(at))));
            }
        }
        let events = agenda.on(self.selected);
        let first = usize::from(holiday(self.selected).is_some());
        for (at, event) in events.iter().enumerate() {
            // Removing one of a series would remove all of them.
            let row = (at + first).checked_sub(self.skip);
            if let Some(row) = row.filter(|row| *row < self.room() && !event.repeats) {
                let Place { x, y, w, .. } = self.event_place(row);
                let place = Place::new(x + w - 30.0, y + 8.0, 30.0, 30.0);
                list.push((Control::Remove(at), place));
            }
        }
        let y = self.size.1 - EDGE - FIELD;
        let (x, w) = (split + 16.0, self.side() - 32.0);
        list.push((Control::Field, self.field_place()));
        list.push((Control::Add, Place::new(x + w - 40.0, y, 40.0, FIELD)));
        list
    }

    fn at(&self, x: i16, y: i16, agenda: &Agenda) -> Option<Control> {
        let (x, y) = (f32::from(x) / self.scale, f32::from(y) / self.scale);
        let list = self.controls(agenda);
        list.iter().find(|(_, p)| p.has(x, y)).map(|c| c.0)
    }

    /// The pointer moved, or left the window. Returns whether to draw.
    pub fn point(&mut self, at: Option<(i16, i16)>, agenda: &Agenda) -> bool {
        let hover = at.and_then(|(x, y)| self.at(x, y, agenda));
        std::mem::replace(&mut self.hover, hover) != hover
    }

    /// Returns whether to draw.
    pub fn click(&mut self, x: i16, y: i16, agenda: &mut Agenda) -> bool {
        let now = Instant::now();
        // The first of two clicks may have turned the month, so another day can
        // be below the pointer now.
        let twice = self
            .clicked
            .replace((now, x, y))
            .is_some_and(|(then, a, b)| {
                now - then <= DOUBLE_CLICK && a.abs_diff(x) < 5 && b.abs_diff(y) < 5
            });
        self.focus = None;
        let Some(control) = self.at(x, y, agenda) else {
            return true;
        };
        if let (Control::Day(_), true) = (control, twice) {
            self.clicked = None;
            self.describe();
            return true;
        }
        self.activate(control, agenda);
        true
    }

    /// Open the card for a new event on the chosen day.
    fn describe(&mut self) {
        self.draft = Some(Draft {
            day: self.selected,
            name: self.text.clone(),
            whole_day: false,
            from: Text::new("18:00").with_most(5),
            to: Text::new("19:00").with_most(5),
            remind: 1,
            problem: "",
        });
        self.text.clear();
        self.hover = None;
        self.focus = Some(Control::Name);
    }

    fn turn(&mut self, on: bool) {
        self.change();
        let months = match self.view {
            View::Days => 1,
            View::Months if self.half => 6,
            View::Months => 12,
            View::Years => {
                self.year = (self.year + if on { 12 } else { -12 }).clamp(1, 9000);
                return;
            }
        };
        let months = Months::new(months);
        let month = if on {
            self.month.checked_add_months(months)
        } else {
            self.month.checked_sub_months(months)
        };
        self.month = month.unwrap_or(self.month);
    }

    fn activate(&mut self, control: Control, agenda: &mut Agenda) {
        if let Some(draft) = &mut self.draft {
            draft.problem = "";
            match control {
                Control::DayBefore => draft.day = shifted(draft.day, -1),
                Control::DayAfter => draft.day = shifted(draft.day, 1),
                Control::WholeDay => draft.whole_day = !draft.whole_day,
                Control::Remind(at) => draft.remind = at,
                Control::Cancel => self.draft = None,
                Control::Save => self.save(agenda),
                field => self.focus = Some(field),
            }
            return;
        }
        match control {
            Control::Title => {
                self.change();
                self.view = match self.view {
                    View::Days => View::Months,
                    View::Months => {
                        self.year = self.month.year() - 6;
                        View::Years
                    }
                    View::Years => View::Days,
                };
            }
            Control::Half(half) if half != self.half => {
                self.change();
                self.half = half;
            }
            Control::Today => self.show(self.today),
            Control::Back => self.turn(false),
            Control::Next => self.turn(true),
            Control::Day(day) => self.show(day),
            Control::Month(month) => {
                self.change();
                (self.month, self.view) = (month, View::Days);
            }
            Control::Year(year) => {
                self.change();
                self.month = self.month.with_year(year).unwrap_or(self.month);
                self.view = View::Months;
            }
            Control::Remove(at) => {
                let event = agenda.on(self.selected).get(at).map(|e| (*e).clone());
                if let Some(event) = event {
                    let result = agenda.remove(&event);
                    self.problem = self.outcome(result);
                    self.skip = self.skip.saturating_sub(1);
                }
            }
            Control::Field => self.focus = Some(control),
            Control::Add => self.add(agenda),
            _ => {}
        }
    }

    fn outcome(&self, result: std::io::Result<()>) -> &'static str {
        match result {
            Ok(()) => "",
            Err(error) => {
                oneros_core::note!("oneros-panel: cannot write the calendar: {error}");
                UNREADABLE
            }
        }
    }

    /// Add what was typed at the right, or ask for it.
    fn add(&mut self, agenda: &mut Agenda) {
        let text = self.text.as_str().trim();
        if text.is_empty() {
            return self.describe();
        }
        let words = text.split_once(char::is_whitespace);
        let timed = words.and_then(|(at, name)| Some((time(at)?, name.trim())));
        let mut event = Event::new(timed.map_or(text, |t| t.1), self.selected);
        if let Some((from, _)) = timed {
            event.time = Some((from, hour_after(from)));
            event.remind = REMINDERS[1].1;
        }
        let result = agenda.add(event);
        self.problem = self.outcome(result);
        if self.problem.is_empty() {
            self.text.clear();
        }
    }

    fn save(&mut self, agenda: &mut Agenda) {
        let Some(draft) = &mut self.draft else {
            return;
        };
        let name = draft.name.as_str().trim();
        if name.is_empty() {
            draft.problem = "Wpisz nazwę wydarzenia.";
            self.focus = Some(Control::Name);
            return;
        }
        let mut event = Event::new(name, draft.day);
        event.remind = REMINDERS[draft.remind].1;
        if !draft.whole_day {
            let (from, to) = (time(draft.from.as_str()), time(draft.to.as_str()));
            let (Some(start), Some(end)) = (from, to) else {
                draft.problem = "Wpisz godzinę tak: 18:00.";
                let wrong = if from.is_none() {
                    Control::From
                } else {
                    Control::To
                };
                self.focus = Some(wrong);
                return;
            };
            if end < start {
                draft.problem = "Koniec jest przed początkiem.";
                self.focus = Some(Control::To);
                return;
            }
            event.time = Some((start, end));
        }
        let day = draft.day;
        let result = agenda.add(event);
        let problem = self.outcome(result);
        if problem.is_empty() {
            self.draft = None;
            self.focus = None;
            self.show(day);
        } else if let Some(draft) = &mut self.draft {
            draft.problem = problem;
        }
    }

    /// The wheel: turn pages at the left, and scroll the events at the right.
    /// Returns whether to draw.
    pub fn scroll(&mut self, down: bool, x: i16, agenda: &Agenda) -> bool {
        if self.draft.is_some() {
            return false;
        }
        if f32::from(x) / self.scale < self.split() {
            self.turn(down);
            return true;
        }
        let count = agenda.on(self.selected).len() + usize::from(holiday(self.selected).is_some());
        let last = count.saturating_sub(self.room());
        let skip = if down {
            (self.skip + 1).min(last)
        } else {
            self.skip.saturating_sub(1)
        };
        std::mem::replace(&mut self.skip, skip) != skip
    }

    /// The text that typing changes.
    fn typing(&mut self) -> Option<&mut Text> {
        match (&mut self.draft, self.focus) {
            (None, _) => Some(&mut self.text),
            (Some(draft), Some(Control::Name)) => Some(&mut draft.name),
            (Some(draft), Some(Control::From)) => Some(&mut draft.from),
            (Some(draft), Some(Control::To)) => Some(&mut draft.to),
            _ => None,
        }
    }

    /// Returns whether to draw.
    pub fn key(&mut self, key: Key, agenda: &mut Agenda) -> bool {
        let field = [Control::Name, Control::From, Control::To, Control::Field];
        let button = self.focus.filter(|focus| !field.contains(focus));
        match (key, button) {
            (Key::Enter | Key::Character(' '), Some(control)) => self.activate(control, agenda),
            (Key::Enter, None) if self.draft.is_some() => self.save(agenda),
            (Key::Enter, None) => self.add(agenda),
            (Key::Escape, _) if self.draft.is_some() => {
                self.draft = None;
                self.focus = None;
            }
            (Key::Escape, _) => {
                self.text.clear();
                self.focus = None;
            }
            (Key::Backspace | Key::Character(_), _) => {
                if self.draft.is_none() {
                    self.focus = None;
                }
                let typed = |text: &mut Text| text.typed(key, Held::default());
                if self.typing().and_then(typed) != Some(true) {
                    return false;
                }
                if let Some(draft) = &mut self.draft {
                    draft.problem = "";
                }
            }
            (Key::Tab, _) => self.next(agenda),
            _ if self.draft.is_some() => return false,
            (Key::PageUp | Key::PageDown, _) => self.turn(key == Key::PageDown),
            (Key::Home, _) => self.show(self.today),
            (Key::Left | Key::Right | Key::Up | Key::Down, _) if self.view == View::Days => {
                let days = match key {
                    Key::Left => -1,
                    Key::Right => 1,
                    Key::Up => -7,
                    _ => 7,
                };
                self.focus = None;
                self.show(shifted(self.selected, days));
            }
            (Key::Left | Key::Right, _) => self.turn(key == Key::Right),
            _ => return false,
        }
        true
    }

    /// Move the focus on. The arrow keys choose days, so those are left out.
    fn next(&mut self, agenda: &Agenda) {
        let mut list = self.controls(agenda);
        list.retain(|(control, _)| !matches!(control, Control::Day(_)));
        let at = list.iter().position(|(c, _)| Some(*c) == self.focus);
        let next = at.map_or(0, |at| (at + 1) % list.len());
        self.focus = list.get(next).map(|c| c.0);
    }

    // Drawing

    pub fn draw(&mut self, fonts: &mut Fonts, agenda: &Agenda) {
        let look = &self.look.clone();
        let (width, height) = self.size;
        self.painter.clear(0.0, 0.0, width, height);
        // What is below the card for new events does not react.
        let draft = self.draft.take();
        let (hover, focus) = (self.hover, self.focus);
        if draft.is_some() {
            (self.hover, self.focus) = (None, None);
        }
        let controls = self.controls(agenda);
        if self.view == View::Days {
            let names = ["pon.", "wt.", "śr.", "czw.", "pt.", "sob.", "niedz."];
            let place = self.grid(DAYS, 7, 1, GAP);
            for (at, name) in names.into_iter().enumerate() {
                let x = place(at).x + 11.0;
                self.painter.text(fonts, name, x, 65.0, SMALL, look.muted);
            }
        }
        for (control, place) in &controls {
            match *control {
                Control::Day(day) => self.draw_day(fonts, look, agenda, day, *place),
                Control::Month(month) => self.draw_mini(fonts, look, agenda, month, *place),
                Control::Year(year) => self.draw_year(fonts, look, agenda, year, *place),
                Control::Remove(_) | Control::Field | Control::Add => {}
                control => self.draw_head(fonts, look, control, *place),
            }
        }
        self.draw_side(fonts, look, agenda, &controls);
        self.draft = draft;
        (self.hover, self.focus) = (hover, focus);
        self.draw_draft(fonts, look);
        self.editing.draw(&mut self.painter, fonts, look);
    }

    fn title(&self) -> String {
        let year = self.month.year();
        match self.view {
            View::Days => format!("{} {year}", month_name(self.month)),
            View::Months if !self.half => year.to_string(),
            View::Months if self.month.month() > 6 => format!("Lipiec–grudzień {year}"),
            View::Months => format!("Styczeń–czerwiec {year}"),
            View::Years => format!("{}–{}", self.year, self.year + 11),
        }
    }

    fn draw_head(&mut self, fonts: &mut Fonts, look: &Look, control: Control, place: Place) {
        let Place { x, y, w, h } = place;
        let (center, middle) = (x + w / 2.0, y + h / 2.0);
        let (hover, focus) = (self.hover == Some(control), self.focus == Some(control));
        let title = self.title();
        let painter = &mut self.painter;
        let mut ring = (x, w);
        match control {
            Control::Title => {
                let style = TextStyle::strong(18.0);
                let end =
                    painter.text_within(fonts, &title, x + 9.0, middle, style, TEXT, w - 34.0);
                let color = if hover { look.accent } else { look.muted };
                painter.icon(Icon::Down, x + end + 17.0, middle - 7.0, 14.0, color);
                ring.1 = end + 40.0;
            }
            Control::Half(half) => {
                if half == self.half {
                    painter.rounded(x, y, w, h, 7.0, look.line);
                } else if hover {
                    painter.rounded(x, y, w, h, 7.0, look.raised);
                }
                let color = if half == self.half { TEXT } else { look.muted };
                let text = if half { "6" } else { "12" };
                painter.centered(fonts, text, center, middle, NORMAL, color);
            }
            Control::Today => {
                let back = if hover { look.line } else { look.raised };
                painter.rounded(x, y, w, h, 8.0, back);
                painter.centered(fonts, "Dziś", center, middle, NORMAL, TEXT);
            }
            _ => {
                if hover {
                    painter.rounded(x, y, w, h, 8.0, look.raised);
                }
                let icon = if control == Control::Back {
                    Icon::Back
                } else {
                    Icon::Forward
                };
                painter.icon(icon, center - 9.0, middle - 9.0, 18.0, TEXT);
            }
        }
        if focus {
            painter.outline(ring.0, y, ring.1, h, 8.0, look.accent);
        }
    }

    fn draw_day(
        &mut self,
        fonts: &mut Fonts,
        look: &Look,
        agenda: &Agenda,
        day: NaiveDate,
        place: Place,
    ) {
        let Place { x, y, w, h } = place;
        let here = day.month() == self.month.month();
        let selected = day == self.selected;
        let hover = self.hover == Some(Control::Day(day));
        let painter = &mut self.painter;
        if selected || hover {
            painter.rounded(x, y, w, h, 8.0, look.raised);
        } else if here {
            painter.rounded(x, y, w, h, 8.0, look.side);
        }
        if selected {
            painter.outline(x, y, w, h, 8.0, look.accent);
        }
        let (center, middle) = (x + 23.0, y + 18.0);
        let (mut color, mut style) = match (here, is_free(day)) {
            (false, _) => (look.muted, TextStyle::normal(14.0)),
            (_, true) => (look.accent, TextStyle::medium(14.0)),
            _ => (TEXT, TextStyle::medium(14.0)),
        };
        if day == self.today {
            painter.rounded(center - 14.0, middle - 14.0, 28.0, 28.0, 14.0, look.accent);
            (color, style) = (look.accent.foreground(), TextStyle::strong(14.0));
        }
        let number = day.day().to_string();
        painter.centered(fonts, &number, center, middle, style, color);

        let events = agenda.on(day);
        let name = holiday(day).map(str::to_owned);
        let lines = name
            .into_iter()
            .chain(events.iter().map(|event| event.line()));
        let lines: Vec<String> = lines.collect();
        let text = TextStyle::normal(11.5);
        let room = ((h - 36.0) / 16.0).max(0.0) as usize;
        if room == 0 || w < 60.0 {
            if !events.is_empty() {
                painter.rounded(x + w - 14.0, y + 8.0, 5.0, 5.0, 2.5, look.accent);
            }
            return;
        }
        // The last line tells how many are missing.
        let shown = if lines.len() > room {
            (room - 1).max(1)
        } else {
            lines.len()
        };
        for (row, line) in lines.iter().take(shown).enumerate() {
            let middle = y + 42.0 + row as f32 * 16.0;
            let color = if here && !(row == 0 && holiday(day).is_some()) {
                SOFT
            } else {
                look.muted
            };
            painter.text_within(fonts, line, x + 10.0, middle, text, color, w - 18.0);
        }
        if lines.len() > shown && room > 1 {
            let more = format!("+{}", lines.len() - shown);
            let middle = y + 42.0 + shown as f32 * 16.0;
            painter.text(fonts, &more, x + 10.0, middle, text, look.muted);
        }
    }

    /// A month among others.
    fn draw_mini(
        &mut self,
        fonts: &mut Fonts,
        look: &Look,
        agenda: &Agenda,
        month: NaiveDate,
        place: Place,
    ) {
        let Place { x, y, w, h } = place;
        let control = Some(Control::Month(month));
        let painter = &mut self.painter;
        painter.rounded(x, y, w, h, 10.0, look.side);
        if [self.hover, self.focus].contains(&control) {
            painter.outline(x, y, w, h, 10.0, look.accent);
        }
        let current = first(self.today) == month;
        let color = if current { look.accent } else { TEXT };
        painter.centered(
            fonts,
            month_name(month),
            x + w / 2.0,
            y + 17.0,
            STRONG,
            color,
        );
        let step = ((w - 14.0) / 7.0, (h - 36.0) / 6.0);
        let size = (step.0 * 0.62).min(step.1 * 0.66).clamp(8.0, 13.0);
        for (at, day) in weeks(month).into_iter().enumerate() {
            if day.month() != month.month() {
                continue;
            }
            let center = x + 7.0 + ((at % 7) as f32 + 0.5) * step.0;
            let middle = y + 30.0 + ((at / 7) as f32 + 0.5) * step.1;
            let (mut color, mut style) = (SOFT, TextStyle::normal(size));
            if is_free(day) {
                color = look.accent;
            }
            let half = (size * 0.85).min(step.1 / 2.0);
            if day == self.today {
                let (left, top) = (center - half - 1.0, middle - half);
                painter.rounded(left, top, 2.0 * half + 2.0, 2.0 * half, 5.0, look.accent);
                (color, style) = (look.accent.foreground(), TextStyle::strong(size));
            } else if agenda.has(day) {
                painter.fill(center - 4.0, middle + half - 1.0, 8.0, 1.5, look.accent);
            }
            painter.centered(fonts, &day.day().to_string(), center, middle, style, color);
        }
    }

    fn draw_year(
        &mut self,
        fonts: &mut Fonts,
        look: &Look,
        agenda: &Agenda,
        year: i32,
        place: Place,
    ) {
        let Place { x, y, w, h } = place;
        let control = Some(Control::Year(year));
        let painter = &mut self.painter;
        painter.rounded(x, y, w, h, 10.0, look.side);
        if year == self.month.year() || [self.hover, self.focus].contains(&control) {
            painter.outline(x, y, w, h, 10.0, look.accent);
        }
        let current = year == self.today.year();
        let color = if current { look.accent } else { TEXT };
        let (center, middle) = (x + w / 2.0, y + h / 2.0);
        let style = TextStyle::strong(22.0);
        painter.centered(fonts, &year.to_string(), center, middle - 4.0, style, color);
        let count = agenda.count(year);
        if count > 0 {
            let text = format!("wpisy: {count}");
            painter.centered(fonts, &text, center, middle + 20.0, SMALL, look.muted);
        }
    }

    fn draw_side(
        &mut self,
        fonts: &mut Fonts,
        look: &Look,
        agenda: &Agenda,
        controls: &[(Control, Place)],
    ) {
        let (left, day) = (self.split(), self.selected);
        let (x, w) = (left + 16.0, self.side() - 32.0);
        let (hover, focus) = (self.hover, self.focus);
        let painter = &mut self.painter;
        painter.fill(left, 0.0, self.size.0 - left, self.size.1, look.side);
        painter.fill(left, 0.0, 1.0, self.size.1, look.line);
        let title = TextStyle::strong(16.0);
        painter.text(fonts, &day_month(day), x, 26.0, title, TEXT);
        let note = format!("{}, {}", weekday_name(day), distance(day, self.today));
        painter.text(fonts, &note, x, 48.0, SMALL, look.muted);

        let events = agenda.on(day);
        let mut rows: Vec<(String, &str)> = Vec::new();
        rows.extend(holiday(day).map(|name| (String::new(), name)));
        rows.extend(events.iter().map(|event| {
            let from = event.time.map(|time| time.0.format("%H:%M").to_string());
            (from.unwrap_or_default(), event.name.as_str())
        }));
        if rows.is_empty() {
            painter.text(fonts, "Brak wpisów", x, EVENTS + 22.0, NORMAL, look.muted);
        }
        let room = self.room();
        let count = rows.len();
        for (row, (from, name)) in rows.into_iter().skip(self.skip).take(room).enumerate() {
            let Place { x, y, w, h } = self.event_place(row);
            let middle = y + h / 2.0;
            let indent = if from.is_empty() { 0.0 } else { 50.0 };
            let painter = &mut self.painter;
            painter.text(fonts, &from, x, middle, SMALL, look.muted);
            let room = w - indent - 34.0;
            painter.text_within(fonts, name, x + indent, middle, NORMAL, TEXT, room);
            painter.fill(x, y + h - 1.0, w, 1.0, look.line);
        }
        let painter = &mut self.painter;
        let bottom = self.size.1 - EDGE - FIELD - 14.0;
        let hidden = count.saturating_sub(self.skip + room);
        if !self.problem.is_empty() {
            let color = WARNING;
            painter.text_within(fonts, self.problem, x, bottom, SMALL, color, w);
        } else if hidden > 0 {
            let more = format!("i jeszcze {hidden}, przewiń");
            painter.text_within(fonts, &more, x, bottom, SMALL, look.muted, w);
        }
        for (control, Place { x, y, w, h }) in controls {
            let (hover, focus) = (hover == Some(*control), focus == Some(*control));
            let (center, middle) = (x + w / 2.0, y + h / 2.0);
            match control {
                Control::Remove(_) => {
                    if hover {
                        painter.rounded(*x, *y, *w, *h, 7.0, look.raised);
                    }
                    let color = if hover { TEXT } else { look.muted };
                    painter.icon(Icon::Close, center - 6.0, middle - 6.0, 12.0, color);
                    if focus {
                        painter.outline(*x, *y, *w, *h, 7.0, look.accent);
                    }
                }
                Control::Field => {
                    // The button lies in the same field.
                    painter.rounded(*x, *y, w + 40.0, *h, 8.0, look.well);
                    let line = if focus { look.accent.into() } else { look.line };
                    painter.outline(*x, *y, w + 40.0, *h, 8.0, line);
                    let left = x + 12.0;
                    if self.text.is_empty() {
                        painter.text(fonts, "18:00 kino", left, middle, NORMAL, look.muted);
                    } else {
                        self.text
                            .draw(painter, fonts, look, (left, middle), w - 18.0);
                    }
                }
                Control::Add => {
                    let color = if hover || focus { TEXT } else { look.accent };
                    painter.icon(Icon::Plus, center - 9.0, middle - 9.0, 18.0, color);
                }
                _ => {}
            }
        }
    }

    fn draw_draft(&mut self, fonts: &mut Fonts, look: &Look) {
        let Some(draft) = &self.draft else {
            return;
        };
        let controls = self.draft_controls(draft);
        let Place { x, y, w, h } = self.modal();
        let (width, height) = self.size;
        let painter = &mut self.painter;
        let veil = Ink {
            color: Rgb::new(0, 0, 0),
            alpha: 0.6,
        };
        painter.fill(0.0, 0.0, width, height, veil);
        painter.rounded(x, y, w, h, 12.0, look.solid);
        painter.outline(x, y, w, h, 12.0, look.line);
        let title = TextStyle::strong(18.0);
        painter.text(fonts, "Nowe wydarzenie", x + 22.0, y + 32.0, title, TEXT);
        for (name, middle, some) in [
            ("Dzień", 134.0, true),
            ("Cały dzień", 186.0, true),
            ("Godziny", 237.0, !draft.whole_day),
            ("Przypomnij", 290.0, true),
        ] {
            if some {
                painter.text(fonts, name, x + 22.0, y + middle, NORMAL, SOFT);
            }
        }
        let center = x + (VALUES + w - 22.0) / 2.0;
        let date = format!("{} {}", day_month(draft.day), draft.day.year());
        painter.centered(fonts, &date, center, y + 127.0, STRONG, TEXT);
        let weekday = weekday_name(draft.day);
        painter.centered(fonts, weekday, center, y + 144.0, SMALL, look.muted);
        if !draft.whole_day {
            painter.centered(fonts, "do", x + VALUES + 108.0, y + 237.0, NORMAL, SOFT);
        }
        let color = WARNING;
        painter.text(fonts, draft.problem, x + 22.0, y + 327.0, SMALL, color);

        for (control, Place { x, y, w, h }) in controls {
            let (hover, focus) = (self.hover == Some(control), self.focus == Some(control));
            let (center, middle) = (x + w / 2.0, y + h / 2.0);
            let raised = if hover { look.line } else { look.raised };
            let mut radius = 8.0;
            match control {
                Control::Name | Control::From | Control::To => {
                    painter.rounded(x, y, w, h, radius, look.well);
                    let line = if hover { look.muted.into() } else { look.line };
                    painter.outline(x, y, w, h, radius, line);
                    let text = match control {
                        Control::Name => &draft.name,
                        Control::From => &draft.from,
                        _ => &draft.to,
                    };
                    let mut left = x + 13.0;
                    if control != Control::Name {
                        left = center - fonts.width(text.as_str(), NORMAL, painter.scale()) / 2.0;
                    }
                    if text.is_empty() && !focus {
                        painter.text(fonts, "Nazwa", left, middle, NORMAL, look.muted);
                    }
                    let room = w - 26.0;
                    if focus {
                        text.draw(painter, fonts, look, (left, middle), room);
                    } else {
                        painter.text_within(fonts, text.as_str(), left, middle, NORMAL, TEXT, room);
                    }
                }
                Control::DayBefore | Control::DayAfter => {
                    if hover {
                        painter.rounded(x, y, w, h, radius, look.raised);
                    }
                    let icon = if control == Control::DayBefore {
                        Icon::Back
                    } else {
                        Icon::Forward
                    };
                    painter.icon(icon, center - 9.0, middle - 9.0, 18.0, TEXT);
                }
                Control::WholeDay => {
                    radius = 12.0;
                    let on = draft.whole_day;
                    let back = if on { look.accent.into() } else { look.line };
                    painter.rounded(x, y, w, h, radius, back);
                    let knob = if on { x + w - 21.0 } else { x + 3.0 };
                    painter.rounded(knob, y + 3.0, 18.0, 18.0, 9.0, TEXT);
                }
                Control::Remind(at) => {
                    radius = 16.0;
                    let on = draft.remind == at;
                    let (back, color) = if on {
                        (look.accent.into(), look.accent.foreground())
                    } else {
                        (raised, SOFT)
                    };
                    painter.rounded(x, y, w, h, radius, back);
                    painter.centered(fonts, REMINDERS[at].0, center, middle, SMALL, color);
                }
                Control::Save => {
                    painter.rounded(x, y, w, h, radius, look.accent);
                    let color = look.accent.foreground();
                    painter.centered(fonts, "Dodaj", center, middle, STRONG, color);
                }
                _ => {
                    painter.rounded(x, y, w, h, radius, raised);
                    painter.centered(fonts, "Anuluj", center, middle, STRONG, TEXT);
                }
            }
            if focus {
                let accent = matches!(control, Control::Save | Control::Remind(_));
                let ring = if accent { TEXT } else { look.accent };
                painter.outline(x, y, w, h, radius, ring);
            }
        }
    }
}

/// Events that begin soon, shown below the panel until they are clicked.
pub struct Reminder {
    painter: Painter,
    scale: f32,
    pub events: Vec<Event>,
}

/// What a click on a reminder asks for.
pub enum Answer {
    Close,
    Show(NaiveDate),
}

impl Reminder {
    const WIDTH: f32 = 360.0;
    const ROW: f32 = 58.0;
    /// The newest are shown.
    const MOST: usize = 4;
    pub const RADIUS: f32 = 12.0;

    pub fn new(scale: f32, mut events: Vec<Event>) -> Option<Self> {
        events.drain(..events.len().saturating_sub(Self::MOST));
        let height = events.len() as f32 * Self::ROW + 8.0;
        let size = |v: f32| (v * scale).round() as u32;
        Some(Self {
            painter: Painter::new(scale, (size(Self::WIDTH), size(height)))?,
            scale,
            events,
        })
    }

    pub fn picture(&self) -> &Pixmap {
        self.painter.pixmap()
    }

    pub fn click(&self, x: i16, y: i16) -> Answer {
        let (x, y) = (f32::from(x) / self.scale, f32::from(y) / self.scale);
        let row = (y / Self::ROW).max(0.0) as usize;
        match self.events.get(row) {
            Some(event) if x < Self::WIDTH - 44.0 => Answer::Show(event.day),
            _ => Answer::Close,
        }
    }

    pub fn draw(&mut self, fonts: &mut Fonts, look: &Look, today: NaiveDate) {
        let painter = &mut self.painter;
        let height = self.events.len() as f32 * Self::ROW + 8.0;
        let radius = Self::RADIUS;
        painter.fill(0.0, 0.0, Self::WIDTH, height, look.solid);
        painter.outline(0.0, 0.0, Self::WIDTH, height, radius, look.line);
        for (row, event) in self.events.iter().enumerate() {
            let y = 4.0 + row as f32 * Self::ROW;
            painter.rounded(12.0, y + 10.0, 38.0, 38.0, 9.0, look.raised);
            painter.icon(Icon::Calendar, 21.0, y + 19.0, 20.0, look.accent);
            let room = Self::WIDTH - 62.0 - 48.0;
            painter.text_within(fonts, &event.name, 62.0, y + 20.0, STRONG, TEXT, room);
            let day = distance(event.day, today);
            let when = match event.time {
                Some((from, to)) if from != to => {
                    format!("{day}, {}–{}", from.format("%H:%M"), to.format("%H:%M"))
                }
                Some((from, _)) => format!("{day}, {}", from.format("%H:%M")),
                None => format!("{day}, cały dzień"),
            };
            painter.text_within(fonts, &when, 62.0, y + 40.0, SMALL, look.muted, room);
        }
        painter.icon(Icon::Close, Self::WIDTH - 30.0, 27.0, 12.0, SOFT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    fn calendar(size: (u32, u32)) -> Calendar {
        let today = date(2026, 12, 27);
        Calendar::new(1.0, size, Appearance::default(), today, today).unwrap()
    }

    fn click(calendar: &mut Calendar, control: Control, agenda: &mut Agenda) {
        let list = calendar.controls(agenda);
        let place = list.iter().find(|c| c.0 == control).unwrap().1;
        let center = (place.x + place.w / 2.0, place.y + place.h / 2.0);
        calendar.click(center.0 as i16, center.1 as i16, agenda);
    }

    fn type_text(calendar: &mut Calendar, text: &str, agenda: &mut Agenda) {
        for c in text.chars() {
            calendar.key(Key::Character(c), agenda);
        }
    }

    #[test]
    fn times_are_read_strictly() {
        let at = |h, m| NaiveTime::from_hms_opt(h, m, 0);
        for (text, expected) in [
            ("18:00", at(18, 0)),
            ("9.05", at(9, 5)),
            (" 09:30 ", at(9, 30)),
            ("24:00", None),
            ("18:5", None),
            ("+1:30", None),
            ("18", None),
            ("", None),
        ] {
            assert_eq!(time(text), expected, "{text}");
        }
        assert_eq!(hour_after(at(23, 30).unwrap()), at(23, 59).unwrap());
    }

    #[test]
    fn everything_fits_in_every_view() {
        let (mut fonts, mut agenda) = (Fonts::default(), Agenda::default());
        for (name, day) in [
            ("Kino", 28),
            ("Zakupy", 28),
            ("Odbiór mebli", 28),
            ("X", 27),
        ] {
            for _ in 0..4 {
                agenda.add(Event::new(name, date(2026, 12, day))).unwrap();
            }
        }
        for size in [(980, 584), (640, 440)] {
            let mut calendar = calendar(size);
            for _ in 0..3 {
                for half in [false, true] {
                    calendar.half = half;
                    calendar.draw(&mut fonts, &agenda);
                    let list = calendar.controls(&agenda);
                    for (at, (control, a)) in list.iter().enumerate() {
                        assert!(a.w > 0.0 && a.h > 0.0, "{control:?}");
                        assert!(a.x + a.w <= calendar.size.0 + 0.1, "{control:?}");
                        assert!(a.y + a.h <= calendar.size.1 + 0.1, "{control:?}");
                        for (other, b) in &list[..at] {
                            let apart = a.x + a.w <= b.x + 0.1
                                || b.x + b.w <= a.x + 0.1
                                || a.y + a.h <= b.y + 0.1
                                || b.y + b.h <= a.y + 0.1;
                            assert!(apart, "{control:?} {other:?} {size:?}");
                        }
                    }
                }
                click(&mut calendar, Control::Title, &mut agenda);
            }
            assert_eq!(calendar.view, View::Days);
            calendar.describe();
            calendar.draw(&mut fonts, &agenda);
        }
    }

    #[test]
    fn the_title_leads_through_the_views() {
        let (mut calendar, mut agenda) = (calendar((980, 584)), Agenda::default());
        assert_eq!(calendar.title(), "Grudzień 2026");
        click(&mut calendar, Control::Title, &mut agenda);
        assert_eq!(calendar.title(), "2026");
        click(&mut calendar, Control::Half(true), &mut agenda);
        assert_eq!(calendar.title(), "Lipiec–grudzień 2026");
        click(&mut calendar, Control::Next, &mut agenda);
        assert_eq!(calendar.title(), "Styczeń–czerwiec 2027");
        click(&mut calendar, Control::Title, &mut agenda);
        assert_eq!(calendar.title(), "2021–2032");
        click(&mut calendar, Control::Year(2024), &mut agenda);
        click(&mut calendar, Control::Month(date(2024, 2, 1)), &mut agenda);
        // The month was June; the half stays the first.
        assert_eq!(calendar.title(), "Luty 2024");
        click(&mut calendar, Control::Today, &mut agenda);
        assert_eq!(calendar.selected, date(2026, 12, 27));
        calendar.key(Key::Right, &mut agenda);
        calendar.key(Key::Down, &mut agenda);
        assert_eq!(calendar.selected, date(2027, 1, 4));
        assert_eq!(calendar.title(), "Styczeń 2027");
        calendar.scroll(false, 10, &agenda);
        assert_eq!(calendar.title(), "Grudzień 2026");
    }

    #[test]
    fn events_are_typed_or_described() {
        let (mut calendar, mut agenda) = (calendar((980, 584)), Agenda::default());
        type_text(&mut calendar, "18:00 kino", &mut agenda);
        calendar.key(Key::Enter, &mut agenda);
        type_text(&mut calendar, "18 urodziny", &mut agenda);
        calendar.key(Key::Enter, &mut agenda);
        let lines = |agenda: &Agenda, day| -> Vec<String> {
            agenda.on(day).iter().map(|e| e.line()).collect()
        };
        let today = date(2026, 12, 27);
        assert_eq!(lines(&agenda, today), ["18 urodziny", "18:00 kino"]);
        click(&mut calendar, Control::Remove(0), &mut agenda);
        assert_eq!(lines(&agenda, today), ["18:00 kino"]);

        // Two clicks, also when the first one turns the month.
        let day = date(2027, 1, 2);
        let place = calendar.controls(&agenda);
        let place = place.iter().find(|c| c.0 == Control::Day(day)).unwrap().1;
        for _ in 0..2 {
            calendar.click(place.x as i16 + 9, place.y as i16 + 9, &mut agenda);
        }
        assert_eq!(calendar.title(), "Styczeń 2027");
        assert_eq!(calendar.draft.as_ref().map(|d| d.day), Some(day));
        let problem = |calendar: &Calendar| calendar.draft.as_ref().map(|d| d.problem);
        calendar.key(Key::Enter, &mut agenda);
        assert_eq!(problem(&calendar), Some("Wpisz nazwę wydarzenia."));
        type_text(&mut calendar, "Koncert", &mut agenda);
        click(&mut calendar, Control::To, &mut agenda);
        for _ in 0..5 {
            calendar.key(Key::Backspace, &mut agenda);
        }
        type_text(&mut calendar, "17:0", &mut agenda);
        calendar.key(Key::Enter, &mut agenda);
        assert_eq!(problem(&calendar), Some("Wpisz godzinę tak: 18:00."));
        type_text(&mut calendar, "0", &mut agenda);
        calendar.key(Key::Enter, &mut agenda);
        assert_eq!(problem(&calendar), Some("Koniec jest przed początkiem."));
        click(&mut calendar, Control::WholeDay, &mut agenda);
        click(&mut calendar, Control::Remind(3), &mut agenda);
        click(&mut calendar, Control::DayAfter, &mut agenda);
        click(&mut calendar, Control::Save, &mut agenda);
        assert!(calendar.draft.is_none());
        let next = date(2027, 1, 3);
        assert_eq!(calendar.selected, next);
        assert_eq!(lines(&agenda, next), ["Koncert"]);
        assert_eq!(agenda.on(next)[0].remind, Some(1440));

        calendar.describe();
        calendar.key(Key::Escape, &mut agenda);
        assert!(calendar.draft.is_none());
    }

    #[test]
    fn the_old_layout_fades_only_for_a_moment() {
        let (mut calendar, mut agenda) = (calendar((980, 584)), Agenda::default());
        calendar.draw(&mut Fonts::default(), &agenda);
        assert!(calendar.frame().is_none());
        click(&mut calendar, Control::Next, &mut agenda);
        assert!(calendar.frame().is_some());
        // Also skipped where drawing took longer than that.
        if let Some((_, since)) = &mut calendar.fading {
            *since -= FADE;
        }
        assert!(calendar.frame().is_none() && calendar.fading.is_none());
        calendar.appearance.animations = false;
        click(&mut calendar, Control::Next, &mut agenda);
        assert!(calendar.fading.is_none());
    }

    #[test]
    fn a_reminder_leads_to_its_day() {
        let day = date(2026, 12, 28);
        let events = vec![Event::new("Kino", day); 6];
        let mut reminder = Reminder::new(1.0, events).unwrap();
        assert_eq!(reminder.events.len(), Reminder::MOST);
        let look = Look::new(&Appearance::default(), None);
        reminder.draw(&mut Fonts::default(), &look, day);
        assert!(matches!(reminder.click(80, 30), Answer::Show(d) if d == day));
        assert!(matches!(reminder.click(340, 30), Answer::Close));
    }
}
