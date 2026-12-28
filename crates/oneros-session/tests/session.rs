//! Runs the real binary with shell scripts as components.
#![allow(clippy::expect_used)] // the test exemption does not reach helper functions

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use nix::errno::Errno;
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;

const BINARY: &str = env!("CARGO_BIN_EXE_oneros-session");

/// A directory with a session file and one script per component.
struct Fixture {
    dir: PathBuf,
}

impl Fixture {
    /// Each component is `(name, settings, script)`. Scripts start in the
    /// fixture directory.
    fn new(test: &str, components: &[(&str, &str, &str)]) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create fixture");
        let mut session = String::new();
        for (name, settings, script) in components {
            let path = dir.join(name);
            fs::write(&path, format!("#!/bin/sh\n{script}\n")).expect("write script");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
            session += &format!("[{name}]\nexec = ./{name}\n{settings}\n");
        }
        fs::write(dir.join("session.conf"), session).expect("write session file");
        Self { dir }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(BINARY);
        // The session writes files for applications; not into the real home.
        for name in ["HOME", "XDG_CACHE_HOME", "XDG_CONFIG_HOME"] {
            command.env(name, self.dir.join("home"));
        }
        command
            // Sleep of the computer that runs the tests is not theirs.
            .env("ONEROS_NESTED", "1")
            .current_dir(&self.dir)
            .args(["--log-dir", "logs", "session.conf"])
            .stderr(Stdio::piped());
        command
    }

    fn spawn(&self) -> Child {
        self.command().spawn().expect("start oneros-session")
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.dir.join(file)).unwrap_or_default()
    }

    /// Wait until a component has written a complete line to `file`.
    fn wait_for(&self, file: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            let text = self.read(file);
            if text.ends_with('\n') {
                return text;
            }
            sleep(Duration::from_millis(10));
        }
        panic!("{file} was not written");
    }
}

fn pid(text: &str) -> Pid {
    Pid::from_raw(text.trim().parse().expect("a process id"))
}

fn send(child: &Child, signal: Signal) {
    kill(Pid::from_raw(child.id().cast_signed()), signal).expect("send signal");
}

fn finish(child: Child) -> (Option<i32>, String) {
    let Output { status, stderr, .. } = child.wait_with_output().expect("wait for session");
    (status.code(), String::from_utf8_lossy(&stderr).into_owned())
}

/// Orphans are reaped by another process, so allow that a moment.
fn is_gone(pid: Pid) -> bool {
    (0..100).any(|_| {
        sleep(Duration::from_millis(10));
        kill(pid, None) == Err(Errno::ESRCH)
    })
}

const CRITICAL: &str = "critical = true\nrestart = false";
const FOREVER: &str = "exec sleep 1000";

#[test]
fn critical_component_finishing_ends_the_session() {
    let f = Fixture::new(
        "clean-end",
        &[
            (
                "wm",
                CRITICAL,
                "while [ ! -s panel.pid ]; do sleep 0.02; done",
            ),
            ("panel", "", "echo $$ > panel.pid; exec sleep 1000"),
        ],
    );
    let (code, log) = finish(f.spawn());
    assert_eq!(code, Some(0), "{log}");
    assert!(is_gone(pid(&f.read("panel.pid"))));
}

#[test]
fn critical_component_failing_fails_the_session() {
    let f = Fixture::new("critical-fail", &[("wm", CRITICAL, "exit 3")]);
    let (code, log) = finish(f.spawn());
    assert_eq!(code, Some(1), "{log}");
    assert!(log.contains("exited with code 3"), "{log}");
}

#[test]
fn killed_component_is_restarted_and_others_are_left_alone() {
    let f = Fixture::new(
        "restart",
        &[
            ("wm", CRITICAL, "echo $$ >> wm.pids; exec sleep 1000"),
            (
                "panel",
                "",
                "if [ -s first ]; then echo $$ > second; else echo $$ > first; fi; exec sleep 1000",
            ),
        ],
    );
    let session = f.spawn();
    f.wait_for("wm.pids");
    kill(pid(&f.wait_for("first")), Signal::SIGKILL).expect("kill panel");
    f.wait_for("second");
    send(&session, Signal::SIGTERM);
    let (code, log) = finish(session);
    assert_eq!(code, Some(0), "{log}");
    assert!(log.contains("panel: killed by signal 9"), "{log}");
    assert_eq!(f.read("wm.pids").lines().count(), 1);
}

#[test]
fn the_shell_restarts_on_request_and_applications_stay() {
    // One ends when asked, one hangs, one is an application.
    let fixture = Fixture::new(
        "renew",
        &[
            ("wm", "critical = true", "echo $$ >> wm.pid; exec sleep 60"),
            (
                "panel",
                "",
                "trap '' TERM; echo $$ >> panel.pid; while :; do sleep 0.1; done",
            ),
            (
                "app",
                "restart = false",
                "echo $$ >> app.pid; exec sleep 60",
            ),
        ],
    );
    let session = fixture.spawn();
    for file in ["wm.pid", "panel.pid", "app.pid"] {
        fixture.wait_for(file);
    }
    send(&session, Signal::SIGUSR1);
    let deadline = Instant::now() + Duration::from_secs(5);
    let starts = |file: &str| fixture.read(file).lines().count();
    while starts("wm.pid") + starts("panel.pid") < 4 {
        assert!(Instant::now() < deadline, "not restarted");
        sleep(Duration::from_millis(10));
    }
    assert_eq!(starts("app.pid"), 1);
    assert!(!is_gone(pid(&fixture.read("app.pid"))));
    send(&session, Signal::SIGTERM);
    // During a stop it means nothing.
    send(&session, Signal::SIGUSR1);
    let (code, log) = finish(session);
    assert_eq!(code, Some(0), "{log}");
}

#[test]
fn restarts_are_bounded_and_ordinary_components_are_given_up() {
    let f = Fixture::new(
        "bounded",
        &[
            ("wm", CRITICAL, FOREVER),
            ("panel", "", "echo x >> runs; exit 1"),
        ],
    );
    let mut session = f.spawn();
    // 0.1 + 0.2 + 0.4 + 0.8 + 1.6 seconds of delays, then well past them.
    sleep(Duration::from_millis(4500));
    assert_eq!(f.read("runs").lines().count(), 6);
    assert!(session.try_wait().expect("poll session").is_none());
    send(&session, Signal::SIGTERM);
    let (code, log) = finish(session);
    assert_eq!(code, Some(0), "{log}");
    assert!(log.contains("giving up"), "{log}");
}

#[test]
fn critical_component_that_keeps_failing_ends_the_session() {
    let settings = "critical = true";
    let f = Fixture::new(
        "critical-loop",
        &[("wm", settings, "echo x >> runs; exit 1")],
    );
    let (code, log) = finish(f.spawn());
    assert_eq!(code, Some(1), "{log}");
    assert_eq!(f.read("runs").lines().count(), 6);
}

#[test]
fn missing_program_is_reported() {
    let f = Fixture::new("missing", &[("wm", CRITICAL, "")]);
    fs::remove_file(f.dir.join("wm")).expect("remove script");
    let (code, log) = finish(f.spawn());
    assert_eq!(code, Some(1), "{log}");
    assert!(log.contains("cannot start ./wm"), "{log}");
}

#[test]
fn ordinary_components_stop_before_critical_ones() {
    let on_term = |name| {
        format!(
            "trap 'echo {name} >> order; exit 0' TERM; echo > {name}.up; while :; do sleep 0.02; done"
        )
    };
    let f = Fixture::new(
        "order",
        &[
            ("wm", CRITICAL, &on_term("wm")),
            ("panel", "", &on_term("panel")),
        ],
    );
    let session = f.spawn();
    f.wait_for("wm.up");
    f.wait_for("panel.up");
    send(&session, Signal::SIGINT);
    assert_eq!(finish(session).0, Some(0));
    assert_eq!(f.read("order"), "panel\nwm\n");
}

#[test]
fn component_ignoring_sigterm_is_killed_with_its_helpers() {
    let f = Fixture::new(
        "stubborn",
        &[(
            "wm",
            CRITICAL,
            "trap '' TERM; sleep 1000 & echo $! > helper; while :; do sleep 0.1; done",
        )],
    );
    let session = f.spawn();
    let helper = pid(&f.wait_for("helper"));
    let start = Instant::now();
    send(&session, Signal::SIGTERM);
    let (code, log) = finish(session);
    let took = start.elapsed();
    assert_eq!(code, Some(0), "{log}");
    assert!((3.0..5.0).contains(&took.as_secs_f64()), "{took:?}");
    assert!(is_gone(helper));
}

#[test]
fn second_signal_stops_at_once() {
    let f = Fixture::new(
        "impatient",
        &[(
            "wm",
            CRITICAL,
            "trap '' TERM; echo > up; while :; do sleep 0.1; done",
        )],
    );
    let session = f.spawn();
    f.wait_for("up");
    let start = Instant::now();
    send(&session, Signal::SIGTERM);
    sleep(Duration::from_millis(200));
    send(&session, Signal::SIGTERM);
    assert_eq!(finish(session).0, Some(0));
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[test]
fn components_get_a_clean_signal_mask_and_private_logs() {
    let script = "grep SigBlk /proc/self/status; echo problem >&2";
    let f = Fixture::new("clean-child", &[("wm", CRITICAL, script)]);
    assert_eq!(finish(f.spawn()).0, Some(0));
    assert_eq!(
        f.read("logs/wm.log"),
        "SigBlk:\t0000000000000000\nproblem\n"
    );
    let mode = fs::metadata(f.dir.join("logs/wm.log"))
        .expect("log file")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(finish(f.spawn()).0, Some(0));
    assert_eq!(f.read("logs/wm.log.old"), f.read("logs/wm.log"));
}

#[test]
fn idle_session_never_wakes_up() {
    let f = Fixture::new("idle", &[("wm", CRITICAL, FOREVER)]);
    let session = f.spawn();
    let switches = || {
        fs::read_to_string(format!("/proc/{}/status", session.id()))
            .expect("process status")
            .lines()
            .find_map(|l| {
                l.strip_prefix("voluntary_ctxt_switches:")
                    .map(str::to_owned)
            })
    };
    sleep(Duration::from_millis(500));
    let before = switches();
    sleep(Duration::from_secs(2));
    assert_eq!(switches(), before);
    send(&session, Signal::SIGTERM);
    assert_eq!(finish(session).0, Some(0));
}

#[test]
fn command_line_and_session_file_are_checked() {
    let run = |args: &[&str]| {
        Command::new(BINARY)
            .args(args)
            .output()
            .expect("run oneros-session")
    };
    let version = concat!("oneros-session ", env!("CARGO_PKG_VERSION"), "\n");
    assert_eq!(run(&["--version"]).stdout, version.as_bytes());
    for bad in [
        &[][..],
        &["--nope", "x"],
        &["a", "b"],
        &["--log-dir"],
        &["/no/such/file"],
    ] {
        assert_eq!(run(bad).status.code(), Some(2), "{bad:?}");
    }
    let f = Fixture::new("check", &[("wm", CRITICAL, "touch ran")]);
    let file = f.dir.join("session.conf");
    let file = file.to_str().expect("UTF-8 path");
    assert_eq!(run(&["--check", file]).status.code(), Some(0));
    assert!(!f.dir.join("ran").exists());
    fs::write(file, "[wm]\nexec = 'x'\n").expect("write session file");
    let broken = run(&["--check", file]);
    assert_eq!(broken.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&broken.stderr).contains("line 2"));
}
