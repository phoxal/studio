//! Validate and rebuild a CAD source edit before admitting it as one Undo action.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use phoxal::model::identity::{InstanceId, ObjectId, SourceDigest};
use sha2::{Digest, Sha256};

use super::{Editor, Job, egui, theme};
use crate::{
    assets::{self, CadPreviewStage},
    imported::MAX_SOURCE_BYTES,
    model::Axis,
    source::{
        CadEdge, CadEdgeTreatment, CadGeometry, CadHoleCenter, CadHoleDepth, CadLength,
        CadRepetition, Definition, Edit, Geometry, Solid, SourceDocument,
    },
    ui::{quantity, widgets},
};
pub(super) use phoxal_tooling::project::LengthDisplayUnit;

#[derive(Default)]
pub(super) struct Review {
    pending: Option<Build>,
    pub(super) error: Option<BuildFailure>,
}

#[derive(Debug)]
pub(super) struct BuildFailure {
    pub(super) message: String,
    pub(super) feature: Option<FailedFeature>,
}

#[derive(Debug)]
pub(super) struct FailedFeature {
    pub(super) solid: ObjectId,
    pub(super) feature: ObjectId,
    pub(super) reason: Option<String>,
}

pub(super) fn feature_reason<'a>(diagnostic: &'a str, feature: &ObjectId) -> Option<&'a str> {
    let (_, reason) = diagnostic.split_once(&format!("CAD feature '{feature}':"))?;
    let reason = reason.lines().next()?.trim();
    (!reason.is_empty()).then_some(reason)
}

impl From<String> for BuildFailure {
    fn from(message: String) -> Self {
        Self {
            message,
            feature: None,
        }
    }
}

impl From<&str> for BuildFailure {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

pub(super) struct Preview<Input = PreviewInput> {
    input: Option<Input>,
    build_at: Option<Instant>,
    state: PreviewState,
    previous: Option<Box<Prepared>>,
    apply_on_ready: bool,
}

impl<Input> Default for Preview<Input> {
    fn default() -> Self {
        Self {
            input: None,
            build_at: None,
            state: PreviewState::default(),
            previous: None,
            apply_on_ready: false,
        }
    }
}

#[derive(Default)]
enum PreviewState {
    #[default]
    Editing,
    Building(Build),
    Ready(Box<Prepared>),
    Accepting(Box<Prepared>),
}

#[derive(PartialEq)]
pub(super) enum PreviewInput {
    Hole(Axis, CadHoleCenter, CadLength, CadHoleDepth),
    Shell(Vec<Axis>, CadLength),
    Edges(Vec<CadEdge>, CadEdgeTreatment, bool),
    Repeat(ObjectId, CadRepetition, bool),
}

impl PreviewInput {
    pub(super) fn edit(&self, solid: &ObjectId, feature: &ObjectId) -> Edit {
        let solid = solid.clone();
        let feature = feature.clone();
        match self {
            Self::Hole(side, center, diameter, depth) => Edit::AddCadHole {
                solid,
                feature,
                side: *side,
                center: center.clone(),
                diameter: diameter.clone(),
                depth: depth.clone(),
            },
            Self::Shell(openings, thickness) => Edit::AddCadShell {
                solid,
                feature,
                openings: openings.clone(),
                thickness: thickness.clone(),
            },
            Self::Edges(edges, treatment, true) => Edit::SetCadEdgeTreatment {
                solid,
                feature,
                edges: edges.clone(),
                treatment: treatment.clone(),
            },
            Self::Edges(edges, treatment, false) => Edit::AddCadEdgeTreatment {
                solid,
                feature,
                edges: edges.clone(),
                treatment: treatment.clone(),
            },
            Self::Repeat(source, placement, true) => Edit::SetCadRepetition {
                solid,
                feature,
                source: source.clone(),
                placement: placement.clone(),
            },
            Self::Repeat(source, placement, false) => Edit::AddCadRepetition {
                solid,
                feature,
                source: source.clone(),
                placement: placement.clone(),
            },
        }
    }
}

impl<Input: PartialEq> Preview<Input> {
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(super) fn update(
        &mut self,
        ui: &egui::Ui,
        input: Option<Input>,
        feedback: &mut Option<PreviewError>,
        prepare: impl FnOnce(&Input) -> Result<Build, String>,
    ) {
        if self.input != input {
            let state = std::mem::take(&mut self.state);
            if input.is_none() {
                self.previous = None;
            } else if let PreviewState::Ready(prepared) = state {
                self.previous = Some(prepared);
            }
            self.apply_on_ready = false;
            if input.is_some() || matches!(feedback, Some(PreviewError::Build(_))) {
                *feedback = None;
            }
            self.build_at = input
                .as_ref()
                .map(|_| Instant::now() + Duration::from_millis(100));
            self.input = input;
        }
        if let Some(at) = self.build_at {
            if let Some(remaining) = at.checked_duration_since(Instant::now()) {
                ui.ctx().request_repaint_after(remaining);
                return;
            }
            self.build_at = None;
            if let Some(input) = &self.input {
                match prepare(input) {
                    Ok(job) => self.state = PreviewState::Building(job),
                    Err(error) => {
                        self.previous = None;
                        *feedback = Some(PreviewError::Action(error));
                    }
                }
                ui.ctx().request_repaint();
            }
        }
    }

    pub(super) fn ready(&self) -> bool {
        matches!(
            self.state,
            PreviewState::Ready(_) | PreviewState::Accepting(_)
        )
    }

    pub(super) fn building(&self) -> bool {
        matches!(self.state, PreviewState::Building(_))
    }

    pub(super) fn pending(&self) -> bool {
        self.build_at.is_some() || self.building()
    }

    pub(super) fn actions(&self, ui: &mut egui::Ui, primary: &str) -> super::cad_task::Actions {
        let progress = self.pending().then_some(if self.previous.is_some() {
            "Updating exact preview"
        } else {
            "Preparing exact preview"
        });
        if self.building() {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        super::cad_task::actions_with_progress(ui, primary, self.ready(), "Cancel", progress)
    }

    pub(super) fn progress(&self, ui: &mut egui::Ui) {
        if let PreviewState::Building(build) = &self.state {
            build.show(ui, "Preparing exact preview");
        }
    }

    pub(super) fn apply(&mut self) {
        if matches!(self.state, PreviewState::Ready(_))
            && let PreviewState::Ready(prepared) = std::mem::take(&mut self.state)
        {
            self.state = PreviewState::Accepting(prepared);
        }
    }

    pub(super) fn apply_when_ready(&mut self) -> bool {
        if self.ready() {
            self.apply();
            true
        } else if self.pending() {
            self.apply_on_ready = true;
            true
        } else {
            false
        }
    }

    pub(super) fn solid(
        &self,
        id: &ObjectId,
        pose: crate::source::Pose,
    ) -> Option<super::SolidPreview<'_>> {
        let candidate = self.prepared()?.solid(id)?;
        Some(super::SolidPreview {
            replace: Some(&candidate.solid.id),
            solid: &candidate.solid,
            pose,
            geometry: &candidate.geometry,
        })
    }

    pub(super) fn prepared(&self) -> Option<&Prepared> {
        match &self.state {
            PreviewState::Ready(prepared) | PreviewState::Accepting(prepared) => Some(prepared),
            _ => self.previous.as_deref(),
        }
    }

    pub(super) fn poll(
        &mut self,
        editor: &mut Editor,
        owner: &Path,
        revision: SourceDigest,
    ) -> Result<bool, PreviewError> {
        match &mut self.state {
            PreviewState::Building(job) => {
                if let Some(result) = job.poll() {
                    self.state = PreviewState::Editing;
                    self.previous = None;
                    let apply = std::mem::take(&mut self.apply_on_ready);
                    let prepared = result.map_err(PreviewError::Build)?;
                    if apply {
                        admit(editor, owner, revision, prepared).map_err(PreviewError::Action)?;
                        return Ok(true);
                    }
                    self.state = PreviewState::Ready(Box::new(prepared));
                }
            }
            PreviewState::Accepting(_) => {
                let PreviewState::Accepting(prepared) = std::mem::take(&mut self.state) else {
                    unreachable!()
                };
                admit(editor, owner, revision, *prepared).map_err(PreviewError::Action)?;
                return Ok(true);
            }
            _ => {}
        }
        Ok(false)
    }
}

pub(super) enum PreviewError {
    Build(BuildFailure),
    Action(String),
}

impl PreviewError {
    pub(super) fn message(&self) -> &str {
        match self {
            Self::Build(failure) => &failure.message,
            Self::Action(message) => message,
        }
    }
}

pub(super) struct Build {
    job: Job<Prepared, BuildFailure>,
    solids: Vec<String>,
    progress: Arc<Mutex<(usize, CadPreviewStage)>>,
}

impl Build {
    pub(super) fn poll(&mut self) -> Option<Result<Prepared, BuildFailure>> {
        self.job.poll()
    }

    pub(super) fn show(&self, ui: &mut egui::Ui, heading: &str) {
        let (index, stage) = *self
            .progress
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let detail = match stage {
            CadPreviewStage::ReadInputs => "Checking the CAD inputs…",
            CadPreviewStage::Evaluate => "Evaluating the Solid’s feature history…",
            CadPreviewStage::PrepareDisplay => "Preparing the shaded geometry and edges…",
            CadPreviewStage::Validate => "Checking the rebuilt geometry…",
        };
        let subject = (self.solids.len() > 1).then(|| {
            format!(
                "{} of {} · {}",
                index + 1,
                self.solids.len(),
                self.solids[index]
            )
        });
        widgets::progress::status(ui, heading, subject.as_deref(), detail, 14.);
        ui.ctx().request_repaint_after(Duration::from_millis(50));
    }
}

pub(super) struct Prepared {
    owner: PathBuf,
    scope: Vec<InstanceId>,
    revision: SourceDigest,
    edits: Vec<Edit>,
    solids: Vec<PreparedSolid>,
}

pub(super) struct PreparedSolid {
    pub(super) solid: Solid,
    pub(super) geometry: assets::PreparedCad,
}

impl Prepared {
    pub(super) fn solids(&self) -> impl Iterator<Item = &PreparedSolid> {
        self.solids.iter()
    }

    pub(super) fn solid(&self, id: &ObjectId) -> Option<&PreparedSolid> {
        self.solids
            .iter()
            .find(|candidate| candidate.solid.id == *id)
    }
}

impl Review {
    pub(super) fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn progress(&self, ui: &mut egui::Ui) {
        if let Some(build) = &self.pending {
            build.show(ui, "Rebuilding CAD geometry");
        }
    }

    pub(super) fn diagnostic(&self, ui: &mut egui::Ui) {
        if let Some(error) = &self.error {
            ui.colored_label(theme::ERROR.color(), &error.message);
        }
    }

    pub(super) fn start(
        &mut self,
        editor: &Editor,
        owner: &Path,
        solid: &ObjectId,
        edits: Vec<Edit>,
    ) {
        self.start_review(prepare_solid(editor, owner, solid, None, edits));
    }

    pub(super) fn start_for_definition(&mut self, editor: &Editor, owner: &Path, edits: Vec<Edit>) {
        self.start_review(prepare_for_definition(editor, owner, edits));
    }

    fn start_review(&mut self, job: Result<Build, String>) {
        match job {
            Ok(job) => {
                self.pending = Some(job);
                self.error = None;
            }
            Err(error) => self.error = Some(error.into()),
        }
    }

    pub(super) fn poll(
        &mut self,
        editor: &mut Editor,
        owner: &Path,
        _solid: &ObjectId,
        revision: SourceDigest,
    ) -> bool {
        self.poll_definition(editor, owner, revision)
    }

    pub(super) fn poll_definition(
        &mut self,
        editor: &mut Editor,
        owner: &Path,
        revision: SourceDigest,
    ) -> bool {
        let Some(result) = self.pending.as_mut().and_then(Build::poll) else {
            return false;
        };
        self.pending = None;
        let result = result.and_then(|prepared| {
            admit(editor, owner, revision, prepared).map_err(BuildFailure::from)
        });
        match result {
            Ok(()) => true,
            Err(error) => {
                self.error = Some(error);
                false
            }
        }
    }
}

pub(super) fn prepare_solid(
    editor: &Editor,
    owner: &Path,
    solid: &ObjectId,
    base_digest: Option<[u8; 32]>,
    edits: Vec<Edit>,
) -> Result<Build, String> {
    prepare(editor, owner, Some((solid, base_digest)), edits)
}

/// Prepare the exact changed Solids of an edit without modifying the authoring session.
pub(super) fn prepare_for_definition(
    editor: &Editor,
    owner: &Path,
    edits: Vec<Edit>,
) -> Result<Build, String> {
    prepare(editor, owner, None, edits)
}

fn prepare(
    editor: &Editor,
    owner: &Path,
    only: Option<(&ObjectId, Option<[u8; 32]>)>,
    edits: Vec<Edit>,
) -> Result<Build, String> {
    if editor.active.as_deref() != Some(owner) || !editor.editable() {
        return Err("Open the owning Component to edit its CAD geometry.".into());
    }
    let document = editor
        .document()
        .ok_or("Open the owning Component to edit its CAD geometry.")?;
    let revision = document.digest();
    let scope = editor.occurrence.clone();
    let updated = edits
        .iter()
        .try_fold(document.as_ref().clone(), |source, edit| {
            source.apply(edit).map_err(|error| error.to_string())
        })?;
    let selected = if let Some((id, base_digest)) = only {
        vec![(id, base_digest)]
    } else {
        let Definition::Assembly(component) = updated.definition() else {
            return Err("CAD geometry belongs to an integrated Component.".into());
        };
        component
            .solids
            .iter()
            .filter(|solid| {
                matches!(solid.geometry, Geometry::Cad(_))
                    && source_solid(&document, &solid.id)
                        .ok()
                        .map(|old| &old.geometry)
                        != Some(&solid.geometry)
            })
            .map(|solid| (&solid.id, None))
            .collect()
    };
    let recipes = selected
        .into_iter()
        .map(|(id, base_digest)| {
            let solid = source_solid(&updated, id)?;
            if !matches!(solid.geometry, Geometry::Cad(_)) {
                return Err("The Solid's CAD geometry is unavailable.".into());
            }
            let key =
                assets::key(owner, &solid.geometry).ok_or("Could not identify the CAD asset.")?;
            let input = key.input_path().map(Path::to_owned);
            if let Some(path) = &input
                && !editor.resolved.as_ref().is_some_and(|root| {
                    root.assets.contains(path)
                        && root
                            .definitions
                            .get(owner)
                            .is_some_and(|source| path.starts_with(&source.package))
                })
            {
                return Err("The CAD base file must remain inside its owning package.".into());
            }
            let mut previews = edits.iter().rev().filter_map(|edit| match edit {
                Edit::AddCadBooleanSweep { solid, mode, .. } if solid == id => Some(match mode {
                    crate::source::CadBooleanMode::Add => assets::FeaturePreviewKind::Added,
                    _ => assets::FeaturePreviewKind::Removed,
                }),
                Edit::AddCadEdgeTreatment { solid, .. } if solid == id => {
                    Some(assets::FeaturePreviewKind::Edges)
                }
                Edit::SetCadEdgeTreatment { solid: target, feature, .. }
                    if target == id
                        && matches!(&solid.geometry, Geometry::Cad(cad)
                            if cad.active_features().last().is_some_and(|last| last.id() == feature)) =>
                {
                    Some(assets::FeaturePreviewKind::Edges)
                }
                _ => None,
            });
            let feature_preview = previews.next().filter(|_| previews.next().is_none());
            Ok((
                solid.clone(),
                updated.object_name(id),
                input,
                base_digest,
                feature_preview,
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let owner = owner.to_owned();
    let solids = recipes.iter().map(|(_, name, ..)| name.clone()).collect();
    let progress = Arc::new(Mutex::new((0, CadPreviewStage::ReadInputs)));
    let worker_progress = Arc::clone(&progress);
    let job = Job::spawn_with_error(move |cancel| {
        let mut solids = Vec::with_capacity(recipes.len());
        let mut retained = 0;
        for (index, (solid, name, input, base_digest, feature_preview)) in
            recipes.into_iter().enumerate()
        {
            let Geometry::Cad(cad) = &solid.geometry else {
                unreachable!("prepared CAD recipe");
            };
            let report = |stage| {
                *worker_progress
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = (index, stage);
                crate::preparation::wake();
            };
            let geometry = assets::prepare_cad_preview(
                &owner,
                cad,
                input.as_deref(),
                feature_preview,
                &cancel,
                report,
            )
            .map_err(|error| BuildFailure {
                message: format!("{name} · {}", error.message),
                feature: error.feature.map(|feature| FailedFeature {
                    solid: solid.id.clone(),
                    reason: feature_reason(&error.message, &feature).map(str::to_owned),
                    feature,
                }),
            })?;
            report(CadPreviewStage::Validate);
            if base_digest.is_some_and(|digest| digest != geometry.asset.input_digest()) {
                return Err(
                    "The CAD base changed. Rebuild the Solid and select the edge again.".into(),
                );
            }
            retained += geometry.retained_bytes();
            if retained > assets::MAX_PREPARED_BYTES {
                return Err("Asset closure exceeds 256 MiB prepared bound".into());
            }
            solids.push(PreparedSolid { solid, geometry });
        }
        Ok(Prepared {
            owner,
            scope,
            revision,
            edits,
            solids,
        })
    });
    Ok(Build {
        job,
        solids,
        progress,
    })
}

fn source_solid<'a>(document: &'a SourceDocument, id: &ObjectId) -> Result<&'a Solid, String> {
    if let Definition::Assembly(component) = document.definition()
        && let Some(solid) = component.solids.iter().find(|solid| solid.id == *id)
    {
        return Ok(solid);
    }
    Err("The Solid's CAD geometry is unavailable.".into())
}

/// Commit the same edits and asset receipts that produced the preview.
pub(super) fn admit(
    editor: &mut Editor,
    owner: &Path,
    revision: SourceDigest,
    prepared: Prepared,
) -> Result<(), String> {
    if prepared.owner != owner
        || prepared.revision != revision
        || editor.occurrence != prepared.scope
        || editor.active.as_deref() != Some(owner)
        || !editor.editable()
        || !editor
            .document()
            .is_some_and(|document| document.digest() == revision)
    {
        return Err("Source changed. Reopen the CAD edit and try again.".into());
    }
    for solid in &prepared.solids {
        if let Some(path) = solid.geometry.key.input_path() {
            let current =
                crate::file_io::read(path, MAX_SOURCE_BYTES).map_err(|error| error.to_string())?;
            if <[u8; 32]>::from(Sha256::digest(current)) != solid.geometry.asset.input_digest() {
                return Err(
                    "The CAD base changed. Reopen the Solid to rebuild against the current asset."
                        .into(),
                );
            }
        }
    }
    let warning = editor.apply_to_checked(owner, &prepared.edits, |candidate| {
        for solid in &prepared.solids {
            let current = assets::key(owner, &source_solid(candidate, &solid.solid.id)?.geometry);
            if current.as_ref() != Some(&solid.geometry.key) {
                return Err("CAD geometry changed during preparation. Retry the edit.".into());
            }
        }
        Ok(())
    })?;
    for solid in prepared.solids {
        editor
            .assets
            .ready
            .insert(solid.geometry.key, solid.geometry.asset);
    }
    if let Some(warning) = warning {
        editor.fail(warning);
    }
    Ok(())
}

pub(super) fn next_feature(cad: &CadGeometry, stem: &str) -> ObjectId {
    let taken = std::iter::once(cad.base.id())
        .chain(cad.features.iter().map(|feature| feature.id()))
        .collect::<BTreeSet<_>>();
    (1..)
        .map(|index| {
            let name = if index == 1 {
                stem.to_owned()
            } else {
                format!("{stem}-{index}")
            };
            ObjectId::new(name).expect("valid CAD feature ID")
        })
        .find(|id| !taken.contains(id))
        .expect("available CAD feature ID")
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct LengthInput {
    unit: LengthDisplayUnit,
    text: String,
}

impl LengthInput {
    pub(super) fn new(metres: f64, unit: LengthDisplayUnit) -> Self {
        Self {
            unit,
            text: (metres / unit.metres_per_unit()).to_string(),
        }
    }

    pub(super) fn from_source(
        length: &CadLength,
        unit: LengthDisplayUnit,
        parameters: &BTreeMap<String, f64>,
    ) -> Self {
        let expression = length.expression().trim();
        if length.is_literal()
            || CadLength::from_display_expression(expression, parameters, unit)
                .is_ok_and(|value| value.expression() != expression)
        {
            Self::new(length.metres(), unit)
        } else {
            Self {
                unit,
                text: expression.to_owned(),
            }
        }
    }

    pub(super) fn unit(&self) -> LengthDisplayUnit {
        self.unit
    }

    pub(super) fn changed_from(&self, metres: f64) -> bool {
        self.text.trim().parse::<f64>() != Ok(metres / self.unit.metres_per_unit())
    }

    pub(super) fn set_from_pointer(&mut self, ctx: &egui::Context, metres: f64) -> bool {
        let value = metres / self.unit.metres_per_unit();
        let decimals = quantity::geometry_decimals(ctx, self.unit.as_str()).unwrap_or(3);
        let text = quantity::compact_trimmed(value, decimals);
        if self.text == text {
            return false;
        }
        self.text = text;
        true
    }

    pub(super) fn edit(
        &mut self,
        ui: &mut egui::Ui,
        label: &str,
        field: fn(&mut egui::Ui, &str, &mut String) -> egui::Response,
    ) -> bool {
        let unit = self.unit.as_str();
        field(ui, &format!("{label} ({unit})"), &mut self.text)
            .on_hover_text(format!(
                "Numbers use {unit}. You can also enter a unit or a CAD parameter."
            ))
            .changed()
    }

    pub(super) fn parse(&self, parameters: &BTreeMap<String, f64>) -> Result<CadLength, String> {
        CadLength::from_display_expression(&self.text, parameters, self.unit)
    }

    pub(super) fn positive(
        &self,
        ui: &mut egui::Ui,
        parameters: &BTreeMap<String, f64>,
    ) -> Option<CadLength> {
        self.show_validated(
            ui,
            parameters,
            |length| length >= 1e-6,
            "Use a length from 1 µm to 1,000 m.",
        )
    }

    pub(super) fn signed(
        &self,
        ui: &mut egui::Ui,
        parameters: &BTreeMap<String, f64>,
        minimum_magnitude: f64,
    ) -> Option<CadLength> {
        self.show_validated(
            ui,
            parameters,
            |length| length.abs() >= minimum_magnitude,
            "Use a spacing from 1 µm to 1,000 m in magnitude.",
        )
    }

    fn show_validated(
        &self,
        ui: &mut egui::Ui,
        parameters: &BTreeMap<String, f64>,
        valid: impl FnOnce(f64) -> bool,
        invalid_length: &str,
    ) -> Option<CadLength> {
        let length = match self.parse(parameters) {
            Ok(length) if valid(length.metres()) => length,
            Ok(_) => {
                ui.colored_label(theme::ERROR.color(), invalid_length);
                return None;
            }
            Err(error) => {
                ui.colored_label(theme::ERROR.color(), error);
                return None;
            }
        };
        self.show_evaluated(ui, &length);
        Some(length)
    }

    pub(super) fn show_evaluated(&self, ui: &mut egui::Ui, length: &CadLength) {
        let text = self.text.trim();
        if text.parse::<f64>().is_err() {
            let value = quantity::display_length(ui.ctx(), length.metres());
            if text != value {
                ui.weak(value);
            }
        }
    }
}

pub(super) fn side_name(side: Axis) -> &'static str {
    match side {
        Axis::PositiveX => "Front (+X)",
        Axis::NegativeX => "Rear (−X)",
        Axis::PositiveY => "Left (+Y)",
        Axis::NegativeY => "Right (−Y)",
        Axis::PositiveZ => "Top (+Z)",
        Axis::NegativeZ => "Bottom (−Z)",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{thread, time::Instant};

    #[test]
    fn rebuild_progress_names_the_current_solid_and_changes_with_the_worker_stage() {
        let progress = Arc::new(Mutex::new((0, CadPreviewStage::ReadInputs)));
        let build = Build {
            job: Job::spawn_with_error(|_| Err("Synthetic worker".into())),
            solids: vec!["Enclosure".into(), "Cover".into()],
            progress: progress.clone(),
        };
        let ctx = crate::ui_qualification::context();
        let render = |ctx: &egui::Context| {
            let output = ctx.run_ui(egui::RawInput::default(), |ui| {
                build.show(ui, "Rebuilding CAD geometry");
            });
            let labels = output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .filter_map(|(_, node)| node.label().or_else(|| node.value()).map(str::to_owned))
                .collect::<BTreeSet<_>>();
            output.drop_without_applying_deltas();
            labels
        };
        let initial = render(&ctx);
        assert!(initial.contains("1 of 2 · Enclosure"));
        assert!(initial.contains("Checking the CAD inputs…"));
        *progress.lock().unwrap() = (1, CadPreviewStage::Evaluate);
        let evaluating = render(&ctx);
        assert!(evaluating.contains("2 of 2 · Cover"));
        assert!(evaluating.contains("Evaluating the Solid’s feature history…"));
        assert!(!evaluating.contains("Checking the CAD inputs…"));
    }

    #[test]
    fn cad_dimension_input_preserves_physical_units_and_parameter_expressions() {
        let parameters = BTreeMap::from([("stock_width".into(), 0.04)]);
        for (unit, input, authored) in [
            (LengthDisplayUnit::Millimetres, "4 + 2", "6 mm"),
            (LengthDisplayUnit::Metres, "0.006", "0.006 m"),
            (LengthDisplayUnit::Metres, "6 mm", "6 mm"),
            (
                LengthDisplayUnit::Millimetres,
                "stock_width / 2",
                "stock_width / 2",
            ),
        ] {
            let mut field = LengthInput::new(0.006, unit);
            assert!(!field.changed_from(0.006));
            field.text = input.into();
            let length = field.parse(&parameters).unwrap();
            let expected = if input == "stock_width / 2" {
                0.02
            } else {
                0.006
            };
            assert_eq!(length.metres(), expected);
            assert_eq!(length.expression(), authored);
            assert_eq!(
                CadLength::parse_expression(authored, &parameters).unwrap(),
                length
            );
            field.text = "2 s".into();
            assert!(field.parse(&parameters).is_err());
        }
    }

    #[test]
    fn pointer_dimensions_use_the_same_physical_precision_in_both_units() {
        let ctx = egui::Context::default();
        let metres = 0.004168757403387622;
        for (unit, expected) in [
            (LengthDisplayUnit::Millimetres, "4.169"),
            (LengthDisplayUnit::Metres, "0.004169"),
        ] {
            let mut field = LengthInput::new(0.002, unit);
            assert!(field.set_from_pointer(&ctx, metres));
            assert_eq!(field.text, expected);
            assert!(!field.set_from_pointer(&ctx, metres + 1e-8));
            assert!((field.parse(&BTreeMap::new()).unwrap().metres() - 0.004169).abs() < 1e-12);
        }
    }

    fn prepared(mut job: Build) -> Prepared {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if let Some(result) = job.poll() {
                return result.unwrap();
            }
            assert!(Instant::now() < deadline, "CAD preparation did not finish");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn prepared_edits_are_detached_and_cannot_be_admitted_at_a_newer_revision() {
        let (_temp, mut editor, _, _) = super::super::qualification::fixture(0.4);
        let owner = editor.active.clone().unwrap();
        let original = editor.document().unwrap();
        let capture = |expression: &str| {
            prepared(
                prepare_for_definition(
                    &editor,
                    &owner,
                    vec![Edit::SetComponentCadParameter {
                        name: "width".into(),
                        expression: expression.into(),
                    }],
                )
                .unwrap(),
            )
        };
        let first = capture("10 mm");
        let second = capture("20 mm");
        assert_eq!(editor.document().unwrap().digest(), original.digest());
        assert_eq!(std::fs::read_to_string(&owner).unwrap(), original.source());

        admit(&mut editor, &owner, original.digest(), first).unwrap();
        let changed = editor.document().unwrap();
        assert!(changed.source().contains("value=\"10 mm\""));
        assert!(admit(&mut editor, &owner, changed.digest(), second).is_err());
        assert_eq!(editor.document().unwrap().digest(), changed.digest());
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        assert_eq!(editor.document().unwrap().digest(), original.digest());
    }
}
