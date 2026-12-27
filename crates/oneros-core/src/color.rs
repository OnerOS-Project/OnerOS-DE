//! Colours and the contrast rule for text placed on them.

use std::fmt;
use std::str::FromStr;

/// An opaque sRGB colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

/// Default accent colour (decision D-015).
pub const DEFAULT_ACCENT: Rgb = Rgb::new(0x47, 0xb8, 0x95);

/// Dark foreground for use on light colours, including the default accent.
pub const ON_LIGHT: Rgb = Rgb::new(0x18, 0x18, 0x18);

/// Light foreground for use on dark colours.
pub const ON_DARK: Rgb = Rgb::new(0xff, 0xff, 0xff);

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// WCAG relative luminance, from 0.0 (black) to 1.0 (white).
    pub fn luminance(self) -> f64 {
        let linear = |channel: u8| {
            let c = f64::from(channel) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }

    /// This colour drawn with an opacity of 0.0 to 1.0 on a background.
    pub fn over(self, background: Self, opacity: f64) -> Self {
        let mix = |top: u8, below: u8| {
            (f64::from(top) * opacity + f64::from(below) * (1.0 - opacity)).round() as u8
        };
        Self {
            r: mix(self.r, background.r),
            g: mix(self.g, background.g),
            b: mix(self.b, background.b),
        }
    }

    /// WCAG contrast ratio, from 1.0 to 21.0. Argument order does not matter.
    pub fn contrast(self, other: Self) -> f64 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// The more readable of [`ON_LIGHT`] and [`ON_DARK`] on this background.
    pub fn foreground(self) -> Self {
        if self.contrast(ON_LIGHT) >= self.contrast(ON_DARK) {
            ON_LIGHT
        } else {
            ON_DARK
        }
    }
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }
}

/// The text was not a colour in the form `#rrggbb`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParseRgbError;

impl fmt::Display for ParseRgbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("expected a colour in the form #rrggbb")
    }
}

impl std::error::Error for ParseRgbError {}

impl FromStr for Rgb {
    type Err = ParseRgbError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let hex = s.strip_prefix('#').ok_or(ParseRgbError)?;
        // Checked separately because from_str_radix also accepts a leading '+'.
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(ParseRgbError);
        }
        let value = u32::from_str_radix(hex, 16).map_err(|_| ParseRgbError)?;
        let [_, r, g, b] = value.to_be_bytes();
        Ok(Self { r, g, b })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_accent_round_trips() {
        assert_eq!(DEFAULT_ACCENT.to_string(), "#47b895");
        assert_eq!("#47B895".parse(), Ok(DEFAULT_ACCENT));
    }

    #[test]
    fn rejects_malformed_colours() {
        for bad in [
            "", "#", "47b895", "#47b89", "#47b8950", "#+7b895", "#47b89g", "#ąąą",
        ] {
            assert_eq!(bad.parse::<Rgb>(), Err(ParseRgbError), "{bad:?}");
        }
    }

    #[test]
    fn contrast_has_known_extremes() {
        assert!((ON_DARK.contrast(Rgb::new(0, 0, 0)) - 21.0).abs() < 1e-9);
        assert!((DEFAULT_ACCENT.contrast(DEFAULT_ACCENT) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn text_on_default_accent_is_dark_and_readable() {
        assert_eq!(DEFAULT_ACCENT.foreground(), ON_LIGHT);
        assert!(DEFAULT_ACCENT.contrast(ON_LIGHT) >= 4.5);
        assert!(DEFAULT_ACCENT.contrast(ON_DARK) < 4.5);
        assert_eq!(Rgb::new(0, 0, 0x80).foreground(), ON_DARK);
    }
}
