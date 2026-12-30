//! Captured execution inspection uses the actual worker and ordinary Cargo Drivers.
use super::*;
use crate::resources::Scope;
use crate::run::qualification_support::{editor, step_editor, sync_editor};
use crate::ui_qualification::{click, context, frame, frame_size};
use phoxal::model::identity::InstanceId;
use std::sync::{Arc, atomic::AtomicBool};

#[test]
fn a_new_motor_speed_in_the_inspector_invalidates_the_prior_motion_check() {
    use std::time::{Duration, Instant};
    let (_folder, path) = crate::run::testing::starter();
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
    let ctx = context();
    click(&ctx, &mut editor, "Play");
    let deadline = Instant::now() + Duration::from_secs(10);
    while editor.run.preparing
        || editor.run.state.resetting
        || editor.run.state.mode != Mode::Running
        || editor
            .run
            .state
            .observation
            .as_ref()
            .is_none_or(|o| o.time_ns < 500_000_000)
    {
        editor.poll();
        frame(&ctx, &mut editor, vec![]);
        assert!(Instant::now() < deadline, "{:?}", editor.run.error);
        std::thread::sleep(Duration::from_millis(5));
    }
    click(&ctx, &mut editor, "Device controls");
    while !frame(&ctx, &mut editor, vec![]).contains_key("Check alignment") {
        editor.poll();
        assert!(Instant::now() < deadline, "Device controls must expand");
        std::thread::sleep(Duration::from_millis(5));
    }
    click(&ctx, &mut editor, "Left hub motor");
    ctx.style_mut_of(ctx.theme(), |style| {
        style.scroll_animation = egui::style::ScrollAnimation::none();
    });
    click(&ctx, &mut editor, "Check motion");
    loop {
        editor.poll();
        let labels = frame(&ctx, &mut editor, vec![]);
        if labels.contains_key("Motion check results") {
            break;
        }
        assert!(Instant::now() < deadline, "{:?}", labels.keys());
        std::thread::sleep(Duration::from_millis(5));
    }
    for _ in 0..4 {
        frame(&ctx, &mut editor, vec![]);
    }
    let visible = frame(&ctx, &mut editor, vec![]);
    let power = visible
        .iter()
        .find(|(text, _)| text.starts_with("Under power"))
        .unwrap()
        .1;
    let heading = visible["Motion check results"];
    assert!(
        power.y < 856. && heading.y < power.y && heading.y > 112.,
        "The check finished out of sight at {heading:?}, {power:?}"
    );
    // The device inspector edits the same value between two sidebar frames.
    let axis = "rover/left/axle".parse().unwrap();
    editor.run.inspector.manual.motor(&axis, 20.).1 = -0.5;
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(!labels.contains_key("Motion check results"));
}

fn fixture() -> (tempfile::TempDir, Arc<crate::run::Prepared>) {
    fixture_with_brake(false)
}
fn fixture_with_brake(brake: bool) -> (tempfile::TempDir, Arc<crate::run::Prepared>) {
    let folder = tempfile::tempdir().unwrap();
    let rover = crate::run::testing::copy_rover(folder.path());
    let path = rover.join("components/drive/driver/simulation/src/lib.rs");
    let source = std::fs::read_to_string(&path).unwrap();
    let signature = "fn tick(&mut self, context: &mut Context<'_>) -> Result<(), Error> {";
    assert!(source.contains(signature));
    let mut source = source.replace(
        signature,
        &format!(
            "{signature}\ncontext.log(phoxal::driver::Level::Info,\"wheel observation record\")?;"
        ),
    );
    if brake {
        let path = rover.join("components/drive/component.xml");
        let component = std::fs::read_to_string(&path).unwrap();
        std::fs::write(
            &path,
            component.replace(
                "</joint>",
                "<brake damping=\"0.2\" max_torque=\"1\"/></joint>",
            ),
        )
        .unwrap();

        let idle = "return self.clear(context);";
        assert!(source.contains(idle));
        source = source.replacen(
            idle,
            "return RotationalActuation::binding(\"axle\").request(context, Torque(1.5));",
            1,
        );
    }
    std::fs::write(path, source).unwrap();
    let prepared =
        crate::run::Prepared::capture(&rover.join("scene.xml"), &AtomicBool::new(false)).unwrap();
    (folder, prepared)
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn runtime_connections_follow_components_and_reveal_the_exact_occurrence() {
    let folder = tempfile::tempdir().unwrap();
    const TWIN_ARMS: &str = "examples/robotics/twin-arm";
    crate::run::testing::copy_repository_paths(
        folder.path(),
        &[
            TWIN_ARMS,
            "examples/hardware-benches/tt-flywheel-bench/behaviors/spin",
            "library/components/motion-and-mechanics/tt-gearmotor",
        ],
    );
    let scene = folder.path().join(TWIN_ARMS).join("scene.xml");
    let prepared = crate::run::Prepared::capture(&scene, &AtomicBool::new(false)).unwrap();
    let mut editor = editor(prepared);
    let ctx = context();

    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels["Right arm"].y < labels["Connections"].y);
    assert!(!labels.contains_key("right_mount"));
    click(&ctx, &mut editor, "Connections");
    click(&ctx, &mut editor, "right_mount");
    let selected = editor.run.inspector.selection.clone().unwrap();
    assert!(matches!(&selected, Selection::Joint(address)
        if address.scope.iter().map(InstanceId::as_str).eq(["rig"])
            && address.object.as_str() == "right_mount"));
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("right_mount · Attachment"));
    assert!(labels.contains_key("View from parent body"));
    click(&ctx, &mut editor, "Connections");
    assert!(!frame(&ctx, &mut editor, vec![]).contains_key("right_mount"));
    assert_eq!(editor.run.inspector.selection, Some(selected));

    let nested = crate::assembly::Address {
        scope: ["rig", "right_arm"]
            .map(|id| InstanceId::new(id).unwrap())
            .to_vec(),
        object: phoxal::model::identity::ObjectId::new("link_mount").unwrap(),
    };
    editor.run.inspector.selection = Some(Selection::Joint(nested.clone()));
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels["link_mount"].y > labels["Right arm"].y);
    assert!(!labels.contains_key("right_mount"));
    click(&ctx, &mut editor, "link_mount");
    assert_eq!(
        editor.run.inspector.selection,
        Some(Selection::Joint(nested))
    );
    assert!(!editor.source_dirty());
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn programmed_inputs_open_on_request_beside_the_simulation() {
    let (_folder, prepared) = crate::run::testing::fixture();
    let mut editor = editor(prepared);
    let ctx = context();
    let compact = egui::vec2(1280., 720.);
    for _ in 0..3 {
        let labels = frame_size(&ctx, &mut editor, vec![], compact);
        assert!(labels.contains_key("Controller inputs"));
        assert!(!labels.contains_key("Collapse Controller"));
    }
    click(&ctx, &mut editor, "drive");
    for _ in 0..3 {
        frame_size(&ctx, &mut editor, vec![], compact);
    }
    let labels = frame_size(&ctx, &mut editor, vec![], compact);
    for key in ["Collapse Controller", "History", "Hold to apply"] {
        let control = labels[key];
        assert!(
            control.y > editor.canvas.top() && control.x > editor.canvas.right(),
            "{key} at {control:?} overlaps the simulation in {:?}",
            editor.canvas,
        );
    }
    assert!(labels.contains_key("Resume to use the Controller."));
    assert_eq!(editor.run.state.mode, crate::run::Mode::Paused);
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn grab_keeps_the_selected_robot_and_temporarily_clears_the_inspector() {
    let (_folder, prepared) = fixture();
    let mut editor = editor(prepared);
    let robot = phoxal::model::identity::ObjectId::new("rover").unwrap();
    editor.select(robot.clone());
    let ctx = context();
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(!labels.contains_key("Close analysis"));
    crate::run_ui::select_root(&mut editor);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(
        labels.contains_key("Program execution ready") && labels.contains_key("Close analysis")
    );

    click(&ctx, &mut editor, "Grab");
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(!labels.contains_key("Close analysis"));
    assert!(labels.contains_key("Drag a body · Step or Resume to apply"));
    assert_eq!(editor.selected(), Some(&robot));

    let captured = editor.run.state.observation.as_ref().unwrap();
    let chassis = captured
        .poses
        .keys()
        .find(|address| {
            address
                .scope
                .iter()
                .map(InstanceId::as_str)
                .eq(["rover", "chassis"])
                && address.object.as_str() == "body"
        })
        .unwrap();
    editor.view.pivot = captured.poses[chassis].position;
    editor.view.distance = 1.5;
    let press = editor.canvas.center();
    let target = press + egui::vec2(-90., 25.);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(
        &ctx,
        &mut editor,
        vec![egui::Event::PointerMoved(press), button(press, true)],
    );
    let labels = frame(&ctx, &mut editor, vec![]);
    let held = editor.run.grabbed.as_ref().expect("press captures a body");
    assert!(held.movable && !held.dragging);
    assert!(
        labels
            .keys()
            .any(|s| s.ends_with(" · Drag, then Step or Resume")),
        "{labels:?}"
    );

    frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(target)]);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(
        editor
            .run
            .grabbed
            .as_ref()
            .is_some_and(|body| body.dragging)
    );
    assert!(
        labels
            .keys()
            .any(|s| s.ends_with(" · Grab queued · Step or Resume")),
        "{labels:?}"
    );

    frame(&ctx, &mut editor, vec![button(target, false)]);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(editor.run.grabbed.is_none());
    assert!(!editor.run.state.observation.as_ref().unwrap().grab_pending);
    assert!(!labels.keys().any(|s| s.contains("Grab queued")));
    assert!(
        labels
            .keys()
            .any(|s| s == "Drag a body · Step or Resume to apply"
                || s.ends_with(" · Drag, then Step or Resume")),
        "{labels:?}"
    );

    click(&ctx, &mut editor, "Select");
    assert!(frame(&ctx, &mut editor, vec![]).contains_key("Program execution ready"));
    assert_eq!(editor.selected(), Some(&robot));
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn captured_driver_and_host_inspection_preserves_ownership_scope_and_execution() {
    let (_folder, prepared) = fixture();
    let scope: Scope = ["rover", "left"]
        .map(|id| InstanceId::new(id).unwrap())
        .to_vec();
    let mut editor = editor(prepared);
    editor.run.inspector.open = true;
    editor.run.inspector.selection = Some(Selection::Occurrence(scope[..1].to_vec()));
    for _ in 0..20 {
        step_editor(&mut editor);
    }
    let source = editor.document().unwrap().digest();
    let observation = editor.run.state.observation.clone().unwrap();
    let captured = editor.run.state.prepared.clone().unwrap();
    let ctx = context();
    frame(&ctx, &mut editor, vec![]);
    click(&ctx, &mut editor, "Toggle left inspection");
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(
        labels.contains_key("Driver"),
        "the captured wheel needs its own Component-owned Driver entry"
    );
    click(&ctx, &mut editor, "Driver");
    let labels = frame(&ctx, &mut editor, vec![]);
    let title = format!("{} · Driver", captured.graph.scope_name(&scope));
    assert!(labels.contains_key(&title));
    assert!(labels.contains_key("Callback period"));
    assert!(
        !labels
            .keys()
            .any(|s| s.contains("wheel observation record"))
    );
    click(&ctx, &mut editor, "Driver logs");
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(
        labels
            .keys()
            .any(|s| s.contains("wheel observation record"))
    );
    assert_eq!(
        editor.run.inspector.selection,
        Some(Selection::Driver(scope.clone()))
    );
    let origin = captured.powered.plan.execution[&scope].clone();
    let body = crate::assembly::Address {
        scope: origin.scope.clone(),
        object: captured.powered.plan.computing[&origin]
            .body
            .clone()
            .unwrap(),
    };
    assert!(
        !scope.starts_with(&origin.scope),
        "the wheel Driver runs outside its Host's physical subtree"
    );
    click(&ctx, &mut editor, "Toggle electronics inspection");
    click(&ctx, &mut editor, "Toggle computing inspection");
    click(&ctx, &mut editor, "Toggle board capabilities");
    click(&ctx, &mut editor, "Computer");
    let selected_host = Selection::Host(origin.clone());
    assert_eq!(editor.run.inspector.selection, Some(selected_host.clone()));
    let host_logs = frame(&ctx, &mut editor, vec![]);
    assert!(
        host_logs
            .keys()
            .any(|s| s.contains("wheel observation record"))
    );
    for wheel in ["left", "right"] {
        assert!(observation.powered.logs.iter().any(|log| {
            log.scope
                .iter()
                .map(InstanceId::as_str)
                .eq(["rover", wheel])
                && log.message == "wheel observation record"
        }));
    }
    click(&ctx, &mut editor, "Signals");
    let labels = frame_size(&ctx, &mut editor, vec![], egui::vec2(1024., 720.));
    assert!(labels.contains_key("Computer · Virtual Host"));
    assert!(labels.contains_key("phoxal.virtual.v1"));
    assert!(labels.contains_key("Program slots"));
    assert!(labels.contains_key("Memory reserved"));
    assert!(labels.contains_key("Available · Paused"));
    assert_eq!(captured.powered.hosts[&origin].slots.len(), 4);
    editor.preferences.inspection_height = 640.;
    let tall_ctx = context();
    let tall = egui::vec2(1440., 1800.);
    frame_size(&tall_ctx, &mut editor, vec![], tall);
    let labels = frame_size(&tall_ctx, &mut editor, vec![], tall);
    let at = labels["Assigned programs"];
    for pressed in [true, false] {
        frame_size(
            &tall_ctx,
            &mut editor,
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            tall,
        );
    }
    let assignments = frame_size(&tall_ctx, &mut editor, vec![], tall);
    for path in ["rover/left", "rover/right"] {
        assert!(
            assignments
                .keys()
                .any(|s| s.starts_with(&format!("{path} · slot "))),
            "reused Driver definitions need their actual occurrence identity: {path}"
        );
    }
    frame_size(&ctx, &mut editor, vec![], egui::vec2(1024., 720.));
    for address in captured.graph.bodies.keys() {
        assert_eq!(
            physical_selection(&captured.graph, &selected_host, address),
            address == &body,
            "Computing selection highlights its physical target only"
        );
    }
    assert!(
        editor.canvas.width() >= 400.,
        "the supported narrow layout retains at least 400 points: {:?}; inspector {}",
        editor.canvas,
        editor.preferences.inspection_height
    );
    assert!(editor.canvas.height() >= 220.);
    assert_eq!(editor.document().unwrap().digest(), source);
    assert!(Arc::ptr_eq(
        &captured,
        editor.run.state.prepared.as_ref().unwrap()
    ));
    let current = editor.run.state.observation.as_ref().unwrap();
    assert_eq!(current.identity, observation.identity);
    assert_eq!(current.tick, observation.tick);
    assert_eq!(current.last_input_sequence, observation.last_input_sequence);
    assert_eq!(current.poses, observation.poses);
    assert_eq!(current.powered.batteries, observation.powered.batteries);
    assert_eq!(current.powered.logs, observation.powered.logs);
    editor.run.stop().unwrap();
    sync_editor(&mut editor);
    assert_eq!(editor.run.state.mode, Mode::Stopped);
    let labels = frame_size(&ctx, &mut editor, vec![], egui::vec2(1024., 720.));
    assert!(labels.contains_key("Finished Run"));
    click(&ctx, &mut editor, "Driver logs");
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(
        labels
            .keys()
            .any(|s| s.contains("wheel observation record"))
    );
    let canvas = editor.canvas;
    let panel = crate::ui::panels::WorkspacePanel::Simulation.bounds(&ctx, canvas);
    assert!(canvas.contains_rect(panel));
    assert!(panel.contains(labels["Close analysis"]));
    click(&ctx, &mut editor, "Close analysis");
    let closed = frame(&ctx, &mut editor, vec![]);
    assert!(closed.contains_key("Environment"));
    assert!(!closed.contains_key("Driver logs"));
    assert!(!closed.contains_key("Close analysis"));
    assert!(!editor.run.inspector.open);
    assert_eq!(
        editor.canvas, canvas,
        "closing the overlay must preserve the viewport"
    );
    click(&ctx, &mut editor, "Run options");
    click(&ctx, &mut editor, "View run data");
    let reopened = frame(&ctx, &mut editor, vec![]);
    assert!(reopened.contains_key("Computer · Virtual Host"));
    assert_eq!(editor.run.inspector.selection, Some(selected_host));
}

#[test]
fn run_data_and_console_can_open_together_in_either_order() {
    let (_folder, prepared) = crate::run::testing::switch_fixture();
    let mut editor = editor(prepared);
    let ctx = context();
    let select = Selection::Occurrence(vec![InstanceId::new("robot").unwrap()]);
    editor.run.inspector.selection = Some(select.clone());
    let observation = editor.run.state.observation.clone().unwrap();
    let open_run_data = |editor: &mut crate::app::Editor| {
        click(&ctx, editor, "Run options");
        click(&ctx, editor, "View run data");
    };
    let both_visible = |editor: &mut crate::app::Editor| {
        let labels = frame(&ctx, editor, vec![]);
        assert!(
            labels.contains_key("Simulation only"),
            "the attached Console hid Run data"
        );
        assert!(
            labels.contains_key("Filter messages"),
            "opening Run data hid the Console"
        );
        assert!(labels.contains_key("Console"));
        assert!(editor.canvas.contains(labels["Simulation only"]));
        assert!(labels["Filter messages"].y > editor.canvas.bottom());
        let console = egui::containers::panel::PanelState::load(&ctx, egui::Id::new("app-console"))
            .unwrap()
            .outer_rect;
        assert_eq!(console.x_range(), ctx.viewport_rect().x_range());
        let inspector = crate::ui::panels::WorkspacePanel::Simulation.bounds(&ctx, editor.canvas);
        assert!(editor.canvas.contains_rect(inspector));
        assert_eq!(editor.run.state.mode, crate::run::Mode::Paused);
        assert!(inspector.bottom() < labels["Resume"].y);
        assert!(labels["Resume"].y < console.top());
    };

    open_run_data(&mut editor);
    click(&ctx, &mut editor, "Driver logs");
    assert!(editor.run.inspector.logs);
    click(&ctx, &mut editor, "Console");
    click(&ctx, &mut editor, "All messages");
    both_visible(&mut editor);
    click(&ctx, &mut editor, "Current issues");
    let problems = frame(&ctx, &mut editor, vec![]);
    assert!(problems.contains_key("Simulation only"));
    assert!(problems.contains_key("No current issues."));
    assert!(!problems.contains_key("Filter messages"));
    assert!(editor.run.inspector.logs);
    click(&ctx, &mut editor, "All messages");
    both_visible(&mut editor);
    open_run_data(&mut editor);
    both_visible(&mut editor);
    assert!(editor.run.inspector.logs);

    click(&ctx, &mut editor, "Close analysis");
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(!labels.contains_key("Simulation only"));
    assert!(labels.contains_key("Filter messages"));
    open_run_data(&mut editor);
    both_visible(&mut editor);
    assert!(!editor.run.inspector.logs);
    click(&ctx, &mut editor, "Console");
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("Simulation only"));
    assert!(!labels.contains_key("Filter messages"));
    assert!(!labels.contains_key("Current issues"));
    assert_eq!(editor.run.inspector.selection, Some(select));
    let current = editor.run.state.observation.as_ref().unwrap();
    assert_eq!(current.identity, observation.identity);
    assert_eq!(current.tick, observation.tick);
    assert_eq!(editor.run.state.mode, Mode::Paused);
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn analysis_can_resize_open_charts_and_detach_without_losing_the_selection() {
    let (_folder, prepared) = fixture();
    let mut editor = editor(prepared);
    let selection = Selection::Occurrence(vec![InstanceId::new("rover").unwrap()]);
    editor.run.inspector.open = true;
    editor.run.inspector.selection = Some(selection.clone());
    let ctx = context();
    let panel = |id| {
        egui::containers::panel::PanelState::load(&ctx, egui::Id::new(id))
            .unwrap_or_else(|| panic!("{id} was not rendered"))
            .outer_rect
    };
    frame(&ctx, &mut editor, vec![]);
    let overlay = |ctx: &egui::Context, canvas| {
        crate::ui::panels::WorkspacePanel::Simulation.bounds(ctx, canvas)
    };
    let rail = overlay(&ctx, editor.canvas);
    let from = rail.left_bottom() + egui::vec2(7., -7.);
    let to = from - egui::vec2(220., 0.);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    for events in [
        vec![egui::Event::PointerMoved(from)],
        vec![button(from, true)],
        vec![egui::Event::PointerMoved(to)],
        vec![button(to, false)],
    ] {
        frame(&ctx, &mut editor, events);
    }
    assert!(overlay(&ctx, editor.canvas).width() > 480.);
    assert!(editor.canvas.width() >= 400.);
    let labels = frame_size(&ctx, &mut editor, vec![], egui::vec2(1280., 800.));
    let bounds = overlay(&ctx, editor.canvas);
    for command in ["Frame all", "Frame selection"] {
        let control = egui::Rect::from_center_size(labels[command], egui::vec2(24., 24.));
        assert!(
            ctx.viewport_rect().contains_rect(control) && !control.intersects(bounds),
            "{command} {control:?} must be accessible beside or above {bounds:?}"
        );
    }
    assert!(bounds.contains(labels["Simulation only"]));
    assert!((labels["Resume"].y - labels["Paused"].y).abs() < 12.);
    let captured = editor.run.state.observation.as_ref().unwrap().clone();
    editor.view.distance = crate::camera::MIN_DISTANCE;
    click(&ctx, &mut editor, "Frame all");
    for body in crate::viewport::bodies(&editor) {
        let bounds = crate::viewport::projected_bounds(&editor, &body).unwrap();
        assert!(editor.canvas.contains_rect(bounds));
    }
    assert_eq!(editor.run.inspector.selection, Some(selection.clone()));
    let current = editor.run.state.observation.as_ref().unwrap();
    assert_eq!(current.identity, captured.identity);
    assert_eq!(current.tick, captured.tick);
    let from = overlay(&ctx, editor.canvas).left_bottom() + egui::vec2(7., -7.);
    let to = from + egui::vec2(80., 0.);
    frame(
        &ctx,
        &mut editor,
        vec![
            button(from, true),
            egui::Event::PointerMoved(to),
            button(to, false),
        ],
    );
    assert!((overlay(&ctx, editor.canvas).left() + 7. - to.x).abs() < 2.);
    let width = overlay(&ctx, editor.canvas).width();
    let preferences = serde_json::to_vec(&editor.preferences.panel_layouts).unwrap();
    editor.preferences.panel_layouts = serde_json::from_slice(&preferences).unwrap();
    let reopened = context();
    frame(&reopened, &mut editor, vec![]);
    let restored = overlay(&reopened, editor.canvas);
    assert!((restored.width() - width).abs() < 2.);
    click(&ctx, &mut editor, "Show Charts");
    let labels = frame(&ctx, &mut editor, vec![]);
    let tray = panel("scenario-results");
    assert!(tray.top() >= editor.canvas.bottom());
    assert!(tray.height() > 30.);
    assert!((overlay(&ctx, editor.canvas).width() - width).abs() < 2.);
    assert!(editor.canvas.contains(labels["Signals"]));
    assert!(labels["Charts"].y > editor.canvas.bottom());
    let current = editor.run.state.observation.as_ref().unwrap();
    assert_eq!(current.identity, captured.identity);
    assert_eq!(current.tick, captured.tick);
    let docked_width = editor.canvas.width();
    click(&ctx, &mut editor, "Collapse bottom panel");
    click(&ctx, &mut editor, "Open in separate window");
    let dock = frame(&ctx, &mut editor, vec![]);
    assert!(
        editor
            .preferences
            .panel_layouts
            .get(crate::analysis_ui::PANEL_ROUTE)
            .detached
    );
    assert!(!dock.contains_key("Signals"));
    assert_eq!(editor.canvas.width(), docked_width);
    assert_eq!(editor.run.inspector.selection, Some(selection));
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn captured_battery_is_inspectable_at_its_physical_target() {
    let (_folder, prepared) = fixture();
    let mut editor = editor(prepared);
    editor.run.inspector.open = true;
    let ctx = context();
    frame(&ctx, &mut editor, vec![]);
    click(&ctx, &mut editor, "Toggle electronics inspection");
    click(&ctx, &mut editor, "Toggle battery inspection");
    click(&ctx, &mut editor, "Toggle case capabilities");
    click(&ctx, &mut editor, "Cell");
    let labels = frame_size(&ctx, &mut editor, vec![], egui::vec2(1024., 720.));
    assert!(labels.contains_key("100.0% charge"));
    assert!(labels.contains_key("Awaiting first energy interval"));
    assert!(!labels.contains_key("Estimated time left"));
    let capture = editor.run.state.prepared.clone().unwrap();
    let origin = capture
        .powered
        .plan
        .batteries
        .keys()
        .next()
        .unwrap()
        .clone();
    let selection = Selection::Battery(origin.clone());
    assert_eq!(editor.run.inspector.selection, Some(selection.clone()));
    for address in capture.graph.bodies.keys() {
        assert_eq!(
            physical_selection(&capture.graph, &selection, address),
            address.scope == origin.scope
                && Some(&address.object) == capture.powered.plan.batteries[&origin].body.as_ref()
        );
    }
    for _ in 0..20 {
        step_editor(&mut editor);
    }
    let before = editor.run.state.observation.clone().unwrap();
    let source = editor.document().unwrap().digest();
    editor.preferences.inspection_height = 640.;
    let tall_ctx = context();
    let tall = egui::vec2(1440., 1800.);
    frame_size(&tall_ctx, &mut editor, vec![], tall);
    let labels = frame_size(&tall_ctx, &mut editor, vec![], tall);
    assert!(labels.contains_key("Power draw"));
    assert!(labels.contains_key("Estimated time left"));
    let at = labels["Consumption by System"];
    for pressed in [true, false] {
        frame_size(
            &tall_ctx,
            &mut editor,
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            tall,
        );
    }
    let labels = frame_size(&tall_ctx, &mut editor, vec![], tall);
    assert!(labels.contains_key("Motors, sensors and lights"));
    assert!(labels.contains_key("Computing"));
    click(&ctx, &mut editor, "Driver logs");
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(
        labels
            .keys()
            .any(|s| s.contains("wheel observation record")),
        "Battery consumer logs show the powered wheel Drivers"
    );
    for wheel in ["left", "right"] {
        let scope = ["rover", wheel].map(|id| InstanceId::new(id).unwrap());
        assert!(selection.includes_driver(&capture, &scope));
        assert!(labels.contains_key(capture.graph.scope_name(&scope)));
        assert!(
            before
                .powered
                .logs
                .iter()
                .any(|log| { log.scope == scope && log.message == "wheel observation record" })
        );
    }
    frame_size(&ctx, &mut editor, vec![], egui::vec2(1024., 720.));
    assert!(editor.canvas.width() >= 400.);
    assert!(editor.canvas.height() >= 220.);
    click(&ctx, &mut editor, "Signals");
    let after = editor.run.state.observation.as_ref().unwrap();
    assert_eq!(before.tick, after.tick);
    assert_eq!(before.time_ns, after.time_ns);
    assert_eq!(before.last_input_sequence, after.last_input_sequence);
    assert_eq!(before.powered.batteries, after.powered.batteries);
    assert_eq!(before.powered.battery_steps, after.powered.battery_steps);
    assert_eq!(source, editor.document().unwrap().digest());
    assert!(Arc::ptr_eq(
        &capture,
        editor.run.state.prepared.as_ref().unwrap()
    ));
    editor.run.stop().unwrap();
    sync_editor(&mut editor);
    let labels = frame_size(&tall_ctx, &mut editor, vec![], tall);
    assert!(
        labels.contains_key("Captured run · Read only"),
        "{labels:?}"
    );
    assert_eq!(
        before.powered.batteries,
        editor
            .run
            .state
            .observation
            .as_ref()
            .unwrap()
            .powered
            .batteries
    );
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn captured_joint_features_have_distinct_read_only_inspection() {
    let (_folder, prepared) = fixture_with_brake(true);
    let mut editor = editor(prepared);
    editor.run.inspector.open = true;
    for _ in 0..20 {
        step_editor(&mut editor);
    }
    let before = editor.run.state.observation.clone().unwrap();
    let capture = editor.run.state.prepared.clone().unwrap();
    let source = editor.document().unwrap().digest();
    let ctx = context();
    editor.run.inspector.selection = Some(Selection::Occurrence(vec![
        InstanceId::new("rover").unwrap(),
    ]));
    frame(&ctx, &mut editor, vec![]);
    click(&ctx, &mut editor, "Toggle left inspection");
    click(&ctx, &mut editor, "Toggle axle Joint");
    click(&ctx, &mut editor, "Actuation");
    let fresh = frame(&ctx, &mut editor, vec![]);
    let panel = crate::ui::panels::WorkspacePanel::Simulation.bounds(&ctx, editor.canvas);
    let title = fresh["axle · Actuation"];
    let effort = fresh["Applied effort"];
    let signals = fresh["Signals"];
    assert!(
        panel.contains(title)
            && panel.contains(effort)
            && panel.contains(signals)
            && signals.y < title.y
            && title.y < effort.y,
        "newly selected features must open at the first observations in {panel:?}. Signals {signals:?}, title {title:?}, effort {effort:?}, canvas {:?}",
        editor.canvas
    );
    for size in [egui::vec2(1280., 720.), egui::vec2(1024., 720.)] {
        let labels = frame_size(&ctx, &mut editor, vec![], size);
        assert!(labels.contains_key("Requested effort"));
        assert!(labels.contains_key("Applied effort"));
        let compact = crate::ui::panels::WorkspacePanel::Simulation.bounds(&ctx, editor.canvas);
        assert!(
            compact.contains(labels["Applied effort"]),
            "applied effort at {:?} falls outside {compact:?}",
            labels["Applied effort"]
        );
        assert!(!labels.contains_key("Reset to defaults"));
        assert!(!labels.contains_key("Measured position"));
        assert!(labels.contains_key("N m"));
        assert!(labels.contains_key("°/s"));
    }
    click(&ctx, &mut editor, "Simulation settings");
    let settings = frame(&ctx, &mut editor, vec![]);
    assert!(settings.contains_key("Reset to defaults") && settings.contains_key("Speed limit"));
    let Some(Selection::Actuation(joint)) = editor.run.inspector.selection.clone() else {
        panic!("expected actual Actuation selection");
    };
    assert_eq!(
        joint.scope.iter().map(|id| id.as_str()).collect::<Vec<_>>(),
        ["rover", "left"]
    );
    assert_eq!(before.actuation[&joint].requested_effort, 1.5);
    assert!(before.actuation[&joint].applied_effort > 0.);
    assert!(before.actuation[&joint].applied_effort <= 2.);
    for address in capture.graph.bodies.keys() {
        assert_eq!(
            physical_selection(
                &capture.graph,
                &Selection::Actuation(joint.clone()),
                address
            ),
            address.scope == joint.scope,
            "only the selected Joint's two connected bodies are highlighted"
        );
    }
    click(&ctx, &mut editor, "Brake");
    let labels = frame_size(&ctx, &mut editor, vec![], egui::vec2(1024., 720.));
    assert!(labels.contains_key("Passive · independent of power"));
    assert!(labels.contains_key("Dissipated work"));
    assert!(labels.contains_key("N m s/°"));
    assert_eq!(
        editor.run.inspector.selection,
        Some(Selection::Brake(joint.clone()))
    );
    assert!(before.brakes[&joint].dissipated_j > 0.);
    click(&ctx, &mut editor, "Encoder");
    let labels = frame_size(&ctx, &mut editor, vec![], egui::vec2(1024., 720.));
    assert!(labels.contains_key("Measured position"));
    assert!(labels.contains_key("Measured velocity"));
    assert!(labels.contains_key("°/s"));
    assert!(!labels.contains_key("Requested effort"));
    assert!(!labels.contains_key("Dissipated work"));
    let after = editor.run.state.observation.as_ref().unwrap();
    assert_eq!(before.tick, after.tick);
    assert_eq!(before.poses, after.poses);
    assert_eq!(before.powered.batteries, after.powered.batteries);
    assert_eq!(source, editor.document().unwrap().digest());
    assert!(Arc::ptr_eq(
        &capture,
        editor.run.state.prepared.as_ref().unwrap()
    ));
}

fn paused_slider() -> (
    tempfile::TempDir,
    crate::app::Editor,
    crate::assembly::Address,
) {
    use phoxal::model::identity::{DefinitionUid, ObjectId};
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("component.xml"), format!(r#"<component schema="1" uid="{}" name="Linear features">
<solid id="housing" geometry="box" size="0.1 0.1 0.1"/><solid id="slider" geometry="box" size="0.05 0.05 0.05" position="0.2 0 0"/>
<joint id="slide" kind="linear" a="housing" b="slider" frame_a="0.2 0 0" axis="1 0 0">
<actuation max_force="2" max_speed="1" idle_w="0" max_w="4"/><brake damping="0.1" max_force="1"/></joint>
<primary body="housing"/><battery id="cell" body="housing" capacity_j="10" initial_j="10" max_w="5" voltage="12"/>
</component>"#, DefinitionUid::from_bytes([192;16]).unwrap())).unwrap();
    let path = folder.path().join("scene.xml");
    std::fs::write(&path, format!(r#"<scene schema="1" uid="{}" name="Linear inspection"><environment gravity="0 0 0" ground="false"/>
<include id="linear" ownership="owned" path="component.xml"/></scene>"#, DefinitionUid::from_bytes([193;16]).unwrap())).unwrap();
    let prepared = crate::run::Prepared::capture(&path, &AtomicBool::new(false)).unwrap();
    let id = crate::assembly::Address {
        scope: vec![InstanceId::new("linear").unwrap()],
        object: ObjectId::new("slide").unwrap(),
    };
    let mut editor = editor(prepared);
    editor.run.inspector.open = true;
    step_editor(&mut editor);
    (folder, editor, id)
}

#[test]
fn changing_joint_features_resets_the_scroll_to_the_first_reading() {
    let (_folder, mut editor, id) = paused_slider();
    let ctx = context();
    let size = egui::vec2(1280., 720.);
    editor.run.inspector.selection = Some(Selection::Brake(id.clone()));
    frame_size(&ctx, &mut editor, vec![], size);
    let initial = frame_size(&ctx, &mut editor, vec![], size);
    let first = initial["Applied resistance"];
    let panel = crate::ui::panels::WorkspacePanel::Simulation.bounds(&ctx, editor.canvas);
    assert!(panel.contains(first));

    editor.run.inspector.selection = Some(Selection::Actuation(id.clone()));
    let details = frame_size(&ctx, &mut editor, vec![], size);
    let pointer = panel.center() + egui::vec2(0., 70.);
    let start = details["Source and capture"].y;
    for _ in 0..12 {
        frame_size(
            &ctx,
            &mut editor,
            vec![
                egui::Event::PointerMoved(pointer),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    phase: egui::TouchPhase::Move,
                    delta: egui::vec2(0., -100.),
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            size,
        );
    }
    let scrolled = frame_size(&ctx, &mut editor, vec![], size);
    let end = scrolled["Source and capture"].y;
    assert!(
        end < start - 60.,
        "scroll in {panel:?} at {pointer:?}: {start} to {end}"
    );
    let pos = scrolled["Brake"];
    for pressed in [true, false] {
        frame_size(
            &ctx,
            &mut editor,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            size,
        );
    }
    assert_eq!(editor.run.inspector.selection, Some(Selection::Brake(id)));
    frame_size(&ctx, &mut editor, vec![], size);
    let brake = frame_size(&ctx, &mut editor, vec![], size);
    assert_eq!(brake["Applied resistance"], first);
    assert!(!brake.contains_key("Applied effort"));
    assert!(!editor.dirty());
}

#[test]
fn show_charts_reveals_the_selected_joint_below_the_live_dashboard() {
    let (_folder, mut editor, id) = paused_slider();
    let ctx = context();
    let selected = Selection::Actuation(id);
    editor.run.inspector.selection = Some(selected.clone());
    frame(&ctx, &mut editor, vec![]);
    let initial = frame(&ctx, &mut editor, vec![]);
    let initial_canvas = editor.canvas;
    let height = initial_canvas.height();
    assert!(initial.contains_key("Show Charts"));
    assert!(!initial.contains_key("Collapse bottom panel"));
    click(&ctx, &mut editor, "Show Charts");
    let charts = frame(&ctx, &mut editor, vec![]);
    assert!(
        charts.contains_key("Collapse bottom panel") && charts["Charts"].y > editor.canvas.bottom(),
        "{charts:?}"
    );
    assert!(editor.canvas.height() < height);
    assert_eq!(editor.run.inspector.selection, Some(selected.clone()));
    let compact = frame_size(&ctx, &mut editor, vec![], egui::vec2(1280., 720.));
    assert!(compact["Charts"].y > editor.canvas.bottom());
    click(&ctx, &mut editor, "Collapse bottom panel");
    let restored = frame(&ctx, &mut editor, vec![]);
    assert!(!restored.contains_key("Collapse bottom panel"));
    let tray = egui::containers::panel::PanelState::load(&ctx, egui::Id::new("scenario-results"))
        .unwrap()
        .outer_rect;
    assert!(
        (height - editor.canvas.height() - tray.height()).abs() <= 1. && tray.height() <= 32.,
        "{initial_canvas:?} vs {:?}, tray {tray:?}",
        editor.canvas
    );
    assert_eq!(editor.run.inspector.selection, Some(selected));
    assert_eq!(editor.run.state.observation.as_ref().unwrap().tick, 1);
    assert!(!editor.dirty());
}

#[test]
fn live_settings_are_visible_when_changed_and_reset_without_editing_the_model() {
    use crate::run::live_inspector::Setting;
    let (_folder, mut editor, id) = paused_slider();
    let ctx = context();
    editor.run.inspector.selection = Some(Selection::Actuation(id.clone()));
    frame(&ctx, &mut editor, vec![]);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(labels.contains_key("Simulation settings"));
    assert!(!labels.contains_key("Reset to defaults"));
    let initial = editor.run.state.observation.as_ref().unwrap();
    let tick = initial.tick;
    editor
        .run
        .tune(
            initial.identity.clone(),
            id.clone(),
            vec![(Setting::MaximumEffort, Some(1.25))],
        )
        .unwrap();
    sync_editor(&mut editor);
    let modified = frame(&ctx, &mut editor, vec![]);
    assert!(modified.contains_key("Simulation settings · Changed"));
    assert!(
        modified.contains_key(&crate::ui::widgets::property_row::measurement(1.25)),
        "maximum effort should reflect the live setting"
    );
    assert!(!modified.contains_key("Reset to defaults"));
    click(&ctx, &mut editor, "Simulation settings · Changed");
    let settings = frame(&ctx, &mut editor, vec![]);
    assert!(settings.contains_key("Reset to defaults"));
    assert!(settings.contains_key("Speed limit"));
    assert_eq!(
        editor
            .run
            .state
            .observation
            .as_ref()
            .unwrap()
            .tuning
            .get(&id, Setting::MaximumEffort, 2.),
        1.25
    );
    click(&ctx, &mut editor, "Reset to defaults");
    let restored = frame(&ctx, &mut editor, vec![]);
    assert!(restored.contains_key("Simulation settings"));
    assert!(!restored.contains_key("Simulation settings · Changed"));
    let current = editor.run.state.observation.as_ref().unwrap();
    assert_eq!(current.tuning.get(&id, Setting::MaximumEffort, 2.), 2.);
    assert_eq!(current.tick, tick);
    assert!(!editor.dirty());
}

#[test]
fn linear_joint_feature_inspection_uses_force_and_linear_damping_units() {
    let (_folder, mut editor, id) = paused_slider();
    let ctx = context();
    editor.run.inspector.selection = Some(Selection::Actuation(id.clone()));
    frame(&ctx, &mut editor, vec![]);
    let labels = frame_size(&ctx, &mut editor, vec![], egui::vec2(1024., 720.));
    assert!(labels.contains_key("N"));
    assert!(labels.contains_key("m/s"));
    assert!(!labels.contains_key("N m"));
    editor.run.inspector.selection = Some(Selection::Brake(id));
    let labels = frame_size(&ctx, &mut editor, vec![], egui::vec2(1024., 720.));
    assert!(labels.contains_key("N s/m"));
    assert!(!labels.contains_key("N m s/°"));
    assert!(!labels.contains_key("Measured position"));
    assert_eq!(editor.run.state.observation.as_ref().unwrap().tick, 1);
    assert!(!editor.dirty());
}

#[test]
fn charging_battery_inspection_distinguishes_transfers_from_load_consumption() {
    use phoxal::model::identity::DefinitionUid;
    let folder = tempfile::tempdir().unwrap();
    for (name, uid, body) in [
        (
            "source",
            189,
            r#"<solid id="body" geometry="box" size="0.01 0.01 0.01"/><primary body="body"/>
<battery id="cell" body="body" capacity_j="20" initial_j="10" max_w="5" voltage="12"/>
<charge_port id="dock" body="body" battery="cell" role="source" max_w="4" reach="0.03" alignment="0.1" max_speed="0.02" position="0 0 0.05"/>"#,
        ),
        (
            "receiver",
            190,
            r#"<solid id="body" geometry="box" size="0.01 0.01 0.01"/><primary body="body"/>
<battery id="cell" body="body" capacity_j="20" initial_j="0" max_w="5" voltage="12"/>
<contact_sensor id="touch" body="body" period_ns="2000000" freshness_ns="6000000" power_w="1"/>

<charge_port id="socket" body="body" battery="cell" role="receiver" max_w="3" reach="0.03" alignment="0.1" max_speed="0.02" position="0 0 -0.05" rotation="1 0 0 0"/>"#,
        ),
    ] {
        std::fs::write(
            folder.path().join(format!("{name}.xml")),
            format!(
                "<component schema=\"1\" uid=\"{}\" name=\"{name}\">{body}</component>",
                DefinitionUid::from_bytes([uid; 16]).unwrap()
            ),
        )
        .unwrap();
    }
    let path = folder.path().join("scene.xml");
    std::fs::write(&path, format!(r#"<scene schema="1" uid="{}" name="Battery inspection"><environment gravity="0 0 0" ground="false"/>
<include id="source" ownership="owned" path="source.xml"/>
<include id="receiver" ownership="owned" path="receiver.xml" position="0 0 0.12"/></scene>"#, DefinitionUid::from_bytes([191;16]).unwrap())).unwrap();
    let prepared = crate::run::Prepared::capture(&path, &AtomicBool::new(false)).unwrap();
    let receiver = prepared
        .powered
        .plan
        .batteries
        .keys()
        .find(|origin| origin.scope[0].as_str() == "receiver")
        .unwrap()
        .clone();
    let mut editor = editor(prepared);
    editor.run.inspector.open = true;
    editor.run.inspector.selection = Some(Selection::Battery(receiver.clone()));
    step_editor(&mut editor);
    step_editor(&mut editor);
    let before = editor.run.state.observation.clone().unwrap();
    let ctx = context();
    editor.preferences.inspection_height = 640.;
    let tall = egui::vec2(1440., 1800.);
    frame_size(&ctx, &mut editor, vec![], tall);
    let labels = frame_size(&ctx, &mut editor, vec![], tall);
    assert!(labels.contains_key("Charging"));
    assert!(!labels.contains_key("Estimated time left"));
    let at = labels["Physical charging"];
    for pressed in [true, false] {
        frame_size(
            &ctx,
            &mut editor,
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            tall,
        );
    }
    let labels = frame_size(&ctx, &mut editor, vec![], tall);
    assert!(labels.contains_key("socket · Dock input"));
    assert!(labels.contains_key("Received by storage"));
    assert!(labels.contains_key("source/dock"));
    let step = &before.powered.battery_steps[&receiver];
    assert!((step.consumed_j - 0.002).abs() < 1e-12);
    assert!(before.powered.batteries[&receiver] > step.stored_before_j);
    assert_eq!(
        before.tick,
        editor.run.state.observation.as_ref().unwrap().tick
    );
    assert!(!editor.dirty());
}

#[test]
fn selecting_a_running_scenario_battery_does_not_open_placement_editor() {
    let folder = tempfile::tempdir().unwrap();
    for (name, source) in [
        (
            "component.xml",
            r#"<component schema="1" uid="uid://5xznrh2synb5jnc4vguhojdpha" name="Battery pack">
  <solid id="housing" label="Pack housing" geometry="box" size="0.1 0.1 0.1"/>
  <primary body="housing"/>
  <battery id="cell" label="Pack charge" body="housing" capacity_j="2" initial_j="2" max_w="1" voltage="12"/>
</component>"#,
        ),
        (
            "system.xml",
            r#"<system schema="1" uid="uid://swfa4qrzdd5hnxjtzmi4tgcpum" name="Powered subject">
  <include id="pack" ownership="owned" path="component.xml"/>
  <primary child="pack"/>
</system>"#,
        ),
        (
            "world.scene.xml",
            r#"<scene schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Ground">
  <environment gravity="0 0 0" step_ns="2000000" ground="false"/>
</scene>"#,
        ),
        (
            "scenario.xml",
            r#"<scenario schema="1" uid="uid://bkyqxyi4szapnpmpafckrisnqy" name="Battery review">
  <template path="world.scene.xml" uid="uid://aeaqcaibaeaqcaibaeaqcaibae"/>
  <include id="subject" ownership="owned" path="system.xml" uid="uid://swfa4qrzdd5hnxjtzmi4tgcpum"/>
</scenario>"#,
        ),
    ] {
        std::fs::write(folder.path().join(name), source).unwrap();
    }
    let scenario = folder.path().join("scenario.xml");
    let prepared = crate::run::Prepared::capture(&scenario, &AtomicBool::new(false)).unwrap();
    let mut editor = editor(prepared);
    editor.session.as_mut().unwrap().selection = None;
    let ctx = context();
    frame(&ctx, &mut editor, vec![]);
    click(&ctx, &mut editor, "Toggle pack inspection");
    click(&ctx, &mut editor, "Toggle Pack housing capabilities");
    click(&ctx, &mut editor, "Pack charge");
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(matches!(
        editor.run.inspector.selection,
        Some(Selection::Battery(_))
    ));
    assert!(labels.contains_key("Pack charge · Battery"));
    assert!(!labels.contains_key("Name in room"));
    assert!(!labels.contains_key("Finish the edit first."));
    assert!(editor.selected().is_none());
    assert!(!editor.edit_in_progress());
}

#[test]
fn unused_standalone_computing_inspection_does_not_invent_a_host_or_driver() {
    use phoxal::model::identity::DefinitionUid;
    let folder = tempfile::tempdir().unwrap();
    let uid = |n| DefinitionUid::from_bytes([n; 16]).unwrap();
    std::fs::write(
        folder.path().join("component.xml"),
        format!(
            r#"<component schema="1" uid="{}" name="Standalone board">
<solid id="board" geometry="box" size="0.1 0.1 0.1"/><primary body="board"/>
<solid id="other" geometry="box" size="0.1 0.1 0.1" position="0.2 0 0"/>
<joint id="join" kind="fixed" a="board" b="other" frame_a="0.2 0 0"/>
<computing id="computer" body="board" profile="phoxal.virtual.v1"/>
<battery id="cell" body="board" capacity_j="2" initial_j="2" max_w="1" voltage="5"/>
</component>"#,
            uid(187)
        ),
    )
    .unwrap();
    let path = folder.path().join("scene.xml");
    std::fs::write(&path,format!(r#"<scene schema="1" uid="{}" name="Standalone inspection"><environment gravity="0 0 0" ground="false"/><include id="board" ownership="owned" path="component.xml"/></scene>"#,uid(188))).unwrap();
    let prepared = crate::run::Prepared::capture(&path, &AtomicBool::new(false)).unwrap();
    assert!(prepared.powered.hosts.is_empty());
    assert!(prepared.powered.plan.drivers.is_empty());
    let mut editor = editor(prepared.clone());
    editor.select(phoxal::model::identity::ObjectId::new("board").unwrap());
    editor.run.inspector.open = true;
    editor.run.inspector.selection = Some(Selection::Occurrence(vec![
        InstanceId::new("board").unwrap(),
    ]));
    let ctx = context();
    frame(&ctx, &mut editor, vec![]);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(!labels.contains_key("Driver"));
    click(&ctx, &mut editor, "Toggle board capabilities");
    click(&ctx, &mut editor, "Computer");
    let labels = frame_size(&ctx, &mut editor, vec![], egui::vec2(1024., 720.));
    assert!(labels.contains_key("No captured application"));
    assert!(!labels.contains_key("Program slots"));
    assert!(!labels.contains_key("Available · Paused"));
    assert_eq!(editor.run.state.observation.as_ref().unwrap().tick, 0);
    assert!(Arc::ptr_eq(
        &prepared,
        editor.run.state.prepared.as_ref().unwrap()
    ));
    assert!(!editor.dirty());
    let selection = editor.run.inspector.selection.clone().unwrap();
    let origin = prepared
        .powered
        .plan
        .computing
        .keys()
        .next()
        .unwrap()
        .clone();
    let mut computing = prepared.powered.plan.computing[&origin].clone();
    computing.body = Some(phoxal::model::identity::ObjectId::new("other").unwrap());
    let component = folder.path().join("component.xml");
    let document =
        crate::source::SourceDocument::parse(&std::fs::read_to_string(&component).unwrap())
            .unwrap();
    let changed = document
        .apply(&crate::source::Edit::SetComputing(computing))
        .unwrap();
    std::fs::write(&component, changed.source()).unwrap();
    let next = crate::run::Prepared::capture(&path, &AtomicBool::new(false)).unwrap();
    for address in prepared.graph.bodies.keys() {
        assert_eq!(
            physical_selection(&prepared.graph, &selection, address),
            address.object.as_str() == "board",
            "the old captured target must not follow authored edits"
        );
        assert_eq!(
            physical_selection(&next.graph, &selection, address),
            address.object.as_str() == "other",
            "the next capture must resolve the actual target rather than stale UI data"
        );
    }
}

#[test]
fn the_plot_menu_follows_the_displayed_frame_during_replay() {
    use crate::run_observation::{Frame, Signal, SignalGroup};
    let (_folder, mut editor, mut id) = paused_slider();
    let ctx = context();
    id.object = phoxal::model::identity::ObjectId::new("housing").unwrap();
    editor.run.inspector.selection = Some(Selection::Solid(id.clone()));
    let run = &mut editor.run;
    run.replay.update(&run.state, std::time::Instant::now());
    let first = run.state.observation.as_ref().unwrap().time_ns;
    step_editor(&mut editor);
    let run = &mut editor.run;
    run.replay.update(&run.state, std::time::Instant::now());
    let latest = run.state.observation.as_ref().unwrap();
    // A series that starts after the cursor, on the very same body.
    let later = "Later speed (m/s)";
    latest
        .trace
        .as_ref()
        .unwrap()
        .recent
        .lock()
        .unwrap()
        .frames
        .push_back(Arc::new(Frame {
            time_ns: latest.time_ns,
            signals: vec![Signal {
                entity: id.to_string(),
                label: later.into(),
                group: SignalGroup::Motion,
                value: 1.,
                reading: None,
            }],
            ..Default::default()
        }));
    run.replay.seek(&run.state, first, false);
    assert!(run.replay.active());
    click(&ctx, &mut editor, "Add to Plot…");
    let menu = frame(&ctx, &mut editor, vec![]);
    assert!(
        !menu.contains_key(later),
        "replay offered an observation from the future"
    );
    click(&ctx, &mut editor, "Angular speed (rad/s)");
    click(&ctx, &mut editor, "Back to live");
    click(&ctx, &mut editor, "Add to Plot…");
    assert!(frame(&ctx, &mut editor, vec![]).contains_key(later));
}

#[test]
fn each_open_room_remembers_its_chart_source() {
    let (_a, mut room, mut id) = paused_slider();
    let (_b, mut other, _) = paused_slider();
    let ctx = context();
    id.object = phoxal::model::identity::ObjectId::new("housing").unwrap();
    room.run.inspector.selection = Some(Selection::Solid(id));
    click(&ctx, &mut room, "Show Charts");
    click(&ctx, &mut room, "housing · linear");
    click(&ctx, &mut room, "slider · linear");
    let selected = |editor: &mut crate::app::Editor| {
        let labels = frame(&ctx, editor, vec![]);
        labels.contains_key("slider · linear")
    };
    assert!(selected(&mut room));
    click(&ctx, &mut other, "Show Charts");
    assert!(!selected(&mut other));
    assert!(
        selected(&mut room),
        "switching rooms forgot the selected source"
    );
}

#[test]
fn inspecting_a_body_keeps_temporary_charts_out_of_the_saved_layout() {
    let (_folder, mut editor, mut id) = paused_slider();
    let ctx = context();
    id.object = phoxal::model::identity::ObjectId::new("housing").unwrap();
    editor.run.inspector.selection = Some(Selection::Solid(id.clone()));
    frame(&ctx, &mut editor, vec![]);
    let owner = crate::workbench::dashboard::layout_owner(&editor, false);
    let views = |editor: &crate::app::Editor| {
        let mut ids = Vec::new();
        editor.preferences.blueprints[&owner].ids(&mut ids);
        ids
    };
    assert_eq!(views(&editor), ["world"]);
    click(&ctx, &mut editor, "Show Charts");
    let charts = frame(&ctx, &mut editor, vec![]);
    assert!(charts.contains_key("Full run"));
    assert_eq!(views(&editor), ["world"]);
    click(&ctx, &mut editor, "Collapse bottom panel");
    click(&ctx, &mut editor, "Add to Plot…");
    click(&ctx, &mut editor, "Angular speed (rad/s)");
    let pinned = frame(&ctx, &mut editor, vec![]);
    let remove = format!("Remove Plot · Angular speed (rad/s) · {id}");
    assert!(pinned.contains_key(&remove), "{pinned:?}");
    assert_eq!(views(&editor), ["world"]);
    click(&ctx, &mut editor, &remove);
    click(&ctx, &mut editor, "Collapse bottom panel");
    let restored = frame(&ctx, &mut editor, vec![]);
    assert!(!restored.contains_key("Full run"));
    assert_eq!(views(&editor), ["world"]);
    click(&ctx, &mut editor, "Close analysis");
    click(&ctx, &mut editor, "Views");
    let menu = frame(&ctx, &mut editor, vec![]);
    let signal = menu
        .keys()
        .find(|label| label.starts_with("Angular speed (rad/s) · housing"))
        .unwrap_or_else(|| panic!("{menu:?}"))
        .clone();
    click(&ctx, &mut editor, &signal);
    let saved = views(&editor);
    assert_eq!(saved.len(), 2);
    assert!(saved.iter().any(|id| id.starts_with("signal/")));
    let next = context();
    frame(&next, &mut editor, vec![]);
    assert_eq!(views(&editor), saved);
    assert_eq!(editor.run.state.observation.as_ref().unwrap().tick, 1);
    assert!(!editor.dirty());
}
