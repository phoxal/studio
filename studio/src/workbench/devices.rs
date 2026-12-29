//! Physical device capabilities, individual controls, and separate diagnostics.
mod catalog;
mod connections;
mod diagnostics;
mod hardware;
mod payload;
#[cfg(test)]
mod qualification;
use super::workspace;

use super::{activity::Activity, system};
use crate::{
    app::Editor,
    source::{Kind, SourceDocument},
    ui::{self, icons::Icon, theme, widgets},
};
use bevy_egui::egui;
use phoxal::model::identity::{InstanceId, ObjectId};
use std::path::PathBuf;

#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
enum Selection {
    #[default]
    Overview,
    Device(Vec<InstanceId>),
    Behavior(ObjectId),
    Controller,
    Connection(ObjectId),
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
enum Page {
    #[default]
    Capabilities,
    Hardware,
    Diagnostics,
}

#[derive(Default)]
pub(super) struct State {
    owner: Option<(PathBuf, PathBuf, Vec<InstanceId>)>,
    page: Page,
    connection: Option<connections::Form>,
    selection: Selection,
    cable: Option<hardware::CableDraft>,
    interfaces: hardware::InterfaceList,
    gpio: hardware::GpioRequirements,
}

impl State {
    fn select(&mut self, editor: &mut Editor, target: Selection) {
        if self.selection != target {
            self.connection = None;
            connections::cancel(editor);
        }
        super::clear_inspection(editor);
        let selected = match &target {
            Selection::Device(path) => path.first().and_then(|id| ObjectId::new(id.as_str()).ok()),
            Selection::Connection(id) => Some(id.clone()),
            _ => None,
        };
        if let Some(id) = selected
            && editor.selected() != Some(&id)
        {
            editor.select(id);
        } else if matches!(&target, Selection::Device(path) if path.is_empty())
            && let Some(session) = editor.session.as_mut()
        {
            session.selection = None;
            editor.construction.clear_selection();
        }
        self.selection = target;
    }
}
pub(super) fn active(editor: &Editor, activity: Activity) -> bool {
    activity == Activity::Devices
        && editor
            .document()
            .is_some_and(|doc| doc.kind().is_assembly())
}

pub(super) fn software_active(editor: &Editor) -> bool {
    active(editor, Activity::current(editor)) && editor.activity.devices.page == Page::Diagnostics
}

fn sync_owner(editor: &mut Editor) {
    let owner = editor
        .active
        .clone()
        .zip(editor.session.as_ref().map(|session| session.entry.clone()))
        .map(|(source, session)| (session, source, editor.occurrence.clone()));
    if editor.activity.devices.owner != owner {
        editor.activity.devices = State {
            owner,
            ..Default::default()
        };
    }
}

pub(super) fn has_cable_draft(editor: &Editor) -> bool {
    editor.activity.devices.cable.is_some()
}

pub(super) fn target_setup(editor: &Editor) -> Option<String> {
    if editor.document()?.kind() != Kind::System || editor.resolved.is_none() {
        return None;
    }
    match hardware::target::selected_board(editor) {
        None => Some("Choose a System Host before building for hardware.".into()),
        Some((host, board)) if board.target.is_none() => Some(format!(
            "{host} is configured for simulation only. Choose a physical target in its Host Component."
        )),
        _ => None,
    }
}

pub(super) fn configure_host(editor: &mut Editor, ctx: &egui::Context) {
    Activity::Devices.switch_here(editor);
    if Activity::current(editor) == Activity::Devices {
        reveal_hardware(editor);
        ctx.request_repaint();
    }
}

pub(super) fn reveal_hardware(editor: &mut Editor) {
    sync_owner(editor);
    super::clear_inspection(editor);
    editor.activity.devices.page = Page::Hardware;
}

#[derive(Clone)]
pub(super) enum SearchTarget {
    Behavior(ObjectId),
    Driver(Vec<InstanceId>),
    Controller,
    Connection(ObjectId),
}
pub(super) fn reveal_search_target(
    editor: &mut Editor,
    ctx: &egui::Context,
    target: &SearchTarget,
) {
    sync_owner(editor);
    let target = match target {
        SearchTarget::Behavior(id) => Selection::Behavior(id.clone()),
        SearchTarget::Driver(path) => Selection::Device(path.clone()),
        SearchTarget::Controller => Selection::Controller,
        SearchTarget::Connection(id) => Selection::Connection(id.clone()),
    };
    let mut state = std::mem::take(&mut editor.activity.devices);
    state.page = Page::Diagnostics;
    state.select(editor, target);
    super::restore_work_area(editor);
    editor.activity.devices = state;
    ctx.request_repaint();
}
fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(ui::typography::semibold(14.))
            .color(theme::TEXT.color()),
    );
}

fn software_commands(ui: &mut egui::Ui, editor: &mut Editor) {
    if editor.editable() {
        crate::software_check::validate_action(ui, editor);
    }
    let (label, help) = if crate::software_check::build::building(editor) {
        ("Building…", "View build progress or cancel the build.")
    } else {
        (
            "Build",
            "Build the simulation application for the System’s Host.",
        )
    };
    let build = widgets::button::chrome_menu(ui, Icon::Hardware, label, help);
    widgets::submenu::popup(&build, |ui| crate::software_check::build::show(ui, editor));
}

pub(super) fn show(ui: &mut egui::Ui, editor: &mut Editor) {
    let Some(doc) = editor.document() else { return };
    let system = doc.kind() == Kind::System;
    sync_owner(editor);
    let mut state = std::mem::take(&mut editor.activity.devices);
    let devices = catalog::devices(editor, &doc);
    if state.page == Page::Capabilities {
        catalog::follow(editor, &devices, &mut state);
    }
    let mut manual = false;
    ui.push_id(state.owner.clone(), |ui| {
        workspace::browser(ui, editor, |ui, editor, query| {
            if state.cable.is_some() || crate::integration_ui::has_draft(editor) {
                ui.disable();
            }
            catalog::browser(ui, editor, &devices, &mut state, query)
        });
        if editor.activity.panels.preview.is_some() {
            workspace::inspector(ui, editor, |_, _| {});
        }
        workspace::toolbar(ui, editor, |ui, editor| {
            let pages = if system {
                &["Capabilities", "Hardware", "Diagnostics"][..]
            } else {
                &["Capabilities", "Setup"][..]
            };
            let selected = match state.page {
                Page::Capabilities => 0,
                Page::Hardware => 1,
                Page::Diagnostics => 2,
            };
            if let Some(index) = ui
                .add_enabled_ui(
                    state.cable.is_none() && !crate::integration_ui::has_draft(editor),
                    |ui| workspace::views(ui, pages, selected),
                )
                .inner
            {
                state.page = match index {
                    0 => Page::Capabilities,
                    1 => Page::Hardware,
                    _ => Page::Diagnostics,
                };
                if state.page != Page::Diagnostics {
                    state.connection = None;
                    connections::cancel(editor);
                }
                super::clear_inspection(editor);
            }
            ui.add_space(8.);
            if state.page == Page::Capabilities {
                let loading = editor.assets.is_loading();
                let ready = !loading
                    && crate::try_system::available(editor)
                    && !editor.has_editor_draft()
                    && editor.graph.as_ref().is_some_and(|g| {
                        g.bodies
                            .keys()
                            .any(|id| id.scope.starts_with(&editor.occurrence))
                    });
                manual = widgets::button::icon_action(
                    ui,
                    Icon::Play,
                    "Try manually",
                    widgets::Action::Primary,
                    ready,
                )
                .on_hover_text("Run this assembly in simulation with its programs off.")
                .on_disabled_hover_text(if loading {
                    "Preparing the assembly geometry…"
                } else {
                    "Add a physical body, finish active edits and close other previews first."
                })
                .clicked();
            } else if state.page == Page::Diagnostics {
                software_commands(ui, editor);
            } else if state.cable.is_some() {
                ui.weak("Apply or cancel the cable to switch views.");
            }
        });
        if state.page != Page::Hardware || !system {
            egui::CentralPanel::default()
                .frame(
                    widgets::surface::Surface::Canvas
                        .frame()
                        .inner_margin(egui::Margin::symmetric(20, 16)),
                )
                .show(ui, |ui| {
                    if state.page == Page::Diagnostics
                        && connections::edit_form(ui, editor, &doc, &mut state.connection)
                    {
                        return;
                    }
                    egui::ScrollArea::vertical()
                        .id_salt(("device-detail", state.page, &state.selection))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.set_max_width(ui.available_width().min(720.));
                            match state.page {
                                Page::Capabilities => {
                                    catalog::detail(ui, editor, &doc, &devices, &mut state)
                                }
                                Page::Hardware => system::component_setup(ui, editor, &doc),
                                Page::Diagnostics => {
                                    diagnostics::show(ui, editor, &doc, &devices, &mut state)
                                }
                            }
                        });
                });
        }
        let hardware = state.page == Page::Hardware && system;
        editor.activity.devices = state;
        if hardware {
            hardware::show(ui, editor, &doc);
        }
    });
    if manual {
        editor.request(crate::app::Intent::ManualSimulation);
    }
}
