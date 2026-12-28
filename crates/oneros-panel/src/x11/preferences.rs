//! The window with the settings. Unlike the other surfaces it is managed by the
//! window manager.

use oneros_core::appearance::Style;
use oneros_draw::Pixmap;
use oneros_x11::{Area, Result, upload};
use x11rb::properties::WmSizeHints;
use x11rb::protocol::xproto::*;
use x11rb::wrapper::ConnectionExt as _;

use super::{Instant, Shell, devices, whole, window};
use crate::apps::SETTINGS;
use crate::dock;
use crate::menu::Action;
use crate::preferences::{self, Page, Preferences};
use crate::sound::Word;
use crate::system::Toggle;
use crate::usage::{self, Usage};

/// How long a window rests until its glass is made anew.
const REST: std::time::Duration = std::time::Duration::from_millis(120);

/// Height of the largest title bar.
const TITLE: f32 = 34.0;

impl Shell {
    pub(super) fn is_settings(&self, window: Window) -> bool {
        self.preferences.as_ref().is_some_and(|p| p.0 == window)
    }

    /// The size for a new window, as far as it fits between panel and dock.
    pub(super) fn window_size(&self, wanted: (f32, f32)) -> (u32, u32) {
        let gaps = 2 * self.pixels(dock::GAP) + self.pixels(TITLE);
        let height =
            ((self.dock_area.y - self.stage.y) as u32).saturating_sub(self.view.size().1 + gaps);
        let width = self.stage.width.saturating_sub(2 * self.pixels(dock::GAP));
        (
            self.pixels(wanted.0).min(width).max(1),
            self.pixels(wanted.1).min(height).max(1),
        )
    }

    /// Open a window that the window manager treats like those of applications.
    pub(super) fn open_window(
        &self,
        class: &str,
        title: &str,
        area: Area,
        least: (f32, f32),
    ) -> Result<Window> {
        let events = EventMask::EXPOSURE
            | EventMask::BUTTON_PRESS
            | EventMask::BUTTON_RELEASE
            | EventMask::POINTER_MOTION
            | EventMask::LEAVE_WINDOW
            | EventMask::KEY_PRESS
            | EventMask::STRUCTURE_NOTIFY
            | EventMask::PROPERTY_CHANGE;
        let conn = &self.conn;
        let window = window(conn, self.root, events, false)?;
        self.place(window, area)?;
        let class = format!("{class}\0{class}\0");
        let (replace, string) = (PropMode::REPLACE, AtomEnum::STRING);
        conn.change_property8(
            replace,
            window,
            AtomEnum::WM_CLASS,
            string,
            class.as_bytes(),
        )?;
        let (name, utf8) = (self.atoms._NET_WM_NAME, self.atoms.UTF8_STRING);
        for (property, kind) in [(name, utf8), (AtomEnum::WM_NAME.into(), string.into())] {
            conn.change_property8(replace, window, property, kind, title.as_bytes())?;
        }
        let (protocols, close) = (self.atoms.WM_PROTOCOLS, self.atoms.WM_DELETE_WINDOW);
        conn.change_property32(replace, window, protocols, AtomEnum::ATOM, &[close])?;
        let least = (
            self.pixels(least.0).min(area.width),
            self.pixels(least.1).min(area.height),
        );
        WmSizeHints {
            min_size: Some((least.0 as i32, least.1 as i32)),
            ..WmSizeHints::new()
        }
        .set_normal_hints(conn, window)?;
        conn.map_window(window)?;
        Ok(window)
    }

    /// Show a page, in the window that is open or in a new one.
    pub(super) fn open_settings(&mut self, page: Page) -> Result<()> {
        self.close_menu()?;
        if let Some((window, view)) = &mut self.preferences {
            view.show(page);
            let window = *window;
            self.show_settings()?;
            return self.bring(window, x11rb::CURRENT_TIME);
        }
        let size = self.window_size(preferences::SIZE);
        self.look_at_hardware();
        let state = self.computer();
        let look = self.appearance.clone();
        let Some(mut view) = Preferences::new(self.scale, size, page, look, state) else {
            return Ok(());
        };
        let hardware = &self.hardware;
        let (sound, blue) = (hardware.sound.clone(), hardware.blue.clone());
        view.set_hardware(view.state.clone(), sound, blue);
        self.connect_screens(page, &mut view)?;
        view.draw(&mut self.fonts);

        let area = whole(view.picture());
        let window = self.open_window(SETTINGS, "Ustawienia", area, preferences::LEAST)?;
        self.preferences = Some((window, view));
        self.read_filling()?;
        if self
            .preferences
            .as_ref()
            .is_some_and(|p| p.1.filling.is_some())
        {
            self.show_settings()?;
        }
        self.deadlines.usage = Some(Instant::now());
        Ok(())
    }

    /// Ask whether the window of a nested session fills the screen around it.
    /// Only `oneros-nested` tells that.
    pub(super) fn read_filling(&mut self) -> Result<()> {
        let value = oneros_x11::read32(&self.conn, self.root, self.atoms._ONEROS_HOST)?;
        if let Some((_, view)) = &mut self.preferences {
            view.filling = value.first().map(|value| *value == 1);
        }
        Ok(())
    }

    pub(super) fn close_settings(&mut self) -> Result<()> {
        if let Some((window, _)) = self.preferences.take() {
            self.conn.destroy_window(window)?;
        }
        Ok(())
    }

    /// The blurred wallpaper under one of our windows, and the least opacity of
    /// glass on it. `None` if there is no glass.
    pub(super) fn under(&self, window: Window, picture: &Pixmap) -> Result<Option<(f64, Pixmap)>> {
        let glass = self.appearance.style == Style::Glass;
        let Some(wallpaper) = self.wallpaper.filter(|_| glass) else {
            return Ok(None);
        };
        let at = self.conn.translate_coordinates(window, self.root, 0, 0)?;
        let at = at.reply()?;
        let area = Area {
            x: at.dst_x.into(),
            y: at.dst_y.into(),
            ..whole(picture)
        };
        let below = wallpaper.blurred(&self.conn, self.screen, area)?;
        let least = f64::from(wallpaper.least_opacity) / 100.0;
        Ok(below.map(|below| (least, below)))
    }

    /// One of our windows may have moved: look once it rests.
    pub(super) fn window_moved(&mut self) {
        if self.appearance.style == Style::Glass {
            self.deadlines.ground = Some(Instant::now() + REST);
        }
    }

    pub(super) fn ground_settings(&mut self) -> Result<()> {
        if let Some((window, view)) = &self.preferences {
            let below = self.under(*window, view.picture())?;
            if let Some((_, view)) = &mut self.preferences {
                view.restyle(below.as_ref().map(|b| b.0), below.as_ref().map(|b| &b.1));
            }
        }
        Ok(())
    }

    /// Draw our windows on what lies below them now.
    pub(super) fn show_ground(&mut self) -> Result<()> {
        self.ground_settings()?;
        self.ground_calendar()?;
        if self.calendar.is_some() {
            self.show_calendar()?;
        }
        self.show_settings()
    }

    pub(super) fn show_settings(&mut self) -> Result<()> {
        if let Some((window, view)) = &mut self.preferences {
            view.draw(&mut self.fonts);
            let picture = view.picture();
            upload(&self.conn, *window, self.gc, picture, whole(picture))?;
            if view.shows_usage() {
                self.deadlines.usage.get_or_insert(Instant::now());
            } else {
                view.usage = None;
            }
            if view.is_turning() {
                self.deadlines.turn.get_or_insert(Instant::now());
            }
        }
        Ok(())
    }

    /// Look what the desktop takes, as long as the settings show it.
    pub(super) fn measure(&mut self) -> Result<()> {
        let Some((window, view)) = &mut self.preferences else {
            return Ok(());
        };
        if !view.shows_usage() {
            return Ok(());
        }
        let hidden = |task: &super::Task| task.window == *window && task.hidden;
        let seen = !self.tasks.iter().any(hidden);
        if seen {
            let session = self.session.unwrap_or(nix::unistd::getpid());
            view.usage = Some(Usage::read(session.as_raw(), view.usage.as_ref()));
        }
        self.deadlines.usage = Some(Instant::now() + usage::EVERY);
        if seen { self.show_settings() } else { Ok(()) }
    }

    /// Something happened to the settings. `act` tells what the user wants.
    pub(super) fn in_settings(
        &mut self,
        act: impl FnOnce(&mut Preferences) -> Option<Action>,
    ) -> Result<()> {
        let Some((_, view)) = &mut self.preferences else {
            return Ok(());
        };
        let Some(action) = act(view) else {
            return Ok(());
        };
        match action {
            Action::ApplyLook => {
                let look = view.appearance.clone();
                // Draws the settings again too.
                return self.apply_look(look);
            }
            Action::TrySaver => {
                return match oneros_core::lock::saver_command() {
                    Ok(words) => self.launch(words),
                    Err(problem) => self.notify("Nie ma wygaszacza".to_owned(), problem, None),
                };
            }
            Action::SetFilling => {
                let data = [u32::from(view.filling == Some(true)), 0, 0, 0, 0];
                let kind = self.atoms._ONEROS_HOST;
                let message = ClientMessageEvent::new(32, self.root, kind, data);
                let mask = EventMask::STRUCTURE_NOTIFY;
                self.conn.send_event(false, self.root, mask, message)?;
            }
            Action::ArrangeScreens => return self.arrange_screens(),
            Action::KeepScreens => return self.keep_screens(),
            Action::RestoreScreens => return self.bring_back_screens(),
            Action::StoreProfiles => self.store_profiles(),
            Action::SetWifi | Action::SetBluetooth => {
                let (toggle, on) = if action == Action::SetWifi {
                    (Toggle::Wifi, view.state.network.wifi)
                } else {
                    (Toggle::Bluetooth, view.state.bluetooth)
                };
                self.tell_devices(devices::Word::Switch(toggle, on == Some(true)));
            }
            Action::Blue(order) => self.tell_devices(devices::Word::Blue(order)),
            Action::Sound(word) => {
                // The panel shows it at once.
                let changed = self.hardware.sound.as_mut();
                match (word, changed) {
                    (Word::Volume(kind, index, percent), Some(sound)) => {
                        if let Some(device) = sound.find(kind, index) {
                            device.set_percent(percent);
                        }
                    }
                    (Word::Muted(kind, index, muted), Some(sound)) => {
                        if let Some(device) = sound.find(kind, index) {
                            device.muted = muted;
                        }
                    }
                    (Word::Use(kind, index), Some(sound)) => sound.choose(kind, index),
                    _ => {}
                }
                self.tell_mixer(word);
                self.hardware_changed()?;
            }
            _ => {}
        }
        self.show_settings()
    }

    pub(super) fn expose_settings(&self, area: Area) -> Result<()> {
        match &self.preferences {
            Some((window, view)) => upload(&self.conn, *window, self.gc, view.picture(), area),
            None => Ok(()),
        }
    }
}
