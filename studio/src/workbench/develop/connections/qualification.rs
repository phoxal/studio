use super::*;
use std::{
    fs,
    time::{Duration, Instant},
};

#[test]
#[ignore = "requires the managed Linux builder"]
fn connection_discloses_payload_fields_without_editing_the_system() {
    let (_directory, mut editor) = super::super::qualification::fixture();
    let original = editor.document().unwrap().digest();
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    super::super::Activity::Develop.select(&mut editor);
    for action in ["Validate", "Table"] {
        let nodes = frame(&ctx, &mut editor, None);
        click(
            &ctx,
            &mut editor,
            control(&nodes, action).1.bounds().unwrap(),
        );
        if action == "Validate" {
            wait_for(&ctx, &mut editor, "Last validation passed");
        }
    }
    let nodes = frame(&ctx, &mut editor, None);
    let (target, _) = control(
        &nodes,
        "Indicator · light.set to Button and indicator · light.set",
    );
    frame(
        &ctx,
        &mut editor,
        Some(egui::Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                action: egui::accesskit::Action::Click,
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node: *target,
                data: None,
            },
        )),
    );
    assert_eq!(editor.selected().unwrap().as_str(), "set_indicator");
    let nodes = frame(&ctx, &mut editor, None);
    click(
        &ctx,
        &mut editor,
        control(&nodes, "SetLight").1.bounds().unwrap(),
    );
    let nodes = frame(&ctx, &mut editor, None);
    for expected in ["effect_ms", "· u32", "on", "· Boolean"] {
        assert!(
            nodes
                .iter()
                .any(|(_, node)| node.label().or_else(|| node.value()) == Some(expected)),
            "missing field details {expected}"
        );
    }
    assert_eq!(editor.document().unwrap().digest(), original);
    assert!(!editor.source_dirty());
}

#[test]
#[ignore = "requires the managed Linux builder"]
fn connect_two_graph_routes_without_revalidating_between_them() {
    let (directory, editor) = super::super::qualification::fixture();
    drop(editor);
    let path = directory.path().join("system.xml");
    let xml = fs::read_to_string(&path).unwrap();
    fs::write(
        &path,
        xml.lines()
            .filter(|line| !line.trim_start().starts_with("<connection "))
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    super::super::Activity::Develop.select(&mut editor);
    frame(&ctx, &mut editor, None);
    let validate = control(&frame(&ctx, &mut editor, None), "Validate")
        .1
        .bounds()
        .unwrap();
    click(&ctx, &mut editor, validate);
    wait_for(&ctx, &mut editor, "Last validation passed");

    for (index, (from, to)) in [
        ("controls.button.pressed", "indicator.button.pressed"),
        ("indicator.light.set", "controls.light.set"),
    ]
    .into_iter()
    .enumerate()
    {
        // The live graph must expose the output before an ordinary drop can start.
        control(
            &frame(&ctx, &mut editor, None),
            &format!("Connect from {from}"),
        );
        let mut develop = std::mem::take(&mut editor.activity.develop);
        develop.select(&mut editor, &ctx, super::super::Selection::NewConnection);
        editor.activity.develop = develop;
        let doc = editor.document().unwrap();
        let from = PortReference::parse(from).unwrap();
        let to = PortReference::parse(to).unwrap();
        editor.activity.develop.connection = begin_add(&editor, &doc, Some(&from), Some(&to));
        assert!(compatibility::reviewed_inputs(&editor, &from, &to, false).is_err());
        wait_for(&ctx, &mut editor, "Compatible");
        assert_eq!(editor.document().unwrap().digest(), doc.digest());
        let connect = control(&frame(&ctx, &mut editor, None), "Connect")
            .1
            .bounds()
            .unwrap();
        click(&ctx, &mut editor, connect);
        wait_for(&ctx, &mut editor, "Wiring changed");
        let document = editor.document().unwrap();
        let connections = system(&document).unwrap();
        assert_eq!(connections.len(), index + 1);
        assert!(
            connections
                .iter()
                .any(|link| link.from == from && link.to == to)
        );
        assert!(!software_check::last_check_passed_for_source(&mut editor));
    }

    let rust = directory.path().join("behaviors/indicator/src/lib.rs");
    fs::write(rust, "compile_error!(\"stale Button Indicator source\");").unwrap();
    wait_for(&ctx, &mut editor, "Validation outdated");
    assert!(software_check::displayed_ports(&mut editor).is_empty());
    assert!(!software_check::building(&editor));
}

#[test]
#[ignore = "requires the managed Linux builder"]
fn selected_input_review_survives_compatibility_recheck_in_the_inspector() {
    let (directory, editor) = super::super::qualification::fixture();
    drop(editor);
    let system = directory.path().join("system.xml");
    let xml = fs::read_to_string(&system).unwrap();
    fs::write(
        &system,
        xml.lines()
            .filter(|line| !line.contains("id=\"set_indicator\""))
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
    let rust = directory.path().join("behaviors/indicator/src/lib.rs");
    let code = fs::read_to_string(&rust).unwrap();
    fs::write(
        &rust,
        code.replace("light::{LightClient, SetLight},", "")
            .replace("pub light: LightClient,", "pub light: IndicatorOutput,")
            .replace(
                "SetLight { on, effect_ms: 100 }",
                "IndicatorSignal { on, effect_ms: 100 }",
            )
            .replace(
                "#[phoxal::ports]",
                "#[phoxal::payload]\npub struct IndicatorSignal { on: bool, effect_ms: u32 }\n\
                 #[phoxal::payload]\npub struct IntensitySignal { on: bool, intensity: i32 }\n\
                 #[phoxal::ports]\npub struct IndicatorOutput {\n\
                     pub set: phoxal::port::CommandOut<IndicatorSignal>,\n\
                     pub wrong_payload: phoxal::port::CommandOut<IntensitySignal>,\n\
                 }\n\
                 #[phoxal::ports]",
            ),
    )
    .unwrap();
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(system).unwrap());
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    super::super::Activity::Develop.select(&mut editor);
    frame(&ctx, &mut editor, None);

    // Seed the same Inspector draft that dropping the graph connection creates.
    let mut develop = std::mem::take(&mut editor.activity.develop);
    develop.select(&mut editor, &ctx, super::super::Selection::NewConnection);
    editor.activity.develop = develop;
    let doc = editor.document().unwrap();
    let output = PortReference::parse("indicator.light.set").unwrap();
    let input = PortReference::parse("controls.light.set").unwrap();
    editor.activity.develop.connection = begin_add(&editor, &doc, Some(&output), Some(&input));

    wait_for(
        &ctx,
        &mut editor,
        "No available inputs passed the Rust check.",
    );
    let before = frame(&ctx, &mut editor, None);
    let action = control(&before, "Review Selected Input");
    let target = action.0;
    let bounds = action.1.bounds();
    std::thread::sleep(Duration::from_millis(1050));
    let refreshing = frame(&ctx, &mut editor, None);
    let refresh_action = control(&refreshing, "Review Selected Input");
    assert_eq!(
        (refresh_action.0, refresh_action.1.bounds()),
        (target, bounds)
    );
    frame(
        &ctx,
        &mut editor,
        Some(egui::Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                action: egui::accesskit::Action::Click,
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node: target,
                data: None,
            },
        )),
    );
    wait_for(&ctx, &mut editor, "Matching wire schemas");
    assert!(
        !control(&frame(&ctx, &mut editor, None), "Confirm and Connect")
            .1
            .is_disabled()
    );
    assert_eq!(editor.document().unwrap().digest(), doc.digest());

    let bounds = control(&frame(&ctx, &mut editor, None), "Cancel")
        .1
        .bounds()
        .unwrap();
    click(&ctx, &mut editor, bounds);
    let wrong = PortReference::parse("indicator.light.wrong_payload").unwrap();
    let mut develop = std::mem::take(&mut editor.activity.develop);
    develop.select(&mut editor, &ctx, super::super::Selection::NewConnection);
    editor.activity.develop = develop;
    editor.activity.develop.connection = begin_add(&editor, &doc, Some(&wrong), Some(&input));
    wait_for(
        &ctx,
        &mut editor,
        "No available inputs passed the Rust check.",
    );
    let nodes = frame(&ctx, &mut editor, None);
    click(
        &ctx,
        &mut editor,
        control(&nodes, "Review Selected Input").1.bounds().unwrap(),
    );
    wait_for(
        &ctx,
        &mut editor,
        "These payloads have different wire schemas. Use a Behavior to transform the payload.",
    );
    assert!(
        control(&frame(&ctx, &mut editor, None), "Connect")
            .1
            .is_disabled()
    );
    assert_eq!(editor.document().unwrap().digest(), doc.digest());
}

type Nodes = Vec<(egui::accesskit::NodeId, egui::accesskit::Node)>;

fn frame(ctx: &egui::Context, editor: &mut Editor, event: Option<egui::Event>) -> Nodes {
    let output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280., 800.),
            )),
            focused: true,
            events: event.into_iter().collect(),
            ..Default::default()
        },
        |ui| crate::workbench::show(ui.ctx(), editor, &mut bevy_egui::EguiClipboard::default()),
    );
    let nodes = output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .clone();
    output.drop_without_applying_deltas();
    nodes
}

fn control<'a>(
    nodes: &'a Nodes,
    name: &str,
) -> &'a (egui::accesskit::NodeId, egui::accesskit::Node) {
    nodes
        .iter()
        .find(|(_, node)| node.label() == Some(name))
        .unwrap_or_else(|| panic!("Missing Inspector control {name}"))
}

fn click(ctx: &egui::Context, editor: &mut Editor, bounds: egui::accesskit::Rect) {
    let pos = egui::pos2(
        ((bounds.x0 + bounds.x1) * 0.5) as f32,
        ((bounds.y0 + bounds.y1) * 0.5) as f32,
    );
    frame(ctx, editor, Some(egui::Event::PointerMoved(pos)));
    for pressed in [true, false] {
        frame(
            ctx,
            editor,
            Some(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }),
        );
    }
}

fn wait_for(ctx: &egui::Context, editor: &mut Editor, label: &str) {
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        software_check::poll(editor);
        let nodes = frame(ctx, editor, None);
        if nodes
            .iter()
            .any(|(_, node)| node.label().or_else(|| node.value()) == Some(label))
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "Missing {label}. Visible labels: {:?}",
            nodes
                .iter()
                .filter_map(|(_, node)| node.label().or_else(|| node.value()))
                .collect::<Vec<_>>()
        );
        std::thread::sleep(Duration::from_millis(16));
    }
}
