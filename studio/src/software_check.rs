//! Rust contract checks and simulation builds for the active authored System.
pub(crate) mod build;
pub(crate) mod compatibility;
mod freshness;
pub(crate) mod hardware;
pub(crate) mod semantic;

use freshness::{RustFreshness, Status as RustStatus};

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use bevy_egui::egui;
use phoxal::model::identity::SourceDigest;

use crate::{
    app::Editor,
    linux_setup::Stage,
    powered::build::composition,
    preparation::Job,
    resolution::{self, Overlay, ResolvedRoot},
    source::{Controller, Definition, Kind, Program, RelativeOccurrencePath, SourceDocument},
    ui::{theme, widgets},
};

#[derive(Clone, PartialEq, Eq)]
struct Target {
    session: PathBuf,
    system: PathBuf,
}

impl Target {
    fn document(editor: &Editor) -> Option<(Self, Arc<SourceDocument>)> {
        let session = editor.session.as_ref()?;
        let system = editor.active.as_ref()?;
        let document = &session.files().get(system)?.document;
        (document.kind() == Kind::System).then(|| {
            (
                Self {
                    session: session.entry.clone(),
                    system: system.clone(),
                },
                document.clone(),
            )
        })
    }

    fn current(editor: &Editor) -> Option<(Self, SourceDigest)> {
        Self::document(editor).map(|(target, document)| (target, document.digest()))
    }
}

enum Outcome {
    NoSoftware,
    Checked { passed: bool, diagnostics: String },
}

struct Pending {
    target: Target,
    document: Arc<SourceDocument>,
    job: Job<CheckResult>,
    progress: CheckProgress,
}

#[derive(Clone, Default)]
pub(crate) struct CheckProgress(Arc<Mutex<Option<Stage>>>);

impl CheckProgress {
    pub(crate) fn stage(&self) -> Option<Stage> {
        *self.0.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub(crate) fn update(&self, stage: Option<Stage>) {
        *self.0.lock().unwrap_or_else(|error| error.into_inner()) = stage;
        crate::preparation::wake();
    }
}

struct CheckInputs {
    definitions: Vec<(PathBuf, SourceDigest)>,
    manifests: BTreeMap<PathBuf, SourceDigest>,
}

impl CheckInputs {
    fn capture(root: &ResolvedRoot) -> Self {
        Self {
            definitions: root
                .definitions
                .iter()
                .map(|(path, definition)| (path.clone(), definition.document.digest()))
                .collect(),
            manifests: root.project_manifests.clone(),
        }
    }

    fn current(&self, root: &ResolvedRoot) -> bool {
        self.current_except(root, None)
    }

    fn current_except(&self, root: &ResolvedRoot, except: Option<&Path>) -> bool {
        self.manifests
            .iter()
            .all(|(path, digest)| root.project_manifests.get(path) == Some(digest))
            && self.definitions.iter().all(|(path, digest)| {
                Some(path.as_path()) == except
                    || root
                        .definitions
                        .get(path)
                        .is_some_and(|definition| definition.document.digest() == *digest)
            })
    }
}

struct CheckResult {
    inputs: CheckInputs,
    rust: Option<RustFreshness>,
    outcome: Outcome,
    inventory: Option<Result<composition::Inventory, String>>,
}

struct Report {
    target: Target,
    document: Arc<SourceDocument>,
    inputs: Option<CheckInputs>,
    rust: Option<RustFreshness>,
    outcome: Outcome,
    inventory: Option<Result<composition::Inventory, String>>,
    checked_revision: Option<(u64, SourceStatus)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SourceStatus {
    Current,
    Rewired,
    SettingsEdited,
    Outdated,
}

impl Report {
    fn source_status(
        &mut self,
        current: &SourceDocument,
        root: Option<&ResolvedRoot>,
        revision: u64,
    ) -> SourceStatus {
        if let Some((checked, status)) = self.checked_revision
            && checked == revision
        {
            return status;
        }
        let status = if self.document.source() == current.source()
            && self
                .inputs
                .as_ref()
                .is_none_or(|inputs| root.is_some_and(|root| inputs.current(root)))
        {
            SourceStatus::Current
        } else if let Some((inputs, root)) = self.inputs.as_ref().zip(root)
            && root.is_valid()
            && inputs.current_except(root, Some(&self.target.system))
        {
            contract_edits(&self.document, current).unwrap_or(SourceStatus::Outdated)
        } else {
            SourceStatus::Outdated
        };
        self.checked_revision = Some((revision, status));
        status
    }
}

/// Wiring and settings overrides change validation without redefining checked Rust fields.
fn contract_edits(before: &SourceDocument, after: &SourceDocument) -> Option<SourceStatus> {
    let (Definition::Assembly(before_assembly), Definition::Assembly(after_assembly)) =
        (before.definition(), after.definition())
    else {
        return None;
    };
    if before.header() != after.header() || before.materials() != after.materials() {
        return None;
    }
    let mut assembly = before_assembly.as_ref().clone();
    assembly
        .integration
        .connections
        .clone_from(&after_assembly.integration.connections);
    if &assembly == after_assembly.as_ref() {
        return Some(SourceStatus::Rewired);
    }
    let before = &mut assembly.integration;
    let after = &after_assembly.integration;
    for (old, new) in before.behaviors.iter_mut().zip(&after.behaviors) {
        old.settings.clone_from(&new.settings);
    }
    if let (Some(Controller::Program(old)), Some(Controller::Program(new))) =
        (&mut before.controller, &after.controller)
    {
        old.settings.clone_from(&new.settings);
    }
    (&assembly == after_assembly.as_ref()).then_some(SourceStatus::SettingsEdited)
}

#[derive(Default)]
pub(crate) struct State {
    pending: Option<Pending>,
    last: Option<Report>,
    compatibility: Option<compatibility::Search>,
    semantic: Option<semantic::Review>,
    build: build::State,
    hardware: hardware::State,
}

pub(crate) fn building(editor: &Editor) -> bool {
    editor.software_check.pending.is_some()
}

pub(crate) fn build_pending(editor: &Editor) -> bool {
    build::building(editor) || hardware::running(editor)
}

/// Presentation of the last successful check remains stable while its Rust inputs are rechecked.
/// Final connection admission verifies the compiler witness separately.
pub(crate) fn last_check_passed_for_source(editor: &mut Editor) -> bool {
    matching_success(editor, false).is_some()
}

/// List declared ports from the last check, including after a wiring or settings edit.
/// Connecting a pair still requires an independent review of the exact current sources.
pub(crate) fn displayed_ports(editor: &mut Editor) -> &[composition::CheckedPort] {
    displayed_inventory(editor).map_or(&[], |inventory| &inventory.ports)
}

pub(crate) fn displayed_settings<'a>(
    editor: &'a mut Editor,
    program: &Program,
) -> Option<&'a [composition::CheckedSetting]> {
    let owner = RelativeOccurrencePath::parse(program.id.as_str())?;
    Some(displayed_inventory(editor)?.settings.get(&owner)?)
}

pub(crate) fn displayed_inventory(editor: &mut Editor) -> Option<&composition::Inventory> {
    matching_success(editor, true)?
        .inventory
        .as_ref()?
        .as_ref()
        .ok()
}

fn matching_success(editor: &mut Editor, allow_source_edits: bool) -> Option<&Report> {
    let (target, document) = Target::document(editor)?;
    let report = editor
        .software_check
        .last
        .as_mut()
        .filter(|report| report.target == target)?;
    let source = report.source_status(&document, editor.resolved.as_ref(), editor.revision);
    (matches!(report.outcome, Outcome::Checked { passed: true, .. })
        && (source == SourceStatus::Current
            || allow_source_edits && source != SourceStatus::Outdated)
        && report
            .rust
            .as_ref()
            .is_some_and(|rust| rust.status() != RustStatus::Outdated))
    .then_some(&*report)
}

/// Only show a parked System's contract for the exact definition set that was checked.
pub(crate) fn source_inventory<'a>(
    editor: &'a Editor,
    root: &ResolvedRoot,
) -> Option<&'a composition::Inventory> {
    let report = editor.software_check.last.as_ref()?;
    if report.target.system != root.entry
        || report.target.session != root.entry
        || !matches!(report.outcome, Outcome::Checked { passed: true, .. })
        || !report.inputs.as_ref()?.current(root)
        || report.rust.as_ref()?.status() == RustStatus::Outdated
    {
        return None;
    }
    report.inventory.as_ref()?.as_ref().ok()
}

pub(crate) fn validation_status(editor: &mut Editor) -> Option<(&'static str, egui::Color32)> {
    if building(editor) {
        return None;
    }
    let (target, document) = Target::document(editor)?;
    let report = editor
        .software_check
        .last
        .as_mut()
        .filter(|report| report.target == target)?;
    let source = report.source_status(&document, editor.resolved.as_ref(), editor.revision);
    if source == SourceStatus::Outdated
        || report
            .rust
            .as_ref()
            .is_some_and(|rust| rust.status() == RustStatus::Outdated)
    {
        return Some(("Validation outdated", theme::WARNING.color()));
    }
    if source == SourceStatus::Rewired {
        return Some(("Wiring changed", theme::WARNING.color()));
    }
    if source == SourceStatus::SettingsEdited {
        return Some(("Settings changed", theme::WARNING.color()));
    }
    Some(match report.outcome {
        Outcome::NoSoftware => ("No software to validate", theme::SECONDARY.color()),
        Outcome::Checked { passed: true, .. } => ("Last validation passed", theme::SUCCESS.color()),
        Outcome::Checked { passed: false, .. } => ("Validation failed", theme::ERROR.color()),
    })
}

pub(crate) fn poll(editor: &mut Editor) {
    compatibility::poll(editor);
    semantic::poll(editor);
    build::poll(editor);
    hardware::poll(editor);
    let source_open = editor.software_check.last.as_ref().is_some_and(|report| {
        editor
            .parked_systems()
            .any(|root| root.entry == report.target.system)
    });
    if source_open
        && let Some(rust) = editor
            .software_check
            .last
            .as_mut()
            .and_then(|report| report.rust.as_mut())
    {
        rust.poll();
    } else if let Some((target, document)) = Target::document(editor)
        && let Some(report) = &mut editor.software_check.last
        && report.target == target
        && report.source_status(&document, editor.resolved.as_ref(), editor.revision)
            != SourceStatus::Outdated
        && let Some(rust) = &mut report.rust
    {
        rust.poll();
    }
    let Some(pending) = &editor.software_check.pending else {
        return;
    };
    if editor.active.as_ref() != Some(&pending.target.system)
        || editor
            .session
            .as_ref()
            .is_none_or(|session| session.entry != pending.target.session)
    {
        editor.software_check.pending = None;
        return;
    }
    let state = &mut editor.software_check;
    let Some(outcome) = state
        .pending
        .as_mut()
        .and_then(|pending| pending.job.poll())
    else {
        return;
    };
    let Pending {
        target, document, ..
    } = state.pending.take().unwrap();
    let (inputs, rust, outcome, inventory) = match outcome {
        Ok(result) => (
            Some(result.inputs),
            result.rust,
            result.outcome,
            result.inventory,
        ),
        Err(diagnostics) => (
            None,
            None,
            Outcome::Checked {
                passed: false,
                diagnostics,
            },
            None,
        ),
    };
    state.last = Some(Report {
        target,
        document,
        inputs,
        rust,
        outcome,
        inventory,
        checked_revision: None,
    });
}

fn start(editor: &mut Editor, target: Target, document: Arc<SourceDocument>) {
    compatibility::cancel(editor);
    semantic::cancel(editor);
    let Some(session) = &editor.session else {
        return;
    };
    let overlay: Overlay = session
        .files()
        .iter()
        .map(|(path, state)| (path.clone(), state.document.clone()))
        .collect();
    let system = target.system.clone();
    let progress = CheckProgress::default();
    let worker_progress = progress.clone();
    editor.software_check.pending = Some(Pending {
        target,
        document,
        progress,
        job: Job::spawn(move |cancel| {
            let root = resolution::resolve_with(system, &overlay)?;
            let inputs = CheckInputs::capture(&root);
            let update_setup = |stage| worker_progress.update(stage);
            let (outcome, inventory, rust) =
                match composition::check_with_inventory(&root, &cancel, Some(&update_setup)) {
                    Ok(Some(checked)) => (
                        Outcome::Checked {
                            passed: checked.output.success,
                            diagnostics: checked.output.diagnostics(),
                        },
                        checked.inventory,
                        checked
                            .inputs
                            .filter(|_| checked.output.success)
                            .map(RustFreshness::new),
                    ),
                    Ok(None) => (Outcome::NoSoftware, None, None),
                    Err(diagnostics) => (
                        Outcome::Checked {
                            passed: false,
                            diagnostics,
                        },
                        None,
                        None,
                    ),
                };
            Ok(CheckResult {
                inputs,
                rust,
                outcome,
                inventory,
            })
        }),
    });
}

pub(crate) fn validate_action(ui: &mut egui::Ui, editor: &mut Editor) {
    validate_action_named(ui, editor, "Validate");
}

pub(crate) fn validate_action_named(ui: &mut egui::Ui, editor: &mut Editor, label: &str) {
    let Some((target, document)) = Target::document(editor) else {
        return;
    };
    if let Some(pending) = &editor.software_check.pending {
        ui.spinner();
        match pending.progress.stage() {
            Some(stage) => {
                ui.weak(stage.compact_label())
                    .on_hover_text(stage.label());
            }
            None => {
                ui.weak("Checking Rust contracts…");
            }
        }
        if widgets::button::action(ui, "Cancel validation", widgets::Action::Ordinary, true)
            .clicked()
        {
            editor.software_check.pending = None;
        }
    } else if widgets::button::icon_action(
        ui,
        crate::ui::icons::Icon::Check,
        label,
        widgets::Action::Ordinary,
        editor.editable()
            && !editor.edit_in_progress()
            && !crate::cache_ui::busy(editor)
            && !build_pending(editor),
    )
    .on_hover_text("Validate connections and load declared Rust ports and settings. First use may download the managed build environment (617 MB).")
    .clicked()
    {
        start(editor, target, document);
    }
}

pub(crate) fn report(ui: &mut egui::Ui, editor: &mut Editor) {
    let Some((target, document)) = Target::document(editor) else {
        return;
    };
    let checking = editor.software_check.pending.is_some();
    if let Some(report) = editor
        .software_check
        .last
        .as_mut()
        .filter(|report| report.target == target)
    {
        let source = report.source_status(&document, editor.resolved.as_ref(), editor.revision);
        if source == SourceStatus::Outdated {
            ui.weak(if checking {
                "The previous check used different source or Library inputs."
            } else {
                "Source or Library inputs changed. Validate again."
            });
        } else if let Some(rust) = &report.rust {
            match rust.status() {
                RustStatus::Verified => {
                    if source == SourceStatus::Rewired {
                        ui.weak("Validate to check the updated wiring.");
                    }
                    if source == SourceStatus::SettingsEdited {
                        ui.weak("Validate to check the updated settings and wiring.");
                    }
                    if let Some(inventory) = &report.inventory {
                        show_port_inventory(ui, inventory);
                    }
                }
                RustStatus::Checking => {
                    ui.weak("Checking Rust inputs…");
                }
                RustStatus::Outdated => {
                    ui.weak(if checking {
                        "The previous check could not verify the current Rust inputs."
                    } else {
                        "Rust inputs changed or could not be read. Validate again."
                    });
                }
            }
        }
        if let Outcome::Checked { diagnostics, .. } = &report.outcome
            && !diagnostics.is_empty()
        {
            widgets::diagnostics::disclosure(ui, "Software diagnostics", diagnostics);
        }
    }
}

fn show_port_inventory(ui: &mut egui::Ui, inventory: &Result<composition::Inventory, String>) {
    match inventory {
        Ok(inventory) => {
            let ports = &inventory.ports;
            ui.collapsing("Ports from last validation", |ui| {
                if ports.is_empty() {
                    ui.weak("No ports are declared.");
                }
                egui::ScrollArea::vertical()
                    .id_salt("checked-program-ports")
                    .max_height(190.)
                    .show(ui, |ui| {
                        for port in ports {
                            let direction = match port.direction {
                                phoxal::port::Direction::Input => "Input",
                                phoxal::port::Direction::Output => "Output",
                            };
                            ui.vertical(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(port.reference.to_string()).monospace(),
                                    )
                                    .selectable(true),
                                );
                                ui.weak(format!(
                                    "{direction} · {} · {}",
                                    port.kind,
                                    port.payload.label()
                                ));
                                if !port.public {
                                    ui.weak("Restricted Rust field");
                                }
                            });
                        }
                    });
            });
        }
        Err(error) => widgets::diagnostics::disclosure(ui, "Port inventory unavailable", error),
    }
}
