use std::process::Command;

#[test]
fn serial_help_exposes_read_only_review() {
    let output = Command::new(env!("CARGO_BIN_EXE_phoxal-host"))
        .args(["serial", "review", "--help"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("serial review <requirements.json> <bindings.json>"));
    assert!(help.contains("without opening it"));
    assert!(help.contains("serial check-access <requirements.json> <bindings.json> --allow-open"));
}

#[test]
fn access_check_requires_explicit_permission_before_reading_input() {
    let output = Command::new(env!("CARGO_BIN_EXE_phoxal-host"))
        .args(["serial", "check-access", "missing.json", "missing.json"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let diagnostic = String::from_utf8(output.stderr).unwrap();
    assert!(diagnostic.contains("--allow-open"));
    assert!(!diagnostic.contains("missing.json"));
}

#[cfg(not(target_os = "linux"))]
#[test]
fn serial_inventory_reports_an_unsupported_platform_explicitly() {
    let output = Command::new(env!("CARGO_BIN_EXE_phoxal-host"))
        .args(["serial", "inventory"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8(output.stderr).unwrap().contains("Linux"));
}
