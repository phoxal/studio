//! Attach two child bodies in their existing world poses.
use super::{
    Attach, Endpoint, attachment_at_current_pose, attachment_bodies, attachment_pair,
    attachment_review_details, body_endpoint,
    placement_contact::{BodyRole, body_picker},
};
use crate::{
    app::Editor,
    assembly::Address,
    construction::tool_panel,
    ui::{theme, widgets},
};
use bevy_egui::egui;
use phoxal::model::identity::ObjectId;

const TITLE: &str = "Attach in place";
const SAME_OCCURRENCE: &str = "Choose bodies on different Component occurrences.";

pub(super) struct Draft {
    parent: Option<Endpoint>,
    attached: Option<Endpoint>,
    picking: Option<BodyRole>,
    review: Option<Attach>,
    error: Option<String>,
    overlap_details_open: bool,
}

impl Draft {
    fn new() -> Self {
        Self {
            parent: None,
            attached: None,
            picking: Some(BodyRole::Parent),
            review: None,
            error: None,
            overlap_details_open: false,
        }
    }

    fn reference(&self, role: BodyRole) -> &Option<Endpoint> {
        match role {
            BodyRole::Parent => &self.parent,
            BodyRole::Attached => &self.attached,
        }
    }

    fn eligible(&self, role: BodyRole, candidate: &Endpoint) -> bool {
        let other = match role {
            BodyRole::Parent => &self.attached,
            BodyRole::Attached => &self.parent,
        };
        candidate.child().is_some()
            && other
                .as_ref()
                .is_none_or(|other| other.child() != candidate.child())
    }

    fn choose(&mut self, editor: &Editor, role: BodyRole, choice: Endpoint) {
        if !self.eligible(role, &choice) {
            self.error = Some(if choice.child().is_none() {
                "Choose a body on a Component occurrence.".into()
            } else {
                SAME_OCCURRENCE.into()
            });
            return;
        }
        let pair = match role {
            BodyRole::Parent => Some(&choice).zip(self.attached.as_ref()),
            BodyRole::Attached => self.parent.as_ref().zip(Some(&choice)),
        };
        if let Some((parent, attached)) = pair {
            match attachment_at_current_pose(editor, parent.clone(), attached.clone()) {
                Ok(mut review) => {
                    review.collide = self
                        .review
                        .as_ref()
                        .is_some_and(|previous| previous.collide);
                    self.review = Some(review);
                }
                Err(error) => {
                    self.error = Some(error);
                    return;
                }
            }
        }
        match role {
            BodyRole::Parent => self.parent = Some(choice),
            BodyRole::Attached => self.attached = Some(choice),
        }
        self.picking = if self.parent.is_none() {
            Some(BodyRole::Parent)
        } else if self.attached.is_none() {
            Some(BodyRole::Attached)
        } else {
            None
        };
        self.error = None;
    }
}

pub(super) fn begin(editor: &mut Editor) {
    let mut draft = Draft::new();
    let [parent, attached] = crate::construction::preselected_attachment_bodies(editor);
    for (role, address) in [(BodyRole::Parent, parent), (BodyRole::Attached, attached)] {
        if let Some(endpoint) =
            address.and_then(|address| body_endpoint(&editor.occurrence, address))
        {
            draft.choose(editor, role, endpoint);
        }
    }
    editor.assembly.current_attachment = Some(draft);
    editor.revision = editor.revision.wrapping_add(1);
}

pub(crate) fn active(editor: &Editor) -> bool {
    editor.assembly.current_attachment.is_some()
}

pub(super) fn highlight(editor: &Editor, address: &Address) -> Option<bool> {
    let draft = editor.assembly.current_attachment.as_ref()?;
    let path = address.scope.strip_prefix(editor.occurrence.as_slice())?;
    Some([&draft.parent, &draft.attached].into_iter().flatten().any(|endpoint| {
        matches!(endpoint, Endpoint::Body { path: selected, solid } if selected == path && solid == &address.object)
    }))
}

pub(crate) fn occurrence_selected(editor: &Editor, id: &ObjectId) -> Option<bool> {
    let draft = editor.assembly.current_attachment.as_ref()?;
    Some(
        [&draft.parent, &draft.attached]
            .into_iter()
            .flatten()
            .any(|endpoint| {
                endpoint
                    .child()
                    .is_some_and(|child| child.as_str() == id.as_str())
            }),
    )
}

pub(crate) fn viewport_input(editor: &mut Editor, response: &egui::Response, allowed: bool) {
    let Some(draft) = editor.assembly.current_attachment.as_ref() else {
        return;
    };
    let Some(role) = draft.picking else {
        return;
    };
    if !allowed || response.dragged() || response.ctx.input(|input| input.modifiers.alt) {
        return;
    }
    let pointer = response.hover_pos().or(response.interact_pointer_pos());
    let candidate = pointer
        .and_then(|point| crate::viewport::surface(editor, point))
        .and_then(|hit| body_endpoint(&editor.occurrence, &hit.body));
    if let Some(candidate) = candidate {
        if draft.eligible(role, &candidate) {
            response.ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if response.clicked() {
            let mut draft = editor
                .assembly
                .current_attachment
                .take()
                .expect("active attachment task");
            draft.choose(editor, role, candidate);
            editor.revision = editor.revision.wrapping_add(1);
            editor.assembly.current_attachment = Some(draft);
        }
    }
}

pub(crate) fn task(root: &mut egui::Ui, editor: &mut Editor) {
    let mut draft = editor
        .assembly
        .current_attachment
        .take()
        .expect("active attachment task");
    if let Some(review) = &mut draft.review {
        review.poll_review(editor);
    }
    let mut pick = None;
    let mut choice = None;
    let mut frame = false;
    let bodies = attachment_bodies(editor);
    let actions = tool_panel::panel(root, TITLE, tool_panel::Context::None, "Attach", |ui| {
        tool_panel::body(ui, |ui| {
            for role in [BodyRole::Parent, BodyRole::Attached] {
                let choices: Vec<_> = bodies
                    .iter()
                    .filter(|(_, endpoint)| draft.eligible(role, endpoint))
                    .cloned()
                    .collect();
                let selected = choices
                    .iter()
                    .position(|(_, endpoint)| draft.reference(role).as_ref() == Some(endpoint));
                let (picking, from_list) = body_picker(
                    ui,
                    role,
                    &choices,
                    selected.unwrap_or(usize::MAX),
                    draft.picking,
                );
                if picking {
                    pick = Some(role);
                }
                if let Some(index) = from_list {
                    choice = Some((role, choices[index].1.clone()));
                }
            }
            if let Some(error) = &draft.error {
                ui.colored_label(theme::WARNING.color(), error);
            }
            if let Some(review) = &mut draft.review {
                if draft.picking.is_none() {
                    attachment_review_details(
                        ui,
                        review.review.as_ref(),
                        Some(&mut draft.overlap_details_open),
                    );
                }
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut review.collide, "Keep contact")
                        .on_hover_text("Keep contact between attached bodies.");
                    frame =
                        widgets::button::action(ui, "Frame parts", widgets::Action::Ordinary, true)
                            .on_hover_text("Frame both selected bodies in the viewport.")
                            .clicked();
                });
            }
        });
        tool_panel::actions(
            ui,
            "Apply attachment",
            draft.picking.is_none()
                && editor.editable()
                && draft
                    .review
                    .as_ref()
                    .is_some_and(|review| review.review.is_some()),
        )
    });
    let escape = !egui::Popup::is_any_open(root.ctx())
        && root.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if actions.cancel || (escape && (draft.review.is_none() || draft.picking.is_none())) {
        editor.revision = editor.revision.wrapping_add(1);
        return;
    }
    if escape {
        draft.picking = None;
        draft.error = None;
    } else if let Some((role, endpoint)) = choice {
        draft.choose(editor, role, endpoint);
        editor.revision = editor.revision.wrapping_add(1);
    } else if let Some(role) = pick {
        draft.picking = Some(role);
        draft.error = None;
    } else if frame {
        if let Some(parts) = draft
            .review
            .as_ref()
            .and_then(|review| attachment_pair(editor, review))
        {
            crate::viewport::fit_pair(editor, parts);
        }
    } else if actions.accept {
        let review = draft
            .review
            .as_ref()
            .expect("accepted attachment has a review");
        match review.commit(editor) {
            Ok(()) => return,
            Err(error) => draft.error = Some(error),
        }
    }
    editor.assembly.current_attachment = Some(draft);
}
