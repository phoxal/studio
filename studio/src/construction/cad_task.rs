//! Floating layout shared by modeling transactions.
use super::{egui, widgets};
use crate::{ui::theme, workbench::cad_commands};

const FOOTER_DIVIDER_HEIGHT: f32 = 8.;
pub(crate) const PANEL_RECT: &str = "cad-task-content-rect";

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
    use crate::ui::panels::{WorkspacePanel, begin_cad_task_frame};
    begin_cad_task_frame(root.ctx(), command);
    let picker = matches!(context, Context::Pick);
    let width = match (command, picker) {
        ("Physical Material", _) => 264.,
        ("Pattern" | "Mirror" | "CAD Parameters" | "Joint", false) => 300.,
        ("Extrude" | "Revolve", false) => 264.,
        ("Move", false) => 272.,
        ("Mount", _) => 284.,
        ("Attach", _) if title == "Connect Mounts" => 268.,
        ("Attach", _) => 248.,
        _ => 232.,
    };
    let target = match context {
        Context::Pick => "Viewport selection",
        Context::Label(label) => label,
        Context::None => "",
    };
    let (rect, result) = WorkspacePanel::CadTask(width).show(
        root.ctx(),
        canvas,
        egui::Id::new(("cad-feature-task", title, picker)),
        root.is_enabled(),
        |ui| {
            widgets::dialog::header_with_icon(ui, title, target, |painter, center, color| {
                cad_commands::feature_mark(command).paint_sized(painter, center, color, 20.);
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
    crate::ui::panels::fitted_body(ui, "cad-feature-fields", footer, contents)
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

pub(super) fn preview_swatch(ui: &mut egui::Ui, label: &str, color: [f64; 4]) {
    let [red, green, blue, _] = color.map(|channel| (channel * 255.).round() as u8);
    ui.horizontal(|ui| {
        let (swatch, _) = ui.allocate_exact_size(egui::vec2(12., 12.), egui::Sense::hover());
        ui.painter()
            .rect_filled(swatch, 2., egui::Color32::from_rgb(red, green, blue));
        ui.label(label);
    });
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
    use crate::construction::{self, CadCommand, sketch::SweepKind};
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
                egui::Id::new(("design-cad-task", "offset")),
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
                        final_rect = WorkspacePanel::CadTask(332.)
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
    fn modeling_dialogs_fit_their_fields_and_actions_at_minimum_size() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(
            &path,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Linkage">
  <sketch id="layout" label="Plate layout" plane="xy">
    <profile id="plate"><rectangle y="20 mm" width="60 mm" height="20 mm"/></profile>
  </sketch>
  <solid id="bracket" label="Bracket" geometry="cad"><cad>
    <box id="stock" size="0.08 0.06 0.012"/>
    <hole id="pilot" center="0 0" diameter="4 mm" side="+Z" depth="through"/>
    <linear_pattern id="grid" feature="pilot" axis="x" count="2" spacing="16 mm" second_axis="y" second_count="2" second_spacing="10 mm"/>
  </cad></solid>
  <primary body="bracket"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        let before = editor.document().unwrap().digest();
        let ctx = context();
        let size = egui::vec2(1280., 720.);
        frame_size(&ctx, &mut editor, vec![], size);
        let canvas_top = editor.canvas.top();
        crate::ui::panels::update(&ctx, "design-cad-task", |layout| {
            layout.position = Some([-420., 145.]);
        });
        construction::begin_cad_command(&mut editor, CadCommand::Pattern);
        frame_size(&ctx, &mut editor, vec![], size);
        let controls = frame_size(&ctx, &mut editor, vec![], size);
        let picker = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(PANEL_RECT)))
            .unwrap();
        assert!(picker.left() > editor.canvas.center().x, "{picker:?}");
        assert!((picker.right() - (editor.canvas.right() - 10.)).abs() <= 1.);
        assert!((picker.bottom() - (editor.canvas.bottom() - 10.)).abs() <= 1.);
        assert!((picker.width() - 232.).abs() <= 1.);
        assert!(picker.contains(controls["Select a CAD Solid"]));

        let nav_id = egui::Id::new(crate::ui::panels::VIEWPORT_NAVIGATION_ID);
        let navigation = ctx.memory(|memory| memory.area_rect(nav_id)).unwrap();
        assert!((navigation.center().x - editor.canvas.center().x).abs() <= 1.);
        let start = picker.left_top() + egui::vec2(40., 20.);
        let end = start + egui::vec2(navigation.center().x - picker.center().x, 0.);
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
        let moved = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(PANEL_RECT)))
            .unwrap();
        assert!(moved.intersects(navigation), "{moved:?} / {navigation:?}");
        assert_eq!(
            ctx.memory(|memory| memory.area_rect(nav_id)),
            Some(navigation)
        );
        assert_eq!(ctx.layer_id_at(navigation.center()).unwrap().id, nav_id);
        construction::cancel(&mut editor);
        frame_size(&ctx, &mut editor, vec![], size);
        construction::begin_cad_command(&mut editor, CadCommand::Pattern);
        frame_size(&ctx, &mut editor, vec![], size);
        frame_size(&ctx, &mut editor, vec![], size);
        let reopened = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(PANEL_RECT)))
            .unwrap();
        assert!((reopened.min - picker.min).length() <= 1.);
        assert!((reopened.max - picker.max).length() <= 1.);
        construction::cancel(&mut editor);

        let check = |editor: &mut Editor, primary: &str| {
            assert!(construction::feature_task_active(editor));
            frame_size(&ctx, editor, vec![], size);
            let controls = frame_size(&ctx, editor, vec![], size);
            assert!(editor.canvas.width() > 300., "{primary} hides the viewport");
            assert!((editor.canvas.top() - canvas_top).abs() <= 1.);
            assert!(controls.contains_key("Create") && controls.contains_key("Modify"));
            for label in [
                "Save",
                "Open Simulation",
                "Create Scenario",
                "Finish Sketch",
                "Show viewport",
            ] {
                assert!(
                    !controls.contains_key(label),
                    "{label} competes with {primary}"
                );
            }
            let accept = controls[primary];
            let cancel = controls["Cancel"];
            let rect = ctx
                .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(PANEL_RECT)))
                .unwrap();
            assert!(editor.canvas.contains_rect(rect), "{primary}: {rect:?}");
            assert!(rect.contains(accept) && rect.contains(cancel));
            let projection = controls["Toggle perspective and orthographic projection"];
            assert!(
                !rect.contains(projection),
                "{primary} covers the camera controls"
            );
            assert!(
                rect.bottom() - accept.y < 31.,
                "{primary}: empty space beneath actions in {rect:?} at {accept:?}"
            );
            assert!(cancel.x < accept.x && (cancel.y - accept.y).abs() <= 1.);
            construction::cancel(editor);
            assert_eq!(editor.document().unwrap().digest(), before);
        };
        for sweep in [SweepKind::Extrusion, SweepKind::Revolution] {
            editor.select(ObjectId::new("layout").unwrap());
            construction::begin_sketch_sweep(&mut editor, sweep);
            check(&mut editor, "Create Solid");
        }
        for (command, label) in [
            (CadCommand::Hole, "Add Hole"),
            (CadCommand::Fillet, "Add Fillet"),
            (CadCommand::Chamfer, "Add Chamfer"),
            (CadCommand::Shell, "Add Shell"),
            (CadCommand::Pattern, "Add Pattern"),
            (CadCommand::Mirror, "Add Mirror"),
        ] {
            editor.select(ObjectId::new("bracket").unwrap());
            construction::begin_selected_cad_command(&mut editor, command);
            check(&mut editor, label);
        }
        let doc = editor.document().unwrap();
        let crate::source::Definition::Assembly(component) = doc.definition() else {
            panic!("expected Component");
        };
        construction::open_solid(&mut editor, component.solids[0].clone());
        frame_size(&ctx, &mut editor, vec![], size);
        let controls = frame_size(&ctx, &mut editor, vec![], size);
        let solid = crate::ui::panels::object_rect(&ctx).unwrap();
        for label in [
            "Export Solid…",
            "Edit CAD Features…",
            "Mirror…",
            "Replace geometry…",
            "Done",
        ] {
            assert!(
                solid.contains(controls[label]),
                "{label} lies outside {solid:?}"
            );
        }
        assert!(solid.bottom() - controls["Done"].y < 31.);
        assert!(!solid.intersects(widgets::orientation::bounds(editor.canvas)));
        let at = controls["Physics"];
        frame_size(
            &ctx,
            &mut editor,
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            size,
        );
        let controls = frame_size(&ctx, &mut editor, vec![], size);
        let physics = crate::ui::panels::object_rect(&ctx).unwrap();
        for label in [
            "Material details",
            "Mass properties",
            "Advanced dynamics",
            "Done",
        ] {
            assert!(
                physics.contains(controls[label]),
                "{label} lies outside {physics:?}"
            );
        }
        assert!(physics.bottom() - controls["Done"].y < 31.);
        construction::cancel(&mut editor);

        let history = |editor: &mut Editor, feature: &str, field: &str| {
            construction::reveal_cad_feature(
                editor,
                &ObjectId::new("bracket").unwrap(),
                &ObjectId::new(feature).unwrap(),
            )
            .unwrap();
            frame_size(&ctx, editor, vec![], size);
            let controls = frame_size(&ctx, editor, vec![], size);
            let rect = crate::ui::panels::object_rect(&ctx).unwrap();
            assert!(controls.iter().any(|(label, at)| {
                label.starts_with(field) && rect.contains(*at) && at.y < controls["Back"].y
            }));
            assert!(rect.contains(controls["Back"]));
            assert!(rect.bottom() - controls["Back"].y < 31., "{rect:?}");
            assert!(!rect.intersects(widgets::orientation::bounds(editor.canvas)));
            rect
        };
        let hole = history(&mut editor, "pilot", "Diameter (");
        let pattern = history(&mut editor, "grid", "Second spacing (");
        assert!(editor.canvas.bottom() - hole.bottom() > 60.);
        assert!(pattern.height() > hole.height() && editor.canvas.contains_rect(pattern));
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
            assert!(controls.contains_key("Search Component Browser"));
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
