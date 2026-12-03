use super::*;
use crate::documents::DocumentSession;

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn driver_starters_author_without_a_host_and_run_in_a_generated_scenario_system() {
    use crate::app::Intent;
    use crate::ui_qualification::{click, context, frame};
    use phoxal::model::identity::{DefinitionUid, RunGeneration};

    for (starter, has_heartbeat) in [("Blank Driver", false), ("Heartbeat example", true)] {
        let folder = tempfile::tempdir().unwrap();
        let component_dir = folder.path().join("starter");
        std::fs::create_dir(&component_dir).unwrap();
        let mut session = DocumentSession::create(
            &component_dir,
            Kind::Component,
            DefinitionUid::from_bytes([212; 16]).unwrap(),
            "Starter cube",
        )
        .unwrap();
        let mut solid = crate::construction::new_solid(Geometry::Box([0.1; 3]));
        solid.id = ObjectId::new("body").unwrap();
        session
            .apply(
                &session.entry.clone(),
                &[
                    Edit::AddSolid(solid),
                    Edit::SetPrimary(Primary::Body(ObjectId::new("body").unwrap())),
                ],
            )
            .unwrap();
        session.save().unwrap();
        let mut editor = Editor::testing(session);
        open_driver_task(&mut editor);
        let ctx = context();
        frame(&ctx, &mut editor, vec![]);
        click(&ctx, &mut editor, starter);
        click(&ctx, &mut editor, "Create Driver");
        let source = std::fs::read_to_string(component_dir.join("component.xml")).unwrap();
        assert!(source.contains("<driver "));
        assert!(!source.contains("<computing ") && !source.contains("<assign "));
        let driver = component_dir.join("driver");
        let simulation = driver.join("simulation/src/lib.rs");
        let authored_simulation = std::fs::read_to_string(&simulation).unwrap();
        assert!(authored_simulation.contains("impl Driver for Simulation"));
        assert!(!authored_simulation.contains("#[phoxal::driver]"));
        assert!(driver.join("src/lib.rs").is_file());
        assert!(driver.join("hardware/src/lib.rs").is_file());
        assert!(cancel(&mut editor));
        let session = editor.session.as_mut().unwrap();
        assert!(session.undo().unwrap());
        assert!(
            session
                .root()
                .definition()
                .integration()
                .unwrap()
                .driver
                .is_none()
        );
        assert_eq!(
            std::fs::read_to_string(&simulation).unwrap(),
            authored_simulation
        );
        assert!(session.redo().unwrap());
        editor.refresh().unwrap();
        let document = editor.document().unwrap();
        let board = features::virtual_board(&document, None);
        let capability = board.id.clone();
        let battery = features::default_battery(&document, None);
        editor
            .apply(&[Edit::SetComputing(board), Edit::SetBattery(battery)])
            .unwrap();
        editor.save().unwrap();

        editor.begin_create(Kind::Scenario);
        editor
            .execute(Intent::New {
                project: false,
                kind: Kind::Scenario,
                directory: folder.path().join("scenario"),
                name: "Starter test".into(),
                create_folder: true,
                git_metadata: false,
                edit_now: true,
            })
            .unwrap();
        let scenario = editor.active.as_ref().unwrap();
        let prepared =
            crate::run::Prepared::capture(scenario, &std::sync::atomic::AtomicBool::new(false))
                .unwrap();
        let subject = [phoxal::model::identity::InstanceId::new("subject").unwrap()];
        let system = scenario.with_file_name("system.xml");
        assert_eq!(
            prepared.root.definitions[&system].document.kind(),
            Kind::System
        );
        assert!(prepared.root.definitions[&system].editable);
        let host = prepared.root.system_host(&subject).unwrap();
        assert_eq!(host.to_string(), format!("subject/component/{capability}"));
        assert_eq!(
            prepared.root.world.as_ref().unwrap().environment.step_ns,
            Environment::DEFAULT_SCENE_STEP_NS
        );
        assert_eq!(prepared.powered.hosts.len(), 1);
        assert_eq!(
            prepared.powered.hosts.values().next().unwrap().slots.len(),
            1
        );
        let mut run = crate::run::Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
        let steps = if has_heartbeat { 510 } else { 10 };
        for _ in 0..steps {
            run.step().unwrap();
        }
        let observation = run.observation();
        assert!(observation.powered.host_faults.is_empty());
        if has_heartbeat {
            assert_eq!(observation.powered.logs.len(), 1);
            let log = &observation.powered.logs[0];
            assert_eq!(
                (log.time_ns, log.message.as_str()),
                (1_000_000_000, "Heartbeat")
            );
            assert_eq!(observation.powered.events.len(), 1);
        } else {
            assert!(observation.powered.logs.is_empty());
        }
    }
}

fn frame(
    ctx: &egui::Context,
    editor: &mut Editor,
    size: egui::Vec2,
    events: Vec<egui::Event>,
) -> Vec<(String, egui::Rect)> {
    let output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            // A test frame advances logical UI time independently of filesystem/build load.
            time: Some(ctx.input(|i| i.time) + 1. / 60.),
            events,
            ..Default::default()
        },
        |ui| show(ui.ctx(), editor),
    );
    fn collect(shape: &egui::Shape, text: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::Shape::Text(t) => text.push((
                t.galley.job.text.clone(),
                egui::Rect::from_min_size(t.pos, t.galley.size()),
            )),
            egui::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect(shape, text);
                }
            }
            _ => {}
        }
    }
    let mut text = Vec::new();
    for shape in &output.shapes {
        let mut labels = Vec::new();
        collect(&shape.shape, &mut labels);
        // Egui retains shapes outside a scroll clip. They are not clickable UI evidence.
        text.extend(
            labels
                .into_iter()
                .filter(|(_, rect)| shape.clip_rect.contains(rect.center())),
        );
    }
    output.drop_without_applying_deltas();
    text
}
fn click(ctx: &egui::Context, editor: &mut Editor, at: egui::Pos2) {
    frame(
        ctx,
        editor,
        ctx.viewport_rect().size(),
        vec![
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
}
fn location(text: &[(String, egui::Rect)], label: &str) -> egui::Pos2 {
    text.iter()
        .find(|(s, _)| s == label)
        .unwrap_or_else(|| panic!("Missing {label}: {text:?}"))
        .1
        .center()
}
fn setup() -> (tempfile::TempDir, Editor) {
    setup_definition(Kind::Component)
}

fn setup_definition(kind: Kind) -> (tempfile::TempDir, Editor) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join(kind.entry());
    let root = kind.name();
    std::fs::write(&path, format!(r#"<{root} schema="1" uid="{}" name="Feature tasks"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/><battery id="cell" body="body" capacity_j="72000" initial_j="36000" max_w="5" voltage="12"/></{root}>"#,phoxal::model::identity::DefinitionUid::from_bytes([219;16]).unwrap())).unwrap();
    let editor = Editor::testing(DocumentSession::open(&path).unwrap());
    (folder, editor)
}

#[test]
fn driver_removal_keeps_cargo_files_and_is_one_undoable_owner_operation() {
    let (folder, _) = setup();
    let path = folder.path().join("component.xml");
    let source=std::fs::read_to_string(&path).unwrap().replace("</component>",r#"<driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="65536" fuel_per_callback="100000"/></component>"#);
    std::fs::write(&path, &source).unwrap();
    std::fs::create_dir(folder.path().join("driver")).unwrap();
    let code = folder.path().join("driver/Cargo.toml");
    std::fs::write(&code, "retained user Cargo source").unwrap();
    let mut editor = Editor::testing(DocumentSession::open(&path).unwrap());
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    let size = egui::vec2(1280., 720.);
    open_current(&mut editor, None, true);
    frame(&ctx, &mut editor, size, vec![]);
    let text = frame(&ctx, &mut editor, size, vec![]);
    click(&ctx, &mut editor, location(&text, "Delete Driver…"));
    for _ in 0..4 {
        frame(&ctx, &mut editor, size, vec![]);
    }
    let text = frame(&ctx, &mut editor, size, vec![]);
    click(&ctx, &mut editor, location(&text, "Delete Driver"));
    assert!(
        editor
            .document()
            .unwrap()
            .definition()
            .integration()
            .unwrap()
            .driver
            .is_none()
    );
    assert!(!has_draft(&editor));
    assert_eq!(
        std::fs::read_to_string(&code).unwrap(),
        "retained user Cargo source"
    );
    assert!(editor.session.as_mut().unwrap().undo().unwrap());
    editor.refresh().unwrap();
    assert_eq!(editor.document().unwrap().source(), source);
}

#[test]
#[ignore = "requires the managed Linux builder"]
fn blank_and_heartbeat_starters_compile_from_the_authored_workspace_and_retain_output() {
    use std::time::{Duration, Instant};
    for starter in [templates::Starter::Blank, templates::Starter::Heartbeat] {
        let (folder, mut editor) = setup_definition(Kind::Component);
        open_driver_task(&mut editor);
        let mut form = editor.integration.form.take().unwrap();
        form.driver_view.starter = starter;
        driver_task::scaffold(&mut editor, &mut form).unwrap();
        let Definition::Assembly(component) = form.document.definition() else {
            panic!("Expected a Component with the new Driver workspace");
        };
        assert!(component.computing.is_empty());
        assert!(component.integration.assignments.is_empty());
        assert!(component.integration.requirements.is_empty());
        let driver = folder.path().join("driver");
        let api = std::fs::read_to_string(driver.join("src/lib.rs")).unwrap();
        let code = std::fs::read_to_string(driver.join("simulation/src/lib.rs")).unwrap();
        assert_eq!(form.driver.manifest, DRIVER_MANIFEST);
        let project = crate::powered::build::program_project(
            &form.source,
            Some(&driver.join("Cargo.toml")),
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        let crate::powered::build::ProgramProject::DriverWorkspace(manifest) = project else {
            panic!("Open Code must use the original Cargo workspace");
        };
        assert_eq!(manifest, driver.join("Cargo.toml").canonicalize().unwrap());
        if starter == templates::Starter::Blank {
            assert!(!code.contains("//") && !code.contains("Heartbeat"));
            assert_eq!(api, "#![no_std]\n");
        } else {
            assert!(api.contains("pub struct Heartbeat"));
            assert!(code.contains("use driver_api::{Heartbeat, HeartbeatSettings};"));
        }
        crate::driver_check::start(&mut editor).unwrap();
        let deadline = Instant::now() + Duration::from_secs(120);
        while crate::driver_check::checking(&editor) {
            crate::driver_check::poll(&mut editor);
            assert!(Instant::now() < deadline, "starter check timed out");
            std::thread::sleep(Duration::from_millis(20));
        }
        let report = crate::driver_check::report(&editor).unwrap();
        assert!(report.passed, "{}", report.output);
        assert!(!report.stale);
        assert!(report.output.contains("Finished"));
        assert!(!driver.join("Cargo.lock").exists());
        assert!(!driver.join("target").exists());
        assert!(!editor.dirty());
        assert_eq!(editor.run.state.mode, crate::run::Mode::Stopped);
    }
}

#[test]
fn creating_a_workspace_preserves_retained_driver_files_and_the_definition() {
    let (folder, mut editor) = setup_definition(Kind::Component);
    let original = std::fs::read(folder.path().join("component.xml")).unwrap();
    let existing = folder.path().join("driver/simulation/src");
    std::fs::create_dir_all(&existing).unwrap();
    let file = existing.join("lib.rs");
    std::fs::write(&file, "retained simulation code").unwrap();
    open_driver_task(&mut editor);
    let mut form = editor.integration.form.take().unwrap();
    let error = driver_task::scaffold(&mut editor, &mut form).unwrap_err();
    assert!(error.contains("Existing Cargo code is retained"));
    assert_eq!(
        std::fs::read(folder.path().join("component.xml")).unwrap(),
        original
    );
    assert_eq!(
        std::fs::read_to_string(file).unwrap(),
        "retained simulation code"
    );
    assert!(!folder.path().join(DRIVER_MANIFEST).exists());
    assert!(
        editor
            .document()
            .unwrap()
            .definition()
            .integration()
            .unwrap()
            .driver
            .is_none()
    );
    assert!(!editor.session.as_ref().unwrap().has_pending_save());
}

#[test]
fn advanced_charging_storage_interfaces_use_owner_history() {
    let (folder, _) = setup();
    let child = folder.path().join("part.xml");
    std::fs::rename(folder.path().join("component.xml"), &child).unwrap();
    let child_source = std::fs::read_to_string(&child)
        .unwrap()
        .replace(
            r#"<battery id="cell""#,
            r#"<battery id="cell" label="Drive battery""#,
        )
        .replace(
            "</component>",
            r#"<provider id="storage" kind="charging_storage" target="cell.storage"/></component>"#,
        );
    std::fs::write(&child, &child_source).unwrap();
    let owner = folder.path().join("system.xml");
    std::fs::write(
        &owner,
        format!(
            r#"<system schema="1" uid="{}" name="Interface owner"><include id="part" label="Battery module" ownership="owned" path="part.xml"/></system>"#,
            phoxal::model::identity::DefinitionUid::from_bytes([221; 16]).unwrap()
        ),
    )
    .unwrap();
    let mut editor = Editor::testing(DocumentSession::open(&owner).unwrap());
    let original = editor.document().unwrap().source().to_owned();
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.style_mut_of(ctx.theme(), |s| s.animation_time = 0.);
    let size = egui::vec2(1280., 720.);
    open_current(&mut editor, None, false);
    frame(&ctx, &mut editor, size, vec![]);
    let text = frame(&ctx, &mut editor, size, vec![]);
    click(&ctx, &mut editor, location(&text, "Advanced"));
    // The disclosure and scrolling window must finish their layout before clicking its child.
    for _ in 0..3 {
        frame(&ctx, &mut editor, size, vec![]);
    }
    let mut text = frame(&ctx, &mut editor, size, vec![]);
    for _ in 0..8 {
        if text.iter().any(|(label, _)| label == "Public interfaces…") {
            break;
        }
        frame(
            &ctx,
            &mut editor,
            size,
            vec![
                egui::Event::PointerMoved(egui::pos2(1100., 400.)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    phase: egui::TouchPhase::Move,
                    delta: egui::vec2(0., -80.),
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        for _ in 0..4 {
            text = frame(&ctx, &mut editor, size, vec![]);
        }
    }
    click(&ctx, &mut editor, location(&text, "Public interfaces…"));
    frame(&ctx, &mut editor, size, vec![]);
    let text = frame(&ctx, &mut editor, size, vec![]);
    assert!(
        !text
            .iter()
            .any(|(s, _)| s == "Create Driver" || s == "Assignments")
    );
    click(&ctx, &mut editor, location(&text, "Expose resource"));
    let text = frame(&ctx, &mut editor, size, vec![]);
    click(
        &ctx,
        &mut editor,
        location(&text, "Battery module / Drive battery · Charging storage"),
    );
    let document = editor.document().unwrap();
    let integration = document.definition().integration().unwrap();
    assert!(integration.driver.is_none());
    let [provider] = integration.providers.as_slice() else {
        panic!("expected one charging-storage provider on the System");
    };
    assert_eq!(provider.kind, ResourceKind::ChargingStorage);
    assert_eq!(
        provider.target,
        ResourceTarget::Child {
            child: RelativeOccurrencePath::parse("part").unwrap(),
            member: ObjectId::new("storage").unwrap(),
        }
    );
    assert_eq!(
        editor.session.as_ref().unwrap().files()[&child.canonicalize().unwrap()]
            .document
            .source(),
        child_source.as_str()
    );
    assert!(editor.session.as_mut().unwrap().undo().unwrap());
    editor.refresh().unwrap();
    assert_eq!(editor.document().unwrap().source(), original);
}

#[test]
fn linked_driver_task_explains_ownership_and_opens_the_exact_root_before_creation() {
    let (folder, _) = setup();
    let owner = folder.path().join("owner.xml");
    std::fs::write(&owner, format!(r#"<system schema="1" uid="{}" name="Owner"><include id="part" ownership="external" path="component.xml"/></system>"#,phoxal::model::identity::DefinitionUid::from_bytes([220;16]).unwrap())).unwrap();
    let mut editor = Editor::testing(DocumentSession::open(&owner).unwrap());
    editor
        .enter(&phoxal::model::identity::InstanceId::new("part").unwrap())
        .unwrap();
    assert!(!editor.editable());
    let source = editor.document().unwrap().source().to_owned();
    open_current(&mut editor, None, true);
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    let size = egui::vec2(1280., 720.);
    frame(&ctx, &mut editor, size, vec![]);
    let text = frame(&ctx, &mut editor, size, vec![]);
    assert!(
        text.iter()
            .any(|(s, _)| s == "Linked definition · read only")
    );
    click(&ctx, &mut editor, location(&text, "Create Driver"));
    assert!(!folder.path().join("driver").exists());
    assert!(!has_draft(&editor));
    assert_eq!(editor.document().unwrap().source(), source);
    let text = frame(&ctx, &mut editor, size, vec![]);
    click(
        &ctx,
        &mut editor,
        location(&text, "Open owning definition…"),
    );
    assert!(editor.editable());
    assert!(editor.occurrence.is_empty());
    assert_eq!(
        editor.active,
        Some(folder.path().join("component.xml").canonicalize().unwrap())
    );
    assert!(matches!(
        editor.integration.form.as_ref().unwrap().task,
        Task::Driver
    ));
    assert!(
        !folder.path().join("driver").exists(),
        "Opening the source must not create a Driver implicitly"
    );
}

#[test]
fn capability_task_retains_draft_across_resize_blocks_other_editors_and_commits_one_undo() {
    let (_folder, mut editor) = setup();
    let original = editor.document().unwrap().source().to_owned();
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.style_mut_of(ctx.theme(), |s| s.animation_time = 0.);
    open_feature(&mut editor, ObjectId::new("cell").unwrap());
    frame(&ctx, &mut editor, egui::vec2(1280., 720.), vec![]);
    let text = frame(&ctx, &mut editor, egui::vec2(1280., 720.), vec![]);
    assert!(text.iter().all(|(s, _)| !s.contains("Assignments")
        && !s.contains("Published child")
        && !s.contains("Cargo")));
    let at = location(&text, "10.00");
    click(&ctx, &mut editor, at);
    frame(
        &ctx,
        &mut editor,
        egui::vec2(1280., 720.),
        vec![
            egui::Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            },
            egui::Event::Text("7".into()),
            egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert!(has_draft(&editor));
    assert_eq!(editor.document().unwrap().source(), original);
    let solid = match editor.document().unwrap().definition() {
        Definition::Assembly(c) => c.solids[0].clone(),
        _ => panic!(),
    };
    crate::construction::open_solid(&mut editor, solid);
    assert!(
        has_draft(&editor),
        "another editor cannot discard this draft"
    );
    assert!(!crate::construction::has_draft(&editor));
    let selected = editor.selected().cloned();
    let scope = editor.integration.form.as_ref().unwrap().integer_scope;
    for open in [open_interfaces, open_driver_task, delete_prompt] {
        open(&mut editor);
        let form = editor.integration.form.as_ref().unwrap();
        assert!(matches!(&form.task, Task::Feature(id) if id.as_str() == "cell"));
        assert_eq!(form.integer_scope, scope);
        assert!(!form.driver_view.confirm_delete);
        assert_eq!(editor.selected(), selected.as_ref());
        assert!(has_draft(&editor));
        assert!(editor.error.as_ref().unwrap().contains("Apply or cancel"));
    }
    editor.error = None;
    let text = frame(&ctx, &mut editor, egui::vec2(1100., 720.), vec![]);
    assert!(
        text.iter().any(|(s, _)| s == "7.00"),
        "resizing must retain numeric drafts: {text:?}"
    );
    let text = frame(&ctx, &mut editor, egui::vec2(1280., 720.), vec![]);
    let at = location(&text, "Apply");
    assert!(
        at.y < 720. && at.x < 1280.,
        "the task footer must remain reachable"
    );
    click(&ctx, &mut editor, at);
    assert!(editor.integration.form.is_none());
    let Definition::Assembly(c) = editor.document().unwrap().definition().clone() else {
        panic!()
    };
    assert_eq!(c.batteries[0].initial_j, 25_200.);
    assert!(editor.session.as_mut().unwrap().undo().unwrap());
    editor.refresh().unwrap();
    assert_eq!(editor.document().unwrap().source(), original);
    open_feature(&mut editor, ObjectId::new("cell").unwrap());
    assert!(cancel(&mut editor));
    assert_eq!(editor.document().unwrap().source(), original);
}

#[test]
fn native_driver_actions_remain_visible_at_minimum_size_and_settings_are_visible_on_open() {
    let (_folder, mut editor) = setup();
    editor
        .apply(&[Edit::SetDriver(Some(Driver {
            manifest: "driver/Cargo.toml".into(),
            tick_ns: 10_000_000,
            memory_bytes: 65536,
            fuel_per_callback: 2_000_000,
            configuration: None,
            hardware_requirements: Vec::new(),
        }))])
        .unwrap();
    let original = editor.document().unwrap().digest();
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.style_mut_of(ctx.theme(), |s| s.animation_time = 0.);
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new("native-tool-window"), true);
        d.insert_temp(egui::Id::new("native-modal-id"), "driver-editor".to_owned());
    });
    open_current(&mut editor, None, true);
    let size = egui::vec2(560., 420.);
    let mut text = Vec::new();
    for _ in 0..6 {
        text = frame(&ctx, &mut editor, size, vec![]);
    }
    for label in ["Save", "Delete Driver…"] {
        let at = location(&text, label);
        assert!(at.y < size.y && at.x < size.x, "{label}: {at:?}");
    }
    // At its content-fitted height every expanded execution control is visible.
    let mut text = Vec::new();
    for _ in 0..4 {
        text = frame(&ctx, &mut editor, egui::vec2(620., 740.), vec![]);
    }
    for label in [
        "Callback period",
        "Memory budget",
        "Callback fuel",
        if crate::driver_check::needs_setup() {
            "Set up and check"
        } else {
            "Check now"
        },
        "Delete Driver…",
        "Save",
    ] {
        let at = location(&text, label);
        assert!(at.y < 740. && at.x < 620., "{label}: {at:?}");
    }
    crate::workbench::cancel_native_dialog(&mut editor, "driver-editor");
    assert!(!has_draft(&editor));
    assert_eq!(editor.document().unwrap().digest(), original);
}

#[test]
fn invalid_driver_limit_survives_check_tabs_blocks_save_and_cancel_discards_it() {
    let (folder, mut editor) = setup();
    editor
        .apply(&[Edit::SetDriver(Some(Driver {
            manifest: "driver/Cargo.toml".into(),
            tick_ns: 10_000_000,
            memory_bytes: 65536,
            fuel_per_callback: 2_000_000,
            configuration: None,
            hardware_requirements: Vec::new(),
        }))])
        .unwrap();
    let original = editor.document().unwrap().digest();
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.style_mut_of(ctx.theme(), |s| s.animation_time = 0.);
    let size = egui::vec2(620., 760.);
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new("native-tool-window"), true);
        d.insert_temp(egui::Id::new("native-modal-id"), "driver-editor".to_owned());
    });
    open_driver_task(&mut editor);
    frame(&ctx, &mut editor, size, vec![]);
    let text = frame(&ctx, &mut editor, size, vec![]);
    click(&ctx, &mut editor, location(&text, "2000000"));
    frame(
        &ctx,
        &mut editor,
        size,
        vec![
            egui::Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            },
            egui::Event::Text("0".into()),
        ],
    );
    let text = frame(&ctx, &mut editor, size, vec![]);
    assert!(
        text.iter()
            .any(|(s, _)| s == "Enter a whole number within the declared range")
    );
    assert!(
        has_draft(&editor),
        "invalid integer text is an unresolved editor draft"
    );
    assert!(
        has_draft(&editor),
        "check navigation cannot discard invalid settings"
    );
    // Check tabs never commit or discard configuration drafts.
    click(&ctx, &mut editor, location(&text, "Compiler output"));
    let text = frame(&ctx, &mut editor, size, vec![]);
    click(&ctx, &mut editor, location(&text, "Save"));
    assert!(!folder.path().join("driver").exists());
    assert_eq!(editor.document().unwrap().digest(), original);
    let text = frame(&ctx, &mut editor, size, vec![]);
    click(&ctx, &mut editor, location(&text, "Cancel"));
    assert!(editor.integration.form.is_none());
    frame(&ctx, &mut editor, size, vec![]);
    open_driver_task(&mut editor);
    frame(&ctx, &mut editor, size, vec![]);
    let text = frame(&ctx, &mut editor, size, vec![]);
    assert!(text.iter().any(|(s, _)| s == "2000000"));
    assert!(
        !text
            .iter()
            .any(|(s, _)| s == "Enter a whole number within the declared range")
    );
    assert!(!has_draft(&editor));
    assert_eq!(editor.document().unwrap().digest(), original);
}

#[test]
fn driver_save_authors_limits_in_the_fixed_package_once_and_cancel_preserves_source() {
    let (folder, mut editor) = setup();
    std::fs::create_dir(folder.path().join(DRIVER_DIRECTORY)).unwrap();
    std::fs::write(
        folder.path().join(DRIVER_MANIFEST),
        "[package]\nname = \"fixture\"\nversion = \"0.0.0\"\n",
    )
    .unwrap();
    editor
        .apply(&[Edit::SetDriver(Some(Driver {
            manifest: DRIVER_MANIFEST.into(),
            tick_ns: 10_000_000,
            memory_bytes: 65536,
            fuel_per_callback: 2_000_000,
            configuration: None,
            hardware_requirements: Vec::new(),
        }))])
        .unwrap();
    editor.save().unwrap();
    let source = editor.document().unwrap().source().to_owned();
    open_driver_task(&mut editor);
    let form = editor.integration.form.as_mut().unwrap();
    form.driver.tick_ns = 12_345_678;
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new("native-tool-window"), true);
        d.insert_temp(egui::Id::new("native-modal-id"), "driver-editor".to_owned());
    });
    let size = egui::vec2(620., 600.);
    frame(&ctx, &mut editor, size, vec![]);
    let text = frame(&ctx, &mut editor, size, vec![]);
    assert!(
        !text
            .iter()
            .any(|(label, _)| label.contains("Behavior configuration")
                || label == "Code folder"
                || label == "Browse…")
    );
    click(&ctx, &mut editor, location(&text, "Save"));
    assert!(editor.integration.form.is_none());
    assert!(!editor.dirty());
    let doc = editor.document().unwrap();
    let driver = doc
        .definition()
        .integration()
        .unwrap()
        .driver
        .as_ref()
        .unwrap();
    assert_eq!(driver.manifest, DRIVER_MANIFEST);
    assert_eq!(driver.tick_ns, 12_345_678);
    assert_eq!(
        std::fs::read_to_string(folder.path().join("component.xml")).unwrap(),
        doc.source()
    );
    assert!(editor.session.as_mut().unwrap().undo().unwrap());
    editor.refresh().unwrap();
    assert_eq!(editor.document().unwrap().source(), source);
    editor.save().unwrap();
    open_driver_task(&mut editor);
    editor.integration.form.as_mut().unwrap().driver.tick_ns += 1;
    let text = frame(&ctx, &mut editor, size, vec![]);
    click(&ctx, &mut editor, location(&text, "Cancel"));
    assert!(editor.integration.form.is_none());
    assert_eq!(
        std::fs::read_to_string(folder.path().join("component.xml")).unwrap(),
        source
    );
}

#[test]
fn undeclared_driver_fields_are_drafts_and_clean_task_switching_closes_previous_editor() {
    let (_folder, mut editor) = setup();
    let original = editor.document().unwrap().source().to_owned();
    open_current(&mut editor, None, true);
    assert!(!has_draft(&editor));
    editor.integration.form.as_mut().unwrap().driver.tick_ns += 1;
    assert!(
        has_draft(&editor),
        "there is no source Driver declaration to compare yet"
    );
    open_feature(&mut editor, ObjectId::new("cell").unwrap());
    assert!(matches!(
        editor.integration.form.as_ref().unwrap().task,
        Task::Driver
    ));
    open_driver_task(&mut editor);
    assert!(editor.integration.form.as_ref().unwrap().focus_cargo);
    open_interfaces(&mut editor);
    assert!(matches!(
        editor.integration.form.as_ref().unwrap().task,
        Task::Driver
    ));
    delete_prompt(&mut editor);
    assert!(
        !editor
            .integration
            .form
            .as_ref()
            .unwrap()
            .driver_view
            .confirm_delete
    );
    assert_eq!(editor.document().unwrap().source(), original);
    cancel(&mut editor);
    editor.error = None;
    let solid = match editor.document().unwrap().definition() {
        Definition::Assembly(c) => c.solids[0].clone(),
        _ => panic!(),
    };
    crate::construction::open_solid(&mut editor, solid.clone());
    open_feature(&mut editor, ObjectId::new("cell").unwrap());
    assert!(
        !crate::construction::cancel(&mut editor),
        "the clean Solid editor must have closed"
    );
    crate::construction::open_solid(&mut editor, solid);
    assert!(
        editor.integration.form.is_none(),
        "the clean capability editor must close"
    );
    assert!(crate::construction::cancel(&mut editor));
    assert_eq!(editor.document().unwrap().source(), original);
}
