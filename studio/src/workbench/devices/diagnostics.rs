//! Inspect existing program packages and review the connections of one device or program.
use super::*;
use crate::{
    software_check,
    source::{Controller, RelativeOccurrencePath},
};
use phoxal::port::Direction;

pub(super) fn show(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    doc: &SourceDocument,
    devices: &[catalog::Device],
    state: &mut State,
) {
    let Some(integration) = doc.definition().integration() else {
        return;
    };
    let validation = software_check::validation_status(editor);
    ui.horizontal_wrapped(|ui| {
        ui.heading("Diagnostics");
        if let Some((status, color)) = validation {
            ui.colored_label(color, status);
        }
    });
    if validation.is_some() {
        ui.collapsing("System validation", |ui| software_check::report(ui, editor));
        ui.add_space(theme::GAP);
    }
    ui.horizontal_wrapped(|ui| {
        if let Some(controller) = &integration.controller {
            let title = if matches!(controller, Controller::Exports(_)) {
                "Public ports"
            } else {
                "Controller"
            };
            if widgets::tabs::button(ui, state.selection == Selection::Controller, title).clicked()
            {
                state.select(editor, Selection::Controller);
            }
        }
        for program in &integration.behaviors {
            let target = Selection::Behavior(program.id.clone());
            let label = editor
                .active
                .as_ref()
                .zip(editor.resolved.as_ref())
                .and_then(|(owner, root)| {
                    let path = root
                        .behavior_sources
                        .get(&(owner.clone(), program.id.clone()))?;
                    let name = &root.definitions.get(path)?.document.header().name;
                    let repeated = integration
                        .behaviors
                        .iter()
                        .filter(|p| {
                            root.behavior_sources
                                .get(&(owner.clone(), p.id.clone()))
                                .is_some_and(|s| {
                                    root.definitions[s].document.header().name == *name
                                })
                        })
                        .nth(1)
                        .is_some();
                    Some(if repeated {
                        format!("{name} · {}", program.id)
                    } else {
                        name.clone()
                    })
                })
                .unwrap_or_else(|| doc.object_name(&program.id));
            if widgets::tabs::button(ui, state.selection == target, &label).clicked() {
                state.select(editor, target);
            }
        }
    });
    ui.add_space(theme::GAP);
    let owner = match &state.selection {
        Selection::Device(path) => {
            if let Some(item) = devices.iter().find(|d| d.path == *path) {
                heading(ui, &item.name);
                ui.weak(item.location());
                if item
                    .document
                    .definition()
                    .integration()
                    .and_then(|i| i.driver.as_ref())
                    .is_some()
                {
                    workspace::source_action(ui, editor, &item.source, &item.name);
                    if let Some(owner) = RelativeOccurrencePath::from_instances(path) {
                        crate::integration_ui::occurrence_driver::show(
                            ui,
                            editor,
                            doc,
                            integration,
                            &owner,
                        );
                    }
                } else {
                    ui.weak("This model has no Driver package.");
                }
            }
            RelativeOccurrencePath::from_instances(path)
        }
        Selection::Controller => match &integration.controller {
            Some(Controller::Program(program)) => {
                if let Some(owner) = editor.active.clone() {
                    workspace::source_action(ui, editor, &owner, "Controller");
                }
                system::program_settings::show(ui, editor, doc.digest(), program);
                RelativeOccurrencePath::parse(program.id.as_str())
            }
            Some(Controller::Exports(ports)) => {
                for port in ports {
                    ui.label(format!(
                        "{} → {}",
                        port.port,
                        system::connections::endpoint_label(editor, &port.target)
                    ));
                }
                None
            }
            None => None,
        },
        Selection::Behavior(id) => {
            if let Some(program) = integration.behaviors.iter().find(|p| p.id == *id) {
                system::behaviors::inspect(ui, editor, program);
            }
            RelativeOccurrencePath::parse(id.as_str())
        }
        Selection::Connection(_) => {
            if !connections::inspector(ui, editor, doc, state) {
                state.selection = Selection::Overview;
            }
            None
        }
        Selection::Overview => {
            ui.weak("Select a device to see its implementation and connections.");
            None
        }
    };
    if let Some(owner) = owner {
        let mut heading_shown = false;
        for link in &integration.connections {
            if link.from.owner != owner && link.to.owner != owner {
                continue;
            }
            if !heading_shown {
                ui.add_space(theme::GAP);
                heading(ui, "Connections");
                heading_shown = true;
            }
            let label = format!(
                "{} → {}",
                system::connections::endpoint_label(editor, &link.from),
                system::connections::endpoint_label(editor, &link.to)
            );
            if ui
                .button(label)
                .on_hover_text(link.id.to_string())
                .clicked()
            {
                state.select(editor, Selection::Connection(link.id.clone()));
            }
        }
        let outputs = software_check::displayed_ports(editor)
            .iter()
            .filter(|port| {
                port.public && port.direction == Direction::Output && port.reference.owner == owner
            })
            .map(|port| port.reference.clone())
            .collect::<Vec<_>>();
        for output in outputs {
            ui.horizontal_wrapped(|ui| {
                ui.strong(output.port.as_str());
                if editor.editable()
                    && widgets::button::action(
                        ui,
                        "Find compatible inputs",
                        widgets::Action::Ordinary,
                        !editor.edit_in_progress(),
                    )
                    .clicked()
                {
                    state.connection = connections::begin_add(editor, doc, Some(&output), None);
                }
            });
        }
    }
}
