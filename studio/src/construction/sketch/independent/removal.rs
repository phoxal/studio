//! Validate every selected boundary before applying a single Sketch edit.
use super::{ComponentSketch, Draft, ObjectId, Pick, Picked, Selection, trim};
use std::collections::BTreeMap;

pub(super) enum Removal {
    Item(Selection),
    Segments(trim::Edit),
    Cutouts(usize, Vec<usize>),
}

impl Draft {
    pub(in crate::construction::sketch) fn remove_picked(
        &mut self,
        linked: impl Fn(&ObjectId) -> bool,
    ) -> bool {
        if self.selection.is_empty() || self.selection.iter().any(|pick| pick.part.is_none()) {
            return false;
        }
        match self.plan_removal(&self.selection, linked) {
            Ok(removals) => {
                self.apply_removals(removals);
                true
            }
            Err(reason) => {
                self.removal_notice = Some(reason);
                false
            }
        }
    }

    pub(super) fn plan_removal(
        &self,
        selection: &[Pick],
        linked: impl Fn(&ObjectId) -> bool,
    ) -> Result<Vec<Removal>, &'static str> {
        let mut groups = BTreeMap::<Selection, Vec<Picked>>::new();
        for pick in selection {
            groups.entry(pick.item).or_default().extend(pick.part);
        }
        let mut removals = Vec::new();
        let mut paths_removed = 0;
        let mut paths_created = 0;
        for (item, parts) in groups.into_iter().rev() {
            let owner = match item {
                Selection::Profile(index) => &self.profiles[index].id,
                Selection::OpenPath(index) => self.open_paths[index].id(),
                Selection::ConstructionLine(index) => &self.construction_lines[index].id,
                Selection::Point(index) => &self.reference_points[index].id,
            };
            if matches!(item, Selection::Point(_)) && self.point_has_symmetry(owner) {
                return Err("Remove the point’s Symmetry relationship before deleting it.");
            }
            if self.path_drives_profile(owner) {
                return Err("Remove the closed profile before removing its outline path.");
            }
            if self.uses_tangent_arc(owner) {
                return Err("Detach the tangent arc before removing its geometry.");
            }
            if (self.uses_offset(owner)
                && parts
                    .iter()
                    .any(|part| matches!(part, Picked::Whole | Picked::Segment(_))))
                || (self.uses_offset_cutout(owner)
                    && parts.iter().any(|part| matches!(part, Picked::Cutout(_))))
            {
                return Err("Detach the offset before removing its geometry.");
            }
            if parts.contains(&Picked::Whole) {
                if self.uses_midpoint_source(owner) {
                    return Err("Detach the midpoint before deleting its source geometry.");
                }
                if self.uses_mirror_line(owner) {
                    return Err(
                        "Remove the Symmetry relationship before deleting its mirror line.",
                    );
                }
                if self.uses_line_constraint(owner) {
                    return Err("Remove the line relationship before deleting this geometry.");
                }
                if self.used_profile(item, &linked) {
                    return Err("A CAD feature uses the selected profile.");
                }
                paths_removed += usize::from(matches!(item, Selection::OpenPath(_)));
                removals.push(Removal::Item(item));
                continue;
            }

            let mut segments = Vec::new();
            let mut cutouts = Vec::new();
            for part in parts {
                match part {
                    Picked::Segment(segment) => segments.push(segment),
                    Picked::Cutout(index) => cutouts.push(index),
                    Picked::CutoutPoint { .. } => {
                        return Err("Select the cutout boundary to remove it.");
                    }
                    Picked::Point(_) => return Err("Select the curve to remove its points."),
                    Picked::Whole => unreachable!(),
                }
            }
            if !segments.is_empty() {
                let edit = self.segment_edit(item, &segments, &linked)?;
                paths_removed += usize::from(matches!(item, Selection::OpenPath(_)));
                paths_created += edit.remaining.len();
                removals.push(Removal::Segments(edit));
            }
            if let Selection::Profile(profile) = item
                && !cutouts.is_empty()
            {
                cutouts.sort_unstable_by(|a, b| b.cmp(a));
                removals.push(Removal::Cutouts(profile, cutouts));
            }
        }
        if self.open_paths.len() - paths_removed + paths_created > ComponentSketch::MAX_OPEN_PATHS {
            return Err("Remove an unused path to make room for the remaining geometry.");
        }
        Ok(removals)
    }

    pub(super) fn apply_removals(&mut self, removals: Vec<Removal>) {
        for removal in removals {
            match removal {
                Removal::Item(Selection::Profile(index)) => {
                    self.profiles.remove(index);
                }
                Removal::Item(Selection::ConstructionLine(index)) => {
                    self.construction_lines.remove(index);
                }
                Removal::Item(Selection::OpenPath(index)) => {
                    self.open_paths.remove(index);
                }
                Removal::Item(Selection::Point(index)) => {
                    self.reference_points.remove(index);
                }
                Removal::Segments(edit) => self.apply_trim(edit),
                Removal::Cutouts(profile, cutouts) => {
                    for cutout in cutouts {
                        self.profiles[profile].cutouts.remove(cutout);
                    }
                }
            }
        }
        self.prune_diameters();
        self.region_notice = None;
        self.focus(None);
    }

    fn segment_edit(
        &self,
        selection: Selection,
        segments: &[usize],
        linked: impl Fn(&ObjectId) -> bool,
    ) -> Result<trim::Edit, &'static str> {
        let mut session = trim::Session::default();
        let target = match selection {
            Selection::OpenPath(index) => {
                let path = self.open_paths[index]
                    .authored()
                    .map_err(|_| "Correct the path coordinates before removing a segment.")?;
                let owner = path.id.clone();
                session.open_path(index, path, None);
                self.protect_referenced_segments(
                    &mut session,
                    trim::Target::OpenPath(index),
                    &owner,
                );
                trim::Target::OpenPath(index)
            }
            Selection::Profile(index) => {
                let profile = self.profiles[index]
                    .authored()
                    .map_err(|_| "Correct the profile coordinates before opening it.")?;
                let protection = linked(&profile.id).then_some(trim::Protection::LinkedFeature);
                let owner = profile.id.clone();
                session.profile(index, profile, protection);
                self.protect_referenced_segments(
                    &mut session,
                    trim::Target::Profile(index),
                    &owner,
                );
                trim::Target::Profile(index)
            }
            Selection::ConstructionLine(_) | Selection::Point(_) => {
                return Err("Select a line or an arc to remove.");
            }
        };
        session.remove_segments(target, segments)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::construction::sketch::{Profile, drawing};
    use crate::source::{CadPlane, CadSketchPlane};

    #[test]
    fn a_linked_profile_blocks_the_entire_selection() {
        let mut draft = Draft::new(ObjectId::new("layout").unwrap(), "Layout".into(), &[]);
        for x in [0., 0.035] {
            draft
                .accept(drawing::Output::Profile {
                    shape: Profile::Circle(0.02),
                    center: [x, 0.],
                })
                .unwrap();
        }
        let plane = CadSketchPlane::Principal(CadPlane::Xy);
        let source = draft.authored(plane).unwrap();
        let linked = &source.profiles[0].id;
        draft.selection = [0, 1]
            .map(|index| Pick::new(Selection::Profile(index), Picked::Whole))
            .to_vec();
        assert!(!draft.remove_picked(|id| id == linked));
        assert_eq!(draft.authored(plane).unwrap(), source);
        assert!(draft.remove_picked(|_| false));
        assert_eq!(draft.counts(), [0, 0, 0]);
    }
}
