//! Solid operations bind one saved Component Sketch profile and rebuild before applying.
use super::{
    Dimensions, Editor, SweepDraft, SweepKind, cad_edit, egui, literal_length, theme, widgets,
};
use crate::source::{
    Assembly, CadAngle, CadAxis, CadBooleanMode, CadFeatureLength, CadLength, CadSketchBinding,
    CadSweep, CadSweepOperation, ComponentSketch, Edit, Pose, SketchProfile, Solid, SourceDocument,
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
        operation: CadSweepOperation,
        component_from_sketch: Pose,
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
    pub(super) target: Target,
    sweep: SweepDraft,
    dimensions: Dimensions,
    sketch_filter: Option<ObjectId>,
    preview: Option<Preview>,
    confirmation: Option<PreviewInput>,
    exact_text: Option<String>,
    exact_error: Option<String>,
    pub(super) manipulator: crate::construction::cad_canvas::Drag,
    pub(super) options_open: bool,
}

#[derive(PartialEq)]
struct PreviewInput {
    profile: ProfileKey,
    operation: CadSweepOperation,
    solid: ObjectId,
    boolean_mode: Option<CadBooleanMode>,
}

struct Preview {
    input: PreviewInput,
    state: PreviewState,
}

enum PreviewState {
    Waiting(Instant),
    Preparing(cad_edit::Build),
    Ready(cad_edit::Prepared),
    Failed(cad_edit::BuildFailure),
}

impl Task {
    pub(super) fn new(kind: SweepKind, target: Target, parameters: BTreeMap<String, f64>) -> Self {
        let sweep = SweepDraft::new(kind);
        let length = literal_length(sweep.length).expect("Default sweep length is supported");
        let operation = sweep
            .authored(length, None)
            .expect("Default sweep operation is supported");
        Self {
            key: None,
            target,
            sweep,
            dimensions: Dimensions::for_sweep(&operation, parameters),
            sketch_filter: None,
            preview: None,
            confirmation: None,
            exact_text: None,
            exact_error: None,
            manipulator: Default::default(),
            options_open: false,
        }
    }

    pub(super) fn edit(
        solid: &Solid,
        feature: &ObjectId,
        sweep: &CadSweep,
        solid_pose: Pose,
        parameters: BTreeMap<String, f64>,
        return_to_history: bool,
    ) -> Self {
        Self {
            key: Some(ProfileKey {
                sketch: sweep.binding.sketch.clone(),
                profile: sweep.binding.profile.clone(),
            }),
            target: Target::Edit {
                solid: solid.id.clone(),
                feature: feature.clone(),
                operation: sweep.operation.clone(),
                component_from_sketch: crate::mechanics::compose(
                    solid_pose,
                    sweep.binding.solid_from_component,
                ),
                return_to_history,
            },
            sweep: SweepDraft::from_cad(&sweep.operation),
            dimensions: Dimensions::for_sweep(&sweep.operation, parameters),
            sketch_filter: None,
            preview: None,
            confirmation: None,
            exact_text: None,
            exact_error: None,
            manipulator: Default::default(),
            options_open: false,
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
        matches!(self.target, Target::Create { .. }) && self.key.is_none()
    }

    pub(super) fn choose(
        &mut self,
        key: ProfileKey,
        sketch: &ComponentSketch,
        component: &Assembly,
    ) {
        let before = self.bound_profile(component).map_or(
            crate::source::CadSketchPlane::Principal(crate::source::CadPlane::Xy),
            |(sketch, _)| sketch.plane,
        );
        self.sweep.change_plane(before, sketch.plane);
        self.key = Some(key);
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
            Target::Create { mode: None, .. } => "Create Solid",
            Target::Create {
                mode: Some(mode), ..
            } => operation_label(Some(mode)),
            Target::Edit { .. } => "Apply",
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

    pub(super) fn profile_frame(&self, sketch: &ComponentSketch) -> Pose {
        let local = super::offset_plane(sketch.plane, sketch.offset.metres());
        if let Target::Edit {
            component_from_sketch,
            ..
        } = self.target
        {
            crate::mechanics::compose(component_from_sketch, local)
        } else {
            local
        }
    }

    pub(super) fn authored_operation(&self) -> Result<CadSweepOperation, String> {
        let original = match &self.target {
            Target::Edit { operation, .. } => Some(operation),
            _ => None,
        };
        self.sweep
            .authored(self.dimensions.sweep_length(), original)
    }

    pub(super) fn exact_number(&self) -> f64 {
        self.sweep
            .angle()
            .unwrap_or_else(|| self.dimensions.sweep_length().metres())
    }

    pub(super) fn set_exact_number(&mut self, value: f64) -> Result<(), &'static str> {
        if self.sweep.angle().is_some() {
            if CadAngle::literal_degrees(value).is_none() {
                return Err("Use an angle greater than 0° and at most 360°.");
            }
            self.sweep.set_angle(value);
        } else {
            let length = CadLength::literal_metres(value)
                .filter(|length| CadFeatureLength::ExtrusionDepth.valid_metres(length.metres()))
                .ok_or("Use a depth magnitude from 1 µm to 1,000 m.")?;
            if self.exact_number() != length.metres() {
                self.dimensions.set_length(0, length);
            }
        }
        Ok(())
    }

    pub(super) fn drag_number(&mut self, value: f64) {
        if self.set_exact_number(value).is_ok() {
            self.exact_text = None;
            self.exact_error = None;
        }
    }

    pub(super) fn can_drag(&self) -> bool {
        self.sweep.angle().is_some() || self.dimensions.sweep_length().is_literal()
    }

    pub(super) fn show_exact(&mut self, ui: &mut egui::Ui) -> (bool, bool) {
        let angle = self.sweep.angle().is_some();
        let label = if angle { "Angle" } else { "Depth" };
        let (unit, factor) = if angle {
            ("deg", 1.)
        } else {
            crate::ui::quantity::preferred(ui.ctx(), "m", 1.)
        };
        let mut spec = widgets::numeric::Spec::for_geometry(ui.ctx(), unit, 1.);
        spec.show_unit = true;
        spec.trim_trailing_zeros = true;
        if angle {
            spec.hard_range = Some(f64::MIN_POSITIVE..=360.);
        } else {
            super::sketch_length_spec(&mut spec);
            spec.hard_range = Some(-1000. / factor..=1000. / factor);
        }
        let mut text = self
            .exact_text
            .take()
            .unwrap_or_else(|| (self.exact_number() / factor).to_string());
        let id = ui.id().with("sweep-exact-value");
        let edit = ui
            .add_enabled_ui(self.can_drag(), |ui| {
                widgets::numeric::show(ui, id, label, None, &mut text, &spec, 112.)
            })
            .inner;
        if edit.changed {
            self.exact_error = spec
                .parse(&text)
                .and_then(|value| self.set_exact_number(value * factor).map_err(str::to_owned))
                .err();
        }
        if self.exact_error.is_some() || edit.focused.is_some() {
            self.exact_text = Some(text);
        }
        if let Some(response) = edit.response {
            response.on_disabled_hover_text(
                "This depth uses an expression. Edit it under Tool options.",
            );
        }
        (
            edit.apply && !edit.drag_stopped,
            edit.cancel && edit.focused.is_some(),
        )
    }

    pub(super) fn request_confirmation(&mut self, component: &Assembly) {
        let input = self.preview_input(component);
        self.confirmation = input.filter(|input| {
            self.preview.as_ref().is_none_or(|preview| {
                preview.input != *input || !matches!(preview.state, PreviewState::Failed(_))
            })
        });
    }

    pub(super) fn confirmation_ready(&self, component: &Assembly) -> bool {
        self.confirmation.is_some()
            && self.confirmation == self.preview_input(component)
            && self.prepared(component).is_some()
    }

    fn valid_fields(&self) -> bool {
        self.exact_error.is_none() && self.dimensions.valid()
    }

    pub(super) fn has_changes(&self) -> bool {
        if let Target::Edit { operation, .. } = &self.target {
            !self.valid_fields()
                || !self
                    .authored_operation()
                    .is_ok_and(|draft| &draft == operation)
        } else {
            self.key.is_some()
        }
    }

    fn preview_input(&self, component: &Assembly) -> Option<PreviewInput> {
        self.bound_profile(component)?;
        if !self.valid_fields() {
            return None;
        }
        let operation = self.authored_operation().ok()?;
        let boolean_mode = match &self.target {
            Target::Edit {
                operation: original,
                ..
            } if &operation == original => return None,
            Target::Create { mode, .. } => *mode,
            _ => None,
        };
        Some(PreviewInput {
            profile: self.key.clone()?,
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
        let input = self.preview_input(component);
        if self.confirmation != input {
            self.confirmation = None;
        }
        let Some(input) = input else {
            self.preview = None;
            return;
        };
        if self
            .preview
            .as_ref()
            .is_none_or(|preview| preview.input != input)
        {
            self.preview = Some(Preview {
                input,
                state: PreviewState::Waiting(now + PREVIEW_DELAY),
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
                self.preview.as_mut().unwrap().state = match edits
                    .and_then(|edits| cad_edit::prepare_for_definition(editor, owner, edits))
                {
                    Ok(job) => PreviewState::Preparing(job),
                    Err(error) => PreviewState::Failed(error.into()),
                };
                ctx.request_repaint();
            }
            PreviewState::Preparing(job) => {
                if let Some(result) = job.poll() {
                    preview.state = match result {
                        Ok(prepared) if prepared.solid(&preview.input.solid).is_some() => {
                            PreviewState::Ready(prepared)
                        }
                        Ok(_) => PreviewState::Failed(
                            "The preview contains no geometry for this Solid.".into(),
                        ),
                        Err(error) => PreviewState::Failed(error),
                    };
                    ctx.request_repaint();
                } else {
                    ctx.request_repaint_after(Duration::from_millis(50));
                }
            }
            PreviewState::Ready(_) => {}
            PreviewState::Failed(_) => self.confirmation = None,
        }
    }

    pub(super) fn prepared(&self, component: &Assembly) -> Option<&cad_edit::Prepared> {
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
        Some(prepared)
    }

    pub(super) fn failed_to_apply(&mut self, component: &Assembly, error: String) {
        self.preview = self.preview_input(component).map(|input| Preview {
            input,
            state: PreviewState::Failed(error.into()),
        });
    }

    #[cfg(test)]
    pub(super) fn failed_feature(&self) -> Option<&ObjectId> {
        let PreviewState::Failed(failure) = &self.preview.as_ref()?.state else {
            return None;
        };
        failure.feature.as_ref().map(|failed| &failed.feature)
    }

    pub(super) fn axis_crossing(&self) -> bool {
        matches!(self.preview.as_ref().map(|preview| &preview.state),
            Some(PreviewState::Failed(error)) if axis_crossing_error(&error.message))
    }

    pub(super) fn crossing_axis(&self, component: &Assembly) -> Option<(CadAxis, f64)> {
        let preview = self.preview.as_ref()?;
        if self.preview_input(component).as_ref() != Some(&preview.input) {
            return None;
        }
        match (&preview.state, &preview.input.operation) {
            (PreviewState::Failed(error), CadSweepOperation::Revolve { axis, offset, .. })
                if axis_crossing_error(&error.message) =>
            {
                Some((*axis, offset.metres()))
            }
            _ => None,
        }
    }

    pub(super) fn show_preview(&mut self, ui: &mut egui::Ui, component: &Assembly) {
        if let Some(error) = &self.exact_error {
            ui.colored_label(theme::ERROR.color(), error);
            return;
        }
        let Some(input) = self.preview_input(component) else {
            if self.key.is_some() && self.valid_fields() && !self.has_changes() {
                ui.weak("Current geometry");
            }
            return;
        };
        let Some(preview) = self
            .preview
            .as_ref()
            .filter(|preview| preview.input == input)
        else {
            super::task_progress(ui, "Updating preview…");
            ui.ctx().request_repaint();
            return;
        };
        match &preview.state {
            PreviewState::Waiting(_) => {
                super::task_progress(ui, "Updating preview…");
            }
            PreviewState::Preparing(build) => build.show(ui, "Preparing exact preview"),
            PreviewState::Ready(prepared) => {
                ui.colored_label(theme::SUCCESS.color(), "Exact preview");
                if let Some(solid) = prepared.solid(&preview.input.solid)
                    && let Some(feature) = &solid.geometry.feature
                {
                    use crate::assets::FeaturePreview;
                    let (label, color) = match feature {
                        FeaturePreview::Added(_) => ("Added material", crate::viewport::CAD_ADDED),
                        FeaturePreview::Removed(_) => {
                            ("Removed material", crate::viewport::CAD_REMOVED)
                        }
                        FeaturePreview::Edges(_) => {
                            unreachable!("sweeps do not prepare edge treatments")
                        }
                    };
                    super::cad_task::preview_swatch(ui, label, color);
                }
            }
            PreviewState::Failed(error) => {
                let crosses_axis = axis_crossing_error(&error.message);
                let missed_cut = self.sweep.kind() == SweepKind::Extrusion
                    && error.message.contains("The cut must remove material");
                let message = if crosses_axis {
                    "The dashed axis crosses the profile. Adjust Axis offset until the profile lies on one side."
                } else if missed_cut {
                    "The extrusion misses the target material. Flip direction or check the depth and profile."
                } else {
                    "Could not rebuild the feature."
                };
                ui.colored_label(theme::ERROR.color(), message);
                if let Some(failed) = &error.feature {
                    ui.label(format!("{} / {}", failed.solid, failed.feature));
                }
                widgets::dialog::disclosure(
                    ui,
                    "Details",
                    egui::Id::new("cad-preview-error"),
                    false,
                    |ui| {
                        ui.label(egui::RichText::new(&error.message).small());
                    },
                );
                if !crosses_axis
                    && !missed_cut
                    && widgets::button::action(ui, "Retry Preview", widgets::Action::Ordinary, true)
                        .clicked()
                {
                    self.preview = None;
                }
            }
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        document: &SourceDocument,
        component: &Assembly,
    ) {
        if let Target::Edit { solid, feature, .. } = &self.target {
            ui.label(format!("Target Solid · {}", document.object_name(solid)));
            if let Some(mode) = component.solids.iter().find_map(|candidate| {
                let crate::source::Geometry::Cad(cad) = &candidate.geometry else {
                    return None;
                };
                if &candidate.id != solid {
                    return None;
                }
                cad.features
                    .iter()
                    .find_map(|entry| match &entry.operation {
                        crate::source::CadOperation::Sweep { mode, .. }
                            if entry.id() == feature =>
                        {
                            Some(*mode)
                        }
                        _ => None,
                    })
            }) {
                ui.weak(operation_label(Some(mode)));
            }
        }
        if self.picking_profile() {
            ui.label("Click a closed profile in the viewport or choose it below.");
            ui.add_space(6.);
        }
        let choose_profile = matches!(self.target, Target::Create { .. })
            && (self.key.is_none() || self.profiles(component).nth(1).is_some());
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
        } else if let Some((sketch, profile)) = self.bound_profile(component) {
            ui.label(profile_label(sketch, profile));
        }
        self.show_operation(ui, component);
        let Some((sketch, _)) = self.bound_profile(component) else {
            return;
        };
        let before = self.dimensions.sweep_length();
        self.dimensions.choose_view(ui);
        self.sweep.show(ui, sketch.plane, &mut self.dimensions);
        if self.dimensions.sweep_length() != before && self.sweep.kind() == SweepKind::Extrusion {
            self.exact_text = None;
            self.exact_error = None;
        }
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
            operation: original,
            ..
        } = &self.target
        {
            return Ok(if &operation == original {
                Vec::new()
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
        let sweep = CadSweep::linked(binding, sketch, operation)?;
        if let Some((mode, stock)) = mode.zip(stock) {
            return Ok(vec![Edit::AddCadBooleanSweep {
                solid: stock.solid.clone(),
                feature: stock.feature.clone(),
                binding: sweep.binding,
                operation: sweep.operation,
                mode,
            }]);
        }
        if document.object_element(solid.as_str()).is_some() {
            return Err("The new Solid ID is no longer available.".into());
        }
        let base = ObjectId::new(sweep.operation.name()).expect("valid Solid operation ID");
        Ok(crate::construction::new_cad_sweep_edits(
            document,
            component,
            solid.clone(),
            None,
            base,
            sweep,
        ))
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
    error
        .trim_end()
        .ends_with("Sketch profile crosses the revolution axis")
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
    format!(
        "{} · {}",
        sketch.label,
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
            depth: CadLength::literal_metres(0.012).unwrap(),
            symmetric: false,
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
        sketch,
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
            offset: length(0.003),
            profiles: [("first", [0., 0.]), ("second", [0.1, -0.02])]
                .map(|(profile, center)| SketchProfile {
                    id: id(profile),
                    exterior: CadProfile::Rectangle {
                        size: [length(0.03), length(0.025)],
                        center: center.map(length),
                    },
                    cutouts: Vec::new(),
                })
                .into(),
            construction_lines: Vec::new(),
            open_paths: Vec::new(),
            equal_diameters: Vec::new(),
            line_constraints: Vec::new(),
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

        let operation = Task::edit(
            solid,
            cad.base.id(),
            sweep,
            solid.pose,
            BTreeMap::new(),
            true,
        );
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
