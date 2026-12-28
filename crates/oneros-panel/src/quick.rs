//! Quick actions: a small first version of the action center, with a calendar
//! below the clock.

use chrono::{DateTime, Datelike as _, Days, Local, Months, NaiveDate, Weekday};
use oneros_core::appearance::{Appearance, Style};
use oneros_draw::{Fonts, Icon, NORMAL, Painter, Pixmap, STRONG, TextStyle};
use oneros_x11::Backdrop;

use crate::clock::{long_date, month_name};
use crate::look::{Look, Place, SOFT, TEXT};
use crate::menu::{Action, Key};
use crate::preferences::Page;
use crate::system::{State, Volume};

const WIDTH: f32 = 352.0;
const PADDING: f32 = 14.0;
const INNER: f32 = WIDTH - 2.0 * PADDING;
pub const RADIUS: f32 = 14.0;
const HEADER: f32 = 62.0;
const GAP: f32 = 8.0;
/// Switches in a row, and their height.
const COLUMNS: usize = 5;
const TILE: f32 = 52.0;
const SOUND: f32 = HEADER + TILE + GAP;
const SLIDER: f32 = 44.0;
const CLOCK: f32 = SOUND + SLIDER + GAP;
const FACE: f32 = 72.0;
/// Top of the calendar in the card of the clock, and of its days.
const MONTH: f32 = CLOCK + FACE;
const DAYS: f32 = MONTH + 62.0;
const DAY: (f32, f32) = ((INNER - 16.0) / 7.0, 32.0);
const CARD: f32 = 10.0;
const SMALL: TextStyle = TextStyle::normal(12.0);
const STEP: u8 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    Settings,
    Network,
    Glass,
    Snapping,
    Screenshot,
    Overview,
    Look,
    Mute,
    Track,
    Clock,
    Earlier,
    Month,
    Later,
    Day(NaiveDate),
}

pub struct Quick {
    painter: Painter,
    scale: f32,
    pub state: State,
    pub appearance: Appearance,
    current: Option<Control>,
    holding: bool,
    today: NaiveDate,
    /// First day of the month on display, if the calendar is open.
    month: Option<NaiveDate>,
    selected: Option<NaiveDate>,
}

fn height(open: bool) -> f32 {
    let calendar = if open {
        DAYS - MONTH + 6.0 * DAY.1 + 8.0
    } else {
        0.0
    };
    MONTH + calendar + PADDING
}

fn painter(scale: f32, open: bool) -> Option<Painter> {
    let size = |v: f32| (v * scale).round() as u32;
    Painter::new(scale, (size(WIDTH), size(height(open))))
}

/// The day at the top left of a month: a Monday.
fn first_shown(month: NaiveDate) -> NaiveDate {
    month.week(Weekday::Mon).first_day()
}

impl Quick {
    pub fn new(scale: f32, state: State, appearance: Appearance, today: NaiveDate) -> Option<Self> {
        Some(Self {
            painter: painter(scale, false)?,
            scale,
            state,
            appearance,
            current: None,
            holding: false,
            today,
            month: None,
            selected: None,
        })
    }

    pub fn picture(&self) -> &Pixmap {
        self.painter.pixmap()
    }

    fn switches(&self) -> impl Iterator<Item = Control> {
        // Without a radio there is nothing to switch.
        let network = self.state.network.wifi.map(|_| Control::Network);
        let others = [
            Control::Glass,
            Control::Snapping,
            Control::Screenshot,
            Control::Overview,
            Control::Look,
        ];
        network.into_iter().chain(others).take(COLUMNS)
    }

    fn controls(&self) -> Vec<(Control, Place)> {
        let settings = Place::new(WIDTH - PADDING - 36.0, 13.0, 36.0, 36.0);
        let mut list = vec![(Control::Settings, settings)];
        let wide = (INNER - (COLUMNS - 1) as f32 * GAP) / COLUMNS as f32;
        for (index, control) in self.switches().enumerate() {
            let x = PADDING + index as f32 * (wide + GAP);
            list.push((control, Place::new(x, HEADER, wide, TILE)));
        }
        if self.state.volume.is_some() {
            let mute = Place::new(PADDING + 4.0, SOUND + 4.0, 36.0, 36.0);
            let track = Place::new(PADDING + 52.0, SOUND + 4.0, INNER - 112.0, 36.0);
            list.extend([(Control::Mute, mute), (Control::Track, track)]);
        }
        list.push((Control::Clock, Place::new(PADDING, CLOCK, INNER, FACE)));
        if let Some(month) = self.month {
            let button = |x| Place::new(x, MONTH + 2.0, 32.0, 32.0);
            let title = Place::new(PADDING + 48.0, MONTH + 2.0, INNER - 96.0, 32.0);
            list.push((Control::Earlier, button(PADDING + 8.0)));
            list.push((Control::Month, title));
            list.push((Control::Later, button(WIDTH - PADDING - 40.0)));
            for (index, day) in first_shown(month).iter_days().take(42).enumerate() {
                let x = PADDING + 8.0 + (index % 7) as f32 * DAY.0;
                let y = DAYS + (index / 7) as f32 * DAY.1;
                list.push((Control::Day(day), Place::new(x, y, DAY.0, DAY.1)));
            }
        }
        list
    }

    fn at(&self, x: i16, y: i16) -> Option<(Control, Place)> {
        let (x, y) = (f32::from(x) / self.scale, f32::from(y) / self.scale);
        self.controls().into_iter().find(|(_, p)| p.has(x, y))
    }

    /// Whether the pointer holds the slider, also outside.
    pub fn is_held(&self) -> bool {
        self.holding
    }

    /// The button was released: use the volume chosen last.
    pub fn release(&mut self) -> Option<Action> {
        std::mem::take(&mut self.holding).then_some(Action::SetVolume)
    }

    fn slide(&mut self, x: i16) -> bool {
        let track = self.controls().into_iter().find(|c| c.0 == Control::Track);
        let (Some((_, place)), Some(volume)) = (track, &mut self.state.volume) else {
            return false;
        };
        let share = (f32::from(x) / self.scale - place.x) / place.w;
        let percent = (share.clamp(0.0, 1.0) * 100.0).round() as u8;
        std::mem::replace(&mut volume.percent, percent) != percent
    }

    pub fn point(&mut self, x: i16, y: i16) -> bool {
        if self.holding {
            return self.slide(x);
        }
        let current = self.at(x, y).map(|(control, _)| control);
        let changed = current != self.current;
        self.current = current;
        changed
    }

    pub fn click(&mut self, x: i16, y: i16) -> Option<Action> {
        let (control, _) = self.at(x, y)?;
        if control == Control::Track {
            self.holding = true;
            self.slide(x);
            return Some(Action::Redraw);
        }
        self.activate(control)
    }

    fn activate(&mut self, control: Control) -> Option<Action> {
        match control {
            Control::Settings | Control::Look => return Some(Action::Settings(Page::Look)),
            Control::Network => {
                let wifi = self.state.network.wifi.as_mut()?;
                *wifi = !*wifi;
                return Some(Action::SetWifi);
            }
            Control::Glass => {
                self.appearance.style = match self.appearance.style {
                    Style::Glass => Style::Opaque,
                    Style::Opaque => Style::Glass,
                };
                return Some(Action::ApplyLook);
            }
            Control::Snapping => {
                self.appearance.snapping = !self.appearance.snapping;
                return Some(Action::ApplyLook);
            }
            Control::Screenshot => return Some(Action::Screenshot),
            Control::Overview => return Some(Action::Overview),
            Control::Mute => {
                let volume = self.state.volume.as_mut()?;
                volume.muted = !volume.muted;
                return Some(Action::SetMuted);
            }
            Control::Track => return None,
            Control::Clock => {
                let month = match self.month {
                    Some(_) => None,
                    None => self.today.with_day(1),
                };
                self.painter = painter(self.scale, month.is_some())?;
                self.month = month;
                self.selected = None;
                return Some(Action::Resize);
            }
            Control::Earlier => self.turn(false),
            Control::Later => self.turn(true),
            Control::Month => {
                self.month = self.today.with_day(1);
                self.selected = None;
            }
            Control::Day(day) => self.select(day),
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
        let volume = self.state.volume.as_mut()?;
        volume.percent = if up {
            (volume.percent + STEP).min(100)
        } else {
            volume.percent.saturating_sub(STEP)
        };
        Some(Action::SetVolume)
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
            Control::Day(day) => Some(*day) == stop,
            _ => true,
        });
        let at = list.iter().position(|(c, _)| Some(*c) == self.current);
        let last = list.len() - 1;
        let next = match (key, at) {
            (Key::Escape, _) => return Some(Action::Close),
            (Key::Left | Key::Right, _) if self.current == Some(Control::Track) => {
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
        let size = (WIDTH, height(self.month.is_some()));
        look.floating(&mut self.painter, size, RADIUS, look.sheet, backdrop);
        self.painter.keep_as_base();
    }

    /// What the line below the title says: the name of what the pointer is on,
    /// or else the state of the computer.
    fn status(&self) -> String {
        let network = self.state.network;
        let on = |on: bool| if on { "włączone" } else { "wyłączone" };
        match self.current {
            Some(Control::Settings) => "Ustawienia".to_owned(),
            Some(Control::Look) => "Ustawienia wyglądu".to_owned(),
            Some(Control::Network) => format!("Wi-Fi: {}", on(network.wifi == Some(true))),
            Some(Control::Glass) => {
                format!("Glass: {}", on(self.appearance.style == Style::Glass))
            }
            Some(Control::Snapping) => {
                format!("Przyciąganie okien: {}", on(self.appearance.snapping))
            }
            Some(Control::Screenshot) => "Zrzut ekranu do folderu obrazów".to_owned(),
            Some(Control::Overview) => "Wszystkie okna".to_owned(),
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
        self.painter
            .clear(0.0, 0.0, WIDTH, height(self.month.is_some()));
        let status = self.status();
        let painter = &mut self.painter;
        let (x, room) = (PADDING + 2.0, INNER - 48.0);
        let title = TextStyle::strong(18.0);
        painter.text(fonts, "Centrum akcji", x, 23.0, title, TEXT);
        painter.text_within(fonts, &status, x, 44.0, SMALL, look.muted, room);
        painter.rounded(PADDING, SOUND, INNER, SLIDER, CARD, look.highlight);
        if self.state.volume.is_none() {
            let text = "Dźwięk jest tu niedostępny";
            let middle = SOUND + SLIDER / 2.0;
            painter.icon(Icon::Volume, PADDING + 13.0, middle - 9.0, 18.0, look.muted);
            painter.text(fonts, text, PADDING + 52.0, middle, NORMAL, look.muted);
        }
        let card = height(self.month.is_some()) - CLOCK - PADDING;
        painter.rounded(PADDING, CLOCK, INNER, card, CARD, look.highlight);
        for (control, place) in self.controls() {
            match control {
                Control::Mute => self.draw_volume(fonts, look),
                Control::Track => {}
                Control::Clock => self.draw_clock(fonts, look, now, place),
                Control::Day(day) => self.draw_day(fonts, look, day, place),
                Control::Earlier | Control::Month | Control::Later => {
                    self.draw_month(fonts, look, control, place);
                }
                _ => self.draw_tile(look, control, place),
            }
        }
        if self.month.is_some() {
            let names = ["pn", "wt", "śr", "cz", "pt", "so", "nd"];
            for (at, name) in names.into_iter().enumerate() {
                let center = PADDING + 8.0 + (at as f32 + 0.5) * DAY.0;
                let color = if at > 4 { look.accent } else { look.muted };
                self.painter
                    .centered(fonts, name, center, DAYS - 13.0, SMALL, color);
            }
        }
    }

    fn draw_tile(&mut self, look: &Look, control: Control, place: Place) {
        let (icon, on) = match control {
            Control::Network => (Icon::Network, self.state.network.wifi == Some(true)),
            Control::Glass => (Icon::Window, self.appearance.style == Style::Glass),
            Control::Snapping => (Icon::Dock, self.appearance.snapping),
            Control::Screenshot => (Icon::Picture, false),
            Control::Overview => (Icon::Windows, false),
            Control::Look => (Icon::Look, false),
            _ => (Icon::Settings, false),
        };
        let Place { x, y, w, h } = place;
        let painter = &mut self.painter;
        let current = self.current == Some(control);
        let (back, color) = if on {
            (look.accent.into(), look.accent.foreground())
        } else if current {
            (look.line, TEXT)
        } else {
            (look.highlight, TEXT)
        };
        painter.rounded(x, y, w, h, CARD, back);
        if current && on {
            painter.outline(x, y, w, h, CARD, TEXT);
        }
        let (center, middle) = (x + w / 2.0, y + h / 2.0);
        painter.icon(icon, center - 10.0, middle - 10.0, 20.0, color);
    }

    fn draw_volume(&mut self, fonts: &mut Fonts, look: &Look) {
        let Some(Volume { percent, muted }) = self.state.volume else {
            return;
        };
        let middle = SOUND + SLIDER / 2.0;
        let painter = &mut self.painter;
        if self.current == Some(Control::Mute) {
            painter.rounded(PADDING + 4.0, middle - 18.0, 36.0, 36.0, 8.0, look.line);
        }
        let color = if muted { look.muted } else { TEXT };
        painter.icon(Icon::Volume, PADDING + 13.0, middle - 9.0, 18.0, color);
        let (x, width) = (PADDING + 52.0, INNER - 112.0);
        let used = width * f32::from(percent) / 100.0;
        painter.rounded(x, middle - 3.0, width, 6.0, 3.0, look.line);
        if used > 6.0 {
            let color = if muted { look.muted } else { look.accent };
            painter.rounded(x, middle - 3.0, used, 6.0, 3.0, color);
        }
        painter.rounded(x + used - 8.0, middle - 8.0, 16.0, 16.0, 8.0, TEXT);
        if self.current == Some(Control::Track) || self.holding {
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
        let (left, top) = (center - 14.0, middle - 14.0);
        let painter = &mut self.painter;
        let inside = self.month.is_some_and(|m| m.month() == day.month());
        let weekend = day.weekday().num_days_from_monday() > 4;
        let (mut color, mut style) = match (inside, weekend) {
            (false, _) => (look.muted, NORMAL),
            (_, true) => (look.accent, NORMAL),
            _ => (TEXT, NORMAL),
        };
        if day == self.today {
            painter.rounded(left, top, 28.0, 28.0, 14.0, look.accent);
            (color, style) = (look.accent.foreground(), STRONG);
        } else if self.selected == Some(day) {
            painter.rounded(left, top, 28.0, 28.0, 14.0, look.line);
        }
        if self.current == Some(Control::Day(day)) {
            painter.outline(left, top, 28.0, 28.0, 14.0, SOFT);
        }
        let text = day.day().to_string();
        painter.centered(fonts, &text, center, middle, style, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::Network;

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    fn quick(own_computer: bool, volume: bool) -> Quick {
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
        };
        Quick::new(1.0, state, Appearance::default(), date(2026, 12, 27)).unwrap()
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

    #[test]
    fn offers_only_what_is_there() {
        let nested = quick(false, false);
        let has = |quick: &Quick, wanted| quick.controls().iter().any(|c| c.0 == wanted);
        for control in [Control::Network, Control::Track] {
            assert!(!has(&nested, control), "{control:?}");
            assert!(has(&quick(true, true), control), "{control:?}");
        }
        for mut quick in [nested, quick(true, true)] {
            assert_eq!(quick.switches().count(), COLUMNS);
            for open in [false, true] {
                assert_eq!(quick.month.is_some(), open);
                for (control, p) in quick.controls() {
                    let fits = p.x + p.w <= WIDTH - PADDING + 0.1 && p.y + p.h <= height(open);
                    assert!(fits, "{control:?}");
                }
                let look = Look::new(&Appearance::default(), None);
                quick.prepare(&look, None);
                quick.draw(&mut Fonts::default(), &look, &Local::now());
                assert_eq!(quick.picture().height(), height(open) as u32);
                quick.today = date(2026, 12, 27);
                assert_eq!(click(&mut quick, Control::Clock), Some(Action::Resize));
            }
        }
    }

    #[test]
    fn switches_tell_what_they_change() {
        let mut quick = quick(true, true);
        assert_eq!(click(&mut quick, Control::Glass), Some(Action::ApplyLook));
        assert_eq!(quick.appearance.style, Style::Glass);
        assert_eq!(
            click(&mut quick, Control::Snapping),
            Some(Action::ApplyLook)
        );
        assert!(!quick.appearance.snapping);
        assert_eq!(click(&mut quick, Control::Network), Some(Action::SetWifi));
        assert_eq!(quick.state.network.wifi, Some(false));
        assert_eq!(click(&mut quick, Control::Mute), Some(Action::SetMuted));
        let settings = click(&mut quick, Control::Settings);
        assert_eq!(settings, Some(Action::Settings(Page::Look)));
    }

    #[test]
    fn the_volume_follows_the_pointer() {
        let mut quick = quick(true, true);
        assert_eq!(click(&mut quick, Control::Track), Some(Action::Redraw));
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
        for _ in 0..14 {
            quick.key(Key::Tab);
            seen.push(quick.current.unwrap());
        }
        assert_eq!(seen[0], Control::Settings);
        assert_eq!(seen[12], Control::Day(date(2026, 12, 1)));
        assert_eq!(seen[13], Control::Settings);
        assert_eq!(quick.key(Key::Escape), Some(Action::Close));
    }
}
