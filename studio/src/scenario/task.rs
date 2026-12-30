//! Presentation pacing and commands for the same logical Scenario session used by the CLI.
use super::*;
use crate::run::{Mode, PLAYBACK_PUBLICATION, Pacing, PlaybackClock, PreparationStage, Readout};
use std::{sync::Mutex, thread};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Preparing,
    Running,
    Paused,
    Finished,
}

pub enum Target {
    Scenario {
        seeds: Vec<u64>,
    },
    Folder {
        paths: Vec<PathBuf>,
        seeds: Vec<u64>,
    },
    Case {
        source: PathBuf,
        seed: u64,
    },
}

impl Target {
    fn inputs<'a>(&'a self, owner: &'a PathBuf) -> (&'a [PathBuf], &'a [u64]) {
        match self {
            Self::Scenario { seeds } => (std::slice::from_ref(owner), seeds),
            Self::Folder { paths, seeds } => (paths, seeds),
            Self::Case { source, seed } => {
                (std::slice::from_ref(source), std::slice::from_ref(seed))
            }
        }
    }
}

#[derive(Clone)]
pub struct Snapshot {
    pub revision: u64,
    pub phase: Phase,
    /// The Scenario that owns navigation for this run.
    pub owner: PathBuf,
    pub target: Arc<Target>,
    pub case: Option<String>,
    pub seed: Option<u64>,
    pub assertions: usize,
    pub state: Readout,
    /// Captured source for the Scenario program associated with this readout.
    pub(crate) program_inputs: Option<Arc<ProgramInputs>>,
    pub results: Option<Arc<BatchReport>>,
    pub(crate) folder_failures: Arc<Vec<FailedCapture>>,
}

// Keep a bounded set of viewport-ready states. Every case still has its report.
const FOLDER_FAILURE_CAPTURES: usize = 16;

#[derive(Clone)]
pub(crate) struct FailedCapture {
    state: Readout,
    program_inputs: Arc<ProgramInputs>,
}

impl Snapshot {
    pub fn captured_source(&self) -> Option<&Path> {
        self.state
            .prepared
            .as_ref()
            .map(|prepared| prepared.root.entry.as_path())
    }

    pub fn visible_result(&self) -> Option<(usize, &Report)> {
        let run = self.state.observation.as_ref()?.identity.run.as_str();
        self.results
            .as_ref()?
            .results
            .iter()
            .enumerate()
            .find(|(_, case)| case.run.as_deref() == Some(run))
    }

    pub fn repeat_target(&self) -> Option<Target> {
        let source = self.captured_source()?;
        let seed = self.seed?;
        match self.target.as_ref() {
            Target::Scenario { seeds } => Some(Target::Scenario {
                seeds: if seeds.is_empty() {
                    vec![seed]
                } else {
                    seeds.clone()
                },
            }),
            Target::Folder { .. } | Target::Case { .. } => Some(Target::Case {
                source: source.to_path_buf(),
                seed,
            }),
        }
    }

    pub(crate) fn matches_case(&self, case: &Report) -> bool {
        self.seed == Some(case.seed) && Self::state_matches_case(&self.state, case)
    }

    fn state_matches_case(state: &Readout, case: &Report) -> bool {
        state
            .prepared
            .as_ref()
            .is_some_and(|prepared| prepared.root.entry == Path::new(&case.scenario_source))
            && state
                .observation
                .as_ref()
                .is_some_and(|observation| case.matches_execution(&observation.identity))
    }

    pub(crate) fn case_state(&self, case: &Report) -> Option<&Readout> {
        if self.matches_case(case) {
            return Some(&self.state);
        }
        self.failed_capture(case).map(|capture| &capture.state)
    }

    fn failed_capture(&self, case: &Report) -> Option<&FailedCapture> {
        self.folder_failures
            .iter()
            .find(|capture| Self::state_matches_case(&capture.state, case))
    }

    pub(crate) fn review_case(&self, case: &Report) -> Option<Self> {
        let capture = self.failed_capture(case)?;
        Some(Self {
            case: Some(case.scenario.clone()),
            seed: Some(case.seed),
            assertions: case.assertions.len(),
            state: capture.state.clone(),
            program_inputs: Some(capture.program_inputs.clone()),
            ..self.clone()
        })
    }
}

#[derive(Default)]
struct Playback {
    cancelled: AtomicBool,
    paused: AtomicBool,
    step: AtomicBool,
    fast: AtomicBool,
}

pub struct Task {
    state: Arc<Mutex<TaskState>>,
    playback: Arc<Playback>,
    preparation: Arc<Mutex<PreparationStage>>,
    worker: Option<thread::JoinHandle<()>>,
}

struct TaskState {
    snapshot: Snapshot,
    capture: Option<(Arc<ExecutedCapture>, Arc<BatchReport>)>,
}

impl TaskState {
    fn preparing(owner: PathBuf, target: Arc<Target>) -> Self {
        Self {
            snapshot: Snapshot {
                revision: 0,
                phase: Phase::Preparing,
                owner,
                target,
                case: None,
                seed: None,
                assertions: 0,
                state: Readout::default(),
                program_inputs: None,
                results: None,
                folder_failures: Arc::default(),
            },
            capture: None,
        }
    }
}

impl Task {
    pub fn spawn(owner: PathBuf, target: Target, visual: bool) -> Self {
        let target = Arc::new(target);
        let state = Arc::new(Mutex::new(TaskState::preparing(
            owner.clone(),
            target.clone(),
        )));
        let playback = Arc::new(Playback::default());
        let preparation = Arc::new(Mutex::new(PreparationStage::Source));
        let progress = Arc::clone(&preparation);
        let (readout, signals) = (state.clone(), playback.clone());
        let worker = thread::spawn(move || {
            let (paths, seeds) = target.inputs(&owner);
            let update = |stage| {
                *progress.lock().unwrap_or_else(|error| error.into_inner()) = stage;
                crate::preparation::wake();
            };
            let execution = Execution {
                cancel: &signals.cancelled,
                progress: &update,
            };
            let mut failed_cases = Vec::new();
            let folder = matches!(target.as_ref(), Target::Folder { .. });
            let (results, capture) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let parameters = [CaseParameters::default()];
                let drive_session = |session: &mut Session, prepared: &Prepared| {
                    drive(session, prepared, visual, &readout, &signals);
                    if folder
                        && session.report.status == Status::Failed
                        && let Some(observation) = session.last.as_ref()
                        && failed_cases.len() < FOLDER_FAILURE_CAPTURES
                    {
                        failed_cases.push(FailedCapture {
                            state: Readout {
                                prepared: Some(prepared.scene.clone()),
                                observation: Some(observation.clone()),
                                ..Readout::default()
                            },
                            program_inputs: prepared.program_inputs.clone(),
                        });
                    }
                };
                if !folder && let [path] = paths {
                    execute_captured(path, seeds, &parameters, execution, drive_session)
                } else {
                    (
                        execute(paths, seeds, &parameters, execution, drive_session),
                        None,
                    )
                }
            }))
            .unwrap_or_else(|_| {
                (
                    BatchReport {
                        preparation_error: Some("Scenario worker faulted".into()),
                        ..BatchReport::default()
                    },
                    None,
                )
            });
            let mut task = readout.lock().unwrap_or_else(|error| error.into_inner());
            let snapshot = &mut task.snapshot;
            let results = Arc::new(results);
            snapshot.revision = snapshot.revision.wrapping_add(1);
            snapshot.phase = Phase::Finished;
            snapshot.state.mode = Mode::Stopped;
            snapshot.results = Some(results.clone());
            snapshot.folder_failures = Arc::new(failed_cases);
            task.capture = capture.map(|capture| (Arc::new(capture), results));
            crate::preparation::wake();
        });
        Self {
            state,
            playback,
            preparation,
            worker: Some(worker),
        }
    }

    pub(crate) fn phase(&self) -> Phase {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .snapshot
            .phase
    }

    pub fn snapshot(&self) -> Snapshot {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .snapshot
            .clone()
    }

    /// The exact application capture and report for this finished, passing task.
    pub(crate) fn completed_capture(&self) -> Option<(Arc<ExecutedCapture>, Arc<BatchReport>)> {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .capture
            .clone()
    }

    fn wake(&self) {
        if let Some(worker) = &self.worker {
            worker.thread().unpark();
        }
    }

    pub fn pause(&self, paused: bool) {
        self.playback.paused.store(paused, Ordering::Release);
        if !paused {
            self.playback.step.store(false, Ordering::Release);
        }
        self.wake();
    }

    pub fn step(&self) -> Result<(), String> {
        if !self.playback.paused.load(Ordering::Acquire) || self.snapshot().phase != Phase::Paused {
            return Err("Step is available only while the Scenario is paused".into());
        }
        self.playback.step.store(true, Ordering::Release);
        self.wake();
        Ok(())
    }

    pub fn pacing(&self, pacing: Pacing) {
        self.playback
            .fast
            .store(pacing == Pacing::Fast, Ordering::Release);
        self.wake();
    }

    pub fn cancel(&self) {
        self.playback.cancelled.store(true, Ordering::Release);
        self.wake();
    }

    pub(crate) fn preparation_status(&self) -> std::borrow::Cow<'static, str> {
        self.preparation
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .label()
    }

    pub(crate) fn cancelling(&self) -> bool {
        self.playback.cancelled.load(Ordering::Acquire)
    }
}

fn drive(
    session: &mut Session,
    prepared: &Prepared,
    visual: bool,
    state: &Mutex<TaskState>,
    playback: &Playback,
) {
    session.observe_live();
    let publish = |session: &Session, paused: bool, pacing: Pacing| {
        let observation = session
            .simulation
            .as_ref()
            .map(|simulation| Arc::new(simulation.visual_observation()))
            .or_else(|| session.last.clone());
        let mut task = state.lock().unwrap_or_else(|error| error.into_inner());
        let state = &mut task.snapshot;
        state.revision = state.revision.wrapping_add(1);
        state.phase = if paused {
            Phase::Paused
        } else {
            Phase::Running
        };
        state.case = Some(prepared.id.clone());
        state.seed = Some(session.report.seed);
        state.assertions = session.report.assertions.len();
        state.program_inputs = Some(prepared.program_inputs.clone());
        state.state = Readout {
            mode: if paused { Mode::Paused } else { Mode::Running },
            resetting: false,
            pacing,
            prepared: Some(prepared.scene.clone()),
            observation,
            error: None,
        };
        crate::preparation::wake();
    };
    let status = || {
        let paused = playback.paused.load(Ordering::Acquire);
        let pacing = if playback.fast.load(Ordering::Acquire) {
            Pacing::Fast
        } else {
            Pacing::Realtime
        };
        (paused, pacing)
    };
    let mut last_publish = Instant::now();
    let mut clock = PlaybackClock::new(last_publish);
    let mut previous = status();
    publish(session, previous.0, previous.1);
    while session.simulation.is_some() {
        if playback.cancelled.load(Ordering::Acquire) {
            session.advance(&playback.cancelled);
            break;
        }
        let (paused, pacing) = status();
        if previous != (paused, pacing) {
            last_publish = Instant::now();
            clock = PlaybackClock::new(last_publish);
            publish(session, paused, pacing);
            previous = (paused, pacing);
        }
        if paused && !playback.step.swap(false, Ordering::AcqRel) {
            thread::park();
            continue;
        }
        if visual && !paused {
            let now = Instant::now();
            if !clock.take_step(now, pacing, session.report.step_ns) {
                thread::park_timeout(clock.wait(now, pacing));
                continue;
            }
        }
        session.advance(&playback.cancelled);
        if paused && let Some(simulation) = &mut session.simulation {
            simulation.record_boundary(false);
        }
        if session.simulation.is_some()
            && (paused || visual && last_publish.elapsed() >= PLAYBACK_PUBLICATION)
        {
            publish(session, paused, pacing);
            last_publish = Instant::now();
        }
    }
    publish(session, previous.0, previous.1);
}

impl Drop for Task {
    fn drop(&mut self) {
        self.cancel();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires the managed Linux builder and runtime"]
    fn fast_viewport_scenario_matches_headless_physics_and_sensor_boundaries() {
        const EXAMPLE: &str = "examples/getting-started/button-indicator";
        let folder = tempfile::tempdir().unwrap();
        crate::run::testing::copy_repository_paths(folder.path(), &[EXAMPLE]);
        let path = folder.path().join(EXAMPLE).join("scenario.xml");
        let seeds = vec![7];
        let target = Arc::new(Target::Scenario {
            seeds: seeds.clone(),
        });
        let state = Mutex::new(TaskState::preparing(path.clone(), target));
        let playback = Playback {
            fast: AtomicBool::new(true),
            ..Playback::default()
        };
        let (report, _) = execute_captured(
            &path,
            &seeds,
            &[CaseParameters::default()],
            Execution {
                cancel: &playback.cancelled,
                progress: &|_| {},
            },
            |visual, prepared| {
                let mut headless = Session::new(prepared, visual.report.seed).unwrap();
                advance_headless(&mut headless, &playback.cancelled);
                drive(visual, prepared, true, &state, &playback);
                let expected = &headless.report;
                let actual = &visual.report;
                assert_eq!(expected.status, Status::Passed, "{}", expected.detail);
                assert_eq!(actual.status, expected.status, "{}", actual.detail);
                assert_eq!(actual.logical_duration_ns, expected.logical_duration_ns);
                assert_eq!(actual.step_ns, expected.step_ns);
                assert_eq!(actual.joint_trace, expected.joint_trace);
                assert_eq!(actual.sensor_trace, expected.sensor_trace);
                assert_eq!(actual.assertions.len(), 3);
                for (actual, expected) in actual.assertions.iter().zip(&expected.assertions) {
                    assert_eq!(actual.time_ns, expected.time_ns);
                    assert_eq!(actual.assertion.name, expected.assertion.name);
                    assert!(actual.assertion.passed && expected.assertion.passed);
                }
            },
        );
        assert!(report.passed(), "{:?}", report.preparation_error);
        let state = state.into_inner().unwrap();
        assert_eq!(state.snapshot.state.pacing, Pacing::Fast);
    }
}
