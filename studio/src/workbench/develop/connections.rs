//! Structured views of the System's existing software connections.

use super::{Composition, NodeKey};
use crate::{
    app::Editor,
    powered::build::composition::CheckedPort,
    software_check::{self, compatibility, semantic},
    source::{Connection, Edit, Kind, PortReference, SourceDocument},
    ui::{theme, widgets},
    workbench::system::connections::{self, Draft, edit_row},
};
use bevy_egui::egui;
use egui_extras::{Column, TableBuilder};
use phoxal::{
    model::identity::{InstanceId, ObjectId},
    port::Direction,
};
use std::{collections::BTreeMap, path::PathBuf};

pub(super) struct Form {
    source: PathBuf,
    occurrence: Vec<InstanceId>,
    selection: Option<ObjectId>,
    draft: Draft,
}

impl Form {
    fn new(editor: &Editor, draft: Draft) -> Option<Self> {
        Some(Self {
            source: editor.active.clone()?,
            occurrence: editor.occurrence.clone(),
            selection: editor.selected().cloned(),
            draft,
        })
    }

    fn current(&self, editor: &Editor, document: &SourceDocument) -> bool {
        editor.active.as_ref() == Some(&self.source)
            && self.occurrence == editor.occurrence
            && self.selection.as_ref() == editor.selected()
            && self.draft.revision() == document.digest()
    }
}

fn system(document: &SourceDocument) -> Option<&[Connection]> {
    (document.kind() == Kind::System)
        .then(|| document.definition().integration())
        .flatten()
        .map(|integration| integration.connections.as_slice())
}

fn checked_port<'a>(
    ports: &'a [CheckedPort],
    reference: &PortReference,
    direction: Direction,
) -> Option<&'a CheckedPort> {
    ports
        .iter()
        .find(|port| port.public && port.direction == direction && &port.reference == reference)
}

pub(super) fn table(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    document: &SourceDocument,
    composition: &Composition,
    selection: &super::Selection,
) -> Option<ObjectId> {
    let connections = system(document)?;
    if connections.is_empty() {
        ui.weak(if editor.editable() {
            "Add a connection to route an output to an input."
        } else {
            "This System has no authored connections."
        });
        return None;
    }
    let search_id = ui
        .id()
        .with(("search-connections", &editor.active, &editor.occurrence));
    let mut search = ui
        .data_mut(|data| data.remove_temp::<String>(search_id))
        .unwrap_or_default();
    widgets::text_field::search(ui, &mut search, "Find connections", "Search connections");
    let query = search.trim().to_lowercase();
    ui.data_mut(|data| data.insert_temp(search_id, search));

    let selected = editor.selected().cloned();
    let focused = match selection {
        super::Selection::Node(key) => composition.node(key).and_then(|node| node.owner.as_ref()),
        _ => None,
    };
    let outputs = software_check::displayed_ports(editor)
        .iter()
        .filter(|port| port.public && port.direction == Direction::Output)
        .map(|port| (port.reference.clone(), port.payload.label()))
        .collect::<BTreeMap<_, _>>();
    let show_payload = connections
        .iter()
        .any(|route| outputs.contains_key(&route.from));
    if !show_payload && editor.editable() && !software_check::building(editor) {
        ui.weak("Validate to see payload types.");
    }
    let mut rows = Vec::new();
    for connection in connections {
        let from = endpoint_label(editor, composition, &connection.from);
        let to = endpoint_label(editor, composition, &connection.to);
        let from_path = connection.from.to_string();
        let to_path = connection.to.to_string();
        let payload = outputs.get(&connection.from).map(String::as_str);
        if !query.split_whitespace().all(|word| {
            [
                connection.id.as_str(),
                &from,
                &to,
                &from_path,
                &to_path,
                payload.unwrap_or(""),
            ]
            .iter()
            .any(|field| field.to_lowercase().contains(word))
        }) {
            continue;
        }
        rows.push((connection, from, to, from_path, to_path, payload));
    }
    if rows.is_empty() {
        ui.weak("No connections match this search.");
        return None;
    }

    let columns = if show_payload { 3 } else { 2 };
    let width =
        (ui.available_width() - (columns - 1) as f32 * ui.spacing().item_spacing.x - 14.).max(0.);
    let endpoint_width = width * if show_payload { 0.39 } else { 0.5 };
    let mut chosen = None;
    let table = TableBuilder::new(ui)
        .id_salt("connections-table")
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .striped(true)
        .sense(egui::Sense::click())
        .column(Column::exact(endpoint_width).clip(true));
    let table = if show_payload {
        table
            .column(Column::exact(endpoint_width).clip(true))
            .column(Column::remainder().clip(true))
    } else {
        table.column(Column::remainder().clip(true))
    };
    table
        .header(theme::CONTROL_HEIGHT, |mut header| {
            for label in ["Output", "Input", "Payload"].into_iter().take(columns) {
                header.col(|ui| {
                    ui.strong(label);
                });
            }
        })
        .body(|body| {
            body.rows(theme::CONTROL_HEIGHT, rows.len(), |mut row| {
                let (connection, from, to, from_path, to_path, payload) = &rows[row.index()];
                let id = &connection.id;
                let active = selected.as_ref() == Some(id);
                row.set_selected(active);
                for (text, path, owner) in [
                    (from.as_str(), from_path.as_str(), &connection.from.owner),
                    (to.as_str(), to_path.as_str(), &connection.to.owner),
                ] {
                    row.col(|ui| {
                        let tooltip = if text == path {
                            text.into()
                        } else {
                            format!("{text}\n{path}")
                        };
                        let label = if focused == Some(owner) {
                            egui::RichText::new(text)
                                .color(theme::ACCENT.color())
                                .strong()
                        } else {
                            egui::RichText::new(text)
                        };
                        ui.add(egui::Label::new(label).truncate())
                            .on_hover_text(tooltip);
                    });
                }
                if show_payload {
                    row.col(|ui| {
                        if let Some(payload) = payload {
                            ui.add(egui::Label::new(*payload).truncate())
                                .on_hover_text(*payload);
                        } else {
                            ui.weak("Unknown");
                        }
                    });
                }
                let response = row.response();
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::SelectableLabel,
                        response.enabled(),
                        active,
                        format!("{from} to {to}"),
                    )
                });
                if response.clicked() {
                    chosen = Some((*id).clone());
                }
            });
        });
    chosen
}

pub(super) fn begin_add(
    editor: &Editor,
    document: &SourceDocument,
    output: Option<&PortReference>,
    input: Option<&PortReference>,
) -> Option<Form> {
    if system(document).is_none() || !editor.editable() || editor.edit_in_progress() {
        return None;
    }
    let mut draft = Draft::new(document.digest(), None);
    if let Some(output) = output {
        draft.seed(output, input);
    }
    Form::new(editor, draft)
}

pub(super) fn cancel(editor: &mut Editor) {
    compatibility::cancel(editor);
    semantic::cancel(editor);
}

pub(super) fn edit_form(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    document: &SourceDocument,
    pending: &mut Option<Form>,
) -> bool {
    let form = pending.take().filter(|form| form.current(editor, document));
    let (Some(form), Some(connections)) = (form, system(document)) else {
        return false;
    };
    let editable = editor.editable() && !editor.edit_in_progress();
    ui.strong(form.draft.title());
    if let Some(draft) = edit_row(ui, editor, &form.source, connections, form.draft, editable) {
        *pending = Some(Form { draft, ..form });
    } else {
        compatibility::cancel(editor);
        semantic::cancel(editor);
    }
    true
}

pub(super) fn inspector(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    document: &SourceDocument,
    composition: &Composition,
    state: &mut super::State,
) -> bool {
    compatibility::cancel(editor);
    semantic::cancel(editor);
    let Some(connection) = system(document).and_then(|connections| {
        let selected = editor.selected()?;
        connections
            .iter()
            .find(|connection| &connection.id == selected)
    }) else {
        return false;
    };
    let editable = editor.editable() && !editor.edit_in_progress();

    ui.strong("Connection");
    let verified = software_check::last_check_passed_for_source(editor);
    let output_name = endpoint_label(editor, composition, &connection.from);
    let input_name = endpoint_label(editor, composition, &connection.to);
    let ports = software_check::displayed_ports(editor);
    let output = checked_port(ports, &connection.from, Direction::Output);
    let input = checked_port(ports, &connection.to, Direction::Input);
    for (label, name, reference, port, direction) in [
        ("Output", output_name, &connection.from, output, "output"),
        ("Input", input_name, &connection.to, input, "input"),
    ] {
        widgets::form::row(ui, label, "", |ui, _| {
            ui.strong(name).on_hover_text(reference.to_string());
            if let Some(port) = port {
                ui.weak(format!("{} {direction}", port.kind));
            }
        });
    }
    if let Some(port) = output.or(input) {
        ui.add_space(theme::GAP);
        ui.strong("Payload");
        ui.push_id(&connection.id, |ui| super::payload::show(ui, &port.payload));
    }
    if verified {
        ui.colored_label(theme::SUCCESS.color(), "Validation passed");
    } else if editor.editable() {
        ui.weak("Validate the System to check this connection.");
    } else {
        ui.weak("No current validation result");
    }
    if connection.confirmation.is_some() {
        ui.weak("Semantic confirmation recorded");
    }
    let simulate = crate::workbench::activity::Phase::Simulate;
    let save = editor.source_dirty() && !editor.untitled();
    let label = if save {
        "Save and test in simulation"
    } else {
        "Test in simulation"
    };
    if widgets::button::icon_action(
        ui,
        crate::ui::icons::Icon::Play,
        label,
        widgets::Action::Ordinary,
        simulate.available(editor),
    )
    .on_hover_text("Exercise the saved System through its public Controller.")
    .clicked()
    {
        if save && let Err(error) = editor.save() {
            editor.fail(error);
        } else {
            state.intent = Some(super::Intent::Simulate);
        }
        return true;
    }
    if !editor.editable() {
        return true;
    }
    ui.add_space(theme::GAP);
    ui.horizontal_wrapped(|ui| {
        if connection.confirmation.is_some()
            && widgets::button::action(
                ui,
                "Review Confirmation",
                widgets::Action::Ordinary,
                editable,
            )
            .clicked()
            && let Some(form) = Form::new(
                editor,
                Draft::new(document.digest(), Some(connection)).review_current(),
            )
        {
            state.connection = Some(form);
        }
        if widgets::button::action(ui, "Replace endpoint", widgets::Action::Ordinary, editable)
            .clicked()
            && let Some(form) = Form::new(editor, Draft::new(document.digest(), Some(connection)))
        {
            state.connection = Some(form);
        }
        if widgets::button::action(ui, "Remove connection", widgets::Action::Ordinary, editable)
            .clicked()
            && let Err(error) = editor.apply(&[Edit::Remove(connection.id.clone())])
        {
            editor.fail(error);
        }
    });
    true
}

fn endpoint_label(editor: &Editor, composition: &Composition, port: &PortReference) -> String {
    composition
        .nodes
        .iter()
        .find(|node| {
            !matches!(node.key, NodeKey::Driver(_)) && node.owner.as_ref() == Some(&port.owner)
        })
        .map_or_else(
            || connections::endpoint_label(editor, port),
            |node| format!("{} · {}", node.display_title(), port.port),
        )
}

#[cfg(test)]
mod qualification;
