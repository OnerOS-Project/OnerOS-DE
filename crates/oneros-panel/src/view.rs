//! What the panel looks like. Independent of the display server.

use oneros_draw::{Fonts, Icon, NORMAL, Painter, Pixmap, STRONG};
use oneros_icons::Face;
use oneros_x11::Backdrop;

use oneros_ui::Text;
use oneros_ui::clock::Clock;
use oneros_ui::controls::WARNING;
use oneros_ui::look::{Look, SOFT, TEXT};

const MARGIN: f32 = 8.0;
/// Narrower search fields hold only their icon.
const LEAST_FIELD: f32 = 150.0;
/// Room for the cross at the right end of the search field.
const CROSS: f32 = 30.0;
const WORKSPACE_WIDTH: f32 = 28.0;
const ICON_STEP: f32 = 26.0;
const CLOCK_WIDTH: f32 = 190.0;
const SHORT_CLOCK_WIDTH: f32 = 54.0;
const IDLE_HINT: &str = "Szukaj w OnerOS";
/// Icons of programs at once, on small screens and others.
const MOST_ICONS: (usize, usize) = (3, 8);
/// Screens up to this width get the small panel.
const SMALL: f32 = 800.0;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Workspaces {
    pub count: u32,
    pub current: u32,
    pub occupied: Vec<u32>,
}

/// The search field while the search is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typing {
    pub text: Text,
    /// Shown before the first letter.
    pub hint: &'static str,
}

/// Part of the picture, in device pixels. It always has the full height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub x: u32,
    pub width: u32,
}

/// Part of the tray.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Icon(usize),
    /// The way to the icons from this one on, which have no room.
    More(usize),
}

/// An icon that tells the state of the computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sign {
    pub icon: Icon,
    /// Percent, drawn inside a battery.
    pub level: Option<u8>,
}

/// A battery with less than this wants to be charged.
const LOW: u8 = 15;

pub struct View {
    painter: Painter,
    look: Look,
    scale: f32,
    /// Logical size.
    width: f32,
    height: f32,
    workspaces: Workspaces,
    /// Notifications wait that nobody has looked at.
    unread: bool,
    /// Icons of programs, and whether they want to be looked at.
    tray: Vec<(Face, bool)>,
    signs: Vec<Sign>,
    clock: Clock,
    typing: Option<Typing>,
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
    pub fn new(screen: u32, scale: f32, look: Look) -> Option<Self> {
        let pixels = size(screen, scale);
        Some(Self {
            painter: Painter::new(scale, pixels)?,
            look,
            scale,
            width: pixels.0 as f32 / scale,
            height: pixels.1 as f32 / scale,
            workspaces: Workspaces::default(),
            unread: false,
            tray: Vec::new(),
            signs: Vec::new(),
            clock: Clock::default(),
            typing: None,
        })
    }

    /// Adapt to another screen, look or wallpaper. Returns `None` if the screen
    /// has no usable width.
    pub fn adapt(
        &mut self,
        fonts: &mut Fonts,
        screen: u32,
        look: Look,
        backdrop: Option<&Backdrop>,
    ) -> Option<Span> {
        let pixels = size(screen, self.scale);
        if pixels != self.size() {
            self.painter = Painter::new(self.scale, pixels)?;
            self.width = pixels.0 as f32 / self.scale;
            self.height = pixels.1 as f32 / self.scale;
        }
        self.look = look;
        if let Some(backdrop) = backdrop.filter(|_| look.bar.alpha < 1.0) {
            self.painter.replace(&backdrop.blurred);
        }
        self.painter
            .fill(0.0, 0.0, self.width, self.height, look.bar);
        self.painter.keep_as_base();
        Some(self.draw_all(fonts))
    }

    /// Height in device pixels on a screen of this width.
    pub fn height(screen: u32, scale: f32) -> u32 {
        size(screen, scale).1
    }

    /// Width and height in device pixels.
    pub fn size(&self) -> (u32, u32) {
        let pixmap = self.painter.pixmap();
        (pixmap.width(), pixmap.height())
    }

    pub fn picture(&self) -> &Pixmap {
        self.painter.pixmap()
    }

    pub fn workspaces(&self) -> &Workspaces {
        &self.workspaces
    }

    /// The workspace button at this device pixel.
    pub fn workspace_at(&self, x: i16) -> Option<u32> {
        let index = ((f32::from(x) / self.scale - MARGIN) / WORKSPACE_WIDTH).floor();
        (index >= 0.0 && index < self.workspaces.count as f32).then_some(index as u32)
    }

    /// Whether this device pixel is in the search field.
    pub fn search_at(&self, x: i16) -> bool {
        let (left, width) = self.search();
        (left..left + width).contains(&(f32::from(x) / self.scale))
    }

    /// Whether the search field has room for text.
    pub fn has_search_text(&self) -> bool {
        self.search().1 >= LEAST_FIELD
    }

    /// Whether this device pixel is on the cross that closes the search.
    pub fn cross_at(&self, x: i16) -> bool {
        let (left, width) = self.search();
        let right = left + width;
        let x = f32::from(x) / self.scale;
        self.typing.is_some() && (right - CROSS..right).contains(&x)
    }

    /// Whether this device pixel is on the status icons or the clock.
    pub fn status_at(&self, x: i16) -> bool {
        f32::from(x) / self.scale >= self.status() - ICON_STEP / 4.0
    }

    fn status(&self) -> f32 {
        self.width - self.clock_width() - self.signs.len() as f32 * ICON_STEP
    }

    /// How many icons of programs show, and whether there are more.
    fn tray_count(&self) -> (usize, bool) {
        let most = if self.width <= SMALL {
            MOST_ICONS.0
        } else {
            MOST_ICONS.1
        };
        if self.tray.len() <= most {
            (self.tray.len(), false)
        } else {
            (most - 1, true)
        }
    }

    /// Left edge of the icons of programs.
    fn tray_left(&self) -> f32 {
        let (count, more) = self.tray_count();
        self.status() - (count + usize::from(more)) as f32 * ICON_STEP
    }

    /// What lies at this device pixel, if it belongs to the tray.
    pub fn tray_at(&self, x: i16) -> Option<Spot> {
        let (count, more) = self.tray_count();
        let from = self.tray_left() - ICON_STEP / 4.0;
        let at = ((f32::from(x) / self.scale - from) / ICON_STEP).floor();
        let at = (at >= 0.0).then_some(at as usize)?;
        match at {
            _ if at < count => Some(Spot::Icon(at)),
            _ if at == count && more => Some(Spot::More(count)),
            _ => None,
        }
    }

    pub fn set_signs(&mut self, fonts: &mut Fonts, signs: Vec<Sign>) -> Option<Span> {
        if signs == self.signs {
            return None;
        }
        let moved = signs.len() != self.signs.len();
        self.signs = signs;
        Some(if moved {
            self.draw_all(fonts)
        } else {
            self.draw_signs()
        })
    }

    fn draw_signs(&mut self) -> Span {
        let (status, middle) = (self.status(), self.height / 2.0);
        let width = self.signs.len() as f32 * ICON_STEP;
        self.painter.clear(status, 0.0, width, self.height);
        for (index, sign) in self.signs.iter().enumerate() {
            let x = status + index as f32 * ICON_STEP;
            self.painter.icon(sign.icon, x, middle - 8.0, 16.0, SOFT);
            if let Some(level) = sign.level {
                let color = if level <= LOW { WARNING } else { SOFT };
                // Inside the outline of the battery.
                let wide = (7.0 * f32::from(level.min(100)) / 100.0).max(1.0);
                self.painter.fill(x + 3.5, middle - 1.2, wide, 2.4, color);
            }
        }
        self.span(status, width)
    }

    pub fn set_tray(&mut self, fonts: &mut Fonts, tray: Vec<(Face, bool)>) -> Option<Span> {
        if tray == self.tray {
            return None;
        }
        self.tray = tray;
        // The search field may move.
        Some(self.draw_all(fonts))
    }

    fn draw_tray(&mut self, fonts: &mut Fonts) {
        let (left, middle) = (self.tray_left(), self.height / 2.0);
        let (count, more) = self.tray_count();
        for (at, (face, urgent)) in self.tray.iter().take(count).enumerate() {
            let x = left + at as f32 * ICON_STEP;
            face.draw(&mut self.painter, fonts, (x + 8.0, middle), 12.0, SOFT);
            if *urgent {
                let color = self.look.accent;
                let y = middle - 11.0;
                self.painter.rounded(x + 13.0, y, 6.0, 6.0, 3.0, color);
            }
        }
        if more {
            let x = left + count as f32 * ICON_STEP;
            self.painter
                .icon(Icon::Down, x + 1.0, middle - 7.0, 14.0, SOFT);
        }
    }

    fn search(&self) -> (f32, f32) {
        let workspaces = MARGIN + self.workspaces.count as f32 * WORKSPACE_WIDTH;
        search_field(self.width, workspaces, self.tray_left())
    }

    /// Returns what changed, if anything did.
    /// Show the same as the panel of another monitor. Nothing is drawn yet.
    pub fn follow(&mut self, other: &Self) {
        self.workspaces = other.workspaces.clone();
        self.clock = other.clock.clone();
        self.unread = other.unread;
        self.tray.clone_from(&other.tray);
        self.signs.clone_from(&other.signs);
    }

    pub fn set_workspaces(&mut self, fonts: &mut Fonts, workspaces: Workspaces) -> Option<Span> {
        if workspaces == self.workspaces {
            return None;
        }
        // Another number of workspaces moves the search field.
        let moved = workspaces.count != self.workspaces.count;
        self.workspaces = workspaces;
        Some(if moved {
            self.draw_all(fonts)
        } else {
            self.draw_workspaces(fonts)
        })
    }

    /// Show what is typed, or the field at rest. Returns what changed, if
    /// anything did.
    pub fn set_typing(&mut self, fonts: &mut Fonts, typing: Option<Typing>) -> Option<Span> {
        if typing == self.typing {
            return None;
        }
        self.typing = typing;
        Some(self.draw_search(fonts))
    }

    /// Returns what changed, if anything did.
    pub fn set_clock(&mut self, fonts: &mut Fonts, clock: Clock) -> Option<Span> {
        if clock == self.clock {
            return None;
        }
        self.clock = clock;
        Some(self.draw_clock(fonts))
    }

    fn draw_all(&mut self, fonts: &mut Fonts) -> Span {
        self.painter.clear(0.0, 0.0, self.width, self.height);
        self.draw_search(fonts);
        self.draw_signs();
        self.draw_tray(fonts);
        self.draw_workspaces(fonts);
        self.draw_clock(fonts);
        self.span(0.0, self.width)
    }

    fn draw_search(&mut self, fonts: &mut Fonts) -> Span {
        let (x, field) = self.search();
        let (look, middle) = (self.look, self.height / 2.0);
        let painter = &mut self.painter;
        painter.clear(x, 0.0, field, self.height);
        // Too narrow for even the icon: leave the field out.
        if field >= 36.0 {
            let y = middle - 14.0;
            let (inside, line) = if self.typing.is_some() {
                (look.highlight, look.accent.into())
            } else {
                (look.field, look.line)
            };
            painter.rounded(x, y, field, 28.0, 6.0, inside);
            painter.outline(x, y, field, 28.0, 6.0, line);
            painter.icon(Icon::Search, x + 11.0, middle - 7.0, 14.0, look.muted);
        }
        if field >= LEAST_FIELD {
            let left = x + 33.0;
            let Some(Typing { text, hint }) = &self.typing else {
                painter.text(fonts, IDLE_HINT, left, middle, NORMAL, look.muted);
                return self.span(x, field);
            };
            let room = field - 33.0 - CROSS;
            if text.is_empty() {
                painter.text_within(fonts, hint, left + 4.0, middle, NORMAL, look.muted, room);
            }
            text.draw(painter, fonts, &look, (left, middle), room - 8.0);
            let cross = x + field - CROSS + 8.0;
            painter.icon(Icon::Close, cross, middle - 7.0, 14.0, TEXT);
        }
        self.span(x, field)
    }

    fn clock_width(&self) -> f32 {
        if self.width <= SMALL {
            SHORT_CLOCK_WIDTH
        } else {
            CLOCK_WIDTH
        }
    }

    fn draw_workspaces(&mut self, fonts: &mut Fonts) -> Span {
        let width = self.workspaces.count as f32 * WORKSPACE_WIDTH;
        self.painter.clear(MARGIN, 0.0, width, self.height);
        for index in 0..self.workspaces.count {
            let x = MARGIN + index as f32 * WORKSPACE_WIDTH;
            let center = x + WORKSPACE_WIDTH / 2.0;
            let occupied = self.workspaces.occupied.contains(&index);
            let current = index == self.workspaces.current;
            if current {
                let height = self.height - 8.0;
                self.painter
                    .rounded(x, 4.0, WORKSPACE_WIDTH, height, 6.0, self.look.accent);
            } else if occupied {
                self.painter
                    .fill(center - 2.0, self.height - 9.0, 4.0, 4.0, self.look.muted);
            }
            let (weight, color) = match (current, occupied) {
                (true, _) => (STRONG, self.look.accent.foreground()),
                (_, true) => (NORMAL, SOFT),
                _ => (NORMAL, self.look.muted),
            };
            let label = (index + 1).to_string();
            self.painter
                .centered(fonts, &label, center, self.height / 2.0, weight, color);
        }
        self.span(MARGIN, width)
    }

    pub fn set_unread(&mut self, fonts: &mut Fonts, unread: bool) -> Option<Span> {
        let before = std::mem::replace(&mut self.unread, unread);
        (before != unread).then(|| self.draw_clock(fonts))
    }

    fn draw_clock(&mut self, fonts: &mut Fonts) -> Span {
        let (width, middle) = (self.clock_width(), self.height / 2.0);
        let left = self.width - width;
        self.painter.clear(left, 0.0, width, self.height);
        let x = left + 10.0;
        let used = self
            .painter
            .text(fonts, &self.clock.time, x, middle, STRONG, TEXT);
        if self.unread {
            let color = self.look.accent;
            let (x, y) = (x + used, middle - 11.0);
            self.painter.rounded(x, y, 6.0, 6.0, 3.0, color);
        }
        if self.width > SMALL {
            self.painter.text(
                fonts,
                &self.clock.date,
                x + used + 8.0,
                middle,
                NORMAL,
                self.look.muted,
            );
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
    use oneros_core::appearance::Appearance;
    use oneros_core::color::Rgb;

    const BAR: Rgb = Rgb::new(0x15, 0x17, 0x1c);

    fn view(screen: u32, scale: f32, appearance: &str) -> (View, Fonts) {
        let look = Look::new(&Appearance::parse(appearance).unwrap(), None);
        let mut fonts = Fonts::default();
        let mut view = View::new(screen, scale, look).unwrap();
        view.adapt(&mut fonts, screen, look, None).unwrap();
        let workspaces = Workspaces {
            count: 4,
            current: 0,
            occupied: vec![1],
        };
        view.set_workspaces(&mut fonts, workspaces);
        (view, fonts)
    }

    fn pixel(view: &View, x: u32, y: u32) -> Rgb {
        let pixel = view.picture().pixel(x, y).unwrap();
        assert!(pixel.is_opaque());
        Rgb::new(pixel.red(), pixel.green(), pixel.blue())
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
        let (default, _) = view(1024, 1.0, "");
        assert_eq!(pixel(&default, 12, 20).to_string(), "#47b895");
        assert_eq!(pixel(&default, 40, 20), BAR);
        let (mut blue, mut fonts) = view(1024, 1.0, "accent = #60a5fa");
        assert_eq!(pixel(&blue, 12, 20).to_string(), "#60a5fa");
        let mut next = blue.workspaces().clone();
        next.current = 1;
        assert_eq!(
            blue.set_workspaces(&mut fonts, next),
            Some(Span { x: 8, width: 112 })
        );
        assert_eq!(pixel(&blue, 12, 20), BAR);
        assert_eq!(pixel(&blue, 40, 20).to_string(), "#60a5fa");
    }

    #[test]
    fn icons_of_programs_find_their_place() {
        for (screen, scale) in [(1280, 1.0), (640, 1.0), (2560, 2.0)] {
            let (mut view, mut fonts) = view(screen, scale, "");
            let status = view.status();
            assert_eq!(view.tray_at((status * scale) as i16 - 2), None);
            for count in [1, 3, 8, 20] {
                let tray = vec![(Face::Letter('A'), true); count];
                assert!(view.set_tray(&mut fonts, tray.clone()).is_some());
                assert_eq!(view.set_tray(&mut fonts, tray), None);
                assert_eq!(view.status(), status, "the rest stays");
                let (left, width) = view.search();
                assert!(left + width <= view.tray_left());
                let at = |n: usize| {
                    let x = view.tray_left() + 8.0 + n as f32 * ICON_STEP;
                    view.tray_at((x * scale) as i16)
                };
                assert_eq!(at(0), Some(Spot::Icon(0)));
                let (shown, more) = view.tray_count();
                assert_eq!(more, shown < count);
                assert_eq!(at(shown), more.then_some(Spot::More(shown)));
                assert_eq!(view.tray_at((status * scale) as i16 + 8), None);
            }
        }
    }

    #[test]
    fn the_state_shows_beside_the_clock() {
        let (mut view, mut fonts) = view(1280, 1.0, "");
        let before = view.status();
        let sign = |icon, level| Sign { icon, level };
        let mut signs = vec![sign(Icon::Wired, None), sign(Icon::BatteryEmpty, Some(80))];
        let all = view.set_signs(&mut fonts, signs.clone()).unwrap();
        assert_eq!((all.x, all.width), (0, 1280), "others make room");
        assert_eq!(view.status(), before - 2.0 * ICON_STEP);
        assert_eq!(view.set_signs(&mut fonts, signs.clone()), None);
        signs[1].level = Some(5);
        let part = view.set_signs(&mut fonts, signs).unwrap();
        assert_eq!((part.x, part.width), (view.status() as u32, 52));
        assert!(view.status_at(view.status() as i16 + 3));
    }

    #[test]
    fn unchanged_values_draw_nothing() {
        let (mut view, mut fonts) = view(1024, 1.0, "");
        assert_eq!(
            view.set_workspaces(&mut fonts, view.workspaces().clone()),
            None
        );
        let clock = Clock {
            time: "22:48".to_owned(),
            date: "niedz. 27 grudnia".to_owned(),
        };
        let clock_area = Span { x: 834, width: 190 };
        assert_eq!(view.set_clock(&mut fonts, clock.clone()), Some(clock_area));
        assert_eq!(view.set_clock(&mut fonts, clock), None);
    }

    #[test]
    fn a_partial_update_equals_a_full_one() {
        for scale in [1.0, 1.5, 2.0] {
            let (mut view, mut fonts) = view(1600, scale, "");
            view.set_clock(
                &mut fonts,
                Clock {
                    time: "22:48".to_owned(),
                    date: "niedz. 27 września".to_owned(),
                },
            );
            view.set_workspaces(
                &mut fonts,
                Workspaces {
                    count: 4,
                    current: 2,
                    occupied: vec![0, 2],
                },
            );
            let partial = view.picture().data().to_vec();
            view.draw_all(&mut fonts);
            assert!(partial == view.picture().data(), "scale {scale}");
        }
    }

    #[test]
    fn typing_shows_in_the_search_field() {
        let (mut view, mut fonts) = view(1280, 1.0, "");
        let rest = view.picture().data().to_vec();
        let typing = |text: &str| {
            Some(Typing {
                text: Text::new(text),
                hint: "Szukaj w plikach",
            })
        };
        assert!(view.has_search_text() && !view.cross_at(800));
        let field = Some(Span { x: 463, width: 354 });
        assert_eq!(view.set_typing(&mut fonts, typing("")), field);
        assert_eq!(view.set_typing(&mut fonts, typing("")), None);
        assert_eq!(pixel(&view, 640, 6).to_string(), "#47b895");
        assert!(view.cross_at(800) && !view.cross_at(780) && !view.cross_at(817));
        // A text longer than the field stays inside.
        assert_eq!(
            view.set_typing(&mut fonts, typing(&"żółw ".repeat(20))),
            field
        );
        let clean = view.picture().data().to_vec();
        view.draw_all(&mut fonts);
        assert!(clean == view.picture().data());
        assert_eq!(view.set_typing(&mut fonts, None), field);
        assert!(rest == view.picture().data());
    }

    #[test]
    fn finds_the_workspace_under_the_pointer() {
        let (view, _) = view(2048, 2.0, "");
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
        let (mut view, mut fonts) = view(1024, 1.0, "");
        let look = view.look;
        for width in [1, 100, 320] {
            assert!(view.adapt(&mut fonts, width, look, None).is_some());
        }
        assert!(view.adapt(&mut fonts, 0, look, None).is_none());
    }
}
