//! The window of the calendar, and reminders of its events.

use chrono::{Local, NaiveDate};
use oneros_x11::{Area, Result, lock_owner, upload};
use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::*;

use super::{Instant, Rc, Shell, whole};
use crate::agenda::Agenda;
use crate::apps::CALENDAR;
use crate::calendar::{self, Answer, Calendar, FRAME, Reminder};

impl Shell {
    fn is_calendar(&self, window: Window) -> bool {
        self.calendar.as_ref().is_some_and(|c| c.0 == window)
    }

    /// Whether we opened this window ourselves and get all its events.
    pub(super) fn is_own(&self, window: Window) -> bool {
        self.is_settings(window) || self.is_calendar(window)
    }

    pub(super) fn today() -> NaiveDate {
        Local::now().date_naive()
    }

    /// Show a day, in the window that is open or in a new one.
    pub(super) fn open_calendar(&mut self, day: NaiveDate) -> Result<()> {
        self.close_menu()?;
        self.update_agenda();
        if let Some((window, view)) = &mut self.calendar {
            let window = *window;
            view.show(day);
            self.show_calendar()?;
            return self.bring(window, x11rb::CURRENT_TIME);
        }
        let size = self.window_size(calendar::SIZE);
        let look = self.appearance.clone();
        let view = Calendar::new(self.scale, size, look, Self::today(), day);
        let Some(mut view) = view else {
            return Ok(());
        };
        view.draw(&mut self.fonts, &self.agenda);
        let area = whole(view.picture());
        let window = self.open_window(CALENDAR, "Kalendarz", area, calendar::LEAST)?;
        self.calendar = Some((window, view));
        Ok(())
    }

    /// Read the events again if another program changed them.
    fn update_agenda(&mut self) -> bool {
        Rc::make_mut(&mut self.agenda)
            .update()
            .unwrap_or_else(|error| {
                oneros_core::note!("oneros-panel: cannot read the calendar: {error}");
                false
            })
    }

    pub(super) fn show_calendar(&mut self) -> Result<()> {
        self.calendar_changed = false;
        if let Some((_, view)) = &mut self.calendar {
            view.draw(&mut self.fonts, &self.agenda);
        }
        self.show_frame()
    }

    /// Send the picture. While the layout changes, plan the next one.
    pub(super) fn show_frame(&mut self) -> Result<()> {
        let Some((window, view)) = &mut self.calendar else {
            return Ok(());
        };
        let frame = view.frame();
        self.deadlines.frame = frame.as_ref().map(|_| Instant::now() + FRAME);
        let picture = frame.as_ref().unwrap_or(view.picture());
        upload(&self.conn, *window, self.gc, picture, whole(picture))
    }

    /// Something happened to the calendar. `act` returns whether to draw.
    fn in_calendar(&mut self, act: impl FnOnce(&mut Calendar, &mut Agenda) -> bool) -> Result<()> {
        let Some((_, view)) = &mut self.calendar else {
            return Ok(());
        };
        // Drawn once after all events that wait, such as fast typing.
        self.calendar_changed |= act(view, Rc::make_mut(&mut self.agenda));
        Ok(())
    }

    /// Returns whether the event was for the calendar or a reminder.
    pub(super) fn calendar_event(&mut self, event: &Event) -> Result<bool> {
        match event {
            Event::Expose(e) if self.is_calendar(e.window) => {
                if let Some((window, view)) = &self.calendar {
                    let area = Area {
                        x: e.x.into(),
                        y: e.y.into(),
                        width: e.width.into(),
                        height: e.height.into(),
                    };
                    upload(&self.conn, *window, self.gc, view.picture(), area)?;
                }
            }
            Event::ClientMessage(e)
                if e.type_ == self.atoms.WM_PROTOCOLS && self.is_calendar(e.window) =>
            {
                if e.data.as_data32()[0] == self.atoms.WM_DELETE_WINDOW {
                    self.deadlines.frame = None;
                    if let Some((window, _)) = self.calendar.take() {
                        self.conn.destroy_window(window)?;
                    }
                }
            }
            Event::ConfigureNotify(e) if self.is_calendar(e.window) => {
                let size = (e.width.into(), e.height.into());
                let another = |c: &mut (Window, Calendar)| c.1.resize(size);
                if self.calendar.as_mut().is_some_and(another) {
                    self.ground_calendar()?;
                    self.calendar_changed = true;
                }
                self.window_moved();
                self.resized(e.window, (e.width, e.height))?;
            }
            // With a menu open, a click here only closes that.
            Event::ButtonPress(e) if self.is_calendar(e.event) && self.popup.is_none() => {
                self.in_calendar(|view, agenda| match e.detail {
                    1 => view.click(e.event_x, e.event_y, agenda),
                    4 | 5 => view.scroll(e.detail == 5, e.event_x, agenda),
                    _ => false,
                })?;
            }
            Event::MotionNotify(e) if self.is_calendar(e.event) => {
                let at = Some((e.event_x, e.event_y));
                self.in_calendar(|view, agenda| view.point(at, agenda))?;
            }
            Event::LeaveNotify(e) if self.is_calendar(e.event) => {
                self.in_calendar(|view, agenda| view.point(None, agenda))?;
            }
            Event::KeyPress(e) if self.is_calendar(e.event) => {
                if let Some(key) = self.key(e)? {
                    self.in_calendar(|view, agenda| view.key(key, agenda))?;
                }
            }
            Event::ButtonPress(e) if self.is_reminder(e.event) && self.popup.is_none() => {
                if e.detail == 1
                    && let Some((window, reminder)) = self.reminder.take()
                {
                    self.conn.destroy_window(window)?;
                    self.show_notices()?;
                    if let Answer::Show(day) = reminder.click(e.event_x, e.event_y) {
                        self.open_calendar(day)?;
                    }
                }
            }
            // Another window came to the front.
            Event::VisibilityNotify(e) if self.is_reminder(e.window) => {
                // The lock screen always wins.
                if e.state != Visibility::UNOBSCURED
                    && self.popup.is_none()
                    && !lock_owner(&self.conn, None)?
                {
                    let front = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
                    self.conn.configure_window(e.window, &front)?;
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub(super) fn ground_calendar(&mut self) -> Result<()> {
        if let Some((window, view)) = &self.calendar {
            let below = self.under(*window, view.picture())?;
            if let Some((_, view)) = &mut self.calendar {
                view.restyle(below.as_ref().map(|b| b.0), below.as_ref().map(|b| &b.1));
            }
        }
        Ok(())
    }

    fn is_reminder(&self, window: Window) -> bool {
        self.reminder.as_ref().is_some_and(|r| r.0 == window)
    }

    /// Once a minute: remind of events, and move on to the next day.
    pub(super) fn on_minute(&mut self) -> Result<()> {
        let changed = self.update_agenda();
        let today = Self::today();
        if let Some((_, view)) = &mut self.calendar
            && (std::mem::replace(&mut view.today, today) != today || changed)
        {
            self.show_calendar()?;
        }
        if lock_owner(&self.conn, None)? {
            // They come after that, unless the event has begun.
            return Ok(());
        }
        let now = Local::now().naive_local();
        let due = self.agenda.due(self.reminded, now);
        self.reminded = Some(now);
        if due.is_empty() || self.appearance.do_not_disturb {
            return Ok(());
        }
        let mut events = Vec::new();
        if let Some((window, old)) = self.reminder.take() {
            events = old.events;
            self.conn.destroy_window(window)?;
        }
        events.extend(due);
        let Some(mut reminder) = Reminder::new(self.scale, events) else {
            return Ok(());
        };
        reminder.draw(&mut self.fonts, &self.look, today);
        let size = whole(reminder.picture());
        let top = self.stage.y as u32 + self.view.size().1 + self.pixels(8.0);
        let area = Area {
            x: self.center(size.width),
            y: top as i32,
            ..size
        };
        // It takes neither the keyboard nor the pointer from what is in use.
        let events = EventMask::EXPOSURE | EventMask::BUTTON_PRESS | EventMask::VISIBILITY_CHANGE;
        let picture = reminder.picture();
        let window = self.show_window(events, area, picture, Reminder::RADIUS)?;
        self.conn.flush()?;
        self.reminder = Some((window, reminder));
        // They come below it.
        self.show_notices()
    }
}
