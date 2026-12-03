//! Review an exact replacement for one existing System occurrence before applying it.

use crate::{
    app::Editor,
    preparation::Job,
    source::{Kind, SourceDocument},
    studio_session::{
        ComponentReplacementRequest, ReviewedComponentReplacement, review_component_replacement,
    },
    ui::{theme, widgets},
};
use bevy_egui::egui;
use phoxal::model::identity::{InstanceId, SourceDigest};
use std::{path::PathBuf, sync::Arc};

pub(super) struct Draft {
    entry: PathBuf,
    owner: PathBuf,
    owner_document: Arc<SourceDocument>,
    owner_revision: SourceDigest,
    scope: Vec<InstanceId>,
    id: InstanceId,
    current_name: String,
    target_name: String,
    review: Review,
}

enum Review {
    Checking(Job<ReviewedComponentReplacement>),
    Ready(Box<ReviewedComponentReplacement>),
    Blocked(String),
}

impl Draft {
    fn current(&self, editor: &Editor) -> bool {
        editor.editable()
            && editor.active.as_ref() == Some(&self.owner)
            && editor.occurrence == self.scope
            && editor
                .session
                .as_ref()
                .is_some_and(|session| session.entry == self.entry)
            && editor
                .document()
                .is_some_and(|document| Arc::ptr_eq(&document, &self.owner_document))
    }

    fn poll(&mut self, editor: &Editor) {
        if !self.current(editor) {
            self.review = Review::Blocked(
                "The destination changed. Cancel and choose the replacement again.".into(),
            );
            return;
        }
        if let Review::Checking(job) = &mut self.review
            && let Some(result) = job.poll()
        {
            self.review = match result {
                Ok(reviewed) => Review::Ready(Box::new(reviewed)),
                Err(error) => Review::Blocked(error),
            };
        }
    }
}

pub(super) fn begin(
    editor: &mut Editor,
    request: ComponentReplacementRequest,
    current_name: String,
    target_name: String,
) -> Result<(), String> {
    let document = editor
        .document()
        .filter(|document| {
            document.kind() == Kind::System
                && document.digest() == request.owner_revision
                && document
                    .definition()
                    .children()
                    .iter()
                    .any(|include| include.id == request.id)
        })
        .filter(|_| editor.editable() && editor.active.as_ref() == Some(&request.owner))
        .ok_or("The destination changed. Choose the Component again.")?;
    editor.verify_write_owner()?;
    let session = editor.session.clone().ok_or("The Project closed.")?;
    let entry = session.entry.clone();
    let owner = request.owner.clone();
    let owner_revision = request.owner_revision;
    let id = request.id.clone();
    let job = Job::spawn(move |cancel| review_component_replacement(session, request, &cancel));
    crate::workbench::restore_work_area_for_panel(editor, "assembly-editor");
    editor.assembly.replacement = Some(Draft {
        entry,
        owner,
        owner_document: document,
        owner_revision,
        scope: editor.occurrence.clone(),
        id,
        current_name,
        target_name,
        review: Review::Checking(job),
    });
    editor.revision = editor.revision.wrapping_add(1);
    Ok(())
}

pub(super) fn show(ctx: &egui::Context, editor: &mut Editor) {
    let Some(mut draft) = editor.assembly.replacement.take() else {
        return;
    };
    draft.poll(editor);
    let mut open = true;
    let mut actions = widgets::dialog::FooterResponse::default();
    widgets::dialog::object_editor(ctx, "Replace Component")
        .route("assembly-editor")
        .id(egui::Id::new((
            "replace-component",
            &draft.owner,
            &draft.id,
        )))
        .open(&mut open)
        .show(ctx, |ui| {
            widgets::dialog::body_with_footer(ui, "replacement-review", 48., |ui| {
                widgets::form::row(ui, "Current Component", "", |ui, _| {
                    ui.strong(&draft.current_name);
                });
                widgets::form::row(ui, "Replacement Component", "", |ui, _| {
                    ui.strong(&draft.target_name);
                });
                match &draft.review {
                    Review::Checking(_) => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Checking replacement…");
                        });
                    }
                    Review::Ready(review) => {
                        ui.label("Placement and Mount connections checked.");
                        if review.software_checked {
                            ui.label("The replacement compiled with the System's typed connections for its virtual Host.");
                        }
                        if !review.measurements.is_empty() {
                            ui.add_space(12.);
                            ui.strong("Design-linked settings after replacement");
                            let (unit, factor) = crate::construction::length_display(editor);
                            for measurement in &review.measurements {
                                let name =
                                    format!("{} · {}", measurement.program, measurement.name);
                                let value = crate::ui::quantity::compact(
                                    measurement.metres / factor,
                                    editor.preferences.decimals,
                                );
                                widgets::form::control_row(ui, &name, |ui, _| {
                                    ui.label(format!("{value} {unit}"));
                                });
                            }
                        }
                    }
                    Review::Blocked(error) => {
                        ui.colored_label(theme::ERROR.color(), error);
                    }
                }
            });
            actions = widgets::dialog::Footer {
                accept: "Apply",
                enabled: matches!(draft.review, Review::Ready(_)),
                dismiss: "Cancel",
                remove: None,
            }
            .show(ui);
        });
    if !open || actions.dismiss {
        editor.revision = editor.revision.wrapping_add(1);
        return;
    }
    if actions.accept {
        let current = draft.current(editor)
            && editor
                .document()
                .is_some_and(|document| document.digest() == draft.owner_revision);
        if let Review::Ready(reviewed) = draft.review {
            let result = if current {
                reviewed.apply(editor)
            } else {
                Err("The destination changed. Cancel and choose the replacement again.".into())
            };
            match result {
                Ok(()) => return,
                Err(error) => draft.review = Review::Blocked(error),
            }
        }
    }
    editor.assembly.replacement = Some(draft);
}

pub(super) fn cancel(editor: &mut Editor) -> bool {
    if editor.assembly.replacement.take().is_none() {
        return false;
    }
    editor.revision = editor.revision.wrapping_add(1);
    true
}
