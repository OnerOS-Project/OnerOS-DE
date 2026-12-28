//! What is done to files: copying, moving, renaming and deleting.
//!
//! Two rules hold everywhere. Nothing is ever overwritten: a name that is taken
//! gets a number. And links are treated as links: what they point to is never
//! copied, moved or deleted.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, FileTimes, OpenOptions};
use std::io::{self, ErrorKind, Read as _, Write as _};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use nix::errno::Errno;
use nix::fcntl::{AT_FDCWD, OFlag, RenameFlags, renameat2};
use oneros_core::folders::first_free;

/// The user has stopped it.
pub fn stopped() -> io::Error {
    io::Error::new(ErrorKind::Interrupted, "przerwano")
}

/// `name`, then `name (2)`, with the ending kept at the end.
pub fn numbered(name: &OsStr, number: u32, is_folder: bool) -> OsString {
    if number == 1 {
        return name.to_owned();
    }
    let path = Path::new(name);
    let mut result = OsString::new();
    match (path.file_stem(), path.extension()) {
        (Some(stem), Some(extension)) if !is_folder => {
            result.push(stem);
            result.push(format!(" ({number})."));
            result.push(extension);
        }
        _ => {
            result.push(name);
            result.push(format!(" ({number})"));
        }
    }
    result
}

/// Whether a name can be given to a file.
pub fn check_name(name: &str) -> Result<(), &'static str> {
    match name {
        "" => Err("Nazwa nie może być pusta."),
        "." | ".." => Err("Ta nazwa jest zajęta przez system."),
        _ if name.contains(['/', '\0']) => Err("Nazwa nie może zawierać ukośnika."),
        _ if name.len() > 255 => Err("Nazwa jest za długa."),
        _ => Ok(()),
    }
}

/// Give a file another place on the same disk. Fails if the name is taken.
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    match renameat2(AT_FDCWD, from, AT_FDCWD, to, RenameFlags::RENAME_NOREPLACE) {
        Ok(()) => Ok(()),
        // Some file systems do not know this flag. Then there is a moment
        // between looking and renaming, which is as good as it gets.
        Err(Errno::EINVAL | Errno::ENOSYS) => {
            if to.symlink_metadata().is_ok() {
                return Err(ErrorKind::AlreadyExists.into());
            }
            fs::rename(from, to)
        }
        Err(error) => Err(error.into()),
    }
}

fn is_other_disk(error: &io::Error) -> bool {
    error.raw_os_error() == Some(Errno::EXDEV as i32)
}

fn name_of(path: &Path) -> io::Result<&OsStr> {
    path.file_name()
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "brak nazwy"))
}

/// Report of a running job: which file, and how many bytes more.
pub type Report<'a> = &'a mut dyn FnMut(&Path, u64);

/// A folder must not be put into itself.
fn check_target(from: &Path, folder: &Path) -> io::Result<()> {
    if from.symlink_metadata()?.is_dir() && folder.canonicalize()?.starts_with(from.canonicalize()?)
    {
        let text = "folder nie może trafić do samego siebie";
        return Err(io::Error::new(ErrorKind::InvalidInput, text));
    }
    Ok(())
}

/// Copy into a folder. Returns the new path.
pub fn copy_into(
    from: &Path,
    folder: &Path,
    stop: &AtomicBool,
    report: Report,
) -> io::Result<PathBuf> {
    check_target(from, folder)?;
    let is_folder = from.symlink_metadata()?.is_dir();
    let name = name_of(from)?;
    // Reserve the name first, so that two copies never mix.
    let to = first_free(|number| {
        let to = folder.join(numbered(name, number, is_folder));
        match to.symlink_metadata() {
            Ok(_) => Err(ErrorKind::AlreadyExists.into()),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                if is_folder {
                    fs::create_dir(&to)?;
                }
                Ok(to)
            }
            Err(error) => Err(error),
        }
    })?;
    let result = if is_folder {
        copy_content(from, &to, stop, report)
    } else {
        copy_one(from, &to, stop, report)
    };
    match result {
        Ok(()) => Ok(to),
        Err(error) => {
            // `to` is a folder that we have made. A failed file is gone already.
            if is_folder && let Err(error) = fs::remove_dir_all(&to) {
                eprintln!("oneros-files: {}: {error}", to.display());
            }
            Err(error)
        }
    }
}

/// Copy a file, link or folder to a name that is free.
fn copy_one(from: &Path, to: &Path, stop: &AtomicBool, report: Report) -> io::Result<()> {
    if stop.load(Ordering::Relaxed) {
        return Err(stopped());
    }
    let kind = from.symlink_metadata()?.file_type();
    if kind.is_symlink() {
        return symlink(fs::read_link(from)?, to);
    }
    if kind.is_dir() {
        fs::create_dir(to)?;
        return copy_content(from, to, stop, report);
    }
    if !kind.is_file() {
        let text = format!(
            "{}: tego rodzaju pliku nie da się skopiować",
            from.display()
        );
        return Err(io::Error::new(ErrorKind::Unsupported, text));
    }
    // Something else may have taken the name since we looked: neither follow a
    // link nor wait for a pipe.
    let mut source = OpenOptions::new()
        .read(true)
        .custom_flags((OFlag::O_NOFOLLOW | OFlag::O_NONBLOCK).bits())
        .open(from)?;
    let about = source.metadata()?;
    if !about.is_file() {
        return Err(ErrorKind::Unsupported.into());
    }
    let mut target = OpenOptions::new()
        .write(true)
        .create_new(true)
        // Nobody else reads it before it is complete.
        .mode(0o600)
        .open(to)?;
    let result = copy_bytes(&mut source, &mut target, stop, &mut |count| {
        report(from, count);
    })
    .and_then(|()| {
        // Some disks, such as USB sticks with FAT, keep neither of these. The
        // content counts. Bits that give the rights of the owner are left out.
        let mode = fs::Permissions::from_mode(about.mode() & 0o777);
        target.set_permissions(mode).ok();
        let times = FileTimes::new().set_modified(about.modified()?);
        target.set_times(times).ok();
        // Tells of a full disk or a removed stick before it is too late.
        target.sync_all()
    });
    if result.is_err() {
        // Half a file is worse than none.
        fs::remove_file(to)?;
    }
    result
}

fn copy_bytes(
    source: &mut File,
    target: &mut File,
    stop: &AtomicBool,
    report: &mut dyn FnMut(u64),
) -> io::Result<()> {
    let mut part = vec![0; 256 * 1024];
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(stopped());
        }
        let count = match source.read(&mut part) {
            Ok(0) => return Ok(()),
            Ok(count) => count,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        target.write_all(&part[..count])?;
        report(count as u64);
    }
}

/// Copy what is in a folder into another one, which is empty.
fn copy_content(from: &Path, to: &Path, stop: &AtomicBool, report: Report) -> io::Result<()> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        copy_one(&entry.path(), &to.join(entry.file_name()), stop, report)?;
    }
    let mode = fs::metadata(from)?.mode() & 0o777;
    // As above.
    fs::set_permissions(to, fs::Permissions::from_mode(mode)).ok();
    Ok(())
}

/// Move into a folder. Returns the new path.
pub fn move_into(
    from: &Path,
    folder: &Path,
    stop: &AtomicBool,
    report: Report,
) -> io::Result<PathBuf> {
    check_target(from, folder)?;
    let name = name_of(from)?;
    if from.parent().map(Path::canonicalize).transpose()? == Some(folder.canonicalize()?) {
        // It is there already.
        return Ok(from.to_owned());
    }
    let is_folder = from.symlink_metadata()?.is_dir();
    let moved = first_free(|number| {
        let to = folder.join(numbered(name, number, is_folder));
        rename(from, &to).map(|()| to)
    });
    match moved {
        Err(error) if is_other_disk(&error) => {
            // The original goes only after the copy is complete.
            let to = copy_into(from, folder, stop, report)?;
            remove(from)?;
            Ok(to)
        }
        result => result,
    }
}

/// Delete for good.
pub fn remove(path: &Path) -> io::Result<()> {
    // A link to a folder is a link: this does not follow it, and neither does
    // `remove_dir_all`.
    if path.symlink_metadata()?.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

/// Bytes in files, for the progress. Stops counting after a while.
pub fn size(path: &Path, left: &mut u32) -> u64 {
    let Some(rest) = left.checked_sub(1) else {
        return 0;
    };
    *left = rest;
    let Ok(about) = path.symlink_metadata() else {
        return 0;
    };
    if about.is_file() {
        return about.len();
    }
    if !about.is_dir() {
        return 0;
    }
    let entries = fs::read_dir(path).into_iter().flatten().flatten();
    entries.map(|entry| size(&entry.path(), left)).sum()
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub struct Playground(pub PathBuf);

    impl Playground {
        pub fn new(name: &str) -> Self {
            let name = format!("oneros-files-{name}-{}", std::process::id());
            let root = std::env::temp_dir().join(name);
            fs::create_dir_all(&root).unwrap();
            Self(root)
        }

        pub fn file(&self, name: &str, text: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        }

        pub fn read(&self, name: &str) -> String {
            fs::read_to_string(self.0.join(name)).unwrap_or_else(|_| "-".to_owned())
        }
    }

    impl Drop for Playground {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    static GO: AtomicBool = AtomicBool::new(false);

    fn copy(from: &Path, to: &Path) -> io::Result<PathBuf> {
        copy_into(from, to, &GO, &mut |_, _| {})
    }

    fn shift(from: &Path, to: &Path) -> io::Result<PathBuf> {
        move_into(from, to, &GO, &mut |_, _| {})
    }

    #[test]
    fn nothing_is_overwritten() {
        let p = Playground::new("over");
        let (a, _) = (p.file("a/x.txt", "new"), p.file("b/x.txt", "old"));
        let b = p.0.join("b");
        assert!(copy(&a, &b).unwrap().ends_with("x (2).txt"));
        assert!(copy(&a, &b).unwrap().ends_with("x (3).txt"));
        assert!(shift(&a, &b).unwrap().ends_with("x (4).txt"));
        assert!(!a.exists());
        let texts = ["b/x.txt", "b/x (2).txt", "b/x (4).txt"].map(|n| p.read(n));
        assert_eq!(texts, ["old", "new", "new"]);
        let (x, y) = (b.join("x.txt"), b.join("x (2).txt"));
        let error = rename(&x, &y).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        // A link that leads nowhere takes the name too.
        symlink("/nowhere", b.join("y")).unwrap();
        assert!(rename(&x, &b.join("y")).is_err());
    }

    #[test]
    fn folders_are_copied_with_links_as_links() {
        let p = Playground::new("tree");
        p.file("a/in/x.txt", "x");
        let outside = p.file("outside", "keep");
        symlink(&outside, p.0.join("a/link")).unwrap();
        symlink(p.0.join("a"), p.0.join("a/circle")).unwrap();
        let mode = fs::Permissions::from_mode(0o4750);
        fs::set_permissions(p.0.join("a/in/x.txt"), mode).unwrap();
        fs::create_dir(p.0.join("b")).unwrap();
        let new = copy(&p.0.join("a"), &p.0.join("b")).unwrap();
        assert_eq!(p.read("b/a/in/x.txt"), "x");
        let about = fs::metadata(new.join("in/x.txt")).unwrap();
        assert_eq!(about.mode() & 0o7777, 0o750);
        assert!(new.join("link").is_symlink() && new.join("circle").is_symlink());
        // Deleting does not go through links.
        remove(&new.join("link")).unwrap();
        remove(&new).unwrap();
        assert_eq!(p.read("outside"), "keep");
        assert_eq!(p.read("a/in/x.txt"), "x");
    }

    #[test]
    fn a_folder_does_not_go_into_itself() {
        let p = Playground::new("self");
        p.file("a/b/x", "x");
        for act in [copy, shift] {
            assert!(act(&p.0.join("a"), &p.0.join("a/b")).is_err());
            assert!(act(&p.0.join("a"), &p.0.join("a")).is_err());
        }
        // Its own folder: a second copy, but nothing to move.
        assert!(copy(&p.0.join("a"), &p.0).unwrap().ends_with("a (2)"));
        assert!(shift(&p.0.join("a"), &p.0).unwrap().ends_with("a"));
        assert_eq!(p.read("a/b/x"), "x");
    }

    #[test]
    fn stopping_leaves_no_halves() {
        let p = Playground::new("stop");
        p.file("a/x", "x");
        fs::create_dir(p.0.join("b")).unwrap();
        let stop = AtomicBool::new(true);
        for from in ["a", "a/x"] {
            let result = copy_into(&p.0.join(from), &p.0.join("b"), &stop, &mut |_, _| {});
            assert_eq!(result.unwrap_err().kind(), ErrorKind::Interrupted);
        }
        // Also in the middle of a file.
        p.file("big", &"x".repeat(600 * 1024));
        let stop = AtomicBool::new(false);
        let mut report = |_: &Path, _| stop.store(true, Ordering::Relaxed);
        copy_into(&p.0.join("big"), &p.0.join("b"), &stop, &mut report).unwrap_err();
        assert_eq!(fs::read_dir(p.0.join("b")).unwrap().count(), 0);
        assert_eq!(p.read("a/x"), "x");
    }

    #[test]
    fn a_pipe_does_not_block() {
        let p = Playground::new("pipe");
        let pipe = p.0.join("pipe");
        nix::unistd::mkfifo(&pipe, nix::sys::stat::Mode::S_IRWXU).unwrap();
        fs::create_dir(p.0.join("b")).unwrap();
        assert!(copy(&pipe, &p.0.join("b")).is_err());
        assert!(shift(&pipe, &p.0.join("b")).is_ok(), "moving is fine");
    }

    #[test]
    fn names() {
        let name = |n: &str, folder| numbered(OsStr::new(n), 2, folder);
        assert_eq!(name("a.tar.gz", false), "a.tar (2).gz");
        assert_eq!(name(".bashrc", false), ".bashrc (2)");
        assert_eq!(name("v1.2", true), "v1.2 (2)");
        for bad in ["", ".", "..", "a/b", &"x".repeat(256)] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
        assert!(check_name("zażółć gęślą.txt").is_ok());
    }
}
