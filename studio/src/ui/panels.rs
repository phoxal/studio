//! Shared movable viewport panels and modeless native-window placement.
use super::{icons::Icon, theme, widgets};
use bevy_egui::egui;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

pub(crate) const PANEL_GAP: f32 = 8.;
pub(crate) const MIN_DRAWING_WIDTH: f32 = 360.;
pub(crate) const MIN_FIT_DRAWING_WIDTH: f32 = 304.;
pub(crate) const FULL_VIEWPORT_NAVIGATION_WIDTH: f32 = 400.;
pub(crate) const COMPACT_VIEWPORT_NAVIGATION_WIDTH: f32 = 250.;
pub(crate) const VIEWPORT_NAVIGATION_BOTTOM_MARGIN: f32 = 12.;
pub(crate) const VIEWPORT_NAVIGATION_ID: &str = "viewport-navigation";

pub(crate) fn viewport_navigation_fits(bounds: egui::Rect) -> bool {
    bounds.width() >= COMPACT_VIEWPORT_NAVIGATION_WIDTH && bounds.height() >= 100.
}

pub(crate) fn viewport_clear_frame(canvas: egui::Rect, panel: egui::Rect) -> egui::Rect {
    let blocked = panel.intersect(canvas);
    if !blocked.is_positive() || !canvas.is_finite() {
        return canvas;
    }
    let left = canvas.with_max_x(blocked.left() - PANEL_GAP);
    let right = canvas.with_min_x(blocked.right() + PANEL_GAP);
    let clear = if left.width() >= right.width() {
        left
    } else {
        right
    };
    if clear.width() >= MIN_FIT_DRAWING_WIDTH {
        clear
    } else {
        canvas
    }
}

#[derive(Clone, Copy)]
pub(crate) enum ResizeEdge {
    Left,
    Right,
    Top,
}

// The dock owns its edge across frames and also handles a complete drag delivered in one frame.
pub(crate) fn dock_resize(
    ui: &egui::Ui,
    name: &str,
    edge: ResizeEdge,
    size: f32,
    limits: std::ops::RangeInclusive<f32>,
) -> Option<f32> {
    let id = egui::Id::new(("dock-resize", name));
    let mut offset = ui.data_mut(|data| data.remove_temp::<f32>(id));
    let rect = ui.available_rect_before_wrap();
    let (axis, direction) = match edge {
        ResizeEdge::Left => (0, -1.),
        ResizeEdge::Right => (0, 1.),
        ResizeEdge::Top => (1, -1.),
    };
    let outer = if direction > 0. {
        rect.min[axis]
    } else {
        rect.max[axis]
    };
    let seam = outer + size * direction;
    let width = ui.style().interaction.resize_grab_radius_side;
    let hit = |pos: egui::Pos2| {
        rect.range_along(1 - axis).contains(pos[1 - axis]) && (pos[axis] - seam).abs() <= width
    };
    let (start, release, pointer, held, focused) = primary_pointer(ui);
    let available = ui.is_enabled() && !egui::Popup::is_any_open(ui.ctx());
    if !available {
        offset = None;
    } else if let Some(pos) = start {
        offset = (hit(pos) && ui.ctx().layer_id_at(pos) == Some(ui.layer_id()))
            .then_some(seam - pos[axis]);
    }
    let resized = offset.zip(release.or(pointer)).map(|(offset, pos)| {
        ((pos[axis] + offset - outer) * direction).clamp(*limits.start(), *limits.end())
    });
    if let Some(offset) = offset
        && held
        && focused
        && release.is_none()
    {
        ui.data_mut(|data| data.insert_temp(id, offset));
    }
    if available && (offset.is_some() || pointer.is_some_and(hit)) {
        ui.ctx().set_cursor_icon(match edge {
            ResizeEdge::Left | ResizeEdge::Right => egui::CursorIcon::ResizeHorizontal,
            ResizeEdge::Top => egui::CursorIcon::ResizeVertical,
        });
    }
    resized.filter(|value| (*value - size).abs() >= 0.5)
}

pub(crate) fn primary_pointer(
    ui: &egui::Ui,
) -> (
    Option<egui::Pos2>,
    Option<egui::Pos2>,
    Option<egui::Pos2>,
    bool,
    bool,
) {
    use egui::{Event, PointerButton};
    ui.input(|input| {
        let (mut start, mut release) = (None, None);
        for event in &input.events {
            if let Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                ..
            } = event
            {
                if *pressed {
                    start = Some(*pos);
                    release = None;
                } else {
                    release = Some(*pos);
                }
            }
        }
        (
            start,
            release,
            input.pointer.interact_pos(),
            input.pointer.primary_down(),
            input.focused,
        )
    })
}

pub(crate) fn dock_grip(ui: &egui::Ui, rect: egui::Rect, edge: ResizeEdge) {
    let (center, size) = match edge {
        ResizeEdge::Left => (rect.left_center() + egui::vec2(2., 0.), egui::vec2(3., 28.)),
        ResizeEdge::Right => (
            rect.right_center() - egui::vec2(2., 0.),
            egui::vec2(3., 28.),
        ),
        ResizeEdge::Top => (rect.center_top() + egui::vec2(0., 2.), egui::vec2(28., 3.)),
    };
    ui.painter().rect_filled(
        egui::Rect::from_center_size(center, size),
        2.,
        theme::BORDER.color(),
    );
}

/// A bounded viewport panel sized to its contents.
pub(crate) fn anchored(
    ctx: &egui::Context,
    id: egui::Id,
    bounds: egui::Rect,
    enabled: bool,
    body: impl FnOnce(&mut egui::Ui),
) -> egui::Rect {
    surface(ctx, id, bounds, enabled, false, body).0
}

#[derive(Clone, Copy, Default)]
struct FittedBody {
    fill: bool,
    footer: Option<f32>,
    end: Option<f32>,
    overflow: f32,
}

fn fitted_body_id(ui: &egui::Ui) -> egui::Id {
    ui.layer_id().id.with("fitted-body")
}

pub(crate) fn has_fitted_body(ui: &egui::Ui) -> bool {
    ui.data(|data| data.get_temp::<FittedBody>(fitted_body_id(ui)).is_some())
}

pub(crate) fn fitted_body<R>(
    ui: &mut egui::Ui,
    id: &str,
    initial_footer: f32,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let key = fitted_body_id(ui);
    let body = ui
        .data(|data| data.get_temp::<FittedBody>(key))
        .unwrap_or_default();
    let footer = body.footer.unwrap_or(initial_footer);
    let height = (ui.available_height() - footer).max(0.);
    let output = ui.scope(|ui| {
        ui.spacing_mut().scroll = theme::solid_scroll_style();
        egui::ScrollArea::vertical()
            .id_salt(id)
            .min_scrolled_height(0.)
            .max_height(height)
            .auto_shrink([false, !body.fill])
            .show(ui, contents)
    });
    ui.data_mut(|data| {
        if let Some(mut body) = data.get_temp::<FittedBody>(key) {
            body.end = Some(output.response.rect.bottom());
            body.overflow =
                (output.inner.content_size.y - output.inner.inner_rect.height()).max(0.);
            data.insert_temp(key, body);
        }
    });
    output.inner.inner
}

fn surface<R>(
    ctx: &egui::Context,
    id: egui::Id,
    bounds: egui::Rect,
    enabled: bool,
    measuring: bool,
    body: impl FnOnce(&mut egui::Ui) -> R,
) -> (egui::Rect, R) {
    egui::Area::new(id)
        .order(egui::Order::Middle)
        .fixed_pos(bounds.min)
        .constrain(false)
        .default_size(bounds.size())
        .fade_in(false)
        .enabled(enabled)
        .sizing_pass(measuring)
        .sense(egui::Sense::click_and_drag())
        .show(ctx, |ui| {
            ui.set_max_size(bounds.size());
            let frame = widgets::surface::Surface::Floating.frame().inner_margin(9.);
            let painter = ui.painter().clone();
            let shadow = painter.add(egui::Shape::Noop);
            ui.set_clip_rect(ui.clip_rect().intersect(bounds));
            let panel = frame.shadow(egui::epaint::Shadow::NONE).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                body(ui)
            });
            let rect = panel.response.rect.intersect(bounds);
            painter.set(shadow, frame.shadow.as_shape(rect, frame.corner_radius));
            (rect, panel.inner)
        })
        .inner
}

#[derive(Clone, Copy)]
pub(crate) enum WorkspacePanel {
    Simulation,
    Controller {
        folded: bool,
        data: Option<egui::Rect>,
    },
    SceneInspector,
    FitInspector {
        beside_orientation: bool,
    },
    ToolPanel(f32),
}

#[derive(Clone, Copy)]
struct PanelDrag {
    bounds: egui::Rect,
    origin: egui::Pos2,
    resize: bool,
}

const TOOL_PANEL: &str = "design-viewport-tool";

pub(crate) fn reset_tool_panel(ctx: &egui::Context) {
    ctx.data_mut(|data| {
        data.remove::<egui::Vec2>(egui::Id::new((TOOL_PANEL, "offset")));
        data.remove::<PanelDrag>(egui::Id::new((TOOL_PANEL, "panel-drag")));
        data.remove::<egui::Vec2>(egui::Id::new((TOOL_PANEL, "size")));
    });
}

pub(crate) fn begin_tool_panel_frame(ctx: &egui::Context, command: &str) {
    let frame = ctx.cumulative_frame_nr();
    let key = egui::Id::new((TOOL_PANEL, "shown"));
    let continues = ctx.data_mut(|data| {
        let previous = data.get_temp::<(u64, egui::Id)>(key);
        let command = egui::Id::new(command);
        data.insert_temp(key, (frame, command));
        previous.is_some_and(|(last, active)| frame <= last + 1 && active == command)
    });
    if !continues {
        reset_tool_panel(ctx);
    }
}

impl WorkspacePanel {
    pub(crate) fn minimum_drawing_width(self) -> f32 {
        match self {
            Self::FitInspector {
                beside_orientation: true,
            } => MIN_FIT_DRAWING_WIDTH,
            _ => MIN_DRAWING_WIDTH,
        }
    }

    fn preference(self) -> &'static str {
        match self {
            Self::Simulation => crate::analysis_ui::PANEL_ROUTE,
            Self::Controller { .. } => "public-controller",
            Self::SceneInspector => "scene-environment-overlay",
            Self::FitInspector { .. } => "design-inspector-fit",
            Self::ToolPanel(_) => TOOL_PANEL,
        }
    }

    fn fitted_area(self, ctx: &egui::Context, canvas: egui::Rect, x: egui::Rangef) -> egui::Rect {
        let mut area = canvas.shrink(10.);
        if matches!(
            self,
            Self::FitInspector { .. } | Self::SceneInspector | Self::Simulation
        ) && !leaves_navigation_clear(ctx, canvas, x)
        {
            // The navigation overlay sits 12 points from the canvas bottom and is 40 points tall.
            area.max.y -= 48.0_f32.min((area.height() - 176.).max(0.));
        }
        area
    }

    fn anchor(self, area: egui::Rect, size: egui::Vec2) -> egui::Pos2 {
        match self {
            Self::Simulation | Self::SceneInspector | Self::FitInspector { .. } => {
                egui::pos2(area.right() - size.x, area.top())
            }
            Self::Controller { .. } => area.min,
            Self::ToolPanel(_) => area.max - size,
        }
    }

    fn resize_direction(self) -> egui::Vec2 {
        match self {
            Self::Simulation | Self::SceneInspector | Self::FitInspector { .. } => {
                egui::vec2(-1., 1.)
            }
            Self::Controller { .. } => egui::vec2(1., 1.),
            Self::ToolPanel(_) => egui::vec2(-1., -1.),
        }
    }

    fn user_size(self, ctx: &egui::Context) -> Option<egui::Vec2> {
        if matches!(self, Self::ToolPanel(_)) {
            ctx.data(|d| d.get_temp(egui::Id::new((TOOL_PANEL, "size"))))
        } else {
            layout(ctx, self.preference()).size.map(Into::into)
        }
    }

    pub(crate) fn bounds(self, ctx: &egui::Context, canvas: egui::Rect) -> egui::Rect {
        let area = canvas.shrink(10.);
        if let Self::ToolPanel(width) = self {
            if !area.is_positive() {
                return canvas;
            }
            let size = self
                .user_size(ctx)
                .unwrap_or(egui::vec2(width, area.height()))
                .min(area.size());
            let width = size.x;
            let offset = ctx
                .data(|data| data.get_temp::<egui::Vec2>(egui::Id::new((TOOL_PANEL, "offset"))))
                .unwrap_or_default();
            let right = (area.right() + offset.x).clamp(area.left() + width, area.right());
            let bottom = (area.bottom() + offset.y)
                .clamp((area.top() + 176.).min(area.bottom()), area.bottom());
            return egui::Rect::from_min_max(
                egui::pos2(right - width, (bottom - size.y).max(area.top())),
                egui::pos2(right, bottom),
            );
        }
        let placement = layout(ctx, self.preference());
        // Start beside the simulation when the readings have a full column.
        // The entire workspace stays available for dragging and resizing.
        if let Self::Controller {
            data: Some(column), ..
        } = self
            && placement.position.is_none()
            && placement.size.is_none()
        {
            let slot = column.intersect(canvas).shrink(10.);
            if slot.width() >= 340. && slot.height() >= 340. {
                return egui::Rect::from_min_size(
                    egui::pos2(slot.center().x - 170., slot.top()),
                    egui::vec2(340., slot.height() - 132.),
                );
            }
        }
        let default_size = match self {
            Self::Simulation => egui::vec2(390., area.height()),
            Self::Controller { .. } => egui::vec2(340., area.height()),
            Self::SceneInspector => egui::vec2(360., area.height()),
            Self::FitInspector { .. } => egui::vec2(332., area.height()),
            Self::ToolPanel(_) => unreachable!(),
        };
        let maximum = egui::vec2(area.width().clamp(1., 500.), area.height().max(1.));
        let minimum = egui::vec2(224., 176.).min(maximum);
        let size = placement
            .size
            .map_or(default_size, egui::Vec2::from)
            .clamp(minimum, maximum);
        let offset = placement
            .position
            .map_or(egui::Vec2::ZERO, egui::Vec2::from);
        let origin = self.anchor(area, size);
        let orientation = widgets::orientation::bounds(canvas);
        let beside = egui::pos2(orientation.left() - PANEL_GAP - size.x, area.top());
        let position = if placement.position.is_some() {
            origin + offset
        } else if matches!(self, Self::Simulation) {
            egui::pos2((origin.x - 110.).max(area.left()), origin.y)
        } else if matches!(self, Self::Controller { .. }) {
            origin
        } else if matches!(
            self,
            Self::FitInspector {
                beside_orientation: true
            } | Self::SceneInspector
        ) && beside.x - area.left() >= self.minimum_drawing_width() + 2. * PANEL_GAP
        {
            beside
        } else {
            egui::pos2(origin.x, orientation.bottom() + PANEL_GAP)
        };
        let left = position.x.clamp(area.left(), area.right() - size.x);
        let area = self.fitted_area(ctx, canvas, egui::Rangef::new(left, left + size.x));
        let top = position
            .y
            .clamp(area.top(), (area.bottom() - minimum.y).max(area.top()));
        let min = egui::pos2(left, top);
        egui::Rect::from_min_size(min, egui::vec2(size.x, size.y.min(area.bottom() - min.y)))
    }

    pub(crate) fn show<R>(
        self,
        ctx: &egui::Context,
        canvas: egui::Rect,
        content_id: egui::Id,
        enabled: bool,
        body: impl FnOnce(&mut egui::Ui) -> R,
    ) -> (egui::Rect, R) {
        let preference = self.preference();
        let panel_id = egui::Id::new(preference);
        let height_id = panel_id.with((content_id, "natural-height"));
        let footer_id = panel_id.with((content_id, "footer-height"));
        let frame_number = ctx.cumulative_frame_nr();
        let mut bounds = self.bounds(ctx, canvas);
        let tool_panel = matches!(self, Self::ToolPanel(_));
        let natural_height = ctx
            .data(|data| data.get_temp::<(u64, f32)>(height_id))
            .filter(|(frame, _)| frame_number <= frame + 1)
            .map(|(_, height)| height);
        let folded = matches!(self, Self::Controller { folded: true, .. });
        let resized = !folded && self.user_size(ctx).is_some();
        let measuring = !resized && tool_panel && natural_height.is_none();
        if let Some(height) = natural_height.filter(|_| !resized) {
            if tool_panel {
                let area = canvas.shrink(10.);
                bounds.max.y = bounds
                    .bottom()
                    .max((area.top() + height).min(area.bottom()));
                bounds.min.y = bounds.top().max(bounds.bottom() - height);
            } else if layout(ctx, preference).position.is_some() {
                let top = canvas.shrink(10.).top();
                bounds.min.y = bounds.top().min((bounds.bottom() - height).max(top));
            }
        }
        let mut overflow = 0.;
        let (actual, result) = surface(ctx, panel_id, bounds, enabled, measuring, |ui| {
            let frame = ui.max_rect();
            let body_id = fitted_body_id(ui);
            let footer = ctx.data(|d| d.get_temp::<f32>(footer_id));
            ctx.data_mut(|d| {
                d.insert_temp(
                    body_id,
                    FittedBody {
                        fill: resized,
                        footer,
                        ..Default::default()
                    },
                );
            });
            let result = ui.push_id(content_id, body).inner;
            if let Some(body) = ctx.data_mut(|d| d.remove_temp::<FittedBody>(body_id)) {
                overflow = body.overflow;
                if let Some(end) = body.end {
                    // Measure the spacing and every action row below the scroll area.
                    let footer = (ui.min_rect().bottom() - end).max(0.).ceil();
                    ctx.data_mut(|d| d.insert_temp(footer_id, footer));
                    if body.footer != Some(footer) {
                        ctx.request_repaint();
                    }
                }
            }
            if resized {
                ui.expand_to_include_y(frame.bottom());
            }
            let actual = ui.min_rect().expand(9.).intersect(bounds);
            let header = egui::Rect::from_min_max(
                frame.min,
                egui::pos2(
                    frame.right()
                        - if matches!(self, Self::Simulation) {
                            180.
                        } else {
                            70.
                        },
                    (frame.top() + 26.).min(frame.bottom()),
                ),
            );
            let header = ui.interact(
                header,
                egui::Id::new((preference, "move")),
                egui::Sense::click_and_drag(),
            );
            if header.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
            header.context_menu(|ui| {
                if ui.button("Reset panel position and size").clicked() {
                    if tool_panel {
                        reset_tool_panel(ctx);
                    } else {
                        update(ctx, preference, |layout| *layout = Layout::default());
                    }
                    ui.close();
                }
            });
            if folded {
                self.drag(ui, canvas, actual, header.rect, egui::Rect::NOTHING);
                return result;
            }
            let direction = self.resize_direction();
            let corner = actual.center() + direction * actual.size() * 0.5;
            let grip = ui
                .interact(
                    egui::Rect::from_center_size(corner - direction * 7., egui::Vec2::splat(14.)),
                    egui::Id::new((preference, "resize")),
                    egui::Sense::drag(),
                )
                .on_hover_cursor(if direction.x == direction.y {
                    egui::CursorIcon::ResizeNwSe
                } else {
                    egui::CursorIcon::ResizeNeSw
                });
            self.drag(ui, canvas, actual, header.rect, grip.rect);
            for inset in [5., 8.] {
                let tip = corner - direction * inset;
                ui.painter().line_segment(
                    [
                        tip - egui::vec2(direction.x * 5., 0.),
                        tip - egui::vec2(0., direction.y * 5.),
                    ],
                    egui::Stroke::new(1., theme::BORDER.color()),
                );
            }
            result
        });
        let height = (actual.height() + overflow).ceil();
        let previous = ctx.data_mut(|d| {
            let previous = d.get_temp::<(u64, f32)>(height_id);
            d.insert_temp(height_id, (frame_number, height));
            previous
        });
        if previous.is_none_or(|(_, previous)| (previous - height).abs() >= 1.) {
            ctx.request_repaint();
        }
        (actual, result)
    }
    fn drag(
        self,
        ui: &egui::Ui,
        canvas: egui::Rect,
        bounds: egui::Rect,
        header: egui::Rect,
        grip: egui::Rect,
    ) {
        let ctx = ui.ctx();
        let preference = self.preference();
        let id = egui::Id::new((preference, "panel-drag"));
        let mut drag = ui.data_mut(|data| {
            let state = data.get_temp::<PanelDrag>(id);
            data.remove::<PanelDrag>(id);
            state
        });
        let (start, release, pointer, held, focused) = primary_pointer(ui);
        if !ui.is_enabled() || egui::Popup::is_any_open(ctx) {
            return;
        }
        if let Some(origin) = start {
            let resize = grip.contains(origin);
            drag = ((resize || header.contains(origin))
                && ctx.layer_id_at(origin) == Some(ui.layer_id()))
            .then_some(PanelDrag {
                bounds,
                origin,
                resize,
            });
        }
        let Some((drag, position)) = drag.zip(release.or(pointer)) else {
            return;
        };
        let area = canvas.shrink(10.);
        let delta = position - drag.origin;
        let mut size = drag.bounds.size();
        let mut min = drag.bounds.min;
        if drag.resize {
            let right = self.resize_direction().x > 0.;
            let available = if right {
                area.right() - min.x
            } else {
                drag.bounds.right() - area.left()
            }
            .clamp(1., 500.);
            size.x = (size.x + self.resize_direction().x * delta.x)
                .clamp(224_f32.min(available), available);
            if !right {
                min.x = drag.bounds.right() - size.x;
            }
        } else {
            min += delta;
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        min.x = min.x.clamp(area.left(), area.right() - size.x);
        let area = self.fitted_area(ctx, canvas, egui::Rangef::new(min.x, min.x + size.x));
        if drag.resize {
            let up = self.resize_direction().y < 0.;
            let available = if up {
                drag.bounds.bottom() - area.top()
            } else {
                area.bottom() - min.y
            }
            .max(1.);
            size.y = (size.y + self.resize_direction().y * delta.y)
                .clamp(176_f32.min(available), available);
            if up {
                min.y = drag.bounds.bottom() - size.y;
            }
        }
        min.y = min
            .y
            .clamp(area.top(), (area.bottom() - size.y).max(area.top()));
        let anchor = self.anchor(area, size);
        if min.distance(bounds.min) >= 0.5 || (size - bounds.size()).length() >= 0.5 {
            if matches!(self, Self::ToolPanel(_)) {
                ctx.data_mut(|data| {
                    data.insert_temp(egui::Id::new((TOOL_PANEL, "offset")), min - anchor);
                    if drag.resize {
                        data.insert_temp(egui::Id::new((TOOL_PANEL, "size")), size);
                    }
                });
            } else {
                update(ctx, preference, |layout| {
                    layout.position = Some((min - anchor).into());
                    if drag.resize {
                        layout.size = Some(size.into());
                    }
                });
            }
            ctx.request_repaint();
        }
        if held && focused && release.is_none() {
            ui.data_mut(|data| data.insert_temp(id, drag));
        }
    }
}

fn leaves_navigation_clear(ctx: &egui::Context, canvas: egui::Rect, x: egui::Rangef) -> bool {
    if !viewport_navigation_fits(canvas) {
        return true;
    }
    let width = ctx
        .memory(|memory| memory.area_rect(egui::Id::new(VIEWPORT_NAVIGATION_ID)))
        .map_or(COMPACT_VIEWPORT_NAVIGATION_WIDTH, |rect| rect.width());
    let center = canvas.center().x;
    x.max <= center - width / 2. || x.min >= center + width / 2.
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub detached: bool,
    pub position: Option<[f32; 2]>,
    pub size: Option<[f32; 2]>,
    pub window_size: Option<[f32; 2]>,
}
/// All contexts share placement, while forms and diagnostics keep their existing owner.
#[derive(Clone, Default)]
pub struct Layouts(Arc<Mutex<BTreeMap<String, Layout>>>);
impl Serialize for Layouts {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .serialize(serializer)
    }
}
impl<'de> Deserialize<'de> for Layouts {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self(Arc::new(Mutex::new(BTreeMap::deserialize(
            deserializer,
        )?))))
    }
}
impl Layouts {
    pub fn get(&self, route: &str) -> Layout {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(route)
            .cloned()
            .unwrap_or_default()
    }
    pub fn update(&self, route: &str, change: impl FnOnce(&mut Layout)) {
        change(
            self.0
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .entry(route.into())
                .or_default(),
        );
    }
}
#[derive(Clone)]
pub(super) struct Request {
    pub route: String,
    pub title: String,
}
pub fn install(ctx: &egui::Context, layouts: &Layouts) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("panel-layouts"), layouts.clone()));
}
fn layouts(ctx: &egui::Context) -> Layouts {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Layouts>(egui::Id::new("panel-layouts"))
            .clone()
    })
}
pub fn layout(ctx: &egui::Context, route: &str) -> Layout {
    layouts(ctx).get(route)
}
pub fn update(ctx: &egui::Context, route: &str, change: impl FnOnce(&mut Layout)) {
    layouts(ctx).update(route, change);
}
pub(super) fn begin(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.remove::<egui::Rect>(egui::Id::new("object-editor-rect"));
        d.remove::<PropertiesSlot>(egui::Id::new("properties-slot"));
        d.insert_temp(
            egui::Id::new("utility-panel-requests"),
            Vec::<Request>::new(),
        )
    });
}

#[derive(Clone, Copy)]
struct PropertiesSlot {
    route: &'static str,
    rect: Option<egui::Rect>,
    floating: Option<(WorkspacePanel, egui::Rect)>,
}

pub(crate) fn anchor_workspace_properties(
    ctx: &egui::Context,
    route: &'static str,
    panel: WorkspacePanel,
    canvas: egui::Rect,
    visible: bool,
) -> Option<egui::Rect> {
    let rect = visible.then(|| panel.bounds(ctx, canvas));
    ctx.data_mut(|data| {
        data.insert_temp(
            egui::Id::new("properties-slot"),
            PropertiesSlot {
                route,
                rect,
                floating: Some((panel, canvas)),
            },
        );
    });
    rect.map(|bounds| {
        if let Some(previous) = egui::AreaState::load(ctx, egui::Id::new(panel.preference()))
            && previous.rect().min.distance(bounds.min) < 1.
        {
            bounds.intersect(previous.rect())
        } else {
            bounds
        }
    })
}

pub(crate) fn object_rect(ctx: &egui::Context) -> Option<egui::Rect> {
    ctx.data(|data| data.get_temp(egui::Id::new("object-editor-rect")))
}

pub(crate) fn suppress_docked_properties(ctx: &egui::Context, suppress: bool) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::new("docked-properties-suppressed"), suppress));
}

pub(crate) fn take_docked_properties_request(ctx: &egui::Context) -> bool {
    ctx.data_mut(|data| {
        data.remove_temp::<bool>(egui::Id::new("docked-properties-request"))
            .unwrap_or(false)
    })
}

fn docked_properties_suppressed(ctx: &egui::Context) -> bool {
    ctx.data(|data| {
        data.get_temp::<bool>(egui::Id::new("docked-properties-suppressed"))
            .unwrap_or(false)
    })
}

pub(crate) const DOCKED_PROPERTIES_MIN_WORKSPACE: f32 = 680.;

/// Reserve an editor beside the model. At compact widths, switch the shared
/// space between the model and the current Properties draft.
pub(crate) fn reserve_properties(
    ui: &mut egui::Ui,
    route: Option<&'static str>,
    toolbar: impl FnOnce(&mut egui::Ui),
) -> egui::Rect {
    let ctx = ui.ctx().clone();
    let key = egui::Id::new("properties-viewport-route");
    let workspace = ui
        .available_rect_before_wrap()
        .intersect(ctx.viewport_rect());
    if docked_properties_suppressed(&ctx) {
        toolbar(ui);
        return ui.available_rect_before_wrap().intersect(workspace);
    }
    let Some(route) = route.filter(|route| !layout(&ctx, route).detached) else {
        ctx.data_mut(|data| data.remove_temp::<&'static str>(key));
        toolbar(ui);
        return ui.available_rect_before_wrap().intersect(workspace);
    };
    let compact = workspace.width() < DOCKED_PROPERTIES_MIN_WORKSPACE;
    let mut show_model = compact && ctx.data(|data| data.get_temp(key)) == Some(route);
    if compact {
        ui.horizontal(|ui| {
            let label = if show_model {
                "Show Properties"
            } else {
                "Show viewport"
            };
            if widgets::action(ui, label, widgets::Action::Ordinary, true).clicked() {
                show_model = !show_model;
            }
        });
    }
    ctx.data_mut(|data| {
        if show_model {
            data.insert_temp(key, route);
        } else {
            data.remove_temp::<&'static str>(key);
        }
    });
    if !compact || show_model {
        toolbar(ui);
    }
    let space = ui.available_rect_before_wrap().intersect(workspace);
    let mut model = space;
    let rect = if show_model {
        None
    } else {
        let mut properties = space;
        if compact {
            model.max.x = model.min.x;
        } else {
            let width = (space.width() * 0.43).clamp(340., 480.);
            properties.min.x = space.right() - width;
            model.max.x = properties.left() - 8.;
        }
        Some(properties)
    };
    ctx.data_mut(|data| {
        data.insert_temp(
            egui::Id::new("properties-slot"),
            PropertiesSlot {
                route,
                rect,
                floating: None,
            },
        )
    });
    model
}

pub(crate) fn properties_body_settled(ui: &egui::Ui) -> bool {
    ui.data(|data| {
        data.get_temp::<bool>(egui::Id::new("object-editor-layout-settled"))
            .unwrap_or(true)
    })
}
pub(super) fn requests(ctx: &egui::Context) -> Vec<Request> {
    ctx.data(|d| d.get_temp::<Vec<Request>>(egui::Id::new("utility-panel-requests")))
        .unwrap_or_default()
}
pub fn native(ctx: &egui::Context, route: &str) -> bool {
    ctx.data(|d| d.get_temp::<String>(egui::Id::new("native-utility-route")))
        .as_deref()
        == Some(route)
}
/// A detached view still registers from its owner, but draws its form only in its own window.
pub fn request(ctx: &egui::Context, route: &str, title: &str) -> bool {
    if !layout(ctx, route).detached {
        return false;
    }
    ctx.data_mut(|d| {
        let requests =
            d.get_temp_mut_or_default::<Vec<Request>>(egui::Id::new("utility-panel-requests"));
        if !requests.iter().any(|r| r.route == route) {
            requests.push(Request {
                route: route.into(),
                title: title.into(),
            });
        }
    });
    true
}
/// The same affordance and vocabulary belongs to Console and every spatial property panel.
pub fn dock_button(ui: &mut egui::Ui, route: &str) -> egui::Response {
    let detached = native(ui.ctx(), route);
    let (label, help) = match (detached, route) {
        (true, "console") => ("Dock in Studio", "Return the Console to the main window."),
        (true, _) => (
            "Dock in viewport",
            "Return this panel to the viewport. Keep its current settings and draft.",
        ),
        (false, "console") => (
            "Open in separate window",
            "Open the Console in its own window.",
        ),
        (false, _) => (
            "Open in separate window",
            "Open this panel in a separate window to free viewport space. Keep its current settings and draft.",
        ),
    };
    let response = widgets::button::toolbar_icon(
        ui,
        if detached { Icon::Dock } else { Icon::PopOut },
        label,
        help,
        None,
        true,
    );
    if response.clicked() {
        update(ui.ctx(), route, |layout| layout.detached = !detached);
        ui.ctx().request_repaint();
    }
    response
}

pub(super) fn object_window(
    ctx: &egui::Context,
    route: &str,
    identity: egui::Id,
    title: &str,
    mut open: Option<&mut bool>,
    contents: impl FnOnce(&mut egui::Ui),
) -> Option<egui::InnerResponse<Option<()>>> {
    if open.as_deref().is_some_and(|value| !value) {
        return None;
    }
    let slot = ctx
        .data(|data| data.get_temp::<PropertiesSlot>(egui::Id::new("properties-slot")))
        .filter(|slot| slot.route == route);
    let floating = slot.and_then(|slot| slot.floating);
    let detached = floating.is_none() && native(ctx, route);
    let key = egui::Id::new(("viewport-panel-session", ctx.viewport_id(), route));
    let frame = ctx.cumulative_frame_nr();
    let (fresh, changed_identity) = ctx.data_mut(|d| {
        let previous = d.get_temp::<(u64, egui::Id)>(key);
        d.insert_temp(key, (frame, identity));
        let changed_identity = previous.is_none_or(|(_, id)| id != identity);
        let fresh = changed_identity || previous.is_some_and(|(last, _)| frame > last + 1);
        (fresh, changed_identity)
    });
    let suppressed = !detached && docked_properties_suppressed(ctx);
    if fresh && !detached && !suppressed && floating.is_none() {
        update(ctx, route, |layout| layout.position = None);
    }
    if !detached && floating.is_none() && request(ctx, route, title) {
        ctx.data_mut(|d| d.remove::<egui::Rect>(egui::Id::new("object-editor-rect")));
        return None;
    }
    if suppressed {
        // Selection does not open editors while maximized. A new form can still
        // be requested from an explicit editing command in the work area.
        if changed_identity {
            ctx.data_mut(|data| data.insert_temp(egui::Id::new("docked-properties-request"), true));
            ctx.request_repaint();
        }
        return None;
    }
    let slot = slot.filter(|_| !detached);
    if slot.is_some_and(|slot| slot.rect.is_none()) {
        return None;
    }
    let owner_canvas = ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("object-editor-canvas")))
        .filter(|r| r.is_finite() && r.width() > 200.);
    let canvas = owner_canvas.unwrap_or(ctx.viewport_rect());
    let bounds = if let Some(rect) = slot.and_then(|slot| slot.rect) {
        rect
    } else if detached {
        ctx.viewport_rect().shrink(8.)
    } else {
        let mut safe = canvas.shrink(12.);
        safe.min.y = (widgets::orientation::bounds(canvas).bottom() + 8.)
            .min(safe.bottom() - 160.)
            .max(safe.top());
        // Materials has its own footer and does not share the simulation selection controls.
        if route != "material-editor" {
            safe.max.y -= ctx
                .data(|d| d.get_temp::<f32>(egui::Id::new("viewport-panel-bottom-clearance")))
                .unwrap_or(0.)
                .min((safe.height() - 220.).max(0.));
        }
        safe
    };
    let anchored_slot = floating.is_some();
    let can_detach = !anchored_slot || route == "scene-editor";
    let compact = !detached && (anchored_slot || bounds.height() < 380.);
    let placement = layout(ctx, route);
    let width = placement
        .size
        .map_or(380., |size| size[0])
        .min((bounds.width() - 16.).max(220.));
    // Natural content height is a result, not the next frame's size budget.
    // Feeding it back progressively collapses the scroll body around its footer.
    let height = if detached || slot.is_some() {
        bounds.height()
    } else {
        600_f32.min(bounds.height())
    }
    .max(160.);
    let position = placement
        .position
        .map(egui::Pos2::from)
        .unwrap_or(bounds.right_bottom());
    let mut close = false;
    let mut drag_delta = egui::Vec2::ZERO;
    let draw = |ui: &mut egui::Ui| {
        if compact {
            ui.spacing_mut().item_spacing.y = 2.;
        }
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("compact-object-editor"), compact));
        if ctx
            .data(|d| d.get_temp::<bool>(egui::Id::new("object-editor-blocked")))
            .unwrap_or(false)
        {
            ui.disable();
        }
        ctx.data_mut(|d| {
            d.insert_temp(
                egui::Id::new("object-editor-body-height"),
                if anchored_slot {
                    ui.max_rect().bottom()
                } else {
                    ui.cursor().top() + height - 32.
                },
            );
            d.insert_temp(
                egui::Id::new("object-editor-pinned-footer"),
                detached || (slot.is_some() && !anchored_slot),
            );
            d.insert_temp(
                egui::Id::new("object-editor-layout-settled"),
                slot.is_some() || detached,
            );
        });
        let header = ui
            .horizontal(|ui| {
                let (name, kind) = title.split_once(" · ").unwrap_or((title, ""));
                let document = crate::source::Kind::ALL
                    .into_iter()
                    .find(|k| k.label() == kind);
                let icon = match if kind.is_empty() { name } else { kind } {
                    "Solid" => Icon::Solid,
                    "Attachment" => Icon::Connect,
                    "Position & Rotation" | "Align Origins" | "Align to Plane" => Icon::Transform,
                    "Removal review" => Icon::Warning,
                    "Initial placement" => Icon::Transform,
                    "Environment" => Icon::Scene,
                    "World Lighting" => Icon::Light,
                    "Create Joint" => Icon::Joint,
                    "Rotational Joint" => Icon::JointRotational,
                    "Linear Joint" => Icon::JointLinear,
                    "Fixed Joint" => Icon::JointFixed,
                    "Battery" => Icon::Battery,
                    "Computing" => Icon::Host,
                    "Charging port" => Icon::ChargePort,
                    "Contact sensor" | "Range sensor" | "Camera" => Icon::ContactSensor,
                    "IMU" => Icon::Imu,
                    "Indicator Light" => Icon::Light,
                    _ if kind.contains("Joint") => Icon::Joint,
                    _ => Icon::Box,
                };
                widgets::dialog::identity_icon(
                    ui,
                    document.map_or(icon, Icon::definition),
                    if compact { 24. } else { 30. },
                );
                ui.allocate_ui_with_layout(
                    egui::vec2(
                        (ui.available_width() - if can_detach { 82. } else { 36. }).max(60.),
                        if compact { 30. } else { 42. },
                    ),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(name)
                                    .font(super::typography::semibold(16.))
                                    .color(theme::PROPERTIES_HEADING.color()),
                            )
                            .truncate()
                            .selectable(false),
                        )
                        .on_hover_text(name);
                        if !kind.is_empty() && (!compact || anchored_slot) {
                            ui.add(
                                egui::Label::new(egui::RichText::new(kind).small().color(
                                    document.map_or(theme::SECONDARY, theme::document).color(),
                                ))
                                .selectable(false),
                            );
                        }
                    },
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = widgets::button::toolbar_icon(
                        ui,
                        Icon::Close,
                        "Close object editor",
                        "Discard this preview and close the editor.",
                        None,
                        true,
                    )
                    .clicked();
                    if can_detach {
                        dock_button(ui, route);
                    }
                });
            })
            .response;
        if !detached && slot.is_none() {
            let mut grip = header.rect;
            grip.max.x -= 82.;
            let response = ui
                .interact(
                    grip,
                    egui::Id::new(("panel-header-drag", route)),
                    egui::Sense::drag(),
                )
                .on_hover_text("Drag to move panel")
                .on_hover_cursor(egui::CursorIcon::Grab);
            if response.dragged() {
                drag_delta = ui.input(|i| i.pointer.delta());
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
        }
        ui.add_space(if compact { 0. } else { 10. });
        ui.separator();
        ui.add_space(if compact { 0. } else { 6. });
        if ctx
            .data(|d| d.get_temp::<bool>(egui::Id::new("object-editor-return")))
            .unwrap_or(false)
        {
            let enabled = ctx
                .data(|d| d.get_temp::<bool>(egui::Id::new("object-editor-return-enabled")))
                .unwrap_or(false);
            if widgets::button::icon_action(
                ui,
                Icon::Back,
                "Back to removal review",
                widgets::Action::Ordinary,
                enabled,
            )
            .on_disabled_hover_text(
                "Apply or cancel this draft before returning to removal review.",
            )
            .clicked()
            {
                ctx.data_mut(|d| {
                    d.insert_temp(egui::Id::new("object-editor-return-request"), true)
                });
            }
            ui.add_space(6.);
        }
        if let Some(message) =
            ctx.data(|d| d.get_temp::<String>(egui::Id::new("object-editor-pending")))
        {
            widgets::surface::Surface::Inset.show(ui, |ui| {
                ui.label(
                    egui::RichText::new(message)
                        .small()
                        .color(theme::WARNING.color()),
                );
            });
            ui.add_space(6.);
        }
        contents(ui);
        ctx.data_mut(|d| {
            d.remove_temp::<f32>(egui::Id::new("object-editor-body-height"));
            d.remove_temp::<bool>(egui::Id::new("object-editor-pinned-footer"));
            d.remove_temp::<bool>(egui::Id::new("object-editor-layout-settled"));
            d.remove_temp::<bool>(egui::Id::new("compact-object-editor"));
        });
    };
    let result = if detached {
        egui::CentralPanel::default()
            .frame(
                widgets::surface::Surface::Properties
                    .frame()
                    .inner_margin(16.),
            )
            .show(
                &mut egui::Ui::new(
                    ctx.clone(),
                    egui::Id::new(("utility-body", route)),
                    egui::UiBuilder::new().max_rect(ctx.viewport_rect()),
                ),
                |ui| {
                    ui.push_id(identity, draw);
                },
            );
        None
    } else if let Some((panel, canvas)) = floating {
        let (rect, ()) = panel.show(ctx, canvas, egui::Id::new((route, identity)), true, draw);
        super::annotations::protect(ctx, rect);
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("object-editor-rect"), rect));
        None
    } else if slot.is_some() {
        egui::Area::new(egui::Id::new(("workbench-properties", route)))
            .fixed_pos(bounds.min)
            .constrain(false)
            .default_size(bounds.size())
            .order(egui::Order::Middle)
            .show(ctx, |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(bounds));
                ui.allocate_rect(bounds, egui::Sense::hover());
                ui.painter().rect_filled(
                    bounds,
                    0.,
                    widgets::surface::Surface::Properties.frame().fill,
                );
                let body = bounds.shrink(12.);
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(body)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                    |ui| {
                        ui.set_width(body.width());
                        ui.set_min_height(body.height());
                        ui.push_id(identity, draw);
                    },
                );
            });
        super::annotations::protect(ctx, bounds);
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("object-editor-rect"), bounds));
        None
    } else {
        egui::Window::new(title)
            .id(egui::Id::new(("viewport-object-editor", route)))
            .title_bar(false)
            .collapsible(false)
            .movable(false)
            .resizable(false)
            .constrain_to(bounds)
            .pivot(egui::Align2::RIGHT_BOTTOM)
            .current_pos(position)
            .default_width(width)
            .min_width(220_f32.min(width - 32.))
            .max_width((bounds.width() - 32.).min(520.))
            .default_height(height - 32.)
            .max_height(bounds.height() - 32.)
            .frame(
                widgets::surface::Surface::Viewport
                    .frame()
                    .fill(theme::PROPERTIES.color()),
            )
            .show(ctx, |ui| {
                ui.push_id(identity, |ui| {
                    widgets::surface::viewport_body(ui, if compact { 6. } else { 12. }, draw);
                });
            })
    };
    if close && let Some(value) = open.as_mut() {
        **value = false;
    }
    if let Some(result) = &result {
        let rect = result.response.rect;
        super::annotations::protect(ctx, rect);
        let anchor = rect.right_bottom() + drag_delta;
        update(ctx, route, |layout| {
            layout.position = Some(anchor.into());
            layout.size = Some(rect.size().into());
        });
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("object-editor-rect"), rect));
    }
    result
}

#[cfg(test)]
mod tests;
