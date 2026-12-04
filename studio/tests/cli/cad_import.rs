use std::{fs, path::Path, process::Output};

use serde_json::{Value, json};

#[test]
fn reviewed_glb_import_saves_the_original_bytes_and_selected_axes() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let source = root.join("component.xml");
    let original =
        r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Chassis"/>"#;
    fs::write(&source, original).unwrap();
    let model = super::test_data::path(
        "library/components/power-and-safety/makita-bl1860b/assets/model.glb",
    );
    let input = root.join("source.glb");
    let model = fs::read(model).unwrap();
    fs::write(&input, &model).unwrap();
    let import = |options: &[&str]| {
        super::cli()
            .env("PHOXAL_STATE_DIR", root.join("state"))
            .args(["cad", "import"])
            .arg(&source)
            .args(["--solid", "chassis", "--with"])
            .arg(&input)
            .args(options)
            .output()
            .unwrap()
    };
    let success = |output: Output| {
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let reject = |output: Output, diagnostic: &str| {
        assert!(!output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(diagnostic),
            "{output:?}"
        );
        assert_eq!(fs::read_to_string(&source).unwrap(), original);
        assert!(!root.join("assets").exists());
    };
    reject(
        import(&["--up", "+Y", "--forward", "-Y"]),
        "must use different coordinate axes",
    );
    reject(import(&["--scale", "0"]), "unit scale must be positive");
    reject(import(&[]), "Imported mass unavailable");
    let reviewed = |mass, forward, token: Option<&str>| {
        let mut options = vec![
            "--mass-kg",
            mass,
            "--inertia-kg-m2",
            "1.2",
            "1.2",
            "1.2",
            "0",
            "0",
            "0",
            "--forward",
            forward,
            "--scale",
            "2",
        ];
        if let Some(token) = token {
            options.extend(["--accept", token]);
        }
        import(&options)
    };
    let preview = success(reviewed("35", "+X", None));
    assert_eq!(preview["format"], "glb");
    assert_eq!(preview["applied"], false);
    assert_eq!(preview["mass_kg"], 35.);
    assert_eq!(preview["mass_source"], "Manual override");
    assert_eq!(fs::read_to_string(&source).unwrap(), original);
    assert!(!root.join("assets").exists());
    let token = preview["review_token"].as_str().unwrap();
    reject(
        reviewed("35", "-X", Some(token)),
        "GLB import review is stale",
    );
    reject(
        reviewed("36", "+X", Some(token)),
        "GLB import review is stale",
    );
    let other_model =
        super::test_data::path("library/components/sensing/bno085-imu/assets/model.glb");
    fs::copy(other_model, &input).unwrap();
    reject(
        reviewed("35", "+X", Some(token)),
        "GLB import review is stale",
    );
    fs::write(&input, &model).unwrap();
    reject(
        import(&[
            "--mass-kg",
            "35",
            "--inertia-kg-m2",
            "1.2",
            "1.2",
            "4",
            "0",
            "0",
            "0",
        ]),
        "valid inertia tensor",
    );
    let saved = success(reviewed("35", "+X", Some(token)));
    assert_eq!(saved["applied"], true);
    assert_eq!(saved["candidate_revision"], preview["candidate_revision"]);
    assert_eq!(
        fs::read(root.join(saved["asset"].as_str().unwrap())).unwrap(),
        model
    );
    let xml = fs::read_to_string(source).unwrap();
    assert!(xml.contains(r#"geometry="glb""#), "{xml}");
    for attribute in [
        r#"scale="2""#,
        r#"up="+Y""#,
        r#"forward="+X""#,
        r#"mass="35""#,
    ] {
        assert!(xml.contains(attribute), "{xml}");
    }
    assert!(xml.contains(r#"<primary body="chassis"/>"#), "{xml}");
}

#[test]
#[ignore = "requires the Open Cascade worker"]
fn reviewed_step_import_keeps_the_external_base_and_can_be_extended() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let project = root.join("receiver");
    let path = |p: &Path| p.to_str().unwrap().to_owned();
    let run = |args: &[&str]| {
        super::cli()
            .current_dir(if project.is_dir() { &project } else { root })
            .env("PHOXAL_STATE_DIR", root.join("state"))
            .env("PHOXAL_LIBRARY_CACHE", root.join("library"))
            .env("PHOXAL_BUILD_CACHE", root.join("build"))
            .args(args)
            .output()
            .unwrap()
    };
    let success = |output: Output| {
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let reject = |output: Output, diagnostic: &str| {
        assert!(!output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(diagnostic),
            "{output:?}"
        );
    };
    let supplier = root.join("supplier.xml");
    let make_supplier = |width: &str, name: &str| {
        fs::write(
            &supplier,
            format!(
                r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Supplier">
<solid id="stock" geometry="box" size="{width} 0.044 0.008"/><primary body="stock"/>
</component>"#,
            ),
        )
        .unwrap();
        let output = path(&root.join(name));
        success(run(&[
            "cad",
            "export",
            &path(&supplier),
            "--solid",
            "stock",
            "--output",
            &output,
        ]));
        output
    };
    let step = make_supplier("0.09", "vendor.step");
    let shorter = make_supplier("0.06", "shorter.step");
    success(run(&[
        "project",
        "create",
        "--name",
        "Supplier Parts",
        "--destination",
        &path(&project),
    ]));
    let component = success(run(&["component", "create", "--name", "Mounting Plate"]));
    let entry = component["definition"].as_str().unwrap();
    let xml = project.join(entry);
    let baseline = fs::read(&xml).unwrap();
    let import = |solid, input, x, token: Option<&str>| {
        let mut args = vec![
            "cad",
            "import",
            entry,
            "--solid",
            solid,
            "--with",
            input,
            "--name",
            "Vendor Plate",
            "--position-m",
            x,
            "0.01",
            "0.005",
            "--rotation-xyzw",
            "0",
            "0",
            "1",
            "0",
        ];
        if let Some(token) = token {
            args.extend(["--accept", token]);
        }
        run(&args)
    };
    let preview = success(import("plate", &step, "-0.02", None));
    assert_eq!(preview["applied"], false);
    assert_eq!(preview["position_m"], json!([-0.02, 0.01, 0.005]));
    assert_eq!(preview["rotation_xyzw"], json!([0., 0., 1., 0.]));
    assert!(preview["mass_kg"].as_f64().unwrap() > 0.);
    for (actual, expected) in preview["bounds"]["size_m"]
        .as_array()
        .unwrap()
        .iter()
        .zip([0.09, 0.044, 0.008])
    {
        assert!(
            (actual.as_f64().unwrap() - expected).abs() < 1e-8,
            "{preview}"
        );
    }
    let destination = xml
        .parent()
        .unwrap()
        .join(preview["asset"].as_str().unwrap());
    assert!(!destination.parent().unwrap().exists());
    assert_eq!(fs::read(&xml).unwrap(), baseline);
    let token = preview["review_token"].as_str().unwrap();
    for (input, x) in [(&shorter, "-0.02"), (&step, "-0.01")] {
        reject(
            import("plate", input, x, Some(token)),
            "STEP import review is stale",
        );
        assert!(!destination.parent().unwrap().exists());
        assert_eq!(fs::read(&xml).unwrap(), baseline);
    }
    let edited_source = [baseline.as_slice(), b"\n"].concat();
    fs::write(&xml, &edited_source).unwrap();
    reject(
        import("plate", &step, "-0.02", Some(token)),
        "STEP import review is stale",
    );
    assert_eq!(fs::read(&xml).unwrap(), edited_source);
    assert!(!destination.parent().unwrap().exists());
    fs::write(&xml, &baseline).unwrap();
    let applied = success(import("plate", &step, "-0.02", Some(token)));
    assert_eq!(applied["applied"], true);
    assert_eq!(applied["candidate_revision"], preview["candidate_revision"]);
    assert_eq!(fs::read(&destination).unwrap(), fs::read(&step).unwrap());
    let inspect = || success(run(&["cad", "inspect", entry, "--solid", "plate"]));
    let initial = inspect();
    assert_eq!(
        initial["owner"]["document_revision"],
        applied["candidate_revision"]
    );
    assert_eq!(initial["solid"]["geometry"]["base"]["id"], "base");
    assert_eq!(
        initial["solid"]["initial_root_pose"]["position_metres"],
        preview["position_m"]
    );
    reject(
        import("plate", &step, "-0.02", Some(token)),
        "already in use",
    );

    let copy = success(import("spare", &step, "0.08", None));
    let copy = success(import(
        "spare",
        &step,
        "0.08",
        Some(copy["review_token"].as_str().unwrap()),
    ));
    assert_eq!(copy["asset"], applied["asset"]);
    assert_eq!(
        fs::read_dir(destination.parent().unwrap()).unwrap().count(),
        1
    );
    let input = root.join("hole.json");
    fs::write(
        &input,
        json!({"documents":[{
            "definition":entry,"if_revision":copy["candidate_revision"],
            "edits":[{"op":"add_cad_hole","solid":"plate","feature":"pilot","side":"+Z",
                "center_m":[0,0],"diameter":"6 mm","depth":{"kind":"through"}}]
        }]})
        .to_string(),
    )
    .unwrap();
    let modified = success(run(&["project", "apply", "--input", &path(&input)]));
    assert_eq!(modified["changed"], true);
    let final_model = inspect();
    assert_eq!(
        final_model["solid"]["geometry"]["features"][0]["id"],
        "pilot"
    );
    assert_eq!(
        final_model["solid"]["initial_root_pose"],
        initial["solid"]["initial_root_pose"]
    );
    assert_eq!(fs::read(&destination).unwrap(), fs::read(&step).unwrap());
    let finished = root.join("finished.step");
    success(run(&[
        "cad",
        "export",
        entry,
        "--solid",
        "plate",
        "--output",
        &path(&finished),
    ]));
    let worker = std::env::var_os("PHOXAL_STEP_IMPORTER").expect("Set PHOXAL_STEP_IMPORTER");
    let expected_volume = 90. * 44. * 8. - std::f64::consts::PI * 9. * 8.;
    assert!((super::step_mass_report(&worker, &finished)[0] - expected_volume).abs() < 1e-6);

    let ray = |solid| json!({"solid": solid, "origin_m": [0.015, 0, 0.1], "direction": [0, 0, -1]});
    fs::write(
        &input,
        json!({"from": ray("plate"), "to": ray("spare")}).to_string(),
    )
    .unwrap();
    let measured = success(run(&["cad", "measure", entry, "--input", &path(&input)]));
    let reference = |solid, witness: &Value| {
        assert_eq!(witness["asset_input_sha256"].as_str().unwrap().len(), 64);
        json!({
            "ray": ray(solid),
            "owner_if_revision": witness["owner"]["document_revision"],
            "asset_input_sha256": witness["asset_input_sha256"]
        })
    };
    let mut group = json!({"documents": [{
        "definition": entry, "if_revision": measured["root"]["document_revision"], "edits": [{
            "op": "align_to_plane", "fixed": reference("plate", &measured["from"]),
            "moving": [reference("spare", &measured["to"])], "offset_m": 0.006
        }]
    }]});
    let xml_before_alignment = fs::read(&xml).unwrap();
    let mut stale = group.clone();
    stale["documents"][0]["edits"][0]["moving"][0]["asset_input_sha256"] = json!("0".repeat(64));
    fs::write(&input, stale.to_string()).unwrap();
    reject(
        run(&["project", "apply", "--input", &path(&input)]),
        "The STEP input for spare changed or is unavailable",
    );
    assert_eq!(fs::read(&xml).unwrap(), xml_before_alignment);

    fs::write(&input, group.to_string()).unwrap();
    let aligned = success(run(&["project", "apply", "--input", &path(&input)]));
    assert_eq!(aligned["changed"], true);
    assert_eq!(
        inspect()["solid"]["initial_root_pose"],
        final_model["solid"]["initial_root_pose"]
    );
    let spare = success(run(&["cad", "inspect", entry, "--solid", "spare"]));
    let pose = &spare["solid"]["initial_root_pose"];
    assert_eq!(pose["position_metres"][0], json!(0.08));
    assert_eq!(pose["position_metres"][1], json!(0.01));
    assert!((pose["position_metres"][2].as_f64().unwrap() - 0.011).abs() < 1e-12);
    assert_eq!(pose["rotation_xyzw"], json!([0.0, 0.0, 1.0, 0.0]));
    assert_eq!(fs::read(&destination).unwrap(), fs::read(&step).unwrap());

    group["documents"][0]["if_revision"] = aligned["documents"][0]["candidate_revision"].clone();
    group["documents"][0]["edits"][0]["fixed"]["owner_if_revision"] =
        aligned["documents"][0]["candidate_revision"].clone();
    group["documents"][0]["edits"][0]["moving"][0]["owner_if_revision"] =
        aligned["documents"][0]["candidate_revision"].clone();
    fs::write(&input, group.to_string()).unwrap();
    assert_eq!(
        success(run(&["project", "apply", "--input", &path(&input)]))["changed"],
        false
    );
}
