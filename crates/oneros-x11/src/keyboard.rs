//! Keyboard layouts, and the sign that the screen is locked.

use x11rb::connection::RequestConnection as _;
use x11rb::protocol::xkb::{self, ConnectionExt as _, Group};
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

use crate::Result;

/// The keyboard that the user types on, whichever it is.
const CORE: u16 = 0x100;

/// Short and full name of a layout.
fn name(layout: &str, variant: &str) -> (String, String) {
    let known = [
        ("pl", "PL", "Polski"),
        ("us", "EN", "Angielski (USA)"),
        ("gb", "EN", "Angielski (Wielka Brytania)"),
        ("de", "DE", "Niemiecki"),
        ("ua", "UA", "Ukraiński"),
        ("cz", "CZ", "Czeski"),
        ("sk", "SK", "Słowacki"),
        ("lt", "LT", "Litewski"),
        ("fr", "FR", "Francuski"),
        ("es", "ES", "Hiszpański"),
        ("it", "IT", "Włoski"),
        ("ru", "RU", "Rosyjski"),
    ];
    let short: String = layout.chars().take(2).collect::<String>().to_uppercase();
    let (short, full) = known
        .iter()
        .find(|k| k.0 == layout)
        .map_or((short, layout.to_owned()), |k| {
            (k.1.to_owned(), k.2.to_owned())
        });
    if variant.is_empty() {
        (short, full)
    } else {
        (short, format!("{full}, {variant}"))
    }
}

/// From `_XKB_RULES_NAMES`: rules, model, layouts, variants, options.
fn parse(value: &[u8]) -> Vec<(String, String)> {
    let mut parts = value.split(|byte| *byte == 0).skip(2);
    let mut text = || String::from_utf8_lossy(parts.next().unwrap_or_default()).into_owned();
    let (layouts, variants) = (text(), text());
    let mut variants = variants.split(',');
    // X11 knows four, but `read_key` only the first two.
    let layouts = layouts.split(',').filter(|layout| !layout.is_empty());
    layouts
        .take(2)
        .map(|layout| name(layout, variants.next().unwrap_or_default()))
        .collect()
}

fn has_xkb(conn: &RustConnection) -> Result<bool> {
    Ok(conn
        .extension_information(xkb::X11_EXTENSION_NAME)?
        .is_some()
        && conn.xkb_use_extension(1, 0)?.reply()?.supported)
}

/// The layouts, and which one is in use. Empty if the server does not tell.
pub fn read_layouts(conn: &RustConnection, root: Window) -> Result<(Vec<(String, String)>, usize)> {
    let atom = conn.intern_atom(false, b"_XKB_RULES_NAMES")?.reply()?.atom;
    let value = conn
        .get_property(false, root, atom, AtomEnum::STRING, 0, 1024)?
        .reply()?
        .value;
    let layouts = parse(&value);
    if layouts.is_empty() || !has_xkb(conn)? {
        return Ok((layouts, 0));
    }
    let group = conn.xkb_get_state(CORE)?.reply()?.group;
    let current = usize::from(u8::from(group)).min(layouts.len() - 1);
    Ok((layouts, current))
}

pub fn set_layout(conn: &RustConnection, layout: usize) -> Result<()> {
    if has_xkb(conn)? {
        let group = Group::from(layout.min(1) as u8);
        let none = ModMask::from(0_u16);
        conn.xkb_latch_lock_state(CORE, none, none, true, group, none, false, 0)?
            .check()?;
    }
    Ok(())
}

/// Whether a lock screen covers this display. It owns a selection as long as it
/// lives. With a window, take it, and return whether that worked.
pub fn lock_owner(conn: &RustConnection, take: Option<Window>) -> Result<bool> {
    let atom = conn.intern_atom(false, b"_ONEROS_LOCK")?.reply()?.atom;
    let owner = || -> Result<Window> { Ok(conn.get_selection_owner(atom)?.reply()?.owner) };
    let Some(window) = take else {
        return Ok(owner()? != x11rb::NONE);
    };
    if owner()? != x11rb::NONE {
        return Ok(false);
    }
    conn.set_selection_owner(window, atom, x11rb::CURRENT_TIME)?;
    Ok(owner()? == window)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_have_names() {
        let names = |value: &[u8]| -> Vec<String> {
            parse(value)
                .into_iter()
                .map(|(short, name)| format!("{short} {name}"))
                .collect()
        };
        assert_eq!(
            names(b"evdev\0pc105\0pl,us,de\0,dvorak,\0\0"),
            ["PL Polski", "EN Angielski (USA), dvorak"]
        );
        assert_eq!(names(b"evdev\0pc105\0xyz\0\0\0"), ["XY xyz"]);
        assert!(names(b"").is_empty());
        assert!(names(b"evdev\0pc105\0\0\0").is_empty());
    }
}
