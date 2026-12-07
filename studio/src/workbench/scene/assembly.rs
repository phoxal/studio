//! Create a local mechanical assembly from the Scene Browser's selection.
use super::*;
use phoxal::model::identity::{DefinitionUid, InstanceId};
use std::collections::BTreeSet;

pub(in crate::workbench) fn command(ui: &mut egui::Ui, editor: &mut Editor) {
    if !super::super::activity::design_active(editor) {
        return;
    }
    let Some(doc) = editor.document() else { return };
    let Definition::Scene(scene) = doc.definition() else {
        return;
    };
    let selected = scene
        .occurrences
        .iter()
        .filter(|child| {
            ObjectId::new(child.id.as_str())
                .is_ok_and(|id| crate::construction::selected(editor, &id))
        })
        .collect::<Vec<_>>();
    if selected.is_empty() {
        return;
    }
    let blocked = if editor.edit_in_progress_except_occurrence_inspection() {
        Some("Finish or cancel the current edit first.")
    } else if selected
        .iter()
        .filter(|child| matches!(child.placement, Placement::Fixed(_)))
        .count()
        > 1
    {
        Some("Unfix all but one selected participant before creating an assembly.")
    } else if selected.iter().any(|child| {
        editor.resolved.as_ref().is_none_or(|root| {
            !root.occurrences.iter().any(|item| {
                item.path.instances == std::slice::from_ref(&child.id)
                    && root.definitions[&item.source].document.kind() == Kind::Component
            })
        })
    }) {
        Some("Select resolved Components. Systems already have a root assembly.")
    } else {
        None
    };
    let action = widgets::button::icon_action(
        ui,
        Icon::System,
        "Create Assembly",
        widgets::Action::Ordinary,
        blocked.is_none(),
    )
    .on_hover_text("Group the selected Components. Shift-click to add a participant, then use Attach inside the assembly.")
    .on_disabled_hover_text(blocked.unwrap_or_default());
    if action.clicked() {
        let participants = selected.iter().map(|child| child.id.clone()).collect();
        if let Err(error) = create(editor, &participants) {
            editor.fail(error);
        }
        ui.close();
    }
}

fn create(editor: &mut Editor, participants: &BTreeSet<InstanceId>) -> Result<(), String> {
    editor.verify_write_owner()?;
    let owner = editor
        .active
        .clone()
        .ok_or("Open the Scene in Design first.")?;
    let doc = editor.document().ok_or("Open the Scene in Design first.")?;
    let session = editor
        .session
        .as_mut()
        .ok_or("Open the Scene in Design first.")?;
    let (id, name) = (1..)
        .find_map(|number| {
            let id = InstanceId::new(format!("assembly-{number}")).ok()?;
            let name = format!("Assembly {number}");
            let used = doc
                .definition()
                .children()
                .iter()
                .any(|child| child.label.as_deref() == Some(&name));
            (!used && doc.object_element(id.as_str()).is_none()).then_some((id, name))
        })
        .expect("the existing assembly identifiers are finite");
    let identity = uuid::Uuid::new_v4();
    let uid = DefinitionUid::from_bytes(*identity.as_bytes()).map_err(|error| error.to_string())?;
    let id = if session.can_start_component_at(&owner, &id) {
        id
    } else {
        InstanceId::new(format!("assembly-{}", identity.simple())).expect("generated assembly ID")
    };
    let view = session.create_scene_assembly(&owner, &name, uid, id.clone(), participants)?;
    editor.adopt_resolution(view);
    editor.select(ObjectId::new(id.as_str()).map_err(|error| error.to_string())?);
    editor.enter(&id)?;
    editor.persist_recovery()
}
