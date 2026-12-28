//! Quick actions: a small first version of the action center.

use chrono::{Datelike as _, Local};
use oneros_core::appearance::{Appearance, Style};
use oneros_draw::{Fonts, Icon, NORMAL, Painter, Pixmap, STRONG, TextStyle};
use oneros_x11::Backdrop;

use crate::look::{Look, SOFT, TEXT};
use crate::menu::{Action, Key};
use crate::system::{Power, State, Volume};

const WIDTH: f32 = 352.0;
const PADDING: f32 = 14.0;
pub const RADIUS: f32 = 14.0;
const HEADER: f32 = 66.0;
const TILE: (f32, f32) = (158.0, 52.0);
const GAP: f32 = 8.0;
const SLIDER: f32 = 44.0;
const LINE: f32 = 26.0;
const BUTTON: f32 = 36.0;
const SMALL: TextStyle = TextStyle::normal(11.0);
const STEP: u8 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    Network,
    Glass,
    Screenshot,
    Personalize,
    Mute,
    Track,
    Power(Power),
    LogOut,
}

#[derive(Clone, Copy, Debug)]
struct Place {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

pub struct Quick {
    painter: Painter,
    scale: f32,
    height: f32,
    pub state: State,
    pub appearance: Appearance,
    can_log_out: bool,
    current: Option<Control>,
    /// Pressed once; the next press does it.
    asking: Option<Control>,
    holding: bool,
}

impl Quick {
    pub fn new(
        scale: f32,
        state: State,
        appearance: Appearance,
        can_log_out: bool,
    ) -> Option<Self> {
        let rows = |yes: bool, height: f32| if yes { height } else { 0.0 };
        let height = HEADER
            + 2.0 * (TILE.1 + GAP)
            + if state.volume.is_some() { SLIDER } else { LINE }
            + rows(state.battery.is_some(), LINE)
            + rows(can_log_out || state.own_computer, BUTTON + GAP)
            + PADDING;
        let size = |v: f32| (v * scale).round() as u32;
        Some(Self {
            painter: Painter::new(scale, (size(WIDTH), size(height)))?,
            scale,
            height,
            state,
            appearance,
            can_log_out,
            current: None,
            asking: None,
            holding: false,
        })
    }

    pub fn picture(&self) -> &Pixmap {
        self.painter.pixmap()
    }

    /// Top of the slider, or of the line that says why there is none.
    fn sound(&self) -> f32 {
        HEADER + 2.0 * (TILE.1 + GAP)
    }

    fn controls(&self) -> Vec<(Control, Place)> {
        let place = |x, y, w, h| Place { x, y, w, h };
        let tiles = [
            Control::Network,
            Control::Glass,
            Control::Screenshot,
            Control::Personalize,
        ];
        let mut list: Vec<_> = (0..)
            .zip(tiles)
            .map(|(index, control)| {
                let x = PADDING + (index % 2) as f32 * (TILE.0 + GAP);
                let y = HEADER + (index / 2) as f32 * (TILE.1 + GAP);
                (control, place(x, y, TILE.0, TILE.1))
            })
            // Without a radio there is nothing to switch.
            .filter(|(c, _)| *c != Control::Network || self.state.network.wifi.is_some())
            .collect();
        if self.state.volume.is_some() {
            let y = self.sound();
            list.push((Control::Mute, place(PADDING, y + 4.0, 36.0, 36.0)));
            list.push((Control::Track, place(PADDING + 48.0, y + 4.0, 224.0, 36.0)));
        }
        let mut buttons = Vec::new();
        if self.state.own_computer {
            let all = [Power::Suspend, Power::Restart, Power::Off];
            buttons.extend(all.map(Control::Power));
        }
        if self.can_log_out {
            buttons.push(Control::LogOut);
        }
        let count = buttons.len() as f32;
        let width = (WIDTH - 2.0 * PADDING - (count - 1.0) * GAP) / count;
        let y = self.height - PADDING - BUTTON;
        for (index, control) in buttons.into_iter().enumerate() {
            let x = PADDING + index as f32 * (width + GAP);
            list.push((control, place(x, y, width, BUTTON)));
        }
        list
    }

    fn at(&self, x: i16, y: i16) -> Option<(Control, Place)> {
        let (x, y) = (f32::from(x) / self.scale, f32::from(y) / self.scale);
        self.controls()
            .into_iter()
            .find(|(_, p)| (p.x..p.x + p.w).contains(&x) && (p.y..p.y + p.h).contains(&y))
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
        let asked = self.asking.take() == Some(control);
        match control {
            Control::Network => {
                let wifi = self.state.network.wifi.as_mut()?;
                *wifi = !*wifi;
                Some(Action::SetWifi)
            }
            Control::Glass => {
                self.appearance.style = match self.appearance.style {
                    Style::Glass => Style::Opaque,
                    Style::Opaque => Style::Glass,
                };
                Some(Action::ApplyLook)
            }
            Control::Screenshot => Some(Action::Screenshot),
            Control::Personalize => Some(Action::Personalize),
            Control::Mute => {
                let volume = self.state.volume.as_mut()?;
                volume.muted = !volume.muted;
                Some(Action::SetMuted)
            }
            Control::Track => None,
            Control::Power(Power::Suspend) => Some(Action::Power(Power::Suspend)),
            Control::Power(power) if asked => Some(Action::Power(power)),
            Control::LogOut if asked => Some(Action::LogOut),
            // These end programs, so they ask first.
            Control::Power(_) | Control::LogOut => {
                self.asking = Some(control);
                Some(Action::Redraw)
            }
        }
    }

    pub fn scroll(&mut self, up: bool) -> Option<Action> {
        let volume = self.state.volume.as_mut()?;
        volume.percent = if up {
            (volume.percent + STEP).min(100)
        } else {
            volume.percent.saturating_sub(STEP)
        };
        Some(Action::SetVolume)
    }

    pub fn key(&mut self, key: Key) -> Option<Action> {
        let list = self.controls();
        let at = list.iter().position(|(c, _)| Some(*c) == self.current);
        let last = list.len() - 1;
        let next = match (key, at) {
            (Key::Escape, _) if self.asking.take().is_some() => return Some(Action::Redraw),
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
        let size = (WIDTH, self.height);
        look.floating(&mut self.painter, size, RADIUS, look.sheet, backdrop);
        self.painter.keep_as_base();
    }

    pub fn draw(&mut self, fonts: &mut Fonts, look: &Look) {
        self.painter.clear(0.0, 0.0, WIDTH, self.height);
        let now = Local::now();
        let time = now.format("%H:%M").to_string();
        let date = format!("{}.{:02}.{}", now.day(), now.month(), now.year());
        let big = TextStyle::strong(26.0);
        self.painter
            .text(fonts, &time, PADDING + 2.0, 34.0, big, TEXT);
        self.painter
            .text(fonts, &date, PADDING + 92.0, 36.0, NORMAL, look.muted);
        if self.state.network.wifi.is_none() {
            let place = Place {
                x: PADDING,
                y: HEADER,
                w: TILE.0,
                h: TILE.1,
            };
            self.draw_tile(fonts, look, Control::Network, place);
        }
        for (control, place) in self.controls() {
            match control {
                Control::Mute => self.draw_volume(fonts, look),
                Control::Track => {}
                Control::Power(_) | Control::LogOut => {
                    self.draw_button(fonts, look, control, place);
                }
                _ => self.draw_tile(fonts, look, control, place),
            }
        }
        let mut middle = self.sound() + LINE / 2.0;
        if self.state.volume.is_some() {
            middle += SLIDER;
        } else {
            let text = "Dźwięk jest tu niedostępny";
            self.painter
                .text(fonts, text, PADDING + 2.0, middle, SMALL, look.muted);
            middle += LINE;
        }
        if let Some(percent) = self.state.battery {
            self.painter
                .icon(Icon::Battery, PADDING + 2.0, middle - 8.0, 16.0, SOFT);
            let text = format!("Bateria {percent}%");
            self.painter
                .text(fonts, &text, PADDING + 26.0, middle, NORMAL, TEXT);
        }
    }

    fn draw_tile(&mut self, fonts: &mut Fonts, look: &Look, control: Control, place: Place) {
        let network = self.state.network;
        let connected = if network.connected {
            "Połączono"
        } else {
            "Brak połączenia"
        };
        let (icon, label, detail, on) = match control {
            Control::Network => match network.wifi {
                Some(on) => (
                    Icon::Network,
                    "Wi-Fi",
                    if on { connected } else { "Wyłączone" },
                    on,
                ),
                None => (Icon::Network, "Sieć", connected, network.connected),
            },
            Control::Glass => {
                let on = self.appearance.style == Style::Glass;
                (
                    Icon::Window,
                    "Glass",
                    if on { "Włączone" } else { "Wyłączone" },
                    on,
                )
            }
            Control::Screenshot => (Icon::Picture, "Zrzut ekranu", "Do folderu obrazów", false),
            _ => (Icon::Palette, "Personalizacja", "Kolory i tapeta", false),
        };
        let Place { x, y, w, h } = place;
        let middle = y + h / 2.0;
        // The accent marks a switch that is on. Without a radio the network is
        // no switch.
        let filled = on && (control != Control::Network || network.wifi.is_some());
        let (back, text, soft) = if filled {
            let dark = look.accent.foreground();
            (look.accent.into(), dark, dark)
        } else {
            (look.field, TEXT, look.muted)
        };
        let painter = &mut self.painter;
        painter.rounded(x, y, w, h, 10.0, back);
        let border = if self.current == Some(control) {
            TEXT.into()
        } else {
            look.line
        };
        painter.outline(x, y, w, h, 10.0, border);
        painter.icon(icon, x + 12.0, middle - 9.0, 18.0, text);
        let room = w - 48.0;
        painter.text_within(fonts, label, x + 40.0, middle - 8.0, STRONG, text, room);
        painter.text_within(fonts, detail, x + 40.0, middle + 9.0, SMALL, soft, room);
    }

    fn draw_volume(&mut self, fonts: &mut Fonts, look: &Look) {
        let Some(Volume { percent, muted }) = self.state.volume else {
            return;
        };
        let middle = self.sound() + SLIDER / 2.0;
        let painter = &mut self.painter;
        let mute = self.current == Some(Control::Mute);
        if muted || mute {
            let color = if mute { look.highlight } else { look.field };
            painter.rounded(PADDING, middle - 18.0, 36.0, 36.0, 8.0, color);
        }
        let color = if muted { look.muted } else { TEXT };
        painter.icon(Icon::Volume, PADDING + 9.0, middle - 9.0, 18.0, color);
        let (x, width) = (PADDING + 48.0, 224.0);
        let used = width * f32::from(percent) / 100.0;
        painter.rounded(x, middle - 3.0, width, 6.0, 3.0, look.line);
        if used > 6.0 {
            let color = if muted { look.muted } else { look.accent };
            painter.rounded(x, middle - 3.0, used, 6.0, 3.0, color);
        }
        painter.rounded(x + used - 8.0, middle - 8.0, 16.0, 16.0, 8.0, TEXT);
        if self.current == Some(Control::Track) || self.holding {
            painter.outline(
                x + used - 11.0,
                middle - 11.0,
                22.0,
                22.0,
                11.0,
                look.accent,
            );
        }
        let text = if muted {
            "Cisza".to_owned()
        } else {
            format!("{percent}%")
        };
        painter.centered(fonts, &text, WIDTH - PADDING - 20.0, middle, NORMAL, TEXT);
    }

    fn draw_button(&mut self, fonts: &mut Fonts, look: &Look, control: Control, place: Place) {
        let asking = self.asking == Some(control);
        let label = match control {
            _ if asking => "Na pewno?",
            Control::Power(Power::Suspend) => "Uśpij",
            Control::Power(Power::Restart) => "Restart",
            Control::Power(Power::Off) => "Wyłącz",
            _ => "Wyloguj",
        };
        let (back, text) = if asking {
            (look.accent.into(), look.accent.foreground())
        } else {
            (look.field, TEXT)
        };
        let Place { x, y, w, h } = place;
        let painter = &mut self.painter;
        painter.rounded(x, y, w, h, 8.0, back);
        let border = if self.current == Some(control) {
            TEXT.into()
        } else {
            look.line
        };
        painter.outline(x, y, w, h, 8.0, border);
        painter.centered(fonts, label, x + w / 2.0, y + h / 2.0, NORMAL, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::Network;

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
            own_computer,
        };
        Quick::new(1.0, state, Appearance::default(), true).unwrap()
    }

    fn center(quick: &Quick, wanted: Control) -> (i16, i16) {
        let (_, p) = quick
            .controls()
            .into_iter()
            .find(|c| c.0 == wanted)
            .unwrap();
        ((p.x + p.w / 2.0) as i16, (p.y + p.h / 2.0) as i16)
    }

    #[test]
    fn offers_only_what_is_there() {
        let nested = quick(false, false);
        let has = |quick: &Quick, wanted| quick.controls().iter().any(|c| c.0 == wanted);
        for control in [Control::Network, Control::Track, Control::Power(Power::Off)] {
            assert!(!has(&nested, control), "{control:?}");
            assert!(has(&quick(true, true), control), "{control:?}");
        }
        assert!(has(&nested, Control::LogOut) && has(&nested, Control::Glass));
        for mut quick in [nested, quick(true, true)] {
            for (_, p) in quick.controls() {
                assert!(p.x + p.w <= WIDTH - PADDING + 0.1 && p.y + p.h <= quick.height);
            }
            let look = Look::new(&Appearance::default(), None);
            quick.prepare(&look, None);
            quick.draw(&mut Fonts::default(), &look);
        }
    }

    #[test]
    fn ending_programs_needs_a_second_click() {
        let mut quick = quick(true, true);
        let off = center(&quick, Control::Power(Power::Off));
        assert_eq!(quick.click(off.0, off.1), Some(Action::Redraw));
        // Something else in between takes it back.
        let glass = center(&quick, Control::Glass);
        assert_eq!(quick.click(glass.0, glass.1), Some(Action::ApplyLook));
        assert_eq!(quick.click(off.0, off.1), Some(Action::Redraw));
        assert_eq!(quick.click(off.0, off.1), Some(Action::Power(Power::Off)));
    }

    #[test]
    fn the_volume_follows_the_pointer() {
        let mut quick = quick(true, true);
        let (x, y) = center(&quick, Control::Track);
        assert_eq!(quick.click(x, y), Some(Action::Redraw));
        assert_eq!(quick.state.volume.unwrap().percent, 50);
        assert!(quick.point(2000, -50) && quick.is_held());
        assert_eq!(quick.release(), Some(Action::SetVolume));
        assert_eq!(quick.state.volume.unwrap().percent, 100);
        assert_eq!(quick.release(), None);
        quick.scroll(false);
        assert_eq!(quick.state.volume.unwrap().percent, 95);
    }
}
