//! Author and rebuild an exact flanged adapter through the public CLI.

use serde_json::{Value, json};
use std::{fs, process::Output};

#[test]
#[ignore = "requires the Open Cascade worker"]
fn linked_hole_follows_named_point_and_rejects_losing_it() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let project = root.join("points");
    let run = |arguments: &[&str]| {
        super::cli()
            .current_dir(if project.is_dir() { &project } else { root })
            .env("PHOXAL_STATE_DIR", root.join("state"))
            .args(arguments)
            .output()
            .unwrap()
    };
    success(run(&[
        "project",
        "create",
        "--name",
        "Point placement",
        "--destination",
        project.to_str().unwrap(),
    ]));
    let created = success(run(&["component", "create", "--name", "Plate"]));
    let definition = created["definition"].as_str().unwrap();
    let file = project.join(definition);
    fs::write(&file, r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Plate">
  <cad_parameter name="mount_x" value="18 mm"/>
  <sketch id="layout" plane="xy"><sketch_point id="mount" x="mount_x" y="-6 mm"/></sketch>
  <solid id="plate" geometry="cad" position="0.01 0 0"><cad><box id="stock" size="0.08 0.06 0.01"/></cad></solid>
</component>"#).unwrap();
    let inspect = || success(run(&["cad", "inspect", definition, "--solid", "plate"]));
    let input = root.join("edit.json");
    let apply = |edit: Value| {
        fs::write(&input, serde_json::to_vec(&json!({"documents":[{
            "definition": definition, "if_revision": inspect()["owner"]["document_revision"], "edits": [edit]
        }]})).unwrap()).unwrap();
        run(&["project", "apply", "--input", input.to_str().unwrap()])
    };
    let hole = json!({
        "op":"add_cad_hole", "solid":"plate", "feature":"bore", "side":"+Z",
        "sketch_point":{"sketch":"layout", "point":"mount"}, "diameter":"4 mm",
        "depth":{"kind":"through"}
    });
    success(apply(hole));
    let assert_center = |x: f64| {
        let report = inspect();
        let feature = &report["solid"]["geometry"]["features"][0];
        assert_eq!(feature["sketch"], "layout");
        assert_eq!(feature["point"], "mount");
        assert!((feature["center_m"][0].as_f64().unwrap() - x).abs() < 1e-10);
        let x_argument = x.to_string();
        let pick = success(run(&[
            "cad",
            "pick",
            definition,
            "--solid",
            "plate",
            "--kind",
            "bore",
            "--origin",
            &x_argument,
            "-0.006",
            "0.03",
            "--direction",
            "0",
            "0",
            "-1",
        ]));
        for (coordinate, expected) in pick["hit"]["center_m"]
            .as_array()
            .unwrap()
            .iter()
            .zip([x, -0.006, 0.005])
        {
            assert!(
                (coordinate.as_f64().unwrap() - expected).abs() < 1e-9,
                "{pick}"
            );
        }
    };
    assert_center(0.008);
    success(apply(
        json!({"op":"set_component_cad_parameter", "name":"mount_x", "expression":"24 mm"}),
    ));
    assert_center(0.014);
    let saved = fs::read(&file).unwrap();
    let result = apply(json!({
        "op":"upsert_cad_sketch", "sketch":"layout", "label":"Layout", "plane":{"kind":"principal", "plane":"xy"},
        "profiles":[], "points":[{"id":"other", "position":["24 mm", "-6 mm"]}]
    }));
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("has no point 'mount'"));
    assert_eq!(fs::read(&file).unwrap(), saved);

    success(apply(json!({
        "op":"upsert_cad_sketch", "sketch":"layout", "label":"Layout", "plane":{"kind":"principal", "plane":"xy"},
        "profiles":[], "points":[{"id":"mount", "midpoint":{"owner":"guide", "edge":1}}],
        "construction_lines":[{"id":"guide", "start":["8 mm","-6 mm"], "end":["mount_x","-6 mm"]}]
    })));
    assert_center(0.006);
    let catalog = success(run(&["cad", "inspect", definition]));
    let point = &catalog["sketches"][0]["points"][0];
    assert_eq!(point["midpoint"], json!({"owner":"guide", "edge":1}));
    success(apply(
        json!({"op":"set_component_cad_parameter", "name":"mount_x", "expression":"28 mm"}),
    ));
    assert_center(0.008);

    let saved = fs::read(&file).unwrap();
    let result = apply(json!({
        "op":"upsert_cad_sketch", "sketch":"layout", "label":"Layout", "plane":{"kind":"principal", "plane":"xy"},
        "profiles":[], "construction_lines":[]
    }));
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("Cannot keep a midpoint on guide"));
    assert_eq!(fs::read(&file).unwrap(), saved);

    success(apply(json!({
        "op":"upsert_cad_sketch", "sketch":"layout", "label":"Layout", "plane":{"kind":"principal", "plane":"xy"},
        "profiles":[], "construction_lines":[], "points":[{"id":"mount", "position":["18 mm", "-6 mm"]}]
    })));
    assert_center(0.008);
}

#[test]
fn profile_from_paths_preserves_expressions_and_admits_only_disjoint_cutouts() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let project = root.join("profiles");
    let run = |arguments: &[&str]| {
        super::cli()
            .current_dir(if project.is_dir() { &project } else { root })
            .env("PHOXAL_STATE_DIR", root.join("state"))
            .args(arguments)
            .output()
            .unwrap()
    };
    success(run(&[
        "project",
        "create",
        "--name",
        "Profile Review",
        "--destination",
        project.to_str().unwrap(),
    ]));
    let created = success(run(&["component", "create", "--name", "Plate"]));
    let definition = created["definition"].as_str().unwrap();
    let source = project.join(definition);
    let input = root.join("edit.json");
    let apply = |revision: &Value, edits: Vec<Value>| {
        let group = json!({
            "documents":[{"definition":definition,"if_revision":revision,"edits":edits}]
        });
        fs::write(&input, serde_json::to_vec(&group).unwrap()).unwrap();
        run(&["project", "apply", "--input", input.to_str().unwrap()])
    };
    let inspect = || success(run(&["cad", "inspect", definition]));
    let circle_path = |id, x1, x2, mid, y, low, high| {
        json!({
            "id":id,"start":[x1,y],"segments":[
                {"through":[mid,low],"end":[x2,y]},{"through":[mid,high],"end":[x1,y]}
            ]
        })
    };
    let sketch = json!({
        "op":"upsert_cad_sketch","sketch":"mount","label":"Mount Outline",
        "plane":{"kind":"principal","plane":"xy"},"profiles":[],
        "open_paths":[
            {"id":"base","start":["0 m","0 m"],"segments":[{"end":["span","0 m"]}]},
            {"id":"right","start":["span","60 mm"],"segments":[{"end":["span","0 m"]}]},
            {"id":"top-left","start":["span","60 mm"],"segments":[{"end":["0 m","60 mm"]},{"end":["0 m","0 m"]}]},
            circle_path("inner", "20 mm", "40 mm", "30 mm", "30 mm", "20 mm", "40 mm"),
            circle_path("touch", "40 mm", "60 mm", "50 mm", "30 mm", "20 mm", "40 mm"),
            circle_path("outside", "70 mm", "90 mm", "80 mm", "30 mm", "20 mm", "40 mm"),
            {"id":"protected","start":["95 mm","0 m"],"segments":[{"end":["95 mm","25 mm"]}]}
        ],
        "construction_lines":[{"id":"guide","start":["100 mm","0 m"],"end":["100 mm","25 mm"]}],
        "line_constraints":[{"kind":"equal","reference":{"owner":"protected","edge":1},"driven":{"owner":"guide","edge":1}}]
    });
    success(apply(
        &created["document_revision"],
        vec![
            json!({"op":"set_component_cad_parameter","name":"span","expression":"80 mm"}),
            sketch,
        ],
    ));
    let current = inspect();
    let revision = &current["owner"]["document_revision"];
    let conversion = |paths, destination| {
        json!({
            "op":"create_cad_profile_from_paths","sketch":"mount","paths":paths,"destination":destination
        })
    };
    let outline = json!({"kind":"profile","id":"plate"});
    let start = fs::read(&source).unwrap();
    for (paths, message) in [
        (json!(["base", "base"]), "only once"),
        (json!(["base", "right"]), "outline is open"),
        (json!(["protected"]), "Remove the line relationships"),
    ] {
        let rejected = apply(revision, vec![conversion(paths, outline.clone())]);
        let error = String::from_utf8_lossy(&rejected.stderr);
        assert!(
            !rejected.status.success() && error.contains(message),
            "{error}"
        );
        assert_eq!(fs::read(&source).unwrap(), start);
    }

    let cutout = json!({"kind":"cutout","profile":"plate"});
    let outer = conversion(json!(["top-left", "base", "right"]), outline);
    let inner = conversion(json!(["inner"]), cutout.clone());
    success(apply(revision, vec![outer, inner]));
    let current = inspect();
    let sketch = &current["sketches"][0];
    let profile = &sketch["profiles"][0];
    assert_eq!(profile["id"], "plate");
    assert_eq!(profile["exterior"]["segments"][1]["start"][0], "span");
    assert_eq!(
        profile["cutouts"][0]["segments"][0]["through"],
        json!(["30 mm", "20 mm"])
    );
    assert_eq!(
        profile["cutouts"][0]["segments"][1]["through"],
        json!(["30 mm", "40 mm"])
    );
    assert_eq!(sketch["open_paths"].as_array().unwrap().len(), 3);
    assert_eq!(
        sketch["line_constraints"][0]["reference"]["owner"],
        "protected"
    );
    let saved = fs::read(&source).unwrap();
    for (id, message) in [
        ("touch", "touches or overlaps"),
        ("outside", "strictly inside"),
    ] {
        let rejected = apply(
            &current["owner"]["document_revision"],
            vec![conversion(json!([id]), cutout.clone())],
        );
        let error = String::from_utf8_lossy(&rejected.stderr);
        assert!(
            !rejected.status.success() && error.contains(message),
            "{error}"
        );
        assert_eq!(fs::read(&source).unwrap(), saved);
    }
}

#[test]
fn sketch_replacement_requires_explicit_references_for_reordered_geometry() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let project = root.join("mount");
    let run = |arguments: &[&str]| {
        super::cli()
            .current_dir(if project.is_dir() { &project } else { root })
            .env("PHOXAL_STATE_DIR", root.join("state"))
            .args(arguments)
            .output()
            .unwrap()
    };
    success(run(&[
        "project",
        "create",
        "--name",
        "Mount",
        "--destination",
        project.to_str().unwrap(),
    ]));
    let created = success(run(&["component", "create", "--name", "Plate"]));
    let definition = created["definition"].as_str().unwrap();
    let source = project.join(definition);
    let input = root.join("edit.json");
    let apply = |revision: &Value, edit: Value| {
        let group = json!({
            "documents":[{"definition":definition,"if_revision":revision,"edits":[edit]}]
        });
        fs::write(&input, serde_json::to_vec(&group).unwrap()).unwrap();
        run(&["project", "apply", "--input", input.to_str().unwrap()])
    };
    let inspect = || success(run(&["cad", "inspect", definition]));
    let sketch = json!({
        "op":"upsert_cad_sketch","sketch":"mount","label":"Mount",
        "plane":{"kind":"principal","plane":"xy"},
        "profiles":[
            {"id":"plate","exterior":{"kind":"polygon",
                "points":[["0 m","0 m"],["30 mm","0 m"],["30 mm","30 mm"],["0 m","30 mm"]]},
                "cutouts":[
                    {"kind":"circle","diameter":"3 mm","center":["7 mm","8 mm"]},
                    {"kind":"circle","diameter":"3 mm","center":["22 mm","21 mm"]}
                ]},
            {"id":"washer","exterior":{"kind":"circle","diameter":"3 mm","center":["45 mm","0 m"]}}
        ],
        "construction_lines":[{"id":"guide","start":["0 m","40 mm"],"end":["30 mm","40 mm"]}],
        "line_constraints":[{"kind":"equal","reference":{"owner":"guide","edge":1},"driven":{"owner":"plate","edge":1}}],
        "equal_diameters":[[{"profile":"plate","cutout":1},{"profile":"washer"}]]
    });
    success(apply(&created["document_revision"], sketch.clone()));
    let mut implicit = sketch.clone();
    for field in ["line_constraints", "equal_diameters", "construction_lines"] {
        implicit.as_object_mut().unwrap().remove(field);
    }
    implicit["label"] = json!("Renamed mount");
    let original = inspect();
    success(apply(
        &original["owner"]["document_revision"],
        implicit.clone(),
    ));
    let before = inspect();
    assert_eq!(
        before["sketches"][0]["line_constraints"][0]["driven"]["edge"],
        1
    );
    assert_eq!(before["sketches"][0]["equal_diameters"][0][0]["cutout"], 1);
    let revision = &before["owner"]["document_revision"];
    let bytes = fs::read(&source).unwrap();

    let mut line_change = implicit.clone();
    line_change["profiles"][0]["exterior"]["points"]
        .as_array_mut()
        .unwrap()
        .rotate_left(1);
    let mut circle_change = implicit;
    circle_change["profiles"][0]["cutouts"]
        .as_array_mut()
        .unwrap()
        .reverse();
    for (edit, target, field) in [
        (line_change.clone(), "plate segment 1", "line_constraints"),
        (circle_change.clone(), "plate cutout 1", "equal_diameters"),
    ] {
        let result = apply(revision, edit);
        assert!(!result.status.success());
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(error.contains(target) && error.contains(field), "{error}");
        assert_eq!(fs::read(&source).unwrap(), bytes);
    }

    let mut explicit = line_change;
    explicit["profiles"][0]["cutouts"] = circle_change["profiles"][0]["cutouts"].clone();
    explicit["line_constraints"] = sketch["line_constraints"].clone();
    explicit["line_constraints"][0]["driven"]["edge"] = json!(4);
    explicit["equal_diameters"] = sketch["equal_diameters"].clone();
    explicit["equal_diameters"][0][0]["cutout"] = json!(2);
    success(apply(revision, explicit));
    let after = inspect();
    let plate = &after["sketches"][0]["profiles"][0];
    assert_eq!(plate["exterior"]["points"][3], json!(["0 m", "0 m"]));
    assert_eq!(plate["cutouts"][1]["center"], json!(["7 mm", "8 mm"]));
    assert_eq!(
        after["sketches"][0]["line_constraints"][0]["driven"]["edge"],
        4
    );
    assert_eq!(after["sketches"][0]["equal_diameters"][0][0]["cutout"], 2);
}

#[test]
#[ignore = "requires the Open Cascade worker"]
fn independent_sketches_drive_revision_checked_revolutions_and_booleans() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let project = root.join("adapter");
    let run = |arguments: &[&str]| {
        super::cli()
            .current_dir(if project.is_dir() { &project } else { root })
            .env("PHOXAL_STATE_DIR", root.join("state"))
            .env("PHOXAL_LIBRARY_CACHE", root.join("library"))
            .env("PHOXAL_BUILD_CACHE", root.join("build"))
            .args(arguments)
            .output()
            .unwrap()
    };
    success(run(&[
        "project",
        "create",
        "--name",
        "Flanged Adapter",
        "--destination",
        project.to_str().unwrap(),
    ]));
    let created = success(run(&["component", "create", "--name", "Adapter"]));
    let definition = created["definition"].as_str().unwrap();
    let source = project.join(definition);
    let input = root.join("group.json");
    let apply = |revision: &Value, edits: Vec<Value>, preview| {
        let group = json!({
            "documents":[{"definition":definition,"if_revision":revision,"edits":edits}]
        });
        fs::write(&input, serde_json::to_vec(&group).unwrap()).unwrap();
        let mut arguments = vec!["project", "apply", "--input", input.to_str().unwrap()];
        if preview {
            arguments.push("--dry-run");
        }
        run(&arguments)
    };

    let originals = success(apply(
        &created["document_revision"],
        vec![
            json!({"op":"set_component_cad_parameter","name":"flange_radius","expression":"20 mm"}),
            json!({
                "op":"upsert_cad_sketch","sketch":"section","label":"Turned Section",
                "plane":{"kind":"principal","plane":"xy"},
                "profiles":[
                    {"id":"body","exterior":{"kind":"polygon","points":[
                        ["0 mm","5 mm"],["24 mm","5 mm"],["24 mm","12 mm"],
                        ["8 mm","12 mm"],["8 mm","flange_radius"],["0 mm","flange_radius"]
                    ]}},
                    {"id":"collar","exterior":{"kind":"rectangle","center":["22 mm","12 mm"],"width":"4 mm","height":"4 mm"}},
                    {"id":"relief","exterior":{"kind":"rectangle","center":["1 mm","6 mm"],"width":"2 mm","height":"4 mm"}},
                    {"id":"arc","exterior":{"kind":"contour","segments":[
                        {"start":["30 mm","6 mm"],"through":["32 mm","8 mm"]},
                        {"start":["34 mm",null],"axis":"horizontal"}
                    ]}}
                ],
                "construction_lines":[{"id":"guide","start":["0 mm","0 mm"],"end":["24 mm","0 mm"]}],
                "open_paths":[{"id":"layout","start":["2 mm","2 mm"],"segments":[{"end":["4 mm","3 mm"],"through":["3 mm","3 mm"]}]}]
            }),
            json!({
                "op":"upsert_cad_sketch","sketch":"trim-plane","label":"Trim Plane",
                "plane":{"kind":"custom","position_m":[0.001,0,0],"rotation_xyzw":[0.5,0.5,0.5,0.5]},
                "profiles":[{"id":"clip","exterior":{"kind":"rectangle","width":"80 mm","height":"80 mm"}}]
            }),
        ],
        false,
    ));
    assert_eq!(originals["changed"], true);
    let baseline = fs::read(&source).unwrap();
    assert!(!String::from_utf8_lossy(&baseline).contains("<solid "));
    let sketch_catalog = || success(run(&["cad", "inspect", definition]));
    let catalog = sketch_catalog();
    assert_eq!(catalog["sketches"][0]["sketch"], "section");
    assert_eq!(catalog["sketches"][1]["plane"]["kind"], "custom");
    assert_eq!(
        catalog["sketches"][0]["profiles"][0]["exterior"]["points"][4][1],
        "flange_radius"
    );
    assert_eq!(
        catalog["sketches"][0]["open_paths"][0]["segments"][0]["through"],
        json!(["3 mm", "3 mm"])
    );
    let revision = &catalog["owner"]["document_revision"];
    let mut round_trip = catalog["sketches"][0].clone();
    round_trip["op"] = json!("upsert_cad_sketch");
    assert_eq!(
        success(apply(revision, vec![round_trip], false))["changed"],
        false
    );
    assert_eq!(fs::read(&source).unwrap(), baseline);

    let revolve =
        |angle, offset| json!({"kind":"revolve","axis":"x","angle_deg":angle,"axis_offset":offset});
    let boolean = |feature, sketch, profile, mode, operation| {
        json!({
            "op":"add_cad_boolean_sweep","solid":"adapter","feature":feature,
            "sketch":sketch,"profile":profile,"mode":mode,"operation":operation
        })
    };
    let operations = vec![
        json!({
            "op":"add_cad_sweep","solid":"adapter","label":"Flanged Adapter",
            "feature":"turned-body","sketch":"section","profile":"body","operation":revolve(360.,"0 mm")
        }),
        boolean("collar", "section", "collar", "add", revolve(360., "0 mm")),
        boolean(
            "counterbore",
            "section",
            "relief",
            "cut",
            revolve(360., "0 mm"),
        ),
        boolean(
            "trim",
            "trim-plane",
            "clip",
            "intersect",
            json!({"kind":"extrude","depth":"23 mm"}),
        ),
    ];
    for (index, field, invalid, expected) in [
        (
            0,
            "profile",
            json!("missing"),
            "Sketch 'section' has no profile 'missing'",
        ),
        (
            2,
            "operation",
            revolve(360., "6 mm"),
            "CAD feature 'counterbore': Sketch profile crosses the revolution axis",
        ),
        (
            3,
            "operation",
            json!({"kind":"extrude","depth":"0 mm"}),
            "Extrusion depth must be from",
        ),
    ] {
        let mut candidate = operations.clone();
        candidate[index][field] = invalid;
        let output = apply(revision, candidate, false);
        assert!(!output.status.success());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains(expected), "{error}");
        assert_eq!(fs::read(&source).unwrap(), baseline);
    }

    let preview = success(apply(revision, operations.clone(), true));
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["changed"], false);
    assert_eq!(fs::read(&source).unwrap(), baseline);
    let applied = success(apply(revision, operations, false));
    assert_eq!(applied["changed"], true);
    let inspect = || success(run(&["cad", "inspect", definition, "--solid", "adapter"]));
    let inspection = inspect();
    let geometry = &inspection["solid"]["geometry"];
    assert_eq!(geometry["base"]["id"], "turned-body");
    assert_eq!(geometry["base"]["profile"], "body");
    assert_eq!(geometry["base"]["sweep"]["axis"], "x");
    assert_eq!(geometry["features"][0]["mode"], "add");
    assert_eq!(geometry["features"][1]["mode"], "cut");
    assert_eq!(geometry["features"][2]["mode"], "intersect");
    assert_eq!(
        geometry["features"][2]["sweep"]["depth"],
        json!({"expression":"23 mm","metres":0.023})
    );
    for receipt in [applied, preview] {
        assert_eq!(
            receipt["documents"][0]["candidate_revision"],
            inspection["owner"]["document_revision"]
        );
    }
    let volume = |name| {
        let destination = root.join(name);
        success(run(&[
            "cad",
            "export",
            definition,
            "--solid",
            "adapter",
            "--output",
            destination.to_str().unwrap(),
        ]));
        let worker = std::env::var_os("PHOXAL_STEP_IMPORTER").expect("Set PHOXAL_STEP_IMPORTER");
        super::step_mass_report(&worker, &destination)[0]
    };
    let pi = std::f64::consts::PI;
    assert!((volume("adapter.step") - 4698. * pi).abs() < 1e-6);

    let prior = &inspection["owner"]["document_revision"];
    let mut reversed_plane = sketch_catalog()["sketches"][1].clone();
    reversed_plane["op"] = json!("upsert_cad_sketch");
    reversed_plane["plane"]["position_m"] = json!([0.024, 0, 0]);
    let reverse = json!({
        "op":"set_cad_sweep_operation","solid":"adapter","feature":"trim",
        "operation":{"kind":"extrude","depth":"-23 mm"}
    });
    assert_eq!(
        success(apply(prior, vec![reversed_plane, reverse], false))["changed"],
        true
    );
    let reversed = inspect();
    assert_eq!(
        reversed["solid"]["geometry"]["features"][2]["sweep"]["depth"],
        json!({"expression":"-23 mm","metres":-0.023})
    );
    assert!((volume("reverse.step") - 4698. * pi).abs() < 1e-6);

    let prior = &reversed["owner"]["document_revision"];
    let change = json!({
        "op":"set_cad_sweep_operation","solid":"adapter","feature":"counterbore","operation":revolve(180.,"0 mm")
    });
    assert_eq!(success(apply(prior, vec![change], false))["changed"], true);
    let edited = inspect();
    let counterbore = &edited["solid"]["geometry"]["features"][1];
    assert_eq!(counterbore["profile"], "relief");
    assert_eq!(counterbore["sweep"]["angle_deg"], 180.);
    assert!((volume("partial.step") - 4717.5 * pi).abs() < 1e-6);

    let before = fs::read(&source).unwrap();
    let current = sketch_catalog();
    let mut replaced = current["sketches"][0].clone();
    replaced["op"] = json!("upsert_cad_sketch");
    replaced["profiles"].as_array_mut().unwrap().remove(2);
    let missing = apply(
        &current["owner"]["document_revision"],
        vec![replaced],
        false,
    );
    assert!(!missing.status.success(), "{missing:?}");
    assert_eq!(fs::read(&source).unwrap(), before);
}

fn success(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}
