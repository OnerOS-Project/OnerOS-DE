//! Personalization: accent, window frames, style, amount of glass and wallpaper. Every choice
//! applies at once.

use oneros_core::appearance::{Appearance, Fit, Frames, Style};
use oneros_core::color::Rgb;
use oneros_draw::{Fonts, Icon, NORMAL, Painter, Pixmap, STRONG, TextStyle};
use oneros_x11::Backdrop;

use crate::look::{Look, SOFT, TEXT};
use crate::menu::{Action, Key};

const WIDTH: f32 = 460.0;
const HEIGHT: f32 = 472.0;
const PADDING: f32 = 16.0;
pub const RADIUS: f32 = 12.0;
const GRAPHITE: Rgb = Rgb::new(0x18, 0x18, 0x18);
const TILE: (f32, f32) = (136.0, 85.0);
const STEP: u8 = 5;
/// Left edge of the choice of window frames.
const FRAMES: f32 = 290.0;

const ACCENTS: [Rgb; 6] = [
    Rgb::new(0x47, 0xb8, 0x95),
    Rgb::new(0x60, 0xa5, 0xfa),
    Rgb::new(0xa7, 0x8b, 0xfa),
    Rgb::new(0xf4, 0x72, 0xb6),
    Rgb::new(0xf8, 0x71, 0x71),
    Rgb::new(0xf5, 0x9e, 0x0b),
];

macro_rules! thumbnail {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../assets/wallpapers/thumbnails/",
            $name,
            ".png"
        ))
    };
}

/// Name in the settings, name in the interface, picture.
const WALLPAPERS: [(&str, &str, &[u8]); 6] = [
    (
        "lake-sunset",
        "Zachód nad jeziorem",
        thumbnail!("lake-sunset"),
    ),
    ("aurora", "Zorza", thumbnail!("aurora")),
    ("misty-forest", "Mglisty las", thumbnail!("misty-forest")),
    ("dunes", "Wydmy", thumbnail!("dunes")),
    ("hills", "Wzgórza", thumbnail!("hills")),
    ("graphite", "Grafit", &[]),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    Close,
    Accent(Rgb),
    Frames(Frames),
    Style(Style),
    Less,
    Track,
    More,
    Fit(Fit),
    /// Index in [`WALLPAPERS`].
    Wallpaper(usize),
}

#[derive(Clone, Copy, Debug)]
struct Place {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

pub struct Personal {
    painter: Painter,
    scale: f32,
    pub appearance: Appearance,
    thumbnails: Vec<Option<Pixmap>>,
    /// Below the pointer, or reached with the keyboard.
    current: Option<Control>,
}

impl Personal {
    pub fn new(scale: f32, appearance: Appearance) -> Option<Self> {
        let size = |v: f32| (v * scale).round() as u32;
        Some(Self {
            painter: Painter::new(scale, (size(WIDTH), size(HEIGHT)))?,
            scale,
            appearance,
            thumbnails: WALLPAPERS
                .iter()
                .map(|(_, _, png)| Pixmap::decode_png(png).ok())
                .collect(),
            current: None,
        })
    }

    pub fn picture(&self) -> &Pixmap {
        self.painter.pixmap()
    }

    /// In the order in which the keyboard goes through them.
    fn controls(&self) -> Vec<(Control, Place)> {
        let place = |x, y, w, h| Place { x, y, w, h };
        let mut list = Vec::new();
        for (index, accent) in ACCENTS.into_iter().enumerate() {
            let x = PADDING + index as f32 * 44.0;
            list.push((Control::Accent(accent), place(x, 84.0, 32.0, 32.0)));
        }
        let frames = [Frames::Large, Frames::Small, Frames::None];
        for (index, frames) in frames.into_iter().enumerate() {
            let x = FRAMES + index as f32 * 53.0;
            list.push((Control::Frames(frames), place(x, 84.0, 48.0, 32.0)));
        }
        let (opaque, glass) = (Control::Style(Style::Opaque), Control::Style(Style::Glass));
        list.push((opaque, place(PADDING, 154.0, 96.0, 34.0)));
        list.push((glass, place(PADDING + 104.0, 154.0, 96.0, 34.0)));
        if self.appearance.style == Style::Glass {
            list.push((Control::Less, place(232.0, 157.0, 28.0, 28.0)));
            list.push((Control::Track, place(268.0, 157.0, 100.0, 28.0)));
            list.push((Control::More, place(376.0, 157.0, 28.0, 28.0)));
        }
        list.push((Control::Fit(Fit::Fill), place(272.0, 200.0, 82.0, 28.0)));
        list.push((Control::Fit(Fit::Fit), place(362.0, 200.0, 82.0, 28.0)));
        for index in 0..WALLPAPERS.len() {
            let x = PADDING + (index % 3) as f32 * (TILE.0 + 10.0);
            let y = 236.0 + (index / 3) as f32 * (TILE.1 + 28.0);
            let tile = place(x, y, TILE.0, TILE.1 + 22.0);
            list.push((Control::Wallpaper(index), tile));
        }
        list.push((Control::Close, place(WIDTH - 44.0, 12.0, 32.0, 32.0)));
        list
    }

    fn at(&self, x: f32, y: f32) -> Option<(Control, Place)> {
        self.controls()
            .into_iter()
            .find(|(_, p)| (p.x..p.x + p.w).contains(&x) && (p.y..p.y + p.h).contains(&y))
    }

    fn logical(&self, x: i16, y: i16) -> (f32, f32) {
        (f32::from(x) / self.scale, f32::from(y) / self.scale)
    }

    /// The pointer moved. Returns whether to draw.
    pub fn point(&mut self, x: i16, y: i16) -> bool {
        let (x, y) = self.logical(x, y);
        let current = self.at(x, y).map(|(control, _)| control);
        let changed = current != self.current;
        self.current = current;
        changed
    }

    pub fn click(&mut self, x: i16, y: i16) -> Option<Action> {
        let (x, y) = self.logical(x, y);
        let (control, place) = self.at(x, y)?;
        if control == Control::Track {
            let steps = 100.0 / f32::from(STEP);
            let share = ((x - place.x) / place.w * steps).round() / steps;
            return self.change(|look| look.set_glass((share * 100.0) as u8));
        }
        self.activate(control)
    }

    fn activate(&mut self, control: Control) -> Option<Action> {
        match control {
            Control::Close => Some(Action::Close),
            Control::Accent(accent) => self.change(|look| look.choose_accent(accent)),
            Control::Frames(frames) => self.change(|look| look.frames = frames),
            Control::Style(style) => self.change(|look| look.style = style),
            Control::Less => self.change(|look| look.set_glass(look.glass().saturating_sub(STEP))),
            Control::More => self.change(|look| look.set_glass(look.glass() + STEP)),
            Control::Track => None,
            Control::Fit(fit) => self.change(|look| look.fit = fit),
            Control::Wallpaper(index) => {
                self.change(|look| WALLPAPERS[index].0.clone_into(&mut look.wallpaper))
            }
        }
    }

    fn change(&mut self, change: impl FnOnce(&mut Appearance)) -> Option<Action> {
        let old = self.appearance.clone();
        change(&mut self.appearance);
        (self.appearance != old).then_some(Action::ApplyLook)
    }

    pub fn key(&mut self, key: Key) -> Option<Action> {
        // The track has the buttons beside it.
        let mut list = self.controls();
        list.retain(|(control, _)| *control != Control::Track);
        let at = list
            .iter()
            .position(|(control, _)| Some(*control) == self.current);
        let last = list.len() - 1;
        let next = match (key, at) {
            (Key::Escape, _) => return Some(Action::Close),
            (Key::Enter | Key::Character(' '), _) => return self.activate(self.current?),
            (Key::Tab | Key::Right | Key::Down, Some(at)) if at < last => at + 1,
            (Key::Tab | Key::Right | Key::Down | Key::Home, _) => 0,
            (Key::Left | Key::Up, Some(at)) if at > 0 => at - 1,
            (Key::Left | Key::Up | Key::End, _) => last,
            _ => return None,
        };
        self.current = Some(list[next].0);
        Some(Action::Redraw)
    }

    /// Draw the background. Called again when the look changes.
    pub fn prepare(&mut self, look: &Look, backdrop: Option<&Backdrop>) {
        let size = (WIDTH, HEIGHT);
        look.floating(&mut self.painter, size, RADIUS, look.sheet, backdrop);
        self.painter.keep_as_base();
    }

    fn chosen(&self, control: Control) -> bool {
        let look = &self.appearance;
        match control {
            Control::Accent(accent) => look.chosen_accent() == accent,
            Control::Frames(frames) => look.frames == frames,
            Control::Style(style) => look.style == style,
            Control::Fit(fit) => look.fit == fit,
            Control::Wallpaper(index) => look.wallpaper == WALLPAPERS[index].0,
            _ => false,
        }
    }

    pub fn draw(&mut self, fonts: &mut Fonts, look: &Look) {
        let controls = self.controls();
        self.painter.clear(0.0, 0.0, WIDTH, HEIGHT);
        let painter = &mut self.painter;
        painter.icon(Icon::Palette, PADDING, 18.0, 20.0, SOFT);
        let title = TextStyle::strong(16.0);
        painter.text(fonts, "Personalizacja", PADDING + 30.0, 28.0, title, TEXT);
        for (label, middle) in [("Główny akcent", 68.0), ("Styl", 138.0), ("Tapeta", 214.0)] {
            painter.text(fonts, label, PADDING, middle, STRONG, look.muted);
        }
        painter.text(fonts, "Ramki okien", FRAMES, 68.0, STRONG, look.muted);
        if self.appearance.style == Style::Glass {
            let percent = format!("{}%", self.appearance.glass());
            painter.centered(fonts, &percent, 426.0, 171.0, NORMAL, TEXT);
        }
        for (control, place) in controls {
            self.draw_control(fonts, look, control, place);
        }
    }

    fn draw_control(&mut self, fonts: &mut Fonts, look: &Look, control: Control, place: Place) {
        let Place { x, y, w, h } = place;
        let (middle, center) = (y + h / 2.0, x + w / 2.0);
        let chosen = self.chosen(control);
        let current = self.current == Some(control);
        let painter = &mut self.painter;
        match control {
            Control::Close | Control::Less | Control::More => {
                if control != Control::Close || current {
                    let color = if current { look.highlight } else { look.field };
                    painter.rounded(x, y, w, h, 6.0, color);
                }
                match control {
                    Control::Less => painter.fill(center - 5.0, middle - 1.0, 10.0, 2.0, TEXT),
                    Control::More => {
                        painter.fill(center - 5.0, middle - 1.0, 10.0, 2.0, TEXT);
                        painter.fill(center - 1.0, middle - 5.0, 2.0, 10.0, TEXT);
                    }
                    _ => painter.icon(Icon::Close, center - 8.0, middle - 8.0, 16.0, TEXT),
                }
            }
            Control::Track => {
                let share = f32::from(self.appearance.glass()) / 100.0;
                painter.rounded(x, middle - 3.0, w, 6.0, 3.0, look.line);
                if share > 0.05 {
                    painter.rounded(x, middle - 3.0, w * share, 6.0, 3.0, look.accent);
                }
                let knob = x + w * share - 7.0;
                painter.rounded(knob, middle - 7.0, 14.0, 14.0, 7.0, TEXT);
            }
            Control::Accent(accent) => {
                painter.rounded(x, y, w, h, 16.0, accent);
                if chosen {
                    let dark = accent.foreground();
                    painter.icon(Icon::Check, center - 8.0, middle - 8.0, 16.0, dark);
                }
                if chosen || current {
                    let color = if chosen { TEXT.into() } else { look.line };
                    painter.outline(x - 4.0, y - 4.0, w + 8.0, h + 8.0, 20.0, color);
                }
            }
            Control::Frames(_) | Control::Style(_) | Control::Fit(_) => {
                let label = match control {
                    Control::Frames(Frames::Large) => "Duże",
                    Control::Frames(Frames::Small) => "Małe",
                    Control::Frames(Frames::None) => "Brak",
                    Control::Style(Style::Opaque) => "Zwykły",
                    Control::Style(Style::Glass) => "Glass",
                    Control::Fit(Fit::Fill) => "Wypełnij",
                    _ => "Dopasuj",
                };
                let (color, text) = match (chosen, current) {
                    (true, _) => (look.accent.into(), look.accent.foreground()),
                    (_, true) => (look.highlight, TEXT),
                    _ => (look.field, TEXT),
                };
                painter.rounded(x, y, w, h, 8.0, color);
                let border = if current { TEXT.into() } else { look.line };
                painter.outline(x, y, w, h, 8.0, border);
                let style = if chosen { STRONG } else { NORMAL };
                painter.centered(fonts, label, center, middle, style, text);
            }
            Control::Wallpaper(index) => {
                match &self.thumbnails[index] {
                    Some(picture) => painter.thumbnail(x, y, w, TILE.1, 8.0, picture),
                    None => painter.rounded(x, y, w, TILE.1, 8.0, GRAPHITE),
                }
                let border = match (chosen, current) {
                    (true, _) => look.accent.into(),
                    (_, true) => TEXT.into(),
                    _ => look.line,
                };
                painter.outline(x, y, w, TILE.1, 8.0, border);
                let mut name = x + 2.0;
                if chosen {
                    painter.outline(x + 1.0, y + 1.0, w - 2.0, TILE.1 - 2.0, 7.0, border);
                    painter.icon(Icon::Check, name, y + TILE.1 + 5.0, 12.0, look.accent);
                    name += 16.0;
                }
                let style = TextStyle::normal(12.0);
                let room = x + w - name;
                let middle = y + TILE.1 + 11.0;
                painter.text_within(fonts, WALLPAPERS[index].1, name, middle, style, TEXT, room);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn center(personal: &Personal, wanted: Control) -> (i16, i16) {
        let (_, p) = personal
            .controls()
            .into_iter()
            .find(|(control, _)| *control == wanted)
            .unwrap();
        ((p.x + p.w / 2.0) as i16, (p.y + p.h / 2.0) as i16)
    }

    #[test]
    fn every_choice_changes_the_settings_once() {
        let mut personal = Personal::new(1.0, Appearance::default()).unwrap();
        for control in [
            Control::Accent(ACCENTS[3]),
            Control::Frames(Frames::Small),
            Control::Style(Style::Glass),
            Control::More,
            Control::Fit(Fit::Fit),
            Control::Wallpaper(4),
        ] {
            let (x, y) = center(&personal, control);
            assert_eq!(personal.click(x, y), Some(Action::ApplyLook), "{control:?}");
        }
        let look = personal.appearance.clone();
        assert_eq!((look.glass(), look.wallpaper.as_str()), (55, "hills"));
        assert_eq!(look.chosen_accent(), ACCENTS[3]);
        // Nothing to apply if it is chosen already.
        let (x, y) = center(&personal, Control::Wallpaper(4));
        assert_eq!(personal.click(x, y), None);
        let (x, y) = center(&personal, Control::Track);
        assert_eq!(personal.click(x + 200, y), None);
        personal.click(x + 49, y);
        assert_eq!(personal.appearance.glass(), 100);
        assert_eq!(personal.activate(Control::More), None);
    }

    #[test]
    fn the_keyboard_reaches_everything() {
        let mut look = Appearance::default();
        look.style = Style::Glass;
        let mut personal = Personal::new(1.0, look).unwrap();
        assert_eq!(personal.key(Key::Enter), None);
        for _ in 0..personal.controls().len() - 1 {
            assert_eq!(personal.key(Key::Tab), Some(Action::Redraw));
        }
        assert_eq!(personal.key(Key::Enter), Some(Action::Close));
        personal.key(Key::Tab);
        assert_eq!(personal.current, Some(Control::Accent(ACCENTS[0])));
        personal.key(Key::Left);
        assert_eq!(personal.current, Some(Control::Close));
    }

    #[test]
    fn names_and_pictures_are_valid() {
        let personal = Personal::new(1.0, Appearance::default()).unwrap();
        let missing: Vec<_> = personal.thumbnails.iter().map(Option::is_none).collect();
        assert_eq!(missing, [false, false, false, false, false, true]);
        for (name, ..) in WALLPAPERS {
            assert!(Appearance::parse(&format!("wallpaper = {name}")).is_ok());
        }
    }
}
