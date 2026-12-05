use super::*;
use crate::source::{Controller, RelativeOccurrencePath};
use std::path::Path;

pub(super) fn show(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    doc: &SourceDocument,
    composition: &Composition,
    state: &mut State,
) {
    ui.horizontal(|ui| {
        heading(ui, "Inspector");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::button::toolbar_icon(
                ui,
                Icon::PanelRight,
                "Hide Inspector",
                "Hide the Inspector.",
                None,
                true,
            )
            .clicked()
            {
                state.inspector_collapsed = true;
            }
        });
    });
    ui.add_space(6.);
    ui.separator();
    ui.add_space(6.);
    let Some(integration) = doc.definition().integration() else {
        return;
    };
    if matches!(
        state.selection,
        Selection::Connection(_) | Selection::NewConnection
    ) && connections::edit_form(ui, editor, doc)
    {
        return;
    }
    egui::ScrollArea::vertical()
        .id_salt("software-inspector")
        .show(ui, |ui| match state.selection.clone() {
            Selection::Connection(_) | Selection::NewConnection => {
                if !connections::inspector(ui, editor, doc, composition) {
                    state.select(editor, ui.ctx(), Selection::Composition);
                }
            }
            Selection::Behaviors => {
                system::behaviors::manage(ui, editor, integration);
            }
            Selection::Drivers | Selection::Component(_) => {
                let component = match &state.selection {
                    Selection::Component(id) => Some(id.clone()),
                    _ => None,
                };
                heading(ui, "Drivers");
                if let Some(id) = &component {
                    ui.weak(format!("Component · {id}"));
                }
                let mut drivers = composition.drivers(component.as_ref()).peekable();
                if drivers.peek().is_none() {
                    ui.weak(if component.is_some() {
                        "This Component has no Drivers."
                    } else {
                        "Components with a Driver appear here when placed in the System."
                    });
                }
                for node in drivers {
                    let label = format!(
                        "{} · {}",
                        node.display_title(),
                        node.owner.as_ref().expect("Driver occurrence")
                    );
                    if ui
                        .selectable_label(false, &label)
                        .on_hover_text(&node.subtitle)
                        .clicked()
                    {
                        state.select(editor, ui.ctx(), Selection::Node(node.key.clone()));
                    }
                }
            }
            Selection::Controller | Selection::Node(NodeKey::Controller) | Selection::PublicMapping(_) => {
                heading(ui, "Controller");
                match &integration.controller {
                    Some(Controller::Program(program)) => {
                        ui.weak(format!("Rust program · {}", program.id));
                        ui.add_space(theme::GAP);
                        ui.strong("Implementation");
                        ui.weak(if editor.editable() {
                            "System Rust package"
                        } else {
                            "System Rust package · Read-only"
                        });
                        if editor.editable() && let Some(owner) = editor.active.clone() {
                            code_action(
                                ui,
                                editor,
                                &owner,
                                &owner.with_file_name("controller").join("Cargo.toml"),
                            );
                        }
                        system::program_settings::show(ui, editor, doc.digest(), program);
                        validation(ui, editor);
                    }
                    Some(Controller::Exports(exports)) => {
                        ui.weak("Public port mappings");
                        for export in exports {
                            ui.add_space(theme::GAP);
                            let name = export.port.as_str();
                            let selected = matches!(&state.selection, Selection::PublicMapping(port) if port == name);
                            if ui.selectable_label(selected, name).clicked() {
                                state.select(editor, ui.ctx(), Selection::PublicMapping(name.into()));
                            }
                            ui.weak(export.target.to_string());
                            if selected
                                && let Some(port) = composition.node(&NodeKey::Controller)
                                    .and_then(|node| node.ports.iter().find(|port| port.path == name))
                                && let Some(payload) = &port.payload
                            {
                                ui.push_id(name, |ui| super::payload::show(ui, payload));
                            }
                        }
                    }
                    None => {
                        ui.weak("This System has no public Controller.");
                    }
                }
            }
            Selection::Node(ref key) => {
                let Some(node) = composition.node(key) else {
                    state.select(editor, ui.ctx(), Selection::Composition);
                    return;
                };
                heading(ui, node.display_title());
                ui.weak(&node.subtitle);
                ui.add_space(theme::GAP);
                let program = match key {
                    NodeKey::Behavior(id) => integration.behaviors.iter().find(|program| &program.id == id),
                    _ => None,
                };
                let editing = program.is_some_and(|program| system::program_settings::editing(ui.ctx(), editor, program, doc.digest()));
                match key {
                    NodeKey::Behavior(_) => {
                        if let Some(program) = program {
                            system::behaviors::inspect(ui, editor, program);
                        }
                    }
                    NodeKey::Driver(instances) => {
                        if let Some(owner) = &node.source
                            && let Some(definition) = editor
                                .resolved
                                .as_ref()
                                .and_then(|root| root.definitions.get(owner))
                            && let Some(driver) = definition
                                .document
                                .definition()
                                .integration()
                                .and_then(|integration| integration.driver.as_ref())
                        {
                            ui.strong("Implementation");
                            let library = crate::documents::catalog_source(owner);
                            let manifest = owner.with_file_name(&driver.manifest);
                            if definition.editable && !library {
                                ui.weak("Component Rust package")
                                    .on_hover_text(manifest.display().to_string());
                                code_action(ui, editor, owner, &manifest);
                            } else {
                                ui.weak(if library {
                                    "Library Rust package · Read-only"
                                } else {
                                    "Linked Component · Read-only"
                                })
                                .on_hover_text(manifest.display().to_string());
                            }
                        }
                        if let Some(path) = RelativeOccurrencePath::from_instances(instances) {
                            crate::integration_ui::occurrence_driver::show(
                                ui,
                                editor,
                                doc,
                                integration,
                                &path,
                            );
                        }
                    }
                    NodeKey::Controller => {}
                }
                if !editing {
                    if !node.ports.is_empty() {
                        ui.add_space(theme::GAP);
                        egui::CollapsingHeader::new(format!("Ports ({})", node.ports.len()))
                            .id_salt(&node.key)
                            .show(ui, |ui| show_ports(ui, node));
                    }
                    validation(ui, editor);
                }
            }
            Selection::Composition => {
                heading(ui, &doc.header().name);
                ui.weak("System");
                ui.add_space(theme::SECTION_GAP);
                for (label, value) in [
                    ("Behaviors", integration.behaviors.len()),
                    (
                        "Drivers",
                        composition
                            .nodes
                            .iter()
                            .filter(|node| matches!(node.key, NodeKey::Driver(_)))
                            .count(),
                    ),
                    ("Connections", integration.connections.len()),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(label);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(value.to_string());
                        });
                    });
                }
                ui.add_space(theme::SECTION_GAP);
                crate::software_check::report(ui, editor);
            }
        });
}

fn show_ports(ui: &mut egui::Ui, node: &Node) {
    for port in &node.ports {
        ui.add_space(theme::GAP);
        ui.horizontal_wrapped(|ui| {
            ui.label(&port.path);
            ui.weak(port.contract_label());
        });
        if let Some(payload) = &port.payload {
            ui.push_id((&node.key, &port.path), |ui| {
                super::payload::show(ui, payload)
            });
            if matches!(node.key, NodeKey::Driver(_)) && !port.connectable {
                ui.weak("No simulation mapping");
            }
        }
    }
}

fn validation(ui: &mut egui::Ui, editor: &mut Editor) {
    let status = if crate::software_check::building(editor) {
        Some(("Checking Rust contracts…", theme::SECONDARY.color()))
    } else {
        crate::software_check::validation_status(editor)
    };
    let Some((status, color)) = status else {
        return;
    };
    ui.add_space(theme::GAP);
    ui.collapsing("System validation", |ui| {
        ui.colored_label(color, status);
        crate::software_check::report(ui, editor);
    });
}

fn code_action(ui: &mut egui::Ui, editor: &mut Editor, owner: &Path, manifest: &Path) {
    if widgets::button::icon_action(
        ui,
        Icon::FileCode,
        "Open Code…",
        widgets::Action::Ordinary,
        !crate::code_editor::launching(editor),
    )
    .clicked()
        && let Err(error) = crate::code_editor::open(editor, owner, manifest)
    {
        editor.fail(error);
    }
}
