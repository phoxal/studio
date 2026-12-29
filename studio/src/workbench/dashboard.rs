//! One inspection workspace for both targets. Layout is saved separately from
//! session data so a blueprint never persists robot readings or commands.
mod layout;
use crate::{
    analysis_ui::{
        PlotLane, SignalKey,
        charts::{TimelineWindow, Track},
    },
    app::Editor,
    run_ui::{camera_view, live_controls},
    ui::{controller, icons::Icon, panels, theme, widgets},
};
use bevy_egui::egui;
pub(crate) use layout::Layout;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use widgets::button::toolbar_icon;

const WORLD: &str = "world";
const ROBOT: &str = "controller";
const LIMIT: usize = 16;
const TOOLBAR_HEIGHT: f32 = 34.;

pub(super) struct State {
    pub reveal: bool,
    owner: String,
    focus: Option<String>,
    search: String,
    commands: Option<bool>,
    pub commands_visible: bool,
    time: TimelineWindow,
    tiles: BTreeMap<String, Tile>,
    bounds: std::ops::RangeInclusive<u64>,
    cursor: u64,
    hardware: bool,
    manual: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            reveal: false,
            owner: String::new(),
            focus: None,
            search: String::new(),
            commands: None,
            commands_visible: false,
            time: TimelineWindow::default(),
            tiles: BTreeMap::new(),
            bounds: 0..=0,
            cursor: 0,
            hardware: false,
            manual: false,
        }
    }
}

enum Source {
    World,
    Controller,
    Camera(crate::assembly::Address),
    Signal(SignalKey),
    Field,
}
struct Tile {
    name: String,
    source: Source,
    plot: Option<Track>,
}

impl Tile {
    fn new(name: &str, source: Source) -> Self {
        Self {
            name: name.into(),
            source,
            plot: None,
        }
    }
    fn group(&self) -> &'static str {
        match self.source {
            Source::World | Source::Controller => "Workspace",
            Source::Camera(_) => "Cameras",
            Source::Field => "Controller output",
            Source::Signal(_) => "Simulation signals",
        }
    }
    fn icon(&self) -> Icon {
        match self.source {
            Source::World => Icon::Box,
            Source::Controller => Icon::Hardware,
            Source::Camera(_) => Icon::View,
            _ => Icon::Experiment,
        }
    }
}
fn signal_id(key: &SignalKey) -> String {
    format!("signal/{:?}/{}/{}", key.group, key.entity, key.label)
}

pub(super) fn active(editor: &Editor) -> bool {
    !crate::scenario_ui::visual_active(editor)
        && crate::run_ui::scene_visible(editor)
        && editor.run.state.mode != crate::run::Mode::Stopped
        && editor.displayed_capture().is_some()
}

impl State {
    fn route(&self, key: &str) -> String {
        format!("inspection/{}/{key}", self.owner)
    }

    fn default_layout(&self) -> Layout {
        let data = self.tiles.contains_key(ROBOT);
        let mut ids: Vec<_> = self
            .tiles
            .iter()
            .filter(|(_, tile)| matches!(tile.source, Source::Camera(_)))
            .map(|(id, _)| id.clone())
            .take(2)
            .collect();
        if data {
            ids.push(ROBOT.into());
        }
        if !self.manual && (ids.is_empty() || self.hardware) {
            ids.extend(
                self.tiles
                    .iter()
                    .filter(|(_, t)| matches!(t.source, Source::Field | Source::Signal(_)))
                    .take(2)
                    .map(|(k, _)| k.clone()),
            );
        }
        let world = Layout::View(WORLD.into());
        if self.hardware && ids.is_empty() {
            Layout::View(ROBOT.into())
        } else if ids.is_empty() {
            world
        } else if self.hardware {
            Layout::grid(&ids, true)
        } else {
            Layout::split(true, 0.61, world, Layout::grid(&ids, false))
        }
    }

    fn signals(&mut self, editor: &Editor, selected: &[String]) {
        let Some((prepared, obs)) = editor.displayed_capture() else {
            return;
        };
        self.tiles
            .insert(WORLD.into(), Tile::new("3D view", Source::World));
        for address in obs.powered.perception.keys() {
            if let Some(model) = prepared
                .graph
                .assembly(&address.scope)
                .and_then(|a| a.perception_sensors.iter().find(|s| s.id == address.object))
                && let Some(camera) = model.camera
            {
                let kind = match camera.kind {
                    crate::source::CameraKind::Rgb => "RGB",
                    crate::source::CameraKind::Depth => "Depth",
                };
                self.tiles.insert(
                    format!("camera/{address}"),
                    Tile::new(
                        &format!("{} · {kind}", prepared.object_name(address)),
                        Source::Camera(address.clone()),
                    ),
                );
            }
        }
        let Some(trace) = &obs.trace else { return };
        let frames = trace
            .recent
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .frames
            .clone();
        let Some(latest) = frames.iter().rev().find(|f| !f.signals.is_empty()) else {
            return;
        };
        let mut chosen = BTreeMap::new();
        for signal in &latest.signals {
            let key = SignalKey::from(signal);
            let id = signal_id(&key);
            if selected.contains(&id) {
                chosen.insert(
                    (key.entity.clone(), key.group, key.label.clone()),
                    id.clone(),
                );
            }
            let title = crate::run_ui::charts::title(prepared, &key.entity);
            self.tiles.insert(
                id,
                Tile::new(&format!("{} · {title}", key.label), Source::Signal(key)),
            );
        }
        if chosen.is_empty() {
            return;
        }
        let times: Arc<[u64]> = frames.iter().map(|f| f.time_ns).collect();
        for (key, id) in chosen {
            let samples = frames
                .iter()
                .enumerate()
                .filter_map(|(i, f)| {
                    let s = f
                        .signals
                        .iter()
                        .find(|s| s.entity == key.0 && s.group == key.1 && s.label == key.2)?;
                    let valid = s
                        .reading
                        .as_ref()
                        .is_none_or(|r| r.validity == phoxal::physical::Validity::Fresh);
                    Some((i, if valid { s.value } else { f64::NAN }))
                })
                .collect();
            self.tiles.get_mut(&id).unwrap().plot = Some(Track {
                title: key.2,
                times: times.clone(),
                samples,
            });
        }
    }

    fn fields(&mut self, port: String, fields: controller::Fields, times: Vec<u64>) {
        let times: Arc<[u64]> = times.into();
        for (name, values) in fields {
            let title = controller::display_name(&name);
            let mut tile = Tile::new(&format!("{title} · {port}"), Source::Field);
            let samples = values
                .into_iter()
                .map(|(ns, v)| (times.partition_point(|&t| t < ns), v))
                .collect();
            tile.plot = Some(Track {
                title,
                times: times.clone(),
                samples,
            });
            self.tiles.insert(format!("output/{port}/{name}"), tile);
        }
    }
}

pub(super) fn simulation(ui: &mut egui::Ui, editor: &mut Editor, area: egui::Rect) -> egui::Rect {
    show(
        ui,
        editor,
        area,
        false,
        live_controls::visible(editor),
        live_controls::fields(editor),
    )
}

pub(super) fn show(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    area: egui::Rect,
    hardware: bool,
    robot: bool,
    fields: controller::OutputTracks,
) -> egui::Rect {
    let mut state = std::mem::take(&mut editor.activity.dashboard);
    let owner = layout_owner(editor, hardware);
    if state.owner != owner {
        state = State {
            owner,
            hardware,
            manual: !hardware && crate::try_system::devices_only(editor),
            reveal: state.reveal,
            ..Default::default()
        };
    }
    let saved = editor.preferences.blueprints.remove(&state.owner);
    let mut ids = vec![];
    if let Some(layout) = &saved {
        layout.ids(&mut ids);
    }
    state.tiles.clear();
    if robot {
        state
            .tiles
            .insert(ROBOT.into(), Tile::new("Robot data", Source::Controller));
    }
    for (port, fields, times) in fields {
        state.fields(port, fields, times);
    }
    if !hardware {
        state.signals(editor, &ids);
    }
    let mut tree = saved.unwrap_or_else(|| state.default_layout());
    if !hardware && let Some(obs) = editor.run.state.observation.as_ref() {
        let pins = editor.analysis.plot_pins(PlotLane::Free, &obs.identity);
        for pin in pins.items() {
            let id = signal_id(&pin.key);
            if !tree.has(&id) {
                tree.add(id);
                state.focus = None;
            }
        }
    }
    if std::mem::take(&mut state.reveal) && robot {
        tree.add(ROBOT.into());
        state.focus = None;
    }
    ids.clear();
    tree.ids(&mut ids);
    let mut start = u64::MAX;
    let mut end = 0;
    for id in &ids {
        if let Some(track) = state.tiles.get(id).and_then(|t| t.plot.as_ref())
            && let Some((&a, &b)) = track.times.first().zip(track.times.last())
        {
            start = start.min(a);
            end = end.max(b);
        }
    }
    if end < *state.bounds.end() {
        state.time = TimelineWindow::default();
    }
    state.bounds = start.min(end)..=end;
    state.cursor = if hardware {
        end
    } else {
        editor.run.replay.time().unwrap_or(end)
    };
    let mut hide = toolbar(ui, editor, area, &mut state, &mut tree, &ids, robot);
    let body = area.with_min_y(area.top() + TOOLBAR_HEIGHT + 3.);
    let mut docked = BTreeSet::new();
    ids.clear();
    tree.ids(&mut ids);
    if hardware {
        #[cfg(unix)]
        super::test_hardware::subscribe(editor, &ids);
    } else {
        editor.run.live_controls.subscription.update(&ids);
    }
    for id in &ids {
        if let Some(t) = state.tiles.get(id)
            && (*id == WORLD || !panels::request(ui.ctx(), &state.route(id), &t.name))
        {
            docked.insert(id.clone());
        }
    }
    if state.focus.as_ref().is_some_and(|id| !docked.contains(id)) {
        state.focus = None;
    }
    let mut views = vec![];
    tree.arrange(
        ui,
        body,
        &|id| docked.contains(id) && state.focus.as_ref().is_none_or(|f| f == id),
        &mut views,
    );
    let mut world = egui::Rect::from_min_size(body.min, egui::Vec2::ZERO);
    let mut moved = None;
    if views.is_empty() {
        let mut empty = child(ui, "empty", body, false);
        empty.centered_and_justified(|ui| {
            ui.weak(if ids.is_empty() {
                "Choose Views to add a chart or camera."
            } else {
                "No docked views available. Use Views or reset the layout."
            })
        });
    }
    for (id, rect) in views {
        if rect.width() < 40. || rect.height() < 40. {
            continue;
        }
        let content = title_bar(ui, &mut state, &id, rect, &mut hide);
        if id == WORLD {
            world = content;
        } else {
            let mut pane = child(ui, (&id, "body"), content, false);
            render(&mut pane, editor, &mut state, &id);
        }
        if let Some(source) = egui::DragAndDrop::payload::<String>(ui.ctx())
            && source.as_str() != id
            && tree.has(&source)
            && let Some(p) = ui
                .input(|i| i.pointer.interact_pos())
                .filter(|p| rect.contains(*p))
        {
            let (drop, hint) = layout::destination(rect, p);
            ui.painter()
                .rect_filled(hint, 4, theme::ACCENT.color().gamma_multiply(0.25));
            if ui.input(|i| i.pointer.any_released()) {
                moved = Some((source, id, drop));
            }
        }
    }
    if let Some((from, to, drop)) = moved {
        tree.relocate(&from, &to, drop);
    }
    if let Some(id) = hide {
        tree.remove(&id);
        state.focus = None;
        panels::update(ui.ctx(), &state.route(&id), |l| l.detached = false);
        if let Some(Tile {
            source: Source::Signal(key),
            ..
        }) = state.tiles.get(&id)
            && let Some(obs) = editor.run.state.observation.as_ref()
        {
            editor
                .analysis
                .plot_pins(PlotLane::Free, &obs.identity)
                .remove(key);
        }
    }
    editor
        .preferences
        .blueprints
        .insert(state.owner.clone(), tree);
    editor.activity.dashboard = state;
    world
}

fn child(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    rect: egui::Rect,
    horizontal: bool,
) -> egui::Ui {
    let layout = if horizontal {
        egui::Layout::left_to_right(egui::Align::Center)
    } else {
        egui::Layout::top_down(egui::Align::Min)
    };
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(id)
            .layout(layout)
            .max_rect(rect),
    );
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    child
}

fn render(ui: &mut egui::Ui, editor: &mut Editor, state: &mut State, id: &str) {
    let Some(tile) = state.tiles.get(id) else {
        return;
    };
    ui.painter()
        .rect_filled(ui.max_rect(), 0, theme::CANVAS.color());
    if let Some(plot) = &tile.plot {
        state
            .time
            .track(ui, plot, state.bounds.clone(), state.cursor);
        return;
    }
    match &tile.source {
        Source::Camera(address) => camera_view::preview(ui, editor, address),
        Source::Controller => {
            let mut inner = child(ui, "data", ui.max_rect().shrink(7.), false);
            if state.hardware {
                #[cfg(unix)]
                super::test_hardware::data(&mut inner, editor);
            } else {
                inner.horizontal(|ui| live_controls::picker(ui, editor));
                live_controls::data(&mut inner, editor);
            }
        }
        _ => (),
    }
}

pub(crate) fn detached(ctx: &egui::Context, editor: &mut Editor, route: &str) {
    let mut state = std::mem::take(&mut editor.activity.dashboard);
    if let Some(id) = state
        .tiles
        .keys()
        .find(|k| state.route(k) == route)
        .cloned()
    {
        let mut root = egui::Ui::new(
            ctx.clone(),
            egui::Id::new(route),
            egui::UiBuilder::new().max_rect(ctx.viewport_rect()),
        );
        if crate::ui::modal::blocks_owner(editor) {
            root.disable();
        }
        egui::CentralPanel::default()
            .frame(widgets::surface::Surface::Analysis.frame().inner_margin(6.))
            .show(&mut root, |ui| {
                ui.horizontal(|ui| {
                    panels::dock_button(ui, route);
                    if state.tiles[&id].plot.is_some() {
                        state.time.toolbar(ui, state.bounds.clone(), state.cursor);
                    }
                    if !state.hardware && editor.run.replay.active() {
                        ui.colored_label(theme::WARNING.color(), "Replay");
                    }
                });
                let mut body = child(ui, &id, ui.available_rect_before_wrap(), false);
                render(&mut body, editor, &mut state, &id);
            });
    }
    editor.activity.dashboard = state;
}

fn toolbar(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    area: egui::Rect,
    state: &mut State,
    tree: &mut Layout,
    ids: &[String],
    robot: bool,
) -> Option<String> {
    let hardware = state.hardware;
    let start = *state.bounds.start();
    let end = *state.bounds.end();
    let bar = area.with_max_y(area.top() + TOOLBAR_HEIGHT);
    ui.painter().rect_filled(bar, 0, theme::SURFACE.color());
    let mut tools = child(ui, "blueprint", bar.shrink2(egui::vec2(7., 2.)), true);
    let mut hide = None;
    let add = widgets::button::dropdown_action(
        &mut tools,
        Icon::Plus,
        "Views",
        widgets::Action::Toolbar,
        true,
    );
    if add.clicked() {
        state.search.clear();
    }
    widgets::submenu::popup(&add, |ui| {
        ui.set_width(328.);
        let search = ui.add(
            egui::TextEdit::singleline(&mut state.search)
                .hint_text("Find a view or signal")
                .desired_width(f32::INFINITY),
        );
        if add.clicked() {
            search.request_focus();
        }
        let query = state.search.trim().to_lowercase();
        let mut list: Vec<_> = state.tiles.iter().collect();
        list.sort_by_key(|(_, t)| (t.group(), &t.name));
        let mut section = None;
        egui::ScrollArea::vertical()
            .max_height(350.)
            .show(ui, |ui| {
                for (id, tile) in list {
                    if !query.is_empty() && !tile.name.to_lowercase().contains(&query) {
                        continue;
                    }
                    if section != Some(tile.group()) {
                        section = Some(tile.group());
                        widgets::submenu::section(ui, tile.group());
                    }
                    let visible = tree.has(id);
                    if ui
                        .add_enabled(
                            visible || ids.len() < LIMIT,
                            egui::Button::selectable(visible, &tile.name)
                                .truncate()
                                .min_size(egui::vec2(ui.available_width(), 25.)),
                        )
                        .on_hover_text(format!(
                            "{}\n{}",
                            tile.name,
                            if visible {
                                "Hide this view"
                            } else {
                                "Add to layout"
                            }
                        ))
                        .clicked()
                    {
                        state.focus = None;
                        if visible {
                            hide = Some(id.clone());
                        } else {
                            tree.add(id.clone());
                        }
                    }
                }
            });
        if ids.len() >= LIMIT {
            ui.weak("Hide a view to make room for another.");
        }
    });
    let grid = widgets::button::dropdown_action(
        &mut tools,
        Icon::Grid,
        "Layout",
        widgets::Action::Toolbar,
        true,
    );
    widgets::submenu::popup(&grid, |ui| {
        ui.weak("Drag a title to swap or split. Drag dividers to resize.");
        for (label, across) in [("Balanced columns", true), ("Balanced rows", false)] {
            if ui.button(label).clicked() {
                *tree = Layout::grid(ids, across);
                state.focus = None;
                ui.close();
            }
        }
        if ui.button("Reset layout").clicked() {
            for id in ids {
                panels::update(ui.ctx(), &state.route(id), |l| l.detached = false);
            }
            if !hardware && let Some(obs) = editor.run.state.observation.as_ref() {
                let pins = editor.analysis.plot_pins(PlotLane::Free, &obs.identity);
                for pin in pins.items().to_vec() {
                    pins.remove(&pin.key);
                }
            }
            *tree = state.default_layout();
            state.focus = None;
            state.time = TimelineWindow::default();
            state.commands = None;
            ui.close();
        }
    });
    let small = ids.len() > 2 || state.focus.is_some() || (!hardware && !tree.has(WORLD));
    let mut commands = state.commands.unwrap_or(!small);
    if robot && (hardware || live_controls::has_commands(editor)) {
        let enabled = hardware || !editor.run.replay.active();
        tools.separator();
        let response = tools.add_enabled(
            enabled,
            egui::Button::selectable(enabled && commands, "Controller"),
        );
        if response
            .on_hover_text("Show or hide the floating command panel")
            .clicked()
        {
            commands = !commands;
            state.commands = Some(commands);
        }
    }
    state.commands_visible = commands;
    if start < end && tools.available_width() > 286. {
        tools.separator();
        state
            .time
            .toolbar(&mut tools, state.bounds.clone(), state.cursor);
    }
    hide
}

fn title_bar(
    ui: &mut egui::Ui,
    state: &mut State,
    id: &str,
    rect: egui::Rect,
    hide: &mut Option<String>,
) -> egui::Rect {
    let tile = &state.tiles[id];
    let header = rect.with_max_y(rect.top() + 30.);
    ui.painter().rect_filled(header, 0, theme::SURFACE.color());
    let mut row = child(ui, (id, "header"), header.shrink2(egui::vec2(4., 1.)), true);
    row.spacing_mut().item_spacing.x = 1.;
    let focus = state.focus.is_some();
    let wide = rect.width() > 210.;
    let buttons = 2 + usize::from(id != WORLD && wide);
    let width = (row.available_width() - buttons as f32 * 29.).max(8.);
    let (grip, response) =
        row.allocate_exact_size(egui::vec2(width, 26.), egui::Sense::click_and_drag());
    let response = response
        .on_hover_and_drag_cursor(egui::CursorIcon::Grab)
        .on_hover_text(format!(
            "{}\nDrag to move · Double-click to maximize",
            tile.name
        ));
    crate::ui::icons::paint(
        row.painter(),
        grip.left_center() + egui::vec2(11., 0.),
        tile.icon(),
        theme::SECONDARY.color(),
    );
    let mut label = child(&mut row, "name", grip.with_min_x(grip.left() + 24.), true);
    if let Some(track) = &tile.plot {
        label.colored_label(
            theme::ACCENT.color(),
            state
                .time
                .readout(track, state.bounds.clone(), state.cursor),
        );
    }
    label.add(
        egui::Label::new(egui::RichText::new(&tile.name).strong())
            .truncate()
            .sense(egui::Sense::hover()),
    );
    if !focus {
        response.dnd_set_drag_payload(id.to_owned());
    }
    if id != WORLD && wide {
        panels::dock_button(&mut row, &state.route(id));
    }
    let (icon, action) = if focus {
        (Icon::Dock, "Restore layout")
    } else {
        (Icon::Maximize, "Maximize view")
    };
    if toolbar_icon(&mut row, icon, action, action, None, true).clicked()
        || response.double_clicked()
    {
        state.focus = (!focus).then(|| id.to_owned());
    }
    if toolbar_icon(
        &mut row,
        Icon::Close,
        "Hide view",
        "Hide this view. Add it again from Views.",
        None,
        true,
    )
    .clicked()
    {
        *hide = Some(id.to_owned());
    }
    rect.with_min_y(header.bottom())
}

pub(crate) fn layout_owner(editor: &Editor, hardware: bool) -> String {
    // A quick simulation has a new Scene UID on each launch. Its source
    // remains the same, including when a draft is staged in a temporary tree.
    if !hardware {
        if crate::try_system::devices_only(editor)
            && let Some(preview) = &editor.try_system
        {
            return format!("manual/{}", preview.visit.source.display());
        }
        if editor.quick_simulation()
            && let Some(parent) = editor.simulation_parent()
        {
            return format!("quick/{}", parent.display());
        }
        if crate::try_system::active(editor)
            && let Some(preview) = &editor.try_system
        {
            return format!("quick/{}", preview.visit.source.display());
        }
    }
    let doc = editor
        .document()
        .and_then(|d| d.header().uid.as_ref().map(ToString::to_string))
        .unwrap_or_else(|| {
            editor
                .active
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        });
    format!("{}/{doc}", if hardware { "host" } else { "sim" })
}
