//! Anchored panels and clear framing bounds for spatial workspaces.

use super::*;
pub(super) use crate::ui::panels::viewport_clear_frame as clear_frame;
use crate::ui::panels::{MIN_DRAWING_WIDTH, PANEL_GAP as FIT_GAP, viewport_clear_strip};

#[derive(Clone, Copy)]
pub(crate) enum Side {
    Browser,
    Palette,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Panels {
    pub(crate) browser: bool,
    pub(crate) palette: bool,
}

impl Panels {
    pub(crate) fn arrange(self, canvas: egui::Rect, priority: Side) -> Self {
        self.arrange_with(
            canvas,
            priority,
            || MIN_DRAWING_WIDTH,
            |shown| shown.fit_rect(canvas).width(),
        )
    }

    pub(super) fn arrange_in(
        self,
        ctx: &egui::Context,
        canvas: egui::Rect,
        priority: Side,
        inspector: ui::panels::WorkspacePanel,
    ) -> Self {
        let minimum_width = || {
            if self.palette
                && inspector.bounds(ctx, canvas).top()
                    < widgets::orientation::bounds(canvas).bottom()
            {
                inspector.minimum_drawing_width()
            } else {
                MIN_DRAWING_WIDTH
            }
        };
        self.arrange_with(canvas, priority, minimum_width, |shown| {
            shown.clear_width(ctx, canvas, inspector)
        })
    }

    fn arrange_with(
        self,
        canvas: egui::Rect,
        priority: Side,
        minimum_width: impl FnOnce() -> f32,
        width: impl Fn(Self) -> f32,
    ) -> Self {
        if canvas.height() < 92. || !canvas.is_finite() {
            return Self::default();
        }
        let minimum_width = minimum_width();
        let mut shown = self;
        if width(shown) >= minimum_width {
            return shown;
        }
        if shown.browser && shown.palette {
            match priority {
                Side::Browser => shown.palette = false,
                Side::Palette => shown.browser = false,
            }
            if width(shown) < minimum_width {
                std::mem::swap(&mut shown.browser, &mut shown.palette);
            }
        }
        if width(shown) < minimum_width {
            return Self::default();
        }
        shown
    }

    pub(crate) fn fit_rect(self, canvas: egui::Rect) -> egui::Rect {
        // Sketch framing can run before egui has allocated the panels.
        let mut fit = canvas;
        if self.browser {
            fit.min.x += 10. + (canvas.width() * 0.235).clamp(224., 248.) + FIT_GAP;
        }
        if self.palette {
            fit.max.x -= 10. + ui::panels::WorkspacePanel::sketch_palette_width(canvas) + FIT_GAP;
        }
        fit
    }

    fn clear_width(
        self,
        ctx: &egui::Context,
        canvas: egui::Rect,
        inspector: ui::panels::WorkspacePanel,
    ) -> f32 {
        use ui::panels::WorkspacePanel;
        let bounds = |shown: bool, panel: WorkspacePanel| {
            if shown {
                panel.bounds(ctx, canvas)
            } else {
                egui::Rect::NOTHING
            }
        };
        viewport_clear_strip(
            canvas,
            [
                bounds(self.browser, WorkspacePanel::Browser),
                bounds(self.palette, inspector),
            ],
        )
        .width()
    }
}

pub(super) struct State {
    pub(super) requested: Panels,
    pub(super) shown: Panels,
    pub(super) priority: Side,
    pub(super) inspector: Option<&'static str>,
    pub(super) inspector_folded: bool,
    pub(super) rects: [egui::Rect; 2],
}

impl Default for State {
    fn default() -> Self {
        Self {
            requested: Panels::default(),
            shown: Panels::default(),
            priority: Side::Palette,
            inspector: None,
            inspector_folded: false,
            rects: [egui::Rect::NOTHING; 2],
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
        state.priority = Side::Palette;
        ui.ctx().request_repaint();
    }
}

pub(crate) fn reveal_inspector(editor: &mut Editor, route: &str) {
    let overlay = &mut editor.activity.design_overlay;
    if overlay.inspector == Some(route) {
        overlay.inspector_folded = false;
        overlay.priority = Side::Palette;
    }
}

pub(crate) fn frame_rect(editor: &Editor) -> egui::Rect {
    clear_frame(editor.canvas, editor.activity.design_overlay.rects)
}

pub(crate) fn task_rect(editor: &Editor) -> egui::Rect {
    if crate::construction::feature_task_active(editor) {
        editor.activity.design_overlay.rects[1]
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
    let [browser, palette] = editor.activity.design_overlay.rects;
    open_regions(canvas, browser.expand(FIT_GAP))
        .into_iter()
        .filter(egui::Rect::is_positive)
        .flat_map(|area| open_regions(area, palette.expand(FIT_GAP)))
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
    use crate::ui::panels::{WorkspacePanel, update};

    #[test]
    fn a_reopened_cad_tool_clears_the_fitted_solid_without_stealing_manual_view() {
        use crate::viewport::{self, EditorFraming};

        let package = tempfile::tempdir().unwrap();
        let path = package.path().join("component.xml");
        std::fs::write(&path, r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae"><solid id="plate" geometry="box" size="0.16 0.1 0.008"/></component>"#).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        let solid = phoxal::model::identity::ObjectId::new("plate").unwrap();
        let compact = egui::Rect::from_min_max(egui::pos2(0., 148.), egui::pos2(1280., 662.));
        let expanded = egui::Rect::from_min_max(compact.min, egui::pos2(1800., 1014.));
        let body = viewport::bodies(&editor).pop().unwrap();
        let browser = egui::Rect::from_min_size(egui::pos2(10., 158.), egui::vec2(248., 360.));
        let panel = egui::Rect::from_min_size(egui::pos2(802., 158.), egui::vec2(356., 320.));
        for orthographic in [false, true] {
            editor.canvas = compact;
            editor.view.orthographic = orthographic;
            editor.activity.design_overlay.rects = [browser, egui::Rect::NOTHING];
            let initial_clear = model_frame_rect(&editor);
            viewport::fit_all_in(&mut editor, initial_clear);
            let initial = editor.view.clone();
            assert!(panel.intersects(viewport::projected_bounds(&editor, &body).unwrap()));

            editor.select(solid.clone());
            editor.activity.design_overlay.rects = [browser, panel];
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
            editor.activity.design_overlay.rects = [browser, wide_panel];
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
            editor.activity.design_overlay.rects = [browser, egui::Rect::NOTHING];
            viewport::resize_fitted_view(&mut editor, expanded);
            assert!(editor.resize_frame.is_some());
            assert!(panel.intersects(viewport::projected_bounds(&editor, &body).unwrap()));
            editor.activity.design_overlay.rects = [browser, panel];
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
            editor.activity.design_overlay.rects = [browser, panel];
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

    #[test]
    fn a_moved_inspector_keeps_the_browser_when_the_far_side_fits() {
        let ctx = egui::Context::default();
        let canvas = egui::Rect::from_min_max(egui::pos2(240., 146.), egui::pos2(1280., 474.));
        let inspector = WorkspacePanel::FitInspector {
            beside_orientation: true,
        };
        let requested = Panels {
            browser: true,
            palette: true,
        };
        let browser = WorkspacePanel::Browser.bounds(&ctx, canvas);
        update(&ctx, "design-inspector-fit", |layout| {
            layout.size = Some([224., 292.]);
            layout.position = Some([-374., 0.]);
        });
        for priority in [Side::Browser, Side::Palette] {
            let shown = requested.arrange_in(&ctx, canvas, priority, inspector);
            assert!(shown.browser && shown.palette);
        }
        let panel = inspector.bounds(&ctx, canvas);
        let clear = clear_frame(canvas, [browser, panel]);
        assert_eq!(clear.left(), panel.right() + FIT_GAP);
        assert_eq!(clear.right(), canvas.right());

        update(&ctx, "design-inspector-fit", |layout| {
            layout.size = Some([500., 292.]);
            layout.position = Some([-215., 0.]);
        });
        let prioritize_inspector = requested.arrange_in(&ctx, canvas, Side::Palette, inspector);
        assert!(!prioritize_inspector.browser && prioritize_inspector.palette);
        let prioritize_browser = requested.arrange_in(&ctx, canvas, Side::Browser, inspector);
        assert!(prioritize_browser.browser && !prioritize_browser.palette);
    }
}
