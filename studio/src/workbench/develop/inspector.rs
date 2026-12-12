use super::*;
use crate::source::{Controller, RelativeOccurrencePath};

fn reveal_action(ui: &mut egui::Ui, editor: &Editor, state: &mut State) {
    let hardware = matches!(state.selection, Selection::Host | Selection::Wiring);
    let (target, icon, label, intent) = if hardware {
        (
            Page::Hardware,
            Icon::Hardware,
            "Show Hardware",
            Intent::Hardware,
        )
    } else {
        (
            Page::Software,
            Icon::Connect,
            "Show Software",
            Intent::Software,
        )
    };
    if target != state.page || super::super::source_editor::visible(editor, Activity::Develop) {
        if widgets::button::icon_action(
            ui,
            icon,
            label,
            widgets::Action::Ordinary,
            state.cable.is_none(),
        )
        .on_disabled_hover_text("Finish the cable edit first.")
        .clicked()
        {
            state.intent = Some(intent);
        }
        ui.add_space(theme::GAP);
    }
}

pub(super) fn show(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    doc: &SourceDocument,
    composition: &Composition,
    state: &mut State,
) {
    let Some(integration) = doc.definition().integration() else {
        return;
    };
    egui::ScrollArea::vertical()
        .id_salt(("development-selection", &state.selection))
        .show(ui, |ui| {
        reveal_action(ui, editor, state);
        match state.selection.clone() {
            Selection::Connection(_) | Selection::NewConnection => {
                if !connections::edit_form(ui, editor, doc, &mut state.connection)
                    && !connections::inspector(ui, editor, doc, composition, state)
                {
                    state.select(editor, ui.ctx(), Selection::Composition);
                }
            }
            Selection::Behaviors => {
                if system::behaviors::manage(ui, editor) {
                    return;
                }
                heading(ui, "Behaviors");
                if editor.editable() {
                    super::behavior_menu(ui,editor,state,false);
                }
                if integration.behaviors.is_empty() {
                    ui.weak("No Behaviors in this System.");
                }
                for node in composition.nodes.iter().filter(|n| matches!(n.key, NodeKey::Behavior(_))) {
                    inspect_entry(ui,editor,state,node);
                }
            }
            Selection::Drivers | Selection::Component(_) => {
                let component = match &state.selection {
                    Selection::Component(id) => Some(id.clone()),
                    _ => None,
                };
                heading(ui, "Drivers");
                if let Some(id) = &component {
                    ui.colored_label(theme::document(Kind::Component).color(),format!("Component · {id}"));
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
                    inspect_entry(ui,editor,state,node);
                }
            }
            Selection::Controller | Selection::Node(NodeKey::Controller) | Selection::PublicMapping(_) => {
                heading(ui, "Controller");
                match &integration.controller {
                    Some(Controller::Program(program)) => {
                        if let crate::source::ProgramCode::Controller(entry) = &program.code {
                            ui.colored_label(theme::document(Kind::System).color(),entry).on_hover_text(format!("System occurrence · {}", program.id));
                        }
                        if let Some(node) = composition.node(&NodeKey::Controller) {
                            if !super::super::source_editor::visible(editor, Activity::Develop) {
                                code_action(ui, editor, node);
                            }
                            wiring(ui, editor, doc, state, node);
                        }
                        system::program_settings::show(ui, editor, doc.digest(), program);
                        validation(ui, editor);
                    }
                    Some(Controller::Exports(exports)) => {
                        ui.colored_label(theme::document(Kind::System).color(),"Public port mappings");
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
                        if editor.editable() {
                            ui.weak("Creates the Rust package on disk and opens its source. Save the System to keep the reference.");
                            let ready = editor.recovery.is_none() && !editor.edit_in_progress();
                            if widgets::button::action(ui,"Create Controller",widgets::Action::Primary,ready)
                                .on_disabled_hover_text("Finish the current edit first.").clicked() {
                                state.intent=Some(Intent::AddController);
                            }
                        } else {
                            ui.weak("This System has no public Controller.");
                        }
                    }
                }
            }
            Selection::Node(ref key) => {
                let Some(node) = composition.node(key) else {
                    state.select(editor, ui.ctx(), Selection::Composition);
                    return;
                };
                heading(ui, node.display_title());
                ui.colored_label(theme::document(key.kind()).color(), &node.subtitle);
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
                            ui.weak(if library {
                                "Library Rust package · Read-only"
                            } else if definition.editable {
                                "Component Rust package"
                            } else {
                                "Linked Component"
                            }).on_hover_text(manifest.display().to_string());
                            code_action(ui, editor, node);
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
                    wiring(ui, editor, doc, state, node);
                    if !node.ports.is_empty() {
                        ui.add_space(theme::GAP);
                        egui::CollapsingHeader::new(format!("Ports ({})", node.ports.len()))
                            .id_salt(&node.key)
                            .default_open(true)
                            .show(ui, |ui| show_ports(ui, node, composition));
                    }
                    validation(ui, editor);
                }
            }
            Selection::Host | Selection::Wiring => {
                hardware::inspect(ui, doc, state);
            }
            Selection::Composition => {
                heading(ui, &doc.header().name);
                ui.colored_label(theme::document(Kind::System).color(),"System");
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
        }});
}

fn wiring(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    doc: &SourceDocument,
    state: &mut State,
    node: &Node,
) {
    use crate::software_check;
    use phoxal::port::Direction;

    if !editor.editable() {
        return;
    }
    ui.add_space(theme::GAP);
    ui.separator();
    ui.strong("System wiring");
    if software_check::displayed_inventory(editor).is_none() {
        software_check::validate_action_named(ui, editor, "Discover ports");
        return;
    }
    let mut has_ports = false;
    let public = |port: &Port| node.key == NodeKey::Controller && port.path.starts_with("public.");
    for port in node
        .ports
        .iter()
        .filter(|port| port.connectable && !public(port))
    {
        has_ports = true;
        if port.direction == Some(Direction::Output) {
            let label = format!("Connect {}", port.path);
            if widgets::button::icon_action(
                ui,
                Icon::Connect,
                &label,
                widgets::Action::Ordinary,
                !editor.edit_in_progress(),
            )
            .on_hover_text(format!(
                "{} · Find compatible inputs",
                port.contract_label()
            ))
            .clicked()
                && let Some(output) = node.reference(port)
            {
                state.connect(editor, ui.ctx(), doc, Some(&output), None);
            }
        } else {
            ui.label(format!("{} · Input", port.path))
                .on_hover_text("Choose an output on the source to connect this input.");
        }
    }
    if !has_ports {
        ui.weak(if node.key == NodeKey::Controller {
            "Declare a port on Ports to wire this Controller. Ports.public is available in simulation."
        } else {
            "No ports available for System wiring."
        });
    }
    if node.ports.iter().any(public) {
        ui.collapsing("Simulation interface", |ui| {
            for port in node.ports.iter().filter(|port| public(port)) {
                ui.label(format!(
                    "{} · {}",
                    port.path.trim_start_matches("public."),
                    port.contract_label()
                ));
            }
        });
    }
    ui.add_space(theme::GAP);
}

fn show_ports(ui: &mut egui::Ui, node: &Node, composition: &Composition) {
    for port in &node.ports {
        ui.add_space(theme::GAP);
        ui.horizontal_wrapped(|ui| {
            ui.label(&port.path);
            ui.weak(port.contract_label());
        });
        for edge in &composition.edges {
            let (prefix, other) = if edge.from.0 == node.key && edge.from.1 == port.path {
                ("To", &edge.to)
            } else if edge.to.0 == node.key && edge.to.1 == port.path {
                ("From", &edge.from)
            } else {
                continue;
            };
            if let Some(peer) = composition.node(&other.0) {
                let relation = if matches!(edge.id, EdgeId::PublicMapping(_)) {
                    "Public"
                } else {
                    prefix
                };
                ui.weak(format!("{relation} {} · {}", peer.display_title(), other.1));
            }
        }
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

fn code_action(ui: &mut egui::Ui, editor: &mut Editor, node: &Node) {
    if matches!(node.key, NodeKey::Driver(_))
        && let Some(path) = &node.source
    {
        workspace::source_tab(ui, editor, path, node.display_title(), None);
        return;
    }
    if widgets::button::icon_action(
        ui,
        Icon::FileCode,
        "Open Code",
        widgets::Action::Ordinary,
        !crate::code_editor::launching(editor),
    )
    .clicked()
    {
        open_source(editor, node);
    }
}

fn inspect_entry(ui: &mut egui::Ui, editor: &mut Editor, state: &mut State, node: &Node) {
    let row = widgets::tree::TreeRow {
        label: node.display_title(),
        icon: node.key.icon(),
        selected: false,
        icon_color: theme::SECONDARY.color(),
        muted: false,
    };
    let response = if let Some(path) = &node.source {
        let (row, open) = workspace::document_row(ui, editor, row, path);
        if open || row.double_clicked() {
            workspace::visit_source(editor, path);
        }
        row
    } else {
        row.editable_wrapped(ui, node.detail(), false).response
    };
    let label = format!("Inspect {} {}", node.key.label(), node.display_title());
    ui.ctx()
        .accesskit_node_builder(response.id, |item| item.set_label(label));
    if response.on_hover_text(node.inspection_help()).clicked() {
        state.select(editor, ui.ctx(), Selection::Node(node.key.clone()));
    }
}
