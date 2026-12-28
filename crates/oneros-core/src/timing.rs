//! Timings for sizes that a monitor does not list itself, by the VESA
//! Coordinated Video Timings standard (CVT 1.1).

use crate::displays::Mode;

/// Usual sizes, the largest first.
pub const USUAL: [(u32, u32); 17] = [
    (7680, 4320),
    (5120, 2880),
    (3840, 2160),
    (3440, 1440),
    (2560, 1600),
    (2560, 1440),
    (1920, 1200),
    (1920, 1080),
    (1680, 1050),
    (1600, 900),
    (1440, 900),
    (1366, 768),
    (1280, 1024),
    (1280, 800),
    (1280, 720),
    (1024, 768),
    (800, 600),
];
/// Kilohertz between two clocks.
const CLOCK_STEP: f64 = 250.0;
/// Least time of the vertical blank, in microseconds.
const REDUCED_BLANK: f64 = 460.0;
const LEAST_BLANK: f64 = 550.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    /// Hertz.
    pub clock: u32,
    pub width: u32,
    pub hsync: (u32, u32),
    pub htotal: u32,
    pub height: u32,
    pub vsync: (u32, u32),
    pub vtotal: u32,
    /// Little blanking, for everything but tubes and analogue cables. Tells the
    /// polarity of the sync signals too.
    pub reduced: bool,
}

impl Timing {
    /// `rate` is in whole pictures per second.
    pub fn new((width, height): (u32, u32), rate: u32, reduced: bool) -> Self {
        let vsync = if width * 3 == height * 4 {
            4
        } else if width * 9 == height * 16 {
            5
        } else if width * 10 == height * 16 {
            6
        } else if width * 4 == height * 5 || width * 9 == height * 15 {
            7
        } else {
            10
        };
        let period = 1_000_000.0 / f64::from(rate.max(1));
        let lines = f64::from(height);
        let floor = |clock: f64| (clock / CLOCK_STEP).floor() * CLOCK_STEP;
        let (clock, hsync, htotal, vtotal);
        if reduced {
            let line = (period - REDUCED_BLANK) / lines;
            let blank = (REDUCED_BLANK / line) as u32 + 1;
            vtotal = height + blank.max(3 + vsync + 6);
            htotal = width + 160;
            hsync = (width + 48, width + 80);
            let dots = f64::from(rate) * f64::from(vtotal) * f64::from(htotal);
            clock = floor(dots / 1000.0);
        } else {
            let line = (period - LEAST_BLANK) / (lines + 3.0);
            let back = ((LEAST_BLANK / line) as u32 + 1).max(vsync + 6);
            vtotal = height + back + 3;
            let duty = (30.0 - 0.3 * line).max(20.0);
            let blank = f64::from(width) * duty / (100.0 - duty);
            let blank = (blank / 16.0) as u32 * 16;
            htotal = width + blank;
            let end = width + blank / 2;
            hsync = (end - (0.08 * f64::from(htotal) / 8.0) as u32 * 8, end);
            clock = floor(f64::from(htotal) / line * 1000.0);
        }
        Self {
            clock: (clock * 1000.0) as u32,
            width,
            hsync,
            htotal,
            height,
            vsync: (height + 3, height + 3 + vsync),
            vtotal,
            reduced,
        }
    }

    /// The closest timing for a mode.
    pub fn of(mode: Mode, reduced: bool) -> Self {
        Self::new(mode.size(), (mode.rate + 500) / 1000, reduced)
    }

    pub fn mode(&self) -> Mode {
        let dots = u64::from(self.htotal) * u64::from(self.vtotal);
        let rate = (u64::from(self.clock) * 1000).checked_div(dots);
        Mode {
            width: self.width,
            height: self.height,
            rate: rate.unwrap_or(0) as u32,
        }
    }
}

/// Read a size that somebody typed, such as `1920x1080` or `1920 × 1080 @ 75`.
pub fn parse(text: &str) -> Option<((u32, u32), u32)> {
    let text = text.to_lowercase().replace("hz", "");
    let (size, rate) = match text.split_once('@') {
        Some((size, rate)) => (size, rate.trim().parse().ok()?),
        None => (&text[..], 60),
    };
    let (width, height) = size.split_once(['x', '×', '*'])?;
    let size = (width.trim().parse().ok()?, height.trim().parse().ok()?);
    is_sensible(size, rate).then_some((size, rate))
}

/// Whether a timing can be made for this.
pub fn is_sensible((width, height): (u32, u32), rate: u32) -> bool {
    (320..=16_384).contains(&width)
        && (200..=16_384).contains(&height)
        && (24..=360).contains(&rate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agrees_with_the_tool_cvt() {
        // cvt 1920 1080 60
        let long = Timing::new((1920, 1080), 60, false);
        assert_eq!((long.clock, long.hsync), (173_000_000, (2048, 2248)));
        assert_eq!((long.htotal, long.vsync), (2576, (1083, 1088)));
        assert_eq!((long.vtotal, long.mode().rate), (1120, 59_962));
        // cvt -r 1920 1080 60
        let short = Timing::new((1920, 1080), 60, true);
        assert_eq!((short.clock, short.hsync), (138_500_000, (1968, 2000)));
        assert_eq!((short.htotal, short.vsync), (2080, (1083, 1088)));
        assert_eq!((short.vtotal, short.mode().rate), (1111, 59_933));
        assert_eq!(Timing::of(short.mode(), true), short);
    }

    #[test]
    fn reads_what_people_type() {
        assert_eq!(parse("1920x1080"), Some(((1920, 1080), 60)));
        assert_eq!(parse(" 2560 × 1440 @ 75 Hz "), Some(((2560, 1440), 75)));
        for bad in [
            "",
            "1920",
            "10x10",
            "1920x1080@0",
            "99999x9",
            "ax1",
            "1920x1080@",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}
