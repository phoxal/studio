use super::*;
use crate::{
    resources::physical::Wiring,
    source::{Definition, Edit, InterfaceKind, InterfaceRef, Wire},
};
use egui_extras::{Column, TableBuilder};
use phoxal::model::identity::SourceDigest;

const STALE: &str =
    "The System source changed. Cancel and reopen this cable to use the current wiring.";

pub(in crate::workbench::develop) struct CableDraft {
    source: PathBuf,
    scope: Vec<InstanceId>,
    revision: SourceDigest,
    ports: Wiring,
    id: ObjectId,
    original: Option<Wire>,
    from: Option<InterfaceRef>,
    to: Option<InterfaceRef>,
    reveal: bool,
}

impl CableDraft {
    fn new(
        editor: &Editor,
        document: &SourceDocument,
        wires: &[Wire],
        wire: Option<&Wire>,
    ) -> Option<Self> {
        let root = editor.resolved.as_ref()?;
        let id = wire.map_or_else(
            || {
                (1..)
                    .map(|n| ObjectId::new(format!("cable_{n}")).expect("valid cable ID"))
                    .find(|id| document.object_element(id.as_str()).is_none())
                    .expect("a free cable ID")
            },
            |wire| wire.id.clone(),
        );
        Some(Self {
            source: editor.active.clone()?,
            scope: editor.occurrence.clone(),
            revision: document.digest(),
            ports: Wiring::for_system(root, &editor.occurrence, wires, wire.map(|w| &w.id)),
            id,
            original: wire.cloned(),
            from: wire.map(|w| w.from.clone()),
            to: wire.map(|w| w.to.clone()),
            reveal: true,
        })
    }

    pub(super) fn starting_at(
        editor: &Editor,
        document: &SourceDocument,
        wires: &[Wire],
        port: InterfaceRef,
    ) -> Option<Self> {
        let mut draft = Self::new(editor, document, wires, None)?;
        if !draft.ports.ports.get(&port)?.available() {
            return None;
        }
        draft.from = Some(port);
        Some(draft)
    }

    pub(super) fn editing(
        editor: &Editor,
        document: &SourceDocument,
        wires: &[Wire],
        id: &ObjectId,
    ) -> Option<Self> {
        let wire = wires.iter().find(|wire| &wire.id == id)?;
        Self::new(editor, document, wires, Some(wire))
    }

    fn current(&self, editor: &Editor, document: &SourceDocument) -> bool {
        editor.active.as_ref() == Some(&self.source)
            && editor.occurrence == self.scope
            && document.digest() == self.revision
            && editor
                .session
                .as_ref()
                .and_then(|session| session.files().get(&self.source))
                .is_some_and(|source| source.conflict.is_none())
    }

    fn apply(&self, editor: &mut Editor, edit: Edit) -> Result<(), String> {
        let document = editor.document().ok_or(STALE)?;
        if !self.current(editor, &document) {
            return Err(STALE.into());
        }
        let mut session = editor.session.clone().ok_or(STALE)?;
        let root = session.resolve()?;
        let owner = session.files().get(&self.source).ok_or(STALE)?;
        if owner.conflict.is_some() || owner.document.digest() != self.revision {
            return Err(STALE.into());
        }
        let current = root
            .occurrences
            .iter()
            .find(|occurrence| {
                occurrence.path.instances == self.scope && occurrence.source == self.source
            })
            .and_then(|occurrence| root.definitions.get(&occurrence.source))
            .filter(|source| source.document.digest() == self.revision)
            .ok_or(STALE)?;
        let Definition::Assembly(system) = current.document.definition() else {
            return Err(STALE.into());
        };
        if let Edit::SetWire(wire) = &edit {
            Wiring::for_system(
                &root,
                &self.scope,
                system.physical_wires(),
                self.original.as_ref().map(|wire| &wire.id),
            )
            .check_pair(&wire.from, &wire.to)
            .map_err(|error| {
                format!("{error} Cancel and reopen this cable to choose current interfaces.")
            })?;
        }
        editor.apply(&[edit])
    }

    fn wire(&self) -> Option<Wire> {
        let (from, to) = (self.from.as_ref()?, self.to.as_ref()?);
        self.ports.check_pair(from, to).ok()?;
        Some(Wire {
            id: self.id.clone(),
            from: from.clone(),
            to: to.clone(),
        })
    }
}

pub(super) fn show(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    document: &SourceDocument,
    wires: &[Wire],
) {
    let mut draft = editor.activity.develop.cable.take();
    let writable = editor.editable();
    let editable = editor.resolved.is_some() && writable && !editor.has_active_editor_draft();
    ui.horizontal_wrapped(|ui| {
        heading(ui, "Physical wiring");
        if !writable {
            return;
        }
        let add_width = widgets::button::icon_action_size(ui, "Add cable").x;
        let add = |ui: &mut egui::Ui| {
            widgets::button::icon_action(
                ui,
                Icon::Plus,
                "Add cable",
                widgets::Action::Primary,
                editable && draft.is_none(),
            )
            .clicked()
        };
        let clicked = if ui.available_width() >= add_width {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add)
                .inner
        } else {
            add(ui)
        };
        if clicked {
            draft = CableDraft::new(editor, document, wires, None);
        }
    });
    if !wires.is_empty() {
        let edit_width = widgets::button::icon_action_size(ui, "Edit").x;
        let cable_font = egui::TextStyle::Monospace.resolve(ui.style());
        let label_width = wires
            .iter()
            .map(|wire| {
                ui.painter()
                    .layout_no_wrap(wire.id.to_string(), cable_font.clone(), theme::TEXT.color())
                    .size()
                    .x
            })
            .fold(0., f32::max);
        let cable_width = (label_width + 4.).clamp(88., (ui.available_width() * 0.35).max(88.));
        let table = TableBuilder::new(ui)
            .id_salt("physical-wires")
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .striped(wires.len() > 1)
            .vscroll(false)
            .column(Column::exact(cable_width).clip(true))
            .column(Column::remainder().clip(true))
            .column(Column::remainder().clip(true));
        let table = if writable {
            table.column(Column::exact(edit_width))
        } else {
            table
        };
        table
            .header(theme::CONTROL_HEIGHT, |mut header| {
                for label in ["Cable", "Endpoint A", "Endpoint B"] {
                    header.col(|ui| {
                        widgets::inspector::caption(ui, label);
                    });
                }
                if writable {
                    header.col(|_| {});
                }
            })
            .body(|body| {
                body.rows(42., wires.len(), |mut row| {
                    let wire = &wires[row.index()];
                    row.col(|ui| {
                        let label = wire.id.as_str();
                        ui.add(egui::Label::new(egui::RichText::new(label).monospace()).truncate())
                            .on_hover_text(label);
                    });
                    for endpoint in [&wire.from, &wire.to] {
                        row.col(|ui| {
                            super::interfaces::endpoint(
                                ui,
                                editor.activity.develop.interfaces.component_name(endpoint),
                                &endpoint.to_string(),
                            );
                        });
                    }
                    if writable {
                        row.col(|ui| {
                            let action = widgets::button::icon_action(
                                ui,
                                Icon::Rename,
                                "Edit",
                                widgets::Action::Ordinary,
                                editable && draft.is_none(),
                            );
                            let label = format!("Edit cable {}", wire.id);
                            ui.ctx().accesskit_node_builder(action.id, |node| {
                                node.set_label(label.as_str());
                            });
                            if action.on_hover_text(label).clicked() {
                                draft = CableDraft::new(editor, document, wires, Some(wire));
                            }
                        });
                    }
                })
            });
    } else if draft.is_none() {
        ui.weak(if writable {
            "No cables"
        } else {
            "This System has no authored cables."
        });
    }
    if let Some(current) = draft.as_mut() {
        ui.separator();
        let source_current = current.current(editor, document);
        let controls = ui.scope(|ui| draft_controls(ui, current, source_current, editable, editor));
        if std::mem::take(&mut current.reveal) {
            controls.response.scroll_to_me(Some(egui::Align::Center));
        }
        if controls.inner {
            draft = None;
        }
    }
    editor.activity.develop.cable = draft;
}

fn draft_controls(
    ui: &mut egui::Ui,
    draft: &mut CableDraft,
    source_current: bool,
    editable: bool,
    editor: &mut Editor,
) -> bool {
    let enabled = source_current && editable;
    ui.horizontal_wrapped(|ui| {
        ui.strong(if draft.original.is_some() {
            "Edit cable"
        } else {
            "New cable"
        });
        ui.monospace(draft.id.as_str());
    });
    let compatible = ui
        .add_enabled_ui(enabled, |ui| endpoint_fields(ui, draft))
        .inner;
    let ports = &draft.ports;
    if !source_current {
        ui.colored_label(theme::WARNING.color(), STALE);
    } else if !editable {
        ui.weak("Finish the other edit before applying this cable.");
    } else if ports.ports.is_empty() {
        ui.weak("Add a Component with a physical interface to each end of the cable.");
    } else if !ports.ports.values().any(|port| port.available()) {
        ui.weak("Disconnect an existing cable or add another physical interface.");
    } else if !compatible
        && let Some(port) = draft.from.as_ref().and_then(|from| ports.ports.get(from))
    {
        ui.colored_label(theme::WARNING.color(), incompatible_hint(port));
    }
    let wire = draft.wire();
    let changed = wire.is_some() && wire != draft.original;
    ui.horizontal_wrapped(|ui| {
        let label = if draft.original.is_some() {
            "Apply"
        } else {
            "Connect"
        };
        if widgets::button::action(ui, label, widgets::Action::Primary, enabled && changed)
            .clicked()
            && let Some(wire) = wire
        {
            if let Err(error) = draft.apply(editor, Edit::SetWire(wire)) {
                editor.fail(error);
                return false;
            }
            return true;
        }
        if draft.original.is_some()
            && widgets::button::action(ui, "Disconnect", widgets::Action::Ordinary, enabled)
                .clicked()
        {
            if let Err(error) = draft.apply(editor, Edit::Remove(draft.id.clone())) {
                editor.fail(error);
                return false;
            }
            return true;
        }
        widgets::button::action(ui, "Cancel", widgets::Action::Ordinary, true).clicked()
    })
    .inner
}

fn endpoint_fields(ui: &mut egui::Ui, draft: &mut CableDraft) -> bool {
    let ports = &draft.ports;
    let paired = ui.available_width() >= 560.;
    let preferred_width = if paired {
        (ui.available_width() - ui.spacing().item_spacing.x) * 0.5
    } else {
        ui.available_width()
    };
    let layout = egui::Layout::top_down(egui::Align::Min);
    let mut fields = |ui: &mut egui::Ui| {
        let was = draft.from.clone();
        ui.allocate_ui_with_layout(egui::vec2(preferred_width, 0.), layout, |ui| {
            choose_port(
                ui,
                "Endpoint A",
                "Choose interface…",
                &mut draft.from,
                ports,
                |_, port| port.available(),
            );
        });
        if draft.from != was
            && let (Some(from), Some(to)) = (&draft.from, &draft.to)
            && ports.check_pair(from, to).is_err()
        {
            draft.to = None;
        }
        let allowed = |path: &InterfaceRef| {
            draft
                .from
                .as_ref()
                .is_some_and(|from| ports.check_pair(from, path).is_ok())
        };
        let compatible = ports.ports.keys().any(allowed);
        if !compatible {
            draft.to = None;
        }
        let placeholder = if draft.from.is_none() {
            "Choose Endpoint A first"
        } else if compatible {
            "Choose interface…"
        } else {
            "No compatible interface"
        };
        ui.allocate_ui_with_layout(egui::vec2(preferred_width, 0.), layout, |ui| {
            ui.add_enabled_ui(compatible, |ui| {
                choose_port(
                    ui,
                    "Endpoint B",
                    placeholder,
                    &mut draft.to,
                    ports,
                    |path, _| allowed(path),
                );
            });
        });
        compatible
    };
    if paired {
        ui.horizontal_top(fields).inner
    } else {
        fields(ui)
    }
}

fn incompatible_hint(port: &crate::resources::physical::CablePort) -> String {
    let endpoint = match (port.kind(), port.usb_role()) {
        (InterfaceKind::Usb, Some("host")) => "USB device port".to_owned(),
        (InterfaceKind::Usb, Some("device")) => "USB host port".to_owned(),
        (InterfaceKind::Rs485, _) => {
            return "Add another RS485 interface or choose a different first interface.".into();
        }
        (kind, _) => format!("{} interface", kind.label()),
    };
    format!("This connection needs a free {endpoint}. Add one or disconnect an existing cable.")
}

fn choose_port(
    ui: &mut egui::Ui,
    label: &str,
    placeholder: &str,
    selected: &mut Option<InterfaceRef>,
    ports: &Wiring,
    allow: impl Fn(&InterfaceRef, &crate::resources::physical::CablePort) -> bool,
) {
    let choice = selected
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_else(|| placeholder.to_owned());
    ui.scope(|ui| {
        let size = egui::TextStyle::Button.resolve(ui.style()).size;
        ui.style_mut()
            .text_styles
            .insert(egui::TextStyle::Button, egui::FontId::monospace(size));
        widgets::form::stacked_choice(ui, ("cable", label), label, &choice, |ui| {
            for (path, port) in &ports.ports {
                if allow(path, port) {
                    widgets::form::menu_choice(
                        ui,
                        selected,
                        Some(path.clone()),
                        &format!("{path} · {}", port.kind().label()),
                    );
                }
            }
        });
    });
}
