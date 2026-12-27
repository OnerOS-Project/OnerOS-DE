//! OnerOS DE session manager.
//!
//! Placeholder: it starts no components yet, and fails rather than pretend to.

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    match (args.next(), args.next()) {
        (None, _) => {
            eprintln!("oneros-session: starting a session is not implemented yet");
            ExitCode::FAILURE
        }
        (Some(arg), None) if arg == "--version" => {
            println!("oneros-session {}", oneros_core::VERSION);
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("usage: oneros-session [--version]");
            ExitCode::from(2)
        }
    }
}
