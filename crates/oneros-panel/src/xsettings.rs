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

    pub fn publish(&mut self, conn: &RustConnection, accent: Rgb, font: &str) -> Result<()> {
        self.serial += 1;
        let (font, theme) = (format!("{font} 10"), toolkit::theme_name(accent));
        let icons = toolkit::icon_theme();
        let mut settings = vec![
            ("Gtk/DecorationLayout", "menu:minimize,maximize,close"),
            ("Gtk/FontName", &font),
            ("Net/ThemeName", &theme),
        ];
        // Otherwise GTK decides.
        if let Some(icons) = &icons {
            settings.push(("Net/IconThemeName", icons));
        }
        let data = encode(self.serial, &settings);
        let (window, kind) = (self.window, self.property);
        conn.change_property8(PropMode::REPLACE, window, kind, kind, &data)?;
        Ok(())
    }
}

/// The format of the XSETTINGS specification, in our byte order.
fn encode(serial: u32, settings: &[(&str, &str)]) -> Vec<u8> {
    let pad = |data: &mut Vec<u8>| data.resize(data.len().next_multiple_of(4), 0);
    let mut data = vec![u8::from(cfg!(target_endian = "big")), 0, 0, 0];
    data.extend(serial.to_ne_bytes());
    data.extend((settings.len() as u32).to_ne_bytes());
    for (name, value) in settings {
        const STRING: u8 = 1;
        data.extend([STRING, 0]);
        data.extend((name.len() as u16).to_ne_bytes());
        data.extend(name.as_bytes());
        pad(&mut data);
        data.extend(serial.to_ne_bytes());
        data.extend((value.len() as u32).to_ne_bytes());
        data.extend(value.as_bytes());
        pad(&mut data);
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_specification() {
        let data = encode(7, &[("Net/ThemeName", "Aé")]);
        assert_eq!(data.len(), 12 + 4 + 16 + 4 + 4 + 4);
        assert_eq!(data[4..8], 7u32.to_ne_bytes());
        assert_eq!(data[8..12], 1u32.to_ne_bytes());
        assert_eq!(data[12], 1);
        assert_eq!(data[14..16], 13u16.to_ne_bytes());
        assert_eq!(&data[16..32], b"Net/ThemeName\0\0\0");
        assert_eq!(data[36..40], 3u32.to_ne_bytes());
        assert_eq!(&data[40..], "Aé\0".as_bytes());
    }
}
