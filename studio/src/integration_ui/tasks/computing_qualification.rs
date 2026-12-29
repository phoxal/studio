use super::qualification::{click, frame};
use super::*;
#[cfg(test)]
use crate::run::PlaybackAction;

fn fixture() -> (tempfile::TempDir, Editor) {
    let dir = tempfile::tempdir().unwrap();
    let uid = |n| phoxal::model::identity::DefinitionUid::from_bytes([n; 16]).unwrap();
    std::fs::create_dir(dir.path().join("driver")).unwrap();
    std::fs::write(dir.path().join("driver/Cargo.toml"), "[package]\nname=\"capacity-proof\"\nversion=\"0.0.0\"\nedition=\"2024\"\n[lib]\npath=\"lib.rs\"\n").unwrap();
    std::fs::write(dir.path().join("driver/lib.rs"), "").unwrap();
    std::fs::write(dir.path().join("drive.xml"),format!(r#"<component schema="1" uid="{}" name="Drive"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/><driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="10485760" fuel_per_callback="2000000"/></component>"#,uid(225))).unwrap();
    std::fs::write(dir.path().join("computing.xml"),format!(r#"<component schema="1" uid="{}" name="Electronics"><solid id="board" geometry="box" size="0.1 0.1 0.1"/><primary body="board"/><battery id="cell" body="board" capacity_j="100" initial_j="100" max_w="100" voltage="12"/><computing id="computer" body="board" profile="phoxal.virtual.v1"/><computing id="spare" body="board" profile="phoxal.virtual.v1"/></component>"#,uid(226))).unwrap();
    let path = dir.path().join("system.xml");
    std::fs::write(&path,format!(r#"<system schema="1" uid="{}" name="Rover"><include id="electronics" label="Electronics" ownership="owned" path="computing.xml"/><include id="left" label="Left drive" ownership="owned" path="drive.xml" position="0.2 0 0"/><include id="right" label="Right drive" ownership="owned" path="drive.xml" position="-0.2 0 0"/><attachment id="left_mount" a="electronics.solid:board" b="left.solid:body" frame_a="0.2 0 0"/><attachment id="right_mount" a="electronics.solid:board" b="right.solid:body" frame_a="-0.2 0 0"/><host component="electronics" computing="computer"/></system>"#,uid(227))).unwrap();
    let editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
    assert!(
        editor.resolved.as_ref().unwrap().diagnostics.is_empty(),
        "{:?}",
        editor.resolved.as_ref().unwrap().diagnostics
    );
    (dir, editor)
}
fn ctx() -> egui::Context {
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.style_mut_of(ctx.theme(), |s| s.animation_time = 0.);
    ctx
}
fn open_capacity(editor: &mut Editor) {
    let issue = Plan::resolve(editor.resolved.as_ref().unwrap(), step(editor))
        .issues
        .into_iter()
        .find(|i| matches!(i.kind, IssueKind::ComputingCapacity(_)))
        .unwrap();
    open_issue(editor, &issue);
}
#[test]
fn computing_capacity_opens_actual_reservations_and_consumers_instead_of_only_a_profile() {
    let (_dir, mut editor) = fixture();
    open_capacity(&mut editor);
    let ctx = ctx();
    frame(&ctx, &mut editor, vec![]);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(
        labels
            .iter()
            .any(|(s, _)| s == "4352 KiB over the memory limit."),
        "{labels:?}"
    );
    assert!(
        !labels
            .iter()
            .any(|(s, _)| s == "20736 / 16384 KiB reserved")
    );
    assert!(labels.iter().any(|(s, _)| s == "Assigned Drivers · 2"));
    assert!(labels.iter().any(|(s, _)| s == "Review System Host…"));
    assert!(!labels.iter().any(|(s, _)| s == "Connection…"));
    assert!(!labels.iter().any(|(s, _)| s == "Apply"));
    assert!(!has_draft(&editor));
}
#[test]
fn driver_limit_review_opens_the_actual_shared_definition_with_limits_revealed() {
    let (_dir, mut editor) = fixture();
    open_capacity(&mut editor);
    let ctx = ctx();
    frame(&ctx, &mut editor, vec![]);
    let mut labels = frame(&ctx, &mut editor, vec![]);
    for _ in 0..6 {
        if labels.iter().any(|(s, _)| s == "Driver limits…") {
            break;
        }
        frame(
            &ctx,
            &mut editor,
            vec![
                egui::Event::PointerMoved(egui::pos2(1040., 340.)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    phase: egui::TouchPhase::Move,
                    delta: egui::vec2(0., -100.),
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        labels = frame(&ctx, &mut editor, vec![]);
    }
    click(&ctx, &mut editor, &labels, "Driver limits…");
    assert!(matches!(
        editor.integration.form.as_ref().unwrap().task,
        Task::Driver
    ));
    assert_eq!(editor.occurrence, vec![InstanceId::new("left").unwrap()]);
    assert!(
        editor
            .integration
            .form
            .as_ref()
            .unwrap()
            .focus_driver_limits
    );
    let mut labels = vec![];
    for _ in 0..6 {
        labels = frame(&ctx, &mut editor, vec![]);
        if labels.iter().any(|(s, _)| s == "Memory budget") {
            break;
        }
    }
    assert!(
        labels.iter().any(|(s, _)| s == "Memory budget"),
        "{labels:?}"
    );
    assert_eq!(
        editor
            .resolved
            .as_ref()
            .unwrap()
            .occurrences
            .iter()
            .filter(|o| o.source == *editor.active.as_ref().unwrap())
            .count(),
        2
    );
    assert!(!editor.dirty());
    assert!(!has_draft(&editor));
}
#[test]
fn replacing_the_system_host_moves_all_driver_reservations_in_one_source_edit() {
    let (dir, mut editor) = fixture();
    let root = editor.document().unwrap().source().to_owned();
    let children = ["drive.xml", "computing.xml"].map(|name| {
        let path = dir.path().join(name);
        let original = std::fs::read(&path).unwrap();
        (path, original)
    });
    let allocations = |editor: &Editor, expected: &str| {
        let plan = Plan::resolve(editor.resolved.as_ref().unwrap(), step(editor));
        let left = &plan.execution[&[InstanceId::new("left").unwrap()][..]];
        let right = &plan.execution[&[InstanceId::new("right").unwrap()][..]];
        assert_eq!(left.capability.as_str(), expected);
        assert_eq!(left, right);
    };
    allocations(&editor, "computer");
    assert!(
        editor
            .document()
            .unwrap()
            .definition()
            .integration()
            .unwrap()
            .assignments
            .is_empty()
    );
    editor
        .apply(&[Edit::SetSystemHost(Some(SystemHost {
            component: RelativeOccurrencePath::parse("electronics").unwrap(),
            computing: ObjectId::new("spare").unwrap(),
        }))])
        .unwrap();
    allocations(&editor, "spare");
    assert!(editor.session.as_mut().unwrap().undo().unwrap());
    editor.refresh().unwrap();
    allocations(&editor, "computer");
    assert_eq!(editor.document().unwrap().source(), root);
    for (path, original) in children {
        assert_eq!(std::fs::read(path).unwrap(), original);
    }
}

#[test]
fn computing_review_does_not_turn_overflow_into_available_memory() {
    let (dir, mut editor) = fixture();
    let source = dir.path().join("drive.xml").canonicalize().unwrap();
    let mut driver = editor.session.as_ref().unwrap().files()[&source]
        .document
        .definition()
        .integration()
        .unwrap()
        .driver
        .clone()
        .unwrap();
    driver.memory_bytes = u64::MAX;
    editor
        .session
        .as_mut()
        .unwrap()
        .apply(&source, &[Edit::SetDriver(Some(driver))])
        .unwrap();
    editor.refresh().unwrap();
    open_capacity(&mut editor);
    let ctx = ctx();
    frame(&ctx, &mut editor, vec![]);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(
        labels
            .iter()
            .any(|(s, _)| s == "Reserved memory exceeds the representable allocation budget.")
    );
    assert!(!labels.iter().any(|(s, _)| s.contains("KiB free")));
}

#[test]
fn linked_computing_capacity_review_retains_allocation_context_and_the_paused_run() {
    use std::time::{Duration, Instant};
    let (dir, editor) = fixture();
    let system = dir.path().join("system.xml");
    let drive = dir.path().join("drive.xml");
    let original_system = std::fs::read_to_string(&system).unwrap();
    let original_drive = std::fs::read_to_string(&drive).unwrap();
    let passive_drive = editor.session.as_ref().unwrap().files()[&drive.canonicalize().unwrap()]
        .document
        .apply(&Edit::SetDriver(None))
        .unwrap();
    let passive_system = editor
        .document()
        .unwrap()
        .apply(&Edit::SetSystemHost(None))
        .unwrap();
    std::fs::write(&drive, passive_drive.source()).unwrap();
    std::fs::write(&system, passive_system.source()).unwrap();
    drop(editor);
    let scene = dir.path().join("scene.xml");
    let uid = phoxal::model::identity::DefinitionUid::from_bytes([228; 16]).unwrap();
    std::fs::write(&scene,format!(r#"<scene schema="1" uid="{uid}" name="Retained Scene"><environment ground="false" gravity="0 0 0"/><include id="robot" label="Robot" ownership="external" path="system.xml"/></scene>"#)).unwrap();
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(&scene).unwrap());
    editor
        .run
        .prepare(scene.clone(), crate::powered::HostMode::LinuxVm);
    let deadline = Instant::now() + Duration::from_secs(10);
    while editor.run.state.observation.is_none() {
        editor.run.poll();
        assert!(Instant::now() < deadline, "{:?}", editor.run.error);
        std::thread::sleep(Duration::from_millis(2));
    }
    editor.run.action(PlaybackAction::Pause).unwrap();
    while editor.run.state.mode != crate::run::Mode::Paused {
        editor.run.poll();
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    let capture = editor.run.state.prepared.clone().unwrap();
    let observation = editor.run.state.observation.as_ref().unwrap();
    let time = observation.time_ns;
    let identity = observation.identity.clone();
    let view = editor.view.clone();
    // Deliberate external source edits add Drivers and a System Host after passive capture.
    std::fs::write(&drive, original_drive).unwrap();
    std::fs::write(&system, &original_system).unwrap();
    editor.session.as_mut().unwrap().refresh();
    editor.refresh().unwrap();
    open_capacity(&mut editor);
    assert_eq!(
        editor.session.as_ref().unwrap().entry,
        scene.canonicalize().unwrap()
    );
    assert!(!editor.editable());
    assert!(editor.pending.is_none());
    let ctx = ctx();
    frame(&ctx, &mut editor, vec![]);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(
        labels
            .iter()
            .any(|(s, _)| s == "4352 KiB over the memory limit.")
    );
    click(&ctx, &mut editor, &labels, "Review System Host…");
    assert_eq!(
        editor.session.as_ref().unwrap().entry,
        scene.canonicalize().unwrap()
    );
    assert_eq!(
        editor.active.as_ref(),
        Some(&system.canonicalize().unwrap())
    );
    assert!(editor.integration.form.is_none());
    assert!(!editor.editable());
    editor
        .execute(crate::app::Intent::OpenSource(system.clone()))
        .unwrap();
    assert!(editor.editable());
    assert_eq!(
        editor.session.as_ref().unwrap().entry,
        system.canonicalize().unwrap()
    );
    assert!(!editor.dirty());
    assert_eq!(std::fs::read_to_string(&system).unwrap(), original_system);
    editor.execute(crate::app::Intent::ReturnToScene).unwrap();
    editor.run.poll();
    assert!(std::sync::Arc::ptr_eq(
        &capture,
        editor.run.state.prepared.as_ref().unwrap()
    ));
    assert_eq!(editor.run.state.mode, crate::run::Mode::Paused);
    let observation = editor.run.state.observation.as_ref().unwrap();
    assert_eq!(observation.time_ns, time);
    assert_eq!(observation.identity, identity);
    assert!(editor.view == view);
}
