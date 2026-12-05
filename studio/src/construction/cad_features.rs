//! Edit, suppress, restore, or remove an operation in a Solid's CAD history.

use std::{collections::BTreeMap, path::Path};

use phoxal::model::identity::{ObjectId, SourceDigest};

use super::cad_edit::{LengthDisplayUnit, LengthInput};
use super::{Editor, cad_edge_treatment, cad_edit, cad_timeline, egui, theme, widgets};
use crate::{
    model::Axis,
    source::{
        CadBase, CadEdge, CadFeatureLength, CadGeometry, CadLength, CadOperation,
        CadSweepOperation, Edit,
    },
};

pub(super) struct Task {
    features: Vec<Feature>,
    selected: usize,
    reveal_selected: bool,
    previous_history_height: Option<f32>,
    parameters: BTreeMap<String, f64>,
    unit: LengthDisplayUnit,
    review: cad_edit::Review,
}

struct Feature {
    id: ObjectId,
    operation: String,
    base: bool,
    suppressed: bool,
    linked_profile: Option<(ObjectId, ObjectId)>,
    edit_edges_label: Option<&'static str>,
    repeated_source: Option<ObjectId>,
    lengths: Vec<Dimension>,
    references: Option<BaseReferences>,
}

#[derive(Clone, Copy)]
pub(super) enum HistoryChange {
    ToggleSuppression,
    Remove,
}

impl HistoryChange {
    fn edit(self, solid: &ObjectId, feature: &Feature) -> Edit {
        match self {
            Self::ToggleSuppression => Edit::SetCadFeatureSuppressed {
                solid: solid.clone(),
                feature: feature.id.clone(),
                suppressed: !feature.suppressed,
            },
            Self::Remove => Edit::RemoveCadFeature {
                solid: solid.clone(),
                feature: feature.id.clone(),
            },
        }
    }
}

#[derive(Default)]
struct Dependencies<'a> {
    source: Option<&'a Feature>,
    copies: Vec<&'a Feature>,
}

impl Dependencies<'_> {
    fn blocking_reason(&self) -> Option<&'static str> {
        if self.source.is_some_and(|source| source.suppressed) {
            Some("Restore the source feature first.")
        } else if self.copies.iter().any(|copy| !copy.suppressed) {
            Some("Suppress the active copies first.")
        } else if !self.copies.is_empty() {
            Some("Remove the copies before removing their source.")
        } else {
            None
        }
    }

    fn show(&self, ui: &mut egui::Ui, enabled: bool) -> Option<ObjectId> {
        let link = |ui: &mut egui::Ui, feature: &Feature| {
            let status = if feature.suppressed {
                " · Suppressed"
            } else {
                ""
            };
            ui.add_enabled(
                enabled,
                egui::Link::new(format!("{} · {}{status}", feature.operation, feature.id)),
            )
            .clicked()
            .then(|| feature.id.clone())
        };
        let mut open = None;
        if let Some(source) = self.source {
            ui.horizontal_wrapped(|ui| {
                ui.weak("Source feature");
                open = link(ui, source);
            });
        } else if !self.copies.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.weak("Used by");
                for copy in &self.copies[..self.copies.len().min(2)] {
                    if let Some(id) = link(ui, copy) {
                        open = Some(id);
                    }
                }
                if self.copies.len() > 2 {
                    ui.weak(format!("+{} in the Timeline", self.copies.len() - 2));
                }
            });
        }
        if let Some(reason) = self.blocking_reason() {
            ui.weak(reason);
        }
        open
    }
}

enum BaseReferences {
    Edges { base: ObjectId, edges: Vec<CadEdge> },
    Openings { base: ObjectId, sides: Vec<Axis> },
}

impl BaseReferences {
    fn for_operation(operation: &CadOperation) -> Option<Self> {
        match operation {
            CadOperation::EdgeTreatment { base, edges, .. } => Some(Self::Edges {
                base: base.clone(),
                edges: edges.clone(),
            }),
            CadOperation::Shell { base, openings, .. } => Some(Self::Openings {
                base: base.clone(),
                sides: openings.clone(),
            }),
            _ => None,
        }
    }

    fn show(&self, ui: &mut egui::Ui) {
        ui.add_space(8.);
        match self {
            Self::Edges { base, edges } => {
                ui.strong(if edges.len() == 1 {
                    "Selected Edge"
                } else {
                    "Selected Edges"
                });
                ui.weak(format!("Base · {base}"));
                egui::ScrollArea::vertical()
                    .id_salt("base_edges")
                    .max_height(90.)
                    .show(ui, |ui| {
                        for edge in edges {
                            let planes = cad_edge_treatment::planes_label(edge.planes);
                            ui.label(match edge.at {
                                Some(at) => {
                                    let axis = ["X", "Y", "Z"]
                                        [cad_edge_treatment::remaining_axis(edge.planes)];
                                    let position =
                                        crate::ui::quantity::display_length(ui.ctx(), at);
                                    format!("{planes} · Local {axis} {position}")
                                }
                                None => planes,
                            });
                        }
                    });
            }
            Self::Openings { base, sides } => {
                ui.strong(if sides.len() == 1 {
                    "Opening Face"
                } else {
                    "Opening Faces"
                });
                ui.weak(format!("Base · {base}"));
                for side in sides {
                    ui.label(cad_edit::side_name(*side));
                }
            }
        }
    }
}

pub(super) enum Action {
    Wait,
    Back,
    EditSketch(ObjectId),
    EditSweep(ObjectId),
    EditEdges(ObjectId),
}

struct Dimension {
    field: CadFeatureLength,
    original: LengthInput,
    input: LengthInput,
    evaluated: Result<CadLength, String>,
}

impl Dimension {
    fn new(
        field: CadFeatureLength,
        length: &CadLength,
        unit: LengthDisplayUnit,
        parameters: &BTreeMap<String, f64>,
    ) -> Self {
        let input = LengthInput::from_source(length, unit, parameters);
        Self {
            field,
            original: input.clone(),
            input,
            evaluated: Ok(length.clone()),
        }
    }

    fn changed(&self) -> bool {
        self.input != self.original
    }

    fn show(&mut self, ui: &mut egui::Ui, parameters: &BTreeMap<String, f64>) -> bool {
        let changed = self
            .input
            .edit(ui, self.field.label(), widgets::text_field::labeled);
        if changed {
            self.evaluated = self.input.parse(parameters).and_then(|value| {
                if self.field.valid_metres(value.metres()) {
                    Ok(value)
                } else {
                    let message = if self.field.is_signed() {
                        "Use a magnitude from 1 µm to 1,000 m."
                    } else {
                        "Use a length from 1 µm to 1,000 m."
                    };
                    Err(message.into())
                }
            });
        }
        match &self.evaluated {
            Ok(value) => self.input.show_evaluated(ui, value),
            Err(error) => {
                ui.colored_label(theme::ERROR.color(), error);
            }
        }
        changed
    }
}

impl Task {
    pub(super) fn new(
        cad: &CadGeometry,
        parameters: BTreeMap<String, f64>,
        unit: LengthDisplayUnit,
    ) -> Self {
        let base = Feature {
            id: cad.base.id().clone(),
            operation: match &cad.base {
                CadBase::Box { .. } => "Base box",
                CadBase::Step { .. } => "STEP base",
                CadBase::Sweep { sweep, .. } => match sweep.operation {
                    CadSweepOperation::Extrude { .. } => "Base extrusion",
                    CadSweepOperation::Revolve { .. } => "Base revolution",
                },
            }
            .into(),
            base: true,
            suppressed: false,
            linked_profile: linked_profile(cad, cad.base.id()),
            edit_edges_label: None,
            repeated_source: None,
            lengths: Vec::new(),
            references: None,
        };
        Self {
            features: std::iter::once(base)
                .chain(cad.features.iter().map(|feature| {
                    Feature {
                        id: feature.id.clone(),
                        operation: cad_timeline::feature_kind(&feature.operation),
                        base: false,
                        suppressed: feature.suppressed,
                        linked_profile: linked_profile(cad, feature.id()),
                        edit_edges_label: cad_edge_treatment::edit_label(feature),
                        repeated_source: feature.operation.repeated_source().cloned(),
                        lengths: feature
                            .operation
                            .lengths()
                            .into_iter()
                            .map(|(field, length)| Dimension::new(field, length, unit, &parameters))
                            .collect(),
                        references: BaseReferences::for_operation(&feature.operation),
                    }
                }))
                .collect(),
            selected: 0,
            reveal_selected: false,
            previous_history_height: None,
            parameters,
            unit,
            review: cad_edit::Review::default(),
        }
    }

    pub(super) fn select(&mut self, feature: &ObjectId) {
        if let Some(index) = self.features.iter().position(|row| &row.id == feature) {
            self.selected = index;
            self.reveal_selected = true;
        }
    }

    pub(super) fn failed_feature(&self, solid: &ObjectId) -> Option<&ObjectId> {
        let failed = self.review.error.as_ref()?.feature.as_ref()?;
        (&failed.solid == solid).then_some(&failed.feature)
    }

    pub(super) fn refresh(&mut self, cad: &CadGeometry, parameters: BTreeMap<String, f64>) {
        let mut rebuilt = Self::new(cad, parameters, self.unit);
        rebuilt.selected = self.selected.min(rebuilt.features.len() - 1);
        if let Some(id) = self.selection() {
            rebuilt.select(id);
        }
        rebuilt.reveal_selected = true;
        *self = rebuilt;
    }

    fn dependencies(&self, feature: &Feature) -> Dependencies<'_> {
        Dependencies {
            source: feature
                .repeated_source
                .as_ref()
                .and_then(|id| self.features.iter().find(|candidate| &candidate.id == id)),
            copies: self
                .features
                .iter()
                .filter(|candidate| candidate.repeated_source.as_ref() == Some(&feature.id))
                .collect(),
        }
    }

    pub(super) fn selection(&self) -> Option<&ObjectId> {
        self.features.get(self.selected).map(|row| &row.id)
    }

    pub(super) fn clean(&self) -> bool {
        !self.review.busy()
            && !self
                .features
                .iter()
                .flat_map(|feature| &feature.lengths)
                .any(Dimension::changed)
    }

    pub(super) fn start_history_change(
        &mut self,
        editor: &Editor,
        owner: &Path,
        solid: &ObjectId,
        change: HistoryChange,
    ) {
        if self.clean()
            && let Some(feature) = self
                .features
                .get(self.selected)
                .filter(|feature| !feature.base)
        {
            self.review
                .start(editor, owner, solid, vec![change.edit(solid, feature)]);
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        editor: &Editor,
        owner: &Path,
        solid: &ObjectId,
        source_current: bool,
    ) -> Action {
        ui.heading("CAD Features");
        let failed = self.failed_feature(solid).cloned();
        if self.review.error.is_some() {
            let operation = failed
                .as_ref()
                .and_then(|id| self.features.iter().find(|row| &row.id == id));
            let summary = operation.map_or_else(
                || "Rebuild failed".to_owned(),
                |row| format!("{} failed to rebuild", row.operation),
            );
            ui.colored_label(theme::ERROR.color(), summary);
        }
        let action =
            widgets::dialog::compact_body_with_footer(ui, "cad-feature-inspector", 48., |ui| {
                self.show_details(ui, editor, source_current, failed.as_ref())
            });
        if !matches!(action, Action::Wait) {
            return action;
        }
        let selected = self.features.get(self.selected);
        let (changed, valid) = self.dimension_state();
        let dependencies =
            selected.map_or_else(Dependencies::default, |feature| self.dependencies(feature));
        let compact = ui.available_width() < 350.;
        let available = selected.filter(|_| !self.review.busy());
        let enabled = source_current && valid;
        let secondary = available
            .filter(|feature| !changed && !feature.base)
            .map(|feature| widgets::dialog::Secondary {
                label: match (feature.suppressed, compact) {
                    (true, true) => "Restore",
                    (true, false) => "Restore Feature",
                    (false, true) => "Suppress",
                    (false, false) => "Suppress Feature",
                },
                enabled: enabled
                    && !dependencies.source.is_some_and(|source| source.suppressed)
                    && !dependencies.copies.iter().any(|copy| !copy.suppressed),
            });
        let actions = widgets::dialog::Footer {
            accept: if available.is_some() && changed { "Apply Dimensions" } else { "" },
            enabled: enabled && !(changed && failed.is_some()),
            dismiss: if self.review.busy() || changed {
                "Cancel"
            } else {
                "Back"
            },
            remove: selected.filter(|feature| !feature.base && !changed && !self.review.busy()).map(|_| widgets::dialog::Removal {
                label: if compact { "Remove" } else { "Remove Feature" },
                enabled: source_current && valid && dependencies.copies.is_empty(),
                help: if dependencies.copies.is_empty() {
                    "Remove the selected operation from the Solid's CAD history. Undo restores it."
                } else {
                    "Remove the copies before removing their source."
                },
            }),
        }
        .show_with_secondary(ui, secondary);
        if let Some(feature) =
            selected.filter(|_| actions.accept || actions.secondary || actions.remove)
        {
            let edits = if changed {
                self.dimension_edits(solid)
            } else {
                let change = if actions.remove {
                    HistoryChange::Remove
                } else {
                    HistoryChange::ToggleSuppression
                };
                vec![change.edit(solid, feature)]
            };
            self.review.start(editor, owner, solid, edits);
        }
        if actions.dismiss {
            Action::Back
        } else {
            Action::Wait
        }
    }

    fn dimension_state(&self) -> (bool, bool) {
        let dimensions = || self.features.iter().flat_map(|feature| &feature.lengths);
        (
            dimensions().any(Dimension::changed),
            dimensions().all(|field| field.evaluated.is_ok()),
        )
    }

    fn show_details(
        &mut self,
        ui: &mut egui::Ui,
        editor: &Editor,
        source_current: bool,
        failed: Option<&ObjectId>,
    ) -> Action {
        let linked = self.features.get(self.selected).is_some_and(|feature| {
            feature.linked_profile.is_some()
                || feature.repeated_source.is_some()
                || self
                    .features
                    .iter()
                    .any(|candidate| candidate.repeated_source.as_ref() == Some(&feature.id))
        });
        let history_height = if linked {
            // Keep the linked Sketch action within reach in a short inspector.
            (ui.clip_rect().bottom() - ui.cursor().min.y - 100.).clamp(86., 180.)
        } else {
            180.
        };
        let resized = self
            .previous_history_height
            .replace(history_height)
            .is_some_and(|previous| (previous - history_height).abs() > 1.);
        let reveal_selected = std::mem::take(&mut self.reveal_selected) || resized;
        if self.review.busy() {
            self.review.progress(ui);
        } else {
            ui.add_enabled_ui(source_current, |ui| {
                let scroll_history = self.features.len() > 4;
                let mut rows = |ui: &mut egui::Ui| {
                    for (index, feature) in self.features.iter().enumerate() {
                        let status = if feature.suppressed {
                            " · Suppressed"
                        } else {
                            ""
                        };
                        let rebuild_failed = failed == Some(&feature.id);
                        let draft = if rebuild_failed {
                            " · Rebuild failed"
                        } else if feature.lengths.iter().any(|field| field.evaluated.is_err()) {
                            " · Invalid dimensions"
                        } else if feature.lengths.iter().any(Dimension::changed) {
                            " · Draft"
                        } else {
                            ""
                        };
                        let label = if feature.operation.eq_ignore_ascii_case(feature.id.as_str()) {
                            format!("{}{status}{draft}", feature.operation)
                        } else {
                            format!("{} · {}{status}{draft}", feature.operation, feature.id)
                        };
                        let label = if rebuild_failed {
                            egui::RichText::new(label).color(theme::ERROR.color())
                        } else {
                            egui::RichText::new(label)
                        };
                        let response = ui.add(
                            egui::Button::selectable(self.selected == index, label).truncate(),
                        );
                        if scroll_history && reveal_selected && self.selected == index {
                            response.scroll_to_me(Some(egui::Align::Center));
                        }
                        if response.clicked() {
                            self.selected = index;
                        }
                    }
                };
                if scroll_history {
                    egui::ScrollArea::vertical()
                        .max_height(history_height)
                        .auto_shrink([false, true])
                        .show(ui, rows);
                } else {
                    rows(ui);
                }
                if let Some(feature) = self.features.get_mut(self.selected) {
                    ui.add_space(4.);
                    ui.push_id(feature.id.as_str(), |ui| {
                        for length in &mut feature.lengths {
                            if length.show(ui, &self.parameters) {
                                self.review.error = None;
                            }
                        }
                        if let Some(references) = &feature.references {
                            references.show(ui);
                        }
                    });
                }
            });
        }
        if !source_current {
            ui.colored_label(
                theme::WARNING.color(),
                "Source changed. Reopen the Solid to edit its feature history.",
            );
        }
        if let Some(error) = &self.review.error {
            if let Some(reason) = error
                .feature
                .as_ref()
                .and_then(|feature| feature.reason.as_deref())
            {
                ui.colored_label(theme::ERROR.color(), reason);
            }
            widgets::dialog::disclosure(
                ui,
                "Rebuild details",
                egui::Id::new("cad-feature-rebuild-details"),
                false,
                |ui| {
                    ui.add(
                        egui::Label::new(egui::RichText::new(&error.message).small())
                            .selectable(true),
                    );
                },
            );
        }
        let selected = self.features.get(self.selected);
        let (changed, valid) = self.dimension_state();
        let dependencies =
            selected.map_or_else(Dependencies::default, |feature| self.dependencies(feature));
        if !self.review.busy()
            && let Some(id) = dependencies.show(ui, source_current)
        {
            self.select(&id);
            return Action::Wait;
        }
        if let Some((feature, (sketch, profile))) = selected
            .filter(|_| !self.review.busy())
            .and_then(|feature| Some((feature, feature.linked_profile.as_ref()?)))
        {
            let name = editor
                .document()
                .map_or_else(|| sketch.to_string(), |doc| doc.object_name(sketch));
            ui.weak(format!("Linked profile · {name} / {profile}"));
            let can_open = source_current && !changed && valid;
            let action = ui
                .horizontal_wrapped(|ui| {
                    if widgets::button::action(
                        ui,
                        "Edit Sweep…",
                        widgets::Action::Ordinary,
                        can_open,
                    )
                    .clicked()
                    {
                        Action::EditSweep(feature.id.clone())
                    } else if widgets::button::action(
                        ui,
                        "Edit Sketch",
                        widgets::Action::Ordinary,
                        can_open,
                    )
                    .clicked()
                    {
                        Action::EditSketch(sketch.clone())
                    } else {
                        Action::Wait
                    }
                })
                .inner;
            if !matches!(action, Action::Wait) {
                return action;
            }
        }
        if let Some(feature) = selected
            && let Some(label) = feature.edit_edges_label
            && widgets::button::action(
                ui,
                label,
                widgets::Action::Ordinary,
                source_current && !changed && valid && !self.review.busy(),
            )
            .clicked()
        {
            return Action::EditEdges(feature.id.clone());
        }
        Action::Wait
    }

    fn dimension_edits(&self, solid: &ObjectId) -> Vec<Edit> {
        self.features
            .iter()
            .filter_map(|feature| {
                let lengths = feature
                    .lengths
                    .iter()
                    .filter(|length| length.changed())
                    .filter_map(|length| {
                        let value = length.evaluated.as_ref().ok()?;
                        Some((length.field, value.expression().to_owned()))
                    })
                    .collect::<Vec<_>>();
                (!lengths.is_empty()).then(|| Edit::SetCadFeatureLengths {
                    solid: solid.clone(),
                    feature: feature.id.clone(),
                    lengths,
                })
            })
            .collect()
    }

    pub(super) fn poll(
        &mut self,
        editor: &mut Editor,
        owner: &Path,
        solid: &ObjectId,
        revision: SourceDigest,
    ) -> bool {
        self.review.poll(editor, owner, solid, revision)
    }
}

fn linked_profile(cad: &CadGeometry, feature: &ObjectId) -> Option<(ObjectId, ObjectId)> {
    let binding = &cad.sweep(feature)?.binding;
    Some((binding.sketch.clone(), binding.profile.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finishing_references_are_readable_in_a_compact_panel() {
        let context = egui::Context::default();
        crate::ui::install(&context);
        context.enable_accesskit();
        let stock = ObjectId::new("extrusion").unwrap();
        let selections = [
            BaseReferences::Edges {
                base: stock.clone(),
                edges: vec![
                    CadEdge {
                        planes: [Axis::PositiveX, Axis::NegativeY],
                        at: Some(0.007),
                    },
                    CadEdge {
                        planes: [Axis::NegativeX, Axis::NegativeY],
                        at: None,
                    },
                ],
            },
            BaseReferences::Openings {
                base: stock,
                sides: vec![Axis::PositiveZ],
            },
        ];
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(260., 280.),
                )),
                ..Default::default()
            },
            |ui| {
                for selection in &selections {
                    selection.show(ui);
                }
            },
        );
        let accessibility = output.platform_output.accesskit_update.clone().unwrap();
        output.drop_without_applying_deltas();
        for label in [
            "Selected Edges",
            "Base · extrusion",
            "+X / -Y · Local Z 0.007 m",
            "-X / -Y",
            "Opening Face",
            "Top (+Z)",
        ] {
            assert!(
                accessibility.nodes.iter().any(|(_, node)| {
                    node.label().or_else(|| node.value()) == Some(label)
                        && node
                            .bounds()
                            .is_some_and(|bounds| bounds.x1 <= 260. && bounds.y1 <= 280.)
                }),
                "Missing visible label {label:?}",
            );
        }
    }
}
