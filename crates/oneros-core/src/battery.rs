//! How full the battery is.

use std::path::Path;

/// Percent. `None` without a battery. `directory` is `/sys/class/power_supply`.
pub fn percent(directory: &Path) -> Option<u8> {
    let entries = std::fs::read_dir(directory).ok()?;
    entries.flatten().find_map(|supply| {
        let read = |name| std::fs::read_to_string(supply.path().join(name)).ok();
        // Mice and headphones have batteries too.
        let ours = read("type")?.trim() == "Battery"
            && read("scope").is_none_or(|scope| scope.trim() != "Device");
        ours.then(|| read("capacity")?.trim().parse().ok())?
    })
}
