//! Target-specific progress, diagnostics and the retained simulation application.
use super::{
    AttemptStatus, BuildCommand, BuildScope, OUTPUT_ROUTE, RustStatus, Selection, artifact_status,
    cancel, progress, show_failure,
};
use crate::{
    app::Editor,
    powered::{ArtifactProvenance, build::standalone},
    ui::{
        icons::Icon,
        theme,
        widgets::{dialog, inspector::readout},
    },
};
use bevy_egui::egui;

pub(crate) fn open_output(editor: &mut Editor) {
    editor.software_check.build.output =
        BuildScope::current(editor).map(|(system, _)| Selection::current(editor, system));
}

pub(crate) fn close_output(editor: &mut Editor) {
    editor.software_check.build.output = None;
}

pub(crate) fn show_output(ctx: &egui::Context, editor: &mut Editor) {
    if editor.software_check.build.output.is_none() {
        return;
    }
    let Some((system, source)) = BuildScope::current(editor) else {
        close_output(editor);
        return;
    };
    let selection = Selection::current(editor, system);
    if editor.software_check.build.output.as_ref() != Some(&selection) {
        close_output(editor);
        return;
    }
    let freshness = artifact_status(ctx, editor, &selection, source);
    let command = BuildCommand::for_target(editor, selection.target);
    let state = &editor.software_check.build;
    let attempt = state.attempt(&selection);
    let attempts = state.result(&selection);
    let last = attempts.and_then(|attempts| attempts.last_success.as_ref());
    let failure = attempts.and_then(|attempts| attempts.failure());
    let code = failure
        .filter(|_| matches!(attempt, AttemptStatus::Failed))
        .and_then(|failure| failure.compiler.as_ref())
        .and_then(crate::powered::BuildFailure::editable_source)
        .cloned();
    let name = editor
        .document()
        .expect("the selected System is open")
        .header()
        .name
        .clone();
    let mut open = true;
    let mut actions = dialog::FooterResponse::default();
    dialog::task_window(ctx, "Build Output")
        .id(egui::Id::new(OUTPUT_ROUTE))
        .route(OUTPUT_ROUTE)
        .open(&mut open)
        .show(ctx, |ui| {
            let pending = matches!(
                attempt,
                AttemptStatus::Building(_) | AttemptStatus::Canceling
            );
            let busy_key = ui.id().with("build-output-busy");
            let was_pending = ui.data_mut(|data| {
                let previous = data.get_temp::<bool>(busy_key).unwrap_or(false);
                data.insert_temp(busy_key, pending);
                previous
            });
            if was_pending
                && matches!(attempt, AttemptStatus::Succeeded | AttemptStatus::Failed)
                && dialog::is_native(ui.ctx())
                && ui.ctx().viewport_rect().height() < 380.
            {
                dialog::refit(ui.ctx());
            }
            let context = format!("Simulation · {}", selection.target.label());
            dialog::header(ui, Icon::Hardware, &name, &context);
            // This window's minimum width keeps all actions in one footer row.
            crate::ui::modal::body_reserving(ui, OUTPUT_ROUTE, 72., |ui| {
                match attempt {
                    AttemptStatus::Idle => dialog::notice(
                        ui,
                        dialog::Tone::Info,
                        "Not built",
                        "Build this System to create its simulation application.",
                    ),
                    AttemptStatus::Building(_) | AttemptStatus::Canceling => progress(ui, attempt),
                    AttemptStatus::Canceled => {
                        dialog::notice(ui, dialog::Tone::Info, "Build canceled", "")
                    }
                    AttemptStatus::Failed => {
                        if let Some(failure) = failure {
                            show_failure(ui, failure);
                        }
                    }
                    AttemptStatus::Succeeded => {}
                }
                if let Some(success) = last {
                    let current_attempt = matches!(attempt, AttemptStatus::Succeeded);
                    if !current_attempt {
                        ui.add_space(theme::GAP);
                        ui.separator();
                        ui.add_space(theme::GAP);
                    }
                    let title = if current_attempt {
                        "Built application"
                    } else {
                        "Previous successful build"
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(title);
                        if let Some(status) = freshness {
                            let tone = match status {
                                RustStatus::Verified => theme::SUCCESS,
                                RustStatus::Outdated => theme::WARNING,
                                RustStatus::Checking => theme::SECONDARY,
                            };
                            ui.colored_label(tone.color(), status.artifact_label());
                        }
                    });
                    if current_attempt {
                        artifact_details(ui, &success.capture);
                    } else {
                        dialog::disclosure(
                            ui,
                            "Artifact details",
                            ui.id().with("retained-artifact"),
                            false,
                            |ui| artifact_details(ui, &success.capture),
                        );
                    }
                }
                if !pending && let Some(note) = command.notice() {
                    ui.weak(note);
                }
            });
            // A current success needs no prominent duplicate build action.
            let launch = !pending
                && (freshness != Some(RustStatus::Verified)
                    || !matches!(attempt, AttemptStatus::Succeeded));
            let can_launch = launch && command.blocked.is_none();
            let secondary = if matches!(attempt, AttemptStatus::Building(_)) {
                Some(dialog::Secondary {
                    label: "Cancel Build",
                    enabled: true,
                })
            } else if code.is_some() {
                Some(dialog::Secondary {
                    label: command.label(attempt),
                    enabled: can_launch,
                })
            } else {
                None
            };
            actions = dialog::Footer {
                accept: if code.is_some() {
                    "Open Code…"
                } else if launch {
                    command.label(attempt)
                } else {
                    ""
                },
                enabled: code.is_some() || can_launch,
                dismiss: "Close",
                remove: None,
            }
            .show_with_secondary(ui, secondary);
        });
    if !open || actions.dismiss {
        close_output(editor);
    } else if actions.accept
        && let Some(package) = code.as_ref()
    {
        if let Err(error) = crate::code_editor::open(editor, &package.source, &package.manifest) {
            editor.fail(error);
        }
    } else if actions.accept || actions.secondary && code.is_some() {
        command.launch(editor, selection);
    } else if actions.secondary && matches!(attempt, AttemptStatus::Building(_)) {
        cancel(editor, &selection);
    }
}

fn artifact_details(ui: &mut egui::Ui, capture: &standalone::Capture) {
    readout(ui, "System Host", &capture.host.to_string(), "");
    let ArtifactProvenance {
        profile,
        rust_target,
    } = capture.artifact.provenance;
    readout(ui, "Build profile", profile, "");
    readout(ui, "Rust target", rust_target, "");
    readout(
        ui,
        "Simulation step",
        &(capture.step_ns as f64 / 1_000_000.).to_string(),
        "ms",
    );
    readout(
        ui,
        "Executable size",
        &crate::ui::quantity::file_size(capture.artifact.executable_size as u64),
        "",
    );
}
