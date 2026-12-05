//! Hollow an existing CAD Solid through selected base faces.

use std::{collections::BTreeMap, path::Path};

use bevy::math::DVec3;
use phoxal::model::identity::{ObjectId, SourceDigest};

use super::cad_edit::{LengthDisplayUnit, LengthInput};
use super::{Editor, PendingStockPick, axes, cad_canvas, cad_edit, egui, theme, widgets};
use crate::{
    assets::{
        StockPick,
        step::{StockFaceMiss, StockFaceReport},
    },
    model::Axis,
    source::{CadGeometry, CadLength, Edit, Pose},
    ui::icons::Icon,
};

const INITIAL_THICKNESS: f64 = 0.002;

pub(super) struct Task {
    feature: ObjectId,
    openings: [Option<Opening>; 6],
    thickness: LengthInput,
    parameters: BTreeMap<String, f64>,
    picking: Option<PendingStockPick<StockFaceReport>>,
    pub(super) preview: cad_edit::Preview,
    latest: cad_canvas::Latest<ShellInput>,
    drag: cad_canvas::Drag,
    feedback: Option<cad_edit::PreviewError>,
}

#[derive(PartialEq)]
struct ShellInput {
    openings: Vec<Axis>,
    thickness: CadLength,
    base_digest: Option<[u8; 32]>,
}

enum Opening {
    BySide,
    Picked {
        point: [f64; 3],
        normal: [f64; 3],
        boundary: Vec<Vec<[f64; 3]>>,
        base_digest: Option<[u8; 32]>,
    },
}

impl Task {
    pub(super) fn new(
        cad: &CadGeometry,
        parameters: BTreeMap<String, f64>,
        unit: LengthDisplayUnit,
    ) -> Self {
        Self {
            feature: cad_edit::next_feature(cad, "shell"),
            openings: Default::default(),
            thickness: LengthInput::new(INITIAL_THICKNESS, unit),
            parameters,
            picking: None,
            preview: cad_edit::Preview::default(),
            latest: cad_canvas::Latest::default(),
            drag: cad_canvas::Drag::default(),
            feedback: None,
        }
    }

    pub(super) fn has_changes(&self) -> bool {
        self.openings.iter().any(Option::is_some) || self.thickness.changed_from(INITIAL_THICKNESS)
    }

    pub(super) fn can_pick(&self) -> bool {
        self.picking.is_none()
    }

    pub(super) fn select_from_viewport(
        &mut self,
        revision: SourceDigest,
        result: Result<(StockPick<StockFaceReport>, Pose), String>,
    ) {
        match result {
            Ok((pick, pose)) => {
                self.picking = Some(PendingStockPick {
                    revision,
                    pick,
                    pose,
                });
                self.feedback = None;
            }
            Err(error) => self.feedback = Some(cad_edit::PreviewError::Action(error)),
        }
    }

    pub(super) fn markers(&self) -> impl Iterator<Item = ([f64; 3], [f64; 3])> + '_ {
        self.openings.iter().filter_map(|opening| match opening {
            Some(Opening::Picked {
                point,
                normal,
                boundary,
                ..
            }) if boundary.is_empty() && !self.preview.ready() => Some((*point, *normal)),
            _ => None,
        })
    }

    pub(super) fn segments(&self) -> impl Iterator<Item = [[f64; 3]; 2]> + '_ {
        self.openings
            .iter()
            .filter_map(|opening| match opening {
                Some(Opening::Picked { boundary, .. }) if !self.preview.ready() => Some(boundary),
                _ => None,
            })
            .flatten()
            .flat_map(|edge| edge.windows(2).map(|points| [points[0], points[1]]))
    }

    pub(super) fn show_canvas(
        &mut self,
        ui: &mut egui::Ui,
        editor: &Editor,
        owner: &Path,
        solid: &ObjectId,
        source_current: bool,
    ) -> (egui::Rect, bool, bool) {
        let picking = self.picking.is_some();
        let editable = source_current && !picking;
        let frame = self.openings.iter().find_map(|opening| match opening {
            Some(Opening::Picked { point, normal, .. }) => {
                Some((DVec3::from_array(*point), -DVec3::from_array(*normal)))
            }
            _ => None,
        });
        let (anchor, value, handling) = frame.map_or((None, None, false), |frame| {
            let thickness = self
                .thickness
                .parse(&self.parameters)
                .ok()
                .map_or(INITIAL_THICKNESS, |n| n.metres());
            cad_canvas::length_handle(
                ui,
                editor,
                frame,
                &mut self.drag,
                cad_canvas::Control {
                    id: egui::Id::new("viewport-shell-size"),
                    label: "Drag wall thickness",
                    value: thickness.max(1e-6),
                    range: 1e-6..=1e3,
                    enabled: editable && ui.is_enabled() && !egui::Popup::is_any_open(ui.ctx()),
                },
            )
        });
        if let Some(value) = value {
            self.thickness.set_metres(value);
            self.feedback = None;
        }
        let mut cancel = false;
        let rect = cad_canvas::anchored(
            ui,
            editor,
            "viewport-shell",
            anchor,
            egui::vec2(260., 300.),
            |ui| {
                ui.strong("Shell");
                let count = self.openings.iter().flatten().count();
                if count == 0 || picking {
                    cad_canvas::picking(
                        ui,
                        picking,
                        "Selecting face…",
                        "Click a face to add or remove an opening.",
                    );
                }
                let thickness = ui
                    .add_enabled_ui(editable, |ui| {
                        if self
                            .thickness
                            .edit(ui, "Wall thickness", widgets::text_field::inline)
                        {
                            self.feedback = None;
                        }
                        self.thickness.positive(ui, &self.parameters)
                    })
                    .inner;
                ui.add_enabled_ui(editable, |ui| {
                    cad_canvas::options(ui, |ui| {
                        if count > 0 {
                            egui::CollapsingHeader::new(format!("Openings ({count})"))
                                .show(ui, |ui| self.opening_list(ui));
                        }
                        egui::CollapsingHeader::new("Select by Side").show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                for (index, axis) in axes().into_iter().enumerate() {
                                    let mut selected = self.openings[index].is_some();
                                    if ui
                                        .checkbox(&mut selected, cad_edit::side_name(axis))
                                        .changed()
                                    {
                                        self.openings[index] = selected.then_some(Opening::BySide);
                                        self.feedback = None;
                                    }
                                }
                            });
                        });
                    })
                });
                let openings: Vec<_> = axes()
                    .into_iter()
                    .zip(&self.openings)
                    .filter_map(|(side, value)| value.is_some().then_some(side))
                    .collect();
                let input =
                    thickness
                        .filter(|_| editable && !openings.is_empty())
                        .map(|thickness| ShellInput {
                            openings,
                            thickness,
                            base_digest: self.base_digest(),
                        });
                self.latest
                    .refresh(ui, &mut self.preview, &mut self.feedback, input, |input| {
                        cad_edit::prepare_solid(
                            editor,
                            owner,
                            solid,
                            input.base_digest,
                            vec![Edit::AddCadShell {
                                solid: solid.clone(),
                                feature: self.feature.clone(),
                                openings: input.openings.clone(),
                                thickness: input.thickness.clone(),
                            }],
                        )
                    });
                self.latest.status(ui, &self.preview);
                if !source_current {
                    ui.colored_label(
                        theme::WARNING.color(),
                        "Source changed. Reopen Shell to continue.",
                    );
                }
                cad_canvas::feedback(
                    ui,
                    &self.feedback,
                    "Reduce the wall thickness or change the openings.",
                );
                let (apply, discard) =
                    cad_canvas::actions(ui, "Add Shell", editable && self.preview.ready());
                if apply && !discard {
                    self.preview.apply();
                }
                cancel = discard;
            },
        );
        (rect, cancel, handling)
    }

    fn opening_list(&mut self, ui: &mut egui::Ui) {
        if self.openings.iter().all(Option::is_none) {
            ui.weak("No openings selected");
            return;
        }
        for (index, side) in axes().into_iter().enumerate() {
            if self.openings[index].is_none() {
                continue;
            }
            ui.push_id(index, |ui| {
                ui.horizontal(|ui| {
                    ui.label(cad_edit::side_name(side));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let label = format!("Remove {} opening", side.name());
                        if widgets::button::toolbar_icon(
                            ui,
                            Icon::Close,
                            &label,
                            &label,
                            None,
                            true,
                        )
                        .clicked()
                        {
                            self.openings[index] = None;
                            self.preview = cad_edit::Preview::Editing;
                            self.feedback = None;
                        }
                    });
                });
            });
        }
    }

    fn base_digest(&self) -> Option<[u8; 32]> {
        self.openings.iter().find_map(|opening| match opening {
            Some(Opening::Picked { base_digest, .. }) => *base_digest,
            _ => None,
        })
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
        if editor.authoring_digest().as_ref() != Ok(&revision)
            || self
                .base_digest()
                .is_some_and(|base| Some(base) != base_digest)
        {
            return Err("Geometry changed. Reopen Shell and choose the faces again.".into());
        }
        let report = result?;
        let hit = report.hit.ok_or(match report.reason {
            Some(StockFaceMiss::AmbiguousStockFace) => {
                "This base face is split. Choose another opening."
            }
            Some(StockFaceMiss::UntrackedFace) => {
                "Choose an exterior planar face from the CAD base."
            }
            _ => "Click inside a visible planar face.",
        })?;
        let side = Axis::parse(&hit.side).ok_or("The selected face has no valid side.")?;
        let index = axes()
            .iter()
            .position(|axis| *axis == side)
            .expect("all six sides");
        self.openings[index] = if self.openings[index].is_some() {
            None
        } else {
            Some(Opening::Picked {
                point: crate::mechanics::point(pose, hit.point_m),
                normal: (bevy::math::DQuat::from_array(pose.rotation)
                    * bevy::math::DVec3::from_array(side.vector()))
                .to_array(),
                boundary: hit
                    .boundary_m
                    .into_iter()
                    .map(|edge| {
                        edge.into_iter()
                            .map(|point| crate::mechanics::point(pose, point))
                            .collect()
                    })
                    .collect(),
                base_digest,
            })
        };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::CadOperation;

    #[test]
    #[ignore = "requires the Open Cascade worker"]
    fn shell_preview_checks_the_recipe_before_the_opening_becomes_one_undo_action() {
        use crate::ui_qualification::{click, context, frame};
        use std::{
            thread,
            time::{Duration, Instant},
        };

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(&path, r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Tray">
 <sketch id="footprint" plane="xy"><profile id="outline"><rectangle width="72 mm" height="40 mm"/></profile></sketch>
 <solid id="tray" geometry="cad"><cad><extrude id="stock" sketch="footprint" profile="outline" depth="24 mm"/></cad></solid>
 <primary body="tray"/>
</component>"#).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        editor.select(ObjectId::new("tray").unwrap());
        let original = editor.document().unwrap().digest();
        let ctx = context();
        click(&ctx, &mut editor, "Shell");
        assert!(!editor.has_unapplied_editor_draft());
        click(&ctx, &mut editor, "Select by Side");
        click(&ctx, &mut editor, "Top (+Z)");
        let deadline = Instant::now() + Duration::from_secs(8);
        while crate::construction::cad_modifier_preview(&editor).is_none() {
            assert!(
                Instant::now() < deadline,
                "CAD preview did not open: {:?}",
                editor.error
            );
            frame(&ctx, &mut editor, vec![]);
            thread::sleep(Duration::from_millis(5));
        }
        let preview = crate::construction::cad_modifier_preview(&editor).unwrap();
        assert_eq!(preview.replace.unwrap().as_str(), "tray");
        assert_eq!(editor.document().unwrap().digest(), original);
        assert!(!editor.session.as_ref().unwrap().has_undo());
        click(&ctx, &mut editor, "Add Shell");
        frame(&ctx, &mut editor, vec![]);
        assert!(crate::construction::cad_modifier_preview(&editor).is_none());
        let document = editor.document().unwrap();
        let crate::source::Definition::Assembly(component) = document.definition() else {
            panic!("expected Component");
        };
        let crate::source::Geometry::Cad(cad) = &component.solids[0].geometry else {
            panic!("expected CAD");
        };
        let CadOperation::Shell {
            openings,
            thickness,
            ..
        } = &cad.features[0].operation
        else {
            panic!("expected Shell");
        };
        assert_eq!(openings, &[Axis::PositiveZ]);
        assert_eq!(thickness.metres(), 0.002);
        assert!(editor.session.as_ref().unwrap().has_undo());
    }
}
