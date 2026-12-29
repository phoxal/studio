use super::*;
use crate::{
    documents::DocumentSession,
    source::Edit,
    ui_qualification::{click, context, frame},
};
use std::{sync::atomic::AtomicBool, time::Instant};

fn hold_build(
    editor: &mut Editor,
    selection: &Selection,
) -> (mpsc::SyncSender<()>, Arc<AtomicBool>) {
    let (release, held) = mpsc::sync_channel::<()>(1);
    let job = Job::spawn(move |_| {
        let _ = held.recv_timeout(Duration::from_secs(20));
        Err("held simulation build".into())
    });
    let token = job.cancelled.clone();
    let (_report, updates) = mpsc::sync_channel(PREPARATION_REPORT_CAPACITY);
    let state = &mut editor.software_check.build;
    state.reconcile_owner(Some(&selection.system.owner));
    state.pending = Some(Pending {
        selection: selection.clone(),
        job,
        updates: Mutex::new(updates),
        stage: Arc::new(Mutex::new(BuildStage::Application(
            standalone::BuildStage::BuildApplication,
        ))),
    });
    (release, token)
}

fn await_terminal(editor: &mut Editor) {
    let limit = Instant::now() + Duration::from_secs(120);
    while building(editor) {
        editor.poll();
        assert!(
            Instant::now() < limit,
            "manual build did not acknowledge completion"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn current(editor: &Editor) -> Selection {
    let (system, _) = BuildScope::current(editor).unwrap();
    Selection::current(editor, system)
}

#[test]
fn build_menu_reports_the_host_target_without_starting_a_build() {
    let folder = tempfile::tempdir().unwrap();
    let name = "examples/getting-started/button-indicator";
    crate::run::testing::copy_repository_paths(folder.path(), &[name]);
    let mut editor = Editor::testing(
        DocumentSession::open(folder.path().join(name).join("system.xml")).unwrap(),
    );
    let ctx = context();
    click(&ctx, &mut editor, "Devices");
    click(&ctx, &mut editor, "Diagnostics");
    click(&ctx, &mut editor, "Build");
    assert_eq!(current(&editor).target, SimulationTarget::Virtual);
    assert!(!building(&editor));
    let menu = frame(&ctx, &mut editor, vec![]);
    assert!(menu.contains_key("Build Output…"));
    assert!(!menu.contains_key("Trusted Local"));
}

#[test]
fn build_output_shows_a_short_preparation_error_without_expanding_details() {
    let folder = tempfile::tempdir().unwrap();
    let name = "examples/getting-started/button-indicator";
    crate::run::testing::copy_repository_paths(folder.path(), &[name]);
    let mut editor = Editor::testing(
        DocumentSession::open(folder.path().join(name).join("system.xml")).unwrap(),
    );
    let ctx = context();
    click(&ctx, &mut editor, "Devices");
    click(&ctx, &mut editor, "Diagnostics");
    let selection = current(&editor);
    let message = "The pinned Raspberry Pi OS Trixie ARM32 sysroot does not satisfy: libusb-1.0-0=1 (installed: 2:1.0.28-1).";
    let state = &mut editor.software_check.build;
    state.reconcile_owner(Some(&selection.system.owner));
    state.results.entry(selection).or_default().latest = Some(Completed::Failed(Failure {
        message: message.into(),
        compiler: Some(BuildFailure {
            host: crate::resources::Origin {
                scope: Vec::new(),
                capability: crate::model::identity::ObjectId::new("computer").unwrap(),
            },
            drivers: Vec::new(),
            diagnostics: Vec::new(),
            output: message.into(),
            truncated: false,
        }),
    }));
    open_output(&mut editor);
    let window = frame(&ctx, &mut editor, vec![]);
    assert!(window.contains_key(message));
    assert!(window.contains_key("Build details"));
    assert!(!window.contains_key("Review the compiler diagnostics and build again."));
}

#[test]
fn managed_build_remains_cancelable_after_its_host_selection_changes() {
    let folder = tempfile::tempdir().unwrap();
    let name = "examples/getting-started/button-indicator";
    crate::run::testing::copy_repository_paths(folder.path(), &[name]);
    let fixture = folder.path().join(name);
    let component = fixture.join("component/component.xml");
    let xml = std::fs::read_to_string(&component).unwrap().replace(
        r#"profile="phoxal.virtual.v1""#,
        r#"profile="phoxal.virtual.v1" os="linux" arch="armv7" environment="raspbian-trixie" rust_target="armv7-unknown-linux-gnueabihf""#,
    );
    std::fs::write(component, xml).unwrap();
    let mut editor = Editor::testing(DocumentSession::open(fixture.join("system.xml")).unwrap());
    let ctx = context();
    click(&ctx, &mut editor, "Devices");
    click(&ctx, &mut editor, "Diagnostics");
    assert_eq!(managed_target(&editor), Some(SimulationTarget::RaspberryPi));
    let selection = Selection {
        target: SimulationTarget::RaspberryPi,
        ..current(&editor)
    };
    let (release, token) = hold_build(&mut editor, &selection);

    click(&ctx, &mut editor, "Assemble");
    editor.apply(&[Edit::SetSystemHost(None)]).unwrap();
    click(&ctx, &mut editor, "Devices");
    editor.poll();
    assert_eq!(managed_target(&editor), None);
    assert!(building(&editor));
    let stage = editor
        .software_check
        .build
        .pending
        .as_ref()
        .unwrap()
        .stage
        .clone();
    *stage.lock().unwrap() = BuildStage::Environment(linux_setup::Stage::DownloadPi {
        received: 38_000_000,
        total: 655_000_000,
    });
    assert_eq!(
        status(&ctx, &mut editor, true).as_deref(),
        Some("Raspberry Pi 2B · Downloading Pi files…")
    );
    *stage.lock().unwrap() = BuildStage::Environment(linux_setup::Stage::PiToolchain);
    assert_eq!(
        status(&ctx, &mut editor, true).as_deref(),
        Some("Raspberry Pi 2B · Installing build tools…")
    );
    *stage.lock().unwrap() = BuildStage::Environment(linux_setup::Stage::DownloadPiRuntime {
        received: 200_000_000,
        total: 628_435_624,
    });
    assert_eq!(
        status(&ctx, &mut editor, true).as_deref(),
        Some("Raspberry Pi 2B · Downloading Pi runtime…")
    );
    *stage.lock().unwrap() = BuildStage::Environment(linux_setup::Stage::PiRuntime);
    assert_eq!(
        status(&ctx, &mut editor, true).as_deref(),
        Some("Raspberry Pi 2B · Preparing Pi runtime…")
    );
    *stage.lock().unwrap() = BuildStage::Application(standalone::BuildStage::BuildApplication);
    assert!(frame(&ctx, &mut editor, vec![]).contains_key("Building…"));
    assert_eq!(
        status(&ctx, &mut editor, true).as_deref(),
        Some("Raspberry Pi 2B · Building…")
    );
    click(&ctx, &mut editor, "Building…");
    let menu = frame(&ctx, &mut editor, vec![]);
    assert!(menu.contains_key("Raspberry Pi 2B"));
    let output_id = ctx.data(|data| {
        data.get_temp::<std::collections::BTreeMap<String, u64>>(egui::Id::new(
            "control-test-widget-ids",
        ))
        .and_then(|nodes| nodes.get("Build Output…").copied())
    });
    assert!(output_id.is_some());
    assert_eq!(
        ctx.memory(|memory| memory.focused().map(|id| id.accesskit_id().0)),
        output_id,
        "the first action in the active build menu should inspect it"
    );
    click(&ctx, &mut editor, "Build Output…");
    let output = frame(&ctx, &mut editor, vec![]);
    assert!(output.contains_key("Build in progress"));
    assert!(output.contains_key("Preparing dependencies and compiling…"));
    click(&ctx, &mut editor, "Cancel Build");
    editor.poll();
    assert!(token.load(Ordering::Acquire));
    assert!(building(&editor));
    assert_eq!(
        status(&ctx, &mut editor, true).as_deref(),
        Some("Raspberry Pi 2B · Canceling…")
    );
    release.send(()).unwrap();
    await_terminal(&mut editor);
    assert!(matches!(
        editor.software_check.build.attempt(&selection),
        AttemptStatus::Canceled
    ));
    assert_eq!(current(&editor).target, SimulationTarget::Virtual);
}

#[test]
fn manual_build_keeps_working_when_the_project_switches_to_scene() {
    let folder = crate::scenario::qualification::fixture();
    let session = DocumentSession::open(folder.path().join("system.xml")).unwrap();
    let mut editor = Editor::testing(session);
    let context = context();
    click(&context, &mut editor, "Devices");
    let selection = current(&editor);
    let (release, canceled) = hold_build(&mut editor, &selection);

    click(&context, &mut editor, "Show Project");
    let scene = "Cube drop world · scene.xml, Project Scene definition";
    let deadline = Instant::now() + Duration::from_secs(5);
    while !frame(&context, &mut editor, vec![]).contains_key(scene) {
        assert!(Instant::now() < deadline, "Scene picker did not load");
        std::thread::sleep(Duration::from_millis(5));
    }
    click(
        &context,
        &mut editor,
        "Open Cube drop world · scene.xml in a new tab",
    );
    click(&context, &mut editor, "Preview Scene");
    assert!(crate::workbench::activity::test_active(&editor));
    assert_eq!(
        editor.session.as_ref().unwrap().workspace_owner(),
        selection.system.owner
    );
    editor.poll();
    assert!(building(&editor), "the same Project's Build was dropped");
    assert!(!canceled.load(Ordering::Acquire));
    assert_eq!(status(&context, &mut editor, false), None);
    release.send(()).unwrap();
    await_terminal(&mut editor);
    assert_eq!(status(&context, &mut editor, false), None);
    click(&context, &mut editor, "Back in navigation");
    click(&context, &mut editor, "Back in navigation");
    assert_eq!(
        status(&context, &mut editor, true).as_deref(),
        Some("Virtual Host · Build failed")
    );
    let attempts = editor.software_check.build.result(&selection).unwrap();
    assert_eq!(attempts.failure().unwrap().message, "held simulation build");
}

#[test]
#[ignore = "requires the managed Linux builder"]
fn manual_build_stays_busy_during_cancel_and_keeps_previous_success_after_failure() {
    let folder = tempfile::tempdir().unwrap();
    let name = "examples/getting-started/button-indicator";
    crate::run::testing::copy_repository_paths(folder.path(), &[name]);
    let fixture = folder.path().join(name);
    let mut editor = Editor::testing(DocumentSession::open(fixture.join("system.xml")).unwrap());
    let context = context();
    let selection = current(&editor);
    editor
        .software_check
        .build
        .reconcile_owner(Some(&selection.system.owner));
    assert_eq!(status(&context, &mut editor, false), None);
    assert_eq!(
        status(&context, &mut editor, true).as_deref(),
        Some("Virtual Host · Not built")
    );

    start(&mut editor, selection.clone(), None);
    await_terminal(&mut editor);
    let attempts = editor.software_check.build.result(&selection).unwrap();
    assert!(
        attempts.failure().is_none(),
        "{}",
        attempts.failure().unwrap().message
    );
    let capture = attempts.last_success.as_ref().unwrap().capture.clone();
    assert!(
        capture
            .artifact
            .captured_executable()
            .unwrap()
            .starts_with(b"\x7fELF")
    );

    let (release, canceled) = hold_build(&mut editor, &selection);
    let other_target = Selection {
        target: SimulationTarget::Jetson,
        ..selection.clone()
    };
    cancel(&mut editor, &other_target);
    assert!(!canceled.load(Ordering::Acquire));
    cancel(&mut editor, &selection);
    editor.poll();
    assert!(building(&editor));
    assert!(canceled.load(Ordering::Acquire));
    assert_eq!(
        status(&context, &mut editor, false).as_deref(),
        Some("Virtual Host · Canceling…")
    );
    release.send(()).unwrap();
    await_terminal(&mut editor);
    assert_eq!(
        status(&context, &mut editor, false).as_deref(),
        Some("Virtual Host · Canceled")
    );
    assert!(Arc::ptr_eq(
        &retained(&editor, &selection.system.system)[0].1,
        &capture
    ));

    let behavior = fixture.join("behaviors/indicator/src/lib.rs");
    std::fs::write(
        behavior,
        "compile_error!(\"Build attempt qualification\");\n",
    )
    .unwrap();
    start(&mut editor, selection.clone(), None);
    await_terminal(&mut editor);
    assert_eq!(
        status(&context, &mut editor, false).as_deref(),
        Some("Virtual Host · Build failed")
    );
    let failure = editor
        .software_check
        .build
        .result(&selection)
        .unwrap()
        .failure()
        .unwrap();
    assert!(
        failure.message.contains("Build attempt qualification"),
        "{}",
        failure.message
    );
    assert!(Arc::ptr_eq(
        &retained(&editor, &selection.system.system)[0].1,
        &capture
    ));
}

#[test]
fn manual_build_cancels_on_leaving_the_project_and_cannot_publish_to_another_owner() {
    let first = crate::scenario::qualification::fixture();
    let second = crate::scenario::qualification::fixture();
    let mut editor =
        Editor::testing(DocumentSession::open(first.path().join("system.xml")).unwrap());
    let first_selection = current(&editor);
    let (release, canceled) = hold_build(&mut editor, &first_selection);

    editor
        .open_document(second.path().join("system.xml"), false)
        .unwrap();
    editor.poll();
    assert!(building(&editor));
    assert!(canceled.load(Ordering::Acquire));
    let second_selection = current(&editor);
    assert!(first_selection.system.owner != second_selection.system.owner);
    release.send(()).unwrap();
    await_terminal(&mut editor);
    let state = &editor.software_check.build;
    assert!(matches!(
        state.attempt(&second_selection),
        AttemptStatus::Idle
    ));
    assert!(state.results.is_empty());
}
