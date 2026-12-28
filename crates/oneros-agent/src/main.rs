//! Asks for a password when something needs the rights of the administrator:
//! the authentication agent of polkit. See `OnerOS-DE-docs/docs/SESSION.md`.
//!
//! One process waits on the bus and draws nothing. For each request it starts
//! itself again with a window, and only that one ever sees a password.

mod bus;
mod dialog;
mod helper;
mod request;

use std::io::{Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

use nix::sys::resource::{Resource, setrlimit};
use oneros_x11::Result;
use oneros_x11::app::{self, Frame};

use dialog::Dialog;
use helper::Helper;
use request::Request;

const USAGE: &str = "usage: oneros-agent [--preview]";
/// The password in a preview.
const PREVIEW: &str = "oneros";
/// Codes of the process with the window.
pub const CANCELLED: u8 = 1;
pub const FAILED: u8 = 2;

const FRAME: Frame = Frame {
    name: "oneros-agent",
    size: dialog::SIZE,
    least: dialog::SIZE,
    dialog: true,
};

/// Keep passwords out of core files and away from debuggers.
fn harden() {
    if let Err(error) = nix::sys::prctl::set_dumpable(false) {
        oneros_core::note!("oneros-agent: cannot protect the memory: {error}");
    }
    if let Err(error) = setrlimit(Resource::RLIMIT_CORE, 0, 0) {
        oneros_core::note!("oneros-agent: cannot turn off core files: {error}");
    }
}

/// A request from the process on the bus.
fn read() -> Result<Request> {
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text)?;
    Request::decode(&text).ok_or_else(|| "a broken request".into())
}

fn sample() -> Request {
    Request {
        action: "org.freedesktop.udisks2.filesystem-mount-system".to_owned(),
        message: "Aby zamontować dysk Kopia (/dev/sdb1), wymagane jest uwierzytelnienie."
            .to_owned(),
        asker: Some(std::process::id()),
        cookie: String::new(),
        users: vec![nix::unistd::getuid().as_raw(), 0],
    }
}

/// Stands in for the helper of polkit; the password is known to everyone.
fn pretend(_: &str, _: &str) -> std::io::Result<Helper> {
    let (ours, mut theirs) = UnixStream::pair()?;
    std::thread::spawn(move || {
        theirs.write_all(b"PAM_PROMPT_ECHO_OFF Password: \n").ok()?;
        let mut answer = [0; 512];
        let count = theirs.read(&mut answer).ok()?;
        // PAM also takes its time.
        std::thread::sleep(std::time::Duration::from_millis(700));
        let right = answer[..count].strip_suffix(b"\n") == Some(PREVIEW.as_bytes());
        let end: &[u8] = if right { b"SUCCESS\n" } else { b"FAILURE\n" };
        theirs.write_all(end).ok()
    });
    Helper::new(ours, "")
}

fn ask(mut dialog: Dialog) -> Result<ExitCode> {
    app::run(&mut dialog, &FRAME)?;
    Ok(match dialog.outcome() {
        Some(true) => ExitCode::SUCCESS,
        Some(false) => ExitCode::from(FAILED),
        None => ExitCode::from(CANCELLED),
    })
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let result = match words[..] {
        [] => bus::run().map(|()| ExitCode::SUCCESS),
        ["--preview"] => ask(Dialog::new(sample(), pretend)),
        // Internal.
        ["ask"] => {
            harden();
            read().and_then(|request| ask(Dialog::new(request, Helper::start)))
        }
        _ => Err(USAGE.into()),
    };
    result.unwrap_or_else(|error| {
        oneros_core::note!("oneros-agent: {error}");
        ExitCode::from(FAILED)
    })
}
