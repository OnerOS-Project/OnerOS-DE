//! The clipboard and the menus of the fields in our surfaces.

use oneros_ui::{Button, Clip, Fields, Input, Outcome, Request};
use oneros_x11::app::held;
use oneros_x11::read_key;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::*;

use super::{Content, Shell};
use crate::Result;

/// Two clicks within this many milliseconds and pixels select everything.
const TWICE: (u32, u16) = (400, 5);

/// Where a field is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Surface {
    Popup,
    Settings,
    Calendar,
}

impl Shell {
    /// The surface that gets an event of this window.
    fn surface(&self, window: Window) -> Option<Surface> {
        if let Some(popup) = &self.popup {
            // A click elsewhere closes it.
            return (popup.window == window).then_some(Surface::Popup);
        }
        let is = |own: Option<Window>| own == Some(window);
        if is(self.preferences.as_ref().map(|p| p.0)) {
            Some(Surface::Settings)
        } else if is(self.calendar.as_ref().map(|c| c.0)) {
            Some(Surface::Calendar)
        } else {
            None
        }
    }

    fn fields(&mut self, surface: Surface) -> Option<&mut dyn Fields> {
        match surface {
            Surface::Popup => self.popup.as_mut()?.menu.fields(),
            Surface::Settings => Some(&mut self.preferences.as_mut()?.1),
            Surface::Calendar => Some(&mut self.calendar.as_mut()?.1),
        }
    }

    /// From device pixels. Those of the panel are above the search.
    fn text_place(&self, surface: Surface, at: (i16, i16), root: (i16, i16)) -> (f32, f32) {
        let (x, y) = match (surface, &self.popup) {
            (Surface::Popup, Some(popup)) => (
                i32::from(root.0) - popup.area.x,
                i32::from(root.1) - popup.area.y,
            ),
            _ => (at.0.into(), at.1.into()),
        };
        (x as f32 / self.scale, y as f32 / self.scale)
    }

    /// Whether the search field of the panel is typed into at this place.
    fn is_search(&self, e: &ButtonPressEvent) -> bool {
        let open = matches!(&self.popup, Some(p) if matches!(p.menu, Content::Finder(_)));
        let field = self.view.search_at(e.event_x) && !self.view.cross_at(e.event_x);
        open && e.event == self.panel_window && field
    }

    /// Returns whether the event was for a field or the clipboard, and nothing
    /// else may use it.
    pub(super) fn type_event(&mut self, event: &Event) -> Result<bool> {
        let (surface, input) = match event {
            Event::SelectionClear(e) if e.owner == self.clipboard.window() => {
                self.clipboard.lost();
                return Ok(true);
            }
            Event::SelectionRequest(e) if e.owner == self.clipboard.window() => {
                self.clipboard.hand_out(&self.conn, e)?;
                return Ok(true);
            }
            Event::SelectionNotify(e) if e.requestor == self.clipboard.window() => {
                if let Some(clip) = self.clipboard.answered(&self.conn, e)? {
                    self.pasted(clip)?;
                }
                return Ok(true);
            }
            Event::ButtonPress(e) => {
                let surface = if self.is_search(e) {
                    Some(Surface::Popup)
                } else {
                    self.surface(e.event)
                };
                let button = match e.detail {
                    1 => Button::Main,
                    3 => Button::Menu,
                    _ => return Ok(false),
                };
                let near = |(time, x, y): (Timestamp, i16, i16)| {
                    let far = x.abs_diff(e.root_x).max(y.abs_diff(e.root_y));
                    e.time.wrapping_sub(time) <= TWICE.0 && far <= TWICE.1
                };
                let twice = self.text_click.take().is_some_and(near) && e.detail == 1;
                if !twice && e.detail == 1 {
                    self.text_click = Some((e.time, e.root_x, e.root_y));
                }
                let Some(surface) = surface else {
                    return Ok(false);
                };
                let root = (e.root_x, e.root_y);
                let input = Input::Press {
                    at: self.text_place(surface, (e.event_x, e.event_y), root),
                    button,
                    twice,
                    held: held(e.state),
                };
                (surface, input)
            }
            Event::MotionNotify(e) => {
                let Some(surface) = self.surface(e.event) else {
                    return Ok(false);
                };
                let root = (e.root_x, e.root_y);
                let at = self.text_place(surface, (e.event_x, e.event_y), root);
                (surface, Input::Point(Some(at)))
            }
            Event::ButtonRelease(e) if e.detail == 1 => match self.surface(e.event) {
                Some(surface) => (surface, Input::Release),
                None => return Ok(false),
            },
            Event::KeyPress(e) => {
                // Those for a popup come through the grab, so to the root window.
                let surface = match &self.popup {
                    Some(_) => Some(Surface::Popup),
                    None => self.surface(e.event),
                };
                let Some(surface) = surface else {
                    return Ok(false);
                };
                if self.fields(surface).is_none() {
                    return Ok(false);
                }
                let Some(key) = read_key(&self.conn, e)? else {
                    return Ok(false);
                };
                (surface, Input::Key(key, held(e.state)))
            }
            _ => return Ok(false),
        };
        self.type_input(surface, &input)
    }

    fn type_input(&mut self, surface: Surface, input: &Input) -> Result<bool> {
        let mut requests = Vec::new();
        let Some(fields) = self.fields(surface) else {
            return Ok(false);
        };
        let outcome = fields.edit(input, &mut requests);
        self.deadlines.hold = fields.editing().deadline();
        match outcome {
            Outcome::Ignored | Outcome::Taken => {}
            Outcome::Redraw => self.show_text(surface)?,
            Outcome::Edited => self.edited(surface)?,
        }
        for request in requests {
            match request {
                Request::Copy(clip) => self.clipboard.keep(&self.conn, clip)?,
                Request::Paste => {
                    self.pasting = Some(surface);
                    if let Some(clip) = self.clipboard.ask(&self.conn)? {
                        self.pasted(clip)?;
                    }
                }
                Request::Close => {}
            }
        }
        Ok(outcome != Outcome::Ignored)
    }

    fn pasted(&mut self, clip: Clip) -> Result<()> {
        let text = match clip {
            Clip::Text(text) => text,
            Clip::Files { paths, .. } => match paths.first() {
                Some(path) => path.display().to_string(),
                None => return Ok(()),
            },
        };
        let Some(surface) = self.pasting.take() else {
            return Ok(());
        };
        // It may have been closed meanwhile.
        let Some(field) = self.fields(surface).and_then(|fields| fields.field()) else {
            return Ok(());
        };
        field.insert(&text);
        self.edited(surface)
    }

    fn show_text(&mut self, surface: Surface) -> Result<()> {
        match surface {
            Surface::Popup => self.show_menu(),
            Surface::Settings => self.show_settings(),
            Surface::Calendar => self.show_calendar(),
        }
    }

    /// A text was changed other than by typing a letter.
    fn edited(&mut self, surface: Surface) -> Result<()> {
        match surface {
            Surface::Popup => match self.popup.as_mut().map(|popup| &mut popup.menu) {
                Some(Content::Start(menu)) => menu.filter(&self.apps.list),
                Some(Content::Finder(finder)) => {
                    finder.filter(&self.apps.list);
                    self.find()?;
                }
                _ => {}
            },
            Surface::Settings => {
                if let Some((_, view)) = &mut self.preferences {
                    view.edited();
                }
            }
            Surface::Calendar => {}
        }
        self.show_text(surface)
    }

    /// A press on a field was long enough.
    pub(super) fn hold_text(&mut self) -> Result<()> {
        for surface in [Surface::Popup, Surface::Settings, Surface::Calendar] {
            if self.fields(surface).is_some_and(|fields| fields.hold()) {
                self.show_text(surface)?;
            }
        }
        Ok(())
    }
}
