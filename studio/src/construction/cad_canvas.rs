//! Viewport placement and latest-input rebuilds for CAD tools.

use std::time::{Duration, Instant};

use bevy::math::DVec3;

use super::{Editor, cad_edit, egui, theme, widgets};
use cad_edit::{Build, Preview, PreviewError};

#[derive(Default)]
pub(in crate::construction) struct Drag {
    active: Option<PointerDrag>,
}

impl Drag {
    pub(in crate::construction) fn active(&self) -> bool {
        self.active.is_some()
    }
}

struct PointerDrag {
    last: egui::Pos2,
    value: f64,
    screen_direction: egui::Vec2,
    units_per_point: f64,
    moved: bool,
}

pub(in crate::construction) struct Handle {
    pub path: Vec<egui::Pos2>,
    pub anchor: egui::Pos2,
    pub direction: egui::Vec2,
    pub units_per_point: f64,
    pub angle: bool,
}

pub(in crate::construction) struct Control<'a> {
    pub id: egui::Id,
    pub label: &'a str,
    pub value: f64,
    pub range: std::ops::RangeInclusive<f64>,
    pub enabled: bool,
}

impl Handle {
    pub(in crate::construction) fn show(
        &self,
        ui: &mut egui::Ui,
        editor: &Editor,
        bounds: egui::Rect,
        drag: &mut Drag,
        control: Control<'_>,
    ) -> (egui::Pos2, Option<f64>, bool) {
        let anchor = self.anchor.clamp(bounds.min, bounds.max);
        let size = egui::vec2(34., 34.);
        let Control {
            id,
            label,
            value,
            range,
            enabled,
        } = control;
        let response = egui::Area::new(id)
            .order(egui::Order::Middle)
            .fixed_pos(anchor - size / 2.)
            .constrain(false)
            .fade_in(false)
            .enabled(enabled)
            .sense(egui::Sense::hover())
            .show(ui.ctx(), |ui| {
                ui.allocate_exact_size(size, egui::Sense::click_and_drag())
                    .1
            })
            .inner;
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, response.enabled(), label)
        });
        let (press, pointer, down, fine) = ui.input(|input| {
            let press = input.events.iter().find_map(|event| match event {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers,
                } if !modifiers.alt => Some(*pos),
                _ => None,
            });
            (
                press,
                input.pointer.interact_pos(),
                input.pointer.primary_down(),
                input.modifiers.shift,
            )
        });
        // Use the press position even when press, movement and release share one frame.
        let mut changed = None;
        if response.enabled()
            && let Some(last) = press
            && response.rect.contains(last)
        {
            drag.active = Some(PointerDrag {
                last,
                value,
                screen_direction: self.direction,
                units_per_point: self.units_per_point,
                moved: false,
            });
        }
        if enabled
            && let Some(drag) = &mut drag.active
            && let Some(pointer) = pointer
            && (drag.moved || pointer.distance(drag.last) >= 3.)
        {
            drag.moved = true;
            let sensitivity = if fine { 0.1 } else { 1. };
            let delta = f64::from((pointer - drag.last).dot(drag.screen_direction))
                * drag.units_per_point
                * sensitivity;
            drag.last = pointer;
            if delta != 0. {
                drag.value = (drag.value + delta).clamp(*range.start(), *range.end());
                changed = Some(drag.value);
                ui.ctx().request_repaint();
            }
        }
        if !enabled || !down {
            drag.active = None;
        }
        let painter = ui.painter_at(editor.canvas);
        let accent = if response.hovered() || drag.active.is_some() {
            theme::TEXT.color()
        } else {
            theme::ACCENT.color()
        };
        let stroke = egui::Stroke::new(1.7, accent);
        for edge in self.path.windows(2) {
            painter.line_segment([edge[0], edge[1]], stroke);
        }
        if self.anchor.distance(anchor) > 1. {
            painter.line_segment([self.anchor, anchor], stroke);
        }
        painter.circle_filled(anchor, 13., theme::VIEWPORT_SURFACE.color());
        painter.circle_stroke(anchor, 13., stroke);
        let dir = self.direction;
        let wing = dir.rot90() * 4.;
        let tip = anchor + dir * 6.;
        let shoulder = anchor + dir;
        painter.line_segment([anchor - dir * 6., tip], stroke);
        painter.line_segment([shoulder + wing, tip], stroke);
        painter.line_segment([shoulder - wing, tip], stroke);
        let blocks = response.contains_pointer() || drag.active();
        response
            .on_hover_cursor(if self.angle {
                egui::CursorIcon::Grab
            } else if dir.y.abs() >= dir.x.abs() {
                egui::CursorIcon::ResizeVertical
            } else {
                egui::CursorIcon::ResizeHorizontal
            })
            .on_hover_text(format!("{label}. Hold Shift for fine adjustment."));
        (anchor, changed, blocks)
    }
}

pub(super) fn length_handle(
    ui: &mut egui::Ui,
    editor: &Editor,
    (origin, axis): (DVec3, DVec3),
    drag: &mut Drag,
    control: Control<'_>,
) -> (Option<egui::Pos2>, Option<f64>, bool) {
    let project = |point| crate::workbench::spatial::project(editor, point);
    let scale = (f64::from(editor.view.distance) * 0.08).max(1e-7);
    let tip = origin + axis * control.value;
    let Some(base) = project(origin) else {
        return (None, None, false);
    };
    let at = project(tip).unwrap_or(base);
    let tangent = project(tip + axis * scale).map_or(egui::Vec2::ZERO, |next| next - at);
    let points = tangent.length();
    let direction = if points > 3. {
        tangent / points
    } else {
        -egui::Vec2::Y
    };
    let tip = at + direction * 24.;
    let handle = Handle {
        path: vec![base, tip],
        anchor: tip,
        direction,
        units_per_point: scale / f64::from(points.max(8.)),
        angle: false,
    };
    let (anchor, value, blocking) =
        handle.show(ui, editor, editor.canvas.shrink(18.), drag, control);
    (Some(anchor), value, blocking)
}

pub(super) fn anchored(
    ui: &mut egui::Ui,
    editor: &Editor,
    id: &'static str,
    anchor: Option<egui::Pos2>,
    size: egui::Vec2,
    contents: impl FnOnce(&mut egui::Ui),
) -> egui::Rect {
    let clear = editor.canvas.shrink(12.);
    if !clear.is_positive() {
        return egui::Rect::NOTHING;
    }
    let size = size.min(clear.size());
    let at = anchor
        .map_or(
            clear.right_top() - egui::vec2(size.x + 100., -8.),
            |point| {
                let x = if point.x + 28. + size.x <= clear.max.x {
                    point.x + 28.
                } else {
                    point.x - 28. - size.x
                };
                egui::pos2(x, point.y - 24.)
            },
        )
        .clamp(clear.min, clear.max - size);
    crate::ui::panels::anchored(
        ui.ctx(),
        egui::Id::new(id),
        egui::Rect::from_min_size(at, size),
        ui.is_enabled(),
        contents,
    )
}

pub(super) struct Latest<T> {
    input: Option<T>,
    build_at: Option<Instant>,
}

impl<T> Default for Latest<T> {
    fn default() -> Self {
        Self {
            input: None,
            build_at: None,
        }
    }
}

impl<T: PartialEq> Latest<T> {
    pub(super) fn refresh(
        &mut self,
        ui: &egui::Ui,
        preview: &mut Preview,
        feedback: &mut Option<PreviewError>,
        input: Option<T>,
        build: impl FnOnce(&T) -> Result<Build, String>,
    ) {
        let now = Instant::now();
        if self.input != input {
            self.input = input;
            *preview = Preview::Editing;
            if matches!(feedback, Some(PreviewError::Build(_))) {
                *feedback = None;
            }
            self.build_at = self
                .input
                .as_ref()
                .map(|_| now + Duration::from_millis(100));
        }
        if let Some(at) = self.build_at {
            if now < at {
                ui.ctx().request_repaint_after(at - now);
                return;
            }
            self.build_at = None;
            match build(
                self.input
                    .as_ref()
                    .expect("only a valid input is scheduled"),
            ) {
                Ok(job) => *preview = Preview::Building(job),
                Err(error) => *feedback = Some(PreviewError::Action(error)),
            }
        }
    }

    pub(super) fn status(&self, ui: &mut egui::Ui, preview: &Preview) {
        if preview.ready() {
            ui.colored_label(theme::SUCCESS.color(), "Exact preview");
        } else if preview.building() {
            preview.progress(ui);
        } else if self.build_at.is_some() {
            ui.weak("Updating preview…");
        }
    }
}

pub(super) fn actions(ui: &mut egui::Ui, label: &str, ready: bool) -> (bool, bool) {
    let enter = ready
        && ui.is_enabled()
        && !egui::Popup::is_any_open(ui.ctx())
        && ui.input_mut(|input| {
            input.focused && input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
        });
    ui.horizontal_wrapped(|ui| {
        let cancel = widgets::button::action(ui, "Cancel", widgets::Action::Ordinary, true)
            .on_hover_text("Discard the draft (Esc).")
            .clicked();
        let apply = widgets::button::action(ui, label, widgets::Action::Primary, ready)
            .on_hover_text("Apply the feature (Return).")
            .on_disabled_hover_text("A valid exact preview is required.")
            .clicked();
        (apply || enter, cancel)
    })
    .inner
}

pub(super) fn options(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) {
    egui::ScrollArea::vertical()
        .max_height(139.)
        .auto_shrink([false, true])
        .show(ui, contents);
}

pub(super) fn picking(ui: &mut egui::Ui, picking: bool, busy: &str, idle: &str) {
    if picking {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.weak(busy);
        });
        ui.ctx().request_repaint_after(Duration::from_millis(50));
    } else {
        ui.weak(idle);
    }
}

pub(super) fn feedback(ui: &mut egui::Ui, error: &Option<PreviewError>, retry: &str) {
    match error {
        Some(PreviewError::Action(message)) => {
            ui.colored_label(theme::ERROR.color(), message);
        }
        Some(PreviewError::Build(diagnostic)) => {
            ui.colored_label(theme::ERROR.color(), retry);
            widgets::diagnostics::disclosure(ui, "Details", diagnostic);
        }
        None => {}
    }
}
