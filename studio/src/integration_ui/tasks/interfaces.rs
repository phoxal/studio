//! Definition boundary authoring, separate from ordinary resource repair and Driver setup.
use super::*;

fn section(
    ui: &mut egui::Ui,
    title: &str,
    action: &str,
    enabled: bool,
    detail: &str,
) -> egui::Response {
    let (_, trigger) = egui::containers::Sides::new()
        .height(theme::CONTROL_HEIGHT)
        .spacing(12.)
        .shrink_left()
        .show(
            ui,
            |ui| ui.strong(title),
            |ui| {
                widgets::button::dropdown_action(
                    ui,
                    Icon::Plus,
                    action,
                    widgets::Action::Ordinary,
                    enabled,
                )
            },
        );
    ui.weak(detail);
    trigger
}

fn interface_row(
    ui: &mut egui::Ui,
    id: &ObjectId,
    name: &str,
    detail: &str,
    editable: bool,
) -> bool {
    let (_, remove) = widgets::surface::Surface::Inset
        .show_full(ui, |ui| {
            egui::containers::Sides::new()
                .height(42.)
                .spacing(12.)
                .shrink_left()
                .truncate()
                .show(
                    ui,
                    |ui| {
                        ui.vertical(|ui| {
                            ui.add(egui::Label::new(egui::RichText::new(name).strong()).truncate())
                                .on_hover_text(name);
                            ui.add(egui::Label::new(egui::RichText::new(detail).weak()).truncate())
                                .on_hover_text(detail);
                        });
                    },
                    |ui| {
                        if !editable {
                            return false;
                        }
                        let label = format!("Remove {id}");
                        let response =
                            widgets::button::action(ui, "Remove", widgets::Action::Ordinary, true)
                                .on_hover_text(format!(
                                    "Remove interface {id}. You can undo this change."
                                ));
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label)
                        });
                        response.clicked()
                    },
                )
        })
        .inner;
    remove
}

fn menu_choices(ui: &mut egui::Ui, items: impl FnOnce(&mut egui::Ui)) {
    egui::ScrollArea::vertical()
        .max_height(216.)
        .auto_shrink([false, true])
        .show(ui, items);
}

pub(in crate::integration_ui) fn show(
    ctx: &egui::Context,
    editor: &mut Editor,
    mut form: Form,
    from_resources: bool,
) {
    let Some(integration) = form.document.definition().integration() else {
        editor.fail("Open a System to edit its public interfaces.".into());
        return;
    };
    let mut open = true;
    let mut done = false;
    let mut edit = None;
    let owned = editor.editable();
    let editable = owned && !form.has_draft();
    let owner = &form.document.header().name;
    widgets::dialog::task_window(ctx, format!("Public interfaces · {owner}"))
        .route("integration-editor")
        .open(&mut open)
        .show(ctx, |ui| {
            widgets::dialog::header(ui, Icon::Connect, "Public interfaces", owner);
            widgets::dialog::body(ui, "public-definition-interfaces", |ui| {
                if owned {
                    ui.weak("Changes apply immediately. Use Undo to reverse them.");
                } else {
                    widgets::dialog::notice(
                        ui,
                        widgets::dialog::Tone::Info,
                        "Linked definition",
                        "Open the definition from its Source action to edit its interfaces.",
                    );
                }
                if let Some(error) = &form.error {
                    widgets::dialog::notice(
                        ui,
                        widgets::dialog::Tone::Error,
                        "Interface change could not be applied",
                        error,
                    );
                }

                for (provider, boundaries) in [
                    (false, &integration.requirements),
                    (true, &integration.providers),
                ] {
                    ui.separator();
                    let options = charging_targets(editor, &form.document, provider);
                    let (title, action, detail) = if provider {
                        (
                            "Resources for parent",
                            "Expose resource",
                            if options.is_empty() {
                                "No local resources available to expose."
                            } else {
                                "Make a local resource available to the parent System."
                            },
                        )
                    } else {
                        (
                            "Requirements from parent",
                            "Expose requirement",
                            if options.is_empty() {
                                "No requirements available to expose."
                            } else {
                                "Let the parent System supply a required resource."
                            },
                        )
                    };
                    let trigger =
                        section(ui, title, action, editable && !options.is_empty(), detail);
                    widgets::submenu::popup(&trigger, |ui| {
                        menu_choices(ui, |ui| {
                            for choice in &options {
                                let name = human_choice(editor, &form.document, choice, provider);
                                let label = format!("{name} · Charging storage");
                                if widgets::submenu::command(
                                    ui,
                                    Icon::Battery,
                                    &label,
                                    "",
                                    editable,
                                    &label,
                                ) {
                                    let boundary = ResourceBoundary {
                                        id: unique(&form.document, "charge_storage"),
                                        kind: ResourceKind::ChargingStorage,
                                        target: choice.clone(),
                                    };
                                    edit = Some(if provider {
                                        Edit::SetProvider(boundary)
                                    } else {
                                        Edit::SetRequirement(boundary)
                                    });
                                }
                            }
                        })
                    });
                    for boundary in boundaries
                        .iter()
                        .filter(|boundary| boundary.kind == ResourceKind::ChargingStorage)
                    {
                        let name = options
                            .iter()
                            .find(|target| **target == boundary.target)
                            .map(|c| human_choice(editor, &form.document, c, provider))
                            .unwrap_or_else(|| {
                                format!(
                                    "Unavailable target · {}",
                                    resource_target(&boundary.target)
                                )
                            });
                        let detail = format!("Charging storage · Interface ID: {}", boundary.id);
                        if interface_row(ui, &boundary.id, &name, &detail, editable) {
                            edit = Some(Edit::Remove(boundary.id.clone()));
                        }
                    }
                }

                ui.separator();
                widgets::dialog::disclosure(
                    ui,
                    "Allocation diagnostics",
                    ui.id().with("allocation-diagnostics"),
                    false,
                    |ui| {
                        if let Some(root) = &editor.resolved {
                            allocation_summary(ui, editor, &Plan::resolve(root, step(editor)));
                        }
                    },
                );
            });
            done = widgets::dialog::Footer {
                accept: "",
                enabled: false,
                dismiss: if from_resources {
                    "Back to Resources"
                } else {
                    "Done"
                },
                remove: None,
            }
            .show(ui)
            .dismiss;
        });
    if let Some(edit) = edit {
        apply(editor, &mut form, &[edit]);
        refit_task_window(ctx);
    }
    if open && done && from_resources {
        form.task = Task::Overview;
        form.error = None;
        editor.integration.form = Some(form);
        refit_task_window(ctx);
    } else if open && !done {
        editor.integration.form = Some(form);
    }
}
