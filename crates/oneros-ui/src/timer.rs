//! Deadlines for programs that sleep until something happens.

use std::time::{Duration, Instant};

use nix::poll::PollTimeout;

/// Whether this moment has come. It is then forgotten.
pub fn due(deadline: &mut Option<Instant>) -> bool {
    deadline.take_if(|at| *at <= Instant::now()).is_some()
}

/// How long to wait for events until the first of these moments.
pub fn timeout(deadlines: impl IntoIterator<Item = Option<Instant>>) -> PollTimeout {
    let next = deadlines.into_iter().flatten().min();
    next.map_or(PollTimeout::NONE, |at| {
        // Rounded up, or we would wake just before the time.
        let wait = at.saturating_duration_since(Instant::now()) + Duration::from_millis(1);
        PollTimeout::try_from(wait).unwrap_or(PollTimeout::MAX)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_moment_counts_and_comes_once() {
        assert_eq!(timeout([None, None]), PollTimeout::NONE);
        let (soon, later) = (Duration::from_secs(5), Duration::from_secs(60));
        let now = Instant::now();
        let wait = timeout([Some(now + later), None, Some(now + soon)]);
        assert!(
            wait.as_millis()
                .is_some_and(|ms| (4000..=5001).contains(&ms))
        );
        let mut past = Some(now);
        assert!(due(&mut past) && !due(&mut past));
        let mut future = Some(now + later);
        assert!(!due(&mut future) && future.is_some());
    }
}
