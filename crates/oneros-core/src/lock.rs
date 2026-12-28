//! How the other components start the lock screen.

use std::path::{Path, PathBuf};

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
    missing_service().map_or(Ok(vec![program]), Err)
}

/// The screensaver: covers the screen until someone is there. Nothing has to be
/// unlocked, so it needs no PAM.
pub fn saver_command() -> Result<Vec<String>, String> {
    let program = crate::program(SERVICE).ok_or("Nie ma programu oneros-lock")?;
    let preview = is_nested().then(|| "--preview".to_owned());
    let words = [program, "--saver".to_owned()];
    Ok(words.into_iter().chain(preview).collect())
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
