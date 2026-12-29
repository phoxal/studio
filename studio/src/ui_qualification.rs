//! Shared offscreen Workbench frames and synthetic input for Studio qualification.

use crate::{app::Editor, run::qualification_support::sync_editor};
use bevy_egui::egui;
use std::collections::BTreeMap;

pub(crate) fn structure_rect(ctx: &egui::Context) -> egui::Rect {
    egui::containers::panel::PanelState::load(ctx, egui::Id::new("structure"))
        .expect("Structure has been laid out")
        .outer_rect
}

pub(crate) fn context() -> egui::Context {
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    ctx.style_mut_of(ctx.theme(), |s| s.animation_time = 0.);
    ctx
}
pub(crate) fn frame(
    ctx: &egui::Context,
    editor: &mut Editor,
    events: Vec<egui::Event>,
) -> BTreeMap<String, egui::Pos2> {
    frame_size(ctx, editor, events, egui::vec2(1440., 900.))
}
pub(crate) fn frame_size(
    ctx: &egui::Context,
    editor: &mut Editor,
    events: Vec<egui::Event>,
    size: egui::Vec2,
) -> BTreeMap<String, egui::Pos2> {
    frame_positions(ctx, editor, events, size)
        .into_iter()
        .collect()
}
/// Preserve repeated labels, such as a selected row and its inspector title.
pub(crate) fn frame_positions(
    ctx: &egui::Context,
    editor: &mut Editor,
    events: Vec<egui::Event>,
    size: egui::Vec2,
) -> Vec<(String, egui::Pos2)> {
    let output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            focused: true,
            events,
            ..Default::default()
        },
        |ui| crate::workbench::show(ui.ctx(), editor, &mut bevy_egui::EguiClipboard::default()),
    );
    let nodes = &output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes;
    let ids = nodes
        .iter()
        .filter_map(|(id, node)| {
            Some((
                node.label()
                    .filter(|label| !label.is_empty())
                    .or_else(|| node.value())?
                    .to_owned(),
                id.0,
            ))
        })
        .collect::<BTreeMap<_, _>>();
    let focusable = nodes
        .iter()
        .filter(|(_, node)| node.supports_action(egui::accesskit::Action::Focus))
        .filter_map(|(id, node)| Some((node.value()?.to_owned(), id.0)))
        .collect::<BTreeMap<_, _>>();
    ctx.data_mut(|data| {
        data.insert_temp(egui::Id::new("control-test-widget-ids"), ids);
        data.insert_temp(egui::Id::new("control-test-focusable-ids"), focusable);
    });
    let labels = output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .filter_map(|(_, node)| {
            let bounds = node.bounds()?;
            Some((
                node.label()
                    .filter(|s| !s.is_empty())
                    .or_else(|| node.value())?
                    .to_owned(),
                egui::pos2(
                    ((bounds.x0 + bounds.x1) / 2.) as f32,
                    ((bounds.y0 + bounds.y1) / 2.) as f32,
                ),
            ))
        })
        .collect();
    output.drop_without_applying_deltas();
    sync_editor(editor);
    labels
}

pub(crate) fn focus_text_input(ctx: &egui::Context, editor: &mut Editor, value: &str) {
    use egui::accesskit::{Action, ActionRequest, NodeId, TreeId};

    frame(ctx, editor, vec![]);
    let node = ctx
        .data(|data| {
            data.get_temp::<BTreeMap<String, u64>>(egui::Id::new("control-test-focusable-ids"))
        })
        .and_then(|nodes| nodes.get(value).copied())
        .unwrap_or_else(|| panic!("missing focusable input with value {value}"));
    frame(
        ctx,
        editor,
        vec![egui::Event::AccessKitActionRequest(ActionRequest {
            action: Action::Focus,
            target_node: NodeId(node),
            target_tree: TreeId::ROOT,
            data: None,
        })],
    );
    assert_eq!(
        ctx.memory(|memory| memory.focused().map(|id| id.accesskit_id().0)),
        Some(node),
        "focus did not reach the input with value {value}"
    );
}

pub(crate) fn click(ctx: &egui::Context, editor: &mut Editor, label: &str) {
    fn target(ctx: &egui::Context, editor: &mut Editor, label: &str) -> Option<egui::Pos2> {
        for _ in 0..8 {
            let labels = frame(ctx, editor, vec![]);
            let at = *labels.get(label)?;
            let id = ctx
                .data(|data| {
                    data.get_temp::<BTreeMap<String, u64>>(egui::Id::new("control-test-widget-ids"))
                })?
                .get(label)
                .copied()?;
            let settled = frame(ctx, editor, vec![egui::Event::PointerMoved(at)]);
            if settled.get(label) != Some(&at) {
                continue;
            }
            return ctx
                .interaction_snapshot(|snapshot| {
                    snapshot
                        .hovered
                        .iter()
                        .any(|widget| widget.accesskit_id().0 == id)
                })
                .then_some(at);
        }
        None
    }
    frame(ctx, editor, vec![]);
    let mut at = None;
    for _ in 0..32 {
        at = target(ctx, editor, label);
        if at.is_some() {
            break;
        }
        let scroll = egui::pos2(ctx.viewport_rect().right() - 180., 330.);
        frame(
            ctx,
            editor,
            vec![
                egui::Event::PointerMoved(scroll),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    phase: egui::TouchPhase::Move,
                    delta: egui::vec2(0., -60.),
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    let at = at.unwrap_or_else(|| {
        panic!(
            "no clickable {label}. Visible {:?}",
            frame(ctx, editor, vec![]).keys().collect::<Vec<_>>()
        )
    });
    let wanted = ctx
        .data(|data| {
            data.get_temp::<BTreeMap<String, u64>>(egui::Id::new("control-test-widget-ids"))
        })
        .unwrap()[label];
    let widget = ctx
        .interaction_snapshot(|snapshot| {
            snapshot
                .hovered
                .iter()
                .find(|widget| widget.accesskit_id().0 == wanted)
                .copied()
        })
        .unwrap();
    for pressed in [true, false] {
        frame(
            ctx,
            editor,
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    assert!(
        ctx.read_response(widget).is_some_and(|r| r.clicked()),
        "click did not reach {label}: {:?}, at {:?}, current {:?}",
        ctx.read_response(widget),
        at,
        frame(ctx, editor, vec![]).get(label)
    );
}
