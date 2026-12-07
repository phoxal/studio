use super::{Draft, Outline, Pick, Picked, Profile, Selection, egui, theme, widgets};
use crate::source::{ComponentSketch, SketchLineConstraint, SketchLineRelation, SketchSegmentRef};
use crate::ui::icons::{self, Icon};
use phoxal::model::identity::ObjectId;

#[derive(Default)]
pub(super) struct Relationships {
    pub(super) constraints: Vec<SketchLineConstraint>,
    pub(super) notice: Option<String>,
    problem: Option<String>,
}

impl Relationships {
    pub(super) fn from_source(constraints: &[SketchLineConstraint]) -> Self {
        Self {
            constraints: constraints.to_vec(),
            ..Self::default()
        }
    }
}

impl Draft {
    pub(in crate::construction::sketch) fn line_relationship_problem(&self) -> Option<&str> {
        self.lines.problem.as_deref()
    }

    pub(super) fn driven_length(&self, owner: &ObjectId, edge: usize) -> bool {
        self.lines.constraints.iter().any(|constraint| {
            constraint.relation == SketchLineRelation::Equal
                && &constraint.driven.owner == owner
                && constraint.driven.edge == edge
        })
    }

    pub(in crate::construction::sketch) fn can_link_lines(&self) -> bool {
        self.line_pair().is_some()
            && self.lines.constraints.len() < ComponentSketch::MAX_LINE_CONSTRAINTS
    }

    pub(in crate::construction::sketch) fn apply_line_relationship(
        &mut self,
        relation: SketchLineRelation,
    ) {
        self.lines.notice = self.link_lines(relation).err();
    }

    pub(super) fn link_lines(&mut self, relation: SketchLineRelation) -> Result<(), String> {
        let Some([reference, driven]) = self.line_pair() else {
            return Err("Select two straight segments.".into());
        };
        let mut sketch = self.authored(self.original.as_ref().map_or_else(
            || crate::source::CadSketchPlane::Principal(crate::source::CadPlane::Xy),
            |original| original.plane,
        ))?;
        let reversed = SketchLineConstraint::nearest_orientation(
            relation,
            self.line_points(&reference)
                .expect("reference segment was selected"),
            self.line_points(&driven)
                .expect("driven segment was selected"),
        );
        let constraint = SketchLineConstraint {
            relation,
            reference,
            driven,
            reversed,
        };
        sketch.line_constraints.push(constraint.clone());
        let updates = sketch.evaluate_line_constraints()?;
        let freedoms = sketch.evaluate_derived_geometry()?;
        self.lines.constraints.push(constraint);
        self.apply_line_updates(updates);
        self.adopt_derived_geometry(&sketch, freedoms);
        Ok(())
    }

    fn line_pair(&self) -> Option<[SketchSegmentRef; 2]> {
        let [first, second] = self.selection.as_slice() else {
            return None;
        };
        if self.offset_driven(*first) || self.offset_driven(*second) {
            return None;
        }
        let pair = [self.line_from_pick(*first)?, self.line_from_pick(*second)?];
        (pair[0] != pair[1]).then_some(pair)
    }

    pub(super) fn line_from_pick(&self, pick: Pick) -> Option<SketchSegmentRef> {
        let (owner, edge) = match (pick.item, pick.part) {
            (Selection::ConstructionLine(index), None | Some(Picked::Whole)) => {
                (&self.construction_lines[index].id, 0)
            }
            (Selection::OpenPath(index), Some(Picked::Segment(edge))) => {
                (self.open_paths[index].id(), edge)
            }
            (Selection::Profile(index), Some(Picked::Segment(edge))) => {
                (&self.profiles[index].id, edge)
            }
            _ => return None,
        };
        let key = SketchSegmentRef {
            owner: owner.clone(),
            edge,
        };
        self.line_points(&key).map(|_| key)
    }

    pub(super) fn line_points(&self, key: &SketchSegmentRef) -> Option<[[f64; 2]; 2]> {
        if let Some(line) = self
            .construction_lines
            .iter()
            .find(|line| line.id == key.owner)
        {
            return Some(line.endpoints);
        }
        if let Some(path) = self.open_paths.iter().find(|path| path.id() == &key.owner) {
            return path.line_points(key.edge);
        }
        let profile = self
            .profiles
            .iter()
            .find(|profile| profile.id == key.owner)?;
        match &profile.shape {
            Profile::Contour(contour) => contour.line_points(key.edge),
            Profile::Circle(_) => None,
            _ => {
                let points = profile.outline();
                Some([*points.get(key.edge)?, *points.get(key.edge + 1)?])
            }
        }
    }

    pub(super) fn uses_line_constraint(&self, owner: &ObjectId) -> bool {
        self.lines
            .constraints
            .iter()
            .any(|constraint| constraint.references(owner))
    }

    pub(super) fn protect_referenced_segments(
        &self,
        session: &mut super::trim::Session,
        target: super::trim::Target,
        owner: &ObjectId,
    ) {
        session.protect_segments(
            target,
            self.lines
                .constraints
                .iter()
                .flat_map(|constraint| [&constraint.reference, &constraint.driven])
                .chain(
                    self.point_symmetries
                        .iter()
                        .filter_map(|relation| relation.axis.segment()),
                )
                .chain(
                    self.reference_points
                        .iter()
                        .filter_map(|point| point.midpoint.as_ref()),
                )
                .filter(|reference| &reference.owner == owner)
                .map(|reference| reference.edge),
        );
    }

    pub(in crate::construction::sketch) fn solve_line_constraints(&mut self) {
        if self.lines.constraints.is_empty() {
            self.lines.problem = None;
            return;
        }
        let plane = crate::source::CadSketchPlane::Principal(crate::source::CadPlane::Xy);
        let Ok(mut sketch) = self.authored_geometry(plane) else {
            self.lines.problem = None;
            return;
        };
        match sketch.evaluate_line_constraints() {
            Ok(updates) => self.apply_line_updates(updates),
            Err(error) => self.lines.problem = Some(error),
        }
    }

    pub(super) fn apply_line_updates(&mut self, updates: Vec<(SketchSegmentRef, [f64; 2])>) {
        for (key, end) in updates {
            if self.line_points(&key).is_some_and(|[_, old]| old == end) {
                continue;
            }
            if let Some(line) = self
                .construction_lines
                .iter_mut()
                .find(|line| line.id == key.owner)
            {
                line.endpoints[1] = end;
            } else if let Some(path) = self
                .open_paths
                .iter_mut()
                .find(|path| path.id() == &key.owner)
            {
                path.set_line_end(key.edge, end);
            } else if let Some(profile) = self
                .profiles
                .iter_mut()
                .find(|profile| profile.id == key.owner)
            {
                match &mut profile.shape {
                    Profile::Contour(contour) => contour.set_line_end(key.edge, end),
                    Profile::Polygon(polygon) => polygon.set_line_end(key.edge, end),
                    _ => unreachable!("only writable endpoints can move"),
                }
            }
        }
        self.lines.problem = None;
    }

    pub(super) fn show_line_constraints(&mut self, ui: &mut egui::Ui, selecting: bool) {
        let selected = self
            .selection
            .iter()
            .filter_map(|&pick| self.line_from_pick(pick))
            .collect::<Vec<_>>();
        let is_selected_pair = |constraint: &SketchLineConstraint| {
            selected.len() == 2
                && selected.contains(&constraint.reference)
                && selected.contains(&constraint.driven)
        };
        let pair_has_constraint = self.lines.constraints.iter().any(is_selected_pair);
        let mut remove = None;
        for (index, constraint) in self.lines.constraints.iter().enumerate() {
            let reference = selected.contains(&constraint.reference);
            let driven = selected.contains(&constraint.driven);
            if !(reference || driven) || (pair_has_constraint && !is_selected_pair(constraint)) {
                continue;
            }
            ui.push_id(("line-relationship", index), |ui| {
                let relation = label(constraint.relation);
                egui::containers::Sides::new().height(30.).show(
                    ui,
                    |ui| {
                        ui.strong(relation);
                        if reference != driven {
                            ui.weak(if reference { "Reference" } else { "Driven" });
                        }
                    },
                    |ui| {
                        if widgets::button::toolbar_icon(
                            ui,
                            Icon::Clear,
                            &format!("Remove {relation}"),
                            "Remove the relationship and keep the current geometry.",
                            None,
                            selecting,
                        )
                        .clicked()
                        {
                            remove = Some(index);
                        }
                    },
                );
                if reference && driven {
                    ui.weak(match constraint.relation {
                        SketchLineRelation::Parallel | SketchLineRelation::Perpendicular => {
                            "The second segment follows the first segment’s angle."
                        }
                        SketchLineRelation::Equal => {
                            "The second segment follows the first segment’s length."
                        }
                    });
                }
            });
        }
        if let Some(index) = remove {
            self.lines.constraints.remove(index);
            self.lines.notice = None;
            self.solve_line_constraints();
        }
        if let Some(reason) = &self.lines.notice {
            ui.colored_label(theme::ERROR.color(), reason);
        }
    }

    pub(super) fn paint_line_constraints(&self, view: &Outline, occupied: &mut Vec<egui::Rect>) {
        let mut placed = Vec::<(&SketchSegmentRef, usize)>::new();
        for constraint in &self.lines.constraints {
            for key in [&constraint.reference, &constraint.driven] {
                let Some([a, b]) = self.line_points(key) else {
                    continue;
                };
                let [a, b] = [a, b].map(|point| view.project(point));
                let direction = (b - a).normalized();
                let offset =
                    if let Some((_, count)) = placed.iter_mut().find(|(edge, _)| *edge == key) {
                        *count += 1;
                        *count
                    } else {
                        placed.push((key, 0));
                        0
                    };
                let mut normal = direction.rot90();
                if normal.y < 0. || (normal.y == 0. && normal.x < 0.) {
                    normal = -normal;
                }
                let shift = offset.div_ceil(2) as f32 * 19.;
                let along = if offset % 2 == 0 { -shift } else { shift };
                let center = a.lerp(b, 0.55) + direction * along + normal * 12.;
                let icon = match constraint.relation {
                    SketchLineRelation::Parallel => Icon::Parallel,
                    SketchLineRelation::Perpendicular => Icon::Perpendicular,
                    SketchLineRelation::Equal => Icon::Equal,
                };
                let color = theme::ACCENT.color();
                let rect = egui::Rect::from_center_size(center, egui::Vec2::splat(16.));
                occupied.push(rect);
                view.painter.rect(
                    rect,
                    3.,
                    theme::CANVAS.color(),
                    egui::Stroke::new(1., color),
                    egui::StrokeKind::Inside,
                );
                icons::paint_sized(&view.painter, center, icon, color, 12.);
            }
        }
    }
}

fn label(relation: SketchLineRelation) -> &'static str {
    match relation {
        SketchLineRelation::Parallel => "Parallel",
        SketchLineRelation::Perpendicular => "Perpendicular",
        SketchLineRelation::Equal => "Equal Length",
    }
}
