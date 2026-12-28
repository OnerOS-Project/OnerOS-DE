//! Finds files by name in the home directory, only while someone is searching.

use std::collections::VecDeque;
use std::io::{Read as _, Write as _};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use oneros_core::entry::fold;

/// More is not useful to look through.
const MOST_RESULTS: usize = 200;
/// Bounds the time and disk use of one search.
const MOST_ENTRIES: usize = 300_000;
/// Results are shown in groups, not one by one.
const GROUP: Duration = Duration::from_millis(100);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub path: PathBuf,
    pub folder: bool,
}

pub enum News {
    Found(Vec<Found>),
    Done,
}

/// News with the number of the search.
type Report = (u64, News);

/// Searches in a thread. The newest search stops all earlier ones.
pub struct Search {
    current: Arc<AtomicU64>,
    sender: Sender<Report>,
    reports: Receiver<Report>,
    /// Wakes the main loop.
    wake: (UnixStream, UnixStream),
}

impl Search {
    pub fn new() -> std::io::Result<Self> {
        let wake = UnixStream::pair()?;
        wake.0.set_nonblocking(true)?;
        wake.1.set_nonblocking(true)?;
        let (sender, reports) = channel();
        Ok(Self {
            current: Arc::default(),
            sender,
            reports,
            wake,
        })
    }

    /// Look for names that contain the text, ignoring case and accents.
    pub fn start(&self, home: PathBuf, text: &str) -> std::io::Result<()> {
        let number = self.current.fetch_add(1, Ordering::Relaxed) + 1;
        let current = Arc::clone(&self.current);
        let sender = self.sender.clone();
        let mut wake = self.wake.1.try_clone()?;
        let text = fold(text.trim());
        std::thread::Builder::new()
            .name("search".to_owned())
            .spawn(move || {
                let mut tell = |news| {
                    // Fails only when the panel ends, or is about to wake anyway.
                    let _ = sender.send((number, news));
                    let _ = wake.write(&[1]);
                };
                let wanted = || current.load(Ordering::Relaxed) == number;
                walk(home, &text, wanted, |found| tell(News::Found(found)));
                tell(News::Done);
            })?;
        Ok(())
    }

    pub fn stop(&self) {
        self.current.fetch_add(1, Ordering::Relaxed);
    }

    /// What the present search has found since the last call.
    pub fn news(&mut self) -> Vec<News> {
        let mut bytes = [0; 64];
        while matches!(self.wake.0.read(&mut bytes), Ok(count) if count > 0) {}
        let current = self.current.load(Ordering::Relaxed);
        self.reports
            .try_iter()
            .filter_map(|(number, news)| (number == current).then_some(news))
            .collect()
    }
}

impl AsFd for Search {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.wake.0.as_fd()
    }
}

/// Go through the folders, the upper ones first. Hidden ones are left out, and
/// links are not followed, so that this always ends.
fn walk(home: PathBuf, text: &str, wanted: impl Fn() -> bool, mut tell: impl FnMut(Vec<Found>)) {
    let mut folders = VecDeque::from([home]);
    let (mut seen, mut results) = (0, 0);
    let mut group = Vec::new();
    let mut last = Instant::now();
    while let Some(folder) = folders.pop_front() {
        // Folders that may not be read are passed over.
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if !wanted() || seen > MOST_ENTRIES || results >= MOST_RESULTS {
                break;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') {
                continue;
            }
            let folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if fold(&name).contains(text) {
                results += 1;
                let path = entry.path();
                group.push(Found { path, folder });
            }
            if folder {
                folders.push_back(entry.path());
            }
        }
        if !wanted() {
            return;
        }
        if !group.is_empty() && last.elapsed() >= GROUP {
            tell(std::mem::take(&mut group));
            last = Instant::now();
        }
        if seen > MOST_ENTRIES || results >= MOST_RESULTS {
            break;
        }
    }
    if !group.is_empty() {
        tell(group);
    }
}

/// The home directory.
pub fn home() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    Some(home).filter(|path| Path::is_absolute(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("oneros-{name}-{}", std::process::id()));
        std::fs::create_dir_all(root.join("Zdjęcia/żółte")).unwrap();
        std::fs::create_dir_all(root.join(".ukryte")).unwrap();
        for file in [
            "Zdjęcia/żółte/Żółw.png",
            ".ukryte/zolw.txt",
            "notatka zolw.txt",
        ] {
            std::fs::write(root.join(file), "x").unwrap();
        }
        // A link back must not lead to an endless search.
        std::os::unix::fs::symlink(&root, root.join("Zdjęcia/w kółko")).unwrap();
        root
    }

    #[test]
    fn finds_names_without_accents_and_skips_hidden_folders() {
        let root = tree("walk");
        let mut found = Vec::new();
        walk(root.clone(), "zol", || true, |group| found.extend(group));
        std::fs::remove_dir_all(&root).unwrap();
        let mut names: Vec<_> = found
            .iter()
            .map(|f| {
                (
                    f.path.strip_prefix(&root).unwrap().to_str().unwrap(),
                    f.folder,
                )
            })
            .collect();
        names.sort_unstable();
        let expected = [
            ("Zdjęcia/żółte", true),
            ("Zdjęcia/żółte/Żółw.png", false),
            ("notatka zolw.txt", false),
        ];
        assert_eq!(names, expected);
    }

    #[test]
    fn only_the_newest_search_reports() {
        let root = tree("search");
        let mut search = Search::new().unwrap();
        search.start(root.clone(), "notatka").unwrap();
        search.start(root.clone(), "żółw").unwrap();
        let (mut names, mut done) = (Vec::new(), 0);
        let end = Instant::now() + Duration::from_secs(5);
        while done == 0 && Instant::now() < end {
            for news in search.news() {
                match news {
                    News::Found(found) => {
                        names.extend(
                            found
                                .into_iter()
                                .map(|f| f.path.file_name().unwrap().to_owned()),
                        );
                    }
                    News::Done => done += 1,
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        std::fs::remove_dir_all(&root).unwrap();
        names.sort_unstable();
        assert_eq!(
            (names, done),
            (vec!["notatka zolw.txt".into(), "Żółw.png".into()], 1)
        );
        search.stop();
        assert!(search.news().is_empty());
    }
}
