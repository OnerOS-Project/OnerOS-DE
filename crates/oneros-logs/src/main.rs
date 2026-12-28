//! The log viewer. See `OnerOS-DE-docs/docs/APPLICATIONS.md`.

mod draw;
mod reader;
mod record;
mod source;
mod viewer;

use std::process::ExitCode;

use oneros_x11::app::{self, Frame};

const FRAME: Frame = Frame {
    name: "oneros-logs",
    size: (1080.0, 640.0),
    least: (640.0, 360.0),
    dialog: false,
};

fn main() -> ExitCode {
    if std::env::args_os().len() > 1 {
        eprintln!("usage: oneros-logs");
        return ExitCode::FAILURE;
    }
    match app::run(&mut viewer::Viewer::new(source::all()), &FRAME) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            oneros_core::note!("oneros-logs: {error}");
            ExitCode::FAILURE
        }
    }
}
