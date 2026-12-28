//! Talks to the helper of polkit, which runs as root, checks the password with
//! PAM and tells polkit. What it says comes in lines.

use std::io::{self, ErrorKind, Read as _, Write as _};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};

use zeroize::Zeroizing;

/// Started by systemd, since polkit 127.
const SOCKET: &str = "/run/polkit/agent-helper.socket";
/// Before that, and without systemd, a program that gains its rights by itself.
const PROGRAMS: [&str; 5] = [
    "/run/wrappers/bin/polkit-agent-helper-1",
    "/usr/lib/polkit-1/polkit-agent-helper-1",
    "/usr/libexec/polkit-agent-helper-1",
    "/usr/libexec/polkit-1/polkit-agent-helper-1",
    "/usr/lib/policykit-1/polkit-agent-helper-1",
];
/// A socket to use instead, for tests in a nested session.
pub const TEST: &str = "ONEROS_AGENT_TEST";
/// More than any sensible line.
const MOST: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// An answer is wanted, which may be seen or not.
    Prompt {
        seen: bool,
        text: String,
    },
    /// Something to tell people.
    Note(String),
    Ended(bool),
}

pub struct Helper {
    stream: UnixStream,
    received: Vec<u8>,
    ended: bool,
}

impl Helper {
    /// Begin to check this user.
    pub fn start(user: &str, cookie: &str) -> io::Result<Self> {
        if user.contains('\n') || cookie.contains('\n') {
            return Err(ErrorKind::InvalidInput.into());
        }
        let test = std::env::var_os(TEST).filter(|_| oneros_core::lock::is_nested());
        let socket = test.as_deref().map_or(Path::new(SOCKET), Path::new);
        match UnixStream::connect(socket) {
            Ok(stream) => Self::new(stream, &format!("{user}\n{cookie}\n")),
            Err(error) if test.is_some() => Err(error),
            Err(error) => {
                let program = PROGRAMS.into_iter().find(|path| Path::new(path).exists());
                let (ours, theirs) = UnixStream::pair()?;
                Command::new(program.ok_or(error)?)
                    .arg(user)
                    .stdin(Stdio::from(OwnedFd::from(theirs.try_clone()?)))
                    .stdout(Stdio::from(OwnedFd::from(theirs)))
                    .spawn()?;
                Self::new(ours, &format!("{cookie}\n"))
            }
        }
    }

    /// `first` is what the other side wants to know before it begins.
    pub fn new(mut stream: UnixStream, first: &str) -> io::Result<Self> {
        stream.write_all(first.as_bytes())?;
        stream.set_nonblocking(true)?;
        Ok(Self {
            stream,
            received: Vec::new(),
            ended: false,
        })
    }

    pub fn source(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }

    pub fn answer(&mut self, text: &str) -> io::Result<()> {
        // In one piece, and no copy stays behind.
        let mut line = Zeroizing::new(String::with_capacity(text.len() + 1));
        line.push_str(text);
        line.push('\n');
        self.stream.write_all(line.as_bytes())
    }

    /// Everything that was said since the last time.
    pub fn hear(&mut self) -> Vec<Event> {
        let mut over = false;
        let mut buffer = [0; 1024];
        while self.received.len() < MOST {
            match self.stream.read(&mut buffer) {
                Ok(0) => over = true,
                Ok(count) => {
                    self.received.extend_from_slice(&buffer[..count]);
                    continue;
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) => over = error.kind() != ErrorKind::WouldBlock,
            }
            break;
        }
        let mut events = Vec::new();
        while let Some(end) = self.received.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = self.received.drain(..=end).collect();
            events.extend(understand(&line[..end]));
        }
        over |= self.received.len() >= MOST;
        self.ended |= events.iter().any(|event| matches!(event, Event::Ended(_)));
        if over && !self.ended {
            self.ended = true;
            events.push(Event::Ended(false));
        }
        events
    }
}

fn understand(line: &[u8]) -> Option<Event> {
    let line = unescape(line);
    let (word, text) = line.split_once(' ').unwrap_or((&line, ""));
    let text = text.trim().to_owned();
    match word {
        "PAM_PROMPT_ECHO_OFF" => Some(Event::Prompt { seen: false, text }),
        "PAM_PROMPT_ECHO_ON" => Some(Event::Prompt { seen: true, text }),
        "PAM_ERROR_MSG" | "PAM_TEXT_INFO" => Some(Event::Note(text)),
        "SUCCESS" => Some(Event::Ended(true)),
        "FAILURE" => Some(Event::Ended(false)),
        _ => None,
    }
}

/// Undo what `g_strescape` does, such as `\n` and `\305`.
fn unescape(line: &[u8]) -> String {
    let mut bytes = Vec::with_capacity(line.len());
    let mut rest = line;
    while let [first, after @ ..] = rest {
        rest = after;
        if *first != b'\\' {
            bytes.push(*first);
            continue;
        }
        let digits = after.iter().take(3);
        let digits = digits.take_while(|byte| (b'0'..=b'7').contains(byte));
        let count = digits.count();
        if count > 0 {
            let value = after[..count]
                .iter()
                .fold(0_u32, |value, digit| value * 8 + u32::from(digit - b'0'));
            bytes.push(value as u8);
            rest = &after[count..];
        } else if let [letter, after @ ..] = after {
            bytes.push(match letter {
                b'n' | b'r' | b't' | b'v' | b'b' | b'f' => b' ',
                other => *other,
            });
            rest = after;
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_understood() {
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        let mut helper = Helper::new(ours, "anna\n7-abc\n").unwrap();
        let mut first = [0; 11];
        theirs.read_exact(&mut first).unwrap();
        assert_eq!(&first, b"anna\n7-abc\n");
        assert_eq!(helper.hear(), []);

        // In pieces, with a letter of two bytes, and something unknown.
        theirs.write_all(b"PAM_PROMPT_ECHO_OFF Has\\305").unwrap();
        assert_eq!(helper.hear(), []);
        theirs
            .write_all(b"\\202o: \nHELLO\nPAM_TEXT_INFO a\\nb \\\"c\\\"\n")
            .unwrap();
        let text = "Hasło:".to_owned();
        let prompt = Event::Prompt { seen: false, text };
        assert_eq!(helper.hear(), [prompt, Event::Note("a b \"c\"".to_owned())]);

        helper.answer("zażółć").unwrap();
        let mut answer = vec![0; "zażółć\n".len()];
        theirs.read_exact(&mut answer).unwrap();
        assert_eq!(answer, "zażółć\n".as_bytes());
        theirs.write_all(b"SUCCESS\n").unwrap();
        drop(theirs);
        assert_eq!(helper.hear(), [Event::Ended(true)]);
        assert_eq!(helper.hear(), []);
    }

    #[test]
    fn a_helper_that_dies_or_babbles_has_failed() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let mut helper = Helper::new(ours, "").unwrap();
        drop(theirs);
        assert_eq!(helper.hear(), [Event::Ended(false)]);

        let (ours, mut theirs) = UnixStream::pair().unwrap();
        let mut helper = Helper::new(ours, "").unwrap();
        for _ in 0..MOST / 1024 {
            theirs.write_all(&[b'x'; 1024]).unwrap();
            if !helper.hear().is_empty() {
                return;
            }
        }
        panic!("it never ends");
    }

    #[test]
    fn broken_escapes_do_no_harm() {
        for line in ["\\", "a\\", "\\777", "\\9", "\\1", "\\\\"] {
            unescape(line.as_bytes());
        }
        assert_eq!(unescape(b"a\\\\b"), "a\\b");
    }

    #[test]
    fn nothing_can_be_slipped_in() {
        assert!(Helper::start("anna\nroot", "7").is_err());
        assert!(Helper::start("anna", "7\n8").is_err());
    }
}
