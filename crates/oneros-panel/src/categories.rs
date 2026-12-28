//! The row of categories in the start menu. It scrolls if it is too long.

use oneros_core::entry::Entry;
use oneros_draw::{Fonts, Icon, Painter, TextStyle};

use oneros_ui::look::{Look, SOFT, TEXT};

pub const HEIGHT: f32 = 48.0;
const PILL: f32 = 28.0;
const GAP: f32 = 6.0;
const MARGIN: f32 = 12.0;
/// Width of the buttons at the ends.
const ARROW: f32 = 44.0;
const STEP: f32 = 80.0;
const NORMAL: TextStyle = TextStyle::normal(12.0);
const STRONG: TextStyle = TextStyle::strong(12.0);

/// Name, icon, and the categories of the desktop entry specification in it.
const CATEGORIES: [(&str, Icon, &[&str]); 7] = [
    (
        "Internet",
        Icon::Web,
        &["Network", "WebBrowser", "Email", "Chat"],
    ),
    ("Biurowe", Icon::Briefcase, &["Office", "TextEditor"]),
    ("Grafika", Icon::Picture, &["Graphics"]),
    (
        "Multimedia",
        Icon::Music,
        &["AudioVideo", "Audio", "Video", "Player", "Music"],
    ),
    ("Gry", Icon::Game, &["Game"]),
    ("Narzędzia", Icon::Tool, &["Utility", "Development", "IDE"]),
    ("System", Icon::Settings, &["System", "Settings"]),
];

/// Whether an application belongs to a category. `None` means all of them.
pub fn holds(category: Option<usize>, entry: &Entry) -> bool {
    category.is_none_or(|at| CATEGORIES[at].2.iter().any(|name| entry.is(name)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Pill(usize),
    Earlier,
    Later,
}

struct Pill {
    category: Option<usize>,
    label: &'static str,
    icon: Icon,
    left: f32,
    width: f32,
}

pub struct Strip {
    pills: Vec<Pill>,
    /// Position of the chosen one.
    chosen: usize,
    offset: f32,
    /// Width that can be seen.
    room: f32,
}

impl Strip {
    /// Only categories that have applications are offered.
    pub fn new<'a>(
        fonts: &mut Fonts,
        scale: f32,
        room: f32,
        entries: impl Iterator<Item = &'a Entry> + Clone,
    ) -> Self {
        let used = |at: &usize| entries.clone().any(|entry| holds(Some(*at), entry));
        let named = (0..CATEGORIES.len())
            .filter(used)
            .map(|at| (Some(at), CATEGORIES[at].0, CATEGORIES[at].1));
        let mut left = MARGIN;
        let pills = [(None, "Wszystkie", Icon::Apps)]
            .into_iter()
            .chain(named)
            .map(|(category, label, icon)| {
                // The bold text is the wider one, so nothing moves.
                let width = 9.0 + 14.0 + 6.0 + fonts.width(label, STRONG, scale).ceil() + 11.0;
                let pill = Pill {
                    category,
                    label,
                    icon,
                    left,
                    width,
                };
                left += width + GAP;
                pill
            })
            .collect();
        Self {
            pills,
            chosen: 0,
            offset: 0.0,
            room,
        }
    }

    pub fn category(&self) -> Option<usize> {
        self.pills[self.chosen].category
    }

    fn end(&self) -> f32 {
        let last = self.pills.last().map_or(0.0, |p| p.left + p.width + MARGIN);
        (last - self.room).max(0.0)
    }

    fn move_to(&mut self, offset: f32) -> bool {
        let offset = offset.clamp(0.0, self.end());
        std::mem::replace(&mut self.offset, offset) != offset
    }

    /// The wheel was turned. Returns whether to draw.
    pub fn scroll(&mut self, down: bool) -> bool {
        self.move_to(self.offset + if down { STEP } else { -STEP })
    }

    /// Choose, or go back to all with the one chosen already.
    pub fn choose(&mut self, at: usize) {
        self.chosen = if at == self.chosen { 0 } else { at };
        self.reveal();
    }

    pub fn show_all(&mut self) {
        self.chosen = 0;
        self.reveal();
    }

    /// Go to the next or previous category, around the ends.
    pub fn step(&mut self, forward: bool) {
        let count = self.pills.len();
        let step = if forward { 1 } else { count - 1 };
        self.chosen = (self.chosen + step) % count;
        self.reveal();
    }

    /// Bring the chosen one out from under the arrows.
    fn reveal(&mut self) {
        let pill = &self.pills[self.chosen];
        let least = pill.left + pill.width + ARROW - self.room;
        let most = pill.left - ARROW;
        self.move_to(self.offset.max(least).min(most.max(0.0)));
    }

    /// `y` is relative to the top of the row.
    pub fn spot(&self, x: f32, y: f32) -> Option<Spot> {
        if !(0.0..HEIGHT).contains(&y) || !(0.0..self.room).contains(&x) {
            return None;
        }
        if self.offset > 0.0 && x < ARROW * 0.7 {
            return Some(Spot::Earlier);
        }
        if self.offset < self.end() && x >= self.room - ARROW * 0.7 {
            return Some(Spot::Later);
        }
        let x = x + self.offset;
        let hit = |p: &Pill| (p.left..p.left + p.width).contains(&x);
        self.pills.iter().position(hit).map(Spot::Pill)
    }

    pub fn click(&mut self, spot: Spot) {
        let page = self.room - 2.0 * ARROW;
        match spot {
            Spot::Pill(at) => self.choose(at),
            Spot::Earlier => {
                self.move_to(self.offset - page);
            }
            Spot::Later => {
                self.move_to(self.offset + page);
            }
        }
    }

    pub fn draw(
        &self,
        painter: &mut Painter,
        fonts: &mut Fonts,
        look: &Look,
        top: f32,
        hover: Option<Spot>,
    ) {
        let y = top + (HEIGHT - PILL) / 2.0;
        let middle = top + HEIGHT / 2.0;
        for (at, pill) in self.pills.iter().enumerate() {
            let x = pill.left - self.offset;
            let (ink, text, style) = if at == self.chosen {
                (look.accent.into(), look.accent.foreground(), STRONG)
            } else if hover == Some(Spot::Pill(at)) {
                (look.line, TEXT, NORMAL)
            } else {
                (look.highlight, SOFT, NORMAL)
            };
            painter.rounded(x, y, pill.width, PILL, PILL / 2.0, ink);
            painter.icon(pill.icon, x + 9.0, middle - 7.0, 14.0, text);
            painter.text(fonts, pill.label, x + 29.0, middle, style, text);
        }
        let color = |spot| if hover == Some(spot) { TEXT } else { SOFT };
        // Inside the border of the menu.
        let (y, h) = (top, HEIGHT - 1.0);
        if self.offset > 0.0 {
            painter.fade(0.0, y, ARROW, h, false);
            painter.icon(Icon::Left, 6.0, middle - 8.0, 16.0, color(Spot::Earlier));
        }
        if self.offset < self.end() {
            painter.fade(self.room - ARROW, y, ARROW, h, true);
            let x = self.room - 22.0;
            painter.icon(Icon::Right, x, middle - 8.0, 16.0, color(Spot::Later));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::tests::sample;

    fn strip(categories: &[&str], room: f32) -> Strip {
        let names: Vec<_> = categories.iter().map(|c| ("x", *c)).collect();
        let apps = sample(&names);
        let entries = apps.list.iter().map(|app| &app.entry);
        Strip::new(&mut Fonts::default(), 1.0, room, entries)
    }

    #[test]
    fn offers_only_what_is_there() {
        let strip = strip(&["Game", "WebBrowser", "", "Nonsense"], 420.0);
        let labels: Vec<_> = strip.pills.iter().map(|p| p.label).collect();
        assert_eq!(labels, ["Wszystkie", "Internet", "Gry"]);
        assert_eq!(strip.end(), 0.0);
        assert_eq!(strip.spot(410.0, 20.0), None);
    }

    #[test]
    fn scrolls_and_keeps_the_chosen_one_visible() {
        let all = [
            "Network", "Office", "Graphics", "Audio", "Game", "Utility", "System",
        ];
        let mut strip = strip(&all, 420.0);
        assert_eq!(strip.pills.len(), 8);
        assert!(!strip.scroll(false));
        assert_eq!(strip.spot(415.0, 20.0), Some(Spot::Later));
        while strip.scroll(true) {}
        assert_eq!(strip.offset, strip.end());
        assert_eq!(strip.spot(5.0, 20.0), Some(Spot::Earlier));
        for _ in 0..20 {
            strip.step(true);
            let pill = &strip.pills[strip.chosen];
            let x = pill.left - strip.offset;
            assert!(x >= 0.0 && x + pill.width <= 420.0, "{}", pill.label);
            // Not under an arrow.
            let middle = x + pill.width / 2.0;
            assert_eq!(strip.spot(middle, 20.0), Some(Spot::Pill(strip.chosen)));
        }
        strip.show_all();
        strip.choose(3);
        assert!(strip.category().is_some());
        strip.choose(3);
        assert_eq!(strip.category(), None);
        strip.click(Spot::Later);
        assert!(strip.offset > 0.0);
    }
}
