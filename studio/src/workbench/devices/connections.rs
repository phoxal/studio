//! Review one device connection using checked input and output contracts.

use crate::{
    app::Editor,
    powered::build::composition::CheckedPort,
    software_check::{self, compatibility, semantic},
    source::{Connection, Edit, Kind, PortReference, SourceDocument},
    ui::{theme, widgets},
    workbench::system::connections::{self, Draft, edit_row},
};
use bevy_egui::egui;
use phoxal::{
    model::identity::{InstanceId, ObjectId},
    port::Direction,
};
use std::path::PathBuf;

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
    let output_name = connections::endpoint_label(editor, &connection.from);
    let input_name = connections::endpoint_label(editor, &connection.to);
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
