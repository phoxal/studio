//! Wall-clock pacing for fixed logical simulation steps.
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pacing {
    #[default]
    Realtime,
    Fast,
}
/// Wall-clock scheduling only. Every admitted boundary still advances one fixed physics step.
pub(crate) struct PlaybackClock {
    due: Instant,
}
impl PlaybackClock {
    pub(crate) fn new(now: Instant) -> Self {
        Self { due: now }
    }

    pub(crate) fn wait(&self, now: Instant, pacing: Pacing) -> Duration {
        match pacing {
            Pacing::Realtime => self.due.saturating_duration_since(now),
            Pacing::Fast => Duration::ZERO,
        }
    }

    pub(crate) fn take_step(&mut self, now: Instant, pacing: Pacing, step_ns: u64) -> bool {
        if pacing == Pacing::Fast {
            return true;
        }
        if self.due > now {
            return false;
        }
        let interval = Duration::from_nanos(step_ns);
        // Limit catch-up after a stall or suspension without skipping logical boundaries.
        let catch_up = Duration::from_millis(16).max(interval * 4);
        self.due = self.due.max(now.checked_sub(catch_up).unwrap_or(now)) + interval;
        true
    }
}

pub(crate) const PLAYBACK_PUBLICATION: Duration = Duration::from_nanos(1_000_000_000 / 60);

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{Pacing, PlaybackClock};

    #[test]
    fn fast_never_waits_for_a_wall_clock_deadline() {
        let start = Instant::now();
        let mut clock = PlaybackClock::new(start);
        let step_ns = 12_000_000;
        assert!(clock.take_step(start, Pacing::Realtime, step_ns));
        assert!(!clock.take_step(start, Pacing::Realtime, step_ns));
        for _ in 0..10_000 {
            assert!(clock.wait(start, Pacing::Fast).is_zero());
            assert!(clock.take_step(start, Pacing::Fast, step_ns));
        }
    }

    #[test]
    fn realtime_rebases_at_a_pacing_transition_and_waits_for_every_step() {
        let transition = Instant::now() + Duration::from_secs(1);
        let mut clock = PlaybackClock::new(transition);
        let step_ns = 12_000_000;
        let step = Duration::from_nanos(step_ns);
        for tick in 0..4 {
            let due = transition + step * tick;
            let early = due - Duration::from_nanos(1);
            assert!(!clock.take_step(early, Pacing::Realtime, step_ns));
            assert_eq!(clock.wait(early, Pacing::Realtime), Duration::from_nanos(1));
            assert!(clock.take_step(due, Pacing::Realtime, step_ns));
            assert_eq!(clock.wait(due, Pacing::Realtime), step);
        }
    }
}
