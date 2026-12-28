//! Longer work, done beside the window.

use std::io::{self, ErrorKind, Read as _, Write as _};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::{ops, trash};

/// How often the window hears of the progress.
const NEWS: Duration = Duration::from_millis(250);
/// More files than this are not counted before the start.
const MOST: u32 = 50_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    Copy,
    Move,
    Trash,
    Restore,
    /// For good. Only what is in the trash.
    Delete,
}

impl Work {
    fn text(self) -> &'static str {
        match self {
            Self::Copy => "Kopiowanie",
            Self::Move => "Przenoszenie",
            Self::Trash => "Przenoszenie do Kosza",
            Self::Restore => "Przywracanie",
            Self::Delete => "Usuwanie",
        }
    }
}

#[derive(Clone, Debug, Default)]
struct Progress {
    done: u64,
    total: u64,
    name: String,
    ended: bool,
    made: Vec<PathBuf>,
    problems: Vec<String>,
}

pub struct Job {
    pub work: Work,
    progress: Arc<Mutex<Progress>>,
    stop: Arc<AtomicBool>,
    /// A byte arrives here when there is something new.
    news: UnixStream,
    thread: Option<JoinHandle<()>>,
}

/// What came of it.
pub struct Outcome {
    pub made: Vec<PathBuf>,
    pub problems: Vec<String>,
}

fn problem(path: &std::path::Path, error: &io::Error) -> String {
    let reason = match error.kind() {
        ErrorKind::PermissionDenied => "brak uprawnień".to_owned(),
        ErrorKind::NotFound => "nie ma takiego pliku".to_owned(),
        ErrorKind::StorageFull => "brak miejsca na dysku".to_owned(),
        ErrorKind::ReadOnlyFilesystem => "dysk jest tylko do odczytu".to_owned(),
        _ => error.to_string(),
    };
    let name = path.file_name().unwrap_or(path.as_os_str());
    format!("{}: {reason}", name.to_string_lossy())
}

pub fn explain(path: &std::path::Path, error: &io::Error) -> String {
    problem(path, error)
}

impl Job {
    /// `folder` is the target of copying and moving.
    pub fn start(work: Work, paths: Vec<PathBuf>, folder: PathBuf) -> io::Result<Self> {
        let (news, mut tell) = UnixStream::pair()?;
        news.set_nonblocking(true)?;
        tell.set_nonblocking(true)?;
        let progress = Arc::new(Mutex::new(Progress::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (theirs, stopping) = (Arc::clone(&progress), Arc::clone(&stop));
        let thread = std::thread::Builder::new()
            .name("job".to_owned())
            .spawn(move || {
                let change = |act: &mut dyn FnMut(&mut Progress)| {
                    act(&mut theirs.lock().unwrap_or_else(PoisonError::into_inner));
                };
                if matches!(work, Work::Copy | Work::Move) {
                    let mut left = MOST;
                    let total = paths.iter().map(|path| ops::size(path, &mut left)).sum();
                    change(&mut |p| p.total = total);
                }
                let mut told = Instant::now();
                for path in &paths {
                    if stopping.load(Ordering::Relaxed) {
                        break;
                    }
                    let mut report = |file: &std::path::Path, bytes| {
                        change(&mut |p| p.done += bytes);
                        if told.elapsed() >= NEWS {
                            told = Instant::now();
                            let name = file.file_name().unwrap_or_default();
                            change(&mut |p| p.name = name.to_string_lossy().into_owned());
                            // Full: the window has not read the last news yet.
                            tell.write_all(b"n").ok();
                        }
                    };
                    let result = match work {
                        Work::Copy => {
                            ops::copy_into(path, &folder, &stopping, &mut report).map(Some)
                        }
                        Work::Move => {
                            ops::move_into(path, &folder, &stopping, &mut report).map(Some)
                        }
                        Work::Trash => trash::home()
                            .and_then(|trash| trash::put(path, &trash))
                            .map(|()| None),
                        Work::Restore => trash::home()
                            .and_then(|trash| trash::restore(path, &trash))
                            .map(Some),
                        Work::Delete => trash::home()
                            .and_then(|trash| trash::delete(path, &trash))
                            .map(|()| None),
                    };
                    match result {
                        Ok(made) => change(&mut |p| p.made.extend(made.clone())),
                        Err(_) if stopping.load(Ordering::Relaxed) => {}
                        Err(error) => change(&mut |p| p.problems.push(problem(path, &error))),
                    }
                }
                change(&mut |p| p.ended = true);
                // The end of the connection is news as well.
            })?;
        Ok(Self {
            work,
            progress,
            stop,
            news,
            thread: Some(thread),
        })
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// For the status bar.
    pub fn text(&self) -> String {
        let progress = self.progress.lock().unwrap_or_else(PoisonError::into_inner);
        let mut text = self.work.text().to_owned();
        if let Some(percent) = (100 * progress.done).checked_div(progress.total) {
            // More than counted if a file grew.
            text += &format!(", {}%", percent.min(100));
        }
        if !progress.name.is_empty() {
            text += &format!(", {}", progress.name);
        }
        text
    }

    /// Clear the news. Returns the outcome at the end.
    pub fn hear(&mut self) -> Option<Outcome> {
        let mut bytes = [0; 64];
        while matches!(self.news.read(&mut bytes), Ok(1..)) {}
        if !self.thread.as_ref().is_some_and(JoinHandle::is_finished) {
            let ended = {
                let progress = self.progress.lock().unwrap_or_else(PoisonError::into_inner);
                progress.ended
            };
            if !ended {
                return None;
            }
        }
        Some(self.finish())
    }

    fn finish(&mut self) -> Outcome {
        let broken = self.thread.take().is_some_and(|t| t.join().is_err());
        let mut progress = self.progress.lock().unwrap_or_else(PoisonError::into_inner);
        let mut problems = std::mem::take(&mut progress.problems);
        if broken {
            problems.push("Błąd programu. Sprawdź pliki.".to_owned());
        }
        Outcome {
            made: std::mem::take(&mut progress.made),
            problems,
        }
    }
}

impl AsFd for Job {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.news.as_fd()
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop();
        if self.thread.is_some() {
            // Tidies up a file that is half copied.
            self.finish();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::tests::Playground;

    #[test]
    fn goes_on_after_a_problem() {
        let p = Playground::new("job");
        let good = p.file("a/x", "x");
        std::fs::create_dir(p.0.join("b")).unwrap();
        let paths = vec![p.0.join("missing"), good];
        let mut job = Job::start(Work::Copy, paths, p.0.join("b")).unwrap();
        let outcome = loop {
            let mut source = [nix::poll::PollFd::new(
                job.as_fd(),
                nix::poll::PollFlags::POLLIN,
            )];
            nix::poll::poll(&mut source, nix::poll::PollTimeout::from(5000_u16)).unwrap();
            if let Some(outcome) = job.hear() {
                break outcome;
            }
        };
        assert_eq!(outcome.made, [p.0.join("b/x")]);
        assert_eq!(outcome.problems, ["missing: nie ma takiego pliku"]);
    }
}
