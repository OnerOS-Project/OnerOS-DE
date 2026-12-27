#![allow(clippy::expect_used)] // the test exemption does not reach helper functions

use std::process::{Command, Output};

fn session(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_oneros-session"))
        .args(args)
        .output()
        .expect("oneros-session should start")
}

#[test]
fn prints_version() {
    let out = session(&["--version"]);
    assert!(out.status.success());
    assert_eq!(
        out.stdout,
        concat!("oneros-session ", env!("CARGO_PKG_VERSION"), "\n").as_bytes()
    );
}

#[test]
fn does_not_pretend_to_start_a_session() {
    let out = session(&[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("not implemented"));
}

#[test]
fn rejects_unknown_arguments() {
    assert_eq!(session(&["--nope"]).status.code(), Some(2));
    assert_eq!(session(&["--version", "extra"]).status.code(), Some(2));
}
