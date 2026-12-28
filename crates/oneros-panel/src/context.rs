//! The menus that a right click opens, and short notices.

use oneros_draw::{Fonts, Icon, NORMAL, Painter, Pixmap, STRONG};
use oneros_x11::Backdrop;

use crate::desktop;
use crate::dock::Item;
use crate::files::Kind;
use crate::menu::Action;
use crate::preferences::Page;
use crate::tray::Choice;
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
    icon: Option<Icon>,
    action: Action,
    enabled: bool,
    /// Leads to others.
    more: bool,
    top: f32,
}

impl Entry {
    fn new(label: impl Into<String>, icon: Icon, action: Action) -> Self {
        Self {
            label: label.into(),
            icon: Some(icon),
            action,
            enabled: true,
            more: false,
            top: 0.0,
        }
    }

    pub fn plain(label: impl Into<String>, action: Action) -> Self {
        Self {
            icon: None,
            ..Self::new(label, Icon::Window, action)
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

/// Entries of the menu of another program: those inside `id` from `from` on, as
/// many as there is room for. `back` leads to where they were opened.
pub fn of_program(
    list: &[Choice],
    (id, from): (i32, usize),
    back: Option<Action>,
    room: f32,
) -> Vec<Vec<Entry>> {
    let mut groups = Vec::new();
    // One row for the way on, and one for the way back.
    let mut left = room - 2.0 * PADDING - 2.0 * ROW - SEPARATOR;
    groups.extend(back.map(|action| vec![Entry::new("Wstecz", Icon::Back, action)]));
    let mut group = Vec::new();
    for (at, one) in list.iter().enumerate().skip(from) {
        left -= if one.line { SEPARATOR } else { ROW };
        if left < 0.0 && at > from {
            let more = Action::OpenTray(id, at);
            group.push(Entry {
                more: true,
                ..Entry::plain("Dalej", more)
            });
            break;
        }
        if one.line {
            groups.push(std::mem::take(&mut group));
            continue;
        }
        let more = !one.inside.is_empty();
        let action = if more {
            Action::OpenTray(one.id, 0)
        } else {
            Action::ChooseTray(one.id)
        };
        group.push(Entry {
            icon: (one.checked == Some(true)).then_some(Icon::Check),
            enabled: one.enabled,
            more,
            ..Entry::plain(one.label.clone(), action)
        });
    }
    groups.push(group);
    groups.retain(|group| !group.is_empty());
    groups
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
            .position(|entry| entry.enabled && (entry.top..entry.top + ROW).contains(&y))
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
        let usable = |index: &usize| self.entries[*index].enabled;
        let list: Vec<usize> = (0..self.entries.len()).filter(usable).collect();
        let at = self
            .selected
            .and_then(|index| list.iter().position(|i| *i == index));
        let last = list.len().saturating_sub(1);
        let next = match (key, at) {
            (Key::Escape, _) => return Some(Action::Close),
            (Key::Enter, at) => return at.map(|at| self.entries[list[at]].action),
            (Key::Down, Some(index)) if index < last => index + 1,
            (Key::Down | Key::Home, _) => 0,
            (Key::Up, Some(index)) if index > 0 => index - 1,
            (Key::Up | Key::End, _) => last,
            _ => return None,
        };
        self.selected = Some(*list.get(next)?);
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
            let (soft, text) = if entry.enabled {
                (SOFT, TEXT)
            } else {
                (look.muted, look.muted)
            };
            if let Some(icon) = entry.icon {
                painter.icon(icon, PADDING + 10.0, middle - 8.0, 16.0, soft);
            }
            let end = WIDTH - PADDING - 10.0;
            if entry.more {
                painter.icon(Icon::Right, end - 14.0, middle - 7.0, 14.0, soft);
            }
            let left = PADDING + 38.0;
            let room = end - left - if entry.more { 18.0 } else { 0.0 };
            painter.text_within(fonts, &entry.label, left, middle, NORMAL, text, room);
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
    fn menus_of_programs_fit_and_skip_what_is_off() {
        let one = |id: i32| Choice {
            id,
            label: format!("Wpis {id}"),
            enabled: id != 1,
            line: id == 3,
            ..Choice::default()
        };
        let mut list: Vec<Choice> = (1..=40).map(one).collect();
        list[1].inside = vec![one(50)];
        let menu = |from, back| {
            let groups = of_program(&list, (0, from), back, 400.0);
            Context::new(1.0, groups).unwrap()
        };
        let mut first = menu(0, None);
        assert!(first.height <= 400.0);
        assert_eq!(first.separators.len(), 1);
        assert_eq!(first.click(60, 20), None, "the first one is off");
        first.key(Key::Down);
        assert_eq!(first.key(Key::Enter), Some(Action::OpenTray(2, 0)));
        // Going on reaches every one of them.
        let (mut seen, mut from) = (Vec::new(), 0);
        loop {
            let page = menu(from, Some(Action::OpenTray(0, 0)));
            assert!(page.height <= 400.0);
            assert_eq!(page.entries[0].label, "Wstecz");
            from = 0;
            for entry in &page.entries[1..] {
                match entry.action {
                    Action::OpenTray(0, next) => from = next,
                    _ => seen.push(entry.label.clone()),
                }
            }
            if from == 0 {
                break;
            }
        }
        assert_eq!(seen.len(), 39);
        // All of them off.
        let off = Choice::default();
        let mut menu = Context::new(1.0, of_program(&[off], (0, 0), None, 400.0)).unwrap();
        assert_eq!((menu.key(Key::Down), menu.key(Key::Enter)), (None, None));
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
