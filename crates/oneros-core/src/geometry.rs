//! Rectangles, size limits and reserved screen edges.

/// A rectangle in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// First column to the right of the rectangle.
    pub const fn right(self) -> i32 {
        self.x + self.width
    }

    /// First row below the rectangle.
    pub const fn bottom(self) -> i32 {
        self.y + self.height
    }

    pub const fn center(self) -> (i32, i32) {
        (self.x + self.width / 2, self.y + self.height / 2)
    }

    pub const fn contains(self, (x, y): (i32, i32)) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    pub const fn intersects(self, other: Self) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    /// Whether all of it lies within `area`.
    pub fn is_in(self, area: Self) -> bool {
        self.x >= area.x
            && self.y >= area.y
            && self.right() <= area.right()
            && self.bottom() <= area.bottom()
    }

    /// Move, and shrink if needed, so that the result lies within `area`.
    pub fn fit_into(self, area: Self) -> Self {
        let width = self.width.min(area.width);
        let height = self.height.min(area.height);
        Self {
            x: self.x.clamp(area.x, area.right() - width),
            y: self.y.clamp(area.y, area.bottom() - height),
            width,
            height,
        }
    }
}

/// Space between a window's content and the outside of its frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extents {
    pub left: i32,
    pub right: i32,
    pub top: i32,
    pub bottom: i32,
}

impl Extents {
    pub const fn outer(self, content: Rect) -> Rect {
        Rect::new(
            content.x - self.left,
            content.y - self.top,
            content.width + self.left + self.right,
            content.height + self.top + self.bottom,
        )
    }

    /// The content area; never smaller than one pixel.
    pub fn inner(self, frame: Rect) -> Rect {
        Rect::new(
            frame.x + self.left,
            frame.y + self.top,
            (frame.width - self.left - self.right).max(1),
            (frame.height - self.top - self.bottom).max(1),
        )
    }
}

/// What sizes an application accepts for its content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SizeLimits {
    pub min: (i32, i32),
    pub max: (i32, i32),
    /// Sizes grow in steps from here, as in terminals.
    pub base: (i32, i32),
    pub step: (i32, i32),
}

impl Default for SizeLimits {
    fn default() -> Self {
        Self {
            min: (1, 1),
            max: (i32::from(i16::MAX), i32::from(i16::MAX)),
            base: (0, 0),
            step: (1, 1),
        }
    }
}

impl SizeLimits {
    /// The closest acceptable size that is not larger than asked for, unless
    /// the minimum requires it. Values come from applications, so any are safe.
    pub fn constrain(&self, (width, height): (i32, i32)) -> (i32, i32) {
        let axis = |size: i32, min: i32, max: i32, base: i32, step: i32| {
            let min = min.max(1);
            let size = size.clamp(min, max.max(min));
            let (base, step) = (base.max(0), step.max(1));
            let stepped = size - (size - base).max(0) % step;
            if stepped < min { size } else { stepped }
        };
        (
            axis(width, self.min.0, self.max.0, self.base.0, self.step.0),
            axis(height, self.min.1, self.max.1, self.base.1, self.step.1),
        )
    }

    /// Whether the application allows its window to change size at all.
    pub fn resizable(&self) -> bool {
        self.min.0 < self.max.0 || self.min.1 < self.max.1
    }
}

/// Which sides of a window follow the pointer during a resize.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sides {
    pub left: bool,
    pub right: bool,
    pub top: bool,
    pub bottom: bool,
}

impl Sides {
    /// Resize `content` by a pointer movement. The opposite sides stay fixed,
    /// also when the size limits stop the movement.
    pub fn resize(self, content: Rect, (dx, dy): (i32, i32), limits: &SizeLimits) -> Rect {
        let change = |low: bool, high: bool, delta: i32| match (low, high) {
            (true, _) => -delta,
            (_, true) => delta,
            _ => 0,
        };
        let (width, height) = limits.constrain((
            content.width + change(self.left, self.right, dx),
            content.height + change(self.top, self.bottom, dy),
        ));
        let width = if self.left || self.right {
            width
        } else {
            content.width
        };
        let height = if self.top || self.bottom {
            height
        } else {
            content.height
        };
        Rect {
            x: if self.left {
                content.right() - width
            } else {
                content.x
            },
            y: if self.top {
                content.bottom() - height
            } else {
                content.y
            },
            width,
            height,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

/// Space reserved along one edge of the whole screen, for example by a panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strut {
    pub edge: Edge,
    pub size: i32,
    /// First and last pixel along the edge.
    pub start: i32,
    pub end: i32,
}

/// The part of `monitor` that maximized windows may use.
pub fn work_area(monitor: Rect, screen: (i32, i32), struts: &[Strut]) -> Rect {
    let (mut left, mut top) = (monitor.x, monitor.y);
    let (mut right, mut bottom) = (monitor.right(), monitor.bottom());
    for strut in struts.iter().filter(|s| s.size > 0) {
        let length = strut.end.saturating_sub(strut.start).saturating_add(1);
        let (size, start) = (strut.size, strut.start);
        let reserved = match strut.edge {
            Edge::Left => Rect::new(0, start, size, length),
            Edge::Right => Rect::new(screen.0.saturating_sub(size), start, size, length),
            Edge::Top => Rect::new(start, 0, length, size),
            Edge::Bottom => Rect::new(start, screen.1.saturating_sub(size), length, size),
        };
        if !reserved.intersects(monitor) {
            continue;
        }
        match strut.edge {
            Edge::Left => left = left.max(reserved.right()),
            Edge::Right => right = right.min(reserved.x),
            Edge::Top => top = top.max(reserved.bottom()),
            Edge::Bottom => bottom = bottom.min(reserved.y),
        }
    }
    // A broken panel must not make every other window unusable.
    if right - left < monitor.width / 4 || bottom - top < monitor.height / 4 {
        return monitor;
    }
    Rect::new(left, top, right - left, bottom - top)
}

/// Where to put a new window of the given size: centred, but not exactly on
/// top of an existing one.
pub fn place(size: (i32, i32), area: Rect, existing: &[Rect]) -> Rect {
    const STEP: i32 = 32;
    let centered = Rect::new(
        area.x + (area.width - size.0) / 2,
        area.y + (area.height - size.1) / 2,
        size.0,
        size.1,
    )
    .fit_into(area);
    let mut spot = centered;
    for _ in 0..32 {
        let taken = existing
            .iter()
            .any(|r| (r.x - spot.x).abs() < STEP / 2 && (r.y - spot.y).abs() < STEP / 2);
        if !taken {
            return spot;
        }
        spot.x += STEP;
        spot.y += STEP;
        if spot.bottom() > area.bottom() {
            spot.y = area.y;
        }
        if spot.right() > area.right() {
            spot.x = area.x;
        }
    }
    centered
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect::new(0, 0, 1024, 768);

    #[test]
    fn fits_into_an_area() {
        let area = Rect::new(0, 32, 800, 568);
        assert_eq!(
            Rect::new(-50, 0, 300, 200).fit_into(area),
            Rect::new(0, 32, 300, 200)
        );
        assert_eq!(Rect::new(700, 500, 2000, 2000).fit_into(area), area);
    }

    #[test]
    fn extents_round_trip() {
        let extents = Extents {
            left: 4,
            right: 4,
            top: 24,
            bottom: 4,
        };
        let content = Rect::new(10, 30, 200, 100);
        assert_eq!(extents.inner(extents.outer(content)), content);
        assert_eq!(extents.inner(Rect::default()).width, 1);
    }

    #[test]
    fn size_limits_follow_steps_and_bounds() {
        let limits = SizeLimits {
            min: (14, 17),
            max: (200, 200),
            base: (4, 4),
            step: (10, 13),
        };
        assert_eq!(limits.constrain((99, 99)), (94, 95));
        assert_eq!(limits.constrain((0, -5)), (14, 17));
        assert_eq!(limits.constrain((999, 999)), (194, 199));
    }

    #[test]
    fn hostile_size_limits_are_harmless() {
        let limits = SizeLimits {
            min: (500, i32::MIN),
            max: (-1, 0),
            base: (i32::MAX, i32::MIN),
            step: (0, i32::MIN),
        };
        assert_eq!(limits.constrain((100, 100)), (500, 1));
    }

    #[test]
    fn resizing_keeps_the_opposite_side() {
        let start = Rect::new(100, 100, 200, 200);
        let limits = SizeLimits {
            min: (50, 50),
            ..SizeLimits::default()
        };
        let top_left = Sides {
            left: true,
            top: true,
            ..Sides::default()
        };
        assert_eq!(
            top_left.resize(start, (-10, 20), &limits),
            Rect::new(90, 120, 210, 180)
        );
        let limited = top_left.resize(start, (900, 900), &limits);
        assert_eq!((limited.right(), limited.bottom()), (300, 300));
        assert_eq!((limited.width, limited.height), (50, 50));
        let right = Sides {
            right: true,
            ..Sides::default()
        };
        assert_eq!(
            right.resize(start, (15, 99), &limits),
            Rect::new(100, 100, 215, 200)
        );
    }

    fn strut(edge: Edge, size: i32, start: i32, end: i32) -> Strut {
        Strut {
            edge,
            size,
            start,
            end,
        }
    }

    #[test]
    fn panels_reduce_the_work_area() {
        let struts = [
            strut(Edge::Top, 32, 0, 1023),
            strut(Edge::Bottom, 48, 0, 1023),
        ];
        assert_eq!(
            work_area(SCREEN, (1024, 768), &struts),
            Rect::new(0, 32, 1024, 688)
        );
    }

    #[test]
    fn a_panel_affects_only_its_monitor() {
        let second = Rect::new(1024, 0, 800, 600);
        let struts = [strut(Edge::Top, 32, 0, 1023)];
        assert_eq!(work_area(second, (1824, 768), &struts), second);
    }

    #[test]
    fn absurd_struts_are_ignored() {
        for size in [700, i32::MAX] {
            let struts = [strut(Edge::Bottom, size, 0, i32::MAX)];
            assert_eq!(work_area(SCREEN, (1024, 768), &struts), SCREEN);
        }
    }

    #[test]
    fn new_windows_do_not_cover_each_other_exactly() {
        let mut windows = Vec::new();
        for _ in 0..8 {
            let spot = place((400, 300), SCREEN, &windows);
            assert_eq!(spot.fit_into(SCREEN), spot);
            assert!(!windows.contains(&spot));
            windows.push(spot);
        }
        assert_eq!(windows[0].center(), SCREEN.center());
    }
}
