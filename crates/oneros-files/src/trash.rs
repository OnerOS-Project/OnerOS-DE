//! The trash, as described by the FreeDesktop.org Trash specification 1.0, so
//! that it is the same one as in other programs.

use std::ffi::{OsStr, OsString};
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, ErrorKind, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use chrono::NaiveDateTime;
use nix::unistd::Uid;
use oneros_core::folders::{escape, first_free, unescape};

use crate::ops::{numbered, remove, rename};

const TIME: &str = "%Y-%m-%dT%H:%M:%S";

/// Something in the trash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Where it is now.
    pub path: PathBuf,
    /// Where it was.
    pub from: PathBuf,
    pub deleted: Option<NaiveDateTime>,
}

/// The trash of the user.
pub fn home() -> io::Result<PathBuf> {
    let data = oneros_core::settings::data_home()
        .ok_or_else(|| io::Error::new(ErrorKind::NotFound, "brak katalogu danych"))?;
    Ok(data.join("Trash"))
}

fn private(path: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(path)
}

fn info_name(name: &OsStr) -> OsString {
    let mut name = name.to_owned();
    name.push(".trashinfo");
    name
}

/// The highest folder on the same disk.
fn top(path: &Path) -> io::Result<PathBuf> {
    let mut top = path.canonicalize()?;
    let disk = top.metadata()?.dev();
    while let Some(parent) = top.parent()
        && parent.metadata()?.dev() == disk
    {
        top = parent.to_owned();
    }
    Ok(top)
}

/// Put something into the trash. Never deletes and never copies: it fails if
/// the disk has no trash and does not allow one.
pub fn put(path: &Path, home: &Path) -> io::Result<()> {
    let parent = path.parent().ok_or(ErrorKind::InvalidInput)?;
    let name = path.file_name().ok_or(ErrorKind::InvalidInput)?;
    // Without links on the way, so that it finds back.
    let path = parent.canonicalize()?.join(name);
    if home
        .canonicalize()
        .is_ok_and(|home| home.starts_with(&path))
    {
        let text = "Kosz jest w tym folderze";
        return Err(io::Error::new(ErrorKind::InvalidInput, text));
    }
    private(home)?;
    let same = home.metadata()?.dev() == path.symlink_metadata()?.dev();
    let trash = if same {
        home.to_owned()
    } else {
        let trash = top(parent)?.join(format!(".Trash-{}", Uid::current()));
        private(&trash)?;
        let about = trash.symlink_metadata()?;
        // On a shared disk, somebody else could have made it for us.
        if !about.is_dir() || about.uid() != Uid::current().as_raw() {
            return Err(ErrorKind::PermissionDenied.into());
        }
        trash
    };
    put_into(&path, &trash)
}

fn put_into(path: &Path, trash: &Path) -> io::Result<()> {
    let (files, infos) = (trash.join("files"), trash.join("info"));
    private(&files)?;
    private(&infos)?;
    let name = path.file_name().ok_or(ErrorKind::InvalidInput)?;
    let now = chrono::Local::now().format(TIME);
    let text = format!("[Trash Info]\nPath={}\nDeletionDate={now}\n", escape(path));
    first_free(|number| {
        let name = numbered(name, number, false);
        // The information comes first and reserves the name.
        let info = infos.join(info_name(&name));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&info)?;
        let result = file
            .write_all(text.as_bytes())
            .and_then(|()| rename(path, &files.join(&name)));
        if result.is_err() {
            fs::remove_file(&info)?;
        }
        result
    })
}

fn read(path: PathBuf, infos: &Path) -> Item {
    let info = infos.join(info_name(path.file_name().unwrap_or_default()));
    let text = fs::read_to_string(info).unwrap_or_default();
    let value = |key: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
    };
    let deleted = value("DeletionDate").and_then(|t| NaiveDateTime::parse_from_str(t, TIME).ok());
    let from = value("Path").and_then(unescape).unwrap_or_default();
    Item {
        path,
        from,
        deleted,
    }
}

pub fn list(trash: &Path) -> io::Result<Vec<Item>> {
    let infos = trash.join("info");
    match fs::read_dir(trash.join("files")) {
        Ok(entries) => entries
            .map(|entry| Ok(read(entry?.path(), &infos)))
            .collect(),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

fn forget(path: &Path, trash: &Path) -> io::Result<()> {
    let info = info_name(path.file_name().unwrap_or_default());
    match fs::remove_file(trash.join("info").join(info)) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn check(path: &Path, trash: &Path) -> io::Result<()> {
    // Deleting for good happens only here, and only inside the trash.
    if path.parent() != Some(&trash.join("files")) {
        return Err(io::Error::new(ErrorKind::InvalidInput, "to nie jest Kosz"));
    }
    Ok(())
}

/// Put something back to where it was, under a name that is free.
pub fn restore(path: &Path, trash: &Path) -> io::Result<PathBuf> {
    check(path, trash)?;
    let from = read(path.to_owned(), &trash.join("info")).from;
    let (Some(folder), Some(name), true) = (from.parent(), from.file_name(), from.is_absolute())
    else {
        let text = "nie wiadomo, skąd pochodzi";
        return Err(io::Error::new(ErrorKind::InvalidData, text));
    };
    fs::create_dir_all(folder)?;
    let is_folder = path.symlink_metadata()?.is_dir();
    let to = first_free(|number| {
        let to = folder.join(numbered(name, number, is_folder));
        rename(path, &to).map(|()| to)
    })?;
    forget(path, trash)?;
    Ok(to)
}

/// Delete something in the trash for good.
pub fn delete(path: &Path, trash: &Path) -> io::Result<()> {
    check(path, trash)?;
    remove(path)?;
    forget(path, trash)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::tests::Playground;

    #[test]
    fn things_come_back() {
        let p = Playground::new("trash");
        let trash = p.0.join("Trash");
        let first = p.file("dom/ż 1.txt", "one");
        put(&first, &trash).unwrap();
        let second = p.file("dom/ż 1.txt", "two");
        put(&second, &trash).unwrap();
        assert!(!second.exists());
        let mut items = list(&trash).unwrap();
        items.sort_by_key(|item| item.path.clone());
        assert_eq!(items.len(), 2);
        assert!(
            items
                .iter()
                .all(|i| i.from == second && i.deleted.is_some())
        );
        // Both had the same name.
        for item in &items {
            restore(&item.path, &trash).unwrap();
        }
        let mut texts = [p.read("dom/ż 1.txt"), p.read("dom/ż 1 (2).txt")];
        texts.sort();
        assert_eq!(texts, ["one", "two"]);
        assert!(list(&trash).unwrap().is_empty());
        assert_eq!(fs::read_dir(trash.join("info")).unwrap().count(), 0);
    }

    #[test]
    fn only_the_trash_can_be_deleted() {
        let p = Playground::new("only");
        let trash = p.0.join("Trash");
        let keep = p.file("keep", "keep");
        assert!(delete(&keep, &trash).is_err());
        assert!(delete(&trash.join("files/../../keep"), &trash).is_err());
        assert!(put(&p.0, &trash).is_err(), "the trash is inside");
        assert_eq!(p.read("keep"), "keep");
        put(&keep, &trash).unwrap();
        delete(&trash.join("files/keep"), &trash).unwrap();
        assert!(list(&trash).unwrap().is_empty());
    }

    #[test]
    fn unknown_things_stay() {
        let p = Playground::new("odd");
        let trash = p.0.join("Trash");
        let odd = p.file("Trash/files/odd", "x");
        p.file("Trash/info/odd.trashinfo", "[Trash Info]\nPath=../x\n");
        assert!(restore(&odd, &trash).is_err());
        assert_eq!(p.read("Trash/files/odd"), "x");
    }
}
