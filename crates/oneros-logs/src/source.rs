//! Where logs come from.

use std::path::{Path, PathBuf};

use oneros_draw::Icon;

use crate::record::Format;

/// Entries that are read at the start.
pub const MOST: usize = 2000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The journal of systemd, with these arguments.
    Journal(Vec<String>),
    /// A file, and the one from the time before.
    File(PathBuf, PathBuf),
}

#[derive(Clone, Debug)]
pub struct Source {
    pub icon: Icon,
    pub name: String,
    pub kind: Kind,
}

/// What of a source is wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wish {
    /// From the boot or session before this one.
    pub previous: bool,
    /// Wait for new entries.
    pub follow: bool,
    /// As `journalctl -p` takes it.
    pub priority: Option<&'static str>,
}

impl Source {
    pub fn is_desktop(&self) -> bool {
        self.icon == Icon::Desktop
    }

    /// Program and arguments that write the log to their output.
    pub fn command(&self, wish: Wish) -> (Vec<String>, Format) {
        let follow = wish.follow && !wish.previous;
        let mut words: Vec<String> = Vec::new();
        match &self.kind {
            Kind::Journal(matches) => {
                let fields = "MESSAGE,PRIORITY,SYSLOG_IDENTIFIER,_COMM,_PID,\
                    _SYSTEMD_UNIT,_SYSTEMD_USER_UNIT";
                let boot = if wish.previous { "-1" } else { "0" };
                words.extend(["journalctl", "--no-pager", "-o", "export"].map(str::to_owned));
                words.push(format!("--output-fields={fields}"));
                words.push(format!("--boot={boot}"));
                words.push(format!("--lines={MOST}"));
                words.extend(wish.priority.map(|p| format!("--priority={p}")));
                if follow {
                    words.push("--follow".to_owned());
                }
                words.extend(matches.iter().cloned());
                (words, Format::Journal)
            }
            Kind::File(now, before) => {
                let file = if wish.previous { before } else { now };
                words.extend(["tail".to_owned(), "-n".to_owned(), MOST.to_string()]);
                if follow {
                    // By name: a new session starts a new file.
                    words.push("-F".to_owned());
                }
                words.extend(["--".to_owned(), file.display().to_string()]);
                (words, Format::Lines)
            }
        }
    }
}

fn file(icon: Icon, name: &str, path: PathBuf) -> Source {
    let mut before = path.clone().into_os_string();
    before.push(".old");
    Source {
        icon,
        name: name.to_owned(),
        kind: Kind::File(path, before.into()),
    }
}

/// Logs that the session keeps for each of its components.
fn desktop(directory: &Path) -> Vec<Source> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "log"))
        .collect();
    paths.sort();
    let source = |path: PathBuf| {
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let name = match &*stem {
            "oneros-session" => "Sesja",
            "wm" => "Menedżer okien",
            "panel" => "Panel i menu",
            "wallpaper" => "Tapeta",
            "terminal" => "Terminal",
            "rescue" => "Skrót awaryjny",
            "agent" => "Hasło administratora",
            other => other,
        };
        let name = name.to_owned();
        file(Icon::Desktop, &name, path)
    };
    paths.into_iter().map(source).collect()
}

fn in_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}

/// Everything that this computer has.
pub fn all() -> Vec<Source> {
    let mut sources = Vec::new();
    let has_journal = in_path("journalctl");
    let journal = |icon, name: &str, matches: &[&str]| Source {
        icon,
        name: name.to_owned(),
        kind: Kind::Journal(matches.iter().map(|&m| m.to_owned()).collect()),
    };
    if has_journal {
        sources.push(journal(Icon::Log, "Wszystko", &[]));
        sources.push(journal(Icon::Settings, "Jądro", &["--dmesg"]));
        sources.push(journal(Icon::User, "Moje programy", &["--user"]));
    }
    let data = oneros_core::settings::data_home().unwrap_or_default();
    let mut files = vec![
        ("Serwer X", data.join("xorg/Xorg.0.log")),
        ("Serwer X", PathBuf::from("/var/log/Xorg.0.log")),
    ];
    if !has_journal {
        files.push(("System", "/var/log/syslog".into()));
        files.push(("System", "/var/log/messages".into()));
        files.push(("Jądro", "/var/log/kern.log".into()));
    }
    for (name, path) in files {
        // Some are only for the administrator.
        if std::fs::File::open(&path).is_ok() {
            sources.push(file(Icon::Text, name, path));
        }
    }
    match std::env::var_os("ONEROS_LOG_DIR") {
        Some(directory) => sources.extend(desktop(Path::new(&directory))),
        // Without it, the output of the session is usually in the journal.
        None if has_journal => {
            // The kernel keeps 15 characters of a name.
            let names = [
                "session", "wm", "panel", "wallpape", "lock", "files", "logs", "tasks", "rescue",
                "agent",
            ];
            let names = names.map(|name| format!("_COMM=oneros-{name}"));
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            sources.push(journal(Icon::Desktop, "Pulpit OnerOS", &names));
        }
        None => {}
    }
    sources
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_for_what_is_wanted() {
        let journal = Source {
            icon: Icon::Log,
            name: String::new(),
            kind: Kind::Journal(vec!["--dmesg".to_owned()]),
        };
        let wish = Wish {
            previous: true,
            follow: true,
            priority: Some("err"),
        };
        let words = journal.command(wish).0;
        for word in ["--boot=-1", "--priority=err", "--dmesg"] {
            assert!(words.iter().any(|w| w == word), "{word}");
        }
        assert!(!words.iter().any(|w| w == "--follow"), "nothing new comes");
        let log = file(Icon::Desktop, "x", "/x/wm.log".into());
        assert_eq!(log.command(wish).0.last().unwrap(), "/x/wm.log.old");
        let wish = Wish {
            previous: false,
            ..wish
        };
        assert_eq!(log.command(wish).0[3..], ["-F", "--", "/x/wm.log"]);
    }
}
