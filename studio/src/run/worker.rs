//! Commands and lifecycle of the thread that owns the active simulation.
use phoxal::model::identity::{ExecutionIdentity, RunGeneration};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::management::Management;
use super::{GrabSpec, Mode, PLAYBACK_PUBLICATION, Pacing, PlaybackClock, Readout, Simulation};
use crate::assembly::Address;

pub enum Command {
    #[cfg(test)]
    Inspect(SyncSender<Readout>),
    Adopt(Result<Box<Simulation>, String>),
    Pause(ExecutionIdentity),
    /// The local owner is leaving this workspace. Suspend whichever run the
    /// preceding commands installed, including an in-flight reset or resume.
    SuspendForAuthoring,
    Resume(ExecutionIdentity),
    Step(ExecutionIdentity),
    Reset(ExecutionIdentity),
    Stop,
    Pacing(Pacing),
    InspectContacts(Option<Address>),
    Grab(ExecutionIdentity, Option<GrabSpec>),
    Tune(
        ExecutionIdentity,
        Address,
        Vec<(super::live_inspector::Setting, Option<f64>)>,
    ),
    Direct(ExecutionIdentity, Option<super::live_inspector::Lease>),
    PublicPort {
        identity: ExecutionIdentity,
        source: crate::powered::live::Source,
        call: crate::powered::live::Call,
        expires: Instant,
        reply: tokio::sync::oneshot::Sender<Result<crate::powered::live::Receipt, String>>,
    },
}
fn pause(simulation: &mut Simulation, state: &mut Readout) {
    simulation.powered.retire_live();
    simulation.powered.cancel_direct();
    state.mode = Mode::Paused;
}

pub(super) fn step_active(
    simulation: &mut Option<Simulation>,
    state: &mut Readout,
) -> Result<(), String> {
    let result = simulation.as_mut().ok_or("Run has stopped")?.step();
    if let Err(error) = &result {
        if simulation
            .as_ref()
            .is_some_and(|sim| sim.powered.is_interrupted())
        {
            return result;
        }
        let mut failed = simulation.take().expect("failed active Run");
        failed.grab = None;
        failed.powered.retire(&format!("Run fault: {error}"));
        failed.record_boundary(false);
        state.observation = Some(Arc::new(failed.visual_observation()));
        state.mode = Mode::Faulted;
        state.error = Some(error.clone());
    }
    result
}
struct QueuedCommand {
    stop_epoch: u64,
    command: Command,
}
pub(super) fn observe_stop(
    requested: &AtomicU64,
    handled: &mut u64,
    simulation: &mut Option<Simulation>,
    state: &mut Readout,
) -> bool {
    let epoch = requested.load(Ordering::Acquire);
    if epoch == *handled {
        return false;
    }
    *handled = epoch;
    if let Some(mut sim) = simulation.take() {
        sim.grab = None;
        sim.powered.retire_outputs();
        sim.record_boundary(false);
        state.observation = Some(Arc::new(sim.visual_observation()));
    }
    state.mode = Mode::Stopped;
    true
}
pub struct Worker {
    sender: SyncSender<QueuedCommand>,
    readout: Arc<Mutex<Readout>>,
    quit: Arc<AtomicBool>,
    stop_epoch: Arc<AtomicU64>,
    management: Management,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Default for Worker {
    fn default() -> Self {
        Self::new()
    }
}
impl Worker {
    pub fn new() -> Self {
        let (sender, receiver) = mpsc::sync_channel::<QueuedCommand>(64);
        let readout = Arc::new(Mutex::new(Readout::default()));
        let output = readout.clone();
        let quit = Arc::new(AtomicBool::new(false));
        let stop = quit.clone();
        let stop_epoch = Arc::new(AtomicU64::new(0));
        let requested_stop = stop_epoch.clone();
        let management = Management::start(stop_epoch.clone());
        let supervisor = management.link().clone();
        let thread = std::thread::spawn(move || {
            let mut simulation: Option<Simulation> = None;
            let mut state = Readout::default();
            let mut clock = PlaybackClock::new(Instant::now());
            let mut last_publication = Instant::now();
            let mut handled_stop = 0;
            let mut input_sequence = 0u64;
            let mut contact_focus = None;
            while !stop.load(Ordering::Acquire) {
                let first = receiver.try_recv().ok();
                if first.is_none() {
                    // Unpark tokens survive the queue check and wake timed waits as well.
                    if state.mode != Mode::Running {
                        std::thread::park();
                    } else {
                        let wait = clock.wait(Instant::now(), state.pacing);
                        if !wait.is_zero() {
                            std::thread::park_timeout(wait);
                        }
                    }
                }
                let commands = first.into_iter().chain(receiver.try_iter()).take(64);
                let mut commands_received = false;
                let mut reset_published = false;
                let mut stopped = observe_stop(
                    &requested_stop,
                    &mut handled_stop,
                    &mut simulation,
                    &mut state,
                );
                let mut dirty = stopped;
                for queued in commands {
                    commands_received = true;
                    dirty = true;
                    stopped |= observe_stop(
                        &requested_stop,
                        &mut handled_stop,
                        &mut simulation,
                        &mut state,
                    );
                    dirty |= stopped;
                    let command = queued.command;
                    if queued.stop_epoch != handled_stop {
                        match command {
                            #[cfg(test)]
                            Command::Inspect(sender) => {
                                let _ = sender.send(state.clone());
                            }
                            Command::PublicPort { reply, .. } => {
                                let _ = reply.send(Err(
                                    "The Run stopped before receiving the Controller request."
                                        .into(),
                                ));
                            }
                            _ => {}
                        }
                        continue;
                    }
                    let current = simulation.as_ref().map(|s| s.identity.clone()).or_else(|| {
                        (state.mode == Mode::Faulted)
                            .then(|| state.observation.as_ref().map(|o| o.identity.clone()))
                            .flatten()
                    });
                    let input = matches!(&command, Command::Grab(..));
                    let result = (|| {
                        if input {
                            input_sequence = input_sequence
                                .checked_add(1)
                                .ok_or("Input admission sequence exhausted")?;
                        }
                        match command {
                            #[cfg(test)]
                            Command::Inspect(sender) => {
                                if let Some(sim) = &simulation {
                                    state.observation = Some(Arc::new(sim.visual_observation()));
                                }
                                let _ = sender.send(state.clone());
                            }
                            Command::Adopt(candidate) => {
                                let mut new = *candidate?;
                                let prepared = new.prepared.clone();
                                let generation = current
                                    .as_ref()
                                    .map(|id| id.generation.successor())
                                    .transpose()
                                    .map_err(|e| e.to_string())?
                                    .unwrap_or(RunGeneration::INITIAL);
                                new.identity.generation = generation;
                                new.powered.seal_execution_identity(&new.identity);
                                new.observe();
                                supervisor.bind(handled_stop, new.powered.interrupt_handle());
                                simulation = Some(new);
                                state.prepared = Some(prepared);
                                state.error = None;
                                if state.mode != Mode::Paused {
                                    state.mode = Mode::Running;
                                }
                                clock = PlaybackClock::new(Instant::now());
                            }
                            Command::SuspendForAuthoring => {
                                if state.mode == Mode::Running
                                    && let Some(sim) = &mut simulation
                                {
                                    pause(sim, &mut state);
                                }
                            }
                            Command::InspectContacts(address) => contact_focus = address,
                            Command::Pacing(value) => {
                                state.pacing = value;
                                clock = PlaybackClock::new(Instant::now());
                            }
                            Command::PublicPort {
                                source,
                                identity,
                                call,
                                expires,
                                reply,
                            } => {
                                if let Some(sim) = simulation.as_mut().filter(|sim| {
                                    sim.identity == identity && state.mode == Mode::Running
                                }) {
                                    if !reply.is_closed() && Instant::now() < expires {
                                        sim.powered.stage_live(source, call, expires, reply);
                                    }
                                } else {
                                    let _ = reply.send(Err("The running Scene or its generation changed. Inspect the Run again.".into()));
                                }
                            }
                            Command::Stop => unreachable!("Stop never enters the ordinary queue"),
                            command => {
                                let expected = match &command {
                                    Command::Pause(id)
                                    | Command::Resume(id)
                                    | Command::Step(id)
                                    | Command::Reset(id)
                                    | Command::Grab(id, _)
                                    | Command::Tune(id, ..)
                                    | Command::Direct(id, _) => id,
                                    _ => unreachable!(),
                                };
                                if current.as_ref() != Some(expected) {
                                    return Err("stale Run generation rejected".into());
                                }
                                if matches!(command, Command::Reset(_)) {
                                    let capture = state
                                        .prepared
                                        .clone()
                                        .ok_or("Run capture is unavailable")?;
                                    let interrupt = crate::runtime::native::RunInterrupt::default();
                                    supervisor.bind(handled_stop, interrupt.clone());
                                    state.resetting = true;
                                    if let Some(active) = &simulation {
                                        state.observation =
                                            Some(Arc::new(active.visual_observation()));
                                    }
                                    *output.lock().unwrap_or_else(|error| error.into_inner()) =
                                        state.clone();
                                    reset_published = true;
                                    crate::preparation::wake();

                                    let replacement =
                                        Simulation::reset(capture, expected, interrupt);
                                    state.resetting = false;
                                    if stop.load(Ordering::Acquire)
                                        || requested_stop.load(Ordering::Acquire) != handled_stop
                                    {
                                        // The candidate is reaped before Stop publishes the previous capture.
                                        return Ok(());
                                    }
                                    clock = PlaybackClock::new(Instant::now());
                                    let mut replacement = match replacement {
                                        Ok(replacement) => replacement,
                                        Err(error) => {
                                            if let Some(active) = &simulation {
                                                supervisor.bind(
                                                    handled_stop,
                                                    active.powered.interrupt_handle(),
                                                );
                                            }
                                            return Err(error);
                                        }
                                    };
                                    if let Some(active) = &simulation {
                                        replacement.powered.live_tuning =
                                            active.powered.live_tuning.clone();
                                    }
                                    replacement.observe();
                                    simulation = Some(replacement);
                                    if state.mode == Mode::Faulted {
                                        state.mode = Mode::Paused;
                                    }
                                    state.error = None;
                                    return Ok(());
                                }
                                if state.mode == Mode::Faulted {
                                    return Err("Run faulted; explicitly Reset or Restart before executing again".into());
                                }
                                let sim = simulation.as_mut().ok_or("Run has stopped")?;
                                match command {
                                    Command::Pause(_) => pause(sim, &mut state),
                                    Command::Resume(_) => {
                                        state.mode = Mode::Running;
                                        clock = PlaybackClock::new(Instant::now());
                                    }
                                    Command::Step(_) => {
                                        if state.mode != Mode::Paused {
                                            return Err("Step requires Paused".into());
                                        }
                                        step_active(&mut simulation, &mut state)?;
                                        if let Some(sim) = &mut simulation {
                                            sim.record_boundary(false);
                                        }
                                    }
                                    Command::Tune(_, address, changes) => {
                                        sim.tune(address, changes)?;
                                        state.observation =
                                            Some(Arc::new(sim.visual_observation()));
                                    }
                                    Command::Direct(_, request)
                                        if state.mode == Mode::Running || request.is_none() =>
                                    {
                                        sim.lease(request)?;
                                    }
                                    Command::Direct(..) => {}
                                    Command::Grab(_, spec) => {
                                        if let Some(spec) = &spec {
                                            let now = sim.tick * sim.prepared.environment.step_ns;
                                            if spec
                                                .local
                                                .iter()
                                                .chain(&spec.target)
                                                .any(|v| !v.is_finite())
                                                || !spec.maximum_force.is_finite()
                                                || !(0.0..=100.).contains(&spec.maximum_force)
                                                || spec.maximum_force == 0.
                                                || spec.valid_until_ns <= now
                                                || spec.valid_until_ns - now > 200_000_000
                                                || !sim.bodies.contains_key(&spec.body)
                                            {
                                                return Err("Grab request violates its captured body, force or deadline bounds".into());
                                            }
                                        }
                                        sim.grab = spec;
                                    }
                                    _ => unreachable!(),
                                }
                            }
                        }
                        Ok::<_, String>(())
                    })();
                    if input
                        && result.is_ok()
                        && let Some(sim) = &mut simulation
                    {
                        sim.last_input_sequence = input_sequence;
                    }
                    if let Err(e) = result
                        && requested_stop.load(Ordering::Acquire) == handled_stop
                        && (state.mode != Mode::Faulted || state.error.is_none())
                    {
                        state.error = Some(e);
                    }
                }
                if stopped
                    || observe_stop(
                        &requested_stop,
                        &mut handled_stop,
                        &mut simulation,
                        &mut state,
                    )
                {
                    dirty = true;
                }
                if let Some(sim) = &mut simulation {
                    sim.contact_focus.clone_from(&contact_focus);
                }
                if state.mode == Mode::Running
                    && let Some(sim) = &simulation
                {
                    let step_ns = sim.prepared.environment.step_ns;
                    // Publish and service input frequently even when simulation falls behind.
                    // A 64-tick batch hides 128 ms at a 2 ms step and can expire live input.
                    // Bound wall time as well: one expensive Driver boundary must not be
                    // followed by another long batch before the viewport gets its pose.
                    // These scheduling limits never change dt or skip logical ticks.
                    let publish_by = Instant::now() + Duration::from_millis(8);
                    for _ in 0..8 {
                        if observe_stop(
                            &requested_stop,
                            &mut handled_stop,
                            &mut simulation,
                            &mut state,
                        ) {
                            dirty = true;
                            break;
                        }
                        if !clock.take_step(Instant::now(), state.pacing, step_ns) {
                            break;
                        }
                        dirty = true;
                        if step_active(&mut simulation, &mut state).is_err() {
                            break;
                        }
                        if observe_stop(
                            &requested_stop,
                            &mut handled_stop,
                            &mut simulation,
                            &mut state,
                        ) {
                            dirty = true;
                            break;
                        }
                        if Instant::now() >= publish_by {
                            break;
                        }
                    }
                }
                if dirty
                    && (commands_received
                        || state.mode != Mode::Running
                        || last_publication.elapsed() >= PLAYBACK_PUBLICATION)
                {
                    if let Some(sim) = &simulation {
                        state.observation = Some(Arc::new(sim.visual_observation()));
                    }
                    *output.lock().unwrap_or_else(|e| e.into_inner()) = state.clone();
                    last_publication = Instant::now();
                    if reset_published {
                        crate::preparation::wake();
                    }
                }
            }
        });
        Self {
            sender,
            readout,
            quit,
            stop_epoch,
            management,
            thread: Some(thread),
        }
    }
    pub fn send(&self, c: Command) -> Result<(), String> {
        if matches!(c, Command::Stop) {
            self.stop_epoch
                .try_update(Ordering::AcqRel, Ordering::Acquire, |epoch| {
                    epoch.checked_add(1)
                })
                .map_err(|_| "Stop request sequence exhausted".to_string())?;
            self.management.stop();
            self.wake();
            return Ok(());
        }
        let result = self
            .sender
            .try_send(QueuedCommand {
                stop_epoch: self.stop_epoch.load(Ordering::Acquire),
                command: c,
            })
            .map_err(|error| {
                let command = match error {
                    mpsc::TrySendError::Full(command)
                    | mpsc::TrySendError::Disconnected(command) => command,
                };
                let message = "Run command queue is full or closed.";
                if let Command::PublicPort { reply, .. } = command.command {
                    let _ = reply.send(Err(message.into()));
                }
                message.into()
            });
        self.wake();
        result
    }
    fn wake(&self) {
        if let Some(thread) = &self.thread {
            thread.thread().unpark();
        }
    }
    #[cfg(test)]
    pub(super) fn inspect(&self) -> Readout {
        let (sender, receiver) = mpsc::sync_channel(1);
        self.send(Command::Inspect(sender)).unwrap();
        receiver.recv_timeout(Duration::from_secs(10)).unwrap()
    }
    pub fn read(&self) -> Readout {
        self.readout
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Release);
        let _ = self.send(Command::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(all(test, target_os = "macos", target_arch = "aarch64"))]
mod tests {
    use super::*;
    use crate::{
        powered::HostMode,
        run::{Prepared, testing},
    };
    use std::{fs, sync::atomic::AtomicUsize};

    #[test]
    #[ignore = "requires a provisioned Linux VM image and signed launcher"]
    fn linux_vm_camera_reset_reuses_the_capture_and_can_stop_during_guest_boot() {
        let example = "examples/perception/native-camera";
        let folder = tempfile::tempdir().unwrap();
        testing::copy_repository_paths(
            folder.path(),
            &[
                example,
                "library/behaviors/battery-reserve",
                "library/behaviors/depth-obstacle",
            ],
        );
        let scene = folder.path().join(example).join("scene.xml");
        let capture = Prepared::capture_for_play(
            &scene,
            &AtomicBool::new(false),
            None,
            HostMode::LinuxVm,
            |_| {},
        )
        .unwrap();
        let mut sim = Simulation::new(capture.clone(), RunGeneration::INITIAL).unwrap();
        for _ in 0..20 {
            sim.step().unwrap();
        }
        let id = sim.identity.clone();
        let worker = Worker::new();
        worker.send(Command::Adopt(Ok(Box::new(sim)))).unwrap();
        worker.send(Command::Pause(id.clone())).unwrap();
        let paused = worker.inspect();
        assert_eq!(paused.mode, Mode::Paused);
        assert!(paused.observation.unwrap().tick >= 20);

        fs::remove_file(&scene).unwrap();
        worker.send(Command::Reset(id.clone())).unwrap();
        let reset = worker.inspect();
        assert!(reset.error.is_none(), "{:?}", reset.error);
        assert_eq!(reset.mode, Mode::Paused);
        assert!(Arc::ptr_eq(&reset.prepared.unwrap(), &capture));
        let fresh = reset.observation.unwrap();
        assert_eq!(fresh.tick, 0);
        assert_eq!(fresh.identity.run, id.run);
        assert_eq!(fresh.identity.configuration, id.configuration);
        assert_eq!(
            fresh.identity.generation,
            id.generation.successor().unwrap()
        );
        assert!(fresh.powered.perception.is_empty());
        worker.send(Command::Step(id)).unwrap();
        let rejected = worker.inspect();
        assert!(rejected.error.unwrap().contains("stale"));
        assert_eq!(rejected.observation.unwrap().tick, 0);

        for _ in 0..20 {
            worker.send(Command::Step(fresh.identity.clone())).unwrap();
        }
        let replay = worker.inspect();
        let replay = replay.observation.unwrap();
        assert_eq!(replay.tick, 20);
        assert!(replay.powered.host_faults.is_empty());
        assert_eq!(replay.powered.perception.len(), 2);
        assert!(
            replay
                .powered
                .perception
                .values()
                .all(
                    |sample| sample.validity == phoxal::physical::Validity::Fresh
                        && sample.value.is_some()
                )
        );

        worker.send(Command::Reset(fresh.identity.clone())).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let current = worker.read();
            if current.resetting && worker.management.tracks_hosts() {
                let retained = current.observation.unwrap();
                assert_eq!(retained.identity, fresh.identity);
                assert_eq!(retained.tick, replay.tick);
                break;
            }
            assert!(
                Instant::now() < deadline,
                "Reset never published a pending guest"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        let started = Instant::now();
        worker.send(Command::Stop).unwrap();
        let stopped = worker.inspect();
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(125),
            "Stop took {elapsed:?}"
        );
        assert_eq!(stopped.mode, Mode::Stopped);
        assert!(!stopped.resetting);
        let retained = stopped.observation.unwrap();
        assert_eq!(retained.identity, fresh.identity);
        assert_eq!(retained.tick, replay.tick);
        assert!(retained.powered.host_faults.is_empty());
        tracing::subscriber::with_default(
            tracing_subscriber::fmt()
                .without_time()
                .with_test_writer()
                .finish(),
            || {
                tracing::info!(
                    ?elapsed,
                    "Stopped while the replacement Linux guests were booting"
                )
            },
        );
    }

    #[test]
    #[ignore = "requires a provisioned Linux VM image and signed launcher"]
    fn simultaneous_linux_vm_stalls_keep_stop_and_other_hosts_responsive() {
        let repo = crate::test_data::path("");
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        testing::copy(
            &repo.join("examples/getting-started/light-strip/blinker"),
            root,
            &crate::bindings::sdk_directory().unwrap(),
        );

        // This fixture combines independent Systems in a standalone Scene.
        // The example Project declares only its original System.
        fs::remove_file(root.join("project.xml")).unwrap();
        let blinker = root.join("behaviors/blinker");
        let healthy = root.join("behaviors/healthy");
        fs::create_dir_all(healthy.join("src")).unwrap();
        let uid = phoxal::model::identity::DefinitionUid::from_bytes([0x6e; 16]).unwrap();
        fs::write(
            healthy.join("behavior.xml"),
            format!(
                r#"<behavior schema="1" uid="{uid}" version="0.1.0" name="Healthy blinker" entry="Blinker"/>"#
            ),
        )
        .unwrap();
        let manifest = fs::read_to_string(blinker.join("Cargo.toml")).unwrap();
        fs::write(
            healthy.join("Cargo.toml"),
            manifest.replace("phoxal-strip-blinker", "phoxal-strip-healthy"),
        )
        .unwrap();
        let source = fs::read_to_string(blinker.join("src/lib.rs")).unwrap();
        let source = source.replace("hz = 2", "hz = 500");
        fs::write(
            healthy.join("src/lib.rs"),
            source.replace("let on = !self.on;", "let on = true;"),
        )
        .unwrap();
        fs::write(
            blinker.join("src/lib.rs"),
            source.replace("#![no_std]", "").replace(
                "fn blink(&mut self) -> Result<(), Error> {",
                "fn blink(&mut self, context: &phoxal::behavior::Context) -> Result<(), Error> {
        if context.now() >= core::time::Duration::from_millis(22) {
            std::thread::sleep(core::time::Duration::from_secs(30));
        }",
            ),
        )
        .unwrap();

        let system = fs::read_to_string(root.join("system.xml")).unwrap();
        fs::write(
            root.join("healthy.system.xml"),
            system
                .replace("yau73hlx35ewfifsxurn7qnxgu", "ybu73hlx35ewfifsxurn7qnxgu")
                .replace(r#"id="blinker""#, r#"id="healthy""#)
                .replace(
                    "behaviors/blinker/behavior.xml",
                    "behaviors/healthy/behavior.xml",
                )
                .replace(r#"from="blinker."#, r#"from="healthy."#),
        )
        .unwrap();
        let scene = root.join("scene.xml");
        fs::write(
            &scene,
            fs::read_to_string(&scene).unwrap().replace(
                "</scene>",
                r#"  <include id="peer" ownership="owned" path="system.xml" placement="fixed" position="1 0 0">
    <anchor endpoint="primary"/>
  </include>
  <include id="healthy" ownership="owned" path="healthy.system.xml" placement="fixed" position="2 0 0">
    <anchor endpoint="primary"/>
  </include>
</scene>"#,
            ),
        ).unwrap();
        let prepared = Prepared::capture_for_play(
            &scene,
            &AtomicBool::new(false),
            None,
            HostMode::LinuxVm,
            |_| {},
        )
        .unwrap();
        let warm = || {
            let mut sim = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
            for _ in 0..11 {
                sim.step().unwrap();
            }
            assert_eq!(sim.tick, 11);
            assert!(sim.powered.observation.host_faults.is_empty());
            sim
        };

        let mut sim = warm();
        let active = Arc::new(AtomicUsize::new(0));
        sim.powered.parallel_calls_in_progress = Some(active.clone());
        let worker = Worker::new();
        worker.send(Command::Adopt(Ok(Box::new(sim)))).unwrap();
        let started = Instant::now();
        let mut overlap_since = None;
        loop {
            if active.load(Ordering::Acquire) >= 2 {
                let since = overlap_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= Duration::from_millis(25) {
                    break;
                }
            } else {
                overlap_since = None;
            }
            assert!(
                started.elapsed() < Duration::from_secs(2),
                "The two stalled Hosts never waited for replies at the same time"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        let started = Instant::now();
        worker.send(Command::Stop).unwrap();
        let stopped = worker.inspect();
        let stop_time = started.elapsed();
        assert!(
            stop_time < Duration::from_millis(125),
            "Stop took {stop_time:?}"
        );
        assert_eq!(worker.management.delivered(), 1);
        assert_eq!(stopped.mode, Mode::Stopped);
        assert!(stopped.error.is_none());
        let observation = stopped.observation.unwrap();
        assert_eq!(observation.tick, 11);
        assert!(observation.powered.host_faults.is_empty());
        assert!(
            observation
                .powered
                .lights
                .values()
                .all(|light| !light.current_on)
        );
        drop(worker);

        let mut sim = warm();
        sim.step().unwrap();
        let faults = &sim.powered.observation.host_faults;
        assert_eq!(faults.len(), 2, "{faults:?}");
        for (host, fault) in faults {
            assert!(matches!(host.scope[0].as_str(), "peer" | "strip"));
            assert_eq!(fault.time_ns, 22_000_000);
            assert!(
                fault.message.contains("missed its reply deadline"),
                "{fault:?}"
            );
        }
        let healthy_light_energy = |sim: &Simulation| {
            sim.powered
                .observation
                .lights
                .iter()
                .filter(|(address, _)| address.scope[0].as_str() == "healthy")
                .map(|(_, light)| light.energy_j)
                .sum::<f64>()
        };
        let mut healthy_energy = 0.;
        for _ in 0..15 {
            sim.step().unwrap();
            healthy_energy += healthy_light_energy(&sim);
        }
        assert_eq!(sim.powered.observation.host_faults.len(), 2);
        assert!(
            healthy_energy > 0.,
            "The healthy Host stopped driving its lights"
        );
        assert!(sim.powered.observation.lights.iter().all(|(address, light)|
            address.scope[0].as_str() == "healthy" || !light.current_on));
        let subscriber = tracing_subscriber::fmt()
            .without_time()
            .with_test_writer()
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(?stop_time, "Stopped during two overlapping stalls");
        });
    }

    #[test]
    #[ignore = "requires a provisioned Linux VM image and signed launcher"]
    fn stop_interrupts_a_stalled_linux_vm_callback() {
        let repo = crate::test_data::path("");
        let folder = tempfile::tempdir().unwrap();
        testing::copy(
            &repo.join("examples/getting-started/light-strip/blinker"),
            folder.path(),
            &crate::bindings::sdk_directory().unwrap(),
        );
        let behavior = folder.path().join("behaviors/blinker/src/lib.rs");
        let source = fs::read_to_string(&behavior)
            .unwrap()
            .replace("#![no_std]", "")
            .replace("hz = 2", "hz = 500")
            .replace(
                "fn blink(&mut self) -> Result<(), Error> {",
                "fn blink(&mut self, context: &phoxal::behavior::Context) -> Result<(), Error> {
        if context.now() >= core::time::Duration::from_millis(20) {
            std::thread::sleep(core::time::Duration::from_secs(30));
        }",
            );
        fs::write(behavior, source).unwrap();
        let prepared = Prepared::capture_for_play(
            &folder.path().join("scene.xml"),
            &AtomicBool::new(false),
            None,
            HostMode::LinuxVm,
            |_| {},
        )
        .unwrap();
        let worker = Worker::new();
        worker
            .send(Command::Adopt(
                Simulation::new(prepared.clone(), RunGeneration::INITIAL).map(Box::new),
            ))
            .unwrap();
        let identity = worker.inspect().observation.unwrap().identity.clone();
        worker.send(Command::Pause(identity)).unwrap();
        assert_eq!(worker.inspect().mode, Mode::Paused);

        let mut sim =
            Simulation::new(prepared, RunGeneration::INITIAL.successor().unwrap()).unwrap();
        for _ in 0..10 {
            sim.step().unwrap();
        }
        let in_callback = Arc::new(AtomicBool::new(false));
        sim.powered.call_in_progress = Some(in_callback.clone());
        worker.send(Command::Adopt(Ok(Box::new(sim)))).unwrap();
        let before = worker.inspect();
        assert_eq!(before.mode, Mode::Paused);
        worker
            .send(Command::Step(before.observation.unwrap().identity.clone()))
            .unwrap();
        let started = Instant::now() + Duration::from_secs(2);
        let mut busy_since = None;
        loop {
            if in_callback.load(Ordering::Acquire) {
                let since = busy_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= Duration::from_millis(25) {
                    break;
                }
            } else {
                busy_since = None;
            }
            assert!(
                Instant::now() < started,
                "Host never entered the stalled callback"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        worker.send(Command::Stop).unwrap();
        let stopped = Instant::now() + Duration::from_millis(125);
        while worker.read().mode != Mode::Stopped {
            assert!(
                Instant::now() < stopped,
                "Stop waited for the Host callback deadline"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        let stopped = worker.inspect();
        assert!(stopped.error.is_none());
        let observation = stopped.observation.unwrap();
        assert_eq!(
            worker.management.delivered(),
            1,
            "Stop crossed the management session"
        );
        assert_eq!(observation.tick, 10);
        assert!(observation.powered.host_faults.is_empty());
        assert!(
            observation
                .powered
                .lights
                .values()
                .all(|light| !light.current_on)
        );
    }
}
