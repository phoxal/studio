use super::{cli, copy_fixture};
use serde_json::Value;
use std::{fs, path::Path};

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn collector_distinguishes_feedback_outage_from_grip_loss() {
    let staging = tempfile::tempdir().unwrap();
    let library = staging.path().join("library");
    copy_library(&crate::test_data::path("library"), &library);
    let project = library.join("systems/robots/mobile-collector");
    copy_fixture(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/fixtures/workbench/collector-feedback-outage"),
        &project,
        &[
            "feedback-outage.scenario.xml",
            "tests/feedback-outage/Cargo.toml",
            "tests/feedback-outage/src/lib.rs",
            "tests/feedback-relay/Cargo.toml",
            "tests/feedback-relay/behavior.xml",
            "tests/feedback-relay/src/lib.rs",
        ],
    );
    install_feedback_interruption(&project);

    let report_path = staging.path().join("result.json");
    let output = cli()
        .arg("test")
        .arg(project.join("feedback-outage.scenario.xml"))
        .args(["--seed", "1,7", "--report"])
        .arg(&report_path)
        .output()
        .unwrap();
    let report = fs::read_to_string(report_path).unwrap_or_default();
    assert!(
        output.status.success(),
        "{}\n{report}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_str(&report).unwrap();
    let runs = report["results"].as_array().unwrap();
    assert_eq!(runs.len(), 2);
    for (run, seed) in runs.iter().zip([1, 7]) {
        assert_eq!(run["seed"], seed);
        assert_eq!(run["status"], "Passed");
        let checks = run["assertions"].as_array().unwrap();
        assert_eq!(checks.len(), 5);
        assert!(
            checks
                .iter()
                .all(|check| check["assertion"]["passed"] == true)
        );
    }
}

fn install_feedback_interruption(project: &Path) {
    let system = project.join("system.xml");
    let authored = fs::read_to_string(&system).unwrap();
    let connection = r#"<connection id="collection_lift_feedback" from="lift.position" to="collection.lift_position"/>"#;
    assert_eq!(authored.matches(connection).count(), 1);
    assert_eq!(authored.matches("<controller>").count(), 1);
    let fixture = authored
        .replace(
            connection,
            r#"<behavior id="feedback_relay" path="tests/feedback-relay/behavior.xml"/>
  <connection id="lift_to_relay" from="lift.position" to="feedback_relay.source"/>
  <connection id="collection_lift_feedback" from="feedback_relay.forwarded" to="collection.lift_position"/>"#,
        )
        .replace(
            "<controller>",
            r#"<controller>
    <export_port port="interrupt_lift_feedback" target="feedback_relay.interrupt"/>
    <export_port port="lift_source" target="lift.position"/>
    <export_port port="lift_feedback" target="feedback_relay.forwarded"/>"#,
        );
    fs::write(system, fixture).unwrap();

    let manifest = project.join("project.xml");
    let authored = fs::read_to_string(&manifest).unwrap();
    assert_eq!(authored.matches("</project>").count(), 1);
    fs::write(
        manifest,
        authored.replace(
            "</project>",
            r#"  <definition path="feedback-outage.scenario.xml"/>
  <definition path="tests/feedback-relay/behavior.xml"/>
</project>"#,
        ),
    )
    .unwrap();
}

fn copy_library(source: &Path, destination: &Path) {
    fs::create_dir_all(destination).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            if !matches!(name.to_str(), Some("target" | ".phoxal" | ".git")) {
                copy_library(&entry.path(), &destination.join(name));
            }
        } else if kind.is_file() {
            fs::copy(entry.path(), destination.join(name)).unwrap();
        }
    }
}
