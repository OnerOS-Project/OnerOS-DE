//! X11 window manager of OnerOS DE.
//!
//! What it does and its limits: `OnerOS-DE-docs/docs/WINDOW-MANAGER.md`.

mod frame;
mod keys;
mod props;
mod wm;

use std::process::ExitCode;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn main() -> ExitCode {
    if let Some(argument) = std::env::args().nth(1) {
        if argument == "--version" {
            println!("oneros-wm {}", oneros_core::VERSION);
            return ExitCode::SUCCESS;
        }
        eprintln!("usage: oneros-wm [--version]");
        return ExitCode::from(2);
    }
    match wm::Wm::new().and_then(wm::Wm::run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("oneros-wm: {error}");
            ExitCode::FAILURE
        }
    }
}
