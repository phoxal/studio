use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "cli/bracket_fit.rs"]
mod bracket_fit;
#[path = "cli/cad_clearance.rs"]
mod cad_clearance;
#[path = "cli/cad_finishing.rs"]
mod cad_finishing;
#[path = "cli/cad_history.rs"]
mod cad_history;
#[path = "cli/cad_import.rs"]
mod cad_import;
#[path = "cli/cad_measurement.rs"]
mod cad_measurement;
#[path = "cli/cad_repetition.rs"]
mod cad_repetition;
#[path = "cli/cad_sweep.rs"]
mod cad_sweep;
#[path = "cli/camera_capture.rs"]
mod camera_capture;
#[path = "cli/collector_feedback.rs"]
mod collector_feedback;
#[path = "cli/driver_settings.rs"]
mod driver_settings;
#[path = "cli/local_joints.rs"]
mod local_joints;
#[path = "cli/managed_authoring.rs"]
mod managed_authoring;
#[path = "cli/mount_alignment.rs"]
mod mount_alignment;
mod physical_topology;
#[path = "cli/project_batch.rs"]
mod project_batch;
#[path = "cli/published_copy.rs"]
mod published_copy;
#[path = "cli/release_verify.rs"]
mod release_verify;
#[path = "cli/solid_appearance.rs"]
mod solid_appearance;
#[path = "cli/solid_physics.rs"]
mod solid_physics;
#[path = "cli/system_inspection.rs"]
mod system_inspection;
#[path = "../../tests/support/test_data.rs"]
mod test_data;
#[path = "cli/viewport_section.rs"]
mod viewport_section;

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_phoxal-studio"))
}

fn sdk_source() -> PathBuf {
    let output = cli()
        .arg("sdk-source")
        .output()
        .expect("locate Studio's SDK");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    PathBuf::from(String::from_utf8(output.stdout).unwrap().trim())
}

#[test]
fn build_run_and_test_reject_execution_transport_overrides() {
    for (command, required) in [
        ("build", &["system.xml", "--output", "build-output"][..]),
        ("run", &["scene.xml", "--steps", "1"][..]),
        ("test", &["scenario.xml", "--report", "result.json"][..]),
    ] {
        for flag in ["--native-hosts", "--linux-vm-hosts"] {
            let result = cli()
                .arg(command)
                .args(required)
                .arg(flag)
                .output()
                .unwrap();
            let diagnostics = String::from_utf8_lossy(&result.stderr);
            assert_eq!(result.status.code(), Some(2), "{diagnostics}");
            assert!(
                diagnostics.contains("unexpected argument") && diagnostics.contains(flag),
                "{diagnostics}"
            );
        }
    }
}

#[test]
fn scenario_reports_a_missing_manifest_before_environment_preparation() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let fixture = crate::test_data::path("examples/getting-started/scenario-basics");
    copy_fixture(
        &fixture,
        root,
        &[
            "scenario.xml",
            "environment.scene.xml",
            "system.xml",
            "components/cube/component.xml",
        ],
    );
    let state = root.join("state");
    let report = root.join("result.json");
    let output = cli()
        .arg("test")
        .arg(root.join("scenario.xml"))
        .arg("--report")
        .arg(&report)
        .env("PHOXAL_STATE_DIR", &state)
        .env("PHOXAL_BUILD_CACHE", root.join("cache"))
        .env("PHOXAL_LINUX_VM_IMAGE", root.join("unavailable-runtime"))
        .env_remove("PHOXAL_LINUX_VM_BUILD_IMAGE")
        .env_remove("PHOXAL_LINUX_VM_LAUNCHER")
        .output()
        .unwrap();
    assert!(!output.status.success());
    let progress = String::from_utf8_lossy(&output.stderr);
    assert!(progress.starts_with("Checking Scenario inputs…\n"));
    assert!(progress.contains("Writing Scenario report…"));
    assert!(!progress.contains("Downloading"));
    assert!(!progress.contains('\x1b'));
    let report: serde_json::Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
    let [case] = report["results"].as_array().unwrap().as_slice() else {
        panic!("expected one rejected test case: {report}");
    };
    assert_eq!(case["status"], "PreparationFailed");
    let detail = case["detail"].as_str().unwrap();
    assert!(
        detail.contains("Scenario manifest unavailable at tests/settle/Cargo.toml"),
        "{detail}"
    );
    assert!(!state.join("linux-vm").exists());
}

fn light_strip() -> PathBuf {
    crate::test_data::path("examples/getting-started/light-strip")
}

fn custom_light_driver() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/fixtures/workbench/light-strip-custom/driver")
}

fn copy_fixture(source: &Path, destination: &Path, files: &[&str]) {
    for file in files {
        let destination = destination.join(file);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::copy(source.join(file), destination).unwrap();
    }
}

fn write_behavior(directory: &Path, name: &str, entry: &str) {
    let uid = phoxal::model::identity::DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes())
        .unwrap();
    fs::write(
        directory.join("behavior.xml"),
        format!(
            r#"<behavior schema="1" uid="{uid}" version="0.1.0" name="{name}" entry="{entry}"/>"#
        ),
    )
    .unwrap();
}

fn example() -> PathBuf {
    crate::test_data::path("examples/getting-started/scenario-basics/scenario.xml")
}

fn copy_settle_example(fixture: &Path) {
    let example = example();
    let source = example.parent().unwrap();
    for name in [
        "scenario.xml",
        "scene.xml",
        "environment.scene.xml",
        "system.xml",
        "components/cube/component.xml",
        "tests/settle/Cargo.toml",
        "tests/settle/src/lib.rs",
    ] {
        let destination = fixture.join(name);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::copy(source.join(name), destination).unwrap();
    }
}

#[test]
fn studio_help_lists_workbench_paths_and_cli_commands() {
    let output = cli().arg("--help").output().unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("[ROOT]"));
    for command in ["library", "project", "validate", "check", "run", "test"] {
        assert!(
            help.lines()
                .any(|line| line.trim_start().starts_with(&format!("{command} "))),
            "{help}"
        );
    }
}

#[test]
fn source_build_requires_an_installed_or_bundled_library() {
    let scratch = tempfile::tempdir().unwrap();
    let output = cli()
        .args(["library", "search"])
        .env("PHOXAL_LIBRARY_CACHE", scratch.path())
        .output()
        .unwrap();
    assert!(!output.status.success());
    let diagnostics = String::from_utf8_lossy(&output.stderr);
    assert!(
        diagnostics.contains("phoxal-studio library fetch"),
        "{diagnostics}"
    );
}

#[test]
#[ignore = "requires the managed Linux builder"]
fn system_ports_lists_unconnected_rust_endpoints_before_host_selection() {
    let directory = tempfile::tempdir().unwrap();
    let project = directory.path().join("project");
    let repo = crate::test_data::path("");
    copy_fixture(
        &repo.join("examples/getting-started/button-indicator"),
        &project,
        &[
            "system.xml",
            "component/component.xml",
            "component/driver/Cargo.toml",
            "component/driver/src/lib.rs",
            "component/driver/hardware/Cargo.toml",
            "component/driver/hardware/src/lib.rs",
            "behaviors/indicator/behavior.xml",
            "behaviors/indicator/Cargo.toml",
            "behaviors/indicator/src/lib.rs",
        ],
    );
    fs::write(
        project.join("project.xml"),
        r#"<project schema="1" uid="uid://ketrr25qtfjsferqku6zegdtha" name="Port inspection" entry="system.xml">
  <definition path="system.xml"/>
  <definition path="component/component.xml"/>
  <definition path="behaviors/indicator/behavior.xml"/>
</project>"#,
    )
    .unwrap();
    let system = project.join("system.xml");
    let source = fs::read_to_string(&system).unwrap();
    let draft = source
        .lines()
        .filter(|line| !line.contains("<connection ") && !line.contains("<host "))
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&system, &draft).unwrap();
    let sdk = serde_json::to_string(&sdk_source()).unwrap();
    for manifest in [
        "component/driver/Cargo.toml",
        "behaviors/indicator/Cargo.toml",
    ] {
        let manifest = project.join(manifest);
        let source = fs::read_to_string(&manifest).unwrap();
        fs::write(
            manifest,
            source.replace(
                r#"version = "=1.0.0-alpha.1", default-features"#,
                &format!("path = {sdk}, default-features"),
            ),
        )
        .unwrap();
    }
    let inspect = || {
        cli()
            .args(["system", "ports"])
            .current_dir(&project)
            .env("PHOXAL_BUILD_CACHE", directory.path().join("cache"))
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap()
    };
    let output = inspect();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["source"], "saved");
    assert_eq!(report["document_revision"].as_str().unwrap().len(), 64);
    let ports = report["ports"].as_array().unwrap();
    assert_eq!(ports.len(), 4);
    for (path, direction, kind) in [
        ("controls.button.pressed", "output", "state"),
        ("controls.light.set", "input", "command"),
        ("indicator.button.pressed", "input", "state"),
        ("indicator.light.set", "output", "command"),
    ] {
        let port = ports.iter().find(|port| port["path"] == path).unwrap();
        assert_eq!(port["direction"], direction);
        assert_eq!(port["kind"], kind);
        assert_eq!(port["public"], true);
        assert_eq!(port["simulation"], true);
        assert!(!port["payload"].as_str().unwrap().is_empty());
    }

    let code = project.join("behaviors/indicator/src/lib.rs");
    let program = fs::read_to_string(&code).unwrap();
    fs::write(
        &code,
        format!("{program}\ncompile_error!(\"deliberately invalid port program\");"),
    )
    .unwrap();
    let rejected = inspect();
    assert!(!rejected.status.success());
    assert!(rejected.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("deliberately invalid port program")
    );
    assert_eq!(fs::read_to_string(&system).unwrap(), draft);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn system_contract_checks_reject_a_runtime_only_override_before_workstation_cargo() {
    use std::os::unix::fs::PermissionsExt as _;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    copy_system_contract_fixture(root);
    let tools = root.join("tools");
    fs::create_dir(&tools).unwrap();
    let called = root.join("workstation-cargo-invoked");
    let cargo = tools.join("cargo");
    fs::write(
        &cargo,
        "#!/bin/sh\n: > \"$PHOXAL_TEST_CARGO_LOG\"\nexit 1\n",
    )
    .unwrap();
    fs::set_permissions(cargo, fs::Permissions::from_mode(0o700)).unwrap();
    for (action, path) in [
        (&["check"][..], root.join("system.xml")),
        (&["system", "ports"][..], root.join("project.xml")),
    ] {
        let output = cli()
            .args(action)
            .arg(path)
            .env("PHOXAL_STATE_DIR", root.join("state"))
            .env("PHOXAL_BUILD_CACHE", root.join("cache"))
            .env("PHOXAL_LINUX_VM_IMAGE", root.join("runtime-only"))
            .env_remove("PHOXAL_LINUX_VM_BUILD_IMAGE")
            .env_remove("PHOXAL_LINUX_VM_LAUNCHER")
            .env("PHOXAL_TEST_CARGO_LOG", &called)
            .env("PATH", &tools)
            .output()
            .unwrap();
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && error.contains("The managed build environment is missing"),
            "{action:?}: {error}"
        );
        assert!(output.stdout.is_empty(), "{action:?}");
    }
    assert!(!called.exists());
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
#[ignore = "requires the managed Linux builder"]
fn system_contract_checks_keep_workstation_inputs_outside_the_guest() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let outside = root.join("workstation-only.txt");
    fs::write(&outside, "harmless contract check fixture").unwrap();
    let project = root.join("project");
    copy_system_contract_fixture(&project);
    fs::write(project.join("behaviors/blinker/build.rs"), format!(r#"
fn main() {{
    assert!(cfg!(target_os = "linux"));
    assert!(std::env::var_os("PHOXAL_TEST_WORKSTATION_MARKER").is_none());
    assert!(!std::path::Path::new({outside:?}).exists());
    assert!(std::fs::read_dir("/sys/class/net").unwrap().all(|entry| entry.unwrap().file_name() == "lo"));
    println!("cargo:warning=Offline managed System check passed");
}}
"#)).unwrap();
    let run = |action: &[&str], path: &str| {
        let output = cli()
            .args(action)
            .arg(project.join(path))
            .env("PHOXAL_BUILD_CACHE", root.join("cache"))
            .env("PHOXAL_TEST_WORKSTATION_MARKER", "harmless")
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{action:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    assert!(
        String::from_utf8_lossy(&run(&["check"], "system.xml").stderr)
            .contains("Offline managed System check passed")
    );
    let in_guest = run(&["system", "ports"], "project.xml");
    let report: serde_json::Value = serde_json::from_slice(&in_guest.stdout).unwrap();
    let ports = report["ports"].as_array().unwrap();
    assert!(ports.iter().any(|port| port["path"] == "blinker.light.set"));
    assert!(
        ports
            .iter()
            .any(|port| port["path"] == "emitters.light.set")
    );
    assert!(!project.join("behaviors/blinker/Cargo.lock").exists());
    assert!(!project.join("behaviors/blinker/target").exists());
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn copy_system_contract_fixture(directory: &Path) {
    copy_vm_blinker(directory);
    fs::write(directory.join("project.xml"), r#"<project schema="1" uid="uid://ketrr25qtfjsferqku6zegdtha" name="Managed System check" entry="system.xml">
  <definition path="system.xml"/>
  <definition path="emitter/component.xml"/>
  <definition path="behaviors/blinker/behavior.xml"/>
</project>"#).unwrap();
}

#[test]
fn a_project_resolves_all_library_dependencies_from_one_snapshot() {
    let scratch = tempfile::tempdir().unwrap();
    let repo = scratch.path().join("library");
    let cache = scratch.path().join("cache");
    let project = scratch.path().join("project");
    fs::create_dir_all(repo.join("components/part")).unwrap();
    fs::create_dir(&project).unwrap();
    let git = |args: &[&str]| {
        let result = Command::new("git")
            .current_dir(&repo)
            .args([
                "-c",
                "user.name=Library Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "tag.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "--quiet"]);
    let part = repo.join("components/part/component.xml");
    let uid = "uid://5xznrh2synb5jnc4vguhojdpha";
    let definition = |version: &str| {
        format!(
            r#"<component schema="1" uid="{uid}" version="{version}" name="Library part">
      <solid id="body" geometry="box" size="0.1 0.1 0.1"/>
      <primary body="body"/>
    </component>"#
        )
    };
    fs::write(&part, definition("1.0.0")).unwrap();
    git(&["add", "."]);
    git(&["commit", "--quiet", "-m", "First Library release"]);
    let old = git(&["rev-parse", "HEAD"]);
    git(&["tag", "-a", "v1.0.0", "-m", "First release"]);
    fs::write(&part, definition("2.0.0")).unwrap();
    git(&["commit", "-qam", "Second Library release"]);
    let latest = git(&["rev-parse", "HEAD"]);
    git(&["tag", "v2.0.0"]);

    let command = || {
        let mut command = cli();
        command.env("PHOXAL_LIBRARY_CACHE", &cache);
        command
    };
    let fetch = |args: &[&str]| {
        command()
            .env(
                "PHOXAL_LIBRARY_CACHE",
                scratch.path().join("individual-release-cache"),
            )
            .args(["library", "fetch", "--repository"])
            .arg(&repo)
            .args(args)
            .output()
            .unwrap()
    };
    let decode = |result: std::process::Output| {
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&result.stdout).unwrap()
    };
    let browse = |args: &[&str]| command().arg("library").args(args).output().unwrap();
    let release = decode(fetch(&[]));
    assert_eq!(release["release"], "v2.0.0");
    assert_eq!(release["commit"], latest);
    let rejected = fetch(&["--tag", "v1.0.0", "--commit", &latest]);
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("Expected"));
    fs::write(&part, definition("3.0.0")).unwrap();
    git(&["commit", "-qam", "Unpinned Library release"]);
    git(&["tag", "v3.0.0"]);

    fs::write(
        project.join("scene.xml"),
        r#"<scene schema="1" uid="uid://bgsdl2qykjd5zloxlzuy2ag7eu" version="0.1.0">
      <include id="first" ownership="library" dependency="part"/>
      <include id="second" ownership="library" dependency="part" position="2 0 0"/>
    </scene>"#,
    )
    .unwrap();
    let manifest = project.join("project.xml");
    fs::write(&manifest, format!(r#"<project schema="1" uid="uid://swfa4qrzdd5hnxjtzmi4tgcpum" name="Tagged Library Project" entry="scene.xml">
      <definition path="scene.xml"/>
      <library release="v2.0.0" commit="{latest}">
        <dependency id="part" uid="{uid}"/>
      </library>
    </project>"#)).unwrap();
    let validate = || {
        command()
            .args(["project", "validate"])
            .arg(&manifest)
            .output()
            .unwrap()
    };
    let missing = validate();
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("Library v2.0.0"));
    let original = fs::read_to_string(&manifest).unwrap();
    let fetch_project = |repository: &Path| {
        let mut fetch = command();
        fetch
            .args(["project", "fetch"])
            .arg(&manifest)
            .arg("--repository")
            .arg(repository)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        fetch
    };
    let first = fetch_project(&repo).spawn().unwrap();
    let second = fetch_project(&repo).spawn().unwrap();
    let installed = decode(first.wait_with_output().unwrap());
    assert_eq!(decode(second.wait_with_output().unwrap()), installed);
    assert_eq!(installed["dependencies"], 1);
    assert_eq!(installed["library"]["commit"], latest);
    assert!(!cache.join("v1.0.0").exists());
    assert!(!cache.join("v3.0.0").exists());
    assert_eq!(fs::read_to_string(&manifest).unwrap(), original);
    let offline = scratch.path().join("unavailable-library");
    assert_eq!(decode(fetch_project(&offline).output().unwrap()), installed);
    let found = decode(browse(&["search", "LIBRARY PaRT", "--kind", "component"]));
    assert_eq!(found["catalog"]["release"], "v2.0.0");
    assert_eq!(found["catalog"]["commit"], latest);
    let definitions = found["definitions"].as_array().unwrap();
    assert_eq!(definitions.len(), 1);
    assert_eq!(definitions[0]["version"], "2.0.0");
    assert_eq!(definitions[0]["path"], "components/part/component.xml");
    let inspected = decode(browse(&["inspect", uid, "2.0.0"]));
    assert_eq!(inspected["definition"], definitions[0]);
    assert_eq!(inspected["catalog"], found["catalog"]);
    assert!(
        decode(browse(&["search", "--kind", "system"]))["definitions"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let older = decode(
        command()
            .args([
                "library",
                "fetch",
                "--tag",
                "v1.0.0",
                "--commit",
                &old,
                "--repository",
            ])
            .arg(&repo)
            .output()
            .unwrap(),
    );
    let pinned = decode(browse(&[
        "inspect", uid, "1.0.0", "--tag", "v1.0.0", "--commit", &old,
    ]));
    assert_eq!(pinned["catalog"]["commit"], old);
    let missing = browse(&["inspect", uid, "1.0.0"]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("no definition"));
    assert_eq!(older["commit"], old);
    let source = Path::new(older["source"].as_str().unwrap());
    assert_eq!(
        fs::read_to_string(source.join("components/part/component.xml")).unwrap(),
        definition("1.0.0")
    );
    assert!(!source.join(".git").exists());
    let absent = "uid://bgsdl2qykjd5zloxlzuy2ag7eu";
    let invalid = original.replace(uid, absent);
    fs::write(&manifest, &invalid).unwrap();
    let mismatched = fetch_project(&offline).output().unwrap();
    assert!(!mismatched.status.success());
    let error = String::from_utf8_lossy(&mismatched.stderr);
    assert!(error.contains("part") && error.contains(absent), "{error}");
    assert_eq!(fs::read_to_string(&manifest).unwrap(), invalid);
    let duplicate = original.replace(
        "</project>",
        &format!("<library release=\"v1.0.0\" commit=\"{old}\"/></project>"),
    );
    fs::write(&manifest, duplicate).unwrap();
    let rejected = validate();
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("at most one Library snapshot"));
    fs::write(&manifest, &original).unwrap();
    let resolved = decode(validate());
    assert_eq!(
        resolved["library"]["dependencies"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let run = decode(
        command()
            .arg("run")
            .arg(&manifest)
            .args(["--steps", "2"])
            .output()
            .unwrap(),
    );
    let bodies = run["bodies"].as_array().unwrap();
    assert_eq!(bodies.len(), 2);
    assert_eq!(bodies[0]["occurrence"], "first/body");
    assert_eq!(bodies[1]["occurrence"], "second/body");
    let swapped = original.replace("v2.0.0", "v1.0.0").replace(&latest, &old);
    fs::write(&manifest, swapped).unwrap();
    let updated = decode(
        command()
            .arg("run")
            .arg(&manifest)
            .args(["--steps", "2"])
            .output()
            .unwrap(),
    );
    assert_ne!(run["configuration"], updated["configuration"]);
    fs::write(&manifest, &original).unwrap();

    // A moved tag is a separate cached revision, even while earlier Projects pin it.
    git(&["tag", "-f", "v2.0.0"]);
    let moved = decode(
        command()
            .args(["library", "fetch", "--tag", "v2.0.0", "--repository"])
            .arg(&repo)
            .output()
            .unwrap(),
    );
    assert_ne!(moved["commit"], latest);
    let ambiguous = browse(&["search"]);
    assert!(!ambiguous.status.success());
    assert!(String::from_utf8_lossy(&ambiguous.stderr).contains("multiple installed commits"));
    let exact = decode(browse(&[
        "inspect", uid, "2.0.0", "--tag", "v2.0.0", "--commit", &latest,
    ]));
    assert_eq!(exact, inspected);
    assert_eq!(decode(fetch_project(&offline).output().unwrap()), installed);
}

#[test]
fn project_index_opens_its_default_and_validates_every_owned_definition() {
    let temporary = tempfile::tempdir().unwrap();
    let project = temporary.path();
    let manifest = project.join("project.xml");
    let first = project.join("scene.xml");
    let second = project.join("other.scene.xml");
    let source = r#"<project schema="1" uid="uid://swfa4qrzdd5hnxjtzmi4tgcpum" name="Smoke project" entry="scene.xml">
        <definition path="scene.xml"/>
        <definition path="other.scene.xml"/>
    </project>"#;
    fs::write(&manifest, source).unwrap();
    fs::write(&first, r#"<scene schema="1" uid="uid://bgsdl2qykjd5zloxlzuy2ag7eu" version="1.2.3" name="Default scene"/>"#).unwrap();
    fs::write(&second, r#"<scene schema="1" uid="uid://bgsdl2qykjd5zloxlzuy2ag7eu" version="2.1.0" name="Other revision"/>"#).unwrap();
    let validate = || {
        cli()
            .args(["project", "validate"])
            .arg(&manifest)
            .output()
            .unwrap()
    };
    let result = validate();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let output: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(
        output["entry"],
        first.canonicalize().unwrap().to_str().unwrap()
    );
    assert_eq!(output.get("system"), Some(&serde_json::Value::Null));
    assert_eq!(output["definitions"][0]["version"], "1.2.3");
    assert_eq!(output["definitions"][1]["version"], "2.1.0");

    let direct = cli().arg("validate").arg(project).output().unwrap();
    assert!(
        direct.status.success(),
        "{}",
        String::from_utf8_lossy(&direct.stderr)
    );

    let invalid = fs::read_to_string(&second).unwrap().replace("2.1.0", "1.2");
    fs::write(&second, invalid).unwrap();
    let rejected = validate();
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("semantic definition version"));

    fs::write(
        &manifest,
        source.replace("other.scene.xml", "../other.scene.xml"),
    )
    .unwrap();
    let rejected = validate();
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("Project-owned XML definition path")
    );
}

#[test]
fn system_bom_preserves_procurement_and_materials_in_json_and_csv() {
    let temp = tempfile::tempdir().unwrap();
    for (name, contents) in [
        (
            "project.xml",
            r#"<project schema="1" uid="uid://swfa4qrzdd5hnxjtzmi4tgcpum" name="BOM review" entry="system.xml">
          <definition path="system.xml"/><definition path="bracket.xml"/><definition path="stock.xml"/>
        </project>"#,
        ),
        (
            "system.xml",
            r#"<system schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Mounting System">
          <include id="left" path="bracket.xml" ownership="owned"/>
          <include id="right" path="bracket.xml" ownership="owned" position="1 0 0"/>
          <include id="stock" path="stock.xml" ownership="owned" position="2 0 0"/>
        </system>"#,
        ),
        (
            "bracket.xml",
            r#"<component schema="1" uid="uid://aibaeaqcaibaeaqcaibaeaqcai" name="Bracket, &quot;left/right&quot;">
          <procurement kind="manufactured" material="PLA"/>
          <physical_material id="aluminum" name="Aluminum" density="2700" friction="0.5" provenance="Model only"/>
          <solid id="body" geometry="box" size="0.2 0.1 0.01" physical_material="aluminum"/>
          <solid id="insert" geometry="box" size="0.02 0.02 0.01" position="0 0 0.02"/>
          <joint id="insert_mount" kind="fixed" a="body" b="insert" frame_a="0 0 0.02"/>
          <primary body="body"/>
        </component>"#,
        ),
        (
            "stock.xml",
            r#"<component schema="1" uid="uid://ambqgaydambqgaydambqgaydam" name="Stock blank">
          <solid id="body" geometry="box" size="0.01 0.01 0.01"/>
        </component>"#,
        ),
    ] {
        fs::write(temp.path().join(name), contents).unwrap();
    }

    let run = |format| {
        let output = cli()
            .args(["system", "bom", "--format", format])
            .arg(temp.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    };
    let json: serde_json::Value = serde_json::from_slice(&run("json")).unwrap();
    let rows = json["items"].as_array().unwrap();
    let bracket = &rows[0];
    assert_eq!(bracket["quantity"], 2);
    assert_eq!(bracket["occurrences"], serde_json::json!(["left", "right"]));
    assert_eq!(bracket["procurement"]["material"], "PLA");
    assert_eq!(bracket["modeled_materials"][0]["provenance"], "Model only");
    assert_eq!(bracket["uses_default_material"], true);
    assert!(bracket["modeled_material"].is_null());
    assert_eq!(rows[1]["procurement"]["kind"], "unspecified");

    let csv = String::from_utf8(run("csv")).unwrap();
    assert!(csv.contains("\"Bracket, \"\"left/right\"\"\",\"2\",\"left\nright\",\"manufactured\""));
    assert!(csv.contains(",\"PLA\",\"Aluminum\",\"true\"\r\n"));
    assert!(csv.contains("\"Stock blank\",\"1\",\"stock\",\"unspecified\""));
}

#[test]
fn project_system_is_independent_of_the_startup_entry_and_must_be_unique_at_root() {
    let directory = tempfile::tempdir().unwrap();
    let project = directory.path();
    let manifest = project.join("project.xml");
    let scene = project.join("scene.xml");
    let local_system = project.join("system.xml");
    fs::write(
        &scene,
        r#"<scene schema="1" uid="uid://bgsdl2qykjd5zloxlzuy2ag7eu"/>"#,
    )
    .unwrap();
    fs::write(
        &local_system,
        r#"<system schema="1" uid="uid://5xznrh2synb5jnc4vguhojdpha"/>"#,
    )
    .unwrap();
    fs::create_dir(project.join("nested")).unwrap();
    fs::write(
        project.join("nested/definition.xml"),
        r#"<system schema="1" uid="uid://dsvbk5ihrbhklkbnzh6kwi6vbe"/>"#,
    )
    .unwrap();
    let inspect = |systems: &str| {
        fs::write(
            &manifest,
            format!(
                r#"<project schema="1" uid="uid://swfa4qrzdd5hnxjtzmi4tgcpum" name="Smoke project" entry="scene.xml">
                    <definition path="scene.xml"/>{systems}
                </project>"#,
            ),
        )
        .unwrap();
        cli()
            .args(["project", "inspect"])
            .arg(&manifest)
            .output()
            .unwrap()
    };
    let local = r#"<definition path="system.xml"/>"#;
    let nested = r#"<definition path="nested/definition.xml"/>"#;

    let result = inspect(local);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let output: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(
        output["entry"],
        scene.canonicalize().unwrap().to_str().unwrap()
    );
    assert_eq!(
        output["system"],
        local_system.canonicalize().unwrap().to_str().unwrap()
    );

    let misplaced = inspect(nested);
    assert!(!misplaced.status.success());
    assert!(String::from_utf8_lossy(&misplaced.stderr).contains("root system.xml"));

    let duplicate = inspect(&format!("{local}{nested}"));
    assert!(!duplicate.status.success());
    assert!(String::from_utf8_lossy(&duplicate.stderr).contains("at most one System"));

    assert!(inspect(local).status.success());
    fs::write(
        &scene,
        r#"<scene schema="1" uid="uid://bgsdl2qykjd5zloxlzuy2ag7eu">
          <include id="root" ownership="owned" path="system.xml"/>
          <include id="second" ownership="owned" path="nested/definition.xml"/>
        </scene>"#,
    )
    .unwrap();
    let unlisted = cli().arg("validate").arg(&scene).output().unwrap();
    assert!(!unlisted.status.success());
    let diagnostic = String::from_utf8_lossy(&unlisted.stderr);
    assert!(
        diagnostic.contains("its declared root system.xml"),
        "{diagnostic}"
    );
}

#[cfg(unix)]
#[test]
fn studio_discovery_without_a_running_editor_returns_an_empty_list() {
    let directory = tempfile::tempdir().unwrap();
    let command = || {
        let mut command = cli();
        command.env("PHOXAL_STATE_DIR", directory.path().join("studio-state"));
        command
    };
    let output = command().args(["studio", "list"]).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        serde_json::json!([])
    );
    let missing = command()
        .args(["studio", "inspect"])
        .current_dir(directory.path())
        .output()
        .unwrap();
    assert!(!missing.status.success());
    assert!(missing.stdout.is_empty());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("No open Studio session"));
}

#[cfg(unix)]
#[test]
fn live_run_controls_require_an_open_session_and_a_state_revision() {
    let directory = tempfile::tempdir().unwrap();
    copy_fixture(
        example().parent().unwrap(),
        directory.path(),
        &["scene.xml"],
    );
    let command = || {
        let mut command = cli();
        command
            .env("PHOXAL_STATE_DIR", directory.path().join("studio-state"))
            .current_dir(directory.path())
            .args(["studio", "run"]);
        command
    };
    let result = command().arg("inspect").output().unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("No open Studio session"));

    let result = command().arg("start").output().unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("--if-state"));

    let image = directory.path().join("camera.png");
    let result = command()
        .args(["camera", "capture", "--sensor", "rover/rgb", "--output"])
        .arg(&image)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("No open Studio session"));
    assert!(!image.exists());
}

#[cfg(unix)]
#[test]
fn scene_physics_edit_keeps_other_environment_settings() {
    let directory = tempfile::tempdir().unwrap();
    let command = || {
        let mut command = cli();
        command.env("PHOXAL_STATE_DIR", directory.path().join("studio-state"));
        command
    };
    let project = directory.path().join("project");
    let create = command()
        .args([
            "project",
            "create",
            "--name",
            "Solver comparison",
            "--destination",
        ])
        .arg(&project)
        .output()
        .unwrap();
    assert!(
        create.status.success(),
        "{}",
        String::from_utf8_lossy(&create.stderr)
    );
    let create = command()
        .args(["project", "create-scenario", "--name", "Physics bench"])
        .arg(&project)
        .output()
        .unwrap();
    assert!(
        create.status.success(),
        "{}",
        String::from_utf8_lossy(&create.stderr)
    );
    let scenario = project.join("scenarios/physics-bench/scenario.xml");
    let scene = scenario.with_file_name("world.scene.xml");
    let manifest = project.join("project.xml");
    let saved_manifest = fs::read(&manifest).unwrap();
    let saved_scenario = fs::read(&scenario).unwrap();
    let generated = fs::read_to_string(&scene).unwrap();
    let environment = generated
        .lines()
        .find(|line| line.trim_start().starts_with("<environment "))
        .unwrap();
    let original = generated.replace(environment, r#"<environment gravity="0 0 -7.5" step_ns="2000000" seed="37" ground="false" sun_lux="15000"/>"#);
    fs::write(&scene, &original).unwrap();
    let inspect = || {
        let output = command()
            .args(["studio", "inspect", "--project"])
            .arg(&scene)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let before = inspect();
    let revision = before["document_revision"].as_str().unwrap();
    let input = directory.path().join("edit.json");
    let edit = |solver, step_ns, dry_run: bool| {
        fs::write(
            &input,
            serde_json::json!({"edits": [
                {"op": "set_scene_physics", "solver": solver, "step_ns": step_ns}
            ]})
            .to_string(),
        )
        .unwrap();
        let mut command = command();
        command
            .args(["studio", "edit", "--if-revision", revision, "--input"])
            .arg(&input)
            .arg("--project")
            .arg(&scene);
        if dry_run {
            command.arg("--dry-run");
        }
        command.output().unwrap()
    };

    let rejected = edit("high", 99_999, false);
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("physics step must lie"));
    assert_eq!(fs::read_to_string(&scene).unwrap(), original);

    let preview = edit("high", 1_000_000, true);
    assert!(
        preview.status.success(),
        "{}",
        String::from_utf8_lossy(&preview.stderr)
    );
    assert_eq!(fs::read_to_string(&scene).unwrap(), original);
    let preview: serde_json::Value = serde_json::from_slice(&preview.stdout).unwrap();
    let applied = edit("high", 1_000_000, false);
    assert!(
        applied.status.success(),
        "{}",
        String::from_utf8_lossy(&applied.stderr)
    );
    assert_eq!(
        preview["preview"]["candidate_revision"],
        inspect()["document_revision"]
    );
    let saved = fs::read_to_string(&scene).unwrap();
    for attribute in [
        r#"solver="high""#,
        r#"step_ns="1000000""#,
        r#"gravity="0 0 -7.5""#,
        r#"seed="37""#,
        r#"ground="false""#,
        r#"sun_lux="15000""#,
    ] {
        assert!(saved.contains(attribute), "Missing {attribute} in {saved}");
    }
    assert_eq!(fs::read(manifest).unwrap(), saved_manifest);
    assert_eq!(fs::read(scenario).unwrap(), saved_scenario);
}

#[cfg(unix)]
#[test]
fn studio_edits_save_closed_documents_and_serialize_competing_clients() {
    let directory = tempfile::tempdir().unwrap();
    let scene = directory.path().join("scene.xml");
    copy_fixture(
        example().parent().unwrap(),
        directory.path(),
        &["scene.xml", "system.xml", "components/cube/component.xml"],
    );
    let scene_source = fs::read_to_string(&scene).unwrap();
    let anchor = r#"<anchor endpoint="primary" position="0.03 0 0"/>"#;
    let fixture = format!(
        r#"<include id="fixed" ownership="owned" path="system.xml" position="1 0 0.6" placement="fixed">{anchor}</include>"#
    );
    fs::write(
        &scene,
        scene_source.replace("</scene>", &format!("{fixture}</scene>")),
    )
    .unwrap();
    fs::write(
        directory.path().join("project.xml"),
        r#"<project schema="1" uid="uid://swfa4qrzdd5hnxjtzmi4tgcpum" name="Edit smoke project" entry="scene.xml">
  <definition path="scene.xml"/>
  <definition path="system.xml"/>
</project>"#,
    )
    .unwrap();
    let source = fs::read(&scene).unwrap();
    let journal = directory.path().join(".phoxal-save-journal");
    let input = directory.path().join("edits.json");
    let command = || {
        let mut cmd = cli();
        cmd.env("PHOXAL_STATE_DIR", directory.path().join("studio-state"));
        cmd
    };
    let inspect = || {
        let output = command()
            .args(["studio", "inspect", "--project"])
            .arg(&scene)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let run = |revision: &str| {
        command()
            .args(["studio", "edit", "--if-revision", revision, "--input"])
            .arg(&input)
            .arg("--project")
            .arg(&scene)
            .output()
            .unwrap()
    };
    let invalid = run("not-a-revision");
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("document_revision"));
    let before = inspect();
    assert_eq!(before["source"], "saved");
    let nested = directory.path().join("assets");
    fs::create_dir(&nested).unwrap();
    let from_nested = command()
        .args(["studio", "inspect"])
        .current_dir(nested)
        .output()
        .unwrap();
    assert!(
        from_nested.status.success(),
        "{}",
        String::from_utf8_lossy(&from_nested.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&from_nested.stdout).unwrap(),
        before
    );
    let revision = before["document_revision"].as_str().unwrap();
    let edit = |w| {
        serde_json::json!({"edits": [
            {"op":"rename_definition","name":"Changed"},
            {"op":"move_scene_occurrence","id":"cube","position_m":[0.2,0.3,0.8],"rotation_xyzw":[0,0,0,w]},
            {"op":"move_scene_occurrence","id":"fixed","position_m":[1.4,-0.3,0.8],"rotation_xyzw":[0,0,1,0]}
        ]})
    };
    fs::write(&input, edit(2).to_string()).unwrap();
    let rejected = run(revision);
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("expected unit quaternion"));
    assert_eq!(fs::read(&scene).unwrap(), source);
    assert!(!journal.exists());

    fs::write(&input, edit(1).to_string()).unwrap();
    let (first, second) = std::thread::scope(|scope| {
        let first = scope.spawn(|| run(revision));
        let second = run(revision);
        (first.join().unwrap(), second)
    });
    assert_ne!(
        first.status.success(),
        second.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let accepted = if first.status.success() {
        first
    } else {
        second
    };
    let result: serde_json::Value = serde_json::from_slice(&accepted.stdout).unwrap();
    let after = inspect();
    assert_eq!(result["changed"], true);
    assert_eq!(result["document"], after);
    assert_ne!(before["document_revision"], after["document_revision"]);
    let saved = fs::read_to_string(&scene).unwrap();
    assert!(saved.contains(r#"name="Changed""#) && saved.contains(r#"position="0.2 0.3 0.8""#));
    assert!(saved.contains(anchor));
    let simulation = command()
        .args(["run", "--steps", "100"])
        .arg(&scene)
        .output()
        .unwrap();
    assert!(
        simulation.status.success(),
        "{}",
        String::from_utf8_lossy(&simulation.stderr)
    );
    let simulation: serde_json::Value = serde_json::from_slice(&simulation.stdout).unwrap();
    let bodies = simulation["bodies"].as_array().unwrap();
    let body = |prefix: &str| {
        bodies
            .iter()
            .find(|body| body["occurrence"].as_str().unwrap().starts_with(prefix))
            .unwrap()
    };
    assert_eq!(
        body("fixed/")["position_m"],
        serde_json::json!([1.4, -0.3, 0.8])
    );
    assert_eq!(
        body("fixed/")["rotation_xyzw"],
        serde_json::json!([0., 0., 1., 0.])
    );
    assert!(body("cube/")["position_m"][2].as_f64().unwrap() < 0.7);
    let stale = run(revision);
    assert!(!stale.status.success());
    assert!(String::from_utf8_lossy(&stale.stderr).contains("revision_conflict"));
    assert!(!journal.exists());

    let revision = after["document_revision"].as_str().unwrap();
    fs::write(
        &input,
        r#"{"edits":[{"op":"rename_definition","name":"Another name"}]}"#,
    )
    .unwrap();
    fs::create_dir(&journal).unwrap();
    let unfinished = run(revision);
    assert!(!unfinished.status.success());
    assert!(String::from_utf8_lossy(&unfinished.stderr).contains("active or unfinished save"));
    assert_eq!(fs::read_to_string(&scene).unwrap(), saved);
    fs::remove_dir(journal).unwrap();

    let support = directory.path().join(".phoxal");
    fs::create_dir(&support).unwrap();
    let entry = scene.canonicalize().unwrap();
    let owner = directory.path().join("project.xml").canonicalize().unwrap();
    let recovery = serde_json::json!({"entry": owner, "files": [
        {"path": entry, "source": saved.replace("Changed", "Recovered"), "baseline": saved, "drafts": []}
    ]}).to_string();
    let draft = support.join("project-recovery.json");
    fs::write(&draft, &recovery).unwrap();
    assert_eq!(inspect()["recovery_pending"], true);
    let pending = run(revision);
    assert!(!pending.status.success());
    assert!(String::from_utf8_lossy(&pending.stderr).contains("recovery draft"));
    assert_eq!(fs::read_to_string(draft).unwrap(), recovery);
    assert_eq!(fs::read_to_string(scene).unwrap(), saved);
}

#[cfg(unix)]
#[test]
fn viewport_capture_requires_a_live_session_and_a_new_png() {
    let directory = tempfile::tempdir().unwrap();
    let run = |filename: &Path, view: &[&str]| {
        cli()
            .args(["viewport", "capture", "--output"])
            .arg(filename)
            .args(view)
            .current_dir(directory.path())
            .env("PHOXAL_STATE_DIR", directory.path().join("studio-state"))
            .output()
            .unwrap()
    };
    let png = directory.path().join("capture.png");
    let unavailable = run(&png, &[]);
    assert!(!unavailable.status.success());
    assert!(String::from_utf8_lossy(&unavailable.stderr).contains("No open Studio session"));
    assert!(!png.exists());
    let independent = run(
        &png,
        &["--view", "isometric", "--target", "cube", "--isolate"],
    );
    assert!(!independent.status.success());
    assert!(String::from_utf8_lossy(&independent.stderr).contains("No open Studio session"));
    assert!(!png.exists());
    let missing_target = run(&png, &["--view", "top", "--isolate"]);
    assert!(!missing_target.status.success());
    assert!(String::from_utf8_lossy(&missing_target.stderr).contains("--target"));
    fs::write(&png, b"existing file").unwrap();
    let exists = run(&png, &["--view", "front"]);
    assert!(!exists.status.success());
    assert!(String::from_utf8_lossy(&exists.stderr).contains("already exists"));
    assert_eq!(fs::read(&png).unwrap(), b"existing file");
}

#[test]
#[ignore = "requires the managed Linux builder"]
fn driver_workspace_checks_use_original_selected_packages() {
    let directory = tempfile::tempdir().unwrap();
    let example = custom_light_driver();
    let driver = directory.path().join("driver");
    let files = [
        "Cargo.toml",
        "src/lib.rs",
        "hardware/Cargo.toml",
        "hardware/src/lib.rs",
        "simulation/Cargo.toml",
        "simulation/src/lib.rs",
    ];
    for file in files {
        let destination = driver.join(file);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::copy(example.join(file), destination).unwrap();
    }
    let manifest = driver.join("Cargo.toml");
    let hardware = driver.join("hardware/Cargo.toml");
    let original_hardware = fs::read_to_string(&hardware).unwrap();
    let unavailable = "phoxal-test-unavailable-hardware-dependency";
    fs::write(
        &hardware,
        format!("{original_hardware}\n{unavailable} = \"0.0.0\"\n"),
    )
    .unwrap();
    let check = |mode| {
        cli()
            .arg("check")
            .arg(&manifest)
            .args(["--driver-mode", mode])
            .env("CARGO_NET_OFFLINE", "true")
            .env("PHOXAL_SDK_ROOT", sdk_source())
            .env("PHOXAL_BUILD_CACHE", directory.path().join("cache"))
            .output()
            .unwrap()
    };

    for mode in ["api", "simulation", "simulation"] {
        let result = check(mode);
        assert!(
            result.status.success(),
            "{mode}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    let blocked_hardware = check("hardware");
    assert!(!blocked_hardware.status.success());
    assert!(String::from_utf8_lossy(&blocked_hardware.stderr).contains(unavailable));
    let unchanged = files
        .into_iter()
        .filter(|file| *file != "hardware/Cargo.toml");
    for file in unchanged {
        assert_eq!(
            fs::read(driver.join(file)).unwrap(),
            fs::read(example.join(file)).unwrap()
        );
    }
    assert!(!driver.join("Cargo.lock").exists());
    assert!(!driver.join("target").exists());

    fs::write(&hardware, original_hardware).unwrap();
    let hardware = check("hardware");
    assert!(
        hardware.status.success(),
        "{}",
        String::from_utf8_lossy(&hardware.stderr)
    );

    let original_simulation = driver.join("simulation/src/lib.rs");
    fs::write(
        &original_simulation,
        "compile_error!(\"simulation callback is invalid\");",
    )
    .unwrap();
    let broken_simulation = check("simulation");
    assert!(!broken_simulation.status.success());
    let diagnostics = String::from_utf8_lossy(&broken_simulation.stderr);
    assert!(
        diagnostics.contains("simulation callback is invalid"),
        "{diagnostics}"
    );
    let original_source = original_simulation.canonicalize().unwrap();
    assert!(
        diagnostics.contains(original_source.to_str().unwrap()),
        "{diagnostics}"
    );

    fs::remove_dir_all(driver.join("simulation")).unwrap();
    let hardware_only = fs::read_to_string(&manifest)
        .unwrap()
        .replace("[\"hardware\", \"simulation\"]", "[\"hardware\"]");
    fs::write(&manifest, hardware_only).unwrap();
    let default_simulation = check("simulation");
    assert!(
        default_simulation.status.success(),
        "{}",
        String::from_utf8_lossy(&default_simulation.stderr)
    );
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn driver_checks_reject_a_runtime_only_override_before_workstation_cargo() {
    use std::os::unix::fs::PermissionsExt as _;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    copy_mapped_driver_for_check(root);
    let tools = root.join("tools");
    fs::create_dir(&tools).unwrap();
    let called = root.join("workstation-cargo-invoked");
    let cargo = tools.join("cargo");
    fs::write(
        &cargo,
        "#!/bin/sh\n: > \"$PHOXAL_TEST_CARGO_LOG\"\nexit 1\n",
    )
    .unwrap();
    fs::set_permissions(cargo, fs::Permissions::from_mode(0o700)).unwrap();
    for source in ["component.xml", "driver/Cargo.toml"] {
        let output = cli()
            .arg("check")
            .arg(root.join(source))
            .env("PHOXAL_STATE_DIR", root.join("state"))
            .env("PHOXAL_BUILD_CACHE", root.join("cache"))
            .env("PHOXAL_LINUX_VM_IMAGE", root.join("runtime-only"))
            .env_remove("PHOXAL_LINUX_VM_BUILD_IMAGE")
            .env_remove("PHOXAL_LINUX_VM_LAUNCHER")
            .env("PHOXAL_TEST_CARGO_LOG", &called)
            .env("PATH", &tools)
            .output()
            .unwrap();
        assert!(!output.status.success());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            error.contains("The managed build environment is missing"),
            "{source}: {error}"
        );
        assert!(output.stdout.is_empty(), "{source}");
    }
    assert!(!called.exists());
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
#[ignore = "requires the managed Linux builder"]
fn managed_driver_checks_keep_workstation_inputs_outside_the_guest() {
    use std::{env, os::unix::fs::PermissionsExt as _};

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let workstation_only = root.join("workstation-only.txt");
    fs::write(&workstation_only, "harmless check fixture").unwrap();
    let tools = root.join("tools");
    fs::create_dir(&tools).unwrap();
    let cargo = tools.join("cargo");
    let cargo_on_host = root.join("cargo-on-host");
    fs::write(
        &cargo,
        "#!/bin/sh\n: > \"$PHOXAL_TEST_CARGO_PROBE\"\nexit 1\n",
    )
    .unwrap();
    fs::set_permissions(cargo, fs::Permissions::from_mode(0o700)).unwrap();
    let parent_path = env::var_os("PATH").unwrap();
    let path =
        env::join_paths(std::iter::once(tools).chain(env::split_paths(&parent_path))).unwrap();
    let package = root.join("component");
    copy_mapped_driver_for_check(&package);
    fs::write(package.join("driver/build.rs"), format!(r#"
fn main() {{
    assert!(cfg!(target_os = "linux"));
    assert!(std::env::var_os("PHOXAL_TEST_WORKSTATION_MARKER").is_none());
    assert!(!std::path::Path::new({workstation_only:?}).exists());
    assert!(std::fs::read_dir("/sys/class/net").unwrap().all(|entry| entry.unwrap().file_name() == "lo"));
    let dependencies = std::path::Path::new("/run/phoxal-build/dependencies");
    assert!(std::fs::read(dependencies.join("cargo-config.toml")).is_ok());
    assert!(std::fs::write(dependencies.join("write-probe"), b"probe").is_err());
    println!("cargo:warning=Offline managed check probe passed");
}}
"#)).unwrap();
    for source in ["component.xml", "driver/Cargo.toml"] {
        let output = cli()
            .arg("check")
            .arg(package.join(source))
            .env("PHOXAL_BUILD_CACHE", root.join("cache"))
            .env("PHOXAL_TEST_WORKSTATION_MARKER", "harmless")
            .env("PHOXAL_TEST_CARGO_PROBE", &cargo_on_host)
            .env("PATH", &path)
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap();
        let diagnostics = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{source}: {diagnostics}");
        assert!(
            diagnostics.contains("Offline managed check probe passed"),
            "{diagnostics}"
        );
        assert!(
            diagnostics.contains("Finished `dev` profile"),
            "{diagnostics}"
        );
    }
    assert!(!cargo_on_host.exists());
    let driver = package.join("driver");
    assert!(!driver.join("Cargo.lock").exists());
    assert!(!driver.join("target").exists());
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn copy_mapped_driver_for_check(destination: &Path) {
    copy_fixture(
        &light_strip().join("emitter"),
        destination,
        &[
            "component.xml",
            "driver/Cargo.toml",
            "driver/src/lib.rs",
            "driver/hardware/Cargo.toml",
            "driver/hardware/src/lib.rs",
        ],
    );
}

#[test]
fn validation_and_passive_steps_do_not_require_cargo() {
    let validated = cli()
        .arg("validate")
        .arg(example())
        .env("PATH", "")
        .output()
        .unwrap();
    assert!(
        validated.status.success(),
        "{}",
        String::from_utf8_lossy(&validated.stderr)
    );
    let stepped = cli()
        .arg("run")
        .arg(example())
        .args(["--steps", "300"])
        .env("PATH", "")
        .output()
        .unwrap();
    assert!(
        stepped.status.success(),
        "{}",
        String::from_utf8_lossy(&stepped.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&stepped.stdout).unwrap();
    assert_eq!(report["mode"], "passive");
    assert_eq!(report["tick"], 300);
    assert_eq!(report["time_ns"], 600_000_000);
    let bodies = report["bodies"].as_array().unwrap();
    assert_eq!(bodies.len(), 1);
    assert!(bodies[0]["contacts"].as_u64().unwrap() > 0);
    let lifted = cli()
        .arg("run")
        .arg(example())
        .args(["--steps", "1"])
        .env("PATH", "")
        .output()
        .unwrap();
    assert!(lifted.status.success(), "{lifted:?}");
    let lifted: serde_json::Value = serde_json::from_slice(&lifted.stdout).unwrap();
    assert_eq!(lifted["bodies"][0]["contacts"], 0);
    assert_eq!(lifted["bodies"][0]["predictive_contacts"], 0);
    assert!(
        !cli()
            .arg("run")
            .arg(example())
            .args(["--steps", "0"])
            .output()
            .unwrap()
            .status
            .success()
    );
}

#[test]
fn saved_components_and_systems_run_on_temporary_default_ground() {
    let directory = tempfile::tempdir().unwrap();
    let uid = |byte| phoxal::model::identity::DefinitionUid::from_bytes([byte; 16]).unwrap();
    let component = format!(
        r#"<component schema="1" uid="{}" name="Bench part">
  <solid id="body" geometry="box" size="0.2 0.2 0.2"/>
  <primary body="body"/>
</component>"#,
        uid(38)
    );
    let system = format!(
        r#"<system schema="1" uid="{}" name="Bench assembly">
  <include id="part" ownership="owned" path="component.xml"/>
  <primary child="part"/>
</system>"#,
        uid(37)
    );
    let empty = format!(r#"<system schema="1" uid="{}" name="Empty"/>"#, uid(39));
    fs::write(directory.path().join("component.xml"), &component).unwrap();
    fs::write(directory.path().join("system.xml"), &system).unwrap();
    fs::write(directory.path().join("empty.system.xml"), &empty).unwrap();
    let scratch = tempfile::tempdir().unwrap();
    for (kind, body) in [
        ("component", "subject/body"),
        ("system", "subject/part/body"),
    ] {
        let path = directory.path().join(format!("{kind}.xml"));
        let output = cli()
            .arg("run")
            .arg(&path)
            .args(["--steps", "2"])
            .env("TMPDIR", scratch.path())
            .env("PATH", "")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let progress = String::from_utf8_lossy(&output.stderr);
        assert!(progress.starts_with("Resolving the saved simulation source…\n"));
        assert!(progress.contains("Preparing the preview on Default ground…"));
        assert!(progress.contains("Running simulation for 2 steps…"));
        assert!(progress.ends_with("Collecting simulation results…\n"));
        assert!(!progress.contains('\x1b'));
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            report["preview"]["source"],
            path.canonicalize().unwrap().to_str().unwrap()
        );
        assert_eq!(report["preview"]["kind"], kind);
        assert_eq!(report["preview"]["environment"], "default_ground");
        assert_eq!(report["mode"], "passive");
        assert_eq!(report["status"], "finished");
        assert_eq!(report["tick"], 2);
        assert_eq!(report["bodies"][0]["occurrence"], body);
    }
    let rejected = cli()
        .arg("run")
        .arg(directory.path().join("empty.system.xml"))
        .args(["--steps", "2"])
        .env("TMPDIR", scratch.path())
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("Create or add a Component"));
    assert_eq!(fs::read_dir(scratch.path()).unwrap().count(), 0);
    assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 3);
    assert_eq!(
        fs::read_to_string(directory.path().join("component.xml")).unwrap(),
        component
    );
    assert_eq!(
        fs::read_to_string(directory.path().join("system.xml")).unwrap(),
        system
    );
    assert_eq!(
        fs::read_to_string(directory.path().join("empty.system.xml")).unwrap(),
        empty
    );
}

#[test]
fn saved_viewport_render_rejects_an_existing_output_before_loading_source() {
    let directory = tempfile::tempdir().unwrap();
    let output = directory.path().join("existing.png");
    fs::write(&output, b"leave this file intact").unwrap();
    let rejected = cli()
        .args(["viewport", "render"])
        .arg(directory.path().join("missing.xml"))
        .arg("--output")
        .arg(&output)
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(rejected.stdout.is_empty());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("already exists"));
    assert_eq!(fs::read(output).unwrap(), b"leave this file intact");
}

#[test]
#[ignore = "requires an offscreen graphics adapter"]
fn saved_viewport_render_uses_the_project_entry_without_creating_a_studio_session() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let manifest = root.join("project.xml");
    let state = root.join("state");
    let source = root.join("system.xml");
    let fixture = copy_attachment_fit_parts(root);
    fs::write(&source, &fixture).unwrap();
    let project = r#"<project schema="1" uid="uid://swfa4qrzdd5hnxjtzmi4tgcpum" name="Render fixture" entry="system.xml">
  <definition path="system.xml"/>
</project>"#;
    fs::write(&manifest, project).unwrap();
    let mut command = cli();
    let output = root.join("fit.png");
    let rendered = command
        .args(["viewport", "render"])
        .arg(&manifest)
        .args(["--overlay", "attachment-fit", "--output"])
        .arg(&output)
        .env("PHOXAL_STATE_DIR", &state)
        .output()
        .unwrap();
    assert!(
        rendered.status.success(),
        "{}",
        String::from_utf8_lossy(&rendered.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&rendered.stdout).unwrap();
    assert_eq!(
        report["entry"],
        source.canonicalize().unwrap().to_str().unwrap()
    );
    assert_eq!(report["width"], 1280);
    assert_eq!(report["height"], 960);
    assert_eq!(report["attachment_fit"]["checked"], 3);
    assert_eq!(report["attachment_fit"]["gaps"], 1);
    assert_eq!(report["attachment_fit"]["interference"], 1);
    let png = image::open(output).unwrap().into_rgb8();
    assert_eq!(png.dimensions(), (1280, 960));
    let background = png.get_pixel(0, 0);
    assert!(
        png.pixels()
            .filter(|pixel| *pixel != background)
            .take(2000)
            .count()
            == 2000
    );
    assert!(!state.exists());
    assert_eq!(fs::read_to_string(manifest).unwrap(), project);
    assert_eq!(fs::read_to_string(source).unwrap(), fixture);
}

#[test]
#[ignore = "requires an offscreen graphics adapter"]
fn library_thumbnail_renders_imported_geometry_in_both_themes() {
    let temp = tempfile::tempdir().unwrap();
    let source =
        crate::test_data::path("library/components/motion-and-mechanics/ddsm115/component.xml");
    let before = fs::read(&source).unwrap();
    let mut backgrounds = Vec::new();
    for light in [false, true] {
        let output = temp
            .path()
            .join(if light { "light.png" } else { "dark.png" });
        let mut command = cli();
        command
            .args(["viewport", "thumbnail"])
            .arg(&source)
            .arg("--output")
            .arg(&output);
        if light {
            command.args(["--light", "--progress"]);
        }
        let rendered = command.output().unwrap();
        assert!(
            rendered.status.success(),
            "{}",
            String::from_utf8_lossy(&rendered.stderr)
        );
        assert_eq!(
            rendered.stdout,
            if light {
                b"rendering\n".as_slice()
            } else {
                b""
            }
        );
        let png = image::open(output).unwrap().into_rgb8();
        assert_eq!(png.dimensions(), (640, 360));
        let background = *png.get_pixel(0, 0);
        assert!(
            png.pixels()
                .filter(|pixel| **pixel != background)
                .take(10000)
                .count()
                == 10000
        );
        backgrounds.push(background);
    }
    assert!(backgrounds[1].0[0] > backgrounds[0].0[0].saturating_add(100));
    assert_eq!(fs::read(&source).unwrap(), before);
}

fn copy_attachment_fit_parts(destination: &Path) -> String {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/workbench/attachment-fit");
    copy_fixture(
        &fixture,
        destination,
        &[
            "chassis.component.xml",
            "raised.component.xml",
            "low.component.xml",
            "seated.component.xml",
        ],
    );
    fs::read_to_string(fixture.join("system.xml")).unwrap()
}

#[test]
fn cad_attachment_fit_reports_saved_pairs_in_the_root_system_frame() {
    let directory = tempfile::tempdir().unwrap();
    let system = directory.path().join("system.xml");
    let bench = directory.path().join("bench/component.xml");
    let parent = r#"<system schema="1" uid="uid://bgsdl2qykjd5zloxlzuy2ag7eu" name="Parent">
  <include id="bench" path="bench/component.xml" ownership="owned" position="1 2 3"/>
  <primary child="bench"/>
</system>"#;
    let fixture = copy_attachment_fit_parts(bench.parent().unwrap())
        .replacen("<system ", "<component ", 1)
        .replace("</system>", "</component>");
    fs::write(&bench, &fixture).unwrap();
    fs::write(&system, parent).unwrap();
    let inspect = |attachment: Option<&str>| {
        let mut command = cli();
        command.args(["cad", "attachment-fit"]).arg(&system);
        if let Some(attachment) = attachment {
            command.args(["--attachment", attachment]);
        }
        command.output().unwrap()
    };
    let decode = |output: std::process::Output| {
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let report = decode(inspect(None));
    assert_eq!(report["frame"], "system");
    assert_eq!(report["checked"], 3);
    assert_eq!(report["gaps"], 1);
    assert_eq!(report["interference"], 1);
    assert_eq!(report["contacts"][0]["attachment"], "bench/seated-link");
    assert_eq!(report["contacts"][0]["method"], "collider");
    assert_eq!(report["unavailable"], serde_json::json!([]));
    let marks = report["marks"].as_array().unwrap();
    assert_eq!(
        marks[0]["solids"],
        serde_json::json!(["bench/chassis/chassis", "bench/raised/raised"])
    );
    assert_eq!(marks[0]["metric"], "collider_gap_m");
    assert_eq!(
        marks[0]["parent_offset"]["position_m"],
        serde_json::json!([-0.2, 0., 0.09])
    );
    assert_eq!(
        marks[0]["attached_offset"]["rotation_xyzw"],
        serde_json::json!([0., 0., 0., 1.])
    );
    assert!((marks[0]["value"].as_f64().unwrap() - 0.03).abs() < 1e-9);
    assert!((marks[0]["witnesses_m"][0][2].as_f64().unwrap() - 3.01).abs() < 1e-9);
    assert!((marks[0]["witnesses_m"][1][2].as_f64().unwrap() - 3.04).abs() < 1e-9);
    assert_eq!(marks[1]["metric"], "collider_interference_m");
    assert!((marks[1]["value"].as_f64().unwrap() - 0.01).abs() < 1e-9);
    let unknown = inspect(Some("raised-link"));
    assert!(!unknown.status.success());
    assert!(unknown.stdout.is_empty());
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("Unknown attachment"));

    let low = bench.with_file_name("low.component.xml");
    let invalid = fs::read_to_string(&low).unwrap().replace(
        r#"geometry="box" size="0.10 0.10 0.10" position="0.20"#,
        r#"geometry="glb" asset="broken.glb" collider="convex" position="0.20"#,
    );
    fs::write(&low, &invalid).unwrap();
    fs::write(bench.with_file_name("broken.glb"), "invalid source").unwrap();
    let all = decode(inspect(None));
    assert_eq!(all["checked"], 3);
    assert_eq!(all["unavailable"][0]["attachment"], "bench/low-link");
    assert_eq!(all["preparation_issues"].as_array().unwrap().len(), 1);
    let selected = decode(inspect(Some("bench/raised-link")));
    assert_eq!(selected["checked"], 1);
    assert_eq!(selected["marks"], serde_json::json!([marks[0]]));
    assert_eq!(selected["preparation_issues"], serde_json::json!([]));
    assert_eq!(fs::read_to_string(system).unwrap(), parent);
    assert_eq!(fs::read_to_string(bench).unwrap(), fixture);
    assert_eq!(fs::read_to_string(low).unwrap(), invalid);
}

#[test]
fn attachment_offsets_repair_fit_without_moving_the_parent() {
    use serde_json::{Value, json};

    let directory = tempfile::tempdir().unwrap();
    let project = directory.path().join("bench");
    let system = project.join("system.xml");
    let project_path = project.to_str().unwrap();
    let decode = |output: std::process::Output| {
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let run = |args: &[&str]| {
        cli()
            .args(args)
            .env("PHOXAL_STATE_DIR", directory.path().join("state"))
            .output()
            .unwrap()
    };
    let created = decode(run(&[
        "project",
        "create",
        "--name",
        "Bench",
        "--destination",
        project_path,
    ]));
    let before = copy_attachment_fit_parts(&project).replace(
        "uid://fivcukrkfivcukrkfivcukrkfi",
        created["uid"].as_str().unwrap(),
    );
    fs::write(&system, &before).unwrap();
    let source = system.to_str().unwrap();
    let inspect = |solid| {
        decode(run(&["cad", "inspect", source, "--solid", solid]))["solid"]["initial_root_pose"]
            .clone()
    };
    let fixed = inspect("chassis/chassis");
    let other = inspect("raised/raised");
    let fit = || {
        decode(run(&[
            "cad",
            "attachment-fit",
            source,
            "--attachment",
            "low-link",
        ]))
    };
    let initial = fit();
    assert_eq!(initial["marks"][0]["metric"], "collider_interference_m");
    let revisions = decode(run(&[
        "project",
        "revisions",
        "--project",
        project_path,
        "--definition",
        "system.xml",
    ]));
    let input = directory.path().join("offset.json");
    let apply = |id, rotation: Value, dry_run| {
        fs::write(
            &input,
            json!({"documents":[{
                "definition":"system.xml",
                "if_revision": revisions["documents"][0]["document_revision"],
                "edits":[{
                    "op":"set_attachment_offsets", "id":id,
                    "parent_offset":{"position_m":[0.2,0.,0.06],"rotation_xyzw":rotation}
                }]
            }]})
            .to_string(),
        )
        .unwrap();
        let mut args = vec![
            "project",
            "apply",
            "--project",
            project_path,
            "--input",
            input.to_str().unwrap(),
        ];
        if dry_run {
            args.push("--dry-run");
        }
        run(&args)
    };
    assert_eq!(
        decode(apply("low-link", json!([0., 0., 0., 1.]), true))["documents"][0]["would_change"],
        true
    );
    for (id, rotation, message) in [
        ("low", json!([0., 0., 0., 1.]), "No attachment named low"),
        ("low-link", json!([1., 1., 1., 1.]), "unit quaternion"),
    ] {
        let rejected = apply(id, rotation, false);
        assert!(!rejected.status.success());
        assert!(
            String::from_utf8_lossy(&rejected.stderr).contains(message),
            "{rejected:?}"
        );
        assert_eq!(fs::read_to_string(&system).unwrap(), before);
    }
    assert_eq!(
        decode(apply("low-link", json!([0., 0., 0., 1.]), false))["changed"],
        true
    );
    assert_eq!(fit()["contacts"][0]["attachment"], "low-link");
    assert_eq!(inspect("chassis/chassis"), fixed);
    assert_eq!(inspect("raised/raised"), other);
    assert!((inspect("low/low")["position_metres"][2].as_f64().unwrap() - 0.06).abs() < 1e-9);
}

#[test]
#[ignore = "requires the Open Cascade worker"]
fn cad_export_writes_a_named_assembly_and_reimports_an_exact_local_solid() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let system = root.join("system.xml");
    fs::create_dir(root.join("nested")).unwrap();
    let source = r#"<system schema="1" uid="uid://rgqgdf42xbcpnmt7rowexdrlbm" name="Mount and pin">
        <include id="mount" path="mount.component.xml" ownership="owned"/>
        <include id="rotor" path="nested/component.xml" ownership="owned" position="0.05 0.03 0"
                 rotation="0 0 0.7071067811865475 0.7071067811865476"/>
        <primary child="mount"/>
      </system>"#;
    fs::write(&system, source).unwrap();
    fs::write(
        root.join("mount.component.xml"),
        r#"<component schema="1" uid="uid://5xznrh2synb5jnc4vguhojdpha" name="Mount">
        <solid id="plate" label="Bored plate" geometry="cad">
          <cad><box id="blank" size="0.06 0.03 0.012"/>
          <hole id="bore" center="0 0" diameter="0.006" depth="through"/></cad>
        </solid>
        <primary body="plate"/>
      </component>"#,
    )
    .unwrap();
    let component = root.join("nested/component.xml");
    fs::write(&component, r#"<component schema="1" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u" name="Rotor">
        <solid id="pin" label="Datum pin" geometry="cylinder" radius="0.003" length="0.012" position="0.02 0 0"/>
        <primary body="pin"/>
      </component>"#).unwrap();
    let export = |source: &Path, file: &str, target: Option<&str>| {
        let mut command = cli();
        command
            .args(["cad", "export"])
            .arg(source)
            .arg("--output")
            .arg(root.join(file));
        if let Some(target) = target {
            command.arg("--solid").arg(target);
        }
        command.output().unwrap()
    };
    let output = export(&system, "assembly.step", None);
    assert!(output.status.success(), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["solids"], 2);
    assert_eq!(report["frame"], "assembly");
    let assembly = fs::read_to_string(root.join("assembly.step")).unwrap();
    assert_eq!(
        assembly.matches("NEXT_ASSEMBLY_USAGE_OCCURRENCE").count(),
        2
    );
    assert!(assembly.contains("Bored plate [mount/plate]"));
    assert!(assembly.contains("Datum pin [rotor/pin]"));

    let output = export(&system, "plate.step", Some("mount/plate"));
    assert!(output.status.success(), "{output:?}");
    let part = fs::read_to_string(root.join("plate.step")).unwrap();
    assert!(!part.contains("NEXT_ASSEMBLY_USAGE_OCCURRENCE"));
    let imported = root.join("imported.xml");
    fs::write(
        &imported,
        r#"<component schema="1" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u" name="Imported">
        <solid id="plate" geometry="step" asset="plate.step"/>
        <primary body="plate"/>
      </component>"#,
    )
    .unwrap();
    let output = export(&imported, "reimported.stp", None);
    assert!(output.status.success(), "{output:?}");
    let reimported = fs::read_to_string(root.join("reimported.stp")).unwrap();
    assert!(
        reimported.contains("CYLINDRICAL_SURFACE"),
        "the through bore must remain exact"
    );
    let repeated = export(&system, "assembly.step", None);
    assert!(!repeated.status.success());
    assert_eq!(
        fs::read_to_string(root.join("assembly.step")).unwrap(),
        assembly
    );
    let missing = export(&system, "missing.step", Some("pin"));
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("Unknown Solid"));
    assert!(!root.join("missing.step").exists());
    assert_eq!(fs::read_to_string(&system).unwrap(), source);
}

#[test]
#[ignore = "requires the Open Cascade worker"]
fn cad_export_writes_the_same_mm_mesh_for_stl_and_3mf() {
    use phoxal_tooling::format::xml::Syntax;
    use std::io::Read as _;

    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let component = root.join("component.xml");
    let source = r#"<component schema="1" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u" name="Adapter">
      <solid id="adapter" geometry="cad" position="0.1 0.2 0.3">
        <cad><box id="blank" size="0.06 0.03 0.012"/>
          <hole id="shaft" center="0 0" diameter="0.01" depth="through"/></cad>
      </solid>
      <solid id="pin" geometry="cylinder" radius="0.003" length="0.012"/>
      <primary body="adapter"/>
    </component>"#;
    fs::write(&component, source).unwrap();
    let export = |source: &Path, name: &str, solid: Option<&str>| {
        let mut command = cli();
        command
            .args(["cad", "export"])
            .arg(source)
            .arg("--output")
            .arg(root.join(name));
        if let Some(solid) = solid {
            command.arg("--solid").arg(solid);
        }
        command.output().unwrap()
    };
    for name in ["plate.stl", "plate.3MF"] {
        let output = export(&component, name, Some("adapter"));
        assert!(output.status.success(), "{output:?}");
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["solids"], 1);
        assert_eq!(report["frame"], "print");
    }
    let stl = fs::read(root.join("plate.stl")).unwrap();
    let count = u32::from_le_bytes(stl[80..84].try_into().unwrap()) as usize;
    assert!(count > 12, "The bore should add faces to the box");
    assert_eq!(stl.len(), 84 + count * 50);
    let (facets, _) = stl[84..].as_chunks::<50>();
    let stl_vertices: Vec<[f32; 3]> = facets
        .iter()
        .flat_map(|triangle| triangle[12..48].as_chunks::<12>().0)
        .map(|corner| {
            let (coordinates, _) = corner.as_chunks::<4>();
            std::array::from_fn(|axis| f32::from_le_bytes(coordinates[axis]))
        })
        .collect();

    let mut archive =
        zip::ZipArchive::new(fs::File::open(root.join("plate.3MF")).unwrap()).unwrap();
    assert_eq!(archive.len(), 3);
    let mut model = String::new();
    archive
        .by_name("3D/3dmodel.model")
        .unwrap()
        .read_to_string(&mut model)
        .unwrap();
    let namespace = r#" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02""#;
    assert!(model.contains(namespace));
    let xml = Syntax::parse(&model.replacen(namespace, "", 1)).unwrap();
    assert_eq!(xml.root().attribute("unit").unwrap().value(), "millimeter");
    let vertices: Vec<[f32; 3]> = xml
        .elements()
        .iter()
        .filter(|element| element.name() == "vertex")
        .map(|vertex| {
            ["x", "y", "z"].map(|axis| vertex.attribute(axis).unwrap().value().parse().unwrap())
        })
        .collect();
    let corners: Vec<_> = xml
        .elements()
        .iter()
        .filter(|element| element.name() == "triangle")
        .flat_map(|triangle| {
            ["v1", "v2", "v3"].map(|axis| {
                let index: usize = triangle.attribute(axis).unwrap().value().parse().unwrap();
                vertices[index]
            })
        })
        .collect();
    assert_eq!(corners, stl_vertices);
    let lower = vertices.iter().fold([f32::INFINITY; 3], |lower, point| {
        std::array::from_fn(|axis| lower[axis].min(point[axis]))
    });
    let upper = vertices
        .iter()
        .fold([f32::NEG_INFINITY; 3], |upper, point| {
            std::array::from_fn(|axis| upper[axis].max(point[axis]))
        });
    assert_eq!(lower, [0.; 3]);
    assert_eq!(upper, [60., 30., 12.]);

    let missing = export(&component, "missing.stl", None);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("Select one Solid with --solid"));
    assert!(!root.join("missing.stl").exists());
    let duplicate = export(&component, "plate.stl", Some("adapter"));
    assert!(!duplicate.status.success());
    assert_eq!(fs::read(root.join("plate.stl")).unwrap(), stl);

    let output = export(&component, "assembly.step", None);
    assert!(output.status.success(), "{output:?}");
    let imported = root.join("imported.xml");
    fs::write(
        &imported,
        r#"<component schema="1" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u" name="Imported">
          <solid id="pack" geometry="step" asset="assembly.step"/><primary body="pack"/>
        </component>"#,
    )
    .unwrap();
    let multiple = export(&imported, "multiple.3mf", Some("pack"));
    assert!(!multiple.status.success());
    assert!(String::from_utf8_lossy(&multiple.stderr).contains("requires one closed CAD solid"));
    assert!(!root.join("multiple.3mf").exists());
    assert_eq!(fs::read_to_string(component).unwrap(), source);
}

#[test]
#[ignore = "requires the Open Cascade worker"]
fn cad_replace_requires_the_review_and_preserves_solid_identity_and_manual_mass() {
    use phoxal_tooling::source::{Definition, Geometry, SourceDocument};

    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let incoming = root.join("incoming.xml");
    let system = root.join("system.xml");
    let component = root.join("adapter.component.xml");
    let step = root.join("external.stp");
    fs::write(
        &incoming,
        r#"<component schema="1" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u" name="External adapter">
      <solid id="part" geometry="cad"><cad><box id="blank" size="0.06 0.03 0.012"/>
        <hole id="shaft" center="0 0" diameter="0.012" depth="through"/></cad></solid>
      <primary body="part"/>
    </component>"#,
    )
    .unwrap();
    let source = r#"<component schema="1" uid="uid://rgqgdf42xbcpnmt7rowexdrlbm" name="Mount">
      <physical_material id="alloy" name="Alloy" density="2700" friction="0.6" restitution="0"/>
      <solid id="adapter" label="Mounted adapter" geometry="cad" physical_material="alloy"
             position="0 0 0.008" color="0.2 0.3 0.4 1" mass="0.15" center="0 0 0.002"
             inertia="0.0001 0.0001 0.00012 0 0 0">
        <cad><box id="blank" size="0.05 0.025 0.008"/>
          <hole id="shaft" center="0 0" diameter="0.006" depth="through"/></cad>
      </solid>
      <primary body="adapter"/>
    </component>"#;
    fs::write(&component, source).unwrap();
    fs::write(
        root.join("base.component.xml"),
        r#"<component schema="1" uid="uid://dsvbk5ihrbhklkbnzh6kwi6vbe" name="Base">
      <solid id="base" geometry="box" size="0.1 0.1 0.01" position="0 0 -0.005"/>
      <primary body="base"/>
    </component>"#,
    )
    .unwrap();
    let assembly = r#"<system schema="1" uid="uid://5xznrh2synb5jnc4vguhojdpha" name="Mount assembly">
      <include id="base" path="base.component.xml" ownership="owned"/>
      <include id="adapter" path="adapter.component.xml" ownership="owned"/>
      <attachment id="mount" a="base.solid:base" b="adapter.solid:adapter" frame_a="0 0 0.005" frame_b="0 0 -0.008"/>
      <primary child="base"/>
    </system>"#;
    fs::write(&system, assembly).unwrap();
    let export = cli()
        .args(["cad", "export"])
        .arg(&incoming)
        .args(["--solid", "part", "--output"])
        .arg(&step)
        .output()
        .unwrap();
    assert!(export.status.success(), "{export:?}");
    let replace = |accept: Option<&str>| {
        let mut command = cli();
        command
            .args(["cad", "replace"])
            .arg(&component)
            .args(["--solid", "adapter", "--with"])
            .arg(&step)
            .env("PHOXAL_STATE_DIR", root.join("state"));
        if let Some(accept) = accept {
            command.arg("--accept").arg(accept);
        }
        command.output().unwrap()
    };
    let review = |output: std::process::Output| -> serde_json::Value {
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let initial = review(replace(None));
    let token = initial["review"]["token"].as_str().unwrap();
    assert_eq!(initial["applied"], false);
    assert_eq!(
        initial["review"]["removed_features"],
        serde_json::json!(["blank", "shaft"])
    );
    let dimensions = initial["review"]["replacement"]["size_m"]
        .as_array()
        .unwrap();
    assert!(
        dimensions
            .iter()
            .zip([0.06, 0.03, 0.012])
            .all(|(actual, expected)| { (actual.as_f64().unwrap() - expected).abs() < 1e-7 })
    );
    let expected_mass = (0.06 * 0.03 - std::f64::consts::PI * 0.006_f64.powi(2)) * 0.012 * 2700.;
    assert!((initial["review"]["derived_mass_kg"].as_f64().unwrap() - expected_mass).abs() < 1e-10);
    assert_eq!(fs::read_to_string(&component).unwrap(), source);
    assert!(!root.join("assets").exists());

    let original_step = fs::read(&step).unwrap();
    let mut new_step_revision = original_step.clone();
    new_step_revision.push(b'\n');
    fs::write(&step, new_step_revision).unwrap();
    let stale_step = replace(Some(token));
    assert!(!stale_step.status.success());
    assert!(String::from_utf8_lossy(&stale_step.stderr).contains("review is stale"));
    assert_eq!(fs::read_to_string(&component).unwrap(), source);
    fs::write(&step, original_step).unwrap();

    let concurrent_edit = source.replace("name=\"Mount\"", "name=\"Renamed mount\"");
    fs::write(&component, &concurrent_edit).unwrap();
    let stale = replace(Some(token));
    assert!(!stale.status.success());
    assert!(String::from_utf8_lossy(&stale.stderr).contains("review is stale"));
    assert_eq!(fs::read_to_string(&component).unwrap(), concurrent_edit);
    assert!(!root.join("assets").exists());

    let fresh = review(replace(None));
    assert_eq!(
        review(replace(fresh["review"]["token"].as_str()))["applied"],
        true
    );
    let saved = fs::read_to_string(&component).unwrap();
    assert_eq!(fs::read_to_string(&system).unwrap(), assembly);
    assert!(saved.contains(r#"label="Mounted adapter""#));
    let original = SourceDocument::parse(source).unwrap();
    let replaced = SourceDocument::parse(&saved).unwrap();
    let Definition::Assembly(before) = original.definition() else {
        panic!("expected Component")
    };
    let Definition::Assembly(after) = replaced.definition() else {
        panic!("expected Component")
    };
    let (old, new) = (&before.solids[0], &after.solids[0]);
    assert_eq!(old.id, new.id);
    assert_eq!(old.pose, new.pose);
    assert_eq!(old.physical, new.physical);
    assert_eq!(old.visual, new.visual);
    assert_eq!(old.mass, new.mass);
    assert!(new.manual_mass_review);
    let Geometry::Cad(cad) = &new.geometry else {
        panic!("expected a CAD base")
    };
    assert!(cad.features.is_empty());
    let asset = root.join(new.geometry.external_asset().unwrap());
    assert_eq!(fs::read(asset).unwrap(), fs::read(&step).unwrap());

    let scene = root.join("scene.xml");
    fs::write(&scene, r#"<scene schema="1" uid="uid://bgsdl2qykjd5zloxlzuy2ag7eu" name="Updated mount">
      <environment gravity="0 0 -9.80665" ground="true" step_ns="2000000"/>
      <include id="component" path="system.xml" ownership="owned" placement="free" position="0 0 0.025"/>
    </scene>"#).unwrap();
    let run = cli()
        .arg("run")
        .arg(scene)
        .args(["--steps", "10"])
        .env("PHOXAL_STATE_DIR", root.join("state"))
        .output()
        .unwrap();
    assert!(run.status.success(), "{run:?}");
    let run: serde_json::Value = serde_json::from_slice(&run.stdout).unwrap();
    let warnings = run["setup_warnings"].as_array().unwrap();
    assert!(
        warnings
            .iter()
            .any(|w| w.as_str().unwrap().contains("saved attachment"))
    );
    assert!(warnings.iter().any(|w| {
        w.as_str()
            .unwrap()
            .contains("Review manual mass and inertia")
    }));

    let again = review(replace(None));
    assert_eq!(again["review"]["changed"], false);
    assert_eq!(
        review(replace(again["review"]["token"].as_str()))["applied"],
        false
    );
    assert_eq!(fs::read_to_string(component).unwrap(), saved);
}

fn write_cad_fixture(path: &Path, name: &str, solid: &str, sketches: &str, features: &str) {
    fs::write(
        path,
        format!(
            r#"<component schema="1" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u" name="{name}">
              {sketches}
              <solid id="{solid}" geometry="cad"><cad>{features}</cad></solid>
              <primary body="{solid}"/>
            </component>"#
        ),
    )
    .unwrap();
}

#[test]
#[ignore = "requires the Open Cascade worker"]
fn cad_sketch_rebuilds_dimensioned_solids_and_boolean_extrusions() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let worker = std::env::var_os("PHOXAL_STEP_IMPORTER").expect("Set PHOXAL_STEP_IMPORTER");
    let component = root.join("component.xml");
    let write = |sketches: &str, features: &str| {
        write_cad_fixture(&component, "Sketch extrusions", "part", sketches, features);
    };
    let export = |file: &Path| {
        cli()
            .args(["cad", "export"])
            .arg(&component)
            .args(["--solid", "part", "--output"])
            .arg(file)
            .output()
            .unwrap()
    };
    let measure = |name| {
        let file = root.join(format!("{name}.step"));
        let result = export(&file);
        assert!(result.status.success(), "{result:?}");
        step_mass_report(&worker, &file)
    };
    let profiles = r#"
      <cad_parameter name="width" value="60 mm"/>
      <cad_parameter name="thickness" value="12 mm"/>
      <cad_parameter name="mount" value="width / 2 - 18 mm"/>
      <sketch id="outline" label="Outline" plane="xy"><profile id="main">
        <rectangle width="width" height="30 mm"/>
      </profile></sketch>
      <sketch id="tab" label="Flange" plane="xy" offset="thickness"><profile id="main">
        <polygon>
          <point x="-width / 2" y="-15 mm"/><point x="width / 2" y="-15 mm"/>
          <point x="width / 2" y="-10 mm"/><point x="-width / 2" y="-10 mm"/>
        </polygon>
      </profile></sketch>
      <sketch id="mounting" label="Mounting bore" plane="xy" offset="-1 mm"><profile id="main">
        <circle x="mount" diameter="6 mm"/>
      </profile></sketch>
    "#;
    let adapter = r#"
      <extrude id="stock" sketch="outline" profile="main" depth="thickness"/>
      <extrude id="flange" sketch="tab" profile="main" depth="thickness / 2" mode="add"/>
      <extrude id="bore" sketch="mounting" profile="main" depth="thickness + 2 mm" mode="cut"/>
    "#;
    write(profiles, adapter);
    let original = measure("adapter");
    assert!(
        (original[0] - (60. * (30. * 12. + 5. * 6.) - 108. * std::f64::consts::PI)).abs() < 1e-6,
        "{original:?}"
    );
    let expanded = profiles.replace("60 mm", "72 mm").replace("12 mm", "16 mm");
    write(&expanded, adapter);
    let rebuilt = measure("expanded");
    assert!(
        (rebuilt[0] - (72. * (30. * 16. + 5. * 8.) - 144. * std::f64::consts::PI)).abs() < 1e-6,
        "{rebuilt:?}"
    );
    assert!(
        rebuilt[1] < original[1],
        "The bore must move toward positive X when width grows"
    );

    write(
        r#"<sketch id="end" label="Cylinder end" plane="yz" offset="5 mm"><profile id="main">
               <circle x="2 mm" y="-3 mm" diameter="10 mm"/>
             </profile></sketch>"#,
        r#"<extrude id="cylinder" sketch="end" profile="main" depth="7 mm"/>"#,
    );
    let cylinder = measure("axis");
    assert!(
        (cylinder[0] - 175. * std::f64::consts::PI).abs() < 1e-6,
        "{cylinder:?}"
    );
    for (actual, expected) in cylinder[1..4].iter().zip([8.5, 2., -3.]) {
        assert!((actual - expected).abs() < 1e-6, "{cylinder:?}");
    }

    write(
        r#"<sketch id="side" label="Side" plane="xz" offset="1 mm"><profile id="main">
               <rectangle width="10 mm" height="8 mm"/>
             </profile></sketch>"#,
        r#"<extrude id="base" sketch="side" profile="main" depth="3 mm"/>
             <extrude id="extension" sketch="side" profile="main" depth="5 mm" mode="add"/>"#,
    );
    let extension = measure("extension");
    assert!((extension[0] - 400.).abs() < 1e-6, "{extension:?}");
    assert!((extension[2] + 3.5).abs() < 1e-6, "{extension:?}");

    for (invalid, features, message) in [
        (
            profiles.replace("offset=\"thickness\"", "offset=\"thickness + 1 mm\""),
            adapter,
            "CAD feature 'flange': Sketch operation must leave one closed solid",
        ),
        (
            profiles.replace("x=\"mount\"", "x=\"width\""),
            adapter,
            "CAD feature 'bore': The cut must remove material",
        ),
        (
            r#"<sketch id="outline" label="Outline" plane="xy"><profile id="main"><polygon>
                 <point x="-10 mm" y="-10 mm"/><point x="10 mm" y="10 mm"/>
                 <point x="-10 mm" y="10 mm"/><point x="10 mm" y="-10 mm"/>
               </polygon></profile></sketch>"#
                .to_owned(),
            r#"<extrude id="stock" sketch="outline" profile="main" depth="8 mm"/>"#,
            "CAD base 'stock': Sketch profile must enclose one valid planar region",
        ),
    ] {
        write(&invalid, features);
        let destination = root.join("invalid.step");
        let rejected = export(&destination);
        let error = String::from_utf8_lossy(&rejected.stderr);
        assert!(
            !rejected.status.success() && error.contains(message),
            "{error}"
        );
        assert!(!destination.exists());
    }
}

#[test]
#[ignore = "requires the Open Cascade worker"]
fn cad_revolve_exports_full_and_partial_solids_and_ordered_boolean_features() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let worker = std::env::var_os("PHOXAL_STEP_IMPORTER").expect("Set PHOXAL_STEP_IMPORTER");
    let component = root.join("component.xml");
    let export = |name: &str, sketches: &str, features: &str| {
        write_cad_fixture(&component, "Revolved hub", "part", sketches, features);
        let step = root.join(format!("{name}.step"));
        let result = cli()
            .args(["cad", "export"])
            .arg(&component)
            .args(["--solid", "part", "--output"])
            .arg(&step)
            .output()
            .unwrap();
        (step, result)
    };
    let measure = |name: &str, sketches: &str, features: &str| {
        let (step, result) = export(name, sketches, features);
        assert!(result.status.success(), "{result:?}");
        step_mass_report(&worker, &step)
    };
    let profiles = r#"
      <cad_parameter name="axis_x" value="2 mm"/>
      <sketch id="wall" label="Hub wall" plane="xz" offset="1 mm"><profile id="main">
        <rectangle x="axis_x + 10 mm" y="6 mm" width="4 mm" height="12 mm"/>
      </profile></sketch>
      <sketch id="lip" label="Lip" plane="xz" offset="1 mm"><profile id="main">
        <rectangle x="axis_x + 9.5 mm" y="12 mm" width="3 mm" height="4 mm"/>
      </profile></sketch>
      <sketch id="relief" label="Relief" plane="xz" offset="1 mm"><profile id="main">
        <rectangle x="axis_x + 12 mm" y="6 mm" width="2 mm" height="4 mm"/>
      </profile></sketch>
    "#;
    let base =
        r#"<revolve id="stock" sketch="wall" profile="main" axis="z" axis_offset="axis_x"/>"#;
    let pi = std::f64::consts::PI;
    let full = measure("full", profiles, base);
    for (actual, expected) in full[..4].iter().zip([960. * pi, 2., -1., 6.]) {
        assert!((actual - expected).abs() < 1e-6, "{full:?}");
    }

    let half = measure(
        "half",
        profiles,
        &base.replace(
            "axis_offset=\"axis_x\"/>",
            "axis_offset=\"axis_x\" angle=\"2 * pi rad / 2\"/>",
        ),
    );
    let half_center_y = -1. + 4. * (12f64.powi(3) - 8f64.powi(3)) / (3. * pi * 80.);
    for (actual, expected) in half[..4].iter().zip([480. * pi, 2., half_center_y, 6.]) {
        assert!((actual - expected).abs() < 1e-6, "{half:?}");
    }

    let finished = measure(
        "finished",
        profiles,
        &format!(
            r#"{base}
      <revolve id="collar" sketch="lip" profile="main" axis="z" axis_offset="axis_x" mode="add"/>
      <revolve id="groove" sketch="relief" profile="main" axis="z" axis_offset="axis_x" mode="cut"/>"#
        ),
    );
    assert!(
        (finished[0] - (960. + 57. * 2. - 23. * 4.) * pi).abs() < 1e-6,
        "{finished:?}"
    );

    // A profile can meet the axis along its edge and still produce one solid.
    let shaft = measure(
        "shaft",
        &profiles.replace("axis_x + 10 mm", "axis_x + 2 mm"),
        base,
    );
    assert!(
        (shaft[0] - 4f64.powi(2) * 12. * pi).abs() < 1e-6,
        "{shaft:?}"
    );

    let ring = measure(
        "ring",
        r#"<sketch id="section" label="Section" plane="xy" offset="1 mm"><profile id="main">
             <circle x="3 mm" y="7 mm" diameter="4 mm"/>
           </profile></sketch>"#,
        r#"<revolve id="stock" sketch="section" profile="main" axis="x" axis_offset="2 mm" angle="tau rad"/>"#,
    );
    for (actual, expected) in ring[..4].iter().zip([40. * pi * pi, 3., 2., 1.]) {
        assert!((actual - expected).abs() < 1e-6, "{ring:?}");
    }

    for (sketches, features, message) in [
        (
            profiles.to_owned(),
            base.replace("axis=\"z\"", "axis=\"y\""),
            "Choose an origin axis or a straight line from a Component Sketch",
        ),
        (
            profiles.to_owned(),
            base.replace(
                "axis_offset=\"axis_x\"/>",
                "axis_offset=\"axis_x\" angle=\"361 deg\"/>",
            ),
            "Use an angle greater than 0 and at most 360 degrees",
        ),
        (
            profiles.replace("axis_x + 10 mm", "axis_x + 1 mm"),
            base.to_owned(),
            "CAD base 'stock': Sketch profile crosses the revolution axis",
        ),
    ] {
        let (step, result) = export("invalid", &sketches, &features);
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && error.contains(message),
            "{error}"
        );
        assert!(!step.exists());
    }
}

#[test]
#[ignore = "requires the Open Cascade worker"]
fn cad_revolve_preserves_curves_and_cutouts_and_checks_the_arc_extremum() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let worker = std::env::var_os("PHOXAL_STEP_IMPORTER").expect("Set PHOXAL_STEP_IMPORTER");
    let component = root.join("component.xml");
    let export = |name: &str, sketches: &str, features: &str| {
        write_cad_fixture(&component, "Revolved profile", "part", sketches, features);
        let step = root.join(format!("{name}.step"));
        let result = cli()
            .args(["cad", "export"])
            .arg(&component)
            .args(["--solid", "part", "--output"])
            .arg(&step)
            .output()
            .unwrap();
        (step, result)
    };
    let measure = |name: &str, sketches: &str, features: &str| {
        let (step, result) = export(name, sketches, features);
        assert!(result.status.success(), "{result:?}");
        step_mass_report(&worker, &step)
    };
    let section = r#"<sketch id="section" plane="custom" origin="0.09 -0.015 0.031"
        rotation="0.5 0.5 0.5 0.5" offset="2 mm"><profile id="main"><contour>
          <arc x="-12 mm" y="62 mm" through_x="7.2 mm" through_y="71.6 mm"/>
          <line x="12 mm" y="62 mm"/>
        </contour></profile></sketch>"#;
    let full =
        r#"<revolve id="stock" sketch="section" profile="main" axis="x" axis_offset="50 mm"/>"#;
    let pi = std::f64::consts::PI;
    // Pappus's theorem gives the exact volume of the semicircular section.
    let volume = 2. * pi * (12. + 16. / pi) * 72. * pi;
    let report = measure("full", section, full);
    for (actual, expected) in report[..4].iter().zip([volume, 92., -15., 81.]) {
        assert!((actual - expected).abs() < 1e-5, "{report:?}");
    }
    let axial_inertia = 2.
        * pi
        * (12_f64.powi(3) * 72. * pi
            + 3. * 12_f64.powi(2) * 1152.
            + 3. * 12. * 2592. * pi
            + 4. * 12_f64.powi(5) / 15.);
    assert!((report[5] - axial_inertia).abs() < 1e-3, "{report:?}");
    assert!((report[4] - report[6]).abs() < 1e-3, "{report:?}");

    let planar = section.replace(
        r#"plane="custom" origin="0.09 -0.015 0.031"
        rotation="0.5 0.5 0.5 0.5" offset="2 mm""#,
        r#"plane="xy""#,
    );
    let half = full.replace("/>", r#" angle="180 deg"/>"#);
    let report = measure("half", &planar, &half);
    assert!((report[0] - volume / 2.).abs() < 1e-5, "{report:?}");

    let cut = r#"
        <box id="stock" size="0.2 0.2 0.2"/>
        <revolve id="relief" sketch="section" profile="main" axis="x" axis_offset="50 mm" mode="cut"/>
    "#;
    let report = measure("cut", &planar, cut);
    assert!(
        (report[0] - (8_000_000. - volume)).abs() < 1e-4,
        "{report:?}"
    );

    let region = r#"<sketch id="section" plane="xy"><profile id="main">
      <rectangle y="66 mm" width="30 mm" height="20 mm"/>
      <cutout><circle y="66 mm" diameter="6 mm"/></cutout>
    </profile></sketch>"#;
    let hollow = measure("with-cutout", region, full);
    assert!(
        (hollow[0] - (600. - 9. * pi) * 2. * pi * 16.).abs() < 1e-5,
        "{hollow:?}"
    );

    // The endpoints and through point all lie below 73 mm. The arc reaches 74 mm.
    let (step, rejected) = export("crossing", section, &full.replace("50 mm", "73 mm"));
    let error = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        !rejected.status.success()
            && error.contains("CAD base 'stock': Sketch profile crosses the revolution axis"),
        "{error}"
    );
    assert!(!step.exists());
}

#[test]
#[ignore = "requires the Open Cascade worker"]
fn cad_shell_rebuilds_open_enclosures_and_validates_opening_faces() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let worker = std::env::var_os("PHOXAL_STEP_IMPORTER").expect("Set PHOXAL_STEP_IMPORTER");
    let component = root.join("component.xml");
    let export = |name: &str, sketches: &str, features: &str| {
        write_cad_fixture(&component, "Enclosure", "case", sketches, features);
        let step = root.join(format!("{name}.step"));
        let result = cli()
            .args(["cad", "export"])
            .arg(&component)
            .args(["--solid", "case", "--output"])
            .arg(&step)
            .output()
            .unwrap();
        (step, result)
    };
    let measure = |name: &str, sketches: &str, features: &str| {
        let (step, result) = export(name, sketches, features);
        assert!(result.status.success(), "{result:?}");
        step_mass_report(&worker, &step)
    };
    let outline = r#"
      <sketch id="outline" label="Outline" plane="xy" offset="-12 mm"><profile id="main">
        <rectangle width="60 mm" height="40 mm"/>
      </profile></sketch>
    "#;
    let rect = r#"
      <parameter name="wall" value="2 mm"/>
      <extrude id="stock" sketch="outline" profile="main" depth="24 mm"/>
    "#;
    let shell = r#"<shell id="hollow" feature="stock" open="+Z" thickness="wall"/>"#;
    let tray = format!("{rect}{shell}");
    let mass = measure("tray", outline, &tray);
    let tray_volume = 60. * 40. * 24. - 56. * 36. * 22.;
    assert!((mass[0] - tray_volume).abs() < 1e-6, "{mass:?}");
    assert!(
        (mass[3] + 56. * 36. * 22. / tray_volume).abs() < 1e-6,
        "{mass:?}"
    );

    let resized_outline = outline.replace("60 mm", "72 mm");
    let resized = tray.replace("value=\"2 mm\"", "value=\"3 mm\"");
    let mass = measure("resized", &resized_outline, &resized);
    assert!(
        (mass[0] - (72. * 40. * 24. - 66. * 34. * 21.)).abs() < 1e-6,
        "{mass:?}"
    );

    let sleeve = tray.replace("open=\"+Z\"", "open=\"+Z -Z\"");
    let mass = measure("sleeve", outline, &sleeve);
    assert!(
        (mass[0] - (60. * 40. * 24. - 56. * 36. * 24.)).abs() < 1e-6,
        "{mass:?}"
    );

    let chamfer =
        r#"<chamfer id="bevel" feature="stock" distance="1 mm"><edge planes="-Y -Z"/></chamfer>"#;
    let finished = measure("beveled", outline, &format!("{tray}{chamfer}"));
    assert!(
        (finished[0] - (tray_volume - 30.)).abs() < 1e-6,
        "{finished:?}"
    );
    let chamfered_rim = chamfer.replace("-Y -Z", "-Y +Z");
    let finished = measure(
        "modified-opening",
        outline,
        &format!("{rect}{chamfered_rim}{shell}"),
    );
    assert!(
        finished[0] > tray_volume && finished[0] < 60. * 40. * 24.,
        "{finished:?}"
    );

    let split_profile = r#"
      <sketch id="profile" label="Profile" plane="xz"><profile id="main"><polygon>
        <point x="-30 mm" y="0"/><point x="30 mm" y="0"/>
        <point x="30 mm" y="20 mm"/><point x="10 mm" y="20 mm"/>
        <point x="10 mm" y="10 mm"/><point x="-10 mm" y="10 mm"/>
        <point x="-10 mm" y="20 mm"/><point x="-30 mm" y="20 mm"/>
      </polygon></profile></sketch>
    "#;
    let split_face = r#"
      <parameter name="wall" value="2 mm"/>
      <extrude id="stock" sketch="profile" profile="main" depth="40 mm"/>
    "#;
    let repeated = shell.replace("id=\"hollow\"", "id=\"repeat\"");
    for (sketches, invalid, message) in [
        (
            split_profile,
            format!("{split_face}{shell}"),
            "opening face +Z is ambiguous (2 matches)",
        ),
        (
            outline,
            format!("{tray}{repeated}"),
            "CAD feature 'repeat': opening face +Z is missing from the base",
        ),
        (
            outline,
            tray.replace("thickness=\"wall\"", "thickness=\"25 mm\""),
            "CAD feature 'hollow': Shell thickness",
        ),
        (
            outline,
            tray.replace("open=\"+Z\"", "open=\"+Z +Z\""),
            "Select one or more distinct signed sides",
        ),
    ] {
        let (destination, result) = export("invalid", sketches, &invalid);
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && stderr.contains(message),
            "{stderr}"
        );
        assert!(!destination.exists());
    }
}

#[test]
#[ignore = "requires the Open Cascade worker"]
fn cad_repeats_features_across_planes_rows_and_arcs() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let worker = std::env::var_os("PHOXAL_STEP_IMPORTER").expect("Set PHOXAL_STEP_IMPORTER");
    let component = root.join("component.xml");
    let export = |name: &str, sketches: &str, features: &str| {
        write_cad_fixture(&component, "Repeated features", "plate", sketches, features);
        let step = root.join(format!("{name}.step"));
        let result = cli()
            .args(["cad", "export"])
            .arg(&component)
            .args(["--solid", "plate", "--output"])
            .arg(&step)
            .output()
            .unwrap();
        (step, result)
    };
    let measure = |name: &str, sketches: &str, features: &str| {
        let (step, result) = export(name, sketches, features);
        assert!(result.status.success(), "{result:?}");
        step_mass_report(&worker, &step)
    };
    let plate = r#"
      <parameter name="midplane" value="2 mm"/>
      <box id="stock" size="0.08 0.06 0.01"/>
      <hole id="seed" center="0.018 0.01" diameter="0.004" depth="through"/>
    "#;
    let mirror = r#"<mirror id="reflected" feature="seed" plane="yz" offset="midplane"/>"#;
    let row = r#"<linear_pattern id="row" feature="seed" axis="y" spacing="-12 mm" count="4"/>"#;
    let circle = r#"<circular_pattern id="ring" feature="seed" axis="z" center="0.004 -0.002 0" count="4"/>"#;
    let arc = r#"<circular_pattern id="arc" feature="seed" axis="z" count="3" angle="-90 deg"/>"#;
    let pi = std::f64::consts::PI;
    for (name, feature, xys) in [
        ("mirror", mirror, vec![[18., 10.], [-14., 10.]]),
        (
            "row",
            row,
            vec![[18., 10.], [18., -2.], [18., -14.], [18., -26.]],
        ),
        (
            "circle",
            circle,
            vec![[18., 10.], [-8., 12.], [-10., -14.], [16., -16.]],
        ),
        (
            "arc",
            arc,
            vec![
                [18., 10.],
                [28. / 2f64.sqrt(), -8. / 2f64.sqrt()],
                [10., -18.],
            ],
        ),
    ] {
        let mass = measure(name, "", &format!("{plate}{feature}"));
        let plug_volume = 40. * pi;
        let volume = 48000. - xys.len() as f64 * plug_volume;
        for (dimension, measured) in mass[1..3].iter().enumerate() {
            let moment: f64 = xys.iter().map(|xy| xy[dimension]).sum::<f64>() * plug_volume;
            assert!(
                (measured + moment / volume).abs() < 1e-6,
                "{name}: {mass:?}"
            );
        }
        assert!((mass[0] - volume).abs() < 1e-6, "{name}: {mass:?}");
    }

    let stud_profile = r#"<sketch id="profile" label="Profile" plane="xy" offset="5 mm"><profile id="main"><circle x="12 mm" diameter="10 mm"/></profile></sketch>"#;
    let studs = r#"
      <box id="stock" size="0.08 0.06 0.01"/>
      <extrude id="stud" sketch="profile" profile="main" depth="3 mm" mode="add"/>
      <mirror id="mirror" feature="stud" plane="yz"/>"#;
    let recess_profile = stud_profile.replace("offset=\"5 mm\"", "offset=\"2 mm\"");
    let recesses = studs.replace("mode=\"add\"", "mode=\"cut\"");
    for (name, sketch, features, change) in [
        ("mirrored-addition", stud_profile, studs, 150. * pi),
        (
            "mirrored-cut",
            recess_profile.as_str(),
            recesses.as_str(),
            -150. * pi,
        ),
    ] {
        let mass = measure(name, sketch, features);
        assert!(
            (mass[0] - (48000. + change)).abs() < 1e-6 && mass[1].abs() < 1e-6,
            "{name}: {mass:?}"
        );
    }

    let rotated = measure(
        "sideways-bore",
        r#"
      <sketch id="bracket" label="Bracket" plane="xz" offset="-20 mm"><profile id="main"><polygon>
        <point x="-35 mm" y="-10 mm"/><point x="35 mm" y="-10 mm"/>
        <point x="35 mm" y="-5 mm"/><point x="-25 mm" y="-5 mm"/>
        <point x="-25 mm" y="20 mm"/><point x="-35 mm" y="20 mm"/>
      </polygon></profile></sketch>"#,
        r#"<extrude id="stock" sketch="bracket" profile="main" depth="40 mm"/>
      <hole id="seed" center="0.018 0" diameter="0.004" depth="through"/>
      <circular_pattern id="side" feature="seed" axis="y" count="2" center="0 0 0.023" angle="90 deg"/>"#,
    );
    assert!(
        (rotated[0] - (24000. - 60. * pi)).abs() < 1e-6,
        "{rotated:?}"
    );

    for (invalid, message) in [
        (
            row.replace("feature=\"seed\"", "feature=\"stock\""),
            "Choose an earlier hole",
        ),
        (
            mirror.replace("offset=\"midplane\"", "offset=\"18 mm\""),
            "the bore touches or intersects an earlier bore",
        ),
        (
            row.replace("count=\"4\"", "count=\"8\""),
            "CAD feature 'row': Position 5: keep the bore inside the solid",
        ),
        (
            circle.replace("count=\"4\"", "count=\"4\" angle=\"0 deg\""),
            "Use a nonzero angle",
        ),
    ] {
        let (step, result) = export("invalid", "", &format!("{plate}{invalid}"));
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && stderr.contains(message),
            "{stderr}"
        );
        assert!(!step.exists());
    }
}

#[test]
#[ignore = "requires the Open Cascade worker"]
fn cad_drills_blind_holes_and_intersects_exact_stock() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let worker = std::env::var_os("PHOXAL_STEP_IMPORTER").expect("Set PHOXAL_STEP_IMPORTER");
    let component = root.join("component.xml");
    let export = |name: &str, sketches: &str, features: &str| {
        write_cad_fixture(&component, "Trimmed housing", "plate", sketches, features);
        let step = root.join(format!("{name}.step"));
        let result = cli()
            .args(["cad", "export"])
            .arg(&component)
            .args(["--solid", "plate", "--output"])
            .arg(&step)
            .output()
            .unwrap();
        (step, result)
    };
    let measure = |name: &str, sketches: &str, features: &str| {
        let (step, result) = export(name, sketches, features);
        assert!(result.status.success(), "{result:?}");
        step_mass_report(&worker, &step)
    };
    let profile = r#"
      <sketch id="trim" label="Trim" plane="xy" offset="-10 mm"><profile id="main">
        <rectangle x="5 mm" width="48 mm" height="24 mm"/>
      </profile></sketch>
    "#;
    let base = r#"
      <parameter name="pocket" value="4 mm"/>
      <box id="stock" size="0.06 0.036 0.012"/>
    "#;
    let top = r#"<hole id="register" center="0.01 0" diameter="6 mm" depth="pocket"/>"#;
    let mirror = r#"<mirror id="copy" feature="register" plane="yz" offset="5 mm"/>"#;
    let intersect =
        r#"<extrude id="clip" sketch="trim" profile="main" depth="20 mm" mode="intersect"/>"#;
    let lower = r#"<hole id="lower" center="0.015 0.006" diameter="4 mm" depth="3 mm" side="-Z"/>"#;
    let pi = std::f64::consts::PI;
    let model = format!("{base}{top}{mirror}{intersect}{lower}");
    let mass = measure("trimmed", profile, &model);
    let remaining = 48. * 24. * 12. - 84. * pi;
    assert!((mass[0] - remaining).abs() < 1e-6, "{mass:?}");
    assert!(
        (mass[3] - (-72. * pi * 4. + 12. * pi * 4.5) / remaining).abs() < 1e-6,
        "{mass:?}"
    );

    let side = r#"<hole id="stud" center="0.008 -0.002" diameter="4 mm" depth="5 mm" side="+X"/>"#;
    for (name, feature, depth) in [
        ("side-pocket", side.to_owned(), 5.),
        (
            "side-through",
            side.replace("depth=\"5 mm\"", "depth=\"through\""),
            60.,
        ),
    ] {
        let mass = measure(name, profile, &format!("{base}{feature}"));
        assert!(
            (mass[0] - (60. * 36. * 12. - 4. * depth * pi)).abs() < 1e-6,
            "{mass:?}"
        );
    }

    let turned = measure(
        "turned-stock",
        r#"<sketch id="section" label="Section" plane="xz"><profile id="main">
             <rectangle x="4 mm" width="8 mm" height="20 mm"/>
           </profile></sketch>"#,
        r#"<box id="stock" size="0.06 0.036 0.012"/>
           <revolve id="turn" sketch="section" profile="main" axis="z" mode="intersect"/>"#,
    );
    assert!((turned[0] - 64. * 12. * pi).abs() < 1e-6, "{turned:?}");

    let tunnel = lower
        .replace("0.015 0.006", "0.01 0")
        .replace("3 mm", "9 mm");
    let no_op = profile.replace(
        "x=\"5 mm\" width=\"48 mm\" height=\"24 mm\"",
        "width=\"90 mm\" height=\"90 mm\"",
    );
    let shifted = profile.replace("x=\"5 mm\"", "x=\"100 mm\"");
    for (sketches, invalid, message) in [
        (
            profile,
            format!(
                "{base}{}",
                top.replace("depth=\"pocket\"", "depth=\"12 mm\"")
            ),
            "uninterrupted stock beyond its floor",
        ),
        (
            profile,
            format!("{base}{}", top.replace("0.01 0", "0.029 0")),
            "flat entry and uninterrupted stock",
        ),
        (
            profile,
            format!("{base}{top}{tunnel}"),
            "CAD feature 'lower': Blind hole needs a flat entry",
        ),
        (
            no_op.as_str(),
            format!("{base}{intersect}"),
            "The intersection must trim material",
        ),
        (
            shifted.as_str(),
            format!("{base}{intersect}"),
            "Sketch operation must leave one closed solid",
        ),
    ] {
        let (step, result) = export("invalid", sketches, &invalid);
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && stderr.contains(message),
            "{stderr}"
        );
        assert!(!step.exists());
    }
}

#[test]
#[ignore = "requires the Open Cascade worker"]
fn cad_pick_returns_exact_local_face_edge_and_bore_witnesses() {
    let directory = tempfile::tempdir().unwrap();
    let component = directory.path().join("component.xml");
    const SOURCE: &str = r#"<component schema="1" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u" name="Exact selections">
      <solid id="plate" geometry="cad" position="0.125 0 0"><cad>
        <box id="stock" size="0.06 0.04 0.012"/>
        <hole id="mount" center="0.014 0.008" diameter="6 mm" depth="through"/>
        <hole id="blind" center="-0.01 -0.008" diameter="4 mm" depth="4 mm"/>
      </cad></solid>
      <primary body="plate"/>
    </component>"#;
    fs::write(&component, SOURCE).unwrap();
    let pick = |kind, origin: [&str; 3], direction: [&str; 3], extra: &[&str]| {
        let output = cli()
            .args(["cad", "pick"])
            .arg(&component)
            .args(["--solid", "plate", "--kind", kind, "--origin"])
            .args(origin)
            .arg("--direction")
            .args(direction)
            .args(extra)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["frame"], "solid");
        assert_eq!(report["solid"], "plate");
        report["hit"].clone()
    };
    let assert_point = |point: &serde_json::Value, expected: [f64; 3]| {
        for (actual, expected) in point.as_array().unwrap().iter().zip(expected) {
            assert!(
                (actual.as_f64().unwrap() - expected).abs() < 1e-10,
                "{point:?}"
            );
        }
    };
    let down = ["0", "0", "-2"];
    let face = pick("face", ["0", "0", "0.05"], down, &[]);
    assert_eq!(face["surface"], "plane");
    assert_point(&face["point_m"], [0., 0., 0.006]);
    assert_point(&face["normal"], [0., 0., 1.]);
    assert!((face["distance_m"].as_f64().unwrap() - 0.044).abs() < 1e-10);

    let edge = pick("edge", ["-0.02975", "0", "0.05"], down, &[]);
    assert_eq!(edge["curve"], "line");
    assert_point(&edge["point_m"], [-0.03, 0., 0.006]);
    let rim = pick("edge", ["0.0172", "0.008", "0.05"], down, &[]);
    assert_eq!(rim["curve"], "circle");
    assert_point(&rim["point_m"], [0.017, 0.008, 0.006]);
    assert!(pick("edge", ["-0.02975", "-0.01975", "0.05"], down, &[]).is_null());

    let center = ["0.014", "0.008", "0.05"];
    assert!(pick("face", center, down, &[]).is_null());
    let bore = pick("bore", center, down, &[]);
    assert_point(&bore["center_m"], [0.014, 0.008, 0.006]);
    assert_point(&bore["normal"], [0., 0., 1.]);
    assert!((bore["radius_m"].as_f64().unwrap() - 0.003).abs() < 1e-10);
    let blind = ["-0.01", "-0.008", "0.05"];
    assert_point(
        &pick("bore", blind, down, &[])["center_m"],
        [-0.01, -0.008, 0.006],
    );
    assert_point(
        &pick("face", blind, down, &[])["point_m"],
        [-0.01, -0.008, 0.002],
    );
    assert!(pick("bore", ["-0.01", "-0.008", "-0.05"], ["0", "0", "1"], &[]).is_null());
    assert!(pick("bore", center, down, &["--range", "0.03"]).is_null());

    let step = directory.path().join("plate.step");
    let output = cli()
        .args(["cad", "export"])
        .arg(&component)
        .args(["--solid", "plate", "--output"])
        .arg(&step)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    fs::write(
        &component,
        r#"<component schema="1" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u" name="Imported">
      <solid id="plate" geometry="step" asset="plate.step" scale="2" up="+Z" forward="+Y"/>
      <primary body="plate"/>
    </component>"#,
    )
    .unwrap();
    let bore = pick("bore", ["0.016", "-0.028", "0.05"], down, &[]);
    assert_point(&bore["center_m"], [0.016, -0.028, 0.012]);
    assert!((bore["radius_m"].as_f64().unwrap() - 0.006).abs() < 1e-10);

    fs::write(
        &component,
        r#"<component schema="1" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u" name="Cylinder">
      <solid id="plate" geometry="cylinder" radius="0.03" length="0.012"/>
      <primary body="plate"/>
    </component>"#,
    )
    .unwrap();
    assert!(pick("bore", ["0", "0", "0.05"], down, &[]).is_null());
}

fn step_mass_report(worker: &std::ffi::OsStr, file: &Path) -> Vec<f64> {
    let scratch = tempfile::tempdir().unwrap();
    let report = scratch.path().join("mass");
    let output = Command::new(worker)
        .arg("--prepare")
        .arg(file)
        .arg(scratch.path().join("mesh.glb"))
        .arg(&report)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    fs::read_to_string(report)
        .unwrap()
        .split_whitespace()
        .skip(1)
        .map(|value| value.parse().unwrap())
        .collect()
}

#[test]
#[ignore = "requires the Open Cascade worker and STEP fixture generator"]
fn cad_chamfer_and_fillet_follow_the_named_edge_through_rebuilds() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let worker = std::env::var_os("PHOXAL_STEP_IMPORTER").expect("Set PHOXAL_STEP_IMPORTER");
    let generator = std::env::var_os("PHOXAL_STEP_FIXTURES").expect("Set PHOXAL_STEP_FIXTURES");
    let fixtures = root.join("stock");
    let generated = Command::new(generator).arg(&fixtures).output().unwrap();
    assert!(generated.status.success(), "{generated:?}");
    let component = root.join("component.xml");
    let chamfer =
        r#"<chamfer id="bevel" feature="stock" distance="0.002"><edge planes="+Z -Y"/></chamfer>"#;
    let fillet =
        r#"<fillet id="round" feature="stock" radius="rounding"><edge planes="+Z -Y"/></fillet>"#;
    let write = |sketches: &str, base: &str, operations: &str| {
        write_cad_fixture(
            &component,
            "Edge reference",
            "plate",
            sketches,
            &format!("{base}{operations}"),
        );
    };
    let export = |destination: &Path| {
        cli()
            .args(["cad", "export"])
            .arg(&component)
            .args(["--solid", "plate", "--output"])
            .arg(destination)
            .output()
            .unwrap()
    };
    let properties = |name: &str| -> Vec<f64> {
        let destination = root.join(format!("{name}.step"));
        let result = export(&destination);
        assert!(result.status.success(), "{result:?}");
        step_mass_report(&worker, &destination)
    };
    let left = r#"<hole id="left" center="-0.015 0" diameter="0.006" depth="through"/>"#;
    let right = r#"<hole id="right" center="0.015 0" diameter="0.006" depth="through"/>"#;
    for (name, width_mm, height_mm, operations) in [
        ("first", 60., 12., format!("{left}{right}{chamfer}")),
        ("resized", 72., 16., format!("{right}{chamfer}{left}")),
    ] {
        let base = format!(
            r#"<box id="stock" size="{} 0.03 {}"/>"#,
            width_mm / 1000.,
            height_mm / 1000.
        );
        write("", &base, &operations);
        let mass = properties(name);
        let bevel = width_mm * 2.;
        let expected_volume = (width_mm * 30. - 18. * std::f64::consts::PI) * height_mm - bevel;
        let expected_y = bevel * (15. - 2. / 3.) / expected_volume;
        let expected_z = -bevel * (height_mm / 2. - 2. / 3.) / expected_volume;
        assert!((mass[0] - expected_volume).abs() < 1e-6, "{mass:?}");
        assert!((mass[2] - expected_y).abs() < 1e-6, "{mass:?}");
        assert!((mass[3] - expected_z).abs() < 1e-6, "{mass:?}");
    }

    let other_side = chamfer.replace("-Y", "+Y");
    let pi = std::f64::consts::PI;
    let rounded_area = |radius: f64| radius.powi(2) * (1. - pi / 4.);
    for (name, width, thickness, operations) in [
        (
            "rounded",
            60.,
            12.,
            format!("{left}{fillet}{right}{other_side}"),
        ),
        (
            "rounded-resized",
            72.,
            16.,
            format!("{right}{other_side}{fillet}{left}"),
        ),
    ] {
        let profiles = format!(
            r#"
          <cad_parameter name="width" value="{width} mm"/>
          <cad_parameter name="thickness" value="{thickness} mm"/>
          <sketch id="outline" label="Outline" plane="xy" offset="-thickness / 2"><profile id="main">
            <rectangle width="width" height="30 mm"/>
          </profile></sketch>"#
        );
        let base = r#"<parameter name="rounding" value="width / 40"/>
          <extrude id="stock" sketch="outline" profile="main" depth="thickness"/>"#;
        write(&profiles, base, &operations);
        let mass = properties(name);
        let expected =
            (width * 30. - 18. * pi) * thickness - width * (rounded_area(width / 40.) + 2.);
        assert!((mass[0] - expected).abs() < 1e-6, "{mass:?}");
    }

    let split_file = r#"<step id="stock" asset="stock/stock-edge-split.step"/>"#;
    let missing_file = r#"<step id="stock" asset="stock/stock-edge-missing.step"/>"#;
    let rejection = |feature: &str, expected: &str| {
        let destination = root.join("rejected.step");
        let failed = export(&destination);
        assert!(!failed.status.success());
        let error = String::from_utf8_lossy(&failed.stderr);
        assert!(
            error.contains(&format!("CAD feature '{feature}'")) && error.contains(expected),
            "{error}"
        );
        assert!(!destination.exists());
    };
    write("", split_file, chamfer);
    rejection("bevel", "ambiguous (2 matches)");
    let selected = chamfer.replace("planes=", "at=\"-0.02\" planes=");
    write("", split_file, &selected);
    let resolved = properties("resolved");
    assert!(
        (resolved[0] - (60. * 30. * 12. - 90. - 50.)).abs() < 1e-6,
        "{resolved:?}"
    );
    assert!(
        resolved[1] > 0.04,
        "The removed chamfer should be on the negative X segment: {resolved:?}"
    );
    let fixed_fillet = fillet.replace("rounding", "2 mm");
    write("", split_file, &fixed_fillet);
    rejection("round", "ambiguous (2 matches)");
    let selected_fillet = fixed_fillet.replace("planes=", "at=\"-0.02\" planes=");
    write("", split_file, &selected_fillet);
    let rounded = properties("resolved-fillet");
    assert!(
        (rounded[0] - (60. * 30. * 12. - 90. - 25. * rounded_area(2.))).abs() < 1e-6,
        "{rounded:?}"
    );
    assert!(rounded[1] > 0.01, "{rounded:?}");

    let add_second_edge =
        |feature: &str, child: &str| feature.replace("/></", &format!("/>{child}</"));
    let opposite_edge = r#"<edge planes="+Z +Y"/>"#;
    let box_base = r#"<box id="stock" size="0.06 0.03 0.012"/>"#;
    for (name, feature, removed_area) in [
        ("two-bevels", chamfer, 2.),
        ("two-rounds", fixed_fillet.as_str(), rounded_area(2.)),
    ] {
        write("", box_base, &add_second_edge(feature, opposite_edge));
        let mass = properties(name);
        assert!(
            (mass[0] - 60. * (30. * 12. - 2. * removed_area)).abs() < 1e-6,
            "{mass:?}"
        );
        assert!(
            mass[2].abs() < 1e-6,
            "Both edges must be treated symmetrically: {mass:?}"
        );
    }

    let positive_segment = r#"<edge planes="-Y +Z" at="0.02"/>"#;
    write(
        "",
        split_file,
        &add_second_edge(&selected, positive_segment),
    );
    let mass = properties("split-both-segments");
    assert!(
        (mass[0] - (60. * 30. * 12. - 90. - 100.)).abs() < 1e-6,
        "{mass:?}"
    );
    assert!(mass[1].abs() < 1e-6, "{mass:?}");

    write(
        "",
        split_file,
        &add_second_edge(&selected, r#"<edge planes="+Z -Y"/>"#),
    );
    rejection("bevel", "edge selection 2");
    write("", box_base, &add_second_edge(chamfer, positive_segment));
    rejection("bevel", "multiple references select the same edge");
    write(
        "",
        missing_file,
        &add_second_edge(&other_side, r#"<edge planes="+Z -Y"/>"#),
    );
    rejection("bevel", "edge selection 2");

    write(
        "",
        r#"<box id="stock" size="0.06 0.03 0.012"/>"#,
        &fixed_fillet.replace("2 mm", "20 mm"),
    );
    rejection("round", "fillet");
    write("", missing_file, &fixed_fillet);
    rejection("round", "edge reference is missing");
    let scene = root.join("scene.xml");
    fs::write(
        &scene,
        r#"<scene schema="1" uid="uid://bgsdl2qykjd5zloxlzuy2ag7eu" name="CAD capture">
      <environment gravity="0 0 -9.80665" ground="true" step_ns="2000000"/>
      <include id="plate" path="component.xml" ownership="owned" placement="free" position="0 0 0.03"/>
    </scene>"#,
    )
    .unwrap();
    let run = cli()
        .arg("run")
        .arg(scene)
        .args(["--steps", "1"])
        .env("PHOXAL_STATE_DIR", root.join("state"))
        .output()
        .unwrap();
    assert!(!run.status.success());
    assert!(
        String::from_utf8_lossy(&run.stderr)
            .contains("CAD feature 'round': edge reference is missing")
    );

    // The edges created by a treatment cannot replace the original stock edge.
    for (first, next, id) in [
        (chamfer, fixed_fillet.as_str(), "round"),
        (fixed_fillet.as_str(), chamfer, "bevel"),
    ] {
        write(
            "",
            r#"<box id="stock" size="0.06 0.03 0.012"/>"#,
            &format!("{first}{next}"),
        );
        rejection(id, "edge reference is missing");
    }
}

#[test]
#[ignore = "requires the Open Cascade worker"]
fn authored_cad_rebuilds_before_capture_and_refuses_invalid_features() {
    let directory = tempfile::tempdir().unwrap();
    let scene = directory.path().join("scene.xml");
    let component = directory.path().join("component.xml");
    let worker = std::env::var_os("PHOXAL_STEP_IMPORTER").expect("Set PHOXAL_STEP_IMPORTER");
    fs::write(
        &scene,
        r#"<scene schema="1" uid="uid://bgsdl2qykjd5zloxlzuy2ag7eu" name="CAD drop">
          <environment gravity="0 0 -9.80665" ground="true" step_ns="2000000"/>
          <include id="carriage" path="component.xml" ownership="owned"
                   placement="free" position="0 0 0.06"/>
        </scene>"#,
    )
    .unwrap();
    let plate = |height: f64, offset: f64| {
        fs::write(
            &component,
            format!(
                r#"<component schema="1" uid="uid://5xznrh2synb5jnc4vguhojdpha" name="Adapter">
                  <solid id="adapter" geometry="cad"><cad>
                    <box id="blank" size="0.06 0.03 {height}"/>
                    <hole id="shaft" center="0 0" diameter="0.01" depth="through"/>
                    <hole id="bolt" center="{offset} 0.005" diameter="0.004" depth="through"/>
                  </cad></solid>
                  <primary body="adapter"/>
                </component>"#
            ),
        )
        .unwrap();
    };
    let run = || {
        let mut command = cli();
        command
            .arg("run")
            .arg(&scene)
            .args(["--steps", "300"])
            .env("PHOXAL_STEP_IMPORTER", &worker)
            .env("PHOXAL_STATE_DIR", directory.path().join("app"));
        command.output().unwrap()
    };
    let success = |output: std::process::Output, expected_z: f64| {
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let body = &report["bodies"][0];
        assert_eq!(body["occurrence"], "carriage/adapter");
        let z = body["position_m"][2].as_f64().unwrap();
        assert!((z - expected_z).abs() < 0.001, "{z} versus {expected_z}");
        report
    };
    plate(0.012, 0.02);
    let original = success(run(), 0.006);
    let repeated = success(run(), 0.006);
    assert_eq!(original["configuration"], repeated["configuration"]);

    plate(0.024, 0.02);
    let rebuilt = success(run(), 0.012);
    assert_ne!(original["configuration"], rebuilt["configuration"]);

    for (offset, diagnostic) in [
        (0.03, "keep the bore inside the solid"),
        (0.001, "the bore touches or intersects an earlier bore"),
    ] {
        plate(0.024, offset);
        let rejected = run();
        assert!(!rejected.status.success());
        let message = String::from_utf8_lossy(&rejected.stderr);
        assert!(message.contains("CAD feature 'bolt'"), "{message}");
        assert!(message.contains(diagnostic), "{message}");
    }

    let base = directory.path().join("stock.step");
    let model = directory.path().join("stock-model");
    let write_base = |height| {
        fs::write(&model, format!("cad-v9\nbox stock 60 30 {height}\n")).unwrap();
        let output = std::process::Command::new(&worker)
            .arg("--evaluate")
            .arg(&model)
            .arg(directory.path().join("stock.glb"))
            .arg(directory.path().join("stock.mass"))
            .arg(&base)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        fs::read(&base).unwrap()
    };
    fs::write(
        &component,
        r#"<component schema="1" uid="uid://5xznrh2synb5jnc4vguhojdpha" name="Adapter">
          <solid id="adapter" geometry="cad"><cad>
            <step id="stock" asset="stock.step"/>
            <hole id="shaft" center="0 0" diameter="0.01" depth="through"/>
          </cad></solid>
          <primary body="adapter"/>
        </component>"#,
    )
    .unwrap();
    let base_bytes = write_base(12);
    let original = success(run(), 0.006);
    assert_eq!(fs::read(&base).unwrap(), base_bytes);
    assert_eq!(
        original["configuration"],
        success(run(), 0.006)["configuration"]
    );

    // Only the external file changes. Its bytes are tracked even if output geometry is identical.
    let remarked = String::from_utf8(base_bytes)
        .unwrap()
        .replace("phoxal.step", "renamed-stock.step");
    fs::write(&base, &remarked).unwrap();
    assert_ne!(
        original["configuration"],
        success(run(), 0.006)["configuration"]
    );
    assert_eq!(fs::read_to_string(&base).unwrap(), remarked);

    let thicker = write_base(24);
    assert_ne!(
        original["configuration"],
        success(run(), 0.012)["configuration"]
    );
    assert_eq!(fs::read(&base).unwrap(), thicker);
}

#[test]
fn controller_keeps_public_ports_for_external_callers() {
    let folder = tempfile::tempdir().unwrap();
    copy_light_panel_example(folder.path());
    let panel = folder.path().join("system.xml");
    let original = fs::read_to_string(&panel).unwrap();
    let validate = || cli().arg("validate").arg(&panel).output().unwrap();
    fs::write(
        &panel,
        original.replace("control.emitters.set", "control.public.set"),
    )
    .unwrap();
    let invalid = validate();
    assert!(!invalid.status.success());
    let diagnostics = String::from_utf8_lossy(&invalid.stderr);
    assert!(
        diagnostics.contains("its public ports are for callers of the System"),
        "{diagnostics}"
    );
    fs::write(
        &panel,
        original.replace(
            "</system>",
            "  <api id=\"lighting\" child=\"emitters\" api=\"self\"/>\n</system>",
        ),
    )
    .unwrap();
    let invalid = validate();
    assert!(!invalid.status.success());
    let diagnostics = String::from_utf8_lossy(&invalid.stderr);
    assert!(
        diagnostics.contains("unsupported source element"),
        "{diagnostics}"
    );
}

#[test]
fn saved_run_reports_canonical_battery_debit_until_depleted() {
    let folder = tempfile::tempdir().unwrap();
    fs::write(
        folder.path().join("component.xml"),
        r#"<component schema="1" uid="uid://5xznrh2synb5jnc4vguhojdpha" name="Battery and load">
  <solid id="housing" geometry="box" size="0.1 0.1 0.1"/>
  <primary body="housing"/>
  <battery id="cell" body="housing" capacity_j="1" initial_j="0.005" max_w="2" voltage="12"/>
  <contact_sensor id="load" body="housing" period_ns="2000000" freshness_ns="6000000" power_w="1"/>
</component>"#,
    )
    .unwrap();
    fs::write(
        folder.path().join("system.xml"),
        r#"<system schema="1" uid="uid://swfa4qrzdd5hnxjtzmi4tgcpum" name="Battery bench">
  <include id="pack" ownership="owned" path="component.xml"/>
  <primary child="pack"/>
</system>"#,
    )
    .unwrap();
    let scene = folder.path().join("scene.xml");
    fs::write(
        &scene,
        r#"<scene schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Battery bench scene">
  <environment gravity="0 0 0" step_ns="2000000" ground="false"/>
  <include id="bench" ownership="owned" path="system.xml"/>
</scene>"#,
    )
    .unwrap();
    for (steps, stored_j, interval_j, total_j) in [(1, 0.003, 0.002, 0.002), (3, 0., 0.001, 0.005)]
    {
        let output = cli()
            .arg("run")
            .arg(&scene)
            .args(["--steps", &steps.to_string()])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let batteries = report["batteries"].as_array().unwrap();
        assert_eq!(batteries.len(), 1, "{report}");
        let battery = &batteries[0];
        assert_eq!(battery["occurrence"], "bench/pack/cell");
        assert_eq!(battery["capacity_j"], 1.);
        assert_eq!(battery["nominal_voltage_v"], 12.);
        assert_eq!(battery["quality"], "estimated");
        assert_eq!(
            battery["interval"]["started_at_ns"],
            (steps - 1) * 2_000_000
        );
        assert_eq!(battery["interval"]["duration_ns"], 2_000_000);
        assert!((battery["stored_j"].as_f64().unwrap() - stored_j).abs() < 1e-12);
        assert!((battery["charge_fraction"].as_f64().unwrap() - stored_j).abs() < 1e-12);
        assert!((battery["interval"]["consumed_j"].as_f64().unwrap() - interval_j).abs() < 1e-12);
        assert!(
            (battery["interval"]["draw_w"].as_f64().unwrap() - interval_j / 0.002).abs() < 1e-12
        );
        assert_eq!(
            battery["estimated_time_remaining_s"].is_number(),
            stored_j > 0.
        );
        let power = &report["system_power"][0];
        assert_eq!(power["supply"], "modeled_battery");
        assert!((power["energy_consumed_j"].as_f64().unwrap() - total_j).abs() < 1e-12);
    }
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn authored_blinker_drives_the_mapped_component_in_a_managed_host() {
    let folder = tempfile::tempdir().unwrap();
    copy_fixture(
        &light_strip().join("blinker"),
        folder.path(),
        &[
            "scene.xml",
            "system.xml",
            "behaviors/blinker/behavior.xml",
            "behaviors/blinker/Cargo.toml",
            "behaviors/blinker/src/lib.rs",
            "emitter/component.xml",
            "emitter/driver/Cargo.toml",
            "emitter/driver/src/lib.rs",
            "emitter/driver/hardware/Cargo.toml",
            "emitter/driver/hardware/src/lib.rs",
        ],
    );
    let scene = folder.path().join("scene.xml");
    let run = |steps: u64| {
        let mut command = cli();
        command
            .arg("run")
            .arg(&scene)
            .arg("--steps")
            .arg(steps.to_string())
            .env("PHOXAL_BUILD_CACHE", folder.path().join("cache"))
            .env("CARGO_NET_OFFLINE", "true");

        command.output().unwrap()
    };
    for (steps, on) in [(251, false), (257, true), (376, true), (507, false)] {
        let output = run(steps);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let observed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(observed["time_ns"], steps * 2_000_000);
        assert_eq!(observed["host_transport"], "linux_vm");
        assert_eq!(observed["host_faults"], serde_json::json!([]));
        let lights = observed["lights"].as_array().unwrap();
        assert_eq!(lights.len(), 3);
        for light in lights {
            assert_eq!(light["current_on"], on, "{observed}");
            assert_eq!(light["energy_j"].as_f64().unwrap() > 0., on, "{observed}");
        }
    }

    let emitter = folder.path().join("emitter/component.xml");
    let original = fs::read_to_string(&emitter).unwrap();
    fs::write(
        &emitter,
        original
            .lines()
            .filter(|line| !line.contains("<battery "))
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
    let external = run(257);
    assert!(
        external.status.success(),
        "{}",
        String::from_utf8_lossy(&external.stderr)
    );
    let observed: serde_json::Value = serde_json::from_slice(&external.stdout).unwrap();
    assert_eq!(observed["host_faults"], serde_json::json!([]));
    let lights = observed["lights"].as_array().unwrap();
    assert_eq!(lights.len(), 3);
    assert!(
        lights.iter().all(|light| {
            light["current_on"] == true && light["energy_j"].as_f64().unwrap() > 0.
        })
    );
    let power = &observed["system_power"][0];
    assert_eq!(power["scope"], serde_json::json!(["strip"]));
    assert_eq!(power["supply"], "external");
    assert_eq!(power["quality"], "estimated");
    assert_eq!(power["duration_ns"], 2_000_000);
    assert!((power["draw_w"].as_f64().unwrap() - 0.405).abs() < 1e-10);
    fs::write(emitter, original).unwrap();

    let system = folder.path().join("system.xml");
    let xml = fs::read_to_string(&system).unwrap();
    fs::write(
        &system,
        xml.replace(
            "</system>",
            "  <connection id=\"second_light\" from=\"blinker.light.set\" to=\"emitters.light.set\"/>\n</system>",
        ),
    )
    .unwrap();
    let conflicting = cli().arg("validate").arg(&system).output().unwrap();
    let diagnostics = String::from_utf8_lossy(&conflicting.stderr);
    assert!(!conflicting.status.success());
    assert!(
        diagnostics.contains("this input already has a producer"),
        "{diagnostics}"
    );
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
#[ignore = "requires a provisioned Linux VM image and signed launcher"]
fn linux_vm_host_drives_three_emitters_and_releases_them_when_it_stalls() {
    host_drives_three_emitters_and_releases_them_when_it_stalls();
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn copy_vm_blinker(directory: &Path) {
    copy_fixture(
        &light_strip().join("blinker"),
        directory,
        &[
            "scene.xml",
            "system.xml",
            "behaviors/blinker/behavior.xml",
            "behaviors/blinker/Cargo.toml",
            "behaviors/blinker/src/lib.rs",
            "emitter/component.xml",
            "emitter/driver/Cargo.toml",
            "emitter/driver/src/lib.rs",
            "emitter/driver/hardware/Cargo.toml",
            "emitter/driver/hardware/src/lib.rs",
        ],
    );
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn managed_run_with_only_a_runtime_image_rejects_before_invoking_workstation_cargo() {
    use std::os::unix::fs::PermissionsExt as _;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let project = root.join("project");
    copy_vm_blinker(&project);
    let runtime = root.join("runtime");
    let tools = root.join("tools");
    fs::create_dir(&runtime).unwrap();
    fs::create_dir(&tools).unwrap();
    let launcher = root.join("launcher");
    for path in [runtime.join("disk"), runtime.join("efi"), launcher.clone()] {
        fs::File::create(path).unwrap();
    }
    let cargo = tools.join("cargo");
    fs::write(
        &cargo,
        "#!/bin/sh\n: > \"$PHOXAL_TEST_CARGO_LOG\"\nexit 1\n",
    )
    .unwrap();
    fs::set_permissions(&cargo, fs::Permissions::from_mode(0o700)).unwrap();
    let invoked = root.join("workstation-cargo-invoked");
    let output = cli()
        .env("PHOXAL_STATE_DIR", root.join("state"))
        .env("PHOXAL_BUILD_CACHE", root.join("cache"))
        .env("PHOXAL_LINUX_VM_IMAGE", &runtime)
        .env("PHOXAL_LINUX_VM_LAUNCHER", &launcher)
        .env_remove("PHOXAL_LINUX_VM_BUILD_IMAGE")
        .env("PHOXAL_TEST_CARGO_LOG", &invoked)
        .env("PATH", tools)
        .arg("run")
        .arg(project.join("scene.xml"))
        .args(["--steps", "1"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("The managed build environment is missing"),
        "{error}"
    );
    assert!(!invoked.exists());
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
#[ignore = "requires a provisioning-enabled Linux VM seed and its Ubuntu APT repositories"]
fn linux_vm_provisions_selected_runtime_packages_and_reuses_the_image() {
    let directory = tempfile::tempdir().unwrap();
    copy_vm_blinker(directory.path());
    let manifest = directory.path().join("behaviors/blinker/Cargo.toml");
    let original = fs::read_to_string(&manifest).unwrap();
    let require = |packages: &str| {
        fs::write(
            &manifest,
            format!(
                "{original}\n[package.metadata.phoxal.requirements.apt]\nruntime = [{packages}]\n"
            ),
        )
        .unwrap();
    };
    let hardware = directory.path().join("emitter/driver/hardware/Cargo.toml");
    let original_hardware = fs::read_to_string(&hardware).unwrap();
    fs::write(
        hardware,
        format!("{original_hardware}\n[package.metadata.phoxal.requirements.apt]\nruntime = [\"phoxal-intentionally-absent-hardware-package\"]\n"),
    )
    .unwrap();
    let source = directory.path().join("behaviors/blinker/src/lib.rs");
    let original_source = fs::read_to_string(&source).unwrap();
    let source_with_check = original_source
        .replace("#![no_std]", "#![no_std]\nextern crate std;")
        .replace(
            "let on = !self.on;",
            r#"let unexpected_network = std::fs::read_dir("/sys/class/net")
            .map_err(|_| Error::InvalidFrame)?
            .any(|entry| entry.is_ok_and(|link| link.file_name() != "lo"));
        if unexpected_network || !std::path::Path::new("/usr/include/xxhash.h").is_file() {
            return Err(Error::InvalidFrame);
        }
        let on = !self.on;"#,
        );
    assert_ne!(source_with_check, original_source);
    fs::write(&source, &source_with_check).unwrap();
    let cache = directory.path().join("cache");
    let run = || {
        cli()
            .arg("run")
            .arg(directory.path().join("scene.xml"))
            .args(["--steps", "257"])
            .env("PHOXAL_BUILD_CACHE", &cache)
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap()
    };
    let verify = |output: std::process::Output| {
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["host_faults"], serde_json::json!([]));
        assert!(
            report["lights"].as_array().is_some_and(|lights| {
                lights.len() == 3 && lights.iter().all(|light| light["current_on"] == true)
            }),
            "{report}"
        );
        report["configuration"].clone()
    };
    let images = || {
        fs::read_dir(cache.join("drivers/linux-images"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.is_dir())
            .collect::<std::collections::BTreeSet<_>>()
    };
    require(r#""libxxhash-dev""#);
    let first_run = verify(run());
    let initial_images = images();
    assert_eq!(initial_images.len(), 1);
    fs::write(
        &source,
        source_with_check.replace("!self.on", "!core::hint::black_box(self.on)"),
    )
    .unwrap();
    assert_ne!(verify(run()), first_run);
    assert_eq!(images(), initial_images);

    require(r#""libxxhash-dev", "xxhash""#);
    verify(run());
    let expanded_images = images();
    let added: Vec<_> = expanded_images.difference(&initial_images).collect();
    assert_eq!(added.len(), 1);
    let receipt = fs::read_to_string(added[0].join("packages.tsv")).unwrap();
    assert!(
        receipt
            .lines()
            .any(|line| line.starts_with("xxhash\t") || line.starts_with("xxhash:"))
    );

    require(r#""phoxal-intentionally-absent-runtime-package""#);
    let failure = run();
    assert!(!failure.status.success());
    let error = String::from_utf8_lossy(&failure.stderr);
    assert!(
        error.contains("phoxal-intentionally-absent-runtime-package"),
        "{error}"
    );
    assert_eq!(images(), expanded_images);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn copy_vm_builder_blinker(directory: &Path) -> String {
    copy_vm_blinker(directory);
    let blinker = directory.join("behaviors/blinker");
    let manifest = blinker.join("Cargo.toml");
    let original = fs::read_to_string(&manifest).unwrap();
    fs::write(
        &manifest,
        format!(
            r#"{original}
[package.metadata.phoxal.requirements.apt]
build = ["libxxhash-dev", "pkg-config"]
runtime = ["xxhash"]
"#
        ),
    )
    .unwrap();
    let hardware = directory.join("emitter/driver/hardware/Cargo.toml");
    let original = fs::read_to_string(&hardware).unwrap();
    fs::write(
        &hardware,
        format!(
            r#"{original}
[package.metadata.phoxal.requirements.apt]
build = ["phoxal-intentionally-absent-hardware-package"]
"#
        ),
    )
    .unwrap();
    let original_directory = blinker.canonicalize().unwrap();
    fs::write(blinker.join("build.rs"), format!(r#"
use std::{{env, fs, path::PathBuf, process::Command}};

fn main() {{
    assert_eq!(env!("CARGO_MANIFEST_DIR"), {original_directory:?});
    assert!(fs::read_dir("/sys/class/net").unwrap().all(|entry| entry.unwrap().file_name() == "lo"));
    assert!(Command::new("pkg-config").args(["--exists", "libxxhash"]).status().unwrap().success());
    println!("cargo:rerun-if-changed=probe.c");
    let probe = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("probe");
    assert!(Command::new("cc").args(["probe.c", "-lxxhash", "-o"]).arg(&probe).status().unwrap().success());
    let version = Command::new(probe).output().unwrap();
    assert!(version.status.success());
    println!("cargo:rustc-env=XXHASH_VERSION={{}}", String::from_utf8(version.stdout).unwrap().trim());
}}
"#)).unwrap();
    fs::write(
        blinker.join("probe.c"),
        r#"
#include <stdio.h>
#include <xxhash.h>
int main(void) { printf("%u\n", XXH_versionNumber()); return 0; }
"#,
    )
    .unwrap();
    let source = blinker.join("src/lib.rs");
    let authored = fs::read_to_string(&source)
        .unwrap()
        .replace("#![no_std]", "#![no_std]\nextern crate std;")
        .replace(
            "let on = !self.on;",
            r#"if env!("XXHASH_VERSION").parse::<u32>().unwrap_or_default() < 800
            || std::path::Path::new("/usr/include/xxhash.h").exists()
            || !std::path::Path::new("/usr/bin/xxhsum").is_file()
            || std::path::Path::new("/run/phoxal-build/input").exists()
        {
            return Err(Error::InvalidFrame);
        }
        let on = !self.on;"#,
        );
    fs::write(&source, &authored).unwrap();
    authored
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
#[ignore = "requires Apple Virtualization, the Linux Rust target, and Ubuntu and Rust distribution access"]
fn first_managed_run_prepares_and_reuses_both_seeds() {
    let directory = tempfile::tempdir().unwrap();
    let state = directory.path().join("state");
    let cache = directory.path().join("cache");
    let fixture = directory.path().join("project");
    copy_vm_builder_blinker(&fixture);
    let studio = || {
        let mut cmd = cli();
        cmd.env("PHOXAL_STATE_DIR", &state)
            .env("PHOXAL_BUILD_CACHE", &cache)
            .env_remove("PHOXAL_LINUX_VM_LAUNCHER")
            .env_remove("PHOXAL_LINUX_VM_IMAGE")
            .env_remove("PHOXAL_LINUX_VM_BUILD_IMAGE");
        cmd
    };
    let invalid = directory.path().join("unverified.img");
    fs::write(&invalid, b"not an Ubuntu image").unwrap();
    let rejected = studio()
        .arg("setup-linux-vm")
        .arg("--ubuntu-image")
        .arg(&invalid)
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("pinned image"));
    assert!(
        fs::read_dir(state.join("linux-vm"))
            .unwrap()
            .all(|entry| !entry.unwrap().path().is_dir())
    );

    let setup = || {
        let mut cmd = studio();
        cmd.arg("setup-linux-vm");
        if let Some(cached) = std::env::var_os("PHOXAL_TEST_UBUNTU_IMAGE") {
            cmd.arg("--ubuntu-image").arg(cached);
        }
        let output = cmd.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let preinstalled = std::env::var_os("PHOXAL_TEST_UBUNTU_IMAGE").map(|_| setup());
    let run = || {
        studio()
            .arg("run")
            .arg(fixture.join("scene.xml"))
            .args(["--steps", "257"])
            .output()
            .unwrap()
    };
    let output = run();
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{error}");
    if preinstalled.is_none() {
        assert!(error.contains("0 of 617 MB"), "{error}");
        assert!(error.contains("617 of 617 MB"), "{error}");
    }
    let receipt = setup();
    assert_eq!(receipt["status"], "ready");
    assert_eq!(receipt["reused"], true);
    let installed = Path::new(receipt["installation"].as_str().unwrap());
    for path in [
        "phoxal-vz-host",
        "runtime/disk",
        "runtime/efi",
        "builder/disk",
        "builder/efi",
    ] {
        assert!(installed.join(path).is_file(), "{path}");
    }

    let repeat = run();
    assert!(
        repeat.status.success(),
        "{}",
        String::from_utf8_lossy(&repeat.stderr)
    );
    assert!(!String::from_utf8_lossy(&repeat.stderr).contains("Preparing the build environment"));
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["host_transport"], "linux_vm");
    assert_eq!(report["host_faults"], serde_json::json!([]));
    assert!(
        report["lights"]
            .as_array()
            .is_some_and(|lights| lights.len() == 3
                && lights.iter().all(|light| light["current_on"] == true)),
        "{report}"
    );
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
#[ignore = "requires separate runtime and Linux Cargo builder seeds"]
fn linux_vm_builds_cargo_with_apt_tools_and_reuses_its_native_cache() {
    let directory = tempfile::tempdir().unwrap();
    let authored = copy_vm_builder_blinker(directory.path());
    let source = directory.path().join("behaviors/blinker/src/lib.rs");
    let cache = directory.path().join("cache");
    let run = || {
        let output = cli()
            .arg("run")
            .arg(directory.path().join("scene.xml"))
            .args(["--steps", "257"])
            .env("PHOXAL_BUILD_CACHE", &cache)
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stderr),
            String::from_utf8_lossy(&output.stdout)
        );
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["host_faults"], serde_json::json!([]));
        assert!(
            report["lights"].as_array().is_some_and(|lights| {
                lights.len() == 3 && lights.iter().all(|light| light["current_on"] == true)
            }),
            "{report}"
        );
        assert_eq!(report["cargo_builds"]["artifact_counts_complete"], true);
        (
            report["cargo_builds"]["rebuilt_artifacts"]
                .as_u64()
                .unwrap(),
            report["cargo_builds"]["rustc_commands"].as_u64().unwrap(),
        )
    };
    let (cold, invoked) = run();
    assert_eq!(invoked, 1);
    assert!(
        cold > 2,
        "cold Linux Cargo build reported {cold} changed artifacts"
    );
    assert_eq!(
        run(),
        (0, 0),
        "unchanged Run invoked the Linux Cargo builder"
    );
    fs::write(
        &source,
        authored.replace("!self.on", "!core::hint::black_box(self.on)"),
    )
    .unwrap();
    let (edited, invoked) = run();
    assert_eq!(invoked, 1);
    assert!((1..cold).contains(&edited), "edited {edited}, cold {cold}");
}

fn host_drives_three_emitters_and_releases_them_when_it_stalls() {
    let directory = tempfile::tempdir().unwrap();
    let fixture = light_strip();
    let custom = custom_light_driver();
    let world = directory.path().join("scene.xml");
    copy_fixture(
        &fixture,
        directory.path(),
        &["scene.xml", "system.xml", "emitter/component.xml"],
    );
    copy_fixture(
        &custom,
        &directory.path().join("emitter/driver"),
        &[
            "Cargo.toml",
            "src/lib.rs",
            "hardware/Cargo.toml",
            "hardware/src/lib.rs",
            "simulation/Cargo.toml",
            "simulation/src/lib.rs",
        ],
    );
    let component = directory.path().join("emitter/component.xml");
    let source = fs::read_to_string(&component).unwrap();
    let check_component = || {
        cli()
            .arg("check")
            .arg(&component)
            .env("PHOXAL_BUILD_CACHE", directory.path().join("cache"))
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap()
    };
    let conflict = check_component();
    assert!(!conflict.status.success());
    assert!(String::from_utf8_lossy(&conflict.stderr).contains("Use custom_port"));
    let (before, mappings) = source.split_once("  <simulation>").unwrap();
    let (_, after) = mappings.split_once("</simulation>\n").unwrap();
    fs::write(&component, format!("{before}{after}")).unwrap();
    let system = directory.path().join("system.xml");
    let source = fs::read_to_string(&system).unwrap();
    let (before, _) = source.split_once("  <controller>").unwrap();
    fs::write(&system, format!("{before}</system>\n")).unwrap();
    let hardware = directory.path().join("emitter/driver/hardware/Cargo.toml");
    let hardware_manifest = fs::read_to_string(&hardware).unwrap();
    fs::write(
        &hardware,
        format!("{hardware_manifest}\nphoxal-test-unavailable-hardware-dependency = \"0.0.0\"\n"),
    )
    .unwrap();
    let hardware_only = hardware.parent().unwrap().join("hardware-image.bin");
    fs::File::create(&hardware_only)
        .unwrap()
        .set_len(65 * 1024 * 1024)
        .unwrap();
    let simulation_dir = directory
        .path()
        .join("emitter/driver/simulation")
        .canonicalize()
        .unwrap();
    fs::write(
        simulation_dir.join("build.rs"),
        format!(
            "fn main() {{ assert_eq!(env!(\"CARGO_MANIFEST_DIR\"), {:?}); }}\n",
            simulation_dir.to_str().unwrap()
        ),
    )
    .unwrap();
    let run = |steps: &str, diagnostics: bool| {
        let mut command = cli();
        command
            .arg("run")
            .arg(&world)
            .args(["--steps", steps])
            .env("PHOXAL_BUILD_CACHE", directory.path().join("cache"))
            .env("CARGO_NET_OFFLINE", "true");

        if diagnostics {
            command.arg("--diagnostics");
        }
        command.output().unwrap()
    };

    let native = run("254", false);
    assert!(
        native.status.success(),
        "{}",
        String::from_utf8_lossy(&native.stderr)
    );
    let native: serde_json::Value = serde_json::from_slice(&native.stdout).unwrap();
    assert_eq!(native["host_transport"], "linux_vm");
    assert_eq!(native["time_ns"], 508_000_000);
    assert_eq!(native["host_faults"], serde_json::json!([]));
    let lights = native["lights"].as_array().unwrap();
    assert_eq!(lights.len(), 3);
    assert!(lights.iter().all(|light| {
        light["occurrence"]
            .as_str()
            .is_some_and(|path| path.starts_with("strip/emitters/"))
    }));
    assert!(
        lights
            .iter()
            .all(|light| light["current_on"] == true && light["energy_j"].as_f64().unwrap() > 0.)
    );

    let check = check_component();
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );

    let source = directory
        .path()
        .join("emitter/driver/simulation/src/lib.rs");
    let authored = fs::read_to_string(&source).unwrap();
    let stalled = authored
        .replace(
            "STALL_AT_NS: Option<u64> = None",
            "STALL_AT_NS: Option<u64> = Some(520_000_000)",
        )
        .replace(
            "self.previous = now;",
            r#"self.previous = now;
        if context.now_ns() == 510_000_000 {
            context.log(phoxal::driver::Level::Info, "Last healthy tick")?;
        }"#,
        );
    assert_ne!(stalled, authored);
    fs::write(&source, stalled).unwrap();
    let fault = run("266", true);
    assert!(!fault.status.success());
    let fault: serde_json::Value = serde_json::from_slice(&fault.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&fault.stderr)));
    assert_eq!(fault["status"], "faulted");
    assert_eq!(fault["host_faults"][0]["time_ns"], 520_000_000);
    assert!(
        fault["host_faults"][0]["message"]
            .as_str()
            .unwrap()
            .contains("deadline")
    );
    let lights = fault["lights"].as_array().unwrap();
    assert_eq!(lights.len(), 3);
    assert!(lights.iter().all(|light| light["current_on"] == false
        && light["request_active"] == false
        && light["energy_j"] == 0.));

    let logs = fault["driver_logs"].as_array().unwrap();
    let last_healthy = logs
        .iter()
        .find(|entry| entry["message"] == "Last healthy tick")
        .expect("Expected the last healthy Driver log");
    assert_eq!(last_healthy["time_ns"], 510_000_000);
    assert_eq!(last_healthy["host"], fault["host_faults"][0]["host"]);
    assert_eq!(fault["dropped_driver_logs"], 0);

    fs::write(&source, "compile_error!(\"broken authored simulation\");").unwrap();
    let broken = run("1", false);
    assert!(!broken.status.success());
    let errors = String::from_utf8_lossy(&broken.stderr);
    assert!(errors.contains("broken authored simulation"), "{errors}");
    assert!(
        errors.contains(source.canonicalize().unwrap().to_str().unwrap()),
        "{errors}"
    );
    assert!(!directory.path().join("emitter/driver/Cargo.lock").exists());
    assert!(!directory.path().join("emitter/driver/target").exists());
}

#[test]
#[ignore = "requires the managed Linux builder"]
fn mapped_component_check_requires_its_exact_typed_provider() {
    let directory = tempfile::tempdir().unwrap();
    copy_fixture(
        &light_strip().join("emitter"),
        directory.path(),
        &[
            "component.xml",
            "driver/Cargo.toml",
            "driver/src/lib.rs",
            "driver/hardware/Cargo.toml",
            "driver/hardware/src/lib.rs",
        ],
    );
    let hardware = directory.path().join("driver/hardware/Cargo.toml");
    let manifest = fs::read_to_string(&hardware).unwrap();
    fs::write(
        &hardware,
        format!("{manifest}\nphoxal-test-unavailable-hardware-dependency = \"0.0.0\"\n"),
    )
    .unwrap();
    let component = directory.path().join("component.xml");
    let check = || {
        let output = cli()
            .arg("check")
            .arg(&component)
            .env("PHOXAL_BUILD_CACHE", directory.path().join("cache"))
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap();
        (
            output.status.success(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    };
    let (ok, output) = check();
    assert!(ok, "{output}");
    let api = directory.path().join("driver/src/lib.rs");
    let source = fs::read_to_string(&api).unwrap();
    fs::write(&api, source.replace("LightServer", "LightClient")).unwrap();
    let (ok, output) = check();
    assert!(
        !ok && output.contains("expected `&CommandIn<SetLight>`"),
        "{output}"
    );

    fs::write(
        &api,
        source.replace(
            "pub light: LightServer,",
            "pub light: LightServer, pub other: LightServer,",
        ),
    )
    .unwrap();
    let (ok, output) = check();
    assert!(
        !ok && output.contains("Every public Driver port needs a simulation provider"),
        "{output}"
    );

    fs::write(&api, source).unwrap();
    let authored = fs::read_to_string(&component).unwrap();
    let (before, mappings) = authored.split_once("  <simulation>").unwrap();
    let (_, after) = mappings.split_once("</simulation>\n").unwrap();
    fs::write(&component, format!("{before}{after}")).unwrap();
    let (ok, output) = check();
    assert!(
        !ok && output.contains("needs a simulation provider"),
        "{output}"
    );
    assert!(!directory.path().join("driver/Cargo.lock").exists());
    assert!(!directory.path().join("driver/target").exists());
}

#[test]
#[ignore = "includes Component compilation checks in the managed Linux builder"]
fn mapped_button_preserves_sample_identity_and_drives_the_light_after_a_physical_press() {
    let directory = tempfile::tempdir().unwrap();
    let example = crate::test_data::path("examples/getting-started/button-indicator");
    copy_fixture(
        &example,
        directory.path(),
        &[
            "scene.xml",
            "environment.scene.xml",
            "scenario.xml",
            "system.xml",
            "component/component.xml",
            "component/driver/Cargo.toml",
            "component/driver/src/lib.rs",
            "component/driver/hardware/Cargo.toml",
            "component/driver/hardware/src/lib.rs",
            "behaviors/indicator/behavior.xml",
            "behaviors/indicator/Cargo.toml",
            "behaviors/indicator/src/lib.rs",
            "tests/press_and_release/Cargo.toml",
            "tests/press_and_release/src/lib.rs",
        ],
    );
    let behavior = directory.path().join("behaviors/indicator/src/lib.rs");
    let authored = fs::read_to_string(&behavior).unwrap();
    let measured = authored
        .replace(
            "    ports: Ports,\n}",
            "    ports: Ports,\n    previous: Option<core::time::Duration>,\n}",
        )
        .replace("Self { ports }", "Self { ports, previous: None }")
        .replace(
            "fn refresh(&mut self)",
            "fn refresh(&mut self, ctx: &phoxal::behavior::Context)",
        )
        .replace(
            "        let on = sample.value.pressed;",
            r#"        if !sample.published_at.as_millis().is_multiple_of(8)
            || ctx.now() - sample.published_at >= core::time::Duration::from_millis(12)
            || self.previous.is_some_and(|previous| sample.published_at <= previous)
        {
            return Err(Error::InvalidFrame);
        }
        self.previous = Some(sample.published_at);
        let on = sample.value.pressed;"#,
        );
    assert_ne!(authored, measured);
    fs::write(&behavior, measured).unwrap();

    let file = directory.path().join("native.json");
    let mut command = cli();
    command
        .arg("test")
        .arg(directory.path().join("scenario.xml"))
        .arg("--report")
        .arg(&file)
        .env("CARGO_NET_OFFLINE", "true")
        .env("PHOXAL_BUILD_CACHE", directory.path().join("cache"))
        .env("PHOXAL_STATE_DIR", directory.path().join("state"));

    let output = command.output().unwrap();
    let body = fs::read_to_string(&file)
        .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stderr)));
    assert!(output.status.success(), "{body}");
    let report: serde_json::Value = serde_json::from_str(&body).unwrap();
    let result = &report["results"][0];
    assert_eq!(result["status"], "Passed", "{result}");
    for (assertion, label) in result["assertions"].as_array().unwrap().iter().zip([
        "Indicator starts off",
        "Physical press lights the indicator",
        "Physical release turns the indicator off",
    ]) {
        assert_eq!(assertion["assertion"]["name"], label);
        assert_eq!(assertion["assertion"]["passed"], true, "{assertion}");
    }
    assert_eq!(result["assertions"].as_array().unwrap().len(), 3);
    assert_eq!(result["host_transport"], "linux_vm");

    let api = directory.path().join("component/driver/src/lib.rs");
    let source = fs::read_to_string(&api).unwrap();
    fs::write(&api, source.replace("ButtonServer", "ButtonClient")).unwrap();
    let rejected = cli()
        .arg("check")
        .arg(directory.path().join("component/component.xml"))
        .env("CARGO_NET_OFFLINE", "true")
        .env("PHOXAL_BUILD_CACHE", directory.path().join("cache"))
        .output()
        .unwrap();
    let diagnostic = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        !rejected.status.success() && diagnostic.contains("expected `&StateOut<ButtonState>`"),
        "{diagnostic}"
    );
}

#[test]
#[ignore = "includes Component compilation checks in the managed Linux builder"]
fn mixed_motor_component_preserves_command_lifetimes_and_provider_authority() {
    let directory = tempfile::tempdir().unwrap();
    let example = crate::test_data::path("examples/getting-started/motor-encoder");
    copy_fixture(
        &example,
        directory.path(),
        &[
            "scene.xml",
            "environment.scene.xml",
            "scenario.xml",
            "system.xml",
            "component/component.xml",
            "component/driver/Cargo.toml",
            "component/driver/src/lib.rs",
            "component/driver/hardware/Cargo.toml",
            "component/driver/hardware/src/lib.rs",
            "behaviors/exercise/behavior.xml",
            "behaviors/exercise/Cargo.toml",
            "behaviors/exercise/src/lib.rs",
            "tests/motor_response/Cargo.toml",
            "tests/motor_response/src/lib.rs",
            "component/driver/simulation/Cargo.toml",
            "component/driver/simulation/src/lib.rs",
        ],
    );
    let studio = || {
        let mut command = cli();
        command
            .env("CARGO_NET_OFFLINE", "true")
            .env("PHOXAL_BUILD_CACHE", directory.path().join("cache"))
            .env("PHOXAL_STATE_DIR", directory.path().join("state"));
        command
    };
    let hardware = directory
        .path()
        .join("component/driver/hardware/Cargo.toml");
    let manifest = fs::read_to_string(&hardware).unwrap();
    fs::write(
        &hardware,
        format!("{manifest}\nphoxal-test-unavailable-hardware-dependency = \"0.0.0\"\n"),
    )
    .unwrap();
    let report_file = directory.path().join("native.json");
    let mut test = studio();
    test.arg("test")
        .arg(directory.path().join("scenario.xml"))
        .arg("--report")
        .arg(&report_file);

    let output = test.output().unwrap();
    let body = fs::read_to_string(&report_file)
        .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stderr)));
    assert!(output.status.success(), "{body}");
    let report: serde_json::Value = serde_json::from_str(&body).unwrap();
    let result = &report["results"][0];
    assert_eq!(result["status"], "Passed", "{result}");
    assert_eq!(result["host_transport"], "linux_vm");
    let assertions = result["assertions"].as_array().unwrap();
    assert_eq!(assertions.len(), 5);
    assert!(
        assertions
            .iter()
            .all(|check| check["assertion"]["passed"] == true)
    );

    for (steps, expected) in [(68, Some(6.)), (69, None), (90, Some(0.)), (211, None)] {
        let mut run = studio();
        run.arg("run")
            .arg(directory.path().join("scene.xml"))
            .args(["--steps", &steps.to_string()]);

        let output = run.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["time_ns"], steps * 2_000_000);
        assert!(
            report["host_faults"].as_array().unwrap().is_empty(),
            "{report}"
        );
        let motors = report["actuation"].as_array().unwrap();
        assert_eq!(motors.len(), 1, "{report}");
        let target = &motors[0]["target"];
        if let Some(velocity) = expected {
            assert_eq!(target["mode"], "Velocity", "{report}");
            assert_eq!(target["value"], velocity, "{report}");
        } else {
            assert!(target.is_null(), "{report}");
            assert_eq!(motors[0]["applied_effort"], 0., "{report}");
        }
    }

    let component = directory.path().join("component/component.xml");
    let check_component = || {
        cli()
            .arg("check")
            .arg(&component)
            .env("CARGO_NET_OFFLINE", "true")
            .env("PHOXAL_BUILD_CACHE", directory.path().join("cache"))
            .output()
            .unwrap()
    };
    let xml = fs::read_to_string(&component).unwrap();
    fs::write(
        &component,
        xml.replace(
            r#"      <servo velocity_gain="0.4" position_gain="4"/>"#,
            "",
        ),
    )
    .unwrap();
    let output = check_component();
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success() && diagnostic.contains("needs a velocity servo"),
        "{diagnostic}"
    );
    fs::write(
        &component,
        xml.replace(r#"    <custom_port port="health.state"/>"#, ""),
    )
    .unwrap();
    let output = check_component();
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success()
            && diagnostic.contains("Every public Driver port needs a simulation provider"),
        "{diagnostic}"
    );

    fs::write(
        &component,
        xml.replace(
            r#"<custom_port port="health.state"/>"#,
            r#"<custom_port port="motor.velocity"/>"#,
        ),
    )
    .unwrap();
    let output = studio().arg("validate").arg(&component).output().unwrap();
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success()
            && diagnostic.contains("this port already has a simulation provider"),
        "{diagnostic}"
    );
    fs::write(&component, xml).unwrap();

    let provider = directory
        .path()
        .join("component/driver/simulation/src/lib.rs");
    let authored = fs::read_to_string(&provider).unwrap();
    fs::write(
        &provider,
        authored.replace(
            "        let supply = ",
            r#"        // Attempt a write before the first motor command reaches the mapping.
        let _ = phoxal::physical::RotationalActuation::binding("shaft")
            .request_velocity(context, phoxal::api::AngularVelocity(0.));
        let supply = "#,
        ),
    )
    .unwrap();
    let mut run = studio();
    run.arg("run")
        .arg(directory.path().join("scene.xml"))
        .args(["--steps", "6"]);

    let output = run.output().unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stderr)));
    assert!(
        report["host_faults"][0]["message"]
            .as_str()
            .is_some_and(|message| message.contains("Authority")),
        "{report}"
    );
    assert!(report["actuation"][0]["target"].is_null(), "{report}");
}

#[test]
#[ignore = "requires the managed Linux builder"]
fn declarative_controller_routes_the_drivetrain_command_and_telemetry() {
    let directory = tempfile::tempdir().unwrap();
    let repository = crate::test_data::path("");
    let example = "examples/robotics/differential-drive";
    let behavior = "library/behaviors/differential-drive";
    let example_copy = directory.path().join(example);
    copy_fixture(
        &repository.join(example),
        &example_copy,
        &[
            "system.xml",
            "scene.xml",
            "environment.scene.xml",
            "scenario.xml",
            "component.xml",
            "barrier/component.xml",
            "barrier/geometry/component.xml",
            "electronics/component.xml",
            "wheel/component.xml",
            "wheel/driver/Cargo.toml",
            "wheel/driver/src/lib.rs",
            "wheel/driver/hardware/Cargo.toml",
            "wheel/driver/hardware/src/lib.rs",
            "tests/drive/Cargo.toml",
            "tests/drive/src/lib.rs",
        ],
    );
    copy_fixture(
        &repository.join(behavior),
        &directory.path().join(behavior),
        &[
            "drive-api/Cargo.toml",
            "drive-api/src/lib.rs",
            "motion/behavior.xml",
            "motion/Cargo.toml",
            "motion/src/lib.rs",
            "odometry/behavior.xml",
            "odometry/Cargo.toml",
            "odometry/src/lib.rs",
        ],
    );
    let studio = || {
        let mut command = cli();
        command
            .env("CARGO_NET_OFFLINE", "true")
            .env("PHOXAL_BUILD_CACHE", directory.path().join("cache"))
            .env("PHOXAL_STATE_DIR", directory.path().join("state"));
        command
    };
    let system = example_copy.join("system.xml");
    let output = cli()
        .arg("check")
        .arg(&system)
        .env("CARGO_NET_OFFLINE", "true")
        .env("PHOXAL_BUILD_CACHE", directory.path().join("cache"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let scene = example_copy.join("scene.xml");
    let scenario = example_copy.join("scenario.xml");
    let system_xml = fs::read_to_string(&system).unwrap();
    let layout = studio()
        .arg("run")
        .arg(&scene)
        .args(["--steps", "1"])
        .output()
        .unwrap();
    assert!(layout.status.success(), "{layout:?}");
    let layout: serde_json::Value = serde_json::from_slice(&layout.stdout).unwrap();
    assert_eq!(layout["body_layout"]["authored_solids"], 9);
    assert_eq!(layout["body_layout"]["solver_bodies"], 6);
    let run = |name: &str| {
        let report = directory.path().join(format!("{name}.json"));
        let mut command = studio();
        command
            .arg("test")
            .arg(&scenario)
            .arg("--report")
            .arg(&report);

        let output = command.output().unwrap();
        let report = fs::read_to_string(report)
            .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stderr)));
        let document: serde_json::Value = serde_json::from_str(&report).unwrap();
        (output.status.success(), document["results"][0].clone())
    };
    let (passed, result) = run("native");
    assert!(passed, "{result}");
    assert_eq!(result["host_transport"], "linux_vm");
    let assertions = result["assertions"].as_array().unwrap();
    assert_eq!(assertions.len(), 7);
    assert!(
        assertions
            .iter()
            .all(|check| check["assertion"]["passed"] == true)
    );
    let observed = (
        result["joint_trace"].clone(),
        result["sensor_trace"].clone(),
    );
    assert!(observed.0.is_string() && observed.1.is_string());

    fs::write(
        &system,
        system_xml.replace(
            "</system>",
            r#"  <connection id="second_producer" from="odometry.estimate" to="motion.drive"/>
</system>"#,
        ),
    )
    .unwrap();
    let (passed, rejected) = run("second-producer");
    assert!(!passed, "{rejected}");
    assert!(
        rejected["detail"]
            .as_str()
            .unwrap()
            .contains("has a second producer for drive"),
        "{rejected}"
    );
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn consolidated_contacts_support_the_obstacle_and_retain_the_egg() {
    let repository = crate::test_data::path("");
    let directory = tempfile::tempdir().unwrap();
    for (example, source, seeds, contact_check) in [
        (
            "scenario-interventions",
            "examples/robotics/controlled-rover/interventions.scenario.xml",
            &[1_u64, 2, 3, 4, 5][..],
            "initial obstacle makes actual contact",
        ),
        (
            "egg-grip",
            "library/systems/robots/ur5e-electric/egg-grip.scenario.xml",
            &[1][..],
            "Egg lifted and was retained",
        ),
    ] {
        let report = directory.path().join(format!("{example}.json"));
        let seed_arg = seeds
            .iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let output = cli()
            .arg("test")
            .arg(repository.join(source))
            .args(["--seed", &seed_arg, "--report"])
            .arg(&report)
            .env("CARGO_NET_OFFLINE", "true")
            .env("PHOXAL_BUILD_CACHE", directory.path().join("build"))
            .output()
            .unwrap();
        let document: serde_json::Value =
            serde_json::from_reader(fs::File::open(&report).unwrap_or_else(|error| {
                panic!(
                    "{example}: {error}: {}",
                    String::from_utf8_lossy(&output.stderr)
                )
            }))
            .unwrap();
        let cases = document["results"].as_array().unwrap();
        assert_eq!(cases.len(), seeds.len(), "{example}");
        for (case, seed) in cases.iter().zip(seeds) {
            assert_eq!(case["seed"], *seed);
            assert_eq!(case["status"], "Passed", "{example}, seed {seed}: {case}");
            assert!(
                case["assertions"].as_array().unwrap().iter().any(|check| {
                    check["assertion"]["name"] == contact_check
                        && check["assertion"]["passed"] == true
                }),
                "{example}, seed {seed}: missing successful check {contact_check}"
            );
        }
        assert!(output.status.success(), "{output:?}");
    }
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn a_declarative_controller_can_publish_commands_directly_to_a_mapped_component() {
    let directory = tempfile::tempdir().unwrap();
    copy_fixture(
        &light_strip().join("panel"),
        directory.path(),
        &[
            "scene.xml",
            "environment.scene.xml",
            "scenario.xml",
            "system.xml",
            "emitter/component.xml",
            "emitter/driver/Cargo.toml",
            "emitter/driver/src/lib.rs",
            "emitter/driver/hardware/Cargo.toml",
            "emitter/driver/hardware/src/lib.rs",
            "tests/light_panel/Cargo.toml",
        ],
    );
    let system = directory.path().join("system.xml");
    let xml = fs::read_to_string(&system).unwrap();
    let (structure, _) = xml.split_once("  <controller").unwrap();
    fs::write(
        &system,
        format!(
            "{structure}  <controller>\n    <export_port port=\"set\" target=\"emitters.light.set\"/>\n  </controller>\n</system>\n"
        ),
    )
    .unwrap();
    let scenario = directory.path().join("scenario.xml");
    let xml = fs::read_to_string(&scenario).unwrap();
    let (source, _) = xml
        .split_once("  <connection id=\"sample_requested\"")
        .unwrap();
    fs::write(&scenario, format!("{source}</scenario>\n")).unwrap();
    let program = directory.path().join("tests/light_panel/src/lib.rs");
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    fs::write(
        program,
        r#"#![no_std]

use core::time::Duration;
use phoxal::{api::Error, capabilities::light::{LightClient, SetLight}, scenario::ScenarioContext};

#[phoxal::ports]
pub struct Ports {
    pub panel: LightClient,
}

#[phoxal::scenario(ports = Ports)]
async fn light_panel(ctx: ScenarioContext) -> Result<(), Error> {
    let case = world::body(&["strip", "emitters"], "case")?;
    let light = world::light(&["strip", "emitters"], "left")?;
    ctx.wait_until(Duration::from_millis(20)).await?;
    ctx.at_boundary(|boundary| world::ports(boundary).panel.set.send(SetLight { on: true, effect_ms: 100 }))?;
    ctx.wait_until(Duration::from_millis(42)).await?;
    let light = ctx.wait_for(|boundary| boundary.light_at(light, case, [-0.04, 0., 0.05], [0., 0., -1.])).await?;
    ctx.check("Mapped emitter receives the public command", light.on && light.direct_lux > 0., "Light turned on.")
}
"#,
    )
    .unwrap();
    let report = directory.path().join("report.json");
    let output = cli()
        .arg("test")
        .arg(&scenario)
        .arg("--report")
        .arg(&report)
        .env("CARGO_NET_OFFLINE", "true")
        .env("PHOXAL_BUILD_CACHE", directory.path().join("cache"))
        .env("PHOXAL_STATE_DIR", directory.path().join("state"))
        .output()
        .unwrap();
    let body = fs::read_to_string(&report)
        .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stderr)));
    assert!(output.status.success(), "{body}");
    let report: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        report["results"][0]["assertions"][0]["assertion"]["passed"],
        true
    );
}

#[test]
#[ignore = "requires the managed Linux builder"]
fn system_port_check_uses_original_behavior_and_driver_packages() {
    let folder = tempfile::tempdir().unwrap();
    copy_fixture(
        &light_strip().join("blinker"),
        folder.path(),
        &[
            "system.xml",
            "behaviors/blinker/behavior.xml",
            "behaviors/blinker/Cargo.toml",
            "behaviors/blinker/src/lib.rs",
            "emitter/component.xml",
            "emitter/driver/Cargo.toml",
            "emitter/driver/src/lib.rs",
            "emitter/driver/hardware/Cargo.toml",
            "emitter/driver/hardware/src/lib.rs",
        ],
    );
    let behavior = folder
        .path()
        .join("behaviors/blinker")
        .canonicalize()
        .unwrap();
    fs::write(
        behavior.join("build.rs"),
        format!(
            "fn main() {{ assert_eq!(env!(\"CARGO_MANIFEST_DIR\"), {:?}); }}",
            behavior.to_str().unwrap()
        ),
    )
    .unwrap();
    let hardware = folder.path().join("emitter/driver/hardware/Cargo.toml");
    let manifest = fs::read_to_string(&hardware).unwrap();
    fs::write(
        &hardware,
        format!("{manifest}\nphoxal-test-unavailable-hardware-dependency = \"0.0.0\"\n"),
    )
    .unwrap();
    let system = folder.path().join("system.xml");
    let check = || {
        let output = cli()
            .arg("check")
            .arg(&system)
            .env("PHOXAL_BUILD_CACHE", folder.path().join("cache"))
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap();
        (
            output.status.success(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    };
    let (ok, diagnostics) = check();
    assert!(ok, "{diagnostics}");
    assert!(!behavior.join("Cargo.lock").exists());
    assert!(!behavior.join("target").exists());

    let source = fs::read_to_string(&system).unwrap();
    fs::write(
        &system,
        source.replace("emitters.light.set", "emitters.light.missing"),
    )
    .unwrap();
    let (ok, diagnostics) = check();
    assert!(
        !ok && diagnostics.contains("no field `missing`")
            && diagnostics.contains("blinker.light.set to emitters.light.missing"),
        "{diagnostics}"
    );

    fs::write(
        &system,
        source.replace(
            "from=\"blinker.light.set\" to=\"emitters.light.set\"",
            "from=\"emitters.light.set\" to=\"blinker.light.set\"",
        ),
    )
    .unwrap();
    let (ok, diagnostics) = check();
    assert!(
        !ok && diagnostics.contains("Output")
            && diagnostics.contains("emitters.light.set to blinker.light.set"),
        "{diagnostics}"
    );

    fs::write(
        &system,
        source.replace(
            "</system>",
            r#"  <include id="second" path="emitter/component.xml" ownership="owned"/>
  <connection id="duplicate_producer" from="blinker.light.set" to="second.light.set"/>
</system>"#,
        ),
    )
    .unwrap();
    let (ok, diagnostics) = check();
    assert!(
        !ok && diagnostics.contains("FanOut")
            && diagnostics.contains("blinker.light.set to second.light.set"),
        "{diagnostics}"
    );

    fs::write(&system, source).unwrap();
    let api = folder.path().join("emitter/driver/src/lib.rs");
    fs::write(
        &api,
        r#"use phoxal::port::CommandIn;
#[phoxal::ports]
pub struct Light { pub set: CommandIn<u32> }
#[phoxal::ports]
pub struct Ports { pub light: Light }
"#,
    )
    .unwrap();
    let (ok, diagnostics) = check();
    assert!(
        !ok && diagnostics.contains("SetLight") && diagnostics.contains("u32"),
        "{diagnostics}"
    );
}

#[test]
#[ignore = "requires the managed Linux builder"]
fn state_and_event_fanout_respects_kinds_and_logical_boundaries() {
    let folder = tempfile::tempdir().unwrap();
    let manifest = fs::read_to_string(
        light_strip()
            .join("blinker")
            .join("behaviors/blinker/Cargo.toml"),
    )
    .unwrap();
    let publish = r#"
    #[phoxal::step(hz = 250)]
    fn step(&mut self, ctx: &Context) -> Result<(), Error> {
        let tick = (ctx.now().as_millis() / 2) as u32;
        self.0.state.publish(tick * 2)?;
        self.0.state.publish(tick * 2 + 1)?;
        for offset in 0..8 {
            self.0.event.emit(tick * 10 + offset)?;
        }
        if self.0.event.emit(tick * 10 + 8) != Err(Error::Capacity) {
            return Err(Error::InvalidFrame);
        }
        Ok(())
    }"#;
    let receive = r#"
    #[phoxal::step(hz = 500)]
    fn step(&mut self, ctx: &Context) -> Result<(), Error> {
        let tick = (ctx.now().as_millis() / 2) as u32;
        let latest = self.0.state.latest()?;
        let previous = (tick - 1) & !1;
        if previous == 0 {
            return if latest.is_none() && self.0.event.try_recv()?.is_none() {
                Ok(())
            } else {
                Err(Error::InvalidFrame)
            };
        }
        let published_at = Duration::from_millis(u64::from(previous) * 2);
        let state = Stamped { value: previous * 2 + 1, published_at, valid_until: Some(published_at + Duration::from_secs(1)) };
        if latest.as_ref() != Some(&state) || self.0.state.latest()? != latest {
            return Err(Error::InvalidFrame);
        }
        if tick % 2 == 1 {
            for offset in 0..8 {
                let event = Stamped { value: previous * 10 + offset, published_at, valid_until: None };
                if self.0.event.try_recv()? != Some(event) {
                    return Err(Error::InvalidFrame);
                }
            }
        }
        if self.0.event.try_recv()?.is_some() {
            return Err(Error::InvalidFrame);
        }
        Ok(())
    }"#;
    for (id, kind, callback) in [("publisher", "Out", publish), ("reader", "In", receive)] {
        let directory = folder.path().join("behaviors").join(id);
        fs::create_dir_all(directory.join("src")).unwrap();
        write_behavior(&directory, id, "Program");
        fs::write(
            directory.join("Cargo.toml"),
            manifest.replace("phoxal-strip-blinker", id),
        )
        .unwrap();
        fs::write(
            directory.join("src/lib.rs"),
            format!(
                r#"#![no_std]
use phoxal::{{api::Error, behavior::Context}};
use phoxal::port::{{State{kind}, Event{kind}}};
#[allow(unused_imports)]
use {{core::time::Duration, phoxal::port::Stamped}};
#[phoxal::ports]
pub struct Ports {{
    pub state: State{kind}<u32>,
    pub event: Event{kind}<u32>,
}}
pub struct Program(Ports);
#[phoxal::behavior(ports = Ports)]
impl Program {{
    fn new(ports: Self::Ports) -> Self {{ Self(ports) }}
    {callback}
}}
"#,
            ),
        )
        .unwrap();
    }
    let system = folder.path().join("systems/fan-out/system.xml");
    let board = system.parent().unwrap().join("board");
    fs::create_dir_all(&board).unwrap();
    fs::write(
        board.join("component.xml"),
        r#"<component schema="1" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u" name="Fan-out board">
  <solid id="body" geometry="box" size="0.1 0.1 0.1"/>
  <primary body="body"/>
  <battery id="supply" body="body" voltage="5" max_w="10" capacity_j="100" initial_j="100"/>
  <computing id="board" body="body" profile="phoxal.virtual.v1"/>
</component>"#,
    )
    .unwrap();
    let source = r#"<system schema="1" uid="uid://yau73hlx35ewfifsxurn7qnxgu" name="Fan-out">
  <include id="board" path="board/component.xml" ownership="owned"/>
  <primary child="board"/>
  <host component="board" computing="board"/>
  <behavior id="publisher" path="../../behaviors/publisher/behavior.xml" fuel_per_callback="1000000"/>
  <behavior id="first" path="../../behaviors/reader/behavior.xml" fuel_per_callback="1000000"/>
  <behavior id="second" path="../../behaviors/reader/behavior.xml" fuel_per_callback="1000000"/>
  <connection id="s1" from="publisher.state" to="first.state"/>
  <connection id="s2" from="publisher.state" to="second.state"/>
  <connection id="e1" from="publisher.event" to="first.event"/>
  <connection id="e2" from="publisher.event" to="second.event"/>
</system>"#;
    let check = || {
        cli()
            .arg("check")
            .arg(&system)
            .env("PHOXAL_BUILD_CACHE", folder.path().join("cache"))
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap()
    };
    let scene = folder.path().join("scene.xml");
    fs::write(
        &scene,
        fs::read_to_string(light_strip().join("blinker").join("scene.xml"))
            .unwrap()
            .replace("system.xml", "systems/fan-out/system.xml"),
    )
    .unwrap();
    let run = |diagnostics: bool| {
        let mut command = cli();
        command
            .arg("run")
            .arg(&scene)
            .args(["--steps", "6"])
            .env("PHOXAL_BUILD_CACHE", folder.path().join("cache"))
            .env("CARGO_NET_OFFLINE", "true");

        if diagnostics {
            command.arg("--diagnostics");
        }
        command.output().unwrap()
    };
    fs::write(&system, source).unwrap();
    let behavior_check = cli()
        .arg("check")
        .arg(folder.path().join("behaviors/reader/behavior.xml"))
        .env("PHOXAL_BUILD_CACHE", folder.path().join("cache"))
        .env("CARGO_NET_OFFLINE", "true")
        .output()
        .unwrap();
    assert!(
        behavior_check.status.success(),
        "{}",
        String::from_utf8_lossy(&behavior_check.stderr)
    );
    let valid = check();
    assert!(
        valid.status.success(),
        "{}",
        String::from_utf8_lossy(&valid.stderr)
    );
    let valid = run(false);
    assert!(
        valid.status.success(),
        "{}",
        String::from_utf8_lossy(&valid.stderr)
    );
    let observed: serde_json::Value = serde_json::from_slice(&valid.stdout).unwrap();
    assert_eq!(observed["time_ns"], 12_000_000);
    assert_eq!(observed["host_faults"], serde_json::json!([]), "{observed}");

    let result = run(true);
    assert!(result.status.success(), "{result:?}");
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["host_transport"], "linux_vm");
    assert_eq!(report["expired_port_entries"], 0);
    for field in ["time_ns", "host_faults", "bodies"] {
        assert_eq!(report[field], observed[field], "{field}");
    }
    let entries = report["recent_port_activity"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["time_ns"] == 4_000_000)
        .collect::<Vec<_>>();
    assert_eq!(entries.len(), 17, "{report}");
    let omissions = entries
        .iter()
        .find_map(|entry| entry["diagnostic"]["PortTrafficDropped"].as_object())
        .expect("Port observation must report omitted transfers");
    assert_eq!(omissions["count"], 4);
    assert!(
        !omissions
            .get("unknown_gap")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
    );
    for reader in ["first", "second"] {
        let mut states = Vec::new();
        let mut events = Vec::new();
        for entry in &entries {
            let transfer = &entry["diagnostic"]["PortTransfer"];
            if transfer["to"]["Program"]["scope"]
                .as_array()
                .and_then(|scope| scope.last())
                .and_then(serde_json::Value::as_str)
                != Some(reader)
            {
                continue;
            }
            let from = &transfer["from"]["Program"];
            assert_eq!(
                from["scope"].as_array().unwrap().last().unwrap(),
                "publisher"
            );
            assert_eq!(from["host"], transfer["to"]["Program"]["host"]);
            assert_eq!(transfer["published_at_ns"], 4_000_000);
            let payload = transfer["payload"].as_u64().unwrap();
            match transfer["delivery"].as_str().unwrap() {
                "State" => states.push(payload),
                "Event" => events.push(payload),
                delivery => panic!("Unexpected delivery {delivery}"),
            }
        }
        assert_eq!(states, [4, 5], "{reader}");
        assert_eq!(events, [20, 21, 22, 23, 24, 25], "{reader}");
    }

    fs::write(
        &system,
        source.replace(
            "publisher.event\" to=\"second.event",
            "publisher.state\" to=\"second.event",
        ),
    )
    .unwrap();
    let invalid = check();
    let diagnostics = String::from_utf8_lossy(&invalid.stderr);
    assert!(!invalid.status.success());
    assert!(
        diagnostics.contains("publisher.state to second.event") && diagnostics.contains("Protocol"),
        "{diagnostics}",
    );
    let invalid = run(false);
    let diagnostics = String::from_utf8_lossy(&invalid.stderr);
    assert!(!invalid.status.success());
    assert!(
        diagnostics.contains("publisher.state to second.event") && diagnostics.contains("Protocol"),
        "{diagnostics}",
    );
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn captured_behavior_settings_and_woken_input_callbacks_reach_the_component() {
    let folder = tempfile::tempdir().unwrap();
    copy_fixture(
        &light_strip().join("blinker"),
        folder.path(),
        &[
            "scene.xml",
            "system.xml",
            "behaviors/blinker/behavior.xml",
            "behaviors/blinker/Cargo.toml",
            "behaviors/blinker/src/lib.rs",
            "emitter/component.xml",
            "emitter/driver/Cargo.toml",
            "emitter/driver/src/lib.rs",
            "emitter/driver/hardware/Cargo.toml",
            "emitter/driver/hardware/src/lib.rs",
        ],
    );
    let manifest = fs::read_to_string(folder.path().join("behaviors/blinker/Cargo.toml")).unwrap();
    let publisher = folder.path().join("behaviors/publisher");
    fs::create_dir_all(publisher.join("src")).unwrap();
    write_behavior(&publisher, "Publisher", "Publisher");
    fs::write(
        publisher.join("Cargo.toml"),
        manifest.replace("phoxal-strip-blinker", "qualification-publisher"),
    )
    .unwrap();
    fs::write(
        publisher.join("src/lib.rs"),
        r#"#![no_std]
use phoxal::{api::Error, port::EventOut};
#[phoxal::ports]
pub struct Ports { pub change: EventOut<bool> }
pub struct Publisher(Ports);
#[phoxal::behavior(ports = Ports)]
impl Publisher {
    fn new(ports: Self::Ports) -> Self { Self(ports) }
    #[phoxal::step(hz = 2)]
    fn send(&mut self) -> Result<(), Error> { self.0.change.emit(true) }
}
"#,
    )
    .unwrap();
    let behavior = folder.path().join("behaviors/blinker/src/lib.rs");
    let code = r#"#![no_std]
extern crate alloc;
use alloc::string::String;
use core::{future::poll_fn, task::Poll};
use phoxal::{
    api::Error, behavior::Context, port::{CommandOut, EventIn},
};
#[phoxal::payload]
pub struct SetIndicator { on: bool, effect_ms: u32 }
#[phoxal::ports]
pub struct Light { pub set: CommandOut<SetIndicator> }
#[phoxal::ports]
pub struct Ports { pub light: Light, pub trigger: EventIn<bool> }
#[phoxal::settings]
pub struct Settings { mode: String }
pub struct Blinker { ports: Ports, on: bool }
#[phoxal::behavior(ports = Ports, settings = Settings)]
impl Blinker {
    fn new(ports: Self::Ports, settings: Self::Settings) -> Result<Self, &'static str> {
        let on = match settings.mode.as_str() {
            "turn on" => true,
            "turn off" => false,
            _ => return Err("expected a supported mode"),
        };
        Ok(Self { ports, on })
    }
    #[phoxal::on(trigger)]
    async fn apply(&mut self, ctx: &Context) -> Result<(), Error> {
        let event = self.ports.trigger.try_recv()?.ok_or(Error::InvalidFrame)?;
        if !event.value || event.published_at >= ctx.now() { return Err(Error::InvalidFrame); }
        let mut first_poll = true;
        poll_fn(|cx| {
            if core::mem::take(&mut first_poll) {
                cx.waker().wake_by_ref();
                Poll::Pending
            } else {
                Poll::Ready(())
            }
        }).await;
        self.ports.light.set.send(SetIndicator { on: self.on, effect_ms: 100 })
    }
}
"#;
    fs::write(&behavior, code).unwrap();
    let system = folder.path().join("system.xml");
    let authored = fs::read_to_string(&system).unwrap();
    let source = authored.replace(
        r#"<behavior id="blinker" path="behaviors/blinker/behavior.xml"/>"#,
        r#"<behavior id="publisher" path="behaviors/publisher/behavior.xml"/>
  <behavior id="blinker" path="behaviors/blinker/behavior.xml" fuel_per_callback="1000000">
    <setting name="mode" value='"turn on"'/>
  </behavior>
  <connection id="trigger_change" from="publisher.change" to="blinker.trigger"/>"#,
    );
    assert_ne!(source, authored, "Missing shipped Blinker Behavior");
    let run = |steps: u64| {
        let mut command = cli();
        command
            .arg("run")
            .arg(folder.path().join("scene.xml"))
            .args(["--steps", &steps.to_string()])
            .env("PHOXAL_BUILD_CACHE", folder.path().join("cache"))
            .env("CARGO_NET_OFFLINE", "true");

        command.output().unwrap()
    };
    let observe = |output: std::process::Output| -> serde_json::Value {
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    };

    fs::write(&system, &source).unwrap();
    let unchecked = run(1);
    let diagnostic = String::from_utf8_lossy(&unchecked.stderr);
    assert!(
        !unchecked.status.success() && diagnostic.contains("SetIndicator"),
        "{diagnostic}"
    );

    let probe = source.replace(
        r#"id="blink_light""#,
        r#"id="blink_light" confirmation="0""#,
    );
    fs::write(&system, &probe).unwrap();
    let pending = run(1);
    let diagnostic = String::from_utf8_lossy(&pending.stderr);
    assert!(!pending.status.success(), "{diagnostic}");
    let revision = diagnostic
        .lines()
        .find_map(|line| {
            let (before, after) = line.split_once("SemanticConfirmation<")?;
            if !before.contains("found") {
                return None;
            }
            let (revision, _) = after.split_once('>')?;
            revision.replace('_', "").parse::<u128>().ok()
        })
        .unwrap_or_else(|| panic!("missing semantic confirmation revision in {diagnostic}"));
    let source = probe.replace(
        r#"confirmation="0""#,
        &format!(r#"confirmation="{revision}""#),
    );

    fs::write(&system, &source).unwrap();
    let reconfirm = code.replace(
        "pub struct SetIndicator",
        "/// The new port contract.\npub struct SetIndicator",
    );
    fs::write(&behavior, reconfirm).unwrap();
    let stale = run(1);
    let diagnostic = String::from_utf8_lossy(&stale.stderr);
    assert!(
        !stale.status.success() && diagnostic.contains("SemanticConfirmation"),
        "{diagnostic}"
    );

    let incompatible = code
        .replace(
            "SetIndicator { on: bool, effect_ms: u32 }",
            "SetIndicator { on: bool, effect_ms: u32, dim: bool }",
        )
        .replace(
            "SetIndicator { on: self.on, effect_ms: 100 }",
            "SetIndicator { on: self.on, effect_ms: 100, dim: false }",
        );
    fs::write(&behavior, incompatible).unwrap();
    let invalid_wire = run(1);
    let diagnostic = String::from_utf8_lossy(&invalid_wire.stderr);
    assert!(
        !invalid_wire.status.success() && diagnostic.contains("incompatible wire schemas"),
        "{diagnostic}"
    );

    fs::write(&behavior, code).unwrap();
    let before_wake = observe(run(251));
    assert_eq!(before_wake["lights"][0]["current_on"], false);
    let resumed = observe(run(257));
    assert_eq!(resumed["lights"][0]["current_on"], true);
    assert_eq!(resumed["host_faults"], serde_json::json!([]));
    fs::write(&system, source.replace("turn on", "turn off")).unwrap();
    let overridden = observe(run(257));
    assert_eq!(overridden["lights"][0]["current_on"], false);
    assert_eq!(overridden["host_faults"], serde_json::json!([]));

    fs::write(
        &system,
        source.replace(r#"<setting name="mode" value='"turn on"'/>"#, ""),
    )
    .unwrap();
    let invalid = run(1);
    let diagnostic = String::from_utf8_lossy(&invalid.stderr);
    assert!(!invalid.status.success());
    assert!(
        diagnostic.contains("Behavior blinker settings") && diagnostic.contains("missing field"),
        "{diagnostic}"
    );

    fs::write(&system, source.replace("turn on", "invalid mode")).unwrap();
    let rejected = run(1);
    let diagnostic = String::from_utf8_lossy(&rejected.stdout);
    assert!(!rejected.status.success());
    assert!(
        diagnostic.contains("Behavior blinker constructor")
            && diagnostic.contains("expected a supported mode"),
        "{diagnostic}"
    );

    fs::write(&system, &source).unwrap();
    let never_wakes = code.replace("cx.waker().wake_by_ref();", "let _ = cx;");
    fs::write(&behavior, never_wakes).unwrap();
    let expired = run(800);
    assert!(!expired.status.success());
    let timed_out: serde_json::Value = serde_json::from_slice(&expired.stdout).unwrap();
    assert_eq!(timed_out["lights"][0]["current_on"], false);
    assert!(
        timed_out["host_faults"].to_string().contains("Expired"),
        "{timed_out}"
    );
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn typed_port_lifetimes_hold_across_dispatch_and_reach_the_component() {
    let folder = tempfile::tempdir().unwrap();
    copy_fixture(
        &light_strip().join("blinker"),
        folder.path(),
        &[
            "scene.xml",
            "behaviors/blinker/behavior.xml",
            "behaviors/blinker/Cargo.toml",
            "emitter/component.xml",
            "emitter/driver/Cargo.toml",
            "emitter/driver/src/lib.rs",
            "emitter/driver/hardware/Cargo.toml",
            "emitter/driver/hardware/src/lib.rs",
        ],
    );
    let component = folder.path().join("emitter/component.xml");
    let xml = fs::read_to_string(&component).unwrap();
    fs::write(
        &component,
        xml.replace("tick_ns=\"10000000\"", "tick_ns=\"2000000\""),
    )
    .unwrap();
    let manifest = fs::read_to_string(folder.path().join("behaviors/blinker/Cargo.toml")).unwrap();
    let programs = [
        (
            "source",
            r#"#![no_std]
use core::time::Duration;
use phoxal::{api::Error, behavior::Context, port::{CommandOut, StateOut}};
#[phoxal::ports]
pub struct Ports {
    pub once: CommandOut<bool>,
    pub held: CommandOut<bool>,
    pub stale: CommandOut<bool>,
    pub state: StateOut<u32>,
}
pub struct Program(Ports);
#[phoxal::behavior(ports = Ports)]
impl Program {
    fn new(ports: Self::Ports) -> Self { Self(ports) }
    #[phoxal::step(hz = 500)]
    fn step(&mut self, context: &Context) -> Result<(), Error> {
        match context.now().as_millis() {
            2 => {
                self.0.once.send_for(true, Duration::from_millis(8))?;
                self.0.held.set_for(true, Duration::from_millis(10))?;
                self.0.stale.send_for(true, Duration::from_millis(2))?;
                self.0.state.publish_for(1, Duration::from_millis(30))?;
            }
            4 => self.0.state.publish_for(2, Duration::from_millis(4))?,
            _ => {}
        }
        Ok(())
    }
}
"#,
        ),
        (
            "relay",
            r#"#![no_std]
use phoxal::{api::Error, behavior::Context, port::{Command, CommandIn, CommandOut}};
#[phoxal::ports]
pub struct Ports {
    pub once: CommandIn<bool>,
    pub held: CommandIn<bool>,
    pub stale: CommandIn<bool>,
    pub send_once: CommandOut<bool>,
    pub send_held: CommandOut<bool>,
}
pub struct Program { ports: Ports, pending: Option<Command<bool>> }
#[phoxal::behavior(ports = Ports)]
impl Program {
    fn new(ports: Self::Ports) -> Self { Self { ports, pending: None } }
    #[phoxal::on(stale)]
    fn expired_input(&mut self) -> Result<(), Error> { Err(Error::InvalidFrame) }

    #[phoxal::step(hz = 500)]
    fn step(&mut self, context: &Context) -> Result<(), Error> {
        if let Some(command) = self.ports.once.try_recv_command()? {
            self.ports.send_once.forward(command.clone())?;
            self.pending = Some(command);
        }
        if let Some(command) = self.ports.held.latest()? {
            self.ports.send_held.forward(command)?;
        }
        if context.now().as_millis() == 10 {
            let old = self.pending.take().ok_or(Error::InvalidFrame)?;
            if self.ports.send_once.forward(old) != Err(Error::Expired) {
                return Err(Error::InvalidFrame);
            }
        }
        Ok(())
    }
}
"#,
        ),
        (
            "indicator",
            r#"#![no_std]
use phoxal::{
    api::Error, behavior::Context, capabilities::light::{LightClient, SetLight},
    port::{CommandIn, StateIn},
};
#[phoxal::ports]
pub struct Ports {
    pub light: LightClient,
    pub once: CommandIn<bool>,
    pub held: CommandIn<bool>,
    pub state: StateIn<u32>,
}
pub struct Program { ports: Ports, authorized: bool }
#[phoxal::behavior(ports = Ports)]
impl Program {
    fn new(ports: Self::Ports) -> Self { Self { ports, authorized: false } }
    #[phoxal::step(hz = 500)]
    fn step(&mut self, context: &Context) -> Result<(), Error> {
        let now = context.now().as_millis();
        let once = self.ports.once.try_recv_command()?;
        match (now, once) {
            (6, Some(command))
                if command.value
                    && command.published_at().as_millis() == 2
                    && command.valid_until().as_millis() == 10 => self.authorized = true,
            (6, _) | (_, Some(_)) => return Err(Error::InvalidFrame),
            _ => {}
        }
        let state = self.ports.state.latest()?.map(|sample| sample.value);
        let expected = match now { 4 => Some(1), 6 => Some(2), _ => None };
        if state != expected { return Err(Error::InvalidFrame); }
        let held = self.ports.held.latest()?;
        if held.is_some() != (6..12).contains(&now) { return Err(Error::InvalidFrame); }
        if let Some(ref command) = held
            && (!command.value || command.valid_until().as_millis() != 12)
        {
            return Err(Error::InvalidFrame);
        }
        self.ports.light.set.send(SetLight { on: self.authorized && held.is_some(), effect_ms: 100 })
    }
}
"#,
        ),
    ];
    for (id, code) in programs {
        let directory = folder.path().join("behaviors").join(id);
        fs::create_dir_all(directory.join("src")).unwrap();
        write_behavior(&directory, id, "Program");
        fs::write(
            directory.join("Cargo.toml"),
            manifest.replace("phoxal-strip-blinker", id),
        )
        .unwrap();
        fs::write(directory.join("src/lib.rs"), code).unwrap();
    }
    fs::write(
        folder.path().join("system.xml"),
        r#"<system schema="1" uid="uid://yau73hlx35ewfifsxurn7qnxgu" name="Timed light strip">
  <include id="emitters" label="Emitter strip" path="emitter/component.xml" ownership="owned"/>
  <primary child="emitters"/>
  <host component="emitters" computing="controller"/>
  <behavior id="source" path="behaviors/source/behavior.xml" fuel_per_callback="1000000"/>
  <behavior id="relay" path="behaviors/relay/behavior.xml" fuel_per_callback="1000000"/>
  <behavior id="indicator" path="behaviors/indicator/behavior.xml" fuel_per_callback="1000000"/>
  <connection id="once" from="source.once" to="relay.once"/>
  <connection id="held" from="source.held" to="relay.held"/>
  <connection id="stale" from="source.stale" to="relay.stale"/>
  <connection id="forward_once" from="relay.send_once" to="indicator.once"/>
  <connection id="forward_held" from="relay.send_held" to="indicator.held"/>
  <connection id="observe" from="source.state" to="indicator.state"/>
  <connection id="light" from="indicator.light.set" to="emitters.light.set"/>
</system>"#,
    )
    .unwrap();
    for (steps, on) in [(5, true), (10, false)] {
        let mut command = cli();
        command
            .arg("run")
            .arg(folder.path().join("scene.xml"))
            .args(["--steps", &steps.to_string()])
            .env("PHOXAL_BUILD_CACHE", folder.path().join("cache"))
            .env("CARGO_NET_OFFLINE", "true");

        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["host_faults"], serde_json::json!([]), "{report}");
        let lights = report["lights"].as_array().unwrap();
        assert_eq!(lights.len(), 3);
        for light in lights {
            // At a step-sized Driver period the request has reached its deadline at
            // the snapshot boundary. Energy records the completed physical interval.
            assert_eq!(light["energy_j"].as_f64().unwrap() > 0.0, on, "{report}");
        }
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
#[ignore = "requires a provisioned Linux VM image and signed launcher"]
fn linux_vm_behavior_receives_full_rgb_and_depth_frames_from_a_mapped_component() {
    behavior_receives_full_rgb_and_depth_frames_from_a_mapped_component();
}

fn behavior_receives_full_rgb_and_depth_frames_from_a_mapped_component() {
    let directory = tempfile::tempdir().unwrap();
    let scene = crate::test_data::path("examples/perception/native-camera/scene.xml");
    let run = || {
        let mut command = cli();
        command
            .arg("run")
            .arg(&scene)
            .args(["--steps", "17"])
            .env("CARGO_NET_OFFLINE", "true")
            .env("PHOXAL_BUILD_CACHE", directory.path().join("build"));

        command.output().unwrap()
    };

    let native = run();
    assert!(
        native.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&native.stderr),
        String::from_utf8_lossy(&native.stdout),
    );
    assert!(
        native.stdout.len() < 4096,
        "report should summarize camera pixels"
    );
    let report: serde_json::Value = serde_json::from_slice(&native.stdout).unwrap();
    assert_eq!(report["host_transport"], "linux_vm");
    assert_eq!(report["time_ns"], 34_000_000);
    assert_eq!(report["host_faults"], serde_json::json!([]));
    assert_eq!(report["lights"][0]["current_on"], true);
    let readings = report["perception"].as_array().unwrap();
    assert_eq!(readings.len(), 2);
    for (reading, width, height, format) in [
        (&readings[0], 1920, 1080, "rgb8"),
        (&readings[1], 64, 40, "depth16"),
    ] {
        assert_eq!(reading["validity"], "Fresh");
        assert_eq!(reading["sampled_at_ns"], 20_000_000);
        assert_eq!(reading["reading"]["Camera"]["width"], width);
        assert_eq!(reading["reading"]["Camera"]["height"], height);
        assert_eq!(reading["reading"]["Camera"]["format"], format);
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
#[ignore = "requires a provisioned Linux VM image and signed launcher"]
fn linux_vm_independent_camera_systems_drive_their_own_indicators() {
    check_independent_camera_systems();
}

fn copy_native_camera_fixture(directory: &Path) -> PathBuf {
    let repo = crate::test_data::path("");
    let example = "examples/perception/native-camera";
    let destination = directory.join(example);
    copy_fixture(
        &repo.join(example),
        &destination,
        &[
            "scene.xml",
            "environment.scene.xml",
            "scenario.xml",
            "system.xml",
            "panel/component.xml",
            "panel/geometry/component.xml",
            "camera/component.xml",
            "camera/driver/Cargo.toml",
            "camera/driver/src/lib.rs",
            "camera/driver/hardware/Cargo.toml",
            "camera/driver/hardware/src/lib.rs",
            "behaviors/detector/behavior.xml",
            "behaviors/detector/Cargo.toml",
            "behaviors/detector/src/lib.rs",
            "tests/detect/Cargo.toml",
            "tests/detect/src/lib.rs",
        ],
    );
    for package in [
        "library/behaviors/battery-reserve",
        "library/behaviors/depth-obstacle",
    ] {
        copy_fixture(
            &repo.join(package),
            &directory.join(package),
            &["behavior.xml", "Cargo.toml", "src/lib.rs"],
        );
    }
    destination
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn derived_depth_state_preserves_capture_time_and_expires_with_its_frame() {
    let directory = tempfile::tempdir().unwrap();
    let root = copy_native_camera_fixture(directory.path());
    let component = root.join("camera/component.xml");
    let xml = fs::read_to_string(&component).unwrap();
    fs::write(
        &component,
        xml.replace(
            r#"width="1920" height="1080" intrinsics="960 960 960 540""#,
            r#"width="24" height="16" intrinsics="12 8 12 8""#,
        )
        .replace(
            r#"width="64" height="40" intrinsics="32 32 32 20" min_m="0.02" max_m="5" period_ns="20000000" freshness_ns="40000000""#,
            r#"width="16" height="16" intrinsics="8 8 8 8" min_m="0.02" max_m="5" period_ns="24000000" freshness_ns="24000000""#,
        ),
    )
    .unwrap();
    let system = root.join("system.xml");
    let authored = fs::read_to_string(&system).unwrap();
    fs::write(
        &system,
        authored
            .replace("[1920,1080]", "[24,16]")
            .replace("[64,40]", "[16,16]"),
    )
    .unwrap();
    fs::write(
        root.join("tests/detect/src/lib.rs"),
        r#"#![no_std]
extern crate alloc;
use core::time::Duration;
use obstacle::ObstacleState;
use phoxal::{api::Error, capabilities::battery::BatteryClient, port::StateIn, scenario::ScenarioContext};
use reserve::ReserveState;

#[phoxal::ports]
pub struct Ports {
    pub battery: BatteryClient,
    pub reserve: StateIn<ReserveState>,
    pub obstacle: StateIn<ObstacleState>,
}

#[phoxal::scenario(ports = Ports)]
async fn detect(ctx: ScenarioContext) -> Result<(), Error> {
    ctx.wait_until(Duration::from_millis(36)).await?;
    let estimate = ctx.wait_for(|boundary| {
        let current = world::ports(boundary).obstacle.latest()?;
        Ok(current.filter(|sample| matches!(sample.value, ObstacleState::Near { .. })))
    }).await?;
    let expiry = Duration::from_millis(48);
    ctx.check(
        "The depth estimate carries the capture time and original deadline",
        estimate.published_at == Duration::from_millis(24)
            && estimate.valid_until == Some(expiry)
            && ctx.now()? < expiry,
        &alloc::format!("{estimate:?}"),
    )?;
    ctx.wait_until(expiry).await?;
    let expired = ctx.at_boundary(|boundary| world::ports(boundary).obstacle.latest())?;
    ctx.check(
        "The depth estimate is unavailable at the frame's exclusive deadline",
        expired.is_none(),
        &alloc::format!("{expired:?}"),
    )
}
"#,
    )
    .unwrap();
    let report = directory.path().join("freshness.json");
    let output = cli()
        .arg("test")
        .arg(root.join("scenario.xml"))
        .args(["--report"])
        .arg(&report)
        .env("CARGO_NET_OFFLINE", "true")
        .env("PHOXAL_BUILD_CACHE", directory.path().join("cache"))
        .env("PHOXAL_STATE_DIR", directory.path().join("state"))
        .output()
        .unwrap();
    let body = fs::read_to_string(&report)
        .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stderr)));
    assert!(output.status.success(), "{body}");
    let report: serde_json::Value = serde_json::from_str(&body).unwrap();
    let assertions = report["results"][0]["assertions"].as_array().unwrap();
    assert_eq!(assertions.len(), 2);
    assert!(
        assertions
            .iter()
            .all(|item| item["assertion"]["passed"] == true)
    );
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn check_independent_camera_systems() {
    let directory = tempfile::tempdir().unwrap();
    let root = copy_native_camera_fixture(directory.path());
    let scene = root.join("scene.xml");
    let authored = fs::read_to_string(&scene).unwrap();
    fs::write(
        &scene,
        authored.replace(
            "</scene>",
            r#"  <include id="other_bench" path="system.xml" ownership="owned" placement="fixed" position="3 0 0">
    <anchor endpoint="primary"/>
  </include>
  <include id="other_target" path="panel/component.xml" ownership="owned" placement="fixed" position="3 0 2">
    <anchor endpoint="primary"/>
  </include>
</scene>"#,
        ),
    )
    .unwrap();

    let output = cli()
        .arg("run")
        .arg(scene)
        .args(["--steps", "17"])
        .env("CARGO_NET_OFFLINE", "true")
        .env("PHOXAL_BUILD_CACHE", directory.path().join("build"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["host_transport"], "linux_vm");
    assert_eq!(report["host_faults"], serde_json::json!([]), "{report}");
    assert_eq!(report["time_ns"], 34_000_000);
    let lights = report["lights"].as_array().unwrap();
    let readings = report["perception"].as_array().unwrap();
    assert_eq!(lights.len(), 2);
    assert_eq!(readings.len(), 4);
    for bench in ["bench", "other_bench"] {
        let occurrence = format!("{bench}/camera/");
        let light = lights
            .iter()
            .find(|light| {
                light["occurrence"]
                    .as_str()
                    .unwrap()
                    .starts_with(&occurrence)
            })
            .unwrap();
        // Each detector needs two fresh RGB and depth samples from its own Driver.
        assert_eq!(light["current_on"], true, "{report}");
        let own_readings = readings
            .iter()
            .filter(|reading| {
                reading["occurrence"]
                    .as_str()
                    .unwrap()
                    .starts_with(&occurrence)
            })
            .collect::<Vec<_>>();
        assert_eq!(own_readings.len(), 2, "{report}");
        assert!(
            own_readings
                .iter()
                .all(|reading| reading["validity"] == "Fresh"),
            "{report}"
        );
    }
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn mapped_camera_and_inherited_battery_work_at_small_resolution() {
    let directory = tempfile::tempdir().unwrap();
    let root = copy_native_camera_fixture(directory.path());
    let component = root.join("camera/component.xml");
    let system = root.join("system.xml");
    let xml = fs::read_to_string(&component).unwrap();
    let small = xml
        .replace(
            r#"width="1920" height="1080" intrinsics="960 960 960 540""#,
            r#"width="24" height="16" intrinsics="12 8 12 8""#,
        )
        .replace(
            r#"width="64" height="40" intrinsics="32 32 32 20""#,
            r#"width="16" height="16" intrinsics="8 8 8 8""#,
        )
        .lines()
        .filter(|line| !line.trim_start().starts_with("<battery "))
        .collect::<Vec<_>>()
        .join("\n");
    assert_ne!(small, xml);
    fs::write(&component, &small).unwrap();
    let authored = fs::read_to_string(&system).unwrap();
    fs::write(
        root.join("power.xml"),
        r#"<component schema="1" uid="uid://yr6arjusuluwm235zz3uai3eqy" name="Camera supply">
  <solid id="case" geometry="box" size="0.03 0.06 0.04"/>
  <primary body="case"/>
  <battery id="cell" body="case" voltage="5" max_w="10" capacity_j="100" initial_j="100"/>
</component>"#,
    )
    .unwrap();
    fs::write(
        &system,
        authored
            .replace("[1920,1080]", "[24,16]")
            .replace("[64,40]", "[16,16]")
            .replace(
                "</system>",
                r#"  <include id="power" path="power.xml" ownership="owned" position="0 0 -0.07"/>
  <attachment id="power_fit" a="camera.solid:housing" b="power.solid:case" frame_a="0 0 -0.01" frame_b="0 0 0.06" collide="false"/>
</system>"#,
            ),
    )
    .unwrap();

    let report = directory.path().join("native.json");
    let mut command = cli();
    command
        .arg("test")
        .arg(root.join("scenario.xml"))
        .arg("--report")
        .arg(&report)
        .env("CARGO_NET_OFFLINE", "true")
        .env("PHOXAL_BUILD_CACHE", directory.path().join("cache"))
        .env("PHOXAL_STATE_DIR", directory.path().join("state"));

    let output = command.output().unwrap();
    let body = fs::read_to_string(&report)
        .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stderr)));
    assert!(output.status.success(), "{body}");
    let report: serde_json::Value = serde_json::from_str(&body).unwrap();
    let result = &report["results"][0];
    assert_eq!(result["host_transport"], "linux_vm");
    let checks = result["assertions"].as_array().unwrap();
    assert_eq!(checks.len(), 4);
    assert!(
        checks
            .iter()
            .all(|check| check["assertion"]["passed"] == true)
    );

    fs::write(
        &component,
        small.replace(
            r#"port="depth.frame" target="depth""#,
            r#"port="depth.frame" target="color""#,
        ),
    )
    .unwrap();
    let invalid = cli().arg("validate").arg(&component).output().unwrap();
    let diagnostic = String::from_utf8_lossy(&invalid.stderr);
    assert!(
        !invalid.status.success() && diagnostic.contains("target must be a local depth Camera"),
        "{diagnostic}"
    );
}

fn copy_light_panel_example(folder: &Path) {
    copy_fixture(
        &light_strip().join("panel"),
        folder,
        &[
            "scenario.xml",
            "scene.xml",
            "environment.scene.xml",
            "system.xml",
            "controller/Cargo.toml",
            "controller/src/lib.rs",
            "emitter/component.xml",
            "emitter/driver/Cargo.toml",
            "emitter/driver/src/lib.rs",
            "emitter/driver/hardware/Cargo.toml",
            "emitter/driver/hardware/src/lib.rs",
            "tests/light_panel/Cargo.toml",
            "tests/light_panel/src/lib.rs",
        ],
    );
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
#[ignore = "requires a provisioned Linux VM image and signed launcher"]
fn linux_vm_single_host_backpressure_preserves_order_freshness_and_deadlines() {
    qualify_backpressure(false);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
#[ignore = "requires a provisioned Linux VM image and signed launcher"]
fn linux_vm_healthy_system_delivers_ports_while_two_independent_systems_stall() {
    qualify_backpressure(true);
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn qualify_backpressure(with_stalls: bool) {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    copy_fixture(
        &light_strip().join("panel"),
        root,
        &[
            "scene.xml",
            "emitter/component.xml",
            "emitter/driver/Cargo.toml",
            "emitter/driver/src/lib.rs",
            "emitter/driver/hardware/Cargo.toml",
            "emitter/driver/hardware/src/lib.rs",
        ],
    );
    let template =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/workbench/port-backpressure");
    copy_fixture(&template, root, &["system.xml"]);
    let stalls = ["stall_a", "stall_b"];
    for (behavior, entry, source) in [
        ("source", "Source", "src/lib.rs"),
        ("sink", "Sink", "src/lib.rs"),
    ]
    .into_iter()
    .chain(with_stalls.then_some(("stall", "StalledWorker", "src/stall.rs")))
    {
        let package = root.join("behaviors").join(behavior);
        fs::create_dir_all(package.join("src")).unwrap();
        write_behavior(&package, behavior, entry);
        fs::copy(template.join(source), package.join("src/lib.rs")).unwrap();
        let manifest = fs::read_to_string(template.join("Cargo.toml")).unwrap();
        fs::write(
            package.join("Cargo.toml"),
            manifest.replace(
                "phoxal-port-backpressure",
                &format!("phoxal-port-backpressure-{behavior}"),
            ),
        )
        .unwrap();
    }
    if with_stalls {
        copy_fixture(&template, root, &["stall.system.xml"]);
        let scene = root.join("scene.xml");
        let text = fs::read_to_string(&scene).unwrap();
        fs::write(
            scene,
            text.replace(
                "</scene>",
                r#"  <include id="stall_a" path="stall.system.xml" ownership="owned" position="1 0 0" placement="fixed">
    <anchor endpoint="primary"/>
  </include>
  <include id="stall_b" path="stall.system.xml" ownership="owned" position="2 0 0" placement="fixed">
    <anchor endpoint="primary"/>
  </include>
</scene>"#,
            ),
        )
        .unwrap();
    }
    let output = cli()
        .arg("run")
        .arg(root.join("scene.xml"))
        .args(["--steps", "230"])
        .env("CARGO_NET_OFFLINE", "true")
        .env("PHOXAL_BUILD_CACHE", root.join("build"))
        .output()
        .unwrap();
    assert_eq!(
        output.status.success(),
        !with_stalls,
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stderr)));
    let faults = report["host_faults"].as_array().unwrap();
    assert_eq!(
        faults.len(),
        if with_stalls { stalls.len() } else { 0 },
        "{report}"
    );
    if with_stalls {
        for occurrence in stalls {
            let host = format!("{occurrence}/emitters/controller");
            assert!(
                faults.iter().any(|fault| {
                    fault["host"].as_str() == Some(host.as_str())
                        && fault["time_ns"] == 22_000_000
                        && fault["message"]
                            .as_str()
                            .is_some_and(|text| text.contains("missed its reply deadline"))
                }),
                "{report}"
            );
        }
    }
    assert_eq!(report["tick"], 230);
    let lights = report["lights"].as_array().unwrap();
    assert_eq!(lights.len(), if with_stalls { 9 } else { 3 });
    for light in lights {
        let healthy = light["occurrence"].as_str().unwrap().starts_with("strip/");
        assert_eq!(
            light["energy_j"].as_f64().is_some_and(|energy| energy > 0.),
            healthy,
            "{report}",
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn typed_ports_arrive_on_logical_boundaries_within_one_system_host() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    copy_light_panel_example(root);
    copy_fixture(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/fixtures/workbench/light-strip-typed-ports"),
        root,
        &[
            "system.xml",
            "controller/src/lib.rs",
            "behaviors/readback/behavior.xml",
            "behaviors/readback/Cargo.toml",
            "behaviors/readback/src/lib.rs",
        ],
    );
    let scenario = root.join("tests/light_panel/src/lib.rs");
    let authored = fs::read_to_string(&scenario).unwrap();
    fs::write(
        &scenario,
        authored.replace(">= 24_000_000", ">= 34_000_000"),
    )
    .unwrap();
    let run = |case: &str| {
        let report = root.join(format!("{case}.json"));
        let mut command = cli();
        command
            .arg("test")
            .arg(root.join("scenario.xml"))
            .arg("--report")
            .arg(&report)
            .env("PHOXAL_BUILD_CACHE", root.join("cache"))
            .env("PHOXAL_STATE_DIR", root.join("state"))
            .env("CARGO_NET_OFFLINE", "true");
        let output = command.output().unwrap();
        assert!(
            report.is_file(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: serde_json::Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
        (output.status.success(), report["results"][0].clone())
    };
    let system = root.join("system.xml");
    let authored = fs::read_to_string(&system).unwrap();
    let missing_host = authored.replace(
        r#"  <host component="emitters" computing="controller"/>"#,
        "",
    );
    assert_ne!(missing_host, authored);
    fs::write(&system, missing_host).unwrap();
    let (success, result) = run("missing-host");
    assert!(
        !success && result["status"] == "PreparationFailed",
        "{result}"
    );
    let issue = result["detail"].as_str().unwrap();
    assert!(
        issue.contains("Choose a Computing Host for this executable System"),
        "{issue}"
    );
    fs::write(&system, authored).unwrap();

    let (success, result) = run("single-host-typed-ports");
    assert!(success && result["status"] == "Passed", "{result}");
    let assertions = result["assertions"].as_array().unwrap();
    assert_eq!(assertions.len(), 3);
    assert_eq!(assertions[0]["time_ns"], 34_000_000);
    assert_eq!(assertions[1]["time_ns"], 74_000_000);
    assert!(
        assertions
            .iter()
            .all(|check| check["assertion"]["passed"] == true)
    );

    let transfers = result["recent_port_activity"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| {
            entry["diagnostic"]["PortTransfer"].as_object()?;
            Some((&entry["time_ns"], &entry["diagnostic"]["PortTransfer"]))
        })
        .collect::<Vec<_>>();
    for (input, delivery) in [
        ("command", "Command"),
        ("state", "State"),
        ("event", "Event"),
        ("copy", "Event"),
    ] {
        let deliveries = transfers
            .iter()
            .filter(|(_, transfer)| {
                transfer["to"]["Program"]["port"] == input && transfer["delivery"] == delivery
            })
            .collect::<Vec<_>>();
        assert_eq!(deliveries.len(), 2, "{input}: {result}");
        for ((boundary, transfer), on) in deliveries.into_iter().zip([true, false]) {
            let from = &transfer["from"]["Program"];
            let to = &transfer["to"]["Program"];
            assert_eq!(from["scope"], serde_json::json!(["strip", "control"]));
            assert_eq!(to["scope"], serde_json::json!(["strip", "readback"]));
            assert_eq!(from["host"], to["host"]);
            assert_eq!(
                transfer["payload"],
                serde_json::json!({"on": on, "effect_ms": 100})
            );
            assert_eq!(transfer["epoch"]["run"], 1);
            assert!(transfer["published_at_ns"].as_u64().unwrap() <= boundary.as_u64().unwrap());
        }
    }
    let scenario_command = transfers
        .iter()
        .find(|(_, transfer)| transfer["from"]["Scenario"]["port"] == "panel.set")
        .unwrap()
        .1;
    assert_eq!(
        scenario_command["payload"],
        serde_json::json!({"on": true, "effect_ms": 100})
    );
    assert_eq!(scenario_command["epoch"]["host"], serde_json::Value::Null);
    assert!(transfers.iter().any(|(_, transfer)| {
        transfer["to"]["Scenario"]["port"] == "requested"
            && transfer["delivery"] == "State"
            && transfer["payload"]["on"] == true
    }));
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn scenario_reads_and_commands_use_authored_typed_controller_ports() {
    let folder = tempfile::tempdir().unwrap();
    copy_light_panel_example(folder.path());
    let source = folder.path().join("tests/light_panel/src/lib.rs");
    let authored = fs::read_to_string(&source).unwrap();
    let run = |name: &str| {
        let report = folder.path().join(format!("{name}.json"));
        let output = cli()
            .arg("test")
            .arg(folder.path().join("scenario.xml"))
            .arg("--report")
            .arg(&report)
            .env("PHOXAL_BUILD_CACHE", folder.path().join("cache"))
            .env("PHOXAL_STATE_DIR", folder.path().join("state"))
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap();
        assert!(
            report.is_file(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let data: serde_json::Value = serde_json::from_slice(&fs::read(&report).unwrap()).unwrap();
        (output.status.success(), data)
    };
    let (success, valid) = run("valid");
    assert!(success, "{valid}");
    let result = &valid["results"][0];
    assert_eq!(result["status"], "Passed");
    let assertions = result["assertions"].as_array().unwrap();
    assert_eq!(assertions.len(), 3);
    assert!(assertions.iter().all(|a| a["assertion"]["passed"] == true));
    assert_eq!(assertions[0]["time_ns"], 24_000_000);
    assert_eq!(assertions[1]["time_ns"], 54_000_000);
    assert_eq!(
        assertions[2]["assertion"]["name"],
        "State and both Event readers retain publisher timestamps"
    );
    let responses = result["public_responses"].as_array().unwrap();
    assert_eq!(responses.len(), 2);
    for response in responses {
        assert_eq!(response["request"]["occurrence"], "strip");
        assert_eq!(
            response["request"]["action"]["PortCommand"]["source"],
            "panel.set"
        );
        assert_eq!(response["result"]["Ok"], "PortStaged");
        assert_eq!(
            response["resolved_at_ns"].as_u64().unwrap()
                - response["requested_at_ns"].as_u64().unwrap(),
            2_000_000
        );
    }

    let expired = authored.replace(
        ".send(request)",
        ".send_for(request, core::time::Duration::from_millis(2))",
    );
    assert_ne!(expired, authored);
    fs::write(&source, expired).unwrap();
    let (success, expired) = run("expired-in-transit");
    assert!(!success, "{expired}");
    assert_eq!(
        expired["results"][0]["public_responses"][0]["result"]["Err"],
        "Expired"
    );

    let expires_at_component = authored.replace(
        ".send(request)",
        ".send_for(request, core::time::Duration::from_millis(20))",
    );
    assert_ne!(expires_at_component, authored);
    fs::write(&source, expires_at_component).unwrap();
    let (success, expired_at_component) = run("expired-at-component");
    assert!(!success, "{expired_at_component}");
    let observed = &expired_at_component["results"][0];
    assert_eq!(
        observed["public_responses"][0]["result"]["Ok"],
        "PortStaged"
    );
    assert_eq!(
        observed["assertions"][0]["assertion"]["name"],
        "All three emitters light up"
    );
    assert_eq!(observed["assertions"][0]["assertion"]["passed"], false);

    let short_effect = authored.replace("effect_ms: 100", "effect_ms: 22");
    assert_ne!(short_effect, authored);
    fs::write(&source, short_effect).unwrap();
    let (success, expired_effect) = run("effect-ended-before-command-deadline");
    assert!(!success, "{expired_effect}");
    let observed = &expired_effect["results"][0];
    assert_eq!(
        observed["public_responses"][0]["result"]["Ok"],
        "PortStaged"
    );
    assert_eq!(
        observed["assertions"][0]["assertion"]["name"],
        "All three emitters light up"
    );
    assert_eq!(observed["assertions"][0]["assertion"]["passed"], false);

    let forged = authored.replace(
        "world::ports(boundary).panel.set.send",
        r#"boundary.bind_ports::<Ports>(&[phoxal::scenario::PortConnection {
            id: "set_panel", scenario_port: "panel.set", occurrence: "strip",
            definition: "uid://7ta7xxryip76yz3q62afeq6yom", controller_port: "emitters.set",
            observes: false,
        }]).panel.set.send"#,
    );
    fs::write(&source, forged).unwrap();
    let (success, rejected) = run("private-port");
    assert!(!success, "{rejected}");
    assert_eq!(rejected["results"][0]["status"], "Failed");
    assert_eq!(
        rejected["results"][0]["public_responses"][0]["result"]["Err"],
        "Authority"
    );

    let wrong_client = r#"#[phoxal::ports]
pub struct WrongClient {
    pub set: phoxal::port::CommandOut<bool>,
}

#[phoxal::ports]
pub struct Ports"#;
    let wrong_type = authored
        .replace("#[phoxal::ports]\npub struct Ports", wrong_client)
        .replace("pub panel: LightClient", "pub panel: WrongClient")
        .replace(".send(request)", ".send(on)");
    fs::write(&source, wrong_type).unwrap();
    let (success, wrong) = run("wrong-payload");
    assert!(!success, "{wrong}");
    let diagnostics = wrong.to_string();
    assert!(
        diagnostics.contains("SetLight") && diagnostics.contains("bool"),
        "{wrong}"
    );

    let (declarations, _) = authored
        .split_once("#[phoxal::scenario(ports = Ports)]")
        .unwrap();
    let foreign_reader = r#"#[phoxal::scenario(ports = Ports)]
async fn probe_foreign_reader(ctx: ScenarioContext) -> Result<(), Error> {
    let rejected = ctx.wait_for(|boundary| {
        let foreign = boundary.bind_ports::<Ports>(&[phoxal::scenario::PortConnection {
            id: "observe_late", scenario_port: "requested", occurrence: "strip",
            definition: "uid://7ta7xxryip76yz3q62afeq6yom", controller_port: "requested",
            observes: true,
        }]);
        match foreign.requested.latest() {
            Ok(None) => Ok(None),
            result => Ok(Some(matches!(result, Err(Error::Authority)))),
        }
    }).await?;
    ctx.check("Protected reader", rejected, "Reader identity is bound to its connection.")
}
"#;
    fs::write(&source, format!("{declarations}{foreign_reader}")).unwrap();
    let (success, protected) = run("foreign-reader");
    assert!(success, "{protected}");
    let check = &protected["results"][0]["assertions"][0]["assertion"];
    assert_eq!(check["name"], "Protected reader");
    assert_eq!(check["passed"], true);

    fs::write(source, authored).unwrap();
    let scenario = folder.path().join("scenario.xml");
    let xml = fs::read_to_string(&scenario).unwrap();
    fs::write(
        scenario,
        xml.replace(
            "from=\"strip.received\" to=\"scenario.late\"",
            "from=\"strip.requested\" to=\"scenario.late\"",
        ),
    )
    .unwrap();
    let (success, wrong) = run("wrong-direction-kind");
    assert!(!success, "{wrong}");
    let diagnostics = wrong.to_string();
    assert!(
        diagnostics.contains("Protocol") && diagnostics.contains("State"),
        "{wrong}"
    );
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
#[ignore = "requires a provisioned Linux VM image and signed launcher"]
fn linux_vm_scenario_contains_host_crash_and_starts_fresh_for_each_seed() {
    scenario_contains_host_crash_and_starts_fresh_for_each_seed();
}

fn scenario_contains_host_crash_and_starts_fresh_for_each_seed() {
    let folder = tempfile::tempdir().unwrap();
    copy_light_panel_example(folder.path());
    let scene = folder.path().join("environment.scene.xml");
    let source = fs::read_to_string(&scene).unwrap();
    fs::write(
        &scene,
        source.replace(
            "</scene>",
            r#"
  <include id="spare" ownership="owned" path="system.xml" position="0.5 0 0" placement="fixed">
    <anchor endpoint="primary"/>
  </include>
</scene>"#,
        ),
    )
    .unwrap();
    let scenario = folder.path().join("scenario.xml");
    let source = fs::read_to_string(&scenario).unwrap();
    let (metadata, _) = source.split_once("  <connection").unwrap();
    fs::write(
        &scenario,
        format!(
            "{metadata}{}",
            r#"
  <connection id="set_panel" from="scenario.panel.set" to="strip.set"/>
  <connection id="set_spare" from="scenario.spare.set" to="spare.set"/>
</scenario>"#
        ),
    )
    .unwrap();
    let controller = folder.path().join("controller/src/lib.rs");
    let source = fs::read_to_string(&controller).unwrap();
    let crashed = source.replace(
        "self.ports.emitters.set.forward(command)?;",
        r#"assert!(command.value.on, "Intentional native Host fault");
            self.ports.emitters.set.forward(command)?;"#,
    );
    assert_ne!(source, crashed);
    fs::write(&controller, crashed).unwrap();
    fs::write(
        folder.path().join("tests/light_panel/src/lib.rs"),
        r#"#![no_std]
use core::time::Duration;
use phoxal::{
    api::Error,
    capabilities::light::{LightClient, SetLight},
    scenario::{Context, ControllerValue, ScenarioContext},
};

#[phoxal::ports]
pub struct Ports { pub panel: LightClient, pub spare: LightClient }

#[phoxal::scenario(ports = Ports)]
async fn contain_crash(ctx: ScenarioContext) -> Result<(), Error> {
    let panel = &["strip", "emitters"];
    let spare = &["spare", "emitters"];
    let panel_light = world::light(panel, "center")?;
    let spare_light = world::light(spare, "center")?;
    let panel_case = world::body(panel, "case")?;
    let spare_case = world::body(spare, "case")?;
    let observe = |boundary: &mut Context| {
        let point = [0., 0., 0.05];
        let normal = [0., 0., -1.];
        let panel = boundary.light_at(panel_light, panel_case, point, normal)?;
        let spare = boundary.light_at(spare_light, spare_case, point, normal)?;
        Ok(panel.zip(spare))
    };
    ctx.at_boundary(|boundary| {
        let mut ports = world::ports(boundary);
        ports.panel.set.send(SetLight { on: true, effect_ms: 100 })?;
        ports.spare.set.send(SetLight { on: true, effect_ms: 100 })
    })?;
    ctx.wait_until(Duration::from_millis(24)).await?;
    let (panel, spare) = ctx.wait_for(observe).await?;
    ctx.check("Each Host starts with live authority", panel.on && spare.on, "Independent sets of emitters")?;
    ctx.at_boundary(|boundary| world::ports(boundary).spare.set.send(SetLight { on: false, effect_ms: 100 }))?;
    ctx.wait_until(Duration::from_millis(42)).await?;
    let (panel, spare) = ctx.wait_for(observe).await?;
    ctx.check(
        "Only the crashed Host loses actuation",
        panel.on && panel.direct_lux > 0. && !spare.on && spare.direct_lux == 0.,
        "The still-running panel keeps driving its own emitters",
    )?;
    ctx.at_boundary(|boundary| {
        let mut ports = world::ports(boundary);
        ports.panel.set.send(SetLight { on: true, effect_ms: 100 })?;
        ports.spare.set.send(SetLight { on: true, effect_ms: 100 })
    })?;
    ctx.next_step().await?;
    let (live, retired) = ctx.wait_for(|boundary| {
        let replies = boundary.responses();
        let result = |system| replies.iter().find(|reply| reply.request.occurrence == system).map(|reply| &reply.result);
        Ok(result("strip").zip(result("spare")).map(|(live, retired)| (
            *live == Ok(ControllerValue::PortStaged),
            *retired == Err(Error::Faulted),
        )))
    }).await?;
    ctx.check("Commands reach only the healthy Host", live && retired, "The crashed process cannot regain authority")
}
"#,
    ).unwrap();

    let report = folder.path().join("results.json");
    let output = cli()
        .arg("test")
        .arg(&scenario)
        .args(["--seed", "7,11", "--report"])
        .arg(&report)
        .env("PHOXAL_BUILD_CACHE", folder.path().join("cache"))
        .env("PHOXAL_STATE_DIR", folder.path().join("state"))
        .env("CARGO_NET_OFFLINE", "true")
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
    let cases = report["results"].as_array().unwrap();
    assert_eq!(cases.len(), 2);
    assert!(
        output.status.success(),
        "{report}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    for (case, seed) in cases.iter().zip([7, 11]) {
        assert_eq!(case["status"], "Passed");
        assert_eq!(case["seed"], seed);
        assert_eq!(case["host_transport"], "linux_vm");
        assert_eq!(case["driver_binaries"].as_object().unwrap().len(), 2);
        assert_eq!(case["assertions"].as_array().unwrap().len(), 3);
        let faults = case["host_faults"].as_object().unwrap();
        assert_eq!(faults.len(), 1, "{faults:?}");
        assert_eq!(faults["spare/emitters/controller"]["time_ns"], 30_000_000);
    }
    assert_ne!(cases[0]["run"], cases[1]["run"]);
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn scenario_exports_physical_assertions_for_each_seed() {
    let directory = tempfile::tempdir().unwrap();
    let report = directory.path().join("results.json");
    let fixture = directory.path().join("scenario-basics");
    copy_settle_example(&fixture);
    let output = cli()
        .arg("test")
        .arg(fixture.join("scenario.xml"))
        .args(["--seed", "7,11", "--report"])
        .arg(&report)
        .env("PHOXAL_BUILD_CACHE", directory.path().join("cache"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let archived: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&report).unwrap()).unwrap();
    assert_eq!(archived["schema"], 1);
    assert_eq!(archived["preparation_error"], serde_json::Value::Null);
    assert_eq!(archived["cancelled"], false);
    let results = archived["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    for (result, seed) in results.iter().zip([7, 11]) {
        assert_eq!(result["seed"], seed);
        assert_eq!(result["status"], "Passed");
        assert_eq!(result["logical_duration_ns"], 600_000_000);
        let assertions = result["assertions"].as_array().unwrap();
        assert_eq!(assertions.len(), 3);
        for (entry, name) in assertions.iter().zip([
            "cube rests on Ground",
            "cube contacts Ground",
            "cube vertical speed settled",
        ]) {
            assert_eq!(entry["assertion"]["name"], name);
            assert_eq!(entry["assertion"]["passed"], true);
        }
        let truth = result["truth"].as_array().unwrap();
        assert_eq!(truth.len(), 1);
        let body = &truth[0]["truth"];
        assert!(body["contacts"].as_u64().unwrap() > 0);
        assert!((body["position_m"][2].as_f64().unwrap() - 0.05).abs() < 0.002);
        assert!(body["linear_velocity_m_s"][2].as_f64().unwrap().abs() < 0.02);
    }
    assert_eq!(results[0]["program_binary"], results[1]["program_binary"]);
    assert_ne!(results[0]["run"], results[1]["run"]);
    assert!(!fixture.join(".phoxal").exists());

    // Change one expectation in the disposable fixture and require a real failed result.
    let source = fixture.join("tests/settle/src/lib.rs");
    let before = std::fs::read_to_string(&source).unwrap();
    let broken = before.replacen(
        "truth.position_m[2] - 0.05",
        "truth.position_m[2] - 0.50",
        1,
    );
    assert_ne!(before, broken);
    std::fs::write(source, broken).unwrap();
    let failed_report = directory.path().join("failed.json");
    let failed = cli()
        .arg("test")
        .arg(fixture.join("scenario.xml"))
        .args(["--seed", "7", "--report"])
        .arg(&failed_report)
        .env("PHOXAL_BUILD_CACHE", directory.path().join("cache"))
        .output()
        .unwrap();
    assert!(!failed.status.success());
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(failed_report).unwrap()).unwrap();
    assert!(report["preparation_error"].is_null());
    let result = &report["results"][0];
    assert_eq!(result["status"], "Failed");
    assert_ne!(result["run"], results[0]["run"]);
    assert!(!fixture.join(".phoxal").exists());
    assert_eq!(result["seed"], 7);
    assert_eq!(result["logical_duration_ns"], 600_000_000);
    let assertions = result["assertions"].as_array().unwrap();
    assert_eq!(assertions.len(), 3);
    assert_eq!(assertions[0]["time_ns"], result["truth_time_ns"]);
    assert_eq!(
        assertions[0]["assertion"]["bodies"],
        serde_json::json!([result["truth"][0]["body"].clone()])
    );
    for (entry, (name, passed)) in assertions.iter().zip([
        ("cube rests on Ground", false),
        ("cube contacts Ground", true),
        ("cube vertical speed settled", true),
    ]) {
        assert_eq!(entry["assertion"]["name"], name);
        assert_eq!(entry["assertion"]["passed"], passed);
    }
}

#[test]
#[ignore = "requires the managed Linux builder"]
fn scenario_captures_and_spawns_a_template_outside_the_scene() {
    let directory = tempfile::tempdir().unwrap();
    let fixture = directory.path();
    copy_fixture(
        example().parent().unwrap(),
        fixture,
        &[
            "runtime-occurrences.scenario.xml",
            "scene.xml",
            "environment.scene.xml",
            "system.xml",
            "components/cube/component.xml",
            "parcel/component.xml",
            "tests/runtime_occurrences/Cargo.toml",
            "tests/runtime_occurrences/src/lib.rs",
        ],
    );
    let scenario = fixture.join("runtime-occurrences.scenario.xml");
    let authored = fs::read_to_string(&scenario).unwrap();
    let scene = fixture.join("environment.scene.xml");
    let placements = fs::read(&scene).unwrap();
    let program = fixture.join("tests/runtime_occurrences/src/lib.rs");
    let rust = fs::read(&program).unwrap();
    let run = |seeds: &str, report: &Path| {
        let output = cli()
            .arg("test")
            .arg(&scenario)
            .args(["--seed", seeds, "--report"])
            .arg(report)
            .env("PHOXAL_BUILD_CACHE", fixture.join("cache"))
            .env("PHOXAL_STATE_DIR", fixture.join("state"))
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<serde_json::Value>(&fs::read(report).unwrap()).unwrap()
    };
    let report = fixture.join("reports.json");
    let results = run("7,11", &report);
    let cases = results["results"].as_array().unwrap();
    assert_eq!(cases.len(), 2);
    for (result, seed) in cases.iter().zip([7, 11]) {
        assert_eq!(result["seed"], seed);
        assert_eq!(result["status"], "Passed");
        assert_eq!(result["assertions"].as_array().unwrap().len(), 7);
        let inputs = result["physical_inputs"].as_array().unwrap();
        assert_eq!(inputs.len(), 5);
        for (index, (input, operation)) in inputs
            .iter()
            .zip(["Spawn", "Clone", "SetPose", "Remove", "Remove"])
            .enumerate()
        {
            assert_eq!(input["time_ns"], index as u64 * 2_000_000_000);
            assert!(input["stimulus"]["Runtime"][operation].is_object());
        }
        assert_eq!(
            inputs[0]["stimulus"]["Runtime"]["Spawn"]["template"]["id"],
            "parcel"
        );
        assert_eq!(
            inputs[0]["stimulus"]["Runtime"]["Spawn"]["pose"]["position_m"],
            serde_json::json!([1.0, 0.0, 0.6])
        );
    }
    assert_ne!(cases[0]["run"], cases[1]["run"]);
    assert_eq!(fs::read(&scene).unwrap(), placements);
    assert_eq!(fs::read_to_string(&scenario).unwrap(), authored);

    let shifted = std::str::from_utf8(&placements).unwrap().replace(
        "position=\"1 0 0.6\"",
        "position=\"1.5 -0.25 0.7\" rotation=\"0 0 0.6 0.8\"",
    );
    fs::write(&scene, &shifted).unwrap();
    let moved = run("7", &fixture.join("shifted.json"));
    let result = &moved["results"][0];
    let spawn = &result["physical_inputs"][0]["stimulus"]["Runtime"]["Spawn"]["pose"];
    assert_eq!(spawn["position_m"], serde_json::json!([1.5, -0.25, 0.7]));
    assert_eq!(
        spawn["rotation_xyzw"],
        serde_json::json!([0., 0., 0.6, 0.8])
    );
    assert_ne!(cases[0]["configuration"], result["configuration"]);
    assert_eq!(fs::read(&program).unwrap(), rust);
    assert_eq!(fs::read_to_string(&scene).unwrap(), shifted);

    // The name and path can still resolve after the referenced identity changes.
    let component = fixture.join("parcel/component.xml");
    let source = fs::read_to_string(&component).unwrap();
    fs::write(
        &component,
        source.replace(
            "uid://naly7ynisncajidttvfvot6rqu",
            "uid://5xznrh2synb5jnc4vguhojdpha",
        ),
    )
    .unwrap();
    let output = cli().arg("validate").arg(&scenario).output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("with the expected UID"));

    fs::write(&component, source).unwrap();
    fs::write(&scenario, authored.replace("id=\"parcel\"", "id=\"crate\"")).unwrap();
    let output = cli()
        .arg("check")
        .arg(&scenario)
        .env("PHOXAL_BUILD_CACHE", fixture.join("cache"))
        .env("CARGO_NET_OFFLINE", "true")
        .output()
        .unwrap();
    assert!(!output.status.success());
    let diagnostics = String::from_utf8_lossy(&output.stderr);
    assert!(
        diagnostics
            .contains("Scenario resource `parcel` needs a matching SpawnTemplate declaration"),
        "{diagnostics}"
    );

    fs::write(&scenario, authored).unwrap();
    fs::write(
        &scene,
        shifted.replace("id=\"parcel_drop\"", "id=\"parcel_start\""),
    )
    .unwrap();
    let output = cli()
        .arg("check")
        .arg(&scenario)
        .env("PHOXAL_BUILD_CACHE", fixture.join("cache"))
        .env("CARGO_NET_OFFLINE", "true")
        .output()
        .unwrap();
    assert!(!output.status.success());
    let diagnostics = String::from_utf8_lossy(&output.stderr);
    assert!(
        diagnostics.contains("Scenario resource `parcel_drop` needs a matching Frame declaration"),
        "{diagnostics}"
    );
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn scenario_can_finish_with_no_checks_and_an_unassigned_scene_component_driver() {
    let directory = tempfile::tempdir().unwrap();
    let fixture = directory.path().join("scenario");
    copy_settle_example(&fixture);
    let scene = fixture.join("environment.scene.xml");
    let source = fs::read_to_string(&scene).unwrap();
    fs::write(
        &scene,
        source.replace(
            "</scene>",
            r#"  <include id="inactive" path="inactive.component.xml" ownership="owned" position="2 0 0.05" placement="free"/>
</scene>"#,
        ),
    )
    .unwrap();
    fs::write(
        fixture.join("inactive.component.xml"),
        r#"<component schema="1" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u" name="Unassigned fixture">
  <solid id="body" geometry="box" size="0.1 0.1 0.1"/>
  <primary body="body"/>
  <driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="65536" fuel_per_callback="2000000"/>
</component>"#,
    )
    .unwrap();
    let driver = fixture.join("driver");
    fs::create_dir_all(driver.join("src")).unwrap();
    let manifest = fs::read_to_string(fixture.join("tests/settle/Cargo.toml")).unwrap();
    fs::write(
        driver.join("Cargo.toml"),
        manifest.replace("phoxal-cube-settle", "phoxal-inactive-driver"),
    )
    .unwrap();
    fs::write(
        driver.join("src/lib.rs"),
        r#"#![no_std]
use phoxal::driver::Driver;
#[derive(Default)]
pub struct Inactive;
#[phoxal::driver]
impl Driver for Inactive {}
"#,
    )
    .unwrap();
    fs::write(
        fixture.join("tests/settle/src/lib.rs"),
        r#"#![no_std]
use core::time::Duration;
use phoxal::{api::Error, scenario::ScenarioContext};
#[phoxal::scenario]
async fn wait(ctx: ScenarioContext) -> Result<(), Error> {
    ctx.wait_until(Duration::from_millis(12)).await
}
"#,
    )
    .unwrap();
    let report_path = directory.path().join("result.json");
    let output = cli()
        .arg("test")
        .arg(fixture.join("scenario.xml"))
        .arg("--report")
        .arg(&report_path)
        .env("PHOXAL_BUILD_CACHE", directory.path().join("cache"))
        .output()
        .unwrap();
    let report: serde_json::Value =
        serde_json::from_slice(&fs::read(report_path).unwrap()).unwrap();
    let result = &report["results"][0];
    assert!(output.status.success(), "{result:#}");
    assert_eq!(result["status"], "Passed");
    assert_eq!(result["logical_duration_ns"], 12_000_000);
    assert_eq!(result["assertions"], serde_json::json!([]));
    assert_eq!(result["driver_binaries"], serde_json::json!({}));
    assert_eq!(result["public_requests"], serde_json::json!([]));
    assert_eq!(result["public_responses"], serde_json::json!([]));
    let warnings = result["setup_warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1);
    let warning = warnings[0].as_str().unwrap();
    assert!(warning.contains("inactive") && warning.contains("Computing"));
    assert!(String::from_utf8_lossy(&output.stderr).contains(warning));
}

/// Actual Cargo/rustc negative proof, with the ordinary Driver source left unchanged.
#[test]
#[ignore = "requires the managed Linux builder"]
fn removing_encoder_is_a_real_compile_failure() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/fixtures/workbench/rover/components/drive");
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().join("authored");
    for file in ["component.xml", "driver/Cargo.toml", "driver/src/lib.rs"] {
        let destination = root.join(file);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::copy(source.join(file), destination).unwrap();
    }
    let component = root.join("component.xml");
    let rust = root.join("driver/src/lib.rs");
    let authored = fs::read(&rust).unwrap();
    let authored_component = fs::read_to_string(&component).unwrap();
    let cache = scratch.path().join("cache");
    let check = || {
        cli()
            .arg("check")
            .arg(&component)
            .env("PHOXAL_BUILD_CACHE", &cache)
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap()
    };
    let passing = check();
    assert!(
        passing.status.success(),
        "{}",
        String::from_utf8_lossy(&passing.stderr)
    );
    fs::write(
        &component,
        authored_component
            .lines()
            .filter(|line| !line.contains("<encoder "))
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
    let output = check();
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(
        error.contains("E0609") && error.contains("joint_axle_encoder"),
        "expected missing generated Encoder field, received: {error}"
    );
    assert_eq!(fs::read(&rust).unwrap(), authored);
    assert!(!root.join("driver/src/physical.rs").exists());
    assert!(!root.join("driver/target").exists());
}
