//! Stands in for polkit and its helper, on a private bus. The real ones never
//! hear of it.

use std::collections::HashMap;
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::fd::{AsRawFd as _, BorrowedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::Duration;

use nix::fcntl::{FcntlArg, FdFlag, fcntl};
use rustbus::connection::{Timeout, get_session_bus_path};
use rustbus::message_builder::MarshalledMessage;
use rustbus::{MessageBuilder, MessageType, RpcConn, standard_messages};

rustbus::dbus_variant_sig!(Value, Text => String; Number => u32);

pub const POLKIT: &str = "org.freedesktop.PolicyKit1";
pub const COOKIE: &str = "7-abc";

pub struct Polkit {
    pub conn: RpcConn,
    /// Where the agent wants to be asked.
    pub agent: (String, String),
}

pub fn connect() -> RpcConn {
    let path = get_session_bus_path().expect("a private bus");
    let limit = Timeout::Duration(Duration::from_secs(10));
    let conn = RpcConn::connect_to_path(path, limit).expect("the bus");
    // SAFETY: the connection outlives this borrow.
    let bus = unsafe { BorrowedFd::borrow_raw(conn.conn().as_raw_fd()) };
    // Or the agent would keep it open.
    fcntl(bus, FcntlArg::F_SETFD(FdFlag::FD_CLOEXEC)).expect("a private connection");
    conn
}

pub fn send(conn: &mut RpcConn, message: &mut MarshalledMessage) -> u32 {
    let sent = conn.send_message(message).expect("send").write_all();
    sent.map_err(|(_, error)| error).expect("send")
}

/// The name of the error, if it is one.
pub fn result(conn: &mut RpcConn, serial: u32, limit: Timeout) -> Option<String> {
    let answer = conn.wait_response(serial, limit).expect("an answer");
    let name = answer.dynheader.error_name;
    assert_eq!(name.is_some(), answer.typ == MessageType::Error);
    name
}

impl Polkit {
    pub fn new() -> Self {
        let mut conn = connect();
        let serial = send(&mut conn, &mut standard_messages::request_name(POLKIT, 0));
        let limit = Timeout::Duration(Duration::from_secs(10));
        assert_eq!(result(&mut conn, serial, limit), None);
        Self {
            conn,
            agent: Default::default(),
        }
    }

    /// The agent registers. Returns its session.
    pub fn take(&mut self) -> String {
        let limit = Timeout::Duration(Duration::from_secs(10));
        let call = self.conn.wait_call(limit).expect("a call");
        let header = &call.dynheader;
        assert_eq!(
            header.member.as_deref(),
            Some("RegisterAuthenticationAgent")
        );
        let ((kind, details), _locale, path) = call
            .body
            .parser()
            .get3::<(String, HashMap<String, Value>), String, String>()
            .expect("a subject, a language and a path");
        assert_eq!(kind, "unix-session");
        self.agent = (header.sender.clone().expect("a sender"), path);
        send(&mut self.conn, &mut header.make_response());
        match details.get("session-id") {
            Some(Value::Text(session)) => session.clone(),
            other => panic!("no session: {other:?}"),
        }
    }

    pub fn call(&self, member: &str) -> MarshalledMessage {
        MessageBuilder::new()
            .call(member)
            .on(self.agent.1.as_str())
            .with_interface("org.freedesktop.PolicyKit1.AuthenticationAgent")
            .at(self.agent.0.as_str())
            .build()
    }

    pub fn begin(&self, uids: &[u32]) -> MarshalledMessage {
        let mut call = self.call("BeginAuthentication");
        let message = "Aby zamontować dysk Kopia (/dev/sdb1), wymagane jest uwierzytelnienie.";
        let pid = std::process::id().to_string();
        let details = HashMap::from([("polkit.subject-pid", pid.as_str())]);
        let users: Vec<_> = uids
            .iter()
            .map(|uid| ("unix-user", HashMap::from([("uid", Value::Number(*uid))])))
            .collect();
        let action = "org.freedesktop.udisks2.filesystem-mount-system";
        call.body.push_param3(action, message, "").expect("texts");
        call.body
            .push_param3(&details, COOKIE, &users)
            .expect("the rest");
        call
    }
}

/// Checks passwords like the helper; the right one is `oneros`.
pub fn helper(socket: &Path) {
    let listener = UnixListener::bind(socket).expect("a socket");
    let check = |mut stream: UnixStream| {
        let mut lines = BufReader::new(stream.try_clone()?).lines();
        let mut line = || lines.next().unwrap_or(Ok(String::new()));
        let (_user, cookie) = (line()?, line()?);
        assert_eq!(cookie, COOKIE);
        stream.write_all(b"PAM_PROMPT_ECHO_OFF Password: \n")?;
        let right = line()? == "oneros";
        std::thread::sleep(Duration::from_millis(400));
        stream.write_all(if right { b"SUCCESS\n" } else { b"FAILURE\n" })
    };
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            // The window may be closed at any time.
            check(stream).ok();
        }
    });
}
