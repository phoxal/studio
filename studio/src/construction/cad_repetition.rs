//! Build and review exact copies of an existing hole or Boolean sketch feature.

mod canvas;

use std::{collections::BTreeMap, path::Path};

use bevy::math::{DQuat, DVec3};
use phoxal::model::identity::{ObjectId, SourceDigest};

use super::cad_edit::{LengthDisplayUnit, LengthInput};
use super::{Editor, Fields, cad_edit, cad_task, cad_timeline, egui, theme, widgets};
use crate::{
    assets::step::{PickHit, PickKind},
    source::{
        CadAngle, CadAxis, CadDirection, CadFeature, CadGeometry, CadLength, CadMirrorPlane,
        CadOperation, CadPatternAxis, CadPatternDirection, CadPlane, CadRepetition, Pose,
    },
    ui::quantity,
};

const INITIAL_SPACING: f64 = 0.02;
const INITIAL_OFFSET: f64 = 0.;
const INITIAL_ANGLE: f64 = 360.;
const INITIAL_COUNT: f64 = CadRepetition::MIN_COUNT as f64;
const COUNT: &str = "cad-pattern-count";
const SECOND_COUNT: &str = "cad-pattern-second-count";
const ANGLE: &str = "cad-pattern-angle";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Mirror,
    Linear,
    Circular,
}

pub(super) fn edit_label(feature: &CadFeature) -> Option<&'static str> {
    match &feature.operation {
        CadOperation::Repeat { placement, .. } if !feature.suppressed => {
            Some(if matches!(placement, CadRepetition::Mirror { .. }) {
                "Edit Mirror"
            } else {
                "Edit Pattern"
            })
        }
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Source,
    MirrorPlane,
    FirstDirection,
    SecondDirection,
    RotationAxis,
}

impl Target {
    fn prompt(self) -> &'static str {
        match self {
            Self::Source => "Pick an original hole or sketch feature face or rim.",
            Self::MirrorPlane => "Pick the interior of a planar face.",
            Self::FirstDirection | Self::SecondDirection => "Pick a straight edge.",
            Self::RotationAxis => "Pick a straight or circular edge, or a cylindrical face.",
        }
    }

    fn kinds(self) -> (PickKind, Option<PickKind>) {
        match self {
            Self::Source => (PickKind::Bore, None),
            Self::MirrorPlane => (PickKind::PlanarFace, None),
            Self::FirstDirection | Self::SecondDirection => (PickKind::Edge, None),
            Self::RotationAxis => (PickKind::Edge, Some(PickKind::FaceAxis)),
        }
    }
}

struct Picked {
    label: String,
    point: [f64; 3],
    direction: [f64; 3],
}

struct Reference<T> {
    value: T,
    picked: Option<Picked>,
}

impl<T> Reference<T> {
    fn origin(value: T) -> Self {
        Self {
            value,
            picked: None,
        }
    }

    fn pick(&mut self, value: T, picked: Picked) {
        *self = Self {
            value,
            picked: Some(picked),
        };
    }

    fn label(&self, shortcut: impl FnOnce(&T) -> &'static str) -> &str {
        self.picked
            .as_ref()
            .map_or_else(|| shortcut(&self.value), |picked| &picked.label)
    }
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Mirror => "Mirror",
            Self::Linear | Self::Circular => "Pattern",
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
    original: Option<CadRepetition>,
    sources: Vec<Source>,
    source: Option<usize>,
    initial_source: Option<usize>,
    picking: Option<Target>,
    viewport_pick: Option<ViewportPick>,
    pick_feedback: Option<String>,
    kind: Kind,
    mirror_plane: Reference<CadMirrorPlane>,
    mirror_offset: LengthInput,
    linear_axis: Reference<CadPatternAxis>,
    circular_axis: Reference<CadPatternAxis>,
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
    handles: canvas::Handles,
}

struct Source {
    id: ObjectId,
    label: String,
    geometry: SourceGeometry,
}

enum SourceGeometry {
    Hole(HoleReference),
    Sweep(canvas::Footprint),
}

struct HoleReference {
    center: [f64; 2],
    side: crate::model::Axis,
    radius: f64,
}

struct ViewportPick {
    revision: SourceDigest,
    job: ViewportJob,
}

enum ViewportJob {
    Source(crate::preparation::Job<Option<ObjectId>>),
    Placement {
        job: crate::preparation::Job<Option<PickHit>>,
        target: Target,
        geometry: PickGeometry,
    },
}

#[derive(Clone)]
struct PickGeometry {
    destination: Pose,
    name: String,
}

struct DirectionDraft {
    axis: Reference<CadPatternAxis>,
    count: f64,
    spacing: LengthInput,
    fields: Fields,
}

impl DirectionDraft {
    fn new(first: CadPatternAxis, unit: LengthDisplayUnit) -> Self {
        Self {
            axis: Reference::origin(if first.parallel_to(principal(CadAxis::Y)) {
                principal(CadAxis::X)
            } else {
                principal(CadAxis::Y)
            }),
            count: INITIAL_COUNT,
            spacing: LengthInput::new(INITIAL_SPACING, unit),
            fields: Fields::default(),
        }
    }

    fn show(
        &mut self,
        ui: &mut egui::Ui,
        first: CadPatternAxis,
        parameters: &BTreeMap<String, f64>,
    ) -> (Option<CadPatternDirection>, bool) {
        let before = self.count;
        self.fields.valid = true;
        let (spacing, edited) = ui.columns(2, |ui| {
            self.count = show_count(
                &mut self.fields,
                &mut ui[0],
                SECOND_COUNT,
                "Second count",
                self.count,
            );
            let edited = self
                .spacing
                .edit(&mut ui[1], "Spacing 2", widgets::text_field::labeled);
            let spacing = self.spacing.signed(&mut ui[1], parameters, 1e-6);
            (spacing, edited)
        });
        (
            spacing
                .filter(|_| self.fields.all_valid() && !self.axis.value.parallel_to(first))
                .map(|spacing| CadPatternDirection {
                    axis: self.axis.value,
                    count: self.count as u8,
                    spacing,
                }),
            before != self.count || edited,
        )
    }
}

impl Task {
    pub(super) fn new(
        cad: &CadGeometry,
        parameters: BTreeMap<String, f64>,
        labels: BTreeMap<&str, &str>,
        mirror: bool,
        unit: LengthDisplayUnit,
    ) -> Self {
        let feature = cad_edit::next_feature(cad, if mirror { "mirror" } else { "pattern" });
        let kind = if mirror { Kind::Mirror } else { Kind::Linear };
        Self::with_placement(cad, feature, parameters, labels, kind, unit)
    }

    fn with_placement(
        cad: &CadGeometry,
        feature: ObjectId,
        parameters: BTreeMap<String, f64>,
        labels: BTreeMap<&str, &str>,
        kind: Kind,
        unit: LengthDisplayUnit,
    ) -> Self {
        let sources = cad
            .active_features()
            .take_while(|entry| entry.id() != &feature)
            .filter_map(|feature| {
                let geometry = match &feature.operation {
                    CadOperation::Hole {
                        center,
                        side,
                        diameter,
                        ..
                    } => SourceGeometry::Hole(HoleReference {
                        center: center.metres(),
                        side: *side,
                        radius: diameter.metres() * 0.5,
                    }),
                    CadOperation::Sweep { sweep, .. } => {
                        SourceGeometry::Sweep(canvas::sweep_footprint(sweep))
                    }
                    _ => return None,
                };
                let kind = cad_timeline::feature_kind(&feature.operation);
                let name = labels
                    .get(feature.id.as_str())
                    .map_or(feature.id.as_str(), |name| *name);
                let label = match geometry {
                    SourceGeometry::Hole(_) => format!("{kind} · {name}"),
                    SourceGeometry::Sweep(_) => format!("{name} · {kind}"),
                };
                Some(Source {
                    id: feature.id.clone(),
                    label,
                    geometry,
                })
            })
            .collect();
        Self {
            feature,
            original: None,
            sources,
            source: None,
            initial_source: None,
            picking: Some(Target::Source),
            viewport_pick: None,
            pick_feedback: None,
            kind,
            mirror_plane: Reference::origin(CadMirrorPlane::Principal(CadPlane::Yz)),
            mirror_offset: LengthInput::new(INITIAL_OFFSET, unit),
            linear_axis: Reference::origin(principal(CadAxis::X)),
            circular_axis: Reference::origin(principal(CadAxis::Z)),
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
            handles: canvas::Handles::default(),
        }
    }

    pub(super) fn edit(
        cad: &CadGeometry,
        feature: &ObjectId,
        source: &ObjectId,
        placement: &CadRepetition,
        parameters: BTreeMap<String, f64>,
        labels: BTreeMap<&str, &str>,
        unit: LengthDisplayUnit,
    ) -> Self {
        let kind = match placement {
            CadRepetition::Mirror { .. } => Kind::Mirror,
            CadRepetition::Linear { .. } => Kind::Linear,
            CadRepetition::Circular { .. } => Kind::Circular,
        };
        let mut task = Self::with_placement(cad, feature.clone(), parameters, labels, kind, unit);
        task.preselect(source);
        let input = |length| LengthInput::from_source(length, unit, &task.parameters);
        match placement {
            CadRepetition::Mirror { plane, offset } => {
                task.mirror_plane = Reference::origin(*plane);
                task.mirror_offset = input(offset);
            }
            CadRepetition::Linear {
                axis,
                count,
                spacing,
                second,
            } => {
                task.linear_axis = Reference::origin(*axis);
                task.count = f64::from(*count);
                task.spacing = input(spacing);
                task.second = second.as_ref().map(|second| DirectionDraft {
                    axis: Reference::origin(second.axis),
                    count: f64::from(second.count),
                    spacing: input(&second.spacing),
                    fields: Fields::default(),
                });
            }
            CadRepetition::Circular {
                axis,
                count,
                center,
                angle,
            } => {
                task.circular_axis = Reference::origin(*axis);
                task.count = f64::from(*count);
                task.center = *center;
                task.angle = degrees(angle);
            }
        }
        task.original = Some(placement.clone());
        task
    }

    pub(super) fn preselect(&mut self, feature: &ObjectId) {
        if let Some(index) = self.sources.iter().position(|source| &source.id == feature) {
            self.select_source(index);
            self.initial_source = Some(index);
        }
    }

    fn select_source(&mut self, index: usize) {
        self.source = Some(index);
        self.picking = None;
        self.viewport_pick = None;
        self.pick_feedback = None;
        self.feedback = None;
    }

    fn can_pick_source(&self) -> bool {
        self.picking == Some(Target::Source) && self.viewport_pick.is_none()
    }

    pub(super) fn pick_source(
        &mut self,
        editor: &Editor,
        selection: Result<crate::viewport::StockSelection, String>,
    ) {
        if !self.can_pick_source() {
            return;
        }
        match editor.authoring_digest().and_then(|revision| {
            let job = selection?.repeat_source(editor)?;
            Ok(ViewportPick {
                revision,
                job: ViewportJob::Source(job),
            })
        }) {
            Ok(pick) => {
                self.viewport_pick = Some(pick);
                self.pick_feedback = None;
            }
            Err(error) => self.pick_feedback = Some(error),
        }
    }

    pub(super) fn pick_viewport(&mut self, editor: &Editor, solid: &ObjectId, cursor: egui::Pos2) {
        let Some(target) = self.picking.filter(|_| self.viewport_pick.is_none()) else {
            return;
        };
        let address = crate::assembly::Address {
            scope: editor.occurrence.clone(),
            object: solid.clone(),
        };
        if target == Target::Source {
            self.pick_source(
                editor,
                crate::viewport::StockSelection::capture_feature(editor, &address, cursor),
            );
            return;
        }
        let capture = || {
            let revision = editor.authoring_digest()?;
            let hit = crate::viewport::surface(editor, cursor)
                .ok_or_else(|| target.prompt().to_owned())?;
            let destination = crate::viewport::bodies(editor)
                .into_iter()
                .find(|body| body.address == address)
                .ok_or("The pattern Solid is unavailable.")?
                .pose;
            let name = editor.document().map_or_else(
                || hit.body.object.to_string(),
                |doc| doc.object_name(&hit.body.object),
            );
            let (kind, fallback) = target.kinds();
            let job = crate::viewport::pick_exact_reference(editor, &hit, cursor, kind, fallback)?;
            Ok::<_, String>(ViewportPick {
                revision,
                job: ViewportJob::Placement {
                    job,
                    target,
                    geometry: PickGeometry { destination, name },
                },
            })
        };
        match capture() {
            Ok(pick) => {
                self.viewport_pick = Some(pick);
                self.pick_feedback = None;
            }
            Err(error) => self.pick_feedback = Some(error),
        }
    }

    pub(super) fn viewport(
        &mut self,
        ui: &mut egui::Ui,
        editor: &Editor,
        solid: &ObjectId,
        allowed: bool,
    ) -> bool {
        if self.picking.is_some() || self.viewport_pick.is_some() {
            self.handles = canvas::Handles::default();
            return false;
        }
        canvas::show(ui, editor, solid, self, allowed)
    }

    fn apply_placement_pick(
        &mut self,
        target: Target,
        geometry: PickGeometry,
        hit: Option<PickHit>,
    ) -> Result<(), String> {
        let (point, direction, label) = match (target, hit) {
            (
                Target::MirrorPlane,
                Some(PickHit::Face {
                    surface,
                    point_m,
                    normal: Some(normal),
                    ..
                }),
            ) if surface == "plane" => (point_m, normal, "Planar face"),
            (
                Target::FirstDirection | Target::SecondDirection | Target::RotationAxis,
                Some(PickHit::Edge {
                    curve,
                    point_m,
                    axis: Some(axis),
                    ..
                }),
            ) if curve == "line" => (point_m, axis.direction, "Straight edge"),
            (
                Target::RotationAxis,
                Some(PickHit::Edge {
                    curve,
                    axis: Some(axis),
                    ..
                }),
            ) if curve == "circle" => (axis.origin_m, axis.direction, "Circular edge"),
            (
                Target::RotationAxis,
                Some(PickHit::Face {
                    surface,
                    axis: Some(axis),
                    ..
                }),
            ) if surface == "cylinder" => (axis.origin_m, axis.direction, "Cylindrical face"),
            _ => return Err(target.prompt().into()),
        };
        let position = DVec3::from_array(geometry.destination.position);
        let inverse = DQuat::from_array(geometry.destination.rotation).conjugate();
        let local = CadDirection::new((inverse * DVec3::from_array(direction)).to_array())
            .ok_or_else(|| target.prompt().to_owned())?;
        let local_point = inverse * (DVec3::from_array(point) - position);
        let axis = CadPatternAxis::Custom(local);
        let picked = Picked {
            label: format!("{label} · {}", geometry.name),
            point,
            direction,
        };
        match target {
            Target::Source => unreachable!(),
            Target::MirrorPlane => {
                let distance_m = local_point.dot(DVec3::from_array(local.vector()));
                if !(-1e3..=1e3).contains(&distance_m) {
                    return Err("The mirror plane is outside the supported range.".into());
                }
                self.mirror_plane.pick(
                    CadMirrorPlane::Face {
                        normal: local,
                        distance_m,
                    },
                    picked,
                );
            }
            Target::FirstDirection => {
                if self
                    .second
                    .as_ref()
                    .is_some_and(|second| second.axis.value.parallel_to(axis))
                {
                    return Err("Pick a direction that is not parallel to the second.".into());
                }
                self.linear_axis.pick(axis, picked);
            }
            Target::SecondDirection => {
                if self.linear_axis.value.parallel_to(axis) {
                    return Err("Pick a direction that is not parallel to the first.".into());
                }
                let second = self
                    .second
                    .as_mut()
                    .ok_or("Enable the second direction before picking its edge.")?;
                second.axis.pick(axis, picked);
            }
            Target::RotationAxis => {
                if local_point.abs().max_element() > 1e3 {
                    return Err("The rotation center is outside the supported range.".into());
                }
                self.circular_axis.pick(axis, picked);
                self.center = local_point.to_array();
                self.fields = Fields::default();
            }
        }
        self.picking = None;
        self.pick_feedback = None;
        self.feedback = None;
        Ok(())
    }

    pub(super) fn label(&self) -> &'static str {
        self.kind.label()
    }

    pub(super) fn title(&self) -> &'static str {
        match (&self.original, self.kind) {
            (Some(_), Kind::Mirror) => "Edit Mirror",
            (Some(_), Kind::Linear) => "Edit Linear Pattern",
            (Some(_), Kind::Circular) => "Edit Circular Pattern",
            (None, _) => self.label(),
        }
    }

    pub(super) fn editing_feature(&self) -> Option<&ObjectId> {
        self.original.as_ref().map(|_| &self.feature)
    }

    pub(super) fn has_changes(&self) -> bool {
        if self.original.is_some() {
            let length = match self.kind {
                Kind::Mirror => self.mirror_offset.parse(&self.parameters).ok(),
                Kind::Linear => self.spacing.parse(&self.parameters).ok(),
                Kind::Circular => None,
            };
            let second = self.second.as_ref().and_then(|draft| {
                Some(CadPatternDirection {
                    axis: draft.axis.value,
                    count: draft.count as u8,
                    spacing: draft.spacing.parse(&self.parameters).ok()?,
                })
            });
            let placement = self.placement(length, second);
            return self.fields.has_changes()
                || self
                    .second
                    .as_ref()
                    .is_some_and(|draft| draft.fields.has_changes())
                || placement
                    .as_ref()
                    .is_some_and(|placement| self.is_changed(placement));
        }
        self.source != self.initial_source
            || self.kind == Kind::Circular
            || self.mirror_plane.picked.is_some()
            || self.mirror_plane.value != CadMirrorPlane::Principal(CadPlane::Yz)
            || self.mirror_offset.changed_from(INITIAL_OFFSET)
            || self.linear_axis.value != principal(CadAxis::X)
            || self.circular_axis.value != principal(CadAxis::Z)
            || self.spacing.changed_from(INITIAL_SPACING)
            || self.kind == Kind::Linear && self.second.is_some()
            || self.count != INITIAL_COUNT
            || self.center != [0.; 3]
            || self.angle != INITIAL_ANGLE
            || self.fields.has_changes()
    }

    fn is_changed(&self, placement: &CadRepetition) -> bool {
        self.original.as_ref() != Some(placement) || self.source != self.initial_source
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
            if !source_current {
                ui.colored_label(
                    theme::WARNING.color(),
                    format!("Source changed. Reopen {} to continue.", self.label()),
                );
            }
            let editable = source_current;
            ui.add_enabled_ui(editable, |ui| self.show_source(ui));
            ui.add_enabled_ui(editable, |ui| self.show_placement(ui));
            self.show_pick_feedback(ui);
            let placement = if self.source.is_none() {
                None
            } else {
                let (length, second) = ui
                    .add_enabled_ui(editable, |ui| {
                        let length = self.show_dimensions(ui);
                        (length, self.show_second_direction(ui))
                    })
                    .inner;
                self.placement(length, second)
            };
            let candidate = placement
                .filter(|placement| {
                    editable
                        && self.picking.is_none()
                        && self.viewport_pick.is_none()
                        && self.is_changed(placement)
                })
                .and_then(|placement| {
                    let source = self.sources.get(self.source?)?;
                    Some(cad_edit::PreviewInput::Repeat(
                        source.id.clone(),
                        placement,
                        self.original.is_some(),
                    ))
                });
            self.preview
                .update(ui, candidate, &mut self.feedback, |input| {
                    cad_edit::prepare_solid(
                        editor,
                        owner,
                        solid,
                        None,
                        vec![input.edit(solid, &self.feature)],
                    )
                });
            let grid = self.kind == Kind::Linear && self.second.is_some();
            if grid && std::mem::take(&mut self.reveal_feedback) {
                ui.scroll_to_cursor(Some(egui::Align::Min));
            }
            self.show_feedback(ui);
            if let Some(cad_edit::PreviewError::Build(diagnostic)) = &self.feedback {
                widgets::diagnostics::disclosure(ui, "Details", &diagnostic.message);
            }
        });
        let actions = self.preview.actions(
            ui,
            if self.original.is_some() {
                "Apply"
            } else {
                self.kind.apply_label()
            },
        );

        if actions.accept {
            self.preview.apply();
        }
        actions.cancel
    }

    fn show_feedback(&self, ui: &mut egui::Ui) {
        match &self.feedback {
            Some(cad_edit::PreviewError::Action(message)) => {
                ui.colored_label(theme::ERROR.color(), message);
            }
            Some(cad_edit::PreviewError::Build(diagnostic)) => {
                let message = cad_edit::feature_reason(&diagnostic.message, &self.feature)
                    .map_or_else(
                        || "Could not build the exact preview.".to_owned(),
                        |reason| {
                            if self.kind == Kind::Mirror {
                                return "The copy does not fit. Try a different plane or offset."
                                    .into();
                            }
                            let position = reason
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

    fn show_source(&mut self, ui: &mut egui::Ui) {
        let selected = self.source.map(|index| self.sources[index].label.as_str());
        let mut chosen = self.source;
        ui.horizontal_wrapped(|ui| {
            ui.label("Source");
            if cad_task::selection_button(
                ui,
                selected.unwrap_or("Pick a feature"),
                self.viewport_pick.is_none(),
                self.picking == Some(Target::Source),
            ) {
                self.picking = Some(Target::Source);
                self.pick_feedback = None;
            }
            let history = widgets::button::action(
                ui,
                "History",
                widgets::Action::Ordinary,
                !self.sources.is_empty(),
            )
            .on_hover_text("Choose the source feature from CAD history.");
            widgets::submenu::popup(&history, |ui| {
                for (index, source) in self.sources.iter().enumerate() {
                    widgets::form::menu_choice(ui, &mut chosen, Some(index), &source.label);
                }
            });
        });
        if chosen != self.source
            && let Some(index) = chosen
        {
            self.select_source(index);
        }
    }

    fn show_pick_feedback(&self, ui: &mut egui::Ui) {
        if self.viewport_pick.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Checking geometry…");
            });
            ui.ctx().request_repaint();
        } else if let Some(message) = &self.pick_feedback {
            ui.colored_label(theme::WARNING.color(), message);
        } else if let Some(target) = self.picking.filter(|target| *target != Target::Source) {
            ui.weak(target.prompt());
        }
    }

    fn show_placement(&mut self, ui: &mut egui::Ui) {
        let previous = self.kind;
        if self.original.is_none() && self.kind != Kind::Mirror {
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
        if previous != self.kind {
            self.fields = Fields::default();
            self.feedback = None;
            self.viewport_pick = None;
            self.pick_feedback = None;
            self.picking = self.source.is_none().then_some(Target::Source);
        }
        let before = (
            self.mirror_plane.value,
            self.linear_axis.value,
            self.circular_axis.value,
            self.second.as_ref().map(|second| second.axis.value),
            self.center,
        );
        let pending = self.viewport_pick.is_some();
        let changed = match self.kind {
            Kind::Mirror => reference_row(
                ui,
                ("Mirror plane", Target::MirrorPlane),
                &mut self.mirror_plane,
                &mut self.picking,
                pending,
                mirror_plane_label,
                [CadPlane::Xy, CadPlane::Xz, CadPlane::Yz].map(CadMirrorPlane::Principal),
            ),
            Kind::Linear => {
                self.show_direction_toggle(ui);
                let first = reference_row(
                    ui,
                    (
                        if self.second.is_some() {
                            "First direction"
                        } else {
                            "Direction"
                        },
                        Target::FirstDirection,
                    ),
                    &mut self.linear_axis,
                    &mut self.picking,
                    pending,
                    pattern_axis_label,
                    origin_axes(self.second.as_ref().map(|second| second.axis.value)),
                );
                let second = self.second.as_mut().is_some_and(|second| {
                    reference_row(
                        ui,
                        ("Second direction", Target::SecondDirection),
                        &mut second.axis,
                        &mut self.picking,
                        pending,
                        pattern_axis_label,
                        origin_axes(Some(self.linear_axis.value)),
                    )
                });
                first || second
            }
            Kind::Circular => reference_row(
                ui,
                ("Rotation axis", Target::RotationAxis),
                &mut self.circular_axis,
                &mut self.picking,
                pending,
                rotation_axis_label,
                origin_axes(None),
            ),
        };
        if changed {
            self.pick_feedback = None;
        }
        if self.kind == Kind::Circular
            && matches!(before.2, CadPatternAxis::Custom(_))
            && matches!(self.circular_axis.value, CadPatternAxis::Principal(_))
        {
            self.center = [0.; 3];
            self.fields = Fields::default();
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
                self.mirror_plane.value,
                self.linear_axis.value,
                self.circular_axis.value,
                self.second.as_ref().map(|second| second.axis.value),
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
                self.second = enabled
                    .then(|| DirectionDraft::new(self.linear_axis.value, self.spacing.unit()));
                if !enabled && self.picking == Some(Target::SecondDirection) {
                    self.picking = None;
                    self.viewport_pick = None;
                    self.pick_feedback = None;
                }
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
        let (direction, changed) = second.show(ui, self.linear_axis.value, &self.parameters);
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
        let before = (self.count, self.angle);
        let mut length = None;
        let second = self.second.as_ref().filter(|_| self.kind == Kind::Linear);
        ui.columns(2, |ui| {
            let label = if second.is_some() {
                "First count"
            } else {
                "Total count"
            };
            self.count = show_count(&mut self.fields, &mut ui[0], COUNT, label, self.count);
            let dimension = &mut ui[1];
            if self.kind == Kind::Linear {
                let label = if second.is_some() {
                    "Spacing 1"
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
                self.angle = show_angle(&mut self.fields, dimension, "Sweep angle", self.angle);
                if CadAngle::literal_signed_degrees(self.angle).is_none() && self.fields.valid {
                    dimension
                        .colored_label(theme::ERROR.color(), "Use a nonzero angle up to 360°.");
                }
            }
        });
        if before != (self.count, self.angle) {
            self.feedback = None;
        }
        length
    }

    fn placement(
        &self,
        length: Option<CadLength>,
        mut second: Option<CadPatternDirection>,
    ) -> Option<CadRepetition> {
        if !self.fields.all_valid() || !self.fields.valid {
            return None;
        }
        let count = self.count as u8;
        let preserve = |original: &CadLength, input: &LengthInput, evaluated: CadLength| {
            if *input == LengthInput::from_source(original, input.unit(), &self.parameters) {
                original.clone()
            } else {
                evaluated
            }
        };
        Some(match self.kind {
            Kind::Mirror => CadRepetition::Mirror {
                plane: self.mirror_plane.value,
                offset: match &self.original {
                    Some(CadRepetition::Mirror { offset, .. }) => {
                        preserve(offset, &self.mirror_offset, length?)
                    }
                    _ => length?,
                },
            },
            Kind::Linear => {
                if self.second.is_some() && second.is_none() {
                    return None;
                }
                let mut spacing = length?;
                if let Some(CadRepetition::Linear {
                    spacing: original,
                    second: original_second,
                    ..
                }) = &self.original
                {
                    spacing = preserve(original, &self.spacing, spacing);
                    if let (Some(original), Some(draft), Some(direction)) =
                        (original_second, &self.second, &mut second)
                    {
                        direction.spacing =
                            preserve(&original.spacing, &draft.spacing, direction.spacing.clone());
                    }
                }
                CadRepetition::Linear {
                    axis: self.linear_axis.value,
                    count,
                    spacing,
                    second,
                }
            }
            Kind::Circular => CadRepetition::Circular {
                axis: self.circular_axis.value,
                count,
                center: self.center,
                angle: match &self.original {
                    Some(CadRepetition::Circular { angle, .. }) if degrees(angle) == self.angle => {
                        angle.clone()
                    }
                    _ => CadAngle::literal_signed_degrees(self.angle)?,
                },
            },
        })
    }

    fn poll_viewport(&mut self, editor: &Editor) {
        let Some(mut pick) = self.viewport_pick.take() else {
            return;
        };
        let revision = pick.revision;
        let current = || {
            (editor.authoring_digest().as_ref() == Ok(&revision))
                .then_some(())
                .ok_or_else(|| "Geometry changed. Pick the reference again.".to_owned())
        };
        let result = match &mut pick.job {
            ViewportJob::Source(job) => job.poll().map(|result| {
                let feature = current().and(result)?;
                let index = feature
                    .and_then(|id| self.sources.iter().position(|source| source.id == id))
                    .ok_or_else(|| Target::Source.prompt().to_owned())?;
                self.select_source(index);
                Ok(())
            }),
            ViewportJob::Placement {
                job,
                target,
                geometry,
            } => job.poll().map(|result| {
                let hit = current().and(result)?;
                self.apply_placement_pick(*target, geometry.clone(), hit)
            }),
        };
        match result {
            None => self.viewport_pick = Some(pick),
            Some(Err(error)) => self.pick_feedback = Some(error),
            Some(Ok(())) => {}
        }
    }

    pub(super) fn poll(
        &mut self,
        editor: &mut Editor,
        owner: &Path,
        revision: SourceDigest,
    ) -> bool {
        self.poll_viewport(editor);
        match self.preview.poll(editor, owner, revision) {
            Ok(applied) => applied,
            Err(error) => {
                self.feedback = Some(error);
                self.reveal_feedback = true;
                false
            }
        }
    }

    pub(super) fn face_marker(&self) -> Option<([f64; 3], [f64; 3])> {
        self.mirror_plane
            .picked
            .as_ref()
            .map(|picked| (picked.point, picked.direction))
    }

    pub(super) fn axis_markers(&self) -> [Option<([f64; 3], [f64; 3])>; 2] {
        let marker = |axis: &Reference<CadPatternAxis>| {
            axis.picked
                .as_ref()
                .map(|picked| (picked.point, picked.direction))
        };
        match self.kind {
            Kind::Mirror => [None, None],
            Kind::Linear => [
                marker(&self.linear_axis),
                self.second.as_ref().and_then(|second| marker(&second.axis)),
            ],
            Kind::Circular => [marker(&self.circular_axis), None],
        }
    }
}

fn principal(axis: CadAxis) -> CadPatternAxis {
    CadPatternAxis::Principal(axis)
}

fn degrees(angle: &CadAngle) -> f64 {
    angle.radians().to_degrees().clamp(-360., 360.)
}

fn origin_axes(exclude: Option<CadPatternAxis>) -> impl Iterator<Item = CadPatternAxis> {
    [CadAxis::X, CadAxis::Y, CadAxis::Z]
        .into_iter()
        .map(principal)
        .filter(move |axis| exclude.is_none_or(|other| !axis.parallel_to(other)))
}

fn reference_row<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    (label, target): (&str, Target),
    reference: &mut Reference<T>,
    picking: &mut Option<Target>,
    pending: bool,
    shortcut: fn(&T) -> &'static str,
    choices: impl IntoIterator<Item = T>,
) -> bool {
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        let mut changed = cad_task::selection_button(
            ui,
            reference.label(shortcut),
            !pending,
            *picking == Some(target),
        );
        if changed {
            *picking = Some(target);
        }
        ui.add_enabled_ui(!pending, |ui| {
            egui::ComboBox::from_id_salt(label)
                .selected_text("Origin")
                .width(64.)
                .show_ui(ui, |ui| {
                    for candidate in choices {
                        if ui
                            .selectable_label(reference.value == candidate, shortcut(&candidate))
                            .clicked()
                        {
                            *reference = Reference::origin(candidate);
                            *picking = None;
                            changed = true;
                        }
                    }
                });
        });
        changed
    })
    .inner
}

fn show_angle(fields: &mut Fields, ui: &mut egui::Ui, label: &str, angle: f64) -> f64 {
    fields.number_with_spec(ui, ANGLE, label, angle, ("deg", 1.), |spec| {
        spec.hard_range = Some(-360.0..=360.);
        spec.trim_trailing_zeros = true;
    })
}

fn show_count(fields: &mut Fields, ui: &mut egui::Ui, key: &str, label: &str, count: f64) -> f64 {
    fields.number_with_spec(ui, key, label, count, ("", 1.), |spec| {
        spec.integer = true;
        spec.precision = 0;
        spec.step = 1.;
        spec.scrub_points_per_step = 8.;
        spec.hard_range =
            Some(f64::from(CadRepetition::MIN_COUNT)..=f64::from(CadRepetition::MAX_COUNT));
    })
}

fn mirror_plane_label(plane: &CadMirrorPlane) -> &'static str {
    match plane {
        CadMirrorPlane::Principal(CadPlane::Xy) => "XY plane",
        CadMirrorPlane::Principal(CadPlane::Xz) => "XZ plane",
        CadMirrorPlane::Principal(CadPlane::Yz) => "YZ plane",
        CadMirrorPlane::Face { .. } => "Saved plane",
    }
}

fn pattern_axis_label(axis: &CadPatternAxis) -> &'static str {
    match axis {
        CadPatternAxis::Principal(CadAxis::X) => "X",
        CadPatternAxis::Principal(CadAxis::Y) => "Y",
        CadPatternAxis::Principal(CadAxis::Z) => "Z",
        CadPatternAxis::Custom(_) => "Saved direction",
    }
}

fn rotation_axis_label(axis: &CadPatternAxis) -> &'static str {
    match axis {
        CadPatternAxis::Custom(_) => "Saved axis",
        principal => pattern_axis_label(principal),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        source::{CadOperation, Definition, Edit, Geometry},
        ui_qualification::{click, context, frame},
    };
    use std::time::Duration;

    #[test]
    fn editing_saved_repetitions_preserves_authored_values_and_history() {
        let document = crate::source::SourceDocument::parse(
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
  <solid id="deck" geometry="cad"><cad>
    <parameter name="pitch" value="14 mm"/>
    <box id="stock" size="0.18 0.1 0.006"/>
    <hole id="mount" center="-0.06 -0.02" diameter="5 mm" depth="through"/>
    <linear_pattern id="row" label="Mount grid" feature="mount" axis="x" count="2" spacing="pitch"
        second_axis="y" second_count="2" second_spacing="12 mm"/> <!-- Keep this note. -->
    <mirror id="copy" feature="mount" plane="1 0 0" plane_distance="3 mm" offset="2 mm"/>
    <circular_pattern id="ring" feature="mount" axis="0 0 -1" count="3" center="-0.02 0 0" angle="-pi rad"/>
    <hole id="pilot" center="0 0.02" diameter="4 mm" depth="through"/>
  </cad></solid>
</component>"#,
        )
        .unwrap();
        assert!(document.is_valid(), "{:?}", document.issues());
        let Definition::Assembly(component) = document.definition() else {
            panic!("expected Component");
        };
        let solid = &component.solids[0];
        let Geometry::Cad(cad) = &solid.geometry else {
            panic!("expected CAD");
        };
        let mut edited = document.clone();
        for feature in &cad.features[1..4] {
            let CadOperation::Repeat { source, placement } = &feature.operation else {
                panic!("expected saved repetition");
            };
            let mut task = Task::edit(
                cad,
                feature.id(),
                source,
                placement,
                BTreeMap::from([("pitch".into(), 0.014)]),
                document.cad_feature_labels(&solid.id).collect(),
                LengthDisplayUnit::Millimetres,
            );
            assert_eq!(task.sources.len(), 1);
            assert_eq!(task.sources[task.source.unwrap()].id, *source);
            task.fields.valid = true;
            assert!(!task.has_changes());
            let changed = match placement {
                CadRepetition::Linear { .. } => {
                    task.second = None;
                    task.placement(task.spacing.parse(&task.parameters).ok(), None)
                }
                CadRepetition::Mirror { .. } => {
                    task.mirror_plane = Reference::origin(CadMirrorPlane::Principal(CadPlane::Xy));
                    task.placement(task.mirror_offset.parse(&task.parameters).ok(), None)
                }
                CadRepetition::Circular { .. } => {
                    task.count = 4.;
                    task.placement(None, None)
                }
            }
            .unwrap();
            assert!(task.has_changes());
            edited = edited
                .apply(&Edit::SetCadRepetition {
                    solid: solid.id.clone(),
                    feature: feature.id.clone(),
                    source: source.clone(),
                    placement: changed,
                })
                .unwrap();
        }
        let source = edited.syntax().source();
        assert!(source.contains("<!-- Keep this note. -->"));
        assert!(source.contains("label=\"Mount grid\""));
        assert!(source.contains("spacing=\"pitch\""));
        assert!(source.contains("center=\"-0.02 0 0\" angle=\"-pi rad\""));
        assert!(!source.contains("second_axis") && !source.contains("plane_distance"));
        let Definition::Assembly(component) = edited.definition() else {
            panic!("expected Component");
        };
        let Geometry::Cad(geometry) = &component.solids[0].geometry else {
            panic!("expected CAD");
        };
        assert!(
            geometry
                .features
                .iter()
                .map(CadFeature::id)
                .eq(cad.features.iter().map(CadFeature::id))
        );
    }

    #[test]
    fn pattern_guide_follows_the_selected_cut_profile() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(
            &path,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Plate">
  <sketch id="blank" plane="xy"><profile id="outline"><rectangle width="160 mm" height="100 mm"/></profile></sketch>
  <sketch id="cuts" plane="xy" offset="8 mm">
    <profile id="left"><circle x="-46 mm" y="-24 mm" diameter="6 mm"/></profile>
    <profile id="right"><rectangle x="34 mm" y="-23 mm" width="10 mm" height="6 mm"/></profile>
  </sketch>
  <solid id="deck" geometry="cad"><cad>
    <extrude id="stock" sketch="blank" profile="outline" depth="8 mm"/>
    <extrude id="round" sketch="cuts" profile="left" depth="-8 mm" mode="cut"/>
    <extrude id="slot" sketch="cuts" profile="right" depth="-8 mm" mode="cut"/>
  </cad></solid>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        editor.view.distance = 0.4;
        let ctx = context();
        let [left, right] = ["Extrusion · cut · round", "Extrusion · cut · slot"].map(|source| {
            click(&ctx, &mut editor, source);
            click(&ctx, &mut editor, "Create");
            click(&ctx, &mut editor, "Pattern");
            let labels = frame(&ctx, &mut editor, vec![]);
            let handle = labels["Drag spacing"];
            click(&ctx, &mut editor, "Cancel");
            handle
        });
        assert!(right.x - left.x > 100., "{left:?} {right:?}");
    }

    #[test]
    fn saved_mirror_offset_field_clears_the_projected_plate() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(
            &path,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Plate">
  <solid id="deck" geometry="cad"><cad>
    <box id="stock" size="0.16 0.1 0.008"/>
    <hole id="pilot" label="Pilot bore" center="-0.03 0.02" diameter="4 mm" side="+Z" depth="through"/>
    <mirror id="copy" label="Pilot mirror" feature="pilot" plane="0.6 -0.8 0" plane_distance="6 mm" offset="2 mm"/>
  </cad></solid>
  <primary body="deck"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        let ctx = context();
        let solid = ObjectId::new("deck").unwrap();
        let feature = ObjectId::new("copy").unwrap();
        super::super::reveal_cad_feature(&mut editor, &solid, &feature).unwrap();
        click(&ctx, &mut editor, "Edit Mirror");
        let size = egui::vec2(1280., 720.);
        for orthographic in [false, true] {
            editor.view.orthographic = orthographic;
            editor.view.distance = 0.36;
            editor.view.pivot = [0.01, -0.01, 0.015];
            for _ in 0..3 {
                crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], size);
            }
            let plate = crate::viewport::projected_pose_bounds(
                &editor,
                crate::source::Pose::default(),
                ([-0.08, -0.05, -0.004], [0.08, 0.05, 0.004]),
            )
            .unwrap();
            let card = ctx
                .memory(|memory| memory.area_rect(egui::Id::new("mirror-offset-exact")))
                .unwrap();
            assert!(editor.canvas.contains_rect(card));
            assert!(!card.intersects(plate), "offset {card:?}, plate {plate:?}");
        }
    }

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
        click(&ctx, &mut editor, "Create");
        click(&ctx, &mut editor, "Pattern");
        let labels =
            crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], egui::vec2(1280., 720.));
        assert!(labels.contains_key("Pick a feature"));
        assert!((labels["Pick a feature"].y - labels["History"].y).abs() < 4.);
        click(&ctx, &mut editor, "Cancel");
        assert_eq!(editor.document().unwrap().digest(), revision);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        let scrub_count = |editor: &mut Editor, at: egui::Pos2| {
            let destination = at + egui::vec2(8., 0.);
            frame(
                &ctx,
                editor,
                vec![
                    egui::Event::PointerMoved(at),
                    button(at, true),
                    egui::Event::PointerMoved(destination),
                    button(destination, false),
                ],
            )
        };
        for finish in ["Cancel", "Add Pattern"] {
            click(&ctx, &mut editor, "Hole · mount");
            assert!(!editor.has_unapplied_editor_draft());
            click(&ctx, &mut editor, "Create");
            click(&ctx, &mut editor, "Pattern");
            let form = editor.construction.solid.as_ref().unwrap();
            let Some(super::super::CadPanel::Repetition(task)) = &form.cad_panel else {
                panic!("expected Pattern");
            };
            assert_eq!(task.sources[task.source.unwrap()].id.as_str(), "mount");
            assert!(!editor.has_unapplied_editor_draft());
            if finish == "Cancel" {
                editor.view.distance = 0.4;
                let deadline = std::time::Instant::now() + Duration::from_secs(8);
                let size = egui::vec2(1280., 720.);
                let at = loop {
                    let labels =
                        crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], size);
                    if let Some(at) = labels.get("Drag spacing") {
                        assert_ne!(labels.get("Count"), labels.get("Total count"));
                        break *at;
                    }
                    assert!(
                        std::time::Instant::now() < deadline,
                        "Missing viewport spacing handle"
                    );
                    std::thread::sleep(Duration::from_millis(5));
                };
                let destination = at + egui::vec2(28., 6.);
                for events in [
                    vec![egui::Event::PointerMoved(at), button(at, true)],
                    vec![egui::Event::PointerMoved(destination)],
                    vec![button(destination, false)],
                ] {
                    crate::ui_qualification::frame_size(&ctx, &mut editor, events, size);
                }
                let labels = frame(&ctx, &mut editor, vec![]);
                scrub_count(&mut editor, labels["Scrub Count"]);
                let form = editor.construction.solid.as_ref().unwrap();
                let Some(super::super::CadPanel::Repetition(task)) = &form.cad_panel else {
                    panic!("expected Pattern");
                };
                let spacing = task.spacing.parse(&task.parameters).unwrap().metres();
                assert_ne!(spacing, INITIAL_SPACING);
                assert_eq!(task.count, 3.);
                assert_eq!(editor.document().unwrap().digest(), revision);
            }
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
            let labels = frame(&ctx, &mut editor, vec![]);
            assert!(labels.contains_key("Drag spacing"), "{labels:?}");
            if finish == "Cancel" {
                let draft_count = |editor: &Editor| {
                    let draft = super::super::cad_modifier_preview(editor).unwrap();
                    let Geometry::Cad(cad) = &draft.solid.geometry else {
                        panic!("expected a CAD draft");
                    };
                    let CadOperation::Repeat {
                        placement: CadRepetition::Linear { count, .. },
                        ..
                    } = &cad.features.last().unwrap().operation
                    else {
                        panic!("expected Pattern in the draft");
                    };
                    *count
                };
                assert_eq!(draft_count(&editor), 3);
                scrub_count(&mut editor, labels["Scrub Total count"]);
                let pending = frame(&ctx, &mut editor, vec![]);
                assert_eq!(
                    super::super::cad_selection_label(&editor),
                    Some("Updating preview")
                );
                assert_eq!(draft_count(&editor), 3);
                assert_eq!(pending["Total count"], labels["Total count"]);
                assert_eq!(pending["Add Pattern"], labels["Add Pattern"]);

                let deadline = std::time::Instant::now() + Duration::from_secs(8);
                while super::super::cad_selection_label(&editor) == Some("Updating preview") {
                    frame(&ctx, &mut editor, vec![]);
                    assert!(std::time::Instant::now() < deadline);
                    std::thread::sleep(Duration::from_millis(5));
                }
                assert_eq!(draft_count(&editor), 4);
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
        assert_eq!(
            (*axis, *count, spacing.metres()),
            (principal(CadAxis::X), 2, 0.02)
        );
        assert!(editor.session.as_ref().unwrap().has_undo());
    }
}
