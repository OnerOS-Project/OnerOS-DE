//! Messages for the log, each with its date and time.

use std::time::{SystemTime, UNIX_EPOCH};

use nix::libc;

/// Local date and time, such as `2026-12-28 22:19:03`.
pub fn now() -> String {
    let passed = SystemTime::now().duration_since(UNIX_EPOCH);
    let seconds = passed.map_or(0, |passed| passed.as_secs()) as libc::time_t;
    // SAFETY: all zeros are a valid `tm`: numbers and a null pointer.
    let mut parts: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both point to values of ours that live through the call.
    unsafe { libc::localtime_r(&raw const seconds, &raw mut parts) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        parts.tm_year + 1900,
        parts.tm_mon + 1,
        parts.tm_mday,
        parts.tm_hour,
        parts.tm_min,
        parts.tm_sec
    )
}

/// Like `eprintln!`, with the time in front.
#[macro_export]
macro_rules! note {
    ($($message:tt)*) => {
        eprintln!("{} {}", $crate::log::now(), format_args!($($message)*))
    };
}

#[cfg(test)]
mod tests {
    #[test]
    fn times_have_a_fixed_form() {
        let form: String = super::now()
            .chars()
            .map(|c| if c.is_ascii_digit() { '0' } else { c })
            .collect();
        assert_eq!(form, "0000-00-00 00:00:00");
    }
}
