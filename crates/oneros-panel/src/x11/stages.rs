//! Panel and dock on every monitor that shall have them.
//!
//! The rest of the shell knows only one panel and one dock: those of the
//! monitor in use. The others wait in a list. A click on one of them, or the
//! pointer over a dock, exchanges the two.

use oneros_ui::clock::Clock;
use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use super::motion::{Bar, Side};
use super::{Area, Atoms, Shell, whole, window};
use crate::Result;
use crate::dock::Dock;
use crate::view::View;

/// Panel and dock of a monitor.
pub(super) struct Stage {
    area: Area,
    primary: bool,
    shown: [bool; 2],
    view: View,
    panel_window: Window,
    dock: Dock,
    dock_window: Window,
    dock_area: Area,
    bars: [Bar; 2],
}

/// Whose event it is.
pub(super) enum Route {
    Here,
    /// Of this one of the others, which stays there.
    There(usize),
    Nowhere,
}

/// The windows of a panel and a dock, and the edges that bring them back.
pub(super) fn windows(
    conn: &RustConnection,
    root: Window,
    atoms: &Atoms,
) -> Result<(Window, Window, [Bar; 2])> {
    let clicks = EventMask::EXPOSURE | EventMask::BUTTON_PRESS;
    let hover = EventMask::POINTER_MOTION
        | EventMask::BUTTON_RELEASE
        | EventMask::ENTER_WINDOW
        | EventMask::LEAVE_WINDOW;
    let crossing = EventMask::ENTER_WINDOW | EventMask::LEAVE_WINDOW;
    let told = EventMask::PROPERTY_CHANGE;
    let panel = window(conn, root, clicks | crossing | told, false)?;
    let dock = window(conn, root, clicks | hover | told, false)?;
    let mut bars = [Bar::default(), Bar::default()];
    for bar in &mut bars {
        bar.edge = conn.generate_id()?;
        let aux = CreateWindowAux::new().event_mask(crossing);
        let kind = WindowClass::INPUT_ONLY;
        conn.create_window(0, bar.edge, root, 0, 0, 1, 1, 0, kind, 0, &aux)?;
    }
    for window in [panel, dock, bars[0].edge, bars[1].edge] {
        let kind = atoms._NET_WM_WINDOW_TYPE;
        let value = [atoms._NET_WM_WINDOW_TYPE_DOCK];
        conn.change_property32(PropMode::REPLACE, window, kind, AtomEnum::ATOM, &value)?;
    }
    Ok((panel, dock, bars))
}

/// Monitors that show the same as an earlier one are left out.
fn distinct(monitors: &[Area]) -> Vec<Area> {
    let mut areas: Vec<Area> = Vec::new();
    for area in monitors {
        if !areas
            .iter()
            .any(|known| (known.x, known.y) == (area.x, area.y))
        {
            areas.push(*area);
        }
    }
    areas
}

impl Stage {
    fn has(&self, window: Window) -> bool {
        [
            self.panel_window,
            self.dock_window,
            self.bars[0].edge,
            self.bars[1].edge,
        ]
        .contains(&window)
    }
}

impl Shell {
    fn swap(&mut self, at: usize) {
        let other = &mut self.others[at];
        std::mem::swap(&mut self.stage, &mut other.area);
        std::mem::swap(&mut self.primary, &mut other.primary);
        std::mem::swap(&mut self.shown, &mut other.shown);
        std::mem::swap(&mut self.view, &mut other.view);
        std::mem::swap(&mut self.panel_window, &mut other.panel_window);
        std::mem::swap(&mut self.dock, &mut other.dock);
        std::mem::swap(&mut self.dock_window, &mut other.dock_window);
        std::mem::swap(&mut self.dock_area, &mut other.dock_area);
        std::mem::swap(&mut self.bars, &mut other.bars);
    }

    /// Do something with the panel and dock of another monitor.
    pub(super) fn on(
        &mut self,
        at: usize,
        act: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        self.swap(at);
        let result = act(self);
        self.swap(at);
        result
    }

    /// Do something with every panel and dock, those in use first.
    pub(super) fn on_all(&mut self, mut act: impl FnMut(&mut Self) -> Result<()>) -> Result<()> {
        act(self)?;
        for at in 0..self.others.len() {
            self.on(at, &mut act)?;
        }
        Ok(())
    }

    /// Popups open on this monitor from now on.
    fn use_stage(&mut self, at: usize) -> Result<()> {
        self.close_menu()?;
        self.hide_previews()?;
        self.swap(at);
        Ok(())
    }

    fn go_home(&mut self) -> Result<()> {
        match self.others.iter().position(|stage| stage.primary) {
            Some(at) => self.use_stage(at),
            None => Ok(()),
        }
    }

    /// Use the monitor with the pointer, or else the primary one.
    pub(super) fn go_to_pointer(&mut self) -> Result<()> {
        if self.others.is_empty() {
            return Ok(());
        }
        let pointer = self.conn.query_pointer(self.root)?.reply()?;
        let (x, y) = (i32::from(pointer.root_x), i32::from(pointer.root_y));
        let has = |area: &Area| {
            (area.x..area.x + area.width as i32).contains(&x)
                && (area.y..area.y + area.height as i32).contains(&y)
        };
        if has(&self.stage) {
            return Ok(());
        }
        // The search belongs to a panel.
        let fits = |stage: &Stage| has(&stage.area) && stage.shown[Side::Panel as usize];
        match self.others.iter().position(fits) {
            Some(at) => self.use_stage(at),
            None => self.go_home(),
        }
    }

    /// The primary monitor and the dock there: icons of the desktop stay on it.
    pub(super) fn home(&self) -> (Area, Area) {
        let home = self.others.iter().find(|stage| stage.primary);
        home.map_or((self.stage, self.dock_area), |s| (s.area, s.dock_area))
    }

    pub(super) fn route(&mut self, event: &Event) -> Result<Route> {
        let window = match event {
            Event::Expose(e) => e.window,
            Event::PropertyNotify(e) => e.window,
            Event::ButtonPress(e) => e.event,
            Event::MotionNotify(e) => e.event,
            Event::EnterNotify(e) | Event::LeaveNotify(e) => e.event,
            _ => return Ok(Route::Here),
        };
        let Some(at) = self.others.iter().position(|stage| stage.has(window)) else {
            return Ok(Route::Here);
        };
        let on_dock = self.others[at].dock_window == window;
        match event {
            Event::ButtonPress(_) => self.use_stage(at)?,
            // A popup may hold the pointer, wherever it is.
            Event::MotionNotify(_) if self.popup.is_some() => {}
            Event::EnterNotify(_) if self.popup.is_some() && on_dock => return Ok(Route::Nowhere),
            Event::EnterNotify(_) | Event::MotionNotify(_) if on_dock => self.use_stage(at)?,
            _ => return Ok(Route::There(at)),
        }
        Ok(Route::Here)
    }

    /// Give every monitor what the settings want there. What is new is drawn by
    /// whoever calls this.
    pub(super) fn arrange_stages(&mut self) -> Result<()> {
        let wanted = [
            self.appearance.panel_everywhere,
            self.appearance.dock_everywhere,
        ];
        let areas = distinct(&self.monitors);
        let (first, rest) = areas.split_first().ok_or("no monitor")?;
        let rest = if wanted == [false; 2] { &[] } else { rest };
        let home = self.home().0;
        let mut others: Vec<_> = std::iter::once((self.stage, self.primary, self.shown))
            .chain(self.others.iter().map(|s| (s.area, s.primary, s.shown)))
            .filter(|stage| !stage.1)
            .collect();
        others.sort_by_key(|stage| rest.iter().position(|area| *area == stage.0));
        let same = |(stage, area): (&(Area, bool, [bool; 2]), &Area)| {
            stage.0 == *area && stage.2 == wanted
        };
        if home == *first && others.len() == rest.len() && others.iter().zip(rest).all(same) {
            return Ok(());
        }
        self.go_home()?;
        self.stage = *first;
        for old in self.others.split_off(rest.len().min(self.others.len())) {
            for window in [
                old.panel_window,
                old.dock_window,
                old.bars[0].edge,
                old.bars[1].edge,
            ] {
                self.conn.destroy_window(window)?;
            }
        }
        for (at, area) in rest.iter().enumerate() {
            if at == self.others.len() {
                let stage = self.new_stage(*area)?;
                self.others.push(stage);
            }
            let stage = &mut self.others[at];
            stage.area = *area;
            stage.shown = wanted;
            self.on(at, |shell| shell.map_bars())?;
        }
        Ok(())
    }

    fn new_stage(&self, area: Area) -> Result<Stage> {
        let (panel_window, dock_window, bars) = windows(&self.conn, self.root, &self.atoms)?;
        let mut view = View::new(area.width, self.scale, self.look).ok_or("invalid screen size")?;
        view.follow(&self.view);
        let dock = Dock::new(self.scale, (1.0, 1.0), Vec::new()).ok_or("invalid screen size")?;
        Ok(Stage {
            area,
            primary: false,
            shown: [false; 2],
            view,
            panel_window,
            dock_area: whole(dock.picture()),
            dock,
            dock_window,
            bars,
        })
    }

    /// Show the windows of this monitor that it shall have.
    pub(super) fn map_bars(&mut self) -> Result<()> {
        let windows = [self.panel_window, self.dock_window];
        for (at, window) in windows.into_iter().enumerate() {
            // The edge comes first, below, so that the bar gets the clicks there.
            for window in [self.bars[at].edge, window] {
                if self.shown[at] {
                    self.conn.map_window(window)?;
                } else {
                    self.conn.unmap_window(window)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn set_clock(&mut self, clock: Clock) -> Result<()> {
        self.on_all(
            |shell| match shell.view.set_clock(&mut shell.fonts, clock.clone()) {
                Some(span) => shell.show_panel(span),
                None => Ok(()),
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mirrored_monitor_needs_no_panel() {
        let area = |x, width| Area {
            x,
            y: 0,
            width,
            height: 768,
        };
        let monitors = [area(0, 1024), area(0, 800), area(1024, 800)];
        assert_eq!(distinct(&monitors), [area(0, 1024), area(1024, 800)]);
    }
}
