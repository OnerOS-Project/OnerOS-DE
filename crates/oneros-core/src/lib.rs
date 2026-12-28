//! Types shared by OnerOS DE components.
//!
//! Nothing here may depend on Wayland or X11.

pub mod appearance;
pub mod battery;
pub mod color;
pub mod desktop;
pub mod entry;
pub mod geometry;
pub mod lock;
pub mod settings;
pub mod snap;
pub mod toolkit;

/// Version of the OnerOS DE workspace.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
