//! Modeless native surfaces reuse the task host's window retirement and font setup.
use super::*;
use crate::ui::panels;
use std::collections::BTreeMap;

#[derive(Component)]
struct UtilityCamera {
    route: String,
}
#[derive(Resource, Default)]
pub(super) struct Utilities(BTreeMap<String, (Entity, Entity)>);
impl Utilities {
    pub(super) fn window(&self, route: &str) -> Option<Entity> {
        self.0.get(route).map(|surface| surface.0)
    }
}
#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
struct UtilityPass;
pub(super) struct Plugin;
impl bevy::prelude::Plugin for Plugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Utilities>()
            .add_systems(Update, sync)
            .add_systems(UtilityPass, render);
    }
}
fn sync(
    _main: bevy::ecs::system::NonSendMarker,
    mut commands: Commands,
    mut contexts: EguiContexts,
    mut utilities: ResMut<Utilities>,
    mut editor: ResMut<Editor>,
    mut closes: MessageReader<WindowCloseRequested>,
    mut windows: Query<(Entity, &mut Window, Option<&PrimaryWindow>)>,
) {
    if editor.quit {
        return;
    }
    editor.native_utility_focus = utilities
        .0
        .iter()
        .find(|(_, (entity, _))| {
            windows
                .get(*entity)
                .is_ok_and(|(_, window, _)| window.focused)
        })
        .map(|(route, _)| route.clone());
    let requested = contexts
        .ctx_mut()
        .ok()
        .map(|ctx| panels::requests(ctx))
        .unwrap_or_default();
    for event in closes.read() {
        if let Some((route, _)) = utilities
            .0
            .iter()
            .find(|(_, (window, _))| *window == event.window)
        {
            // Native X means return to the owning viewport, never discard a draft.
            editor
                .preferences
                .panel_layouts
                .update(route, |layout| layout.detached = false);
            if route == "console" && crate::workbench::activity::setup_active(&editor) {
                crate::workbench::open_console(&mut editor);
            }
        }
    }
    let retired: Vec<_> = utilities
        .0
        .keys()
        .filter(|route| {
            !editor.preferences.panel_layouts.get(route).detached
                || !requested.iter().any(|request| &request.route == *route)
        })
        .cloned()
        .collect();
    for route in retired {
        if let Some((window, camera)) = utilities.0.remove(&route) {
            commands.entity(camera).despawn();
            retire_window(&mut commands, window, true);
        }
    }
    for request in requested {
        if !editor
            .preferences
            .panel_layouts
            .get(&request.route)
            .detached
        {
            continue;
        }
        if let Some((entity, _)) = utilities.0.get(&request.route) {
            if let Ok((_, mut window, _)) = windows.get_mut(*entity) {
                window.title = request.title;
                editor
                    .preferences
                    .panel_layouts
                    .update(&request.route, |layout| {
                        layout.window_size =
                            Some([window.resolution.width(), window.resolution.height()]);
                    });
            }
            #[cfg(target_os = "macos")]
            if let Some((owner, _, _)) = windows.iter().find(|(_, _, primary)| primary.is_some()) {
                attach_modeless(
                    *entity,
                    owner,
                    request.route == crate::run_ui::camera_view::ROUTE,
                );
            }
            continue;
        }
        let desired = editor
            .preferences
            .panel_layouts
            .get(&request.route)
            .window_size
            .unwrap_or(match request.route.as_str() {
                route if route.starts_with("inspection/") => [720., 460.],
                "console" => [900., 360.],
                crate::analysis_ui::PANEL_ROUTE => [760., 680.],
                crate::run_ui::camera_view::ROUTE => [880., 604.],
                _ => [440., 620.],
            });
        let parent = windows
            .iter()
            .find(|(_, _, primary)| primary.is_some())
            .map(|(_, window, _)| window);
        let limits = parent
            .filter(|_| request.route == crate::run_ui::camera_view::ROUTE)
            .map_or([1800., 1200.], |parent| {
                [
                    (parent.resolution.width() - 48.).clamp(360., 1800.),
                    (parent.resolution.height() - 96.).clamp(240., 1200.),
                ]
            });
        let width = desired[0].clamp(360., limits[0]).ceil() as u32;
        let height = desired[1].clamp(240., limits[1]).ceil() as u32;
        let window = commands
            .spawn(Window {
                title: request.title,
                resolution: WindowResolution::new(width, height),
                position: parent_position(parent, width, height),
                resize_constraints: bevy::window::WindowResizeConstraints {
                    min_width: 360.,
                    min_height: 240.,
                    ..default()
                },
                enabled_buttons: EnabledButtons {
                    minimize: false,
                    maximize: true,
                    close: true,
                },
                ..default()
            })
            .id();
        let mut context = EguiContext::default();
        super::super::install(context.get_mut());
        panels::install(context.get_mut(), &editor.preferences.panel_layouts);
        let route = request.route.clone();
        context.get_mut().data_mut(|d| {
            d.insert_temp(egui::Id::new("native-tool-window"), true);
            d.insert_temp(egui::Id::new("native-utility-route"), route.clone());
            d.insert_temp(egui::Id::new("native-modal-id"), route);
            d.insert_temp(egui::Id::new("native-modal-measuring"), false);
        });
        let camera = commands
            .spawn((
                Camera2d,
                Camera::default(),
                RenderTarget::Window(WindowRef::Entity(window)),
                EguiSchedule::new(UtilityPass),
                UtilityCamera {
                    route: request.route.clone(),
                },
                context,
            ))
            .id();
        utilities.0.insert(request.route, (window, camera));
    }
}
fn render(
    _main: bevy::ecs::system::NonSendMarker,
    mut contexts: Query<(&UtilityCamera, &mut EguiContext)>,
    mut editor: ResMut<Editor>,
    mut clipboard: ResMut<bevy_egui::EguiClipboard>,
) {
    for (surface, mut context) in &mut contexts {
        let ctx = context.get_mut();
        super::super::measurements(ctx, &editor);
        crate::ui::theme::configure(ctx, editor.preferences.interface);
        panels::install(ctx, &editor.preferences.panel_layouts);
        if editor.native_utility_focus.as_deref() == Some(&surface.route) {
            crate::workbench::native_actions(ctx, &mut editor, &mut clipboard);
        }
        crate::workbench::object_editor::decorate_panel(ctx, &editor);
        let blocked = blocks_owner(&editor);
        let pending = crate::workbench::object_editor::pending_message(&editor);
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("object-editor-blocked"), blocked);
            if let Some(message) = pending {
                d.insert_temp(egui::Id::new("object-editor-pending"), message);
            } else {
                d.remove::<String>(egui::Id::new("object-editor-pending"));
            }
        });
        match surface.route.as_str() {
            route if route.starts_with("inspection/") => {
                crate::workbench::dashboard::detached(ctx, &mut editor, route)
            }
            "console" => crate::workbench::console::detached(ctx, &mut editor),
            crate::analysis_ui::PANEL_ROUTE => crate::analysis_ui::detached(ctx, &mut editor),
            crate::run_ui::camera_view::ROUTE => crate::run_ui::camera_view::detached(ctx, &editor),
            "solid-editor" => crate::construction::show(ctx, &mut editor),
            "mechanism-editor" => crate::mechanism_edit::show(ctx, &mut editor),
            "integration-editor" => crate::integration_ui::show(ctx, &mut editor),
            "assembly-editor" => {
                crate::assembly_ui::show(ctx, &mut editor);
                crate::workbench::object_editor::removal(ctx, &mut editor);
            }
            "scene-editor" => crate::scene_ui::show(ctx, &mut editor),
            "material-editor" => crate::ui::material::show(ctx, &mut editor),
            "transform-editor" => crate::workbench::spatial::exact_window(ctx, &mut editor),
            _ => {}
        }
        crate::workbench::object_editor::continue_removal(ctx, &mut editor);
        // A blurred modeless window cannot invoke the main viewport's shortcuts.
        if !ctx.egui_wants_keyboard_input()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            editor
                .preferences
                .panel_layouts
                .update(&surface.route, |layout| layout.detached = false);
        }
    }
}

#[cfg(target_os = "macos")]
fn attach_modeless(entity: Entity, owner: Entity, center: bool) {
    let (Some(window), Some(parent)) = (native_window(entity), native_window(owner)) else {
        return;
    };
    if window.parentWindow().is_none() && attach_native_task(&parent, &window) {
        if center {
            center_native_task(&parent, &window);
        }
        window.setHidesOnDeactivate(false);
        window.makeKeyAndOrderFront(None);
        parent.makeMainWindow();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn console_and_properties_are_modeless_and_native_close_docks_without_losing_state() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = crate::documents::DocumentSession::create(
            dir.path(),
            crate::source::Kind::System,
            phoxal::model::identity::DefinitionUid::from_bytes([37; 16]).unwrap(),
            "Utility review",
        )
        .unwrap();
        session.save().unwrap();
        let editor = Editor::testing(session);
        let original = editor.document().unwrap().digest();
        let mut app = App::new();
        app.insert_resource(editor)
            .init_resource::<Utilities>()
            .init_resource::<bevy_egui::EguiUserTextures>()
            .add_message::<WindowCloseRequested>()
            .add_systems(Update, sync);
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        let primary = app.world_mut().spawn(PrimaryEguiContext).id();
        let layouts = app
            .world()
            .resource::<Editor>()
            .preferences
            .panel_layouts
            .clone();
        {
            let mut context = app.world_mut().get_mut::<EguiContext>(primary).unwrap();
            panels::install(context.get_mut(), &layouts);
            for route in ["console", "solid-editor"] {
                layouts.update(route, |layout| layout.detached = true);
                panels::request(context.get_mut(), route, route);
            }
        }
        app.update();
        assert_eq!(app.world().resource::<Utilities>().0.len(), 2);
        let console = app
            .world()
            .resource::<Utilities>()
            .window("console")
            .unwrap();
        app.world_mut()
            .get_mut::<Window>(console)
            .unwrap()
            .resolution
            .set(1000., 500.);
        app.update();
        assert_eq!(layouts.get("console").window_size, Some([1000., 500.]));
        assert_eq!(
            app.world().resource::<Utilities>().window("console"),
            Some(console)
        );
        assert!(app.world().resource::<Editor>().native_modal.is_none());
        app.world_mut()
            .write_message(WindowCloseRequested { window: console });
        app.update();
        assert!(!layouts.get("console").detached);
        assert!(
            app.world()
                .resource::<Utilities>()
                .window("console")
                .is_none()
        );
        assert!(
            app.world()
                .resource::<Utilities>()
                .window("solid-editor")
                .is_some()
        );
        assert!(!app.world().resource::<Editor>().quit);
        assert_eq!(
            app.world()
                .resource::<Editor>()
                .document()
                .unwrap()
                .digest(),
            original
        );
    }
}
