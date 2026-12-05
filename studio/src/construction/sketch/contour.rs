//! Ordered line and circular-arc drafts for an exact sketch extrusion.
use super::{
    CadProfile, Fields, annotation, egui,
    profile_fields::{Outline, PointDraft, PointDrag, fits, screen_distance_sq},
    snap, theme, widgets,
};
use crate::source::{CadContour, CadContourAxis, CadContourSegment, CadLength};
use bevy::math::DVec2;
use core::f64::consts::PI;
use phoxal_geometry::sketch::{Arc, ArcError};
use std::collections::BTreeMap;

pub(super) const MIN_SEGMENTS: usize = CadContour::MIN_SEGMENTS;
pub(super) const MAX_SEGMENTS: usize = CadContour::MAX_SEGMENTS;

pub(super) struct Contour {
    segments: Vec<Segment>,
    selected: usize,
    next_id: usize,
    drag: Option<PointDrag<PointHandle>>,
    error: Option<String>,
    expressions: bool,
    dimension: Option<Box<DimensionDraft>>,
}

struct DimensionDraft {
    segment: usize,
    points: SegmentPoints,
    fields: Fields,
    error: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
struct SegmentPoints {
    start: [f64; 2],
    end: [f64; 2],
    through: Option<[f64; 2]>,
}

#[derive(Debug, PartialEq)]
enum ResizeArcError {
    TooSmall(f64),
    OutsideSketch,
    Unresolved,
}

impl SegmentPoints {
    fn chord(self) -> DVec2 {
        DVec2::from_array(self.end) - DVec2::from_array(self.start)
    }

    fn resized_arc(self, arc: &Arc, radius: f64) -> Result<[f64; 2], ResizeArcError> {
        let chord = self.chord();
        let half = chord.length() * 0.5;
        if radius + 8. * f64::EPSILON * half < half {
            return Err(ResizeArcError::TooSmall(half));
        }
        let radius = radius.max(half);
        let center_offset = ((radius - half) * (radius + half)).sqrt();
        let major = arc.sweep.abs() > PI + 32. * f64::EPSILON;
        // The quotient avoids cancellation for a shallow arc with a long radius.
        let rise = if major {
            radius + center_offset
        } else {
            (half * half) / (radius + center_offset)
        };
        let midpoint = DVec2::from_array(self.start).midpoint(DVec2::from_array(self.end));
        let normal = chord.normalize().perp();
        let side = -arc.sweep.signum();
        let point = (midpoint + normal * (side * rise)).to_array();
        if !fits(point) {
            return Err(ResizeArcError::OutsideSketch);
        }
        let rebuilt = Arc::from_points(self.start, point, self.end)
            .map_err(|_| ResizeArcError::Unresolved)?;
        if (rebuilt.radius - radius).abs() > radius * 1e-8 {
            return Err(ResizeArcError::Unresolved);
        }
        Ok(point)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PointHandle {
    segment_id: usize,
    through: bool,
}

struct Segment {
    start: PointDraft,
    through: Option<PointDraft>,
    axis: Option<CadContourAxis>,
}

impl Segment {
    fn authored(&self) -> Result<CadContourSegment, String> {
        Ok(CadContourSegment {
            start: self.start.authored_coordinates()?,
            through: self
                .through
                .as_ref()
                .map(PointDraft::authored)
                .transpose()?,
            axis: self.axis,
        })
    }

    fn arc(&self, end: [f64; 2]) -> Option<Arc> {
        Arc::from_points(self.start.position, self.through.as_ref()?.position, end).ok()
    }

    fn problem(&self, end: [f64; 2]) -> Option<&'static str> {
        if !self.start.valid() || self.through.as_ref().is_some_and(|point| !point.valid()) {
            return Some("needs coordinates within ±1,000 m.");
        }
        shape_problem(
            self.start.position,
            self.through.as_ref().map(|point| point.position),
            end,
        )
    }
}

fn shape_problem(
    start: [f64; 2],
    through: Option<[f64; 2]>,
    end: [f64; 2],
) -> Option<&'static str> {
    if start == end {
        return Some("needs different start and end points.");
    }
    if let Some(through) = through {
        match Arc::from_points(start, through, end) {
            Err(ArcError::Repeated) => {
                return Some("needs three distinct points for a circular arc.");
            }
            Err(ArcError::Collinear) => {
                return Some("needs three non-collinear points for a circular arc.");
            }
            _ => {}
        }
    }
    None
}

fn segment_kind(arc: bool) -> &'static str {
    if arc { "Circular arc" } else { "Line" }
}

fn axis_label(axis: Option<CadContourAxis>) -> &'static str {
    match axis {
        None => "No constraint",
        Some(CadContourAxis::Horizontal) => "Horizontal",
        Some(CadContourAxis::Vertical) => "Vertical",
    }
}

fn suggested_through(start: [f64; 2], end: [f64; 2]) -> [f64; 2] {
    let start = DVec2::from_array(start);
    let end = DVec2::from_array(end);
    let middle = start.midpoint(end);
    let chord = end - start;
    let offset = DVec2::new(-chord.y, chord.x) * 0.25;
    [(middle + offset).to_array(), (middle - offset).to_array()]
        .into_iter()
        .find(|point| fits(*point))
        .unwrap_or(middle.to_array())
}

impl Default for Contour {
    fn default() -> Self {
        Self::semicircle([0.; 2], 0.03)
    }
}

impl Contour {
    pub(super) fn semicircle([x, y]: [f64; 2], radius: f64) -> Self {
        Self {
            segments: vec![
                Segment {
                    start: PointDraft::new(0, [x - radius, y]),
                    through: Some(PointDraft::new(0, [x, y + radius])),
                    axis: None,
                },
                Segment {
                    start: PointDraft::new(1, [x + radius, y]),
                    through: None,
                    axis: None,
                },
            ],
            selected: 0,
            next_id: MIN_SEGMENTS,
            drag: None,
            error: None,
            expressions: false,
            dimension: None,
        }
    }

    pub(super) fn from_cad(contour: &CadContour) -> Self {
        Self {
            segments: contour
                .segments()
                .iter()
                .zip(contour.evaluated_segments())
                .enumerate()
                .map(|(id, (segment, (start, _)))| Segment {
                    start: PointDraft::from_contour(id, &segment.start, start),
                    through: segment
                        .through
                        .as_ref()
                        .map(|point| PointDraft::from_cad(id, point)),
                    axis: segment.axis,
                })
                .collect(),
            selected: 0,
            next_id: contour.segments().len(),
            drag: None,
            error: None,
            expressions: false,
            dimension: None,
        }
    }

    pub(super) fn has_selected_line(&self) -> bool {
        self.segments
            .get(self.selected)
            .is_some_and(|segment| segment.through.is_none())
    }

    pub(super) fn selected_axis(&self) -> Option<CadContourAxis> {
        self.segments[self.selected].axis
    }

    pub(super) fn apply_axis(&mut self, axis: Option<CadContourAxis>) {
        self.error = self.change_axis(self.selected, axis).err();
    }

    pub(super) fn valid(&self) -> bool {
        self.problem().is_none()
            && self.dimension.as_ref().is_none_or(|draft| {
                self.segments[self.selected].start.id != draft.segment
                    || self.points(self.selected) != draft.points
                    || draft.fields.all_valid() && draft.error.is_none()
            })
    }

    pub(super) fn authored(&self) -> Result<CadProfile, String> {
        if let Some(error) = self.problem() {
            return Err(error);
        }
        self.model().map(CadProfile::Contour)
    }

    fn model(&self) -> Result<CadContour, String> {
        let segments = self
            .segments
            .iter()
            .map(Segment::authored)
            .collect::<Result<Vec<_>, _>>()?;
        CadContour::new(segments).map_err(|error| error.to_string())
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        parameters: Option<&BTreeMap<String, f64>>,
        topology_locked: bool,
        length_driven: bool,
    ) {
        self.use_expressions(parameters.is_some());
        if self.segments.is_empty() {
            ui.colored_label(theme::ERROR.color(), "Use 2 to 64 contour segments.");
            return;
        }
        self.show_selected(ui, parameters, topology_locked, length_driven);
        if let Some(error) = &self.error {
            ui.colored_label(theme::ERROR.color(), error);
        } else if let Some(error) = self.problem() {
            ui.colored_label(theme::ERROR.color(), error);
        }
    }

    pub(super) fn show_point(
        &mut self,
        ui: &mut egui::Ui,
        parameters: Option<&BTreeMap<String, f64>>,
        through: bool,
    ) {
        self.use_expressions(parameters.is_some());
        let index = self.selected;
        ui.push_id(("contour-segment", self.segments[index].start.id), |ui| {
            if through {
                self.show_through_point(ui, index, parameters);
            } else {
                self.show_start_point(ui, index, parameters);
            }
        });
        if let Some(error) = &self.error {
            ui.colored_label(theme::ERROR.color(), error);
        } else if let Some(error) = self.problem() {
            ui.colored_label(theme::ERROR.color(), error);
        }
    }

    fn use_expressions(&mut self, expressions: bool) {
        if self.expressions != expressions {
            self.expressions = expressions;
            for segment in &mut self.segments {
                segment.start.switch_view();
                if let Some(through) = &mut segment.through {
                    through.switch_view();
                }
            }
        }
    }

    fn show_segment_tools(&mut self, ui: &mut egui::Ui, topology_locked: bool) {
        ui.horizontal_wrapped(|ui| {
            let count = self.segments.len();
            let old_selection = self.selected;
            egui::ComboBox::from_id_salt("contour-segment")
                .selected_text(format!("Segment {} of {count}", self.selected + 1))
                .show_ui(ui, |ui| {
                    for (index, segment) in self.segments.iter().enumerate() {
                        let kind = segment_kind(segment.through.is_some());
                        let mut label = format!("{} · {kind}", index + 1);
                        if segment.axis.is_some() {
                            label.push_str(" · ");
                            label.push_str(axis_label(segment.axis));
                        }
                        ui.selectable_value(&mut self.selected, index, label);
                    }
                });
            if self.selected != old_selection {
                self.error = None;
            }
            let split = self.split();
            if widgets::button::action(
                ui,
                "Insert on segment",
                widgets::Action::Ordinary,
                count < MAX_SEGMENTS && split.is_some() && !topology_locked,
            )
            .on_disabled_hover_text("Remove line relationships before changing the outline.")
            .on_hover_text(
                "Split the selected line at its midpoint or the selected arc at its through point.",
            )
            .clicked()
                && let Some(split) = split
            {
                self.insert(split);
                self.error = None;
            }
            if widgets::button::action(
                ui,
                "Merge at Start",
                widgets::Action::Ordinary,
                self.segments.len() > MIN_SEGMENTS && !topology_locked,
            )
            .on_disabled_hover_text("Remove line relationships before changing the outline.")
            .on_hover_text("Remove this segment’s start point and reconnect the closed outline.")
            .clicked()
            {
                self.error = self.remove_selected().err();
            }
        });
        let index = self.selected;
        let was_arc = self.segments[index].through.is_some();
        let mut arc = was_arc;
        ui.add_enabled_ui(!topology_locked, |ui| {
            widgets::form::stacked_choice(
                ui,
                "segment-kind",
                "Segment type",
                segment_kind(was_arc),
                |ui| {
                    for choice in [false, true] {
                        widgets::form::menu_choice(ui, &mut arc, choice, segment_kind(choice));
                    }
                },
            )
        });
        if arc != was_arc {
            self.error = self.change_segment_type(index, arc).err();
        }
    }

    fn show_selected(
        &mut self,
        ui: &mut egui::Ui,
        parameters: Option<&BTreeMap<String, f64>>,
        topology_locked: bool,
        length_driven: bool,
    ) {
        let index = self.selected;
        let id = self.segments[index].start.id;
        ui.push_id(("contour-segment", id), |ui| {
            self.show_dimension(ui, index, length_driven);
            if self.segments[index].through.is_none() {
                self.show_axis_choice(ui, index);
            }

            let coordinates = ui.id().with("segment-coordinates");
            widgets::dialog::disclosure(ui, "Coordinates", coordinates, self.expressions, |ui| {
                self.show_start_point(ui, index, parameters);
                self.show_through_point(ui, index, parameters);
            });
        });
        let tools = ui.id().with("contour-tools");
        widgets::dialog::disclosure(ui, "Segment tools", tools, false, |ui| {
            self.show_segment_tools(ui, topology_locked);
        });
    }

    fn show_start_point(
        &mut self,
        ui: &mut egui::Ui,
        index: usize,
        parameters: Option<&BTreeMap<String, f64>>,
    ) {
        ui.strong("Start point");
        if let Ok(model) = self.model()
            && let Some(anchors) = model.anchors(index)
        {
            let linked_from = anchors.map(|driver| (driver != index).then_some(driver));
            let editable = if parameters.is_some() {
                linked_from.map(|driver| driver.is_none())
            } else {
                editable_axes(&model, index)
            };
            let start = &mut self.segments[index].start;
            let before = start.position;
            ui.push_id("start", |ui| {
                if let Some(parameters) = parameters {
                    start.show_expressions(
                        ui,
                        parameters,
                        linked_from,
                        ["X expression", "Y expression"],
                    );
                } else {
                    start.show_axes(ui, editable);
                }
            });
            let position = start.position;
            if position != before {
                self.move_start(&model, index, position, editable);
                self.error = None;
            }
            if parameters.is_none() && editable.contains(&false) {
                ui.weak("The constraint uses an expression for this coordinate.");
            }
        }
    }

    fn show_through_point(
        &mut self,
        ui: &mut egui::Ui,
        index: usize,
        parameters: Option<&BTreeMap<String, f64>>,
    ) {
        let end = self.end(index).position;
        let segment = &mut self.segments[index];
        if let Some(through) = &mut segment.through {
            ui.strong("Through point");
            let before = through.position;
            ui.push_id("through", |ui| {
                if let Some(parameters) = parameters {
                    through.show_expressions(
                        ui,
                        parameters,
                        [None; 2],
                        ["Through X expression", "Through Y expression"],
                    );
                } else {
                    through.show_axes(ui, [true; 2]);
                }
            });
            if through.position != before {
                self.error = None;
            }
            if let Err(ArcError::Unresolved) =
                Arc::from_points(segment.start.position, through.position, end)
                && segment.problem(end).is_none()
            {
                ui.weak("Arc preview is unavailable for these coordinates.");
            }
        }
    }

    fn points(&self, index: usize) -> SegmentPoints {
        let segment = &self.segments[index];
        SegmentPoints {
            start: segment.start.position,
            end: self.end(index).position,
            through: segment.through.as_ref().map(|point| point.position),
        }
    }

    pub(super) fn snap_targets(&self) -> impl Iterator<Item = snap::Target> + '_ {
        (0..self.segments.len()).flat_map(|index| {
            let points = self.points(index);
            snap::segment(points.start, points.through, points.end)
        })
    }

    pub(super) fn line_points(&self, index: usize) -> Option<[[f64; 2]; 2]> {
        self.segments.get(index)?.through.is_none().then(|| {
            let points = self.points(index);
            [points.start, points.end]
        })
    }

    pub(super) fn set_line_end(&mut self, index: usize, end: [f64; 2]) {
        let next = (index + 1) % self.segments.len();
        self.segments[next].start.set_position(end);
    }

    fn show_dimension(&mut self, ui: &mut egui::Ui, index: usize, length_driven: bool) {
        let reveal = super::PaletteTarget::Dimensions.take(ui);
        let id = self.segments[index].start.id;
        let points = self.points(index);
        let arc = self.segments[index].arc(points.end);
        let current = arc
            .as_ref()
            .map_or_else(|| points.chord().length(), |arc| arc.radius);
        let kind = if points.through.is_some() {
            "Arc radius"
        } else {
            "Line length"
        };
        let input = "contour-dimension";
        let editable = if length_driven {
            Err("Edit the reference segment to change this Equal length.".into())
        } else {
            self.can_resize_dimension(index)
        };
        if let Err(reason) = editable {
            self.dimension = None;
            if reveal {
                ui.scroll_to_cursor(Some(egui::Align::Center));
            }
            ui.label(kind);
            if arc.is_some() || points.through.is_none() {
                ui.strong(crate::ui::quantity::display_length(ui.ctx(), current));
            }
            ui.weak(reason);
            return;
        }
        if self
            .dimension
            .as_ref()
            .is_none_or(|draft| draft.segment != id || draft.points != points)
        {
            self.dimension = Some(Box::new(DimensionDraft {
                segment: id,
                points,
                fields: Fields::default(),
                error: None,
            }));
        }
        let draft = self.dimension.as_mut().expect("selected dimension draft");
        if reveal {
            ui.memory_mut(|memory| memory.request_focus(ui.id().with(input)));
            ui.scroll_to_cursor(Some(egui::Align::Center));
        }
        let value = super::sketch_size(ui, &mut draft.fields, input, kind, current);
        let result = if (value - current).abs() <= 8. * f64::EPSILON * current {
            Ok(())
        } else {
            self.resize_dimension(index, value, ui.ctx())
        };
        let points = self.points(index);
        let draft = self.dimension.as_mut().expect("selected dimension draft");
        draft.points = points;
        draft.error = result.err();
        if let Some(error) = &draft.error {
            ui.colored_label(theme::ERROR.color(), error);
        } else if points.through.is_some() {
            ui.weak("Keeps both endpoints fixed.");
        }
    }

    pub(super) fn can_resize_dimension(&self, index: usize) -> Result<(), String> {
        if let Some(through) = &self.segments[index].through {
            if self.segments[index].arc(self.end(index).position).is_none() {
                return Err(
                    "Set three distinct, non-collinear points to measure the radius.".into(),
                );
            }
            if !through
                .authored()
                .is_ok_and(|value| value.iter().all(CadLength::is_literal))
            {
                return Err("Edit the through-point expressions to change this radius.".into());
            }
        } else {
            length_anchors(&self.model()?, index)?;
        }
        Ok(())
    }

    fn resize_dimension(
        &mut self,
        index: usize,
        value: f64,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let points = self.points(index);
        if let Some(arc) = self.segments[index].arc(points.end) {
            self.resize_arc(index, points, &arc, value, ctx)
        } else {
            let resized = resize_line(&self.model()?, index, value)?;
            self.adopt_starts(&resized);
            Ok(())
        }
    }

    pub(super) fn apply_viewport_dimension(
        &mut self,
        kind: annotation::Kind,
        value: f64,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let index = self
            .segment_for_dimension(kind)
            .ok_or("Select the curve again to edit this dimension.")?;
        self.can_resize_dimension(index)?;
        self.resize_dimension(index, value, ctx)?;
        self.dimension = None;
        self.error = None;
        Ok(())
    }

    pub(super) fn dimension_kind(&self, index: usize) -> annotation::Kind {
        let segment = &self.segments[index];
        if segment.through.is_some() {
            annotation::Kind::Arc(segment.start.id)
        } else {
            annotation::Kind::Line(segment.start.id)
        }
    }

    pub(super) fn segment_for_dimension(&self, kind: annotation::Kind) -> Option<usize> {
        (0..self.segments.len()).find(|&index| self.dimension_kind(index) == kind)
    }

    pub(super) fn viewport_dimensions(&self, view: &Outline) -> Vec<annotation::Measurement> {
        let model = self.model();
        let winding = self.winding();
        self.segments
            .iter()
            .enumerate()
            .filter_map(|(index, segment)| {
                let points = self.points(index);
                let unavailable = if points.through.is_some() {
                    self.can_resize_dimension(index).err()
                } else {
                    model
                        .as_ref()
                        .map_err(Clone::clone)
                        .and_then(|contour| length_anchors(contour, index).map_err(str::to_owned))
                        .err()
                };
                let mut measurement = annotation::Measurement::curve(
                    view,
                    segment.start.id,
                    [points.start, points.end],
                    points.through,
                    unavailable,
                )?;
                measurement.geometry = measurement.geometry.outward(winding);
                Some(measurement)
            })
            .collect()
    }

    fn winding(&self) -> f64 {
        let Some(first) = self.segments.first() else {
            return 0.;
        };
        let origin = DVec2::from(first.start.position);
        self.segments
            .iter()
            .enumerate()
            .map(|(index, segment)| {
                let end = self.end(index).position;
                let a = DVec2::from(segment.start.position) - origin;
                let b = DVec2::from(end) - origin;
                // Twice the area of each chord contribution plus the circular segment it cuts off.
                a.perp_dot(b)
                    + segment
                        .arc(end)
                        .map_or(0., |arc| arc.radius.powi(2) * (arc.sweep - arc.sweep.sin()))
            })
            .sum()
    }

    fn resize_arc(
        &mut self,
        index: usize,
        points: SegmentPoints,
        arc: &Arc,
        radius: f64,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let through = points
            .resized_arc(arc, radius)
            .map_err(|error| match error {
                ResizeArcError::TooSmall(minimum) => format!(
                    "Use at least {} for these endpoints.",
                    crate::ui::quantity::display_length(ctx, minimum),
                ),
                ResizeArcError::OutsideSketch => "Keep sketch coordinates within ±1,000 m.".into(),
                ResizeArcError::Unresolved => {
                    "This radius cannot be resolved at the current coordinates.".into()
                }
            })?;
        self.segments[index]
            .through
            .as_mut()
            .expect("selected arc has a through point")
            .set_position(through);
        Ok(())
    }

    fn show_axis_choice(&mut self, ui: &mut egui::Ui, index: usize) {
        let previous = self.segments[index].axis;
        let mut axis = previous;
        widgets::form::stacked_choice(
            ui,
            "segment-axis",
            "Line constraint",
            axis_label(previous),
            |ui| {
                for choice in [
                    None,
                    Some(CadContourAxis::Horizontal),
                    Some(CadContourAxis::Vertical),
                ] {
                    widgets::form::menu_choice(ui, &mut axis, choice, axis_label(choice));
                }
            },
        );
        if axis != previous {
            self.apply_axis(axis);
        }
    }

    fn change_segment_type(&mut self, index: usize, arc: bool) -> Result<(), String> {
        if !arc
            && self.segments.len() == MIN_SEGMENTS
            && self
                .segments
                .iter()
                .enumerate()
                .all(|(other, segment)| other == index || segment.through.is_none())
        {
            return Err("A two-segment contour requires an arc.".into());
        }
        if arc && self.segments[index].axis.is_some() {
            self.change_axis(index, None)?;
        }
        let end = self.end(index).position;
        let segment = &mut self.segments[index];
        segment.through = arc.then(|| {
            PointDraft::new(
                segment.start.id,
                suggested_through(segment.start.position, end),
            )
        });
        Ok(())
    }

    fn change_axis(&mut self, index: usize, axis: Option<CadContourAxis>) -> Result<(), String> {
        let next = self
            .model()?
            .with_line_axis(index, axis)
            .map_err(|error| error.to_string())?;
        if axis.is_some() {
            let points = next.evaluated_segments().collect::<Vec<_>>();
            for (index, &(start, through)) in points.iter().enumerate() {
                let end = points[(index + 1) % points.len()].0;
                if let Some(problem) = shape_problem(start, through, end) {
                    return Err(format!("Segment {} {problem}", index + 1));
                }
            }
        }
        self.adopt_starts(&next);
        Ok(())
    }

    fn remove_selected(&mut self) -> Result<(), String> {
        let mut model = self.model()?;
        let previous = (self.selected + self.segments.len() - 1) % self.segments.len();
        for incident in [previous, self.selected] {
            if model.segments()[incident].axis.is_some() {
                model = model
                    .with_line_axis(incident, None)
                    .map_err(|error| error.to_string())?;
            }
        }
        let mut retained = model.segments().to_vec();
        retained.remove(self.selected);
        let next = CadContour::new(retained).map_err(|error| error.to_string())?;
        self.segments.remove(self.selected);
        self.selected = self.selected.min(self.segments.len() - 1);
        self.adopt_starts(&next);
        Ok(())
    }

    fn adopt_starts(&mut self, contour: &CadContour) {
        for ((draft, source), (position, _)) in self
            .segments
            .iter_mut()
            .zip(contour.segments())
            .zip(contour.evaluated_segments())
        {
            draft.start.adopt_contour(&source.start, position);
            draft.axis = source.axis;
        }
    }

    pub(super) fn adopt_dragged_contour(&mut self, contour: &CadContour) {
        self.adopt_starts(contour);
        for (segment, source) in self.segments.iter_mut().zip(contour.segments()) {
            if let (Some(point), Some(coordinates)) = (&mut segment.through, &source.through) {
                point.set_position(coordinates.each_ref().map(CadLength::metres));
            }
        }
        self.error = None;
    }

    fn move_start(
        &mut self,
        contour: &CadContour,
        index: usize,
        position: [f64; 2],
        editable: [bool; 2],
    ) {
        let Some(anchors) = contour.anchors(index) else {
            return;
        };
        for (index, segment) in self.segments.iter_mut().enumerate() {
            let Some(membership) = contour.anchors(index) else {
                continue;
            };
            let mut updated = segment.start.position;
            for coordinate in 0..2 {
                if editable[coordinate] && membership[coordinate] == anchors[coordinate] {
                    updated[coordinate] = position[coordinate];
                }
            }
            segment.start.set_position(updated);
        }
    }

    fn problem(&self) -> Option<String> {
        if !(MIN_SEGMENTS..=MAX_SEGMENTS).contains(&self.segments.len()) {
            return Some("Use 2 to 64 contour segments.".into());
        }
        if self.segments.len() == MIN_SEGMENTS
            && self
                .segments
                .iter()
                .all(|segment| segment.through.is_none())
        {
            return Some("A two-segment contour requires an arc.".into());
        }
        self.segments
            .iter()
            .enumerate()
            .find_map(|(index, segment)| {
                segment
                    .problem(self.end(index).position)
                    .map(|message| format!("Segment {} {message}", index + 1))
            })
            .or_else(|| self.model().err())
    }

    fn end(&self, index: usize) -> &PointDraft {
        &self.segments[(index + 1) % self.segments.len()].start
    }

    fn split(&self) -> Option<Split> {
        let segment = &self.segments[self.selected];
        let end = self.end(self.selected);
        if !segment.start.valid() || !end.valid() || segment.start.position == end.position {
            return None;
        }
        let Some(through) = &segment.through else {
            let [x, y] = segment.start.position;
            let [end_x, end_y] = end.position;
            return Some(Split::Line([x.midpoint(end_x), y.midpoint(end_y)]));
        };
        if !through.valid() {
            return None;
        }
        let arc = segment.arc(end.position)?;
        let first = arc.point(arc.through_fraction * 0.5);
        let second = arc.point(arc.through_fraction.midpoint(1.));
        (fits(first) && fits(second)).then_some(Split::Arc { first, second })
    }

    fn insert(&mut self, split: Split) {
        let id = self.next_id;
        self.next_id += 1;
        let original = &mut self.segments[self.selected];
        let inserted = match split {
            Split::Line(position) => {
                let mut start = PointDraft::new(id, position);
                if let Some(axis) = original.axis {
                    start.inherit(axis.coordinate());
                }
                Segment {
                    start,
                    through: None,
                    axis: original.axis,
                }
            }
            Split::Arc { first, second } => {
                let mut start = original
                    .through
                    .replace(PointDraft::new(original.start.id, first))
                    .expect("an arc's through point is present before splitting");
                // The original through point becomes the split point with its expression intact.
                start.id = id;
                Segment {
                    start,
                    through: Some(PointDraft::new(id, second)),
                    axis: None,
                }
            }
        };
        self.selected += 1;
        self.segments.insert(self.selected, inserted);
    }

    pub(super) fn outline(&self) -> Vec<[f64; 2]> {
        self.curves().flatten().collect()
    }

    pub(super) fn curves(&self) -> impl Iterator<Item = Vec<[f64; 2]>> {
        self.segments.iter().enumerate().map(|(index, segment)| {
            let start = segment.start.position;
            let end = self.end(index).position;
            match segment.arc(end) {
                Some(arc) => arc.outline(start, end),
                None => vec![start, end],
            }
        })
    }

    pub(super) fn control_points(&self) -> impl Iterator<Item = (usize, bool, [f64; 2])> + '_ {
        self.segments
            .iter()
            .enumerate()
            .flat_map(|(index, segment)| {
                std::iter::once((index, false, segment.start.position)).chain(
                    segment
                        .through
                        .iter()
                        .map(move |point| (index, true, point.position)),
                )
            })
    }

    pub(super) fn select_segment(&mut self, segment: usize) {
        self.selected = segment;
    }

    pub(super) fn segment_is_arc(&self, segment: usize) -> bool {
        self.segments[segment].through.is_some()
    }

    pub(super) fn segment_selection(&self) -> (usize, usize) {
        (self.selected, self.segments.len())
    }

    fn markers(&self) -> impl Iterator<Item = (PointHandle, [f64; 2])> + '_ {
        self.segments.iter().flat_map(|segment| {
            std::iter::once((
                PointHandle {
                    segment_id: segment.start.id,
                    through: false,
                },
                segment.start.position,
            ))
            .chain(segment.through.iter().map(move |point| {
                (
                    PointHandle {
                        segment_id: segment.start.id,
                        through: true,
                    },
                    point.position,
                )
            }))
        })
    }

    fn segment_index(&self, handle: PointHandle) -> Option<usize> {
        self.segments
            .iter()
            .position(|segment| segment.start.id == handle.segment_id)
    }

    pub(super) fn thumbnail(&mut self, ui: &mut egui::Ui) {
        let bounds = self
            .curves()
            .flatten()
            .chain(self.markers().map(|(_, point)| point));
        let Some(mut view) = Outline::new_interactive(ui, bounds) else {
            self.drag = None;
            return;
        };
        self.canvas(ui, &mut view);
    }

    pub(super) fn canvas(&mut self, ui: &egui::Ui, view: &mut Outline) {
        if self.segments.is_empty() {
            self.drag = None;
            return;
        }
        self.drag_point(ui, view);
        let curves = self
            .curves()
            .map(|curve| {
                curve
                    .into_iter()
                    .map(|point| view.project(point))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        if ui.is_enabled()
            && view.response.clicked()
            && let Some(pointer) = view.response.interact_pointer_pos()
        {
            if let Some(index) = PointDrag::hit(view, pointer, self.markers())
                .and_then(|handle| self.segment_index(handle))
            {
                self.selected = index;
            } else if let Some((index, _)) = curves
                .iter()
                .enumerate()
                .flat_map(|(index, curve)| {
                    curve
                        .windows(2)
                        .map(move |edge| (index, screen_distance_sq(pointer, edge[0], edge[1])))
                })
                .filter(|(_, distance)| *distance <= 64.)
                .min_by(|(_, a), (_, b)| a.total_cmp(b))
            {
                self.selected = index;
            }
        }

        for (index, curve) in curves.into_iter().enumerate() {
            let (width, color) = if index == self.selected {
                (2.5, theme::ACCENT.color())
            } else {
                (1.5, view.line_color())
            };
            view.painter
                .add(egui::Shape::line(curve, egui::Stroke::new(width, color)));
        }
        self.paint_constraints(view, |_| {});
        let hovered = ui
            .is_enabled()
            .then(|| view.response.hover_pos())
            .flatten()
            .and_then(|pointer| PointDrag::hit(view, pointer, self.markers()));
        let selected = self.segments[self.selected].start.id;
        for (handle, point) in self.markers() {
            let color = if handle.segment_id == selected || hovered == Some(handle) {
                theme::ACCENT.color()
            } else {
                view.line_color()
            };
            let position = view.project(point);
            if handle.through {
                view.painter
                    .circle_stroke(position, 4., egui::Stroke::new(1.5, color));
            } else {
                view.painter.circle_filled(position, 3., color);
            }
        }
    }

    pub(super) fn drag_point(
        &mut self,
        ui: &egui::Ui,
        view: &mut Outline,
    ) -> Option<(usize, bool)> {
        let markers = self.markers().collect::<Vec<_>>();
        let (handle, position) = PointDrag::update(&mut self.drag, view, ui, markers)?;
        let index = self.segment_index(handle)?;
        self.selected = index;
        if handle.through {
            if let Some(point) = &mut self.segments[index].through {
                point.set_position(position);
            }
        } else if let Ok(contour) = self.model() {
            self.move_start(&contour, index, position, editable_axes(&contour, index));
        }
        self.error = None;
        Some((index, handle.through))
    }

    pub(super) fn axis_glyphs<'a>(
        &'a self,
        view: &'a Outline,
    ) -> impl Iterator<Item = (usize, CadContourAxis, egui::Pos2)> + 'a {
        self.segments
            .iter()
            .enumerate()
            .filter_map(move |(index, segment)| {
                let axis = segment.axis?;
                let start = view.project(segment.start.position);
                let end = view.project(self.end(index).position);
                if start.distance_sq(end) < 44. * 44. {
                    return None;
                }
                let center = start.lerp(end, 0.22) + (end - start).normalized().rot90() * 12.;
                view.response
                    .rect
                    .shrink(8.)
                    .contains(center)
                    .then_some((index, axis, center))
            })
    }

    pub(super) fn paint_constraints(&self, view: &Outline, mut record: impl FnMut(egui::Rect)) {
        for (_, axis, center) in self.axis_glyphs(view) {
            let bounds = egui::Rect::from_center_size(center, egui::vec2(16., 16.));
            record(bounds);
            view.painter.rect_filled(bounds, 3., theme::RAISED.color());
            view.painter.text(
                center,
                egui::Align2::CENTER_CENTER,
                match axis {
                    CadContourAxis::Horizontal => "H",
                    CadContourAxis::Vertical => "V",
                },
                egui::FontId::proportional(11.),
                theme::TEXT.color(),
            );
        }
    }
}

fn length_anchors(contour: &CadContour, index: usize) -> Result<[usize; 2], &'static str> {
    let next = (index + 1) % contour.segments().len();
    let anchors = contour.anchors(next).expect("contour endpoint");
    let start = contour
        .evaluated_segments()
        .nth(index)
        .expect("contour start")
        .0;
    let end = contour
        .evaluated_segments()
        .nth(next)
        .expect("contour end")
        .0;
    if start == end {
        return Err("Move one endpoint before setting the length.");
    }
    for (axis, anchor) in anchors.into_iter().enumerate() {
        if start[axis] != end[axis]
            && contour.segments()[anchor].start[axis]
                .as_ref()
                .is_some_and(|coordinate| !coordinate.is_literal())
        {
            return Err("Edit the endpoint expression to change this length.");
        }
    }
    Ok(anchors)
}

fn resize_line(contour: &CadContour, index: usize, length: f64) -> Result<CadContour, String> {
    if !super::valid_dimension(length) {
        return Err("Use a length from 1 µm to 1,000 m.".into());
    }
    let anchors = length_anchors(contour, index)?;
    let count = contour.segments().len();
    let points = contour.evaluated_segments().collect::<Vec<_>>();
    let start = DVec2::from_array(points[index].0);
    let end = DVec2::from_array(points[(index + 1) % count].0);
    let target = start + (end - start).normalize() * length;
    if !fits(target.to_array()) {
        return Err("Keep sketch coordinates within ±1,000 m.".into());
    }
    let mut segments = contour.segments().to_vec();
    for (axis, anchor) in anchors.into_iter().enumerate() {
        if start[axis] != end[axis] {
            segments[anchor].start[axis] = CadLength::literal_metres(target[axis]);
        }
    }
    let resized = CadContour::new(segments).map_err(|error| error.to_string())?;
    let result = resized.evaluated_segments().collect::<Vec<_>>();
    for (index, &(start, through)) in result.iter().enumerate() {
        if let Some(problem) = shape_problem(start, through, result[(index + 1) % count].0) {
            return Err(format!("Segment {} {problem}", index + 1));
        }
    }
    Ok(resized)
}

fn editable_axes(contour: &CadContour, vertex: usize) -> [bool; 2] {
    let Some(anchors) = contour.anchors(vertex) else {
        return [false; 2];
    };
    std::array::from_fn(|coordinate| {
        let anchor = anchors[coordinate];
        let shared = (0..contour.segments().len()).any(|other| {
            other != vertex
                && contour
                    .anchors(other)
                    .is_some_and(|membership| membership[coordinate] == anchor)
        });
        !shared
            || contour.segments()[anchor].start[coordinate]
                .as_ref()
                .is_some_and(CadLength::is_literal)
    })
}

enum Split {
    Line([f64; 2]),
    Arc { first: [f64; 2], second: [f64; 2] },
}

pub(super) fn arc_outline(
    start: [f64; 2],
    through: [f64; 2],
    end: [f64; 2],
) -> Result<Vec<[f64; 2]>, &'static str> {
    let arc = Arc::from_points(start, through, end).map_err(|error| match error {
        ArcError::Repeated => "Choose three distinct points for the circular arc.",
        ArcError::Collinear => "Choose an endpoint off the line through the first two points.",
        ArcError::Unresolved => "Choose points that define a resolvable circular arc.",
    })?;
    Ok(arc.outline(start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arc_radius_preserves_both_endpoints_and_the_selected_bend() {
        for (start, end) in [([-0.02, 0.], [0.02, 0.]), ([0.02, 0.], [-0.02, 0.])] {
            for (height, major) in [(0.01, false), (0.02, false), (0.05, true), (-0.05, true)] {
                let through = [0., height];
                let points = SegmentPoints {
                    start,
                    end,
                    through: Some(through),
                };
                let arc = Arc::from_points(start, through, end).unwrap();
                assert_eq!(
                    points.resized_arc(&arc, 0.019),
                    Err(ResizeArcError::TooSmall(0.02))
                );
                for radius in [0.02, 0.05, 0.2] {
                    let through = points.resized_arc(&arc, radius).unwrap();
                    let resized = Arc::from_points(start, through, end).unwrap();
                    assert!((resized.radius - radius).abs() < 1e-12);
                    assert_eq!(through[1].signum(), height.signum());
                    assert_eq!(resized.sweep.signum(), arc.sweep.signum());
                    if radius > 0.02 {
                        assert_eq!(resized.sweep.abs() > PI, major);
                    }
                }
            }
        }
    }

    fn bracket() -> CadContour {
        let vertices = [
            [0., 0.],
            [70., 0.],
            [70., 20.],
            [26., 20.],
            [26., 52.],
            [0., 52.],
        ];
        let segments = vertices
            .into_iter()
            .map(|point| {
                CadContourSegment::unconstrained(
                    point.map(|mm| CadLength::literal_metres(mm / 1000.).unwrap()),
                    None,
                )
            })
            .collect();
        let mut contour = CadContour::new(segments).unwrap();
        for index in 0..vertices.len() {
            let axis = if index % 2 == 0 {
                CadContourAxis::Horizontal
            } else {
                CadContourAxis::Vertical
            };
            contour = contour.with_line_axis(index, Some(axis)).unwrap();
        }
        contour
    }

    #[test]
    fn line_length_keeps_start_and_moves_the_linked_corner() {
        let original = bracket();
        let resized = resize_line(&original, 0, 0.075).unwrap();
        let vertices = resized.evaluated_segments().map(|(start, _)| start);
        assert_eq!(
            vertices.collect::<Vec<_>>(),
            [
                [0., 0.],
                [0.075, 0.],
                [0.075, 0.020],
                [0.026, 0.020],
                [0.026, 0.052],
                [0., 0.052],
            ],
        );
        assert!(
            resized
                .segments()
                .iter()
                .zip(original.segments())
                .all(|(after, before)| after.axis == before.axis)
        );
        assert!(resize_line(&original, 0, 0.026).is_err());
        assert!(resize_line(&original, 0, 0.).is_err());
    }

    #[test]
    fn line_length_preserves_an_expression_driven_coordinate() {
        let contour = bracket();
        let driver = contour.anchors(1).unwrap()[0];
        let mut segments = contour.segments().to_vec();
        segments[driver].start[0] = Some(
            CadLength::parse_expression("width", &BTreeMap::from([("width".to_owned(), 0.07)]))
                .unwrap(),
        );
        let original = CadContour::new(segments).unwrap();
        assert!(resize_line(&original, 0, 0.075).is_err());
        let resized = resize_line(&original, 1, 0.024).unwrap();
        assert_eq!(
            resized.segments()[driver].start[0],
            original.segments()[driver].start[0]
        );
    }
}
