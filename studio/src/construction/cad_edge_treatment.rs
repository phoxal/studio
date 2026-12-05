//! Add one fillet or chamfer across selected base edges.

use std::{collections::BTreeMap, path::Path};

use bevy::math::{DQuat, DVec3};
use phoxal::model::identity::{ObjectId, SourceDigest};

use super::cad_edit::{LengthDisplayUnit, LengthInput};
use super::{Editor, Fields, PendingStockPick, axes, cad_canvas, cad_edit, egui, theme, widgets};
use crate::{
    assets::{StockEdgeHit, StockEdgeShape, StockPick},
    model::Axis,
    source::{CadEdge, CadEdgeTreatment, CadGeometry, Edit, Pose},
    ui::quantity,
};

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Fillet,
    Chamfer,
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

    fn dimension(self) -> (&'static str, &'static str) {
        match self {
            Self::Fillet => ("Radius", "Drag radius"),
            Self::Chamfer => ("Distance", "Drag chamfer distance"),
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
    latest: cad_canvas::Latest<EdgeInput>,
    drag: cad_canvas::Drag,
    failure: Option<cad_edit::PreviewError>,
}

#[derive(PartialEq)]
struct EdgeInput {
    edges: Vec<CadEdge>,
    treatment: CadEdgeTreatment,
    base_digest: Option<[u8; 32]>,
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
        let CadEdge::Planes { planes, at: own_at } = self.reference() else {
            return self.reference() == reference;
        };
        let CadEdge::Planes { planes: other, at } = reference else {
            return false;
        };
        if planes != other && [planes[1], planes[0]] != *other {
            return false;
        }
        let Some(at) = at else {
            return true;
        };
        match self {
            Self::Reference(_) => own_at.is_none_or(|position| position == *at),
            Self::Viewport {
                hit:
                    StockEdgeHit {
                        shape: StockEdgeShape::Line(endpoints),
                        ..
                    },
                ..
            } => {
                let axis = remaining_axis(*planes);
                endpoints[0][axis] < *at && *at < endpoints[1][axis]
            }
            Self::Viewport { .. } => false,
        }
    }
}

impl Task {
    pub(super) fn title(&self) -> &'static str {
        self.kind.title()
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
            latest: cad_canvas::Latest::default(),
            drag: cad_canvas::Drag::default(),
            failure: None,
        }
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
        self.picking.is_none()
    }

    pub(super) fn has_changes(&self) -> bool {
        !self.edges.is_empty() || self.length.changed_from(self.kind.initial_length())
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

    fn handle_frame(&self) -> Option<(DVec3, DVec3)> {
        self.edges.iter().rev().find_map(|edge| {
            let SelectedEdge::Viewport { hit, pose, .. } = edge else {
                return None;
            };
            let (anchor, direction) = match (&hit.reference, &hit.shape) {
                (CadEdge::Planes { planes, .. }, StockEdgeShape::Line(endpoints)) => {
                    let [first, second] = endpoints.map(DVec3::from_array);
                    let [a, b] = planes.map(|plane| DVec3::from_array(plane.vector()));
                    (first.midpoint(second), a + b)
                }
                (CadEdge::Rim(side), StockEdgeShape::Rim { center, point, .. }) => {
                    let point = DVec3::from_array(*point);
                    let radial = (point - DVec3::from_array(*center)).normalize();
                    (point, DVec3::from_array(side.vector()) + radial)
                }
                _ => return None,
            };
            let rotation = DQuat::from_array(pose.rotation);
            let point = DVec3::from_array(pose.position) + rotation * anchor;
            Some((point, rotation * direction.normalize()))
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
        let picking = self.picking.is_some();
        let editable = source_current && !picking;
        let (label, drag_label) = self.kind.dimension();
        let (anchor, value, handling) = self.handle_frame().map_or((None, None, false), |frame| {
            let length = self
                .length
                .parse(&self.parameters)
                .ok()
                .map_or(self.kind.initial_length(), |n| n.metres());
            cad_canvas::length_handle(
                ui,
                editor,
                frame,
                &mut self.drag,
                cad_canvas::Control {
                    id: egui::Id::new("viewport-edge-size"),
                    label: drag_label,
                    value: length.max(1e-6),
                    range: 1e-6..=1e3,
                    enabled: editable && ui.is_enabled() && !egui::Popup::is_any_open(ui.ctx()),
                },
            )
        });
        if let Some(value) = value {
            self.length.set_metres(value);
            self.failure = None;
        }
        let mut cancel = false;
        let rect = cad_canvas::anchored(
            ui,
            editor,
            "viewport-edge-treatment",
            anchor,
            egui::vec2(260., 306.),
            |ui| {
                ui.strong(self.kind.title());
                if picking || self.edges.is_empty() {
                    cad_canvas::picking(
                        ui,
                        picking,
                        "Selecting edge…",
                        "Hover over an edge or rim. Click when it highlights.",
                    );
                }
                let treatment = ui
                    .add_enabled_ui(editable, |ui| {
                        if self.length.edit(ui, label, widgets::text_field::inline) {
                            self.failure = None;
                        }
                        self.treatment(ui)
                    })
                    .inner;
                ui.add_enabled_ui(editable, |ui| {
                    cad_canvas::options(ui, |ui| {
                        if !self.edges.is_empty() {
                            egui::CollapsingHeader::new(format!(
                                "Selected edges ({})",
                                self.edges.len()
                            ))
                            .show(ui, |ui| self.selected_edges(ui));
                        }
                        egui::CollapsingHeader::new("Select by Reference")
                            .show(ui, |ui| self.select_edges(ui));
                    })
                });
                let input = treatment
                    .filter(|_| editable && !self.edges.is_empty())
                    .map(|treatment| EdgeInput {
                        edges: self
                            .edges
                            .iter()
                            .map(|edge| edge.reference().clone())
                            .collect(),
                        treatment,
                        base_digest: self.base_digest(),
                    });
                self.latest
                    .refresh(ui, &mut self.preview, &mut self.failure, input, |input| {
                        cad_edit::prepare_solid(
                            editor,
                            owner,
                            solid,
                            input.base_digest,
                            vec![Edit::AddCadEdgeTreatment {
                                solid: solid.clone(),
                                feature: self.feature.clone(),
                                edges: input.edges.clone(),
                                treatment: input.treatment.clone(),
                            }],
                        )
                    });
                self.latest.status(ui, &self.preview);
                if self.preview.ready() {
                    super::cad_task::preview_swatch(
                        ui,
                        "Affected edges",
                        crate::viewport::CAD_AFFECTED_EDGE,
                    );
                }
                if !source_current {
                    ui.colored_label(
                        theme::WARNING.color(),
                        "Source changed. Reopen the tool to continue.",
                    );
                }
                let retry = match self.kind {
                    Kind::Fillet => "Reduce the radius or change the edges.",
                    Kind::Chamfer => "Reduce the distance or change the edges.",
                };
                cad_canvas::feedback(ui, &self.failure, retry);
                let (apply, discard) =
                    cad_canvas::actions(ui, self.kind.apply(), editable && self.preview.ready());
                if apply && !discard {
                    self.preview.apply();
                }
                cancel = discard;
            },
        );
        (rect, cancel, handling)
    }

    fn treatment(&self, ui: &mut egui::Ui) -> Option<CadEdgeTreatment> {
        let length = self.length.positive(ui, &self.parameters)?;
        Some(match self.kind {
            Kind::Fillet => CadEdgeTreatment::Fillet(length),
            Kind::Chamfer => CadEdgeTreatment::Chamfer(length),
        })
    }

    fn select_edges(&mut self, ui: &mut egui::Ui) {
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
            self.edges.push(SelectedEdge::Reference(edge));
            self.failure = None;
        }
    }

    fn selected_edges(&mut self, ui: &mut egui::Ui) {
        if self.edges.is_empty() {
            ui.weak("No edges selected");
            return;
        }
        ui.strong(match self.edges.len() {
            1 => "1 edge selected".into(),
            count => format!("{count} edges selected"),
        });
        let mut remove = None;
        egui::ScrollArea::vertical()
            .max_height(130.)
            .show(ui, |ui| {
                for (index, selected) in self.edges.iter().enumerate() {
                    let edge = selected.reference();
                    ui.push_id(index, |ui| {
                        ui.horizontal(|ui| {
                            let name = format!("Edge {} · {}", index + 1, reference_label(edge));
                            ui.label(name)
                                .on_hover_text(reference_detail(ui.ctx(), edge));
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
                        "No selectable base edge here. Move the pointer until an edge or rim highlights."
                            .into(),
                    ));
                }
                Err(error) => self.failure = Some(cad_edit::PreviewError::Action(error)),
            }
            self.picking = None;
        }
        match self.preview.poll(editor, owner, revision) {
            Ok(applied) => applied,
            Err(error) => {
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

pub(super) fn planes_label([first, second]: [Axis; 2]) -> String {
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
        assert!(matches!(
            task.edges[0].reference(),
            CadEdge::Planes { at: Some(0.02), .. }
        ));
        assert_eq!(task.visible_segments().count(), 1);
    }

    #[test]
    #[ignore = "requires the Open Cascade worker"]
    fn exact_preview_keeps_source_clean_until_apply_and_cancel_restores_stock() {
        use crate::ui_qualification::{click, context, frame};
        use std::{
            thread,
            time::{Duration, Instant},
        };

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
        click(&ctx, &mut editor, "Cancel");
        assert!(crate::construction::cad_modifier_preview(&editor).is_none());
        assert_eq!(editor.document().unwrap().digest(), original.digest());
        preview(&mut editor);
        click(&ctx, &mut editor, "Add Fillet");
        frame(&ctx, &mut editor, vec![]);
        assert!(crate::construction::cad_modifier_preview(&editor).is_none());
        assert_ne!(editor.document().unwrap().digest(), original.digest());
        assert!(editor.session.as_ref().unwrap().has_undo());
    }
}
