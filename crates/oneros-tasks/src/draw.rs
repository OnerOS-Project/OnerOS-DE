//! How the window looks.

use std::time::Instant;

use oneros_core::color::Rgb;
use oneros_draw::{Fonts, Icon, Ink, NORMAL, Painter, STRONG, TextStyle};
use oneros_ui::controls::{SMALL, Touch, button};
use oneros_ui::look::{SOFT, TEXT};
use oneros_ui::parts::{Tool, field, tool};
use oneros_ui::{Look, Place};

use crate::manager::{Control, Manager};
use crate::resources::{Resource, SPAN};
use crate::rows::{Column, Row, View};

const HEAD: f32 = 52.0;
const TILES: f32 = 126.0;
const LOW_TILES: f32 = 88.0;
const COLUMNS: f32 = 34.0;
const ACTIONS: f32 = 56.0;
const FOOT: f32 = 30.0;
const ROW: f32 = 38.0;
const DENSE_ROW: f32 = 32.0;
const TRACK: f32 = 14.0;
const SIDE: f32 = 232.0;
const NARROW: f32 = 900.0;
const CAUTION: Rgb = Rgb::new(0xfb, 0xbf, 0x24);
/// The least width of a column, and of the names.
const LEAST: f32 = 44.0;
const NAMES: f32 = 120.0;
/// The line between columns is this far before the next one.
const EDGE: f32 = 6.0;
const HEADER: TextStyle = TextStyle::strong(12.0);

/// Bytes with a unit, in two parts: "1,5" and "GB".
pub fn amount(bytes: f32) -> (String, &'static str) {
    let units = ["B", "kB", "MB", "GB", "TB"];
    let (mut value, mut unit) = (bytes.max(0.0), 0);
    while value >= 1000.0 && unit + 1 < units.len() {
        value /= 1024.0;
        unit += 1;
    }
    let text = if value < 9.95 && unit > 1 {
        format!("{value:.1}").replace('.', ",")
    } else {
        format!("{value:.0}")
    };
    (text, units[unit])
}

fn size(bytes: u64) -> String {
    let (value, unit) = amount(bytes as f32);
    format!("{value} {unit}")
}

fn rate(bytes: Option<u64>) -> String {
    match bytes {
        None => "–".to_owned(),
        Some(0) => "0".to_owned(),
        Some(bytes) => format!("{}/s", size(bytes)),
    }
}

fn gigabytes(bytes: u64) -> String {
    let value = bytes as f32 / (1024.0 * 1024.0 * 1024.0);
    if value < 99.95 {
        format!("{value:.1}").replace('.', ",")
    } else {
        format!("{value:.0}")
    }
}

fn percent(value: f32) -> String {
    format!("{value:.1}%").replace('.', ",")
}

fn state(letter: char) -> &'static str {
    match letter {
        'R' => "Działa",
        'D' => "Czeka na dysk",
        'T' | 't' => "Wstrzymany",
        'Z' | 'X' => "Zakończony",
        _ => "Czeka",
    }
}

fn priority(nice: i32) -> &'static str {
    match nice {
        ..=-11 => "Bardzo wysoki",
        -10..=-1 => "Wysoki",
        0 => "Normalny",
        1..=10 => "Niski",
        _ => "Bardzo niski",
    }
}

/// One column: its title, right edge or left edge, and whether it is a number.
#[derive(Clone, Copy)]
struct Slot {
    column: Column,
    title: &'static str,
    x: f32,
    w: f32,
    number: bool,
}

impl Manager {
    // Places

    fn narrow(&self) -> bool {
        self.size.0 < NARROW
    }

    fn has_tiles(&self) -> bool {
        matches!(self.view, View::Applications | View::All) && !self.advanced
    }

    fn top(&self) -> f32 {
        let tiles = match (self.has_tiles(), self.narrow()) {
            (false, _) => 0.0,
            (true, true) => LOW_TILES,
            (true, false) => TILES,
        };
        HEAD + tiles + COLUMNS
    }

    pub fn list(&self) -> Place {
        let y = self.top();
        let height = self.size.1 - y - ACTIONS - FOOT;
        Place::new(0.0, y, self.size.0.max(1.0), height.max(1.0))
    }

    pub fn track(&self) -> Place {
        let list = self.list();
        Place::new(list.w - TRACK, list.y, TRACK, list.h)
    }

    pub fn row_height(&self) -> f32 {
        if self.advanced { DENSE_ROW } else { ROW }
    }

    pub fn total(&self) -> f32 {
        self.rows.len() as f32 * self.row_height()
    }

    /// The chart of a resource.
    pub fn chart(&self) -> Place {
        let side = if self.narrow() { 196.0 } else { SIDE };
        let (x, y) = (side + 24.0, HEAD + 92.0);
        let facts = 96.0;
        let height = self.size.1 - y - 26.0 - facts - FOOT;
        let width = (self.size.0 - x - 64.0).max(1.0);
        Place::new(x, y, width, height.max(40.0))
    }

    /// From the left to the right, as many as fit.
    fn columns(&self) -> Vec<Slot> {
        let width = self.size.0 - TRACK;
        let wide: &[(Column, &str, f32, bool)] = match (self.advanced, self.narrow()) {
            (false, true) => &[
                (Column::Processor, "Procesor", 130.0, true),
                (Column::Memory, "Pamięć", 150.0, true),
            ],
            (false, false) => &[
                (Column::Processor, "Procesor", 200.0, true),
                (Column::Memory, "Pamięć", 210.0, true),
                (Column::Disk, "Dysk", 140.0, true),
                (Column::Number, "Numer", 116.0, true),
            ],
            (true, true) => &[
                (Column::State, "Stan", 84.0, false),
                (Column::Processor, "Procesor", 76.0, true),
                (Column::Nice, "Nice", 52.0, true),
                (Column::Number, "Numer", 72.0, true),
                (Column::Memory, "Pamięć", 78.0, true),
                (Column::Disk, "Dysk", 82.0, true),
            ],
            (true, false) => &[
                (Column::State, "Stan", 88.0, false),
                (Column::Processor, "Procesor", 76.0, true),
                (Column::Nice, "Nice", 52.0, true),
                (Column::Number, "Numer", 76.0, true),
                (Column::Memory, "Pamięć", 80.0, true),
                (Column::Disk, "Dysk", 84.0, true),
                (Column::Unit, "Jednostka", 124.0, false),
                (Column::Waits, "Czeka na", 100.0, false),
                (Column::Priority, "Priorytet", 94.0, false),
            ],
        };
        let chosen = |column: &(Column, &str, f32, bool)| {
            let wide = self.widths.get(self.advanced, column.0);
            wide.unwrap_or(column.2).max(LEAST)
        };
        let used: f32 = wide.iter().map(chosen).sum();
        // The names keep some room, however wide the others were made.
        let shrink = ((width - NAMES) / used).min(1.0);
        let first = width - used * shrink;
        let mut slots = vec![Slot {
            column: Column::Name,
            title: "Nazwa",
            x: 12.0,
            w: first - 12.0,
            number: false,
        }];
        let mut x = first;
        for entry in wide {
            let (column, title, _, number) = *entry;
            let w = chosen(entry) * shrink;
            slots.push(Slot {
                column,
                title,
                x,
                w,
                number,
            });
            x += w;
        }
        slots
    }

    /// Left edge of a column.
    pub fn edge(&self, column: Column) -> f32 {
        let slots = self.columns();
        slots
            .iter()
            .find(|s| s.column == column)
            .map_or(0.0, |s| s.x)
    }

    /// Move the left edge of a column, which gives room to its neighbour or
    /// takes it. The names have what is left. Returns whether anything moved.
    pub fn move_edge(&mut self, column: Column, x: f32) -> bool {
        let slots = self.columns();
        let Some(at) = slots.iter().position(|s| s.column == column) else {
            return false;
        };
        let Some((before, slot)) = at.checked_sub(1).map(|b| (slots[b], slots[at])) else {
            return false;
        };
        let least = if at == 1 { NAMES } else { before.x + LEAST };
        let most = (slot.x + slot.w - LEAST).max(least);
        let x = x.clamp(least, most).round();
        if (x - slot.x).abs() < 0.5 {
            return false;
        }
        // What is seen now becomes the choice, also where it was made smaller.
        for other in &slots[1..] {
            self.widths.set(self.advanced, other.column, other.w);
        }
        self.widths.set(self.advanced, column, slot.x + slot.w - x);
        if at > 1 {
            self.widths.set(self.advanced, before.column, x - before.x);
        }
        true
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
        painter.clear(0.0, 0.0, width, height);
        if self.view == View::Resources {
            self.paint_resources(painter, fonts, look);
        } else {
            self.paint_rows(painter, fonts, look);
            // Covers rows that are scrolled half away.
            painter.clear(0.0, 0.0, width, self.top());
            if self.has_tiles() {
                self.paint_tiles(painter, fonts, look);
            }
            self.paint_columns(painter, fonts, look);
            self.paint_actions(painter, fonts, look);
        }
        look.cover(painter, Place::new(0.0, 0.0, width, HEAD));
        painter.fill(0.0, HEAD - 1.0, width, 1.0, look.line);
        self.paint_tools(painter, fonts, look);
        self.paint_foot(painter, fonts, look);
    }

    fn paint_tools(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        let (all, applications) = self.counts();
        let every = if self.narrow() {
            "Wszystkie"
        } else {
            "Wszystkie procesy"
        };
        let views = [
            (View::Applications, format!("Aplikacje {applications}")),
            (View::All, format!("{every} {all}")),
            (View::Tree, "Drzewo".to_owned()),
            (View::Resources, "Zasoby".to_owned()),
        ];
        let (top, height) = (9.0, 34.0);
        let mut x = 12.0;
        for (view, text) in views {
            let control = Control::View(view);
            let (chosen, touch) = (self.view == view, self.touch(control));
            let style = if chosen { STRONG } else { NORMAL };
            let width = fonts.width(&text, style, painter.scale()) + 28.0;
            let (back, color) = match (chosen, touch.hover) {
                (true, _) => (look.accent.into(), look.accent.foreground()),
                (_, true) => (look.line, TEXT),
                _ => (look.raised, SOFT),
            };
            painter.rounded(x, top, width, height, height / 2.0, back);
            if touch.focus {
                painter.outline(x, top, width, height, height / 2.0, TEXT);
            }
            painter.text(fonts, &text, x + 14.0, top + height / 2.0, style, color);
            self.spots
                .push((control, Place::new(x, top, width, height)));
            x += width + 8.0;
        }
        if self.view == View::Resources {
            return;
        }
        let mut right = self.size.0 - 12.0;
        let wide = if self.narrow() {
            // The buttons beside it have the same size here.
            (right - x - 96.0).clamp(90.0, 190.0)
        } else {
            268.0
        };
        let place = Place::new(right - wide, top, wide, height);
        let texts = (Icon::Filter, &self.filter, "Nazwa albo numer");
        field(painter, fonts, look, place, texts, !self.filter.is_empty());
        self.spots.push((Control::Filter, place));
        right -= wide + 8.0;

        let touch = self.touch(Control::Advanced);
        let label = "Zaawansowane";
        let width = if self.narrow() {
            36.0
        } else {
            fonts.width(label, NORMAL, painter.scale()) + 28.0
        };
        let place = Place::new(right - width, top, width, height);
        let (back, color) = match (self.advanced, touch.hover) {
            (true, _) => (look.accent.into(), look.accent.foreground()),
            (_, true) => (look.line, TEXT),
            _ => (look.raised, SOFT),
        };
        painter.rounded(place.x, top, width, height, 8.0, back);
        if touch.focus {
            painter.outline(place.x, top, width, height, 8.0, TEXT);
        }
        let middle = top + height / 2.0;
        if self.narrow() {
            painter.icon(Icon::Columns, place.x + 9.0, middle - 9.0, 18.0, color);
        } else {
            painter.text(fonts, label, place.x + 14.0, middle, NORMAL, color);
        }
        self.spots.push((Control::Advanced, place));
        right -= width + 8.0;

        if self.view == View::Tree && right - 36.0 > x {
            let place = Place::new(right - 36.0, top, 36.0, height);
            let state = Tool {
                enabled: true,
                active: true,
                touch: self.touch(Control::Collapse),
            };
            tool(painter, look, Icon::Collapse, place, state);
            self.spots.push((Control::Collapse, place));
        }
    }

    /// The number of a resource now, and what stands behind it.
    fn value(&self, resource: Resource) -> (String, String) {
        let resources = &self.resources;
        match resource {
            Resource::Processor => (format!("{:.0}", resources.processor), "%".to_owned()),
            Resource::Memory => {
                let memory = resources.memory;
                let rest = format!("z {} GB", gigabytes(memory.total));
                (gigabytes(memory.used()), rest)
            }
            Resource::Disk | Resource::Network => {
                let flow = if resource == Resource::Disk {
                    resources.disk
                } else {
                    resources.network
                };
                let (value, unit) = amount(flow.sum() as f32);
                (value, format!("{unit}/s"))
            }
        }
    }

    /// The right edge of the charts.
    fn newest(&self) -> Instant {
        let last = self.resources.history.back();
        last.map_or_else(Instant::now, |point| point.at)
    }

    /// The last minute as a line above a filled area.
    fn plot(&self, painter: &mut Painter, look: &Look, place: Place, resource: Resource) {
        let Place { x, y, w, h } = place;
        let (now, top) = (self.newest(), self.resources.top(resource));
        let points: Vec<(f32, f32)> = self
            .resources
            .history
            .iter()
            .map(|point| {
                let age = now.duration_since(point.at).as_secs_f32() / SPAN.as_secs_f32();
                let share = (point.value(resource) / top).clamp(0.0, 1.0);
                (x + w * (1.0 - age.min(1.0)), y + h * (1.0 - share))
            })
            .collect();
        painter.area(&points, y + h, look.accent);
    }

    fn paint_tiles(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        let count = Resource::ALL.len() as f32;
        let wide = (self.size.0 - 24.0 - (count - 1.0) * 12.0) / count;
        let height = if self.narrow() { 64.0 } else { 100.0 };
        for (at, resource) in Resource::ALL.into_iter().enumerate() {
            let place = Place::new(12.0 + at as f32 * (wide + 12.0), HEAD + 12.0, wide, height);
            let control = Control::Resource(resource);
            let touch = self.touch(control);
            let Place { x, y, w, h } = place;
            painter.rounded(x, y, w, h, 10.0, look.side);
            let line = if touch.hover || touch.focus {
                look.accent.into()
            } else {
                look.line
            };
            painter.outline(x, y, w, h, 10.0, line);
            painter.text(
                fonts,
                resource.name(),
                x + 13.0,
                y + 19.0,
                SMALL,
                look.muted,
            );
            let (value, rest) = self.value(resource);
            let big = TextStyle::strong(20.0);
            let used = painter.text(fonts, &value, x + 13.0, y + 42.0, big, TEXT);
            let left = x + 20.0 + used;
            painter.text_within(
                fonts,
                &rest,
                left,
                y + 44.0,
                SMALL,
                look.muted,
                x + w - left - 6.0,
            );
            if !self.narrow() {
                let place = Place::new(x + 13.0, y + 62.0, w - 26.0, 26.0);
                self.plot(painter, look, place, resource);
            }
            self.spots.push((control, place));
        }
    }

    fn paint_columns(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        let (y, width) = (self.top() - COLUMNS, self.size.0);
        painter.fill(0.0, y, width, 1.0, look.line);
        painter.fill(0.0, y + COLUMNS - 1.0, width, 1.0, look.line);
        let middle = y + COLUMNS / 2.0;
        let slots = self.columns();
        for slot in slots.iter().copied() {
            let control = Control::Column(slot.column);
            let (chosen, touch) = (self.column == slot.column, self.touch(control));
            let color = if chosen || touch.hover || touch.focus {
                TEXT
            } else {
                look.muted
            };
            let arrow = if chosen { 14.0 } else { 0.0 };
            let room = (slot.w - 18.0 - arrow).max(10.0);
            let used = fonts.width(slot.title, HEADER, painter.scale()).min(room);
            let left = if slot.number {
                slot.x + slot.w - 14.0 - used - arrow
            } else {
                slot.x
            };
            painter.text_within(fonts, slot.title, left, middle, HEADER, color, room);
            if chosen {
                let icon = if self.down { Icon::Down } else { Icon::Up };
                painter.icon(icon, left + used + 3.0, middle - 6.0, 12.0, color);
            }
            if touch.focus {
                painter.fill(left, middle + 9.0, used, 1.0, look.accent);
            }
            self.spots
                .push((control, Place::new(slot.x, y, slot.w, COLUMNS)));
        }
        // Above the columns, so that they get the pointer first.
        for slot in &slots[1..] {
            let on = self.is_edge(slot.column);
            let (color, wide) = if on {
                (look.accent.into(), 2.0)
            } else {
                (look.line, 1.0)
            };
            let left = slot.x - EDGE;
            painter.fill(left, y + 9.0, wide, COLUMNS - 18.0, color);
            let place = Place::new(left - 5.0, y, 11.0, COLUMNS);
            self.spots.push((Control::Edge(slot.column), place));
        }
    }

    fn paint_rows(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        let list = self.list();
        if self.rows.is_empty() {
            let text = if self.filter.is_empty() {
                "Żadna aplikacja nie ma okna"
            } else {
                "Nic nie pasuje"
            };
            let middle = list.y + (list.h / 2.0).min(120.0);
            let center = list.w / 2.0;
            painter.centered(fonts, text, center, middle, NORMAL, look.muted);
            return;
        }
        let height = self.row_height();
        let first = (self.scroll.offset / height) as usize;
        let last = (first + (list.h / height) as usize + 2).min(self.rows.len());
        let columns = self.columns();
        let mut spots = Vec::new();
        for at in first..last {
            let row = &self.rows[at];
            let y = list.y + at as f32 * height - self.scroll.offset;
            let place = Place::new(0.0, y, list.w - TRACK, height);
            let branch = self.paint_row(painter, fonts, look, row, place, &columns);
            let top = y.max(list.y);
            let bottom = (y + height).min(list.y + list.h);
            let seen = |x: f32, w: f32| Place::new(x, top, w, (bottom - top).max(0.0));
            let id = row.process.id;
            spots.push((Control::Row(id), seen(0.0, place.w)));
            if let Some(x) = branch {
                spots.push((Control::Branch(id), seen(x - 5.0, 26.0)));
            }
        }
        self.spots.extend(spots);
        self.scroll.draw(painter, self.track(), self.total());
    }

    /// Returns where the arrow of a branch is.
    fn paint_row(
        &self,
        painter: &mut Painter,
        fonts: &mut Fonts,
        look: &Look,
        row: &Row,
        place: Place,
        columns: &[Slot],
    ) -> Option<f32> {
        let Place { x, y, w, h } = place;
        let middle = y + h / 2.0;
        let id = row.process.id;
        if self.selected == Some(id) {
            painter.fill(x, y, w, h, look.raised);
        } else if matches!(self.hover, Some(Control::Row(at) | Control::Branch(at)) if at == id) {
            painter.fill(x, y, w, h, look.side);
        }
        let line = Ink {
            color: TEXT,
            alpha: 0.07,
        };
        painter.fill(x, y + h - 1.0, w, 1.0, line);
        let mut arrow = None;
        for slot in columns {
            if slot.column == Column::Name {
                let mut left = slot.x;
                if self.view == View::Tree {
                    // Deep families stay readable.
                    let (step, most) = if self.advanced {
                        (10.0, 0.3)
                    } else {
                        (20.0, 0.45)
                    };
                    left += (row.depth as f32 * step).min(slot.w * most);
                    if let Some(open) = row.open {
                        let icon = if open { Icon::Down } else { Icon::Right };
                        painter.icon(icon, left, middle - 7.0, 14.0, SOFT);
                        arrow = Some(left);
                    }
                    left += 24.0;
                }
                let color = if row.application {
                    look.accent
                } else {
                    look.muted
                };
                match self.names.picture(&row.process.name, row.icon) {
                    Some(icon) => {
                        painter.thumbnail(left - 2.0, middle - 10.0, 20.0, 20.0, 0.0, &icon);
                    }
                    None => painter.icon(row.icon, left, middle - 8.0, 16.0, color),
                }
                left += 30.0;
                let lock = if row.locked { 24.0 } else { 0.0 };
                let room = (slot.x + slot.w - left - 10.0 - lock).max(20.0);
                left += painter.text_within(fonts, &row.name, left, middle, NORMAL, TEXT, room);
                if row.locked {
                    painter.icon(Icon::Lock, left + 9.0, middle - 6.0, 12.0, look.muted);
                }
                continue;
            }
            self.paint_cell(painter, fonts, look, row, *slot, middle);
        }
        arrow
    }

    fn paint_cell(
        &self,
        painter: &mut Painter,
        fonts: &mut Fonts,
        look: &Look,
        row: &Row,
        slot: Slot,
        middle: f32,
    ) {
        let process = &row.process;
        let text = match slot.column {
            Column::Name => return,
            Column::State => state(process.state).to_owned(),
            Column::Processor => percent(process.cpu),
            Column::Nice => process.nice.to_string(),
            Column::Number => process.id.pid.to_string(),
            Column::Memory => size(process.memory),
            Column::Disk => rate(process.disk),
            Column::Unit => process.unit.clone(),
            Column::Waits if process.waits.is_empty() => "–".to_owned(),
            Column::Waits => process.waits.clone(),
            Column::Priority => priority(process.nice).to_owned(),
        };
        if !slot.number {
            painter.text_within(fonts, &text, slot.x, middle, NORMAL, SOFT, slot.w - 10.0);
            return;
        }
        let room = (slot.w - 16.0).max(10.0);
        let used = fonts.width(&text, NORMAL, painter.scale()).min(room);
        let right = slot.x + slot.w - 14.0;
        painter.text_within(fonts, &text, right - used, middle, NORMAL, SOFT, room + 1.0);
        let share = match slot.column {
            _ if self.advanced => return,
            Column::Processor => process.cpu / 100.0,
            Column::Memory => process.memory as f32 / (self.resources.memory.total as f32).max(1.0),
            _ => return,
        };
        let wide = if self.narrow() { 36.0 } else { 66.0 };
        let left = right - 62.0 - wide;
        if left < slot.x {
            return;
        }
        let back = if self.selected == Some(process.id) {
            look.line
        } else {
            look.raised
        };
        painter.rounded(left, middle - 2.0, wide, 4.0, 2.0, back);
        // Small shares stay visible, but nothing is not a little.
        let used = (wide * share.clamp(0.0, 1.0)).max(2.0);
        if share > 0.0005 {
            painter.rounded(left, middle - 2.0, used, 4.0, 2.0, look.accent);
        }
    }

    fn paint_actions(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        let (width, y) = (self.size.0, self.size.1 - FOOT - ACTIONS);
        look.cover(painter, Place::new(0.0, y, width, ACTIONS));
        painter.fill(0.0, y, width, 1.0, look.line);
        let middle = y + ACTIONS / 2.0;
        let (mut buttons, mut left) = (Vec::new(), 14.0);
        let room = width - 230.0;
        if let Some(ask) = &self.ask {
            painter.icon(Icon::Warning, 14.0, middle - 9.0, 18.0, CAUTION);
            left += 32.0;
            let (question, detail) = if ask.force {
                ("Wymusić zakończenie", "Niezapisane zmiany przepadną.")
            } else if ask.windows.is_empty() {
                ("Zakończyć", "Proces zostanie poproszony o zakończenie.")
            } else {
                (
                    "Zakończyć",
                    "Program zostanie poproszony o zamknięcie i może zapytać o zapis.",
                )
            };
            let text = format!("{question}: {}?", ask.name);
            painter.text_within(fonts, &text, left, middle - 8.0, STRONG, TEXT, room - 32.0);
            painter.text_within(
                fonts,
                detail,
                left,
                middle + 9.0,
                SMALL,
                look.muted,
                room - 32.0,
            );
            let agree = if ask.force { "Wymuś" } else { "Zakończ" };
            buttons.push((Control::Agree, agree, true));
            buttons.push((Control::Cancel, "Anuluj", false));
        } else {
            let text = match (&self.message, self.chosen()) {
                (Some((message, _)), _) => message.clone(),
                (_, Some(row)) if row.locked => {
                    format!("{}: tego procesu nie można tu zakończyć", row.name)
                }
                (_, Some(row)) => format!("{}, numer {}", row.name, row.process.id.pid),
                _ => "Zaznacz proces, żeby go zakończyć.".to_owned(),
            };
            painter.text_within(fonts, &text, left, middle, NORMAL, look.muted, room);
            if self.chosen().is_some_and(|row| !row.locked) {
                buttons.push((Control::End, "Zakończ", true));
                buttons.push((Control::Force, "Wymuś", false));
            }
        }
        let mut right = width - 14.0;
        let first = self.spots.len();
        for (control, text, main) in buttons {
            let wide = fonts.width(text, STRONG, painter.scale()) + 34.0;
            let place = Place::new(right - wide, middle - 18.0, wide, 36.0);
            let touch = self.touch(control);
            button(painter, fonts, look, text, place, main, touch);
            self.spots.push((control, place));
            right -= wide + 10.0;
        }
        // The keyboard goes from the left to the right.
        self.spots[first..].reverse();
    }

    fn paint_foot(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        let (width, y) = (self.size.0, self.size.1 - FOOT);
        look.cover(painter, Place::new(0.0, y, width, FOOT));
        painter.fill(0.0, y, width, 1.0, look.line);
        let middle = y + FOOT / 2.0 + 0.5;
        let resources = &self.resources;
        let memory = resources.memory;
        let mut text = format!(
            "Procesor {:.0}%, pamięć {} z {} GB",
            resources.processor,
            gigabytes(memory.used()),
            gigabytes(memory.total)
        );
        if self.advanced && !self.narrow() {
            text += &format!(". Obciążenie 1, 5 i 15 min: {}", resources.load);
        }
        let pace = format!("Odświeżanie: co {} s", self.seconds());
        let wide = fonts.width(&pace, SMALL, painter.scale());
        let left = width - 14.0 - wide;
        painter.text_within(fonts, &text, 14.0, middle, SMALL, look.muted, left - 30.0);
        let touch = self.touch(Control::Pace);
        let color = if touch.hover || touch.focus {
            TEXT
        } else {
            SOFT
        };
        painter.text(fonts, &pace, left, middle, SMALL, color);
        if touch.focus {
            painter.fill(left, middle + 9.0, wide, 1.0, look.accent);
        }
        let place = Place::new(left - 8.0, y, wide + 22.0, FOOT);
        self.spots.push((Control::Pace, place));
    }

    fn paint_resources(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        let bottom = self.size.1 - FOOT;
        let chart = self.chart();
        let side = chart.x - 24.0;
        look.cover(painter, Place::new(0.0, HEAD, side, bottom - HEAD));
        painter.fill(side - 1.0, HEAD, 1.0, bottom - HEAD, look.line);
        for (at, resource) in Resource::ALL.into_iter().enumerate() {
            let control = Control::Resource(resource);
            let (chosen, touch) = (self.resource == resource, self.touch(control));
            let place = Place::new(10.0, HEAD + 12.0 + at as f32 * 66.0, side - 20.0, 60.0);
            let Place { x, y, w, h } = place;
            if chosen || touch.hover {
                painter.rounded(x, y, w, h, 9.0, look.raised);
            }
            if chosen {
                painter.rounded(x, y + 16.0, 3.0, h - 32.0, 1.5, look.accent);
            }
            if touch.focus {
                painter.outline(x, y, w, h, 9.0, look.accent);
            }
            let picture = Place::new(x + 12.0, y + 14.0, 56.0, 32.0);
            painter.rounded(picture.x, picture.y, picture.w, picture.h, 4.0, look.well);
            self.plot(painter, look, picture, resource);
            let (left, room) = (x + 80.0, w - 86.0);
            painter.text_within(fonts, resource.name(), left, y + 21.0, STRONG, TEXT, room);
            let (value, rest) = self.value(resource);
            let text = format!("{value} {rest}");
            painter.text_within(fonts, &text, left, y + 40.0, SMALL, look.muted, room);
            self.spots.push((control, place));
        }
        let (left, room) = (chart.x, chart.w + 40.0);
        let title = TextStyle::strong(16.0);
        painter.text(fonts, self.resource.name(), left, HEAD + 28.0, title, TEXT);
        let about = self.about();
        let used = fonts.width(&about, SMALL, painter.scale()).min(room - 90.0);
        let right = left + room - used;
        painter.text_within(
            fonts,
            &about,
            right,
            HEAD + 28.0,
            SMALL,
            look.muted,
            room - 90.0,
        );
        let (value, rest) = self.value(self.resource);
        let big = TextStyle::strong(28.0);
        let used = painter.text(fonts, &value, left, HEAD + 62.0, big, TEXT);
        painter.text(
            fonts,
            &rest,
            left + used + 8.0,
            HEAD + 66.0,
            NORMAL,
            look.muted,
        );
        self.paint_chart(painter, fonts, look, chart);
        self.paint_facts(painter, fonts, look, chart);
    }

    fn about(&self) -> String {
        let resources = &self.resources;
        match self.resource {
            Resource::Processor => {
                let count = resources.processors.len();
                let word = match (count, count % 10, count % 100) {
                    (1, ..) => "rdzeń",
                    (_, 2..=4, tens) if !(12..=14).contains(&tens) => "rdzenie",
                    _ => "rdzeni",
                };
                let speed = resources.speed;
                let speed = speed.map(|s| format!(", {s:.1} GHz").replace('.', ","));
                format!("{count} {word}{}", speed.unwrap_or_default())
            }
            Resource::Memory => "Używana, bez pamięci podręcznej".to_owned(),
            Resource::Disk => "Odczyt i zapis wszystkich dysków".to_owned(),
            Resource::Network => "Odbiór i wysyłanie".to_owned(),
        }
    }

    fn label(&self, value: f32) -> String {
        match self.resource {
            Resource::Processor => format!("{value:.0}%"),
            Resource::Memory => format!("{} GB", gigabytes(value as u64)),
            Resource::Disk | Resource::Network => {
                let (value, unit) = amount(value);
                format!("{value} {unit}/s")
            }
        }
    }

    fn paint_chart(&self, painter: &mut Painter, fonts: &mut Fonts, look: &Look, chart: Place) {
        let Place { x, y, w, h } = chart;
        let top = self.resources.top(self.resource);
        let grid = Ink {
            color: TEXT,
            alpha: 0.1,
        };
        for share in [0.0, 0.5, 1.0] {
            let level = y + h * (1.0 - share);
            painter.fill(x, level.round(), w, 1.0, grid);
            let text = self.label(top * share);
            painter.text_within(fonts, &text, x + w + 8.0, level, SMALL, look.muted, 56.0);
        }
        self.plot(painter, look, chart, self.resource);
        let under = y + h + 14.0;
        painter.text(fonts, "60 s temu", x, under, SMALL, look.muted);
        painter.centered(fonts, "30 s", x + w / 2.0, under, SMALL, look.muted);
        let end = fonts.width("teraz", SMALL, painter.scale());
        painter.text(fonts, "teraz", x + w - end, under, SMALL, look.muted);

        // The value under the pointer, or the nearest one to it.
        let Some((pointer, _)) = self.pointer.filter(|(px, py)| chart.has(*px, *py)) else {
            return;
        };
        let now = self.newest();
        let place = |at: Instant| {
            let age = now.duration_since(at).as_secs_f32() / SPAN.as_secs_f32();
            x + w * (1.0 - age)
        };
        let points = self.resources.history.iter();
        let near = points.filter(|point| place(point.at) >= x).min_by(|a, b| {
            let far = |at: Instant| (place(at) - pointer).abs();
            far(a.at).total_cmp(&far(b.at))
        });
        let Some(point) = near else {
            return;
        };
        let value = point.value(self.resource);
        let (px, py) = (place(point.at), y + h * (1.0 - (value / top).min(1.0)));
        painter.fill(px.round(), y, 1.0, h, look.line);
        painter.rounded(px - 5.0, py - 5.0, 10.0, 10.0, 5.0, look.well);
        painter.rounded(px - 4.0, py - 4.0, 8.0, 8.0, 4.0, look.accent);
        let (text, age) = (
            self.label(value),
            format!("{} s temu", now.duration_since(point.at).as_secs()),
        );
        let scale = painter.scale();
        let first = fonts.width(&text, STRONG, scale);
        let wide = first + fonts.width(&age, SMALL, scale) + 28.0;
        let left = (px + 10.0).min(x + w - wide);
        painter.rounded(left, y + 8.0, wide, 28.0, 7.0, look.raised);
        painter.outline(left, y + 8.0, wide, 28.0, 7.0, look.line);
        painter.text(fonts, &text, left + 10.0, y + 22.0, STRONG, TEXT);
        painter.text(
            fonts,
            &age,
            left + 18.0 + first,
            y + 22.0,
            SMALL,
            look.muted,
        );
    }

    fn facts(&self) -> Vec<(String, String)> {
        let resources = &self.resources;
        let fact = |name: &str, value: String| (name.to_owned(), value);
        match self.resource {
            Resource::Processor => {
                let cores = resources.processors.iter().enumerate();
                let mut facts: Vec<_> = cores
                    .take(4)
                    .map(|(at, value)| (format!("Rdzeń {}", at + 1), format!("{value:.0}%")))
                    .collect();
                facts.push(fact("Procesy", self.counts().0.to_string()));
                if let Some(degrees) = resources.temperature {
                    facts.push(fact("Temperatura", format!("{degrees:.0} °C")));
                }
                facts
            }
            Resource::Memory => {
                let memory = resources.memory;
                let swap = memory.swap_total.saturating_sub(memory.swap_free);
                let mut facts = vec![
                    fact("Dostępna", size(memory.available)),
                    fact("Podręczna", size(memory.cached)),
                ];
                if memory.swap_total > 0 {
                    let text = format!("{} z {}", size(swap), size(memory.swap_total));
                    facts.push(fact("Wymiana", text));
                }
                facts
            }
            Resource::Disk => vec![
                fact("Odczyt", rate(Some(resources.disk.into))),
                fact("Zapis", rate(Some(resources.disk.out))),
            ],
            Resource::Network => vec![
                fact("Odbiór", rate(Some(resources.network.into))),
                fact("Wysyłanie", rate(Some(resources.network.out))),
            ],
        }
    }

    fn paint_facts(&self, painter: &mut Painter, fonts: &mut Fonts, look: &Look, chart: Place) {
        let y = chart.y + chart.h + 34.0;
        let facts = self.facts();
        let wide = ((chart.w + 40.0) / facts.len().max(1) as f32).min(170.0);
        for (at, (name, value)) in facts.iter().enumerate() {
            let x = chart.x + at as f32 * wide;
            let room = wide - 8.0;
            painter.text_within(fonts, name, x, y + 12.0, SMALL, look.muted, room);
            let style = TextStyle::strong(15.0);
            painter.text_within(fonts, value, x, y + 34.0, style, TEXT, room);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manager::tests::manager;
    use oneros_core::appearance::Appearance;
    use oneros_ui::App as _;

    #[test]
    fn amounts_are_short() {
        let text = |bytes: u64| size(bytes);
        assert_eq!(text(0), "0 B");
        assert_eq!(text(24 << 10), "24 kB");
        assert_eq!(text(1_600_000), "1,5 MB");
        assert_eq!(text(412 << 20), "412 MB");
        assert_eq!(rate(None), "–");
        assert_eq!(gigabytes(2 << 30), "2,0");
    }

    #[test]
    fn everything_fits_in_every_view() {
        let look = Look::new(&Appearance::default(), None);
        let mut fonts = Fonts::default();
        for size in [(1080.0, 660.0), (800.0, 480.0), (640.0, 420.0)] {
            let mut painter = Painter::new(1.0, (size.0 as u32, size.1 as u32)).unwrap();
            for view in [View::Applications, View::All, View::Tree, View::Resources] {
                for advanced in [false, true] {
                    let mut manager = manager(size);
                    manager.view = view;
                    manager.advanced = advanced;
                    manager.arrange();
                    manager.selected = manager.rows.first().map(|row| row.process.id);
                    manager.draw(&mut painter, &mut fonts, &look);
                    let mut tools: Vec<Place> = Vec::new();
                    for (control, place) in &manager.spots {
                        let inside = place.x >= 0.0
                            && place.x + place.w <= size.0
                            && place.y + place.h <= size.1;
                        assert!(inside, "{size:?} {view:?} {control:?} {place:?}");
                        if place.y < HEAD {
                            tools.push(*place);
                        }
                    }
                    tools.sort_by(|a, b| a.x.total_cmp(&b.x));
                    for pair in tools.windows(2) {
                        assert!(pair[0].x + pair[0].w <= pair[1].x, "{size:?} {pair:?}");
                    }
                }
            }
        }
    }
}
