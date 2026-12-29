use std::{fs, process::Output};

use serde_json::{Value, json};

#[test]
fn reference_rovers_resolve_motion_and_odometry_from_the_same_treads() {
    let root = crate::test_data::path("library/systems/robots");
    for rover in ["robot-v1", "mobile-collector"] {
        let project = root.join(rover).join("project.xml");
        let settings = |behavior| {
            let output = super::cli()
                .args(["behavior", "settings", "inspect", "--project"])
                .arg(&project)
                .args(["--occurrence", behavior])
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            let report: Value = serde_json::from_slice(&output.stdout).unwrap();
            report["settings"].clone()
        };
        let motion = settings("motion");
        let odometry = settings("odometry");
        let radius = &motion["wheel_radius"];
        assert_eq!(radius, &odometry["wheel_radius"], "{rover}");
        assert_eq!(
            radius["binding"],
            json!({"kind": "cylinder_radius", "solid": "left_drive.solid:wheel", "region": "Rubber tread"}),
            "{rover}"
        );
        assert_eq!(
            radius["measurement"],
            json!({"status": "resolved", "metres": 0.05035})
        );
        let track = &motion["track_width"];
        assert_eq!(track, &odometry["track_width"], "{rover}");
        assert_eq!(
            track["binding"],
            json!({
                "kind": "cylinder_center_distance",
                "a": "left_drive.solid:wheel",
                "a_region": "Rubber tread",
                "b": "right_drive.solid:wheel",
                "b_region": "Rubber tread",
            }),
            "{rover}"
        );
        assert_eq!(
            track["measurement"],
            json!({"status": "resolved", "metres": 0.373})
        );
    }
}

#[test]
fn inspection_reports_attachment_endpoints_before_assembly_validation() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let project = root.join("rig");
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
    let system = success(run(&[
        "project",
        "create",
        "--name",
        "Inspection Rig",
        "--destination",
        project.to_str().unwrap(),
    ]));
    let component = success(run(&["component", "create", "--name", "Block"]));
    let definition = component["definition"].as_str().unwrap();
    let uid = component["uid"].as_str().unwrap();
    fs::write(
        project.join(definition),
        format!(
            r#"<component schema="1" uid="{uid}" version="0.1.0" name="Block">
  <solid id="block" geometry="box" size="0.1 0.1 0.1"/>
  <primary body="block"/>
</component>"#,
        ),
    )
    .unwrap();
    let input = root.join("edits.json");
    let apply = |revision: &Value, edits: Value| {
        fs::write(
            &input,
            serde_json::to_vec(&json!({
                "documents": [{
                    "definition": "system.xml",
                    "if_revision": revision,
                    "edits": edits,
                }],
            }))
            .unwrap(),
        )
        .unwrap();
        success(run(&[
            "project",
            "apply",
            "--input",
            input.to_str().unwrap(),
        ]))
    };
    let place = |id, x| {
        json!({
            "op": "place_component", "id": id, "component": definition,
            "position_m": [x, 0.0, 0.0], "rotation_xyzw": [0, 0, 0, 1],
        })
    };
    apply(
        &system["document_revision"],
        json!([place("base", 0.0), place("child", 0.1)]),
    );

    let validation = run(&["system", "validate"]);
    assert!(!validation.status.success(), "{validation:?}");
    assert!(String::from_utf8_lossy(&validation.stderr).contains("2 disconnected physical groups"));
    let before = fs::read(project.join("system.xml")).unwrap();
    let report = success(run(&["system", "inspect"]));
    assert_eq!(report["source"], "saved");
    assert_eq!(report["assembly_issues"].as_array().unwrap().len(), 1);
    assert_eq!(report["components"][1]["path"], "child");
    assert_eq!(report["solids"][1]["address"], "child/block");
    assert_eq!(report["solids"][1]["endpoint"], "child.solid:block");
    assert!(report.get("mounts").is_none());
    assert_eq!(
        report["solids"][1]["system_pose"]["position_m"],
        json!([0.1, 0.0, 0.0]),
    );
    assert_eq!(fs::read(project.join("system.xml")).unwrap(), before);

    apply(
        &report["document_revision"],
        json!([{
            "op": "attach_rigid_at_current_pose", "id": "mount-block",
            "parent": report["solids"][0]["endpoint"],
            "attached": report["solids"][1]["endpoint"],
        }]),
    );
    assert_eq!(success(run(&["system", "validate"]))["valid"], true);
    assert_eq!(
        success(run(&["system", "inspect"]))["assembly_issues"],
        json!([]),
    );
}

#[test]
fn obsolete_references_report_the_file_and_reference_without_rewriting_it() {
    let scratch = tempfile::tempdir().unwrap();
    let component = scratch.path().join("component.xml");
    let plain = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Body">
      <solid id="case" geometry="box" size="0.1 0.1 0.1"/><primary body="case"/>
    </component>"#;
    let validate = |file: &std::path::Path, source: &str, reference: &str, recovery: &str| {
        fs::write(file, source).unwrap();
        let result = super::cli()
            .env("PHOXAL_STATE_DIR", scratch.path().join("state"))
            .arg("validate")
            .arg(file)
            .output()
            .unwrap();
        let diagnostic = String::from_utf8_lossy(&result.stderr);
        assert!(!result.status.success(), "{result:?}");
        assert!(
            diagnostic.contains(file.file_name().unwrap().to_str().unwrap())
                && diagnostic.contains(reference)
                && diagnostic.contains(recovery),
            "{diagnostic}"
        );
        assert_eq!(fs::read_to_string(file).unwrap(), source);
    };
    for (record, name) in [
        (r#"<mount id="pin" body="case"/>"#, "pin"),
        (
            r#"<mount_export id="socket" child="arm" mount="pin"/>"#,
            "socket",
        ),
    ] {
        validate(
            &component,
            &plain.replace("</component>", &format!("{record}</component>")),
            name,
            "connect the solids directly",
        );
    }
    fs::write(&component, plain).unwrap();
    validate(
        &scratch.path().join("system.xml"),
        r#"
    <system schema="1" uid="uid://5xznrh2synb5jnc4vguhojdpha" name="Robot">
      <include id="left" path="component.xml" ownership="owned"/>
      <include id="right" path="component.xml" ownership="owned"/>
      <attachment id="link" a="left.solid:case" b="right.mount:socket"/>
    </system>"#,
        "right.mount:socket",
        "motor.solid:shaft",
    );
}
