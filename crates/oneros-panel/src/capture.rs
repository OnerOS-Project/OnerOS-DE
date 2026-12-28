//! Small pictures of windows.
//!
//! Without a compositing manager the server only knows the visible content of a
//! window. Pictures are therefore taken of the active window, which is on top,
//! and kept. The server scales them down, so that little data is transferred.

use oneros_draw::Pixmap;
use oneros_x11::{Area, Result, download};
use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::protocol::render::{self, ConnectionExt as _, *};
use x11rb::protocol::xproto::{ConnectionExt as _, SubwindowMode, Visualid, Window};
use x11rb::rust_connection::RustConnection;

/// Largest size of a picture in logical pixels, for the overview.
pub const SIZE: (f32, f32) = (288.0, 180.0);

pub struct Capture {
    formats: Vec<(Visualid, Pictformat)>,
    target: Pictformat,
    root: Window,
    limit: (f32, f32),
}

/// Size of a window of `size` scaled down into `limit`.
fn scaled(size: (u16, u16), limit: (f32, f32)) -> (u32, u32) {
    let (width, height) = (f32::from(size.0), f32::from(size.1));
    let scale = (limit.0 / width).min(limit.1 / height).min(1.0);
    let part = |length: f32| ((length * scale).round() as u32).max(1);
    (part(width), part(height))
}

impl Capture {
    /// `None` if the server cannot scale.
    pub fn new(
        conn: &RustConnection,
        root: Window,
        visual: Visualid,
        scale: f32,
    ) -> Result<Option<Self>> {
        if conn
            .extension_information(render::X11_EXTENSION_NAME)?
            .is_none()
        {
            return Ok(None);
        }
        let reply = conn.render_query_pict_formats()?.reply()?;
        let formats: Vec<_> = reply
            .screens
            .iter()
            .flat_map(|screen| &screen.depths)
            .flat_map(|depth| &depth.visuals)
            .map(|visual| (visual.visual, visual.format))
            .collect();
        let target = formats.iter().find(|(v, _)| *v == visual).map(|f| f.1);
        Ok(target.map(|target| Self {
            formats,
            target,
            root,
            limit: (SIZE.0 * scale, SIZE.1 * scale),
        }))
    }

    /// `None` if the window is gone or not shown.
    pub fn take(&self, conn: &RustConnection, window: Window) -> Result<Option<Pixmap>> {
        let (attributes, geometry) = (
            conn.get_window_attributes(window)?,
            conn.get_geometry(window)?,
        );
        let (Ok(attributes), Ok(geometry)) = (attributes.reply(), geometry.reply()) else {
            return Ok(None);
        };
        let format = self.formats.iter().find(|f| f.0 == attributes.visual);
        let viewable = attributes.map_state == x11rb::protocol::xproto::MapState::VIEWABLE;
        let (Some((_, format)), true) = (format, viewable) else {
            return Ok(None);
        };
        // Twice the size, halved below: smoother than one large step.
        let (width, height) = scaled((geometry.width, geometry.height), self.limit);
        let (across, down) = (
            (width * 2).min(geometry.width.into()),
            (height * 2).min(geometry.height.into()),
        );

        let source = conn.generate_id()?;
        let aux = CreatePictureAux::new().subwindowmode(SubwindowMode::INCLUDE_INFERIORS);
        conn.render_create_picture(source, window, *format, &aux)?;
        let ratio = |from: u16, to: u32| (f64::from(from) / f64::from(to) * 65536.0) as i32;
        let transform = Transform {
            matrix11: ratio(geometry.width, across),
            matrix22: ratio(geometry.height, down),
            matrix33: 65536,
            ..Transform::default()
        };
        conn.render_set_picture_transform(source, transform)?;
        conn.render_set_picture_filter(source, b"bilinear", &[])?;
        let pixmap = conn.generate_id()?;
        conn.create_pixmap(24, pixmap, self.root, across as u16, down as u16)?;
        let target = conn.generate_id()?;
        conn.render_create_picture(target, pixmap, self.target, &CreatePictureAux::new())?;
        conn.render_composite(
            PictOp::SRC,
            source,
            x11rb::NONE,
            target,
            0,
            0,
            0,
            0,
            0,
            0,
            across as u16,
            down as u16,
        )?;
        let area = Area {
            x: 0,
            y: 0,
            width: across,
            height: down,
        };
        let large = download(conn, pixmap, area)?;
        conn.render_free_picture(source)?;
        conn.render_free_picture(target)?;
        conn.free_pixmap(pixmap)?;
        Ok(large.and_then(|large| {
            if (across, down) == (width * 2, height * 2) {
                halved(&large)
            } else {
                Some(large)
            }
        }))
    }
}

fn halved(large: &Pixmap) -> Option<Pixmap> {
    let (width, height) = (large.width() / 2, large.height() / 2);
    let mut small = Pixmap::new(width, height)?;
    let source = large.data().as_chunks::<4>().0;
    let stride = large.width() as usize;
    for (index, pixel) in (0..).zip(small.data_mut().as_chunks_mut::<4>().0) {
        let at = (index / width as usize * stride + index % width as usize) * 2;
        let four = [at, at + 1, at + stride, at + stride + 1].map(|at| source[at]);
        *pixel = [0, 1, 2, 3].map(|c| {
            let sum: u16 = four.iter().map(|from| u16::from(from[c])).sum();
            (sum / 4) as u8
        });
    }
    Some(small)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_keep_their_proportions() {
        assert_eq!(scaled((2000, 1250), SIZE), (288, 180));
        assert_eq!(scaled((400, 1000), SIZE), (72, 180));
        assert_eq!(scaled((100, 50), SIZE), (100, 50));
        assert_eq!(scaled((30000, 1), SIZE), (288, 1));
    }

    #[test]
    fn halving_averages_four_pixels() {
        let mut large = Pixmap::new(4, 2).unwrap();
        let pixels = large.data_mut().as_chunks_mut::<4>().0;
        pixels.fill([100, 100, 100, 255]);
        pixels[0] = [200, 0, 100, 255];
        let small = halved(&large).unwrap();
        assert_eq!((small.width(), small.height()), (2, 1));
        assert_eq!(small.data(), [125, 75, 100, 255, 100, 100, 100, 255]);
    }
}
