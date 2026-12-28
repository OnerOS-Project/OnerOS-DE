//! Notices that nobody has touched the keyboard or pointer for a while. The X
//! server counts and tells us once; nothing here wakes up in between.

use std::time::{Duration, Instant};

use oneros_x11::Result;
use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::protocol::sync::{self, ConnectionExt as _};
use x11rb::rust_connection::RustConnection;

/// How long to put off what should happen while something is watched.
const AGAIN: Duration = Duration::from_secs(60);

pub struct Idle {
    /// The server's counter, in milliseconds. `None` if it has none.
    counter: Option<sync::Counter>,
    alarm: Option<sync::Alarm>,
    after: Duration,
    /// When to look again.
    pub again: Option<Instant>,
}

fn number(value: Duration) -> sync::Int64 {
    let value = value.as_millis() as u64;
    sync::Int64 {
        hi: (value >> 32) as i32,
        lo: value as u32,
    }
}

impl Idle {
    pub fn new(conn: &RustConnection, minutes: u8) -> Result<Self> {
        let mut idle = Self {
            counter: None,
            alarm: None,
            after: Duration::ZERO,
            again: None,
        };
        if conn
            .extension_information(sync::X11_EXTENSION_NAME)?
            .is_some()
        {
            conn.sync_initialize(3, 1)?.reply()?;
            let counters = conn.sync_list_system_counters()?.reply()?.counters;
            idle.counter = counters
                .iter()
                .find(|counter| counter.name == b"IDLETIME")
                .map(|counter| counter.counter);
        }
        idle.set(conn, minutes)?;
        Ok(idle)
    }

    /// Zero minutes turn it off.
    pub fn set(&mut self, conn: &RustConnection, minutes: u8) -> Result<()> {
        let after = Duration::from_secs(60 * u64::from(minutes));
        if after == self.after {
            return Ok(());
        }
        self.after = after;
        self.again = None;
        if let Some(alarm) = self.alarm.take() {
            conn.sync_destroy_alarm(alarm)?;
        }
        let (Some(counter), false) = (self.counter, after.is_zero()) else {
            return Ok(());
        };
        let alarm = conn.generate_id()?;
        let aux = sync::CreateAlarmAux::new()
            .counter(counter)
            .value_type(sync::VALUETYPE::ABSOLUTE)
            .value(number(after))
            // Fires each time the counter passes this value on its way up.
            .test_type(sync::TESTTYPE::POSITIVE_TRANSITION)
            .delta(number(Duration::ZERO))
            .events(1);
        conn.sync_create_alarm(alarm, &aux)?;
        self.alarm = Some(alarm);
        Ok(())
    }

    pub fn is_ours(&self, alarm: sync::Alarm) -> bool {
        self.alarm == Some(alarm)
    }

    pub fn put_off(&mut self) {
        self.again = Some(Instant::now() + AGAIN);
    }

    /// Whether still nobody is there, after it was put off.
    pub fn lasts(&self, conn: &RustConnection) -> Result<bool> {
        let (Some(counter), false) = (self.counter, self.after.is_zero()) else {
            return Ok(false);
        };
        let value = conn.sync_query_counter(counter)?.reply()?.counter_value;
        let value = u64::from(value.hi.max(0) as u32) << 32 | u64::from(value.lo);
        Ok(Duration::from_millis(value) >= self.after)
    }
}
