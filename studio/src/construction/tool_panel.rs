//! Floating layout shared by modeling transactions.
use super::{egui, widgets};
use crate::{ui::theme, workbench::viewport_commands};

const FOOTER_DIVIDER_HEIGHT: f32 = 8.;
pub(crate) const PANEL_RECT: &str = "viewport-tool-content-rect";

pub(crate) enum Context<'a> {
    Pick,
    Label(&'a str),
    None,
}

pub(crate) fn panel<R>(
    root: &mut egui::Ui,
    title: &str,
    context: Context<'_>,
    command: &str,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let canvas = root
        .data(|data| data.get_temp(egui::Id::new("object-editor-canvas")))
        .unwrap_or_else(|| root.available_rect_before_wrap());
    use crate::ui::panels::{WorkspacePanel, begin_tool_panel_frame};
    begin_tool_panel_frame(root.ctx(), command);
    let picker = matches!(context, Context::Pick);
    let width = match (command, picker) {
        ("Physical Material", _) => 264.,
        ("Joint", false) => 300.,
        ("Extrude" | "Revolve" | "Combine" | "Round edges", false) => 312.,
        ("Move", false) => 272.,
        ("Attach", _) => 248.,
        _ => 232.,
    };
    let target = match context {
        Context::Pick => "Viewport selection",
        Context::Label(label) => label,
        Context::None => "",
    };
    let (rect, result) = WorkspacePanel::ToolPanel(width).show(
        root.ctx(),
        canvas,
        egui::Id::new(("viewport-tool-task", title, picker)),
        root.is_enabled(),
        |ui| {
            widgets::dialog::header_with_icon(ui, title, target, |painter, center, color| {
                viewport_commands::tool_mark(command).paint_sized(painter, center, color, 20.);
            });
            widgets::numeric::form_scope(ui, contents)
        },
    );
    root.data_mut(|data| data.insert_temp(egui::Id::new(PANEL_RECT), rect));
    result
}

pub(crate) fn body<R>(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let footer = widgets::button::action_size(ui, "Cancel").y
        + FOOTER_DIVIDER_HEIGHT
        + 2. * ui.spacing().item_spacing.y;
    crate::ui::panels::fitted_body(ui, "viewport-tool-fields", footer, contents)
}

#[derive(Default)]
pub(crate) struct Actions {
    pub(crate) accept: bool,
    pub(crate) cancel: bool,
}

pub(crate) fn selection(
    ui: &mut egui::Ui,
    label: &str,
    value: &str,
    available: bool,
    picking: bool,
) -> bool {
    matches!(
        selection_with_clear(ui, label, value, available, picking, None),
        SelectionAction::Pick
    )
}

pub(super) enum SelectionAction {
    Wait,
    Pick,
    Clear,
}

pub(super) fn selection_with_clear(
    ui: &mut egui::Ui,
    label: &str,
    value: &str,
    available: bool,
    picking: bool,
    clear_label: Option<&str>,
) -> SelectionAction {
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        let picked = if clear_label.is_some() {
            let size = widgets::button::icon_action_size(ui, value);
            let reserve = widgets::button::TOOLBAR_ICON_SIZE + ui.spacing().item_spacing.x;
            let width = size
                .x
                .min((ui.available_size_before_wrap().x - reserve).max(64.));
            ui.allocate_ui_with_layout(
                egui::vec2(width, size.y),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| selection_button(ui, value, available, picking),
            )
            .inner
        } else {
            selection_button(ui, value, available, picking)
        };
        if let Some(clear) = clear_label
            && widgets::button::toolbar_icon(
                ui,
                crate::ui::icons::Icon::Close,
                clear,
                clear,
                None,
                available,
            )
            .clicked()
        {
            SelectionAction::Clear
        } else if picked {
            SelectionAction::Pick
        } else {
            SelectionAction::Wait
        }
    })
    .inner
}

pub(crate) fn selection_button(
    ui: &mut egui::Ui,
    value: &str,
    available: bool,
    picking: bool,
) -> bool {
    let preferred_width = widgets::button::icon_action_size(ui, value).x;
    let response = widgets::button::icon_action(
        ui,
        crate::ui::icons::Icon::Select,
        value,
        widgets::Action::Ordinary,
        available,
    );
    let help = "Choose the reference in the viewport.";
    let response = if response.rect.width() < preferred_width - 1. {
        response.on_hover_text(format!("{value}\n{help}"))
    } else {
        response.on_hover_text(help)
    };
    if available && picking {
        ui.painter().rect_stroke(
            response.rect,
            4.,
            egui::Stroke::new(1.5, theme::ACCENT.color()),
            egui::StrokeKind::Inside,
        );
    }
    response.clicked()
}

pub(crate) fn actions(ui: &mut egui::Ui, primary: &str, enabled: bool) -> Actions {
    actions_with_dismiss(ui, primary, enabled, "Cancel")
}

pub(crate) fn actions_with_dismiss(
    ui: &mut egui::Ui,
    primary: &str,
    enabled: bool,
    dismiss: &str,
) -> Actions {
    actions_with_progress(ui, primary, enabled, dismiss, None)
}

pub(super) fn actions_with_progress(
    ui: &mut egui::Ui,
    primary: &str,
    enabled: bool,
    dismiss: &str,
    progress: Option<&str>,
) -> Actions {
    ui.add(egui::Separator::default().spacing(FOOTER_DIVIDER_HEIGHT));
    let height = widgets::button::action_size(ui, dismiss).y;
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), height),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            let accept = !primary.is_empty()
                && widgets::button::action(ui, primary, widgets::Action::Primary, enabled)
                    .clicked();
            let close = widgets::button::action(ui, dismiss, widgets::Action::Ordinary, true);
            let close = if dismiss == "Cancel" {
                close.on_hover_text("Discard this task's unapplied changes.")
            } else {
                close
            };
            if let Some(progress) = progress {
                ui.add(egui::Spinner::new().size(14.).color(theme::ACCENT.color()))
                    .on_hover_text(progress);
            }
            Actions {
                accept,
                cancel: close.clicked(),
            }
        },
    )
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Editor;
    use crate::construction;
    use crate::ui_qualification::{context, frame_size};
    use phoxal::model::identity::ObjectId;

    #[test]
    fn action_row_uses_its_own_height_in_a_tall_dialog() {
        let output = context().run_ui(egui::RawInput::default(), |ui| {
            let top = ui.cursor().top();
            let row = widgets::button::action_size(ui, "Cancel").y;
            let spacing = ui.spacing().item_spacing.y;
            actions(ui, "Apply", true);
            assert!(ui.cursor().top() - top <= row + FOOTER_DIVIDER_HEIGHT + 3. * spacing);
        });
        output.drop_without_applying_deltas();
    }

    #[test]
    fn a_moved_dialog_grows_upward_when_details_can_fit() {
        use crate::ui::panels::WorkspacePanel;

        let ctx = context();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280., 720.));
        let canvas = egui::Rect::from_min_max(egui::pos2(0., 140.), egui::pos2(1280., 660.));
        ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::new(("design-viewport-tool", "offset")),
                egui::vec2(-280., -40.),
            );
        });
        let render = |detail_count| {
            let mut final_rect = egui::Rect::NOTHING;
            let mut scrolled = false;
            for _ in 0..4 {
                let output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ui| {
                        final_rect = WorkspacePanel::ToolPanel(332.)
                            .show(
                                ui.ctx(),
                                canvas,
                                egui::Id::new("content-growth"),
                                true,
                                |ui| {
                                    ui.heading("Fillet");
                                    body(ui, |ui| {
                                        for field in 0..detail_count {
                                            ui.label(format!("Detail {field}"));
                                            ui.add_space(10.);
                                        }
                                    });
                                    actions(ui, "Apply", true);
                                },
                            )
                            .0;
                    },
                );
                scrolled = output
                    .platform_output
                    .accesskit_update
                    .as_ref()
                    .is_some_and(|update| {
                        update
                            .nodes
                            .iter()
                            .any(|(_, node)| node.role() == egui::accesskit::Role::ScrollBar)
                    });
                output.drop_without_applying_deltas();
            }
            (final_rect, scrolled)
        };
        let (short, scrolled) = render(1);
        assert!(!scrolled);
        let (tall, scrolled) = render(8);
        assert!(tall.top() < short.top() && tall.height() > short.height());
        assert!(!scrolled, "The viewport still has room above {tall:?}");
    }

    #[test]
    fn joint_and_alignment_open_at_the_bottom_right_after_a_drag() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(
            &path,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Linkage">
  <solid id="fixed" label="Fixed plate" geometry="box" size="0.060 0.040 0.010"/>
  <solid id="mover" label="Moving plate" geometry="box" size="0.060 0.040 0.010" position="0.120 0 0"/>
  <primary body="fixed"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        let before = editor.document().unwrap().digest();
        let ctx = context();
        let size = egui::vec2(1280., 720.);
        let panel = || {
            ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new(PANEL_RECT)))
                .unwrap()
        };
        let check = |editor: &mut Editor, primary: &str, width: f32| {
            frame_size(&ctx, editor, vec![], size);
            let controls = frame_size(&ctx, editor, vec![], size);
            let rect = panel();
            assert!((rect.right() - (editor.canvas.right() - 10.)).abs() <= 1.);
            assert!((rect.bottom() - (editor.canvas.bottom() - 10.)).abs() <= 1.);
            assert!((rect.width() - width).abs() <= 1.);
            assert!(rect.contains(controls[primary]) && rect.contains(controls["Cancel"]));
            assert!(controls.contains_key("Search Browser"));
            rect
        };

        construction::begin_connect(&mut editor);
        let picker = check(&mut editor, "Create Joint", 232.);
        let start = picker.left_top() + egui::vec2(60., 20.);
        let end = start - egui::vec2(380., 105.);
        let pointer = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for events in [
            vec![egui::Event::PointerMoved(start), pointer(start, true)],
            vec![egui::Event::PointerMoved(end)],
            vec![pointer(end, false)],
            vec![],
        ] {
            frame_size(&ctx, &mut editor, events, size);
        }
        assert!(panel().right() < picker.right() - 350.);

        construction::cancel(&mut editor);
        editor.select(ObjectId::new("mover").unwrap());
        crate::workbench::spatial::align_to_plane(&mut editor);
        check(&mut editor, "Apply Alignment", 232.);
        crate::workbench::spatial::cancel(&mut editor);

        editor.select(ObjectId::new("fixed").unwrap());
        construction::select(&mut editor, ObjectId::new("mover").unwrap(), true);
        construction::begin_connect(&mut editor);
        check(&mut editor, "Create Joint", 300.);
        construction::cancel(&mut editor);
        assert_eq!(editor.document().unwrap().digest(), before);
    }
}
