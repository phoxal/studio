//! Playback and passive observations are distinct from source property editors.
use crate::source::Definition;
use crate::{
    app::Editor,
    run::Mode,
    ui::{icons::Icon, theme, widgets},
};
use bevy_egui::egui;
#[cfg(test)]
mod build_qualification;
mod build_result;
pub(crate) mod camera_view;
#[cfg(test)]
mod camera_workflow_qualification;
#[cfg(test)]
mod capability_qualification;
pub(crate) mod charts;
mod energy;
mod execution;
mod inspection;
#[cfg(test)]
mod inspection_qualification;
mod joint_features;
pub(crate) mod live_controls;
mod live_inspector;
mod manual;
mod physical_capabilities;
mod playback;
pub(crate) mod readiness;
mod timeline;
pub(crate) use build_result::{available as build_output_available, open as open_build_output};
pub(crate) use inspection::{
    Inspection, analysis_content, capture_structure, close_inspection, dock_visible,
    inspect_marker, motion_speed, open_inspection,
};
pub(crate) use live_controls::LiveControls;
pub(crate) use playback::{panel as transport, source_lifecycle};

/// Release inputs before navigation retains this simulation capture.
pub(crate) fn release_viewport(editor: &mut Editor) -> Result<(), String> {
    editor.run.replay.live();
    if editor.run.grabbed.is_some() {
        editor.run.grab(None)?;
        editor.run.grabbed = None;
    }
    Ok(())
}

/// Physical input cleanup is independent of the active authoring workspace.
pub fn input_lifecycle(ctx: &egui::Context, editor: &mut Editor) {
    if editor.run.state.resetting {
        return;
    }
    let (focused, held) = ctx.input(|i| {
        (
            i.focused,
            i.pointer.primary_down() && !i.pointer.primary_released(),
        )
    });
    // Releases can land on an overlay or outside the viewport and bypass its response.
    if !focused || !held {
        if !focused && editor.run.grabbed.is_some() {
            editor.run.grab_tool = false;
        }
        release_grab(editor);
    }
}

fn release_grab(editor: &mut Editor) {
    if !editor.run.state.resetting && editor.run.grabbed.is_some() {
        match editor.run.grab(None) {
            Ok(()) => editor.run.grabbed = None,
            Err(error) => editor.fail(error),
        }
    }
}
const FINISH_EDIT: &str = "Finish or cancel the current edit.";

fn start_ready(editor: &Editor) -> bool {
    !editor.run.preparing && !editor.run.state.resetting && !editor.edit_in_progress()
}

pub(crate) fn start_manual(editor: &mut Editor) -> Result<(), String> {
    if !crate::try_system::devices_only(editor) {
        return Err("Start from Devices to control the assembly manually.".into());
    }
    crate::workbench::activity::show_test(editor);
    crate::workbench::restore_work_area(editor);
    editor.preferences.structure_collapsed = false;
    restart(editor)
}
fn restart(editor: &mut Editor) -> Result<(), String> {
    start(editor, crate::powered::HostMode::LinuxVm)
}

fn start(editor: &mut Editor, host_mode: crate::powered::HostMode) -> Result<(), String> {
    let entry = play_entry(editor)?;
    launch_play(editor, entry, host_mode)
}

pub(crate) fn start_scenario_play(editor: &mut Editor) -> Result<(), String> {
    readiness::inspect_command(editor)
        .ok_or("The Scenario has no resolved setup.")?
        .require_playable()?;
    start(editor, crate::powered::HostMode::LinuxVm)
}

fn retainable_poses(
    editor: &Editor,
) -> impl Iterator<Item = (&crate::resolution::Occurrence, crate::source::Pose)> {
    editor
        .displayed_capture()
        .into_iter()
        .flat_map(|(capture, observation)| {
            capture
                .root
                .occurrences
                .iter()
                .filter_map(move |occurrence| {
                    if occurrence.path.instances.len() != 1
                        || !matches!(occurrence.placement, crate::source::Placement::Free)
                    {
                        return None;
                    }
                    let primary = capture.graph.primary(&occurrence.path.instances).ok()?;
                    let pose = observation.poses.get(&primary.body)?;
                    let initial_body = capture.graph.bodies.get(&primary.body)?.pose;
                    let local = crate::mechanics::relative(initial_body, occurrence.pose);
                    Some((occurrence, crate::mechanics::compose(*pose, local)))
                })
        })
}

pub(crate) fn keep_scenario_poses(editor: &mut Editor) -> Result<(), String> {
    use crate::source::{Definition, Edit, PlacementOverride};

    let (capture, _) = editor
        .displayed_capture()
        .ok_or("Play the Scenario before keeping its positions.")?;
    if source_changed(editor) {
        return Err("Restart with the current setup before keeping positions.".into());
    }
    let Definition::Scenario(scenario) = capture.root.root().definition() else {
        return Err("Open a Scenario first.".into());
    };
    let mut edits = Vec::new();
    for (occurrence, pose) in retainable_poses(editor) {
        let id = &occurrence.path.instances[0];
        if scenario
            .participants
            .iter()
            .any(|participant| &participant.id == id)
        {
            edits.push(Edit::SetPose {
                id: phoxal::model::identity::ObjectId::new(id.as_str()).unwrap(),
                pose,
            });
        } else {
            let previous = scenario
                .overrides
                .iter()
                .find(|value| &value.occurrence == id);
            edits.push(Edit::SetPlacementOverride(PlacementOverride {
                occurrence: id.clone(),
                pose: Some(pose),
                placement: previous.and_then(|value| value.placement.clone()),
                parameters: previous
                    .map_or_else(Default::default, |value| value.parameters.clone()),
            }));
        }
    }
    if edits.is_empty() {
        return Err("The run has no free participant poses to keep.".into());
    }
    release_viewport(editor)?;
    editor.run.stop()?;
    editor.apply(&edits)?;
    crate::workbench::activity::show_design(editor);
    Ok(())
}

fn play_entry(editor: &Editor) -> Result<std::path::PathBuf, String> {
    if editor.edit_in_progress() {
        return Err(FINISH_EDIT.into());
    }
    if editor.run.preparing || editor.run.state.resetting {
        return Err("A run is already preparing.".into());
    }
    let session = editor.session.as_ref().ok_or("no Scene")?;
    if session.root().kind().is_assembly() {
        return Err("Open a Scene or Scenario to execute".into());
    }
    Ok(session.entry.clone())
}

fn launch_play(
    editor: &mut Editor,
    entry: std::path::PathBuf,
    host_mode: crate::powered::HostMode,
) -> Result<(), String> {
    if editor.recovery.is_some() {
        return Err("Resolve the recovery prompt before starting the simulation.".into());
    }
    crate::try_system::refresh_draft(editor)?;
    let session = editor
        .session
        .as_ref()
        .filter(|session| session.entry == entry)
        .ok_or("The Scene is no longer open.")?
        .clone();
    crate::scene_ui::cancel(editor);
    crate::workbench::spatial::cancel(editor);
    editor.clear_preview_return();
    editor
        .run
        .prepare_session(session, host_mode, crate::try_system::devices_only(editor));
    Ok(())
}

#[cfg(unix)]
pub(crate) fn start_from_cli(editor: &mut Editor, live: impl Fn() -> bool) -> Result<(), String> {
    if !start_ready(editor) {
        return Err("Finish the current setup or edit in Studio before starting.".into());
    }
    let from_design = editor
        .document()
        .is_some_and(|document| document.kind().is_assembly());
    if from_design {
        if editor.dirty() || editor.recovery.is_some() || editor.pending.is_some() {
            return Err("Save the design and resolve any open review in Studio before starting a simulation preview.".into());
        }
        if !live() {
            return Err("The Run client left before the action was accepted.".into());
        }
        editor.execute(crate::app::Intent::OpenSimulationPreview)?;
    }
    let result = (|| {
        readiness::inspect_command(editor)
            .ok_or("The Scene has no resolved world. Review its setup in Studio.")?
            .require_playable()?;
        if !live() {
            return Err("The Run client left before the action was accepted.".into());
        }
        let entry = play_entry(editor)?;
        launch_play(editor, entry, crate::powered::HostMode::LinuxVm)
    })();
    if let Err(error) = &result
        && from_design
        && let Err(restore) = editor.execute(crate::app::Intent::ClosePreview)
    {
        return Err(format!(
            "{error}\nCould not return to the design. {restore}"
        ));
    }
    result
}

/// Compare the retained simulation with the authored sources visible in this workspace.
pub(crate) fn source_changed(editor: &Editor) -> bool {
    let Some(capture) = &editor.run.state.prepared else {
        return false;
    };
    if editor.run.code_out_of_date || crate::try_system::draft_changed(editor) {
        return true;
    }
    !changed_dependencies(editor, capture).is_empty()
}

pub(crate) fn changed_dependencies(
    editor: &Editor,
    capture: &crate::run::Prepared,
) -> Vec<std::path::PathBuf> {
    let Some(root) = &editor.resolved else {
        return Vec::new();
    };
    let same_root = capture.root.entry == root.entry;
    let files = editor.session.as_ref().map(|session| session.files());
    let mut changes = capture
        .root
        .definitions
        .iter()
        .filter_map(|(path, previous)| {
            let file = files.and_then(|files| files.get(path));
            let has_conflict = file.is_some_and(|file| file.conflict.is_some());
            let digest = previous.document.digest();
            // A different Design root can leave captured documents in the session
            // without including them in its resolved closure.
            let changed = match root.definitions.get(path) {
                Some(current) => current.document.digest() != digest,
                None => same_root || file.is_some_and(|file| file.document.digest() != digest),
            };
            (has_conflict || changed).then(|| path.clone())
        })
        .collect::<Vec<_>>();
    changes.extend(
        capture
            .root
            .project_manifests
            .iter()
            .filter(|(path, revision)| match root.project_manifests.get(*path) {
                Some(current) => current != *revision,
                None => {
                    same_root
                        || !path.symlink_metadata().is_ok_and(|file| file.is_file())
                        || phoxal_tooling::project::revision(path).as_ref() != Ok(*revision)
                }
            })
            .map(|(path, _)| path.clone()),
    );
    // An inactive asset can be compared when its prepared geometry is available again.
    changes.extend(capture.assets.iter().filter_map(|(key, previous)| {
        let path = key.input_path()?;
        let changed = editor
            .assets
            .ready
            .get(key)
            .map_or(same_root && !editor.assets.is_loading(), |current| {
                current.input_digest() != previous.input_digest()
            });
        changed.then(|| path.to_path_buf())
    }));
    changes
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selection {
    Environment,
    Occurrence(Vec<phoxal::model::identity::InstanceId>),
    Solid(crate::assembly::Address),
    Joint(crate::assembly::Address),
    Encoder(crate::assembly::Address),
    Actuation(crate::assembly::Address),
    Brake(crate::assembly::Address),
    Driver(crate::resources::Scope),
    Host(crate::resources::Origin),
    Battery(crate::resources::Origin),
    ContactSensor(crate::assembly::Address),
    PerceptionSensor(crate::assembly::Address),
    Imu(crate::assembly::Address),
    Light(crate::assembly::Address),
    Vacuum(crate::assembly::Address),
    ChargePort(crate::assembly::Address),
}
impl Selection {
    pub(crate) fn scope(&self) -> &[phoxal::model::identity::InstanceId] {
        match self {
            Self::Environment => &[],
            Self::Occurrence(scope) | Self::Driver(scope) => scope,
            Self::Solid(id)
            | Self::Joint(id)
            | Self::Encoder(id)
            | Self::Actuation(id)
            | Self::Brake(id)
            | Self::ContactSensor(id)
            | Self::PerceptionSensor(id)
            | Self::Imu(id)
            | Self::Light(id)
            | Self::Vacuum(id)
            | Self::ChargePort(id) => &id.scope,
            Self::Host(origin) | Self::Battery(origin) => &origin.scope,
        }
    }
    fn includes_driver(
        &self,
        prepared: &crate::run::Prepared,
        scope: &[phoxal::model::identity::InstanceId],
    ) -> bool {
        let plan = &prepared.powered.plan;
        match self {
            Self::Environment => false,
            Self::Driver(driver) => driver == scope,
            Self::Host(origin) => plan.execution.get(scope) == Some(origin),
            Self::Battery(origin) => {
                use crate::resources::Consumer;
                plan.system_power.get(scope) == Some(origin)
                    || plan
                        .execution
                        .get(scope)
                        .and_then(|host| plan.power.get(&Consumer::Computing(host.clone())))
                        == Some(origin)
            }
            Self::Joint(id) if id.scope.is_empty() => prepared
                .graph
                .constraints
                .iter()
                .find(|constraint| &constraint.address == id)
                .is_some_and(|constraint| {
                    [&constraint.a.scope, &constraint.b.scope]
                        .into_iter()
                        .any(|target| !target.is_empty() && scope.starts_with(target))
                }),
            _ => scope.starts_with(self.scope()),
        }
    }
    pub(crate) fn joint(&self) -> Option<&crate::assembly::Address> {
        match self {
            Self::Joint(id) | Self::Encoder(id) | Self::Actuation(id) | Self::Brake(id) => Some(id),
            _ => None,
        }
    }

    /// Authored body-local model frame resolved only against the captured graph.
    pub(crate) fn mounted_frame(
        &self,
        graph: &crate::assembly::Graph,
    ) -> Option<(crate::assembly::Address, crate::source::Pose)> {
        let (id, body, pose) = match self {
            Self::PerceptionSensor(id) => {
                let model = graph
                    .assembly(&id.scope)?
                    .perception_sensors
                    .iter()
                    .find(|m| m.id == id.object)?;
                (id, &model.body, model.pose)
            }
            Self::Imu(id) => {
                let model = graph
                    .assembly(&id.scope)?
                    .imus
                    .iter()
                    .find(|m| m.id == id.object)?;
                (id, &model.body, model.pose)
            }
            Self::Light(id) => {
                let model = graph
                    .assembly(&id.scope)?
                    .lights
                    .iter()
                    .find(|m| m.id == id.object)?;
                (id, &model.body, model.pose)
            }
            Self::Vacuum(id) => {
                let model = graph
                    .assembly(&id.scope)?
                    .vacuums
                    .iter()
                    .find(|m| m.id == id.object)?;
                (id, &model.body, model.pose)
            }
            Self::ChargePort(id) => {
                let model = graph
                    .assembly(&id.scope)?
                    .charge_ports
                    .iter()
                    .find(|m| m.id == id.object)?;
                (id, &model.body, model.pose)
            }
            _ => return None,
        };
        Some((
            crate::assembly::Address {
                scope: id.scope.clone(),
                object: body.clone(),
            },
            pose,
        ))
    }
}
pub(crate) fn scene_visible(editor: &Editor) -> bool {
    let preview_running_elsewhere = editor.has_preview_return()
        && (editor.run.state.mode != Mode::Stopped || editor.run.preparing);
    crate::workbench::activity::test_active(editor)
        && !preview_running_elsewhere
        && simulation_owner(editor).is_none_or(|owner| editor.active.as_deref() == Some(owner))
        && editor.document().is_some_and(|d| d.kind().is_world())
}

pub(crate) fn simulation_owner(editor: &Editor) -> Option<&std::path::Path> {
    if editor.run.preparing {
        return editor.run.preparation_source.as_deref();
    }
    if editor.run.state.mode == Mode::Stopped {
        return None;
    }
    Some(editor.run.state.prepared.as_ref()?.root.entry.as_path())
}

pub(crate) fn other_simulation(editor: &Editor) -> Option<&crate::source::SourceDocument> {
    let owner = simulation_owner(editor)?;
    if editor.active.as_deref() == Some(owner) || editor.has_preview_return() {
        return None;
    }
    if let Some(capture) = editor.run.state.prepared.as_ref()
        && capture.root.entry == owner
    {
        return Some(capture.root.root());
    }
    Some(&editor.session.as_ref()?.files().get(owner)?.document)
}
pub(crate) fn inspector(editor: &Editor) -> &Inspection {
    if crate::scenario_ui::visual_active(editor) {
        &editor.scenarios.inspector
    } else {
        &editor.run.inspector
    }
}

pub(crate) fn inspector_mut(editor: &mut Editor) -> &mut Inspection {
    if crate::scenario_ui::visual_active(editor) {
        &mut editor.scenarios.inspector
    } else {
        &mut editor.run.inspector
    }
}

fn selected_root(editor: &Editor) -> Option<Vec<phoxal::model::identity::InstanceId>> {
    let id = editor.selected()?;
    let prepared = editor.run.state.prepared.as_ref()?;
    prepared
        .root
        .occurrences
        .iter()
        .find(|o| o.path.instances.len() == 1 && o.path.instances[0].as_str() == id.as_str())
        .map(|o| o.path.instances.clone())
}
pub fn select_root(editor: &mut Editor) {
    if scene_visible(editor)
        && let Some(path) = selected_root(editor)
    {
        editor.run.inspector.selection = Some(Selection::Occurrence(path));
    }
}
pub fn select_body(editor: &mut Editor, body: crate::assembly::Address, detail: bool) {
    let selection = if detail {
        None
    } else {
        editor
            .run
            .state
            .prepared
            .as_ref()
            .and_then(|p| control_target(&p.graph, &body))
    };
    inspect_marker(editor, selection.unwrap_or(Selection::Solid(body)));
}

// Never target another occurrence through a shared mounting or attachment.
fn control_target(
    graph: &crate::assembly::Graph,
    body: &crate::assembly::Address,
) -> Option<Selection> {
    let mut choices = body_controls(graph, body);
    (choices.len() == 1).then(|| choices.remove(0))
}

fn body_controls(
    graph: &crate::assembly::Graph,
    body: &crate::assembly::Address,
) -> Vec<Selection> {
    let motions = graph.constraints.iter().filter(|c| {
        c.address.scope == body.scope && c.joint.as_ref().is_some_and(|j| j.actuation.is_some())
    });
    let mut controls: Vec<_> = motions
        .clone()
        .filter(|c| c.b == *body)
        .map(|c| Selection::Actuation(c.address.clone()))
        .collect();
    if let Some(assembly) = graph.assembly(&body.scope) {
        controls.extend(
            assembly
                .lights
                .iter()
                .filter(|m| m.body == body.object)
                .map(|light| {
                    Selection::Light(crate::assembly::Address {
                        scope: body.scope.clone(),
                        object: light.id.clone(),
                    })
                }),
        );
    }
    if controls.is_empty() {
        controls.extend(
            motions
                .filter(|c| c.a == *body)
                .map(|c| Selection::Actuation(c.address.clone())),
        );
    }
    controls
}

pub fn highlighted(editor: &Editor, address: &crate::assembly::Address) -> bool {
    inspector(editor)
        .selection
        .as_ref()
        .zip(editor.displayed_run().prepared.as_ref())
        .is_some_and(|(selection, p)| physical_selection(&p.graph, selection, address))
}

pub fn physical_selection(
    graph: &crate::assembly::Graph,
    selection: &Selection,
    address: &crate::assembly::Address,
) -> bool {
    match selection {
        Selection::Environment => false,
        Selection::Occurrence(scope) | Selection::Driver(scope) => address.scope.starts_with(scope),
        Selection::Host(origin) => {
            address.scope == origin.scope
                && graph.computing_body(&origin.scope, &origin.capability) == Some(&address.object)
        }
        Selection::Battery(origin) => {
            address.scope == origin.scope
                && graph.battery_body(&origin.scope, &origin.capability) == Some(&address.object)
        }
        Selection::Solid(id) => address == id,
        Selection::ContactSensor(id) => {
            id.scope == address.scope
                && graph.assembly(&id.scope).is_some_and(|c| {
                    c.contact_sensors
                        .iter()
                        .any(|m| m.id == id.object && m.body == address.object)
                })
        }
        Selection::Imu(_)
        | Selection::Light(_)
        | Selection::Vacuum(_)
        | Selection::ChargePort(_)
        | Selection::PerceptionSensor(_) => selection
            .mounted_frame(graph)
            .is_some_and(|(body, _)| &body == address),
        Selection::Joint(id)
        | Selection::Encoder(id)
        | Selection::Actuation(id)
        | Selection::Brake(id) => graph
            .constraints
            .iter()
            .find(|c| &c.address == id)
            .is_some_and(|c| &c.a == address || &c.b == address),
    }
}
fn object_name(prepared: &crate::run::Prepared, id: &crate::assembly::Address) -> String {
    prepared.object_name(id)
}

pub fn show(ctx: &egui::Context, editor: &mut Editor) {
    crate::ui::measurements(ctx, editor);
    build_result::show(ctx, editor);
    if editor.run.grab_tool
        || !scene_visible(editor)
        || dock_visible(ctx, editor)
        || editor.run.state.mode == Mode::Stopped
    {
        return;
    }
    let Some(scope) = selected_root(editor) else {
        return;
    };
    let Some(prepared) = editor.run.state.prepared.clone() else {
        return;
    };
    let Some(obs) = editor.displayed_run().observation.clone() else {
        return;
    };
    let Some(occurrence) = prepared
        .root
        .occurrences
        .iter()
        .find(|o| o.path.instances == scope)
    else {
        return;
    };
    let title = prepared.root.occurrence_name(occurrence);
    let title_in_header =
        crate::try_system::active(editor) && crate::workbench::work_name_matches(editor, title);
    let bounds = editor.canvas.shrink(8.);
    if !bounds.is_positive() {
        return;
    }
    let compact = bounds.height() < 440.;
    let width = if compact {
        (bounds.width() * 0.42).clamp(160., 324.)
    } else {
        (bounds.width() - 32.).clamp(160., 324.)
    };
    let drivers = prepared
        .powered
        .plan
        .drivers
        .iter()
        .filter(|d| d.scope.starts_with(&scope))
        .count();
    let supplies = prepared
        .powered
        .plan
        .power
        .iter()
        .filter(|(consumer, _)| match consumer {
            crate::resources::Consumer::Physical(path)
            | crate::resources::Consumer::Driver(path) => path.starts_with(&scope),
            crate::resources::Consumer::Computing(origin)
            | crate::resources::Consumer::ChargingStorage(origin) => {
                origin.scope.starts_with(&scope)
            }
        })
        .map(|(_, origin)| origin)
        .chain(
            prepared
                .powered
                .plan
                .charging_storage
                .iter()
                .filter(|(port, _)| port.scope.starts_with(&scope))
                .map(|(_, battery)| battery),
        )
        .collect::<Vec<_>>();
    let available = supplies
        .iter()
        .all(|origin| obs.powered.batteries.get(*origin).is_some_and(|j| *j > 0.));
    let external_power = prepared.powered.plan.external_power.contains(&scope);
    let power = if !available {
        "Power unavailable"
    } else if external_power {
        "External simulation power"
    } else if supplies.is_empty() {
        "Power not required"
    } else {
        "Power available"
    };
    let unavailable = drivers > 0
        && (obs
            .powered
            .power_retired_drivers
            .iter()
            .any(|path| path.starts_with(&scope))
            || prepared
                .powered
                .plan
                .execution
                .iter()
                .any(|(driver, host)| {
                    driver.starts_with(&scope) && obs.powered.host_faults.contains_key(host)
                })
            || !available
            || editor.run.state.mode == Mode::Faulted);
    let execution = if drivers == 0 {
        "passive"
    } else if unavailable {
        "execution unavailable"
    } else {
        "execution ready"
    };
    let passive = drivers == 0 && supplies.is_empty() && !external_power;
    let status = if prepared.devices_only {
        "Manual simulation".to_owned()
    } else if passive {
        "Passive simulation".to_owned()
    } else {
        format!("{power} · {execution}")
    };
    let width = if title_in_header && passive {
        160.
    } else {
        width
    };
    let window = widgets::dialog::popover(ctx, format!("{title} · Quick View"))
        .id(egui::Id::new("run-quick-view"))
        .title_bar(false)
        .pivot(egui::Align2::LEFT_BOTTOM)
        .fixed_pos(bounds.left_bottom())
        .constrain_to(bounds)
        .min_width(width)
        .max_width(width)
        .frame(widgets::surface::Surface::Floating.frame())
        .resizable(false)
        .max_height((bounds.height() - 164.).max(120.))
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            if !title_in_header {
                ui.add(egui::Label::new(egui::RichText::new(title).heading()).truncate())
                    .on_hover_text(title);
            }
            ui.label(
                egui::RichText::new(&status)
                    .small()
                    .color(if !available || unavailable {
                        theme::WARNING.color()
                    } else {
                        theme::SECONDARY.color()
                    }),
            )
            .on_hover_text("Captured power and execution availability. Open Inspect for physical state, energy, Host diagnostics and scoped Driver logs.");
            inspection::open_occurrence_in_design(ui, editor, &prepared, occurrence, None);
        });
    if let Some(window) = window {
        crate::ui::annotations::protect(ctx, window.response.rect);
    }
}
fn connections(
    ui: &mut egui::Ui,
    prepared: &crate::run::Prepared,
    scope: &[phoxal::model::identity::InstanceId],
    selected: &mut Option<Selection>,
    reveal: bool,
) {
    let attachments: Vec<_> = prepared
        .graph
        .constraints
        .iter()
        .filter(|constraint| constraint.address.scope == scope && constraint.joint.is_none())
        .collect();
    if attachments.is_empty() {
        return;
    }
    let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
        ui.ctx(),
        ui.make_persistent_id(("runtime-connections", scope)),
        false,
    );
    if reveal
        && let Some(Selection::Joint(address)) = selected.as_ref()
        && attachments
            .iter()
            .any(|constraint| constraint.address == *address)
    {
        state.set_open(true);
    }
    let header = widgets::tree::section_heading(
        ui,
        "Connections",
        Some(attachments.len()),
        Some(state.is_open()),
        ui.available_width(),
    );
    if header.clicked() {
        state.toggle(ui);
    }
    let body = state.show_body_indented(&header, ui, |ui| {
        for constraint in attachments {
            let target = Selection::Joint(constraint.address.clone());
            let is_selected = selected.as_ref() == Some(&target);
            let label = object_name(prepared, &constraint.address);
            let row = ui
                .push_id(&constraint.address, |ui| {
                    widgets::tree::TreeRow {
                        label: &label,
                        icon: Icon::Connect,
                        icon_color: theme::SECONDARY.color(),
                        selected: is_selected,
                        muted: false,
                    }
                    .show(ui)
                    .on_hover_text(label)
                })
                .inner;
            if reveal && is_selected {
                row.scroll_to_me(None);
            }
            if row.clicked() {
                *selected = Some(target);
            }
        }
    });
    widgets::tree::remember_branch(
        ui,
        "Connections",
        Icon::Connect,
        &header,
        body.map(|body| body.response.rect),
    );
}

fn resource_row(
    ui: &mut egui::Ui,
    prepared: &crate::run::Prepared,
    origin: &crate::resources::Origin,
    host: bool,
    selected: &mut Option<Selection>,
) {
    let label = resource_name(prepared, origin);
    let (icon, detail, target) = if host {
        (
            Icon::Host,
            if prepared.powered.hosts.contains_key(origin) {
                "Virtual Host"
            } else {
                "No Driver"
            },
            Selection::Host(origin.clone()),
        )
    } else {
        (
            Icon::Battery,
            if label.eq_ignore_ascii_case("Battery") {
                ""
            } else {
                "Battery"
            },
            Selection::Battery(origin.clone()),
        )
    };
    if (widgets::tree::TreeRow {
        label: &label,
        icon,
        icon_color: theme::SECONDARY.color(),
        selected: selected.as_ref() == Some(&target),
        muted: false,
    })
    .show_with_detail(ui, detail, None)
    .on_hover_text(origin.to_string())
    .clicked()
    {
        *selected = Some(target);
    }
}

fn resource_name(prepared: &crate::run::Prepared, origin: &crate::resources::Origin) -> String {
    crate::ui::object_summary::captured_label(prepared, &origin.scope, &origin.capability)
}

fn hierarchy(
    ui: &mut egui::Ui,
    prepared: &crate::run::Prepared,
    scope: &[phoxal::model::identity::InstanceId],
    selected: &mut Option<Selection>,
    reveal: bool,
    detail: Option<&str>,
) -> Option<egui::Response> {
    let occurrence = prepared
        .root
        .occurrences
        .iter()
        .find(|o| o.path.instances == scope)?;
    let doc = &prepared.root.definitions[&occurrence.source].document;
    let scenario_subject = matches!(scope, [id] if Some(id) == prepared.root.scenario_subject());
    let title = prepared.root.occurrence_name(occurrence);
    let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
        ui.ctx(),
        ui.make_persistent_id(("runtime", scope)),
        scope.len() == 1
            && prepared
                .root
                .world
                .as_ref()
                .and_then(|world| world.primary.as_ref())
                .is_none_or(|primary| scope.first() == Some(primary)),
    );
    if reveal
        && selected.as_ref().is_some_and(|target| {
            target.scope().starts_with(scope)
                && (target.scope() != scope || !matches!(target, Selection::Occurrence(_)))
        })
    {
        state.set_open(true);
    }
    let header = widgets::tree::branch_header(
        ui,
        &mut state,
        &format!("Toggle {title} inspection"),
        |ui, open| {
            let row = widgets::tree::TreeRow {
                label: title,
                icon: Icon::System,
                icon_color: if !open
                    && selected
                        .as_ref()
                        .is_some_and(|target| target.scope().starts_with(scope))
                {
                    theme::ACCENT.color()
                } else {
                    theme::SECONDARY.color()
                },
                selected: selected.as_ref() == Some(&Selection::Occurrence(scope.to_vec())),
                muted: false,
            };
            if scenario_subject {
                row.editable(ui, "", detail.unwrap_or_default(), false)
                    .response
                    .on_hover_text(format!("Occurrence ID · {}", scope[0]))
            } else {
                row.show_with_detail(ui, detail.unwrap_or_default(), None)
                    .on_hover_text(format!("{title} · {}", prepared.graph.scope_name(scope)))
            }
        },
    );
    if header.inner.clicked() {
        *selected = Some(Selection::Occurrence(scope.to_vec()));
        state.set_open(true);
    }
    let body = state.show_body_indented(&header.response, ui, |ui| {
        for body in prepared.graph.bodies.keys().filter(|a| a.scope == scope) {
            let label = doc.object_name(&body.object);
            let solid_row = |ui: &mut egui::Ui, selected: &Option<Selection>| {
                let response = widgets::tree::TreeRow {
                    label: &label,
                    icon: Icon::Solid,
                    icon_color: theme::SECONDARY.color(),
                    selected: selected.as_ref() == Some(&Selection::Solid(body.clone())),
                    muted: false,
                }
                .show_with_detail(ui, "Solid", None)
                .on_hover_text(body.to_string());
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::SelectableLabel,
                        ui.is_enabled(),
                        selected.as_ref() == Some(&Selection::Solid(body.clone())),
                        format!("{label} · {body}"),
                    )
                });
                if reveal && selected.as_ref() == Some(&Selection::Solid(body.clone())) {
                    response.scroll_to_me(None);
                }
                response
            };
            let computing = prepared
                .powered
                .plan
                .computing
                .iter()
                .filter(|(origin, model)| {
                    origin.scope == scope && model.body.as_ref() == Some(&body.object)
                })
                .collect::<Vec<_>>();
            let batteries = prepared
                .powered
                .plan
                .batteries
                .iter()
                .filter(|(origin, model)| {
                    origin.scope == scope && model.body.as_ref() == Some(&body.object)
                })
                .collect::<Vec<_>>();
            let component = prepared.graph.assembly(scope);
            let mounted = component.is_some_and(|c| {
                c.contact_sensors.iter().any(|m| m.body == body.object)
                    || c.perception_sensors.iter().any(|m| m.body == body.object)
                    || c.imus.iter().any(|m| m.body == body.object)
                    || c.lights.iter().any(|m| m.body == body.object)
                    || c.vacuums.iter().any(|m| m.body == body.object)
                    || c.charge_ports.iter().any(|m| m.body == body.object)
            });
            if computing.is_empty() && batteries.is_empty() && !mounted {
                if solid_row(ui, selected).clicked() {
                    *selected = Some(Selection::Solid(body.clone()));
                }
            } else {
                let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
                    ui.ctx(),
                    ui.make_persistent_id(("runtime-solid", body.to_string())),
                    false,
                );
                if reveal
                    && selected.as_ref().is_some_and(|target| {
                        matches!(
                            target,
                            Selection::Host(_)
                                | Selection::Battery(_)
                                | Selection::ContactSensor(_)
                                | Selection::PerceptionSensor(_)
                                | Selection::Imu(_)
                                | Selection::Light(_)
                                | Selection::Vacuum(_)
                                | Selection::ChargePort(_)
                        ) && physical_selection(&prepared.graph, target, body)
                    })
                {
                    state.set_open(true);
                }
                let header = state.show_header(ui, |ui| solid_row(ui, selected));
                let (toggle, row, _) = header.body(|ui| {
                    for (origin, _) in &batteries {
                        resource_row(ui, prepared, origin, false, selected);
                    }
                    for (origin, _) in &computing {
                        resource_row(ui, prepared, origin, true, selected);
                    }
                    if let Some(component) = component {
                        let name = |id| crate::ui::object_summary::label(doc, id);
                        for model in component
                            .contact_sensors
                            .iter()
                            .filter(|m| m.body == body.object)
                        {
                            physical_capabilities::row(
                                ui,
                                name(&model.id),
                                if model.force.is_some() {
                                    "Contact force sensor"
                                } else {
                                    "Contact sensor"
                                },
                                Icon::ContactSensor,
                                Selection::ContactSensor(crate::assembly::Address {
                                    scope: scope.to_vec(),
                                    object: model.id.clone(),
                                }),
                                selected,
                            );
                        }
                        for model in component
                            .perception_sensors
                            .iter()
                            .filter(|m| m.body == body.object)
                        {
                            physical_capabilities::row(
                                ui,
                                name(&model.id),
                                model.label(),
                                Icon::ContactSensor,
                                Selection::PerceptionSensor(crate::assembly::Address {
                                    scope: scope.to_vec(),
                                    object: model.id.clone(),
                                }),
                                selected,
                            );
                        }
                        for model in component.imus.iter().filter(|m| m.body == body.object) {
                            physical_capabilities::row(
                                ui,
                                name(&model.id),
                                "IMU",
                                Icon::Imu,
                                Selection::Imu(crate::assembly::Address {
                                    scope: scope.to_vec(),
                                    object: model.id.clone(),
                                }),
                                selected,
                            );
                        }
                        for model in component.lights.iter().filter(|m| m.body == body.object) {
                            physical_capabilities::row(
                                ui,
                                name(&model.id),
                                "Light",
                                Icon::Light,
                                Selection::Light(crate::assembly::Address {
                                    scope: scope.to_vec(),
                                    object: model.id.clone(),
                                }),
                                selected,
                            );
                        }
                        for model in component.vacuums.iter().filter(|m| m.body == body.object) {
                            physical_capabilities::row(
                                ui,
                                name(&model.id),
                                "Vacuum",
                                Icon::Actuation,
                                Selection::Vacuum(crate::assembly::Address {
                                    scope: scope.to_vec(),
                                    object: model.id.clone(),
                                }),
                                selected,
                            );
                        }
                        for model in component
                            .charge_ports
                            .iter()
                            .filter(|m| m.body == body.object)
                        {
                            physical_capabilities::row(
                                ui,
                                name(&model.id),
                                "Charging port",
                                Icon::ChargePort,
                                Selection::ChargePort(crate::assembly::Address {
                                    scope: scope.to_vec(),
                                    object: model.id.clone(),
                                }),
                                selected,
                            );
                        }
                    }
                });
                toggle.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        ui.is_enabled(),
                        format!("Toggle {label} capabilities"),
                    )
                });
                if row.inner.clicked() {
                    *selected = Some(Selection::Solid(body.clone()));
                }
            }
        }
        for constraint in prepared
            .graph
            .constraints
            .iter()
            .filter(|c| c.address.scope == scope)
        {
            let Some(joint) = &constraint.joint else {
                continue;
            };
            let label = doc.object_name(&constraint.address.object);
            let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
                ui.ctx(),
                ui.make_persistent_id(("runtime-joint", constraint.address.to_string())),
                false,
            );
            if reveal
                && selected.as_ref().is_some_and(|target| match target {
                    Selection::Encoder(id) | Selection::Actuation(id) | Selection::Brake(id) => {
                        id == &constraint.address
                    }
                    _ => false,
                })
            {
                state.set_open(true);
            }
            let header = state.show_header(ui, |ui| {
                widgets::tree::TreeRow {
                    label: &label,
                    icon: Icon::joint(joint.kind),
                    icon_color: theme::SECONDARY.color(),
                    selected: selected.as_ref()
                        == Some(&Selection::Joint(constraint.address.clone())),
                    muted: false,
                }
                .show(ui)
                .on_hover_text(format!("{label} · {:?} joint", joint.kind))
            });
            let (toggle, row, _) = header.body(|ui| {
                if joint.actuation.is_some()
                    && (widgets::tree::TreeRow {
                        label: "Actuation",
                        icon: Icon::Actuation,
                        icon_color: theme::SECONDARY.color(),
                        selected: selected.as_ref()
                            == Some(&Selection::Actuation(constraint.address.clone())),
                        muted: false,
                    })
                    .show(ui)
                    .clicked()
                {
                    *selected = Some(Selection::Actuation(constraint.address.clone()));
                }
                if joint.encoder.is_some()
                    && (widgets::tree::TreeRow {
                        label: "Encoder",
                        icon: Icon::Encoder,
                        icon_color: theme::SECONDARY.color(),
                        selected: selected.as_ref()
                            == Some(&Selection::Encoder(constraint.address.clone())),
                        muted: false,
                    })
                    .show(ui)
                    .clicked()
                {
                    *selected = Some(Selection::Encoder(constraint.address.clone()));
                }
                if joint.brake.is_some()
                    && (widgets::tree::TreeRow {
                        label: "Brake",
                        icon: Icon::Brake,
                        icon_color: theme::SECONDARY.color(),
                        selected: selected.as_ref()
                            == Some(&Selection::Brake(constraint.address.clone())),
                        muted: false,
                    })
                    .show(ui)
                    .clicked()
                {
                    *selected = Some(Selection::Brake(constraint.address.clone()));
                }
                if joint.encoder.is_none() && joint.actuation.is_none() && joint.brake.is_none() {
                    ui.weak("No optional Joint features");
                }
            });
            toggle.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    ui.is_enabled(),
                    format!("Toggle {label} Joint"),
                )
            });
            if row.inner.clicked() {
                *selected = Some(Selection::Joint(constraint.address.clone()));
            }
        }
        for (origin, model) in &prepared.powered.plan.batteries {
            if origin.scope == scope && model.body.is_none() {
                resource_row(ui, prepared, origin, false, selected);
            }
        }
        for (origin, model) in &prepared.powered.plan.computing {
            if origin.scope == scope && model.body.is_none() {
                resource_row(ui, prepared, origin, true, selected);
            }
        }
        if prepared
            .powered
            .plan
            .drivers
            .iter()
            .any(|driver| driver.scope == scope)
            && (widgets::tree::TreeRow {
                label: "Driver",
                icon: Icon::Driver,
                icon_color: theme::SECONDARY.color(),
                selected: selected.as_ref() == Some(&Selection::Driver(scope.to_vec())),
                muted: false,
            })
            .show_with_detail(ui, "Root-owned", None)
            .clicked()
        {
            *selected = Some(Selection::Driver(scope.to_vec()));
        }
        for child in doc.definition().children() {
            hierarchy(
                ui,
                prepared,
                &crate::assembly::child_scope(scope, &child.id),
                selected,
                reveal,
                None,
            );
        }
        connections(ui, prepared, scope, selected, reveal);
    });
    widgets::tree::remember_branch(
        ui,
        title,
        Icon::System,
        &header.inner,
        body.map(|b| b.response.rect),
    );
    Some(header.inner)
}
fn encoder_details(
    ui: &mut egui::Ui,
    prepared: &crate::run::Prepared,
    obs: &crate::run::Observation,
    id: &crate::assembly::Address,
) {
    use widgets::inspector::{caption, numeric_readout, readout};
    ui.strong("Encoder measurement");
    caption(
        ui,
        format!(
            "{} · Joint {}",
            prepared.graph.scope_name(&id.scope),
            object_name(prepared, id)
        ),
    );
    let Some(joint) = prepared
        .graph
        .constraints
        .iter()
        .find(|constraint| &constraint.address == id)
        .and_then(|constraint| constraint.joint.as_ref())
        .filter(|joint| joint.encoder.is_some())
    else {
        ui.colored_label(
            theme::WARNING.color(),
            "Encoder unavailable in this capture",
        );
        return;
    };
    let unit = if joint.kind == crate::source::JointKind::Linear {
        "m"
    } else {
        "rad"
    };
    if let Some(sample) = obs.powered.encoders.get(id) {
        if let Some(value) = sample.value {
            numeric_readout(ui, "Measured position", value.position, unit);
            let speed_unit = if unit == "rad" { "rad/s" } else { "m/s" };
            numeric_readout(ui, "Measured velocity", value.velocity, speed_unit);
        } else {
            readout(
                ui,
                "Measured position",
                "Unavailable",
                crate::ui::quantity::symbol(crate::ui::quantity::preferred(ui.ctx(), unit, 1.).0),
            );
        }
        encoder_validity(ui, sample.validity);
        numeric_readout(ui, "Sample time", sample.sampled_at_ns as f64 / 1e9, "s");
        if sample.delivered_at_ns != sample.sampled_at_ns {
            numeric_readout(ui, "Delivered at", sample.delivered_at_ns as f64 / 1e9, "s");
        }
        numeric_readout(ui, "Valid until", sample.valid_until_ns as f64 / 1e9, "s");
    } else {
        ui.weak("Awaiting first sampling boundary");
    }
    caption(
        ui,
        "Sampled measurement. Select the Joint to inspect physics truth.",
    );
}
fn encoder_validity(ui: &mut egui::Ui, validity: phoxal::physical::Validity) {
    ui.horizontal(|ui| {
        ui.weak("Encoder validity");
        ui.colored_label(
            if validity == phoxal::physical::Validity::Fresh {
                theme::SUCCESS.color()
            } else {
                theme::WARNING.color()
            },
            format!("{validity:?}"),
        );
    });
}

fn joint_details(
    ui: &mut egui::Ui,
    prepared: &crate::run::Prepared,
    obs: &crate::run::Observation,
    id: &crate::assembly::Address,
    mode: Mode,
) {
    use widgets::inspector::{caption, numeric_readout, readout};
    let Some(constraint) = prepared
        .graph
        .constraints
        .iter()
        .find(|constraint| &constraint.address == id)
    else {
        return;
    };
    let joint = constraint.joint.as_ref();
    let kind = joint.map_or(crate::source::JointKind::Fixed, |joint| joint.kind);
    let name = object_name(prepared, id);
    if joint.is_some() {
        ui.strong(format!("{name} · {kind:?} joint"));
    } else {
        ui.strong(format!("{name} · Attachment"));
    }
    caption(
        ui,
        format!(
            "{} ↔ {}",
            object_name(prepared, &constraint.a),
            object_name(prepared, &constraint.b)
        ),
    );
    if kind == crate::source::JointKind::Fixed {
        ui.set_max_width(ui.available_width().min(420.));
        if let Some((first, second)) = obs.constraint_frames(constraint) {
            widgets::inspector::fixed_alignment(ui, first, second);
        } else {
            ui.weak("Reference frames are unavailable in this capture.");
        }
    }
    let linear = kind == crate::source::JointKind::Linear;
    let coordinate_unit = if linear { "m" } else { "rad" };
    let effort_unit = if linear { "N" } else { "N m" };
    if mode == Mode::Faulted && (obs.actuation.contains_key(id) || obs.brakes.contains_key(id)) {
        ui.colored_label(
            theme::WARNING.color(),
            "Last attempted step · retained diagnostics",
        );
    }
    if let Some(joint) = joint
        && kind != crate::source::JointKind::Fixed
    {
        let motion = |ui: &mut egui::Ui| {
            if let Some(value) = obs.coordinates.get(id) {
                numeric_readout(ui, "Joint position", *value, coordinate_unit);
            }
            if let Some(value) = obs.joint_velocities.get(id) {
                numeric_readout(
                    ui,
                    "Joint speed",
                    *value,
                    if linear { "m/s" } else { "rad/s" },
                );
            }
            if joint.actuation.is_some() {
                numeric_readout(
                    ui,
                    if mode == Mode::Stopped {
                        "Retained powered effort"
                    } else {
                        "Current powered effort"
                    },
                    obs.powered.efforts.get(id).copied().unwrap_or(0.),
                    effort_unit,
                );
            }
        };
        let capabilities = |ui: &mut egui::Ui| {
            if joint.encoder.is_some() {
                if let Some(sample) = obs.powered.encoders.get(id) {
                    if let Some(value) = sample.value {
                        numeric_readout(ui, "Encoder reading", value.position, coordinate_unit);
                    }
                    encoder_validity(ui, sample.validity);
                } else {
                    ui.weak("Awaiting first encoder sample");
                }
            }
            if let Some(step) = obs.brakes.get(id) {
                numeric_readout(ui, "Brake effort", step.applied_effort, effort_unit);
            }
        };
        if ui.available_width() >= 555. && (joint.encoder.is_some() || obs.brakes.contains_key(id))
        {
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.x = 24.;
                ui.columns(2, |columns| {
                    motion(&mut columns[0]);
                    capabilities(&mut columns[1]);
                });
            });
        } else {
            motion(ui);
            capabilities(ui);
        }
    }
    if joint.is_some_and(|joint| joint.actuation.is_some() || joint.brake.is_some()) {
        ui.collapsing("Last step · effort and work", |ui| {
            if let Some(step) = obs.actuation.get(id) {
                numeric_readout(ui, "Requested effort", step.requested_effort, effort_unit);
                numeric_readout(ui, "Applied effort", step.applied_effort, effort_unit);
                numeric_readout(ui, "Motor work", step.work_j, "J");
                caption(
                    ui,
                    format!(
                        "Effects · {} to {} s",
                        widgets::property_row::measurement(step.started_at_ns as f64 / 1e9),
                        widgets::property_row::measurement(
                            (step.started_at_ns + step.duration_ns) as f64 / 1e9
                        )
                    ),
                );
            } else {
                caption(ui, "No retained Actuation interval");
            }
            if let Some(step) = obs.brakes.get(id) {
                numeric_readout(ui, "Brake effort", step.applied_effort, effort_unit);
                numeric_readout(ui, "Dissipated work", step.dissipated_j, "J");
                caption(
                    ui,
                    format!(
                        "Brake effects · {} to {} s",
                        widgets::property_row::measurement(step.started_at_ns as f64 / 1e9),
                        widgets::property_row::measurement(
                            (step.started_at_ns + step.duration_ns) as f64 / 1e9
                        )
                    ),
                );
            }
        });
    }
    ui.collapsing("Reference frames", |ui| {
        if let Some(joint) = joint {
            readout(ui, "Axis", crate::construction::axis_name(joint.axis), "");
            if let Some([low, high]) = joint.limits {
                let (display_unit, factor) =
                    crate::ui::quantity::preferred(ui.ctx(), coordinate_unit, 1.);
                let limits = format!(
                    "{} … {}",
                    widgets::property_row::measurement(low / factor),
                    widgets::property_row::measurement(high / factor),
                );
                readout(
                    ui,
                    "Travel limits",
                    &limits,
                    crate::ui::quantity::symbol(display_unit),
                );
            } else if kind != crate::source::JointKind::Fixed {
                readout(ui, "Travel limits", "Unbounded", "");
            }
            widgets::inspector::vector(ui, "Axis in first frame", "", joint.axis);
        }
        widgets::inspector::vector(
            ui,
            "First frame translation",
            "m",
            constraint.frame_a.position,
        );
        caption(
            ui,
            format!(
                "First frame quaternion XYZW · {:?}",
                constraint.frame_a.rotation
            ),
        );
        widgets::inspector::vector(
            ui,
            "Second frame translation",
            "m",
            constraint.frame_b.position,
        );
        caption(
            ui,
            format!(
                "Second frame quaternion XYZW · {:?}",
                constraint.frame_b.rotation
            ),
        );
    });
}

pub fn canvas(editor: &mut Editor, response: &egui::Response, ctx: &egui::Context) -> bool {
    if editor.run.state.resetting {
        return false;
    }
    if editor.run.replay.active()
        || !editor.run.grab_tool
        || !scene_visible(editor)
        || !matches!(editor.run.state.mode, Mode::Running | Mode::Paused)
    {
        return false;
    }
    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        || !ctx.input(|i| i.focused)
    {
        editor.run.grab_tool = false;
        release_grab(editor);
        return true;
    }
    let primary = egui::PointerButton::Primary;
    let pressed = editor.run.grabbed.is_none()
        && ctx.input(|i| !i.modifiers.alt)
        && (response.is_pointer_button_down_on()
            && ctx.input(|i| i.pointer.button_pressed(primary))
            || response.drag_started_by(primary));
    let position = if pressed {
        ctx.input(|i| i.pointer.press_origin())
    } else {
        response.hover_pos()
    };
    let hit = position
        .filter(|_| editor.run.grabbed.is_none())
        .and_then(|pos| crate::viewport::surface(editor, pos));
    if editor.run.grabbed.is_none() {
        editor.run.grab_target = hit.as_ref().map(|hit| hit.body.clone());
    }
    // Keep the exact captured surface from the press. Playback may move it
    // before egui recognizes the drag.
    if pressed
        && let Some(pos) = position
        && let Some(hit) = hit
        && let Some(prepared) = &editor.run.state.prepared
        && let Some(obs) = &editor.run.state.observation
        && let Some(pose) = obs.poses.get(&hit.body)
    {
        let local = crate::mechanics::point(
            crate::mechanics::source(crate::mechanics::rigid(*pose).inverse()),
            hit.position,
        );
        let (_, ray) = editor.view.ray(editor.canvas, pos);
        editor.run.grabbed = Some(crate::run::ViewportGrab {
            movable: !prepared.fixed_solids.contains(&hit.body),
            spec: crate::run::GrabSpec {
                body: hit.body,
                local,
                target: hit.position,
                maximum_force: 50.,
                valid_until_ns: obs.time_ns.saturating_add(100_000_000),
            },
            plane_origin: hit.position,
            plane_normal: crate::camera::canonical(ray),
            dragging: false,
        });
    }
    let click_distance = ctx.options(|options| options.input_options.max_click_dist);
    if response.dragged_by(egui::PointerButton::Primary)
        && let Some(pos) = response.interact_pointer_pos()
        && let Some(gesture) = editor.run.grabbed.as_mut()
        && gesture.movable
        && let Some(obs) = &editor.run.state.observation
        // Egui also starts a drag after a long, stationary press.
        && (gesture.dragging
            || ctx.input(|i| i.pointer.press_origin())
                .is_some_and(|origin| origin.distance(pos) > click_distance))
    {
        use bevy::math::DVec3;
        let (o, d) = editor.view.ray(editor.canvas, pos);
        let o = DVec3::from_array(crate::camera::canonical(o));
        let d = DVec3::from_array(crate::camera::canonical(d));
        let n = DVec3::from_array(gesture.plane_normal);
        let p = DVec3::from_array(gesture.plane_origin);
        if n.dot(d).abs() > 1e-9 {
            let t = n.dot(p - o) / n.dot(d);
            if t > 0. {
                let started = !gesture.dragging;
                gesture.dragging = true;
                gesture.spec.target = (o + d * t).to_array();
                gesture.spec.valid_until_ns = obs.time_ns.saturating_add(100_000_000);
                let spec = gesture.spec.clone();
                let time = obs.time_ns;
                if let Err(e) = editor.run.grab(Some(spec)) {
                    editor.fail(e);
                } else if started {
                    editor.run.replay.mark(time, "Grab".into());
                }
            }
        }
    }
    if response.drag_stopped_by(egui::PointerButton::Primary)
        || !ctx.input(|i| i.pointer.primary_down()) && editor.run.grabbed.is_some()
    {
        release_grab(editor);
    }
    true
}

pub(crate) fn driver_logs(
    ui: &mut egui::Ui,
    obs: &crate::run::Observation,
    prepared: &crate::run::Prepared,
    selection: &Selection,
    filters: &mut crate::analysis_ui::events::LiveFilter,
) {
    let filter = filters.for_run(&obs.identity);
    let changed = crate::analysis_ui::events::filters(
        ui,
        "Search Driver logs",
        "Message, occurrence or source",
        &mut filter.search,
        &mut filter.level,
        None,
    );
    crate::analysis_ui::events::scroll_rows(
        ui,
        ("live-driver-logs", &obs.identity, selection.scope()),
        changed,
        |ui| {
            let query = filter.search.trim().to_lowercase();
            let filtered = !query.is_empty() || filter.level.is_some();
            let matches = obs
                .powered
                .logs
                .iter()
                .filter(|log| {
                    selection.includes_driver(prepared, &log.scope)
                        && filter.level.is_none_or(|value| log.level == value)
                        && (query.is_empty()
                            || log.message.to_lowercase().contains(&query)
                            || prepared
                                .graph
                                .scope_name(&log.scope)
                                .to_lowercase()
                                .contains(&query)
                            || log.source.to_string_lossy().to_lowercase().contains(&query)
                            || log
                                .scope
                                .iter()
                                .map(|id| id.as_str())
                                .collect::<Vec<_>>()
                                .join("/")
                                .to_lowercase()
                                .contains(&query))
                })
                .collect::<Vec<_>>();
            let dropped = obs
                .powered
                .dropped_logs
                .iter()
                .filter(|(owner, _)| selection.includes_driver(prepared, owner))
                .fold(0u64, |total, (_, count)| total.saturating_add(*count));
            if dropped > 0 {
                ui.weak(format!("{dropped} older messages discarded"));
            }
            let retained = obs
                .powered
                .logs
                .iter()
                .filter(|log| selection.includes_driver(prepared, &log.scope))
                .count();
            ui.weak(if filtered {
                format!(
                    "Showing {} of {} matches · {retained} messages retained",
                    matches.len().min(64),
                    matches.len()
                )
            } else {
                format!(
                    "Showing {} of {retained} retained messages",
                    retained.min(64)
                )
            });
            use crate::analysis_ui::events::{self, EventColumns, EventRow};
            if matches.is_empty() {
                if retained > 0 {
                    events::empty(ui, "No matches", "Try a different search or severity.");
                } else {
                    events::empty(
                        ui,
                        "No Driver messages for this selection",
                        "Select a Driver or an occurrence with logs.",
                    );
                }
            }
            let columns = EventColumns::new(ui);
            if !matches.is_empty() {
                columns.headings(ui, "Message");
            }
            for log in matches.into_iter().rev().take(64) {
                let diagnostic = crate::run_observation::Diagnostic::DriverLog {
                    host: log.host.to_string(),
                };
                let detail = format!(
                    "Occurrence {}\nDriver source {}\nComputing {}\nRun {} · generation {}\nHost generation {} · Driver slot {} · callback {}",
                    log.scope
                        .iter()
                        .map(|id| id.as_str())
                        .collect::<Vec<_>>()
                        .join("/"),
                    log.source.display(),
                    log.host,
                    log.execution.run,
                    log.execution.generation.get(),
                    log.host_generation,
                    log.driver_slot,
                    log.sequence,
                );
                columns.row(
                    ui,
                    EventRow {
                        time_ns: log.time_ns,
                        level: events::level_label(log.level),
                        scope: prepared.graph.scope_name(&log.scope),
                        occurrence_id: None,
                        message: &log.message,
                        detail: Some(&detail),
                        diagnostic: Some(&diagnostic),
                    },
                );
            }
        },
    );
}

/// Show build and launch tasks in the currently owned native window.
pub(crate) fn native_tasks(ctx: &egui::Context, editor: &mut Editor) {
    build_result::show(ctx, editor);
}
