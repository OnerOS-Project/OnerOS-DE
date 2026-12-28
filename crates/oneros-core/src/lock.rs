//! How the other components start the lock screen.

use std::path::{Path, PathBuf};

use crate::entry::Entry;
use crate::settings;

/// The name under which PAM knows us.
pub const SERVICE: &str = "oneros-lock";

/// Whether the session runs in a window of another desktop.
pub fn is_nested() -> bool {
    // The second is set by the development tools, for sessions without a window.
    ["ONEROS_NESTED", "ONEROS_NESTED_ID"]
        .into_iter()
        .any(|name| std::env::var_os(name).is_some())
}

/// Why passwords cannot be checked. Without a file of its own PAM would refuse
/// everyone, and nobody could unlock the screen.
pub fn missing_service() -> Option<String> {
    let directories = ["/etc/pam.d", "/usr/lib/pam.d"];
    let mut files = directories.iter().map(|d| Path::new(d).join(SERVICE));
    (!files.any(|file| file.is_file())).then(|| format!("Brak pliku /etc/pam.d/{SERVICE}"))
}

/// The program beside ours, with a preview where the computer is not ours to
/// lock. The error tells people what is missing.
pub fn command() -> Result<Vec<String>, String> {
    let program = crate::program(SERVICE).ok_or("Nie ma programu oneros-lock")?;
    if is_nested() {
        return Ok(vec![program, "--preview".to_owned()]);
    }
    match missing_service() {
        Some(problem) => Err(problem),
        None => Ok(with_session(vec![program])),
    }
}

/// Tell the lock screen which session to end when another desktop environment
/// was chosen there.
fn with_session(mut words: Vec<String>) -> Vec<String> {
    if let Ok(number) = std::env::var("ONEROS_SESSION_PID") {
        words.extend(["--session".to_owned(), number]);
    }
    words
}

/// The screensaver: covers the screen until someone is there. Nothing has to be
/// unlocked, so it needs no PAM.
pub fn saver_command() -> Result<Vec<String>, String> {
    let program = crate::program(SERVICE).ok_or("Nie ma programu oneros-lock")?;
    let mut words = vec![program, "--saver".to_owned()];
    if is_nested() {
        words.push("--preview".to_owned());
        return Ok(words);
    }
    Ok(with_session(words))
}

/// A desktop environment that the login screen can start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    /// File name without `.desktop`.
    pub id: String,
    pub name: String,
    pub wayland: bool,
}

/// All installed ones but ours, by name.
pub fn sessions() -> Vec<Session> {
    let mut folders = settings::data_directories();
    // Not always in the environment of a session.
    folders.extend(["/usr/share", "/run/current-system/sw/share"].map(PathBuf::from));
    sessions_in(&folders)
}

fn sessions_in(folders: &[PathBuf]) -> Vec<Session> {
    let mut sessions: Vec<Session> = Vec::new();
    for folder in folders {
        for (kind, wayland) in [("xsessions", false), ("wayland-sessions", true)] {
            let Ok(files) = std::fs::read_dir(folder.join(kind)) else {
                continue;
            };
            for path in files.flatten().map(|file| file.path()) {
                let id = path.file_stem().and_then(|name| name.to_str());
                let Some(id) = id.filter(|id| path.extension().is_some() && is_id(id)) else {
                    continue;
                };
                // The same one is often in several folders.
                if sessions.iter().any(|session| session.id == id) {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                if let Some(entry) = Entry::parse(id, &text, "pl") {
                    sessions.push(Session {
                        id: entry.id,
                        name: entry.name,
                        wayland,
                    });
                }
            }
        }
    }
    sessions.sort_by_key(|session| session.name.to_lowercase());
    sessions
}

/// It is passed on to other programs. Ours does not count.
fn is_id(id: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_.+".contains(c);
    id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id.chars().all(plain)
        && !id.to_ascii_lowercase().starts_with("oneros")
}

/// The installed programs made for XScreenSaver.
pub fn savers() -> Vec<PathBuf> {
    // Distributions disagree about the place.
    let own = std::env::var_os("ONEROS_SAVERS").map(PathBuf::from);
    let usual = [
        "/usr/libexec/xscreensaver",
        "/usr/lib/xscreensaver",
        "/usr/lib64/xscreensaver",
        "/run/current-system/sw/libexec/xscreensaver",
    ];
    let folders = own.map_or(usual.map(PathBuf::from).to_vec(), |own| vec![own]);
    let mut savers: Vec<PathBuf> = folders
        .iter()
        .filter_map(|folder| std::fs::read_dir(folder).ok())
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && is_saver(path))
        .collect();
    savers.sort();
    savers
}

/// The folder also has helpers, and some that load pictures from the network or
/// show the screen, which may be locked.
fn is_saver(path: &Path) -> bool {
    let name = path.file_name().and_then(|name| name.to_str());
    name.is_some_and(|name| {
        !name.starts_with("xscreensaver")
            && !name.starts_with('.')
            && !name.contains("webcollage")
            && !name.contains("vidwhacker")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_other_desktops_once() {
        let folder = std::env::temp_dir().join(format!("oneros-desktops-{}", std::process::id()));
        let entry =
            |name: &str| format!("[Desktop Entry]\nType=Application\nName={name}\nExec=x\n");
        let hidden = entry("Ukryty") + "Hidden=true\n";
        for (path, text) in [
            ("a/xsessions/mate.desktop", entry("MATE")),
            ("b/xsessions/mate.desktop", entry("MATE znowu")),
            ("b/xsessions/oneros.desktop", entry("OnerOS")),
            ("b/xsessions/hidden.desktop", hidden),
            ("b/xsessions/-x y.desktop", entry("Dziwny")),
            ("b/xsessions/broken.desktop", "nic".to_owned()),
            ("b/wayland-sessions/gnome.desktop", entry("GNOME")),
        ] {
            let path = folder.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let found = sessions_in(&["a", "b", "c"].map(|name| folder.join(name)));
        let found: Vec<_> = found
            .iter()
            .map(|s| (s.id.as_str(), s.name.as_str(), s.wayland))
            .collect();
        assert_eq!(found, [("gnome", "GNOME", true), ("mate", "MATE", false)]);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
