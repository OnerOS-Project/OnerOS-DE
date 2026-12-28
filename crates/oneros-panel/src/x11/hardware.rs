//! Sound, network, battery, lights and Bluetooth, as the shell knows them: the
//! icons in the panel, the open surfaces, and the card for the keys.

use std::time::Duration;

use oneros_core::adjust::Adjust;
use oneros_draw::Icon;
use oneros_x11::{Area, Result, ignore_input, lock_owner};
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::*;

use super::{Content, Instant, Popup, Shell, is_nested};
use crate::bluetooth::Blue;
use crate::devices::{self, Devices};
use crate::menu::Action;
use crate::osd::{self, Card, volume_icon};
use crate::sound::{self, Kind, Mixer, Sound};
use crate::system::{State, Volume};
use crate::view::Sign;

/// How long the card stays.
const SHOWN: Duration = Duration::from_millis(1500);
const STEP: u8 = 5;

pub(super) struct Hardware {
    pub(super) mixer: Option<Mixer>,
    pub(super) devices: Option<Devices>,
    pub(super) sound: Option<Sound>,
    pub(super) blue: Option<Blue>,
    /// Without what is only shown in a window.
    state: State,
    /// What a session in a window shows where the computer is not ours: the
    /// volume, and the light of the screen and of the keys.
    sample: (Volume, u8, u8),
    card: Option<Window>,
}

impl Default for Hardware {
    fn default() -> Self {
        let volume = Volume {
            percent: 50,
            muted: false,
        };
        Self {
            mixer: None,
            devices: None,
            sound: None,
            blue: None,
            state: State::default(),
            sample: (volume, 80, 40),
            card: None,
        }
    }
}

fn volume(device: &sound::Device) -> Volume {
    Volume {
        percent: device.percent(),
        muted: device.muted,
    }
}

/// The next value for a key, in steps that the light can show.
fn step(value: u8, up: bool, least: u8, finest: u8) -> u8 {
    if finest > STEP {
        let value = if up {
            value.saturating_add(finest)
        } else {
            value.saturating_sub(finest)
        };
        return value.clamp(least, 100);
    }
    let value = if up {
        (value / STEP).saturating_add(1).saturating_mul(STEP)
    } else {
        value.div_ceil(STEP).saturating_sub(1) * STEP
    };
    value.clamp(least, 100)
}

impl Shell {
    /// Network, power and lights belong to the desktop that shows our window.
    pub(super) fn is_guest(&self) -> bool {
        is_nested() || self.session.is_none()
    }

    pub(super) fn listen_to_hardware(&mut self) {
        match sound::listen() {
            Ok(mixer) => self.hardware.mixer = Some(mixer),
            Err(error) => oneros_core::note!("oneros-panel: sound: {error}"),
        }
        match devices::listen(self.is_guest()) {
            Ok(devices) => self.hardware.devices = Some(devices),
            Err(error) => oneros_core::note!("oneros-panel: devices: {error}"),
        }
    }

    /// Someone looks: ask again for what does not tell by itself.
    pub(super) fn look_at_hardware(&self) {
        self.tell_devices(devices::Word::Look);
        self.tell_mixer(sound::Word::Look);
    }

    pub(super) fn tell_devices(&self, word: devices::Word) {
        if let Some(devices) = &self.hardware.devices {
            devices.tell(word);
        }
    }

    pub(super) fn tell_mixer(&self, word: sound::Word) {
        if let Some(mixer) = &self.hardware.mixer {
            mixer.tell(word);
        }
    }

    /// The state to show, with samples in place of what a window cannot reach.
    pub(super) fn computer(&self) -> State {
        let hardware = &self.hardware;
        let mut state = hardware.state.clone();
        let output = hardware.sound.as_ref().and_then(|s| s.used(Kind::Output));
        state.volume = output.map(volume);
        if self.is_guest() {
            state.sample_volume = state.volume.is_none();
            state.sample_light = state.brightness.is_none();
            state.volume = state.volume.or(Some(hardware.sample.0));
            state.brightness = state.brightness.or(Some(hardware.sample.1));
            state.keys = state.keys.or(Some(hardware.sample.2));
        }
        state
    }

    pub(super) fn read_mixer(&mut self) -> Result<()> {
        let Some(mixer) = &self.hardware.mixer else {
            return Ok(());
        };
        let (news, more) = mixer.news();
        if let Some(last) = news.into_iter().last() {
            self.hardware.sound = last;
        }
        if !more {
            (self.hardware.mixer, self.hardware.sound) = (None, None);
        }
        self.hardware_changed()
    }

    pub(super) fn read_devices(&mut self) -> Result<()> {
        let Some(devices) = &self.hardware.devices else {
            return Ok(());
        };
        let (news, more) = devices.news();
        for news in news {
            match news {
                devices::News::State(state) => self.hardware.state = *state,
                devices::News::Blue(blue) => self.hardware.blue = blue,
            }
        }
        if !more {
            self.hardware.devices = None;
        }
        self.hardware_changed()
    }

    /// Show it in every panel and in what is open.
    pub(super) fn hardware_changed(&mut self) -> Result<()> {
        let state = self.computer();
        let signs = signs(&state);
        self.on_all(|shell| {
            let span = shell.view.set_signs(&mut shell.fonts, signs.clone());
            span.map_or(Ok(()), |span| shell.show_panel(span))
        })?;
        if matches!(&self.popup, Some(p) if matches!(p.menu, Content::Quick(_))) {
            let switches = self.switches(&state)?;
            if let Some(Popup {
                menu: Content::Quick(quick),
                ..
            }) = &mut self.popup
            {
                match quick.set_state(state.clone(), switches) {
                    Some(Action::Resize) => self.resize_menu()?,
                    Some(_) => self.show_menu()?,
                    None => {}
                }
            }
        }
        let (sound, blue) = (self.hardware.sound.clone(), self.hardware.blue.clone());
        if let Some((_, view)) = &mut self.preferences
            && view.set_hardware(state, sound, blue)
        {
            self.show_settings()?;
        }
        Ok(())
    }

    /// Change the volume of the output in use, or what stands for it.
    pub(super) fn set_volume(&mut self, wanted: Volume) {
        let Some(sound) = &mut self.hardware.sound else {
            self.hardware.sample.0 = wanted;
            return;
        };
        let Some(index) = sound.used(Kind::Output).map(|output| output.index) else {
            return;
        };
        let mut words = Vec::new();
        if let Some(output) = sound.find(Kind::Output, index) {
            if output.percent() != wanted.percent {
                output.set_percent(wanted.percent);
                words.push(sound::Word::Volume(Kind::Output, index, wanted.percent));
            }
            if output.muted != wanted.muted {
                output.muted = wanted.muted;
                words.push(sound::Word::Muted(Kind::Output, index, wanted.muted));
            }
        }
        words.into_iter().for_each(|word| self.tell_mixer(word));
    }

    pub(super) fn set_light(&mut self, percent: u8) {
        if self.is_guest() {
            self.hardware.sample.1 = percent;
        } else {
            self.hardware.state.brightness = Some(percent);
            self.tell_devices(devices::Word::Light(percent));
        }
    }

    fn set_keys(&mut self, percent: u8) {
        if self.is_guest() {
            self.hardware.sample.2 = percent;
        } else {
            self.hardware.state.keys = Some(percent);
            self.tell_devices(devices::Word::Keys(percent));
        }
    }

    /// Do what a key says, and show it.
    pub(super) fn adjust(&mut self, adjust: Adjust) -> Result<()> {
        let state = self.computer();
        let card = match adjust {
            Adjust::Louder | Adjust::Quieter | Adjust::Mute => {
                self.adjust_volume(adjust, state.volume)
            }
            Adjust::MuteMicrophone => self.adjust_microphone(),
            Adjust::Brighter | Adjust::Darker => {
                let light = state.brightness.map(|light| {
                    let light = step(light, adjust == Adjust::Brighter, 1, state.steps.0);
                    self.set_light(light);
                    light
                });
                light_card(Icon::Sun, "Jasność ekranu", light)
            }
            Adjust::KeysBrighter | Adjust::KeysDarker | Adjust::KeysToggle => {
                let light = state.keys.map(|light| {
                    let light = match (adjust, light) {
                        (Adjust::KeysToggle, 0) => 100,
                        (Adjust::KeysToggle, _) => 0,
                        _ => step(light, adjust == Adjust::KeysBrighter, 0, state.steps.1),
                    };
                    self.set_keys(light);
                    light
                });
                light_card(Icon::Keyboard, "Podświetlenie klawiszy", light)
            }
        };
        self.hardware_changed()?;
        // The action center shows it already. A locked screen shows nothing.
        let open = matches!(&self.popup, Some(p) if matches!(p.menu, Content::Quick(_)));
        if open || lock_owner(&self.conn, None)? {
            return Ok(());
        }
        self.show_card(card)
    }

    fn adjust_volume(&mut self, adjust: Adjust, now: Option<Volume>) -> Card {
        let name = "Głośność";
        if self.hardware.sound.is_none() {
            // It may have started since.
            self.tell_mixer(sound::Word::Look);
        }
        let Some(mut volume) = now else {
            return missing(Icon::VolumeOff, name);
        };
        match adjust {
            Adjust::Mute => volume.muted = !volume.muted,
            Adjust::Louder => {
                // What another program made louder than that stays.
                volume.percent = volume.percent.max(step(volume.percent, true, 0, STEP));
                volume.muted = false;
            }
            _ => volume.percent = step(volume.percent, false, 0, STEP),
        }
        self.set_volume(volume);
        Card {
            icon: volume_icon(volume.percent, volume.muted),
            name,
            value: Some(volume.percent),
            word: volume.muted.then_some("Wyciszono"),
        }
    }

    fn adjust_microphone(&mut self) -> Card {
        let used = self.hardware.sound.as_mut().and_then(|sound| {
            let index = sound.used(Kind::Input)?.index;
            let input = sound.find(Kind::Input, index)?;
            input.muted = !input.muted;
            Some((index, input.muted, input.percent()))
        });
        let Some((index, muted, percent)) = used else {
            return missing(Icon::MicrophoneOff, "Mikrofon");
        };
        self.tell_mixer(sound::Word::Muted(Kind::Input, index, muted));
        Card {
            icon: if muted {
                Icon::MicrophoneOff
            } else {
                Icon::Microphone
            },
            name: "Mikrofon",
            value: Some(percent),
            word: muted.then_some("Wyciszono"),
        }
    }

    /// In the middle of the monitor with the pointer.
    fn show_card(&mut self, card: Card) -> Result<()> {
        let pointer = self.conn.query_pointer(self.root)?.reply()?;
        let (x, y) = (i32::from(pointer.root_x), i32::from(pointer.root_y));
        let has = |m: &&Area| {
            (0..m.width as i32).contains(&(x - m.x)) && (0..m.height as i32).contains(&(y - m.y))
        };
        let on = self.monitors.iter().find(has).unwrap_or(&self.stage);
        let (width, height) = (self.pixels(osd::SIZE.0), self.pixels(osd::SIZE.1));
        let area = Area {
            x: on.x + (on.width as i32 - width as i32) / 2,
            y: on.y + (on.height as i32 - height as i32) / 2,
            width,
            height,
        };
        let backdrop = self.below(area)?;
        let picture = card.draw(&mut self.fonts, &self.look, self.scale, backdrop.as_ref());
        let Some(picture) = picture else {
            return Ok(());
        };
        if let Some(window) = self.hardware.card {
            self.keep_picture(window, &picture)?;
            self.place(window, area)?;
            self.round(window, area, osd::RADIUS)?;
            let front = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
            self.conn.configure_window(window, &front)?;
            self.conn.clear_area(false, window, 0, 0, 0, 0)?;
        } else {
            let events = EventMask::NO_EVENT;
            let window = self.show_window(events, area, &picture, osd::RADIUS)?;
            // Clicks go to what lies below.
            ignore_input(&self.conn, window)?;
            self.hardware.card = Some(window);
        }
        self.deadlines.card = Some(Instant::now() + SHOWN);
        self.conn.flush()?;
        Ok(())
    }

    pub(super) fn hide_card(&mut self) -> Result<()> {
        if let Some(window) = self.hardware.card.take() {
            self.conn.destroy_window(window)?;
        }
        Ok(())
    }
}

fn missing(icon: Icon, name: &'static str) -> Card {
    Card {
        icon,
        name,
        value: None,
        word: Some("Niedostępne"),
    }
}

fn light_card(icon: Icon, name: &'static str, value: Option<u8>) -> Card {
    match value {
        Some(value) => Card {
            icon,
            name,
            value: Some(value),
            word: None,
        },
        None => missing(icon, name),
    }
}

/// The icons beside the clock.
fn signs(state: &State) -> Vec<Sign> {
    let network = match state.network {
        network if !network.connected => Icon::NetworkOff,
        network if network.wireless => Icon::Network,
        _ => Icon::Wired,
    };
    let volume = state.volume.map(|v| volume_icon(v.percent, v.muted));
    let battery = state.battery.map(|percent| Sign {
        icon: if state.charging {
            Icon::BatteryCharging
        } else {
            Icon::BatteryEmpty
        },
        level: (!state.charging).then_some(percent),
    });
    let plain = |icon| Sign { icon, level: None };
    let first = [Some(plain(network)), volume.map(plain), battery];
    first.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::Network;

    #[test]
    fn keys_go_in_steps() {
        assert_eq!(
            [50, 52, 98, 100].map(|v| step(v, true, 0, 1)),
            [55, 55, 100, 100]
        );
        assert_eq!([50, 52, 3, 0].map(|v| step(v, false, 0, 1)), [45, 50, 0, 0]);
        assert_eq!(step(5, false, 1, 1), 1, "the screen stays on");
        // A light with three levels.
        assert_eq!([0, 50, 100].map(|v| step(v, true, 0, 50)), [50, 100, 100]);
        assert_eq!([0, 50, 100].map(|v| step(v, false, 0, 50)), [0, 0, 50]);
    }

    #[test]
    fn icons_tell_the_state() {
        let icons = |state: &State| signs(state).iter().map(|s| s.icon).collect::<Vec<_>>();
        let mut state = State::default();
        assert_eq!(icons(&state), [Icon::NetworkOff]);
        state.network = Network {
            connected: true,
            ..Network::default()
        };
        state.volume = Some(Volume {
            percent: 80,
            muted: true,
        });
        state.battery = Some(12);
        assert_eq!(
            icons(&state),
            [Icon::Wired, Icon::VolumeOff, Icon::BatteryEmpty]
        );
        assert_eq!(signs(&state)[2].level, Some(12));
        state.charging = true;
        assert_eq!(signs(&state)[2].level, None);
    }
}
