//! A frame that shows where a dragged window would go.
//!
//! X11 has no translucent windows without a compositing manager, so only a line
//! is drawn: a window from which SHAPE cuts out the middle.

use oneros_core::color::Rgb;
use oneros_core::geometry::Rect;
use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::protocol::shape::{self, ConnectionExt as _, SK, SO};
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

use crate::Result;

const LINE: i32 = 4;

pub struct Outline {
    /// `None` without SHAPE: it would cover everything.
    window: Option<Window>,
    shown: Option<Rect>,
}

impl Outline {
    pub fn new(conn: &RustConnection, root: Window) -> Result<Self> {
        let window = if conn
            .extension_information(shape::X11_EXTENSION_NAME)?
            .is_some()
        {
            let window = conn.generate_id()?;
            let (depth, class) = (x11rb::COPY_DEPTH_FROM_PARENT, WindowClass::INPUT_OUTPUT);
            let aux = CreateWindowAux::new().override_redirect(1);
            conn.create_window(depth, window, root, 0, 0, 1, 1, 0, class, 0, &aux)?;
            Some(window)
        } else {
            None
        };
        Ok(Self {
            window,
            shown: None,
        })
    }

    /// Show the outline around this area, or hide it. Returns whether anything
    /// changed.
    pub fn show(&mut self, conn: &RustConnection, area: Option<Rect>, color: Rgb) -> Result<bool> {
        let Some(window) = self.window.filter(|_| area != self.shown) else {
            return Ok(false);
        };
        self.shown = area;
        let Some(area) = area else {
            conn.unmap_window(window)?;
            return Ok(true);
        };
        let pixel = u32::from_be_bytes([0, color.r, color.g, color.b]);
        let aux = ChangeWindowAttributesAux::new().background_pixel(pixel);
        conn.change_window_attributes(window, &aux)?;
        let (width, height) = (area.width.max(1), area.height.max(1));
        let aux = ConfigureWindowAux::new()
            .x(area.x)
            .y(area.y)
            .width(width.cast_unsigned())
            .height(height.cast_unsigned())
            .stack_mode(StackMode::ABOVE);
        conn.configure_window(window, &aux)?;
        let side = |x: i32, y: i32, width: i32, height: i32| Rectangle {
            x: x as i16,
            y: y as i16,
            width: width as u16,
            height: height as u16,
        };
        let sides = [
            side(0, 0, width, LINE),
            side(0, height - LINE, width, LINE),
            side(0, 0, LINE, height),
            side(width - LINE, 0, LINE, height),
        ];
        let order = ClipOrdering::UNSORTED;
        conn.shape_rectangles(SO::SET, SK::BOUNDING, order, window, 0, 0, &sides)?;
        conn.map_window(window)?;
        conn.clear_area(false, window, 0, 0, 0, 0)?;
        Ok(true)
    }
}
