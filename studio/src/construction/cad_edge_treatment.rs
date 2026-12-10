//! Create and edit fillets and chamfers across selected base edges.

use std::{collections::BTreeMap, path::Path, time::Duration};

use phoxal::model::identity::{ObjectId, SourceDigest};

use super::cad_edit::{LengthDisplayUnit, LengthInput};
use super::{
    Editor, Fields, PendingStockPick, StockResult, axes, cad_canvas, cad_edit, cad_task, egui,
    theme, widgets,
};
use crate::{
    assets::{StockEdgeHit, StockEdgeShape, StockPick},
    imported::DisplaySegment,
    model::Axis,
    source::{CadEdge, CadEdgeTreatment, CadFeature, CadGeometry, CadLength, CadOperation, Pose},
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
    original: Option<Original>,
    guide: Option<EdgeGuide>,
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
        let (
            CadEdge::Planes {
                planes,
                at: selected_at,
            },
            CadEdge::Planes {
                planes: requested,
                at,
            },
        ) = (self.reference(), reference)
        else {
            return self.reference() == reference;
        };
        if planes != requested && [planes[1], planes[0]] != *requested {
            return false;
        }
        let Some(at) = at else { return true };
        match self {
            Self::Reference(_) => selected_at.is_none_or(|position| position == *at),
            Self::Viewport { hit, .. } => {
                let StockEdgeShape::Line([start, end]) = &hit.shape else {
                    return false;
                };
                let axis = remaining_axis(*planes);
                start[axis] < *at && *at < end[axis]
            }
        }
    }
}

impl Task {
    pub(super) fn command_label(&self) -> &'static str {
        self.kind.title()
    }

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
            original: None,
            guide: None,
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
        explicit: bool,
    ) {
        match result {
            Ok(hit) => {
                self.picking = Some(PendingStockPick::new(revision, hit, explicit));
                self.failure = None;
            }
            Err(error) if explicit => self.failure = Some(cad_edit::PreviewError::Action(error)),
            Err(_) => {}
        }
    }

    pub(super) fn can_pick(&self) -> bool {
        self.picking.is_none()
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
        self.edges
            .iter()
            .filter_map(|edge| match edge {
                SelectedEdge::Viewport { hit, pose, .. } if !self.preview.ready() => {
                    Some(hit.shape.world_segments(*pose))
                }
                _ => None,
            })
            .flatten()
    }

    fn base_digest(&self) -> Option<[u8; 32]> {
        self.edges.iter().find_map(|edge| match edge {
            SelectedEdge::Viewport { base_digest, .. } => *base_digest,
            SelectedEdge::Reference(_) => None,
        })
    }

    pub(super) fn viewport(
        &mut self,
        ui: &mut egui::Ui,
        editor: &Editor,
        solid: &ObjectId,
        enable: bool,
    ) -> bool {
        if self.edges.is_empty() {
            return false;
        }
        let frame = self.edges.iter().rev().find_map(|selected| match selected {
            SelectedEdge::Viewport { hit, pose, .. } => match (&hit.shape, &hit.reference) {
                (StockEdgeShape::Line(endpoints), _) => {
                    Some(edge_frame(*endpoints, *pose, &hit.reference))
                }
                (StockEdgeShape::Rim { center, point, .. }, CadEdge::Rim(side)) => {
                    let point = DVec3::from_array(*point);
                    let radial = (point - DVec3::from_array(*center)).try_normalize()?;
                    let rotation = DQuat::from_array(pose.rotation);
                    Some((
                        DVec3::from_array(pose.position) + rotation * point,
                        rotation * (DVec3::from_array(side.vector()) + radial).normalize(),
                    ))
                }
                _ => None,
            },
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
        let mut changed = value.is_some_and(|value| self.length.set_from_pointer(ui.ctx(), value));
        let body_bounds = crate::viewport::bodies(editor)
            .into_iter()
            .find(|body| body.address.scope == editor.occurrence && &body.address.object == solid)
            .and_then(|body| crate::viewport::projected_bounds(editor, &body))
            .unwrap_or(egui::Rect::NOTHING);
        let rect = cad_canvas::anchored_avoiding(
            ui,
            editor,
            "cad-edge-exact",
            anchor,
            egui::vec2(164., 75.),
            &[body_bounds],
            |ui| {
                if ui.input(|input| input.focused) && !egui::Popup::is_any_open(ui.ctx()) {
                    changed |= self.length.edit(ui, label, viewport_length);
                    self.length.positive(ui, &self.parameters);
                }
            },
        );
        if changed {
            self.failure = None;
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
        cad_task::body(ui, |ui| {
            let working = self.picking.is_some();
            let selected = match self.edges.len() {
                0 => "Select edges".into(),
                1 => "1 edge".into(),
                count => format!("{count} edges"),
            };
            let selection = cad_task::selection_with_clear(
                ui,
                "Edges",
                &selected,
                source_current && !working,
                self.can_pick(),
                (!self.edges.is_empty()).then_some("Clear selected edges"),
            );
            if matches!(selection, cad_task::SelectionAction::Clear) {
                self.edges.clear();
            }
            if !matches!(selection, cad_task::SelectionAction::Wait) {
                self.repick_edges();
            }
            if self.edges.is_empty() && !working {
                ui.label("Click base edges to select or deselect.");
            }

            let treatment = ui
                .add_enabled_ui(source_current && !working, |ui| {
                    let label = match self.kind {
                        Kind::Fillet => "Radius",
                        Kind::Chamfer => "Distance",
                    };
                    if self.length.edit(ui, label, widgets::text_field::inline) {
                        self.failure = None;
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
            ui.add_space(4.);
            ui.add_enabled_ui(source_current && !working, |ui| {
                guide = self.selected_edges(ui);
                egui::CollapsingHeader::new("Select by Reference")
                    .id_salt("cad-edge-reference")
                    .show(ui, |ui| {
                        guide = self.select_edges(ui).or(guide.take());
                    });
            });
            let candidate = treatment
                .filter(|_| {
                    source_current && !working && !self.edges.is_empty() && self.has_changes()
                })
                .map(|treatment| {
                    cad_edit::PreviewInput::Edges(
                        self.edges
                            .iter()
                            .map(|edge| edge.reference().clone())
                            .collect(),
                        treatment,
                        self.original.is_some(),
                    )
                });
            let base_digest = self.base_digest();
            self.preview
                .update(ui, candidate, &mut self.failure, |input| {
                    cad_edit::prepare_solid(
                        editor,
                        owner,
                        solid,
                        base_digest,
                        vec![input.edit(solid, &self.feature)],
                    )
                });
            if self.preview.prepared().is_some() {
                cad_task::preview_swatch(ui, "Affected edges", crate::viewport::CAD_AFFECTED_EDGE);
            }
            match &self.failure {
                Some(cad_edit::PreviewError::Action(message)) => {
                    ui.colored_label(theme::ERROR.color(), message);
                }
                Some(cad_edit::PreviewError::Build(diagnostic)) => {
                    let message = if diagnostic
                        .message
                        .contains(&format!("CAD feature '{}':", self.feature))
                    {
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

            if let Some(cad_edit::PreviewError::Build(diagnostic)) = &self.failure {
                widgets::diagnostics::disclosure(ui, "Details", &diagnostic.message);
            }
        });
        let guide = guide.or_else(|| {
            self.edges.iter().rev().find_map(|selected| match selected {
                SelectedEdge::Reference(reference) => Some(reference.clone()),
                SelectedEdge::Viewport { .. } => None,
            })
        });
        self.update_guide(ui, editor, solid, guide.filter(|_| source_current));
        let actions = self.preview.actions(
            ui,
            if self.original.is_some() {
                "Apply Edit"
            } else {
                self.kind.apply()
            },
        );
        if actions.accept {
            self.preview.apply();
        } else if !actions.cancel
            && !egui::Popup::is_any_open(ui.ctx())
            && ui.input(|input| input.key_pressed(egui::Key::Enter))
            && self.preview.apply_when_ready()
        {
            ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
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
        let edge = CadEdge::Planes {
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
            return None;
        }
        let mut remove = None;
        let mut hovered = None;
        ui.scope(|ui| {
            const EDGE_ROW_HEIGHT: f32 = 22.;
            ui.spacing_mut().interact_size.y = EDGE_ROW_HEIGHT;
            ui.spacing_mut().item_spacing.y = 2.;
            for (index, selected) in self.edges.iter().enumerate() {
                let edge = selected.reference();
                ui.push_id(index, |ui| {
                    ui.horizontal(|ui| {
                        let name = format!("Edge {} · {}", index + 1, reference_label(edge));
                        let response = ui
                            .label(name)
                            .on_hover_text(reference_detail(ui.ctx(), edge));
                        if response.hovered() {
                            hovered = Some(edge.clone());
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let name = format!("Remove edge {}", index + 1);
                            if widgets::button::toolbar_glyph(
                                ui,
                                &name,
                                &name,
                                None,
                                true,
                                egui::vec2(28., EDGE_ROW_HEIGHT),
                                |painter, center, color| {
                                    crate::ui::icons::paint(
                                        painter,
                                        center,
                                        crate::ui::icons::Icon::Close,
                                        color,
                                    );
                                },
                            )
                            .clicked()
                            {
                                remove = Some(index);
                            }
                        });
                    });
                });
            }
        });
        if let Some(index) = remove {
            self.edges.remove(index);
            self.repick_edges();
        }
        hovered
    }

    fn repick_edges(&mut self) {
        self.preview.reset();
        self.failure = None;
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
        if let Some(result) = self.picking.as_mut().and_then(PendingStockPick::poll) {
            self.picking = None;
            self.accept_pick(editor, result);
        }
        match self.preview.poll(editor, owner, revision) {
            Ok(applied) => applied,
            Err(error) => {
                self.failure = Some(error);
                false
            }
        }
    }

    pub(super) fn accept_pick(&mut self, editor: &Editor, pick: StockResult<Option<StockEdgeHit>>) {
        let error = match pick.result {
            Ok(_) if editor.authoring_digest().as_ref() != Ok(&pick.revision) => {
                "Geometry changed. Choose the edge again in the viewport.".into()
            }
            Ok(Some(hit)) => {
                self.toggle(hit, pick.pose, pick.base_digest);
                return;
            }
            Ok(None) => "No selectable edge here. Click a visible straight base edge.".into(),
            Err(error) => error,
        };
        if pick.explicit {
            self.failure = Some(cad_edit::PreviewError::Action(error));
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
            if matches!(
                &self.edges[index],
                SelectedEdge::Reference(CadEdge::Planes { at: None, .. })
            ) {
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
    let direction = match reference {
        CadEdge::Planes { planes, .. } => {
            let [a, b] = planes.map(|plane| DVec3::from_array(plane.vector()));
            (a + b).normalize()
        }
        CadEdge::Rim(side) => DVec3::from_array(side.vector()),
    };
    let rotation = DQuat::from_array(pose.rotation);
    (
        DVec3::from_array(pose.position) + rotation * first.midpoint(second),
        rotation * direction,
    )
}

fn axis(axis: Axis) -> usize {
    match axis {
        Axis::PositiveX | Axis::NegativeX => 0,
        Axis::PositiveY | Axis::NegativeY => 1,
        Axis::PositiveZ | Axis::NegativeZ => 2,
    }
}

fn remaining_axis([first, second]: [Axis; 2]) -> usize {
    3 - axis(first) - axis(second)
}

fn viewport_length(ui: &mut egui::Ui, label: &str, text: &mut String) -> egui::Response {
    let id = ui.id().with("edge-exact-value");
    cad_canvas::focus_exact(ui, id);
    widgets::text_field::labeled_with(ui, label, text, |edit| edit.id(id))
}

fn planes_label([first, second]: [Axis; 2]) -> String {
    format!("{} / {}", first.name(), second.name())
}

fn reference_label(edge: &CadEdge) -> String {
    match edge {
        CadEdge::Planes { planes, .. } => planes_label(*planes),
        CadEdge::Rim(side) => format!("Circular rim · {}", side.name()),
    }
}

pub(super) fn reference_detail(ctx: &egui::Context, edge: &CadEdge) -> String {
    let label = reference_label(edge);
    if let CadEdge::Planes {
        planes,
        at: Some(at),
    } = edge
    {
        let direction = ["X", "Y", "Z"][remaining_axis(*planes)];
        format!(
            "{label} · Local {direction} {}",
            quantity::display_length(ctx, *at)
        )
    } else {
        label
    }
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
            reference: CadEdge::Planes {
                planes: [Axis::NegativeY, Axis::PositiveZ],
                at: Some(at),
            },
            shape: StockEdgeShape::Line([[start, -0.02, 0.006], [end, -0.02, 0.006]]),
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
        assert!(
            matches!(task.edges[0].reference(), CadEdge::Planes { at: Some(at), .. } if *at == 0.02)
        );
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
        click(&ctx, &mut editor, "Clear selected edges");
        let labels = frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("Select edges"));
        assert!(labels.contains_key("Add Fillet"));
        assert!(crate::construction::cad_modifier_preview(&editor).is_none());
        assert!(!editor.has_unapplied_editor_draft());
        assert_eq!(editor.document().unwrap().digest(), original.digest());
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
