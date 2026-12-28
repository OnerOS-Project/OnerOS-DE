//! The real binary, on a private bus with a stand-in for polkit. Without a
//! display: what the window does is tested beside it.
#![allow(clippy::expect_used)]

// Its helper is only for the example.
#[allow(dead_code)]
mod stand_in;

use std::io::{BufRead as _, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use rustbus::connection::Timeout;

use stand_in::{COOKIE, POLKIT, Polkit, connect, result, send};

const PATIENCE: Timeout = Timeout::Duration(Duration::from_secs(10));

/// Ends with the test, also when that fails.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn agent(socket: &Path) -> Command {
    let mut agent = Command::new(env!("CARGO_BIN_EXE_oneros-agent"));
    agent
        .env("ONEROS_NESTED", "1")
        .env("ONEROS_AGENT_TEST", socket)
        .env("XDG_SESSION_ID", "test")
        .env_remove("DISPLAY");
    agent
}

#[test]
fn answers_polkit() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let bus = Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--print-address=1"])
        .arg(format!(
            "--address=unix:dir={}",
            std::env::temp_dir().display()
        ))
        .stdout(Stdio::piped())
        .spawn();
    let mut bus = Running(bus.expect("dbus-daemon, from the dev shell"));
    let mut address = String::new();
    BufReader::new(bus.0.stdout.take().expect("its output"))
        .read_line(&mut address)
        .expect("an address");
    // SAFETY: this is the only test in this process, and no thread runs yet.
    unsafe { std::env::set_var("DBUS_SESSION_BUS_ADDRESS", address.trim()) };

    // Without polkit there is nothing to wait for.
    let socket = folder.join("nobody.socket");
    let status = agent(&socket).status().expect("the agent");
    assert!(status.success());
    // Another desktop asks for passwords itself.
    let mut nested = agent(&socket);
    assert!(
        nested
            .env_remove("ONEROS_AGENT_TEST")
            .status()
            .expect("the agent")
            .success()
    );

    let mut polkit = Polkit::new();
    let mut running = Running(agent(&socket).spawn().expect("the agent"));
    assert_eq!(polkit.take(), "test");

    // The window cannot open, and polkit must hear of it.
    let mut call = polkit.begin(&[0]);
    let serial = send(&mut polkit.conn, &mut call);
    let failed = Some(format!("{POLKIT}.Error.Failed"));
    assert_eq!(result(&mut polkit.conn, serial, PATIENCE), failed);

    // Others on the bus cannot make us ask.
    let mut stranger = connect();
    let mut call = polkit.begin(&[0]);
    let serial = send(&mut stranger, &mut call);
    let refused = Some(format!("{POLKIT}.Error.NotAuthorized"));
    assert_eq!(result(&mut stranger, serial, PATIENCE), refused);

    // Nonsense does no harm.
    let mut call = polkit.call("BeginAuthentication");
    call.body.push_param(COOKIE).expect("a text");
    let serial = send(&mut polkit.conn, &mut call);
    assert_eq!(result(&mut polkit.conn, serial, PATIENCE), failed);
    let mut call = polkit.call("CancelAuthentication");
    call.body.push_param(COOKIE).expect("a text");
    let serial = send(&mut polkit.conn, &mut call);
    assert_eq!(result(&mut polkit.conn, serial, PATIENCE), None);
    let mut call = polkit.call("Dance");
    let serial = send(&mut polkit.conn, &mut call);
    assert!(result(&mut polkit.conn, serial, PATIENCE).is_some());

    // polkit starts again and has forgotten us.
    drop(polkit);
    let mut polkit = Polkit::new();
    assert_eq!(polkit.take(), "test");
    assert!(running.0.try_wait().expect("its state").is_none());
}
