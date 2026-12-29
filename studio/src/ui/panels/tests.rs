use super::*;
use crate::{
    app::Editor,
    documents::{DocumentSession, DraftKey},
};
use phoxal::model::identity::ObjectId;
fn fixture() -> (tempfile::TempDir, Editor, egui::Context) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("component.xml"), r#"<component schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Panel review"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/></component>"#).unwrap();
    let mut editor = Editor::testing(DocumentSession::open(dir.path()).unwrap());
    editor.select(ObjectId::new("body").unwrap());
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    (dir, editor, ctx)
}
fn frame(
    ctx: &egui::Context,
    editor: &mut Editor,
    events: Vec<egui::Event>,
    detached: bool,
) -> Vec<egui::accesskit::Node> {
    let out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                if detached {
                    egui::vec2(460., 640.)
                } else {
                    ctx.data(|data| data.get_temp(egui::Id::new("test-main-size")))
                        .unwrap_or(egui::vec2(1280., 800.))
                },
            )),
            focused: true,
            events,
            ..Default::default()
        },
        |ui| {
            if detached {
                crate::construction::show(ui.ctx(), editor);
            } else {
                crate::ui::modal::begin(ui.ctx());
                crate::workbench::show(ui.ctx(), editor, &mut bevy_egui::EguiClipboard::default());
            }
        },
    );
    let nodes = out
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .map(|(_, node)| node.clone())
        .collect();
    out.drop_without_applying_deltas();
    nodes
}
fn pointer(at: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}
fn click(ctx: &egui::Context, editor: &mut Editor, name: &str, detached: bool) {
    frame(ctx, editor, vec![], detached);
    let nodes = frame(ctx, editor, vec![], detached);
    let bounds = nodes
        .iter()
        .find(|node| node.label() == Some(name))
        .unwrap_or_else(|| panic!("missing {name}"))
        .bounds()
        .unwrap();
    let at = egui::pos2(
        ((bounds.x0 + bounds.x1) / 2.) as f32,
        ((bounds.y0 + bounds.y1) / 2.) as f32,
    );
    for pressed in [true, false] {
        frame(
            ctx,
            editor,
            vec![egui::Event::PointerMoved(at), pointer(at, pressed)],
            detached,
        );
    }
}
#[test]
fn tall_console_keeps_the_property_panel_clear_of_orientation_without_moving_the_camera() {
    let (_dir, mut editor, ctx) = fixture();
    let camera = editor.view.clone();
    editor.console = true;
    editor.preferences.console_height = 320.;
    for _ in 0..6 {
        frame(&ctx, &mut editor, vec![], false);
    }
    let panel = ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("object-editor-rect")))
        .unwrap();
    let clear = crate::workbench::design_overlay::frame_rect(&editor);
    assert!(
        !panel.intersects(crate::ui::widgets::orientation::bounds(clear)),
        "Panel {panel:?}, orientation {:?}",
        crate::ui::widgets::orientation::bounds(clear)
    );
    assert!(editor.canvas.contains_rect(panel));
    assert!(panel.left() >= clear.right() + 7.);
    assert!(editor.view == camera);
}

#[test]
fn fitted_inspector_uses_the_height_beside_orientation_with_the_project_open() {
    let ctx = egui::Context::default();
    let canvas = egui::Rect::from_min_max(egui::pos2(240., 144.), egui::pos2(1280., 660.));
    let inspector = WorkspacePanel::FitInspector {
        beside_orientation: true,
    };
    let panel = inspector.bounds(&ctx, canvas);
    let orientation = widgets::orientation::bounds(canvas);
    assert_eq!(panel.top(), canvas.top() + 10.);
    assert!(panel.right() <= orientation.left() - PANEL_GAP);
    assert!(panel.left() - canvas.left() >= inspector.minimum_drawing_width() + 2. * PANEL_GAP);
}

#[test]
fn floating_forms_fit_the_fields_and_actual_action_height() {
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    let id = egui::Id::new("compact-form");
    let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280., 270.));

    for (width, offset, field_height, footer_height, expect_scroll) in [
        (232., 0., 140., 24., false),
        (232., 0., 140., 52., false),
        (232., -464., 140., 52., false),
        (300., -270., 140., 52., false),
        (232., 0., 220., 52., true),
        (232., 0., 96., 52., false),
    ] {
        let panel = WorkspacePanel::ToolPanel(width);
        ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::new((TOOL_PANEL, "offset")),
                egui::vec2(offset, 0.),
            );
        });
        let mut footer_bottom = 0.;
        let mut card = egui::Rect::NOTHING;
        let mut scrollbar = false;
        for _ in 0..5 {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(canvas),
                    ..Default::default()
                },
                |ui| {
                    card = panel
                        .show(ui.ctx(), canvas, id, true, |ui| {
                            fitted_body(ui, "fields", 72., |ui| {
                                ui.allocate_space(egui::vec2(1., field_height));
                            });
                            let (_, footer) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width(), footer_height),
                                egui::Sense::click(),
                            );
                            footer_bottom = footer.rect.bottom();
                        })
                        .0;
                },
            );
            scrollbar = out
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .any(|(_, node)| node.role() == egui::accesskit::Role::ScrollBar);
            out.drop_without_applying_deltas();
        }
        assert_eq!(
            scrollbar, expect_scroll,
            "panel offset {offset}, form {field_height}, actions {footer_height}"
        );
        assert!(
            (8. ..=10.).contains(&(card.bottom() - footer_bottom)),
            "{card:?} / {footer_bottom}"
        );
    }
}

#[test]
fn diagonal_grips_resize_both_axes_and_hold_the_opposite_corner() {
    for panel in [
        WorkspacePanel::FitInspector {
            beside_orientation: true,
        },
        WorkspacePanel::SceneInspector,
        WorkspacePanel::ToolPanel(310.),
    ] {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280., 850.));
        let frame = |events| {
            let mut rect = egui::Rect::NOTHING;
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(canvas),
                    events,
                    focused: true,
                    ..Default::default()
                },
                |_| {
                    rect = panel
                        .show(&ctx, canvas, egui::Id::new("test"), true, |ui| {
                            ui.label("Properties");
                            fitted_body(ui, "fields", 32., |ui| {
                                ui.allocate_space(egui::vec2(10., 200.));
                            });
                            ui.label("Done");
                        })
                        .0;
                },
            )
            .drop_without_applying_deltas();
            rect
        };
        for _ in 0..3 {
            frame(vec![]);
        }
        let before = frame(vec![]);
        let dir = panel.resize_direction();
        let start = before.center() + dir * (before.size() * 0.5 - egui::Vec2::splat(7.));
        let end = start + dir * egui::vec2(44., 85.);
        frame(vec![egui::Event::PointerMoved(start), pointer(start, true)]);
        frame(vec![egui::Event::PointerMoved(end)]);
        frame(vec![pointer(end, false)]);
        let after = frame(vec![]);
        let area = ctx.memory(|m| m.area_rect(panel.preference())).unwrap();
        assert!(
            canvas.contains_rect(area) && (area.height() - after.height()).abs() < 2.,
            "{area:?} vs {after:?}"
        );
        assert!(
            (after.size() - before.size() - egui::vec2(44., 85.)).length() < 3.,
            "{before:?} -> {after:?}"
        );
        assert!(
            (before.center() - dir * before.size() * 0.5)
                .distance(after.center() - dir * after.size() * 0.5)
                < 2.
        );
    }
}

#[test]
fn dragging_properties_moves_the_panel_without_panning_the_model() {
    let (_dir, mut editor, ctx) = fixture();
    for _ in 0..3 {
        frame(&ctx, &mut editor, vec![], false);
    }
    let source = editor.document().unwrap().digest();
    let camera = editor.view.clone();
    let before = ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("object-editor-rect")))
        .unwrap();
    let at = before.left_top() + egui::vec2(90., 20.);
    let end = at + egui::vec2(-220., 80.);
    frame(
        &ctx,
        &mut editor,
        vec![egui::Event::PointerMoved(at), pointer(at, true)],
        false,
    );
    frame(
        &ctx,
        &mut editor,
        vec![egui::Event::PointerMoved(end)],
        false,
    );
    frame(&ctx, &mut editor, vec![pointer(end, false)], false);
    let after = ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("object-editor-rect")))
        .unwrap();
    assert!(after.left() < before.left() && after.top() > before.top());
    assert_eq!(before.size(), after.size());
    assert!(editor.view == camera);
    assert_eq!(editor.document().unwrap().digest(), source);
    assert!(editor.native_modal.is_none());
}

#[test]
fn design_panel_headers_reset_saved_position_and_size_without_moving_the_model() {
    let (_dir, mut editor, ctx) = fixture();
    let source = editor.document().unwrap().digest();
    let camera = editor.view.clone();
    let panel = WorkspacePanel::FitInspector {
        beside_orientation: true,
    };
    let offset = [-120., 60.];
    let preference = panel.preference();
    editor
        .preferences
        .panel_layouts
        .update(preference, |layout| {
            layout.position = Some(offset);
            layout.size = Some([310., 380.]);
        });
    for _ in 0..3 {
        frame(&ctx, &mut editor, vec![], false);
    }
    let at = panel.bounds(&ctx, editor.canvas).min + egui::vec2(90., 20.);
    for pressed in [true, false] {
        frame(
            &ctx,
            &mut editor,
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            false,
        );
    }
    click(&ctx, &mut editor, "Reset panel position and size", false);
    let layout = editor.preferences.panel_layouts.get(preference);
    assert!(layout.position.is_none() && layout.size.is_none());
    assert!(editor.view == camera);
    assert_eq!(editor.document().unwrap().digest(), source);
}
#[test]
fn integrated_solid_draft_stays_in_design_with_a_saved_detached_preference() {
    let (_dir, mut editor, ctx) = fixture();
    let source = editor.document().unwrap().digest();
    let path = editor.active.clone().unwrap();
    let key = DraftKey {
        object: Some(ObjectId::new("body").unwrap()),
        field: "construction.size0@m".into(),
    };
    editor
        .session
        .as_mut()
        .unwrap()
        .set_draft(&path, key.clone(), "pi /".into())
        .unwrap();
    editor
        .preferences
        .panel_layouts
        .update("solid-editor", |layout| layout.detached = true);
    for _ in 0..3 {
        frame(&ctx, &mut editor, vec![], false);
    }
    let nodes = frame(&ctx, &mut editor, vec![], false);
    assert!(object_rect(&ctx).is_some());
    assert!(
        requests(&ctx)
            .iter()
            .all(|request| request.route != "solid-editor")
    );
    assert!(
        nodes
            .iter()
            .all(|node| node.label() != Some("Open in separate window"))
    );
    assert!(
        nodes
            .iter()
            .any(|node| node.label() == Some("Apply") && node.is_disabled())
    );
    assert_eq!(
        editor.session.as_ref().unwrap().files()[&path].drafts[&key],
        "pi /"
    );
    assert_eq!(editor.document().unwrap().digest(), source);
    assert!(
        editor.native_modal.is_none(),
        "a modeless panel cannot block its viewport"
    );
}

#[test]
fn compact_inspector_collapse_preserves_unfinished_fields() {
    let (_dir, mut editor, ctx) = fixture();
    ctx.data_mut(|data| data.insert_temp(egui::Id::new("test-main-size"), egui::vec2(820., 680.)));
    let path = editor.active.clone().unwrap();
    let key = DraftKey {
        object: Some(ObjectId::new("body").unwrap()),
        field: "construction.size0@m".into(),
    };
    editor
        .session
        .as_mut()
        .unwrap()
        .set_draft(&path, key.clone(), "pi /".into())
        .unwrap();
    frame(&ctx, &mut editor, vec![], false);
    assert!(object_rect(&ctx).is_some());
    let canvas = editor.canvas;
    click(&ctx, &mut editor, "Hide Inspector", false);
    frame(&ctx, &mut editor, vec![], false);
    assert!(object_rect(&ctx).is_none());
    assert_eq!(editor.canvas, canvas);
    click(&ctx, &mut editor, "Show Inspector", false);
    frame(&ctx, &mut editor, vec![], false);
    assert!(object_rect(&ctx).is_some());
    assert_eq!(
        editor.session.as_ref().unwrap().files()[&path].drafts[&key],
        "pi /"
    );
}

#[test]
fn switching_capability_owners_does_not_inherit_the_previous_scroll_position() {
    let (dir, _, ctx) = fixture();
    let path = dir.path().join("component.xml");
    let source = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path,source.replace("</component>",r#"<imu id="motion" body="body" model="ideal" period_ns="2000000" freshness_ns="6000000" power_w="0.01"/><light id="indicator" body="body" model="indicator" color="0.1 1 0.2" power_w="0.02"/></component>"#)).unwrap();
    let mut editor = Editor::testing(DocumentSession::open(&path).unwrap());
    let source = editor.document().unwrap().digest();
    ctx.style_mut_of(ctx.theme(), |s| {
        s.scroll_animation = egui::style::ScrollAnimation::none()
    });
    editor.select(ObjectId::new("motion").unwrap());
    for _ in 0..4 {
        frame(&ctx, &mut editor, vec![], false);
    }
    let panel = ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("object-editor-rect")))
        .unwrap();
    let at = panel.center();
    frame(
        &ctx,
        &mut editor,
        vec![
            egui::Event::PointerMoved(at),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                phase: egui::TouchPhase::Move,
                delta: egui::vec2(0., -10000.),
                modifiers: egui::Modifiers::NONE,
            },
        ],
        false,
    );
    for _ in 0..4 {
        frame(&ctx, &mut editor, vec![], false);
    }
    click(&ctx, &mut editor, "Indicator", false);
    for _ in 0..4 {
        frame(&ctx, &mut editor, vec![], false);
    }
    let nodes = frame(&ctx, &mut editor, vec![], false);
    let panel = ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("object-editor-rect")))
        .unwrap();
    let owner = nodes
        .iter()
        .find(|n| n.label() == Some("Mounted on body"))
        .unwrap()
        .bounds()
        .unwrap();
    let header = nodes
        .iter()
        .filter(|n| n.label() == Some("Indicator") || n.value() == Some("Indicator"))
        .filter_map(|n| n.bounds())
        .find(|r| r.x0 >= f64::from(panel.left()))
        .unwrap();
    assert!(
        owner.y0 >= header.y1 && owner.y1 <= f64::from(panel.bottom()),
        "The new owner's context scrolled behind its header: owner {owner:?}, panel {panel:?}, editing {:?}, contexts {:?}",
        crate::integration_ui::editing(&editor),
        nodes
            .iter()
            .filter(|n| n.label() == Some("Mounted on body"))
            .map(|n| n.bounds())
            .collect::<Vec<_>>()
    );
    assert_eq!(editor.selected().unwrap().as_str(), "indicator");
    assert_eq!(editor.document().unwrap().digest(), source);
}
