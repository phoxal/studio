//! Build Output for the simulation preparation owned by the current Scene or Scenario.
use super::*;
use crate::powered::build::DiagnosticOrigin;

pub(crate) fn available(editor: &Editor) -> bool {
    scene_visible(editor)
        && !crate::scenario_ui::visual_active(editor)
        && editor
            .session
            .as_ref()
            .is_some_and(|session| editor.run.preparation_source.as_ref() == Some(&session.entry))
        && (editor.run.preparing
            || editor.run.build_failure.is_some()
            || editor.run.error.is_some()
            || captured_applications(editor).is_some())
}

pub(crate) fn open(editor: &mut Editor) {
    if available(editor) {
        editor.run.build_result_open = true;
    }
}

fn captured_applications(editor: &Editor) -> Option<&crate::run::Prepared> {
    let capture = editor.run.state.prepared.as_deref()?;
    let session = editor.session.as_ref()?;
    (capture.root.entry == session.entry && !capture.powered.hosts.is_empty()).then_some(capture)
}

fn location(diagnostic: &crate::powered::CompilerDiagnostic, file: &std::path::Path) -> String {
    let relative = match &diagnostic.origin {
        DiagnosticOrigin::Authored(code) => code
            .manifest
            .parent()
            .and_then(|package| file.strip_prefix(package).ok())
            .unwrap_or(file),
        _ => file,
    };
    if diagnostic.line == 0 {
        return relative.display().to_string();
    }
    format!(
        "{}:{}:{}",
        relative.display(),
        diagnostic.line,
        diagnostic.column
    )
}
pub(super) fn show(ctx: &egui::Context, editor: &mut Editor) {
    if !editor.run.build_result_open {
        return;
    }
    if let Some(failure) = editor.run.build_failure.clone() {
        show_failure(ctx, editor, &failure);
    } else if available(editor) {
        show_summary(ctx, editor);
    } else {
        editor.run.build_result_open = false;
    }
}

fn show_summary(ctx: &egui::Context, editor: &mut Editor) {
    let run = &editor.run;
    let capture = captured_applications(editor);
    let active = editor.document();
    let name = active
        .as_ref()
        .map_or("Simulation", |doc| &doc.header().name);
    let context = if run.preparing {
        "Preparing simulation"
    } else if run.error.is_some() {
        "Simulation preparation"
    } else {
        "Captured simulation applications"
    };
    let mut open = true;
    let mut dismiss = false;
    widgets::dialog::task_window(ctx, "Build Output")
        .route("build-result")
        .open(&mut open)
        .show(ctx, |ui| {
            widgets::dialog::header(ui, Icon::Play, name, context);
            widgets::dialog::body(ui, "simulation-build-output", |ui| {
                if run.preparing {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(run.preparation_status());
                    });
                } else if let Some(error) = &run.error {
                    widgets::dialog::notice(
                        ui,
                        widgets::dialog::Tone::Error,
                        "Simulation preparation failed",
                        error,
                    );
                } else if let Some(capture) = capture {
                    for (origin, artifact) in &capture.powered.hosts {
                        ui.group(|ui| {
                            ui.strong(resource_name(capture, origin));
                            super::execution::captured_application(ui, origin, artifact);
                        });
                    }
                    ui.add_space(8.);
                }
            });
            dismiss = widgets::dialog::Footer {
                accept: "",
                enabled: false,
                dismiss: "Close",
                remove: None,
            }
            .show(ui)
            .dismiss;
        });
    editor.run.build_result_open = open && !dismiss;
}

fn show_failure(ctx: &egui::Context, editor: &mut Editor, failure: &crate::powered::BuildFailure) {
    let mut open = true;
    let mut close = false;
    let mut actions = widgets::dialog::FooterResponse::default();
    let registry_unavailable = failure.diagnostics.is_empty()
        && failure
            .output
            .contains("Cannot acquire locked dependencies in Linux:")
        && crate::powered::build::registry_lookup_failed(&failure.output);
    let target = failure.editable_source();
    let draft = editor.edit_in_progress() || editor.has_editor_draft();
    let scene = editor.document().is_some_and(|d| d.kind().is_world())
        && editor
            .session
            .as_ref()
            .is_some_and(|s| Some(&s.entry) == editor.run.preparation_source.as_ref());
    let code_first = scene && target.is_some();
    let recovery_label = if scene {
        "Retry build"
    } else {
        "Return to Scene to retry"
    };
    let can_recover = !scene || (!draft && !editor.run.preparing);
    let secondary = if code_first {
        Some(widgets::dialog::Secondary {
            label: recovery_label,
            enabled: can_recover,
        })
    } else {
        target.map(|_| widgets::dialog::Secondary {
            label: "Open Code…",
            enabled: true,
        })
    };
    widgets::dialog::task_window(ctx, "Build Output")
        .route("build-result")
        .open(&mut open)
        .show(ctx, |ui| {
            let document = editor.document();
            let owner = document
                .as_ref()
                .map_or("Scene preparation", |doc| &doc.header().name);
            widgets::dialog::header(ui, Icon::Error, "Run build failed", owner);
            let reserve = if ui.available_width() < 420. {
                88.
            } else {
                48.
            };
            widgets::dialog::body_with_footer(ui, "driver-build-result", reserve, |ui| {
                if let Some(error) = editor
                    .run
                    .error
                    .as_ref()
                    .filter(|error| *error != &failure.output)
                {
                    widgets::dialog::notice(
                        ui,
                        widgets::dialog::Tone::Error,
                        "Latest preparation failed",
                        error,
                    );
                    ui.weak("Earlier compiler diagnostics");
                }
                if registry_unavailable {
                    widgets::dialog::notice(
                        ui,
                        widgets::dialog::Tone::Error,
                        "Cargo registry unavailable",
                        "Check your internet connection, then retry the build.",
                    );
                } else if failure.diagnostics.is_empty() {
                    ui.label("Cargo could not prepare the Run. Review its output below.");
                }
                for diagnostic in failure.diagnostics.iter().take(4) {
                    ui.colored_label(theme::ERROR.color(), &diagnostic.message);
                    if let DiagnosticOrigin::Authored(source) = &diagnostic.origin {
                        ui.weak(&source.label);
                    }
                    if let Some(file) = &diagnostic.file {
                        ui.monospace(location(diagnostic, file))
                            .on_hover_text(file.display().to_string());
                    }
                    ui.add_space(4.);
                }
                if failure.diagnostics.len() > 4 {
                    ui.weak(format!(
                        "{} additional errors in compiler output.",
                        failure.diagnostics.len() - 4
                    ));
                }
                if failure.truncated {
                    ui.colored_label(
                        theme::WARNING.color(),
                        "Some diagnostics exceed the compiler output limit.",
                    );
                }
                if draft {
                    ui.colored_label(
                        theme::WARNING.color(),
                        "Apply or cancel the editor draft before retrying.",
                    );
                } else if editor.run.preparing {
                    ui.weak(format!(
                        "{} · showing earlier diagnostics",
                        editor.run.preparation_status()
                    ));
                } else if editor.run.state.mode == Mode::Paused {
                    widgets::dialog::notice(
                        ui,
                        widgets::dialog::Tone::Info,
                        "Previous Run is still paused",
                        "Its simulation time and observations are preserved.",
                    );
                } else if editor.run.state.mode == Mode::Running {
                    ui.weak("The previous Run is still running.");
                } else if editor.run.state.observation.is_some() {
                    ui.weak("Previous observations are available for inspection.");
                } else if !failure.diagnostics.is_empty() {
                    ui.weak("Fix the reported source errors, then retry.");
                }
                widgets::diagnostics::disclosure(ui, "Compiler output", &failure.output);
                if ui
                    .button(crate::workbench::show_console_label(editor))
                    .clicked()
                {
                    crate::workbench::open_console(editor);
                    close = true;
                }
                ui.collapsing("Build context", |ui| {
                    ui.label(format!("Computing: {}", failure.host));
                    for driver in &failure.drivers {
                        ui.strong(&driver.name);
                        ui.monospace(driver.source.display().to_string());
                        ui.monospace(driver.manifest.display().to_string());
                    }
                });
                ui.add_space(12.);
            });
            actions = widgets::dialog::Footer {
                accept: if code_first {
                    "Open Code…"
                } else {
                    recovery_label
                },
                enabled: code_first || can_recover,
                dismiss: "Close",
                remove: None,
            }
            .show_with_secondary(ui, secondary);
        });
    editor.run.build_result_open = open && !close && !actions.dismiss;
    let show_code = if code_first {
        actions.accept
    } else {
        actions.secondary
    };
    let recover = if code_first {
        actions.secondary
    } else {
        actions.accept
    };
    if show_code
        && let Some(target) = target
        && let Err(error) = crate::code_editor::open(editor, &target.source, &target.manifest)
    {
        editor.fail(error);
    }
    if recover {
        if !scene {
            editor.request(crate::app::Intent::ReturnToScene);
        } else if let Err(error) = start(editor, crate::powered::HostMode::LinuxVm) {
            editor.fail(error);
        }
    }
}
