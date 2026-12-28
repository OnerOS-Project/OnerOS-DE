//! The shell of OnerOS DE: top panel, dock and start menu.
//!
//! Usage: oneros-panel [--scale N] [--appearance FILE]
//!
//! Only X11 is supported so far. See `OnerOS-DE-docs/docs/PANEL-AND-DOCK.md`.

mod agenda;
mod apps;
mod calendar;
mod capture;
mod categories;
mod clock;
mod context;
mod desktop;
mod dock;
mod face;
mod files;
mod finder;
mod leave;
mod look;
mod menu;
mod offer;
mod overview;
mod pictures;
mod preferences;
mod previews;
mod quick;
mod search;
mod switcher;
mod system;
mod view;
mod windows;
mod x11;
mod xsettings;

use std::path::PathBuf;
use std::process::ExitCode;

use nix::unistd::Pid;
use oneros_core::settings;
use oneros_x11::Result;

const USAGE: &str = "usage: oneros-panel [--scale N] [--appearance FILE]";

fn arguments() -> Result<(f32, Option<PathBuf>)> {
    let (mut scale, mut appearance) = (1.0, None);
    let mut arguments = std::env::args_os().skip(1);
    while let Some(name) = arguments.next() {
        let value = arguments.next().ok_or(USAGE)?;
        match name.to_str() {
            Some("--scale") => {
                scale = value
                    .to_str()
                    .and_then(|v| v.parse().ok())
                    .filter(|v| (1.0..=4.0).contains(v))
                    .ok_or("--scale is a number from 1 to 4")?;
            }
            Some("--appearance") => appearance = Some(value.into()),
            _ => return Err(USAGE.into()),
        }
    }
    Ok((scale, appearance))
}

/// The session manager, if it is our parent. Its process id comes with the
/// environment, which programs further down inherit as well.
fn session() -> Option<Pid> {
    let named = std::env::var("ONEROS_SESSION_PID").ok()?.parse().ok()?;
    let parent = Pid::parent();
    (parent == Pid::from_raw(named)).then_some(parent)
}

fn run() -> Result<()> {
    let (scale, file) = arguments()?;
    x11::run(scale, file.or_else(settings::appearance_file), session())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("oneros-panel: {error}");
            ExitCode::FAILURE
        }
    }
}
