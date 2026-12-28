//! Windows as the switcher and the overview show them.

use std::rc::Rc;

use oneros_draw::{Fonts, Icon, Painter, Pixmap, TextStyle};

use crate::look::{Look, SOFT};

/// Proportions of the space for a picture: height for each width.
pub const SHAPE: f32 = 0.625;

pub struct Shown {
    pub window: u32,
    pub title: String,
    /// Name of the application.
    pub application: String,
    pub icon: Option<Icon>,
    /// Shown when there is no icon.
    pub letter: char,
    pub workspace: u32,
    /// Windows of the application that take part.
    pub count: usize,
    /// Left, top, width and height as shares of the screen.
    pub place: [f32; 4],
    /// Missing if the window was never seen in front.
    pub picture: Option<Rc<Pixmap>>,
}

/// `2 okna`
pub fn count(windows: usize) -> String {
    let form = match (windows, windows % 10, windows % 100) {
        (1, ..) => "okno",
        (_, 2..=4, tens) if !(12..=14).contains(&tens) => "okna",
        _ => "okien",
    };
    format!("{windows} {form}")
}

/// Largest size with the proportions of a picture that fits.
pub fn fit(picture: &Pixmap, (width, height): (f32, f32)) -> (f32, f32) {
    let (across, down) = (picture.width() as f32, picture.height() as f32);
    let scale = (width / across).min(height / down);
    (across * scale, down * scale)
}

/// Draw the application's icon, or its letter, centred here.
pub fn draw_icon(
    painter: &mut Painter,
    fonts: &mut Fonts,
    look: &Look,
    shown: &Shown,
    (x, y): (f32, f32),
    size: f32,
) {
    if let Some(icon) = shown.icon {
        let half = size / 2.0;
        painter.icon(icon, x - half, y - half, size, look.accent);
    } else {
        let letter = shown.letter.to_string();
        let style = TextStyle::strong(size * 0.8);
        painter.centered(fonts, &letter, x, y, style, look.accent);
    }
}

/// Draw the picture of a window into a tile of this width.
pub fn draw_picture(
    painter: &mut Painter,
    fonts: &mut Fonts,
    look: &Look,
    shown: &Shown,
    (x, y): (f32, f32),
    width: f32,
) {
    let height = width * SHAPE;
    painter.rounded(x, y, width, height, 6.0, look.bar);
    if let Some(picture) = &shown.picture {
        let (w, h) = fit(picture, (width, height));
        let (left, top) = (x + (width - w) / 2.0, y + (height - h) / 2.0);
        painter.thumbnail(left, top, w, h, 6.0, picture);
    } else {
        let size = (width / 5.0).clamp(12.0, 40.0);
        let center = (x + width / 2.0, y + height / 2.0);
        if let Some(icon) = shown.icon {
            let half = size / 2.0;
            painter.icon(icon, center.0 - half, center.1 - half, size, SOFT);
        } else {
            draw_icon(painter, fonts, look, shown, center, size);
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// One window of an application of its own for each workspace given.
    pub fn sample(workspaces: &[u32]) -> Vec<Shown> {
        (1..)
            .zip(workspaces)
            .map(|(window, workspace)| Shown {
                window,
                title: format!("Okno {window}"),
                application: "Pliki".to_owned(),
                icon: (window % 2 == 0).then_some(Icon::Files),
                letter: 'P',
                workspace: *workspace,
                count: window as usize,
                place: [0.1, 0.1, 0.5, 0.5],
                picture: (window % 3 != 0)
                    .then(|| Pixmap::new(90 * window, 100).map(Rc::new))
                    .flatten(),
            })
            .collect()
    }

    #[test]
    fn counts_in_polish() {
        for (number, expected) in [
            (1, "1 okno"),
            (3, "3 okna"),
            (5, "5 okien"),
            (12, "12 okien"),
            (22, "22 okna"),
            (112, "112 okien"),
        ] {
            assert_eq!(count(number), expected);
        }
    }

    #[test]
    fn pictures_keep_their_proportions() {
        let picture = Pixmap::new(200, 100).unwrap();
        assert_eq!(fit(&picture, (100.0, 100.0)), (100.0, 50.0));
        assert_eq!(fit(&picture, (1000.0, 200.0)), (400.0, 200.0));
    }
}
