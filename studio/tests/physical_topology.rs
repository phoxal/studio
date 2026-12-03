use super::{cli, copy_fixture, custom_light_driver};
use std::{fs, path::Path};

const HOST: &str = r#"
  <computing id="target" profile="phoxal.virtual.v1" os="linux" arch="aarch64" environment="ubuntu-24-04" rust_target="aarch64-unknown-linux-gnu"/>
  <interface id="usb" kind="usb" role="host" host="target"/>
  <interface id="gpio" kind="gpio" host="target"/>
  <interface id="gpio_b" kind="gpio" host="target"/>
  <interface id="network" kind="ethernet" host="target"/>
  <interface id="serial" kind="rs485" host="target"/>"#;

const MOTOR: &str = r#"
  <interface id="serial" kind="rs485"/>
  <interface id="pin" kind="gpio"/>
  <driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="65536" fuel_per_callback="1000000">
    <hardware_requirement id="bus" interface="serial" kind="rs485"/>
    <hardware_requirement id="interlock" interface="pin" kind="gpio"/>
  </driver>"#;

const SYSTEM_HOST: &str = r#"<host component="computer" computing="target"/>"#;

const SYSTEM: &str = r#"
  <host component="computer" computing="target"/>
  <include id="computer" path="computer/component.xml" ownership="owned"/>
  <include id="bridge" path="bridge/component.xml" ownership="owned"/>
  <include id="motor" path="motor/component.xml" ownership="owned"/>
  <include id="motor_b" path="motor/component.xml" ownership="owned"/>
  <include id="camera" path="camera/component.xml" ownership="owned"/>
  <wire id="usb_link" from="computer.usb" to="bridge/adapter.usb"/>
  <wire id="drive_bus" from="bridge/adapter.bus" to="motor.serial"/>
  <wire id="drive_bus_b" from="bridge/adapter.bus" to="motor_b.serial"/>
  <wire id="interlock" from="computer.gpio" to="motor.pin"/>
  <wire id="interlock_b" from="computer.gpio_b" to="motor_b.pin"/>
  <wire id="camera_cable" from="computer.network" to="camera.network"/>"#;

fn document(root: &Path, entry: &str, kind: &str, key: u8, body: &str) {
    let uid = phoxal::model::identity::DefinitionUid::from_bytes([key; 16]).unwrap();
    let path = root.join(entry);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        path,
        format!("<{kind} schema=\"1\" uid=\"{uid}\">{body}\n</{kind}>\n"),
    )
    .unwrap();
}

fn fixture() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    document(root, "computer/component.xml", "component", 170, HOST);
    document(
        root,
        "bridge/adapter/component.xml",
        "component",
        171,
        r#"
      <interface id="usb" kind="usb" role="device"/>
      <interface id="bus" kind="rs485"/>
      <interface_route id="serial_converter" from="usb" to="bus"/>"#,
    );
    document(
        root,
        "bridge/component.xml",
        "component",
        172,
        r#"
      <include id="adapter" path="adapter/component.xml" ownership="owned"/>"#,
    );
    document(root, "motor/component.xml", "component", 173, MOTOR);
    document(
        root,
        "camera/component.xml",
        "component",
        174,
        r#"
      <interface id="network" kind="ethernet"/>
      <driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="65536" fuel_per_callback="1000000">
        <hardware_requirement id="stream" interface="network" kind="ethernet"/>
      </driver>"#,
    );
    document(root, "system.xml", "system", 175, SYSTEM);
    for component in ["motor", "camera"] {
        let directory = root.join(component).join("driver");
        fs::create_dir(&directory).unwrap();
        fs::write(directory.join("Cargo.toml"), "[workspace]\n").unwrap();
    }
    folder
}

fn validate(root: &Path, entry: &str, physical: bool) -> Result<String, String> {
    let mut studio = cli();
    studio.arg("validate").arg(root.join(entry)).env("PATH", "");
    if physical {
        studio.arg("--physical");
    }
    let result = studio.output().unwrap();
    if result.status.success() {
        Ok(String::from_utf8(result.stdout).unwrap())
    } else {
        Err(String::from_utf8(result.stderr).unwrap())
    }
}

#[test]
fn validates_the_selected_system_host_and_ordinary_wiring_without_cargo() {
    let folder = fixture();
    let root = folder.path();
    let report = validate(root, "system.xml", true).unwrap();
    for component in ["camera", "motor", "motor_b"] {
        assert!(
            report.contains(&format!(
                "{component} Driver -> computer/target (linux, aarch64, ubuntu-24-04, aarch64-unknown-linux-gnu)"
            )),
            "{report}"
        );
    }

    assert!(validate(root, "motor/component.xml", false).is_ok());
    let diagnostics = validate(root, "motor/component.xml", true).unwrap_err();
    assert!(
        diagnostics.contains("No physical Host reaches RS485 interface serial"),
        "{diagnostics}"
    );
    assert!(
        diagnostics.contains("No physical Host reaches GPIO interface pin"),
        "{diagnostics}"
    );
}

fn gpio_requirements(source: &Path) -> std::process::Output {
    cli()
        .args(["host", "gpio-requirements"])
        .arg(source)
        .env("PATH", "")
        .output()
        .unwrap()
}

#[test]
fn serial_review_exports_one_shared_usb_adapter_and_separates_native_buses() {
    let folder = fixture();
    let root = folder.path();
    document(
        root,
        "computer/component.xml",
        "component",
        170,
        &HOST.replace("ubuntu-24-04", "jetson-linux"),
    );
    let export = || {
        let output = cli()
            .args(["host", "serial-requirements"])
            .arg(root.join("system.xml"))
            .env("PATH", "")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let shared = export();
    assert_eq!(
        shared,
        serde_json::json!({
            "schema": 1,
            "target": "jetson_orin_nano",
            "host": "computer/target",
            "buses": [{
                "id": "computer/usb",
                "interfaces": [{"origin": "computer/usb", "kind": "usb"}],
                "requirements": [
                    {"occurrence": ["motor"], "requirement": "bus", "component_interface": "motor/serial"},
                    {"occurrence": ["motor_b"], "requirement": "bus", "component_interface": "motor_b/serial"},
                ]
            }]
        })
    );

    document(
        root,
        "system.xml",
        "system",
        175,
        &SYSTEM.replace(
            "from=\"bridge/adapter.bus\" to=\"motor_b.serial\"",
            "from=\"computer.serial\" to=\"motor_b.serial\"",
        ),
    );
    let separate = export();
    let buses = separate["buses"].as_array().unwrap();
    assert_eq!(buses.len(), 2);
    assert_eq!(buses[0]["id"], "computer/serial");
    assert_eq!(buses[0]["interfaces"][0]["kind"], "rs485");
    assert_eq!(
        buses[0]["requirements"][0]["occurrence"],
        serde_json::json!(["motor_b"])
    );
    assert_eq!(buses[1]["requirements"].as_array().unwrap().len(), 1);
}

#[test]
fn gpio_review_exports_the_selected_host_and_reached_interface_from_the_led_project() {
    let project = crate::test_data::path("examples/hardware-benches/gpio-led-bench");
    let output = gpio_requirements(&project);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let request: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        request,
        serde_json::json!({
            "schema": 1,
            "target": "armv7-unknown-linux-gnueabihf",
            "host": "computer/cpu",
            "requirements": [{
                "occurrence": ["indicator"],
                "requirement": "output",
                "interfaces": ["computer/gpio"],
            }],
        })
    );
    let output = gpio_requirements(&project.join("world.scene.xml"));
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let reason = String::from_utf8(output.stderr).unwrap();
    assert!(reason.contains("Choose a saved System"), "{reason}");
}

#[test]
fn gpio_review_rejects_unsupported_targets_and_non_gpio_requirements() {
    let folder = fixture();
    let root = folder.path();
    let system = root.join("system.xml");
    let reject = |reason: &str| {
        let output = gpio_requirements(&system);
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        let diagnostics = String::from_utf8(output.stderr).unwrap();
        assert!(diagnostics.contains(reason), "{diagnostics}");
    };
    reject("Choose a supported Raspberry Pi 2B or Jetson Orin Nano Development Host target");

    document(
        root,
        "computer/component.xml",
        "component",
        170,
        &HOST.replace("ubuntu-24-04", "jetson-linux"),
    );
    reject("camera/stream requires Ethernet");

    document(
        root,
        "system.xml",
        "system",
        175,
        &SYSTEM.replace(SYSTEM_HOST, ""),
    );
    reject("Choose a Computing Host with a physical target for this executable System");
}

#[test]
fn gpio_review_excludes_host_interfaces_of_other_kinds_and_unreachable_gpio() {
    let folder = fixture();
    let root = folder.path();
    document(
        root,
        "computer/component.xml",
        "component",
        170,
        &HOST.replace("ubuntu-24-04", "jetson-linux"),
    );
    document(
        root,
        "motor/component.xml",
        "component",
        173,
        r#"
          <interface id="pin" kind="gpio"/>
          <interface id="usb" kind="usb" role="device"/>
          <interface_route id="adapter" from="usb" to="pin"/>
          <driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="65536" fuel_per_callback="1000000">
            <hardware_requirement id="output" interface="pin" kind="gpio"/>
          </driver>"#,
    );
    let through_usb = r#"
      <include id="computer" path="computer/component.xml" ownership="owned"/>
      <include id="motor" path="motor/component.xml" ownership="owned"/>
      <wire id="adapter" from="computer.usb" to="motor.usb"/>"#;
    let system = root.join("system.xml");
    document(
        root,
        "system.xml",
        "system",
        175,
        &format!(
            r#"{SYSTEM_HOST}{through_usb}<wire id="direct" from="computer.gpio" to="motor.pin"/>"#
        ),
    );
    let output = gpio_requirements(&system);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let request: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(request["target"], "aarch64-unknown-linux-gnu");
    assert_eq!(
        request["requirements"][0]["interfaces"],
        serde_json::json!(["computer/gpio"])
    );

    document(
        root,
        "system.xml",
        "system",
        175,
        &format!("{SYSTEM_HOST}{through_usb}"),
    );
    let output = gpio_requirements(&system);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let diagnostics = String::from_utf8(output.stderr).unwrap();
    assert!(
        diagnostics
            .contains("computer/target does not reach a GPIO Host interface for motor/output"),
        "{diagnostics}"
    );
}

#[cfg(unix)]
#[test]
fn grouped_cable_edits_use_current_system_interface_paths_and_roll_back_rejections() {
    use serde_json::{Value, json};

    let folder = fixture();
    let root = folder.path();
    let entry = root.join("system.xml");
    let uid = phoxal::model::identity::DefinitionUid::from_bytes([176; 16]).unwrap();
    fs::write(root.join("project.xml"), format!(
        r#"<project schema="1" uid="{uid}" name="Wiring" entry="system.xml"><definition path="system.xml"/></project>"#,
    )).unwrap();
    document(
        root,
        "computer/component.xml",
        "component",
        170,
        &format!(r#"{HOST}<interface id="spare_gpio" kind="gpio" host="target"/>"#),
    );
    document(
        root,
        "system.xml",
        "system",
        175,
        &SYSTEM.replace(
            r#"<wire id="interlock" from="computer.gpio" to="motor.pin"/>"#,
            "",
        ),
    );
    let command = || {
        let mut cmd = cli();
        cmd.env("PHOXAL_STATE_DIR", root.join("state"))
            .env("PATH", "");
        cmd
    };
    let inspect = || {
        let output = command()
            .args(["system", "interfaces"])
            .arg(root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let apply = |revision: &Value, edits: Vec<Value>, dry_run: bool| {
        let input = root.join("edits.json");
        let body = json!({"documents": [{
            "definition": "system.xml", "if_revision": revision, "edits": edits,
        }]});
        fs::write(&input, body.to_string()).unwrap();
        let mut cmd = command();
        cmd.args(["project", "apply", "--project"])
            .arg(root)
            .arg("--input")
            .arg(input);
        if dry_run {
            cmd.arg("--dry-run");
        }
        cmd.output().unwrap()
    };
    let cable = |id, from, to| json!({"op":"set_cable","id":id,"from":from,"to":to});
    let remove = |id| json!({"op":"remove_cable","id":id});
    let port = |report: &Value, path| {
        report["interfaces"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["path"] == path)
            .unwrap()
            .clone()
    };
    let accept = |output: std::process::Output| {
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    let reject = |output: std::process::Output, reason| {
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && stderr.contains(reason),
            "{stderr}"
        );
    };

    let initial = inspect();
    let old = &initial["document_revision"];
    assert_eq!(initial["source"], "saved");
    assert_eq!(port(&initial, "computer.gpio")["available"], true);
    assert_eq!(port(&initial, "motor.pin")["kind"], "gpio");
    let shared_bus = port(&initial, "bridge/adapter.bus");
    assert_eq!(shared_bus["available"], true);
    assert_eq!(shared_bus["cables"], json!(["drive_bus", "drive_bus_b"]));

    let initial_bytes = fs::read(&entry).unwrap();
    let create = || cable("interlock", "computer.gpio", "motor.pin");
    accept(apply(old, vec![create()], true));
    assert_eq!(fs::read(&entry).unwrap(), initial_bytes);
    accept(apply(old, vec![create()], false));
    let wired = inspect();
    let revision = &wired["document_revision"];
    assert_ne!(revision, old);
    assert_eq!(port(&wired, "computer.gpio")["available"], false);
    assert_eq!(port(&wired, "motor.pin")["cables"], json!(["interlock"]));

    let rewire = || cable("interlock", "computer.spare_gpio", "motor.pin");
    let saved_bytes = fs::read(&entry).unwrap();
    reject(
        apply(
            revision,
            vec![rewire(), cable("wrong", "computer.usb", "motor.pin")],
            false,
        ),
        "cannot wire USB to GPIO",
    );
    reject(
        apply(
            revision,
            vec![cable("occupied", "computer.gpio_b", "motor.pin")],
            false,
        ),
        "interfaces accept one cable each",
    );
    reject(
        apply(revision, vec![remove("missing")], false),
        "No cable named missing",
    );
    reject(
        apply(old, vec![remove("interlock")], false),
        "revision_conflict",
    );
    assert_eq!(fs::read(&entry).unwrap(), saved_bytes);
    assert_eq!(inspect(), wired);

    accept(apply(revision, vec![rewire()], false));
    let rewired = inspect();
    assert_eq!(port(&rewired, "computer.gpio")["available"], true);
    assert!(rewired["cables"].as_array().unwrap().contains(&json!({
        "id": "interlock", "from": "computer.spare_gpio", "to": "motor.pin"
    })));

    accept(apply(
        &rewired["document_revision"],
        vec![remove("interlock")],
        false,
    ));
    let removed = inspect();
    assert_eq!(port(&removed, "motor.pin")["available"], true);
    assert_eq!(removed["cables"], initial["cables"]);
    assert!(!root.join(".phoxal-save-journal").exists());
}

#[test]
#[ignore = "requires the managed Linux builder"]
fn physical_check_selects_original_hardware_and_the_resolved_rust_target() {
    let folder = fixture();
    let root = folder.path();
    let target = "aarch64-unknown-linux-gnu";
    let host = HOST.replace("ubuntu-24-04", "jetson-linux");
    document(root, "computer/component.xml", "component", 170, &host);

    let authored = custom_light_driver();
    for component in ["motor", "camera"] {
        let workspace = root.join(component).join("driver");
        copy_fixture(
            &authored,
            &workspace,
            &[
                "Cargo.toml",
                "src/lib.rs",
                "hardware/Cargo.toml",
                "hardware/src/lib.rs",
                "simulation/Cargo.toml",
                "simulation/src/lib.rs",
            ],
        );
        if component == "camera" {
            // Independent Driver packages need distinct Cargo identities in one application.
            for member in ["Cargo.toml", "hardware/Cargo.toml", "simulation/Cargo.toml"] {
                let manifest = workspace.join(member);
                let source = fs::read_to_string(&manifest).unwrap();
                fs::write(
                    manifest,
                    source.replace("version = \"0.0.0\"", "version = \"0.0.1\""),
                )
                .unwrap();
            }
        }
        let hardware = workspace.join("hardware").canonicalize().unwrap();
        fs::write(hardware.join("build.rs"), format!(
            "fn main() {{ assert_eq!(env!(\"CARGO_MANIFEST_DIR\"), {:?}); assert_eq!(std::env::var(\"TARGET\").unwrap(), {target:?}); assert_eq!(std::env::consts::OS, \"linux\"); println!(\"cargo::rerun-if-changed=build.rs\"); }}\n",
            hardware.to_str().unwrap(),
        )).unwrap();
        fs::write(
            workspace.join("simulation/src/lib.rs"),
            "compile_error!(\"Unselected simulation package\");\n",
        )
        .unwrap();
    }
    let check = || {
        cli()
            .arg("check")
            .arg(root.join("system.xml"))
            .arg("--physical")
            .env("CARGO_NET_OFFLINE", "true")
            .env("PHOXAL_BUILD_CACHE", root.join("cache"))
            .output()
            .unwrap()
    };

    let good = check();
    let diagnostics = String::from_utf8(good.stderr).unwrap();
    assert!(good.status.success(), "{diagnostics}");
    for driver in ["camera", "motor", "motor_b"] {
        assert!(
            diagnostics.contains(&format!("{driver} Driver -> computer/target ({target})")),
            "{diagnostics}"
        );
    }
    assert!(
        diagnostics.contains("Checked 2 hardware packages for 3 Driver occurrences."),
        "{diagnostics}"
    );
    for component in ["motor", "camera"] {
        let workspace = root.join(component).join("driver");
        assert!(!workspace.join("Cargo.lock").exists());
        assert!(!workspace.join("target").exists());
    }

    let mismatched = host.replace("os=\"linux\"", "os=\"different-os\"");
    document(
        root,
        "computer/component.xml",
        "component",
        170,
        &mismatched,
    );
    let rejected = check();
    let diagnostics = String::from_utf8(rejected.stderr).unwrap();
    assert!(!rejected.status.success());
    assert!(
        diagnostics
            .contains("Managed Linux does not support the authored Host target different-os"),
        "{diagnostics}"
    );
}

#[test]
fn selected_system_host_must_reach_every_driver_requirement() {
    let folder = fixture();
    let root = folder.path();
    let spare = r#"<include id="spare" path="computer/component.xml" ownership="owned"/>"#;
    let shared = r#"<wire id="other_bus" from="spare.serial" to="motor.serial"/>"#;

    let shared_system = format!("{SYSTEM}{spare}{shared}");
    document(root, "system.xml", "system", 175, &shared_system);
    let report = validate(root, "system.xml", true).unwrap();
    assert!(
        report.contains("motor Driver -> computer/target"),
        "{report}"
    );

    let serial_only = MOTOR
        .lines()
        .filter(|line| !line.contains("hardware_requirement id=\"interlock\""))
        .collect::<Vec<_>>()
        .join("\n");
    document(root, "motor/component.xml", "component", 173, &serial_only);
    let unselected = shared_system.replace(SYSTEM_HOST, "");
    document(root, "system.xml", "system", 175, &unselected);
    assert!(validate(root, "system.xml", false).is_ok());
    let diagnostics = validate(root, "system.xml", true).unwrap_err();
    assert!(
        diagnostics
            .contains("Choose a Computing Host with a physical target for this executable System"),
        "{diagnostics}"
    );

    document(root, "system.xml", "system", 175, &shared_system);
    let report = validate(root, "system.xml", true).unwrap();
    assert!(
        report.contains("motor Driver -> computer/target"),
        "{report}"
    );

    let unavailable = shared_system.replace("component=\"computer\"", "component=\"spare\"");
    document(root, "system.xml", "system", 175, &unavailable);
    let diagnostics = validate(root, "system.xml", true).unwrap_err();
    assert!(
        diagnostics
            .contains("Selected physical Host spare/target does not reach Ethernet interface"),
        "{diagnostics}"
    );

    document(root, "motor/component.xml", "component", 173, MOTOR);
    let split = shared_system.replace("computer.gpio_b\"", "spare.gpio_b\"");
    document(root, "system.xml", "system", 175, &split);
    assert!(validate(root, "system.xml", false).is_ok());
    let disjoint = validate(root, "system.xml", true).unwrap_err();
    let reachability =
        "Selected physical Host computer/target does not reach GPIO interface motor_b/pin";
    assert!(disjoint.contains(reachability), "{disjoint}");
    let rejected = cli()
        .arg("check")
        .arg(root.join("system.xml"))
        .arg("--physical")
        .env("PATH", "")
        .output()
        .unwrap();
    let diagnostics = String::from_utf8(rejected.stderr).unwrap();
    assert!(!rejected.status.success());
    assert!(diagnostics.contains(reachability), "{diagnostics}");
}

#[test]
fn driver_without_wiring_requirements_still_uses_the_selected_physical_host() {
    let folder = fixture();
    let root = folder.path();
    document(
        root,
        "motor/component.xml",
        "component",
        173,
        r#"<driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="65536" fuel_per_callback="1000000"/>"#,
    );
    let system = r#"<include id="computer" path="computer/component.xml" ownership="owned"/>
        <include id="motor" path="motor/component.xml" ownership="owned"/>"#;
    document(root, "system.xml", "system", 175, system);
    assert!(validate(root, "system.xml", false).is_ok());
    let diagnostics = validate(root, "system.xml", true).unwrap_err();
    assert!(
        diagnostics
            .contains("Choose a Computing Host with a physical target for this executable System"),
        "{diagnostics}"
    );
    document(
        root,
        "system.xml",
        "system",
        175,
        &format!("{system}{SYSTEM_HOST}"),
    );
    let report = validate(root, "system.xml", true).unwrap();
    assert!(
        report.contains("motor Driver -> computer/target"),
        "{report}"
    );
}

#[test]
fn source_validation_rejects_invalid_wires_and_typed_requirements() {
    let folder = fixture();
    let root = folder.path();
    for (source, expected) in [
        (
            SYSTEM.replace("camera.network", "camera.missing"),
            "requires two public Component interfaces",
        ),
        (
            SYSTEM.replace("bridge/adapter.usb", "bridge/missing.usb"),
            "requires two public Component interfaces",
        ),
        (
            SYSTEM.replace("camera.network", "motor.pin"),
            "cannot wire Ethernet to GPIO",
        ),
        (
            SYSTEM.replace("computer.gpio_b", "computer.gpio"),
            "GPIO interfaces accept one cable each",
        ),
        (
            format!(
                r#"{SYSTEM}<wire id="second_usb_cable" from="bridge/adapter.usb" to="computer.usb"/>"#
            ),
            "this pair of interfaces is already wired",
        ),
    ] {
        document(root, "system.xml", "system", 175, &source);
        let diagnostics = validate(root, "system.xml", false).unwrap_err();
        assert!(diagnostics.contains(expected), "{diagnostics}");
    }
    document(root, "system.xml", "system", 175, SYSTEM);
    let incorrect_role = HOST.replace("role=\"host\" host=\"target\"", "role=\"device\"");
    document(
        root,
        "computer/component.xml",
        "component",
        170,
        &incorrect_role,
    );
    let diagnostics = validate(root, "system.xml", false).unwrap_err();
    assert!(
        diagnostics.contains("USB requires one host port and one device port"),
        "{diagnostics}"
    );

    document(root, "computer/component.xml", "component", 170, HOST);
    let invalid_requirement = MOTOR.replace(
        "interface=\"pin\" kind=\"gpio\"",
        "interface=\"pin\" kind=\"ethernet\"",
    );
    document(
        root,
        "motor/component.xml",
        "component",
        173,
        &invalid_requirement,
    );
    let diagnostics = validate(root, "system.xml", false).unwrap_err();
    assert!(
        diagnostics.contains("interlock requires Ethernet, and interface pin is GPIO"),
        "{diagnostics}"
    );
}
