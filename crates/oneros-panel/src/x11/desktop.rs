//! The icons of the desktop. Each has a small window below all others, so the
//! wallpaper stays visible and the desktop itself keeps its clicks.

use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use nix::sys::inotify::{AddWatchFlags, InitFlags, Inotify};
use oneros_core::folders;
use oneros_draw::{Icon, Painter, Pixmap};
use oneros_icons::{file_names, place_names};
use oneros_x11::Area;
use x11rb::protocol::xproto::*;
use x11rb::wrapper::ConnectionExt as _;

use super::{Content, DRAG_THRESHOLD, SETTLE, Shell, whole, window};
use crate::Result;
use crate::context::{self, Context};
use crate::desktop::{self, Item, Kind, PICTURE, Space, Spots, State, TILE};
use crate::files;
use crate::naming::Naming;

const DOUBLE_CLICK_MS: u32 = 400;

struct Tile {
    window: Window,
    area: Area,
    item: Item,
    picture: Option<Rc<Pixmap>>,
    state: State,
}

pub struct Icons {
    /// Tells when something in the folder changes.
    watch: Inotify,
    tiles: Vec<Tile>,
    last_click: Option<(Window, Timestamp)>,
    spots: Spots,
    drag: Option<Drag>,
}

/// An icon under the pressed button.
struct Drag {
    icon: Window,
    /// Where it was taken, from its corner.
    grip: (i16, i16),
    from: (i16, i16),
    /// What follows the pointer, once it has moved far enough. The icon itself
    /// stays, because it receives the events.
    ghost: Option<Window>,
}

const SPOTS: &str = "desktop.conf";

fn spots_file() -> Option<PathBuf> {
    Some(oneros_core::settings::directory()?.join(SPOTS))
}

impl Icons {
    pub fn new() -> Result<Self> {
        let flags = InitFlags::IN_CLOEXEC | InitFlags::IN_NONBLOCK;
        Ok(Self {
            watch: Inotify::init(flags)?,
            tiles: Vec::new(),
            last_click: None,
            spots: spots_file()
                .and_then(|path| std::fs::read_to_string(path).ok())
                .map(|text| Spots::parse(&text))
                .unwrap_or_default(),
            drag: None,
        })
    }

    pub fn as_fd(&self) -> BorrowedFd<'_> {
        self.watch.as_fd()
    }

    pub fn has(&self, window: Window) -> bool {
        self.tiles.iter().any(|tile| tile.window == window)
    }

    /// Names of the files, in the order of the icons.
    fn names(&self) -> Vec<String> {
        let name = |tile: &Tile| {
            let name = tile.item.path.file_name().unwrap_or_default();
            name.to_string_lossy().into_owned()
        };
        self.tiles.iter().map(name).collect()
    }

    fn index(&self, window: Window) -> Option<usize> {
        self.tiles.iter().position(|tile| tile.window == window)
    }
}

impl Shell {
    /// Something changed in the folder. Wait a moment, as more may follow.
    pub(super) fn desktop_changed(&mut self) {
        while self.icons.watch.read_events().is_ok_and(|e| !e.is_empty()) {}
        self.deadlines.icons.get_or_insert(Instant::now() + SETTLE);
    }

    /// Read the folder of the desktop and show what is new.
    pub(super) fn read_desktop(&mut self) -> Result<()> {
        let items = match files::desktop() {
            Ok(folder) => {
                let changes = AddWatchFlags::IN_CREATE
                    | AddWatchFlags::IN_DELETE
                    | AddWatchFlags::IN_MOVE
                    | AddWatchFlags::IN_CLOSE_WRITE
                    | AddWatchFlags::IN_ATTRIB
                    | AddWatchFlags::IN_ONLYDIR;
                // Watching again is harmless; without the folder there is
                // nothing to watch until we create something in it.
                let _ = self.icons.watch.add_watch(&folder, changes);
                desktop::read(&folder, &self.apps.list)
            }
            Err(_) => Vec::new(),
        };
        if items
            .iter()
            .eq(self.icons.tiles.iter().map(|tile| &tile.item))
        {
            return Ok(());
        }
        // Its entries refer to icons by position, unless they are of the start menu.
        if self.under.is_none()
            && matches!(&self.popup, Some(popup) if matches!(popup.menu, Content::Desktop(_)))
        {
            self.close_menu()?;
        }
        let shelf = Rc::clone(&self.apps.shelf);
        let side = self.pixels(PICTURE);
        let mut old = std::mem::take(&mut self.icons.tiles);
        for item in items {
            let same = old.iter().position(|tile| tile.item == item);
            let tile = match same {
                Some(index) => old.swap_remove(index),
                None => Tile {
                    window: self.icon_window()?,
                    area: whole(self.view.picture()),
                    picture: match &item.kind {
                        Kind::Program(entry) => {
                            entry.icon.as_ref().and_then(|name| shelf.get(name, side))
                        }
                        Kind::Folder => shelf.instead(place_names(Icon::Files), side),
                        Kind::File => {
                            let ending = Path::new(&item.name).extension();
                            let ending = ending.unwrap_or_default().to_string_lossy();
                            shelf.instead(file_names(&ending.to_lowercase()), side)
                        }
                        Kind::Untrusted => None,
                    },
                    item,
                    state: State::default(),
                },
            };
            self.icons.tiles.push(tile);
        }
        for tile in old {
            self.conn.destroy_window(tile.window)?;
        }
        self.arrange_icons()
    }

    /// Draw all of them again, with other icons.
    pub(super) fn forget_tiles(&mut self) -> Result<()> {
        for tile in std::mem::take(&mut self.icons.tiles) {
            self.conn.destroy_window(tile.window)?;
        }
        Ok(())
    }

    fn icon_window(&self) -> Result<Window> {
        let events = EventMask::BUTTON_PRESS
            | EventMask::BUTTON_RELEASE
            | EventMask::BUTTON1_MOTION
            | EventMask::ENTER_WINDOW
            | EventMask::LEAVE_WINDOW;
        let window = window(&self.conn, self.root, events, false)?;
        let kind = self.atoms._NET_WM_WINDOW_TYPE;
        let desktop = [self.atoms._NET_WM_WINDOW_TYPE_DESKTOP];
        self.conn
            .change_property32(PropMode::REPLACE, window, kind, AtomEnum::ATOM, &desktop)?;
        Ok(window)
    }

    /// Put every icon in its place and draw it, also after the wallpaper, the
    /// look or the resolution changed.
    pub(super) fn arrange_icons(&mut self) -> Result<()> {
        let (stage, dock) = self.home();
        let logical = |pixels: u32| pixels as f32 / self.scale;
        let space = Space {
            width: logical(stage.width),
            top: logical(self.view.size().1),
            bottom: logical((dock.y - stage.y).max(0) as u32),
        };
        let names = self.icons.names();
        let grid = self.appearance.desktop_grid;
        let places = desktop::arrange(&names, &self.icons.spots, space, grid);
        for index in 0..self.icons.tiles.len() {
            let window = self.icons.tiles[index].window;
            let Some((x, y)) = &places[index] else {
                self.conn.unmap_window(window)?;
                continue;
            };
            let area = Area {
                x: stage.x + self.pixels(*x) as i32,
                y: stage.y + self.pixels(*y) as i32,
                width: self.pixels(TILE.0),
                height: self.pixels(TILE.1),
            };
            self.icons.tiles[index].area = area;
            self.place(window, area)?;
            self.show_icon(index)?;
            self.conn.map_window(window)?;
        }
        Ok(())
    }

    /// An icon as it looks in some place on the wallpaper.
    fn icon_picture(&mut self, index: usize, area: Area) -> Result<Option<Painter>> {
        let backdrop = self.below(area)?;
        let below = backdrop.as_ref().map(|backdrop| &backdrop.sharp);
        let tile = &self.icons.tiles[index];
        Ok(desktop::draw(
            &mut self.fonts,
            &self.look,
            self.scale,
            &tile.item,
            tile.picture.as_deref(),
            below,
            tile.state,
        ))
    }

    fn show_icon(&mut self, index: usize) -> Result<()> {
        let (window, area) = (self.icons.tiles[index].window, self.icons.tiles[index].area);
        let Some(painter) = self.icon_picture(index, area)? else {
            return Ok(());
        };
        self.keep_picture(window, painter.pixmap())?;
        self.conn.clear_area(false, window, 0, 0, 0, 0)?;
        Ok(())
    }

    fn change_icons(&mut self, change: impl Fn(&Tile) -> State) -> Result<()> {
        for index in 0..self.icons.tiles.len() {
            let state = change(&self.icons.tiles[index]);
            if state != self.icons.tiles[index].state {
                self.icons.tiles[index].state = state;
                self.show_icon(index)?;
            }
        }
        Ok(())
    }

    pub(super) fn select_icon(&mut self, window: Option<Window>) -> Result<()> {
        self.change_icons(|tile| State {
            selected: Some(tile.window) == window,
            ..tile.state
        })
    }

    pub(super) fn hover_icon(&mut self, window: Option<Window>) -> Result<()> {
        self.change_icons(|tile| State {
            hover: Some(tile.window) == window,
            ..tile.state
        })
    }

    pub(super) fn icon_click(&mut self, e: &ButtonPressEvent) -> Result<()> {
        let was_open = self.popup.is_some();
        self.close_menu()?;
        let Some(index) = self.icons.index(e.event) else {
            return Ok(());
        };
        let last = self.icons.last_click.take();
        match e.detail {
            1 if was_open => Ok(()),
            1 => {
                let again = last.is_some_and(|(window, time)| {
                    window == e.event && e.time.wrapping_sub(time) <= DOUBLE_CLICK_MS
                });
                if again {
                    self.select_icon(None)?;
                    return self.open_icon(index);
                }
                self.icons.last_click = Some((e.event, e.time));
                self.icons.drag = Some(Drag {
                    icon: e.event,
                    grip: (e.event_x, e.event_y),
                    from: (e.root_x, e.root_y),
                    ghost: None,
                });
                self.select_icon(Some(e.event))
            }
            3 => {
                self.select_icon(Some(e.event))?;
                let entries = context::on_desktop(index, &self.icons.tiles[index].item);
                self.open_entries(entries, e.root_x, e.root_y)
            }
            _ => Ok(()),
        }
    }

    /// The pointer moves with the button held down.
    pub(super) fn drag_icon(&mut self, e: &MotionNotifyEvent) -> Result<()> {
        let far = DRAG_THRESHOLD * self.scale;
        let Some(drag) = &self.icons.drag else {
            return Ok(());
        };
        let moved = |a: i16, b: i16| (f32::from(a) - f32::from(b)).abs() >= far;
        if drag.ghost.is_none() && !moved(e.root_x, drag.from.0) && !moved(e.root_y, drag.from.1) {
            return Ok(());
        }
        let (grip, ghost) = (drag.grip, drag.ghost);
        let Some(index) = self.icons.index(drag.icon) else {
            return self.stop_drag();
        };
        let area = Area {
            x: i32::from(e.root_x) - i32::from(grip.0),
            y: i32::from(e.root_y) - i32::from(grip.1),
            ..self.icons.tiles[index].area
        };
        let ghost = match ghost {
            Some(ghost) => ghost,
            None => {
                self.icons.last_click = None;
                let ghost = window(&self.conn, self.root, EventMask::NO_EVENT, true)?;
                if let Some(drag) = &mut self.icons.drag {
                    drag.ghost = Some(ghost);
                }
                ghost
            }
        };
        self.place(ghost, area)?;
        if let Some(painter) = self.icon_picture(index, area)? {
            self.keep_picture(ghost, painter.pixmap())?;
            self.conn.clear_area(false, ghost, 0, 0, 0, 0)?;
        }
        self.conn.map_window(ghost)?;
        Ok(())
    }

    fn stop_drag(&mut self) -> Result<()> {
        if let Some(ghost) = self.icons.drag.take().and_then(|drag| drag.ghost) {
            self.conn.destroy_window(ghost)?;
        }
        Ok(())
    }

    /// The button was released: the icon stays here.
    pub(super) fn drop_icon(&mut self, e: &ButtonReleaseEvent) -> Result<()> {
        let Some(drag) = &self.icons.drag else {
            return Ok(());
        };
        let (icon, grip, moved) = (drag.icon, drag.grip, drag.ghost.is_some());
        self.stop_drag()?;
        let Some(index) = self.icons.index(icon).filter(|_| moved) else {
            return Ok(());
        };
        let (stage, _) = self.home();
        let logical = |root: i16, grip: i16, start: i32| {
            (i32::from(root) - i32::from(grip) - start) as f32 / self.scale
        };
        let at = (
            logical(e.root_x, grip.0, stage.x),
            logical(e.root_y, grip.1, stage.y),
        );
        // All of them, so that no other one moves into the place that is free now.
        let names = self.icons.names();
        for (name, tile) in names.iter().zip(&self.icons.tiles) {
            let place = (
                (tile.area.x - stage.x) as f32 / self.scale,
                (tile.area.y - stage.y) as f32 / self.scale,
            );
            self.icons.spots.put(name, place);
        }
        // As the last one it takes what the others leave.
        self.icons.spots.put(&names[index], at);
        self.icons.spots.keep(&names);
        self.arrange_icons()?;
        // Remember the cell and not where the pointer was.
        let tile = &self.icons.tiles[index];
        let place = (
            (tile.area.x - stage.x) as f32 / self.scale,
            (tile.area.y - stage.y) as f32 / self.scale,
        );
        self.icons.spots.put(&names[index], place);
        self.save_spots();
        Ok(())
    }

    fn save_spots(&self) {
        let Some(path) = spots_file() else { return };
        if let Err(error) = oneros_core::settings::replace(&path, &self.icons.spots.text()) {
            oneros_core::note!("oneros-panel: {}: {error}", path.display());
        }
    }

    /// Whether some icons were put somewhere by hand.
    pub(super) fn has_spots(&self) -> bool {
        !self.icons.spots.is_empty()
    }

    pub(super) fn tidy_icons(&mut self) -> Result<()> {
        self.close_menu()?;
        self.icons.spots = Spots::default();
        self.save_spots();
        self.arrange_icons()
    }

    pub(super) fn ask_name(&mut self, index: usize) -> Result<()> {
        self.close_menu()?;
        let Some(tile) = self.icons.tiles.get(index) else {
            return Ok(());
        };
        let Some(question) = Naming::new(self.scale, &tile.item.path) else {
            return Ok(());
        };
        let area = self.middle(question.picture());
        self.open_popup(Content::Naming(question), area)
    }

    /// Give a file on the desktop the name that was typed.
    pub(super) fn rename_icon(&mut self) -> Result<()> {
        let Some(Content::Naming(question)) = self.popup.as_mut().map(|p| &mut p.menu) else {
            return Ok(());
        };
        let (from, name) = (question.path().to_owned(), question.name().to_owned());
        let old = from.file_name().unwrap_or_default().to_string_lossy();
        if old != name {
            let renamed = folders::check_name(&name)
                .map_err(str::to_owned)
                .and_then(|()| {
                    folders::rename(&from, &from.with_file_name(&name)).map_err(|error| match error
                        .kind()
                    {
                        std::io::ErrorKind::AlreadyExists => "Taka nazwa już jest.".to_owned(),
                        _ => error.to_string(),
                    })
                });
            if let Err(problem) = renamed {
                question.refuse(problem);
                return self.show_menu();
            }
            self.icons.spots.rename(&old, &name);
            self.save_spots();
        }
        self.close_menu()?;
        self.read_desktop()
    }

    pub(super) fn open_icon(&mut self, index: usize) -> Result<()> {
        self.close_menu()?;
        let Some(tile) = self.icons.tiles.get(index) else {
            return Ok(());
        };
        let (item, area) = (tile.item.clone(), tile.area);
        match &item.kind {
            Kind::Program(entry) => match self.apps.words(entry) {
                Some(words) => self.launch(words),
                None => Ok(()),
            },
            Kind::Untrusted => self.notify(
                "Program bez zezwolenia".to_owned(),
                "Prawy przycisk › Zezwól na uruchamianie".to_owned(),
                Some(area),
            ),
            Kind::Folder | Kind::File => self.open_path(&item.path),
        }
    }

    /// Make an entry executable, which allows it to start its program.
    pub(super) fn trust_icon(&mut self, index: usize) -> Result<()> {
        self.close_menu()?;
        if let Some(tile) = self.icons.tiles.get(index) {
            let path = tile.item.path.clone();
            let changed = path.metadata().and_then(|data| {
                let mut permissions = data.permissions();
                permissions.set_mode(permissions.mode() | 0o100);
                std::fs::set_permissions(&path, permissions)
            });
            if let Err(error) = changed {
                return self.notify("Nie udało się zezwolić".to_owned(), error.to_string(), None);
            }
        }
        self.read_desktop()
    }

    /// Take a link away. Never removes a real file.
    pub(super) fn remove_icon(&mut self, index: usize) -> Result<()> {
        self.close_menu()?;
        if let Some(tile) = self.icons.tiles.get(index)
            && let Err(error) = files::remove_link(&tile.item.path)
        {
            return self.notify("Nie udało się usunąć".to_owned(), error.to_string(), None);
        }
        self.read_desktop()
    }

    pub(super) fn add_icon(&mut self, app: usize) -> Result<()> {
        self.close_front()?;
        let Some(file) = self.apps.file(app) else {
            return Ok(());
        };
        if let Err(error) = files::link(&file) {
            let detail = match error.kind() {
                std::io::ErrorKind::AlreadyExists => "Ta ikona już tam jest".to_owned(),
                _ => error.to_string(),
            };
            self.close_menu()?;
            return self.notify("Nie dodano do pulpitu".to_owned(), detail, None);
        }
        self.read_desktop()
    }

    /// Open a menu of these entries at the pointer.
    pub(super) fn open_entries(
        &mut self,
        entries: Vec<Vec<context::Entry>>,
        x: i16,
        y: i16,
    ) -> Result<()> {
        let Some(menu) = Context::new(self.scale, entries) else {
            return Ok(());
        };
        let area = Area {
            x: x.into(),
            y: y.into(),
            ..whole(menu.picture())
        };
        self.open_popup(Content::Desktop(menu), self.fit(area))
    }
}
