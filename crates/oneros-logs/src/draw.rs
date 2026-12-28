//! How the window looks.

use chrono::{Local, NaiveDate, NaiveDateTime};
use oneros_core::color::Rgb;
use oneros_draw::{Fonts, Icon, Ink, NORMAL, Painter, STRONG, TextStyle};
use oneros_ui::controls::{SMALL, Touch, WARNING as ERROR};
use oneros_ui::look::{SOFT, TEXT};
use oneros_ui::parts::{Tool, field, side_row, tool};
use oneros_ui::{Look, Place};

use crate::record::{Level, Record};
use crate::source::Source;
use crate::viewer::{Control, Viewer};

const HEAD: f32 = 52.0;
const COLUMNS: f32 = 30.0;
const FOOT: f32 = 30.0;
const ROW: f32 = 28.0;
const DETAILS: f32 = 168.0;
const SIDE_ROW: f32 = 34.0;
const TRACK: f32 = 14.0;
const WARNING: Rgb = Rgb::new(0xfb, 0xbf, 0x24);

fn time(time: NaiveDateTime, today: NaiveDate) -> String {
    let format = if time.date() == today {
        "%H:%M:%S"
    } else {
        "%d.%m %H:%M:%S"
    };
    time.format(format).to_string()
}

/// Break text into lines, at most `most` of them.
fn wrap(text: &str, room: f32, most: usize, width: &mut dyn FnMut(&str) -> f32) -> Vec<String> {
    let mut lines = Vec::new();
    let space = width("a a") - width("aa");
    for part in text.lines() {
        let (mut line, mut used) = (String::new(), 0.0);
        for word in part.split(' ') {
            let mut word = word;
            let mut wide = width(word);
            if used > 0.0 && used + space + wide > room {
                lines.push(std::mem::take(&mut line));
                used = 0.0;
            }
            // Such as a long path.
            while wide > room && lines.len() < most {
                let mut count = (word.chars().count() as f32 * room / wide) as usize;
                let cut = loop {
                    count = count.max(1);
                    let cut = word.char_indices().nth(count).map_or(word.len(), |c| c.0);
                    if count == 1 || width(&word[..cut]) <= room {
                        break cut;
                    }
                    count -= 1;
                };
                lines.push(word[..cut].to_owned());
                word = &word[cut..];
                wide = width(word);
            }
            if lines.len() >= most {
                break;
            }
            if !line.is_empty() {
                line.push(' ');
                used += space;
            }
            line.push_str(word);
            used += wide;
        }
        lines.push(line);
        if lines.len() >= most {
            break;
        }
    }
    lines.truncate(most);
    lines
}

impl Viewer {
    // Places

    fn side(&self) -> f32 {
        if self.size.0 < 900.0 { 194.0 } else { 222.0 }
    }

    fn details(&self) -> f32 {
        if self.selected.is_none() {
            0.0
        } else {
            // Leaves some of the list on low windows.
            DETAILS.min(self.size.1 * 0.4)
        }
    }

    pub fn list(&self) -> Place {
        let (x, y) = (self.side(), HEAD + COLUMNS);
        let height = self.size.1 - y - FOOT - self.details();
        Place::new(x, y, (self.size.0 - x).max(1.0), height.max(1.0))
    }

    pub fn track(&self) -> Place {
        let list = self.list();
        Place::new(list.x + list.w - TRACK, list.y, TRACK, list.h)
    }

    pub fn row_height(&self) -> f32 {
        ROW
    }

    pub fn total(&self) -> f32 {
        self.shown.len() as f32 * ROW
    }

    /// Widths of the columns for the time and the program.
    fn widths(&self) -> (f32, f32) {
        let time = if self.has_priorities() { 118.0 } else { 0.0 };
        (time, if self.size.0 < 900.0 { 110.0 } else { 150.0 })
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
        self.paint_entries(painter, fonts, look);
        self.paint_columns(painter, fonts, look);
        self.paint_details(painter, fonts, look);
        self.paint_side(painter, fonts, look);
        look.cover(painter, Place::new(0.0, 0.0, width, HEAD));
        painter.fill(0.0, HEAD - 1.0, width, 1.0, look.line);
        self.paint_tools(painter, fonts, look);
        self.paint_foot(painter, fonts, look);
    }

    fn paint_tools(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        let mut right = self.size.0 - 12.0;
        let (top, height) = (8.0, 36.0);
        let refresh = Place::new(right - 36.0, top, 36.0, height);
        let state = Tool {
            enabled: true,
            active: false,
            touch: self.touch(Control::Refresh),
        };
        tool(painter, look, Icon::Restart, refresh, state);
        self.spots.push((Control::Refresh, refresh));
        right -= 46.0;
        // Files do not say how important a line is.
        if self.has_priorities() {
            let choices = [
                ("Błędy", Some("err")),
                ("Ostrzeżenia", Some("warning")),
                ("Wszystko", None),
            ];
            let end = right;
            let mut spots = Vec::new();
            for (text, priority) in choices {
                let width = fonts.width(text, NORMAL, painter.scale()) + 26.0;
                right -= width;
                spots.push((text, priority, Place::new(right, top, width, height)));
            }
            painter.rounded(right, top, end - right, height, 8.0, look.well);
            painter.outline(right, top, end - right, height, 8.0, look.line);
            for (text, priority, place) in spots {
                let control = Control::Priority(priority);
                let (chosen, touch) = (self.wish.priority == priority, self.touch(control));
                let Place { x, y, w, h } = place;
                if chosen {
                    painter.rounded(x + 3.0, y + 3.0, w - 6.0, h - 6.0, 6.0, look.raised);
                    painter.fill(x + 13.0, y + h - 7.0, w - 26.0, 2.0, look.accent);
                }
                if touch.focus {
                    painter.outline(x + 2.0, y + 2.0, w - 4.0, h - 4.0, 6.0, look.accent);
                }
                let color = if chosen || touch.hover {
                    TEXT
                } else {
                    look.muted
                };
                painter.text(fonts, text, x + 13.0, y + h / 2.0 - 1.0, NORMAL, color);
                self.spots.push((control, place));
            }
            right -= 10.0;
        }
        let place = Place::new(12.0, top, (right - 12.0).max(80.0), height);
        let texts = (Icon::Search, self.search.0.as_str(), "Szukaj we wpisach");
        field(
            painter,
            fonts,
            look,
            place,
            texts,
            !self.search.0.is_empty(),
        );
        self.spots.push((Control::Search, place));
    }

    fn paint_side(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        let (side, bottom) = (self.side(), self.size.1 - FOOT);
        look.cover(painter, Place::new(0.0, HEAD, side, bottom - HEAD));
        painter.fill(side - 1.0, HEAD, 1.0, bottom - HEAD, look.line);
        let title = TextStyle::strong(12.0);
        let mut rows = Vec::new();
        let is_desktop = |source: &Source| source.is_desktop();
        for (text, desktop) in [("System", false), ("Pulpit OnerOS", true)] {
            let of_kind = self.sources.iter().enumerate();
            let of_kind: Vec<_> = of_kind.filter(|s| is_desktop(s.1) == desktop).collect();
            if !of_kind.is_empty() {
                rows.push((text.to_owned(), None));
            }
            for (at, source) in of_kind {
                let row = (source.icon, Control::Source(at), at == self.source);
                rows.push((source.name.clone(), Some(row)));
            }
        }
        // On low windows, closer together rather than out of reach.
        let titles = rows.iter().filter(|row| row.1.is_none()).count();
        let count = (rows.len() - titles).max(1) as f32;
        let room = bottom - HEAD - 14.0 - titles as f32 * 26.0;
        let each = (room / count).clamp(20.0, SIDE_ROW);
        let mut y = HEAD + 10.0;
        for (text, row) in rows {
            let height = if row.is_some() { each } else { 26.0 };
            if y + height > bottom {
                return;
            }
            let Some((icon, control, chosen)) = row else {
                painter.text(fonts, &text, 20.0, y + 11.0, title, look.muted);
                y += height;
                continue;
            };
            let place = Place::new(10.0, y, side - 20.0, each - 2.0);
            let touch = self.touch(control);
            side_row(painter, fonts, look, place, (icon, &text), chosen, touch);
            if touch.focus {
                painter.outline(place.x, place.y, place.w, place.h, 8.0, look.accent);
            }
            self.spots.push((control, place));
            y += height;
        }
    }

    fn paint_columns(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        let list = self.list();
        let middle = HEAD + COLUMNS / 2.0;
        painter.clear(list.x, HEAD, list.w, COLUMNS);
        painter.fill(list.x, HEAD + COLUMNS - 1.0, list.w, 1.0, look.line);
        let (time, source) = self.widths();
        let left = list.x + 34.0;
        let style = TextStyle::strong(12.0);
        for (text, x, width) in [
            ("Czas", left, time),
            ("Program", left + time, source),
            ("Wiadomość", left + time + source, 100.0),
        ] {
            if width > 0.0 {
                painter.text(fonts, text, x, middle, style, look.muted);
            }
        }
    }

    fn paint_entries(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        let list = self.list();
        if self.shown.is_empty() {
            let text = match (&self.problem, &self.reader) {
                (Some(problem), _) => problem,
                _ if !self.records.is_empty() => "Nic nie pasuje",
                (_, Some(reader)) if !reader.has_ended() && !self.wish.follow => "Wczytywanie…",
                _ => "Nie ma tu wpisów",
            };
            let middle = list.y + (list.h / 2.0).min(140.0);
            let center = list.x + list.w / 2.0;
            painter.centered(fonts, text, center, middle, NORMAL, look.muted);
            return;
        }
        let offset = self.scroll.offset;
        let first = (offset / ROW) as usize;
        let last = (first + (list.h / ROW) as usize + 2).min(self.shown.len());
        let today = Local::now().date_naive();
        for row in first..last {
            let at = self.shown[row];
            let y = list.y + row as f32 * ROW - offset;
            let place = Place::new(list.x, y, list.w - TRACK, ROW);
            self.paint_row(painter, fonts, look, at, place, today);
            let top = y.max(list.y);
            let height = (y + ROW).min(list.y + list.h) - top;
            let seen = Place::new(list.x, top, place.w, height.max(0.0));
            self.spots.push((Control::Entry(at), seen));
        }
        self.scroll.draw(painter, self.track(), self.total());
    }

    fn paint_row(
        &self,
        painter: &mut Painter,
        fonts: &mut Fonts,
        look: &Look,
        at: usize,
        place: Place,
        today: NaiveDate,
    ) {
        let record = &self.records[at];
        let Place { x, y, w, h } = place;
        let middle = y + h / 2.0;
        let chosen = self.selected == Some(at);
        if chosen {
            painter.fill(x, y, w, h, look.raised);
            painter.fill(x, y, 3.0, h, look.accent);
        } else if self.hover == Some(Control::Entry(at)) {
            painter.fill(x, y, w, h, look.side);
        }
        let line = Ink {
            color: TEXT,
            alpha: 0.05,
        };
        painter.fill(x, y + h - 1.0, w, 1.0, line);
        // Not by colour alone.
        let color = match record.level {
            Level::Error => ERROR,
            Level::Warning => WARNING,
            Level::Other => TEXT,
        };
        match record.level {
            Level::Error => painter.icon(Icon::Close, x + 13.0, middle - 6.0, 12.0, color),
            Level::Warning => painter.icon(Icon::Warning, x + 12.0, middle - 7.0, 14.0, color),
            Level::Other => {}
        }
        let (time_width, source_width) = self.widths();
        let mut left = x + 34.0;
        if let Some(when) = record.time.filter(|_| time_width > 0.0) {
            let text = time(when, today);
            painter.text(fonts, &text, left, middle, SMALL, look.muted);
        }
        left += time_width;
        let room = source_width - 12.0;
        painter.text_within(fonts, &record.source, left, middle, SMALL, SOFT, room);
        left += source_width;
        // One line, and no more of it than could fit.
        let first = record.message.lines().next().unwrap_or_default();
        let text: String = first.chars().take(400).collect();
        painter.text_within(fonts, &text, left, middle, SMALL, color, x + w - left - 8.0);
    }

    fn paint_details(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        let Some(record) = self.selected.and_then(|at| self.records.get(at)) else {
            return;
        };
        let (list, height) = (self.list(), self.details());
        let (x, y) = (list.x, list.y + list.h);
        look.cover(painter, Place::new(x, y, list.w, height));
        painter.fill(x, y, list.w, 1.0, look.line);
        let (left, room) = (x + 16.0, list.w - 32.0);
        let title = about(record);
        painter.text_within(fonts, &title, left, y + 23.0, STRONG, TEXT, room - 80.0);
        let count = ((height - 48.0) / 19.0).max(1.0) as usize;
        let scale = painter.scale();
        let mut width = |text: &str| fonts.width(text, SMALL, scale);
        let mut lines = wrap(&record.message, room, count + 1, &mut width);
        if lines.len() > count {
            // Copying gives all of it.
            lines.truncate(count);
            if let Some(line) = lines.last_mut() {
                line.push('…');
            }
        }
        for (row, line) in lines.iter().enumerate() {
            let middle = y + 50.0 + row as f32 * 19.0;
            painter.text_within(fonts, line, left, middle, SMALL, SOFT, room + 10.0);
        }
        for (at, (icon, control)) in [(Icon::Close, Control::Close), (Icon::Copy, Control::Copy)]
            .into_iter()
            .enumerate()
        {
            let right = x + list.w - 44.0 - at as f32 * 36.0;
            let place = Place::new(right, y + 7.0, 32.0, 32.0);
            let state = Tool {
                enabled: true,
                active: false,
                touch: self.touch(control),
            };
            tool(painter, look, icon, place, state);
            self.spots.push((control, place));
        }
    }

    fn paint_foot(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        let (width, y) = (self.size.0, self.size.1 - FOOT);
        look.cover(painter, Place::new(0.0, y, width, FOOT));
        painter.fill(0.0, y, width, 1.0, look.line);
        let middle = y + FOOT / 2.0 + 0.5;
        let mut right = width - 14.0;
        let boot = if self.wish.previous {
            "Uruchomienie: poprzednie"
        } else {
            "Uruchomienie: obecne"
        };
        let follow = if self.wish.follow {
            "Na bieżąco: tak"
        } else {
            "Na bieżąco: nie"
        };
        let mut words = vec![(boot, Control::Previous, self.wish.previous)];
        // Nothing is added to an earlier log.
        if !self.wish.previous {
            words.push((follow, Control::Follow, self.wish.follow));
        }
        for (text, control, active) in words {
            let used = fonts.width(text, SMALL, painter.scale());
            right -= used;
            let touch = self.touch(control);
            let color = match (touch.hover || touch.focus, active) {
                (true, _) => TEXT,
                (_, true) => look.accent,
                _ => look.muted,
            };
            painter.text(fonts, text, right, middle, SMALL, color);
            let place = Place::new(right - 8.0, y, used + 16.0, FOOT);
            self.spots.push((control, place));
            right -= 24.0;
        }
        let room = right - 40.0;
        // An empty list says it in the middle.
        if let Some(problem) = self.problem.as_ref().filter(|_| !self.shown.is_empty()) {
            painter.icon(Icon::Info, 14.0, middle - 7.0, 14.0, look.muted);
            painter.text_within(fonts, problem, 34.0, middle, SMALL, look.muted, room);
            return;
        }
        let (shown, all) = (self.shown.len(), self.records.len());
        let mut text = format!("Wpisy: {shown}");
        if shown < all {
            text += &format!(" z {all}");
        }
        if all >= crate::source::MOST {
            text += " (tylko najnowsze)";
        }
        painter.text_within(fonts, &text, 14.0, middle, SMALL, look.muted, room);
    }
}

/// Program, process and unit of an entry.
fn about(record: &Record) -> String {
    let time = record
        .time
        .map(|time| time.format("%d.%m.%Y %H:%M:%S").to_string());
    let pid = Some(&record.pid).filter(|pid| !pid.is_empty());
    let pid = pid.map(|pid| format!("proces {pid}"));
    let parts = [
        Some(record.source.clone()),
        time,
        pid,
        Some(record.unit.clone()),
    ];
    let parts: Vec<String> = parts
        .into_iter()
        .flatten()
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        return "Wpis".to_owned();
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Kind;
    use oneros_core::appearance::Appearance;
    use oneros_ui::{App as _, Button, Clip, Held, Input, Key, Request};

    #[test]
    fn breaks_lines() {
        let mut width = |text: &str| text.chars().count() as f32;
        let mut lines = |text| wrap(text, 10.0, 4, &mut width);
        assert_eq!(lines("ala ma kota i psa"), ["ala ma", "kota i psa"]);
        assert_eq!(lines("a\n\nb"), ["a", "", "b"]);
        assert_eq!(lines("x /żółć/żółć/żółć y"), ["x", "/żółć/żółć", "/żółć y"]);
        assert_eq!(lines(&"słowo ".repeat(50)).len(), 4);
    }

    struct Window {
        viewer: Viewer,
        painter: Painter,
        fonts: Fonts,
        file: std::path::PathBuf,
    }

    impl Window {
        fn new(name: &str, text: &str, size: (u32, u32)) -> Self {
            let name = format!("oneros-logs-{name}-{}", std::process::id());
            let file = std::env::temp_dir().join(name);
            std::fs::write(&file, text).unwrap();
            let source = Source {
                icon: Icon::Desktop,
                name: "Test".to_owned(),
                kind: Kind::File(file.clone(), "/brak".into()),
            };
            let mut viewer = Viewer::new(vec![source]);
            viewer.resized((size.0 as f32, size.1 as f32));
            Self {
                viewer,
                painter: Painter::new(1.0, size).unwrap(),
                fonts: Fonts::default(),
                file,
            }
        }

        fn draw(&mut self) {
            let look = Look::new(&Appearance::default(), None);
            self.viewer.draw(&mut self.painter, &mut self.fonts, &look);
        }

        fn wait(&mut self, done: impl Fn(&Viewer) -> bool) {
            for _ in 0..500 {
                self.viewer.wake();
                if done(&self.viewer) {
                    return self.draw();
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("nothing came: {:?}", self.viewer.problem);
        }

        fn key(&mut self, key: Key) -> Vec<Request> {
            let mut requests = Vec::new();
            self.viewer
                .input(Input::Key(key, Held::default()), &mut requests);
            self.draw();
            requests
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            std::fs::remove_file(&self.file).unwrap();
        }
    }

    #[test]
    fn follows_searches_and_copies() {
        let text: String = (0..100).map(|at| format!("wm: wpis {at}\n")).collect();
        let mut window = Window::new("follow", &text, (800, 560));
        window.wait(|v| v.records.len() == 100);
        let offset = window.viewer.scroll.offset;
        assert!(offset > 0.0, "the newest is in view");
        std::fs::write(&window.file, text + "panel: Łódź\n").unwrap();
        window.wait(|v| v.records.iter().any(|r| r.message == "Łódź"));
        assert!(window.viewer.scroll.offset > offset);
        for c in "lodz".chars() {
            window.key(Key::Character(c));
        }
        assert!(!window.viewer.shown.is_empty());
        window.key(Key::Down);
        let requests = window.key(Key::Command('c'));
        assert_eq!(
            requests,
            [Request::Copy(Clip::Text("panel: Łódź".to_owned()))]
        );
    }

    #[test]
    fn everything_fits() {
        let text = format!("wm: {}\n", "bardzo długi wpis ".repeat(60)).repeat(60);
        for size in [(640, 360), (800, 560), (1900, 1000)] {
            let mut window = Window::new(&format!("fit{}", size.0), &text, size);
            window.wait(|v| v.records.len() == 60);
            window.key(Key::Home);
            for (control, p) in &window.viewer.spots {
                let inside = p.x >= 0.0 && p.x + p.w <= size.0 as f32 + 0.1;
                let below = p.y >= 0.0 && p.y + p.h <= size.1 as f32 + 0.1;
                assert!(inside && below, "{control:?} {p:?} {size:?}");
            }
        }
    }

    #[test]
    fn says_when_there_is_no_log() {
        let mut window = Window::new("none", "x\n", (800, 560));
        window.wait(|v| v.records.len() == 1);
        let spots = window.viewer.spots.iter();
        let place = spots.rev().find(|s| s.0 == Control::Previous).unwrap().1;
        let press = Input::Press {
            at: (place.x + 5.0, place.y + 5.0),
            button: Button::Main,
            twice: false,
            held: Held::default(),
        };
        window.viewer.input(press, &mut Vec::new());
        window.wait(|v| v.problem.is_some());
        assert!(window.viewer.records.is_empty());
    }
}
