//! The windows of applications, as the window manager lists them.

use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

use crate::{Result, read32};

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_CLIENT_LIST,
        _NET_CLOSE_WINDOW,
        _NET_WM_PID,
    }
}

/// Longest class that is read, in units of four bytes.
const CLASS: u32 = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Client {
    pub window: Window,
    /// As the application says. Another computer could count differently.
    pub pid: u32,
    pub class: String,
}

/// A connection only for questions about windows.
pub struct Clients {
    conn: RustConnection,
    root: Window,
    atoms: Atoms,
}

impl Clients {
    pub fn new() -> Result<Self> {
        let (conn, number) = x11rb::connect(None)?;
        let root = conn.setup().roots[number].root;
        let atoms = Atoms::new(&conn)?.reply()?;
        Ok(Self { conn, root, atoms })
    }

    /// Windows that name their process.
    pub fn list(&self) -> Result<Vec<Client>> {
        let mut found = Vec::new();
        for window in read32(&self.conn, self.root, self.atoms._NET_CLIENT_LIST)? {
            let pid = read32(&self.conn, window, self.atoms._NET_WM_PID)?;
            let Some(pid) = pid.first().copied().filter(|pid| *pid > 0) else {
                continue;
            };
            let (class, any) = (AtomEnum::WM_CLASS, AtomEnum::ANY);
            let request = self
                .conn
                .get_property(false, window, class, any, 0, CLASS)?;
            let value = request.reply().map(|r| r.value).unwrap_or_default();
            // The instance, then the class, each with a zero at the end.
            let mut names = value.split(|byte| *byte == 0);
            let first = names.next().unwrap_or_default();
            let class = names.next().filter(|name| !name.is_empty());
            let class = String::from_utf8_lossy(class.unwrap_or(first)).into_owned();
            found.push(Client { window, pid, class });
        }
        Ok(found)
    }

    /// Ask an application to close a window. It may ask its user first.
    pub fn close(&self, window: Window) -> Result<()> {
        let kind = self.atoms._NET_CLOSE_WINDOW;
        // The time of the click, and that a tool of the user asks.
        let event = ClientMessageEvent::new(32, window, kind, [0, 2, 0, 0, 0]);
        let mask = EventMask::SUBSTRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_REDIRECT;
        self.conn.send_event(false, self.root, mask, event)?;
        self.conn.flush()?;
        Ok(())
    }
}
