//! Shared read-only capture Structure and side analysis panel.
use super::*;
use crate::run::{Observation, Prepared};
use phoxal::model::identity::{ExecutionIdentity, InstanceId, ObjectId};

#[derive(Default)]
pub struct Inspection {
    pub open: bool,
    pub logs: bool,
    execution: bool,
    pub(crate) manual: super::manual::Panel,
    pub(super) controls: super::drive::Catalog,
    pub(crate) lens: Option<std::sync::Arc<crate::viewport::optics::Lens>>,
    pub(crate) plot: super::charts::Plot,
    pub selection: Option<Selection>,
}

pub(super) fn capture(editor: &Editor) -> Option<(&Prepared, &Observation)> {
    if !crate::scenario_ui::visual_active(editor) && !scene_visible(editor) {
        return None;
    }
    editor.displayed_capture()
}

pub(crate) fn dock_visible(ctx: &egui::Context, editor: &Editor) -> bool {
    let detached = crate::ui::panels::layout(ctx, crate::analysis_ui::PANEL_ROUTE).detached;
    inspector(editor).open
        && (detached || !editor.run.grab_tool || crate::scenario_ui::visual_active(editor))
        && (!editor.run.editing_start || crate::scenario_ui::visual_active(editor))
        && (!crate::workbench::work_area_maximized(editor) || detached)
        && (crate::scenario_ui::visual_active(editor) || scene_visible(editor))
}

pub(crate) fn open_inspection(editor: &mut Editor) {
    crate::workbench::restore_work_area_for_panel(editor, crate::analysis_ui::PANEL_ROUTE);
    let inspection = inspector_mut(editor);
    if !inspection.open {
        inspection.logs = false;
        inspection.execution = false;
    }
    inspection.open = true;
}

pub(crate) fn inspect_marker(editor: &mut Editor, selection: Selection) {
    open_inspection(editor);
    let inspector = inspector_mut(editor);
    inspector.selection = Some(selection);
    inspector.logs = false;
    inspector.execution = false;
    editor.revision = editor.revision.wrapping_add(1);
}

pub(crate) fn close_inspection(editor: &mut Editor) {
    inspector_mut(editor).open = false;
    editor.revision = editor.revision.wrapping_add(1);
}

pub(super) fn capture_menu(ui: &mut egui::Ui, editor: &mut Editor) {
    if widgets::submenu::command(
        ui,
        Icon::View,
        "View run data",
        "",
        capture(editor).is_some(),
        "Inspect measurements from this run.",
    ) {
        open_inspection(editor);
    }
}

fn selection_present(
    prepared: &Prepared,
    observation: &Observation,
    selection: &Selection,
) -> bool {
    match selection {
        Selection::Environment => true,
        Selection::Solid(id) => {
            prepared.graph.bodies.contains_key(id) || observation.runtime_bodies.contains_key(id)
        }
        Selection::Occurrence(scope) => {
            prepared
                .root
                .occurrences
                .iter()
                .any(|occurrence| &occurrence.path.instances == scope)
                || observation
                    .runtime_bodies
                    .keys()
                    .any(|id| id.scope.starts_with(scope))
        }
        _ => prepared.graph.assembly(selection.scope()).is_some(),
    }
}

pub(crate) fn capture_structure(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    reveal_current: bool,
) -> bool {
    let scripted = crate::scenario_ui::visual_active(editor);
    let retained = editor.displayed_run().mode == Mode::Stopped;
    if capture(editor).is_none() || (!scripted && retained && !dock_visible(ui.ctx(), editor)) {
        return false;
    }
    let state = editor.displayed_run();
    let prepared = state.prepared.clone().unwrap();
    let observation = state.observation.clone().unwrap();
    let identity = observation.identity.clone();
    let selection_key = ui.id().with(("captured-structure-selection", scripted));
    if inspector(editor)
        .selection
        .as_ref()
        .is_some_and(|selection| !selection_present(&prepared, &observation, selection))
    {
        inspector_mut(editor).selection = None;
        editor.revision = editor.revision.wrapping_add(1);
    }
    let query = crate::workbench::structure_heading(ui, editor, !scripted && retained);
    let mut selection = inspector(editor).selection.clone();
    let saved = (identity, selection.clone());
    let reveal = reveal_current
        || ui
            .data(|data| data.get_temp::<(ExecutionIdentity, Option<Selection>)>(selection_key))
            .as_ref()
            != Some(&saved);
    let manual = prepared.purpose == crate::run::Purpose::Manual;
    let subject = if manual {
        editor.run.subject.clone()
    } else {
        prepared.root.scenario_subject().cloned()
    };
    let primary = if manual {
        subject.as_ref()
    } else {
        prepared
            .root
            .world
            .as_ref()
            .and_then(|world| world.primary.as_ref())
            .or(subject.as_ref())
    };
    let scene_name = prepared
        .root
        .scene_document()
        .map_or("Environment", |scene| scene.header().name.as_str());
    let top = prepared
        .root
        .occurrences
        .iter()
        .filter(|o| o.path.instances.len() == 1);
    let show_context =
        |editor: &mut Editor, occurrence: &crate::resolution::Occurrence, row: egui::Response| {
            if !scripted
                && !retained
                && let Ok(id) =
                    phoxal::model::identity::ObjectId::new(occurrence.path.instances[0].as_str())
                && prepared
                    .root
                    .root()
                    .definition()
                    .children()
                    .iter()
                    .any(|child| child.id == occurrence.path.instances[0])
            {
                if row.double_clicked() {
                    editor.select(id.clone());
                    crate::workbench::open_scene_selection(editor);
                }
                row.context_menu(|ui| {
                    widgets::submenu::content(ui, |ui| {
                        crate::workbench::scene_object_actions(ui, editor, &id);
                    })
                });
            }
        };
    if !query.is_empty() {
        widgets::tree::results(ui, &query, |ui| {
            let mut count = 0;
            egui::ScrollArea::vertical()
                .id_salt("capture-filter")
                .show(ui, |ui| {
                    count += super::live_controls::browser(ui, editor, &query);
                    let mut hit = |name: &str, context: &str, icon: Icon, target: Selection| {
                        if !widgets::tree::matches(&query, &format!("{name} {context}")) {
                            return;
                        }
                        count += 1;
                        let row = widgets::tree::TreeRow {
                            label: name,
                            icon,
                            icon_color: theme::SECONDARY.color(),
                            selected: selection.as_ref() == Some(&target),
                            muted: false,
                        };
                        let response = row.editable(ui, "", context, false).response;
                        if response.clicked() {
                            selection = Some(target);
                            open_inspection(editor);
                        }
                    };
                    hit(
                        "Environment",
                        scene_name,
                        Icon::Scene,
                        Selection::Environment,
                    );
                    for occurrence in prepared
                        .root
                        .occurrences
                        .iter()
                        .filter(|o| !o.path.instances.is_empty())
                    {
                        let scope = &occurrence.path.instances;
                        let doc = &prepared.root.definitions[&occurrence.source].document;
                        let context = format!(
                            "{} · {}",
                            doc.header().name,
                            prepared.graph.scope_name(scope)
                        );
                        hit(
                            prepared.root.occurrence_name(occurrence),
                            &context,
                            Icon::definition(doc.kind()),
                            Selection::Occurrence(scope.clone()),
                        );
                        for body in prepared.graph.bodies.keys().filter(|a| a.scope == *scope) {
                            hit(
                                &doc.object_name(&body.object),
                                &context,
                                Icon::Solid,
                                Selection::Solid(body.clone()),
                            );
                        }
                    }
                    for (address, body) in &observation.runtime_bodies {
                        hit(
                            &prepared.spawned_body_name(body),
                            &format!("Copy {}", body.occurrence_number),
                            Icon::Solid,
                            Selection::Solid(address.clone()),
                        );
                    }
                });
            count
        });
    } else {
        widgets::tree::scroll(ui, ("captured-structure", scripted), |ui| {
            super::live_controls::browser(ui, editor, &query);
            let environment = widgets::tree::TreeRow {
                label: "Environment",
                icon: Icon::Scene,
                icon_color: theme::SECONDARY.color(),
                selected: selection == Some(Selection::Environment),
                muted: false,
            }
            .editable(ui, "", if retained { scene_name } else { "" }, false)
            .response
            .on_hover_text(format!(
                "{scene_name}\nInspect the captured gravity, ground and lighting."
            ));
            if reveal && selection == Some(Selection::Environment) {
                environment.scroll_to_me(None);
            }
            if environment.clicked() {
                selection = Some(Selection::Environment);
                open_inspection(editor);
            }
            ui.add_space(6.);
            for (index, occurrence) in top
                .clone()
                .filter(|occurrence| primary == occurrence.path.instances.first())
                .chain(top.filter(|occurrence| primary != occurrence.path.instances.first()))
                .enumerate()
            {
                if index == 1 && primary.is_some() && !manual {
                    ui.add_space(6.);
                    ui.weak("Scene participants");
                }
                let detail = if primary == occurrence.path.instances.first() {
                    if manual {
                        if prepared.subjects.len() > 1 {
                            "Manual control"
                        } else {
                            ""
                        }
                    } else if scripted && subject.as_ref() == primary {
                        "Under test"
                    } else {
                        "Primary"
                    }
                } else {
                    match occurrence.placement {
                        crate::source::Placement::Free => "Free",
                        crate::source::Placement::Fixed(_) => "Fixed",
                    }
                };
                let scope = &occurrence.path.instances;
                if let Some(row) =
                    hierarchy(ui, &prepared, scope, &mut selection, reveal, Some(detail))
                {
                    show_context(editor, occurrence, row);
                }
            }
            if !observation.runtime_bodies.is_empty() {
                ui.add_space(6.);
                ui.weak("Spawned bodies");
                let mut bodies = observation.runtime_bodies.iter().collect::<Vec<_>>();
                bodies.sort_unstable_by_key(|(address, body)| (body.occurrence_number, *address));
                for (address, body) in bodies {
                    let target = Selection::Solid(address.clone());
                    ui.push_id(address, |ui| {
                        let row = widgets::tree::TreeRow {
                            label: &prepared.spawned_body_name(body),
                            icon: Icon::Solid,
                            icon_color: theme::SECONDARY.color(),
                            selected: selection.as_ref() == Some(&target),
                            muted: false,
                        }
                        .show_with_detail(
                            ui,
                            &format!("Copy {}", body.occurrence_number),
                            None,
                        );
                        if reveal && selection.as_ref() == Some(&target) {
                            row.scroll_to_me(None);
                        }
                        if row.clicked() {
                            selection = Some(target);
                            open_inspection(editor);
                        }
                    });
                }
            }
            if scripted {
                crate::scenario_ui::capture_progress(ui, editor);
            } else if matches!(prepared.root.root().definition(), Definition::Scenario(_)) {
                ui.separator();
                crate::scenario_ui::structure(ui, editor);
            }
        });
    }
    ui.data_mut(|data| data.insert_temp(selection_key, saved));
    if selection != inspector(editor).selection {
        if !scripted
            && !retained
            && let Some(target @ Selection::Occurrence(scope)) = &selection
            && scope.len() == 1
            && let Some(id) = starting_participant(editor, target)
        {
            editor.select(id);
        }
        open_inspection(editor);
        inspector_mut(editor).selection = selection;
        editor.revision = editor.revision.wrapping_add(1);
    }
    true
}

/// A pick on a body belongs to its whole participant when editing the start.
/// A reused ID from a replaced definition must not redirect either action.
pub(super) fn starting_participant(editor: &Editor, selection: &Selection) -> Option<ObjectId> {
    let capture = editor.run.state.prepared.as_ref()?;
    let owner = selection.scope().first()?;
    let current = editor.resolved.as_ref()?;
    let occurrence =
        capture.root.occurrences.iter().find(|occurrence| {
            occurrence.path.instances.as_slice() == std::slice::from_ref(owner)
        })?;
    if !crate::workbench::activity::captured_occurrence_is_current(
        current,
        &capture.root.entry,
        occurrence,
    ) {
        return None;
    }
    ObjectId::new(owner.as_str()).ok()
}

fn authored_object(selection: &Selection) -> Option<&ObjectId> {
    match selection {
        Selection::Solid(id)
        | Selection::Joint(id)
        | Selection::Actuation(id)
        | Selection::Encoder(id)
        | Selection::Brake(id)
        | Selection::ContactSensor(id)
        | Selection::PerceptionSensor(id)
        | Selection::Imu(id)
        | Selection::Light(id)
        | Selection::Vacuum(id)
        | Selection::ChargePort(id) => Some(&id.object),
        Selection::Host(origin) | Selection::Battery(origin) => Some(&origin.capability),
        _ => None,
    }
}

pub(super) fn open_occurrence_in_design(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    prepared: &Prepared,
    occurrence: &crate::resolution::Occurrence,
    object: Option<&ObjectId>,
) -> bool {
    use crate::workbench::activity;
    if crate::scenario_ui::visual_active(editor) {
        return false;
    }
    let current = editor.resolved.as_ref().is_some_and(|root| {
        activity::captured_occurrence_is_current(root, &prepared.root.entry, occurrence)
    });
    let enabled = current
        && !editor.run.preparing
        && !editor.edit_in_progress_except_occurrence_inspection()
        && editor.recovery.is_none();
    let action = widgets::button::icon_action(
        ui,
        Icon::Solid,
        activity::open_design_label(
            prepared.root.definitions[&occurrence.source]
                .document
                .kind(),
        ),
        widgets::Action::Ordinary,
        enabled,
    )
    .on_hover_text("Open this occurrence’s authored definition. A running simulation pauses.");
    let action = if current {
        action.on_disabled_hover_text(
            "Finish preparation or the active edit before opening this definition.",
        )
    } else {
        action.on_disabled_hover_text(
            "This captured occurrence no longer matches the authored setup.",
        )
    };
    if action.clicked() {
        open_design(editor, prepared, occurrence, object);
        return true;
    }
    false
}

fn open_design(
    editor: &mut Editor,
    prepared: &Prepared,
    occurrence: &crate::resolution::Occurrence,
    object: Option<&ObjectId>,
) {
    if let Err(error) = crate::workbench::activity::open_captured_occurrence_in_design(
        editor,
        &prepared.root.entry,
        occurrence,
    ) {
        editor.fail(error);
    } else if let Some(object) = object.filter(|object| {
        editor
            .document()
            .is_some_and(|doc| doc.object_element(object.as_str()).is_some())
    }) {
        editor.select(object.clone());
    }
}

pub(crate) fn analysis_content(ui: &mut egui::Ui, editor: &mut Editor, detached: bool) {
    if capture(editor).is_none() {
        ui.weak("Start a simulation or test to see signals, execution and Driver logs.");
        return;
    }
    let prepared = editor.displayed_run().prepared.clone().unwrap();
    let observation = editor.displayed_run().observation.clone().unwrap();
    let scripted = crate::scenario_ui::visual_active(editor);
    let state = editor.displayed_run();
    let mode = if scripted
        && editor
            .scenarios
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.results.as_ref())
            .is_some_and(|report| {
                report
                    .results
                    .iter()
                    .any(|case| case.status == crate::scenario::Status::Faulted)
            }) {
        Mode::Faulted
    } else {
        state.mode
    };
    let mut authored = None;
    ui.spacing_mut().item_spacing.y = 6.;
    ui.spacing_mut().scroll = crate::ui::theme::solid_scroll_style();
    let manual = prepared.purpose == crate::run::Purpose::Manual;
    if manual {
        let inspection = inspector_mut(editor);
        inspection.logs = false;
        inspection.execution = false;
    } else {
        ui.horizontal_wrapped(|ui| {
            for (label, selected, logs, execution) in [
                (
                    "Signals",
                    !inspector(editor).logs && !inspector(editor).execution,
                    false,
                    false,
                ),
                ("Execution", inspector(editor).execution, false, true),
                ("Driver logs", inspector(editor).logs, true, false),
            ] {
                if widgets::tabs::button(ui, selected, label).clicked() {
                    inspector_mut(editor).logs = logs;
                    inspector_mut(editor).execution = execution;
                }
            }
            if !inspector(editor).logs {
                let execution = &prepared.powered.plan.execution;
                let related = match inspector(editor).selection.as_ref() {
                    Some(Selection::Driver(scope)) => {
                        execution.get(scope).cloned().map(Selection::Host)
                    }
                    Some(
                        Selection::Actuation(id) | Selection::Encoder(id) | Selection::Joint(id),
                    ) if execution.contains_key(&id.scope) => {
                        Some(Selection::Driver(id.scope.clone()))
                    }
                    _ => None,
                };
                if let Some(target) = related {
                    let (icon, label) = if matches!(target, Selection::Host(_)) {
                        (Icon::Host, "Inspect Host")
                    } else {
                        (Icon::Driver, "Inspect Driver")
                    };
                    let response = if ui.available_width() > 260. && (scripted || detached) {
                        widgets::button::icon_action(
                            ui,
                            icon,
                            label,
                            widgets::Action::Ordinary,
                            true,
                        )
                    } else {
                        widgets::button::toolbar_icon(ui, icon, label, label, None, true)
                    };
                    if response.clicked() {
                        inspector_mut(editor).selection = Some(target);
                        editor.revision = editor.revision.wrapping_add(1);
                    }
                }
            }
        });
    }
    let previous_setup = !scripted && source_changed(editor);
    if mode == Mode::Faulted {
        ui.colored_label(theme::WARNING.color(), "Faulted run");
    }
    if previous_setup {
        ui.colored_label(theme::WARNING.color(), "Capture from previous setup")
            .on_hover_text(
                "These signals, events, and logs use the setup captured when this run started.",
            );
    } else if !scripted && mode == Mode::Stopped {
        ui.weak("Captured run · Read only");
    }
    if !manual || previous_setup || matches!(mode, Mode::Stopped | Mode::Faulted) {
        ui.separator();
    }
    if !inspector(editor).logs && !inspector(editor).execution {
        super::live_inspector::selection_header(ui, editor, &prepared);
    }
    let selection = inspector(editor).selection.clone();
    let token = (
        observation.identity.clone(),
        selection.clone(),
        inspector(editor).logs,
        inspector(editor).execution,
    );
    let key = ui.id().with("runtime-inspection-content");
    let changed = ui.data_mut(|data| {
        let changed = data
            .get_temp::<(ExecutionIdentity, Option<Selection>, bool, bool)>(key)
            .as_ref()
            != Some(&token);
        data.insert_temp(key, token);
        changed
    });
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt("runtime-details")
        .auto_shrink([false, false]);
    if changed {
        scroll = scroll.vertical_scroll_offset(0.);
    }
    let Some(selection) = selection.as_ref() else {
        ui.weak("Select a captured object in the sidebar or viewport.");
        return;
    };
    if inspector(editor).execution {
        if let Some(trace) = &observation.trace {
            let host = match selection {
                Selection::Host(origin) => Some(origin.to_string()),
                _ => None,
            };
            let mut entries = trace
                .recent
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .entries();
            entries.retain(|entry| entry.time_ns <= observation.time_ns);
            entries.sort_by_key(|entry| entry.time_ns);
            ui.push_id(&observation.identity, |ui| {
                crate::analysis_ui::event_list(
                    ui,
                    entries.iter().rev().map(AsRef::as_ref),
                    false,
                    crate::analysis_ui::events::Scope {
                        occurrence: selection.scope(),
                        host: host.as_deref(),
                    },
                    |scope| prepared.graph.named_scope(scope),
                    editor
                        .analysis
                        .live_execution
                        .for_run(&observation.identity),
                )
            });
        } else {
            ui.weak("No execution events are available.");
        }
    } else if inspector(editor).logs {
        scoped_console(
            ui,
            &prepared,
            &observation,
            selection,
            &mut editor.analysis.live_logs,
        );
    } else {
        scroll.show(ui, |ui| {
            if !prepared.setup_warnings.is_empty() {
                ui.collapsing("Setup warnings", |ui| {
                    for warning in &prepared.setup_warnings {
                        ui.label(warning);
                    }
                });
            }
            faults(ui, &prepared, &observation, selection);
            if let Selection::Joint(id) = selection
                && let Some(constraint) =
                    prepared.graph.constraints.iter().find(|c| &c.address == id)
                && constraint.joint.is_none()
                && (scripted || mode != Mode::Stopped)
                && widgets::action(ui, "View from parent body", widgets::Action::Ordinary, true)
                    .clicked()
            {
                frame_from_parent(editor, constraint, &observation);
            }
            let light_status_visible = super::live_inspector::show(
                ui,
                editor,
                &prepared,
                &observation,
                selection,
                !scripted,
            );
            let device_readings = matches!(
                selection,
                Selection::Actuation(_) | Selection::Brake(_) | Selection::Encoder(_)
            ) || (matches!(selection, Selection::Light(_))
                && !light_status_visible);
            if device_readings {
                readings(ui, editor, &prepared, &observation, selection, mode);
            }
            if let Some(occurrence) = prepared.root.occurrences.iter().find(|occurrence| {
                occurrence.path.instances == selection.scope() && !selection.scope().is_empty()
            }) && open_occurrence_in_design(
                ui,
                editor,
                &prepared,
                occurrence,
                authored_object(selection),
            ) {
                return;
            }
            super::charts::add_to_plot(ui, editor, &prepared, &observation, selection);
            if light_status_visible {
                ui.collapsing("Light details", |ui| {
                    readings(ui, editor, &prepared, &observation, selection, mode);
                });
            } else if !device_readings {
                readings(ui, editor, &prepared, &observation, selection, mode);
            }
            if scripted
                && let Some(occurrence) = prepared.root.occurrences.iter().find(|occurrence| {
                    occurrence.path.instances == selection.scope() && !selection.scope().is_empty()
                })
                && widgets::action(
                    ui,
                    "View authored setup",
                    widgets::Action::Ordinary,
                    mode == Mode::Stopped
                        || scripted && !crate::scenario_ui::visual_executing(editor),
                )
                .on_disabled_hover_text("Stop the run or let the test finish before opening setup.")
                .clicked()
            {
                authored = Some((occurrence, authored_object(selection).cloned()));
            }
            if detached
                && observation.trace.is_some()
                && !matches!(selection, Selection::PerceptionSensor(_))
            {
                super::charts::show(ui, editor);
            }
            ui.collapsing("Source and capture", |ui| {
                ui.weak(format!(
                    "Time {:.6} s · tick {}",
                    observation.time_ns as f64 / 1e9,
                    observation.tick
                ));
                ui.weak(format!(
                    "Run {} · generation {}",
                    observation.identity.run,
                    observation.identity.generation.get()
                ));
                ui.weak(format!(
                    "Last admitted input {}",
                    observation.last_input_sequence
                ));
                let source = prepared
                    .root
                    .occurrences
                    .iter()
                    .find(|occurrence| occurrence.path.instances == selection.scope())
                    .map_or(&prepared.root.entry, |occurrence| &occurrence.source);
                ui.add(
                    egui::Label::new(egui::RichText::new(source.display().to_string()).monospace())
                        .selectable(true)
                        .wrap(),
                );
            });
        });
    }
    if let Some((occurrence, object)) = authored {
        crate::scenario_ui::return_to_scene(editor);
        open_design(editor, &prepared, occurrence, object.as_ref());
    }
}

fn scoped_console(
    ui: &mut egui::Ui,
    prepared: &Prepared,
    obs: &Observation,
    selection: &Selection,
    filters: &mut crate::analysis_ui::events::LiveFilter,
) {
    let title = match selection {
        Selection::Host(origin) => format!(
            "{} · {}",
            prepared.graph.scope_name(&origin.scope),
            resource_name(prepared, origin)
        ),
        Selection::Driver(scope) => format!("{} · Driver", prepared.graph.scope_name(scope)),
        Selection::Battery(origin) => format!(
            "{} · {} consumers",
            prepared.graph.scope_name(&origin.scope),
            resource_name(prepared, origin)
        ),
        Selection::Joint(id) if id.scope.is_empty() => object_name(prepared, id),
        selection => prepared.graph.scope_name(selection.scope()).to_owned(),
    };
    ui.strong(format!("Driver logs · {title}"));
    driver_logs(ui, obs, prepared, selection, filters)
}

fn faults(ui: &mut egui::Ui, prepared: &Prepared, obs: &Observation, selection: &Selection) {
    let scope = selection.scope();
    for driver in obs
        .powered
        .power_retired_drivers
        .iter()
        .filter(|driver| selection.includes_driver(prepared, driver))
    {
        ui.colored_label(
            theme::WARNING.color(),
            format!(
                "Driver retired after physical power loss · {}",
                prepared.graph.scope_name(driver)
            ),
        );
        ui.weak("Use Reset run or Play changes to restart this driver after power loss.");
    }
    for (host, error) in &obs.powered.host_faults {
        let assigned = prepared
            .powered
            .plan
            .execution
            .iter()
            .any(|(driver, provider)| {
                selection.includes_driver(prepared, driver) && provider == host
            });
        let selected_host = match selection {
            Selection::Host(origin) => origin == host,
            Selection::Driver(_) => false,
            _ => !scope.is_empty() && host.scope.starts_with(scope),
        };
        if selected_host || assigned {
            ui.colored_label(theme::WARNING.color(),format!("Host stopped · {}: {}",prepared.graph.scope_name(&host.scope), error.message))
                            .on_hover_text(format!("Computing {host}. Reset run reruns the captured code. Play changes uses current source."));
        }
    }
}

fn readings(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    prepared: &Prepared,
    obs: &Observation,
    selection: &Selection,
    mode: Mode,
) {
    match selection {
        Selection::Environment => environment_details(ui, prepared, obs),
        Selection::Occurrence(scope) => occurrence_details(ui, prepared, obs, scope, mode),
        Selection::Solid(id) => {
            crate::device_model::details(ui, &prepared.root, &id.scope);
            solid_details(ui, prepared, obs, id);
        }
        Selection::Encoder(id) => encoder_details(ui, prepared, obs, id),
        Selection::Actuation(id) => joint_features::actuation(ui, prepared, obs, id, mode),
        Selection::Brake(id) => joint_features::brake(ui, prepared, obs, id, mode),
        Selection::Joint(id) => joint_details(ui, prepared, obs, id, mode),
        Selection::Driver(scope) => execution::driver(ui, prepared, obs, scope, mode),
        Selection::Host(origin) => execution::host(ui, prepared, obs, origin, mode),
        Selection::Battery(origin) => energy::battery(ui, prepared, obs, origin, mode),
        Selection::ContactSensor(id) => physical_capabilities::contact(ui, prepared, obs, id),
        Selection::PerceptionSensor(id) => {
            if physical_capabilities::range(ui, prepared, obs, id, mode.into()) {
                super::camera_view::open(editor, &obs.identity, id);
            }
        }
        Selection::Imu(id) => physical_capabilities::imu(ui, prepared, obs, id),
        Selection::Light(id) => physical_capabilities::light(ui, prepared, obs, id, mode),
        Selection::Vacuum(id) => physical_capabilities::vacuum(ui, prepared, obs, id),
        Selection::ChargePort(id) => physical_capabilities::charging(ui, prepared, obs, id, mode),
    }
}

fn environment_details(ui: &mut egui::Ui, prepared: &Prepared, observation: &Observation) {
    use widgets::inspector::{numeric_readout, vector};
    let applied = observation.environment;
    let ground = |ui: &mut egui::Ui| {
        ui.strong("Ground");
        let Some(friction) = applied.ground_friction else {
            ui.weak("Built-in ground is off.");
            return;
        };
        let ground = &prepared.ground_material;
        widgets::inspector::readout(ui, "Material", ground.name(), "");
        if let Some(tick) = applied.ground_friction_changed_at_tick {
            numeric_readout(ui, "Applied friction", friction, "");
            numeric_readout(ui, "Captured friction", ground.properties.friction, "");
            ui.weak(format!("Scenario changed ground friction at tick {tick}"));
        } else {
            numeric_readout(ui, "Friction", friction, "");
        }
        numeric_readout(ui, "Restitution", ground.properties.restitution, "");
        if let Some(provenance) = ground.provenance() {
            ui.weak(provenance);
        }
    };
    let physics = |ui: &mut egui::Ui| {
        ui.strong("World physics");
        if let Some(tick) = applied.gravity_changed_at_tick {
            vector(ui, "Applied gravity", "m/s²", applied.gravity);
            vector(ui, "Captured gravity", "m/s²", prepared.environment.gravity);
            ui.weak(format!("Scenario changed gravity at tick {tick}"));
        } else {
            vector(ui, "Gravity", "m/s²", applied.gravity);
        }
        numeric_readout(
            ui,
            "Physics step",
            prepared.environment.step_ns as f64 / 1e6,
            "ms",
        );
        widgets::inspector::readout(
            ui,
            "Solver quality",
            prepared.environment.solver.label(),
            "",
        );
    };
    if ui.available_width() >= 660. {
        ui.scope(|ui| {
            let spacing = ui.spacing().item_spacing.x;
            ui.spacing_mut().item_spacing.x = 20.;
            ui.columns(2, |columns| {
                for column in columns.iter_mut() {
                    column.spacing_mut().item_spacing.x = spacing;
                }
                ground(&mut columns[0]);
                physics(&mut columns[1]);
            });
        });
    } else {
        ground(ui);
        ui.add_space(10.);
        physics(ui);
    }
    if let Some(world) = &prepared.root.world {
        ui.collapsing("Environment source", |ui| {
            ui.label(world.environment_source.display().to_string());
        });
    }
}

fn solid_details(
    ui: &mut egui::Ui,
    prepared: &Prepared,
    obs: &Observation,
    id: &crate::assembly::Address,
) {
    use widgets::inspector::{numeric_readout, vector};
    let runtime = obs.runtime_bodies.get(id);
    let name = runtime.map_or_else(
        || object_name(prepared, id),
        |body| prepared.spawned_body_name(body),
    );
    if let Some(runtime) = runtime {
        ui.strong(format!("{name} · Copy {}", runtime.occurrence_number));
    } else {
        ui.strong(format!("{name} · Solid"));
    }
    let (Some(pose), Some(state), Some(body)) = (
        obs.poses.get(id),
        obs.bodies.get(id),
        match runtime {
            Some(body) => prepared.spawned_body(body),
            None => prepared.graph.bodies.get(id),
        },
    ) else {
        ui.colored_label(
            theme::WARNING.color(),
            "Selection is unavailable in this capture",
        );
        return;
    };
    let motion = |ui: &mut egui::Ui| {
        ui.weak(if state.sleeping { "Sleeping" } else { "Awake" });
        numeric_readout(ui, "Mass", state.mass_kg, "kg");
        let [x, y, z] = state.linear_velocity;
        let speed = x.hypot(y).hypot(z);
        if speed < 0.0001 {
            widgets::inspector::readout(ui, "Linear speed", "≈0", "m/s")
                .on_hover_text(format!("{speed} m/s"));
        } else {
            numeric_readout(ui, "Linear speed", speed, "m/s");
        }
    };
    let material = |ui: &mut egui::Ui| {
        ui.strong(body.materials.primary.name());
        crate::ui::material::readout(ui, &body.materials.primary, true);
        if !body.solid.regions.is_empty() {
            egui::CollapsingHeader::new("GLB regions").show(ui, |ui| {
                for region in &body.solid.regions {
                    ui.collapsing(&region.material, |ui| {
                        let material = body.materials.for_region(Some(&region.material));
                        ui.label(material.name());
                        crate::ui::material::readout(ui, material, true);
                    });
                }
            });
        }
    };
    let contact = |ui: &mut egui::Ui| contact_summary(ui, prepared, obs, id, state);
    if ui.available_width() >= 720. {
        ui.scope(|ui| {
            let spacing = ui.spacing().item_spacing.x;
            ui.spacing_mut().item_spacing.x = 20.;
            ui.columns(3, |columns| {
                for column in columns.iter_mut() {
                    column.spacing_mut().item_spacing.x = spacing;
                }
                motion(&mut columns[0]);
                material(&mut columns[1]);
                contact(&mut columns[2]);
            });
        });
    } else {
        motion(ui);
        ui.separator();
        material(ui);
        ui.separator();
        contact(ui);
    }
    ui.collapsing("Mass and dynamics", |ui| {
        vector(ui, "Local center of mass", "m", state.center_of_mass);
        vector(ui, "Principal inertia", "kg m²", state.principal_inertia);
        numeric_readout(ui, "Linear damping", body.solid.linear_damping, "s⁻¹");
        numeric_readout(ui, "Angular damping", body.solid.angular_damping, "s⁻¹");
        if body.solid.rolling_resistance_m > 0. {
            numeric_readout(
                ui,
                "Rolling resistance arm",
                body.solid.rolling_resistance_m * 1000.,
                "mm",
            );
        }
    });
    ui.collapsing("Pose and source", |ui| {
        vector(ui, "Position", "m", pose.position);
        ui.weak(format!("Orientation XYZW · {:.6?}", pose.rotation));
        vector(ui, "Linear velocity", "m/s", state.linear_velocity);
        vector(ui, "Angular velocity", "rad/s", state.angular_velocity);
        let asset = crate::assets::key(&body.source, &body.solid.geometry)
            .and_then(|key| prepared.assets.get(&key))
            .map(std::sync::Arc::as_ref);
        ui.weak(match body.solid.mass {
            crate::source::MassProperties::Manual { .. } => "Manual mass properties",
            crate::source::MassProperties::Derived => {
                "Mass properties derived from geometry and material"
            }
        });
        if let Ok((_, _, label)) = crate::mechanics::collision(&body.solid, asset) {
            ui.weak(label);
        }
        ui.weak(body.source.display().to_string());
        ui.weak(id.to_string());
    });
}

fn contact_summary(
    ui: &mut egui::Ui,
    prepared: &Prepared,
    observation: &Observation,
    selected: &crate::assembly::Address,
    state: &crate::run::BodyState,
) {
    use widgets::inspector::{caption, numeric_readout, vector};
    if observation.tick == 0 {
        ui.weak("Contacts appear after the first physics step.");
        return;
    }
    if state.contacts + state.predictive_contacts == 0 {
        ui.weak("No contacts");
        return;
    }
    ui.strong(match state.contacts {
        0 => "No touching pairs".into(),
        1 => "1 touching pair".into(),
        count => format!("{count} touching pairs"),
    });
    if state.predictive_contacts > 0 {
        let count = state.predictive_contacts;
        ui.weak(if count == 1 {
            "1 predictive pair".into()
        } else {
            format!("{count} predictive pairs")
        });
    }
    let Some(snapshot) = &observation.contact_snapshot else {
        return;
    };
    let mut contacts = snapshot
        .pairs
        .iter()
        .filter_map(|pair| {
            let own = pair
                .sides
                .iter()
                .position(|side| side.body.as_ref() == Some(selected))?;
            Some((pair, own))
        })
        .peekable();
    if contacts.peek().is_none() && snapshot.truncated {
        ui.weak("This contact is outside the current detail capture.");
        return;
    }
    ui.collapsing("Contact groups", |ui| {
        caption(
            ui,
            format!(
                "Solver interval · {:.6} to {:.6} s",
                (snapshot.ended_at_ns - snapshot.interval_ns) as f64 / 1e9,
                snapshot.ended_at_ns as f64 / 1e9,
            ),
        );
        for (pair, own) in contacts {
            let label = |index: usize| {
                let side = &pair.sides[index];
                let name = side.body.as_ref().map_or_else(
                    || "Ground".to_owned(),
                    |address| object_name(prepared, address),
                );
                let region = side
                    .region
                    .as_deref()
                    .map(|region| format!(" / {region}"))
                    .unwrap_or_default();
                format!("{name}{region} · {}", side.material.name())
            };
            let key = pair
                .sides
                .each_ref()
                .map(|side| (&side.body, side.part, &side.region));
            ui.push_id(key, |ui| {
                ui.add_space(6.);
                ui.strong(label(own));
                ui.label(format!("Against {}", label(1 - own)));
                ui.weak(match (pair.touching, pair.normal_impulse_ns > 0.) {
                    (true, true) => "Touching · solver load",
                    (true, false) => "Touching",
                    (false, true) => "Predictive · solver load",
                    (false, false) => "Predictive",
                });
                if !pair.touching {
                    numeric_readout(ui, "Surface gap", pair.separation_m * 1000., "mm");
                }
                numeric_readout(ui, "Combined friction", pair.friction, "");
                numeric_readout(ui, "Combined restitution", pair.restitution, "");
                numeric_readout(
                    ui,
                    "Normal impulse for this group",
                    pair.normal_impulse_ns,
                    "N·s",
                );
                numeric_readout(
                    ui,
                    "Step-average normal load",
                    pair.normal_impulse_ns / (snapshot.interval_ns as f64 / 1e9),
                    "N",
                );
                ui.collapsing("Representative contact point", |ui| {
                    vector(ui, "Position", "m", pair.representative_point);
                    let normal = if own == 0 {
                        pair.representative_normal
                    } else {
                        pair.representative_normal.map(|component| -component)
                    };
                    vector(ui, "Normal toward the other collider", "", normal);
                });
                ui.separator();
            });
        }
        if snapshot.truncated {
            ui.weak("This snapshot displays up to 128 active contact groups.");
        }
    });
}

fn occurrence_details(
    ui: &mut egui::Ui,
    prepared: &Prepared,
    obs: &Observation,
    scope: &[InstanceId],
    mode: Mode,
) {
    ui.strong(prepared.graph.scope_name(scope));
    let plan = &prepared.powered.plan;
    let unpowered = plan
        .power
        .iter()
        .filter_map(|(consumer, supply)| {
            use crate::resources::Consumer;
            let path = match consumer {
                Consumer::Physical(path) | Consumer::Driver(path) => path,
                Consumer::Computing(origin) | Consumer::ChargingStorage(origin) => &origin.scope,
            };
            path.starts_with(scope).then_some(supply)
        })
        .chain(
            plan.charging_storage
                .iter()
                .filter_map(|(port, supply)| port.scope.starts_with(scope).then_some(supply)),
        )
        .any(|supply| {
            !obs.powered
                .batteries
                .get(supply)
                .is_some_and(|energy| *energy > 0.)
        });
    if unpowered {
        ui.colored_label(theme::WARNING.color(), "Power unavailable");
    }
    if plan
        .drivers
        .iter()
        .any(|driver| driver.scope.starts_with(scope))
    {
        let offline = unpowered
            || mode == Mode::Faulted
            || obs
                .powered
                .power_retired_drivers
                .iter()
                .any(|driver| driver.starts_with(scope))
            || plan.execution.iter().any(|(driver, host)| {
                driver.starts_with(scope) && obs.powered.host_faults.contains_key(host)
            });
        if mode == Mode::Stopped {
            ui.weak("Program execution ended");
        } else if offline {
            ui.colored_label(theme::WARNING.color(), "Program execution unavailable");
        } else {
            ui.weak("Program execution ready");
        }
    }
    crate::device_model::details(ui, &prepared.root, scope);
    let bodies = obs
        .bodies
        .iter()
        .filter(|(a, _)| a.scope.starts_with(scope));
    let count = bodies.clone().count();
    if count == 1 {
        let (address, _) = bodies.clone().next().expect("one captured Solid");
        solid_details(ui, prepared, obs, address);
    } else if count > 1 {
        ui.label(format!("{count} Solids"));
        widgets::inspector::numeric_readout(
            ui,
            "Total mass",
            bodies.map(|(_, body)| body.mass_kg).sum(),
            "kg",
        );
    } else {
        ui.weak("This System has no physical Solids in the capture.");
    }
    let system = prepared
        .root
        .system_owner(scope)
        .is_some_and(|owner| owner.path.instances.as_slice() == scope);
    let supply = plan.system_power.get(scope);
    let external = plan.external_power.contains(scope);
    if system || supply.is_some() || external {
        ui.separator();
        ui.strong("Power");
        use widgets::inspector::readout;
        if let Some(supply) = supply {
            readout(
                ui,
                "Supply",
                &format!(
                    "Modeled Battery · {} / {}",
                    prepared.graph.scope_name(&supply.scope),
                    resource_name(prepared, supply)
                ),
                "",
            );
        } else if external {
            readout(ui, "Supply", "External simulation power", "");
        }
        if system {
            system_consumption(ui, obs, scope);
        }
    }
    if !system {
        for (port, step) in &obs.charging {
            if port.scope.starts_with(scope) {
                ui.label(format!("Dock {} · {}", port.object, step.status));
            }
        }
    }
    for (computer, step) in &obs.powered.computing {
        if computer.scope.starts_with(scope) {
            ui.label(format!(
                "Computing {}: {} callbacks · {} reserved fuel",
                computer.capability, step.callbacks, step.reserved_fuel
            ));
            ui.label(format!("Activity estimate: {:.9} J", step.activity_j));
            ui.weak(format!(
                "Computing effects · {:.6} to {:.6} s",
                step.started_at_ns as f64 / 1e9,
                (step.started_at_ns + step.duration_ns) as f64 / 1e9
            ));
        }
    }
    if obs
        .powered
        .events
        .iter()
        .any(|event| event.scope.starts_with(scope))
    {
        ui.collapsing("Public events", |ui| {
            if obs.powered.dropped_events > 0 {
                ui.weak(format!(
                    "{} older events dropped from this Run",
                    obs.powered.dropped_events
                ));
            }
            for event in obs
                .powered
                .events
                .iter()
                .filter(|event| event.scope.starts_with(scope))
                .rev()
                .take(64)
            {
                let name = event.event.id.rsplit("::").next().unwrap_or(&event.event.id);
                let owner = prepared.graph.scope_name(&event.scope);
                ui.label(format!(
                    "{:.3} s · {owner} · {name}",
                    event.available_at_ns as f64 / 1e9
                ))
                .on_hover_text(format!(
                    "Run generation {} · Host generation {} · Host {}\nEmitted {:.6} s · eligible {:.6} s\n{}",
                    event.run_generation,
                    event.host_generation,
                    event.host,
                    event.emitted_at_ns as f64 / 1e9,
                    event.available_at_ns as f64 / 1e9,
                    event.event.id
                ));
                if let Some(description) = prepared
                    .powered
                    .hosts
                    .values()
                    .flat_map(|host| &host.slots)
                    .find(|slot| slot.driver.scope == event.scope)
                    .and_then(|slot| {
                        slot.metadata.events.iter().find(|item| item.id == event.event.id)
                    })
                {
                    ui.weak(
                        description
                            .fields
                            .iter()
                            .zip(&event.event.values)
                            .map(|(field, value)| {
                                format!("{}: {value:.6} {}", field.name, field.unit)
                            })
                            .collect::<Vec<_>>()
                            .join(" · "),
                    );
                }
            }
        });
    }
}

fn system_consumption(ui: &mut egui::Ui, obs: &Observation, scope: &[InstanceId]) {
    use widgets::inspector::{caption, numeric_readout, readout};

    let Some(step) = obs
        .powered
        .system_consumption
        .get(scope)
        .filter(|step| step.duration_ns > 0)
    else {
        caption(
            ui,
            if obs.tick == 0 {
                "Awaiting first energy interval"
            } else {
                "System consumption estimate unavailable"
            },
        );
        return;
    };
    caption(ui, "Simulation estimates");
    for (name, value, unit) in [
        ("Power draw", step.draw_w, "W"),
        ("Energy consumed", step.energy_consumed_j, "J"),
    ] {
        if let Some(value) = value {
            numeric_readout(ui, name, value, unit);
        } else {
            readout(ui, name, "Unavailable", "");
        }
    }
    caption(
        ui,
        format!(
            "Power interval · {:.6} to {:.6} s",
            step.started_at_ns as f64 / 1e9,
            step.started_at_ns.saturating_add(step.duration_ns) as f64 / 1e9
        ),
    );
}

fn frame_from_parent(
    editor: &mut Editor,
    constraint: &crate::assembly::Constraint,
    observation: &Observation,
) {
    use bevy::math::{DQuat, DVec3};
    if let Some((frame, _)) = observation.constraint_frames(constraint) {
        let from = DQuat::from_array(frame.rotation) * DVec3::NEG_Z;
        if from.x.hypot(from.y) > 0.1 {
            editor.view.yaw = (from.y.atan2(from.x) - 0.68) as f32;
            editor.view.pitch = 0.32;
        } else {
            editor.view.pitch = (from.z.signum() * 1.2) as f32;
        }
        editor.view.roll = 0.;
    }
    crate::viewport::fit(editor);
    if editor.pending_frame.is_none() {
        editor.view.distance = (editor.view.distance * 1.2).min(100000.);
    }
}

pub(crate) fn motion_speed(ctx: &egui::Context, editor: &Editor) {
    if !matches!(editor.displayed_run().mode, Mode::Running | Mode::Paused) {
        return;
    }
    let Some((prepared, observation)) = capture(editor) else {
        return;
    };
    use crate::source::JointKind;
    let joint = inspector(editor)
        .selection
        .as_ref()
        .and_then(Selection::joint)
        .and_then(|id| prepared.graph.constraints.iter().find(|c| &c.address == id))
        .filter(|c| {
            c.joint
                .as_ref()
                .is_some_and(|joint| joint.kind != JointKind::Fixed)
        })
        .or_else(|| {
            let mut drives = prepared.graph.constraints.iter().filter(|c| {
                c.joint
                    .as_ref()
                    .is_some_and(|joint| joint.actuation.is_some())
            });
            let drive = drives.next()?;
            drives.next().is_none().then_some(drive)
        });
    let Some(constraint) = joint else { return };
    let Some(&speed) = observation.joint_velocities.get(&constraint.address) else {
        return;
    };
    let linear = constraint
        .joint
        .as_ref()
        .is_some_and(|joint| joint.kind == JointKind::Linear);
    let measure = motion_label(speed, linear);
    let hud = egui::Area::new(egui::Id::new("test-motion-speed"))
        .fixed_pos(editor.canvas.left_top() + egui::vec2(12., 12.))
        .interactable(false)
        .show(ctx, |ui| {
            widgets::surface::viewport(ui, 8., |ui| {
                ui.set_max_width((editor.canvas.width() - 30.).clamp(120., 300.));
                ui.strong(object_name(prepared, &constraint.address));
                ui.label(measure);
            });
        });
    crate::ui::annotations::protect(ctx, hud.response.rect);
}

fn motion_label(speed: f64, linear: bool) -> String {
    if linear {
        format!("{speed:.2} m/s")
    } else {
        format!(
            "{speed:.2} rad/s · {:.0} RPM",
            speed * 60. / std::f64::consts::TAU
        )
    }
}

#[cfg(test)]
mod tests {
    use super::motion_label;

    #[test]
    fn speed_readout_preserves_reverse_motion_in_both_units() {
        assert_eq!(
            motion_label(-std::f64::consts::TAU, false),
            "-6.28 rad/s · -60 RPM"
        );
        assert_eq!(motion_label(-0.125, true), "-0.12 m/s");
    }
}
