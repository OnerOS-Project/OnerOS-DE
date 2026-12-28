//! What applications look like in our own style.

use oneros_core::entry::Entry;
use oneros_draw::Icon;

/// Icon for the kind of application. The first match counts, from the more
/// specific category to the more general.
pub fn icon(entry: &Entry) -> Option<Icon> {
    [
        ("FileManager", Icon::Files),
        ("Monitor", Icon::Log),
        ("TaskManager", Icon::Tasks),
        ("WebBrowser", Icon::Web),
        ("Email", Icon::Mail),
        ("Calendar", Icon::Calendar),
        ("TerminalEmulator", Icon::Terminal),
        ("IDE", Icon::Code),
        ("Development", Icon::Code),
        ("TextEditor", Icon::Editor),
        ("Game", Icon::Game),
        ("Office", Icon::Office),
        ("Graphics", Icon::Picture),
        ("Player", Icon::Music),
        ("Music", Icon::Music),
        ("Audio", Icon::Music),
        ("AudioVideo", Icon::Video),
        ("Settings", Icon::Settings),
    ]
    .into_iter()
    .find_map(|(category, icon)| entry.is(category).then_some(icon))
}
