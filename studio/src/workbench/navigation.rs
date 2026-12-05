//! Shared camera input for authoring, captured Runs and retained test views.
use super::*;
use crate::state::NavigationInput;

pub(super) struct PreviousView {
    owner: Option<std::path::PathBuf>,
    occurrence: Vec<phoxal::model::identity::InstanceId>,
    view: crate::camera::View,
}

pub(crate) fn remember(editor: &mut Editor, before: crate::camera::View) {
    if super::activity::design_active(editor) && before != editor.view {
        editor.activity.previous_view = Some(PreviousView {
            owner: editor.active.clone(),
            occurrence: editor.occurrence.clone(),
            view: before,
        });
    }
}

fn previous(editor: &Editor) -> Option<&crate::camera::View> {
    let saved = editor.activity.previous_view.as_ref()?;
    (saved.owner == editor.active
        && saved.occurrence == editor.occurrence
        && saved.view != editor.view)
        .then_some(&saved.view)
}

pub(super) fn restore_previous(editor: &mut Editor) {
    if let Some(view) = previous(editor).cloned() {
        let before = std::mem::replace(&mut editor.view, view);
        editor.robot_follow = None;
        editor.pending_frame = None;
        editor.frame_request = editor.frame_request.wrapping_add(1);
        remember(editor, before);
    }
}

pub fn menu(ui: &mut egui::Ui, editor: &mut Editor) {
    widgets::submenu::section(ui, "Camera navigation");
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
    widgets::submenu::separator(ui);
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
    ui.label(
        egui::RichText::new("Trackpad: two fingers pan · Shift + two fingers orbit · pinch zoom")
            .small()
            .color(theme::SECONDARY.color()),
    );
    ui.label(
        egui::RichText::new("Mouse: wheel zoom · middle drag pan · right drag orbit")
            .small()
            .color(theme::SECONDARY.color()),
    );
}

pub fn viewport_scroll(ui: &egui::Ui, editor: &mut Editor, allowed: bool) {
    if allowed
        && ui.is_enabled()
        && ui.input(|i| i.focused)
        && !popup_blocks_camera(ui.ctx())
        && !spatial::dragging(editor)
        && ui.ctx().pointer_hover_pos().is_some_and(|at| {
            editor.canvas.contains(at) && ui.ctx().layer_id_at(at) == Some(ui.layer_id())
        })
    {
        scroll(ui.ctx(), editor, true);
    }
}

pub(super) fn popup_blocks_camera(ctx: &egui::Context) -> bool {
    egui::Popup::is_any_open(ctx) && !super::viewport_tools::view_menu_open(ctx)
}

pub(super) fn viewport_drag(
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
    let alt_drag = modifiers.alt && response.dragged_by(egui::PointerButton::Primary);
    if response.dragged_by(egui::PointerButton::Secondary) || alt_drag && !modifiers.shift {
        editor.view.orbit(delta);
    } else if response.dragged_by(egui::PointerButton::Middle) || alt_drag && modifiers.shift {
        editor.view.pan(delta, editor.canvas.height());
    }
}

/// Raw point deltas retain both axes and event-local modifiers; egui's scroll smoothing
/// and Shift axis remapping are appropriate for lists, not camera gestures.
pub(super) fn scroll(ctx: &egui::Context, editor: &mut Editor, orbit: bool) {
    let (events, zoom) = ctx.input(|i| (i.events.clone(), i.zoom_delta()));
    if zoom.is_finite() && zoom > 0. && zoom != 1. {
        editor.view.distance =
            (editor.view.distance / zoom).clamp(crate::camera::MIN_DISTANCE, 100000.);
        return;
    }
    for event in events {
        if let egui::Event::MouseWheel {
            unit,
            delta,
            modifiers,
            ..
        } = event
        {
            if modifiers.ctrl || modifiers.command || !delta.is_finite() {
                continue;
            }
            let trackpad = match editor.preferences.navigation_input {
                NavigationInput::Automatic => unit == egui::MouseWheelUnit::Point,
                NavigationInput::Trackpad => true,
                NavigationInput::Mouse => false,
            };
            let delta = delta
                * match unit {
                    egui::MouseWheelUnit::Line => 24.,
                    egui::MouseWheelUnit::Page => editor.canvas.height(),
                    egui::MouseWheelUnit::Point => 1.,
                };
            if trackpad && modifiers.shift && orbit {
                editor.view.orbit(delta);
            } else if trackpad || modifiers.shift {
                editor.view.pan(delta, editor.canvas.height());
            } else {
                editor.view.zoom(delta.y);
            }
        }
    }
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
