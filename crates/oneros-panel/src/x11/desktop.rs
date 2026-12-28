//! The icons of the desktop. Each has a small window below all others, so the
//! wallpaper stays visible and the desktop itself keeps its clicks.

use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

use nix::sys::inotify::{AddWatchFlags, InitFlags, Inotify};
use oneros_draw::{Icon, Pixmap};
use oneros_icons::{file_names, place_names};
use oneros_x11::Area;
use x11rb::protocol::xproto::*;
use x11rb::wrapper::ConnectionExt as _;

use super::{Content, SETTLE, Shell, whole, window};
use crate::Result;
use crate::context::{self, Context};
use crate::desktop::{self, Item, Kind, PICTURE, State, TILE};
use crate::files;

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
}

impl Icons {
    pub fn new() -> Result<Self> {
        let flags = InitFlags::IN_CLOEXEC | InitFlags::IN_NONBLOCK;
        Ok(Self {
            watch: Inotify::init(flags)?,
            tiles: Vec::new(),
            last_click: None,
        })
    }

    pub fn as_fd(&self) -> BorrowedFd<'_> {
        self.watch.as_fd()
    }

    pub fn has(&self, window: Window) -> bool {
        self.tiles.iter().any(|tile| tile.window == window)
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
        let events = EventMask::BUTTON_PRESS | EventMask::ENTER_WINDOW | EventMask::LEAVE_WINDOW;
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
        let logical = |pixels: u32| pixels as f32 / self.scale;
        let places = desktop::places(
            self.icons.tiles.len(),
            logical(self.stage.width),
            logical(self.view.size().1),
            logical((self.dock_area.y - self.stage.y).max(0) as u32),
        );
        for index in 0..self.icons.tiles.len() {
            let window = self.icons.tiles[index].window;
            let Some((x, y)) = places.get(index) else {
                self.conn.unmap_window(window)?;
                continue;
            };
            let area = Area {
                x: self.stage.x + self.pixels(*x) as i32,
                y: self.stage.y + self.pixels(*y) as i32,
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

    fn show_icon(&mut self, index: usize) -> Result<()> {
        let tile = &self.icons.tiles[index];
        let backdrop = self.below(tile.area)?;
        let below = backdrop.as_ref().map(|backdrop| &backdrop.sharp);
        let Some(painter) = desktop::draw(
            &mut self.fonts,
            &self.look,
            self.scale,
            &tile.item,
            tile.picture.as_deref(),
            below,
            tile.state,
        ) else {
            return Ok(());
        };
        self.keep_picture(tile.window, painter.pixmap())?;
        self.conn.clear_area(false, tile.window, 0, 0, 0, 0)?;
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
