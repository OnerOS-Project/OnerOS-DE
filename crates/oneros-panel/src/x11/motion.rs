//! Panel and dock that go out of the way, and popups that slide into place.
//!
//! Only windows move here, nothing is drawn again: the server has their content.

use std::time::{Duration, Instant};

use oneros_core::appearance::Hiding;
use oneros_x11::upload;
use x11rb::protocol::xproto::*;
use x11rb::wrapper::ConnectionExt as _;

use super::{Area, Content, HOVER, Popup, Shell, whole};
use crate::Result;
use crate::dock;

const FRAME: Duration = Duration::from_millis(16);
pub const LENGTH: Duration = Duration::from_millis(160);
/// How far popups slide, in logical pixels.
const RISE: f32 = 14.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Panel,
    Dock,
}

const SIDES: [Side; 2] = [Side::Panel, Side::Dock];

/// How the panel or the dock is out of the way.
#[derive(Default)]
pub(super) struct Bar {
    /// Invisible, one pixel high at the edge of the screen. The pointer there
    /// brings the bar back.
    pub edge: Window,
    /// The window manager says that a window needs the place.
    touched: bool,
    hidden: bool,
    /// Where it is: 0 for shown, 1 for hidden.
    at: f32,
    /// When it left, and from where.
    moving: Option<(Instant, f32)>,
}

/// A popup on its way to its place.
pub(super) struct Slide {
    window: Window,
    area: Area,
    /// Vertical distance at the start.
    from: f32,
    since: Instant,
}

/// Fast at first, then slower. Both sides go from 0 to 1.
pub fn ease(since: Instant, now: Instant) -> f32 {
    let time = now.duration_since(since).as_secs_f32() / LENGTH.as_secs_f32();
    1.0 - (1.0 - time.min(1.0)).powi(3)
}

impl Shell {
    pub(super) fn bar_side(&self, window: Window) -> Option<Side> {
        if window == self.panel_window || window == self.bars[0].edge {
            Some(Side::Panel)
        } else if window == self.dock_window || window == self.bars[1].edge {
            Some(Side::Dock)
        } else {
            None
        }
    }

    pub(super) fn hiding(&self, side: Side) -> Hiding {
        match side {
            Side::Panel => self.appearance.panel_hiding,
            Side::Dock => self.appearance.dock_hiding,
        }
    }

    /// Its window, and its place while it is shown.
    fn bar_place(&self, side: Side) -> (Window, Area) {
        match side {
            Side::Panel => {
                let (width, height) = self.view.size();
                let area = Area {
                    width,
                    height,
                    ..self.stage
                };
                (self.panel_window, area)
            }
            Side::Dock => (self.dock_window, self.dock_area),
        }
    }

    /// Whether another monitor lies behind the edge where the bar would go.
    fn is_blocked(&self, side: Side) -> bool {
        let stage = self.stage;
        let (left, right) = (stage.x, stage.x + stage.width as i32);
        let below = stage.y + stage.height as i32;
        self.monitors.iter().any(|m| {
            let beside = m.x < right && left < m.x + m.width as i32;
            beside
                && match side {
                    Side::Panel => m.y < stage.y,
                    Side::Dock => m.y >= below,
                }
        })
    }

    /// Put the window where it belongs now.
    pub(super) fn place_bar(&self, side: Side) -> Result<()> {
        let (window, mut area) = self.bar_place(side);
        let at = self.bars[side as usize].at;
        let height = area.height as f32;
        if at >= 1.0 {
            // Away from every monitor.
            area.y = match side {
                Side::Panel => -(area.height as i32),
                Side::Dock => self.screen.1 as i32,
            };
        } else {
            let way = match side {
                Side::Panel => -height,
                Side::Dock => height + self.pixels(dock::GAP) as f32,
            };
            area.y += (way * at).round() as i32;
        }
        self.place(window, area)
    }

    /// The place of a bar or its setting is new: tell the window manager.
    pub(super) fn announce_bar(&mut self, side: Side) -> Result<()> {
        let (window, area) = self.bar_place(side);
        let edge = Area {
            y: match side {
                Side::Panel => area.y,
                Side::Dock => self.stage.y + self.stage.height as i32 - 1,
            },
            height: 1,
            ..area
        };
        self.place(self.bars[side as usize].edge, edge)?;
        let name = self.atoms._ONEROS_BAR_AREA;
        if self.hiding(side) == Hiding::Overlap {
            let values = [area.x as u32, area.y as u32, area.width, area.height];
            self.conn.change_property32(
                PropMode::REPLACE,
                window,
                name,
                AtomEnum::CARDINAL,
                &values,
            )?;
        } else {
            self.conn.delete_property(window, name)?;
            self.bars[side as usize].touched = false;
        }
        self.deadlines.bars = Some(Instant::now());
        Ok(())
    }

    /// Space that windows leave free, or none if the bar goes out of the way or
    /// is not on this monitor.
    pub(super) fn reserve_bar(&self, side: Side, strut: [u32; 12]) -> Result<()> {
        let (window, _) = self.bar_place(side);
        let strut = match self.hiding(side) {
            _ if !self.shown[side as usize] => [0; 12],
            Hiding::Never => strut,
            Hiding::Overlap | Hiding::Always => [0; 12],
        };
        self.reserve(window, &strut)
    }

    pub(super) fn read_touched(&mut self, side: Side) -> Result<()> {
        let (window, _) = self.bar_place(side);
        let value = super::read32(&self.conn, window, self.atoms._ONEROS_BAR_TOUCHED)?;
        self.bars[side as usize].touched = value.first() == Some(&1);
        self.deadlines.bars = Some(Instant::now());
        Ok(())
    }

    /// The pointer or a popup went away, which may let a bar go.
    pub(super) fn leave_bars(&mut self) {
        if SIDES.iter().any(|side| self.hiding(*side) != Hiding::Never) {
            self.deadlines.bars = Some(Instant::now() + HOVER);
        }
    }

    /// Hide or show the bars as things are now.
    pub(super) fn check_bars(&mut self) -> Result<()> {
        let busy = self.popup.is_some() || self.previews.is_some() || self.press.is_some();
        let front = self.dock_window;
        self.on_all(|shell| shell.check_these(busy && shell.dock_window == front))
    }

    fn check_these(&mut self, busy: bool) -> Result<()> {
        for side in SIDES {
            let wanted = match self.hiding(side) {
                Hiding::Never => false,
                Hiding::Always => true,
                Hiding::Overlap => self.bars[side as usize].touched,
            };
            let hide =
                wanted && (self.bars[side as usize].hidden || !busy && !self.has_pointer(side)?);
            self.hide_bar(side, hide)?;
        }
        Ok(())
    }

    /// Whether the pointer is on the bar or at its edge of the screen.
    fn has_pointer(&self, side: Side) -> Result<bool> {
        let (window, _) = self.bar_place(side);
        let pointer = self.conn.query_pointer(self.root)?.reply()?;
        Ok([window, self.bars[side as usize].edge].contains(&pointer.child))
    }

    pub(super) fn hide_bar(&mut self, side: Side, hide: bool) -> Result<()> {
        let blocked = self.is_blocked(side);
        let bar = &mut self.bars[side as usize];
        if bar.hidden == hide {
            return Ok(());
        }
        bar.hidden = hide;
        if self.appearance.animations && !blocked {
            let now = Instant::now();
            bar.moving = Some((now, bar.at));
            self.deadlines.slide = Some(now);
            return Ok(());
        }
        bar.moving = None;
        bar.at = f32::from(u8::from(hide));
        self.place_bar(side)
    }

    /// Popups that belong to a bar bring it back.
    pub(super) fn show_bar_for(&mut self, menu: &Content) -> Result<()> {
        match menu {
            Content::Start(_) | Content::Inbox(_) => self.hide_bar(Side::Dock, false),
            Content::Finder(_) | Content::Quick(_) => self.hide_bar(Side::Panel, false),
            _ => Ok(()),
        }
    }

    /// Where a popup starts that ends in `area`.
    pub(super) fn slide_from(&self, menu: &Content, area: Area) -> Area {
        let rise = self.pixels(RISE) as i32;
        let from = match menu {
            _ if !self.appearance.animations => 0,
            Content::Start(_) | Content::Inbox(_) => rise,
            Content::Finder(_) | Content::Quick(_) | Content::Notice(_) => -rise,
            Content::Desktop(_)
            | Content::Overview(_)
            | Content::Offer(_)
            | Content::Project(_)
            | Content::Naming(_) => 0,
        };
        Area {
            y: area.y + from,
            ..area
        }
    }

    /// One step of the icons of the dock, below the pointer or no longer.
    pub(super) fn lift_icons(&mut self) -> Result<()> {
        let time = f32::from(self.appearance.dock_zoom_time()) / 1000.0;
        // Without animations they are large at once.
        let share = if self.appearance.animations && time > 0.0 {
            FRAME.as_secs_f32() / time
        } else {
            1.0
        };
        self.on_all(|shell| {
            // Another dock may still have icons that sink.
            let moving = shell.dock.hover.is_some() || !shell.dock.raised.is_empty();
            if shell.dock.raise(share) {
                shell.deadlines.lift = Some(Instant::now() + FRAME);
            }
            if moving { shell.show_dock() } else { Ok(()) }
        })
    }

    /// One step from one page of the settings to another.
    pub(super) fn turn_page(&mut self) -> Result<()> {
        let Some((window, view)) = &mut self.preferences else {
            return Ok(());
        };
        let turning = view.turn(Instant::now());
        let picture = view.picture();
        upload(&self.conn, *window, self.gc, picture, whole(picture))?;
        self.deadlines.turn = turning.then(|| Instant::now() + FRAME);
        Ok(())
    }

    /// Move a popup, which was opened in `start`, to its place.
    pub(super) fn slide(&mut self, popup: &Popup, start: Area) {
        self.slide = None;
        if start != popup.area {
            let since = Instant::now();
            self.slide = Some(Slide {
                window: popup.window,
                area: popup.area,
                from: (start.y - popup.area.y) as f32,
                since,
            });
            self.deadlines.slide = Some(since + FRAME);
        }
    }

    /// The next step of everything that moves. Afterwards nothing runs.
    pub(super) fn move_on(&mut self) -> Result<()> {
        let now = Instant::now();
        let mut moving = false;
        self.on_all(|shell| {
            moving |= shell.move_bars(now)?;
            Ok(())
        })?;
        if let Some(slide) = &self.slide {
            // It may have been closed or have another size meanwhile.
            let same = |p: &Popup| p.window == slide.window && p.area == slide.area;
            if self.popup.as_ref().is_some_and(same) {
                let way = ease(slide.since, now);
                let y = slide.area.y + (slide.from * (1.0 - way)).round() as i32;
                self.place(slide.window, Area { y, ..slide.area })?;
                if way >= 1.0 {
                    self.slide = None;
                }
            } else {
                self.slide = None;
            }
        }
        moving |= self.slide.is_some();
        self.deadlines.slide = moving.then(|| now + FRAME);
        Ok(())
    }

    /// Returns whether a bar of this monitor still moves.
    fn move_bars(&mut self, now: Instant) -> Result<bool> {
        for side in SIDES {
            let bar = &mut self.bars[side as usize];
            let Some((since, from)) = bar.moving else {
                continue;
            };
            let (goal, way) = (f32::from(u8::from(bar.hidden)), ease(since, now));
            bar.at = from + (goal - from) * way;
            if way >= 1.0 {
                (bar.at, bar.moving) = (goal, None);
            }
            self.place_bar(side)?;
        }
        Ok(self.bars.iter().any(|bar| bar.moving.is_some()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motion_begins_fast_and_ends() {
        let start = Instant::now();
        let at = |part: f32| ease(start, start + LENGTH.mul_f32(part));
        assert_eq!((at(0.0), at(1.0), at(5.0)), (0.0, 1.0, 1.0));
        assert!(at(0.25) > 0.5 && at(0.5) > at(0.25) && at(0.5) < 1.0);
    }
}
