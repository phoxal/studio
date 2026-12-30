//! Installed devices available for explicit diagnostics and software connections.
use super::*;
use crate::source::{Assembly, Definition};
use std::sync::Arc;

pub(super) struct Device {
    pub path: Vec<InstanceId>,
    pub name: String,
    pub source: PathBuf,
    pub document: Arc<SourceDocument>,
}

fn capabilities(model: &Assembly) -> Vec<&'static str> {
    let mut list = crate::device_model::capabilities(model);
    if list.is_empty()
        && ((model.kind() == Kind::Component && model.has_physical_connectivity())
            || model.integration.driver.is_some())
    {
        list.push("Interface");
    }
    list
}

pub(super) fn devices(editor: &Editor, doc: &Arc<SourceDocument>) -> Vec<Device> {
    let Some(root) = editor.resolved.as_ref() else {
        return Vec::new();
    };
    let mut devices = Vec::new();
    if let Some(source) = editor.active.clone()
        && let Definition::Assembly(model) = doc.definition()
        && !capabilities(model).is_empty()
    {
        devices.push(Device {
            path: Vec::new(),
            name: doc.header().name.clone(),
            source,
            document: doc.clone(),
        });
    }
    for occurrence in &root.occurrences {
        let Some(path) = occurrence
            .path
            .instances
            .strip_prefix(editor.occurrence.as_slice())
        else {
            continue;
        };
        if path.is_empty() {
            continue;
        }
        let document = &root.definitions[&occurrence.source].document;
        let Definition::Assembly(model) = document.definition() else {
            continue;
        };
        if capabilities(model).is_empty() {
            continue;
        }
        let name = editor
            .graph
            .as_ref()
            .and_then(|g| g.named_scope(&occurrence.path.instances))
            .unwrap_or_else(|| root.occurrence_name(occurrence));
        devices.push(Device {
            path: path.to_vec(),
            name: name.to_string(),
            source: occurrence.source.clone(),
            document: document.clone(),
        });
    }
    devices
}

pub(super) fn follow(editor: &Editor, devices: &[Device], state: &mut State) {
    let selected = editor.selected().map(ObjectId::as_str);
    let matches = |item: &Device| item.path.first().map(InstanceId::as_str) == selected;
    let preferred = devices.iter().find(|item| matches(item));
    if let Selection::Device(path) = &state.selection
        && devices
            .iter()
            .any(|d| d.path == *path && (matches(d) || preferred.is_none()))
    {
        return;
    }
    state.selection = preferred
        .or_else(|| devices.first())
        .map_or(Selection::Overview, |d| Selection::Device(d.path.clone()));
}

impl Device {
    pub(super) fn location(&self) -> String {
        self.path
            .iter()
            .map(InstanceId::as_str)
            .collect::<Vec<_>>()
            .join(" / ")
    }
}

pub(super) fn browser(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    devices: &[Device],
    state: &mut State,
    query: &str,
) -> usize {
    let mut count = 0;
    widgets::tree::scroll(ui, "installed-devices", |ui| {
        if query.is_empty() {
            widgets::inspector::caption(ui, "Installed devices");
        }
        for item in devices {
            let Definition::Assembly(model) = item.document.definition() else {
                continue;
            };
            let title = &item.document.header().name;
            let subtitle = capabilities(model).join(" · ");
            let detail = if &item.name == title {
                subtitle.clone()
            } else {
                title.clone()
            };
            let path = item.location();
            if !workspace::matches(query, &format!("{} {title} {subtitle} {path}", item.name)) {
                continue;
            }
            count += 1;
            let selection = Selection::Device(item.path.clone());
            let response = ui
                .push_id(&item.path, |ui| {
                    widgets::tree::TreeRow {
                        label: &item.name,
                        icon: Icon::definition(Kind::Component),
                        icon_color: theme::document(Kind::Component).color(),
                        selected: state.selection == selection,
                        muted: false,
                    }
                    .editable_wrapped(ui, &detail, false)
                    .response
                })
                .inner;
            if response
                .on_hover_text(format!("{title}\n{subtitle}\n{path}"))
                .clicked()
            {
                state.select(editor, selection);
            }
        }
        if count == 0 && query.is_empty() {
            ui.weak("No devices installed.");
        }
    });
    count
}
