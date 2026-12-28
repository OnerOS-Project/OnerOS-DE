//! Locks the screen before the computer sleeps. logind announces sleep over
//! D-Bus and waits for those who hold a delay, at most five seconds by default.
//!
//! This runs on a thread of its own: whatever the bus does, components are
//! still looked after.

use std::fs::File;
use std::io::Read as _;
use std::os::fd::{AsFd, AsRawFd as _, FromRawFd as _, OwnedFd};
use std::os::unix::process::CommandExt as _;
use std::process::{Command, Stdio};
use std::time::Duration;

use nix::fcntl::{FcntlArg, FdFlag, fcntl};
use nix::poll::{PollFd, PollFlags, poll};
use nix::sys::signal::SigSet;
use oneros_core::{lock, settings};
use rustbus::connection::Timeout;
use rustbus::wire::UnixFd;
use rustbus::{MessageBuilder, RpcConn};

const LOGIND: &str = "org.freedesktop.login1";
const PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const RULE: &str = "type='signal',sender='org.freedesktop.login1',\
     interface='org.freedesktop.login1.Manager',member='PrepareForSleep'";
/// Lets tests announce sleep on the private bus of a nested session.
const TEST: &str = "ONEROS_SLEEP_TEST";
const ANSWER: Timeout = Timeout::Duration(Duration::from_secs(5));
/// Shorter than what logind grants.
const LOCKING: u16 = 4000;
const AGAIN: Duration = Duration::from_secs(30);
/// Connections in a row that failed before we give up.
const MOST_FAILURES: u32 = 5;

type Error = Box<dyn std::error::Error + Send + Sync>;

fn note(message: impl std::fmt::Display) {
    oneros_core::note!("oneros-session: sleep: {message}");
}

/// Sleep of the real computer is none of a nested session's business.
pub fn start() {
    let test = std::env::var_os(TEST).is_some();
    if lock::is_nested() && !test {
        return;
    }
    let watch = move || {
        for _ in 0..MOST_FAILURES {
            match watch(test) {
                Ok(()) => return,
                Err(error) => note(error),
            }
            std::thread::sleep(AGAIN);
        }
        note("giving up; the screen is NOT locked before sleep");
    };
    let thread = std::thread::Builder::new().name("sleep".to_owned());
    if let Err(error) = thread.spawn(watch) {
        note(error);
    }
}

/// Our children must not get it: a delay lasts until everyone has closed it.
fn keep_private(file: impl AsFd) -> nix::Result<()> {
    fcntl(file, FcntlArg::F_SETFD(FdFlag::FD_CLOEXEC)).map(drop)
}

struct Bus {
    conn: RpcConn,
}

impl Bus {
    fn call(
        &mut self,
        message: &mut rustbus::message_builder::MarshalledMessage,
    ) -> Result<rustbus::message_builder::MarshalledMessage, Error> {
        let sent = self.conn.send_message(message)?;
        let serial = sent.write_all().map_err(|(_, error)| error)?;
        let answer = self.conn.wait_response(serial, ANSWER)?;
        if matches!(answer.typ, rustbus::MessageType::Error) {
            let name = answer.dynheader.error_name.unwrap_or_default();
            return Err(format!("the bus answers {name}").into());
        }
        Ok(answer)
    }

    /// As long as the result is open, sleep waits for us.
    fn delay(&mut self) -> Result<OwnedFd, Error> {
        let mut call = MessageBuilder::new()
            .call("Inhibit")
            .on(PATH)
            .with_interface(MANAGER)
            .at(LOGIND)
            .build();
        call.body
            .push_param4("sleep", "OnerOS", "Blokada ekranu", "delay")?;
        let answer = self.call(&mut call)?;
        let file: UnixFd = answer.body.parser().get()?;
        let file = file.take_raw_fd().ok_or("no file from logind")?;
        // SAFETY: the descriptor came with this message, and taking it out of
        // the message leaves us as its only owner.
        let file = unsafe { OwnedFd::from_raw_fd(file) };
        keep_private(&file)?;
        Ok(file)
    }
}

/// Returns if there is no logind to listen to.
fn watch(test: bool) -> Result<(), Error> {
    let connected = if test {
        RpcConn::session_conn(ANSWER)
    } else {
        RpcConn::system_conn(ANSWER)
    };
    let conn = match connected {
        Ok(conn) => conn,
        Err(rustbus::connection::Error::PathDoesNotExist(path)) => {
            note(format!("no {path}; the screen is NOT locked before sleep"));
            return Ok(());
        }
        Err(error) => return Err(error.into()),
    };
    // SAFETY: the connection outlives this borrow.
    let socket = unsafe { std::os::fd::BorrowedFd::borrow_raw(conn.conn().as_raw_fd()) };
    keep_private(socket)?;
    let mut bus = Bus { conn };
    bus.call(&mut rustbus::standard_messages::add_match(RULE))?;
    let mut delay = Some(bus.delay()?);
    let mut open = false;
    loop {
        let signal = bus.conn.wait_signal(Timeout::Infinite)?;
        let header = &signal.dynheader;
        if header.member.as_deref() != Some("PrepareForSleep")
            || header.interface.as_deref() != Some(MANAGER)
        {
            continue;
        }
        if signal.body.parser().get::<bool>()? {
            open = settings::appearance("oneros-session", None).lock_on_sleep && !locked();
            // Sleep cannot be refused, only delayed.
            delay = None;
        } else {
            if std::mem::take(&mut open) && !locked() {
                note("the screen is still NOT locked");
            }
            if delay.is_none() {
                delay = Some(bus.delay()?);
            }
        }
    }
}

/// Lock, and wait until nothing can be seen any more.
fn locked() -> bool {
    match lock_screen() {
        Ok(()) => {
            note("locked");
            true
        }
        Err(error) => {
            note(format!("the screen is NOT locked: {error}"));
            false
        }
    }
}

fn lock_screen() -> Result<(), Error> {
    let words = lock::command()?;
    // Our own number is not in our environment.
    let session = (!lock::is_nested())
        .then(|| ["--session".to_owned(), std::process::id().to_string()])
        .into_iter()
        .flatten();
    let mut command = Command::new(&words[0]);
    command
        .args(&words[1..])
        .args(session)
        .arg("--tell")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .process_group(0);
    // SAFETY: as in the supervisor: one async-signal-safe call between fork and
    // exec, without allocations or locks.
    unsafe {
        command.pre_exec(|| Ok(SigSet::empty().thread_set_mask()?));
    }
    let mut child = command.spawn()?;
    let output = child.stdout.take();
    // It ends when the screen is unlocked.
    std::thread::spawn(move || child.wait());
    let mut output = File::from(OwnedFd::from(output.ok_or("no output")?));
    let mut sources = [PollFd::new(output.as_fd(), PollFlags::POLLIN)];
    if poll(&mut sources, LOCKING)? == 0 {
        return Err("it takes too long".into());
    }
    let mut text = [0; 16];
    let length = output.read(&mut text)?;
    if text[..length].starts_with(b"locked") {
        Ok(())
    } else {
        Err("oneros-lock failed".into())
    }
}
