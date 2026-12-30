//! Design a new owned Component in the parent assembly before placing it.
pub(crate) mod assets;
use crate::{
    app::Editor,
    documents::{ComponentDraft, DocumentSession},
    resolution::ResolvedRoot,
    ui::{icons::Icon, widgets},
    workbench::activity,
};
use bevy_egui::egui;
use phoxal::model::identity::{DefinitionUid, InstanceId, ObjectId};
use std::collections::BTreeSet;

pub(crate) const DISCARD_ROUTE: &str = "discard-component-design";

pub(crate) struct Draft {
    pub(crate) parent: DocumentSession,
    pub(crate) assets: assets::Staged,
    parent_view: ResolvedRoot,
    component: ComponentDraft,
    discard: Option<DiscardConfirmation>,
}

struct DiscardConfirmation {
    focus_keep_editing: bool,
}

pub(super) fn begin_new(editor: &mut Editor) -> Result<(), String> {
    let owner = editor.document().ok_or("Open an assembly first.")?;
    let session = editor.session.as_ref().ok_or("Open an assembly first.")?;
    let used = owner
        .definition()
        .children()
        .iter()
        .filter_map(|child| child.label.as_deref())
        .chain(session.files().values().filter_map(|state| {
            (state.document.kind() == crate::source::Kind::Component)
                .then_some(state.document.header().name.as_str())
        }))
        .map(str::to_ascii_lowercase)
        .collect::<BTreeSet<_>>();
    let number = (1..)
        .find(|number| {
            !used.contains(&format!("component {number}"))
                && owner
                    .object_element(&format!("component-{number}"))
                    .is_none()
        })
        .expect("the existing Component labels and identifiers are finite");
    let name = format!("Component {number}");
    begin(editor, &name)
}

pub(crate) fn draft_at(
    editor: &Editor,
    name: &str,
    pose: crate::source::Pose,
) -> Result<(DocumentSession, ComponentDraft), String> {
    let owner = editor.active.as_deref().ok_or("Open an assembly first.")?;
    let parent = editor.session.as_ref().ok_or("Open an assembly first.")?;
    let id = uuid::Uuid::new_v4();
    let uid = DefinitionUid::from_bytes(*id.as_bytes()).map_err(|error| error.to_string())?;
    let preferred = crate::app::folder_name(name);
    let occurrence = InstanceId::new(&preferred)
        .ok()
        .filter(|id| parent.can_start_component_at(owner, id))
        .unwrap_or_else(|| {
            let prefix = if preferred.is_ascii() && !preferred.is_empty() && preferred.len() <= 94 {
                &preferred
            } else {
                "component"
            };
            InstanceId::new(format!("{prefix}-{}", id.simple()))
                .expect("valid generated occurrence ID")
        });
    parent.begin_component_draft_at(owner, name, uid, occurrence, pose)
}

pub(crate) fn begin(editor: &mut Editor, name: &str) -> Result<(), String> {
    editor.require_no_design_draft()?;
    editor.verify_write_owner()?;
    if editor.edit_in_progress_except_occurrence_inspection()
        || editor.reuse.creating_copy()
        || editor.release.is_some()
        || editor.project_settings.is_some()
        || editor.picker.is_some()
        || editor.recovery.is_some()
    {
        return Err("Finish the current task before starting a Component design.".into());
    }
    if !editor.editable() {
        return Err("Open the editable assembly to design a Component.".into());
    }
    let (mut candidate, component) = draft_at(editor, name, crate::source::Pose::default())?;
    let current = candidate.resolve()?;
    let parent_view = editor
        .resolved
        .take()
        .ok_or("Resolve the assembly before starting a design.")?;
    let parent = editor
        .session
        .replace(candidate)
        .expect("checked parent session");
    editor.adopt_resolution(current);
    if let Err(error) = editor.enter(&component.occurrence) {
        editor.session = Some(parent);
        editor.adopt_resolution(parent_view);
        return Err(error);
    }
    activity::show_design(editor);
    editor.design_draft = Some(Draft {
        parent,
        parent_view,
        component,
        assets: Default::default(),
        discard: None,
    });
    Ok(())
}

pub(crate) fn finish(editor: &mut Editor) -> Result<(), String> {
    if editor.edit_in_progress() {
        return Err("Apply or cancel the current edit before finishing the Component.".into());
    }
    editor.verify_write_owner()?;
    let draft = editor
        .design_draft
        .as_mut()
        .ok_or("No Component design is open.")?;
    let candidate = editor
        .session
        .as_ref()
        .ok_or("The Component design is unavailable.")?;
    if editor.active.as_ref() != Some(&draft.component.path) || editor.history.is_empty() {
        return Err("The Component design lost its assembly context.".into());
    }
    let definition = &candidate
        .files()
        .get(&draft.component.path)
        .ok_or("The draft definition is unavailable.")?
        .document;
    draft
        .assets
        .require_finished(definition, &draft.component.path)?;
    let placement = if let Some((child, scope)) = editor.occurrence.split_last()
        && let Some(graph) = editor.graph.as_ref()
    {
        super::placement_contact::placed_offset(graph, &editor.assets.ready, scope, child)?
    } else {
        None
    };
    let current = draft
        .parent
        .finish_component_draft(&draft.component, candidate, placement)?;
    draft.assets.finish(definition, &draft.component.path);
    let draft = editor.design_draft.take().expect("checked design");
    let placed = ObjectId::new(draft.component.occurrence.as_str()).expect("valid occurrence ID");
    return_to_assembly(editor, draft.parent, current);
    editor.select(placed);
    editor.persist_recovery()
}

pub(crate) fn request_cancel(editor: &mut Editor) {
    let progress = editor.edit_in_progress()
        || editor
            .session
            .as_ref()
            .is_some_and(|session| session.has_undo() || session.has_redo());
    let Some(draft) = &mut editor.design_draft else {
        return;
    };
    if progress {
        draft.discard = Some(DiscardConfirmation {
            focus_keep_editing: true,
        });
    } else {
        cancel(editor);
    }
}

pub(crate) fn confirming_discard(editor: &Editor) -> bool {
    editor
        .design_draft
        .as_ref()
        .is_some_and(|draft| draft.discard.is_some())
}

pub(crate) fn dismiss_discard(editor: &mut Editor) {
    if let Some(draft) = &mut editor.design_draft {
        draft.discard = None;
    }
}

pub(crate) fn show_discard(ctx: &egui::Context, editor: &mut Editor) {
    let name = editor.document();
    let name = name
        .as_ref()
        .map_or("Component", |doc| doc.header().name.as_str());
    let Some(confirmation) = editor
        .design_draft
        .as_mut()
        .and_then(|draft| draft.discard.as_mut())
    else {
        return;
    };
    let mut discard = false;
    let mut keep_editing = false;
    let response = widgets::dialog::show(ctx, DISCARD_ROUTE, "Component design", |ui| {
        widgets::dialog::header(ui, Icon::Delete, "Discard design?", name);
        ui.add(egui::Label::new("Your changes to this Component will be lost.").wrap());
        widgets::dialog::footer(ui, |ui| {
            let keep = widgets::button::action(ui, "Keep editing", widgets::Action::Primary, true);
            let measuring = ctx
                .data(|data| data.get_temp::<bool>(egui::Id::new("native-modal-measuring")))
                .unwrap_or(false);
            if confirmation.focus_keep_editing
                && !measuring
                && !ui.is_sizing_pass()
                && !ctx.will_discard()
            {
                keep.request_focus();
                confirmation.focus_keep_editing = false;
            }
            keep_editing = keep.clicked();
            discard =
                widgets::button::action(ui, "Discard design", widgets::Action::Dangerous, true)
                    .clicked();
        });
    });
    if discard {
        cancel(editor);
    } else if keep_editing || response.should_close() {
        dismiss_discard(editor);
    }
}

pub(crate) fn cancel(editor: &mut Editor) {
    let Some(draft) = editor.design_draft.take() else {
        return;
    };
    return_to_assembly(editor, draft.parent, draft.parent_view);
    // Refresh existing files in case an external editor changed the assembly during design.
    if let Err(error) = editor.refresh() {
        editor.fail(error);
    }
}

fn return_to_assembly(editor: &mut Editor, parent: DocumentSession, view: ResolvedRoot) {
    // Drop pending child-only preparation (including imports) before restoring the parent.
    editor.construction = Default::default();
    editor.temporary_reference = None;
    editor.measurement = None;
    editor.pending_frame = None;
    editor.return_to_parent_visit();
    editor.session = Some(parent);
    editor.adopt_resolution(view);
}
