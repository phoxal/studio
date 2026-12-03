//! The saved Project workflow for one editable plate fitted to two motors.
use std::{collections::BTreeSet, fs, io::Read as _, path::Path};

use serde_json::{Value, json};

#[test]
#[ignore = "requires the Open Cascade worker"]
fn bracket_fit_authors_one_printable_definition_for_two_motor_mounts() {
    let worker = std::env::var_os("PHOXAL_STEP_IMPORTER").expect("Set PHOXAL_STEP_IMPORTER");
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

    let extrusion = |solid, width, height, depth, bores| {
        let mut parameters = vec![
            json!({"name": "stock_width", "expression": width}),
            json!({"name": "thickness", "expression": depth}),
        ];
        if bores {
            parameters.push(json!({"name": "bore_diameter", "expression": "6 mm"}));
        }
        json!({
            "op": "add_cad_extrusion",
            "solid": solid,
            "plane": "xy",
            "depth": "thickness",
            "parameters": parameters,
            "profile": {"kind": "rectangle", "width": "stock_width", "height": height},
        })
    };
    let through = |feature, x| {
        json!({
            "op": "add_cad_hole", "solid": "plate", "feature": feature, "side": "+Z",
            "center_m": [x, 0.0], "diameter": "bore_diameter", "depth": {"kind": "through"},
        })
    };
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
    let documents = vec![
        edits(&system_doc, assembly),
        edits(
            &chassis,
            vec![extrusion("deck", "360 mm", "120 mm", "12 mm", false)],
        ),
        edits(
            &bracket,
            vec![
                extrusion("plate", "60 mm", "40 mm", "8 mm", true),
                through("left_bore", -0.024),
                through("right_bore", 0.024),
            ],
        ),
        edits(
            &motor,
            vec![extrusion("housing", "40 mm", "30 mm", "20 mm", false)],
        ),
    ];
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

    let inspect = |solid| run(&["cad", "inspect", system_path, "--solid", solid]);
    let left = inspect("bracket-left/plate");
    let right = inspect("bracket-right/plate");
    assert_eq!(left["owner"], right["owner"]);
    for (part, x) in [(left, -0.10), (right, 0.10)] {
        let pose = &part["solid"]["initial_root_pose"];
        assert_eq!(pose["position_metres"][0], json!(x));
        assert_eq!(pose["position_metres"][1], json!(0.0));
        near(&pose["position_metres"][2], 0.012, 1e-12);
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

    let fit = || run(&["cad", "attachment-fit", system_path]);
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
        assert_eq!(contact["method"], "cad");
        assert_eq!(
            contact["solids"],
            json!([format!("{a}/{body_a}"), format!("{b}/{body_b}")])
        );
    }
    for (edge, x) in [("-0.021", -0.024), ("0.027", 0.024)] {
        let pick = run(&[
            "cad",
            "pick",
            system_path,
            "--solid",
            "bracket-left/plate",
            "--kind",
            "bore",
            "--origin",
            edge,
            "0",
            "0.03",
            "--direction",
            "0",
            "0",
            "-1",
        ]);
        let hit = &pick["hit"];
        assert_eq!(hit["kind"], "bore", "{pick:?}");
        near(&hit["center_m"][0], x, 1e-8);
        near(&hit["center_m"][2], 0.008, 1e-8);
        near(&hit["radius_m"], 0.003, 1e-8);
    }

    let step = root.join("bracket.step");
    let print = root.join("bracket.3mf");
    for output in [&step, &print] {
        let report = run(&[
            "cad",
            "export",
            system_path,
            "--solid",
            "bracket-left/plate",
            "--output",
            output.to_str().unwrap(),
        ]);
        assert_eq!(report["solids"], 1);
    }
    let expected_mm3 = (60.0 * 40.0 - 2.0 * std::f64::consts::PI * 3.0_f64.powi(2)) * 8.0;
    let volume = super::step_mass_report(&worker, &step)[0];
    assert!(
        (volume - expected_mm3).abs() < 1e-6,
        "Unexpected STEP volume {volume} mm³"
    );
    assert_print_dimensions(&print);

    for (thickness, count, metric, expected) in [
        ("7.75 mm", "gaps", "cad_gap_m", 0.00025),
        ("8.25 mm", "interference", "cad_overlap_mm3", 300.0),
    ] {
        let state = run(&["project", "revisions", "--definition", bracket_path]);
        apply(vec![edits(
            &state["documents"][0],
            vec![json!({
                "op": "set_cad_parameter", "solid": "plate", "name": "thickness", "expression": thickness,
            })],
        )]);
        let result = fit();
        assert_eq!(result["checked"], 4, "{result:?}");
        assert_eq!(result[count], 2, "{result:?}");
        assert_eq!(
            result["contacts"].as_array().unwrap().len(),
            2,
            "{result:?}"
        );
        let marks = result["marks"].as_array().unwrap();
        let attached = marks
            .iter()
            .map(|mark| {
                assert_eq!(mark["metric"], metric, "{mark:?}");
                near(&mark["value"], expected, 1e-6);
                mark["attachment"].as_str().unwrap()
            })
            .collect::<BTreeSet<_>>();
        assert_eq!(attached, BTreeSet::from(["left-motor", "right-motor"]));
        assert_eq!(
            [
                motor_pose("motor-left/housing"),
                motor_pose("motor-right/housing")
            ],
            original_motor_poses,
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

fn assert_print_dimensions(file: &Path) {
    use phoxal_tooling::format::xml::Syntax;

    let mut package = zip::ZipArchive::new(fs::File::open(file).unwrap()).unwrap();
    let mut model = String::new();
    package
        .by_name("3D/3dmodel.model")
        .unwrap()
        .read_to_string(&mut model)
        .unwrap();
    let model = model.replacen(
        r#" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02""#,
        "",
        1,
    );
    let xml = Syntax::parse(&model).unwrap();
    assert_eq!(xml.root().attribute("unit").unwrap().value(), "millimeter");
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for vertex in xml.elements().iter().filter(|node| node.name() == "vertex") {
        for (axis, key) in ["x", "y", "z"].into_iter().enumerate() {
            let value: f64 = vertex.attribute(key).unwrap().value().parse().unwrap();
            min[axis] = min[axis].min(value);
            max[axis] = max[axis].max(value);
        }
    }
    assert_eq!(min, [0.0, 0.0, 0.0]);
    assert_eq!(max, [60.0, 40.0, 8.0]);
}
