use serde_json::{Value, json};
use std::{fs, process::Output};

fn success(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn moving_a_rigid_group_preserves_the_shaft_joint_and_checks_revisions() {
    let temp = tempfile::tempdir().unwrap();
    let project = temp.path();
    let motor = r#"<component schema="1" uid="uid://pu77rhstifbcjlqe34qmp6x7ki" name="Motor">
<solid id="housing" geometry="box" size="0.08 0.05 0.02"/>
<solid id="shaft" geometry="cylinder" radius="0.005" length="0.04" position="0 0 0.025"/>
<joint id="spin" kind="rotational" a="housing" b="shaft" frame_a="0 0 0.025" axis="0 0 1" collide="false"/>
<primary body="housing"/>
</component>"#;
    let system = r#"<system schema="1" uid="uid://5xznrh2synb5jnc4vguhojdpha" name="Drive bench">
<include id="motor" path="motor.xml" ownership="owned" position="0.1 0.2 0.3"/>
<primary child="motor"/>
<include id="hub" path="hub.xml" ownership="owned" position="0.2 0.12 0.4"/>
<include id="collar" path="hub.xml" ownership="owned" position="0.2 0.12 0.43"/>
<attachment id="retainer" a="hub.solid:body" b="collar.solid:body" frame_a="0 0 0.03"/>
</system>"#;
    for (name, source) in [
        ("motor.xml", motor),
        ("system.xml", system),
        (
            "hub.xml",
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Hub">
<solid id="body" geometry="box" size="0.012 0.01 0.01"/>
<primary body="body"/>
</component>"#,
        ),
        (
            "project.xml",
            r#"<project schema="1" uid="uid://lsbwihbo4zfwxfmwrbdv7d2a3a" name="Bench" entry="system.xml"><definition path="system.xml"/><definition path="motor.xml"/><definition path="hub.xml"/></project>"#,
        ),
    ] {
        fs::write(project.join(name), source).unwrap();
    }
    let run = |arguments: &[&str]| {
        super::cli()
            .env("PHOXAL_STATE_DIR", project.join("state"))
            .current_dir(project)
            .args(arguments)
            .output()
            .unwrap()
    };
    let inspect = || success(run(&["system", "inspect", "."]));
    let input = |revision: &Value, id, parent, attached| {
        fs::write(
            project.join("edit.json"),
            json!({"documents":[{
                "definition":"system.xml", "if_revision":revision,
            "edits":[{"op":"attach_rigid_at_current_pose", "id":id, "parent":parent,
            "attached":attached}]
            }]})
            .to_string(),
        )
        .unwrap();
    };
    let before = inspect();
    input(
        &before["document_revision"],
        "shaft_to_hub",
        "motor.solid:shaft",
        "hub.solid:body",
    );
    let preview = success(run(&[
        "project",
        "apply",
        "--input",
        "edit.json",
        "--dry-run",
    ]));
    assert_eq!(
        fs::read_to_string(project.join("system.xml")).unwrap(),
        system
    );
    let applied = success(run(&["project", "apply", "--input", "edit.json"]));
    assert_eq!(applied["documents"], preview["documents"]);
    let placed = inspect();
    assert_eq!(placed["solids"], before["solids"]);
    let offsets = json!({
        "op": "set_attachment_offsets", "id": "shaft_to_hub",
        "parent_offset": {
            "position_m": [0., 0., 0.01],
            "rotation_xyzw": [0.5_f64.sqrt(), 0.5_f64.sqrt(), 0., 0.]
        },
        "attached_offset": {
            "position_m": [0., 0., 0.],
            "rotation_xyzw": [0., 0., 0., 1.]
        }
    });
    let changes = json!({"documents": [{
        "definition": "system.xml", "if_revision": placed["document_revision"],
        "edits": [offsets]
    }]});
    fs::write(project.join("edit.json"), changes.to_string()).unwrap();
    success(run(&["project", "apply", "--input", "edit.json"]));
    let after = inspect();
    let pose = |report: &Value, name| {
        report["solids"]
            .as_array()
            .unwrap()
            .iter()
            .find(|body| body["endpoint"] == name)
            .unwrap()["system_pose"]
            .clone()
    };
    assert_eq!(
        pose(&after, "motor.solid:shaft"),
        pose(&before, "motor.solid:shaft")
    );
    let aligned = pose(&after, "hub.solid:body");
    let collar = pose(&after, "collar.solid:body");
    let near = |observed: &Value, expected: &[f64]| {
        for (observed, expected) in observed.as_array().unwrap().iter().zip(expected) {
            assert!(
                (observed.as_f64().unwrap() - expected).abs() < 1e-8,
                "{observed} != {expected}"
            );
        }
    };
    near(&aligned["position_m"], &[0.1, 0.2, 0.335]);
    near(
        &aligned["rotation_xyzw"],
        &[0.5_f64.sqrt(), 0.5_f64.sqrt(), 0., 0.],
    );
    near(&collar["position_m"], &[0.1, 0.2, 0.305]);
    assert_eq!(collar["rotation_xyzw"], aligned["rotation_xyzw"]);
    assert_eq!(
        fs::read_to_string(project.join("motor.xml")).unwrap(),
        motor
    );

    let saved = fs::read_to_string(project.join("system.xml")).unwrap();
    assert!(saved.contains(r#"a="motor.solid:shaft" b="hub.solid:body""#));
    input(
        &after["document_revision"],
        "retry",
        "motor.solid:shaft",
        "hub.solid:body",
    );
    let rejected = run(&["project", "apply", "--input", "edit.json"]);
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("already connected"));
    assert_eq!(
        fs::read_to_string(project.join("system.xml")).unwrap(),
        saved
    );

    let write_detach = |id| {
        fs::write(
            project.join("edit.json"),
            json!({"documents":[{
                "definition":"system.xml", "if_revision":after["document_revision"],
                "edits":[{"op":"detach_attachment", "id":id}]
            }]})
            .to_string(),
        )
        .unwrap();
    };
    write_detach("hub");
    let rejected = run(&["project", "apply", "--input", "edit.json"]);
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("No attachment named hub"));
    assert_eq!(
        fs::read_to_string(project.join("system.xml")).unwrap(),
        saved
    );

    write_detach("shaft_to_hub");
    let detach_preview = success(run(&[
        "project",
        "apply",
        "--input",
        "edit.json",
        "--dry-run",
    ]));
    assert_eq!(
        fs::read_to_string(project.join("system.xml")).unwrap(),
        saved
    );
    let detached = success(run(&["project", "apply", "--input", "edit.json"]));
    assert_eq!(detached["documents"], detach_preview["documents"]);
    let detached_source = fs::read_to_string(project.join("system.xml")).unwrap();
    assert!(!detached_source.contains("shaft_to_hub"));
    assert!(detached_source.contains(r#"<attachment id="retainer""#));
    let after_detach = inspect();
    for endpoint in ["motor.solid:shaft", "hub.solid:body", "collar.solid:body"] {
        assert_eq!(pose(&after_detach, endpoint), pose(&after, endpoint));
    }
    let stale = run(&["project", "apply", "--input", "edit.json"]);
    assert!(!stale.status.success());
    assert!(String::from_utf8_lossy(&stale.stderr).contains("revision_conflict"));
    assert_eq!(
        fs::read_to_string(project.join("system.xml")).unwrap(),
        detached_source
    );
}
