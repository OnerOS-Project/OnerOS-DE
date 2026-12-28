//! Colours of the shell surfaces in both styles.

use oneros_core::appearance::{Appearance, GLASS_MUTED, GLASS_RAISED, GLASS_TINT, Style};
use oneros_core::color::Rgb;
use oneros_draw::{Backdrop, Ink, Painter, Pixmap};

const WHITE: Rgb = Rgb::new(0xff, 0xff, 0xff);
/// How much of the way to opaque the glass of windows goes.
const MORE_TINT: f32 = 0.2;

/// Background of a window.
pub const GROUND: Rgb = Rgb::new(0x18, 0x18, 0x18);
pub const TEXT: Rgb = WHITE;
pub const SOFT: Rgb = Rgb::new(0xe0, 0xe0, 0xe0);

/// A part of a surface, in logical pixels.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Place {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn has(&self, x: f32, y: f32) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }
}

#[derive(Clone, Copy)]
pub struct Look {
    pub accent: Rgb,
    pub muted: Rgb,
    /// Panel and dock.
    pub bar: Ink,
    /// Menus.
    pub sheet: Ink,
    /// Where nothing may show through.
    pub solid: Rgb,
    /// Bars and side bars of a window, on its background.
    pub side: Ink,
    /// Something sunken, such as a field in a bar.
    pub well: Ink,
    /// Something that lies on a menu.
    pub raised: Ink,
    pub field: Ink,
    pub highlight: Ink,
    pub line: Ink,
}

impl Look {
    /// `least_opacity` is `None` where glass has nothing to show.
    pub fn new(appearance: &Appearance, least_opacity: Option<f64>) -> Self {
        let accent = appearance.accent();
        let white = |alpha: f32| Ink {
            color: WHITE,
            alpha,
        };
        let solid = Rgb::new(0x1c, 0x1e, 0x24);
        let raised = Rgb::new(0x2a, 0x2d, 0x36).into();
        match (appearance.style, least_opacity) {
            (Style::Glass, Some(least)) => {
                let tint = Ink {
                    color: GLASS_TINT,
                    alpha: appearance.opacity(least) as f32,
                };
                Self {
                    accent,
                    muted: GLASS_MUTED,
                    bar: tint,
                    sheet: tint,
                    solid,
                    side: white(0.04),
                    well: Ink {
                        color: GROUND,
                        alpha: 0.35,
                    },
                    raised,
                    field: white(GLASS_RAISED as f32),
                    highlight: white(0.14),
                    line: white(0.26),
                }
            }
            _ => Self {
                accent,
                muted: Rgb::new(0xa3, 0xad, 0xbd),
                bar: Rgb::new(0x15, 0x17, 0x1c).into(),
                sheet: solid.into(),
                solid,
                side: solid.into(),
                well: GROUND.into(),
                raised,
                field: solid.into(),
                highlight: Rgb::new(0x2a, 0x2d, 0x36).into(),
                line: Rgb::new(0x3a, 0x3e, 0x49).into(),
            },
        }
    }

    /// For the windows of applications. More lies on top of each other there, so
    /// glass is tinted a little more to keep all text readable.
    pub fn for_window(appearance: &Appearance, least_opacity: Option<f64>) -> Self {
        let look = Self::new(appearance, least_opacity);
        if look.sheet.alpha >= 1.0 {
            return look;
        }
        let tint = Ink {
            alpha: look.sheet.alpha + (1.0 - look.sheet.alpha) * MORE_TINT,
            ..look.sheet
        };
        let raised = Ink {
            color: WHITE,
            alpha: GLASS_RAISED as f32,
        };
        Self {
            bar: tint,
            sheet: tint,
            raised,
            ..look
        }
    }

    /// The background of a window, to be brought back by [`Painter::clear`].
    /// `below` is the blurred wallpaper where the window is.
    pub fn ground(&self, painter: &mut Painter, below: Option<&Pixmap>) {
        let picture = painter.pixmap();
        let (width, height) = (picture.width() as f32, picture.height() as f32);
        painter.fill(0.0, 0.0, width, height, GROUND);
        if let Some(below) = below.filter(|_| self.sheet.alpha < 1.0) {
            painter.replace(below);
            painter.fill(0.0, 0.0, width, height, self.sheet);
        }
        painter.keep_as_base();
    }

    /// A bar over whatever has been drawn there.
    pub fn cover(&self, painter: &mut Painter, Place { x, y, w, h }: Place) {
        if self.side.alpha < 1.0 {
            painter.clear(x, y, w, h);
        }
        painter.fill(x, y, w, h, self.side);
    }

    /// Draw the background of a floating surface: rounded, with a thin border,
    /// and outside the corners what lies below.
    pub fn floating(
        &self,
        painter: &mut Painter,
        (width, height): (f32, f32),
        radius: f32,
        surface: Ink,
        backdrop: Option<&Backdrop>,
    ) {
        painter.fill(0.0, 0.0, width, height, Rgb::new(0x18, 0x18, 0x18));
        if let Some(backdrop) = backdrop {
            painter.replace(&backdrop.sharp);
            if surface.alpha < 1.0 {
                painter.rounded_picture(0.0, 0.0, width, height, radius, &backdrop.blurred);
            }
        }
        painter.rounded(0.0, 0.0, width, height, radius, surface);
        painter.outline(0.0, 0.0, width, height, radius, self.line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oneros_core::appearance::least_glass_opacity;

    #[test]
    fn text_on_glass_windows_stays_readable() {
        for value in (0..=255).step_by(15) {
            let below = Rgb::new(value, value, value);
            let least = f64::from(least_glass_opacity(below)) / 100.0;
            let text = "style = glass\nglass = 100";
            let appearance = Appearance::parse(text).unwrap();
            let look = Look::for_window(&appearance, Some(least));
            let mut surface = below;
            for layer in [look.sheet, look.side, look.raised] {
                surface = layer.color.over(surface, f64::from(layer.alpha));
            }
            let contrast = look.muted.contrast(surface);
            assert!(contrast >= 4.5, "{value}: {contrast}");
        }
    }
}
