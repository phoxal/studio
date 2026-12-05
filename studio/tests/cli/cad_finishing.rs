//! Validate revision-bound finishing against exact picks and grouped persistence.

use std::{fs, process::Output};

use serde_json::{Value, json};

#[test]
#[ignore = "requires the Open Cascade worker"]
fn grouped_cad_finishing_validates_exact_geometry_before_writing() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let project = root.join("review");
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
    let schema = success(run(&["project", "edit-schema", "--grouped"])).to_string();
    assert!(schema.contains("add_cad_edge_treatment"));
    assert!(schema.contains("add_cad_shell"));
    success(run(&[
        "project",
        "create",
        "--name",
        "Finishing Review",
        "--destination",
        project.to_str().unwrap(),
    ]));
    let batch = root.join("batch.json");
    let apply = |documents, preview| {
        fs::write(
            &batch,
            serde_json::to_vec(&json!({"documents": documents})).unwrap(),
        )
        .unwrap();
        let mut args = vec!["project", "apply", "--input", batch.to_str().unwrap()];
        if preview {
            args.push("--dry-run");
        }
        run(&args)
    };
    let create = |name, solid, width, height, depth| {
        let component = success(run(&["component", "create", "--name", name]));
        success(apply(
            vec![json!({
                "definition": component["definition"],
                "if_revision": component["document_revision"],
                "edits": [{
                    "op": "add_cad_extrusion", "solid": solid, "plane": "xy", "depth": depth,
                    "profile": {"kind": "rectangle", "width": width, "height": height},
                }],
            })],
            false,
        ));
        component["definition"].as_str().unwrap().to_owned()
    };
    let deck = create("Deck", "deck", "72 mm", "40 mm", "16 mm");
    let tray = create("Enclosure", "tray", "60 mm", "38 mm", "24 mm");
    let source_bytes = || {
        [
            fs::read(project.join(&deck)).unwrap(),
            fs::read(project.join(&tray)).unwrap(),
        ]
    };
    let initial = source_bytes();
    let pick = |definition, solid, kind, origin: [&str; 3], direction: [&str; 3]| {
        success(run(&[
            "cad",
            "pick",
            definition,
            "--solid",
            solid,
            "--kind",
            kind,
            "--origin",
            origin[0],
            origin[1],
            origin[2],
            "--direction",
            direction[0],
            direction[1],
            direction[2],
        ]))
    };
    let first = pick(
        &deck,
        "deck",
        "base-edge",
        ["0.1", "-0.0198", "0.007"],
        ["-1", "0", "0"],
    );
    let same_edge = pick(
        &deck,
        "deck",
        "base-edge",
        ["0.1", "-0.0198", "0.009"],
        ["-1", "0", "0"],
    );
    let other = pick(
        &deck,
        "deck",
        "base-edge",
        ["-0.1", "-0.0198", "0.007"],
        ["1", "0", "0"],
    );
    let rear = pick(
        &deck,
        "deck",
        "base-edge",
        ["0", "0.0198", "0.1"],
        ["0", "0", "-1"],
    );
    let top = pick(
        &tray,
        "tray",
        "base-face",
        ["0", "0", "0.1"],
        ["0", "0", "-1"],
    );
    let miss = pick(
        &deck,
        "deck",
        "base-edge",
        ["0", "0", "0.1"],
        ["0", "0", "-1"],
    );
    assert!(miss["hit"].is_null());
    let first_edge = &first["hit"]["reference"];
    let other_edge = &other["hit"]["reference"];
    let rear_edge = &rear["hit"]["reference"];
    assert_eq!(*first_edge, json!({"planes":["+X","-Y"], "at_m":0.007}));
    assert_eq!(other_edge["planes"], json!(["-X", "-Y"]));
    assert_eq!(rear_edge["planes"], json!(["+Y", "+Z"]));
    assert_eq!(top["hit"]["side"], "+Z");
    let documents = vec![
        json!({
            "definition": deck, "if_revision": first["owner_revision"], "edits": [
                {"op":"set_cad_parameter", "solid":"deck", "name":"radius", "expression":"2 mm"},
                {"op":"add_cad_edge_treatment", "solid":"deck", "feature":"rounds", "base":first["base"],
                    "edges":[first_edge, other_edge], "treatment":{"kind":"fillet","radius":"radius"}},
                {"op":"add_cad_edge_treatment", "solid":"deck", "feature":"bevel", "base":rear["base"],
                    "edges":[rear_edge], "treatment":{"kind":"chamfer","distance":"1 mm"}},
            ],
        }),
        json!({
            "definition": tray, "if_revision": top["owner_revision"], "edits": [
                {"op":"set_cad_parameter", "solid":"tray", "name":"wall", "expression":"2 mm"},
                {"op":"add_cad_shell", "solid":"tray", "feature":"cavity", "base":top["base"],
                    "openings":[top["hit"]["side"]], "thickness":"wall"},
            ],
        }),
    ];
    for (document, edit, field, invalid, diagnostic) in [
        (
            1,
            0,
            "expression",
            json!("25 mm"),
            "Shell thickness must leave walls",
        ),
        (0, 1, "base", json!("obsolete"), "Inspect the current base"),
        (
            0,
            1,
            "edges",
            json!([first_edge, same_edge["hit"]["reference"]]),
            "multiple references select the same edge",
        ),
    ] {
        let mut candidate = documents.clone();
        candidate[document]["edits"][edit][field] = invalid;
        let result = apply(candidate, false);
        assert!(!result.status.success(), "{result:?}");
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            stderr.contains(diagnostic),
            "Expected {diagnostic}: {stderr}"
        );
        assert_eq!(source_bytes(), initial);
    }

    let preview = success(apply(documents.clone(), true));
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["changed"], false);
    assert_eq!(source_bytes(), initial);
    let receipt = success(apply(documents.clone(), false));
    assert_eq!(receipt["changed"], true);
    let saved = source_bytes();
    assert_ne!(saved[0], initial[0]);
    assert_ne!(saved[1], initial[1]);
    let stale = apply(documents, false);
    assert!(!stale.status.success());
    assert!(String::from_utf8_lossy(&stale.stderr).contains("revision_conflict"));
    assert_eq!(source_bytes(), saved);

    for (definition, solid, expected) in [
        (
            &deck,
            "deck",
            vec![
                (
                    "rounds",
                    json!({"kind":"fillet", "edges":[first_edge, other_edge], "radius":{"expression":"radius","metres":0.002}}),
                ),
                (
                    "bevel",
                    json!({"kind":"chamfer", "edges":[rear_edge], "distance":{"expression":"1 mm","metres":0.001}}),
                ),
            ],
        ),
        (
            &tray,
            "tray",
            vec![(
                "cavity",
                json!({"kind":"shell", "openings":["+Z"], "thickness":{"expression":"wall","metres":0.002}}),
            )],
        ),
    ] {
        let inspection = success(run(&["cad", "inspect", definition, "--solid", solid]));
        let features = inspection["solid"]["geometry"]["features"]
            .as_array()
            .unwrap();
        assert_eq!(features.len(), expected.len());
        for (feature, (id, finish)) in features.iter().zip(expected) {
            assert_eq!(feature["id"], id);
            assert_eq!(feature["reference_feature"], "extrusion");
            assert_eq!(feature["finish"], finish);
        }
        for report in [&preview, &receipt] {
            let document = report["documents"]
                .as_array()
                .unwrap()
                .iter()
                .find(|document| document["definition"] == definition.as_str())
                .unwrap();
            assert_eq!(document["would_change"], true);
            assert_eq!(
                document["candidate_revision"],
                inspection["owner"]["document_revision"]
            );
        }
    }
}

#[test]
#[ignore = "requires the Open Cascade worker"]
fn circular_extrusion_rim_survives_a_hole_and_rebuilds_after_a_depth_edit() {
    let scratch = tempfile::tempdir().unwrap();
    let source = scratch.path().join("component.xml");
    let authored = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Roller">
  <sketch id="profile" plane="xy"><profile id="disk"><circle x="0 m" y="0 m" diameter="60 mm"/></profile></sketch>
  <solid id="roller" geometry="cad"><cad>
    <extrude id="stock" sketch="profile" profile="disk" depth="40 mm"/>
    <hole id="bore" center="0 0" diameter="6 mm" side="+Z" depth="through"/>
  </cad></solid>
  <primary body="roller"/>
</component>"#;
    fs::write(&source, authored).unwrap();
    let run = |args: &[&str]| {
        super::cli()
            .current_dir(scratch.path())
            .env("PHOXAL_STATE_DIR", scratch.path().join("state"))
            .args(args)
            .output()
            .unwrap()
    };
    let picked = success(run(&[
        "cad",
        "pick",
        "component.xml",
        "--solid",
        "roller",
        "--kind",
        "base-edge",
        "--origin",
        "0.0299",
        "0",
        "0.1",
        "--direction",
        "0",
        "0",
        "-1",
    ]));
    assert_eq!(picked["hit"]["reference"], json!({"rim":"+Z"}));
    assert_eq!(picked["hit"]["outline_m"].as_array().unwrap().len(), 25);
    let generated = success(run(&[
        "cad",
        "pick",
        "component.xml",
        "--solid",
        "roller",
        "--kind",
        "base-edge",
        "--origin",
        "0.0031",
        "0",
        "0.1",
        "--direction",
        "0",
        "0",
        "-1",
    ]));
    assert!(
        generated["hit"].is_null(),
        "the bore is outside the base topology"
    );
    let rounded = authored.replace(
        "</cad>",
        r#"<fillet id="round" feature="stock" radius="2 mm"><edge rim="+Z"/></fillet></cad>"#,
    );
    for (depth, rim) in [("40 mm", "+Z"), ("48 mm", "+Z")] {
        fs::write(&source, rounded.replace("40 mm", depth)).unwrap();
        let inspection = success(run(&[
            "cad",
            "inspect",
            "component.xml",
            "--solid",
            "roller",
        ]));
        assert_eq!(
            inspection["solid"]["geometry"]["features"][1]["finish"]["edges"],
            json!([{"rim":rim}])
        );
    }
}

fn success(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}
