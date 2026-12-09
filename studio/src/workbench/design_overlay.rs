//! Anchored panels and clear framing bounds for spatial workspaces.

use super::*;
use crate::ui::panels::PANEL_GAP as FIT_GAP;
pub(super) use crate::ui::panels::viewport_clear_frame as clear_frame;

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

pub(crate) fn frame_rect(editor: &Editor) -> egui::Rect {
    clear_frame(editor.canvas, editor.activity.design_overlay.panel_rect)
}

pub(crate) fn task_rect(editor: &Editor) -> egui::Rect {
    if crate::construction::feature_task_active(editor) {
        editor.activity.design_overlay.panel_rect
    } else {
        egui::Rect::NOTHING
    }
}

pub(crate) fn model_frame_rect(editor: &Editor) -> egui::Rect {
    use ui::panels::{
        VIEWPORT_NAVIGATION_BOTTOM_MARGIN, VIEWPORT_NAVIGATION_HEIGHT, viewport_navigation_fits,
    };
    let mut bounds = frame_rect(editor);
    if super::activity::design_active(editor)
        && !crate::construction::sketch::drawing_active(editor)
        && viewport_navigation_fits(editor.canvas)
    {
        bounds.max.y -= VIEWPORT_NAVIGATION_HEIGHT + VIEWPORT_NAVIGATION_BOTTOM_MARGIN + FIT_GAP;
    }
    bounds
}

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
    fn a_reopened_cad_tool_clears_the_fitted_solid_without_stealing_manual_view() {
        use crate::viewport::{self, EditorFraming};

        let package = tempfile::tempdir().unwrap();
        let path = package.path().join("component.xml");
        std::fs::write(&path, r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae"><solid id="plate" geometry="box" size="0.16 0.1 0.008"/></component>"#).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        let solid = phoxal::model::identity::ObjectId::new("plate").unwrap();
        let compact = egui::Rect::from_min_max(egui::pos2(258., 148.), egui::pos2(1280., 662.));
        let expanded = egui::Rect::from_min_max(compact.min, egui::pos2(1800., 1014.));
        let body = viewport::bodies(&editor).pop().unwrap();
        let panel = egui::Rect::from_min_size(egui::pos2(802., 158.), egui::vec2(356., 320.));
        for orthographic in [false, true] {
            editor.canvas = compact;
            editor.view.orthographic = orthographic;
            editor.activity.design_overlay.panel_rect = egui::Rect::NOTHING;
            let initial_clear = model_frame_rect(&editor);
            viewport::fit_all_in(&mut editor, initial_clear);
            let initial = editor.view.clone();
            assert!(panel.intersects(viewport::projected_bounds(&editor, &body).unwrap()));

            editor.select(solid.clone());
            editor.activity.design_overlay.panel_rect = panel;
            let mut opening = EditorFraming::for_feature(&mut editor);
            opening.fit_feature_layout(&mut editor, &solid, panel);
            let clear = model_frame_rect(&editor);
            assert!(clear.contains_rect(viewport::projected_bounds(&editor, &body).unwrap()));
            assert_eq!(editor.view.orthographic, orthographic);
            assert_eq!(
                (editor.view.yaw, editor.view.pitch),
                (initial.yaw, initial.pitch)
            );
            assert!(editor.view.distance >= initial.distance);

            editor.canvas = expanded;
            let wide_panel = panel.translate(egui::vec2(expanded.width() - compact.width(), 0.));
            editor.activity.design_overlay.panel_rect = wide_panel;
            opening.fit_feature_layout(&mut editor, &solid, wide_panel);
            viewport::resize_fitted_view(&mut editor, compact);
            assert!(
                model_frame_rect(&editor)
                    .contains_rect(viewport::projected_bounds(&editor, &body).unwrap())
            );
            opening.restore(&mut editor);
            assert!(editor.view == initial);
            assert!(editor.resize_frame.is_some());

            // Exact CAD assets can finish refreshing after the edit has closed.
            editor.revision = editor.revision.wrapping_add(1);
            editor.canvas = compact;
            editor.activity.design_overlay.panel_rect = egui::Rect::NOTHING;
            viewport::resize_fitted_view(&mut editor, expanded);
            assert!(editor.resize_frame.is_some());
            assert!(panel.intersects(viewport::projected_bounds(&editor, &body).unwrap()));
            editor.activity.design_overlay.panel_rect = panel;
            let mut next = EditorFraming::for_feature(&mut editor);
            next.fit_feature_layout(&mut editor, &solid, panel);
            assert!(clear.contains_rect(viewport::projected_bounds(&editor, &body).unwrap()));

            editor.view.pan(egui::vec2(10., 0.), editor.canvas.height());
            let manual = editor.view.clone();
            editor.canvas = expanded;
            next.fit_feature_layout(&mut editor, &solid, wide_panel);
            next.restore(&mut editor);
            assert!(editor.view == manual);
            assert!(editor.resize_frame.is_none());

            editor.canvas = compact;
            editor.activity.design_overlay.panel_rect = panel;
            viewport::fit_all_in(&mut editor, clear);
            let mut opening = EditorFraming::for_feature(&mut editor);
            opening.fit_feature_layout(&mut editor, &solid, panel);
            viewport::fit(&mut editor);
            let explicit = editor.view.clone();
            opening.restore(&mut editor);
            assert!(editor.view == explicit);
            assert!(editor.resize_frame.is_some());
        }
    }
}
