//! OnerOS DE session manager.
//!
//! Runs the components listed in a session file, restarts them after failures
//! within limits, and stops them in order. The contract is described in
//! `OnerOS-DE-docs/docs/SESSION.md`.

mod config;
mod policy;
mod sleep;
mod supervisor;

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use supervisor::Supervisor;

const USAGE: &str = "usage: oneros-session [--check] [--log-dir DIR] FILE
       oneros-session --version";

struct Options {
    file: PathBuf,
    log_dir: Option<PathBuf>,
    check: bool,
}

fn parse_args(mut args: impl Iterator<Item = OsString>) -> Option<Options> {
    let (mut file, mut log_dir, mut check) = (None, None, false);
    while let Some(arg) = args.next() {
        if arg == "--check" {
            check = true;
        } else if arg == "--log-dir" {
            log_dir = Some(PathBuf::from(args.next()?));
        } else if arg.as_encoded_bytes().starts_with(b"-") || file.is_some() {
            return None;
        } else {
            file = Some(PathBuf::from(arg));
        }
    }
    Some(Options {
        file: file?,
        log_dir,
        check,
    })
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args == ["--version"] {
        println!("oneros-session {}", oneros_core::VERSION);
        return ExitCode::SUCCESS;
    }
    let Some(options) = parse_args(args.into_iter()) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let components = match config::load(&options.file) {
        Ok(components) => components,
        Err(e) => {
            oneros_core::note!("oneros-session: {}: {e}", options.file.display());
            return ExitCode::from(2);
        }
    };
    if options.check {
        println!("{} components", components.len());
        return ExitCode::SUCCESS;
    }
    match Supervisor::new(components, options.log_dir).and_then(Supervisor::run) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            oneros_core::note!("oneros-session: {e}");
            ExitCode::FAILURE
        }
    }
}
