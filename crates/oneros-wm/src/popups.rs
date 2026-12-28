//! Round corners for the menus and tooltips of applications.

use std::collections::HashMap;

use oneros_x11::round_corners;
use x11rb::protocol::shape::ConnectionExt as _;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

use crate::Result;
use crate::props::Atoms;

pub const RADIUS: i32 = 6;

/// Popups that were rounded, with their size.
#[derive(Default)]
pub struct Popups(HashMap<Window, (u16, u16)>);

/// Whether a popup is a menu or tooltip.
pub fn is_menu(conn: &RustConnection, atoms: &Atoms, window: Window) -> Result<bool> {
    let wanted = [
        atoms._NET_WM_WINDOW_TYPE_COMBO,
        atoms._NET_WM_WINDOW_TYPE_DROPDOWN_MENU,
        atoms._NET_WM_WINDOW_TYPE_MENU,
        atoms._NET_WM_WINDOW_TYPE_POPUP_MENU,
        atoms._NET_WM_WINDOW_TYPE_TOOLTIP,
    ];
    let kind = atoms._NET_WM_WINDOW_TYPE;
    let kinds = conn.get_property(false, window, kind, AtomEnum::ATOM, 0, 8)?;
    // Fails if the popup is gone again.
    Ok(kinds.reply().is_ok_and(|kinds| {
        kinds
            .value32()
            .is_some_and(|mut kinds| kinds.any(|kind| wanted.contains(&kind)))
    }))
}

impl Popups {
    /// A menu was shown. Those with a shape know what they want, and those that
    /// can be transparent are left to [`crate::cutout`].
    pub fn mapped(&mut self, conn: &RustConnection, window: Window) -> Result<()> {
        if self.0.contains_key(&window) {
            return Ok(());
        }
        let geometry = conn.get_geometry(window)?;
        let shape = conn.shape_query_extents(window)?;
        if let (Ok(geometry), Ok(shape)) = (geometry.reply(), shape.reply())
            && geometry.depth != 32
            && !shape.bounding_shaped
        {
            self.round(conn, window, (geometry.width, geometry.height))?;
        }
        Ok(())
    }

    pub fn resized(
        &mut self,
        conn: &RustConnection,
        window: Window,
        size: (u16, u16),
    ) -> Result<()> {
        if self.0.get(&window).is_some_and(|old| *old != size) {
            self.round(conn, window, size)?;
        }
        Ok(())
    }

    pub fn remove(&mut self, window: Window) {
        self.0.remove(&window);
    }

    fn round(&mut self, conn: &RustConnection, window: Window, size: (u16, u16)) -> Result<()> {
        self.0.insert(window, size);
        round_corners(conn, window, (size.0.into(), size.1.into()), RADIUS)
    }
}
