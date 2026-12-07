//! Connect published Mount frames without leaving the viewport task.
use super::{
    Attach, Endpoint, MountMarkers, MountSelection, Named, attachment_pair,
    attachment_review_details, match_mount_frames, placement_contact::reference_picker,
    replace_alignment,
};
use crate::{
    app::Editor,
    assembly::Address,
    construction::cad_task,
    ui::{icons::Icon, theme},
};
use bevy_egui::egui;
use phoxal::model::identity::ObjectId;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reference {
    Fixed,
    Moving,
}

fn selection(editor: &Editor) -> Option<(&Named, &MountSelection)> {
    if !crate::workbench::activity::design_active(editor) {
        return None;
    }
    let form = editor.assembly.named.as_ref()?;
    Some((form, form.mounts.as_ref()?))
}

pub(crate) fn active(editor: &Editor) -> bool {
    selection(editor).is_some()
}

fn selected_indices(form: &Named) -> [usize; 2] {
    [form.a, form.b]
}

pub(super) fn picking_markers(editor: &Editor) -> Option<MountMarkers<'_>> {
    let (form, mounts) = selection(editor)?;
    let picking = mounts.picking?;
    if editor.active.as_ref() != Some(&mounts.source)
        || editor.occurrence != mounts.scope
        || editor.pending.is_some()
        || editor.error.is_some()
        || editor.recovery.is_some()
    {
        return Some(MountMarkers::Unavailable);
    }
    let [mut fixed, mut moving] = selected_indices(form);
    match picking {
        Reference::Fixed => fixed = usize::MAX,
        Reference::Moving => moving = usize::MAX,
    }
    Some(MountMarkers::Picking {
        revision: mounts.revision,
        choices: &mounts.choices,
        fixed,
        moving,
    })
}

fn selected_mounts<'a>(
    form: &Named,
    mounts: &'a MountSelection,
) -> impl Iterator<Item = &'a Endpoint> {
    selected_indices(form)
        .into_iter()
        .filter_map(|index| mounts.choices.get(index).map(|(_, endpoint)| endpoint))
}

pub(super) fn highlight(editor: &Editor, body: &Address) -> Option<bool> {
    let (form, mounts) = selection(editor)?;
    let graph = editor.graph.as_ref()?;
    Some(selected_mounts(form, mounts).any(|endpoint| {
        graph
            .endpoint(&editor.occurrence, endpoint)
            .is_ok_and(|interface| &interface.body == body)
    }))
}

pub(crate) fn occurrence_selected(editor: &Editor, id: &ObjectId) -> Option<bool> {
    let (form, mounts) = selection(editor)?;
    Some(selected_mounts(form, mounts).any(|endpoint| {
        endpoint
            .child()
            .is_some_and(|child| child.as_str() == id.as_str())
    }))
}

fn eligible(form: &Named, mounts: &MountSelection, role: Reference, candidate: &Endpoint) -> bool {
    let other = match role {
        Reference::Fixed => form.b,
        Reference::Moving => form.a,
    };
    mounts
        .choices
        .get(other)
        .is_none_or(|(_, other)| candidate.child() != other.child())
}

fn choose(
    editor: &mut Editor,
    form: &mut Named,
    role: Reference,
    index: usize,
) -> Result<(), String> {
    let mounts = form.mounts.as_ref().expect("active Mount selection");
    let [mut fixed, mut moving] = selected_indices(form);
    match role {
        Reference::Fixed => fixed = index,
        Reference::Moving => moving = index,
    }
    if let Some(((_, a), (_, b))) = mounts.choices.get(fixed).zip(mounts.choices.get(moving)) {
        let mut attach = match_mount_frames(editor, mounts, a.clone(), b.clone())?;
        attach.frame_on_open = false;
        replace_alignment(editor, attach)?;
    }
    (form.a, form.b) = (fixed, moving);
    form.mounts.as_mut().unwrap().picking = if fixed == usize::MAX {
        Some(Reference::Fixed)
    } else if moving == usize::MAX {
        Some(Reference::Moving)
    } else {
        None
    };
    Ok(())
}

pub(crate) fn viewport_input(
    ui: &egui::Ui,
    editor: &mut Editor,
    response: &egui::Response,
    allowed: bool,
) {
    let Some((form, mounts)) = selection(editor) else {
        return;
    };
    let Some(role) = mounts.picking else { return };
    if !allowed || response.dragged() || crate::ui::click_modifiers(&response.ctx, response).alt {
        return;
    }
    let Some(pointer) = response.hover_pos().or(response.interact_pointer_pos()) else {
        return;
    };
    let options = mounts
        .choices
        .iter()
        .enumerate()
        .filter(|(_, (_, endpoint))| eligible(form, mounts, role, endpoint))
        .map(|(index, (_, endpoint))| (index, endpoint));
    let mut hits: Vec<_> = crate::viewport::mount_marker::connection_candidates(editor, options)
        .into_iter()
        .map(|(index, screen)| (index, screen, pointer.distance(screen)))
        .filter(|(_, _, distance)| *distance <= 12.)
        .collect();
    hits.sort_by(|a, b| a.2.total_cmp(&b.2));
    let ambiguous = matches!(hits.as_slice(), [first, second, ..] if second.2 - first.2 <= 3.);
    let hit = hits.first().filter(|_| !ambiguous);
    if let Some((index, screen, _)) = hit {
        response.ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        ui.painter()
            .circle_stroke(*screen, 8., egui::Stroke::new(1.75, theme::ACCENT.color()));
        egui::Tooltip::for_enabled(response)
            .at_pointer()
            .show(|ui| ui.label(&mounts.choices[*index].0));
    }
    if response.clicked() {
        let mut form = editor
            .assembly
            .named
            .take()
            .expect("active Mount selection");
        form.error = if let Some((index, _, _)) = hit {
            choose(editor, &mut form, role, *index).err()
        } else if ambiguous {
            Some("Mount markers overlap. Choose from the list or change the view.".into())
        } else {
            Some("Pick an available Mount marker or choose one from the list.".into())
        };
        editor.assembly.named = Some(form);
        editor.revision = editor.revision.wrapping_add(1);
    }
}

pub(crate) fn task(root: &mut egui::Ui, editor: &mut Editor) {
    let mut form = editor
        .assembly
        .named
        .take()
        .expect("active Mount selection");
    let mut attach = editor.assembly.attach.take();
    if let Some(attach) = &mut attach {
        attach.poll_review(editor);
    }
    let mounts = form.mounts.as_ref().unwrap();
    let mut details_open = mounts.overlap_details_open;
    let mut pick = None;
    let mut choice = None;
    let mut alignment = None;
    let mut actions = cad_task::panel(
        root,
        "Connect Mounts",
        cad_task::Context::None,
        "Attach",
        |ui| {
            cad_task::body(ui, |ui| {
                for (role, labels, index) in [
                    (
                        Reference::Fixed,
                        [
                            "Fixed Mount",
                            "Select fixed Mount",
                            "Choose fixed Mount from list",
                        ],
                        form.a,
                    ),
                    (
                        Reference::Moving,
                        [
                            "Moving Mount",
                            "Select moving Mount",
                            "Choose moving Mount from list",
                        ],
                        form.b,
                    ),
                ] {
                    let available: Vec<_> = mounts
                        .choices
                        .iter()
                        .enumerate()
                        .filter(|(_, (_, endpoint))| eligible(&form, mounts, role, endpoint))
                        .collect();
                    let choices: Vec<_> = available
                        .iter()
                        .map(|(_, choice)| (*choice).clone())
                        .collect();
                    let selected = available
                        .iter()
                        .position(|(original, _)| *original == index)
                        .unwrap_or(usize::MAX);
                    let (picking, selected) = reference_picker(
                        ui,
                        labels,
                        Icon::Transform,
                        &choices,
                        selected,
                        mounts.picking == Some(role),
                    );
                    if picking {
                        pick = Some(role);
                    }
                    if let Some(selected) = selected {
                        choice = Some((role, available[selected].0));
                    }
                }
                if let Some(error) = &form.error {
                    ui.colored_label(theme::WARNING.color(), error);
                }
                if let Some(attach) = &mut attach {
                    alignment = Some(attach.alignment_fields(ui));
                    attachment_review_details(ui, attach.review.as_ref(), Some(&mut details_open));
                    if let Some(error) = &attach.error {
                        ui.colored_label(theme::ERROR.color(), error);
                    }
                }
            });
            cad_task::actions(
                ui,
                "Apply attachment",
                editor.editable()
                    && mounts.picking.is_none()
                    && attach.as_ref().is_some_and(Attach::ready_to_apply),
            )
        },
    );
    if let Some((adjustment, _)) = alignment
        && let Some(attach) = &mut attach
        && attach.update_alignment(editor, adjustment)
    {
        actions.accept = false;
    }
    let escape = !egui::Popup::is_any_open(root.ctx())
        && root.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if actions.cancel || (escape && (attach.is_none() || mounts.picking.is_none())) {
        editor.revision = editor.revision.wrapping_add(1);
        return;
    }
    if actions.accept
        && let Some(attach) = &mut attach
    {
        match attach.commit(editor) {
            Ok(()) => return,
            Err(error) => attach.error = Some(error),
        }
    }
    let mounts = form.mounts.as_mut().unwrap();
    mounts.overlap_details_open = details_open;
    editor.assembly.attach = attach;
    if escape {
        mounts.picking = None;
        form.error = None;
    } else if let Some((role, index)) = choice {
        form.error = choose(editor, &mut form, role, index).err();
        editor.revision = editor.revision.wrapping_add(1);
    } else if let Some(role) = pick {
        mounts.picking = Some(role);
        form.error = None;
    }
    editor.assembly.named = Some(form);
    if alignment.is_some_and(|(_, frame)| frame)
        && let Some(parts) = editor
            .assembly
            .attach
            .as_ref()
            .and_then(|attach| attachment_pair(editor, attach))
    {
        crate::viewport::fit_pair(editor, parts);
    }
}
