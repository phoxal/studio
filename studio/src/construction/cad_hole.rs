//! Place, preview and apply a dimensioned bore on an existing CAD Solid.

use std::{collections::BTreeMap, path::Path, time::Duration};

use bevy::math::DVec3;
use phoxal::model::identity::{ObjectId, SourceDigest};

use super::cad_edit::{LengthDisplayUnit, LengthInput};
use super::{Editor, Fields, PendingStockPick, axes, cad_canvas, cad_edit, egui, theme, widgets};
use crate::{
    assets::{
        StockPick,
        step::{StockFaceMiss, StockFaceReport},
    },
    model::Axis,
    source::{CadGeometry, CadHoleDepth, CadLength, Edit, Pose},
    ui::quantity,
};

const INITIAL_DIAMETER: f64 = 0.006;
const INITIAL_DEPTH: f64 = 0.003;

pub(super) struct Task {
    feature: ObjectId,
    entry: Option<Entry>,
    center: [f64; 3],
    coordinates: Fields,
    diameter: LengthInput,
    blind: bool,
    depth: LengthInput,
    parameters: BTreeMap<String, f64>,
    picking: Option<PendingStockPick<StockFaceReport>>,
    pub(super) preview: cad_edit::Preview,
    latest: cad_canvas::Latest<HoleInput>,
    feedback: Option<cad_edit::PreviewError>,
}

#[derive(PartialEq)]
struct HoleInput {
    side: Axis,
    center: [f64; 2],
    diameter: CadLength,
    depth: CadHoleDepth,
    base_digest: Option<[u8; 32]>,
}

struct Entry {
    side: Axis,
    placement: Option<Placement>,
}

struct Placement {
    pose: Pose,
    base_digest: Option<[u8; 32]>,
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
            diameter: LengthInput::new(INITIAL_DIAMETER, unit),
            blind: false,
            depth: LengthInput::new(INITIAL_DEPTH, unit),
            parameters,
            picking: None,
            preview: cad_edit::Preview::default(),
            latest: cad_canvas::Latest::default(),
            feedback: None,
        }
    }

    pub(super) fn has_changes(&self) -> bool {
        self.entry.is_some()
            || self.diameter.changed_from(INITIAL_DIAMETER)
            || self.blind
            || self.depth.changed_from(INITIAL_DEPTH)
    }

    pub(super) fn can_pick(&self) -> bool {
        self.picking.is_none()
    }

    pub(super) fn select_from_viewport(
        &mut self,
        revision: SourceDigest,
        result: Result<(StockPick<StockFaceReport>, Pose), String>,
    ) {
        self.feedback = None;
        match result {
            Ok((pick, pose)) => {
                self.picking = Some(PendingStockPick {
                    revision,
                    pick,
                    pose,
                })
            }
            Err(error) => self.feedback = Some(cad_edit::PreviewError::Action(error)),
        }
    }

    pub(super) fn outline(&self) -> Option<([f64; 3], [f64; 3], f64)> {
        if self.preview.ready() || !self.coordinates.all_valid() {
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

    pub(super) fn show_canvas(
        &mut self,
        ui: &mut egui::Ui,
        editor: &Editor,
        owner: &Path,
        solid: &ObjectId,
        source_current: bool,
    ) -> (egui::Rect, bool, bool) {
        let anchor = self
            .entry
            .as_ref()
            .and_then(|entry| entry.placement.as_ref())
            .map(|placement| {
                DVec3::from_array(crate::mechanics::point(placement.pose, self.center))
            });
        let anchor = anchor.and_then(|point| crate::workbench::spatial::project(editor, point));
        let mut cancel = false;
        let rect = cad_canvas::anchored(
            ui,
            editor,
            "viewport-hole",
            anchor,
            egui::vec2(260., 275.),
            |ui| {
                ui.strong("Hole");
                let picking = self.picking.is_some();
                if picking {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.weak("Locating center…");
                    });
                    ui.ctx().request_repaint_after(Duration::from_millis(50));
                } else if self.entry.is_none() {
                    ui.weak("Click a flat face to place the center.");
                }
                let editable = source_current && !picking;
                let (diameter, depth) = ui.add_enabled_ui(editable, |ui| self.show_size(ui)).inner;
                ui.add_enabled_ui(editable, |ui| {
                    cad_canvas::options(ui, |ui| {
                        egui::CollapsingHeader::new("Placement").show(ui, |ui| {
                            self.show_placement(ui);
                        });
                    })
                });
                let input = match (&self.entry, diameter, depth) {
                    (Some(entry), Some(diameter), Some(depth))
                        if editable && self.coordinates.all_valid() =>
                    {
                        Some(HoleInput {
                            side: entry.side,
                            center: plane_axes(entry.side).map(|axis| self.center[axis]),
                            diameter,
                            depth,
                            base_digest: entry
                                .placement
                                .as_ref()
                                .and_then(|placement| placement.base_digest),
                        })
                    }
                    _ => None,
                };
                self.latest
                    .refresh(ui, &mut self.preview, &mut self.feedback, input, |input| {
                        cad_edit::prepare_solid(
                            editor,
                            owner,
                            solid,
                            input.base_digest,
                            vec![Edit::AddCadHole {
                                solid: solid.clone(),
                                feature: self.feature.clone(),
                                side: input.side,
                                center: input.center,
                                diameter: input.diameter.clone(),
                                depth: input.depth.clone(),
                            }],
                        )
                    });
                self.latest.status(ui, &self.preview);
                self.show_feedback(ui);
                if !source_current {
                    ui.colored_label(
                        theme::WARNING.color(),
                        "Source changed. Reopen Hole to continue.",
                    );
                }
                let (apply, discard) =
                    cad_canvas::actions(ui, "Add Hole", editable && self.preview.ready());
                cancel = discard;
                if !cancel && editable && apply {
                    self.preview.apply();
                }
            },
        );
        (rect, cancel, false)
    }

    fn show_placement(&mut self, ui: &mut egui::Ui) {
        let side = self.entry.as_ref().map(|entry| entry.side);
        if let Some(side) = side {
            ui.label(format!("Entry face · {}", cad_edit::side_name(side)));
        }
        if let Some(side) = side {
            self.show_center(ui, side);
        }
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
                    self.feedback = None;
                }
            });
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
                let message = if diagnostic.contains("Blind hole needs") {
                    "Reduce the depth or diameter, or move the center."
                } else if diagnostic.contains(&format!("CAD feature '{}':", self.feature)) {
                    "Move the center or reduce the diameter."
                } else {
                    "Could not build the CAD preview."
                };
                ui.colored_label(theme::ERROR.color(), message);
            }
            None => {}
        }
    }

    fn show_center(&mut self, ui: &mut egui::Ui, side: Axis) {
        let axes = plane_axes(side);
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
    }

    pub(super) fn poll(
        &mut self,
        editor: &mut Editor,
        owner: &Path,
        revision: SourceDigest,
    ) -> bool {
        if let Some(pending) = &mut self.picking
            && let Some(result) = pending.pick.job.poll()
        {
            let pose = pending.pose;
            let base_digest = pending.pick.base_digest;
            let captured = pending.revision;
            self.picking = None;
            self.feedback = self
                .admit_pick(editor, captured, pose, base_digest, result)
                .err()
                .map(cad_edit::PreviewError::Action);
        }
        match self.preview.poll(editor, owner, revision) {
            Ok(applied) => applied,
            Err(error) => {
                self.feedback = Some(error);
                false
            }
        }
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
        self.center = hit.point_m;
        self.coordinates = Fields::default();
        self.entry = Some(Entry {
            side,
            placement: Some(Placement { pose, base_digest }),
        });
        Ok(())
    }
}

fn plane_axes(side: Axis) -> [usize; 2] {
    match side {
        Axis::PositiveX | Axis::NegativeX => [1, 2],
        Axis::PositiveY | Axis::NegativeY => [0, 2],
        Axis::PositiveZ | Axis::NegativeZ => [0, 1],
    }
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
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(&path, r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Chassis">
 <sketch id="blank" plane="xy"><profile id="outline"><rectangle width="72 mm" height="40 mm"/></profile></sketch>
 <solid id="deck" geometry="cad"><cad><extrude id="stock" sketch="blank" profile="outline" depth="8 mm"/></cad></solid>
 <primary body="deck"/>
</component>"#).unwrap();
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
        task.select_from_viewport(captured, Ok((pick, Pose::default())));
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
        assert!((point[2] - 0.008).abs() < 1e-12);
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

        // A validated preview becomes ineligible in the same frame as an invalid edit.
        let set_diameter = |editor: &mut Editor, metres| {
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
            task.diameter.set_metres(metres);
        };
        set_diameter(&mut editor, -0.003);
        frame(
            &ctx,
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(super::super::cad_modifier_preview(&editor).is_none());
        assert_eq!(editor.document().unwrap().digest(), revision);

        set_diameter(&mut editor, 0.008);
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        while super::super::cad_modifier_preview(&editor).is_none() {
            assert!(
                std::time::Instant::now() < deadline,
                "corrected Hole did not rebuild"
            );
            frame(&ctx, &mut editor, vec![]);
            std::thread::sleep(Duration::from_millis(5));
        }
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
        assert!((center[0] - 0.012).abs() < 1e-12 && (center[1] + 0.005).abs() < 1e-12);
        assert_eq!(diameter.metres(), 0.008);
        assert!(matches!(depth, CadHoleDepth::Through));
        assert!(editor.session.as_ref().unwrap().has_undo());
    }
}
