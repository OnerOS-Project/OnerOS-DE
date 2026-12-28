//! Halves and quarters of a monitor that windows can fill (decision D-036).

use crate::geometry::Rect;

/// Space around snapped windows.
const GAP: i32 = 8;
/// How close to the edge of the monitor the pointer has to be.
const EDGE: i32 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Free,
    Zone(Zone),
    Maximized,
    Minimized,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

impl Zone {
    pub const ALL: [Self; 6] = [
        Self::Left,
        Self::Right,
        Self::TopLeft,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomRight,
    ];

    /// Counted from one, for properties and messages.
    pub fn number(self) -> u32 {
        self as u32 + 1
    }

    /// The other side of the screen, for halves.
    pub fn opposite(self) -> Option<Self> {
        match self {
            Self::Left => Some(Self::Right),
            Self::Right => Some(Self::Left),
            _ => None,
        }
    }

    pub fn is_left(self) -> bool {
        matches!(self, Self::Left | Self::TopLeft | Self::BottomLeft)
    }

    /// The part of the free space `work` that belongs to this zone.
    pub fn area(self, work: Rect) -> Rect {
        // Half of what the three gaps leave over.
        let half = |length: i32| ((length - 3 * GAP) / 2).max(1);
        let (width, height) = (half(work.width), half(work.height));
        let (left, top) = (work.x + GAP, work.y + GAP);
        let (right, bottom) = (left + width + GAP, top + height + GAP);
        let tall = (work.height - 2 * GAP).max(1);
        match self {
            Self::Left => Rect::new(left, top, width, tall),
            Self::Right => Rect::new(right, top, width, tall),
            Self::TopLeft => Rect::new(left, top, width, height),
            Self::TopRight => Rect::new(right, top, width, height),
            Self::BottomLeft => Rect::new(left, bottom, width, height),
            Self::BottomRight => Rect::new(right, bottom, width, height),
        }
    }
}

impl Place {
    /// Where an arrow key moves a window that is here.
    #[must_use]
    pub fn toward(self, direction: Direction) -> Self {
        use Direction::{Down, Left, Right, Up};
        use Zone::{BottomLeft, BottomRight, TopLeft, TopRight};
        match (self, direction) {
            (Self::Free | Self::Maximized, Left) => Self::Zone(Zone::Left),
            (Self::Free | Self::Maximized, Right) => Self::Zone(Zone::Right),
            (Self::Free, Up) => Self::Maximized,
            (Self::Maximized, Up | Down) => Self::Free,
            (Self::Free, Down) => Self::Minimized,
            (Self::Zone(Zone::Left), Right) | (Self::Zone(Zone::Right), Left) => Self::Free,
            (Self::Zone(Zone::Left), Up) => Self::Zone(TopLeft),
            (Self::Zone(Zone::Left), Down) => Self::Zone(BottomLeft),
            (Self::Zone(Zone::Right), Up) => Self::Zone(TopRight),
            (Self::Zone(Zone::Right), Down) => Self::Zone(BottomRight),
            (Self::Zone(TopLeft | TopRight), Up) => Self::Maximized,
            (Self::Zone(BottomLeft | BottomRight), Down) => Self::Minimized,
            (Self::Zone(TopLeft), Right) => Self::Zone(TopRight),
            (Self::Zone(TopRight), Left) => Self::Zone(TopLeft),
            (Self::Zone(BottomLeft), Right) => Self::Zone(BottomRight),
            (Self::Zone(BottomRight), Left) => Self::Zone(BottomLeft),
            (Self::Zone(TopLeft), Down) | (Self::Zone(BottomLeft), Up) => Self::Zone(Zone::Left),
            (Self::Zone(TopRight), Down) | (Self::Zone(BottomRight), Up) => Self::Zone(Zone::Right),
            _ => self,
        }
    }

    /// Where a window goes that is dropped with the pointer here. `area` is the
    /// monitor and `work` what panels leave free of it.
    pub fn at((x, y): (i32, i32), area: Rect, work: Rect) -> Option<Self> {
        let (left, right) = (x < area.x + EDGE, x >= area.right() - EDGE);
        if left || right {
            let quarter = area.height / 4;
            return Some(Self::Zone(if y < area.y + quarter {
                if left { Zone::TopLeft } else { Zone::TopRight }
            } else if y >= area.bottom() - quarter {
                if left {
                    Zone::BottomLeft
                } else {
                    Zone::BottomRight
                }
            } else if left {
                Zone::Left
            } else {
                Zone::Right
            }));
        }
        // Into the panel, if there is one.
        (y <= work.y.max(area.y + 1)).then_some(Self::Maximized)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect::new(0, 0, 1280, 800);
    const WORK: Rect = Rect::new(0, 40, 1280, 690);

    #[test]
    fn zones_fill_the_free_space_without_overlap() {
        for zone in Zone::ALL {
            let area = zone.area(WORK);
            assert!(area.x >= WORK.x + GAP && area.right() <= WORK.right() - GAP);
            assert!(area.y >= WORK.y + GAP && area.bottom() <= WORK.bottom() - GAP);
        }
        let (left, right) = (Zone::Left.area(WORK), Zone::Right.area(WORK));
        assert_eq!(right.x - left.right(), GAP);
        let (top, bottom) = (Zone::TopLeft.area(WORK), Zone::BottomLeft.area(WORK));
        assert_eq!(bottom.y - top.bottom(), GAP);
        // Too little space is no reason to fail.
        assert!(Zone::Right.area(Rect::new(0, 0, 5, 5)).width > 0);
    }

    #[test]
    fn arrows_lead_back_to_where_they_started() {
        use Direction::{Down, Left, Right, Up};
        let walk = |steps: &[Direction]| steps.iter().fold(Place::Free, |at, d| at.toward(*d));
        assert_eq!(walk(&[Left, Right]), Place::Free);
        assert_eq!(walk(&[Right, Left]), Place::Free);
        assert_eq!(walk(&[Up, Down]), Place::Free);
        assert_eq!(walk(&[Up, Up]), Place::Free);
        assert_eq!(walk(&[Left, Up, Right]), Place::Zone(Zone::TopRight));
        assert_eq!(walk(&[Left, Up, Right, Down]), Place::Zone(Zone::Right));
        assert_eq!(walk(&[Left, Down, Down]), Place::Minimized);
        assert_eq!(walk(&[Left, Left]), Place::Zone(Zone::Left));
    }

    #[test]
    fn the_edges_of_the_monitor_choose_the_place() {
        let at = |x, y| Place::at((x, y), AREA, WORK);
        assert_eq!(at(0, 400), Some(Place::Zone(Zone::Left)));
        assert_eq!(at(1279, 400), Some(Place::Zone(Zone::Right)));
        assert_eq!(at(0, 10), Some(Place::Zone(Zone::TopLeft)));
        assert_eq!(at(1279, 799), Some(Place::Zone(Zone::BottomRight)));
        assert_eq!(at(600, 20), Some(Place::Maximized));
        assert_eq!(at(600, 400), None);
        assert_eq!(at(600, 799), None);
    }
}
