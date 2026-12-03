use std::fs;

use serde_json::Value;

#[test]
fn create_scenario_can_attach_a_shared_rust_starter_without_overwriting_code() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let project = root.join("project");
    let run = |args: &[&str]| {
        super::cli()
            .current_dir(root)
            .env("PHOXAL_STATE_DIR", root.join("state"))
            .args(args)
            .output()
            .unwrap()
    };
    let destination = project.to_str().unwrap();
    let created = run(&[
        "project",
        "create",
        "--name",
        "Bench",
        "--destination",
        destination,
    ]);
    assert!(created.status.success(), "{created:?}");
    let args = [
        "project",
        "create-scenario",
        destination,
        "--name",
        "Travel",
        "--with-test",
    ];
    let created = run(&args);
    assert!(created.status.success(), "{created:?}");
    let report: Value = serde_json::from_slice(&created.stdout).unwrap();
    let scenario = fs::read_to_string(report["scenario"].as_str().unwrap()).unwrap();
    assert!(
        scenario.contains("manifest=\"scenarios/test/Cargo.toml\""),
        "{scenario}"
    );
    assert!(scenario.contains("timeout_ns=\"5000000000\""), "{scenario}");
    let manifest = fs::read_to_string(report["test"]["manifest"].as_str().unwrap()).unwrap();
    assert!(manifest.contains("publish = false"), "{manifest}");
    assert!(manifest.contains("[dependencies]"), "{manifest}");
    let guide = fs::read_to_string(report["test"]["guide"].as_str().unwrap()).unwrap();
    assert!(
        guide.contains("phoxal-studio test scenario.xml --report result.json"),
        "{guide}"
    );
    let source = report["test"]["source"].as_str().unwrap();
    assert!(
        fs::read_to_string(source)
            .unwrap()
            .contains("ctx.unfinished(")
    );
    fs::write(source, "// Author's existing test\n").unwrap();
    let repeated = run(&args);
    assert!(!repeated.status.success(), "{repeated:?}");
    assert_eq!(
        fs::read_to_string(source).unwrap(),
        "// Author's existing test\n"
    );
    let project_manifest = fs::read_to_string(report["manifest"].as_str().unwrap()).unwrap();
    assert_eq!(
        project_manifest
            .matches("scenarios/travel/scenario.xml")
            .count(),
        1
    );
}

#[test]
#[ignore = "requires the managed Linux builder"]
fn behavior_settings_describe_reports_required_fields_units_and_defaults() {
    let behavior =
        crate::test_data::path("library/behaviors/differential-drive/motion/behavior.xml");
    let output = super::cli()
        .args(["behavior", "settings", "describe"])
        .arg(behavior)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let settings = report["settings"].as_array().unwrap();
    let setting = |name| {
        settings
            .iter()
            .find(|setting| setting["name"] == name)
            .unwrap()
    };
    assert_eq!(setting("wheel_radius")["required"], true);
    assert_eq!(setting("wheel_radius")["type"]["detail"], "m");
    assert_eq!(setting("track_width")["required"], true);
    assert_eq!(setting("maximum_wheel_speed")["required"], false);
    assert_eq!(setting("maximum_wheel_speed")["default"], 20.0);
    assert_eq!(setting("right_reversed")["default"], true);
}
