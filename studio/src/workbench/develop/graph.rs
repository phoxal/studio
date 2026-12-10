//! Readable viewport projection of the authored software connections.

use super::{Composition, Edge, EdgeId, Node, NodeKey, Port, Selection};
use crate::ui::{
    icons::{self, Icon},
    theme, typography,
    widgets::button::{toolbar_glyph, toolbar_icon},
};
use bevy_egui::egui::{self, Color32, Pos2, Rect, Stroke, Vec2, pos2, vec2};
use phoxal::port::{Direction, Kind};
use std::collections::{BTreeMap, BTreeSet};

mod layout;
use layout::{Layout, PlacedNode, Wire, curved_wire, node_at, signature, wire_at};

const NODE_WIDTH: f32 = 240.;
const HEADER: f32 = 44.;
const ROW: f32 = 28.;
const MARKER: f32 = 10.;
const FRAME_MARGIN: f32 = 32.;
const MIN_ZOOM: f32 = 0.015;
const MAX_ZOOM: f32 = 2.5;

#[derive(Clone, Copy, PartialEq, Eq)]
enum WireTone {
    Muted,
    Normal,
    Hovered,
    Selected,
}

struct RouteFocus<'a> {
    selection: Option<&'a Selection>,
    ports: BTreeMap<&'a NodeKey, BTreeSet<&'a str>>,
}

impl<'a> RouteFocus<'a> {
    fn new(composition: &'a Composition, selection: Option<&'a Selection>) -> Self {
        let mut focus = Self {
            selection,
            ports: BTreeMap::new(),
        };
        for edge in &composition.edges {
            if focus.matches(edge) {
                for (node, path) in [&edge.from, &edge.to] {
                    focus.ports.entry(node).or_default().insert(path.as_str());
                }
            }
        }
        focus
    }

    fn matches(&self, edge: &Edge) -> bool {
        match (&edge.id, self.selection) {
            (EdgeId::Connection(id), Some(Selection::Connection(selected))) => id == selected,
            (EdgeId::PublicMapping(port), Some(Selection::PublicMapping(selected))) => {
                port == selected
            }
            (_, Some(Selection::Node(key))) => &edge.from.0 == key || &edge.to.0 == key,
            _ => false,
        }
    }

    fn wire_tone(&self, edge: &Edge, hovered: bool) -> WireTone {
        if self.matches(edge) {
            WireTone::Selected
        } else if hovered && self.ports.is_empty() {
            WireTone::Hovered
        } else if hovered || self.ports.is_empty() {
            WireTone::Normal
        } else {
            WireTone::Muted
        }
    }
}

struct NodeTone<'a> {
    selected: bool,
    hovered: bool,
    ports: Option<&'a BTreeSet<&'a str>>,
}

pub(super) enum Action {
    Select(Selection),
    Open(NodeKey),
    Connect {
        output: (NodeKey, String),
        input: Option<(NodeKey, String)>,
    },
}

pub(super) struct State {
    layout: Layout,
    signature: Option<u64>,
    zoom: f32,
    pan: Vec2,
    pub(super) viewport: Option<Rect>,
    cable: Option<Cable>,
}

struct Cable {
    output: (NodeKey, String),
    origin: Pos2,
    pointer: Pos2,
    moved: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            layout: Layout::default(),
            signature: None,
            zoom: 1.,
            pan: Vec2::ZERO,
            viewport: None,
            cable: None,
        }
    }
}

impl State {
    fn screen(&self, canvas: Rect, point: Pos2) -> Pos2 {
        canvas.min + self.pan + point.to_vec2() * self.zoom
    }

    fn logical(&self, canvas: Rect, point: Pos2) -> Pos2 {
        ((point - canvas.min - self.pan) / self.zoom).to_pos2()
    }

    fn rect(&self, canvas: Rect, rect: Rect) -> Rect {
        Rect::from_min_max(self.screen(canvas, rect.min), self.screen(canvas, rect.max))
    }

    fn fit(&mut self, canvas: Rect, bounds: Rect) {
        let room = (canvas.size() - Vec2::splat(2. * FRAME_MARGIN)).max(Vec2::splat(20.));
        let size = bounds.size().max(Vec2::ONE);
        self.zoom = (room.x / size.x).min(room.y / size.y).clamp(MIN_ZOOM, 1.);
        self.pan = canvas.size() * 0.5 - bounds.center().to_vec2() * self.zoom;
    }

    fn zoom_at(&mut self, point: Vec2, scale: f32) {
        if !scale.is_finite() || scale <= 0. || scale == 1. {
            return;
        }
        let next = (self.zoom * scale).clamp(MIN_ZOOM, MAX_ZOOM);
        self.pan = point - (point - self.pan) * (next / self.zoom);
        self.zoom = next;
    }

    fn pan_by(&mut self, delta: Vec2) {
        if delta != Vec2::ZERO {
            self.pan += delta;
        }
    }
}

pub(super) fn show(
    ui: &mut egui::Ui,
    state: &mut State,
    composition: &Composition,
    selected: Option<&Selection>,
    filtered: bool,
    connect: bool,
) -> Option<Action> {
    let had_nodes = !state.layout.nodes.is_empty();
    let current = signature(composition);
    let layout_changed = state.signature != Some(current);
    if layout_changed {
        let previous = state.signature.is_some().then_some(&state.layout);
        state.layout = Layout::new(composition, previous);
        state.signature = Some(current);
        state.cable = None;
    }
    let available = !composition.nodes.is_empty();
    if !available {
        let (canvas, _) =
            ui.allocate_exact_size(ui.available_size().max(Vec2::ONE), egui::Sense::hover());
        state.viewport = Some(canvas);
        let center = canvas.center();
        crate::ui::icons::paint_sized(
            ui.painter(),
            center - vec2(0., 18.),
            Icon::System,
            theme::SECONDARY.color(),
            28.,
        );
        let message = if filtered {
            "No nodes match the graph filters"
        } else if connect {
            "Add a Controller or Behavior to start the graph."
        } else {
            "No software in this System"
        };
        let label = egui::Label::new(egui::RichText::new(message).color(theme::SECONDARY.color()))
            .halign(egui::Align::Center);
        ui.put(
            Rect::from_center_size(center + vec2(0., 16.), vec2(canvas.width().min(320.), 32.)),
            label,
        );
        return None;
    }
    let previous_zoom = state.zoom;
    let mut frame_all = false;
    let mut frame_selection = false;
    let mut arrange = false;
    let mut zoom_button = 1.;
    ui.horizontal_wrapped(|ui| {
        frame_all = toolbar_icon(
            ui,
            Icon::Maximize,
            "Frame all",
            "Fit all software nodes and connections.",
            None,
            available,
        )
        .clicked();
        frame_selection = toolbar_icon(
            ui,
            Icon::Focus,
            "Frame selection",
            "Fit the selected software node or connection.",
            None,
            state.layout.selected(selected).is_some(),
        )
        .clicked();
        arrange = toolbar_icon(
            ui,
            Icon::Grid,
            "Auto layout",
            "Arrange the graph by its authored connections.",
            None,
            available,
        )
        .clicked();
        ui.separator();
        if zoom_control(ui, false, available) {
            zoom_button = 0.8;
        }
        ui.weak(format!("{:.0}%", state.zoom * 100.));
        if zoom_control(ui, true, available) {
            zoom_button = 1.25;
        }
        if composition
            .edges
            .iter()
            .any(|edge| matches!(edge.id, EdgeId::PublicMapping(_)))
        {
            ui.separator();
            let (sample, _) = ui.allocate_exact_size(vec2(22., 16.), egui::Sense::hover());
            ui.painter().extend(egui::Shape::dashed_line(
                &[sample.left_center(), sample.right_center()],
                Stroke::new(1.5, mapping_color()),
                4.,
                3.,
            ));
            ui.weak("Public mapping")
                .on_hover_text("A Controller port mapped to an existing endpoint.");
        }
    });

    let (canvas, response) = ui.allocate_exact_size(
        ui.available_size().max(Vec2::ONE),
        egui::Sense::click_and_drag(),
    );
    let painter = ui.painter().with_clip_rect(canvas);
    painter.rect_filled(canvas, 0, theme::GRAPH_CANVAS.color());
    let previous_canvas = state.viewport.replace(canvas);
    if arrange {
        state.layout = Layout::new(composition, None);
        state.cable = None;
    }
    if frame_all || arrange || !had_nodes || previous_canvas.is_none() {
        state.fit(canvas, state.layout.bounds);
    } else if frame_selection {
        if let Some(bounds) = state.layout.selected(selected) {
            state.fit(canvas, bounds);
        }
    } else if let Some(previous) = previous_canvas {
        state.pan += previous.min - canvas.min;
    }
    state.zoom_at(canvas.size() * 0.5, zoom_button);
    let (cable_handled, released) = if connect {
        cable_gesture(ui, canvas, composition, state)
    } else {
        state.cable = None;
        (false, None)
    };
    if !cable_handled {
        navigate(ui, canvas, state, &response);
    }
    if state.zoom != previous_zoom {
        ui.ctx().request_repaint();
    }

    let hovered = hover(ui, canvas).map(|screen| state.logical(canvas, screen));
    let hit_output =
        hovered.and_then(|point| port_at(composition, state, point, Direction::Output));
    let hit_node = hovered.and_then(|point| node_at(composition, &state.layout, point));
    let hit_wire = hovered
        .filter(|_| hit_node.is_none())
        .and_then(|point| wire_at(&state.layout, point, 6. / state.zoom));
    if state.cable.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    } else if !response.dragged()
        && (hit_node.is_some() || hit_wire.is_some() || (connect && hit_output.is_some()))
    {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    grid(&painter, canvas, state);

    let focus = RouteFocus::new(composition, selected);
    for pass in [
        WireTone::Muted,
        WireTone::Normal,
        WireTone::Hovered,
        WireTone::Selected,
    ] {
        for wire in &state.layout.wires {
            let tone = focus.wire_tone(
                &composition.edges[wire.index],
                hit_wire.is_some_and(|hover| hover.index == wire.index),
            );
            if tone == pass
                && state
                    .rect(canvas, wire.bounds)
                    .expand(8.)
                    .intersects(canvas)
            {
                paint_wire(&painter, canvas, state, wire, tone);
            }
        }
    }
    for node in &composition.nodes {
        let placed = &state.layout.nodes[&node.key];
        if state
            .rect(canvas, placed.rect)
            .expand(8.)
            .intersects(canvas)
        {
            let selected = matches!(selected, Some(Selection::Node(key)) if key == &node.key);
            let hovered = hit_node.is_some_and(|current| current.key == node.key);
            let tone = NodeTone {
                selected,
                hovered,
                ports: focus.ports.get(&node.key),
            };
            paint_node(&painter, canvas, state, node, placed, tone);
        }
    }

    if let Some(cable) = state.cable.as_ref().filter(|cable| cable.moved) {
        paint_cable(
            &painter,
            canvas,
            composition,
            state,
            &cable.output,
            cable.pointer,
        );
    }
    let activated = keyboard_targets(ui, &painter, canvas, composition, state, selected, connect);
    if cable_handled {
        return released;
    }
    if activated.is_some() {
        return activated;
    }

    if response.clicked_by(egui::PointerButton::Primary) {
        let point = response
            .interact_pointer_pos()
            .map(|screen| state.logical(canvas, screen))?;
        if connect && let Some(port) = port_at(composition, state, point, Direction::Output) {
            return Some(Action::Connect {
                output: port.endpoint(),
                input: None,
            });
        }
        if let Some(node) = node_at(composition, &state.layout, point) {
            if response.double_clicked() {
                return Some(Action::Open(node.key.clone()));
            }
            return Some(Action::Select(Selection::Node(node.key.clone())));
        }
        if let Some(wire) = wire_at(&state.layout, point, 6. / state.zoom) {
            return Some(Action::Select(wire_selection(&wire.id)));
        }
    } else if !response.dragged() {
        if let Some(port) = hit_output {
            port_tooltip(&response, port.port);
        } else if let Some((node, point)) = hit_node.zip(hovered) {
            node_tooltip(&response, node, &state.layout.nodes[&node.key], point);
        } else if let Some(wire) = hit_wire {
            wire_tooltip(&response, composition, &composition.edges[wire.index]);
        }
    }
    None
}

fn zoom_control(ui: &mut egui::Ui, closer: bool, enabled: bool) -> bool {
    let name = if closer { "Zoom in" } else { "Zoom out" };
    toolbar_glyph(
        ui,
        name,
        if enabled {
            name
        } else {
            "Add a software node before zooming the graph."
        },
        None,
        enabled,
        vec2(30., 30.),
        |painter, center, color| {
            let stroke = Stroke::new(1.6, color);
            painter.line_segment([center - vec2(6., 0.), center + vec2(6., 0.)], stroke);
            if closer {
                painter.line_segment([center - vec2(0., 6.), center + vec2(0., 6.)], stroke);
            }
        },
    )
    .clicked()
}

fn wire_selection(id: &EdgeId) -> Selection {
    match id {
        EdgeId::Connection(id) => Selection::Connection(id.clone()),
        EdgeId::PublicMapping(port) => Selection::PublicMapping(port.clone()),
    }
}

fn hover(ui: &egui::Ui, canvas: Rect) -> Option<Pos2> {
    ui.rect_contains_pointer(canvas)
        .then(|| ui.ctx().pointer_hover_pos())
        .flatten()
}

struct PortHit<'a> {
    node: &'a Node,
    port: &'a Port,
    at: Pos2,
}

impl PortHit<'_> {
    fn endpoint(&self) -> (NodeKey, String) {
        (self.node.key.clone(), self.port.path.clone())
    }
}

fn port_radius(zoom: f32) -> f32 {
    (MARKER * zoom * 0.5 + 4.).clamp(8., 14.)
}

fn port_at<'a>(
    composition: &'a Composition,
    state: &State,
    point: Pos2,
    direction: Direction,
) -> Option<PortHit<'a>> {
    let radius = port_radius(state.zoom) / state.zoom;
    composition
        .nodes
        .iter()
        .flat_map(|node| {
            let placed = &state.layout.nodes[&node.key];
            node.ports
                .iter()
                .zip(&placed.ports)
                .filter_map(move |(port, &at)| {
                    (port.connectable
                        && port.direction == Some(direction)
                        && at.distance_sq(point) <= radius * radius)
                        .then_some(PortHit { node, port, at })
                })
        })
        .min_by(|a, b| a.at.distance_sq(point).total_cmp(&b.at.distance_sq(point)))
}

fn cable_gesture(
    ui: &egui::Ui,
    canvas: Rect,
    composition: &Composition,
    state: &mut State,
) -> (bool, Option<Action>) {
    use egui::PointerButton::Primary;
    let had_cable = state.cable.is_some();
    let layer = ui.layer_id();
    let context = ui.ctx();
    let enabled = ui.is_enabled()
        && context.memory(|memory| memory.allows_interaction(layer))
        && ui.input(|input| input.focused);
    if !enabled
        || (had_cable
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
    {
        state.cable = None;
        if had_cable {
            context.stop_dragging();
        }
        return (had_cable, None);
    }
    let Some((events, down)) = ui.input(|input| {
        (had_cable || input.pointer.button_pressed(Primary))
            .then(|| (input.events.clone(), input.pointer.button_down(Primary)))
    }) else {
        return (false, None);
    };
    let clip = canvas.intersect(ui.clip_rect());
    let to_local = context.layer_transform_from_global(layer);
    let local = |position| to_local.map_or(position, |transform| transform * position);
    let visible =
        |position| clip.contains(local(position)) && context.layer_id_at(position) == Some(layer);
    let click_distance = context.options(|options| options.input_options.max_click_dist);
    let mut handled = had_cable;
    // One redraw can receive the press, motion and release together. The pointer summary
    // loses the press location on release, so retain the port gesture in input order.
    for event in events {
        match event {
            egui::Event::PointerButton {
                pos,
                button: Primary,
                pressed: true,
                ..
            } if visible(pos) => {
                let origin = local(pos);
                state.cable = port_at(
                    composition,
                    state,
                    state.logical(canvas, origin),
                    Direction::Output,
                )
                .map(|port| Cable {
                    output: port.endpoint(),
                    origin,
                    pointer: origin,
                    moved: false,
                });
                handled |= state.cable.is_some();
            }
            egui::Event::PointerMoved(position) => {
                if let Some(cable) = state.cable.as_mut() {
                    cable.pointer = local(position);
                    cable.moved |= cable.origin.distance(cable.pointer) > click_distance;
                }
            }
            egui::Event::PointerButton {
                pos,
                button: Primary,
                pressed: false,
                ..
            } if let Some(cable) = state.cable.take() => {
                if !visible(pos) {
                    return (true, None);
                }
                let screen = local(pos);
                let point = state.logical(canvas, screen);
                if cable.moved || cable.origin.distance(screen) > click_distance {
                    let connect =
                        port_at(composition, state, point, Direction::Input).map(|input| {
                            Action::Connect {
                                output: cable.output,
                                input: Some(input.endpoint()),
                            }
                        });
                    return (true, connect);
                }
                let clicked = port_at(composition, state, point, Direction::Output)
                    .is_some_and(|port| port.endpoint() == cable.output);
                return (
                    true,
                    clicked.then_some(Action::Connect {
                        output: cable.output,
                        input: None,
                    }),
                );
            }
            _ => {}
        }
    }
    if !down {
        state.cable = None;
    }
    (handled, None)
}

fn paint_cable(
    painter: &egui::Painter,
    canvas: Rect,
    composition: &Composition,
    state: &State,
    output: &(NodeKey, String),
    screen: Pos2,
) {
    let Some(node) = composition.nodes.iter().find(|node| node.key == output.0) else {
        return;
    };
    let Some(index) = node.ports.iter().position(|port| port.path == output.1) else {
        return;
    };
    let source = state.screen(canvas, state.layout.nodes[&node.key].ports[index]);
    let input = port_at(
        composition,
        state,
        state.logical(canvas, screen),
        Direction::Input,
    );
    let target = input
        .as_ref()
        .map_or(screen, |hit| state.screen(canvas, hit.at));
    let color = theme::SECONDARY.color();
    painter.add(egui::Shape::line(
        curved_wire(source, target),
        Stroke::new(1.5, color),
    ));
    if input.is_some() {
        painter.circle_stroke(target, port_radius(state.zoom), Stroke::new(1.5, color));
    }
}

fn keyboard_targets(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    canvas: Rect,
    composition: &Composition,
    state: &State,
    selected: Option<&Selection>,
    connect: bool,
) -> Option<Action> {
    let visible = canvas.intersect(ui.clip_rect());
    let target = |ui: &egui::Ui, rect: Rect, id: egui::Id, label: &str, selected: Option<bool>| {
        let rect = visible.intersect(rect);
        if !rect.is_positive() {
            return None;
        }
        let response = ui.interact(rect, id, egui::Sense::click());
        response.widget_info(|| match selected {
            Some(selected) => {
                egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, label)
            }
            None => egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label),
        });
        if response.has_focus() {
            painter.rect_stroke(
                rect,
                3,
                Stroke::new(1.5, theme::FOCUS.color()),
                egui::StrokeKind::Inside,
            );
        }
        response.clicked().then_some(response)
    };
    let mut action = None;
    for node in &composition.nodes {
        let placed = &state.layout.nodes[&node.key];
        let bounds = state.rect(canvas, placed.rect);
        if !bounds.expand(12.).intersects(visible) {
            continue;
        }
        let header = Rect::from_min_size(bounds.min, vec2(bounds.width(), HEADER * state.zoom));
        let id = ui.make_persistent_id(("develop-node", &node.key));
        let is_selected = matches!(selected, Some(Selection::Node(key)) if key == &node.key);
        let label = if let Some(title) = &node.occurrence_title {
            format!("{title} · {}", node.key.label())
        } else {
            format!("{} · {}", node.title, node.subtitle)
        };
        if let Some(response) = target(ui, header, id, &label, Some(is_selected)) {
            action = Some(if response.double_clicked() && node.source.is_some() {
                Action::Open(node.key.clone())
            } else {
                Action::Select(Selection::Node(node.key.clone()))
            });
        }
        if !connect {
            continue;
        }
        for (port, at) in node.ports.iter().zip(&placed.ports) {
            let Some(owner) = &node.owner else { continue };
            if !port.connectable || port.direction != Some(Direction::Output) {
                continue;
            }
            let rect = Rect::from_center_size(
                state.screen(canvas, *at),
                Vec2::splat(port_radius(state.zoom) * 1.4),
            );
            if target(
                ui,
                rect,
                id.with(&port.path),
                &format!("Connect from {owner}.{}", port.path),
                None,
            )
            .is_some()
            {
                action = Some(Action::Connect {
                    output: (node.key.clone(), port.path.clone()),
                    input: None,
                });
            }
        }
    }
    for wire in &state.layout.wires {
        if !state
            .rect(canvas, wire.bounds)
            .expand(6.)
            .intersects(visible)
        {
            continue;
        }
        let at = wire
            .points
            .windows(2)
            .filter_map(|points| {
                let center = points[0].lerp(points[1], 0.5);
                let screen = state.screen(canvas, center);
                (visible.contains(screen) && node_at(composition, &state.layout, center).is_none())
                    .then_some((screen, points[0].distance_sq(points[1])))
            })
            .max_by(|(_, first), (_, second)| first.total_cmp(second))
            .map(|(screen, _)| screen);
        let Some(at) = at else {
            continue;
        };
        let id = ui.make_persistent_id(("develop-relationship", &wire.id));
        let selection = wire_selection(&wire.id);
        let label = match &wire.id {
            EdgeId::Connection(id) => format!("Connection {id}"),
            EdgeId::PublicMapping(port) => format!("Public mapping {port}"),
        };
        if target(
            ui,
            Rect::from_center_size(at, Vec2::splat(12.)),
            id,
            &label,
            Some(selected == Some(&selection)),
        )
        .is_some()
        {
            action = Some(Action::Select(selection));
        }
    }
    action
}

fn navigate(ui: &egui::Ui, canvas: Rect, state: &mut State, response: &egui::Response) {
    if response.dragged_by(egui::PointerButton::Primary)
        || response.dragged_by(egui::PointerButton::Middle)
    {
        state.pan_by(ui.input(|input| input.pointer.delta()));
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        return;
    }
    let Some(at) = hover(ui, canvas) else {
        return;
    };
    let (events, pinch) = ui.input(|input| (input.events.clone(), input.zoom_delta()));
    if pinch != 1. {
        state.zoom_at(at - canvas.min, pinch);
        return;
    }
    for event in events {
        if let egui::Event::MouseWheel {
            unit,
            delta,
            modifiers,
            ..
        } = event
            && delta.is_finite()
            && !modifiers.ctrl
            && !modifiers.command
        {
            match unit {
                egui::MouseWheelUnit::Point => state.pan_by(delta),
                egui::MouseWheelUnit::Line => {
                    state.zoom_at(at - canvas.min, (delta.y * 0.12).exp())
                }
                egui::MouseWheelUnit::Page => {
                    state.zoom_at(at - canvas.min, (delta.y * 0.35).exp())
                }
            }
        }
    }
}

fn grid(painter: &egui::Painter, canvas: Rect, state: &State) {
    let pitch = (32. * state.zoom).max(22.);
    let origin = canvas.min + vec2(state.pan.x.rem_euclid(pitch), state.pan.y.rem_euclid(pitch));
    let color = theme::DIVIDER.color().gamma_multiply(0.7);
    for x in (0..=((canvas.right() - origin.x) / pitch).max(0.) as usize)
        .map(|column| origin.x + column as f32 * pitch)
    {
        for y in (0..=((canvas.bottom() - origin.y) / pitch).max(0.) as usize)
            .map(|row| origin.y + row as f32 * pitch)
        {
            painter.circle_filled(pos2(x, y), 0.9, color);
        }
    }
}

fn mapping_color() -> Color32 {
    theme::BORDER
        .color()
        .lerp_to_gamma(theme::ACCENT.color(), 0.24)
}

fn paint_wire(painter: &egui::Painter, canvas: Rect, state: &State, wire: &Wire, tone: WireTone) {
    let points = wire
        .points
        .iter()
        .map(|&point| state.screen(canvas, point))
        .collect::<Vec<_>>();
    let mapping = matches!(wire.id, EdgeId::PublicMapping(_));
    let base = if matches!(tone, WireTone::Selected | WireTone::Hovered) {
        theme::ACCENT.color()
    } else if mapping {
        mapping_color()
    } else {
        theme::BORDER.color()
    };
    let (width, color) = match tone {
        WireTone::Selected => (2.8, base),
        WireTone::Hovered => (2., base),
        WireTone::Normal => (1.5, base),
        WireTone::Muted => (1.2, base.lerp_to_gamma(theme::CANVAS.color(), 0.63)),
    };
    let stroke = Stroke::new(width, color);
    if mapping {
        painter.extend(egui::Shape::dashed_line(&points, stroke, 5., 4.));
        return;
    }
    let direction = (tone != WireTone::Muted)
        .then(|| direction_marker(&points))
        .flatten();
    painter.add(egui::Shape::line(points, stroke));
    if let Some((tip, tangent)) = direction {
        let length = if tone == WireTone::Selected { 10. } else { 7. };
        let tail = tip - tangent * length;
        let span = tangent.rot90() * (length * 0.43);
        painter.add(egui::Shape::convex_polygon(
            vec![tip, tail - span, tail + span],
            color,
            Stroke::NONE,
        ));
    }
}

/// Place the arrow where the route runs, following its direction through bends.
fn direction_marker(points: &[Pos2]) -> Option<(Pos2, Vec2)> {
    let total: f32 = points.windows(2).map(|p| p[0].distance(p[1])).sum();
    if total < 20. {
        return None;
    }
    let mut remaining = total * 0.55;
    for pair in points.windows(2) {
        let delta = pair[1] - pair[0];
        let length = delta.length();
        if length > 0. && remaining <= length {
            let tangent = delta / length;
            return Some((pair[0] + tangent * remaining, tangent));
        }
        remaining -= length;
    }
    None
}

fn paint_node(
    painter: &egui::Painter,
    canvas: Rect,
    state: &State,
    node: &Node,
    placed: &PlacedNode,
    NodeTone {
        selected,
        hovered,
        ports,
    }: NodeTone<'_>,
) {
    let rect = state.rect(canvas, placed.rect);
    let scale = state.zoom;
    let radius = (4. * scale).round().clamp(1., 10.) as u8;
    let header = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER * scale));
    let shadow = egui::epaint::Shadow {
        offset: [0, 2],
        blur: 6,
        spread: 0,
        color: Color32::from_black_alpha(32),
    };
    painter.add(shadow.as_shape(rect, radius));
    painter.rect_filled(rect, radius, theme::SURFACE.color());
    painter.rect_filled(
        header,
        egui::CornerRadius {
            nw: radius,
            ne: radius,
            sw: 0,
            se: 0,
        },
        if selected || ports.is_some() {
            theme::SELECTED.color()
        } else if hovered {
            theme::RAISED.color()
        } else {
            theme::CHROME.color()
        },
    );
    painter.line_segment(
        [header.left_bottom(), header.right_bottom()],
        Stroke::new(1., theme::DIVIDER.color()),
    );
    painter.rect_stroke(
        rect,
        radius,
        if selected {
            Stroke::new(2., theme::ACCENT.color())
        } else if ports.is_some() {
            Stroke::new(
                1.5,
                theme::ACCENT
                    .color()
                    .lerp_to_gamma(theme::DIVIDER.color(), 0.30),
            )
        } else {
            Stroke::new(1., theme::DIVIDER.color())
        },
        egui::StrokeKind::Inside,
    );
    if header.height() >= 8. && header.width() >= 28. {
        let show_subtitle = scale >= 0.60;
        let show_icon = scale >= 0.36;
        if show_icon {
            icons::paint_sized(
                painter,
                pos2(rect.left() + 21. * scale, header.center().y),
                node.key.icon(),
                if selected {
                    theme::ACCENT.color()
                } else {
                    theme::SECONDARY.color()
                },
                16. * scale,
            );
        }
        let inset = if show_icon { 36. * scale } else { 4. };
        let header_label = |y: f32| {
            Rect::from_min_size(
                pos2(rect.left() + inset, rect.top() + (y - 9.) * scale),
                vec2(rect.width() - inset - 4., 18. * scale),
            )
        };
        label(
            painter,
            header_label(if show_subtitle { 15. } else { HEADER / 2. }),
            node.display_title(),
            None,
            typography::semibold((14. * scale).max(10.5).min(header.height() - 1.)),
            false,
            theme::TEXT.color(),
        );
        if show_subtitle {
            let subtitle =
                if node.occurrence_title.is_some() && matches!(node.key, NodeKey::Driver(_)) {
                    &node.title
                } else {
                    &node.subtitle
                };
            label(
                painter,
                header_label(32.),
                subtitle,
                None,
                egui::FontId::proportional((10.5 * scale).max(8.)),
                false,
                theme::SECONDARY.color(),
            );
        }
    }
    for (port, &point) in node.ports.iter().zip(&placed.ports) {
        let at = state.screen(canvas, point);
        if !canvas.expand(6.).contains(at)
            && !state
                .rect(canvas, port_row(placed, port, point))
                .intersects(canvas)
        {
            continue;
        }
        let active = ports.is_some_and(|ports| ports.contains(port.path.as_str()));
        if active {
            painter.circle(
                at,
                (MARKER * scale * 0.5 + 2.).max(4.),
                theme::SURFACE.color(),
                Stroke::new(1.5, theme::ACCENT.color()),
            );
        }
        marker(painter, at, (MARKER * scale).max(2.), port.kind);
        if scale >= 0.46 || (active && ROW * scale >= 7.) {
            let mut row = state.rect(canvas, port_row(placed, port, point));
            let right = point.x == placed.rect.right();
            if scale < 0.46 && ports.is_some_and(|ports| ports.len() == 1) {
                if right {
                    row.min.x = rect.left() + 8. * scale;
                } else {
                    row.max.x = rect.right() - 8. * scale;
                }
            }
            let show_contract = scale >= 0.75;
            let title = if show_contract {
                row.translate(vec2(0., -5.6 * scale))
            } else {
                row
            };
            label(
                painter,
                title,
                &port.path,
                if placed.paired && !show_contract {
                    compact_port_name(node, port)
                } else {
                    None
                },
                egui::FontId::proportional((11. * scale).max(10.).min(row.height() + 1.)),
                right,
                if active {
                    theme::ACCENT.color()
                } else {
                    theme::TEXT.color()
                },
            );
            if show_contract {
                label(
                    painter,
                    row.translate(vec2(0., 7.1 * scale)),
                    port.contract_label(),
                    None,
                    egui::FontId::proportional((9.5 * scale).max(8.)),
                    right,
                    theme::SECONDARY.color(),
                );
            }
        }
    }
}

fn compact_port_name<'a>(node: &Node, port: &'a Port) -> Option<&'a str> {
    let (_, leaf) = port.path.rsplit_once('.')?;
    node.ports
        .iter()
        .all(|other| other.path == port.path || other.path.rsplit('.').next() != Some(leaf))
        .then_some(leaf)
}

fn port_row(node: &PlacedNode, port: &Port, point: Pos2) -> Rect {
    let right = point.x == node.rect.right();
    let half_width = if node.paired && port.direction.is_some() {
        NODE_WIDTH / 2.
    } else {
        NODE_WIDTH
    };
    let inset = 14.;
    let width = half_width - inset - 8.;
    let left = if right {
        node.rect.right() - inset - width
    } else {
        node.rect.left() + inset
    };
    Rect::from_min_size(pos2(left, point.y - ROW / 2.), vec2(width, ROW))
}

fn label(
    painter: &egui::Painter,
    area: Rect,
    text: &str,
    compact: Option<&str>,
    font: egui::FontId,
    right: bool,
    color: Color32,
) {
    let mut job = egui::text::LayoutJob::simple(text.to_owned(), font.clone(), color, area.width());
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let mut galley = painter.layout_job(job);
    if galley.elided
        && let Some(compact) = compact
    {
        let short = painter.layout_no_wrap(compact.to_owned(), font, color);
        if short.size().x <= area.width() {
            galley = short;
        }
    }
    let x = if right {
        area.right() - galley.size().x
    } else {
        area.left()
    };
    painter.galley(
        pos2(x, area.center().y - galley.size().y / 2.),
        galley,
        color,
    );
}

fn marker(painter: &egui::Painter, at: Pos2, size: f32, kind: Option<Kind>) {
    let radius = size / 2.;
    let fill = theme::SURFACE.color();
    let stroke = Stroke::new(1.3, theme::BORDER.color());
    match kind {
        Some(Kind::Command) => {
            painter.rect(
                Rect::from_center_size(at, Vec2::splat(size)),
                1,
                fill,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        Some(Kind::State) => {
            painter.circle(at, radius, fill, stroke);
        }
        Some(Kind::Event) => {
            painter.add(egui::Shape::convex_polygon(
                vec![
                    at - vec2(0., radius),
                    at + vec2(radius, 0.),
                    at + vec2(0., radius),
                    at - vec2(radius, 0.),
                ],
                fill,
                stroke,
            ));
        }
        _ => {
            painter.line_segment(
                [at - vec2(radius * 0.8, 0.), at + vec2(radius * 0.8, 0.)],
                stroke,
            );
        }
    }
}

fn node_tooltip(response: &egui::Response, node: &Node, placed: &PlacedNode, point: Pos2) {
    let port = node
        .ports
        .iter()
        .zip(&placed.ports)
        .find_map(|(port, &at)| {
            let row = port_row(placed, port, at).expand2(vec2(12., 0.));
            (row.contains(point) || at.distance(point) <= MARKER * 0.7).then_some(port)
        });
    if let Some(port) = port {
        port_tooltip(response, port);
    } else {
        egui::Tooltip::for_enabled(response)
            .at_pointer()
            .show(|ui| {
                ui.strong(node.display_title());
                if node.occurrence_title.is_some() {
                    ui.label(&node.title);
                }
                ui.weak(&node.subtitle);
            });
    }
}

fn port_tooltip(response: &egui::Response, port: &Port) {
    egui::Tooltip::for_enabled(response)
        .at_pointer()
        .show(|ui| {
            ui.strong(&port.path);
            ui.label(port.contract_label());
            if let Some(payload) = &port.payload {
                ui.weak(payload.label());
            }
            if port.connectable && port.direction == Some(Direction::Output) {
                ui.weak("Click or drag to review a connection.");
            }
        });
}

fn wire_tooltip(response: &egui::Response, composition: &Composition, edge: &Edge) {
    let title = |key: &NodeKey| {
        composition
            .nodes
            .iter()
            .find(|node| &node.key == key)
            .map_or("", Node::display_title)
    };
    egui::Tooltip::for_enabled(response)
        .at_pointer()
        .show(|ui| {
            let relation = match &edge.id {
                EdgeId::Connection(id) => {
                    ui.strong(id.as_str());
                    '→'
                }
                EdgeId::PublicMapping(_) => {
                    ui.strong("Public mapping");
                    '↔'
                }
            };
            ui.label(format!(
                "{} · {} {relation} {} · {}",
                title(&edge.from.0),
                edge.from.1,
                title(&edge.to.0),
                edge.to.1
            ));
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direction_arrows_follow_bends_and_returns_at_screen_scale() {
        assert_eq!(direction_marker(&[pos2(5., 8.), pos2(20., 8.)]), None);
        for (start, end, expected) in [
            (pos2(0., 0.), pos2(40., 0.), Vec2::X),
            (pos2(40., 0.), pos2(0., 0.), -Vec2::X),
            (pos2(0., 40.), pos2(0., 0.), -Vec2::Y),
        ] {
            let (tip, tangent) = direction_marker(&[start, end]).unwrap();
            assert_eq!(tangent, expected);
            assert!(tip.distance(start.lerp(end, 0.55)) < 0.001);
        }
        let (_, tangent) =
            direction_marker(&[pos2(0., 0.), pos2(10., 0.), pos2(10., 30.)]).unwrap();
        assert_eq!(tangent, Vec2::Y);
    }

    #[test]
    fn graph_origin_and_zoom_survive_canvas_resize_with_a_selected_connection() {
        let (_directory, mut editor) = super::super::qualification::fixture();
        let doc = editor.document().unwrap();
        let composition = Composition::read(&mut editor, &doc);
        let selected = wire_selection(&composition.edges[0].id);
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let frame = |state: &mut State, size: Vec2, selection| {
            let mut canvas = Rect::NOTHING;
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        show(ui, state, &composition, selection, false, false);
                        canvas = state.viewport.unwrap();
                    });
                },
            );
            output.drop_without_applying_deltas();
            canvas
        };
        let mut state = State::default();
        let wide = frame(&mut state, vec2(940., 510.), None);
        state.pan_by(vec2(560., 0.));
        let route = state.layout.selected(Some(&selected)).unwrap();
        let before = state.rect(wide, route);
        let zoom = state.zoom;
        let canvas = frame(&mut state, vec2(690., 510.), Some(&selected));
        assert_eq!(state.zoom, zoom);
        assert_eq!(state.rect(canvas, route), before);
        state.fit(canvas, route);
        assert!(state.rect(canvas, route).center().distance(canvas.center()) < 0.001);
    }

    #[test]
    fn focused_route_names_only_its_ports_and_keeps_hover_secondary() {
        let (_directory, mut editor) = super::super::qualification::fixture();
        let doc = editor.document().unwrap();
        let composition = Composition::read(&mut editor, &doc);
        let [first, other] = composition.edges.as_slice() else {
            panic!("expected two routes")
        };
        let selected = wire_selection(&first.id);
        let focus = RouteFocus::new(&composition, Some(&selected));
        assert!(focus.wire_tone(first, false) == WireTone::Selected);
        assert!(focus.wire_tone(other, false) == WireTone::Muted);
        assert!(focus.wire_tone(other, true) == WireTone::Normal);
        for (node, path) in [&first.from, &first.to] {
            assert_eq!(focus.ports[node], BTreeSet::from([path.as_str()]));
        }
        let idle = RouteFocus::new(&composition, None);
        assert!(idle.ports.is_empty());
        assert!(idle.wire_tone(other, true) == WireTone::Hovered);
        let selected = Selection::Node(first.from.0.clone());
        let focus = RouteFocus::new(&composition, Some(&selected));
        assert!(focus.wire_tone(first, false) == WireTone::Selected);
        assert!(focus.wire_tone(other, false) == WireTone::Selected);
    }

    #[test]
    fn compact_labels_only_use_unambiguous_leaf_names() {
        let port = |path: &str| Port {
            path: path.into(),
            direction: Some(Direction::Input),
            kind: None,
            payload: None,
            connectable: true,
        };
        let node = Node {
            key: NodeKey::Controller,
            title: "Controller".into(),
            occurrence_title: None,
            subtitle: String::new(),
            ports: ["motor.velocity", "left.state", "right.state", "drive"]
                .map(port)
                .into(),
            source: None,
            owner: None,
        };
        assert_eq!(compact_port_name(&node, &node.ports[0]), Some("velocity"));
        for port in &node.ports[1..] {
            assert_eq!(compact_port_name(&node, port), None);
        }
    }

    #[test]
    fn coalesced_pointer_events_connect_two_ports() {
        let (_directory, mut editor) = super::super::qualification::fixture();
        let doc = editor.document().unwrap();
        let mut composition = Composition::read(&mut editor, &doc);
        let edge = composition
            .edges
            .iter()
            .find(|edge| matches!(&edge.id, EdgeId::Connection(id) if id.as_str() == "observe_button"))
            .unwrap();
        // The fixture has no compiled Behavior inventory. Model that one known input
        // without building software in a test of canvas input.
        composition
            .nodes
            .iter_mut()
            .find(|node| node.key == edge.to.0)
            .unwrap()
            .ports
            .iter_mut()
            .find(|port| port.path == edge.to.1)
            .unwrap()
            .connectable = true;
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        let frame = |state: &mut State, events: Vec<egui::Event>, connect| {
            let mut action = None;
            let mut canvas = Rect::NOTHING;
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(830., 620.))),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        action = show(ui, state, &composition, None, false, connect);
                        canvas = state.viewport.unwrap();
                    });
                },
            );
            output.drop_without_applying_deltas();
            (action, canvas)
        };
        let mut state = State::default();
        let (_, canvas) = frame(&mut state, Vec::new(), true);
        let screen = |endpoint: &(NodeKey, String)| {
            let node = composition.node(&endpoint.0).unwrap();
            let index = node
                .ports
                .iter()
                .position(|port| port.path == endpoint.1)
                .unwrap();
            state.screen(canvas, state.layout.nodes[&node.key].ports[index])
        };
        let from = screen(&edge.from);
        let to = screen(&edge.to);
        let pan = state.pan;
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let press = || [egui::Event::PointerMoved(from), button(from, true)];
        let release = || [egui::Event::PointerMoved(to), button(to, false)];
        let (action, _) = frame(
            &mut state,
            press().into_iter().chain(release()).collect(),
            true,
        );
        assert!(matches!(
            action,
            Some(Action::Connect { output, input: Some(input) })
                if output == edge.from && input == edge.to
        ));
        assert!(frame(&mut state, press().into(), true).0.is_none());
        let (action, _) = frame(&mut state, release().into(), true);
        assert!(matches!(
            action,
            Some(Action::Connect { output, input: Some(input) })
                if output == edge.from && input == edge.to
        ));
        assert_eq!(state.pan, pan);
        assert!(state.cable.is_none());
        let (action, _) = frame(
            &mut state,
            press().into_iter().chain(release()).collect(),
            false,
        );
        assert!(!matches!(action, Some(Action::Connect { .. })));
        assert!(state.cable.is_none());
    }
}
