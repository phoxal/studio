//! Solid operations bind saved Component Sketch profiles and rebuild before applying.
use super::{
    Dimensions, Editor, SweepDraft, SweepKind, cad_edit, egui, literal_length, theme, widgets,
};
use crate::assets::step::{PickHit, PickKind};
use crate::source::{
    Assembly, CadBooleanMode, CadDirection, CadLength, CadRevolutionLine, CadRevolutionReference,
    CadRevolutionSolidAxis, CadRevolutionSolidGeometry, CadSketchBinding, CadSweep,
    CadSweepOperation, ComponentSketch, Edit, Pose, SketchProfile, Solid, SourceDocument,
};
use phoxal::model::identity::ObjectId;
use std::{
    collections::BTreeMap,
    path::Path,
    time::{Duration, Instant},
};

const PREVIEW_DELAY: Duration = Duration::from_millis(150);

#[derive(Clone, PartialEq, Eq)]
pub(super) struct ProfileKey {
    pub(super) sketch: ObjectId,
    pub(super) profile: ObjectId,
}

impl ProfileKey {
    pub(super) fn new(sketch: &ComponentSketch, profile: &SketchProfile) -> Self {
        Self {
            sketch: sketch.id.clone(),
            profile: profile.id.clone(),
        }
    }
}

pub(super) struct Stock {
    pub(super) solid: ObjectId,
    pub(super) label: String,
    pub(super) feature: ObjectId,
    pub(super) solid_from_component: Pose,
}

pub(super) enum Target {
    Create {
        solid: ObjectId,
        mode: Option<CadBooleanMode>,
        stocks: Vec<Stock>,
        stock: Option<usize>,
    },
    Edit {
        solid: ObjectId,
        feature: ObjectId,
        binding: Box<CadSketchBinding>,
        operation: CadSweepOperation,
        pose: Pose,
        return_to_history: bool,
    },
}

const OPERATIONS: [(Option<CadBooleanMode>, &str); 4] = [
    (None, "New Solid"),
    (Some(CadBooleanMode::Add), "Join"),
    (Some(CadBooleanMode::Cut), "Cut"),
    (Some(CadBooleanMode::Intersect), "Intersect"),
];

pub(super) struct Task {
    pub(super) key: Option<ProfileKey>,
    pub(super) additional: Vec<ProfileKey>,
    pub(super) target: Target,
    sweep: SweepDraft,
    dimensions: Dimensions,
    sketch_filter: Option<ObjectId>,
    replacing_profile: bool,
    picking_axis: bool,
    solid_axis_pick: Option<SolidAxisPick>,
    axis_pick_feedback: Option<String>,
    pub(super) manipulator: crate::construction::cad_canvas::Drag,
    preview: Option<Preview>,
}

#[derive(PartialEq)]
struct PreviewInput {
    profile: ProfileKey,
    additional: Vec<ProfileKey>,
    operation: CadSweepOperation,
    solid: ObjectId,
    boolean_mode: Option<CadBooleanMode>,
}

struct Preview {
    input: PreviewInput,
    state: PreviewState,
    previous: Option<Box<cad_edit::Prepared>>,
}

enum PreviewState {
    Waiting(Instant),
    Preparing(cad_edit::Build),
    Ready(Box<cad_edit::Prepared>),
    Failed(String),
}

impl Preview {
    fn displayed(&self) -> Option<&cad_edit::Prepared> {
        match &self.state {
            PreviewState::Ready(prepared) => Some(prepared),
            PreviewState::Waiting(_) | PreviewState::Preparing(_) => self.previous.as_deref(),
            PreviewState::Failed(_) => None,
        }
    }
}

struct SolidAxisPick {
    solid: ObjectId,
    display_from_component: Pose,
    job: crate::preparation::Job<Option<PickHit>>,
}

impl Task {
    pub(super) fn kind(&self) -> SweepKind {
        self.sweep.kind()
    }

    pub(super) fn new(kind: SweepKind, target: Target, parameters: BTreeMap<String, f64>) -> Self {
        let sweep = SweepDraft::new(kind);
        let length = literal_length(sweep.length).expect("Default sweep length is supported");
        let operation = sweep
            .authored(length, None)
            .expect("Default sweep operation is supported");
        Self {
            key: None,
            additional: Vec::new(),
            target,
            sweep,
            dimensions: Dimensions::for_sweep(&operation, parameters),
            sketch_filter: None,
            replacing_profile: false,
            picking_axis: false,
            solid_axis_pick: None,
            axis_pick_feedback: None,
            preview: None,
            manipulator: Default::default(),
        }
    }

    pub(super) fn edit(
        solid: &Solid,
        feature: &ObjectId,
        sweep: &CadSweep,
        parameters: BTreeMap<String, f64>,
        return_to_history: bool,
    ) -> Self {
        Self {
            key: Some(ProfileKey {
                sketch: sweep.binding.sketch.clone(),
                profile: sweep.binding.profile.clone(),
            }),
            additional: Vec::new(),
            target: Target::Edit {
                solid: solid.id.clone(),
                feature: feature.clone(),
                binding: Box::new(sweep.binding.clone()),
                operation: sweep.operation.clone(),
                pose: solid.pose,
                return_to_history,
            },
            sweep: SweepDraft::from_cad(&sweep.operation),
            dimensions: Dimensions::for_sweep(&sweep.operation, parameters),
            sketch_filter: None,
            replacing_profile: false,
            picking_axis: false,
            solid_axis_pick: None,
            axis_pick_feedback: None,
            preview: None,
            manipulator: Default::default(),
        }
    }

    pub(super) fn restrict_to_sketch(&mut self, selected: Option<&ObjectId>, component: &Assembly) {
        self.sketch_filter = selected
            .filter(|id| {
                compatible_profiles(component, self.sweep.kind())
                    .any(|(sketch, _)| &sketch.id == *id)
            })
            .cloned();
    }

    pub(super) fn profiles<'a>(
        &self,
        component: &'a Assembly,
    ) -> impl Iterator<Item = (&'a ComponentSketch, &'a SketchProfile)> {
        compatible_profiles(component, self.sweep.kind()).filter(|(sketch, _)| {
            self.sketch_filter
                .as_ref()
                .is_none_or(|selected| sketch.id == *selected)
        })
    }

    pub(super) fn picking_profile(&self) -> bool {
        self.key.is_none() || self.replacing_profile
    }

    pub(super) fn picking_replacement(&self) -> bool {
        self.replacing_profile
    }

    pub(super) fn keep_profile(&mut self) -> bool {
        std::mem::take(&mut self.replacing_profile)
    }

    pub(super) fn picking_axis(&self) -> bool {
        self.picking_axis && !self.picking_profile()
    }

    pub(super) fn keep_axis(&mut self) -> bool {
        self.clear_axis_pick();
        std::mem::take(&mut self.picking_axis)
    }

    pub(super) fn choose_axis_line(&mut self, line: CadRevolutionReference) {
        self.sweep.choose_line(Some(line));
        self.keep_axis();
    }

    pub(super) fn axis_sketch_line(&self) -> Option<&CadRevolutionLine> {
        match self.sweep.axis_line()? {
            CadRevolutionReference::Sketch(line) => Some(line),
            CadRevolutionReference::Solid(_) => None,
        }
    }

    pub(super) fn pick_solid_axis(&mut self, editor: &Editor, cursor: egui::Pos2) {
        if self.solid_axis_pick.is_some() {
            return;
        }
        let Some(hit) = crate::viewport::surface(editor, cursor) else {
            return;
        };
        match crate::viewport::pick_exact_reference(
            editor,
            &hit,
            cursor,
            PickKind::Edge,
            Some(PickKind::FaceAxis),
        ) {
            Ok(job) => {
                self.axis_pick_feedback = None;
                self.solid_axis_pick = Some(SolidAxisPick {
                    solid: hit.body.object,
                    display_from_component: self.display_from_component(),
                    job,
                });
            }
            Err(error) => self.axis_pick_feedback = Some(error),
        }
    }

    fn advance_axis_pick(&mut self, component: &Assembly) {
        let Some(result) = self
            .solid_axis_pick
            .as_mut()
            .and_then(|pick| pick.job.poll())
        else {
            return;
        };
        let pick = self.solid_axis_pick.take().unwrap();
        let result = result.and_then(|hit| {
            let (kind, point, direction) = match hit {
                Some(PickHit::Edge {
                    curve,
                    point_m,
                    axis: Some(axis),
                    ..
                }) if curve == "line" => (
                    CadRevolutionSolidGeometry::StraightEdge,
                    point_m,
                    axis.direction,
                ),
                Some(PickHit::Face {
                    surface,
                    axis: Some(axis),
                    ..
                }) if surface == "cylinder" => (
                    CadRevolutionSolidGeometry::CylindricalFace,
                    axis.origin_m,
                    axis.direction,
                ),
                _ => return Err("Choose a straight edge or the side of a cylinder.".into()),
            };
            let frame = pick.display_from_component;
            let inverse = bevy::math::DQuat::from_array(frame.rotation).conjugate();
            let vector = bevy::math::DVec3::from_array;
            let point = (inverse * (vector(point) - vector(frame.position))).to_array();
            let direction = CadDirection::new((inverse * vector(direction)).to_array())
                .ok_or("The selected geometry supplied no axis direction.")?;
            let reference = CadRevolutionReference::Solid(Box::new(CadRevolutionSolidAxis {
                solid: pick.solid,
                kind,
                point,
                direction,
            }));
            let (profile, _) = self
                .bound_profile(component)
                .ok_or("Select a profile first.")?;
            reference.resolve(profile, &component.sketches, self.project_axis())?;
            Ok(reference)
        });
        match result {
            Ok(reference) => self.choose_axis_line(reference),
            Err(error) => self.axis_pick_feedback = Some(error),
        }
    }

    fn clear_axis_pick(&mut self) {
        self.solid_axis_pick = None;
        self.axis_pick_feedback = None;
    }

    pub(super) fn project_axis(&self) -> bool {
        self.sweep.project_axis()
    }

    pub(super) fn can_add_profiles(&self) -> bool {
        matches!(
            self.target,
            Target::Create {
                mode: None | Some(CadBooleanMode::Add | CadBooleanMode::Cut),
                ..
            }
        )
    }

    pub(super) fn toggle_additional(&mut self, key: ProfileKey) {
        if let Some(first) = &self.key
            && self.can_add_profiles()
            && key.sketch == first.sketch
            && key != *first
        {
            if let Some(index) = self.additional.iter().position(|existing| *existing == key) {
                self.additional.remove(index);
            } else {
                self.additional.push(key);
            }
            self.preview = None;
        }
    }

    pub(super) fn choose(
        &mut self,
        key: ProfileKey,
        sketch: &ComponentSketch,
        component: &Assembly,
    ) {
        self.replacing_profile = false;
        if self.key.as_ref() == Some(&key) {
            return;
        }
        let before = self.bound_profile(component).map_or(
            crate::source::CadSketchPlane::Principal(crate::source::CadPlane::Xy),
            |(sketch, _)| sketch.plane,
        );
        self.sweep.change_plane(before, sketch.plane);
        if let Some(mut reference) = self.sweep.axis_line().cloned()
            && let Some(previous) = &self.key
            && previous.sketch != key.sketch
        {
            if let CadRevolutionReference::Sketch(line) = &mut reference {
                let source = line.sketch_id(&previous.sketch).clone();
                line.sketch = (source != key.sketch).then_some(source);
            }
            self.picking_axis = reference
                .resolve(sketch, &component.sketches, self.project_axis())
                .is_err();
            self.clear_axis_pick();
            self.sweep.choose_line(Some(reference));
        }
        self.key = Some(key);
        self.additional.clear();
        self.preview = None;
    }

    pub(super) fn label(&self) -> &'static str {
        match (&self.target, self.sweep.kind()) {
            (Target::Create { .. }, SweepKind::Extrusion) => "Extrude",
            (Target::Create { .. }, SweepKind::Revolution) => "Revolve",
            (Target::Edit { .. }, SweepKind::Extrusion) => "Edit Extrusion",
            (Target::Edit { .. }, SweepKind::Revolution) => "Edit Revolution",
        }
    }

    pub(super) fn finish_label(&self) -> &'static str {
        match self.target {
            Target::Create { mode: None, .. } if !self.additional.is_empty() => "Create Solids",
            Target::Create { mode: None, .. } => "Create Solid",
            Target::Create {
                mode: Some(mode), ..
            } => operation_label(Some(mode)),
            Target::Edit { .. } => "Apply",
        }
    }

    pub(super) fn destination_label(&self) -> &'static str {
        match self.target {
            Target::Create { mode: None, .. } => "New Solid",
            _ => "Target Solid",
        }
    }

    pub(super) fn replaced_solid(&self) -> Option<&ObjectId> {
        match self.target {
            Target::Create { mode: None, .. } => None,
            _ => self.context_solid(),
        }
    }

    pub(super) fn context_solid(&self) -> Option<&ObjectId> {
        match &self.target {
            Target::Edit { solid, .. } => Some(solid),
            Target::Create { .. } => self.selected_stock().map(|stock| &stock.solid),
        }
    }

    fn selected_stock(&self) -> Option<&Stock> {
        match &self.target {
            Target::Create {
                stocks,
                stock: Some(index),
                ..
            } => stocks.get(*index),
            _ => None,
        }
    }

    pub(super) fn solid(&self) -> Option<&ObjectId> {
        match &self.target {
            Target::Create {
                solid, mode: None, ..
            }
            | Target::Edit { solid, .. } => Some(solid),
            Target::Create { .. } => self.context_solid(),
        }
    }

    pub(super) fn bound_profile<'a>(
        &self,
        component: &'a Assembly,
    ) -> Option<(&'a ComponentSketch, &'a SketchProfile)> {
        profile(component, self.key.as_ref()?)
    }

    pub(super) fn authored_operation(&self) -> Result<CadSweepOperation, String> {
        let original = match &self.target {
            Target::Edit { operation, .. } => Some(operation),
            _ => None,
        };
        self.sweep
            .authored(self.dimensions.sweep_length(), original)
    }

    pub(super) fn profile_frame(&self, sketch: &ComponentSketch) -> Pose {
        let local = super::offset_plane(sketch.plane, sketch.offset.metres());
        crate::mechanics::compose(self.display_from_component(), local)
    }

    fn display_from_component(&self) -> Pose {
        if let Target::Edit { pose, binding, .. } = &self.target {
            crate::mechanics::compose(*pose, binding.solid_from_component)
        } else {
            Pose::default()
        }
    }

    pub(super) fn exact_number(&self) -> f64 {
        self.sweep
            .angle()
            .unwrap_or_else(|| self.dimensions.sweep_length().metres())
    }

    pub(super) fn drag_number(&mut self, value: f64) {
        if self.sweep.angle().is_some() {
            self.sweep.set_angle(value);
        } else if let Ok(length) = literal_length(value) {
            self.dimensions.set_sweep_length(length);
        }
    }

    pub(super) fn can_drag(&self) -> bool {
        !self.picking_profile() && !self.picking_axis()
    }

    pub(super) fn axis_crossing(&self) -> bool {
        self.preview.as_ref().is_some_and(|preview| {
            matches!(&preview.state,
            PreviewState::Failed(error) if axis_crossing_error(error))
        })
    }

    pub(super) fn show_exact(&mut self, ui: &mut egui::Ui, enabled: bool) -> (bool, bool) {
        if !enabled && !ui.ctx().text_edit_focused() {
            ui.disable();
        }
        let key = if self.sweep.angle().is_some() {
            "revolution-angle"
        } else {
            self.sweep.kind().length_field().0
        };
        crate::construction::cad_canvas::focus_exact(ui, ui.id().with(key));
        let keyboard = ui.ctx().input(|input| input.key_pressed(egui::Key::Enter));
        if self.sweep.angle().is_some() {
            self.sweep.show_angle(ui);
        } else {
            self.sweep.length = self.dimensions.show_sweep_length(ui);
        }
        let canceled = ui.is_enabled()
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        (keyboard && ui.is_enabled(), canceled)
    }

    fn valid_fields(&self) -> bool {
        self.sweep.valid() && (self.sweep.axis_line().is_some() || self.dimensions.valid())
    }

    pub(super) fn has_changes(&self) -> bool {
        if let Target::Edit { .. } = &self.target {
            !self.valid_fields()
                || !self
                    .authored_operation()
                    .is_ok_and(|draft| self.unchanged_edit(&draft))
        } else {
            self.key.is_some()
        }
    }

    fn unchanged_edit(&self, draft: &CadSweepOperation) -> bool {
        matches!(&self.target, Target::Edit { binding, operation, .. }
            if draft == operation && self.key.as_ref().is_some_and(|key|
                key.sketch == binding.sketch && key.profile == binding.profile))
    }

    fn preview_input(&self, component: &Assembly) -> Option<PreviewInput> {
        self.bound_profile(component)?;
        if !self.valid_fields() {
            return None;
        }
        let operation = self.authored_operation().ok()?;
        if self.unchanged_edit(&operation) {
            return None;
        }
        let boolean_mode = match &self.target {
            Target::Create { mode, .. } => *mode,
            _ => None,
        };
        Some(PreviewInput {
            profile: self.key.clone()?,
            additional: self.additional.clone(),
            operation,
            solid: self.solid()?.clone(),
            boolean_mode,
        })
    }

    pub(super) fn advance_preview(
        &mut self,
        ctx: &egui::Context,
        editor: &Editor,
        owner: &Path,
        document: &SourceDocument,
        component: &Assembly,
        now: Instant,
    ) {
        if self.picking_replacement() || self.picking_axis() {
            return;
        }
        let Some(input) = self.preview_input(component) else {
            self.preview = None;
            return;
        };
        if self
            .preview
            .as_ref()
            .is_none_or(|preview| preview.input != input)
        {
            let previous = self.preview.take().and_then(|preview| match preview.state {
                PreviewState::Ready(prepared) => Some(prepared),
                _ => preview.previous,
            });
            self.preview = Some(Preview {
                input,
                state: PreviewState::Waiting(now + PREVIEW_DELAY),
                previous,
            });
        }
        let preview = self
            .preview
            .as_mut()
            .expect("preview exists for current inputs");
        match &mut preview.state {
            PreviewState::Waiting(deadline) if now < *deadline => {
                ctx.request_repaint_after(*deadline - now);
            }
            PreviewState::Waiting(_) => {
                let edits = self.edits(document, component);
                let preview = self.preview.as_mut().unwrap();
                preview.state = match edits
                    .and_then(|edits| cad_edit::prepare_for_definition(editor, owner, edits))
                {
                    Ok(job) => PreviewState::Preparing(job),
                    Err(error) => {
                        preview.previous = None;
                        PreviewState::Failed(error)
                    }
                };
                ctx.request_repaint();
            }
            PreviewState::Preparing(job) => {
                if let Some(result) = job.poll() {
                    preview.previous = None;
                    preview.state = match result {
                        Ok(prepared) if prepared.solid(&preview.input.solid).is_some() => {
                            PreviewState::Ready(Box::new(prepared))
                        }
                        Ok(_) => PreviewState::Failed(
                            "The preview contains no geometry for this Solid.".into(),
                        ),
                        Err(error) => PreviewState::Failed(error.message),
                    };
                    ctx.request_repaint();
                } else {
                    ctx.request_repaint_after(Duration::from_millis(50));
                }
            }
            PreviewState::Ready(_) | PreviewState::Failed(_) => {}
        }
    }

    pub(super) fn prepared(&self, component: &Assembly) -> Option<&cad_edit::Prepared> {
        if self.picking_profile() || self.picking_axis() {
            return None;
        }
        let preview = self.preview.as_ref()?;
        match &preview.state {
            PreviewState::Ready(prepared)
                if self
                    .preview_input(component)
                    .is_some_and(|input| input == preview.input) =>
            {
                Some(prepared)
            }
            _ => None,
        }
    }

    pub(super) fn take_prepared(&mut self, component: &Assembly) -> Option<cad_edit::Prepared> {
        self.prepared(component)?;
        let PreviewState::Ready(prepared) = self.preview.take()?.state else {
            return None;
        };
        Some(*prepared)
    }

    pub(super) fn displayed(&self, component: &Assembly) -> Option<&cad_edit::Prepared> {
        if self.picking_profile() || self.picking_axis() {
            return None;
        }
        self.preview_input(component)?;
        self.preview.as_ref()?.displayed()
    }

    pub(super) fn progress(&self, component: &Assembly) -> Option<&'static str> {
        if self.picking_profile() || self.picking_axis() {
            return None;
        }
        let input = self.preview_input(component)?;
        let preview = self.preview.as_ref();
        let pending = preview.is_none_or(|preview| {
            preview.input != input
                || matches!(
                    preview.state,
                    PreviewState::Waiting(_) | PreviewState::Preparing(_)
                )
        });
        pending.then_some(if preview.and_then(Preview::displayed).is_some() {
            "Updating exact preview"
        } else {
            "Preparing exact preview"
        })
    }

    pub(super) fn failed_to_apply(&mut self, component: &Assembly, error: String) {
        self.preview = self.preview_input(component).map(|input| Preview {
            input,
            state: PreviewState::Failed(error),
            previous: None,
        });
    }

    pub(super) fn crossing_axis(&self, component: &Assembly) -> bool {
        self.axis_crossing()
            && self.preview.as_ref().is_some_and(|preview| {
                self.preview_input(component).as_ref() == Some(&preview.input)
            })
    }

    pub(super) fn show_preview(&mut self, ui: &mut egui::Ui, component: &Assembly) {
        if self.picking_profile() || self.picking_axis() {
            return;
        }
        let Some(input) = self.preview_input(component) else {
            return;
        };
        let failure = self
            .preview
            .as_ref()
            .filter(|preview| preview.input == input)
            .and_then(|preview| match &preview.state {
                PreviewState::Failed(error) => Some(error),
                _ => None,
            });
        if let Some(error) = failure {
            if self.show_preview_error(ui, error) {
                self.preview = None;
            }
        } else if let Some(feature) = self
            .preview
            .as_ref()
            .and_then(Preview::displayed)
            .and_then(|prepared| prepared.solid(&input.solid))
            .and_then(|solid| solid.geometry.feature.as_ref())
        {
            use crate::assets::FeaturePreview;
            let (label, color) = match feature {
                FeaturePreview::Added(_) => ("Added material", crate::viewport::CAD_ADDED),
                FeaturePreview::Removed(_) => ("Removed material", crate::viewport::CAD_REMOVED),
                FeaturePreview::Edges(_) => {
                    unreachable!("sweeps do not prepare edge treatments")
                }
            };
            super::cad_task::preview_swatch(ui, label, color);
        }
    }

    fn show_preview_error(&self, ui: &mut egui::Ui, error: &str) -> bool {
        let crosses_axis = axis_crossing_error(error);
        let missed_cut = self.sweep.kind() == SweepKind::Extrusion
            && error.contains("The cut must remove material");
        let message = if error
            .trim_end()
            .ends_with("Sketch profile crosses the projection of the revolution axis")
        {
            "The axis projection crosses the profile. Choose a line with the profile on one side."
        } else if crosses_axis && self.sweep.axis_line().is_some() {
            "The axis crosses the profile. Choose a line with the profile on one side."
        } else if crosses_axis {
            "The dashed axis crosses the profile. Adjust Axis offset until the profile lies on one side."
        } else if missed_cut {
            "The extrusion misses the target material. Flip direction or check the depth and profile."
        } else {
            "Could not build this preview. Check the profile and settings."
        };
        ui.colored_label(theme::ERROR.color(), message);
        widgets::dialog::disclosure(
            ui,
            "Details",
            egui::Id::new("cad-preview-error"),
            false,
            |ui| {
                ui.label(egui::RichText::new(error).small());
            },
        );
        !crosses_axis
            && !missed_cut
            && widgets::button::action(ui, "Retry Preview", widgets::Action::Ordinary, true)
                .clicked()
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        component: &Assembly,
        document: &SourceDocument,
    ) {
        self.advance_axis_pick(component);
        let create = matches!(self.target, Target::Create { .. });
        let current = self
            .bound_profile(component)
            .map(|(sketch, profile)| profile_label(sketch, profile));
        let available = super::has_compatible_profile(component, self.sweep.kind());
        let value = current.as_deref().unwrap_or("Select closed profile");
        if super::cad_task::selection(ui, "Profile", value, available, self.picking_profile())
            && self.key.is_some()
        {
            self.keep_axis();
            self.replacing_profile = !self.replacing_profile;
            if self.replacing_profile {
                self.sketch_filter = None;
            }
        }
        if self.picking_profile() {
            if !available {
                ui.label("Finish a Sketch containing a closed profile to use this tool.");
                return;
            }
            ui.label("Click a closed profile in the viewport or choose it below.");
            ui.add_space(6.);
        }
        let choose_profile =
            self.picking_profile() || (create && self.profiles(component).nth(1).is_some());
        if choose_profile {
            let mut selected = self.key.clone();
            let bound = self.bound_profile(component);
            let label = match bound {
                Some((sketch, profile))
                    if self
                        .profiles(component)
                        .all(|(candidate, _)| candidate.id == sketch.id) =>
                {
                    profile_description(profile, sketch.profiles.len() > 1)
                }
                Some((sketch, profile)) => profile_label(sketch, profile),
                None => "Choose a profile".into(),
            };
            let choice = widgets::form::stacked_choice(
                ui,
                "cad-sketch-profile",
                "Sketch profile",
                &label,
                |ui| {
                    for (sketch, profile) in self.profiles(component) {
                        widgets::form::menu_choice(
                            ui,
                            &mut selected,
                            Some(ProfileKey::new(sketch, profile)),
                            &profile_label(sketch, profile),
                        );
                    }
                },
            );
            if let Some((sketch, profile)) = bound {
                choice.on_hover_text(profile_label(sketch, profile));
            }
            if selected != self.key
                && let Some(key) = selected
                && let Some((sketch, _)) = profile(component, &key)
            {
                self.choose(key, sketch, component);
            }
        }
        if self.picking_replacement() {
            return;
        }
        if let Some((sketch, _)) = self.bound_profile(component)
            && let Some(axis) = self.sweep.axis_name(sketch, &component.sketches, document)
        {
            if super::cad_task::selection(ui, "Axis", &axis, true, self.picking_axis())
                && !self.keep_axis()
            {
                self.picking_axis = true;
            }
            if self.picking_axis() {
                ui.label(if component.solids.is_empty() {
                    "Pick a straight Sketch line or choose an axis below."
                } else {
                    "Pick a straight Sketch line, straight Solid edge, or cylindrical face. You can also choose an axis below."
                });
                if self.solid_axis_pick.is_some() {
                    super::task_progress(ui, "Checking the axis…");
                } else if let Some(error) = &self.axis_pick_feedback {
                    ui.colored_label(theme::ERROR.color(), error);
                }
                if self.sweep.axis_line().is_some_and(|line| {
                    line.resolve(sketch, &component.sketches, self.project_axis())
                        .is_err()
                }) {
                    ui.colored_label(
                        theme::ERROR.color(),
                        "Choose an axis that projects to a line in this plane.",
                    );
                }
                if self.sweep.show_axes(ui, sketch, &component.sketches, &axis) {
                    self.keep_axis();
                }
                return;
            }
            self.sweep.show_axis_projection(ui, sketch);
            if matches!(
                self.sweep.axis_line(),
                Some(CadRevolutionReference::Solid(_))
            ) {
                ui.weak("Captured at selection. Pick again to update the axis.");
            }
        }
        self.show_operation(ui, component);
        if self.can_add_profiles()
            && let Some((sketch, _)) = self.bound_profile(component)
            && sketch.profiles.len() > 1
        {
            let count = self.additional.len() + 1;
            ui.weak(match count {
                1 => "1 profile · Shift-click to add".into(),
                _ => format!("{count} profiles · Shift-click to add or remove"),
            });
            widgets::dialog::disclosure(
                ui,
                "Additional profiles",
                egui::Id::new("cad-additional-profiles"),
                false,
                |ui| {
                    for profile in &sketch.profiles {
                        let key = ProfileKey::new(sketch, profile);
                        if self.key.as_ref() == Some(&key) {
                            continue;
                        }
                        let mut included = self.additional.contains(&key);
                        if ui
                            .checkbox(&mut included, profile_description(profile, true))
                            .changed()
                        {
                            self.toggle_additional(key);
                        }
                    }
                },
            );
        }
        let Some((sketch, _)) = self.bound_profile(component) else {
            return;
        };
        if self.sweep.axis_line().is_none() {
            self.dimensions.choose_view(ui);
        }
        self.sweep.show(ui, sketch.plane, &mut self.dimensions);
    }

    fn show_operation(&mut self, ui: &mut egui::Ui, component: &Assembly) {
        let Target::Create {
            mode,
            stocks,
            stock,
            ..
        } = &mut self.target
        else {
            return;
        };
        let before = (*mode, *stock);
        widgets::form::stacked_choice(
            ui,
            "cad-sweep-operation",
            "Operation",
            operation_label(*mode),
            |ui| {
                for (choice, label) in OPERATIONS {
                    ui.add_enabled_ui(choice.is_none() || !stocks.is_empty(), |ui| {
                        widgets::form::menu_choice(ui, mode, choice, label);
                    })
                    .response
                    .on_disabled_hover_text("This operation needs an editable CAD Solid.");
                }
            },
        );
        if mode.is_some() {
            let label = |index: usize| {
                let candidate = &stocks[index];
                if stocks
                    .iter()
                    .any(|other| other.solid != candidate.solid && other.label == candidate.label)
                {
                    format!("{} · {}", candidate.label, candidate.solid)
                } else {
                    candidate.label.clone()
                }
            };
            let current = stock.map_or_else(|| "Choose a CAD Solid".into(), label);
            widgets::form::stacked_choice(ui, "cad-sweep-target", "Target Solid", &current, |ui| {
                for index in 0..stocks.len() {
                    widgets::form::menu_choice(ui, stock, Some(index), &label(index));
                }
            });
        }
        if (*mode, *stock) != before {
            if *mode == Some(CadBooleanMode::Intersect) {
                self.additional.clear();
            }
            self.preview = None;
            let target = self.replaced_solid();
            let parameters = component
                .solids
                .iter()
                .find_map(|solid| match &solid.geometry {
                    crate::source::Geometry::Cad(cad) if Some(&solid.id) == target => {
                        Some(cad.parameters.as_slice())
                    }
                    _ => None,
                });
            self.dimensions.set_parameters(super::cad_parameter_values(
                &component.cad_parameters,
                parameters.unwrap_or_default(),
            ));
        }
    }

    pub(super) fn edits(
        &self,
        document: &SourceDocument,
        component: &Assembly,
    ) -> Result<Vec<Edit>, String> {
        let (sketch, profile) = self
            .bound_profile(component)
            .ok_or("Choose a saved Sketch profile.")?;
        let operation = self.authored_operation()?;
        if let Target::Edit {
            solid,
            feature,
            binding,
            ..
        } = &self.target
        {
            return Ok(if self.unchanged_edit(&operation) {
                Vec::new()
            } else if sketch.id != binding.sketch || profile.id != binding.profile {
                vec![Edit::SetCadSweepProfile {
                    solid: solid.clone(),
                    feature: feature.clone(),
                    sketch: sketch.id.clone(),
                    profile: profile.id.clone(),
                    operation,
                }]
            } else {
                vec![Edit::SetCadSweepOperation {
                    solid: solid.clone(),
                    feature: feature.clone(),
                    operation,
                }]
            });
        }
        let Target::Create { solid, mode, .. } = &self.target else {
            unreachable!("operation edits returned above");
        };
        let stock = if mode.is_some() {
            Some(self.selected_stock().ok_or("Choose a target Solid.")?)
        } else {
            None
        };
        let binding = CadSketchBinding {
            sketch: sketch.id.clone(),
            profile: profile.id.clone(),
            solid_from_component: stock.map_or(Pose::default(), |stock| stock.solid_from_component),
        };
        let sweep = CadSweep::linked(binding, &component.sketches, operation.clone())?;
        if let Some((mode, stock)) = mode.zip(stock) {
            let mut edits = vec![Edit::AddCadBooleanSweep {
                solid: stock.solid.clone(),
                feature: stock.feature.clone(),
                binding: sweep.binding,
                operation: sweep.operation.clone(),
                mode,
            }];
            if self.can_add_profiles() {
                let mut candidate = document.clone();
                for extra in &self.additional {
                    candidate = candidate
                        .apply(edits.last().expect("previous sweep"))
                        .map_err(|error| error.to_string())?;
                    let crate::source::Definition::Assembly(updated) = candidate.definition()
                    else {
                        return Err("The owning Component is unavailable.".into());
                    };
                    let cad = updated
                        .solids
                        .iter()
                        .find_map(|solid| match &solid.geometry {
                            crate::source::Geometry::Cad(cad) if solid.id == stock.solid => {
                                Some(cad)
                            }
                            _ => None,
                        })
                        .ok_or("Choose a CAD Solid.")?;
                    let binding = CadSketchBinding {
                        sketch: extra.sketch.clone(),
                        profile: extra.profile.clone(),
                        solid_from_component: stock.solid_from_component,
                    };
                    let sweep =
                        CadSweep::linked(binding, &updated.sketches, sweep.operation.clone())?;
                    let stem = match self.sweep.kind() {
                        SweepKind::Extrusion => "extrusion",
                        SweepKind::Revolution => "revolution",
                    };
                    edits.push(Edit::AddCadBooleanSweep {
                        solid: stock.solid.clone(),
                        feature: cad_edit::next_feature(cad, stem),
                        binding: sweep.binding,
                        operation: sweep.operation,
                        mode,
                    });
                }
            }
            return Ok(edits);
        }
        if document.object_element(solid.as_str()).is_some() {
            return Err("The new Solid ID is no longer available.".into());
        }
        let base = ObjectId::new(sweep.operation.name()).expect("valid Solid operation ID");
        let mut edits = crate::construction::new_cad_sweep_edits(
            component,
            solid.clone(),
            Some(crate::construction::next_solid_label(
                document,
                &component.solids,
                None,
            )),
            base,
            sweep,
        );
        if self.additional.is_empty() {
            return Ok(edits);
        }
        let mut candidate = document.clone();
        let mut next = edits.clone();
        for extra in &self.additional {
            for edit in &next {
                candidate = candidate.apply(edit).map_err(|error| error.to_string())?;
            }
            let crate::source::Definition::Assembly(updated) = candidate.definition() else {
                return Err("The owning Component is unavailable.".into());
            };
            let binding = CadSketchBinding {
                sketch: sketch.id.clone(),
                profile: extra.profile.clone(),
                solid_from_component: Pose::default(),
            };
            let sweep = CadSweep::linked(binding, &updated.sketches, operation.clone())?;
            let base = ObjectId::new(sweep.operation.name()).expect("valid Solid operation ID");
            let id = (1..)
                .map(|index| ObjectId::new(format!("solid_{index}")).unwrap())
                .find(|id| candidate.object_element(id.as_str()).is_none())
                .expect("the Component has a bounded Solid count");
            next = crate::construction::new_cad_sweep_edits(
                updated,
                id,
                Some(crate::construction::next_solid_label(
                    &candidate,
                    &updated.solids,
                    None,
                )),
                base,
                sweep,
            );
            edits.extend(next.iter().cloned());
        }
        Ok(edits)
    }
}

fn operation_label(mode: Option<CadBooleanMode>) -> &'static str {
    match mode {
        None => "New Solid",
        Some(CadBooleanMode::Add) => "Join",
        Some(CadBooleanMode::Cut) => "Cut",
        Some(CadBooleanMode::Intersect) => "Intersect",
    }
}

fn axis_crossing_error(error: &str) -> bool {
    let error = error.trim_end();
    error.ends_with("Sketch profile crosses the revolution axis")
        || error.ends_with("Sketch profile crosses the projection of the revolution axis")
}

pub(super) fn profile<'a>(
    component: &'a Assembly,
    key: &ProfileKey,
) -> Option<(&'a ComponentSketch, &'a SketchProfile)> {
    let sketch = component
        .sketches
        .iter()
        .find(|sketch| sketch.id == key.sketch)?;
    let profile = sketch
        .profiles
        .iter()
        .find(|profile| profile.id == key.profile)?;
    Some((sketch, profile))
}

fn profile_label(sketch: &ComponentSketch, profile: &SketchProfile) -> String {
    let sketch_name = if sketch.label.trim().is_empty() {
        sketch.id.as_str()
    } else {
        &sketch.label
    };
    format!(
        "{} · {}",
        sketch_name,
        profile_description(profile, sketch.profiles.len() > 1)
    )
}

fn profile_description(profile: &SketchProfile, distinguish: bool) -> String {
    let id = profile.id.as_str();
    let name = id
        .strip_prefix("profile_")
        .and_then(|number| number.parse::<usize>().ok())
        .map_or_else(|| id.to_owned(), |number| format!("Profile {number}"));
    let shape = match &profile.exterior {
        crate::source::CadProfile::Rectangle { .. } => "Rectangle",
        crate::source::CadProfile::Circle { .. } => "Circle",
        crate::source::CadProfile::Polygon(_) => "Polygon",
        crate::source::CadProfile::Contour(_) => "Contour",
    };
    let subject = if distinguish {
        format!("{name} · {shape}")
    } else {
        shape.to_owned()
    };
    match profile.cutouts.len() {
        0 => subject,
        1 => format!("{subject} · 1\u{a0}cutout"),
        count => format!("{subject} · {count}\u{a0}cutouts"),
    }
}

pub(super) fn compatible_profiles(
    component: &Assembly,
    kind: SweepKind,
) -> impl Iterator<Item = (&ComponentSketch, &SketchProfile)> {
    component.sketches.iter().flat_map(move |sketch| {
        sketch.profiles.iter().filter_map(move |profile| {
            supported(sketch, profile, kind).then_some((sketch, profile))
        })
    })
}

pub(super) fn supported(
    sketch: &ComponentSketch,
    profile: &SketchProfile,
    kind: SweepKind,
) -> bool {
    let operation = match kind {
        SweepKind::Extrusion => CadSweepOperation::Extrude {
            symmetric: false,
            depth: CadLength::literal_metres(0.012).unwrap(),
        },
        SweepKind::Revolution => CadSweepOperation::Revolve {
            axis: sketch.plane.axes()[0],
            offset: CadLength::literal_metres(0.).unwrap(),
            angle: crate::source::CadAngle::literal_degrees(360.).unwrap(),
        },
    };
    CadSweep::linked(
        CadSketchBinding {
            sketch: sketch.id.clone(),
            profile: profile.id.clone(),
            solid_from_component: Pose::default(),
        },
        std::slice::from_ref(sketch),
        operation,
    )
    .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::{CadProfile, CadSketchPlane, Definition};
    use crate::source::{Geometry, Primary};

    fn component(document: &SourceDocument) -> &Assembly {
        let Definition::Assembly(component) = document.definition() else {
            panic!("expected integrated Component");
        };
        component
    }

    #[test]
    fn a_sweep_binds_one_saved_profile_and_keeps_the_component_frame() {
        let source = r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Linked solids"/>"#;
        let document = SourceDocument::parse(source).unwrap();
        let id = |value| ObjectId::new(value).unwrap();
        let length = |metres| CadLength::literal_metres(metres).unwrap();
        let sketch = ComponentSketch {
            id: id("sketch"),
            label: "Layout".into(),
            plane: CadSketchPlane::Custom(Pose {
                position: [0.2, 0.1, 0.05],
                ..Pose::default()
            }),
            face_reference: None,
            offset: length(0.003),
            profiles: [("first", [0., 0.]), ("second", [0.1, -0.02])]
                .map(|(profile, center)| SketchProfile {
                    id: id(profile),
                    exterior: CadProfile::Rectangle {
                        size: [length(0.03), length(0.025)],
                        center: center.map(length),
                    },
                    cutouts: Vec::new(),
                    section: None,
                    source_paths: Vec::new(),
                })
                .into(),
            construction_lines: Vec::new(),
            open_paths: Vec::new(),
            points: Vec::new(),
            point_symmetries: Vec::new(),
            equal_diameters: Vec::new(),
            line_constraints: Vec::new(),
            offsets: Vec::new(),
            tangent_arcs: Vec::new(),
        };
        let document = document.apply(&Edit::UpsertSketch(sketch.clone())).unwrap();
        let solid_id = id("swept");
        let mut task = Task::new(
            SweepKind::Extrusion,
            Target::Create {
                solid: solid_id.clone(),
                mode: None,
                stocks: Vec::new(),
                stock: None,
            },
            BTreeMap::new(),
        );
        assert!(task.edits(&document, component(&document)).is_err());
        let key = ProfileKey {
            sketch: sketch.id.clone(),
            profile: id("second"),
        };
        task.choose(key.clone(), &sketch, component(&document));
        let edits = task.edits(&document, component(&document)).unwrap();
        let candidate = edits
            .iter()
            .try_fold(document, |document, edit| document.apply(edit))
            .unwrap();
        let assembly = component(&candidate);
        assert_eq!(assembly.sketches, std::slice::from_ref(&sketch));
        assert_eq!(assembly.primary, Some(Primary::Body(solid_id.clone())));
        let [solid] = assembly.solids.as_slice() else {
            panic!("expected exactly one Solid");
        };
        assert_eq!(solid.id, solid_id);
        assert_eq!(solid.pose, Pose::default());
        let Geometry::Cad(cad) = &solid.geometry else {
            panic!("expected CAD geometry");
        };
        let sweep = cad.sweep(cad.base.id()).unwrap();
        assert_eq!(sweep.binding.sketch, key.sketch);
        assert_eq!(sweep.binding.profile, key.profile);
        assert_eq!(sweep.binding.solid_from_component, Pose::default());
        assert_eq!(sweep.evaluated_sketch().plane, sketch.plane);
        assert_eq!(sweep.evaluated_sketch().offset, sketch.offset);
        assert_eq!(
            sweep.evaluated_sketch().profile,
            sketch.profiles[1].exterior
        );

        let operation = Task::edit(solid, cad.base.id(), sweep, BTreeMap::new(), true);
        assert!(operation.edits(&candidate, assembly).unwrap().is_empty());
    }
    #[test]
    fn changing_the_operation_or_target_invalidates_the_sweep_preview() {
        let document = SourceDocument::parse(
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Cut preview">
  <sketch id="layout" label="Plate layout" plane="xy" offset="0 m">
    <profile id="plate"><rectangle x="0 m" y="0 m" width="60 mm" height="40 mm"/></profile>
    <profile id="hole"><circle x="8 mm" y="-6 mm" diameter="12 mm"/></profile>
  </sketch>
  <solid id="first" geometry="cad" position="0 0 0" rotation="0 0 0 1">
    <cad><extrude id="base" sketch="layout" profile="plate" depth="8 mm"/></cad>
  </solid>
  <solid id="second" geometry="cad" position="0.01 0 0" rotation="0 0 0 1">
    <cad><extrude id="base" sketch="layout" profile="plate" depth="8 mm"/></cad>
  </solid>
  <primary body="first"/>
</component>"#,
        )
        .unwrap();
        let assembly = component(&document);
        let id = |value| ObjectId::new(value).unwrap();
        let feature = id("extrusion");
        let stocks = assembly
            .solids
            .iter()
            .map(|solid| Stock {
                solid: solid.id.clone(),
                label: solid.id.to_string(),
                feature: feature.clone(),
                solid_from_component: crate::mechanics::relative(solid.pose, Pose::default()),
            })
            .collect();
        let mut task = Task::new(
            SweepKind::Extrusion,
            Target::Create {
                solid: id("new_solid"),
                mode: None,
                stocks,
                stock: None,
            },
            BTreeMap::new(),
        );
        let sketch = &assembly.sketches[0];
        task.choose(
            ProfileKey::new(sketch, &sketch.profiles[1]),
            sketch,
            assembly,
        );
        let new_solid = task.preview_input(assembly).unwrap();
        let Target::Create { mode, .. } = &mut task.target else {
            unreachable!();
        };
        *mode = Some(CadBooleanMode::Cut);
        assert!(task.preview_input(assembly).is_none());
        assert!(
            matches!(task.edits(&document, assembly), Err(error) if error == "Choose a target Solid.")
        );

        let Target::Create { stock, .. } = &mut task.target else {
            unreachable!();
        };
        *stock = Some(0);
        let first = task.preview_input(assembly).unwrap();
        assert_eq!(first.operation, new_solid.operation);
        assert!(first != new_solid);

        let Target::Create { stock, .. } = &mut task.target else {
            unreachable!();
        };
        *stock = Some(1);
        let second = task.preview_input(assembly).unwrap();
        assert!(second != first);
        assert_eq!(second.operation, first.operation);
        assert!(second.profile == first.profile);
        assert_eq!(task.replaced_solid(), Some(&id("second")));
        let edits = task.edits(&document, assembly).unwrap();
        let [
            Edit::AddCadBooleanSweep {
                solid,
                binding,
                mode,
                ..
            },
        ] = edits.as_slice()
        else {
            panic!("expected one Boolean sweep edit");
        };
        assert_eq!(solid, &id("second"));
        assert_eq!(*mode, CadBooleanMode::Cut);
        assert_eq!(binding.profile, id("hole"));
        assert_eq!(binding.solid_from_component.position, [-0.01, 0., 0.]);
        let result = document.apply(&edits[0]).unwrap();
        assert_eq!(component(&result).solids.len(), 2);
        let Geometry::Cad(cad) = &component(&result).solids[1].geometry else {
            panic!("expected CAD geometry");
        };
        assert_eq!(cad.features.len(), 1);
    }
}
