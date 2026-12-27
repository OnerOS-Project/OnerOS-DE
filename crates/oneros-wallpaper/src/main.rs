//! Shows the wallpaper and offers a blurred copy of it for glass surfaces.
//!
//! Usage: oneros-wallpaper [--appearance FILE] [--directory DIR]
//!
//! Only X11 is supported so far. See `OnerOS-DE-docs/docs/WALLPAPERS.md`.

mod picture;

use std::path::PathBuf;
use std::process::ExitCode;

use oneros_core::appearance::{Appearance, Style, least_glass_opacity};
use oneros_core::color::Rgb;
use oneros_core::settings;
use oneros_draw::Pixmap;
use oneros_x11::{Area, Glass, Result, Wallpaper, WallpaperAtoms, upload};
use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

const USAGE: &str = "usage: oneros-wallpaper [--appearance FILE] [--directory DIR]";
/// The wallpaper of one colour, also shown when a picture cannot be.
const GRAPHITE: Rgb = Rgb::new(0x18, 0x18, 0x18);

struct Screen {
    conn: RustConnection,
    root: Window,
    size: (u32, u32),
    atoms: WallpaperAtoms,
    shown: Vec<u32>,
}

impl Screen {
    /// Copy a picture to the server.
    fn keep(&mut self, picture: &Pixmap) -> Result<u32> {
        let (width, height) = (picture.width(), picture.height());
        let pixmap = self.conn.generate_id()?;
        self.conn
            .create_pixmap(24, pixmap, self.root, width.try_into()?, height.try_into()?)?;
        let gc = self.conn.generate_id()?;
        self.conn.create_gc(gc, pixmap, &CreateGCAux::new())?;
        let area = Area {
            x: 0,
            y: 0,
            width,
            height,
        };
        upload(&self.conn, pixmap, gc, picture, area)?;
        self.conn.free_gc(gc)?;
        self.shown.push(pixmap);
        Ok(pixmap)
    }

    fn show(&mut self, appearance: &Appearance, directory: &std::path::Path) -> Result<()> {
        let old = std::mem::take(&mut self.shown);
        let mut wallpaper = Wallpaper {
            color: GRAPHITE,
            picture: None,
            glass: None,
            least_opacity: least_glass_opacity(GRAPHITE),
        };
        let name = appearance.wallpaper.as_str();
        if name != "graphite" {
            match picture::load(directory, name, appearance.fit, GRAPHITE, self.size) {
                Ok(picture) => {
                    wallpaper.picture = Some(self.keep(&picture)?);
                    // The copy costs memory, so only make it when it is used.
                    if appearance.style == Style::Glass
                        && let Some((small, brightest)) = picture::blurred(&picture)
                    {
                        wallpaper.glass = Some(Glass {
                            pixmap: self.keep(&small)?,
                            width: small.width().try_into()?,
                            height: small.height().try_into()?,
                        });
                        wallpaper.least_opacity = least_glass_opacity(brightest);
                    }
                }
                Err(error) => eprintln!("oneros-wallpaper: {error}; showing one colour"),
            }
        }
        let background = match wallpaper.picture {
            Some(picture) => ChangeWindowAttributesAux::new().background_pixmap(picture),
            None => {
                let color = [0, GRAPHITE.r, GRAPHITE.g, GRAPHITE.b];
                ChangeWindowAttributesAux::new().background_pixel(u32::from_be_bytes(color))
            }
        };
        self.conn.change_window_attributes(self.root, &background)?;
        self.conn.clear_area(false, self.root, 0, 0, 0, 0)?;
        wallpaper.announce(&self.conn, self.root, &self.atoms)?;
        for pixmap in old {
            self.conn.free_pixmap(pixmap)?;
        }
        self.conn.flush()?;
        Ok(())
    }
}

/// Give the memory of the decoded picture back to the system. Without this the
/// allocator would keep it for as long as we sit idle.
fn release_memory() {
    #[cfg(target_env = "gnu")]
    // SAFETY: malloc_trim takes no pointers and may be called at any time.
    unsafe {
        libc::malloc_trim(0);
    }
}

fn run() -> Result<()> {
    let (mut file, mut directory) = (None, PathBuf::from("/usr/share/oneros/wallpapers"));
    let mut arguments = std::env::args_os().skip(1);
    while let Some(name) = arguments.next() {
        let value = PathBuf::from(arguments.next().ok_or(USAGE)?);
        match name.to_str() {
            Some("--appearance") => file = Some(value),
            Some("--directory") => directory = value,
            _ => return Err(USAGE.into()),
        }
    }
    let mut appearance = settings::appearance("oneros-wallpaper", file.as_deref());

    let (conn, screen) = x11rb::connect(None)?;
    let screen = &conn.setup().roots[screen];
    if screen.root_depth != 24 {
        return Err("only 24-bit screens are supported".into());
    }
    let (root, width, height) = (
        screen.root,
        screen.width_in_pixels.into(),
        screen.height_in_pixels.into(),
    );
    let watch = ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY);
    conn.change_window_attributes(root, &watch)?;
    let atoms = WallpaperAtoms::new(&conn)?.reply()?;
    let changed = conn
        .intern_atom(false, b"_ONEROS_APPEARANCE_CHANGED")?
        .reply()?
        .atom;
    let mut screen = Screen {
        conn,
        root,
        size: (width, height),
        atoms,
        shown: Vec::new(),
    };
    screen.show(&appearance, &directory)?;
    release_memory();
    eprintln!("oneros-wallpaper: ready, {}", appearance.wallpaper);
    loop {
        let event = screen.conn.wait_for_event()?;
        match event {
            Event::ConfigureNotify(e) if e.window == screen.root => {
                let size = (e.width.into(), e.height.into());
                if size == screen.size {
                    continue;
                }
                screen.size = size;
            }
            Event::ClientMessage(e) if e.type_ == changed => {
                let new = settings::appearance("oneros-wallpaper", file.as_deref());
                let old = std::mem::replace(&mut appearance, new);
                let relevant = |a: &Appearance| (a.wallpaper.clone(), a.fit, a.style);
                if relevant(&old) == relevant(&appearance) {
                    continue;
                }
            }
            _ => continue,
        }
        screen.show(&appearance, &directory)?;
        release_memory();
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("oneros-wallpaper: {error}");
            ExitCode::FAILURE
        }
    }
}
