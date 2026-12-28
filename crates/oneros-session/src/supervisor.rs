//! Starts components, restarts them after failures and stops them in order.
//!
//! Everything happens on one thread around a single `poll`. A timeout is set only
//! while a restart or a forced stop is pending, so an idle session never wakes up.

use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::os::fd::AsFd;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use nix::errno::Errno;
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use nix::sys::signal::{SigSet, Signal, kill, killpg};
use nix::sys::signalfd::{SfdFlags, SignalFd};
use nix::sys::wait::{Id, WaitPidFlag, WaitStatus, waitid};
use nix::unistd::Pid;
use oneros_core::{settings, toolkit};

use crate::config::Component;
use crate::policy::{LIMIT, RestartPolicy};

const OWN_LOG: &str = "oneros-session";
/// The same while it is restarted on request, perhaps because it hangs.
const PATIENCE: Duration = Duration::from_secs(1);
/// Time a component gets to react to SIGTERM before SIGKILL.
const GRACE: Duration = Duration::from_secs(3);

enum State {
    Running(Child),
    Waiting { restart_at: Instant },
    Stopped,
}

struct Supervised {
    spec: Component,
    state: State,
    policy: RestartPolicy,
    /// It is asked to end and will be started again. When to stop asking.
    renewed: Option<Instant>,
}

impl Supervised {
    fn child(&mut self) -> Option<&mut Child> {
        match &mut self.state {
            State::Running(child) => Some(child),
            _ => None,
        }
    }
}

/// Ordinary components stop first, so that they can still save state and close
/// windows while the critical ones keep the display working.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Ordinary,
    Critical,
}

enum Phase {
    Running,
    Stopping {
        stage: Stage,
        /// When to send SIGKILL; `None` once it was sent.
        kill_at: Option<Instant>,
    },
}

pub struct Supervisor {
    signals: SignalFd,
    components: Vec<Supervised>,
    phase: Phase,
    success: bool,
    log_dir: Option<PathBuf>,
    /// Our own messages, for the log viewer.
    own_log: Option<File>,
    started: Instant,
}

impl Supervisor {
    /// Must be called before any thread or child process exists, because it
    /// changes the signal mask that they would inherit.
    pub fn new(specs: Vec<Component>, log_dir: Option<PathBuf>) -> io::Result<Self> {
        let mask: SigSet = [
            Signal::SIGCHLD,
            Signal::SIGTERM,
            Signal::SIGINT,
            Signal::SIGHUP,
            Signal::SIGUSR1,
        ]
        .into_iter()
        .collect();
        mask.thread_block()?;
        let signals = SignalFd::with_flags(&mask, SfdFlags::SFD_NONBLOCK | SfdFlags::SFD_CLOEXEC)?;

        // Components may run in another directory.
        let log_dir = log_dir.map(std::path::absolute).transpose()?;
        let mut own_log = None;
        if let Some(dir) = &log_dir {
            std::fs::create_dir_all(dir)?;
            for name in specs.iter().map(|spec| &spec.name[..]).chain([OWN_LOG]) {
                let path = log_path(dir, name);
                match std::fs::rename(&path, path.with_extension("log.old")) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                    _ => {}
                }
            }
            own_log = Some(open_log(dir, OWN_LOG)?);
        }
        Ok(Self {
            signals,
            components: specs
                .into_iter()
                .map(|spec| Supervised {
                    spec,
                    state: State::Stopped,
                    policy: RestartPolicy::default(),
                    renewed: None,
                })
                .collect(),
            phase: Phase::Running,
            success: true,
            log_dir,
            own_log,
            started: Instant::now(),
        })
    }

    /// Run until the session ends. Returns whether it ended normally.
    pub fn run(mut self) -> io::Result<bool> {
        let file = settings::appearance_file();
        let accent = settings::appearance("oneros-session", file.as_deref()).accent();
        if let Err(error) = toolkit::write_terminal(accent) {
            self.log(format!("cannot write the colours of terminals: {error}"));
        }
        if let Err(error) = toolkit::write_applications() {
            self.log(format!("cannot describe our applications: {error}"));
        }
        for index in 0..self.components.len() {
            if matches!(self.phase, Phase::Running) {
                self.start(index);
            }
        }
        crate::sleep::start();
        while !self.finished() {
            self.wait()?;
            self.handle_signals()?;
            self.reap()?;
            self.handle_deadlines();
        }
        if let Err(error) = toolkit::withdraw() {
            self.log(format!("cannot remove the look of applications: {error}"));
        }
        self.log("session ended");
        Ok(self.success)
    }

    fn log(&self, message: impl std::fmt::Display) {
        let elapsed = self.started.elapsed().as_secs_f64();
        oneros_core::note!("oneros-session [{elapsed:8.3}] {message}");
        if let Some(mut log) = self.own_log.as_ref() {
            // A full disk must not end the session, and has been told above.
            writeln!(
                log,
                "{} oneros-session: [{elapsed:8.3}] {message}",
                oneros_core::log::now()
            )
            .ok();
        }
    }

    fn start(&mut self, index: usize) {
        let spec = &self.components[index].spec;
        match self.spawn(spec) {
            Ok(child) => {
                self.log(format_args!("{}: started, pid {}", spec.name, child.id()));
                self.components[index].state = State::Running(child);
            }
            Err(e) => {
                self.log(format_args!(
                    "{}: cannot start {}: {e}",
                    spec.name, spec.program
                ));
                self.failed(index);
            }
        }
    }

    fn spawn(&self, spec: &Component) -> io::Result<Child> {
        let mut command = Command::new(&spec.program);
        // Its own process group lets us stop the component with its helpers.
        command
            .args(&spec.args)
            // Lets applications find the look that the shell generates.
            .envs(toolkit::environment())
            // Lets the shell ask us to log out.
            .env("ONEROS_SESSION_PID", std::process::id().to_string())
            .stdin(Stdio::null())
            .process_group(0);
        // Children inherit our blocked signals and would never see SIGTERM.
        // SAFETY: the closure runs between fork and exec, where only
        // async-signal-safe calls are allowed. It makes one, pthread_sigmask, on a
        // value on its own stack, and does not allocate or take locks.
        unsafe {
            command.pre_exec(|| Ok(SigSet::empty().thread_set_mask()?));
        }
        if let Some(dir) = &self.log_dir {
            let log = open_log(dir, &spec.name)?;
            command.stdout(log.try_clone()?).stderr(log);
            // Lets the log viewer find them.
            command.env("ONEROS_LOG_DIR", dir);
        }
        command.spawn()
    }

    /// The component crashed or could not start.
    fn failed(&mut self, index: usize) {
        let component = &mut self.components[index];
        component.state = State::Stopped;
        let now = Instant::now();
        let delay = component
            .spec
            .restart
            .then(|| component.policy.failed(now))
            .flatten();
        let (name, critical, restart) = (
            component.spec.name.clone(),
            component.spec.critical,
            component.spec.restart,
        );
        if let Some(delay) = delay {
            component.state = State::Waiting {
                restart_at: now + delay,
            };
            self.log(format_args!(
                "{name}: restarting in {} ms",
                delay.as_millis()
            ));
            return;
        }
        if restart {
            self.log(format_args!(
                "{name}: failed again after {LIMIT} restarts, giving up"
            ));
        }
        if critical {
            self.success = false;
            self.stop(format_args!("critical component {name} is gone"));
        }
    }

    fn exited(&mut self, index: usize, status: ExitStatus) {
        let spec = &self.components[index].spec;
        let name = &spec.name;
        match (status.code(), status.signal()) {
            (Some(code), _) => self.log(format_args!("{name}: exited with code {code}")),
            (_, Some(signal)) => self.log(format_args!("{name}: killed by signal {signal}")),
            _ => self.log(format_args!("{name}: exited")),
        }
        let (name, critical) = (name.clone(), spec.critical);
        self.components[index].state = State::Stopped;
        let renewed = self.components[index].renewed.take().is_some();
        if matches!(self.phase, Phase::Stopping { .. }) {
            return;
        }
        if renewed {
            return self.start(index);
        }
        if !status.success() {
            self.failed(index);
        } else if critical {
            self.stop(format_args!("{name} finished"));
        }
    }

    fn wait(&self) -> io::Result<()> {
        let restarts = self.components.iter().filter_map(|c| match c.state {
            State::Waiting { restart_at } => Some(restart_at),
            _ => None,
        });
        let kill = match self.phase {
            Phase::Stopping { kill_at, .. } => kill_at,
            Phase::Running => None,
        };
        let renewed = self.components.iter().filter_map(|c| c.renewed);
        let timeout = match restarts.chain(kill).chain(renewed).min() {
            None => PollTimeout::NONE,
            Some(deadline) => {
                // Rounded up, so that the deadline has passed when we wake.
                let left = deadline.saturating_duration_since(Instant::now());
                let millis = left.as_micros().div_ceil(1000);
                PollTimeout::try_from(millis).unwrap_or(PollTimeout::MAX)
            }
        };
        let mut fds = [PollFd::new(self.signals.as_fd(), PollFlags::POLLIN)];
        match poll(&mut fds, timeout) {
            Ok(_) | Err(Errno::EINTR) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    fn handle_signals(&mut self) -> io::Result<()> {
        while let Some(info) = self.signals.read_signal()? {
            let number = info.ssi_signo as i32;
            match Signal::try_from(number) {
                // Several children can share one SIGCHLD; `reap` checks them all.
                Ok(Signal::SIGCHLD) => {}
                // Must never end a session, however late it comes.
                Ok(Signal::SIGUSR1) => self.renew(),
                Ok(signal) if matches!(self.phase, Phase::Running) => {
                    self.stop(format_args!("received {signal}"));
                }
                Ok(signal) => {
                    self.log(format_args!("received {signal} again, stopping at once"));
                    self.kill_stage();
                }
                Err(_) => self.log(format_args!("unexpected signal {number}")),
            }
        }
        Ok(())
    }

    fn reap(&mut self) -> io::Result<()> {
        let stopping = matches!(self.phase, Phase::Stopping { .. });
        for index in 0..self.components.len() {
            let Some(child) = self.components[index].child() else {
                continue;
            };
            if stopping {
                // Look without reaping: until then the process id, and with it the
                // group id, cannot be reused, so the group is safe to signal.
                let pid = Pid::from_raw(child.id().cast_signed());
                let flags = WaitPidFlag::WEXITED | WaitPidFlag::WNOHANG | WaitPidFlag::WNOWAIT;
                if waitid(Id::Pid(pid), flags)? == WaitStatus::StillAlive {
                    continue;
                }
                signal_group(child, Signal::SIGKILL);
            }
            if let Some(status) = child.try_wait()? {
                self.exited(index, status);
            }
        }
        Ok(())
    }

    fn handle_deadlines(&mut self) {
        let now = Instant::now();
        if let Phase::Stopping {
            kill_at: Some(deadline),
            ..
        } = self.phase
            && now >= deadline
        {
            self.log("some components ignored SIGTERM, killing them");
            self.kill_stage();
        }
        for component in &mut self.components {
            if component.renewed.take_if(|at| now >= *at).is_some()
                && let Some(child) = component.child()
            {
                // Only itself: what it started is not to blame.
                if let Err(error) = child.kill() {
                    oneros_core::note!("oneros-session: cannot kill: {error}");
                }
                component.renewed = Some(now + GRACE);
            }
        }
        for index in 0..self.components.len() {
            if let State::Waiting { restart_at } = self.components[index].state
                && now >= restart_at
            {
                self.start(index);
            }
        }
    }

    /// Restart the shell without closing applications: every component that is
    /// kept running, also those that were given up.
    fn renew(&mut self) {
        if matches!(self.phase, Phase::Stopping { .. }) {
            return;
        }
        self.log("restarting the shell on request");
        let mut idle = Vec::new();
        for (index, component) in self.components.iter_mut().enumerate() {
            if !component.spec.restart {
                continue;
            }
            component.policy = RestartPolicy::default();
            match &mut component.state {
                State::Running(child) => {
                    let pid = Pid::from_raw(child.id().cast_signed());
                    // Not the group, or applications without one would close.
                    if let Err(error) = kill(pid, Signal::SIGTERM) {
                        oneros_core::note!("oneros-session: cannot stop {pid}: {error}");
                    }
                    component.renewed.get_or_insert(Instant::now() + PATIENCE);
                }
                _ => idle.push(index),
            }
        }
        for index in idle {
            self.start(index);
        }
    }

    fn stop(&mut self, reason: impl std::fmt::Display) {
        if matches!(self.phase, Phase::Stopping { .. }) {
            return;
        }
        self.log(format_args!("stopping: {reason}"));
        for component in &mut self.components {
            component.renewed = None;
            if matches!(component.state, State::Waiting { .. }) {
                component.state = State::Stopped;
            }
        }
        self.enter_stage(Stage::Ordinary);
    }

    fn enter_stage(&mut self, stage: Stage) {
        self.phase = Phase::Stopping {
            stage,
            kill_at: Some(Instant::now() + GRACE),
        };
        self.signal_stage(stage, Signal::SIGTERM);
    }

    fn kill_stage(&mut self) {
        if let Phase::Stopping { stage, kill_at } = &mut self.phase {
            *kill_at = None;
            let stage = *stage;
            self.signal_stage(stage, Signal::SIGKILL);
        }
    }

    fn signal_stage(&mut self, stage: Stage, signal: Signal) {
        for component in &mut self.components {
            if component.spec.critical == (stage == Stage::Critical)
                && let Some(child) = component.child()
            {
                signal_group(child, signal);
            }
        }
    }

    /// Whether everything has stopped; moves on to the critical stage when due.
    fn finished(&mut self) -> bool {
        let Phase::Stopping { stage, .. } = self.phase else {
            return false;
        };
        let running = |critical| {
            self.components
                .iter()
                .any(|c| c.spec.critical == critical && matches!(c.state, State::Running(_)))
        };
        let (ordinary, critical) = (running(false), running(true));
        if stage == Stage::Ordinary && !ordinary && critical {
            self.enter_stage(Stage::Critical);
        }
        !ordinary && !critical
    }
}

/// Leave nothing behind when `run` ends early with an internal error.
impl Drop for Supervisor {
    fn drop(&mut self) {
        for child in self.components.iter_mut().filter_map(Supervised::child) {
            signal_group(child, Signal::SIGKILL);
        }
    }
}

/// Signal a component and its helpers. Only call this before the child is reaped.
fn signal_group(child: &Child, signal: Signal) {
    let group = Pid::from_raw(child.id().cast_signed());
    // ESRCH only means that everything has already exited.
    if let Err(e) = killpg(group, signal)
        && e != Errno::ESRCH
    {
        oneros_core::note!("oneros-session: cannot send {signal} to group {group}: {e}");
    }
}

fn log_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.log"))
}

fn open_log(dir: &Path, name: &str) -> io::Result<File> {
    // Logs can contain private data, so only the user may read them.
    OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(log_path(dir, name))
}
