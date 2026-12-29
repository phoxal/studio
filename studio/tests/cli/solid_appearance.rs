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
fn solid_appearance_round_trips_through_revision_checked_edits() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let project = root.join("appearance-project");
    let cli = || {
        let mut command = super::cli();
        command.env("PHOXAL_STATE_DIR", root.join("state"));
        command
    };
    success(
        cli()
            .args(["project", "create", "--name", "Bench", "--destination"])
            .arg(&project)
            .output()
            .unwrap(),
    );
    let run = |args: &[&str]| cli().current_dir(&project).args(args).output().unwrap();
    let created = success(run(&["component", "create", "--name", "Plate"]));
    let imported = success(run(&["component", "create", "--name", "Imported"]));
    let plate = created["definition"].as_str().unwrap();
    let asset = imported["definition"].as_str().unwrap();
    let original_plate = format!(
        r#"<component schema="1" uid="{}" name="Plate"><solid id="body" geometry="box" size="0.04 0.02 0.1" mass="0.3" inertia="0.001 0.001 0.001 0 0 0"/><primary body="body"/></component>"#,
        created["uid"].as_str().unwrap(),
    );
    let original_asset = format!(
        r#"<component schema="1" uid="{}" name="Imported"><solid id="body" geometry="glb" asset="cube.glb" collider="convex"/><primary body="body"/></component>"#,
        imported["uid"].as_str().unwrap(),
    );
    fs::write(project.join(plate), &original_plate).unwrap();
    fs::write(project.join(asset), &original_asset).unwrap();
    fs::write(
        project.join(asset).with_file_name("cube.glb"),
        include_bytes!("../../../tests/fixtures/workbench/imported/assets/cube.glb"),
    )
    .unwrap();

    let inspect =
        |definition| success(run(&["geometry", "inspect", definition, "--solid", "body"]));
    let plate_before = inspect(plate);
    let asset_before = inspect(asset);
    let paint = json!({"kind":"surface_color","rgba_srgb":[0.92,0.68,0.04,0.8]});
    let tint = json!({"kind":"imported_color_override","rgb_srgb":[0.1,0.6,0.8]});
    let edit =
        |appearance| json!({"op":"set_solid_appearance","id":"body","appearance":appearance});
    let revision_field = |report: &Value| {
        report["owner"]["document_revision"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let document = |definition, report: &Value, appearance| {
        json!({
            "definition": definition, "if_revision": revision_field(report), "edits": [edit(appearance)]
        })
    };
    let input = root.join("edit.json");
    let grouped = |second: Value| {
        fs::write(
            &input,
            json!({"documents":[document(plate, &plate_before, paint.clone()),second]}).to_string(),
        )
        .unwrap();
    };
    let input_arg = input.to_str().unwrap();
    let help = run(&["studio", "edit", "--help"]);
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("set_solid_appearance"));

    grouped(document(asset, &asset_before, paint.clone()));
    let rejected = run(&["project", "apply", "--input", input_arg]);
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr)
            .contains("use imported colors or an RGB override")
    );
    assert_eq!(
        fs::read_to_string(project.join(plate)).unwrap(),
        original_plate
    );

    grouped(document(
        asset,
        &asset_before,
        json!({
            "kind":"imported_color_override","rgb_srgb":[0.1,1.2,0.8]
        }),
    ));
    let rejected = run(&["project", "apply", "--input", input_arg]);
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("between 0 and 1"));
    assert_eq!(
        fs::read_to_string(project.join(asset)).unwrap(),
        original_asset
    );
    assert_eq!(
        fs::read_to_string(project.join(plate)).unwrap(),
        original_plate
    );

    grouped(document(asset, &asset_before, tint.clone()));
    let preview = success(run(&[
        "project",
        "apply",
        "--input",
        input_arg,
        "--dry-run",
    ]));
    assert_eq!(
        fs::read_to_string(project.join(asset)).unwrap(),
        original_asset
    );
    assert_eq!(
        fs::read_to_string(project.join(plate)).unwrap(),
        original_plate
    );
    let applied = success(run(&["project", "apply", "--input", input_arg]));
    assert_eq!(preview["documents"], applied["documents"]);
    let plate_after = inspect(plate);
    let asset_after = inspect(asset);
    assert_eq!(plate_after["solid"]["appearance"], paint);
    assert_eq!(asset_after["solid"]["appearance"], tint);
    assert_eq!(
        plate_after["solid"]["geometry"],
        plate_before["solid"]["geometry"]
    );
    assert_eq!(
        asset_after["solid"]["geometry"],
        asset_before["solid"]["geometry"]
    );
    assert_eq!(
        fs::read_to_string(project.join(plate)).unwrap(),
        original_plate.replace("/><primary", " color=\"0.92 0.68 0.04 0.8\"/><primary")
    );

    let imported_colors = json!({"kind":"imported_colors"});
    let physical_material = json!({"kind":"physical_material"});
    assert_eq!(plate_before["solid"]["appearance"], physical_material);
    fs::write(
        &input,
        json!({"edits":[edit(physical_material.clone())]}).to_string(),
    )
    .unwrap();
    success(run(&[
        "project",
        "apply",
        "--definition",
        plate,
        "--if-revision",
        &revision_field(&plate_after),
        "--input",
        input_arg,
    ]));
    assert_eq!(inspect(plate)["solid"]["appearance"], physical_material);
    assert_eq!(
        fs::read_to_string(project.join(plate)).unwrap(),
        original_plate
    );

    fs::write(
        &input,
        json!({"edits":[edit(imported_colors.clone())]}).to_string(),
    )
    .unwrap();
    success(run(&[
        "project",
        "apply",
        "--definition",
        asset,
        "--if-revision",
        &revision_field(&asset_after),
        "--input",
        input_arg,
    ]));
    assert_eq!(inspect(asset)["solid"]["appearance"], imported_colors);
    assert_eq!(
        fs::read_to_string(project.join(asset)).unwrap(),
        original_asset
    );
}
