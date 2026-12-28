//! What guard and face tell each other, over a pair of sockets that nobody else
//! can reach: one message in each line.

use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;

use oneros_ui::{Held, Key};
use zeroize::{Zeroize as _, Zeroizing};

pub const MAX_PASSWORD: usize = 512;
const MAX_LINE: usize = MAX_PASSWORD + 32;

/// From the guard to the face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Key(Key, Held),
    Caps(bool),
    Move(i16, i16),
    Click(i16, i16, Held),
    /// The second button.
    Menu(i16, i16),
    Release,
    /// The password was wrong.
    Refused,
}

const KEYS: [(&str, Key); 14] = [
    ("up", Key::Up),
    ("down", Key::Down),
    ("left", Key::Left),
    ("right", Key::Right),
    ("tab", Key::Tab),
    ("pageup", Key::PageUp),
    ("pagedown", Key::PageDown),
    ("home", Key::Home),
    ("end", Key::End),
    ("enter", Key::Enter),
    ("escape", Key::Escape),
    ("backspace", Key::Backspace),
    ("delete", Key::Delete),
    ("backtab", Key::BackTab),
];

fn write_held(held: Held) -> u8 {
    u8::from(held.shift) | u8::from(held.control) << 1
}

fn read_held(number: &str) -> Option<Held> {
    let number: u8 = number.parse().ok()?;
    Some(Held {
        shift: number & 1 != 0,
        control: number & 2 != 0,
        alt: false,
    })
}

fn number<T: std::str::FromStr>(words: &mut std::str::Split<'_, char>) -> Option<T> {
    words.next()?.parse().ok()
}

impl Input {
    fn write(self) -> String {
        match self {
            Self::Key(Key::Character(c), _) => format!("char {}\n", u32::from(c)),
            Self::Key(Key::Command(c), _) => format!("command {}\n", u32::from(c)),
            Self::Key(key, held) => {
                let name = KEYS.iter().find(|k| k.1 == key).map_or("", |k| k.0);
                format!("key {name} {}\n", write_held(held))
            }
            Self::Caps(on) => format!("caps {}\n", u8::from(on)),
            Self::Move(x, y) => format!("move {x} {y}\n"),
            Self::Click(x, y, held) => format!("click {x} {y} {}\n", write_held(held)),
            Self::Menu(x, y) => format!("menu {x} {y}\n"),
            Self::Release => "release\n".to_owned(),
            Self::Refused => "refused\n".to_owned(),
        }
    }

    pub fn read(line: &str) -> Option<Self> {
        let mut words = line.split(' ');
        let kind = words.next()?;
        Some(match kind {
            "move" => Self::Move(number(&mut words)?, number(&mut words)?),
            "click" => {
                let (x, y) = (number(&mut words)?, number(&mut words)?);
                Self::Click(x, y, read_held(words.next()?)?)
            }
            "menu" => Self::Menu(number(&mut words)?, number(&mut words)?),
            "release" => Self::Release,
            "refused" => Self::Refused,
            "caps" => Self::Caps(number::<u8>(&mut words)? == 1),
            "char" => {
                let code: u32 = line.strip_prefix("char ")?.parse().ok()?;
                Self::Key(Key::Character(char::from_u32(code)?), Held::default())
            }
            "command" => {
                let code: u32 = line.strip_prefix("command ")?.parse().ok()?;
                Self::Key(Key::Command(char::from_u32(code)?), Held::default())
            }
            "key" => {
                let name = words.next()?;
                let key = KEYS.iter().find(|key| key.0 == name)?.1;
                Self::Key(key, read_held(words.next()?)?)
            }
            _ => return None,
        })
    }
}

/// One end of the connection. It never blocks.
pub struct Wire {
    stream: UnixStream,
    waiting: Zeroizing<Vec<u8>>,
}

/// The other side is gone, or does not follow the rules.
#[derive(Debug)]
pub struct Broken;

impl Wire {
    pub fn new(stream: UnixStream) -> std::io::Result<Self> {
        stream.set_nonblocking(true)?;
        Ok(Self {
            stream,
            waiting: Zeroizing::new(Vec::with_capacity(4 * MAX_LINE)),
        })
    }

    pub fn stream(&self) -> &UnixStream {
        &self.stream
    }

    /// A full connection counts as broken: the other side has stopped reading.
    pub fn send(&mut self, input: Input) -> Result<(), Broken> {
        let mut text = input.write();
        let sent = self.stream.write_all(text.as_bytes());
        text.zeroize();
        match sent {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                // A lost movement does no harm.
                if matches!(input, Input::Move(..)) {
                    Ok(())
                } else {
                    Err(Broken)
                }
            }
            Err(_) => Err(Broken),
        }
    }

    /// Ask for a check, and for another desktop environment after it. Neither
    /// can contain line breaks.
    pub fn send_password(&mut self, password: &str, desktop: &str) -> Result<(), Broken> {
        let choice = format!("desktop {desktop}\n");
        self.stream
            .write_all(choice.as_bytes())
            .map_err(|_| Broken)?;
        let mut line = Zeroizing::new(String::with_capacity(MAX_LINE));
        line.push_str("check ");
        line.push_str(password);
        line.push('\n');
        self.stream.write_all(line.as_bytes()).map_err(|_| Broken)
    }

    /// The messages that have arrived.
    pub fn receive(&mut self) -> Result<Vec<Zeroizing<String>>, Broken> {
        let mut lines = Vec::new();
        let mut part = Zeroizing::new([0; 1024]);
        loop {
            match self.stream.read(&mut part[..]) {
                Ok(0) => return Err(Broken),
                Ok(count) => {
                    for byte in &part[..count] {
                        if *byte != b'\n' {
                            if self.waiting.len() >= MAX_LINE {
                                return Err(Broken);
                            }
                            self.waiting.push(*byte);
                            continue;
                        }
                        let line = std::str::from_utf8(&self.waiting).map_err(|_| Broken)?;
                        lines.push(Zeroizing::new(line.to_owned()));
                        self.waiting.zeroize();
                    }
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => return Ok(lines),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(_) => return Err(Broken),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_the_way() {
        let (a, b) = UnixStream::pair().unwrap();
        let (mut a, mut b) = (Wire::new(a).unwrap(), Wire::new(b).unwrap());
        let shift = Held {
            shift: true,
            ..Held::default()
        };
        let mut sent: Vec<Input> = KEYS.iter().map(|key| Input::Key(key.1, shift)).collect();
        sent.extend([
            Input::Key(Key::Character('ż'), Held::default()),
            Input::Key(Key::Character(' '), Held::default()),
            Input::Key(Key::Command('a'), Held::default()),
            Input::Menu(5, 6),
            Input::Release,
            Input::Caps(true),
            Input::Move(-3, 700),
            Input::Click(12, 0, shift),
            Input::Refused,
        ]);
        for input in &sent {
            a.send(*input).unwrap();
        }
        let lines = b.receive().unwrap();
        let read: Vec<_> = lines.iter().filter_map(|line| Input::read(line)).collect();
        assert_eq!(read, sent);
        b.send_password("zażółć gęślą ", "mate").unwrap();
        let lines = a.receive().unwrap();
        assert_eq!(*lines[0], "desktop mate");
        assert_eq!(*lines[1], "check zażółć gęślą ");
        drop(b);
        assert!(a.receive().is_err());
    }

    #[test]
    fn nonsense_breaks_the_connection_only() {
        for line in ["", "key x", "char 55296", "move 1", "click a b", "unlock"] {
            assert_eq!(Input::read(line), None, "{line}");
        }
        let (a, mut b) = UnixStream::pair().unwrap();
        let mut a = Wire::new(a).unwrap();
        b.write_all(&[b'x'; 2000]).unwrap();
        assert!(a.receive().is_err());
        // Someone who never reads does not hold us up.
        let (a, _b) = UnixStream::pair().unwrap();
        let mut a = Wire::new(a).unwrap();
        assert!((0..1_000_000).any(|_| a.send(Input::Refused).is_err()));
    }
}
