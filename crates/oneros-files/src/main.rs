//! The file manager. See `OnerOS-DE-docs/docs/APPLICATIONS.md`.

mod browser;
mod cache;
mod draw;
mod drives;
mod image;
mod job;
mod kept;
mod listing;
mod ops;
mod places;
mod tab;
mod thumbs;
mod trash;

use std::path::PathBuf;
use std::process::ExitCode;

use oneros_core::folders::{from_uri, home};
use oneros_x11::Result;
use oneros_x11::app::{self, Frame};

const FRAME: Frame = Frame {
    name: "oneros-files",
    size: (1080.0, 640.0),
    least: (640.0, 360.0),
    dialog: false,
};

fn start() -> Result<PathBuf> {
    let mut arguments = std::env::args_os().skip(1);
    let (first, None) = (arguments.next(), arguments.next()) else {
        return Err("usage: oneros-files [FOLDER]".into());
    };
    let Some(first) = first else {
        return Ok(home()?);
    };
    let path = first
        .to_str()
        .and_then(from_uri)
        .unwrap_or_else(|| first.into());
    Ok(std::path::absolute(path)?)
}

fn main() -> ExitCode {
    let result = start().and_then(|path| {
        let mut browser = browser::Browser::new(path)?;
        if let Some(kept) = kept::path() {
            browser.remember(kept);
        }
        app::run(&mut browser, &FRAME)
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            oneros_core::note!("oneros-files: {error}");
            ExitCode::FAILURE
        }
    }
}
