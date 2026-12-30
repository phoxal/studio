//! Selection-driven spatial editing and inline names share the existing document owner.
use super::*;
use phoxal::model::identity::SourceDigest;
use std::path::PathBuf;

type Target = (PathBuf, ObjectId);
#[cfg(test)]
mod repair_qualification;
#[derive(Default)]
pub struct State {
    last: Option<Target>,
    pending: Option<Target>,
    relationship: Option<Target>,
    rename: Option<Rename>,
    rename_at: Option<(Target, f64)>,
    removal: Option<(Target, SourceDigest)>,
    return_removal: Option<Target>,
}
struct Rename {
    target: Target,
    revision: SourceDigest,
    name: String,
    focus: bool,
    error: Option<String>,
}
fn target(editor: &Editor) -> Option<Target> {
    Some((editor.active.clone()?, editor.selected()?.clone()))
}
pub fn has_draft(editor: &Editor) -> bool {
    editor.object_editor.rename.is_some()
}
pub fn renaming(editor: &Editor) -> Option<&ObjectId> {
    editor.object_editor.rename.as_ref().map(|r| &r.target.1)
}
pub fn selection_clicked(editor: &mut Editor) {
    editor.object_editor.last = None;
}

/// Keep a pointer selection in the viewport. A tree pick or a request for
/// properties can still open the detailed editor for the same object.
pub(crate) fn keep_on_canvas(editor: &mut Editor) {
    if editor.edit_in_progress_except_occurrence_inspection() {
        return;
    }
    cancel_clean(editor);
    editor.object_editor.last = target(editor);
    editor.object_editor.pending = None;
    editor.object_editor.rename_at = None;
}
/// Highlight the object within the task that already owns the interaction.
pub(crate) fn select_for_task(editor: &mut Editor, id: ObjectId) {
    editor.select(id);
    editor.object_editor.last = target(editor);
    editor.object_editor.pending = None;
    editor.object_editor.rename_at = None;
}
pub fn relationship(editor: &mut Editor, id: ObjectId) {
    restore_work_area(editor);
    crate::construction::select(editor, id, false);
    editor.object_editor.last = None;
    editor.object_editor.relationship = target(editor);
}
fn spatial_draft(editor: &Editor) -> bool {
    spatial::has_draft(editor)
        || crate::construction::has_draft(editor)
        || crate::mechanism_edit::has_draft(editor)
        || crate::integration_ui::has_draft(editor)
        || crate::scene_ui::has_draft(editor)
}
pub(super) fn cancel_clean(editor: &mut Editor) {
    crate::construction::cancel(editor);
    crate::mechanism_edit::cancel(editor);
    crate::integration_ui::cancel(editor);
    crate::assembly_ui::cancel(editor);
    crate::scene_ui::cancel(editor);
    spatial::cancel(editor);
}

fn physical_selection(editor: &Editor) -> bool {
    editor.selected().is_some_and(|id| {
        editor.document().is_some_and(|doc| {
            doc.definition()
                .children()
                .iter()
                .any(|child| child.id.as_str() == id.as_str())
                || matches!(doc.definition(), crate::source::Definition::Assembly(component)
                    if component.solids.iter().any(|solid| &solid.id == id))
        })
    })
}

pub(super) fn prepare_transform_selection(editor: &mut Editor) {
    if super::activity::design_active(editor) && physical_selection(editor) {
        cancel_clean(editor);
        editor.object_editor.last = target(editor);
        editor.object_editor.pending = None;
        editor.object_editor.rename_at = None;
    }
}
pub fn begin_rename(editor: &mut Editor, id: &ObjectId) {
    if !editor.editable()
        || spatial_draft(editor)
        || (scene::active(editor)
            && (editor.run.state.mode != crate::run::Mode::Stopped || editor.run.preparing))
    {
        return;
    }
    let Some(doc) = editor.document() else { return };
    if doc.object_element(id.as_str()).is_none() {
        return;
    }
    restore_work_area(editor);
    if super::activity::design_active(editor) {
        super::structure::set_collapsed(editor, false);
    }
    cancel_clean(editor);
    editor.select(id.clone());
    editor.object_editor.rename_at = None;
    editor.object_editor.rename = Some(Rename {
        target: (editor.active.clone().unwrap(), id.clone()),
        revision: doc.digest(),
        name: ui::object_summary::label(&doc, id),
        focus: true,
        error: None,
    });
}
/// Resolve a delayed name click before laying out its original tree row.
pub fn prepare_name(ui: &egui::Ui, editor: &mut Editor, id: &ObjectId) -> bool {
    let Some(path) = editor.active.clone() else {
        return false;
    };
    let key = (path, id.clone());
    if let Some((pending, at)) = &editor.object_editor.rename_at
        && pending == &key
    {
        if ui.input(|i| i.time) >= *at {
            begin_rename(editor, id);
        } else {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
    editor
        .object_editor
        .rename
        .as_ref()
        .is_some_and(|r| r.target == key)
}
/// Enter and Escape belong to the name, while the row keeps its icon and metadata.
pub fn name_field(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    id: &ObjectId,
    rect: egui::Rect,
) -> Option<egui::Response> {
    let key = (editor.active.clone()?, id.clone());
    if !editor
        .object_editor
        .rename
        .as_ref()
        .is_some_and(|r| r.target == key)
    {
        return None;
    }
    let mut rename = editor.object_editor.rename.take().unwrap();
    let response = widgets::tree::edit_name(
        ui,
        rect,
        egui::Id::new(("inline-object-name", &key)),
        &mut rename.name,
        rename.error.is_some(),
    );
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Object name"));
    if rename.focus {
        widgets::tree::select_name(&response, &rename.name);
        rename.focus = false;
    }
    let cancel = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let commit = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
    if cancel {
        response.surrender_focus();
        editor.object_editor.last = None;
    } else if commit {
        let name = rename.name.trim();
        let result = if name.is_empty() {
            Err("Enter a name.".into())
        } else if editor.active.as_ref() != Some(&rename.target.0)
            || editor
                .document()
                .is_none_or(|d| d.digest() != rename.revision)
        {
            Err("Source changed. Cancel and rename the current object.".into())
        } else if editor
            .document()
            .is_some_and(|doc| ui::object_summary::label(&doc, id) == name)
        {
            Ok(())
        } else {
            editor.apply(&[Edit::Rename {
                id: id.clone(),
                label: name.into(),
            }])
        };
        if let Err(error) = result {
            rename.error = Some(error);
            rename.focus = true;
            editor.object_editor.rename = Some(rename);
        } else {
            response.surrender_focus();
            editor.object_editor.last = None;
        }
    } else {
        if let Some(error) = &rename.error {
            response.clone().on_hover_text(error);
        } else {
            response
                .clone()
                .on_hover_text("Enter to rename · Esc to cancel");
        }
        editor.object_editor.rename = Some(rename);
    }
    Some(response)
}

pub(super) fn cancel_name_delay(editor: &mut Editor) {
    editor.object_editor.rename_at = None;
}
pub fn row_click(
    ui: &egui::Ui,
    editor: &mut Editor,
    id: &ObjectId,
    was_selected: bool,
    response: &egui::Response,
) {
    if response.double_clicked() {
        editor.object_editor.rename_at = None;
    } else if response.clicked()
        && was_selected
        && crate::assembly_ui::occurrence_kind(editor, id).is_none()
        && !ui::click_modifiers(ui.ctx(), response).shift
        && let Some(path) = &editor.active
    {
        editor.object_editor.rename_at =
            Some(((path.clone(), id.clone()), ui.input(|i| i.time) + 0.45));
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(460));
    }
}
pub(crate) fn pending_message(editor: &Editor) -> Option<String> {
    let (_, id) = editor.object_editor.pending.as_ref()?;
    if !spatial_draft(editor) {
        return None;
    }
    let name = editor.document()?.object_name(id);
    Some(format!("Apply or cancel this draft to edit {name}."))
}
pub(crate) fn decorate_panel(ctx: &egui::Context, editor: &Editor) {
    let back =
        editor.object_editor.return_removal.is_some() && editor.object_editor.removal.is_none();
    let enabled = !spatial_draft(editor);
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new("object-editor-return"), back);
        d.insert_temp(egui::Id::new("object-editor-return-enabled"), enabled);
    });
}
pub(crate) fn continue_removal(ctx: &egui::Context, editor: &mut Editor) {
    if editor.object_editor.removal.is_some() {
        return;
    }
    let Some((path, id)) = editor.object_editor.return_removal.clone() else {
        return;
    };
    if editor.active.as_ref() != Some(&path) {
        editor.object_editor.return_removal = None;
        return;
    }
    let requested = ctx
        .data_mut(|d| d.remove_temp::<bool>(egui::Id::new("object-editor-return-request")))
        .unwrap_or(false);
    let has_editor = crate::construction::editing(editor).is_some()
        || crate::mechanism_edit::editing(editor).is_some()
        || crate::integration_ui::task_open(editor)
        || spatial::has_draft(editor)
        || crate::assembly_ui::has_draft(editor)
        || crate::scene_ui::has_draft(editor);
    if !spatial_draft(editor) && !ui::modal::blocks_owner(editor) && (requested || !has_editor) {
        editor.object_editor.return_removal = None;
        review_removal(editor, &id);
    }
}
pub fn follow_selection(ctx: &egui::Context, editor: &mut Editor) {
    ctx.data_mut(|d| d.remove_temp::<String>(egui::Id::new("object-editor-pending")));
    if ui::modal::blocks_owner(editor)
        || crate::scenario_ui::visual_active(editor)
        || has_draft(editor)
        || editor.object_editor.removal.is_some()
    {
        return;
    }
    // The captured tree and the viewport share a readout while playing.
    // A pick may highlight the corresponding object but must never edit it.
    if scene::active(editor) && !scene::authoring_setup(editor) {
        return;
    }
    let next = target(editor);
    if crate::assembly_ui::placement_child(editor).is_some_and(|child| {
        next.as_ref()
            .is_some_and(|(_, id)| id.as_str() == child.as_str())
    }) || editor.construction.placing.is_some()
        || editor.construction.connect_pick.is_some()
        || crate::construction::connecting(editor)
    {
        editor.object_editor.last = next;
        editor.object_editor.pending = None;
        return;
    }
    if !editor.construction.additional.is_empty() && !spatial_draft(editor) {
        if editor.object_editor.last != next {
            cancel_clean(editor);
        }
        editor.object_editor.last = next;
        editor.object_editor.pending = None;
        editor.object_editor.rename_at = None;
        return;
    }
    if super::activity::design_active(editor)
        && editor.spatial.tool == spatial::Tool::Handles
        && next.is_some()
        && editor.object_editor.last != next
        && editor.object_editor.relationship != next
        && !spatial_draft(editor)
        && physical_selection(editor)
    {
        prepare_transform_selection(editor);
        return;
    }
    if editor.object_editor.last != next {
        if editor
            .object_editor
            .rename_at
            .as_ref()
            .is_some_and(|(key, _)| Some(key) != next.as_ref())
        {
            editor.object_editor.rename_at = None;
        }
        editor.object_editor.last = next.clone();
        editor.object_editor.pending = next;
    }
    let Some((path, id)) = editor.object_editor.pending.clone() else {
        return;
    };
    if editor.active.as_ref() != Some(&path) {
        editor.object_editor.pending = None;
        return;
    }
    if crate::construction::editing(editor) == Some(&id)
        || crate::mechanism_edit::editing(editor).as_ref() == Some(&id)
        || crate::integration_ui::editing(editor) == Some(&id)
        || crate::assembly_ui::editing(editor) == Some(&id)
    {
        editor.object_editor.pending = None;
        return;
    }
    if spatial_draft(editor) {
        let name = editor
            .document()
            .map(|d| d.object_name(&id))
            .unwrap_or_default();
        ctx.data_mut(|d| {
            d.insert_temp(
                egui::Id::new("object-editor-pending"),
                format!("Apply or cancel this draft to edit {name}."),
            )
        });
        return;
    }
    editor.object_editor.pending = None;
    let Some(doc) = editor.document() else { return };
    let Some(element) = doc.object_element(id.as_str()) else {
        return;
    };
    let relationship = editor
        .object_editor
        .relationship
        .take()
        .is_some_and(|requested| requested == (path, id.clone()));
    if (relationship || doc.definition().world().is_none())
        && doc
            .definition()
            .children()
            .iter()
            .any(|child| child.id.as_str() == id.as_str())
    {
        cancel_clean(editor);
        if doc.definition().world().is_some() {
            crate::scene_ui::open_placement(editor, &id);
        } else {
            crate::assembly_ui::occurrence_properties(editor, &id);
        }
        return;
    }
    let kind = doc.syntax().elements()[element].name();
    if !matches!(
        kind,
        "solid"
            | "joint"
            | "attachment"
            | "battery"
            | "computing"
            | "charge_port"
            | "contact_sensor"
            | "range_sensor"
            | "camera"
            | "imu"
            | "light"
    ) {
        return;
    }
    if doc.definition().world().is_some() {
        return;
    }
    cancel_clean(editor);
    system::open_selected(editor);
}
pub fn removed(editor: &mut Editor, id: &ObjectId) {
    if crate::construction::editing(editor) == Some(id) {
        crate::construction::cancel(editor);
    }
    if crate::mechanism_edit::editing(editor).as_ref() == Some(id) {
        crate::mechanism_edit::cancel(editor);
    }
    if crate::integration_ui::editing(editor) == Some(id) {
        crate::integration_ui::cancel(editor);
    }
    spatial::removed(editor, id);
    if renaming(editor) == Some(id) {
        editor.object_editor.rename = None;
    }
    editor.construction.forget_selection(id);
    if editor.selected() == Some(id)
        && let Some(session) = &mut editor.session
    {
        session.selection = None;
    }
    editor.object_editor.rename_at = None;
    editor.object_editor.pending = None;
    editor.object_editor.last = None;
}
pub fn review_removal(editor: &mut Editor, id: &ObjectId) {
    if !spatial_draft(editor) {
        cancel_clean(editor);
    }
    if let Some(doc) = editor.document() {
        editor.object_editor.removal =
            Some(((editor.active.clone().unwrap(), id.clone()), doc.digest()));
    }
}

fn single_solid_scene_occurrence(
    editor: &Editor,
    doc: &crate::source::SourceDocument,
    id: &ObjectId,
) -> Option<(ObjectId, String)> {
    let Definition::Assembly(system) = doc.definition() else {
        return None;
    };
    if !matches!(system.solids.as_slice(), [solid] if &solid.id == id)
        || !system.integration.children.is_empty()
    {
        return None;
    }
    let parent = editor.history.last()?;
    let parent_doc = editor.session.as_ref()?.files().get(&parent.source)?;
    if !parent_doc.editable || !matches!(parent_doc.document.definition(), Definition::Scene(_)) {
        return None;
    }
    let child = editor.occurrence.last()?;
    let placement = parent_doc
        .document
        .definition()
        .children()
        .iter()
        .find(|part| &part.id == child)?;
    let target = ObjectId::new(placement.id.as_str()).ok()?;
    let name = parent_doc.document.object_name(&target);
    Some((target, name))
}

pub fn removal(ctx: &egui::Context, editor: &mut Editor) {
    let Some(((path, id), revision)) = editor.object_editor.removal.take() else {
        return;
    };
    let Some(doc) = editor.document() else { return };
    if editor.active.as_ref() != Some(&path)
        || doc.digest() != revision
        || !editor.has_current_occurrence()
        || !editor.editable()
    {
        return;
    }
    if !egui::Popup::is_any_open(ctx)
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        return;
    }
    let dependencies = doc.removal_dependencies(&id);
    let scene_occurrence = matches!(
        dependencies.as_slice(),
        [crate::source::RemovalDependency::Primary]
    )
    .then(|| single_solid_scene_occurrence(editor, &doc, &id))
    .flatten();
    let name = doc.object_name(&id);
    let mut open = true;
    let mut close = false;
    let mut review = None;
    let mut repair = None;
    let mut assignment = None;
    let mut remove = false;
    widgets::dialog::object_editor(ctx, format!("{name} · Removal review"))
        .route("assembly-editor")
        .open(&mut open)
        .show(ctx, |ui| {
            widgets::dialog::body(ui, "removal-dependencies", |ui| {
                if let Some((_, name)) = &scene_occurrence {
                    ui.strong(format!("Remove {name} from this Scene"));
                    ui.label("The System source stays available. Undo restores the occurrence.");
                    return;
                }
                if dependencies.is_empty() {
                    ui.strong("Ready to remove");
                } else {
                    ui.strong("This object is still in use");
                    ui.label("Review these relationships before removing it. Each repair can be undone.");
                }
                ui.add_space(10.);
                for dependency in &dependencies {
                    widgets::surface::Surface::Inset.show(ui, |ui| {
                        ui.label(dependency.description());
                        match dependency {
                            crate::source::RemovalDependency::Object(target, _) => {
                                if widgets::button::icon_action(ui, Icon::Settings, "Review relationship", widgets::Action::Ordinary, true).clicked() {
                                    review = Some(target.clone());
                                }
                            }
                            crate::source::RemovalDependency::Power => {
                                if widgets::button::icon_action(ui, Icon::Battery, "Clear supply selection", widgets::Action::Ordinary, true)
                                    .on_hover_text("Use the automatic supply after removal. Undo restores the selection.").clicked() {
                                    repair = Some(Edit::SetPower(crate::source::Power::default()));
                                }
                            }
                            crate::source::RemovalDependency::SystemHost => {
                                if ui.button("Clear System Host").clicked() {
                                    repair = Some(Edit::SetSystemHost(None));
                                }
                            }
                            crate::source::RemovalDependency::Primary => {
                                if let Definition::Assembly(component) = doc.definition() {
                                    let has_replacements = component.solids.iter().any(|solid| solid.id != id)
                                        || component.integration.children.iter().any(|child| child.id.as_str() != id.as_str());
                                    if has_replacements {
                                        ui.weak("Choose another surface to keep this System attachable.");
                                        let trigger = widgets::button::dropdown_action(ui, Icon::Connect, "Choose replacement primary…", widgets::Action::Ordinary, true);
                                        widgets::submenu::popup(&trigger, |ui| {
                                            for solid in component.solids.iter().filter(|solid| solid.id != id) {
                                                if widgets::submenu::command(ui, Icon::Solid, &doc.object_name(&solid.id), "", true, "Use this Solid as the primary attachment surface.") {
                                                    repair = Some(Edit::SetPrimary(crate::source::Primary::Body(solid.id.clone())));
                                                }
                                            }
                                            for child in component.integration.children.iter().filter(|child| child.id.as_str() != id.as_str()) {
                                                let ready = editor.graph.as_ref().is_some_and(|graph| graph.primary(&crate::assembly::child_scope(&editor.occurrence, &child.id)).is_ok());
                                                if widgets::submenu::command(ui, Icon::System, &doc.object_name(&ObjectId::new(child.id.as_str()).unwrap()), "", ready, "Forward this System's primary attachment surface. The included System must have a resolved primary surface.") {
                                                    repair = Some(Edit::SetPrimary(crate::source::Primary::Child(child.id.clone())));
                                                }
                                            }
                                        });
                                    }
                                    if ui.button("Clear primary surface")
                                        .on_hover_text("Clear the attachment surface until another primary is assigned. Undo restores it.")
                                        .clicked()
                                    {
                                        repair = Some(Edit::ClearPrimary);
                                    }
                                }
                            }
                            crate::source::RemovalDependency::Parameter(name) => {
                                if let Definition::Assembly(component) = doc.definition() {
                                    let kind = component.joints.iter().find(|joint| joint.id == id).map(|joint| joint.kind);
                                    let choices: Vec<_> = component.joints.iter().filter(|joint| joint.id != id && Some(joint.kind) == kind).collect();
                                    ui.weak("Keep the public parameter name and move it to another Joint of the same type.");
                                    let trigger = widgets::button::dropdown_action(ui, Icon::Joint, "Choose replacement Joint…", widgets::Action::Ordinary, !choices.is_empty())
                                        .on_disabled_hover_text("Add another Joint of the same type before reassigning this parameter.");
                                    widgets::submenu::popup(&trigger, |ui| {
                                        for joint in choices {
                                            if widgets::submenu::command(ui, Icon::Joint, &doc.object_name(&joint.id), "", true, "Retain this parameter's name and initial-coordinate units.") {
                                                repair = Some(Edit::SetParameter(crate::source::ExposedParameter { name: name.clone(), joint: joint.id.clone() }));
                                            }
                                        }
                                    });
                                    if widgets::button::icon_action(ui, Icon::Delete, "Remove exposed parameter", widgets::Action::Dangerous, true)
                                        .on_hover_text("Remove this public parameter declaration. Existing placements may need their initial coordinates repaired. Undo restores it.").clicked() {
                                        repair = Some(Edit::RemoveParameter(name.clone()));
                                    }
                                }
                            }
                            crate::source::RemovalDependency::Assignment(requirement, _) => {
                                if widgets::button::icon_action(ui, Icon::Connect, "Review assignment", widgets::Action::Ordinary, true).clicked() {
                                    assignment = Some(requirement.clone());
                                }
                                if widgets::button::icon_action(ui, Icon::Delete, "Clear assignment", widgets::Action::Dangerous, true)
                                    .on_hover_text("Leave this requirement unassigned until another provider is chosen. Undo restores the assignment.").clicked() {
                                    repair = Some(Edit::RemoveAssignment(requirement.clone()));
                                }
                            }
                            crate::source::RemovalDependency::DriverConfiguration(component) => {
                                if widgets::button::icon_action(ui, Icon::Settings, "Reset to Component defaults", widgets::Action::Ordinary, true).clicked() {
                                    repair = Some(Edit::SetDriverConfiguration {
                                        component: component.clone(),
                                        configuration: None,
                                    });
                                }
                            }
                        }
                    });
                    ui.add_space(6.);
                }
            });
            let actions = widgets::dialog::Footer { accept: "", enabled: false, dismiss: "Close", remove: Some(widgets::dialog::Removal {
                label: if scene_occurrence.is_some() { "Remove from Scene" } else { "Remove object" },
                enabled: scene_occurrence.is_some() || dependencies.is_empty(),
                help: "Undo restores the removal.",
            }) }.show(ui);
            remove = actions.remove; close = actions.dismiss;
        });
    if let Some(edit) = repair {
        match editor.apply(&[edit]) {
            Ok(()) => {
                editor.object_editor.removal =
                    Some(((path, id), editor.document().unwrap().digest()))
            }
            Err(error) => editor.fail(error),
        }
    } else if remove {
        let result = if let Some((occurrence, _)) = scene_occurrence {
            if editor.back() {
                crate::assembly_ui::remove(editor, occurrence)
            } else {
                Err("Return to the Scene before removing this occurrence.".into())
            }
        } else {
            crate::assembly_ui::remove(editor, id)
        };
        if let Err(error) = result {
            editor.fail(error);
        }
    } else if let Some(target) = review {
        cancel_clean(editor);
        editor.object_editor.return_removal = Some((path, id));
        editor.select(target);
        system::open_selected(editor);
    } else if let Some(requirement) = assignment {
        cancel_clean(editor);
        editor.object_editor.return_removal = Some((path, id));
        if let Err(error) = crate::integration_ui::review_assignment(editor, &requirement) {
            editor.fail(error);
        }
    } else if open && !close {
        editor.object_editor.removal = Some(((path, id), revision));
    }
}

#[cfg(test)]
mod qualification {
    use super::*;
    fn editor() -> (tempfile::TempDir, Editor) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("component.xml"), r#"<component schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Workshop"><solid id="base" label="Base" geometry="box" size="0.3 0.2 0.1"/><solid id="arm" label="Arm" geometry="box" size="0.2 0.08 0.1" position="0.25 0 0"/><joint id="hinge" label="Hinge" a="base" b="arm" kind="rotational" axis="0 0 1"/><primary body="base"/></component>"#).unwrap();
        let editor = Editor::testing(crate::documents::DocumentSession::open(dir.path()).unwrap());
        (dir, editor)
    }
    fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }
    fn rename_frame(
        ctx: &egui::Context,
        editor: &mut Editor,
        id: &ObjectId,
        events: Vec<egui::Event>,
    ) {
        ctx.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                prepare_name(ui, editor, id);
                name_field(
                    ui,
                    editor,
                    id,
                    egui::Rect::from_min_size(ui.cursor().min, egui::vec2(240., 20.)),
                );
            },
        )
        .drop_without_applying_deltas();
    }
    #[test]
    fn inline_name_commit_keeps_relationship_ids_and_undo_restores_clean_source() {
        let (_dir, mut editor) = editor();
        let ctx = egui::Context::default();
        ui::install(&ctx);
        let id = ObjectId::new("base").unwrap();
        let original = editor.document().unwrap().digest();
        begin_rename(&mut editor, &id);
        rename_frame(&ctx, &mut editor, &id, vec![]);
        rename_frame(
            &ctx,
            &mut editor,
            &id,
            vec![
                key(egui::Key::A, egui::Modifiers::COMMAND),
                egui::Event::Text("Enclosure".into()),
            ],
        );
        rename_frame(
            &ctx,
            &mut editor,
            &id,
            vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
        );
        assert!(!has_draft(&editor));
        let doc = editor.document().unwrap();
        assert_eq!(doc.object_name(&id), "Enclosure");
        let Definition::Assembly(c) = doc.definition() else {
            panic!()
        };
        assert_eq!(c.joints[0].a, id);
        super::super::history(&mut editor, false);
        assert_eq!(editor.document().unwrap().digest(), original);
        assert!(!editor.dirty());
    }
    #[test]
    fn scene_inline_rename_requires_stopped_authoring() {
        let (dir, _) = editor();
        let uid = phoxal::model::identity::DefinitionUid::from_bytes([149; 16]).unwrap();
        std::fs::write(dir.path().join("scene.xml"), format!(r#"<scene schema="1" uid="{uid}" name="Rename test"><include id="part" ownership="owned" path="component.xml"/></scene>"#)).unwrap();
        let mut editor = Editor::testing(
            crate::documents::DocumentSession::open(dir.path().join("scene.xml")).unwrap(),
        );
        let id = ObjectId::new("part").unwrap();
        let before = editor.document().unwrap().digest();
        for mode in [crate::run::Mode::Running, crate::run::Mode::Paused] {
            editor.run.state.mode = mode;
            begin_rename(&mut editor, &id);
            assert!(!has_draft(&editor));
        }
        editor.run.state.mode = crate::run::Mode::Stopped;
        editor.run.preparing = true;
        begin_rename(&mut editor, &id);
        assert!(!has_draft(&editor));
        editor.run.preparing = false;
        begin_rename(&mut editor, &id);
        assert!(has_draft(&editor));
        assert_eq!(editor.document().unwrap().digest(), before);
    }

    #[test]
    fn inline_name_cancel_and_empty_name_never_author_source() {
        let (_dir, mut editor) = editor();
        let ctx = egui::Context::default();
        ui::install(&ctx);
        let id = ObjectId::new("hinge").unwrap();
        let original = editor.document().unwrap().digest();
        begin_rename(&mut editor, &id);
        rename_frame(&ctx, &mut editor, &id, vec![]);
        rename_frame(
            &ctx,
            &mut editor,
            &id,
            vec![
                key(egui::Key::A, egui::Modifiers::COMMAND),
                egui::Event::Text(" ".into()),
            ],
        );
        rename_frame(
            &ctx,
            &mut editor,
            &id,
            vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
        );
        assert!(has_draft(&editor));
        assert_eq!(editor.document().unwrap().digest(), original);
        rename_frame(
            &ctx,
            &mut editor,
            &id,
            vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
        );
        assert!(!has_draft(&editor));
        assert!(!editor.dirty());
    }
    #[test]
    fn connected_object_removal_reviews_stable_dependencies_without_a_generic_error() {
        let (_dir, mut editor) = editor();
        let original = editor.document().unwrap().digest();
        crate::assembly_ui::remove(&mut editor, ObjectId::new("arm").unwrap()).unwrap();
        assert!(editor.error.is_none());
        assert!(editor.object_editor.removal.is_some());
        let deps = editor
            .document()
            .unwrap()
            .removal_dependencies(&ObjectId::new("arm").unwrap());
        assert_eq!(
            deps,
            vec![crate::source::RemovalDependency::Object(
                ObjectId::new("hinge").unwrap(),
                "Joint Hinge".into()
            )]
        );
        assert_eq!(editor.document().unwrap().digest(), original);
        assert!(!editor.dirty());
        editor.object_editor.removal = None;
        let hinge = ObjectId::new("hinge").unwrap();
        crate::mechanism_edit::edit_joint(&mut editor, &hinge);
        assert_eq!(crate::mechanism_edit::editing(&editor), Some(hinge.clone()));
        crate::assembly_ui::remove(&mut editor, hinge.clone()).unwrap();
        assert!(
            crate::mechanism_edit::editing(&editor).is_none(),
            "deleted objects cannot retain an editor"
        );
        assert!(editor.selected().is_none());
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), original);
        assert_eq!(editor.document().unwrap().object_name(&hinge), "Hinge");
    }

    #[test]
    fn selection_keeps_the_first_objects_draft_until_apply_then_opens_the_requested_object() {
        fn frame(
            ctx: &egui::Context,
            editor: &mut Editor,
            events: Vec<egui::Event>,
        ) -> Vec<(String, egui::Rect)> {
            fn collect(shape: &egui::Shape, labels: &mut Vec<(String, egui::Rect)>) {
                match shape {
                    egui::Shape::Text(t) => labels.push((
                        t.galley.job.text.clone(),
                        t.galley.rect.translate(t.pos.to_vec2()),
                    )),
                    egui::Shape::Vec(shapes) => {
                        for shape in shapes {
                            collect(shape, labels)
                        }
                    }
                    _ => (),
                }
            }
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280., 720.),
                    )),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    super::super::show(ui.ctx(), editor, &mut bevy_egui::EguiClipboard::default());
                },
            );
            let mut labels = Vec::new();
            for shape in &output.shapes {
                collect(&shape.shape, &mut labels);
            }
            output.drop_without_applying_deltas();
            labels
        }
        fn click(ctx: &egui::Context, editor: &mut Editor, position: egui::Pos2) {
            for pressed in [true, false] {
                frame(
                    ctx,
                    editor,
                    vec![
                        egui::Event::PointerMoved(position),
                        egui::Event::PointerButton {
                            pos: position,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
        }
        let (_dir, mut editor) = editor();
        let ctx = egui::Context::default();
        ui::install(&ctx);
        let base = ObjectId::new("base").unwrap();
        let arm = ObjectId::new("arm").unwrap();
        let original = editor.document().unwrap().digest();
        editor.select(base.clone());
        frame(&ctx, &mut editor, vec![]);
        let labels = frame(&ctx, &mut editor, vec![]);
        let at = labels
            .iter()
            .find(|(text, _)| text == "300")
            .expect("base dimension in millimetres")
            .1
            .center();
        click(&ctx, &mut editor, at);
        frame(
            &ctx,
            &mut editor,
            vec![
                key(egui::Key::A, egui::Modifiers::COMMAND),
                egui::Event::Text("320".into()),
                key(egui::Key::Tab, egui::Modifiers::NONE),
            ],
        );
        editor.select(arm.clone());
        frame(&ctx, &mut editor, vec![]);
        let labels = frame(&ctx, &mut editor, vec![]);
        assert_eq!(crate::construction::editing(&editor), Some(&base));
        assert!(
            labels
                .iter()
                .any(|(text, _)| text.contains("Apply or cancel this draft to edit Arm"))
        );
        assert_eq!(editor.document().unwrap().digest(), original);
        let apply = labels
            .iter()
            .find(|(text, _)| text == "Apply")
            .unwrap()
            .1
            .center();
        click(&ctx, &mut editor, apply);
        frame(&ctx, &mut editor, vec![]);
        assert_eq!(crate::construction::editing(&editor), Some(&arm));
        let doc = editor.document().unwrap();
        let Definition::Assembly(c) = doc.definition() else {
            panic!()
        };
        assert_eq!(
            c.solids[0].geometry,
            crate::source::Geometry::Box([0.32, 0.2, 0.1])
        );
        super::super::history(&mut editor, false);
        assert_eq!(editor.document().unwrap().digest(), original);
    }
}
