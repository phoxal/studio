mod offscreen;

use super::*;
use crate::powered::HostMode;
#[cfg(test)]
use crate::run::PlaybackAction;
use crate::scenario::task::Phase;
use crate::ui_qualification::{click, context, frame};
use std::{
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

fn editor() -> (tempfile::TempDir, Editor) {
    let folder = crate::scenario::qualification::fixture();
    let path = folder.path().join("scenario.xml");
    let session = crate::documents::DocumentSession::open(path).unwrap();
    (folder, Editor::testing(session))
}

fn open_cube_system_tab(ctx: &egui::Context, editor: &mut Editor) {
    if frame(ctx, editor, vec![]).contains_key("Show Project") {
        click(ctx, editor, "Show Project");
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    let open = "Open Cube in a new tab";
    loop {
        let labels = frame(ctx, editor, vec![]);
        if labels.contains_key(open) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Missing {open}. Available actions: {:?}",
            labels.keys()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    click(ctx, editor, open);
    assert_eq!(editor.document().unwrap().kind(), Kind::System);
}

#[test]
fn scenario_tracks_saved_system_changes_and_ignores_drafts_in_other_tabs() {
    let (folder, mut editor) = editor();
    let system = folder.path().canonicalize().unwrap().join("system.xml");
    let ctx = context();
    open_cube_system_tab(&ctx, &mut editor);
    editor
        .apply(&[Edit::RenameRoot("Edited subject".into())])
        .unwrap();

    click(&ctx, &mut editor, "Back in navigation");
    assert_eq!(editor.document().unwrap().kind(), Kind::Scenario);
    assert!(!editor.source_dirty());
    let subject_name = |editor: &Editor| {
        editor.session.as_ref().unwrap().files()[&system]
            .document
            .header()
            .name
            .clone()
    };
    assert_eq!(subject_name(&editor), "Cube");

    click(&ctx, &mut editor, "Forward in navigation");
    assert_eq!(editor.document().unwrap().kind(), Kind::System);
    assert_eq!(subject_name(&editor), "Edited subject");
    assert!(editor.source_dirty());
    editor.save().unwrap();
    click(&ctx, &mut editor, "Back in navigation");
    assert_eq!(editor.document().unwrap().kind(), Kind::Scenario);
    assert_eq!(subject_name(&editor), "Edited subject");
    assert!(!editor.source_dirty());
}

fn capture_simulation(path: &Path) -> Arc<crate::run::Prepared> {
    crate::run::Prepared::capture_for_play(
        path,
        &AtomicBool::new(false),
        None,
        HostMode::LinuxVm,
        |_| {},
    )
    .unwrap()
}

fn until(editor: &mut Editor, predicate: impl Fn(&Editor) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(240);
    loop {
        editor.poll();
        if predicate(editor) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "Scenario UI timeout: {:?}\n{:?}",
            editor.scenarios.error,
            editor
                .scenarios
                .snapshot
                .as_ref()
                .and_then(|snapshot| snapshot.results.as_deref())
                .map(|report| (
                    &report.preparation_error,
                    report
                        .results
                        .iter()
                        .map(|case| (case.status, &case.detail))
                        .collect::<Vec<_>>()
                ))
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn complete_freshness_check(editor: &mut Editor) {
    poll(editor);
    let check = editor
        .scenarios
        .freshness
        .as_mut()
        .expect("the Scenario capture retains its Rust inputs");
    check.job = None;
    check.changed = Some(captured_code_changed(&check.program, &check.capture));
}

#[test]
fn rust_tests_require_a_saved_room_and_resume_at_the_saved_source() {
    let (_source, mut editor) = editor();
    editor.request(crate::app::Intent::ScenarioSetup(None));
    let scratch = editor.active.clone().unwrap();
    new_form(&mut editor, true);
    assert!(editor.scenarios.form.is_none());
    assert!(editor.new_root.as_ref().unwrap().first_save);
    let destination = tempfile::tempdir().unwrap();
    let target = destination.path().canonicalize().unwrap().join("desk");
    editor
        .first_save(&target, "Desk".into(), true, false)
        .unwrap();
    let form = editor.scenarios.form.as_ref().unwrap();
    assert_eq!(form.source, target.join("scenario.xml"));
    assert!(!scratch.with_file_name("tests").exists());
    editor.scenarios.form = None;
    editor.request(crate::app::Intent::Quit);
}

#[test]
fn searching_structure_opens_the_same_test_runner_as_the_sidebar() {
    let (_folder, mut editor) = editor();
    let ctx = context();
    click(&ctx, &mut editor, "Search Browser");
    frame(&ctx, &mut editor, vec![egui::Event::Paste("sett".into())]);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("1 result"));
    assert!(labels.contains_key("settle"));
    click(&ctx, &mut editor, "Open test runner for settle");
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("Run in Viewport"));
    assert!(labels.contains_key("Run in Background"));
}

fn incompatible_switch(ownership: &str) -> (tempfile::TempDir, Editor) {
    let folder = crate::scenario::qualification::fixture();
    let path = folder.path().join("scenario.xml");
    let source = std::fs::read_to_string(&path)
        .unwrap()
        .replace("<template ", "<template step_ns=\"4000000\" ");
    std::fs::write(&path, source).unwrap();
    let scene_path = path.with_file_name("environment.scene.xml");
    let scene = std::fs::read_to_string(&scene_path).unwrap()
        .replace("</scene>", &format!(r#"<include id="button" ownership="{ownership}" path="button.xml" position="1 0 0"/></scene>"#));
    std::fs::write(scene_path, scene).unwrap();
    std::fs::copy(
        crate::test_data::path(
            "examples/robotics/controlled-rover/interventions/button/component.xml",
        ),
        folder.path().join("button.xml"),
    )
    .unwrap();
    let editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
    (folder, editor)
}

#[test]
fn run_options_keyboard_selects_the_same_purpose_as_the_pointer() {
    let (_folder, mut editor) = editor();
    let ctx = context();
    let open = |editor: &mut Editor| {
        click(&ctx, editor, "Run options");
        // The popup sizes itself before assigning focus to the first option.
        frame(&ctx, editor, vec![]);
        let ids = ctx
            .data(|d| {
                d.get_temp::<std::collections::BTreeMap<String, u64>>(egui::Id::new(
                    "control-test-widget-ids",
                ))
            })
            .unwrap();
        assert_eq!(
            ctx.memory(|m| m.focused()).map(|id| id.accesskit_id().0),
            Some(ids["Manual"])
        );
    };
    let press = |editor: &mut Editor, key| {
        for pressed in [true, false] {
            frame(
                &ctx,
                editor,
                vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
    };
    open(&mut editor);
    press(&mut editor, egui::Key::ArrowDown);
    press(&mut editor, egui::Key::Enter);
    assert_eq!(editor.run.purpose, crate::run::Purpose::Programs);
    assert!(!editor.scenarios.open && !editor.run.preparing);
    open(&mut editor);
    press(&mut editor, egui::Key::Enter);
    assert_eq!(editor.run.purpose, crate::run::Purpose::Manual);
    assert!(!editor.scenarios.open && !editor.run.preparing);
    open(&mut editor);
    press(&mut editor, egui::Key::End);
    press(&mut editor, egui::Key::Enter);
    assert!(editor.scenarios.open && editor.scenarios.selected.is_none());
    assert!(editor.scenarios.task.is_none());
}

#[test]
fn selected_run_actions_open_the_setup_repair_without_preparing_a_test() {
    let (_folder, mut editor) = incompatible_switch("owned");
    let ctx = context();
    click(&ctx, &mut editor, "Run Test…");
    for label in ["Run in Background", "Run in Viewport"] {
        click(&ctx, &mut editor, label);
        let labels = frame(&ctx, &mut editor, vec![]);
        assert!(
            labels.contains_key("Switch contact · Sample period 2\u{a0}ms"),
            "{labels:?}"
        );
        assert!(editor.scenarios.snapshot.is_none() && editor.scenarios.task.is_none());
        frame(
            &ctx,
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(editor.scenarios.open);
        assert!(ctx.memory(|memory| memory.focused().is_some()));
    }
}

#[test]
fn setup_repair_returns_to_the_same_test_and_seed_draft() {
    for ownership in ["owned", "external"] {
        let (folder, mut editor) = incompatible_switch(ownership);
        let ctx = context();
        click(&ctx, &mut editor, "Run Test…");
        editor.scenarios.seed = "4, 7".into();
        click(&ctx, &mut editor, "Run in Background");
        click(
            &ctx,
            &mut editor,
            "Switch contact · Sample period 2\u{a0}ms",
        );
        assert!(!editor.scenarios.open);
        assert!(editor.can_return_to_scenario_test());
        assert!(
            editor.has_document_tab(&folder.path().join("scenario.xml").canonicalize().unwrap())
        );
        click(&ctx, &mut editor, "Set sample period to 4\u{a0}ms");
        click(&ctx, &mut editor, "Apply");
        editor.save().unwrap();
        click(&ctx, &mut editor, "Return to test");
        let labels = frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("2 runs per test · One per seed"));
        assert!(labels.contains_key("Run in Background"));
        assert_eq!(editor.scenarios.seed, "4, 7");
        assert_eq!(editor.selected().map(ObjectId::as_str), Some("settle"));
        assert!(editor.scenarios.open && !editor.scenarios.reviewing_setup);
        assert!(!editor.can_return_to_scenario_test());
        assert!(editor.occurrence.is_empty());
        assert_eq!(
            owner(&editor).unwrap().0,
            folder.path().join("scenario.xml").canonicalize().unwrap()
        );
        assert!(editor.scenarios.task.is_none());
    }
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn sidebar_results_open_the_current_report_and_resources_stay_reachable() {
    use crate::ui_qualification::frame_size;

    let (_folder, mut editor) = editor();
    start(&mut editor, Some("settle".into()), false).unwrap();
    until(&mut editor, |editor| {
        results::selected_report(editor).is_some()
    });
    let ctx = context();
    let size = egui::vec2(1024., 720.);
    for _ in 0..12 {
        frame_size(&ctx, &mut editor, vec![], size);
    }
    assert_eq!(
        editor.preferences.structure_width, 248.,
        "the sidebar should keep its default width"
    );
    let labels = frame_size(&ctx, &mut editor, vec![], size);
    let drawing_area = crate::workbench::design_overlay::frame_rect(&editor);
    // At this height the anchored browser can scroll independently of the canvas.
    for label in ["Test program", "Results", "Resources"] {
        let x = labels[label].x;
        assert!(
            x >= ctx.viewport_rect().left() && x < editor.canvas.left(),
            "{label} at {:?} must remain in Structure beside {drawing_area:?}",
            labels[label]
        );
    }
    for label in ["Play", "Run Test…"] {
        assert!(
            labels[label].y > editor.canvas.bottom(),
            "{label} must stay below the viewport"
        );
    }
    assert!(!labels.contains_key("Saved run 1"));

    click(&ctx, &mut editor, "Results");
    until(&mut editor, |editor| {
        results::selected_report(editor).is_some()
    });
    let report = frame(&ctx, &mut editor, vec![]);
    assert!(report.contains_key("cube rests on Ground"));
    assert!(report.contains_key("Simulation · Manual"));
    assert!(!report.contains_key("Ready to play"));
    click(&ctx, &mut editor, "Collapse results");
    click(&ctx, &mut editor, "Resources");
    assert!(frame(&ctx, &mut editor, vec![]).contains_key("World resources"));
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn failed_check_inspects_its_recorded_body_in_the_exact_capture() {
    let (folder, mut editor) = editor();
    let program = folder.path().join("tests/settle/src/lib.rs");
    let source = std::fs::read_to_string(&program).unwrap();
    let failing = source.replace("truth.position_m[2] - 0.05", "truth.position_m[2] - 0.50");
    assert_ne!(source, failing);
    std::fs::write(&program, failing).unwrap();
    let source_digest = editor.document().unwrap().digest();
    start(&mut editor, Some("settle".into()), false).unwrap();
    until(&mut editor, |editor| {
        owned_snapshot(editor).is_some_and(|snapshot| snapshot.phase == Phase::Finished)
            && results::selected_report(editor).is_some()
    });
    let report = results::selected_report(&editor).unwrap().clone();
    let case = &report.results[0];
    assert_eq!(case.status, crate::scenario::Status::Failed);
    let capture = owned_snapshot(&editor)
        .unwrap()
        .state
        .observation
        .clone()
        .unwrap();
    assert_eq!(case.truth_time_ns, Some(capture.time_ns));
    assert!(!visual_active(&editor));

    let ctx = context();
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("cube rests on Ground"));
    click(&ctx, &mut editor, "Inspect body");
    assert!(visual_active(&editor));
    assert!(editor.scenarios.inspector.open);
    assert!(matches!(&editor.scenarios.inspector.selection,
        Some(crate::run_ui::Selection::Solid(address))
            if address.scope.iter().map(|id| id.as_str()).eq(["cube", "geometry"])
                && address.object.as_str() == "body"));
    assert!(Arc::ptr_eq(
        &capture,
        editor.displayed_run().observation.as_ref().unwrap(),
    ));
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("Read-only capture"));
    assert!(labels.contains_key("body · cube/geometry/body"));
    assert_eq!(editor.document().unwrap().digest(), source_digest);
    assert!(!editor.source_dirty());

    click(&ctx, &mut editor, "Back to results");
    assert!(!visual_active(&editor));
    assert!(Arc::ptr_eq(
        &report,
        results::selected_report(&editor).unwrap(),
    ));

    // A report from another generation can still show its own recorded sample.
    let mut other_generation = (*report).clone();
    other_generation.results[0].run_generation = Some(capture.identity.generation.get() + 1);
    editor.scenarios.snapshot.as_mut().unwrap().results = Some(Arc::new(other_generation));
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(!labels.contains_key("Inspect body"));
    click(
        &ctx,
        &mut editor,
        "Recorded observation · cube/geometry/body",
    );
    assert!(
        frame(&ctx, &mut editor, vec![])
            .keys()
            .any(|label| label.starts_with("Solid origin ("))
    );
    assert!(!visual_active(&editor));
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn folder_results_repeat_the_visible_child_case_from_its_own_source() {
    let (folder, mut editor) = incompatible_switch("owned");
    let (blocked, _) = incompatible_switch("owned");
    let valid = crate::scenario::qualification::fixture();
    let failed = crate::scenario::qualification::fixture();
    for package in [&folder, &blocked, &valid, &failed] {
        std::fs::remove_file(package.path().join("runtime-occurrences.scenario.xml")).unwrap();
        let project = package.path().join("project.xml");
        let source = std::fs::read_to_string(&project).unwrap();
        let source = source
            .lines()
            .filter(|line| !line.contains("runtime-occurrences.scenario.xml"))
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(project, source).unwrap();
    }
    std::fs::rename(blocked.keep(), folder.path().join("blocked")).unwrap();
    std::fs::rename(valid.keep(), folder.path().join("valid")).unwrap();
    let failed_program = failed.path().join("tests/settle/src/lib.rs");
    let source = std::fs::read_to_string(&failed_program).unwrap();
    let failing = source.replace("truth.position_m[2] - 0.05", "truth.position_m[2] - 0.50");
    assert_ne!(source, failing);
    std::fs::write(&failed_program, failing).unwrap();
    std::fs::rename(failed.keep(), folder.path().join("failed")).unwrap();
    let valid_path = folder.path().join("valid/scenario.xml");
    let scene_path = valid_path.with_file_name("environment.scene.xml");
    let scene = std::fs::read_to_string(&scene_path).unwrap();
    std::fs::write(&scene_path, scene.replace("seed=\"7\"", "seed=\"41\"")).unwrap();
    let valid_path = valid_path.canonicalize().unwrap();
    let ctx = context();
    click(&ctx, &mut editor, "Run options");
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("Run Folder Tests…"));
    click(&ctx, &mut editor, "Run Folder Tests…");
    click(&ctx, &mut editor, "Run Folder Tests");
    assert!(editor.scenarios.selected.is_none());
    assert!(!visual_active(&editor));
    until(&mut editor, |editor| {
        editor
            .scenarios
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.results.is_some())
    });
    let report = editor
        .scenarios
        .snapshot
        .as_ref()
        .unwrap()
        .results
        .as_ref()
        .unwrap()
        .clone();
    assert!(report.preparation_error.is_none());
    assert_eq!(report.results.len(), 4);
    let case = |path: &str| {
        report
            .results
            .iter()
            .find(|case| case.scenario_source.ends_with(path))
            .unwrap()
    };
    assert_eq!(
        report
            .results
            .iter()
            .filter(|case| case.status == crate::scenario::Status::PreparationFailed)
            .count(),
        2
    );
    assert_eq!(
        case("/failed/scenario.xml").status,
        crate::scenario::Status::Failed
    );
    let valid_case = case("/valid/scenario.xml");
    assert_eq!(valid_case.status, crate::scenario::Status::Passed);
    assert_eq!(valid_case.seed, 41);
    assert!(
        report
            .results
            .iter()
            .all(|case| case.scenario_name.as_deref() == Some("Scenario basics"))
    );
    let output = serde_json::to_string(&report).unwrap();
    assert!(output.contains("\"scenario_name\":\"Scenario basics\""));
    click(&ctx, &mut editor, "Run Test…");
    editor.scenarios.seed = "4, 7".into();
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("Last folder result"));
    assert!(!labels.contains_key("View test state"));
    for control in [
        "Open Code…",
        "Configure test…",
        "Run in Viewport",
        "Run in Background",
    ] {
        assert!(labels.contains_key(control));
    }
    click(&ctx, &mut editor, "Last folder result");
    click(&ctx, &mut editor, "Maximize results");

    let labels =
        crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], egui::vec2(1280., 800.));
    assert!(labels.contains_key("Mixed outcomes · 1 of 4 cases passed"));
    assert!(!labels.contains_key("1 of 4 cases passed"));
    let blocked_child = "blocked/scenario.xml · settle · seed 7 · Preparation failed";
    let blocked = "scenario.xml · settle · seed 7 · Preparation failed";
    let failed = "failed/scenario.xml · settle · seed 7 · Failed";
    let passed = "valid/scenario.xml · settle · seed 41 · Passed";
    assert!(labels[blocked_child].y < labels[blocked].y);
    assert!(labels[blocked].y < labels[passed].y);
    assert!(!labels.contains_key("Test setup needed"));
    assert!(!labels.contains_key("Open test code…"));
    click(&ctx, &mut editor, blocked);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("Test setup needed"));
    assert!(labels.contains_key("Open test code…"));
    click(&ctx, &mut editor, failed);
    click(&ctx, &mut editor, "Restore results");
    click(&ctx, &mut editor, "Show final state");
    assert!(visual_active(&editor));
    let snapshot = owned_snapshot(&editor).unwrap();
    assert!(snapshot.matches_case(case("/failed/scenario.xml")));
    assert!(
        matches!(snapshot.repeat_target(), Some(Target::Case { source, seed: 7 })
        if source.ends_with("failed/scenario.xml"))
    );
    click(&ctx, &mut editor, "Back to folder results");
    assert!(owned_snapshot(&editor).unwrap().matches_case(valid_case));
    assert!(Arc::ptr_eq(
        results::selected_report(&editor).unwrap(),
        &report
    ));
    click(&ctx, &mut editor, "Maximize results");
    click(&ctx, &mut editor, passed);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("3/3 checks"));
    click(&ctx, &mut editor, "Restore results");
    let labels =
        crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], egui::vec2(1280., 800.));
    assert!(labels.contains_key("Show final state"));
    assert!(labels.contains_key("Export report…"));
    click(&ctx, &mut editor, "Show final state");
    assert!(visual_active(&editor));
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("Completed"));
    assert!(labels.contains_key("Seed 41"));
    assert!(!labels.contains_key("Mixed outcomes"));
    assert!(!labels.contains_key("View results"));
    click(&ctx, &mut editor, "Toggle geometry inspection");
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("body · cube/geometry/body"));
    click(&ctx, &mut editor, "body · cube/geometry/body");
    assert!(frame(&ctx, &mut editor, vec![]).contains_key("Signals"));
    click(&ctx, &mut editor, "Back to folder results");
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("Maximize results"));
    assert!(labels.contains_key("3/3 checks"));
    assert!(!visual_active(&editor));
    assert!(Arc::ptr_eq(
        results::selected_report(&editor).unwrap(),
        &report
    ));

    click(&ctx, &mut editor, "Maximize results");
    click(&ctx, &mut editor, "Show final state");
    return_from_test_view(&mut editor);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("Restore results"));
    assert!(labels.contains_key("3/3 checks"));
    click(&ctx, &mut editor, "Restore results");
    click(&ctx, &mut editor, "Show final state");

    click(&ctx, &mut editor, "Run this case again");
    editor
        .scenarios
        .replacement
        .as_ref()
        .unwrap()
        .pacing(crate::run::Pacing::Fast);
    until(&mut editor, |editor| {
        editor.scenarios.replacement.is_none()
            && editor
                .scenarios
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.phase == Phase::Finished)
    });
    let snapshot = editor.scenarios.snapshot.as_ref().unwrap();
    assert_eq!(snapshot.captured_source(), Some(valid_path.as_path()));
    assert_eq!(
        snapshot.owner,
        folder.path().join("scenario.xml").canonicalize().unwrap()
    );
    let repeat = snapshot.results.as_ref().unwrap();
    assert!(repeat.passed());
    assert_eq!(repeat.results.len(), 1);
    assert_eq!(
        repeat.results[0].scenario_source,
        valid_path.display().to_string()
    );
    assert_eq!(repeat.results[0].seed, 41);
    click(&ctx, &mut editor, "Expand results");
    assert_eq!(results::selected_report(&editor).unwrap().results.len(), 1);
    click(&ctx, &mut editor, "Collapse results");
    click(&ctx, &mut editor, "Back to folder results");
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("Maximize results"));
    assert!(labels.contains_key("3/3 checks"));
    assert!(Arc::ptr_eq(
        results::selected_report(&editor).unwrap(),
        &report
    ));
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn scenario_source_task_creates_explicit_unfinished_rust_and_one_undo() {
    let (folder, mut editor) = editor();
    editor
        .apply(&[Edit::Remove(ObjectId::new("settle").unwrap())])
        .unwrap();
    let before = editor.document().unwrap().source().to_owned();
    let ctx = context();
    click(&ctx, &mut editor, "Add Test…");
    click(&ctx, &mut editor, "Create Test…");
    let form = editor.scenarios.form.as_mut().unwrap();
    form.deadline = "pi /".into();
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("Test deadline"));
    assert_eq!(
        draft_status(&editor),
        Some("Test draft invalid · source unchanged")
    );
    assert_eq!(editor.document().unwrap().source(), before);
    editor.save().unwrap();
    assert!(has_draft(&editor));
    assert_eq!(editor.document().unwrap().source(), before);
    let form = editor.scenarios.form.as_mut().unwrap();
    form.deadline = "2".into();
    click(&ctx, &mut editor, "Create Test");
    assert!(
        editor.scenarios.form.is_none(),
        "{:?}",
        editor
            .scenarios
            .form
            .as_ref()
            .and_then(|form| form.error.clone())
    );
    let Definition::Scenario(scene) = editor.document().unwrap().definition().clone() else {
        panic!()
    };
    assert!(scene.program.is_some());
    let new = scene.program.as_ref().unwrap();
    assert_eq!(new.timeout_ns, 2_000_000_000);
    let code = folder.path().join("scenarios/test/src/lib.rs");
    assert!(
        std::fs::read_to_string(&code)
            .unwrap()
            .contains("ctx.unfinished(")
    );
    assert_eq!(editor.run.state.mode, crate::run::Mode::Stopped);
    editor.save().unwrap();
    start(&mut editor, Some("test".into()), false).unwrap();
    until(&mut editor, |editor| {
        editor
            .scenarios
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.results.is_some())
    });
    let result = &editor
        .scenarios
        .snapshot
        .as_ref()
        .unwrap()
        .results
        .as_ref()
        .unwrap()
        .results[0];
    assert_eq!(result.status, crate::scenario::Status::Unfinished);
    assert_eq!(result.logical_duration_ns, 0);
    assert!(
        result.detail.contains("simulated world"),
        "{}",
        result.detail
    );
    editor.session.as_mut().unwrap().undo().unwrap();
    editor.refresh().unwrap();
    assert_eq!(editor.document().unwrap().source(), before);
    assert!(code.exists(), "Undo retains user Rust code");
    editor.session.as_mut().unwrap().redo().unwrap();
    editor.refresh().unwrap();
    let Definition::Scenario(scene) = editor.document().unwrap().definition().clone() else {
        panic!()
    };
    assert!(scene.program.is_some());
    let old = std::fs::read(&code).unwrap();
    assert!(create_package(&folder.path().join("scenario.xml"), new).is_err());
    assert_eq!(
        std::fs::read(code).unwrap(),
        old,
        "existing Rust must never be overwritten"
    );
}
#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn visual_test_pause_step_and_projection_remain_independent_of_the_live_simulation() {
    let (folder, _) = editor();
    let path = folder.path().join("scenario.xml");
    let capture = capture_simulation(&path);
    let mut editor = crate::run::qualification_support::editor(capture);
    editor.run.action(PlaybackAction::Resume).unwrap();
    crate::run::qualification_support::sync_editor(&mut editor);
    let room_id = editor
        .run
        .state
        .observation
        .as_ref()
        .unwrap()
        .identity
        .clone();
    editor
        .apply(&[Edit::RenameRoot(
            "Authored Scene · separate from free capture".into(),
        )])
        .unwrap();
    let source = editor.document().unwrap().source().to_owned();
    let camera = editor.view.clone();
    start(&mut editor, Some("settle".into()), true).unwrap();
    editor.scenarios.task.as_ref().unwrap().pause(true);
    until(&mut editor, |editor| {
        editor
            .scenarios
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.phase == Phase::Paused)
    });
    let initial = editor
        .scenarios
        .snapshot
        .as_ref()
        .unwrap()
        .state
        .observation
        .as_ref()
        .unwrap()
        .clone();
    assert_ne!(initial.identity, room_id);
    assert_eq!(initial.time_ns, 0);
    let frames = crate::viewport::bodies(&editor);
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].pose.position[2], 0.6);
    let ctx = context();
    frame(&ctx, &mut editor, vec![]);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("Return to setup"));
    assert!(!labels.contains_key("Play changes"));
    assert!(!labels.contains_key("Move connected assembly (W)"));
    let count = initial.tick;
    click(&ctx, &mut editor, "Step");
    until(&mut editor, |editor| {
        editor
            .scenarios
            .snapshot
            .as_ref()
            .unwrap()
            .state
            .observation
            .as_ref()
            .unwrap()
            .tick
            == count + 1
    });
    assert_eq!(
        editor.scenarios.snapshot.as_ref().unwrap().phase,
        Phase::Paused
    );
    assert!(
        editor
            .apply(&[Edit::Remove(ObjectId::new("cube").unwrap())])
            .is_err()
    );
    editor.native_actions.push(crate::app::UiAction::Undo);
    frame(&ctx, &mut editor, vec![]);
    assert_eq!(editor.document().unwrap().source(), source);
    assert!(
        editor
            .error
            .as_deref()
            .is_some_and(|error| error.contains("Return to setup"))
    );
    editor.error = None;
    assert!(
        editor
            .execute(crate::app::Intent::Open(folder.path().join("scenario.xml")))
            .is_err()
    );
    assert!(
        editor
            .enter(&phoxal::model::identity::InstanceId::new("cube").unwrap())
            .is_err()
    );
    click(&ctx, &mut editor, "Resume");
    until(&mut editor, |editor| {
        editor
            .scenarios
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.results.is_some())
    });
    let snapshot = editor.scenarios.snapshot.as_ref().unwrap();
    assert!(snapshot.results.as_ref().unwrap().passed());
    assert_eq!(snapshot.state.mode, crate::run::Mode::Stopped);
    assert!(
        crate::viewport::bodies(&editor)[0].pose.position[2] < 0.052,
        "finished test still displays its captured final state"
    );
    let headless = crate::scenario::run_matrix(
        &[path],
        &[],
        &[crate::scenario::CaseParameters::default()],
        &AtomicBool::new(false),
        |_| {},
    );
    let visual = &snapshot.results.as_ref().unwrap().results[0];
    assert_eq!(visual.truth, headless.results[0].truth);
    assert_eq!(
        visual.logical_duration_ns,
        headless.results[0].logical_duration_ns
    );
    assert_eq!(
        visual.assertions.len(),
        headless.results[0].assertions.len()
    );
    assert_eq!(
        editor.run.state.observation.as_ref().unwrap().identity,
        room_id
    );
    assert_eq!(editor.run.state.mode, crate::run::Mode::Running);
    assert_eq!(editor.document().unwrap().source(), source);
    click(&ctx, &mut editor, "Return to setup");
    assert!(!visual_active(&editor));
    assert!(editor.view == camera);
    assert_eq!(
        editor
            .displayed_run()
            .observation
            .as_ref()
            .unwrap()
            .identity,
        room_id
    );
    open_program(&mut editor, ObjectId::new("settle").unwrap());
    click(&ctx, &mut editor, "View test state");
    assert!(visual_active(&editor));
    assert!(
        !editor.scenarios.open,
        "view navigation must not reopen the results task over the viewport"
    );
    assert_eq!(
        editor
            .scenarios
            .snapshot
            .as_ref()
            .unwrap()
            .state
            .observation
            .as_ref()
            .unwrap()
            .identity,
        initial.identity
    );
    click(&ctx, &mut editor, "Return to setup");
    assert!(editor.view == camera);
    start(&mut editor, Some("settle".into()), true).unwrap();
    editor.scenarios.task.as_ref().unwrap().pause(true);
    until(&mut editor, |editor| {
        editor.scenarios.snapshot.as_ref().unwrap().phase == Phase::Paused
    });
    click(&ctx, &mut editor, "Cancel test");
    until(&mut editor, |editor| {
        editor
            .scenarios
            .snapshot
            .as_ref()
            .unwrap()
            .results
            .is_some()
    });
    assert_eq!(
        editor
            .scenarios
            .snapshot
            .as_ref()
            .unwrap()
            .results
            .as_ref()
            .unwrap()
            .results[0]
            .status,
        crate::scenario::Status::Cancelled
    );
    crate::run::qualification_support::sync_editor(&mut editor);
    assert_eq!(editor.run.state.mode, crate::run::Mode::Running);
    assert_eq!(
        editor.run.state.observation.as_ref().unwrap().identity,
        room_id
    );
    editor.run.stop().unwrap();
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn switching_tabs_restores_the_capture_after_a_saved_system_edit() {
    let (folder, mut editor) = editor();
    let ctx = context();
    open_cube_system_tab(&ctx, &mut editor);
    click(&ctx, &mut editor, "Room · Scenario basics");
    editor.view.distance = 8.;
    let authored_view = editor.view.clone();
    click(&ctx, &mut editor, "Run Test…");
    editor.scenarios.seed = "7,11".into();
    click(&ctx, &mut editor, "Run in Viewport");
    editor
        .scenarios
        .task
        .as_ref()
        .unwrap()
        .pacing(crate::run::Pacing::Fast);
    until(&mut editor, |editor| {
        matches!(capture_status(editor), Some(CaptureStatus::Current))
            && results::selected_report(editor).is_some()
    });
    click(&ctx, &mut editor, "Toggle geometry inspection");
    click(&ctx, &mut editor, "body · cube/geometry/body");
    click(&ctx, &mut editor, "Expand results");
    click(&ctx, &mut editor, "settle · seed 7 · Passed");
    let viewport_context = "Viewport · Displayed test capture · settle · Seed 11";
    assert!(frame(&ctx, &mut editor, vec![]).contains_key(viewport_context));
    let selection = editor.scenarios.inspector.selection.clone().unwrap();
    let report = results::selected_report(&editor).unwrap().clone();
    let observation = editor.displayed_run().observation.as_ref().unwrap().clone();
    editor.view.yaw += 0.3;
    let captured_view = editor.view.clone();

    click(&ctx, &mut editor, "System · Cube");
    assert_eq!(editor.document().unwrap().kind(), Kind::System);
    assert!(!visual_active(&editor));
    assert!(!results_visible(&editor));
    assert!(editor.displayed_run().observation.is_none());
    editor
        .apply(&[Edit::RenameRoot("Revised cube".into())])
        .unwrap();
    editor.save().unwrap();
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(!labels.contains_key("Read-only capture"));
    assert!(!labels.contains_key("settle · seed 7 · Passed"));
    click(&ctx, &mut editor, "Wiring");
    assert_eq!(editor.document().unwrap().header().name, "Revised cube");
    assert!(!visual_active(&editor));

    click(&ctx, &mut editor, "Room · Scenario basics");
    assert!(visual_active(&editor), "{:?}", editor.error);
    assert!(captured_view == editor.view);
    assert!(Arc::ptr_eq(
        editor.displayed_run().observation.as_ref().unwrap(),
        &observation
    ));
    assert!(Arc::ptr_eq(
        results::selected_report(&editor).unwrap(),
        &report
    ));
    assert!(results_expanded(&editor));
    assert!(editor.scenarios.inspector.open);
    assert_eq!(editor.scenarios.inspector.selection, Some(selection));
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("Outdated"));
    assert!(!labels.contains_key("Current"));
    assert!(labels.contains_key(viewport_context));

    click(&ctx, &mut editor, "Return to setup");
    assert!(!visual_active(&editor));
    assert!(authored_view == editor.view);
    assert!(!editor.source_dirty());
    assert_eq!(
        editor.session.as_ref().unwrap().files()
            [&folder.path().canonicalize().unwrap().join("system.xml")]
            .document
            .header()
            .name,
        "Revised cube"
    );
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn rerunning_an_outdated_workspace_capture_uses_applied_project_source() {
    let (folder, mut editor) = editor();
    let system = folder.path().canonicalize().unwrap().join("system.xml");
    let saved = std::fs::read_to_string(&system).unwrap();
    start(&mut editor, Some("settle".into()), true).unwrap();
    editor
        .scenarios
        .task
        .as_ref()
        .unwrap()
        .pacing(crate::run::Pacing::Fast);
    until(&mut editor, |editor| {
        editor.scenarios.snapshot.as_ref().unwrap().phase == Phase::Finished
    });
    let old_capture = editor.displayed_run().prepared.clone().unwrap();
    let old_report = results::selected_report(&editor).unwrap().clone();
    let ctx = context();
    click(&ctx, &mut editor, "Return to setup");
    // Edit this Scenario's own copy of the input. Another tab keeps its drafts separate.
    let warning = editor
        .apply_to_checked(
            &system,
            &[Edit::RenameRoot("Updated test subject".into())],
            |_| Ok(()),
        )
        .unwrap();
    assert!(warning.is_none(), "{warning:?}");
    let applied = editor.session.as_ref().unwrap().files()[&system]
        .document
        .source()
        .to_owned();
    assert_ne!(saved, applied);
    assert_eq!(std::fs::read_to_string(&system).unwrap(), saved);
    click(&ctx, &mut editor, "Run Test…");
    click(&ctx, &mut editor, "View test state");
    assert!(matches!(
        capture_status(&editor),
        Some(CaptureStatus::Outdated(_))
    ));

    let external = saved.replace("</system>", "<!-- external System edit -->\n</system>");
    std::fs::write(&system, &external).unwrap();
    click(&ctx, &mut editor, "Save and run updated test");
    assert!(editor.scenarios.replacement.is_none());
    assert!(
        editor
            .scenarios
            .error
            .as_deref()
            .unwrap()
            .contains("unresolved external edit")
    );
    assert!(Arc::ptr_eq(
        editor.displayed_run().prepared.as_ref().unwrap(),
        &old_capture
    ));
    assert!(Arc::ptr_eq(
        results::selected_report(&editor).unwrap(),
        &old_report
    ));
    assert_eq!(std::fs::read_to_string(&system).unwrap(), external);
    assert_eq!(
        editor.session.as_ref().unwrap().files()[&system]
            .document
            .source(),
        applied
    );

    click(&ctx, &mut editor, "Return to setup");
    std::fs::write(&system, &saved).unwrap();
    editor
        .session
        .as_mut()
        .unwrap()
        .resolve_conflict(&system, crate::documents::ConflictChoice::KeepDraft)
        .unwrap();
    editor.refresh().unwrap();
    click(&ctx, &mut editor, "Run Test…");
    click(&ctx, &mut editor, "View test state");
    click(&ctx, &mut editor, "Save and run updated test");
    until(&mut editor, |editor| {
        editor.scenarios.replacement.is_none()
            && (editor.scenarios.error.is_some()
                || editor
                    .displayed_run()
                    .prepared
                    .as_ref()
                    .is_some_and(|capture| !Arc::ptr_eq(capture, &old_capture)))
    });
    assert!(
        editor.scenarios.error.is_none(),
        "{:?}",
        editor.scenarios.error
    );
    let next_capture = editor.displayed_run().prepared.as_ref().unwrap();
    assert!(!Arc::ptr_eq(&old_capture, next_capture));
    assert_eq!(
        next_capture.root.definitions[&system].document.source(),
        applied
    );
    assert_eq!(std::fs::read_to_string(&system).unwrap(), applied);
    assert!(!editor.source_dirty());
    assert_eq!(
        old_capture.root.definitions[&system].document.source(),
        saved
    );
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn workspace_parked_preparation_finishes_without_claiming_another_scenario() {
    let (folder, mut editor) = editor();
    start(&mut editor, Some("settle".into()), true).unwrap();
    let owner = editor.active.clone().unwrap();
    assert!(park_for_workspace(&mut editor));
    editor
        .scenarios
        .task
        .as_ref()
        .unwrap()
        .pacing(crate::run::Pacing::Fast);
    let other = folder
        .path()
        .canonicalize()
        .unwrap()
        .join("runtime-occurrences.scenario.xml");
    editor
        .select_project_workspace_target(&other, &[Kind::Scenario])
        .unwrap();
    editor.view.distance = 31.;
    let other_view = editor.view.clone();
    assert!(!resume_for_workspace(&mut editor));
    let deadline = Instant::now() + Duration::from_secs(240);
    loop {
        editor.poll();
        assert!(editor.scenarios.snapshot.is_none());
        assert!(!visual_active(&editor));
        assert!(other_view == editor.view);
        assert!(results::selected_report(&editor).is_none());
        assert!(!results_visible(&editor));
        let tabs = editor.document_tabs();
        let other_tab = tabs.iter().find(|tab| tab.path == other).unwrap();
        assert!(other_tab.active && other_tab.run_status.is_none());
        let original = tabs.iter().find(|tab| tab.path == owner).unwrap();
        assert!(!original.active);
        if original.run_status.is_none() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "The original room did not finish its test"
        );
        std::thread::sleep(Duration::from_millis(12));
    }
    editor
        .select_project_workspace_target(&owner, &[Kind::Scenario])
        .unwrap();
    editor.poll();
    let snapshot = editor.scenarios.snapshot.as_ref().unwrap();
    assert_eq!(snapshot.owner, owner);
    assert_eq!(snapshot.phase, Phase::Finished);
    assert!(snapshot.results.as_ref().unwrap().passed());
    assert!(editor.scenarios.frame_next_capture);
    assert!(resume_for_workspace(&mut editor));
    assert!(visual_active(&editor));
    assert!(!editor.scenarios.frame_next_capture);
    assert!(editor.displayed_run().observation.is_some());
    assert!(results_visible(&editor));
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn switching_between_charts_and_test_results_preserves_the_capture_and_report() {
    let (_folder, mut editor) = editor();
    let ctx = context();
    click(&ctx, &mut editor, "Run Test…");
    click(&ctx, &mut editor, "Run in Viewport");
    until(&mut editor, |editor| {
        editor
            .scenarios
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.results.as_ref())
            .is_some_and(|report| report.passed())
    });
    click(&ctx, &mut editor, "Toggle geometry inspection");
    click(&ctx, &mut editor, "body · cube/geometry/body");
    click(&ctx, &mut editor, "Expand results");
    let height = || {
        egui::containers::panel::PanelState::load(&ctx, egui::Id::new("scenario-results"))
            .unwrap()
            .outer_rect
            .height()
    };
    let results_labels = frame(&ctx, &mut editor, vec![]);
    assert!(results_labels.contains_key("cube rests on Ground"));
    let before = height();
    let report = results::selected_report(&editor).unwrap().clone();
    let selection = crate::run_ui::inspector(&editor).selection.clone();
    let observation = editor.displayed_run().observation.clone().unwrap();

    click(&ctx, &mut editor, "Show Charts");
    let charts_labels = frame(&ctx, &mut editor, vec![]);
    assert!(charts_labels.contains_key("Charts"));
    assert!(charts_labels.contains_key("Full run"), "{charts_labels:?}");
    assert!(charts_labels.contains_key("Test results"));
    assert!(!charts_labels.contains_key("cube rests on Ground"));
    assert_eq!(charts_labels["Signals"].x, results_labels["Signals"].x);

    click(&ctx, &mut editor, "Test results");
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("cube rests on Ground"));
    assert_eq!(height(), before);
    assert!(Arc::ptr_eq(
        results::selected_report(&editor).unwrap(),
        &report
    ));
    assert_eq!(crate::run_ui::inspector(&editor).selection, selection);
    let current = editor.displayed_run().observation.as_ref().unwrap();
    assert_eq!(current.identity, observation.identity);
    assert_eq!(current.tick, observation.tick);
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn add_to_plot_keeps_the_exact_signal_while_inspecting_a_different_object() {
    let (_folder, mut editor) = editor();
    let ctx = context();
    click(&ctx, &mut editor, "Run Test…");
    click(&ctx, &mut editor, "Run in Viewport");
    until(&mut editor, |editor| {
        editor
            .scenarios
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.results.as_ref())
            .is_some_and(|report| report.passed())
    });
    click(&ctx, &mut editor, "Toggle geometry inspection");
    click(&ctx, &mut editor, "body · cube/geometry/body");
    click(&ctx, &mut editor, "Add to Plot…");
    click(&ctx, &mut editor, "Angular speed (rad/s)");

    let before = editor.displayed_run().observation.clone().unwrap();
    let pins = editor.scenarios.inspector.plot.pins.items();
    assert_eq!(pins.len(), 1);
    assert_eq!(pins[0].key.entity, "cube/geometry/body");
    assert_eq!(pins[0].key.label, "Angular speed (rad/s)");

    click(&ctx, &mut editor, "Environment");
    let visible = frame(&ctx, &mut editor, vec![]);
    let remove = "Remove Plot · Angular speed (rad/s) · cube/geometry/body";
    assert!(visible.contains_key(remove), "{visible:?}");
    assert!(visible.contains_key("Simulated · cube/geometry/body"));
    assert!(visible.contains_key("World physics"));
    click(&ctx, &mut editor, remove);
    assert!(editor.scenarios.inspector.plot.pins.items().is_empty());
    let after = editor.displayed_run().observation.as_ref().unwrap();
    assert_eq!(after.identity, before.identity);
    assert_eq!(after.tick, before.tick);
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn managed_viewport_run_keeps_passing_results_compact() {
    use crate::ui_qualification::frame_size;
    let (_folder, mut editor) = editor();
    let ctx = context();
    click(&ctx, &mut editor, "Run Test…");
    click(&ctx, &mut editor, "Run in Viewport");
    assert!(visual_active(&editor));
    assert!(!editor.scenarios.open);
    assert!(editor.scenarios.task.is_some());
    until(&mut editor, |editor| {
        editor
            .scenarios
            .snapshot
            .as_ref()
            .unwrap()
            .results
            .is_some()
    });
    assert!(
        editor
            .scenarios
            .snapshot
            .as_ref()
            .unwrap()
            .results
            .as_ref()
            .unwrap()
            .passed()
    );
    assert!(results_showing(&editor));
    assert_eq!(
        results::selected_report(&editor).unwrap().results[0].program_transport,
        Some(HostMode::LinuxVm)
    );
    assert!(!results_expanded(&editor));
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("Expand results"));
    assert!(!labels.contains_key("View results"));
    assert!(labels.contains_key("Passed · 3/3 checks"));
    assert!(!labels.contains_key("cube rests on Ground"));
    let panel = |ctx| {
        egui::containers::panel::PanelState::load(ctx, egui::Id::new("scenario-results"))
            .unwrap()
            .outer_rect
    };
    assert!((panel(&ctx).height() - 30.).abs() < 1.);
    click(&ctx, &mut editor, "Toggle geometry inspection");
    click(&ctx, &mut editor, "body · cube/geometry/body");
    click(&ctx, &mut editor, "Expand results");
    let labels = frame(&ctx, &mut editor, vec![]);
    for label in ["Signals", "cube rests on Ground", "Passed · 3/3 checks"] {
        assert!(labels.contains_key(label), "{label}: {labels:?}");
    }
    assert!(labels["cube rests on Ground"].y - panel(&ctx).top() < 110.);
    assert!(!labels.contains_key("Viewport · Selected test capture"));
    let expanded = panel(&ctx).height();
    assert!((expanded - 248.).abs() < 1.);
    for size in [egui::vec2(1280., 800.), egui::vec2(1024., 640.)] {
        frame_size(&ctx, &mut editor, vec![], size);
        let narrow = frame_size(&ctx, &mut editor, vec![], size);
        assert!(narrow["Signals"].x > editor.canvas.right());
        assert!(narrow["Passed · 3/3 checks"].y > editor.canvas.bottom());
        // The results panel spans the width below both the viewport and
        // Signals. Export must remain inside that panel at compact sizes.
        let export = narrow["Export report…"];
        assert!(panel(&ctx).contains(export) && ctx.viewport_rect().contains(export));
        assert!(narrow["Signals"].y < panel(&ctx).top());
        assert!(editor.canvas.height() > 160., "Viewport at {size:?}");
    }
    frame(&ctx, &mut editor, vec![]);
    let start = panel(&ctx).center_top();
    let end = start - egui::vec2(0., 40.);
    let pointer = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(
        &ctx,
        &mut editor,
        vec![egui::Event::PointerMoved(start), pointer(start, true)],
    );
    frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(end)]);
    frame(&ctx, &mut editor, vec![pointer(end, false)]);
    let resized = panel(&ctx).height();
    assert!(
        (resized - expanded - 40.).abs() < 1.,
        "Results height: {resized}"
    );
    click(&ctx, &mut editor, "Maximize results");
    assert!(frame(&ctx, &mut editor, vec![]).contains_key("Signals"));
    assert!(panel(&ctx).height() > resized);
    click(&ctx, &mut editor, "Restore results");
    frame(&ctx, &mut editor, vec![]);
    assert!((panel(&ctx).height() - resized).abs() < 1.);
    click(&ctx, &mut editor, "Collapse results");
    assert!(frame(&ctx, &mut editor, vec![]).contains_key("Signals"));
    assert!((panel(&ctx).height() - 30.).abs() < 1.);
    assert!(
        crate::viewport::bodies(&editor).iter().any(|body| {
            crate::viewport::projected_bounds(&editor, body)
                .is_some_and(|bounds| editor.canvas.intersects(bounds))
        }),
        "the settled cube should be visible in the finished capture"
    );

    click(&ctx, &mut editor, "Expand results");
    frame(&ctx, &mut editor, vec![]);
    let expanded = editor.canvas;
    let selected = editor.scenarios.inspector.selection.clone();
    let body = crate::viewport::bodies(&editor).into_iter().next().unwrap();
    editor.view.axis(1, 1.);
    crate::viewport::fit_all(&mut editor);
    editor.view.distance *= 3.;
    let bounds = crate::viewport::projected_bounds(&editor, &body).unwrap();
    let x = expanded.right() - bounds.width() / 2. - 4.;
    editor
        .view
        .pan(egui::vec2(x - bounds.center().x, 0.), expanded.height());
    let bounds = crate::viewport::projected_bounds(&editor, &body).unwrap();
    assert!(
        expanded.contains_rect(bounds),
        "Initially visible: {bounds:?} in {expanded:?}"
    );
    let camera = editor.view.clone();

    click(&ctx, &mut editor, "Collapse results");
    assert!(frame(&ctx, &mut editor, vec![]).contains_key("Signals"));
    assert!((editor.canvas.width() - expanded.width()).abs() < 1.);
    assert!(editor.canvas.height() > expanded.height() + 100.);
    assert!(
        editor.view == camera,
        "Camera pivot moved from {:?} to {:?}",
        camera.pivot,
        editor.view.pivot
    );
    assert_eq!(editor.scenarios.inspector.selection, selected);
}

#[test]
fn existing_scenario_task_refuses_escaping_manifest_and_keeps_invalid_draft() {
    let (_folder, mut editor) = editor();
    let before = editor.document().unwrap().source().to_owned();
    new_form(&mut editor, false);
    let mut form = editor.scenarios.form.take().unwrap();
    form.manifest = "../outside/Cargo.toml".into();
    assert!(apply_form(&mut editor, &form).is_err());
    assert_eq!(editor.document().unwrap().source(), before);
    form.deadline = "pi /".into();
    editor.scenarios.form = Some(form);
    let ctx = context();
    frame(&ctx, &mut editor, vec![]);
    assert_eq!(editor.scenarios.form.as_ref().unwrap().deadline, "pi /");
    editor.request(crate::app::Intent::Close);
    assert!(editor.scenarios.form.is_some());
    assert_eq!(editor.document().unwrap().source(), before);
    assert!(matches!(editor.pending, Some(crate::app::Intent::Close)));
    assert!(editor.error.is_none());
    crate::workbench::cancel_native_dialog(&mut editor, "unsaved-root");
    assert!(editor.discard_active_editor_draft().unwrap());
    assert!(!has_draft(&editor));
    assert_eq!(editor.document().unwrap().source(), before);
    new_form(&mut editor, false);
    editor.scenarios.form.as_mut().unwrap().deadline = "pi /".into();
    editor.request(crate::app::Intent::Close);
    editor.continue_pending(false).unwrap();
    assert!(editor.session.is_none());
    assert!(
        !editor.has_editor_draft(),
        "a closed Scene must not retain a hidden Scenario draft"
    );
}

#[test]
fn missing_manifest_explains_the_source_problem_before_starting_a_worker() {
    let (folder, mut editor) = editor();
    std::fs::remove_file(folder.path().join("tests/settle/Cargo.toml")).unwrap();
    let ctx = context();
    open_program(&mut editor, ObjectId::new("settle").unwrap());
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("Test source unavailable"));
    assert!(!labels.keys().any(|label| label.starts_with("Build setup")));
    assert!(!labels.contains_key("Run in Background"));
    assert!(!labels.contains_key("Run in Viewport"));
    assert!(labels.keys().any(|label| {
        label.contains("Scenario manifest unavailable at tests/settle/Cargo.toml")
    }));
    assert!(editor.scenarios.snapshot.is_none() && editor.scenarios.task.is_none());
    click(&ctx, &mut editor, "Configure test…");
    assert!(editor.scenarios.form.is_some());
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn failed_preparation_exposes_recovery_for_background_and_viewport_tests() {
    let (folder, mut editor) = editor();
    let program = folder.path().join("tests/settle/src/lib.rs");
    let diagnostic = "intentional preparation review failure";
    std::fs::write(
        &program,
        format!("#![no_std]\ncompile_error!(\"{diagnostic}\");\n"),
    )
    .unwrap();
    let ctx = context();

    open_program(&mut editor, ObjectId::new("settle").unwrap());
    click(&ctx, &mut editor, "Run in Background");
    until(&mut editor, |editor| {
        editor.scenarios.snapshot.as_ref().unwrap().phase == Phase::Finished
    });
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(!editor.scenarios.open);
    assert!(
        labels.contains_key("Preparation failed"),
        "{:?}",
        labels.keys()
    );
    click(&ctx, &mut editor, "Run Test…");
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("Previous test · Preparation failed"));
    assert!(!labels.contains_key("Ready to test"));
    click(&ctx, &mut editor, "View test results");
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("src/lib.rs:2:1"), "{:?}", labels.keys());
    assert!(!labels.contains_key("Copy diagnostic"));
    click(&ctx, &mut editor, "Preparation details");
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("Copy diagnostic"));
    assert!(labels.keys().any(|text| text.contains(diagnostic)));
    click(&ctx, &mut editor, "src/lib.rs:2:1");
    assert!(crate::code_editor::busy(&editor));
    crate::code_editor::cancel(&mut editor);
    assert!(results_showing(&editor));
    let again = frame(&ctx, &mut editor, vec![]);
    assert!(again.contains_key("src/lib.rs:2:1"));
    assert!(editor.error.is_none(), "{:?}", editor.error);

    open_program(&mut editor, ObjectId::new("settle").unwrap());
    click(&ctx, &mut editor, "Run in Viewport");
    let labels = frame(&ctx, &mut editor, vec![]);
    let heading = labels["Starting Scenario test"];
    assert!(editor.canvas.contains(heading));
    assert!(heading.y - editor.canvas.top() < 60.);
    assert!(labels.contains_key("Cancel preparation"));
    assert!(!crate::viewport::bodies(&editor).is_empty());
    until(&mut editor, |editor| {
        editor.scenarios.snapshot.as_ref().unwrap().phase == Phase::Finished
    });
    assert!(!visual_active(&editor));
    assert!(results_showing(&editor));
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("src/lib.rs:2:1"), "{:?}", labels.keys());
    assert!(!labels.contains_key("Starting Scenario test"));
}

#[test]
fn narrow_scenario_task_keeps_run_and_export_actions_reachable_with_large_diagnostics() {
    use crate::ui_qualification::frame_size;
    let (_folder, mut editor) = editor();
    open_program(&mut editor, ObjectId::new("settle").unwrap());
    let ctx = context();
    let size = egui::vec2(1024., 640.);
    for _ in 0..3 {
        frame_size(&ctx, &mut editor, vec![], size);
    }
    let labels = frame_size(&ctx, &mut editor, vec![], size);
    for label in [
        "Run in Background",
        "Run in Viewport",
        "Open Code…",
        "Configure test…",
    ] {
        let at = labels[label];
        assert!(
            at.x > 0. && at.x < size.x && at.y > 0. && at.y < size.y,
            "{label}: {at:?}"
        );
    }
    editor.scenarios.snapshot = Some(Snapshot {
        revision: 1,
        phase: Phase::Finished,
        owner: editor.session.as_ref().unwrap().entry.clone(),
        target: Arc::new(Target::Scenario { seeds: vec![] }),
        case: None,
        seed: None,
        assertions: 0,
        program_inputs: None,
        folder_failures: Default::default(),
        state: Default::default(),
        results: Some(std::sync::Arc::new(crate::scenario::BatchReport {
            schema: 1,
            preparation_error: Some("Compiler diagnostic\n".repeat(2000)),
            preparation_ms: 0.,
            builds: Default::default(),
            cancelled: false,
            not_run: vec![],
            results: vec![],
        })),
    });
    let run = frame_size(&ctx, &mut editor, vec![], size);
    assert!(run.contains_key("View test results"));
    open_suite(&mut editor).unwrap();
    let folder = frame_size(&ctx, &mut editor, vec![], size);
    assert!(folder.contains_key("Run Folder Tests"));
    assert!(!folder.contains_key("View test results"));
    assert!(
        !folder
            .keys()
            .any(|label| label.contains("Preparation failed"))
    );
    editor.scenarios.open = false;
    open_results(&mut editor);
    for _ in 0..3 {
        frame_size(&ctx, &mut editor, vec![], size);
    }
    let labels = frame_size(&ctx, &mut editor, vec![], size);
    let at = labels["Export report…"];
    assert!(
        at.x > 0. && at.x < size.x && at.y > 0. && at.y < size.y,
        "Export is inaccessible: {at:?}"
    );
}

#[test]
fn preparing_scenario_header_shows_authored_scene_and_subject() {
    let (_folder, mut editor) = editor();
    let name = "The indicator follows the physical button";
    editor.apply(&[Edit::RenameRoot(name.into())]).unwrap();
    editor.scenarios.snapshot = Some(Snapshot {
        revision: 1,
        phase: Phase::Preparing,
        owner: editor.active.clone().unwrap(),
        target: Arc::new(Target::Scenario { seeds: vec![7] }),
        case: None,
        seed: None,
        assertions: 0,
        state: crate::run::Readout::default(),
        program_inputs: None,
        folder_failures: Default::default(),
        results: None,
    });
    editor.scenarios.visual = true;
    let ctx = context();
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("Scene · Cube drop world"));
    assert!(labels.contains_key("System under test · Cube"));
    assert!(!labels.contains_key("Read-only capture"));
    assert!(!labels.contains_key("Simulation · Scenario test"));
    let title = format!("Scenario test · {name}");
    for width in [1024., 1280., 1440.] {
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 640.),
                )),
                ..Default::default()
            },
            |ui| {
                crate::workbench::show(
                    ui.ctx(),
                    &mut editor,
                    &mut bevy_egui::EguiClipboard::default(),
                )
            },
        );
        let (shape, clip) = output
            .shapes
            .iter()
            .find_map(|paint| match &paint.shape {
                egui::Shape::Text(text) if text.galley.text() == title => {
                    Some((text, paint.clip_rect))
                }
                _ => None,
            })
            .expect("visible Scenario title");
        assert!(
            !shape.galley.elided && clip.contains_rect(shape.visual_bounding_rect()),
            "Scenario title clipped at {width} points"
        );
        output.drop_without_applying_deltas();
    }
}

#[test]
fn completed_capture_frames_clipped_geometry_and_respects_user_camera() {
    use phoxal::model::identity::RunGeneration;

    let (_folder, mut editor) = editor();
    let prepared = capture_simulation(editor.active.as_ref().unwrap());
    let simulation = crate::run::Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
    editor.scenarios.snapshot = Some(Snapshot {
        revision: 1,
        phase: Phase::Finished,
        owner: editor.active.clone().unwrap(),
        target: Arc::new(Target::Scenario { seeds: vec![7] }),
        case: None,
        seed: Some(7),
        assertions: 0,
        program_inputs: None,
        folder_failures: Default::default(),
        state: crate::run::Readout {
            prepared: Some(prepared),
            observation: Some(Arc::new(simulation.observation())),
            ..Default::default()
        },
        results: None,
    });
    editor.scenarios.visual = true;
    frame(&context(), &mut editor, vec![]);
    editor.view.orthographic = true;
    crate::viewport::fit_all(&mut editor);
    let bounds = |editor: &Editor| {
        crate::viewport::projected_bounds(editor, &crate::viewport::bodies(editor)[0]).unwrap()
    };
    editor.scenarios.automatic_view = Some(editor.view.clone());
    editor.view.pan(
        egui::vec2(editor.canvas.right() - bounds(&editor).center().x, 0.),
        editor.canvas.height(),
    );
    let clipped = bounds(&editor);
    assert!(editor.canvas.intersects(clipped) && !editor.canvas.contains_rect(clipped));
    let user_view = editor.view.clone();
    frame_completed_capture(&mut editor);
    assert!(editor.view == user_view);

    editor.scenarios.automatic_view = Some(editor.view.clone());
    frame_completed_capture(&mut editor);
    let available = crate::workbench::design_overlay::frame_rect(&editor);
    assert!(available.contains_rect(bounds(&editor)));
}

#[test]
fn captured_view_starts_unselected_and_clears_stale_or_empty_picks() {
    use phoxal::model::identity::{InstanceId, RunGeneration};

    let (folder, mut editor) = editor();
    let path = folder.path().join("scenario.xml");
    let prepared = capture_simulation(&path);
    let simulation = crate::run::Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
    let observation = Arc::new(simulation.observation());
    let solid = observation.poses.keys().next().unwrap().clone();
    editor.scenarios.snapshot = Some(crate::scenario::task::Snapshot {
        revision: 1,
        phase: Phase::Paused,
        owner: editor.active.clone().unwrap(),
        target: Arc::new(Target::Scenario { seeds: vec![] }),
        case: None,
        seed: Some(7),
        assertions: 0,
        program_inputs: None,
        folder_failures: Default::default(),
        state: crate::run::Readout {
            mode: crate::run::Mode::Paused,
            resetting: false,
            prepared: Some(prepared),
            observation: Some(observation.clone()),
            error: None,
            pacing: crate::run::Pacing::Realtime,
        },
        results: None,
    });
    editor.scenarios.visual = true;
    let ctx = context();
    frame(&ctx, &mut editor, vec![]);
    crate::viewport::fit_all(&mut editor);
    frame(&ctx, &mut editor, vec![]);
    assert!(editor.scenarios.inspector.selection.is_none());
    assert_eq!(crate::viewport::captured_ground(&editor), Some(true));
    assert!(
        !editor
            .view
            .grid_visible(crate::viewport::captured_ground(&editor))
    );

    let click_canvas = |editor: &mut Editor, at: egui::Pos2| {
        frame(&ctx, editor, vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            frame(
                &ctx,
                editor,
                vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        frame(&ctx, editor, vec![]);
    };
    let pose = observation.poses[&solid];
    let center =
        crate::workbench::spatial::project(&editor, bevy::math::DVec3::from_array(pose.position))
            .unwrap();
    assert_eq!(
        crate::viewport::surface(&editor, center).unwrap().body,
        solid
    );
    click_canvas(&mut editor, center);
    let selection = crate::run_ui::Selection::Solid(solid);
    assert_eq!(
        editor.scenarios.inspector.selection.as_ref(),
        Some(&selection)
    );
    editor.scenarios.snapshot.as_mut().unwrap().phase = Phase::Finished;
    frame(&ctx, &mut editor, vec![]);
    assert_eq!(
        editor.scenarios.inspector.selection.as_ref(),
        Some(&selection)
    );

    let empty = editor.canvas.left_bottom() + egui::vec2(24., -30.);
    assert!(crate::viewport::surface(&editor, empty).is_none());
    click_canvas(&mut editor, empty);
    assert!(editor.scenarios.inspector.selection.is_none());
    editor.scenarios.inspector.selection = Some(crate::run_ui::Selection::Occurrence(vec![
        InstanceId::new("stale_placement").unwrap(),
    ]));
    frame(&ctx, &mut editor, vec![]);
    assert!(editor.scenarios.inspector.selection.is_none());
}

#[test]
fn captured_hierarchy_keeps_reused_solid_selection_distinct_and_reveals_viewport_picks() {
    use phoxal::model::identity::{InstanceId, RunGeneration};
    use std::sync::Arc;
    let folder = crate::scenario::qualification::fixture();
    let path = folder.path().join("scenario.xml");
    let authored = std::fs::read_to_string(&path).unwrap();
    let long_name = "Scenario capture with a long authored name ".repeat(12);
    let named = authored.replacen(
        "name=\"Scenario basics\"",
        &format!("name=\"{long_name}\""),
        1,
    );
    assert_ne!(named, authored);
    std::fs::write(&path, named).unwrap();
    let scene_path = folder.path().join("environment.scene.xml");
    let scene = std::fs::read_to_string(&scene_path).unwrap()
        .replacen("name=\"Cube drop world\"", "name=\"Forward driving and long-range camera verification scene\"", 1)
        .replace("</scene>", r#"<include id="cube2" ownership="owned" path="system.xml" position="1 0 0.6" placement="free"/>
</scene>"#);
    std::fs::write(scene_path, scene).unwrap();
    let prepared = capture_simulation(&path);
    assert_eq!(
        prepared
            .graph
            .scope_name(&[InstanceId::new("cube").unwrap()]),
        "Cube"
    );
    let physical = crate::run::Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
    let observation = Arc::new(physical.observation());
    let identity = observation.identity.clone();
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(&path).unwrap());
    let source = editor.document().unwrap().source().to_owned();
    editor.scenarios.snapshot = Some(crate::scenario::task::Snapshot {
        revision: 1,
        phase: Phase::Paused,
        owner: editor.active.clone().unwrap(),
        target: Arc::new(Target::Scenario { seeds: vec![] }),
        case: Some("projection".into()),
        seed: Some(7),
        assertions: 0,
        program_inputs: None,
        folder_failures: Default::default(),
        state: crate::run::Readout {
            mode: crate::run::Mode::Paused,
            resetting: false,
            prepared: Some(prepared),
            observation: Some(observation.clone()),
            error: None,
            pacing: crate::run::Pacing::Realtime,
        },
        results: None,
    });
    editor.scenarios.visual = true;
    let ctx = context();
    // Long captured names must not grow the header or move critical controls out of view.
    editor.scenarios.snapshot.as_mut().unwrap().case = Some("long_scenario_name_".repeat(20));
    for width in [1440., 1280., 1024.] {
        use crate::ui_qualification::frame_size;
        let size = egui::vec2(width, 720.);
        for _ in 0..3 {
            frame_size(&ctx, &mut editor, vec![], size);
        }
        let labels = frame_size(&ctx, &mut editor, vec![], size);
        let context =
            egui::containers::panel::PanelState::load(&ctx, egui::Id::new("workbench-command-bar"))
                .unwrap()
                .outer_rect;
        assert!(
            (context.height() - 56.).abs() <= 1.
                && (editor.canvas.top() - context.bottom()).abs() <= 1.,
            "Test context or viewport commands grew: {context:?}, {:?}",
            editor.canvas
        );
        let structure = crate::ui_qualification::structure_rect(&ctx);
        let clear = crate::workbench::design_overlay::frame_rect(&editor);
        assert!(structure.right() <= editor.canvas.left() + 1.);
        assert!(structure.contains(labels["Hide Browser"]));
        assert!(structure.contains(labels["Cube"]));
        assert!(!labels.contains_key("cube"));
        assert!(clear.left() >= structure.right() - 1.);
        for label in [
            "Return to setup",
            "Read-only capture",
            "Test capture details",
        ] {
            let at = labels[label];
            assert!(context.contains(at), "{label}: {at:?}, {context:?}");
        }
        let painted = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            },
            |ui| {
                crate::workbench::show(
                    ui.ctx(),
                    &mut editor,
                    &mut bevy_egui::EguiClipboard::default(),
                )
            },
        );
        let tree = &painted
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes;
        let text = |node: &egui::accesskit::Node| {
            node.label()
                .filter(|label| !label.is_empty())
                .or_else(|| node.value())
                .map(str::to_owned)
        };
        let capture_status = tree
            .iter()
            .find_map(|(_, node)| {
                (text(node).as_deref() == Some("Read-only capture"))
                    .then(|| node.bounds())
                    .flatten()
            })
            .expect("visible capture status")
            .x0;
        for (_, node) in tree {
            if let Some(label) = text(node)
                && (label.starts_with("Scenario test ·")
                    || label.starts_with("Scene ·")
                    || label.starts_with("System under test"))
                && let Some(bounds) = node.bounds()
                && context.y_range().contains(bounds.y0 as f32)
            {
                assert!(
                    bounds.x1 < capture_status,
                    "{label} overlaps capture status at {width} points"
                );
            }
        }
        painted.drop_without_applying_deltas();
        assert!(!labels.contains_key("Setup") && !labels.contains_key("Play"));
        assert!(labels.contains_key("Read-only capture"));
        assert!(!labels.contains_key("Hardware"));
        assert!(labels.contains_key("Source valid"));
        assert!(labels.contains_key("Scene participants"));
        assert!(!labels.contains_key("scenario"));
        assert!(!labels.contains_key("Test capture"));
        assert!(!labels.contains_key("Read-only test view"));
        let paused = labels["Paused"];
        assert!(editor.canvas.x_range().contains(paused.x));
        assert!(paused.y > editor.canvas.bottom() && paused.y < size.y);
        assert!(!labels.contains_key("View results"));
    }
    click(&ctx, &mut editor, "Toggle Cube inspection");
    click(&ctx, &mut editor, "Toggle cube2 inspection");
    click(&ctx, &mut editor, "Toggle geometry inspection");
    click(&ctx, &mut editor, "body · cube2/geometry/body");
    let second = crate::assembly::Address {
        scope: vec![
            InstanceId::new("cube2").unwrap(),
            InstanceId::new("geometry").unwrap(),
        ],
        object: ObjectId::new("body").unwrap(),
    };
    assert_eq!(
        editor.scenarios.inspector.selection,
        Some(crate::run_ui::Selection::Solid(second.clone()))
    );
    assert_eq!(observation.poses[&second].position[0], 1.);
    // Keep capture details in Test context and camera actions with the viewport.
    let compact = egui::vec2(1280., 800.);
    for _ in 0..3 {
        crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], compact);
    }
    let output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, compact)),
            focused: true,
            ..Default::default()
        },
        |ui| {
            crate::workbench::show(
                ui.ctx(),
                &mut editor,
                &mut bevy_egui::EguiClipboard::default(),
            )
        },
    );
    let nodes = &output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes;
    let bounds = |label| {
        nodes.iter().find_map(|(_, node)| {
            (node.label().or_else(|| node.value()) == Some(label))
                .then(|| node.bounds())
                .flatten()
        })
    };
    let navigate = bounds("Navigate").unwrap();
    let details = bounds("Test capture details").unwrap();
    let frame_all = bounds("Frame all").unwrap();
    assert!(details.y1 <= navigate.y0 && details.y1 <= frame_all.y0);
    assert!(frame_all.x1 <= navigate.x0);
    let rail = egui::containers::panel::PanelState::load(&ctx, egui::Id::new("runtime-analysis"))
        .unwrap()
        .outer_rect;
    assert!(frame_all.x1 <= f64::from(rail.left()));
    assert!((editor.canvas.right() - rail.left()).abs() < 1.);
    assert!((rail.right() - compact.x).abs() < 1.);
    assert!(bounds("Read-only test view").is_none());
    output.drop_without_applying_deltas();
    let frame_key = |modifiers| {
        vec![egui::Event::Key {
            key: egui::Key::F,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }]
    };
    editor.view.distance = 50.;
    editor.view.pivot = [20., 20., 20.];
    frame(&ctx, &mut editor, frame_key(egui::Modifiers::NONE));
    assert!(
        editor.view.distance < 10.,
        "F must frame the selected captured Solid"
    );
    let selected_distance = editor.view.distance;
    let center = crate::workbench::spatial::project(
        &editor,
        bevy::math::DVec3::from_array(observation.poses[&second].position),
    )
    .unwrap();
    let clear = crate::workbench::design_overlay::frame_rect(&editor);
    assert!(center.distance(clear.center()) < 1.);
    frame(&ctx, &mut editor, frame_key(egui::Modifiers::SHIFT));
    assert!(
        editor.view.distance > selected_distance,
        "Shift+F must frame the full captured world"
    );
    assert_eq!(
        editor.scenarios.inspector.selection,
        Some(crate::run_ui::Selection::Solid(second.clone()))
    );
    for pose in observation.poses.values() {
        assert!(
            clear.contains(
                crate::workbench::spatial::project(
                    &editor,
                    bevy::math::DVec3::from_array(pose.position)
                )
                .unwrap()
            )
        );
    }
    click(&ctx, &mut editor, "Test capture details");
    let capture_details = frame(&ctx, &mut editor, vec![]);
    let capture_source = editor
        .scenarios
        .snapshot
        .as_ref()
        .unwrap()
        .captured_source()
        .unwrap();
    assert!(capture_details.contains_key("Captured Scenario source"));
    assert!(capture_details.contains_key(capture_source.to_string_lossy().as_ref()));
    let before = editor.view.clone();
    frame(&ctx, &mut editor, frame_key(egui::Modifiers::NONE));
    assert!(
        editor.view == before,
        "A focused popup owns camera keys first"
    );
    frame(
        &ctx,
        &mut editor,
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    let assert_expanded = |editor: &mut Editor, expanded| {
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1440., 900.),
                )),
                focused: true,
                ..Default::default()
            },
            |ui| crate::workbench::show(ui.ctx(), editor, &mut bevy_egui::EguiClipboard::default()),
        );
        let nodes = &output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes;
        let group = nodes
            .iter()
            .filter(|(_, node)| node.label() == Some("Toggle cube2 inspection"));
        let mut count = 0;
        for (_, node) in group {
            count += 1;
            assert_eq!(node.role(), egui::accesskit::Role::Button);
            assert_eq!(node.is_expanded(), Some(expanded));
            assert_eq!(node.toggled(), None);
            assert_eq!(node.is_selected(), None);
        }
        assert_eq!(
            count, 1,
            "The disclosure and selection have separate accessibility actions"
        );
        output.drop_without_applying_deltas();
    };
    assert_expanded(&mut editor, true);
    click(&ctx, &mut editor, "Toggle cube2 inspection");
    assert_expanded(&mut editor, false);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(!labels.contains_key("body · cube2/geometry/body"));
    assert_eq!(
        editor.scenarios.inspector.selection,
        Some(crate::run_ui::Selection::Solid(second.clone()))
    );
    // The existing viewport picker changes this same physical address; reveal, never retarget it.
    let first = crate::assembly::Address {
        scope: vec![
            InstanceId::new("cube").unwrap(),
            InstanceId::new("geometry").unwrap(),
        ],
        object: ObjectId::new("body").unwrap(),
    };
    editor.scenarios.inspector.selection = Some(crate::run_ui::Selection::Solid(first));
    frame(&ctx, &mut editor, vec![]);
    editor.scenarios.inspector.selection = Some(crate::run_ui::Selection::Solid(second.clone()));
    frame(&ctx, &mut editor, vec![]);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("body · cube2/geometry/body"));
    assert_eq!(
        editor.scenarios.inspector.selection,
        Some(crate::run_ui::Selection::Solid(second.clone()))
    );
    assert_eq!(editor.document().unwrap().source(), source);
    let retained = editor
        .scenarios
        .snapshot
        .as_ref()
        .unwrap()
        .state
        .observation
        .as_ref()
        .unwrap();
    assert!(Arc::ptr_eq(retained, &observation));
    assert_eq!(retained.identity, identity);
    assert_eq!(retained.time_ns, 0);
    assert!(
        editor.run.state.observation.is_none(),
        "inspecting a test must preserve the live simulation"
    );
    let escape = || {
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]
    };
    click(&ctx, &mut editor, "Test capture details");
    assert!(egui::Popup::is_any_open(&ctx));
    frame(&ctx, &mut editor, escape());
    assert!(!egui::Popup::is_any_open(&ctx));
    assert!(
        visual_active(&editor),
        "Dismissing details must not navigate away from its captured world"
    );
    editor.scenarios.error = Some("Step delivery diagnostic".into());
    click(&ctx, &mut editor, "Test issue");
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(
        labels.contains_key("Step delivery diagnostic"),
        "Command errors must be reachable before a final report exists"
    );
    frame(&ctx, &mut editor, escape());
    assert!(!results_showing(&editor));
    assert!(
        visual_active(&editor),
        "Closing results must not also return to authored source"
    );
    frame(&ctx, &mut editor, escape());
    assert!(visual_active(&editor));
    assert!(!editor.scenarios.inspector.open);
    frame(&ctx, &mut editor, escape());
    assert!(!visual_active(&editor));
    assert!(Arc::ptr_eq(
        editor
            .scenarios
            .snapshot
            .as_ref()
            .unwrap()
            .state
            .observation
            .as_ref()
            .unwrap(),
        &observation
    ));
    assert_eq!(editor.document().unwrap().source(), source);
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn result_case_selection_preserves_retained_world_and_narrow_drawer_actions() {
    use crate::ui_qualification::frame_size;
    use std::sync::Arc;
    let (_folder, mut editor) = editor();
    let source = editor.document().unwrap().source().to_owned();
    editor.scenarios.seed = "7,11".into();
    start(&mut editor, Some("settle".into()), false).unwrap();
    until(&mut editor, |editor| {
        editor
            .scenarios
            .snapshot
            .as_ref()
            .unwrap()
            .results
            .is_some()
    });
    let ctx = context();
    open_program(&mut editor, ObjectId::new("settle").unwrap());
    click(&ctx, &mut editor, "View test results");
    assert!(results_showing(&editor));
    assert!(
        !editor.scenarios.open,
        "Results replace the setup task instead of covering its actions"
    );
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("2 of 2 cases passed"));
    assert!(!labels.contains_key("2 cases"));
    assert!(!labels.contains_key("Current") && !labels.contains_key("Outdated"));
    click(&ctx, &mut editor, "settle · seed 11 · Passed");
    let check = editor.scenarios.freshness.as_mut().unwrap();
    check.job = None;
    check.changed = None;
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("Passed"));
    assert!(!labels.contains_key("Current") && !labels.contains_key("Outdated"));
    complete_freshness_check(&mut editor);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("Passed"));
    assert!(labels.contains_key("Current"));
    editor
        .apply(&[Edit::RenameRoot("Edited after test".into())])
        .unwrap();
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("Passed"));
    assert!(labels.contains_key("Outdated"));
    assert!(editor.session.as_mut().unwrap().undo().unwrap());
    editor.refresh().unwrap();
    dismiss_results(&mut editor);
    view_test(&mut editor).unwrap();
    let snapshot = editor.scenarios.snapshot.clone().unwrap();
    let retained = snapshot.state.observation.as_ref().unwrap().clone();
    let report = snapshot.results.as_ref().unwrap().clone();
    assert_eq!(snapshot.seed, Some(11));
    assert_eq!(report.results.len(), 2);
    let viewport_context = "Viewport · Displayed test capture · settle · Seed 11";
    open_results(&mut editor);
    click(&ctx, &mut editor, "Toggle geometry inspection");
    for (size, expected_height) in [
        (egui::vec2(1440., 900.), 248.),
        (egui::vec2(1280., 800.), 233.),
        (egui::vec2(1024., 640.), 208.),
    ] {
        for _ in 0..3 {
            frame_size(&ctx, &mut editor, vec![], size);
        }
        let labels = frame_size(&ctx, &mut editor, vec![], size);
        for name in ["Collapse results", "Export report…", "Maximize results"] {
            let point = labels[name];
            assert!(
                point.x > editor.canvas.left()
                    && point.x < size.x
                    && point.y > editor.canvas.bottom()
                    && point.y < size.y,
                "{name}: {point:?}, canvas {:?}",
                editor.canvas
            );
        }
        assert!(
            editor.canvas.height() > 160.,
            "Compact Results preserves the viewport at {size:?}"
        );
        let panel =
            egui::containers::panel::PanelState::load(&ctx, egui::Id::new("scenario-results"))
                .unwrap();
        let height = panel.outer_rect.height();
        assert!(
            (height - expected_height).abs() < 1.,
            "Results height at {size:?}: expected {expected_height}, got {height}"
        );
        assert!(!labels.contains_key(viewport_context));
        // Expanding a report must not shorten the independently useful captured hierarchy.
        let body = labels["body · cube/geometry/body"];
        assert!(ctx.viewport_rect().contains(body) && body.x < editor.canvas.left());
        let with_results = body;
        dismiss_results(&mut editor);
        let without = frame_size(&ctx, &mut editor, vec![], size);
        assert_eq!(without["body · cube/geometry/body"], with_results);
        open_results(&mut editor);
    }
    // Structure remains visible while selecting a different retained report.
    let size = egui::vec2(1024., 720.);
    for _ in 0..3 {
        frame_size(&ctx, &mut editor, vec![], size);
    }
    assert!(editor.canvas.left() - ctx.viewport_rect().left() >= 224.);
    assert!(!frame(&ctx, &mut editor, vec![]).contains_key(viewport_context));
    click(&ctx, &mut editor, "settle · seed 7 · Passed");
    assert!(frame(&ctx, &mut editor, vec![]).contains_key(viewport_context));
    click(&ctx, &mut editor, "settle · seed 11 · Passed");
    assert!(!frame(&ctx, &mut editor, vec![]).contains_key(viewport_context));
    let current = editor.scenarios.snapshot.as_ref().unwrap();
    assert!(Arc::ptr_eq(current.results.as_ref().unwrap(), &report));
    assert!(Arc::ptr_eq(
        current.state.observation.as_ref().unwrap(),
        &retained
    ));
    assert_eq!(editor.document().unwrap().source(), source);
    assert!(editor.run.state.observation.is_none());
    return_to_scene(&mut editor);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(!labels.contains_key(viewport_context));
    frame(&ctx, &mut editor, vec![]);
    let before = editor.canvas.height();
    assert!(
        before > 160.,
        "Split must keep a usable viewport, got {before}"
    );
    click(&ctx, &mut editor, "Collapse results");
    frame(&ctx, &mut editor, vec![]);
    assert!(results_showing(&editor));
    assert!(!results_expanded(&editor));
    assert!(editor.canvas.height() > before);

    let mut faulted = (*report).clone();
    faulted.results[1].status = crate::scenario::Status::Faulted;
    faulted.results[1].detail = "The Scenario exceeded its execution budget".into();
    editor.scenarios.snapshot.as_mut().unwrap().results = Some(Arc::new(faulted));
    results::present_latest_results(&mut editor);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(
        labels["The Scenario exceeded its execution budget"].y < labels["cube rests on Ground"].y
    );
    click(&ctx, &mut editor, "settle · seed 7 · Passed");
    open_results(&mut editor);
    assert!(
        !frame(&ctx, &mut editor, vec![])
            .contains_key("The Scenario exceeded its execution budget")
    );
}

#[test]
fn escape_cancels_a_scenario_reference_draft_without_navigating_or_changing_source() {
    let (_folder, mut editor) = editor();
    let before = editor.document().unwrap().digest();
    let active = editor.active.clone();
    let ctx = context();
    open_program(&mut editor, ObjectId::new("settle").unwrap());
    click(&ctx, &mut editor, "Configure test…");
    editor.scenarios.form.as_mut().unwrap().deadline = "pi /".into();
    let escape = |pressed| egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    click(&ctx, &mut editor, "Test deadline");
    let deadline = egui::Id::new("scenario-deadline");
    ctx.memory_mut(|memory| memory.request_focus(deadline));
    frame(&ctx, &mut editor, vec![]);
    assert!(ctx.memory(|memory| memory.has_focus(deadline)));

    frame(&ctx, &mut editor, vec![escape(true), escape(false)]);
    assert!(
        editor.scenarios.form.is_some(),
        "text-local Escape retains the task"
    );
    // The numeric field gets the first Escape. Move focus away before dismissing the task.
    ctx.memory_mut(|memory| {
        if let Some(field) = memory.focused() {
            memory.surrender_focus(field);
        }
    });
    frame(&ctx, &mut editor, vec![]);
    frame(&ctx, &mut editor, vec![escape(true), escape(false)]);
    assert!(
        editor.scenarios.form.is_none(),
        "Escape must dismiss the unfocused draft"
    );
    assert_eq!(editor.document().unwrap().digest(), before);
    assert_eq!(editor.active, active);
    assert!(
        editor.scenarios.open,
        "the underlying test task remains open"
    );
    assert!(editor.scenarios.task.is_none());
    assert!(editor.error.is_none());
}

#[test]
fn scenario_reference_fields_name_their_purpose_separately_from_authored_values() {
    let (_folder, mut editor) = editor();
    let before = editor.document().unwrap().digest();
    let ctx = context();
    open_program(&mut editor, ObjectId::new("settle").unwrap());
    click(&ctx, &mut editor, "Configure test…");
    assert!(!has_draft(&editor));
    for _ in 0..2 {
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280., 720.),
                )),
                focused: true,
                ..Default::default()
            },
            |ui| {
                crate::workbench::show(
                    ui.ctx(),
                    &mut editor,
                    &mut bevy_egui::EguiClipboard::default(),
                )
            },
        );
        let nodes = &output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes;
        let is_text_field = |expected| {
            nodes.iter().any(|(_, field)| {
                field.role() == egui::accesskit::Role::TextInput
                    && field.labelled_by().iter().any(|label| {
                        nodes
                            .iter()
                            .any(|(id, node)| id == label && node.value() == Some(expected))
                    })
            })
        };
        assert!(is_text_field(
            "Owned Cargo manifest (relative to the Scenario)"
        ));
        assert!(!is_text_field("Test ID"));
        output.drop_without_applying_deltas();
    }
    click(&ctx, &mut editor, "Cancel");
    assert!(editor.scenarios.form.is_none());
    assert_eq!(editor.document().unwrap().digest(), before);
    assert!(editor.scenarios.task.is_none());
}

#[test]
fn scenario_seed_input_has_a_persistent_accessible_label_without_editing_source() {
    let (_folder, mut editor) = editor();
    let before = editor.document().unwrap().digest();
    open_program(&mut editor, ObjectId::new("settle").unwrap());
    let ctx = context();
    frame(&ctx, &mut editor, vec![]);
    for (seed, preview) in [
        (
            "",
            Some("Use the saved seed for each test, or enter a list such as 4, 7."),
        ),
        ("abc,1", None),
        ("7", Some("1 run per test · Seed 7")),
        ("4, 7", Some("2 runs per test · One per seed")),
    ] {
        editor.scenarios.seed = seed.into();
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1440., 900.),
                )),
                focused: true,
                ..Default::default()
            },
            |ui| {
                crate::workbench::show(
                    ui.ctx(),
                    &mut editor,
                    &mut bevy_egui::EguiClipboard::default(),
                )
            },
        );
        let nodes = &output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes;
        let named = nodes.iter().any(|(_, field)| {
            field.role() == egui::accesskit::Role::TextInput
                && field.labelled_by().iter().any(|label| {
                    nodes.iter().any(|(id, node)| {
                        id == label && node.value() == Some("Random seeds (optional)")
                    })
                })
        });
        let run_buttons = ["Run in Viewport", "Run in Background"].map(|action| {
            nodes
                .iter()
                .find(|(_, node)| node.label() == Some(action))
                .map(|(_, node)| node.is_disabled())
        });
        let invalid = nodes.iter().any(|(_, node)| {
            node.value()
                == Some("Use whole numbers starting at 0, separated by commas. For example, 4, 7.")
        });
        let ready = nodes
            .iter()
            .any(|(_, node)| node.value() == Some("Ready to test"));
        let summary =
            preview.is_none_or(|text| nodes.iter().any(|(_, node)| node.value() == Some(text)));
        output.drop_without_applying_deltas();
        assert!(!ready);
        assert!(summary, "missing summary for {seed:?}");
        assert_eq!(run_buttons, [Some(seed == "abc,1"); 2], "seed {seed:?}");
        assert_eq!(invalid, seed == "abc,1");
        assert!(
            named,
            "the empty seed field must identify its purpose to assistive input"
        );
    }
    assert_eq!(editor.document().unwrap().digest(), before);
    assert!(editor.scenarios.task.is_none());
}

#[test]
fn scenario_opens_its_external_editor_without_leaving_the_current_test() {
    let (_folder, mut editor) = editor();
    editor.preferences.code_editor = None;
    let owner = editor.active.clone();
    let ctx = context();
    frame(&ctx, &mut editor, vec![]);
    click(&ctx, &mut editor, "Run Test…");
    click(&ctx, &mut editor, "Open Code…");
    assert!(crate::code_editor::busy(&editor));
    crate::code_editor::cancel(&mut editor);
    assert_eq!(editor.active, owner);
    assert!(!editor.dirty());
    assert!(
        editor
            .session
            .as_ref()
            .unwrap()
            .recovered_sources()
            .is_empty()
    );
}

#[test]
fn opening_the_test_dialog_makes_saving_explicit_and_close_keeps_the_draft() {
    let (folder, mut editor) = editor();
    let path = folder.path().join("scenario.xml");
    let before = std::fs::read(&path).unwrap();
    let ctx = context();
    editor
        .apply(&[Edit::RenameRoot("Edited room".into())])
        .unwrap();
    click(&ctx, &mut editor, "Run Test…");
    assert!(
        frame(&ctx, &mut editor, vec![])
            .contains_key("Running a test saves the changes in this room.")
    );
    click(&ctx, &mut editor, "Close");
    assert!(editor.source_dirty() && !editor.scenarios.open);
    assert_eq!(std::fs::read(path).unwrap(), before);
    assert!(editor.scenarios.task.is_none());
}

#[test]
fn test_runner_keeps_seed_input_without_an_execution_environment_selector() {
    let (_folder, mut editor) = editor();
    let id = ObjectId::new("settle").unwrap();
    let digest = editor.document().unwrap().digest();
    let ctx = context();
    let structure = frame(&ctx, &mut editor, vec![]);
    assert!(structure.contains_key("Test program"));
    open_program(&mut editor, id.clone());
    let controls = frame(&ctx, &mut editor, vec![]);
    assert!(controls.contains_key("Test program · settle"));
    assert!(controls.contains_key("Random seeds (optional)"));
    assert!(!controls.contains_key("Execution environment"));
    assert!(editor.scenarios.snapshot.is_none());
    assert_eq!(editor.document().unwrap().digest(), digest);
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn standalone_scenario_navigation_returns_to_the_parked_scene_run_after_cancellation() {
    let folder = crate::scenario::qualification::fixture();
    let scene = folder.path().join("scene.xml").canonicalize().unwrap();
    let scenario = folder.path().join("scenario.xml").canonicalize().unwrap();
    let capture = capture_simulation(&scene);
    let mut editor = crate::run::qualification_support::editor(capture);
    let original = editor
        .run
        .state
        .observation
        .as_ref()
        .unwrap()
        .identity
        .clone();
    let camera = editor.view.clone();
    let origin_mode = editor.run.state.mode;
    editor
        .open_in_tab(crate::app::Intent::Open(scenario))
        .unwrap();
    assert_eq!(editor.document_tabs().len(), 2);
    assert!(editor.run.state.prepared.is_none());
    start(&mut editor, Some("settle".into()), true).unwrap();
    let task = editor.scenarios.task.as_ref().unwrap();
    task.pause(true);
    until(&mut editor, |editor| {
        editor
            .scenarios
            .snapshot
            .as_ref()
            .is_some_and(|state| state.phase == Phase::Paused)
    });
    editor.scenarios.task.as_ref().unwrap().cancel();
    until(&mut editor, |editor| {
        editor
            .scenarios
            .snapshot
            .as_ref()
            .is_some_and(|state| state.phase == Phase::Finished)
    });
    return_to_scene(&mut editor);
    crate::workbench::activity::navigate_entity_history(&mut editor, false).unwrap();
    assert_eq!(editor.active.as_ref(), Some(&scene));
    assert!(editor.view == camera);
    assert_eq!(editor.run.state.mode, origin_mode);
    assert_eq!(
        editor.run.state.observation.as_ref().unwrap().identity,
        original
    );
}

#[test]
fn scenario_subject_and_peer_placement_edits_preserve_the_linked_scene() {
    use crate::source::{Definition, PlacementOverride, Pose};
    use phoxal::model::identity::InstanceId;

    let folder = crate::scenario::qualification::fixture();
    let environment = folder
        .path()
        .join("environment.scene.xml")
        .canonicalize()
        .unwrap();
    let scenario = folder.path().join("scenario.xml").canonicalize().unwrap();
    let free = crate::resolution::read_source(&folder.path().join("scene.xml")).unwrap();
    let mut peer = free.definition().children()[0].clone();
    peer.id = InstanceId::new("peer").unwrap();
    peer.pose.position[0] = -0.25;
    let old_scene = crate::resolution::read_source(&environment)
        .unwrap()
        .apply(&Edit::AddInclude(peer.clone()))
        .unwrap()
        .write();
    std::fs::write(&environment, &old_scene).unwrap();

    let mut editor = Editor::testing(crate::documents::DocumentSession::open(&scenario).unwrap());
    let cube = InstanceId::new("cube").unwrap();
    let pose = [0.25, 0., 0.6];
    let rename = [Edit::RenameRoot("Proof of source ownership".into())];
    editor.enter(&peer.id).unwrap();
    let system = editor.active.clone().unwrap();
    let original_system = editor.document().unwrap().digest();
    let member = editor.document().unwrap().definition().children()[0]
        .id
        .clone();
    assert!(!editor.editable());
    assert!(
        editor
            .apply(&rename)
            .unwrap_err()
            .contains("editable owning definition")
    );
    assert_eq!(editor.document().unwrap().digest(), original_system);
    editor.enter(&member).unwrap();
    let original_component = editor.document().unwrap().digest();
    assert!(!editor.editable());
    assert!(
        editor
            .apply(&rename)
            .unwrap_err()
            .contains("editable owning definition")
    );
    assert_eq!(editor.document().unwrap().digest(), original_component);
    assert!(!editor.source_dirty());
    assert!(editor.back());
    assert!(editor.back());
    editor.enter(&cube).unwrap();
    assert_eq!(editor.active.as_ref(), Some(&system));
    assert!(editor.editable());
    editor.apply(&rename).unwrap();
    assert!(editor.session.as_mut().unwrap().undo().unwrap());
    editor.refresh().unwrap();
    assert_eq!(editor.document().unwrap().digest(), original_system);
    assert!(editor.back());
    editor
        .apply(&[crate::scene_ui::participant_pose_edit(
            &editor,
            &ObjectId::new(cube.as_str()).unwrap(),
            Pose {
                position: pose,
                ..Pose::default()
            },
        )
        .unwrap()])
        .unwrap();
    assert!(editor.session.as_mut().unwrap().undo().unwrap());
    editor.refresh().unwrap();
    assert_eq!(
        editor.document().unwrap().definition().children()[0]
            .pose
            .position,
        [0., 0., 0.6]
    );
    assert_eq!(std::fs::read_to_string(&environment).unwrap(), old_scene);
    assert!(editor.session.as_mut().unwrap().redo().unwrap());
    editor.refresh().unwrap();
    editor
        .apply(&[Edit::SetPlacementOverride(PlacementOverride {
            occurrence: peer.id.clone(),
            pose: None,
            placement: Some(peer.placement.clone()),
            parameters: Default::default(),
        })])
        .unwrap();
    let moved = crate::scene_ui::participant_pose_edit(
        &editor,
        &ObjectId::new(peer.id.as_str()).unwrap(),
        Pose {
            position: [1., 0., 0.6],
            ..Pose::default()
        },
    )
    .unwrap();
    assert!(
        matches!(&moved, Edit::SetPlacementOverride(value) if value.placement.as_ref() == Some(&peer.placement))
    );
    editor.apply(&[moved]).unwrap();
    let authored = editor.document().unwrap();
    let Definition::Scenario(definition) = authored.definition() else {
        panic!()
    };
    let mut template = definition.template.clone().unwrap();
    template.step_ns = Some(12_000_000);
    editor.apply(&[Edit::SetTemplate(template)]).unwrap();
    editor.save().unwrap();
    let captured = capture_simulation(&scenario);
    assert_eq!(captured.environment.step_ns, 12_000_000);
    assert_eq!(
        captured.root.world.as_ref().unwrap().primary.as_ref(),
        Some(&cube)
    );
    assert_eq!(std::fs::read_to_string(&environment).unwrap(), old_scene);
    let changed = old_scene.replace("seed=\"7\"", "seed=\"13\"");
    assert_ne!(old_scene, changed);
    std::fs::write(&environment, &changed).unwrap();
    editor.session.as_mut().unwrap().refresh();
    editor.refresh().unwrap();
    assert_eq!(
        crate::run_ui::changed_dependencies(&editor, &captured),
        std::slice::from_ref(&environment)
    );
    assert_eq!(captured.environment.seed, 7);
    let updated = capture_simulation(&scenario);
    assert_eq!(updated.environment.seed, 13);
    assert_eq!(updated.environment.step_ns, 12_000_000);
    let position = |id| {
        updated
            .root
            .occurrences
            .iter()
            .find(|occurrence| occurrence.path.instances.as_slice() == std::slice::from_ref(id))
            .unwrap()
            .pose
            .position
    };
    assert_eq!(position(&cube), pose);
    assert_eq!(position(&peer.id), [1., 0., 0.6]);
    assert_eq!(std::fs::read_to_string(&environment).unwrap(), changed);
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn completed_wheel_test_exposes_checks_mount_and_run_again() {
    use crate::{run::Pacing, ui_qualification::frame_size};
    const EXAMPLE: &str = "examples/hardware-benches/ddsm115-wheel-bench";
    let folder = tempfile::tempdir().unwrap();
    crate::run::testing::copy_repository_paths(
        folder.path(),
        &[EXAMPLE, "library/components/motion-and-mechanics/ddsm115"],
    );
    let scenario = folder.path().join(EXAMPLE).join("scenario.xml");
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(&scenario).unwrap());
    let ctx = context();
    let source = editor.document().unwrap().digest();
    start(&mut editor, Some("spin_measure_coast".into()), true).unwrap();
    editor.scenarios.task.as_ref().unwrap().pacing(Pacing::Fast);
    until(&mut editor, |editor| {
        editor.scenarios.snapshot.as_ref().unwrap().phase == Phase::Finished
    });
    let snapshot = editor.scenarios.snapshot.clone().unwrap();
    assert!(snapshot.results.as_ref().unwrap().passed());
    assert!(
        !snapshot
            .state
            .prepared
            .as_ref()
            .unwrap()
            .powered
            .hosts
            .is_empty()
    );
    complete_freshness_check(&mut editor);
    assert_eq!(
        editor.scenarios.freshness.as_ref().unwrap().changed,
        Some(false)
    );
    let mut outcome = snapshot.results.as_deref().unwrap().clone();
    use crate::scenario::Status;
    for (status, label) in [
        (Status::Failed, "Failed"),
        (Status::TimedOut, "Timed out"),
        (Status::Faulted, "Faulted"),
        (Status::Unfinished, "Unfinished"),
        (Status::PreparationFailed, "Preparation failed"),
        (Status::Cancelled, "Cancelled"),
    ] {
        outcome.results[0].status = status;
        assert_eq!(test_outcome(&outcome).0, label);
    }
    let original = snapshot
        .state
        .observation
        .as_ref()
        .unwrap()
        .identity
        .clone();

    let size = egui::vec2(1024., 720.);
    for width in [1440., 1024., 800.] {
        let size = egui::vec2(width, 720.);
        for _ in 0..3 {
            frame_size(&ctx, &mut editor, vec![], size);
        }
        let labels = frame_size(&ctx, &mut editor, vec![], size);
        for label in ["Completed", "00:01.600", "Run again"] {
            let point = labels[label];
            assert!(editor.canvas.x_range().contains(point.x) && point.y > editor.canvas.bottom());
            assert!(point.y < size.y);
        }
        for label in [
            "Actual speed",
            "Realtime",
            "Test options",
            "Analyze run",
            "Watch in real time",
            "View results",
        ] {
            assert!(!labels.contains_key(label), "{label}");
        }
    }
    click(&ctx, &mut editor, "Expand results");
    let labels = frame_size(&ctx, &mut editor, vec![], size);
    assert!(labels.contains_key("Run again"));
    assert!(!labels.contains_key("1.600 s simulated"));
    click(&ctx, &mut editor, "Maximize results");
    let labels = frame_size(&ctx, &mut editor, vec![], size);
    for label in [
        "Passed · 5/5 checks",
        "Actuation spins the wheel",
        "Encoder wraps across successive wheel revolutions",
        "Fixed mounting joint holds the stator",
    ] {
        let at = labels[label];
        assert!(
            at.x > editor.canvas.left() && at.y > editor.canvas.bottom() && at.y < size.y,
            "{label}: {at:?}"
        );
    }
    assert!(!labels.contains_key(&original.run.to_string()));

    click(&ctx, &mut editor, "Restore results");
    click(&ctx, &mut editor, "Collapse results");
    assert!(results_showing(&editor));
    assert!(!results_expanded(&editor));
    for _ in 0..3 {
        frame_size(&ctx, &mut editor, vec![], size);
    }
    let transport =
        egui::containers::panel::PanelState::load(&ctx, egui::Id::new("scenario-transport"))
            .unwrap()
            .outer_rect;
    assert!((transport.left() - editor.canvas.left()).abs() < 1.);
    assert!((transport.right() - editor.canvas.right()).abs() < 1.);
    click(&ctx, &mut editor, "Toggle DDSM115 wheel inspection");
    click(&ctx, &mut editor, "Wheel rotation");
    let labels = frame(&ctx, &mut editor, vec![]);
    for label in ["Joint speed", "Encoder reading", "Driver logs"] {
        assert!(labels.contains_key(label), "{label}");
    }
    click(&ctx, &mut editor, "Toggle Wheel rotation Joint");
    click(&ctx, &mut editor, "Encoder");
    assert!(matches!(
        editor.scenarios.inspector.selection,
        Some(crate::run_ui::Selection::Encoder(_))
    ));
    assert!(editor.run.inspector.selection.is_none());
    click(&ctx, &mut editor, "Connections");
    click(&ctx, &mut editor, "Mounting joint");
    let before = editor.view.yaw;
    click(&ctx, &mut editor, "View from parent body");
    assert!((editor.view.yaw - before).abs() > 1.);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("Mounting joint · Attachment"));
    assert!(labels.contains_key("Anchor separation"));

    click(&ctx, &mut editor, "Run again");
    until(&mut editor, |editor| {
        editor.scenarios.snapshot.as_ref().unwrap().phase == Phase::Running
    });
    let repeat = editor.scenarios.snapshot.as_ref().unwrap();
    assert_eq!(repeat.seed, snapshot.seed);
    assert_eq!(repeat.state.pacing, Pacing::Realtime);
    assert_ne!(
        repeat.state.observation.as_ref().unwrap().identity.run,
        original.run
    );
    until(&mut editor, |editor| editor.scenarios.speed.ratio.is_some());
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.keys().any(|label| label.starts_with("00:")));
    assert!(labels.contains_key("Actual speed"));
    assert!(
        labels
            .keys()
            .filter_map(|label| label.strip_suffix('×'))
            .any(|ratio| ratio.parse::<f64>().is_ok()),
        "the visual test displays its measured real-time factor"
    );
    click(&ctx, &mut editor, "Pause");
    until(&mut editor, |editor| {
        editor.scenarios.snapshot.as_ref().unwrap().phase == Phase::Paused
    });
    assert!(editor.scenarios.speed.ratio.is_none());
    click(&ctx, &mut editor, "Realtime");
    click(&ctx, &mut editor, "Fast");
    until(&mut editor, |editor| {
        editor.scenarios.snapshot.as_ref().unwrap().state.pacing == Pacing::Fast
    });
    click(&ctx, &mut editor, "Cancel test");
    until(&mut editor, |editor| {
        editor.scenarios.snapshot.as_ref().unwrap().phase == Phase::Finished
    });
    assert!(
        editor
            .scenarios
            .snapshot
            .as_ref()
            .unwrap()
            .results
            .as_ref()
            .unwrap()
            .cancelled
    );
    assert_eq!(editor.document().unwrap().digest(), source);
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn run_again_uses_saved_source_and_preserves_previous_results_when_preparation_fails() {
    use crate::run::Pacing;
    let (folder, mut editor) = editor();
    let path = folder.path().join("tests/settle/src/lib.rs");
    let program = std::fs::read_to_string(&path).unwrap();
    let ctx = context();
    editor.scenarios.seed = "7,11".into();
    start(&mut editor, Some("settle".into()), true).unwrap();
    editor.scenarios.task.as_ref().unwrap().pacing(Pacing::Fast);
    until(&mut editor, |editor| {
        editor.scenarios.snapshot.as_ref().unwrap().phase == Phase::Finished
    });
    let retained = editor.scenarios.snapshot.as_ref().unwrap().clone();
    let capture = retained.state.prepared.unwrap();
    let report = retained.results.unwrap();
    let identity = retained.state.observation.unwrap().identity.clone();
    assert!(report.passed(), "{:?}", report.outcome());
    let outcome = "2 of 2 cases passed";
    assert!(frame(&ctx, &mut editor, vec![]).contains_key(outcome));

    click(&ctx, &mut editor, "Run again");
    click(&ctx, &mut editor, "Cancel preparation");
    until(&mut editor, |editor| editor.scenarios.replacement.is_none());
    let after_cancel = editor.scenarios.snapshot.as_ref().unwrap();
    assert_eq!(
        after_cancel.state.observation.as_ref().unwrap().identity,
        identity
    );
    assert!(Arc::ptr_eq(after_cancel.results.as_ref().unwrap(), &report));

    std::fs::write(&path, "this intentionally fails compilation").unwrap();
    complete_freshness_check(&mut editor);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key(outcome), "{:?}", labels.keys());
    assert!(labels.contains_key("Outdated"));
    click(&ctx, &mut editor, "Run updated test");
    until(&mut editor, |editor| {
        editor.scenarios.replacement.is_none() && editor.scenarios.error.is_some()
    });
    let after_failure = editor.scenarios.snapshot.as_ref().unwrap();
    assert_eq!(after_failure.phase, Phase::Finished);
    assert_eq!(
        after_failure.state.observation.as_ref().unwrap().identity,
        identity
    );
    assert!(std::sync::Arc::ptr_eq(
        after_failure.results.as_ref().unwrap(),
        &report
    ));
    assert!(frame(&ctx, &mut editor, vec![]).contains_key("Test issue"));

    std::fs::write(&path, program).unwrap();
    let cube = folder.path().join("system.xml");
    let next = std::fs::read_to_string(&cube)
        .unwrap()
        .replace("</system>", "<!-- updated capture --></system>");
    std::fs::write(cube, next).unwrap();
    click(&ctx, &mut editor, "Run updated test");
    until(&mut editor, |editor| editor.scenarios.replacement.is_none());
    editor.scenarios.task.as_ref().unwrap().pacing(Pacing::Fast);
    until(&mut editor, |editor| {
        editor.scenarios.snapshot.as_ref().unwrap().phase == Phase::Finished
    });
    let repeat = editor.scenarios.snapshot.as_ref().unwrap();
    assert_ne!(
        repeat.state.observation.as_ref().unwrap().identity.run,
        identity.run
    );
    assert_ne!(
        repeat.state.prepared.as_ref().unwrap().configuration,
        capture.configuration
    );
    assert_eq!(
        repeat
            .results
            .as_ref()
            .unwrap()
            .results
            .iter()
            .map(|report| report.seed)
            .collect::<Vec<_>>(),
        vec![7, 11]
    );
    assert!(editor.scenarios.error.is_none());
}
