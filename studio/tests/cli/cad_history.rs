//! Edit a mirrored mounting hole through the public history operations.

use serde_json::{Value, json};
use std::{fs, process::Output};

#[test]
#[ignore = "requires the Open Cascade worker"]
fn grouped_cad_history_checks_dependencies_and_rebuilds_every_affected_feature() {
    let disposable = tempfile::tempdir().unwrap();
    let root = disposable.path();
    let project = root.join("review");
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
        "Deck Review",
        "--destination",
        project.to_str().unwrap(),
    ]));
    let component = success(run(&["component", "create", "--name", "Deck"]));
    let definition = component["definition"].as_str().unwrap();
    let source = project.join(definition);
    let input = root.join("edits.json");
    let apply = |revision: &Value, edits: Vec<Value>, preview| {
        fs::write(
            &input,
            serde_json::to_vec(&json!({
                "documents":[{"definition":definition,"if_revision":revision,"edits":edits}]
            }))
            .unwrap(),
        )
        .unwrap();
        let mut arguments = vec!["project", "apply", "--input", input.to_str().unwrap()];
        if preview {
            arguments.push("--dry-run");
        }
        run(&arguments)
    };
    success(apply(
        &component["document_revision"],
        vec![
            json!({
                "op":"add_cad_extrusion","solid":"deck","depth":"8 mm","plane":"xy",
                "profile":{"kind":"rectangle","width":"120 mm","height":"60 mm"}
            }),
            json!({"op":"add_cad_hole","solid":"deck","feature":"mount","side":"+Z",
            "center_m":[-0.02,0.],"diameter":"8 mm","depth":{"kind":"through"}}),
            json!({"op":"add_cad_repetition","solid":"deck","feature":"copy","source":"mount",
            "placement":{"kind":"mirror","plane":"yz"}}),
        ],
        false,
    ));
    let inspect = || success(run(&["cad", "inspect", definition, "--solid", "deck"]));
    let original = inspect();
    let baseline = fs::read(&source).unwrap();
    let revision = &original["owner"]["document_revision"];
    let seed = &original["solid"]["geometry"]["features"][0];
    assert_eq!(seed["used_by"], json!(["copy"]));
    assert_eq!(
        seed["editable_lengths"],
        json!([
            {"field":"hole_diameter","value":{"expression":"8 mm","metres":0.008}}
        ])
    );

    let dimension = |field, expression| {
        json!({"op":"set_cad_feature_lengths","solid":"deck","feature":"mount",
        "lengths":[{"field":field,"expression":expression}]})
    };
    let suppression = |feature, suppressed| {
        json!({"op":"set_cad_feature_suppressed","solid":"deck",
        "feature":feature,"suppressed":suppressed})
    };
    let remove = |feature| json!({"op":"remove_cad_feature","solid":"deck","feature":feature});
    for (edit, expected) in [
        (
            dimension("fillet_radius", "10 mm"),
            "Fillet radius is unavailable on CAD feature 'mount'",
        ),
        (
            dimension("hole_diameter", "80 mm"),
            "the bore must stay inside the CAD base",
        ),
        (suppression("mount", true), "Suppress 'copy' first"),
        (remove("mount"), "Remove dependent CAD features copy"),
        (
            remove("extrusion"),
            "CAD base 'extrusion' cannot be removed",
        ),
    ] {
        let result = apply(
            revision,
            vec![json!({"op":"rename_definition","name":"Staged name"}), edit],
            false,
        );
        assert!(!result.status.success());
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(error.contains(expected), "{error}");
        assert_eq!(fs::read(&source).unwrap(), baseline);
    }

    let edits = vec![
        json!({"op":"set_cad_parameter","solid":"deck","name":"bolt","expression":"10 mm"}),
        dimension("hole_diameter", "bolt"),
    ];
    let preview = success(apply(revision, edits.clone(), true));
    assert_eq!(preview["dry_run"], true);
    assert_eq!(preview["changed"], false);
    assert_eq!(fs::read(&source).unwrap(), baseline);
    let applied = success(apply(revision, edits, false));
    let edited = inspect();
    let edited_revision = &edited["owner"]["document_revision"];
    assert_eq!(
        edited["solid"]["geometry"]["features"][0]["editable_lengths"][0]["value"],
        json!({"expression":"bolt","metres":0.01})
    );
    for receipt in [applied, preview] {
        assert_eq!(
            &receipt["documents"][0]["candidate_revision"],
            edited_revision
        );
    }
    let stock = 120. * 60. * 8.;
    let bore = std::f64::consts::PI * 25. * 8.;
    let volume = |name| {
        let destination = root.join(name);
        success(run(&[
            "cad",
            "export",
            definition,
            "--solid",
            "deck",
            "--output",
            destination.to_str().unwrap(),
        ]));
        let worker = std::env::var_os("PHOXAL_STEP_IMPORTER").expect("Set PHOXAL_STEP_IMPORTER");
        super::step_mass_report(&worker, &destination)[0]
    };
    assert!((volume("pair.step") - (stock - 2. * bore)).abs() < 1e-6);

    success(apply(
        edited_revision,
        vec![suppression("copy", true), suppression("mount", true)],
        false,
    ));
    let suppressed = inspect();
    let suppressed_revision = &suppressed["owner"]["document_revision"];
    assert!(
        suppressed["solid"]["geometry"]["features"]
            .as_array()
            .unwrap()
            .iter()
            .all(|feature| feature["suppressed"] == true)
    );
    assert!((volume("suppressed.step") - stock).abs() < 1e-6);
    let suppressed_source = fs::read(&source).unwrap();
    let rejected = apply(suppressed_revision, vec![suppression("copy", false)], false);
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("restore 'mount'"));
    let rejected = apply(suppressed_revision, vec![remove("mount")], false);
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("Remove dependent CAD features copy")
    );
    assert_eq!(fs::read(&source).unwrap(), suppressed_source);

    success(apply(
        suppressed_revision,
        vec![suppression("mount", false), suppression("copy", false)],
        false,
    ));
    let restored = inspect();
    assert!((volume("restored.step") - (stock - 2. * bore)).abs() < 1e-6);
    success(apply(
        &restored["owner"]["document_revision"],
        vec![remove("copy")],
        false,
    ));
    let final_history = inspect();
    let features = final_history["solid"]["geometry"]["features"]
        .as_array()
        .unwrap();
    assert_eq!(features.len(), 1);
    assert_eq!(features[0]["id"], "mount");
    assert!(features[0].get("used_by").is_none());
    assert!((volume("one-hole.step") - (stock - bore)).abs() < 1e-6);
}

fn success(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}
