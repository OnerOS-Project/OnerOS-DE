//! What the panel looks like. Independent of the display server.

use oneros_core::appearance::Appearance;
use oneros_core::color::Rgb;
use oneros_draw::{Icons, NORMAL, Painter, STRONG};

const BAR: Rgb = Rgb::new(0x15, 0x17, 0x1c);
const FIELD: Rgb = Rgb::new(0x1c, 0x1e, 0x24);
const LINE: Rgb = Rgb::new(0x3a, 0x3e, 0x49);
const TEXT: Rgb = Rgb::new(0xff, 0xff, 0xff);
const SOFT: Rgb = Rgb::new(0xe0, 0xe0, 0xe0);
const MUTED: Rgb = Rgb::new(0xa3, 0xad, 0xbd);

const MARGIN: f32 = 8.0;
const WORKSPACE_WIDTH: f32 = 28.0;
const ICON_STEP: f32 = 26.0;
const CLOCK_WIDTH: f32 = 190.0;
const SHORT_CLOCK_WIDTH: f32 = 54.0;
/// Screens up to this width get the small panel.
const SMALL: f32 = 800.0;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Workspaces {
    pub count: u32,
    pub current: u32,
    pub occupied: Vec<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    pub time: String,
    pub date: String,
}

/// Part of the picture, in device pixels. It always has the full height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub x: u32,
    pub width: u32,
}

pub struct View {
    painter: Painter,
    icons: Icons,
    accent: Rgb,
    scale: f32,
    /// Logical size.
    width: f32,
    height: f32,
    workspaces: Workspaces,
    clock: Clock,
}

/// Size of the panel in device pixels on a screen of this width.
fn size(screen: u32, scale: f32) -> (u32, u32) {
    let height = if screen as f32 / scale <= SMALL {
        36.0
    } else {
        40.0
    };
    (screen, (height * scale).round() as u32)
}

/// Left edge and width of the search field: centred if there is room, and never
/// over the workspaces or the status icons.
fn search_field(width: f32, workspaces: f32, status: f32) -> (f32, f32) {
    let (left, right) = (workspaces + MARGIN, status - MARGIN);
    let wanted = if width <= SMALL { 260.0 } else { 354.0 };
    let field = f32::min(wanted, right - left).max(0.0);
    let centred = (width - field) / 2.0;
    (centred.min(right - field).max(left).round(), field)
}

impl View {
    /// `None` if the screen has no usable width.
    pub fn new(screen: u32, scale: f32, appearance: &Appearance) -> Option<Self> {
        let pixels = size(screen, scale);
        Some(Self {
            painter: Painter::new(scale, pixels)?,
            icons: Icons::default(),
            accent: appearance.accent(),
            scale,
            width: pixels.0 as f32 / scale,
            height: pixels.1 as f32 / scale,
            workspaces: Workspaces::default(),
            clock: Clock::default(),
        })
    }

    /// Adapt to another screen width. Everything must be drawn again.
    pub fn resize(&mut self, screen: u32) -> Option<()> {
        let pixels = size(screen, self.scale);
        self.painter.resize(pixels)?;
        self.width = pixels.0 as f32 / self.scale;
        self.height = pixels.1 as f32 / self.scale;
        Some(())
    }

    pub fn font(&self) -> &str {
        self.painter.family()
    }

    /// Width and height in device pixels.
    pub fn size(&self) -> (u32, u32) {
        let pixmap = self.painter.pixmap();
        (pixmap.width(), pixmap.height())
    }

    /// The picture as rows of RGBA pixels, all opaque.
    pub fn pixels(&self) -> &[u8] {
        self.painter.pixmap().data()
    }

    pub fn workspaces(&self) -> &Workspaces {
        &self.workspaces
    }

    /// The workspace button at this device pixel.
    pub fn workspace_at(&self, x: i16) -> Option<u32> {
        let index = ((f32::from(x) / self.scale - MARGIN) / WORKSPACE_WIDTH).floor();
        (index >= 0.0 && index < self.workspaces.count as f32).then_some(index as u32)
    }

    /// Returns what changed, if anything did.
    pub fn set_workspaces(&mut self, workspaces: Workspaces) -> Option<Span> {
        if workspaces == self.workspaces {
            return None;
        }
        // Another number of workspaces moves the search field.
        let moved = workspaces.count != self.workspaces.count;
        self.workspaces = workspaces;
        Some(if moved {
            self.draw_all()
        } else {
            self.draw_workspaces()
        })
    }

    /// Returns what changed, if anything did.
    pub fn set_clock(&mut self, clock: Clock) -> Option<Span> {
        if clock == self.clock {
            return None;
        }
        self.clock = clock;
        Some(self.draw_clock())
    }

    pub fn draw_all(&mut self) -> Span {
        self.painter.fill(0.0, 0.0, self.width, self.height, BAR);
        let middle = self.height / 2.0;

        let status = self.width - self.clock_width() - 3.0 * ICON_STEP;
        let workspaces = MARGIN + self.workspaces.count as f32 * WORKSPACE_WIDTH;
        let (x, field) = search_field(self.width, workspaces, status);
        // Too narrow for even the icon: leave the field out.
        if field >= 36.0 {
            self.painter
                .rounded(x, middle - 14.0, field, 28.0, 6.0, LINE);
            self.painter
                .rounded(x + 1.0, middle - 13.0, field - 2.0, 26.0, 5.0, FIELD);
            if let Some(icon) = &self.icons.search {
                self.painter.icon(icon, x + 11.0, middle - 7.0, 14.0, MUTED);
            }
        }
        if field > 150.0 {
            self.painter
                .text("Szukaj w OnerOS", x + 33.0, middle, NORMAL, MUTED);
        }

        let icons = [&self.icons.network, &self.icons.volume, &self.icons.battery];
        for (index, icon) in icons.into_iter().flatten().enumerate() {
            let x = status + index as f32 * ICON_STEP;
            self.painter.icon(icon, x, middle - 8.0, 16.0, SOFT);
        }
        self.draw_workspaces();
        self.draw_clock();
        self.span(0.0, self.width)
    }

    fn clock_width(&self) -> f32 {
        if self.width <= SMALL {
            SHORT_CLOCK_WIDTH
        } else {
            CLOCK_WIDTH
        }
    }

    fn draw_workspaces(&mut self) -> Span {
        let width = self.workspaces.count as f32 * WORKSPACE_WIDTH;
        self.painter.fill(MARGIN, 0.0, width, self.height, BAR);
        for index in 0..self.workspaces.count {
            let x = MARGIN + index as f32 * WORKSPACE_WIDTH;
            let center = x + WORKSPACE_WIDTH / 2.0;
            let occupied = self.workspaces.occupied.contains(&index);
            let current = index == self.workspaces.current;
            if current {
                let height = self.height - 8.0;
                self.painter
                    .rounded(x, 4.0, WORKSPACE_WIDTH, height, 6.0, self.accent);
            } else if occupied {
                self.painter
                    .fill(center - 2.0, self.height - 9.0, 4.0, 4.0, MUTED);
            }
            let (weight, color) = match (current, occupied) {
                (true, _) => (STRONG, self.accent.foreground()),
                (_, true) => (NORMAL, SOFT),
                _ => (NORMAL, MUTED),
            };
            let label = (index + 1).to_string();
            self.painter
                .centered(&label, center, self.height / 2.0, weight, color);
        }
        self.span(MARGIN, width)
    }

    fn draw_clock(&mut self) -> Span {
        let (width, middle) = (self.clock_width(), self.height / 2.0);
        let left = self.width - width;
        self.painter.fill(left, 0.0, width, self.height, BAR);
        let x = left + 10.0;
        let used = self.painter.text(&self.clock.time, x, middle, STRONG, TEXT);
        if self.width > SMALL {
            self.painter
                .text(&self.clock.date, x + used + 8.0, middle, NORMAL, MUTED);
        }
        self.span(left, width)
    }

    fn span(&self, x: f32, width: f32) -> Span {
        let total = self.painter.pixmap().width();
        let left = (x * self.scale).floor() as u32;
        let right = (((x + width) * self.scale).ceil() as u32).min(total);
        Span {
            x: left,
            width: right.saturating_sub(left),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(screen: u32, scale: f32, appearance: &str) -> View {
        let appearance = Appearance::parse(appearance).unwrap();
        let mut view = View::new(screen, scale, &appearance).unwrap();
        view.set_workspaces(Workspaces {
            count: 4,
            current: 0,
            occupied: vec![1],
        });
        view
    }

    fn pixel(view: &View, x: u32, y: u32) -> Rgb {
        let index = 4 * (y * view.size().0 + x) as usize;
        let [r, g, b, a] = view.pixels()[index..index + 4] else {
            panic!("outside the picture");
        };
        assert_eq!(a, 255);
        Rgb::new(r, g, b)
    }

    #[test]
    fn small_screens_get_a_lower_panel() {
        assert_eq!(size(1280, 1.0), (1280, 40));
        assert_eq!(size(800, 1.0), (800, 36));
        assert_eq!(size(1600, 2.0), (1600, 72));
        assert_eq!(size(2560, 2.0), (2560, 80));
    }

    #[test]
    fn the_search_field_never_overlaps() {
        assert_eq!(search_field(1280.0, 120.0, 1012.0), (463.0, 354.0));
        for width in [512.0_f32, 640.0, 800.0, 1024.0] {
            for workspaces in [36.0, 120.0, 260.0] {
                let status = width - 132.0;
                let (x, field) = search_field(width, workspaces, status);
                assert!(x >= workspaces && x + field <= status, "{width}");
            }
        }
    }

    #[test]
    fn the_current_workspace_has_the_chosen_accent() {
        let default = view(1024, 1.0, "");
        assert_eq!(pixel(&default, 12, 20).to_string(), "#47b895");
        assert_eq!(pixel(&default, 40, 20), BAR);
        let mut blue = view(1024, 1.0, "accent = #60a5fa");
        assert_eq!(pixel(&blue, 12, 20).to_string(), "#60a5fa");
        let mut next = blue.workspaces().clone();
        next.current = 1;
        assert_eq!(blue.set_workspaces(next), Some(Span { x: 8, width: 112 }));
        assert_eq!(pixel(&blue, 12, 20), BAR);
        assert_eq!(pixel(&blue, 40, 20).to_string(), "#60a5fa");
    }

    #[test]
    fn unchanged_values_draw_nothing() {
        let mut view = view(1024, 1.0, "");
        assert_eq!(view.set_workspaces(view.workspaces().clone()), None);
        let clock = Clock {
            time: "22:48".to_owned(),
            date: "niedz. 27 grudnia".to_owned(),
        };
        let clock_area = Span { x: 834, width: 190 };
        assert_eq!(view.set_clock(clock.clone()), Some(clock_area));
        assert_eq!(view.set_clock(clock), None);
    }

    #[test]
    fn a_partial_update_equals_a_full_one() {
        for scale in [1.0, 1.5, 2.0] {
            let mut view = view(1600, scale, "");
            view.set_clock(Clock {
                time: "22:48".to_owned(),
                date: "niedz. 27 września".to_owned(),
            });
            view.set_workspaces(Workspaces {
                count: 4,
                current: 2,
                occupied: vec![0, 2],
            });
            let partial = view.pixels().to_vec();
            view.draw_all();
            assert!(partial == view.pixels(), "scale {scale}");
        }
    }

    #[test]
    fn finds_the_workspace_under_the_pointer() {
        let view = view(2048, 2.0, "");
        for (x, expected) in [
            (0, None),
            (-5, None),
            (16, Some(0)),
            (71, Some(0)),
            (72, Some(1)),
            (239, Some(3)),
            (240, None),
        ] {
            assert_eq!(view.workspace_at(x), expected, "{x}");
        }
    }

    #[test]
    fn survives_very_small_screens() {
        let mut view = view(1024, 1.0, "");
        for width in [1, 100, 320] {
            view.resize(width).unwrap();
            view.draw_all();
        }
        assert!(view.resize(0).is_none());
    }
}
