//! Inspect the Component interfaces available for physical wiring.
use super::{CableDraft, Editor, Icon, heading, theme, widgets};
use crate::{
    model::identity::ObjectId,
    resources::physical::Wiring,
    source::{InterfaceRef, RelativeOccurrencePath, SourceDocument, Wire},
};
use bevy_egui::egui;
use egui_extras::{Column, TableBuilder};
use std::collections::BTreeMap;

#[derive(Default)]
pub(in crate::workbench::develop) struct InterfaceList {
    revision: Option<u64>,
    rows: Vec<InterfaceRow>,
}

struct InterfaceRow {
    path: InterfaceRef,
    component: String,
    kind: String,
    cables: Vec<ObjectId>,
    available: bool,
}

impl InterfaceList {
    pub(super) fn component_name(&self, path: &InterfaceRef) -> Option<&str> {
        let index = self.rows.binary_search_by(|row| row.path.cmp(path)).ok()?;
        Some(&self.rows[index].component)
    }
}

enum CableAction {
    Connect(InterfaceRef),
    Edit(ObjectId),
}

pub(super) fn refresh(editor: &mut Editor, wires: &[Wire]) {
    let Some(root) = &editor.resolved else {
        return;
    };
    let list = &mut editor.activity.develop.interfaces;
    if list.revision != Some(editor.revision) {
        let names: BTreeMap<_, _> = root
            .occurrences
            .iter()
            .filter_map(|occurrence| {
                let path = RelativeOccurrencePath::from_instances(
                    occurrence
                        .path
                        .instances
                        .strip_prefix(editor.occurrence.as_slice())?,
                )?;
                let name = occurrence.label.as_deref().unwrap_or_else(|| {
                    &root.definitions[&occurrence.source].document.header().name
                });
                Some((path, name))
            })
            .collect();
        list.rows = Wiring::for_system(root, &editor.occurrence, wires, None)
            .ports
            .into_iter()
            .map(|(path, port)| {
                let kind = match port.usb_role() {
                    Some(role) => format!("{} {role}", port.kind().label()),
                    None => port.kind().label().to_owned(),
                };
                InterfaceRow {
                    component: names
                        .get(&path.occurrence)
                        .map_or_else(|| path.occurrence.to_string(), |name| (*name).to_owned()),
                    path,
                    kind,
                    available: port.available(),
                    cables: port.cables,
                }
            })
            .collect();
        list.revision = Some(editor.revision);
    }
}

pub(super) fn endpoint(ui: &mut egui::Ui, component: Option<&str>, path: &str) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.;
        if let Some(component) = component {
            ui.add(egui::Label::new(component).truncate())
                .on_hover_text(component);
        }
        ui.add(egui::Label::new(egui::RichText::new(path).small().monospace().weak()).truncate())
            .on_hover_text(path);
    });
}

pub(super) fn show(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    document: &SourceDocument,
    wires: &[Wire],
) {
    if editor.resolved.is_none() {
        return;
    }
    let writable = editor.editable();
    let can_connect =
        writable && !editor.has_active_editor_draft() && editor.activity.develop.cable.is_none();
    let list = &editor.activity.develop.interfaces;
    if list.rows.is_empty() {
        return;
    }
    heading(ui, "Component interfaces");
    let mut selected = None;
    let action_width = (widgets::button::icon_action_size(ui, "Cables…").x + 32.)
        .max(widgets::button::icon_action_size(ui, "Edit cable…").x + 8.);
    let table = TableBuilder::new(ui)
        .id_salt("hardware-interface-inventory")
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .striped(list.rows.len() > 1)
        .vscroll(false)
        .column(Column::remainder().at_least(144.).clip(true))
        .column(Column::auto().at_least(94.).clip(true))
        .column(Column::auto().at_least(88.).clip(true));
    let table = if writable {
        table.column(Column::exact(action_width))
    } else {
        table
    };
    table
        .header(theme::CONTROL_HEIGHT, |mut row| {
            for label in ["Component / Interface", "Type", "Connection"] {
                row.col(|ui| {
                    widgets::inspector::caption(ui, label);
                });
            }
            if writable {
                row.col(|_| {});
            }
        })
        .body(|body| {
            body.rows(42., list.rows.len(), |mut row| {
                let interface = &list.rows[row.index()];
                let path = interface.path.to_string();
                row.col(|ui| endpoint(ui, Some(&interface.component), &path));
                row.col(|ui| {
                    ui.label(&interface.kind);
                });
                row.col(|ui| {
                    ui.weak(match interface.cables.len() {
                        0 => "Available".to_owned(),
                        1 => "Connected".to_owned(),
                        count => format!("{count} cables"),
                    });
                });
                if writable {
                    row.col(|ui| {
                        if let Some(action) = cable_action(ui, interface, &path, can_connect) {
                            selected = Some(action);
                        }
                    });
                }
            });
        });
    if let Some(action) = selected {
        editor.activity.develop.cable = match action {
            CableAction::Connect(port) => CableDraft::starting_at(editor, document, wires, port),
            CableAction::Edit(id) => CableDraft::editing(editor, document, wires, &id),
        };
        ui.ctx().request_repaint();
    }
}

fn cable_action(
    ui: &mut egui::Ui,
    interface: &InterfaceRow,
    path: &str,
    enabled: bool,
) -> Option<CableAction> {
    let (icon, text, label, action) = match interface.cables.as_slice() {
        [] => (
            Icon::Connect,
            "Connect…",
            format!("Connect {path}"),
            CableAction::Connect(interface.path.clone()),
        ),
        [id] if !interface.available => (
            Icon::Rename,
            "Edit cable…",
            format!("Edit cable {id} from {path}"),
            CableAction::Edit(id.clone()),
        ),
        ids => {
            let mut action = None;
            let menu = widgets::button::dropdown_action(
                ui,
                Icon::Connect,
                "Cables…",
                widgets::Action::Ordinary,
                enabled,
            );
            let label = format!("Cables on {path}");
            ui.ctx().accesskit_node_builder(menu.id, |node| {
                node.set_label(label.as_str());
                node.set_has_popup(egui::accesskit::HasPopup::Menu);
            });
            widgets::submenu::popup(&menu.on_hover_text(label), |ui| {
                for id in ids {
                    if widgets::submenu::command(
                        ui,
                        Icon::Rename,
                        &format!("Edit {id}"),
                        "",
                        true,
                        "Open this cable’s endpoints.",
                    ) {
                        action = Some(CableAction::Edit(id.clone()));
                    }
                }
                if interface.available
                    && widgets::submenu::command(
                        ui,
                        Icon::Plus,
                        "Connect another…",
                        "",
                        true,
                        "Start another cable from this RS485 port.",
                    )
                {
                    action = Some(CableAction::Connect(interface.path.clone()));
                }
            });
            return action;
        }
    };
    let response = widgets::button::icon_action(ui, icon, text, widgets::Action::Ordinary, enabled);
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_label(label.as_str());
    });
    response.on_hover_text(label).clicked().then_some(action)
}
