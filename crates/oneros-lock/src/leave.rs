//! Changes to another desktop environment after the password was right: the
//! login screen is told which one to offer, and this session ends.
//!
//! A session cannot become another one. What starts sessions is the display
//! manager, so it has to be asked, through AccountsService, where LightDM and
//! GDM look up what a user had chosen.

use std::process::{Command, Stdio};

use nix::sys::signal::{Signal, kill};
use nix::unistd::{Pid, Uid};
use oneros_core::lock::Session;
use oneros_x11::Result;

/// Part of systemd, as `systemctl` is.
pub const PROGRAM: &str = "busctl";
const SERVICE: &str = "org.freedesktop.Accounts";

/// The arguments of one call. It never asks for a password: people may change
/// what belongs to themselves.
fn call(path: &str, interface: &str, method: &str, value: (&str, &str)) -> Vec<String> {
    [
        "--system",
        "--quiet",
        "--timeout=5",
        "--allow-interactive-authorization=no",
        "call",
        SERVICE,
        path,
        interface,
        method,
        value.0,
        value.1,
    ]
    .map(str::to_owned)
    .to_vec()
}

/// All calls, and whether each has to succeed.
fn calls(session: &Session, user: Uid) -> [(Vec<String>, bool); 4] {
    let path = format!("/org/freedesktop/Accounts/User{user}");
    let set = |method, value| call(&path, "org.freedesktop.Accounts.User", method, ("s", value));
    let kind = if session.wayland { "wayland" } else { "x11" };
    let number = user.to_string();
    let find = call(
        "/org/freedesktop/Accounts",
        SERVICE,
        "FindUserById",
        ("x", &number),
    );
    [
        // Makes the service load the user.
        (find, false),
        // Newer versions keep the kind apart; older ones do not know these.
        (set("SetSession", &session.id), false),
        (set("SetSessionType", kind), false),
        (set("SetXSession", &session.id), true),
    ]
}

fn remember(program: &str, session: &Session) -> Result<()> {
    for (arguments, needed) in calls(session, Uid::current()) {
        let status = Command::new(program)
            .args(&arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .status()
            .map_err(|error| format!("{program}: {error}"))?;
        if needed && !status.success() {
            return Err(format!("{program}: {status}").into());
        }
    }
    Ok(())
}

/// Without a login screen that knows the choice, nothing ends.
pub fn change_to(id: &str, manager: Pid) -> Result<()> {
    let sessions = oneros_core::lock::sessions();
    let session = sessions.iter().find(|session| session.id == id);
    let session = session.ok_or("this desktop environment is not installed")?;
    // The number may belong to someone else by now.
    let name = std::fs::read_to_string(format!("/proc/{manager}/comm"))?;
    if !name.contains("oneros-session") {
        return Err("the session manager is gone".into());
    }
    remember(PROGRAM, session)?;
    kill(manager, Signal::SIGTERM)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_for_the_session_of_this_user_only() {
        let session = Session {
            id: "plasma".to_owned(),
            name: "Plasma".to_owned(),
            wayland: true,
        };
        let calls = calls(&session, Uid::from_raw(1000));
        let ends = |at: usize, end: [&str; 3]| calls[at].0.ends_with(&end.map(str::to_owned));
        assert!(ends(0, ["FindUserById", "x", "1000"]));
        assert!(ends(1, ["SetSession", "s", "plasma"]));
        assert!(ends(2, ["SetSessionType", "s", "wayland"]));
        assert!(ends(3, ["SetXSession", "s", "plasma"]));
        let path = "/org/freedesktop/Accounts/User1000".to_owned();
        assert!(calls[1..].iter().all(|call| call.0.contains(&path)));
        assert_eq!(calls.map(|call| call.1), [false, false, false, true]);
    }

    #[test]
    fn a_failure_ends_nothing() {
        let session = Session {
            id: "x".to_owned(),
            name: "X".to_owned(),
            wayland: false,
        };
        assert!(remember("true", &session).is_ok());
        assert!(remember("false", &session).is_err());
        assert!(remember("/nonexistent/busctl", &session).is_err());
        assert!(change_to("not/installed", Pid::this()).is_err());
    }
}
