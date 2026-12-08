//! Place, preview and apply a dimensioned bore on an existing CAD Solid.

use std::{collections::BTreeMap, path::Path, time::Duration};

use phoxal::model::identity::{ObjectId, SourceDigest};

use super::cad_edit::{LengthDisplayUnit, LengthInput};
use super::{
    Editor, Fields, PendingStockPick, StockResult, axes, cad_edit, cad_task, egui, theme, widgets,
};
use crate::{
    assets::{
        StockPick,
        step::{StockFaceMiss, StockFaceReport},
    },
    model::Axis,
    source::{
        CadGeometry, CadHoleCenter, CadHoleDepth, CadHolePoint, CadLength, Definition, Pose, Solid,
    },
    ui::quantity,
};

const INITIAL_DIAMETER: f64 = 0.006;
const INITIAL_DEPTH: f64 = 0.003;

pub(super) struct Task {
    feature: ObjectId,
    entry: Option<Entry>,
    center: [f64; 3],
    coordinates: Fields,
    from_sketch: bool,
    choosing_face: bool,
    point: Option<(CadHoleCenter, String)>,
    diameter: LengthInput,
    blind: bool,
    depth: LengthInput,
    parameters: BTreeMap<String, f64>,
    picking: Option<PendingStockPick<StockFaceReport>>,
    pub(super) preview: cad_edit::Preview,
    feedback: Option<cad_edit::PreviewError>,
}

struct Entry {
    side: Axis,
    placement: Option<Placement>,
}

struct Placement {
    pose: Pose,
    base_digest: Option<[u8; 32]>,
    depth_axis: f64,
    boundary: Vec<Vec<[f64; 2]>>,
}

struct PointCandidate {
    screen: egui::Pos2,
    local: [f64; 3],
    center: CadHoleCenter,
    label: String,
}

impl Task {
    pub(super) fn new(
        cad: &CadGeometry,
        parameters: BTreeMap<String, f64>,
        center: [f64; 3],
        unit: LengthDisplayUnit,
    ) -> Self {
        Self {
            feature: cad_edit::next_feature(cad, "hole"),
            entry: None,
            center,
            coordinates: Fields::default(),
            from_sketch: false,
            choosing_face: false,
            point: None,
            diameter: LengthInput::new(INITIAL_DIAMETER, unit),
            blind: false,
            depth: LengthInput::new(INITIAL_DEPTH, unit),
            parameters,
            picking: None,
            preview: cad_edit::Preview::default(),
            feedback: None,
        }
    }

    pub(super) fn has_changes(&self) -> bool {
        self.entry.is_some()
            || self.from_sketch
            || self.diameter.changed_from(INITIAL_DIAMETER)
            || self.blind
            || self.depth.changed_from(INITIAL_DEPTH)
    }

    pub(super) fn can_pick(&self) -> bool {
        self.can_edit() && (!self.from_sketch || self.choosing_face || self.face().is_none())
    }

    fn can_edit(&self) -> bool {
        self.picking.is_none()
    }

    fn face(&self) -> Option<(Axis, &Placement)> {
        let entry = self.entry.as_ref()?;
        Some((entry.side, entry.placement.as_ref()?))
    }

    pub(super) fn sketch_points(
        &mut self,
        ui: &egui::Ui,
        editor: &Editor,
        body: &Solid,
        response: &egui::Response,
        allowed: bool,
    ) {
        if !self.from_sketch || self.choosing_face || !self.can_edit() {
            return;
        }
        let Some((side, face)) = self.face() else {
            return;
        };
        let Some(document) = editor.document() else {
            return;
        };
        let Definition::Assembly(component) = document.definition() else {
            return;
        };
        let transform = crate::mechanics::relative(body.pose, Pose::default());
        let cursor = (allowed && !response.dragged())
            .then(|| response.hover_pos().or(response.interact_pointer_pos()))
            .flatten();
        let depth_axis = normal_axis(side);
        let selected = self.point.as_ref().map(|(center, _)| center);
        let bodies = crate::viewport::bodies(editor);
        let mut nearest: Option<(f32, PointCandidate)> = None;
        for sketch in &component.sketches {
            for point in &sketch.points {
                let binding = CadHolePoint {
                    sketch: sketch.id.clone(),
                    point: point.id.clone(),
                    solid_from_component: transform,
                };
                let Ok(center) = binding.resolve(sketch, side) else {
                    continue;
                };
                let metres = center.metres();
                if !face.boundary.iter().fold(false, |inside, ring| {
                    inside ^ super::sketch::inside_outline(ring, metres)
                }) {
                    continue;
                }
                let mut local = [0.; 3];
                local[depth_axis] = face.depth_axis;
                for (axis, value) in side.plane_indices().into_iter().zip(metres) {
                    local[axis] = value;
                }
                let world = crate::mechanics::point(face.pose, local);
                let Some(screen) = crate::workbench::spatial::project(editor, world.into())
                    .filter(|screen| response.rect.contains(*screen))
                else {
                    continue;
                };
                let Some(surface) = crate::viewport::surface_among(editor, screen, &bodies) else {
                    continue;
                };
                let distance = bevy::math::DVec3::from_array(surface.position)
                    .distance(bevy::math::DVec3::from_array(world));
                if surface.body.object != body.id
                    || surface.body.scope != editor.occurrence
                    || distance > 1e-5
                {
                    continue;
                }
                let active = selected == Some(&center);
                let color = if active {
                    theme::ACCENT.color()
                } else {
                    theme::TEXT.color()
                };
                super::sketch::paint_reference_point(
                    ui.painter(),
                    screen,
                    egui::Stroke::new(1.5, color),
                );
                if let Some(distance) = cursor
                    .map(|cursor| cursor.distance_sq(screen))
                    .filter(|&distance| distance <= 100.)
                    && nearest.as_ref().is_none_or(|(best, ..)| distance < *best)
                {
                    nearest = Some((
                        distance,
                        PointCandidate {
                            screen,
                            local,
                            center,
                            label: format!("{} · {}", sketch.label, point.id),
                        },
                    ));
                }
            }
        }
        if let Some((
            _,
            PointCandidate {
                screen,
                local,
                center,
                label,
            },
        )) = nearest
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            super::sketch::paint_reference_point(
                ui.painter(),
                screen,
                egui::Stroke::new(2., theme::ACCENT.color()),
            );
            if response.clicked_by(egui::PointerButton::Primary) {
                self.center = local;
                self.point = Some((center, label));
                self.feedback = None;
            }
        } else if allowed && response.clicked_by(egui::PointerButton::Primary) {
            self.feedback = Some(cad_edit::PreviewError::Action(
                "Choose a Sketch point on this entry face.".into(),
            ));
        }
    }

    pub(super) fn select_from_viewport(
        &mut self,
        revision: SourceDigest,
        result: Result<(StockPick<StockFaceReport>, Pose), String>,
        explicit: bool,
    ) {
        self.feedback = None;
        match result {
            Ok(hit) => self.picking = Some(PendingStockPick::new(revision, hit, explicit)),
            Err(error) if explicit => self.feedback = Some(cad_edit::PreviewError::Action(error)),
            Err(_) => {}
        }
    }

    pub(super) fn outline(&self) -> Option<([f64; 3], [f64; 3], f64)> {
        if self.preview.ready()
            || !self.coordinates.all_valid()
            || (self.from_sketch && self.point.is_none())
        {
            return None;
        }
        let entry = self.entry.as_ref()?;
        let placement = entry.placement.as_ref()?;
        let diameter = self.diameter.parse(&self.parameters).ok()?.metres();
        let normal = (bevy::math::DQuat::from_array(placement.pose.rotation)
            * bevy::math::DVec3::from_array(entry.side.vector()))
        .to_array();
        (diameter >= 1e-6).then(|| {
            (
                crate::mechanics::point(placement.pose, self.center),
                normal,
                diameter * 0.5,
            )
        })
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        editor: &Editor,
        owner: &Path,
        solid: &ObjectId,
        source_current: bool,
    ) -> bool {
        cad_task::body(ui, |ui| {
            let working = self.picking.is_some();
            let face = self.entry.as_ref().map_or("Select a planar face", |entry| {
                cad_edit::side_name(entry.side)
            });
            let selection = cad_task::selection_with_clear(
                ui,
                "Entry face",
                face,
                source_current && !working,
                self.can_pick(),
                self.entry.as_ref().map(|_| "Clear entry face"),
            );
            if matches!(selection, cad_task::SelectionAction::Clear) {
                self.entry = None;
                self.point = None;
                self.coordinates = Fields::default();
            }
            if !matches!(selection, cad_task::SelectionAction::Wait) {
                self.preview.reset();
                self.feedback = None;
                self.choosing_face = true;
            }
            if !working && self.feedback.is_none() && (self.entry.is_none() || self.choosing_face) {
                ui.label(if self.from_sketch && !self.can_pick() {
                    "Pick a Sketch point on the entry face."
                } else if self.entry.is_some() {
                    "Click a flat face on this Solid to move the center."
                } else {
                    "Click a flat face on this Solid to place the center."
                });
            }
            if self.picking.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Locating center…");
                });
                ui.ctx().request_repaint_after(Duration::from_millis(50));
            }
            if !source_current {
                ui.colored_label(
                    theme::WARNING.color(),
                    "Source changed. Reopen Hole to continue.",
                );
            }
            let editable = source_current && !working;
            let placement = ui
                .add_enabled_ui(editable, |ui| self.show_placement(ui))
                .inner;
            let (diameter, depth) = ui.add_enabled_ui(editable, |ui| self.show_size(ui)).inner;
            let base_digest = self
                .entry
                .as_ref()
                .and_then(|entry| entry.placement.as_ref()?.base_digest);
            let choosing_new_face = self.choosing_face
                && self
                    .entry
                    .as_ref()
                    .is_some_and(|entry| entry.placement.is_some());
            let candidate = placement
                .filter(|_| editable && !choosing_new_face)
                .and_then(|(side, center)| {
                    Some(cad_edit::PreviewInput::Hole(
                        side, center, diameter?, depth?,
                    ))
                });
            self.preview
                .update(ui, candidate, &mut self.feedback, |input| {
                    cad_edit::prepare_solid(
                        editor,
                        owner,
                        solid,
                        base_digest,
                        vec![input.edit(solid, &self.feature)],
                    )
                });
            self.show_feedback(ui);
            if let Some(cad_edit::PreviewError::Build(diagnostic)) = &self.feedback {
                widgets::diagnostics::disclosure(ui, "Details", &diagnostic.message);
            }
        });
        let actions = self.preview.actions(ui, "Add Hole");
        if actions.accept {
            self.preview.apply();
        }
        actions.cancel
    }

    fn show_placement(&mut self, ui: &mut egui::Ui) -> Option<(Axis, CadHoleCenter)> {
        let side = self.entry.as_ref().map(|entry| entry.side);
        let previous = self.from_sketch;
        widgets::form::choice(
            ui,
            "cad-hole-placement",
            "Placement",
            if self.from_sketch {
                "Sketch Point"
            } else {
                "On Face"
            },
            |ui| {
                widgets::form::menu_choice(ui, &mut self.from_sketch, false, "On Face");
                widgets::form::menu_choice(ui, &mut self.from_sketch, true, "Sketch Point");
            },
        );
        if previous != self.from_sketch {
            self.choosing_face = false;
            self.point = None;
            self.coordinates = Fields::default();
            self.feedback = None;
        }
        let center = if self.from_sketch {
            let label = self
                .point
                .as_ref()
                .map_or("Select a Sketch point", |(_, label)| label);
            let selection = cad_task::selection_with_clear(
                ui,
                "Sketch point",
                label,
                self.face().is_some(),
                !self.choosing_face,
                self.point.as_ref().map(|_| "Clear Sketch point"),
            );
            if matches!(selection, cad_task::SelectionAction::Clear) {
                self.point = None;
            }
            if !matches!(selection, cad_task::SelectionAction::Wait) {
                self.choosing_face = false;
                self.feedback = None;
            }
            self.point.as_ref().map(|(center, _)| center.clone())
        } else {
            side.and_then(|side| self.show_center(ui, side))
                .map(CadHoleCenter::Coordinates)
        };
        egui::CollapsingHeader::new("Choose Entry Side")
            .id_salt("cad-hole-entry")
            .show(ui, |ui| {
                let mut chosen = side;
                widgets::form::stacked_choice(
                    ui,
                    "cad-hole-side",
                    "Entry side",
                    chosen.map_or("Choose a side", cad_edit::side_name),
                    |ui| {
                        for side in axes() {
                            widgets::form::menu_choice(
                                ui,
                                &mut chosen,
                                Some(side),
                                cad_edit::side_name(side),
                            );
                        }
                    },
                );
                if chosen != side {
                    self.entry = chosen.map(|side| Entry {
                        side,
                        placement: None,
                    });
                    self.coordinates = Fields::default();
                    self.point = None;
                    self.choosing_face = true;
                    self.feedback = None;
                }
            });
        (side == self.entry.as_ref().map(|entry| entry.side)).then_some((side?, center?))
    }

    fn show_size(&mut self, ui: &mut egui::Ui) -> (Option<CadLength>, Option<CadHoleDepth>) {
        if self
            .diameter
            .edit(ui, "Diameter", widgets::text_field::inline)
        {
            self.feedback = None;
        }
        let diameter = self.diameter.positive(ui, &self.parameters);
        let was_blind = self.blind;
        widgets::form::choice(
            ui,
            "cad-hole-depth-mode",
            "Hole type",
            if was_blind { "Blind" } else { "Through" },
            |ui| {
                widgets::form::menu_choice(ui, &mut self.blind, false, "Through");
                widgets::form::menu_choice(ui, &mut self.blind, true, "Blind");
            },
        );
        if self.blind != was_blind {
            self.feedback = None;
        }
        let depth = if self.blind {
            if self.depth.edit(ui, "Depth", widgets::text_field::inline) {
                self.feedback = None;
            }
            self.depth
                .positive(ui, &self.parameters)
                .map(CadHoleDepth::Blind)
        } else {
            Some(CadHoleDepth::Through)
        };
        (diameter, depth)
    }

    fn show_feedback(&self, ui: &mut egui::Ui) {
        match &self.feedback {
            Some(cad_edit::PreviewError::Action(message)) => {
                ui.colored_label(theme::ERROR.color(), message);
            }
            Some(cad_edit::PreviewError::Build(diagnostic)) => {
                let message = if diagnostic.message.contains("Blind hole needs") {
                    "Reduce the depth or diameter, or move the center."
                } else if diagnostic
                    .message
                    .contains(&format!("CAD feature '{}':", self.feature))
                {
                    "Move the center or reduce the diameter."
                } else {
                    "Could not build the CAD preview."
                };
                ui.colored_label(theme::ERROR.color(), message);
            }
            None => {}
        }
    }

    fn show_center(&mut self, ui: &mut egui::Ui, side: Axis) -> Option<[f64; 2]> {
        let axes = side.plane_indices();
        let (_, factor) = quantity::preferred(ui.ctx(), "m", 1.);
        let limit = 1e3 / factor;
        self.coordinates.valid = true;
        ui.columns(2, |columns| {
            for (ui, axis) in columns.iter_mut().zip(axes) {
                let previous = self.center[axis];
                let label = ["Center X", "Center Y", "Center Z"][axis];
                self.center[axis] = self.coordinates.number_with_spec(
                    ui,
                    label,
                    label,
                    previous,
                    ("m", 1.),
                    |spec| {
                        spec.hard_range = Some(-limit..=limit);
                        spec.round_coordinate = true;
                        spec.step = 0.0001 / factor;
                    },
                );
                if previous != self.center[axis] {
                    self.feedback = None;
                }
            }
        });
        self.coordinates
            .all_valid()
            .then(|| axes.map(|axis| self.center[axis]))
    }

    pub(super) fn poll(
        &mut self,
        editor: &mut Editor,
        owner: &Path,
        revision: SourceDigest,
    ) -> bool {
        if let Some(result) = self.picking.as_mut().and_then(PendingStockPick::poll) {
            self.picking = None;
            self.accept_pick(editor, result);
        }
        match self.preview.poll(editor, owner, revision) {
            Ok(applied) => applied,
            Err(error) => {
                self.feedback = Some(error);
                false
            }
        }
    }

    pub(super) fn accept_pick(&mut self, editor: &Editor, pick: StockResult<StockFaceReport>) {
        self.feedback = self
            .admit_pick(
                editor,
                pick.revision,
                pick.pose,
                pick.base_digest,
                pick.result,
            )
            .err()
            .filter(|_| pick.explicit)
            .map(cad_edit::PreviewError::Action);
    }

    fn admit_pick(
        &mut self,
        editor: &Editor,
        revision: SourceDigest,
        pose: Pose,
        base_digest: Option<[u8; 32]>,
        result: Result<StockFaceReport, String>,
    ) -> Result<(), String> {
        if editor.authoring_digest().as_ref() != Ok(&revision) {
            return Err("Geometry changed. Reopen Hole to place the center.".into());
        }
        let report = result?;
        let hit = report.hit.ok_or(match report.reason {
            Some(StockFaceMiss::AmbiguousStockFace) => {
                "This base face is split. Choose another entry face."
            }
            Some(StockFaceMiss::UntrackedFace) => {
                "Choose an exterior planar face from the CAD base."
            }
            _ => "Click inside a visible planar face.",
        })?;
        let side = Axis::parse(&hit.side).ok_or("The selected face has no valid side.")?;
        let axes = side.plane_indices();
        self.center = hit.point_m;
        self.coordinates = Fields::default();
        self.point = None;
        self.choosing_face = false;
        self.entry = Some(Entry {
            side,
            placement: Some(Placement {
                pose,
                base_digest,
                depth_axis: hit.point_m[normal_axis(side)],
                boundary: hit
                    .boundary_m
                    .into_iter()
                    .map(|ring| {
                        ring.into_iter()
                            .map(|point| axes.map(|axis| point[axis]))
                            .collect()
                    })
                    .collect(),
            }),
        });
        Ok(())
    }
}

fn normal_axis(side: Axis) -> usize {
    let [a, b] = side.plane_indices();
    3 - a - b
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        assets::{
            self,
            step::{PickKind, PickRay},
        },
        source::{CadOperation, Definition, Geometry},
        ui_qualification::{click, context, frame},
    };

    #[test]
    #[ignore = "requires the Open Cascade worker"]
    fn hole_preview_preserves_the_picked_center_and_applies_one_feature() {
        for (stock, entry_z) in [
            (
                r#"<sketch id="blank" plane="xy"><profile id="outline"><rectangle width="72 mm" height="40 mm"/></profile></sketch>
<solid id="deck" geometry="cad"><cad><extrude id="stock" sketch="blank" profile="outline" depth="8 mm"/></cad></solid>"#,
                0.008,
            ),
            (
                r#"<solid id="deck" geometry="cad"><cad><cylinder id="stock" radius="0.02" length="0.008"/></cad></solid>"#,
                0.004,
            ),
        ] {
            check_hole_preview(stock, entry_z);
        }
    }

    fn check_hole_preview(stock: &str, entry_z: f64) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(
            &path,
            format!(
                r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Chassis">
 {stock}
 <primary body="deck"/>
</component>"#
            ),
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        editor.select(ObjectId::new("deck").unwrap());
        let original = editor.document().unwrap();
        let revision = original.digest();
        let Definition::Assembly(component) = original.definition() else {
            panic!("expected Component")
        };
        let Geometry::Cad(cad) = &component.solids[0].geometry else {
            panic!("expected CAD")
        };
        let owner = editor.active.clone().unwrap();
        let stages = std::cell::RefCell::new(Vec::new());
        let assets::PreparedCad {
            key,
            asset: prepared,
            ..
        } = assets::prepare_cad_preview(
            &owner,
            cad,
            None,
            None,
            &std::sync::atomic::AtomicBool::new(false),
            |stage| stages.borrow_mut().push(stage),
        )
        .unwrap();
        assert_eq!(
            stages.into_inner(),
            [
                assets::CadPreviewStage::ReadInputs,
                assets::CadPreviewStage::Evaluate,
                assets::CadPreviewStage::PrepareDisplay,
            ],
        );
        let pick = assets::prepare_stock_face(
            editor.resolved.as_ref().unwrap(),
            &owner,
            cad,
            &key,
            &prepared,
            PickRay {
                kind: PickKind::StockFace,
                origin: [0.012, -0.005, 0.1],
                direction: [0., 0., -1.],
                range: 1.,
                tolerance: 0.0001,
            },
        )
        .unwrap();
        editor.assets.ready.insert(key, prepared);

        let ctx = context();
        click(&ctx, &mut editor, "Hole");
        assert!(!editor.has_unapplied_editor_draft());
        assert!(super::super::cad_hole_outline(&editor).is_none());
        let captured = editor.authoring_digest().unwrap();
        let panel = editor
            .construction
            .solid
            .as_mut()
            .unwrap()
            .cad_panel
            .as_mut()
            .unwrap();
        let super::super::CadPanel::Hole(task) = panel else {
            panic!("expected Hole")
        };
        task.select_from_viewport(captured, Ok((pick, Pose::default())), true);
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        while super::super::cad_hole_outline(&editor).is_none() {
            let labels = frame(&ctx, &mut editor, vec![]);
            assert!(
                std::time::Instant::now() < deadline,
                "Hole center was not resolved: {:?}",
                labels.keys().collect::<Vec<_>>()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        let (point, normal, radius) = super::super::cad_hole_outline(&editor).unwrap();
        assert!((point[2] - entry_z).abs() < 1e-12);
        assert_eq!(normal, Axis::PositiveZ.vector());
        assert_eq!(radius, 0.003);

        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        while super::super::cad_modifier_preview(&editor).is_none() {
            assert!(
                std::time::Instant::now() < deadline,
                "Hole preview was not prepared"
            );
            frame(&ctx, &mut editor, vec![]);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(editor.document().unwrap().digest(), revision);
        assert!(!editor.session.as_ref().unwrap().has_undo());
        click(&ctx, &mut editor, "Add Hole");
        frame(&ctx, &mut editor, vec![]);
        assert!(super::super::cad_modifier_preview(&editor).is_none());
        let document = editor.document().unwrap();
        let Definition::Assembly(component) = document.definition() else {
            panic!("expected Component")
        };
        let Geometry::Cad(cad) = &component.solids[0].geometry else {
            panic!("expected CAD")
        };
        assert_eq!(cad.features.len(), 1);
        assert!(component.solids[0].geometry.solid_cylinder().is_none());
        let CadOperation::Hole {
            side,
            center,
            diameter,
            depth,
        } = &cad.features[0].operation
        else {
            panic!("expected Hole");
        };
        assert_eq!(*side, Axis::PositiveZ);
        let [x, y] = center.metres();
        assert!((x - 0.012).abs() < 1e-12 && (y + 0.005).abs() < 1e-12);
        assert_eq!(diameter.metres(), 0.006);
        assert!(matches!(depth, CadHoleDepth::Through));
        assert!(editor.session.as_ref().unwrap().has_undo());
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), revision);
    }
}
