//! Software composition and authored hardware setup for the active System.
mod browser;
mod connections;
mod filters;
mod graph;
mod hardware;
mod inspector;
mod model;
mod payload;
#[cfg(test)]
mod qualification;

use super::{activity::Activity, system};
use crate::{
    app::Editor,
    source::{Kind, SourceDocument},
    ui::{self, icons::Icon, panels::WorkspacePanel, theme, widgets},
};
use bevy_egui::egui;
use model::{Composition, Edge, EdgeId, Node, NodeKey, Port};
use phoxal::model::identity::{InstanceId, ObjectId};
use std::path::PathBuf;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
enum Selection {
    #[default]
    Composition,
    Behaviors,
    Drivers,
    Component(InstanceId),
    Controller,
    Node(NodeKey),
    Connection(ObjectId),
    PublicMapping(String),
    NewConnection,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Software,
    Hardware,
}

#[derive(Default)]
pub(super) struct State {
    owner: Option<(PathBuf, PathBuf, Vec<InstanceId>)>,
    page: Page,
    selection: Selection,
    cable: Option<hardware::CableDraft>,
    interfaces: hardware::InterfaceList,
    gpio: hardware::GpioRequirements,
    graph: graph::State,
    filtered_graph: graph::State,
    filters: filters::Filters,
    table: bool,
    browser_collapsed: bool,
    inspector_collapsed: bool,
    behaviors_collapsed: bool,
    drivers_collapsed: bool,
}

impl State {
    fn connect(
        &mut self,
        editor: &mut Editor,
        ctx: &egui::Context,
        document: &SourceDocument,
        output: Option<&crate::source::PortReference>,
        input: Option<&crate::source::PortReference>,
    ) {
        super::restore_work_area(editor);
        self.select(editor, ctx, Selection::NewConnection);
        connections::begin_add(ctx, editor, document, output, input);
    }

    fn select(&mut self, editor: &mut Editor, ctx: &egui::Context, selection: Selection) {
        let object = match &selection {
            Selection::Connection(id) => Some(id.as_str()),
            Selection::Node(NodeKey::Driver(path)) => path.first().map(InstanceId::as_str),
            Selection::Component(id) => Some(id.as_str()),
            _ => None,
        };
        if let Some(id) = object {
            if editor.selected().map(ObjectId::as_str) != Some(id) {
                editor.select(ObjectId::new(id).expect("valid authored object ID"));
            }
        } else if let Some(session) = &mut editor.session {
            session.selection = None;
            editor.construction.clear_selection();
        }
        self.reveal(editor, ctx, selection);
    }

    fn reveal(&mut self, editor: &mut Editor, ctx: &egui::Context, selection: Selection) {
        if selection != self.selection {
            connections::cancel(ctx, editor);
        }
        self.inspector_collapsed = false;
        if matches!(
            selection,
            Selection::Node(NodeKey::Driver(_)) | Selection::Component(_)
        ) {
            self.drivers_collapsed = false;
        }
        if matches!(selection, Selection::Node(NodeKey::Behavior(_))) {
            self.behaviors_collapsed = false;
        }
        self.selection = selection;
        ctx.request_repaint();
    }

    fn follow_source(
        &mut self,
        editor: &mut Editor,
        ctx: &egui::Context,
        document: &SourceDocument,
        composition: &Composition,
    ) {
        let selection = match editor.selected() {
            Some(id)
                if composition.edges.iter().any(
                    |edge| matches!(&edge.id, EdgeId::Connection(connection) if connection == id),
                ) =>
            {
                Selection::Connection(id.clone())
            }
            Some(id) => {
                let child = document
                    .definition()
                    .children()
                    .iter()
                    .find(|child| child.id.as_str() == id.as_str());
                match child {
                    Some(child) => {
                        let mut drivers = composition.drivers(Some(&child.id));
                        if let Selection::Node(current) = &self.selection
                            && drivers.clone().any(|node| &node.key == current)
                        {
                            return;
                        }
                        match (drivers.next(), drivers.next()) {
                            (Some(only), None) => Selection::Node(only.key.clone()),
                            _ => Selection::Component(child.id.clone()),
                        }
                    }
                    None => Selection::Composition,
                }
            }
            None if matches!(
                self.selection,
                Selection::Component(_)
                    | Selection::Node(NodeKey::Driver(_))
                    | Selection::Connection(_)
            ) =>
            {
                Selection::Composition
            }
            None => return,
        };
        if selection != self.selection {
            self.reveal(editor, ctx, selection);
        }
    }
}

pub(super) fn active(editor: &Editor, activity: Activity) -> bool {
    activity == Activity::Develop
        && editor
            .document()
            .is_some_and(|doc| doc.kind() == Kind::System)
}

pub(super) fn software_active(editor: &Editor) -> bool {
    active(editor, Activity::current(editor)) && editor.activity.develop.page == Page::Software
}

fn sync_owner(editor: &mut Editor) {
    let owner = editor
        .active
        .clone()
        .zip(editor.session.as_ref().map(|session| session.entry.clone()))
        .map(|(source, session)| (session, source, editor.occurrence.clone()));
    if editor.activity.develop.owner != owner {
        editor.activity.develop = State {
            owner,
            ..Default::default()
        };
    }
}

pub(super) fn has_cable_draft(editor: &Editor) -> bool {
    editor.activity.develop.cable.is_some()
}

pub(super) fn reveal_hardware(editor: &mut Editor) {
    sync_owner(editor);
    editor.activity.develop.page = Page::Hardware;
}

#[derive(Clone)]
pub(super) enum SearchTarget {
    Behavior(ObjectId),
    Driver(Vec<InstanceId>),
    Controller { executable: bool },
    Connection(ObjectId),
}

pub(super) fn reveal_search_target(
    editor: &mut Editor,
    ctx: &egui::Context,
    target: &SearchTarget,
) {
    sync_owner(editor);
    let selection = match target {
        SearchTarget::Behavior(id) => Selection::Node(NodeKey::Behavior(id.clone())),
        SearchTarget::Driver(scope) => Selection::Node(NodeKey::Driver(scope.clone())),
        SearchTarget::Controller { executable: true } => Selection::Node(NodeKey::Controller),
        SearchTarget::Controller { executable: false } => Selection::Controller,
        SearchTarget::Connection(id) => Selection::Connection(id.clone()),
    };
    let mut state = std::mem::take(&mut editor.activity.develop);
    state.page = Page::Software;
    super::restore_work_area(editor);
    state.select(editor, ctx, selection);
    editor.activity.develop = state;
}

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(ui::typography::semibold(14.))
            .color(theme::TEXT.color()),
    );
}

fn add_controller_action(ui: &mut egui::Ui, editor: &mut Editor, state: &mut State) {
    let ready = editor.editable() && editor.recovery.is_none() && !editor.edit_in_progress();
    let action = widgets::button::icon_action(
        ui,
        Icon::Plus,
        "Add Controller",
        widgets::Action::Ordinary,
        ready,
    )
    .on_hover_text("Create the System’s Rust Controller and open its source.")
    .on_disabled_hover_text("Finish the current edit before adding a Controller.");
    if !action.clicked() {
        return;
    }
    if let Err(error) = create_controller(editor, state, ui.ctx()) {
        editor.fail(error);
    }
}

fn create_controller(
    editor: &mut Editor,
    state: &mut State,
    ctx: &egui::Context,
) -> Result<(), String> {
    let owner = editor.active.clone().ok_or("Open a System first.")?;
    if editor
        .session
        .as_ref()
        .is_none_or(|session| session.entry != owner)
    {
        editor.open_in_tab(crate::app::Intent::Open(owner.clone()))?;
    }
    editor.verify_write_owner()?;
    let manifest = editor
        .session
        .as_mut()
        .ok_or("The System is closed.")?
        .add_rust_controller()?;
    editor.refresh()?;
    editor.persist_recovery()?;
    state.select(editor, ctx, Selection::Node(NodeKey::Controller));
    super::source_editor::open(editor, &owner, &manifest)
}

fn software_commands(ui: &mut egui::Ui, editor: &mut Editor, state: &mut State) {
    if editor.editable() {
        if system::behaviors::menu(ui, editor) {
            super::restore_work_area(editor);
            state.select(editor, ui.ctx(), Selection::Behaviors);
        }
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

fn toolbar(
    root: &mut egui::Ui,
    editor: &mut Editor,
    doc: &SourceDocument,
    state: &mut State,
) -> Option<Composition> {
    egui::Panel::top("development-toolbar")
        .frame(
            widgets::surface::Surface::Chrome
                .frame()
                .inner_margin(egui::Margin::symmetric(8, 0)),
        )
        .show(root, |ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 44.),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    let tabs = ui.make_persistent_id("develop-page");
                    if let Some(page) = widgets::tabs::inline(
                        ui,
                        tabs,
                        usize::from(state.page == Page::Hardware),
                        &[("Software", "Software"), ("Hardware", "Hardware")],
                    ) {
                        state.page = if page == 0 {
                            Page::Software
                        } else {
                            Page::Hardware
                        };
                    }
                    if !editor.editable() {
                        ui.weak("Read-only")
                            .on_hover_text("This System is open for inspection.");
                    }
                    super::source_conflict(ui, editor);
                    if state.page == Page::Hardware {
                        return None;
                    }

                    let composition = Composition::read(editor, doc);
                    state.follow_source(editor, ui.ctx(), doc, &composition);
                    ui.separator();
                    let view = ui.make_persistent_id("composition-view");
                    if let Some(index) = widgets::tabs::inline(
                        ui,
                        view,
                        usize::from(state.table),
                        &[("Graph", "Graph"), ("Table", "Table")],
                    ) {
                        state.table = index == 1;
                    }
                    let maximized = super::work_area_maximized(editor);
                    if !maximized
                        && state.browser_collapsed
                        && widgets::button::toolbar_icon(
                            ui,
                            Icon::PanelLeft,
                            "Show Development Browser",
                            "Browse the System's software.",
                            None,
                            true,
                        )
                        .clicked()
                    {
                        state.browser_collapsed = false;
                    }
                    if !maximized
                        && state.inspector_collapsed
                        && widgets::button::toolbar_icon(
                            ui,
                            Icon::PanelRight,
                            "Show Inspector",
                            "Inspect the selected object.",
                            None,
                            true,
                        )
                        .clicked()
                    {
                        state.inspector_collapsed = false;
                    }
                    if !state.table && (!composition.nodes.is_empty() || state.filters.active()) {
                        state.filters.menu(ui, &state.selection, &composition);
                    }
                    if editor.editable()
                        && !composition.nodes.is_empty()
                        && widgets::button::toolbar_icon(
                            ui,
                            Icon::Connect,
                            "Add connection",
                            "Choose an output and compatible input.",
                            None,
                            !editor.edit_in_progress(),
                        )
                        .clicked()
                    {
                        state.connect(editor, ui.ctx(), doc, None, None);
                    }
                    ui.separator();
                    if (state.browser_collapsed || maximized)
                        && editor.editable()
                        && composition.node(&NodeKey::Controller).is_none()
                    {
                        add_controller_action(ui, editor, state);
                    }
                    software_commands(ui, editor, state);
                    if let Some((label, color)) = crate::software_check::validation_status(editor) {
                        let needed = widgets::button::action_size(ui, label).x;
                        let help = "View the validation report in the Inspector.";
                        let status = if ui.available_width() >= needed {
                            ui.add(
                                egui::Button::new(egui::RichText::new(label).color(color))
                                    .frame(false),
                            )
                            .on_hover_text(help)
                        } else {
                            let icon = if color == theme::ERROR.color() {
                                Icon::Error
                            } else {
                                Icon::Info
                            };
                            widgets::button::toolbar_icon(ui, icon, label, help, None, true)
                        };
                        if status.clicked() {
                            super::restore_work_area(editor);
                            state.select(editor, ui.ctx(), Selection::Composition);
                        }
                    }
                    Some(composition)
                },
            )
            .inner
        })
        .inner
}

pub(super) fn show(ui: &mut egui::Ui, editor: &mut Editor) {
    let Some(doc) = editor.document() else { return };
    sync_owner(editor);
    let mut state = std::mem::take(&mut editor.activity.develop);
    let Some(composition) = toolbar(ui, editor, &doc, &mut state) else {
        editor.activity.develop = state;
        hardware::show(ui, editor, &doc);
        return;
    };
    let maximized = super::work_area_maximized(editor);
    if !maximized && !state.browser_collapsed {
        egui::Panel::left("development-browser")
            .default_size(204.)
            .size_range(164.0..=300.)
            .resizable(true)
            .frame(
                widgets::surface::Surface::Structure
                    .frame()
                    .inner_margin(egui::Margin::symmetric(10, 8)),
            )
            .show(ui, |ui| browser::show(ui, editor, &composition, &mut state));
    }
    let inspector_visible = !maximized && !state.inspector_collapsed;
    if state.table {
        table_workspace(
            ui,
            editor,
            &doc,
            &composition,
            &mut state,
            inspector_visible,
        );
    } else {
        graph_workspace(
            ui,
            editor,
            &doc,
            &composition,
            &mut state,
            inspector_visible,
        );
    }
    editor.activity.develop = state;
}

fn table_workspace(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    doc: &SourceDocument,
    composition: &Composition,
    state: &mut State,
    inspector_visible: bool,
) {
    if inspector_visible {
        egui::Panel::right("development-inspector")
            .default_size(270.)
            .size_range(210.0..=360.)
            .resizable(true)
            .frame(
                widgets::surface::Surface::Properties
                    .frame()
                    .inner_margin(egui::Margin::symmetric(10, 8)),
            )
            .show(ui, |ui| {
                inspector::show(ui, editor, doc, composition, state)
            });
    }
    egui::CentralPanel::default()
        .frame(
            widgets::surface::Surface::Canvas
                .frame()
                .inner_margin(egui::Margin::symmetric(12, 8)),
        )
        .show(ui, |ui| {
            if let Some(id) = connections::table(ui, editor, doc, composition) {
                state.select(editor, ui.ctx(), Selection::Connection(id));
            }
        });
}

fn graph_workspace(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    doc: &SourceDocument,
    composition: &Composition,
    state: &mut State,
    inspector_visible: bool,
) {
    let mut filtered_composition;
    let filtered = state.filters.active();
    let (graph_state, diagram) = if filtered {
        filtered_composition = composition.clone();
        state.filters.apply(&mut filtered_composition);
        (&mut state.filtered_graph, &filtered_composition)
    } else {
        (&mut state.graph, composition)
    };
    let action = egui::CentralPanel::default()
        .frame(
            widgets::surface::Surface::Canvas
                .frame()
                .fill(theme::GRAPH_CANVAS.color()),
        )
        .show(ui, |ui| {
            graph::show(
                ui,
                graph_state,
                diagram,
                Some(&state.selection),
                filtered,
                editor.editable() && !editor.edit_in_progress(),
            )
        })
        .inner;
    let canvas = graph_state
        .viewport
        .expect("the graph allocated its canvas");
    let empty_overview = composition.nodes.is_empty()
        && state.selection == Selection::Composition
        && crate::software_check::validation_status(editor).is_none();
    if inspector_visible && !empty_overview {
        let panel = if matches!(
            state.selection,
            Selection::NewConnection | Selection::Connection(_)
        ) {
            WorkspacePanel::Inspector
        } else {
            WorkspacePanel::GraphInspector
        };
        panel.show(
            ui.ctx(),
            canvas,
            egui::Id::new("development-inspector"),
            ui.is_enabled(),
            |ui| inspector::show(ui, editor, doc, composition, state),
        );
    }
    match action {
        Some(graph::Action::Open(key)) => {
            state.select(editor, ui.ctx(), Selection::Node(key.clone()));
            if let Some(owner) = composition.node(&key).and_then(|node| node.source.as_ref())
                && let Some(document) = editor
                    .resolved
                    .as_ref()
                    .and_then(|r| r.definitions.get(owner))
                && let Some(manifest) = phoxal_project::rust_manifest(owner, &document.document)
                && let Err(error) = crate::code_editor::open(editor, owner, &manifest)
            {
                editor.fail(error);
            }
        }
        Some(graph::Action::Select(selection)) => state.select(editor, ui.ctx(), selection),
        Some(graph::Action::Connect { output, input })
            if editor.editable() && !editor.edit_in_progress() =>
        {
            use phoxal::port::Direction;
            if let Some(output) = diagram.reference(&output, Direction::Output) {
                let input =
                    input.and_then(|endpoint| diagram.reference(&endpoint, Direction::Input));
                state.connect(editor, ui.ctx(), doc, Some(&output), input.as_ref());
            }
        }
        _ => {}
    }
}
