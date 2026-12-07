use super::{
    Draft, ObjectId, Outline, Selection, egui, outline_distance_sq, points, selection, theme,
    widgets,
};
use crate::construction::cad_task;
use crate::source::{
    CadLength, CadPlane, CadSketchPlane, ComponentSketch, SketchPointSymmetry, SketchSegmentRef,
    SketchSymmetryAxis,
};
use crate::ui::icons::{self, Icon};
use std::collections::BTreeMap;

const PLANE: CadSketchPlane = CadSketchPlane::Principal(CadPlane::Xy);
const MIRROR_LINE: usize = 2;

pub(in crate::construction::sketch) struct PointSymmetry {
    axis: Option<SketchSymmetryAxis>,
    points: [Option<usize>; 2],
    picking: Option<usize>,
    preview: Option<Result<(ComponentSketch, usize), String>>,
    notice: Option<&'static str>,
}

impl PointSymmetry {
    pub(in crate::construction::sketch) fn title(&self) -> &'static str {
        match self.axis {
            Some(SketchSymmetryAxis::X) => "Symmetry across X",
            Some(SketchSymmetryAxis::Y) => "Symmetry across Y",
            _ => "Symmetry",
        }
    }

    pub(in crate::construction::sketch) fn panel(
        &mut self,
        ui: &mut egui::Ui,
        draft: &Draft,
    ) -> cad_task::Actions {
        cad_task::body(ui, |ui| {
            for (slot, (label, point)) in ["First point", "Second point"]
                .into_iter()
                .zip(self.points)
                .enumerate()
            {
                ui.push_id(slot, |ui| {
                    let value = point.map(|index| draft.reference_points[index].label());
                    if widgets::form::control_row(ui, label, |ui, _| {
                        cad_task::selection_button(
                            ui,
                            value.as_deref().unwrap_or("Select Sketch point"),
                            true,
                            self.picking == Some(slot),
                        )
                    }) {
                        self.picking = Some(slot);
                        self.notice = None;
                    }
                });
            }
            if self
                .axis
                .as_ref()
                .and_then(SketchSymmetryAxis::name)
                .is_none()
            {
                let mirror = self
                    .axis
                    .as_ref()
                    .and_then(SketchSymmetryAxis::segment)
                    .map(|line| draft.segment_label(line));
                if widgets::form::control_row(ui, "Mirror line", |ui, _| {
                    cad_task::selection_button(
                        ui,
                        mirror.as_deref().unwrap_or("Select straight line"),
                        true,
                        self.picking == Some(MIRROR_LINE),
                    )
                }) {
                    self.picking = Some(MIRROR_LINE);
                    self.notice = None;
                }
            }
            if let Some(notice) = self.notice {
                ui.colored_label(theme::WARNING.color(), notice);
            } else if let Some(Err(error)) = &self.preview {
                ui.colored_label(theme::ERROR.color(), error);
            }
        });
        cad_task::actions(
            ui,
            "Add Symmetry",
            self.preview.as_ref().is_some_and(Result::is_ok),
        )
    }

    pub(in crate::construction::sketch) fn apply(self, draft: &mut Draft) {
        let Some(Ok((resolved, freedoms))) = self.preview else {
            return;
        };
        draft.focus(None);
        for index in self.points.into_iter().flatten() {
            draft.set_pick(
                Some(selection::Pick::new(
                    Selection::Point(index),
                    selection::Picked::Whole,
                )),
                true,
            );
        }
        draft
            .point_symmetries
            .clone_from(&resolved.point_symmetries);
        draft.adopt_solved_points(&resolved, freedoms);
    }

    pub(in crate::construction::sketch) fn canvas(
        &mut self,
        draft: &Draft,
        ui: &egui::Ui,
        view: &Outline,
    ) {
        let pointer = view.response.hover_pos().filter(|_| ui.is_enabled());
        let picking_line = self.picking == Some(MIRROR_LINE);
        let nearby = pointer
            .filter(|_| self.picking.is_some() && !picking_line)
            .and_then(|pointer| {
                draft
                    .reference_points
                    .iter()
                    .enumerate()
                    .filter_map(|(index, point)| {
                        let distance =
                            pointer.distance_sq(view.project(point.coordinates.position));
                        (distance <= 64.).then_some((index, distance))
                    })
                    .min_by(|(_, a), (_, b)| a.total_cmp(b))
                    .map(|(index, _)| index)
            });
        let hovered_line = pointer.filter(|_| picking_line).and_then(|pointer| {
            draft
                .mirror_lines()
                .into_iter()
                .filter_map(|(line, points)| {
                    let distance = outline_distance_sq(view, pointer, points)?;
                    (distance <= 64.).then_some((line, distance))
                })
                .min_by(|(_, a), (_, b)| a.total_cmp(b))
                .map(|(line, _)| line)
        });
        if let Some(slot) = self.picking
            && ui.is_enabled()
            && view.response.clicked_by(egui::PointerButton::Primary)
            && !crate::ui::click_modifiers(ui.ctx(), &view.response).alt
        {
            if picking_line {
                self.pick_line(draft, hovered_line.clone());
            } else {
                self.pick(draft, slot, nearby);
            }
            ui.ctx().request_repaint();
        }
        let accent = theme::ACCENT.color();
        for index in self.points.into_iter().flatten().chain(nearby) {
            let center = view.project(draft.reference_points[index].coordinates.position);
            view.painter
                .circle_stroke(center, 7., egui::Stroke::new(1.5, accent));
        }
        for line in self
            .axis
            .as_ref()
            .and_then(SketchSymmetryAxis::segment)
            .into_iter()
            .chain(hovered_line.as_ref())
        {
            if let Some(points) = draft.line_points(line) {
                view.painter.line_segment(
                    points.map(|point| view.project(point)),
                    egui::Stroke::new(2.5, accent),
                );
            }
        }
        if let Some(Ok((resolved, _))) = &self.preview {
            for (current, solved) in draft.reference_points.iter().zip(&resolved.points) {
                let from = view.project(current.coordinates.position);
                let to = view.project(solved.metres());
                if from.distance_sq(to) > 1. {
                    view.painter
                        .line_segment([from, to], egui::Stroke::new(1., accent));
                    super::super::paint_reference_point(
                        &view.painter,
                        to,
                        egui::Stroke::new(2., accent),
                    );
                }
            }
        }
    }

    fn pick(&mut self, draft: &Draft, slot: usize, point: Option<usize>) {
        let Some(point) = point else {
            self.notice = Some("Pick a named Sketch point (diamond).");
            return;
        };
        if self.points[1 - slot] == Some(point) {
            self.notice = Some("Choose a different Sketch point.");
            return;
        }
        self.points[slot] = Some(point);
        self.refresh_preview(draft);
    }

    fn pick_line(&mut self, draft: &Draft, line: Option<SketchSegmentRef>) {
        let Some(line) = line else {
            self.notice = Some("Pick a straight Sketch segment or construction line.");
            return;
        };
        self.axis = Some(SketchSymmetryAxis::Segment(line));
        self.refresh_preview(draft);
    }

    fn refresh_preview(&mut self, draft: &Draft) {
        self.picking = self
            .points
            .iter()
            .position(Option::is_none)
            .or_else(|| self.axis.is_none().then_some(MIRROR_LINE));
        self.notice = None;
        self.preview = self.points[0]
            .zip(self.points[1])
            .zip(self.axis.clone())
            .map(|((first, second), axis)| draft.preview_point_symmetry(axis, [first, second]));
    }
}

impl Draft {
    fn selected_points(&self) -> impl Iterator<Item = &points::ReferencePoint> {
        self.selection.iter().filter_map(|pick| match pick.item {
            Selection::Point(index) => self.reference_points.get(index),
            _ => None,
        })
    }

    pub(in crate::construction::sketch) fn can_start_symmetry(&self, needs_line: bool) -> bool {
        self.reference_points.len() >= 2
            && self.point_symmetries.len() < ComponentSketch::MAX_POINT_SYMMETRIES
            && (!needs_line || !self.mirror_lines().is_empty())
    }

    pub(in crate::construction::sketch) fn start_symmetry(
        &self,
        axis: Option<SketchSymmetryAxis>,
    ) -> PointSymmetry {
        let selected = self
            .selection
            .iter()
            .filter_map(|pick| match pick.item {
                Selection::Point(index) => Some(index),
                _ => None,
            })
            .collect::<Vec<_>>();
        let points = match selected.as_slice() {
            [first, second] => [Some(*first), Some(*second)],
            [first] => [Some(*first), None],
            _ => [None, None],
        };
        let axis = axis.or_else(|| {
            let mut selected_lines = self
                .selection
                .iter()
                .filter_map(|&pick| self.line_from_pick(pick));
            let line = selected_lines.next()?;
            selected_lines
                .next()
                .is_none()
                .then_some(SketchSymmetryAxis::Segment(line))
        });
        let mut session = PointSymmetry {
            axis,
            points,
            picking: None,
            preview: None,
            notice: None,
        };
        session.refresh_preview(self);
        session
    }

    fn preview_point_symmetry(
        &self,
        axis: SketchSymmetryAxis,
        [first, second]: [usize; 2],
    ) -> Result<(ComponentSketch, usize), String> {
        let mut candidate = self.authored(PLANE)?;
        candidate.point_symmetries.push(SketchPointSymmetry {
            first: self.reference_points[first].id.clone(),
            second: self.reference_points[second].id.clone(),
            axis,
        });
        let freedoms = candidate.solve_point_symmetries(None)?;
        Ok((candidate, freedoms))
    }

    pub(super) fn point_has_symmetry(&self, id: &ObjectId) -> bool {
        self.point_symmetries
            .iter()
            .any(|relation| relation.references(id))
    }

    pub(super) fn uses_mirror_line(&self, owner: &ObjectId) -> bool {
        self.point_symmetries
            .iter()
            .filter_map(|relation| relation.axis.segment())
            .any(|line| &line.owner == owner)
    }

    pub(super) fn segment_label(&self, line: &SketchSegmentRef) -> String {
        if self
            .construction_lines
            .iter()
            .any(|guide| guide.id == line.owner)
        {
            return line.owner.to_string();
        }
        let label = self
            .profiles
            .iter()
            .find(|profile| profile.id == line.owner)
            .map(|profile| profile.label())
            .unwrap_or_else(|| line.owner.to_string());
        format!("{label} · Segment {}", line.edge + 1)
    }

    pub(super) fn move_symmetric_point(
        &mut self,
        index: usize,
        target: [f64; 2],
    ) -> Result<Option<&'static str>, String> {
        if !target
            .iter()
            .all(|coordinate| CadLength::literal_metres(*coordinate).is_some())
        {
            return Err("Keep Sketch coordinates within ±1,000 m.".into());
        }
        let mut candidate = self.authored_geometry(PLANE)?;
        let point = &self.reference_points[index];
        let freedoms = candidate.solve_point_symmetries(Some((&point.id, target)))?;
        self.adopt_solved_points(&candidate, freedoms);
        let actual = self.reference_points[index].coordinates.position;
        let guided = actual
            .iter()
            .zip(target)
            .any(|(actual, target)| (actual - target).abs() > 1e-8);
        Ok(guided.then_some("Point movement follows its Sketch constraints."))
    }

    pub(super) fn adopt_solved_points(&mut self, resolved: &ComponentSketch, freedoms: usize) {
        for (draft, point) in self.reference_points.iter_mut().zip(&resolved.points) {
            draft
                .coordinates
                .set_position(point.position.each_ref().map(CadLength::metres));
        }
        self.point_freedoms = (!self.point_symmetries.is_empty()).then_some(freedoms);
    }

    pub(super) fn show_solved_point(&mut self, ui: &mut egui::Ui, index: usize) {
        let point = &mut self.reference_points[index];
        let before = point.authored();
        ui.push_id(&point.id, |ui| {
            point.coordinates.show_axes(ui, [true; 2]);
            if !self.parameters.is_empty() {
                widgets::dialog::disclosure(
                    ui,
                    "Coordinate expressions",
                    ui.id().with("point-expressions"),
                    false,
                    |ui| {
                        let parameters =
                            crate::construction::cad_parameter_values(&self.parameters, &[]);
                        point.coordinates.show_expressions(
                            ui,
                            &parameters,
                            [None; 2],
                            ["X expression", "Y expression"],
                        );
                    },
                );
            }
        });
        if self.point_has_symmetry(&self.reference_points[index].id)
            && let (Ok(before), Ok(after)) = (before, self.reference_points[index].authored())
            && before != after
        {
            match self.move_symmetric_point(index, after.position.each_ref().map(CadLength::metres))
            {
                Ok(notice) => self.point_symmetry_notice = notice.map(str::to_owned),
                Err(error) => {
                    self.reference_points[index] = points::ReferencePoint::from_source(&before);
                    self.point_symmetry_notice = Some(error);
                }
            }
        }
    }

    pub(in crate::construction::sketch) fn show_point_symmetry_status(&self, ui: &mut egui::Ui) {
        if let Some(message) = &self.point_symmetry_notice {
            ui.colored_label(theme::ERROR.color(), message);
        } else if let Some(freedoms) = self.point_freedoms {
            ui.weak(match freedoms {
                0 => "Symmetric points are fully constrained".to_owned(),
                1 => "Symmetric points · 1 degree of freedom".to_owned(),
                count => format!("Symmetric points · {count} degrees of freedom"),
            });
        }
    }

    pub(in crate::construction::sketch) fn show_selected_symmetry(&mut self, ui: &mut egui::Ui) {
        let selected = self
            .selected_points()
            .map(|point| &point.id)
            .collect::<Vec<_>>();
        let selected_lines = self
            .selection
            .iter()
            .filter_map(|&pick| self.line_from_pick(pick))
            .collect::<Vec<_>>();
        let mut remove = None;
        let mut shown = false;
        for (index, relation) in self.point_symmetries.iter().enumerate() {
            let line = relation.axis.segment();
            if !selected.iter().any(|id| relation.references(id))
                && !line.is_some_and(|line| selected_lines.contains(line))
            {
                continue;
            }
            shown = true;
            let label = relation.axis.name().map_or_else(
                || "Symmetry".to_owned(),
                |axis| format!("Symmetry across {}", axis.to_ascii_uppercase()),
            );
            ui.push_id(("point-symmetry", index), |ui| {
                egui::containers::Sides::new().height(30.).show(
                    ui,
                    |ui| {
                        ui.strong(&label);
                    },
                    |ui| {
                        if widgets::button::toolbar_icon(
                            ui,
                            Icon::Clear,
                            &format!("Remove {label}"),
                            "Remove the relationship and keep both points.",
                            None,
                            true,
                        )
                        .clicked()
                        {
                            remove = Some(index);
                        }
                    },
                );
                ui.weak(format!("{} · {}", relation.first, relation.second));
                if let Some(line) = line {
                    widgets::form::control_row(ui, "Mirror line", |ui, _| {
                        ui.label(self.segment_label(line))
                    });
                }
            });
        }
        if shown {
            ui.separator();
        }
        if let Some(index) = remove {
            self.point_symmetries.remove(index);
            self.point_freedoms = self
                .authored_geometry(PLANE)
                .ok()
                .and_then(|mut candidate| {
                    (!candidate.point_symmetries.is_empty())
                        .then(|| candidate.solve_point_symmetries(None).ok())
                        .flatten()
                });
            self.point_symmetry_notice = None;
        }
    }

    pub(super) fn paint_point_symmetries(&self, view: &Outline, occupied: &mut Vec<egui::Rect>) {
        let mut placed = BTreeMap::<&ObjectId, usize>::new();
        let mut lines = BTreeMap::<&SketchSegmentRef, usize>::new();
        for relation in &self.point_symmetries {
            for id in [&relation.first, &relation.second] {
                let Some(point) = self.reference_points.iter().find(|point| &point.id == id) else {
                    continue;
                };
                let count = placed.entry(id).or_default();
                let center = view.project(point.coordinates.position)
                    + egui::vec2(13. + *count as f32 * 19., 13.);
                *count += 1;
                paint_symmetry_marker(view, occupied, center);
            }
            if let Some(line) = relation.axis.segment()
                && let Some(points) = self.line_points(line)
            {
                let [a, b] = points.map(|point| view.project(point));
                let count = lines.entry(line).or_default();
                let direction = (b - a).normalized();
                let center = a.lerp(b, 0.45) + direction.rot90() * (12. + *count as f32 * 19.);
                *count += 1;
                paint_symmetry_marker(view, occupied, center);
            }
        }
    }
}

fn paint_symmetry_marker(view: &Outline, occupied: &mut Vec<egui::Rect>, center: egui::Pos2) {
    let rect = egui::Rect::from_center_size(center, egui::Vec2::splat(16.));
    let color = theme::ACCENT.color();
    occupied.push(rect);
    view.painter.rect(
        rect,
        3.,
        theme::CANVAS.color(),
        egui::Stroke::new(1., color),
        egui::StrokeKind::Inside,
    );
    icons::paint_sized(&view.painter, center, Icon::Constraint, color, 12.);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preselected_mirror_line_survives_drag_and_remapping() {
        use super::super::Point;
        use crate::source::SketchPathSegment;
        use selection::{Pick, Picked};

        let mut sketch = Draft::new(ObjectId::new("layout").unwrap(), "Layout".into(), &[]);
        let lengths = |position: [f64; 2]| position.map(|x| CadLength::literal_metres(x).unwrap());
        sketch
            .add_path(
                lengths([-0.03, -0.015]),
                vec![
                    SketchPathSegment {
                        end: lengths([0., -0.015]),
                        through: None,
                    },
                    SketchPathSegment {
                        end: lengths([0., 0.015]),
                        through: None,
                    },
                ],
            )
            .unwrap();
        for point in [[-0.017, 0.006], [0.017, 0.006]] {
            sketch.add_point(point, None).unwrap();
        }
        let path = Selection::OpenPath(0);
        let line = Pick::new(path, Picked::Segment(1));
        sketch.set_pick(Some(line), false);
        sketch.set_pick(Some(Pick::new(Selection::Point(1), Picked::Whole)), true);
        let mut session = sketch.start_symmetry(None);
        assert_eq!(session.picking, Some(1));
        session.pick(&sketch, 1, Some(0));
        assert!(session.preview.as_ref().is_some_and(Result::is_ok));
        session.apply(&mut sketch);
        sketch
            .move_point(
                Pick::new(path, Picked::Point(Point::Vertex(2))),
                [0.009, 0.02],
            )
            .unwrap();
        let state = sketch.authored_geometry(PLANE).unwrap();
        let line_ref = state.point_symmetries[0].axis.segment().unwrap();
        assert_eq!(
            state.straight_segment(line_ref),
            Some([[0., -0.015], [0.009, 0.02]])
        );
        assert!((state.points[0].metres()[1] - state.points[1].metres()[1]).abs() > 0.001);
        sketch.set_pick(Some(Pick::new(path, Picked::Segment(0))), false);
        assert!(sketch.remove_picked(|_| false));
        let edited = sketch.authored_geometry(PLANE).unwrap();
        let moved_ref = edited.point_symmetries[0].axis.segment().unwrap();
        assert_eq!(moved_ref.edge, 0);
        assert_eq!(
            edited.straight_segment(moved_ref),
            state.straight_segment(line_ref)
        );
        sketch.set_pick(Some(Pick::new(path, Picked::Segment(0))), false);
        assert!(!sketch.remove_picked(|_| false));
        assert_eq!(sketch.authored_geometry(PLANE).unwrap(), edited);
    }

    #[test]
    fn symmetry_picker_previews_every_order_and_replaces_only_the_active_point() {
        use selection::{Pick, Picked};

        let draft = || {
            let mut draft = Draft::new(ObjectId::new("layout").unwrap(), "Layout".into(), &[]);
            for position in [
                [-0.02, -0.01],
                [0.024, -0.007],
                [-0.017, 0.011],
                [0.019, 0.016],
            ] {
                draft.add_point(position, None).unwrap();
            }
            draft.focus(None);
            draft
        };
        let pick = |index| Some(Pick::new(Selection::Point(index), Picked::Whole));
        for axis in [SketchSymmetryAxis::X, SketchSymmetryAxis::Y] {
            for first in 0..4 {
                for second in (0..4).filter(|index| *index != first) {
                    let mut sketch = draft();
                    let source = sketch.authored_geometry(PLANE).unwrap();
                    let mut command = sketch.start_symmetry(Some(axis.clone()));
                    assert_eq!(command.picking, Some(0));
                    command.pick(&sketch, 0, None);
                    assert!(command.notice.is_some());
                    command.pick(&sketch, 0, Some(first));
                    assert_eq!(command.picking, Some(1));
                    command.pick(&sketch, 1, Some(first));
                    assert_eq!(command.points, [Some(first), None]);
                    assert!(command.preview.is_none());
                    command.pick(&sketch, 1, Some(second));
                    assert_eq!(command.picking, None);
                    assert_eq!(sketch.authored_geometry(PLANE).unwrap(), source);
                    let replacement = (0..4)
                        .find(|index| ![first, second].contains(index))
                        .unwrap();
                    command.pick(&sketch, 0, Some(replacement));
                    sketch.set_pick(pick(replacement), false);
                    assert_eq!(sketch.start_symmetry(Some(axis.clone())).picking, Some(1));
                    sketch.set_pick(pick(second), true);
                    let preselected = sketch.start_symmetry(Some(axis.clone()));
                    assert_eq!(preselected.points, command.points);
                    assert_eq!(preselected.preview, command.preview);
                    command.apply(&mut sketch);
                    let expected = SketchPointSymmetry {
                        first: source.points[replacement].id.clone(),
                        second: source.points[second].id.clone(),
                        axis: axis.clone(),
                    };
                    assert_eq!(sketch.point_symmetries, [expected]);
                    assert!(
                        sketch
                            .start_symmetry(Some(axis.clone()))
                            .preview
                            .is_some_and(|result| result.is_err())
                    );
                }
            }
        }
    }
}
