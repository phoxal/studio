//! Shared movable viewport panels and modeless native-window placement.
use super::{icons::Icon, theme, widgets};
use bevy_egui::egui;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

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
    use egui::{Event, PointerButton};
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
    let (start, release, pointer, held, focused) = ui.input(|input| {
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
    });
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
    egui::Area::new(id)
        .order(egui::Order::Middle)
        .fixed_pos(bounds.min)
        .constrain(false)
        .default_size(bounds.size())
        .fade_in(false)
        .enabled(enabled)
        .sense(egui::Sense::click_and_drag())
        .show(ctx, |ui| {
            ui.set_max_size(bounds.size());
            ui.set_clip_rect(ui.clip_rect().intersect(bounds));
            widgets::surface::Surface::Floating
                .frame()
                .corner_radius(4)
                .inner_margin(9.)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    body(ui);
                })
                .response
                .rect
                .intersect(bounds)
        })
        .inner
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
        d.remove::<f32>(egui::Id::new("placement-orientation-right"));
        d.remove::<PropertiesSlot>(egui::Id::new("properties-slot"));
        d.insert_temp(
            egui::Id::new("utility-panel-requests"),
            Vec::<Request>::new(),
        )
    });
}

pub(crate) fn component_placement_orientation(
    ctx: &egui::Context,
    mut canvas: egui::Rect,
) -> egui::Rect {
    let panel = layout(ctx, "assembly-editor");
    let panel_width = panel.size.map_or(380., |size| size[0]);
    // Keep the entire height available for placement fields on short windows.
    if !panel.detached && canvas.height() < 460. && canvas.width() >= panel_width + 150. {
        canvas.max.x = canvas.left() + 124.;
        canvas.min.y += 26.;
        let right = widgets::orientation::bounds(canvas).right() + 12.;
        ctx.data_mut(|data| data.insert_temp(egui::Id::new("placement-orientation-right"), right));
    }
    canvas
}

#[derive(Clone, Copy)]
struct PropertiesSlot {
    route: &'static str,
    rect: Option<egui::Rect>,
    anchored: bool,
}

pub(crate) fn anchor_properties(
    ctx: &egui::Context,
    route: &'static str,
    rect: Option<egui::Rect>,
) {
    ctx.data_mut(|data| {
        data.insert_temp(
            egui::Id::new("properties-slot"),
            PropertiesSlot {
                route,
                rect,
                anchored: true,
            },
        );
    });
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
                anchored: false,
            },
        )
    });
    model
}

pub(crate) fn properties_body_settled(ui: &egui::Ui) -> bool {
    ui.data(|data| {
        data.get_temp::<bool>(egui::Id::new("object-editor-pinned-footer"))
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
    let response = widgets::button::toolbar_icon(
        ui,
        if detached { Icon::Dock } else { Icon::PopOut },
        if detached {
            "Dock in viewport"
        } else {
            "Open in separate window"
        },
        if detached {
            "Return this panel to the viewport. Keep its current settings and draft."
        } else {
            "Open this panel in a separate window to free viewport space. Keep its current settings and draft."
        },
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
    let detached = native(ctx, route);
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
    if fresh && !detached && !suppressed {
        update(ctx, route, |layout| layout.position = None);
    }
    if !detached && request(ctx, route, title) {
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
    let slot = (!detached)
        .then(|| ctx.data(|data| data.get_temp::<PropertiesSlot>(egui::Id::new("properties-slot"))))
        .flatten()
        .filter(|slot| slot.route == route);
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
        let placement_right = (route == "assembly-editor")
            .then(|| ctx.data(|d| d.get_temp::<f32>(egui::Id::new("placement-orientation-right"))))
            .flatten();
        if let Some(right) = placement_right {
            safe.min.x = safe.min.x.max(right);
        } else {
            safe.min.y = (widgets::orientation::bounds(canvas).bottom() + 8.)
                .min(safe.bottom() - 160.)
                .max(safe.top());
        }
        // Materials has its own footer and does not share the simulation selection controls.
        if route != "material-editor" {
            safe.max.y -= ctx
                .data(|d| d.get_temp::<f32>(egui::Id::new("viewport-panel-bottom-clearance")))
                .unwrap_or(0.)
                .min((safe.height() - 220.).max(0.));
        }
        safe
    };
    let anchored_slot = slot.is_some_and(|slot| slot.anchored);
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
                ui.cursor().top() + height - 32.,
            );
            d.insert_temp(
                egui::Id::new("object-editor-pinned-footer"),
                detached || (slot.is_some() && !anchored_slot),
            );
        });
        let header = ui
            .horizontal(|ui| {
                let (name, kind) = title.split_once(" · ").unwrap_or((title, ""));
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
                widgets::dialog::identity_icon(ui, icon, if compact { 24. } else { 30. });
                ui.allocate_ui_with_layout(
                    egui::vec2(
                        (ui.available_width() - 82.).max(60.),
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
                                egui::Label::new(
                                    egui::RichText::new(kind)
                                        .small()
                                        .color(theme::SECONDARY.color()),
                                )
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
                    dock_button(ui, route);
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
    } else if anchored_slot {
        let rect = anchored(
            ctx,
            egui::Id::new(("design-properties", route)),
            bounds,
            true,
            |ui| ui.push_id(identity, draw).inner,
        );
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
