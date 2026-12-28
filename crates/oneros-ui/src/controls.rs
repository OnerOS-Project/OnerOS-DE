//! Controls that look the same everywhere.

use oneros_core::color::Rgb;
use oneros_draw::{Fonts, NORMAL, Painter, STRONG, TextStyle};

use crate::look::{Look, Place, TEXT};

/// For mistakes and warnings, on our dark surfaces.
pub const WARNING: Rgb = Rgb::new(0xf8, 0x71, 0x71);

/// Whether the pointer or the keyboard is on a control.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Touch {
    pub hover: bool,
    pub focus: bool,
}

/// The end of a text that is being typed, so that the cursor is always seen.
/// Returns where the text ends.
pub fn typed(
    painter: &mut Painter,
    fonts: &mut Fonts,
    text: &str,
    (left, middle): (f32, f32),
    room: f32,
) -> f32 {
    let mut seen = text;
    while fonts.width(seen, NORMAL, painter.scale()) > room {
        let mut chars = seen.chars();
        chars.next();
        seen = chars.as_str();
    }
    // The room is known to be enough, so nothing is shortened.
    left + painter.text_within(fonts, seen, left, middle, NORMAL, TEXT, room + 8.0)
}

/// A thin line where the next letter will be.
pub fn cursor(painter: &mut Painter, x: f32, middle: f32) {
    painter.fill(x + 1.0, middle - 8.0, 1.0, 16.0, TEXT);
}

/// A button with a word. `main` marks the one that goes on.
pub fn button(
    painter: &mut Painter,
    fonts: &mut Fonts,
    look: &Look,
    text: &str,
    place: Place,
    main: bool,
    touch: Touch,
) {
    let Place { x, y, w, h } = place;
    let back = match (main, touch.hover) {
        (true, _) => look.accent.into(),
        (_, true) => look.line,
        _ => look.raised,
    };
    let color = if main { look.accent.foreground() } else { TEXT };
    painter.rounded(x, y, w, h, 8.0, back);
    painter.centered(fonts, text, x + w / 2.0, y + h / 2.0, STRONG, color);
    if touch.focus || (main && touch.hover) {
        let ring = if main { TEXT } else { look.accent };
        painter.outline(x, y, w, h, 8.0, ring);
    }
}

/// Small text in the middle of something.
pub const SMALL: TextStyle = TextStyle::normal(12.0);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_texts_show_their_end() {
        let mut painter = Painter::new(1.0, (200, 40)).unwrap();
        let mut fonts = Fonts::default();
        let end = |painter: &mut Painter, fonts: &mut Fonts, text: &str| {
            typed(painter, fonts, text, (10.0, 20.0), 100.0)
        };
        let short = end(&mut painter, &mut fonts, "ab");
        let long = end(&mut painter, &mut fonts, &"w".repeat(80));
        assert!(
            short > 10.0 && short < long && long <= 111.0,
            "{short} {long}"
        );
    }
}
