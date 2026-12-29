//! System acceptance uses real sources, selection, fields and existing source transactions.
use super::*;
use std::collections::BTreeMap;
fn fixture() -> (tempfile::TempDir, Editor) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("part.xml"), r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Drive"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/></component>"#).unwrap();
    std::fs::write(dir.path().join("system.xml"), r#"<system schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Robot"><include id="left" ownership="owned" path="part.xml"/><include id="right" ownership="owned" path="part.xml" position="0.2 0 0"/><attachment id="join" a="left.solid:body" b="right.solid:body" frame_a="0.2 0 0"/></system>"#).unwrap();
    let editor = Editor::testing(
        crate::documents::DocumentSession::open(dir.path().join("system.xml")).unwrap(),
    );
    editor.resolved.as_ref().unwrap().require_valid().unwrap();
    (dir, editor)
}
fn context() -> egui::Context {
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    ctx
}
fn frame(
    ctx: &egui::Context,
    editor: &mut Editor,
    events: Vec<egui::Event>,
) -> BTreeMap<String, egui::accesskit::Node> {
    let size = ctx
        .data(|data| data.get_temp(egui::Id::new("system-test-window-size")))
        .unwrap_or(egui::vec2(1280., 800.));
    let output = ctx.run_ui(
        egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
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
        .iter()
        .flat_map(|(_, n)| {
            [
                n.label().map(str::to_owned),
                n.value().map(|v| {
                    if n.role() == egui::accesskit::Role::TextInput {
                        format!("field-{v}")
                    } else {
                        v.to_owned()
                    }
                }),
            ]
            .into_iter()
            .flatten()
            .map(|s| (s, n.clone()))
        })
        .collect();
    output.drop_without_applying_deltas();
    nodes
}
fn draw(ctx: &egui::Context, editor: &mut Editor) -> BTreeMap<String, egui::accesskit::Node> {
    frame(ctx, editor, vec![]);
    frame(ctx, editor, vec![])
}
fn click(ctx: &egui::Context, editor: &mut Editor, label: &str) {
    let nodes = draw(ctx, editor);
    let rect = nodes
        .get(label)
        .unwrap_or_else(|| panic!("Missing {label}: {:?}", nodes.keys()))
        .bounds()
        .unwrap();
    let pos = egui::pos2(
        ((rect.x0 + rect.x1) / 2.) as f32,
        ((rect.y0 + rect.y1) / 2.) as f32,
    );
    for pressed in [true, false] {
        frame(
            ctx,
            editor,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
}
#[test]
fn standalone_system_offers_simulation_and_create_scenario() {
    let (_dir, mut editor) = fixture();
    let ctx = context();
    let nodes = draw(&ctx, &mut editor);
    assert!(!nodes.contains_key("Create Scenario"));
    assert!(!nodes.contains_key("Open Simulation"));
    crate::workbench::activity::show_test(&mut editor);
    let nodes = draw(&ctx, &mut editor);
    assert!(!nodes["Set up simulation"].is_disabled());
    click(&ctx, &mut editor, "Create Scenario");
    assert_eq!(editor.new_root.as_ref().unwrap().kind, Kind::Scenario);
    assert_eq!(editor.new_root.as_ref().unwrap().primary, editor.active);
}

#[test]
fn simulation_preview_header_names_the_subject_at_compact_width() {
    use phoxal::model::identity::InstanceId;

    for (component, subject) in [(false, "System · Robot"), (true, "Component · Drive")] {
        let (dir, initial) = fixture();
        drop(initial);
        std::fs::write(
            dir.path().join("project.xml"),
            r#"<project schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Robot" entry="system.xml">
  <definition path="system.xml"/>
  <definition path="part.xml"/>
</project>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(
            crate::documents::DocumentSession::open(dir.path().join("system.xml")).unwrap(),
        );
        if component {
            editor.enter(&InstanceId::new("left").unwrap()).unwrap();
        }
        let ctx = context();
        ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::new("system-test-window-size"),
                egui::vec2(1024., 640.),
            );
        });
        crate::workbench::activity::show_test(&mut editor);
        click(&ctx, &mut editor, "Set up simulation");
        let labels = draw(&ctx, &mut editor);
        assert!(labels.contains_key("Default ground"));
        assert!(labels.contains_key(subject), "{:?}", labels.keys());
        assert!(labels.contains_key("Simulation preview · changes affect this setup"));
        assert!(labels.contains_key("Close setup"));
        assert!(labels.contains_key("Save as Scenario…"));
        assert!(!labels.contains_key("Simulation preview"));
    }
}

#[test]
fn short_native_preview_confirmation_shows_both_lines_and_actions() {
    let (_dir, mut editor) = fixture();
    crate::try_system::begin(&mut editor).unwrap();
    editor.request(Intent::Quit);
    let ctx = context();
    ctx.data_mut(|data| {
        data.insert_temp(egui::Id::new("native-tool-window"), true);
        data.insert_temp(egui::Id::new("native-modal-id"), "unsaved-root".to_string());
        data.insert_temp(egui::Id::new("native-modal-measuring"), false);
    });
    let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(560., 220.));
    let output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(viewport),
            ..Default::default()
        },
        |ui| super::super::dialogs(ui.ctx(), &mut editor),
    );
    for label in [
        "Closing the preview clears its temporary setup and run data.",
        "Use Save as Scenario to keep the setup.",
        "Keep preview",
        "Quit Studio",
    ] {
        assert!(
            output.shapes.iter().any(|entry| {
                let egui::Shape::Text(text) = &entry.shape else {
                    return false;
                };
                text.galley.text() == label
                    && entry.clip_rect.contains_rect(text.visual_bounding_rect())
            }),
            "{label} was clipped"
        );
    }
    output.drop_without_applying_deltas();
}

#[test]
fn assembly_reference_control_stays_available_in_sketch_editing() {
    use crate::{construction, viewport::modeling_context};
    use phoxal::model::identity::InstanceId;

    let (_dir, mut editor) = fixture();
    editor.enter(&InstanceId::new("left").unwrap()).unwrap();
    let original = editor.document().unwrap().digest();
    let ctx = context();
    assert!(modeling_context::visible(&editor));
    click(&ctx, &mut editor, "Assembly references");
    assert!(!modeling_context::visible(&editor));

    construction::begin_sketch(&mut editor);
    click(&ctx, &mut editor, "XY");
    assert!(!draw(&ctx, &mut editor).contains_key("Project Reference Line"));
    click(&ctx, &mut editor, "Assembly references");
    assert!(modeling_context::visible(&editor));
    assert!(draw(&ctx, &mut editor).contains_key("Project Reference Line"));
    click(&ctx, &mut editor, "Cancel Sketch");
    assert_eq!(editor.document().unwrap().digest(), original);
    assert!(modeling_context::visible(&editor));
}

#[test]
fn connection_guidance_uses_the_active_assembly_during_in_context_design() {
    use crate::{source::Geometry, viewport::modeling_context};

    let (_dir, mut editor) = fixture();
    editor.apply(&[Edit::Remove(id("join"))]).unwrap();
    let ctx = context();
    let assert_guidance = |editor: &mut Editor, expected| {
        let nodes = draw(&ctx, editor);
        for label in ["Connect parts to simulate", "Parts awaiting connection"] {
            assert_eq!(
                nodes.contains_key(label),
                expected
                    && (label == "Parts awaiting connection"
                        || !crate::workbench::activity::design_active(editor)),
                "{label}: {:?}",
                nodes.keys()
            );
        }
    };
    assert_guidance(&mut editor, true);
    crate::workbench::activity::show_test(&mut editor);
    let nodes = draw(&ctx, &mut editor);
    assert!(nodes["Set up simulation"].is_disabled());
    assert_eq!(
        nodes["Set up simulation"].description(),
        Some("Connect the loose parts before opening the simulation.")
    );
    click(&ctx, &mut editor, "Set up simulation");
    assert!(!crate::try_system::active(&editor));
    assert!(editor.error.is_none());
    click(&ctx, &mut editor, "Assemble");

    crate::assembly_ui::design::begin(&mut editor, "Raven Offset Bracket").unwrap();
    assert!(modeling_context::visible(&editor));
    assert!(editor.graph.as_ref().unwrap().assembly_disconnected(&[]));
    assert_guidance(&mut editor, false);

    let mut plate = crate::construction::new_solid(Geometry::Box([0.04, 0.06, 0.01]));
    plate.id = id("plate");
    editor.apply(&[Edit::AddSolid(plate)]).unwrap();
    assert_guidance(&mut editor, false);

    let mut flange = crate::construction::new_solid(Geometry::Box([0.02, 0.02, 0.02]));
    flange.id = id("flange");
    flange.pose.position = [0., 0., 0.03];
    editor.apply(&[Edit::AddSolid(flange)]).unwrap();
    assert_guidance(&mut editor, true);

    crate::assembly_ui::design::cancel(&mut editor);
    assert_guidance(&mut editor, true);
}

#[test]
fn connections_add_attaches_existing_bodies_without_moving_them() {
    for same_position in [false, true] {
        attach_at_current_positions(same_position);
    }
}

#[test]
fn attachment_inspection_keeps_the_view_and_frames_both_endpoints_on_request() {
    for size in [egui::vec2(1280., 800.), egui::vec2(1024., 640.)] {
        let (_dir, mut editor) = fixture();
        let ctx = context();
        ctx.data_mut(|data| data.insert_temp(egui::Id::new("system-test-window-size"), size));
        draw(&ctx, &mut editor);
        crate::viewport::fit_all(&mut editor);
        click(&ctx, &mut editor, "Expand Connections");
        let canvas = editor.canvas;
        let view = editor.view.clone();
        let digest = editor.document().unwrap().digest();
        click(&ctx, &mut editor, "join");
        let labels = draw(&ctx, &mut editor);
        assert_eq!(editor.canvas, canvas);
        assert!(editor.view == view);
        assert_eq!(editor.document().unwrap().digest(), digest);
        assert!(labels.contains_key("Hide Inspector"), "{size:?}");
        assert!(
            labels.contains_key("Parent offset") && labels.contains_key("Done"),
            "{size:?}"
        );
        crate::viewport::fit(&mut editor);
        draw(&ctx, &mut editor);
        let clear = editor.canvas;
        let bodies = crate::viewport::bodies(&editor);
        assert_eq!(bodies.len(), 2);
        for body in bodies {
            let bounds = crate::viewport::projected_bounds(&editor, &body).unwrap();
            assert!(
                clear.contains_rect(bounds),
                "{size:?}: {bounds:?} outside {clear:?}"
            );
        }
    }
}

#[test]
fn connection_rows_keep_occurrence_names_visible_and_full_solid_endpoints_accessible() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("chassis.xml"), r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Chassis"><solid id="deck" label="Chassis deck" geometry="box" size="0.1 0.1 0.1"/><primary body="deck"/></component>"#).unwrap();
    std::fs::write(dir.path().join("bracket.xml"), r#"<component schema="1" uid="uid://illss5f5qreythvcyp2wq3pobq" name="Bracket"><solid id="plate" label="Machined bracket backplate" geometry="box" size="0.1 0.1 0.1"/><primary body="plate"/><mount id="seat" label="Bracket seat" body="plate"/></component>"#).unwrap();
    std::fs::write(dir.path().join("motor.xml"), r#"<component schema="1" uid="uid://d3wh66yddbhdjazu6kujndgio4" name="Motor"><solid id="housing" label="Gearbox housing" geometry="box" size="0.1 0.1 0.1"/><primary body="housing"/><mount id="flange" label="Motor flange" body="housing"/></component>"#).unwrap();
    let root = dir.path().join("system.xml");
    std::fs::write(&root, r#"<system schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Robot">
        <include id="chassis" label="Chassis" ownership="owned" path="chassis.xml"/>
        <include id="left_bracket" label="Left motor bracket" ownership="owned" path="bracket.xml"/>
        <include id="right_bracket" label="Right motor bracket" ownership="owned" path="bracket.xml"/>
        <include id="left_motor" label="Left drive motor" ownership="owned" path="motor.xml"/>
        <include id="right_motor" label="Right drive motor" ownership="owned" path="motor.xml"/>
        <primary child="chassis"/>
        <attachment id="attachment_00000000000000000000000000000001" a="chassis.solid:deck" b="left_bracket.solid:plate"/>
        <attachment id="attachment_00000000000000000000000000000002" a="left_bracket.solid:plate" b="left_motor.solid:housing"/>
        <attachment id="attachment_00000000000000000000000000000003" a="chassis.solid:deck" b="right_bracket.solid:plate"/>
        <attachment id="right_link" label="Right motor flange" a="right_bracket.mount:seat" b="right_motor.mount:flange"/>
    </system>"#).unwrap();
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(root).unwrap());
    editor.graph.as_ref().unwrap().require_valid().unwrap();
    let ctx = context();
    crate::ui_qualification::click(&ctx, &mut editor, "Expand Connections");
    let output = ctx.run_ui(
        egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280., 800.),
            )),
            ..Default::default()
        },
        |ui| {
            crate::workbench::show(
                ui.ctx(),
                &mut editor,
                &mut bevy_egui::EguiClipboard::default(),
            )
        },
    );
    let nodes = &output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes;
    for (title, endpoints) in [
        (
            "Chassis",
            "Chassis / Chassis deck ↔ Left motor bracket / Machined bracket backplate",
        ),
        (
            "Left motor bracket",
            "Left motor bracket / Machined bracket backplate ↔ Left drive motor / Gearbox housing",
        ),
        (
            "Chassis",
            "Chassis / Chassis deck ↔ Right motor bracket / Machined bracket backplate",
        ),
        (
            "Right motor flange",
            "Right motor bracket / Bracket seat (Right motor bracket / Machined bracket backplate) ↔ Right drive motor / Motor flange (Right drive motor / Gearbox housing)",
        ),
    ] {
        assert!(
            nodes.iter().any(|(_, node)| {
                node.label() == Some(title)
                    && node.description() == Some(endpoints)
                    && node.bounds().is_some_and(|rect| rect.y1 - rect.y0 == 44.)
            }),
            "{title}: {endpoints}"
        );
    }
    for label in ["Left motor bracket", "Right motor bracket"] {
        assert!(
            nodes.iter().any(|(_, node)| {
                node.label() == Some(label)
                    && node.description() == Some("2 uses · Bracket · Owned")
                    && node.bounds().is_some_and(|rect| rect.y1 - rect.y0 == 26.)
            }),
            "Expected compact occurrence row with full source context for {label}"
        );
    }
    for label in [
        "↔ Left motor bracket",
        "↔ Left drive motor",
        "↔ Right motor bracket",
    ] {
        assert!(output.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text) if text.galley.job.text == label && !text.galley.elided)
        }), "Missing or clipped at 250 pt: {label}");
    }
    assert!(
        output.shapes.iter().any(|shape| {
            let egui::Shape::Text(text) = &shape.shape else {
                return false;
            };
            let (parent, attached) = text.galley.job.text.split_once(" ↔ ").unwrap_or_default();
            parent.starts_with("Right motor")
                && attached.starts_with("Right drive")
                && !text.galley.elided
        }),
        "Both occurrence names must remain visible under the authored name at 250 pt"
    );
    output.drop_without_applying_deltas();
}

fn attach_at_current_positions(same_position: bool) {
    let (dir, mut editor) = fixture();
    std::fs::write(dir.path().join("part.xml"), r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Drive">
      <physical_material id="stock" name="Stock" density="1000"/>
      <solid id="body" geometry="box" size="0.1 0.1 0.1" physical_material="stock"/>
      <solid id="flange" geometry="box" size="0.03 0.03 0.03" position="0 0 0.08" physical_material="stock"/>
      <joint id="internal" kind="fixed" a="body" b="flange" frame_a="0 0 0.08"/>
      <primary body="body"/>
    </component>"#).unwrap();
    editor.refresh().unwrap();
    editor.apply(&[Edit::Remove(id("join"))]).unwrap();
    if same_position {
        editor
            .apply(&[Edit::SetPose {
                id: id("right"),
                pose: Default::default(),
            }])
            .unwrap();
    }
    let before = editor.document().unwrap();
    let placements = editor.graph.as_ref().unwrap().placements.clone();
    let poses = |editor: &Editor| {
        editor
            .graph
            .as_ref()
            .unwrap()
            .bodies
            .iter()
            .map(|(address, body)| (address.clone(), body.pose))
            .collect::<BTreeMap<_, _>>()
    };
    let before_poses = poses(&editor);
    let ctx = context();
    if same_position {
        for (index, occurrence) in ["left", "right"].into_iter().enumerate() {
            let body = editor
                .graph
                .as_ref()
                .unwrap()
                .bodies
                .keys()
                .find(|address| {
                    address.scope[0].as_str() == occurrence && address.object.as_str() == "body"
                })
                .unwrap()
                .clone();
            let hit = crate::viewport::SurfaceHit {
                id: id(occurrence),
                position: before_poses[&body].position,
                body,
                normal: [0., 0., 1.],
            };
            let selection =
                crate::construction::capture_viewport_selection(&editor, hit, None).unwrap();
            crate::construction::select(&mut editor, id(occurrence), index != 0);
            editor.construction.remember_viewport_selection(selection);
        }
    }
    click(&ctx, &mut editor, "Add to Connections");
    click(&ctx, &mut editor, "Attach at current positions…");
    let chooser = draw(&ctx, &mut editor);
    assert!(chooser.contains_key("Parent body"));
    assert!(chooser.contains_key("Attached body"));
    assert!(chooser.contains_key("Browser"));
    assert!(
        !chooser
            .keys()
            .any(|label| label.starts_with("Apply or cancel this draft"))
    );
    if same_position {
        assert!(chooser.contains_key("left / body"));
        assert!(chooser.contains_key("right / body"));
    } else {
        assert!(chooser.get("Apply attachment").unwrap().is_disabled());
        click(&ctx, &mut editor, "Choose parent from list");
        click(&ctx, &mut editor, "left / body");
        click(&ctx, &mut editor, "Choose attached body from list");
        assert!(!draw(&ctx, &mut editor).contains_key("left / flange"));
        click(&ctx, &mut editor, "right / body");
    }
    let corrected = draw(&ctx, &mut editor);
    assert!(!corrected.contains_key("Choose bodies on different Component occurrences."));
    assert!(
        !corrected
            .keys()
            .any(|label| label.starts_with("Apply or cancel this draft"))
    );
    assert_eq!(editor.document().unwrap().digest(), before.digest());

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let review = loop {
        let nodes = draw(&ctx, &mut editor);
        if nodes
            .get("Apply attachment")
            .is_some_and(|node| !node.is_disabled())
        {
            break nodes;
        }
        assert!(std::time::Instant::now() < deadline, "{nodes:?}");
        std::thread::yield_now();
    };
    assert!(review.contains_key("Attach in place"));
    assert!(review.contains_key("Browser"));
    assert!(!review.contains_key("Flip facing direction"));
    assert_eq!(
        review.contains_key("Review collision-shape overlap."),
        same_position
    );
    assert_eq!(
        review.contains_key("No significant collision-shape overlap."),
        !same_position
    );
    for address in before_poses.keys() {
        assert_eq!(
            crate::assembly_ui::attachment_review_highlight(&editor, address),
            Some(address.object.as_str() == "body")
        );
    }
    assert_eq!(editor.document().unwrap().digest(), before.digest());
    click(&ctx, &mut editor, "Apply attachment");

    let after = editor.document().unwrap();
    let [attachment] = after
        .definition()
        .integration()
        .unwrap()
        .attachments
        .as_slice()
    else {
        panic!("Expected one attachment between the selected bodies");
    };
    assert_eq!(attachment.a.to_string(), "left.solid:body");
    assert_eq!(attachment.b.to_string(), "right.solid:body");
    for (previous, current) in before
        .definition()
        .children()
        .iter()
        .zip(after.definition().children())
    {
        assert_eq!(previous.pose, current.pose);
    }
    assert_eq!(editor.graph.as_ref().unwrap().placements, placements);
    assert_eq!(poses(&editor), before_poses);
    crate::workbench::history(&mut editor, false);
    assert_eq!(editor.document().unwrap().digest(), before.digest());
}

#[test]
fn sensor_modes_and_collapsed_camera_calibration_survive_until_apply() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("component.xml");
    std::fs::write(&path, r#"<component schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Sensor review">
      <solid id="housing" geometry="box" size="0.2 0.2 0.1"/><primary body="housing"/>
      <solid id="plunger" label="Plunger" geometry="box" size="0.1 0.1 0.04" position="0 0 0.2"/>
      <camera id="depth" format="depth" body="housing" width="16" height="12" intrinsics="14 14 8 6" min_m="0" max_m="10" period_ns="20000000" freshness_ns="40000000" power_w="0.05"/>
      <contact_sensor id="contact" body="housing" period_ns="10000000" freshness_ns="20000000" power_w="0.01"/>
    </component>"#).unwrap();
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
    let ctx = context();
    ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.);
    let original = editor.document().unwrap().digest();
    let edit = |editor: &mut Editor, field, text: &str| {
        click(&ctx, editor, field);
        frame(
            &ctx,
            editor,
            vec![
                egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                },
                egui::Event::Text(text.into()),
            ],
        );
    };

    crate::integration_ui::open_feature(&mut editor, id("depth"));
    let clean = draw(&ctx, &mut editor);
    assert!(clean.contains_key("Done"));
    assert!(!clean.contains_key("Apply"));
    click(&ctx, &mut editor, "Model stereo disparity");
    let stereo = draw(&ctx, &mut editor);
    assert!(stereo.contains_key("Native disparity step"));
    assert!(!stereo["Apply"].is_disabled());
    edit(&mut editor, "Width", "16.5");
    assert!(draw(&ctx, &mut editor)["Apply"].is_disabled());
    edit(&mut editor, "Width", "65535");
    edit(&mut editor, "Height", "1080");
    assert!(draw(&ctx, &mut editor)["Apply"].is_disabled());
    edit(&mut editor, "Width", "1920");
    assert!(!draw(&ctx, &mut editor)["Apply"].is_disabled());
    click(&ctx, &mut editor, "Camera calibration");
    edit(&mut editor, "Focal length X", "18");
    click(&ctx, &mut editor, "Camera calibration");
    assert!(!draw(&ctx, &mut editor).contains_key("Focal length X"));
    assert_eq!(editor.document().unwrap().digest(), original);
    click(&ctx, &mut editor, "Apply");
    let saved = editor.document().unwrap();
    let Definition::Assembly(system) = saved.definition() else {
        panic!("Expected a System")
    };
    let camera = system.perception_sensors[0].camera.unwrap();
    assert_eq!((camera.width, camera.height), (1920, 1080));
    assert_eq!(camera.intrinsics[0], 18.);
    assert_eq!(camera.stereo.unwrap().disparity_step_px, 0.03125);

    crate::integration_ui::open_feature(&mut editor, id("contact"));
    click(&ctx, &mut editor, "Measure force along an axis");
    assert!(draw(&ctx, &mut editor).contains_key("Force range"));
    click(&ctx, &mut editor, "Cancel");
    assert_eq!(editor.document().unwrap().digest(), saved.digest());
    click(&ctx, &mut editor, "Collapse Solids");
    crate::integration_ui::open_feature(&mut editor, id("contact"));
    assert!(!draw(&ctx, &mut editor).contains_key("Force range"));
    click(&ctx, &mut editor, "Any contact");
    click(&ctx, &mut editor, "Plunger");
    assert!(!draw(&ctx, &mut editor)["Apply"].is_disabled());
    click(&ctx, &mut editor, "Measure force along an axis");
    click(&ctx, &mut editor, "Apply");
    let saved = editor.document().unwrap();
    let Definition::Assembly(system) = saved.definition() else {
        panic!("Expected a System")
    };
    assert_eq!(system.contact_sensors[0].force.unwrap().range_n, 100.);
    assert_eq!(
        system.contact_sensors[0].against.as_ref(),
        Some(&id("plunger"))
    );
}

#[test]
fn mapped_contact_sensor_shows_its_button_port_and_paired_contact_choices() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("component.xml");
    std::fs::write(&path, r#"<component schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Switch">
      <solid id="housing" label="Housing" geometry="box" size="0.2 0.2 0.1"/>
      <solid id="plunger" label="Plunger" geometry="box" size="0.1 0.1 0.04"/>
      <solid id="pad" label="Contact pad" geometry="box" size="0.1 0.1 0.04"/>
      <primary body="housing"/>
      <contact_sensor id="switch" body="plunger" against="pad" period_ns="8000000" freshness_ns="12000000"/>
      <driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="131072" fuel_per_callback="1000000"/>
      <simulation><map_button port="button.pressed" target="switch"/></simulation>
    </component>"#).unwrap();
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
    let ctx = context();
    crate::integration_ui::open_feature(&mut editor, id("switch"));
    let labels = draw(&ctx, &mut editor);
    assert!(labels.contains_key("Button output · button.pressed"));
    assert!(!labels.contains_key("Measure force along an axis"));
    assert!(labels.contains_key("Done"));
    click(&ctx, &mut editor, "Measure against");
    let choices = draw(&ctx, &mut editor);
    assert!(choices.contains_key("Housing"));
    assert!(!choices.contains_key("Any contact"));
    assert!(!choices.contains_key("Force range"));
}

#[test]
fn desktop_minimum_shows_the_full_system_name_beside_retained_preview_actions() {
    let (_dir, mut editor) = fixture();
    let name = "Driver preparation review";
    let session = editor.session.as_mut().unwrap();
    session
        .apply(&session.entry.clone(), &[Edit::RenameRoot(name.into())])
        .unwrap();
    session.save().unwrap();
    editor.refresh().unwrap();
    editor.execute(Intent::OpenSimulationPreview).unwrap();
    let preview = editor.active.as_ref().unwrap();
    editor.run.state.prepared = Some(
        crate::run::Prepared::capture(preview, &std::sync::atomic::AtomicBool::new(false)).unwrap(),
    );
    editor.execute(Intent::ReturnFromTry).unwrap();
    assert!(editor.has_preview_return());

    let ctx = context();
    let size = egui::vec2(1280., 800.);
    let labels = crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], size);
    let definition = labels[&format!("System · {name}")];
    let assemble = labels["Assemble"];
    let save = labels["Save"];
    let simulation = labels["Return to simulation · Stopped"];
    assert!(assemble.x < definition.x && definition.x < save.x);
    assert!(definition.y < save.y);
    assert!((simulation.y - save.y).abs() <= 1.);
    assert!(simulation.x < save.x);
    assert!(save.x + 15. < size.x);
}

fn rename(ctx: &egui::Context, editor: &mut Editor, value: &str) {
    draw(ctx, editor);
    let current = editor
        .document()
        .unwrap()
        .object_name(crate::assembly_ui::editing(editor).unwrap());
    click(ctx, editor, &format!("field-{current}"));
    frame(
        ctx,
        editor,
        vec![egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        }],
    );
    frame(ctx, editor, vec![egui::Event::Paste(value.into())]);
}
fn id(value: &str) -> ObjectId {
    ObjectId::new(value).unwrap()
}
#[test]
fn fresh_system_offers_child_component_creation_without_local_solid_controls() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = crate::documents::DocumentSession::create(
        dir.path(),
        Kind::System,
        phoxal::model::identity::DefinitionUid::from_bytes([195; 16]).unwrap(),
        "Fresh assembly",
    )
    .unwrap();
    session.save().unwrap();
    let mut editor = Editor::testing(session);
    let ctx = context();
    let original = editor.document().unwrap().digest();
    let nodes = draw(&ctx, &mut editor);
    for label in [
        "Add a Component to begin",
        "Create Component…",
        "Add Existing Component…",
    ] {
        assert!(
            nodes.contains_key(label),
            "missing {label}: {:?}",
            nodes.keys()
        );
    }
    assert!(!nodes.contains_key("Resources ready"));
    assert!(!nodes.contains_key("Resources"));
    assert!(!nodes.contains_key("Add Solid"));
    assert!(!nodes.contains_key("Add to Solids"));
    assert_eq!(editor.document().unwrap().digest(), original);
    click(&ctx, &mut editor, "Create Component…");
    let draft = editor.design_draft.as_ref().unwrap();
    assert_eq!(draft.parent.root().digest(), original);
    let component = editor.document().unwrap();
    assert_eq!(component.kind(), Kind::Component);
    assert_eq!(component.header().name, "Component 1");
    assert!(!editor.active.as_ref().unwrap().exists());
    let nodes = draw(&ctx, &mut editor);
    assert!(nodes.contains_key("Finish Component"));
    assert!(!nodes.contains_key("New Component name"));
}

#[test]
fn empty_project_offers_saved_components_from_the_viewport() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().canonicalize().unwrap();
    let system = project.join("system.xml");
    std::fs::write(
        &system,
        r#"<system schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Workshop"/>"#,
    )
    .unwrap();
    std::fs::write(
        project.join("part.xml"),
        r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Mounting bracket"/>"#,
    )
    .unwrap();
    std::fs::write(project.join("project.xml"), r#"<project schema="1" uid="uid://borkpyxqfjc3jlsgajq6vn3744" name="Workshop" entry="system.xml"><definition path="system.xml"/><definition path="part.xml"/></project>"#).unwrap();
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(&system).unwrap());
    let ctx = context();
    let original = editor.document().unwrap().digest();
    click(&ctx, &mut editor, "Add Existing Component…");
    let nodes = draw(&ctx, &mut editor);
    assert!(nodes.contains_key("From Library…"));
    assert!(nodes.contains_key("From File…"));
    click(&ctx, &mut editor, "From Project…");
    assert!(crate::assembly_ui::choosing_project_component(&editor));
    assert_eq!(editor.document().unwrap().digest(), original);
}

#[test]
fn a_powered_capability_exposes_supply_setup_before_adding_a_driver() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("component.xml");
    std::fs::write(
        &path,
        r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Indicator bench">
          <solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/>
          <light id="indicator" body="body" model="indicator" color="1 1 1" power_w="1"/>
        </component>"#,
    )
    .unwrap();
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
    let ctx = context();
    ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.);
    click(&ctx, &mut editor, "Develop");
    let nodes = draw(&ctx, &mut editor);
    assert_eq!(nodes["Resources"].description(), Some("Set up Power"));
    click(&ctx, &mut editor, "Resources");
    let overview = draw(&ctx, &mut editor);
    assert!(overview.contains_key("No battery"));
    assert!(!overview.contains_key("Needs attention"));
    click(&ctx, &mut editor, "Set up Power…");
    click(&ctx, &mut editor, "Add Battery…");
    click(&ctx, &mut editor, "Add and use Battery");
    assert!(draw(&ctx, &mut editor).contains_key("Current supply"));
    click(&ctx, &mut editor, "Back to Resources");
    let powered = draw(&ctx, &mut editor);
    assert!(powered.contains_key("Open Power…"));
    assert!(!powered.contains_key("No battery"));
    click(&ctx, &mut editor, "Done");
    assert_eq!(
        draw(&ctx, &mut editor)["Resources"].description(),
        Some("Ready")
    );
    let document = editor.document().unwrap();
    let Definition::Assembly(system) = document.definition() else {
        panic!()
    };
    assert!(system.integration.driver.is_none());
    let [battery] = system.batteries.as_slice() else {
        panic!("Expected the newly configured supply")
    };
    assert_eq!(
        system.power.source,
        crate::source::PowerSource::Battery(battery.id.clone())
    );
}

#[test]
fn duplicate_and_new_design_use_the_only_physical_root_without_changing_existing_links() {
    let (_dir, mut editor) = fixture();
    let original = editor.document().unwrap();
    duplicate(&mut editor, &id("right")).unwrap();
    let copy = editor.document().unwrap();
    let links = copy.definition().attachments();
    assert_eq!(links.len(), 2);
    assert_eq!(links[0], original.definition().attachments()[0]);
    assert_eq!(links[1].method, crate::source::AttachmentMethod::Placement);
    assert_eq!(links[1].a.child().unwrap().as_str(), "left");
    assert_eq!(
        links[1].b.child().unwrap().as_str(),
        editor.selected().unwrap().as_str()
    );
    assert!(editor.session.as_mut().unwrap().undo().unwrap());
    editor.refresh().unwrap();
    assert_eq!(editor.document().unwrap().digest(), original.digest());

    crate::assembly_ui::design::begin(&mut editor, "Bracket").unwrap();
    let mut shape = crate::construction::new_solid(crate::source::Geometry::Box([0.1; 3]));
    shape.pose.position = [0., 0., 0.3];
    editor
        .apply(&[
            Edit::AddSolid(shape.clone()),
            Edit::SetPrimary(crate::source::Primary::Body(shape.id)),
        ])
        .unwrap();
    crate::assembly_ui::design::finish(&mut editor).unwrap();
    let assembly = editor.document().unwrap();
    assert_eq!(assembly.definition().attachments().len(), 2);
    assert_eq!(
        assembly.definition().attachments()[1].frame_a.position,
        [0., 0., 0.3]
    );
    editor
        .graph
        .as_ref()
        .unwrap()
        .require_attachment_frames()
        .unwrap();
    assert!(editor.session.as_mut().unwrap().undo().unwrap());
    editor.refresh().unwrap();
    assert_eq!(editor.document().unwrap().digest(), original.digest());
}

#[test]
fn reused_occurrences_share_context_and_keep_anchored_inspector_actions_reachable() {
    for size in [egui::vec2(1280., 800.), egui::vec2(1024., 640.)] {
        let (_dir, mut editor) = fixture();
        let original = editor.document().unwrap().digest();
        let ctx = context();
        ctx.data_mut(|data| data.insert_temp(egui::Id::new("system-test-window-size"), size));
        click(&ctx, &mut editor, "left");
        let nodes = draw(&ctx, &mut editor);
        assert_eq!(crate::assembly_ui::editing(&editor), Some(&id("left")));
        assert!(
            !editor.has_editor_draft(),
            "Viewing a saved occurrence is not an unapplied edit"
        );
        assert_eq!(nodes["right"].description(), Some("2 uses · Drive · Owned"));
        assert!(nodes.contains_key("Drive · Owned · 2 uses"));
        assert!(!nodes["Save"].is_disabled());
        let inspector = ui::panels::object_rect(&ctx).unwrap();
        let visible = crate::workbench::design_overlay::frame_rect(&editor);
        assert!(editor.canvas.contains_rect(inspector));
        for label in ["Open in new tab", "Use Separate Copy…", "Remove", "Done"] {
            let r = nodes[label].bounds().unwrap();
            assert!(
                r.x0 >= f64::from(visible.right()) && r.x1 <= f64::from(inspector.right()),
                "{label} extends beyond the Inspector: {r:?}"
            );
            assert!(
                r.y1 <= f64::from(inspector.bottom()),
                "{label} clipped: {r:?}"
            );
        }
        let provenance = nodes["Drive · Owned · 2 uses"].bounds().unwrap();
        for label in ["Open in new tab", "Use Separate Copy…"] {
            assert!(nodes[label].bounds().unwrap().y1 <= provenance.y0);
        }
        assert!(!nodes.contains_key("Apply"));
        assert_eq!(editor.document().unwrap().digest(), original);
        editor.save().unwrap();
        click(&ctx, &mut editor, "Open in new tab");
        assert!(editor.occurrence.is_empty());
        assert_eq!(editor.document_tabs().len(), 2);
        assert_eq!(editor.document().unwrap().header().name, "Drive");
        assert!(!crate::assembly_ui::has_draft(&editor));
        click(&ctx, &mut editor, "Back in navigation");
        assert_eq!(editor.document().unwrap().digest(), original);
    }
}
#[test]
fn linked_component_keeps_read_only_visible_in_compact_design() {
    let (_folder, editor) = fixture();
    let system = editor.active.clone().unwrap();
    drop(editor);
    let source = std::fs::read_to_string(&system).unwrap().replace(
        r#"ownership="owned" path="part.xml""#,
        r#"ownership="external" uid="uid://mmjljon26etxb7l5y4yhc2n7um" path="part.xml""#,
    );
    std::fs::write(&system, source).unwrap();
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(&system).unwrap());
    editor
        .enter(&crate::model::identity::InstanceId::new("left").unwrap())
        .unwrap();
    assert!(!editor.editable());
    let ctx = context();
    ctx.data_mut(|data| {
        data.insert_temp(
            egui::Id::new("system-test-window-size"),
            egui::vec2(1024., 640.),
        )
    });
    let nodes = draw(&ctx, &mut editor);
    let mode = nodes["Assemble"].bounds().unwrap();
    let status = nodes["Read-only definition"].bounds().unwrap();
    assert!(mode.y1 < status.y0 && mode.x1 <= 1024.);
    assert!(!nodes.contains_key("Open Simulation"));
    assert!(nodes["Save"].is_disabled());
}

#[test]
fn occurrence_name_draft_pins_selection_then_commits_parent_only_in_one_undo() {
    let (dir, mut editor) = fixture();
    let ctx = context();
    let original = editor.document().unwrap().source().to_owned();
    let part = std::fs::read(dir.path().join("part.xml")).unwrap();
    click(&ctx, &mut editor, "left");
    rename(&ctx, &mut editor, "Left drive");
    assert!(editor.has_editor_draft());
    click(&ctx, &mut editor, "right");
    let nodes = draw(&ctx, &mut editor);
    assert_eq!(crate::assembly_ui::editing(&editor), Some(&id("left")));
    assert!(nodes.contains_key("field-Left drive"));
    assert!(!nodes["Save"].is_disabled());
    assert!(nodes["Open in new tab"].is_disabled());
    assert!(nodes["Remove"].is_disabled());
    assert!(
        editor
            .enter(&phoxal::model::identity::InstanceId::new("right").unwrap())
            .is_err()
    );
    editor.save().unwrap();
    assert!(editor.has_editor_draft());
    assert_eq!(editor.document().unwrap().source(), original);
    click(&ctx, &mut editor, "Apply");
    draw(&ctx, &mut editor);
    assert_eq!(
        editor.document().unwrap().object_name(&id("left")),
        "Left drive"
    );
    assert_eq!(crate::assembly_ui::editing(&editor), Some(&id("right")));
    assert_eq!(std::fs::read(dir.path().join("part.xml")).unwrap(), part);
    crate::workbench::history(&mut editor, false);
    let nodes = draw(&ctx, &mut editor);
    assert!(
        !nodes["Open in new tab"].is_disabled(),
        "Clean occurrence properties must refresh after source Undo"
    );
    assert!(
        !nodes.contains_key("Source changed. Close and reopen this occurrence before editing.")
    );
    assert_eq!(editor.document().unwrap().source(), original);
    assert!(!editor.session.as_mut().unwrap().undo().unwrap());
}
#[test]
fn cancel_occurrence_draft_follows_pending_selection_and_remove_retains_definition_and_undo() {
    let (dir, mut editor) = fixture();
    let ctx = context();
    let original = editor.document().unwrap().source().to_owned();
    let part = std::fs::read(dir.path().join("part.xml")).unwrap();
    click(&ctx, &mut editor, "left");
    rename(&ctx, &mut editor, "Unapplied");
    click(&ctx, &mut editor, "right");
    click(&ctx, &mut editor, "Cancel");
    draw(&ctx, &mut editor);
    assert_eq!(crate::assembly_ui::editing(&editor), Some(&id("right")));
    assert_eq!(editor.document().unwrap().source(), original);
    click(&ctx, &mut editor, "Remove");
    draw(&ctx, &mut editor);
    assert!(editor.document().unwrap().object_element("right").is_none());
    assert!(editor.document().unwrap().object_element("join").is_none());
    assert_eq!(std::fs::read(dir.path().join("part.xml")).unwrap(), part);
    crate::assembly_ui::cancel(&mut editor);
    crate::workbench::history(&mut editor, false);
    assert_eq!(editor.document().unwrap().source(), original);
}

#[test]
fn search_finds_reused_definitions_by_visible_source_context_and_keeps_the_exact_occurrence() {
    let (_dir, mut editor) = fixture();
    let ctx = context();
    let original = editor.document().unwrap().digest();
    click(&ctx, &mut editor, "Search Browser");
    frame(
        &ctx,
        &mut editor,
        vec![egui::Event::Paste("Component Drive owned".into())],
    );
    let nodes = draw(&ctx, &mut editor);
    assert!(nodes.contains_key("2 results"));
    for name in ["left", "right"] {
        assert_eq!(
            nodes[name].description(),
            Some("Component · 2 uses · Drive · Owned")
        );
    }
    click(&ctx, &mut editor, "right");
    assert!(draw(&ctx, &mut editor).contains_key("field-right"));
    assert_eq!(editor.selected(), Some(&id("right")));
    assert_eq!(crate::assembly_ui::editing(&editor), Some(&id("right")));
    assert_eq!(editor.document().unwrap().digest(), original);
}

#[test]
fn scene_search_distinguishes_system_and_component_occurrences() {
    let (dir, _) = fixture();
    let scene = dir.path().join("scene.xml");
    std::fs::write(
        &scene,
        r#"<scene schema="1" uid="uid://aebagbafaydqqcikbmga2dqpca" name="Workshop">
          <include id="robot" ownership="owned" path="system.xml"/>
          <include id="spare" ownership="owned" path="part.xml" position="0.4 0 0"/>
        </scene>"#,
    )
    .unwrap();
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(scene).unwrap());
    editor.resolved.as_ref().unwrap().require_valid().unwrap();
    let ctx = context();
    click(&ctx, &mut editor, "Search Browser");
    frame(&ctx, &mut editor, vec![egui::Event::Paste("owned".into())]);
    let output = ctx.run_ui(egui::RawInput::default(), |ui| {
        assert!(crate::workbench::structure::show(ui, &mut editor, false));
    });
    let rows = &output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes;
    for (name, description) in [
        ("robot", "System · Robot · Owned"),
        ("spare", "Component · 3 uses · Drive · Owned"),
    ] {
        assert!(rows.iter().any(|(_, node)| {
            node.label() == Some(name) && node.description() == Some(description)
        }));
    }
    output.drop_without_applying_deltas();
}
