//! Shared viewport feedback while the existing Scene or Scenario worker prepares a run.
use crate::app::Editor;
use crate::ui::widgets;
use bevy_egui::egui;

pub(super) fn free_play_visible(editor: &Editor) -> bool {
    super::activity::test_active(editor)
        && super::has_model_viewport(editor)
        && crate::run_ui::scene_visible(editor)
}

pub(super) fn show(ui: &egui::Ui, editor: &mut Editor) -> bool {
    let frame = super::design_overlay::frame_rect(editor);
    if let Some(task) = crate::scenario_ui::visual_preparation(editor) {
        let cancelling = task.cancelling();
        let (heading, detail) = if cancelling {
            (
                "Cancelling test…",
                "Waiting for preparation to stop.".into(),
            )
        } else {
            ("Starting Scenario test", task.preparation_status())
        };
        if card(ui, frame, heading, &detail, !cancelling) {
            task.cancel();
        }
    } else if free_play_visible(editor) && editor.run.state.resetting {
        card(
            ui,
            frame,
            "Resetting simulation",
            "Restoring the captured world and initializing Driver Hosts…",
            false,
        );
    } else if free_play_visible(editor) && editor.run.preparing {
        let heading = if editor.displayed_capture().is_some() {
            "Restarting simulation"
        } else {
            "Starting simulation"
        };
        if card(
            ui,
            frame,
            heading,
            &editor.run.preparation_status(),
            editor.run.can_cancel_preparation(),
        ) {
            editor.run.cancel_preparation();
        }
    } else {
        return false;
    }
    true
}

fn card(
    ui: &egui::Ui,
    viewport: egui::Rect,
    heading: &str,
    detail: &str,
    cancellable: bool,
) -> bool {
    widgets::progress::viewport(
        ui,
        (viewport, egui::Align2::RIGHT_TOP),
        "simulation-startup",
        heading,
        None,
        detail,
        cancellable.then_some("Cancel preparation"),
    )
}
