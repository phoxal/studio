//! Anchored panels and clear framing bounds for spatial workspaces.

use super::*;

const INSET: f32 = 10.;
const FIT_GAP: f32 = 8.;
const MIN_DRAWING_WIDTH: f32 = 360.;

#[derive(Clone, Copy)]
pub(crate) enum Side {
    Browser,
    Palette,
}

impl Side {
    fn width(self, canvas: egui::Rect) -> f32 {
        match self {
            Self::Browser => (canvas.width() * 0.235).clamp(224., 248.),
            Self::Palette => (canvas.width() * 0.29).clamp(280., 304.),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Panels {
    pub(crate) browser: bool,
    pub(crate) palette: bool,
}

impl Panels {
    pub(crate) fn arrange(self, canvas: egui::Rect, priority: Side) -> Self {
        if canvas.height() < 92. || !canvas.is_finite() {
            return Self::default();
        }
        let mut shown = self;
        if shown.fit_rect(canvas).width() >= MIN_DRAWING_WIDTH {
            return shown;
        }
        if shown.browser && shown.palette {
            match priority {
                Side::Browser => shown.palette = false,
                Side::Palette => shown.browser = false,
            }
            if shown.fit_rect(canvas).width() < MIN_DRAWING_WIDTH {
                std::mem::swap(&mut shown.browser, &mut shown.palette);
            }
        }
        if shown.fit_rect(canvas).width() < MIN_DRAWING_WIDTH {
            return Self::default();
        }
        shown
    }

    pub(crate) fn fit_rect(self, canvas: egui::Rect) -> egui::Rect {
        let mut fit = canvas;
        if self.browser {
            fit.min.x += INSET + Side::Browser.width(canvas) + FIT_GAP;
        }
        if self.palette {
            fit.max.x -= INSET + Side::Palette.width(canvas) + FIT_GAP;
        }
        fit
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

pub(super) fn clear_frame(canvas: egui::Rect, [browser, inspector]: [egui::Rect; 2]) -> egui::Rect {
    let mut clear = canvas;
    if browser.is_positive()
        && canvas.contains_rect(browser)
        && browser.center().x < canvas.center().x
    {
        clear.min.x = browser.right() + FIT_GAP;
    }
    if inspector.is_positive()
        && canvas.contains_rect(inspector)
        && inspector.center().x >= canvas.center().x
    {
        clear.max.x = inspector.left() - FIT_GAP;
    }
    if clear.width() >= MIN_DRAWING_WIDTH {
        clear
    } else {
        canvas
    }
}
