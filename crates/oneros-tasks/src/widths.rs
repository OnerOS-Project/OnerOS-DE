//! Widths of columns that somebody has changed: `tasks.conf` among our settings.
//!
//! ```text
//! memory = 210
//! advanced.unit = 160
//! ```

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use oneros_core::settings;

use crate::rows::Column;

const FILE: &str = "tasks.conf";
const ADVANCED: &str = "advanced.";

const NAMES: [(Column, &str); 9] = [
    (Column::State, "state"),
    (Column::Processor, "processor"),
    (Column::Nice, "nice"),
    (Column::Number, "number"),
    (Column::Memory, "memory"),
    (Column::Disk, "disk"),
    (Column::Unit, "unit"),
    (Column::Waits, "waits"),
    (Column::Priority, "priority"),
];

/// In logical pixels, apart for the simple and the advanced view.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Widths(HashMap<(bool, Column), f32>);

pub fn path() -> Option<PathBuf> {
    Some(settings::directory()?.join(FILE))
}

impl Widths {
    pub fn get(&self, advanced: bool, column: Column) -> Option<f32> {
        self.0.get(&(advanced, column)).copied()
    }

    pub fn set(&mut self, advanced: bool, column: Column, width: f32) {
        self.0.insert((advanced, column), width);
    }

    pub fn reset(&mut self, advanced: bool) {
        self.0.retain(|(one, _), _| *one != advanced);
    }

    /// Lines that make no sense are left out: none of this is worth an error.
    fn parse(text: &str) -> Self {
        let line = |line: &str| {
            let (key, value) = line.split_once('=')?;
            let key = key.trim();
            let (advanced, name) = match key.strip_prefix(ADVANCED) {
                Some(name) => (true, name),
                None => (false, key),
            };
            let (column, _) = NAMES.iter().find(|(_, known)| *known == name)?;
            let width: f32 = value.trim().parse().ok()?;
            let fits = (10.0..4000.0).contains(&width);
            fits.then_some(((advanced, *column), width))
        };
        Self(text.lines().filter_map(line).collect())
    }

    fn write(&self) -> String {
        let mut text = String::new();
        for (advanced, start) in [(false, ""), (true, ADVANCED)] {
            for (column, name) in NAMES {
                if let Some(width) = self.get(advanced, column) {
                    text += &format!("{start}{name} = {width:.0}\n");
                }
            }
        }
        text
    }

    pub fn load(path: &Path) -> Self {
        Self::parse(&std::fs::read_to_string(path).unwrap_or_default())
    }

    pub fn save(&self, path: &Path) {
        if let Err(error) = settings::replace(path, &self.write()) {
            oneros_core::note!("oneros-tasks: {}: {error}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_what_was_written() {
        let mut widths = Widths::default();
        widths.set(false, Column::Memory, 210.0);
        widths.set(true, Column::Unit, 160.0);
        assert_eq!(widths.write(), "memory = 210\nadvanced.unit = 160\n");
        assert_eq!(Widths::parse(&widths.write()), widths);
        let wrong = "memory\nname = 5\nunit = NaN\ndisk = -4\nnice = 1e9\n";
        assert_eq!(Widths::parse(wrong), Widths::default());
        widths.reset(true);
        assert_eq!(widths.write(), "memory = 210\n");
    }
}
