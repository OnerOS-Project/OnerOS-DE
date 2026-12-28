//! The task manager. See `OnerOS-DE-docs/docs/APPLICATIONS.md`.

mod draw;
mod manager;
mod names;
mod process;
mod resources;
mod rows;
mod widths;

use std::process::ExitCode;

use oneros_x11::app::{self, Frame};

const FRAME: Frame = Frame {
    name: "oneros-tasks",
    size: (1080.0, 660.0),
    least: (640.0, 420.0),
    dialog: false,
};

fn main() -> ExitCode {
    if std::env::args_os().len() > 1 {
        eprintln!("usage: oneros-tasks");
        return ExitCode::FAILURE;
    }
    match app::run(&mut manager::Manager::new(), &FRAME) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            oneros_core::note!("oneros-tasks: {error}");
            ExitCode::FAILURE
        }
    }
}
