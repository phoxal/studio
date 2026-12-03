use std::{fs, process::Output};

use serde_json::{Value, json};

#[test]
fn grouped_edits_author_passive_contact_and_its_button_provider_atomically() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let project = root.join("switch");
    let run = |args: &[&str]| {
        super::cli()
            .current_dir(if project.is_dir() { &project } else { root })
            .env("PHOXAL_STATE_DIR", root.join("state"))
            .args(args)
            .output()
            .unwrap()
    };
    let success = |output: Output| {
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    success(run(&[
        "project",
        "create",
        "--name",
        "Switch",
        "--destination",
        project.to_str().unwrap(),
    ]));
    let created = success(run(&["component", "create", "--name", "Plunger"]));
    let entry = created["definition"].as_str().unwrap();
    let source = project.join(entry);
    let driver_dir = source.parent().unwrap().join("driver");
    fs::create_dir(&driver_dir).unwrap();
    fs::write(
        driver_dir.join("Cargo.toml"),
        r#"
[package]
name = "switch-api"
version = "0.0.0"
edition = "2024"
publish = false
"#,
    )
    .unwrap();
    let baseline = format!(
        r#"<component schema="1" uid="{}" name="Plunger">
  <solid id="base" geometry="box" size="0.05 0.05 0.01"/>
  <solid id="plunger" geometry="box" size="0.02 0.02 0.01" position="0 0 0.015"/>
  <joint id="stroke" label="Switch travel" kind="linear" a="base" b="plunger" frame_a="0 0 0.015" min="-0.006" max="0"/>
  <primary body="base"/>
  <driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="131072" fuel_per_callback="1000000"/>
</component>"#,
        created["uid"].as_str().unwrap()
    );
    fs::write(&source, &baseline).unwrap();
    let revision = || {
        success(run(&["project", "revisions", "--definition", entry]))["documents"][0]["document_revision"].clone()
    };
    let input = root.join("edits.json");
    let apply = |revision: &Value, edits: &[Value], dry_run| {
        fs::write(
            &input,
            serde_json::to_vec(&json!({
                "documents":[{"definition":entry,"if_revision":revision,"edits":edits}]
            }))
            .unwrap(),
        )
        .unwrap();
        let mut args = vec!["project", "apply", "--input", input.to_str().unwrap()];
        if dry_run {
            args.push("--dry-run");
        }
        run(&args)
    };
    let edits = [
        json!({"op":"set_joint_mechanics","joint":"stroke","mechanics":{
            "kind":"enabled","rest":0.0,"stiffness":200.0,"damping":2.0,"maximum_effort":5.0
        }}),
        json!({"op":"set_contact_sensor","id":"contact","body":"plunger","against":"base",
            "period_ns":8_000_000,"freshness_ns":12_000_000,"power_w":0.01}),
        json!({"op":"set_button_contact_mapping","port":"panel.pressed","sensor":"contact"}),
    ];
    let token = revision();
    for (index, field, invalid, expected) in [
        (
            0,
            "mechanics",
            json!({"kind":"enabled","rest":0.01,"maximum_effort":5.0}),
            "rest coordinate must lie inside Joint limits",
        ),
        (
            1,
            "freshness_ns",
            json!(1),
            "sample freshness must cover its period",
        ),
        (
            1,
            "force",
            json!({"axis":[0,0,2],"range_n":10}),
            "paired binary contact sensor",
        ),
        (
            2,
            "sensor",
            json!("missing"),
            "paired binary contact sensor",
        ),
    ] {
        let mut candidate = edits.clone();
        candidate[index][field] = invalid;
        let rejected = apply(&token, &candidate, false);
        assert!(!rejected.status.success(), "{rejected:?}");
        assert!(
            String::from_utf8_lossy(&rejected.stderr).contains(expected),
            "{rejected:?}"
        );
        assert_eq!(fs::read_to_string(&source).unwrap(), baseline);
    }

    let preview = success(apply(&token, &edits, true));
    assert_eq!(fs::read_to_string(&source).unwrap(), baseline);
    let applied = success(apply(&token, &edits, false));
    assert_eq!(
        preview["documents"][0]["candidate_revision"],
        applied["documents"][0]["candidate_revision"]
    );
    let saved = fs::read_to_string(&source).unwrap();
    let read = |xml: &str| {
        let document = phoxal_tooling::source::SourceDocument::parse(xml).unwrap();
        assert!(document.is_valid(), "{xml}");
        document
    };
    let document = read(&saved);
    let phoxal_tooling::source::Definition::Assembly(component) = document.definition() else {
        panic!("Expected an integrated Component");
    };
    assert_eq!(
        component.joints[0].mechanics.as_ref().unwrap().stiffness,
        200.
    );
    assert_eq!(component.joints[0].frame_a.position, [0., 0., 0.015]);
    assert!(saved.contains(r#"label="Switch travel""#));
    assert_eq!(
        component.contact_sensors[0]
            .against
            .as_ref()
            .unwrap()
            .as_str(),
        "base"
    );
    assert_eq!(
        component.simulation_mappings[0].port.as_str(),
        "panel.pressed"
    );
    assert!(matches!(
        &component.simulation_mappings[0].provider,
        phoxal_tooling::source::SimulationProvider::ButtonContact(id) if id.as_str() == "contact"
    ));

    let retry = apply(&token, &edits, false);
    assert!(!retry.status.success());
    assert_eq!(fs::read_to_string(&source).unwrap(), saved);
    success(apply(
        &revision(),
        &[
            json!({"op":"set_joint_mechanics","joint":"stroke","mechanics":{"kind":"disabled"}}),
            json!({"op":"set_contact_sensor","id":"second","body":"plunger","against":"base","period_ns":8_000_000,"freshness_ns":12_000_000}),
            json!({"op":"set_button_contact_mapping","port":"panel.pressed","sensor":"second"}),
        ],
        false,
    ));
    let updated = fs::read_to_string(&source).unwrap();
    assert!(!updated.contains("<mechanics "));
    assert_eq!(updated.matches("<map_button ").count(), 1);
    assert!(updated.contains(r#"<map_button port="panel.pressed" target="second"/>"#));
}

#[test]
fn grouped_joint_authoring_preserves_poses_and_rejects_invalid_batches() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let project = root.join("mechanism");
    let run = |args: &[&str]| {
        super::cli()
            .current_dir(if project.is_dir() { &project } else { root })
            .env("PHOXAL_STATE_DIR", root.join("state"))
            .args(args)
            .output()
            .unwrap()
    };
    let success = |output: Output| {
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    success(run(&[
        "project",
        "create",
        "--name",
        "Mechanism",
        "--destination",
        project.to_str().unwrap(),
    ]));
    let created = success(run(&["component", "create", "--name", "Linkage"]));
    let entry = created["definition"].as_str().unwrap();
    let source = project.join(entry);
    let uid = created["uid"].as_str().unwrap();
    let baseline = format!(
        r#"<component schema="1" uid="{uid}" version="0.1.0" name="Linkage">
<solid id="base" geometry="box" size="0.1 0.1 0.1"/>
<solid id="leaf" geometry="box" size="0.1 0.1 0.1" position="0.2 0 0" rotation="0 0 1 0"/>
<solid id="slide" geometry="box" size="0.1 0.1 0.1" position="0 0.2 0"/>
<solid id="end" geometry="box" size="0.1 0.1 0.1" position="0 0.4 0"/>
<primary body="base"/>
</component>"#,
    );
    fs::write(&source, &baseline).unwrap();
    let revisions = success(run(&["project", "revisions", "--definition", entry]));
    let revision = &revisions["documents"][0]["document_revision"];
    assert!(revision.is_string(), "{revisions}");
    let input = root.join("edits.json");
    let apply = |definition: &str, revision: &Value, edits: Vec<Value>, preview| {
        fs::write(
            &input,
            serde_json::to_vec(&json!({
                "documents":[{"definition":definition,"if_revision":revision,"edits":edits}]
            }))
            .unwrap(),
        )
        .unwrap();
        let mut args = vec!["project", "apply", "--input", input.to_str().unwrap()];
        if preview {
            args.push("--dry-run");
        }
        run(&args)
    };
    let joint = |id, reference, connected, anchor, motion| {
        json!({
            "op":"add_joint_at_current_pose","id":id,"reference":reference,
            "connected":connected,"anchor_m":anchor,"motion":motion
        })
    };
    let mut hinge = joint(
        "hinge",
        "base",
        "leaf",
        [0.125, 0., 0.],
        json!({"kind":"rotational","axis":[0,3,0],"limits_deg":[-45,90]}),
    );
    hinge["collide"] = json!(false);
    let linear = joint(
        "slider",
        "base",
        "slide",
        [0., 0.125, 0.],
        json!({"kind":"linear","axis":[0,2,0],"limits_m":[-0.01,0.02]}),
    );
    let fixed = joint(
        "end-stop",
        "slide",
        "end",
        [0., 0.25, 0.],
        json!({"kind":"fixed"}),
    );
    for (field, invalid, expected) in [
        ("connected", json!("base"), "two distinct local Solids"),
        (
            "connected",
            json!("absent"),
            "No local Solid named 'absent'",
        ),
        (
            "motion",
            json!({"kind":"linear","axis":[0,0,0]}),
            "nonzero finite Joint axis",
        ),
        (
            "motion",
            json!({"kind":"rotational","axis":[0,1,0],"limits_deg":[5,45]}),
            "The initial coordinate must be within the travel limits",
        ),
    ] {
        let mut invalid_joint = linear.clone();
        invalid_joint[field] = invalid;
        let output = apply(entry, revision, vec![hinge.clone(), invalid_joint], false);
        assert!(!output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(expected),
            "{output:?}"
        );
        assert_eq!(fs::read_to_string(&source).unwrap(), baseline);
    }

    let schema = success(run(&["project", "edit-schema", "--grouped"]));
    assert!(schema.to_string().contains("add_joint_at_current_pose"));
    let edits = vec![hinge.clone(), linear, fixed];
    let preview = success(apply(entry, revision, edits.clone(), true));
    assert_eq!(preview["documents"][0]["would_change"], true);
    assert_eq!(fs::read_to_string(&source).unwrap(), baseline);
    let applied = success(apply(entry, revision, edits, false));
    assert_eq!(
        preview["documents"][0]["candidate_revision"],
        applied["documents"][0]["candidate_revision"]
    );
    let authored = fs::read_to_string(&source).unwrap();
    let parsed = phoxal_tooling::source::SourceDocument::parse(&authored).unwrap();
    let phoxal_tooling::source::Definition::Assembly(component) = parsed.definition() else {
        panic!("Expected an integrated Component");
    };
    assert!(parsed.is_valid(), "{authored}");
    assert_eq!(component.solids[1].pose.position, [0.2, 0., 0.]);
    assert_eq!(component.solids[1].pose.rotation, [0., 0., 1., 0.]);
    let [hinge, slider, fixed] = &component.joints[..] else {
        panic!("{authored}");
    };
    assert_eq!(hinge.axis, [0., 1., 0.]);
    assert_eq!(
        hinge.limits,
        Some([-45_f64.to_radians(), 90_f64.to_radians()])
    );
    assert!(!hinge.collide);
    assert_eq!(hinge.frame_a.position, [0.125, 0., 0.]);
    assert!((hinge.frame_b.position[0] - 0.075).abs() < 1e-12);
    assert_eq!(slider.limits, Some([-0.01, 0.02]));
    assert!(slider.collide);
    assert!(fixed.limits.is_none());
    assert!(
        run(&["project", "validate"]).status.success(),
        "The authored Project should validate"
    );
    let stale = apply(
        entry,
        revision,
        vec![json!({"op":"rename_definition","name":"Stale"})],
        false,
    );
    assert!(!stale.status.success());
    assert_eq!(fs::read_to_string(&source).unwrap(), authored);

    let revision = &applied["documents"][0]["candidate_revision"];
    let travel = |angle| {
        json!({
            "op":"set_joint_travel", "joint":"hinge",
            "travel":{"kind":"rotational","initial_deg":angle,"limits_deg":[-45,90]}
        })
    };
    let motor = json!({
        "op":"set_joint_actuation","joint":"hinge",
        "motor":{"kind":"enabled","maximum_effort":4,"maximum_speed":12,"maximum_w":16,
            "idle_w":0.5,"stall_loss_w":1,
            "response":{"stall_effort":2,"no_load_speed":20,"rated_point":[8,1],"gear_ratio":2,"efficiency":0.75},
            "servo":{"velocity_gain":0.5,"position_gain":4,"integral_gain":0.2,"integral_effort_limit":1}}
    });
    for (angle, change, error) in [
        (105., motor.clone(), "within the travel limits"),
        (
            30.,
            json!({"op":"set_joint_actuation","joint":"end-stop","motor":motor["motor"]}),
            "fixed Joint cannot have actuation",
        ),
        (
            30.,
            {
                let mut invalid = motor.clone();
                invalid["motor"]["idle_w"] = json!(17);
                invalid
            },
            "idle_w must not exceed max_w",
        ),
        (
            30.,
            {
                let mut invalid = motor.clone();
                invalid["motor"]["stall_loss_w"] = json!(-1);
                invalid
            },
            "Extra power at stall",
        ),
    ] {
        let failed = apply(entry, revision, vec![travel(angle), change], false);
        assert!(!failed.status.success(), "{failed:?}");
        assert!(
            String::from_utf8_lossy(&failed.stderr).contains(error),
            "{failed:?}"
        );
        assert_eq!(fs::read_to_string(&source).unwrap(), authored);
    }
    let changes = vec![
        travel(30.),
        json!({
            "op":"set_joint_travel","joint":"slider",
            "travel":{"kind":"linear","initial_m":0.03,"limits_m":[-0.01,0.04]}
        }),
        motor,
    ];
    let preview = success(apply(entry, revision, changes.clone(), true));
    assert_eq!(fs::read_to_string(&source).unwrap(), authored);
    let configured = success(apply(entry, revision, changes, false));
    let configured_revision = &configured["documents"][0]["candidate_revision"];
    assert_eq!(
        preview["documents"][0]["candidate_revision"],
        *configured_revision
    );
    let configured_source = fs::read_to_string(&source).unwrap();
    let parsed = phoxal_tooling::source::SourceDocument::parse(&configured_source).unwrap();
    assert!(parsed.is_valid(), "{configured_source}");
    let phoxal_tooling::source::Definition::Assembly(component) = parsed.definition() else {
        panic!("Expected an integrated Component");
    };
    assert_eq!(component.solids[1].pose.position, [0.2, 0., 0.]);
    assert_eq!(component.solids[1].pose.rotation, [0., 0., 1., 0.]);
    let configured_hinge = &component.joints[0];
    assert_eq!(configured_hinge.initial, 30_f64.to_radians());
    assert_eq!(configured_hinge.frame_a, hinge.frame_a);
    assert_eq!(configured_hinge.frame_b, hinge.frame_b);
    assert_eq!(component.joints[1].initial, 0.03);
    let actuation = configured_hinge.actuation.as_ref().unwrap();
    assert_eq!(actuation.stall_loss_w, 1.);
    assert_eq!(
        actuation.response.as_ref().unwrap().joint_stall_effort(),
        3.
    );
    assert_eq!(actuation.servo.unwrap().integral_effort_limit, 1.);

    let system_revision = || {
        success(run(&["project","revisions","--definition","system.xml"]))["documents"][0]["document_revision"].clone()
    };
    let placement = |id, x| {
        json!({
            "op":"place_component", "id":id, "component":entry,
            "position_m":[x,0,0],"rotation_xyzw":[0,0,0,1]
        })
    };
    success(apply(
        "system.xml",
        &system_revision(),
        vec![
            placement("left", 0.),
            placement("right", 1.),
            json!({
                "op":"attach_rigid_at_current_pose","id":"cross-link",
                "parent":"left.solid:leaf","attached":"right.solid:base"
            }),
        ],
        false,
    ));
    let unchanged_system = fs::read(project.join("system.xml")).unwrap();
    let breaks_attachment = apply(entry, configured_revision, vec![travel(45.)], false);
    assert!(!breaks_attachment.status.success(), "{breaks_attachment:?}");
    let diagnostic = String::from_utf8_lossy(&breaks_attachment.stderr);
    assert!(
        diagnostic.contains("cross-link") && diagnostic.contains("constraint frames disagree"),
        "{diagnostic}"
    );
    assert_eq!(fs::read_to_string(&source).unwrap(), configured_source);
    assert_eq!(
        fs::read(project.join("system.xml")).unwrap(),
        unchanged_system
    );

    success(apply(
        entry,
        configured_revision,
        vec![json!({"op":"set_joint_actuation","joint":"hinge","motor":{"kind":"disabled"}})],
        false,
    ));
    let without_motor = fs::read_to_string(&source).unwrap();
    assert!(!without_motor.contains("<actuation"));
    assert!(without_motor.contains(&format!("initial=\"{}\"", configured_hinge.initial)));
    assert_eq!(
        fs::read(project.join("system.xml")).unwrap(),
        unchanged_system
    );
}
