//! Assembly power, Component Driver and resource authoring.
mod bom;
mod driver_task;
mod features;
pub(crate) mod occurrence_driver;
pub(crate) mod power;
mod tasks;

pub(crate) mod timing;
use crate::source::*;
use crate::{
    app::Editor,
    construction::Fields,
    ui::{theme, widgets},
};
use bevy_egui::egui;
pub(crate) use bom::{ROUTE as BOM_ROUTE, open as open_bom};
pub(crate) use driver_task::{cancel_delete, delete_prompt};
pub(crate) use features::add_feature_menu;
use phoxal::model::identity::{InstanceId, ObjectId, SourceDigest};
use std::{collections::BTreeMap, path::PathBuf};
use tasks::Task;
pub(crate) use tasks::exposure::{LinkedExposureOpen, LinkedExposureReturn};
pub(crate) use tasks::{
    issue_action, issue_label, open_issue, open_issue_with_context, sampling_name, scope_name,
};
pub(crate) fn open_linked_exposure(
    editor: &mut Editor,
    open: LinkedExposureOpen,
) -> Result<(), String> {
    tasks::exposure::open_linked_root(editor, open)
}
pub(crate) fn return_linked_exposure(
    editor: &mut Editor,
    back: LinkedExposureReturn,
) -> Result<(), String> {
    tasks::exposure::return_linked_root(editor, back)
}
#[derive(Default)]
pub struct State {
    form: Option<Form>,
    occurrence_driver: Option<occurrence_driver::Draft>,
}
struct Form {
    task: Task,
    feature: features::Draft,
    computing_view: features::ComputingView,
    source: PathBuf,
    revision: SourceDigest,
    document: std::sync::Arc<SourceDocument>,
    fields: Fields,
    error: Option<String>,
    driver: Driver,
    original_driver: Driver,
    // Integer widget text belongs to this form lifetime, including invalid unapplied input.
    integer_scope: egui::Id,
    driver_limits_valid: bool,
    focus_driver_limits: bool,
    driver_view: driver_task::View,
    timing_review: Option<timing::Review>,
}
fn begin(editor: &mut Editor, task: Task) {
    let Some(document) = editor.document() else {
        return;
    };
    let driver = document
        .definition()
        .integration()
        .and_then(|i| i.driver.clone())
        .unwrap_or(Driver {
            manifest: DRIVER_MANIFEST.into(),
            tick_ns: 10_000_000,
            memory_bytes: 65536,
            fuel_per_callback: 2_000_000,
            configuration: None,
            hardware_requirements: Vec::new(),
        });
    editor.integration.form = Some(Form {
        task,
        feature: Default::default(),
        computing_view: Default::default(),
        source: editor.active.clone().unwrap(),
        revision: document.digest(),
        document: document.clone(),
        fields: Fields::default(),
        error: None,
        focus_driver_limits: false,
        driver_view: driver_task::View::default(),
        timing_review: None,
        original_driver: driver.clone(),
        driver,
        integer_scope: egui::Id::new(uuid::Uuid::new_v4()),
        driver_limits_valid: true,
    });
}
fn can_open_task(editor: &mut Editor) -> bool {
    if has_draft(editor)
        || crate::construction::has_draft(editor)
        || crate::mechanism_edit::has_draft(editor)
    {
        editor.fail("Apply or cancel the current editor draft before changing tasks".into());
        return false;
    }
    if editor.document().is_none_or(|d| !d.kind().is_assembly()) {
        editor.fail("Configure resources inside the owning Component or System.".into());
        return false;
    }
    true
}

pub(crate) fn can_own_driver(document: &SourceDocument) -> bool {
    document.kind() == Kind::Component && !document.is_composite_component()
}

/// Validate before replacing any task, selection or draft state.
fn open_task(editor: &mut Editor, task: Task) -> bool {
    if !can_open_task(editor) {
        return false;
    }
    if matches!(task, Task::Driver)
        && editor.document().is_none_or(|doc| {
            !can_own_driver(&doc)
                || doc
                    .definition()
                    .integration()
                    .is_none_or(|i| i.driver.is_none())
        })
    {
        editor.fail("Open the integrated Component that owns the Driver.".into());
        return false;
    }
    if matches!(task, Task::Feature(_)) && editor.document().is_none_or(|d| !d.kind().is_assembly())
    {
        editor.fail("Select a Component or System to edit physical features".into());
        return false;
    }
    crate::construction::cancel(editor);
    crate::mechanism_edit::cancel(editor);
    cancel(editor);
    begin(editor, task);
    true
}
pub(crate) fn open_current(editor: &mut Editor, joint: Option<&ObjectId>, driver_limits: bool) {
    if let Some(joint) = joint {
        if can_open_task(editor) {
            crate::mechanism_edit::edit_joint(editor, joint);
        }
    } else if open_task(
        editor,
        if driver_limits {
            Task::Driver
        } else {
            Task::Overview
        },
    ) {
        editor
            .integration
            .form
            .as_mut()
            .unwrap()
            .focus_driver_limits = driver_limits;
    }
}
/// The Component's Driver task keeps technical limits out of the ordinary code journey.
pub(crate) fn open_driver_task(editor: &mut Editor) {
    open_task(editor, Task::Driver);
}
fn review_target(
    editor: &Editor,
    issue: &crate::resources::Issue,
) -> (Vec<phoxal::model::identity::InstanceId>, Option<ObjectId>) {
    use crate::resources::{IssueKind, SamplingTarget};
    let mut scope = issue.scope.clone();
    if let Some(root) = &editor.resolved {
        let document_at = |scope: &[phoxal::model::identity::InstanceId]| {
            root.occurrences
                .iter()
                .find(|o| o.path.instances == scope)
                .map(|o| &root.definitions[&o.source].document)
        };
        let mut target = match issue.kind {
            IssueKind::ChargingStorage(ref port) => Some(ResourceTarget::Local {
                object: port.clone(),
                member: "storage".into(),
            }),
            _ => None,
        };
        while let Some(requirement) = target {
            let Some(owner_depth) = (0..scope.len()).rev().find(|depth| {
                !document_at(&scope[..*depth]).is_some_and(|doc| doc.is_composite_component())
            }) else {
                break;
            };
            if document_at(&scope[..owner_depth])
                .is_none_or(|document| document.kind() != Kind::System)
            {
                break;
            }
            let Some(boundary) = document_at(&scope)
                .and_then(|doc| doc.definition().integration())
                .and_then(|integration| {
                    integration.requirements.iter().find(|r| {
                        r.kind == ResourceKind::ChargingStorage && r.target == requirement
                    })
                })
            else {
                break;
            };
            let member = boundary.id.clone();
            let Some(child) = RelativeOccurrencePath::from_instances(&scope[owner_depth..]) else {
                break;
            };
            scope.truncate(owner_depth);
            target = Some(ResourceTarget::Child { child, member });
        }
    }
    let joint = if let IssueKind::Sampling(SamplingTarget::Encoder(id), _) = &issue.kind {
        Some(id.clone())
    } else {
        None
    };
    (scope, joint)
}
fn enter_scope(
    editor: &mut Editor,
    scope: &[phoxal::model::identity::InstanceId],
) -> Result<(), String> {
    while !scope.starts_with(&editor.occurrence) {
        if editor.history.is_empty() {
            return Err("The resource owner is outside the current root".into());
        }
        if !editor.back() {
            return Err("Finish the current editor draft before navigating to its owner".into());
        }
    }
    for child in &scope[editor.occurrence.len()..] {
        editor.enter(child)?;
    }
    Ok(())
}

fn review(
    editor: &mut Editor,
    scope: &[phoxal::model::identity::InstanceId],
    joint: Option<ObjectId>,
    issue: Option<crate::resources::Issue>,
    inspect_read_only: bool,
    timing_context: Option<timing::Context>,
) -> Result<(), String> {
    enter_scope(editor, scope)?;
    if editor.editable() || inspect_read_only {
        open_current(editor, joint.as_ref(), false);
    } else {
        let path = editor
            .active
            .clone()
            .ok_or("Resource source is unresolved")?;
        editor.request(crate::app::Intent::OpenResourceEditor {
            path,
            joint,
            issue,
            driver_limits: false,
            timing_context,
        });
    }
    Ok(())
}
fn driver_configuration_target(
    root: &crate::resolution::ResolvedRoot,
    diagnostic: &crate::resolution::Diagnostic,
) -> Option<Vec<phoxal::model::identity::InstanceId>> {
    if diagnostic.issue.field.as_deref() != Some("manifest")
        || root
            .definitions
            .get(&diagnostic.path)?
            .document
            .syntax()
            .elements()
            .get(diagnostic.issue.element)?
            .name()
            != "driver"
    {
        return None;
    }
    root.occurrences
        .iter()
        .find(|o| o.source == diagnostic.path)
        .map(|o| o.path.instances.clone())
}
pub(crate) fn resources(ui: &mut egui::Ui, editor: &mut Editor) {
    tasks::summary(ui, editor, "Resources");
}

pub(crate) fn system_resources(ui: &mut egui::Ui, editor: &mut Editor) {
    tasks::summary(ui, editor, "System resources");
}

fn open_resources(editor: &mut Editor) {
    if editor.document().is_some_and(|doc| doc.kind().is_world()) {
        if editor.has_editor_draft() {
            editor.fail("Apply or cancel the current draft before reviewing resources".into());
        } else {
            crate::scene_ui::cancel(editor);
            begin(editor, Task::Overview);
        }
    } else {
        open_current(editor, None, false);
    }
}

pub(crate) fn driver_manifest(editor: &Editor) -> Result<PathBuf, String> {
    let component = editor
        .document()
        .filter(|doc| can_own_driver(doc))
        .ok_or("Open the integrated Component that owns the Driver.")?;
    if component
        .definition()
        .integration()
        .is_none_or(|integration| integration.driver.is_none())
    {
        return Err("No Driver package is declared for this Component.".into());
    }
    let source = editor
        .active
        .as_ref()
        .ok_or("Open the integrated Component that owns the Driver.")?;
    let manifest = source.parent().unwrap().join(DRIVER_MANIFEST);
    crate::code_editor::package(&manifest)?;
    Ok(manifest)
}
pub(crate) fn open_driver(editor: &mut Editor) -> Result<(), String> {
    let manifest = driver_manifest(editor)?;
    let source = editor
        .active
        .clone()
        .ok_or("Open the integrated Component that owns the Driver.")?;
    crate::code_editor::open(editor, &source, &manifest)
}
fn unique(document: &SourceDocument, base: &str) -> ObjectId {
    for n in 0..10000 {
        let id = if n == 0 {
            base.to_owned()
        } else {
            format!("{base}_{n}")
        };
        if document.object_element(&id).is_none() {
            return ObjectId::new(id).unwrap();
        }
    }
    crate::construction::id(base)
}
fn system_owns_execution(editor: &Editor, scope: &[InstanceId]) -> bool {
    editor
        .resolved
        .as_ref()
        .is_some_and(|root| root.system_owner(scope).is_some())
}

fn charging_targets(editor: &Editor, doc: &SourceDocument, providers: bool) -> Vec<ResourceTarget> {
    let mut result = Vec::new();
    if let Definition::Assembly(component) = doc.definition() {
        if providers {
            result.extend(
                component
                    .batteries
                    .iter()
                    .map(|battery| ResourceTarget::Local {
                        object: battery.id.clone(),
                        member: "storage".into(),
                    }),
            );
        } else {
            result.extend(
                component
                    .charge_ports
                    .iter()
                    .filter(|port| port.storage == ChargeStorage::Integrated)
                    .map(|port| ResourceTarget::Local {
                        object: port.id.clone(),
                        member: "storage".into(),
                    }),
            );
        }
    }
    for (path, _, child) in resource_occurrences(editor, doc) {
        let Some(integration) = child.definition().integration() else {
            continue;
        };
        let boundaries = if providers {
            &integration.providers
        } else {
            &integration.requirements
        };
        result.extend(
            boundaries
                .iter()
                .filter(|boundary| boundary.kind == ResourceKind::ChargingStorage)
                .map(|boundary| ResourceTarget::Child {
                    child: path.clone(),
                    member: boundary.id.clone(),
                }),
        );
    }
    result
}

fn resource_occurrences<'a>(
    editor: &'a Editor,
    document: &SourceDocument,
) -> Vec<(RelativeOccurrencePath, String, &'a SourceDocument)> {
    let Some(root) = &editor.resolved else {
        return Vec::new();
    };
    let definitions: BTreeMap<_, _> = root
        .occurrences
        .iter()
        .map(|occurrence| {
            (
                occurrence.path.instances.as_slice(),
                root.definitions[&occurrence.source].document.as_ref(),
            )
        })
        .collect();
    root.occurrences
        .iter()
        .filter_map(|occurrence| {
            let scope = occurrence.path.instances.as_slice();
            let relative = scope.strip_prefix(editor.occurrence.as_slice())?;
            let path = RelativeOccurrencePath::from_instances(relative)?;
            if !document
                .definition()
                .children()
                .iter()
                .any(|child| &child.id == path.first())
            {
                return None;
            }
            let candidate = definitions[scope];
            if relative.len() > 1
                && (document.kind() != Kind::System
                    || candidate.kind() != Kind::Component
                    || candidate.is_composite_component()
                    || !(editor.occurrence.len() + 1..scope.len()).all(|length| {
                        definitions
                            .get(&scope[..length])
                            .is_some_and(|ancestor| ancestor.is_composite_component())
                    }))
            {
                return None;
            }
            let name = occurrence
                .label
                .as_deref()
                .unwrap_or(&candidate.header().name);
            let label = if path.direct().is_some() {
                name.to_owned()
            } else {
                format!("{name} ({path})")
            };
            Some((path, label, candidate))
        })
        .collect()
}

fn apply(editor: &mut Editor, form: &mut Form, edits: &[Edit]) -> bool {
    if editor.active.as_ref() != Some(&form.source)
        || editor
            .document()
            .is_none_or(|d| d.digest() != form.revision)
    {
        form.error=Some("Source changed while this task was open. Cancel and reopen the affected object to review the current values.".into());
        return false;
    }
    match editor.apply(edits) {
        Ok(()) => {
            let doc = editor.document().unwrap();
            form.revision = doc.digest();
            form.document = doc.clone();
            if let Some(driver) = doc
                .definition()
                .integration()
                .and_then(|i| i.driver.as_ref())
            {
                form.driver.configuration = driver.configuration.clone();
                form.original_driver = driver.clone();
            }
            form.error = None;
            true
        }
        Err(e) => {
            form.error = Some(e);
            false
        }
    }
}
fn allocation_summary(ui: &mut egui::Ui, editor: &Editor, plan: &crate::resources::Plan) {
    let in_scope = |origin: &crate::resources::Origin| origin.scope.starts_with(&editor.occurrence);
    if !plan
        .computing
        .keys()
        .chain(plan.charging_storage.keys())
        .any(in_scope)
    {
        ui.weak("No allocation details for this System.");
        return;
    }
    for (port, battery) in plan.charging_storage.iter().filter(|(p, _)| in_scope(p)) {
        ui.strong(tasks::resource_origin_name(editor, port))
            .on_hover_text(port.to_string());
        ui.label(format!(
            "Charging storage from {}",
            tasks::resource_origin_name(editor, battery)
        ))
        .on_hover_text(battery.to_string());
    }
    for (origin, computer) in plan.computing.iter().filter(|(origin, _)| in_scope(origin)) {
        ui.strong(format!(
            "Computing · {}",
            tasks::resource_origin_name(editor, origin)
        ))
        .on_hover_text(origin.to_string());
        let Ok(profile) = crate::resources::virtual_profile(&computer.profile) else {
            ui.colored_label(
                theme::WARNING.color(),
                "Choose a supported Board Profile to see capacity.",
            );
            continue;
        };
        let drivers = plan
            .drivers
            .iter()
            .filter(|driver| plan.execution.get(&driver.scope) == Some(origin))
            .collect::<Vec<_>>();
        ui.label(format!(
            "Drivers: {} / {}; co-due Driver callbacks: {} / {}",
            drivers.len(),
            profile.maximum_drivers,
            drivers.len(),
            profile.maximum_callbacks_per_tick
        ));
        // Plan includes the shared application overhead once for an allocated Host.
        // Missing totals with assigned Drivers mean checked arithmetic overflowed.
        let memory = plan
            .used_memory
            .get(origin)
            .copied()
            .or_else(|| drivers.is_empty().then_some(0));
        if let Some(memory) = memory {
            let kib = |bytes: i128| {
                if bytes % 1024 == 0 {
                    (bytes / 1024).to_string()
                } else {
                    format!("{:.3}", bytes as f64 / 1024.)
                }
            };
            let remaining = i128::from(profile.memory_bytes) - i128::from(memory);
            let text = format!(
                "Memory: {} / {} KiB reserved; {} KiB remaining",
                kib(i128::from(memory)),
                kib(i128::from(profile.memory_bytes)),
                kib(remaining)
            );
            if remaining < 0 {
                ui.colored_label(theme::WARNING.color(), text);
            } else {
                ui.label(text);
            }
        } else {
            ui.colored_label(
                theme::WARNING.color(),
                "Reserved memory exceeds the representable allocation budget.",
            );
        }
        if let Some(fuel) = drivers.iter().try_fold(0u64, |sum, driver| {
            sum.checked_add(driver.configuration.fuel_per_callback)
        }) {
            ui.label(format!(
                "Callback fuel: {fuel} / {} instructions reserved per boundary",
                profile.maximum_tick_fuel
            ));
        } else {
            ui.colored_label(
                theme::WARNING.color(),
                "Callback fuel exceeds the representable allocation budget.",
            );
        }
    }
}
pub fn show(ctx: &egui::Context, editor: &mut Editor) {
    crate::ui::measurements(ctx, editor);
    let Some(form) = editor.integration.form.take() else {
        return;
    };
    match &form.task {
        Task::Feature(_) => features::show(ctx, editor, form),
        Task::Power { .. } => power::show(ctx, editor, form),
        Task::AddBattery(_) => power::show_battery_setup(ctx, editor, form),
        Task::Driver => driver_task::show(ctx, editor, form),
        Task::Overview => tasks::overview(ctx, editor, form),
        Task::BillOfMaterials(_) => bom::show(ctx, editor, form),
        Task::Assignment(_) => tasks::assignment(ctx, editor, form),
        Task::Exposure(_) => tasks::exposure(ctx, editor, form),
        Task::Interfaces { from_resources } => {
            let from_resources = *from_resources;
            tasks::interfaces::show(ctx, editor, form, from_resources);
        }
    }
}

pub fn cancel(editor: &mut Editor) -> bool {
    let occurrence = editor.integration.occurrence_driver.take().is_some();
    editor.integration.form.take().is_some() || occurrence
}
pub(crate) fn dismiss(editor: &mut Editor) -> bool {
    if power::dismiss_battery_setup(editor) || tasks::exposure::dismiss(editor) {
        return true;
    }
    cancel(editor)
}
pub(crate) fn editing(editor: &Editor) -> Option<&ObjectId> {
    match &editor.integration.form.as_ref()?.task {
        Task::Feature(id) => Some(id),
        _ => None,
    }
}

/// Deliberate source-boundary authoring, separate from ordinary feature and Driver tasks.
pub(crate) fn open_interfaces(editor: &mut Editor) {
    open_task(
        editor,
        Task::Interfaces {
            from_resources: false,
        },
    );
}
pub(crate) fn task_open(editor: &Editor) -> bool {
    editor.integration.form.is_some()
}
pub(crate) fn review_assignment(
    editor: &mut Editor,
    target: &ResourceTarget,
) -> Result<(), String> {
    tasks::review_assignment(editor, target)
}
pub(crate) fn open_feature(editor: &mut Editor, id: ObjectId) {
    if open_task(editor, Task::Feature(id.clone())) {
        editor.select(id);
    }
}

pub(crate) fn open_host_component(
    editor: &mut Editor,
    host: &crate::resources::Origin,
) -> Result<(), String> {
    let root = editor.resolved.as_ref().ok_or("The Host is unresolved.")?;
    let owner = root
        .occurrences
        .iter()
        .find(|o| o.path.instances == host.scope)
        .map(|o| o.source.clone())
        .ok_or("The Host Component is unavailable.")?;
    crate::workbench::open_project_entity(editor, &owner, Kind::Component)?;
    crate::workbench::activity::show_design(editor);
    open_feature(editor, host.capability.clone());
    Ok(())
}
impl Form {
    fn has_draft(&self) -> bool {
        self.task.has_draft()
            || !self.driver_limits_valid
            || self.fields.has_changes()
            || self.feature.has_changes(&self.document)
            || self.original_driver != self.driver
    }
}
pub(crate) fn driver_task_open(editor: &Editor) -> bool {
    editor
        .integration
        .form
        .as_ref()
        .is_some_and(|form| matches!(form.task, Task::Driver))
}
pub(crate) fn has_draft(editor: &Editor) -> bool {
    editor
        .integration
        .form
        .as_ref()
        .is_some_and(Form::has_draft)
        || editor
            .integration
            .occurrence_driver
            .as_ref()
            .is_some_and(occurrence_driver::Draft::has_changes)
}

#[cfg(test)]
mod focused_tasks;
#[cfg(test)]
mod qualification;
