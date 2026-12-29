use super::*;
fn fixture() -> (tempfile::TempDir, Editor, egui::Context) {
    let dir = tempfile::tempdir().unwrap();
    let uid = phoxal::model::identity::DefinitionUid::from_bytes([230; 16]).unwrap();
    std::fs::write(
        dir.path().join("project.xml"),
        format!(r#"<project schema="1" uid="{uid}" name="Console project" entry="component.xml"><definition path="component.xml"/></project>"#),
    ).unwrap();
    std::fs::write(dir.path().join("component.xml"), r#"<component schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Console review"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/></component>"#).unwrap();
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(dir.path()).unwrap());
    editor.console = true;
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    (dir, editor, ctx)
}
fn frame(ctx: &egui::Context, editor: &mut Editor, events: Vec<egui::Event>) -> Vec<String> {
    let out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280., 900.),
            )),
            focused: true,
            events,
            ..Default::default()
        },
        |ui| show(ui.ctx(), editor, &mut bevy_egui::EguiClipboard::default()),
    );
    let labels = out
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .filter_map(|(_, node)| node.label().map(str::to_owned))
        .collect();
    out.drop_without_applying_deltas();
    labels
}
#[test]
fn console_restores_approved_search_filters_and_actions() {
    let (_dir, mut editor, ctx) = fixture();
    editor.console_view.show_all();
    frame(&ctx, &mut editor, vec![]);
    let labels = frame(&ctx, &mut editor, vec![]);
    for name in [
        "Filter messages",
        "Messages",
        "Errors",
        "Warnings",
        "Editor messages",
        "Collapse duplicates",
        "Clear",
    ] {
        assert!(
            labels.iter().any(|s| s == name),
            "missing {name}: {labels:?}"
        );
    }
}

#[test]
fn severity_badges_filter_current_issues_and_clearing_history_preserves_them() {
    use crate::ui_qualification::{click, frame};
    use tracing_subscriber::prelude::*;

    let (_dir, mut editor, ctx) = fixture();
    let authored = editor.document().unwrap().digest();
    editor.console = false;
    let log = crate::diagnostics::Log::default();
    let dispatch = tracing::Dispatch::new(tracing_subscriber::registry().with(log.layer()));
    editor.console_view.log = log.clone();
    let current = "Invalid GLB header";
    let warning = "Check the authored mechanism";
    let retained = "Previous simulation disconnected";
    for _ in 0..3 {
        editor.assets.errors.push(crate::assets::LoadFailure {
            location: editor.active.clone(),
            message: current.into(),
        });
    }
    editor.graph.as_mut().unwrap().issues.push(warning.into());

    tracing::dispatcher::with_default(&dispatch, || {
        tracing::warn!(target: "runtime", "{retained}");
        let labels = frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("Show 1 current error"));
        assert!(labels.contains_key("Show 1 current warning"));
        assert!(!labels.contains_key("3 model import errors"));
        assert!(!labels.contains_key("Current issues"));

        click(&ctx, &mut editor, "Show 1 current error");
        let issues = frame(&ctx, &mut editor, vec![]);
        assert!(issues.contains_key("Current issues"));
        assert!(issues.contains_key("Errors only"));
        assert!(issues.contains_key(current), "{issues:?}");
        assert!(
            issues
                .keys()
                .any(|label| label.ends_with("3 models affected")),
            "{issues:?}"
        );
        assert!(!issues.contains_key(warning));
        assert!(!issues.contains_key(retained));
        assert!(!issues.contains_key("Clear"));

        click(&ctx, &mut editor, "Show 1 current warning");
        let issues = frame(&ctx, &mut editor, vec![]);
        assert!(issues.contains_key(warning));
        assert!(!issues.contains_key(current));
        click(&ctx, &mut editor, "Show all severities");
        let issues = frame(&ctx, &mut editor, vec![]);
        assert!(issues.contains_key(current) && issues.contains_key(warning));

        click(&ctx, &mut editor, "All messages");
        let messages = frame(&ctx, &mut editor, vec![]);
        assert!(messages.contains_key(retained), "{messages:?}");
        assert!(messages.contains_key("Filter messages"));
        click(&ctx, &mut editor, "Clear");
        assert!(log.messages().is_empty());

        click(&ctx, &mut editor, "Show 1 current error");
        let issues = frame(&ctx, &mut editor, vec![]);
        assert!(issues.contains_key(current), "{issues:?}");
        assert!(!issues.contains_key(retained));
        assert_eq!(editor.document().unwrap().digest(), authored);
        editor.assets.errors.clear();
        let recovered = frame(&ctx, &mut editor, vec![]);
        assert!(!recovered.contains_key("Show 1 current error"));
        assert!(recovered.contains_key("Show 1 current warning"));
    });
}

#[test]
fn console_resize_survives_release_close_reopen_and_a_new_context() {
    let (_dir, mut editor, ctx) = fixture();
    for _ in 0..3 {
        frame(&ctx, &mut editor, vec![]);
    }
    let panel_rect = |ctx: &egui::Context, name: &str| {
        egui::containers::panel::PanelState::load(ctx, egui::Id::new(name))
            .unwrap()
            .outer_rect
    };
    crate::ui_qualification::click(&ctx, &mut editor, "Show Project");
    frame(&ctx, &mut editor, vec![]);
    let rect = panel_rect(&ctx, "app-console");
    assert_eq!(rect.x_range(), ctx.viewport_rect().x_range());
    assert!((rect.top() - panel_rect(&ctx, "project-explorer").bottom()).abs() < 1.);
    assert!((rect.bottom() - panel_rect(&ctx, "workbench-status").top()).abs() < 1.);
    let at = rect.center_top();
    let end = at - egui::vec2(0., 160.);
    let pointer = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(
        &ctx,
        &mut editor,
        vec![
            egui::Event::PointerMoved(at),
            pointer(at, true),
            egui::Event::PointerMoved(end),
            pointer(end, false),
        ],
    );
    for _ in 0..3 {
        frame(&ctx, &mut editor, vec![]);
    }
    let height = editor.preferences.console_height;
    assert!(
        height > rect.height() + 100.,
        "resize returned to {height} from {}",
        rect.height()
    );
    editor.console = false;
    frame(&ctx, &mut editor, vec![]);
    editor.console = true;
    frame(&ctx, &mut editor, vec![]);
    assert!((panel_rect(&ctx, "app-console").height() - height).abs() < 2.);
    let other = egui::Context::default();
    crate::ui::install(&other);
    other.enable_accesskit();
    for _ in 0..3 {
        frame(&other, &mut editor, vec![]);
    }
    assert!((panel_rect(&other, "app-console").height() - height).abs() < 2.);
}
