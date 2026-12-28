//! How full the battery is.

use std::path::Path;

/// Percent. `None` without a battery. `directory` is `/sys/class/power_supply`.
pub fn percent(directory: &Path) -> Option<u8> {
    value(directory, "capacity")?.parse().ok()
}

/// Whether it takes energy from the mains, or is full of it.
pub fn is_charging(directory: &Path) -> bool {
    let status = value(directory, "status");
    status.is_some_and(|status| ["Charging", "Full", "Not charging"].contains(&status.as_str()))
}

fn value(directory: &Path, wanted: &str) -> Option<String> {
    let entries = std::fs::read_dir(directory).ok()?;
    entries.flatten().find_map(|supply| {
        let read = |name| std::fs::read_to_string(supply.path().join(name)).ok();
        // Mice and headphones have batteries too.
        let ours = read("type")?.trim() == "Battery"
            && read("scope").is_none_or(|scope| scope.trim() != "Device");
        ours.then(|| Some(read(wanted)?.trim().to_owned()))?
    })
}
