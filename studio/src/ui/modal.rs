//! One native task-window shell and shared form/action composition.
//! The application retains all drafts, validation and source transactions.
#[cfg(target_os = "macos")]
pub(crate) mod resize;
mod utility;
use super::{theme, widgets};
use crate::app::Editor;
use bevy::{
    camera::RenderTarget,
    ecs::schedule::ScheduleLabel,
    prelude::*,
    window::{
        EnabledButtons, PrimaryWindow, WindowCloseRequested, WindowRef, WindowResizeConstraints,
        WindowResolution,
    },
};
use bevy_egui::{EguiContext, EguiContexts, EguiSchedule, PrimaryEguiContext, egui};

const TASK_INSET: i8 = 16;
const ACTION_GAP: f32 = 12.;

#[derive(Clone, Copy)]
struct BodyMeasurement {
    key: egui::Id,
    bottom: f32,
    overflow: f32,
}

const LIBRARY_ROUTE: &str = "system-library";

fn is_library_browser(id: &str) -> bool {
    matches!(id, LIBRARY_ROUTE | crate::library_ui::SCENE_PICKER_ROUTE)
}

fn uses_viewport_height(id: &str) -> bool {
    id == "settings" || is_library_browser(id)
}

#[derive(Clone, PartialEq)]
struct Request {
    id: String,
    title: String,
    parent: Option<String>,
}
#[derive(Component)]
struct TaskCamera;
#[derive(Component)]
struct ActiveTaskCamera;
#[derive(Component, Default)]
struct RetiringTask {
    native_close_requested: bool,
}
struct PausedTask {
    surface: (Request, Entity, Entity),
    #[cfg(target_os = "macos")]
    native_owner_size: Option<(f64, f64)>,
}
#[derive(Resource, Default)]
struct Host {
    exiting: bool,
    current: Option<(Request, Entity, Entity)>,
    parents: Vec<PausedTask>,
    #[cfg(target_os = "macos")]
    native_owner_size: Option<(f64, f64)>,
}
#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
struct TaskPass;
pub struct Plugin;
/// A task owns input until it completes. Only that task may launch a subtask.
pub(crate) fn blocks_owner(editor: &Editor) -> bool {
    crate::workbench::search_active(editor) || task_owns_input(editor)
}

pub(crate) fn task_owns_input(editor: &Editor) -> bool {
    editor.native_modal.is_some()
        || crate::assembly_ui::design::confirming_discard(editor)
        || crate::construction::exporting_solid(editor)
        || editor.settings
        || editor.project_settings.is_some()
        || editor.cache.open
        || crate::code_editor::busy(editor)
        || editor.new_root.is_some()
        || editor.scenario_save_prompt
        || editor.pending.is_some()
        || editor.error.is_some()
        || editor.recovery.is_some()
        || crate::assembly_ui::choosing_project_component(editor)
        || editor.welcome.busy()
        || editor.picker.is_some()
}
impl bevy::prelude::Plugin for Plugin {
    fn build(&self, app: &mut App) {
        #[cfg(target_os = "macos")]
        resize::install(app);
        app.add_plugins(utility::Plugin)
            .init_resource::<Host>()
            .add_message::<bevy::window::WindowClosing>()
            .add_message::<bevy::window::WindowDestroyed>()
            .add_message::<bevy::app::AppExit>()
            .add_systems(Update, (finish_retiring, shutdown, sync).chain())
            .add_systems(TaskPass, render);
    }
}
fn requests() -> egui::Id {
    egui::Id::new("native-modal-requests")
}
pub fn begin(ctx: &egui::Context) {
    super::panels::begin(ctx);
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new("native-modal-enabled"), true);
        d.insert_temp(requests(), Vec::<Request>::new());
    });
}
pub struct Response {
    close: bool,
}
impl Response {
    pub fn should_close(&self) -> bool {
        self.close
    }
}
pub fn show(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    contents: impl FnOnce(&mut egui::Ui),
) -> Response {
    show_owned(ctx, id, title, None, contents)
}
pub fn show_child(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    parent: &str,
    contents: impl FnOnce(&mut egui::Ui),
) -> Response {
    show_owned(ctx, id, title, Some(parent), contents)
}
fn show_owned(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    parent: Option<&str>,
    contents: impl FnOnce(&mut egui::Ui),
) -> Response {
    let native = widgets::dialog::is_native(ctx);
    if !native
        && ctx
            .data(|d| d.get_temp::<bool>(egui::Id::new("native-modal-enabled")))
            .unwrap_or(false)
    {
        ctx.data_mut(|d| {
            let entries = d.get_temp_mut_or_default::<Vec<Request>>(requests());
            entries.push(Request {
                id: id.into(),
                title: title.into(),
                parent: parent.map(str::to_owned),
            });
        });
        return Response { close: false };
    }
    if native {
        if ctx
            .data(|d| d.get_temp::<String>(egui::Id::new("native-modal-id")))
            .as_deref()
            != Some(id)
        {
            return Response { close: false };
        }
        let inset = if id == "settings" { 0 } else { TASK_INSET };
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(theme::SURFACE.color())
                    .inner_margin(inset),
            )
            .show(
                &mut egui::Ui::new(
                    ctx.clone(),
                    egui::Id::new(id),
                    egui::UiBuilder::new()
                        .layer_id(egui::LayerId::background())
                        .max_rect(egui::Rect::from_min_size(
                            ctx.viewport_rect().min,
                            egui::vec2(
                                ctx.viewport_rect().width(),
                                if ctx
                                    .data(|d| {
                                        d.get_temp::<bool>(egui::Id::new("native-modal-measuring"))
                                    })
                                    .unwrap_or(false)
                                {
                                    ctx.data(|d| {
                                        d.get_temp::<f32>(egui::Id::new("native-modal-max-height"))
                                    })
                                    .unwrap_or(720.)
                                } else {
                                    ctx.viewport_rect().height()
                                },
                            ),
                        )),
                ),
                |ui| {
                    let top = ui.cursor().min.y;
                    let measurement = egui::Id::new("native-modal-body");
                    widgets::numeric::form_scope(ui, contents);
                    // CentralPanel fills the viewport even for a short form. Measure the
                    // cursor after the last row, excluding its trailing item spacing.
                    let bottom = ui.cursor().top() - ui.spacing().item_spacing.y;
                    ctx.data_mut(|d| {
                        let mut height = bottom - top + 2. * f32::from(inset);
                        if let Some(body) = d.get_temp::<BodyMeasurement>(measurement) {
                            d.remove::<BodyMeasurement>(measurement);
                            // Include wrapped buttons and any validation below the scroll area.
                            d.insert_temp(body.key, bottom - body.bottom);
                            height += body.overflow;
                        }
                        d.insert_temp(egui::Id::new("native-modal-content-height"), height)
                    });
                },
            );
        Response { close: false }
    } else {
        // Deterministic offscreen tests use the same form and footer without an OS window.
        let response = egui::Modal::new(egui::Id::new(id)).show(ctx, |ui| {
            ui.set_width(488_f32.min((ctx.viewport_rect().width() - 64.).max(240.)));
            ui.heading(title);
            ui.add_space(16.);
            widgets::numeric::form_scope(ui, contents);
        });
        Response {
            close: response.should_close(),
        }
    }
}
/// The content area scrolls independently; the separated action bar stays at the bottom.
pub fn body<R>(ui: &mut egui::Ui, id: &str, contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let key = ui.id().with(("native-footer-height", id));
    let max = if widgets::dialog::is_native(ui.ctx()) {
        let reserve = ui
            .ctx()
            .data(|d| d.get_temp::<f32>(key))
            .unwrap_or_else(|| {
                2. * ACTION_GAP + ui.spacing().interact_size.y.max(theme::CONTROL_HEIGHT)
            });
        (ui.available_height() - reserve).max(0.)
    } else {
        (ui.ctx().viewport_rect().height() - 280.).clamp(80., 360.)
    };
    let start = ui.cursor().min.y;
    let output = egui::ScrollArea::vertical()
        .id_salt(id)
        .max_height(max)
        .min_scrolled_height(0.)
        .scroll_bar_visibility(
            if ui
                .ctx()
                .data(|d| d.get_temp::<bool>(egui::Id::new("native-modal-refit")))
                .unwrap_or(false)
                || ui
                    .ctx()
                    .data(|d| d.get_temp::<f32>(egui::Id::new("native-modal-target-height")))
                    .is_some_and(|height| (height - ui.ctx().viewport_rect().height()).abs() > 2.)
            {
                egui::scroll_area::ScrollBarVisibility::AlwaysHidden
            } else {
                egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded
            },
        )
        .auto_shrink([
            false,
            ui.ctx()
                .data(|d| d.get_temp::<bool>(egui::Id::new("native-modal-measuring")))
                .unwrap_or(true),
        ])
        .show(ui, contents);
    if widgets::dialog::is_native(ui.ctx()) {
        // ScrollAreaOutput.inner_rect is the pre-shrink rectangle. The cursor
        // gives the space actually allocated after auto-shrink has been applied.
        let allocated = ui.cursor().min.y - start - ui.spacing().item_spacing.y;
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                egui::Id::new("native-modal-body"),
                BodyMeasurement {
                    key,
                    bottom: start + allocated,
                    overflow: output.content_size.y - allocated,
                },
            )
        });
    }
    output.inner
}
pub fn footer(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) {
    let pinned = ui
        .ctx()
        .data(|d| d.get_temp::<String>(egui::Id::new("native-utility-route")))
        .map(|route| {
            let key = egui::Id::new(("utility-footer-height", route));
            let height = ui.ctx().data(|d| d.get_temp::<f32>(key)).unwrap_or(80.);
            ui.add_space(
                (ui.ctx().viewport_rect().bottom() - 16. - height - ui.cursor().top()).max(0.),
            );
            (key, ui.cursor().top())
        });
    let compact = widgets::dialog::uses_compact_footer(ui.ctx());
    #[cfg(target_os = "macos")]
    if widgets::dialog::is_native(ui.ctx()) {
        resize::pin_footer(
            ui,
            ui.cursor().top() - ui.spacing().item_spacing.y
                + if compact { 1. } else { ACTION_GAP / 2. },
        );
    }
    if widgets::dialog::is_native(ui.ctx()) && pinned.is_none() && !compact {
        // The scroll area has already advanced the cursor by one item spacing.
        ui.add_space(ACTION_GAP - ui.spacing().item_spacing.y);
        ui.painter().hline(
            ui.available_rect_before_wrap().x_range(),
            ui.cursor().top(),
            ui.visuals().widgets.noninteractive.bg_stroke,
        );
        ui.add_space(ACTION_GAP);
    } else {
        ui.add_space(if compact { 0. } else { 20. });
        ui.separator();
        ui.add_space(if compact { 0. } else { 12. });
    }
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), theme::CONTROL_HEIGHT),
        egui::Layout::right_to_left(egui::Align::Center),
        contents,
    );
    if let Some((key, start)) = pinned {
        let height = ui.cursor().top() - start;
        ui.ctx().data_mut(|d| d.insert_temp(key, height));
    }
}
#[derive(Default)]
pub struct Actions {
    pub apply: bool,
    pub cancel: bool,
}
pub fn actions(ui: &mut egui::Ui, label: &str, enabled: bool) -> Actions {
    let actions = widgets::dialog::Footer {
        accept: label,
        enabled,
        dismiss: "Cancel",
        remove: None,
    }
    .show(ui);
    Actions {
        apply: actions.accept,
        cancel: actions.dismiss,
    }
}
fn size(id: &str) -> (u32, u32) {
    match id {
        "solid-editor" | "mechanism-editor" | "integration-editor" => (540, 640),
        "driver-editor" => (660, 720),
        "driver-delete" => (500, 370),
        "assembly-editor" | "source-editor" | "scene-editor" | "placement-editor"
        | "scene-frame-editor" | "material-editor" => (560, 620),
        crate::scenario_ui::TEST_RUNNER_ROUTE => (620, 480),
        crate::scenario_ui::TEST_CONFIGURATION_ROUTE => (620, 390),
        "build-result" => (700, 620),
        crate::integration_ui::BOM_ROUTE => (740, 520),
        crate::release::ui::ROUTE => (620, 420),
        crate::software_check::build::OUTPUT_ROUTE => (560, 530),
        LIBRARY_ROUTE => (1120, 720),
        crate::library_ui::SCENE_PICKER_ROUTE => (820, 520),
        "new-root" => (560, 590),
        "work-discoveries" => (620, 540),
        "work-task" => (580, 410),
        "settings" => (1120, 690),
        crate::project_settings::ROUTE => (680, 480),
        "cache-manager" => (580, 530),
        "code-editor" => (580, 570),
        "work-progress" => (520, 190),
        _ => (560, 300),
    }
}
/// Content-sized opening and manual resizing have separate owners.
fn minimum(id: &str) -> Vec2 {
    match id {
        "settings" => Vec2::new(760., 460.),
        crate::project_settings::ROUTE => Vec2::new(460., 340.),
        crate::integration_ui::BOM_ROUTE => Vec2::new(520., 340.),
        crate::release::ui::ROUTE => Vec2::new(480., 390.),
        "driver-editor" => Vec2::new(560., 420.),
        crate::scenario_ui::TEST_RUNNER_ROUTE => Vec2::new(460., 240.),
        crate::scenario_ui::TEST_CONFIGURATION_ROUTE => Vec2::new(460., 360.),
        crate::software_check::build::OUTPUT_ROUTE => Vec2::new(460., 240.),
        LIBRARY_ROUTE => Vec2::new(860., 520.),
        crate::library_ui::SCENE_PICKER_ROUTE => Vec2::new(560., 420.),
        "driver-delete" => Vec2::new(440., 260.),
        crate::assembly_ui::design::DISCARD_ROUTE => Vec2::new(440., 240.),
        crate::construction::SOLID_EXPORT_ROUTE => Vec2::new(460., 320.),
        "new-root" | "work-discoveries" => Vec2::new(460., 300.),
        "source-editor" => Vec2::new(460., 240.),
        "placement-editor" => Vec2::new(460., 420.),
        "work-task" => Vec2::new(440., 240.),
        "work-progress" => Vec2::new(420., 150.),
        "workbench-error" => Vec2::new(420., 256.),
        _ => Vec2::new(420., 200.),
    }
}
fn available_browser_space(owner: Entity, window: &Window) -> Vec2 {
    let available = window.resolution.size() - Vec2::splat(48.);
    #[cfg(target_os = "macos")]
    let available = native_window(owner)
        .and_then(|window| {
            let screen = window.screen()?;
            let content = window.contentRectForFrameRect(screen.visibleFrame());
            Some(Vec2::new(
                content.size.width as f32,
                content.size.height as f32,
            ))
        })
        .map_or(available, |screen| available.min(screen));
    #[cfg(not(target_os = "macos"))]
    let _ = owner;
    available.floor().max(Vec2::ONE)
}
fn fit_initial(task: &mut Window, content_height: f32, viewport: Vec2, maximum: f32) {
    if task.visible {
        return;
    }
    let height = content_height.ceil().clamp(
        task.resize_constraints.min_height,
        maximum.max(task.resize_constraints.min_height),
    );
    if (task.resolution.height() - height).abs() > 1. {
        task.resolution.set(task.resolution.width(), height);
    }
    // Wait for the input/render viewport to acknowledge the fitted size before
    // showing it. Fitting after display would fight the user's resize gesture.
    let fitted = Vec2::new(task.resolution.width(), height);
    if viewport.is_finite() && (viewport - fitted).abs().max_element() <= 2. {
        task.visible = true;
        task.focused = true;
    }
}
fn constrained(mut origin: [f64; 2], size: [f64; 2], screen: [f64; 4]) -> [f64; 2] {
    for axis in 0..2 {
        origin[axis] = origin[axis].clamp(
            screen[axis],
            screen[axis] + (screen[axis + 2] - size[axis]).max(0.),
        );
    }
    origin
}
#[cfg(target_os = "macos")]
fn constrain_native(entity: Entity) {
    if let Some(task) = native_window(entity)
        && let Some(screen) = task.screen()
    {
        let frame = task.frame();
        let bounds = screen.visibleFrame();
        let [x, y] = constrained(
            [frame.origin.x, frame.origin.y],
            [frame.size.width, frame.size.height],
            [
                bounds.origin.x,
                bounds.origin.y,
                bounds.size.width,
                bounds.size.height,
            ],
        );
        if (x - frame.origin.x).abs() > 0.5 || (y - frame.origin.y).abs() > 0.5 {
            let mut at = frame.origin;
            at.x = x;
            at.y = y;
            task.setFrameOrigin(at);
        }
    }
}
#[cfg(target_os = "macos")]
fn center_native_task(parent: &objc2_app_kit::NSWindow, task: &objc2_app_kit::NSWindow) {
    let owner = parent.frame();
    let frame = task.frame();
    let screen = parent
        .screen()
        .map(|s| s.visibleFrame())
        .map(|r| [r.origin.x, r.origin.y, r.size.width, r.size.height]);
    let [x, y] = task_origin(
        [
            owner.origin.x,
            owner.origin.y,
            owner.size.width,
            owner.size.height,
        ],
        [frame.size.width, frame.size.height],
        screen,
    );
    let mut origin = frame.origin;
    origin.x = x;
    origin.y = y;
    task.setFrameOrigin(origin);
}
/// Place in the owner's coordinate space, including screens left/above the primary display.
fn task_origin(parent: [f64; 4], size: [f64; 2], screen: Option<[f64; 4]>) -> [f64; 2] {
    let mut origin = [
        parent[0] + (parent[2] - size[0]) / 2.,
        parent[1] + (parent[3] - size[1]) / 2.,
    ];
    if let Some(screen) = screen {
        origin = constrained(origin, size, screen);
    }
    origin
}
fn parent_position(
    parent: Option<&Window>,
    width: u32,
    height: u32,
) -> bevy::window::WindowPosition {
    if let Some(parent) = parent
        && let bevy::window::WindowPosition::At(at) = parent.position
    {
        let scale = f64::from(parent.resolution.scale_factor());
        let [x, y] = task_origin(
            [
                f64::from(at.x),
                f64::from(at.y),
                f64::from(parent.resolution.physical_width()),
                f64::from(parent.resolution.physical_height()),
            ],
            [f64::from(width) * scale, f64::from(height) * scale],
            None,
        );
        bevy::window::WindowPosition::At(IVec2::new(x.round() as i32, y.round() as i32))
    } else {
        bevy::window::WindowPosition::Automatic
    }
}
fn pause_surface(commands: &mut Commands, camera: Entity, paused: bool) {
    commands
        .entity(camera)
        .insert(bevy_egui::EguiContextSettings {
            run_manually: paused,
            ..default()
        });
    // Retain the computed target size and projection. Replacing Camera with
    // defaults makes a resumed native window stop painting until a resize.
    commands
        .entity(camera)
        .entry::<Camera>()
        .and_modify(move |mut camera| camera.is_active = !paused);
    if paused {
        // A parked context produces no frame. Exclude it from Egui's output
        // consumer instead of leaving an empty required output in that query.
        commands
            .entity(camera)
            .remove::<(ActiveTaskCamera, bevy_egui::EguiFullOutput)>();
    } else {
        commands.entity(camera).insert((
            ActiveTaskCamera,
            bevy_egui::EguiInput::default(),
            bevy_egui::EguiFullOutput::default(),
        ));
    }
}
fn retire_surface(commands: &mut Commands, (_request, window, camera): (Request, Entity, Entity)) {
    commands.entity(camera).despawn();
    retire_window(commands, window, true);
}
fn retire_window(commands: &mut Commands, window: Entity, restore_owner: bool) {
    let live =
        bevy::winit::WINIT_WINDOWS.with_borrow(|windows| windows.get_window(window).is_some());
    #[cfg(target_os = "macos")]
    retire_native(window, restore_owner);
    #[cfg(not(target_os = "macos"))]
    let _ = restore_owner;
    if live {
        commands
            .entity(window)
            .insert((RetiringTask::default(), bevy::window::ClosingWindow));
        commands
            .entity(window)
            .entry::<Window>()
            .and_modify(|mut window| window.visible = false);
    } else {
        commands.entity(window).despawn();
    }
}
fn shutdown(
    _main: bevy::ecs::system::NonSendMarker,
    mut commands: Commands,
    mut host: ResMut<Host>,
    editor: Res<Editor>,
    windows: Query<Entity, With<Window>>,
    cameras: Query<Entity, With<EguiContext>>,
    mut exit: MessageWriter<bevy::app::AppExit>,
) {
    if !editor.quit {
        return;
    }
    if !host.exiting {
        host.exiting = true;
        if let Err(error) = editor.preferences.save() {
            tracing::error!(%error, "Cannot save Studio preferences during exit");
        }
        if let Err(error) = editor.persist_recovery() {
            tracing::error!(%error, "Cannot persist source recovery during exit");
        }
        host.current = None;
        host.parents.clear();
        for camera in &cameras {
            commands.entity(camera).despawn();
        }
        for window in &windows {
            retire_window(&mut commands, window, false);
        }
    } else if windows.is_empty() {
        // All native destruction/focus events have been routed while their
        // mappings were live. Winit's final exit now has no windows to tear down.
        exit.write(bevy::app::AppExit::Success);
    }
}
fn finish_retiring(
    _main: bevy::ecs::system::NonSendMarker,
    mut commands: Commands,
    mut closing: MessageReader<bevy::window::WindowClosing>,
    mut destroyed: MessageReader<bevy::window::WindowDestroyed>,
    mut windows: Query<(&Window, &mut RetiringTask)>,
) {
    // Keep the Winit mapping until its actual native destruction event has
    // arrived, so late focus notifications still have their rightful owner.
    for event in destroyed.read() {
        if windows.contains(event.window) {
            commands.entity(event.window).despawn();
        }
    }
    for event in closing.read() {
        let Ok((window, mut retiring)) = windows.get_mut(event.window) else {
            continue;
        };
        if retiring.native_close_requested {
            continue;
        }
        #[cfg(target_os = "macos")]
        if let Some(native) = native_window(event.window) {
            retiring.native_close_requested = true;
            native.close();
            continue;
        }
        // No AppKit owner exists in headless qualification or other desktops.
        if !window.focused {
            commands.entity(event.window).despawn();
        }
    }
}
fn sync(
    _main: bevy::ecs::system::NonSendMarker,
    mut commands: Commands,
    mut contexts: EguiContexts,
    (mut host, utilities): (ResMut<Host>, Option<Res<utility::Utilities>>),
    mut editor: ResMut<Editor>,
    mut closes: MessageReader<WindowCloseRequested>,
    mut windows: Query<(Entity, &mut Window, Option<&PrimaryWindow>)>,
) {
    if host.exiting {
        return;
    }
    let requested = contexts
        .ctx_mut()
        .ok()
        .and_then(|ctx| ctx.data(|d| d.get_temp::<Vec<Request>>(requests())))
        .unwrap_or_default();
    let close = closes.read().any(|event| {
        host.current
            .as_ref()
            .is_some_and(|(_, window, _)| *window == event.window)
    });
    if close && let Some((request, _, _)) = &host.current {
        crate::workbench::cancel_native_dialog(&mut editor, &request.id);
    }
    let next = requested.into_iter().rev().find(|r| {
        !close
            || host
                .current
                .as_ref()
                .is_none_or(|(current, _, _)| current.id != r.id)
    });
    // A route owns one surface for its whole lifetime. Title/parent metadata can
    // change between render passes; it must not recreate or nest that surface.
    if host.current.as_ref().map(|(r, _, _)| r.id.as_str()) != next.as_ref().map(|r| r.id.as_str())
    {
        let restoring = next
            .as_ref()
            .is_some_and(|next| host.parents.iter().any(|p| p.surface.0.id == next.id));
        let push_child = !restoring
            && next.as_ref().is_some_and(|next| {
                host.current.as_ref().is_some_and(|(current, _, _)| {
                    next.parent.as_deref() == Some(current.id.as_str())
                })
            });
        if let Some(surface) = host.current.take() {
            if push_child {
                pause_surface(&mut commands, surface.2, true);
                let paused = PausedTask {
                    surface,
                    #[cfg(target_os = "macos")]
                    native_owner_size: host.native_owner_size,
                };
                host.parents.push(paused);
            } else {
                retire_surface(&mut commands, surface);
            }
        }
        let restore = next.as_ref().and_then(|next| {
            host.parents
                .iter()
                .position(|parent| parent.surface.0.id == next.id)
        });
        if let Some(index) = restore {
            while host.parents.len() > index + 1 {
                let parent = host.parents.pop().unwrap();
                retire_surface(&mut commands, parent.surface);
            }
            let parent = host.parents.pop().unwrap();
            pause_surface(&mut commands, parent.surface.2, false);
            if let Ok((_, mut window, _)) = windows.get_mut(parent.surface.1) {
                window.focused = true;
            }
            #[cfg(target_os = "macos")]
            {
                host.native_owner_size = parent.native_owner_size;
            }
            host.current = Some(parent.surface);
        } else if let Some(request) = next {
            if request.parent.is_none() {
                while let Some(parent) = host.parents.pop() {
                    retire_surface(&mut commands, parent.surface);
                }
            }
            #[cfg(target_os = "macos")]
            {
                host.native_owner_size = None;
            }
            let parent = host
                .parents
                .last()
                .and_then(|parent| windows.get(parent.surface.1).ok())
                .or_else(|| {
                    request
                        .parent
                        .as_deref()
                        .and_then(|route| utilities.as_ref()?.window(route))
                        .and_then(|entity| windows.get(entity).ok())
                })
                .or_else(|| windows.iter().find(|(_, _, primary)| primary.is_some()));
            let maximum = parent
                .filter(|_| uses_viewport_height(&request.id))
                .map_or(Vec2::splat(f32::INFINITY), |(entity, window, _)| {
                    available_browser_space(entity, window)
                });
            let minimum = if request.id == "settings" {
                minimum(&request.id)
            } else {
                minimum(&request.id).min(maximum)
            };
            let (width, height) = size(&request.id);
            let preferred = Vec2::new(width as f32, height as f32)
                .min(maximum)
                .max(minimum.ceil());
            let (width, height) = (preferred.x as u32, preferred.y as u32);
            let resize_limit = if request.id == "settings" {
                Vec2::splat(f32::INFINITY)
            } else {
                maximum
            };
            let position = parent_position(parent.map(|(_, window, _)| window), width, height);
            let window = commands
                .spawn(Window {
                    title: request.title.clone(),
                    resolution: WindowResolution::new(width, height),
                    enabled_buttons: EnabledButtons {
                        minimize: false,
                        maximize: false,
                        close: true,
                    },
                    position,
                    resize_constraints: WindowResizeConstraints {
                        min_width: minimum.x,
                        min_height: minimum.y,
                        max_width: resize_limit.x,
                        max_height: resize_limit.y,
                    },
                    visible: false,
                    focused: false,
                    #[cfg(not(target_os = "macos"))]
                    window_level: bevy::window::WindowLevel::AlwaysOnTop,
                    ..default()
                })
                .id();
            // Font definitions must be installed before the first Context::run pass.
            // set_fonts during an active pass only takes effect on the following pass.
            let mut context = EguiContext::default();
            super::install(context.get_mut());
            let camera = commands
                .spawn((
                    Camera2d,
                    Camera::default(),
                    RenderTarget::Window(WindowRef::Entity(window)),
                    EguiSchedule::new(TaskPass),
                    TaskCamera,
                    ActiveTaskCamera,
                    context,
                ))
                .id();
            host.current = Some((request, window, camera));
        } else {
            while let Some(parent) = host.parents.pop() {
                retire_surface(&mut commands, parent.surface);
            }
            for (_, mut window, primary) in &mut windows {
                if primary.is_some() {
                    window.focused = true;
                }
            }
        }
    } else if let (Some((current, entity, _)), Some(request)) = (&mut host.current, next)
        && current.title != request.title
        && let Ok((_, mut window, _)) = windows.get_mut(*entity)
    {
        window.title.clone_from(&request.title);
        current.title = request.title;
    }
    let maximum = windows
        .iter()
        .find(|(_, _, p)| p.is_some())
        .map(|(_, w, _)| (w.resolution.height() - 96.).clamp(240., 900.))
        .unwrap_or(720.);
    if let Some((request, window, camera)) = &host.current
        && let Ok(ctx) = contexts.ctx_for_entity_mut(*camera)
        && let Some(height) =
            ctx.data(|d| d.get_temp::<f32>(egui::Id::new("native-modal-content-height")))
        && let Ok((_, mut task, _)) = windows.get_mut(*window)
    {
        if ctx
            .data_mut(|d| d.remove_temp::<bool>(egui::Id::new("native-modal-refit")))
            .unwrap_or(false)
            && !uses_viewport_height(&request.id)
        {
            let fitted = (height * ctx.zoom_factor()).ceil().clamp(
                task.resize_constraints.min_height,
                maximum.max(task.resize_constraints.min_height),
            );
            let width = task.resolution.width();
            task.resolution.set(width, fitted);
            let logical = fitted / ctx.zoom_factor();
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("native-modal-target-height"), logical));
        }
        if ctx
            .data(|d| d.get_temp::<f32>(egui::Id::new("native-modal-target-height")))
            .is_some_and(|height| (height - ctx.viewport_rect().height()).abs() <= 2.)
        {
            ctx.data_mut(|d| d.remove_temp::<f32>(egui::Id::new("native-modal-target-height")));
            // An explicit content fit can grow beyond the visible screen. Place it
            // after Winit acknowledges the new size; manual resizing stays untouched.
            #[cfg(target_os = "macos")]
            {
                constrain_native(*window);
            }
        }
        // The Library presents a resizable browser whose panes fit its viewport.
        let (fitted_height, maximum) = if uses_viewport_height(&request.id) {
            (task.resolution.height(), task.resize_constraints.max_height)
        } else {
            (height * ctx.zoom_factor(), maximum)
        };
        fit_initial(
            &mut task,
            fitted_height,
            Vec2::new(ctx.viewport_rect().width(), ctx.viewport_rect().height())
                * ctx.zoom_factor(),
            maximum,
        );
    }
    editor.native_modal = host.current.as_ref().map(|(r, _, _)| r.id.clone());
    #[cfg(target_os = "macos")]
    if let Some((request, window, _)) = &host.current
        && let Ok((_, task, _)) = windows.get(*window)
    {
        let parent = host
            .parents
            .last()
            .map(|p| p.surface.1)
            .or_else(|| {
                request
                    .parent
                    .as_deref()
                    .and_then(|route| utilities.as_ref()?.window(route))
            })
            .or_else(|| {
                windows
                    .iter()
                    .find(|(_, _, p)| p.is_some())
                    .map(|(entity, _, _)| entity)
            });
        if let Some(parent) = parent {
            place_native(*window, parent, task.visible, &mut host.native_owner_size);
        }
    }
}
#[cfg(target_os = "macos")]
fn place_native(
    task_entity: Entity,
    owner_entity: Entity,
    present: bool,
    last_owner_size: &mut Option<(f64, f64)>,
) {
    use objc2_app_kit::{NSWindowAnimationBehavior, NSWindowButton, NSWindowOrderingMode};
    let Some(marker) = objc2::MainThreadMarker::new() else {
        return;
    };
    let application = objc2_app_kit::NSApplication::sharedApplication(marker);
    let (Some(parent), Some(task)) = (native_window(owner_entity), native_window(task_entity))
    else {
        return;
    };
    // Configure the hidden NSWindow before Bevy/Winit first orders it front.
    // AppKit's default reveal animation visibly grows an otherwise correctly sized task.
    task.setAnimationBehavior(NSWindowAnimationBehavior::None);
    for which in [
        NSWindowButton::MiniaturizeButton,
        NSWindowButton::ZoomButton,
    ] {
        if let Some(button) = task.standardWindowButton(which) {
            button.setHidden(true);
        }
    }
    if !present {
        return;
    }
    let owner = parent.frame();
    let owner_size = (owner.size.width, owner.size.height);
    // AppKit follows owner movement. Recenter when the owner changes size,
    // and leave a resize of the task itself to AppKit.
    if *last_owner_size != Some(owner_size) {
        center_native_task(&parent, &task);
        *last_owner_size = Some(owner_size);
    }
    let newly_attached = task.parentWindow().is_none();
    if !attach_native_task(&parent, &task) {
        return;
    }
    // The native owner groups activation, hiding and window ordering. A separate
    // floating level or hide-on-deactivate flag would split that group again.
    task.setHidesOnDeactivate(false);
    if newly_attached {
        if parent.isMiniaturized() {
            parent.deminiaturize(None);
        }
        parent.orderFront(None);
    }
    let mut root = parent.clone();
    let mut owner_focused = parent.isKeyWindow();
    while let Some(ancestor) = root.parentWindow() {
        owner_focused |= ancestor.isKeyWindow();
        root = ancestor;
    }
    if parent.parentWindow().is_some()
        && let Some(close) = parent.standardWindowButton(NSWindowButton::CloseButton)
    {
        close.setEnabled(false);
    }
    if newly_attached || owner_focused {
        task.makeKeyAndOrderFront(None);
    }
    // Winit permits every titled window to become main. Keep the document main
    // while its child owns keyboard input, so Dock reopening restores the owner.
    if application.isActive() && task.isKeyWindow() && !root.isMainWindow() {
        root.makeMainWindow();
    }
    if newly_attached {
        task.orderWindow_relativeTo(NSWindowOrderingMode::Above, parent.windowNumber());
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn attach_native_task(parent: &objc2_app_kit::NSWindow, task: &objc2_app_kit::NSWindow) -> bool {
    // Refuse cycles and unexpected reparenting; explicit subtasks may have a task parent.
    if std::ptr::eq(parent, task) {
        return false;
    }
    let mut ancestor = parent.parentWindow();
    while let Some(window) = ancestor {
        if std::ptr::eq(&*window, task) {
            return false;
        }
        ancestor = window.parentWindow();
    }
    if let Some(owner) = task.parentWindow() {
        return std::ptr::eq(&*owner, parent);
    }
    resize::anchor(task);
    // SAFETY: Both NSWindows are retained by the caller and confined to the
    // AppKit main thread. They are distinct, the ancestor check is acyclic, and the
    // task has no existing parent, so this cannot create an ownership cycle.
    unsafe {
        parent.addChildWindow_ordered(task, objc2_app_kit::NSWindowOrderingMode::Above);
    }
    task.parentWindow()
        .is_some_and(|owner| std::ptr::eq(&*owner, parent))
}

#[cfg(target_os = "macos")]
fn retire_native(entity: Entity, restore_owner: bool) {
    if let Some(window) = native_window(entity) {
        if let Some(owner) = window.parentWindow() {
            // A hidden NSWindow can remain key. Transfer keyboard ownership
            // while the child still has a live Winit mapping, before detaching.
            if restore_owner {
                owner.makeKeyAndOrderFront(None);
            }
            owner.removeChildWindow(&window);
            if let Some(close) =
                owner.standardWindowButton(objc2_app_kit::NSWindowButton::CloseButton)
            {
                close.setEnabled(true);
            }
        }
        window.orderOut(None);
    }
}

/// Resolve the exact live Winit surface, never an AppKit window with a reused title.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub(crate) fn native_window(
    entity: Entity,
) -> Option<objc2::rc::Retained<objc2_app_kit::NSWindow>> {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    objc2::MainThreadMarker::new()?;
    bevy::winit::WINIT_WINDOWS.with_borrow(|windows| {
        let window = windows.get_window(entity)?;
        let handle = window.window_handle().ok()?;
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return None;
        };
        // SAFETY: Winit owns this NSView while its window is borrowed above. We
        // are on AppKit's main thread, and window() returns a retained owner.
        let view = unsafe { handle.ns_view.cast::<objc2_app_kit::NSView>().as_ref() };
        view.window()
    })
}

fn render(
    _main: bevy::ecs::system::NonSendMarker,
    mut context: Single<&mut EguiContext, (With<ActiveTaskCamera>, Without<PrimaryEguiContext>)>,
    host: Res<Host>,
    mut editor: ResMut<Editor>,
    mut clipboard: ResMut<bevy_egui::EguiClipboard>,
    primary: Query<&Window, With<PrimaryWindow>>,
    tasks: Query<&Window, Without<PrimaryWindow>>,
) {
    let Some((request, window, _)) = &host.current else {
        return;
    };
    let ctx = context.get_mut();
    super::install(ctx);
    theme::configure(ctx, editor.preferences.interface);
    super::measurements(ctx, &editor);
    task_context(
        ctx,
        &request.id,
        primary
            .single()
            .map(|w| w.resolution.height())
            .unwrap_or(816.),
        tasks.get(*window).is_ok_and(|w| !w.visible),
    );
    discard_owner_shortcuts(ctx);
    let popup_owned_escape = egui::Popup::is_any_open(ctx);
    crate::workbench::native_dialogs(ctx, &mut editor, &mut clipboard);
    if dismiss_on_escape(ctx, popup_owned_escape) {
        crate::workbench::cancel_native_dialog(&mut editor, &request.id);
    }
}

fn dismiss_on_escape(ctx: &egui::Context, popup_owned_escape: bool) -> bool {
    // egui can close a popup during the render pass without consuming Escape.
    ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        && !popup_owned_escape
}
fn discard_owner_shortcuts(ctx: &egui::Context) {
    ctx.input_mut(|input| {
        let blocked: Vec<_> = input
            .events
            .iter()
            .filter_map(|event| {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = event
                    && modifiers.command
                {
                    match key {
                        egui::Key::N => Some('n'),
                        egui::Key::O => Some('o'),
                        egui::Key::S => Some('s'),
                        egui::Key::Comma => Some(','),
                        _ => None,
                    }
                } else {
                    None
                }
            })
            .collect();
        // A disabled AppKit accelerator may also arrive as a text event.
        // Consume that paired event without blocking ordinary typing or Paste.
        input.events.retain(|event| match event {
            egui::Event::Text(text) => {
                !(text.chars().count() == 1
                    && text
                        .chars()
                        .any(|c| blocked.contains(&c.to_ascii_lowercase())))
            }
            egui::Event::Key { key, modifiers, .. } => {
                !(modifiers.command
                    && matches!(
                        key,
                        egui::Key::N | egui::Key::O | egui::Key::S | egui::Key::Comma
                    ))
            }
            _ => true,
        });
    });
}
fn task_context(ctx: &egui::Context, id: &str, owner_height: f32, measuring: bool) {
    // Context access inside data_mut would recursively acquire its write lock.
    let maximum = if measuring && !uses_viewport_height(id) {
        (owner_height - 96.).clamp(240., 900.) / ctx.zoom_factor()
    } else {
        ctx.viewport_rect().height()
    };
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new("native-tool-window"), true);
        d.insert_temp(egui::Id::new("native-modal-max-height"), maximum);
        d.insert_temp(egui::Id::new("native-modal-measuring"), measuring);
        d.insert_temp(egui::Id::new("native-modal-id"), id.to_string());
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parked_parent_is_not_processed_as_an_unprepared_egui_frame() {
        use tracing_subscriber::prelude::*;
        #[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
        struct ParentPass;
        #[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
        struct ChildPass;
        let log = crate::diagnostics::Log::default();
        let subscriber = tracing_subscriber::registry().with(log.layer());
        tracing::subscriber::with_default(subscriber, || {
            let mut app = App::new();
            app.init_resource::<bevy_egui::EguiGlobalSettings>()
                .init_resource::<bevy_egui::EguiClipboard>()
                .init_resource::<bevy_egui::input::WindowToEguiContextMap>()
                .add_message::<bevy::window::RequestRedraw>()
                .init_schedule(ParentPass)
                .init_schedule(ChildPass)
                .add_systems(
                    PostUpdate,
                    (
                        bevy_egui::run_egui_context_pass_loop_system,
                        bevy_egui::output::process_output_system,
                    )
                        .chain(),
                );
            app.edit_schedule(PostUpdate, |schedule| {
                schedule.set_executor(bevy::ecs::schedule::SingleThreadedExecutor::new());
            });
            let parent = app
                .world_mut()
                .spawn((
                    EguiContext::default(),
                    EguiSchedule::new(ParentPass),
                    ActiveTaskCamera,
                ))
                .id();
            app.world_mut()
                .spawn((EguiContext::default(), EguiSchedule::new(ChildPass)));
            {
                let mut commands = app.world_mut().commands();
                pause_surface(&mut commands, parent, true);
            }
            app.world_mut().flush();
            for _ in 0..5 {
                app.update();
                // The real output processor owns the deltas; this headless test
                // deliberately consumes them without claiming GPU qualification.
                for mut output in app
                    .world_mut()
                    .query::<&mut bevy_egui::EguiRenderOutput>()
                    .iter_mut(app.world_mut())
                {
                    output.textures_delta.clear();
                }
            }
            {
                let mut commands = app.world_mut().commands();
                pause_surface(&mut commands, parent, false);
            }
            app.world_mut().flush();
            app.update();
            for mut output in app
                .world_mut()
                .query::<&mut bevy_egui::EguiRenderOutput>()
                .iter_mut(app.world_mut())
            {
                output.textures_delta.clear();
            }
            assert!(!log.messages().iter().any(|message| {
                message
                    .message
                    .contains("pass output has not been prepared")
            }));
        });
    }
    #[test]
    fn quit_waits_for_window_retirement_before_publishing_app_exit() {
        let (_directory, mut editor) = Editor::testing_rover();
        editor.quit = true;
        let mut app = App::new();
        app.insert_resource(editor)
            .init_resource::<Host>()
            .add_message::<bevy::app::AppExit>()
            .add_systems(Update, shutdown);
        app.world_mut().spawn(Window::default());
        app.world_mut().spawn(EguiContext::default());
        app.update();
        assert!(app.world().resource::<Host>().exiting);
        assert!(
            app.world()
                .resource::<Messages<bevy::app::AppExit>>()
                .is_empty()
        );
        assert_eq!(
            app.world_mut().query::<&Window>().iter(app.world()).count(),
            0
        );
        app.update();
        assert!(
            !app.world()
                .resource::<Messages<bevy::app::AppExit>>()
                .is_empty()
        );
    }
    #[test]
    fn native_destroy_ack_releases_retired_window_even_when_bevy_focus_is_stale() {
        let mut app = App::new();
        app.add_message::<bevy::window::WindowClosing>()
            .add_message::<bevy::window::WindowDestroyed>()
            .add_systems(Update, finish_retiring);
        let window = app
            .world_mut()
            .spawn((
                Window {
                    focused: true,
                    ..default()
                },
                RetiringTask {
                    native_close_requested: true,
                },
            ))
            .id();
        app.world_mut()
            .write_message(bevy::window::WindowClosing { window });
        app.update();
        assert!(
            app.world().get_entity(window).is_ok(),
            "keep routing until native destruction is acknowledged"
        );
        app.world_mut()
            .write_message(bevy::window::WindowDestroyed { window });
        app.update();
        assert!(app.world().get_entity(window).is_err());
    }
    #[test]
    fn retiring_native_window_waits_for_focus_loss_before_removing_its_mapping_owner() {
        let mut app = App::new();
        app.add_message::<bevy::window::WindowClosing>()
            .add_message::<bevy::window::WindowDestroyed>()
            .add_systems(Update, finish_retiring);
        let window = app
            .world_mut()
            .spawn((
                Window {
                    focused: true,
                    ..default()
                },
                RetiringTask::default(),
            ))
            .id();
        app.world_mut()
            .write_message(bevy::window::WindowClosing { window });
        app.update();
        assert!(app.world().get_entity(window).is_ok());
        app.world_mut().get_mut::<Window>(window).unwrap().focused = false;
        app.world_mut()
            .write_message(bevy::window::WindowClosing { window });
        app.update();
        assert!(app.world().get_entity(window).is_err());
    }
    #[test]
    fn viewport_component_editor_keeps_recovered_drafts_and_cancel_preserves_source() {
        use crate::{
            documents::{DocumentSession, DraftKey},
            source::Definition,
        };
        use phoxal::model::identity::ObjectId;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        let source = r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Native part"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/></component>"#;
        std::fs::write(&path, source).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&path).unwrap());
        let path = editor.active.clone().unwrap();
        let before = editor.document().unwrap().digest();
        let body = ObjectId::new("body").unwrap();
        let key = DraftKey {
            object: Some(body.clone()),
            field: "construction.size0@m".into(),
        };
        editor
            .session
            .as_mut()
            .unwrap()
            .set_draft(&path, key.clone(), "pi /".into())
            .unwrap();
        let Definition::Assembly(component) = editor.document().unwrap().definition().clone()
        else {
            panic!()
        };
        crate::construction::open_solid(&mut editor, component.solids[0].clone());
        let owner = egui::Context::default();
        super::super::install(&owner);
        begin(&owner);
        owner
            .run_ui(egui::RawInput::default(), |_| {
                crate::construction::show(&owner, &mut editor)
            })
            .drop_without_applying_deltas();
        let requested = owner
            .data(|d| d.get_temp::<Vec<Request>>(requests()))
            .unwrap();
        assert!(
            requested.is_empty(),
            "spatial editing must stay in the document viewport"
        );
        for size in [egui::vec2(540., 640.), egui::vec2(440., 360.)] {
            owner
                .run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..default()
                    },
                    |_| crate::construction::show(&owner, &mut editor),
                )
                .drop_without_applying_deltas();
            assert_eq!(editor.document().unwrap().digest(), before);
            assert_eq!(
                editor.session.as_ref().unwrap().files()[&path].drafts[&key],
                "pi /"
            );
        }
        assert!(crate::construction::cancel(&mut editor));
        assert!(!crate::construction::has_draft(&editor));
        assert!(
            !editor.session.as_ref().unwrap().files()[&path]
                .drafts
                .contains_key(&key)
        );
        assert_eq!(editor.document().unwrap().digest(), before);
        assert_eq!(std::fs::read_to_string(path).unwrap(), source);
    }
    #[test]
    fn native_modal_fits_before_display_then_keeps_the_users_resize() {
        let min = minimum("work-task");
        let mut task = Window {
            visible: false,
            resolution: WindowResolution::new(580, 410),
            resize_constraints: bevy::window::WindowResizeConstraints {
                min_width: min.x,
                min_height: min.y,
                ..default()
            },
            ..default()
        };
        fit_initial(&mut task, 190., Vec2::new(580., 410.), 720.);
        assert_eq!(task.resolution.height(), 240.);
        assert!(!task.visible, "do not show a viewport at the old size");
        fit_initial(&mut task, 190., Vec2::new(1., 240.), 720.);
        assert!(
            !task.visible,
            "height alone cannot admit a one-pixel-wide viewport"
        );
        fit_initial(&mut task, 190., Vec2::new(580., 240.), 720.);
        assert!(task.visible);
        task.resolution.set(720., 480.);
        fit_initial(&mut task, 190., Vec2::new(720., 480.), 720.);
        assert_eq!(task.resolution.width(), 720.);
        assert_eq!(task.resolution.height(), 480.);
        for id in [
            "settings",
            "new-root",
            "work-discoveries",
            "work-task",
            "work-progress",
            "workbench-error",
        ] {
            let min = minimum(id);
            assert!(min.x >= 420. && min.y >= 150.);
            assert!(min.x <= size(id).0 as f32 && min.y <= size(id).1 as f32);
        }
    }
    #[test]
    fn workbench_error_close_fits_at_the_native_minimum() {
        let (_directory, mut editor) = Editor::testing_rover();
        let mut clipboard = bevy_egui::EguiClipboard::default();
        let minimum = minimum("workbench-error");
        for scale in [1., 1.5] {
            let ctx = egui::Context::default();
            super::super::install(&ctx);
            ctx.enable_accesskit();
            ctx.set_zoom_factor(scale);
            for error in [
                "Return to setup before opening another source".into(),
                "A longer diagnostic.\n".repeat(30),
            ] {
                editor.error = Some(error);
                let output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(minimum.x, minimum.y),
                        )),
                        ..Default::default()
                    },
                    |_| {
                        task_context(&ctx, "workbench-error", 680., false);
                        crate::workbench::native_dialogs(&ctx, &mut editor, &mut clipboard);
                    },
                );
                let close = output
                    .platform_output
                    .accesskit_update
                    .as_ref()
                    .unwrap()
                    .nodes
                    .iter()
                    .find(|(_, node)| node.label() == Some("Close"))
                    .and_then(|(_, node)| node.bounds())
                    .unwrap();
                let viewport = ctx.viewport_rect();
                assert!(
                    close.x1 < f64::from(viewport.right())
                        && close.y1 < f64::from(viewport.bottom() - theme::GAP),
                    "Close at {close:?} exceeds the error window at {scale} scale: {viewport:?}"
                );
                output.drop_without_applying_deltas();
            }
        }
    }

    #[test]
    fn discard_design_actions_have_clearance_at_the_native_minimum() {
        use crate::assembly_ui::design;

        let directory = tempfile::tempdir().unwrap();
        let uid = phoxal::model::identity::DefinitionUid::from_bytes([182; 16]).unwrap();
        let mut session = crate::documents::DocumentSession::create(
            directory.path(),
            crate::source::Kind::System,
            uid,
            "Robot",
        )
        .unwrap();
        session.save().unwrap();
        let mut editor = Editor::testing(session);
        design::begin(&mut editor, "Bracket").unwrap();
        editor
            .apply(&[crate::source::Edit::RenameRoot("Machined bracket".into())])
            .unwrap();
        design::request_cancel(&mut editor);

        let minimum = minimum(design::DISCARD_ROUTE);
        let mut clipboard = bevy_egui::EguiClipboard::default();
        for scale in [1., 1.5] {
            let ctx = egui::Context::default();
            super::super::install(&ctx);
            ctx.enable_accesskit();
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(minimum.x, minimum.y),
                )),
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(scale);
            let output = ctx.run_ui(input, |_| {
                task_context(&ctx, design::DISCARD_ROUTE, 680., false);
                crate::workbench::native_dialogs(&ctx, &mut editor, &mut clipboard);
            });
            assert_eq!(ctx.pixels_per_point(), scale);
            let nodes = &output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes;
            let viewport = ctx.viewport_rect().shrink(12.);
            for label in ["Keep editing", "Discard design"] {
                let action = nodes
                    .iter()
                    .find(|(_, node)| node.label() == Some(label))
                    .and_then(|(_, node)| node.bounds())
                    .unwrap();
                assert!(
                    action.x0 >= f64::from(viewport.left())
                        && action.y0 >= f64::from(viewport.top())
                        && action.x1 <= f64::from(viewport.right())
                        && action.y1 <= f64::from(viewport.bottom()),
                    "{label} at {action:?} loses 12-point clearance at {scale} scale: {viewport:?}"
                );
            }
            output.drop_without_applying_deltas();
        }
    }

    #[test]
    fn native_modal_manual_resize_preserves_text_scale_drafts_and_footer_access() {
        fn text_height(shape: &egui::Shape) -> Option<f32> {
            match shape {
                egui::Shape::Text(text) if text.galley.job.text == "Name" => {
                    Some(text.galley.rect.height())
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(text_height),
                _ => None,
            }
        }
        for zoom in [1., 1.25] {
            let ctx = egui::Context::default();
            super::super::install(&ctx);
            ctx.set_zoom_factor(zoom);
            ctx.enable_accesskit();
            let mut draft = "pi /".to_string();
            let mut heights = Vec::new();
            let mut origin = None;
            for size in [
                egui::vec2(900., 600.),
                egui::vec2(600., 360.),
                egui::vec2(600., 710.),
                egui::vec2(600., 240.),
                egui::vec2(760., 440.),
            ] {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..default()
                    },
                    |_| {
                        task_context(&ctx, "resize", 1000., false);
                        show(&ctx, "resize", "Edit", |ui| {
                            body(ui, "fields", |ui| {
                                let field = widgets::text_field::labeled(ui, "Name", &mut draft);
                                let first = *origin.get_or_insert(field.rect.min);
                                assert!(
                                    (first.y - field.rect.min.y).abs() <= 1.,
                                    "field moved from {first:?} to {:?} at {size:?}",
                                    field.rect
                                );
                                for i in 0..20 {
                                    ui.label(format!("Field {i}"));
                                }
                            });
                            actions(ui, "Apply", false);
                        });
                    },
                );
                output.textures_delta.clear();
                heights.push(
                    output
                        .shapes
                        .iter()
                        .find_map(|s| text_height(&s.shape))
                        .unwrap(),
                );
                let nodes = &output
                    .platform_output
                    .accesskit_update
                    .as_ref()
                    .unwrap()
                    .nodes;
                for label in ["Cancel", "Apply"] {
                    let rect = nodes
                        .iter()
                        .find(|(_, n)| n.label() == Some(label))
                        .unwrap()
                        .1
                        .bounds()
                        .unwrap();
                    let bounds = ctx.viewport_rect();
                    let inset = f64::from(bounds.bottom()) - rect.y1;
                    assert!(
                        (inset - f64::from(TASK_INSET)).abs() <= 1.,
                        "{label} bottom inset {inset} at {size:?}"
                    );
                    assert!(
                        rect.x0 >= 0.
                            && rect.y0 >= 0.
                            && rect.x1 <= bounds.right() as f64
                            && rect.y1 <= bounds.bottom() as f64,
                        "{label}: {rect:?} in {bounds:?}"
                    );
                }
                assert_eq!(draft, "pi /");
                assert_eq!(ctx.zoom_factor(), zoom);
                output.drop_without_applying_deltas();
            }
            assert!(
                heights.iter().all(|h| (h - heights[0]).abs() < 0.1),
                "text resized with the window: {heights:?}"
            );
        }
    }
    #[test]
    fn native_modal_disabled_owner_shortcuts_do_not_type_into_the_draft() {
        let ctx = egui::Context::default();
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        };
        let mut remaining = Vec::new();
        ctx.run_ui(
            egui::RawInput {
                events: vec![
                    key(egui::Key::N),
                    egui::Event::Text("n".into()),
                    key(egui::Key::Comma),
                    egui::Event::Text(",".into()),
                    egui::Event::Paste("Name, scene".into()),
                    egui::Event::Copy,
                ],
                ..default()
            },
            |_| {
                discard_owner_shortcuts(&ctx);
                remaining = ctx.input(|i| i.events.clone());
            },
        )
        .drop_without_applying_deltas();
        assert_eq!(
            remaining,
            vec![egui::Event::Paste("Name, scene".into()), egui::Event::Copy]
        );
        ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::Text("n".into()), egui::Event::Text(",".into())],
                ..default()
            },
            |_| {
                discard_owner_shortcuts(&ctx);
                assert_eq!(ctx.input(|i| i.events.len()), 2);
            },
        )
        .drop_without_applying_deltas();
    }
    #[test]
    fn escape_used_to_close_a_popup_does_not_dismiss_its_task() {
        let ctx = egui::Context::default();
        for popup_open in [true, false] {
            ctx.run_ui(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key: egui::Key::Escape,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    ..default()
                },
                |_| {
                    assert_eq!(dismiss_on_escape(&ctx, popup_open), !popup_open);
                    assert!(!ctx.input(|input| input.key_pressed(egui::Key::Escape)));
                },
            )
            .drop_without_applying_deltas();
        }
    }

    #[test]
    fn native_modal_pending_tasks_keep_one_live_surface_and_close_in_order_without_losing_drafts() {
        use crate::{documents::DocumentSession, source::Kind};
        use phoxal::model::identity::DefinitionUid;
        let dir = tempfile::tempdir().unwrap();
        let mut source = DocumentSession::create(
            dir.path(),
            Kind::System,
            DefinitionUid::from_bytes([11; 16]).unwrap(),
            "Original",
        )
        .unwrap();
        source.save().unwrap();
        let original = std::fs::read(dir.path().join("system.xml")).unwrap();
        let mut editor = Editor::testing(source);
        editor.begin_create(Kind::Scene);
        editor.new_root.as_mut().unwrap().name = "Retained draft".into();
        let mut app = App::new();
        app.insert_resource(editor)
            .init_resource::<Host>()
            .init_resource::<bevy_egui::EguiUserTextures>()
            .add_message::<WindowCloseRequested>()
            .add_systems(Update, sync);
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        let primary = app.world_mut().spawn(PrimaryEguiContext).id();
        let request = |id: &str| Request {
            id: id.into(),
            title: id.into(),
            parent: None,
        };
        let set_requests = |app: &mut App, ids: &[&str]| {
            let mut context = app.world_mut().get_mut::<EguiContext>(primary).unwrap();
            context.get_mut().data_mut(|d| {
                d.insert_temp(
                    requests(),
                    ids.iter().map(|id| request(id)).collect::<Vec<_>>(),
                )
            });
        };
        set_requests(&mut app, &["new-root"]);
        app.update();
        let (_, mut task, _) = app.world().resource::<Host>().current.clone().unwrap();
        {
            let mut primary = app.world_mut().get_mut::<EguiContext>(primary).unwrap();
            primary.get_mut().data_mut(|data| {
                data.insert_temp(
                    requests(),
                    vec![Request {
                        title: "Updated title".into(),
                        ..request("new-root")
                    }],
                );
            });
        }
        app.update();
        assert_eq!(
            app.world().resource::<Host>().current.as_ref().unwrap().1,
            task
        );
        assert_eq!(
            app.world().get::<Window>(task).unwrap().title,
            "Updated title"
        );
        assert_eq!(
            app.world().get::<Window>(task).unwrap().window_level,
            if cfg!(target_os = "macos") {
                bevy::window::WindowLevel::Normal
            } else {
                bevy::window::WindowLevel::AlwaysOnTop
            }
        );
        for _ in 0..5 {
            app.world_mut().resource_mut::<Editor>().settings = true;
            set_requests(&mut app, &["new-root", "settings"]);
            app.update();
            assert!(app.world().get_entity(task).is_err());
            task = app.world().resource::<Host>().current.as_ref().unwrap().1;
            assert_eq!(app.world().get::<Window>(task).unwrap().title, "settings");
            app.world_mut()
                .write_message(WindowCloseRequested { window: task });
            app.update();
            let host = app.world().resource::<Host>();
            assert_eq!(host.current.as_ref().unwrap().0.id, "new-root");
            assert_ne!(host.current.as_ref().unwrap().1, task);
            task = host.current.as_ref().unwrap().1;
            let editor = app.world().resource::<Editor>();
            assert!(!editor.settings);
            assert_eq!(editor.new_root.as_ref().unwrap().name, "Retained draft");
            assert!(!editor.quit);
            assert_eq!(
                app.world_mut().query::<&Window>().iter(app.world()).count(),
                2
            );
        }
        set_requests(&mut app, &["new-root"]);
        app.world_mut()
            .write_message(WindowCloseRequested { window: task });
        app.update();
        assert!(app.world().resource::<Host>().current.is_none());
        assert!(app.world().resource::<Editor>().new_root.is_none());
        assert!(!app.world().resource::<Editor>().quit);
        assert!(app.world().get_entity(task).is_err());
        assert_eq!(
            app.world_mut()
                .query::<&TaskCamera>()
                .iter(app.world())
                .count(),
            0
        );
        assert_eq!(
            std::fs::read(dir.path().join("system.xml")).unwrap(),
            original
        );
    }
    #[test]
    fn explicit_children_retain_invoking_task_context_size_and_draft_until_cancel() {
        for (parent, child) in [
            ("driver-editor", "driver-delete"),
            ("driver-editor", "code-editor"),
            ("settings", "code-editor"),
            ("scenario-session", "code-editor"),
            ("build-result", "code-editor"),
            ("solid-editor", "workbench-error"),
        ] {
            assert_child_retains_parent(parent, child);
        }
    }
    fn assert_child_retains_parent(parent_route: &str, child_route: &str) {
        use crate::{documents::DocumentSession, source::Kind};
        use phoxal::model::identity::DefinitionUid;
        let directory = tempfile::tempdir().unwrap();
        let mut session = DocumentSession::create(
            directory.path(),
            Kind::System,
            DefinitionUid::from_bytes([12; 16]).unwrap(),
            "Parent",
        )
        .unwrap();
        session.save().unwrap();
        let original = std::fs::read(directory.path().join("system.xml")).unwrap();
        let mut app = App::new();
        app.insert_resource(Editor::testing(session))
            .init_resource::<Host>()
            .init_resource::<bevy_egui::EguiUserTextures>()
            .add_message::<WindowCloseRequested>()
            .add_systems(Update, sync);
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        let primary = app.world_mut().spawn(PrimaryEguiContext).id();
        let requests_for = |child: bool| {
            let mut list = vec![Request {
                id: parent_route.into(),
                title: "Driver parent".into(),
                parent: None,
            }];
            if child {
                list.push(Request {
                    id: child_route.into(),
                    title: "Delete confirmation".into(),
                    parent: Some(parent_route.into()),
                });
            }
            list
        };
        let request = |app: &mut App, child| {
            app.world_mut()
                .get_mut::<EguiContext>(primary)
                .unwrap()
                .get_mut()
                .data_mut(|d| d.insert_temp(requests(), requests_for(child)))
        };
        request(&mut app, false);
        app.update();
        let (_, parent, camera) = app.world().resource::<Host>().current.clone().unwrap();
        app.world_mut()
            .get_mut::<Window>(parent)
            .unwrap()
            .resolution
            .set(700., 580.);
        app.world_mut()
            .get_mut::<EguiContext>(camera)
            .unwrap()
            .get_mut()
            .data_mut(|d| d.insert_temp(egui::Id::new("draft"), "pi /".to_owned()));
        app.world_mut()
            .get_mut::<Camera>(camera)
            .unwrap()
            .computed
            .target_info = Some(bevy::camera::RenderTargetInfo {
            physical_size: UVec2::new(1400, 1160),
            scale_factor: 2.,
        });
        request(&mut app, true);
        app.update();
        assert_eq!(
            app.world()
                .get::<Camera>(camera)
                .unwrap()
                .physical_target_size(),
            Some(UVec2::new(1400, 1160)),
            "Parking a parent must retain its computed render target"
        );
        let (_, child, child_camera) = app.world().resource::<Host>().current.clone().unwrap();
        assert_ne!(parent, child);
        // Reentrant registration with changed metadata must retain one child surface.
        let mut repeated = requests_for(true);
        repeated.last_mut().unwrap().parent = Some(child_route.into());
        repeated.last_mut().unwrap().title = "Changed label".into();
        app.world_mut()
            .get_mut::<EguiContext>(primary)
            .unwrap()
            .get_mut()
            .data_mut(|d| d.insert_temp(requests(), repeated));
        app.update();
        assert_eq!(
            app.world().resource::<Host>().current.as_ref().unwrap().1,
            child
        );
        assert_eq!(app.world().resource::<Host>().parents.len(), 1);
        request(&mut app, true);
        app.update();
        assert!(app.world().get_entity(parent).is_ok());
        assert!(
            app.world()
                .get::<bevy_egui::EguiContextSettings>(camera)
                .unwrap()
                .run_manually
        );
        assert!(!app.world().get::<Camera>(camera).unwrap().is_active);
        assert!(app.world().get::<ActiveTaskCamera>(child_camera).is_some());
        assert_eq!(
            app.world_mut().query::<&Window>().iter(app.world()).count(),
            3
        );
        app.world_mut()
            .write_message(WindowCloseRequested { window: child });
        app.update();
        assert_eq!(
            app.world().resource::<Host>().current.as_ref().unwrap().1,
            parent
        );
        assert!(app.world().get_entity(child).is_err());
        assert!(app.world().get::<Camera>(camera).unwrap().is_active);
        assert_eq!(
            app.world()
                .get::<Camera>(camera)
                .unwrap()
                .physical_target_size(),
            Some(UVec2::new(1400, 1160)),
            "Resuming a parent must keep drawing its current UI"
        );
        assert!(
            !app.world()
                .get::<bevy_egui::EguiContextSettings>(camera)
                .unwrap()
                .run_manually
        );
        assert_eq!(
            app.world()
                .get::<Window>(parent)
                .unwrap()
                .resolution
                .width(),
            700.
        );
        assert_eq!(
            app.world()
                .get::<Window>(parent)
                .unwrap()
                .resolution
                .height(),
            580.
        );
        assert_eq!(
            app.world_mut()
                .get_mut::<EguiContext>(camera)
                .unwrap()
                .get_mut()
                .data(|d| d.get_temp::<String>(egui::Id::new("draft")))
                .as_deref(),
            Some("pi /")
        );
        assert_eq!(
            std::fs::read(directory.path().join("system.xml")).unwrap(),
            original
        );
    }

    #[test]
    fn native_modal_scaled_context_prepares_before_render_without_recursive_locking() {
        let ctx = egui::Context::default();
        ctx.set_zoom_factor(1.25);
        let viewport = egui::vec2(1000., 650.);
        for route in ["new-root", "settings"] {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, viewport)),
                    ..Default::default()
                },
                |_| task_context(&ctx, route, 816., true),
            )
            .drop_without_applying_deltas();
            let expected = if route == "settings" {
                ctx.viewport_rect().height()
            } else {
                576.
            };
            assert_eq!(
                ctx.data(|d| d.get_temp::<f32>(egui::Id::new("native-modal-max-height"))),
                Some(expected)
            );
            assert_eq!(
                ctx.data(|d| d.get_temp::<String>(egui::Id::new("native-modal-id")))
                    .as_deref(),
                Some(route)
            );
        }
    }
    #[test]
    fn disclosure_fit_measures_natural_content_without_an_oversized_visible_viewport() {
        let ctx = egui::Context::default();
        super::super::install(&ctx);
        let mut measured = Vec::new();
        for (height, measuring) in [(360., true), (360., false), (720., false), (420., false)] {
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(620., height),
                    )),
                    ..default()
                },
                |_| {
                    task_context(&ctx, "fit-regression", 1000., measuring);
                    show(&ctx, "fit-regression", "Driver", |ui| {
                        if !measuring {
                            assert_eq!(ui.max_rect().height(), height - 2. * f32::from(TASK_INSET));
                        }
                        body(ui, "long-disclosure", |ui| {
                            for _ in 0..20 {
                                ui.allocate_exact_size(egui::vec2(100., 30.), egui::Sense::hover());
                            }
                        });
                        footer(ui, |ui| {
                            widgets::action(ui, "Save", widgets::Action::Primary, true);
                        });
                    });
                },
            );
            output.drop_without_applying_deltas();
            measured.push(
                ctx.data(|d| d.get_temp::<f32>(egui::Id::new("native-modal-content-height")))
                    .unwrap(),
            );
        }
        let rows = 20. * 30. + 19. * theme::GAP;
        let expected = rows + 2. * f32::from(TASK_INSET) + 2. * ACTION_GAP + theme::CONTROL_HEIGHT;
        assert!(
            (measured[0] - expected).abs() <= 1.,
            "expected {expected}, got {measured:?}"
        );
        assert!(
            measured
                .iter()
                .all(|height| (height - measured[0]).abs() < 2.),
            "natural height must not depend on the current window size: {measured:?}"
        );
    }

    #[test]
    fn content_fit_only_moves_windows_that_escape_the_visible_screen() {
        let screen = [-1800., 40., 1800., 960.];
        assert_eq!(
            constrained([-1500., 160.], [580., 720.], screen),
            [-1500., 160.]
        );
        assert_eq!(
            constrained([-100., -200.], [580., 820.], screen),
            [-580., 40.]
        );
        assert_eq!(
            constrained([-1700., 500.], [580., 820.], screen),
            [-1700., 180.]
        );
    }

    #[test]
    fn native_modal_placement_uses_the_owner_display_and_clamps_to_visible_bounds() {
        assert_eq!(
            task_origin(
                [2200., 100., 1200., 800.],
                [800., 400.],
                Some([1920., 0., 1920., 1080.]),
            ),
            [2400., 300.]
        );
        assert_eq!(
            task_origin(
                [-1600., -900., 1000., 700.],
                [600., 400.],
                Some([-1920., -1080., 1920., 1080.]),
            ),
            [-1400., -750.]
        );
        assert_eq!(
            task_origin(
                [-50., 20., 500., 400.],
                [800., 600.],
                Some([0., 0., 1440., 900.]),
            ),
            [0., 0.]
        );
        let parent = Window {
            position: bevy::window::WindowPosition::At(IVec2::new(2400, 100)),
            resolution: WindowResolution::new(2000, 1400).with_scale_factor_override(2.),
            ..default()
        };
        assert_eq!(
            parent_position(Some(&parent), 600, 400),
            bevy::window::WindowPosition::At(IVec2::new(2800, 400))
        );
    }
    #[test]
    fn native_modal_registration_leaves_form_drafts_to_the_task_context() {
        let ctx = egui::Context::default();
        begin(&ctx);
        let mut executed = false;
        show(&ctx, "rename", "Rename work", |_| executed = true);
        assert!(!executed);
        assert_eq!(
            ctx.data(|d| d.get_temp::<Vec<Request>>(requests()))
                .unwrap()[0]
                .id,
            "rename"
        );
    }
    #[test]
    fn native_modal_short_forms_measure_their_content_without_a_fixed_height() {
        let ctx = egui::Context::default();
        super::super::install(&ctx);
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("native-tool-window"), true);
            d.insert_temp(egui::Id::new("native-modal-id"), "short".to_string());
        });
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(560., 590.),
                )),
                ..default()
            },
            |_| {
                show(&ctx, "short", "Rename", |ui| {
                    let mut text = "Part".to_string();
                    body(ui, "fields", |ui| {
                        widgets::text_field::labeled(ui, "Name", &mut text);
                    });
                    actions(ui, "Rename", true);
                });
            },
        );
        output.drop_without_applying_deltas();
        let height = ctx
            .data(|d| d.get_temp::<f32>(egui::Id::new("native-modal-content-height")))
            .unwrap();
        assert!(
            (120. ..240.).contains(&height),
            "short task has content height {height}"
        );
    }
    #[test]
    fn short_native_confirmation_keeps_message_and_actions_visible() {
        let ctx = egui::Context::default();
        super::super::install(&ctx);
        ctx.enable_accesskit();
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("native-tool-window"), true);
            d.insert_temp(egui::Id::new("native-modal-id"), "unsaved-root".to_string());
            d.insert_temp(egui::Id::new("native-modal-measuring"), false);
        });
        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(560., 200.));
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(viewport),
                ..Default::default()
            },
            |_| {
                use widgets::dialog::{Footer, Secondary, header};
                show(&ctx, "unsaved-root", "Unsaved changes", |ui| {
                    header(ui, crate::ui::icons::Icon::Save, "Save changes?", "System");
                    body(ui, "source-confirmation-details", |ui| {
                        ui.label("Save changes before quitting Studio.");
                    });
                    Footer {
                        accept: "Save",
                        enabled: true,
                        dismiss: "Cancel",
                        remove: None,
                    }
                    .show_with_secondary(
                        ui,
                        Some(Secondary {
                            label: "Don't save",
                            enabled: true,
                        }),
                    );
                });
            },
        );
        let nodes = &output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes;
        for label in ["Cancel", "Don't save", "Save"] {
            let bounds = nodes
                .iter()
                .find(|(_, node)| node.label() == Some(label))
                .and_then(|(_, node)| node.bounds())
                .unwrap();
            assert!(
                bounds.y1 <= f64::from(viewport.bottom()),
                "{label}: {bounds:?}"
            );
        }
        assert!(output.shapes.iter().any(|entry| {
            let egui::Shape::Text(text) = &entry.shape else {
                return false;
            };
            text.galley.text() == "Save changes before quitting Studio."
                && entry.clip_rect.contains_rect(text.visual_bounding_rect())
        }));
        output.drop_without_applying_deltas();
    }

    #[test]
    fn native_modal_scrolling_keeps_form_and_actions_separate_after_resize() {
        for size in [egui::vec2(560., 590.), egui::vec2(420., 300.)] {
            let ctx = egui::Context::default();
            super::super::install(&ctx);
            ctx.enable_accesskit();
            ctx.data_mut(|d| {
                d.insert_temp(egui::Id::new("native-tool-window"), true);
                d.insert_temp(egui::Id::new("native-modal-id"), "test".to_string());
                d.insert_temp(egui::Id::new("native-modal-max-height"), size.y);
            });
            for _ in 0..3 {
                let output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..default()
                    },
                    |_| {
                        show(&ctx, "test", "Test", |ui| {
                            body(ui, "form", |ui| {
                                for index in 0..30 {
                                    ui.label(format!("Field {index}"));
                                }
                            });
                            actions(ui, "Apply", true);
                        });
                    },
                );
                for label in ["Apply", "Cancel"] {
                    let node = &output
                        .platform_output
                        .accesskit_update
                        .as_ref()
                        .unwrap()
                        .nodes
                        .iter()
                        .find(|(_, n)| n.label() == Some(label))
                        .unwrap()
                        .1;
                    let r = node.bounds().unwrap();
                    assert!(
                        r.x0 >= 0.
                            && r.x1 <= f64::from(size.x)
                            && r.y0 >= 0.
                            && r.y1 <= f64::from(size.y),
                        "{label} at {r:?} in {size:?}"
                    );
                }
                output.drop_without_applying_deltas();
            }
        }
    }
}
