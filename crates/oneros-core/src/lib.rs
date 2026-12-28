//! Types shared by OnerOS DE components.
//!
//! Nothing here may depend on Wayland or X11.

pub mod adjust;
pub mod appearance;
pub mod battery;
pub mod bus;
pub mod color;
pub mod desktop;
pub mod displays;
pub mod entry;
pub mod folders;
pub mod geometry;
pub mod lock;
pub mod log;
pub mod mime;
pub mod programs;
pub mod settings;
pub mod snap;
pub mod timing;
pub mod toolkit;

/// Another program of ours, which is installed beside the running one.
pub fn program(name: &str) -> Option<String> {
    let path = std::env::current_exe().ok()?.parent()?.join(name);
    path.is_file()
        .then(|| path.into_os_string().into_string().ok())?
}

/// Version of the OnerOS DE workspace.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
