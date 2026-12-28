//! What windows look like when others cover them, and the place that a dragged
//! window would fill.
//!
//! The server keeps the whole content of redirected windows, but still shows
//! them itself, so this is no compositing manager (D-040). The preview of a
//! place is put together once from the windows below: that makes it look
//! translucent, which X11 windows cannot be.

use oneros_core::color::Rgb;
use oneros_core::geometry::Rect;
use oneros_x11::round_corners;
use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::protocol::composite::{self, ConnectionExt as _, Redirect};
use x11rb::protocol::render::{
    self, Color, ConnectionExt as _, CreatePictureAux, PictOp, Pictformat,
};
use x11rb::protocol::xproto::{ConnectionExt as _, *};
use x11rb::rust_connection::RustConnection;

use crate::Result;

/// Share of the accent over the windows, of 65535.
const TINT: u32 = 0x5000;
const LINE: i32 = 2;
const RADIUS: i32 = 10;

pub struct Scene {
    composite: bool,
    /// Of the screen. `None` without RENDER: there is no preview then.
    format: Option<Pictformat>,
    root: Window,
    window: Window,
    shown: Option<Rect>,
}

fn ink(color: Rgb, alpha: u32) -> Color {
    // Colours are multiplied by their opacity.
    let part = |value: u8| (u32::from(value) * 257 * alpha / 0xffff) as u16;
    Color {
        red: part(color.r),
        green: part(color.g),
        blue: part(color.b),
        alpha: alpha as u16,
    }
}

fn rectangle(x: i32, y: i32, width: i32, height: i32) -> Rectangle {
    Rectangle {
        x: x as i16,
        y: y as i16,
        width: width.max(0) as u16,
        height: height.max(0) as u16,
    }
}

impl Scene {
    pub fn new(conn: &RustConnection, screen: &Screen) -> Result<Self> {
        let has = |name| -> Result<bool> { Ok(conn.extension_information(name)?.is_some()) };
        let composite = has(composite::X11_EXTENSION_NAME)?
            && conn.composite_query_version(0, 4)?.reply().is_ok();
        let format = if has(render::X11_EXTENSION_NAME)? {
            let formats = conn.render_query_pict_formats()?.reply()?;
            let mut visuals = formats
                .screens
                .iter()
                .flat_map(|screen| &screen.depths)
                .flat_map(|depth| &depth.visuals);
            let own = visuals.find(|visual| visual.visual == screen.root_visual);
            own.map(|visual| visual.format)
        } else {
            None
        };
        let window = conn.generate_id()?;
        let (depth, class) = (x11rb::COPY_DEPTH_FROM_PARENT, WindowClass::INPUT_OUTPUT);
        let aux = CreateWindowAux::new().override_redirect(1);
        conn.create_window(depth, window, screen.root, 0, 0, 1, 1, 0, class, 0, &aux)?;
        Ok(Self {
            composite,
            format,
            root: screen.root,
            window,
            shown: None,
        })
    }

    /// Let the server keep the whole content of a window, or no longer.
    pub fn keep(&self, conn: &RustConnection, window: Window, keep: bool) -> Result<()> {
        if self.composite {
            if keep {
                conn.composite_redirect_window(window, Redirect::AUTOMATIC)?
            } else {
                conn.composite_unredirect_window(window, Redirect::AUTOMATIC)?
            }
            .ignore_error();
        }
        Ok(())
    }

    /// Whether [`Self::show`] would change anything.
    pub fn is_new(&self, area: Option<Rect>) -> bool {
        self.format.is_some() && area != self.shown
    }

    pub fn hide(&mut self, conn: &RustConnection) -> Result<()> {
        if self.shown.take().is_some() {
            conn.unmap_window(self.window)?;
        }
        Ok(())
    }

    /// Show a place below the window that is being dragged. `windows` are the
    /// others, from the bottom, and where they are.
    pub fn show(
        &mut self,
        conn: &RustConnection,
        area: Rect,
        accent: Rgb,
        wallpaper: Option<Pixmap>,
        windows: &[(Window, Rect)],
        dragged: Window,
    ) -> Result<()> {
        let Some(format) = self.format else {
            return Ok(());
        };
        self.shown = Some(area);
        let (width, height) = (area.width.max(1), area.height.max(1));
        let pixmap = conn.generate_id()?;
        conn.create_pixmap(24, pixmap, self.root, width as u16, height as u16)?;
        let picture = conn.generate_id()?;
        conn.render_create_picture(picture, pixmap, format, &CreatePictureAux::new())?;
        let whole = [rectangle(0, 0, width, height)];
        let dark = ink(Rgb::new(0x18, 0x18, 0x18), 0xffff);
        conn.render_fill_rectangles(PictOp::SRC, picture, dark, &whole)?;

        let screen = Rect::new(0, 0, i32::from(i16::MAX), i32::from(i16::MAX));
        let layers = wallpaper.map(|wallpaper| (wallpaper, screen));
        for (layer, at) in layers.into_iter().chain(windows.iter().copied()) {
            let source = conn.generate_id()?;
            let aux = CreatePictureAux::new().subwindowmode(SubwindowMode::INCLUDE_INFERIORS);
            // Any of them may be gone, or have another format, and is left out.
            conn.render_create_picture(source, layer, format, &aux)?
                .ignore_error();
            conn.render_composite(
                PictOp::SRC,
                source,
                x11rb::NONE,
                picture,
                0,
                0,
                0,
                0,
                (at.x - area.x) as i16,
                (at.y - area.y) as i16,
                at.width as u16,
                at.height as u16,
            )?
            .ignore_error();
            conn.render_free_picture(source)?.ignore_error();
        }
        conn.render_fill_rectangles(PictOp::OVER, picture, ink(accent, TINT), &whole)?;
        let edges = [
            rectangle(0, 0, width, LINE),
            rectangle(0, height - LINE, width, LINE),
            rectangle(0, 0, LINE, height),
            rectangle(width - LINE, 0, LINE, height),
        ];
        conn.render_fill_rectangles(PictOp::SRC, picture, ink(accent, 0xffff), &edges)?;
        conn.render_free_picture(picture)?;

        // The server draws it from now on, also where the window moves away.
        let aux = ChangeWindowAttributesAux::new().background_pixmap(pixmap);
        conn.change_window_attributes(self.window, &aux)?;
        conn.free_pixmap(pixmap)?;
        let aux = ConfigureWindowAux::new()
            .x(area.x)
            .y(area.y)
            .width(width.cast_unsigned())
            .height(height.cast_unsigned())
            .sibling(dragged)
            .stack_mode(StackMode::BELOW);
        conn.configure_window(self.window, &aux)?;
        round_corners(conn, self.window, (width, height), RADIUS)?;
        conn.map_window(self.window)?;
        conn.clear_area(false, self.window, 0, 0, 0, 0)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_multiplied_by_their_opacity() {
        let white = Rgb::new(255, 255, 255);
        let half = ink(white, 0x8000);
        assert_eq!((half.red, half.alpha), (0x8000, 0x8000));
        let solid = ink(Rgb::new(255, 0, 128), 0xffff);
        assert_eq!((solid.red, solid.green, solid.blue), (0xffff, 0, 0x8080));
    }
}
