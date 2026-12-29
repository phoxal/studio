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
use super::workspace;

use super::{activity::Activity, system};
use crate::{
    app::Editor,
    source::{Kind, SourceDocument},
    ui::{self, icons::Icon, theme, widgets},
};
use bevy_egui::egui;
use model::{Composition, Edge, EdgeId, Node, NodeKey, Port};
use phoxal::model::identity::{InstanceId, ObjectId};
use std::path::PathBuf;

#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
enum Selection {
    #[default]
    Composition,
    Host,
    Wiring,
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

// These actions can park the entire document. Run them after returning its panel state.
enum Intent {
    AddController,
    Simulate,
    Hardware,
    Software,
}

#[derive(Default)]
pub(super) struct State {
    owner: Option<(PathBuf, PathBuf, Vec<InstanceId>)>,
    page: Page,
    intent: Option<Intent>,
    connection: Option<connections::Form>,
    selection: Selection,
    cable: Option<hardware::CableDraft>,
    interfaces: hardware::InterfaceList,
    gpio: hardware::GpioRequirements,
    graph: graph::State,
    filtered_graph: graph::State,
    filters: filters::Filters,
    table: bool,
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
        editor.preferences.inspector_hidden = false;
        self.select(editor, ctx, Selection::NewConnection);
        self.connection = connections::begin_add(editor, document, output, input);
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
        super::clear_inspection(editor);
        if selection != self.selection {
            self.connection = None;
            connections::cancel(editor);
        }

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
    Activity::Develop.switch_here(editor);
    if Activity::current(editor) == Activity::Develop {
        reveal_hardware(editor);
        let mut state = std::mem::take(&mut editor.activity.develop);
        state.select(editor, ctx, Selection::Host);
        editor.activity.develop = state;
    }
}

pub(super) fn reveal_hardware(editor: &mut Editor) {
    sync_owner(editor);
    super::source_editor::return_to_workspace(editor);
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
    super::source_editor::return_to_workspace(editor);
    editor.preferences.inspector_hidden = false;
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

fn add_controller_action(ui: &mut egui::Ui, editor: &mut Editor, state: &mut State, compact: bool) {
    let ready = editor.editable() && editor.recovery.is_none() && !editor.edit_in_progress();
    let help = "Creates a Rust package on disk and opens it. Save the System to keep the Controller reference.";
    let action = if compact {
        widgets::button::toolbar_icon(ui, Icon::Plus, "Add Controller", help, None, ready)
    } else {
        widgets::button::icon_action(
            ui,
            Icon::Plus,
            "Add Controller",
            widgets::Action::Ordinary,
            ready,
        )
        .on_hover_text(help)
    }
    .on_disabled_hover_text("Finish the current edit before adding a Controller.");
    if !action.clicked() {
        return;
    }
    editor.preferences.inspector_hidden = false;
    super::restore_work_area(editor);
    state.select(editor, ui.ctx(), Selection::Controller);
}

pub(super) fn finish_frame(editor: &mut Editor, ctx: &egui::Context) {
    match editor.activity.develop.intent.take() {
        Some(Intent::AddController) => {
            if let Err(error) = create_controller(editor, ctx) {
                editor.fail(error);
            }
        }
        Some(Intent::Simulate) => super::activity::Phase::Simulate.select(editor),
        Some(Intent::Hardware) => reveal_hardware(editor),
        Some(Intent::Software) => {
            editor.activity.develop.page = Page::Software;
            super::source_editor::return_to_workspace(editor);
        }
        None => {}
    }
}

fn create_controller(editor: &mut Editor, ctx: &egui::Context) -> Result<(), String> {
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
    reveal_search_target(editor, ctx, &SearchTarget::Controller { executable: true });
    super::source_editor::open(editor, &owner, &manifest)
}

fn behavior_menu(ui: &mut egui::Ui, editor: &mut Editor, state: &mut State, compact: bool) {
    if system::behaviors::menu(ui, editor, compact) {
        editor.preferences.inspector_hidden = false;
        super::restore_work_area(editor);
        state.behaviors_collapsed = false;
        state.select(editor, ui.ctx(), Selection::Behaviors);
    }
}

fn software_commands(ui: &mut egui::Ui, editor: &mut Editor, state: &mut State) {
    if editor.editable() {
        if editor.preferences.structure_collapsed || super::work_area_maximized(editor) {
            behavior_menu(ui, editor, state, false);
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

pub(super) fn controller_views(ui: &mut egui::Ui, editor: &mut Editor) {
    let mut state = std::mem::take(&mut editor.activity.develop);
    page_tabs(ui, editor, &mut state, true, true);
    editor.activity.develop = state;
}

fn page_tabs(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    state: &mut State,
    source: bool,
    controller: bool,
) {
    let labels: &[&str] = if controller {
        &["Software", "Hardware", "Controller code"]
    } else {
        &["Software", "Hardware"]
    };
    let selected = if source {
        2
    } else {
        usize::from(state.page == Page::Hardware)
    };
    if let Some(page) = ui
        .add_enabled_ui(state.cable.is_none(), |ui| {
            workspace::views(ui, labels, selected)
        })
        .inner
    {
        if page == 2 {
            if let Some(owner) = editor.active.clone() {
                workspace::open_source(editor, &owner);
            }
        } else {
            state.page = if page == 0 {
                Page::Software
            } else {
                Page::Hardware
            };
            super::source_editor::return_to_workspace(editor);
        }
    }
}

fn tools(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    doc: &SourceDocument,
    composition: &Composition,
    state: &mut State,
) {
    page_tabs(
        ui,
        editor,
        state,
        false,
        composition
            .node(&NodeKey::Controller)
            .is_some_and(|node| !node.exposes_public_mappings()),
    );
    if state.cable.is_some() {
        ui.weak("Apply or cancel the cable before switching views.");
    }
    if !editor.editable() {
        ui.weak("Read-only")
            .on_hover_text("This System is open for inspection.");
    }

    if state.page == Page::Hardware {
        return;
    }

    let wide = ui.available_width() >= 555.;
    let view_width = if wide { 148. } else { 68. };
    let rect = ui.available_rect_before_wrap();
    let mut view = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.with_min_x(rect.right() - view_width))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let id = view.make_persistent_id("composition-view");
    if let Some(index) = widgets::tabs::row(
        &mut view,
        id,
        usize::from(state.table),
        &[true; 2],
        |ui, i, active| {
            let (icon, label) = [(Icon::System, "Graph"), (Icon::Grid, "Table")][i];
            widgets::button::toolbar_glyph(
                ui,
                label,
                label,
                Some(active),
                true,
                egui::vec2(if wide { 72. } else { 32. }, 30.),
                |p, c, color| {
                    ui::icons::paint_sized(
                        p,
                        c - egui::vec2(if wide { 20. } else { 0. }, 0.),
                        icon,
                        color,
                        15.,
                    );
                    if wide {
                        p.text(
                            c + egui::vec2(10., 0.),
                            egui::Align2::CENTER_CENTER,
                            label,
                            egui::FontId::proportional(12.),
                            color,
                        );
                    }
                },
            )
        },
    ) {
        state.table = index == 1;
    }
    let mut commands = ui.new_child(
        egui::UiBuilder::new().max_rect(rect.with_max_x(rect.right() - view_width - 6.)),
    );
    egui::ScrollArea::horizontal()
        .id_salt("software-commands")
        .show(&mut commands, |ui| {
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                software_tools(ui, editor, doc, composition, state);
            });
        });
}

fn software_tools(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    doc: &SourceDocument,
    composition: &Composition,
    state: &mut State,
) {
    let maximized = super::work_area_maximized(editor);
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
    if (editor.preferences.structure_collapsed || maximized)
        && editor.editable()
        && composition.node(&NodeKey::Controller).is_none()
    {
        add_controller_action(ui, editor, state, false);
    }
    software_commands(ui, editor, state);
    if !state.table && (!composition.nodes.is_empty() || state.filters.active()) {
        state.filters.menu(ui, &state.selection, composition);
    }
    if let Some((label, color)) = crate::software_check::validation_status(editor) {
        let needed = widgets::button::action_size(ui, label).x;
        let help = "View the validation report in the Inspector.";
        let status = if ui.available_width() >= needed + 350. {
            ui.add(egui::Button::new(egui::RichText::new(label).color(color)).frame(false))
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
            editor.preferences.inspector_hidden = false;
            state.select(editor, ui.ctx(), Selection::Composition);
        }
    }
}

pub(super) fn show(ui: &mut egui::Ui, editor: &mut Editor) {
    let Some(doc) = editor.document() else { return };
    sync_owner(editor);
    let composition = Composition::read(editor, &doc);
    let Some(owner) = editor.active.clone() else {
        return;
    };
    ui.push_id(&owner, |ui| {
        let mut state = std::mem::take(&mut editor.activity.develop);
        state.follow_source(editor, ui.ctx(), &doc, &composition);
        panels(ui, editor, &doc, &composition, &mut state, |_, _, _| 0);
        workspace::toolbar(ui, editor, |ui, editor| {
            tools(ui, editor, &doc, &composition, &mut state)
        });
        let hardware = state.page == Page::Hardware;
        if !hardware {
            if state.table {
                egui::CentralPanel::default()
                    .frame(
                        widgets::surface::Surface::Canvas
                            .frame()
                            .inner_margin(egui::Margin::symmetric(12, 8)),
                    )
                    .show(ui, |ui| {
                        if let Some(id) =
                            connections::table(ui, editor, &doc, &composition, &state.selection)
                        {
                            state.select(editor, ui.ctx(), Selection::Connection(id));
                        }
                    });
            } else {
                graph_workspace(ui, editor, &doc, &composition, &mut state);
            }
        }
        editor.activity.develop = state;
        if hardware {
            hardware::show(ui, editor, &doc);
        }
    });
}

pub(super) fn controller_panels(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    doc: &SourceDocument,
    files: impl FnOnce(&mut egui::Ui, &mut Editor, &str) -> usize,
) {
    sync_owner(editor);
    let mut state = std::mem::take(&mut editor.activity.develop);
    let composition = Composition::read(editor, doc);
    panels(ui, editor, doc, &composition, &mut state, files);
    editor.activity.develop = state;
}

fn panels(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    doc: &SourceDocument,
    composition: &Composition,
    state: &mut State,
    files: impl FnOnce(&mut egui::Ui, &mut Editor, &str) -> usize,
) {
    workspace::browser(ui, editor, |ui, editor, query| {
        if state.cable.is_some() {
            ui.disable();
        }
        browser::show(ui, editor, composition, state, query, files)
    });
    workspace::inspector(ui, editor, |ui, editor| {
        if state.cable.is_some() {
            ui.disable();
        }
        inspector::show(ui, editor, doc, composition, state);
    });
}

fn open_source(editor: &mut Editor, node: &Node) {
    if !node.exposes_public_mappings()
        && let Some(owner) = &node.source
    {
        if matches!(node.key, NodeKey::Controller) {
            workspace::open_source(editor, owner);
        } else {
            workspace::visit_source(editor, owner);
        }
    }
}

fn graph_workspace(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    doc: &SourceDocument,
    composition: &Composition,
    state: &mut State,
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
    match action {
        Some(graph::Action::Open(key)) => {
            state.select(editor, ui.ctx(), Selection::Node(key.clone()));
            if let Some(node) = composition.node(&key) {
                open_source(editor, node);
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
