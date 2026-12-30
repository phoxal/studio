//! Authored execution target and its compile check.
use crate::{
    app::Editor,
    resources::Origin,
    source::{Computing, Definition, Edit, SystemHost},
    ui::{self, icons::Icon, theme, widgets},
};
use bevy_egui::egui;

pub(super) fn show(ui: &mut egui::Ui, editor: &mut Editor, authored: Option<&SystemHost>) {
    choose_host(ui, editor, authored);
    let host = selected_board(editor);
    let target = host.and_then(|(_, board)| board.target.clone());
    if let Some(target) = &target {
        ui.add_space(theme::GAP);
        widgets::inspector::caption(ui, "Physical target");
        ui::host_target::system_and_architecture(ui, target);
        widgets::inspector::readout(ui, "Platform", ui::host_target::platform_name(target), "");
        ui::host_target::compiler_details(ui, target);
    } else if host.is_some() {
        ui.weak("Simulation only");
    }
    let editing_cable = editor.activity.devices.cable.is_some();
    if let Some((origin, _)) = host
        && widgets::button::icon_action(
            ui,
            Icon::Host,
            "Open Host Component…",
            widgets::Action::Ordinary,
            !editing_cable && !editor.edit_in_progress(),
        )
        .on_hover_text("Review or change the platform in the Component that owns this Host.")
        .clicked()
    {
        let origin = origin.clone();
        if let Err(error) = crate::integration_ui::open_host_component(editor, &origin) {
            editor.fail(error);
        }
        return;
    }
    ui.add_space(theme::SECTION_GAP);
    crate::software_check::hardware::show(ui, editor, target.as_ref(), editing_cable);
    ui.add_space(theme::GAP);
    ui.weak("Open Hardware Test to select a device and review authorization.");
}

fn choose_host(ui: &mut egui::Ui, editor: &mut Editor, authored: Option<&SystemHost>) {
    let mut choices = Vec::new();
    if let Some(root) = &editor.resolved {
        for (host, source) in root.system_host_candidates(&editor.occurrence) {
            let name = source.document.object_name(&host.computing);
            let reference = format!("{}/{}", host.component, host.computing);
            let label = if name == host.computing.as_str() {
                reference
            } else {
                format!("{name} · {reference}")
            };
            choices.push((host, label));
        }
    }
    let editable = editor.editable();
    let selected = match authored {
        Some(host) => choices
            .iter()
            .find(|(candidate, _)| candidate == host)
            .map_or_else(
                || format!("Unavailable · {}/{}", host.component, host.computing),
                |(_, label)| label.clone(),
            ),
        None if editable => "Choose a Host…".into(),
        None => "No Host configured".into(),
    };
    let mut next = authored.cloned();
    let label = ui
        .label(egui::RichText::new("System Host").font(ui::typography::semibold(14.)))
        .id;
    if editable {
        ui.add_enabled_ui(
            !editor.has_active_editor_draft() && (!choices.is_empty() || authored.is_some()),
            |ui| {
                widgets::form::combo(ui, "system-host", &selected, |ui| {
                    widgets::form::menu_choice(ui, &mut next, None, "No Host");
                    for (host, label) in choices.iter().cloned() {
                        widgets::form::menu_choice(ui, &mut next, Some(host), &label);
                    }
                })
                .labelled_by(label);
            },
        );
    } else {
        ui.label(&selected).labelled_by(label);
    }
    if editable && choices.is_empty() {
        ui.weak("Add a Component with Computing to select a Host.");
    }
    if !editable
        && let Some(source) = editor.active.clone()
        && !crate::documents::catalog_source(&source)
        && widgets::button::icon_action(
            ui,
            Icon::FileCode,
            "Open owning System…",
            widgets::Action::Ordinary,
            true,
        )
        .clicked()
        && let Err(error) = editor.open_independent_source(source)
    {
        editor.fail(error);
    }
    if next.as_ref() != authored
        && let Err(error) = editor.apply(&[Edit::SetSystemHost(next)])
    {
        editor.fail(error);
    }
}

pub(in crate::workbench::devices) fn selected_board(
    editor: &Editor,
) -> Option<(&Origin, &Computing)> {
    let root = editor.resolved.as_ref()?;
    let origin = root.system_host(&editor.occurrence)?;
    let occurrence = root
        .occurrences
        .iter()
        .find(|occurrence| occurrence.path.instances == origin.scope)?;
    let Definition::Assembly(component) =
        root.definitions[&occurrence.source].document.definition()
    else {
        return None;
    };
    component
        .computing
        .iter()
        .find(|board| board.id == origin.capability)
        .map(|board| (origin, board))
}
