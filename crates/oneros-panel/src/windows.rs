//! Windows as the switcher and the overview show them.

use std::rc::Rc;

use oneros_draw::{Fonts, NORMAL, Painter, Pixmap};

use oneros_icons::Face;
use oneros_ui::look::{Look, SOFT, TEXT};

/// Proportions of the space for a picture: height for each width.
pub const SHAPE: f32 = 0.625;

pub struct Shown {
    pub window: u32,
    pub title: String,
    /// Name of the application.
    pub application: String,
    pub face: Face,
    pub workspace: u32,
    /// Windows of the application that take part.
    pub count: usize,
    /// Left, top, width and height as shares of the screen.
    pub place: [f32; 4],
    /// Missing if the window was never shown.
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
        shown.face.draw(painter, fonts, center, size, SOFT);
    }
}

/// Space below a picture for the title.
pub const CAPTION: f32 = 32.0;

/// Draw a window to choose from: its picture, and its icon and title below.
pub fn draw_tile(
    painter: &mut Painter,
    fonts: &mut Fonts,
    look: &Look,
    shown: &Shown,
    (x, y, w): (f32, f32, f32),
    chosen: bool,
) {
    let h = w * SHAPE;
    draw_picture(painter, fonts, look, shown, (x, y), w);
    let line = if chosen {
        look.accent.into()
    } else {
        look.line
    };
    painter.outline(x, y, w, h, 6.0, line);
    painter.outline(x - 1.0, y - 1.0, w + 2.0, h + 2.0, 7.0, line);
    let middle = y + h + 18.0;
    let used = fonts
        .width(&shown.title, NORMAL, painter.scale())
        .min(w - 28.0);
    let left = x + (w - used - 24.0) / 2.0;
    let icon = (left + 8.0, middle);
    shown.face.draw(painter, fonts, icon, 16.0, look.accent);
    let color = if chosen { TEXT } else { SOFT };
    let (from, title) = (left + 24.0, &shown.title);
    painter.text_within(fonts, title, from, middle, NORMAL, color, w - 28.0);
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
                face: if window % 2 == 0 {
                    Face::Icon(oneros_draw::Icon::Files)
                } else {
                    Face::Letter('P')
                },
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
