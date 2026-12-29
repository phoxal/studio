//! Own the desktop's selected Host, exact artifact, and pending management requests.

use std::{
    borrow::Cow,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use phoxal_host::{
    candidate::PackageInspection,
    management::{
        self, HostStatus, SandboxStatus,
        discovery::{self, NearbyHost},
        hardware::{self, HardwareRun, HardwareState, HardwareStatus, TestReport},
    },
};

use crate::{
    app::Editor,
    powered::build::hardware::{Candidate, CandidateStage, build_candidate},
    preparation::Job,
    state::HardwareHost,
};

use super::{controller::Controller, enrollment};

const REFRESH: Duration = Duration::from_secs(1);
pub(crate) const STOP_BEFORE_LEAVING: &str =
    "Wait for the Host to confirm that the test resources are released before leaving Hardware.";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Connect,
    Build,
    Stage,
    Check,
    Prepare,
    Activate,
    Supervise,
    Stop,
    Refresh,
}

impl Action {
    pub fn progress(self) -> &'static str {
        match self {
            Self::Connect => "Connecting to the Development Host…",
            Self::Build => "Building the hardware application…",
            Self::Stage => "Transferring the candidate…",
            Self::Check => "Checking installed packages…",
            Self::Prepare => "Requesting cold preparation…",
            Self::Activate => "Authorizing the timed test…",
            Self::Supervise => "Requesting supervision…",
            Self::Stop => "Requesting Stop…",
            Self::Refresh => "Refreshing Host status…",
        }
    }

    fn controls_hardware(self) -> bool {
        matches!(
            self,
            Self::Prepare | Self::Activate | Self::Supervise | Self::Stop
        )
    }
}

enum Reply {
    Connected(HostStatus, HardwareStatus),
    Built(Arc<Candidate>),
    Staged(String),
    Checked(PackageInspection),
    Observed(HardwareStatus),
    Outdated(String),
}

#[derive(Default)]
pub(crate) struct State {
    project: Option<PathBuf>,
    endpoint: Option<HardwareHost>,
    job: Option<(Action, Job<Reply>)>,
    supervision: Option<Job<Reply>>,
    build_stage: Option<Arc<Mutex<CandidateStage>>>,
    refresh_after: Option<Instant>,
    observed_at: Option<Instant>,
    uncertain: bool,
    unconfirmed_release: Option<String>,
    acknowledged_fault: Option<String>,
    pub connection: Option<HostStatus>,
    pub observation: Option<HardwareStatus>,
    pub(crate) test_report: Option<Arc<TestReport>>,
    pub address: String,
    pub enrollment: String,
    pub(super) enrollment_flow: enrollment::Flow,
    pub picker: Option<Job<Option<PathBuf>>>,
    nearby_scan: Option<Job<Vec<NearbyHost>>>,
    pub(super) nearby: Option<Vec<NearbyHost>>,
    pub(super) discovery_error: Option<String>,
    pub(super) selected_host: Option<NearbyHost>,
    pub(super) manual_address: bool,
    pub candidate: Option<Arc<Candidate>>,
    pub candidate_outdated: bool,
    pub staged: Option<String>,
    pub packages: Option<PackageInspection>,
    pub error: Option<String>,
    pub build_error: Option<String>,
    pub connection_error: Option<String>,
    pub(super) supervision_error: Option<String>,
    pub duration: String,
    pub confirming: bool,
    pub autonomous: bool,
    pub(super) controller: Controller,
    pub(super) reveal_execution: bool,
}

impl State {
    pub fn sandbox_ready(&self) -> bool {
        self.connection
            .as_ref()
            .is_some_and(|host| matches!(host.sandbox, SandboxStatus::Ready))
    }

    pub fn sync(&mut self, editor: &Editor, project: Option<&Path>) {
        if self.project.as_deref() == project {
            return;
        }
        *self = Self {
            project: project.map(Path::to_owned),
            duration: "5".into(),
            ..Self::default()
        };
        if let Some(host) =
            project.and_then(|project| editor.preferences.hardware_hosts.get(project))
        {
            self.address = host.address.to_string();
            self.enrollment = host.enrollment.display().to_string();
        }
        if let Some(saved) = project
            .and_then(|project| editor.preferences.hardware_enrollments.get(project))
            .and_then(|pending| {
                enrollment::Saved::restore(&crate::state::state_directory(), pending)
            })
        {
            self.use_saved_enrollment(saved);
        }
    }

    fn use_saved_enrollment(&mut self, saved: enrollment::Saved) {
        let directory = saved.directory.display().to_string();
        if self.selected_host.as_ref().map_or_else(
            || !self.manual_address && self.enrollment != directory,
            |host| host.fingerprint != saved.pending.host_fingerprint,
        ) {
            self.selected_host = None;
            self.address.clear();
        }
        self.enrollment = directory;
        self.connection_error = None;
        self.enrollment_flow.remember(saved);
    }

    pub fn run(&self) -> Option<&HardwareRun> {
        self.observation.as_ref()?.run.as_ref()
    }

    pub fn owns_run(&self) -> bool {
        self.observation
            .as_ref()
            .is_some_and(|status| status.can_control)
    }

    pub fn locks_navigation(&self) -> bool {
        self.action().is_some_and(Action::controls_hardware)
            || self.supervision.is_some()
            || self.uncertain
            || self.unconfirmed_release.is_some()
            || (self.owns_run()
                && self.run().is_some_and(|run| match &run.state {
                    HardwareState::Stopped { .. } => false,
                    HardwareState::Faulted { .. } => {
                        self.acknowledged_fault.as_deref() != Some(&run.id)
                    }
                    _ => true,
                }))
    }

    pub fn acknowledged_fault(&self) -> bool {
        self.run()
            .is_some_and(|run| self.acknowledged_fault.as_deref() == Some(run.id.as_str()))
    }

    pub fn acknowledge_fault(&mut self) {
        self.acknowledged_fault = self.run().map(|run| run.id.clone());
    }

    pub fn unconfirmed_release(&self) -> bool {
        self.unconfirmed_release.is_some()
    }

    pub fn acknowledge_release(&mut self) {
        self.unconfirmed_release = None;
    }

    pub(super) fn action(&self) -> Option<Action> {
        self.job.as_ref().map(|(action, _)| *action)
    }

    pub fn can_act(&self) -> bool {
        self.picker.is_none()
            && !self.enrollment_flow.busy()
            && self.action().is_none_or(|action| action == Action::Refresh)
    }

    pub fn ready_for_activation(&self) -> bool {
        self.supervision.is_none()
            && self.owns_run()
            && self.connection_error.is_none()
            && self.candidate.is_some()
            && !self.candidate_outdated
            && self
                .packages
                .as_ref()
                .is_some_and(|last| last.packages_match)
            && self.run().is_some_and(|run| {
                self.staged.as_deref() == Some(&run.candidate)
                    && matches!(run.state, HardwareState::Ready { .. })
            })
    }

    pub fn has_open_test(&self) -> bool {
        self.run().is_some_and(|run| {
            !matches!(
                run.state,
                HardwareState::Stopped { .. } | HardwareState::Faulted { .. }
            )
        })
    }

    pub fn starting_supervision(&self) -> bool {
        self.supervision.is_some()
            && self
                .run()
                .is_some_and(|run| matches!(run.state, HardwareState::Ready { .. }))
    }

    pub(super) fn stop_requested(&self) -> bool {
        self.action() == Some(Action::Stop)
            || self
                .run()
                .is_some_and(|run| matches!(run.state, HardwareState::Stopping))
    }

    pub(super) fn execution_unknown(&self) -> bool {
        self.connection_error.is_some() && (self.has_open_test() || self.locks_navigation())
    }

    pub(super) fn remaining_ms(&self, now: Instant) -> Option<u64> {
        if self.execution_unknown() || self.stop_requested() || self.unconfirmed_release() {
            return None;
        }
        let reported = self.observation.as_ref()?.remaining_ms?;
        let elapsed = now.saturating_duration_since(self.observed_at?).as_millis();
        Some(reported.saturating_sub(elapsed.min(u128::from(reported)) as u64))
    }

    pub(super) fn command_unavailable(&self) -> Option<&'static str> {
        use hardware::ExecutionAuthority;

        if self.connection_error.is_some() {
            return Some("Reconnect to see whether the test is still active.");
        }
        if self.stop_requested() {
            return Some("Waiting for the Host to stop the test.");
        }
        let Some(run) = self.run() else {
            return Some("Prepare and activate a supervised test to send commands.");
        };
        match run.state {
            HardwareState::Active {
                authority: ExecutionAuthority::Supervised,
                ..
            } if self.owns_run()
                && self.supervision.is_some()
                && self.controller.supervises(&run.id) =>
            {
                None
            }
            HardwareState::Active {
                authority: ExecutionAuthority::Supervised,
                ..
            } => Some("The process supervising this test can send commands."),
            HardwareState::Active {
                authority: ExecutionAuthority::Autonomous,
                ..
            } => Some("Start a supervised test to send commands."),
            HardwareState::Stopped { .. } | HardwareState::Faulted { .. } => {
                Some("The test has ended.")
            }
            _ => Some("Activate a supervised test to send commands."),
        }
    }

    pub fn duration_ms(&self) -> Option<u64> {
        let seconds = self.duration.trim().parse::<f64>().ok()?;
        let ms = u64::try_from(Duration::try_from_secs_f64(seconds).ok()?.as_millis()).ok()?;
        (1..=u64::MAX / 1_000_000).contains(&ms).then_some(ms)
    }

    pub(super) fn searching(&self) -> bool {
        self.nearby_scan.is_some()
    }

    pub(super) fn find_hosts(&mut self) {
        self.discovery_error = None;
        self.nearby = None;
        self.nearby_scan = Some(Job::spawn(|cancelled| discovery::browse(&cancelled)));
    }

    pub(super) fn select_host(&mut self, host: NearbyHost) {
        if let Some(directory) = enrollment::known_directory(&host.fingerprint) {
            self.enrollment = directory.display().to_string();
        } else if phoxal_host::enrollment::status(Path::new(&self.enrollment))
            .ok()
            .and_then(|status| status.expected_host_fingerprint().map(str::to_owned))
            .is_some_and(|fingerprint| fingerprint != host.fingerprint)
        {
            self.enrollment.clear();
        }
        self.address = host.address.to_string();
        self.selected_host = Some(host);
        self.manual_address = false;
        self.connection_error = None;
    }

    pub fn connect(&mut self) -> Result<(), String> {
        let address: SocketAddr = self
            .address
            .trim()
            .parse()
            .map_err(|_| "Enter a Host IP address and port, such as 192.0.2.10:7447.")?;
        let enrollment = PathBuf::from(self.enrollment.trim());
        if !enrollment.is_absolute() {
            return Err("Choose the workstation's private enrollment folder.".into());
        }
        let endpoint = HardwareHost {
            address,
            enrollment,
        };
        let nearby = self
            .selected_host
            .as_ref()
            .filter(|host| host.address == address)
            .cloned();
        self.endpoint = Some(endpoint.clone());
        self.connection_error = None;
        self.nearby_scan = None;
        self.start(Action::Connect, move |_| {
            let runtime = management::runtime()?;
            runtime.block_on(async {
                let host = match nearby {
                    Some(host) => host.inspect(&endpoint.enrollment).await?,
                    None => management::inspect(&endpoint.enrollment, endpoint.address).await?,
                };
                let status = hardware::status(&endpoint.enrollment, endpoint.address).await?;
                Ok(Reply::Connected(host, status))
            })
        });
        Ok(())
    }

    pub fn change_host(&mut self) {
        self.connection = None;
        self.connection_error = None;
        self.observation = None;
        self.endpoint = None;
        self.refresh_after = None;
        self.job = None;
        self.supervision = None;
        self.controller = Controller::default();
        self.staged = None;
        self.packages = None;
        self.error = None;
        self.confirming = false;
    }

    pub fn build(&mut self, system: PathBuf) {
        let stage = Arc::new(Mutex::new(CandidateStage::Source));
        self.build_stage = Some(stage.clone());
        self.build_error = None;
        self.start(Action::Build, move |cancel| {
            let root = crate::resolution::resolve(&system)?;
            let directory = crate::bindings::artifact_directory()?;
            let candidate = build_candidate(root, &directory, &cancel, |progress| {
                *stage.lock().unwrap_or_else(|error| error.into_inner()) = progress;
                crate::preparation::wake();
            })?;
            candidate.require_current(&cancel)?;
            Ok(Reply::Built(Arc::new(candidate)))
        });
    }

    pub fn cancel_build(&mut self) {
        if let Some((Action::Build, job)) = &self.job {
            job.cancelled.store(true, Ordering::Release);
        }
    }

    pub fn cancelling_build(&self) -> bool {
        matches!(&self.job, Some((Action::Build, job)) if job.cancelled.load(Ordering::Acquire))
    }

    pub(super) fn build_progress(&self) -> Cow<'static, str> {
        self.build_stage.as_ref().map_or_else(
            || Action::Build.progress().into(),
            |stage| {
                stage
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .label()
            },
        )
    }

    pub(super) fn submit(&mut self, action: Action) {
        let Some(endpoint) = self.endpoint.clone() else {
            return;
        };
        let candidate = self.candidate.clone();
        let staged = self.staged.clone();
        let selected_run = self.run().map(|run| run.id.clone());
        let duration = self.duration_ms();
        let command_stream = if action == Action::Supervise {
            selected_run
                .as_deref()
                .map(|test| self.controller.start(test))
        } else {
            None
        };
        self.start(action, move |cancel| {
            if matches!(
                action,
                Action::Stage
                    | Action::Check
                    | Action::Prepare
                    | Action::Activate
                    | Action::Supervise
            ) && let Err(error) = candidate
                .as_ref()
                .ok_or("Build a hardware candidate first.")?
                .require_current(&cancel)
            {
                return Ok(Reply::Outdated(error));
            }
            let runtime = management::runtime()?;
            runtime.block_on(async {
                let state = &endpoint.enrollment;
                let address = endpoint.address;
                match action {
                    Action::Stage => management::stage_bundle(
                        state,
                        address,
                        &candidate.ok_or("Build a hardware candidate first.")?.bundle,
                    )
                    .await
                    .map(|report| Reply::Staged(report.id().into())),
                    Action::Check => management::check_bundle(
                        state,
                        address,
                        &candidate.ok_or("Build a hardware candidate first.")?.bundle,
                    )
                    .await
                    .map(Reply::Checked),
                    Action::Prepare => hardware::prepare(
                        state,
                        address,
                        &staged.ok_or("Transfer the candidate first.")?,
                    )
                    .await
                    .map(Reply::Observed),
                    Action::Activate => hardware::activate(
                        state,
                        address,
                        &selected_run.ok_or("Prepare a hardware test first.")?,
                        duration.ok_or("Enter a positive duration.")?,
                    )
                    .await
                    .map(Reply::Observed),
                    Action::Supervise => {
                        let (commands, receipts) =
                            command_stream.ok_or("Prepare a hardware test first.")?;
                        hardware::supervise_with_commands(
                            state,
                            address,
                            &selected_run.ok_or("Prepare a hardware test first.")?,
                            duration.ok_or("Enter a positive duration.")?,
                            commands,
                            || cancel.load(Ordering::Acquire),
                            |receipt| {
                                receipts.try_send(receipt).map_err(|_| {
                                    "Studio could not receive the command receipt.".to_owned()
                                })?;
                                crate::preparation::wake();
                                Ok(())
                            },
                        )
                        .await
                        .map(Reply::Observed)
                    }
                    Action::Stop => hardware::stop(
                        state,
                        address,
                        &selected_run.ok_or("There is no hardware test to stop.")?,
                    )
                    .await
                    .map(Reply::Observed),
                    Action::Refresh => hardware::status(state, address).await.map(Reply::Observed),
                    _ => Err("Invalid hardware management request.".into()),
                }
            })
        });
    }

    fn start(
        &mut self,
        action: Action,
        work: impl FnOnce(Arc<AtomicBool>) -> Result<Reply, String> + Send + 'static,
    ) {
        self.uncertain |= action.controls_hardware();
        if action != Action::Refresh {
            self.error = None;
        }
        if matches!(action, Action::Prepare | Action::Supervise) {
            self.supervision_error = None;
        }
        let job = Job::spawn(work);
        if action == Action::Supervise {
            self.supervision = Some(job);
            self.refresh_after = None;
        } else {
            self.job = Some((action, job));
        }
    }

    pub fn poll(&mut self, editor: &mut Editor, ctx: &bevy_egui::egui::Context) {
        if let Some(saved) = self.enrollment_flow.poll() {
            if let Some(project) = &self.project {
                editor
                    .preferences
                    .hardware_enrollments
                    .insert(project.clone(), saved.pending.clone());
                if let Err(error) = editor.preferences.save() {
                    self.error = Some(format!("Couldn’t remember the enrollment request: {error}"));
                }
            }
            self.use_saved_enrollment(saved);
        }
        if let Some(scan) = &mut self.nearby_scan
            && let Some(result) = scan.poll()
        {
            self.nearby_scan = None;
            match result {
                Ok(hosts) => self.nearby = Some(hosts),
                Err(error) => self.discovery_error = Some(error),
            }
        }
        if let Some(job) = &mut self.picker
            && let Some(result) = job.poll()
        {
            self.picker = None;
            match result {
                Ok(Some(path)) => self.enrollment = path.display().to_string(),
                Ok(None) => (),
                Err(error) => self.error = Some(error),
            }
        }
        if let Some((action, work)) = &mut self.job
            && let Some(result) = work.poll()
        {
            let action = *action;
            let cancelled = action == Action::Build && work.cancelled.load(Ordering::Acquire);
            self.job = None;
            self.refresh_after = Some(Instant::now() + REFRESH);
            if action == Action::Build {
                self.build_stage = None;
            }
            match result {
                Ok(Reply::Connected(host, status)) => {
                    self.enrollment_flow.connected(&host.fingerprint);
                    if let Some((project, endpoint)) =
                        self.project.clone().zip(self.endpoint.clone())
                    {
                        if editor
                            .preferences
                            .hardware_enrollments
                            .get(&project)
                            .is_some_and(|saved| saved.host_fingerprint == host.fingerprint)
                        {
                            editor.preferences.hardware_enrollments.remove(&project);
                        }
                        editor.preferences.hardware_hosts.insert(project, endpoint);
                        if let Err(error) = editor.preferences.save() {
                            self.error = Some(error);
                        }
                    }
                    self.connection = Some(host);
                    self.observe(status);
                }
                Ok(Reply::Built(_)) if cancelled => (),
                Ok(Reply::Built(candidate)) => {
                    self.candidate = Some(candidate);
                    self.candidate_outdated = false;
                    self.staged = None;
                    self.packages = None;
                }
                Ok(Reply::Staged(id)) => {
                    self.staged = Some(id);
                    self.packages = None;
                }
                Ok(Reply::Checked(packages)) => self.packages = Some(packages),
                Ok(Reply::Observed(status)) => self.observe(status),
                Ok(Reply::Outdated(error)) => {
                    self.candidate_outdated = true;
                    self.confirming = false;
                    self.uncertain = false;
                    self.error = Some(error);
                }
                Err(_) if cancelled => (),
                Err(error) if action == Action::Build => self.build_error = Some(error),
                Err(error) if matches!(action, Action::Connect | Action::Refresh) => {
                    self.connection_error = Some(error);
                }
                Err(error) => self.error = Some(error),
            }
        }
        if let Some(work) = &mut self.supervision
            && let Some(result) = work.poll()
        {
            self.supervision = None;
            self.controller.finish();
            self.refresh_after = None;
            match result {
                Ok(Reply::Outdated(error)) => {
                    self.candidate_outdated = true;
                    self.uncertain = false;
                    self.error = Some(error);
                }
                Ok(_) => (),
                Err(error) => self.supervision_error = Some(error),
            }
        }
        let run = self
            .observation
            .as_ref()
            .and_then(|status| status.run.as_ref());
        self.controller.poll(
            run,
            self.endpoint
                .as_ref()
                .filter(|_| self.connection_error.is_none()),
            ctx,
        );
        if self.connection.is_some() && self.job.is_none() {
            let delay = self.refresh_after.map_or(Duration::ZERO, |time| {
                time.saturating_duration_since(Instant::now())
            });
            if delay.is_zero() {
                self.submit(Action::Refresh);
            } else {
                ctx.request_repaint_after(delay);
            }
        }
        if self.job.is_some() || self.picker.is_some() || self.starting_supervision() {
            ctx.request_repaint_after(Duration::from_millis(55));
        }
    }

    fn observe(&mut self, status: HardwareStatus) {
        if let Some(run) = status.run.as_ref()
            && self
                .test_report
                .as_ref()
                .is_none_or(|report| report.test != run.id)
            && let Ok(report) = TestReport::capture(&status, &run.id)
        {
            self.test_report = Some(Arc::new(report));
        }
        self.reveal_execution |= self.has_open_test()
            && status.run.as_ref().is_some_and(|run| {
                matches!(
                    run.state,
                    HardwareState::Stopped { .. } | HardwareState::Faulted { .. }
                )
            });
        if self.owns_run()
            && self.has_open_test()
            && let Some(previous) = self.run()
            && status
                .run
                .as_ref()
                .is_none_or(|current| current.id != previous.id)
        {
            self.unconfirmed_release = Some(previous.id.clone());
        }
        if let (Some(unconfirmed), Some(current)) = (&self.unconfirmed_release, &status.run)
            && current.id == *unconfirmed
            && matches!(current.state, HardwareState::Stopped { .. })
        {
            self.unconfirmed_release = None;
        }
        self.observation = Some(status);
        self.observed_at = Some(Instant::now());
        self.connection_error = None;
        self.uncertain = false;
        if !self.ready_for_activation() {
            self.confirming = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardware_build_uses_one_cancellation_token_for_cancel_and_project_close() {
        let mut state = State::default();
        for close_project in [false, true] {
            let (send, receive) = std::sync::mpsc::channel();
            let (release, wait) = std::sync::mpsc::channel();
            state.start(Action::Build, move |cancel| {
                send.send(cancel.clone()).unwrap();
                wait.recv().unwrap();
                Err("Build cancelled".into())
            });
            let worker = receive.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(!worker.load(Ordering::Acquire));
            if close_project {
                state = State::default();
            } else {
                state.cancel_build();
                assert!(state.cancelling_build());
            }
            assert!(worker.load(Ordering::Acquire));
            release.send(()).unwrap();
        }
        assert!(state.action().is_none());
        assert!(state.candidate.is_none());
    }

    fn observation(id: Option<&str>, phase: serde_json::Value, owned: bool) -> HardwareStatus {
        let run = id.map(|id| {
            serde_json::json!({
                "id": id, "candidate": "b".repeat(64), "state": phase,
            })
        });
        serde_json::from_value(serde_json::json!({"schema": 1, "can_control": owned, "run": run}))
            .unwrap()
    }

    #[test]
    fn authorized_hardware_blocks_navigation_until_the_host_confirms_release() {
        let mut state = State::default();
        let id = "a".repeat(32);
        state.observe(observation(
            Some(&id),
            serde_json::json!({"phase": "ready", "slots_initialized": 2}),
            true,
        ));
        assert!(state.locks_navigation());
        state.observe(observation(
            Some(&id),
            serde_json::json!({"phase": "stopping"}),
            true,
        ));
        assert!(state.locks_navigation());
        state.observe(observation(None, serde_json::Value::Null, false));
        assert!(state.locks_navigation());
        assert!(state.unconfirmed_release());
        state.observe(observation(
            Some(&id),
            serde_json::json!({"phase": "stopped", "reason": "requested"}),
            true,
        ));
        assert!(!state.locks_navigation());
        assert!(!state.unconfirmed_release());
    }

    #[test]
    fn observing_another_workstation_does_not_claim_its_hardware_authority() {
        let mut state = State::default();
        let id = "a".repeat(32);
        state.observe(observation(
            Some(&id),
            serde_json::json!({"phase": "active", "duration_ms": 3000, "authority": "autonomous"}),
            false,
        ));
        assert!(state.has_open_test());
        assert!(!state.owns_run());
        assert!(!state.locks_navigation());
        assert!(!state.ready_for_activation());
    }

    #[test]
    fn stop_request_and_connection_loss_take_priority_over_the_cached_active_report() {
        let mut state = State::default();
        let id = "a".repeat(32);
        let mut active = observation(
            Some(&id),
            serde_json::json!({"phase": "active", "duration_ms": 3000, "authority": "supervised"}),
            true,
        );
        active.remaining_ms = Some(2100);
        state.observe(active);
        let observed_at = state.observed_at.unwrap();
        let header = |state: &State| super::super::header_status(state).map(|(label, _)| label);
        assert_eq!(header(&state), Some("Hardware · Active"));
        assert_eq!(
            state.remaining_ms(observed_at + Duration::from_secs(1)),
            Some(1100)
        );
        assert_eq!(
            state.remaining_ms(observed_at + Duration::from_secs(3)),
            Some(0)
        );
        assert_eq!(header(&state), Some("Hardware · Active"));
        assert!(state.locks_navigation());
        state.start(Action::Stop, |_| Ok(Reply::Outdated(String::new())));
        assert_eq!(header(&state), Some("Hardware · Stop requested"));
        assert_eq!(state.remaining_ms(observed_at), None);
        assert!(state.command_unavailable().is_some());
        assert!(state.locks_navigation());

        state.connection_error = Some("Connection lost".into());
        assert_eq!(header(&state), Some("Hardware · State unknown"));
        assert_eq!(state.remaining_ms(observed_at), None);
        assert!(state.locks_navigation());

        state.job = None;
        state.observe(observation(
            Some(&id),
            serde_json::json!({"phase": "stopped", "reason": "requested"}),
            true,
        ));
        assert_eq!(header(&state), None);
        assert!(!state.locks_navigation());
    }

    #[test]
    fn commands_require_the_local_supervisor_for_the_exact_active_test() {
        let mut state = State::default();
        let id = "a".repeat(32);
        let active =
            serde_json::json!({"phase": "active", "duration_ms": 3000, "authority": "supervised"});
        state.observe(observation(Some(&id), active.clone(), true));
        assert!(state.command_unavailable().is_some());

        state.supervision = Some(Job::spawn(|_| Ok(Reply::Outdated(String::new()))));
        let _channels = state.controller.start(&id);
        assert_eq!(state.command_unavailable(), None);
        state.observe(observation(Some(&"b".repeat(32)), active, true));
        assert!(state.command_unavailable().is_some());
    }

    #[test]
    fn supervised_workspace_keeps_the_stop_action_browser_and_inputs_inside_the_window() {
        use bevy_egui::egui;
        use phoxal_host::management::hardware::{
            ControllerDelivery, ControllerPortKind, PublicControllerPort,
        };
        let (_folder, mut editor) = Editor::testing_rover();
        let mut state = State::default();
        let id = "a".repeat(32);
        state.observe(observation(
            Some(&id),
            serde_json::json!({"phase":"active","duration_ms":3000,"authority":"supervised"}),
            true,
        ));
        state.supervision = Some(Job::spawn(|_| Ok(Reply::Outdated(String::new()))));
        let _channels = state.controller.start(&id);
        state.controller.set_ports(vec![
            PublicControllerPort {
                name: "turn".into(),
                kind: ControllerPortKind::Command,
                delivery: Some(ControllerDelivery::Continuous),
                payload: serde_json::json!({"type":"float"}),
            },
            PublicControllerPort {
                name: "lamp".into(),
                kind: ControllerPortKind::Command,
                delivery: Some(ControllerDelivery::Discrete),
                payload: serde_json::json!({"type":"unit"}),
            },
            PublicControllerPort {
                name: "velocity".into(),
                kind: ControllerPortKind::State,
                delivery: None,
                payload: serde_json::json!({"type":"float"}),
            },
        ]);
        let ctx = crate::ui_qualification::context();
        for size in [egui::vec2(1280., 800.), egui::vec2(900., 525.)] {
            let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            let mut draw = || {
                ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(rect),
                        focused: true,
                        ..Default::default()
                    },
                    |ui| {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE)
                            .show(ui, |ui| super::super::inspect(ui, &mut editor, &mut state));
                    },
                )
            };
            draw().drop_without_applying_deltas();
            let mut output = draw();
            let nodes = output
                .platform_output
                .accesskit_update
                .take()
                .unwrap()
                .nodes;
            output.drop_without_applying_deltas();
            for label in [
                "Stop Test",
                "Views",
                "Layout",
                "Browser",
                "Inputs 2 / 2",
                "Hold to apply",
                "Run",
                "Robot data",
                "velocity",
            ] {
                let b = nodes
                    .iter()
                    .find_map(|(_, node)| {
                        (node.label().or_else(|| node.value()) == Some(label))
                            .then(|| node.bounds())
                            .flatten()
                    })
                    .unwrap_or_else(|| panic!("missing {label}"));
                assert!(
                    b.x0 >= 0. && b.y0 >= 0. && b.x1 <= size.x as f64 && b.y1 <= size.y as f64,
                    "{label} {b:?} outside {size:?}"
                );
            }
            assert!(
                !editor.canvas.is_positive(),
                "Hardware has no measured 3D pose"
            );
            assert!(
                !nodes
                    .iter()
                    .any(|(_, node)| matches!(node.label(), Some("3D view" | "Replay to latest")))
            );
            assert!(!nodes.iter().any(|(_, node)| node.label() == Some("Truth")));
        }
    }

    #[test]
    fn execution_strip_leaves_the_details_visible_at_the_compact_size() {
        use bevy_egui::egui;

        let mut state = State::default();
        state.observe(observation(
            Some(&"a".repeat(32)),
            serde_json::json!({"phase": "active", "duration_ms": 3000, "authority": "supervised"}),
            true,
        ));
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900., 525.),
            )),
            ..Default::default()
        };
        for error in [None, Some("Disconnected".to_owned())] {
            state.connection_error = error;
            ctx.run_ui(input(), |ui| {
                let top = ui.cursor().top();
                super::super::authority_strip(ui, &mut state);
                let height = ui.cursor().top() - top;
                assert!(
                    (28. ..=112.).contains(&height),
                    "Execution strip is {height}pt tall"
                );
            })
            .drop_without_applying_deltas();
        }
    }
}
