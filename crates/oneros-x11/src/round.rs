//! Round corners cut with the SHAPE extension, without a compositing manager.

use x11rb::connection::RequestConnection as _;
use x11rb::protocol::shape::{self, ConnectionExt as _, SK, SO};
use x11rb::protocol::xproto::{ClipOrdering, Rectangle, Window};
use x11rb::rust_connection::RustConnection;

use crate::Result;

/// How many pixels a round corner takes off a row, counted from the edge.
pub fn inset(row: i32, radius: i32) -> i32 {
    if row >= radius {
        return 0;
    }
    let radius = radius as f32;
    let up = radius - row as f32 - 0.5;
    (radius - (radius * radius - up * up).max(0.0).sqrt()).round() as i32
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
        assert!(insets[0] >= 4 && insets[7..] == [0, 0]);
    }
}
