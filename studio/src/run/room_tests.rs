//! A saved setup is sufficient for direct control, including when a design is reused.
use super::{
    Address, BTreeMap, Prepared, Purpose, RunGeneration, Simulation,
    capture::Sources,
    live_inspector::{Direct, Lease},
    testing::{starter, two_rovers},
};
use crate::{documents::DocumentSession, powered::HostMode, resolution, run_observation::camera};
use phoxal::physical::Validity;
use std::{
    fs,
    path::Path,
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

fn desktop(entry: &Path) -> Arc<Prepared> {
    let source = Sources::from_session(DocumentSession::open(entry).unwrap()).unwrap();
    Prepared::capture_world(
        source,
        &AtomicBool::new(false),
        None,
        HostMode::LinuxVm,
        Purpose::Manual,
        |stage| assert!(matches!(stage, super::PreparationStage::Geometry)),
    )
    .unwrap()
}

fn step_to_image(prepared: Arc<Prepared>) -> (super::Observation, Vec<u8>) {
    let sensor = "rover/camera/hardware/rgb".parse().unwrap();
    let mut sim = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    for _ in 0..350 {
        sim.step().unwrap();
    }
    let obs = sim.observation();
    let (_, png) = camera::capture(&obs, &sensor).unwrap();
    (obs, png)
}

/// Compare a physical feature in two sensor samples, independently of the
/// viewport's perspective and the PNG encoder.
fn crate_column(observation: &super::Observation) -> (u64, f64) {
    use phoxal::{driver::SampleValue, physical::CameraPixels};
    let address: Address = "rover/camera/hardware/rgb".parse().unwrap();
    let sample = &observation.powered.perception[&address];
    assert_eq!(sample.validity, Validity::Fresh);
    let Some(SampleValue::Camera(frame)) = &sample.value else {
        panic!("no onboard image")
    };
    let CameraPixels::Rgb(pixels) = &frame.pixels else {
        panic!("expected RGB")
    };
    let mut count = 0;
    let mut sum = 0;
    for (index, &[r, g, b]) in pixels.iter().enumerate() {
        if r > 90 && r > g.saturating_add(35) && g > b.saturating_add(15) {
            sum += index % usize::from(frame.width);
            count += 1;
        }
    }
    assert!(count >= 5, "crate visible in only {count} pixels");
    (sample.sampled_at_ns, sum as f64 / count as f64)
}

#[test]
fn desktop_and_detached_runs_see_the_same_room_and_a_moved_crate_changes_fresh_pixels() {
    let (_dir, entry) = starter();
    let ui = desktop(&entry);
    let cli = Prepared::capture_saved(
        resolution::resolve(&entry).unwrap(),
        Purpose::Manual,
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    assert_eq!(ui.configuration, cli.configuration);
    assert_eq!(ui.environment, cli.environment);
    assert_eq!(ui.subjects, cli.subjects);
    assert_eq!(ui.subjects.len(), 1);
    assert_eq!(ui.subjects[0].as_str(), "rover");
    assert!(ui.allows_direct() && cli.allows_direct());
    assert!(ui.powered.plan.execution.is_empty() && ui.powered.live_catalog.is_empty());
    let (a, frame) = step_to_image(ui);
    let (b, repeated) = step_to_image(cli);
    assert_eq!(a.time_ns, b.time_ns);
    assert_eq!(a.poses, b.poses);
    assert_eq!(a.coordinates, b.coordinates);
    assert_eq!(frame, repeated);
    let xml = fs::read_to_string(&entry).unwrap();
    fs::write(&entry, xml.replace("0.58 0.06", "0.58 -0.39")).unwrap();
    let (moved, other) = step_to_image(desktop(&entry));
    assert_eq!(a.time_ns, moved.time_ns);
    assert_ne!(frame, other);
    let (time, initial) = crate_column(&a);
    let (changed_time, after) = crate_column(&moved);
    assert_eq!(time, changed_time);
    assert_eq!(crate_column(&a), crate_column(&b));
    assert!(
        initial < 14. && after > 14. && after - initial > 3.,
        "orange columns {initial} to {after}"
    );
}

fn command(commands: BTreeMap<Address, Direct>) -> Lease {
    Lease {
        commands,
        until: Instant::now() + Duration::from_millis(150),
    }
}

#[test]
fn a_five_second_hold_is_continuous_and_the_encoders_and_chassis_respond() {
    let (_dir, entry) = starter();
    let prepared = desktop(&entry);
    let ticks = 5_000_000_000_u64.div_ceil(prepared.environment.step_ns);
    let mut sim = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    let body: Address = "rover/frame/chassis".parse().unwrap();
    let x = sim.observation().poses[&body].position[0];
    let commands = BTreeMap::from([
        ("rover/left/axle".parse().unwrap(), Direct::Velocity(1.4)),
        ("rover/right/axle".parse().unwrap(), Direct::Velocity(-1.4)),
    ]);
    for tick in 0..ticks {
        sim.lease(Some(command(commands.clone()))).unwrap();
        sim.step().unwrap();
        for (axis, request) in &commands {
            assert!(
                sim.actuation[axis].target.is_some(),
                "uncommanded {axis} at tick {tick}"
            );
            if tick > ticks / 5 && tick % 50 == 0 {
                let reading = &sim.powered.observation.encoders[axis];
                let Direct::Velocity(speed) = request else {
                    unreachable!()
                };
                assert_eq!(reading.validity, Validity::Fresh);
                assert!(
                    reading.value.unwrap().velocity * speed.signum() > 0.25,
                    "{axis} at tick {tick}"
                );
            }
        }
    }
    let moved = sim.observation().poses[&body].position[0] - x;
    assert!(moved > 0.3, "travelled {moved} m");
    sim.lease(None).unwrap();
    sim.step().unwrap();
    assert!(
        commands
            .keys()
            .all(|axis| sim.actuation[axis].target.is_none())
    );
}

#[test]
fn reused_robot_designs_keep_separate_motor_authority() {
    let (_dir, entry) = two_rovers();
    let prepared = desktop(&entry);
    assert_eq!(prepared.subjects.len(), 2);
    let mut sim = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
    let a: Address = "rover/left/axle".parse().unwrap();
    let b: Address = "second/right/axle".parse().unwrap();
    assert!(
        sim.lease(Some(command(BTreeMap::from([
            (a.clone(), Direct::Velocity(2.)),
            (b.clone(), Direct::Velocity(-2.)),
        ]))))
        .is_err()
    );
    assert!(sim.powered.direct.is_none());
    sim.lease(Some(command(BTreeMap::from([(
        b.clone(),
        Direct::Velocity(-2.),
    )]))))
    .unwrap();
    sim.step().unwrap();
    assert!(sim.actuation[&a].target.is_none() && sim.actuation[&b].target.is_some());
}

use crate::{app::Editor, ui_qualification as ui};
use bevy_egui::egui;

fn room() -> (tempfile::TempDir, egui::Context, Editor) {
    let dir = tempfile::tempdir().unwrap();
    let path = crate::setup::starter::instantiate(dir.path()).unwrap();
    let mut editor = Editor::testing(DocumentSession::open(&path).unwrap());
    let ctx = ui::context();
    for _ in 0..3 {
        ui::frame(&ctx, &mut editor, Vec::new());
    }
    (dir, ctx, editor)
}

#[test]
fn returning_to_the_room_from_wiring_restores_play_through_project_and_history() {
    let (_dir, ctx, mut editor) = room();
    let root = editor.active.clone().unwrap();
    let rover = phoxal::model::identity::InstanceId::new("rover").unwrap();
    crate::workbench::activity::open_occurrence(&mut editor, &rover).unwrap();
    ui::click(&ctx, &mut editor, "Wiring");
    ui::click(&ctx, &mut editor, "Show Project");
    let row = "First room, Project Scenario definition";
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ui::frame(&ctx, &mut editor, vec![]).contains_key(row) {
        assert!(Instant::now() < deadline, "Room did not load");
    }
    let check_room = |editor: &mut Editor| {
        let labels = ui::frame(&ctx, editor, vec![]);
        assert!(editor.occurrence.is_empty(), "{:?}", editor.error);
        assert_eq!(editor.active.as_ref(), Some(&root));
        assert!(labels.contains_key("Hold to drive") && labels.contains_key("Play"));
        assert!(!labels.contains_key("Wiring"));
        assert!(editor.run.state.prepared.is_none());
    };
    // Give the Project toggle its own click sequence in the synthetic clock.
    let settled = ctx.input(|input| input.time) + 0.65;
    while ctx.input(|input| input.time) < settled {
        ui::frame(&ctx, &mut editor, vec![]);
    }
    ui::click(&ctx, &mut editor, row);
    assert!(editor.editing_in_room());
    ui::click(&ctx, &mut editor, row);
    assert!(ctx.input(|input| {
        input
            .pointer
            .button_double_clicked(egui::PointerButton::Primary)
    }));
    check_room(&mut editor);
    ui::click(&ctx, &mut editor, "Back in navigation");
    let labels = ui::frame(&ctx, &mut editor, vec![]);
    assert_eq!(editor.occurrence, [rover]);
    assert!(labels.contains_key("System Host") && labels.contains_key("Return to room"));
    ui::click(&ctx, &mut editor, "Forward in navigation");
    check_room(&mut editor);
    ui::click(&ctx, &mut editor, "Back in navigation");
    ui::click(&ctx, &mut editor, row);
    let hint = "Double-click the room in Project to return.";
    assert!(ui::frame(&ctx, &mut editor, vec![]).contains_key(hint));
    ui::click(&ctx, &mut editor, "Return to room");
    check_room(&mut editor);
    assert!(!ui::frame(&ctx, &mut editor, vec![]).contains_key("Current document"));
    ui::click(&ctx, &mut editor, "Back in navigation");
    assert!(editor.back());
    check_room(&mut editor);
}

fn pointer(pos: egui::Pos2, pressed: bool) -> Vec<egui::Event> {
    vec![
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        },
    ]
}

fn crate_pose(editor: &Editor) -> crate::source::Pose {
    editor
        .document()
        .unwrap()
        .definition()
        .children()
        .iter()
        .find(|c| c.id.as_str() == "crate")
        .unwrap()
        .pose
}

fn crate_point(editor: &Editor) -> egui::Pos2 {
    let point = crate::workbench::spatial::project(
        editor,
        bevy::math::DVec3::from_array(crate_pose(editor).position),
    )
    .unwrap();
    assert_eq!(
        crate::viewport::pick(editor, point).unwrap().as_str(),
        "crate"
    );
    point
}

#[test]
fn dragging_the_crate_on_the_floor_previews_then_commits_one_undo_without_opening_a_panel() {
    let (_dir, ctx, mut editor) = room();
    let before = crate_pose(&editor);
    let initial = editor.document().unwrap().digest();
    let start = crate_point(&editor);
    let end = start + egui::vec2(-102., -25.);
    ui::frame(&ctx, &mut editor, pointer(start, true));
    assert!(!crate::workbench::spatial::dragging(&editor));
    for n in 1..=4 {
        let at = start.lerp(end, n as f32 * 0.25);
        ui::frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(at)]);
        assert!(
            crate::workbench::spatial::dragging(&editor),
            "drag {n}: {:?}",
            editor.error
        );
        assert!(crate::workbench::spatial::preview_graph(&editor).is_some());
        assert_eq!(editor.document().unwrap().digest(), initial);
    }
    ui::frame(&ctx, &mut editor, pointer(end, false));
    assert!(!crate::workbench::spatial::dragging(&editor));
    let after = crate_pose(&editor);
    assert!((after.position[0] - before.position[0]).abs() > 0.01);
    assert_eq!(after.position[2], before.position[2]);
    assert_eq!(after.rotation, before.rotation);
    assert_eq!(editor.selected().unwrap().as_str(), "crate");
    assert_eq!(
        crate::viewport::pick(&editor, end).unwrap().as_str(),
        "crate"
    );
    let controls = ui::frame(&ctx, &mut editor, vec![]);
    assert!(!controls.contains_key("Name in room"));
    ui::click(&ctx, &mut editor, "Undo");
    assert_eq!(editor.document().unwrap().digest(), initial);
    assert!(!ui::frame(&ctx, &mut editor, vec![]).contains_key("Name in room"));
    ui::click(&ctx, &mut editor, "Redo");
    assert_eq!(crate_pose(&editor), after);
    assert!(!ui::frame(&ctx, &mut editor, vec![]).contains_key("Name in room"));
}

#[test]
fn the_selected_crate_has_mouse_controls_for_height_rotation_copy_and_precision() {
    let (_dir, ctx, mut editor) = room();
    let before = crate_pose(&editor);
    let at = crate_point(&editor);
    for pressed in [true, false] {
        ui::frame(&ctx, &mut editor, pointer(at, pressed));
    }
    for (name, delta) in [
        ("Lift", egui::vec2(0., -37.)),
        ("Turn", egui::vec2(45., 0.)),
    ] {
        let controls = ui::frame(&ctx, &mut editor, vec![]);
        assert!(!controls.contains_key("Name in room"));
        let start = *controls
            .get(name)
            .unwrap_or_else(|| panic!("{name} missing: {:?}", controls.keys()));
        assert!(editor.canvas.contains(start));
        let end = start + delta;
        let old = crate_pose(&editor);
        ui::frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(start)]);
        ui::frame(&ctx, &mut editor, pointer(start, true));
        ui::frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(end)]);
        assert!(
            crate::workbench::spatial::dragging(&editor),
            "missing {name} drag {:?}",
            editor.error
        );
        assert_eq!(crate_pose(&editor), old);
        ui::frame(&ctx, &mut editor, pointer(end, false));
        let pose = crate_pose(&editor);
        assert!(!crate::workbench::spatial::dragging(&editor));
        if name == "Lift" {
            assert!(pose.position[2] > before.position[2]);
            assert_eq!(pose.rotation, before.rotation);
        } else {
            assert!(
                (pose.rotation[2] - (std::f64::consts::FRAC_PI_8).sin()).abs() < 1e-6,
                "{pose:?}"
            );
            assert_eq!(pose.position[2], old.position[2]);
        }
    }
    let raised = crate_pose(&editor);
    ui::click(&ctx, &mut editor, "Duplicate selection");
    assert!(editor.error.is_none(), "{:?}", editor.error);
    let children = editor.document().unwrap();
    let children = children.definition().children();
    assert_eq!(children.len(), 3);
    let copy = &children[2];
    assert_ne!(copy.id, children[1].id);
    assert_eq!(copy.expected_uid, children[1].expected_uid);
    assert!((copy.pose.position[0] - raised.position[0]).abs() > 0.3);
    assert_eq!(copy.pose.position[2], raised.position[2]);
    assert_eq!(copy.pose.rotation, raised.rotation);
    assert_eq!(editor.selected().unwrap().as_str(), copy.id.as_str());
    ui::click(&ctx, &mut editor, "Exact placement");
    assert!(crate::workbench::spatial::move_task_active(&editor));
    ui::click(&ctx, &mut editor, "Cancel");
    ui::click(&ctx, &mut editor, "Undo");
    assert_eq!(editor.document().unwrap().definition().children().len(), 2);
    assert_eq!(crate_pose(&editor), raised);
}

fn right_click(ctx: &egui::Context, editor: &mut Editor, at: egui::Pos2) {
    for pressed in [true, false] {
        ui::frame(
            ctx,
            editor,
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
}

#[test]
fn the_room_list_tracks_the_actual_equipment_and_follows_duplication_and_undo() {
    let (_dir, ctx, mut editor) = room();
    let first = crate::run_ui::room_objects(&mut editor);
    assert_eq!(first.len(), 2);
    assert_eq!(first[0].name, "Rover");
    assert_eq!(first[0].summary, "2 actuators · Camera");
    assert_eq!(first[1].name, "Orange crate");
    assert_eq!(first[1].summary, "3 solids");
    assert!(Arc::ptr_eq(
        &first,
        &crate::run_ui::room_objects(&mut editor)
    ));
    let at = crate_point(&editor);
    right_click(&ctx, &mut editor, at);
    ui::click(&ctx, &mut editor, "Duplicate");
    let second = crate::run_ui::room_objects(&mut editor);
    assert_eq!(second.len(), 3);
    assert_eq!(second[1].summary, second[2].summary);
    assert_ne!(second[1].id, second[2].id);
    ui::click(&ctx, &mut editor, "Undo");
    let restored = crate::run_ui::room_objects(&mut editor);
    assert_eq!(restored.len(), 2);
    assert_eq!(restored[1].name, first[1].name);
}

#[test]
fn returning_to_a_new_single_robot_frames_it_without_disturbing_an_existing_room() {
    for clean in [true, false] {
        let (_dir, ctx, mut editor) = room();
        if clean {
            ui::click(&ctx, &mut editor, "Start empty");
        }
        for _ in 0..3 {
            ui::frame_size(&ctx, &mut editor, vec![], egui::vec2(1280., 720.));
        }
        let view = editor.view.clone();
        let at = editor.canvas.center_top() + egui::vec2(100., 140.);
        let xy =
            crate::construction::point_on_grid(&editor, at, 0., egui::Modifiers::NONE).unwrap();
        crate::scene_ui::RoomPart::Chassis
            .place_at(&mut editor, xy)
            .unwrap();
        assert!(editor.editing_in_room());
        ui::click(&ctx, &mut editor, "Return to room");
        for _ in 0..3 {
            ui::frame_size(&ctx, &mut editor, vec![], egui::vec2(1280., 720.));
        }
        let buttons = ui::frame_size(&ctx, &mut editor, vec![], egui::vec2(1280., 720.));
        assert!(!buttons.contains_key("Close object editor"));
        assert!(editor.canvas.width() > 900., "{}", editor.canvas.width());
        if clean {
            let body = &crate::viewport::bodies(&editor)[0];
            let rect = crate::viewport::projected_bounds(&editor, body).unwrap();
            assert!(editor.canvas.contains_rect(rect));
            assert!(
                rect.width() > editor.canvas.width() * 0.22,
                "{rect:?} {:?}",
                editor.canvas
            );
        } else {
            assert!(
                view == editor.view,
                "do not refocus after adding another object"
            );
        }
    }
}

#[test]
fn right_clicking_a_chassis_face_can_preview_devices_without_the_browser() {
    let (_dir, ctx, mut editor) = room();
    ui::click(&ctx, &mut editor, "Start empty");
    ui::click(&ctx, &mut editor, "Build a robot");
    crate::construction::accept_placement(&mut editor);
    ui::click(&ctx, &mut editor, "Hide Browser");
    for _ in 0..3 {
        ui::frame(&ctx, &mut editor, vec![]);
    }
    let before = editor.document().unwrap().digest();
    let at = editor.canvas.center();
    right_click(&ctx, &mut editor, at);
    let menu = ui::frame(&ctx, &mut editor, vec![]);
    assert!(menu.contains_key("Fit D435 here"), "{:?}", menu.keys());
    assert!(menu.contains_key("Fit DDSM115 here"));
    ui::click(&ctx, &mut editor, "Fit D435 here");
    assert!(crate::assembly_ui::tentative_active(&editor));
    assert!(editor.library.is_none());
    assert_eq!(editor.document().unwrap().digest(), before);
    ui::click(&ctx, &mut editor, "Cancel");
    assert!(!crate::assembly_ui::tentative_active(&editor));
}

#[test]
fn right_clicking_in_a_component_sizes_the_shape_at_the_clicked_location() {
    let (dir, ctx, _) = room();
    let source = dir.path().join("part.xml");
    std::fs::write(
        &source,
        r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Beam"/>"#,
    )
    .unwrap();
    let mut editor = Editor::testing(DocumentSession::open(source).unwrap());
    for _ in 0..3 {
        ui::frame(&ctx, &mut editor, vec![]);
    }
    let original = editor.document().unwrap().digest();
    let at = editor.canvas.center() + egui::vec2(165., 87.);
    let xy = crate::construction::point_on_grid(&editor, at, 0., egui::Modifiers::NONE).unwrap();
    right_click(&ctx, &mut editor, at);
    let menu = ui::frame(&ctx, &mut editor, vec![]);
    assert!(menu.contains_key("Cylinder"), "{:?}", menu.keys());
    assert!(menu.contains_key("Import GLB…"));
    ui::click(&ctx, &mut editor, "Cylinder");
    let tools = ui::frame(&ctx, &mut editor, vec![]);
    assert!(tools.contains_key("Create Cylinder"), "{:?}", tools.keys());
    let cylinder = editor.construction.placing.as_ref().unwrap();
    assert!(matches!(
        cylinder.geometry,
        crate::source::Geometry::Cylinder { .. }
    ));
    for (a, b) in cylinder.pose.position.iter().zip(xy) {
        assert!(
            (a - b).abs() < 1e-6,
            "{:?} vs {xy:?}",
            cylinder.pose.position
        );
    }
    assert_eq!(editor.document().unwrap().digest(), original);
    ui::click(&ctx, &mut editor, "Create Cylinder");
    assert_ne!(editor.document().unwrap().digest(), original);
    ui::click(&ctx, &mut editor, "Undo");
    assert_eq!(editor.document().unwrap().digest(), original);
}

#[test]
fn right_clicking_a_part_in_design_opens_just_its_menu() {
    let (_dir, ctx, mut editor) = room();
    let rover = phoxal::model::identity::InstanceId::new("rover").unwrap();
    crate::workbench::activity::open_occurrence(&mut editor, &rover).unwrap();
    for _ in 0..3 {
        ui::frame(&ctx, &mut editor, vec![]);
    }
    let at = editor.canvas.center();
    let part = crate::viewport::pick(&editor, at).unwrap();
    right_click(&ctx, &mut editor, at);
    let labels = ui::frame(&ctx, &mut editor, vec![]);
    assert_eq!(editor.selected(), Some(&part));
    assert!(labels.contains_key("Duplicate"), "{:?}", labels.keys());
    assert!(!labels.contains_key("Close object editor"));
    ui::click(&ctx, &mut editor, "Instance properties…");
    assert!(ui::frame(&ctx, &mut editor, vec![]).contains_key("Close object editor"));
}

#[test]
fn box_placement_matches_the_users_grid_and_preserves_a_free_drop() {
    use bevy::math::DVec3;
    let (_dir, ctx, mut editor) = room();
    editor.preferences.translation_snap = 0.075;
    let at = editor.canvas.center() + egui::vec2(-52.25, -141.75);
    let xy = |editor: &Editor| {
        let [x, y, _] = editor.construction.placing.as_ref().unwrap().pose.position;
        [x, y]
    };
    ui::click(&ctx, &mut editor, "Add a box");
    ui::frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(at)]);
    let [x, y] = xy(&editor);
    let projected = crate::workbench::spatial::project(&editor, DVec3::new(x, y, 0.5)).unwrap();
    assert!(
        at.distance(projected) < 0.001,
        "free placement snapped at {projected:?} instead of {at:?}"
    );
    ui::click(&ctx, &mut editor, "Cancel");
    ui::click(&ctx, &mut editor, "Snap movement");
    ui::click(&ctx, &mut editor, "Add a box");
    ui::frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(at)]);
    let expected = [x, y].map(|v| (v / 0.075).round() * 0.075);
    assert_eq!(xy(&editor), expected);
    for pressed in [true, false] {
        ui::frame(&ctx, &mut editor, pointer(at, pressed));
    }
    let position = editor
        .document()
        .unwrap()
        .definition()
        .children()
        .last()
        .unwrap()
        .pose
        .position;
    assert_eq!(&position[..2], &expected);
}

#[test]
fn a_box_preview_can_be_lowered_raised_cancelled_and_placed_entirely_by_mouse() {
    let (_dir, ctx, mut editor) = room();
    let original = editor.document().unwrap().digest();
    let at = editor.canvas.center() + egui::vec2(-52., -141.);
    ui::click(&ctx, &mut editor, "Add a box");
    let preview = |editor: &Editor| editor.construction.placing.as_ref().unwrap().pose.position[2];
    assert_eq!(preview(&editor), 0.50);
    ui::click(&ctx, &mut editor, "On floor");
    assert_eq!(preview(&editor), 0.12);
    let controls = ui::frame(&ctx, &mut editor, vec![]);
    let gap = controls["Height above floor"];
    ui::frame(&ctx, &mut editor, pointer(gap, true));
    ui::frame(
        &ctx,
        &mut editor,
        vec![egui::Event::PointerMoved(gap + egui::vec2(60., 0.))],
    );
    ui::frame(&ctx, &mut editor, pointer(gap + egui::vec2(60., 0.), false));
    assert!(preview(&editor) > 0.12);
    ui::click(&ctx, &mut editor, "Cancel");
    assert!(editor.construction.placing.is_none());
    assert_eq!(editor.document().unwrap().digest(), original);
    ui::click(&ctx, &mut editor, "Add a box");
    right_click(&ctx, &mut editor, at);
    assert!(editor.construction.placing.is_none());
    assert!(!egui::Popup::is_any_open(&ctx));
    assert_eq!(editor.document().unwrap().digest(), original);
    ui::click(&ctx, &mut editor, "Add a box");
    ui::click(&ctx, &mut editor, "On floor");
    for pressed in [true, false] {
        ui::frame(&ctx, &mut editor, pointer(at, pressed));
    }
    let labels = ui::frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("Lift") && !labels.contains_key("Close object editor"));
    let doc = editor.document().unwrap();
    let parts = doc.definition().children();
    assert_eq!(parts.len(), 3);
    assert_eq!(parts[2].pose.position[2], 0.12);
    ui::click(&ctx, &mut editor, "Undo");
    assert_eq!(editor.document().unwrap().digest(), original);
}

#[test]
fn right_clicking_the_floor_places_the_chosen_part_at_the_original_click_with_one_undo() {
    for (name, z) in [("Place box here", 0.12), ("Build robot here", 0.09)] {
        let (_dir, ctx, mut editor) = room();
        let original = editor.document().unwrap().digest();
        let at = editor.canvas.center() + egui::vec2(-52., -141.);
        assert!(crate::viewport::pick(&editor, at).is_none());
        let [x, y] =
            crate::construction::point_on_grid(&editor, at, 0., egui::Modifiers::NONE).unwrap();
        right_click(&ctx, &mut editor, at);
        let menu = ui::frame(&ctx, &mut editor, vec![]);
        assert!(menu.contains_key("Import GLB here…"));
        assert!(menu.contains_key(name), "{name}: {:?}", menu.keys());
        assert_eq!(editor.document().unwrap().digest(), original);
        ui::click(&ctx, &mut editor, name);
        assert!(editor.error.is_none(), "{:?}", editor.error);
        let root = editor.session.as_ref().unwrap().root();
        let parts = root.definition().children();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[2].pose.position, [x, y, z]);
        if name == "Build robot here" {
            assert!(editor.editing_in_room());
            ui::click(&ctx, &mut editor, "Return to room");
        } else {
            let buttons = ui::frame(&ctx, &mut editor, vec![]);
            assert!(!buttons.contains_key("Close object editor"));
        }
        ui::click(&ctx, &mut editor, "Undo");
        assert_eq!(editor.document().unwrap().digest(), original);
    }
}

#[test]
fn waiting_before_dragging_is_safe_and_motionless_previews_are_reused() {
    let (_dir, ctx, mut editor) = room();
    let before = crate_pose(&editor);
    let at = crate_point(&editor);
    mouse_button(&ctx, &mut editor, at, true);
    let start = ctx.input(|i| i.time);
    while ctx.input(|i| i.time) - start < 1.0 {
        ui::frame(&ctx, &mut editor, vec![]);
    }
    assert_eq!(crate_pose(&editor), before);
    assert!(!crate::workbench::spatial::dragging(&editor));
    let end = at - egui::vec2(80., 16.);
    ui::frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(end)]);
    assert!(crate::workbench::spatial::dragging(&editor));
    let revision = editor.revision;
    for _ in 0..10 {
        ui::frame(&ctx, &mut editor, vec![]);
    }
    assert_eq!(editor.revision, revision);
    let off = editor.canvas.left_top() - egui::vec2(20., 3.);
    ui::frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(off)]);
    ui::frame(&ctx, &mut editor, pointer(off, false));
    assert_eq!(crate_pose(&editor), before);
    assert!(!crate::workbench::spatial::dragging(&editor));
}

#[test]
fn a_primary_click_an_interruption_or_a_cancelled_drag_never_moves_the_crate() {
    for cancel in [
        None,
        Some(egui::Event::PointerGone),
        Some(egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }),
    ] {
        let (_dir, ctx, mut editor) = room();
        let initial = editor.document().unwrap().digest();
        let start = crate_point(&editor);
        ui::frame(&ctx, &mut editor, pointer(start, true));
        let mut end = start + egui::vec2(1., 0.);
        if let Some(cancel) = cancel {
            end = start - egui::vec2(90., 30.);
            ui::frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(end)]);
            assert!(crate::workbench::spatial::dragging(&editor));
            ui::frame(&ctx, &mut editor, vec![cancel]);
        }
        ui::frame(&ctx, &mut editor, pointer(end, false));
        assert_eq!(editor.document().unwrap().digest(), initial);
        assert!(!crate::workbench::spatial::dragging(&editor));
        assert!(crate::workbench::spatial::preview_graph(&editor).is_none());
    }
}

fn hold_drive(ctx: &egui::Context, editor: &mut Editor) -> egui::Pos2 {
    let at = ui::frame(ctx, editor, vec![])["Hold to drive"];
    ui::frame(ctx, editor, vec![egui::Event::PointerMoved(at)]);
    ui::frame(ctx, editor, pointer(at, true));
    assert!(
        editor.run.input.is_some() && editor.run.preparing,
        "{:?}",
        editor.error
    );
    at
}

fn next(ctx: &egui::Context, editor: &mut Editor, deadline: Instant) {
    std::thread::sleep(Duration::from_millis(8));
    editor.poll();
    ui::frame(ctx, editor, Vec::new());
    assert!(
        Instant::now() < deadline
            && editor.error.is_none()
            && editor.run.error.is_none()
            && editor.run.state.error.is_none(),
        "{:?} {:?} {:?} {:?}",
        editor.run.state.mode,
        editor.error,
        editor.run.error,
        editor.run.state.error
    );
}

#[cfg(unix)]
#[test]
fn choosing_between_identical_rovers_is_explicit_and_ends_the_previous_command() {
    use crate::run::input::Device;
    let (_dir, entry) = two_rovers();
    let mut editor = Editor::testing(DocumentSession::open(&entry).unwrap());
    let ctx = ui::context();
    let controls = ui::frame(&ctx, &mut editor, Vec::new());
    assert!(!controls.contains_key("Hold to drive"));
    ui::click(&ctx, &mut editor, "Choose a robot");
    ui::click(&ctx, &mut editor, "Control Rover · second");
    assert_eq!(editor.run.subject.as_ref().unwrap().as_str(), "second");
    let at = hold_drive(&ctx, &mut editor);
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        next(&ctx, &mut editor, deadline);
        if let Some(obs) = &editor.run.state.observation {
            let targets = obs
                .actuation
                .iter()
                .filter(|(_, m)| m.target.is_some())
                .map(|(a, _)| a.to_string())
                .collect::<Vec<_>>();
            if !targets.is_empty() {
                assert_eq!(targets, ["second/left/axle", "second/right/axle"]);
                break;
            }
        }
    }
    ui::frame(&ctx, &mut editor, pointer(at, false));
    let (send, mut received) = tokio::sync::oneshot::channel();
    editor.run.attach_input(
        vec![Device {
            target: "second/left/axle".into(),
            command: Direct::Velocity(1.),
        }],
        5000,
        deadline,
        send,
    );
    assert!(editor.run.attached());
    let controls = ui::frame(&ctx, &mut editor, Vec::new());
    assert!(controls.contains_key("Release control"));
    assert!(controls.contains_key("Select Rover · second in the viewport"));
    let at = controls["Hold to drive"];
    ui::frame(&ctx, &mut editor, pointer(at, true));
    ui::frame(&ctx, &mut editor, pointer(at, false));
    assert!(editor.run.attached());
    ui::click(&ctx, &mut editor, "Robot to control");
    ui::click(&ctx, &mut editor, "Control Rover · rover");
    assert_eq!(editor.run.subject.as_ref().unwrap().as_str(), "rover");
    let switched = ui::frame(&ctx, &mut editor, Vec::new());
    assert!(
        !editor.run.inspector.open,
        "Switching control must leave the inspector closed"
    );
    assert!(!switched.contains_key("Select a captured object in the sidebar or viewport."));
    assert!(
        matches!(
            &editor.run.inspector.selection,
            Some(crate::run_ui::Selection::Occurrence(scope)) if scope.len() == 1 && scope[0].as_str() == "rover"
        ),
        "Inspector focus must follow the controlled robot"
    );
    assert!(received.try_recv().unwrap().is_err());
    assert!(editor.run.input.is_none());
    loop {
        next(&ctx, &mut editor, deadline);
        if editor
            .run
            .state
            .observation
            .as_ref()
            .unwrap()
            .actuation
            .values()
            .all(|a| a.target.is_none())
        {
            break;
        }
    }
}

#[test]
fn releasing_while_starting_never_moves_the_motors() {
    let (_dir, ctx, mut editor) = room();
    let at = hold_drive(&ctx, &mut editor);
    ui::frame(&ctx, &mut editor, pointer(at, false));
    assert!(editor.run.input.is_none());
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        next(&ctx, &mut editor, deadline);
        if let Some(obs) = &editor.run.state.observation {
            assert!(obs.actuation.values().all(|motor| motor.target.is_none()));
            if obs.time_ns > 350_000_000 {
                break;
            }
        }
    }
}

#[test]
fn held_workbench_press_survives_startup_and_renews_until_release() {
    let (_dir, ctx, mut editor) = room();
    let at = hold_drive(&ctx, &mut editor);
    let deadline = Instant::now() + Duration::from_secs(15);
    let axes: [Address; 2] = ["rover/left/axle", "rover/right/axle"].map(|v| v.parse().unwrap());
    let body: Address = "rover/frame/chassis".parse().unwrap();
    let mut start = None;
    let mut samples = 0;
    loop {
        next(&ctx, &mut editor, deadline);
        assert!(
            editor.run.input.is_some(),
            "lost the press after {samples} samples"
        );
        let Some(obs) = &editor.run.state.observation else {
            continue;
        };
        let targets = axes
            .each_ref()
            .map(|axis| obs.actuation.get(axis).and_then(|v| v.target).map(|p| p.1));
        if start.is_none() && targets == [None, None] {
            continue;
        }
        let (first, wall, initial_x) = *start
            .get_or_insert_with(|| (obs.time_ns, Instant::now(), obs.poses[&body].position[0]));
        let elapsed = obs.time_ns - first;
        assert_eq!(targets, [Some(1.4), Some(-1.4)], "t={elapsed} ns");
        let encoders = axes
            .each_ref()
            .map(|axis| obs.powered.encoders[axis].value.unwrap().velocity);
        let x = obs.poses[&body].position[0] - initial_x;
        samples += 1;
        if elapsed > 1_000_000_000 {
            assert!(encoders[0] > 0.25 && encoders[1] < -0.25);
        }
        if elapsed >= 5_000_000_000 && wall.elapsed() >= Duration::from_secs(5) {
            assert!(
                x > 0.3,
                "after {samples} samples at {encoders:?} rad/s, chassis moved {x:.4} m"
            );
            break;
        }
    }
    ui::frame(&ctx, &mut editor, pointer(at, false));
    assert!(editor.run.input.is_none());
    let deadline = Instant::now() + Duration::from_secs(1);
    loop {
        next(&ctx, &mut editor, deadline);
        let obs = editor.run.state.observation.as_ref().unwrap();
        if axes.iter().all(|axis| obs.actuation[axis].target.is_none()) {
            break;
        }
    }
}

fn set_y(ctx: &egui::Context, editor: &mut Editor, mm: &str) {
    ui::frame(ctx, editor, vec![]);
    let at = ui::frame(ctx, editor, vec![])["Position Y mm"];
    for down in [true, false] {
        ui::frame(ctx, editor, pointer(at, down));
    }
    let key = |key, pressed, modifiers| egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    };
    ui::frame(
        ctx,
        editor,
        vec![
            key(egui::Key::A, true, egui::Modifiers::COMMAND),
            egui::Event::Text(mm.into()),
            key(egui::Key::A, false, egui::Modifiers::COMMAND),
        ],
    );
    ui::frame(
        ctx,
        editor,
        vec![
            key(egui::Key::Enter, true, egui::Modifiers::NONE),
            key(egui::Key::Enter, false, egui::Modifiers::NONE),
        ],
    );
}

#[test]
fn return_opens_the_highlighted_recent_room_and_never_plays_it() {
    let press = |key| {
        [true, false]
            .map(|pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .to_vec()
    };
    for arrow in [false, true] {
        let (_source, first) = starter();
        let (_other, second) = starter();
        let (_dir, ctx, mut editor) = room();
        let first = first.canonicalize().unwrap();
        let second = second.canonicalize().unwrap();
        editor
            .preferences
            .opened(&DocumentSession::open(&first).unwrap());
        if arrow {
            editor
                .preferences
                .opened(&DocumentSession::open(&second).unwrap());
        }
        ui::click(&ctx, &mut editor, "Open");
        ui::click(&ctx, &mut editor, "All recent files…");
        let labels = ui::frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("Find documents"));
        assert_eq!(labels.contains_key("Sort recent work"), arrow);
        if arrow {
            ui::frame(&ctx, &mut editor, press(egui::Key::ArrowDown));
        }
        ui::frame(&ctx, &mut editor, press(egui::Key::Enter));
        ui::frame(&ctx, &mut editor, vec![]);
        assert_eq!(
            editor.session.as_ref().map(|session| &session.entry),
            Some(&first),
            "arrow={arrow}"
        );
        assert_eq!(editor.run.state.mode, super::Mode::Stopped);
    }
}

#[test]
fn missing_file_still_focuses_the_open_copy_with_its_edits() {
    let (_source, first) = starter();
    let first = first.canonicalize().unwrap();
    let (_dir, ctx, mut editor) = room();
    editor.request(crate::app::Intent::Open(first.clone()));
    editor
        .apply(&[crate::source::Edit::RenameRoot("Still here".into())])
        .unwrap();
    ui::click(&ctx, &mut editor, "Start empty");
    fs::remove_file(&first).unwrap();
    crate::workbench::recent_files::open_recent(&mut editor, &first);
    let restored = editor.session.as_ref().unwrap();
    assert_eq!(restored.entry, first);
    assert_eq!(restored.root().header().name, "Still here");
    assert!(editor.dirty());
}

#[test]
fn recent_rooms_show_the_saved_name_and_offer_to_locate_a_missing_file_without_losing_work() {
    use crate::workbench::{file_actions::recent_labels, recent_files};
    let (a, first) = starter();
    let (b, second) = starter();
    let first = first.canonicalize().unwrap();
    let second = second.canonicalize().unwrap();
    let (_dir, ctx, mut editor) = room();
    let title = {
        let session = DocumentSession::open(&first).unwrap();
        editor.preferences.opened(&session);
        session.root().header().name.clone()
    };
    assert_eq!(
        recent_labels(&editor.preferences),
        [(first.clone(), title.clone())]
    );
    editor
        .preferences
        .opened(&DocumentSession::open(&second).unwrap());
    let labels = recent_labels(&editor.preferences);
    for ((_, label), folder) in labels.iter().zip([&b, &a]) {
        assert!(label.starts_with(&title));
        assert!(label.contains(folder.path().file_name().unwrap().to_str().unwrap()));
    }
    editor.preferences.show_recents = false;
    assert!(recent_labels(&editor.preferences).is_empty());
    editor.preferences.show_recents = true;
    fs::remove_file(&second).unwrap();
    assert!(
        recent_labels(&editor.preferences)[0]
            .1
            .starts_with("Missing · ")
    );
    ui::click(&ctx, &mut editor, "Start empty");
    ui::click(&ctx, &mut editor, "Place a box");
    crate::construction::accept_placement(&mut editor);
    let entry = editor.session.as_ref().unwrap().entry.clone();
    recent_files::open_recent(&mut editor, &second);
    assert!(editor.session.is_none());
    let open = ui::frame(&ctx, &mut editor, Vec::new());
    assert!(open.contains_key("Locate…"), "{:?}", open.keys());
    editor.request(crate::app::Intent::Open(entry.clone()));
    assert_eq!(editor.session.as_ref().unwrap().entry, entry);
    assert!(editor.dirty());
    assert_eq!(
        editor
            .session
            .as_ref()
            .unwrap()
            .root()
            .definition()
            .children()
            .len(),
        1
    );
}

#[test]
fn closing_an_untitled_room_during_placement_can_only_save_to_a_chosen_folder() {
    use crate::app::Intent;
    let (dir, ctx, mut editor) = room();
    ui::click(&ctx, &mut editor, "Start empty");
    let scratch = editor.session.as_ref().unwrap().entry.clone();
    let original = fs::read(&scratch).unwrap();
    ui::click(&ctx, &mut editor, "Place a box");
    crate::construction::accept_placement(&mut editor);
    ui::click(&ctx, &mut editor, "Add to room");
    ui::click(&ctx, &mut editor, "Robot chassis");
    assert!(editor.construction.placing.is_some());
    editor.request(Intent::Close);
    editor.continue_pending(true).unwrap();
    assert!(editor.new_root.as_ref().is_some_and(|form| form.first_save));
    assert_eq!(fs::read(&scratch).unwrap(), original);
    assert!(editor.dirty());
    editor.new_root = None;
    assert!(editor.construction.placing.is_some());
    editor.request(Intent::Close);
    editor.continue_pending(true).unwrap();
    let destination = dir.path().join("permanent");
    fs::create_dir(&destination).unwrap();
    fs::write(destination.join("keep.txt"), "keep").unwrap();
    assert!(
        editor
            .first_save(&destination, "What I built".into(), true, false)
            .is_err()
    );
    assert!(editor.construction.placing.is_some());
    assert!(editor.dirty());
    let saved = dir.path().join("chosen");
    editor
        .first_save(&saved, "What I built".into(), true, false)
        .unwrap();
    let restored = DocumentSession::open(saved.join("scenario.xml")).unwrap();
    assert_eq!(restored.root().header().name, "What I built");
    assert_eq!(restored.root().definition().children().len(), 1);
    assert_eq!(
        restored.root().definition().children()[0].id.as_str(),
        "box"
    );
    assert_eq!(
        fs::read_to_string(destination.join("keep.txt")).unwrap(),
        "keep"
    );
}

#[test]
fn returning_to_a_parked_room_keeps_its_placement_and_quit_reviews_it() {
    use crate::app::Intent;
    let (_dir, ctx, mut editor) = room();
    let first = editor.session.as_ref().unwrap().entry.clone();
    ui::click(&ctx, &mut editor, "Start empty");
    let second = editor.session.as_ref().unwrap().entry.clone();
    ui::click(&ctx, &mut editor, "Place a box");
    let id = editor.construction.placing.as_ref().unwrap().id.clone();
    editor.open_in_tab(Intent::Open(first.clone())).unwrap();
    assert!(editor.construction.placing.is_none());
    assert!(
        editor
            .document_tabs()
            .iter()
            .any(|tab| tab.path == second && tab.dirty)
    );
    editor.open_in_tab(Intent::Open(second.clone())).unwrap();
    assert_eq!(editor.construction.placing.as_ref().unwrap().id, id);
    editor.open_in_tab(Intent::Open(first.clone())).unwrap();
    editor.close_document_tab(&second);
    assert!(matches!(editor.pending, Some(Intent::Close)));
    editor.pending = None;
    assert_eq!(editor.construction.placing.as_ref().unwrap().id, id);
    editor.open_in_tab(Intent::Open(first)).unwrap();
    editor.request(Intent::Quit);
    assert!(!editor.quit);
    assert!(matches!(editor.pending, Some(Intent::Quit)));
    assert_eq!(editor.session.as_ref().unwrap().entry, second);
    assert_eq!(editor.construction.placing.as_ref().unwrap().id, id);
    editor.pending = None;
    crate::construction::accept_placement(&mut editor);
    assert!(editor.error.is_none(), "{:?}", editor.error);
    assert_eq!(
        editor
            .session
            .as_ref()
            .unwrap()
            .root()
            .definition()
            .children()
            .len(),
        1
    );
}

#[test]
fn the_room_frames_the_initial_drop_and_the_landing_together() {
    let (dir, ctx, mut editor) = room();
    ui::click(&ctx, &mut editor, "Start empty");
    ui::click(&ctx, &mut editor, "Place a box");
    crate::construction::accept_placement(&mut editor);
    for with_robot in [false, true] {
        if with_robot {
            ui::click(&ctx, &mut editor, "Add to room");
            ui::click(&ctx, &mut editor, "Robot chassis");
            crate::construction::accept_placement(&mut editor);
            ui::click(&ctx, &mut editor, "Return to room");
        }
        let saved = dir.path().join(if with_robot { "robot" } else { "box" });
        let session = editor.session.as_mut().unwrap();
        let entry = session
            .plan_first_save(&saved, "Landing".into(), false, false)
            .unwrap()
            .commit(session)
            .unwrap();
        let (_other, ctx, mut reopened) = room();
        reopened
            .open_in_tab(crate::app::Intent::Open(entry))
            .unwrap();
        let camera = reopened.view.clone();
        ui::click(&ctx, &mut reopened, "Play");
        let deadline = Instant::now() + Duration::from_secs(8);
        while reopened
            .run
            .state
            .observation
            .as_ref()
            .is_none_or(|o| o.time_ns < 700_000_000)
        {
            next(&ctx, &mut reopened, deadline);
        }
        assert!(camera == reopened.view);
        for size in [egui::vec2(1280., 720.), egui::vec2(1440., 932.)] {
            ui::frame_size(&ctx, &mut reopened, vec![], size);
            let safe = reopened.canvas.shrink(0.10 * reopened.canvas.height());
            for x in [-0.12, 0.12] {
                for y in [-0.12, 0.12] {
                    for z in [0., 0.62] {
                        let corner = bevy::math::DVec3::new(x, y, z);
                        let at = crate::workbench::spatial::project(&reopened, corner).unwrap();
                        assert!(
                            safe.contains(at),
                            "{corner} at {at:?} outside {safe:?}, robot {with_robot}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn accepting_successive_room_defaults_leaves_space_for_a_robot_to_face_the_box() {
    let (_dir, ctx, mut editor) = room();
    ui::click(&ctx, &mut editor, "Start empty");
    ui::click(&ctx, &mut editor, "Place a box");
    crate::construction::accept_placement(&mut editor);
    ui::click(&ctx, &mut editor, "Add to room");
    ui::click(&ctx, &mut editor, "Robot chassis");
    assert!(editor.error.is_none(), "{:?}", editor.error);
    crate::construction::accept_placement(&mut editor);
    assert!(editor.error.is_none(), "{:?}", editor.error);
    let parts = editor
        .session
        .as_ref()
        .unwrap()
        .root()
        .definition()
        .children();
    assert_eq!(parts[0].pose.position, [0., 0., 0.5]);
    assert_eq!(parts[1].pose.position, [-0.5, 0., 0.09]);
}

#[test]
fn clicking_to_place_a_box_or_chassis_preserves_the_drop_and_the_wheel_clearance() {
    let (_dir, ctx, mut editor) = room();
    ui::click(&ctx, &mut editor, "Start empty");
    let place = |editor: &mut Editor, offset: f32, z: f64| {
        ui::frame(&ctx, editor, vec![]);
        let point = editor.canvas.center() + egui::vec2(offset, 10.);
        let draft = |editor: &Editor| editor.construction.placing.as_ref().unwrap().pose.position;
        assert!(editor.error.is_none(), "{:?}", editor.error);
        assert_eq!(draft(editor)[2], z);
        ui::frame(&ctx, editor, vec![egui::Event::PointerMoved(point)]);
        ui::frame(&ctx, editor, pointer(point, true));
        let placed = draft(editor);
        assert!(placed[0] != 0. || placed[1] != 0.);
        ui::frame(&ctx, editor, pointer(point, false));
        assert!(editor.construction.placing.is_none(), "{:?}", editor.error);
        assert_eq!(placed[2], z);
        let last = editor
            .session
            .as_ref()
            .unwrap()
            .root()
            .definition()
            .children()
            .last()
            .unwrap()
            .pose
            .position;
        assert_eq!(last, placed);
    };
    ui::click(&ctx, &mut editor, "Place a box");
    place(&mut editor, 145., 0.5);
    ui::click(&ctx, &mut editor, "Add to room");
    ui::click(&ctx, &mut editor, "Robot chassis");
    place(&mut editor, -125., 0.09);
    ui::click(&ctx, &mut editor, "Return to room");
    assert_eq!(
        editor
            .session
            .as_ref()
            .unwrap()
            .root()
            .definition()
            .children()
            .len(),
        2
    );
}

fn linked_ramp() -> (tempfile::TempDir, std::path::PathBuf, egui::Context, Editor) {
    let source = crate::test_data::path("library/components/fixtures-and-terrain/continuous-ramp");
    let folder = tempfile::tempdir().unwrap();
    let ramp = folder.path().join("ramp");
    fs::create_dir_all(ramp.join("assets")).unwrap();
    for file in ["component.xml", "assets/continuous-ramp.glb"] {
        fs::copy(source.join(file), ramp.join(file)).unwrap();
    }
    let entry = ramp.join("component.xml");
    let doc = resolution::read_source(&entry).unwrap();
    let link = crate::setup::Origin::saved(&entry, &doc).unwrap();
    let room = crate::setup::create(&folder.path().join("room"), Some(link)).unwrap();
    let ctx = ui::context();
    let mut editor = Editor::testing(room);
    ui::frame(&ctx, &mut editor, Vec::new());
    (folder, ramp.join("assets/continuous-ramp.glb"), ctx, editor)
}

fn check_external_changes(editor: &mut Editor) {
    editor.last_watch = Instant::now() - Duration::from_secs(2);
    editor.poll();
}

#[test]
fn restored_mesh_returns_the_room_to_a_playable_state_without_a_source_edit() {
    let (dir, mesh, ctx, mut editor) = linked_ramp();
    let backup = dir.path().join("backup.glb");
    fs::rename(&mesh, &backup).unwrap();
    check_external_changes(&mut editor);
    let issue = editor
        .resolved
        .as_ref()
        .unwrap()
        .require_valid()
        .unwrap_err();
    assert!(
        issue.contains("assets/continuous-ramp.glb") && issue.contains("Restore"),
        "{issue}"
    );
    fs::rename(backup, &mesh).unwrap();
    check_external_changes(&mut editor);
    editor.resolved.as_ref().unwrap().require_valid().unwrap();
    assert!(!ui::frame(&ctx, &mut editor, Vec::new()).contains_key("Setup needed"));
}

#[test]
fn play_changes_rechecks_a_repaired_link_immediately_and_keeps_the_unsaved_edit() {
    let (dir, mesh, ctx, mut editor) = linked_ramp();
    let backup = dir.path().join("backup.glb");
    let deadline = Instant::now() + Duration::from_secs(8);
    ui::click(&ctx, &mut editor, "Play");
    while editor.run.preparing || editor.run.state.mode != super::Mode::Running {
        next(&ctx, &mut editor, deadline);
    }
    ui::click(&ctx, &mut editor, "Edit start");
    while editor.run.state.mode != super::Mode::Paused {
        next(&ctx, &mut editor, deadline);
    }
    let previous = editor.run.state.prepared.clone().unwrap();
    editor
        .apply(&[crate::source::Edit::RenameRoot("Edited ramp".into())])
        .unwrap();
    let edit = editor.document().unwrap().digest();
    fs::rename(&mesh, &backup).unwrap();
    check_external_changes(&mut editor);
    assert!(!editor.resolved.as_ref().unwrap().is_valid());
    ui::click(&ctx, &mut editor, "Play changes");
    assert!(!editor.run.preparing && editor.run.editing_start);
    assert!(Arc::ptr_eq(
        &previous,
        editor.run.state.prepared.as_ref().unwrap()
    ));
    egui::Popup::close_all(&ctx);
    fs::rename(backup, &mesh).unwrap();
    // Retry before the normal file watch runs again.
    ui::click(&ctx, &mut editor, "Play changes");
    assert!(
        editor.run.preparing,
        "Retry must recheck the restored mesh immediately"
    );
    while editor.run.preparing || editor.run.state.mode != super::Mode::Running {
        next(&ctx, &mut editor, deadline);
    }
    let prepared = editor.run.state.prepared.as_ref().unwrap();
    assert!(!Arc::ptr_eq(&previous, prepared));
    assert_eq!(prepared.root.root().digest(), edit);
    assert!(editor.dirty());
}

#[test]
fn replacing_a_run_rechecks_the_disk_and_a_conflict_keeps_the_pause_and_edits() {
    let (_dir, ctx, mut editor) = room();
    ui::click(&ctx, &mut editor, "Play");
    let deadline = Instant::now() + Duration::from_secs(8);
    while editor.run.preparing
        || editor.run.state.mode != super::Mode::Running
        || editor
            .run
            .state
            .observation
            .as_ref()
            .is_none_or(|o| o.time_ns < 300_000_000)
    {
        next(&ctx, &mut editor, deadline);
    }
    ui::click(&ctx, &mut editor, "Edit start");
    while editor.run.state.mode != super::Mode::Paused {
        next(&ctx, &mut editor, deadline);
    }
    let old = editor.run.state.prepared.clone().unwrap();
    let tick = editor.run.state.observation.as_ref().unwrap().tick;
    let entry = editor.active.clone().unwrap();
    editor
        .apply(&[crate::source::Edit::RenameRoot("Edited room".into())])
        .unwrap();
    let edits = editor.document().unwrap().digest();
    let original = fs::read_to_string(&entry).unwrap();
    let labels = ui::frame(&ctx, &mut editor, Vec::new());
    assert!(labels.contains_key("Play changes"));
    // The setup shown as ready has just been changed by a second editor.
    fs::write(&entry, original.replace("First room", "Changed elsewhere")).unwrap();
    ui::click(&ctx, &mut editor, "Play changes");
    while editor.run.preparing {
        editor.poll();
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        editor
            .run
            .error
            .as_ref()
            .is_some_and(|e| e.contains("changed")),
        "expected a source conflict, got {:?}",
        editor.run.error
    );
    assert!(editor.run.editing_start);
    assert!(Arc::ptr_eq(
        &old,
        editor.run.state.prepared.as_ref().unwrap()
    ));
    assert_eq!(editor.run.state.mode, super::Mode::Paused);
    assert_eq!(editor.run.state.observation.as_ref().unwrap().tick, tick);
    assert_eq!(editor.document().unwrap().digest(), edits);
    fs::write(&entry, original).unwrap();
    ui::click(&ctx, &mut editor, "Play changes");
    while editor.run.preparing || editor.run.state.mode != super::Mode::Running {
        next(&ctx, &mut editor, deadline);
    }
    assert_eq!(
        editor
            .run
            .state
            .prepared
            .as_ref()
            .unwrap()
            .root
            .root()
            .digest(),
        edits
    );
}

#[test]
fn inspecting_a_camera_pixel_uses_the_selected_frame_and_ignores_the_border() {
    use phoxal::{driver::SampleValue, physical::CameraPixels};
    let dir = tempfile::tempdir().unwrap();
    let path = crate::setup::starter::instantiate(dir.path()).unwrap();
    let mut editor = super::qualification_support::editor(desktop(&path));
    editor
        .run
        .select_subject(phoxal::model::identity::InstanceId::new("rover").unwrap())
        .unwrap();
    for _ in 0..19 {
        super::qualification_support::step_editor(&mut editor);
    }
    let ctx = ui::context();
    let size = egui::vec2(1280., 720.);
    for _ in 0..3 {
        ui::frame_size(&ctx, &mut editor, vec![], size);
    }
    ui::click(&ctx, &mut editor, "Show field of view");
    for id in ["rgb", "depth"] {
        if id == "depth" {
            ui::click(&ctx, &mut editor, "Depth");
        }
        let sensor: Address = format!("rover/camera/hardware/{id}").parse().unwrap();
        let obs = editor.run.state.observation.as_ref().unwrap();
        let SampleValue::Camera(frame) = obs.powered.perception[&sensor].value.as_ref().unwrap()
        else {
            panic!("no frame")
        };
        let (x, y) = (frame.width / 2, frame.height / 2);
        let index = usize::from(y) * usize::from(frame.width) + usize::from(x);
        let value = match &frame.pixels {
            CameraPixels::Rgb(rgb) => {
                let [r, g, b] = rgb[index];
                format!("RGB {r}, {g}, {b}")
            }
            CameraPixels::Depth(returns) => {
                let mm = returns[index];
                assert_ne!(mm, 0);
                format!(
                    "Depth {}",
                    crate::ui::quantity::display_length(&ctx, f64::from(mm) / 1000.)
                )
            }
        };
        let rect = ui::frame_bounds(&ctx, &mut editor, vec![], size)
            .into_iter()
            .find(|(name, _)| name == "Open camera")
            .unwrap()
            .1;
        let labels = ui::frame_size(
            &ctx,
            &mut editor,
            vec![egui::Event::PointerMoved(rect.center())],
            size,
        );
        assert_eq!(editor.run.inspector.lens.as_ref().unwrap().address, sensor);
        let label = format!("Pixel {x}, {y}   {value}");
        assert!(labels.contains_key(&label), "{label} {:?}", labels.keys());
        let empty = ui::frame_size(
            &ctx,
            &mut editor,
            vec![egui::Event::PointerMoved(
                rect.center_bottom() - egui::vec2(0., 0.1),
            )],
            size,
        );
        if id == "depth" {
            assert!(!empty.keys().any(|name| name.starts_with("Pixel ")));
        }
        assert!(editor.run.input.is_none());
        assert!(editor.analysis.camera.is_none());
    }
    ui::click(&ctx, &mut editor, "Hide camera preview");
    ui::frame_size(&ctx, &mut editor, vec![], size);
    assert!(editor.run.inspector.lens.is_none());
}

#[test]
fn the_paused_camera_explains_the_wait_until_its_first_sample() {
    let dir = tempfile::tempdir().unwrap();
    let path = crate::setup::starter::instantiate(dir.path()).unwrap();
    let mut editor = super::qualification_support::editor(desktop(&path));
    editor
        .run
        .select_subject(phoxal::model::identity::InstanceId::new("rover").unwrap())
        .unwrap();
    let ctx = ui::context();
    for tick in 0..=18 {
        if tick != 0 {
            super::qualification_support::step_editor(&mut editor);
        }
        let labels = ui::frame_size(&ctx, &mut editor, vec![], egui::vec2(1280., 720.));
        let waiting = "Resume for the first camera frame.";
        if tick < 18 {
            assert!(
                labels.contains_key(waiting),
                "tick {tick}: {:?}",
                labels.keys()
            );
            assert!(!labels.contains_key("Camera unavailable"));
        } else {
            assert!(!labels.contains_key(waiting));
            assert!(
                labels.contains_key("Paused · 0.03 s"),
                "{:?}",
                labels.keys()
            );
        }
    }
    // No earlier or invalid observation may leave a valid-looking image.
    use phoxal::physical::Validity;
    let sensor: Address = "rover/camera/hardware/rgb".parse().unwrap();
    for (validity, message) in [
        (Validity::Expired, "Camera frame expired"),
        (Validity::Unpowered, "Camera has no power"),
        (Validity::Unavailable, "Camera unavailable"),
    ] {
        let observation = Arc::make_mut(editor.run.state.observation.as_mut().unwrap());
        let sample = observation.powered.perception.get_mut(&sensor).unwrap();
        assert_eq!(sample.sampled_at_ns, 34_000_000);
        sample.validity = validity;
        let labels = ui::frame(&ctx, &mut editor, Vec::new());
        assert!(labels.contains_key(message), "{:?}", labels.keys());
        assert!(!labels.contains_key("Paused · 0.03 s"));
    }
}

#[test]
fn both_encoders_are_visible_without_scrolling_at_laptop_size() {
    let (_dir, ctx, mut editor) = room();
    play_room(&ctx, &mut editor);
    ui::click(&ctx, &mut editor, "Device controls");
    for size in [egui::vec2(1280., 720.), egui::vec2(1440., 932.)] {
        for _ in 0..3 {
            ui::frame_size(&ctx, &mut editor, vec![], size);
        }
        let labels = ui::frame_bounds(&ctx, &mut editor, vec![], size);
        let mut meters = labels
            .iter()
            .filter(|(label, _)| label.starts_with("Encoder  "))
            .collect::<Vec<_>>();
        // A text node and its selectable parent can share a label and bounds.
        meters.sort_by(|a, b| a.1.top().total_cmp(&b.1.top()));
        meters.dedup_by_key(|meter| meter.1);
        let hold = labels
            .iter()
            .find(|(label, _)| label == "Select a device above")
            .unwrap()
            .1;
        assert_eq!(meters.len(), 2, "{labels:?}");
        for (name, rect) in meters {
            assert!(
                rect.bottom() <= hold.top() - 4.,
                "{name} at {rect:?} clipped by {hold:?}"
            );
        }
        assert!(labels.iter().any(|(label, _)| label == "Open camera"));
    }
}

#[test]
fn the_first_drive_and_camera_stay_in_reach_as_the_room_resizes() {
    let (_dir, ctx, mut editor) = room();
    let sizes = [
        egui::vec2(1280., 720.),
        egui::vec2(1440., 932.),
        egui::vec2(3840., 2160.),
    ];
    let mut at_rest = Vec::new();
    for live in [false, true] {
        if live {
            ui::click(&ctx, &mut editor, "Play");
            let deadline = Instant::now() + Duration::from_secs(12);
            while editor.run.state.mode != super::Mode::Running || editor.run.preparing {
                next(&ctx, &mut editor, deadline);
            }
        }
        for (index, size) in sizes.into_iter().enumerate() {
            for _ in 0..3 {
                ui::frame_size(&ctx, &mut editor, vec![], size);
            }
            let nodes = ui::frame_bounds(&ctx, &mut editor, vec![], size);
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            let sidebar = ui::structure_rect(&ctx);
            let mut used = Vec::new();
            let mut check = |label, area: egui::Rect| {
                let hits: Vec<_> = nodes.iter().filter(|(name, _)| name == label).collect();
                assert_eq!(hits.len(), 1, "{label} at {size} live={live}: {hits:?}");
                let rect = hits[0].1;
                assert!(
                    area.contains_rect(rect),
                    "{label} at {rect:?} outside {area:?}"
                );
                for (other, bounds) in &used {
                    assert!(
                        !rect.shrink(0.5).intersects(*bounds),
                        "{label} overlaps {other} at {size}"
                    );
                }
                used.push((label, rect));
                rect
            };
            for label in ["Open", "Start empty"] {
                check(label, screen);
            }
            check("Orange crate", sidebar);
            let drive = check("Hold to drive", editor.canvas);
            for label in [
                "Turn left",
                "Reverse",
                "Turn right",
                "Hide drive controls",
                "Navigate",
            ] {
                check(label, editor.canvas);
            }
            if live {
                assert!(
                    drive.contains(at_rest[index]),
                    "Drive moved away from the original press at {size}"
                );
                for label in [
                    "Color",
                    "Depth",
                    "Show field of view",
                    "Open camera",
                    "Hide camera preview",
                ] {
                    check(label, editor.canvas);
                }
                for label in ["Pause", "Reset run", "Stop", "Edit start"] {
                    check(label, screen);
                }
                assert!(
                    !nodes
                        .iter()
                        .any(|(label, _)| label == "Layout" || label == "Views")
                );
            } else {
                at_rest.push(drive.center());
                check("Play", screen);
            }
        }
    }
}

fn play_room(ctx: &egui::Context, editor: &mut Editor) {
    ui::click(ctx, editor, "Play");
    let deadline = Instant::now() + Duration::from_secs(12);
    while editor.run.state.mode != super::Mode::Running
        || editor.run.preparing
        || editor
            .run
            .state
            .observation
            .as_ref()
            .is_none_or(|o| o.time_ns < 250_000_000)
    {
        next(ctx, editor, deadline);
    }
}

fn on_body(editor: &Editor, name: &str) -> egui::Pos2 {
    let address: Address = name.parse().unwrap();
    let position = editor.run.state.observation.as_ref().unwrap().poses[&address].position;
    let at = crate::workbench::spatial::project(editor, bevy::math::DVec3::from_array(position))
        .unwrap();
    let hit = crate::viewport::surface(editor, at).unwrap();
    assert_eq!(
        hit.body.scope, address.scope,
        "pointer at {at:?} missed {name}"
    );
    at
}

#[test]
fn dragging_a_loose_object_in_manual_play_applies_force_and_releases_without_editing() {
    let (_dir, ctx, mut editor) = room();
    let digest = editor.document().unwrap().digest();
    play_room(&ctx, &mut editor);
    let view = editor.view.clone();
    let at = on_body(&editor, "crate/box");
    let body: Address = "crate/box".parse().unwrap();
    let before = editor.run.state.observation.as_ref().unwrap().poses[&body].position;
    mouse_button(&ctx, &mut editor, at, true);
    let deadline = Instant::now() + Duration::from_secs(8);
    next(&ctx, &mut editor, deadline);
    assert!(!editor.run.state.observation.as_ref().unwrap().grab_pending);
    let moved = at + egui::vec2(-85., -62.);
    ui::frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(moved)]);
    assert!(editor.run.grabbed.as_ref().is_some_and(|g| g.dragging));
    while !editor.run.state.observation.as_ref().is_some_and(|o| {
        o.grab_pending
            && o.poses[&body]
                .position
                .iter()
                .zip(before)
                .any(|(a, b)| (a - b).abs() > 0.01)
    }) {
        next(&ctx, &mut editor, deadline);
    }
    let off = ui::frame(&ctx, &mut editor, vec![])["Hold to drive"];
    ui::frame(&ctx, &mut editor, pointer(off, false));
    assert!(editor.run.grabbed.is_none());
    while editor.run.state.observation.as_ref().unwrap().grab_pending {
        next(&ctx, &mut editor, deadline);
    }
    assert!(editor.view == view);
    assert!(editor.run.input.is_none());
    assert_eq!(editor.document().unwrap().digest(), digest);
}

#[test]
fn the_mouse_wheel_does_not_zoom_through_object_or_device_controls() {
    let (_dir, ctx, mut editor) = room();
    let scroll = |editor: &mut Editor, at: egui::Pos2| {
        ui::frame(&ctx, editor, vec![egui::Event::PointerMoved(at)]);
        ui::frame(
            &ctx,
            editor,
            vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: egui::vec2(0., 2.),
                phase: egui::TouchPhase::Move,
                modifiers: Default::default(),
            }],
        );
    };
    let at = crate_point(&editor);
    for down in [true, false] {
        mouse_button(&ctx, &mut editor, at, down);
    }
    let before = editor.view.clone();
    for label in ["Hold to drive", "Lift", "Turn", "Duplicate selection"] {
        let at = ui::frame(&ctx, &mut editor, vec![])[label];
        scroll(&mut editor, at);
        assert!(editor.view == before, "wheel over {label} moved the scene");
    }
    let empty = editor.canvas.center_top() + egui::vec2(0., 52.);
    scroll(&mut editor, empty);
    assert!(editor.view != before);
}

#[test]
fn a_pull_stops_at_a_control_and_cannot_restart_without_a_new_press() {
    let (_dir, ctx, mut editor) = room();
    play_room(&ctx, &mut editor);
    let at = on_body(&editor, "crate/box");
    mouse_button(&ctx, &mut editor, at, true);
    let moved = at - egui::vec2(32., 28.);
    let labels = ui::frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(moved)]);
    assert!(editor.run.grabbed.as_ref().is_some_and(|g| g.dragging));
    ui::frame(
        &ctx,
        &mut editor,
        vec![egui::Event::PointerMoved(labels["Hold to drive"])],
    );
    assert!(
        editor.run.grabbed.is_none(),
        "a pull crossed into the controls"
    );
    ui::frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(moved)]);
    assert!(editor.run.grabbed.is_none() && editor.run.input.is_none());
    mouse_button(&ctx, &mut editor, moved, false);
}

#[test]
fn dragging_from_the_parts_shelf_previews_then_commits_at_the_cursor_once() {
    for (empty, tile, chassis) in [
        (true, "Place a box", false),
        (true, "Build a robot", true),
        (false, "Add a box", false),
        (false, "Add a chassis", true),
    ] {
        let (_dir, ctx, mut editor) = room();
        if empty {
            ui::click(&ctx, &mut editor, "Start empty");
        }
        let input = |editor: &mut Editor, events| {
            ui::frame_size(&ctx, editor, events, egui::vec2(1280., 720.))
        };
        for _ in 0..3 {
            input(&mut editor, vec![]);
        }
        let start = input(&mut editor, vec![])[tile];
        assert_eq!(editor.canvas.contains(start), empty);
        let before = editor.document().unwrap().digest();
        let pointer_at = editor.canvas.center_top() + egui::vec2(90., 164.);
        let xy = crate::construction::point_on_grid(&editor, pointer_at, 0., egui::Modifiers::NONE)
            .unwrap();
        assert!(crate::viewport::surface(&editor, pointer_at).is_none());
        for attempt in 0..3 {
            input(&mut editor, vec![egui::Event::PointerMoved(start)]);
            input(&mut editor, pointer(start, true));
            input(
                &mut editor,
                vec![egui::Event::PointerMoved(start + egui::vec2(18., 0.))],
            );
            input(&mut editor, vec![egui::Event::PointerMoved(pointer_at)]);
            assert_eq!(editor.document().unwrap().digest(), before);
            if attempt == 0 {
                input(
                    &mut editor,
                    vec![egui::Event::Key {
                        key: egui::Key::Escape,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Default::default(),
                    }],
                );
                input(&mut editor, pointer(pointer_at, false));
                assert_eq!(editor.document().unwrap().digest(), before);
            } else if attempt == 1 {
                input(&mut editor, pointer(egui::pos2(87., 150.), false));
                assert_eq!(editor.document().unwrap().digest(), before);
            } else {
                input(&mut editor, pointer(pointer_at, false));
            }
        }
        assert_eq!(editor.editing_in_room(), chassis, "{tile}");
        if chassis {
            ui::click(&ctx, &mut editor, "Return to room");
        }
        let doc = editor.document().unwrap();
        assert_ne!(doc.digest(), before, "{tile}");
        let part = doc.definition().children().last().unwrap();
        assert_eq!(
            part.pose.position,
            [xy[0], xy[1], if chassis { 0.09 } else { 0.12 }]
        );
        assert!(!editor.edit_in_progress_except_occurrence_inspection());
        ui::click(&ctx, &mut editor, "Undo");
        assert_eq!(editor.document().unwrap().digest(), before);
    }
}

#[test]
fn the_viewport_mouse_toggles_pan_and_snap_without_changing_the_other_gestures() {
    let (_dir, ctx, mut editor) = room();
    let before = editor.view.clone();
    let doc = editor.document().unwrap().digest();
    let at = editor.canvas.center() + egui::vec2(-122., -137.);
    assert!(crate::viewport::pick(&editor, at).is_none());
    let drag = |editor: &mut Editor, at: egui::Pos2, delta: egui::Vec2| {
        ui::frame(&ctx, editor, pointer(at, true));
        ui::frame(
            &ctx,
            editor,
            vec![egui::Event::PointerMoved(at + delta * 0.5)],
        );
        ui::frame(&ctx, editor, vec![egui::Event::PointerMoved(at + delta)]);
        ui::frame(&ctx, editor, pointer(at + delta, false));
    };
    ui::click(&ctx, &mut editor, "Pan on empty drag");
    drag(&mut editor, at, egui::vec2(60., 9.));
    assert_ne!(before.pivot, editor.view.pivot);
    assert_eq!(before.yaw, editor.view.yaw);
    assert_eq!(before.pitch, editor.view.pitch);
    ui::click(&ctx, &mut editor, "Navigate");
    ui::click(&ctx, &mut editor, "Previous View");
    assert!(before == editor.view);
    ui::click(&ctx, &mut editor, "Pan on empty drag");
    assert_eq!(editor.document().unwrap().digest(), doc);

    editor.preferences.translation_snap = 0.05;
    ui::click(&ctx, &mut editor, "Snap movement");
    let start = crate_point(&editor);
    let initial = crate_pose(&editor);
    drag(&mut editor, start, egui::vec2(-119., -42.));
    let moved = crate_pose(&editor);
    assert_ne!(initial.position, moved.position);
    for dim in [0, 1] {
        let steps =
            (moved.position[dim] - initial.position[dim]) / editor.preferences.translation_snap;
        assert!((steps - steps.round()).abs() < 1e-6);
    }
    assert!(before == editor.view);
    ui::click(&ctx, &mut editor, "Undo");
    assert_eq!(editor.document().unwrap().digest(), doc);
    ui::click(&ctx, &mut editor, "Snap movement");
    drag(&mut editor, start, egui::vec2(-119., -42.));
    assert_ne!(crate_pose(&editor).position, moved.position);
}

#[test]
fn dragging_blank_floor_orbits_without_editing_or_catching_an_object_along_the_way() {
    let (_dir, ctx, mut editor) = room();
    let digest = editor.document().unwrap().digest();
    for live in [false, true] {
        if live {
            play_room(&ctx, &mut editor);
        }
        let start = editor.canvas.center_top() + egui::vec2(0., 74.);
        assert!(crate::viewport::surface(&editor, start).is_none());
        let before = editor.view.clone();
        let end = editor.canvas.center() + egui::vec2(102., 0.);
        mouse_button(&ctx, &mut editor, start, true);
        for n in 1..=12 {
            let at = start.lerp(end, n as f32 / 12.);
            ui::frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(at)]);
            assert!(!crate::workbench::spatial::dragging(&editor));
            assert!(editor.run.grabbed.is_none());
        }
        mouse_button(&ctx, &mut editor, end, false);
        assert!(editor.view != before, "expected orbit live={live}");
        editor.view = before;
        assert_eq!(editor.document().unwrap().digest(), digest);
    }
}

#[test]
fn a_wheel_pick_drives_only_that_wheel_in_the_viewport_and_keeps_details_optional() {
    let (_dir, ctx, mut editor) = room();
    let digest = editor.document().unwrap().digest();
    play_room(&ctx, &mut editor);
    let at = on_body(&editor, "rover/right/wheel");
    for down in [true, false] {
        mouse_button(&ctx, &mut editor, at, down);
    }
    let axis: Address = "rover/right/axle".parse().unwrap();
    assert_eq!(
        editor.run.inspector.selection,
        Some(crate::run_ui::Selection::Actuation(axis.clone()))
    );
    let buttons = ui::frame(&ctx, &mut editor, vec![]);
    assert!(
        !buttons.contains_key("Close analysis"),
        "simple pick obscured the room"
    );
    let drive = buttons["Hold to drive actuator"];
    assert!(editor.canvas.contains(drive));
    assert_ne!(buttons["Hold to drive"], drive);
    assert!(buttons.contains_key("Target speed"));
    assert!(buttons.contains_key("Inspect"));
    mouse_button(&ctx, &mut editor, drive, true);
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut since = None;
    loop {
        next(&ctx, &mut editor, deadline);
        assert!(editor.run.input.is_some());
        let Some(obs) = editor.run.state.observation.as_ref() else {
            continue;
        };
        assert_eq!(
            obs.actuation[&"rover/left/axle".parse::<Address>().unwrap()].target,
            None
        );
        if obs.actuation[&axis].target.is_some() {
            if obs.time_ns - *since.get_or_insert(obs.time_ns) > 600_000_000 {
                break;
            }
        } else {
            assert!(since.is_none());
        }
    }
    mouse_button(&ctx, &mut editor, drive, false);
    wait_for_targets(&ctx, &mut editor, false);
    ui::click(&ctx, &mut editor, "Inspect");
    let details = ui::frame(&ctx, &mut editor, vec![]);
    assert!(
        details.contains_key("Close analysis") && details.contains_key("Hold to drive actuator")
    );
    assert!(!details.contains_key("Clear viewport selection"));
    assert_eq!(editor.document().unwrap().digest(), digest);
}

fn mouse_button(ctx: &egui::Context, editor: &mut Editor, at: egui::Pos2, down: bool) {
    ui::frame(ctx, editor, vec![egui::Event::PointerMoved(at)]);
    ui::frame(ctx, editor, pointer(at, down));
}

#[test]
fn inspecting_a_manual_run_keeps_one_panel_and_edit_start_follows_the_picked_object() {
    let (_dir, ctx, mut editor) = room();
    ui::click(&ctx, &mut editor, "Play");
    let deadline = Instant::now() + Duration::from_secs(12);
    while editor.run.state.mode != super::Mode::Running || editor.run.preparing {
        next(&ctx, &mut editor, deadline);
    }
    let digest = editor.document().unwrap().digest();
    let controls = ui::frame(&ctx, &mut editor, vec![]);
    assert!(ui::structure_rect(&ctx).contains(controls["Orange crate"]));
    ui::click(&ctx, &mut editor, "Orange crate");
    let visible = ui::frame(&ctx, &mut editor, vec![]);
    assert!(
        !visible.contains_key("Name in room"),
        "A live pick must not open the object editor"
    );
    assert!(visible.contains_key("Close analysis"));
    for retired in ["Execution", "Driver logs", "Signals"] {
        assert!(
            !visible.contains_key(retired),
            "{retired} has no other page in manual playback"
        );
    }
    assert_eq!(editor.run.subject.as_ref().unwrap().as_str(), "rover");
    ui::click(&ctx, &mut editor, "Edit start");
    assert_eq!(editor.selected().unwrap().as_str(), "crate");
    assert!(!ui::frame(&ctx, &mut editor, vec![]).contains_key("Close analysis"));
    ui::click(&ctx, &mut editor, "Rover");
    assert_eq!(editor.selected().unwrap().as_str(), "rover");
    ui::click(&ctx, &mut editor, "Back to run");
    // A user who pinned the detailed panel keeps it until explicitly closed.
    if editor.run.inspector.open {
        ui::click(&ctx, &mut editor, "Close analysis");
    }
    let body: Address = "crate/box".parse().unwrap();
    crate::run_ui::select_body(&mut editor, body, false);
    let visible = ui::frame(&ctx, &mut editor, vec![]);
    assert!(visible.contains_key("Inspect") && !visible.contains_key("Close object editor"));
    assert!(!visible.contains_key("Close analysis"));
    ui::click(&ctx, &mut editor, "Edit starting placement");
    assert_eq!(editor.selected().unwrap().as_str(), "crate");
    ui::click(&ctx, &mut editor, "Move");
    assert!(crate::workbench::spatial::move_task_active(&editor));
    ui::click(&ctx, &mut editor, "Cancel");
    ui::click(&ctx, &mut editor, "Back to run");
    assert_eq!(editor.run.state.mode, super::Mode::Paused);
    assert_eq!(editor.document().unwrap().digest(), digest);
}

#[test]
fn edit_start_moves_the_already_selected_crate_and_play_changes_replaces_only_the_capture() {
    let (_dir, ctx, mut editor) = room();
    ui::click(&ctx, &mut editor, "Play");
    let deadline = Instant::now() + Duration::from_secs(12);
    while editor
        .run
        .state
        .observation
        .as_ref()
        .is_none_or(|o| o.time_ns < 300_000_000)
    {
        next(&ctx, &mut editor, deadline);
    }
    let before = editor.document().unwrap().digest();
    let original = editor.run.state.prepared.clone().unwrap();
    ui::click(&ctx, &mut editor, "Edit start");
    assert!(editor.run.editing_start);
    assert_eq!(editor.run.state.mode, super::Mode::Paused);
    ui::click(&ctx, &mut editor, "Orange crate");
    let position = |editor: &Editor| {
        editor
            .document()
            .unwrap()
            .definition()
            .children()
            .iter()
            .find(|c| c.id.as_str() == "crate")
            .unwrap()
            .pose
            .position
    };
    assert_eq!(position(&editor), [0.58, 0.06, 0.15]);
    for apply in [false, true] {
        ui::click(&ctx, &mut editor, "Move");
        assert!(crate::workbench::spatial::move_task_active(&editor));
        let labels = ui::frame(&ctx, &mut editor, vec![]);
        assert!(
            labels.contains_key("Drag a handle in the room or enter the starting position here.")
        );
        assert!(crate::workbench::spatial::draft_status(&editor).is_none());
        if !apply {
            set_y(&ctx, &mut editor, "abc");
            let invalid = ui::frame(&ctx, &mut editor, vec![]);
            let message = invalid
                .keys()
                .find(|label| label.starts_with("Position Y · Enter a number"))
                .expect("position errors should identify the invalid axis and the correction");
            assert!(invalid[message].y > invalid["Position Y mm"].y);
            assert!(invalid[message].y < invalid["Rotation XYZ X deg"].y);
            for down in [true, false] {
                ui::frame(&ctx, &mut editor, pointer(invalid["Apply"], down));
            }
            assert!(crate::workbench::spatial::move_task_active(&editor));
            assert_eq!(editor.document().unwrap().digest(), before);
        }
        set_y(&ctx, &mut editor, "-390");
        let labels = ui::frame(&ctx, &mut editor, vec![]);
        assert!(
            !labels
                .keys()
                .any(|label| label.starts_with("Position Y · "))
        );
        assert_eq!(editor.document().unwrap().digest(), before);
        ui::click(&ctx, &mut editor, if apply { "Apply" } else { "Cancel" });
        if !apply {
            assert_eq!(editor.document().unwrap().digest(), before);
        }
    }
    assert_eq!(position(&editor), [0.58, -0.39, 0.15]);
    assert!(editor.session.as_mut().unwrap().undo().unwrap());
    editor.refresh().unwrap();
    assert_eq!(editor.document().unwrap().digest(), before);
    assert!(editor.session.as_mut().unwrap().redo().unwrap());
    editor.refresh().unwrap();
    let edited = editor.document().unwrap().digest();
    let labels = ui::frame(&ctx, &mut editor, Vec::new());
    for name in ["Reset run", "Play changes", "Back to run"] {
        assert!(
            labels.contains_key(name),
            "{name} missing. {:?}",
            labels.keys()
        );
    }
    ui::click(&ctx, &mut editor, "Reset run");
    while editor.run.state.resetting || editor.run.state.observation.as_ref().unwrap().time_ns > 0 {
        next(&ctx, &mut editor, deadline);
    }
    assert!(Arc::ptr_eq(
        &original,
        editor.run.state.prepared.as_ref().unwrap()
    ));
    assert_eq!(editor.document().unwrap().digest(), edited);
    ui::click(&ctx, &mut editor, "Edit start");
    ui::click(&ctx, &mut editor, "Play changes");
    while editor.run.preparing
        || editor.run.state.mode != super::Mode::Running
        || editor.run.state.observation.as_ref().unwrap().time_ns < 300_000_000
    {
        next(&ctx, &mut editor, deadline);
    }
    let updated = editor.run.state.prepared.as_ref().unwrap();
    assert_eq!(updated.root.root().digest(), edited);
    assert!(!editor.run.editing_start);
    assert!(!crate::run_ui::source_changed(&editor));
    let (a, rgb) = step_to_image(original);
    let (b, shifted) = step_to_image(updated.clone());
    assert_eq!(a.time_ns, b.time_ns);
    assert_ne!(rgb, shifted);
    assert!(crate_column(&b).1 > crate_column(&a).1 + 3.);
    assert!(ui::frame(&ctx, &mut editor, vec![]).contains_key("Open camera"));
}

/// Give the worker time to publish a step. Old observations legitimately describe
/// the interval that ended before the release.
fn wait_for_targets(ctx: &egui::Context, editor: &mut Editor, commanded: bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        next(ctx, editor, deadline);
        if let Some(obs) = &editor.run.state.observation
            && obs.actuation.len() == 2
            && obs
                .actuation
                .values()
                .all(|motor| motor.target.is_some() == commanded)
        {
            break;
        }
    }
    assert_eq!(editor.run.input.is_some(), commanded);
}

fn press_again(ctx: &egui::Context, editor: &mut Editor) -> egui::Pos2 {
    let at = ui::frame(ctx, editor, Vec::new())["Hold to drive"];
    ui::frame(ctx, editor, vec![egui::Event::PointerMoved(at)]);
    ui::frame(ctx, editor, pointer(at, true));
    wait_for_targets(ctx, editor, true);
    at
}

#[test]
fn the_viewport_alone_controls_motion_and_camera_without_requiring_sidebars() {
    let (_dir, ctx, mut editor) = room();
    ui::click(&ctx, &mut editor, "Hide Browser");
    let view = editor.view.clone();
    let source = editor.document().unwrap().digest();
    let axes: [Address; 2] = ["rover/left/axle", "rover/right/axle"].map(|v| v.parse().unwrap());
    for (name, expected) in [
        ("Reverse", [-1.4, 1.4]),
        ("Turn left", [-1.4, -1.4]),
        ("Turn right", [1.4, 1.4]),
    ] {
        let at = ui::frame(&ctx, &mut editor, vec![])[name];
        assert!(editor.canvas.contains(at));
        ui::frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(at)]);
        ui::frame(&ctx, &mut editor, pointer(at, true));
        wait_for_targets(&ctx, &mut editor, true);
        let obs = editor.run.state.observation.as_ref().unwrap();
        assert_eq!(
            axes.each_ref()
                .map(|axis| obs.actuation[axis].target.unwrap().1),
            expected
        );
        ui::frame(&ctx, &mut editor, pointer(at, false));
        wait_for_targets(&ctx, &mut editor, false);
    }
    let at = ui::frame(&ctx, &mut editor, vec![])["Hold to drive"];
    ui::click(&ctx, &mut editor, "Depth");
    ui::click(&ctx, &mut editor, "Hide camera preview");
    let actions = ui::frame(&ctx, &mut editor, vec![]);
    assert!(!actions.contains_key("Open camera"));
    assert_eq!(actions["Hold to drive"], at);
    ui::click(&ctx, &mut editor, "Show camera preview");
    ui::click(&ctx, &mut editor, "Hide drive controls");
    let actions = ui::frame(&ctx, &mut editor, vec![]);
    assert!(!actions.contains_key("Hold to drive"));
    assert!(actions.contains_key("Open camera"));
    ui::click(&ctx, &mut editor, "Show drive controls");
    assert_eq!(ui::frame(&ctx, &mut editor, vec![])["Hold to drive"], at);
    assert!(editor.run.input.is_none());
    assert!(editor.run.inspector.selection.is_none());
    assert!(editor.view == view);
    assert_eq!(editor.document().unwrap().digest(), source);
}

#[test]
fn escape_focus_loss_and_a_stalled_view_require_a_new_press() {
    let (_dir, ctx, mut editor) = room();
    let at = hold_drive(&ctx, &mut editor);
    wait_for_targets(&ctx, &mut editor, true);
    let escape = |pressed| egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    ui::frame(&ctx, &mut editor, vec![escape(true)]);
    ui::frame(&ctx, &mut editor, vec![escape(false)]);
    wait_for_targets(&ctx, &mut editor, false);
    ui::frame(&ctx, &mut editor, pointer(at, false));

    let at = press_again(&ctx, &mut editor);
    ctx.run_ui(
        egui::RawInput {
            focused: false,
            ..Default::default()
        },
        |ui| {
            crate::workbench::show(
                ui.ctx(),
                &mut editor,
                &mut bevy_egui::EguiClipboard::default(),
            )
        },
    )
    .drop_without_applying_deltas();
    wait_for_targets(&ctx, &mut editor, false);
    ui::frame(&ctx, &mut editor, pointer(at, false));

    let at = press_again(&ctx, &mut editor);
    // No UI renewal. The physics worker must drop the lease even while a
    // window is unresponsive. Repainting it cannot re-arm a stale press.
    std::thread::sleep(Duration::from_millis(300));
    editor.poll();
    assert!(
        editor
            .run
            .state
            .observation
            .as_ref()
            .unwrap()
            .actuation
            .values()
            .all(|motor| motor.target.is_none())
    );
    wait_for_targets(&ctx, &mut editor, false);
    ui::frame(&ctx, &mut editor, pointer(at, false));
}

#[test]
fn pause_replay_reset_and_tab_switch_cannot_rearm_a_held_control() {
    use super::{Mode, PlaybackAction};
    use crate::app::Intent;
    let (_dir, ctx, mut editor) = room();
    let entry = editor.active.clone().unwrap();
    let at = hold_drive(&ctx, &mut editor);
    wait_for_targets(&ctx, &mut editor, true);
    let deadline = Instant::now() + Duration::from_secs(12);
    while editor.run.replay.bounds().is_none() {
        next(&ctx, &mut editor, deadline);
    }
    editor.run.action(PlaybackAction::Pause).unwrap();
    while editor.run.state.mode != Mode::Paused {
        next(&ctx, &mut editor, deadline);
    }
    assert!(editor.run.input.is_none());
    editor.run.action(PlaybackAction::Resume).unwrap();
    while editor.run.state.mode != Mode::Running {
        next(&ctx, &mut editor, deadline);
    }
    wait_for_targets(&ctx, &mut editor, false);
    ui::frame(&ctx, &mut editor, pointer(at, false));

    let at = press_again(&ctx, &mut editor);
    editor.run.review(0, false).unwrap();
    assert!(editor.run.replay.active());
    assert!(editor.run.action(PlaybackAction::Reset).is_err());
    let displayed = editor.run.replay.time().unwrap();
    wait_for_targets(&ctx, &mut editor, false);
    assert_eq!(editor.run.replay.time(), Some(displayed));
    assert!(editor.run.state.observation.as_ref().unwrap().time_ns > displayed);
    editor.run.replay.live();
    wait_for_targets(&ctx, &mut editor, false);
    ui::frame(&ctx, &mut editor, pointer(at, false));

    let at = press_again(&ctx, &mut editor);
    let id = editor
        .run
        .state
        .observation
        .as_ref()
        .unwrap()
        .identity
        .clone();
    editor.run.action(PlaybackAction::Reset).unwrap();
    while editor.run.state.observation.as_ref().unwrap().identity == id {
        next(&ctx, &mut editor, deadline);
    }
    wait_for_targets(&ctx, &mut editor, false);
    assert!(
        editor
            .run
            .direct(
                id,
                Some((
                    "rover/left/axle".parse().unwrap(),
                    Direct::Velocity(1.0),
                    Instant::now() + Duration::from_millis(100),
                ))
            )
            .unwrap_err()
            .contains("earlier run")
    );
    ui::frame(&ctx, &mut editor, pointer(at, false));

    let at = press_again(&ctx, &mut editor);
    let id = editor
        .run
        .state
        .observation
        .as_ref()
        .unwrap()
        .identity
        .clone();
    editor.open_in_tab(Intent::Starter).unwrap();
    assert_ne!(editor.active.as_ref(), Some(&entry));
    assert_eq!(editor.run.state.mode, Mode::Stopped);
    assert!(editor.run.input.is_none());
    let until_paused = Instant::now() + Duration::from_secs(2);
    loop {
        editor.poll();
        let tabs = editor.document_tabs();
        let status = tabs
            .iter()
            .find(|tab| tab.path == entry)
            .unwrap()
            .run_status;
        if status == Some("Paused") {
            break;
        }
        assert!(
            Instant::now() < until_paused,
            "parked room still shows {status:?}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    editor.open_in_tab(Intent::Open(entry.clone())).unwrap();
    editor.open_in_tab(Intent::Open(entry)).unwrap();
    assert_eq!(editor.document_tabs().len(), 2);
    while editor.run.state.mode != Mode::Paused {
        next(&ctx, &mut editor, deadline);
    }
    assert!(editor.run.input.is_none());
    assert_eq!(editor.run.state.observation.as_ref().unwrap().identity, id);
    editor.run.action(PlaybackAction::Resume).unwrap();
    wait_for_targets(&ctx, &mut editor, false);
    ui::frame(&ctx, &mut editor, pointer(at, false));
}

#[test]
fn parking_a_manual_run_pauses_queued_resume_and_reset_even_before_the_next_frame() {
    use super::{Mode, PlaybackAction};
    let (_folder, entry) = starter();
    let mut editor = super::qualification_support::editor(desktop(&entry));
    assert_eq!(editor.run.purpose, Purpose::Manual);
    let run = &mut editor.run;
    for reset in [false, true] {
        run.action(PlaybackAction::Resume).unwrap();
        if reset {
            run.action(PlaybackAction::Reset).unwrap();
        }
        run.pause_for_authoring().unwrap();
        let readout = run.worker.inspect();
        assert_eq!(readout.mode, Mode::Paused, "queued reset {reset}");
        assert!(readout.error.is_none(), "{:?}", readout.error);
        run.state = readout;
    }
}

#[test]
fn keyboard_hold_works_and_repeat_events_cannot_start_a_second_command() {
    let (_dir, ctx, mut editor) = room();
    let target = ctx.data(|data| {
        data.get_temp::<BTreeMap<String, u64>>(egui::Id::new("control-test-widget-ids"))
            .unwrap()["Hold to drive"]
    });
    let focus = egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
        action: egui::accesskit::Action::Focus,
        target_tree: egui::accesskit::TreeId::ROOT,
        target_node: egui::accesskit::NodeId(target),
        data: None,
    });
    ui::frame(&ctx, &mut editor, vec![focus]);
    let key = |pressed, repeat| egui::Event::Key {
        key: egui::Key::Space,
        physical_key: None,
        pressed,
        repeat,
        modifiers: egui::Modifiers::NONE,
    };
    for pressed in [true, false] {
        ui::frame(
            &ctx,
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::Space,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            }],
        );
        assert!(editor.run.input.is_none() && !editor.run.preparing);
    }
    ui::frame(&ctx, &mut editor, vec![key(true, false)]);
    assert!(
        editor.run.input.is_some(),
        "focus {:?} expected {target}",
        ctx.memory(|m| m.focused())
    );
    wait_for_targets(&ctx, &mut editor, true);
    editor.run.release_input().unwrap();
    ui::frame(&ctx, &mut editor, vec![key(true, true)]);
    wait_for_targets(&ctx, &mut editor, false);
    ui::frame(&ctx, &mut editor, vec![key(false, false)]);
    ui::frame(&ctx, &mut editor, vec![key(true, false)]);
    wait_for_targets(&ctx, &mut editor, true);
    let enter = |pressed| egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    ui::frame(&ctx, &mut editor, vec![enter(true)]);
    ui::frame(&ctx, &mut editor, vec![key(false, false)]);
    assert!(editor.run.input.is_none(), "Enter extended a Space hold");
    wait_for_targets(&ctx, &mut editor, false);
    ui::frame(&ctx, &mut editor, vec![enter(false)]);
    ui::frame(&ctx, &mut editor, vec![enter(true)]);
    wait_for_targets(&ctx, &mut editor, true);
    ui::frame(&ctx, &mut editor, vec![enter(false)]);
    wait_for_targets(&ctx, &mut editor, false);
}
