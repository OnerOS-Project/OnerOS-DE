//! Windows with transparent parts, such as menus that draw their own shadow.
//!
//! Without a compositing manager the X server shows transparent pixels as black.
//! The parts of such a window that are mostly transparent are therefore cut off:
//! the shadow is missing, but what lies below stays visible.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::protocol::damage::{self, ConnectionExt as _, ReportLevel};
use x11rb::protocol::shape::{self, ConnectionExt as _, SK, SO};
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

use crate::Result;

/// The only depth with transparency.
const DEPTH: u8 = 32;
/// Pixels below this are cut off. Shadows are weaker, content is stronger.
const VISIBLE: u8 = 128;
/// Time between two looks at a window that keeps changing. It doubles each time.
const PAUSES: (Duration, Duration) = (Duration::from_millis(50), Duration::from_secs(1));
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
}

/// All transparent windows on the screen.
pub struct Cutouts {
    available: bool,
    windows: HashMap<Window, Cut>,
}

impl Cutouts {
    pub fn new(conn: &RustConnection) -> Result<Self> {
        let has = |name| -> Result<bool> { Ok(conn.extension_information(name)?.is_some()) };
        let available = has(damage::X11_EXTENSION_NAME)?
            && has(shape::X11_EXTENSION_NAME)?
            && conn.damage_query_version(1, 1)?.reply().is_ok();
        Ok(Self {
            available,
            windows: HashMap::new(),
        })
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
        // Applications that shape their window know what they want.
        let shape = conn.shape_query_extents(window)?.reply();
        if shape.is_ok_and(|shape| shape.bounding_shaped) {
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
        };
        self.windows.insert(window, cut);
        Ok(())
    }

    /// Stop watching. The window may be gone already.
    pub fn remove(&mut self, conn: &RustConnection, window: Window) -> Result<()> {
        if let Some(cut) = self.windows.remove(&window) {
            conn.damage_destroy(cut.damage)?.ignore_error();
            conn.shape_mask(SO::SET, SK::BOUNDING, cut.target, 0, 0, x11rb::NONE)?
                .ignore_error();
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
            conn.shape_mask(SO::SET, SK::BOUNDING, cut.target, 0, 0, x11rb::NONE)?
                .ignore_error();
        }
        Ok(())
    }

    /// When to call [`Self::update`] next.
    pub fn due(&self) -> Option<Instant> {
        self.windows.values().filter_map(|cut| cut.due).min()
    }

    pub fn update(&mut self, conn: &RustConnection) -> Result<()> {
        let now = Instant::now();
        for (window, cut) in &mut self.windows {
            if cut.due.take_if(|due| *due <= now).is_none() {
                continue;
            }
            if cut.last.is_some() {
                cut.pause = (cut.pause * 2).min(PAUSES.1);
            }
            cut.last = Some(now);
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
        Ok(())
    }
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
