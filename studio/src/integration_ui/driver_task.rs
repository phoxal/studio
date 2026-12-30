//! Presentation and drafts for an integrated Component's Driver. Source transactions stay in integration_ui.
use super::*;
use crate::ui::icons::Icon;

#[derive(Default)]
pub(super) struct View {
    pub confirm_delete: bool,
    section: usize,
}

pub(crate) fn delete_prompt(editor: &mut Editor) {
    if open_task(editor, Task::Driver) {
        editor
            .integration
            .form
            .as_mut()
            .unwrap()
            .driver_view
            .confirm_delete = true;
    }
}

pub(crate) fn cancel_delete(editor: &mut Editor) {
    if let Some(form) = &mut editor.integration.form {
        form.driver_view.confirm_delete = false;
        form.error = None;
    }
}

fn heading(ui: &mut egui::Ui, editor: &mut Editor, form: &mut Form) -> bool {
    widgets::dialog::header(
        ui,
        Icon::Driver,
        &form.document.header().name,
        "Driver configuration",
    );
    let mut opened = false;
    ui.horizontal(|ui| {
        if form.driver_view.section != 1 {
            crate::driver_check::label(ui, editor);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let checking = crate::driver_check::checking(editor);
            let (label, help) = if checking {
                (
                    "Cancel check",
                    "Cancel the check and keep its previous result.",
                )
            } else if editor.editable() && crate::driver_check::needs_setup() {
                (
                    "Set up and check",
                    "Download the verified build image (617 MB) and check the saved Driver.",
                )
            } else {
                (
                    "Check now",
                    "Check the saved Driver in the managed build environment.",
                )
            };
            let ready = editor.editable() && !form.has_draft() && !editor.dirty();
            if widgets::button::icon_action(
                ui,
                Icon::Check,
                label,
                widgets::Action::Ordinary,
                checking || ready,
            )
            .on_hover_text(help)
            .on_disabled_hover_text(
                "Save any changes in the owning Component before checking its Driver.",
            )
            .clicked()
            {
                if checking {
                    crate::driver_check::cancel(editor);
                } else {
                    form.error = crate::driver_check::start(editor).err();
                    if form.error.is_none() {
                        form.driver_view.section = 1;
                    }
                }
            }
            let launching = crate::code_editor::launching(editor);
            let label = if launching {
                "Opening…"
            } else {
                "Open Code…"
            };
            if widgets::button::icon_action(
                ui,
                Icon::FileCode,
                label,
                widgets::Action::Primary,
                !launching && !form.has_draft(),
            )
            .on_hover_text("Open the Driver in your external editor.")
            .clicked()
            {
                form.error = open_driver(editor).err();
                opened = form.error.is_none();
            }
        });
    });
    opened
}
fn limits(ui: &mut egui::Ui, form: &mut Form, editable: bool) {
    let title = widgets::form::help_heading(
        ui,
        "Execution limits",
        "Callback period controls how often tick runs. Memory budget reserves Host capacity. Callback fuel bounds work per callback. Saved changes apply to the next Scene capture, never an existing Run.",
    );
    if form.focus_driver_limits {
        title.scroll_to_me_animation(Some(egui::Align::Min), egui::style::ScrollAnimation::none());
    }
    ui.add_enabled_ui(editable, |ui| {
        form.driver_limits_valid = ui
            .push_id(form.integer_scope, |ui| {
                let period = ui.scope(|ui| {
                    widgets::integer::edit_scaled::<1_000_000>(
                        ui,
                        "Callback period",
                        "ms",
                        &mut form.driver.tick_ns,
                        |v| *v > 0,
                    )
                });
                period
                    .response
                    .on_hover_text("Simulated time between Driver callbacks.");
                let memory = ui.scope(|ui| {
                    widgets::integer::edit_scaled::<1024>(
                        ui,
                        "Memory budget",
                        "KiB",
                        &mut form.driver.memory_bytes,
                        |v| *v > 0,
                    )
                });
                memory
                    .response
                    .on_hover_text("Memory reserved for this Driver on its Host.");
                let fuel = ui.scope(|ui| {
                    widgets::integer::edit(
                        ui,
                        "Callback fuel",
                        "instructions",
                        &mut form.driver.fuel_per_callback,
                        |v| *v > 0 && i32::try_from(*v).is_ok(),
                    )
                });
                fuel.response.on_hover_text(
                    "Instruction limit per callback for simulated compute and energy use.",
                );
                period.inner && memory.inner && fuel.inner
            })
            .inner;
    });
}
fn checks(ui: &mut egui::Ui, editor: &Editor, form: &mut Form) {
    let report = crate::driver_check::report(editor);
    let checking = crate::driver_check::checking(editor);
    {
        if form.driver_view.section == 1 {
            if checking {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(crate::driver_check::setup_stage(editor).map_or(
                        "Checking saved code…".into(),
                        crate::linux_setup::Stage::label,
                    ));
                });
            }
            if let Some(report) = &report {
                let stale = report.stale || checking;
                ui.colored_label(
                    if stale {
                        theme::SECONDARY.color()
                    } else if report.passed {
                        theme::SUCCESS.color()
                    } else {
                        theme::ERROR.color()
                    },
                    format!(
                        "{}{}",
                        if stale {
                            "Previous check · "
                        } else {
                            "Last check · "
                        },
                        if report.passed { "Passed" } else { "Failed" }
                    ),
                );
                let seconds = report.age.as_secs();
                ui.weak(if seconds < 5 {
                    "Finished just now".into()
                } else if seconds < 60 {
                    format!("Finished {seconds} seconds ago")
                } else {
                    format!(
                        "Finished {} {} ago",
                        seconds / 60,
                        if seconds < 120 { "minute" } else { "minutes" }
                    )
                });
                if report.stale {
                    ui.label(
                        "Files changed since this result. It does not describe the current code.",
                    );
                } else if report.passed {
                    ui.weak("Checked in the managed build environment.");
                } else {
                    let summary = report
                        .output
                        .lines()
                        .find(|s| s.trim_start().starts_with("error"))
                        .or_else(|| report.output.lines().find(|line| !line.trim().is_empty()))
                        .unwrap_or("Review Compiler output for details.");
                    ui.label(summary);
                }
                if report
                    .output
                    .lines()
                    .any(|s| s.trim_start().starts_with("warning"))
                {
                    ui.colored_label(
                        theme::WARNING.color(),
                        "Warnings are retained in Compiler output.",
                    );
                }
            } else if !checking {
                ui.strong("Not checked yet");
                ui.label(if !editor.editable() {
                    "Open the owning definition to check this linked Driver."
                } else if crate::driver_check::needs_setup() {
                    "Set up the build environment to check this Driver. Setup downloads a verified image (617 MB)."
                } else {
                    "Studio checks saved changes automatically when the build environment is ready."
                });
            }
        } else {
            let output = report.as_ref().map(|r| r.output);
            ui.horizontal(|ui| {
                ui.weak(if checking {
                    "Previous output · checking current files"
                } else if report.as_ref().is_some_and(|r| r.stale) {
                    "Previous output · files have changed"
                } else {
                    "Latest completed check"
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::button::icon_action(
                        ui,
                        Icon::Duplicate,
                        "Copy output",
                        widgets::Action::Ordinary,
                        output.is_some(),
                    )
                    .clicked()
                        && let Some(output) = output
                    {
                        ui.ctx().copy_text(output.into());
                    }
                });
            });
            if let Some(output) = output {
                widgets::diagnostics::show(ui, output);
            } else {
                ui.weak(if checking {
                    "Compiler output appears when this check finishes."
                } else {
                    "Run a check to see compiler output."
                });
            }
        }
    }
}
fn deletion(ctx: &egui::Context, editor: &mut Editor, form: &mut Form) -> bool {
    let mut delete = false;
    let response = widgets::dialog::child(
        ctx,
        "driver-delete",
        "Delete Driver?",
        "driver-editor",
        |ui| {
            ui.style_mut()
                .text_styles
                .insert(egui::TextStyle::Body, egui::FontId::proportional(15.));
            widgets::dialog::header(
                ui,
                Icon::Delete,
                "Delete Driver?",
                &form.document.header().name,
            );
            widgets::dialog::body(ui, "driver-removal-review", |ui| {
                ui.label("Remove the Driver declaration. Its Rust files stay on disk.");
                if form.has_draft() {
                    ui.colored_label(theme::WARNING.color(),"Unapplied configuration changes will be discarded only if you confirm deletion.");
                }
                if let Some(error) = &form.error {
                    ui.colored_label(theme::ERROR.color(), error);
                }
            });
            let actions = widgets::dialog::Footer {
                accept: "",
                enabled: false,
                dismiss: "Cancel",
                remove: Some(widgets::dialog::Removal {
                    label: "Delete Driver",
                    enabled: editor.editable(),
                    help: "Undo restores the Driver declaration.",
                }),
            }
            .show(ui);
            delete = actions.remove;
            if actions.dismiss {
                form.driver_view.confirm_delete = false;
                form.error = None;
            }
        },
    );
    if response.should_close() {
        form.driver_view.confirm_delete = false;
        form.error = None;
    }
    delete
}
pub(super) fn show(ctx: &egui::Context, editor: &mut Editor, mut form: Form) {
    if !can_own_driver(&form.document) {
        return;
    }
    let mut open = true;
    let mut close = false;
    let mut save = false;
    let mut open_source = false;
    let editable = editor.editable();
    let title = format!("{} · Driver", form.document.header().name);
    widgets::dialog::task_window(ctx, title)
        .route("driver-editor")
        .open(&mut open)
        .show(ctx, |ui| {
            let styles = &mut ui.style_mut().text_styles;
            styles.insert(egui::TextStyle::Body, egui::FontId::proportional(15.));
            styles.insert(egui::TextStyle::Button, crate::ui::typography::semibold(15.));
            ui.spacing_mut().item_spacing.y = 8.;
            ui.spacing_mut().interact_size.y = 36.;
            ui.add_enabled_ui(!form.driver_view.confirm_delete, |ui| {
                close |= heading(ui, editor, &mut form);
                widgets::tabs::select(
                    ui,
                    form.integer_scope.with("driver-section"),
                    &mut form.driver_view.section,
                    &["Execution", "Check summary", "Compiler output"],
                );
                let body = ["driver-execution", "driver-check-summary", "driver-compiler-output"]
                    [form.driver_view.section];
                widgets::dialog::body_with_footer(ui, body, 48., |ui| {
                    if !editable {
                        ui.weak("Linked definition · read only");
                        open_source = widgets::button::icon_action(
                            ui,
                            Icon::FileCode,
                            "Open owning definition…",
                            widgets::Action::Ordinary,
                            true,
                        )
                        .clicked();
                    }
                    if let Some(error) = &form.error {
                        let message = egui::RichText::new(error).color(theme::ERROR.color());
                        ui.add(egui::Label::new(message).wrap());
                    }
                    if form.driver_view.section == 0 {
                        ui.add_space(8.);
                        limits(ui, &mut form, editable);
                        let parameters = editor.software_metadata.get(&form.source)
                            .is_some_and(|metadata| metadata.configuration.is_some())
                            || form.driver.configuration.is_some();
                        if parameters {
                            ui.add_space(12.);
                            ui.add_enabled_ui(editable, |ui| {
                                configuration_fields(ui, editor, &mut form);
                            });
                        }
                    } else {
                        checks(ui, editor, &mut form);
                    }
                });
                if !ui.is_sizing_pass() && !ctx.will_discard() {
                    form.focus_driver_limits = false;
                }
                let footer = widgets::dialog::Footer {
                    accept: "Save",
                    enabled: editable && form.driver_limits_valid && form.fields.all_valid(),
                    dismiss: "Cancel",
                    remove: Some(widgets::dialog::Removal {
                        label: "Delete Driver…",
                        enabled: editable,
                        help: "Review removal in a separate confirmation window. Cargo files are kept.",
                    }),
                };
                let actions = ui.push_id("driver-save-actions", |ui| footer.show(ui)).inner;
                save = actions.accept;
                close |= actions.dismiss;
                if actions.remove {
                    form.driver_view.confirm_delete = true;
                }
            });
        });
    let delete = form.driver_view.confirm_delete && deletion(ctx, editor, &mut form);
    if open_source {
        match editor.open_independent_source(form.source.clone()) {
            Ok(()) => open_current(editor, None, true),
            Err(error) => {
                editor.integration.form = Some(form);
                editor.fail(error);
            }
        }
        return;
    }
    if save {
        let edits = if form.driver != form.original_driver {
            vec![Edit::SetDriver(Some(form.driver.clone()))]
        } else {
            vec![]
        };
        if apply(editor, &mut form, &edits) {
            form.fields = Fields::default();
            match editor.save() {
                Ok(()) => close = true,
                Err(error) => form.error = Some(error),
            }
        }
    }
    if delete && apply(editor, &mut form, &[Edit::SetDriver(None)]) {
        form.fields = Fields::default();
        match editor.save() {
            Ok(()) => close = true,
            Err(error) => form.error = Some(error),
        }
    }
    if open && !close {
        editor.integration.form = Some(form);
    }
}

fn configuration_fields(ui: &mut egui::Ui, editor: &Editor, form: &mut Form) {
    let driver = &mut form.driver;
    ui.strong("Rust parameters");
    let metadata = editor.software_metadata.get(&form.source);
    let current = metadata.is_some_and(|metadata| {
        metadata.revision == *form.document.digest().as_bytes()
            && editor
                .document()
                .is_some_and(|d| d.digest() == form.revision)
            && !editor.run.code_out_of_date
            && editor.run.state.prepared.as_ref().is_some_and(|prepared| {
                prepared
                    .powered
                    .driver_slots()
                    .any(|s| s.driver.source == form.source && &s.metadata == metadata)
            })
    });
    if current {
        ui.weak("Rust metadata from the current captured Run. Changes affect authored source and require Play changes.");
    } else if metadata.is_some() {
        ui.weak("Last captured configuration. Start a simulation or choose Play changes to validate edits.");
    }
    let Some(metadata) = metadata else {
        ui.weak("Rust configuration is discovered during the first Scene capture.");
        if driver.configuration.is_some()
            && ui
                .add_enabled(editor.editable(), egui::Button::new("Use Rust defaults"))
                .clicked()
        {
            driver.configuration = None;
        }
        return;
    };
    let Some(description) = &metadata.configuration else {
        ui.label("The last compiled Driver declares no configurable fields.");
        if driver.configuration.is_some()
            && ui
                .add_enabled(
                    editor.editable(),
                    egui::Button::new("Remove obsolete configuration"),
                )
                .clicked()
        {
            driver.configuration = None;
        }
        return;
    };
    ui.strong(
        description
            .id
            .rsplit("::")
            .next()
            .unwrap_or(&description.id),
    );
    let selected = driver.configuration.as_ref();
    let resolved = description.resolve(
        selected.map_or(description.id.as_str(), |s| s.type_id.as_str()),
        selected.map_or(&[], |s| s.values.as_slice()),
    );
    if let Err(error) = &resolved {
        ui.colored_label(theme::WARNING.color(),format!("Authored values do not match this Rust description: {error:?}. Review the values or use Rust defaults."));
    }
    let can_review = selected.is_none_or(|s| s.type_id == description.id);
    let mut values = Vec::new();
    form.fields.valid = true;
    if can_review {
        for field in &description.fields {
            let value = selected
                .and_then(|s| {
                    s.values
                        .iter()
                        .find(|v| v.name == field.name && v.unit == field.unit)
                })
                .map_or(field.default, |v| v.value);
            let key = format!("configuration.{}.{}", description.id, field.name);
            let value = form.fields.number(
                ui,
                &key,
                &field.name.replace('_', " "),
                value,
                (field.unit.as_str(), 1.),
                false,
            );
            form.fields.valid &= value.is_finite() && (field.min..=field.max).contains(&value);
            ui.weak(format!(
                "{}..{} {} · Rust default {}",
                field.min, field.max, field.unit, field.default
            ));
            values.push(ConfigurationValue {
                name: field.name.clone(),
                value,
                unit: field.unit.clone(),
            });
        }
        if form.fields.has_changes() && form.fields.valid {
            driver.configuration = Some(DriverConfiguration {
                type_id: description.id.clone(),
                values,
            });
            return;
        }
    }
    if selected.is_some()
        && ui
            .add_enabled(editor.editable(), egui::Button::new("Use Rust defaults"))
            .clicked()
    {
        driver.configuration = None;
        form.fields = Fields::default();
    }
}
