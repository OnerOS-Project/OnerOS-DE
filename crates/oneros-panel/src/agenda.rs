//! Days off and the events of the calendar, kept as iCalendar (RFC 5545), so
//! that other programs can read them. Only a part of the format is understood;
//! everything else in the file stays as it is.

use std::io::{self, ErrorKind, Read};
use std::path::PathBuf;
use std::time::SystemTime;

use chrono::{Datelike, Days, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Utc};

const MAX_BYTES: u64 = 4 << 20;
const START: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//OnerOS//Calendar//PL\r\n";
const END: &str = "END:VCALENDAR\r\n";
/// When a day begins for reminders of events without a time.
const MORNING: u32 = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub name: String,
    pub day: NaiveDate,
    pub last_day: NaiveDate,
    /// From and to; `None` for the whole day.
    pub time: Option<(NaiveTime, NaiveTime)>,
    /// Minutes before the start.
    pub remind: Option<u32>,
    /// Repeats by a rule that we do not follow. Only the first time is shown.
    pub repeats: bool,
}

impl Event {
    pub fn new(name: &str, day: NaiveDate) -> Self {
        Self {
            name: name.to_owned(),
            day,
            last_day: day,
            time: None,
            remind: None,
            repeats: false,
        }
    }

    /// The time and name in one line.
    pub fn line(&self) -> String {
        match self.time {
            Some((from, _)) => format!("{} {}", from.format("%H:%M"), self.name),
            None => self.name.clone(),
        }
    }

    pub fn start(&self) -> NaiveDateTime {
        let morning = NaiveTime::from_hms_opt(MORNING, 0, 0).unwrap_or_default();
        self.day.and_time(self.time.map_or(morning, |time| time.0))
    }

    fn write(&self, id: &str) -> String {
        let mut text = String::from("BEGIN:VEVENT\r\n");
        let mut line = |line: String| fold_into(&mut text, &line);
        line(format!("UID:{id}@oneros"));
        line(format!("DTSTAMP:{}", Utc::now().format("%Y%m%dT%H%M%SZ")));
        match self.time {
            Some((from, to)) => {
                let format = "%Y%m%dT%H%M%S";
                let (from, to) = (self.day.and_time(from), self.last_day.and_time(to));
                line(format!("DTSTART:{}", from.format(format)));
                line(format!("DTEND:{}", to.format(format)));
            }
            None => {
                // The end is the first day after the event.
                let end = self.last_day.succ_opt().unwrap_or(self.last_day);
                line(format!("DTSTART;VALUE=DATE:{}", self.day.format("%Y%m%d")));
                line(format!("DTEND;VALUE=DATE:{}", end.format("%Y%m%d")));
            }
        }
        let name = escape(&self.name);
        line(format!("SUMMARY:{name}"));
        if let Some(minutes) = self.remind {
            line("BEGIN:VALARM".to_owned());
            line("ACTION:DISPLAY".to_owned());
            line(format!("DESCRIPTION:{name}"));
            line(format!("TRIGGER:-PT{minutes}M"));
            line("END:VALARM".to_owned());
        }
        text + "END:VEVENT\r\n"
    }

    /// `None` without a start that we understand.
    fn read(raw: &str) -> Option<Self> {
        let mut event = Self::new("", NaiveDate::MIN);
        let (mut start, mut end) = (None, None);
        let mut inside = Vec::new();
        for line in unfold(raw).lines() {
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            let key = name.split(';').next().unwrap_or(name).to_ascii_uppercase();
            match (key.as_str(), inside.len()) {
                ("BEGIN", _) => inside.push(value.to_ascii_uppercase()),
                ("END", _) => {
                    inside.pop();
                }
                ("DTSTART", 1) => start = moment(value),
                ("DTEND", 1) => end = moment(value),
                ("SUMMARY", 1) => event.name = unescape(value),
                ("RRULE" | "RDATE", 1) => event.repeats = true,
                ("TRIGGER", 2) if inside[1] == "VALARM" => {
                    event.remind = event.remind.or(minutes_before(value));
                }
                _ => {}
            }
        }
        let (day, from) = start?;
        (event.day, event.last_day) = (day, day);
        match (from, end) {
            (Some(from), Some((last, Some(to)))) if (last, to) >= (day, from) => {
                event.last_day = last;
                event.time = Some((from, to));
            }
            (Some(from), _) => event.time = Some((from, from)),
            (None, Some((after, _))) if after > day => {
                event.last_day = after.pred_opt().unwrap_or(day);
            }
            _ => {}
        }
        Some(event)
    }
}

/// Add a line in pieces of at most 75 bytes, as the format wants.
fn fold_into(text: &mut String, line: &str) {
    let mut used = 0;
    for c in line.chars() {
        if used + c.len_utf8() > 75 {
            *text += "\r\n ";
            used = 1;
        }
        text.push(c);
        used += c.len_utf8();
    }
    *text += "\r\n";
}

fn unfold(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    text.replace("\n ", "").replace("\n\t", "")
}

fn escape(text: &str) -> String {
    let text = text.replace('\\', "\\\\");
    text.replace(';', "\\;").replace(',', "\\,")
}

fn unescape(text: &str) -> String {
    let (mut result, mut chars) = (String::new(), text.chars());
    while let Some(c) = chars.next() {
        result.push(match c {
            '\\' => match chars.next() {
                Some('n' | 'N') | None => ' ',
                Some(c) => c,
            },
            c if c.is_control() => ' ',
            c => c,
        });
    }
    result
}

/// A day, with a time of this computer's time zone if there is one. Named time
/// zones are not looked up.
fn moment(value: &str) -> Option<(NaiveDate, Option<NaiveTime>)> {
    if let Ok(day) = NaiveDate::parse_from_str(value, "%Y%m%d") {
        return Some((day, None));
    }
    let format = "%Y%m%dT%H%M%S";
    let time = match value.strip_suffix('Z') {
        Some(value) => {
            let time = NaiveDateTime::parse_from_str(value, format).ok()?;
            time.and_utc().with_timezone(&Local).naive_local()
        }
        None => NaiveDateTime::parse_from_str(value, format).ok()?,
    };
    Some((time.date(), Some(time.time())))
}

/// Minutes in a duration such as `-PT10M` or `-P1D`. `None` for one after the start.
fn minutes_before(value: &str) -> Option<u32> {
    let value = value.trim();
    let early = value.starts_with('-');
    let value = value.trim_start_matches(['-', '+']).strip_prefix('P')?;
    let (mut total, mut number) = (0_u32, 0_u32);
    for c in value.chars() {
        if let Some(digit) = c.to_digit(10) {
            number = number.checked_mul(10)?.checked_add(digit)?;
            continue;
        }
        let unit = match c {
            'W' => 7 * 24 * 60,
            'D' => 24 * 60,
            'H' => 60,
            'M' => 1,
            'S' | 'T' => 0,
            _ => return None,
        };
        total = total.checked_add(number.checked_mul(unit)?)?;
        number = 0;
    }
    (early || total == 0).then_some(total)
}

/// A piece of the file: an event, or what is between events.
#[derive(Clone, Debug)]
struct Block {
    raw: String,
    event: Option<Event>,
}

fn blocks(text: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut raw = String::new();
    let mut inside = false;
    for line in text.split_inclusive('\n') {
        let word = line.trim_end();
        let starts = !inside && word.eq_ignore_ascii_case("BEGIN:VEVENT");
        let ends_all = !inside && word.eq_ignore_ascii_case("END:VCALENDAR");
        if (starts || ends_all) && !raw.is_empty() {
            let raw = std::mem::take(&mut raw);
            blocks.push(Block { raw, event: None });
        }
        inside |= starts;
        raw += line;
        if inside && word.eq_ignore_ascii_case("END:VEVENT") {
            inside = false;
            let raw = std::mem::take(&mut raw);
            let event = Event::read(&raw);
            blocks.push(Block { raw, event });
        }
    }
    if !raw.is_empty() {
        blocks.push(Block { raw, event: None });
    }
    blocks
}

#[derive(Clone, Debug, Default)]
pub struct Agenda {
    /// Kept in memory only if there is none.
    path: Option<PathBuf>,
    /// The file as it was read last.
    seen: Option<SystemTime>,
    blocks: Vec<Block>,
}

impl Agenda {
    pub fn new(path: Option<PathBuf>) -> Self {
        let mut agenda = Self {
            path,
            ..Self::default()
        };
        if let Err(error) = agenda.update() {
            oneros_core::note!("oneros-panel: cannot read the calendar: {error}");
        }
        agenda
    }

    /// Read the file again if it has changed. Returns whether it has.
    pub fn update(&mut self) -> io::Result<bool> {
        let Some(path) = &self.path else {
            return Ok(false);
        };
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                self.blocks.clear();
                return Ok(self.seen.take().is_some());
            }
            Err(error) => return Err(error),
        };
        let about = file.metadata()?;
        let changed = about.modified()?;
        if self.seen == Some(changed) {
            return Ok(false);
        }
        if about.len() > MAX_BYTES {
            return Err(io::Error::new(ErrorKind::FileTooLarge, "larger than 4 MB"));
        }
        let mut text = String::new();
        file.take(MAX_BYTES).read_to_string(&mut text)?;
        self.blocks = blocks(&text);
        self.seen = Some(changed);
        Ok(true)
    }

    /// Change the newest version of the file, and store it.
    fn change(&mut self, act: impl FnOnce(&mut Vec<Block>)) -> io::Result<()> {
        // An unreadable file is not overwritten.
        self.update()?;
        let mut blocks = self.blocks.clone();
        act(&mut blocks);
        if let Some(path) = &self.path {
            let text: String = blocks.iter().map(|block| block.raw.as_str()).collect();
            oneros_core::settings::replace(path, &text)?;
            self.seen = path.metadata()?.modified().ok();
        }
        self.blocks = blocks;
        Ok(())
    }

    pub fn add(&mut self, event: Event) -> io::Result<()> {
        let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        let raw = event.write(&since.map_or(0, |t| t.as_nanos()).to_string());
        self.change(|blocks| {
            let plain = |raw: &str| Block {
                raw: raw.to_owned(),
                event: None,
            };
            if blocks.is_empty() {
                blocks.extend([plain(START), plain(END)]);
            }
            let is_end = |b: &Block| b.raw.trim_start().to_ascii_uppercase().starts_with("END:");
            let at = blocks.iter().rposition(is_end).unwrap_or(blocks.len());
            let event = Some(event);
            blocks.insert(at, Block { raw, event });
        })
    }

    pub fn remove(&mut self, event: &Event) -> io::Result<()> {
        self.change(|blocks| {
            let at = blocks.iter().position(|b| b.event.as_ref() == Some(event));
            if let Some(at) = at {
                blocks.remove(at);
            }
        })
    }

    fn events(&self) -> impl Iterator<Item = &Event> {
        self.blocks.iter().filter_map(|block| block.event.as_ref())
    }

    /// The events of a day: those for the whole day first, then by time.
    pub fn on(&self, day: NaiveDate) -> Vec<&Event> {
        let here = |event: &&Event| (event.day..=event.last_day).contains(&day);
        let mut events: Vec<_> = self.events().filter(here).collect();
        events.sort_by_key(|event| event.time);
        events
    }

    pub fn has(&self, day: NaiveDate) -> bool {
        self.events()
            .any(|event| (event.day..=event.last_day).contains(&day))
    }

    pub fn count(&self, year: i32) -> usize {
        self.events().filter(|e| e.day.year() == year).count()
    }

    /// Events to remind of now, if that was last done at `before`. Those that
    /// have begun do not count.
    pub fn due(&self, before: Option<NaiveDateTime>, now: NaiveDateTime) -> Vec<Event> {
        let wanted = |event: &&Event| {
            let Some(remind) = event.remind else {
                return false;
            };
            let start = event.start();
            let at = start.checked_sub_signed(TimeDelta::minutes(remind.into()));
            let begun = now.signed_duration_since(start) >= TimeDelta::minutes(1);
            at.is_some_and(|at| at <= now && before.is_none_or(|before| at > before)) && !begun
        };
        self.events().filter(wanted).cloned().collect()
    }
}

fn easter(year: i32) -> Option<NaiveDate> {
    // The Gregorian calculation of Meeus, Jones and Butcher.
    let (a, b, c) = (year % 19, year / 100, year % 100);
    let h = (19 * a + b - b / 4 - (b - (b + 8) / 25 + 1) / 3 + 15) % 30;
    let l = (32 + 2 * (b % 4) + 2 * (c / 4) - h - c % 4) % 7;
    let n = h + l - 7 * ((a + 11 * h + 22 * l) / 451) + 114;
    NaiveDate::from_ymd_opt(year, n as u32 / 31, n as u32 % 31 + 1)
}

/// The name of a public holiday in Poland.
pub fn holiday(day: NaiveDate) -> Option<&'static str> {
    Some(match (day.month(), day.day()) {
        (1, 1) => "Nowy Rok",
        (1, 6) => "Trzech Króli",
        (5, 1) => "Święto Pracy",
        (5, 3) => "Święto Konstytucji",
        (8, 15) => "Wniebowzięcie NMP",
        (11, 1) => "Wszystkich Świętych",
        (11, 11) => "Święto Niepodległości",
        (12, 24) => "Wigilia",
        (12, 25) => "Boże Narodzenie",
        (12, 26) => "Drugi dzień świąt",
        _ => {
            let easter = easter(day.year()).filter(|_| (3..=6).contains(&day.month()))?;
            match day.signed_duration_since(easter).num_days() {
                0 => "Wielkanoc",
                1 => "Poniedziałek Wielkanocny",
                49 => "Zielone Świątki",
                60 => "Boże Ciało",
                _ => return None,
            }
        }
    })
}

/// Sundays and public holidays.
pub fn is_free(day: NaiveDate) -> bool {
    day.weekday() == chrono::Weekday::Sun || holiday(day).is_some()
}

/// The weeks that a month touches, from Monday.
pub fn weeks(month: NaiveDate) -> Vec<NaiveDate> {
    let first = month.week(chrono::Weekday::Mon).first_day();
    let next = month.checked_add_months(chrono::Months::new(1));
    let days = next.map_or(31, |next| next.signed_duration_since(first).num_days());
    let day = |n| first.checked_add_days(Days::new(n)).unwrap_or(first);
    (0..(days as u64).div_ceil(7) * 7).map(day).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    fn time(hour: u32, minute: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(hour, minute, 0).unwrap()
    }

    #[test]
    fn holidays_move_with_easter() {
        for (year, month, day) in [(2024, 3, 31), (2025, 4, 20), (2026, 4, 5), (2038, 4, 25)] {
            assert_eq!(holiday(date(year, month, day)), Some("Wielkanoc"));
        }
        assert_eq!(holiday(date(2026, 6, 4)), Some("Boże Ciało"));
        assert!(is_free(date(2026, 12, 27)) && !is_free(date(2026, 12, 28)));
        assert_eq!(weeks(date(2026, 12, 1)).len(), 35);
        assert_eq!(weeks(date(2027, 2, 1)).len(), 28);
        assert_eq!(weeks(date(2026, 3, 1)).len(), 42);
    }

    #[test]
    fn what_is_not_ours_stays_in_the_file() {
        let path = std::env::temp_dir().join(format!("oneros-agenda-{}.ics", std::process::id()));
        let foreign = "BEGIN:VCALENDAR\r\nX-NAME:Praca\r\nBEGIN:VTODO\r\nSUMMARY:x\r\nEND:VTODO\r\n\
            BEGIN:VEVENT\r\nDTSTART;TZID=Europe/Warsaw:20261229T100000\r\n\
            DTEND;TZID=Europe/Warsaw:20261229T113000\r\nLOCATION:Biuro\r\n\
            SUMMARY:Odbi\u{f3}r\\, m\r\n ebli\r\nRRULE:FREQ=DAILY\r\nBEGIN:VALARM\r\n\
            SUMMARY:nie to\r\nTRIGGER:-PT1H30M\r\nEND:VALARM\r\nEND:VEVENT\r\n\
            BEGIN:VEVENT\r\nSUMMARY:bez dnia\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        std::fs::write(&path, foreign).unwrap();
        let mut agenda = Agenda::new(Some(path.clone()));
        let day = date(2026, 12, 29);
        let [event] = agenda.on(day)[..] else {
            panic!("{agenda:?}");
        };
        assert_eq!(event.line(), "10:00 Odbiór, mebli");
        assert_eq!(event.time, Some((time(10, 0), time(11, 30))));
        assert_eq!(event.remind, Some(90));
        assert!(event.repeats);

        let name = "Zażółć; gęślą, jaźń \\ i jeszcze trochę, żeby linia była za długa na jeden raz";
        let mut own = Event::new(name, day);
        (own.time, own.remind) = (Some((time(9, 5), time(10, 0))), Some(1440));
        agenda.add(own.clone()).unwrap();
        let mut whole = Event::new("Wolne", day);
        whole.last_day = date(2026, 12, 31);
        agenda.add(whole.clone()).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.ends_with("END:VEVENT\r\nEND:VCALENDAR\r\n"));
        assert!(text.lines().all(|line| line.len() <= 75), "{text}");

        // Another program sees the same, and so do we after that.
        let read = Agenda::new(Some(path.clone()));
        assert_eq!(read.on(day)[..2], [&whole, &own]);
        assert!(read.has(date(2026, 12, 31)) && !read.has(date(2027, 1, 1)));
        assert_eq!(read.count(2026), 3);
        agenda.remove(&own).unwrap();
        agenda.remove(&whole).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), foreign);

        // A file that cannot be read is left alone.
        std::fs::write(&path, b"\xff\xfe").unwrap();
        assert!(agenda.add(own).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"\xff\xfe");
        std::fs::remove_file(&path).unwrap();
        assert!(agenda.update().unwrap());
        assert!(!agenda.has(day));
    }

    #[test]
    fn reminds_once_and_not_too_late() {
        let mut agenda = Agenda::default();
        let day = date(2026, 12, 29);
        let mut event = Event::new("Kino", day);
        (event.time, event.remind) = (Some((time(18, 0), time(20, 0))), Some(10));
        agenda.add(event).unwrap();
        agenda.add(Event::new("Bez", day)).unwrap();
        let at = |hour, minute| day.and_time(time(hour, minute));
        assert!(agenda.due(None, at(17, 49)).is_empty());
        assert_eq!(agenda.due(Some(at(17, 49)), at(17, 50)).len(), 1);
        assert!(agenda.due(Some(at(17, 50)), at(17, 51)).is_empty());
        // The computer was off or asleep.
        assert_eq!(agenda.due(None, at(17, 58)).len(), 1);
        assert_eq!(agenda.due(None, at(18, 0)).len(), 1);
        assert!(agenda.due(None, at(18, 1)).is_empty());
    }

    #[test]
    fn durations_are_understood() {
        for (text, minutes) in [
            ("-PT10M", Some(10)),
            ("-P1D", Some(1440)),
            ("-P1W", Some(10080)),
            ("-P1DT2H", Some(1560)),
            ("PT0S", Some(0)),
            ("PT5M", None),
            ("-PT99999999999M", None),
            ("20261229T100000Z", None),
        ] {
            assert_eq!(minutes_before(text), minutes, "{text}");
        }
    }
}
