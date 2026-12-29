use super::{cli, fs};
use serde_json::{Value, json};
use std::process::Output;

fn success(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn solid_physics_is_revision_checked_and_validates_calculated_mass() {
    let scratch = tempfile::tempdir().unwrap();
    let project = scratch.path().join("physics");
    let run = |args: &[&str]| {
        cli()
            .args(args)
            .env("PHOXAL_STATE_DIR", scratch.path().join("state"))
            .output()
            .unwrap()
    };
    let project_arg = project.to_str().unwrap();
    success(run(&[
        "project",
        "create",
        "--name",
        "Bench",
        "--destination",
        project_arg,
    ]));
    let created = success(run(&[
        "component",
        "create",
        "--project",
        project_arg,
        "--name",
        "Bench part",
    ]));
    let definition = created["definition"].as_str().unwrap();
    let entry = project.join(definition);
    let entry_arg = entry.to_str().unwrap();
    let uid = created["uid"].as_str().unwrap();
    let source = format!(
        r#"<component schema="1" uid="{uid}" name="Bench part">
  <solid id="body" label="Bench body" geometry="box" size="0.04 0.02 0.1" mass="0.3" inertia="0.001 0.001 0.001 0 0 0" manual_mass_review="true"/>
  <solid id="imported" geometry="glb" asset="cube.glb" collider="convex" position="0 0 0.3" mass="0.3" inertia="0.001 0.001 0.001 0 0 0"/>
  <joint id="fixed" kind="fixed" a="body" b="imported" frame_a="0 0 0.3" collide="false"/>
  <primary body="body"/>
</component>"#
    );
    fs::write(&entry, &source).unwrap();
    fs::write(
        entry.with_file_name("cube.glb"),
        include_bytes!("../../../tests/fixtures/workbench/imported/assets/cube.glb"),
    )
    .unwrap();
    let inspect = |solid: &str| success(run(&["geometry", "inspect", entry_arg, "--solid", solid]));
    let input = scratch.path().join("edits.json");
    let save_batch = |baseline: &Value, edits: Value| {
        fs::write(&input, json!({"documents": [{
            "definition": definition, "if_revision": baseline["owner"]["document_revision"], "edits": edits
        }]}).to_string()).unwrap();
    };
    let apply = [
        "project",
        "apply",
        "--project",
        project_arg,
        "--input",
        input.to_str().unwrap(),
    ];
    let before = inspect("body");
    let manual = json!({"kind":"manual","mass_kg":0.069,"center_m":[0.,0.,0.002],
                       "inertia_kg_m2":[1.1e-5,1.1e-5,6.6e-6,0.,0.,0.]});
    let material = json!({"kind":"local","id":"steel"});
    let edits = json!([
        {"op":"set_physical_material","id":"steel","name":"Steel","density_kg_m3":7800,"friction":0.3,"restitution":0.1},
        {"op":"set_solid_physics","id":"body","material":material,"mass":manual},
    ]);
    save_batch(&before, edits);
    let preview = success(run(&[apply.as_slice(), &["--dry-run"]].concat()));
    assert_eq!(fs::read_to_string(&entry).unwrap(), source);
    assert_eq!(success(run(&apply))["documents"], preview["documents"]);

    let manual_report = inspect("body");
    assert_eq!(manual_report["solid"]["physics"]["mass"], manual);
    assert_eq!(manual_report["solid"]["physics"]["material"], material);
    assert_eq!(
        manual_report["solid"]["physics"]["manual_mass_review"],
        false
    );
    assert_eq!(manual_report["solid"]["name"], "Bench body");
    assert_eq!(
        manual_report["solid"]["geometry"],
        before["solid"]["geometry"]
    );
    assert_eq!(
        manual_report["solid"]["appearance"],
        before["solid"]["appearance"]
    );
    let edited_source = fs::read_to_string(&entry).unwrap();

    let calculated = json!({"kind": "calculated"});
    save_batch(
        &manual_report,
        json!([
            {"op":"set_solid_physics","id":"body","mass":calculated},
            {"op":"set_solid_physics","id":"imported","mass":calculated},
        ]),
    );
    let rejected = run(&apply);
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("enter validated manual mass"));
    assert_eq!(fs::read_to_string(&entry).unwrap(), edited_source);

    save_batch(
        &manual_report,
        json!([
            {"op":"set_solid_physics","id":"body","mass":calculated}
        ]),
    );
    success(run(&apply));
    let after = inspect("body");
    assert_eq!(after["solid"]["physics"]["mass"], calculated);
    assert_eq!(after["solid"]["physics"]["material"], material);
    assert_eq!(after["solid"]["geometry"], before["solid"]["geometry"]);
    success(run(&["run", entry_arg, "--steps", "2"]));
}
