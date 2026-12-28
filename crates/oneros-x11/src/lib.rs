//! What the X11 parts of several components share: moving pictures to and from
//! the server, and the contract between the wallpaper and the glass surfaces.

pub mod app;
pub mod clients;
pub mod clipboard;
pub mod displays;
mod keyboard;
mod round;
mod wallpaper;
mod window;

use std::error::Error;

use oneros_draw::Pixmap;
use x11rb::connection::{Connection as _, RequestConnection};
use x11rb::protocol::Event;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

pub use keyboard::{lock_owner, read_layouts, set_layout};
pub use oneros_draw::Backdrop;
pub use round::{coverage, ignore_input, inset, round_corners};
pub use wallpaper::{Glass, Wallpaper, WallpaperAtoms};

pub use window::{
    create_window, grab, keep_picture, place, read_digit, read_key, set_class, show_popup, ungrab,
    whole,
};

pub type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

/// A rectangle in device pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Send part of a picture to the same place in a window or pixmap of 24 bits.
/// Transparency is ignored.
pub fn upload(
    conn: &RustConnection,
    target: Drawable,
    gc: Gcontext,
    picture: &Pixmap,
    area: Area,
) -> Result<()> {
    let x = area.x.max(0) as usize;
    let y = area.y.max(0) as usize;
    let width = (area.width as usize).min((picture.width() as usize).saturating_sub(x));
    let height = (area.height as usize).min((picture.height() as usize).saturating_sub(y));
    if width == 0 || height == 0 {
        return Ok(());
    }
    let stride = picture.width() as usize * 4;
    // Requests are limited in size, so large areas go in strips.
    let rows = ((conn.maximum_request_bytes() - 64) / (width * 4)).max(1);
    let mut data = Vec::with_capacity(width * 4 * rows.min(height));
    for first in (0..height).step_by(rows) {
        let count = rows.min(height - first);
        data.clear();
        for row in first..first + count {
            let start = (y + row) * stride + x * 4;
            for pixel in picture.data()[start..start + width * 4].as_chunks::<4>().0 {
                data.extend([pixel[2], pixel[1], pixel[0], 0]);
            }
        }
        conn.put_image(
            ImageFormat::Z_PIXMAP,
            target,
            gc,
            width as u16,
            count as u16,
            x as i16,
            (y + first) as i16,
            0,
            24,
            &data,
        )?;
    }
    Ok(())
}

/// Read part of a drawable of 24 bits. `None` if it is gone or too small.
pub fn download(conn: &RustConnection, source: Drawable, area: Area) -> Result<Option<Pixmap>> {
    let request = conn.get_image(
        ImageFormat::Z_PIXMAP,
        source,
        area.x as i16,
        area.y as i16,
        area.width as u16,
        area.height as u16,
        !0,
    )?;
    let Ok(reply) = request.reply() else {
        return Ok(None);
    };
    let Some(mut picture) = Pixmap::new(area.width, area.height) else {
        return Ok(None);
    };
    if reply.data.len() != picture.data().len() {
        return Ok(None);
    }
    let pixels = picture.data_mut().as_chunks_mut::<4>().0;
    for (pixel, from) in pixels.iter_mut().zip(reply.data.as_chunks::<4>().0) {
        *pixel = [from[2], from[1], from[0], 255];
    }
    Ok(Some(picture))
}

/// The event that was put aside, or the next one.
pub fn next_event(conn: &RustConnection, waiting: &mut Option<Event>) -> Result<Option<Event>> {
    match waiting.take() {
        None => Ok(conn.poll_for_event()?),
        event => Ok(event),
    }
}

/// Read a property made of 32-bit values. Empty if the window or property does
/// not exist, because windows may vanish at any time.
pub fn read32(conn: &RustConnection, window: Window, property: Atom) -> Result<Vec<u32>> {
    let reply = conn
        .get_property(false, window, property, AtomEnum::ANY, 0, 1024)?
        .reply()
        .ok();
    Ok(reply
        .and_then(|r| r.value32().map(Iterator::collect))
        .unwrap_or_default())
}
