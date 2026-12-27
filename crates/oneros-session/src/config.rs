//! The session file: which components to run and how to treat their failures.
//!
//! ```text
//! # Comments take a whole line.
//! [wm]
//! exec = oneros-wm --option
//! critical = true
//! restart = true
//! ```

use std::fmt;
use std::io::Read;
use std::path::Path;

const MAX_BYTES: u64 = 64 * 1024;
const MAX_COMPONENTS: usize = 64;

/// One supervised program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Component {
    pub name: String,
    pub program: String,
    pub args: Vec<String>,
    /// The session ends when this component is gone for good.
    pub critical: bool,
    /// Start it again after a failure.
    pub restart: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ConfigError {
    /// Line number, or 0 when the problem is not on one line.
    line: usize,
    message: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line > 0 {
            write!(f, "line {}: ", self.line)?;
        }
        f.write_str(&self.message)
    }
}

impl std::error::Error for ConfigError {}

fn error(line: usize, message: impl Into<String>) -> ConfigError {
    ConfigError {
        line,
        message: message.into(),
    }
}

/// Read and validate a session file.
pub fn load(path: &Path) -> Result<Vec<Component>, ConfigError> {
    let mut text = String::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(MAX_BYTES + 1).read_to_string(&mut text))
        .map_err(|e| error(0, e.to_string()))?;
    if text.len() as u64 > MAX_BYTES {
        return Err(error(0, format!("larger than {MAX_BYTES} bytes")));
    }
    parse(&text)
}

struct Section {
    line: usize,
    name: String,
    exec: Option<Vec<String>>,
    critical: Option<bool>,
    restart: Option<bool>,
}

impl Section {
    fn finish(self) -> Result<Component, ConfigError> {
        let mut words = self.exec.into_iter().flatten();
        let program = words
            .next()
            .ok_or_else(|| error(self.line, format!("[{}] has no exec", self.name)))?;
        Ok(Component {
            name: self.name,
            program,
            args: words.collect(),
            critical: self.critical.unwrap_or(false),
            restart: self.restart.unwrap_or(true),
        })
    }
}

fn parse(text: &str) -> Result<Vec<Component>, ConfigError> {
    let mut components: Vec<Component> = Vec::new();
    let mut section: Option<Section> = None;

    for (number, raw) in (1..).zip(text.lines()) {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            if let Some(done) = section.take() {
                components.push(done.finish()?);
            }
            // Names become log file names, so keep them harmless.
            let valid = (1..=32).contains(&name.len())
                && name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            if !valid {
                return Err(error(
                    number,
                    "a component name is 1 to 32 of a-z, 0-9 and '-'",
                ));
            }
            if components.iter().any(|c| c.name == name) {
                return Err(error(number, format!("[{name}] appears twice")));
            }
            if components.len() == MAX_COMPONENTS {
                return Err(error(
                    number,
                    format!("more than {MAX_COMPONENTS} components"),
                ));
            }
            section = Some(Section {
                line: number,
                name: name.to_owned(),
                exec: None,
                critical: None,
                restart: None,
            });
            continue;
        }

        let (key, value) = line
            .split_once('=')
            .map(|(k, v)| (k.trim(), v.trim()))
            .ok_or_else(|| error(number, "expected [name] or key = value"))?;
        let section = section
            .as_mut()
            .ok_or_else(|| error(number, "a setting must come after a [name] line"))?;
        let repeated = match key {
            "exec" => section.exec.replace(command(value, number)?).is_some(),
            "critical" => section.critical.replace(boolean(value, number)?).is_some(),
            "restart" => section.restart.replace(boolean(value, number)?).is_some(),
            _ => return Err(error(number, format!("unknown setting '{key}'"))),
        };
        if repeated {
            return Err(error(number, format!("'{key}' is set twice")));
        }
    }
    if let Some(done) = section {
        components.push(done.finish()?);
    }
    if !components.iter().any(|c| c.critical) {
        // Nothing could ever end such a session from the inside.
        return Err(error(0, "at least one component must have critical = true"));
    }
    Ok(components)
}

fn command(value: &str, line: usize) -> Result<Vec<String>, ConfigError> {
    // There is no shell, so refuse what would silently mean something else.
    if value.contains(['"', '\'', '\\', '$', '`', '\0']) {
        return Err(error(
            line,
            "exec is split at spaces and does not support quotes, escapes or variables",
        ));
    }
    let words: Vec<_> = value.split_whitespace().map(str::to_owned).collect();
    if words.is_empty() {
        return Err(error(line, "exec is empty"));
    }
    Ok(words)
}

fn boolean(value: &str, line: usize) -> Result<bool, ConfigError> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(error(line, "expected true or false")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_components_in_order_with_defaults() {
        let parsed = parse(
            "# session\n[wm]\nexec = oneros-wm  --fast\ncritical = true\n\n\
             [panel-1]\nexec=panel\nrestart = false\n",
        );
        let component = |name: &str, program: &str, args: &[&str], critical, restart| Component {
            name: name.into(),
            program: program.into(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            critical,
            restart,
        };
        assert_eq!(
            parsed,
            Ok(vec![
                component("wm", "oneros-wm", &["--fast"], true, true),
                component("panel-1", "panel", &[], false, false),
            ])
        );
    }

    #[test]
    fn reports_the_line_of_each_mistake() {
        for (text, line) in [
            ("exec = x", 1),
            ("[wm]\nexec = x\nnonsense", 3),
            ("[wm]\nexec = x\ncolour = red", 3),
            ("[wm]\nexec = x\nexec = y", 3),
            ("[wm]\nexec = x\ncritical = yes", 3),
            ("[wm]\nexec =", 2),
            ("[wm]\nexec = sh -c 'x y'", 2),
            ("[wm]\nexec = $HOME/x", 2),
            ("[../wm]\nexec = x", 1),
            ("[]\nexec = x", 1),
            ("[wm]\nexec = x\n[wm]\nexec = y", 3),
            ("[wm]\ncritical = true", 1),
            ("[wm]\n[panel]\nexec = x", 1),
        ] {
            assert_eq!(parse(text).map_err(|e| e.line), Err(line), "{text:?}");
        }
    }

    #[test]
    fn needs_a_critical_component() {
        assert!(parse("").is_err());
        assert!(parse("[panel]\nexec = x").is_err());
    }

    #[test]
    fn limits_the_number_of_components() {
        let text: String = (0..=MAX_COMPONENTS)
            .map(|n| format!("[c{n}]\nexec = x\ncritical = true\n"))
            .collect();
        assert!(parse(&text).is_err());
    }
}
