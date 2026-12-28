//! Tells GTK applications the theme through XSETTINGS, the X11 convention for
//! settings that apply to running programs at once.

use oneros_core::color::Rgb;
use oneros_core::toolkit;
use oneros_x11::Result;
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

pub struct Settings {
    window: Window,
    property: Atom,
    serial: u32,
}

impl Settings {
    /// `None` if another program already provides them.
    pub fn new(conn: &RustConnection, screen: usize, root: Window) -> Result<Option<Self>> {
        let atom = |name: &str| -> Result<Atom> {
            Ok(conn.intern_atom(false, name.as_bytes())?.reply()?.atom)
        };
        let selection = atom(&format!("_XSETTINGS_S{screen}"))?;
        if conn.get_selection_owner(selection)?.reply()?.owner != x11rb::NONE {
            return Ok(None);
        }
        let window = conn.generate_id()?;
        let aux = CreateWindowAux::new().override_redirect(1);
        let class = WindowClass::INPUT_ONLY;
        conn.create_window(0, window, root, -1, -1, 1, 1, 0, class, 0, &aux)?;
        conn.set_selection_owner(window, selection, x11rb::CURRENT_TIME)?;
        if conn.get_selection_owner(selection)?.reply()?.owner != window {
            conn.destroy_window(window)?;
            return Ok(None);
        }
        // Programs that started before us wait for this.
        let data = [x11rb::CURRENT_TIME, selection, window, 0, 0];
        let message = ClientMessageEvent::new(32, root, atom("MANAGER")?, data);
        conn.send_event(false, root, EventMask::STRUCTURE_NOTIFY, message)?;
        Ok(Some(Self {
            window,
            property: atom("_XSETTINGS_SETTINGS")?,
            serial: 0,
        }))
    }

    pub fn publish(
        &mut self,
        conn: &RustConnection,
        accent: Rgb,
        font: &str,
        icons: Option<&str>,
        percent: u16,
    ) -> Result<()> {
        self.serial += 1;
        let (font, theme) = (
            format!("{font} {}", toolkit::FONT_SIZE),
            toolkit::theme_name(accent),
        );
        let mut settings = vec![
            (
                "Gtk/DecorationLayout",
                Value::Text("menu:minimize,maximize,close"),
            ),
            ("Gtk/FontName", Value::Text(&font)),
            ("Net/ThemeName", Value::Text(&theme)),
            // Smooth text, whatever the settings of the system say.
            ("Xft/Antialias", Value::Number(1)),
            ("Xft/Hinting", Value::Number(1)),
            ("Xft/HintStyle", Value::Text("hintslight")),
            ("Xft/RGBA", Value::Text("none")),
        ];
        // At the normal size the resolution of the server or the user counts.
        if percent != 100 {
            settings.push(("Xft/DPI", Value::Number(dpi(percent) * 1024)));
            let cursor = 24 * i32::from(percent) / 100;
            settings.push(("Gtk/CursorThemeSize", Value::Number(cursor)));
        }
        // Otherwise GTK decides.
        if let Some(icons) = icons {
            settings.push(("Net/IconThemeName", Value::Text(icons)));
        }
        let data = encode(self.serial, &settings);
        let (window, kind) = (self.window, self.property);
        conn.change_property8(PropMode::REPLACE, window, kind, kind, &data)?;
        Ok(())
    }
}

fn dpi(percent: u16) -> i32 {
    96 * i32::from(percent) / 100
}

/// Tell Qt, terminals and others that read the X resources. What the user has
/// there besides stays.
pub fn write_resources(conn: &RustConnection, root: Window, percent: u16) -> Result<()> {
    let (kind, name) = (AtomEnum::STRING, AtomEnum::RESOURCE_MANAGER);
    let old = conn.get_property(false, root, name, kind, 0, 1 << 18)?;
    let new = resources(&old.reply()?.value, percent);
    conn.change_property8(PropMode::REPLACE, root, name, kind, &new)?;
    Ok(())
}

fn resources(old: &[u8], percent: u16) -> Vec<u8> {
    let ours: [(&[u8], i32); 2] = [
        (b"Xft.dpi:", dpi(percent)),
        (b"Xcursor.size:", 24 * i32::from(percent) / 100),
    ];
    let lines = old.split_inclusive(|byte| *byte == b'\n');
    let is_other = |line: &&[u8]| !ours.iter().any(|(name, _)| line.starts_with(name));
    let mut new = lines.filter(is_other).collect::<Vec<_>>().concat();
    if new.last().is_some_and(|byte| *byte != b'\n') {
        new.push(b'\n');
    }
    for (name, value) in ours {
        new.extend(name);
        new.extend(format!("\t{value}\n").bytes());
    }
    new
}

#[derive(Clone, Copy)]
enum Value<'a> {
    Number(i32),
    Text(&'a str),
}

/// The format of the XSETTINGS specification, in our byte order.
fn encode(serial: u32, settings: &[(&str, Value)]) -> Vec<u8> {
    let pad = |data: &mut Vec<u8>| data.resize(data.len().next_multiple_of(4), 0);
    let mut data = vec![u8::from(cfg!(target_endian = "big")), 0, 0, 0];
    data.extend(serial.to_ne_bytes());
    data.extend((settings.len() as u32).to_ne_bytes());
    for (name, value) in settings {
        data.extend([u8::from(matches!(value, Value::Text(_))), 0]);
        data.extend((name.len() as u16).to_ne_bytes());
        data.extend(name.as_bytes());
        pad(&mut data);
        data.extend(serial.to_ne_bytes());
        match value {
            Value::Number(number) => data.extend(number.to_ne_bytes()),
            Value::Text(text) => {
                data.extend((text.len() as u32).to_ne_bytes());
                data.extend(text.as_bytes());
                pad(&mut data);
            }
        }
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_resources_stay() {
        let once = resources(b"XTerm*font:\tfixed\nXft.dpi:\t96\nlast: 1", 150);
        let text = "XTerm*font:\tfixed\nlast: 1\nXft.dpi:\t144\nXcursor.size:\t36\n";
        assert_eq!(once, text.as_bytes());
        assert_eq!(resources(&once, 150), once);
    }

    #[test]
    fn follows_the_specification() {
        let data = encode(7, &[("Net/ThemeName", Value::Text("Aé"))]);
        assert_eq!(data.len(), 12 + 4 + 16 + 4 + 4 + 4);
        assert_eq!(data[4..8], 7u32.to_ne_bytes());
        assert_eq!(data[8..12], 1u32.to_ne_bytes());
        assert_eq!(data[12], 1);
        assert_eq!(data[14..16], 13u16.to_ne_bytes());
        assert_eq!(&data[16..32], b"Net/ThemeName\0\0\0");
        assert_eq!(data[36..40], 3u32.to_ne_bytes());
        assert_eq!(&data[40..], "Aé\0".as_bytes());

        let data = encode(7, &[("Xft/Hinting", Value::Number(1))]);
        assert_eq!(data.len(), 12 + 4 + 12 + 4 + 4);
        assert_eq!(data[12], 0);
        assert_eq!(data[32..], 1i32.to_ne_bytes());
    }
}
