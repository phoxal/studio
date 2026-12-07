use super::*;
use crate::ui::icons::Icon;

#[derive(Clone)]
pub(super) enum ReturnTo {
    Workbench,
    Resources,
}

impl ReturnTo {
    fn dismiss_label(&self) -> &'static str {
        match self {
            Self::Resources => "Back to Resources",
            Self::Workbench => "Done",
        }
    }
}

#[derive(Clone)]
pub(super) struct BatterySetup {
    battery: Battery,
    previous: Power,
    return_to: ReturnTo,
}

fn return_from_battery(form: &mut Form, setup: BatterySetup, added: bool) {
    let Definition::Assembly(system) = form.document.definition() else {
        return;
    };
    form.task = Task::Power {
        original: system.power.clone(),
        draft: if added {
            system.power.clone()
        } else {
            setup.previous
        },
        return_to: setup.return_to,
    };
    form.fields = Fields::default();
    form.error = None;
}

pub(super) fn dismiss_battery_setup(editor: &mut Editor) -> bool {
    let Some(form) = &mut editor.integration.form else {
        return false;
    };
    let Task::AddBattery(setup) = &form.task else {
        return false;
    };
    return_from_battery(form, *setup.clone(), false);
    true
}

pub(super) fn show_battery_setup(ctx: &egui::Context, editor: &mut Editor, mut form: Form) {
    let Task::AddBattery(mut setup) = std::mem::replace(&mut form.task, Task::Overview) else {
        return;
    };
    let mut open = true;
    let mut actions = widgets::dialog::FooterResponse::default();
    let editable = editor.editable();
    let was_valid = form.fields.valid && form.fields.all_valid();
    widgets::dialog::task_window(ctx, "Add Battery")
        .route("integration-editor")
        .open(&mut open)
        .show(ctx, |ui| {
            widgets::dialog::header(
                ui,
                Icon::Battery,
                "Add Battery",
                &form.document.header().name,
            );
            widgets::dialog::body(ui, "new-power-battery", |ui| {
                ui.weak("The new battery will power this Component.");
                ui.add_enabled_ui(editable, |ui| {
                    features::battery_fields(ui, &mut form.fields, &mut setup.battery);
                });
                if let Some(error) = &form.error {
                    ui.colored_label(theme::ERROR.color(), error);
                }
            });
            actions = widgets::dialog::Footer {
                accept: "Add and use Battery",
                enabled: editable && form.fields.valid && form.fields.all_valid(),
                dismiss: "Cancel",
                remove: None,
            }
            .show(ui);
        });
    let added = actions.accept
        && apply(
            editor,
            &mut form,
            &[
                Edit::SetBattery(setup.battery.clone()),
                Edit::SetPower(Power {
                    source: PowerSource::Battery(setup.battery.id.clone()),
                }),
            ],
        );
    if added || actions.dismiss || !open {
        return_from_battery(&mut form, *setup, added);
        tasks::refit_task_window(ctx);
    } else {
        form.task = Task::AddBattery(setup);
        if actions.accept || was_valid != (form.fields.valid && form.fields.all_valid()) {
            tasks::refit_task_window(ctx);
        }
    }
    editor.integration.form = Some(form);
}

pub(super) fn open(editor: &mut Editor) {
    open_task_with_return(editor, ReturnTo::Workbench);
}

pub(super) fn open_from_resources(editor: &mut Editor) {
    open_task_with_return(editor, ReturnTo::Resources);
}

fn open_task_with_return(editor: &mut Editor, return_to: ReturnTo) {
    let Some(document) = editor.document() else {
        return;
    };
    let Definition::Assembly(system) = document.definition() else {
        return;
    };
    open_task(
        editor,
        Task::Power {
            original: system.power.clone(),
            draft: system.power.clone(),
            return_to,
        },
    );
}

fn show_system(
    ctx: &egui::Context,
    editor: &mut Editor,
    mut form: Form,
    scope: &[phoxal::model::identity::InstanceId],
) {
    use crate::resources::IssueKind;

    let Task::Power { return_to, .. } = &form.task else {
        return;
    };
    let plan = editor
        .resolved
        .as_ref()
        .map(|root| crate::resources::Plan::resolve(root, tasks::step(editor)));
    let supply = plan.as_ref().and_then(|plan| plan.system_power.get(scope));
    let conflict = plan.as_ref().and_then(|plan| {
        plan.issues.iter().find(|issue| {
            issue.scope.as_slice() == scope && issue.kind == IssueKind::PowerSelection
        })
    });
    let setup_issue = plan.as_ref().and_then(|plan| {
        plan.issues.iter().find(|issue| {
            issue.scope.starts_with(scope)
                && issue.scope.as_slice() != scope
                && matches!(
                    issue.kind,
                    IssueKind::PowerSelection
                        | IssueKind::PhysicalPower
                        | IssueKind::ComputingPower(_)
                )
        })
    });
    let external = plan
        .as_ref()
        .is_some_and(|plan| plan.external_power.contains(scope));
    let supply_label = supply
        .map(|origin| tasks::resource_origin_name(editor, origin))
        .unwrap_or_else(|| {
            if conflict.is_some() {
                "Supply needs review"
            } else if external {
                "External simulation power"
            } else if plan.is_some() {
                "No modeled Battery"
            } else {
                "Supply unavailable"
            }
            .into()
        });
    let mut open = true;
    let mut done = false;
    let mut chosen = None;
    let mut browse = false;
    let system_name = tasks::scope_name(editor, scope);
    widgets::dialog::task_window(ctx, "Power")
        .route("integration-editor")
        .open(&mut open)
        .show(ctx, |ui| {
            widgets::dialog::header(ui, Icon::Battery, &system_name, "Automatic System supply");
            widgets::dialog::body(ui, "system-power", |ui| {
                widgets::surface::Surface::Inset.show_full(ui, |ui| {
                    widgets::inspector::readout(ui, "Current supply", &supply_label, "");
                });
                if let Some(issue) = conflict {
                    widgets::dialog::notice(
                        ui,
                        widgets::dialog::Tone::Warning,
                        "Review Battery capabilities",
                        &issue.message,
                    );
                    if let Some(plan) = &plan {
                        for origin in plan
                            .batteries
                            .keys()
                            .filter(|origin| origin.scope.starts_with(scope))
                        {
                            let name = tasks::resource_origin_name(editor, origin);
                            if ui
                                .button(format!("Open {name}…"))
                                .on_hover_text(origin.to_string())
                                .clicked()
                            {
                                chosen = Some(origin.clone());
                            }
                        }
                    }
                } else if let Some(supply) = supply {
                    ui.weak("The System uses this Battery automatically.");
                    if ui.button("Open Battery capability…").clicked() {
                        chosen = Some(supply.clone());
                    }
                } else if plan.is_some() {
                    if let Some(issue) = setup_issue {
                        widgets::dialog::notice(
                            ui,
                            widgets::dialog::Tone::Warning,
                            "Review power setup",
                            &issue.message,
                        );
                    }
                    if external {
                        ui.weak("Add one Battery Component to model storage and discharge.");
                    }
                    if form.document.kind() == Kind::System && editor.editable() {
                        browse = widgets::button::icon_action(
                            ui,
                            Icon::Folder,
                            "Use Component from Library…",
                            widgets::Action::Ordinary,
                            true,
                        )
                        .clicked();
                    }
                }
                if let Some(error) = &form.error {
                    ui.colored_label(theme::ERROR.color(), error);
                }
            });
            done = widgets::dialog::Footer {
                accept: "",
                enabled: false,
                dismiss: return_to.dismiss_label(),
                remove: None,
            }
            .show(ui)
            .dismiss;
        });
    if !open {
        return;
    }
    if let Some(origin) = chosen {
        match enter_scope(editor, &origin.scope) {
            Ok(()) => open_feature(editor, origin.capability),
            Err(error) => editor.fail(error),
        }
    } else if browse {
        crate::library_ui::open(editor, crate::library_ui::Mode::AddComponent);
    } else if !done {
        editor.integration.form = Some(form);
    } else if matches!(return_to, ReturnTo::Resources) {
        form.task = Task::Overview;
        editor.integration.form = Some(form);
        tasks::refit_task_window(ctx);
    }
}

pub(super) fn show(ctx: &egui::Context, editor: &mut Editor, mut form: Form) {
    let system = editor
        .resolved
        .as_ref()
        .and_then(|root| root.system_owner(&editor.occurrence))
        .map(|owner| owner.path.instances.clone());
    if system.is_some() || form.document.kind() == Kind::System {
        let scope = system.unwrap_or_else(|| editor.occurrence.clone());
        show_system(ctx, editor, form, &scope);
        return;
    }
    let Task::Power {
        original,
        draft,
        return_to,
    } = &mut form.task
    else {
        return;
    };
    let Definition::Assembly(system) = form.document.definition() else {
        return;
    };
    let integrated = !form.document.is_composite_component();
    let plan = editor
        .resolved
        .as_ref()
        .map(|root| crate::resources::Plan::resolve(root, tasks::step(editor)));
    let current_supply = plan
        .as_ref()
        .and_then(|plan| plan.system_power.get(&editor.occurrence))
        .map(|supply| tasks::resource_origin_name(editor, supply));
    let mut options = vec![
        (PowerSource::Automatic, "Automatic".into()),
        (PowerSource::Inherit, "No local supply".into()),
    ];
    for battery in &system.batteries {
        options.push((
            PowerSource::Battery(battery.id.clone()),
            crate::ui::object_summary::label(&form.document, &battery.id),
        ));
    }
    let candidates = system.batteries.len();
    let mut open = true;
    let mut accepted = false;
    let mut dismissed = false;
    let editable = integrated && editor.editable();
    let mut supply_changed = false;
    let mut add_battery = false;
    widgets::dialog::task_window(ctx, "Power")
        .route("integration-editor")
        .open(&mut open)
        .show(ctx, |ui| {
            widgets::dialog::header(
                ui,
                Icon::Battery,
                &form.document.header().name,
                "Power supply",
            );
            widgets::dialog::body(ui, "component-power", |ui| {
                if candidates > 1 && draft.source == PowerSource::Automatic {
                    widgets::dialog::notice(
                        ui,
                        widgets::dialog::Tone::Warning,
                        "Choose a primary battery",
                        "Automatic selection needs a single supply.",
                    );
                }
                widgets::surface::Surface::Inset.show_full(ui, |ui| {
                    widgets::inspector::readout(
                        ui,
                        "Current supply",
                        current_supply.as_deref().unwrap_or("No battery"),
                        "",
                    );
                });
                if !integrated {
                    ui.weak("Open an integrated Component to configure its local Battery.");
                    return;
                }
                ui.add_enabled_ui(editable, |ui| {
                    let selected = options
                        .iter()
                        .find(|(source, _)| source == &draft.source)
                        .map_or("Unavailable supply", |(_, name)| name.as_str());
                    let before = draft.source.clone();
                    widgets::form::choice(ui, "power-source", "Power source", selected, |ui| {
                        for (source, name) in &options {
                            widgets::form::menu_choice(ui, &mut draft.source, source.clone(), name);
                        }
                    });
                    supply_changed = before != draft.source;
                });
                match draft.source {
                    PowerSource::Automatic if candidates <= 1 => {
                        ui.weak("Automatic uses the local Battery when one is present.");
                    }
                    PowerSource::Inherit => {
                        ui.weak("This Component uses power only when installed in a System.");
                    }
                    _ => {}
                }
                if editable && candidates == 0 && current_supply.is_none() {
                    add_battery = widgets::button::icon_action(
                        ui,
                        Icon::Plus,
                        "Add Battery…",
                        widgets::Action::Primary,
                        true,
                    )
                    .clicked();
                }
            });
            if let Some(error) = &form.error {
                ui.colored_label(theme::ERROR.color(), error);
            }
            let changed = draft != original;
            let actions = widgets::dialog::Footer {
                accept: if changed { "Apply" } else { "" },
                enabled: editable
                    && changed
                    && options.iter().any(|(source, _)| source == &draft.source),
                dismiss: if changed {
                    "Cancel"
                } else {
                    return_to.dismiss_label()
                },
                remove: None,
            }
            .show(ui);
            accepted = actions.accept;
            dismissed = actions.dismiss;
        });
    if open && add_battery {
        form.task = Task::AddBattery(Box::new(BatterySetup {
            battery: features::default_battery(&form.document, None),
            previous: draft.clone(),
            return_to: return_to.clone(),
        }));
        form.error = None;
        editor.integration.form = Some(form);
        tasks::refit_task_window(ctx);
        return;
    }
    let edits = [Edit::SetPower(draft.clone())];
    let applied = accepted && apply(editor, &mut form, &edits);
    if open && !dismissed && !applied {
        editor.integration.form = Some(form);
        if supply_changed {
            tasks::refit_task_window(ctx);
        }
    } else if open {
        match form.task {
            Task::Power {
                return_to: ReturnTo::Resources,
                ..
            } => {
                form.task = Task::Overview;
                editor.integration.form = Some(form);
            }
            _ => return,
        }
        tasks::refit_task_window(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::DocumentSession;
    use crate::ui_qualification::{context, frame_size};
    use phoxal::model::identity::{DefinitionUid, InstanceId};

    #[test]
    fn adding_a_supply_preserves_power_on_cancel_and_commits_one_source_edit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("component.xml");
        std::fs::write(&path, format!(
            r#"<component schema="1" uid="{}" name="Supply Setup"><power inherit="true"/></component>"#,
            DefinitionUid::from_bytes([214; 16]).unwrap()
        )).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(path).unwrap());
        let before = editor.document().unwrap().digest();
        let ctx = context();
        let frame =
            |editor: &mut Editor, events| frame_size(&ctx, editor, events, egui::vec2(1280., 800.));
        let click = |editor: &mut Editor, label: &str| {
            frame(editor, vec![]);
            let controls = ctx
                .data(|data| {
                    data.get_temp::<std::collections::BTreeMap<String, u64>>(egui::Id::new(
                        "control-test-widget-ids",
                    ))
                })
                .unwrap();
            frame(
                editor,
                vec![egui::Event::AccessKitActionRequest(
                    egui::accesskit::ActionRequest {
                        action: egui::accesskit::Action::Click,
                        target_tree: egui::accesskit::TreeId::ROOT,
                        target_node: egui::accesskit::NodeId(controls[label]),
                        data: None,
                    },
                )],
            );
        };
        open_from_resources(&mut editor);
        let Task::Power { draft, .. } = &mut editor.integration.form.as_mut().unwrap().task else {
            panic!()
        };
        draft.source = PowerSource::Automatic;
        click(&mut editor, "Add Battery…");
        assert!(has_draft(&editor));
        crate::workbench::cancel_native_dialog(&mut editor, "integration-editor");
        assert!(matches!(
            &editor.integration.form.as_ref().unwrap().task,
            Task::Power { original, draft, return_to: ReturnTo::Resources }
                if original.source == PowerSource::Inherit && draft.source == PowerSource::Automatic
        ));
        assert_eq!(editor.document().unwrap().digest(), before);

        click(&mut editor, "Add Battery…");
        let Task::AddBattery(setup) = &mut editor.integration.form.as_mut().unwrap().task else {
            panic!()
        };
        setup.battery.voltage = 0.;
        assert!(
            frame(&mut editor, vec![])
                .contains_key("Capacity, maximum output, and voltage must be above zero.")
        );
        click(&mut editor, "Add and use Battery");
        assert_eq!(editor.document().unwrap().digest(), before);
        click(&mut editor, "Cancel");

        click(&mut editor, "Add Battery…");
        click(&mut editor, "Add and use Battery");
        let document = editor.document().unwrap();
        let Definition::Assembly(system) = document.definition() else {
            panic!()
        };
        let [battery] = system.batteries.as_slice() else {
            panic!("Add one battery")
        };
        assert!(battery.body.is_none());
        assert_eq!(
            system.power.source,
            PowerSource::Battery(battery.id.clone())
        );
        assert!(matches!(
            &editor.integration.form.as_ref().unwrap().task,
            Task::Power { original, draft, return_to: ReturnTo::Resources } if original == draft
        ));
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), before);
    }

    #[test]
    fn installed_components_show_system_supply_without_selection_controls() {
        let dir = tempfile::tempdir().unwrap();
        let uid = |id| DefinitionUid::from_bytes([id; 16]).unwrap();
        let child = dir.path().join("chassis.xml");
        std::fs::write(&child, format!(
            r#"<component schema="1" uid="{}" name="Chassis"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/><power inherit="true"/></component>"#,
            uid(211)
        )).unwrap();
        std::fs::write(dir.path().join("pack.xml"), format!(
            r#"<component schema="1" uid="{}" name="Supply Pack"><battery id="cell" label="Main pack" capacity_j="100" initial_j="100" max_w="60" voltage="12"/></component>"#,
            uid(210)
        )).unwrap();
        let parent = dir.path().join("system.xml");
        std::fs::write(&parent, format!(
            r#"<system schema="1" uid="{}" name="Power Bench"><include id="pack" label="Supply Pack" path="pack.xml" ownership="owned"/><include id="chassis" path="chassis.xml" ownership="owned"/></system>"#,
            uid(212)
        )).unwrap();
        let scene = dir.path().join("scene.xml");
        std::fs::write(&scene, format!(
            r#"<scene schema="1" uid="{}" name="Power Scene"><include id="chassis" path="chassis.xml" ownership="owned"/><include id="bench" path="system.xml" ownership="owned" position="1 0 0"/></scene>"#,
            uid(213)
        )).unwrap();

        let child_scope = InstanceId::new("chassis").unwrap();
        for (path, nested, expected_source, expected_supply) in [
            (child, false, Some("No local supply"), "No battery"),
            (parent, true, None, "Supply Pack / Main pack"),
            (scene, true, Some("No local supply"), "No battery"),
        ] {
            let case = tempfile::tempdir().unwrap();
            for entry in ["chassis.xml", "pack.xml", "system.xml", "scene.xml"] {
                std::fs::copy(dir.path().join(entry), case.path().join(entry)).unwrap();
            }
            let entry = case.path().join(path.file_name().unwrap());
            let mut editor = Editor::testing(DocumentSession::open(entry).unwrap());
            if nested {
                editor.enter(&child_scope).unwrap();
            }
            open(&mut editor);
            let ctx = context();
            let size = egui::vec2(1280., 800.);
            frame_size(&ctx, &mut editor, vec![], size);
            let labels = frame_size(&ctx, &mut editor, vec![], size);
            for label in ["Current supply", expected_supply] {
                assert!(labels.contains_key(label), "Missing {label}: {labels:?}");
            }
            if let Some(source) = expected_source {
                assert!(labels.contains_key("Power source"));
                assert!(labels.contains_key(source));
            } else {
                assert!(!labels.contains_key("Power source"));
                assert!(labels.contains_key("Open Battery capability…"));
            }
            assert!(!editor.dirty());
        }
    }
}
