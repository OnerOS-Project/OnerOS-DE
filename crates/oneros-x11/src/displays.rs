//! Reads and changes the monitors through RandR.

use std::collections::HashMap;

use oneros_core::displays::{Display, Mode, Turn, Use};
use oneros_core::timing::Timing;
use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::protocol::randr::{
    self, ConnectionExt as _, Crtc, ModeFlag, ModeInfo, Output, Rotation,
};
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, Window};
use x11rb::rust_connection::RustConnection;

use crate::{Area, Result};

/// Applications size texts by this, whatever the monitor.
const DOTS_PER_INCH: f64 = 96.0;
const MAX_EDID: u32 = 256;

/// The monitors in use, the primary one first. Never empty.
pub fn monitors(conn: &RustConnection, root: Window) -> Result<Vec<Area>> {
    let mut areas = Vec::new();
    if has_randr(conn)?
        && let Ok(reply) = conn.randr_get_monitors(root, true)?.reply()
    {
        let mut monitors = reply.monitors;
        monitors.retain(|monitor| monitor.width > 0 && monitor.height > 0);
        monitors.sort_by_key(|monitor| !monitor.primary);
        areas.extend(monitors.iter().map(|monitor| Area {
            x: monitor.x.into(),
            y: monitor.y.into(),
            width: monitor.width.into(),
            height: monitor.height.into(),
        }));
    }
    if areas.is_empty() {
        let screen = conn.get_geometry(root)?.reply()?;
        areas.push(Area {
            x: 0,
            y: 0,
            width: screen.width.into(),
            height: screen.height.into(),
        });
    }
    Ok(areas)
}

/// RandR 1.2 or later, which knows single monitors.
pub fn has_randr(conn: &RustConnection) -> Result<bool> {
    let known = conn.extension_information(randr::X11_EXTENSION_NAME)?;
    if known.is_none() {
        return Ok(false);
    }
    let version = conn.randr_query_version(1, 5)?.reply()?;
    Ok((version.major_version, version.minor_version) >= (1, 5))
}

/// Ask for an event whenever monitors come, go or change.
pub fn watch(conn: &RustConnection, root: Window) -> Result<()> {
    if has_randr(conn)? {
        let events = randr::NotifyMask::SCREEN_CHANGE
            | randr::NotifyMask::CRTC_CHANGE
            | randr::NotifyMask::OUTPUT_CHANGE;
        conn.randr_select_input(root, events)?;
    }
    Ok(())
}

fn rate(mode: &ModeInfo) -> u32 {
    let mut lines = u64::from(mode.vtotal);
    if mode.mode_flags.contains(ModeFlag::DOUBLE_SCAN) {
        lines *= 2;
    }
    if mode.mode_flags.contains(ModeFlag::INTERLACE) {
        lines /= 2;
    }
    let dots = u64::from(mode.htotal) * lines;
    let rate = (u64::from(mode.dot_clock) * 1000).checked_div(dots);
    rate.unwrap_or(0) as u32
}

const TURNS: [(Turn, Rotation); 4] = [
    (Turn::Normal, Rotation::ROTATE0),
    (Turn::Left, Rotation::ROTATE90),
    (Turn::Over, Rotation::ROTATE180),
    (Turn::Right, Rotation::ROTATE270),
];

/// What the server knows, with its own numbers.
struct Known {
    display: Display,
    output: Output,
    crtc: Crtc,
    crtcs: Vec<Crtc>,
    /// Numbers of the modes in `display`.
    modes: Vec<(Mode, randr::Mode)>,
}

struct State {
    time: u32,
    crtcs: Vec<Crtc>,
    known: Vec<Known>,
}

/// Maker, product and serial number, and the name, from the data that a monitor
/// sends about itself.
fn read_edid(edid: &[u8]) -> Option<(String, Option<String>)> {
    if edid.len() < 128 || edid[..8] != [0, 255, 255, 255, 255, 255, 255, 0] {
        return None;
    }
    let maker = u16::from_be_bytes([edid[8], edid[9]]);
    let letter = |shift: u16| {
        let number = (maker >> shift) as u8 & 31;
        char::from(b'A' + number.saturating_sub(1).min(25))
    };
    let maker: String = [10, 5, 0].map(letter).iter().collect();
    let product = u16::from_le_bytes([edid[10], edid[11]]);
    let serial = u32::from_le_bytes([edid[12], edid[13], edid[14], edid[15]]);
    let texts = edid[54..126].as_chunks::<18>().0;
    let name = texts.iter().find(|text| text[..4] == [0, 0, 0, 0xfc]);
    let name = name.map(|text| {
        let text = String::from_utf8_lossy(&text[5..]);
        let line = text.split('\n').next().unwrap_or_default().trim();
        line.chars().filter(|c| !c.is_control()).collect::<String>()
    });
    let id = format!("{maker}-{product:04x}-{serial:08x}");
    Some((id, name.filter(|name| !name.is_empty())))
}

/// What people call a monitor without a name.
fn label(connector: &str) -> String {
    let kind = connector.trim_end_matches(|c: char| c.is_ascii_digit() || c == '-');
    match kind {
        "eDP" | "LVDS" | "DSI" => "Wbudowany ekran".to_owned(),
        _ => format!("Ekran {connector}"),
    }
}

fn read_state(conn: &RustConnection, root: Window) -> Result<State> {
    let range = conn.randr_get_screen_size_range(root)?.reply()?;
    let limit = (range.max_width.into(), range.max_height.into());
    let resources = conn.randr_get_screen_resources_current(root)?.reply()?;
    let time = resources.config_timestamp;
    let primary = conn.randr_get_output_primary(root)?.reply()?.output;
    let infos: HashMap<u32, &ModeInfo> = resources.modes.iter().map(|m| (m.id, m)).collect();
    let property = conn.intern_atom(false, b"EDID")?.reply()?.atom;
    let mut known: Vec<Known> = Vec::new();
    for output in resources.outputs {
        // One can vanish at any time.
        let Ok(info) = conn.randr_get_output_info(output, time)?.reply() else {
            continue;
        };
        // One that was unplugged can still be in use.
        if info.modes.is_empty() || info.connection == randr::Connection::DISCONNECTED {
            continue;
        }
        let mode = |id: &u32| {
            let info = infos.get(id)?;
            let mode = Mode {
                width: info.width.into(),
                height: info.height.into(),
                rate: rate(info),
            };
            Some((mode, *id))
        };
        let mut modes: Vec<_> = info.modes.iter().filter_map(mode).collect();
        let Some((first, _)) = modes.first().copied() else {
            continue;
        };
        let best = if info.num_preferred > 0 {
            first
        } else {
            let largest = modes.iter().max_by_key(|mode| mode.0.width * mode.0.height);
            largest.map_or(first, |mode| mode.0)
        };
        modes.sort_by_key(|(mode, _)| {
            let pixels = mode.width * mode.height;
            std::cmp::Reverse((pixels, mode.width, mode.rate))
        });
        modes.dedup_by_key(|(mode, _)| *mode);

        let edid = conn.randr_get_output_property(
            output,
            property,
            AtomEnum::ANY,
            0,
            MAX_EDID / 4,
            false,
            false,
        )?;
        let edid = edid.reply().map(|reply| reply.data).unwrap_or_default();
        let name = String::from_utf8_lossy(&info.name).into_owned();
        let own = name.replace(|c: char| c.is_whitespace() || c.is_control(), "-");
        let (mut id, title) = read_edid(&edid).unwrap_or((own.clone(), None));
        if known.iter().any(|other| other.display.id == id) {
            // Two of the same kind without serial numbers.
            id = format!("{id}-{own}");
        }

        let mut on = None;
        let mut turns = vec![Turn::Normal];
        // A free one knows the rotations too.
        let any = info.crtcs.first().copied().unwrap_or(x11rb::NONE);
        let crtc = if info.crtc == x11rb::NONE {
            any
        } else {
            info.crtc
        };
        if crtc != x11rb::NONE
            && let Ok(used) = conn.randr_get_crtc_info(crtc, time)?.reply()
        {
            let can = TURNS.iter().filter(|turn| used.rotations.contains(turn.1));
            turns = can.map(|turn| turn.0).collect();
            let turn = TURNS.iter().find(|turn| used.rotation.contains(turn.1));
            if info.crtc != x11rb::NONE
                && let Some(mode) = infos.get(&used.mode)
            {
                let mode = Mode {
                    width: mode.width.into(),
                    height: mode.height.into(),
                    rate: rate(mode),
                };
                if !modes.iter().any(|known| known.0 == mode) {
                    modes.push((mode, used.mode));
                }
                on = Some(Use {
                    mode,
                    at: (used.x.into(), used.y.into()),
                    turn: turn.map_or(Turn::Normal, |turn| turn.0),
                });
            }
        }
        let mut display = Display {
            label: title.unwrap_or_else(|| label(&name)),
            analogue: ["VGA", "DVI-A", "TV"]
                .iter()
                .any(|kind| name.starts_with(kind)),
            name,
            id,
            modes: modes.iter().map(|mode| mode.0).collect(),
            best,
            turns,
            limit,
            on,
            primary: output == primary && on.is_some(),
        };
        display.add_usual();
        known.push(Known {
            display,
            output,
            crtc: info.crtc,
            crtcs: info.crtcs,
            modes,
        });
    }
    if !known.iter().any(|one| one.display.primary)
        && let Some(first) = known.iter_mut().find(|one| one.display.on.is_some())
    {
        first.display.primary = true;
    }
    Ok(State {
        time,
        crtcs: resources.crtcs,
        known,
    })
}

/// The connected monitors. Empty if the server cannot tell.
pub fn read(conn: &RustConnection, root: Window) -> Result<Vec<Display>> {
    if !has_randr(conn)? {
        return Ok(Vec::new());
    }
    let known = read_state(conn, root)?.known;
    Ok(known.into_iter().map(|one| one.display).collect())
}

/// Let the graphics card look which monitors are there. Drivers tell about new
/// ones by themselves, but not all do, and this can take part of a second.
/// Whatever is found arrives as an event too.
pub fn probe(conn: &RustConnection, root: Window) -> Result<()> {
    if has_randr(conn)? {
        conn.randr_get_screen_resources(root)?.reply()?;
    }
    Ok(())
}

/// Arrange the monitors like this. If something does not work, the former
/// arrangement comes back.
pub fn apply(conn: &RustConnection, root: Window, wanted: &[Display]) -> Result<()> {
    let before = read(conn, root)?;
    // Nobody sees the steps in between, or changes something meanwhile.
    conn.grab_server()?;
    let mut result = teach(conn, root, wanted).and_then(|()| change(conn, root, wanted));
    if result.is_err()
        && let Err(error) = change(conn, root, &before)
    {
        result = result.map_err(|first| format!("{first}; powrót: {error}").into());
    }
    conn.ungrab_server()?;
    conn.flush()?;
    result
}

struct Step {
    crtc: Crtc,
    output: Output,
    used: Use,
    mode: randr::Mode,
}

/// Tell the server about modes that it does not know yet.
fn teach(conn: &RustConnection, root: Window, wanted: &[Display]) -> Result<()> {
    let state = read_state(conn, root)?;
    for display in wanted {
        let known = state.known.iter().find(|one| one.display.id == display.id);
        let (Some(used), Some(known)) = (display.on, known) else {
            continue;
        };
        if known.modes.iter().any(|mode| mode.0 == used.mode) {
            continue;
        }
        let timing = Timing::of(used.mode, !display.analogue);
        let sync = if timing.reduced {
            ModeFlag::HSYNC_POSITIVE | ModeFlag::VSYNC_NEGATIVE
        } else {
            ModeFlag::HSYNC_NEGATIVE | ModeFlag::VSYNC_POSITIVE
        };
        let name = format!("{}x{}_{}", timing.width, timing.height, used.mode.rate);
        let info = ModeInfo {
            id: 0,
            width: timing.width as u16,
            height: timing.height as u16,
            dot_clock: timing.clock,
            hsync_start: timing.hsync.0 as u16,
            hsync_end: timing.hsync.1 as u16,
            htotal: timing.htotal as u16,
            hskew: 0,
            vsync_start: timing.vsync.0 as u16,
            vsync_end: timing.vsync.1 as u16,
            vtotal: timing.vtotal as u16,
            name_len: name.len() as u16,
            mode_flags: sync,
        };
        // Another monitor may have asked for it before.
        let resources = conn.randr_get_screen_resources_current(root)?.reply()?;
        let same = |mode: &&ModeInfo| {
            let numbers = |mode: &ModeInfo| {
                let sync = (mode.hsync_start, mode.vsync_start, mode.mode_flags);
                (mode.dot_clock, mode.htotal, mode.vtotal, sync)
            };
            (mode.width, mode.height) == (info.width, info.height)
                && numbers(mode) == numbers(&info)
        };
        let mode = match resources.modes.iter().find(same) {
            Some(mode) => mode.id,
            None => {
                let made = conn.randr_create_mode(root, info, name.as_bytes())?;
                made.reply()
                    .map_err(|_| "serwer nie przyjmuje nowych rozdzielczości")?
                    .mode
            }
        };
        conn.randr_add_output_mode(known.output, mode)?
            .check()
            .map_err(|_| "sterownik odrzuca tę rozdzielczość")?;
    }
    Ok(())
}

/// Which part of the graphics card drives which monitor. Those that are in use
/// stay, so that monitors that do not change need not go dark.
fn plan(state: &State, wanted: &[Display]) -> Result<Vec<Step>> {
    let mut steps: Vec<Step> = Vec::new();
    let mut open = Vec::new();
    for display in wanted {
        let Some(used) = display.on else {
            continue;
        };
        let known = state.known.iter().find(|one| one.display.id == display.id);
        let known = known.ok_or_else(|| format!("{} nie jest podłączony", display.name))?;
        let mode = known.modes.iter().find(|mode| mode.0 == used.mode);
        let mode = mode.ok_or_else(|| format!("{} nie ma takiej rozdzielczości", display.name))?;
        let step = Step {
            crtc: known.crtc,
            output: known.output,
            used,
            mode: mode.1,
        };
        if known.crtc != x11rb::NONE && steps.iter().all(|other| other.crtc != known.crtc) {
            steps.push(step);
        } else {
            open.push((step, known));
        }
    }
    // Those with the least choice first.
    open.sort_by_key(|(_, known)| known.crtcs.len());
    for (mut step, known) in open {
        let free = |crtc: &&Crtc| steps.iter().all(|other| other.crtc != **crtc);
        let crtc = known.crtcs.iter().find(free);
        step.crtc = *crtc.ok_or("karta graficzna nie obsłuży tylu ekranów naraz")?;
        steps.push(step);
    }
    Ok(steps)
}

fn change(conn: &RustConnection, root: Window, wanted: &[Display]) -> Result<()> {
    let state = read_state(conn, root)?;
    let steps = plan(&state, wanted)?;
    let areas = steps.iter().map(|step| step.used.area());
    let (mut width, mut height) = (0, 0);
    for area in areas {
        width = width.max(area.right());
        height = height.max(area.bottom());
    }
    if steps.is_empty() {
        return Err("jeden ekran musi zostać włączony".into());
    }
    let range = conn.randr_get_screen_size_range(root)?.reply()?;
    let (most_wide, most_high) = (i32::from(range.max_width), i32::from(range.max_height));
    if width > most_wide || height > most_high {
        return Err(format!(
            "wszystkie ekrany razem mogą mieć tu najwyżej {most_wide} × {most_high}"
        )
        .into());
    }
    width = width.max(range.min_width.into());
    height = height.max(range.min_height.into());

    let set = |crtc: Crtc, step: Option<&Step>| -> Result<()> {
        let (now, time) = (x11rb::CURRENT_TIME, state.time);
        let (at, mode, turn, outputs) = match step {
            Some(step) => {
                let turn = TURNS.iter().find(|turn| turn.0 == step.used.turn);
                let turn = turn.map_or(Rotation::ROTATE0, |turn| turn.1);
                (step.used.at, step.mode, turn, vec![step.output])
            }
            None => ((0, 0), x11rb::NONE, Rotation::ROTATE0, Vec::new()),
        };
        let (x, y) = (at.0 as i16, at.1 as i16);
        let request = conn.randr_set_crtc_config(crtc, now, time, x, y, mode, turn, &outputs)?;
        match request.reply()?.status {
            randr::SetConfig::SUCCESS => Ok(()),
            status => Err(format!("serwer odmawia ({status:?})").into()),
        }
    };
    let same = |crtc: Crtc, step: &Step| {
        let known = state.known.iter().find(|one| one.crtc == crtc);
        known.is_some_and(|one| one.output == step.output && one.display.on == Some(step.used))
    };
    // First off with everything that is not needed, or would reach over the
    // edge of the new screen.
    for crtc in &state.crtcs {
        let Ok(info) = conn.randr_get_crtc_info(*crtc, state.time)?.reply() else {
            continue;
        };
        if info.mode == x11rb::NONE {
            continue;
        }
        let stays = steps.iter().any(|step| step.crtc == *crtc);
        let right = i32::from(info.x) + i32::from(info.width);
        let bottom = i32::from(info.y) + i32::from(info.height);
        if !stays || right > width || bottom > height {
            set(*crtc, None)?;
        }
    }
    let screen = conn.get_geometry(root)?.reply()?;
    if (i32::from(screen.width), i32::from(screen.height)) != (width, height) {
        let millimetres = |pixels: i32| (f64::from(pixels) * 25.4 / DOTS_PER_INCH).round() as u32;
        let (wide, high) = (millimetres(width), millimetres(height));
        conn.randr_set_screen_size(root, width as u16, height as u16, wide, high)?
            .check()?;
    }
    for step in &steps {
        let info = conn.randr_get_crtc_info(step.crtc, state.time)?.reply()?;
        if info.mode == x11rb::NONE || !same(step.crtc, step) {
            set(step.crtc, Some(step))?;
        }
    }
    let primary = wanted.iter().find(|display| display.primary);
    let primary = primary.and_then(|display| {
        let mut known = state.known.iter();
        known.find(|one| one.display.id == display.id)
    });
    if let Some(primary) = primary {
        conn.randr_set_output_primary(root, primary.output)?
            .check()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitors_tell_their_name() {
        let mut edid = vec![0; 128];
        edid[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
        // DEL: 4, 5 and 12 in five bits each.
        edid[8..16].copy_from_slice(&[0x10, 0xac, 0x34, 0x12, 1, 0, 0, 0]);
        let name = b"\0\0\0\xfc\0DELL U2412M\n ";
        edid[72..72 + name.len()].copy_from_slice(name);
        let (id, name) = read_edid(&edid).unwrap();
        assert_eq!(id, "DEL-1234-00000001");
        assert_eq!(name.unwrap(), "DELL U2412M");
        edid[72..90].fill(0);
        assert_eq!(read_edid(&edid).unwrap().1, None);
        assert_eq!(read_edid(&edid[..100]), None);
        assert_eq!(read_edid(&[1; 128]), None);
        assert_eq!(label("eDP-1"), "Wbudowany ekran");
        assert_eq!(label("HDMI-A-1"), "Ekran HDMI-A-1");
    }

    fn known(output: Output, crtc: Crtc, crtcs: &[Crtc]) -> Known {
        let mode = Mode {
            width: 800,
            height: 600,
            rate: 60_000,
        };
        let used = Use {
            mode,
            at: (0, 0),
            turn: Turn::Normal,
        };
        Known {
            display: Display {
                name: output.to_string(),
                id: output.to_string(),
                label: String::new(),
                modes: vec![mode],
                best: mode,
                turns: vec![Turn::Normal],
                limit: (16_384, 16_384),
                analogue: false,
                on: Some(used),
                primary: false,
            },
            output,
            crtc,
            crtcs: crtcs.to_vec(),
            modes: vec![(mode, 7)],
        }
    }

    #[test]
    fn every_monitor_gets_its_own_part_of_the_card() {
        let state = State {
            time: 0,
            crtcs: vec![1, 2, 3],
            known: vec![
                known(10, 0, &[1, 2, 3]),
                known(11, 0, &[2]),
                known(12, 1, &[1, 2]),
            ],
        };
        let wanted: Vec<Display> = state.known.iter().map(|k| k.display.clone()).collect();
        let mut pairs: Vec<_> = plan(&state, &wanted)
            .unwrap()
            .iter()
            .map(|step| (step.output, step.crtc))
            .collect();
        pairs.sort_unstable();
        assert_eq!(pairs, [(10, 3), (11, 2), (12, 1)]);
        let mut much = state;
        much.known.push(known(13, 0, &[1, 2, 3]));
        let wanted: Vec<Display> = much.known.iter().map(|k| k.display.clone()).collect();
        assert!(plan(&much, &wanted).is_err());
    }
}
