//! The clock text, and a timer that fires when it has to change.

use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::time::Duration;

use chrono::{DateTime, Datelike, Local, NaiveDate, TimeZone, Timelike};
use nix::errno::Errno;
use nix::sys::time::TimeSpec;
use nix::sys::timerfd::{ClockId, Expiration, TimerFd, TimerFlags, TimerSetTimeFlags};

/// The text in the panel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    pub time: String,
    pub date: String,
}

const DAYS: [&str; 7] = ["pon.", "wt.", "śr.", "czw.", "pt.", "sob.", "niedz."];
const MONTHS: [&str; 12] = [
    "stycznia",
    "lutego",
    "marca",
    "kwietnia",
    "maja",
    "czerwca",
    "lipca",
    "sierpnia",
    "września",
    "października",
    "listopada",
    "grudnia",
];

/// Names on their own, unlike in a date.
const MONTH_NAMES: [&str; 12] = [
    "Styczeń",
    "Luty",
    "Marzec",
    "Kwiecień",
    "Maj",
    "Czerwiec",
    "Lipiec",
    "Sierpień",
    "Wrzesień",
    "Październik",
    "Listopad",
    "Grudzień",
];
const LONG_DAYS: [&str; 7] = [
    "poniedziałek",
    "wtorek",
    "środa",
    "czwartek",
    "piątek",
    "sobota",
    "niedziela",
];

pub fn month_name(date: NaiveDate) -> &'static str {
    MONTH_NAMES[date.month0() as usize]
}

pub fn weekday_name(date: NaiveDate) -> &'static str {
    LONG_DAYS[date.weekday().num_days_from_monday() as usize]
}

/// A date without the year, such as 29 grudnia.
pub fn day_month(date: NaiveDate) -> String {
    format!("{} {}", date.day(), MONTHS[date.month0() as usize])
}

pub fn long_date(date: NaiveDate) -> String {
    let (day, month) = (weekday_name(date), day_month(date));
    format!("{day}, {month} {}", date.year())
}

fn text<Tz: TimeZone>(now: &DateTime<Tz>) -> Clock {
    let day = DAYS[now.weekday().num_days_from_monday() as usize];
    let month = MONTHS[now.month0() as usize];
    Clock {
        time: format!("{:02}:{:02}", now.hour(), now.minute()),
        date: format!("{day} {} {month}", now.day()),
    }
}

/// Wakes the panel once a minute, and when the system time is changed.
pub struct MinuteTimer(TimerFd);

impl MinuteTimer {
    pub fn new() -> io::Result<Self> {
        let flags = TimerFlags::TFD_NONBLOCK | TimerFlags::TFD_CLOEXEC;
        Ok(Self(TimerFd::new(ClockId::CLOCK_REALTIME, flags)?))
    }

    /// The text for now. Sets the timer for the next one.
    pub fn next(&self) -> io::Result<Clock> {
        // Clears an expired timer. Neither error matters: the timer has not
        // expired, or the system time was changed.
        match self.0.wait() {
            Ok(()) | Err(Errno::EAGAIN | Errno::ECANCELED) => {}
            Err(error) => return Err(error.into()),
        }
        let now = Local::now();
        let minute = (now.timestamp().div_euclid(60) + 1) * 60;
        let at = TimeSpec::from_duration(Duration::from_secs(minute.max(0).cast_unsigned()));
        // An absolute time is also right after the computer was asleep.
        self.0.set(
            Expiration::OneShot(at),
            TimerSetTimeFlags::TFD_TIMER_ABSTIME | TimerSetTimeFlags::TFD_TIMER_CANCEL_ON_SET,
        )?;
        Ok(text(&now))
    }
}

impl AsFd for MinuteTimer {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn writes_polish_dates() {
        for (date, time, expected) in [
            ((2026, 12, 27), (22, 48), ("22:48", "niedz. 27 grudnia")),
            ((2027, 1, 4), (0, 5), ("00:05", "pon. 4 stycznia")),
        ] {
            let moment = Utc
                .with_ymd_and_hms(date.0, date.1, date.2, time.0, time.1, 59)
                .unwrap();
            let clock = text(&moment);
            assert_eq!((clock.time.as_str(), clock.date.as_str()), expected);
        }
        let date = NaiveDate::from_ymd_opt(2026, 12, 27).unwrap();
        assert_eq!(long_date(date), "niedziela, 27 grudnia 2026");
        assert_eq!(month_name(date), "Grudzień");
    }

    #[test]
    fn asking_again_before_the_timer_fires_works() {
        let timer = MinuteTimer::new().unwrap();
        timer.next().unwrap();
        timer.next().unwrap();
    }
}
