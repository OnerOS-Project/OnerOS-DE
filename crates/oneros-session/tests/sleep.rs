//! The real binary, on a private bus with a stand-in for logind and a stand-in
//! for the lock screen. The computer that runs this never hears of it.
#![allow(clippy::expect_used)]

use std::fs;
use std::io::{BufRead as _, BufReader, ErrorKind, Read as _};
use std::os::fd::{IntoRawFd as _, OwnedFd};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use rustbus::connection::{Timeout, get_session_bus_path};
use rustbus::message_builder::MarshalledMessage;
use rustbus::wire::UnixFd;
use rustbus::{MessageBuilder, RpcConn, standard_messages};

const PATIENCE: Duration = Duration::from_secs(10);

/// Ends with the test, also when that fails.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Logind {
    conn: RpcConn,
}

impl Logind {
    fn send(&mut self, message: &mut MarshalledMessage) {
        let sent = self.conn.send_message(message).expect("send");
        assert!(sent.write_all().is_ok());
    }

    /// Someone asks for a delay. Returns the end that tells when it is over.
    fn grant(&mut self) -> UnixStream {
        let call = self.conn.wait_call(Timeout::Duration(PATIENCE));
        let call = call.expect("a call");
        assert_eq!(call.dynheader.member.as_deref(), Some("Inhibit"));
        let words: (&str, &str) = call.body.parser().get2().expect("two words");
        assert_eq!(words, ("sleep", "OnerOS"));
        let (ours, theirs) = UnixStream::pair().expect("a pair");
        let mut answer = call.dynheader.make_response();
        let theirs = OwnedFd::from(theirs).into_raw_fd();
        answer.dynheader.num_fds = Some(1);
        answer.body.push_param(UnixFd::new(theirs)).expect("a file");
        self.send(&mut answer);
        ours
    }

    fn announce(&mut self, sleep: bool) {
        let mut signal = MessageBuilder::new()
            .signal(
                "org.freedesktop.login1.Manager",
                "PrepareForSleep",
                "/org/freedesktop/login1",
            )
            .build();
        signal.body.push_param(sleep).expect("a word");
        self.send(&mut signal);
    }
}

/// How long until the other end is closed everywhere.
fn released(delay: &mut UnixStream) -> Duration {
    let start = Instant::now();
    delay
        .set_read_timeout(Some(PATIENCE))
        .expect("a time limit");
    match delay.read(&mut [0]) {
        Ok(0) => start.elapsed(),
        other => panic!("the delay is still held: {other:?}"),
    }
}

fn is_held(delay: &mut UnixStream) -> bool {
    let limit = Some(Duration::from_millis(300));
    delay.set_read_timeout(limit).expect("a time limit");
    let result = delay.read(&mut [0]);
    matches!(result, Err(error) if error.kind() == ErrorKind::WouldBlock)
}

#[test]
fn locks_before_sleep() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sleep");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("a folder");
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
    let output = bus.0.stdout.take().expect("its output");
    BufReader::new(output)
        .read_line(&mut address)
        .expect("an address");
    let address = address.trim();

    // SAFETY: this is the only test in this process, and no thread runs yet.
    unsafe { std::env::set_var("DBUS_SESSION_BUS_ADDRESS", address) };
    let path = get_session_bus_path().expect("a path");
    let limit = Timeout::Duration(PATIENCE);
    let mut conn = RpcConn::connect_to_path(path, limit).expect("the bus");
    let mut name = standard_messages::request_name("org.freedesktop.login1", 0);
    let sent = conn.send_message(&mut name).expect("send").write_all();
    let serial = sent.map_err(|(_, error)| error).expect("a name");
    conn.wait_response(serial, limit).expect("a name");
    let mut logind = Logind { conn };

    // The session looks for the lock screen beside itself.
    let program = dir.join("oneros-session");
    fs::copy(env!("CARGO_BIN_EXE_oneros-session"), &program).expect("a copy");
    let lock = |script: &str| {
        let path = dir.join("oneros-lock");
        let _ = fs::remove_file(&path);
        fs::write(&path, format!("#!/bin/sh\n{script}\n")).expect("a script");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
    };
    lock("echo \"$@\" >> arguments; sleep 0.5; echo locked; exec sleep 20");
    fs::write(dir.join("wait"), "#!/bin/sh\nexec sleep 60\n").expect("a script");
    fs::set_permissions(dir.join("wait"), fs::Permissions::from_mode(0o755)).expect("chmod");
    fs::write(
        dir.join("session.conf"),
        "[wait]\nexec = ./wait\ncritical = true\n",
    )
    .expect("a file");
    let session = Command::new(&program)
        .arg("session.conf")
        .current_dir(&dir)
        .env("HOME", dir.join("home"))
        .env("XDG_CONFIG_HOME", dir.join("home"))
        .env("XDG_CACHE_HOME", dir.join("home"))
        .env("ONEROS_NESTED", "1")
        .env("ONEROS_SLEEP_TEST", "1")
        .process_group(0)
        .spawn();
    let _session = Running(session.expect("the session"));

    let mut delay = logind.grant();
    assert!(is_held(&mut delay));
    logind.announce(true);
    // Not before the screen is covered, and not until it is unlocked.
    let time = released(&mut delay);
    assert!(time > Duration::from_millis(400), "{time:?}");
    assert!(time < Duration::from_secs(3), "{time:?}");
    let arguments = fs::read_to_string(dir.join("arguments")).expect("its arguments");
    assert_eq!(arguments, "--preview --tell\n");

    // For the next time. A lock that fails does not hold up sleep for long.
    logind.announce(false);
    let mut delay = logind.grant();
    lock("echo again >> arguments; exit 1");
    logind.announce(true);
    assert!(released(&mut delay) < Duration::from_secs(3));
    logind.announce(false);
    logind.grant();
    // It was tried once more after waking.
    let arguments = fs::read_to_string(dir.join("arguments")).expect("its arguments");
    assert_eq!(arguments, "--preview --tell\nagain\nagain\n");
}
