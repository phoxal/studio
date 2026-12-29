//! The saved Project workflow for one editable plate fitted to two motors.
use std::fs;

use serde_json::{Value, json};

#[test]
fn one_hollowed_plate_can_be_aligned_and_attached_to_two_motors() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let project = root.join("rig");
    let project_path = project.to_str().unwrap();
    let system = project.join("system.xml");
    let system_path = system.to_str().unwrap();
    let run = |args: &[&str]| {
        let output = super::cli()
            .current_dir(if project.is_dir() { &project } else { root })
            .env("PHOXAL_STATE_DIR", root.join("state"))
            .env("PHOXAL_LIBRARY_CACHE", root.join("library"))
            .env("PHOXAL_BUILD_CACHE", root.join("builds"))
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
        serde_json::from_slice::<Value>(&output.stdout)
            .unwrap_or_else(|error| panic!("{args:?}: {error}: {output:?}"))
    };
    let system_doc = run(&[
        "project",
        "create",
        "--name",
        "Bracket Fit",
        "--destination",
        project_path,
    ]);
    assert_eq!(system_doc["definition"], "system.xml");
    let chassis = run(&["component", "create", "--name", "Chassis"]);
    let bracket = run(&["component", "create", "--name", "Raven Offset Bracket"]);
    let motor = run(&["component", "create", "--name", "Motor"]);
    let bracket_path = bracket["definition"].as_str().unwrap();

    let shape = |part: &str, spec: Value| {
        let input = root.join("shape.json");
        fs::write(&input, serde_json::to_vec(&spec).unwrap()).unwrap();
        let args = [
            "geometry",
            "shape",
            part,
            "--input",
            input.to_str().unwrap(),
        ];
        let preview = run(&args);
        let token = preview["review_token"].as_str().unwrap();
        let applied = run(&[&args[..], &["--accept", token]].concat());
        assert_eq!(applied["applied"], true, "{applied:?}");
        assert_eq!(applied["mass_kg"], preview["mass_kg"]);
        applied
    };
    let extrude = |definition: &Value, solid: &str, width: f64, height: f64, depth: f64| {
        shape(
            definition["definition"].as_str().unwrap(),
            json!({
            "solid":solid,"action":{"op":"extrude","profile":{"kind":"rectangle","width_m":width,"height_m":height},"distance_m":depth}
            }),
        )
    };
    extrude(&chassis, "deck", 0.36, 0.12, 0.012);
    let mut plate = extrude(&bracket, "plate", 0.06, 0.04, 0.008);
    for x in [-0.024, 0.024] {
        shape(
            bracket_path,
            json!({"solid":"drill","action":{"op":"cylinder","radius_m":0.003,"length_m":0.02},"position_m":[x,0.0,0.004]}),
        );
        let cut = shape(
            bracket_path,
            json!({"solid":"plate","action":{"op":"combine","tool":"drill","mode":"cut"}}),
        );
        let fraction = cut["mass_kg"].as_f64().unwrap() / plate["mass_kg"].as_f64().unwrap();
        assert!((0.987..0.989).contains(&fraction), "{cut}");
        plate = cut;
    }
    extrude(&motor, "housing", 0.04, 0.03, 0.02);

    let place = |id, definition: &Value, x, z| {
        json!({
            "op": "place_component", "id": id, "component": definition["definition"],
            "position_m": [x, 0.0, z], "rotation_xyzw": [0, 0, 0, 1],
        })
    };
    let connections = [
        ("left-chassis", "chassis", "deck", "bracket-left", "plate"),
        ("right-chassis", "chassis", "deck", "bracket-right", "plate"),
        (
            "left-motor",
            "bracket-left",
            "plate",
            "motor-left",
            "housing",
        ),
        (
            "right-motor",
            "bracket-right",
            "plate",
            "motor-right",
            "housing",
        ),
    ];
    let mut assembly = vec![
        place("chassis", &chassis, 0.0, 0.0),
        place("bracket-left", &bracket, -0.10, 0.027),
        place("bracket-right", &bracket, 0.10, 0.037),
        place("motor-left", &motor, -0.10, 0.020),
        place("motor-right", &motor, 0.10, 0.020),
    ];
    let reference = |solid| json!({"ray": {"solid": solid, "origin_m": [0.007, 0.004, 0.1], "direction": [0, 0, -1]}});
    assembly.push(json!({
        "op": "move_component", "id": "bracket-left", "position_m": [-0.10, 0, 0.031],
        "rotation_xyzw": [0, 0, 0, 1],
    }));
    let alignment_index = assembly.len();
    assembly.push(json!({
        "op": "align_to_plane",
        "fixed": reference("chassis/deck"),
        "moving": [reference("bracket-right/plate"), reference("bracket-left/plate")],
        "offset_m": 0.008,
    }));
    assembly.extend(connections.iter().map(|(id, a, body_a, b, body_b)| {
        json!({
            "op": "attach_rigid_at_current_pose", "id": id,
            "parent": format!("{a}.solid:{body_a}"), "attached": format!("{b}.solid:{body_b}"),
        })
    }));
    let edits = |definition: &Value, ops| {
        json!({
            "definition": definition["definition"],
            "if_revision": definition["document_revision"],
            "edits": ops,
        })
    };
    let request = root.join("edits.json");
    let write = |documents: &[Value]| {
        fs::write(
            &request,
            serde_json::to_vec(&json!({ "documents": documents })).unwrap(),
        )
        .unwrap();
    };
    let apply = |documents: Vec<Value>| {
        write(&documents);
        let report = run(&["project", "apply", "--input", request.to_str().unwrap()]);
        assert_eq!(report["changed"], true, "{report:?}");
        report
    };
    let documents = vec![edits(&system_doc, assembly)];
    let original_system = fs::read(&system).unwrap();
    let original_bracket = fs::read(project.join(bracket_path)).unwrap();
    let reject = |operation: Value, message: &str| {
        let mut invalid = documents.clone();
        invalid[0]["edits"][alignment_index] = operation;
        write(&invalid);
        let output = super::cli()
            .current_dir(&project)
            .env("PHOXAL_STATE_DIR", root.join("state"))
            .env("PHOXAL_LIBRARY_CACHE", root.join("library"))
            .env("PHOXAL_BUILD_CACHE", root.join("builds"))
            .args(["project", "apply", "--input", request.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{output:?}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains(message), "{error}");
        assert_eq!(fs::read(&system).unwrap(), original_system);
        assert_eq!(
            fs::read(project.join(bracket_path)).unwrap(),
            original_bracket
        );
    };
    let operation = &documents[0]["edits"][alignment_index];
    let mut invalid = operation.clone();
    invalid["moving"][0]["ray"]["direction"] = json!([0, 0, 1]);
    reject(invalid, "bracket-right/plate: Choose a visible surface");
    let mut invalid = operation.clone();
    invalid["fixed"]["owner_if_revision"] = json!("0".repeat(64));
    reject(invalid, "The definition of chassis/deck changed");
    let mut invalid = operation.clone();
    invalid["moving"][0] = invalid["moving"][1].clone();
    reject(invalid, "one reference per distinct moving part");

    write(&documents);
    let preview = run(&[
        "project",
        "apply",
        "--dry-run",
        "--input",
        request.to_str().unwrap(),
    ]);
    assert_eq!(preview["changed"], false);
    assert_eq!(fs::read(&system).unwrap(), original_system);
    assert_eq!(
        fs::read(project.join(bracket_path)).unwrap(),
        original_bracket
    );
    let applied = apply(documents);
    assert_eq!(preview["documents"], applied["documents"]);
    assert_eq!(run(&["system", "validate"])["valid"], true);

    let inspect = |solid| run(&["geometry", "inspect", system_path, "--solid", solid]);
    let left = inspect("bracket-left/plate");
    let right = inspect("bracket-right/plate");
    assert_eq!(left["owner"], right["owner"]);
    for (part, x) in [(left, -0.10), (right, 0.10)] {
        let pose = &part["solid"]["initial_root_pose"];
        assert_eq!(pose["position_metres"][0], json!(x));
        assert_eq!(pose["position_metres"][1], json!(0.0));
        near(&pose["position_metres"][2], 0.012, 1e-8);
        assert_eq!(pose["rotation_xyzw"], json!([0.0, 0.0, 0.0, 1.0]));
    }
    let motor_pose = |solid| inspect(solid)["solid"]["initial_root_pose"].clone();
    let original_motor_poses = [
        motor_pose("motor-left/housing"),
        motor_pose("motor-right/housing"),
    ];
    assert_eq!(
        original_motor_poses[0]["position_metres"],
        json!([-0.10, 0.0, 0.020])
    );
    assert_eq!(
        original_motor_poses[1]["position_metres"],
        json!([0.10, 0.0, 0.020])
    );
    let bom = run(&["system", "bom"]);
    let item = bom["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["uid"] == bracket["uid"])
        .expect("Raven Offset Bracket");
    assert_eq!(item["quantity"], 2);
    assert_eq!(
        item["occurrences"],
        json!(["bracket-left", "bracket-right"])
    );

    let fit = || run(&["geometry", "attachment-fit", system_path]);
    let result = fit();
    assert_eq!(result["checked"], 4, "{result:?}");
    assert_eq!(result["gaps"], 0, "{result:?}");
    assert_eq!(result["interference"], 0, "{result:?}");
    assert_eq!(result["omitted"], 0, "{result:?}");
    assert_eq!(result["unavailable"], json!([]));
    assert_eq!(result["preparation_issues"], json!([]));
    let contacts = result["contacts"].as_array().unwrap();
    assert_eq!(contacts.len(), 4);
    for (id, a, body_a, b, body_b) in connections {
        let contact = contacts
            .iter()
            .find(|contact| contact["attachment"] == id)
            .unwrap_or_else(|| panic!("Missing contact {id}: {result:?}"));
        assert!(contact["label"].is_string());
        assert_eq!(
            contact["solids"],
            json!([format!("{a}/{body_a}"), format!("{b}/{body_b}")])
        );
    }
}

fn near(value: &Value, expected: f64, absolute_tolerance: f64) {
    let number = value
        .as_f64()
        .unwrap_or_else(|| panic!("Expected a number, found {value}"));
    assert!(
        (number - expected).abs() <= absolute_tolerance,
        "{number} != {expected}"
    );
}
