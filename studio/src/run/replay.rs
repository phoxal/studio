//! Bounded history of observations published to Studio. The worker always owns
//! the live world. Seeking never rewinds physics, restores inputs or runs code.
use super::{Mode, Observation, Readout};
use phoxal::driver::SampleValue;
use std::{collections::VecDeque, sync::Arc, time::Instant};

const HORIZON: u64 = 30_000_000_000;
const MIN_INTERVAL: u64 = 33_000_000;
const BUDGET: usize = 128 * 1024 * 1024;

#[derive(Default)]
pub(crate) struct Replay {
    frames: VecDeque<(Arc<Observation>, usize)>,
    bytes: usize,
    view: Option<Readout>,
    cursor: u64,
    playing: Option<Instant>,
    edge: u64,
    pub(crate) marks: VecDeque<(u64, String)>,
}

fn cost(obs: &Observation) -> usize {
    // Count even shared pixel buffers conservatively. Large cameras shorten
    // the available time range instead of growing an unbounded recording.
    let mut bytes = 4096
        + obs.bodies.len() * 2048
        + obs.coordinates.len() * 1024
        + obs.powered.events.len() * 1024;
    for log in &obs.powered.logs {
        bytes += 512 + log.message.len();
    }
    for reading in obs.powered.perception.values() {
        bytes += match &reading.value {
            Some(SampleValue::Camera(f)) => usize::from(f.width) * usize::from(f.height) * 3,
            Some(SampleValue::Range(s)) => s.returns.len() * 16,
            _ => 256,
        };
    }
    bytes
}

impl Replay {
    pub fn view(&self) -> Option<&Readout> {
        self.view.as_ref()
    }
    pub fn active(&self) -> bool {
        self.view.is_some()
    }
    pub fn playing(&self) -> bool {
        self.playing.is_some()
    }
    pub fn time(&self) -> Option<u64> {
        self.view.as_ref()?.observation.as_ref().map(|o| o.time_ns)
    }
    pub fn bounds(&self) -> Option<(u64, u64)> {
        let start = self.frames.front()?.0.time_ns;
        (start < self.edge).then_some((start, self.edge))
    }
    pub fn mark(&mut self, time: u64, label: String) {
        if self.marks.len() >= 512 {
            self.marks.pop_front();
        }
        self.marks.push_back((time, label));
    }
    pub fn at_event(&self, time: u64) -> u64 {
        // The input can occur between rendered snapshots. Show its result.
        let i = self.frames.partition_point(|(o, _)| o.time_ns < time);
        self.frames.get(i).map_or(self.edge, |(o, _)| o.time_ns)
    }
    pub fn live(&mut self) {
        self.view = None;
        self.playing = None;
    }
    pub fn seek(&mut self, state: &Readout, time: u64, play: bool) {
        self.select(state, time, play.then(Instant::now));
    }
    fn select(&mut self, state: &Readout, time: u64, play: Option<Instant>) {
        let Some((start, end)) = self.bounds() else {
            return self.live();
        };
        if time >= end {
            return self.live();
        }
        self.cursor = time.max(start);
        let index = self
            .frames
            .partition_point(|(o, _)| o.time_ns <= self.cursor);
        self.view = Some(Readout {
            mode: Mode::Paused,
            observation: Some(self.frames[index - 1].0.clone()),
            ..state.clone()
        });
        self.playing = play;
    }
    pub fn update(&mut self, state: &Readout, now: Instant) {
        let Some(o) = state
            .observation
            .as_ref()
            .filter(|_| !state.resetting && state.mode != Mode::Stopped)
        else {
            *self = Self::default();
            return;
        };
        if self
            .frames
            .back()
            .is_some_and(|(f, _)| f.identity != o.identity || o.time_ns < self.edge)
        {
            *self = Self::default();
        }
        let advance = o.time_ns - self.edge;
        self.edge = o.time_ns;
        if self.frames.back().is_none_or(|(last, _)| {
            self.edge - last.time_ns >= MIN_INTERVAL
                || (state.mode != Mode::Running && self.edge > last.time_ns)
        }) {
            let bytes = cost(o);
            self.frames.push_back((o.clone(), bytes));
            self.bytes += bytes;
            while self.frames.len() > 1
                && (self.bytes > BUDGET
                    || self.edge - self.frames[0].0.time_ns > HORIZON
                    || self.frames.len() > 900)
            {
                self.bytes -= self.frames.pop_front().unwrap().1;
            }
            let start = self.frames[0].0.time_ns;
            while self.marks.front().is_some_and(|(t, _)| *t < start) {
                self.marks.pop_front();
            }
        }
        // Do not allow the scrubber and displayed frame to diverge when
        // recording overtakes a parked cursor.
        if self.active() && self.time().is_some_and(|t| t < self.frames[0].0.time_ns) {
            self.select(state, self.frames[0].0.time_ns, self.playing);
        }
        if let Some(last) = self.playing {
            let elapsed = now.saturating_duration_since(last).as_nanos() as u64;
            // Catch up at twice the source speed, including in fast mode.
            let step = if state.mode == Mode::Running {
                advance.saturating_mul(2)
            } else {
                elapsed
            };
            self.select(state, self.cursor.saturating_add(step), Some(now));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seeking_is_read_only_catches_up_and_expires_on_reset() {
        let (_dir, prepared) = crate::run::testing::switch_fixture();
        let mut run = crate::run::Controller::default();
        run.state.mode = Mode::Running;
        run.state.prepared = Some(prepared.clone());
        let simulation =
            crate::run::Simulation::new(prepared, phoxal::model::identity::RunGeneration::INITIAL)
                .unwrap();
        let mut frame = simulation.observation();
        let now = Instant::now();
        for i in 0..=40 {
            frame.time_ns = i * 1_000_000_000;
            run.state.observation = Some(Arc::new(frame.clone()));
            run.replay.update(&run.state, now);
        }
        assert_eq!(run.replay.bounds(), Some((10_000_000_000, 40_000_000_000)));
        assert_eq!(run.replay.at_event(10_100_000_000), 11_000_000_000);
        run.replay.seek(&run.state, 5, false);
        assert_eq!(run.replay.time(), Some(10_000_000_000));
        assert_eq!(
            run.state.observation.as_ref().unwrap().time_ns,
            40_000_000_000
        );
        assert!(run.action(crate::run::PlaybackAction::Step).is_err());
        let identity = frame.identity.clone();
        let (reply, mut receipt) = tokio::sync::oneshot::channel();
        run.queue_public_port(
            identity.clone(),
            crate::powered::live::Source::Desktop,
            crate::powered::live::Call {
                target: "example".into(),
                action: crate::powered::live::Operation::Send {
                    payload: serde_json::Value::Null,
                    valid_for_ms: 100,
                    continuous: false,
                },
            },
            Instant::now(),
            reply,
        );
        assert!(receipt.try_recv().unwrap().is_err());
        assert!(run.pacing(crate::run::Pacing::Fast).is_err());
        let body = frame.bodies.keys().next().unwrap().clone();
        assert!(
            run.direct(
                identity.clone(),
                Some((
                    body.clone(),
                    crate::run::live_inspector::Direct::Illuminate,
                    Instant::now()
                ))
            )
            .is_err()
        );
        assert!(run.tune(identity, body.clone(), Vec::new()).is_err());
        assert!(
            run.grab(Some(crate::run::GrabSpec {
                body,
                local: [0.; 3],
                target: [0.; 3],
                maximum_force: 1.,
                valid_until_ns: 1
            }))
            .is_err()
        );
        run.replay.seek(&run.state, 39_000_000_000, true);
        frame.time_ns += 1_000_000_000;
        run.state.observation = Some(Arc::new(frame));
        run.replay.update(&run.state, Instant::now());
        assert!(!run.replay.active());
        run.replay.seek(&run.state, 20_000_000_000, false);
        run.state.resetting = true;
        run.replay.update(&run.state, now);
        assert!(run.replay.bounds().is_none() && !run.replay.active());
    }
}
