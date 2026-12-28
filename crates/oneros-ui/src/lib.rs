//! What the programs of the shell have in common, whatever display server they
//! run on: colours, places, keys, timers, dates and simple controls. Windows,
//! popups and the keyboard of X11 are in `oneros-x11`.

mod app;
pub mod clock;
pub mod controls;
mod editing;
mod key;
pub mod kind;
pub mod look;
pub mod parts;
mod text;
mod timer;

pub use app::{App, Button, Clip, Held, Input, Pointer, Request};
pub use editing::{Editing, Fields, Outcome};
pub use key::Key;
pub use look::{Look, Place};
pub use text::Text;
pub use timer::{due, timeout};
