//! What users choose about the look of the shell and the handling of windows
//! (decisions D-019, D-020, D-035 and D-036).
//!
//! ```text
//! # Comments take a whole line.
//! accent = #47b895
//! style = glass
//! glass = 50
//! wallpaper = lake-sunset
//! fit = fill
//! frames = large
//! switcher = workspace
//! snapping = on
//! night-light = off
//! do-not-disturb = off
//! animations = on
//! icons = Papirus-Dark
//! theme-icons = off
//! scale = 100
//! panel-hiding = never
//! dock-hiding = overlap
//! ```

use std::fmt;

use crate::color::{DEFAULT_ACCENT, ON_LIGHT, Rgb};

/// Least contrast of normal text with its background (WCAG AA).
const READABLE: f64 = 4.5;
/// A glass surface stays distinct from the wallpaper.
const LEAST_OPACITY: f64 = 0.4;

/// Tint of glass surfaces.
pub const GLASS_TINT: Rgb = Rgb::new(0x15, 0x17, 0x1c);
/// Secondary text on glass surfaces.
pub const GLASS_MUTED: Rgb = Rgb::new(0xc3, 0xca, 0xd6);
/// Share of white in raised areas on glass, such as fields.
pub const GLASS_RAISED: f64 = 0.07;

/// The least opacity of glass, in percent, that keeps secondary text readable
/// when `brightest` is the brightest colour below it.
pub fn least_glass_opacity(brightest: Rgb) -> u8 {
    (0..100)
        .find(|percent| {
            let surface = GLASS_TINT.over(brightest, f64::from(*percent) / 100.0);
            let raised = Rgb::new(0xff, 0xff, 0xff).over(surface, GLASS_RAISED);
            // A little more than required, because drawing rounds each step.
            GLASS_MUTED.contrast(raised) >= READABLE + 0.1
        })
        .unwrap_or(100)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    #[default]
    Opaque,
    Glass,
}

/// How a wallpaper with other proportions than the screen is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fit {
    /// Covers the screen; the picture is cropped.
    #[default]
    Fill,
    /// Shows the whole picture on one colour.
    Fit,
}

/// What the window manager draws around windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Frames {
    #[default]
    Large,
    /// A lower title bar and a thinner line.
    Small,
    /// The large title bar without the coloured line.
    None,
}

/// When the panel or the dock goes out of the way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hiding {
    /// Windows leave its place free.
    #[default]
    Never,
    /// While a window needs its place.
    Overlap,
    /// Until the pointer comes to its edge of the screen.
    Always,
}

impl Hiding {
    pub const ALL: [Self; 3] = [Self::Never, Self::Overlap, Self::Always];

    fn name(self) -> &'static str {
        match self {
            Self::Never => "never",
            Self::Overlap => "overlap",
            Self::Always => "always",
        }
    }
}

/// What the screensaver shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Saver {
    /// A dim clock that moves.
    #[default]
    Clock,
    Black,
    /// One of the installed programs made for XScreenSaver.
    Programs,
}

impl Saver {
    pub const ALL: [Self; 3] = [Self::Clock, Self::Black, Self::Programs];

    fn name(self) -> &'static str {
        match self {
            Self::Clock => "clock",
            Self::Black => "black",
            Self::Programs => "programs",
        }
    }
}

/// Sizes of the interface in percent that the settings offer.
pub const SCALES: [u16; 5] = [100, 125, 150, 175, 200];

/// No icon theme was chosen.
const AUTOMATIC: &str = "automatic";
/// Minutes.
const NOTICE_TIMES: std::ops::RangeInclusive<u8> = 2..=60;
/// A larger icon would leave its button.
pub const MOST_ZOOM: u8 = 60;
pub const LONGEST_ZOOM: u16 = 1000;
const LONGEST_LOCK: u8 = 240;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Appearance {
    /// As chosen; draw with [`Appearance::accent`].
    chosen_accent: Rgb,
    pub style: Style,
    /// Amount of glass in percent, 0 to 100.
    glass: u8,
    /// Name of a supplied wallpaper, or the absolute path of a PNG file.
    pub wallpaper: String,
    pub fit: Fit,
    pub frames: Frames,
    /// Whether switching goes through the windows of all workspaces.
    pub switch_everywhere: bool,
    /// Whether windows snap to halves and quarters of the screen.
    pub snapping: bool,
    /// Whether icons of the desktop lie in a grid.
    pub desktop_grid: bool,
    /// Warmer colours in the evening.
    pub night_light: bool,
    /// Seconds that a notification stays on the screen.
    notice_time: u8,
    /// Whether reminders and notifications stay silent.
    pub do_not_disturb: bool,
    /// Whether changes may be shown in several steps.
    pub animations: bool,
    /// The chosen icon theme, by the name of its directory. Otherwise the one of
    /// GTK or one that fits.
    pub icons: Option<String>,
    /// Whether icons of the theme come before our own symbols, for programs that
    /// are not ours.
    pub theme_icons: bool,
    /// The same for our own programs, and the folders and files in them.
    pub theme_own_icons: bool,
    /// Size of the interface in percent, 100 to 400.
    scale: u16,
    pub panel_hiding: Hiding,
    pub dock_hiding: Hiding,
    /// Also on the monitors beside the first one.
    pub panel_everywhere: bool,
    pub dock_everywhere: bool,
    /// The dock also shows windows of other workspaces.
    pub dock_all_workspaces: bool,
    /// Icons of the dock grow below the pointer.
    pub dock_zoom: bool,
    /// By how many percent, 0 to [`MOST_ZOOM`].
    dock_zoom_size: u8,
    /// How long that takes, in milliseconds, 0 to [`LONGEST_ZOOM`].
    dock_zoom_time: u16,
    /// Minutes without input until the screen is locked. Zero for never.
    pub lock_after: u8,
    pub lock_on_sleep: bool,
    /// Another desktop environment can be chosen on the lock screen.
    pub lock_desktops: bool,
    /// Minutes without input until the screensaver starts. Zero for never.
    pub saver_after: u8,
    pub saver: Saver,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            chosen_accent: DEFAULT_ACCENT,
            style: Style::Opaque,
            glass: 50,
            wallpaper: "lake-sunset".to_owned(),
            fit: Fit::Fill,
            frames: Frames::Large,
            switch_everywhere: false,
            snapping: true,
            desktop_grid: true,
            night_light: false,
            notice_time: 6,
            do_not_disturb: false,
            animations: true,
            icons: None,
            theme_icons: false,
            theme_own_icons: false,
            scale: 100,
            panel_hiding: Hiding::Never,
            dock_hiding: Hiding::Never,
            panel_everywhere: false,
            dock_everywhere: false,
            dock_all_workspaces: false,
            dock_zoom: true,
            dock_zoom_size: 20,
            dock_zoom_time: 160,
            lock_after: 10,
            lock_on_sleep: true,
            lock_desktops: false,
            saver_after: 5,
            saver: Saver::Clock,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppearanceError {
    line: usize,
    message: String,
}

impl fmt::Display for AppearanceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for AppearanceError {}

impl Appearance {
    /// Settings that are not mentioned keep their default.
    pub fn parse(text: &str) -> Result<Self, AppearanceError> {
        let mut appearance = Self::default();
        for (line, raw) in (1..).zip(text.lines()) {
            let content = raw.trim();
            if content.is_empty() || content.starts_with('#') {
                continue;
            }
            let error = |message: String| AppearanceError { line, message };
            let (key, value) = content
                .split_once('=')
                .map(|(key, value)| (key.trim(), value.trim()))
                .ok_or_else(|| error("expected key = value".to_owned()))?;
            match key {
                "accent" => {
                    appearance.chosen_accent =
                        value.parse().map_err(|e| error(format!("{key}: {e}")))?;
                }
                "style" => {
                    appearance.style = match value {
                        "opaque" => Style::Opaque,
                        "glass" => Style::Glass,
                        _ => return Err(error("style is opaque or glass".to_owned())),
                    };
                }
                "glass" => {
                    appearance.glass = value
                        .parse()
                        .ok()
                        .filter(|percent| *percent <= 100)
                        .ok_or_else(|| error("glass is a number from 0 to 100".to_owned()))?;
                }
                "scale" => {
                    appearance.scale = value
                        .parse()
                        .ok()
                        .filter(|percent| (100..=400).contains(percent))
                        .ok_or_else(|| error("scale is a number from 100 to 400".to_owned()))?;
                }
                "notice-time" => {
                    appearance.notice_time = value
                        .parse()
                        .ok()
                        .filter(|time| NOTICE_TIMES.contains(time))
                        .ok_or_else(|| {
                            let (least, most) = (NOTICE_TIMES.start(), NOTICE_TIMES.end());
                            error(format!("{key} is a number from {least} to {most}"))
                        })?;
                }
                "dock-zoom-size" => {
                    appearance.dock_zoom_size = value
                        .parse()
                        .ok()
                        .filter(|percent| *percent <= MOST_ZOOM)
                        .ok_or_else(|| error(format!("{key} is a number from 0 to {MOST_ZOOM}")))?;
                }
                "dock-zoom-time" => {
                    appearance.dock_zoom_time = value
                        .parse()
                        .ok()
                        .filter(|time| *time <= LONGEST_ZOOM)
                        .ok_or_else(|| {
                            error(format!("{key} is a number from 0 to {LONGEST_ZOOM}"))
                        })?;
                }
                "wallpaper" => {
                    let name = value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-');
                    if value.is_empty() || !(name || value.starts_with('/')) {
                        return Err(error("wallpaper is a name or an absolute path".to_owned()));
                    }
                    appearance.wallpaper = value.to_owned();
                }
                "fit" => {
                    appearance.fit = match value {
                        "fill" => Fit::Fill,
                        "fit" => Fit::Fit,
                        _ => return Err(error("fit is fill or fit".to_owned())),
                    };
                }
                "frames" => {
                    appearance.frames = match value {
                        "large" => Frames::Large,
                        "small" => Frames::Small,
                        "none" => Frames::None,
                        _ => return Err(error("frames is large, small or none".to_owned())),
                    };
                }
                "switcher" => {
                    appearance.switch_everywhere = match value {
                        "workspace" => false,
                        "all" => true,
                        _ => return Err(error("switcher is workspace or all".to_owned())),
                    };
                }
                "lock-after" | "saver-after" => {
                    let minutes = value
                        .parse()
                        .ok()
                        .filter(|minutes| *minutes <= LONGEST_LOCK)
                        .ok_or_else(|| {
                            error(format!("{key} is a number from 0 to {LONGEST_LOCK}"))
                        })?;
                    if key == "lock-after" {
                        appearance.lock_after = minutes;
                    } else {
                        appearance.saver_after = minutes;
                    }
                }
                "saver" => {
                    appearance.saver =
                        Saver::ALL
                            .into_iter()
                            .find(|saver| saver.name() == value)
                            .ok_or_else(|| error("saver is clock, black or programs".to_owned()))?;
                }
                "icons" => {
                    if value.is_empty() || value.starts_with('.') || value.contains('/') {
                        return Err(error(
                            "icons is the name of a theme, or automatic".to_owned(),
                        ));
                    }
                    appearance.icons = (value != AUTOMATIC).then(|| value.to_owned());
                }
                "panel-hiding" | "dock-hiding" => {
                    let hiding = Hiding::ALL
                        .into_iter()
                        .find(|hiding| hiding.name() == value)
                        .ok_or_else(|| error(format!("{key} is never, overlap or always")))?;
                    if key == "panel-hiding" {
                        appearance.panel_hiding = hiding;
                    } else {
                        appearance.dock_hiding = hiding;
                    }
                }
                "dock-all-workspaces"
                | "dock-zoom"
                | "lock-on-sleep"
                | "lock-desktops"
                | "snapping"
                | "night-light"
                | "do-not-disturb"
                | "animations"
                | "theme-icons"
                | "theme-own-icons"
                | "desktop-grid"
                | "panel-everywhere"
                | "dock-everywhere" => {
                    let on = match value {
                        "on" => true,
                        "off" => false,
                        _ => return Err(error(format!("{key} is on or off"))),
                    };
                    match key {
                        "lock-on-sleep" => appearance.lock_on_sleep = on,
                        "lock-desktops" => appearance.lock_desktops = on,
                        "snapping" => appearance.snapping = on,
                        "desktop-grid" => appearance.desktop_grid = on,
                        "night-light" => appearance.night_light = on,
                        "do-not-disturb" => appearance.do_not_disturb = on,
                        "panel-everywhere" => appearance.panel_everywhere = on,
                        "dock-everywhere" => appearance.dock_everywhere = on,
                        "dock-all-workspaces" => appearance.dock_all_workspaces = on,
                        "dock-zoom" => appearance.dock_zoom = on,
                        "theme-icons" => appearance.theme_icons = on,
                        "theme-own-icons" => appearance.theme_own_icons = on,
                        _ => appearance.animations = on,
                    }
                }
                _ => return Err(error(format!("unknown setting '{key}'"))),
            }
        }
        Ok(appearance)
    }

    /// The accent as chosen. Draw with [`Appearance::accent`].
    pub fn chosen_accent(&self) -> Rgb {
        self.chosen_accent
    }

    pub fn choose_accent(&mut self, accent: Rgb) {
        self.chosen_accent = accent;
    }

    /// Size of the interface in percent.
    pub fn percent(&self) -> u16 {
        self.scale
    }

    /// Device pixels for each logical one.
    pub fn scale(&self) -> f32 {
        f32::from(self.scale) / 100.0
    }

    pub fn set_scale(&mut self, percent: u16) {
        self.scale = percent.clamp(100, 400);
    }

    /// Amount of glass in percent.
    pub fn glass(&self) -> u8 {
        self.glass
    }

    pub fn notice_time(&self) -> u8 {
        self.notice_time
    }

    pub fn set_notice_time(&mut self, seconds: u8) {
        self.notice_time = seconds.clamp(*NOTICE_TIMES.start(), *NOTICE_TIMES.end());
    }

    pub fn dock_zoom_size(&self) -> u8 {
        self.dock_zoom_size
    }

    pub fn set_dock_zoom_size(&mut self, percent: u8) {
        self.dock_zoom_size = percent.min(MOST_ZOOM);
    }

    pub fn dock_zoom_time(&self) -> u16 {
        self.dock_zoom_time
    }

    pub fn set_dock_zoom_time(&mut self, time: u16) {
        self.dock_zoom_time = time.min(LONGEST_ZOOM);
    }

    pub fn set_glass(&mut self, percent: u8) {
        self.glass = percent.min(100);
    }

    /// Put these settings into the text of a settings file. Comments and the
    /// order of the lines stay.
    pub fn update(&self, text: &str) -> String {
        let mut settings = vec![
            ("accent", self.chosen_accent.to_string()),
            (
                "style",
                match self.style {
                    Style::Opaque => "opaque",
                    Style::Glass => "glass",
                }
                .to_owned(),
            ),
            ("glass", self.glass.to_string()),
            ("scale", self.scale.to_string()),
            ("notice-time", self.notice_time.to_string()),
            ("dock-zoom-size", self.dock_zoom_size.to_string()),
            ("dock-zoom-time", self.dock_zoom_time.to_string()),
            ("lock-after", self.lock_after.to_string()),
            ("saver-after", self.saver_after.to_string()),
            ("saver", self.saver.name().to_owned()),
            (
                "icons",
                self.icons.as_deref().unwrap_or(AUTOMATIC).to_owned(),
            ),
            ("panel-hiding", self.panel_hiding.name().to_owned()),
            ("dock-hiding", self.dock_hiding.name().to_owned()),
            ("wallpaper", self.wallpaper.clone()),
            (
                "fit",
                match self.fit {
                    Fit::Fill => "fill",
                    Fit::Fit => "fit",
                }
                .to_owned(),
            ),
            (
                "frames",
                match self.frames {
                    Frames::Large => "large",
                    Frames::Small => "small",
                    Frames::None => "none",
                }
                .to_owned(),
            ),
            (
                "switcher",
                if self.switch_everywhere {
                    "all"
                } else {
                    "workspace"
                }
                .to_owned(),
            ),
        ];
        for (name, on) in [
            ("lock-on-sleep", self.lock_on_sleep),
            ("lock-desktops", self.lock_desktops),
            ("snapping", self.snapping),
            ("desktop-grid", self.desktop_grid),
            ("night-light", self.night_light),
            ("do-not-disturb", self.do_not_disturb),
            ("animations", self.animations),
            ("panel-everywhere", self.panel_everywhere),
            ("dock-everywhere", self.dock_everywhere),
            ("dock-all-workspaces", self.dock_all_workspaces),
            ("dock-zoom", self.dock_zoom),
            ("theme-icons", self.theme_icons),
            ("theme-own-icons", self.theme_own_icons),
        ] {
            settings.push((name, if on { "on" } else { "off" }.to_owned()));
        }
        let mut result = String::new();
        for line in text.lines() {
            let key = line.split_once('=').map(|(key, _)| key.trim());
            let known = settings.iter().position(|(name, _)| Some(*name) == key);
            match known {
                Some(index) => {
                    let (name, value) = settings.remove(index);
                    result += &format!("{name} = {value}\n");
                }
                None => result += &format!("{line}\n"),
            }
        }
        for (name, value) in settings {
            result += &format!("{name} = {value}\n");
        }
        result
    }

    /// The accent to draw with: the chosen colour, lightened as far as needed
    /// for dark text on it to be readable.
    pub fn accent(&self) -> Rgb {
        let mut color = self.chosen_accent;
        while color.contrast(ON_LIGHT) < READABLE || color.foreground() != ON_LIGHT {
            // Rounded up, so every step gets closer to white.
            let lighter = |c: u8| c + (255 - c).div_ceil(16);
            color = Rgb::new(lighter(color.r), lighter(color.g), lighter(color.b));
        }
        color
    }

    /// Opacity of shell surfaces, from 0.0 to 1.0. `minimum` is the least that
    /// keeps text readable on the current wallpaper.
    pub fn opacity(&self, minimum: f64) -> f64 {
        match self.style {
            Style::Opaque => 1.0,
            Style::Glass => {
                let minimum = minimum.clamp(LEAST_OPACITY, 1.0);
                1.0 - f64::from(self.glass) / 100.0 * (1.0 - minimum)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_settings_and_keeps_defaults_for_the_rest() {
        assert_eq!(Appearance::parse(""), Ok(Appearance::default()));
        let parsed = Appearance::parse("# look\n\naccent = #60a5fa\nstyle=glass\nglass = 100\n");
        assert_eq!(
            parsed,
            Ok(Appearance {
                chosen_accent: Rgb::new(0x60, 0xa5, 0xfa),
                style: Style::Glass,
                glass: 100,
                ..Appearance::default()
            })
        );
    }

    #[test]
    fn reports_the_line_of_each_mistake() {
        for (text, line) in [
            ("accent = green", 1),
            ("\naccent", 2),
            ("style = clear", 1),
            ("wallpaper = ../x", 1),
            ("wallpaper =", 1),
            ("fit = both", 1),
            ("frames = 2", 1),
            ("switcher = yes", 1),
            ("snapping = 1", 1),
            ("notice-time = 1", 1),
            ("dock-zoom-size = 61", 1),
            ("dock-zoom-time = slow", 1),
            ("lock-after = 241", 1),
            ("lock-after = never", 1),
            ("saver-after = 241", 1),
            ("saver = fish", 1),
            ("dock-hiding = on", 1),
            ("icons = ../x", 1),
            ("lock-on-sleep = 1", 1),
            ("night-light = yes", 1),
            ("glass = 101", 1),
            ("glass = -1", 1),
            ("style = glass\ncolour = red", 2),
        ] {
            assert_eq!(
                Appearance::parse(text).map_err(|e| e.line),
                Err(line),
                "{text:?}"
            );
        }
    }

    #[test]
    fn dark_text_is_readable_on_every_accent() {
        let accent = |text: &str| {
            Appearance::parse(&format!("accent = {text}"))
                .unwrap()
                .accent()
        };
        for offered in [
            "#47b895", "#60a5fa", "#a78bfa", "#f472b6", "#f87171", "#f59e0b",
        ] {
            assert_eq!(accent(offered).to_string(), offered, "needs no change");
        }
        for dark in ["#000000", "#1e3a8a", "#0000ff", "#7f0000", "#777777"] {
            let accent = accent(dark);
            assert_eq!(accent.foreground(), ON_LIGHT, "{dark}");
            assert!(accent.contrast(ON_LIGHT) >= READABLE, "{dark}");
        }
    }

    #[test]
    fn glass_never_goes_below_the_readable_opacity() {
        let opacity = |text: &str, minimum| Appearance::parse(text).unwrap().opacity(minimum);
        let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
        assert!(close(opacity("glass = 100", 0.6), 1.0), "opaque style");
        assert!(close(opacity("style = glass\nglass = 0", 0.6), 1.0));
        assert!(close(opacity("style = glass\nglass = 50", 0.6), 0.8));
        assert!(close(opacity("style = glass\nglass = 100", 0.6), 0.6));
        assert!(close(opacity("style = glass\nglass = 100", 0.0), 0.4));
    }

    #[test]
    fn bright_wallpapers_need_more_opaque_glass() {
        let least = |r, g, b| least_glass_opacity(Rgb::new(r, g, b));
        assert_eq!(least(0, 0, 0), 0);
        assert_eq!(least(0xff, 0xff, 0xff), 80);
        assert!((55..65).contains(&least(187, 127, 112)));
    }

    #[test]
    fn updating_keeps_comments_and_can_be_read_again() {
        let mut look = Appearance::default();
        look.choose_accent(Rgb::new(1, 2, 3));
        look.style = Style::Glass;
        look.set_glass(200);
        look.fit = Fit::Fit;
        look.frames = Frames::Small;
        look.switch_everywhere = true;
        look.snapping = false;
        look.desktop_grid = false;
        look.lock_on_sleep = false;
        look.lock_desktops = true;
        look.saver_after = 30;
        look.saver = Saver::Programs;
        look.night_light = true;
        look.do_not_disturb = true;
        look.animations = false;
        look.icons = Some("Papirus".to_owned());
        look.theme_icons = true;
        look.theme_own_icons = true;
        look.set_scale(150);
        look.panel_hiding = Hiding::Always;
        look.dock_hiding = Hiding::Overlap;
        look.dock_everywhere = true;
        look.dock_all_workspaces = true;
        look.dock_zoom = false;
        look.set_dock_zoom_size(200);
        look.set_notice_time(0);
        look.set_dock_zoom_time(400);
        let text = "# My look\n  glass = 5\n\n# accent = #ffffff\nstyle=opaque\n";
        let updated = look.update(text);
        assert!(
            updated.starts_with("# My look\nglass = 100\n\n# accent = #ffffff\nstyle = glass\n")
        );
        assert_eq!(Appearance::parse(&updated), Ok(look.clone()));
        assert_eq!(look.update(&updated), updated);
        assert_eq!(Appearance::parse(&look.update("")), Ok(look));
    }
}
