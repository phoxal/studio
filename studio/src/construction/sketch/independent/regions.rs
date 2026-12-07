//! Promote unambiguous closed paths and nest their exact boundaries in the Sketch draft.

use super::{
    Contour, Draft, Pick, Picked, Profile, ProfileDraft, Selection, SketchPath, SketchPathSegment,
    drawing, egui, widgets,
};
use crate::source::{CadLength, CadProfile, SketchProfile};
use phoxal::model::identity::ObjectId;
use phoxal_geometry::sketch::{Boundary, CutoutFit, closed_component};

#[derive(Clone, Copy)]
pub(in crate::construction::sketch) enum Notice {
    Profile,
    Cutout,
    ProfileWithCutouts,
    SeparateProfile,
}

impl Notice {
    pub(in crate::construction::sketch) fn text(self) -> &'static str {
        match self {
            Self::Profile => "Closed profile created.",
            Self::Cutout => "Inner boundary is a cutout in the enclosing profile.",
            Self::ProfileWithCutouts => "Closed profile with cutouts.",
            Self::SeparateProfile => "Separate profile created.",
        }
    }
}

impl Draft {
    pub(in crate::construction::sketch) fn completes_region(
        &self,
        start: [CadLength; 2],
        segments: Vec<SketchPathSegment>,
    ) -> bool {
        if !self.can_add() || !self.can_add_path() {
            return false;
        }
        let mut paths = self.authored_paths();
        let seed = paths.len();
        // The temporary path is identified by its slot in the endpoint graph.
        paths.push(Some(SketchPath {
            id: self.id.clone(),
            start,
            segments,
        }));
        closed_component(&paths, seed).is_some()
    }

    pub(in crate::construction::sketch) fn accept_geometry(
        &mut self,
        output: drawing::Output,
        linked: impl Fn(&ObjectId) -> bool,
    ) -> Result<(), String> {
        self.region_notice = None;
        let new_boundary = matches!(&output, drawing::Output::Profile { .. });
        let new_path = matches!(
            &output,
            drawing::Output::OpenPath { .. } | drawing::Output::TangentArc { .. }
        );
        self.accept(output)?;
        if new_boundary {
            self.nest_boundary(self.profiles.len() - 1, &linked, None);
        } else if new_path {
            self.recognize_regions(linked);
        }
        Ok(())
    }

    pub(in crate::construction::sketch) fn recognize_regions(
        &mut self,
        linked: impl Fn(&ObjectId) -> bool,
    ) {
        let mut index = 0;
        while self.can_add() && index < self.open_paths.len() {
            let paths = self.authored_paths();
            let Some((contour, members)) = closed_component(&paths, index) else {
                index += 1;
                continue;
            };
            let Ok(kept_paths) = self.commit_path_profile(&contour, members) else {
                index += 1;
                continue;
            };
            self.region_notice = Some(Notice::Profile);
            if !kept_paths {
                self.nest_boundary(self.profiles.len() - 1, &linked, None);
            }
            index = 0;
        }
    }

    pub(super) fn commit_path_profile(
        &mut self,
        contour: &crate::source::CadContour,
        members: Vec<usize>,
    ) -> Result<bool, String> {
        let keep_paths = members
            .iter()
            .any(|&member| self.retains_topology(self.open_paths[member].id()));
        self.accept(drawing::Output::Profile {
            shape: Profile::Contour(Contour::from_cad(contour)),
            center: [0.; 2],
        })?;
        if keep_paths {
            self.profiles
                .last_mut()
                .expect("New closed profile")
                .source_paths = members
                .iter()
                .map(|&member| self.open_paths[member].id().clone())
                .collect();
        } else {
            for member in members.into_iter().rev() {
                self.open_paths.remove(member);
            }
        }
        Ok(keep_paths)
    }

    fn authored_paths(&self) -> Vec<Option<SketchPath>> {
        self.open_paths
            .iter()
            .map(|path| {
                (!self.path_drives_profile(path.id()))
                    .then(|| path.authored().ok())
                    .flatten()
            })
            .collect()
    }

    pub(super) fn path_drives_profile(&self, id: &ObjectId) -> bool {
        self.profiles
            .iter()
            .any(|profile| profile.source_paths.contains(id))
    }

    pub(super) fn nest_boundary(
        &mut self,
        index: usize,
        linked: &impl Fn(&ObjectId) -> bool,
        source: Option<&ObjectId>,
    ) {
        let Ok(profile) = self.profiles[index].authored() else {
            return;
        };
        let Some(boundary) = Boundary::new(&profile.exterior) else {
            return;
        };
        let parents = self.containing_profiles(index, &boundary);
        if !parents.is_empty() {
            if let [(parent, true)] = parents.as_slice()
                && !linked(&self.profiles[*parent].id)
            {
                self.move_to_cutout(index, *parent, profile.exterior);
            }
            return;
        }

        // If the enclosing boundary was drawn last, reuse inner boundaries from this edit.
        // Authored profiles keep their identities and any downstream references.
        let mut holes: Vec<(usize, CadProfile, Boundary)> = Vec::new();
        for (child, draft) in self.profiles[..index].iter().enumerate() {
            if source == Some(&draft.id)
                || draft.original.is_some()
                || !draft.cutouts.is_empty()
                || linked(&draft.id)
                || self.uses_diameter_relation(&draft.id)
                || self.retains_topology(&draft.id)
            {
                continue;
            }
            let Ok(profile) = draft.authored() else {
                continue;
            };
            let Some(inner) = Boundary::new(&profile.exterior) else {
                continue;
            };
            if boundary.contains(&inner) && holes.iter().all(|(_, _, other)| other.disjoint(&inner))
            {
                holes.push((child, profile.exterior, inner));
                if holes.len() == SketchProfile::MAX_CUTOUTS {
                    break;
                }
            }
        }
        if !holes.is_empty() {
            let count = holes.len();
            for (child, exterior, _) in holes.into_iter().rev() {
                self.profiles
                    .last_mut()
                    .expect("new enclosing profile")
                    .cutouts
                    .add_inferred(exterior);
                self.profiles.remove(child);
            }
            self.focus(Some(Selection::Profile(index - count)));
            self.region_notice = Some(Notice::ProfileWithCutouts);
        }
    }

    // Include enclosing profiles that cannot accept another cutout so their presence
    // still prevents an implicit choice between overlapping regions.
    fn containing_profiles(&self, index: usize, inner: &Boundary) -> Vec<(usize, bool)> {
        self.profiles
            .iter()
            .enumerate()
            .filter(|(candidate, _)| *candidate != index)
            .filter_map(|(index, candidate)| {
                let valid = candidate.valid() && candidate.section.is_none();
                let candidate = candidate.authored().ok()?;
                let outer = Boundary::new(&candidate.exterior)?;
                let fit = outer.cutout_fit(inner, &candidate.cutouts);
                (fit != CutoutFit::Outside).then_some((index, valid && fit == CutoutFit::Fits))
            })
            .collect()
    }

    fn move_to_cutout(&mut self, child: usize, parent: usize, exterior: CadProfile) {
        self.profiles[parent].cutouts.add_inferred(exterior);
        let cutout = self.profiles[parent].cutouts.selected();
        self.profiles.remove(child);
        let parent = parent - usize::from(child < parent);
        self.set_pick(
            Some(Pick::new(
                Selection::Profile(parent),
                Picked::Cutout(cutout),
            )),
            false,
        );
        self.region_notice = Some(Notice::Cutout);
    }

    fn split_cutout(&mut self, parent: usize, cutout: usize, exterior: CadProfile) {
        let profile = SketchProfile {
            id: self.allocate_profile_id(),
            exterior,
            cutouts: Vec::new(),
            section: None,
            source_paths: Vec::new(),
        };
        self.profiles[parent].cutouts.remove(cutout);
        let index = self.profiles.len();
        self.profiles
            .push(ProfileDraft::from_source(profile, &self.parameters));
        self.set_pick(
            Some(Pick::new(Selection::Profile(index), Picked::Whole)),
            false,
        );
        self.region_notice = Some(Notice::SeparateProfile);
    }

    pub(super) fn show_region_actions(
        &mut self,
        ui: &mut egui::Ui,
        selection: Selection,
        part: Option<Picked>,
        linked: &impl Fn(&ObjectId) -> bool,
    ) -> bool {
        let Selection::Profile(index) = selection else {
            return false;
        };
        let draft = &self.profiles[index];
        if !draft.valid() {
            return false;
        }
        if let Some(Picked::Cutout(cutout)) = part {
            let Ok(exterior) = draft.cutouts.authored_at(cutout) else {
                return false;
            };
            let constrained = self
                .circle_from_pick(Pick::new(selection, Picked::Cutout(cutout)))
                .is_some_and(|circle| self.equal_pair_for(&circle).is_some());
            let unavailable = if self.uses_offset_cutout(&draft.id) {
                Some("Detach the offset before separating a cutout.")
            } else if constrained {
                Some("Remove the Equal relationship before separating this cutout.")
            } else if !self.can_add() {
                Some("Remove an unused profile to make room for a separate profile.")
            } else {
                None
            };
            if let Some(reason) = unavailable {
                ui.weak(reason);
            } else if linked(&draft.id) {
                ui.weak("Separating this cutout changes the linked feature when you finish.");
            } else if self.region_notice.is_none() {
                ui.weak("This boundary opens a hole in the enclosing profile.");
            }
            if widgets::button::action(
                ui,
                "Make Separate Profile",
                widgets::Action::Ordinary,
                unavailable.is_none(),
            )
            .clicked()
            {
                self.split_cutout(index, cutout, exterior);
                return true;
            }
            return false;
        }

        if part.is_some_and(|part| part != Picked::Whole) {
            return false;
        }
        let Ok(profile) = draft.authored() else {
            return false;
        };
        let Some(boundary) = Boundary::new(&profile.exterior) else {
            return false;
        };
        let parents = self.containing_profiles(index, &boundary);
        if parents.is_empty() {
            return false;
        }
        if linked(&draft.id) {
            ui.weak("A CAD feature uses this profile. It stays separate.");
            return false;
        }
        if self.uses_diameter_relation(&draft.id) || self.retains_topology(&draft.id) {
            ui.weak("Remove its Sketch relationships before using this profile as a cutout.");
            return false;
        }
        if !profile.cutouts.is_empty() {
            ui.weak("This profile has its own cutouts and stays separate.");
            return false;
        }
        let choices: Vec<_> = parents
            .into_iter()
            .filter_map(|(parent, accepts)| accepts.then_some(parent))
            .collect();
        let parent = match choices.as_slice() {
            [] => {
                ui.weak("No enclosing profile can accept this boundary as a cutout.");
                None
            }
            [parent] => {
                ui.weak(if linked(&self.profiles[*parent].id) {
                    "The enclosing profile drives a CAD feature. Keep this profile for a separate Cut, or use it as a cutout to update that feature."
                } else {
                    "This nested profile can drive a separate feature or become a cutout."
                });
                widgets::button::action(ui, "Use as Cutout", widgets::Action::Ordinary, true)
                    .clicked()
                    .then_some(*parent)
            }
            _ => {
                ui.weak("Several profiles enclose this boundary. Choose where to make the cutout.");
                let mut selected = None;
                ui.menu_button("Use as Cutout In", |ui| {
                    for parent in choices {
                        let outer = &self.profiles[parent];
                        let mut label = outer.label();
                        if linked(&outer.id) {
                            label.push_str(" · rebuilds linked Solid");
                        }
                        if ui.button(label).clicked() {
                            selected = Some(parent);
                            ui.close();
                        }
                    }
                });
                selected
            }
        };
        if let Some(parent) = parent {
            self.move_to_cutout(index, parent, profile.exterior);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::{CadPlane, CadSketchPlane};

    fn sketch() -> Draft {
        Draft::new(ObjectId::new("plate").unwrap(), "Plate".into(), &[])
    }

    fn paths(vertices: &[[f64; 2]]) -> drawing::Output {
        let point = |coords: [f64; 2]| coords.map(|m| CadLength::literal_metres(m).unwrap());
        drawing::Output::OpenPath {
            start: point(vertices[0]),
            segments: vertices[1..]
                .iter()
                .map(|&vertex| SketchPathSegment {
                    end: point(vertex),
                    through: None,
                })
                .collect(),
        }
    }

    fn circle(center: [f64; 2], diameter: f64) -> drawing::Output {
        drawing::Output::Profile {
            shape: Profile::Circle(diameter),
            center,
        }
    }

    #[test]
    fn snapped_path_closes_its_region_and_leaves_unrelated_geometry() {
        let mut sketch = sketch();
        let vertices = [[0., 0.], [0.09, 0.], [0.09, 0.05], [0., 0.05]];
        sketch.accept_geometry(paths(&vertices), |_| false).unwrap();
        sketch
            .accept_geometry(paths(&[[0.2, 0.], [0.2, 0.05]]), |_| false)
            .unwrap();
        let closing = paths(&[vertices[3], vertices[0]]);
        let drawing::Output::OpenPath { start, segments } = &closing else {
            unreachable!()
        };
        assert!(sketch.completes_region(start.clone(), segments.clone()));
        sketch.accept_geometry(closing, |_| false).unwrap();
        let source = sketch
            .authored(CadSketchPlane::Principal(CadPlane::Xy))
            .unwrap();
        assert_eq!(source.open_paths.len(), 1);
        assert_eq!(source.open_paths[0].start[0].metres(), 0.2);
        let CadProfile::Contour(contour) = &source.profiles[0].exterior else {
            panic!("expected an exact contour")
        };
        assert_eq!(contour.segments().len(), 4);
    }

    #[test]
    fn tangent_outline_keeps_a_closed_profile_and_moves_both_sides_of_each_joint() {
        use super::super::Point;
        use phoxal_geometry::sketch::{Curve, Point2};

        let mut sketch = sketch();
        let end = [0.010, 0.012];
        let start = [0., 0.];
        sketch
            .accept_geometry(paths(&[end, [-0.020, 0.012], [-0.020, 0.], start]), |_| {
                false
            })
            .unwrap();
        let source = sketch.open_paths[0].id().clone();
        let mid = Curve::tangent_arc(start.into(), Point2::new(1., 0.), end.into())
            .unwrap()
            .point(0.5)
            .to_array();
        let point = |coords: [f64; 2]| coords.map(|m| CadLength::literal_metres(m).unwrap());
        sketch
            .accept_geometry(
                drawing::Output::TangentArc {
                    source,
                    at_start: false,
                    start: point(start),
                    segment: SketchPathSegment {
                        end: point(end),
                        through: Some(point(mid)),
                    },
                },
                |_| false,
            )
            .unwrap();
        assert_eq!(sketch.counts(), [1, 0, 0]);
        let plane = CadSketchPlane::Principal(CadPlane::Xy);
        let before = sketch.authored(plane).unwrap();
        for (vertex, to) in [(0, [0.018, 0.012]), (3, [0.002, 0.001])] {
            let pick = Pick::new(Selection::OpenPath(0), Picked::Point(Point::Vertex(vertex)));
            sketch.move_point(pick, to).unwrap();
            let derived = sketch.authored(plane).unwrap();
            assert_eq!(derived.profiles[0].id, before.profiles[0].id);
            assert_eq!(
                derived.profiles[0].source_paths,
                before.profiles[0].source_paths
            );
            assert_ne!(derived.profiles[0].exterior, before.profiles[0].exterior);
            let [line, arc] = derived.open_paths.as_slice() else {
                panic!("expected both source paths")
            };
            assert_eq!(line.start, arc.segments[0].end);
            assert_eq!(line.segments.last().unwrap().end, arc.start);
            assert_eq!(derived.tangent_arcs.len(), 1);
        }
    }

    #[test]
    fn branched_paths_stay_available_for_explicit_recovery() {
        let mut sketch = sketch();
        for vertices in [
            &[[0., 0.], [0.09, 0.], [0.09, 0.05], [0., 0.05]][..],
            &[[0., 0.05], [-0.01, 0.05]],
            &[[0., 0.05], [0., 0.]],
        ] {
            sketch.accept_geometry(paths(vertices), |_| false).unwrap();
        }
        assert_eq!(sketch.counts(), [0, 3, 0]);
    }

    #[test]
    fn nested_boundaries_preserve_two_exact_cutouts_in_either_drawing_order() {
        for exterior_first in [true, false] {
            let mut sketch = sketch();
            let outer = || circle([0.01, 0.], 0.09);
            if exterior_first {
                sketch.accept_geometry(outer(), |_| false).unwrap();
            }
            for center in [[-0.01, 0.], [0.03, 0.01]] {
                sketch
                    .accept_geometry(circle(center, 0.008), |_| false)
                    .unwrap();
            }
            if !exterior_first {
                sketch.accept_geometry(outer(), |_| false).unwrap();
            }
            assert_eq!(sketch.counts(), [1, 0, 0]);
            let source = sketch
                .authored(CadSketchPlane::Principal(CadPlane::Xy))
                .unwrap();
            let holes = &source.profiles[0].cutouts;
            assert_eq!(holes.len(), 2);
            for hole in holes {
                assert!(
                    matches!(hole, CadProfile::Circle { diameter, .. } if diameter.metres() == 0.008)
                );
            }
        }
    }

    #[test]
    fn linked_or_touching_exterior_remains_unchanged() {
        for (center, linked) in [([0., 0.], true), ([0.02, 0.], false), ([0.024, 0.], false)] {
            let mut sketch = sketch();
            sketch
                .accept_geometry(circle([0., 0.], 0.06), |_| false)
                .unwrap();
            let original = sketch.profiles[0].authored().unwrap();
            sketch
                .accept_geometry(circle(center, 0.02), |id| linked && id == &original.id)
                .unwrap();
            assert_eq!(sketch.counts(), [2, 0, 0]);
            assert_eq!(sketch.profiles[0].authored().unwrap(), original);
        }
    }

    #[test]
    fn explicitly_switching_nesting_preserves_the_linked_exterior_and_exact_boundary() {
        let mut sketch = sketch();
        sketch
            .accept_geometry(circle([0., 0.], 0.06), |_| false)
            .unwrap();
        let original = sketch.profiles[0].authored().unwrap();
        sketch
            .accept_geometry(circle([0.005, 0.], 0.018), |id| id == &original.id)
            .unwrap();
        assert_eq!(sketch.profiles[0].authored().unwrap(), original);

        let inner = sketch.profiles[1].authored().unwrap();
        sketch.move_to_cutout(1, 0, inner.exterior.clone());
        let cut = sketch.profiles[0].authored().unwrap();
        assert_eq!(cut.id, original.id);
        assert_eq!(cut.exterior, original.exterior);
        assert_eq!(cut.cutouts, std::slice::from_ref(&inner.exterior));

        sketch.split_cutout(0, 0, cut.cutouts[0].clone());
        assert_eq!(sketch.profiles[0].authored().unwrap(), original);
        let separated = sketch.profiles[1].authored().unwrap();
        assert_eq!(separated.exterior, inner.exterior);
        assert!(separated.cutouts.is_empty());
        assert_ne!(separated.id, original.id);
    }

    #[test]
    fn a_linked_enclosing_profile_prevents_an_implicit_choice_of_a_second_parent() {
        let mut sketch = sketch();
        for center in [[-0.01, 0.], [0.01, 0.]] {
            sketch
                .accept_geometry(circle(center, 0.06), |_| false)
                .unwrap();
        }
        let original = sketch.profiles[0].authored().unwrap();
        sketch
            .accept_geometry(circle([0., 0.], 0.012), |id| id == &original.id)
            .unwrap();
        assert_eq!(sketch.counts(), [3, 0, 0]);
        assert!(
            sketch
                .profiles
                .iter()
                .all(|profile| profile.cutouts.is_empty())
        );
    }
}
