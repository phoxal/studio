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
            editor.construction.additional.clear();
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

pub(super) fn commands(ui: &mut egui::Ui, editor: &mut Editor) {
    sync_owner(editor);
    let writable = editor.editable();
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 44.),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            let mut page = usize::from(editor.activity.develop.page == Page::Hardware);
            let tabs = ui.make_persistent_id("develop-page");
            widgets::tabs::select(ui, tabs, &mut page, &["Software", "Hardware"]);
            editor.activity.develop.page = if page == 0 {
                Page::Software
            } else {
                Page::Hardware
            };
            if editor.activity.develop.page == Page::Software {
                if writable {
                    if system::behaviors::menu(ui, editor) {
                        super::restore_work_area(editor);
                        let mut state = std::mem::take(&mut editor.activity.develop);
                        state.select(editor, ui.ctx(), Selection::Behaviors);
                        editor.activity.develop = state;
                    }
                    crate::software_check::validate_action(ui, editor);
                }
                let (build_label, build_help) = if crate::software_check::build::building(editor) {
                    ("Building…", "View build progress or cancel the build.")
                } else {
                    ("Build", "Build the simulation application for the System’s Host.")
                };
                let build =
                    widgets::button::chrome_menu(ui, Icon::Hardware, build_label, build_help);
                widgets::submenu::popup(&build, |ui| {
                    crate::software_check::build::show(ui, editor)
                });
                if let Some((label, color)) = crate::software_check::validation_status(editor)
                    && ui
                        .add(
                            egui::Button::new(egui::RichText::new(label).color(color)).frame(false),
                        )
                        .on_hover_text("View the validation report in the Inspector.")
                        .clicked()
                {
                    let mut state = std::mem::take(&mut editor.activity.develop);
                    super::restore_work_area(editor);
                    state.select(editor, ui.ctx(), Selection::Composition);
                    editor.activity.develop = state;
                }
            }
            super::source_conflict(ui, editor);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if writable {
                    system::save_action(ui, editor);
                }
                if !editor.history.is_empty()
                    && widgets::button::icon_action(
                        ui,
                        Icon::Back,
                        "Back",
                        widgets::Action::Ordinary,
                        !editor.edit_in_progress(),
                    )
                    .clicked()
                {
                    editor.back();
                }
                if !writable {
                    let library = editor.active.as_deref().is_some_and(crate::documents::catalog_source);
                    ui.weak("Read-only").on_hover_text(if library {
                        "This Library System is open for inspection. Open a Project copy to edit it."
                    } else {
                        "This System is open for inspection."
                    });
                }
            });
        },
    );
}

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(ui::typography::semibold(14.))
            .color(theme::TEXT.color()),
    );
}

pub(super) fn show(ui: &mut egui::Ui, editor: &mut Editor) {
    let Some(doc) = editor.document() else { return };
    if editor.activity.develop.page == Page::Hardware {
        hardware::show(ui, editor, &doc);
        return;
    }
    let mut state = std::mem::take(&mut editor.activity.develop);
    let composition = Composition::read(editor, &doc);
    state.follow_source(editor, ui.ctx(), &doc, &composition);
    workspace_toolbar(ui, editor, &doc, &composition, &mut state);
    let maximized = super::work_area_maximized(editor);
    let panels = [
        !maximized && !state.browser_collapsed,
        !maximized && !state.inspector_collapsed,
    ];
    if state.table {
        table_workspace(ui, editor, &doc, &composition, &mut state, panels);
    } else {
        graph_workspace(ui, editor, &doc, &composition, &mut state, panels);
    }
    editor.activity.develop = state;
}

fn workspace_toolbar(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    doc: &SourceDocument,
    composition: &Composition,
    state: &mut State,
) {
    let maximized = super::work_area_maximized(editor);
    egui::Panel::top("composition-view-bar")
        .frame(
            widgets::surface::Surface::Chrome
                .frame()
                .inner_margin(egui::Margin::symmetric(10, 4)),
        )
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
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
                heading(ui, "Composition");
                ui.separator();
                let tabs = ui.make_persistent_id("composition-view");
                if let Some(view) = widgets::tabs::inline(
                    ui,
                    tabs,
                    usize::from(state.table),
                    &[("Graph", "Graph"), ("Table", "Table")],
                ) {
                    state.table = view == 1;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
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
                    if !state.table {
                        state.filters.menu(ui, &state.selection, composition);
                    }
                    if editor.editable()
                        && widgets::button::toolbar_icon(
                            ui,
                            Icon::Plus,
                            "Add connection",
                            "Choose an output and compatible input.",
                            None,
                            !editor.edit_in_progress(),
                        )
                        .clicked()
                    {
                        super::restore_work_area(editor);
                        state.select(editor, ui.ctx(), Selection::NewConnection);
                        connections::begin_add(ui.ctx(), editor, doc, None, None);
                    }
                });
            });
        });
}

fn table_workspace(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    doc: &SourceDocument,
    composition: &Composition,
    state: &mut State,
    [browser_visible, inspector_visible]: [bool; 2],
) {
    if browser_visible {
        egui::Panel::left("development-browser")
            .default_size(204.)
            .size_range(164.0..=300.)
            .resizable(true)
            .frame(
                widgets::surface::Surface::Structure
                    .frame()
                    .inner_margin(egui::Margin::symmetric(10, 8)),
            )
            .show(ui, |ui| browser::show(ui, editor, composition, state));
    }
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
    panels: [bool; 2],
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
        .frame(widgets::surface::Surface::Canvas.frame())
        .show(ui, |ui| {
            graph::show(
                ui,
                graph_state,
                diagram,
                Some(&state.selection),
                filtered,
                editor.editable() && !editor.edit_in_progress(),
                panels,
            )
        })
        .inner;
    let canvas = graph_state
        .viewport
        .expect("the graph allocated its canvas");
    if panels[0] {
        WorkspacePanel::Browser.show(
            ui.ctx(),
            canvas,
            egui::Id::new("development-browser"),
            ui.is_enabled(),
            |ui| browser::show(ui, editor, composition, state),
        );
    }
    if panels[1] {
        WorkspacePanel::Inspector.show(
            ui.ctx(),
            canvas,
            egui::Id::new("development-inspector"),
            ui.is_enabled(),
            |ui| inspector::show(ui, editor, doc, composition, state),
        );
    }
    match action {
        Some(graph::Action::Select(selection)) => state.select(editor, ui.ctx(), selection),
        Some(graph::Action::Connect { output, input })
            if editor.editable() && !editor.edit_in_progress() =>
        {
            use phoxal::port::Direction;
            if let Some(output) = diagram.reference(&output, Direction::Output) {
                let input =
                    input.and_then(|endpoint| diagram.reference(&endpoint, Direction::Input));
                super::restore_work_area(editor);
                state.select(editor, ui.ctx(), Selection::NewConnection);
                connections::begin_add(ui.ctx(), editor, doc, Some(&output), input.as_ref());
            }
        }
        _ => {}
    }
}
