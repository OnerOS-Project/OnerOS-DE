//! Registers with polkit on the system bus and starts a window for each of its
//! requests, one after another.

use std::collections::{HashMap, VecDeque};
use std::io::Write as _;
use std::os::fd::{AsFd as _, AsRawFd as _, BorrowedFd};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use nix::errno::Errno;
use nix::fcntl::{FcntlArg, FdFlag, fcntl};
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use oneros_core::lock;
use oneros_x11::Result;
use rustbus::connection::Timeout;
use rustbus::message_builder::{DynamicHeader, MarshalledMessage, MessageType};
use rustbus::wire::unmarshal::traits::Variant;
use rustbus::{MessageBuilder, RpcConn, standard_messages};

use value::Value;

use crate::request::Request;
use crate::{CANCELLED, helper};

const POLKIT: &str = "org.freedesktop.PolicyKit1";
const PATH: &str = "/org/freedesktop/PolicyKit1/Authority";
const AUTHORITY: &str = "org.freedesktop.PolicyKit1.Authority";
const AGENT: &str = "org.freedesktop.PolicyKit1.AuthenticationAgent";
const OURS: &str = "/org/oneros/PolicyKit1/AuthenticationAgent";
const RULE: &str = "type='signal',sender='org.freedesktop.DBus',\
     interface='org.freedesktop.DBus',member='NameOwnerChanged',\
     arg0='org.freedesktop.PolicyKit1'";
const ANSWER: Timeout = Timeout::Duration(Duration::from_secs(10));
/// After a restart of the shell polkit may still know the one before us.
const ATTEMPTS: u32 = 5;
/// Requests that wait for the first one.
const MOST: usize = 8;

/// Away from our `Result`, which the macro would take for the usual one.
mod value {
    rustbus::dbus_variant_sig!(Value, Text => String);
}

fn note(message: impl std::fmt::Display) {
    oneros_core::note!("oneros-agent: {message}");
}

struct Asked {
    /// Of the call, to answer it.
    header: DynamicHeader,
    request: Request,
}

struct Agent {
    conn: RpcConn,
    session: String,
    /// The connection of polkit. Nobody else may ask for passwords.
    polkit: Option<String>,
    waiting: VecDeque<Asked>,
    /// The window that is open. Its output closes when it ends.
    open: Option<(Asked, Child)>,
}

/// Returns if there is nothing to do here.
pub fn run() -> Result<()> {
    let nested = lock::is_nested();
    let test = nested && std::env::var_os(helper::TEST).is_some();
    if nested && !test {
        note("the desktop around this one asks for passwords");
        return Ok(());
    }
    let Ok(session) = std::env::var("XDG_SESSION_ID") else {
        note("no session of logind; programs cannot ask for a password");
        return Ok(());
    };
    let connected = if test {
        RpcConn::session_conn(ANSWER)
    } else {
        RpcConn::system_conn(ANSWER)
    };
    let conn = connected?;
    // SAFETY: the connection outlives this borrow.
    let bus = unsafe { BorrowedFd::borrow_raw(conn.conn().as_raw_fd()) };
    // The windows must not get it.
    fcntl(bus, FcntlArg::F_SETFD(FdFlag::FD_CLOEXEC))?;
    let mut agent = Agent {
        conn,
        session,
        polkit: None,
        waiting: VecDeque::new(),
        open: None,
    };
    agent.call(&mut standard_messages::add_match(RULE))?;
    if !agent.register()? {
        return Ok(());
    }
    agent.serve()
}

/// The first text of an answer, which explains errors.
fn text(message: &MarshalledMessage) -> String {
    message.body.parser().get().unwrap_or_default()
}

/// What polkit wants, from the arguments of `BeginAuthentication`.
fn understand(call: &MarshalledMessage) -> Option<Request> {
    let mut parser = call.body.parser();
    let (action, message, _icon) = parser.get3::<String, String, &str>().ok()?;
    let details: HashMap<String, String> = parser.get().ok()?;
    let cookie: String = parser.get().ok()?;
    let identities: Vec<(String, HashMap<String, Variant<'_, '_>>)> = parser.get().ok()?;
    let users = identities
        .iter()
        .filter(|identity| identity.0 == "unix-user")
        .filter_map(|identity| identity.1.get("uid")?.get().ok())
        .collect();
    let pid = |name| details.get(name).and_then(|pid: &String| pid.parse().ok());
    Some(Request {
        action,
        message,
        asker: pid("polkit.subject-pid").or_else(|| pid("polkit.caller-pid")),
        cookie,
        users,
    })
}

/// An error message without a text. `rustbus` 0.19 leaves out the name, and the
/// bus closes the connection for that.
fn refusal(header: &DynamicHeader, name: &str, serial: u32) -> Vec<u8> {
    fn align(bytes: &mut Vec<u8>) {
        bytes.resize(bytes.len().next_multiple_of(8), 0);
    }
    fn text(bytes: &mut Vec<u8>, code: u8, text: &str) {
        align(bytes);
        bytes.extend([code, 1, b's', 0]);
        bytes.extend((text.len() as u32).to_le_bytes());
        bytes.extend(text.as_bytes());
        bytes.push(0);
    }
    // Fields: the name, what this answers, and for whom. They begin at a
    // multiple of eight, as the whole message does.
    let mut fields = Vec::new();
    text(&mut fields, 4, name);
    align(&mut fields);
    fields.extend([5, 1, b'u', 0]);
    fields.extend(header.serial.unwrap_or_default().to_le_bytes());
    if let Some(sender) = &header.sender {
        text(&mut fields, 6, sender);
    }
    // Little endian, an error, nothing to answer, version 1, and no body.
    let mut bytes = vec![b'l', 3, 1, 1, 0, 0, 0, 0];
    bytes.extend(serial.to_le_bytes());
    bytes.extend((fields.len() as u32).to_le_bytes());
    bytes.extend(fields);
    align(&mut bytes);
    bytes
}

impl Agent {
    fn send(&mut self, message: &mut MarshalledMessage) -> Result<u32> {
        let sent = self.conn.send_message(message)?;
        Ok(sent.write_all().map_err(|(_, error)| error)?)
    }

    fn call(&mut self, message: &mut MarshalledMessage) -> Result<MarshalledMessage> {
        let serial = self.send(message)?;
        Ok(self.conn.wait_response(serial, ANSWER)?)
    }

    /// Returns whether polkit takes us.
    fn register(&mut self) -> Result<bool> {
        let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .filter_map(|name| std::env::var(name).ok())
            .find(|value| !value.is_empty())
            .unwrap_or_else(|| "C".to_owned());
        let id = Value::Text(self.session.clone());
        let subject = ("unix-session", HashMap::from([("session-id", id)]));
        for attempt in 1..=ATTEMPTS {
            let mut call = MessageBuilder::new()
                .call("RegisterAuthenticationAgent")
                .on(PATH)
                .with_interface(AUTHORITY)
                .at(POLKIT)
                .build();
            call.body.push_param3(&subject, locale.as_str(), OURS)?;
            let answer = self.call(&mut call)?;
            if !matches!(answer.typ, MessageType::Error) {
                break;
            }
            let name = answer.dynheader.error_name.clone().unwrap_or_default();
            let missing = name == "org.freedesktop.DBus.Error.ServiceUnknown";
            if missing || attempt == ATTEMPTS {
                note(format!(
                    "polkit does not take us: {name}: {}",
                    text(&answer)
                ));
                return Ok(false);
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        let mut call = MessageBuilder::new()
            .call("GetNameOwner")
            .on("/org/freedesktop/DBus")
            .with_interface("org.freedesktop.DBus")
            .at("org.freedesktop.DBus")
            .build();
        call.body.push_param(POLKIT)?;
        let answer = self.call(&mut call)?;
        self.polkit = Some(answer.body.parser().get()?);
        note("ready");
        Ok(true)
    }

    fn serve(&mut self) -> Result<()> {
        loop {
            for mut answer in self.conn.refill_all()? {
                self.send(&mut answer)?;
            }
            while let Some(signal) = self.conn.try_get_signal() {
                if signal.dynheader.member.as_deref() == Some("NameOwnerChanged") {
                    let (_, _, owner) = signal.body.parser().get3::<&str, &str, String>()?;
                    self.polkit = None;
                    // It has started again and forgotten us.
                    if !owner.is_empty() && !self.register()? {
                        return Ok(());
                    }
                }
            }
            while let Some(call) = self.conn.try_get_call() {
                self.called(&call)?;
            }
            self.open_next()?;

            // SAFETY: the connection is not touched while this is borrowed.
            let bus = unsafe { BorrowedFd::borrow_raw(self.conn.conn().as_raw_fd()) };
            let output = self.open.as_ref().and_then(|open| open.1.stdout.as_ref());
            let mut sources = vec![PollFd::new(bus, PollFlags::POLLIN)];
            sources.extend(output.map(|output| PollFd::new(output.as_fd(), PollFlags::POLLIN)));
            match poll(&mut sources, PollTimeout::NONE) {
                Ok(_) | Err(Errno::EINTR) => {}
                Err(error) => return Err(error.into()),
            }
            let ended = sources
                .get(1)
                .is_some_and(|source| source.any() == Some(true));
            if ended && let Some((asked, mut child)) = self.open.take() {
                let status = child.wait()?;
                let cancelled = status.code() == Some(CANCELLED.into());
                let problem = if cancelled { "Cancelled" } else { "Failed" };
                self.answer(&asked.header, (!status.success()).then_some(problem))?;
            }
        }
    }

    fn answer(&mut self, header: &DynamicHeader, problem: Option<&str>) -> Result<()> {
        let Some(problem) = problem else {
            self.send(&mut header.make_response())?;
            return Ok(());
        };
        let serial = self.conn.alloc_serial();
        let message = refusal(header, &format!("{POLKIT}.Error.{problem}"), serial);
        // SAFETY: the connection outlives this borrow.
        let bus = unsafe { BorrowedFd::borrow_raw(self.conn.conn().as_raw_fd()) };
        // Everything before it has been sent completely.
        let mut rest = message.as_slice();
        while !rest.is_empty() {
            match nix::unistd::write(bus, rest) {
                Ok(count) => rest = &rest[count..],
                Err(Errno::EINTR) => {}
                Err(Errno::EAGAIN) => {
                    let mut bus = [PollFd::new(bus, PollFlags::POLLOUT)];
                    poll(&mut bus, PollTimeout::NONE)?;
                }
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }

    fn called(&mut self, call: &MarshalledMessage) -> Result<()> {
        let header = &call.dynheader;
        if header.sender.is_none() || header.sender != self.polkit {
            note("a stranger asks for a password; refused");
            return self.answer(header, Some("NotAuthorized"));
        }
        let member = header.member.as_deref();
        match member.filter(|_| header.interface.as_deref().is_none_or(|i| i == AGENT)) {
            Some("BeginAuthentication") => {
                let request = understand(call).filter(|_| self.waiting.len() < MOST);
                let Some(request) = request else {
                    note("a request that cannot be shown");
                    return self.answer(header, Some("Failed"));
                };
                let header = header.clone();
                self.waiting.push_back(Asked { header, request });
                Ok(())
            }
            Some("CancelAuthentication") => {
                let cookie: String = call.body.parser().get().unwrap_or_default();
                if let Some((_, child)) = self
                    .open
                    .as_mut()
                    .filter(|open| open.0.request.cookie == cookie)
                {
                    // Its request is answered when it is gone.
                    child.kill()?;
                }
                let at = self.waiting.iter().position(|a| a.request.cookie == cookie);
                if let Some(asked) = at.and_then(|at| self.waiting.remove(at)) {
                    self.answer(&asked.header, Some("Cancelled"))?;
                }
                self.answer(header, None)
            }
            _ => self.answer(header, Some("NotSupported")),
        }
    }

    fn open_next(&mut self) -> Result<()> {
        while self.open.is_none()
            && let Some(asked) = self.waiting.pop_front()
        {
            match open(&asked.request) {
                Ok(child) => self.open = Some((asked, child)),
                Err(error) => {
                    note(format!("cannot ask: {error}"));
                    self.answer(&asked.header, Some("Failed"))?;
                }
            }
        }
        Ok(())
    }
}

fn open(request: &Request) -> Result<Child> {
    let mut child = Command::new(std::env::current_exe()?)
        .arg("ask")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    // Not as an argument, which others could read. It fits into the pipe.
    let input = child.stdin.take();
    let written = input.map(|mut input| input.write_all(request.encode().as_bytes()));
    if let Some(Err(error)) = written {
        child.kill().ok();
        child.wait()?;
        return Err(error.into());
    }
    Ok(child)
}
