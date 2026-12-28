//! The switcher and the overview of windows.

use std::time::Instant;

use oneros_x11::{Area, Result, read32, upload};
use x11rb::protocol::xproto::*;

use super::{Content, FROM_PAGER, Popup, Shell, whole};
use crate::dock;
use crate::offer::Offer;
use crate::overview::Overview;
use crate::switcher::{self, Switcher};
use crate::windows::Shown;

/// A quick Alt+Tab ends before anything has to be drawn.
const PATIENCE: std::time::Duration = std::time::Duration::from_millis(120);

impl Shell {
    /// What is known about these windows. Those that are gone are left out.
    fn shown(&mut self, windows: &[Window]) -> Result<Vec<Shown>> {
        let wanted = |task: &&dock::Task| windows.contains(&task.window);
        let tasks: Vec<_> = self.tasks.iter().filter(wanted).cloned().collect();
        self.take_pictures(&tasks)?;
        let items = dock::items(&self.apps.list, &[], &self.tasks);
        let mut shown = Vec::new();
        for window in windows {
            let is_it = |task: &dock::Task| task.window == *window;
            let Some(task) = self.tasks.iter().find(|task| is_it(task)) else {
                continue;
            };
            let Some(item) = items.iter().find(|item| item.tasks.iter().any(is_it)) else {
                continue;
            };
            let name = match item.app {
                Some(app) => self.apps.list[app].entry.name.clone(),
                None => task.class.clone(),
            };
            let beside = |other: &&dock::Task| other.workspace == task.workspace;
            shown.push(Shown {
                window: *window,
                title: self.title(*window)?,
                application: name,
                face: item.face.clone(),
                workspace: task.workspace,
                count: item.tasks.iter().filter(beside).count(),
                place: self.place_of(*window)?,
                picture: self.pictures.get(window).cloned(),
            });
        }
        Ok(shown)
    }

    /// Where a window is, as shares of its monitor. Hidden ones have a place too.
    fn place_of(&self, window: Window) -> Result<[f32; 4]> {
        let geometry = self.conn.get_geometry(window)?;
        let at = self.conn.translate_coordinates(window, self.root, 0, 0)?;
        let (Ok(geometry), Ok(at)) = (geometry.reply(), at.reply()) else {
            return Ok([0.0; 4]);
        };
        let middle = (
            i32::from(at.dst_x) + i32::from(geometry.width) / 2,
            i32::from(at.dst_y) + i32::from(geometry.height) / 2,
        );
        let has = |m: &&Area| {
            let (x, y) = (middle.0 - m.x, middle.1 - m.y);
            (0..m.width as i32).contains(&x) && (0..m.height as i32).contains(&y)
        };
        let monitor = self.monitors.iter().find(has).unwrap_or(&self.stage);
        let (width, height) = (monitor.width as f32, monitor.height as f32);
        Ok([
            (f32::from(at.dst_x) - monitor.x as f32) / width,
            (f32::from(at.dst_y) - monitor.y as f32) / height,
            f32::from(geometry.width) / width,
            f32::from(geometry.height) / height,
        ])
    }

    /// The window manager began, changed or ended a switch.
    pub(super) fn read_switcher(&mut self) -> Result<()> {
        let values = read32(&self.conn, self.root, self.atoms._ONEROS_SWITCHER)?;
        let [of_one, index, windows @ ..] = &values[..] else {
            self.deadlines.switcher = None;
            if let Some((window, _)) = self.switcher.take() {
                self.conn.destroy_window(window)?;
            }
            return Ok(());
        };
        let (of_one, index) = (*of_one != 0, *index as usize);
        match &mut self.switcher {
            Some((window, view)) if view.has(of_one, windows) => {
                view.select(index);
                view.draw(&mut self.fonts, &self.look);
                let picture = view.picture();
                upload(&self.conn, *window, self.gc, picture, whole(picture))
            }
            Some(_) => self.show_switcher(),
            None => {
                let soon = Instant::now() + PATIENCE;
                self.deadlines.switcher.get_or_insert(soon);
                Ok(())
            }
        }
    }

    pub(super) fn show_switcher(&mut self) -> Result<()> {
        let values = read32(&self.conn, self.root, self.atoms._ONEROS_SWITCHER)?;
        let old = self.switcher.take();
        self.hide_previews()?;
        if let [of_one, index, windows @ ..] = &values[..] {
            let room = self.stage.width as f32 / self.scale;
            let shown = self.shown(windows)?;
            let view = Switcher::new(self.scale, room, *of_one != 0, shown, *index as usize);
            if let Some(mut view) = view {
                let area = self.middle(view.picture());
                let backdrop = self.behind(area)?;
                view.prepare(&self.look, backdrop.as_ref());
                view.draw(&mut self.fonts, &self.look);
                let events = EventMask::EXPOSURE | EventMask::BUTTON_PRESS;
                let radius = switcher::RADIUS;
                let window = self.show_window(events, area, view.picture(), radius)?;
                self.switcher = Some((window, view));
            }
        }
        // Only now, so that nothing flashes in between.
        if let Some((window, _)) = old {
            self.conn.destroy_window(window)?;
        }
        Ok(())
    }

    pub(super) fn is_switcher(&self, window: Window) -> bool {
        self.switcher
            .as_ref()
            .is_some_and(|(own, _)| *own == window)
    }

    pub(super) fn switcher_click(&self, e: &ButtonPressEvent) -> Result<()> {
        match &self.switcher {
            Some((_, view)) if e.detail == 1 => match view.click(e.event_x, e.event_y) {
                Some(window) => self.bring(window, e.time),
                None => Ok(()),
            },
            _ => Ok(()),
        }
    }

    /// Bring a window to the front, wherever it is.
    pub(super) fn bring(&self, window: Window, time: Timestamp) -> Result<()> {
        let data = [FROM_PAGER, time, 0, 0, 0];
        self.ask(window, self.atoms._NET_ACTIVE_WINDOW, data)
    }

    /// All windows, the one used last first.
    fn all_shown(&mut self) -> Result<Vec<Shown>> {
        let order = self.atoms._NET_CLIENT_LIST_STACKING;
        let mut windows = read32(&self.conn, self.root, order)?;
        windows.reverse();
        self.shown(&windows)
    }

    pub(super) fn open_overview(&mut self) -> Result<()> {
        self.hide_previews()?;
        self.close_menu()?;
        let top = self.view.size().1;
        let area = Area {
            y: self.stage.y + top as i32,
            height: self.stage.height.saturating_sub(top),
            ..self.stage
        };
        let size = (
            area.width as f32 / self.scale,
            area.height as f32 / self.scale,
        );
        let windows = self.all_shown()?;
        let spaces = self.view.workspaces();
        let (count, current) = (spaces.count, spaces.current);
        match Overview::new(self.scale, size, windows, count, current) {
            Some(view) => self.open_popup(Content::Overview(view), area),
            None => Ok(()),
        }
    }

    /// The window manager offers a half of the screen.
    pub(super) fn read_offer(&mut self) -> Result<()> {
        let property = self.atoms._ONEROS_SNAP_OFFER;
        let values = read32(&self.conn, self.root, property)?;
        self.conn.delete_property(self.root, property)?;
        let [zone, x, y, width, height, windows @ ..] = &values[..] else {
            return Ok(());
        };
        let area = Area {
            x: x.cast_signed(),
            y: y.cast_signed(),
            width: (*width).min(self.screen.0),
            height: (*height).min(self.screen.1),
        };
        let windows = self.shown(windows)?;
        let size = (area.width, area.height);
        self.close_menu()?;
        match Offer::new(self.scale, size, *zone, windows) {
            Some(view) => self.open_popup(Content::Offer(view), area),
            None => Ok(()),
        }
    }

    pub(super) fn fill_half(&mut self, window: Window) -> Result<()> {
        let Some(Popup {
            area,
            menu: Content::Offer(offer),
            ..
        }) = &self.popup
        else {
            return Ok(());
        };
        // The point tells which monitor is meant.
        let place = [offer.zone, area.x.cast_unsigned(), area.y.cast_unsigned()];
        self.close_menu()?;
        let data = [place[0], place[1], place[2], 0, 0];
        self.ask(window, self.atoms._ONEROS_SNAP, data)
    }

    /// Windows came or went while the overview is open.
    pub(super) fn update_overview(&mut self) -> Result<()> {
        if !matches!(&self.popup, Some(p) if matches!(p.menu, Content::Overview(_))) {
            return Ok(());
        }
        let windows = self.all_shown()?;
        if let Some(Popup {
            menu: Content::Overview(view),
            ..
        }) = &mut self.popup
        {
            view.update(windows);
        }
        self.show_menu()
    }
}
