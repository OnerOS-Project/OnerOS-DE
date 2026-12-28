//! Line icons on a 24 by 24 grid.

use tiny_skia::{Path, PathBuilder};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Airplane,
    Apps,
    Back,
    Battery,
    Wired,
    VolumeOff,
    VolumeHigh,
    Phone,
    NetworkOff,
    Mouse,
    MicrophoneOff,
    Microphone,
    Headphones,
    BatteryEmpty,
    BatteryCharging,
    Bell,
    Bluetooth,
    Briefcase,
    Calendar,
    Cast,
    Check,
    Clock,
    Close,
    Code,
    Copy,
    Cut,
    Desktop,
    Dock,
    Document,
    Down,
    Download,
    Drive,
    Editor,
    Eye,
    Files,
    Filter,
    Forward,
    Game,
    Home,
    Hotspot,
    Info,
    Keyboard,
    Leaf,
    Left,
    List,
    Lock,
    Log,
    LogOut,
    Look,
    Mail,
    More,
    Music,
    Network,
    Next,
    NewFile,
    NewFolder,
    Office,
    Palette,
    Paste,
    Pause,
    Picture,
    Pin,
    Play,
    Plus,
    Power,
    Previous,
    Quiet,
    Rename,
    Repeat,
    Restart,
    Right,
    Rotate,
    Save,
    Search,
    Settings,
    Shuffle,
    Sleep,
    Sun,
    Switch,
    Table,
    Terminal,
    Text,
    Tool,
    Trash,
    Up,
    User,
    Users,
    Video,
    Volume,
    Warning,
    Web,
    Window,
    Windows,
    Collapse,
    Process,
    Tasks,
    Columns,
    Monitors,
    Monitor,
}

impl Icon {
    /// All icons, for the test.
    #[cfg(test)]
    const ALL: &[Self] = &[
        Self::Airplane,
        Self::Apps,
        Self::Back,
        Self::Battery,
        Self::Wired,
        Self::VolumeOff,
        Self::VolumeHigh,
        Self::Phone,
        Self::NetworkOff,
        Self::Mouse,
        Self::MicrophoneOff,
        Self::Microphone,
        Self::Headphones,
        Self::BatteryEmpty,
        Self::BatteryCharging,
        Self::Bell,
        Self::Bluetooth,
        Self::Briefcase,
        Self::Calendar,
        Self::Cast,
        Self::Check,
        Self::Clock,
        Self::Close,
        Self::Code,
        Self::Copy,
        Self::Cut,
        Self::Desktop,
        Self::Dock,
        Self::Document,
        Self::Down,
        Self::Download,
        Self::Drive,
        Self::Editor,
        Self::Eye,
        Self::Files,
        Self::Filter,
        Self::Forward,
        Self::Game,
        Self::Home,
        Self::Hotspot,
        Self::Info,
        Self::Keyboard,
        Self::Leaf,
        Self::Left,
        Self::List,
        Self::Lock,
        Self::Log,
        Self::LogOut,
        Self::Look,
        Self::Mail,
        Self::More,
        Self::Music,
        Self::Network,
        Self::NewFile,
        Self::NewFolder,
        Self::Office,
        Self::Palette,
        Self::Paste,
        Self::Picture,
        Self::Pin,
        Self::Plus,
        Self::Power,
        Self::Quiet,
        Self::Rename,
        Self::Restart,
        Self::Right,
        Self::Rotate,
        Self::Save,
        Self::Search,
        Self::Settings,
        Self::Sleep,
        Self::Sun,
        Self::Switch,
        Self::Table,
        Self::Terminal,
        Self::Text,
        Self::Tool,
        Self::Trash,
        Self::Up,
        Self::User,
        Self::Users,
        Self::Video,
        Self::Volume,
        Self::Warning,
        Self::Web,
        Self::Window,
        Self::Windows,
        Self::Collapse,
        Self::Process,
        Self::Tasks,
        Self::Columns,
        Self::Monitors,
        Self::Monitor,
        Self::Pause,
        Self::Play,
        Self::Previous,
        Self::Next,
        Self::Shuffle,
        Self::Repeat,
    ];
}

type Circle = (f32, f32, f32);

impl Icon {
    /// Lines in SVG path syntax, limited to M, l, h, v, c and z, and circles as
    /// centre and radius.
    fn data(self) -> (&'static str, &'static [Circle]) {
        match self {
            Self::Copy => ("M8 8h12v12h-12zM16 8v-4h-12v12h4", &[]),
            Self::Cut => (
                "M8 8l12 12M8 16l12 -12",
                &[(6.0, 6.0, 2.6), (6.0, 18.0, 2.6)],
            ),
            Self::Desktop => ("M3 4h18v12h-18zM9 20h6M12 16v4", &[]),
            Self::Document => ("M6 3h8l4 4v14h-12zM14 3v4h4", &[]),
            Self::Download => ("M12 3v12M7 11l5 5l5 -5M4 20h16", &[]),
            Self::Drive => ("M5 5h14l2 8v6h-18v-6zM3 13h18M16 16h2", &[]),
            Self::Filter => ("M3 6h18M7 12h10M10 18h4", &[]),
            Self::Home => ("M4 11l8 -7l8 7v9h-5v-6h-6v6h-5z", &[]),
            Self::List => (
                "M8 6h13M8 12h13M8 18h13M3.5 6h0.1M3.5 12h0.1M3.5 18h0.1",
                &[],
            ),
            Self::Log => ("M5 3h14v18h-14zM9 8h6M9 12h6M9 16h3", &[]),
            Self::More => ("M12 5v0.1M12 12v0.1M12 19v0.1", &[]),
            Self::Paste => ("M8 5h-3v16h14v-16h-3M9 3h6v4h-6zM9 12h6M9 16h6", &[]),
            Self::Rename => ("M10 7h-7v10h7M14 7h7v10h-7M12 4v16", &[]),
            Self::Save => ("M4 4h13l3 3v13h-16zM8 4v5h7v-5M8 20v-7h8v7", &[]),
            Self::Table => ("M4 4h16v16h-16zM4 9.5h16M4 15h16M10 4v16", &[]),
            Self::Text => ("M6 3h8l4 4v14h-12zM14 3v4h4M9 11h6M9 14h6M9 17h4", &[]),
            Self::Trash => ("M4 7h16M9 7v-3h6v3M6 7l1 14h10l1 -14M10 11v6M14 11v6", &[]),
            Self::Eye => (
                "M2 12c3 -4.7 6.3 -7 10 -7c3.7 0 7 2.3 10 7c-3 4.7 -6.3 7 -10 7c-3.7 0 -7 -2.3 -10 -7z",
                &[(12.0, 12.0, 3.0)],
            ),
            Self::User => (
                "M5 20c0 -3.9 3.1 -6 7 -6c3.9 0 7 2.1 7 6",
                &[(12.0, 8.0, 4.0)],
            ),
            Self::Users => (
                "M3 20c0 -3.6 2.7 -5.5 6 -5.5c3.3 0 6 1.9 6 5.5M16 4.5c2 0.4 3.3 1.9 3.3 3.8c0 1.9 -1.3 3.4 -3.3 3.8M17.5 15c2.2 0.8 3.5 2.5 3.5 5",
                &[(9.0, 8.0, 3.8)],
            ),
            Self::Warning => ("M12 7.5v5M12 16v0.2", &[(12.0, 12.0, 9.0)]),
            Self::Plus => ("M12 5v14M5 12h14", &[]),
            Self::Airplane => (
                "M12 3c1 0 1.5 1 1.5 3v3l7 4v2l-7 -2v4l2.5 2v1.5l-4 -1l-4 1v-1.5l2.5 -2v-4l-7 2v-2l7 -4v-3c0 -2 0.5 -3 1.5 -3z",
                &[],
            ),
            Self::Bluetooth => ("M7 7l10 10l-5 4v-18l5 4l-10 10", &[]),
            Self::Cast => (
                "M3 9v-4h18v14h-7M3 13c3.31 0 6 2.69 6 6M3 17c1.1 0 2 0.9 2 2",
                &[],
            ),
            Self::Hotspot => (
                "M8.5 15.5c-1.9 -1.9 -1.9 -5.1 0 -7M15.5 8.5c1.9 1.9 1.9 5.1 0 7M5.5 18.5c-3.6 -3.6 -3.6 -9.4 0 -13M18.5 5.5c3.6 3.6 3.6 9.4 0 13",
                &[(12.0, 12.0, 1.5)],
            ),
            Self::Leaf => (
                "M5 19c-1 -9 5 -14 15 -15c0 10 -5 16 -13 13M5 20c2 -5 5 -8 9 -10",
                &[],
            ),
            Self::Bell => (
                "M6 17v-6c0 -3.31 2.69 -6 6 -6c3.31 0 6 2.69 6 6v6l2 1h-16zM10 21h4",
                &[],
            ),
            Self::Quiet => ("M8 12h8", &[(12.0, 12.0, 9.0)]),
            Self::Rotate => (
                "M9 4l11 11l-5 5l-11 -11zM15 3c3.31 0 6 2.69 6 6M9 21c-3.31 0 -6 -2.69 -6 -6",
                &[],
            ),
            Self::Sun => (
                "M12 3v2M12 19v2M3 12h2M19 12h2M5.6 5.6l1.4 1.4M17 17l1.4 1.4M5.6 18.4l1.4 -1.4M17 7l1.4 -1.4",
                &[(12.0, 12.0, 4.0)],
            ),
            Self::Apps => ("M4 4h6v6h-6zM14 4h6v6h-6zM4 14h6v6h-6zM14 14h6v6h-6z", &[]),
            Self::Briefcase => ("M3 8h18v12h-18zM9 8v-4h6v4M3 13h18", &[]),
            Self::Tool => (
                "M14 7c-0.04 -1.26 0.52 -2.46 1.5 -3.25c0.98 -0.79 2.28 -1.06 3.5 -0.75l-2 3l1 2l3 -1c0.04 1.26 -0.52 2.46 -1.5 3.25c-0.98 0.79 -2.28 1.06 -3.5 0.75l-8 9l-3 -3l9 -9z",
                &[],
            ),
            Self::Left => ("M15 5l-7 7l7 7", &[]),
            Self::Right => ("M9 5l7 7l-7 7", &[]),
            Self::Up => ("M5 15l7 -7l7 7", &[]),
            Self::Down => ("M5 9l7 7l7 -7", &[]),
            Self::Back => ("M20 12h-16M11 5l-7 7l7 7", &[]),
            Self::Forward => ("M4 12h16M13 5l7 7l-7 7", &[]),
            Self::Power => (
                "M12 3v9M7 6c-2.65 2.12 -3.67 5.69 -2.55 8.89c1.13 3.21 4.15 5.35 7.55 5.35c3.4 0 6.42 -2.15 7.55 -5.35c1.13 -3.21 0.1 -6.77 -2.55 -8.89",
                &[],
            ),
            Self::Lock => (
                "M5 11h14v9h-14zM8 11v-3c0 -2.21 1.79 -4 4 -4c2.21 0 4 1.79 4 4v3",
                &[],
            ),
            Self::Sleep => (
                "M19 14.5c-1.28 3.67 -5.01 5.89 -8.85 5.26c-3.84 -0.63 -6.67 -3.93 -6.7 -7.82c-0.04 -3.89 2.73 -7.24 6.55 -7.94c-2.9 2.49 -3.24 6.85 -0.75 9.75c2.49 2.9 6.85 3.24 9.75 0.75z",
                &[],
            ),
            Self::Restart => (
                "M19 12c-0.05 3.34 -2.44 6.18 -5.72 6.78c-3.28 0.61 -6.53 -1.19 -7.77 -4.28c-1.24 -3.1 -0.12 -6.64 2.68 -8.46c2.79 -1.82 6.49 -1.42 8.82 0.96l3 3M20 5v5h-5",
                &[],
            ),
            Self::Switch => ("M4 8h15M15 4l4 4l-4 4M20 16h-15M9 12l-4 4l4 4", &[]),
            Self::Look => (
                "M12 3c-4.97 0 -9 4.03 -9 9c0 4.97 4.03 9 9 9zM12 3c4.97 0 9 4.03 9 9c0 4.97 -4.03 9 -9 9",
                &[],
            ),
            Self::Dock => ("M3 5h18v14h-18zM7 15h10", &[]),
            Self::Collapse => ("M7 4l5 5l5 -5M7 20l5 -5l5 5", &[]),
            Self::Process => ("M9 4v16M15 4v16M4 9h16M4 15h16", &[]),
            Self::Tasks => ("M3 13h4l3 -8l4 14l3 -6h4", &[]),
            Self::Columns => ("M4 5h16v14h-16zM9.3 5v14M14.7 5v14", &[]),
            Self::Monitors => ("M2.5 5h12v9h-12zM8.5 14v3M5.5 17h6M17 9h4.5v8h-7", &[]),
            Self::Monitor => ("M3 5h18v12h-18zM12 17v3M8 20h8", &[]),
            Self::Windows => ("M3 4h11v9h-11zM10 11h11v9h-11z", &[]),
            Self::Keyboard => ("M3 6h18v12h-18zM7 10v0.1M11 10v0.1M15 10v0.1M8 14h8", &[]),
            Self::Info => ("M12 11v5M12 8v0.1", &[(12.0, 12.0, 9.0)]),
            Self::Calendar => ("M4 6h16v14h-16zM4 10h16M8 3v4M16 3v4", &[]),
            Self::Clock => ("M12 7v5l3 3", &[(12.0, 12.0, 9.0)]),
            Self::BatteryCharging => ("M7 8h-4v8h3M14 8h4v8h-4M21 11v2M12 6l-4 6h5l-3 6", &[]),
            Self::BatteryEmpty => ("M3 8h15v8h-15zM21 11v2", &[]),
            Self::Headphones => (
                "M4 15v-3c0 -11 16 -11 16 0v3M4 14h3v6h-3zM17 14h3v6h-3z",
                &[],
            ),
            Self::Microphone => (
                "M9 6c0 -4 6 -4 6 0v5c0 4 -6 4 -6 0zM5 11c0 9 14 9 14 0M12 18v3",
                &[],
            ),
            Self::MicrophoneOff => (
                "M9 6c0 -4 6 -4 6 0v5c0 4 -6 4 -6 0zM5 11c0 9 14 9 14 0M12 18v3M4 4l16 16",
                &[],
            ),
            Self::Mouse => ("M7 9c0 -7 10 -7 10 0v6c0 7 -10 7 -10 0zM12 6v4", &[]),
            Self::NetworkOff => (
                "M3 9c5 -5 13 -5 18 0M6.5 13c3 -3 8 -3 11 0M10 17c1 -1 3 -1 4 0M4 3l16 18",
                &[],
            ),
            Self::Phone => ("M7 3h10v18h-10zM11 18h2", &[]),
            Self::VolumeHigh => (
                "M4 9h4l5 -4v14l-5 -4h-4zM16 9c1.5 2 1.5 4 0 6M18.5 6.5c3 3.5 3 7.5 0 11",
                &[],
            ),
            Self::VolumeOff => ("M4 9h4l5 -4v14l-5 -4h-4zM16.5 9.5l5 5M21.5 9.5l-5 5", &[]),
            Self::Wired => (
                "M9 3h6v5h-6zM4 16h6v5h-6zM14 16h6v5h-6zM12 8v4M7 16v-4h10v4",
                &[],
            ),
            Self::Battery => ("M3 8h15v8h-15zM21 11v2M7 12h5", &[]),
            Self::Check => ("M5 12l5 5l9 -10", &[]),
            Self::Close => ("M6 6l12 12M18 6l-12 12", &[]),
            Self::NewFile => ("M5 3h9l5 5v13h-14zM14 3v5h5M12 11v6M9 14h6", &[]),
            Self::NewFolder => ("M3 6h6l2 2h10v11h-18zM12 10.5v6M9 13.5h6", &[]),
            Self::Palette => (
                "M12 3c-5 0 -9 4 -9 9c0 5 4 9 9 9c1.5 0 2 -1 2 -2c0 -1.5 -1 -2 -1 -3\
                 c0 -1 1 -1.5 2 -1.5h2.5c2 0 3.5 -1.5 3.5 -3.5c0 -4.5 -4 -8 -9 -8z",
                &[
                    (7.5, 11.5, 0.6),
                    (10.5, 7.5, 0.6),
                    (15.0, 7.5, 0.6),
                    (17.5, 11.0, 0.6),
                ],
            ),
            Self::Code => ("M8 7l-5 5l5 5M16 7l5 5l-5 5M14 4l-4 16", &[]),
            Self::Editor => ("M5 3h10l4 4v14h-14zM8 11h8M8 15h8M8 7h4", &[]),
            Self::Files => ("M3 6h6l2 2h10v11h-18z", &[]),
            Self::Game => (
                "M7 8h10c3 0 4 10 2 10c-1.5 0 -2.5 -3 -4 -3h-6c-1.5 0 -2.5 3 -4 3c-2 0 -1 -10 2 -10z\
                 M8 10.5v3M6.5 12h3M16 12h0.1",
                &[],
            ),
            Self::LogOut => ("M10 4h-6v16h6M10 12h10M16 8l4 4l-4 4", &[]),
            Self::Mail => ("M3 5h18v14h-18zM3 6l9 7l9 -7", &[]),
            Self::Music => ("M9 18v-13l10 -2v13", &[(6.5, 18.0, 2.5), (16.5, 16.0, 2.5)]),
            Self::Network => (
                "M3 9c5 -5 13 -5 18 0M6.5 13c3 -3 8 -3 11 0M10 17c1 -1 3 -1 4 0",
                &[],
            ),
            Self::Office => ("M4 4h16v16h-16zM4 9h16M9 9v11M9 14h11", &[]),
            Self::Picture => (
                "M3 5h18v14h-18zM3 16l5 -5l4 4l3 -3l6 5",
                &[(16.0, 9.0, 1.0)],
            ),
            Self::Pause => ("M9 5v14M15 5v14", &[]),
            Self::Play => ("M8 5l11 7l-11 7z", &[]),
            Self::Previous => ("M7 5v14M19 5l-9 7l9 7z", &[]),
            Self::Next => ("M17 5v14M5 5l9 7l-9 7z", &[]),
            Self::Shuffle => (
                "M3 7h4l9 10h5M3 17h4l3 -3.5M13 10l3 -3h5M18.5 4.5l2.5 2.5l-2.5 2.5M18.5 14.5l2.5 2.5l-2.5 2.5",
                &[],
            ),
            Self::Repeat => ("M4 11v-4h15M16 4l3 3l-3 3M20 13v4h-15M8 20l-3 -3l3 -3", &[]),
            Self::Pin => ("M9 4h6l-1 6l4 4h-12l4 -4zM12 14v6", &[]),
            Self::Search => ("M16 16l5 5", &[(11.0, 11.0, 6.0)]),
            Self::Settings => (
                "M4 7h9M17 7h3M4 17h3M11 17h9",
                &[(15.0, 7.0, 2.0), (9.0, 17.0, 2.0)],
            ),
            Self::Terminal => ("M3 5h18v14h-18zM7 9l3 3l-3 3M12 15h5", &[]),
            Self::Video => ("M3 6h12v12h-12zM15 11l6 -4v10l-6 -4z", &[]),
            Self::Volume => ("M4 9h4l5 -4v14l-5 -4h-4zM17 9c1.5 2 1.5 4 0 6", &[]),
            Self::Window => ("M3 5h18v14h-18zM3 9h18", &[]),
            Self::Web => (
                "M3 12h18M12 3c-5 5 -5 13 0 18M12 3c5 5 5 13 0 18",
                &[(12.0, 12.0, 9.0)],
            ),
        }
    }

    pub(crate) fn path(self) -> Option<Path> {
        let (lines, circles) = self.data();
        let mut path = PathBuilder::new();
        for &(x, y, radius) in circles {
            path.push_circle(x, y, radius);
        }
        let (mut x, mut y) = (0.0, 0.0);
        let mut rest = lines;
        while let Some(command) = rest.chars().next() {
            let arguments = &rest[1..];
            let end = arguments
                .find(|c: char| c.is_ascii_alphabetic())
                .unwrap_or(arguments.len());
            let numbers: Vec<f32> = arguments[..end]
                .split_whitespace()
                .map_while(|n| n.parse().ok())
                .collect();
            rest = &arguments[end..];
            match (command, numbers.as_slice()) {
                ('M', &[to_x, to_y]) => {
                    (x, y) = (to_x, to_y);
                    path.move_to(x, y);
                }
                ('l', &[dx, dy]) => {
                    (x, y) = (x + dx, y + dy);
                    path.line_to(x, y);
                }
                ('h', &[dx]) => {
                    x += dx;
                    path.line_to(x, y);
                }
                ('v', &[dy]) => {
                    y += dy;
                    path.line_to(x, y);
                }
                ('c', &[ax, ay, bx, by, dx, dy]) => {
                    path.cubic_to(x + ax, y + ay, x + bx, y + by, x + dx, y + dy);
                    (x, y) = (x + dx, y + dy);
                }
                ('z', []) => path.close(),
                // Icons are part of the program and covered by a test.
                _ => return None,
            }
        }
        path.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_valid() {
        for icon in Icon::ALL {
            let bounds = icon.path().expect("a valid path").bounds();
            assert!(bounds.left() >= 1.0 && bounds.right() <= 23.0, "{icon:?}");
            assert!(bounds.top() >= 1.0 && bounds.bottom() <= 23.0, "{icon:?}");
        }
    }
}
