//! Keep window geometry and ordered pointer input in sync for each egui pass.
use bevy::{
    camera::RenderTarget,
    prelude::*,
    window::{PrimaryWindow, WindowRef},
    winit::{RawWinitWindowEvent, WINIT_WINDOWS},
};
use bevy_egui::{EguiContext, EguiInput, EguiZoomFactor, PrimaryEguiContext, egui};
use std::collections::{HashMap, VecDeque};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent};

pub(crate) const WHEEL_SOURCES: &str = "native-wheel-is-trackpad";
#[derive(Default)]
pub struct OrderedPointer {
    modifiers: egui::Modifiers,
    position: egui::Pos2,
    scrolling_gesture: bool,
    lost_focus: bool,
    pending: Vec<egui::Event>,
    pending_wheels: Vec<Option<bool>>,
    held: [bool; egui::NUM_POINTER_BUTTONS],
}
impl OrderedPointer {
    fn correct<'a>(
        &mut self,
        scale_zoom: f32,
        events: impl Iterator<Item = &'a WindowEvent>,
        input: &mut egui::RawInput,
    ) -> Vec<Option<bool>> {
        self.lost_focus = !input.focused;
        let mut clicks = VecDeque::new();
        let mut keys = VecDeque::new();
        let mut wheels = VecDeque::new();
        for event in events {
            match event {
                WindowEvent::ModifiersChanged(m) => {
                    let m = m.state();
                    self.modifiers = egui::Modifiers {
                        alt: m.alt_key(),
                        ctrl: m.control_key(),
                        shift: m.shift_key(),
                        mac_cmd: cfg!(target_os = "macos") && m.super_key(),
                        command: if cfg!(target_os = "macos") {
                            m.super_key()
                        } else {
                            m.control_key()
                        },
                    };
                }
                WindowEvent::CursorMoved { position, .. } => {
                    self.position = egui::pos2(
                        position.x as f32 / scale_zoom,
                        position.y as f32 / scale_zoom,
                    )
                }
                WindowEvent::MouseInput { state, button, .. } => {
                    let button = match button {
                        MouseButton::Left => Some(egui::PointerButton::Primary),
                        MouseButton::Right => Some(egui::PointerButton::Secondary),
                        MouseButton::Middle => Some(egui::PointerButton::Middle),
                        MouseButton::Back => Some(egui::PointerButton::Extra1),
                        MouseButton::Forward => Some(egui::PointerButton::Extra2),
                        _ => None,
                    };
                    if let Some(button) = button {
                        clicks.push_back((
                            button,
                            *state == ElementState::Pressed,
                            self.position,
                            self.modifiers,
                        ));
                    }
                }
                WindowEvent::KeyboardInput { event, .. } => {
                    use winit::keyboard::{KeyCode, PhysicalKey};
                    let key = match event.physical_key {
                        PhysicalKey::Code(KeyCode::KeyF) => Some(egui::Key::F),
                        PhysicalKey::Code(KeyCode::F12) => Some(egui::Key::F12),
                        PhysicalKey::Code(KeyCode::Space) => Some(egui::Key::Space),
                        PhysicalKey::Code(KeyCode::KeyL) => Some(egui::Key::L),
                        PhysicalKey::Code(KeyCode::KeyZ) => Some(egui::Key::Z),
                        PhysicalKey::Code(KeyCode::KeyN) => Some(egui::Key::N),
                        PhysicalKey::Code(KeyCode::KeyO) => Some(egui::Key::O),
                        PhysicalKey::Code(KeyCode::KeyP) => Some(egui::Key::P),
                        PhysicalKey::Code(KeyCode::KeyS) => Some(egui::Key::S),
                        PhysicalKey::Code(KeyCode::Comma) => Some(egui::Key::Comma),
                        PhysicalKey::Code(KeyCode::Tab) => Some(egui::Key::Tab),
                        PhysicalKey::Code(KeyCode::Digit1) => Some(egui::Key::Num1),
                        PhysicalKey::Code(KeyCode::Digit2) => Some(egui::Key::Num2),
                        PhysicalKey::Code(KeyCode::Digit3) => Some(egui::Key::Num3),
                        _ => None,
                    };
                    if let Some(key) = key {
                        keys.push_back((key, event.state.is_pressed(), self.modifiers));
                    }
                }
                WindowEvent::MouseWheel { delta, phase, .. } => {
                    let trackpad = self.wheel_is_trackpad(delta, *phase);
                    wheels.push_back((self.modifiers, trackpad));
                }
                WindowEvent::Focused(false) => {
                    self.lost_focus = true;
                    self.modifiers = egui::Modifiers::NONE;
                    self.scrolling_gesture = false;
                }
                _ => {}
            }
        }
        correct_keys(input, &mut keys);
        let mut sources = Vec::new();
        for event in &mut input.events {
            if let egui::Event::MouseWheel { modifiers, .. } = event {
                let source = wheels.pop_front().map(|(ordered, trackpad)| {
                    *modifiers = ordered;
                    trackpad
                });
                sources.push(source);
            }
            if let egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            } = event
                && let Some((b, p, at, m)) = clicks.front()
                && button == b
                && pressed == p
                && pos.distance(*at) < 0.01
            {
                *modifiers = *m;
                clicks.pop_front();
            }
        }
        self.sequence(input, &mut sources);
        sources
    }

    // egui resolves one hit position per pass and cannot start and end a drag
    // in the same pass. Keep stationary clicks together, but give a press,
    // its drag motion and the release separate passes when needed.
    fn sequence(&mut self, input: &mut egui::RawInput, sources: &mut Vec<Option<bool>>) {
        use egui::Event::{MouseWheel, PointerButton, PointerMoved, WindowFocused};
        if self.lost_focus
            || input
                .events
                .iter()
                .any(|e| matches!(e, WindowFocused(false)))
        {
            self.pending.clear();
            self.pending_wheels.clear();
            self.held.fill(false);
            return;
        }
        if !self.pending.is_empty() {
            self.pending.append(&mut input.events);
            std::mem::swap(&mut self.pending, &mut input.events);
            self.pending_wheels.append(sources);
            std::mem::swap(&mut self.pending_wheels, sources);
        }
        let mut hit = None;
        let mut released = false;
        let mut moved_held = false;
        let mut wheels = 0;
        for (index, event) in input.events.iter().enumerate() {
            match event {
                PointerMoved(pos) if hit.is_some_and(|p| p != *pos) => {}
                PointerButton { pressed: true, .. } if released => {}
                PointerButton { pressed: false, .. } if moved_held => {}
                PointerButton {
                    pressed,
                    button,
                    pos,
                    ..
                } => {
                    self.held[*button as usize] = *pressed;
                    released = !*pressed;
                    hit = Some(*pos);
                    continue;
                }
                _ => {
                    if matches!(event, PointerMoved(_))
                        && hit.is_none()
                        && self.held.contains(&true)
                    {
                        moved_held = true;
                    }
                    wheels += usize::from(matches!(event, MouseWheel { .. }));
                    continue;
                }
            }
            self.pending = input.events.split_off(index);
            self.pending_wheels = sources.split_off(wheels);
            break;
        }
    }

    fn wheel_is_trackpad(&mut self, delta: &MouseScrollDelta, phase: TouchPhase) -> bool {
        if matches!(delta, MouseScrollDelta::LineDelta(..)) {
            self.scrolling_gesture = false;
            return false;
        }
        if !cfg!(target_os = "macos") {
            return true;
        }
        // AppKit sends phases for finger scrolling, including momentum. Smooth
        // mouse wheels may also provide pixel deltas but have no gesture start.
        if phase == TouchPhase::Started {
            self.scrolling_gesture = true;
        }
        let trackpad = self.scrolling_gesture;
        if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            self.scrolling_gesture = false;
        }
        trackpad
    }
}
fn correct_keys(
    input: &mut egui::RawInput,
    keys: &mut VecDeque<(egui::Key, bool, egui::Modifiers)>,
) {
    let mut shortcut_text = Vec::new();
    for (event_index, event) in input.events.iter_mut().enumerate() {
        if let egui::Event::Key {
            key,
            pressed,
            modifiers,
            ..
        } = event
            && let Some(index) = keys.iter().position(|(k, p, _)| key == k && pressed == p)
        {
            *modifiers = keys.remove(index).unwrap().2;
            let typed = match *key {
                egui::Key::P | egui::Key::Z if modifiers.command => Some(key.name()),
                egui::Key::L if modifiers.command && modifiers.alt => Some("l"),
                egui::Key::Space if modifiers.ctrl => Some(" "),
                _ => None,
            };
            if *pressed
                && let Some(text) = typed
                && let Some(previous) = event_index.checked_sub(1)
            {
                shortcut_text.push((previous, text));
            }
        }
    }
    // Bevy can emit the character just before the key when Command is released
    // in the same batch. Leave independent typing and paste events intact.
    for (index, expected) in shortcut_text.into_iter().rev() {
        if matches!(&input.events[index], egui::Event::Text(text) if text.eq_ignore_ascii_case(expected))
        {
            input.events.remove(index);
        }
    }
}
type NativeContextInput = (
    Entity,
    &'static mut EguiInput,
    &'static EguiZoomFactor,
    Option<&'static RenderTarget>,
    Option<&'static Camera>,
    Option<&'static PrimaryEguiContext>,
    &'static mut EguiContext,
);
// bevy_egui reads the camera in PreUpdate, but Bevy updates the camera in
// PostUpdate. A reactive window can keep that stale layout until its next wake.
// Full-window UI can use the current logical window size directly, in the same
// coordinate system as pointer events. Leave custom camera viewports alone.
fn sync_window_geometry(input: &mut egui::RawInput, window: &Window, zoom: f32) {
    let size = window.resolution.size() / zoom;
    if size.is_finite() && size.min_element() >= 1. {
        input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(size.x, size.y),
        ));
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(window.scale_factor());
    }
}

pub fn prepare_window_input(
    mut events: MessageReader<RawWinitWindowEvent>,
    windows: Query<(Entity, &Window, Option<&PrimaryWindow>)>,
    _main_thread: bevy::ecs::system::NonSendMarker,
    mut contexts: Query<NativeContextInput>,
    mut states: Local<HashMap<Entity, OrderedPointer>>,
) {
    let events: Vec<_> = events.read().collect();
    let primary = windows
        .iter()
        .find(|(_, _, p)| p.is_some())
        .map(|(e, _, _)| e);
    states.retain(|entity, _| contexts.contains(*entity));
    for (entity, mut input, zoom, target, camera, is_primary, mut context) in &mut contexts {
        let target = match target {
            Some(RenderTarget::Window(WindowRef::Entity(window))) => Some(*window),
            Some(RenderTarget::Window(WindowRef::Primary)) => primary,
            None if is_primary.is_some() => primary,
            _ => None,
        };
        let Some(window_entity) = target else {
            continue;
        };
        let Ok((_, window, _)) = windows.get(window_entity) else {
            continue;
        };
        if camera.is_some_and(|camera| camera.viewport.is_none()) {
            sync_window_geometry(&mut input.0, window, zoom.zoom_factor);
        }
        let Some(native_id) =
            WINIT_WINDOWS.with_borrow(|w| w.get_window(window_entity).map(|w| w.id()))
        else {
            continue;
        };
        let state = states.entry(entity).or_default();
        let sources = state.correct(
            window.scale_factor() * zoom.zoom_factor,
            events
                .iter()
                .filter(|e| e.window_id == native_id)
                .map(|e| &e.event),
            &mut input.0,
        );
        if state.lost_focus {
            // A release can be delivered to another window. Cancel capture
            // without synthesizing a click on the last hovered control.
            context
                .get_mut()
                .input_mut(|i| i.pointer = Default::default());
        }
        if !state.pending.is_empty() {
            context.get_mut().request_repaint();
        }
        context
            .get_mut()
            .data_mut(|data| data.insert_temp(egui::Id::new(WHEEL_SOURCES), sources));
    }
}
/// Preserve the native window on accessibility input. The upstream integration publishes
/// Egui trees but does not feed the window's AccessKit actions back into its Egui context.
pub fn accessibility_actions(
    handlers: Res<bevy::winit::accessibility::WinitActionRequestHandlers>,
    map: Res<bevy_egui::input::WindowToEguiContextMap>,
    editor: Res<crate::app::Editor>,
    mut contexts: Query<(
        &mut EguiInput,
        &mut bevy_egui::EguiContext,
        &bevy_egui::EguiContextSettings,
        Option<&PrimaryEguiContext>,
    )>,
) {
    for (window, handler) in handlers.iter() {
        let Some(owners) = map.window_to_contexts.get(window) else {
            continue;
        };
        let mut handler = handler.lock().unwrap_or_else(|error| error.into_inner());
        if handler.is_empty() {
            continue;
        }
        // Studio has one context per window. Ambiguous routing must never activate two controls.
        if owners.len() != 1 {
            handler.clear();
            continue;
        }
        let Some(owner) = owners.iter().next() else {
            continue;
        };
        let Ok((mut input, mut context, settings, primary)) = contexts.get_mut(*owner) else {
            continue;
        };
        let allowed = !settings.run_manually
            && if let Some(active) = &editor.native_modal {
                context
                    .get_mut()
                    .data(|d| d.get_temp::<String>(egui::Id::new("native-modal-id")))
                    .as_ref()
                    == Some(active)
            } else {
                primary.is_some()
            };
        for request in handler.drain(..) {
            if allowed {
                input
                    .0
                    .events
                    .push(egui::Event::AccessKitActionRequest(request));
            }
        }
    }
}
#[cfg(test)]
mod qualification {
    use super::*;
    #[test]
    fn fast_native_input_hits_the_pressed_widget_and_preserves_a_complete_orbit() {
        use egui::{Event::*, PointerButton as Button, pos2};
        let ctx = egui::Context::default();
        let mut state = OrderedPointer::default();
        let start = pos2(45., 45.);
        let end = pos2(165., 45.);
        let button = |pos, button, pressed| PointerButton {
            pos,
            button,
            pressed,
            modifiers: Default::default(),
        };
        let mut clicks = [0; 2];
        let mut orbit = 0.;
        let mut frame = |events| {
            let mut input = egui::RawInput {
                events,
                focused: true,
                ..Default::default()
            };
            state.correct(1., std::iter::empty(), &mut input);
            ctx.run_ui(input, |ui| {
                for (i, pos) in [start, end].into_iter().enumerate() {
                    let response = ui.allocate_rect(
                        egui::Rect::from_center_size(pos, egui::vec2(60., 40.)),
                        egui::Sense::click_and_drag(),
                    );
                    if response.clicked() {
                        clicks[i] += 1;
                    }
                    if i == 0 && response.dragged_by(Button::Secondary) {
                        orbit += response.drag_delta().x;
                    }
                }
            })
            .drop_without_applying_deltas();
        };
        frame(vec![]);
        frame(vec![
            PointerMoved(start),
            button(start, Button::Primary, true),
            button(start, Button::Primary, false),
            PointerMoved(end),
        ]);
        frame(vec![]);
        frame(vec![
            PointerMoved(start),
            button(start, Button::Secondary, true),
            PointerMoved(end),
            button(end, Button::Secondary, false),
        ]);
        frame(vec![]);
        frame(vec![]);
        assert_eq!(clicks, [1, 0]);
        assert_eq!(orbit, end.x - start.x);
    }

    #[test]
    fn native_accessibility_clicks_reach_only_the_active_window_and_blocked_parents_are_drained() {
        use bevy::winit::accessibility::{WinitActionRequestHandler, WinitActionRequestHandlers};
        use bevy_egui::{EguiContext, EguiContextSettings, input::WindowToEguiContextMap};
        use std::sync::{Arc, Mutex};
        let (_directory, mut editor) = crate::app::Editor::testing_rover();
        editor.native_modal = Some("driver-delete".into());
        let mut app = App::new();
        app.insert_resource(editor)
            .init_resource::<WinitActionRequestHandlers>()
            .init_resource::<WindowToEguiContextMap>()
            .add_systems(Update, accessibility_actions);
        let main = app.world_mut().spawn_empty().id();
        let child = app.world_mut().spawn_empty().id();
        let mut main_context = EguiContext::default();
        let mut child_context = EguiContext::default();
        let mut button = egui::Id::NULL;
        for context in [&mut main_context, &mut child_context] {
            context
                .get_mut()
                .run_ui(egui::RawInput::default(), |ui| {
                    button = ui.button("Check now").id
                })
                .drop_without_applying_deltas();
        }
        child_context.get_mut().data_mut(|d| {
            d.insert_temp(egui::Id::new("native-modal-id"), "driver-delete".to_owned())
        });
        let main_context = app
            .world_mut()
            .spawn((main_context, PrimaryEguiContext))
            .id();
        let child_context = app.world_mut().spawn(child_context).id();
        for (window, context) in [(main, main_context), (child, child_context)] {
            app.world_mut()
                .resource_mut::<WindowToEguiContextMap>()
                .window_to_contexts
                .entry(window)
                .or_default()
                .insert(context);
            app.world_mut()
                .resource_mut::<WinitActionRequestHandlers>()
                .insert(
                    window,
                    Arc::new(Mutex::new(WinitActionRequestHandler::default())),
                );
        }
        let click = egui::accesskit::ActionRequest {
            action: egui::accesskit::Action::Click,
            target_tree: egui::accesskit::TreeId::ROOT,
            target_node: button.accesskit_id(),
            data: None,
        };
        let send = |app: &mut App, window| {
            app.world().resource::<WinitActionRequestHandlers>()[&window]
                .lock()
                .unwrap()
                .push_back(click.clone())
        };
        send(&mut app, main);
        send(&mut app, child);
        app.update();
        assert!(
            app.world()
                .get::<EguiInput>(main_context)
                .unwrap()
                .0
                .events
                .is_empty()
        );
        let events = app
            .world()
            .get::<EguiInput>(child_context)
            .unwrap()
            .0
            .events
            .clone();
        assert_eq!(events.len(), 1);
        let mut clicked = false;
        app.world_mut()
            .get_mut::<EguiContext>(child_context)
            .unwrap()
            .get_mut()
            .run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| clicked = ui.button("Check now").clicked(),
            )
            .drop_without_applying_deltas();
        assert!(
            clicked,
            "a native accessibility click must activate the actual Egui button"
        );
        app.world_mut()
            .get_mut::<EguiInput>(child_context)
            .unwrap()
            .0
            .events
            .clear();
        app.world_mut()
            .get_mut::<EguiContextSettings>(child_context)
            .unwrap()
            .run_manually = true;
        send(&mut app, child);
        app.update();
        assert!(
            app.world()
                .get::<EguiInput>(child_context)
                .unwrap()
                .0
                .events
                .is_empty()
        );
        assert!(
            app.world().resource::<WinitActionRequestHandlers>()[&child]
                .lock()
                .unwrap()
                .is_empty()
        );
        app.world_mut()
            .resource_mut::<crate::app::Editor>()
            .native_modal = None;
        send(&mut app, main);
        app.update();
        assert_eq!(
            app.world()
                .get::<EguiInput>(main_context)
                .unwrap()
                .0
                .events
                .len(),
            1
        );
    }

    #[test]
    fn native_shortcut_modifiers_survive_release_in_the_same_batch() {
        let mut input = egui::RawInput {
            events: vec![
                egui::Event::Text("n".into()),
                egui::Event::Key {
                    key: egui::Key::N,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Paste("Name".into()),
                egui::Event::Key {
                    key: egui::Key::Tab,
                    physical_key: Some(egui::Key::Tab),
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::ModifiersChanged(egui::Modifiers::NONE),
            ],
            ..Default::default()
        };
        correct_keys(
            &mut input,
            &mut VecDeque::from([
                (egui::Key::N, true, egui::Modifiers::COMMAND),
                (egui::Key::Tab, true, egui::Modifiers::SHIFT),
            ]),
        );
        assert!(matches!(input.events[1],egui::Event::Key {modifiers,..} if modifiers.command));
        assert_eq!(input.events[2], egui::Event::Paste("Name".into()));
        assert!(
            matches!(input.events[3],egui::Event::Key {modifiers,..} if modifiers.shift_only())
        );
        assert_eq!(
            input.events.last(),
            Some(&egui::Event::ModifiersChanged(egui::Modifiers::NONE))
        );
    }

    #[test]
    fn native_search_shortcuts_keep_their_distinct_modifier_chords() {
        let event = || egui::Event::Key {
            key: egui::Key::P,
            physical_key: Some(egui::Key::P),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let mut input = egui::RawInput {
            events: vec![
                egui::Event::Text("p".into()),
                event(),
                egui::Event::Text("P".into()),
                event(),
                egui::Event::Text("p".into()),
                egui::Event::Paste("P".into()),
            ],
            ..Default::default()
        };
        let project = egui::Modifiers::COMMAND;
        let action = project | egui::Modifiers::SHIFT;
        correct_keys(
            &mut input,
            &mut VecDeque::from([(egui::Key::P, true, project), (egui::Key::P, true, action)]),
        );
        assert!(
            matches!(input.events[0], egui::Event::Key {modifiers, ..} if modifiers == project)
        );
        assert!(matches!(input.events[1], egui::Event::Key {modifiers, ..} if modifiers == action));
        assert_eq!(input.events[2], egui::Event::Text("p".into()));
        assert_eq!(input.events[3], egui::Event::Paste("P".into()));
    }
    use winit::{
        dpi::PhysicalPosition,
        event::{DeviceId, Modifiers},
        keyboard::ModifiersState,
    };
    #[test]
    fn first_resize_pass_uses_the_target_window_before_camera_refresh() {
        use bevy::window::WindowResolution;
        let mut app = App::new();
        app.add_message::<RawWinitWindowEvent>()
            .add_systems(Update, prepare_window_input);
        let owner = app
            .world_mut()
            .spawn((Window::default(), PrimaryWindow))
            .id();
        let task = app
            .world_mut()
            .spawn(Window {
                resolution: WindowResolution::new(1200, 1200).with_scale_factor_override(2.),
                ..default()
            })
            .id();
        let camera = app
            .world_mut()
            .spawn((
                Camera::default(),
                RenderTarget::Window(WindowRef::Entity(task)),
                EguiContext::default(),
                EguiZoomFactor { zoom_factor: 1.25 },
            ))
            .id();
        let fixed = app
            .world_mut()
            .spawn((
                Camera {
                    viewport: Some(default()),
                    ..default()
                },
                RenderTarget::Window(WindowRef::Entity(owner)),
                EguiContext::default(),
            ))
            .id();
        for height in [1200, 600, 1500, 800] {
            app.world_mut()
                .get_mut::<Window>(task)
                .unwrap()
                .resolution
                .set_physical_resolution(1200, height);
            app.update();
            let input = &app.world().get::<EguiInput>(camera).unwrap().0;
            assert_eq!(
                input.screen_rect.unwrap().size(),
                egui::vec2(480., height as f32 / 2.5)
            );
            assert_eq!(
                input.viewports[&egui::ViewportId::ROOT].native_pixels_per_point,
                Some(2.)
            );
            assert!(
                app.world()
                    .get::<EguiInput>(fixed)
                    .unwrap()
                    .0
                    .screen_rect
                    .is_none()
            );
        }
    }

    #[test]
    fn wheel_keeps_shift_when_the_key_is_released_in_the_same_native_batch() {
        let native = [
            WindowEvent::ModifiersChanged(Modifiers::from(ModifiersState::SHIFT)),
            WindowEvent::MouseWheel {
                device_id: DeviceId::dummy(),
                delta: winit::event::MouseScrollDelta::PixelDelta(PhysicalPosition::new(12., 8.)),
                phase: winit::event::TouchPhase::Moved,
            },
            WindowEvent::ModifiersChanged(Modifiers::default()),
        ];
        let mut raw = egui::RawInput {
            events: vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(12., 8.),
                phase: egui::TouchPhase::Move,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let mut state = OrderedPointer::default();
        state.correct(2., native.iter(), &mut raw);
        assert!(
            matches!(raw.events[0], egui::Event::MouseWheel {modifiers, ..} if modifiers.shift)
        );
        assert!(!state.modifiers.shift);
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn smooth_mouse_wheel_and_trackpad_use_different_native_sequences() {
        let pixel = MouseScrollDelta::PixelDelta(PhysicalPosition::new(0., 8.));
        let mut state = OrderedPointer::default();
        assert!(!state.wheel_is_trackpad(&pixel, TouchPhase::Moved));
        for phase in [TouchPhase::Started, TouchPhase::Moved, TouchPhase::Ended] {
            assert!(state.wheel_is_trackpad(&pixel, phase));
        }
        assert!(!state.wheel_is_trackpad(&pixel, TouchPhase::Moved));
        assert!(state.wheel_is_trackpad(&pixel, TouchPhase::Started));
        assert!(!state.wheel_is_trackpad(&MouseScrollDelta::LineDelta(0., 1.), TouchPhase::Moved));
        assert!(!state.wheel_is_trackpad(&pixel, TouchPhase::Moved));
    }
    #[test]
    fn native_modifier_flags_are_preserved_when_release_and_click_share_one_batch() {
        let pointer = |pressed| egui::Event::PointerButton {
            pos: egui::pos2(20., 30.),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mouse = |state| WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state,
            button: MouseButton::Left,
        };
        let native = [
            WindowEvent::CursorMoved {
                device_id: DeviceId::dummy(),
                position: PhysicalPosition::new(40., 60.),
            },
            WindowEvent::ModifiersChanged(Modifiers::from(ModifiersState::SHIFT)),
            mouse(ElementState::Pressed),
            mouse(ElementState::Released),
            WindowEvent::ModifiersChanged(Modifiers::default()),
        ];
        let mut raw = egui::RawInput {
            events: vec![
                pointer(true),
                pointer(false),
                egui::Event::ModifiersChanged(egui::Modifiers::NONE),
            ],
            ..Default::default()
        };
        let mut state = OrderedPointer::default();
        state.correct(2., native.iter(), &mut raw);
        assert!(
            raw.events
                .iter()
                .filter_map(
                    |e| if let egui::Event::PointerButton { modifiers, .. } = e {
                        Some(modifiers)
                    } else {
                        None
                    }
                )
                .all(|m| m.shift)
        );
        assert!(!state.modifiers.shift);
        let mut plain = egui::RawInput {
            events: vec![pointer(true), pointer(false)],
            ..Default::default()
        };
        state.correct(
            2.,
            [mouse(ElementState::Pressed), mouse(ElementState::Released)].iter(),
            &mut plain,
        );
        assert!(
            plain
                .events
                .iter()
                .filter_map(
                    |e| if let egui::Event::PointerButton { modifiers, .. } = e {
                        Some(modifiers)
                    } else {
                        None
                    }
                )
                .all(|m| !m.shift)
        );
    }
}
