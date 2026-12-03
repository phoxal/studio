use super::*;
#[cfg(test)]
use crate::run::PlaybackAction;

pub(crate) fn fixture() -> tempfile::TempDir {
    let repo = crate::test_data::path("");
    let folder = tempfile::tempdir().unwrap();
    crate::run::testing::copy(
        &repo.join("examples/getting-started/scenario-basics"),
        folder.path(),
        &crate::bindings::sdk_directory().unwrap(),
    );
    folder
}

fn run_managed(path: &Path, seeds: &[u64], cancel: &AtomicBool) -> BatchReport {
    run_matrix(
        &[path.to_path_buf()],
        seeds,
        &[CaseParameters::default()],
        cancel,
        |_| {},
    )
}

fn capture_free_play(path: &Path, cancel: &AtomicBool) -> Result<Arc<Scene>, String> {
    Scene::capture_for_play(path, cancel, None, HostMode::LinuxVm, |_| {})
}

fn capture_test(path: &Path, cancel: &AtomicBool) -> Arc<Scene> {
    Scene::capture_scenario_test(path, cancel, |_| {}).unwrap()
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn managed_scenario_needs_no_system_host_and_retains_exact_runner() {
    let folder = fixture();
    let workstation_file = tempfile::NamedTempFile::new().unwrap();
    let canary = workstation_file.path().canonicalize().unwrap();
    std::fs::write(
        folder.path().join("tests/settle/build.rs"),
        format!(r#"
fn main() {{
    assert_eq!(std::env::consts::OS, "linux");
    assert!(!std::path::Path::new({canary:?}).exists());
    assert!(std::fs::read_dir("/sys/class/net").unwrap().all(|entry| entry.unwrap().file_name() == "lo"));
}}
"#),
    ).unwrap();
    let path = folder.path().join("scenario.xml");
    let (batch, capture) = run_matrix_captured(
        &path,
        &[7, 11],
        &[CaseParameters::default()],
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(
        batch.passed(),
        "{:#?}",
        batch
            .results
            .iter()
            .map(|report| &report.detail)
            .collect::<Vec<_>>()
    );
    let capture = capture.unwrap();
    assert!(capture.scene.powered.hosts.is_empty());
    assert_eq!(capture.program_transport(), HostMode::LinuxVm);
    assert!(capture.program.starts_with(b"\x7fELF"));
    assert_eq!(
        capture.program_rust_target(),
        crate::runtime::native::linux_vm::BUILD_TARGET
    );
    assert!(batch.results.iter().all(|report| {
        report.program_transport == Some(HostMode::LinuxVm)
            && report.program_rust_target.as_deref() == Some(capture.program_rust_target())
            && !report.assertions.is_empty()
    }));
    assert!(capture.require_report(&batch).is_ok());
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn managed_physical_inputs_preserve_free_state_and_repeat_the_same_seed() {
    let folder = tempfile::tempdir().unwrap();
    crate::run::testing::copy_rover(folder.path());
    let path = folder
        .path()
        .join("examples/robotics/controlled-rover/interventions.scenario.xml");
    let scene = capture_test(&path, &AtomicBool::new(false));
    let sources = scene
        .root
        .definitions
        .keys()
        .map(|path| (path.clone(), std::fs::read(path).unwrap()))
        .collect::<Vec<_>>();
    let mut free = crate::run::qualification_support::editor(scene.clone());
    free.run.action(PlaybackAction::Resume).unwrap();
    crate::run::qualification_support::sync_editor(&mut free);
    let before = free.run.state.observation.as_ref().unwrap().clone();
    let Definition::Scenario(definition) = scene.root.root().definition() else {
        panic!();
    };
    let prepared = build::compile(
        scene.clone(),
        definition.program.as_ref().unwrap(),
        &AtomicBool::new(false),
        &mut Default::default(),
        &RunInterrupt::default(),
    )
    .unwrap();
    let mut results = Vec::new();
    for seed in [7, 11, 7] {
        let mut session = Session::new(&prepared, seed).unwrap();
        session.simulation.as_mut().unwrap().observe();
        while session.simulation.is_some() {
            session.advance(&AtomicBool::new(false));
        }
        let trace = session.last.as_ref().unwrap().trace.as_ref().unwrap();
        let contact = "button/switch";
        let recent = trace.recent.lock().unwrap();
        let signals = || {
            recent
                .frames
                .iter()
                .flat_map(|frame| &frame.signals)
                .filter(|signal| signal.entity == contact)
        };
        for state in [0., 1.] {
            assert!(
                signals()
                    .any(|signal| signal.label == "Contact reading (0 or 1)"
                        && signal.value == state)
            );
        }
        drop(recent);
        assert_eq!(
            session.report.status,
            Status::Passed,
            "{}",
            session.report.detail
        );
        assert_eq!(session.report.assertions.len(), 5);
        assert_eq!(
            session
                .report
                .physical_inputs
                .iter()
                .map(|input| input.time_ns)
                .collect::<Vec<_>>(),
            [0, 0, 100_000_000, 400_000_000]
        );
        assert!(matches!(
            session.report.physical_inputs[0].stimulus,
            contract::Stimulus::InitialPlacement { .. }
        ));
        assert!(matches!(
            session.report.physical_inputs[1].stimulus,
            contract::Stimulus::Force { .. }
        ));
        assert!(matches!(
            session.report.physical_inputs[2].stimulus,
            contract::Stimulus::ReleaseForce { .. }
        ));
        assert!(matches!(
            session.report.physical_inputs[3].stimulus,
            contract::Stimulus::RetireHost { .. }
        ));
        for name in [
            "Host available before fault",
            "virtual Host retirement is observable",
        ] {
            assert!(
                session
                    .report
                    .assertions
                    .iter()
                    .any(|entry| { entry.assertion.name == name && entry.assertion.passed })
            );
        }
        let final_state = session.last.as_ref().unwrap();
        assert_eq!(final_state.powered.host_faults.len(), 1);
        assert!(
            final_state
                .powered
                .host_faults
                .values()
                .all(|reason| reason.message.contains("Scenario physical fault")),
            "the observed fault must be caused by this admitted intervention"
        );
        let entries = trace.recent.lock().unwrap().entries();
        let faults = entries
            .iter()
            .filter(|entry| {
                matches!(
                    entry.diagnostic,
                    Some(crate::run_observation::Diagnostic::HostFault { .. })
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(faults.len(), 1);
        assert_eq!(faults[0].time_ns, 400_000_000);
        assert_eq!(faults[0].level, "ERROR");
        assert!(faults[0].message.contains("Scenario physical fault"));
        let sensor = final_state
            .powered
            .contacts
            .iter()
            .find(|(address, _)| address.to_string() == contact)
            .expect("captured switch contact");
        assert_eq!(sensor.1.value, Some(0.));
        results.push(session.report);
    }
    assert_eq!(results[0].truth, results[2].truth);
    assert_eq!(
        results[0]
            .physical_inputs
            .iter()
            .map(|input| (input.time_ns, &input.stimulus))
            .collect::<Vec<_>>(),
        results[2]
            .physical_inputs
            .iter()
            .map(|input| (input.time_ns, &input.stimulus))
            .collect::<Vec<_>>()
    );
    assert_ne!(
        results[0].physical_inputs[0].stimulus, results[1].physical_inputs[0].stimulus,
        "declared test seeds drive explicit starting conditions"
    );
    // The paced visual task must preserve the exact authoritative physical/public evidence.
    // Irregular observation reads stand in for renderer/Inspector polling, never physical input.
    let task = task::Task::spawn(
        path.clone(),
        task::Target::Scenario { seeds: vec![7] },
        true,
    );
    // Preparation shares the Cargo lease with concurrent checks and captures.
    // Bound queue/build time separately from the paced visual execution itself.
    let deadline = Instant::now() + std::time::Duration::from_secs(120);
    let mut execution_deadline = None;
    let mut program_inputs = None;
    let mut polls = 0;
    let visual = loop {
        let snapshot = task.snapshot();
        if let Some(inputs) = &snapshot.program_inputs {
            assert!(Arc::ptr_eq(
                program_inputs.get_or_insert_with(|| inputs.clone()),
                inputs
            ));
        }
        if snapshot.phase == task::Phase::Running {
            execution_deadline
                .get_or_insert_with(|| Instant::now() + std::time::Duration::from_secs(30));
        }
        if let Some(report) = snapshot.results {
            assert!(report.passed(), "{:?}", report.preparation_error);
            assert_eq!(report.results.len(), 1);
            assert!(program_inputs.is_some());
            break report.results[0].clone();
        }
        assert!(
            Instant::now() < deadline
                && execution_deadline.is_none_or(|until| Instant::now() < until),
            "visual task failed to finish in phase {:?}",
            snapshot.phase
        );
        polls += 1;
        std::thread::sleep(std::time::Duration::from_millis(if polls % 2 == 0 {
            7
        } else {
            31
        }));
    };
    assert_eq!(visual.status, results[0].status);
    assert_eq!(visual.logical_duration_ns, results[0].logical_duration_ns);
    assert_eq!(visual.configuration, results[0].configuration);
    assert_eq!(visual.program_binary, results[0].program_binary);
    assert_eq!(visual.program_source, results[0].program_source);
    assert_ne!(visual.run, results[0].run);
    assert_eq!(visual.truth, results[0].truth);
    assert_eq!(visual.joint_trace, results[0].joint_trace);
    assert_eq!(visual.sensor_trace, results[0].sensor_trace);
    assert_eq!(
        serde_json::to_value(&visual.assertions).unwrap(),
        serde_json::to_value(&results[0].assertions).unwrap()
    );
    assert_eq!(
        serde_json::to_value(&visual.physical_inputs).unwrap(),
        serde_json::to_value(&results[0].physical_inputs).unwrap()
    );
    assert_eq!(visual.public_responses, results[0].public_responses);
    assert_eq!(visual.logs, results[0].logs);
    assert_eq!(visual.dropped_logs, results[0].dropped_logs);
    drop(task);
    crate::run::qualification_support::sync_editor(&mut free);
    let after = free.run.state.observation.as_ref().unwrap();
    assert_eq!(after.identity, before.identity);
    assert!(after.tick > before.tick);
    assert_eq!(free.run.state.mode, crate::run::Mode::Running);
    assert!(
        after.powered.host_faults.is_empty(),
        "test Host retirement must not reach the independent free worker"
    );
    for (path, source) in sources {
        assert_eq!(std::fs::read(path).unwrap(), source);
    }
    free.run.stop().unwrap();
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn powered_rover_scenario_uses_controller_ports_and_preserves_the_free_worker() {
    let folder = tempfile::tempdir().unwrap();
    let rover = crate::run::testing::copy_rover(folder.path());
    let cancel = AtomicBool::new(false);
    let scene = capture_free_play(&rover.join("scene.xml"), &cancel).unwrap();
    let source = std::fs::read(&scene.root.entry).unwrap();
    let mut free = crate::run::qualification_support::editor(scene.clone());
    free.run.action(PlaybackAction::Resume).unwrap();
    crate::run::qualification_support::sync_editor(&mut free);
    let before = free.run.state.observation.as_ref().unwrap().clone();
    let script = capture_test(&rover.join("scenario.xml"), &cancel);
    let Definition::Scenario(definition) = script.root.root().definition() else {
        panic!();
    };
    let prepared = build::compile(
        script.clone(),
        definition.program.as_ref().unwrap(),
        &AtomicBool::new(false),
        &mut Default::default(),
        &RunInterrupt::default(),
    )
    .unwrap();
    let mut results = Vec::new();
    for seed in [7, 11] {
        let mut session = Session::new(&prepared, seed).unwrap();
        while session.simulation.is_some() {
            session.advance(&AtomicBool::new(false));
        }
        assert_eq!(
            session.report.status,
            Status::Passed,
            "{}",
            session.report.detail
        );
        assert_eq!(
            session.report.public_requests.len(),
            session.report.public_responses.len()
        );
        assert!(
            session
                .report
                .public_responses
                .iter()
                .all(|r| r.result.is_ok())
        );
        assert!(session.report.unresolved_public_tickets.is_empty());
        for name in [
            "public State observes the commanded target",
            "Release clears the target",
            "powered robot moved forward",
        ] {
            assert!(
                session
                    .report
                    .assertions
                    .iter()
                    .any(|entry| { entry.assertion.name == name && entry.assertion.passed })
            );
        }
        results.push(session.report);
    }
    assert_eq!(results[0].truth, results[1].truth);
    assert_ne!(results[0].run, results[1].run);
    assert!(
        results[0].public_responses.iter().any(|response| {
            response.result == Ok(phoxal::scenario::ControllerValue::PortStaged)
        })
    );
    crate::run::qualification_support::sync_editor(&mut free);
    assert_eq!(
        free.run.state.observation.as_ref().unwrap().identity,
        before.identity
    );
    assert!(free.run.state.observation.as_ref().unwrap().tick > before.tick);
    assert_eq!(free.run.state.mode, crate::run::Mode::Running);
    assert_eq!(std::fs::read(&scene.root.entry).unwrap(), source);
    free.run.stop().unwrap();
}

#[test]
fn missing_optional_scenario_program_does_not_block_free_scene_capture() {
    let folder = fixture();
    std::fs::remove_file(folder.path().join("tests/settle/Cargo.toml")).unwrap();
    let path = folder.path().join("scenario.xml");
    let cancelled = AtomicBool::new(false);
    let scene = capture_free_play(&folder.path().join("scene.xml"), &cancelled)
        .expect("optional Scenario preparation cannot block free Play");
    let mut free = Simulation::new(scene, RunGeneration::INITIAL).unwrap();
    free.step().unwrap();
    let report = run_managed(&path, &[], &cancelled);
    assert!(!report.passed());
    assert!(report.preparation_error.is_none());
    assert_eq!(report.results.len(), 1);
    assert_eq!(report.results[0].status, Status::PreparationFailed);
    assert!(report.results[0].run.is_none());
    assert!(
        report.results[0]
            .detail
            .contains("Scenario manifest unavailable")
    );
    free.step().unwrap();
    assert_eq!(free.observation().tick, 2);
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn broken_scenario_rust_shows_the_real_error_and_recovers_without_replacing_free_play() {
    let folder = fixture();
    let path = folder.path().join("scenario.xml");
    let source = std::fs::read(&path).unwrap();
    let scene =
        capture_free_play(&folder.path().join("scene.xml"), &AtomicBool::new(false)).unwrap();
    let mut free = crate::run::qualification_support::editor(scene);
    free.run.action(PlaybackAction::Resume).unwrap();
    crate::run::qualification_support::sync_editor(&mut free);
    let before = free.run.state.observation.as_ref().unwrap().clone();
    let rust = folder.path().join("tests/settle/src/lib.rs");
    let original = std::fs::read(&rust).unwrap();
    let diagnostic = "intentional Scenario compiler error";
    std::fs::write(&rust, format!("compile_error!({diagnostic:?});\n")).unwrap();
    let failed = run_managed(&path, &[], &AtomicBool::new(false));
    let case = &failed.results[0];
    assert_eq!(case.status, Status::PreparationFailed);
    assert!(case.run.is_none());
    assert_eq!(case.logical_duration_ns, 0);
    assert!(case.detail.contains("src/lib.rs"), "{}", case.detail);
    assert!(case.detail.contains(diagnostic), "{}", case.detail);
    assert!(!case.detail.contains("compiler-artifact"));
    assert!(
        case.detail
            .chars()
            .take(2000)
            .collect::<String>()
            .contains("error")
    );
    std::fs::write(&rust, original).unwrap();
    let repaired = run_managed(&path, &[], &AtomicBool::new(false));
    assert!(repaired.passed(), "{}", repaired.results[0].detail);
    crate::run::qualification_support::sync_editor(&mut free);
    let after = free.run.state.observation.as_ref().unwrap();
    assert_eq!(after.identity, before.identity);
    assert!(after.tick > before.tick);
    assert_eq!(free.run.state.mode, crate::run::Mode::Running);
    assert_eq!(std::fs::read(path).unwrap(), source);
    free.run.stop().unwrap();
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn managed_scenario_observes_real_fall_and_retains_source_and_free_run() {
    let folder = fixture();
    let path = folder.path().join("scenario.xml");
    let source = std::fs::read(&path).unwrap();
    let cancelled = AtomicBool::new(false);
    let scene = capture_free_play(&folder.path().join("scene.xml"), &cancelled).unwrap();
    let mut free = Simulation::new(scene.clone(), RunGeneration::INITIAL).unwrap();
    for _ in 0..4 {
        free.step().unwrap();
    }
    let before = free.observation();
    let mut live = crate::run::qualification_support::editor(scene);
    live.run.action(PlaybackAction::Resume).unwrap();
    crate::run::qualification_support::sync_editor(&mut live);
    let live_before = live.run.state.clone();
    let report = run_managed(&path, &[7, 11], &cancelled);
    assert!(
        report.passed(),
        "{}",
        serde_json::to_string_pretty(&report).unwrap()
    );
    assert_eq!(report.results.len(), 2);
    for case in &report.results {
        assert_eq!(case.status, Status::Passed);
        assert_eq!(case.logical_duration_ns, 600_000_000);
        assert_eq!(case.assertions.len(), 3);
        assert_eq!(case.truth.len(), 1);
        assert!(case.truth[0].truth.contacts > 0);
        assert_ne!(case.run.as_deref(), Some(before.identity.run.as_str()));
    }
    assert_ne!(report.results[0].run, report.results[1].run);
    assert_eq!(report.results[0].truth, report.results[1].truth);
    let after = free.observation();
    assert_eq!(before.identity, after.identity);
    assert_eq!(before.tick, after.tick);
    assert_eq!(before.poses, after.poses);
    free.step().unwrap();
    assert_eq!(free.observation().tick, before.tick + 1);
    assert_eq!(std::fs::read(path).unwrap(), source);
    crate::run::qualification_support::sync_editor(&mut live);
    let live_after = live.run.state.clone();
    assert_eq!(live_after.mode, crate::run::Mode::Running);
    assert_eq!(
        live_before.observation.as_ref().unwrap().identity,
        live_after.observation.as_ref().unwrap().identity
    );
    assert!(
        live_after.observation.as_ref().unwrap().tick
            > live_before.observation.as_ref().unwrap().tick
    );
    live.run.stop().unwrap();
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn scenario_outcomes_follow_the_program_and_enforce_execution_limits() {
    let folder = fixture();
    let program = folder.path().join("tests/settle/src/lib.rs");
    std::fs::write(&program,r#"#![no_std]
use core::time::Duration;
use phoxal::{api::Error, scenario::{Body, ScenarioContext}};
#[phoxal::scenario]
async fn probe(ctx: ScenarioContext) -> Result<(), Error> {
    match ctx.at_boundary(|boundary| Ok(boundary.seed()))? {
        1 => ctx.check("deliberate failure", false, "must fail, never time out"),
        2 => core::future::pending().await,
        3 => ctx.wait_until(Duration::from_millis(12)).await,
        4 => ctx.unfinished("Write a meaningful test"),
        5 => loop { core::hint::black_box(ctx.now()?); },
        6 => Err(Error::Unavailable),
        8 => ctx.body(Body {
            scope: &["cube", "geometry"], definition: "uid://smsm5z7jnvgjhlm7nw2x32ny6u", object: "body",
        }).await.map(|_| ()),
        _ => ctx.check("explicit pass", true, "authored assertion"),
    }
}
"#).unwrap();
    let path = folder.path().join("scenario.xml");
    let source = std::fs::read_to_string(&path)
        .unwrap()
        .replace("timeout_ns=\"2000000000\"", "timeout_ns=\"20000000\"");
    std::fs::write(&path, &source).unwrap();

    let cancelled = AtomicBool::new(false);
    let scene = capture_test(&path, &cancelled);
    let Definition::Scenario(root) = scene.root.root().definition() else {
        panic!()
    };
    let prepared = build::compile(
        scene.clone(),
        root.program.as_ref().unwrap(),
        &cancelled,
        &mut Default::default(),
        &RunInterrupt::default(),
    )
    .unwrap();
    // Authored edits after capture cannot replace the test binary or retarget its handles.
    std::fs::write(&program, "this is no longer compilable Rust").unwrap();
    let cube = folder.path().join("system.xml");
    let document =
        crate::source::SourceDocument::parse(&std::fs::read_to_string(&cube).unwrap()).unwrap();
    let original_uid = document.header().uid.as_ref().unwrap().as_str();
    std::fs::write(
        &cube,
        document
            .source()
            .replace(original_uid, "uid://smsm5z7jnvgjhlm7nw2x32ny6u"),
    )
    .unwrap();
    for (seed, expected) in [
        (1, Status::Failed),
        (2, Status::TimedOut),
        (3, Status::Passed),
        (4, Status::Unfinished),
        (5, Status::Faulted),
        (6, Status::Faulted),
        (8, Status::Faulted),
        (9, Status::Passed),
    ] {
        let mut session = Session::new(&prepared, seed).unwrap();
        while session.simulation.is_some() {
            session.advance(&cancelled);
        }
        assert_eq!(
            session.report.status, expected,
            "seed {seed}: {}",
            session.report.detail
        );
        assert!(session.simulation.is_none());
        let duration = session.report.logical_duration_ns;
        session.advance(&cancelled);
        assert_eq!(
            session.report.logical_duration_ns, duration,
            "a terminal test cannot advance again"
        );
        if seed == 2 {
            assert_eq!(duration, 20_000_000);
        }
        if seed == 3 {
            assert_eq!(duration, 12_000_000);
            assert!(session.report.assertions.is_empty());
        }
        if seed == 5 {
            assert!(session.vm.retired());
        }
    }
    let mut pending = Session::new(&prepared, 9).unwrap();
    cancelled.store(true, Ordering::Release);
    pending.advance(&cancelled);
    assert_eq!(pending.report.status, Status::Cancelled);
    assert!(pending.report.assertions.is_empty());
    assert_eq!(pending.report.logical_duration_ns, 0);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);

    assert!(capture_free_play(&path, &AtomicBool::new(false)).is_err());
    // Restore the selected identity and change the participating physical source.
    std::fs::write(
        &cube,
        document
            .source()
            .replace("</system>", "<!-- later revision --></system>"),
    )
    .unwrap();
    let changed = capture_test(&path, &AtomicBool::new(false));
    assert_ne!(
        crate::bindings::scenario_revision(&changed.root).unwrap(),
        crate::bindings::scenario_revision(&prepared.scene.root).unwrap()
    );
    let stale = Prepared {
        scene: changed,
        ..prepared.clone()
    };
    assert!(
        Session::new(&stale, 9)
            .err()
            .unwrap()
            .contains("Scenario bindings are stale")
    );
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn finishing_with_a_pending_controller_command_is_unfinished() {
    use phoxal::scenario::ControllerAction;

    let folder = crate::run::typed_controller_qualification::typed_light_panel_fixture();
    let path = folder.path().join("scenario.xml");
    let authored = std::fs::read_to_string(&path).unwrap();
    let (metadata, _) = authored.split_once("  <connection").unwrap();
    std::fs::write(
        &path,
        format!("{metadata}  <connection id=\"set_panel\" from=\"scenario.panel.set\" to=\"strip.set\"/>\n</scenario>\n"),
    ).unwrap();
    std::fs::write(
        folder.path().join("tests/light_panel/src/lib.rs"),
        r#"#![no_std]
use phoxal::{api::Error, capabilities::light::{LightClient, SetLight}, scenario::ScenarioContext};
#[phoxal::ports]
pub struct Ports { pub panel: LightClient }
#[phoxal::scenario(ports = Ports)]
async fn probe(ctx: ScenarioContext) -> Result<(), Error> {
    ctx.at_boundary(|boundary| world::ports(boundary).panel.set.send(SetLight { on: true, effect_ms: 100 }))?;
    ctx.check("before public response", true, "must not pretend outstanding work completed")?;
    ctx.next_step().await
}
"#,
    )
    .unwrap();

    let report = run_managed(&path, &[10], &AtomicBool::new(false));
    let result = &report.results[0];
    assert_eq!(result.status, Status::Unfinished, "{}", result.detail);
    let [request] = result.public_requests.as_slice() else {
        panic!("expected one pending Controller command");
    };
    assert_eq!(request.call.occurrence, "strip");
    assert!(
        matches!(&request.call.action, ControllerAction::PortCommand { source, .. } if source == "panel.set")
    );
    assert!(result.public_responses.is_empty());
    assert_eq!(
        result.unresolved_public_tickets,
        [request.call.ticket].into()
    );
    assert!(result.detail.contains("outstanding"));
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn actual_driver_logs_remain_scoped_bounded_and_exportable_after_test_teardown() {
    let folder = tempfile::tempdir().unwrap();
    let rover = crate::run::testing::copy_rover(folder.path());
    let cancel = AtomicBool::new(false);
    let original = capture_free_play(&rover.join("scene.xml"), &cancel).unwrap();
    let drive = rover.join("robot/components/drive");
    let path = drive.join("driver/simulation/src/lib.rs");
    let source = std::fs::read_to_string(&path).unwrap();
    let signature = "fn tick(&mut self, context: &mut Context<'_>) -> Result<(), Error> {";
    assert!(source.contains(signature));
    std::fs::write(
        &path,
        source.replacen(
            signature,
            &format!(
                "{signature}\nextern crate alloc;\nuse phoxal::driver::Level;\nfor index in 0..32 {{context.log(if index % 2 == 0 {{Level::Info}} else {{Level::Debug}}, alloc::format!(\"diagnostic {{index}}\"))?;}}"
            ),
            1,
        ),
    )
    .unwrap();
    let scene = capture_test(&rover.join("scenario.xml"), &cancel);
    let Definition::Scenario(definition) = scene.root.root().definition() else {
        panic!()
    };
    let prepared = build::compile(
        scene.clone(),
        definition.program.as_ref().unwrap(),
        &cancel,
        &mut Default::default(),
        &RunInterrupt::default(),
    )
    .unwrap();
    let mut free = Simulation::new(original, RunGeneration::INITIAL).unwrap();
    let mut session = Session::new(&prepared, 7).unwrap();
    while session.simulation.is_some() {
        session.advance(&cancel);
    }
    assert_eq!(
        session.report.status,
        Status::Passed,
        "{}",
        session.report.detail
    );
    assert!(
        session
            .last
            .as_ref()
            .unwrap()
            .powered
            .host_faults
            .is_empty()
    );
    assert_eq!(session.report.logs.len(), 1024);
    let logs = &session.report.logs;
    let last = logs.back().unwrap().record;
    assert!(last > 1024);
    assert_eq!(session.report.dropped_logs, last - 1024);
    for (first, second) in logs.iter().zip(logs.iter().skip(1)) {
        assert_eq!(second.record, first.record + 1);
    }
    assert!(
        logs.iter()
            .zip(logs.iter().skip(1))
            .any(|(a, b)| a.sequence == b.sequence && a.record != b.record)
    );
    let drive_source = drive.join("component.xml").canonicalize().unwrap();
    assert!(logs.iter().all(|log| {
        (log.scope == ["rover", "left"] || log.scope == ["rover", "right"])
            && log.source == drive_source
            && log.definition == "uid://7hsfof7nezektglei5w2jlqdaa"
            && log.host_scope == ["rover", "electronics", "computing"]
            && log.host_capability == "computer"
    }));
    assert!(
        logs.iter()
            .any(|log| log.level == phoxal::driver::Level::Debug)
    );
    assert!(
        logs.iter()
            .any(|log| log.level == phoxal::driver::Level::Info)
    );
    free.step().unwrap();
    assert!(
        free.observation().powered.logs.is_empty(),
        "captured free state must not adopt test diagnostics or edited Rust"
    );
    assert_ne!(
        session.report.run.as_deref(),
        Some(free.identity.run.as_str())
    );

    // Cancellation must collect logs from the most recent Step, not only the next callback.
    let mut cancelled = Session::new(&prepared, 7).unwrap();
    while cancelled
        .simulation
        .as_ref()
        .unwrap()
        .observation()
        .powered
        .logs
        .is_empty()
    {
        cancelled.advance(&cancel);
        assert!(cancelled.report.logical_duration_ns < 100_000_000);
    }
    assert_eq!(
        cancelled.last_log_record, 0,
        "the final Step has not been collected by another callback"
    );
    cancelled.advance(&AtomicBool::new(true));
    assert_eq!(cancelled.report.status, Status::Cancelled);
    assert_eq!(cancelled.report.logs.len(), 64);
    assert_eq!(cancelled.report.logs.front().unwrap().record, 1);
    assert_eq!(cancelled.report.dropped_logs, 0);
    assert_ne!(session.report.run, cancelled.report.run);

    // Exercise a real Driver log ring gap: final collection must account for missed records once.
    let mut gap = Session::new(&prepared, 7).unwrap();
    for _ in 0..220 {
        gap.simulation.as_mut().unwrap().step().unwrap();
    }
    gap.advance(&AtomicBool::new(true));
    assert_eq!(gap.report.logs.len(), 256);
    assert!(gap.report.dropped_logs > 0);
    assert_eq!(
        gap.report.dropped_logs,
        gap.report.logs.back().unwrap().record - 256
    );
    let report = BatchReport {
        cancelled: true,
        results: vec![session.report, cancelled.report, gap.report],
        ..BatchReport::default()
    };
    let output = folder.path().join("logs.json");
    export(&report, &output).unwrap();
    let bytes = std::fs::read(output).unwrap();
    let imported: BatchReport = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(imported.schema, 1);
    let mut unsupported: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    unsupported["schema"] = serde_json::json!(2);
    assert!(serde_json::from_value::<BatchReport>(unsupported).is_err());
    assert_eq!(imported.results[0].logs, report.results[0].logs);
    assert_eq!(
        imported.results[0].dropped_logs,
        report.results[0].dropped_logs
    );
    assert_eq!(imported.results[1].status, Status::Cancelled);
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn environment_matrix_records_distinct_cases_and_position_spread() {
    let folder = fixture();
    let scenario = folder.path().join("scenario.xml");
    let before = std::fs::read(&scenario).unwrap();
    let parameters = [0.75, 1.25].map(|gravity_scale| CaseParameters {
        gravity_scale: Some(gravity_scale),
        ground_friction: Some(0.35),
    });
    let report = run_matrix(
        std::slice::from_ref(&scenario),
        &[7, 11],
        &parameters,
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(
        report.passed(),
        "{:?}",
        report
            .results
            .iter()
            .map(|result| &result.detail)
            .collect::<Vec<_>>()
    );
    assert_eq!(report.results.len(), 4);
    assert_eq!(report.results[0].parameters, parameters[0]);
    assert_eq!(report.results[2].parameters, parameters[1]);
    assert_eq!(
        report.results[0].program_binary,
        report.results[2].program_binary
    );
    assert_ne!(
        report.results[0].configuration,
        report.results[2].configuration
    );
    assert_eq!(std::fs::read(&scenario).unwrap(), before);
    let path = folder.path().join("sweep.json");
    export(&report, &path).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let groups = json["sweep_summary"].as_array().unwrap();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0]["passed"], 2);
    assert_eq!(groups[0]["final_positions"][0]["seed_samples"], 2);
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn rover_motor_impulses_respect_speed_work_and_power_during_the_scenario() {
    const EXAMPLE: &str = "examples/robotics/differential-drive";
    let folder = tempfile::tempdir().unwrap();
    crate::run::testing::copy_repository_paths(
        folder.path(),
        &[EXAMPLE, "library/behaviors/differential-drive"],
    );
    let scenario = folder.path().join(EXAMPLE).join("scenario.xml");
    let axle = Address {
        scope: ["rover", "left"]
            .map(|id| InstanceId::new(id).unwrap())
            .to_vec(),
        object: ObjectId::new("axle").unwrap(),
    };
    let cancel = AtomicBool::new(false);
    let report = execute(
        &[scenario],
        &[7],
        &[CaseParameters::default()],
        Execution {
            cancel: &cancel,
            progress: &|_| {},
        },
        |session, _| {
            let mut peak_speed = 0_f64;
            let mut powered_steps = 0;
            while let Some(simulation) = &session.simulation {
                let observation = simulation.observation();
                peak_speed = peak_speed.max(observation.joint_velocities[&axle].abs());
                if let Some(step) = observation.actuation.get(&axle)
                    && let Some([start, end]) = step.impulse_speeds
                {
                    powered_steps += 1;
                    let duration = step.duration_ns as f64 * 1e-9;
                    let impulse = step.applied_effort.abs() * duration;
                    let expected = if start * end < 0. {
                        impulse * (start * start + end * end) / (2. * (end - start).abs())
                    } else {
                        impulse * (start + end).abs() * 0.5
                    };
                    assert!(end.abs() <= start.abs().max(20.) + 1e-9, "{step:?}");
                    assert!((step.work_j - expected).abs() < 1e-10, "{step:?}");
                    assert!(
                        step.electrical_j <= (20. - 0.1) * duration + 1e-10,
                        "{step:?}"
                    );
                }
                session.advance(&cancel);
            }
            assert!(
                powered_steps > 500,
                "Expected the full powered test interval"
            );
            assert!(
                peak_speed < 6.5,
                "Transient wheel speed was {peak_speed} rad/s"
            );
        },
    );
    assert!(report.passed(), "{}", report.results[0].detail);
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn standalone_batches_reuse_programs_per_seed_and_keep_fresh_state() {
    let folder = fixture();
    let first = folder.path().join("scenario.xml");
    let second_package = folder.path().join("missing");
    std::fs::create_dir(&second_package).unwrap();
    let second = second_package.join("scenario.xml");
    let root = crate::resolution::read_source(&first).unwrap();
    let revised = root
        .reidentify(&DefinitionUid::from_bytes([192; 16]).unwrap())
        .unwrap();
    let text = revised
        .source()
        .replace(
            "path=\"environment.scene.xml\"",
            "path=\"../environment.scene.xml\"",
        )
        .replace("path=\"system.xml\"", "path=\"../system.xml\"");
    std::fs::write(&second, text).unwrap();
    let cancel = AtomicBool::new(false);
    let paths = [first, second];
    let mut ids = std::collections::BTreeSet::new();
    let report = execute(
        &paths,
        &[7, 11],
        &[CaseParameters::default()],
        Execution {
            cancel: &cancel,
            progress: &|_| {},
        },
        |session, _| {
            let initial = session.simulation.as_ref().unwrap().observation();
            assert_eq!(initial.time_ns, 0);
            assert!(ids.insert(initial.identity.run));
            while session.simulation.is_some() {
                session.advance(&cancel);
            }
        },
    );
    assert_eq!(report.results.len(), 4);
    assert_eq!(report.results[0].scenario, report.results[2].scenario);
    assert_eq!(
        report.results[0].scenario_source,
        paths[0].canonicalize().unwrap().display().to_string()
    );
    assert_eq!(
        report.results[2].scenario_source,
        paths[1].canonicalize().unwrap().display().to_string()
    );
    assert_eq!(report.results[0].status, Status::Passed);
    assert_eq!(report.results[1].status, Status::Passed);
    assert_eq!(
        report.results[0].program_binary,
        report.results[1].program_binary
    );
    assert_eq!(report.builds.scenarios.rustc_commands, 1);
    assert!(
        report.results[2..]
            .iter()
            .all(|result| result.status == Status::PreparationFailed)
    );

    let result = execute(
        &paths,
        &[7, 11],
        &[CaseParameters::default()],
        Execution {
            cancel: &cancel,
            progress: &|_| {},
        },
        |session, _| {
            session.advance(&cancel);
            cancel.store(true, Ordering::Release);
            session.advance(&cancel);
        },
    );
    assert!(result.cancelled);
    assert_eq!(result.results.len(), 1);
    assert_eq!(result.results[0].status, Status::Cancelled);
    assert_eq!(result.not_run.len(), 3);
    assert_eq!(
        result.not_run[2].scenario_source,
        paths[1].canonicalize().unwrap().display().to_string()
    );
}
#[test]
fn folder_discovery_includes_named_scenarios() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().canonicalize().unwrap();
    for name in ["scenario.xml", "hub.scenario.xml", "hub.scene.xml"] {
        std::fs::write(root.join(name), "").unwrap();
    }
    let hidden = root.join(".cache");
    std::fs::create_dir(&hidden).unwrap();
    std::fs::write(hidden.join("archived.scenario.xml"), "").unwrap();

    assert_eq!(
        super::discover(&root).unwrap(),
        [root.join("hub.scenario.xml"), root.join("scenario.xml")],
    );
}
