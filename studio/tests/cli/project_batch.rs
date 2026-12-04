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
fn grouped_project_edit_admits_a_large_batch_and_enforces_its_limits() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let project = root.join("bench");
    let run = |arguments: &[&str]| {
        super::cli()
            .env("PHOXAL_STATE_DIR", root.join("state"))
            .current_dir(if project.is_dir() { &project } else { root })
            .args(arguments)
            .output()
            .unwrap()
    };
    success(run(&[
        "project",
        "create",
        "--name",
        "Bench",
        "--destination",
        project.to_str().unwrap(),
    ]));
    let component = success(run(&["component", "create", "--name", "Motor"]));
    let motor = component["definition"].as_str().unwrap();
    let revisions = success(run(&["project", "revisions", "--definition", "system.xml"]));
    let initial = [motor, "system.xml"].map(|path| fs::read(project.join(path)).unwrap());
    let rename = |name| json!({"op":"rename_definition","name":name});
    let motor_edits = (1..=127)
        .map(|index| rename(format!("RS PRO motor design revision {index}")))
        .collect::<Vec<_>>();
    let documents = json!([
        {"definition":motor,"if_revision":component["document_revision"],"edits":motor_edits},
        {"definition":"system.xml","if_revision":revisions["documents"][0]["document_revision"],
          "edits":[rename("Motor test bench".to_owned())]},
    ]);
    let input = root.join("transaction.json");
    let apply = |bytes: &[u8], preview| {
        fs::write(&input, bytes).unwrap();
        let mut arguments = vec!["project", "apply", "--input", input.to_str().unwrap()];
        if preview {
            arguments.push("--dry-run");
        }
        run(&arguments)
    };
    let mut accepted = serde_json::to_vec_pretty(&json!({"documents": documents})).unwrap();
    assert!(accepted.len() > 8 * 1024);
    accepted.resize(1024 * 1024, b' ');
    let preview = success(apply(&accepted, true));
    assert_eq!(preview["dry_run"], true);

    let mut too_many_edits = documents.clone();
    too_many_edits[1]["edits"] = json!([rename("Bench".to_owned()), rename("Lab".to_owned())]);
    let too_many_edits = serde_json::to_vec(&json!({"documents": too_many_edits})).unwrap();
    let too_many_definitions =
        serde_json::to_vec(&json!({"documents":vec![documents[1].clone(); 33]})).unwrap();
    let mut too_dense = documents.clone();
    too_dense[1]["edits"] = json!([rename("x".repeat(256 * 1024))]);
    let too_dense = serde_json::to_vec(&json!({"documents": too_dense})).unwrap();
    let mut too_big = accepted.clone();
    too_big.push(b' ');
    for (bytes, diagnostic) in [
        (&too_many_edits, "1 to 128 edits total"),
        (&too_many_definitions, "1 to 32 owned definitions"),
        (&too_dense, "parsed edit batch exceeds 256 KiB"),
        (&too_big, "Grouped edit files may contain up to 1 MiB"),
    ] {
        let rejected = apply(bytes, false);
        assert!(!rejected.status.success());
        let stderr = String::from_utf8_lossy(&rejected.stderr);
        assert!(stderr.contains(diagnostic), "{stderr}");
    }
    assert_eq!(
        [motor, "system.xml"].map(|path| fs::read(project.join(path)).unwrap()),
        initial
    );

    let applied = success(apply(&accepted, false));
    assert_eq!(applied["documents"], preview["documents"]);
    for (path, name) in [
        (motor, "RS PRO motor design revision 127"),
        ("system.xml", "Motor test bench"),
    ] {
        assert!(
            fs::read_to_string(project.join(path))
                .unwrap()
                .contains(name)
        );
    }
}
