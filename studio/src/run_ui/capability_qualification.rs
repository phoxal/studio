//! Physical capability inspection through captured sources, real sampling and the Scene worker.
use super::*;
#[cfg(test)]
use crate::run::PlaybackAction;
use crate::run::qualification_support::{editor, step_editor, sync_editor};
use crate::source::{Edit, SourceDocument};
use crate::ui_qualification::{click, context, frame, frame_size};
use phoxal::model::identity::{InstanceId, ObjectId};
use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};
fn address(name: &str) -> crate::assembly::Address {
    crate::assembly::Address {
        scope: vec![
            InstanceId::new("receiver").unwrap(),
            InstanceId::new("mechanism").unwrap(),
        ],
        object: ObjectId::new(name).unwrap(),
    }
}

fn fixture(powered: bool, driver: bool) -> (tempfile::TempDir, Arc<crate::run::Prepared>) {
    let folder = tempfile::tempdir().unwrap();
    let studio = Path::new(env!("CARGO_MANIFEST_DIR"));
    crate::run::testing::copy(
        &studio.join("../tests/fixtures/capability-inspection"),
        folder.path(),
        &crate::bindings::sdk_directory().unwrap(),
    );
    let scene_path = folder.path().join("scene.xml");
    let path = folder.path().join("receiver.xml");
    let mut source = std::fs::read_to_string(&path).unwrap();
    if !powered {
        // The System selects its sole Battery automatically. Keep it empty without the Dock.
        source = source.replace("initial_j=\"100\"", "initial_j=\"0\"");
        let scene = SourceDocument::parse(&std::fs::read_to_string(&scene_path).unwrap())
            .unwrap()
            .apply(&Edit::Remove(ObjectId::new("dock").unwrap()))
            .unwrap();
        std::fs::write(&scene_path, scene.source()).unwrap();
    }
    if !driver {
        source = SourceDocument::parse(&source)
            .unwrap()
            .apply(&Edit::SetDriver(None))
            .unwrap()
            .write();
        let system_path = folder.path().join("system.xml");
        let system = SourceDocument::parse(&std::fs::read_to_string(&system_path).unwrap())
            .unwrap()
            .apply(&Edit::SetSystemHost(None))
            .unwrap();
        std::fs::write(system_path, system.source()).unwrap();
    }
    std::fs::write(path, source).unwrap();
    let prepared = crate::run::Prepared::capture(&scene_path, &AtomicBool::new(false)).unwrap();
    (folder, prepared)
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn physical_capabilities_have_target_owned_read_only_inspection() {
    let (_folder, prepared) = fixture(true, true);
    let mut editor = editor(prepared);
    editor.run.inspector.open = true;
    for _ in 0..8 {
        step_editor(&mut editor);
    }
    let captured = editor.run.state.prepared.clone().unwrap();
    let before = editor.run.state.observation.clone().unwrap();
    assert!(
        before.powered.host_faults.is_empty(),
        "{:?}",
        before.powered.host_faults
    );
    let output = &before.powered.lights[&address("led")];
    assert!(
        output.current_on && output.request_active,
        "actual output {}, request {}, energy {}, deadline {}, time {}",
        output.current_on,
        output.request_active,
        output.energy_j,
        output.valid_until_ns,
        before.time_ns
    );
    let sources = captured
        .root
        .definitions
        .keys()
        .map(|path| (path.clone(), std::fs::read(path).unwrap()))
        .collect::<Vec<_>>();
    let ctx = context();
    frame(&ctx, &mut editor, vec![]);
    click(&ctx, &mut editor, "Toggle Receiver component inspection");
    click(&ctx, &mut editor, "Toggle housing capabilities");
    click(&ctx, &mut editor, "Touch");
    let labels = frame_size(&ctx, &mut editor, vec![], egui::vec2(1024., 720.));
    assert!(labels.contains_key("Contact state"));
    assert!(labels.contains_key("Fresh"));
    assert!(!labels.contains_key("Plunger position"));
    assert_eq!(
        editor.run.inspector.selection,
        Some(Selection::ContactSensor(address("touch")))
    );
    assert_eq!(before.powered.contacts[&address("touch")].value, Some(0.));
    click(&ctx, &mut editor, "Inertial");
    let labels = frame_size(&ctx, &mut editor, vec![], egui::vec2(1024., 720.));
    assert!(labels.contains_key("Angular velocity (°/s)"));
    assert!(labels.contains_key("Specific force (m/s²)"));
    assert!(labels.contains_key("Fresh"));
    assert!(!labels.contains_key("Contact state"));
    click(&ctx, &mut editor, "LED");
    let labels = frame_size(&ctx, &mut editor, vec![], egui::vec2(1024., 720.));
    assert!(labels.contains_key("Current output"));
    assert!(labels.contains_key("Indicator energy"));
    assert!(labels.contains_key("Active"));
    assert!(labels.contains_key("On"));
    assert!(before.powered.lights[&address("led")].current_on);
    assert!(before.powered.lights[&address("led")].energy_j > 0.);
    click(&ctx, &mut editor, "Socket");
    let labels = frame_size(&ctx, &mut editor, vec![], egui::vec2(1024., 720.));
    assert!(labels.contains_key("Canonical Battery"));
    assert!(labels.contains_key("receiver/mechanism/cell"));
    assert!(labels.contains_key("Received by storage"));
    assert!(labels.contains_key("dock/dock"));
    assert!(before.charging[&address("socket")].received_j > 0.);
    for (selection, position) in [
        (Selection::Imu(address("inertial")), [0.03, 0., 0.02]),
        (Selection::Light(address("led")), [0., 0.04, 0.06]),
        (Selection::ChargePort(address("socket")), [0., 0., -0.05]),
    ] {
        let (body, frame) = selection.mounted_frame(&captured.graph).unwrap();
        assert_eq!(body, address("housing"));
        assert_eq!(frame.position, position);
        for candidate in captured.graph.bodies.keys() {
            assert_eq!(
                physical_selection(&captured.graph, &selection, candidate),
                candidate == &body
            );
        }
    }
    let after = editor.run.state.observation.as_ref().unwrap();
    assert_eq!(before.tick, after.tick);
    assert_eq!(before.last_input_sequence, after.last_input_sequence);
    assert_eq!(before.poses, after.poses);
    assert_eq!(before.powered.batteries, after.powered.batteries);
    assert!(Arc::ptr_eq(
        &captured,
        editor.run.state.prepared.as_ref().unwrap()
    ));
    assert!(editor.canvas.width() >= 400.);
    assert!(editor.canvas.height() >= 220.);
    for (path, bytes) in sources {
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
    assert!(!editor.dirty());
    editor.run.inspector.selection = Some(Selection::Light(address("led")));
    step_editor(&mut editor);
    step_editor(&mut editor);
    let expired = editor.run.state.observation.as_ref().unwrap();
    assert_eq!(expired.time_ns, 20_000_000);
    let output = &expired.powered.lights[&address("led")];
    assert!(output.current_on && !output.request_active);
    assert!(
        output.energy_j > 0.,
        "the last lit interval retains its work at the expired request boundary"
    );
    let labels = frame_size(&ctx, &mut editor, vec![], egui::vec2(1024., 720.));
    assert!(labels.contains_key("Retired or expired"));
    assert!(labels.contains_key("On"));
    step_editor(&mut editor);
    assert!(
        editor
            .run
            .state
            .observation
            .as_ref()
            .unwrap()
            .powered
            .lights[&address("led")]
            .current_on,
        "the next actual Driver callback issues a new request"
    );
    editor.run.stop().unwrap();
    sync_editor(&mut editor);
    assert_eq!(editor.run.state.mode, Mode::Stopped);
    editor.run.inspector.selection = Some(Selection::Light(address("led")));
    let labels = frame_size(&ctx, &mut editor, vec![], egui::vec2(1024., 720.));
    assert!(labels.contains_key("Captured run · Read only"));
    assert!(labels.contains_key("Off"));
    assert!(!labels.contains_key("Active"));
    assert!(
        !editor
            .run
            .state
            .observation
            .as_ref()
            .unwrap()
            .powered
            .lights[&address("led")]
            .current_on
    );
}

#[test]
fn unpowered_capability_inspection_shows_unavailable_contact_and_imu_samples() {
    let (_folder, prepared) = fixture(false, false);
    let mut editor = editor(prepared);
    editor.run.inspector.open = true;
    for _ in 0..3 {
        step_editor(&mut editor);
    }
    editor.run.action(PlaybackAction::Pause).unwrap();
    sync_editor(&mut editor);
    let before = editor.run.state.observation.clone().unwrap();
    assert_eq!(before.powered.contacts[&address("switch")].value, None);
    let ctx = context();
    for selection in [
        Selection::ContactSensor(address("switch")),
        Selection::ContactSensor(address("touch")),
        Selection::Imu(address("inertial")),
    ] {
        editor.run.inspector.selection = Some(selection);
        frame(&ctx, &mut editor, vec![]);
        let labels = frame_size(&ctx, &mut editor, vec![], egui::vec2(1024., 720.));
        assert!(labels.contains_key("Unpowered"));
        assert!(labels.contains_key("Unavailable"));
        assert!(!labels.contains_key("Pressed"));
        assert!(!labels.contains_key("Detected"));
        assert!(!labels.contains_key("Specific force (m/s²)"));
    }
    editor.run.inspector.selection = Some(Selection::Light(address("led")));
    let labels = frame_size(&ctx, &mut editor, vec![], egui::vec2(1024., 720.));
    assert!(labels.contains_key("Unpowered"));
    assert!(labels.contains_key("Current output") && labels.contains_key("Off"));
    assert!(!labels.contains_key("Hold to illuminate"));
    assert!(labels.contains_key("Admitted request"));
    assert!(labels.contains_key("None"));
    assert!(!labels.contains_key("Retired or expired"));
    assert!(!labels.contains_key("Request deadline"));
    assert_eq!(
        before.tick,
        editor.run.state.observation.as_ref().unwrap().tick
    );
    assert_eq!(
        before.poses,
        editor.run.state.observation.as_ref().unwrap().poses
    );
    assert!(!editor.dirty());
}

#[test]
fn capability_frames_and_highlights_follow_the_capture_not_authored_edits() {
    let (folder, prepared) = fixture(true, false);
    assert!(prepared.powered.hosts.is_empty());
    let selection = Selection::Imu(address("inertial"));
    let original = selection.mounted_frame(&prepared.graph).unwrap();
    let mut model = prepared
        .graph
        .assembly(&address("inertial").scope)
        .unwrap()
        .imus[0]
        .clone();
    model.body = address("slider").object;
    model.pose.position = [0., 0.01, 0.03];
    let path = folder.path().join("receiver.xml");
    let doc = SourceDocument::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let changed = doc.apply(&Edit::SetImu(model)).unwrap();
    std::fs::write(path, changed.source()).unwrap();
    let next =
        crate::run::Prepared::capture(&folder.path().join("scene.xml"), &AtomicBool::new(false))
            .unwrap();
    assert_eq!(selection.mounted_frame(&prepared.graph), Some(original));
    let (target, frame) = selection.mounted_frame(&next.graph).unwrap();
    assert_eq!(target, address("slider"));
    assert_eq!(frame.position, [0., 0.01, 0.03]);
    for candidate in prepared.graph.bodies.keys() {
        assert_eq!(
            physical_selection(&prepared.graph, &selection, candidate),
            candidate == &address("housing")
        );
        assert_eq!(
            physical_selection(&next.graph, &selection, candidate),
            candidate == &address("slider")
        );
    }
}

#[test]
fn stopped_light_shows_the_recorded_output_without_an_inactive_control() {
    let (_folder, prepared) = fixture(true, false);
    let mut editor = editor(prepared);
    step_editor(&mut editor);
    editor.run.stop().unwrap();
    sync_editor(&mut editor);
    editor.run.inspector.open = true;
    editor.run.inspector.selection = Some(Selection::Light(address("led")));
    let ctx = context();
    let size = egui::vec2(1024., 720.);
    frame_size(&ctx, &mut editor, vec![], size);
    let labels = frame_size(&ctx, &mut editor, vec![], size);
    assert!(
        labels.contains_key("Captured run · Read only"),
        "{labels:?}"
    );
    assert!(labels.contains_key("Current output"), "{labels:?}");
    assert!(labels.contains_key("Off"));
    assert!(!labels.contains_key("Hold to illuminate"));
    assert!(!labels.contains_key("Light details"));
}
