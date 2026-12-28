//! Windows with transparent parts, such as menus that draw their own shadow.
//!
//! Without a compositing manager the X server shows transparent pixels as black.
//! The parts of such a window that are mostly transparent are therefore cut off:
//! the shadow is missing, but what lies below stays visible.
//!
//! Popups are redirected while they are created, so that the server draws them
//! only into memory. They appear once their shape is known.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use oneros_x11::round_corners;
use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::protocol::composite::{self, ConnectionExt as _, Redirect};
use x11rb::protocol::damage::{self, ConnectionExt as _, ReportLevel};
use x11rb::protocol::shape::{self, ConnectionExt as _, SK, SO};
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

use crate::Result;
use crate::popups::RADIUS;

/// The only depth with transparency.
const DEPTH: u8 = 32;
/// Pixels below this are cut off. Shadows are weaker, content is stronger.
const VISIBLE: u8 = 128;
/// Time between two looks at a window that keeps changing. It doubles each time.
const PAUSES: (Duration, Duration) = (Duration::from_millis(50), Duration::from_secs(1));
/// How long a mapped popup may stay hidden while it draws nothing visible. It
/// would be black. Software rendering can take over a second for the first one.
const PATIENCE: Duration = Duration::from_secs(3);
/// A more complicated shape costs more than it helps.
const MOST_RECTANGLES: usize = 8192;

struct Cut {
    /// The window whose shape is changed: the frame, if there is one.
    target: Window,
    damage: damage::Damage,
    size: (u16, u16),
    due: Option<Instant>,
    last: Option<Instant>,
    pause: Duration,
    /// A menu or tooltip, which gets round corners if it has none.
    menu: bool,
    /// Kept off the screen until there is something to see.
    hidden: bool,
    /// When to show it anyway.
    reveal: Option<Instant>,
    /// Whether the present shape is ours.
    shaped: bool,
}

/// All transparent windows on the screen.
pub struct Cutouts {
    available: bool,
    can_hide: bool,
    /// Owned by a compositing manager, which needs no help from us.
    compositor: Atom,
    windows: HashMap<Window, Cut>,
}

impl Cutouts {
    pub fn new(conn: &RustConnection, screen: usize) -> Result<Self> {
        let has = |name| -> Result<bool> { Ok(conn.extension_information(name)?.is_some()) };
        let available = has(damage::X11_EXTENSION_NAME)?
            && has(shape::X11_EXTENSION_NAME)?
            && conn.damage_query_version(1, 1)?.reply().is_ok();
        Ok(Self {
            available,
            can_hide: available
                && has(composite::X11_EXTENSION_NAME)?
                && conn.composite_query_version(0, 4)?.reply().is_ok(),
            compositor: conn
                .intern_atom(false, format!("_NET_WM_CM_S{screen}").as_bytes())?
                .reply()?
                .atom,
            windows: HashMap::new(),
        })
    }

    /// A popup was created. If it can have transparent parts, keep it off the
    /// screen until it has drawn itself.
    pub fn popup_created(&mut self, conn: &RustConnection, window: Window) -> Result<()> {
        self.add(conn, window, window)?;
        if let Some(cut) = self.windows.get_mut(&window) {
            cut.due = None;
            if self.can_hide {
                hide(conn, window, cut)?;
            }
        }
        Ok(())
    }

    pub fn popup_mapped(
        &mut self,
        conn: &RustConnection,
        window: Window,
        menu: bool,
    ) -> Result<()> {
        self.add(conn, window, window)?;
        if let Some(cut) = self.windows.get_mut(&window) {
            let now = Instant::now();
            cut.menu = menu;
            (cut.due, cut.last, cut.pause) = (Some(now), None, PAUSES.0);
            cut.reveal = cut.hidden.then(|| now + PATIENCE);
        }
        Ok(())
    }

    /// The popup may be shown again later.
    pub fn popup_unmapped(&mut self, conn: &RustConnection, window: Window) -> Result<()> {
        if let Some(cut) = self.windows.get_mut(&window) {
            (cut.due, cut.reveal) = (None, None);
            if std::mem::take(&mut cut.shaped) {
                clear_shape(conn, cut.target)?;
            }
            if self.can_hide && !cut.hidden {
                hide(conn, window, cut)?;
            }
        }
        Ok(())
    }

    /// Watch a window if it can have transparent parts.
    pub fn add(&mut self, conn: &RustConnection, window: Window, target: Window) -> Result<()> {
        if !self.available || self.windows.contains_key(&window) {
            return Ok(());
        }
        let Ok(geometry) = conn.get_geometry(window)?.reply() else {
            return Ok(());
        };
        if geometry.depth != DEPTH {
            return Ok(());
        }
        if conn.get_selection_owner(self.compositor)?.reply()?.owner != x11rb::NONE {
            return Ok(());
        }
        let damage = conn.generate_id()?;
        conn.damage_create(damage, window, ReportLevel::NON_EMPTY)?;
        let cut = Cut {
            target,
            damage,
            size: (geometry.width, geometry.height),
            due: Some(Instant::now()),
            last: None,
            pause: PAUSES.0,
            menu: false,
            hidden: false,
            reveal: None,
            shaped: false,
        };
        self.windows.insert(window, cut);
        Ok(())
    }

    /// Stop watching. The window may be gone already.
    pub fn remove(&mut self, conn: &RustConnection, window: Window) -> Result<()> {
        if let Some(cut) = self.windows.remove(&window) {
            conn.damage_destroy(cut.damage)?.ignore_error();
            if cut.shaped {
                clear_shape(conn, cut.target)?;
            }
        }
        Ok(())
    }

    /// Something was drawn.
    pub fn changed(&mut self, window: Window) {
        if let Some(cut) = self.windows.get_mut(&window) {
            let now = Instant::now();
            cut.due = Some(cut.last.map_or(now, |last| now.max(last + cut.pause)));
        }
    }

    /// The old shape does not fit the new size.
    pub fn resized(
        &mut self,
        conn: &RustConnection,
        window: Window,
        size: (u16, u16),
    ) -> Result<()> {
        if let Some(cut) = self.windows.get_mut(&window)
            && cut.size != size
        {
            cut.size = size;
            cut.pause = PAUSES.0;
            cut.due = Some(Instant::now());
            if std::mem::take(&mut cut.shaped) {
                clear_shape(conn, cut.target)?;
            }
        }
        Ok(())
    }

    /// When to call [`Self::update`] next.
    pub fn due(&self) -> Option<Instant> {
        self.windows
            .values()
            .flat_map(|cut| [cut.due, cut.reveal])
            .flatten()
            .min()
    }

    pub fn update(&mut self, conn: &RustConnection) -> Result<()> {
        let now = Instant::now();
        for (window, cut) in &mut self.windows {
            if cut.reveal.is_some_and(|at| at <= now) {
                show(conn, *window, cut)?;
            }
            if cut.due.take_if(|due| *due <= now).is_none() {
                continue;
            }
            if cut.last.is_some() {
                cut.pause = (cut.pause * 2).min(PAUSES.1);
            }
            cut.last = Some(now);
            // Applications that shape their window know what they want.
            if !cut.shaped {
                let shape = conn.shape_query_extents(cut.target)?.reply();
                if shape.is_ok_and(|shape| shape.bounding_shaped) {
                    show(conn, *window, cut)?;
                    continue;
                }
            }
            // Before reading, so that later drawing is reported again.
            conn.damage_subtract(cut.damage, x11rb::NONE, x11rb::NONE)?
                .ignore_error();
            let (width, height) = cut.size;
            let image = conn.get_image(
                ImageFormat::Z_PIXMAP,
                *window,
                0,
                0,
                width,
                height,
                u32::MAX,
            )?;
            // Fails while the window is hidden, resized or gone.
            let Ok(image) = image.reply() else { continue };
            let little = conn.setup().image_byte_order == ImageOrder::LSB_FIRST;
            let alpha = if little { 3 } else { 0 };
            let Some(rows) = opaque_parts(&image.data, width.into(), alpha) else {
                continue;
            };
            let is_whole = matches!(rows[..], [r] if (r.width, r.height) == cut.size);
            if cut.menu && is_whole {
                let size = (width.into(), height.into());
                round_corners(conn, cut.target, size, RADIUS)?;
            } else {
                conn.shape_rectangles(
                    SO::SET,
                    SK::BOUNDING,
                    ClipOrdering::YX_BANDED,
                    cut.target,
                    0,
                    0,
                    &rows,
                )?
                .ignore_error();
            }
            cut.shaped = true;
            show(conn, *window, cut)?;
        }
        Ok(())
    }
}

fn clear_shape(conn: &RustConnection, window: Window) -> Result<()> {
    conn.shape_mask(SO::SET, SK::BOUNDING, window, 0, 0, x11rb::NONE)?
        .ignore_error();
    Ok(())
}

fn hide(conn: &RustConnection, window: Window, cut: &mut Cut) -> Result<()> {
    conn.composite_redirect_window(window, Redirect::MANUAL)?
        .ignore_error();
    cut.hidden = true;
    Ok(())
}

fn show(conn: &RustConnection, window: Window, cut: &mut Cut) -> Result<()> {
    cut.reveal = None;
    if std::mem::take(&mut cut.hidden) {
        conn.composite_unredirect_window(window, Redirect::MANUAL)?
            .ignore_error();
    }
    Ok(())
}

/// Rectangles that cover the visible pixels. `None` if nothing is visible,
/// because the application has not drawn yet, or if there are too many.
fn opaque_parts(data: &[u8], width: usize, alpha: usize) -> Option<Vec<Rectangle>> {
    let mut parts: Vec<Rectangle> = Vec::new();
    // Where the parts of the row above begin.
    let mut above = 0;
    for (y, row) in (0i16..).zip(data.chunks_exact((width * 4).max(1))) {
        let start = parts.len();
        let visible = |x: usize| row[x * 4 + alpha] >= VISIBLE;
        let mut x = 0;
        while x < width {
            if !visible(x) {
                x += 1;
                continue;
            }
            let from = x;
            while x < width && visible(x) {
                x += 1;
            }
            parts.push(Rectangle {
                x: from as i16,
                y,
                width: (x - from) as u16,
                height: 1,
            });
        }
        // Extend the row above if this one looks the same.
        let same = parts[above..start].len() == parts.len() - start
            && parts[above..start]
                .iter()
                .zip(&parts[start..])
                .all(|(a, b)| (a.x, a.width, a.y + a.height as i16) == (b.x, b.width, b.y));
        if same {
            parts.truncate(start);
            for part in &mut parts[above..] {
                part.height += 1;
            }
        } else {
            above = start;
        }
        if parts.len() > MOST_RECTANGLES {
            return None;
        }
    }
    (!parts.is_empty()).then_some(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(rows: &[&str]) -> Option<Vec<(i16, i16, u16, u16)>> {
        let pixel = |c| match c {
            '#' => [0, 0, 0, 255],
            '+' => [0, 0, 0, 90],
            _ => [0; 4],
        };
        let data: Vec<u8> = rows
            .iter()
            .flat_map(|r| r.chars())
            .flat_map(pixel)
            .collect();
        let parts = opaque_parts(&data, rows[0].len(), 3)?;
        Some(
            parts
                .iter()
                .map(|r| (r.x, r.y, r.width, r.height))
                .collect(),
        )
    }

    #[test]
    fn shadows_are_cut_off() {
        let menu = ["+####+", "+####+", "+####+", "++++++"];
        assert_eq!(parts(&menu), Some(vec![(1, 0, 4, 3)]));
        let round = [" ## ", "####", "####", " ## "];
        assert_eq!(
            parts(&round),
            Some(vec![(1, 0, 2, 1), (0, 1, 4, 2), (1, 3, 2, 1)])
        );
    }

    #[test]
    fn separate_parts_and_gaps_are_kept() {
        let two = ["#.#", "#.#", "...", "#.#"];
        let expected = vec![(0, 0, 1, 2), (2, 0, 1, 2), (0, 3, 1, 1), (2, 3, 1, 1)];
        assert_eq!(parts(&two), Some(expected));
    }

    #[test]
    fn nothing_visible_means_no_shape() {
        assert_eq!(parts(&["....", "++++"]), None);
    }
}
