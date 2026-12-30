use super::*;
#[cfg(test)]
use crate::run::PlaybackAction;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

fn fixture() -> (tempfile::TempDir, Editor, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let uid = |n| phoxal::model::identity::DefinitionUid::from_bytes([n; 16]).unwrap();
    let component = dir.path().join("component.xml");
    std::fs::write(&component, format!(r#"<component schema="1" uid="{}" name="Build proof">
<solid id="body" geometry="box" size="0.1 0.1 0.1"/>
<primary body="body"/>
<battery id="cell" body="body" capacity_j="100" initial_j="100" max_w="10" voltage="12"/>
<computing id="cpu" body="body" profile="phoxal.virtual.v1"/>
<driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="65536" fuel_per_callback="100000"/>
</component>"#, uid(229))).unwrap();
    std::fs::write(
        dir.path().join("system.xml"),
        format!(
            r#"<system schema="1" uid="{}" name="Build proof System">
<include id="controller" ownership="owned" path="component.xml"/>
<primary child="controller"/>
<host component="controller" computing="cpu"/>
</system>"#,
            uid(231)
        ),
    )
    .unwrap();
    let scene = dir.path().join("scene.xml");
    std::fs::write(&scene,format!(r#"<scene schema="1" uid="{}" name="Build review"><environment ground="false" gravity="0 0 0"/><include id="robot" label="Robot" ownership="owned" path="system.xml"/></scene>"#,uid(230))).unwrap();
    let driver = dir.path().join("driver");
    std::fs::create_dir_all(driver.join("src")).unwrap();

    let sdk = crate::bindings::sdk_directory().unwrap();
    std::fs::write(driver.join("Cargo.toml"),format!("[package]\nname=\"phoxal-build-recovery-proof\"\nversion=\"0.0.0\"\nedition=\"2024\"\n[dependencies]\nphoxal={{path={sdk:?},default-features=false}}")).unwrap();

    let code = driver.join("src/lib.rs");
    std::fs::write(
        &code,
        "#![no_std]\ncompile_error!(\"checkpoint deliberate build failure\");\n",
    )
    .unwrap();
    let editor = Editor::testing(crate::documents::DocumentSession::open(scene).unwrap());
    (dir, editor, code)
}
fn finish(editor: &mut Editor) {
    let deadline = Instant::now() + Duration::from_secs(180);
    while editor.run.preparing {
        editor.poll();
        assert!(Instant::now() < deadline, "{:?}", editor.run.error);
        std::thread::sleep(Duration::from_millis(2));
    }
    editor.poll();
}
fn frame(
    ctx: &egui::Context,
    editor: &mut Editor,
    events: Vec<egui::Event>,
) -> Vec<(String, egui::Rect)> {
    let output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1024., 640.),
            )),
            events,
            ..Default::default()
        },
        |ui| {
            source_lifecycle(ui, editor);
            show(ui.ctx(), editor);
        },
    );
    let result = output
        .shapes
        .iter()
        .filter_map(|shape| {
            if let egui::Shape::Text(t) = &shape.shape {
                let rect = egui::Rect::from_min_size(t.pos, t.galley.size());
                shape
                    .clip_rect
                    .contains(rect.center())
                    .then(|| (t.galley.job.text.clone(), rect))
            } else {
                None
            }
        })
        .collect();
    output.drop_without_applying_deltas();
    result
}
#[test]
fn starting_a_run_preserves_an_open_placement_editor_and_unsaved_source() {
    let (_directory, mut editor, _) = fixture();
    let source = editor.active.clone().unwrap();
    let original = std::fs::read(&source).unwrap();
    editor
        .apply(&[crate::source::Edit::RenameRoot("Unsaved setup".into())])
        .unwrap();
    editor.select(phoxal::model::identity::ObjectId::new("robot").unwrap());
    crate::workbench::spatial::open_exact(&mut editor);
    assert!(crate::workbench::spatial::has_draft(&editor));

    assert_eq!(
        start(&mut editor, crate::powered::HostMode::LinuxVm).unwrap_err(),
        FINISH_EDIT
    );
    assert!(crate::workbench::spatial::has_draft(&editor));
    assert!(!editor.run.preparing);
    assert_eq!(editor.document().unwrap().header().name, "Unsaved setup");
    assert_eq!(std::fs::read(source).unwrap(), original);
}

#[test]
fn registry_resolution_failure_offers_retry_without_suggesting_source_edits() {
    let (_directory, mut editor, code) = fixture();
    let source = editor.active.clone().unwrap();
    editor.run.preparation_source = Some(source.clone());
    editor.run.build_result_open = true;
    editor.run.build_failure = Some(std::sync::Arc::new(crate::powered::BuildFailure {
        host: crate::resources::Origin {
            scope: Vec::new(),
            capability: phoxal::model::identity::ObjectId::new("cpu").unwrap(),
        },
        drivers: vec![crate::powered::build::BuildDriver {
            name: "Build proof".into(),
            source,
            manifest: code.parent().unwrap().parent().unwrap().join("Cargo.toml"),
        }],
        diagnostics: Vec::new(),
        output:
            "Cannot acquire locked dependencies in Linux: Could not resolve host: index.crates.io"
                .into(),
        truncated: false,
    }));
    let ctx = crate::ui_qualification::context();
    frame(&ctx, &mut editor, vec![]);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(
        labels
            .iter()
            .any(|(label, _)| label == "Cargo registry unavailable")
    );
    assert!(labels.iter().any(|(label, _)| label == "Retry build"));
    assert!(
        labels
            .iter()
            .any(|(label, _)| label
                == "Choose Installed programs in Run options to retry this build.")
    );
    click(&ctx, &mut editor, &labels, "Retry build");
    assert!(!editor.run.preparing);
    assert_eq!(editor.run.purpose, crate::run::Purpose::Manual);
    assert!(!labels.iter().any(
        |(label, _)| label == "Open Code…" || label.contains("Fix the reported source errors")
    ));
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn a_real_compiler_failure_has_a_focused_result_and_explicit_retry() {
    use tracing_subscriber::prelude::*;
    let log = crate::diagnostics::application_log();
    let _capture =
        tracing::subscriber::set_default(tracing_subscriber::registry().with(log.layer()));
    let (_dir, mut editor, code) = fixture();
    editor.run.prepare(
        editor.session.as_ref().unwrap().entry.clone(),
        crate::powered::HostMode::LinuxVm,
    );
    finish(&mut editor);
    assert!(
        editor
            .run
            .error
            .as_ref()
            .unwrap()
            .contains("checkpoint deliberate build failure"),
        "{:?}",
        editor.run.error
    );
    assert_eq!(editor.run.state.mode, Mode::Stopped);
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.style_mut_of(ctx.theme(), |s| s.animation_time = 0.);
    frame(&ctx, &mut editor, vec![]);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.iter().any(|(s, _)| s == "Retry build"), "{labels:?}");
    assert!(labels.iter().any(|(s, _)| s == "Open Code…"), "{labels:?}");
    let button = |name| labels.iter().find(|(label, _)| label == name).unwrap().1;
    assert!(button("Open Code…").left() > button("Retry build").left());
    assert!(
        labels
            .iter()
            .any(|(label, _)| label == "Driver · Build proof")
    );
    click(&ctx, &mut editor, &labels, "Show in Console");
    assert!(!editor.run.build_result_open);
    let workbench = crate::ui_qualification::context();
    crate::ui_qualification::frame(&workbench, &mut editor, vec![]);
    let logs = crate::ui_qualification::frame(&workbench, &mut editor, vec![]);
    assert!(logs.contains_key("Close Console"), "{logs:?}");
    assert!(
        log.messages()
            .iter()
            .any(|entry| entry.message.contains("Run build failed"))
    );
    assert!(logs.contains_key("Filter messages"), "{logs:?}");
    let labels = frame(&ctx, &mut editor, vec![]);
    click(&ctx, &mut editor, &labels, "Run build failed…");
    assert!(editor.run.build_result_open);
    editor.run.state.error = Some("Current Run diagnostic after an earlier build failure".into());
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.iter().any(|(s, _)| s == "Run build failed…"));
    assert!(
        labels.iter().any(|(s, _)| s == "Run issue"),
        "the current readout error must remain visible beside the prior compiler failure"
    );
    editor.run.state.error = None;
    let failure = editor.run.build_failure.clone().unwrap();
    assert_eq!(failure.host.to_string(), "robot/controller/cpu");
    assert_eq!(
        failure.diagnostics[0].message,
        "checkpoint deliberate build failure"
    );
    assert_eq!(
        failure.diagnostics[0]
            .file
            .as_ref()
            .unwrap()
            .canonicalize()
            .unwrap(),
        code.canonicalize().unwrap()
    );
    assert_eq!(failure.diagnostics[0].line, 2);
    assert_eq!(
        failure
            .diagnostics
            .iter()
            .find_map(crate::powered::CompilerDiagnostic::editable_source)
            .unwrap()
            .manifest,
        code.parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("Cargo.toml")
            .canonicalize()
            .unwrap()
    );
    assert!(failure.output.contains("compile_error!"));
    let scene = editor.session.as_ref().unwrap().entry.clone();
    let original = std::fs::read(&scene).unwrap();
    let key = crate::documents::DraftKey {
        object: None,
        field: "name".into(),
    };
    editor
        .session
        .as_mut()
        .unwrap()
        .set_draft(&scene, key.clone(), "Unfinished title".into())
        .unwrap();
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(
        labels
            .iter()
            .any(|(s, _)| s == "Apply or cancel the editor draft before retrying.")
    );
    click(&ctx, &mut editor, &labels, "Retry build");
    assert!(
        !editor.run.preparing,
        "An unresolved source draft must block Retry"
    );
    assert_eq!(
        editor.session.as_ref().unwrap().files()[&scene].drafts[&key],
        "Unfinished title"
    );
    assert_eq!(std::fs::read(&scene).unwrap(), original);
    editor
        .session
        .as_mut()
        .unwrap()
        .clear_draft(&scene, &key)
        .unwrap();
    let labels = frame(&ctx, &mut editor, vec![]);
    click(&ctx, &mut editor, &labels, "Retry build");
    assert!(editor.run.preparing);
    assert!(
        std::sync::Arc::ptr_eq(editor.run.build_failure.as_ref().unwrap(), &failure),
        "Retry does not dismiss the last failed attempt before actual success"
    );
    finish(&mut editor);
    assert!(editor.run.build_failure.is_some());
    // A configured command-line editor repairs the original file at the compiler span.
    // The test editor records the exact path and position that Studio passed to it.
    let package = code
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .canonicalize()
        .unwrap();
    let command = package.join("editor.sh");
    std::fs::write(
        &command,
        r#"set -eu
printf '%s|%s|%s' "$1" "$PHOXAL_SOURCE_LINE" "$PHOXAL_SOURCE_COLUMN" > opened
test "$1" = "$PWD/src/lib.rs"
test "$PHOXAL_SOURCE_LINE" = 2
cp corrected "$1"
"#,
    )
    .unwrap();
    std::fs::write(package.join("corrected"), valid_code()).unwrap();
    editor.preferences.code_editor = Some(crate::code_editor::Configuration::Custom {
        executable: "/bin/sh".into(),
        arguments: "editor.sh".into(),
    });
    let labels = frame(&ctx, &mut editor, vec![]);
    click(&ctx, &mut editor, &labels, "src/lib.rs:2:1");
    assert!(crate::code_editor::launching(&editor));
    let deadline = Instant::now() + Duration::from_secs(10);
    while crate::code_editor::launching(&editor) {
        crate::code_editor::poll(&mut editor);
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!crate::code_editor::busy(&editor));
    assert_eq!(
        std::fs::read_to_string(package.join("opened")).unwrap(),
        format!("{}|2|1", code.canonicalize().unwrap().display())
    );
    assert_eq!(std::fs::read_to_string(&code).unwrap(), valid_code());
    let labels = frame(&ctx, &mut editor, vec![]);
    click(&ctx, &mut editor, &labels, "Retry build");
    finish(&mut editor);
    let deadline = Instant::now() + Duration::from_secs(10);
    while editor.run.state.mode != Mode::Running {
        editor.poll();
        assert!(Instant::now() < deadline, "{:?}", editor.run.error);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(editor.run.build_failure.is_none());
    assert!(!editor.run.build_result_open);
    assert!(editor.run.error.is_none());
    let hosts = &editor.run.state.prepared.as_ref().unwrap().powered.hosts;
    assert_eq!(hosts.len(), 1);
    assert!(hosts.contains_key(&failure.host));
    build_result::open(&mut editor);
    frame(&ctx, &mut editor, vec![]);
    let labels = frame(&ctx, &mut editor, vec![]);
    let position = |name| labels.iter().find(|(label, _)| label == name).unwrap().1;
    assert!(position("Build review").top() < position("Build profile").top());
    assert!(position("Executable size").bottom() < position("Close").top());
    assert!(position("Close").bottom() < 640.);
}
fn click(ctx: &egui::Context, editor: &mut Editor, labels: &[(String, egui::Rect)], label: &str) {
    let pos = labels
        .iter()
        .find(|(s, _)| s == label)
        .unwrap_or_else(|| panic!("Missing {label}: {labels:?}"))
        .1
        .center();
    frame(
        ctx,
        editor,
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
}
fn valid_code() -> &'static str {
    r#"#![no_std]
use phoxal::{api::Error, driver::{Driver,Context}};
#[derive(Default)]pub struct Proof;
#[phoxal::api]impl Proof{}
#[phoxal::driver]
impl Driver for Proof {fn tick(&mut self,_:&mut Context<'_>)->Result<(),Error>{Ok(())}}
"#
}
#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn a_failed_build_and_code_navigation_preserve_the_real_paused_run_until_successful_retry() {
    let (_dir, mut editor, code) = fixture();
    std::fs::write(&code, valid_code()).unwrap();
    let scene = editor.session.as_ref().unwrap().entry.clone();
    editor
        .run
        .prepare(scene.clone(), crate::powered::HostMode::LinuxVm);
    finish(&mut editor);
    let deadline = Instant::now() + Duration::from_secs(10);
    while editor.run.state.observation.is_none() {
        editor.poll();
        assert!(Instant::now() < deadline, "{:?}", editor.run.error);
        std::thread::sleep(Duration::from_millis(2));
    }
    editor.run.action(PlaybackAction::Pause).unwrap();
    while editor.run.state.mode != Mode::Paused {
        editor.poll();
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    let capture = editor.run.state.prepared.clone().unwrap();
    let observation = editor.run.state.observation.as_ref().unwrap();
    let identity = observation.identity.clone();
    let time = observation.time_ns;
    std::fs::write(
        &code,
        format!(
            "{}\ncompile_error!(\"paused replacement failed\");\n",
            valid_code()
        ),
    )
    .unwrap();
    editor
        .run
        .prepare(scene.clone(), crate::powered::HostMode::LinuxVm);
    finish(&mut editor);
    assert_eq!(editor.run.state.mode, Mode::Paused);
    assert!(std::sync::Arc::ptr_eq(
        &capture,
        editor.run.state.prepared.as_ref().unwrap()
    ));
    assert_eq!(
        editor.run.state.observation.as_ref().unwrap().identity,
        identity
    );
    assert_eq!(editor.run.state.observation.as_ref().unwrap().time_ns, time);
    let failure = editor.run.build_failure.clone().unwrap();
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.style_mut_of(ctx.theme(), |s| s.animation_time = 0.);
    frame(&ctx, &mut editor, vec![]);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(
        labels
            .iter()
            .any(|(label, _)| label == "Previous Run is still paused")
    );
    let source = failure.drivers[0].source.clone();
    let component = capture
        .root
        .occurrences
        .iter()
        .find(|o| o.source == source)
        .unwrap();
    crate::workbench::activity::open_captured_occurrence_in_design(
        &mut editor,
        &capture.root.entry,
        component,
    )
    .unwrap();
    // An explicit Driver check is advisory even while this definition has a captured Run.
    crate::driver_check::start(&mut editor).unwrap();
    let check_deadline = Instant::now() + Duration::from_secs(120);
    while crate::driver_check::checking(&editor) {
        editor.poll();
        assert!(Instant::now() < check_deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(
        crate::driver_check::error(&editor)
            .unwrap()
            .contains("paused replacement failed")
    );
    assert_eq!(editor.run.state.mode, Mode::Paused);
    assert!(std::sync::Arc::ptr_eq(
        &capture,
        editor.run.state.prepared.as_ref().unwrap()
    ));
    assert_eq!(
        editor.run.state.observation.as_ref().unwrap().identity,
        identity
    );
    assert_eq!(editor.run.state.observation.as_ref().unwrap().time_ns, time);
    frame(&ctx, &mut editor, vec![]);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.iter().any(|(s, _)| s == "Return to room to retry"));
    assert!(!labels.iter().any(|(s, _)| s == "Retry build"));
    assert!(
        !editor.run.preparing,
        "Component authoring cannot start Scene playback"
    );
    let labels = frame(&ctx, &mut editor, vec![]);
    click(&ctx, &mut editor, &labels, "Return to room to retry");
    assert_eq!(editor.session.as_ref().unwrap().entry, scene);
    std::fs::write(&code, valid_code()).unwrap();
    editor.run.prepare(scene, crate::powered::HostMode::LinuxVm);
    finish(&mut editor);
    let deadline = Instant::now() + Duration::from_secs(10);
    while editor.run.state.observation.as_ref().unwrap().identity.run == identity.run {
        editor.poll();
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(editor.run.state.mode, Mode::Paused);
    assert!(editor.run.build_failure.is_none());
}

#[test]
#[cfg(unix)]
fn play_identifies_an_obsolete_connection_without_rewriting_the_component() {
    use crate::documents::DocumentSession;

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("component.xml");
    let source = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Bench">
<solid id="case" geometry="box" size="0.1 0.1 0.1"/>
<primary body="case"/>
<mount id="left_bracket" body="case"/>
</component>"#;
    std::fs::write(&path, source).unwrap();
    let mut editor = Editor::testing(DocumentSession::open(&path).unwrap());
    editor.new_scenario_from_active();
    let reason = editor.error.as_deref().unwrap();
    assert!(reason.contains("component.xml:4:1"), "{reason}");
    assert!(reason.contains("left_bracket"), "{reason}");
    assert!(reason.contains("connect the solids directly"), "{reason}");
    assert!(!editor.run.preparing);
    assert_eq!(editor.active.as_ref(), Some(&path.canonicalize().unwrap()));
    assert!(!editor.dirty());
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
}
