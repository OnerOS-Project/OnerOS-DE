//! Runs the program that writes a log and collects what it writes.

use std::io::{self, ErrorKind, Read};
use std::os::fd::{AsFd, BorrowedFd};
use std::process::{Child, ChildStderr, ChildStdout, Command, Stdio};

use nix::fcntl::{FcntlArg, OFlag, fcntl};

use crate::record::{Format, Parser, Record};

/// Bytes that are read at once, so that a flood does not stop the window.
const AT_ONCE: usize = 1024 * 1024;
const MOST_COMPLAINTS: usize = 4096;

pub struct Reader {
    child: Child,
    output: Option<ChildStdout>,
    errors: Option<ChildStderr>,
    parser: Parser,
    /// What the program complained about.
    pub complaints: String,
}

/// Data that are there now, and whether more can come.
fn read(from: &mut impl Read, most: usize) -> (Vec<u8>, bool) {
    let mut data = Vec::new();
    let mut part = [0; 16 * 1024];
    while data.len() < most {
        match from.read(&mut part) {
            Ok(0) => return (data, false),
            Ok(count) => data.extend_from_slice(&part[..count]),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return (data, error.kind() == ErrorKind::WouldBlock),
        }
    }
    (data, true)
}

fn without_waiting(source: &impl AsFd) -> io::Result<()> {
    fcntl(source, FcntlArg::F_SETFL(OFlag::O_NONBLOCK))?;
    Ok(())
}

impl Reader {
    pub fn start(words: &[String], format: Format) -> io::Result<Self> {
        let (program, arguments) = words.split_first().ok_or(ErrorKind::InvalidInput)?;
        let mut child = Command::new(program)
            .args(arguments)
            // We look for words in its complaints.
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let (output, errors) = (child.stdout.take(), child.stderr.take());
        let reader = Self {
            child,
            output,
            errors,
            parser: Parser::new(format),
            complaints: String::new(),
        };
        if let (Some(output), Some(errors)) = (&reader.output, &reader.errors) {
            without_waiting(output)?;
            without_waiting(errors)?;
        }
        Ok(reader)
    }

    pub fn sources(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        let output = self.output.iter().map(AsFd::as_fd);
        output.chain(self.errors.iter().map(AsFd::as_fd))
    }

    pub fn has_ended(&self) -> bool {
        self.output.is_none()
    }

    /// New entries.
    pub fn read(&mut self) -> Vec<Record> {
        if let Some(errors) = &mut self.errors {
            let (data, more) = read(errors, MOST_COMPLAINTS);
            if self.complaints.len() < MOST_COMPLAINTS {
                self.complaints += &String::from_utf8_lossy(&data);
            }
            if !more {
                self.errors = None;
            }
        }
        let Some(output) = &mut self.output else {
            return Vec::new();
        };
        let (data, more) = read(output, AT_ONCE);
        let records = self.parser.feed(&data);
        if !more || records.is_err() {
            // Closing it also ends a program that writes on.
            self.output = None;
        }
        records.unwrap_or_else(|_| {
            self.complaints += "damaged data";
            Vec::new()
        })
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        // Fails if it has ended.
        self.child.kill().ok();
        self.child.wait().ok();
    }
}
