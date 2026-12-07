//! Edit the inner boundaries of a single sketch region.
use super::{
    CadLength, CadProfile, Contour, Fields, Polygon, Profile, ProfileKind, annotation,
    edited_length, egui, literal_length,
    profile_fields::{Outline, Point, fits, screen_distance_sq},
    snap, theme, widgets,
};
use crate::source::SketchProfile;
use phoxal::model::identity::ObjectId;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Cutouts {
    drafts: Vec<Draft>,
    selected: usize,
    next_id: usize,
    reveal_selected: Option<Reveal>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reveal {
    Controls,
    Fields,
}

struct Draft {
    id: usize,
    original: Option<CadProfile>,
    profile: Profile,
    center: [f64; 2],
    fields: Fields,
}

impl Draft {
    fn new(id: usize, original: Option<CadProfile>, profile: Profile, center: [f64; 2]) -> Self {
        Self {
            id,
            original,
            profile,
            center,
            fields: Fields::default(),
        }
    }

    fn authored(&self) -> Result<CadProfile, String> {
        let original = self.original.as_ref();
        let original = original.filter(|profile| shape_kind(profile) == self.profile.kind());
        let center = original.and_then(shape_center);
        let mut profile = self.profile.authored(original)?;
        if let CadProfile::Rectangle { center: value, .. }
        | CadProfile::Circle { center: value, .. } = &mut profile
        {
            let [x, y] = self.center;
            *value = match center {
                Some([old_x, old_y]) => [edited_length(x, old_x)?, edited_length(y, old_y)?],
                None => [literal_length(x)?, literal_length(y)?],
            };
        }
        Ok(profile)
    }

    fn valid(&self) -> bool {
        self.profile.valid()
            && self.fields.all_valid()
            && (!centered(self.profile.kind()) || fits(self.center))
    }

    fn dimension_unavailable(&self, slot: usize) -> Option<String> {
        let original = match (&self.original, &self.profile) {
            (Some(CadProfile::Rectangle { size, .. }), Profile::Rectangle(_)) => Some(&size[slot]),
            (Some(CadProfile::Circle { diameter, .. }), Profile::Circle(_)) => Some(diameter),
            _ => None,
        };
        if original.is_some_and(|dimension| !dimension.is_literal()) {
            Some("This dimension uses a source expression.".into())
        } else if !self.valid() {
            Some("Correct the cutout in the Sketch Palette first.".into())
        } else {
            None
        }
    }

    fn show(&mut self, ui: &mut egui::Ui) -> egui::Response {
        ui.push_id(self.id, |ui| {
            let previous = self.profile.kind();
            let mut selected = previous;
            widgets::form::stacked_choice(ui, "cutout-profile", "Shape", previous.label(), |ui| {
                for kind in ProfileKind::ALL {
                    widgets::form::menu_choice(ui, &mut selected, kind, kind.label());
                }
            });
            if selected != previous {
                if !fits(self.center) {
                    self.center = [0.; 2];
                }
                self.profile = new_profile(selected, self.center);
                self.fields = Fields::default();
            }
            self.fields.valid = true;
            if centered(selected) {
                super::show_center(ui, &mut self.fields, &mut self.center);
            }
            self.profile
                .show_fields(ui, &mut self.fields, None, false, false);
            match &mut self.profile {
                Profile::Polygon(polygon) => polygon.thumbnail(ui),
                Profile::Contour(contour) => contour.thumbnail(ui),
                _ => {}
            }
            if centered(selected) && !fits(self.center) {
                ui.colored_label(
                    theme::ERROR.color(),
                    "Use center coordinates within ±1,000 m.",
                );
            } else if centered(selected) && !self.profile.valid() {
                ui.colored_label(theme::ERROR.color(), "Use dimensions from 1 µm to 1,000 m.");
            }
        })
        .response
    }
}

impl Cutouts {
    pub(super) fn from_cad(profiles: &[CadProfile]) -> Self {
        let drafts = profiles
            .iter()
            .enumerate()
            .map(|(index, profile)| {
                let center = shape_center(profile)
                    .map_or([0.; 2], |point| point.each_ref().map(CadLength::metres));
                Draft::new(
                    index,
                    Some(profile.clone()),
                    Profile::from_cad(profile),
                    center,
                )
            })
            .collect();
        Self {
            drafts,
            selected: 0,
            next_id: profiles.len(),
            reveal_selected: None,
        }
    }

    pub(super) fn valid(&self) -> bool {
        self.drafts.iter().all(Draft::valid)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.drafts.is_empty()
    }

    pub(super) fn outlines(&self) -> impl Iterator<Item = Vec<[f64; 2]>> + '_ {
        self.drafts
            .iter()
            .map(|draft| outline(&draft.profile, draft.center))
    }

    pub(super) fn shapes(&self) -> impl Iterator<Item = (&Profile, [f64; 2])> + '_ {
        self.drafts
            .iter()
            .map(|draft| (&draft.profile, draft.center))
    }

    pub(super) fn shape_mut(&mut self, index: usize) -> &mut Profile {
        &mut self.drafts[index].profile
    }

    pub(super) fn show_point(
        &mut self,
        ui: &mut egui::Ui,
        index: usize,
        point: Point,
        parameters: Option<&BTreeMap<String, f64>>,
    ) {
        let draft = &mut self.drafts[index];
        ui.push_id(draft.id, |ui| match (&mut draft.profile, point) {
            (Profile::Polygon(polygon), Point::Vertex(index)) => polygon.show_vertex(ui, index),
            (Profile::Contour(contour), Point::Vertex(index) | Point::Arc(index)) => {
                contour.select_segment(index);
                contour.show_point(ui, parameters, matches!(point, Point::Arc(_)));
            }
            _ => {}
        });
    }

    pub(super) fn set_center(&mut self, index: usize, center: [f64; 2]) {
        let draft = &mut self.drafts[index];
        super::set_dragged_center(&mut draft.fields, &mut draft.center, center);
    }

    pub(super) fn snap_targets(&self) -> impl Iterator<Item = snap::Target<'_>> + '_ {
        self.drafts
            .iter()
            .flat_map(|draft| snap::profile(&draft.profile, draft.center, None))
    }

    pub(super) fn authored(&self) -> Result<Vec<CadProfile>, String> {
        self.drafts.iter().map(Draft::authored).collect()
    }

    pub(super) fn authored_at(&self, index: usize) -> Result<CadProfile, String> {
        self.drafts[index].authored()
    }

    pub(super) fn len(&self) -> usize {
        self.drafts.len()
    }

    pub(super) fn selected(&self) -> usize {
        self.selected
    }

    pub(super) fn select(&mut self, index: usize) {
        self.selected = index;
    }

    pub(super) fn circle_id(&self, index: usize) -> Option<usize> {
        let draft = self.drafts.get(index)?;
        matches!(draft.profile, Profile::Circle(_)).then_some(draft.id)
    }

    pub(super) fn circle_index(&self, id: usize) -> Option<usize> {
        self.drafts
            .iter()
            .position(|draft| draft.id == id && matches!(draft.profile, Profile::Circle(_)))
    }

    pub(super) fn circle(&self, id: usize) -> Option<(CadLength, [f64; 2])> {
        let draft = &self.drafts[self.circle_index(id)?];
        match draft.authored().ok()? {
            CadProfile::Circle { diameter, .. } => Some((diameter, draft.center)),
            _ => None,
        }
    }

    pub(super) fn set_circle_diameter(&mut self, id: usize, diameter: CadLength) {
        if let Some(index) = self.circle_index(id) {
            let draft = &mut self.drafts[index];
            draft.profile = Profile::Circle(diameter.metres());
            if let Some(CadProfile::Circle {
                diameter: original, ..
            }) = &mut draft.original
            {
                *original = diameter;
            } else {
                draft.original = Some(CadProfile::Circle {
                    diameter,
                    center: draft
                        .center
                        .map(|value| CadLength::literal_metres(value).unwrap()),
                });
            }
            draft.fields = Fields::default();
        }
    }

    pub(super) fn dimensions(
        &self,
        owner: &ObjectId,
        view: &Outline,
        selected: Option<usize>,
    ) -> Vec<annotation::Entry> {
        self.drafts
            .iter()
            .enumerate()
            .filter(|(index, draft)| {
                !matches!(draft.profile, Profile::Contour(_)) || selected == Some(*index)
            })
            .flat_map(|(index, draft)| {
                let measurements =
                    annotation::profile(&draft.profile, draft.center, view, |slot| {
                        draft.dimension_unavailable(slot)
                    });
                annotation::Entry::group(owner, Some(draft.id), measurements, move |_| {
                    selected == Some(index)
                })
            })
            .collect()
    }

    pub(super) fn dimension_editable(&self, index: usize) -> bool {
        let draft = &self.drafts[index];
        match &draft.profile {
            Profile::Circle(_) => draft.dimension_unavailable(0).is_none(),
            Profile::Rectangle(_) => (0..2).any(|slot| draft.dimension_unavailable(slot).is_none()),
            Profile::Contour(contour) => (0..contour.segment_selection().1)
                .any(|segment| contour.can_resize_dimension(segment).is_ok()),
            Profile::Polygon(_) => false,
        }
    }

    pub(super) fn apply_dimension(
        &mut self,
        cutout: usize,
        kind: annotation::Kind,
        metres: f64,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let draft = self
            .drafts
            .iter_mut()
            .find(|draft| draft.id == cutout)
            .ok_or("Select the cutout again to edit this dimension.")?;
        if let Profile::Contour(contour) = &mut draft.profile {
            return contour.apply_viewport_dimension(kind, metres, ctx);
        }
        let slot = kind
            .size_index()
            .ok_or("Select a cutout dimension to edit.")?;
        if let Some(reason) = draft.dimension_unavailable(slot) {
            return Err(reason);
        }
        let (_, value) = annotation::driving_length(&mut draft.profile, kind)
            .ok_or("Select the cutout again to edit this dimension.")?;
        *value = metres;
        // Discard any stale local field draft while retaining the authored center and expressions.
        draft.fields = Fields::default();
        Ok(())
    }

    pub(super) fn replace(&mut self, index: usize, profile: CadProfile) {
        let id = self.drafts[index].id;
        let center =
            shape_center(&profile).map_or([0.; 2], |point| point.each_ref().map(CadLength::metres));
        self.drafts[index] = Draft::new(
            id,
            Some(profile.clone()),
            Profile::from_cad(&profile),
            center,
        );
    }

    pub(super) fn remove(&mut self, index: usize) {
        self.drafts.remove(index);
        self.selected = self.selected.min(self.drafts.len().saturating_sub(1));
    }

    pub(super) fn add_inferred(&mut self, profile: CadProfile) {
        debug_assert!(self.drafts.len() < SketchProfile::MAX_CUTOUTS);
        let center =
            shape_center(&profile).map_or([0.; 2], |point| point.each_ref().map(CadLength::metres));
        let shape = Profile::from_cad(&profile);
        // A contour or polygon may extend below the Palette even when its selector fits.
        self.reveal_selected = Some(match shape {
            Profile::Contour(_) | Profile::Polygon(_) => Reveal::Controls,
            _ => Reveal::Fields,
        });
        self.selected = self.drafts.len();
        self.drafts
            .push(Draft::new(self.next_id, Some(profile), shape, center));
        self.next_id += 1;
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        outer: &Profile,
        center: [f64; 2],
        lock_cutout_order: bool,
        driven_cutouts: &[usize],
    ) {
        // Adding the first cutout also adds its picker, which can wrap the row.
        let reveal_selected = std::mem::take(&mut self.reveal_selected);
        let controls = ui.horizontal_wrapped(|ui| {
            if let Some(selected) = self.drafts.get(self.selected) {
                egui::ComboBox::from_id_salt("sketch-cutout")
                    .selected_text(format!(
                        "Cutout {} · {}",
                        self.selected + 1,
                        selected.profile.kind().label()
                    ))
                    .show_ui(ui, |ui| {
                        for (index, draft) in self.drafts.iter().enumerate() {
                            ui.selectable_value(
                                &mut self.selected,
                                index,
                                format!("Cutout {} · {}", index + 1, draft.profile.kind().label()),
                            );
                        }
                    });
            }
            if widgets::button::action(
                ui,
                "Add Cutout",
                widgets::Action::Ordinary,
                self.drafts.len() < SketchProfile::MAX_CUTOUTS,
            )
            .clicked()
            {
                self.selected = self.drafts.len();
                self.drafts.push(Draft::new(
                    self.next_id,
                    None,
                    Profile::Circle(0.008),
                    center,
                ));
                self.next_id += 1;
                self.reveal_selected = Some(Reveal::Fields);
                ui.ctx().request_repaint();
            }
        });
        if reveal_selected == Some(Reveal::Controls)
            && !ui.clip_rect().contains_rect(controls.response.rect)
        {
            controls.response.scroll_to_me(None);
        }
        if driven_cutouts.contains(&self.selected) {
            ui.weak("Select the cutout in the viewport to edit its offset distance.");
        } else if let Some(draft) = self.drafts.get_mut(self.selected) {
            let fields = draft.show(ui);
            if reveal_selected == Some(Reveal::Fields) && !ui.clip_rect().contains_rect(fields.rect)
            {
                fields.scroll_to_me(None);
            }
            if widgets::button::action(
                ui,
                "Remove Cutout",
                widgets::Action::Ordinary,
                !lock_cutout_order,
            )
            .on_disabled_hover_text("Detach the offset before removing a cutout.")
            .clicked()
            {
                self.remove(self.selected);
            }
        }
        if self.drafts.len() > 1 {
            self.preview(ui, outer, center);
        }
    }

    fn preview(&mut self, ui: &mut egui::Ui, outer: &Profile, center: [f64; 2]) {
        let outlines = std::iter::once(outline(outer, center))
            .chain(self.outlines())
            .collect::<Vec<_>>();
        let Some(view) = Outline::new(ui, outlines.iter().flatten().copied()) else {
            return;
        };
        let outlines = outlines
            .into_iter()
            .map(|boundary| {
                boundary
                    .into_iter()
                    .map(|point| view.project(point))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        if view.response.clicked()
            && let Some(pointer) = view.response.interact_pointer_pos()
            && let Some((index, _)) = outlines[1..]
                .iter()
                .enumerate()
                .flat_map(|(index, boundary)| {
                    boundary
                        .windows(2)
                        .map(move |edge| (index, screen_distance_sq(pointer, edge[0], edge[1])))
                })
                .filter(|(_, distance)| *distance <= 64.)
                .min_by(|(_, a), (_, b)| a.total_cmp(b))
        {
            self.selected = index;
        }
        for (index, points) in outlines.into_iter().enumerate() {
            let accent = index == self.selected + 1;
            let stroke = if accent {
                egui::Stroke::new(2., theme::ACCENT.color())
            } else {
                egui::Stroke::new(1.5, theme::BORDER.color())
            };
            view.painter.add(egui::Shape::line(points, stroke));
        }
    }
}

pub(super) fn outline(profile: &Profile, [x, y]: [f64; 2]) -> Vec<[f64; 2]> {
    match profile {
        Profile::Rectangle([width, height]) => {
            let [w, h] = [width * 0.5, height * 0.5];
            vec![
                [x - w, y - h],
                [x + w, y - h],
                [x + w, y + h],
                [x - w, y + h],
                [x - w, y - h],
            ]
        }
        Profile::Circle(diameter) => {
            let r = diameter * 0.5;
            let mut outline: Vec<_> = (0..48)
                .map(|step| {
                    let angle = std::f64::consts::TAU * f64::from(step) / 48.;
                    let (sin, cos) = angle.sin_cos();
                    [x + r * cos, y + r * sin]
                })
                .collect();
            outline.push(outline[0]);
            outline
        }
        Profile::Polygon(polygon) => polygon.outline(),
        Profile::Contour(contour) => contour.outline(),
    }
}

fn centered(kind: ProfileKind) -> bool {
    matches!(kind, ProfileKind::Rectangle | ProfileKind::Circle)
}

pub(super) fn shape_center(profile: &CadProfile) -> Option<&[CadLength; 2]> {
    match profile {
        CadProfile::Rectangle { center, .. } | CadProfile::Circle { center, .. } => Some(center),
        CadProfile::Polygon(_) | CadProfile::Contour(_) => None,
    }
}

fn shape_kind(profile: &CadProfile) -> ProfileKind {
    match profile {
        CadProfile::Rectangle { .. } => ProfileKind::Rectangle,
        CadProfile::Circle { .. } => ProfileKind::Circle,
        CadProfile::Polygon(_) => ProfileKind::Polygon,
        CadProfile::Contour(_) => ProfileKind::Contour,
    }
}

fn new_profile(kind: ProfileKind, [x, y]: [f64; 2]) -> Profile {
    let r = 0.004;
    match kind {
        ProfileKind::Rectangle => Profile::Rectangle([r * 2.; 2]),
        ProfileKind::Circle => Profile::Circle(r * 2.),
        ProfileKind::Polygon => Profile::Polygon(Polygon::from_coords([
            [x - r, y - r],
            [x + r, y - r],
            [x + r, y + r],
            [x - r, y + r],
        ])),
        ProfileKind::Contour => Profile::Contour(Contour::semicircle([x, y], r)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adding_a_cutout_reveals_its_fields_in_a_short_palette() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        let mut cutouts = Cutouts::default();
        let mut frame = |events| {
            let mut viewport = egui::Rect::NOTHING;
            let output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(320., 310.),
                    )),
                    ..Default::default()
                },
                |ui| {
                    viewport = egui::ScrollArea::vertical()
                        .animated(false)
                        .show(ui, |ui| {
                            ui.add_space(220.);
                            cutouts.show(
                                ui,
                                &Profile::Rectangle([0.06, 0.04]),
                                [0.; 2],
                                false,
                                &[],
                            );
                        })
                        .inner_rect;
                },
            );
            let nodes = output
                .platform_output
                .accesskit_update
                .clone()
                .unwrap()
                .nodes;
            output.drop_without_applying_deltas();
            (viewport, nodes)
        };
        frame(vec![]);
        let (_, before) = frame(vec![]);
        let add = before
            .iter()
            .find_map(|(_, node)| {
                (node.label() == Some("Add Cutout"))
                    .then(|| node.bounds())
                    .flatten()
            })
            .unwrap();
        let pos = egui::pos2(
            ((add.x0 + add.x1) * 0.5) as f32,
            ((add.y0 + add.y1) * 0.5) as f32,
        );
        for pressed in [true, false] {
            frame(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        frame(vec![]);
        let (viewport, after) = frame(vec![]);
        for field in ["Center X", "Center Y", "Diameter"] {
            let bounds = after
                .iter()
                .find_map(|(_, node)| {
                    (node.role() == egui::accesskit::Role::TextInput && node.label() == Some(field))
                        .then(|| node.bounds())
                        .flatten()
                })
                .unwrap();
            assert!(bounds.y0 >= f64::from(viewport.top()));
            assert!(
                bounds.y1 <= f64::from(viewport.bottom()),
                "{field}: {bounds:?}"
            );
        }
    }
}
