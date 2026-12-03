use std::process::Command;

#[test]
fn usb_help_describes_read_only_review() {
    let output = Command::new(env!("CARGO_BIN_EXE_phoxal-host"))
        .args(["usb", "review", "--help"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("usb inventory"));
    assert!(help.contains("usb review <selection.json>"));
    assert!(help.contains("without opening it"));
    assert!(help.contains("usb check-access <selection.json> --allow-open"));
}

#[test]
fn access_check_requires_explicit_permission_before_reading_input() {
    let output = Command::new(env!("CARGO_BIN_EXE_phoxal-host"))
        .args(["usb", "check-access", "missing.json"])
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
fn usb_inventory_reports_the_platform_requirement() {
    let output = Command::new(env!("CARGO_BIN_EXE_phoxal-host"))
        .args(["usb", "inventory"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8(output.stderr).unwrap().contains("Linux"));
}
