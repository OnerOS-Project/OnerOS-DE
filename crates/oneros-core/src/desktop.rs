//! Window management state without a display system.
//!
//! Backends translate events into calls on [`Desktop`], then make the screen
//! match what it reports. `I` is the backend's window identifier.

use crate::geometry::Rect;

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
    pub fullscreen: bool,
    pub minimized: bool,
    pub workspace: usize,
    /// The window this one is a dialog of.
    pub parent: Option<I>,
}

impl<I> Window<I> {
    pub fn new(id: I, floating: Rect, workspace: usize) -> Self {
        Self {
            id,
            floating,
            maximized: false,
            fullscreen: false,
            minimized: false,
            workspace,
            parent: None,
        }
    }
}

/// An unfinished window switch, while the user still holds the modifier key.
#[derive(Debug)]
struct Cycle<I> {
    candidates: Vec<I>,
    index: usize,
}

#[derive(Debug)]
pub struct Desktop<I> {
    /// Least to most recently used.
    windows: Vec<Window<I>>,
    monitors: Vec<Monitor>,
    workspaces: usize,
    workspace: usize,
    active: Option<I>,
    cycle: Option<Cycle<I>>,
}

impl<I: Copy + Eq> Desktop<I> {
    pub fn new(workspaces: usize, monitors: Vec<Monitor>) -> Self {
        Self {
            windows: Vec::new(),
            monitors,
            workspaces: workspaces.max(1),
            workspace: 0,
            active: None,
            cycle: None,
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
        match &self.cycle {
            Some(cycle) => cycle.candidates.get(cycle.index).copied(),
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
        } else {
            window.floating
        })
    }

    /// All windows, bottom to top. Dialogs stay above their parents.
    pub fn stacking(&self) -> Vec<I> {
        let preview = self.cycle.as_ref().and_then(|_| self.highlighted());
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
        if let Some(cycle) = &mut self.cycle {
            cycle.candidates.retain(|&c| c != id);
            cycle.index = cycle.index.min(cycle.candidates.len().saturating_sub(1));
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

    pub fn switch_workspace(&mut self, workspace: usize) {
        if workspace < self.workspaces {
            self.workspace = workspace;
            self.refocus();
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
        self.monitors = monitors;
        for index in 0..self.windows.len() {
            let floating = self.windows[index].floating;
            let on_screen = self
                .monitors
                .iter()
                .any(|m| m.area.contains(floating.center()));
            if !on_screen {
                self.windows[index].floating = floating.fit_into(self.monitor(floating).work);
            }
            // A new panel must not cover title bars.
            let floating = &self.windows[index].floating;
            let top = self.monitor(*floating).work.y;
            let floating = &mut self.windows[index].floating;
            floating.y = floating.y.max(top);
        }
    }

    /// Start or continue switching windows on this workspace, most recently used
    /// first. Minimized windows take part. Returns false if there is no choice.
    pub fn cycle(&mut self, forward: bool) -> bool {
        if self.cycle.is_none() {
            let candidates: Vec<_> = self
                .windows
                .iter()
                .rev()
                .filter(|w| w.workspace == self.workspace)
                .map(|w| w.id)
                .collect();
            // With nothing active, the first step should reach the first window.
            let index = candidates
                .iter()
                .position(|&c| Some(c) == self.active)
                .unwrap_or(candidates.len().saturating_sub(1));
            self.cycle = Some(Cycle { candidates, index });
        }
        let Some(cycle) = &mut self.cycle else {
            return false;
        };
        let count = cycle.candidates.len();
        if count == 0 {
            self.cycle = None;
            return false;
        }
        let step = if forward { 1 } else { count - 1 };
        cycle.index = (cycle.index + step) % count;
        true
    }

    /// Finish switching: go to the candidate, or stay with the active window.
    pub fn end_cycle(&mut self, accept: bool) {
        let candidate = self.highlighted();
        if self.cycle.take().is_some()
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
    fn a_window_added_elsewhere_does_not_take_focus() {
        let mut d = desktop(1);
        d.add(Window::new(2, FLOATING, 99));
        assert_eq!((d.active(), d.workspace()), (Some(1), 0));
        assert_eq!(d.window(2).map(|w| w.workspace), Some(2));
    }

    #[test]
    fn switching_previews_without_changing_the_order() {
        let mut d = desktop(3);
        assert!(d.cycle(true));
        assert_eq!((d.highlighted(), d.active()), (Some(2), Some(3)));
        assert_eq!(d.stacking(), [1, 3, 2]);
        d.cycle(true);
        assert_eq!(d.highlighted(), Some(1));
        d.cycle(true);
        d.cycle(false);
        d.end_cycle(false);
        assert_eq!((d.active(), d.stacking()), (Some(3), vec![1, 2, 3]));
        // Two quick switches return to where the user started.
        for expected in [2, 3] {
            d.cycle(true);
            d.end_cycle(true);
            assert_eq!(d.active(), Some(expected));
        }
    }

    #[test]
    fn switching_reaches_minimized_windows_and_survives_closing() {
        let mut d = desktop(2);
        d.minimize(1);
        d.cycle(true);
        d.end_cycle(true);
        assert_eq!(d.active(), Some(1));
        d.cycle(true);
        d.remove(2);
        d.end_cycle(true);
        assert_eq!(d.active(), Some(1));
        d.minimize(1);
        d.cycle(true);
        d.end_cycle(true);
        assert!(d.visible(1));
        d.remove(1);
        assert!(!d.cycle(true));
        d.end_cycle(true);
        assert_eq!(d.active(), None);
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
}
