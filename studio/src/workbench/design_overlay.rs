//! Anchored panels for spatial workspaces.

use super::*;
#[cfg(test)]
use crate::ui::panels::viewport_clear_frame as clear_frame;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Panels {
    pub(crate) browser: bool,
    pub(crate) palette: bool,
}

pub(super) struct State {
    pub(super) shown: Panels,
    pub(super) inspector: Option<&'static str>,
    pub(super) inspector_folded: bool,
    pub(super) panel_rect: egui::Rect,
}

impl Default for State {
    fn default() -> Self {
        Self {
            shown: Panels::default(),
            inspector: None,
            inspector_folded: false,
            panel_rect: egui::Rect::NOTHING,
        }
    }
}

pub(super) fn inspector_control(ui: &mut egui::Ui, editor: &mut Editor) {
    let state = &mut editor.activity.design_overlay;
    if state.inspector.is_none() {
        return;
    }
    let shown = state.shown.palette;
    if widgets::button::toolbar_icon(
        ui,
        Icon::PanelRight,
        if shown {
            "Hide Inspector"
        } else {
            "Show Inspector"
        },
        if shown {
            "Collapse the Inspector without closing its editor."
        } else {
            "Show the selected object's Inspector."
        },
        Some(shown),
        true,
    )
    .clicked()
    {
        state.inspector_folded = shown;
        ui.ctx().request_repaint();
    }
}

#[cfg(test)]
pub(crate) fn frame_rect(editor: &Editor) -> egui::Rect {
    clear_frame(editor.canvas, editor.activity.design_overlay.panel_rect)
}

pub(crate) fn task_rect(editor: &Editor) -> egui::Rect {
    if crate::construction::viewport_task_active(editor) {
        editor.activity.design_overlay.panel_rect
    } else {
        egui::Rect::NOTHING
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_and_closing_a_contextual_toolbar_keeps_the_viewport_fixed() {
        use crate::ui_qualification::{click, context, frame};

        let package = tempfile::tempdir().unwrap();
        let path = package.path().join("component.xml");
        std::fs::write(&path, r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae"><solid id="plate" geometry="box" size="0.16 0.1 0.008"/></component>"#).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        let ctx = context();
        frame(&ctx, &mut editor, vec![]);
        crate::viewport::fit_all(&mut editor);
        let before = editor.view.clone();
        let canvas = editor.canvas;

        click(&ctx, &mut editor, "Measure");
        let controls = frame(&ctx, &mut editor, vec![]);
        assert!(controls.contains_key("Done"));
        assert_eq!(editor.canvas, canvas);
        assert!(editor.view == before);

        click(&ctx, &mut editor, "Done");
        frame(&ctx, &mut editor, vec![]);
        assert_eq!(editor.canvas, canvas);
        assert!(editor.view == before);
    }
}
