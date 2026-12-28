//! What the window does. How it looks is in `draw.rs`.

use std::collections::VecDeque;
use std::os::fd::BorrowedFd;
use std::time::Instant;

use oneros_core::entry::fold;
use oneros_draw::{Fonts, Painter};
use oneros_ui::parts::Scroll;
use oneros_ui::{App, Button, Clip, Held, Input, Key, Look, Place, Request};
use oneros_ui::{Editing, Fields, Outcome, Text};

use crate::reader::Reader;
use crate::record::Record;
use crate::source::{Source, Wish};

/// Entries that are kept while new ones arrive.
const KEPT: usize = 5000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Source(usize),
    /// The boot or session before this one, or this one.
    Previous,
    Priority(Option<&'static str>),
    Search,
    Follow,
    Refresh,
    Copy,
    Close,
    Entry(usize),
}

pub struct Viewer {
    pub sources: Vec<Source>,
    pub source: usize,
    pub wish: Wish,
    pub records: VecDeque<Record>,
    /// Indices of the records that fit the search.
    pub shown: Vec<usize>,
    /// An index of `records`.
    pub selected: Option<usize>,
    pub search: Text,
    pub editing: Editing,
    pub scroll: Scroll,
    /// Stay at the newest entry.
    end: bool,
    pub reader: Option<Reader>,
    pub problem: Option<String>,
    pub size: (f32, f32),
    pub spots: Vec<(Control, Place)>,
    pub hover: Option<Control>,
    pub focus: Option<Control>,
}

impl Viewer {
    pub fn new(sources: Vec<Source>) -> Self {
        let mut viewer = Self {
            sources,
            source: 0,
            wish: Wish {
                previous: false,
                follow: true,
                priority: None,
            },
            records: VecDeque::new(),
            shown: Vec::new(),
            selected: None,
            search: Text::default(),
            editing: Editing::default(),
            scroll: Scroll::default(),
            end: true,
            reader: None,
            problem: None,
            size: (0.0, 0.0),
            spots: Vec::new(),
            hover: None,
            focus: None,
        };
        viewer.load();
        viewer
    }

    /// Whether the source marks how important an entry is.
    pub fn has_priorities(&self) -> bool {
        use crate::source::Kind;
        let source = self.sources.get(self.source);
        source.is_some_and(|source| matches!(source.kind, Kind::Journal(_)))
    }

    fn load(&mut self) {
        self.records.clear();
        self.shown.clear();
        self.selected = None;
        self.end = true;
        self.scroll = Scroll::default();
        self.problem = None;
        // Ends the one before.
        self.reader = None;
        let Some(source) = self.sources.get(self.source) else {
            self.problem = Some("Nie znaleziono żadnych dzienników".to_owned());
            return;
        };
        let (words, format) = source.command(self.wish);
        match Reader::start(&words, format) {
            Ok(reader) => self.reader = Some(reader),
            Err(error) => self.problem = Some(format!("{}: {error}", words[0])),
        }
    }

    fn fits(&self, record: &Record, words: &str) -> bool {
        words.is_empty()
            || [&record.message, &record.source, &record.unit]
                .iter()
                .any(|text| fold(text).contains(words))
    }

    fn arrange(&mut self) {
        let words = fold(self.search.as_str().trim());
        self.shown = (0..self.records.len())
            .filter(|at| self.fits(&self.records[*at], &words))
            .collect();
        self.selected = self.selected.filter(|at| self.shown.contains(at));
        self.settle();
    }

    /// Keep the end in view, or at least a place that exists.
    fn settle(&mut self) {
        let (seen, total) = (self.list().h, self.total());
        if self.end {
            self.scroll.to(total, seen, total);
        } else {
            self.scroll.by(0.0, seen, total);
        }
    }

    fn add(&mut self, records: Vec<Record>) {
        let words = fold(self.search.as_str().trim());
        for record in records {
            if self.fits(&record, &words) {
                self.shown.push(self.records.len());
            }
            self.records.push_back(record);
        }
        let extra = self.records.len().saturating_sub(KEPT);
        if extra > 0 {
            self.records.drain(..extra);
            let gone = self.shown.partition_point(|at| *at < extra);
            self.shown.drain(..gone);
            for at in &mut self.shown {
                *at -= extra;
            }
            self.selected = self.selected.and_then(|at| at.checked_sub(extra));
            // What is being read stays where it is.
            self.scroll.offset -= gone as f32 * self.row_height();
        }
        self.settle();
    }

    /// What the program that reads the log has to say.
    fn listen(&mut self) {
        let Some(reader) = &self.reader else {
            return;
        };
        let text = &reader.complaints;
        self.problem =
            if text.contains("not seeing messages") || text.contains("insufficient permissions") {
                Some("Widać tylko Twoje wpisy. Reszta wymaga grupy systemd-journal.".to_owned())
            } else if text.contains("No such file") && !self.has_priorities() {
                Some("Nie ma takiego pliku.".to_owned())
            } else if text.contains("no persistent journal") || text.contains("Boot ID") {
                Some("Nie ma dziennika z poprzedniego uruchomienia.".to_owned())
            } else if self.records.is_empty() && reader.has_ended() {
                text.lines().next().map(str::to_owned)
            } else {
                None
            };
    }

    fn step(&mut self, by: isize) {
        let Some(last) = self.shown.len().checked_sub(1) else {
            return;
        };
        let at = self
            .selected
            .and_then(|s| self.shown.binary_search(&s).ok());
        let next = match at {
            Some(at) => at.saturating_add_signed(by).min(last),
            None if by == isize::MIN => 0,
            None => last,
        };
        self.selected = Some(self.shown[next]);
        self.show(next);
    }

    fn show(&mut self, at: usize) {
        let height = self.row_height();
        let (seen, total) = (self.list().h, self.total());
        self.scroll.show((at as f32 * height, height), seen, total);
        self.end = at + 1 == self.shown.len();
    }

    /// Whether the newest entry is in view.
    fn at_end(&self) -> bool {
        self.scroll.offset + self.list().h >= self.total() - 1.0
    }

    fn copy(&self, requests: &mut Vec<Request>) {
        if let Some(record) = self.selected.and_then(|at| self.records.get(at)) {
            requests.push(Request::Copy(Clip::Text(record.text())));
        }
    }

    fn activate(&mut self, control: Control, requests: &mut Vec<Request>) {
        match control {
            Control::Source(source) => {
                self.source = source;
                self.load();
            }
            Control::Previous => {
                self.wish.previous = !self.wish.previous;
                self.load();
            }
            Control::Priority(priority) => {
                self.wish.priority = priority;
                self.load();
            }
            Control::Follow => {
                self.wish.follow = !self.wish.follow;
                self.load();
            }
            Control::Refresh => self.load(),
            Control::Copy => self.copy(requests),
            Control::Close => {
                self.selected = None;
                self.settle();
            }
            Control::Entry(entry) => {
                self.selected = Some(entry);
                if let Ok(at) = self.shown.binary_search(&entry) {
                    self.show(at);
                }
            }
            Control::Search => {}
        }
    }

    fn next_focus(&mut self, forward: bool) {
        let list: Vec<Control> = self
            .spots
            .iter()
            .map(|spot| spot.0)
            .filter(|c| !matches!(c, Control::Entry(_) | Control::Search))
            .collect();
        let at = self.focus.and_then(|f| list.iter().position(|c| *c == f));
        self.focus = match (at, forward) {
            (None, true) => list.first(),
            (None, false) => list.last(),
            (Some(at), true) => list.get(at + 1),
            (Some(at), false) => at.checked_sub(1).and_then(|at| list.get(at)),
        }
        .copied();
    }

    fn key(&mut self, key: Key, held: Held, requests: &mut Vec<Request>) {
        let key = key.plain();
        let page = (self.list().h / self.row_height()).floor().max(1.0) as isize;
        match key {
            Key::Up => self.step(-1),
            Key::Down => self.step(1),
            Key::PageUp => self.step(-page),
            Key::PageDown => self.step(page),
            Key::Home => self.step(isize::MIN),
            Key::End => self.step(isize::MAX),
            Key::Tab => self.next_focus(!held.shift),
            Key::Left if self.focus.is_some() => self.next_focus(false),
            Key::Right if self.focus.is_some() => self.next_focus(true),
            Key::Enter | Key::Character(' ') if self.focus.is_some() => {
                if let Some(control) = self.focus {
                    self.activate(control, requests);
                }
            }
            Key::Escape if self.focus.is_some() => self.focus = None,
            Key::Escape if self.selected.is_some() => {
                self.activate(Control::Close, requests);
            }
            Key::Escape => {
                self.search.clear();
                self.arrange();
            }
            Key::Command('c') => self.copy(requests),
            Key::Command('w') => requests.push(Request::Close),
            Key::Command('r') | Key::Function(5) => self.load(),
            key => {
                if self.search.key(key, held) {
                    self.arrange();
                }
            }
        }
    }

    fn at(&self, (x, y): (f32, f32)) -> Option<Control> {
        let spot = self.spots.iter().rev().find(|spot| spot.1.has(x, y));
        spot.map(|spot| spot.0)
    }
}

impl Fields for Viewer {
    fn editing(&mut self) -> &mut Editing {
        &mut self.editing
    }

    fn room(&self) -> (f32, f32) {
        self.size
    }

    fn field_at(&mut self, at: (f32, f32)) -> Option<&mut Text> {
        (self.at(at) == Some(Control::Search)).then_some(&mut self.search)
    }

    fn field(&mut self) -> Option<&mut Text> {
        Some(&mut self.search)
    }

    fn is_mostly_text(&self) -> bool {
        true
    }
}

impl App for Viewer {
    fn title(&self) -> String {
        "Dzienniki".to_owned()
    }

    fn resized(&mut self, size: (f32, f32)) {
        self.size = size;
        self.settle();
    }

    fn input(&mut self, input: Input, requests: &mut Vec<Request>) -> bool {
        match self.edit(&input, requests) {
            Outcome::Ignored => {}
            Outcome::Edited => {
                self.arrange();
                return true;
            }
            outcome => return outcome == Outcome::Redraw,
        }
        let (track, total, seen) = (self.track(), self.total(), self.list().h);
        match input {
            Input::Point(at) => {
                if let Some((_, y)) = at
                    && self.scroll.drag(y, track, total)
                {
                    self.end = self.at_end();
                    return true;
                }
                let hover = at.and_then(|at| self.at(at));
                return std::mem::replace(&mut self.hover, hover) != hover;
            }
            Input::Release => {
                self.scroll.release();
                return false;
            }
            Input::Scroll { down, .. } => {
                let step = if down { 84.0 } else { -84.0 };
                let moved = self.scroll.by(step, seen, total);
                self.end = self.at_end();
                return moved;
            }
            Input::Key(key, held) => self.key(key, held, requests),
            Input::Press { at, button, .. } => {
                self.focus = None;
                if button != Button::Main {
                    return true;
                }
                if self.scroll.press(at, track, total) {
                    self.end = self.at_end();
                } else if let Some(control) = self.at(at) {
                    self.activate(control, requests);
                }
            }
            Input::Pasted(Clip::Text(text)) => {
                self.search.insert(&text);
                self.arrange();
            }
            Input::Pasted(Clip::Files { .. }) => return false,
        }
        true
    }

    fn draw(&mut self, painter: &mut Painter, fonts: &mut Fonts, look: &Look) {
        self.paint(painter, fonts, look);
        self.editing.draw(painter, fonts, look);
    }

    fn sources(&self) -> Vec<BorrowedFd<'_>> {
        self.reader.iter().flat_map(Reader::sources).collect()
    }

    fn deadline(&self) -> Option<Instant> {
        self.editing.deadline()
    }

    fn wake(&mut self) -> bool {
        let held = self.hold();
        let Some(reader) = &mut self.reader else {
            return held;
        };
        let before = (reader.complaints.len(), reader.has_ended());
        let records = reader.read();
        let changed =
            !records.is_empty() || before != (reader.complaints.len(), reader.has_ended());
        if !records.is_empty() {
            self.add(records);
        }
        if changed {
            self.listen();
        }
        changed || held
    }

    fn may_close(&mut self) -> bool {
        true
    }
}
