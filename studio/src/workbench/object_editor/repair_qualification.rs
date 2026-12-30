use super::*;
use phoxal::model::identity::InstanceId;
fn fixture(extra: &str) -> (tempfile::TempDir, Editor, egui::Context) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("component.xml"), format!(r#"<component schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Workshop"><solid id="base" label="Base" geometry="box" size="0.3 0.2 0.1"/><solid id="arm" label="Arm" geometry="box" size="0.2 0.08 0.1" position="0.25 0 0"/><joint id="hinge" label="Hinge" a="base" b="arm" kind="rotational" axis="0 0 1"/><primary body="base"/>{extra}</component>"#)).unwrap();
    let editor = Editor::testing(crate::documents::DocumentSession::open(dir.path()).unwrap());
    assert!(
        editor.document().unwrap().is_valid(),
        "{:?}",
        editor.document().unwrap().issues()
    );
    let ctx = egui::Context::default();
    ui::install(&ctx);
    ctx.enable_accesskit();
    ctx.style_mut_of(ctx.theme(), |s| s.animation_time = 0.);
    (dir, editor, ctx)
}
fn frame(
    ctx: &egui::Context,
    editor: &mut Editor,
    events: Vec<egui::Event>,
) -> Vec<egui::accesskit::Node> {
    frame_at_size(ctx, editor, events, egui::vec2(1440., 1000.))
}
fn frame_at_size(
    ctx: &egui::Context,
    editor: &mut Editor,
    events: Vec<egui::Event>,
    size: egui::Vec2,
) -> Vec<egui::accesskit::Node> {
    let out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            focused: true,
            events,
            ..Default::default()
        },
        |ui| super::super::show(ui.ctx(), editor, &mut bevy_egui::EguiClipboard::default()),
    );
    let nodes = out
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .map(|(_, n)| n.clone())
        .collect();
    out.drop_without_applying_deltas();
    nodes
}
fn click(ctx: &egui::Context, editor: &mut Editor, label: &str) {
    frame(ctx, editor, vec![]);
    let nodes = frame(ctx, editor, vec![]);
    let node = nodes
        .iter()
        .filter(|n| {
            matches!(
                n.role(),
                egui::accesskit::Role::Button | egui::accesskit::Role::MenuItem
            ) && n.label() == Some(label)
        })
        .max_by(|a, b| a.bounds().unwrap().x0.total_cmp(&b.bounds().unwrap().x0))
        .unwrap_or_else(|| {
            panic!(
                "missing {label}: {:?}",
                nodes.iter().filter_map(|n| n.label()).collect::<Vec<_>>()
            )
        });
    assert!(!node.is_disabled(), "disabled {label}");
    let b = node.bounds().unwrap();
    let at = egui::pos2(((b.x0 + b.x1) / 2.) as f32, ((b.y0 + b.y1) / 2.) as f32);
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
}

fn scene_box() -> (tempfile::TempDir, Editor, egui::Context, PathBuf, ObjectId) {
    let dir = tempfile::tempdir().unwrap();
    let scene = dir.path().join("scene.xml");
    std::fs::write(
        &scene,
        r#"<scene schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Removal review"><environment ground="true"/></scene>"#,
    )
    .unwrap();
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(&scene).unwrap());
    crate::scene_ui::cube(&mut editor).unwrap();
    editor.save().unwrap();
    let occurrence = InstanceId::new(editor.selected().unwrap().as_str()).unwrap();
    editor.enter(&occurrence).unwrap();
    let Definition::Assembly(system) = editor.document().unwrap().definition().clone() else {
        panic!("A Scene Box must own a System");
    };
    let id = system.solids[0].id.clone();
    let ctx = egui::Context::default();
    ui::install(&ctx);
    ctx.enable_accesskit();
    ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.);
    (dir, editor, ctx, scene.canonicalize().unwrap(), id)
}

#[test]
fn deleting_a_scene_box_from_its_solid_review_removes_only_the_occurrence() {
    let (_dir, mut editor, ctx, scene, solid) = scene_box();
    let source = editor.active.clone().unwrap();
    let authored = std::fs::read(&source).unwrap();
    crate::assembly_ui::remove(&mut editor, solid).unwrap();
    click(&ctx, &mut editor, "Remove from Scene");
    assert_eq!(editor.active.as_ref(), Some(&scene));
    assert!(
        editor
            .document()
            .unwrap()
            .definition()
            .children()
            .is_empty()
    );
    assert_eq!(std::fs::read(&source).unwrap(), authored);
    assert!(editor.object_editor.removal.is_none());
    super::super::history(&mut editor, false);
    assert_eq!(editor.document().unwrap().definition().children().len(), 1);
    assert!(editor.error.is_none());
}

#[test]
fn undoing_scene_placement_while_removal_is_open_returns_to_scene() {
    let (_dir, mut editor, ctx, scene, solid) = scene_box();
    crate::assembly_ui::remove(&mut editor, solid).unwrap();
    frame(&ctx, &mut editor, vec![]);
    super::super::history(&mut editor, false);
    assert_eq!(editor.active.as_ref(), Some(&scene));
    assert!(editor.occurrence.is_empty());
    assert!(editor.object_editor.removal.is_none());
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(
        labels
            .iter()
            .any(|node| node.label() == Some("Place a box"))
    );
    assert!(editor.error.is_none());
}
#[test]
fn exposed_parameter_repair_removal_and_two_undos_restore_source() {
    let (_dir, mut editor, ctx) = fixture(r#"<expose name="angle" joint="hinge"/>"#);
    let original = editor.document().unwrap().digest();
    let id = ObjectId::new("hinge").unwrap();
    crate::assembly_ui::remove(&mut editor, id.clone()).unwrap();
    click(&ctx, &mut editor, "Remove exposed parameter");
    assert!(
        editor
            .document()
            .unwrap()
            .removal_dependencies(&id)
            .is_empty()
    );
    click(&ctx, &mut editor, "Remove object");
    assert!(
        editor
            .document()
            .unwrap()
            .object_element(id.as_str())
            .is_none()
    );
    for _ in 0..2 {
        super::super::history(&mut editor, false);
    }
    assert_eq!(editor.document().unwrap().digest(), original);
    assert!(!editor.dirty());
}
#[test]
fn power_selection_repair_and_battery_removal_remain_independently_undoable() {
    let (_dir, mut editor, ctx) = fixture(
        r#"<battery id="cell" body="base" capacity_j="100" initial_j="100" max_w="100" voltage="12"/><power battery="cell"/><computing id="computer" body="base" profile="phoxal.virtual.v1"/>"#,
    );
    let original = editor.document().unwrap().digest();
    let id = ObjectId::new("cell").unwrap();
    crate::assembly_ui::remove(&mut editor, id.clone()).unwrap();
    click(&ctx, &mut editor, "Clear supply selection");
    assert!(
        editor
            .document()
            .unwrap()
            .removal_dependencies(&id)
            .is_empty()
    );
    click(&ctx, &mut editor, "Remove object");
    assert!(editor.document().unwrap().object_element("cell").is_none());
    for _ in 0..2 {
        super::super::history(&mut editor, false);
    }
    assert_eq!(editor.document().unwrap().digest(), original);
}
#[test]
fn relationship_editor_returns_to_review_and_primary_repair_preserves_review_target() {
    let (_dir, mut editor, ctx) = fixture("");
    crate::assembly_ui::remove(&mut editor, ObjectId::new("base").unwrap()).unwrap();
    click(&ctx, &mut editor, "Choose replacement primary…");
    click(&ctx, &mut editor, "Arm");
    assert!(
        matches!(editor.document().unwrap().definition(), Definition::Assembly(c) if c.primary == Some(crate::source::Primary::Body(ObjectId::new("arm").unwrap())))
    );
    click(&ctx, &mut editor, "Review relationship");
    assert_eq!(
        crate::mechanism_edit::editing(&editor),
        Some(ObjectId::new("hinge").unwrap())
    );
    click(&ctx, &mut editor, "Back to removal review");
    assert_eq!(
        editor.object_editor.removal.as_ref().unwrap().0.1.as_str(),
        "base"
    );
    assert!(editor.object_editor.return_removal.is_none());
    assert!(editor.error.is_none(), "{:?}", editor.error);
}

#[test]
fn relationship_navigation_retains_drafts_and_distinguishes_source_status() {
    let (_dir, mut editor, ctx) = fixture("");
    let source = editor.document().unwrap().digest();
    let path = editor.active.clone().unwrap();
    editor
        .session
        .as_mut()
        .unwrap()
        .set_draft(
            &path,
            crate::documents::DraftKey {
                object: Some(ObjectId::new("hinge").unwrap()),
                field: "construction.initial@deg".into(),
            },
            "90".into(),
        )
        .unwrap();
    crate::mechanism_edit::edit_joint(&mut editor, &ObjectId::new("hinge").unwrap());
    let nodes = frame(&ctx, &mut editor, vec![]);
    assert!(editor.has_editor_draft());
    assert!(!editor.source_dirty());
    assert!(editor.title().contains("Draft edits") && !editor.title().contains('*'));
    assert!(
        nodes
            .iter()
            .any(|n| n.label() == Some("Draft edits") || n.value() == Some("Draft edits"))
    );
    click(&ctx, &mut editor, "Reference: Base");
    frame(&ctx, &mut editor, vec![]);
    assert_eq!(
        crate::mechanism_edit::editing(&editor).unwrap().as_str(),
        "hinge"
    );
    assert_eq!(editor.selected().unwrap().as_str(), "base");
    assert_eq!(editor.document().unwrap().digest(), source);
    click(&ctx, &mut editor, "Apply");
    frame(&ctx, &mut editor, vec![]);
    assert!(editor.source_dirty());
    assert!(!editor.has_editor_draft());
    assert!(editor.title().contains('*') && !editor.title().contains("Draft edits"));
    let Definition::Assembly(component) = editor.document().unwrap().definition().clone() else {
        panic!()
    };
    assert!((component.joints[0].initial - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
    super::super::history(&mut editor, false);
    assert_eq!(editor.document().unwrap().digest(), source);
}

#[test]
fn joint_footer_clears_the_workbench_status_bar() {
    let (_dir, mut editor, ctx) = fixture("");
    let hinge = ObjectId::new("hinge").unwrap();
    editor.select(hinge.clone());
    let session = editor.session.as_mut().unwrap();
    session
        .set_draft(
            &session.entry.clone(),
            crate::documents::DraftKey {
                object: Some(hinge.clone()),
                field: "construction.frame_a.position0@m".into(),
            },
            "1 +".into(),
        )
        .unwrap();
    crate::mechanism_edit::edit_joint(&mut editor, &hinge);
    for size in [egui::vec2(1440., 900.), egui::vec2(1024., 640.)] {
        frame_at_size(&ctx, &mut editor, vec![], size);
        let nodes = frame_at_size(&ctx, &mut editor, vec![], size);
        let cancel = nodes
            .iter()
            .find(|node| node.label() == Some("Cancel"))
            .unwrap();
        let status =
            egui::containers::panel::PanelState::load(&ctx, egui::Id::new("workbench-status"))
                .unwrap()
                .outer_rect;
        assert!(cancel.bounds().unwrap().y1 <= f64::from(status.top()) - 4.);
    }
}

#[test]
fn explicit_relationship_navigation_opens_an_included_components_owning_properties() {
    let (dir, _, ctx) = fixture("");
    let path = dir.path().join("system.xml");
    std::fs::write(dir.path().join("child.xml"), r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Child"><solid id="body" geometry="box" size="0.05 0.05 0.05"/><primary body="body"/></component>"#).unwrap();
    let uid = phoxal::model::identity::DefinitionUid::from_bytes([203; 16]).unwrap();
    std::fs::write(&path, format!(r#"<system schema="1" uid="{uid}" name="Workshop"><include id="sensor" label="Sensor module" ownership="owned" path="child.xml"/><primary child="sensor"/></system>"#)).unwrap();
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(&path).unwrap());
    let original = editor.document().unwrap().digest();
    super::super::relationships::navigate(&mut editor, ObjectId::new("sensor").unwrap());
    frame(&ctx, &mut editor, vec![]);
    assert!(crate::assembly_ui::has_draft(&editor));
    assert_eq!(editor.active.as_ref(), Some(&path.canonicalize().unwrap()));
    assert_eq!(editor.document().unwrap().digest(), original);
}
