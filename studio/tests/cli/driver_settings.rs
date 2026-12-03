use std::{fs, path::Path};

use serde_json::Value;

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn configured_simulation_providers_receive_each_installations_effective_values() {
    let directory = tempfile::tempdir().unwrap();
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/workbench/driver-settings");
    let fixture = directory.path().join("bench");
    super::copy_fixture(
        &source,
        &fixture,
        &[
            "system.xml",
            "computer/component.xml",
            "sensor/component.xml",
            "sensor/driver/Cargo.toml",
            "sensor/driver/src/lib.rs",
            "sensor/driver/hardware/Cargo.toml",
            "sensor/driver/hardware/src/lib.rs",
            "sensor/driver/simulation/Cargo.toml",
            "sensor/driver/simulation/src/lib.rs",
            "environment.scene.xml",
            "scenario.xml",
            "test/Cargo.toml",
            "test/src/lib.rs",
        ],
    );
    let run = |file: &str| {
        let report = directory.path().join(file);
        let output = super::cli()
            .arg("test")
            .arg(fixture.join("scenario.xml"))
            .args(["--report"])
            .arg(&report)
            .env("CARGO_NET_OFFLINE", "true")
            .env("PHOXAL_BUILD_CACHE", directory.path().join("cache"))
            .env("PHOXAL_STATE_DIR", directory.path().join("state"))
            .output()
            .unwrap();
        let source = fs::read_to_string(report)
            .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stderr)));
        let result: Value = serde_json::from_str(&source).unwrap();
        (output.status.success(), result["results"][0].clone())
    };

    let (success, result) = run("effective.json");
    assert!(success, "{result}");
    assert_eq!(result["status"], "Passed", "{result}");
    assert_eq!(
        result["assertions"][0]["assertion"]["passed"], true,
        "{result}"
    );

    let system = fixture.join("system.xml");
    let source = fs::read_to_string(&system).unwrap();
    fs::write(
        &system,
        source.replace("si=\"0.25\" unit=\"s\"", "si=\"0.25\" unit=\"m\""),
    )
    .unwrap();
    let (success, result) = run("wrong-unit.json");
    assert!(!success, "{result}");
    let detail = result["detail"].as_str().unwrap();
    assert!(detail.contains("bench/right"), "{detail}");
    assert!(
        detail.contains("Driver configuration is incompatible"),
        "{detail}"
    );
}
