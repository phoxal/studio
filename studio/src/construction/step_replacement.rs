use crate::{
    app::Editor,
    assets,
    assets::replacement::{self, Replacement},
    preparation::Job,
    source::Solid,
    ui::{theme, widgets},
};
use bevy_egui::egui;
use phoxal::model::identity::SourceDigest;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

pub(super) enum Task {
    Pick(Job<Option<PathBuf>>),
    Prepare(Job<Box<Replacement>>),
    Review(Box<Replacement>),
}

pub(super) enum Action {
    Wait,
    Back,
    Apply,
}

impl Task {
    pub(super) fn start() -> Self {
        Self::Pick(crate::dialogs::pick_file(
            "Replace Solid geometry",
            "STEP model",
            &["step", "stp"],
        ))
    }

    pub(super) fn poll(
        self,
        editor: &Editor,
        source: &Path,
        old: &Solid,
    ) -> Result<Option<Self>, String> {
        Ok(match self {
            Self::Pick(mut job) => match job.poll() {
                Some(Ok(Some(input))) => {
                    let source = source.to_path_buf();
                    let document = editor.document().ok_or("The Solid owner was closed")?;
                    let original = assets::key(&source, &old.geometry)
                        .and_then(|key| editor.assets.ready.get(&key))
                        .cloned();
                    let id = old.id.clone();
                    Some(Self::Prepare(Job::spawn(move |cancel| {
                        replacement::prepare(
                            &source,
                            &document,
                            &id,
                            &input,
                            original.as_deref(),
                            &cancel,
                        )
                        .map(Box::new)
                    })))
                }
                Some(Ok(None)) => None,
                Some(Err(error)) => return Err(error),
                None => Some(Self::Pick(job)),
            },
            Self::Prepare(mut job) => match job.poll() {
                Some(Ok(proposal)) => Some(Self::Review(proposal)),
                Some(Err(error)) => return Err(error),
                None => Some(Self::Prepare(job)),
            },
            Self::Review(proposal) => Some(Self::Review(proposal)),
        })
    }

    pub(super) fn show(&self, ui: &mut egui::Ui, can_apply: bool) -> Action {
        ui.heading("Replace geometry");
        let mut action = Action::Wait;
        if let Self::Review(proposal) = self {
            let review = &proposal.review;
            let mm = |v: [f64; 3]| {
                v.map(|n| crate::ui::quantity::compact(n * 1000., 3))
                    .join(" × ")
            };
            ui.weak(review.frame);
            egui::Grid::new("step-replacement-review").show(ui, |ui| {
                if let Some(bounds) = &review.original {
                    ui.label("Current size");
                    ui.label(format!("{} mm", mm(bounds.size_m)));
                    ui.end_row();
                    ui.label("Current bounds start");
                    ui.label(format!("{} mm", mm(bounds.lower_m)));
                    ui.end_row();
                }
                ui.label("Replacement size");
                ui.label(format!("{} mm", mm(review.replacement.size_m)));
                ui.end_row();
                ui.label("Replacement bounds start");
                ui.label(format!("{} mm", mm(review.replacement.lower_m)));
                ui.end_row();
            });
            if !review.removed_features.is_empty() {
                ui.colored_label(
                    theme::WARNING.color(),
                    "This STEP becomes the new base and replaces the current feature history.",
                );
            }
            if review.collider_changes {
                ui.weak("Collision will use the rebuilt convex hull.");
            }
            if review.manual_mass_review {
                ui.weak("Your manual mass and inertia stay in place and require review.");
            }
            if review.changed {
                ui.weak(
                    "Inspect Attachment fit in the containing System for contact and interference.",
                );
            } else {
                ui.weak("This STEP is already the current CAD base.");
            }
            if !can_apply {
                ui.colored_label(
                    theme::WARNING.color(),
                    "Source changed. Reopen the Solid to review it again.",
                );
            }
        } else {
            ui.spinner();
            ui.weak("Checking the STEP geometry…");
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        let ready = matches!(self, Self::Review(proposal) if proposal.review.changed);
        ui.horizontal(|ui| {
            if widgets::action(ui, "Replace", widgets::Action::Primary, can_apply && ready)
                .clicked()
            {
                action = Action::Apply;
            }
            if widgets::action(ui, "Back", widgets::Action::Ordinary, true).clicked() {
                action = Action::Back;
            }
        });
        action
    }
}

pub(super) fn apply(
    editor: &mut Editor,
    owner: &Path,
    revision: SourceDigest,
    proposal: &Replacement,
) -> Result<(), String> {
    let document = editor.document().ok_or("The Solid owner was closed")?;
    if editor.active.as_deref() != Some(owner)
        || document.digest() != revision
        || !editor.editable()
    {
        return Err("The source changed. Reopen the Solid to review it again.".into());
    }
    let edit = proposal.edit();
    replacement::validate_document(&document.apply(&edit).map_err(|error| error.to_string())?)?;
    editor.verify_write_owner()?;
    let session = editor
        .session
        .as_ref()
        .ok_or("The Solid owner was closed")?;
    if let Some(draft) = &mut editor.design_draft {
        let (relative, bytes) = proposal.input();
        let directory = owner.parent().ok_or("The Component has no directory.")?;
        draft
            .assets
            .publish(owner, &session.package, &directory.join(relative), bytes)?;
    } else {
        proposal.publish_for_undo(owner, &session.package)?;
    }
    editor
        .apply_to_checked(owner, &[edit], replacement::validate_document)?
        .map_or(Ok(()), Err)
}
