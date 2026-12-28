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
    let beside = |ours: PathBuf| Some(ours.parent()?.join(SERVICE));
    let program = std::env::current_exe().ok().and_then(beside);
    let program = program
        .filter(|path| path.is_file())
        .and_then(|path| path.into_os_string().into_string().ok())
        .ok_or("Nie ma programu oneros-lock")?;
    if is_nested() {
        return Ok(vec![program, "--preview".to_owned()]);
    }
    missing_service().map_or(Ok(vec![program]), Err)
}
