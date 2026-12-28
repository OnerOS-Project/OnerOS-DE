//! Line icons on a 24 by 24 grid.

use tiny_skia::{Path, PathBuilder};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Battery,
    Check,
    Close,
    Code,
    Editor,
    Files,
    Filter,
    Game,
    LogOut,
    Mail,
    Music,
    Network,
    NewFile,
    NewFolder,
    Office,
    Palette,
    Picture,
    Pin,
    Search,
    Settings,
    Terminal,
    Video,
    Volume,
    Web,
    Window,
}

type Circle = (f32, f32, f32);

impl Icon {
    /// Lines in SVG path syntax, limited to M, l, h, v, c and z, and circles as
    /// centre and radius.
    fn data(self) -> (&'static str, &'static [Circle]) {
        match self {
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
            Self::Pin => ("M9 4h6l-1 6l4 4h-12l4 -4zM12 14v6", &[]),
            Self::Filter => ("M4 6h16M7 12h10M10 18h4", &[]),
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
        for icon in [
            Icon::Battery,
            Icon::Check,
            Icon::Close,
            Icon::NewFile,
            Icon::NewFolder,
            Icon::Palette,
            Icon::Code,
            Icon::Editor,
            Icon::Files,
            Icon::Game,
            Icon::LogOut,
            Icon::Mail,
            Icon::Music,
            Icon::Network,
            Icon::Office,
            Icon::Picture,
            Icon::Pin,
            Icon::Filter,
            Icon::Search,
            Icon::Settings,
            Icon::Terminal,
            Icon::Video,
            Icon::Volume,
            Icon::Web,
            Icon::Window,
        ] {
            let bounds = icon.path().expect("a valid path").bounds();
            assert!(bounds.left() >= 1.0 && bounds.right() <= 23.0, "{icon:?}");
            assert!(bounds.top() >= 1.0 && bounds.bottom() <= 23.0, "{icon:?}");
        }
    }
}
