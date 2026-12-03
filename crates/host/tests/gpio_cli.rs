use std::process::Command;

#[test]
fn gpio_help_describes_the_local_files_and_read_only_scope() {
    let output = Command::new(env!("CARGO_BIN_EXE_phoxal-host"))
        .args(["gpio", "review", "--help"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("gpio review <requirements.json> <bindings.json>"));
    assert!(help.contains("leaves all lines unclaimed"));
}

#[test]
fn candidate_run_requires_explicit_activation_before_opening_a_store() {
    let output = Command::new(env!("CARGO_BIN_EXE_phoxal-host"))
        .args([
            "candidate",
            "run",
            "missing-store",
            "candidate-id",
            "bindings.json",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("--activate-for-ms <duration>")
    );
}

#[cfg(not(target_os = "linux"))]
#[test]
fn gpio_inventory_reports_unsupported_hosts_without_emitting_an_empty_inventory() {
    let output = Command::new(env!("CARGO_BIN_EXE_phoxal-host"))
        .args(["gpio", "inventory"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8(output.stderr).unwrap().contains("Linux"));
}
