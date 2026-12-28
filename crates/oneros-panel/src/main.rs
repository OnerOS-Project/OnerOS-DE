//! The shell of OnerOS DE: top panel, dock and start menu.
//!
//! Usage: oneros-panel [--scale N] [--appearance FILE] [--open displays]
//!
//! Only X11 is supported so far. See `OnerOS-DE-docs/docs/PANEL-AND-DOCK.md`.

mod agenda;
mod apps;
mod bluetooth;
mod calendar;
mod capture;
mod categories;
mod context;
mod desktop;
mod devices;
mod dock;
mod files;
mod finder;
mod inbox;
mod leave;
mod menu;
mod naming;
mod notices;
mod offer;
mod osd;
mod overview;
mod player;
mod post;
mod preferences;
mod previews;
mod project;
mod quick;
mod screens;
mod search;
mod service;
mod sound;
mod switcher;
mod system;
mod tray;
mod usage;
mod view;
mod windows;
mod x11;
mod xsettings;

use std::process::ExitCode;

use nix::unistd::Pid;
use oneros_core::settings;
use oneros_x11::Result;

const USAGE: &str = "usage: oneros-panel [--scale N] [--appearance FILE] [--open displays]";

fn arguments() -> Result<x11::Options> {
    let mut options = x11::Options::default();
    let mut arguments = std::env::args_os().skip(1);
    while let Some(name) = arguments.next() {
        let value = arguments.next().ok_or(USAGE)?;
        match name.to_str() {
            Some("--scale") => {
                let scale = value.to_str().and_then(|v| v.parse().ok());
                let scale = scale.filter(|v| (1.0..=4.0).contains(v));
                options.scale = Some(scale.ok_or("--scale is a number from 1 to 4")?);
            }
            Some("--appearance") => options.settings = Some(value.into()),
            Some("--open") if value == "displays" => options.displays = true,
            _ => return Err(USAGE.into()),
        }
    }
    options.settings = options.settings.or_else(settings::appearance_file);
    options.session = session();
    Ok(options)
}

/// The session manager, if it is our parent. Its process id comes with the
/// environment, which programs further down inherit as well.
fn session() -> Option<Pid> {
    let named = std::env::var("ONEROS_SESSION_PID").ok()?.parse().ok()?;
    let parent = Pid::parent();
    (parent == Pid::from_raw(named)).then_some(parent)
}

fn run() -> Result<()> {
    x11::run(arguments()?)
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            oneros_core::note!("oneros-panel: {error}");
            ExitCode::FAILURE
        }
    }
}
