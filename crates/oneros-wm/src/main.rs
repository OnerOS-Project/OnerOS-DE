//! X11 window manager of OnerOS DE.
//!
//! What it does and its limits: `OnerOS-DE-docs/docs/WINDOW-MANAGER.md`.

mod frame;
mod keys;
mod props;
mod wm;

use std::process::ExitCode;

use oneros_core::settings;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn main() -> ExitCode {
    let mut arguments = std::env::args_os().skip(1);
    let file = match (arguments.next(), arguments.next(), arguments.next()) {
        (None, ..) => None,
        (Some(name), None, _) if name == "--version" => {
            println!("oneros-wm {}", oneros_core::VERSION);
            return ExitCode::SUCCESS;
        }
        (Some(name), Some(file), None) if name == "--appearance" => Some(file.into()),
        _ => {
            eprintln!("usage: oneros-wm [--version | --appearance FILE]");
            return ExitCode::from(2);
        }
    };
    let accent = settings::appearance("oneros-wm", file).accent();
    match wm::Wm::new(accent).and_then(wm::Wm::run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("oneros-wm: {error}");
            ExitCode::FAILURE
        }
    }
}
