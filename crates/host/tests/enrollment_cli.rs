#![cfg(unix)]

use std::{fs, path::Path, process::Command};

use serde_json::Value;

#[test]
fn enrollment_exchanges_public_material_and_consumes_only_an_explicitly_approved_invitation() {
    let temp = tempfile::tempdir().unwrap();
    let execute = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_phoxal-host"))
            .current_dir(temp.path())
            .arg("enrollment")
            .args(args)
            .output()
            .unwrap()
    };
    let status = |args: &[&str]| -> Value {
        let output = execute(args);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let host = status(&["offer", "host", "localhost", "invite.json"]);
    let expected_host = host["fingerprint"].as_str().unwrap();

    let missing = execute(&["request", "workstation", "invite.json", "request.json"]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(!temp.path().join("workstation").exists());

    let workstation = status(&[
        "request",
        "workstation",
        "invite.json",
        "request.json",
        "--verify-host",
        expected_host,
    ]);
    let expected_workstation = workstation["fingerprint"].as_str().unwrap();
    for path in [Path::new("invite.json"), Path::new("request.json")] {
        let export = fs::read_to_string(temp.path().join(path)).unwrap();
        assert!(!export.contains("PRIVATE KEY"));
        assert!(export.contains("BEGIN CERTIFICATE"));
    }

    let rejected = execute(&[
        "approve",
        "host",
        "request.json",
        "--verify-workstation",
        expected_host,
    ]);
    assert!(!rejected.status.success());
    assert!(rejected.stdout.is_empty());
    assert_eq!(
        status(&["status", "host"])["known_workstations"],
        serde_json::json!([])
    );

    let approve = [
        "approve",
        "host",
        "request.json",
        "--verify-workstation",
        expected_workstation,
    ];
    let approved = status(&approve);
    assert_eq!(
        approved["known_workstations"],
        serde_json::json!([expected_workstation])
    );
    assert!(!execute(&approve).status.success());

    let reset = status(&["reset-workstations", "host"]);
    assert_eq!(reset["fingerprint"], host["fingerprint"]);
    assert_eq!(reset["known_workstations"], serde_json::json!([]));
}
