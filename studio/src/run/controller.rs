//! Desktop presentation state over the shared execution worker.
use phoxal::model::identity::{ExecutionIdentity, InstanceId, RunGeneration};
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::capture::{PreparationStage, Purpose, Sources};
use super::{Command, GrabSpec, Mode, Pacing, Prepared, Readout, Simulation, Worker};
use crate::assembly::Address;
use crate::powered::HostMode;
use crate::preparation::Job;

pub(crate) struct ViewportGrab {
    pub(crate) spec: GrabSpec,
    pub(crate) movable: bool,
    pub(crate) plane_origin: [f64; 3],
    pub(crate) plane_normal: [f64; 3],
    pub(crate) dragging: bool,
}

pub struct Controller {
    pub(crate) purpose: Purpose,
    pub(crate) subject: Option<InstanceId>,
    /// Changes at a control boundary, never just because physics advanced.
    pub(crate) control_revision: uuid::Uuid,
    pub(crate) input: Option<super::input::Input>,
    /// Show the authored poses while a previous capture stays paused and recoverable.
    pub(crate) editing_start: bool,
    pub(crate) timeline_open: bool,
    pub(crate) views_open: bool,
    play_on_admission: bool,
    pub(crate) replay: super::replay::Replay,
    pub(crate) live_controls: crate::run_ui::LiveControls,
    pub(super) worker: Worker,
    pub state: Readout,
    job: Option<Job<Box<Simulation>>>,
    awaiting_admission: Option<Arc<Prepared>>,
    pub preparing: bool,
    pause_when_ready: bool,
    pub error: Option<String>,
    pub inspector: crate::run_ui::Inspection,
    contact_focus: Option<Address>,
    pub build_failure: Option<Arc<crate::powered::BuildFailure>>,
    pub build_result_open: bool,
    pub preparation_source: Option<PathBuf>,
    preparation_progress: Option<Arc<Mutex<PreparationStage>>>,
    pub grab_tool: bool,
    pub(crate) grab_target: Option<Address>,
    pub(crate) grabbed: Option<ViewportGrab>,
    pub code_out_of_date: bool,
    pub speed: PlaybackSpeed,
    source_check: Option<Job<bool>>,
    last_source_check: Instant,
    preparation_receiver: Option<Mutex<mpsc::Receiver<crate::powered::PreparationUpdate>>>,
    pending_metadata: Vec<crate::powered::MetadataUpdate>,
}

#[derive(Clone, Copy)]
pub enum PlaybackAction {
    Pause,
    Resume,
    Step,
    Reset,
}
impl Default for Controller {
    fn default() -> Self {
        Self {
            purpose: Purpose::default(),
            subject: None,
            control_revision: uuid::Uuid::new_v4(),
            input: None,
            editing_start: false,
            timeline_open: false,
            views_open: false,
            play_on_admission: false,
            replay: Default::default(),
            live_controls: Default::default(),
            worker: Worker::new(),
            state: Readout::default(),
            job: None,
            awaiting_admission: None,
            preparing: false,
            pause_when_ready: false,
            error: None,
            inspector: Default::default(),
            contact_focus: None,
            build_failure: None,
            build_result_open: false,
            preparation_source: None,
            preparation_progress: None,
            grab_tool: false,
            grab_target: None,
            grabbed: None,
            code_out_of_date: false,
            speed: PlaybackSpeed::default(),
            source_check: None,
            last_source_check: Instant::now(),
            preparation_receiver: None,
            pending_metadata: Vec::new(),
        }
    }
}
impl Controller {
    pub(super) fn invalidate_controls(&mut self) {
        self.control_revision = uuid::Uuid::new_v4();
    }

    fn require_live(&self) -> Result<(), String> {
        if self.replay.active() {
            return Err("Return to the latest frame before controlling the simulation.".into());
        }
        Ok(())
    }
    pub(crate) fn review(&mut self, time: u64, play: bool) -> Result<(), String> {
        if self.editing_start {
            return Err("Finish editing the start before opening a replay.".into());
        }
        if !self.replay.active() {
            self.release_input()?;
            self.invalidate_controls();
            if self.grabbed.is_some() {
                self.grab(None)?;
            }
            self.grabbed = None;
            self.grab_tool = false;
            self.grab_target = None;
        }
        self.replay.seek(&self.state, time, play);
        Ok(())
    }
    pub(crate) fn queue_public_port(
        &self,
        identity: ExecutionIdentity,
        source: crate::powered::live::Source,
        call: crate::powered::live::Call,
        expires: Instant,
        reply: tokio::sync::oneshot::Sender<Result<crate::powered::live::Receipt, String>>,
    ) {
        if matches!(call.action, crate::powered::live::Operation::Send { .. })
            && let Err(e) = self.require_live()
        {
            let _ = reply.send(Err(e));
            return;
        }
        // The worker returns queue errors through the same receipt channel.
        let _ = self.worker.send(Command::PublicPort {
            source,
            identity,
            call,
            expires,
            reply,
        });
    }

    pub(crate) fn tune(
        &mut self,
        identity: ExecutionIdentity,
        address: Address,
        changes: Vec<(super::live_inspector::Setting, Option<f64>)>,
    ) -> Result<(), String> {
        self.require_live()?;
        if self.input.is_some() {
            return Err("Release manual control before changing device settings.".into());
        }
        self.worker
            .send(Command::Tune(identity, address, changes))?;
        self.invalidate_controls();
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn direct(
        &self,
        identity: ExecutionIdentity,
        request: Option<(Address, super::live_inspector::Direct, Instant)>,
    ) -> Result<(), String> {
        self.command_devices(
            identity,
            request.map(|(address, action, until)| {
                super::live_inspector::Lease::single(address, action, until)
            }),
        )
    }
    pub(crate) fn command_devices(
        &self,
        identity: ExecutionIdentity,
        request: Option<super::live_inspector::Lease>,
    ) -> Result<(), String> {
        if let Some(lease) = &request {
            self.require_live()?;
            if self.editing_start
                || self.preparing
                || self.state.resetting
                || self.state.mode != Mode::Running
            {
                return Err("Start or resume playback to control the robot.".into());
            }
            if self
                .state
                .observation
                .as_ref()
                .is_none_or(|obs| obs.identity != identity)
            {
                return Err("This command belongs to an earlier run.".into());
            }
            let prepared = self.state.prepared.as_ref().ok_or("No robot is running.")?;
            prepared.validate_commands(
                &lease.commands,
                &self
                    .state
                    .observation
                    .as_ref()
                    .expect("checked capture identity")
                    .tuning,
            )?;
            if lease
                .commands
                .keys()
                .any(|address| address.scope.first() != self.subject.as_ref())
            {
                return Err("Select this robot before controlling its devices.".into());
            }
        }
        self.worker.send(Command::Direct(identity, request))
    }

    pub(crate) fn select_subject(&mut self, next: InstanceId) -> Result<(), String> {
        self.require_live()?;
        if self.preparing
            || self.state.resetting
            || self.editing_start
            || !matches!(self.state.mode, Mode::Running | Mode::Paused)
            || !self
                .state
                .prepared
                .as_ref()
                .is_some_and(|p| p.purpose == Purpose::Manual && p.subjects.contains(&next))
        {
            return Err("Select a robot in the current run.".into());
        }
        self.release_input()?;
        if self.subject.as_ref() != Some(&next) {
            self.invalidate_controls();
            self.inspector.manual = Default::default();
            self.inspector.selection =
                Some(crate::run_ui::Selection::Occurrence(vec![next.clone()]));
            self.subject = Some(next);
        }
        Ok(())
    }

    pub(crate) fn host_mode(&self) -> HostMode {
        self.state
            .prepared
            .as_ref()
            .filter(|_| self.state.mode != Mode::Stopped)
            .map_or_else(HostMode::default, |capture| capture.host_mode)
    }

    #[cfg(test)]
    pub fn prepare(&mut self, path: PathBuf, host_mode: HostMode) {
        self.purpose = Purpose::Programs;
        self.prepare_from(path.clone(), host_mode, move || {
            crate::resolution::resolve(&path).map(Sources::from)
        });
    }

    pub(crate) fn prepare_session(
        &mut self,
        session: crate::documents::DocumentSession,
        host_mode: HostMode,
    ) {
        self.prepare_from(session.entry.clone(), host_mode, move || {
            Sources::from_session(session)
        });
    }

    fn prepare_from(
        &mut self,
        path: PathBuf,
        host_mode: HostMode,
        resolve: impl FnOnce() -> Result<Sources, String> + Send + 'static,
    ) {
        let purpose = self.purpose;
        self.invalidate_controls();
        self.pause_when_ready = false;
        self.play_on_admission = false;
        let (sender, receiver) = mpsc::sync_channel(crate::powered::PREPARATION_REPORT_CAPACITY);
        self.preparation_source = Some(path.clone());
        self.preparation_receiver = Some(Mutex::new(receiver));
        self.pending_metadata.clear();
        let progress = Arc::new(Mutex::new(PreparationStage::Source));
        self.preparation_progress = Some(progress.clone());
        self.job = Some(Job::spawn(move |cancel| {
            let update = |stage| {
                *progress.lock().unwrap_or_else(|error| error.into_inner()) = stage;
                crate::preparation::wake();
            };
            let prepared = Prepared::capture_world(
                resolve()?,
                &cancel,
                Some(&sender),
                host_mode,
                purpose,
                update,
            )?;
            update(prepared.startup_stage());
            let simulation = Simulation::new(prepared, RunGeneration::INITIAL)?;
            Ok(Box::new(simulation))
        }));
        self.preparing = true;
        self.error = None;
    }
    pub(crate) fn preparation_status(&self) -> std::borrow::Cow<'static, str> {
        self.preparation_progress
            .as_ref()
            .map_or("Preparing simulation…".into(), |progress| {
                progress
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .label()
            })
    }
    pub(crate) fn can_cancel_preparation(&self) -> bool {
        self.job.is_some()
    }

    pub(crate) fn cancel_preparation(&mut self) {
        if self.job.take().is_some() {
            self.preparation_receiver = None;
            self.preparation_progress = None;
            self.pending_metadata.clear();
            self.preparing = false;
        }
    }
    pub fn metadata_updates(&mut self) -> Vec<crate::powered::MetadataUpdate> {
        std::mem::take(&mut self.pending_metadata)
    }
    pub fn poll(&mut self) -> bool {
        let focused = match &self.inspector.selection {
            Some(crate::run_ui::Selection::Solid(address)) if self.inspector.open => {
                Some(address.clone())
            }
            _ => None,
        };
        if self.contact_focus != focused
            && self
                .worker
                .send(Command::InspectContacts(focused.clone()))
                .is_ok()
        {
            self.contact_focus = focused;
        }

        if let Some(receiver) = &mut self.preparation_receiver {
            for update in receiver
                .get_mut()
                .unwrap_or_else(|e| e.into_inner())
                .try_iter()
            {
                match update {
                    crate::powered::PreparationUpdate::Metadata(metadata)
                        if self.pending_metadata.len()
                            < crate::powered::PREPARATION_REPORT_CAPACITY =>
                    {
                        self.pending_metadata.push(metadata)
                    }
                    crate::powered::PreparationUpdate::Metadata(_) => {}
                    crate::powered::PreparationUpdate::BuildFailed(failure) => {
                        tracing::error!(target:"phoxal_studio::build",output=%failure.output,"Run build failed");
                        self.build_failure = Some(Arc::new(failure));
                        self.build_result_open = true;
                    }
                }
            }
        }
        if let Some(result) = self.job.as_mut().and_then(Job::poll) {
            self.job = None;
            match result {
                Ok(candidate) => {
                    let prepared = Arc::clone(&candidate.prepared);
                    if let Err(e) = self.worker.send(Command::Adopt(Ok(candidate))) {
                        self.error = Some(e);
                    } else {
                        self.awaiting_admission = Some(prepared);
                        if self.build_failure.take().is_some() {
                            self.build_result_open = false;
                        }
                    }
                }
                Err(e) => self.error = Some(e),
            }
            self.preparing = self.awaiting_admission.is_some();
        }
        let new = self.worker.read();
        let adopted = self.awaiting_admission.as_ref().is_some_and(|awaiting| {
            new.prepared
                .as_ref()
                .is_some_and(|capture| Arc::ptr_eq(capture, awaiting))
        });
        if adopted
            || (self.awaiting_admission.is_some()
                && new.error.is_some()
                && new.error != self.state.error)
        {
            // The worker can boot the Hosts in its first callback before publishing the Run.
            self.awaiting_admission = None;
            self.preparing = false;
        }
        if !self.preparing {
            self.preparation_progress = None;
        }
        if new.observation.as_ref().map(|o| &o.identity.run)
            != self.state.observation.as_ref().map(|o| &o.identity.run)
        {
            self.code_out_of_date = false;
            self.source_check = None;
        }
        if let Some(result) = self.source_check.as_mut().and_then(Job::poll) {
            self.code_out_of_date = result.unwrap_or(true);
            self.source_check = None;
        }
        if new.mode != Mode::Stopped
            && self.source_check.is_none()
            && self.last_source_check.elapsed() > Duration::from_secs(1)
            && let Some(prepared) = new.prepared.clone()
            && !prepared.powered.hosts.is_empty()
        {
            self.last_source_check = Instant::now();
            self.source_check = Some(Job::spawn(move |_| Ok(prepared.powered.sources_changed())));
        }
        let changed = new.observation.as_ref().map(|o| (&o.identity, o.tick))
            != self
                .state
                .observation
                .as_ref()
                .map(|o| (&o.identity, o.tick))
            || new.mode != self.state.mode
            || new.resetting != self.state.resetting
            || new.pacing != self.state.pacing;
        if adopted
            || new.observation.as_ref().map(|o| &o.identity)
                != self.state.observation.as_ref().map(|o| &o.identity)
        {
            if let Some(p) = new.prepared.as_ref()
                && self
                    .subject
                    .as_ref()
                    .is_none_or(|id| !p.subjects.contains(id))
            {
                self.subject = match p.subjects.as_slice() {
                    [id] => Some(id.clone()),
                    _ => None,
                };
            }
            self.editing_start = false;
            self.grab_tool = false;
            // Reset replaces the execution, not the selected devices or their
            // values. Only the next fresh press can send those values again.
            let same_capture = self
                .state
                .prepared
                .as_ref()
                .zip(new.prepared.as_ref())
                .is_some_and(|(previous, next)| Arc::ptr_eq(previous, next));
            if !same_capture {
                self.inspector.manual = Default::default();
            }
            self.grab_target = None;
            self.grabbed = None;
        }
        self.replay.update(&new, Instant::now());
        self.speed.update(&new);
        self.state = new;
        if self.attached() {
            if let Err(error) = self.renew_input(None) {
                self.error = Some(self.release_input().err().unwrap_or(error));
            }
        } else if (self.state.mode == Mode::Paused
            || self.state.resetting
            || self.state.mode == Mode::Faulted)
            && let Err(error) = self.release_input()
        {
            self.error = Some(error);
        }
        if adopted
            && std::mem::take(&mut self.play_on_admission)
            && !self.pause_when_ready
            && self.state.mode == Mode::Paused
            && let Err(error) = self.action(PlaybackAction::Resume)
        {
            self.error = Some(error);
        }
        if self.pause_when_ready && !self.preparing && !self.state.resetting {
            self.pause_when_ready = false;
            if let Err(error) = self.pause_for_authoring() {
                self.error = Some(error);
            }
        }
        changed || self.replay.playing()
    }

    pub(crate) fn pause_for_authoring(&mut self) -> Result<(), String> {
        self.release_input()?;
        self.replay.live();
        // The last displayed frame can still say Paused when Resume is queued.
        // This local workspace decision is ordered after all previous commands.
        self.pause_when_ready |= self.preparing;
        if self.preparing
            || self.state.resetting
            || matches!(self.state.mode, Mode::Running | Mode::Paused)
        {
            self.worker.send(Command::SuspendForAuthoring)?;
            self.invalidate_controls();
        }
        Ok(())
    }

    /// The inactive workspace has no viewport to poll preparation or refresh its badge.
    pub(crate) fn poll_parked(&mut self) {
        if self.preparing || self.pause_when_ready || self.state.resetting {
            self.poll();
        }
    }

    pub(crate) fn parked_mode(&self) -> Mode {
        self.worker.read().mode
    }

    /// Only an explicit Play changes resumes a replacement. A failed preparation,
    /// a reset or leaving the tab cannot accidentally resume the previous run.
    pub(crate) fn play_when_admitted(&mut self) {
        self.play_on_admission = self.preparing;
    }

    pub fn stop(&mut self) -> Result<(), String> {
        self.play_on_admission = false;
        self.editing_start = false;
        self.timeline_open = false;
        // Stop cancels the worker even if the ordinary input queue is full.
        self.input = None;
        self.views_open = false;
        self.replay = Default::default();
        self.inspector.manual = Default::default();
        self.grab_tool = false;
        self.grab_target = None;
        self.grabbed = None;
        self.pause_when_ready = false;
        self.job = None;
        self.awaiting_admission = None;
        self.preparation_receiver = None;
        self.preparation_progress = None;
        self.pending_metadata.clear();
        self.preparing = false;
        self.worker.send(Command::Stop)?;
        self.invalidate_controls();
        Ok(())
    }
    fn identity(&self) -> Result<ExecutionIdentity, String> {
        if self.state.resetting {
            return Err("Reset is preparing the next capture".into());
        }
        self.state
            .observation
            .as_ref()
            .map(|observation| observation.identity.clone())
            .ok_or_else(|| "no active Run".into())
    }
    pub fn action(&mut self, action: PlaybackAction) -> Result<(), String> {
        let id = self.identity()?;
        self.require_live()?;
        if matches!(action, PlaybackAction::Pause | PlaybackAction::Reset) {
            self.release_input()?;
        }
        let command = match action {
            PlaybackAction::Pause => Command::Pause(id),
            PlaybackAction::Resume => Command::Resume(id),
            PlaybackAction::Step => Command::Step(id),
            PlaybackAction::Reset => Command::Reset(id),
        };
        self.worker.send(command)?;
        self.invalidate_controls();
        Ok(())
    }
    pub fn grab(&self, spec: Option<GrabSpec>) -> Result<(), String> {
        let id = self.identity()?;
        if spec.is_some() {
            self.require_live()?;
        }
        self.worker.send(Command::Grab(id, spec))
    }
    pub fn pacing(&self, value: Pacing) -> Result<(), String> {
        self.require_live()?;
        self.worker.send(Command::Pacing(value))
    }
}

#[derive(Default)]
pub struct PlaybackSpeed {
    pub ratio: Option<f64>,
    sample: Option<(ExecutionIdentity, Pacing, u64, Instant)>,
}
impl PlaybackSpeed {
    pub fn update(&mut self, state: &Readout) {
        let Some(observation) = state
            .observation
            .as_ref()
            .filter(|_| state.mode == Mode::Running && !state.resetting)
        else {
            *self = Self::default();
            return;
        };
        if let Some((identity, pacing, time, wall)) = &self.sample
            && *identity == observation.identity
            && *pacing == state.pacing
            && observation.time_ns >= *time
            && let Some(elapsed) = observation.sampled_at.checked_duration_since(*wall)
        {
            if elapsed < Duration::from_millis(300) {
                return;
            }
            self.ratio = Some((observation.time_ns - *time) as f64 / 1e9 / elapsed.as_secs_f64());
        } else {
            self.ratio = None;
        }
        self.sample = Some((
            observation.identity.clone(),
            state.pacing,
            observation.time_ns,
            observation.sampled_at,
        ));
    }
}

#[cfg(test)]
mod qualification {
    use super::*;
    #[test]
    fn displayed_speed_measures_logical_progress_and_resets_on_pause_and_generation_change() {
        let (_folder, prepared) = crate::run::testing::switch_fixture();
        let mut observation = Simulation::new(prepared, RunGeneration::INITIAL)
            .unwrap()
            .observation();
        let mut speed = PlaybackSpeed::default();
        let mut state = Readout {
            mode: Mode::Running,
            observation: Some(Arc::new(observation.clone())),
            ..Readout::default()
        };
        speed.update(&state);
        assert_eq!(speed.ratio, None);
        observation.time_ns += 600_000_000;
        observation.sampled_at += Duration::from_millis(300);
        state.observation = Some(Arc::new(observation.clone()));
        speed.update(&state);
        assert!((speed.ratio.unwrap() - 2.).abs() < 1e-9);
        state.mode = Mode::Paused;
        speed.update(&state);
        assert_eq!(speed.ratio, None);
        state.mode = Mode::Running;
        speed.update(&state);
        observation.identity.generation = observation.identity.generation.successor().unwrap();
        observation.time_ns = 0;
        state.observation = Some(Arc::new(observation));
        speed.update(&state);
        assert_eq!(
            speed.ratio, None,
            "reset cannot produce a negative or stale rate"
        );
    }
}
