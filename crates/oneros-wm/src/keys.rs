//! Keyboard shortcuts.

use oneros_core::adjust::{self, Adjust};
use oneros_core::desktop::Switch;
use oneros_core::snap::Direction;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

use crate::Result;

const TAB: u32 = 0xff09;
const ESCAPE: u32 = 0xff1b;
const ENTER: u32 = 0xff0d;
const LEFT: u32 = 0xff51;
const RIGHT: u32 = 0xff53;
const UP: u32 = 0xff52;
const DOWN: u32 = 0xff54;
const F4: u32 = 0xffc1;
const HOME: u32 = 0xff50;
const PAGE_UP: u32 = 0xff55;
const PAGE_DOWN: u32 = 0xff56;
/// Both Alt keys and both Meta keys, which often share the Alt modifier.
const ALT_KEYS: [u32; 4] = [0xffe9, 0xffea, 0xffe7, 0xffe8];

const SUPER_KEYS: [u32; 2] = [0xffeb, 0xffec];

const ALT: ModMask = ModMask::M1;
const SUPER: ModMask = ModMask::M4;
/// Caps Lock and Num Lock must not disable shortcuts.
const LOCKS: [ModMask; 2] = [ModMask::LOCK, ModMask::M2];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Switch {
        kind: Switch,
        forward: bool,
    },
    /// Show all windows.
    Overview,
    /// Choose which monitors show what.
    Project,
    /// Search everywhere.
    Finder,
    /// Show the desktop, or the windows again.
    Desktop,
    MinimizeAll,
    MinimizeOthers,
    RestoreAll,
    LockScreen,
    Close,
    /// Volume and lights. The panel does it.
    Adjust(Adjust),
    /// To a part of the screen, over all of it, or out of sight.
    Snap(Direction),
    ToggleFullscreen,
    Workspace(usize),
    SendToWorkspace(usize),
    /// The workspace before or after this one.
    Beside {
        forward: bool,
        /// The active window comes along.
        carry: bool,
    },
}

/// What a key does while windows are being switched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Tab,
    Left,
    Right,
    Up,
    Down,
    Accept,
    Cancel,
}

const STEPS: [(u32, Step); 7] = [
    (TAB, Step::Tab),
    (LEFT, Step::Left),
    (RIGHT, Step::Right),
    (UP, Step::Up),
    (DOWN, Step::Down),
    (ENTER, Step::Accept),
    (ESCAPE, Step::Cancel),
];

/// Documented in `OnerOS-DE-docs/docs/WINDOW-MANAGER.md`.
fn shortcuts(workspaces: usize) -> Vec<(ModMask, u32, Action)> {
    let mut list = vec![
        (ALT | ModMask::CONTROL, TAB, Action::Overview),
        (ALT | SUPER, TAB, Action::Overview),
        (ALT, F4, Action::Close),
        (SUPER, u32::from(b'l'), Action::LockScreen),
        (SUPER, LEFT, Action::Snap(Direction::Left)),
        (SUPER, RIGHT, Action::Snap(Direction::Right)),
        (SUPER, UP, Action::Snap(Direction::Up)),
        (SUPER, DOWN, Action::Snap(Direction::Down)),
        (SUPER, u32::from(b'f'), Action::ToggleFullscreen),
        (SUPER, u32::from(b'd'), Action::Desktop),
        (SUPER, u32::from(b'm'), Action::MinimizeAll),
        (SUPER, HOME, Action::MinimizeOthers),
        (SUPER | ModMask::SHIFT, u32::from(b'm'), Action::RestoreAll),
        (SUPER, u32::from(b'p'), Action::Project),
        (SUPER, u32::from(b's'), Action::Finder),
    ];
    for (held, kind) in [(ALT, Switch::Applications), (SUPER, Switch::Windows)] {
        for (modifiers, forward) in [(held, true), (held | ModMask::SHIFT, false)] {
            list.push((modifiers, TAB, Action::Switch { kind, forward }));
        }
    }
    for (key, forward) in [(PAGE_UP, false), (PAGE_DOWN, true)] {
        for (modifiers, carry) in [(SUPER, false), (SUPER | ModMask::SHIFT, true)] {
            list.push((modifiers, key, Action::Beside { forward, carry }));
        }
    }
    for (key, adjust) in adjust::KEYS {
        list.push((ModMask::from(0_u16), key, Action::Adjust(adjust)));
    }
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
    steps: Vec<(Keycode, Step)>,
    alt: Vec<Keycode>,
    super_: Vec<Keycode>,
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
            steps: STEPS
                .into_iter()
                .flat_map(|(key, step)| keycodes(key).into_iter().map(move |code| (code, step)))
                .collect(),
            super_: SUPER_KEYS.iter().flat_map(|&k| keycodes(k)).collect(),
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
            oneros_core::note!("oneros-wm: {action:?}: shortcut is taken by another program");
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

    pub fn step(&self, code: Keycode) -> Option<Step> {
        let found = self.steps.iter().find(|(key, _)| *key == code);
        found.map(|(_, step)| *step)
    }

    /// Whether this key has to stay pressed during this kind of switch.
    pub fn holds(&self, kind: Switch, code: Keycode) -> bool {
        match kind {
            Switch::Applications => self.alt.contains(&code),
            Switch::Windows => self.super_.contains(&code),
        }
    }
}
