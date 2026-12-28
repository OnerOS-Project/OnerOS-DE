//! The window with notifications, and their way to the action center.

use std::time::Duration;

use oneros_x11::{Area, Result, lock_owner};
use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::*;

use super::{Content, Instant, Popup, Shell, whole};
use crate::menu::Action;
use crate::notices::RADIUS;
use crate::post::{News, Post, Reason, Word};
use crate::quick::{NOTICE_TEXT, Quick};

impl Shell {
    pub(super) fn listen_for_notices(&mut self) {
        match Post::listen() {
            Ok(post) => self.post = Some(post),
            Err(error) => oneros_core::note!("oneros-panel: notifications: {error}"),
        }
    }

    fn tell_programs(&mut self, words: Vec<Word>) {
        if let Some(post) = &mut self.post {
            words.into_iter().for_each(|word| post.tell(word));
        }
    }

    /// Programs sent something, or nobody listens to them any more.
    pub(super) fn read_post(&mut self) -> Result<()> {
        let Some(post) = &mut self.post else {
            return Ok(());
        };
        let (news, more) = post.news();
        if !more {
            self.post = None;
        }
        if news.is_empty() {
            return Ok(());
        }
        let locked = lock_owner(&self.conn, None)?;
        let quiet = self.appearance.do_not_disturb;
        let usual = Duration::from_secs(self.appearance.notice_time().into());
        let now = Instant::now();
        for news in news {
            let words = match news {
                News::Come(notice) => self.notices.add(*notice, usual, (quiet, locked), now),
                News::Gone(id) => {
                    let word = self.notices.remove(id, Reason::TakenBack);
                    word.into_iter().collect()
                }
            };
            self.tell_programs(words);
        }
        self.notices_changed()
    }

    /// Show them everywhere: on the screen, in the panel and the action center.
    fn notices_changed(&mut self) -> Result<()> {
        let open = matches!(&self.popup, Some(p) if matches!(p.menu, Content::Quick(_)));
        // Whoever has it open sees them come.
        self.notices.unread &= !open;
        self.show_notices()?;
        self.mark_unread()?;
        if !open {
            return Ok(());
        }
        let (shelf, scale) = (self.apps.shelf.clone(), self.scale);
        let rows = self
            .notices
            .rows(&mut self.fonts, &shelf, scale, NOTICE_TEXT);
        let Some(Popup {
            menu: Content::Quick(quick),
            ..
        }) = &mut self.popup
        else {
            return Ok(());
        };
        match quick.set_notices(rows) {
            Some(Action::Resize) => self.resize_menu(),
            _ => self.show_menu(),
        }
    }

    fn mark_unread(&mut self) -> Result<()> {
        let unread = self.notices.unread;
        self.on_all(
            |shell| match shell.view.set_unread(&mut shell.fonts, unread) {
                Some(span) => shell.show_panel(span),
                None => Ok(()),
            },
        )
    }

    /// The action center opens and shows all of them.
    pub(super) fn see_notices(&mut self, quick: &mut Quick) -> Result<()> {
        let words = self.notices.hide();
        self.tell_programs(words);
        self.notices.unread = false;
        self.show_notices()?;
        self.mark_unread()?;
        let shelf = self.apps.shelf.clone();
        let rows = self
            .notices
            .rows(&mut self.fonts, &shelf, self.scale, NOTICE_TEXT);
        quick.set_notices(rows);
        Ok(())
    }

    /// Draw the ones on the screen, below a reminder of the calendar.
    pub(super) fn show_notices(&mut self) -> Result<()> {
        self.deadlines.notices = self.notices.deadline();
        if !self.notices.is_shown() {
            if let Some(window) = self.notices_window.take() {
                self.conn.destroy_window(window)?;
                self.notices.point(None, Instant::now());
            }
            return Ok(());
        }
        let shelf = self.apps.shelf.clone();
        let picture = self
            .notices
            .draw(&mut self.fonts, &self.look, &shelf, self.scale);
        let Some(picture) = picture else {
            return Ok(());
        };
        let size = whole(&picture);
        let (_, mut top) = self.space_below();
        if let Some((_, reminder)) = &self.reminder {
            top += (reminder.picture().height() + self.pixels(8.0)) as i32;
        }
        let area = Area {
            x: self.center(size.width),
            y: top,
            ..size
        };
        if let Some(window) = self.notices_window {
            self.keep_picture(window, &picture)?;
            self.place(window, area)?;
            self.round(window, area, RADIUS)?;
            self.conn.clear_area(false, window, 0, 0, 0, 0)?;
        } else {
            // It takes neither the keyboard nor the pointer from what is in use.
            let events = EventMask::BUTTON_PRESS
                | EventMask::ENTER_WINDOW
                | EventMask::LEAVE_WINDOW
                | EventMask::POINTER_MOTION
                | EventMask::VISIBILITY_CHANGE;
            let window = self.show_window(events, area, &picture, RADIUS)?;
            self.notices_window = Some(window);
        }
        self.conn.flush()?;
        Ok(())
    }

    pub(super) fn expire_notices(&mut self) -> Result<()> {
        let words = self.notices.expire(Instant::now());
        self.tell_programs(words);
        self.notices_changed()
    }

    pub(super) fn open_notice(&mut self, id: u32) -> Result<()> {
        let words = self.notices.open(id);
        self.tell_programs(words);
        self.close_menu()?;
        self.notices_changed()
    }

    pub(super) fn forget_notice(&mut self, id: u32) -> Result<()> {
        let word = self.notices.remove(id, Reason::Dismissed);
        self.tell_programs(word.into_iter().collect());
        self.notices_changed()
    }

    pub(super) fn clear_notices(&mut self) -> Result<()> {
        let words = self.notices.clear();
        self.tell_programs(words);
        self.notices_changed()
    }

    /// Returns whether the event was for the notifications.
    pub(super) fn notices_event(&mut self, event: &Event) -> Result<bool> {
        let Some(own) = self.notices_window else {
            return Ok(false);
        };
        let place = |x: i16, y: i16| (f32::from(x) / self.scale, f32::from(y) / self.scale);
        let at = match event {
            Event::ButtonPress(e) if e.event == own => {
                // With a menu open, a click here only closes that.
                if e.detail == 1 && self.popup.is_none() {
                    let words = self.notices.click(place(e.event_x, e.event_y));
                    self.tell_programs(words);
                    self.notices_changed()?;
                    return Ok(true);
                }
                return Ok(self.popup.is_none());
            }
            Event::EnterNotify(e) if e.event == own => Some(place(e.event_x, e.event_y)),
            Event::MotionNotify(e) if e.event == own => Some(place(e.event_x, e.event_y)),
            Event::LeaveNotify(e) if e.event == own => None,
            // Another window came to the front.
            Event::VisibilityNotify(e) if e.window == own => {
                // The lock screen always wins.
                if e.state != Visibility::UNOBSCURED && self.popup.is_none() {
                    if lock_owner(&self.conn, None)? {
                        let words = self.notices.hide();
                        self.tell_programs(words);
                        self.notices_changed()?;
                    } else {
                        let front = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
                        self.conn.configure_window(own, &front)?;
                    }
                }
                return Ok(true);
            }
            _ => return Ok(false),
        };
        let changed = self.notices.point(at, Instant::now());
        self.deadlines.notices = self.notices.deadline();
        if changed {
            self.show_notices()?;
        }
        Ok(true)
    }
}
