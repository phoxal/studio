use super::*;
fn fixture() -> (tempfile::TempDir, Editor, egui::Context) {
    let dir = tempfile::tempdir().unwrap();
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
fn status_opens_current_problems_and_clearing_logs_leaves_them_available() {
    use crate::ui_qualification::{click, frame};
    use tracing_subscriber::prelude::*;

    let (_dir, mut editor, ctx) = fixture();
    let authored = editor.document().unwrap().digest();
    editor.console = false;
    let log = crate::diagnostics::Log::default();
    let dispatch = tracing::Dispatch::new(tracing_subscriber::registry().with(log.layer()));
    editor.console_view.log = log.clone();
    let current = "Cannot load the authored example mesh";
    let retained = "Previous simulation disconnected";
    editor.assets.errors.push(current.into());

    tracing::dispatcher::with_default(&dispatch, || {
        tracing::warn!(target: "runtime", "{retained}");
        let labels = frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("1 model import error"));
        assert!(!labels.contains_key("Problems"));

        click(&ctx, &mut editor, "1 model import error");
        let problems = frame(&ctx, &mut editor, vec![]);
        assert!(problems.contains_key("Problems"));
        assert!(problems.contains_key(current), "{problems:?}");
        assert!(!problems.contains_key(retained));
        assert!(!problems.contains_key("Clear"));

        click(&ctx, &mut editor, "Logs");
        let logs = frame(&ctx, &mut editor, vec![]);
        assert!(logs.contains_key(retained), "{logs:?}");
        assert!(logs.contains_key("Filter messages"));
        assert!(!logs.contains_key("Error · Asset"));
        click(&ctx, &mut editor, "Clear");
        assert!(log.messages().is_empty());

        click(&ctx, &mut editor, "1 model import error");
        let problems = frame(&ctx, &mut editor, vec![]);
        assert!(problems.contains_key(current), "{problems:?}");
        assert!(!problems.contains_key(retained));
        assert_eq!(editor.document().unwrap().digest(), authored);
    });
}

#[test]
fn console_resize_survives_release_close_reopen_and_a_new_context() {
    let (_dir, mut editor, ctx) = fixture();
    for _ in 0..3 {
        frame(&ctx, &mut editor, vec![]);
    }
    let rect = egui::containers::panel::PanelState::load(&ctx, egui::Id::new("app-console"))
        .unwrap()
        .outer_rect;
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
        vec![egui::Event::PointerMoved(at), pointer(at, true)],
    );
    frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(end)]);
    frame(&ctx, &mut editor, vec![pointer(end, false)]);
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
    assert!((editor.preferences.console_height - height).abs() < 2.);
    let other = egui::Context::default();
    crate::ui::install(&other);
    other.enable_accesskit();
    for _ in 0..3 {
        frame(&other, &mut editor, vec![]);
    }
    assert!((editor.preferences.console_height - height).abs() < 2.);
}
