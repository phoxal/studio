use super::*;
use crate::{
    documents::DocumentSession,
    powered::HostMode,
    resources::{IssueKind, Plan},
};
use phoxal::model::identity::InstanceId;
use std::{path::Path, sync::atomic::AtomicBool};

#[test]
fn dock_frame_and_role_drafts_survive_collapsing_before_apply() {
    fn frame(
        ctx: &egui::Context,
        editor: &mut Editor,
        events: Vec<egui::Event>,
    ) -> Vec<(String, egui::Rect)> {
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400., 900.),
                )),
                events,
                ..Default::default()
            },
            |ui| show(ui.ctx(), editor),
        );
        fn collect(shape: &egui::Shape, clip: egui::Rect, text: &mut Vec<(String, egui::Rect)>) {
            match shape {
                egui::Shape::Text(t) => {
                    let rect = egui::Rect::from_min_size(t.pos, t.galley.size());
                    if clip.contains_rect(rect) {
                        text.push((t.galley.job.text.clone(), rect));
                    }
                }
                egui::Shape::Vec(shapes) => {
                    for s in shapes {
                        collect(s, clip, text)
                    }
                }
                _ => {}
            }
        }
        let mut text = Vec::new();
        for shape in &output.shapes {
            collect(&shape.shape, shape.clip_rect, &mut text);
        }
        output.drop_without_applying_deltas();
        text
    }
    fn click(
        ctx: &egui::Context,
        editor: &mut Editor,
        at: egui::Pos2,
    ) -> Vec<(String, egui::Rect)> {
        frame(
            ctx,
            editor,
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
        );
        frame(ctx, editor, vec![])
    }
    fn location(text: &[(String, egui::Rect)], label: &str) -> egui::Pos2 {
        text.iter()
            .find(|(s, _)| s == label)
            .unwrap_or_else(|| panic!("missing {label}: {text:?}"))
            .1
            .center()
    }
    fn enter(ctx: &egui::Context, editor: &mut Editor, at: egui::Pos2, value: &str) {
        click(ctx, editor, at);
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        frame(
            ctx,
            editor,
            vec![
                key(egui::Key::A, egui::Modifiers::COMMAND),
                egui::Event::Text(value.into()),
                key(egui::Key::Enter, egui::Modifiers::NONE),
            ],
        );
        frame(ctx, editor, vec![]);
    }
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("component.xml");
    std::fs::write(&path,format!(r#"<component schema="1" uid="{}" name="Dock draft"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/><battery id="cell" body="body" capacity_j="20" initial_j="10" max_w="5" voltage="12"/><charge_port id="dock" body="body" battery="cell" role="source" max_w="4" reach="0.03"/></component>"#,phoxal::model::identity::DefinitionUid::from_bytes([218;16]).unwrap())).unwrap();
    let mut editor = Editor::testing(DocumentSession::open(&path).unwrap());
    open_feature(&mut editor, ObjectId::new("dock").unwrap());
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.style_mut_of(ctx.theme(), |s| s.animation_time = 0.);
    frame(&ctx, &mut editor, vec![]);
    frame(&ctx, &mut editor, vec![]);
    fn find(ctx: &egui::Context, editor: &mut Editor, label: &str) -> Vec<(String, egui::Rect)> {
        let visible = |text: &[(String, egui::Rect)]| {
            let Some((_, rect)) = text.iter().find(|(s, _)| s == label) else {
                return false;
            };
            if label == "Apply" {
                return true;
            }
            let footer = text
                .iter()
                .find(|(s, _)| matches!(s.as_str(), "Apply" | "Cancel" | "Done"))
                .map_or(2400., |(_, r)| r.top());
            if label == "Position (mm)" || label == "Rotation XYZ (°)" {
                let axes = text
                    .iter()
                    .filter(|(label, axis)| {
                        ["X", "Y", "Z"].contains(&label.as_str()) && axis.top() > rect.bottom()
                    })
                    .take(3)
                    .map(|(_, axis)| axis)
                    .collect::<Vec<_>>();
                axes.len() == 3
                    && axes.iter().all(|axis| axis.bottom() < footer - 4.)
                    && axes
                        .iter()
                        .all(|axis| (axis.center().y - axes[0].center().y).abs() < 1.)
            } else {
                rect.bottom() < footer - 4.
            }
        };
        let mut text = frame(ctx, editor, vec![]);
        if visible(&text) {
            return text;
        }
        let scroll = |delta| {
            vec![
                egui::Event::PointerMoved(egui::pos2(1200., 520.)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    phase: egui::TouchPhase::Move,
                    delta: egui::vec2(0., delta),
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        frame(ctx, editor, scroll(10000.));
        for _ in 0..4 {
            frame(ctx, editor, vec![]);
        }
        for _ in 0..24 {
            text = frame(ctx, editor, vec![]);
            if visible(&text) {
                return text;
            }
            frame(ctx, editor, scroll(-140.));
            for _ in 0..4 {
                frame(ctx, editor, vec![]);
            }
        }
        panic!("did not reach {label}: {text:?}");
    }
    let text = find(&ctx, &mut editor, "Dock · dock frame");
    click(&ctx, &mut editor, location(&text, "Dock · dock frame"));
    let mut text = find(&ctx, &mut editor, "Position (mm)");
    let translation = location(&text, "Position (mm)").y;
    let mut zeroes = text
        .iter()
        .filter(|(s, r)| s == "0" && r.center().y > translation && r.center().y < translation + 50.)
        .map(|(_, r)| r.center())
        .collect::<Vec<_>>();
    zeroes.sort_by(|a, b| a.x.total_cmp(&b.x));
    assert_eq!(zeroes.len(), 3, "{text:?}");
    enter(&ctx, &mut editor, zeroes[2], "-50");
    text = find(&ctx, &mut editor, "Rotation XYZ (°)");
    let rotation = location(&text, "Rotation XYZ (°)").y;
    let mut zeroes = text
        .iter()
        .filter(|(s, r)| s == "0" && r.center().y > rotation && r.center().y < rotation + 50.)
        .map(|(_, r)| r.center())
        .collect::<Vec<_>>();
    zeroes.sort_by(|a, b| a.x.total_cmp(&b.x));
    enter(&ctx, &mut editor, zeroes[0], "180");
    text = find(&ctx, &mut editor, "Dock · dock frame");
    let at = location(&text, "Dock · dock frame");
    text = click(&ctx, &mut editor, at);
    assert!(!text.iter().any(|(s, _)| s == "Position (mm)"));
    text = find(&ctx, &mut editor, "Energy source");
    let at = location(&text, "Energy source");
    text = click(&ctx, &mut editor, at);
    let at = location(&text, "Energy receiver");
    text = click(&ctx, &mut editor, at);
    assert!(
        text.iter().any(|(s, _)| s == "Energy receiver"),
        "a selected role must persist until Apply"
    );
    text = find(&ctx, &mut editor, "Dock · dock frame");
    let at = location(&text, "Dock · dock frame");
    click(&ctx, &mut editor, at);
    text = find(&ctx, &mut editor, "Rotation XYZ (°)");
    let row = location(&text, "Rotation XYZ (°)").y;
    let at = text
        .iter()
        .find(|(s, r)| s == "180" && r.center().y > row && r.center().y < row + 50.)
        .unwrap()
        .1
        .center();
    enter(&ctx, &mut editor, at, "NaN");
    text = find(&ctx, &mut editor, "Dock · dock frame");
    let at = location(&text, "Dock · dock frame");
    click(&ctx, &mut editor, at);
    text = find(&ctx, &mut editor, "Apply");
    let at = location(&text, "Apply");
    click(&ctx, &mut editor, at);
    let document = editor.document().unwrap();
    let Definition::Assembly(component) = document.definition() else {
        panic!()
    };
    assert_eq!(
        component.charge_ports[0].pose,
        Pose::default(),
        "a hidden invalid frame cannot be applied"
    );
    assert_eq!(component.charge_ports[0].role, ChargeRole::Source);
    text = find(&ctx, &mut editor, "Dock · dock frame");
    let at = location(&text, "Dock · dock frame");
    click(&ctx, &mut editor, at);
    text = find(&ctx, &mut editor, "NaN");
    let at = location(&text, "NaN");
    enter(&ctx, &mut editor, at, "180");
    text = find(&ctx, &mut editor, "Dock · dock frame");
    let at = location(&text, "Dock · dock frame");
    click(&ctx, &mut editor, at);
    text = find(&ctx, &mut editor, "Apply");
    let at = location(&text, "Apply");
    click(&ctx, &mut editor, at);
    let document = editor.document().unwrap();
    let Definition::Assembly(component) = document.definition() else {
        panic!()
    };
    let port = &component.charge_ports[0];
    assert_eq!(port.role, ChargeRole::Receiver);
    assert_eq!(port.pose.position, [0., 0., -0.05]);
    assert!(port.pose.rotation[0].abs() > 0.999999);
    assert!(editor.session.as_mut().unwrap().undo().unwrap());
    let document = editor.document().unwrap();
    let Definition::Assembly(component) = document.definition() else {
        panic!()
    };
    assert_eq!(component.charge_ports[0].pose, Pose::default());
    assert_eq!(component.charge_ports[0].role, ChargeRole::Source);
}

#[test]
fn source_allocations_show_computing_capacity_without_building() {
    fn labels(editor: &mut Editor) -> String {
        begin(editor, Task::Overview);
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let mut labels = String::new();
        for _ in 0..2 {
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1400., 6000.),
                    )),
                    ..Default::default()
                },
                |ui| {
                    allocation_summary(
                        ui,
                        editor,
                        &Plan::resolve(editor.resolved.as_ref().unwrap(), 2_000_000),
                    )
                },
            );
            fn text(shape: &egui::Shape, labels: &mut String) {
                match shape {
                    egui::Shape::Text(text) => {
                        labels.push_str(&text.galley.job.text);
                        labels.push('\n');
                    }
                    egui::Shape::Vec(shapes) => {
                        for shape in shapes {
                            text(shape, labels);
                        }
                    }
                    _ => {}
                }
            }
            labels.clear();
            for shape in &output.shapes {
                text(&shape.shape, &mut labels);
            }
            output.drop_without_applying_deltas();
        }
        assert_eq!(editor.run.state.mode, crate::run::Mode::Stopped);
        assert!(!editor.run.preparing);
        labels
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/workbench/rover");
    let mut editor = Editor::testing(DocumentSession::open(&root).unwrap());
    let original = labels(&mut editor);
    assert!(
        original.contains("288 / 16384 KiB reserved; 16096 KiB remaining"),
        "{original}"
    );
    assert!(
        original.contains("Drivers: 2 / 128; co-due Driver callbacks: 2 / 32"),
        "{original}"
    );
    assert!(
        original.contains("Callback fuel: 200000 / 50000000 instructions reserved per boundary"),
        "{original}"
    );
}

fn capture_driver_scene(scene: &Path) -> std::sync::Arc<crate::run::Prepared> {
    crate::run::Prepared::capture_for_play(
        scene,
        &AtomicBool::new(false),
        None,
        HostMode::LinuxVm,
        |_| {},
    )
    .unwrap()
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn independent_system_hosts_follow_occurrence_order_and_deliver_events_at_the_next_boundary() {
    use phoxal::model::identity::{DefinitionUid, RunGeneration};
    let temp = tempfile::tempdir().unwrap();
    let directory = temp.path().canonicalize().unwrap();
    let uid = |n| DefinitionUid::from_bytes([n; 16]).unwrap();
    std::fs::create_dir(directory.join("controller")).unwrap();
    let controller = directory.join("controller/component.xml");
    std::fs::write(&controller,format!(r#"<component schema="1" uid="{}" name="Controller"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/></component>"#,uid(145))).unwrap();
    let mut editor = Editor::testing(DocumentSession::open(&controller).unwrap());
    begin(&mut editor, Task::Overview);
    let mut form = editor.integration.form.take().unwrap();
    driver_task::scaffold(&mut editor, &mut form).unwrap();
    editor.save().unwrap();
    std::fs::write(
        directory.join("board.xml"),
        format!(
            r#"<component schema="1" uid="{}" name="Board">
<solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/>
<battery id="cell" body="body" capacity_j="1000" initial_j="1000" max_w="60" voltage="12"/>
<computing id="cpu" body="body" profile="phoxal.virtual.v1"/>

</component>"#,
            uid(146)
        ),
    )
    .unwrap();
    let scene = directory.join("scene.xml");
    let system = directory.join("first.system.xml");
    for (id, driver, host, name) in [
        (147, "a", "z_b", "first.system.xml"),
        (150, "b", "z_a", "second.system.xml"),
    ] {
        std::fs::write(
            directory.join(name),
            format!(
                r#"<system schema="1" uid="{}" name="Independent Host">
<include id="{driver}" ownership="owned" path="controller/component.xml"/>
<include id="{host}" ownership="owned" path="board.xml" position="2 0 0"/>
<attachment id="mount" a="{driver}.solid:body" b="{host}.solid:body" frame_a="2 0 0"/>
<host component="{host}" computing="cpu"/>
</system>"#,
                uid(id)
            ),
        )
        .unwrap();
    }
    std::fs::write(&scene,format!(r#"<scene schema="1" uid="{}" name="Host ordering"><environment gravity="0 0 0" ground="false"/>
<include id="first" ownership="owned" path="first.system.xml"/>
<include id="second" ownership="owned" path="second.system.xml" position="10 0 0"/></scene>"#,uid(149))).unwrap();
    let prepared = capture_driver_scene(&scene);
    assert_eq!(prepared.powered.hosts.len(), 2);
    let mut run = crate::run::Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
    for _ in 0..501 {
        run.step().unwrap();
    }
    let observed = run.observation();
    assert!(observed.powered.host_faults.is_empty());
    assert!(observed.powered.events.is_empty());
    let scopes = observed
        .powered
        .logs
        .iter()
        .map(|l| l.scope[1].as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        scopes,
        vec!["a", "b"],
        "Computing placement must not select callback order"
    );
    run.step().unwrap();
    let observed = run.observation();
    let events = observed.powered.events.iter().collect::<Vec<_>>();
    assert_eq!(
        events
            .iter()
            .map(|e| e.scope[1].as_str())
            .collect::<Vec<_>>(),
        vec!["a", "b"]
    );
    for event in events {
        assert_eq!(event.emitted_at_ns, 1_000_000_000);
        assert_eq!(event.available_at_ns, 1_002_000_000);
        let expected_host = if event.scope[1].as_str() == "a" {
            "z_b"
        } else {
            "z_a"
        };
        assert_eq!(event.host.scope[1].as_str(), expected_host);
    }
    // A fault between two globally ordered callbacks retires its colocated slots,
    // without skipping an independent Host later in the same boundary.
    std::fs::create_dir(directory.join("trap")).unwrap();
    let trap = directory.join("trap/component.xml");
    std::fs::write(&trap,format!(r#"<component schema="1" uid="{}" name="Trap"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/></component>"#,uid(148))).unwrap();
    let mut trap_editor = Editor::testing(DocumentSession::open(&trap).unwrap());
    begin(&mut trap_editor, Task::Overview);
    let mut trap_form = trap_editor.integration.form.take().unwrap();
    driver_task::scaffold(&mut trap_editor, &mut trap_form).unwrap();
    trap_editor.save().unwrap();
    std::fs::write(directory.join("trap/driver/simulation/src/lib.rs"),r#"#![no_std]
use phoxal::{api::Error, driver::{Context,Driver}};
#[derive(Default)] pub struct Simulation;
#[phoxal::api] impl Simulation {}
impl Driver for Simulation { fn tick(&mut self,_:&mut Context<'_>)->Result<(),Error>{panic!("ordered Host fault")} }
"#).unwrap();
    let original = std::fs::read_to_string(&system).unwrap();
    std::fs::write(
        &system,
        original.replace(
            "</system>",
            r#"<include id="aa_trap" ownership="owned" path="trap/component.xml" position="4 0 0"/>
<attachment id="trap_mount" a="a.solid:body" b="aa_trap.solid:body" frame_a="4 0 0"/>
</system>"#,
        ),
    )
    .unwrap();
    let faulted = capture_driver_scene(&scene);
    let mut surviving =
        crate::run::Simulation::new(faulted.clone(), RunGeneration::new(3).unwrap()).unwrap();
    for _ in 0..502 {
        surviving.step().unwrap();
    }
    let observed = surviving.observation();
    assert_eq!(observed.powered.host_faults.len(), 1);
    assert_eq!(
        observed.powered.host_faults.keys().next().unwrap().scope[1].as_str(),
        "z_b"
    );
    assert_eq!(observed.tick, 502);
    assert_eq!(
        observed
            .powered
            .logs
            .iter()
            .map(|l| l.scope[1].as_str())
            .collect::<Vec<_>>(),
        vec!["b"]
    );
    assert_eq!(observed.powered.events.len(), 1);
    assert_eq!(observed.powered.events[0].scope[1].as_str(), "b");
    // Inspecting a Driver must show its assigned sibling Host's fault, while
    // another Host's healthy Driver must not inherit that warning.
    let mut inspector = Editor::testing(DocumentSession::open(&scene).unwrap());
    inspector.run.state.prepared = Some(faulted.clone());
    inspector.run.state.observation = Some(std::sync::Arc::new(observed.clone()));
    inspector.run.state.mode = crate::run::Mode::Paused;
    inspector.run.inspector.open = true;
    let body = faulted
        .graph
        .bodies
        .keys()
        .find(|id| id.scope[1].as_str() == "a")
        .unwrap()
        .clone();
    for (selection, stopped) in [
        (
            crate::run_ui::Selection::Occurrence(vec![
                InstanceId::new("first").unwrap(),
                InstanceId::new("a").unwrap(),
            ]),
            true,
        ),
        (crate::run_ui::Selection::Solid(body), true),
        (
            crate::run_ui::Selection::Occurrence(vec![
                InstanceId::new("first").unwrap(),
                InstanceId::new("aa_trap").unwrap(),
            ]),
            true,
        ),
        (
            crate::run_ui::Selection::Occurrence(vec![
                InstanceId::new("first").unwrap(),
                InstanceId::new("z_b").unwrap(),
            ]),
            true,
        ),
        (
            crate::run_ui::Selection::Occurrence(vec![
                InstanceId::new("second").unwrap(),
                InstanceId::new("b").unwrap(),
            ]),
            false,
        ),
        (
            crate::run_ui::Selection::Occurrence(vec![
                InstanceId::new("second").unwrap(),
                InstanceId::new("z_a").unwrap(),
            ]),
            false,
        ),
    ] {
        inspector.run.inspector.selection = Some(selection.clone());
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600., 1200.),
                )),
                ..Default::default()
            },
            |ui| crate::analysis_ui::panel(ui, &mut inspector),
        );
        fn text(shape: &egui::Shape, labels: &mut String) {
            match shape {
                egui::Shape::Text(text) => {
                    labels.push_str(&text.galley.job.text);
                    labels.push('\n');
                }
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        text(shape, labels);
                    }
                }
                _ => {}
            }
        }
        let mut labels = String::new();
        for shape in &output.shapes {
            text(&shape.shape, &mut labels);
        }
        output.drop_without_applying_deltas();
        assert_eq!(
            labels.contains("Host stopped"),
            stopped,
            "{selection:?}: {labels}"
        );
    }
    std::fs::remove_dir_all(directory.join("controller")).unwrap();
    let mut reset = crate::run::Simulation::new(prepared, RunGeneration::new(2).unwrap()).unwrap();
    for _ in 0..502 {
        reset.step().unwrap();
    }
    let replay = reset.observation();
    assert_eq!(
        replay
            .powered
            .logs
            .iter()
            .map(|l| l.scope[1].as_str())
            .collect::<Vec<_>>(),
        vec!["a", "b"]
    );
    assert!(replay.powered.events.iter().all(|e| e.run_generation == 2));
}

#[test]
#[ignore = "requires the managed Linux builder and runtime"]
fn component_driver_runs_on_the_system_host_and_uses_the_system_settings_override() {
    use phoxal::model::identity::{DefinitionUid, RunGeneration};
    let temp = tempfile::tempdir().unwrap();
    let directory = temp.path().canonicalize().unwrap();
    let uid = |n| DefinitionUid::from_bytes([n; 16]).unwrap();
    std::fs::create_dir(directory.join("robot")).unwrap();
    std::fs::create_dir(directory.join("robot/board")).unwrap();
    std::fs::write(
        directory.join("robot/board/component.xml"),
        format!(
            r#"<component schema="1" uid="{}" name="Powered Board">
<solid id="body" geometry="box" size="0.1 0.1 0.1"/>
<primary body="body"/>
<battery id="cell" body="body" capacity_j="1000" initial_j="1000" max_w="60" voltage="12"/>
<computing id="cpu" body="body" profile="phoxal.virtual.v1"/>

</component>"#,
            uid(140)
        ),
    )
    .unwrap();
    let system = directory.join("robot/system.xml");
    std::fs::write(
        &system,
        format!(
            r#"<system schema="1" uid="{}" name="Controller System">
<include id="board" ownership="owned" path="board/component.xml"/>
<host component="board" computing="cpu"/>
</system>"#,
            uid(141)
        ),
    )
    .unwrap();
    let mut editor = Editor::testing(DocumentSession::open(&system).unwrap());
    let board = InstanceId::new("board").unwrap();
    editor.enter(&board).unwrap();
    begin(&mut editor, Task::Overview);
    let mut form = editor.integration.form.take().unwrap();
    driver_task::scaffold(&mut editor, &mut form).unwrap();
    assert!(
        form.document
            .definition()
            .integration()
            .unwrap()
            .assignments
            .is_empty()
    );
    assert!(editor.back());
    let scene = directory.join("scene.xml");
    std::fs::write(&scene,format!(r#"<scene schema="1" uid="{}" name="Test"><environment gravity="0 0 0" ground="false"/><include id="robot" ownership="owned" path="robot/system.xml"/></scene>"#,uid(142))).unwrap();
    let prepared = capture_driver_scene(&scene);
    let slots = &prepared.powered.hosts.values().next().unwrap().slots;
    assert_eq!(slots.len(), 1);
    assert_eq!(slots[0].metadata.resources.len(), 1);
    assert_eq!(
        slots[0].metadata.resources[0].kind,
        phoxal::driver::ResourceKind::BatteryMonitor
    );
    let description = slots[0].metadata.configuration.clone().unwrap();
    let mut run = crate::run::Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
    for _ in 0..501 {
        run.step().unwrap();
    }
    let observation = run.observation();
    assert_eq!(observation.tick, 501);
    assert!(observation.powered.host_faults.is_empty());
    assert!(
        observation
            .powered
            .logs
            .iter()
            .any(|l| l.message == "Heartbeat")
    );
    assert!(observation.powered.batteries.values().all(|j| *j < 1000.));
    assert!(
        observation.powered.events.is_empty(),
        "callback events cannot deliver reentrantly in their producing boundary"
    );
    run.step().unwrap();
    let next = run.observation();
    let event = next.powered.events.front().unwrap();
    assert_eq!(event.emitted_at_ns, 1_000_000_000);
    assert_eq!(event.available_at_ns, 1_002_000_000);
    assert_eq!(event.event.values, vec![1.0]);
    assert_eq!(
        event.scope,
        vec![InstanceId::new("robot").unwrap(), board.clone()]
    );
    assert_eq!(event.run_generation, 1);
    assert_eq!(event.host_generation, 1);
    editor
        .apply(&[Edit::SetDriverConfiguration {
            component: board.into(),
            configuration: Some(DriverConfiguration {
                type_id: description.id.clone(),
                values: vec![ConfigurationValue {
                    name: "heartbeat_period".into(),
                    value: 0.02,
                    unit: "s".into(),
                }],
            }),
        }])
        .unwrap();
    editor.save().unwrap();
    let changed = capture_driver_scene(&scene);
    let mut reset = crate::run::Simulation::new(prepared, RunGeneration::new(2).unwrap()).unwrap();
    let mut restarted =
        crate::run::Simulation::new(changed, RunGeneration::new(3).unwrap()).unwrap();
    for _ in 0..12 {
        reset.step().unwrap();
        restarted.step().unwrap();
    }
    assert!(
        reset.observation().powered.events.is_empty(),
        "Reset uses the captured one-second default"
    );
    let changed = restarted.observation();
    let event = changed.powered.events.front().unwrap();
    assert_eq!(event.emitted_at_ns, 20_000_000);
    assert_eq!(event.available_at_ns, 22_000_000);
    assert_eq!(event.run_generation, 3);
    for relative in ["src/lib.rs", "simulation/src/lib.rs"] {
        let code = directory.join("robot/board/driver").join(relative);
        let previous = std::fs::read_to_string(&code).unwrap();
        assert!(previous.contains("heartbeat_period"));
        std::fs::write(&code, previous.replace("heartbeat_period", "pulse_period")).unwrap();
    }
    let (sender, receiver) =
        std::sync::mpsc::sync_channel(crate::powered::PREPARATION_REPORT_CAPACITY);
    let invalid = crate::run::Prepared::capture_for_play(
        &scene,
        &AtomicBool::new(false),
        Some(&sender),
        HostMode::LinuxVm,
        |_| {},
    );
    assert!(
        invalid
            .err()
            .unwrap()
            .contains("configuration is incompatible")
    );
    let crate::powered::PreparationUpdate::Metadata(metadata) = receiver.try_recv().unwrap() else {
        panic!("Expected actual compiled metadata")
    };
    assert_eq!(metadata.source, directory.join("robot/board/component.xml"));
    assert_eq!(
        metadata.metadata.configuration.unwrap().fields[0].name,
        "pulse_period",
        "new Rust metadata remains available to repair obsolete authored values after failed admission"
    );
    assert!(
        restarted.observation().powered.host_faults.is_empty(),
        "a failed preparation cannot mutate an existing captured world"
    );
}

#[test]
fn missing_cargo_readiness_targets_the_driver_definition_without_building() {
    let (directory, mut editor) = Editor::testing_rover();
    let drive = directory
        .path()
        .join("components/drive/component.xml")
        .canonicalize()
        .unwrap();
    std::fs::remove_file(drive.parent().unwrap().join(DRIVER_MANIFEST)).unwrap();
    editor.refresh().unwrap();
    let resolved = editor.resolved.as_ref().unwrap();
    let diagnostic = resolved
        .diagnostics
        .iter()
        .find(|d| d.issue.field.as_deref() == Some("manifest"))
        .unwrap();
    assert_eq!(diagnostic.path, drive);
    let scope = driver_configuration_target(resolved, diagnostic).unwrap();
    assert!(
        !scope.is_empty(),
        "the System must not receive its child's Cargo repair"
    );
    review(&mut editor, &scope, None, None, false, None).unwrap();
    assert_eq!(editor.active, Some(drive));
    let form = editor.integration.form.as_ref().unwrap();
    assert_eq!(form.driver.manifest, DRIVER_MANIFEST);
    assert_eq!(editor.run.state.mode, crate::run::Mode::Stopped);
    assert!(!editor.run.preparing);
}
#[test]
fn readiness_opens_the_assignment_owner_and_protects_unsaved_source_before_linked_joint_editing() {
    let (folder, mut editor) = Editor::testing_rover();
    let supply = folder
        .path()
        .join("components/electronics/components/battery/component.xml");
    let battery = std::fs::read_to_string(&supply).unwrap().replace(
        "</component>",
        r#"<battery id="reserve" body="case" capacity_j="72000" initial_j="72000" max_w="60" voltage="12"/></component>"#,
    );
    std::fs::write(&supply, battery).unwrap();
    let session = editor.session.as_mut().unwrap();
    let entry = session.entry.clone();
    let linked = session.root().source().replace(
        r#"ownership="owned" path="components/drive/component.xml""#,
        r#"ownership="external" uid="uid://mmjljon26etxb7l5y4yhc2n7um" path="components/drive/component.xml""#,
    );
    session.replace_source(&entry, &linked).unwrap();
    editor.refresh().unwrap();
    let resolved = editor.resolved.as_ref().unwrap();
    assert!(resolved.is_valid(), "{:?}", resolved.diagnostics);
    let plan = Plan::resolve(resolved, 4_000_000);
    assert_eq!(plan.batteries.len(), 2);
    let power = plan
        .issues
        .iter()
        .find(|i| matches!(i.kind, IssueKind::PowerSelection))
        .unwrap();
    open_issue(&mut editor, power);
    assert_eq!(editor.active, Some(entry.clone()));
    assert!(matches!(
        editor.integration.form.as_ref().unwrap().task,
        Task::Power { .. }
    ));
    cancel(&mut editor);
    let encoder = plan
        .issues
        .iter()
        .find(|i| {
            matches!(
                i.kind,
                IssueKind::Sampling(crate::resources::SamplingTarget::Encoder(_), _)
            )
        })
        .unwrap();
    let (scope, joint) = review_target(&editor, encoder);
    assert_eq!(scope, encoder.scope);
    review(&mut editor, &scope, joint.clone(), None, false, None).unwrap();
    assert!(
        !editor.editable(),
        "navigation cannot grant write authority to a linked definition"
    );
    assert_eq!(editor.session.as_ref().unwrap().entry, entry);
    assert!(editor.dirty());
    assert!(
        matches!(&editor.pending, Some(crate::app::Intent::OpenResourceEditor {path, joint: selected,..}) if path == &encoder.source && selected == &joint),
        "explicit source-root opening must pass through the existing unsaved-work prompt"
    );
}
