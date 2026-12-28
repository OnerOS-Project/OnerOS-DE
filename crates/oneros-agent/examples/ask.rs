//! Asks for one password through the agent, in place of polkit. For a nested
//! session with a bus of its own: `ask SOCKET UID...`, where the agent has the
//! same socket in `ONEROS_AGENT_TEST`.
#![allow(clippy::expect_used)]

#[path = "../tests/stand_in/mod.rs"]
mod stand_in;

use rustbus::connection::Timeout;

fn main() {
    let mut arguments = std::env::args().skip(1);
    let socket = arguments.next().expect("a socket");
    let uids: Vec<u32> = arguments.map(|uid| uid.parse().expect("a uid")).collect();
    stand_in::helper(socket.as_ref());
    let mut polkit = stand_in::Polkit::new();
    println!("session {}", polkit.take());
    let mut call = polkit.begin(&uids);
    let serial = stand_in::send(&mut polkit.conn, &mut call);
    let error = stand_in::result(&mut polkit.conn, serial, Timeout::Infinite);
    println!("{}", error.as_deref().unwrap_or("allowed"));
}
