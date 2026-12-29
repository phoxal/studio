use super::*;
use crate::{
    documents::DocumentSession,
    source::{Collider, Kind},
    ui_qualification as ui,
};
use std::{fs, time::Instant};

fn fixture(contents: &str) -> (tempfile::TempDir, Editor, egui::Context) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("component.xml");
    fs::write(&path,format!(r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Bench">{contents}</component>"#)).unwrap();
    let editor = Editor::testing(DocumentSession::open(path).unwrap());
    (directory, editor, ui::context())
}
fn settle(ctx: &egui::Context, editor: &mut Editor, size: egui::Vec2) {
    let until = Instant::now() + Duration::from_secs(8);
    loop {
        ui::frame_size(ctx, editor, vec![], size);
        let task = editor.construction.shaping.as_ref().unwrap();
        if task.pending.is_none() {
            ui::frame_size(ctx, editor, vec![], size);
            return;
        }
        assert!(Instant::now() < until, "preview did not settle");
        std::thread::sleep(Duration::from_millis(2));
    }
}
const REGULAR: egui::Vec2 = egui::vec2(1440., 900.);

fn check_framing(ctx: &egui::Context, editor: &mut Editor, names: &[&str]) {
    // When the cut misses, both inputs must be visible. After correction F
    // should frame the result even if other objects are far away.
    for size in [REGULAR, egui::vec2(1280., 720.)] {
        ui::frame_size(ctx, editor, vec![], size);
        editor.view.pivot = [5., 1., 0.];
        ui::frame_size(
            ctx,
            editor,
            vec![egui::Event::Key {
                key: egui::Key::F,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            size,
        );
        let panel = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(tool_panel::PANEL_RECT)))
            .unwrap();
        let clear = crate::ui::panels::viewport_clear_frame(editor.canvas, panel);
        let bodies = crate::viewport::bodies(editor);
        for name in names {
            let body = bodies
                .iter()
                .find(|b| b.address.object.as_str() == *name)
                .unwrap();
            let rect = crate::viewport::projected_bounds(editor, body).unwrap();
            assert!(
                clear.contains_rect(rect),
                "{name} at {rect:?} does not fit {clear:?} with the panel at {panel:?}"
            );
        }
    }
}

#[test]
fn ramp_cancellation_and_one_undo_leave_a_blank_component_editable() {
    let (dir, mut editor, ctx) = fixture("");
    let before = editor.document().unwrap().digest();
    ui::click(&ctx, &mut editor, "Extrude");
    settle(&ctx, &mut editor, REGULAR);
    ui::click(&ctx, &mut editor, "Cancel");
    assert!(!shaping_active(&editor) && !editor.has_unapplied_editor_draft());
    assert!(crate::viewport::bodies(&editor).is_empty());
    assert!(!dir.path().join("assets").exists());

    ui::click(&ctx, &mut editor, "Extrude");
    settle(&ctx, &mut editor, REGULAR);
    let controls = ui::frame(&ctx, &mut editor, vec![]);
    let value = if controls.contains_key("Rectangle") {
        "Rectangle"
    } else {
        "Profile"
    };
    ui::click(&ctx, &mut editor, value);
    ui::click(&ctx, &mut editor, "Ramp");
    settle(&ctx, &mut editor, REGULAR);
    let product = shape_preview(&editor).unwrap();
    assert_eq!(product.solid.collider, Collider::Surface);
    assert!((product.mass_kg - 0.072).abs() < 1e-7);
    let (key, asset) = product.asset.as_ref().unwrap();
    let path = key.path.clone();
    let expected = asset.source.clone();
    assert!(!path.exists());
    assert_eq!(editor.document().unwrap().digest(), before);
    ui::click(&ctx, &mut editor, "Create solid");
    assert!(!shaping_active(&editor));
    assert_eq!(fs::read(path).unwrap().as_slice(), expected.as_ref());
    let saved = editor.document().unwrap().digest();
    assert_ne!(saved, before);
    ui::click(&ctx, &mut editor, "Undo");
    assert_eq!(editor.document().unwrap().digest(), before);
    ui::click(&ctx, &mut editor, "Redo");
    assert_eq!(editor.document().unwrap().digest(), saved);
    ui::click(&ctx, &mut editor, "Save");
    assert!(
        !editor.source_dirty(),
        "toolbar save failed, {:?}",
        editor.error
    );
    let reloaded = DocumentSession::open(dir.path().join("component.xml")).unwrap();
    assert_eq!(reloaded.root().digest(), saved);
}

#[test]
fn profile_editors_fit_beside_their_previews_even_at_minimum_size() {
    for size in [egui::vec2(1280., 720.), REGULAR, egui::vec2(3840., 2160.)] {
        for shape in [Shape::Extrude, Shape::Revolve] {
            let (_dir, mut editor, ctx) = fixture("");
            ui::frame_size(&ctx, &mut editor, vec![], size);
            begin_shape(&mut editor, shape);
            editor.construction.shaping.as_mut().unwrap().form.profile = Profile::Polygon;
            settle(&ctx, &mut editor, size);
            let labels = ui::frame_size(&ctx, &mut editor, vec![], size);
            let (panel, canvas) = (
                ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new(tool_panel::PANEL_RECT)))
                    .unwrap(),
                editor.canvas,
            );
            assert!(
                panel.is_positive() && canvas.expand(1.).contains_rect(panel),
                "{size:?} {canvas:?} {panel:?}"
            );
            for label in ["Cancel", "Create solid", "Profile outline"] {
                assert!(
                    panel.contains(labels[label]),
                    "{size:?} {panel:?} {label} at {:?}",
                    labels[label]
                );
            }
            let product = shape_preview(&editor).expect("a valid polygon");
            let body = crate::viewport::bodies(&editor).pop().unwrap();
            assert_eq!(body.address.object, product.solid.id);
            let bounds = crate::viewport::projected_bounds(&editor, &body).unwrap();
            assert!(
                !panel.intersects(bounds) && canvas.contains_rect(bounds),
                "{size:?} {canvas:?} {panel:?} {bounds:?}"
            );
        }
    }
}

#[test]
fn missed_cut_restores_both_operands_then_a_successful_cut_undoes_in_one_step() {
    let (dir, mut editor, ctx) = fixture(
        r#"
<solid id="tray" geometry="box" size="0.12 0.1 0.08" position="0 0 0.04"/>
<solid id="probe" geometry="sphere" radius="0.01" position="0.2 0 0"/>
<solid id="inside" geometry="box" size="0.1 0.08 0.09" position="0 0 0.055"/>
<primary body="tray"/>"#,
    );
    let before = editor.document().unwrap().digest();
    ui::click(&ctx, &mut editor, "Combine");
    editor.construction.shaping.as_mut().unwrap().form.mode = Combine::Cut;
    settle(&ctx, &mut editor, REGULAR);
    let task = editor.construction.shaping.as_ref().unwrap();
    assert!(task.error.as_ref().unwrap().contains("missed"));
    assert!(task.preview.is_none());
    assert_eq!(crate::viewport::bodies(&editor).len(), 3);
    check_framing(&ctx, &mut editor, &["tray", "probe"]);
    assert!(!dir.path().join("assets").exists());
    editor.construction.shaping.as_mut().unwrap().form.tool =
        Some(ObjectId::new("inside").unwrap());
    settle(&ctx, &mut editor, REGULAR);
    let preview = shape_preview(&editor).unwrap();
    assert!((preview.mass_kg - 0.4).abs() < 1e-7);
    assert_eq!(crate::viewport::bodies(&editor).len(), 2);
    check_framing(&ctx, &mut editor, &["tray"]);
    assert_eq!(editor.document().unwrap().digest(), before);
    ui::click(&ctx, &mut editor, "Apply cut");
    assert!(
        !shaping_active(&editor),
        "{:?}",
        editor
            .construction
            .shaping
            .as_ref()
            .and_then(|task| task.error.as_ref())
    );
    assert_eq!(
        prototype::component(&editor.document().unwrap())
            .unwrap()
            .solids
            .len(),
        2
    );
    ui::click(&ctx, &mut editor, "Undo");
    assert_eq!(editor.document().unwrap().digest(), before);
}

#[test]
fn an_external_edit_to_an_operand_cannot_publish_the_old_preview() {
    let (_dir, mut editor, ctx) = fixture(
        r#"
<solid id="plate" geometry="box" size="0.12 0.1 0.08"/>
<solid id="tool" geometry="cylinder" radius="0.01" length="0.12"/>
<primary body="plate"/>"#,
    );
    ui::click(&ctx, &mut editor, "Round edges");
    settle(&ctx, &mut editor, REGULAR);
    let path = shape_preview(&editor)
        .unwrap()
        .asset
        .as_ref()
        .unwrap()
        .0
        .path
        .clone();
    let task = editor.construction.shaping.take().unwrap();
    task.apply(&mut editor).unwrap();
    let before = editor.document().unwrap().digest();
    begin_shape(&mut editor, Shape::Combine);
    editor.construction.shaping.as_mut().unwrap().form.mode = Combine::Cut;
    settle(&ctx, &mut editor, REGULAR);
    let task = editor.construction.shaping.take().unwrap();
    let other = &task
        .preview
        .as_ref()
        .expect("rounded plate drilled through")
        .asset
        .as_ref()
        .unwrap()
        .0
        .path;
    fs::write(&path, b"changed outside Studio").unwrap();
    let error = task.apply(&mut editor).unwrap_err();
    assert!(error.contains("changed"), "{error}");
    assert!(!other.exists());
    assert_eq!(editor.document().unwrap().digest(), before);
    assert_eq!(fs::read(&path).unwrap(), b"changed outside Studio");
}

#[test]
fn a_new_component_owns_only_the_mesh_it_keeps() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let uid = phoxal::model::identity::DefinitionUid::from_bytes([171; 16]).unwrap();
    let mut source = DocumentSession::create(&root, Kind::System, uid, "Rover").unwrap();
    source.save().unwrap();
    let entry = source.entry.clone();
    let original = fs::read(&entry).unwrap();
    let ctx = ui::context();
    let mut editor = Editor::testing(source);
    for finish in [false, true] {
        crate::assembly_ui::design::begin(&mut editor, "Wheel").unwrap();
        let owner = editor.active.clone().unwrap();
        begin_shape(&mut editor, Shape::Revolve);
        settle(&ctx, &mut editor, REGULAR);
        let path = shape_preview(&editor)
            .unwrap()
            .asset
            .as_ref()
            .unwrap()
            .0
            .path
            .clone();
        assert!(!path.exists());
        ui::click(&ctx, &mut editor, "Create solid");
        assert!(path.is_file());
        assert_eq!(fs::read(&entry).unwrap(), original);
        if finish {
            crate::assembly_ui::design::finish(&mut editor).unwrap();
            editor.save().unwrap();
            assert!(owner.is_file() && path.is_file());
            assert!(DocumentSession::open(&entry).unwrap().resolve().is_ok());
        } else {
            crate::assembly_ui::design::cancel(&mut editor);
            assert!(!owner.exists() && !path.exists());
        }
    }
}

#[test]
fn rounding_shows_a_useful_limit_and_a_clean_default_without_losing_source_precision() {
    let (_temp, mut editor, ctx) = fixture(
        r#"<solid id="chassis" geometry="box" size="0.24 0.16 0.025"/><primary body="chassis"/>"#,
    );
    let doc = editor.document().unwrap();
    super::super::open_solid(
        &mut editor,
        prototype::component(&doc).unwrap().solids[0].clone(),
    );
    ui::click(&ctx, &mut editor, "Round edges");
    settle(&ctx, &mut editor, REGULAR);
    assert!(editor.construction.solid.is_none());
    let task = editor.construction.shaping.as_ref().unwrap();
    assert_eq!(task.form.fields.values["construction.round@mm"], "2.5");
    let controls = ui::frame(&ctx, &mut editor, vec![]);
    assert!(controls.keys().any(|label| label.contains("12.5 mm")));
    assert_eq!(editor.document().unwrap().digest(), doc.digest());
    ui::click(&ctx, &mut editor, "Cancel");
    assert_eq!(editor.document().unwrap().digest(), doc.digest());
}

#[test]
fn the_selected_extrusion_cuts_the_blank_without_removing_the_primary_body() {
    let (_folder, mut editor, ctx) = fixture(
        r#"<solid id="blank" label="Blank" geometry="box" size="0.14 0.08 0.02" position="0 0 0.005"/><primary body="blank"/>"#,
    );
    ui::click(&ctx, &mut editor, "Extrude");
    settle(&ctx, &mut editor, REGULAR);
    ui::click(&ctx, &mut editor, "Create solid");
    let cutter = editor.selected().unwrap().clone();
    assert_ne!(cutter.as_str(), "blank");
    let before = editor.document().unwrap().digest();
    ui::click(&ctx, &mut editor, "Combine");
    settle(&ctx, &mut editor, REGULAR);
    let task = editor.construction.shaping.as_ref().unwrap();
    assert_eq!(task.form.solid.as_str(), "blank");
    assert_eq!(task.form.tool.as_ref(), Some(&cutter));
    assert!(task.preview.is_some(), "{:?}", task.error);

    ui::click(&ctx, &mut editor, "Swap solids");
    settle(&ctx, &mut editor, REGULAR);
    let task = editor.construction.shaping.as_ref().unwrap();
    assert!(task.error.as_ref().unwrap().contains("primary body"));
    assert!(task.preview.is_none());
    assert_eq!(editor.document().unwrap().digest(), before);

    ui::click(&ctx, &mut editor, "Swap solids");
    editor.construction.shaping.as_mut().unwrap().form.mode = Combine::Cut;
    settle(&ctx, &mut editor, REGULAR);
    assert!((shape_preview(&editor).unwrap().mass_kg - 0.116).abs() < 1e-7);
    ui::click(&ctx, &mut editor, "Apply cut");
    let document = editor.document().unwrap();
    let result = prototype::component(&document).unwrap();
    assert_eq!(result.solids.len(), 1);
    assert_eq!(result.solids[0].id.as_str(), "blank");
    ui::click(&ctx, &mut editor, "Undo");
    assert_eq!(editor.document().unwrap().digest(), before);
}
