//! Exercise the same native drop event and preview as the Bevy integration.
use super::*;
use crate::{documents::DocumentSession, ui_qualification as ui};
use std::{
    fs,
    time::{Duration, Instant},
};

#[derive(Debug)]
struct File(PathBuf);
impl egui::DroppedFile for File {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        panic!("the UI must never load the contents of a drop synchronously")
    }
}

fn drop_files(ctx: &egui::Context, editor: &mut Editor, paths: &[&Path]) {
    let pos = editor.canvas.center();
    ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280., 720.),
            )),
            focused: true,
            events: vec![egui::Event::PointerMoved(pos)],
            dropped_files: paths
                .iter()
                .map(|p| Arc::new(File(p.to_path_buf())) as egui::DroppedFileHandle)
                .collect(),
            ..Default::default()
        },
        |ui| crate::workbench::show(ui.ctx(), editor, &mut bevy_egui::EguiClipboard::default()),
    )
    .drop_without_applying_deltas();
}

fn fixture() -> (tempfile::TempDir, PathBuf, egui::Context, Editor) {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("From CAD.glb");
    fs::write(
        &file,
        include_bytes!("../../../../tests/fixtures/workbench/imported/assets/cube.glb"),
    )
    .unwrap();
    let session = crate::setup::create(&folder.path().join("test"), None).unwrap();
    let mut editor = Editor::testing(session);
    let ctx = ui::context();
    for _ in 0..3 {
        ui::frame_size(&ctx, &mut editor, vec![], egui::vec2(1280., 720.));
    }
    (folder, file, ctx, editor)
}

fn prepare(ctx: &egui::Context, editor: &mut Editor, file: &Path) {
    drop_files(ctx, editor, &[file]);
    assert!(editor.construction.import.active(), "{:?}", editor.error);
    let limit = Instant::now() + Duration::from_secs(5);
    while editor.construction.import.active() {
        assert!(Instant::now() < limit);
        poll(editor);
        std::thread::yield_now();
    }
}

#[test]
fn dropping_a_glb_into_the_room_previews_before_placing_an_owned_robot_or_prop() {
    for robot in [true, false] {
        let (_folder, file, ctx, mut editor) = fixture();
        let package = editor.session.as_ref().unwrap().package.clone();
        let entry = editor.session.as_ref().unwrap().entry.clone();
        let initial = editor.document().unwrap().digest();
        let files = || {
            fs::read_dir(&package)
                .unwrap()
                .map(|f| f.unwrap().file_name())
                .collect::<std::collections::BTreeSet<_>>()
        };
        let before = files();
        prepare(&ctx, &mut editor, &file);
        assert_eq!(
            super::super::pending_import_label(&editor),
            Some("From CAD"),
            "{:?}",
            editor.error
        );
        assert_eq!(editor.document().unwrap().digest(), initial);
        assert_eq!(before, files());
        let actions = ui::frame_size(&ctx, &mut editor, vec![], egui::vec2(1280., 720.));
        for key in ["Chassis", "Object", "Place", "Cancel", "Height above floor"] {
            assert!(
                actions.contains_key(key),
                "missing {key} {:?}",
                actions.keys()
            );
        }
        ui::click(&ctx, &mut editor, "Cancel");
        assert!(editor.construction.placing.is_none());
        assert_eq!(before, files());
        assert_eq!(editor.document().unwrap().digest(), initial);
        prepare(&ctx, &mut editor, &file);
        if !robot {
            ui::click(&ctx, &mut editor, "Object");
        }
        let asset = Arc::clone(editor.construction.prepared_preview().unwrap().1);
        let bytes = fs::read(&file).unwrap();
        fs::remove_file(&file).unwrap();
        ui::click(&ctx, &mut editor, "Place");
        assert!(editor.error.is_none(), "{:?}", editor.error);
        assert_eq!(editor.editing_in_room(), robot);
        editor.resolved.as_ref().unwrap().require_valid().unwrap();
        if robot {
            ui::click(&ctx, &mut editor, "Return to room");
        }
        let graph = editor.graph.as_ref().unwrap();
        assert_eq!(graph.bodies.len(), 1);
        let body = graph.bodies.values().next().unwrap();
        assert_eq!(body.address.scope.len(), if robot { 2 } else { 1 });
        let key = assets::key(&body.source, &body.solid.geometry).unwrap();
        assert!(key.path.starts_with(body.source.parent().unwrap()));
        assert_eq!(fs::read(&key.path).unwrap(), bytes);
        assert!(
            !editor.assets.is_loading(),
            "the worker already decoded these bytes"
        );
        assert!(Arc::ptr_eq(&editor.assets.ready[&key], &asset));
        let after = editor.document().unwrap().digest();
        ui::click(&ctx, &mut editor, "Undo");
        assert_eq!(editor.document().unwrap().digest(), initial);
        assert!(editor.graph.as_ref().unwrap().bodies.is_empty());
        ui::click(&ctx, &mut editor, "Redo");
        assert_eq!(editor.document().unwrap().digest(), after);
        editor.session.as_mut().unwrap().save().unwrap();
        let mut reopened = DocumentSession::open(entry).unwrap();
        let view = reopened.resolve().unwrap();
        assert_eq!(view.root().digest(), after);
        let capture = crate::run::Prepared::capture_saved(
            view,
            crate::run::Purpose::Manual,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        let mut sim =
            crate::run::Simulation::new(capture, phoxal::model::identity::RunGeneration::INITIAL)
                .unwrap();
        sim.step().unwrap();
    }
}

#[test]
fn the_room_mesh_toolbar_replaces_unavailable_commands_and_scales_to_the_viewport() {
    let (_folder, file, ctx, mut editor) = fixture();
    prepare(&ctx, &mut editor, &file);
    for size in [
        egui::vec2(1024., 640.),
        egui::vec2(1280., 720.),
        egui::vec2(1440., 932.),
        egui::vec2(3840., 2160.),
    ] {
        for _ in 0..4 {
            ui::frame_size(&ctx, &mut editor, vec![], size);
        }
        let targets = ui::frame_bounds(&ctx, &mut editor, vec![], size)
            .into_iter()
            .collect::<std::collections::BTreeMap<_, _>>();
        assert!(!targets.contains_key("Add to room") && !targets.contains_key("Measure"));
        let mut edge = editor.canvas.left();
        for action in [
            "Chassis",
            "Object",
            "Height above floor",
            "On floor",
            "Cancel",
            "Place",
        ] {
            let rect = targets[action];
            assert!(
                rect.left() >= edge
                    && rect.right() <= size.x
                    && rect.bottom() <= editor.canvas.top(),
                "{action}: {rect:?} on {size:?} after {edge:?}"
            );
            edge = rect.right();
        }
        let mass = targets["Total mass in grams"];
        assert!(
            mass.left() >= 0. && mass.bottom() <= size.y && mass.right() <= editor.canvas.left(),
            "{mass:?}"
        );
    }
}

#[test]
fn an_open_import_explains_the_hull_and_needs_an_explicit_choice_before_placement() {
    use crate::source::{Collider, MassProperties};
    let (_folder, file, ctx, mut editor) = fixture();
    let mut bytes = fs::read(&file).unwrap();
    let indices = br#""count":36"#;
    let end = bytes
        .windows(indices.len())
        .position(|v| v == indices)
        .unwrap()
        + indices.len();
    bytes[end - 1] = b'3';
    fs::write(&file, bytes).unwrap();
    let original = editor.document().unwrap().digest();
    prepare(&ctx, &mut editor, &file);
    assert_eq!(
        editor.construction.placing.as_ref().unwrap().collider,
        Collider::Convex
    );
    super::super::accept_placement(&mut editor);
    assert_eq!(editor.document().unwrap().digest(), original);
    assert!(editor.construction.placing.is_some());
    ui::click(&ctx, &mut editor, "Use convex hull");
    let ready = &editor.construction.placing.as_ref().unwrap().mass;
    assert!(matches!(ready, MassProperties::Manual { .. }) && ready.is_valid());
    ui::click(&ctx, &mut editor, "Object");
    ui::click(&ctx, &mut editor, "Place");
    assert!(editor.error.is_none(), "{:?}", editor.error);
    let solid = &editor
        .graph
        .as_ref()
        .unwrap()
        .bodies
        .values()
        .next()
        .unwrap()
        .solid;
    assert_eq!(solid.collider, Collider::Convex);
    assert!(matches!(solid.mass, MassProperties::Manual { .. }) && solid.mass.is_valid());
    editor.session.as_mut().unwrap().save().unwrap();
    let resolved = editor.session.as_mut().unwrap().resolve().unwrap();
    let capture = crate::run::Prepared::capture_saved(
        resolved,
        crate::run::Purpose::Manual,
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    crate::run::Simulation::new(capture, phoxal::model::identity::RunGeneration::INITIAL)
        .unwrap()
        .step()
        .unwrap();
}

#[test]
fn a_menu_import_keeps_the_clicked_location_and_scales_inertia_with_a_measured_mass() {
    use crate::{mechanics, source::MassProperties};
    let (_folder, file, ctx, mut editor) = fixture();
    let mut destination = target(&editor).unwrap();
    let anchor = [0.35, -0.75];
    destination.anchor = Some(anchor);
    start(&mut editor, destination, file).unwrap();
    wait(&ctx, &mut editor, |e| !e.construction.import.active());
    let initial = editor.construction.placing.as_ref().unwrap();
    let asset = editor.construction.prepared_preview().unwrap().1.clone();
    let (baseline, _) =
        mechanics::mass(initial, &mechanics::SolidMaterials::default(), Some(&asset)).unwrap();
    let point = ui::frame(&ctx, &mut editor, vec![])["Total mass in grams"];
    let change = |editor: &mut Editor, point| {
        let end = point + egui::vec2(28., 0.);
        for (pos, pressed) in [(point, Some(true)), (end, None), (end, Some(false))] {
            let mut events = vec![egui::Event::PointerMoved(pos)];
            if let Some(pressed) = pressed {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                });
            }
            ui::frame(&ctx, editor, events);
        }
    };
    change(&mut editor, point);
    assert!(matches!(
        editor.construction.placing.as_ref().unwrap().mass,
        MassProperties::Manual { .. }
    ));
    ui::click(&ctx, &mut editor, "Reset to estimate");
    assert_eq!(
        editor.construction.placing.as_ref().unwrap().mass,
        MassProperties::Derived
    );
    change(&mut editor, point);
    let at = editor.canvas.center() + egui::vec2(-45., 58.);
    ui::frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(at)]);
    ui::click(&ctx, &mut editor, "Object");
    ui::click(&ctx, &mut editor, "Place");
    let body = editor
        .graph
        .as_ref()
        .unwrap()
        .bodies
        .values()
        .next()
        .unwrap();
    let (result, _) = mechanics::mass(&body.solid, &body.materials, Some(&asset)).unwrap();
    assert!(result.mass() > baseline.mass());
    let mut expected = baseline;
    expected.set_mass(result.mass(), true);
    assert!((expected.local_com - result.local_com).length() < 1e-8);
    assert!(
        expected
            .reconstruct_inertia_matrix()
            .abs_diff_eq(result.reconstruct_inertia_matrix(), 1e-8)
    );
    let pose = editor.document().unwrap().definition().children()[0].pose;
    assert_eq!(pose.position[..2], anchor);
}

#[test]
fn replacing_a_mesh_with_equal_length_and_time_invalidates_a_prepared_preview() {
    let (_folder, file, ctx, mut editor) = fixture();
    prepare(&ctx, &mut editor, &file);
    ui::click(&ctx, &mut editor, "Object");
    ui::click(&ctx, &mut editor, "Place");
    let (key, asset) = editor.assets.ready.first_key_value().unwrap();
    let mut preview = assets::Preview::default();
    let stamp = crate::file_io::FileStamp::read(&key.path).unwrap();
    preview.reuse_verified([(key, &stamp, asset)]);
    let modified = fs::metadata(&key.path).unwrap().modified().unwrap();
    let replacement = file.with_extension("replacement");
    fs::write(&replacement, vec![0; asset.source.len()]).unwrap();
    fs::File::options()
        .write(true)
        .open(&replacement)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    fs::rename(replacement, &key.path).unwrap();
    let root = editor.resolved.as_ref().unwrap();
    for cache in [&mut preview, &mut editor.assets] {
        assert!(cache.refresh(root));
        assert!(cache.ready.is_empty());
        let limit = Instant::now() + Duration::from_secs(5);
        while !cache.poll() {
            assert!(Instant::now() < limit);
            std::thread::yield_now();
        }
        assert!(!cache.errors.is_empty());
        assert!(cache.ready.is_empty());
    }
}

#[test]
fn a_drop_in_an_integrated_component_stays_a_single_solid() {
    let (dir, mut editor) = super::tests::component();
    let file = dir.path().join("Bracket.GLB");
    fs::write(
        &file,
        include_bytes!("../../../../tests/fixtures/workbench/imported/assets/cube.glb"),
    )
    .unwrap();
    let ctx = ui::context();
    ui::frame(&ctx, &mut editor, vec![]);
    let before = editor.document().unwrap().digest();
    prepare(&ctx, &mut editor, &file);
    assert_eq!(super::super::pending_import_label(&editor), Some("Bracket"));
    assert!(editor.construction.room_part.is_none());
    ui::click(&ctx, &mut editor, "Place");
    assert_ne!(before, editor.document().unwrap().digest());
    assert_eq!(editor.graph.as_ref().unwrap().bodies.len(), 1);
    assert!(
        editor
            .document()
            .unwrap()
            .definition()
            .children()
            .is_empty()
    );
}

fn wait(ctx: &egui::Context, editor: &mut Editor, done: impl Fn(&Editor) -> bool) {
    let end = Instant::now() + Duration::from_secs(8);
    while !done(editor) {
        assert!(
            Instant::now() < end && editor.error.is_none(),
            "waiting for a mesh preview: {:?}",
            editor.error
        );
        std::thread::sleep(Duration::from_millis(4));
        editor.poll();
        assert!(
            editor.run.error.is_none() && editor.run.state.error.is_none(),
            "{:?} {:?}",
            editor.run.error,
            editor.run.state.error
        );
        ui::frame(ctx, editor, vec![]);
    }
}

#[test]
fn the_camera_base_lands_on_the_clicked_mesh_triangle_and_the_robot_stays_editable() {
    use crate::assembly_ui;
    use bevy::math::{DQuat, DVec3};
    let (_folder, file, ctx, mut editor) = fixture();
    ui::click(&ctx, &mut editor, "Start empty");
    let entry = editor.session.as_ref().unwrap().entry.clone();
    prepare(&ctx, &mut editor, &file);
    ui::click(&ctx, &mut editor, "Place");
    assert!(editor.editing_in_room(), "{:?}", editor.error);
    editor.resolved.as_ref().unwrap().require_valid().unwrap();
    wait(&ctx, &mut editor, |e| !e.assets.is_loading());
    crate::viewport::fit_all(&mut editor);
    let controls = ui::frame(&ctx, &mut editor, vec![]);
    assert!(
        controls.contains_key("Fit D435 camera"),
        "{:?}",
        controls.keys()
    );
    let at = editor.canvas.center() + egui::vec2(34., -16.);
    let hit = crate::viewport::surface(&editor, at).unwrap();
    let contact = DVec3::from_array(hit.position);
    let n = DVec3::from_array(hit.normal);
    for pressed in [true, false] {
        ui::frame(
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
        );
    }
    ui::click(&ctx, &mut editor, "Fit D435 here");
    wait(&ctx, &mut editor, |e| {
        assembly_ui::tentative_pose(e).is_some()
    });
    let pose = assembly_ui::tentative_pose(&editor).unwrap();
    let outward = DQuat::from_array(pose.rotation) * DVec3::Z;
    assert!(outward.distance(n) < 1e-6);
    let seat = DVec3::from_array(pose.position) - outward * 0.0125;
    assert!(contact.distance(seat) < 1e-6, "{seat:?} != {contact:?}");
    let controls = ui::frame(&ctx, &mut editor, vec![]);
    assert!(controls.contains_key("Fit to mesh"));
    ui::click(&ctx, &mut editor, "Top");
    let top = assembly_ui::tentative_pose(&editor).unwrap();
    assert!(top.position[0].abs() < 1e-6 && top.position[1].abs() < 1e-6);
    assert!(top.position[2] > 0.0125);
    ui::click(&ctx, &mut editor, "Place Component");
    wait(&ctx, &mut editor, |e| !assembly_ui::tentative_active(e));
    assert_eq!(
        editor.document().unwrap().definition().attachments().len(),
        1
    );
    ui::click(&ctx, &mut editor, "Return to room");
    assert_eq!(editor.active.as_ref(), Some(&entry));
    ui::click(&ctx, &mut editor, "Play");
    wait(&ctx, &mut editor, |e| {
        e.run.state.mode == crate::run::Mode::Running
            && !e.run.preparing
            && e.run
                .state
                .observation
                .as_ref()
                .is_some_and(|o| o.time_ns > 200_000_000)
    });
    let controls = ui::frame(&ctx, &mut editor, vec![]);
    assert!(controls.contains_key("Open camera"));
    ui::click(&ctx, &mut editor, "Stop");
}

#[test]
fn cancel_restores_automatic_framing_but_keeps_deliberate_navigation() {
    let (_folder, file, ctx, mut editor) = fixture();
    editor.view.distance = 6.4;
    let before = editor.view.clone();
    prepare(&ctx, &mut editor, &file);
    assert!(editor.view != before);
    super::super::cancel_placement(&mut editor);
    assert!(
        editor.view == before,
        "cancelling the preview should restore the empty room"
    );

    prepare(&ctx, &mut editor, &file);
    editor.view.pitch += 0.21;
    let navigated = editor.view.clone();
    super::super::cancel(&mut editor);
    assert!(editor.view == navigated);
}

#[test]
fn dropping_another_file_cannot_replace_the_active_preview() {
    let (_folder, file, ctx, mut editor) = fixture();
    let before = editor.document().unwrap().digest();
    prepare(&ctx, &mut editor, &file);
    let original = editor.construction.placing.as_ref().unwrap().clone();
    drop_files(&ctx, &mut editor, &[&file]);
    assert!(editor.error.take().is_some());
    assert_eq!(editor.construction.placing.as_ref(), Some(&original));
    assert!(!editor.construction.import.active());
    assert_eq!(editor.document().unwrap().digest(), before);
}

#[test]
fn multiple_files_wrong_types_and_invalid_data_never_add_a_part() {
    for which in 0..3 {
        let (_folder, file, ctx, mut editor) = fixture();
        let before = editor.document().unwrap().digest();
        match which {
            0 => drop_files(&ctx, &mut editor, &[&file, &file]),
            1 => drop_files(&ctx, &mut editor, &[&file.with_extension("xml")]),
            _ => {
                fs::write(&file, b"broken mesh").unwrap();
                prepare(&ctx, &mut editor, &file);
            }
        }
        assert!(editor.error.is_some(), "case {which}");
        assert!(!editor.construction.import.active());
        assert!(editor.construction.placing.is_none());
        assert_eq!(editor.document().unwrap().digest(), before);
    }
}
