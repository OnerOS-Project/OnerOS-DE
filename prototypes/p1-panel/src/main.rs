//! Prototype P1: the top panel of the "OnerOS 2026" layout, drawn without
//! OpenGL by tiny-skia and cosmic-text.
//!
//! Usage: p1-panel [--scale N] [--fonts chosen|all]
//!
//! It answers what this drawing stack costs. See `prototypes/README.md`.

mod draw;

use std::error::Error;
use std::time::{Duration, Instant};

use chrono::{Datelike, Local, Timelike};
use oneros_core::color::{DEFAULT_ACCENT, Rgb};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use x11rb::connection::{Connection, RequestConnection as _};
use x11rb::protocol::Event;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use draw::{FontSource, Icons, NORMAL, Painter, STRONG};

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

const BAR: Rgb = Rgb::new(0x15, 0x17, 0x1c);
const FIELD: Rgb = Rgb::new(0x1c, 0x1e, 0x24);
const LINE: Rgb = Rgb::new(0x3a, 0x3e, 0x49);
const TEXT: Rgb = Rgb::new(0xff, 0xff, 0xff);
const SOFT: Rgb = Rgb::new(0xe0, 0xe0, 0xe0);
const MUTED: Rgb = Rgb::new(0xa3, 0xad, 0xbd);

const WORKSPACE_WIDTH: f32 = 28.0;
const MARGIN: f32 = 8.0;
const CLOCK_WIDTH: f32 = 190.0;

const DAYS: [&str; 7] = ["pon.", "wt.", "śr.", "czw.", "pt.", "sob.", "niedz."];
const MONTHS: [&str; 12] = [
    "stycznia",
    "lutego",
    "marca",
    "kwietnia",
    "maja",
    "czerwca",
    "lipca",
    "sierpnia",
    "września",
    "października",
    "listopada",
    "grudnia",
];

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_CLIENT_LIST,
        _NET_CURRENT_DESKTOP,
        _NET_NUMBER_OF_DESKTOPS,
        _NET_WM_DESKTOP,
        _NET_WM_STRUT_PARTIAL,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DOCK,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Workspaces {
    count: u32,
    current: u32,
    occupied: Vec<u32>,
}

struct Panel {
    conn: RustConnection,
    root: Window,
    window: Window,
    gc: Gcontext,
    atoms: Atoms,
    painter: Painter,
    icons: Icons,
    scale: f32,
    width: f32,
    height: f32,
    workspaces: Workspaces,
    clock: (String, String),
}

fn arguments() -> Result<(f32, FontSource)> {
    let (mut scale, mut fonts) = (1.0, FontSource::Chosen);
    let mut arguments = std::env::args().skip(1);
    while let Some(name) = arguments.next() {
        let value = arguments.next().unwrap_or_default();
        match (name.as_str(), value.as_str()) {
            ("--scale", v) => scale = v.parse::<f32>()?.clamp(1.0, 4.0),
            ("--fonts", "chosen") => fonts = FontSource::Chosen,
            ("--fonts", "all") => fonts = FontSource::All,
            _ => return Err("usage: p1-panel [--scale N] [--fonts chosen|all]".into()),
        }
    }
    Ok((scale, fonts))
}

fn main() -> Result<()> {
    let start = Instant::now();
    let (scale, fonts) = arguments()?;
    let mut panel = Panel::new(scale, fonts)?;
    let fonts_ready = start.elapsed();
    panel.draw_all()?;
    panel.conn.map_window(panel.window)?;
    panel.conn.sync()?;
    eprintln!(
        "p1: ready, font {} ({} faces), set up {} ms, first frame {} ms",
        panel.painter.family,
        panel.painter.faces(),
        fonts_ready.as_millis(),
        (start.elapsed() - fonts_ready).as_millis()
    );
    panel.run()
}

fn clock() -> (String, String) {
    let now = Local::now();
    let day = DAYS[now.weekday().num_days_from_monday() as usize];
    let month = MONTHS[now.month0() as usize];
    (
        format!("{:02}:{:02}", now.hour(), now.minute()),
        format!("{day} {} {month}", now.day()),
    )
}

fn until_next_minute() -> Duration {
    let now = Local::now();
    let passed = u64::from(now.second()) * 1000 + u64::from(now.timestamp_subsec_millis());
    // A little late rather than early, which would cost a second wakeup.
    Duration::from_millis(60_000_u64.saturating_sub(passed) + 5)
}

/// Left edge and width of the search field: centred if there is room, and never
/// over the workspaces or the status icons.
fn search_field(width: f32, workspaces: f32, status: f32) -> (f32, f32) {
    let (left, right) = (workspaces + MARGIN, status - MARGIN);
    let wanted = if width <= 800.0 { 260.0 } else { 354.0 };
    let field = f32::min(wanted, right - left).max(0.0);
    let centred = (width - field) / 2.0;
    (centred.min(right - field).max(left).round(), field)
}

impl Panel {
    fn new(scale: f32, fonts: FontSource) -> Result<Self> {
        let (conn, screen) = x11rb::connect(None)?;
        let screen = &conn.setup().roots[screen];
        if screen.root_depth != 24 {
            return Err("only 24-bit screens are supported".into());
        }
        let (root, pixels) = (screen.root, screen.width_in_pixels);
        let width = f32::from(pixels) / scale;
        let height = if width <= 800.0 { 36.0 } else { 40.0 };
        let tall = (height * scale).round() as u16;
        let atoms = Atoms::new(&conn)?.reply()?;

        let window = conn.generate_id()?;
        let aux = CreateWindowAux::new()
            .event_mask(EventMask::EXPOSURE | EventMask::BUTTON_PRESS)
            // Keeps the content on the server when the window is not resized.
            .bit_gravity(Gravity::NORTH_WEST);
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            window,
            root,
            0,
            0,
            pixels,
            tall,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &aux,
        )?;
        let gc = conn.generate_id()?;
        conn.create_gc(gc, window, &CreateGCAux::new().graphics_exposures(0))?;
        let dock = [atoms._NET_WM_WINDOW_TYPE_DOCK];
        let kind = atoms._NET_WM_WINDOW_TYPE;
        conn.change_property32(PropMode::REPLACE, window, kind, AtomEnum::ATOM, &dock)?;
        let mut strut = [0; 12];
        (strut[2], strut[9]) = (u32::from(tall), u32::from(pixels) - 1);
        conn.change_property32(
            PropMode::REPLACE,
            window,
            atoms._NET_WM_STRUT_PARTIAL,
            AtomEnum::CARDINAL,
            &strut,
        )?;
        let watch = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        conn.change_window_attributes(root, &watch)?;

        let size = (u32::from(pixels), u32::from(tall));
        let painter = Painter::new(fonts, scale, size).ok_or("invalid panel size")?;
        let mut panel = Self {
            conn,
            root,
            window,
            gc,
            atoms,
            painter,
            icons: Icons::new(),
            scale,
            width,
            height,
            workspaces: Workspaces::default(),
            clock: clock(),
        };
        panel.workspaces = panel.read_workspaces()?;
        Ok(panel)
    }

    fn run(mut self) -> Result<()> {
        let mut next = Instant::now() + until_next_minute();
        loop {
            let mut changed = false;
            while let Some(event) = self.conn.poll_for_event()? {
                changed |= self.handle(&event)?;
            }
            if changed {
                let workspaces = self.read_workspaces()?;
                self.show_workspaces(workspaces)?;
            }
            if Instant::now() >= next {
                self.draw_clock()?;
                next = Instant::now() + until_next_minute();
            }
            self.conn.flush()?;
            // Replies read above may have brought events along with them.
            if let Some(event) = self.conn.poll_for_event()? {
                if self.handle(&event)? {
                    let workspaces = self.read_workspaces()?;
                    self.show_workspaces(workspaces)?;
                }
                continue;
            }
            let timeout = Timespec::try_from(next.saturating_duration_since(Instant::now()))?;
            let mut fds = [PollFd::new(self.conn.stream(), PollFlags::IN)];
            match poll(&mut fds, Some(&timeout)) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// Returns whether the workspaces may have changed.
    fn handle(&mut self, event: &Event) -> Result<bool> {
        match event {
            Event::Expose(e) => {
                let area = (e.x.into(), e.y.into(), e.width.into(), e.height.into());
                self.upload(area)?;
            }
            Event::ButtonPress(e) => {
                let index = (f32::from(e.event_x) / self.scale - MARGIN) / WORKSPACE_WIDTH;
                let index = index.floor();
                if index < 0.0 || index >= self.workspaces.count as f32 {
                    return Ok(false);
                }
                let last = self.workspaces.count - 1;
                let target = match e.detail {
                    1 => index as u32,
                    4 => self.workspaces.current.saturating_sub(1),
                    5 => (self.workspaces.current + 1).min(last),
                    _ => return Ok(false),
                };
                let data = [target, e.time, 0, 0, 0];
                let property = self.atoms._NET_CURRENT_DESKTOP;
                let message = ClientMessageEvent::new(32, self.root, property, data);
                let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
                self.conn.send_event(false, self.root, mask, message)?;
            }
            Event::PropertyNotify(e) => {
                return Ok([
                    self.atoms._NET_CLIENT_LIST,
                    self.atoms._NET_CURRENT_DESKTOP,
                    self.atoms._NET_NUMBER_OF_DESKTOPS,
                    self.atoms._NET_WM_DESKTOP,
                ]
                .contains(&e.atom));
            }
            _ => {}
        }
        Ok(false)
    }

    fn read(&self, window: Window, property: Atom) -> Result<Vec<u32>> {
        let request = self
            .conn
            .get_property(false, window, property, AtomEnum::ANY, 0, 1024)?;
        // Windows may vanish at any time.
        let reply = request.reply().ok();
        Ok(reply
            .and_then(|r| r.value32().map(Iterator::collect))
            .unwrap_or_default())
    }

    fn read_workspaces(&self) -> Result<Workspaces> {
        let first = |v: Vec<u32>| v.first().copied();
        let mut occupied = Vec::new();
        for client in self.read(self.root, self.atoms._NET_CLIENT_LIST)? {
            let watch = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
            self.conn
                .change_window_attributes(client, &watch)?
                .ignore_error();
            occupied.extend(first(self.read(client, self.atoms._NET_WM_DESKTOP)?));
        }
        occupied.sort_unstable();
        occupied.dedup();
        let count = first(self.read(self.root, self.atoms._NET_NUMBER_OF_DESKTOPS)?);
        let current = first(self.read(self.root, self.atoms._NET_CURRENT_DESKTOP)?);
        Ok(Workspaces {
            count: count.unwrap_or(1).clamp(1, 9),
            current: current.unwrap_or(0),
            occupied,
        })
    }

    fn show_workspaces(&mut self, workspaces: Workspaces) -> Result<()> {
        if workspaces == self.workspaces {
            return Ok(());
        }
        // Another number of workspaces moves the search field.
        let moved = workspaces.count != self.workspaces.count;
        self.workspaces = workspaces;
        if moved {
            self.draw_all()
        } else {
            self.draw_workspaces()
        }
    }

    fn draw_all(&mut self) -> Result<()> {
        self.painter.fill(0.0, 0.0, self.width, self.height, BAR);
        let middle = self.height / 2.0;

        let status = self.width - self.clock_width() - 3.0 * 26.0;
        let workspaces = MARGIN + self.workspaces.count as f32 * WORKSPACE_WIDTH;
        let (x, field) = search_field(self.width, workspaces, status);
        self.painter
            .rounded(x, middle - 14.0, field.max(28.0), 28.0, 6.0, LINE);
        self.painter.rounded(
            x + 1.0,
            middle - 13.0,
            field.max(28.0) - 2.0,
            26.0,
            5.0,
            FIELD,
        );
        if let Some(icon) = &self.icons.search {
            self.painter.icon(icon, x + 11.0, middle - 7.0, 14.0, MUTED);
        }
        if field > 150.0 {
            self.painter
                .text("Szukaj w OnerOS", x + 33.0, middle, NORMAL, MUTED);
        }

        let icons = [&self.icons.network, &self.icons.volume, &self.icons.battery];
        let mut x = status;
        for icon in icons.into_iter().flatten() {
            self.painter.icon(icon, x, middle - 8.0, 16.0, SOFT);
            x += 26.0;
        }
        self.draw_workspaces()?;
        self.draw_clock()?;
        self.upload((
            0,
            0,
            self.painter.pixmap.width(),
            self.painter.pixmap.height(),
        ))
    }

    fn clock_width(&self) -> f32 {
        if self.width <= 800.0 {
            54.0
        } else {
            CLOCK_WIDTH
        }
    }

    fn draw_workspaces(&mut self) -> Result<()> {
        let width = self.workspaces.count as f32 * WORKSPACE_WIDTH;
        self.painter.fill(MARGIN, 0.0, width, self.height, BAR);
        let middle = self.height / 2.0;
        for index in 0..self.workspaces.count {
            let x = MARGIN + index as f32 * WORKSPACE_WIDTH;
            let occupied = self.workspaces.occupied.contains(&index);
            let current = index == self.workspaces.current;
            if current {
                let height = self.height - 8.0;
                self.painter
                    .rounded(x, 4.0, WORKSPACE_WIDTH, height, 6.0, DEFAULT_ACCENT);
            } else if occupied {
                let dot = x + WORKSPACE_WIDTH / 2.0 - 2.0;
                self.painter.fill(dot, self.height - 9.0, 4.0, 4.0, MUTED);
            }
            let (weight, color) = match (current, occupied) {
                (true, _) => (STRONG, DEFAULT_ACCENT.foreground()),
                (_, true) => (NORMAL, SOFT),
                _ => (NORMAL, MUTED),
            };
            let label = (index + 1).to_string();
            // Digits are about 7 pixels wide.
            self.painter.text(
                &label,
                x + WORKSPACE_WIDTH / 2.0 - 3.6,
                middle,
                weight,
                color,
            );
        }
        self.upload_logical(MARGIN, width)
    }

    fn draw_clock(&mut self) -> Result<()> {
        self.clock = clock();
        let (width, middle) = (self.clock_width(), self.height / 2.0);
        let left = self.width - width;
        self.painter.fill(left, 0.0, width, self.height, BAR);
        let (time, date) = self.clock.clone();
        let x = left + 10.0;
        let used = self.painter.text(&time, x, middle, STRONG, TEXT);
        if width == CLOCK_WIDTH {
            self.painter
                .text(&date, x + used + 8.0, middle, NORMAL, MUTED);
        }
        self.upload_logical(left, width)
    }

    fn upload_logical(&self, x: f32, width: f32) -> Result<()> {
        let left = (x * self.scale).floor() as u32;
        let right = ((x + width) * self.scale).ceil() as u32;
        self.upload((left, 0, right - left, self.painter.pixmap.height()))
    }

    /// Send part of the finished picture to the server.
    fn upload(&self, (x, y, width, height): (u32, u32, u32, u32)) -> Result<()> {
        let pixmap = &self.painter.pixmap;
        let width = width.min(pixmap.width().saturating_sub(x)) as usize;
        let height = height.min(pixmap.height().saturating_sub(y)) as usize;
        let stride = pixmap.width() as usize * 4;
        // Requests are limited in size, so large areas go in strips.
        let rows = (self.conn.maximum_request_bytes() - 64) / (width * 4).max(1);
        let mut data = Vec::with_capacity(width * 4 * rows.min(height));
        for first in (0..height).step_by(rows.max(1)) {
            let count = rows.min(height - first);
            data.clear();
            for row in first..first + count {
                let start = (y as usize + row) * stride + x as usize * 4;
                for pixel in pixmap.data()[start..start + width * 4].as_chunks::<4>().0 {
                    data.extend([pixel[2], pixel[1], pixel[0], 0]);
                }
            }
            self.conn.put_image(
                ImageFormat::Z_PIXMAP,
                self.window,
                self.gc,
                width as u16,
                count as u16,
                x as i16,
                (y as usize + first) as i16,
                0,
                24,
                &data,
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
