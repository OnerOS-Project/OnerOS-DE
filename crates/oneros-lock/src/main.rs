//! Locks the screen. See `OnerOS-DE-docs/docs/LOCK-SCREEN.md`.
//!
//! The program that is started is the guard: it covers the screen and holds the
//! keyboard. It starts itself again in two other roles, the face, which draws
//! and takes the password, and for each attempt a check, which asks PAM.

mod check;
mod face;
mod guard;
mod view;
mod wire;

use std::process::ExitCode;

use nix::sys::resource::{Resource, setrlimit};

const USAGE: &str = "usage: oneros-lock [--preview] [--saver | --tell]";
/// The password in a preview.
pub const PREVIEW: &str = "oneros";

/// Keep passwords out of core files and away from debuggers.
fn harden() {
    if let Err(error) = nix::sys::prctl::set_dumpable(false) {
        oneros_core::note!("oneros-lock: cannot protect the memory: {error}");
    }
    if let Err(error) = setrlimit(Resource::RLIMIT_CORE, 0, 0) {
        oneros_core::note!("oneros-lock: cannot turn off core files: {error}");
    }
}

fn main() -> ExitCode {
    let mut arguments: Vec<String> = std::env::args().skip(1).collect();
    let mut flag = |name: &str| {
        let before = arguments.len();
        arguments.retain(|argument| argument != name);
        arguments.len() < before
    };
    let preview = flag("--preview");
    // Opens without a password, until it is told to lock.
    let saver = flag("--saver");
    // Writes "locked" once the screen is.
    let tell = flag("--tell");
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    harden();
    let result = match words[..] {
        [] => guard::run(preview, saver, tell),
        // Internal.
        ["face", cover] => match cover.parse() {
            Ok(cover) => face::run(cover, preview, saver),
            Err(_) => Err(USAGE.into()),
        },
        ["check"] => return check::run(preview),
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            oneros_core::note!("oneros-lock: {error}");
            ExitCode::FAILURE
        }
    }
}
