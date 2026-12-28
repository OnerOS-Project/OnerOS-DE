//! Round corners cut with the SHAPE extension, without a compositing manager.
//!
//! The extension only knows whole pixels. The pixels that the curve covers in
//! part therefore stay in the window, which has to mix them with what lies
//! behind, see [`coverage`].

use x11rb::connection::RequestConnection as _;
use x11rb::protocol::shape::{self, ConnectionExt as _, SK, SO};
use x11rb::protocol::xproto::{ClipOrdering, Rectangle, Window};
use x11rb::rust_connection::RustConnection;

use crate::Result;

/// Pixels that the curve covers less than this are cut off.
const LEAST: f32 = 0.08;

/// How much of a pixel lies inside a round corner, from 0.0 to 1.0. Column and
/// row count from the corner.
pub fn coverage(x: i32, y: i32, radius: i32) -> f32 {
    if x >= radius || y >= radius {
        return 1.0;
    }
    if x < 0 || y < 0 {
        return 0.0;
    }
    const STEPS: i32 = 8;
    let away =
        |pixel: i32, step: i32| radius as f32 - (pixel as f32 + (step as f32 + 0.5) / STEPS as f32);
    let inside = (0..STEPS * STEPS).filter(|n| {
        let (dx, dy) = (away(x, n % STEPS), away(y, n / STEPS));
        dx * dx + dy * dy <= (radius * radius) as f32
    });
    inside.count() as f32 / (STEPS * STEPS) as f32
}

/// How many pixels a round corner takes off a row, counted from the edge.
pub fn inset(row: i32, radius: i32) -> i32 {
    (0..radius)
        .find(|x| coverage(*x, row, radius) >= LEAST)
        .unwrap_or(0)
}

/// Let clicks go through a window to what lies below. Does nothing if the server
/// cannot.
pub fn ignore_input(conn: &RustConnection, window: Window) -> Result<()> {
    if conn
        .extension_information(shape::X11_EXTENSION_NAME)?
        .is_some()
    {
        let (set, order) = (SO::SET, ClipOrdering::UNSORTED);
        conn.shape_rectangles(set, SK::INPUT, order, window, 0, 0, &[])?;
    }
    Ok(())
}

/// Cut the corners of a window off, so that what lies below shows there. A
/// radius of 0 gives the whole window back. Does nothing if the server cannot.
pub fn round_corners(
    conn: &RustConnection,
    window: Window,
    (width, height): (i32, i32),
    radius: i32,
) -> Result<()> {
    if conn
        .extension_information(shape::X11_EXTENSION_NAME)?
        .is_none()
    {
        return Ok(());
    }
    let (set, kind) = (SO::SET, SK::BOUNDING);
    if radius <= 0 || width < 2 * radius || height < 2 * radius {
        conn.shape_mask(set, kind, window, 0, 0, x11rb::NONE)?;
        return Ok(());
    }
    let row = |y: i32, inset: i32, height: i32| Rectangle {
        x: inset as i16,
        y: y as i16,
        width: (width - 2 * inset) as u16,
        height: height as u16,
    };
    let mut rows: Vec<_> = (0..radius).map(|y| row(y, inset(y, radius), 1)).collect();
    if height > 2 * radius {
        rows.push(row(radius, 0, height - 2 * radius));
    }
    rows.extend(
        (0..radius)
            .rev()
            .map(|y| row(height - 1 - y, inset(y, radius), 1)),
    );
    conn.shape_rectangles(set, kind, ClipOrdering::YX_BANDED, window, 0, 0, &rows)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_are_round() {
        let insets: Vec<i32> = (0..9).map(|row| inset(row, 8)).collect();
        assert!(insets.is_sorted_by(|a, b| a >= b), "{insets:?}");
        assert!(insets[0] >= 3 && insets[7..] == [0, 0]);
        // The covered area is that of a quarter of a circle.
        let area: f32 = (0..64).map(|n| coverage(n % 8, n / 8, 8)).sum();
        assert!((area - 16.0 * std::f32::consts::PI).abs() < 0.5, "{area}");
        assert_eq!(coverage(3, 1, 8), coverage(1, 3, 8));
    }
}
