//! Starts applications for the panel, so that they belong to the window manager
//! and not to one of the surfaces of the shell.
//!
//! The panel appends commands to the property `_ONEROS_LAUNCH` of a window of
//! its own and sends a message of the same name with that window to the root
//! window. A command is the number of its words, then the words, each ended by
//! a zero byte.

use std::os::unix::process::CommandExt as _;
use std::process::{Child, Command, Stdio};

/// More words than any sensible command has.
const MOST_WORDS: usize = 4096;

#[derive(Default)]
pub struct Launcher {
    running: Vec<Child>,
}

impl Launcher {
    pub fn start(&mut self, data: &[u8]) {
        for words in commands(data) {
            self.run(&words);
        }
    }

    /// Start a program with its arguments; `words` must not be empty.
    pub fn run(&mut self, words: &[String]) {
        self.reap();
        let mut command = Command::new(&words[0]);
        // Its own group, so that it outlives a restart of ours.
        command
            .args(&words[1..])
            .env_remove("ONEROS_SESSION_PID")
            .stdin(Stdio::null())
            .process_group(0);
        match command.spawn() {
            Ok(child) => self.running.push(child),
            Err(error) => oneros_core::note!("oneros-wm: {}: {error}", words[0]),
        }
    }

    /// Let go of applications that have ended. Called when we are awake anyway.
    pub fn reap(&mut self) {
        self.running
            .retain_mut(|child| matches!(child.try_wait(), Ok(None)));
    }
}

/// Stops at the first mistake.
fn commands(data: &[u8]) -> Vec<Vec<String>> {
    let Some(data) = data.strip_suffix(&[0]) else {
        return Vec::new();
    };
    let mut parts = data.split(|byte| *byte == 0);
    let mut commands = Vec::new();
    while let Some(count) = parts.next() {
        let count = std::str::from_utf8(count).ok().and_then(|c| c.parse().ok());
        let Some(count) = count.filter(|count| (1..=MOST_WORDS).contains(count)) else {
            break;
        };
        let words: Vec<String> = parts
            .by_ref()
            .take(count)
            .map_while(|word| String::from_utf8(word.to_vec()).ok())
            .collect();
        if words.len() != count || words[0].is_empty() {
            break;
        }
        commands.push(words);
    }
    commands
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_commands_and_stops_at_mistakes() {
        let read = |text: &str| commands(text.as_bytes());
        assert_eq!(
            read("2\0echo\0\x001\0true\0"),
            [vec!["echo", ""], vec!["true"]]
        );
        for bad in [
            "",
            "1\0true",
            "x\0true\0",
            "0\0",
            "3\0a\0b\0",
            "1\0\0",
            "-1\0a\0",
        ] {
            assert!(read(bad).is_empty(), "{bad:?}");
        }
        assert_eq!(read("1\0a\x009\0b\0"), [vec!["a"]]);
        assert!(commands(b"1\0\xff\0").is_empty());
    }
}
