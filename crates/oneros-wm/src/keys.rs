//! Keyboard shortcuts.

use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

use crate::Result;

const TAB: u32 = 0xff09;
const ESCAPE: u32 = 0xff1b;
const UP: u32 = 0xff52;
const DOWN: u32 = 0xff54;
const F4: u32 = 0xffc1;
/// Both Alt keys and both Meta keys, which often share the Alt modifier.
const ALT_KEYS: [u32; 4] = [0xffe9, 0xffea, 0xffe7, 0xffe8];

const ALT: ModMask = ModMask::M1;
const SUPER: ModMask = ModMask::M4;
/// Caps Lock and Num Lock must not disable shortcuts.
const LOCKS: [ModMask; 2] = [ModMask::LOCK, ModMask::M2];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Cycle { forward: bool },
    Close,
    ToggleMaximized,
    ToggleFullscreen,
    Minimize,
    Workspace(usize),
    SendToWorkspace(usize),
}

/// Documented in `OnerOS-DE-docs/docs/WINDOW-MANAGER.md`.
fn shortcuts(workspaces: usize) -> Vec<(ModMask, u32, Action)> {
    let mut list = vec![
        (ALT, TAB, Action::Cycle { forward: true }),
        (ALT | ModMask::SHIFT, TAB, Action::Cycle { forward: false }),
        (ALT, F4, Action::Close),
        (SUPER, UP, Action::ToggleMaximized),
        (SUPER, DOWN, Action::Minimize),
        (SUPER, u32::from(b'f'), Action::ToggleFullscreen),
    ];
    for (index, digit) in (b'1'..=b'9').enumerate().take(workspaces) {
        let key = u32::from(digit);
        list.push((SUPER, key, Action::Workspace(index)));
        list.push((SUPER | ModMask::SHIFT, key, Action::SendToWorkspace(index)));
    }
    list
}

#[derive(PartialEq, Eq)]
pub struct Keys {
    bindings: Vec<(ModMask, Keycode, Action)>,
    tab: Vec<Keycode>,
    escape: Vec<Keycode>,
    alt: Vec<Keycode>,
}

impl Keys {
    /// Find the shortcuts on the current keyboard layout.
    pub fn read(conn: &RustConnection, workspaces: usize) -> Result<Self> {
        let (min, max) = (conn.setup().min_keycode, conn.setup().max_keycode);
        let map = conn.get_keyboard_mapping(min, max - min + 1)?.reply()?;
        let per_key = usize::from(map.keysyms_per_keycode).max(1);
        // The first two columns are plain and shifted. Both count, because on some
        // layouts digits need Shift.
        let keycodes = |keysym: u32| -> Vec<Keycode> {
            (min..=max)
                .zip(map.keysyms.chunks(per_key))
                .filter(|(_, symbols)| symbols.iter().take(2).any(|&s| s == keysym))
                .map(|(code, _)| code)
                .collect()
        };

        let bindings = shortcuts(workspaces)
            .into_iter()
            .flat_map(|(modifiers, keysym, action)| {
                keycodes(keysym)
                    .into_iter()
                    .map(move |code| (modifiers, code, action))
            })
            .collect();
        Ok(Self {
            bindings,
            tab: keycodes(TAB),
            escape: keycodes(ESCAPE),
            alt: ALT_KEYS.iter().flat_map(|&k| keycodes(k)).collect(),
        })
    }

    /// Claim the shortcuts, replacing earlier claims. All requests go out before
    /// any reply is awaited: keys pressed in between would be lost to us.
    pub fn grab(&self, conn: &RustConnection, root: Window) -> Result<()> {
        conn.ungrab_key(Grab::ANY, root, ModMask::ANY)?;
        let mut requests = Vec::new();
        for &(modifiers, code, action) in &self.bindings {
            let none = ModMask::from(0u16);
            for locks in [none, LOCKS[0], LOCKS[1], LOCKS[0] | LOCKS[1]] {
                let (modifiers, mode) = (modifiers | locks, GrabMode::ASYNC);
                let request = conn.grab_key(false, root, modifiers, code, mode, mode)?;
                requests.push((action, request));
            }
        }
        let mut taken: Vec<_> = requests
            .into_iter()
            .filter_map(|(action, request)| request.check().is_err().then_some(action))
            .collect();
        taken.dedup();
        for action in taken {
            eprintln!("oneros-wm: {action:?}: shortcut is taken by another program");
        }
        Ok(())
    }

    pub fn action(&self, event: &KeyPressEvent) -> Option<Action> {
        let relevant = ModMask::SHIFT | ModMask::CONTROL | ALT | SUPER;
        let pressed = u16::from(event.state) & u16::from(relevant);
        self.bindings
            .iter()
            .find(|(modifiers, code, _)| *code == event.detail && u16::from(*modifiers) == pressed)
            .map(|(_, _, action)| *action)
    }

    pub fn is_tab(&self, code: Keycode) -> bool {
        self.tab.contains(&code)
    }

    pub fn is_escape(&self, code: Keycode) -> bool {
        self.escape.contains(&code)
    }

    pub fn is_alt(&self, code: Keycode) -> bool {
        self.alt.contains(&code)
    }
}
