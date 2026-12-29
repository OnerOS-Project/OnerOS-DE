//! The floating dock: one icon per application.

use oneros_draw::{Fonts, Icon, Painter, Pixmap};
use oneros_x11::Backdrop;

use crate::apps::App;
use oneros_icons::Face;
use oneros_ui::look::{Look, SOFT, TEXT};

/// Space between the dock and the edge of the screen.
pub const GAP: f32 = 8.0;
const PADDING: f32 = 9.0;
const SEPARATOR: f32 = 13.0;
pub const RADIUS: f32 = 12.0;

/// A window as the dock sees it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Task {
    pub window: u32,
    pub class: String,
    pub workspace: u32,
    pub hidden: bool,
    pub active: bool,
}

/// Windows on all workspaces say so with this number.
const EVERYWHERE: u32 = u32::MAX;

/// Those on this workspace.
pub fn here(tasks: &[Task], workspace: u32) -> Vec<Task> {
    let here = |task: &&Task| [workspace, EVERYWHERE].contains(&task.workspace);
    tasks.iter().filter(here).cloned().collect()
}

/// One application in the dock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Index of the application. Unknown programs have none.
    pub app: Option<usize>,
    pub face: Face,
    pub tasks: Vec<Task>,
}

impl Item {
    pub fn active(&self) -> bool {
        self.tasks.iter().any(|task| task.active)
    }

    /// The window that a click should go to, unless the application is active
    /// with its only window.
    pub fn next(&self) -> Option<&Task> {
        let active = self.tasks.iter().position(|task| task.active);
        let start = active.map_or(0, |index| index + 1);
        self.tasks[start..]
            .iter()
            .chain(&self.tasks[..start])
            .next()
    }
}

/// The docked applications, then others with open windows in opening order.
pub fn items(apps: &[App], docked: &[usize], tasks: &[Task]) -> Vec<Item> {
    let known = |app: usize| Item {
        app: Some(app),
        face: apps[app].face(),
        tasks: Vec::new(),
    };
    let mut items: Vec<Item> = docked.iter().map(|app| known(*app)).collect();
    for task in tasks {
        let named = |app: &usize| apps[*app].entry.is_named(&task.class);
        let owns = |app: &usize| apps[*app].entry.owns(&task.class);
        let mut all = docked.iter().copied().chain(0..apps.len());
        let owner = all.clone().find(named).or_else(|| all.find(owns));
        let same = |item: &&mut Item| match owner {
            Some(_) => item.app == owner,
            None => item.app.is_none() && item.tasks.iter().any(|t| t.class == task.class),
        };
        if let Some(item) = items.iter_mut().find(same) {
            item.tasks.push(task.clone());
        } else {
            let mut item = owner.map_or_else(
                || Item {
                    app: None,
                    face: Face::letter(&task.class),
                    tasks: Vec::new(),
                },
                known,
            );
            item.tasks.push(task.clone());
            items.push(item);
        }
    }
    items
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Launcher,
    Item(usize),
    /// The notifications.
    Bell,
}

pub struct Dock {
    painter: Painter,
    scale: f32,
    /// Size of a button.
    button: f32,
    items: Vec<Item>,
    pub hover: Option<Target>,
    /// How far icons have risen towards the pointer, 0 to 1. Others are at rest.
    pub raised: Vec<(Target, f32)>,
    /// How much larger an icon gets that has risen, as a share of its size.
    pub zoom: f32,
    pub menu_open: bool,
    /// Some notifications are new, or all of them are on display.
    pub unread: bool,
    /// Do not disturb: the button shows the same icon as its switch.
    pub quiet: bool,
    pub bell_open: bool,
    /// Application that is being dragged, and its left edge.
    pub dragged: Option<(usize, f32)>,
}

impl Dock {
    /// For a screen of this logical size.
    pub fn new(scale: f32, screen: (f32, f32), mut items: Vec<Item>) -> Option<Self> {
        let button = if screen.0 <= 800.0 || screen.1 <= 600.0 {
            38.0
        } else {
            44.0
        };
        // What does not fit is left out; it is still in the window list.
        let room = screen.0 - 2.0 * GAP - 2.0 * PADDING - 2.0 * (button + SEPARATOR);
        items.truncate((room / (button + 2.0)).max(0.0) as usize);
        let width = 2.0 * (PADDING + button) + SEPARATOR + Self::items_width(button, items.len());
        let size = |v: f32| (v * scale).round() as u32;
        Some(Self {
            painter: Painter::new(scale, (size(width), size(button + 6.0)))?,
            scale,
            button,
            items,
            hover: None,
            raised: Vec::new(),
            zoom: 0.2,
            menu_open: false,
            unread: false,
            quiet: false,
            bell_open: false,
            dragged: None,
        })
    }

    fn items_width(button: f32, count: usize) -> f32 {
        if count == 0 {
            0.0
        } else {
            SEPARATOR + count as f32 * (button + 2.0) - 2.0
        }
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn picture(&self) -> &Pixmap {
        self.painter.pixmap()
    }

    /// Left edge of an item.
    fn left(&self, index: usize) -> f32 {
        PADDING + self.button + SEPARATOR + index as f32 * (self.button + 2.0)
    }

    /// Left edge of the bell.
    fn bell_left(&self) -> f32 {
        PADDING + self.button + Self::items_width(self.button, self.items.len()) + SEPARATOR
    }

    /// Middle of the bell in device pixels.
    pub fn bell(&self) -> i32 {
        ((self.bell_left() + self.button / 2.0) * self.scale) as i32
    }

    /// Middle of an item in device pixels.
    pub fn middle(&self, index: usize) -> i32 {
        ((self.left(index) + self.button / 2.0) * self.scale) as i32
    }

    /// Left edge of an item in logical pixels, and the pointer relative to it.
    pub fn grip(&self, index: usize, x: i16) -> f32 {
        f32::from(x) / self.scale - self.left(index)
    }

    /// Drag an application so that its left edge lies here. Returns the position
    /// among the items that it is over.
    pub fn drag(&mut self, app: usize, x: i16, grip: f32) -> usize {
        let last = self.items.len().saturating_sub(1);
        let left = (f32::from(x) / self.scale - grip).clamp(self.left(0), self.left(last));
        self.dragged = Some((app, left));
        let step = self.button + 2.0;
        (((left - self.left(0)) / step).round() as usize).min(last)
    }

    /// What is at this device pixel.
    pub fn target(&self, x: i16) -> Option<Target> {
        let x = f32::from(x) / self.scale;
        let within = |left: f32| (left..left + self.button).contains(&x);
        if within(PADDING) {
            return Some(Target::Launcher);
        }
        if within(self.bell_left()) {
            return Some(Target::Bell);
        }
        (0..self.items.len())
            .find(|index| within(self.left(*index)))
            .map(Target::Item)
    }

    /// Let the icon below the pointer rise and the others sink, for this share of
    /// the whole way. Returns whether some are still moving.
    pub fn raise(&mut self, share: f32) -> bool {
        if let Some(target) = self.hover
            && !self.raised.iter().any(|one| one.0 == target)
        {
            self.raised.push((target, 0.0));
        }
        let hover = self.hover;
        let mut moving = false;
        for (target, at) in &mut self.raised {
            let goal = if hover == Some(*target) { 1.0 } else { 0.0 };
            *at = if *at < goal {
                (*at + share).min(goal)
            } else {
                (*at - share).max(goal)
            };
            moving |= *at != goal;
        }
        self.raised
            .retain(|(target, at)| *at > 0.0 || hover == Some(*target));
        moving
    }

    /// Fast at first, then slower.
    fn height(&self, target: Target) -> f32 {
        let found = self.raised.iter().find(|one| one.0 == target);
        found.map_or(0.0, |(_, at)| 1.0 - (1.0 - at).powi(2))
    }

    /// Draw the background, which stays until the size or wallpaper changes.
    pub fn prepare(&mut self, look: &Look, backdrop: Option<&Backdrop>) {
        let picture = self.painter.pixmap();
        let (width, height) = (picture.width() as f32, picture.height() as f32);
        let size = (width / self.scale, height / self.scale);
        look.floating(&mut self.painter, size, RADIUS, look.bar, backdrop);
        self.painter.keep_as_base();
    }

    pub fn draw(&mut self, fonts: &mut Fonts, look: &Look) {
        let button = self.button;
        let height = button + 6.0;
        self.painter.clear(0.0, 0.0, 1e6, height);
        let top = 3.0;
        if self.menu_open || self.hover == Some(Target::Launcher) {
            self.painter
                .rounded(PADDING, top, button, button, 8.0, look.highlight);
        }
        let center = (PADDING + button / 2.0, height / 2.0);
        let far = 6.0 + 7.5 * self.zoom * self.height(Target::Launcher);
        for (dx, dy) in [(-far, -far), (far, -far), (-far, far), (far, far)] {
            let (x, y) = (center.0 + dx - 5.0, center.1 + dy - 5.0);
            self.painter.rounded(x, y, 10.0, 10.0, 5.0, look.accent);
        }
        if !self.items.is_empty() {
            let x = PADDING + button + SEPARATOR / 2.0;
            self.painter
                .fill(x.floor(), center.1 - 11.0, 1.0, 22.0, look.line);
        }

        let size = if button < 44.0 { 18.0 } else { 20.0 };
        let x = self.bell_left();
        let line = (x - SEPARATOR / 2.0).floor();
        self.painter
            .fill(line, center.1 - 11.0, 1.0, 22.0, look.line);
        if self.bell_open || self.hover == Some(Target::Bell) {
            self.painter
                .rounded(x, top, button, button, 8.0, look.highlight);
        }
        let height = self.height(Target::Bell);
        let (middle, up) = (x + button / 2.0, center.1 - 2.0 * height);
        let large = size * (1.0 + self.zoom * height);
        let half = large / 2.0;
        let icon = if self.quiet { Icon::Quiet } else { Icon::Bell };
        self.painter
            .icon(icon, middle - half, up - half, large, SOFT);
        if self.unread {
            let (x, y) = (middle + half - 6.0, up - half);
            self.painter.rounded(x, y, 8.0, 8.0, 4.0, look.accent);
        }
        // The dragged item comes last, above the others.
        let held = self.dragged.and_then(|(app, left)| {
            let held = |item: &Item| item.app == Some(app);
            Some((self.items.iter().position(held)?, left))
        });
        let others = (0..self.items.len()).filter(|index| held.is_none_or(|h| h.0 != *index));
        let order: Vec<_> = others
            .map(|index| (index, self.left(index)))
            .chain(held)
            .collect();
        for (index, x) in order {
            let item = &self.items[index];
            let active = item.active();
            let dragged = held.is_some_and(|h| h.0 == index);
            if active || dragged || self.hover == Some(Target::Item(index)) {
                self.painter
                    .rounded(x, top, button, button, 8.0, look.highlight);
            }
            let color = if active { TEXT } else { SOFT };
            let middle = x + button / 2.0;
            let height = self.height(Target::Item(index));
            let at = (middle, center.1 - 2.0 * height);
            let size = size * (1.0 + self.zoom * height);
            item.face.draw(&mut self.painter, fonts, at, size, color);
            let y = top + button - 6.0;
            let hidden = item.tasks.iter().all(|task| task.hidden);
            match item.tasks.len() {
                0 => {}
                _ if active => self.painter.fill(middle - 10.0, y, 20.0, 3.0, look.accent),
                _ if hidden => {
                    self.painter
                        .outline(middle - 7.0, y, 14.0, 3.0, 1.0, look.muted);
                }
                1 => self.painter.fill(middle - 7.0, y, 14.0, 3.0, look.muted),
                _ => {
                    self.painter.fill(middle - 10.0, y, 9.0, 3.0, look.muted);
                    self.painter.fill(middle + 1.0, y, 9.0, 3.0, look.muted);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::tests::sample;

    fn task(window: u32, class: &str, active: bool) -> Task {
        Task {
            window,
            workspace: 0,
            class: class.to_owned(),
            hidden: false,
            active,
        }
    }

    #[test]
    fn groups_windows_by_application() {
        // Sorted: gra (0), pliki (1), siec (2).
        let apps = sample(&[
            ("Pliki", "FileManager"),
            ("Siec", "WebBrowser"),
            ("Gra", "Game"),
        ]);
        let tasks = [
            task(1, "Obcy", false),
            task(2, "siec", false),
            task(3, "GRA", true),
            task(4, "siec", false),
            task(5, "Obcy", false),
        ];
        let items = items(&apps.list, &apps.docked, &tasks);
        let summary: Vec<_> = items
            .iter()
            .map(|i| (i.app, i.tasks.iter().map(|t| t.window).collect()))
            .collect();
        let expected: Vec<(Option<usize>, Vec<u32>)> = vec![
            (Some(1), vec![]),
            (Some(2), vec![2, 4]),
            (None, vec![1, 5]),
            (Some(0), vec![3]),
        ];
        assert_eq!(summary, expected);
        assert_eq!(items[2].face, Face::Letter('O'));
        assert!(items[3].active());
    }

    #[test]
    fn windows_of_other_workspaces_can_be_left_out() {
        let mut tasks = [1, 2, 3].map(|window| task(window, "a", false));
        tasks[1].workspace = 1;
        tasks[2].workspace = EVERYWHERE;
        let windows = |workspace| here(&tasks, workspace).iter().map(|t| t.window).collect();
        let (first, second): (Vec<_>, Vec<_>) = (windows(0), windows(1));
        assert_eq!((first, second), (vec![1, 3], vec![2, 3]));
    }

    #[test]
    fn icons_rise_and_sink() {
        let mut dock = Dock::new(1.0, (1000.0, 800.0), Vec::new()).unwrap();
        assert!(!dock.raise(1.0));
        dock.hover = Some(Target::Launcher);
        assert!(dock.raise(0.6));
        assert!(!dock.raise(0.6));
        assert_eq!(dock.height(Target::Launcher), 1.0);
        dock.hover = None;
        assert!(dock.raise(0.6));
        assert!(!dock.raise(0.6) && dock.raised.is_empty());
    }

    #[test]
    fn a_click_goes_through_the_windows() {
        let item = |tasks| Item {
            app: None,
            face: Face::Letter('X'),
            tasks,
        };
        let next = |tasks| item(tasks).next().map(|t| t.window);
        assert_eq!(next(vec![]), None);
        assert_eq!(next(vec![task(1, "", false), task(2, "", false)]), Some(1));
        assert_eq!(next(vec![task(1, "", true), task(2, "", false)]), Some(2));
        assert_eq!(next(vec![task(1, "", false), task(2, "", true)]), Some(1));
        assert_eq!(next(vec![task(1, "", true)]), Some(1));
    }

    #[test]
    fn fits_the_screen_and_finds_targets() {
        let many: Vec<Item> = (0..60)
            .map(|n| Item {
                app: None,
                face: Face::Letter('A'),
                tasks: vec![task(n, "a", n == 1)],
            })
            .collect();
        for (screen, scale) in [
            ((320.0, 240.0), 1.0),
            ((800.0, 600.0), 2.0),
            ((1280.0, 800.0), 1.0),
        ] {
            let mut dock = Dock::new(scale, screen, many.clone()).unwrap();
            let width = dock.picture().width() as f32 / scale;
            assert!(width <= screen.0 - 2.0 * GAP, "{width}");
            let look = Look::new(&Default::default(), None);
            dock.prepare(&look, None);
            dock.draw(&mut Fonts::default(), &look);
            let at = |x: f32| dock.target((x * scale) as i16);
            assert_eq!(at(1.0), None);
            assert_eq!(at(PADDING + 2.0), Some(Target::Launcher));
            assert_eq!(at(dock.left(1) + 2.0), Some(Target::Item(1)));
            let bell = dock.bell_left();
            assert_eq!(at(bell + 2.0), Some(Target::Bell));
            assert_eq!(at(bell - 2.0), None);
            let width = dock.picture().width() as f32 / scale;
            assert!((width - bell - dock.button - PADDING).abs() < 1.0);
            assert_eq!(at(width - 1.0), None);
        }
        assert!(Dock::new(1.0, (1.0, 1.0), Vec::new()).is_some());
    }
}
