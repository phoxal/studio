//! Point drafts and uniform projection shared by sketch outlines.
use super::{
    CadLength, Editor, Fields, Pose, edited_length, egui, literal_length, theme, viewport_plane,
    widgets,
};
use crate::ui::quantity;
use std::collections::BTreeMap;

const MAX_METRES: f64 = 1_000.;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Point {
    Vertex(usize),
    Arc(usize),
    Center,
}

pub(super) fn fits(position: [f64; 2]) -> bool {
    position
        .iter()
        .all(|value| (-MAX_METRES..=MAX_METRES).contains(value))
}

pub(super) fn screen_distance_sq(pointer: egui::Pos2, start: egui::Pos2, end: egui::Pos2) -> f32 {
    let edge = end - start;
    let length_sq = edge.length_sq();
    if length_sq == 0. {
        return pointer.distance_sq(start);
    }
    let fraction = ((pointer - start).dot(edge) / length_sq).clamp(0., 1.);
    pointer.distance_sq(start + fraction * edge)
}

pub(super) fn outline_distance_sq(
    view: &Outline,
    pointer: egui::Pos2,
    points: impl IntoIterator<Item = [f64; 2]>,
) -> Option<f32> {
    let mut points = points.into_iter().map(|point| view.project(point));
    let mut previous = points.next()?;
    points
        .map(|point| {
            let distance = screen_distance_sq(pointer, previous, point);
            previous = point;
            distance
        })
        .min_by(f32::total_cmp)
}

pub(super) struct PointDraft {
    pub(super) id: usize,
    pub(super) position: [f64; 2],
    original: [Option<CadLength>; 2],
    inherited: [bool; 2],
    fields: [Fields; 2],
    expressions: [Option<ExpressionDraft>; 2],
}

struct ExpressionDraft {
    text: String,
    error: Option<String>,
}

impl PointDraft {
    pub(super) fn new(id: usize, position: [f64; 2]) -> Self {
        Self {
            id,
            position,
            original: [None, None],
            inherited: [false; 2],
            fields: Default::default(),
            expressions: [None, None],
        }
    }

    pub(super) fn from_cad(id: usize, original: &[CadLength; 2]) -> Self {
        Self {
            original: original.clone().map(Some),
            ..Self::new(id, original.each_ref().map(CadLength::metres))
        }
    }

    pub(super) fn from_contour(
        id: usize,
        original: &[Option<CadLength>; 2],
        position: [f64; 2],
    ) -> Self {
        Self {
            original: original.clone(),
            inherited: original.each_ref().map(Option::is_none),
            ..Self::new(id, position)
        }
    }

    pub(super) fn inherit(&mut self, coordinate: usize) {
        self.inherited[coordinate] = true;
        self.original[coordinate] = None;
    }

    pub(super) fn adopt_contour(
        &mut self,
        coordinates: &[Option<CadLength>; 2],
        position: [f64; 2],
    ) {
        let current = self.authored_coordinates().ok();
        for axis in 0..2 {
            if self.position[axis] != position[axis]
                || current
                    .as_ref()
                    .is_none_or(|old| old[axis] != coordinates[axis])
            {
                self.position[axis] = position[axis];
                self.original[axis].clone_from(&coordinates[axis]);
                self.inherited[axis] = coordinates[axis].is_none();
                self.fields[axis] = Fields::default();
                self.expressions[axis] = None;
            }
        }
    }

    pub(super) fn set_position(&mut self, position: [f64; 2]) {
        for (axis, value) in position.into_iter().enumerate() {
            if self.position[axis] != value {
                self.position[axis] = value;
                self.fields[axis] = Fields::default();
                if self.expressions[axis]
                    .as_ref()
                    .is_some_and(|draft| draft.error.is_none())
                {
                    self.expressions[axis] = None;
                }
            }
        }
    }

    pub(super) fn valid(&self) -> bool {
        self.fields.iter().all(Fields::all_valid)
            && self
                .expressions
                .iter()
                .flatten()
                .all(|draft| draft.error.is_none())
            && fits(self.position)
    }

    pub(super) fn authored(&self) -> Result<[CadLength; 2], String> {
        let [x, y] = self.authored_coordinates()?;
        let missing = || "A point must have both coordinates".to_owned();
        Ok([x.ok_or_else(missing)?, y.ok_or_else(missing)?])
    }

    pub(super) fn authored_coordinates(&self) -> Result<[Option<CadLength>; 2], String> {
        Ok([self.authored_coordinate(0)?, self.authored_coordinate(1)?])
    }

    fn authored_coordinate(&self, axis: usize) -> Result<Option<CadLength>, String> {
        if self.inherited[axis] {
            return Ok(None);
        }
        let value = self.position[axis];
        match &self.original[axis] {
            Some(original) => edited_length(value, original),
            None => literal_length(value),
        }
        .map(Some)
    }

    pub(super) fn switch_view(&mut self) {
        self.fields = Default::default();
        self.expressions = [None, None];
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui) {
        self.show_coordinate_fields(ui, [true; 2], false);
    }

    pub(super) fn show_axes(&mut self, ui: &mut egui::Ui, editable: [bool; 2]) {
        self.show_coordinate_fields(ui, editable, true);
    }

    fn show_coordinate_fields(
        &mut self,
        ui: &mut egui::Ui,
        editable: [bool; 2],
        show_expressions: bool,
    ) {
        let (unit, factor) = quantity::preferred(ui.ctx(), "m", 1.);
        let coordinate_limit = MAX_METRES / factor;
        ui.push_id(self.id, |ui| {
            ui.columns(2, |columns| {
                for (axis, column) in columns.iter_mut().enumerate() {
                    let (key, label) = [("point-x", "X"), ("point-y", "Y")][axis];
                    let value = &mut self.position[axis];
                    let field = &mut self.fields[axis];
                    let enabled = editable[axis];
                    field.valid = true;
                    if show_expressions
                        && let Some(expression) = self.original[axis]
                            .as_ref()
                            .filter(|length| !length.is_literal())
                    {
                        column.label(label);
                        column.label(quantity::display_length_with_precision(
                            column.ctx(),
                            *value,
                            super::sketch_length_precision(unit),
                        ));
                        column
                            .add(
                                egui::Label::new(
                                    egui::RichText::new(expression.expression()).weak(),
                                )
                                .truncate(),
                            )
                            .on_hover_text(format!(
                                "Edit {} in Parameters.",
                                expression.expression()
                            ));
                        continue;
                    }
                    let edit = column.add_enabled_ui(enabled, |ui| {
                        field.number_with_spec(ui, key, label, *value, ("m", 1.), |spec| {
                            super::sketch_length_spec(spec);
                            spec.round_coordinate = true;
                            spec.hard_range = Some(-coordinate_limit..=coordinate_limit)
                        })
                    });
                    if enabled && edit.inner != *value {
                        *value = edit.inner;
                        self.expressions[axis] = None;
                    }
                }
            });
        });
    }

    pub(super) fn show_expressions(
        &mut self,
        ui: &mut egui::Ui,
        parameters: &BTreeMap<String, f64>,
        linked_from: [Option<usize>; 2],
        labels: [&str; 2],
    ) {
        let (unit, _) = quantity::preferred(ui.ctx(), "m", 1.);
        let precision = super::sketch_length_precision(unit);
        ui.push_id(self.id, |ui| {
            let coordinate_input = ui.id().with("coordinate-expression");
            ui.columns(2, |columns| {
                for (axis, column) in columns.iter_mut().enumerate() {
                    if let Some(driver) = linked_from[axis] {
                        column.label(["X", "Y"][axis]);
                        column.label(quantity::display_length_with_precision(
                            column.ctx(),
                            self.position[axis],
                            precision,
                        ));
                        column.weak(format!("Driven by segment {}", driver + 1));
                        continue;
                    }
                    let initial = self.authored_coordinate(axis).ok().flatten();
                    let draft = self.expressions[axis].get_or_insert_with(|| ExpressionDraft {
                        text: initial.map_or_else(
                            || self.position[axis].to_string(),
                            |length| length.expression().to_owned(),
                        ),
                        error: None,
                    });
                    if widgets::text_field::labeled_with(
                        column,
                        labels[axis],
                        &mut draft.text,
                        |edit| edit.id(coordinate_input.with(axis)),
                    )
                    .changed()
                    {
                        match CadLength::parse_expression(&draft.text, parameters) {
                            Ok(length) => {
                                self.position[axis] = length.metres();
                                self.original[axis] = Some(length);
                                self.fields[axis] = Fields::default();
                                draft.error = None;
                            }
                            Err(error) => draft.error = Some(error),
                        }
                    }
                    if let Some(error) = &draft.error {
                        column.colored_label(theme::ERROR.color(), error);
                    } else {
                        column.weak(quantity::display_length_with_precision(
                            column.ctx(),
                            self.position[axis],
                            precision,
                        ));
                    }
                }
            });
        });
    }
}

pub(super) struct Outline {
    pub(super) painter: egui::Painter,
    pub(super) response: egui::Response,
    projection: Projection,
    line_color: egui::Color32,
    pub(super) snapping: bool,
}

#[derive(Clone, Copy)]
struct Projection {
    view_center: egui::Pos2,
    center: [f64; 2],
    scale: f64,
}

impl Outline {
    /// Use the Sketch camera's current uniform scale for viewport point gestures.
    pub(super) fn viewport(
        ui: &egui::Ui,
        response: &egui::Response,
        editor: &Editor,
        frame: Pose,
    ) -> Option<Self> {
        let viewport = editor.canvas;
        let scale = f64::from(viewport.height())
            / (f64::from(editor.view.distance) * f64::from(crate::camera::VERTICAL_FACTOR));
        if !editor.view.orthographic || !scale.is_finite() || scale <= 0. {
            return None;
        }
        let center = viewport_plane::unproject(editor, frame, viewport.center())?;
        let view_center = viewport_plane::project(editor, frame, center)?;
        Some(Self {
            painter: ui.painter_at(viewport),
            response: response.clone(),
            projection: Projection {
                view_center,
                center,
                scale,
            },
            line_color: theme::TEXT.color(),
            snapping: editor.preferences.sketch_display.snap,
        })
    }

    pub(super) fn new(
        ui: &mut egui::Ui,
        points: impl IntoIterator<Item = [f64; 2]>,
    ) -> Option<Self> {
        Self::allocate(ui, points, egui::Sense::click())
    }

    pub(super) fn new_interactive(
        ui: &mut egui::Ui,
        points: impl IntoIterator<Item = [f64; 2]>,
    ) -> Option<Self> {
        Self::allocate(ui, points, egui::Sense::click_and_drag())
    }

    fn allocate(
        ui: &mut egui::Ui,
        points: impl IntoIterator<Item = [f64; 2]>,
        sense: egui::Sense,
    ) -> Option<Self> {
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 108.), sense);
        let view = rect.shrink(12.);
        if view.width() <= 0. || !ui.is_rect_visible(rect) {
            return None;
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, theme::FIELD_RADIUS, theme::INPUT.color());
        let mut min: [f64; 2] = [f64::INFINITY; 2];
        let mut max: [f64; 2] = [f64::NEG_INFINITY; 2];
        for point in points {
            for (axis, value) in point.into_iter().enumerate() {
                min[axis] = min[axis].min(value);
                max[axis] = max[axis].max(value);
            }
        }
        let center = [min[0].midpoint(max[0]), min[1].midpoint(max[1])];
        let scale = (f64::from(view.width()) / (max[0] - min[0]).max(1e-9))
            .min(f64::from(view.height()) / (max[1] - min[1]).max(1e-9));
        Some(Self {
            painter,
            response,
            projection: Projection {
                view_center: view.center(),
                center,
                scale,
            },
            line_color: theme::BORDER.color(),
            snapping: true,
        })
    }

    pub(super) fn project(&self, point: [f64; 2]) -> egui::Pos2 {
        self.projection.project(point)
    }

    pub(super) fn unproject(&self, point: egui::Pos2) -> [f64; 2] {
        let delta = point - self.projection.view_center;
        [
            self.projection.center[0] + f64::from(delta.x) / self.projection.scale,
            self.projection.center[1] - f64::from(delta.y) / self.projection.scale,
        ]
    }

    pub(super) fn grid_spacing(&self) -> Option<f64> {
        let minimum = 28. / self.projection.scale;
        let magnitude = 10_f64.powf(minimum.log10().floor());
        [1., 2., 5., 10.]
            .into_iter()
            .map(|multiple| multiple * magnitude)
            .find(|step| step.is_finite() && *step >= minimum && *step > 0.)
    }

    pub(super) fn sketch_guides(&self, spacing: Option<f64>) {
        let viewport = self.painter.clip_rect();
        let origin = self.project([0.; 2]);
        if !origin.is_finite() {
            return;
        }
        if let Some(step) = spacing.map(|step| (step * self.projection.scale) as f32) {
            let strength = if theme::is_dark() { 0.30 } else { 0.20 };
            let grid = egui::Stroke::new(1., theme::SECONDARY.color().gamma_multiply(strength));
            let mut x = viewport.left() + (origin.x - viewport.left()).rem_euclid(step);
            while x <= viewport.right() {
                if (x - origin.x).abs() > 1. {
                    self.painter.vline(x, viewport.y_range(), grid);
                }
                x += step;
            }
            let mut y = viewport.top() + (origin.y - viewport.top()).rem_euclid(step);
            while y <= viewport.bottom() {
                if (y - origin.y).abs() > 1. {
                    self.painter.hline(viewport.x_range(), y, grid);
                }
                y += step;
            }
        }
        let [horizontal, vertical] = if theme::is_dark() {
            [theme::AXES[0], theme::AXES[1]]
        } else {
            [
                egui::Color32::from_rgb(164, 71, 78),
                egui::Color32::from_rgb(50, 118, 70),
            ]
        };
        self.painter.hline(
            viewport.x_range(),
            origin.y,
            egui::Stroke::new(1., horizontal.gamma_multiply(0.70)),
        );
        self.painter.vline(
            origin.x,
            viewport.y_range(),
            egui::Stroke::new(1., vertical.gamma_multiply(0.70)),
        );
        self.painter
            .circle_filled(origin, 2.5, theme::SECONDARY.color());
    }

    pub(super) fn sketch_status(&self, plane: &str, grid: Option<f64>, snap: bool) {
        let painter = &self.painter;
        let grid = grid.map_or_else(
            || "Grid off".into(),
            |spacing| {
                format!(
                    "Grid {}",
                    crate::ui::quantity::display_length(painter.ctx(), spacing)
                )
            },
        );
        let snap = if snap { "Snap on" } else { "Snap off" };
        let text = theme::TEXT.color();
        let caption = painter.layout_no_wrap(
            format!("{plane} · {grid} · {snap}"),
            egui::FontId::proportional(12.),
            text,
        );
        let padding = egui::vec2(6., 3.);
        let canvas = painter.clip_rect();
        let top_left = egui::pos2(
            canvas.left() + 12.,
            canvas.bottom() - caption.size().y - 2. * padding.y - 10.,
        );
        let badge = egui::Rect::from_min_size(top_left, caption.size() + padding * 2.);
        if painter.clip_rect().contains_rect(badge) {
            painter.rect_filled(badge, 4., theme::SURFACE.color());
            painter.rect_stroke(
                badge,
                4.,
                egui::Stroke::new(1., theme::BORDER.color().gamma_multiply(0.55)),
                egui::StrokeKind::Inside,
            );
            painter.galley(top_left + padding, caption, text);
        }
    }

    pub(super) fn line_color(&self) -> egui::Color32 {
        self.line_color
    }
}

impl Projection {
    fn project(self, [x, y]: [f64; 2]) -> egui::Pos2 {
        let [cx, cy] = self.center;
        self.view_center
            + egui::vec2(
                ((x - cx) * self.scale) as f32,
                ((cy - y) * self.scale) as f32,
            )
    }
}

pub(super) struct PointDrag<T> {
    point: T,
    initial: [f64; 2],
    press: egui::Pos2,
    projection: Projection,
    moved: bool,
}

impl<T: Copy + Eq> PointDrag<T> {
    const HIT_RADIUS: f32 = 8.;
    const SNAP_RADIUS: f64 = 6.;

    pub(super) fn hit(
        view: &Outline,
        pointer: egui::Pos2,
        points: impl IntoIterator<Item = (T, [f64; 2])>,
    ) -> Option<T> {
        points
            .into_iter()
            .map(|(id, point)| (id, view.project(point).distance_sq(pointer)))
            .filter(|(_, distance)| *distance <= Self::HIT_RADIUS.powi(2))
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(id, _)| id)
    }

    pub(super) fn update(
        drag: &mut Option<Self>,
        view: &mut Outline,
        ui: &egui::Ui,
        points: impl IntoIterator<Item = (T, [f64; 2])>,
    ) -> Option<(T, [f64; 2])> {
        let button = egui::PointerButton::Primary;
        if !ui.is_enabled() {
            *drag = None;
            return None;
        }
        // A quick gesture can deliver its press, displacement and release in one frame.
        let (press, release, pointer, down) = ui.input(|input| {
            let (mut press, mut release) = (None, None);
            for event in &input.events {
                if let egui::Event::PointerButton {
                    pos,
                    button: event_button,
                    pressed,
                    ..
                } = event
                    && *event_button == button
                {
                    if *pressed {
                        press = Some(*pos);
                        release = None;
                    } else {
                        release = Some(*pos);
                    }
                }
            }
            (
                press,
                release,
                input.pointer.interact_pos(),
                input.pointer.primary_down(),
            )
        });
        if !down && release.is_none() {
            *drag = None;
        }
        if press.is_none() && drag.is_none() && !view.response.hovered() {
            return None;
        }
        let points = points.into_iter().collect::<Vec<_>>();
        if let Some(press) = press {
            *drag = (view.response.rect.contains(press)
                && ui.ctx().layer_id_at(press) == Some(view.response.layer_id))
            .then(|| Self::hit(view, press, points.iter().copied()))
            .flatten()
            .and_then(|point| {
                let (_, initial) = points.iter().find(|(id, _)| *id == point)?;
                Some(Self {
                    point,
                    initial: *initial,
                    press,
                    projection: view.projection,
                    moved: false,
                })
            });
        }
        let Some(active) = drag.as_mut() else {
            if view.response.hovered()
                && let Some(pointer) = view.response.hover_pos()
                && Self::hit(view, pointer, points).is_some()
            {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                view.response
                    .clone()
                    .on_hover_text_at_pointer(if view.snapping {
                        "Drag the point. Hold Alt to bypass snapping."
                    } else {
                        "Drag the point."
                    });
            }
            return None;
        };
        let raw = release.or(pointer).and_then(|pointer| {
            let screen_delta = pointer - active.press;
            active.moved |= screen_delta.length_sq() >= 4_f32.powi(2);
            if !active.moved {
                return None;
            }
            view.projection = active.projection;
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            let delta = [f64::from(screen_delta.x), -f64::from(screen_delta.y)];
            let scale = active.projection.scale;
            let threshold = Self::SNAP_RADIUS / scale;
            let step = 10f64.powf((1. / scale).log10().floor()).max(1e-9);
            let snapping = view.snapping && !ui.input(|input| input.modifiers.alt);
            let position = std::array::from_fn(|axis| {
                if delta[axis] == 0. {
                    return active.initial[axis];
                }
                let value =
                    (active.initial[axis] + delta[axis] / scale).clamp(-MAX_METRES, MAX_METRES);
                if snapping && let Some(reference) = active.snap(axis, value, threshold, &points) {
                    view.alignment(axis, reference);
                    return reference;
                }
                ((value / step).round() * step).clamp(-MAX_METRES, MAX_METRES)
            });
            Some((active.point, position))
        });
        if release.is_some() {
            *drag = None;
        }
        raw
    }

    fn snap(
        &self,
        axis: usize,
        value: f64,
        threshold: f64,
        points: &[(T, [f64; 2])],
    ) -> Option<f64> {
        points
            .iter()
            .filter(|(id, _)| *id != self.point)
            .map(|(_, point)| point[axis])
            .chain([self.initial[axis], 0.])
            .map(|reference| (reference, (reference - value).abs()))
            .filter(|(_, distance)| *distance <= threshold)
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(reference, _)| reference)
    }
}

impl Outline {
    fn alignment(&self, axis: usize, value: f64) {
        let mut point = self.projection.center;
        point[axis] = value;
        let position = self.project(point);
        let bounds = self.painter.clip_rect();
        let guide = if axis == 0 {
            [
                egui::pos2(position.x, bounds.top()),
                egui::pos2(position.x, bounds.bottom()),
            ]
        } else {
            [
                egui::pos2(bounds.left(), position.y),
                egui::pos2(bounds.right(), position.y),
            ]
        };
        self.painter.line_segment(
            guide,
            egui::Stroke::new(1., theme::ACCENT.color().gamma_multiply(0.45)),
        );
    }
}
