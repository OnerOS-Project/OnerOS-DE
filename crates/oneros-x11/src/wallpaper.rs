//! How the wallpaper tells other components what lies below them.
//!
//! Without a compositing manager a surface cannot see through itself. The
//! wallpaper therefore keeps two pictures on the server: the sharp one, in the
//! usual `_XROOTPMAP_ID`, and a small blurred one for glass. The property
//! `_ONEROS_WALLPAPER` on the root window describes the second:
//!
//! | Value | Meaning |
//! |---|---|
//! | 0 | Version, now 1 |
//! | 1 | Colour as `0xRRGGBB` where there is no picture |
//! | 2 | Blurred pixmap, or 0 if the wallpaper is one colour |
//! | 3, 4 | Its width and height |
//! | 5 | Least opacity of glass in percent |
//!
//! The pixmaps vanish with the wallpaper process; readers must expect that.

use oneros_core::color::Rgb;
use oneros_draw::{Backdrop, Pixmap};
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::{Area, Result, download, read32};

const VERSION: u32 = 1;

x11rb::atom_manager! {
    pub WallpaperAtoms: WallpaperAtomsCookie {
        _ONEROS_WALLPAPER,
        _XROOTPMAP_ID,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glass {
    pub pixmap: u32,
    pub width: u16,
    pub height: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wallpaper {
    pub color: Rgb,
    pub picture: Option<u32>,
    pub glass: Option<Glass>,
    /// Percent.
    pub least_opacity: u8,
}

impl Wallpaper {
    pub fn announce(
        &self,
        conn: &RustConnection,
        root: Window,
        atoms: &WallpaperAtoms,
    ) -> Result<()> {
        let color = u32::from_be_bytes([0, self.color.r, self.color.g, self.color.b]);
        let (pixmap, width, height) = self
            .glass
            .map_or((0, 0, 0), |g| (g.pixmap, g.width.into(), g.height.into()));
        let least = self.least_opacity.into();
        match self.picture {
            Some(picture) => conn.change_property32(
                PropMode::REPLACE,
                root,
                atoms._XROOTPMAP_ID,
                AtomEnum::PIXMAP,
                &[picture],
            )?,
            None => conn.delete_property(root, atoms._XROOTPMAP_ID)?,
        };
        // Last, because readers wait for this one.
        conn.change_property32(
            PropMode::REPLACE,
            root,
            atoms._ONEROS_WALLPAPER,
            AtomEnum::CARDINAL,
            &[VERSION, color, pixmap, width, height, least],
        )?;
        Ok(())
    }

    /// `None` if no wallpaper has been announced.
    pub fn read(
        conn: &RustConnection,
        root: Window,
        atoms: &WallpaperAtoms,
    ) -> Result<Option<Self>> {
        let values = read32(conn, root, atoms._ONEROS_WALLPAPER)?;
        let &[VERSION, color, pixmap, width, height, least] = values.as_slice() else {
            return Ok(None);
        };
        let picture = read32(conn, root, atoms._XROOTPMAP_ID)?.first().copied();
        let [_, r, g, b] = color.to_be_bytes();
        let glass = match (pixmap, u16::try_from(width), u16::try_from(height)) {
            (1.., Ok(width @ 1..), Ok(height @ 1..)) => Some(Glass {
                pixmap,
                width,
                height,
            }),
            _ => None,
        };
        Ok(Some(Self {
            color: Rgb::new(r, g, b),
            picture,
            glass,
            least_opacity: least.min(100) as u8,
        }))
    }

    /// The colour alone.
    fn plain(&self, area: Area) -> Option<Pixmap> {
        let mut picture = Pixmap::new(area.width, area.height)?;
        let color = [self.color.r, self.color.g, self.color.b, 255];
        picture.data_mut().as_chunks_mut::<4>().0.fill(color);
        Some(picture)
    }

    /// The blurred wallpaper below `area`. Only a small part of a small picture
    /// has to be fetched for it.
    pub fn blurred(
        &self,
        conn: &RustConnection,
        screen: (u32, u32),
        area: Area,
    ) -> Result<Option<Pixmap>> {
        let picture = match self.glass {
            Some(glass) => {
                let size = (u32::from(glass.width), u32::from(glass.height));
                let part = covering(size, screen, area);
                download(conn, glass.pixmap, part)?
                    .and_then(|small| enlarge(&small, part, size, screen, area))
            }
            None => None,
        };
        Ok(picture.or_else(|| self.plain(area)))
    }

    /// What lies below `area` on a screen of this size.
    pub fn below(
        &self,
        conn: &RustConnection,
        screen: (u32, u32),
        area: Area,
    ) -> Result<Option<Backdrop>> {
        let sharp = match self.picture {
            Some(picture) => download(conn, picture, area)?,
            None => None,
        };
        let blurred = self.blurred(conn, screen, area)?;
        let (Some(sharp), Some(blurred)) = (sharp.or_else(|| self.plain(area)), blurred) else {
            return Ok(None);
        };
        Ok(Some(Backdrop {
            sharp,
            blurred,
            least_opacity: f64::from(self.least_opacity) / 100.0,
        }))
    }
}

/// The part of the small picture needed to show `area` of the screen.
fn covering(small: (u32, u32), screen: (u32, u32), area: Area) -> Area {
    let range = |start: i32, length: u32, small: u32, screen: u32| {
        let ratio = f64::from(small) / f64::from(screen.max(1));
        let first = (f64::from(start) * ratio - 1.0).floor().max(0.0);
        let last = (f64::from(start) + f64::from(length))
            .mul_add(ratio, 1.0)
            .ceil();
        let first = (first as u32).min(small - 1);
        (first as i32, (last as u32).clamp(first + 1, small) - first)
    };
    let (x, width) = range(area.x, area.width, small.0, screen.0);
    let (y, height) = range(area.y, area.height, small.1, screen.1);
    Area {
        x,
        y,
        width,
        height,
    }
}

/// Smoothly enlarge `part` of the small picture to `area` of the screen.
fn enlarge(
    picture: &Pixmap,
    part: Area,
    small: (u32, u32),
    screen: (u32, u32),
    area: Area,
) -> Option<Pixmap> {
    let mut result = Pixmap::new(area.width, area.height)?;
    // For each pixel: the two source pixels and how far between them it lies.
    let steps = |start: i32, length: u32, small: u32, screen: u32, first: i32, count: u32| {
        (0..length)
            .map(|offset| {
                let center = f64::from(start) + f64::from(offset) + 0.5;
                let at = center * f64::from(small) / f64::from(screen) - 0.5 - f64::from(first);
                let at = at.clamp(0.0, f64::from(count - 1));
                let low = at.floor();
                let next = (low as usize + 1).min(count as usize - 1);
                (low as usize, next, ((at - low) * 256.0) as u32)
            })
            .collect::<Vec<_>>()
    };
    let columns = steps(area.x, area.width, small.0, screen.0, part.x, part.width);
    let rows = steps(area.y, area.height, small.1, screen.1, part.y, part.height);
    let source = picture.data().as_chunks::<4>().0;
    let stride = part.width as usize;
    let mut pixels = result.data_mut().as_chunks_mut::<4>().0.iter_mut();
    for &(top, bottom, down) in &rows {
        for (&(left, right, across), pixel) in columns.iter().zip(&mut pixels) {
            for channel in 0..4 {
                let at =
                    |row: usize, column: usize| u32::from(source[row * stride + column][channel]);
                let upper = at(top, left) * (256 - across) + at(top, right) * across;
                let lower = at(bottom, left) * (256 - across) + at(bottom, right) * across;
                pixel[channel] = ((upper * (256 - down) + lower * down + 0x8000) >> 16) as u8;
            }
        }
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (u32, u32) = (400, 200);
    const SMALL: (u32, u32) = (100, 50);

    fn area(x: i32, y: i32, width: u32, height: u32) -> Area {
        Area {
            x,
            y,
            width,
            height,
        }
    }

    /// Gets brighter from left to right.
    fn ramp(part: Area) -> Pixmap {
        let mut picture = Pixmap::new(part.width, part.height).unwrap();
        let pixels = picture.data_mut().as_chunks_mut::<4>().0;
        for (index, pixel) in (0..).zip(pixels) {
            let x = part.x as u32 + index % part.width;
            *pixel = [(x * 2) as u8, 7, 7, 255];
        }
        picture
    }

    #[test]
    fn the_part_stays_inside_the_small_picture() {
        for wanted in [
            area(0, 0, 400, 40),
            area(100, 150, 200, 50),
            area(399, 199, 1, 1),
            area(390, 190, 300, 300),
        ] {
            let part = covering(SMALL, SCREEN, wanted);
            assert!(
                part.x >= 0 && part.x as u32 + part.width <= SMALL.0,
                "{part:?}"
            );
            assert!(
                part.y >= 0 && part.y as u32 + part.height <= SMALL.1,
                "{part:?}"
            );
        }
    }

    #[test]
    fn neighbouring_surfaces_fit_together() {
        let show = |wanted: Area| {
            let part = covering(SMALL, SCREEN, wanted);
            enlarge(&ramp(part), part, SMALL, SCREEN, wanted).unwrap()
        };
        let whole = show(area(0, 0, 400, 1));
        let right = show(area(150, 0, 250, 1));
        assert_eq!(whole.data()[150 * 4..], *right.data());
        let red: Vec<u8> = whole.pixels().iter().map(|p| p.red()).collect();
        assert!(red.is_sorted() && red[0] == 0 && red[399] == 198, "{red:?}");
    }
}
