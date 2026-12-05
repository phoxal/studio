//! Create and edit fillets and chamfers across selected base edges.

use std::{collections::BTreeMap, path::Path, time::Duration};

use phoxal::model::identity::{ObjectId, SourceDigest};

use super::cad_edit::{LengthDisplayUnit, LengthInput};
use super::{
    Editor, Fields, PendingStockPick, axes, cad_canvas, cad_edit, cad_task, egui, theme, widgets,
};
use crate::{
    assets::{StockEdgeHit, StockPick},
    imported::DisplaySegment,
    model::Axis,
    source::{
        CadEdge, CadEdgeTreatment, CadFeature, CadGeometry, CadLength, CadOperation, Edit, Pose,
    },
    ui::quantity,
};
use bevy::math::{DQuat, DVec3};

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Fillet,
    Chamfer,
}

pub(super) fn edit_label(feature: &CadFeature) -> Option<&'static str> {
    if feature.suppressed {
        return None;
    }
    let CadOperation::EdgeTreatment { treatment, .. } = &feature.operation else {
        return None;
    };
    Some(match treatment {
        CadEdgeTreatment::Fillet(_) => "Edit Fillet…",
        CadEdgeTreatment::Chamfer(_) => "Edit Chamfer…",
    })
}

impl Kind {
    fn title(self) -> &'static str {
        match self {
            Self::Fillet => "Fillet",
            Self::Chamfer => "Chamfer",
        }
    }

    fn apply(self) -> &'static str {
        match self {
            Self::Fillet => "Add Fillet",
            Self::Chamfer => "Add Chamfer",
        }
    }

    fn preview(self) -> &'static str {
        match self {
            Self::Fillet => "Preview Fillet",
            Self::Chamfer => "Preview Chamfer",
        }
    }

    fn initial_length(self) -> f64 {
        match self {
            Self::Fillet => 0.002,
            Self::Chamfer => 0.001,
        }
    }
}

pub(super) struct Task {
    feature: ObjectId,
    kind: Kind,
    length: LengthInput,
    parameters: BTreeMap<String, f64>,
    edges: Vec<SelectedEdge>,
    planes: [Axis; 2],
    distinguish: bool,
    at: f64,
    position: Fields,
    picking: Option<PendingStockPick<Option<StockEdgeHit>>>,
    pub(super) preview: cad_edit::Preview,
    failure: Option<cad_edit::PreviewError>,
    drag: cad_canvas::Drag,
    preview_at: Option<std::time::Instant>,
    original: Option<Original>,
    guide: Option<EdgeGuide>,
    accept_on_ready: bool,
}

struct Original {
    edges: Vec<CadEdge>,
    length: CadLength,
    input: LengthInput,
}

struct EdgeGuide {
    reference: CadEdge,
    result: GuideResult,
}

enum GuideResult {
    Loading(crate::assets::StockPick<DisplaySegment>, Pose),
    Ready(DisplaySegment, Pose),
    Unavailable(String),
}

enum SelectedEdge {
    Reference(CadEdge),
    Viewport {
        hit: StockEdgeHit,
        pose: Pose,
        base_digest: Option<[u8; 32]>,
    },
}

impl SelectedEdge {
    fn reference(&self) -> &CadEdge {
        match self {
            Self::Reference(reference) => reference,
            Self::Viewport { hit, .. } => &hit.reference,
        }
    }

    fn matches(&self, reference: &CadEdge) -> bool {
        let planes = self.reference().planes;
        if planes != reference.planes && [planes[1], planes[0]] != reference.planes {
            return false;
        }
        let Some(at) = reference.at else {
            return true;
        };
        match self {
            Self::Reference(edge) => edge.at.is_none_or(|position| position == at),
            Self::Viewport { hit, .. } => {
                let axis = remaining_axis(planes);
                hit.endpoints[0][axis] < at && at < hit.endpoints[1][axis]
            }
        }
    }
}

impl Task {
    pub(super) fn title(&self) -> &'static str {
        match (&self.original, self.kind) {
            (Some(_), Kind::Fillet) => "Edit Fillet",
            (Some(_), Kind::Chamfer) => "Edit Chamfer",
            (None, _) => self.kind.title(),
        }
    }
    pub(super) fn new(
        cad: &CadGeometry,
        parameters: BTreeMap<String, f64>,
        kind: Kind,
        unit: LengthDisplayUnit,
    ) -> Self {
        let stem = match kind {
            Kind::Fillet => "fillet",
            Kind::Chamfer => "chamfer",
        };
        Self {
            feature: cad_edit::next_feature(cad, stem),
            kind,
            length: LengthInput::new(kind.initial_length(), unit),
            parameters,
            edges: Vec::new(),
            planes: [Axis::PositiveX, Axis::PositiveZ],
            distinguish: false,
            at: 0.,
            position: Fields::default(),
            picking: None,
            preview: cad_edit::Preview::default(),
            failure: None,
            drag: Default::default(),
            preview_at: None,
            original: None,
            guide: None,
            accept_on_ready: false,
        }
    }

    pub(super) fn edit(
        cad: &CadGeometry,
        feature: &ObjectId,
        edges: &[CadEdge],
        treatment: &CadEdgeTreatment,
        parameters: BTreeMap<String, f64>,
        unit: LengthDisplayUnit,
    ) -> Self {
        let (kind, length) = match treatment {
            CadEdgeTreatment::Fillet(radius) => (Kind::Fillet, radius),
            CadEdgeTreatment::Chamfer(distance) => (Kind::Chamfer, distance),
        };
        let mut task = Self::new(cad, parameters, kind, unit);
        let input = LengthInput::from_source(length, unit, &task.parameters);
        task.feature.clone_from(feature);
        task.length = input.clone();
        task.edges = edges.iter().cloned().map(SelectedEdge::Reference).collect();
        task.original = Some(Original {
            edges: edges.to_vec(),
            length: length.clone(),
            input,
        });
        task
    }

    pub(super) fn select_from_viewport(
        &mut self,
        revision: SourceDigest,
        result: Result<(StockPick<Option<StockEdgeHit>>, Pose), String>,
    ) {
        match result {
            Ok((pick, pose)) => {
                self.picking = Some(PendingStockPick {
                    revision,
                    pick,
                    pose,
                });
                self.failure = None;
            }
            Err(error) => self.failure = Some(cad_edit::PreviewError::Action(error)),
        }
    }

    pub(super) fn can_pick(&self) -> bool {
        self.picking.is_none() && !self.preview.building() && !self.preview.ready()
    }

    pub(super) fn editing_feature(&self) -> Option<&ObjectId> {
        self.original.as_ref().map(|_| &self.feature)
    }

    pub(super) fn has_changes(&self) -> bool {
        self.original.as_ref().map_or_else(
            || !self.edges.is_empty() || self.length.changed_from(self.kind.initial_length()),
            |original| {
                self.length != original.input
                    || self
                        .edges
                        .iter()
                        .map(SelectedEdge::reference)
                        .ne(&original.edges)
            },
        )
    }

    pub(super) fn guide_segment(&self) -> Option<DisplaySegment> {
        let GuideResult::Ready(segment, pose) = self.guide.as_ref()?.result else {
            return None;
        };
        (!self.preview.ready()).then(|| segment.map(|point| crate::mechanics::point(pose, point)))
    }

    pub(super) fn visible_segments(&self) -> impl Iterator<Item = [[f64; 3]; 2]> + '_ {
        self.edges.iter().filter_map(|edge| match edge {
            SelectedEdge::Viewport { hit, pose, .. } if !self.preview.ready() => Some(
                hit.endpoints
                    .map(|point| crate::mechanics::point(*pose, point)),
            ),
            _ => None,
        })
    }

    fn base_digest(&self) -> Option<[u8; 32]> {
        self.edges.iter().find_map(|edge| match edge {
            SelectedEdge::Viewport { base_digest, .. } => *base_digest,
            SelectedEdge::Reference(_) => None,
        })
    }

    pub(super) fn viewport(&mut self, ui: &mut egui::Ui, editor: &Editor, enable: bool) -> bool {
        if self.edges.is_empty() {
            return false;
        }
        let frame = self.edges.iter().rev().find_map(|selected| match selected {
            SelectedEdge::Viewport { hit, pose, .. } => {
                Some(edge_frame(hit.endpoints, *pose, &hit.reference))
            }
            SelectedEdge::Reference(reference) => {
                let guide = self
                    .guide
                    .as_ref()
                    .filter(|guide| &guide.reference == reference)?;
                let GuideResult::Ready(segment, pose) = guide.result else {
                    return None;
                };
                Some(edge_frame(segment, pose, reference))
            }
        });
        let label = match self.kind {
            Kind::Fillet => "Radius",
            Kind::Chamfer => "Distance",
        };
        let size = self
            .length
            .parse(&self.parameters)
            .map_or(self.kind.initial_length(), |value| value.metres());
        let enabled = enable && self.picking.is_none();
        let (anchor, value, blocking) = frame.map_or((None, None, false), |frame| {
            cad_canvas::length_handle(
                ui,
                editor,
                frame,
                &mut self.drag,
                cad_canvas::Control {
                    id: egui::Id::new("cad-edge-size"),
                    label,
                    value: size,
                    range: 1e-6..=1e3,
                    enabled,
                },
            )
        });
        let mut changed = value.is_some();
        if let Some(value) = value {
            self.length = LengthInput::new(value, self.length.unit());
        }
        let rect = cad_canvas::anchored(
            ui,
            editor,
            "cad-edge-exact",
            anchor,
            egui::vec2(164., 75.),
            |ui| {
                if ui.input(|input| input.focused) && !egui::Popup::is_any_open(ui.ctx()) {
                    changed |= self.length.edit(ui, label, viewport_length);
                    self.length.positive(ui, &self.parameters);
                }
            },
        );
        if changed {
            self.preview = cad_edit::Preview::Editing;
            self.failure = None;
            self.accept_on_ready = false;
            self.preview_at = Some(std::time::Instant::now() + Duration::from_millis(100));
            ui.ctx().request_repaint();
        }
        blocking
            || ui.input(|input| {
                input
                    .pointer
                    .interact_pos()
                    .is_some_and(|point| rect.contains(point))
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
        let mut guide = None;
        let (working, treatment) = cad_task::body(ui, |ui| {
            let working = self.picking.is_some() || self.preview.building();
            if self.preview.ready() {
                ui.horizontal(|ui| {
                    ui.colored_label(theme::SUCCESS.color(), "Exact preview");
                    if widgets::button::action(
                        ui,
                        "Edit Edges",
                        widgets::Action::Ordinary,
                        source_current,
                    )
                    .clicked()
                    {
                        self.preview = cad_edit::Preview::Editing;
                    }
                });
                cad_task::preview_swatch(ui, "Affected edges", crate::viewport::CAD_AFFECTED_EDGE);
            } else if !working {
                ui.label("Click base edges to select or deselect.");
            }
            self.preview.progress(ui);

            let treatment = ui
                .add_enabled_ui(source_current && !working, |ui| {
                    let label = match self.kind {
                        Kind::Fillet => "Radius",
                        Kind::Chamfer => "Distance",
                    };
                    if self.length.edit(ui, label, widgets::text_field::inline) {
                        self.preview = cad_edit::Preview::Editing;
                        self.failure = None;
                        self.accept_on_ready = false;
                    }
                    self.treatment(ui)
                })
                .inner;
            if self.picking.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Selecting edge…");
                });
                ui.ctx().request_repaint_after(Duration::from_millis(50));
            }
            if !source_current {
                ui.colored_label(
                    theme::WARNING.color(),
                    "Source changed. Reopen the Solid to edit its base edges.",
                );
            }
            match &self.failure {
                Some(cad_edit::PreviewError::Action(message)) => {
                    ui.colored_label(theme::ERROR.color(), message);
                }
                Some(cad_edit::PreviewError::Build(diagnostic)) => {
                    let message =
                        if diagnostic.contains(&format!("CAD feature '{}':", self.feature)) {
                            match self.kind {
                                Kind::Fillet => "Reduce the radius or change the edges.",
                                Kind::Chamfer => "Reduce the distance or change the edges.",
                            }
                        } else {
                            "Could not build the CAD preview."
                        };
                    ui.colored_label(theme::ERROR.color(), message);
                }
                None => {}
            }

            ui.add_space(4.);
            ui.add_enabled_ui(source_current && !working, |ui| {
                guide = self.selected_edges(ui);
            });
            if let Some(cad_edit::PreviewError::Build(diagnostic)) = &self.failure {
                widgets::diagnostics::disclosure(ui, "Details", diagnostic);
            }
            if !self.preview.ready() {
                ui.add_enabled_ui(source_current && !working, |ui| {
                    egui::CollapsingHeader::new("Select by Reference")
                        .id_salt("cad-edge-reference")
                        .show(ui, |ui| {
                            guide = self.select_edges(ui).or(guide.take());
                        });
                });
            }
            (working, treatment)
        });
        let guide = guide.or_else(|| {
            self.edges.iter().rev().find_map(|selected| match selected {
                SelectedEdge::Reference(reference) => Some(reference.clone()),
                SelectedEdge::Viewport { .. } => None,
            })
        });
        self.update_guide(ui, editor, solid, guide.filter(|_| source_current));
        let actions = cad_task::actions(
            ui,
            if self.preview.ready() {
                if self.original.is_some() {
                    "Apply Edit"
                } else {
                    self.kind.apply()
                }
            } else {
                self.kind.preview()
            },
            source_current
                && !working
                && treatment.is_some()
                && !self.edges.is_empty()
                && self.has_changes(),
        );
        let keyboard = source_current
            && treatment.is_some()
            && !self.edges.is_empty()
            && self.has_changes()
            && self.picking.is_none()
            && !egui::Popup::is_any_open(ui.ctx())
            && ui.input(|input| input.key_pressed(egui::Key::Enter));
        let automatic = self.preview_at.is_some_and(|at| {
            if let Some(remaining) = at.checked_duration_since(std::time::Instant::now()) {
                ui.ctx().request_repaint_after(remaining);
                false
            } else {
                true
            }
        });
        if keyboard {
            ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
            self.accept_on_ready = true;
        }
        if (actions.accept || self.accept_on_ready) && self.preview.ready() {
            self.preview.apply();
        } else if (actions.accept || self.accept_on_ready || automatic)
            && !working
            && self.has_changes()
            && let Some(treatment) = treatment
        {
            self.preview_at = None;
            self.failure = None;
            let edges = self
                .edges
                .iter()
                .map(|edge| edge.reference().clone())
                .collect();
            let edit = if self.original.is_some() {
                Edit::SetCadEdgeTreatment {
                    solid: solid.clone(),
                    feature: self.feature.clone(),
                    edges,
                    treatment,
                }
            } else {
                Edit::AddCadEdgeTreatment {
                    solid: solid.clone(),
                    feature: self.feature.clone(),
                    edges,
                    treatment,
                }
            };
            match cad_edit::prepare_solid(editor, owner, solid, self.base_digest(), vec![edit]) {
                Ok(job) => self.preview = cad_edit::Preview::Building(job),
                Err(error) => {
                    self.accept_on_ready = false;
                    self.failure = Some(cad_edit::PreviewError::Action(error));
                }
            }
        }
        actions.cancel
    }

    fn treatment(&self, ui: &mut egui::Ui) -> Option<CadEdgeTreatment> {
        let length = self.length.positive(ui, &self.parameters)?;
        let length = self
            .original
            .as_ref()
            .filter(|original| original.input == self.length)
            .map_or(length, |original| original.length.clone());
        Some(match self.kind {
            Kind::Fillet => CadEdgeTreatment::Fillet(length),
            Kind::Chamfer => CadEdgeTreatment::Chamfer(length),
        })
    }

    fn select_edges(&mut self, ui: &mut egui::Ui) -> Option<CadEdge> {
        let previous = self.planes;
        widgets::form::stacked_choice(
            ui,
            "cad-edge-planes",
            "Base planes",
            &planes_label(previous),
            |ui| {
                let sides = axes();
                for (index, first) in sides.iter().copied().enumerate() {
                    for second in sides[index + 1..]
                        .iter()
                        .copied()
                        .filter(|second| axis(*second) != axis(first))
                    {
                        let pair = [first, second];
                        widgets::form::menu_choice(ui, &mut self.planes, pair, &planes_label(pair));
                    }
                }
            },
        );
        if self.planes != previous {
            self.position = Fields::default();
            self.at = 0.;
        }
        ui.checkbox(&mut self.distinguish, "Specify a position on the edge");
        let free_axis = remaining_axis(self.planes);
        let (_, factor) = quantity::preferred(ui.ctx(), "m", 1.);
        let label = ["Local X", "Local Y", "Local Z"][free_axis];
        if self.distinguish {
            let limit = 1e3 / factor;
            self.position.valid = true;
            self.at =
                self.position
                    .number_with_spec(ui, label, label, self.at, ("m", 1.), |spec| {
                        spec.hard_range = Some(-limit..=limit)
                    });
        }
        let edge = CadEdge {
            planes: self.planes,
            at: self.distinguish.then_some(self.at),
        };
        let valid = !self.distinguish || self.position.all_valid();
        let unique = !self.edges.iter().any(|selected| selected.matches(&edge));
        if widgets::button::action(
            ui,
            "Add Edge",
            widgets::Action::Ordinary,
            valid && unique && self.edges.len() < CadEdge::MAX_SELECTION,
        )
        .clicked()
        {
            self.edges.push(SelectedEdge::Reference(edge.clone()));
            self.failure = None;
        }
        if let Some(guide) = &self.guide
            && guide.reference == edge
            && let GuideResult::Unavailable(message) = &guide.result
        {
            ui.colored_label(theme::WARNING.color(), "Edge reference unavailable")
                .on_hover_text(message);
        }
        valid.then_some(edge)
    }

    fn selected_edges(&mut self, ui: &mut egui::Ui) -> Option<CadEdge> {
        if self.edges.is_empty() {
            ui.weak("No edges selected");
            return None;
        }
        ui.strong(match self.edges.len() {
            1 => "1 edge selected".into(),
            count => format!("{count} edges selected"),
        });
        let mut remove = None;
        let mut hovered = None;
        egui::ScrollArea::vertical()
            .max_height(130.)
            .show(ui, |ui| {
                for (index, selected) in self.edges.iter().enumerate() {
                    let edge = selected.reference();
                    ui.push_id(index, |ui| {
                        ui.horizontal(|ui| {
                            let planes = planes_label(edge.planes);
                            let name = format!("Edge {} · {planes}", index + 1);
                            let response =
                                ui.label(name).on_hover_text(if let Some(at) = edge.at {
                                    let direction = ["X", "Y", "Z"][remaining_axis(edge.planes)];
                                    format!(
                                        "{planes} · Local {direction} {} mm",
                                        quantity::compact(at * 1000., 4)
                                    )
                                } else {
                                    planes
                                });
                            if response.hovered() {
                                hovered = Some(edge.clone());
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let name = format!("Remove edge {}", index + 1);
                                    if widgets::button::toolbar_icon(
                                        ui,
                                        crate::ui::icons::Icon::Close,
                                        &name,
                                        &name,
                                        None,
                                        true,
                                    )
                                    .clicked()
                                    {
                                        remove = Some(index);
                                    }
                                },
                            );
                        });
                    });
                }
            });
        if let Some(index) = remove {
            self.edges.remove(index);
            self.preview = cad_edit::Preview::Editing;
            self.failure = None;
        }
        hovered
    }

    fn update_guide(
        &mut self,
        ui: &egui::Ui,
        editor: &Editor,
        solid: &ObjectId,
        reference: Option<CadEdge>,
    ) {
        let Some(reference) = reference else {
            self.guide = None;
            return;
        };
        if self
            .guide
            .as_ref()
            .is_none_or(|guide| guide.reference != reference)
        {
            let pick = crate::viewport::resolve_stock_edge(
                editor,
                solid,
                reference.clone(),
                self.original.as_ref().map(|_| &self.feature),
            );
            self.guide = match pick {
                Ok((pick, pose)) => Some(EdgeGuide {
                    reference,
                    result: GuideResult::Loading(pick, pose),
                }),
                Err(_) => None,
            };
        }
        if let Some(guide) = &mut self.guide
            && let GuideResult::Loading(pick, pose) = &mut guide.result
        {
            if let Some(result) = pick.job.poll() {
                guide.result = result.map_or_else(GuideResult::Unavailable, |segment| {
                    GuideResult::Ready(segment, *pose)
                });
                ui.ctx().request_repaint();
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(50));
            }
        }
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
            let revision = pending.revision;
            let base_digest = pending.pick.base_digest;
            let pose = pending.pose;
            match result {
                Ok(_) if editor.authoring_digest().as_ref() != Ok(&revision) => {
                    self.failure = Some(cad_edit::PreviewError::Action(
                        "Geometry changed during selection. Choose the edge again in the viewport."
                            .into(),
                    ));
                }
                Ok(Some(hit)) => self.toggle(hit, pose, base_digest),
                Ok(None) => {
                    self.failure = Some(cad_edit::PreviewError::Action(
                        "No selectable edge here. Click a visible straight base edge.".into(),
                    ));
                }
                Err(error) => self.failure = Some(cad_edit::PreviewError::Action(error)),
            }
            self.picking = None;
        }
        match self.preview.poll(editor, owner, revision) {
            Ok(applied) => applied,
            Err(error) => {
                self.accept_on_ready = false;
                self.failure = Some(error);
                false
            }
        }
    }

    fn toggle(&mut self, hit: StockEdgeHit, pose: Pose, base_digest: Option<[u8; 32]>) {
        if self
            .base_digest()
            .is_some_and(|base| Some(base) != base_digest)
        {
            self.failure = Some(cad_edit::PreviewError::Action(
                "The CAD base changed. Reopen the tool and select the edges again.".into(),
            ));
        } else if let Some(index) = self
            .edges
            .iter()
            .position(|edge| edge.matches(&hit.reference))
        {
            if matches!(&self.edges[index], SelectedEdge::Reference(edge) if edge.at.is_none()) {
                self.failure = Some(cad_edit::PreviewError::Action(
                    "Remove the reference selection before choosing a segment on those planes."
                        .into(),
                ));
            } else {
                self.edges.remove(index);
            }
        } else if self.edges.len() < CadEdge::MAX_SELECTION {
            self.edges.push(SelectedEdge::Viewport {
                hit,
                pose,
                base_digest,
            });
        } else {
            self.failure = Some(cad_edit::PreviewError::Action(format!(
                "Select up to {} edges. Remove one to choose a different edge.",
                CadEdge::MAX_SELECTION
            )));
        }
    }
}

fn edge_frame(endpoints: DisplaySegment, pose: Pose, reference: &CadEdge) -> (DVec3, DVec3) {
    let [first, second] = endpoints.map(DVec3::from_array);
    let [a, b] = reference
        .planes
        .map(|plane| DVec3::from_array(plane.vector()));
    let rotation = DQuat::from_array(pose.rotation);
    (
        DVec3::from_array(pose.position) + rotation * first.midpoint(second),
        rotation * (a + b).normalize(),
    )
}

fn axis(axis: Axis) -> usize {
    match axis {
        Axis::PositiveX | Axis::NegativeX => 0,
        Axis::PositiveY | Axis::NegativeY => 1,
        Axis::PositiveZ | Axis::NegativeZ => 2,
    }
}

pub(super) fn remaining_axis([first, second]: [Axis; 2]) -> usize {
    3 - axis(first) - axis(second)
}

fn viewport_length(ui: &mut egui::Ui, label: &str, text: &mut String) -> egui::Response {
    let id = ui.id().with("edge-exact-value");
    cad_canvas::focus_exact(ui, id);
    widgets::text_field::labeled_with(ui, label, text, |edit| edit.id(id))
}

pub(super) fn planes_label([first, second]: [Axis; 2]) -> String {
    format!("{} / {}", first.name(), second.name())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::CadBase;

    #[test]
    fn repeated_clicks_toggle_a_segment_and_keep_distinct_segments_on_the_same_planes() {
        let cad = CadGeometry {
            base: CadBase::Box {
                id: ObjectId::new("stock").unwrap(),
                size: [0.06, 0.04, 0.012],
            },
            parameters: vec![],
            features: vec![],
        };
        let mut task = Task::new(
            &cad,
            BTreeMap::new(),
            Kind::Fillet,
            LengthDisplayUnit::Millimetres,
        );
        let hit = |start, at, end| StockEdgeHit {
            reference: CadEdge {
                planes: [Axis::NegativeY, Axis::PositiveZ],
                at: Some(at),
            },
            endpoints: [[start, -0.02, 0.006], [end, -0.02, 0.006]],
        };
        let pose = Pose::default();
        let digest = Some([7; 32]);
        task.toggle(hit(-0.03, -0.02, -0.005), pose, digest);
        task.toggle(hit(0.005, 0.02, 0.03), pose, digest);
        assert_eq!(task.edges.len(), 2);
        task.toggle(hit(-0.03, -0.01, -0.005), pose, Some([9; 32]));
        assert_eq!(task.edges.len(), 2);
        assert!(
            matches!(&task.failure, Some(cad_edit::PreviewError::Action(message)) if message.contains("CAD base changed"))
        );
        task.toggle(hit(-0.03, -0.01, -0.005), pose, digest);
        assert_eq!(task.edges.len(), 1);
        assert_eq!(task.edges[0].reference().at, Some(0.02));
        assert_eq!(task.visible_segments().count(), 1);
    }

    #[test]
    #[ignore = "requires the Open Cascade worker"]
    fn exact_preview_keeps_source_clean_until_apply_and_cancel_restores_stock() {
        use crate::ui_qualification::{click, context, frame};
        use std::{thread, time::Instant};

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("component.xml");
        std::fs::write(
            &path,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Edge preview">
  <solid id="plate" label="Plate" geometry="cad"><cad>
    <box id="stock" size="0.06 0.04 0.012"/>
  </cad></solid>
  <primary body="plate"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        let original = editor.document().unwrap();
        let ctx = context();
        editor.select(ObjectId::new("plate").unwrap());
        let preview = |editor: &mut Editor| {
            click(&ctx, editor, "Fillet");
            assert!(!editor.has_unapplied_editor_draft());
            ctx.memory_mut(|memory| {
                if let Some(id) = memory.focused() {
                    memory.surrender_focus(id);
                }
            });
            frame(
                &ctx,
                editor,
                vec![egui::Event::Key {
                    key: egui::Key::Delete,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            assert_eq!(editor.document().unwrap().digest(), original.digest());
            assert!(editor.error.is_none());
            if !frame(&ctx, editor, vec![]).contains_key("Add Edge") {
                click(&ctx, editor, "Select by Reference");
            }
            click(&ctx, editor, "Add Edge");
            click(&ctx, editor, "Preview Fillet");
            let deadline = Instant::now() + Duration::from_secs(8);
            while crate::construction::cad_modifier_preview(editor).is_none() {
                assert!(Instant::now() < deadline, "CAD preview did not open");
                frame(&ctx, editor, vec![]);
                thread::sleep(Duration::from_millis(5));
            }
            let feature = &crate::construction::cad_modifier_preview(editor)
                .unwrap()
                .geometry
                .feature;
            assert!(
                matches!(feature, Some(crate::assets::FeaturePreview::Edges(edges)) if edges.len() == 1)
            );
            assert!(frame(&ctx, editor, vec![]).contains_key("Affected edges"));
            assert_eq!(editor.document().unwrap().digest(), original.digest());
            assert!(!editor.session.as_ref().unwrap().has_undo());
        };
        preview(&mut editor);
        click(&ctx, &mut editor, "Cancel");
        assert!(crate::construction::cad_modifier_preview(&editor).is_none());
        assert_eq!(editor.document().unwrap().digest(), original.digest());
        click(&ctx, &mut editor, "Close object editor");
        preview(&mut editor);
        click(&ctx, &mut editor, "Add Fillet");
        frame(&ctx, &mut editor, vec![]);
        assert!(crate::construction::cad_modifier_preview(&editor).is_none());
        assert_ne!(editor.document().unwrap().digest(), original.digest());
        assert!(editor.session.as_ref().unwrap().has_undo());
    }
}
