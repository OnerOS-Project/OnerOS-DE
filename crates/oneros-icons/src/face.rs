//! What stands for an application where it is shown: our own line icon, or else
//! its icon from the installed themes, or else a letter.

use std::rc::Rc;

use oneros_core::color::Rgb;
use oneros_draw::{Fonts, Icon, Painter, Pixmap, TextStyle};

/// Pictures fill their area less than line icons do.
const LARGER: f32 = 1.4;

#[derive(Clone, Debug)]
pub enum Face {
    Icon(Icon),
    Picture(Rc<Pixmap>),
    Letter(char),
}

impl PartialEq for Face {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Icon(a), Self::Icon(b)) => a == b,
            (Self::Picture(a), Self::Picture(b)) => Rc::ptr_eq(a, b),
            (Self::Letter(a), Self::Letter(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for Face {}

impl Face {
    /// The first letter of a name.
    pub fn letter(name: &str) -> Self {
        let letter = name
            .chars()
            .find(|c| c.is_alphanumeric())
            .and_then(|c| c.to_uppercase().next());
        Self::Letter(letter.unwrap_or('?'))
    }

    /// Draw it centred here, where a line icon would have this size. Pictures
    /// keep their own colours.
    pub fn draw(
        &self,
        painter: &mut Painter,
        fonts: &mut Fonts,
        (center, middle): (f32, f32),
        size: f32,
        color: Rgb,
    ) {
        let half = size / 2.0;
        match self {
            Self::Icon(icon) => painter.icon(*icon, center - half, middle - half, size, color),
            Self::Picture(picture) => {
                let half = half * LARGER;
                let (x, y) = (center - half, middle - half);
                painter.thumbnail(x, y, 2.0 * half, 2.0 * half, 0.0, picture);
            }
            Self::Letter(letter) => {
                let style = TextStyle::strong(size * 0.85);
                painter.centered(fonts, &letter.to_string(), center, middle, style, color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_leaves_a_mark() {
        assert_eq!(Face::letter("„żaba"), Face::Letter('Ż'));
        assert_eq!(Face::letter(""), Face::Letter('?'));
        let mut picture = Pixmap::new(4, 4).unwrap();
        picture.data_mut().fill(255);
        let picture = Face::Picture(Rc::new(picture));
        assert_eq!(picture, picture.clone());
        for face in [Face::Icon(Icon::Web), picture, Face::Letter('A')] {
            let mut painter = Painter::new(1.0, (40, 40)).unwrap();
            let color = Rgb::new(255, 255, 255);
            face.draw(
                &mut painter,
                &mut Fonts::default(),
                (20.0, 20.0),
                20.0,
                color,
            );
            assert!(painter.pixmap().data().iter().any(|b| *b > 0), "{face:?}");
        }
    }
}
