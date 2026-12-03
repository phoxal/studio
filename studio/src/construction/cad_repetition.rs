//! Build and review exact copies of an existing hole or Boolean sketch feature.

use std::{collections::BTreeMap, path::Path};

use phoxal::model::identity::{ObjectId, SourceDigest};

use super::cad_edit::{LengthDisplayUnit, LengthInput};
use super::{Editor, Fields, cad_edit, cad_task, cad_timeline, egui, theme, widgets};
use crate::{
    source::{
        CadAngle, CadAxis, CadGeometry, CadLength, CadPatternDirection, CadPlane, CadRepetition,
        Edit,
    },
    ui::quantity,
};

const INITIAL_SPACING: f64 = 0.02;
const INITIAL_OFFSET: f64 = 0.;
const INITIAL_ANGLE: f64 = 360.;
const INITIAL_COUNT: f64 = CadRepetition::MIN_COUNT as f64;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Mirror,
    Linear,
    Circular,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Mirror => "Mirror",
            Self::Linear | Self::Circular => "Pattern",
        }
    }

    fn preview_label(self) -> &'static str {
        match self {
            Self::Mirror => "Preview Mirror",
            Self::Linear | Self::Circular => "Preview Pattern",
        }
    }

    fn apply_label(self) -> &'static str {
        match self {
            Self::Mirror => "Add Mirror",
            Self::Linear | Self::Circular => "Add Pattern",
        }
    }
}

pub(super) struct Task {
    feature: ObjectId,
    sources: Vec<(ObjectId, String)>,
    source: usize,
    initial_source: usize,
    kind: Kind,
    mirror_plane: CadPlane,
    mirror_offset: LengthInput,
    linear_axis: CadAxis,
    circular_axis: CadAxis,
    count: f64,
    spacing: LengthInput,
    second: Option<DirectionDraft>,
    center: [f64; 3],
    angle: f64,
    fields: Fields,
    parameters: BTreeMap<String, f64>,
    pub(super) preview: cad_edit::Preview,
    feedback: Option<cad_edit::PreviewError>,
    reveal_feedback: bool,
}

struct DirectionDraft {
    axis: CadAxis,
    count: f64,
    spacing: LengthInput,
    fields: Fields,
}

impl DirectionDraft {
    fn new(first: CadAxis, unit: LengthDisplayUnit) -> Self {
        Self {
            axis: if first == CadAxis::Y {
                CadAxis::X
            } else {
                CadAxis::Y
            },
            count: INITIAL_COUNT,
            spacing: LengthInput::new(INITIAL_SPACING, unit),
            fields: Fields::default(),
        }
    }

    fn show(
        &mut self,
        ui: &mut egui::Ui,
        first: CadAxis,
        parameters: &BTreeMap<String, f64>,
    ) -> (Option<CadPatternDirection>, bool) {
        let before = (self.axis, self.count);
        self.fields.valid = true;
        let (spacing, edited) = ui.columns(3, |ui| {
            axis_choice(&mut ui[0], "Second axis", &mut self.axis, first);
            self.count = show_count(
                &mut self.fields,
                &mut ui[1],
                "cad-pattern-second-count",
                "Second count",
                self.count,
            );
            let edited =
                self.spacing
                    .edit(&mut ui[2], "Second spacing", widgets::text_field::labeled);
            let spacing = self.spacing.signed(&mut ui[2], parameters, 1e-6);
            (spacing, edited)
        });
        (
            spacing
                .filter(|_| self.fields.all_valid())
                .map(|spacing| CadPatternDirection {
                    axis: self.axis,
                    count: self.count as u8,
                    spacing,
                }),
            before != (self.axis, self.count) || edited,
        )
    }
}

impl Task {
    pub(super) fn new(
        cad: &CadGeometry,
        parameters: BTreeMap<String, f64>,
        mirror: bool,
        unit: LengthDisplayUnit,
    ) -> Self {
        Self {
            feature: cad_edit::next_feature(cad, if mirror { "mirror" } else { "pattern" }),
            sources: cad
                .active_features()
                .filter(|feature| feature.operation.can_repeat())
                .map(|feature| {
                    let kind = cad_timeline::feature_kind(&feature.operation);
                    (feature.id.clone(), format!("{kind} · {}", feature.id))
                })
                .collect(),
            source: 0,
            initial_source: 0,
            kind: if mirror { Kind::Mirror } else { Kind::Linear },
            mirror_plane: CadPlane::Yz,
            mirror_offset: LengthInput::new(INITIAL_OFFSET, unit),
            linear_axis: CadAxis::X,
            circular_axis: CadAxis::Z,
            count: INITIAL_COUNT,
            spacing: LengthInput::new(INITIAL_SPACING, unit),
            second: None,
            center: [0.; 3],
            angle: INITIAL_ANGLE,
            fields: Fields::default(),
            parameters,
            preview: cad_edit::Preview::default(),
            feedback: None,
            reveal_feedback: false,
        }
    }

    pub(super) fn preselect(&mut self, feature: &ObjectId) {
        if let Some(index) = self.sources.iter().position(|(id, _)| id == feature) {
            self.source = index;
            self.initial_source = index;
        }
    }

    pub(super) fn label(&self) -> &'static str {
        self.kind.label()
    }

    pub(super) fn has_changes(&self) -> bool {
        self.source != self.initial_source
            || self.kind == Kind::Circular
            || self.mirror_plane != CadPlane::Yz
            || self.mirror_offset.changed_from(INITIAL_OFFSET)
            || self.linear_axis != CadAxis::X
            || self.circular_axis != CadAxis::Z
            || self.spacing.changed_from(INITIAL_SPACING)
            || self.kind == Kind::Linear && self.second.is_some()
            || self.count != INITIAL_COUNT
            || self.center != [0.; 3]
            || self.angle != INITIAL_ANGLE
            || self.fields.has_changes()
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        editor: &Editor,
        owner: &Path,
        solid: &ObjectId,
        source_current: bool,
    ) -> bool {
        let (editable, ready, placement) = cad_task::body(ui, |ui| {
            if self.preview.ready() {
                ui.horizontal(|ui| {
                    ui.colored_label(theme::SUCCESS.color(), "Exact preview");
                    let label = if self.kind == Kind::Mirror {
                        "Edit Mirror"
                    } else {
                        "Edit Pattern"
                    };
                    if widgets::button::action(ui, label, widgets::Action::Ordinary, source_current)
                        .clicked()
                    {
                        self.preview = cad_edit::Preview::Editing;
                    }
                });
            }
            let building = self.preview.building();
            self.preview.progress(ui);
            if !source_current {
                ui.colored_label(
                    theme::WARNING.color(),
                    format!("Source changed. Reopen {} to continue.", self.label()),
                );
            }
            let editable = source_current && !building;
            let ready = self.preview.ready();
            let placement = if ready {
                self.show_summary(ui);
                None
            } else {
                let kind = self.kind;
                let (length, second) = ui
                    .add_enabled_ui(editable, |ui| {
                        if self.kind == Kind::Linear {
                            self.show_direction_toggle(ui);
                        }
                        let length = self.show_dimensions(ui);
                        (length, self.show_second_direction(ui))
                    })
                    .inner;
                let grid = self.kind == Kind::Linear && self.second.is_some();
                if grid && std::mem::take(&mut self.reveal_feedback) {
                    ui.scroll_to_cursor(Some(egui::Align::Min));
                }
                self.show_feedback(ui);
                ui.add_enabled_ui(editable, |ui| self.show_placement(ui));
                if let Some(cad_edit::PreviewError::Build(diagnostic)) = &self.feedback {
                    widgets::diagnostics::disclosure(ui, "Details", diagnostic);
                }
                (self.kind == kind)
                    .then(|| self.placement(length, second))
                    .flatten()
            };
            (editable, ready, placement)
        });
        let actions = cad_task::actions(
            ui,
            if ready {
                self.kind.apply_label()
            } else {
                self.kind.preview_label()
            },
            editable && (ready || placement.is_some()),
        );

        if actions.accept && ready {
            self.preview.apply();
        } else if actions.accept
            && let Some(placement) = placement
            && let Some((source, _)) = self.sources.get(self.source)
        {
            self.feedback = None;
            let edit = Edit::AddCadRepetition {
                solid: solid.clone(),
                feature: self.feature.clone(),
                source: source.clone(),
                placement,
            };
            match cad_edit::prepare_solid(editor, owner, solid, None, vec![edit]) {
                Ok(job) => self.preview = cad_edit::Preview::Building(job),
                Err(message) => {
                    self.feedback = Some(cad_edit::PreviewError::Action(message));
                    self.reveal_feedback = true;
                }
            }
        }
        actions.cancel
    }

    fn show_feedback(&self, ui: &mut egui::Ui) {
        match &self.feedback {
            Some(cad_edit::PreviewError::Action(message)) => {
                ui.colored_label(theme::ERROR.color(), message);
            }
            Some(cad_edit::PreviewError::Build(diagnostic)) => {
                let feature = format!("CAD feature '{}':", self.feature);
                let message = diagnostic.split_once(&feature).map_or_else(
                    || "Could not build the exact preview.".to_owned(),
                    |(_, reason)| {
                        if self.kind == Kind::Mirror {
                            return "The copy does not fit. Try a different plane or offset."
                                .into();
                        }
                        let position = reason
                            .trim()
                            .strip_prefix("Position ")
                            .and_then(|reason| reason.split_once(':')?.0.parse::<u8>().ok());
                        if let Some(index) = position
                            && self.kind == Kind::Linear
                            && self.second.is_some()
                        {
                            let position = usize::from(index.saturating_sub(1));
                            let count = self.count as usize;
                            return format!(
                                "Row {}, position {} does not fit.",
                                position / count + 1,
                                position % count + 1
                            );
                        }
                        let subject = match position {
                            Some(index) => format!("Position {index}"),
                            None => "A copy".to_owned(),
                        };
                        let recovery = if self.kind == Kind::Linear {
                            "Adjust spacing or count."
                        } else {
                            "Adjust the angle, count or rotation center."
                        };
                        format!("{subject} does not fit. {recovery}")
                    },
                );
                ui.colored_label(theme::ERROR.color(), message);
            }
            None => {}
        }
    }

    fn show_summary(&self, ui: &mut egui::Ui) {
        let Some((_, label)) = self.sources.get(self.source) else {
            return;
        };
        ui.add_space(6.);
        ui.strong(label);
        let detail = match self.kind {
            Kind::Mirror => {
                let offset = self.mirror_offset.summary(ui, &self.parameters);
                format!(
                    "1 copy · {} plane · {offset} offset",
                    plane_label(self.mirror_plane)
                )
            }
            Kind::Linear => {
                let axis = axis_label(self.linear_axis);
                let spacing = self.spacing.summary(ui, &self.parameters);
                if let Some(second) = &self.second {
                    let total = self.count * second.count;
                    ui.label(format!(
                        "{} × {} · {total} positions",
                        self.count, second.count
                    ));
                    ui.label(format!("{axis} · {spacing} spacing"));
                    ui.label(format!(
                        "{} · {} spacing",
                        axis_label(second.axis),
                        second.spacing.summary(ui, &self.parameters),
                    ));
                    return;
                }
                format!(
                    "Linear · {} total along {axis} · {spacing} spacing",
                    self.count
                )
            }
            Kind::Circular => {
                let axis = axis_label(self.circular_axis);
                let angle = quantity::compact(self.angle, 3)
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .to_owned();
                format!(
                    "Circular · {} total around {axis} · {angle}° sweep",
                    self.count
                )
            }
        };
        ui.label(detail);
    }

    fn show_placement(&mut self, ui: &mut egui::Ui) {
        let Some((_, label)) = self.sources.get(self.source) else {
            return;
        };
        let previous = (self.source, self.kind);
        if self.sources.len() == 1 {
            ui.horizontal_wrapped(|ui| {
                ui.weak("Source feature");
                ui.strong(label);
            });
        } else {
            widgets::form::choice(ui, "cad-repeat-source", "Source feature", label, |ui| {
                for (index, (_, label)) in self.sources.iter().enumerate() {
                    widgets::form::menu_choice(ui, &mut self.source, index, label);
                }
            });
        }
        if self.kind != Kind::Mirror {
            ui.horizontal_wrapped(|ui| {
                let label = ui.label("Pattern type");
                widgets::form::radio_options(
                    ui,
                    label.id,
                    &mut self.kind,
                    &[(Kind::Linear, "Linear"), (Kind::Circular, "Circular")],
                );
            });
        }
        if previous != (self.source, self.kind) {
            self.fields = Fields::default();
            self.feedback = None;
        }
        let before = (
            self.mirror_plane,
            self.linear_axis,
            self.circular_axis,
            self.center,
        );
        if self.kind == Kind::Mirror {
            widgets::form::choice(
                ui,
                "cad-mirror-plane",
                "Mirror plane",
                plane_label(self.mirror_plane),
                |ui| {
                    for plane in [CadPlane::Xy, CadPlane::Xz, CadPlane::Yz] {
                        widgets::form::menu_choice(
                            ui,
                            &mut self.mirror_plane,
                            plane,
                            plane_label(plane),
                        );
                    }
                },
            );
        } else if self.kind == Kind::Linear {
            if self.second.is_none() {
                show_axes(ui, "Direction", &mut self.linear_axis);
            }
        } else {
            show_axes(ui, "Rotation axis", &mut self.circular_axis);
        }
        if self.kind == Kind::Circular {
            egui::CollapsingHeader::new("Rotation Center").show(ui, |ui| {
                let (_, factor) = quantity::preferred(ui.ctx(), "m", 1.);
                ui.columns(3, |columns| {
                    for (axis, ui) in columns.iter_mut().enumerate() {
                        let label = ["Center X", "Center Y", "Center Z"][axis];
                        self.center[axis] = self.fields.number_with_spec(
                            ui,
                            label,
                            label,
                            self.center[axis],
                            ("m", 1.),
                            |spec| {
                                spec.hard_range = Some(-1e3 / factor..=1e3 / factor);
                                spec.precision = 6;
                                spec.trim_trailing_zeros = true;
                                spec.step = 0.0001 / factor;
                            },
                        );
                    }
                });
            });
        }
        if before
            != (
                self.mirror_plane,
                self.linear_axis,
                self.circular_axis,
                self.center,
            )
        {
            self.feedback = None;
        }
    }

    fn show_direction_toggle(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let mut enabled = self.second.is_some();
            if ui.checkbox(&mut enabled, "Second direction").changed() {
                self.second =
                    enabled.then(|| DirectionDraft::new(self.linear_axis, self.spacing.unit()));
                self.feedback = None;
            }
            if let Some(second) = &self.second {
                let total = self.count * second.count;
                ui.weak(format!("{total} positions"))
                    .on_hover_text("Includes the original feature.");
            }
        });
    }

    fn show_second_direction(&mut self, ui: &mut egui::Ui) -> Option<CadPatternDirection> {
        if self.kind != Kind::Linear {
            return None;
        }
        let second = self.second.as_mut()?;
        let (direction, changed) = second.show(ui, self.linear_axis, &self.parameters);
        if changed {
            self.feedback = None;
        }
        let total = self.count * second.count;
        let maximum = CadRepetition::MAX_COUNT;
        if total > f64::from(maximum) {
            ui.colored_label(
                theme::ERROR.color(),
                format!("{total} positions. Use up to {maximum} including the original."),
            );
            None
        } else {
            direction
        }
    }

    fn show_dimensions(&mut self, ui: &mut egui::Ui) -> Option<CadLength> {
        self.fields.valid = true;
        if self.kind == Kind::Mirror {
            if self
                .mirror_offset
                .edit(ui, "Plane offset", widgets::text_field::inline)
            {
                self.feedback = None;
            }
            return self.mirror_offset.signed(ui, &self.parameters, 0.);
        }
        let before = (self.count, self.angle, self.linear_axis);
        let mut length = None;
        let second = self.second.as_ref().filter(|_| self.kind == Kind::Linear);
        let with_axis = usize::from(second.is_some());
        ui.columns(2 + with_axis, |ui| {
            let label = if let Some(second) = second {
                axis_choice(&mut ui[0], "First axis", &mut self.linear_axis, second.axis);
                "First count"
            } else {
                "Total count"
            };
            self.count = show_count(
                &mut self.fields,
                &mut ui[with_axis],
                "cad-pattern-count",
                label,
                self.count,
            );
            let dimension = &mut ui[1 + with_axis];
            if self.kind == Kind::Linear {
                let label = if second.is_some() {
                    "First spacing"
                } else {
                    "Spacing"
                };
                if self
                    .spacing
                    .edit(dimension, label, widgets::text_field::labeled)
                {
                    self.feedback = None;
                }
                length = self.spacing.signed(dimension, &self.parameters, 1e-6);
            } else {
                self.angle = self.fields.number_with_spec(
                    dimension,
                    "cad-pattern-angle",
                    "Sweep angle",
                    self.angle,
                    ("deg", 1.),
                    |spec| {
                        spec.hard_range = Some(-360.0..=360.);
                        spec.trim_trailing_zeros = true;
                    },
                );
                if CadAngle::literal_signed_degrees(self.angle).is_none() && self.fields.valid {
                    dimension
                        .colored_label(theme::ERROR.color(), "Use a nonzero angle up to 360°.");
                }
            }
        });
        if before != (self.count, self.angle, self.linear_axis) {
            self.feedback = None;
        }
        length
    }

    fn placement(
        &self,
        length: Option<CadLength>,
        second: Option<CadPatternDirection>,
    ) -> Option<CadRepetition> {
        if !self.fields.all_valid() || !self.fields.valid {
            return None;
        }
        let count = self.count as u8;
        Some(match self.kind {
            Kind::Mirror => CadRepetition::Mirror {
                plane: self.mirror_plane,
                offset: length?,
            },
            Kind::Linear => {
                if self.second.is_some() && second.is_none() {
                    return None;
                }
                CadRepetition::Linear {
                    axis: self.linear_axis,
                    count,
                    spacing: length?,
                    second,
                }
            }
            Kind::Circular => CadRepetition::Circular {
                axis: self.circular_axis,
                count,
                center: self.center,
                angle: CadAngle::literal_signed_degrees(self.angle)?,
            },
        })
    }

    pub(super) fn poll(
        &mut self,
        editor: &mut Editor,
        owner: &Path,
        revision: SourceDigest,
    ) -> bool {
        match self.preview.poll(editor, owner, revision) {
            Ok(applied) => applied,
            Err(error) => {
                self.feedback = Some(error);
                self.reveal_feedback = true;
                false
            }
        }
    }
}

fn axis_choice(ui: &mut egui::Ui, label: &str, axis: &mut CadAxis, exclude: CadAxis) {
    widgets::form::stacked_choice(ui, label, label, axis_label(*axis), |ui| {
        for candidate in [CadAxis::X, CadAxis::Y, CadAxis::Z] {
            if candidate != exclude {
                widgets::form::menu_choice(ui, axis, candidate, axis_label(candidate));
            }
        }
    });
}

fn show_axes(ui: &mut egui::Ui, label: &str, axis: &mut CadAxis) {
    ui.horizontal_wrapped(|ui| {
        let label = ui.label(label);
        let options = [(CadAxis::X, "X"), (CadAxis::Y, "Y"), (CadAxis::Z, "Z")];
        widgets::form::radio_options(ui, label.id, axis, &options);
    });
}

fn show_count(fields: &mut Fields, ui: &mut egui::Ui, key: &str, label: &str, count: f64) -> f64 {
    fields.number_with_spec(ui, key, label, count, ("", 1.), |spec| {
        spec.integer = true;
        spec.precision = 0;
        spec.step = 1.;
        spec.hard_range =
            Some(f64::from(CadRepetition::MIN_COUNT)..=f64::from(CadRepetition::MAX_COUNT));
    })
}

fn plane_label(plane: CadPlane) -> &'static str {
    match plane {
        CadPlane::Xy => "XY",
        CadPlane::Xz => "XZ",
        CadPlane::Yz => "YZ",
    }
}

fn axis_label(axis: CadAxis) -> &'static str {
    match axis {
        CadAxis::X => "X",
        CadAxis::Y => "Y",
        CadAxis::Z => "Z",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        source::{CadOperation, Definition, Geometry},
        ui_qualification::{click, context, frame},
    };
    use std::time::Duration;

    #[test]
    #[ignore = "requires the Open Cascade worker"]
    fn pattern_from_timeline_preserves_its_source_until_confirmation() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(
            &path,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Rover deck">
  <solid id="deck" geometry="cad"><cad>
    <box id="stock" size="0.18 0.1 0.006"/>
    <hole id="pilot" center="0 0.02" diameter="4 mm" side="+Z" depth="through"/>
    <hole id="mount" center="-0.06 -0.02" diameter="5 mm" side="+Z" depth="through"/>
  </cad></solid>
  <primary body="deck"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        let revision = editor.document().unwrap().digest();
        let ctx = context();

        click(&ctx, &mut editor, "Base box · stock");
        assert!(!super::super::selected_cad_command_available(
            &editor,
            super::super::CadCommand::Pattern,
        ));
        for finish in ["Cancel", "Add Pattern"] {
            click(&ctx, &mut editor, "Hole · mount");
            assert!(!editor.has_unapplied_editor_draft());
            click(&ctx, &mut editor, "Pattern");
            let form = editor.construction.solid.as_ref().unwrap();
            let Some(super::super::CadPanel::Repetition(task)) = &form.cad_panel else {
                panic!("expected Pattern");
            };
            assert_eq!(task.sources[task.source].0.as_str(), "mount");
            assert!(!editor.has_unapplied_editor_draft());
            click(&ctx, &mut editor, "Preview Pattern");
            let deadline = std::time::Instant::now() + Duration::from_secs(8);
            while super::super::cad_modifier_preview(&editor).is_none() {
                let labels = frame(&ctx, &mut editor, vec![]);
                assert!(
                    std::time::Instant::now() < deadline,
                    "Pattern preview failed: {:?}",
                    labels.keys().collect::<Vec<_>>(),
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(editor.document().unwrap().digest(), revision);
            assert!(!editor.session.as_ref().unwrap().has_undo());
            click(&ctx, &mut editor, finish);
            frame(&ctx, &mut editor, vec![]);
            assert!(super::super::cad_modifier_preview(&editor).is_none());
        }

        let document = editor.document().unwrap();
        let Definition::Assembly(component) = document.definition() else {
            panic!("expected Component")
        };
        let Geometry::Cad(cad) = &component.solids[0].geometry else {
            panic!("expected CAD")
        };
        assert_eq!(cad.features.len(), 3);
        let CadOperation::Repeat {
            source,
            placement:
                CadRepetition::Linear {
                    axis,
                    count,
                    spacing,
                    second: None,
                },
        } = &cad.features[2].operation
        else {
            panic!("expected linear pattern");
        };
        assert_eq!(source.as_str(), "mount");
        assert_eq!((*axis, *count, spacing.metres()), (CadAxis::X, 2, 0.02));
        assert!(editor.session.as_ref().unwrap().has_undo());
    }
}
