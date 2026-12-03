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
fn dragging_properties_does_not_pan_the_model_or_move_the_rail() {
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
    let end = at - egui::vec2(220., 80.);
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
    assert_eq!(before, after);
    assert!(editor.view == camera);
    assert_eq!(editor.document().unwrap().digest(), source);
    assert!(editor.native_modal.is_none());
}
#[test]
fn unfinished_solid_draft_survives_popout_and_dock_with_the_same_owner() {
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
    for _ in 0..3 {
        frame(&ctx, &mut editor, vec![], false);
    }
    click(&ctx, &mut editor, "Open in separate window", false);
    frame(&ctx, &mut editor, vec![], false);
    assert!(
        editor
            .preferences
            .panel_layouts
            .get("solid-editor")
            .detached
    );
    assert!(
        requests(&ctx)
            .iter()
            .any(|request| request.route == "solid-editor")
    );
    let native = egui::Context::default();
    crate::ui::install(&native);
    native.enable_accesskit();
    install(&native, &editor.preferences.panel_layouts);
    native.data_mut(|d| {
        d.insert_temp(egui::Id::new("native-tool-window"), true);
        d.insert_temp(
            egui::Id::new("native-utility-route"),
            "solid-editor".to_owned(),
        );
    });
    for _ in 0..3 {
        frame(&native, &mut editor, vec![], true);
    }
    let nodes = frame(&native, &mut editor, vec![], true);
    let apply = nodes
        .iter()
        .find(|node| node.label() == Some("Apply"))
        .unwrap()
        .bounds()
        .unwrap();
    assert!(
        apply.y1 > 590. && apply.y1 < 630.,
        "native actions must stay at the bottom of the 640-point editor: {apply:?}"
    );
    assert!(
        nodes
            .iter()
            .any(|node| node.label() == Some("Apply") && node.is_disabled())
    );
    click(&native, &mut editor, "Dock in viewport", true);
    frame(&ctx, &mut editor, vec![], false);
    assert!(
        !editor
            .preferences
            .panel_layouts
            .get("solid-editor")
            .detached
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
