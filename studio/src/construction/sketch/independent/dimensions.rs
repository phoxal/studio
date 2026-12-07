//! Resolve and edit viewport dimensions against their authored Sketch geometry.
use super::{Draft, Outline, Pick, Picked, Profile, ProfileDraft, Selection, annotation, egui};
use annotation::{Entry, Kind, Role, Target};
use phoxal::model::identity::ObjectId;

impl Draft {
    pub(in crate::construction::sketch) fn has_dimension_selection(&self) -> bool {
        self.primary()
            .is_some_and(|pick| self.accepts_dimension(pick))
    }

    pub(in crate::construction::sketch) fn has_dimension_geometry(&self) -> bool {
        !self.construction_lines.is_empty()
            || !self.open_paths.is_empty()
            || self.profiles.iter().any(|profile| {
                profile.section.is_none() && !matches!(profile.shape, Profile::Polygon(_))
            })
    }

    pub(super) fn accepts_dimension(&self, pick: Pick) -> bool {
        if matches!(pick.item, Selection::Point(_)) {
            return false;
        }
        if self.offset_driven(pick) {
            return self.can_dimension_offset(pick);
        }
        let Selection::Profile(index) = pick.item else {
            return matches!(pick.part, None | Some(Picked::Whole | Picked::Segment(_)));
        };
        let profile = &self.profiles[index];
        if profile.section.is_some() {
            return false;
        }
        match pick.part {
            Some(Picked::Cutout(_)) => true,
            Some(Picked::Segment(_)) => !matches!(profile.shape, Profile::Polygon(_)),
            None | Some(Picked::Whole) => {
                matches!(profile.shape, Profile::Rectangle(_) | Profile::Circle(_))
            }
            _ => false,
        }
    }

    pub(in crate::construction::sketch) fn request_viewport_dimension(&mut self) -> bool {
        let Some(pick) = self.primary() else {
            return false;
        };
        if self.offset_driven(pick) {
            let editable = self.can_dimension_offset(pick);
            if editable {
                self.viewport_dimension.request();
            }
            return editable;
        }
        let Selection::Profile(index) = pick.item else {
            let editable = match (pick.item, pick.part) {
                (Selection::ConstructionLine(index), None | Some(Picked::Whole)) => {
                    let line = &self.construction_lines[index];
                    line.length_unavailable().is_none() && !self.driven_length(&line.id, 0)
                }
                (Selection::OpenPath(index), Some(Picked::Segment(segment))) => {
                    let path = &self.open_paths[index];
                    path.length_unavailable(segment).is_none()
                        && !self.driven_length(path.id(), segment)
                }
                _ => false,
            };
            if editable {
                self.viewport_dimension.request();
            }
            return editable;
        };
        let profile = &self.profiles[index];
        if profile.section.is_some() {
            return false;
        }
        let editable = match (&profile.shape, pick.part) {
            (_, Some(Picked::Cutout(cutout))) => profile.cutouts.dimension_editable(cutout),
            (_, Some(Picked::CutoutPoint { .. })) => false,
            (Profile::Contour(contour), Some(Picked::Segment(segment))) => {
                contour.can_resize_dimension(segment).is_ok()
                    && !self.driven_length(&profile.id, segment)
            }
            (Profile::Rectangle(_), Some(Picked::Segment(segment))) => profile
                .dimensions
                .viewport_unavailable(segment % 2)
                .is_none(),
            (Profile::Rectangle(_), _) => {
                (0..2).any(|axis| profile.dimensions.viewport_unavailable(axis).is_none())
            }
            (Profile::Circle(_), _) => profile.dimensions.viewport_unavailable(0).is_none(),
            _ => false,
        };
        if editable {
            self.viewport_dimension.request();
        }
        editable
    }

    pub(super) fn show_viewport_dimensions(
        &mut self,
        ui: &mut egui::Ui,
        view: &Outline,
        show: bool,
        occupied: Vec<egui::Rect>,
        edit_bounds: egui::Rect,
    ) {
        let mut entries = self.annotations(view);
        for entry in &mut entries {
            if self
                .profiles
                .iter()
                .any(|profile| profile.id == entry.target.owner && profile.section.is_some())
            {
                entry.measurement.role = Role::Measured;
                entry.measurement.unavailable =
                    Some("Detach the linked outline to edit this dimension.".into());
            } else if self.offset_drives(&entry.target.owner, entry.target.cutout) {
                entry.measurement.role = Role::Measured;
                entry.measurement.unavailable =
                    Some("Edit the offset distance to change this measurement.".into());
            }
        }
        entries.extend(self.offset_dimension(view));
        let mut interaction = std::mem::take(&mut self.viewport_dimension);
        interaction.show(
            ui,
            (&view.painter, occupied, edit_bounds),
            &mut entries,
            show,
            self.primary().is_some(),
            |target, metres, ctx| self.apply_dimension(target, metres, ctx),
        );
        self.viewport_dimension = interaction;
    }

    fn annotations(&self, view: &Outline) -> Vec<Entry> {
        let mut entries = Vec::new();
        let selection = self.primary();
        for (index, profile) in self.profiles.iter().enumerate() {
            let selected = selection
                .filter(|pick| pick.item == Selection::Profile(index))
                .map(|pick| pick.part);
            let measurements = annotation::profile(&profile.shape, profile.center, view, |slot| {
                profile.dimensions.viewport_unavailable(slot)
            })
            .into_iter()
            .filter_map(|mut measurement| {
                if let Profile::Contour(contour) = &profile.shape {
                    let Some(Some(Picked::Segment(index))) = selected else {
                        return None;
                    };
                    if contour.dimension_kind(index) != measurement.kind {
                        return None;
                    }
                    if let Some(reason) = self.linked_length_unavailable(&profile.id, index) {
                        measurement.unavailable = Some(reason);
                    }
                }
                Some(measurement)
            });
            entries.extend(Entry::group(
                &profile.id,
                None,
                measurements,
                |kind| match (selected, &profile.shape) {
                    (Some(Some(Picked::Segment(segment))), Profile::Contour(contour)) => {
                        contour.dimension_kind(segment) == kind
                    }
                    (Some(Some(Picked::Segment(segment))), Profile::Rectangle(_)) => {
                        kind.size_index() == Some(segment % 2)
                    }
                    (
                        Some(None | Some(Picked::Whole | Picked::Segment(_))),
                        Profile::Circle(_) | Profile::Rectangle(_),
                    ) => true,
                    _ => false,
                },
            ));
            let cutout = match selected {
                Some(Some(Picked::Cutout(index))) => Some(index),
                _ => None,
            };
            entries.extend(profile.cutouts.dimensions(&profile.id, view, cutout));
        }
        for (index, path) in self.open_paths.iter().enumerate() {
            let measurements = path.measurements(view).map(|mut measurement| {
                if let Kind::Line(segment) = measurement.kind {
                    measurement.unavailable = measurement
                        .unavailable
                        .or_else(|| self.linked_length_unavailable(path.id(), segment));
                    if measurement.unavailable.is_none() {
                        measurement.role = Role::Driving;
                    }
                }
                measurement
            });
            entries.extend(Entry::group(
                path.id(),
                None,
                measurements,
                |kind| selection.is_some_and(|pick| {
                    pick.item == Selection::OpenPath(index)
                        && matches!(pick.part, Some(Picked::Segment(segment)) if kind == Kind::Line(segment))
                }),
            ));
        }
        for (index, line) in self.construction_lines.iter().enumerate() {
            let unavailable = line
                .length_unavailable()
                .or_else(|| self.linked_length_unavailable(&line.id, 0));
            let measurement =
                annotation::Measurement::curve(view, 0, line.endpoints, None, unavailable).map(
                    |mut measurement| {
                        if measurement.unavailable.is_none() {
                            measurement.role = Role::Driving;
                        }
                        measurement
                    },
                );
            entries.extend(Entry::group(&line.id, None, measurement, |_| {
                selection.is_some_and(|pick| pick.item == Selection::ConstructionLine(index))
            }));
        }
        entries
    }

    fn apply_dimension(
        &mut self,
        target: &Target,
        metres: f64,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        if target.kind == Kind::Offset {
            return self.edit_offset_distance(&target.owner, target.cutout, metres);
        }
        if self.offset_drives(&target.owner, target.cutout) {
            return Err("Select the offset geometry and edit its driving distance.".into());
        }
        if target.cutout.is_none()
            && let Kind::Line(segment) = target.kind
        {
            if self.apply_linear_dimension(&target.owner, segment, metres)? {
                self.lines.notice = None;
                self.solve_line_constraints();
                return Ok(());
            }
            if let Some(Profile::Contour(contour)) = self
                .profiles
                .iter()
                .find(|profile| profile.id == target.owner)
                .map(|profile| &profile.shape)
                && let Some(index) = contour.segment_for_dimension(target.kind)
                && let Some(reason) = self.linked_length_unavailable(&target.owner, index)
            {
                return Err(reason);
            }
        }
        let circle = self.circle_from_target(target).and_then(|circle| {
            let (diameter, _) = self.circle(&circle)?;
            Some((circle, diameter))
        });
        let profile = self
            .profiles
            .iter_mut()
            .find(|profile| profile.id == target.owner)
            .ok_or("Select the profile again to edit this dimension.")?;
        if profile.section.is_some() {
            return Err("Detach the linked outline to edit this dimension.".into());
        }
        if let Some(cutout) = target.cutout {
            profile
                .cutouts
                .apply_dimension(cutout, target.kind, metres, ctx)?;
        } else {
            profile.apply_dimension(target.kind, metres, ctx)?;
        }
        if let Some((circle, previous)) = circle {
            self.update_linked_diameter(&circle, &previous);
        }
        self.lines.notice = None;
        self.solve_line_constraints();
        Ok(())
    }

    fn linked_length_unavailable(&self, owner: &ObjectId, edge: usize) -> Option<String> {
        self.driven_length(owner, edge)
            .then(|| "Edit the reference segment to change this Equal length.".into())
    }

    fn apply_linear_dimension(
        &mut self,
        owner: &ObjectId,
        segment: usize,
        metres: f64,
    ) -> Result<bool, String> {
        if let Some(index) = self
            .construction_lines
            .iter()
            .position(|line| &line.id == owner)
        {
            let unavailable = self.construction_lines[index]
                .length_unavailable()
                .or_else(|| self.linked_length_unavailable(owner, 0));
            if let Some(reason) = unavailable {
                return Err(reason);
            }
            let line = &mut self.construction_lines[index];
            line.endpoints[1] = resized_end(line.endpoints, metres)?;
            return Ok(true);
        }
        if let Some(index) = self.open_paths.iter().position(|path| path.id() == owner) {
            let unavailable = self.open_paths[index]
                .length_unavailable(segment)
                .or_else(|| self.linked_length_unavailable(owner, segment));
            if let Some(reason) = unavailable {
                return Err(reason);
            }
            let path = &mut self.open_paths[index];
            let points = path
                .line_points(segment)
                .ok_or("Select a straight segment.")?;
            path.set_line_end(segment, resized_end(points, metres)?);
            return Ok(true);
        }
        Ok(false)
    }
}

fn resized_end([[x, y], [u, v]]: [[f64; 2]; 2], metres: f64) -> Result<[f64; 2], String> {
    let length = (u - x).hypot(v - y);
    if length <= 0. {
        return Err("Set distinct endpoints before editing the length.".into());
    }
    let ratio = metres / length;
    let end = [x + (u - x) * ratio, y + (v - y) * ratio];
    if !super::fits(end) {
        return Err("The new endpoint is outside the Sketch limits.".into());
    }
    Ok(end)
}

impl ProfileDraft {
    fn apply_dimension(
        &mut self,
        kind: Kind,
        metres: f64,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        if let Profile::Contour(contour) = &mut self.shape {
            return contour.apply_viewport_dimension(kind, metres, ctx);
        }
        let (index, value) = annotation::driving_length(&mut self.shape, kind)
            .ok_or("Select the geometry again to edit this dimension.")?;
        self.dimensions.apply_viewport_length(index, metres)?;
        *value = metres;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::Pick;
    use super::*;
    use crate::source::{CadPlane, CadSketchPlane, Definition, SourceDocument};

    #[test]
    fn line_dimension_updates_its_equal_follower_and_protects_the_driven_length() {
        let text = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
            <sketch id="layout" plane="xy">
                <open_path id="path" x="0" y="0"><path_segment end_x="10 mm" end_y="0"/></open_path>
                <construction_line id="guide" x="40 mm" y="0" end_x="40 mm" end_y="15 mm"/>
            </sketch>
        </component>"#;
        let source = SourceDocument::parse(text).unwrap();
        assert!(source.is_valid(), "{:?}", source.issues());
        let Definition::Assembly(component) = source.definition() else {
            panic!("expected a Component");
        };
        let mut draft = Draft::from_source(&component.sketches[0], &[]);
        let path = Pick::new(Selection::OpenPath(0), Picked::Segment(0));
        let guide = Pick::new(Selection::ConstructionLine(0), Picked::Whole);
        draft.set_pick(Some(path), false);
        draft.set_pick(Some(guide), true);
        draft
            .link_lines(crate::source::SketchLineRelation::Equal)
            .unwrap();
        let context = egui::Context::default();
        let dimension = |owner| Target {
            owner: ObjectId::new(owner).unwrap(),
            cutout: None,
            kind: Kind::Line(0),
        };
        draft
            .apply_dimension(&dimension("path"), 0.027, &context)
            .unwrap();
        let [start, [x, y]] = draft.construction_lines[0].endpoints;
        assert_eq!(start, [0.04, 0.]);
        assert_eq!(x, start[0]);
        assert!((y - 0.027).abs() < 1e-12);
        assert!(
            draft
                .apply_dimension(&dimension("guide"), 0.03, &context)
                .is_err()
        );
        assert!(
            draft
                .link_lines(crate::source::SketchLineRelation::Parallel)
                .is_err()
        );
        let authored = draft
            .authored(CadSketchPlane::Principal(CadPlane::Xy))
            .unwrap();
        assert_eq!(authored.line_constraints.len(), 1);
        assert_eq!(authored.construction_lines[0].endpoints(), [start, [x, y]]);
    }

    #[test]
    fn either_equal_cutout_drives_both_sizes_without_retargeting_after_deletion() {
        let source = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
            <sketch id="layout" plane="xy">
                <profile id="plate"><rectangle width="120 mm" height="60 mm"/>
                    <cutout><circle y="20 mm" diameter="4 mm"/></cutout>
                    <cutout><circle x="-28 mm" diameter="16 mm"/></cutout>
                    <cutout><circle x="28 mm" diameter="10 mm"/></cutout>
                </profile>
            </sketch>
        </component>"#;
        let source = SourceDocument::parse(source).unwrap();
        assert!(source.is_valid(), "{:?}", source.issues());
        let Definition::Assembly(component) = source.definition() else {
            panic!("expected a Component");
        };
        let mut draft = Draft::from_source(&component.sketches[0], &[]);
        let item = Selection::Profile(0);
        draft.set_pick(Some(Pick::new(item, Picked::Cutout(1))), false);
        draft.set_pick(Some(Pick::new(item, Picked::Cutout(2))), true);
        draft.link_diameters();
        let plane = CadSketchPlane::Principal(CadPlane::Xy);
        let assert_diameters = |draft: &Draft, indices, metres| {
            let authored = draft.authored(plane).unwrap();
            let pair = &authored.equal_diameters[0].0;
            assert_eq!(pair.each_ref().map(|member| member.cutout), indices);
            assert!(
                pair.iter()
                    .all(|member| authored.circle_diameter(member).unwrap().metres() == metres)
            );
        };
        assert_diameters(&draft, [Some(1), Some(2)], 0.016);
        let target = Target {
            owner: draft.profiles[0].id.clone(),
            cutout: Some(2),
            kind: Kind::Diameter,
        };
        draft
            .apply_dimension(&target, 0.022, &egui::Context::default())
            .unwrap();
        assert_diameters(&draft, [Some(1), Some(2)], 0.022);
        draft.set_pick(Some(Pick::new(item, Picked::Cutout(0))), false);
        assert!(draft.remove_picked(|_| false));
        assert_diameters(&draft, [Some(0), Some(1)], 0.022);
        draft
            .apply_dimension(&target, 0.058, &egui::Context::default())
            .unwrap();
        assert!(draft.diameter_conflict());
        assert!(!draft.valid());
        draft
            .apply_dimension(&target, 0.012, &egui::Context::default())
            .unwrap();
        assert!(draft.valid());
        let saved = draft.authored(plane).unwrap();
        assert_diameters(&Draft::from_source(&saved, &[]), [Some(0), Some(1)], 0.012);
    }
}
