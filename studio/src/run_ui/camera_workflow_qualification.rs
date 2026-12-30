use crate::run::Mode;
use crate::ui_qualification::{click, context, frame, frame_size};
use crate::{app::Editor, powered::HostMode};
use bevy_egui::egui;
use std::time::{Duration, Instant};

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn camera_inspection_preserves_full_resolution_and_stopped_capture() {
    let example = "examples/perception/native-camera";
    let directory = tempfile::tempdir().unwrap();
    crate::run::testing::copy_repository_paths(
        directory.path(),
        &[
            example,
            "library/behaviors/battery-reserve",
            "library/behaviors/depth-obstacle",
        ],
    );
    let scene = directory.path().join(example).join("scene.xml");
    let before = std::fs::read(&scene).unwrap();
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(&scene).unwrap());
    let ctx = context();

    click(&ctx, &mut editor, "Run options");
    click(&ctx, &mut editor, "Installed programs");
    click(&ctx, &mut editor, "Play");
    let deadline = Instant::now() + Duration::from_secs(180);
    while editor
        .run
        .state
        .observation
        .as_ref()
        .is_none_or(|observation| observation.time_ns < 34_000_000)
    {
        editor.poll();
        assert!(editor.run.error.is_none(), "{:?}", editor.run.error);
        assert!(Instant::now() < deadline, "Simulation did not advance");
        std::thread::sleep(Duration::from_millis(2));
    }
    click(&ctx, &mut editor, "Pause");
    assert_eq!(editor.run.state.mode, Mode::Paused);
    assert_eq!(editor.run.host_mode(), HostMode::LinuxVm);
    assert_eq!(
        editor.run.state.prepared.as_ref().unwrap().purpose,
        crate::run::Purpose::Programs
    );
    assert!(
        editor
            .run
            .state
            .observation
            .as_ref()
            .unwrap()
            .powered
            .host_faults
            .is_empty()
    );

    if !frame(&ctx, &mut editor, vec![]).contains_key("Toggle Camera module inspection") {
        click(&ctx, &mut editor, "Toggle bench inspection");
    }
    if !frame(&ctx, &mut editor, vec![]).contains_key("Toggle housing capabilities") {
        click(&ctx, &mut editor, "Toggle Camera module inspection");
    }
    click(&ctx, &mut editor, "Toggle housing capabilities");
    click(&ctx, &mut editor, "Full-resolution RGB");
    let panel = frame_size(&ctx, &mut editor, vec![], egui::vec2(1280., 800.));
    for label in [
        "Simulated RGB frame",
        "Simulated camera frame",
        "1920 × 1080",
        "Paused frame",
        "Fresh when paused",
        "Sample time",
    ] {
        assert!(
            panel.contains_key(label),
            "Missing {label} in the camera inspector"
        );
    }
    assert!(!panel.contains_key("Select a Solid or capability to see its signals."));
    assert!(panel.contains_key("Paused"));
    let millis = editor.run.state.observation.as_ref().unwrap().time_ns / 1_000_000;
    let elapsed = format!(
        "{:02}:{:02}.{:03}",
        millis / 60_000,
        millis / 1000 % 60,
        millis % 1000
    );
    assert!(
        panel.contains_key(&elapsed),
        "Missing elapsed simulation time {elapsed}"
    );
    click(&ctx, &mut editor, "Expand frame");
    assert!(editor.analysis.camera.is_some());
    let expanded = context();
    let output = expanded.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(880., 604.),
            )),
            focused: true,
            ..Default::default()
        },
        |ui| super::camera_view::detached(ui.ctx(), &editor),
    );
    assert!(
        output
            .textures_delta
            .set
            .values()
            .flatten()
            .any(|delta| delta.image.size() == [1920, 1080]),
        "The expanded viewer must upload the original RGB buffer."
    );
    output.drop_without_applying_deltas();
    click(&ctx, &mut editor, "Depth");
    let panel = frame_size(&ctx, &mut editor, vec![], egui::vec2(1024., 640.));
    for label in [
        "Simulated depth frame",
        "64 × 40",
        "0.02–5 m",
        "Black · no return",
    ] {
        assert!(
            panel.contains_key(label),
            "Missing {label} in the compact depth inspector"
        );
    }

    click(&ctx, &mut editor, "Stop");
    assert_eq!(editor.run.state.mode, Mode::Stopped);
    let stopped = frame(&ctx, &mut editor, vec![]);
    assert!(stopped.contains_key("Recorded frame"));
    assert!(stopped.contains_key("Fresh at capture"));
    assert!(!stopped.contains_key("Live frame"));
    super::camera_view::reconcile(&ctx, &mut editor, false);
    assert!(editor.analysis.camera.is_none());
    assert_eq!(std::fs::read(scene).unwrap(), before);
}
