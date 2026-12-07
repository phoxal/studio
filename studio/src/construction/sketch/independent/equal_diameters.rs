use super::{Draft, Outline, Pick, Picked, Profile, Selection, annotation, egui, theme};
use crate::source::{CadLength, CadProfile, SketchCircle, SketchEqualDiameters};
use phoxal::model::identity::ObjectId;
use phoxal_geometry::sketch::Boundary;

/// Cutout IDs stay fixed while the draft is edited, even when preceding cutouts are deleted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Circle {
    profile: ObjectId,
    pub(super) cutout_id: Option<usize>,
}

impl Draft {
    pub(in crate::construction::sketch) fn can_link_diameters(&self) -> bool {
        !self.selection.iter().any(|&pick| self.offset_driven(pick))
            && self.circle_pair().is_some_and(|pair| {
                pair.iter()
                    .all(|circle| self.equal_pair_for(circle).is_none())
            })
            && self.valid()
    }

    pub(in crate::construction::sketch) fn link_diameters(&mut self) {
        if self.can_link_diameters()
            && let Some([first, second]) = self.circle_pair()
        {
            let (diameter, _) = self.circle(&first).expect("Selected circle exists");
            self.set_diameter(&second, diameter);
            self.equal_diameters.push([first, second]);
        }
    }

    pub(in crate::construction::sketch) fn can_unlink_diameters(&self) -> bool {
        self.selected_diameter_relation().is_some()
    }

    pub(in crate::construction::sketch) fn unlink_diameters(&mut self) {
        if let Some(index) = self.selected_diameter_relation() {
            self.equal_diameters.remove(index);
        }
    }

    fn selected_diameter_relation(&self) -> Option<usize> {
        let circle = self.circle_from_pick(*self.selection.first()?)?;
        let index = self.equal_pair_for(&circle)?;
        match self.selection.as_slice() {
            [_] => Some(index),
            [_, second]
                if self.equal_diameters[index].contains(&self.circle_from_pick(*second)?) =>
            {
                Some(index)
            }
            _ => None,
        }
    }

    pub(super) fn restore_diameters(&mut self, authored: &[SketchEqualDiameters]) {
        for relation in authored {
            let to_draft = |circle: &SketchCircle| {
                let profile = self
                    .profiles
                    .iter()
                    .find(|profile| profile.id == circle.profile)?;
                Some(Circle {
                    profile: circle.profile.clone(),
                    cutout_id: match circle.cutout {
                        Some(index) => Some(profile.cutouts.circle_id(index)?),
                        None => None,
                    },
                })
            };
            if let (Some(first), Some(second)) =
                (to_draft(&relation.0[0]), to_draft(&relation.0[1]))
            {
                self.equal_diameters.push([first, second]);
            }
        }
    }

    pub(super) fn authored_diameters(&self) -> Vec<SketchEqualDiameters> {
        let authored = |circle: &Circle| {
            let profile = self
                .profiles
                .iter()
                .find(|profile| profile.id == circle.profile)?;
            Some(SketchCircle {
                profile: circle.profile.clone(),
                cutout: match circle.cutout_id {
                    Some(id) => Some(profile.cutouts.circle_index(id)?),
                    None if matches!(profile.shape, Profile::Circle(_)) => None,
                    _ => return None,
                },
            })
        };
        self.equal_diameters
            .iter()
            .filter_map(|[first, second]| {
                Some(SketchEqualDiameters([authored(first)?, authored(second)?]))
            })
            .collect()
    }

    pub(super) fn prune_diameters(&mut self) {
        let is_circle = |circle: &Circle| {
            self.profiles
                .iter()
                .find(|profile| profile.id == circle.profile)
                .is_some_and(|profile| match circle.cutout_id {
                    Some(id) => profile.cutouts.circle_index(id).is_some(),
                    None => matches!(profile.shape, Profile::Circle(_)),
                })
        };
        let relations = std::mem::take(&mut self.equal_diameters);
        self.equal_diameters = relations
            .into_iter()
            .filter(|pair| pair.iter().all(is_circle))
            .collect();
    }

    pub(super) fn uses_diameter_relation(&self, id: &ObjectId) -> bool {
        self.equal_diameters
            .iter()
            .flatten()
            .any(|circle| &circle.profile == id)
    }

    pub(in crate::construction::sketch) fn diameter_conflict(&self) -> bool {
        self.equal_diameters.iter().flatten().any(|circle| {
            let Some(id) = circle.cutout_id else {
                return false;
            };
            let Some(profile) = self
                .profiles
                .iter()
                .find(|profile| profile.id == circle.profile)
            else {
                return false;
            };
            let Some(index) = profile.cutouts.circle_index(id) else {
                return false;
            };
            let Ok(profile) = profile.authored() else {
                return false;
            };
            let Some(cutout) = Boundary::new(&profile.cutouts[index]) else {
                return false;
            };
            Boundary::new(&profile.exterior).is_some_and(|outer| !outer.contains(&cutout))
                || profile
                    .cutouts
                    .iter()
                    .enumerate()
                    .any(|(other_index, other)| {
                        other_index != index
                            && Boundary::new(other).is_some_and(|other| !cutout.disjoint(&other))
                    })
        })
    }

    fn circle_pair(&self) -> Option<[Circle; 2]> {
        let [first, second] = self.selection.as_slice() else {
            return None;
        };
        let pair = [
            self.circle_from_pick(*first)?,
            self.circle_from_pick(*second)?,
        ];
        (pair[0] != pair[1]).then_some(pair)
    }

    pub(super) fn equal_pair_for(&self, circle: &Circle) -> Option<usize> {
        self.equal_diameters
            .iter()
            .position(|pair| pair.contains(circle))
    }

    pub(super) fn circle_from_pick(&self, pick: Pick) -> Option<Circle> {
        let Selection::Profile(index) = pick.item else {
            return None;
        };
        let profile = self.profiles.get(index)?;
        let cutout_id = match pick.part {
            Some(Picked::Cutout(index)) => Some(profile.cutouts.circle_id(index)?),
            Some(Picked::Point(_)) => return None,
            _ if matches!(profile.shape, Profile::Circle(_)) => None,
            _ => return None,
        };
        Some(Circle {
            profile: profile.id.clone(),
            cutout_id,
        })
    }

    pub(super) fn circle_from_target(&self, target: &annotation::Target) -> Option<Circle> {
        if target.kind != annotation::Kind::Diameter {
            return None;
        }
        let circle = Circle {
            profile: target.owner.clone(),
            cutout_id: target.cutout,
        };
        self.circle(&circle).map(|_| circle)
    }

    pub(super) fn update_linked_diameter(&mut self, circle: &Circle, previous: &CadLength) {
        if let Some(index) = self.equal_pair_for(circle)
            && let Some((diameter, _)) = self.circle(circle)
            && diameter != *previous
        {
            let other = self.equal_diameters[index]
                .iter()
                .find(|member| *member != circle)
                .expect("A relationship has two distinct circles")
                .clone();
            self.set_diameter(&other, diameter);
        }
    }

    pub(super) fn circle(&self, circle: &Circle) -> Option<(CadLength, [f64; 2])> {
        let profile = self
            .profiles
            .iter()
            .find(|profile| profile.id == circle.profile)?;
        if let Some(id) = circle.cutout_id {
            return profile.cutouts.circle(id);
        }
        let mut shape = profile
            .shape
            .authored(profile.original.as_ref().map(|record| &record.exterior))
            .ok()?;
        profile.dimensions.apply_profile(&mut shape);
        match shape {
            CadProfile::Circle { diameter, .. } => Some((diameter, profile.center)),
            _ => None,
        }
    }

    fn set_diameter(&mut self, circle: &Circle, diameter: CadLength) {
        let profile = self
            .profiles
            .iter_mut()
            .find(|profile| profile.id == circle.profile)
            .expect("Relationship circle has an owner");
        if let Some(id) = circle.cutout_id {
            profile.cutouts.set_circle_diameter(id, diameter);
        } else {
            profile.shape = Profile::Circle(diameter.metres());
            profile.dimensions.set_length(0, diameter);
        }
    }

    pub(super) fn show_diameter_relationship(&mut self, ui: &mut egui::Ui, selecting: bool) {
        if self.can_unlink_diameters() {
            ui.label(egui::RichText::new("Equal diameter").strong());
            ui.weak("Editing either diameter updates both circles.");
            if super::widgets::button::action(
                ui,
                "Remove Equal",
                super::widgets::Action::Ordinary,
                selecting,
            )
            .clicked()
            {
                self.unlink_diameters();
            }
        } else if self.can_link_diameters() {
            ui.weak("Choose Equal in Constraints to use the first circle’s diameter for both.");
        }
    }

    pub(super) fn paint_diameter_relationships(
        &self,
        view: &Outline,
        occupied: &mut Vec<egui::Rect>,
    ) {
        for (index, pair) in self.equal_diameters.iter().enumerate() {
            let label = if self.equal_diameters.len() == 1 {
                "=".to_owned()
            } else {
                format!("= {}", index + 1)
            };
            for circle in pair {
                if let Some((_, center)) = self.circle(circle) {
                    let pos = view.project(center) + egui::vec2(0., 16.);
                    let color = theme::ACCENT.color();
                    let text = view.painter.layout_no_wrap(
                        label.clone(),
                        egui::FontId::monospace(12.),
                        color,
                    );
                    let rect =
                        egui::Rect::from_center_size(pos, text.size()).expand2(egui::vec2(4., 1.));
                    occupied.push(rect);
                    view.painter.rect(
                        rect,
                        3.,
                        theme::CANVAS.color(),
                        egui::Stroke::new(1., color),
                        egui::StrokeKind::Inside,
                    );
                    view.painter.galley(pos - text.size() * 0.5, text, color);
                }
            }
        }
    }
}
