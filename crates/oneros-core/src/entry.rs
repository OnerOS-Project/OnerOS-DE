//! Application entries: the parts of the freedesktop.org Desktop Entry format
//! that the shell needs.

/// Name that `OnlyShowIn` and `NotShowIn` use for this desktop.
const DESKTOP: &str = "OnerOS";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// File name without `.desktop`.
    pub id: String,
    pub name: String,
    pub comment: String,
    /// Program and arguments, ready to run.
    pub command: Vec<String>,
    /// Where in the command a file to open goes. Otherwise at the end.
    pub file_at: Option<usize>,
    /// Kinds of files and addresses that it opens.
    pub types: Vec<String>,
    /// The program needs a terminal.
    pub terminal: bool,
    pub categories: Vec<String>,
    /// Program that must exist for the entry to be of use.
    pub try_exec: Option<String>,
    /// Name of its icon in a theme, or an absolute path.
    pub icon: Option<String>,
    /// Class of its windows, if the entry says so.
    pub window_class: Option<String>,
}

impl Entry {
    /// `None` if this is not an application to show. `language` is a code such
    /// as `pl`.
    pub fn parse(id: &str, text: &str, language: &str) -> Option<Self> {
        let mut entry = Self {
            id: id.to_owned(),
            ..Self::default()
        };
        let (mut name, mut comment) = (None, None);
        let (mut kind, mut hidden) = (None, false);
        let localized = |key: &str, plain: &str| {
            key.strip_prefix(plain)
                .and_then(|k| k.strip_prefix('['))
                .and_then(|k| k.strip_suffix(']'))
                == Some(language)
        };
        // Only the first group counts; others describe further actions.
        let lines = text
            .lines()
            .map(str::trim)
            .skip_while(|line| *line != "[Desktop Entry]")
            .skip(1)
            .take_while(|line| !line.starts_with('['));
        for line in lines {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let (key, value) = (key.trim_end(), value.trim_start());
            let lists_us = || value.split(';').any(|desktop| desktop == DESKTOP);
            match key {
                "Type" => kind = Some(value),
                "Name" => entry.name = unescape(value),
                "Comment" => entry.comment = unescape(value),
                "Exec" => (entry.command, entry.file_at) = command(value)?,
                "Terminal" => entry.terminal = value == "true",
                "TryExec" => entry.try_exec = Some(unescape(value)),
                "StartupWMClass" => entry.window_class = Some(unescape(value)),
                "Icon" => entry.icon = Some(unescape(value)).filter(|icon| !icon.is_empty()),
                "NoDisplay" | "Hidden" => hidden |= value == "true",
                "OnlyShowIn" => hidden |= !lists_us(),
                "NotShowIn" => hidden |= lists_us(),
                "Categories" => entry.categories = list(value),
                "MimeType" => entry.types = list(value),
                _ if localized(key, "Name") => name = Some(unescape(value)),
                _ if localized(key, "Comment") => comment = Some(unescape(value)),
                _ => {}
            }
        }
        entry.name = name.unwrap_or(entry.name);
        entry.comment = comment.unwrap_or(entry.comment);
        let usable = kind == Some("Application")
            && !hidden
            && !entry.name.is_empty()
            && !entry.command.is_empty();
        usable.then_some(entry)
    }

    /// Program and arguments that open a file. `terminal` runs those that need
    /// one.
    pub fn opening(&self, path: &str, terminal: Option<&Self>) -> Option<Vec<String>> {
        let mut words = self.command.clone();
        let at = self.file_at.unwrap_or(words.len()).min(words.len());
        words.insert(at, path.to_owned());
        if self.terminal {
            let mut inside = terminal?.command.clone();
            inside.push("-e".to_owned());
            words.splice(0..0, inside);
        }
        Some(words)
    }

    pub fn is(&self, category: &str) -> bool {
        self.categories.iter().any(|c| c == category)
    }

    /// Whether a window with this class belongs to the application.
    pub fn owns(&self, class: &str) -> bool {
        let program = self.command.first().map_or("", |p| base_name(p));
        self.is_named(class) || program.eq_ignore_ascii_case(class)
    }

    /// Like [`Self::owns`], but without looking at the program, which several
    /// applications can share.
    pub fn is_named(&self, class: &str) -> bool {
        // Reverse domain names: `org.gnome.Nautilus` has windows of that class
        // or of `nautilus`.
        let short = self.id.rsplit('.').next().unwrap_or(&self.id);
        self.window_class
            .iter()
            .map(String::as_str)
            .chain([self.id.as_str(), short])
            .any(|own| own.eq_ignore_ascii_case(class))
    }

    /// Whether the name contains the text, ignoring case and accents. The
    /// comment and the names of file and icon count by the beginnings of words,
    /// so that "log" and "menedżer plików" find our own programs too.
    pub fn matches(&self, text: &str) -> bool {
        let text = fold(text.trim());
        if fold(&self.name).contains(&text) {
            return true;
        }
        let icon = self.icon.as_deref().unwrap_or_default();
        let more = fold(&format!("{} {} {icon}", self.comment, self.id));
        text.chars().count() >= 3
            && text.split_whitespace().all(|wanted| {
                let mut words = more.split(|c: char| !c.is_alphanumeric());
                words.any(|word| word.starts_with(wanted))
            })
    }
}

fn base_name(program: &str) -> &str {
    program.rsplit('/').next().unwrap_or(program)
}

/// Lower case without the accents of Polish and its neighbours.
pub fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'ą' | 'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'ć' | 'č' | 'ç' => 'c',
            'ď' => 'd',
            'ę' | 'é' | 'è' | 'ê' | 'ë' | 'ě' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ł' | 'ľ' | 'ĺ' => 'l',
            'ń' | 'ň' | 'ñ' => 'n',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ő' | 'ø' => 'o',
            'ř' | 'ŕ' => 'r',
            'ś' | 'š' => 's',
            'ť' => 't',
            'ú' | 'ù' | 'û' | 'ü' | 'ů' | 'ű' => 'u',
            'ý' | 'ÿ' => 'y',
            'ź' | 'ż' | 'ž' => 'z',
            other => other,
        })
        .collect()
}

fn unescape(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match (c, c == '\\') {
            (_, true) => match chars.next() {
                Some('s' | 'n' | 't' | 'r') => result.push(' '),
                Some(other) => result.push(other),
                None => {}
            },
            // Names are drawn on one line.
            _ if c.is_control() => {}
            _ => result.push(c),
        }
    }
    result
}

/// Values between semicolons.
fn list(value: &str) -> Vec<String> {
    let parts = value.split(';').map(str::trim);
    parts.filter(|p| !p.is_empty()).map(str::to_owned).collect()
}

/// Split an `Exec` value into words, and find the place of a file among them.
/// Nothing is ever passed to a shell. `None` if a quote is not closed.
fn command(value: &str) -> Option<(Vec<String>, Option<usize>)> {
    // The general escapes come first: `\\` in the file is one backslash.
    let value = value.replace("\\\\", "\\");
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quoted = false;
    let mut file_at = None;
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                word.get_or_insert_default();
            }
            '\\' if quoted => word.get_or_insert_default().extend(chars.next()),
            ' ' | '\t' if !quoted => words.extend(word.take()),
            // Other codes stand for the icon, the name and what is obsolete.
            '%' => match chars.next() {
                Some('%') => word.get_or_insert_default().push('%'),
                Some('f' | 'F' | 'u' | 'U') if word.is_none() => file_at = Some(words.len()),
                _ => {}
            },
            _ => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    (!quoted).then_some((words, file_at))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILES: &str = "# comment\n[Desktop Entry]\nType=Application\nName=Files\n\
        Name[pl]=Pliki\nName[de]=Dateien\nComment[pl]=Foldery\nExec=nautilus --new-window %U\n\
        Categories=GNOME;FileManager;\n[Desktop Action new]\nName=Other\nExec=other\n";

    fn entry(extra: &str) -> Option<Entry> {
        let text = format!("[Desktop Entry]\nType=Application\nName=X\nExec=x\n{extra}");
        Entry::parse("x", &text, "pl")
    }

    #[test]
    fn reads_the_first_group_in_the_users_language() {
        let files = Entry::parse("org.gnome.Nautilus", FILES, "pl").unwrap();
        assert_eq!(
            (files.name.as_str(), files.comment.as_str()),
            ("Pliki", "Foldery")
        );
        assert_eq!(files.command, ["nautilus", "--new-window"]);
        assert!(files.is("FileManager") && !files.is("File"));
        assert_eq!(Entry::parse("x", FILES, "fr").unwrap().name, "Files");
    }

    #[test]
    fn leaves_out_what_should_not_be_shown() {
        assert!(entry("").is_some());
        assert!(entry("OnlyShowIn=GNOME;OnerOS;").is_some());
        for hidden in [
            "NoDisplay=true",
            "Hidden=true",
            "Type=Link",
            "OnlyShowIn=GNOME;",
            "NotShowIn=KDE;OnerOS",
            "Exec=",
            "Exec=\"open",
            "Name=",
        ] {
            assert_eq!(entry(hidden), None, "{hidden}");
        }
        assert_eq!(Entry::parse("x", "Name=X\nExec=x", "pl"), None);
        assert_eq!(Entry::parse("x", "", "pl"), None);
    }

    #[test]
    fn splits_commands_without_a_shell() {
        for (value, expected) in [
            ("app %F --name=%c", vec!["app", "--name="]),
            (
                r#""/opt/my app/run" "a \"b\"" 100%%"#,
                vec!["/opt/my app/run", "a \"b\"", "100%"],
            ),
            (
                r#"sh -c "echo \\$HOME; rm x""#,
                vec!["sh", "-c", "echo $HOME; rm x"],
            ),
            ("app \"\"", vec!["app", ""]),
            ("app %", vec!["app"]),
        ] {
            assert_eq!(command(value).unwrap().0, expected, "{value}");
        }
        assert_eq!(command("app -x %U -y").unwrap().1, Some(2));
    }

    #[test]
    fn finds_the_application_of_a_window() {
        let files = Entry::parse("org.gnome.Nautilus", FILES, "pl").unwrap();
        for class in ["Nautilus", "org.gnome.nautilus", "nautilus"] {
            assert!(files.owns(class), "{class}");
        }
        assert!(!files.owns("gnome") && !files.owns(""));
        assert!(entry("StartupWMClass=Brave").unwrap().owns("brave"));
    }

    #[test]
    fn search_ignores_case_and_accents() {
        let mut entry = entry("").unwrap();
        entry.name = "Zażółć Łódź".to_owned();
        for text in ["zazolc", "ŁÓDŹ", " lodz ", ""] {
            assert!(entry.matches(text), "{text}");
        }
        assert!(!entry.matches("lodka"));
    }
}
