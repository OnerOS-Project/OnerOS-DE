//! What the programs of the shell have in common, whatever display server they
//! run on: colours, places, keys, timers, dates and simple controls. Windows,
//! popups and the keyboard of X11 are in `oneros-x11`.

pub mod clock;
pub mod controls;
mod key;
pub mod look;
mod timer;

pub use key::Key;
pub use look::{Look, Place};
pub use timer::{due, timeout};
