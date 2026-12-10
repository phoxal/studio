use super::*;
fn fixture() -> (tempfile::TempDir, Editor) {
    let dir = tempfile::tempdir().unwrap();
    let source = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/fixtures/capability-inspection/receiver.xml"),
    )
    .unwrap();
    let source = source
        .lines()
        .filter(|line| !line.starts_with("<driver "))
        .collect::<Vec<_>>()
        .join("\n")
        .replace("</component>", "<solid id=\"rotor\" geometry=\"box\" size=\"0.04 0.04 0.04\" position=\"0 0.2 0\"/><joint id=\"drive\" a=\"housing\" b=\"rotor\" kind=\"rotational\" axis=\"0 0 1\"><actuation max_torque=\"2\" max_speed=\"1\" idle_w=\"0.1\" max_w=\"4\"/></joint></component>");
    std::fs::write(dir.path().join("component.xml"), source).unwrap();
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(dir.path()).unwrap());
    editor.view.joint_markers = true;
    editor.view.capability_frames = true;
    assert!(
        editor.document().unwrap().is_valid(),
        "{:?}",
        editor.document().unwrap().issues()
    );
    (dir, editor)
}
#[test]
fn physical_badges_use_distinct_symbols_and_actual_frames_without_invented_mounts() {
    let (_dir, editor) = fixture();
    let original = editor.document().unwrap().digest();
    let markers = collect(&editor);
    let kinds = markers
        .iter()
        .map(|m| m.kind)
        .collect::<std::collections::BTreeSet<_>>();
    for kind in [
        "Battery",
        "Computing",
        "Contact sensor",
        "IMU",
        "Indicator Light",
        "Charging port",
        "Actuation",
        "Encoder",
        "Brake",
        "Linear Joint",
    ] {
        assert!(kinds.contains(kind), "missing {kind}: {kinds:?}");
    }
    let imu = markers.iter().find(|m| m.kind == "IMU").unwrap();
    assert_eq!(imu.pose.position, [0.03, 0., 0.02]);
    let battery = markers.iter().find(|m| m.kind == "Battery").unwrap();
    assert_eq!(battery.pose.position, [0., 0., 0.]);
    assert!(!battery.located);
    let joint = markers.iter().find(|m| m.kind == "Linear Joint").unwrap();
    let endpoints = joint.endpoints.as_ref().unwrap();
    assert_eq!(
        endpoints,
        &[
            editor
                .document()
                .unwrap()
                .object_name(&ObjectId::new("housing").unwrap()),
            editor
                .document()
                .unwrap()
                .object_name(&ObjectId::new("slider").unwrap()),
        ]
    );
    let icons = markers
        .iter()
        .map(|m| m.icon)
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(
        icons.len(),
        kinds.len(),
        "Every capability and Joint type has its own symbol"
    );
    assert_eq!(editor.document().unwrap().digest(), original);
}
fn frame(
    ctx: &egui::Context,
    editor: &mut Editor,
    events: Vec<egui::Event>,
) -> Vec<egui::accesskit::Node> {
    let out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1440., 900.),
            )),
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
#[test]
fn badge_clusters_keep_hit_targets_and_hover_stable_and_click_opens_the_capability() {
    let (_dir, mut editor) = fixture();
    let source = editor.document().unwrap().digest();
    let ctx = egui::Context::default();
    ui::install(&ctx);
    ctx.enable_accesskit();
    for _ in 0..3 {
        frame(&ctx, &mut editor, vec![]);
    }
    let nodes = frame(&ctx, &mut editor, vec![]);
    let badges = nodes
        .iter()
        .filter(|n| {
            n.role() == egui::accesskit::Role::Button
                && n.label()
                    .is_some_and(|label| label.starts_with("Viewport "))
        })
        .collect::<Vec<_>>();
    assert!(
        badges.len() >= 5,
        "{:?}",
        nodes.iter().filter_map(|n| n.label()).collect::<Vec<_>>()
    );
    for (i, node) in badges.iter().enumerate() {
        let a = node.bounds().unwrap();
        assert!(
            a.x1 - a.x0 >= 29.99 && a.y1 - a.y0 >= 29.99,
            "{:?} {:?}",
            node.label(),
            a
        );
        for other in &badges[i + 1..] {
            let b = other.bounds().unwrap();
            assert!(
                a.x1 <= b.x0 || b.x1 <= a.x0 || a.y1 <= b.y0 || b.y1 <= a.y0,
                "badges overlap"
            );
        }
    }
    let target = badges
        .iter()
        .find(|n| n.label().unwrap().contains("references"))
        .or_else(|| {
            badges
                .iter()
                .find(|n| n.label().unwrap().ends_with("· Computing"))
        })
        .unwrap();
    let bounds = target.bounds().unwrap();
    let at = egui::pos2(
        ((bounds.x0 + bounds.x1) / 2.) as f32,
        ((bounds.y0 + bounds.y1) / 2.) as f32,
    );
    let hovered = frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(at)]);
    for before in &badges {
        let after = hovered
            .iter()
            .find(|n| n.label() == before.label())
            .unwrap();
        assert_eq!(
            before.bounds(),
            after.bounds(),
            "hover must not move capability badges"
        );
    }
    let camera = editor.view.clone();
    for pressed in [true, false] {
        frame(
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
        );
    }
    let nodes = frame(&ctx, &mut editor, vec![]);
    if let Some(item) = nodes.iter().find(|n| {
        n.role() == egui::accesskit::Role::MenuItem
            && n.label().is_some_and(|l| l.ends_with("· Computing"))
    }) {
        let b = item.bounds().unwrap();
        let at = egui::pos2(((b.x0 + b.x1) / 2.) as f32, ((b.y0 + b.y1) / 2.) as f32);
        for pressed in [true, false] {
            frame(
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
            );
        }
    }
    assert_eq!(editor.selected().unwrap().as_str(), "computer");
    assert!(crate::integration_ui::task_open(&editor));
    assert!(crate::construction::editing(&editor).is_none());
    assert!(editor.view == camera);
    assert_eq!(editor.document().unwrap().digest(), source);
    editor.view.capability_frames = false;
    editor.view.joint_markers = false;
    let nodes = frame(&ctx, &mut editor, vec![]);
    assert!(
        !nodes
            .iter()
            .any(|n| n.label().is_some_and(|l| l.starts_with("Viewport ")))
    );
}

#[test]
fn marker_review_covers_every_joint_type_and_runtime_uses_the_retained_frames() {
    use std::sync::{Arc, atomic::AtomicBool};
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/fixtures/workbench/marker-review/scene.xml");
    let prepared = crate::run::Prepared::capture(&path, &AtomicBool::new(false)).unwrap();
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(&path).unwrap());
    editor.view.joint_markers = true;
    editor.view.capability_frames = true;
    editor.run.state.prepared = Some(prepared.clone());
    editor.run.state.mode = crate::run::Mode::Paused;
    let before = collect(&editor);
    for kind in ["Rotational Joint", "Linear Joint", "Fixed Joint"] {
        assert!(before.iter().any(|m| m.kind == kind), "missing {kind}");
    }
    let imu_before = before.iter().find(|m| m.kind == "IMU").unwrap().pose;
    let scope = vec![phoxal::model::identity::InstanceId::new("workshop").unwrap()];
    let mut model = prepared.graph.assembly(&scope).unwrap().imus[0].clone();
    model.pose.position = [0.08, 0.01, 0.03];
    let source = path
        .parent()
        .unwrap()
        .join("component.xml")
        .canonicalize()
        .unwrap();
    editor
        .session
        .as_mut()
        .unwrap()
        .apply(&source, &[crate::source::Edit::SetImu(model)])
        .unwrap();
    editor.refresh().unwrap();
    assert_eq!(
        collect(&editor)
            .iter()
            .find(|m| m.kind == "IMU")
            .unwrap()
            .pose,
        imu_before
    );
    assert!(Arc::ptr_eq(
        editor.run.state.prepared.as_ref().unwrap(),
        &prepared
    ));
    editor.run.state.mode = crate::run::Mode::Stopped;
    assert_eq!(
        collect(&editor)
            .iter()
            .find(|m| m.kind == "IMU")
            .unwrap()
            .pose
            .position,
        [0.08, 0.01, 0.03]
    );
}

fn click_node(ctx: &egui::Context, editor: &mut Editor, node: &egui::accesskit::Node) {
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
#[test]
fn large_component_groups_nearby_markers_and_search_opens_the_exact_reference() {
    let (_dir, _) = fixture();
    let source = std::fs::read_to_string(_dir.path().join("component.xml")).unwrap();
    let probes = (0..48).map(|i| format!(r#"<imu id="probe_{i:02}" body="housing" model="ideal" position="0 0 0" period_ns="2000000" freshness_ns="6000000" power_w="0.01"/>"#)).collect::<String>();
    std::fs::write(
        _dir.path().join("component.xml"),
        source.replace("</component>", &(probes + "</component>")),
    )
    .unwrap();
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(_dir.path()).unwrap());
    editor.view.joint_markers = true;
    editor.view.capability_frames = true;
    assert!(
        editor.document().unwrap().issues().is_empty(),
        "{:?}",
        editor.document().unwrap().issues()
    );
    let source = editor.document().unwrap().digest();
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    for _ in 0..3 {
        frame(&ctx, &mut editor, vec![]);
    }
    let nodes = frame(&ctx, &mut editor, vec![]);
    let groups = nodes
        .iter()
        .filter(|n| {
            n.role() == egui::accesskit::Role::Button
                && n.label()
                    .is_some_and(|s| s.starts_with("Viewport ") && s.ends_with(" references"))
        })
        .collect::<Vec<_>>();
    assert!(!groups.is_empty());
    assert!(
        nodes
            .iter()
            .filter(|n| n.role() == egui::accesskit::Role::Button
                && n.label().is_some_and(|s| s.starts_with("Viewport ")))
            .count()
            < 20,
        "Dense assembly must not become dozens of overlapping badges"
    );
    let dense = groups
        .iter()
        .max_by_key(|n| {
            n.label()
                .unwrap()
                .split_whitespace()
                .nth(1)
                .unwrap()
                .parse::<usize>()
                .unwrap()
        })
        .unwrap();
    let old_canvas = editor.canvas;
    let cluster_bounds = dense.bounds();
    click_node(&ctx, &mut editor, dense);
    let nodes = frame(&ctx, &mut editor, vec![]);
    let search = nodes
        .iter()
        .find(|n| {
            n.role() == egui::accesskit::Role::TextInput && n.bounds().is_some_and(|b| b.x0 > 280.)
        })
        .unwrap();
    click_node(&ctx, &mut editor, search);
    frame(
        &ctx,
        &mut editor,
        vec![egui::Event::Text("Probe 43".into())],
    );
    let nodes = frame(&ctx, &mut editor, vec![]);
    let choices = nodes
        .iter()
        .filter(|n| n.role() == egui::accesskit::Role::MenuItem)
        .collect::<Vec<_>>();
    assert_eq!(
        choices.len(),
        1,
        "{:?}",
        choices.iter().filter_map(|n| n.label()).collect::<Vec<_>>()
    );
    assert_eq!(choices[0].label(), Some("Probe 43 · IMU"));
    click_node(&ctx, &mut editor, choices[0]);
    assert_eq!(editor.selected().unwrap().as_str(), "probe_43");
    frame(&ctx, &mut editor, vec![]);
    let nodes = frame(&ctx, &mut editor, vec![]);
    assert!(
        nodes
            .iter()
            .any(|n| n.label() == Some("Viewport Probe 43 · IMU")),
        "Selected reference must stay individually visible"
    );
    let remaining = nodes
        .iter()
        .filter(|n| {
            n.label()
                .is_some_and(|s| s.starts_with("Viewport ") && s.ends_with(" references"))
        })
        .max_by_key(|n| {
            n.label()
                .unwrap()
                .split_whitespace()
                .nth(1)
                .unwrap()
                .parse::<usize>()
                .unwrap()
        })
        .unwrap();
    let old = cluster_bounds.unwrap();
    let new = remaining.bounds().unwrap();
    let dx = f64::from(editor.canvas.center().x - old_canvas.center().x);
    assert!((new.x0 - old.x0 - dx).abs() < 1.);
    assert!((new.y0 - old.y0).abs() < 1.);
    assert_eq!(editor.document().unwrap().digest(), source);
    assert!(!editor.dirty());
}

#[test]
fn marker_slots_follow_the_canvas_and_restore_when_properties_closes() {
    let (_dir, mut editor) = fixture();
    let source = editor.document().unwrap().digest();
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    for _ in 0..3 {
        frame(&ctx, &mut editor, vec![]);
    }
    let snapshot = |nodes: Vec<egui::accesskit::Node>| {
        nodes
            .into_iter()
            .filter(|n| {
                n.role() == egui::accesskit::Role::Button
                    && n.label().is_some_and(|l| l.starts_with("Viewport "))
            })
            .map(|n| (n.label().unwrap().to_owned(), n.bounds().unwrap()))
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let nodes = frame(&ctx, &mut editor, vec![]);
    let light = nodes
        .iter()
        .find(|n| {
            n.label()
                .is_some_and(|l| l.starts_with("Viewport ") && l.ends_with("· Indicator Light"))
        })
        .unwrap()
        .clone();
    let original = snapshot(nodes);
    let baseline_canvas = editor.canvas;
    let camera = editor.view.clone();
    click_node(&ctx, &mut editor, &light);
    for position in [[1100., 820.], [900., 650.], [1300., 780.]] {
        crate::ui::panels::update(&ctx, "integration-editor", |p| p.position = Some(position));
        for _ in 0..3 {
            frame(&ctx, &mut editor, vec![]);
        }
        let current = snapshot(frame(&ctx, &mut editor, vec![]));
        let dx = f64::from(editor.canvas.center().x - baseline_canvas.center().x);
        assert_eq!(
            current.keys().collect::<Vec<_>>(),
            original.keys().collect::<Vec<_>>()
        );
        for (label, before) in &original {
            let after = current[label];
            assert!((after.x0 - before.x0 - dx).abs() < 1., "{label}");
            assert!((after.y0 - before.y0).abs() < 1., "{label}");
        }
    }
    crate::integration_ui::cancel(&mut editor);
    for _ in 0..3 {
        frame(&ctx, &mut editor, vec![]);
    }
    assert_eq!(
        snapshot(frame(&ctx, &mut editor, vec![])),
        original,
        "Closing must not leave a reserved panel rectangle"
    );
    assert!(editor.view == camera);
    assert_eq!(editor.document().unwrap().digest(), source);
}

#[test]
fn capability_display_names_survive_model_edits_save_reopen_and_undo() {
    for id in [
        "cell", "computer", "socket", "switch", "touch", "inertial", "led",
    ] {
        let (dir, mut editor) = fixture();
        let object = ObjectId::new(id).unwrap();
        let document = editor.document().unwrap();
        let original = document.digest();
        let original_name = document.object_name(&object);
        let name = format!("Review {id}");
        editor
            .apply(&[crate::source::Edit::Rename {
                id: object.clone(),
                label: name.clone(),
            }])
            .unwrap();
        assert!(
            editor.document().unwrap().issues().is_empty(),
            "{id}: {:?}",
            editor.document().unwrap().issues()
        );
        let doc = editor.document().unwrap();
        let crate::source::Definition::Assembly(c) = doc.definition() else {
            panic!()
        };
        let edit = match id {
            "cell" => {
                let mut v = c.batteries[0].clone();
                v.capacity_j += 1.;
                crate::source::Edit::SetBattery(v)
            }
            "computer" => crate::source::Edit::SetComputing(c.computing[0].clone()),
            "socket" => {
                let mut v = c.charge_ports[0].clone();
                v.maximum_w += 1.;
                crate::source::Edit::SetChargePort(v)
            }
            "switch" | "touch" => {
                let mut v = c
                    .contact_sensors
                    .iter()
                    .find(|sensor| sensor.id == object)
                    .unwrap()
                    .clone();
                v.power_w += 0.01;
                crate::source::Edit::SetContactSensor(v)
            }
            "inertial" => {
                let mut v = c.imus[0].clone();
                v.power_w += 0.01;
                crate::source::Edit::SetImu(v)
            }
            "led" => {
                let mut v = c.lights[0].clone();
                v.power_w += 0.01;
                crate::source::Edit::SetLight(v)
            }
            _ => unreachable!(),
        };
        editor.apply(&[edit]).unwrap();
        assert_eq!(
            ui::object_summary::label(&editor.document().unwrap(), &object),
            name
        );
        editor.save().unwrap();
        let reopened = crate::documents::DocumentSession::open(dir.path()).unwrap();
        assert!(reopened.root().issues().is_empty());
        assert_eq!(reopened.root().object_name(&object), name);
        for _ in 0..2 {
            if editor.document().unwrap().digest() == original {
                break;
            }
            assert!(editor.session.as_mut().unwrap().undo().unwrap());
        }
        assert_eq!(editor.document().unwrap().digest(), original);
        assert_eq!(
            editor.document().unwrap().object_name(&object),
            original_name
        );
    }
}

#[test]
fn subpixel_pan_does_not_reorder_references_at_screen_grid_boundaries() {
    let (_dir, editor) = fixture();
    let markers = collect(&editor);
    let project = |shift: f32| {
        vec![
            (markers[0].clone(), egui::pos2(320.1 + shift, 300.)),
            (markers[1].clone(), egui::pos2(319.9 + shift, 300.)),
        ]
    };
    let identities = |shift| {
        clusters(&editor, project(shift), false)
            .into_iter()
            .map(|g| g.identity)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        identities(0.),
        identities(0.2),
        "A fraction of a pixel must not change annotation priority"
    );
    assert_eq!(identities(0.2), identities(-0.2));
}

#[test]
fn small_camera_pan_and_return_keep_marker_motion_continuous() {
    let (_dir, mut editor) = fixture();
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    let source = editor.document().unwrap().digest();
    let marker_bounds = |nodes: Vec<egui::accesskit::Node>| {
        nodes
            .into_iter()
            .filter_map(|node| {
                let label = node.label()?.to_owned();
                if !label.starts_with("Viewport ") {
                    return None;
                }
                Some((label, node.bounds()?))
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    for _ in 0..3 {
        frame(&ctx, &mut editor, vec![]);
    }
    let mut previous = marker_bounds(frame(&ctx, &mut editor, vec![]));
    assert!(previous.len() > 8);
    for direction in [1., -1.] {
        for _ in 0..64 {
            editor
                .view
                .pan(egui::vec2(direction * 0.25, 0.), editor.canvas.height());
            let current = marker_bounds(frame(&ctx, &mut editor, vec![]));
            assert_eq!(current.len(), previous.len());
            for (label, bounds) in &current {
                let last = previous[label];
                assert!(
                    (bounds.x0 - last.x0).abs() < 2. && (bounds.y0 - last.y0).abs() < 2.,
                    "{label} jumped from {last:?} to {bounds:?}"
                );
            }
            previous = current;
        }
    }
    assert_eq!(editor.document().unwrap().digest(), source);
}

#[test]
fn selecting_a_dense_group_seed_keeps_unique_group_and_reference_identities() {
    let (_dir, mut editor) = fixture();
    editor.select(ObjectId::new("drive").unwrap());
    let projected = collect(&editor)
        .into_iter()
        .filter(|m| m.address.object.as_str() == "drive")
        .map(|marker| (marker, egui::pos2(500., 400.)))
        .collect();
    let groups = clusters(&editor, projected, true);
    assert_eq!(groups.len(), 2);
    let identities = groups
        .iter()
        .map(|g| (&g.identity, g.clustered))
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        identities.len(),
        groups.len(),
        "The selected seed must not reuse its retained cluster identity"
    );
    assert!(
        groups
            .iter()
            .any(|g| g.clustered && g.members[0].0.kind == "Actuation")
    );
    assert!(
        groups
            .iter()
            .any(|g| !g.clustered && g.members[0].0.kind == "Rotational Joint")
    );
}

#[test]
fn captions_do_not_show_through_panels_and_return_as_soon_as_the_panel_closes() {
    fn captions(ctx: &egui::Context, editor: &mut Editor) -> Vec<egui::Rect> {
        fn collect(shape: &egui::Shape, result: &mut Vec<egui::Rect>) {
            match shape {
                egui::Shape::Text(text)
                    if text
                        .galley
                        .job
                        .text
                        .to_lowercase()
                        .starts_with("drive · rotational joint") =>
                {
                    result.push(text.galley.rect.translate(text.pos.to_vec2()))
                }
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, result);
                    }
                }
                _ => (),
            }
        }
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1440., 900.),
                )),
                focused: true,
                ..Default::default()
            },
            |ui| crate::workbench::show(ui.ctx(), editor, &mut bevy_egui::EguiClipboard::default()),
        );
        let mut result = Vec::new();
        for shape in &output.shapes {
            collect(&shape.shape, &mut result);
        }
        output.drop_without_applying_deltas();
        result
    }
    let (_dir, mut editor) = fixture();
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    editor.select(ObjectId::new("drive").unwrap());
    editor
        .preferences
        .panel_layouts
        .update("mechanism-editor", |p| p.detached = true);
    for _ in 0..3 {
        captions(&ctx, &mut editor);
    }
    crate::viewport::fit_all(&mut editor);
    let baseline = captions(&ctx, &mut editor);
    assert_eq!(baseline.len(), 1);
    let source = editor.document().unwrap().digest();
    let camera = editor.view.clone();
    editor
        .preferences
        .panel_layouts
        .update("mechanism-editor", |p| p.detached = false);
    let painted = captions(&ctx, &mut editor);
    let panel = ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("object-editor-rect")))
        .unwrap();
    let clear = crate::workbench::design_overlay::frame_rect(&editor);
    assert!(editor.canvas.contains_rect(panel));
    assert!(panel.left() >= clear.right());
    assert!(
        painted.iter().all(|rect| !panel.intersects(*rect)),
        "A reference caption must not show through an editor: {painted:?}, panel {panel:?}"
    );
    crate::mechanism_edit::cancel(&mut editor);
    assert_eq!(
        captions(&ctx, &mut editor),
        baseline,
        "Closing the panel must immediately restore the caption"
    );
    assert_eq!(editor.document().unwrap().digest(), source);
    assert!(editor.view == camera);
}

#[test]
fn the_led_marker_accepts_the_first_click_after_leaving_the_simulation_browser() {
    use crate::{run::qualification_support, ui_qualification};
    use std::{path::Path, sync::atomic::AtomicBool};

    let scene = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/fixtures/workbench/marker-review/scene.xml");
    let prepared = crate::run::Prepared::capture(&scene, &AtomicBool::new(false)).unwrap();
    let mut editor = qualification_support::editor(prepared);
    super::super::activity::Activity::Test.select(&mut editor);
    editor.view.capability_frames = true;
    let ctx = ui_qualification::context();
    ui_qualification::frame(&ctx, &mut editor, vec![]);
    let labels = ui_qualification::frame(&ctx, &mut editor, vec![]);
    let browser = labels["Scene Browser"];
    let hovered = frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(browser)]);
    let marker = hovered
        .iter()
        .find(|node| {
            node.label().is_some_and(|label| {
                label.starts_with("Viewport ") && label.ends_with("· Indicator Light")
            })
        })
        .expect("an LED capability marker in the viewport");
    let bounds = marker.bounds().unwrap();
    let at = egui::pos2(
        ((bounds.x0 + bounds.x1) * 0.5) as f32,
        ((bounds.y0 + bounds.y1) * 0.5) as f32,
    );
    assert!(
        !marker.is_disabled(),
        "A pointer over the Browser disabled a separate viewport marker"
    );

    for pressed in [true, false] {
        ui_qualification::frame(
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
        );
    }
    assert!(
        matches!(&editor.run.inspector.selection, Some(Selection::Light(address)) if address.object.as_str()=="led")
    );
    assert!(editor.run.inspector.open);
}
