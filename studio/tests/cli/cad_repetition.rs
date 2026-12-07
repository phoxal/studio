//! Exercise typed repetition through the same revision-checked CLI used by automation.
use std::{fs, path::Path, process::Output};

use serde_json::{Value, json};

#[test]
#[ignore = "requires the Open Cascade worker"]
fn grouped_cad_repetition_validates_exact_geometry_before_writing() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let project = root.join("rover");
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
    let schema = success(run(&["project", "edit-schema", "--grouped"]));
    let schema = schema.to_string();
    for field in [
        "add_cad_repetition",
        "linear_pattern",
        "circular_pattern",
        "sweep_deg",
    ] {
        assert!(schema.contains(field), "Missing {field} in the edit schema");
    }
    let system = success(run(&[
        "project",
        "create",
        "--name",
        "Rover",
        "--destination",
        project.to_str().unwrap(),
    ]));
    let component = success(run(&["component", "create", "--name", "Deck"]));
    let definition = component["definition"].as_str().unwrap();
    let source = project.join(definition);
    let system_source = project.join("system.xml");
    let initial = fs::read(&source).unwrap();
    let initial_system = fs::read(&system_source).unwrap();

    let document = |edits| {
        json!({
            "definition": definition,
            "if_revision": component["document_revision"],
            "edits": edits,
        })
    };
    let companion_edit = json!({
        "definition": "system.xml",
        "if_revision": system["document_revision"],
        "edits": [{"op":"rename_definition", "name":"Ready Rover"}],
    });
    let repeat = |feature, source, placement| {
        json!({
            "op":"add_cad_repetition", "solid":"deck", "feature":feature,
            "source":source, "placement":placement
        })
    };
    let hole = |feature, x, y, diameter| {
        json!({
            "op":"add_cad_hole", "solid":"deck", "feature":feature, "side":"+Z",
            "center_m":[x,y], "diameter":diameter, "depth":{"kind":"through"}
        })
    };
    let inputs = vec![
        json!({
            "op":"add_cad_extrusion", "solid":"deck", "plane":"xy", "depth":"6 mm",
            "parameters":[{"name":"pitch","expression":"40 mm"}],
            "profile":{"kind":"rectangle","width":"180 mm","height":"100 mm"}
        }),
        hole("mount", -0.06, -0.02, "5 mm"),
        hole("pilot", 0., 0.02, "4 mm"),
    ];
    let row = |spacing| json!({"kind":"linear_pattern", "axis":"x", "count":4, "spacing":spacing});
    let batch = root.join("batch.json");
    let execute = |documents, read_only| {
        write_json(&batch, json!({"documents":documents}));
        let mut args = vec!["project", "apply", "--input", batch.to_str().unwrap()];
        if read_only {
            args.push("--dry-run");
        }
        run(&args)
    };

    for (source_feature, placement, message) in [
        ("mount", row("100 mm"), "CAD feature 'row': Position 3"),
        ("mount", row("0 mm"), "at least 0.001 mm"),
        (
            "mount",
            json!({"kind":"linear_pattern","axis":"x","count":256,"spacing":"40 mm"}),
            "2 to 64 positions",
        ),
        (
            "base",
            row("pitch"),
            "Choose an earlier hole or Boolean sketch feature",
        ),
        (
            "pilot",
            json!({"kind":"circular_pattern","axis":"z","count":2,"sweep_deg":0}),
            "Use a nonzero sweep",
        ),
    ] {
        let mut candidate = inputs.clone();
        candidate.push(repeat("row", source_feature, placement));
        let result = execute(vec![companion_edit.clone(), document(candidate)], false);
        assert!(!result.status.success(), "{result:?}");
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains(message), "Expected {message}: {stderr}");
        assert_eq!(fs::read(&source).unwrap(), initial);
        assert_eq!(fs::read(&system_source).unwrap(), initial_system);
    }

    let mut candidate = inputs;
    candidate.extend([
        repeat("row", "mount", row("pitch")),
        repeat("mirrored", "mount", json!({"kind":"mirror","plane":"xz"})),
        repeat("circle", "pilot", json!({
            "kind":"circular_pattern","axis":"z","count":2,"center_m":[0.,0.,0.],"sweep_deg":-180.
        })),
    ]);
    let documents = vec![companion_edit, document(candidate)];
    let preview = success(execute(documents.clone(), true));
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["changed"], false);
    assert!(
        preview["documents"]
            .as_array()
            .unwrap()
            .iter()
            .all(|doc| doc["would_change"] == true)
    );
    assert_eq!(fs::read(&source).unwrap(), initial);
    assert_eq!(fs::read(&system_source).unwrap(), initial_system);
    let applied = success(execute(documents.clone(), false));
    assert_eq!(applied["changed"], true);
    assert_ne!(fs::read(&system_source).unwrap(), initial_system);

    let inspection = success(run(&["cad", "inspect", definition, "--solid", "deck"]));
    let features = inspection["solid"]["geometry"]["features"]
        .as_array()
        .unwrap();
    assert_eq!(features.len(), 5);
    for (feature, id, reference, placement) in [
        (
            &features[2],
            "row",
            "mount",
            json!({"kind":"linear_pattern","axis":"x","count":4,"spacing":{"expression":"pitch","metres":0.04}}),
        ),
        (
            &features[3],
            "mirrored",
            "mount",
            json!({"kind":"mirror","plane":"xz","offset":{"expression":"0 mm","metres":0.}}),
        ),
        (
            &features[4],
            "circle",
            "pilot",
            json!({"kind":"circular_pattern","axis":"z","count":2,"center_m":[0.,0.,0.],"sweep_deg":-180.}),
        ),
    ] {
        assert_eq!(feature["id"], id);
        assert_eq!(feature["reference_feature"], reference);
        assert_eq!(feature["placement"], placement);
    }
    for report in [preview, applied] {
        let receipt = report["documents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|doc| doc["definition"] == definition)
            .unwrap();
        assert_eq!(
            receipt["candidate_revision"],
            inspection["owner"]["document_revision"]
        );
    }

    let applied_source = fs::read(&source).unwrap();
    let stale = execute(documents, false);
    assert!(!stale.status.success());
    assert!(String::from_utf8_lossy(&stale.stderr).contains("revision_conflict"));
    assert_eq!(fs::read(&source).unwrap(), applied_source);
    let export = root.join("deck.step");
    let result = success(run(&[
        "cad",
        "export",
        definition,
        "--solid",
        "deck",
        "--output",
        export.to_str().unwrap(),
    ]));
    assert_eq!(result["solids"], 1);
    let worker = std::env::var_os("PHOXAL_STEP_IMPORTER").expect("Set PHOXAL_STEP_IMPORTER");
    let mass = super::step_mass_report(&worker, &export);
    let expected_volume =
        180. * 100. * 6. - std::f64::consts::PI * 6. * (5. * 2.5_f64.powi(2) + 2. * 2_f64.powi(2));
    assert!((mass[0] - expected_volume).abs() < 1e-6, "{mass:?}");
}

#[test]
#[ignore = "requires the Open Cascade worker"]
fn grid_pattern_preserves_two_expressions_and_rejects_an_invalid_row() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let project = root.join("chassis");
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
    success(run(&[
        "project",
        "create",
        "--name",
        "Chassis Review",
        "--destination",
        project.to_str().unwrap(),
    ]));
    let component = success(run(&["component", "create", "--name", "Chassis"]));
    let definition = component["definition"].as_str().unwrap();
    let source = project.join(definition);
    let initial = fs::read(&source).unwrap();
    let batch = root.join("batch.json");
    let execute = |axis, count, spacing, dry_run| {
        write_json(
            &batch,
            json!({"documents": [{
                "definition": definition,
                "if_revision": component["document_revision"],
                "edits": [
                    {"op": "add_cad_extrusion", "solid": "chassis", "plane": "xy", "depth": "6 mm",
                        "parameters": [
                            {"name": "pitch_x", "expression": "20 mm"},
                            {"name": "pitch_y", "expression": "-14 mm"}
                        ],
                        "profile": {"kind": "rectangle", "width": "180 mm", "height": "120 mm"}},
                    {"op": "add_cad_hole", "solid": "chassis", "feature": "seed", "side": "+Z",
                        "center_m": [-0.07, 0.036], "diameter": "6 mm", "depth": {"kind": "through"}},
                    {"op": "add_cad_repetition", "solid": "chassis", "feature": "grid", "source": "seed",
                        "placement": {"kind": "linear_pattern", "axis": "x", "count": 8, "spacing": "pitch_x",
                            "second": {"axis": axis, "count": count, "spacing": spacing}}}
                ]
            }]}),
        );
        let mut args = vec!["project", "apply", "--input", batch.to_str().unwrap()];
        if dry_run {
            args.push("--dry-run");
        }
        run(&args)
    };
    for (axis, count, spacing, diagnostic) in [
        ("x", 6, "pitch_y", "different from the first direction"),
        ("y", 9, "pitch_y", "up to 64 total positions"),
        ("y", 6, "0 mm", "at least 0.001 mm"),
        ("y", 6, "-40 mm", "CAD feature 'grid': Position 25"),
    ] {
        let output = execute(axis, count, spacing, false);
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(diagnostic),
            "Expected {diagnostic}: {stderr}"
        );
        assert_eq!(fs::read(&source).unwrap(), initial);
    }

    let preview = success(execute("y", 6, "pitch_y", true));
    assert_eq!(fs::read(&source).unwrap(), initial);
    let apply = success(execute("y", 6, "pitch_y", false));
    assert_eq!(
        preview["documents"][0]["candidate_revision"],
        apply["documents"][0]["candidate_revision"]
    );
    assert!(apply["documents"][0]["candidate_revision"].is_string());
    let inspection = success(run(&["cad", "inspect", definition, "--solid", "chassis"]));
    let feature = inspection["solid"]["geometry"]["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|feature| feature["id"] == "grid")
        .expect("grid feature in saved CAD inspection");
    assert_eq!(feature["reference_feature"], "seed");
    let placement = &feature["placement"];
    assert_eq!(placement["spacing"]["expression"], "pitch_x");
    assert_eq!(placement["second"]["axis"], "y");
    assert_eq!(placement["second"]["count"], 6);
    assert_eq!(placement["second"]["spacing"]["expression"], "pitch_y");
    assert!((placement["second"]["spacing"]["metres"].as_f64().unwrap() + 0.014).abs() < 1e-14);
    write_json(
        &batch,
        json!({"documents": [{
            "definition": definition,
            "if_revision": apply["documents"][0]["candidate_revision"],
            "edits": [{
                "op": "set_cad_feature_lengths", "solid": "chassis", "feature": "grid",
                "lengths": [{"field": "pattern_second_spacing", "expression": "-12 mm"}]
            }]
        }]}),
    );
    success(run(&[
        "project",
        "apply",
        "--input",
        batch.to_str().unwrap(),
    ]));
    let updated = fs::read_to_string(&source).unwrap();
    assert!(updated.contains("spacing=\"pitch_x\""));
    assert!(updated.contains("second_spacing=\"-12 mm\""));
    let step = root.join("chassis.step");
    success(run(&[
        "cad",
        "export",
        definition,
        "--solid",
        "chassis",
        "--output",
        step.to_str().unwrap(),
    ]));
    let worker = std::env::var_os("PHOXAL_STEP_IMPORTER").expect("Set PHOXAL_STEP_IMPORTER");
    let volume = super::step_mass_report(&worker, &step)[0];
    let expected = 180. * 120. * 6. - 48. * 6. * std::f64::consts::PI * 9.;
    assert!((volume - expected).abs() < 1e-6);
}

#[test]
#[ignore = "requires the Open Cascade worker"]
fn picked_directions_and_offset_plane_round_trip_through_exact_geometry() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let project = root.join("references");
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
    success(run(&[
        "project",
        "create",
        "--name",
        "References",
        "--destination",
        project.to_str().unwrap(),
    ]));
    let component = success(run(&["component", "create", "--name", "Plate"]));
    let definition = component["definition"].as_str().unwrap();
    let batch = root.join("batch.json");
    let source = project.join(definition);
    let initial = fs::read(&source).unwrap();
    let apply = |second: Value| {
        write_json(
            &batch,
            json!({"documents": [{
                "definition": definition,
                "if_revision": component["document_revision"],
                "edits": [
                    {"op":"add_cad_extrusion", "solid":"plate", "plane":"xy", "depth":"10 mm",
                        "profile":{"kind":"rectangle", "width":"180 mm", "height":"120 mm"}},
                    {"op":"add_cad_hole", "solid":"plate", "feature":"grid_seed", "side":"+Z",
                        "center_m":[-0.045,-0.030], "diameter":"4 mm","depth":{"kind":"through"}},
                    {"op":"add_cad_hole", "solid":"plate", "feature":"mirror_seed", "side":"+Z",
                        "center_m":[-0.020,0.040], "diameter":"6 mm","depth":{"kind":"through"}},
                    {"op":"add_cad_hole", "solid":"plate", "feature":"rotation_seed", "side":"+Z",
                        "center_m":[0.040,0.024], "diameter":"5 mm","depth":{"kind":"through"}},
                    {"op":"add_cad_repetition", "solid":"plate", "feature":"grid", "source":"grid_seed",
                        "placement":{"kind":"linear_pattern","axis":[3,4,0],"count":2,"spacing":"20 mm",
                            "second":{"axis":second,"count":2,"spacing":"-15 mm"}}},
                    {"op":"add_cad_repetition", "solid":"plate", "feature":"reflected", "source":"mirror_seed",
                        "placement":{"kind":"mirror","plane":[0.6,0.8,0.0],"plane_distance_m":0.006,"offset":"2 mm"}},
                    {"op":"add_cad_repetition", "solid":"plate", "feature":"rotated", "source":"rotation_seed",
                        "placement":{"kind":"circular_pattern","axis":[0,0,1],"center_m":[0.020,0.024,0.0],
                            "count":2,"sweep_deg":90}}
                ]
            }]}),
        );
        run(&["project", "apply", "--input", batch.to_str().unwrap()])
    };
    for (second, diagnostic) in [
        (json!([0, 0, 0]), "finite nonzero pattern direction"),
        (json!([-3, -4, 0]), "Parallel directions overlap"),
    ] {
        let output = apply(second);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains(diagnostic));
        assert_eq!(fs::read(&source).unwrap(), initial);
    }
    success(apply(json!([-0.8, 0.6, 0.0])));
    let inspection = success(run(&["cad", "inspect", definition, "--solid", "plate"]));
    let features = inspection["solid"]["geometry"]["features"]
        .as_array()
        .unwrap();
    assert_eq!(features[3]["placement"]["axis"], json!([0.6, 0.8, 0.0]));
    assert_eq!(features[4]["placement"]["plane_distance_m"], 0.006);
    assert_eq!(features[5]["placement"]["axis"], json!([0.0, 0.0, 1.0]));

    for [x, y, radius] in [
        [-0.045, -0.030, 0.002],
        [-0.033, -0.014, 0.002],
        [-0.033, -0.039, 0.002],
        [-0.021, -0.023, 0.002],
        [-0.020, 0.040, 0.003],
        [-0.0344, 0.0208, 0.003],
        [0.040, 0.024, 0.0025],
        [0.020, 0.044, 0.0025],
    ] {
        let picked = success(run(&[
            "cad",
            "pick",
            definition,
            "--solid",
            "plate",
            "--kind",
            "bore",
            "--origin",
            &(x + radius).to_string(),
            &y.to_string(),
            "0.05",
            "--direction",
            "0",
            "0",
            "-1",
            "--tolerance",
            "0.0007",
        ]));
        let hit = &picked["hit"];
        assert_eq!(hit["kind"], "bore");
        for (actual, expected) in [
            (&hit["center_m"][0], x),
            (&hit["center_m"][1], y),
            (&hit["radius_m"], radius),
        ] {
            assert!((actual.as_f64().unwrap() - expected).abs() < 1e-8, "{hit}");
        }
    }
}

fn write_json(path: &Path, value: Value) {
    fs::write(path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
}

fn success(output: Output) -> Value {
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}
