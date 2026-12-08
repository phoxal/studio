//! Hollow an existing CAD Solid through selected base faces.

use std::{collections::BTreeMap, path::Path, time::Duration};

use phoxal::model::identity::{ObjectId, SourceDigest};

use super::cad_edit::{LengthDisplayUnit, LengthInput};
use super::{
    Editor, PendingStockPick, StockResult, axes, cad_edit, cad_task, egui, theme, widgets,
};
use crate::{
    assets::{
        StockPick,
        step::{StockFaceMiss, StockFaceReport},
    },
    model::Axis,
    source::{CadGeometry, Pose},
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
    feedback: Option<cad_edit::PreviewError>,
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
        explicit: bool,
    ) {
        match result {
            Ok(hit) => {
                self.picking = Some(PendingStockPick::new(revision, hit, explicit));
                self.feedback = None;
            }
            Err(error) if explicit => self.feedback = Some(cad_edit::PreviewError::Action(error)),
            Err(_) => {}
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
            let opening_count = self.openings.iter().flatten().count();
            let selection = match opening_count {
                0 => "Select planar faces".into(),
                1 => "1 face".into(),
                count => format!("{count} faces"),
            };
            let selection = cad_task::selection_with_clear(
                ui,
                "Openings",
                &selection,
                source_current && !working,
                self.can_pick(),
                (opening_count > 0).then_some("Clear opening faces"),
            );
            if matches!(selection, cad_task::SelectionAction::Clear) {
                self.openings = Default::default();
            }
            if !matches!(selection, cad_task::SelectionAction::Wait) {
                self.preview.reset();
                self.feedback = None;
            }
            if opening_count == 0 && !working && self.feedback.is_none() {
                ui.label("Click a flat face on this Solid to add or remove an opening.");
            }

            let editable = source_current && !working;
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
            if self.picking.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Selecting face…");
                });
                ui.ctx().request_repaint_after(Duration::from_millis(50));
            }
            if !source_current {
                ui.colored_label(
                    theme::WARNING.color(),
                    "Source changed. Reopen Shell to continue.",
                );
            }
            ui.add_space(4.);
            ui.add_enabled_ui(editable, |ui| self.opening_list(ui));
            ui.add_enabled_ui(editable, |ui| {
                egui::CollapsingHeader::new("Select by Side")
                    .id_salt("cad-shell-sides")
                    .show(ui, |ui| {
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
            });
            let openings: Vec<_> = axes()
                .into_iter()
                .zip(&self.openings)
                .filter_map(|(side, opening)| opening.is_some().then_some(side))
                .collect();
            let candidate = thickness
                .filter(|_| editable && !openings.is_empty())
                .map(|thickness| cad_edit::PreviewInput::Shell(openings, thickness));
            let base_digest = self.base_digest();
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
            match &self.feedback {
                Some(cad_edit::PreviewError::Action(message)) => {
                    ui.colored_label(theme::ERROR.color(), message);
                }
                Some(cad_edit::PreviewError::Build(diagnostic)) => {
                    let message = if diagnostic
                        .message
                        .contains(&format!("CAD feature '{}':", self.feature))
                    {
                        "Reduce the wall thickness or change the openings."
                    } else {
                        "Could not build the CAD preview."
                    };
                    ui.colored_label(theme::ERROR.color(), message);
                }
                None => {}
            }
            if let Some(cad_edit::PreviewError::Build(diagnostic)) = &self.feedback {
                widgets::diagnostics::disclosure(ui, "Details", &diagnostic.message);
            }
        });
        let actions = self.preview.actions(ui, "Add Shell");
        if actions.accept {
            self.preview.apply();
        }
        actions.cancel
    }

    fn opening_list(&mut self, ui: &mut egui::Ui) {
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
        use std::{thread, time::Instant};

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
        click(&ctx, &mut editor, "Modify");
        click(&ctx, &mut editor, "Shell");
        assert!(!editor.has_unapplied_editor_draft());
        click(&ctx, &mut editor, "Select by Side");
        let preview = |editor: &mut Editor| {
            click(&ctx, editor, "Top (+Z)");
            let deadline = Instant::now() + Duration::from_secs(8);
            while crate::construction::cad_modifier_preview(editor).is_none() {
                assert!(
                    Instant::now() < deadline,
                    "CAD preview did not open: {:?}",
                    editor.error
                );
                frame(&ctx, editor, vec![]);
                thread::sleep(Duration::from_millis(5));
            }
        };
        preview(&mut editor);
        click(&ctx, &mut editor, "Clear opening faces");
        let labels = frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("Select planar faces"));
        assert!(labels.contains_key("Add Shell"));
        assert!(crate::construction::cad_modifier_preview(&editor).is_none());
        assert!(!editor.has_unapplied_editor_draft());

        preview(&mut editor);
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
