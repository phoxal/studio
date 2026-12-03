//! Supply diagnostics are views of the existing resource Plan, not another allocation owner.
use super::*;
use crate::resources::Origin;

pub(in crate::integration_ui) fn is_computing(document: &SourceDocument, id: &ObjectId) -> bool {
    matches!(document.definition(),Definition::Assembly(c) if c.computing.iter().any(|v| &v.id==id))
}
fn kib(bytes: u64) -> String {
    if bytes.is_multiple_of(1024) {
        (bytes / 1024).to_string()
    } else {
        crate::ui::quantity::compact(bytes as f64 / 1024., 3)
    }
}
fn driver_name(editor: &Editor, scope: &[phoxal::model::identity::InstanceId]) -> String {
    if scope.is_empty()
        && let Some(root) = &editor.resolved
    {
        return root.root().header().name.clone();
    }
    scope_name(editor, scope)
}
pub(in crate::integration_ui) enum ComputingNavigation {
    Power(Issue),
    DriverLimits(crate::resources::Scope),
    SystemHost(crate::resources::Scope),
}

pub(in crate::integration_ui) fn computing_usage(
    ui: &mut egui::Ui,
    editor: &Editor,
    id: &ObjectId,
    allow_navigation: bool,
    performance_open: &mut bool,
) -> Option<ComputingNavigation> {
    let Some(root) = editor.resolved.as_ref() else {
        return None;
    };
    let plan = Plan::resolve(root, step(editor));
    let origin = Origin {
        scope: editor.occurrence.clone(),
        capability: id.clone(),
    };
    let Some(computing) = plan.computing.get(&origin) else {
        return None;
    };
    // An unsupported model needs its actual profile field first, not speculative capacity.
    let Ok(profile) = crate::resources::virtual_profile(&computing.profile) else {
        return None;
    };
    let drivers = plan
        .drivers
        .iter()
        .filter(|d| plan.execution.get(&d.scope) == Some(&origin))
        .collect::<Vec<_>>();
    if drivers.is_empty() {
        ui.weak("No Drivers are assigned to this Computing capability.");
        return None;
    }
    let mut selected = None;
    let system_owned = system_owns_execution(editor, &origin.scope);
    let count = drivers.len();
    if let Some(memory) = plan.used_memory.get(&origin) {
        if profile.memory_bytes >= *memory {
            ui.label(format!(
                "{} KiB memory available",
                kib(profile.memory_bytes - memory)
            ));
        } else {
            ui.colored_label(
                theme::WARNING.color(),
                format!(
                    "{} KiB over the memory limit.",
                    kib(memory - profile.memory_bytes)
                ),
            );
        }
    } else {
        ui.colored_label(
            theme::WARNING.color(),
            "Reserved memory exceeds the representable allocation budget.",
        );
    }
    if let Some(issue) = plan.issues.iter().find(|issue| {
        issue.scope == origin.scope
            && matches!(&issue.kind, IssueKind::ComputingPower(capability) if capability == id)
    }) {
        ui.colored_label(
            theme::WARNING.color(),
            "Needs available power before Driver startup.",
        );
        if ui
            .add_enabled(
                allow_navigation,
                egui::Button::new("Review Computing power…"),
            )
            .clicked()
        {
            selected = Some(ComputingNavigation::Power(issue.clone()));
        }
    }
    ui.add_space(8.);
    ui.strong(format!("Assigned Drivers · {count}"));
    if system_owned
        && widgets::action(
            ui,
            "Review System Host…",
            widgets::Action::Ordinary,
            allow_navigation,
        )
        .clicked()
    {
        selected = Some(ComputingNavigation::SystemHost(origin.scope.clone()));
    }
    for driver in &drivers {
        let name = driver_name(editor, &driver.scope);
        ui.push_id(&driver.scope, |ui| {
            widgets::surface::Surface::Inset.show_full(ui, |ui| {
                ui.label(format!("{name} · {} KiB", kib(driver.configuration.memory_bytes)));
                let fuel = driver.configuration.fuel_per_callback;
                if fuel == 0 || fuel > profile.maximum_callback_fuel || i32::try_from(fuel).is_err() {
                    ui.colored_label(theme::WARNING.color(), format!(
                        "Callback fuel must be 1–{} instructions for this model.",
                        profile.maximum_callback_fuel
                    ));
                }
                ui.horizontal_wrapped(|ui| {
                    if widgets::action(ui, "Driver limits…", widgets::Action::Ordinary, allow_navigation)
                        .on_hover_text(format!("Open memory, callback period and fuel settings for {name}. Changes to a shared Driver affect every occurrence."))
                        .clicked()
                    {
                        selected = Some(ComputingNavigation::DriverLimits(driver.scope.clone()));
                    }
                });
            });
        });
    }
    if count > profile.maximum_drivers || count > profile.maximum_callbacks_per_tick {
        ui.colored_label(
            theme::WARNING.color(),
            "Too many Drivers for this Computing model.",
        );
    }
    let reserved_fuel = drivers.iter().try_fold(0u64, |sum, driver| {
        sum.checked_add(driver.configuration.fuel_per_callback)
    });
    if reserved_fuel.is_none_or(|fuel| fuel > profile.maximum_tick_fuel) {
        ui.colored_label(
            theme::WARNING.color(),
            "Assigned Drivers exceed the available work per physics step.",
        );
    }
    widgets::dialog::tracked_disclosure(
        ui,
        "Performance details",
        egui::Id::new("computing-performance"),
        performance_open,
        |ui| {
            if let Some(memory) = plan.used_memory.get(&origin) {
                let text = format!(
                    "{} / {} KiB reserved",
                    kib(*memory),
                    profile.memory_bytes / 1024
                );
                if *memory > profile.memory_bytes {
                    ui.colored_label(theme::WARNING.color(), text);
                    ui.weak(format!(
                        "{} KiB over the memory limit.",
                        kib(*memory - profile.memory_bytes)
                    ));
                } else {
                    ui.label(text);
                }
            } else {
                ui.colored_label(
                    theme::WARNING.color(),
                    "Reserved memory exceeds the representable allocation budget.",
                );
            }
            ui.weak("Includes 256 KiB shared application overhead.");
            let text = format!(
                "Drivers {count}/{} · Co-due callbacks {count}/{}",
                profile.maximum_drivers, profile.maximum_callbacks_per_tick
            );
            if count > profile.maximum_drivers || count > profile.maximum_callbacks_per_tick {
                ui.colored_label(theme::WARNING.color(), text);
            } else {
                ui.label(text);
            }
            if let Some(fuel) = reserved_fuel {
                let text = format!("Fuel {fuel}/{} per boundary", profile.maximum_tick_fuel);
                if fuel > profile.maximum_tick_fuel {
                    ui.colored_label(theme::WARNING.color(), text);
                } else {
                    ui.weak(text);
                }
            } else {
                ui.colored_label(
                    theme::WARNING.color(),
                    "Callback fuel exceeds the representable allocation budget.",
                );
            }

            for driver in &drivers {
                let name = driver_name(editor, &driver.scope);
                let period =
                    crate::ui::quantity::compact(driver.configuration.tick_ns as f64 / 1e6, 2);
                ui.label(format!(
                    "{name} · {period} ms callback period · {} instructions per callback",
                    driver.configuration.fuel_per_callback
                ));
            }
        },
    );
    if !allow_navigation {
        ui.weak("Finish the model draft or reopen this task before navigating.");
    }
    selected
}
