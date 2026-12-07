//! Keep derived boundaries visible and editable through their offset distances.
use super::{
    Draft, Outline, Pick, Picked, Selection, annotation, construction_line, drawing, egui, offset,
    open_path, widgets,
};
use crate::source::{
    CadLength, CadPlane, CadSketchPlane, ComponentSketch, SketchBoundaryRef, SketchOffset,
    path_curves,
};
use phoxal::model::identity::ObjectId;
use phoxal_geometry::sketch::{Curve, TOLERANCE, profile_curves};

impl Draft {
    pub(in crate::construction::sketch) fn apply_offset(
        &mut self,
        plane: CadSketchPlane,
        outputs: Vec<offset::Output>,
        linked: impl Fn(&ObjectId) -> bool,
    ) -> Result<(), String> {
        let snapshot = self.authored(plane)?;
        let result = self.add_offsets(outputs, &linked).and_then(|()| {
            self.refresh_derived_geometry();
            self.geometry_problem().map_or(Ok(()), Err)
        });
        if result.is_err() {
            self.restore_history(&snapshot);
        }
        result
    }

    fn add_offsets(
        &mut self,
        outputs: Vec<offset::Output>,
        linked: &impl Fn(&ObjectId) -> bool,
    ) -> Result<(), String> {
        self.region_notice = None;
        let definitions = outputs
            .into_iter()
            .map(|output| {
                let (owner, cutout) = match output.source {
                    offset::Source::Profile(index, cutout) => (&self.profiles[index].id, cutout),
                    offset::Source::Path(index) => (self.open_paths[index].id(), None),
                    offset::Source::Guide(index) => (&self.construction_lines[index].id, None),
                };
                (
                    SketchBoundaryRef {
                        owner: owner.clone(),
                        cutout,
                    },
                    output,
                )
            })
            .collect::<Vec<_>>();
        for (source, output) in definitions {
            let is_profile = matches!(output.drawing, drawing::Output::Profile { .. });
            self.accept(output.drawing)?;
            if is_profile {
                self.nest_boundary(self.profiles.len() - 1, linked, Some(&source.owner));
            }
            let target =
                self.pick_boundary(self.primary().expect("new offset boundary is selected"));
            self.offsets.push(SketchOffset {
                source,
                edge: output.edge,
                target,
                distance: output.distance,
            });
        }
        Ok(())
    }

    pub(in crate::construction::sketch) fn refresh_derived_geometry(&mut self) {
        self.derived_geometry_problem = None;
        if self.offsets.is_empty()
            && self.tangent_arcs.is_empty()
            && self.point_symmetries.is_empty()
            && self
                .reference_points
                .iter()
                .all(|point| point.midpoint.is_none())
            && self
                .profiles
                .iter()
                .all(|profile| profile.source_paths.is_empty())
        {
            return;
        }
        let plane = CadSketchPlane::Principal(CadPlane::Xy);
        let Ok(mut sketch) = self.authored_geometry(plane) else {
            return;
        };
        match sketch.evaluate_derived_geometry() {
            Ok(freedoms) => self.adopt_derived_geometry(&sketch, freedoms),
            Err(message) => self.derived_geometry_problem = Some(message),
        }
    }

    pub(super) fn adopt_derived_geometry(&mut self, sketch: &ComponentSketch, freedoms: usize) {
        self.adopt_solved_points(sketch, freedoms);
        self.derived_geometry_problem = None;
        self.adopt_tangent_arcs(sketch);
        for (draft, resolved) in self.profiles.iter_mut().zip(&sketch.profiles) {
            if !draft.source_paths.is_empty()
                && draft
                    .authored()
                    .is_ok_and(|current| current.exterior != resolved.exterior)
            {
                draft.adopt_exterior(resolved.exterior.clone(), &self.parameters);
            }
        }
        for relation in &self.offsets {
            let target = &relation.target;
            if let Some((index, new)) = sketch
                .profiles
                .iter()
                .enumerate()
                .find(|(_, p)| p.id == target.owner)
            {
                let draft = &mut self.profiles[index];
                if let Some(cutout) = target.cutout {
                    if draft.cutouts.authored_at(cutout).as_ref() != Ok(&new.cutouts[cutout]) {
                        draft.cutouts.replace(cutout, new.cutouts[cutout].clone());
                    }
                } else if draft
                    .authored()
                    .is_ok_and(|current| current.exterior != new.exterior)
                {
                    draft.adopt_exterior(new.exterior.clone(), &self.parameters);
                }
            } else if let Some((index, new)) = sketch
                .open_paths
                .iter()
                .enumerate()
                .find(|(_, p)| p.id == target.owner)
            {
                if self.open_paths[index].authored().as_ref() != Ok(new) {
                    self.open_paths[index] = open_path::Draft::from_source(new.clone());
                }
            } else if let Some((index, new)) = sketch
                .construction_lines
                .iter()
                .enumerate()
                .find(|(_, p)| p.id == target.owner)
                && self.construction_lines[index].authored().as_ref() != Ok(new)
            {
                self.construction_lines[index] = construction_line::Draft::from_source(new);
            }
        }
    }

    pub(super) fn offset_dimension(&self, view: &Outline) -> Option<annotation::Entry> {
        let target = self.pick_boundary(self.primary()?);
        let offset = self.offset_for(&target.owner, target.cutout)?;
        let mut source = self.boundary_curves(&offset.source)?;
        if let Some(edge) = offset.edge {
            source = vec![*source.get(edge)?];
        }
        let result = self.boundary_curves(&offset.target)?;
        let distance = offset.distance.metres().abs();
        let fractions = if result.len() == 1 && result[0].periodic() {
            [0.125, 0.875, 0.375, 0.625]
        } else {
            [0.5, 0.25, 0.75, 0.125]
        };
        let mut pairs = fractions.into_iter().flat_map(|fraction| {
            source
                .iter()
                .zip(&result)
                .filter_map(move |(source, result)| {
                    let end = result.point(fraction);
                    let start = source.point(source.closest(end));
                    ((start.distance(end) - distance).abs() <= 4. * TOLERANCE)
                        .then(|| [start, end].map(|point| view.project(point.to_array())))
                })
        });
        let witnesses = std::array::from_fn(|_| pairs.next());
        let measurement = annotation::Measurement {
            kind: annotation::Kind::Offset,
            metres: distance,
            geometry: annotation::Geometry::Offset { witnesses },
            role: annotation::Role::Driving,
            unavailable: offset_expression_note(offset).map(str::to_owned),
        };
        annotation::Entry::group(&target.owner, target.cutout, [measurement], |_| true).next()
    }

    fn boundary_curves(&self, reference: &SketchBoundaryRef) -> Option<Vec<Curve>> {
        if let Some(profile) = self.profiles.iter().find(|p| p.id == reference.owner) {
            let boundary = match reference.cutout {
                Some(index) => profile.cutouts.authored_at(index).ok()?,
                None => profile.authored().ok()?.exterior,
            };
            return profile_curves(&boundary);
        }
        if let Some(path) = self
            .open_paths
            .iter()
            .find(|path| path.id() == &reference.owner)
        {
            return path_curves(&path.authored().ok()?);
        }
        let line = self
            .construction_lines
            .iter()
            .find(|line| line.id == reference.owner)?;
        let [start, end] = line.endpoints;
        Some(vec![Curve::segment(start.into(), None, end.into())?])
    }

    pub(super) fn edit_offset_distance(
        &mut self,
        owner: &ObjectId,
        cutout: Option<usize>,
        metres: f64,
    ) -> Result<(), String> {
        let index = self
            .offsets
            .iter()
            .position(|offset| &offset.target.owner == owner && offset.target.cutout == cutout)
            .ok_or("Select the offset again to edit its distance.")?;
        let current = &self.offsets[index];
        if let Some(reason) = offset_expression_note(current) {
            return Err(reason.into());
        }
        let signed = metres.copysign(current.distance.metres());
        let distance = CadLength::literal_metres(signed).ok_or("Enter a valid offset distance.")?;
        let mut candidate = self.authored_geometry(CadSketchPlane::Principal(CadPlane::Xy))?;
        candidate.offsets[index].distance = distance.clone();
        let freedoms = candidate.evaluate_derived_geometry()?;
        self.offsets[index].distance = distance;
        self.offset_distance_fields = Default::default();
        self.derived_geometry_problem = None;
        self.adopt_derived_geometry(&candidate, freedoms);
        Ok(())
    }

    pub(super) fn can_dimension_offset(&self, pick: Pick) -> bool {
        let target = self.pick_boundary(pick);
        self.offset_for(&target.owner, target.cutout)
            .is_some_and(|offset| offset_expression_note(offset).is_none())
    }

    fn offset_for(&self, owner: &ObjectId, cutout: Option<usize>) -> Option<&SketchOffset> {
        self.offsets
            .iter()
            .find(|offset| &offset.target.owner == owner && offset.target.cutout == cutout)
    }

    pub(super) fn pick_boundary(&self, pick: Pick) -> SketchBoundaryRef {
        let owner = match pick.item {
            Selection::Profile(index) => &self.profiles[index].id,
            Selection::OpenPath(index) => self.open_paths[index].id(),
            Selection::ConstructionLine(index) => &self.construction_lines[index].id,
            Selection::Point(index) => &self.reference_points[index].id,
        };
        let cutout = match pick.part {
            Some(Picked::Cutout(index) | Picked::CutoutPoint { index, .. }) => Some(index),
            _ => None,
        };
        SketchBoundaryRef {
            owner: owner.clone(),
            cutout,
        }
    }

    pub(super) fn offset_driven(&self, pick: Pick) -> bool {
        !self.offsets.is_empty() && {
            let reference = self.pick_boundary(pick);
            self.offset_drives(&reference.owner, reference.cutout)
        }
    }

    pub(super) fn offset_drives(&self, owner: &ObjectId, cutout: Option<usize>) -> bool {
        self.offset_for(owner, cutout).is_some()
    }

    pub(super) fn uses_offset(&self, owner: &ObjectId) -> bool {
        self.offsets
            .iter()
            .any(|offset| &offset.source.owner == owner || &offset.target.owner == owner)
    }

    pub(super) fn driven_cutouts(&self, owner: &ObjectId) -> Vec<usize> {
        self.offsets
            .iter()
            .filter_map(|offset| {
                (&offset.target.owner == owner)
                    .then_some(offset.target.cutout)
                    .flatten()
            })
            .collect()
    }

    pub(super) fn uses_offset_cutout(&self, owner: &ObjectId) -> bool {
        self.offsets.iter().any(|offset| {
            [&offset.source, &offset.target]
                .into_iter()
                .any(|reference| &reference.owner == owner && reference.cutout.is_some())
        })
    }

    pub(super) fn retains_topology(&self, owner: &ObjectId) -> bool {
        self.uses_line_constraint(owner)
            || self.uses_mirror_line(owner)
            || self.uses_midpoint_source(owner)
            || self.uses_offset(owner)
            || self.uses_tangent_arc(owner)
            || self.path_drives_profile(owner)
            || self
                .profiles
                .iter()
                .any(|profile| &profile.id == owner && !profile.source_paths.is_empty())
    }

    pub(in crate::construction::sketch) fn show_selected_offset(&mut self, ui: &mut egui::Ui) {
        let Some(pick) = self.primary() else {
            return;
        };
        let target = self.pick_boundary(pick);
        let Some(index) = self
            .offsets
            .iter()
            .position(|offset| offset.target == target)
        else {
            return;
        };
        let relation = &mut self.offsets[index];
        let source = match relation.source.cutout {
            Some(index) => format!("{} · Cutout {}", relation.source.owner, index + 1),
            None => relation.source.owner.to_string(),
        };
        ui.label(format!("Offset from {source}"));
        let detach = ui
            .add_enabled_ui(!self.viewport_dimension.active(), |ui| {
                let distance = relation.distance.metres();
                if let Some(note) = offset_expression_note(relation) {
                    ui.label(relation.distance.expression()).on_hover_text(note);
                } else {
                    self.offset_distance_fields.valid = true;
                    let metres = ui
                        .push_id((&target.owner, target.cutout), |ui| {
                            super::super::sketch_size(
                                ui,
                                &mut self.offset_distance_fields,
                                "driving-offset-distance",
                                "Distance",
                                distance.abs(),
                            )
                        })
                        .inner;
                    if metres != distance.abs()
                        && let Some(value) = CadLength::literal_metres(metres.copysign(distance))
                    {
                        relation.distance = value;
                    }
                }
                widgets::button::action(ui, "Detach Offset", widgets::Action::Ordinary, true)
                    .clicked()
            })
            .inner;
        if detach {
            self.offsets.remove(index);
            self.offset_distance_fields = Default::default();
        }
        ui.separator();
    }
}

fn offset_expression_note(offset: &SketchOffset) -> Option<&'static str> {
    (!offset.distance.is_literal())
        .then_some("This offset distance follows a Component expression.")
}
