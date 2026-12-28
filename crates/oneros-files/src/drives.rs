//! Drives that are not mounted, and mounting them with UDisks.
//!
//! What udev found out about them can be read by everybody, so nothing has to
//! run for the list.

use std::collections::HashSet;
use std::os::fd::{AsFd as _, BorrowedFd};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use crate::places::{Location, unescape};

/// Where udev keeps what it knows. Changes when a drive comes or goes.
pub const UDEV: &str = "/run/udev/data";
const BLOCK: &str = "/sys/class/block";
const HELPER: &str = "udisksctl";
/// Types of partitions that belong to the system: EFI, Microsoft reserved and
/// recovery, BIOS boot.
const SYSTEM: [&str; 4] = [
    "c12a7328-f81f-11d2-ba4b-00a0c93ec93b",
    "e3c9e316-0b5c-4db8-817d-f92df00215ae",
    "de94bba4-06d1-4d40-a16a-bfd50179d6ac",
    "21686148-6449-6e6f-744e-656564454649",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    pub name: String,
    /// Such as `/dev/sdb1`.
    pub device: PathBuf,
    /// Bytes.
    pub total: u64,
    /// Kind of file system.
    pub kind: String,
}

/// What udev says about a drive, if it holds files for people.
fn describe(text: &str, device: &str, total: u64) -> Option<Drive> {
    let find = |key: &str| {
        let line = text
            .lines()
            .find_map(|line| line.strip_prefix("E:")?.strip_prefix(key));
        line.and_then(|rest| rest.strip_prefix('='))
            .filter(|value| !value.is_empty())
    };
    let hidden = ["UDISKS_IGNORE", "UDISKS_PRESENTATION_HIDE"];
    if find("ID_FS_USAGE") != Some("filesystem")
        || find("ID_PART_ENTRY_TYPE").is_some_and(|kind| SYSTEM.contains(&kind))
        || hidden.iter().any(|key| find(key) == Some("1"))
    {
        return None;
    }
    let label = find("ID_FS_LABEL_ENC").map(unhex);
    Some(Drive {
        name: label.unwrap_or_else(|| format!("Dysk {}", crate::listing::size(total))),
        device: Path::new("/dev").join(device),
        total,
        kind: find("ID_FS_TYPE").unwrap_or_default().to_owned(),
    })
}

/// Undo `\x20` and the like.
fn unhex(text: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.bytes().next() {
        let code = rest.strip_prefix("\\x").and_then(|r| r.get(..2));
        let code = code.and_then(|digits| u8::from_str_radix(digits, 16).ok());
        bytes.push(code.unwrap_or(first));
        rest = match code {
            Some(_) => &rest[4..],
            None => rest.get(1..).unwrap_or_default(),
        };
        // Letters of several bytes come as they are.
        if code.is_none() && !first.is_ascii() {
            bytes.pop();
            return text.to_owned();
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Devices that are mounted somewhere, with the place.
fn mounted(mounts: &str) -> impl Iterator<Item = (PathBuf, PathBuf)> + '_ {
    mounts.lines().filter_map(|line| {
        let mut words = line.split(' ');
        let (device, path) = (words.next()?, words.next()?);
        let device = PathBuf::from(unescape(device));
        let device = device.starts_with("/dev").then_some(device)?;
        // `/dev/mapper/x` is a link to the real one.
        let device = device.canonicalize().unwrap_or(device);
        Some((device, unescape(path).into()))
    })
}

fn mounts() -> String {
    std::fs::read_to_string("/proc/self/mounts").unwrap_or_default()
}

pub fn drives() -> Vec<Drive> {
    let mounts = mounts();
    let taken: HashSet<PathBuf> = mounted(&mounts).map(|m| m.0).collect();
    let Ok(devices) = std::fs::read_dir(BLOCK) else {
        return Vec::new();
    };
    let mut drives: Vec<Drive> = devices
        .flatten()
        .filter_map(|device| {
            let name = device.file_name().into_string().ok()?;
            let read = |file: &str| std::fs::read_to_string(device.path().join(file)).ok();
            if name.starts_with("loop") || taken.contains(&Path::new("/dev").join(&name)) {
                return None;
            }
            let number = read("dev")?;
            let about = Path::new(UDEV).join(format!("b{}", number.trim()));
            let about = std::fs::read_to_string(about).ok()?;
            // Always counted in 512 bytes.
            let total = read("size")?.trim().parse::<u64>().ok()? * 512;
            describe(&about, &name, total)
        })
        .collect();
    drives.sort_by(|a, b| a.device.cmp(&b.device));
    drives
}

/// A drive that is being mounted, or let go.
pub struct Change {
    child: Child,
    device: PathBuf,
    name: String,
    mount: bool,
}

/// How that ended: where to go, or what went wrong.
pub type Ended = Result<Option<Location>, String>;

impl Change {
    pub fn start(device: &Path, name: &str, mount: bool) -> Result<Self, String> {
        let mut command = Command::new(HELPER);
        command
            .arg(if mount { "mount" } else { "unmount" })
            .arg("--block-device")
            .arg(device)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        // A test must not make the desktop around it ask for a password.
        if oneros_core::lock::is_nested() {
            command.arg("--no-user-interaction");
        }
        // SAFETY: one async-signal-safe call between fork and exec, without
        // allocations or locks.
        unsafe {
            // Without a terminal the helper cannot ask in the one that the
            // session was started from, where nobody looks.
            command.pre_exec(|| Ok(nix::unistd::setsid().map(drop)?));
        }
        let child = command
            .spawn()
            .map_err(|_| format!("Brak programu {HELPER} (UDisks)."))?;
        Ok(Self {
            child,
            device: device.to_owned(),
            name: name.to_owned(),
            mount,
        })
    }

    pub fn text(&self) -> String {
        let act = if self.mount {
            "Montuję"
        } else {
            "Odmontowuję"
        };
        format!("{act} {}…", self.name)
    }

    /// Ready when it has ended.
    pub fn source(&self) -> Option<BorrowedFd<'_>> {
        self.child.stderr.as_ref().map(|output| output.as_fd())
    }

    /// `None` while it is running.
    pub fn hear(&mut self) -> Option<Ended> {
        let status = match self.child.try_wait() {
            Ok(status) => status?,
            Err(error) => return Some(Err(error.to_string())),
        };
        let mut problem = String::new();
        if let Some(mut output) = self.child.stderr.take() {
            use std::io::Read as _;
            // Only for the message.
            output.read_to_string(&mut problem).ok();
        }
        if !status.success() {
            return Some(Err(explain(&self.name, self.mount, &problem)));
        }
        let place = mounted(&mounts()).find(|m| m.0 == self.device);
        Some(Ok(place
            .filter(|_| self.mount)
            .map(|m| Location::Folder(m.1))))
    }
}

fn explain(name: &str, mount: bool, problem: &str) -> String {
    let act = if mount { "zamontować" } else { "odmontować" };
    let why = if problem.contains("NotAuthorized") {
        "wymaga uprawnień administratora"
    } else if problem.contains("busy") {
        "coś go jeszcze używa"
    } else if problem.contains("AlreadyMounted") {
        "jest już zamontowany"
    } else {
        // The end says most.
        let line = problem.lines().rfind(|line| !line.trim().is_empty());
        line.and_then(|line| line.rsplit(": ").next())
            .unwrap_or("nie wiadomo dlaczego")
    };
    format!("Nie udało się {act} {name}: {why}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_drives_with_files_only() {
        let about = "S:disk/x\nE:ID_FS_LABEL=Moje_dane\nE:ID_FS_LABEL_ENC=Moje\\x20dane\n\
            E:ID_FS_TYPE=ntfs\nE:ID_FS_USAGE=filesystem\n";
        let drive = describe(about, "sdb1", 2_000_000_000).unwrap();
        assert_eq!(
            (drive.name.as_str(), drive.kind.as_str()),
            ("Moje dane", "ntfs")
        );
        assert_eq!(drive.device, Path::new("/dev/sdb1"));
        let plain = "E:ID_FS_USAGE=filesystem\n";
        let drive = describe(plain, "sdb1", 2_000_000_000).unwrap();
        assert_eq!(drive.name, "Dysk 2,0 GB");
        for bad in [
            "E:ID_FS_USAGE=other\nE:ID_FS_TYPE=swap\n".to_owned(),
            format!("{plain}E:ID_PART_ENTRY_TYPE={}\n", SYSTEM[0]),
            format!("{plain}E:UDISKS_IGNORE=1\n"),
            String::new(),
        ] {
            assert_eq!(describe(&bad, "sdb1", 1), None, "{bad}");
        }
        assert_eq!(unhex("Żółw"), "Żółw");
        assert_eq!(unhex("a\\xzz"), "a\\xzz");
    }

    #[test]
    fn says_what_went_wrong() {
        let text = |problem| explain("X", true, problem);
        assert!(text("Error: GDBus.Error:…NotAuthorizedCanObtain: Not").contains("uprawnień"));
        assert!(text("Error mounting: wrong fs type\n\n").ends_with("X: wrong fs type"));
        assert!(text("").contains("nie wiadomo"));
        let list: Vec<_> =
            mounted("/dev/none1 /mnt/a\\040b ext4 rw 0 0\nproc /proc proc\n").collect();
        assert_eq!(list, [("/dev/none1".into(), "/mnt/a b".into())]);
    }
}
