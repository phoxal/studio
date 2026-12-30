//! Shared camera input for authoring, captured Runs and retained test views.
use super::*;
use crate::state::NavigationInput;

#[derive(Default)]
pub(super) struct History {
    pub(super) pan: bool,
    previous: Option<PreviousView>,
    gesture: Option<Gesture>,
}

struct PreviousView {
    owner: Option<std::path::PathBuf>,
    occurrence: Vec<phoxal::model::identity::InstanceId>,
    view: crate::camera::View,
}

impl PreviousView {
    fn belongs_to(&self, editor: &Editor) -> bool {
        self.owner == editor.active && self.occurrence == editor.occurrence
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Motion {
    Pan,
    Orbit,
    Zoom,
    Pinch,
}

#[derive(Clone, Copy)]
enum Gesture {
    Drag(egui::Id, Motion),
    Scroll(Motion, f64),
}

impl Gesture {
    fn continues(self, previous: Self) -> bool {
        match (self, previous) {
            (Self::Drag(view, motion), Self::Drag(prior_view, prior_motion)) => {
                view == prior_view && motion == prior_motion
            }
            // Native wheel and trackpad input can arrive without gesture phases.
            (Self::Scroll(motion, now), Self::Scroll(prior_motion, then)) => {
                motion == prior_motion && (0. ..=0.25).contains(&(now - then))
            }
            _ => false,
        }
    }
}

pub(crate) fn remember(editor: &mut Editor, before: crate::camera::View) {
    record(editor, before, None);
}

fn record(editor: &mut Editor, before: crate::camera::View, gesture: Option<Gesture>) {
    if !(super::activity::design_active(editor) || super::activity::setup_active(editor))
        || crate::construction::shaping_active(editor)
        || before == editor.view
    {
        return;
    }
    let history = &editor.activity.camera_history;
    let continues = gesture.zip(history.gesture).is_some_and(|(next, prior)| {
        next.continues(prior)
            && history
                .previous
                .as_ref()
                .is_some_and(|saved| saved.belongs_to(editor))
    });
    let history = &mut editor.activity.camera_history;
    if !continues {
        history.previous = Some(PreviousView {
            owner: editor.active.clone(),
            occurrence: editor.occurrence.clone(),
            view: before,
        });
    }
    history.gesture = gesture;
}

fn previous(editor: &Editor) -> Option<&crate::camera::View> {
    let saved = editor.activity.camera_history.previous.as_ref()?;
    (saved.belongs_to(editor) && saved.view != editor.view).then_some(&saved.view)
}

pub(super) fn restore_previous(editor: &mut Editor) {
    if let Some(view) = previous(editor).cloned() {
        let before = std::mem::replace(&mut editor.view, view);
        editor.system_follow = None;
        editor.pending_frame = None;
        editor.frame_request = editor.frame_request.wrapping_add(1);
        remember(editor, before);
    }
}

pub fn menu(ui: &mut egui::Ui, editor: &mut Editor) {
    if super::activity::design_active(editor) || super::scene::active(editor) {
        let pan = &mut editor.activity.camera_history.pan;
        widgets::submenu::section(ui, "Drag empty space");
        for (active, icon, name, help) in [
            (
                false,
                Icon::Rotate,
                "Orbit",
                "Rotate around the current focus.",
            ),
            (
                true,
                Icon::Navigation,
                "Pan",
                "Slide the view without turning it.",
            ),
        ] {
            if widgets::submenu::choice(ui, icon, name, *pan == active, help) {
                *pan = active;
            }
        }
    }
    widgets::submenu::section(ui, "Navigation input");
    for value in NavigationInput::ALL {
        if widgets::submenu::choice(
            ui,
            match value {
                NavigationInput::Automatic => Icon::Navigation,
                NavigationInput::Trackpad => Icon::Trackpad,
                NavigationInput::Mouse => Icon::Mouse,
            },
            value.label(),
            editor.preferences.navigation_input == value,
            value.help(),
        ) {
            editor.preferences.navigation_input = value;
            if let Err(error) = editor.preferences.save() {
                editor.fail(error);
            }
        }
    }
    widgets::submenu::separator(ui);
    let selected = editor.preferences.navigation_input;
    if selected != NavigationInput::Trackpad {
        gesture_guide(
            ui,
            Icon::Mouse,
            "Mouse",
            "Wheel to zoom · Shift + wheel to pan",
            "Right-drag to orbit · Middle drag to pan",
        );
    }
    if selected != NavigationInput::Mouse {
        gesture_guide(
            ui,
            Icon::Trackpad,
            "Trackpad",
            "Two fingers to pan · Pinch to zoom",
            "Shift + two fingers to orbit",
        );
    }
    widgets::submenu::separator(ui);
    if widgets::submenu::command(
        ui,
        Icon::Back,
        "Previous View",
        "",
        previous(editor).is_some(),
        "Return to the view before the last camera change.",
    ) {
        restore_previous(editor);
    }
}

fn gesture_guide(ui: &mut egui::Ui, icon: Icon, device: &str, first: &str, second: &str) {
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(20., 20.), egui::Sense::hover());
        ui::icons::paint(ui.painter(), rect.center(), icon, theme::SECONDARY.color());
        ui.vertical(|ui| {
            ui.strong(device);
            ui.label(egui::RichText::new(first).small().weak());
            ui.label(egui::RichText::new(second).small().weak());
        });
    });
    ui.add_space(3.);
}

pub fn viewport_scroll(ui: &egui::Ui, editor: &mut Editor, allowed: bool) {
    if allowed
        && ui.is_enabled()
        && ui.input(|i| i.focused)
        && !popup_blocks_camera(ui.ctx())
        && !spatial::dragging(editor)
        && ui.ctx().pointer_hover_pos().is_some_and(|at| {
            editor.canvas.contains(at)
                && ui.ctx().layer_id_at(at) == Some(ui.layer_id())
                && !crate::ui::annotations::covered(ui.ctx(), at)
        })
    {
        scroll(ui.ctx(), editor, true);
    }
}

pub(super) fn popup_blocks_camera(ctx: &egui::Context) -> bool {
    egui::Popup::is_any_open(ctx) && !super::viewport_tools::view_menu_open(ctx)
}

pub(crate) fn viewport_drag(
    ui: &egui::Ui,
    editor: &mut Editor,
    response: &egui::Response,
    allowed: bool,
) {
    if allowed
        && response.dragged()
        && ui.is_enabled()
        && ui.input(|input| input.focused)
        && !popup_blocks_camera(ui.ctx())
        && !spatial::dragging(editor)
    {
        let (delta, modifiers) = ui.input(|i| (i.pointer.delta(), i.modifiers));
        drag(editor, response, delta, modifiers);
    }
}

pub(super) fn drag(
    editor: &mut Editor,
    response: &egui::Response,
    delta: egui::Vec2,
    modifiers: egui::Modifiers,
) {
    if let Some(motion) = drag_motion(response, modifiers) {
        drag_camera(editor, response, delta, motion);
    }
}

pub(super) fn drag_blank(editor: &mut Editor, response: &egui::Response) {
    drag_camera(
        editor,
        response,
        response.ctx.input(|i| i.pointer.delta()),
        if editor.activity.camera_history.pan {
            Motion::Pan
        } else {
            Motion::Orbit
        },
    );
    response.ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
}

fn drag_camera(editor: &mut Editor, response: &egui::Response, delta: egui::Vec2, motion: Motion) {
    if response.drag_started() {
        editor.activity.camera_history.gesture = None;
    }
    if delta != egui::Vec2::ZERO {
        let before = editor.view.clone();
        apply_motion(editor, motion, delta);
        record(editor, before, Some(Gesture::Drag(response.id, motion)));
    }
}

fn drag_motion(response: &egui::Response, modifiers: egui::Modifiers) -> Option<Motion> {
    let alt_drag = modifiers.alt && response.dragged_by(egui::PointerButton::Primary);
    if response.dragged_by(egui::PointerButton::Secondary) || alt_drag && !modifiers.shift {
        Some(Motion::Orbit)
    } else if response.dragged_by(egui::PointerButton::Middle) || alt_drag && modifiers.shift {
        Some(Motion::Pan)
    } else {
        None
    }
}

fn apply_motion(editor: &mut Editor, motion: Motion, delta: egui::Vec2) {
    match motion {
        Motion::Pan => editor.view.pan(delta, editor.canvas.height()),
        Motion::Orbit => editor.view.orbit(delta),
        Motion::Zoom => editor.view.zoom(delta.y),
        Motion::Pinch => {
            editor.view.distance =
                (editor.view.distance / delta.y).clamp(crate::camera::MIN_DISTANCE, 100000.);
        }
    }
}

/// Raw point deltas retain both axes and event-local modifiers.
pub(super) fn scroll(ctx: &egui::Context, editor: &mut Editor, orbit: bool) {
    let (events, zoom, now) = ctx.input(|i| (i.events.clone(), i.zoom_delta(), i.time));
    if zoom.is_finite() && zoom > 0. && zoom != 1. {
        apply_scroll(editor, Motion::Pinch, egui::vec2(0., zoom), now);
        return;
    }
    let sources = ctx.data(|data| {
        data.get_temp::<Vec<Option<bool>>>(egui::Id::new(crate::native_input::WHEEL_SOURCES))
    });
    let mut sources = sources.into_iter().flatten();
    for event in events {
        if let egui::Event::MouseWheel {
            unit,
            delta,
            modifiers,
            ..
        } = event
        {
            let native_trackpad = sources.next().flatten();
            if modifiers.ctrl
                || modifiers.command
                || !delta.is_finite()
                || delta == egui::Vec2::ZERO
            {
                continue;
            }
            let trackpad = match editor.preferences.navigation_input {
                NavigationInput::Automatic => {
                    native_trackpad.unwrap_or(unit == egui::MouseWheelUnit::Point)
                }
                NavigationInput::Trackpad => true,
                NavigationInput::Mouse => false,
            };
            let delta = delta
                * match unit {
                    egui::MouseWheelUnit::Line => 24.,
                    egui::MouseWheelUnit::Page => editor.canvas.height(),
                    egui::MouseWheelUnit::Point => 1.,
                };
            let motion = if trackpad && modifiers.shift && orbit {
                Motion::Orbit
            } else if trackpad || modifiers.shift {
                Motion::Pan
            } else {
                Motion::Zoom
            };
            apply_scroll(editor, motion, delta, now);
        }
    }
}

fn apply_scroll(editor: &mut Editor, motion: Motion, delta: egui::Vec2, time: f64) {
    let before = editor.view.clone();
    apply_motion(editor, motion, delta);
    record(editor, before, Some(Gesture::Scroll(motion, time)));
}

#[cfg(test)]
mod qualification {
    use super::*;
    fn frame(ctx: &egui::Context, editor: &mut Editor, at: egui::Pos2, events: Vec<egui::Event>) {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1440., 900.),
                )),
                focused: true,
                events: std::iter::once(egui::Event::PointerMoved(at))
                    .chain(events)
                    .collect(),
                ..Default::default()
            },
            |ui| super::super::show(ui.ctx(), editor, &mut bevy_egui::EguiClipboard::default()),
        )
        .drop_without_applying_deltas();
    }
    fn wheel(unit: egui::MouseWheelUnit, shift: bool) -> egui::Event {
        egui::Event::MouseWheel {
            unit,
            delta: egui::vec2(14., 9.),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers {
                shift,
                ..Default::default()
            },
        }
    }
    #[test]
    fn automatic_routes_native_smooth_mouse_wheel_to_zoom() {
        let (_folder, mut editor) = crate::app::Editor::testing_rover();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        for _ in 0..3 {
            frame(&ctx, &mut editor, egui::pos2(1000., 600.), vec![]);
        }
        let at = editor.canvas.center();
        let before = editor.view.clone();
        let smooth_wheel = wheel(egui::MouseWheelUnit::Point, false);
        ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::new(crate::native_input::WHEEL_SOURCES),
                vec![Some(false)],
            );
        });
        frame(&ctx, &mut editor, at, vec![smooth_wheel]);
        assert!(editor.view.distance < before.distance);
        assert_eq!(editor.view.pivot, before.pivot);
    }

    #[test]
    fn previous_view_restores_the_start_of_a_camera_gesture_without_editing() {
        let (folder, _) = Editor::testing_rover();
        let mut editor = Editor::testing(
            crate::documents::DocumentSession::open(folder.path().join("components/chassis"))
                .unwrap(),
        );
        let source = editor.document().unwrap().digest();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        for _ in 0..3 {
            frame(&ctx, &mut editor, egui::pos2(1000., 600.), vec![]);
        }
        let at = editor.canvas.center();
        let original = editor.view.clone();
        for _ in 0..3 {
            frame(
                &ctx,
                &mut editor,
                at,
                vec![wheel(egui::MouseWheelUnit::Point, false)],
            );
        }
        let panned = editor.view.clone();
        assert!(panned != original);
        assert!(previous(&editor) == Some(&original));

        // A pause between wheel updates starts another gesture.
        for _ in 0..18 {
            frame(&ctx, &mut editor, at, vec![]);
        }
        frame(
            &ctx,
            &mut editor,
            at,
            vec![wheel(egui::MouseWheelUnit::Point, false)],
        );
        assert!(previous(&editor) == Some(&panned));
        restore_previous(&mut editor);
        assert!(editor.view == panned);

        let pointer = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Secondary,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&ctx, &mut editor, at, vec![pointer(at, true)]);
        let farther = at + egui::vec2(36., 26.);
        frame(&ctx, &mut editor, farther, vec![]);
        frame(&ctx, &mut editor, farther + egui::vec2(20., -11.), vec![]);
        frame(&ctx, &mut editor, farther, vec![pointer(farther, false)]);
        assert!(editor.view != panned);
        assert!(previous(&editor) == Some(&panned));

        let rotated = editor.view.clone();
        frame(&ctx, &mut editor, at, vec![pointer(at, true)]);
        frame(&ctx, &mut editor, farther, vec![]);
        frame(&ctx, &mut editor, farther, vec![pointer(farther, false)]);
        assert!(previous(&editor) == Some(&rotated));
        restore_previous(&mut editor);
        assert!(editor.view == rotated);
        assert_eq!(editor.document().unwrap().digest(), source);
        assert!(!editor.dirty());
    }

    #[test]
    fn full_viewport_routes_trackpad_pan_orbit_pinch_and_mouse_without_editing_source() {
        let (_dir, _) = Editor::testing_rover();
        let mut editor = Editor::testing(
            crate::documents::DocumentSession::open(_dir.path().join("components/chassis"))
                .unwrap(),
        );
        let source = editor.document().unwrap().digest();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        for _ in 0..3 {
            frame(&ctx, &mut editor, egui::pos2(1000., 600.), vec![]);
        }
        let at = editor.canvas.center();
        let original = editor.view.clone();
        frame(
            &ctx,
            &mut editor,
            at,
            vec![wheel(egui::MouseWheelUnit::Point, false)],
        );
        assert_ne!(
            editor.view.pivot, original.pivot,
            "precision two-finger scroll must pan"
        );
        assert_eq!(editor.view.distance, original.distance);
        assert_eq!(editor.view.yaw, original.yaw);
        let panned = editor.view.clone();
        frame(
            &ctx,
            &mut editor,
            at,
            vec![wheel(egui::MouseWheelUnit::Point, true)],
        );
        assert_ne!(editor.view.yaw, panned.yaw, "event-local Shift must orbit");
        assert_eq!(editor.view.pivot, panned.pivot);
        let orbited = editor.view.clone();
        frame(
            &ctx,
            &mut editor,
            at,
            vec![
                egui::Event::Zoom(1.2),
                wheel(egui::MouseWheelUnit::Point, false),
            ],
        );
        assert_eq!(
            editor.view.pivot, orbited.pivot,
            "pinch must suppress a concurrent scroll's pan"
        );
        assert!((editor.view.distance - orbited.distance / 1.2).abs() < 1e-5);
        let pinched = editor.view.clone();
        frame(
            &ctx,
            &mut editor,
            at,
            vec![wheel(egui::MouseWheelUnit::Line, false)],
        );
        assert!(editor.view.distance < pinched.distance);
        assert_eq!(editor.view.pivot, pinched.pivot);
        editor.preferences.navigation_input = NavigationInput::Mouse;
        let before = editor.view.clone();
        frame(
            &ctx,
            &mut editor,
            at,
            vec![wheel(egui::MouseWheelUnit::Point, false)],
        );
        assert!(editor.view.distance < before.distance);
        assert_eq!(editor.view.pivot, before.pivot);
        editor.preferences.navigation_input = NavigationInput::Trackpad;
        let before = editor.view.clone();
        frame(
            &ctx,
            &mut editor,
            at,
            vec![wheel(egui::MouseWheelUnit::Line, false)],
        );
        assert_ne!(editor.view.pivot, before.pivot);
        assert_eq!(editor.view.distance, before.distance);
        let before = editor.view.clone();
        frame(
            &ctx,
            &mut editor,
            egui::pos2(100., 400.),
            vec![
                wheel(egui::MouseWheelUnit::Point, false),
                egui::Event::Zoom(1.2),
            ],
        );
        assert!(
            editor.view == before,
            "Structure scrolling must not move the camera"
        );
        let crate::source::Definition::Assembly(component) =
            editor.document().unwrap().definition().clone()
        else {
            panic!("System fixture")
        };
        crate::construction::open_solid(&mut editor, component.solids[0].clone());
        for _ in 0..3 {
            frame(&ctx, &mut editor, at, vec![]);
        }
        let panel = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("object-editor-rect")))
            .unwrap();
        let before = editor.view.clone();
        frame(
            &ctx,
            &mut editor,
            panel.center(),
            vec![
                wheel(egui::MouseWheelUnit::Point, false),
                egui::Event::Zoom(1.3),
            ],
        );
        assert!(
            editor.view == before,
            "Scrolling over a property panel must leave the model still"
        );
        assert_eq!(editor.document().unwrap().digest(), source);
        assert!(!editor.dirty());
    }
}
