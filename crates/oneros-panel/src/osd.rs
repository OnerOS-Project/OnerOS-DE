//! The card in the middle of the screen that shows what a key has changed: the
//! volume, the microphone or a light. It takes no input and goes by itself.

use oneros_draw::{Fonts, Icon, Painter, Pixmap, TextStyle};
use oneros_ui::look::{Look, TEXT};
use oneros_x11::Backdrop;

pub const SIZE: (f32, f32) = (240.0, 148.0);
pub const RADIUS: f32 = 16.0;
const BAR: f32 = 192.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Card {
    pub icon: Icon,
    pub name: &'static str,
    /// Percent.
    pub value: Option<u8>,
    /// In place of the percent.
    pub word: Option<&'static str>,
}

/// The icon for a volume.
pub fn volume_icon(percent: u8, muted: bool) -> Icon {
    match percent {
        _ if muted => Icon::VolumeOff,
        0 => Icon::VolumeOff,
        1..=50 => Icon::Volume,
        _ => Icon::VolumeHigh,
    }
}

impl Card {
    /// `None` if the scale makes no picture.
    pub fn draw(
        &self,
        fonts: &mut Fonts,
        look: &Look,
        scale: f32,
        backdrop: Option<&Backdrop>,
    ) -> Option<Pixmap> {
        let (width, height) = SIZE;
        let pixels = |v: f32| (v * scale).round() as u32;
        let mut painter = Painter::new(scale, (pixels(width), pixels(height)))?;
        look.floating(&mut painter, SIZE, RADIUS, look.sheet, backdrop);
        let center = width / 2.0;
        let used = self.value.filter(|_| self.word.is_none());
        let color = if used.is_some() { TEXT } else { look.muted };
        painter.icon(self.icon, center - 22.0, 18.0, 44.0, color);
        let left = (width - BAR) / 2.0;
        let (middle, name) = (84.0, TextStyle::normal(13.0));
        let text = match (self.word, self.value) {
            (Some(word), _) => word.to_owned(),
            (_, Some(value)) => format!("{value}%"),
            _ => String::new(),
        };
        let strong = TextStyle::strong(13.0);
        let wide = fonts.width(&text, strong, scale);
        painter.text_within(
            fonts,
            self.name,
            left,
            middle,
            name,
            look.muted,
            BAR - wide - 8.0,
        );
        painter.text(fonts, &text, left + BAR - wide, middle, strong, TEXT);
        if let Some(value) = self.value {
            let y = 110.0;
            painter.rounded(left, y, BAR, 8.0, 4.0, look.line);
            let share = BAR * f32::from(value.min(100)) / 100.0;
            // Narrower than round it would be no bar.
            if value > 0 {
                let color = if used.is_some() {
                    look.accent.into()
                } else {
                    look.line
                };
                painter.rounded(left, y, share.max(8.0), 8.0, 4.0, color);
            }
        }
        Some(painter.pixmap().clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oneros_core::appearance::Appearance;

    #[test]
    fn the_bar_follows_the_value() {
        let look = Look::new(&Appearance::default(), None);
        let mut fonts = Fonts::default();
        let mut colored = |value, word| {
            let card = Card {
                icon: volume_icon(value, word == Some("Wyciszono")),
                name: "Głośność",
                value: Some(value),
                word,
            };
            let picture = card.draw(&mut fonts, &look, 1.0, None).unwrap();
            assert_eq!((picture.width(), picture.height()), (240, 148));
            let accent = |x: &u32| {
                let pixel = picture.pixel(*x, 114).unwrap();
                (pixel.red(), pixel.green(), pixel.blue()) == (0x47, 0xb8, 0x95)
            };
            (0..240).filter(accent).count()
        };
        assert_eq!(colored(0, None), 0);
        let (half, full, louder) = (colored(50, None), colored(100, None), colored(150, None));
        assert!((90..=98).contains(&half) && full > 185, "{half} {full}");
        assert_eq!(louder, full);
        assert_eq!(colored(50, Some("Wyciszono")), 0);
    }
}
