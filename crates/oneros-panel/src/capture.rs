//! Small pictures of windows.
//!
//! Our window manager lets the server keep the whole content of every window, so
//! a picture can be taken of windows that others cover. The server scales it, so
//! that little data is transferred. Hidden windows have no content; the last one
//! is therefore held by a name until a picture was taken of it.

use std::collections::HashMap;

use oneros_draw::Pixmap;
use oneros_x11::{Area, Result, download};
use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::protocol::composite::{self, ConnectionExt as _};
use x11rb::protocol::render::{self, ConnectionExt as _, *};
use x11rb::protocol::xproto::{
    ConnectionExt as _, Drawable, MapState, SubwindowMode, Visualid, Window,
};
use x11rb::rust_connection::RustConnection;

/// Largest size of a picture in logical pixels, for the overview.
pub const SIZE: (f32, f32) = (288.0, 180.0);

pub struct Capture {
    formats: Vec<(Visualid, Pictformat)>,
    target: Pictformat,
    root: Window,
    limit: (f32, f32),
    composite: bool,
    kept: HashMap<Window, Kept>,
}

/// The content of the frame around a window.
struct Kept {
    pixmap: u32,
    format: Pictformat,
    /// Where the window is in it.
    at: (i16, i16),
    size: (u16, u16),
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
        let composite = conn
            .extension_information(composite::X11_EXTENSION_NAME)?
            .is_some()
            && conn.composite_query_version(0, 4)?.reply().is_ok();
        Ok(target.map(|target| Self {
            formats,
            target,
            root,
            limit: (SIZE.0 * scale, SIZE.1 * scale),
            composite,
            kept: HashMap::new(),
        }))
    }

    fn format(&self, visual: Visualid) -> Option<Pictformat> {
        self.formats.iter().find(|f| f.0 == visual).map(|f| f.1)
    }

    /// Hold on to the content of a window that is shown now. If that fails,
    /// because it was hidden meanwhile, what was held before stays.
    fn keep(&mut self, conn: &RustConnection, window: Window) -> Result<()> {
        if !self.composite {
            return Ok(());
        }
        let mut frame = window;
        loop {
            match conn.query_tree(frame)?.reply() {
                Ok(tree) if tree.parent == self.root => break,
                Ok(tree) if tree.parent != x11rb::NONE => frame = tree.parent,
                _ => return Ok(()),
            }
        }
        let (inside, attributes) = (
            conn.get_geometry(window)?,
            conn.get_window_attributes(frame)?,
        );
        let (Ok(inside), Ok(attributes)) = (inside.reply(), attributes.reply()) else {
            return Ok(());
        };
        let Some(format) = self.format(attributes.visual) else {
            return Ok(());
        };
        let pixmap = conn.generate_id()?;
        // Fails for windows whose content the server does not keep.
        if conn
            .composite_name_window_pixmap(frame, pixmap)?
            .check()
            .is_ok()
        {
            let kept = Kept {
                pixmap,
                format,
                at: if frame == window {
                    (0, 0)
                } else {
                    (inside.x, inside.y)
                },
                size: (inside.width, inside.height),
            };
            if let Some(old) = self.kept.insert(window, kept) {
                conn.free_pixmap(old.pixmap)?;
            }
        }
        Ok(())
    }

    fn release(&mut self, conn: &RustConnection, window: Window) -> Result<()> {
        if let Some(kept) = self.kept.remove(&window) {
            conn.free_pixmap(kept.pixmap)?;
        }
        Ok(())
    }

    /// The window has this size now, so its content is kept elsewhere.
    pub fn resized(
        &mut self,
        conn: &RustConnection,
        window: Window,
        size: (u16, u16),
    ) -> Result<()> {
        match self.kept.get(&window) {
            Some(kept) if kept.size != size => self.keep(conn, window),
            _ => Ok(()),
        }
    }

    /// Look which of these windows are shown. Returns pictures of those that
    /// have just been hidden.
    pub fn follow(
        &mut self,
        conn: &RustConnection,
        windows: &[Window],
    ) -> Result<Vec<(Window, Pixmap)>> {
        let gone: Vec<Window> = self.kept.keys().copied().collect();
        for window in gone.into_iter().filter(|w| !windows.contains(w)) {
            self.release(conn, window)?;
        }
        let mut requests = Vec::new();
        for window in windows {
            requests.push((*window, conn.get_window_attributes(*window)?));
        }
        let mut pictures = Vec::new();
        for (window, request) in requests {
            let shown = request
                .reply()
                .is_ok_and(|reply| reply.map_state == MapState::VIEWABLE);
            match self.kept.get(&window) {
                None if shown => self.keep(conn, window)?,
                Some(kept) if !shown => {
                    let picture =
                        self.shrink(conn, kept.pixmap, kept.format, kept.at, kept.size)?;
                    pictures.extend(picture.map(|picture| (window, picture)));
                    self.release(conn, window)?;
                }
                _ => {}
            }
        }
        Ok(pictures)
    }

    /// Whether [`Self::take`] gets the whole window, even if others cover it.
    pub fn is_kept(&self, window: Window) -> bool {
        self.kept.contains_key(&window)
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
        match self.format(attributes.visual) {
            Some(format) if attributes.map_state == MapState::VIEWABLE => {
                let size = (geometry.width, geometry.height);
                self.shrink(conn, window, format, (0, 0), size)
            }
            _ => Ok(None),
        }
    }

    /// A small picture of a part of something on the server.
    fn shrink(
        &self,
        conn: &RustConnection,
        from: Drawable,
        format: Pictformat,
        at: (i16, i16),
        size: (u16, u16),
    ) -> Result<Option<Pixmap>> {
        // Twice the size, halved below: smoother than one large step.
        let (width, height) = scaled(size, self.limit);
        let (across, down) = (
            (width * 2).min(size.0.into()),
            (height * 2).min(size.1.into()),
        );

        let source = conn.generate_id()?;
        let aux = CreatePictureAux::new().subwindowmode(SubwindowMode::INCLUDE_INFERIORS);
        conn.render_create_picture(source, from, format, &aux)?;
        let ratio = |from: u16, to: u32| (f64::from(from) / f64::from(to) * 65536.0) as i32;
        let transform = Transform {
            matrix11: ratio(size.0, across),
            matrix22: ratio(size.1, down),
            matrix13: i32::from(at.0) << 16,
            matrix23: i32::from(at.1) << 16,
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
