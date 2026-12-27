//! When to restart a failed component, and when to stop trying.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Failures allowed within [`WINDOW`]; one more means giving up.
pub const LIMIT: usize = 5;
const WINDOW: Duration = Duration::from_secs(60);
const FIRST_DELAY: Duration = Duration::from_millis(100);

/// Failure history of one component.
#[derive(Debug, Default)]
pub struct RestartPolicy {
    failures: VecDeque<Instant>,
}

impl RestartPolicy {
    /// Record a failure. Returns how long to wait before restarting, doubling
    /// each time, or `None` when the component fails too often.
    pub fn failed(&mut self, now: Instant) -> Option<Duration> {
        while let Some(&oldest) = self.failures.front()
            && now.duration_since(oldest) > WINDOW
        {
            self.failures.pop_front();
        }
        if self.failures.len() >= LIMIT {
            return None;
        }
        let delay = FIRST_DELAY * (1 << self.failures.len());
        self.failures.push_back(now);
        Some(delay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backs_off_and_then_gives_up() {
        let mut policy = RestartPolicy::default();
        let now = Instant::now();
        let delays: Vec<_> = (0..LIMIT)
            .map(|_| policy.failed(now).map(|d| d.as_millis()))
            .collect();
        assert_eq!(delays, [100, 200, 400, 800, 1600].map(Some));
        assert_eq!(policy.failed(now), None);
        assert_eq!(policy.failed(now + WINDOW), None);
    }

    #[test]
    fn forgets_old_failures() {
        let mut policy = RestartPolicy::default();
        let now = Instant::now();
        for _ in 0..LIMIT {
            policy.failed(now);
        }
        let later = now + WINDOW + Duration::from_secs(1);
        assert_eq!(policy.failed(later), Some(FIRST_DELAY));
    }

    #[test]
    fn occasional_failures_never_exhaust_it() {
        let mut policy = RestartPolicy::default();
        let start = Instant::now();
        for n in 0..100 {
            assert!(policy.failed(start + n * Duration::from_secs(20)).is_some());
        }
    }
}
