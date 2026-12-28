//! What the parts of the shell have in common that other programs reach over the
//! D-Bus of the session: a thread each, which sleeps until there is something.
//! Programs wait for its answer, and never for the shell.

use std::io::{ErrorKind, Read as _, Write as _};
use std::os::fd::{AsFd, AsRawFd as _, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use nix::errno::Errno;
use nix::fcntl::{FcntlArg, FdFlag, fcntl};
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use oneros_core::bus::refusal;
use rustbus::connection::Timeout;
use rustbus::message_builder::{DynamicHeader, MarshalledMessage, MessageType};
use rustbus::{RpcConn, standard_messages};

const ANSWER: Timeout = Timeout::Duration(Duration::from_secs(2));
/// Do not wait behind another program that has the name.
const DO_NOT_QUEUE: u32 = 4;
/// The bus may still know the shell before us, after a restart.
const ATTEMPTS: u32 = 10;
const AGAIN: Duration = Duration::from_millis(200);
/// We do not want an answer to a call.
const NO_REPLY: u8 = 1;
/// Do not start a program only to ask it.
const NO_START: u8 = 2;
const BRIEF: Timeout = Timeout::Duration(Duration::from_secs(1));

pub type Error = Box<dyn std::error::Error + Send + Sync>;

/// The thread, as the shell sees it. It ends when this is dropped.
pub struct Line<Word, News> {
    words: Sender<Word>,
    news: Receiver<News>,
    wake: UnixStream,
}

/// The shell, as the thread sees it.
pub struct End<Word, News> {
    words: Receiver<Word>,
    news: Sender<News>,
    wake: UnixStream,
}

impl<Word: Send + 'static, News: Send + 'static> Line<Word, News> {
    /// `about` says in the log what does not work if the thread fails.
    pub fn start(
        name: &str,
        about: &'static str,
        work: impl FnOnce(&End<Word, News>) -> Result<(), Error> + Send + 'static,
    ) -> std::io::Result<Self> {
        let (wake, far) = UnixStream::pair()?;
        wake.set_nonblocking(true)?;
        far.set_nonblocking(true)?;
        let (words, orders) = channel();
        let (tell, news) = channel();
        let end = End {
            words: orders,
            news: tell,
            wake: far,
        };
        let thread = std::thread::Builder::new().name(name.to_owned());
        thread.spawn(move || {
            if let Err(error) = work(&end) {
                oneros_core::note!("oneros-panel: {about}: {error}");
            }
        })?;
        Ok(Self { words, news, wake })
    }

    pub fn tell(&self, word: Word) {
        // Fails only when the thread has ended, which `news` finds out.
        if self.words.send(word).is_ok() {
            let _ = (&self.wake).write(&[1]);
        }
    }

    /// What came since the last time, and whether there can be more.
    pub fn news(&self) -> (Vec<News>, bool) {
        let open = drain(&self.wake);
        (self.news.try_iter().collect(), open)
    }
}

impl<Word, News> AsFd for Line<Word, News> {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.wake.as_fd()
    }
}

impl<Word, News> End<Word, News> {
    /// Returns whether the shell still listens.
    pub fn tell(&self, news: News) -> bool {
        let sent = self.news.send(news).is_ok();
        // A full pipe wakes the shell as well.
        let _ = (&self.wake).write(&[1]);
        sent
    }

    /// Sleep until something arrives, there or from the shell, at most for this
    /// time. Returns whether the shell has said something.
    pub fn wait(
        &self,
        other: Option<BorrowedFd<'_>>,
        most: Option<Duration>,
    ) -> Result<bool, Error> {
        let mut sources = vec![PollFd::new(self.wake.as_fd(), PollFlags::POLLIN)];
        sources.extend(other.map(|other| PollFd::new(other, PollFlags::POLLIN)));
        let most = most.map_or(PollTimeout::NONE, |most| {
            // Rather too late than too early, which would only wake us again.
            let most = most.as_millis().saturating_add(1);
            PollTimeout::try_from(most).unwrap_or(PollTimeout::MAX)
        });
        match poll(&mut sources, most) {
            Ok(_) | Err(Errno::EINTR) => Ok(sources[0].any() == Some(true)),
            Err(error) => Err(error.into()),
        }
    }

    /// What the shell asks for, or `None` if it is gone.
    pub fn orders(&self) -> Option<Vec<Word>> {
        drain(&self.wake).then(|| self.words.try_iter().collect())
    }
}

/// Returns whether the other end is still there.
fn drain(mut stream: &UnixStream) -> bool {
    let mut bytes = [0; 64];
    loop {
        match stream.read(&mut bytes) {
            Ok(0) => return false,
            Ok(_) => {}
            Err(error) => return error.kind() == ErrorKind::WouldBlock,
        }
    }
}

pub struct Bus {
    pub conn: RpcConn,
}

impl Bus {
    pub fn open() -> Result<Self, Error> {
        Self::with(RpcConn::session_conn(ANSWER))
    }

    /// The bus of the computer, which has NetworkManager and BlueZ.
    pub fn open_system() -> Result<Self, Error> {
        Self::with(RpcConn::system_conn(ANSWER))
    }

    fn with(conn: std::result::Result<RpcConn, rustbus::connection::Error>) -> Result<Self, Error> {
        let conn = match conn {
            Ok(conn) => conn,
            Err(
                rustbus::connection::Error::PathDoesNotExist(_)
                | rustbus::connection::Error::NoAddressFound,
            ) => return Err("there is no D-Bus".into()),
            Err(error) => return Err(error.into()),
        };
        let bus = Self { conn };
        // Programs that the shell starts must not get it.
        fcntl(bus.socket(), FcntlArg::F_SETFD(FdFlag::FD_CLOEXEC))?;
        Ok(bus)
    }

    fn socket(&self) -> BorrowedFd<'_> {
        // SAFETY: the connection is open as long as `self`, which this borrows.
        unsafe { BorrowedFd::borrow_raw(self.conn.conn().as_raw_fd()) }
    }

    pub fn send(&mut self, message: &mut MarshalledMessage) -> Result<u32, Error> {
        let sent = self.conn.send_message(message)?;
        Ok(sent.write_all().map_err(|(_, error)| error)?)
    }

    /// Send a call whose answer does not matter.
    pub fn send_only(&mut self, message: &mut MarshalledMessage) -> Result<(), Error> {
        message.flags |= NO_REPLY;
        self.send(message).map(drop)
    }

    /// Take in what has arrived.
    pub fn read(&mut self) -> Result<(), Error> {
        for mut answer in self.conn.refill_all()? {
            self.send(&mut answer)?;
        }
        Ok(())
    }

    /// Sleep until something arrives. See [`End::wait`].
    pub fn wait<W, N>(&self, end: &End<W, N>, most: Option<Duration>) -> Result<bool, Error> {
        end.wait(Some(self.socket()), most)
    }

    /// Ask and wait, for programs that answer at once. `None` if this one is not
    /// there, refuses or takes too long.
    pub fn ask(
        &mut self,
        message: &mut MarshalledMessage,
    ) -> Result<Option<MarshalledMessage>, Error> {
        message.flags |= NO_START;
        let serial = self.send(message)?;
        match self.conn.wait_response(serial, BRIEF) {
            Ok(answer) => Ok((answer.typ == MessageType::Reply).then_some(answer)),
            Err(rustbus::connection::Error::TimedOut) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub fn take_name(&mut self, name: &str) -> Result<(), Error> {
        for attempt in 1.. {
            let serial = self.send(&mut standard_messages::request_name(name, DO_NOT_QUEUE))?;
            let answer = self.conn.wait_response(serial, ANSWER)?;
            let result: u32 = answer.body.parser().get()?;
            // It is ours now, or was before.
            if [1, 4].contains(&result) {
                return Ok(());
            }
            if attempt == ATTEMPTS {
                break;
            }
            std::thread::sleep(AGAIN);
        }
        Err("another program does this".into())
    }

    pub fn refuse(&mut self, header: &DynamicHeader, problem: &str) -> Result<(), Error> {
        let serial = self.conn.alloc_serial();
        let name = format!("org.freedesktop.DBus.Error.{problem}");
        let to = (header.serial.unwrap_or_default(), header.sender.as_deref());
        let message = refusal(to, &name, serial);
        let bus = self.socket();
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ends_hear_each_other_and_the_end() {
        let line: Line<u32, u32> = Line::start("test", "a test", |end| {
            loop {
                let mut wake = [PollFd::new(end.wake.as_fd(), PollFlags::POLLIN)];
                poll(&mut wake, PollTimeout::NONE)?;
                let Some(words) = end.orders() else {
                    return Ok(());
                };
                for word in words {
                    if word == 0 {
                        return Err("told to".into());
                    }
                    end.tell(word * 2);
                }
            }
        })
        .unwrap();
        let hear = || {
            let mut wake = [PollFd::new(line.as_fd(), PollFlags::POLLIN)];
            poll(&mut wake, 5000_u16).unwrap();
            line.news()
        };
        line.tell(4);
        assert_eq!(hear(), (vec![8], true));
        line.tell(0);
        assert_eq!(hear(), (vec![], false));
    }
}
