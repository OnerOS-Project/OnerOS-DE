//! Entries of a log, and how to read them.

use chrono::{DateTime, Local, NaiveDateTime};

/// More of a message is cut off.
const LONGEST: usize = 8 * 1024;
/// A field larger than this means that the data are damaged.
const MOST: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Other,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub time: Option<NaiveDateTime>,
    /// The program, as far as it is known.
    pub source: String,
    pub unit: String,
    pub pid: String,
    pub level: Level,
    pub message: String,
}

impl Record {
    fn new() -> Self {
        Self {
            time: None,
            source: String::new(),
            unit: String::new(),
            pid: String::new(),
            level: Level::Other,
            message: String::new(),
        }
    }

    /// For the clipboard.
    pub fn text(&self) -> String {
        let time = self
            .time
            .map(|t| t.format("%Y-%m-%d %H:%M:%S ").to_string());
        let pid = match &self.pid[..] {
            "" => String::new(),
            pid => format!("[{pid}]"),
        };
        let source = match &self.source[..] {
            "" => String::new(),
            source => format!("{source}{pid}: "),
        };
        format!("{}{source}{}", time.unwrap_or_default(), self.message)
    }
}

/// Text without what terminals use for colours, and without control characters.
fn clean(data: &[u8]) -> String {
    let data = &data[..data.len().min(LONGEST)];
    let text = String::from_utf8_lossy(data);
    let mut result = String::with_capacity(text.len());
    let mut characters = text.trim_end().chars();
    while let Some(c) = characters.next() {
        match c {
            '\u{1b}' => {
                if characters.next() == Some('[') {
                    // Up to the letter that ends the sequence.
                    characters.by_ref().find(|c| ('@'..='~').contains(c));
                }
            }
            '\t' => result.push_str("    "),
            '\n' => result.push('\n'),
            c if c.is_control() => {}
            c => result.push(c),
        }
    }
    result
}

/// What the data are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// `journalctl -o export`.
    Journal,
    /// One entry in each line.
    Lines,
}

/// Turns data that arrive in pieces into entries.
pub struct Parser {
    format: Format,
    data: Vec<u8>,
    record: Record,
    /// Something of `record` has been read.
    begun: bool,
    /// The last time that a line told.
    last: Option<NaiveDateTime>,
}

/// The data make no sense.
#[derive(Debug, PartialEq, Eq)]
pub struct Damaged;

impl Parser {
    pub fn new(format: Format) -> Self {
        Self {
            format,
            data: Vec::new(),
            record: Record::new(),
            begun: false,
            last: None,
        }
    }

    pub fn feed(&mut self, data: &[u8]) -> Result<Vec<Record>, Damaged> {
        self.data.extend_from_slice(data);
        let mut records = Vec::new();
        let mut at = 0;
        while let Some(length) = self.data[at..].iter().position(|b| *b == b'\n') {
            let line = &self.data[at..at + length];
            let next = at + length + 1;
            if self.format == Format::Lines {
                if !line.is_empty() {
                    let mut record = from_line(line);
                    // Programs of others tell no time. It is not before that of
                    // the last message that has one.
                    record.time = record.time.or(self.last);
                    self.last = record.time;
                    records.push(record);
                }
                at = next;
                continue;
            }
            if line.is_empty() {
                at = next;
                if std::mem::take(&mut self.begun) {
                    records.push(std::mem::replace(&mut self.record, Record::new()));
                }
                continue;
            }
            self.begun = true;
            if let Some(equals) = line.iter().position(|b| *b == b'=') {
                set(&mut self.record, &line[..equals], &line[equals + 1..]);
                at = next;
                continue;
            }
            // A name alone: the length and then the value follow, which can
            // hold line breaks.
            let Some(size) = self.data.get(next..next + 8) else {
                break;
            };
            let size = size.iter().rev().fold(0, |sum, b| sum << 8 | u64::from(*b));
            let size = usize::try_from(size).ok().filter(|s| *s <= MOST);
            let start = next + 8;
            let end = start + size.ok_or(Damaged)?;
            if self.data.len() <= end {
                break;
            }
            let name = at..at + length;
            set(&mut self.record, &self.data[name], &self.data[start..end]);
            at = end + 1;
        }
        self.data.drain(..at);
        if self.data.len() > MOST + 1024 {
            return Err(Damaged);
        }
        Ok(records)
    }
}

fn set(record: &mut Record, name: &[u8], value: &[u8]) {
    match name {
        b"MESSAGE" => record.message = clean(value),
        b"PRIORITY" => {
            record.level = match value {
                b"0" | b"1" | b"2" | b"3" => Level::Error,
                b"4" => Level::Warning,
                _ => Level::Other,
            }
        }
        b"SYSLOG_IDENTIFIER" => record.source = clean(value),
        b"_COMM" if record.source.is_empty() => record.source = clean(value),
        b"_PID" => record.pid = clean(value),
        b"_SYSTEMD_UNIT" if record.unit.is_empty() => record.unit = clean(value),
        // Says more than the unit of the whole user session.
        b"_SYSTEMD_USER_UNIT" => record.unit = clean(value),
        b"__REALTIME_TIMESTAMP" => {
            let time = std::str::from_utf8(value).ok().and_then(|t| t.parse().ok());
            let time = time.and_then(DateTime::from_timestamp_micros);
            record.time = time.map(|time| time.with_timezone(&Local).naive_local());
        }
        _ => {}
    }
}

/// Such as `2026-12-28 22:19:03 oneros-wm: cannot …` or `[   12.3] (EE) …`.
fn from_line(line: &[u8]) -> Record {
    let mut record = Record::new();
    record.message = clean(line);
    if let Some((time, rest)) = record.message.split_at_checked(20)
        && let Ok(time) = NaiveDateTime::parse_from_str(time, "%Y-%m-%d %H:%M:%S ")
    {
        let rest = rest.to_owned();
        (record.time, record.message) = (Some(time), rest);
    }
    // The X server marks errors and warnings.
    if record.message.contains("(EE)") {
        record.level = Level::Error;
    } else if record.message.contains("(WW)") {
        record.level = Level::Warning;
    }
    if let Some((source, rest)) = record.message.split_once(": ") {
        let is_name = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        if !source.is_empty() && source.len() <= 32 && source.chars().all(is_name) {
            let (source, rest) = (source.to_owned(), rest.to_owned());
            record.source = source;
            record.message = rest;
        }
    }
    record
}

#[cfg(test)]
mod tests {
    use super::*;

    fn journal() -> Vec<u8> {
        let mut data = b"__CURSOR=s=1\n__REALTIME_TIMESTAMP=1700000000000000\nPRIORITY=3\n\
            _COMM=bash\nSYSLOG_IDENTIFIER=demo\n_PID=42\nMESSAGE=a=b\n\n"
            .to_vec();
        data.extend(b"PRIORITY=4\nMESSAGE\n\x07\0\0\0\0\0\0\0one\n\ntw\n_COMM=x\n\n");
        data
    }

    #[test]
    fn reads_the_journal_in_any_pieces() {
        let data = journal();
        for size in [1, 2, 7, data.len()] {
            let mut parser = Parser::new(Format::Journal);
            let mut records = Vec::new();
            for part in data.chunks(size) {
                records.extend(parser.feed(part).unwrap());
            }
            assert_eq!(records.len(), 2, "{size}");
            let (first, second) = (&records[0], &records[1]);
            assert_eq!((&first.source[..], &first.message[..]), ("demo", "a=b"));
            assert_eq!(first.level, Level::Error);
            assert!(first.time.is_some() && first.text().ends_with(" demo[42]: a=b"));
            assert_eq!(
                (&second.source[..], &second.message[..]),
                ("x", "one\n\ntw")
            );
            assert_eq!((second.level, second.time), (Level::Warning, None));
        }
    }

    #[test]
    fn refuses_a_size_that_cannot_be() {
        let mut parser = Parser::new(Format::Journal);
        let result = parser.feed(b"MESSAGE\n\xff\xff\xff\xff\xff\xff\xff\x7fx\n");
        assert_eq!(result, Err(Damaged));
    }

    #[test]
    fn reads_lines() {
        let mut parser = Parser::new(Format::Lines);
        let data = "oneros-wm: zażółć: x\n\n[ 1.2] (EE) bad: thing\n\x1b[31mred\x1b[0m\x07\nhalf";
        let records = parser.feed(data.as_bytes()).unwrap();
        let read: Vec<_> = records
            .iter()
            .map(|r| (&r.source[..], &r.message[..]))
            .collect();
        let expected = [
            ("oneros-wm", "zażółć: x"),
            ("", "[ 1.2] (EE) bad: thing"),
            ("", "red"),
        ];
        assert_eq!(read, expected);
        assert_eq!(records[1].level, Level::Error);
        assert_eq!(parser.feed(b" line\n").unwrap()[0].message, "half line");
    }

    #[test]
    fn lines_have_times() {
        let mut parser = Parser::new(Format::Lines);
        let lines = "old\n2026-12-28 22:19:03 oneros-wm: ready\nGtk-WARNING: x\n";
        let records = parser.feed(lines.as_bytes()).unwrap();
        assert_eq!(records[0].time, None);
        assert_eq!(records[1].source, "oneros-wm");
        assert_eq!(records[1].message, "ready");
        assert_eq!(records[1].text(), "2026-12-28 22:19:03 oneros-wm: ready");
        assert_eq!(records[2].time, records[1].time);
    }
}
