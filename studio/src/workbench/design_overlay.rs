//! Anchored panels for spatial workspaces.

use super::*;
#[cfg(test)]
use crate::ui::panels::PANEL_GAP as FIT_GAP;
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

pub(crate) fn reveal_inspector(editor: &mut Editor, route: &str) {
    let overlay = &mut editor.activity.design_overlay;
    if overlay.inspector == Some(route) {
        overlay.inspector_folded = false;
    }
}

#[cfg(test)]
pub(crate) fn frame_rect(editor: &Editor) -> egui::Rect {
    clear_frame(editor.canvas, editor.activity.design_overlay.panel_rect)
}

#[cfg(test)]
pub(crate) fn task_rect(editor: &Editor) -> egui::Rect {
    if crate::construction::feature_task_active(editor) {
        editor.activity.design_overlay.panel_rect
    } else {
        egui::Rect::NOTHING
    }
}

#[cfg(test)]
pub(crate) fn sketch_frame_rect(editor: &Editor) -> egui::Rect {
    let canvas = editor.canvas;
    open_regions(
        canvas,
        editor.activity.design_overlay.panel_rect.expand(FIT_GAP),
    )
    .into_iter()
    .filter(egui::Rect::is_positive)
    .max_by(|a, b| a.area().total_cmp(&b.area()))
    .unwrap_or(canvas)
}

#[cfg(test)]
fn open_regions(area: egui::Rect, panel: egui::Rect) -> [egui::Rect; 4] {
    let blocked = area.intersect(panel);
    if !blocked.is_positive() {
        return [
            area,
            egui::Rect::NOTHING,
            egui::Rect::NOTHING,
            egui::Rect::NOTHING,
        ];
    }
    // A clear rectangle must fit on at least one side of this obstruction.
    [
        egui::Rect::from_min_max(area.min, egui::pos2(blocked.left(), area.bottom())),
        egui::Rect::from_min_max(egui::pos2(blocked.right(), area.top()), area.max),
        egui::Rect::from_min_max(area.min, egui::pos2(area.right(), blocked.top())),
        egui::Rect::from_min_max(egui::pos2(area.left(), blocked.bottom()), area.max),
    ]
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
