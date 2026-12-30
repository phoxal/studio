//! Exercise the Scenario controls through egui input without opening a desktop window.
use std::fs;
use std::path::Path;

use bevy_egui::egui;
use serde_json::Value;

use crate::app::Editor;
use crate::documents::DocumentSession;
use crate::scenario;
use crate::ui_qualification::{click, context, frame};

use super::until;

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn scenario_pass() {
    run_scenario(0);
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn scenario_fail() {
    run_scenario(1);
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn scenario_fail_with_multiple_checks() {
    run_scenario(2);
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn scenario_current_result() {
    let fixture = scenario::qualification::fixture();
    let entry = fixture.path().join("scenario.xml");
    let support = fixture.path().join(".phoxal");
    fs::create_dir(&support).unwrap();
    fs::write(support.join("recordings"), "Previously saved data").unwrap();
    let session = DocumentSession::open(entry.clone()).unwrap();
    let mut editor = Editor::testing(session);
    let ctx = context();

    run_in_background(&ctx, &mut editor);
    click(&ctx, &mut editor, "Results");
    check_summary(&ctx, &mut editor, "Passed · 3/3 checks");

    fail_resting_height(fixture.path());
    run_in_background(&ctx, &mut editor);
    assert!(super::super::results_expanded(&editor));
    check_summary(&ctx, &mut editor, "1/3 checks failed");
    assert!(!support.join("scenario-history").exists());
    assert_eq!(fs::read_dir(&support).unwrap().count(), 1);
    assert_eq!(
        fs::read_to_string(support.join("recordings")).unwrap(),
        "Previously saved data"
    );

    drop(editor);
    let reopened = DocumentSession::open(entry).unwrap();
    let mut reopened = Editor::testing(reopened);
    assert!(!frame(&context(), &mut reopened, vec![]).contains_key("Results"));
}

fn run_scenario(failures: usize) {
    let fixture = scenario::qualification::fixture();
    if failures > 0 {
        let program = fixture.path().join("tests/settle/src/lib.rs");
        let source = fs::read_to_string(&program).unwrap();
        assert_eq!(source.matches("truth.contacts > 0").count(), 1);
        fs::write(
            program,
            source.replacen("truth.contacts > 0", "truth.contacts == 0", 1),
        )
        .unwrap();
    }
    if failures > 1 {
        fail_resting_height(fixture.path());
    }
    let session = DocumentSession::open(fixture.path().join("scenario.xml")).unwrap();
    let mut editor = Editor::testing(session);
    let ctx = context();
    run_in_background(&ctx, &mut editor);

    let status = if failures == 0 { "Passed" } else { "Failed" };
    assert_eq!(super::super::results_expanded(&editor), failures > 0);
    let room = frame(&ctx, &mut editor, vec![]);
    assert!(room.contains_key("Test results"));
    assert!(!room.contains_key("1/1 passed") && !room.contains_key("0/1 passed"));
    click(&ctx, &mut editor, "Run options");
    click(&ctx, &mut editor, "Run Folder Tests…");
    let folder = frame(&ctx, &mut editor, vec![]);
    assert!(folder.contains_key("Run Folder Tests"));
    for label in ["View test state", "View test results"] {
        assert!(!folder.contains_key(label));
    }
    click(&ctx, &mut editor, "Close");
    click(&ctx, &mut editor, "Run Test…");
    let notice = format!("Previous test · {status}");
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(
        labels.contains_key(&notice),
        "Expected {notice:?}, got {labels:?}"
    );

    click(&ctx, &mut editor, "Close");
    if failures == 0 {
        click(&ctx, &mut editor, "Results");
    }
    if failures > 0 {
        let labels = frame(&ctx, &mut editor, vec![]);
        let drawer =
            egui::containers::panel::PanelState::load(&ctx, egui::Id::new("scenario-results"))
                .unwrap()
                .outer_rect;
        assert!(drawer.contains(labels["cube contacts Ground"]));
    }
    click(&ctx, &mut editor, "Maximize results");
    let labels = frame(&ctx, &mut editor, vec![]);
    let summary = if failures == 0 {
        "Passed · 3/3 checks".into()
    } else {
        format!("{failures}/3 checks failed")
    };
    for label in [
        "Test results",
        &summary,
        "0.600 s simulated",
        "Export report…",
    ] {
        assert!(
            labels.contains_key(label),
            "Expected {label:?}, got {labels:?}"
        );
    }

    // The native panel supplies this path in the desktop workflow.
    let path = fixture.path().join("scenario-report.json");
    let report = editor
        .scenarios
        .snapshot
        .as_ref()
        .unwrap()
        .results
        .as_ref()
        .unwrap();
    scenario::export(report, &path).unwrap();
    let exported: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(exported["schema"], 1);
    assert_eq!(exported["preparation_error"], Value::Null);
    assert_eq!(exported["cancelled"], false);
    assert_eq!(exported["not_run"], serde_json::json!([]));
    let cases = exported["results"].as_array().unwrap();
    let [case] = cases.as_slice() else {
        panic!("Expected exactly one case, got {cases:?}");
    };
    assert_eq!(case["status"], status);
    assert_eq!(case["seed"], 7);
    assert_eq!(case["program_transport"], "linux_vm");
    assert_eq!(case["logical_duration_ns"], 600_000_000);
    let assertions = case["assertions"].as_array().unwrap();
    assert_eq!(assertions.len(), 3);
    for (entry, (name, passed)) in assertions.iter().zip([
        ("cube rests on Ground", failures < 2),
        ("cube contacts Ground", failures == 0),
        ("cube vertical speed settled", true),
    ]) {
        assert!(
            labels.contains_key(name),
            "The results drawer omitted {name:?}"
        );
        assert_eq!(entry["assertion"]["name"], name);
        assert_eq!(entry["assertion"]["passed"], passed, "{name}");
    }
    let first = labels["cube rests on Ground"].y;
    let second = labels["cube contacts Ground"].y;
    let third = labels["cube vertical speed settled"].y;
    if failures == 1 {
        assert!(second < first && first < third);
    } else {
        assert!(first < second && second < third);
    }
}

fn fail_resting_height(fixture: &Path) {
    let program = fixture.join("tests/settle/src/lib.rs");
    let source = fs::read_to_string(&program).unwrap();
    let expected_height = "truth.position_m[2] - 0.05";
    assert_eq!(source.matches(expected_height).count(), 1);
    fs::write(
        &program,
        source.replacen(expected_height, "truth.position_m[2] - 0.50", 1),
    )
    .unwrap();
}

fn run_in_background(ctx: &egui::Context, editor: &mut Editor) {
    click(ctx, editor, "Run Test…");
    click(ctx, editor, "Run in Background");
    assert!(!editor.scenarios.open);
    until(editor, |editor| {
        editor
            .scenarios
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.results.is_some())
    });
}

fn check_summary(ctx: &egui::Context, editor: &mut Editor, summary: &str) {
    let labels = frame(ctx, editor, vec![]);
    assert!(
        labels.contains_key(summary),
        "Expected {summary:?}, got {labels:?}"
    );
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn captured_driver_logs_reopen_exact_occurrence_and_restore_the_test() {
    use crate::workbench::captured_driver::Destination;
    use std::sync::Arc;

    let folder = tempfile::tempdir().unwrap();
    let rover = crate::run::testing::copy_rover(folder.path());
    let scenario = rover.join("scenario.xml");
    let simulation = rover.join("components/drive/driver/simulation/src/lib.rs");
    let source = fs::read_to_string(&simulation).unwrap();
    let signature = "fn tick(&mut self, context: &mut Context<'_>) -> Result<(), Error> {";
    assert!(source.contains(signature));
    fs::write(
        simulation,
        source.replacen(
            signature,
            &format!(
                "{signature}\nif context.now_ns() % 100_000_000 == 0 {{ context.log(phoxal::driver::Level::Warning, \"Wheel feedback captured\")?; }}"
            ),
            1,
        ),
    )
    .unwrap();

    let test = rover.join("tests/drive/src/lib.rs");
    let source = fs::read_to_string(&test).unwrap();
    let threshold = "truth.position_m[0] - initial > 0.15";
    assert!(source.contains(threshold));
    fs::write(
        &test,
        source.replacen(threshold, "truth.position_m[0] - initial > 1.5", 1),
    )
    .unwrap();
    let mut editor = Editor::testing(DocumentSession::open(&scenario).unwrap());
    editor.scenarios.seed = "7".into();
    super::super::start(&mut editor, Some("drive".into()), true).unwrap();
    editor
        .scenarios
        .task
        .as_ref()
        .unwrap()
        .pacing(crate::run::Pacing::Fast);
    until(&mut editor, |editor| {
        super::super::results::selected_report(editor).is_some()
    });
    let report = super::super::results::selected_report(&editor)
        .unwrap()
        .clone();
    let [case] = report.results.as_slice() else {
        panic!(
            "Expected one captured result, got {:?}",
            report.preparation_error
        );
    };
    assert_eq!(case.status, scenario::Status::Failed, "{}", case.detail);
    assert_eq!(case.seed, 7);
    let left = case
        .logs
        .iter()
        .find(|log| log.scope == ["rover", "left"])
        .unwrap();
    let right = case
        .logs
        .iter()
        .find(|log| log.scope == ["rover", "right"])
        .unwrap();
    assert_eq!(left.source, right.source);
    assert_eq!(left.definition, right.definition);
    let mut unavailable = case.clone();
    unavailable.source_revisions.clear();
    assert!(Destination::for_log(&editor, &unavailable, right).is_err());
    let mut stale = right.clone();
    stale.scope[1] = "unknown-wheel".into();
    assert!(Destination::for_log(&editor, case, &stale).is_err());

    let ctx = context();
    assert!(super::super::results_expanded(&editor));
    click(&ctx, &mut editor, "Driver logs");
    let compact =
        crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], egui::vec2(1024., 640.));
    for label in [
        "Driver occurrence",
        "Search captured Driver logs",
        "Severity",
        "Open Driver in Wiring",
        "Wheel feedback captured",
    ] {
        assert!(compact.contains_key(label), "missing {label}");
    }
    let drawer = egui::containers::panel::PanelState::load(&ctx, egui::Id::new("scenario-results"))
        .unwrap()
        .outer_rect;
    assert!(drawer.contains(compact["Open Driver in Wiring"]));

    click(&ctx, &mut editor, "Driver occurrence");
    let output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(ctx.viewport_rect()),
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
    let right_choice = output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find_map(|(id, node)| {
            (node.role() == egui::accesskit::Role::MenuItemRadio
                && node.label() == Some("rover/right"))
            .then_some(*id)
        })
        .expect("the Driver occurrence menu has a right wheel choice");
    output.drop_without_applying_deltas();
    frame(
        &ctx,
        &mut editor,
        vec![egui::Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                action: egui::accesskit::Action::Click,
                target_node: right_choice,
                target_tree: egui::accesskit::TreeId::ROOT,
                data: None,
            },
        )],
    );
    let right_count = case
        .logs
        .iter()
        .filter(|log| log.scope == right.scope)
        .count();
    let filtered = format!("{right_count} of {} messages match", case.logs.len());
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(
        labels.contains_key(&filtered),
        "expected {filtered}, got {labels:?}"
    );
    editor.view.yaw = 0.79;
    let camera = editor.view.clone();
    let source = fs::read(&right.source).unwrap();

    click(&ctx, &mut editor, "Open Driver in Wiring");
    assert_eq!(editor.occurrence[0].as_str(), "rover");
    let devices = frame(&ctx, &mut editor, vec![]);
    assert_eq!(editor.selected().map(|id| id.as_str()), Some("right"));
    for label in [
        "Diagnostics",
        "right",
        "Open Code…",
        "motion.right → Rover / right · drive",
    ] {
        assert!(
            devices.contains_key(label),
            "missing {label} in {devices:?}"
        );
    }
    assert!(!super::super::visual_active(&editor));

    click(&ctx, &mut editor, "Back in navigation");
    assert!(editor.occurrence.is_empty());
    assert!(super::super::visual_active(&editor));
    assert!(editor.view == camera);
    assert!(Arc::ptr_eq(
        &report,
        super::super::results::selected_report(&editor).unwrap(),
    ));
    assert!(frame(&ctx, &mut editor, vec![]).contains_key(&filtered));
    assert!(!editor.source_dirty());
    assert_eq!(fs::read(&right.source).unwrap(), source);
}
