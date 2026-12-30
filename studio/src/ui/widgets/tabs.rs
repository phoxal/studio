//! Attached tabs and their content share one surface. Callers retain their drafts and selection.
use super::*;

pub(crate) fn button(ui: &mut egui::Ui, selected: bool, label: &str) -> egui::Response {
    ui.selectable_label(selected, button::selection_text(label))
}

pub fn select(ui: &mut egui::Ui, id: egui::Id, selected: &mut usize, labels: &[&str]) {
    let tabs: Vec<_> = labels.iter().map(|&label| (label, label)).collect();
    ui.horizontal_wrapped(|ui| {
        if let Some(index) = inline(ui, id, *selected, &tabs) {
            *selected = index;
        } else {
            *selected = (*selected).min(labels.len() - 1);
        }
    });
    ui.separator();
}

/// Draw tabs in the caller's row and return an explicit activation, including the active tab.
pub(crate) fn inline(
    ui: &mut egui::Ui,
    id: egui::Id,
    selected: usize,
    labels: &[(&str, &str)],
) -> Option<usize> {
    row(
        ui,
        id,
        selected,
        &vec![ui.is_enabled(); labels.len()],
        |ui, index, active| {
            let (label, accessible_label) = labels[index];
            let response = button(ui, active, label);
            ui.ctx()
                .accesskit_node_builder(response.id, |node| node.set_label(accessible_label));
            theme::focus(ui, &response);
            response
        },
    )
}

pub(crate) fn row(
    ui: &mut egui::Ui,
    id: egui::Id,
    selected: usize,
    enabled: &[bool],
    mut draw: impl FnMut(&mut egui::Ui, usize, bool) -> egui::Response,
) -> Option<usize> {
    let count = enabled.len();
    assert!(count > 0);
    let selected = selected.min(count - 1);
    let focus = ui.data_mut(|data| data.remove_temp::<usize>(id));
    let mut activation = None;
    ui.push_id(id, |ui| {
        for (index, &available) in enabled.iter().enumerate() {
            let response = draw(ui, index, selected == index);
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_role(egui::accesskit::Role::Tab);
                node.set_selected(selected == index);
            });
            if focus == Some(index) || response.clicked() {
                response.request_focus();
            }
            if response.clicked() {
                activation = Some(index);
            }
            if response.has_focus() && available {
                let direction = ui.input_mut(|input| {
                    if consume_unmodified_arrow(input, egui::Key::ArrowRight) {
                        Some(1)
                    } else if consume_unmodified_arrow(input, egui::Key::ArrowLeft) {
                        Some(count - 1)
                    } else {
                        None
                    }
                });
                if let Some(step) = direction
                    && let Some(next) = (1..count)
                        .map(|distance| (index + step * distance) % count)
                        .find(|&next| enabled[next])
                {
                    activation = Some(next);
                    ui.data_mut(|data| data.insert_temp(id, next));
                }
            }
        }
    });
    activation
}

fn consume_unmodified_arrow(input: &mut egui::InputState, arrow: egui::Key) -> bool {
    let event = input.events.iter().position(|event| {
        matches!(
            event,
            egui::Event::Key { key, pressed: true, modifiers, .. }
                if *key == arrow && modifiers.matches_exact(egui::Modifiers::NONE)
        )
    });
    event.is_some_and(|event| {
        input.events.remove(event);
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn attached_tabs_keep_their_panel_and_draft_when_navigated_by_pointer_and_keyboard() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        let mut selected = 0;
        let mut draft = "unsaved/path".to_owned();
        let mut target = egui::Rect::NOTHING;
        let frame = |selected: &mut usize, draft: &mut String, target: &mut egui::Rect, events| {
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(560., 360.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    select(
                        ui,
                        egui::Id::new("test-tabs"),
                        selected,
                        &["Check summary", "Compiler output"],
                    );
                    text_field::labeled(ui, "Draft", draft);
                    ui.label(format!("Pane {selected}"));
                },
            );
            for (_, node) in &output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
            {
                if node.role() == egui::accesskit::Role::Tab
                    && node.label() == Some("Compiler output")
                {
                    let bounds = node.bounds().unwrap();
                    *target = egui::Rect::from_min_max(
                        egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                        egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
                    );
                }
            }
            output.drop_without_applying_deltas();
        };
        frame(&mut selected, &mut draft, &mut target, vec![]);
        let at = target.center();
        let pointer = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            &mut selected,
            &mut draft,
            &mut target,
            vec![egui::Event::PointerMoved(at), pointer(true)],
        );
        frame(&mut selected, &mut draft, &mut target, vec![pointer(false)]);
        assert_eq!(selected, 1);
        assert_eq!(draft, "unsaved/path");
        frame(
            &mut selected,
            &mut draft,
            &mut target,
            vec![egui::Event::Key {
                key: egui::Key::ArrowLeft,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::ALT,
            }],
        );
        assert_eq!(
            selected, 1,
            "Modified arrows must leave the selected tab alone"
        );
        frame(
            &mut selected,
            &mut draft,
            &mut target,
            vec![egui::Event::Key {
                key: egui::Key::ArrowLeft,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(selected, 0);
        assert_eq!(draft, "unsaved/path");
    }
}
