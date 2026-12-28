//! How the window looks.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use chrono::Local;
use oneros_core::folders::{home, short};
use oneros_draw::{Fonts, Icon, NORMAL, Painter, Pixmap, STRONG, TextStyle};
use oneros_icons::{file_names, place_names};
use oneros_ui::controls::{SMALL, Touch, WARNING, button, cursor, typed};
use oneros_ui::look::{SOFT, TEXT};
use oneros_ui::parts::{GROUND, Text, Tool, field, side_row, tool};
use oneros_ui::{Look, Place};

use crate::browser::{Action, Browser, Control};
use crate::cache::Size;
use crate::listing::{self, Entry, Order};
use crate::places::Location;
use crate::thumbs::Thumb;

/// Pixels of icons from the theme: for lists and for larger places.
const ICONS: (u32, u32) = (24, 64);

const TABS: f32 = 46.0;
const HEAD: f32 = 96.0;
const COLUMNS: f32 = 34.0;
const FOOT: f32 = 30.0;
const ROW: f32 = 38.0;
const TILE: (f32, f32) = (152.0, 154.0);
/// Room for the picture in a tile, and in the details.
const PICTURE: (f32, f32) = (124.0, 80.0);
const LARGE: (f32, f32) = (DETAILS - 36.0, 150.0);
const DETAILS: f32 = 248.0;
const SIDE_ROW: f32 = 34.0;
const TRACK: f32 = 14.0;

/// Draw a picture in the middle of a place, with its own shape. Returns its
/// height.
fn show(painter: &mut Painter, thumb: &Thumb, place: Place, radius: f32) -> f32 {
    let picture = &thumb.picture;
    let (width, height) = (picture.width() as f32, picture.height() as f32);
    let scale = painter.scale();
    let share = (place.w / width).min(place.h / height).min(1.0 / scale);
    // Whole pixels stay sharp.
    let whole = |value: f32| ((value * scale).round() / scale).max(1.0);
    let (w, h) = (whole(width * share), whole(height * share));
    let x = whole(place.x + (place.w - w) / 2.0);
    let y = whole(place.y + (place.h - h) / 2.0);
    painter.thumbnail(x, y, w, h, radius.min(w / 2.0).min(h / 2.0), picture);
    h
}

/// Draw an icon of the theme in a square.
fn picture(painter: &mut Painter, icon: &Pixmap, x: f32, y: f32, side: f32) {
    painter.thumbnail(x, y, side, side, 0.0, icon);
}

impl Browser {
    // Icons

    /// The icon of the theme for an entry, if the user wants those.
    fn themed(&self, entry: &Entry, side: u32) -> Option<Rc<Pixmap>> {
        let names = if entry.is_folder {
            place_names(self.icon_of(&Location::Folder(entry.path.clone())))
        } else {
            file_names(entry.ending())
        };
        self.shelf.instead(names, side)
    }

    // Places

    fn side(&self) -> f32 {
        if self.size.0 < 900.0 { 194.0 } else { 222.0 }
    }

    fn has_details(&self) -> bool {
        self.view.details && self.size.0 >= 940.0
    }

    /// Where the entries are, without the names of the columns.
    pub fn list(&self) -> Place {
        let x = self.side();
        let right = if self.has_details() { DETAILS } else { 0.0 };
        let top = HEAD + if self.view.grid { 0.0 } else { COLUMNS };
        let height = (self.size.1 - top - FOOT).max(1.0);
        Place::new(x, top, (self.size.0 - x - right).max(1.0), height)
    }

    pub fn track(&self) -> Place {
        let list = self.list();
        Place::new(list.x + list.w - TRACK, list.y, TRACK, list.h)
    }

    pub fn columns(&self) -> usize {
        if self.view.grid {
            ((self.list().w - TRACK) / TILE.0).floor().max(1.0) as usize
        } else {
            1
        }
    }

    pub fn row_height(&self) -> f32 {
        if self.view.grid { TILE.1 } else { ROW }
    }

    /// Height of all entries.
    pub fn total(&self) -> f32 {
        let rows = self.now().shown.len().div_ceil(self.columns());
        rows as f32 * self.row_height() + 8.0
    }

    /// Top and height of an entry in the whole list.
    pub fn entry_place(&self, at: usize) -> (f32, f32) {
        let height = self.row_height();
        ((at / self.columns()) as f32 * height, height)
    }

    fn touch(&self, control: Control) -> Touch {
        Touch {
            hover: self.hover == Some(control),
            focus: self.focus == Some(control),
        }
    }

    // Drawing

    pub fn paint(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        let (width, height) = self.size;
        self.spots.clear();
        painter.fill(0.0, 0.0, width, height, GROUND);
        // The entries first: whatever is around covers those cut in half.
        self.paint_entries(painter, fonts, look);
        self.paint_side(painter, fonts, look);
        if self.has_details() {
            self.paint_details(painter, fonts, look);
        }
        painter.fill(0.0, 0.0, width, HEAD, look.solid);
        painter.fill(0.0, HEAD - 1.0, width, 1.0, look.line);
        self.paint_tabs(painter, fonts, look);
        self.paint_tools(painter, fonts, look);
        self.paint_foot(painter, fonts, look);
        if let Some(popup) = &self.popup {
            popup.draw(painter, fonts, look);
        }
        if let Some(question) = &self.question {
            question.draw(painter, fonts, look, self.size);
        }
        self.want_thumbs();
    }

    /// Load thumbnails for what is seen, then for what comes when scrolling.
    fn want_thumbs(&mut self) {
        let (list, columns, height) = (self.list(), self.columns(), self.row_height());
        let tab = &self.tabs[self.tab];
        let first = (tab.scroll.offset / height) as usize * columns;
        let page = ((list.h / height) as usize + 2) * columns;
        let large = tab.single().filter(|_| self.has_details());
        let rows = (first..first + 2 * page).chain(first.saturating_sub(page)..first);
        let entries = rows.filter_map(|at| tab.entry(at));
        let wanted = large.map(|entry| (entry, Size::Large));
        let wanted = wanted.into_iter();
        self.thumbs
            .want(wanted.chain(entries.map(|entry| (entry, Size::Normal))));
    }

    fn icon_of(&self, location: &Location) -> Icon {
        let place = self.places.iter().find(|p| p.location == *location);
        place.map_or(Icon::Files, |place| place.icon)
    }

    fn paint_tabs(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        let count = self.tabs.len() as f32;
        let wide = ((self.size.0 - 70.0) / count).clamp(60.0, 200.0);
        for at in 0..self.tabs.len() {
            let tab = &self.tabs[at];
            let place = Place::new(12.0 + at as f32 * wide, 7.0, wide - 6.0, 34.0);
            let Place { x, y, w, h } = place;
            let middle = y + h / 2.0;
            let (control, close) = (Control::Tab(at), Control::CloseTab(at));
            let chosen = at == self.tab;
            if chosen || self.touch(control).hover {
                painter.rounded(x, y, w, h, 8.0, look.raised);
            }
            if self.touch(control).focus {
                painter.outline(x, y, w, h, 8.0, look.accent);
            }
            let color = if chosen { TEXT } else { look.muted };
            painter.icon(
                self.icon_of(&tab.location),
                x + 11.0,
                middle - 8.0,
                16.0,
                color,
            );
            let title = tab.title();
            painter.text_within(fonts, &title, x + 36.0, middle, NORMAL, color, w - 66.0);
            self.spots.push((control, place));
            let cross = Place::new(x + w - 27.0, y + 6.0, 22.0, 22.0);
            let color = if self.touch(close).hover {
                TEXT
            } else {
                look.muted
            };
            painter.icon(Icon::Close, cross.x + 5.0, cross.y + 5.0, 12.0, color);
            self.spots.push((close, cross));
        }
        let place = Place::new(14.0 + count * wide, 7.0, 34.0, 34.0);
        self.paint_tool(painter, look, (Icon::Plus, Control::NewTab), place, false);
    }

    fn enabled(&self, control: Control) -> bool {
        let tab = self.now();
        match control {
            Control::Back => !tab.back.is_empty(),
            Control::Forward => !tab.forward.is_empty(),
            Control::Up => tab.folder().and_then(Path::parent).is_some(),
            Control::New => self.can(Action::NewFolder),
            Control::Do(action) => self.can(action),
            _ => true,
        }
    }

    fn paint_tool(
        &mut self,
        painter: &mut Painter,
        look: &Look,
        (icon, control): (Icon, Control),
        place: Place,
        active: bool,
    ) {
        let state = Tool {
            enabled: self.enabled(control),
            active,
            touch: self.touch(control),
        };
        tool(painter, look, icon, place, state);
        self.spots.push((control, place));
    }

    fn paint_tools(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        let wide = self.size.0 >= 900.0;
        let top = TABS + 6.0;
        let mut x = 12.0;
        let line = |painter: &mut Painter, x: f32| {
            painter.fill(x, top + 7.0, 1.0, 24.0, look.line);
        };
        for tool in [
            (Icon::Back, Control::Back),
            (Icon::Forward, Control::Forward),
            (Icon::Up, Control::Up),
        ] {
            self.paint_tool(painter, look, tool, Place::new(x, top, 38.0, 38.0), false);
            x += 40.0;
        }
        line(painter, x + 3.0);
        x += 10.0;
        if self.in_trash() {
            for (icon, text, action) in [
                (Icon::Restart, "Przywróć", Action::Restore),
                (Icon::Trash, "Usuń", Action::Delete),
            ] {
                x = self.paint_word(painter, fonts, look, (icon, text), Control::Do(action), x);
            }
        } else {
            x = self.paint_word(painter, fonts, look, (Icon::Plus, "Nowy"), Control::New, x);
            if wide {
                line(painter, x + 3.0);
                x += 10.0;
                for (icon, action) in [
                    (Icon::Cut, Action::Cut),
                    (Icon::Copy, Action::Copy),
                    (Icon::Paste, Action::Paste),
                    (Icon::Rename, Action::Rename),
                    (Icon::Trash, Action::Trash),
                ] {
                    let place = Place::new(x, top, 38.0, 38.0);
                    self.paint_tool(painter, look, (icon, Control::Do(action)), place, false);
                    x += 40.0;
                }
            }
        }
        let mut right = self.size.0 - 12.0;
        let mut tools = vec![(Icon::More, Control::More, false)];
        if self.size.0 >= 940.0 {
            let details = Control::Do(Action::Details);
            tools.push((Icon::Info, details, self.view.details));
        }
        let (grid, filter) = (Control::Do(Action::Grid), Control::Do(Action::Filter));
        let icon = if self.view.grid {
            Icon::List
        } else {
            Icon::Apps
        };
        tools.push((icon, grid, false));
        tools.push((Icon::Filter, filter, self.now().filter.is_some()));
        for (icon, control, active) in tools {
            right -= 38.0;
            let place = Place::new(right, top, 38.0, 38.0);
            self.paint_tool(painter, look, (icon, control), place, active);
            right -= 2.0;
        }
        let place = Place::new(x + 8.0, top, (right - x - 18.0).max(60.0), 38.0);
        self.paint_path(painter, fonts, look, place);
    }

    /// A button with an icon and a word. Returns where it ends.
    fn paint_word(
        &mut self,
        painter: &mut Painter,
        fonts: &mut Fonts,
        look: &Look,
        (icon, text): (Icon, &str),
        control: Control,
        x: f32,
    ) -> f32 {
        let (top, enabled) = (TABS + 6.0, self.enabled(control));
        let width = fonts.width(text, NORMAL, painter.scale()) + 48.0;
        let place = Place::new(x, top, width, 38.0);
        let touch = self.touch(control);
        if touch.hover && enabled {
            painter.rounded(x, top, width, 38.0, 8.0, look.raised);
        }
        if touch.focus {
            painter.outline(x, top, width, 38.0, 8.0, look.accent);
        }
        let color = if enabled { TEXT } else { look.muted };
        painter.icon(icon, x + 10.0, top + 11.0, 16.0, color);
        painter.text(fonts, text, x + 34.0, top + 19.0, NORMAL, color);
        self.spots.push((control, place));
        x + width
    }

    fn paint_path(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look, place: Place) {
        let filter = self.now().filter.clone();
        if let Some(Text(text)) = filter {
            let texts = (Icon::Search, text.as_str(), "Szukaj w tym folderze");
            return field(painter, fonts, look, place, texts, true);
        }
        let Place { x, y, w, h } = place;
        let middle = y + h / 2.0;
        painter.rounded(x, y, w, h, 8.0, GROUND);
        let active = self.path.is_some() || self.touch(Control::Path).focus;
        let line = if active {
            look.accent.into()
        } else {
            look.line
        };
        painter.outline(x, y, w, h, 8.0, line);
        let icon = self.icon_of(&self.now().location);
        painter.icon(icon, x + 11.0, middle - 8.0, 16.0, look.muted);
        self.spots.push((Control::Path, place));
        let (left, room) = (x + 36.0, w - 48.0);
        if let Some(Text(text)) = &self.path {
            let end = typed(painter, fonts, text, (left, middle), room);
            return cursor(painter, end, middle);
        }
        let Some(folder) = self.now().folder().map(Path::to_owned) else {
            painter.text(fonts, "Kosz", left, middle, NORMAL, TEXT);
            return;
        };
        self.crumbs = crumbs(&folder);
        let names: Vec<String> = self.crumbs.iter().map(|path| crumb(path)).collect();
        let scale = painter.scale();
        let widths: Vec<f32> = names
            .iter()
            .map(|name| fonts.width(name, NORMAL, scale).min(180.0) + 24.0)
            .collect();
        // The end matters most.
        let mut first = 0;
        while first + 1 < names.len() && widths[first..].iter().sum::<f32>() > room {
            first += 1;
        }
        let mut x = left;
        for at in first..names.len() {
            let last = at + 1 == names.len();
            let control = Control::Crumb(at);
            let limit = (left + room - x).min(180.0);
            let touch = self.touch(control);
            let color = if last || touch.hover {
                TEXT
            } else {
                look.muted
            };
            painter.text_within(fonts, &names[at], x, middle, NORMAL, color, limit);
            let spot = Place::new(x - 4.0, y + 4.0, widths[at] - 14.0, h - 8.0);
            if touch.focus {
                painter.outline(spot.x, spot.y, spot.w, spot.h, 6.0, look.accent);
            }
            self.spots.push((control, spot));
            x += widths[at];
            if !last {
                painter.icon(Icon::Right, x - 19.0, middle - 6.0, 12.0, look.muted);
            }
        }
    }

    fn paint_side(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        let (side, bottom) = (self.side(), self.size.1 - FOOT);
        painter.fill(0.0, HEAD, side, bottom - HEAD, look.solid);
        painter.fill(side - 1.0, HEAD, 1.0, bottom - HEAD, look.line);
        let title = TextStyle::strong(12.0);
        let mut y = HEAD + 10.0;
        painter.text(fonts, "Miejsca", 20.0, y + 8.0, title, look.muted);
        y += 22.0;
        let location = self.now().location.clone();
        for at in 0..self.places.len() {
            // Disks matter more on low screens than half a row.
            if y + SIDE_ROW > bottom {
                return;
            }
            let control = Control::Place(at);
            let row = Place::new(10.0, y, side - 20.0, SIDE_ROW - 2.0);
            let place = &self.places[at];
            let (chosen, touch) = (place.location == location, self.touch(control));
            side_row(
                painter,
                fonts,
                look,
                row,
                (place.icon, &place.name),
                chosen,
                touch,
            );
            if touch.focus {
                painter.outline(row.x, row.y, row.w, row.h, 8.0, look.accent);
            }
            self.spots.push((control, row));
            y += SIDE_ROW;
        }
        y += 10.0;
        for at in 0..self.disks.len() {
            let first = if at == 0 { 20.0 } else { 0.0 };
            if y + first + 48.0 > bottom {
                return;
            }
            if at == 0 {
                painter.text(fonts, "Dyski", 20.0, y + 6.0, title, look.muted);
                y += first;
            }
            let control = Control::Disk(at);
            let row = Place::new(10.0, y, side - 20.0, 46.0);
            let touch = self.touch(control);
            if touch.hover {
                painter.rounded(row.x, row.y, row.w, row.h, 8.0, look.raised);
            }
            if touch.focus {
                painter.outline(row.x, row.y, row.w, row.h, 8.0, look.accent);
            }
            let disk = &self.disks[at];
            let icon = if disk.removable {
                Icon::Save
            } else {
                Icon::Drive
            };
            match self.shelf.instead(place_names(icon), ICONS.0) {
                Some(icon) => picture(painter, &icon, row.x + 8.0, y + 12.0, 24.0),
                None => painter.icon(icon, row.x + 11.0, y + 14.0, 18.0, SOFT),
            }
            let (left, room) = (row.x + 41.0, row.w - 51.0);
            painter.text_within(fonts, &disk.name, left, y + 11.0, NORMAL, SOFT, room);
            let used = 1.0 - disk.free as f32 / disk.total.max(1) as f32;
            painter.rounded(left, y + 22.0, room, 4.0, 2.0, look.line);
            painter.rounded(
                left,
                y + 22.0,
                (room * used).max(4.0),
                4.0,
                2.0,
                look.accent,
            );
            let (free, total) = (listing::size(disk.free), listing::size(disk.total));
            let text = format!("{free} wolne z {total}");
            let small = TextStyle::normal(11.0);
            painter.text_within(fonts, &text, left, y + 36.0, small, look.muted, room);
            self.spots.push((control, row));
            y += 48.0;
        }
    }

    fn paint_entries(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        let list = self.list();
        self.spots.push((Control::Ground, list));
        if !self.view.grid {
            self.paint_columns(painter, fonts, look);
        }
        let tab = self.now();
        if tab.shown.is_empty() {
            let text = match (&tab.problem, &tab.filter) {
                (Some(problem), _) => problem.as_str(),
                (None, Some(filter)) if !filter.0.is_empty() => "Nic nie pasuje",
                _ if self.in_trash() => "Kosz jest pusty",
                _ => "Ten folder jest pusty",
            };
            let center = list.x + list.w / 2.0;
            let middle = list.y + (list.h / 2.0).min(140.0);
            painter.centered(fonts, text, center, middle, NORMAL, look.muted);
            return;
        }
        let (columns, height) = (self.columns(), self.row_height());
        let offset = tab.scroll.offset;
        let first = (offset / height) as usize * columns;
        let count = ((list.h / height) as usize + 2) * columns;
        let last = (first + count).min(tab.shown.len());
        for at in first..last {
            let y = list.y + self.entry_place(at).0 - offset;
            let row = if self.view.grid {
                let x = list.x + 8.0 + (at % columns) as f32 * TILE.0;
                Place::new(x, y + 4.0, TILE.0 - 8.0, TILE.1 - 6.0)
            } else {
                Place::new(list.x, y, list.w - TRACK, ROW)
            };
            if self.view.grid {
                self.paint_tile(painter, fonts, look, at, row);
            } else {
                self.paint_row(painter, fonts, look, at, row);
            }
            // Only what is seen can be clicked.
            let top = row.y.max(list.y);
            let seen = Place::new(
                row.x,
                top,
                row.w,
                (row.y + row.h).min(list.y + list.h) - top,
            );
            self.spots.push((Control::Entry(at), seen));
        }
        // Rows that are cut in half end where the names of the columns are.
        if !self.view.grid {
            self.paint_columns(painter, fonts, look);
        }
        let (track, total) = (self.track(), self.total());
        self.now().scroll.draw(painter, track, total);
    }

    /// Widths of the columns for the date and the size.
    fn widths(&self) -> (f32, f32) {
        let list = self.list();
        let date = if list.w < 420.0 { 0.0 } else { 178.0 };
        (date, 92.0)
    }

    fn paint_columns(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        let list = self.list();
        let (date, size) = self.widths();
        let (y, middle) = (HEAD, HEAD + COLUMNS / 2.0);
        painter.fill(list.x, y, list.w, COLUMNS, GROUND);
        painter.fill(list.x, y + COLUMNS - 1.0, list.w, 1.0, look.line);
        let right = list.x + list.w - TRACK;
        let when = if self.in_trash() {
            "Usunięto"
        } else {
            "Zmieniono"
        };
        for (order, text, x, width) in [
            (Order::Name, "Nazwa", list.x, right - size - date - list.x),
            (Order::Changed, when, right - size - date, date),
            (Order::Size, "Rozmiar", right - size, size),
        ] {
            if width <= 0.0 {
                continue;
            }
            let control = Control::Do(Action::Sort(order));
            let chosen = self.view.order == order;
            let arrow = match (chosen, self.view.backwards) {
                (false, _) => "",
                (true, false) => " ↑",
                (true, true) => " ↓",
            };
            let text = format!("{text}{arrow}");
            let touch = self.touch(control);
            let color = if chosen || touch.hover {
                TEXT
            } else {
                look.muted
            };
            let style = TextStyle::strong(12.0);
            let left = if order == Order::Size {
                right - 10.0 - fonts.width(&text, style, painter.scale())
            } else {
                x + if order == Order::Name { 12.0 } else { 0.0 }
            };
            painter.text(fonts, &text, left, middle, style, color);
            let place = Place::new(x, y, width, COLUMNS);
            if touch.focus {
                painter.outline(
                    x + 2.0,
                    y + 3.0,
                    width - 4.0,
                    COLUMNS - 7.0,
                    6.0,
                    look.accent,
                );
            }
            self.spots.push((control, place));
        }
    }

    fn paint_row(
        &self,
        painter: &mut Painter,
        fonts: &mut Fonts,
        look: &Look,
        at: usize,
        place: Place,
    ) {
        let tab = self.now();
        let Some(entry) = tab.entry(at) else {
            return;
        };
        let Place { x, y, w, h } = place;
        let middle = y + h / 2.0;
        let chosen = tab.selected.contains(&entry.path);
        let hover = self.hover == Some(Control::Entry(at)) && self.popup.is_none();
        if chosen || hover {
            painter.fill(
                x,
                y,
                w,
                h,
                if chosen {
                    look.raised
                } else {
                    look.solid.into()
                },
            );
        }
        if chosen {
            painter.fill(x, y, 3.0, h, look.accent);
        }
        let line = oneros_draw::Ink {
            color: TEXT,
            alpha: 0.05,
        };
        painter.fill(x, y + h - 1.0, w, 1.0, line);
        let icon = entry.kind().0;
        let color = match (entry.is_folder, chosen) {
            (true, _) => look.accent,
            (false, true) => TEXT,
            _ => look.muted,
        };
        if let Some(thumb) = self.thumbs.get(entry, Size::Normal) {
            let place = Place::new(x + 6.0, y + 4.0, 32.0, h - 9.0);
            show(painter, &thumb, place, 3.0);
        } else if let Some(icon) = self.themed(entry, ICONS.0) {
            picture(painter, &icon, x + 10.0, middle - 12.5, 24.0);
        } else {
            painter.icon(icon, x + 13.0, middle - 9.0, 18.0, color);
        }
        let (date, size) = self.widths();
        let right = x + w;
        let room = right - size - date - x - 58.0;
        let color = if entry.is_hidden() { look.muted } else { TEXT };
        painter.text_within(fonts, &entry.name, x + 44.0, middle, NORMAL, color, room);
        let small = TextStyle::normal(13.0);
        if let Some(changed) = entry.changed.filter(|_| date > 0.0) {
            let text = listing::date(changed, Local::now().date_naive());
            let left = right - size - date;
            painter.text_within(fonts, &text, left, middle, small, look.muted, date - 8.0);
        }
        if let Some(bytes) = entry.size {
            let text = listing::size(bytes);
            let left = right - 10.0 - fonts.width(&text, small, painter.scale());
            painter.text(fonts, &text, left, middle, small, look.muted);
        }
    }

    fn paint_tile(
        &self,
        painter: &mut Painter,
        fonts: &mut Fonts,
        look: &Look,
        at: usize,
        place: Place,
    ) {
        let tab = self.now();
        let Some(entry) = tab.entry(at) else {
            return;
        };
        let Place { x, y, w, h } = place;
        let chosen = tab.selected.contains(&entry.path);
        if chosen {
            painter.rounded(x, y, w, h, 9.0, look.raised);
        } else if self.hover == Some(Control::Entry(at)) && self.popup.is_none() {
            painter.rounded(x, y, w, h, 9.0, look.solid);
        }
        let color = match (entry.is_folder, chosen) {
            (true, _) => look.accent,
            (false, true) => TEXT,
            _ => look.muted,
        };
        let center = x + w / 2.0;
        if let Some(thumb) = self.thumbs.get(entry, Size::Normal) {
            let place = Place::new(center - PICTURE.0 / 2.0, y + 10.0, PICTURE.0, PICTURE.1);
            show(painter, &thumb, place, 5.0);
        } else if let Some(icon) = self.themed(entry, ICONS.1) {
            let top = y + 10.0 + (PICTURE.1 - 64.0) / 2.0;
            picture(painter, &icon, center - 32.0, top, 64.0);
        } else {
            let top = y + 10.0 + (PICTURE.1 - 44.0) / 2.0;
            painter.icon(entry.kind().0, center - 22.0, top, 44.0, color);
        }
        let room = w - 14.0;
        let width = fonts.width(&entry.name, NORMAL, painter.scale()).min(room);
        let left = center - width / 2.0;
        painter.text_within(fonts, &entry.name, left, y + 107.0, NORMAL, TEXT, room);
        let text = entry
            .size
            .map_or_else(|| entry.kind().1.to_owned(), listing::size);
        painter.centered(fonts, &text, center, y + 128.0, SMALL, look.muted);
    }

    fn paint_details(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        let (x, bottom) = (self.size.0 - DETAILS, self.size.1 - FOOT);
        painter.fill(x, HEAD, DETAILS, bottom - HEAD, look.solid);
        painter.fill(x, HEAD, 1.0, bottom - HEAD, look.line);
        let (left, room) = (x + 18.0, DETAILS - 36.0);
        let mut y = HEAD + 22.0;
        let tab = self.now();
        let thumb = tab.single().and_then(|entry| {
            let normal = || self.thumbs.get(entry, Size::Normal);
            self.thumbs.get(entry, Size::Large).or_else(normal)
        });
        let (icon, title, mut facts) = if let Some(entry) = tab.single() {
            let (icon, kind) = entry.kind();
            let mut facts = vec![("Rodzaj", kind.to_owned())];
            if let Some(bytes) = entry.size {
                facts.push(("Rozmiar", listing::size(bytes)));
            }
            if let Some(changed) = entry.changed {
                let name = if self.in_trash() {
                    "Usunięto"
                } else {
                    "Zmieniono"
                };
                facts.push((name, listing::date(changed, Local::now().date_naive())));
            }
            if entry.is_link
                && let Ok(target) = std::fs::read_link(&entry.path)
            {
                facts.push(("Link do", short(&target)));
            }
            (icon, entry.name.clone(), facts)
        } else {
            let number = match tab.selected.len() {
                0 => tab.shown.len(),
                chosen => chosen,
            };
            let title = if tab.selected.is_empty() {
                tab.title()
            } else {
                "Zaznaczone".to_owned()
            };
            let facts = vec![("Zawiera", listing::count(number))];
            (self.icon_of(&tab.location), title, facts)
        };
        if let Some(thumb) = thumb {
            if let Some((width, height)) = thumb.size {
                facts.push(("Wymiary", format!("{width} × {height}")));
            }
            // As much room as a picture of this shape needs.
            let picture = &thumb.picture;
            let shape = picture.height() as f32 / picture.width() as f32;
            let high = (LARGE.0 * shape).min(LARGE.1).min(picture.height() as f32);
            show(painter, &thumb, Place::new(left, y, LARGE.0, high), 6.0);
            y += high + 24.0;
        } else {
            let themed = match tab.single() {
                Some(entry) => self.themed(entry, ICONS.1),
                None => self.shelf.instead(place_names(icon), ICONS.1),
            };
            match themed {
                Some(icon) => picture(painter, &icon, left - 4.0, y - 8.0, 64.0),
                None => painter.icon(icon, left, y, 46.0, look.accent),
            }
            y += 72.0;
        }
        let style = TextStyle::strong(16.0);
        painter.text_within(fonts, &title, left, y, style, TEXT, room);
        y += 34.0;
        for (name, text) in facts {
            painter.text(fonts, name, left, y, SMALL, look.muted);
            painter.text_within(fonts, &text, left + 78.0, y, SMALL, TEXT, room - 78.0);
            y += 23.0;
        }
        if let Some((_, lines)) = self.preview.as_ref().filter(|p| !p.1.is_empty()) {
            let height = 16.0 + lines.len() as f32 * 18.0;
            if y + height < bottom - 60.0 {
                painter.rounded(left, y, room, height, 8.0, GROUND);
                for (row, line) in lines.iter().enumerate() {
                    let middle = y + 17.0 + row as f32 * 18.0;
                    painter.text_within(fonts, line, left + 10.0, middle, SMALL, SOFT, room - 20.0);
                }
                y += height + 14.0;
            }
        }
        let (text, action) = if self.in_trash() {
            ("Przywróć", Action::Restore)
        } else {
            ("Otwórz", Action::Open)
        };
        if self.now().single().is_some() && y + 40.0 < bottom {
            let control = Control::Do(action);
            let place = Place::new(left, y, room, 38.0);
            let touch = self.touch(control);
            button(painter, fonts, look, text, place, true, touch);
            self.spots.push((control, place));
        }
    }

    fn paint_foot(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        let (width, y) = (self.size.0, self.size.1 - FOOT);
        painter.fill(0.0, y, width, FOOT, look.solid);
        painter.fill(0.0, y, width, 1.0, look.line);
        let middle = y + FOOT / 2.0 + 0.5;
        let mut right = width - 14.0;
        let scale = painter.scale();
        if self.job.is_some() {
            let control = Control::Do(Action::Stop);
            let used = fonts.width("Przerwij", STRONG, scale);
            right -= used;
            let touch = self.touch(control);
            let color = if touch.hover || touch.focus {
                TEXT
            } else {
                look.accent
            };
            painter.text(fonts, "Przerwij", right, middle, STRONG, color);
            self.spots
                .push((control, Place::new(right - 6.0, y, used + 12.0, FOOT)));
        } else {
            let arrow = if self.view.backwards { "↓" } else { "↑" };
            let text = format!("Kolejność: {} {arrow}", self.view.order.text());
            right -= fonts.width(&text, SMALL, scale);
            painter.text(fonts, &text, right, middle, SMALL, look.muted);
        }
        let room = right - 34.0;
        if let Some(message) = &self.message {
            painter.icon(Icon::Warning, 14.0, middle - 7.0, 14.0, WARNING);
            painter.text_within(fonts, message, 34.0, middle, SMALL, WARNING, room - 20.0);
            return;
        }
        let text = match &self.job {
            Some(job) => job.text(),
            None => self.summary(),
        };
        painter.text_within(fonts, &text, 14.0, middle, SMALL, look.muted, room);
    }

    fn summary(&self) -> String {
        let tab = self.now();
        if tab.selected.is_empty() {
            return listing::count(tab.shown.len());
        }
        let chosen = tab.all().filter(|e| tab.selected.contains(&e.path));
        let bytes: u64 = chosen.filter_map(|entry| entry.size).sum();
        let mut text = format!("Zaznaczono {} z {}", tab.selected.len(), tab.shown.len());
        if bytes > 0 {
            text += &format!(", {}", listing::size(bytes));
        }
        text
    }
}

/// The folders on the way, from the home directory if it is on it.
fn crumbs(folder: &Path) -> Vec<PathBuf> {
    let home = home().ok();
    let mut way = Vec::new();
    for path in folder.ancestors() {
        way.push(path.to_owned());
        if home.as_deref() == Some(path) {
            break;
        }
    }
    way.reverse();
    way
}

fn crumb(path: &Path) -> String {
    if home().is_ok_and(|home| home == path) {
        return "Katalog domowy".to_owned();
    }
    match path.file_name() {
        None => "System".to_owned(),
        Some(name) => name.to_string_lossy().into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::tests::Playground;
    use oneros_core::appearance::Appearance;
    use oneros_ui::{App as _, Button, Clip, Held, Input, Key, Request};

    struct Window {
        browser: Browser,
        painter: Painter,
        fonts: Fonts,
    }

    impl Window {
        fn new(p: &Playground, size: (u32, u32)) -> Self {
            let mut browser = Browser::new(p.0.clone()).unwrap();
            browser.resized((size.0 as f32, size.1 as f32));
            let mut window = Self {
                browser,
                painter: Painter::new(1.0, size).unwrap(),
                fonts: Fonts::default(),
            };
            window.draw();
            window
        }

        fn draw(&mut self) {
            let look = Look::new(&Appearance::default(), None);
            self.browser.draw(&mut self.painter, &mut self.fonts, &look);
        }

        fn input(&mut self, input: Input) -> Vec<Request> {
            let mut requests = Vec::new();
            self.browser.input(input, &mut requests);
            self.draw();
            requests
        }

        fn key(&mut self, key: Key) -> Vec<Request> {
            self.input(Input::Key(key, Held::default()))
        }

        fn type_text(&mut self, text: &str) {
            for c in text.chars() {
                self.key(Key::Character(c));
            }
        }

        fn click(&mut self, control: Control, twice: bool, held: Held) -> Vec<Request> {
            let spots = self.browser.spots.iter();
            let place = spots.rev().find(|s| s.0 == control).unwrap().1;
            self.input(Input::Press {
                at: (place.x + 3.0, place.y + 3.0),
                button: Button::Main,
                twice,
                held,
            })
        }

        fn names(&self) -> Vec<String> {
            self.browser.now().all().map(|e| e.name.clone()).collect()
        }

        fn chosen(&self) -> Vec<String> {
            let chosen = self.browser.now().chosen();
            chosen
                .iter()
                .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
                .collect()
        }

        fn finish(&mut self) {
            while self.browser.job.is_some() {
                std::thread::sleep(std::time::Duration::from_millis(5));
                self.browser.wake();
            }
            self.draw();
        }
    }

    #[test]
    fn everything_fits() {
        let p = Playground::new("fits");
        for at in 0..40 {
            p.file(
                &format!("plik {at} z bardzo długą nazwą, która się nie mieści.txt"),
                "x",
            );
        }
        for size in [(640, 360), (800, 560), (1080, 640), (1900, 1000)] {
            let mut window = Window::new(&p, size);
            for grid in [false, true] {
                window.browser.view.grid = grid;
                window.key(Key::End);
                assert_eq!(window.browser.now().current, Some(39));
                let entry = Control::Entry(39);
                assert!(
                    window
                        .browser
                        .spots
                        .iter()
                        .any(|s| s.0 == entry && s.1.h > 30.0)
                );
                for (control, p) in &window.browser.spots {
                    let inside = p.x >= 0.0 && p.x + p.w <= size.0 as f32 + 0.1;
                    let below = p.y >= 0.0 && p.y + p.h <= size.1 as f32 + 0.1;
                    assert!(inside && below, "{control:?} {p:?} {size:?}");
                }
            }
        }
    }

    #[test]
    fn walks_through_folders() {
        let p = Playground::new("walk");
        p.file("a/b/x.txt", "raz\ndwa");
        p.file("a/.ukryty", "");
        let mut window = Window::new(&p, (1080, 640));
        window.click(Control::Entry(0), false, Held::default());
        window.click(Control::Entry(0), true, Held::default());
        assert_eq!(window.browser.title(), "a");
        assert_eq!(window.names(), ["b"]);
        window.key(Key::Command('h'));
        assert_eq!(window.names(), ["b", ".ukryty"]);
        window.key(Key::Enter);
        window.key(Key::Down);
        assert_eq!(window.browser.preview.as_ref().unwrap().1, ["raz", "dwa"]);
        window.key(Key::Backspace);
        assert_eq!(
            (window.browser.title(), window.chosen()),
            ("a".into(), vec!["b".into()])
        );
        window.click(Control::Back, false, Held::default());
        assert_eq!(window.browser.title(), "b");
        window.click(Control::Forward, false, Held::default());
        assert_eq!(window.browser.title(), "a");
        // The path can be typed.
        window.key(Key::Command('l'));
        window.key(Key::Command('u'));
        window.type_text(p.0.join("a/b").to_str().unwrap());
        window.key(Key::Enter);
        assert_eq!(window.browser.title(), "b");
        window.key(Key::Command('l'));
        window.type_text("/brak");
        window.key(Key::Enter);
        assert!(window.browser.message.is_some());
    }

    #[test]
    fn a_filter_hides_the_selection_too() {
        let p = Playground::new("filter");
        for name in ["Łódź.txt", "lato.txt", "zima.txt"] {
            p.file(name, "");
        }
        let mut window = Window::new(&p, (800, 560));
        window.key(Key::Command('a'));
        assert_eq!(window.chosen().len(), 3);
        window.type_text("lodz");
        assert_eq!(window.names(), ["Łódź.txt"]);
        assert_eq!(
            window.chosen(),
            ["Łódź.txt"],
            "the others cannot be deleted"
        );
        window.key(Key::Escape);
        assert_eq!(window.names().len(), 3);
    }

    #[test]
    fn text_is_pasted_where_one_types() {
        let p = Playground::new("typed");
        p.file("a", "");
        let mut window = Window::new(&p, (800, 560));
        let text = |text: &str| Input::Pasted(Clip::Text(text.to_owned()));
        let mut requests = Vec::new();
        window.key(Key::Command('l'));
        window.key(Key::Command('u'));
        window.browser.input(text("/usr\n/etc"), &mut requests);
        assert_eq!(window.browser.path, Some(Text("/usr".to_owned())));
        window.key(Key::Escape);
        window.key(Key::Command('n'));
        window.key(Key::Command('u'));
        window.browser.input(text("Nowe"), &mut requests);
        window.key(Key::Enter);
        assert_eq!(window.names(), ["Nowe", "a"]);
        window.type_text("x");
        window.browser.input(text("yz"), &mut requests);
        assert_eq!(window.browser.now().filter, Some(Text("xyz".to_owned())));
        window.key(Key::Escape);
        // Otherwise it becomes a file.
        window.browser.input(text("treść"), &mut requests);
        assert_eq!(window.names(), ["Nowe", "a", "Wklejony tekst.txt"]);
    }

    #[test]
    fn files_can_vanish() {
        let p = Playground::new("vanish");
        for name in ["a", "b", "c"] {
            p.file(name, "");
        }
        let mut window = Window::new(&p, (800, 560));
        window.key(Key::End);
        std::fs::remove_file(p.0.join("a")).unwrap();
        window.key(Key::Function(5));
        assert_eq!(window.chosen(), ["c"]);
        assert_eq!(window.browser.now().current, Some(1));
        for name in ["b", "c"] {
            std::fs::remove_file(p.0.join(name)).unwrap();
        }
        window.key(Key::Function(5));
        assert!(window.chosen().is_empty() && window.names().is_empty());
        std::fs::remove_dir(&p.0).unwrap();
        window.key(Key::Function(5));
        assert!(window.browser.now().problem.is_some());
        std::fs::create_dir(&p.0).unwrap();
    }

    #[test]
    fn selects_ranges() {
        let p = Playground::new("range");
        for name in ["a", "b", "c", "d"] {
            p.file(name, "");
        }
        let mut window = Window::new(&p, (800, 560));
        let (shift, control) = (
            Held {
                shift: true,
                ..Held::default()
            },
            Held {
                control: true,
                ..Held::default()
            },
        );
        window.click(Control::Entry(2), false, Held::default());
        window.click(Control::Entry(0), false, shift);
        assert_eq!(window.chosen(), ["a", "b", "c"]);
        window.click(Control::Entry(3), false, shift);
        assert_eq!(window.chosen(), ["c", "d"]);
        window.click(Control::Entry(0), false, control);
        assert_eq!(window.chosen(), ["a", "c", "d"]);
        window.click(Control::Entry(2), false, control);
        assert_eq!(window.chosen(), ["a", "d"]);
        window.click(Control::Entry(1), false, Held::default());
        window.input(Input::Key(Key::Down, shift));
        window.input(Input::Key(Key::Down, shift));
        assert_eq!(window.chosen(), ["b", "c", "d"]);
        window.input(Input::Key(Key::Up, shift));
        assert_eq!(window.chosen(), ["b", "c"]);
    }

    #[test]
    fn makes_renames_and_copies() {
        let p = Playground::new("make");
        p.file("b/zajęte", "");
        let mut window = Window::new(&p, (1080, 640));
        window.key(Key::Command('n'));
        window.key(Key::Command('u'));
        window.key(Key::Enter);
        assert!(window.browser.question.as_ref().unwrap().problem.is_some());
        window.type_text("b");
        window.key(Key::Enter);
        assert!(window.browser.question.is_some(), "the name is taken");
        window.type_text("is");
        window.key(Key::Enter);
        assert_eq!(window.chosen(), ["bis"]);
        window.key(Key::Function(2));
        window.key(Key::Backspace);
        window.key(Key::Enter);
        assert_eq!(window.names(), ["b", "bi"]);

        window.click(Control::Entry(0), false, Held::default());
        let requests = window.key(Key::Command('c'));
        let [Request::Copy(clip)] = &requests[..] else {
            panic!("{requests:?}");
        };
        assert_eq!(window.key(Key::Command('v')), [Request::Paste]);
        window.input(Input::Pasted(clip.clone()));
        window.finish();
        assert_eq!(window.names(), ["b", "b (2)", "bi"]);
        assert_eq!(window.chosen(), ["b (2)"]);
        let paths = vec![p.0.join("b (2)")];
        window.click(Control::Entry(2), true, Held::default());
        window.input(Input::Pasted(Clip::Files { paths, cut: true }));
        window.finish();
        assert_eq!(p.read("bi/b (2)/zajęte"), "");
        assert!(!p.0.join("b (2)").exists());
    }

    #[test]
    fn deletes_for_good_only_in_the_trash() {
        let p = Playground::new("yes");
        p.file("x", "x");
        let mut window = Window::new(&p, (800, 560));
        window.click(Control::Entry(0), false, Held::default());
        // The Delete key is not pressed here: it would use the trash of
        // whoever runs the tests.
        assert!(!window.browser.can(Action::Delete));
    }
}
