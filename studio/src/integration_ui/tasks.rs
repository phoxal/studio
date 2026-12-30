//! Focused source-owned setup tasks. Resolution and writes use the existing source/session APIs.
#[cfg(test)]
mod computing_qualification;
pub(super) mod exposure;
pub(super) mod interfaces;
#[cfg(test)]
mod profile_qualification;
pub(super) mod supply;
use super::*;
use crate::resources::{Consumer, Issue, IssueKind, Origin, Plan, SamplingTarget};
use crate::ui::icons::Icon;
use phoxal::model::identity::InstanceId;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn refit_task_window(ctx: &egui::Context) {
    // The native window is reused across setup tasks. The egui fallback
    // sizes each new window in its next frame using its own title and identity.
    if widgets::dialog::is_native(ctx) {
        widgets::dialog::refit(ctx);
    }
}

#[derive(Clone)]
pub(super) enum Task {
    Interfaces {
        from_resources: bool,
    },
    Overview,
    BillOfMaterials(Result<phoxal_tooling::bom::SystemBom, String>),
    Driver,
    Power {
        original: Power,
        draft: Power,
        return_to: power::ReturnTo,
    },
    AddBattery(Box<power::BatterySetup>),
    Feature(ObjectId),
    Assignment(Box<AssignmentTask>),
    Exposure(Box<exposure::Exposure>),
}
impl Task {
    pub(super) fn has_draft(&self) -> bool {
        match self {
            Self::Power {
                original, draft, ..
            } => original != draft,
            Self::AddBattery(_) => true,
            Self::Assignment(task) => task.selected != task.original,
            Self::Exposure(task) => task.has_draft(),
            _ => false,
        }
    }
}
#[derive(Clone)]
pub(super) struct AssignmentTask {
    requirement: ResourceTarget,
    pub(super) selected: Option<ResourceTarget>,
    pub(super) original: Option<ResourceTarget>,
    issue: Option<Issue>,
    recommendation: Option<ResourceTarget>,
    notice: Option<String>,
    from_resources: bool,
}
pub(super) fn step(editor: &Editor) -> u64 {
    timing::Context::for_editor(editor).step_ns
}
pub(crate) fn scope_name(editor: &Editor, scope: &[InstanceId]) -> String {
    if scope.is_empty()
        && let Some(root) = &editor.resolved
    {
        return root.root().header().name.clone();
    }
    editor
        .graph
        .as_ref()
        .map(|g| g.scope_name(scope).to_owned())
        .unwrap_or_else(|| "This definition".into())
}
fn issue_consumer(issue: &Issue) -> Option<Origin> {
    match &issue.kind {
        IssueKind::ChargingStorage(port) => Some(Origin {
            scope: issue.scope.clone(),
            capability: port.clone(),
        }),
        _ => None,
    }
}
pub(crate) fn sampling_name(editor: &Editor, issue: &Issue, target: &SamplingTarget) -> String {
    let id = target.id();
    let capability = editor
        .resolved
        .as_ref()
        .and_then(|root| root.definitions.get(&issue.source))
        .map_or_else(
            || id.to_string(),
            |source| crate::ui::object_summary::label(&source.document, id),
        );
    match target {
        SamplingTarget::Capability(_) => capability,
        SamplingTarget::Encoder(_) => format!("Encoder on {capability}"),
    }
}

fn issue_label(editor: &Editor, issue: &Issue) -> String {
    let name = scope_name(editor, &issue.scope);
    if let IssueKind::Sampling(target, _) = &issue.kind {
        let capability = sampling_name(editor, issue, target);
        return if issue.scope == editor.occurrence {
            format!("{capability} · Sampling timing")
        } else {
            format!("{name} / {capability} · Sampling timing")
        };
    }
    let need = match issue.kind {
        IssueKind::ChargingStorage(_) => "Charging port needs a Battery",
        IssueKind::PhysicalPower => "Physical features need power",
        IssueKind::ComputingPower(_) => "Computing needs power",
        IssueKind::PowerSelection => match editor
            .resolved
            .as_ref()
            .and_then(|root| root.system_owner(&issue.scope))
        {
            Some(owner) if owner.path.instances == issue.scope => "Multiple Battery capabilities",
            Some(_) => "Review modeled Battery",
            None => "Review Component supply",
        },
        IssueKind::PowerBaseline(_) => "Always-on loads exceed battery output",
        IssueKind::Execution => "Driver needs a System Host",
        IssueKind::RequiredExecution => "System Host needs setup",
        IssueKind::ComputingCapacity(_) => "Review Computing profile or capacity",
        IssueKind::BatteryCapacity(_) => "Battery output capacity exceeded",
        IssueKind::VacuumEnergy(_) => "Review Vacuum power",
        IssueKind::DriverPeriod => "Review Driver callback period",
        IssueKind::PerceptionBudget(_) => "Perception exceeds playback budget",
        _ => "Review source setup",
    };
    if let IssueKind::ComputingCapacity(id) = &issue.kind
        && let Some(root) = &editor.resolved
        && let Some(definition) = root.definitions.get(&issue.source)
    {
        let document = &definition.document;
        let unsupported = matches!(document.definition(),Definition::Assembly(c)
            if c.computing.iter().any(|c| &c.id == id && crate::resources::virtual_profile(&c.profile).is_err()));
        return format!(
            "{name} / {} · {}",
            crate::ui::object_summary::label(document, id),
            if unsupported {
                "Unsupported Board Profile"
            } else {
                "Computing capacity exceeded"
            }
        );
    }
    if let Some((id, detail)) = match &issue.kind {
        IssueKind::BatteryCapacity(id) => Some((id, need)),
        IssueKind::ChargingStorage(id) => Some((id, "Needs a Battery")),
        IssueKind::PerceptionBudget(id) => Some((id, need)),
        _ => None,
    } && let Some(definition) = editor
        .resolved
        .as_ref()
        .and_then(|r| r.definitions.get(&issue.source))
    {
        return format!(
            "{name} / {} · {detail}",
            crate::ui::object_summary::label(&definition.document, id)
        );
    }
    format!("{name} · {need}")
}
fn issue_action(issue: &Issue) -> &'static str {
    match issue.kind {
        IssueKind::ChargingStorage(_) => "Choose charging Battery…",
        IssueKind::RequiredExecution => "Choose System Host…",
        IssueKind::Execution => "Open Component in Wiring…",
        IssueKind::ComputingCapacity(_) => "Review Computing…",
        IssueKind::PerceptionBudget(_) => "Review sensor…",
        IssueKind::VacuumEnergy(_) => "Review Vacuum…",
        IssueKind::Sampling(..) => "Review timing…",
        IssueKind::BatteryCapacity(_) | IssueKind::PowerBaseline(_) => "Review Battery…",
        IssueKind::PowerSelection | IssueKind::PhysicalPower | IssueKind::ComputingPower(_) => {
            "Open Power…"
        }
        _ => "Review…",
    }
}
fn has_power_demand(plan: &Plan, scope: &[InstanceId]) -> bool {
    plan.demand_w
        .get(&Consumer::Physical(scope.to_vec()))
        .is_some_and(|watts| *watts > 0.)
}

fn has_world_assignments(plan: &Plan) -> bool {
    !plan.execution.is_empty() || !plan.charging_storage.is_empty()
}

pub(crate) fn summary(ui: &mut egui::Ui, editor: &mut Editor, label: &str) {
    let Some(root) = &editor.resolved else {
        return;
    };
    let plan = Plan::resolve(root, step(editor));
    let issues = plan
        .issues
        .iter()
        .filter(|issue| issue.scope.starts_with(&editor.occurrence))
        .count();
    let diagnostics =
        root.diagnostics
            .iter()
            .filter(|d| {
                editor.occurrence.is_empty()
                    || root.occurrences.iter().any(|o| {
                        o.source == d.path && o.path.instances.starts_with(&editor.occurrence)
                    })
            })
            .count();
    let count = issues + diagnostics;
    let power_demand = has_power_demand(&plan, &editor.occurrence);
    let external = plan.external_power.contains(&editor.occurrence);
    let power_setup =
        power_demand && !external && !plan.system_power.contains_key(&editor.occurrence);
    if count == 0
        && !power_demand
        && !external
        && editor.document().is_some_and(|document| {
            matches!(document.definition(), Definition::Assembly(system)
                if system.integration.children.is_empty()
                    && system.integration.driver.is_none()
                    && system.computing.is_empty()
                    && system.batteries.is_empty())
        })
    {
        return;
    }
    let detail = match count {
        0 if power_setup => "Set up Power".into(),
        0 if external => "External simulation power".into(),
        0 if !has_world_assignments(&plan)
            && editor.document().is_some_and(|doc| doc.kind().is_world()) =>
        {
            "No assignments".into()
        }
        0 => "Ready".into(),
        1 => "1 issue".into(),
        _ => format!("{count} issues"),
    };
    let row = widgets::tree::TreeRow {
        label,
        icon: if count == 0 && power_setup {
            Icon::Battery
        } else if count == 0 {
            Icon::Connect
        } else {
            Icon::Warning
        },
        icon_color: if count == 0 {
            theme::SECONDARY.color()
        } else {
            theme::WARNING.color()
        },
        selected: false,
        muted: false,
    };
    if row.action(ui, &detail, false).clicked() {
        open_resources(editor);
    }
}
fn issue_requirement(editor: &Editor, issue: &Issue) -> Option<ResourceTarget> {
    let IssueKind::ChargingStorage(port) = &issue.kind else {
        return None;
    };
    let document = editor.document()?;
    let mut matching = charging_targets(editor, &document, false)
        .into_iter()
        .filter(|target| {
            resource_path(editor, &document, target, false)
                .1
                .is_some_and(|origin| origin.scope == issue.scope && &origin.capability == port)
        });
    let first = matching.next()?;
    matching.next().is_none().then_some(first)
}
fn set_assignment_task(editor: &mut Editor, requirement: ResourceTarget, issue: Option<Issue>) {
    if let ResourceTarget::Child { child, .. } = &requirement {
        crate::workbench::object_editor::select_for_task(
            editor,
            ObjectId::new(child.first().as_str()).unwrap(),
        );
    }
    let Some(form) = &mut editor.integration.form else {
        return;
    };
    let current = form
        .document
        .definition()
        .integration()
        .and_then(|i| i.assignments.iter().find(|a| a.requirement == requirement))
        .map(|a| a.provider.clone());
    form.task = Task::Assignment(Box::new(AssignmentTask {
        requirement,
        selected: current.clone(),
        original: current,
        issue,
        recommendation: None,
        notice: None,
        from_resources: false,
    }));
}

pub(super) fn resume_assignment(
    editor: &mut Editor,
    previous: AssignmentTask,
) -> Result<(), String> {
    let document = editor.document().ok_or("Open the assignment owner")?;
    let requirement = charging_targets(editor, &document, false)
        .into_iter()
        .find(|target| *target == previous.requirement)
        .ok_or(
            "The original requirement changed. Review Resources to choose the current connection.",
        )?;
    set_assignment_task(editor, requirement, previous.issue);
    if let Some(Form {
        task: Task::Assignment(task),
        ..
    }) = &mut editor.integration.form
    {
        task.from_resources = previous.from_resources;
        task.recommendation = previous.recommendation;
        task.notice = previous.notice;
    }
    Ok(())
}
pub(super) fn open_system_host(editor: &mut Editor, scope: &[InstanceId]) -> Result<(), String> {
    let owner = editor
        .resolved
        .as_ref()
        .and_then(|root| root.system_owner(scope))
        .ok_or("The System Host owner is no longer available")?
        .path
        .instances
        .clone();
    cancel(editor);
    enter_scope(editor, &owner)?;
    crate::workbench::open_wiring_hardware(editor);
    Ok(())
}

pub(crate) fn open_issue(editor: &mut Editor, issue: &Issue) {
    if has_draft(editor)
        || crate::construction::has_draft(editor)
        || crate::mechanism_edit::has_draft(editor)
    {
        editor.fail("Apply or cancel the current draft before changing setup tasks".into());
        return;
    }
    if issue.kind == IssueKind::RequiredExecution {
        if let Err(error) = open_system_host(editor, &issue.scope) {
            editor.fail(error);
        }
        return;
    }
    if issue.kind == IssueKind::Execution {
        cancel(editor);
        match enter_scope(editor, &issue.scope) {
            Ok(()) => crate::workbench::open_wiring(editor),
            Err(error) => editor.fail(error),
        }
        return;
    }
    if issue.kind == IssueKind::Assignment
        && issue.scope == editor.occurrence
        && editor.document().is_some_and(|d| d.kind() == Kind::Scene)
    {
        editor.fail(issue.message.clone());
        return;
    }
    let timing_review = if let IssueKind::Sampling(_, sampling) = &issue.kind {
        Some(timing::Review::new(
            timing::Context::for_editor(editor),
            **sampling,
        ))
    } else {
        None
    };
    let (mut scope, joint) = review_target(editor, issue);
    if matches!(
        issue.kind,
        IssueKind::PhysicalPower | IssueKind::ComputingPower(_)
    ) {
        let inside_world = editor
            .resolved
            .as_ref()
            .is_some_and(|root| root.world.is_some());
        scope.truncate(usize::from(inside_world));
    }
    cancel(editor);
    let inspect_read_only = matches!(issue.kind, IssueKind::BatteryCapacity(_))
        || matches!(&issue.kind,IssueKind::ComputingCapacity(id) if editor.resolved.as_ref().and_then(|r|r.definitions.get(&issue.source)).is_some_and(|d|matches!(d.document.definition(),Definition::Assembly(c) if c.computing.iter().any(|v|&v.id==id && crate::resources::virtual_profile(&v.profile).is_ok()))));
    let independent = match visit_owner(editor, &scope, inspect_read_only) {
        Ok(independent) => independent,
        Err(error) => {
            editor.fail(error);
            return;
        }
    };
    let relative = independent.then(|| {
        let mut relative = issue.clone();
        relative.scope = issue
            .scope
            .strip_prefix(scope.as_slice())
            .unwrap_or(&issue.scope)
            .to_vec();
        relative
    });
    let issue = relative.as_ref().unwrap_or(issue);
    open_current(editor, joint.as_ref(), false);
    if let Some(joint) = joint {
        if let Some(timing) = timing_review {
            crate::mechanism_edit::review_sampling(editor, &joint, timing);
        }
        return;
    }
    if let Some(requirement) = issue_requirement(editor, issue) {
        set_assignment_task(editor, requirement, Some(issue.clone()));
        return;
    }
    match &issue.kind {
        IssueKind::ComputingCapacity(id) => open_feature(editor, id.clone()),
        IssueKind::BatteryCapacity(id) | IssueKind::PowerBaseline(id) => {
            open_feature(editor, id.clone())
        }
        IssueKind::PowerSelection | IssueKind::PhysicalPower | IssueKind::ComputingPower(_) => {
            power::open(editor)
        }
        IssueKind::DriverPeriod => open_current(editor, None, true),
        IssueKind::Sampling(SamplingTarget::Capability(id), _) => {
            open_feature(editor, id.clone());
            if let Some(form) = &mut editor.integration.form
                && matches!(&form.task, Task::Feature(target) if target == id)
            {
                form.timing_review = timing_review;
            }
        }
        IssueKind::PerceptionBudget(id)
        | IssueKind::LightEnergy(id)
        | IssueKind::VacuumEnergy(id) => open_feature(editor, id.clone()),
        _ => {}
    }
}
pub(super) fn open_driver_configuration(editor: &mut Editor, scope: &[InstanceId]) {
    if has_draft(editor)
        || crate::construction::has_draft(editor)
        || crate::mechanism_edit::has_draft(editor)
    {
        editor.fail("Apply or cancel the current draft before changing setup tasks".into());
        return;
    }
    cancel(editor);
    match visit_owner(editor, scope, false) {
        Err(error) => editor.fail(error),
        Ok(_) => open_current(editor, None, true),
    }
}
pub(super) fn review_assignment(
    editor: &mut Editor,
    target: &ResourceTarget,
) -> Result<(), String> {
    let document = editor.document().ok_or("Open the assignment owner")?;
    let requirement = charging_targets(editor, &document, false)
        .into_iter()
        .find(|choice| choice == target)
        .ok_or(
            "The assignment requirement is unavailable; restore its source before reviewing it.",
        )?;
    if open_requirement(editor, requirement) {
        Ok(())
    } else {
        Err(editor
            .error
            .clone()
            .unwrap_or_else(|| "Could not open the connection task".into()))
    }
}
fn open_requirement(editor: &mut Editor, requirement: ResourceTarget) -> bool {
    if !open_task(editor, Task::Overview) {
        return false;
    }
    set_assignment_task(editor, requirement, None);
    true
}
fn resource_path(
    editor: &Editor,
    document: &SourceDocument,
    resource: &ResourceTarget,
    provider: bool,
) -> (String, Option<Origin>) {
    let mut doc = std::sync::Arc::new(document.clone());
    let mut scope = editor.occurrence.clone();
    let mut target = resource.clone();
    let mut names = Vec::new();
    let Some(root) = &editor.resolved else {
        return ("Unavailable resource".into(), None);
    };
    'boundary: for _ in 0..=root.occurrences.len() {
        match target {
            ResourceTarget::Child { child, member } => {
                for instance in child.instances() {
                    names.push(doc.object_name(&ObjectId::new(instance.as_str()).unwrap()));
                    scope.push(instance.clone());
                    let Some(occurrence) =
                        root.occurrences.iter().find(|o| o.path.instances == scope)
                    else {
                        break 'boundary;
                    };
                    doc = root.definitions[&occurrence.source].document.clone();
                }
                let Some(integration) = doc.definition().integration() else {
                    break;
                };
                let boundaries = if provider {
                    &integration.providers
                } else {
                    &integration.requirements
                };
                let Some(boundary) = boundaries.iter().find(|b| b.id == member) else {
                    break;
                };
                target = boundary.target.clone();
            }
            ResourceTarget::Local { object, .. } => {
                names.push(crate::ui::object_summary::label(&doc, &object));
                let origin = crate::resources::Origin {
                    scope,
                    capability: object,
                };
                return (names.join(" / "), Some(origin));
            }
        }
    }
    (
        format!("{} / unavailable resource", names.join(" / ")),
        None,
    )
}
fn human_choice(
    editor: &Editor,
    document: &SourceDocument,
    choice: &ResourceTarget,
    provider: bool,
) -> String {
    resource_path(editor, document, choice, provider).0
}

fn resource_capability_name(editor: &Editor, origin: &Origin) -> Option<String> {
    editor.resolved.as_ref().and_then(|root| {
        let occurrence = root
            .occurrences
            .iter()
            .find(|o| o.path.instances == origin.scope)?;
        root.definitions
            .get(&occurrence.source)
            .map(|source| crate::ui::object_summary::label(&source.document, &origin.capability))
    })
}

pub(super) fn resource_origin_name(editor: &Editor, origin: &Origin) -> String {
    let Some(name) = resource_capability_name(editor, origin) else {
        return origin.to_string();
    };
    if origin.scope == editor.occurrence {
        name
    } else {
        format!("{} / {name}", scope_name(editor, &origin.scope))
    }
}

struct ResourceLabel {
    name: String,
    path: String,
}

impl ResourceLabel {
    fn capability(editor: &Editor, origin: &Origin) -> Self {
        Self {
            name: resource_capability_name(editor, origin)
                .unwrap_or_else(|| origin.capability.as_str().to_owned()),
            path: scope_name(editor, &origin.scope),
        }
    }

    fn driver(editor: &Editor, scope: &[InstanceId]) -> Self {
        let path = scope_name(editor, scope);
        let label = editor
            .resolved
            .as_ref()
            .and_then(|root| {
                root.occurrences
                    .iter()
                    .find(|occurrence| occurrence.path.instances == scope)
            })
            .and_then(|occurrence| occurrence.label.as_deref())
            .or_else(|| scope.last().map(InstanceId::as_str))
            .unwrap_or(&path);
        Self {
            name: format!("{label} Driver"),
            path,
        }
    }
}

fn resource_groups<'a>(
    ui: &mut egui::Ui,
    editor: &Editor,
    heading: &str,
    assignments: impl Iterator<Item = (&'a Origin, ResourceLabel)>,
) {
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for (provider, consumer) in assignments {
        groups.entry(provider).or_default().push(consumer);
    }
    if groups.is_empty() {
        return;
    }
    widgets::dialog::section(ui, heading);
    for (provider, consumers) in groups {
        let ResourceLabel { name, path } = ResourceLabel::capability(editor, provider);
        let count = consumers.len();
        widgets::surface::Surface::Inset.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.push_id((heading, &provider.scope, &provider.capability), |ui| {
                let header = format!(
                    "{name} · {count} {}",
                    if count == 1 { "consumer" } else { "consumers" }
                );
                widgets::dialog::disclosure_with_detail(
                    ui,
                    &header,
                    &path,
                    ui.id().with("consumers"),
                    |ui| {
                        for ResourceLabel { name, path } in consumers {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.;
                                ui.label(name);
                                ui.label(egui::RichText::new(path).small().weak());
                            });
                        }
                    },
                );
            });
        });
    }
}

fn world_assignments(ui: &mut egui::Ui, editor: &Editor, plan: &Plan) {
    resource_groups(
        ui,
        editor,
        "Computing",
        plan.execution
            .iter()
            .map(|(scope, provider)| (provider, ResourceLabel::driver(editor, scope))),
    );
    resource_groups(
        ui,
        editor,
        "Charging storage",
        plan.charging_storage
            .iter()
            .map(|(port, provider)| (provider, ResourceLabel::capability(editor, port))),
    );
}

fn assignment_row(
    ui: &mut egui::Ui,
    editor: &Editor,
    document: &SourceDocument,
    requirement: &ResourceTarget,
    plan: Option<&Plan>,
) -> bool {
    let (name, consumer) = resource_path(editor, document, requirement, false);
    let actual = consumer
        .as_ref()
        .and_then(|consumer| plan?.charging_storage.get(consumer));
    let authored = document.definition().integration().and_then(|integration| {
        integration
            .assignments
            .iter()
            .find(|assignment| &assignment.requirement == requirement)
    });
    let connected = actual.is_some() || authored.is_some();
    let label = if connected { "Change…" } else { "Assign…" };
    let detail = if let Some(actual) = actual {
        format!("Stores charge in {}", resource_origin_name(editor, actual))
    } else if let Some(authored) = authored {
        format!(
            "Needs review · {}",
            human_choice(editor, document, &authored.provider, true)
        )
    } else {
        "Unassigned".into()
    };
    widgets::surface::Surface::Inset
        .show_full(ui, |ui| {
            egui::containers::Sides::new()
                .height(48.)
                .spacing(12.)
                .shrink_left()
                .truncate()
                .show(
                    ui,
                    |ui| {
                        ui.vertical(|ui| {
                            ui.add(
                                egui::Label::new(egui::RichText::new(&name).strong()).truncate(),
                            )
                            .on_hover_text(&name);
                            let color = if actual.is_some() {
                                theme::SECONDARY.color()
                            } else {
                                theme::WARNING.color()
                            };
                            ui.add(
                                egui::Label::new(egui::RichText::new(&detail).color(color))
                                    .truncate(),
                            )
                            .on_hover_text(&detail);
                        });
                    },
                    |ui| {
                        let response = widgets::button::action(
                            ui,
                            label,
                            widgets::Action::Ordinary,
                            editor.editable(),
                        );
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Button,
                                editor.editable(),
                                format!("{label} {name}"),
                            )
                        });
                        response.clicked()
                    },
                )
                .1
        })
        .inner
}

fn candidate(
    editor: &Editor,
    form: &Form,
    task: &AssignmentTask,
    provider: &ResourceTarget,
) -> Result<(), String> {
    let session = editor.session.as_ref().ok_or("No source session")?;
    let active = editor.active.as_ref().ok_or("No active source")?;
    if active != &form.source
        || editor
            .document()
            .is_none_or(|d| d.digest() != form.revision)
    {
        return Err("Source changed; cancel and reopen this task".into());
    }
    let document = form
        .document
        .apply(&Edit::SetAssignment(Assignment {
            requirement: task.requirement.clone(),
            provider: provider.clone(),
        }))
        .map_err(|e| e.to_string())?;
    let mut overlay = session
        .files()
        .iter()
        .map(|(p, s)| (p.clone(), s.document.clone()))
        .collect::<crate::resolution::Overlay>();
    overlay.insert(active.clone(), std::sync::Arc::new(document));
    let root = crate::resolution::resolve_with(&session.entry, &overlay)?;
    let plan = Plan::resolve(&root, step(editor));
    let baseline = Plan::resolve(
        editor.resolved.as_ref().ok_or("Unresolved source")?,
        step(editor),
    );
    let consumer = resource_path(editor, &form.document, &task.requirement, false)
        .1
        .ok_or("This port is no longer available. Reopen Wiring and choose a charging port.")?;
    let battery = resource_path(editor, &form.document, provider, true)
        .1
        .ok_or("This battery is no longer available. Choose a different one.")?;
    if plan.charging_storage.get(&consumer) != Some(&battery) {
        return Err("Check this port’s connection settings or choose a compatible battery.".into());
    }
    // A duplicate may be reported against the other port, depending on traversal order.
    // Compare the resolved devices so two names for the same battery cannot bypass the check.
    if let Some((other, _)) = plan
        .charging_storage
        .iter()
        .find(|(port, storage)| *port != &consumer && *storage == &battery)
    {
        return Err(format!(
            "{} already uses this battery. Choose a different one.",
            resource_origin_name(editor, other)
        ));
    }
    for issue in &plan.issues {
        let new_assignment = issue.kind == IssueKind::Assignment
            && !baseline.issues.iter().any(|old| {
                old.scope == issue.scope && old.kind == issue.kind && old.message == issue.message
            });
        let unresolved = task
            .issue
            .as_ref()
            .is_some_and(|original| original.scope == issue.scope && original.kind == issue.kind);
        let consumer_fault = consumer.scope == issue.scope
            && matches!(&issue.kind, IssueKind::ChargingStorage(id) if &consumer.capability == id);
        if unresolved || consumer_fault || new_assignment {
            return Err(issue.message.clone());
        }
    }
    Ok(())
}

pub(super) fn overview(ctx: &egui::Context, editor: &mut Editor, form: Form) {
    let mut open = true;
    let mut close = false;
    let mut selected = None;
    let mut issue = None;
    let mut driver_owner = None;
    let mut interfaces = false;
    let mut supply_settings = false;
    let mut battery_settings = None;
    let world = form.document.kind().is_world();
    let plan = editor
        .resolved
        .as_ref()
        .map(|root| Plan::resolve(root, step(editor)));
    let power_review = plan.as_ref().filter(|plan| {
        !world
            && (has_power_demand(plan, &editor.occurrence)
                || plan.external_power.contains(&editor.occurrence)
                || plan.system_power.contains_key(&editor.occurrence))
            && !plan.issues.iter().any(|issue| {
                issue.scope == editor.occurrence
                    && matches!(
                        issue.kind,
                        IssueKind::PhysicalPower
                            | IssueKind::ComputingPower(_)
                            | IssueKind::PowerSelection
                    )
            })
    });
    let empty_world = world
        && plan
            .as_ref()
            .is_some_and(|plan| !has_world_assignments(plan) && plan.issues.is_empty())
        && editor
            .resolved
            .as_ref()
            .is_some_and(|root| root.diagnostics.is_empty());
    let requirements = if world {
        Vec::new()
    } else {
        charging_targets(editor, &form.document, false)
    };
    let mut by_consumer = BTreeMap::new();
    for (index, requirement) in requirements.iter().enumerate() {
        if let Some(consumer) = resource_path(editor, &form.document, requirement, false).1 {
            by_consumer
                .entry(consumer)
                .and_modify(|index| *index = None)
                .or_insert(Some(index));
        }
    }
    widgets::dialog::task_window(ctx, "Resources")
        .route("integration-editor")
        .id(egui::Id::new(("resources-overview", &form.source)))
        .open(&mut open)
        .show(ctx, |ui| {
            widgets::dialog::header(
                ui,
                Icon::Connect,
                &form.document.header().name,
                if world {
                    "World resources"
                } else if requirements.is_empty() {
                    "System resources"
                } else {
                    "Resource assignments"
                },
            );
            let contents = |ui: &mut egui::Ui| {
                let mut reviewed = BTreeSet::new();
                if let Some(plan) = &plan {
                    let mut problems = plan
                        .issues
                        .iter()
                        .filter(|i| i.scope.starts_with(&editor.occurrence))
                        .peekable();
                    if problems.peek().is_some() {
                        widgets::dialog::section(ui, "Needs attention");
                    }
                    if problems
                        .clone()
                        .any(|issue| matches!(issue.kind, IssueKind::Sampling(..)))
                    {
                        ui.weak(timing::Context::for_editor(editor).rule());
                    }
                    for problem in problems {
                        let requirement = issue_consumer(problem)
                            .and_then(|consumer| by_consumer.get(&consumer).copied().flatten());
                        if let Some(index) = requirement
                            && !reviewed.insert(index)
                        {
                            continue;
                        }
                        let fix = widgets::surface::Surface::Inset
                            .show_full(ui, |ui| {
                                egui::containers::Sides::new()
                                    .height(32.)
                                    .spacing(12.)
                                    .shrink_left()
                                    .wrap()
                                    .show(
                                        ui,
                                        |ui| {
                                            ui.vertical(|ui| {
                                                ui.colored_label(
                                                    theme::WARNING.color(),
                                                    issue_label(editor, problem),
                                                );
                                                if let IssueKind::Sampling(_, sampling) =
                                                    &problem.kind
                                                {
                                                    timing::values(ui, **sampling);
                                                }
                                            });
                                        },
                                        |ui| {
                                            widgets::action(
                                                ui,
                                                issue_action(problem),
                                                widgets::Action::Ordinary,
                                                true,
                                            )
                                            .clicked()
                                        },
                                    )
                                    .1
                            })
                            .inner;
                        if fix {
                            if let Some(index) = requirement {
                                selected =
                                    Some((requirements[index].clone(), Some(problem.clone())));
                            } else {
                                issue = Some(problem.clone());
                            }
                        }
                    }
                }
                if let Some(root) = &editor.resolved {
                    for diagnostic in root.diagnostics.iter().filter(|diagnostic| {
                        editor.occurrence.is_empty()
                            || root.occurrences.iter().any(|o| {
                                o.source == diagnostic.path
                                    && o.path.instances.starts_with(&editor.occurrence)
                            })
                    }) {
                        ui.colored_label(theme::WARNING.color(), diagnostic.to_string());
                        if let Some(scope) = driver_configuration_target(root, diagnostic)
                            && ui.button("Open Driver configuration…").clicked()
                        {
                            driver_owner = Some(scope);
                        }
                    }
                }
                if world {
                    if let Some(plan) = &plan {
                        world_assignments(ui, editor, plan);
                    }
                } else {
                    if let Some(plan) = power_review {
                        let supply = plan.system_power.get(&editor.occurrence);
                        let external = plan.external_power.contains(&editor.occurrence);
                        let label = supply.map(|origin| resource_origin_name(editor, origin));
                        let label = label.as_deref().unwrap_or(if external {
                            "External simulation power"
                        } else {
                            "No battery"
                        });
                        widgets::dialog::section(ui, "Power");
                        supply_settings = widgets::surface::Surface::Inset
                            .show_full(ui, |ui| {
                                egui::containers::Sides::new()
                                    .height(theme::CONTROL_HEIGHT)
                                    .spacing(12.)
                                    .shrink_left()
                                    .wrap()
                                    .show(
                                        ui,
                                        |ui| ui.label(label),
                                        |ui| {
                                            widgets::action(
                                                ui,
                                                if supply.is_some() || external {
                                                    "Open Power…"
                                                } else {
                                                    "Set up Power…"
                                                },
                                                widgets::Action::Ordinary,
                                                true,
                                            )
                                            .clicked()
                                        },
                                    )
                                    .1
                            })
                            .inner;
                    } else if requirements.is_empty() {
                        ui.weak("This definition has no resources to assign.");
                    }
                    let mut group = requirements
                        .iter()
                        .enumerate()
                        .filter(|(index, _)| !reviewed.contains(index))
                        .peekable();
                    if group.peek().is_some() {
                        widgets::dialog::section(ui, "Charging storage");
                    }
                    for (_, requirement) in group {
                        if assignment_row(ui, editor, &form.document, requirement, plan.as_ref()) {
                            selected = Some((requirement.clone(), None));
                        }
                    }
                    widgets::dialog::disclosure(
                        ui,
                        "Advanced",
                        ui.id().with("resources-advanced"),
                        false,
                        |ui| {
                            interfaces = ui.button("Public interfaces…").clicked();
                            if power_review.is_none() {
                                supply_settings = ui.button("Power…").clicked();
                            }
                            if let Definition::Assembly(system) = form.document.definition() {
                                for battery in system
                                    .batteries
                                    .iter()
                                    .filter(|battery| battery.body.is_none())
                                {
                                    let label = crate::ui::object_summary::label(
                                        &form.document,
                                        &battery.id,
                                    );
                                    if ui.button(format!("Edit {label}…")).clicked() {
                                        battery_settings = Some(battery.id.clone());
                                    }
                                }
                            }
                        },
                    );
                }
            };
            if empty_world {
                ui.weak("This setup has no Computing or charging storage assignments.");
            } else {
                widgets::dialog::body(ui, "setup-tasks", contents);
            }
            close = widgets::dialog::Footer {
                accept: "",
                enabled: false,
                dismiss: "Done",
                remove: None,
            }
            .show(ui)
            .dismiss;
        });
    if let Some(scope) = driver_owner {
        open_driver_configuration(editor, &scope);
    } else if let Some(issue) = issue {
        let owner_scope = editor.occurrence.clone();
        open_issue(editor, &issue);
        if editor.occurrence == owner_scope
            && let Some(next) = &mut editor.integration.form
            && next.source == form.source
            && let Task::Power { return_to, .. } = &mut next.task
        {
            *return_to = power::ReturnTo::Resources;
            refit_task_window(ctx);
        }
    } else if let Some((requirement, problem)) = selected {
        editor.integration.form = Some(form);
        set_assignment_task(editor, requirement, problem);
        if let Some(Form {
            task: Task::Assignment(task),
            ..
        }) = &mut editor.integration.form
        {
            task.from_resources = true;
        }
        refit_task_window(ctx);
    } else if interfaces {
        let mut form = form;
        form.task = Task::Interfaces {
            from_resources: true,
        };
        editor.integration.form = Some(form);
        refit_task_window(ctx);
    } else if supply_settings {
        power::open_from_resources(editor);
        refit_task_window(ctx);
    } else if let Some(battery) = battery_settings {
        open_feature(editor, battery);
    } else if open && !close {
        editor.integration.form = Some(form);
    }
}

fn battery_rows(
    ui: &mut egui::Ui,
    editor: &Editor,
    document: &SourceDocument,
    task: &mut AssignmentTask,
    plan: Option<&Plan>,
    providers: &[ResourceTarget],
    qualifications: &[Result<(), String>],
) {
    use crate::ui::quantity::compact;
    let mut seen = BTreeSet::new();
    for (provider, compatible) in providers.iter().zip(qualifications) {
        let (label, origin) = resource_path(editor, document, provider, true);
        let battery = origin.as_ref().and_then(|id| plan?.batteries.get(id));
        let subtitle = battery.map_or_else(String::new, |cell| {
            format!(
                "{} V · {} W output limit",
                compact(cell.voltage, 2),
                compact(cell.maximum_w, 2)
            )
        });
        let detail = if compatible.is_err() {
            "Unavailable"
        } else if task.recommendation.as_ref() == Some(provider) {
            "Recommended"
        } else {
            ""
        };
        widgets::choice_card::SelectionRow {
            title: &label,
            subtitle: &subtitle,
            detail,
            icon: Some(Icon::Battery),
            enabled: editor.editable() && compatible.is_ok(),
        }
        .select_value(ui, &mut task.selected, Some(provider.clone()))
        .on_hover_text(&label);
        if let Err(reason) = compatible {
            ui.weak(reason);
        } else if let Some(origin) = origin
            && !seen.insert(origin)
        {
            ui.weak("This is another name for the same battery. It shares the output limit.");
        }
    }
}

pub(super) fn assignment(ctx: &egui::Context, editor: &mut Editor, mut form: Form) {
    let Task::Assignment(mut task) = form.task.clone() else {
        return;
    };
    let mut open = true;
    let mut close = false;
    let mut commit = false;
    let mut expose = None;
    let mut linked = None;
    let providers = charging_targets(editor, &form.document, true);
    let actual_plan = editor
        .resolved
        .as_ref()
        .map(|root| Plan::resolve(root, step(editor)));
    let qualifications = providers
        .iter()
        .map(|provider| candidate(editor, &form, &task, provider))
        .collect::<Vec<_>>();
    let eligible = qualifications
        .iter()
        .filter(|result| result.is_ok())
        .count();
    let current_index = task
        .selected
        .as_ref()
        .and_then(|target| providers.iter().position(|provider| provider == target));
    let current = current_index.map(|index| &providers[index]);
    let checked = current_index.map(|index| &qualifications[index]);
    let connected = task.original.is_some()
        && task.selected == task.original
        && checked.is_some_and(Result::is_ok);
    let heading = if connected {
        "Charging port Battery"
    } else {
        "Charging port needs a Battery"
    };
    let window = widgets::dialog::task_window(ctx, heading)
        .route("integration-editor")
        .id(egui::Id::new((
            "resource-task",
            &form.source,
            resource_target(&task.requirement),
        )))
        .open(&mut open);
    window.show(ctx, |ui| {
        widgets::dialog::header(
            ui,
            Icon::Battery,
            &human_choice(editor, &form.document, &task.requirement, false),
            &form.document.header().name,
        );
        let footer_height = if form.error.is_some() {
            112.
        } else if connected || task.selected != task.original {
            56.
        } else {
            48.
        };
        widgets::dialog::body_with_footer(
            ui,
            "compatible-resource-choices",
            footer_height,
            |ui| {
                if let Some(notice) = &task.notice {
                    ui.colored_label(theme::ACCENT.color(), notice);
                }
                if let Some(current) = current {
                    let name = human_choice(editor, &form.document, current, true);
                    if connected {
                        widgets::dialog::notice(
                            ui,
                            widgets::dialog::Tone::Success,
                            &format!("Connected to {name}"),
                            "",
                        );
                    } else if task.selected == task.original {
                        ui.colored_label(
                            theme::WARNING.color(),
                            format!("The connection to {name} needs repair."),
                        );
                    }
                }
                if eligible > 0 {
                    widgets::dialog::section(ui, "Batteries");
                }
                if !connected && eligible == 1 && task.selected.is_none() {
                    ui.weak("One compatible choice. Select it, then Apply connection.");
                } else if !connected && eligible > 1 && task.selected.is_none() {
                    ui.weak("Choose a battery for this port.");
                } else if eligible == 0 {
                    ui.colored_label(
                        theme::WARNING.color(),
                        "No compatible Battery is available in this assembly.",
                    );
                    if providers.is_empty() {
                        ui.weak("Open the component with the battery and make it available to this assembly.");
                    } else {
                        ui.weak("Check the connections below.");
                    }
                }
                battery_rows(
                    ui,
                    editor,
                    &form.document,
                    &mut task,
                    actual_plan.as_ref(),
                    &providers,
                    &qualifications,
                );
                if providers.is_empty() {
                    for (child, name, editable) in exposure::owners(editor) {
                        if ui
                            .add_enabled(
                                editable,
                                egui::Button::new(format!("Make Battery available from {name}…")),
                            )
                            .clicked()
                        {
                            expose = Some(child.clone());
                        }
                        if !editable {
                            if ui.button(format!("Open {name} source…")).clicked() {
                                linked = Some(child);
                            }
                            ui.weak(format!("{name} is linked. Save its source, then return here to finish the connection."));
                        }
                    }
                }
                if task
                    .selected
                    .as_ref()
                    .is_some_and(|choice| !providers.contains(choice))
                {
                    ui.colored_label(
                        theme::WARNING.color(),
                        "The selected battery is unavailable. Choose a compatible replacement.",
                    );
                }
                widgets::dialog::disclosure(
                    ui,
                    "Advanced connection details",
                    ui.id().with("advanced-connection"),
                    false,
                    |ui| {
                        ui.label(format!(
                            "Requirement: {}",
                            resource_target(&task.requirement)
                        ));
                        if let Some(selected) = &task.selected {
                            ui.label(format!("Selected resource: {}", resource_target(selected)));
                        }
                        if let Some(issue) = &task.issue {
                            ui.weak(&issue.message);
                        }
                    },
                );
            },
        );
        if let Some(error) = &form.error {
            ui.colored_label(theme::ERROR.color(), error);
        }
        let source_dirty = editor
            .session
            .as_ref()
            .and_then(|s| s.files().get(&form.source))
            .is_some_and(|s| s.is_dirty());
        if task.selected != task.original {
            ui.weak("Draft connection · Apply to keep changes.");
        } else if connected {
            ui.weak(if source_dirty {
                "Connected · Unsaved changes"
            } else {
                "Connected · Saved"
            });
        }
        let can_apply = editor.editable()
            && task.selected.is_some()
            && task.selected != task.original
            && checked.is_some_and(Result::is_ok);
        let actions = widgets::dialog::Footer {
            accept: if eligible > 0 && !connected {
                "Apply connection"
            } else {
                ""
            },
            enabled: can_apply,
            dismiss: if task.selected != task.original {
                "Cancel draft"
            } else if task.from_resources {
                "Back to Resources"
            } else {
                "Done"
            },
            remove: task.original.is_some().then_some(widgets::dialog::Removal {
                label: "Remove connection",
                enabled: editor.editable(),
                help: "Disconnect the battery from this port. Undo restores the connection.",
            }),
        }
        .show(ui);
        commit = actions.accept || actions.remove;
        close = actions.dismiss;
        if actions.remove {
            task.selected = None;
        }
    });
    if commit {
        let edit = if let Some(provider) = task.selected.clone() {
            candidate(editor, &form, &task, &provider).map(|_| {
                Edit::SetAssignment(Assignment {
                    requirement: task.requirement.clone(),
                    provider,
                })
            })
        } else {
            Ok(Edit::RemoveAssignment(task.requirement.clone()))
        };
        match edit {
            Err(error) => form.error = Some(error),
            Ok(edit) => {
                if apply(editor, &mut form, &[edit]) {
                    task.original = task.selected.clone();
                    task.notice = None;
                    task.recommendation = None;
                    refit_task_window(ctx);
                }
            }
        }
    }
    if open && !close {
        form.task = Task::Assignment(task);
        editor.integration.form = Some(form);
        if let Some(child) = expose {
            exposure::start(editor, child);
            refit_task_window(ctx);
        } else if let Some(child) = linked {
            exposure::open_linked_source(editor, &child);
        }
    } else {
        if open && close && task.from_resources {
            form.task = Task::Overview;
            form.error = None;
            editor.integration.form = Some(form);
            refit_task_window(ctx);
        }
    }
}
pub(super) fn exposure(ctx: &egui::Context, editor: &mut Editor, form: Form) {
    exposure::show(ctx, editor, form);
}

#[cfg(test)]
mod qualification {
    use super::*;

    fn fixture(providers: usize) -> (tempfile::TempDir, Editor) {
        let dir = tempfile::tempdir().unwrap();
        let uid = |n| phoxal::model::identity::DefinitionUid::from_bytes([n; 16]).unwrap();
        std::fs::write(dir.path().join("chassis.xml"),format!(r#"<component schema="1" uid="{}" name="Chassis"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/><charge_port id="socket" body="body" storage="integrated" role="receiver" max_w="3" reach="0.03"/><requirement id="storage" kind="charging_storage" target="socket.storage"/></component>"#,uid(221))).unwrap();
        std::fs::write(dir.path().join("battery.xml"),format!(r#"<component schema="1" uid="{}" name="Battery"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/><battery id="cell" body="body" capacity_j="20" initial_j="20" max_w="5" voltage="12"/><provider id="storage" kind="charging_storage" target="cell.storage"/></component>"#,uid(222))).unwrap();
        let includes = (0..providers).map(|i|format!(r#"<include id="battery{i}" label="Battery {i}" ownership="owned" path="battery.xml" position="{} 0 0"/>"#,i+1)).collect::<String>();
        let root = dir.path().join("system.xml");
        std::fs::write(&root,format!(r#"<system schema="1" uid="{}" name="Rover"><include id="chassis" label="Chassis" ownership="owned" path="chassis.xml"/>{includes}</system>"#,uid(223))).unwrap();
        let editor = Editor::testing(crate::documents::DocumentSession::open(root).unwrap());
        assert!(
            editor.resolved.as_ref().unwrap().diagnostics.is_empty(),
            "{:?}",
            editor.resolved.as_ref().unwrap().diagnostics
        );
        (dir, editor)
    }
    fn charging_task(editor: &mut Editor) {
        let issue = Plan::resolve(editor.resolved.as_ref().unwrap(), step(editor))
            .issues
            .into_iter()
            .find(|i| matches!(i.kind, IssueKind::ChargingStorage(_)))
            .unwrap();
        open_issue(editor, &issue);
        assert!(
            editor.occurrence.is_empty(),
            "assignment stays with the System integration owner"
        );
        assert!(matches!(
            editor.integration.form.as_ref().unwrap().task,
            Task::Assignment(_)
        ));
    }
    #[test]
    fn scene_resource_status_matches_the_empty_dialog() {
        let folder = tempfile::tempdir().unwrap();
        let mut session = crate::documents::DocumentSession::create(
            folder.path(),
            Kind::Scene,
            phoxal::model::identity::DefinitionUid::from_bytes([224; 16]).unwrap(),
            "Empty Scene",
        )
        .unwrap();
        session.save().unwrap();
        let mut editor = Editor::testing(session);
        let ctx = crate::ui_qualification::context();
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.set_width(220.);
            summary(ui, &mut editor, "Resources");
        });
        let detail = output
            .platform_output
            .accesskit_update
            .as_ref()
            .and_then(|update| {
                update
                    .nodes
                    .iter()
                    .find(|(_, node)| node.label() == Some("Resources"))
                    .and_then(|(_, node)| node.description())
            })
            .map(str::to_owned);
        output.drop_without_applying_deltas();
        assert_eq!(detail.as_deref(), Some("No assignments"));
        open_resources(&mut editor);
        let size = egui::vec2(1280., 800.);
        use crate::ui_qualification::frame_size;
        frame_size(&ctx, &mut editor, vec![], size);
        let labels = frame_size(&ctx, &mut editor, vec![], size);
        assert!(
            labels.contains_key("This setup has no Computing or charging storage assignments.")
        );
    }

    #[test]
    fn sampling_reviews_use_the_world_step_and_route_each_capability() {
        let folder = tempfile::tempdir().unwrap();
        let component = std::fs::read_to_string(crate::test_data::path("examples/robotics/controlled-rover/interventions/button/component.xml")).unwrap()
            .replace("period_ns=\"2000000\"", "period_ns=\"3000000\"")
            .replace("</component>", r#"<range_sensor id="range" label="Bench distance" body="housing" min_m="0.01" max_m="4" period_ns="4000000" freshness_ns="6000000" delay_ns="1000000"/></component>"#);
        std::fs::write(folder.path().join("component.xml"), component).unwrap();
        let entry = folder.path().join("scene.xml");
        let uid = phoxal::model::identity::DefinitionUid::from_bytes([225; 16]).unwrap();
        std::fs::write(
            &entry,
            format!(r#"<scene schema="1" uid="{uid}" name="Timing bench"><environment step_ns="4000000"/><include id="bench" label="Bench" ownership="owned" path="component.xml"/></scene>"#),
        ).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(entry).unwrap());
        use crate::ui_qualification::click;
        let ctx = crate::ui_qualification::context();
        let size = egui::vec2(1280., 800.);
        let frame =
            |editor: &mut Editor| crate::ui_qualification::frame_size(&ctx, editor, vec![], size);
        let delay_action = "Bench distance · Delivery delay 1\u{a0}ms";
        click(&ctx, &mut editor, "Play");
        assert!(!editor.run.preparing);
        assert!(editor.run.state.prepared.is_none() && editor.run.error.is_none());
        let labels = frame(&mut editor);
        assert!(labels.contains_key("Switch contact · Sample period 3\u{a0}ms"));
        assert!(labels.contains_key(delay_action));
        click(&ctx, &mut editor, delay_action);
        assert_eq!(editor.selected().map(ObjectId::as_str), Some("range"));
        click(&ctx, &mut editor, "Done");
        assert_eq!(
            editor.document().unwrap().kind(),
            crate::source::Kind::Component
        );
        click(&ctx, &mut editor, "Back in navigation");
        open_resources(&mut editor);
        frame(&mut editor);
        let labels = frame(&mut editor);
        let rule = "4\u{a0}ms physics step in Scene. Use whole steps for sampling and delivery. A delivery delay can be zero.";
        for text in [
            "Bench / Switch contact · Sampling timing",
            "Bench / Bench distance · Sampling timing",
            rule,
            "Sample period is 3\u{a0}ms.",
            "Delivery delay is 1\u{a0}ms.",
        ] {
            assert!(
                labels.contains_key(text),
                "Missing {text}: {:?}",
                labels.keys()
            );
        }
        let plan = Plan::resolve(editor.resolved.as_ref().unwrap(), step(&editor));
        let range = plan.issues.iter().find(|issue| {
            matches!(&issue.kind, IssueKind::Sampling(SamplingTarget::Capability(id), _) if id.as_str() == "range")
        }).unwrap();
        open_issue(&mut editor, range);
        assert_eq!(editor.occurrence, range.scope);
        assert_eq!(editor.selected().map(ObjectId::as_str), Some("range"));
        let review = editor
            .integration
            .form
            .as_ref()
            .unwrap()
            .timing_review
            .unwrap();
        assert_eq!(review.focus, Some(timing::Focus::DeliveryDelay));
        frame(&mut editor);
        let labels = frame(&mut editor);
        assert!(labels.contains_key("Delivery delay (ms)"));
        assert!(labels.contains_key(
            "Delivery delay is 1\u{a0}ms. Use whole 4\u{a0}ms physics steps in Scene."
        ));
        assert!(labels.contains_key("Set delivery delay to 0\u{a0}ms"));
        click(&ctx, &mut editor, "Set delivery delay to 0\u{a0}ms");
        let draft_labels = frame(&mut editor);
        assert!(draft_labels.contains_key("Unapplied changes"));
        assert!(draft_labels.contains_key("Draft edits"));
        assert!(!draft_labels.contains_key("Unsaved changes"));
        let range_delay = |editor: &Editor| {
            let document = editor.document().unwrap();
            let Definition::Assembly(system) = document.definition() else {
                panic!("Expected the owned System editor");
            };
            system.perception_sensors[0].delay_ns
        };
        assert_eq!(
            range_delay(&editor),
            1_000_000,
            "Suggestion changes the draft"
        );
        click(&ctx, &mut editor, "Cancel");
        assert_eq!(range_delay(&editor), 1_000_000);
        open_issue(&mut editor, range);
        click(&ctx, &mut editor, "Set delivery delay to 0\u{a0}ms");
        click(&ctx, &mut editor, "Apply");
        assert_eq!(range_delay(&editor), 0);
        let applied = frame(&mut editor);
        assert!(!applied.contains_key("Draft edits"));
        assert!(applied.contains_key("Unsaved changes"));
    }

    #[test]
    fn timing_review_preserves_the_setup_placement_and_step() {
        let folder = tempfile::tempdir().unwrap();
        let entry = folder.path().join("component.xml");
        std::fs::copy(
            crate::test_data::path(
                "examples/robotics/controlled-rover/interventions/button/component.xml",
            ),
            &entry,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(&entry).unwrap());
        editor.new_scenario_from_active();
        let setup = editor.active.clone().unwrap();
        let mut environment = crate::documents::DocumentSession::create(
            folder.path(),
            Kind::Scene,
            phoxal::model::identity::DefinitionUid::from_bytes([151; 16]).unwrap(),
            "Bench",
        )
        .unwrap();
        let mut options = environment
            .root()
            .definition()
            .world()
            .unwrap()
            .environment
            .clone();
        options.step_ns = 4_000_000;
        environment
            .apply(&environment.entry.clone(), &[Edit::SetEnvironment(options)])
            .unwrap();
        environment.save().unwrap();
        crate::scenario_ui::link_template(&mut editor, &environment.entry).unwrap();
        let pose = editor.document().unwrap().definition().children()[0].pose;

        let plan = Plan::resolve(editor.resolved.as_ref().unwrap(), step(&editor));
        let button = plan.issues.iter().find(|issue| {
            matches!(&issue.kind, IssueKind::Sampling(SamplingTarget::Capability(id), _) if id.as_str() == "switch")
        }).unwrap();
        open_issue(&mut editor, button);
        assert!(editor.pending.is_none() && editor.error.is_none());
        assert_eq!(editor.active, Some(entry.canonicalize().unwrap()));
        assert!(editor.has_document_tab(&setup));
        let review = editor
            .integration
            .form
            .as_ref()
            .unwrap()
            .timing_review
            .unwrap();
        assert_eq!(review.context.step_ns, 4_000_000);

        editor.request(crate::app::Intent::Open(setup.clone()));
        assert_eq!(editor.active, Some(setup));
        assert_eq!(
            editor.document().unwrap().definition().children()[0].pose,
            pose
        );
    }

    #[test]
    fn resource_disclosure_keeps_provider_and_consumer_paths_readable() {
        let (_directory, editor) = fixture(1);
        let origin = |scope, capability| Origin {
            scope: vec![InstanceId::new(scope).unwrap()],
            capability: ObjectId::new(capability).unwrap(),
        };
        let provider = origin("battery0", "cell");
        let consumer = origin("chassis", "socket");
        let ctx = crate::ui_qualification::context();
        let draw = |events| {
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(360., 400.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    resource_groups(
                        ui,
                        &editor,
                        "Charging storage",
                        std::iter::once((&provider, ResourceLabel::capability(&editor, &consumer))),
                    );
                },
            );
            let text: BTreeMap<_, _> = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) => Some((
                        text.galley.job.text.clone(),
                        egui::Rect::from_min_size(text.pos, text.galley.size()),
                    )),
                    _ => None,
                })
                .collect();
            output.drop_without_applying_deltas();
            text
        };
        let collapsed = draw(vec![]);
        let provider = collapsed["Cell · 1 consumer\nBattery 0"];
        assert!(provider.right() <= 360.);
        assert!(!collapsed.contains_key("Socket"));
        let at = provider.left_top() + egui::vec2(10., 6.);
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(vec![egui::Event::PointerMoved(at), button(true)]);
        let expanded = draw(vec![button(false)]);
        assert!(expanded["Socket"].top() > provider.bottom());
        let name_path_gap = expanded["Chassis"].top() - expanded["Socket"].bottom();
        assert!((0. ..=4.).contains(&name_path_gap));
    }

    #[test]
    fn rejected_connection_review_preserves_driver_draft_and_selection() {
        let (directory, initial) = fixture(1);
        drop(initial);
        let path = directory.path().join("chassis.xml");
        let text = std::fs::read_to_string(&path).unwrap().replace(
            "</component>",
            r#"<driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="65536" fuel_per_callback="2000000"/></component>"#,
        );
        std::fs::write(path, text).unwrap();
        let mut editor = Editor::testing(
            crate::documents::DocumentSession::open(directory.path().join("system.xml")).unwrap(),
        );
        editor.enter(&InstanceId::new("chassis").unwrap()).unwrap();
        editor.select(ObjectId::new("socket").unwrap());
        let document = editor.document().unwrap();
        let target = charging_targets(&editor, &document, false)
            .into_iter()
            .next()
            .unwrap();
        open_driver_task(&mut editor);
        let form = editor.integration.form.as_mut().unwrap();
        form.driver.tick_ns += 1;
        let period = form.driver.tick_ns;
        let selected = editor.selected().cloned();
        let error = review_assignment(&mut editor, &target).unwrap_err();
        assert!(error.contains("Apply or cancel"));
        let form = editor.integration.form.as_ref().unwrap();
        assert!(matches!(form.task, Task::Driver));
        assert_eq!(form.driver.tick_ns, period);
        assert_eq!(editor.selected(), selected.as_ref());
        assert_eq!(editor.document().unwrap().source(), document.source());
        assert!(has_draft(&editor));
    }

    #[test]
    fn component_public_interfaces_show_only_actions_the_component_owns() {
        use crate::ui_qualification::{context, frame_size};
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("component.xml");
        std::fs::write(
            &path,
            r#"<component schema="1" uid="uid://3x376xv5tvtm4fqum3a4ajrega" name="Test board">
  <solid id="body" geometry="box" size="0.1 0.1 0.1"/>
  <primary body="body"/>
  <computing id="board" body="body" profile="phoxal.virtual.v1"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        let ctx = context();
        open_interfaces(&mut editor);
        let labels = frame_size(&ctx, &mut editor, vec![], egui::vec2(1280., 800.));
        assert!(labels.contains_key("Requirements from parent"));
        assert!(labels.contains_key("Resources for parent"));
        assert!(labels.contains_key("Done"));
        assert!(!labels.contains_key("Child controls"));
    }

    #[test]
    fn resources_route_execution_to_the_system_host_and_keep_charging_assignments() {
        use crate::ui_qualification::{click, context, frame};

        let (dir, _) = fixture(1);
        let assembly = dir.path().join("system.xml");
        let chassis = dir.path().join("chassis.xml");
        let authored = std::fs::read_to_string(&chassis).unwrap().replace(
            "</component>",
            r#"<driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="65536" fuel_per_callback="100000"/></component>"#,
        );
        std::fs::write(&chassis, &authored).unwrap();
        let battery = dir.path().join("battery.xml");
        let board = std::fs::read_to_string(&battery).unwrap().replace(
            "</component>",
            r#"<computing id="cpu" label="Host CPU" body="body" profile="phoxal.virtual.v1"/></component>"#,
        );
        std::fs::write(&battery, &board).unwrap();
        std::fs::create_dir(dir.path().join("driver")).unwrap();
        std::fs::write(
            dir.path().join("driver/Cargo.toml"),
            "[package]\nname=\"readiness\"\nversion=\"0.1.0\"\n[lib]\npath=\"lib.rs\"\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("driver/lib.rs"), "").unwrap();
        let mut editor =
            Editor::testing(crate::documents::DocumentSession::open(&assembly).unwrap());
        let original = editor.document().unwrap().digest();
        let ctx = context();
        click(&ctx, &mut editor, "Wiring");
        click(&ctx, &mut editor, "Hardware");
        click(&ctx, &mut editor, "System resources");
        let overview = frame(&ctx, &mut editor, vec![]);
        assert!(overview.contains_key("Choose System Host…"));
        assert!(!overview.contains_key("Choose Computing…"));
        click(&ctx, &mut editor, "Choose charging Battery…");
        let Some(Form {
            task: Task::Assignment(task),
            ..
        }) = &editor.integration.form
        else {
            panic!("Charging must still open its focused resource task");
        };
        assert!(
            matches!(&task.requirement, ResourceTarget::Child { child, .. }
                if child.direct().is_some_and(|id| id.as_str() == "chassis"))
        );
        click(&ctx, &mut editor, "Back to Resources");
        click(&ctx, &mut editor, "Choose System Host…");
        assert!(editor.integration.form.is_none());
        assert!(editor.occurrence.is_empty());
        let controls = frame(&ctx, &mut editor, vec![]);
        assert!(controls.contains_key("System Host"));
        assert_eq!(editor.document().unwrap().digest(), original);

        let host = SystemHost {
            component: RelativeOccurrencePath::parse("battery0").unwrap(),
            computing: ObjectId::new("cpu").unwrap(),
        };
        editor.apply(&[Edit::SetSystemHost(Some(host))]).unwrap();
        let root = editor.resolved.as_ref().unwrap();
        let plan = Plan::resolve(root, step(&editor));
        let chassis_scope = [InstanceId::new("chassis").unwrap()];
        assert_eq!(
            Some(&plan.execution[&chassis_scope[..]]),
            root.system_host(&[])
        );
        assert_eq!(std::fs::read_to_string(chassis).unwrap(), authored);
        assert_eq!(std::fs::read_to_string(battery).unwrap(), board);
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), original);
    }
    pub(super) fn frame(
        ctx: &egui::Context,
        editor: &mut Editor,
        events: Vec<egui::Event>,
    ) -> Vec<(String, egui::Rect)> {
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280., 720.),
                )),
                events,
                ..Default::default()
            },
            |ui| show(ui.ctx(), editor),
        );
        let labels = output
            .shapes
            .iter()
            .filter_map(|s| {
                if let egui::Shape::Text(t) = &s.shape {
                    let rect = egui::Rect::from_min_size(t.pos, t.galley.size());
                    s.clip_rect
                        .contains(rect.center())
                        .then(|| (t.galley.job.text.clone(), rect))
                } else {
                    None
                }
            })
            .collect();
        output.drop_without_applying_deltas();
        labels
    }
    pub(super) fn click(
        ctx: &egui::Context,
        editor: &mut Editor,
        labels: &[(String, egui::Rect)],
        label: &str,
    ) {
        let at = labels
            .iter()
            .find(|(s, _)| s == label)
            .unwrap_or_else(|| panic!("Missing {label}: {labels:?}"))
            .1
            .center();
        frame(
            ctx,
            editor,
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    #[test]
    fn focused_storage_choices_remain_explicit_and_commit_at_the_owner_with_one_undo() {
        for count in 0..=2 {
            let (dir, mut editor) = fixture(count);
            let before = editor.document().unwrap().source().to_owned();
            let child = std::fs::read(dir.path().join("battery.xml")).unwrap();
            let ctx = crate::ui_qualification::context();
            crate::ui_qualification::click(&ctx, &mut editor, "Wiring");
            crate::ui_qualification::click(&ctx, &mut editor, "System resources");
            crate::ui_qualification::click(&ctx, &mut editor, "Choose charging Battery…");
            assert!(editor.occurrence.is_empty());
            frame(&ctx, &mut editor, vec![]);
            let labels = frame(&ctx, &mut editor, vec![]);
            assert!(
                labels
                    .iter()
                    .any(|(s, _)| s == "Charging port needs a Battery")
            );
            assert!(
                !has_draft(&editor),
                "even a single provider must not be allocated implicitly"
            );
            assert_eq!(editor.document().unwrap().source(), before);
            assert!(
                !labels
                    .iter()
                    .any(|(s, _)| s.contains("public provider") || s.contains("Assignments"))
            );
            if count == 0 {
                assert!(
                    labels
                        .iter()
                        .any(|(s, _)| s.contains("No compatible Battery"))
                );
                cancel(&mut editor);
                continue;
            }
            let name = format!("Battery {} / Cell", count - 1);
            click(&ctx, &mut editor, &labels, &name);
            assert!(has_draft(&editor));
            assert_eq!(editor.document().unwrap().source(), before);
            assert!(
                editor
                    .enter(&InstanceId::new("chassis").unwrap())
                    .unwrap_err()
                    .contains("draft")
            );
            editor.error = None;
            let labels = frame(&ctx, &mut editor, vec![]);
            click(&ctx, &mut editor, &labels, "Cancel draft");
            assert!(matches!(
                editor.integration.form.as_ref().map(|form| &form.task),
                Some(Task::Overview)
            ));
            assert!(!has_draft(&editor));
            cancel(&mut editor);
            assert_eq!(editor.document().unwrap().source(), before);
            charging_task(&mut editor);
            frame(&ctx, &mut editor, vec![]);
            let labels = frame(&ctx, &mut editor, vec![]);
            click(&ctx, &mut editor, &labels, &name);
            let labels = frame(&ctx, &mut editor, vec![]);
            click(&ctx, &mut editor, &labels, "Apply connection");
            assert!(!has_draft(&editor));
            let plan = Plan::resolve(editor.resolved.as_ref().unwrap(), step(&editor));
            let port = Origin {
                scope: vec![InstanceId::new("chassis").unwrap()],
                capability: ObjectId::new("socket").unwrap(),
            };
            let storage = Origin {
                scope: vec![InstanceId::new(format!("battery{}", count - 1)).unwrap()],
                capability: ObjectId::new("cell").unwrap(),
            };
            assert_eq!(plan.charging_storage.get(&port), Some(&storage));
            assert!(
                plan.issues
                    .iter()
                    .all(|issue| { count == 2 && issue.kind == IssueKind::PowerSelection }),
                "{:?}",
                plan.issues
            );
            let labels = frame(&ctx, &mut editor, vec![]);
            assert!(
                labels
                    .iter()
                    .any(|(s, _)| s == &format!("Connected to {name}"))
            );
            assert_eq!(
                std::fs::read(dir.path().join("battery.xml")).unwrap(),
                child
            );
            cancel(&mut editor);
            assert!(editor.session.as_mut().unwrap().undo().unwrap());
            editor.refresh().unwrap();
            assert_eq!(editor.document().unwrap().source(), before);
            assert!(!editor.session.as_mut().unwrap().undo().unwrap());
        }
    }
    #[test]
    fn choosing_a_battery_never_invalidates_a_different_charging_port() {
        let (dir, _) = fixture(2);
        let chassis = dir.path().join("chassis.xml");
        let system = dir.path().join("system.xml");
        let content = std::fs::read_to_string(&chassis).unwrap().replace(
            "</component>",
            r#"
          <charge_port id="spare" body="body" storage="integrated" role="receiver" max_w="3" reach="0.03"/>
          <requirement id="reserve" kind="charging_storage" target="spare.storage"/>
        </component>"#,
        );
        std::fs::write(&chassis, content).unwrap();
        let content = std::fs::read_to_string(&system).unwrap().replace(
            "</system>",
            r#"
          <assign requirement="chassis.reserve" provider="battery0.storage"/>
        </system>"#,
        );
        std::fs::write(&system, content).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(&system).unwrap());
        let before = editor.document().unwrap().digest();
        let ctx = crate::ui_qualification::context();
        crate::ui_qualification::click(&ctx, &mut editor, "Wiring");
        crate::ui_qualification::click(&ctx, &mut editor, "System resources");
        crate::ui_qualification::click(&ctx, &mut editor, "Choose charging Battery…");
        frame(&ctx, &mut editor, vec![]);
        let labels = frame(&ctx, &mut editor, vec![]);
        assert!(
            labels
                .iter()
                .any(|(s, _)| s.starts_with("One compatible choice.")),
            "{:?}",
            labels.iter().map(|(s, _)| s).collect::<Vec<_>>()
        );
        assert!(
            labels
                .iter()
                .any(|(s, _)| s.contains("Spare") && s.contains("already"))
        );
        click(&ctx, &mut editor, &labels, "Battery 0 / Cell");
        assert!(!has_draft(&editor));
        assert_eq!(editor.document().unwrap().digest(), before);
        click(&ctx, &mut editor, &labels, "Battery 1 / Cell");
        let labels = frame(&ctx, &mut editor, vec![]);
        click(&ctx, &mut editor, &labels, "Apply connection");

        let plan = Plan::devices(editor.resolved.as_ref().unwrap(), step(&editor));
        assert_eq!(plan.charging_storage.len(), 2);
        for (port, battery) in plan.charging_storage {
            assert_eq!(
                battery.scope[0].as_str(),
                if port.capability.as_str() == "spare" {
                    "battery0"
                } else {
                    "battery1"
                }
            );
        }
        assert!(
            !plan
                .issues
                .iter()
                .any(|issue| matches!(issue.kind, IssueKind::ChargingStorage(_)))
        );
        cancel(&mut editor);
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), before);
    }

    #[test]
    fn compatible_resource_review_refuses_stale_source_without_a_phantom_allocation() {
        let (_dir, mut editor) = fixture(1);
        charging_task(&mut editor);
        let form = editor.integration.form.take().unwrap();
        let Task::Assignment(task) = &form.task else {
            panic!()
        };
        let provider = charging_targets(&editor, &form.document, true)
            .into_iter()
            .next()
            .unwrap();
        assert!(candidate(&editor, &form, task, &provider).is_ok());
        editor
            .apply(&[Edit::Rename {
                id: ObjectId::new("chassis").unwrap(),
                label: "Changed".into(),
            }])
            .unwrap();
        assert!(
            candidate(&editor, &form, task, &provider)
                .unwrap_err()
                .contains("Source changed")
        );
        assert!(
            editor
                .document()
                .unwrap()
                .definition()
                .integration()
                .unwrap()
                .assignments
                .is_empty()
        );
    }
}
