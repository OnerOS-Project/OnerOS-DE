//! Ctrl+Alt+Shift+End restarts the shell when it hangs.
//!
//! A process of its own, because the window manager or the panel may be what
//! hangs, perhaps while it holds the keyboard. Raw events of XInput 2.1 arrive
//! nevertheless. Only the codes of these four keys mean anything here; nothing
//! is written down. See `OnerOS-DE-docs/docs/SESSION.md`.

use std::process::ExitCode;

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use oneros_x11::{Result, lock_owner};
use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::xinput::{ConnectionExt as _, Device, EventMask, XIEventMask};
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, Keycode, PropMode};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// End itself, and where it is on a number pad.
const END: [u32; 2] = [0xff57, 0xff9c];
/// Both keys of Shift, Control, and Alt with Meta.
const HELD: [&[u32]; 3] = [
    &[0xffe1, 0xffe2],
    &[0xffe3, 0xffe4],
    &[0xffe9, 0xffea, 0xffe7, 0xffe8],
];

/// The keys that matter, on the current layout.
struct Keys {
    end: Vec<Keycode>,
    held: [Vec<Keycode>; 3],
    /// Those of `held` that are down. The state that the server would tell may
    /// be too late when the computer is busy.
    down: Vec<Keycode>,
}

impl Keys {
    fn read(conn: &RustConnection) -> Result<Self> {
        let (min, max) = (conn.setup().min_keycode, conn.setup().max_keycode);
        let map = conn.get_keyboard_mapping(min, max - min + 1)?.reply()?;
        let per_key = usize::from(map.keysyms_per_keycode).max(1);
        let find = |wanted: &[u32]| -> Vec<Keycode> {
            let codes = (min..=max).zip(map.keysyms.chunks(per_key));
            codes
                .filter(|(_, symbols)| symbols.iter().any(|symbol| wanted.contains(symbol)))
                .map(|(code, _)| code)
                .collect()
        };
        Ok(Self {
            end: find(&END),
            held: HELD.map(find),
            down: Vec::new(),
        })
    }

    /// Returns whether this completes the shortcut.
    fn press(&mut self, code: Keycode) -> bool {
        if self.held.iter().any(|keys| keys.contains(&code)) {
            self.down.push(code);
        }
        let is_down = |keys: &Vec<Keycode>| keys.iter().any(|key| self.down.contains(key));
        self.end.contains(&code) && self.held.iter().all(is_down)
    }

    fn release(&mut self, code: Keycode) {
        self.down.retain(|key| *key != code);
    }
}

fn run() -> Result<()> {
    let session = std::env::var("ONEROS_SESSION_PID")?.parse()?;
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let version = conn.xinput_xi_query_version(2, 2)?.reply()?;
    if (version.major_version, version.minor_version) < (2, 1) {
        return Err("XInput 2.1 is needed".into());
    }
    let events = EventMask {
        deviceid: Device::ALL_MASTER.into(),
        mask: vec![XIEventMask::RAW_KEY_PRESS | XIEventMask::RAW_KEY_RELEASE],
    };
    conn.xinput_xi_select_events(root, &[events])?.check()?;
    let rescued = conn.intern_atom(false, b"_ONEROS_RESCUED")?.reply()?.atom;
    let mut keys = Keys::read(&conn)?;
    loop {
        match conn.wait_for_event()? {
            // Nothing may happen to the shell behind the lock screen.
            Event::XinputRawKeyPress(e)
                if keys.press(e.detail as Keycode) && !lock_owner(&conn, None)? =>
            {
                println!("oneros-rescue: restarting the shell");
                // The next window manager then minimizes what fills the screen.
                let kind = AtomEnum::CARDINAL;
                conn.change_property32(PropMode::REPLACE, root, rescued, kind, &[1])?;
                conn.flush()?;
                kill(Pid::from_raw(session), Signal::SIGUSR1)?;
            }
            Event::XinputRawKeyRelease(e) => keys.release(e.detail as Keycode),
            Event::MappingNotify(_) => keys = Keys::read(&conn)?,
            _ => {}
        }
    }
}

fn main() -> ExitCode {
    // Only an error ends it.
    if let Err(error) = run() {
        oneros_core::note!("oneros-rescue: {error}");
    }
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_four_keys_are_needed() {
        let mut keys = Keys {
            end: vec![1],
            held: [vec![2, 3], vec![4], vec![5]],
            down: Vec::new(),
        };
        assert!(!keys.press(1));
        for key in [3, 4] {
            assert!(!keys.press(key));
        }
        assert!(!keys.press(1) && !keys.press(5));
        assert!(keys.press(1));
        keys.release(4);
        assert!(!keys.press(1));
    }
}
