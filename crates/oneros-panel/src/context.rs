//! The menus that a right click opens, and short notices.

use oneros_draw::{Fonts, Icon, NORMAL, Painter, Pixmap, STRONG};
use oneros_x11::Backdrop;

use crate::desktop;
use crate::dock::Item;
use crate::files::Kind;
use crate::menu::Action;
use crate::preferences::Page;
use oneros_icons::Face;
use oneros_ui::Key;
use oneros_ui::look::{Look, SOFT, TEXT};

const WIDTH: f32 = 250.0;
const PADDING: f32 = 6.0;
const ROW: f32 = 36.0;
pub const RADIUS: f32 = 10.0;

const SEPARATOR: f32 = 9.0;

pub struct Entry {
    label: String,
    icon: Icon,
    action: Action,
    top: f32,
}

impl Entry {
    fn new(label: impl Into<String>, icon: Icon, action: Action) -> Self {
        Self {
            label: label.into(),
            icon,
            action,
            top: 0.0,
        }
    }
}

pub struct Context {
    painter: Painter,
    scale: f32,
    height: f32,
    entries: Vec<Entry>,
    /// Middle of the lines between groups.
    separators: Vec<f32>,
    selected: Option<usize>,
}

/// The menu of the desktop. `terminal` is the index of the terminal
/// application. `can_tidy` puts icons back into
/// the grid, `can_refresh` adds a restart of the shell, `can_quit` the way out of a session that runs in a window.
pub fn desktop(
    terminal: Option<usize>,
    can_tidy: bool,
    (can_refresh, can_quit): (bool, bool),
) -> Vec<Vec<Entry>> {
    let terminal =
        terminal.map(|index| Entry::new("Otwórz terminal", Icon::Terminal, Action::Start(index)));
    let personal = Entry::new(
        "Personalizacja",
        Icon::Palette,
        Action::Settings(Page::Look),
    );
    let tidy = can_tidy.then(|| Entry::new("Uporządkuj ikony", Icon::Apps, Action::TidyIcons));
    let refresh = can_refresh.then(|| {
        let icon = Icon::Restart;
        Entry::new("Odśwież sesję", icon, Action::RefreshSession)
    });
    let quit = can_quit.then(|| Entry::new("Quit", Icon::Close, Action::LogOut));
    vec![
        vec![
            Entry::new("Nowy plik", Icon::NewFile, Action::Create(Kind::File)),
            Entry::new("Nowy folder", Icon::NewFolder, Action::Create(Kind::Folder)),
        ],
        terminal.into_iter().chain(tidy).chain([personal]).collect(),
        refresh.into_iter().chain(quit).collect(),
    ]
}

/// The menu of an application in the dock. `file` says whether it has an entry
/// that the desktop can link to.
pub fn docked(item: &Item, pinned: bool, file: bool) -> Vec<Vec<Entry>> {
    let mut groups = Vec::new();
    if let Some(app) = item.app {
        let icon = match item.face {
            Face::Icon(icon) => icon,
            _ => Icon::Window,
        };
        groups.push(application(app, "Nowe okno", icon, pinned, file));
    }
    if let Some(first) = item.tasks.first() {
        let label = match item.tasks.len() {
            1 => "Zamknij okno".to_owned(),
            count => format!("Zamknij wszystkie okna ({count})"),
        };
        let action = Action::CloseAll(first.window);
        groups.push(vec![Entry::new(label, Icon::Close, action)]);
    }
    groups
}

/// What can be done with an application anywhere.
pub fn application(app: usize, start: &str, icon: Icon, pinned: bool, file: bool) -> Vec<Entry> {
    let pin = if pinned {
        "Odepnij od docka"
    } else {
        "Przypnij do docka"
    };
    let add = Entry::new("Dodaj do pulpitu", Icon::Window, Action::AddToDesktop(app));
    [
        Entry::new(start, icon, Action::Start(app)),
        Entry::new(pin, Icon::Pin, Action::ToggleDocked(app)),
    ]
    .into_iter()
    .chain(file.then_some(add))
    .collect()
}

/// The menu of an icon on the desktop.
pub fn on_desktop(index: usize, item: &desktop::Item) -> Vec<Vec<Entry>> {
    let (open, icon) = match item.kind {
        desktop::Kind::Program(_) => ("Uruchom", Icon::Window),
        desktop::Kind::Folder => ("Otwórz", Icon::Files),
        desktop::Kind::File => ("Otwórz", Icon::Editor),
        desktop::Kind::Untrusted => ("Zezwól na uruchamianie", Icon::Check),
    };
    let action = match item.kind {
        desktop::Kind::Untrusted => Action::TrustIcon(index),
        _ => Action::OpenIcon(index),
    };
    let mut first = vec![Entry::new(open, icon, action)];
    // The name of a program comes from inside its file.
    if !matches!(item.kind, desktop::Kind::Program(_)) {
        let rename = Action::AskName(index);
        first.push(Entry::new("Zmień nazwę", Icon::Rename, rename));
    }
    let mut groups = vec![first];
    if item.link {
        let remove = Entry::new("Usuń z pulpitu", Icon::Close, Action::RemoveIcon(index));
        groups.push(vec![remove]);
    }
    groups
}

impl Context {
    /// `None` without entries.
    pub fn new(scale: f32, groups: Vec<Vec<Entry>>) -> Option<Self> {
        let mut entries = Vec::new();
        let mut separators = Vec::new();
        let mut top = PADDING;
        for group in groups {
            if !entries.is_empty() {
                separators.push(top + SEPARATOR / 2.0);
                top += SEPARATOR;
            }
            for mut entry in group {
                entry.top = top;
                top += ROW;
                entries.push(entry);
            }
        }
        if entries.is_empty() {
            return None;
        }
        let height = top + PADDING;
        let size = |v: f32| (v * scale).round() as u32;
        Some(Self {
            painter: Painter::new(scale, (size(WIDTH), size(height)))?,
            scale,
            height,
            entries,
            separators,
            selected: None,
        })
    }

    pub fn picture(&self) -> &Pixmap {
        self.painter.pixmap()
    }

    fn at(&self, x: i16, y: i16) -> Option<usize> {
        let (x, y) = (f32::from(x) / self.scale, f32::from(y) / self.scale);
        if !(0.0..WIDTH).contains(&x) {
            return None;
        }
        self.entries
            .iter()
            .position(|entry| (entry.top..entry.top + ROW).contains(&y))
    }

    /// The pointer moved. Returns whether to draw.
    pub fn point(&mut self, x: i16, y: i16) -> bool {
        let selected = self.at(x, y);
        let changed = selected != self.selected;
        self.selected = selected;
        changed
    }

    pub fn click(&self, x: i16, y: i16) -> Option<Action> {
        self.at(x, y).map(|index| self.entries[index].action)
    }

    pub fn key(&mut self, key: Key) -> Option<Action> {
        let last = self.entries.len() - 1;
        self.selected = Some(match (key, self.selected) {
            (Key::Escape, _) => return Some(Action::Close),
            (Key::Enter, selected) => return selected.map(|index| self.entries[index].action),
            (Key::Down, Some(index)) if index < last => index + 1,
            (Key::Down | Key::Home, _) => 0,
            (Key::Up, Some(index)) if index > 0 => index - 1,
            (Key::Up | Key::End, _) => last,
            _ => return None,
        });
        Some(Action::Redraw)
    }

    /// Draw the background, which stays while the menu is open.
    pub fn prepare(&mut self, look: &Look, backdrop: Option<&Backdrop>) {
        let size = (WIDTH, self.height);
        look.floating(&mut self.painter, size, RADIUS, look.sheet, backdrop);
        let width = WIDTH - 2.0 * PADDING;
        for middle in &self.separators {
            self.painter
                .fill(PADDING, middle.floor(), width, 1.0, look.line);
        }
        self.painter.keep_as_base();
    }

    pub fn draw(&mut self, fonts: &mut Fonts, look: &Look) {
        let painter = &mut self.painter;
        painter.clear(0.0, 0.0, 1e6, 1e6);
        for (index, entry) in self.entries.iter().enumerate() {
            let top = entry.top;
            let middle = top + ROW / 2.0;
            if self.selected == Some(index) {
                let width = WIDTH - 2.0 * PADDING;
                painter.rounded(PADDING, top, width, ROW, 6.0, look.highlight);
            }
            painter.icon(entry.icon, PADDING + 10.0, middle - 8.0, 16.0, SOFT);
            painter.text(fonts, &entry.label, PADDING + 38.0, middle, NORMAL, TEXT);
        }
    }
}

/// Two lines that stay until the next click or key.
pub struct Notice {
    painter: Painter,
    title: String,
    detail: String,
}

impl Notice {
    const SIZE: (f32, f32) = (340.0, 64.0);

    pub fn new(scale: f32, title: String, detail: String) -> Option<Self> {
        let size = |v: f32| (v * scale).round() as u32;
        Some(Self {
            painter: Painter::new(scale, (size(Self::SIZE.0), size(Self::SIZE.1)))?,
            title,
            detail,
        })
    }

    pub fn picture(&self) -> &Pixmap {
        self.painter.pixmap()
    }

    pub fn prepare(&mut self, look: &Look, backdrop: Option<&Backdrop>) {
        look.floating(&mut self.painter, Self::SIZE, RADIUS, look.sheet, backdrop);
        self.painter.keep_as_base();
    }

    pub fn draw(&mut self, fonts: &mut Fonts, look: &Look) {
        let (x, room) = (16.0, Self::SIZE.0 - 32.0);
        let painter = &mut self.painter;
        painter.clear(0.0, 0.0, 1e6, 1e6);
        painter.text_within(fonts, &self.title, x, 22.0, STRONG, TEXT, room);
        painter.text_within(fonts, &self.detail, x, 43.0, NORMAL, look.muted, room);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dock::Task;

    fn actions(menu: &Context) -> Vec<Action> {
        menu.entries.iter().map(|entry| entry.action).collect()
    }

    #[test]
    fn offers_what_is_possible() {
        let create = [Action::Create(Kind::File), Action::Create(Kind::Folder)];
        let nested = Context::new(1.0, desktop(Some(4), false, (true, true))).unwrap();
        let rest = [
            Action::Start(4),
            Action::Settings(Page::Look),
            Action::RefreshSession,
            Action::LogOut,
        ];
        assert_eq!(actions(&nested), [&create[..], &rest].concat());
        let real = Context::new(1.0, desktop(None, false, (false, false))).unwrap();
        assert_eq!(
            actions(&real),
            [&create[..], &[Action::Settings(Page::Look)]].concat()
        );
    }

    #[test]
    fn clicks_reach_the_entries_but_not_the_separator() {
        let menu = Context::new(2.0, desktop(Some(4), false, (true, true))).unwrap();
        for entry in &menu.entries {
            let y = ((entry.top + ROW / 2.0) * 2.0) as i16;
            assert_eq!(menu.click(40, y), Some(entry.action));
        }
        assert_eq!(menu.click(40, (menu.separators[0] * 2.0) as i16), None);
        assert_eq!(menu.click(-5, 40), None);
        assert_eq!(menu.click(40, 1), None);
    }

    #[test]
    fn works_with_the_keyboard() {
        let mut menu = Context::new(2.0, desktop(Some(0), false, (true, true))).unwrap();
        assert_eq!(menu.key(Key::Enter), None);
        assert_eq!(menu.key(Key::Up), Some(Action::Redraw));
        assert_eq!(menu.key(Key::Enter), Some(Action::LogOut));
        menu.key(Key::Down);
        assert_eq!(menu.key(Key::Enter), Some(Action::Create(Kind::File)));
        assert_eq!(menu.key(Key::Escape), Some(Action::Close));
    }

    #[test]
    fn the_dock_menu_fits_the_application() {
        let task = |window| Task {
            window,
            ..Task::default()
        };
        let mut item = Item {
            app: Some(2),
            face: Face::Letter('X'),
            tasks: vec![],
        };
        let actions = |item: &Item, pinned| {
            Context::new(1.0, docked(item, pinned, false)).map(|menu| actions(&menu))
        };
        let of_app = [Action::Start(2), Action::ToggleDocked(2)];
        assert_eq!(actions(&item, true), Some(of_app.to_vec()));
        item.tasks = vec![task(7), task(8)];
        let all = [&of_app[..], &[Action::CloseAll(7)]].concat();
        assert_eq!(actions(&item, false), Some(all));
        assert_eq!(
            docked(&item, false, false)[1][0].label,
            "Zamknij wszystkie okna (2)"
        );
        // A program without an entry cannot be started, and so not pinned.
        item.app = None;
        assert_eq!(actions(&item, false), Some(vec![Action::CloseAll(7)]));
        item.tasks.clear();
        assert_eq!(actions(&item, false), None);
    }

    #[test]
    fn only_links_can_leave_the_desktop() {
        let item = |kind, link| desktop::Item {
            path: "/x".into(),
            name: "x".to_owned(),
            kind,
            link,
        };
        let menu = |item| Context::new(1.0, on_desktop(4, &item)).map(|menu| actions(&menu));
        use desktop::Kind::{File, Untrusted};
        let (open, remove) = (Action::OpenIcon(4), Action::RemoveIcon(4));
        let rename = Action::AskName(4);
        assert_eq!(menu(item(File, false)), Some(vec![open, rename]));
        assert_eq!(menu(item(File, true)), Some(vec![open, rename, remove]));
        let trust = Action::TrustIcon(4);
        assert_eq!(menu(item(Untrusted, false)), Some(vec![trust, rename]));
    }
}
