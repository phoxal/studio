use super::{cli, fs};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use std::os::unix::fs::{PermissionsExt, symlink};

#[test]
fn extracted_release_verification_checks_artifacts_and_restored_sources() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let put = |path: &str, bytes: &[u8]| {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        path
    };
    let record = |bytes: &[u8]| {
        json!({
            "bytes": bytes.len(),
            "sha256": format!("{:x}", Sha256::digest(bytes)),
        })
    };
    let files = [
        ("project/project.xml", b"saved project".as_slice()),
        ("artifacts/managed/application", b"application".as_slice()),
        ("artifacts/managed/Cargo.lock", b"build lock".as_slice()),
        ("qualification/run/report.json", b"test report".as_slice()),
        ("qualification/run/scenario", b"test program".as_slice()),
        (
            "qualification/run/scenario.Cargo.lock",
            b"test lock".as_slice(),
        ),
    ];
    let mut records = serde_json::Map::new();
    for (path, bytes) in files {
        let entry = put(path, bytes);
        if path.ends_with("/application") || path.ends_with("/scenario") {
            fs::set_permissions(entry, fs::Permissions::from_mode(0o755)).unwrap();
        }
        records.insert(path.into(), record(bytes));
    }
    let original = b"original source";
    let mut restored = record(original);
    restored["executable"] = json!(false);
    let data = json!({
        "schema": 1,
        "name": "Reviewed prototype",
        "project_manifest": "project/project.xml",
        "artifacts": [{
            "kind": "simulation",
            "executable": "artifacts/managed/application",
            "cargo_lock": "artifacts/managed/Cargo.lock",
            "qualification": {
                "report": "qualification/run/report.json",
                "program": "qualification/run/scenario",
                "cargo_lock": "qualification/run/scenario.Cargo.lock",
            },
        }],
        "files": records,
        "reference_only": [{
            "name": "Marker",
            "restore_directory": "project/marker",
            "files": {"project/marker/license.txt": restored},
        }],
    });
    let manifest = root.join("release.json");
    let write_manifest = |data: &Value| {
        fs::write(&manifest, serde_json::to_vec(data).unwrap()).unwrap();
    };
    write_manifest(&data);
    let verify = || {
        cli()
            .args(["release", "verify"])
            .arg(&manifest)
            .output()
            .unwrap()
    };
    let reject = |needle: &str| {
        let output = verify();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        let diagnostic = String::from_utf8_lossy(&output.stderr);
        assert!(diagnostic.contains(needle), "{diagnostic}");
    };
    reject("Restore project/marker/license.txt");
    let license = put("project/marker/license.txt", original);
    let checked = verify();
    assert!(
        checked.status.success(),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    let summary: Value = serde_json::from_slice(&checked.stdout).unwrap();
    assert_eq!(summary["status"], "verified");
    assert_eq!(summary["name"], "Reviewed prototype");
    assert_eq!(summary["files"], files.len());
    assert_eq!(summary["restored_files"], 1);
    assert_eq!(summary["artifacts"], 1);

    fs::write(&license, b"changed source!").unwrap();
    reject("project/marker/license.txt differs");
    fs::write(&license, original).unwrap();
    let executable = root.join("artifacts/managed/application");
    fs::write(&executable, b"applicatioN").unwrap();
    reject("artifacts/managed/application differs");
    fs::write(&executable, b"application").unwrap();
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o644)).unwrap();
    reject("artifacts/managed/application differs");
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();

    let report = root.join("qualification/run/report.json");
    fs::remove_file(&report).unwrap();
    reject("Could not open bundled file qualification/run/report.json");
    let replacement = put("replacement", b"test report");
    symlink(replacement, &report).unwrap();
    reject("Expected qualification/run/report.json as an ordinary file");
    fs::remove_file(report).unwrap();
    put("qualification/run/report.json", b"test report");

    let mut invalid = data.clone();
    invalid["artifacts"][0]["executable"] = json!("artifacts/managed/../../outside");
    write_manifest(&invalid);
    reject("The release manifest does not record artifacts/managed/../../outside");
}
