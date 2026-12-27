//! Types shared by OnerOS DE components.
//!
//! Nothing here may depend on Wayland or X11.

pub mod color;

/// Version of the OnerOS DE workspace.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
