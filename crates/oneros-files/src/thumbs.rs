//! Loads thumbnails beside the window, those that are seen first.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{self, Read as _, Write as _};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use chrono::NaiveDateTime;
use oneros_draw::{Icon, Pixmap};

use crate::cache::{self, Size};
use crate::image::Image;
use crate::listing::Entry;

/// Thumbnails that are kept in memory: at most 64 kB for each normal one.
const KEPT: usize = 240;

/// A state of a file. After a change it has another one.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Wish {
    path: PathBuf,
    size: Size,
    bytes: u64,
    changed: Option<NaiveDateTime>,
}

pub struct Thumb {
    pub picture: Pixmap,
    /// Of the original. Unknown for some that other programs made.
    pub size: Option<(u32, u32)>,
}

#[derive(Default)]
struct Shared {
    waiting: VecDeque<Wish>,
    working: HashSet<Wish>,
    done: Vec<(Wish, Option<Image>)>,
    workers: usize,
}

struct Known {
    /// `None` for files that are no pictures after all.
    thumb: Option<Rc<Thumb>>,
    used: u64,
}

pub struct Thumbs {
    known: HashMap<Wish, Known>,
    shared: Arc<Mutex<Shared>>,
    /// A byte arrives here when there is something new.
    news: UnixStream,
    tell: UnixStream,
    folder: Option<PathBuf>,
    /// Counts the drawings, to forget what was not seen for the longest time.
    time: u64,
    most: usize,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn wish(entry: &Entry, size: Size) -> Option<Wish> {
    let bytes = entry.size.filter(|bytes| *bytes > 0)?;
    (entry.kind().0 == Icon::Picture).then(|| Wish {
        path: entry.path.clone(),
        size,
        bytes,
        changed: entry.changed,
    })
}

impl Thumbs {
    pub fn new() -> io::Result<Self> {
        let (news, tell) = UnixStream::pair()?;
        news.set_nonblocking(true)?;
        tell.set_nonblocking(true)?;
        // The window itself needs a processor too.
        let processors = thread::available_parallelism().map_or(1, usize::from);
        Ok(Self {
            known: HashMap::new(),
            shared: Arc::default(),
            news,
            tell,
            folder: cache::folder(),
            time: 0,
            most: (processors / 2).clamp(1, 3),
        })
    }

    pub fn as_fd(&self) -> BorrowedFd<'_> {
        self.news.as_fd()
    }

    /// What there is for an entry now.
    pub fn get(&self, entry: &Entry, size: Size) -> Option<Rc<Thumb>> {
        let known = self.known.get(&wish(entry, size)?)?;
        known.thumb.clone()
    }

    /// Load these, the most important first, and nothing that was wanted before.
    pub fn want<'a>(&mut self, entries: impl Iterator<Item = (&'a Entry, Size)>) {
        self.time += 1;
        let mut shared = lock(&self.shared);
        shared.waiting.clear();
        for wish in entries.filter_map(|(entry, size)| wish(entry, size)) {
            if let Some(known) = self.known.get_mut(&wish) {
                known.used = self.time;
            } else if !shared.working.contains(&wish)
                && !shared.done.iter().any(|done| done.0 == wish)
            {
                shared.waiting.push_back(wish);
            }
        }
        let wanted = shared.waiting.len().min(self.most);
        for _ in shared.workers..wanted {
            match self.start() {
                Ok(()) => shared.workers += 1,
                Err(error) => {
                    oneros_core::note!("oneros-files: no thumbnails: {error}");
                    break;
                }
            }
        }
    }

    /// The thread ends when nothing is left to do.
    fn start(&self) -> io::Result<()> {
        let (shared, folder) = (Arc::clone(&self.shared), self.folder.clone());
        let mut tell = self.tell.try_clone()?;
        thread::Builder::new()
            .name("thumbnails".to_owned())
            .spawn(move || {
                loop {
                    let next = {
                        let mut shared = lock(&shared);
                        let next = shared.waiting.pop_front();
                        match &next {
                            Some(wish) => drop(shared.working.insert(wish.clone())),
                            None => shared.workers -= 1,
                        }
                        next
                    };
                    let Some(wish) = next else {
                        return release_memory();
                    };
                    // A damaged file may surprise a decoder.
                    let load = || cache::thumbnail(&wish.path, wish.size, folder.as_deref());
                    let image = std::panic::catch_unwind(load).unwrap_or(None);
                    let mut shared = lock(&shared);
                    shared.working.remove(&wish);
                    shared.done.push((wish, image));
                    // Full: the window has not read the last news yet.
                    tell.write_all(b"n").ok();
                }
            })
            .map(drop)
    }

    /// Take over what is ready. Returns whether there was anything.
    pub fn hear(&mut self) -> bool {
        let mut news = [0; 64];
        while matches!(self.news.read(&mut news), Ok(1..)) {}
        let done = std::mem::take(&mut lock(&self.shared).done);
        let some = !done.is_empty();
        for (wish, image) in done {
            let thumb = image.map(|image| {
                Rc::new(Thumb {
                    picture: image.small,
                    size: Some(image.size).filter(|size| size.0 > 0 && size.1 > 0),
                })
            });
            let used = self.time;
            self.known.insert(wish, Known { thumb, used });
        }
        if self.known.len() > KEPT {
            let mut times: Vec<u64> = self.known.values().map(|known| known.used).collect();
            times.sort_unstable();
            // Never what is seen now.
            let oldest = times[times.len() - KEPT].min(self.time.saturating_sub(1));
            self.known.retain(|_, known| known.used > oldest);
        }
        some
    }
}

/// Give the memory of large pictures back to the system.
fn release_memory() {
    #[cfg(target_env = "gnu")]
    // SAFETY: malloc_trim takes no pointers and may be called at any time.
    unsafe {
        libc::malloc_trim(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn loads_what_is_wanted() {
        let folder = std::env::temp_dir().join(format!("oneros-thumbs-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut entries = Vec::new();
        for number in 0..6 {
            let name = format!("{number}.png");
            let path = folder.join(&name);
            if number == 0 {
                std::fs::write(&path, "no picture").unwrap();
            } else {
                Pixmap::new(300, 10 * number)
                    .unwrap()
                    .save_png(&path)
                    .unwrap();
            }
            entries.push(Entry::new(path, name));
        }
        let mut thumbs = Thumbs::new().unwrap();
        thumbs.folder = None;
        let end = Instant::now() + Duration::from_secs(20);
        while thumbs.known.len() < 6 && Instant::now() < end {
            thumbs.want(entries.iter().map(|entry| (entry, Size::Normal)));
            thumbs.hear();
            thread::sleep(Duration::from_millis(5));
        }
        assert!(thumbs.get(&entries[0], Size::Normal).is_none());
        let thumb = thumbs.get(&entries[5], Size::Normal).expect("a thumbnail");
        assert_eq!(thumb.size, Some((300, 50)));
        assert_eq!(thumb.picture.width(), 128);
        // Nothing is loaded twice, and a broken one is not tried again.
        thumbs.want(entries.iter().map(|entry| (entry, Size::Normal)));
        assert!(lock(&thumbs.shared).waiting.is_empty());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
