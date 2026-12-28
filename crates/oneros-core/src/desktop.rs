//! Window management state without a display system.
//!
//! Backends translate events into calls on [`Desktop`], then make the screen
//! match what it reports. `I` is the backend's window identifier.

use crate::geometry::Rect;
use crate::snap::{Direction, Place, Zone};

/// Dialogs of dialogs deeper than this are treated as if they had no parent.
/// Also protects against applications that declare a cycle.
const MAX_DEPTH: usize = 8;

/// One screen, and the part of it not covered by panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Monitor {
    pub area: Rect,
    pub work: Rect,
}

#[derive(Clone, Debug)]
pub struct Window<I> {
    pub id: I,
    /// Frame position and size when neither maximized nor fullscreen.
    pub floating: Rect,
    pub maximized: bool,
    /// The half or quarter of the monitor that the window fills.
    pub snapped: Option<Zone>,
    pub fullscreen: bool,
    pub minimized: bool,
    pub workspace: usize,
    /// Windows with the same name belong to one application. May be empty.
    pub application: String,
    /// The window this one is a dialog of.
    pub parent: Option<I>,
}

impl<I> Window<I> {
    pub fn new(id: I, floating: Rect, workspace: usize) -> Self {
        Self {
            id,
            floating,
            maximized: false,
            snapped: None,
            fullscreen: false,
            minimized: false,
            workspace,
            application: String::new(),
            parent: None,
        }
    }

    /// Whether both belong to one application.
    fn is_with(&self, other: &Self) -> bool
    where
        I: Eq,
    {
        let named = !self.application.is_empty();
        self.id == other.id || (named && self.application == other.application)
    }
}

/// What a window switch goes through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    /// One window for each application.
    Applications,
    /// The windows of one application.
    Windows,
}

/// An unfinished window switch, while the user still holds the modifier key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Switching<I> {
    pub kind: Switch,
    /// Whether windows of all workspaces take part.
    everywhere: bool,
    pub candidates: Vec<I>,
    pub index: usize,
}

#[derive(Debug)]
pub struct Desktop<I> {
    /// Least to most recently used.
    windows: Vec<Window<I>>,
    monitors: Vec<Monitor>,
    workspaces: usize,
    workspace: usize,
    active: Option<I>,
    switching: Option<Switching<I>>,
    /// Minimized all at once, to be brought back together.
    hidden: Vec<I>,
}

impl<I: Copy + Eq> Desktop<I> {
    pub fn new(workspaces: usize, monitors: Vec<Monitor>) -> Self {
        Self {
            windows: Vec::new(),
            monitors,
            workspaces: workspaces.max(1),
            workspace: 0,
            active: None,
            switching: None,
            hidden: Vec::new(),
        }
    }

    pub fn workspaces(&self) -> usize {
        self.workspaces
    }

    pub fn workspace(&self) -> usize {
        self.workspace
    }

    pub fn active(&self) -> Option<I> {
        self.active
    }

    /// The window to show as active: during a switch, the current candidate.
    pub fn highlighted(&self) -> Option<I> {
        match &self.switching {
            Some(switching) => switching.candidates.get(switching.index).copied(),
            None => self.active,
        }
    }

    pub fn window(&self, id: I) -> Option<&Window<I>> {
        self.windows.iter().find(|w| w.id == id)
    }

    fn window_mut(&mut self, id: I) -> Option<&mut Window<I>> {
        self.windows.iter_mut().find(|w| w.id == id)
    }

    pub fn windows(&self) -> impl Iterator<Item = &Window<I>> {
        self.windows.iter()
    }

    /// The window and the windows it is a dialog of, nearest first.
    fn ancestry(&self, id: I) -> Vec<I> {
        let mut chain = vec![id];
        let mut next = self.window(id).and_then(|w| w.parent);
        while let Some(parent) = next.and_then(|p| self.window(p)) {
            if chain.contains(&parent.id) || chain.len() > MAX_DEPTH {
                break;
            }
            chain.push(parent.id);
            next = parent.parent;
        }
        chain
    }

    /// A window together with everything it is a dialog of and all their dialogs.
    fn group(&self, id: I) -> Vec<I> {
        let root = self.ancestry(id).last().copied();
        self.windows
            .iter()
            .map(|w| w.id)
            .filter(|&w| self.ancestry(w).last().copied() == root)
            .collect()
    }

    /// Whether the window should be on screen.
    pub fn visible(&self, id: I) -> bool {
        self.window(id)
            .is_some_and(|w| w.workspace == self.workspace)
            && self
                .ancestry(id)
                .into_iter()
                .all(|w| self.window(w).is_some_and(|w| !w.minimized))
    }

    /// The monitor that holds the centre of `rect`, or else the first one.
    pub fn monitor(&self, rect: Rect) -> Monitor {
        let fallback = Monitor {
            area: rect,
            work: rect,
        };
        self.monitors
            .iter()
            .find(|m| m.area.contains(rect.center()))
            .or(self.monitors.first())
            .copied()
            .unwrap_or(fallback)
    }

    /// Current frame position and size.
    pub fn geometry(&self, id: I) -> Option<Rect> {
        let window = self.window(id)?;
        Some(if window.fullscreen {
            self.monitor(window.floating).area
        } else if window.maximized {
            self.monitor(window.floating).work
        } else if let Some(zone) = window.snapped {
            zone.area(self.monitor(window.floating).work)
        } else {
            window.floating
        })
    }

    /// All windows, bottom to top. Dialogs stay above their parents.
    pub fn stacking(&self) -> Vec<I> {
        let preview = self.switching.as_ref().and_then(|_| self.highlighted());
        let recency = |id: I| {
            if preview == Some(id) {
                return self.windows.len();
            }
            self.windows.iter().position(|w| w.id == id).unwrap_or(0)
        };
        let mut keyed: Vec<_> = self
            .windows
            .iter()
            .map(|w| {
                let group = self.group(w.id).into_iter().map(recency).max();
                ((group, self.ancestry(w.id).len(), recency(w.id)), w.id)
            })
            .collect();
        keyed.sort_by_key(|(key, _)| *key);
        keyed.into_iter().map(|(_, id)| id).collect()
    }

    /// Whether a visible window reaches into `area`.
    pub fn is_needed(&self, area: Rect) -> bool {
        let mut windows = self.windows.iter().filter(|w| self.visible(w.id));
        windows.any(|w| self.geometry(w.id).is_some_and(|r| r.intersects(area)))
    }

    /// Visible windows that lie completely behind another one, so that nothing
    /// of them can be seen. `solid` tells which windows hide what is behind.
    pub fn covered(&self, solid: impl Fn(I) -> bool) -> Vec<I> {
        let mut covered = Vec::new();
        let mut above: Vec<Rect> = Vec::new();
        for id in self.stacking().into_iter().rev() {
            let Some(area) = self.geometry(id).filter(|_| self.visible(id)) else {
                continue;
            };
            if above.iter().any(|other| area.is_in(*other)) {
                covered.push(id);
            } else if solid(id) {
                above.push(area);
            }
        }
        covered
    }

    /// Whether the window belongs above panels: it is fullscreen, or a dialog
    /// of a fullscreen window, and the user is working with it.
    pub fn above_panels(&self, id: I) -> bool {
        let Some(active) = self.highlighted() else {
            return false;
        };
        self.group(active).contains(&id)
            && self
                .ancestry(id)
                .into_iter()
                .any(|w| self.window(w).is_some_and(|w| w.fullscreen))
    }

    /// Add a window. It becomes active if it is visible.
    pub fn add(&mut self, mut window: Window<I>) {
        if self.window(window.id).is_some() {
            return;
        }
        window.workspace = window.workspace.min(self.workspaces - 1);
        let id = window.id;
        self.windows.push(window);
        if self.visible(id) {
            self.active = Some(id);
        }
    }

    pub fn remove(&mut self, id: I) {
        // Closing a dialog returns to its parent rather than to the last window.
        let parent = self.window(id).and_then(|w| w.parent);
        self.windows.retain(|w| w.id != id);
        if let Some(switching) = &mut self.switching {
            switching.candidates.retain(|&c| c != id);
            let last = switching.candidates.len().saturating_sub(1);
            switching.index = switching.index.min(last);
        }
        if self.active == Some(id) {
            self.active = parent.filter(|&p| self.visible(p));
            self.refocus();
        }
    }

    /// Keep the active window valid: if it is gone or hidden, take the most
    /// recently used visible one.
    fn refocus(&mut self) {
        if !self.active.is_some_and(|id| self.visible(id)) {
            self.active = self
                .windows
                .iter()
                .rev()
                .map(|w| w.id)
                .find(|&id| self.visible(id));
        }
    }

    /// Bring a window to the user, from another workspace or minimized if needed.
    pub fn activate(&mut self, id: I) {
        let Some(workspace) = self.window(id).map(|w| w.workspace) else {
            return;
        };
        for ancestor in self.ancestry(id) {
            if let Some(window) = self.window_mut(ancestor) {
                window.minimized = false;
            }
        }
        self.workspace = workspace;
        if let Some(index) = self.windows.iter().position(|w| w.id == id) {
            let window = self.windows.remove(index);
            self.windows.push(window);
        }
        self.active = Some(id);
    }

    pub fn set_parent(&mut self, id: I, parent: Option<I>) {
        if let Some(window) = self.window_mut(id) {
            window.parent = parent;
        }
    }

    pub fn set_floating(&mut self, id: I, rect: Rect) {
        if let Some(window) = self.window_mut(id) {
            window.floating = rect;
        }
    }

    pub fn set_maximized(&mut self, id: I, maximized: bool) {
        if let Some(window) = self.window_mut(id) {
            window.maximized = maximized;
            window.snapped = None;
        }
    }

    pub fn set_application(&mut self, id: I, name: String) {
        if let Some(window) = self.window_mut(id) {
            window.application = name;
        }
    }

    /// Where a window is, for [`Self::move_to`].
    fn place(window: &Window<I>) -> Place {
        match window.snapped {
            _ if window.maximized => Place::Maximized,
            Some(zone) => Place::Zone(zone),
            None => Place::Free,
        }
    }

    /// Move a window with an arrow key: to a half or quarter of the monitor,
    /// over all of it, back, or out of sight.
    pub fn snap(&mut self, id: I, direction: Direction) {
        if let Some(window) = self.window(id) {
            let place = Self::place(window).toward(direction);
            self.move_to(id, place);
        }
    }

    /// The half beside a window that fills the other one, and where it is,
    /// unless a window is there already.
    pub fn free_half(&self, id: I) -> Option<(Zone, Rect)> {
        let window = self.window(id)?;
        let free = window.snapped?.opposite()?;
        let monitor = self.monitor(window.floating);
        let taken = |other: &Window<I>| {
            self.visible(other.id)
                && !other.maximized
                && other.snapped.is_some_and(|z| z.is_left() == free.is_left())
                && self.monitor(other.floating) == monitor
        };
        let offered = self.visible(id) && !self.windows.iter().any(taken);
        offered.then(|| (free, free.area(monitor.work)))
    }

    /// Windows that could fill the half beside this one, the one used last
    /// first. Dialogs stay with their windows.
    pub fn could_fill(&self, beside: I) -> Vec<I> {
        let fits = |w: &&Window<I>| {
            w.id != beside && w.workspace == self.workspace && w.parent.is_none() && !w.fullscreen
        };
        self.windows
            .iter()
            .rev()
            .filter(fits)
            .map(|w| w.id)
            .collect()
    }

    pub fn move_to(&mut self, id: I, place: Place) {
        if place == Place::Minimized {
            return self.minimize(id);
        }
        self.set_maximized(id, place == Place::Maximized);
        if let (Place::Zone(zone), Some(window)) = (place, self.window_mut(id)) {
            window.snapped = Some(zone);
        }
    }

    pub fn set_fullscreen(&mut self, id: I, fullscreen: bool) {
        if let Some(window) = self.window_mut(id) {
            window.fullscreen = fullscreen;
        }
    }

    pub fn minimize(&mut self, id: I) {
        if let Some(window) = self.window_mut(id) {
            window.minimized = true;
        }
        self.refocus();
    }

    /// Minimize all windows of the workspace, except one if wanted.
    pub fn minimize_all(&mut self, except: Option<I>) {
        let family = except.map(|id| self.ancestry(id)).unwrap_or_default();
        let ids: Vec<I> = self.windows.iter().map(|w| w.id).collect();
        let gone: Vec<I> = ids
            .into_iter()
            .filter(|id| self.visible(*id) && !family.contains(id))
            .collect();
        if gone.is_empty() {
            return;
        }
        for id in &gone {
            if let Some(window) = self.window_mut(*id) {
                window.minimized = true;
            }
        }
        self.hidden = gone;
        self.refocus();
    }

    /// Bring back what was minimized at once, unless something else happened to
    /// it. Returns whether there was anything.
    pub fn restore_all(&mut self) -> bool {
        let workspace = self.workspace;
        let mut back = false;
        for id in std::mem::take(&mut self.hidden) {
            if let Some(window) = self.window_mut(id)
                && window.minimized
                && window.workspace == workspace
            {
                window.minimized = false;
                back = true;
            }
        }
        self.refocus();
        back
    }

    /// Show the desktop, or the windows again.
    pub fn toggle_desktop(&mut self) {
        if self.windows.iter().any(|w| self.visible(w.id)) {
            self.minimize_all(None);
        } else {
            self.restore_all();
        }
    }

    pub fn switch_workspace(&mut self, workspace: usize) {
        if workspace < self.workspaces {
            self.workspace = workspace;
            self.refocus();
        }
    }

    /// Go to the next workspace or the one before, and take the active window
    /// along if wanted.
    pub fn go_beside(&mut self, forward: bool, carry: bool) {
        let next = self
            .workspace
            .checked_add_signed(if forward { 1 } else { -1 });
        let Some(next) = next.filter(|next| *next < self.workspaces) else {
            return;
        };
        let carried = self.active().filter(|_| carry);
        if let Some(window) = carried {
            self.send_to_workspace(window, next);
        }
        self.switch_workspace(next);
        if let Some(window) = carried {
            self.activate(window);
        }
    }

    /// Move a window and its dialogs to another workspace.
    pub fn send_to_workspace(&mut self, id: I, workspace: usize) {
        if workspace >= self.workspaces {
            return;
        }
        for member in self.group(id) {
            if let Some(window) = self.window_mut(member) {
                window.workspace = workspace;
            }
        }
        self.refocus();
    }

    /// Replace the monitors, and bring back windows that would be out of reach.
    pub fn set_monitors(&mut self, monitors: Vec<Monitor>) {
        if monitors.is_empty() {
            return;
        }
        let before = std::mem::replace(&mut self.monitors, monitors);
        for index in 0..self.windows.len() {
            let floating = self.windows[index].floating;
            let inside = |monitors: &[Monitor]| {
                let areas = monitors.iter().map(|monitor| monitor.area);
                areas.into_iter().any(|area| floating.is_in(area))
            };
            // Only one that was moved over an edge on purpose may stay there.
            let cut = inside(&before) && !inside(&self.monitors);
            let on_screen = self
                .monitors
                .iter()
                .any(|m| m.area.contains(floating.center()));
            if cut || !on_screen {
                self.windows[index].floating = floating.fit_into(self.monitor(floating).work);
            }
            // A new panel must not cover title bars.
            let floating = &self.windows[index].floating;
            let top = self.monitor(*floating).work.y;
            let floating = &mut self.windows[index].floating;
            floating.y = floating.y.max(top);
        }
    }

    /// The windows of one kind of switch, most recently used first. Minimized
    /// windows take part. `of` is a window of the application in question.
    fn candidates(&self, kind: Switch, everywhere: bool, of: Option<I>) -> Vec<I> {
        let here = |w: &&Window<I>| everywhere || w.workspace == self.workspace;
        let windows: Vec<_> = self.windows.iter().rev().filter(here).collect();
        match kind {
            Switch::Windows => {
                let Some(of) = of
                    .and_then(|id| self.window(id))
                    .or(windows.first().copied())
                else {
                    return Vec::new();
                };
                let same = windows.into_iter().filter(|w| w.is_with(of));
                same.map(|w| w.id).collect()
            }
            Switch::Applications => {
                let mut fronts: Vec<&Window<I>> = Vec::new();
                for window in windows {
                    let known = fronts.iter_mut().find(|front| front.is_with(window));
                    match known {
                        // One that can be seen represents its application better.
                        Some(front) if front.minimized && !window.minimized => *front = window,
                        Some(_) => {}
                        None => fronts.push(window),
                    }
                }
                fronts.into_iter().map(|w| w.id).collect()
            }
        }
    }

    /// Start switching. Returns false if there is no choice.
    pub fn start_switching(&mut self, kind: Switch, everywhere: bool, forward: bool) -> bool {
        let candidates = self.candidates(kind, everywhere, self.active);
        let active = self.active.and_then(|id| self.window(id));
        let is_active = |id: &I| {
            let window = self.window(*id);
            match kind {
                Switch::Windows => Some(*id) == self.active,
                Switch::Applications => {
                    window.is_some_and(|w| active.is_some_and(|active| active.is_with(w)))
                }
            }
        };
        // With nothing active, the first step should reach the first window.
        let last = candidates.len().saturating_sub(1);
        let index = candidates.iter().position(is_active).unwrap_or(last);
        if candidates.is_empty() {
            return false;
        }
        self.switching = Some(Switching {
            kind,
            everywhere,
            candidates,
            index,
        });
        self.step(forward);
        true
    }

    pub fn switching(&self) -> Option<&Switching<I>> {
        self.switching.as_ref()
    }

    /// Go to the next or previous candidate.
    pub fn step(&mut self, forward: bool) {
        if let Some(switching) = &mut self.switching {
            let count = switching.candidates.len().max(1);
            let step = if forward { 1 } else { count - 1 };
            switching.index = (switching.index + step) % count;
        }
    }

    /// Go from an application to its windows, or back.
    pub fn switch_to(&mut self, kind: Switch) {
        let Some(old) = self.switching.as_ref().filter(|s| s.kind != kind) else {
            return;
        };
        let (everywhere, chosen) = (old.everywhere, self.highlighted());
        let candidates = self.candidates(kind, everywhere, chosen);
        let chosen = chosen.and_then(|id| self.window(id));
        let belongs = |id: &I| {
            let window = self.window(*id);
            window.is_some_and(|w| chosen.is_some_and(|chosen| chosen.is_with(w)))
        };
        let index = candidates.iter().position(belongs).unwrap_or(0);
        self.switching = Some(Switching {
            kind,
            everywhere,
            candidates,
            index,
        });
    }

    /// Finish switching: go to the candidate, or stay with the active window.
    pub fn end_switching(&mut self, accept: bool) {
        let candidate = self.highlighted();
        if self.switching.take().is_some()
            && accept
            && let Some(id) = candidate
        {
            self.activate(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect::new(0, 0, 1000, 800);
    const WORK: Rect = Rect::new(0, 32, 1000, 720);
    const FLOATING: Rect = Rect::new(100, 100, 300, 200);

    /// A desktop with windows 1..=count on the first of three workspaces.
    fn desktop(count: u32) -> Desktop<u32> {
        let monitor = Monitor {
            area: AREA,
            work: WORK,
        };
        let mut desktop = Desktop::new(3, vec![monitor]);
        for id in 1..=count {
            desktop.add(Window::new(id, FLOATING, 0));
        }
        desktop
    }

    fn with_dialog(count: u32, dialog: u32, parent: u32) -> Desktop<u32> {
        let mut d = desktop(count);
        d.add(Window {
            parent: Some(parent),
            ..Window::new(dialog, FLOATING, 0)
        });
        d
    }

    #[test]
    fn new_and_activated_windows_come_to_the_top() {
        let mut d = desktop(3);
        assert_eq!((d.active(), d.stacking()), (Some(3), vec![1, 2, 3]));
        d.activate(1);
        assert_eq!((d.active(), d.stacking()), (Some(1), vec![2, 3, 1]));
        d.remove(1);
        assert_eq!(d.active(), Some(3));
    }

    #[test]
    fn maximized_and_fullscreen_keep_the_floating_size() {
        let mut d = desktop(1);
        d.set_maximized(1, true);
        assert_eq!(d.geometry(1), Some(WORK));
        d.set_fullscreen(1, true);
        assert_eq!(d.geometry(1), Some(AREA));
        assert!(d.above_panels(1));
        d.set_fullscreen(1, false);
        assert_eq!(d.geometry(1), Some(WORK));
        d.set_maximized(1, false);
        assert_eq!(d.geometry(1), Some(FLOATING));
    }

    #[test]
    fn fullscreen_goes_below_panels_when_another_window_is_active() {
        let mut d = desktop(2);
        d.set_fullscreen(1, true);
        assert!(!d.above_panels(1));
        d.activate(1);
        assert!(d.above_panels(1) && !d.above_panels(2));
    }

    #[test]
    fn the_desktop_can_be_shown_and_left() {
        let mut d = desktop(3);
        let before = (d.active(), d.stacking());
        d.toggle_desktop();
        assert!((1..=3).all(|id| !d.visible(id)));
        assert_eq!(d.active(), None);
        d.toggle_desktop();
        assert_eq!((d.active(), d.stacking()), before);
        d.minimize_all(Some(3));
        assert!(d.visible(3) && !d.visible(1) && !d.visible(2));
        d.remove(1);
        assert!(d.restore_all() && d.visible(2));
        assert!(!d.restore_all());
    }

    #[test]
    fn minimizing_moves_focus_and_activating_restores() {
        let mut d = desktop(2);
        d.minimize(2);
        assert!(!d.visible(2));
        assert_eq!(d.active(), Some(1));
        d.minimize(1);
        assert_eq!(d.active(), None);
        d.activate(2);
        assert!(d.visible(2));
        assert_eq!(d.active(), Some(2));
    }

    #[test]
    fn dialogs_stay_above_their_parent_but_do_not_steal_focus() {
        let mut d = with_dialog(2, 9, 1);
        assert_eq!(d.stacking(), [2, 1, 9]);
        d.activate(1);
        assert_eq!((d.active(), d.stacking()), (Some(1), vec![2, 1, 9]));
        d.activate(2);
        assert_eq!(d.stacking(), [1, 9, 2]);
    }

    #[test]
    fn dialogs_follow_their_parent() {
        let mut d = with_dialog(2, 9, 1);
        d.minimize(1);
        assert!(!d.visible(9));
        assert_eq!(d.active(), Some(2));
        d.activate(9);
        assert!(d.visible(1) && d.visible(9));
        d.send_to_workspace(9, 1);
        assert!(!d.visible(1) && !d.visible(9));
        d.activate(9);
        d.remove(9);
        assert_eq!(d.active(), Some(1));
    }

    #[test]
    fn parent_cycles_are_harmless() {
        let mut d = desktop(2);
        d.set_parent(1, Some(2));
        d.set_parent(2, Some(1));
        assert_eq!(d.stacking().len(), 2);
        d.set_parent(1, Some(1));
        d.minimize(1);
        d.activate(1);
        assert!(d.visible(1));
    }

    #[test]
    fn workspaces_remember_their_windows() {
        let mut d = desktop(2);
        d.switch_workspace(1);
        assert_eq!(d.active(), None);
        d.add(Window::new(3, FLOATING, 1));
        d.switch_workspace(0);
        assert_eq!(d.active(), Some(2));
        d.send_to_workspace(2, 1);
        assert_eq!(d.active(), Some(1));
        d.activate(2);
        assert_eq!((d.workspace(), d.active()), (1, Some(2)));
        d.switch_workspace(99);
        d.send_to_workspace(2, 99);
        assert_eq!(d.workspace(), 1);
        assert!(d.visible(2));
    }

    #[test]
    fn windows_come_along_to_the_workspace_beside() {
        let mut d = desktop(2);
        d.go_beside(false, true);
        assert_eq!((d.workspace(), d.active()), (0, Some(2)));
        d.go_beside(true, true);
        assert_eq!((d.workspace(), d.active()), (1, Some(2)));
        d.go_beside(false, false);
        assert_eq!((d.workspace(), d.active()), (0, Some(1)));
        for _ in 0..9 {
            d.go_beside(true, false);
        }
        assert_eq!(d.workspace(), d.workspaces() - 1);
        d.go_beside(false, true);
        assert_eq!(d.workspace(), d.workspaces() - 2);
    }

    #[test]
    fn a_window_added_elsewhere_does_not_take_focus() {
        let mut d = desktop(1);
        d.add(Window::new(2, FLOATING, 99));
        assert_eq!((d.active(), d.workspace()), (Some(1), 0));
        assert_eq!(d.window(2).map(|w| w.workspace), Some(2));
    }

    /// Every window is an application of its own, unless named.
    fn switch(d: &mut Desktop<u32>, kind: Switch, steps: usize) -> Option<u32> {
        assert!(d.start_switching(kind, false, true));
        (1..steps).for_each(|_| d.step(true));
        let chosen = d.highlighted();
        d.end_switching(true);
        chosen
    }

    #[test]
    fn switching_previews_without_changing_the_order() {
        let mut d = desktop(3);
        assert!(d.start_switching(Switch::Applications, false, true));
        assert_eq!((d.highlighted(), d.active()), (Some(2), Some(3)));
        assert_eq!(d.stacking(), [1, 3, 2]);
        d.step(true);
        assert_eq!(d.highlighted(), Some(1));
        d.step(true);
        d.step(false);
        d.end_switching(false);
        assert_eq!((d.active(), d.stacking()), (Some(3), vec![1, 2, 3]));
        // Two quick switches return to where the user started.
        for expected in [2, 3] {
            assert_eq!(switch(&mut d, Switch::Applications, 1), Some(expected));
            assert_eq!(d.active(), Some(expected));
        }
    }

    #[test]
    fn switching_reaches_minimized_windows_and_survives_closing() {
        let mut d = desktop(2);
        d.minimize(1);
        assert_eq!(switch(&mut d, Switch::Applications, 1), Some(1));
        d.start_switching(Switch::Applications, false, true);
        d.remove(2);
        d.end_switching(true);
        assert_eq!(d.active(), Some(1));
        d.minimize(1);
        switch(&mut d, Switch::Applications, 1);
        assert!(d.visible(1));
        d.start_switching(Switch::Windows, false, true);
        d.remove(1);
        d.step(true);
        d.switch_to(Switch::Applications);
        d.end_switching(true);
        assert!(!d.start_switching(Switch::Applications, false, true));
        assert!(!d.start_switching(Switch::Windows, false, true));
        assert_eq!(d.active(), None);
    }

    #[test]
    fn applications_and_their_windows_are_switched_apart() {
        let mut d = desktop(5);
        for (id, name) in [(1, "web"), (2, "files"), (3, "web"), (4, "files")] {
            d.set_application(id, name.to_owned());
        }
        // Used last to first: 5 without a name, 4 files, 3 web, 2 files, 1 web.
        d.start_switching(Switch::Applications, false, true);
        let candidates = |d: &Desktop<u32>| d.switching().unwrap().candidates.clone();
        assert_eq!(candidates(&d), [5, 4, 3]);
        d.step(true);
        d.switch_to(Switch::Windows);
        assert_eq!((candidates(&d), d.highlighted()), (vec![3, 1], Some(3)));
        d.switch_to(Switch::Applications);
        assert_eq!(d.highlighted(), Some(3));
        d.switch_to(Switch::Windows);
        d.step(true);
        d.end_switching(true);
        assert_eq!(d.active(), Some(1));
        // Now the other window of the same application.
        assert_eq!(switch(&mut d, Switch::Windows, 1), Some(3));
        assert_eq!(switch(&mut d, Switch::Windows, 2), Some(3));
        // A window that can be seen comes before one that cannot.
        d.minimize(4);
        d.start_switching(Switch::Applications, false, true);
        assert_eq!(candidates(&d), [3, 5, 2]);
    }

    #[test]
    fn switching_stays_on_the_workspace_unless_told_otherwise() {
        let mut d = desktop(3);
        d.send_to_workspace(2, 1);
        d.start_switching(Switch::Applications, false, true);
        assert_eq!(d.switching().map(|s| s.candidates.len()), Some(2));
        d.end_switching(false);
        d.start_switching(Switch::Applications, true, true);
        assert_eq!(d.highlighted(), Some(2));
        d.end_switching(true);
        assert_eq!((d.workspace(), d.active()), (1, Some(2)));
    }

    #[test]
    fn visible_windows_need_a_place() {
        let mut d = desktop(1);
        let place = Rect::new(FLOATING.right() - 1, FLOATING.y, 50, 5);
        assert!(d.is_needed(place));
        assert!(!d.is_needed(Rect::new(FLOATING.right(), FLOATING.y, 50, 5)));
        d.minimize(1);
        assert!(!d.is_needed(place));
    }

    #[test]
    fn windows_behind_others_are_covered() {
        let mut d = desktop(3);
        let small = Rect::new(FLOATING.x + 5, FLOATING.y + 5, 20, 20);
        d.set_floating(1, small);
        d.set_floating(2, Rect::new(small.x, small.y, 30, 10));
        assert_eq!(d.covered(|_| true), [2, 1]);
        assert!(d.covered(|id| id != 3).is_empty());
        d.minimize(3);
        assert!(d.covered(|_| true).is_empty());
        d.set_maximized(2, true);
        assert_eq!(d.covered(|_| true), [1]);
        d.activate(1);
        assert!(d.covered(|_| true).is_empty());
    }

    #[test]
    fn the_free_half_is_offered_once() {
        let mut d = desktop(3);
        assert_eq!(d.free_half(1), None);
        d.move_to(1, Place::Zone(Zone::Left));
        let right = (Zone::Right, Zone::Right.area(WORK));
        assert_eq!(d.free_half(1), Some(right));
        assert_eq!(d.could_fill(1), [3, 2]);
        d.set_parent(3, Some(2));
        assert_eq!(d.could_fill(1), [2]);
        // Also a quarter takes the half.
        d.move_to(2, Place::Zone(Zone::TopRight));
        assert_eq!(d.free_half(1), None);
        d.minimize(2);
        assert_eq!(d.free_half(1), Some(right));
        assert_eq!(d.could_fill(1), [2]);
        d.move_to(1, Place::Maximized);
        assert_eq!(d.free_half(1), None);
    }

    #[test]
    fn snapped_windows_fill_their_part_and_come_back() {
        let mut d = desktop(1);
        d.snap(1, Direction::Left);
        let half = d.geometry(1).unwrap();
        assert!(half.x > WORK.x && half.right() < WORK.width / 2);
        assert_eq!(half, Zone::Left.area(WORK));
        d.snap(1, Direction::Up);
        assert_eq!(d.window(1).unwrap().snapped, Some(Zone::TopLeft));
        d.snap(1, Direction::Up);
        assert_eq!(d.geometry(1), Some(WORK));
        d.snap(1, Direction::Down);
        assert_eq!(d.geometry(1), Some(FLOATING));
        d.snap(1, Direction::Down);
        assert!(!d.visible(1));
    }

    #[test]
    fn windows_return_when_a_monitor_disappears() {
        let mut d = desktop(1);
        let monitor = |x| Monitor {
            area: Rect::new(x, 0, 1000, 800),
            work: Rect::new(x, 0, 1000, 800),
        };
        d.set_monitors(vec![monitor(0), monitor(1000)]);
        d.set_floating(1, Rect::new(1500, 100, 300, 200));
        d.set_maximized(1, true);
        assert_eq!(d.geometry(1), Some(monitor(1000).work));
        d.set_monitors(vec![monitor(0)]);
        d.set_maximized(1, false);
        assert_eq!(d.geometry(1), Some(Rect::new(700, 100, 300, 200)));
        d.set_monitors(Vec::new());
        assert_eq!(d.monitor(FLOATING), monitor(0));
    }

    #[test]
    fn a_smaller_monitor_does_not_cut_windows_off() {
        let mut d = desktop(2);
        let monitor = |width, height| Monitor {
            area: Rect::new(0, 0, width, height),
            work: Rect::new(0, 40, width, height - 40),
        };
        d.set_monitors(vec![monitor(1280, 800)]);
        d.set_floating(1, Rect::new(150, 50, 980, 680));
        // Over the edge on purpose.
        let aside = Rect::new(-100, 100, 400, 300);
        d.set_floating(2, aside);
        d.set_monitors(vec![monitor(1024, 768)]);
        assert_eq!(d.geometry(1), Some(Rect::new(44, 50, 980, 680)));
        d.set_monitors(vec![monitor(800, 600)]);
        assert_eq!(d.geometry(1), Some(Rect::new(0, 40, 800, 560)));
        assert_eq!(d.geometry(2), Some(aside));
    }
}
