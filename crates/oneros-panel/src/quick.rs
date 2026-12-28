//! The action center: switches, volume and brightness, and a calendar below the
//! clock.

use std::rc::Rc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Datelike as _, Days, Local, Months, NaiveDate, Weekday};
use oneros_core::appearance::Appearance;
use oneros_draw::{Fonts, Icon, Ink, NORMAL, Painter, Pixmap, STRONG, TextStyle};
use oneros_x11::Backdrop;

use crate::agenda::{Agenda, holiday, is_free};
use crate::menu::Action;
use crate::notices::{Row, draw_tile};
use crate::player::{Command, Repeat, Track};
use crate::preferences::Page;
use crate::system::{State, Toggle, Volume};
use oneros_ui::Key;
use oneros_ui::clock::{day_month, long_date, month_name};
use oneros_ui::look::{Look, Place, SOFT, TEXT};

const WIDTH: f32 = 352.0;
const PADDING: f32 = 14.0;
const INNER: f32 = WIDTH - 2.0 * PADDING;
pub const RADIUS: f32 = 14.0;
const HEADER: f32 = 62.0;
const GAP: f32 = 8.0;
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
/// Switches in a row, and their height.
const COLUMNS: usize = 5;
const TILE: f32 = 52.0;
const SLIDERS: f32 = HEADER + 2.0 * (TILE + GAP);
const SLIDER: f32 = 44.0;
const FACE: f32 = 72.0;
/// What plays music: the card, the cover on it, and the space around that.
const MEDIA: f32 = 140.0;
const COVER: f32 = 64.0;
const EDGE: f32 = 12.0;
/// Notifications: the line above them, each of them, and how many there are at
/// once.
const NOTICES: f32 = 38.0;
const NOTICE: f32 = 54.0;
const MOST_NOTICES: usize = 4;
/// Left of the text of a notification.
const BESIDE: f32 = 52.0;
/// For the text of a notification.
pub const NOTICE_TEXT: f32 = INNER - BESIDE - 40.0;
/// From the top of the calendar to its days.
const MONTH: f32 = 62.0;
const DAY: f32 = (INNER - 16.0) / 7.0;
/// The line with the events of a day.
const NOTE: f32 = 26.0;
/// Height of a week, also where there is little room.
const WEEK: (f32, f32) = (32.0, 27.0);
const CARD: f32 = 10.0;
const SMALL: TextStyle = TextStyle::normal(12.0);
const STEP: u8 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    Screenshot,
    /// Position among the switches.
    Switch(usize),
    Settings,
    Mute,
    Track(Slider),
    Clock,
    Earlier,
    Month,
    Later,
    Day(NaiveDate),
    /// The events of the chosen day.
    Note,
    Media(Media),
    /// Throw all notifications away, or one, or use it.
    Clear,
    Forget(u32),
    Notice(u32),
}

/// The parts of the music player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Media {
    Position,
    Shuffle,
    Previous,
    Toggle,
    Next,
    Repeat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slider {
    Volume,
    Brightness,
}

/// How a switch or slider works here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Works,
    /// Only shows what it would look like: the session runs in a window, and the
    /// computer belongs to the desktop around it.
    Sample,
    Missing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switch {
    pub toggle: Toggle,
    pub on: bool,
    pub reach: Reach,
}

impl Switch {
    /// `on` is `None` if this computer does not have it.
    pub fn new(toggle: Toggle, on: Option<bool>, sample: bool) -> Self {
        let reach = match on {
            Some(_) => Reach::Works,
            None if sample => Reach::Sample,
            None => Reach::Missing,
        };
        Self {
            toggle,
            on: on.unwrap_or(false),
            reach,
        }
    }

    fn icon(self) -> Icon {
        match self.toggle {
            Toggle::Wifi => Icon::Network,
            Toggle::Bluetooth => Icon::Bluetooth,
            Toggle::Airplane => Icon::Airplane,
            Toggle::NightLight => Icon::Sleep,
            Toggle::Saver => Icon::Leaf,
            Toggle::Cast => Icon::Cast,
            Toggle::Rotation => Icon::Rotate,
            Toggle::Hotspot => Icon::Hotspot,
            Toggle::Quiet => Icon::Quiet,
        }
    }

    /// Name and state, for the line below the title.
    fn text(self) -> String {
        let name = match self.toggle {
            Toggle::Wifi => "Wi-Fi",
            Toggle::Bluetooth => "Bluetooth",
            Toggle::Airplane => "Tryb samolotowy",
            Toggle::NightLight => "Nocne światło",
            Toggle::Saver => "Oszczędzanie energii",
            Toggle::Cast => "Rzutowanie ekranu",
            Toggle::Rotation => "Obrót ekranu",
            Toggle::Hotspot => "Punkt dostępu",
            Toggle::Quiet => "Nie przeszkadzać",
        };
        match (self.reach, self.on) {
            (Reach::Sample, _) => format!("{name}: tylko podgląd w oknie"),
            (Reach::Missing, _) => format!("{name}: niedostępne"),
            _ if self.toggle == Toggle::Cast => name.to_owned(),
            (_, true) => format!("{name}: włączone"),
            (_, false) => format!("{name}: wyłączone"),
        }
    }
}

pub struct Quick {
    painter: Painter,
    scale: f32,
    /// Logical height that there is for all of it.
    room: f32,
    pub state: State,
    pub switches: Vec<Switch>,
    /// Sliders that only show what they would look like.
    samples: Vec<Slider>,
    pub appearance: Appearance,
    current: Option<Control>,
    holding: Option<Slider>,
    today: NaiveDate,
    /// First day of the month on display, if the calendar is open.
    month: Option<NaiveDate>,
    selected: Option<NaiveDate>,
    agenda: Rc<Agenda>,
    clicked: Option<(Instant, i16, i16)>,
    track: Option<Track>,
    notices: Vec<Row>,
    /// The first of them on display, and the one with all of its text.
    first: usize,
    opened: Option<u32>,
}

/// Minutes and seconds.
fn clock_text(time: Duration) -> String {
    let seconds = time.as_secs();
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{:02}", seconds % 60)
    } else {
        format!("{minutes}:{:02}", seconds % 60)
    }
}

/// The day at the top left of a month: a Monday.
fn first_shown(month: NaiveDate) -> NaiveDate {
    month.week(Weekday::Mon).first_day()
}

impl Quick {
    /// `sample` shows switches and sliders that do nothing here.
    pub fn new(
        scale: f32,
        room: f32,
        mut state: State,
        switches: Vec<Switch>,
        appearance: Appearance,
        (today, agenda): (NaiveDate, Rc<Agenda>),
        sample: bool,
    ) -> Option<Self> {
        let mut samples = Vec::new();
        if sample && state.brightness.is_none() {
            state.brightness = Some(80);
            samples.push(Slider::Brightness);
        }
        if sample && state.volume.is_none() {
            state.volume = Some(Volume {
                percent: 50,
                muted: false,
            });
            samples.push(Slider::Volume);
        }
        let mut quick = Self {
            painter: Painter::new(scale, (1, 1))?,
            scale,
            room,
            state,
            switches,
            samples,
            appearance,
            current: None,
            holding: None,
            today,
            month: None,
            selected: None,
            agenda,
            clicked: None,
            track: None,
            notices: Vec::new(),
            first: 0,
            opened: None,
        };
        quick.fit()?;
        Some(quick)
    }

    /// Take the size that the content needs.
    fn fit(&mut self) -> Option<()> {
        let size = |v: f32| (v * self.scale).round() as u32;
        self.painter = Painter::new(self.scale, (size(WIDTH), size(self.height())))?;
        Some(())
    }

    pub fn picture(&self) -> &Pixmap {
        self.painter.pixmap()
    }

    /// With the calendar open the sliders make room where there is little.
    fn is_tight(&self) -> bool {
        let rest = 2.0 * (SLIDER + GAP) + FACE + MONTH + 6.0 * WEEK.0 + NOTE + 8.0 + PADDING;
        self.month.is_some() && self.room < SLIDERS + rest
    }

    fn sliders(&self) -> Vec<(Slider, Place)> {
        if self.is_tight() {
            return Vec::new();
        }
        // Without sound its place says so.
        let light = self.state.brightness.map(|_| Slider::Brightness);
        let place = |at| {
            let y = SLIDERS + at as f32 * (SLIDER + GAP);
            Place::new(PADDING, y, INNER, SLIDER)
        };
        let all = [Some(Slider::Volume), light].into_iter().flatten();
        all.enumerate().map(|(at, s)| (s, place(at))).collect()
    }

    /// Top of the clock's card.
    fn clock(&self) -> f32 {
        SLIDERS + self.sliders().len() as f32 * (SLIDER + GAP)
    }

    fn week(&self) -> f32 {
        if self.is_tight() { WEEK.1 } else { WEEK.0 }
    }

    /// Height of the clock's card.
    fn card(&self) -> f32 {
        let calendar = self
            .month
            .map_or(0.0, |_| MONTH + 6.0 * self.week() + NOTE + 8.0);
        FACE + calendar
    }

    /// Below the clock, where the player is.
    fn below(&self) -> f32 {
        self.clock() + self.card() + GAP
    }

    /// The calendar comes first where there is no room for both.
    fn has_player(&self) -> bool {
        self.track.is_some() && self.below() + MEDIA + PADDING <= self.room
    }

    fn height(&self) -> f32 {
        let list = self.listed();
        match list.last() {
            Some((_, place)) => place.y + place.h + 4.0 + PADDING,
            None => self.beside() - GAP + PADDING,
        }
    }

    /// Top of the notifications, which come last.
    fn beside(&self) -> f32 {
        let player = if self.has_player() { MEDIA + GAP } else { 0.0 };
        self.below() + player
    }

    /// Those on display, as many as there is room for.
    fn listed(&self) -> Vec<(&Row, Place)> {
        let mut y = self.beside() + NOTICES;
        let mut list = Vec::new();
        for row in self.notices.iter().skip(self.first).take(MOST_NOTICES) {
            let more = if self.opened == Some(row.id) {
                row.lines.len().saturating_sub(1)
            } else {
                0
            };
            let h = NOTICE + 17.0 * more as f32;
            if y + h + 4.0 + PADDING > self.room {
                break;
            }
            list.push((row, Place::new(PADDING, y, INNER, h)));
            y += h;
        }
        list
    }

    /// Show these. Returns what the shell has to do.
    pub fn set_notices(&mut self, notices: Vec<Row>) -> Option<Action> {
        let before = self.height();
        self.notices = notices;
        self.settle(before)
    }

    /// Something about the notifications has changed.
    fn settle(&mut self, before: f32) -> Option<Action> {
        // No further than to where the last one is in sight.
        let wanted = self.first.min(self.notices.len().saturating_sub(1));
        for first in 0..=wanted {
            self.first = first;
            if first + self.listed().len() >= self.notices.len() {
                break;
            }
        }
        if self.height() == before {
            return Some(Action::Redraw);
        }
        self.fit()?;
        Some(Action::Resize)
    }

    /// Show what plays now. Returns what the shell has to do.
    pub fn set_track(&mut self, track: Option<Track>) -> Option<Action> {
        let before = self.height();
        self.track = track;
        if self.height() == before {
            return Some(Action::Redraw);
        }
        self.fit()?;
        Some(Action::Resize)
    }

    /// When the time of the player on display changes.
    pub fn next_second(&self) -> Option<Instant> {
        let track = self.track.as_ref().filter(|_| self.has_player())?;
        track.next_second(Instant::now())
    }

    /// The parts of the player, and whether each can be used.
    fn media(&self) -> Vec<(Media, Place, bool)> {
        let Some(track) = self.track.as_ref().filter(|_| self.has_player()) else {
            return Vec::new();
        };
        let top = self.below();
        let x = PADDING + 2.0 * EDGE + COVER;
        let bar = Place::new(x, top + EDGE + 36.0, WIDTH - PADDING - EDGE - x, 14.0);
        let place = |at: usize, size: f32| {
            let first = PADDING + EDGE + 26.0;
            let step = (INNER - 2.0 * (EDGE + 26.0)) / 4.0;
            let (x, y) = (first + step * at as f32, top + MEDIA - EDGE - 20.0);
            Place::new(x - size / 2.0, y - size / 2.0, size, size)
        };
        vec![
            (Media::Position, bar, track.seek && track.length.is_some()),
            (Media::Shuffle, place(0, 36.0), track.shuffle.is_some()),
            (Media::Previous, place(1, 36.0), track.previous),
            (Media::Toggle, place(2, 44.0), true),
            (Media::Next, place(3, 36.0), track.next),
            (Media::Repeat, place(4, 36.0), track.repeat.is_some()),
        ]
    }

    fn controls(&self) -> Vec<(Control, Place)> {
        let screenshot = Place::new(WIDTH - PADDING - 36.0, 13.0, 36.0, 36.0);
        let mut list = vec![(Control::Screenshot, screenshot)];
        let wide = (INNER - (COLUMNS - 1) as f32 * GAP) / COLUMNS as f32;
        let switches = (0..self.switches.len()).map(Control::Switch);
        for (index, control) in switches.chain([Control::Settings]).enumerate() {
            let x = PADDING + (index % COLUMNS) as f32 * (wide + GAP);
            let y = HEADER + (index / COLUMNS) as f32 * (TILE + GAP);
            list.push((control, Place::new(x, y, wide, TILE)));
        }
        for (slider, Place { y, .. }) in self.sliders() {
            if slider == Slider::Volume {
                if self.state.volume.is_none() {
                    continue;
                }
                let mute = Place::new(PADDING + 4.0, y + 4.0, 36.0, 36.0);
                list.push((Control::Mute, mute));
            }
            let track = Place::new(PADDING + 52.0, y + 4.0, INNER - 112.0, 36.0);
            list.push((Control::Track(slider), track));
        }
        let clock = self.clock();
        list.push((Control::Clock, Place::new(PADDING, clock, INNER, FACE)));
        if let Some(month) = self.month {
            let top = clock + FACE;
            let button = |x| Place::new(x, top + 2.0, 32.0, 32.0);
            let title = Place::new(PADDING + 48.0, top + 2.0, INNER - 96.0, 32.0);
            list.push((Control::Earlier, button(PADDING + 8.0)));
            list.push((Control::Month, title));
            list.push((Control::Later, button(WIDTH - PADDING - 40.0)));
            for (index, day) in first_shown(month).iter_days().take(42).enumerate() {
                let x = PADDING + 8.0 + (index % 7) as f32 * DAY;
                let y = top + MONTH + (index / 7) as f32 * self.week();
                list.push((Control::Day(day), Place::new(x, y, DAY, self.week())));
            }
            let y = top + MONTH + 6.0 * self.week() + 4.0;
            list.push((
                Control::Note,
                Place::new(PADDING + 6.0, y, INNER - 12.0, NOTE),
            ));
        }
        let media = self.media().into_iter().filter(|(.., can)| *can);
        list.extend(media.map(|(part, place, _)| (Control::Media(part), place)));
        let notices = self.listed();
        if !notices.is_empty() {
            let (x, y) = (WIDTH - PADDING - 78.0, self.beside() + 5.0);
            list.push((Control::Clear, Place::new(x, y, 72.0, 28.0)));
        }
        for (row, place) in notices {
            let close = Place::new(place.x + place.w - 36.0, place.y + 26.0, 30.0, 24.0);
            list.push((Control::Forget(row.id), close));
            list.push((Control::Notice(row.id), place));
        }
        list
    }

    fn at(&self, x: i16, y: i16) -> Option<(Control, Place)> {
        let (x, y) = (f32::from(x) / self.scale, f32::from(y) / self.scale);
        self.controls().into_iter().find(|(_, p)| p.has(x, y))
    }

    /// Whether the pointer holds a slider, also outside.
    pub fn is_held(&self) -> bool {
        self.holding.is_some()
    }

    /// The button was released: use what was chosen last.
    pub fn release(&mut self) -> Option<Action> {
        self.holding.take().map(Self::apply)
    }

    fn apply(slider: Slider) -> Action {
        match slider {
            Slider::Volume => Action::SetVolume,
            Slider::Brightness => Action::SetBrightness,
        }
    }

    /// Whether the brightness is that of a real screen.
    pub fn has_light(&self) -> bool {
        !self.samples.contains(&Slider::Brightness)
    }

    /// Whether the volume is that of a real output.
    pub fn has_sound(&self) -> bool {
        !self.samples.contains(&Slider::Volume)
    }

    fn value(&mut self, slider: Slider) -> Option<&mut u8> {
        match slider {
            Slider::Volume => self.state.volume.as_mut().map(|v| &mut v.percent),
            Slider::Brightness => self.state.brightness.as_mut(),
        }
    }

    fn slide(&mut self, slider: Slider, x: i16) -> bool {
        let wanted = Control::Track(slider);
        let track = self.controls().into_iter().find(|c| c.0 == wanted);
        let share = |place: Place| (f32::from(x) / self.scale - place.x) / place.w;
        let share = track.map(|(_, place)| share(place));
        let (Some(share), Some(value)) = (share, self.value(slider)) else {
            return false;
        };
        let percent = (share.clamp(0.0, 1.0) * 100.0).round() as u8;
        std::mem::replace(value, percent) != percent
    }

    pub fn point(&mut self, x: i16, y: i16) -> bool {
        if let Some(slider) = self.holding {
            return self.slide(slider, x);
        }
        let current = self.at(x, y).map(|(control, _)| control);
        let changed = current != self.current;
        self.current = current;
        changed
    }

    pub fn click(&mut self, x: i16, y: i16) -> Option<Action> {
        // The first of two clicks on the clock may have moved everything.
        let now = Instant::now();
        let before = self.clicked.take();
        let twice = before.is_some_and(|(then, a, b)| {
            now - then <= DOUBLE_CLICK && a.abs_diff(x) < 5 && b.abs_diff(y) < 5
        });
        if twice {
            return Some(Action::Calendar(self.chosen()));
        }
        let (control, _) = self.at(x, y)?;
        if let Control::Track(slider) = control {
            self.holding = Some(slider);
            self.slide(slider, x);
            return Some(Action::Redraw);
        }
        if control == Control::Media(Media::Position) {
            let bar = self.media().into_iter().find(|m| m.0 == Media::Position)?.1;
            let part = (f32::from(x) / self.scale - bar.x) / bar.w;
            let part = (part.clamp(0.0, 1.0) * 1000.0).round() as u16;
            return Some(Action::Play(Command::Seek(part)));
        }
        if matches!(control, Control::Clock | Control::Day(_)) {
            self.clicked = Some((now, x, y));
        }
        self.activate(control)
    }

    fn activate(&mut self, control: Control) -> Option<Action> {
        match control {
            Control::Settings => return Some(Action::Settings(Page::Look)),
            Control::Switch(at) => {
                let switch = self.switches.get_mut(at)?;
                if switch.reach == Reach::Missing {
                    return None;
                }
                switch.on = !switch.on;
                let toggle = switch.toggle;
                match (toggle, switch.on, switch.reach) {
                    (Toggle::Airplane, on, _) => {
                        // All radios go together.
                        let radios = [Toggle::Wifi, Toggle::Bluetooth];
                        let radios = self
                            .switches
                            .iter_mut()
                            .filter(|s| s.reach != Reach::Missing && radios.contains(&s.toggle));
                        radios.for_each(|radio| radio.on = !on);
                    }
                    (Toggle::NightLight, on, Reach::Works) => {
                        self.appearance.night_light = on;
                        return Some(Action::ApplyLook);
                    }
                    (Toggle::Quiet, on, _) => {
                        self.appearance.do_not_disturb = on;
                        return Some(Action::ApplyLook);
                    }
                    _ => {}
                }
                if self.switches[at].reach == Reach::Works {
                    return Some(Action::Switch(toggle));
                }
            }
            Control::Clear => return Some(Action::ClearNotices),
            Control::Forget(id) => return Some(Action::ForgetNotice(id)),
            Control::Notice(id) => {
                let row = self.notices.iter().find(|row| row.id == id)?;
                if row.opens {
                    return Some(Action::OpenNotice(id));
                }
                let before = self.height();
                self.opened = (self.opened != Some(id)).then_some(id);
                return self.settle(before);
            }
            Control::Screenshot => return Some(Action::Screenshot),
            Control::Mute => {
                let volume = self.state.volume.as_mut()?;
                volume.muted = !volume.muted;
                return Some(Action::SetMuted);
            }
            Control::Track(_) => return None,
            Control::Clock => {
                let month = match self.month {
                    Some(_) => None,
                    None => self.today.with_day(1),
                };
                self.month = month;
                self.fit()?;
                return Some(Action::Resize);
            }
            Control::Earlier => self.turn(false),
            Control::Later => self.turn(true),
            Control::Month => {
                self.month = self.today.with_day(1);
                self.selected = None;
            }
            Control::Day(day) => self.select(day),
            Control::Note => return Some(Action::Calendar(self.chosen())),
            Control::Media(part) => {
                return Some(Action::Play(match part {
                    Media::Position => return None,
                    Media::Shuffle => Command::Shuffle,
                    Media::Previous => Command::Previous,
                    Media::Toggle => Command::Toggle,
                    Media::Next => Command::Next,
                    Media::Repeat => Command::Repeat,
                }));
            }
        }
        Some(Action::Redraw)
    }

    fn turn(&mut self, forward: bool) {
        let one = Months::new(1);
        let turned = self.month.and_then(|month| {
            if forward {
                month.checked_add_months(one)
            } else {
                month.checked_sub_months(one)
            }
        });
        // At the end of time it stays.
        self.month = turned.or(self.month);
    }

    fn select(&mut self, day: NaiveDate) {
        self.selected = Some(day);
        self.month = day.with_day(1);
        self.current = Some(Control::Day(day));
    }

    /// The day that the line below the calendar is about.
    fn chosen(&self) -> NaiveDate {
        self.selected.unwrap_or(self.today)
    }

    pub fn scroll(&mut self, up: bool) -> Option<Action> {
        let days = matches!(
            self.current,
            Some(Control::Day(_) | Control::Month | Control::Earlier | Control::Later)
        );
        if days {
            self.turn(!up);
            self.current = Some(Control::Month);
            return Some(Action::Redraw);
        }
        let notices = matches!(
            self.current,
            Some(Control::Clear | Control::Forget(_) | Control::Notice(_))
        );
        if notices {
            let last = self.first + self.listed().len() >= self.notices.len();
            let before = self.height();
            match up {
                true => self.first = self.first.checked_sub(1)?,
                false if last => return None,
                false => self.first += 1,
            }
            self.current = Some(Control::Clear);
            if self.height() == before {
                return Some(Action::Redraw);
            }
            self.fit()?;
            return Some(Action::Resize);
        }
        let slider = match self.current {
            Some(Control::Track(slider)) => slider,
            _ => Slider::Volume,
        };
        let value = self.value(slider)?;
        *value = if up {
            (*value + STEP).min(100)
        } else {
            value.saturating_sub(STEP)
        };
        Some(Self::apply(slider))
    }

    pub fn key(&mut self, key: Key) -> Option<Action> {
        if let Some(Control::Day(day)) = self.current {
            let days = match key {
                Key::Left | Key::Up => {
                    day.checked_sub_days(Days::new(if key == Key::Up { 7 } else { 1 }))
                }
                Key::Right | Key::Down => {
                    day.checked_add_days(Days::new(if key == Key::Down { 7 } else { 1 }))
                }
                _ => None,
            };
            if let Some(day) = days {
                self.select(day);
                return Some(Action::Redraw);
            }
        }
        if let (Key::PageUp | Key::PageDown, Some(_)) = (key, self.month) {
            self.turn(key == Key::PageDown);
            return Some(Action::Redraw);
        }
        // All days together are one stop.
        let mut list = self.controls();
        let stop = match self.current {
            Some(Control::Day(day)) => Some(day),
            _ => self.selected.or(self.month),
        };
        list.retain(|(control, _)| match control {
            Control::Media(Media::Position) => false,
            Control::Day(day) => Some(*day) == stop,
            _ => true,
        });
        let at = list.iter().position(|(c, _)| Some(*c) == self.current);
        let last = list.len() - 1;
        let next = match (key, at) {
            (Key::Escape, _) => return Some(Action::Close),
            (Key::Left | Key::Right, _) if matches!(self.current, Some(Control::Track(_))) => {
                return self.scroll(key == Key::Right);
            }
            (Key::Enter | Key::Character(' '), _) => return self.activate(self.current?),
            (Key::Tab | Key::Right | Key::Down, Some(at)) if at < last => at + 1,
            (Key::Tab | Key::Right | Key::Down | Key::Home, _) => 0,
            (Key::Left | Key::Up, Some(at)) if at > 0 => at - 1,
            (Key::Left | Key::Up | Key::End, _) => last,
            _ => return None,
        };
        self.current = Some(list[next].0);
        Some(Action::Redraw)
    }

    pub fn prepare(&mut self, look: &Look, backdrop: Option<&Backdrop>) {
        let size = (WIDTH, self.height());
        look.floating(&mut self.painter, size, RADIUS, look.sheet, backdrop);
        self.painter.keep_as_base();
    }

    /// What the line below the title says: the name of what the pointer is on,
    /// or else the state of the computer.
    fn status(&self) -> String {
        let network = self.state.network;
        match self.current {
            Some(Control::Settings) => "Ustawienia".to_owned(),
            Some(Control::Switch(at)) if at < self.switches.len() => self.switches[at].text(),
            Some(Control::Media(part)) => match part {
                Media::Position => "Przewiń",
                Media::Shuffle => "Losowo",
                Media::Previous => "Poprzedni",
                Media::Toggle if self.track.as_ref().is_some_and(|t| t.playing) => "Wstrzymaj",
                Media::Toggle => "Odtwarzaj",
                Media::Next => "Następny",
                Media::Repeat => match self.track.as_ref().and_then(|t| t.repeat) {
                    Some(Repeat::All) => "Powtarzaj: wszystko",
                    Some(Repeat::One) => "Powtarzaj: ten utwór",
                    _ => "Powtarzaj: wyłączone",
                },
            }
            .to_owned(),
            Some(Control::Clear) => "Usuń wszystkie powiadomienia".to_owned(),
            Some(Control::Forget(_)) => "Usuń powiadomienie".to_owned(),
            Some(Control::Notice(id)) => {
                let row = self.notices.iter().find(|row| row.id == id);
                row.map(|row| row.app.clone()).unwrap_or_default()
            }
            Some(Control::Screenshot) => "Zrzut ekranu do folderu obrazów".to_owned(),
            Some(Control::Track(Slider::Brightness)) if !self.has_light() => {
                "Jasność: tylko podgląd w oknie".to_owned()
            }
            Some(Control::Track(Slider::Volume) | Control::Mute) if !self.has_sound() => {
                "Głośność: tylko podgląd w oknie".to_owned()
            }
            _ => {
                let connected = if network.connected {
                    "Połączono z siecią"
                } else {
                    "Brak sieci"
                };
                match self.state.battery {
                    Some(percent) => format!("{connected}, bateria {percent}%"),
                    None => connected.to_owned(),
                }
            }
        }
    }

    pub fn draw(&mut self, fonts: &mut Fonts, look: &Look, now: &DateTime<Local>) {
        self.today = now.date_naive();
        self.painter.clear(0.0, 0.0, WIDTH, self.height());
        let status = self.status();
        let painter = &mut self.painter;
        let (x, room) = (PADDING + 2.0, INNER - 48.0);
        let title = TextStyle::strong(18.0);
        painter.text(fonts, "Centrum akcji", x, 23.0, title, TEXT);
        painter.text_within(fonts, &status, x, 44.0, SMALL, look.muted, room);
        for (slider, place) in self.sliders() {
            self.draw_slider(fonts, look, slider, place);
        }
        let (clock, card) = (self.clock(), self.card());
        self.painter
            .rounded(PADDING, clock, INNER, card, CARD, look.highlight);
        for (control, place) in self.controls() {
            match control {
                Control::Mute
                | Control::Track(_)
                | Control::Media(_)
                | Control::Clear
                | Control::Forget(_)
                | Control::Notice(_) => {}
                Control::Clock => self.draw_clock(fonts, look, now, place),
                Control::Day(day) => self.draw_day(fonts, look, day, place),
                Control::Note => self.draw_note(fonts, look, place),
                Control::Earlier | Control::Month | Control::Later => {
                    self.draw_month(fonts, look, control, place);
                }
                _ => self.draw_tile(look, control, place),
            }
        }
        if self.has_player() {
            self.draw_player(fonts, look);
        }
        self.draw_notices(fonts, look, now);
        if self.month.is_some() {
            let middle = clock + FACE + MONTH - 13.0;
            let names = ["pn", "wt", "śr", "cz", "pt", "so", "nd"];
            for (at, name) in names.into_iter().enumerate() {
                let center = PADDING + 8.0 + (at as f32 + 0.5) * DAY;
                let color = if at > 4 { look.accent } else { look.muted };
                self.painter
                    .centered(fonts, name, center, middle, SMALL, color);
            }
        }
    }

    fn draw_tile(&mut self, look: &Look, control: Control, place: Place) {
        let (icon, on, usable) = match control {
            Control::Switch(at) => {
                let switch = self.switches[at];
                (switch.icon(), switch.on, switch.reach != Reach::Missing)
            }
            Control::Screenshot => (Icon::Picture, false, true),
            _ => (Icon::Settings, false, true),
        };
        let plain = if usable { TEXT } else { look.muted };
        let Place { x, y, w, h } = place;
        let painter = &mut self.painter;
        let current = self.current == Some(control);
        let (back, color) = if on {
            (look.accent.into(), look.accent.foreground())
        } else if current {
            (look.line, plain)
        } else {
            (look.highlight, plain)
        };
        painter.rounded(x, y, w, h, CARD, back);
        // A little like glass: light from above, and an edge that catches it.
        painter.sheen(x, y, w, h, CARD, if on { 0.16 } else { 0.08 });
        let edge = Ink {
            color: TEXT,
            alpha: if usable { 0.12 } else { 0.06 },
        };
        painter.outline(x, y, w, h, CARD, edge);
        if current && on {
            painter.outline(x, y, w, h, CARD, TEXT);
        }
        let (center, middle) = (x + w / 2.0, y + h / 2.0);
        painter.icon(icon, center - 10.0, middle - 10.0, 20.0, color);
    }

    fn draw_slider(&mut self, fonts: &mut Fonts, look: &Look, slider: Slider, place: Place) {
        let middle = place.y + SLIDER / 2.0;
        let (current, held) = (self.current, self.holding == Some(slider));
        let volume = self.state.volume;
        let painter = &mut self.painter;
        painter.rounded(place.x, place.y, place.w, place.h, CARD, look.highlight);
        let (icon, percent, muted) = match (slider, volume) {
            (Slider::Volume, Some(Volume { percent, muted })) => (Icon::Volume, percent, muted),
            (Slider::Volume, None) => {
                let text = "Dźwięk jest tu niedostępny";
                painter.icon(Icon::Volume, PADDING + 13.0, middle - 9.0, 18.0, look.muted);
                painter.text(fonts, text, PADDING + 52.0, middle, NORMAL, look.muted);
                return;
            }
            _ => (Icon::Sun, self.state.brightness.unwrap_or(0), false),
        };
        if slider == Slider::Volume && current == Some(Control::Mute) {
            painter.rounded(PADDING + 4.0, middle - 18.0, 36.0, 36.0, 8.0, look.line);
        }
        let color = if muted { look.muted } else { TEXT };
        painter.icon(icon, PADDING + 13.0, middle - 9.0, 18.0, color);
        let (x, width) = (PADDING + 52.0, INNER - 112.0);
        let used = width * f32::from(percent) / 100.0;
        painter.rounded(x, middle - 3.0, width, 6.0, 3.0, look.line);
        if used > 6.0 {
            let color = if muted { look.muted } else { look.accent };
            painter.rounded(x, middle - 3.0, used, 6.0, 3.0, color);
        }
        painter.rounded(x + used - 8.0, middle - 8.0, 16.0, 16.0, 8.0, TEXT);
        if held || current == Some(Control::Track(slider)) {
            let (x, y) = (x + used - 11.0, middle - 11.0);
            painter.outline(x, y, 22.0, 22.0, 11.0, look.accent);
        }
        let text = if muted {
            "Cisza".to_owned()
        } else {
            format!("{percent}%")
        };
        painter.centered(fonts, &text, WIDTH - PADDING - 26.0, middle, NORMAL, TEXT);
    }

    fn draw_clock(&mut self, fonts: &mut Fonts, look: &Look, now: &DateTime<Local>, place: Place) {
        let Place { x, y, w, h } = place;
        let painter = &mut self.painter;
        if self.current == Some(Control::Clock) {
            painter.outline(x, y, w, h, CARD, look.line);
        }
        let time = now.format("%H:%M").to_string();
        let big = TextStyle::strong(30.0);
        painter.text(fonts, &time, x + 14.0, y + 27.0, big, TEXT);
        let date = long_date(self.today);
        painter.text(fonts, &date, x + 14.0, y + 55.0, NORMAL, SOFT);
        let icon = if self.month.is_some() {
            Icon::Up
        } else {
            Icon::Down
        };
        painter.icon(icon, x + w - 30.0, y + h / 2.0 - 8.0, 16.0, SOFT);
    }

    fn draw_player(&mut self, fonts: &mut Fonts, look: &Look) {
        let (top, media) = (self.below(), self.media());
        let current = self.current;
        let (Some(track), painter) = (&self.track, &mut self.painter) else {
            return;
        };
        painter.rounded(PADDING, top, INNER, MEDIA, CARD, look.highlight);
        let (x, y) = (PADDING + EDGE, top + EDGE);
        painter.rounded(x, y, COVER, COVER, 8.0, look.line);
        if let Some(cover) = &track.cover {
            // Covers are square, but some players send films.
            let (w, h) = (cover.width() as f32, cover.height() as f32);
            let part = COVER / w.max(h);
            let (w, h) = (w * part, h * part);
            let (x, y) = (x + (COVER - w) / 2.0, y + (COVER - h) / 2.0);
            painter.thumbnail(x, y, w, h, 8.0, cover);
        } else {
            painter.icon(Icon::Music, x + 20.0, y + 20.0, 24.0, SOFT);
        }
        let x = x + COVER + EDGE;
        let wide = WIDTH - PADDING - EDGE - x;
        let title = TextStyle::strong(14.0);
        painter.text_within(fonts, &track.title, x, y + 9.0, title, TEXT, wide);
        painter.text_within(fonts, &track.artist, x, y + 27.0, NORMAL, look.muted, wide);
        let position = track.position(Instant::now());
        if let Some(length) = track.length {
            let used = wide * (position.as_secs_f32() / length.as_secs_f32()).min(1.0);
            let high = if current == Some(Control::Media(Media::Position)) {
                6.0
            } else {
                4.0
            };
            let y = y + 43.0 - high / 2.0;
            painter.rounded(x, y, wide, high, high / 2.0, look.line);
            if used >= high {
                painter.rounded(x, y, used, high, high / 2.0, look.accent);
            }
            // From whole seconds, so that both change together.
            let rest = Duration::from_secs(length.as_secs().saturating_sub(position.as_secs()));
            let rest = format!("-{}", clock_text(rest));
            let left = WIDTH - PADDING - EDGE - fonts.width(&rest, SMALL, self.scale);
            painter.text(fonts, &rest, left, top + EDGE + 57.0, SMALL, look.muted);
        }
        let passed = clock_text(position);
        painter.text(fonts, &passed, x, top + EDGE + 57.0, SMALL, look.muted);
        for (part, Place { x, y, w, h }, can) in media {
            let pointed = current == Some(Control::Media(part));
            let (center, middle) = (x + w / 2.0, y + h / 2.0);
            let (icon, on) = match part {
                Media::Position => continue,
                Media::Toggle => {
                    painter.rounded(x, y, w, h, w / 2.0, look.accent);
                    painter.sheen(x, y, w, h, w / 2.0, 0.16);
                    if pointed {
                        painter.outline(x, y, w, h, w / 2.0, TEXT);
                    }
                    let icon = if track.playing {
                        Icon::Pause
                    } else {
                        Icon::Play
                    };
                    let color = look.accent.foreground();
                    painter.icon(icon, center - 11.0, middle - 11.0, 22.0, color);
                    continue;
                }
                Media::Shuffle => (Icon::Shuffle, track.shuffle == Some(true)),
                Media::Previous => (Icon::Previous, false),
                Media::Next => (Icon::Next, false),
                Media::Repeat => (Icon::Repeat, track.repeat.unwrap_or_default() != Repeat::No),
            };
            if pointed {
                painter.rounded(x, y, w, h, 8.0, look.line);
            }
            let color = match (can, on) {
                (false, _) => look.muted,
                (_, true) => look.accent,
                _ => TEXT,
            };
            painter.icon(icon, center - 9.0, middle - 9.0, 18.0, color);
            if part == Media::Repeat && track.repeat == Some(Repeat::One) {
                painter.centered(fonts, "1", center, middle, TextStyle::strong(8.0), color);
            }
        }
    }

    fn draw_notices(&mut self, fonts: &mut Fonts, look: &Look, now: &DateTime<Local>) {
        let list: Vec<(Row, Place)> = self
            .listed()
            .into_iter()
            .map(|(row, place)| (row.clone(), place))
            .collect();
        let Some((_, last)) = list.last() else {
            return;
        };
        let top = self.beside();
        let height = last.y + last.h + 4.0 - top;
        let painter = &mut self.painter;
        painter.rounded(PADDING, top, INNER, height, CARD, look.highlight);
        let (x, middle) = (PADDING + EDGE, top + 19.0);
        let count = self.notices.len();
        let title = if count > list.len() {
            format!("Powiadomienia ({count})")
        } else {
            "Powiadomienia".to_owned()
        };
        painter.text(fonts, &title, x, middle, STRONG, TEXT);
        let clear = WIDTH - PADDING - 78.0;
        if self.current == Some(Control::Clear) {
            painter.rounded(clear, top + 5.0, 72.0, 28.0, 7.0, look.line);
        }
        painter.centered(fonts, "Wyczyść", clear + 36.0, middle, SMALL, SOFT);
        for (row, Place { x, y, w, h }) in list {
            let forget = self.current == Some(Control::Forget(row.id));
            let pointed = forget || self.current == Some(Control::Notice(row.id));
            if pointed {
                painter.rounded(x + 4.0, y, w - 8.0, h, 8.0, look.line);
            }
            let picture = row.picture.as_ref();
            draw_tile(
                painter,
                look,
                picture,
                Icon::Info,
                (x + 10.0, y + 10.0),
                32.0,
            );
            let age = row.age(now);
            let used = fonts.width(&age, SMALL, self.scale);
            let end = x + w - 14.0;
            painter.text(fonts, &age, end - used, y + 16.0, SMALL, look.muted);
            let left = x + BESIDE;
            let room = end - used - 8.0 - left;
            painter.text_within(fonts, &row.title, left, y + 16.0, STRONG, TEXT, room);
            let all = self.opened == Some(row.id);
            let lines = if all { row.lines.len() } else { 1 };
            for (at, line) in row.lines.iter().take(lines).enumerate() {
                let middle = y + 36.0 + 17.0 * at as f32;
                // The first of several says that there is more.
                let line = if !all && row.lines.len() > 1 {
                    &format!("{line} …")
                } else {
                    line
                };
                painter.text_within(fonts, line, left, middle, NORMAL, SOFT, NOTICE_TEXT);
            }
            if pointed {
                let (x, y) = (x + w - 36.0, y + 26.0);
                let color = if forget { TEXT } else { look.muted };
                painter.icon(Icon::Close, x + 9.0, y + 6.0, 12.0, color);
            }
        }
    }

    fn draw_note(&mut self, fonts: &mut Fonts, look: &Look, place: Place) {
        let Place { x, y, w, h } = place;
        let day = self.chosen();
        let mut entries: Vec<String> = holiday(day).map(str::to_owned).into_iter().collect();
        entries.extend(self.agenda.on(day).iter().map(|event| event.line()));
        let text = if entries.is_empty() {
            format!("{}: brak wpisów", day_month(day))
        } else {
            format!("{}: {}", day_month(day), entries.join(", "))
        };
        let (painter, middle) = (&mut self.painter, y + h / 2.0);
        if self.current == Some(Control::Note) {
            painter.rounded(x, y, w, h, 7.0, look.line);
        }
        painter.text_within(fonts, &text, x + 8.0, middle, SMALL, SOFT, w - 36.0);
        painter.icon(Icon::Right, x + w - 19.0, middle - 6.0, 12.0, SOFT);
    }

    fn draw_month(&mut self, fonts: &mut Fonts, look: &Look, control: Control, place: Place) {
        let Place { x, y, w, h } = place;
        let (center, middle) = (x + w / 2.0, y + h / 2.0);
        let painter = &mut self.painter;
        if self.current == Some(control) {
            painter.rounded(x, y, w, h, 8.0, look.line);
        }
        let icon = match (control, self.month) {
            (Control::Month, Some(month)) => {
                let text = format!("{} {}", month_name(month), month.year());
                return painter.centered(fonts, &text, center, middle, STRONG, TEXT);
            }
            (Control::Earlier, _) => Icon::Left,
            _ => Icon::Right,
        };
        painter.icon(icon, center - 7.0, middle - 7.0, 14.0, TEXT);
    }

    fn draw_day(&mut self, fonts: &mut Fonts, look: &Look, day: NaiveDate, place: Place) {
        let Place { x, y, w, h } = place;
        let (center, middle) = (x + w / 2.0, y + h / 2.0);
        let size = h.min(28.0);
        let (left, top) = (center - size / 2.0, middle - size / 2.0);
        let painter = &mut self.painter;
        let inside = self.month.is_some_and(|m| m.month() == day.month());
        let weekend = day.weekday() == Weekday::Sat || is_free(day);
        let (mut color, mut style) = match (inside, weekend) {
            (false, _) => (look.muted, NORMAL),
            (_, true) => (look.accent, NORMAL),
            _ => (TEXT, NORMAL),
        };
        if day == self.today {
            painter.rounded(left, top, size, size, size / 2.0, look.accent);
            (color, style) = (look.accent.foreground(), STRONG);
        } else if self.selected == Some(day) {
            painter.rounded(left, top, size, size, size / 2.0, look.line);
        }
        if self.current == Some(Control::Day(day)) {
            painter.outline(left, top, size, size, size / 2.0, SOFT);
        }
        let text = day.day().to_string();
        painter.centered(fonts, &text, center, middle, style, color);
        if self.agenda.has(day) {
            painter.rounded(center - 2.0, middle + 8.0, 4.0, 4.0, 2.0, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::Network;

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    const TOGGLES: [Toggle; 9] = [
        Toggle::Wifi,
        Toggle::Bluetooth,
        Toggle::Airplane,
        Toggle::NightLight,
        Toggle::Saver,
        Toggle::Cast,
        Toggle::Rotation,
        Toggle::Hotspot,
        Toggle::Quiet,
    ];

    fn with_room(own_computer: bool, volume: bool, room: f32) -> Quick {
        let state = State {
            volume: volume.then_some(Volume {
                percent: 40,
                muted: false,
            }),
            network: Network {
                connected: true,
                wifi: own_computer.then_some(true),
            },
            battery: Some(80),
            brightness: own_computer.then_some(60),
            ..State::default()
        };
        let on = |toggle| match toggle {
            Toggle::Saver => None,
            _ => own_computer.then_some(toggle == Toggle::Wifi),
        };
        let switches = TOGGLES.map(|t| Switch::new(t, on(t), !own_computer));
        let (switches, look) = (switches.to_vec(), Appearance::default());
        let mut agenda = Agenda::default();
        let event = crate::agenda::Event::new("Zakupy", date(2026, 12, 29));
        agenda.add(event).unwrap();
        let agenda = Rc::new(agenda);
        let today = date(2026, 12, 27);
        Quick::new(
            1.0,
            room,
            state,
            switches,
            look,
            (today, agenda),
            !own_computer,
        )
        .unwrap()
    }

    fn quick(own_computer: bool, volume: bool) -> Quick {
        with_room(own_computer, volume, 740.0)
    }

    fn switch(toggle: Toggle) -> Control {
        Control::Switch(TOGGLES.iter().position(|t| *t == toggle).unwrap())
    }

    fn center(quick: &Quick, wanted: Control) -> (i16, i16) {
        let (_, p) = quick
            .controls()
            .into_iter()
            .find(|c| c.0 == wanted)
            .unwrap();
        ((p.x + p.w / 2.0) as i16, (p.y + p.h / 2.0) as i16)
    }

    fn click(quick: &mut Quick, wanted: Control) -> Option<Action> {
        let (x, y) = center(quick, wanted);
        quick.click(x, y)
    }

    fn row(id: u32) -> Row {
        Row {
            id,
            title: format!("Wiadomość {id}"),
            app: "poczta".to_owned(),
            lines: vec!["Pierwszy wiersz".to_owned(), "drugi".to_owned()],
            when: Local::now(),
            picture: None,
            opens: id == 1,
        }
    }

    #[test]
    fn notifications_come_last_and_fit() {
        for room in [500.0, 560.0, 740.0, 1000.0] {
            let mut quick = with_room(true, true, room);
            let empty = quick.height();
            assert_eq!(quick.set_notices(Vec::new()), Some(Action::Redraw));
            quick.set_notices((1..=9).map(row).collect());
            quick.set_track(Some(crate::player::sample("Nocna jazda", true)));
            let look = Look::new(&Appearance::default(), None);
            quick.draw(&mut Fonts::default(), &look, &Local::now());
            assert!(quick.height() <= room.max(empty), "{room}");
            for (control, p) in quick.controls() {
                assert!(p.y + p.h <= quick.height(), "{control:?}");
            }
        }
        let mut quick = quick(true, true);
        quick.set_notices((1..=9).map(row).collect());
        assert_eq!(quick.listed().len(), MOST_NOTICES);
        assert_eq!(
            click(&mut quick, Control::Clear),
            Some(Action::ClearNotices)
        );
        let open = click(&mut quick, Control::Notice(1));
        assert_eq!(open, Some(Action::OpenNotice(1)));
        let before = quick.height();
        assert_eq!(click(&mut quick, Control::Notice(2)), Some(Action::Resize));
        assert_eq!(quick.height(), before + 17.0);
        click(&mut quick, Control::Notice(2));
        // The wheel goes through all of them, and no further.
        quick.current = Some(Control::Clear);
        for _ in 0..5 {
            assert_eq!(quick.scroll(false), Some(Action::Redraw));
        }
        assert_eq!(quick.scroll(false), None);
        assert_eq!(quick.listed().last().unwrap().0.id, 9);
        let forget = click(&mut quick, Control::Forget(9));
        assert_eq!(forget, Some(Action::ForgetNotice(9)));
        quick.set_notices((1..=2).map(row).collect());
        assert_eq!((quick.first, quick.listed().len()), (0, 2));
    }

    #[test]
    fn music_is_below_the_clock_while_there_is_any() {
        let mut quick = quick(true, true);
        let before = quick.height();
        assert_eq!(quick.next_second(), None);
        let track = || Some(crate::player::sample("Nocna jazda", true));
        assert_eq!(quick.set_track(track()), Some(Action::Resize));
        assert_eq!(quick.height(), before + GAP + MEDIA);
        assert_eq!(quick.set_track(track()), Some(Action::Redraw));
        assert!(quick.next_second().is_some());
        let toggle = click(&mut quick, Control::Media(Media::Toggle));
        assert_eq!(toggle, Some(Action::Play(Command::Toggle)));
        let middle = click(&mut quick, Control::Media(Media::Position));
        let Some(Action::Play(Command::Seek(part))) = middle else {
            panic!("{middle:?}");
        };
        assert!((495..=505).contains(&part), "{part}");
        // The month needs its place.
        assert_eq!(click(&mut quick, Control::Clock), Some(Action::Resize));
        assert!(!quick.has_player() && quick.next_second().is_none());
        quick.clicked = None;
        click(&mut quick, Control::Clock);
        assert_eq!(quick.set_track(None), Some(Action::Resize));
        assert_eq!(quick.height(), before);
    }

    #[test]
    fn times_are_short() {
        let text = |seconds| clock_text(Duration::from_secs(seconds));
        assert_eq!([text(84), text(3_725)], ["1:24", "1:02:05"]);
    }

    #[test]
    fn everything_is_shown_and_fits() {
        for (own, volume, room) in [
            (false, false, 740.0),
            (true, true, 740.0),
            (true, true, 548.0),
        ] {
            let mut quick = with_room(own, volume, room);
            for open in [false, true] {
                assert_eq!(quick.month.is_some(), open);
                quick.clicked = None;
                let controls = quick.controls();
                for control in TOGGLES.map(switch).into_iter().chain([Control::Settings]) {
                    assert!(controls.iter().any(|c| c.0 == control), "{control:?}");
                }
                let light = Control::Track(Slider::Brightness);
                let tight = open && room < 600.0;
                assert_eq!(controls.iter().any(|c| c.0 == light), !tight);
                assert!(quick.height() <= room, "{} {room}", quick.height());
                for (control, p) in controls {
                    let fits = p.x + p.w <= WIDTH - PADDING + 0.1 && p.y + p.h <= quick.height();
                    assert!(fits, "{control:?}");
                }
                let look = Look::new(&Appearance::default(), None);
                quick.prepare(&look, None);
                quick.draw(&mut Fonts::default(), &look, &Local::now());
                assert_eq!(quick.picture().height(), quick.height() as u32);
                quick.today = date(2026, 12, 27);
                assert_eq!(click(&mut quick, Control::Clock), Some(Action::Resize));
            }
        }
    }

    #[test]
    fn switches_tell_what_they_change() {
        let mut quick = quick(true, true);
        let night = switch(Toggle::NightLight);
        assert_eq!(click(&mut quick, night), Some(Action::ApplyLook));
        assert!(quick.appearance.night_light);
        let quiet = switch(Toggle::Quiet);
        assert_eq!(click(&mut quick, quiet), Some(Action::ApplyLook));
        assert!(quick.appearance.do_not_disturb);
        let plane = click(&mut quick, switch(Toggle::Airplane));
        assert_eq!(plane, Some(Action::Switch(Toggle::Airplane)));
        assert!(!quick.switches[0].on, "Wi-Fi goes off with it");
        assert_eq!(click(&mut quick, switch(Toggle::Saver)), None, "missing");
        assert!(quick.status().ends_with("niedostępne") || quick.current.is_none());
        assert_eq!(click(&mut quick, Control::Mute), Some(Action::SetMuted));
        let settings = click(&mut quick, Control::Settings);
        assert_eq!(settings, Some(Action::Settings(Page::Look)));
    }

    #[test]
    fn two_clicks_open_the_calendar() {
        for room in [740.0, 548.0] {
            let mut quick = with_room(true, true, room);
            let (x, y) = center(&quick, Control::Clock);
            assert_eq!(quick.click(x, y), Some(Action::Resize));
            let today = date(2026, 12, 27);
            assert_eq!(quick.click(x, y), Some(Action::Calendar(today)));
            let day = date(2026, 12, 29);
            let (x, y) = center(&quick, Control::Day(day));
            assert_eq!(quick.click(x, y), Some(Action::Redraw));
            assert_eq!(quick.click(x, y), Some(Action::Calendar(day)));
            assert_eq!(
                click(&mut quick, Control::Note),
                Some(Action::Calendar(day))
            );
        }
    }

    #[test]
    fn in_a_window_switches_are_only_shown() {
        let mut quick = quick(false, false);
        for toggle in [Toggle::Wifi, Toggle::Saver, Toggle::Rotation] {
            let at = switch(toggle);
            assert_eq!(click(&mut quick, at), Some(Action::Redraw));
            quick.current = Some(at);
            assert!(quick.status().contains("podgląd"));
        }
        assert!(quick.switches[0].on && !quick.has_light() && !quick.has_sound());
    }

    #[test]
    fn the_volume_follows_the_pointer() {
        let mut quick = quick(true, true);
        assert_eq!(
            click(&mut quick, Control::Track(Slider::Volume)),
            Some(Action::Redraw)
        );
        assert_eq!(quick.state.volume.unwrap().percent, 50);
        assert!(quick.point(2000, -50) && quick.is_held());
        assert_eq!(quick.release(), Some(Action::SetVolume));
        assert_eq!(quick.state.volume.unwrap().percent, 100);
        assert_eq!(quick.release(), None);
        quick.scroll(false);
        assert_eq!(quick.state.volume.unwrap().percent, 95);
    }

    #[test]
    fn the_calendar_shows_whole_weeks_and_turns() {
        assert_eq!(first_shown(date(2026, 12, 1)), date(2026, 11, 30));
        assert_eq!(first_shown(date(2027, 2, 1)), date(2027, 2, 1));
        let mut quick = quick(true, true);
        click(&mut quick, Control::Clock);
        click(&mut quick, Control::Later);
        assert_eq!(quick.month, Some(date(2027, 1, 1)));
        // A day of the month before leads there.
        let day = date(2026, 12, 31);
        assert_eq!(click(&mut quick, Control::Day(day)), Some(Action::Redraw));
        assert_eq!(quick.month, Some(date(2026, 12, 1)));
        assert_eq!(quick.selected, Some(day));
        quick.key(Key::Right);
        assert_eq!(quick.selected, Some(date(2027, 1, 1)));
        quick.key(Key::Up);
        assert_eq!(quick.selected, Some(date(2026, 12, 25)));
        // The wheel turns months here and leaves the volume alone.
        quick.scroll(true);
        assert_eq!(quick.month, Some(date(2026, 11, 1)));
        assert_eq!(quick.state.volume.unwrap().percent, 40);
        click(&mut quick, Control::Month);
        assert_eq!(quick.month, Some(date(2026, 12, 1)));
        quick.month = NaiveDate::MAX.with_day(1);
        quick.turn(true);
        assert_eq!(quick.month, NaiveDate::MAX.with_day(1));
        click(&mut quick, Control::Clock);
        assert_eq!(quick.month, None);
    }

    #[test]
    fn the_keyboard_goes_around() {
        let mut quick = quick(true, true);
        click(&mut quick, Control::Clock);
        quick.current = None;
        let mut seen = Vec::new();
        for _ in 0..24 {
            quick.key(Key::Tab);
            seen.push(quick.current.unwrap());
        }
        // Header, ten tiles, three controls of sliders, clock, three of the month.
        assert_eq!(seen[0], Control::Screenshot);
        assert_eq!(seen[10], Control::Settings);
        assert_eq!(seen[18], Control::Day(date(2026, 12, 1)));
        assert_eq!(seen[19], Control::Note);
        assert_eq!(seen[20], Control::Screenshot);
        assert_eq!(quick.key(Key::Escape), Some(Action::Close));
    }
}
