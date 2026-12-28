//! Colours of the shell surfaces in both styles.

use oneros_core::appearance::{Appearance, GLASS_MUTED, GLASS_RAISED, GLASS_TINT, Style};
use oneros_core::color::Rgb;
use oneros_draw::{Ink, Painter};
use oneros_x11::Backdrop;

const WHITE: Rgb = Rgb::new(0xff, 0xff, 0xff);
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
                raised,
                field: solid.into(),
                highlight: Rgb::new(0x2a, 0x2d, 0x36).into(),
                line: Rgb::new(0x3a, 0x3e, 0x49).into(),
            },
        }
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
