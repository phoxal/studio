use super::{cli, copy_fixture, example};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use toml_edit::DocumentMut;

const SYSTEM_UID: &str = "uid://5xznrh2synb5jnc4vguhojdpha";

fn git(repository: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(repository)
        .args([
            "-c",
            "user.name=Published Library Fixture",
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
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}

fn write_catalog(repository: &Path) {
    let system = repository.join("systems/cube");
    copy_fixture(
        example().parent().unwrap(),
        &system,
        &[
            "scenario.xml",
            "environment.scene.xml",
            "system.xml",
            "components/cube/component.xml",
            "tests/settle/Cargo.toml",
            "tests/settle/src/lib.rs",
        ],
    );
    let scenario = fs::read_to_string(system.join("scenario.xml"))
        .unwrap()
        .replace(
            "</scenario>",
            "  <connection id=\"sample\" from=\"cube.sample\" to=\"scenario.sample\"/>\n</scenario>",
        );
    fs::write(system.join("scenario.xml"), &scenario).unwrap();
    fs::write(
        system.join("repeat.scenario.xml"),
        scenario
            .replace(
                "uid://ee6kz6whyneopj6k6bquudc7ku",
                "uid://bgsdl2qykjd5zloxlzuy2ag7eu",
            )
            .replace("Scenario basics", "Repeat cube drop")
            .replace("tests/settle/Cargo.toml", "tests/repeat/Cargo.toml"),
    )
    .unwrap();
    fs::write(
        system.join("project.xml"),
        r#"<project schema="1" uid="uid://swfa4qrzdd5hnxjtzmi4tgcpum" name="Published cube" entry="system.xml" length_unit="mm">
  <definition path="system.xml"/>
  <definition path="components/cube/component.xml"/>
  <definition path="environment.scene.xml"/>
  <definition path="scenario.xml"/>
  <definition path="repeat.scenario.xml"/>
</project>"#,
    )
    .unwrap();
    let definition = system.join("system.xml");
    fs::write(
        &definition,
        fs::read_to_string(&definition).unwrap().replace(
            "</system>",
            r#"  <host component="geometry" computing="host"/>
  <behavior id="sampler" path="../../behaviors/sampler/behavior.xml"/>
  <controller>
    <export_port port="sample" target="sampler.sample"/>
  </controller>
</system>"#,
        ),
    )
    .unwrap();
    let geometry = system.join("components/cube/component.xml");
    fs::write(
        &geometry,
        fs::read_to_string(&geometry).unwrap().replace(
            "</component>",
            "  <computing id=\"host\" body=\"body\" profile=\"phoxal.virtual.v1\"/>\n</component>",
        ),
    )
    .unwrap();
    let settle = system.join("tests/settle");
    let repeat = system.join("tests/repeat");
    fs::create_dir_all(repeat.join("src")).unwrap();
    let guest_source = r#"#![no_std]

use phoxal::{api::Error, port::StateIn, scenario::ScenarioContext};
use shared::{LIBRARY_TARGET, Pulse, REVISION};

#[phoxal::ports]
pub struct Ports {
    pub sample: StateIn<Pulse>,
}

#[phoxal::scenario(ports = Ports)]
async fn settle(ctx: ScenarioContext) -> Result<(), Error> {
    let sample = ctx.wait_for(|boundary| {
        Ok(world::ports(boundary).sample.latest()?.map(|sample| sample.value))
    }).await?;
    ctx.check(
        "Shared payload survives relocation",
        sample.reading == 42 && REVISION == "first" && LIBRARY_TARGET == "fixture_rust_shared",
        "The test and Behavior use the selected Library crate with its original Rust target name.",
    )
}
"#;
    for package in [&settle, &repeat] {
        fs::write(package.join("src/lib.rs"), guest_source).unwrap();
    }
    let mut guest = fs::read_to_string(settle.join("Cargo.toml")).unwrap();
    guest.push_str(
        "shared = { package = \"fixture-rust-shared\", path = \"../../../../rust/shared\" }\n",
    );
    fs::write(settle.join("Cargo.toml"), &guest).unwrap();
    fs::write(
        repeat.join("Cargo.toml"),
        guest.replace("phoxal-cube-settle", "phoxal-cube-repeat"),
    )
    .unwrap();

    let shared = repository.join("rust/shared");
    let leaf = repository.join("rust/leaf");
    let sampler = repository.join("behaviors/sampler");
    fs::create_dir_all(shared.join("src")).unwrap();
    fs::create_dir_all(leaf.join("src")).unwrap();
    fs::create_dir_all(sampler.join("src")).unwrap();
    fs::write(
        shared.join("Cargo.toml"),
        r#"[package]
name = "fixture-rust-shared"
version = "0.1.0"
edition = "2024"
publish = false

[dependencies]
phoxal = { version = "=1.0.0-alpha.1", default-features = false }
leaf = { package = "fixture-rust-leaf", path = "../leaf" }
"#,
    )
    .unwrap();
    fs::write(
        shared.join("src/lib.rs"),
        r#"#![no_std]

pub const LIBRARY_TARGET: &str = module_path!();
pub use leaf::REVISION;

#[phoxal::payload]
pub struct Pulse {
    pub reading: u16,
}
"#,
    )
    .unwrap();
    fs::write(
        leaf.join("Cargo.toml"),
        r#"[package]
name = "fixture-rust-leaf"
version = "0.1.0"
edition = "2024"
publish = false

[lib]
name = "fixture_leaf_api"
"#,
    )
    .unwrap();
    fs::write(
        leaf.join("src/lib.rs"),
        "#![no_std]\npub const REVISION: &str = \"first\";\n",
    )
    .unwrap();
    fs::write(
        sampler.join("behavior.xml"),
        r#"<behavior schema="1" uid="uid://djwhigjvffdnlatgdfwp5dkmoq" version="0.1.0" name="Shared sample" entry="Sample"/>"#,
    )
    .unwrap();
    fs::write(
        sampler.join("Cargo.toml"),
        r#"[package]
name = "fixture-sampler"
version = "0.1.0"
edition = "2024"
publish = false

[dependencies]
phoxal = { version = "=1.0.0-alpha.1", default-features = false }
shared = { package = "fixture-rust-shared", path = "../../rust/shared" }
"#,
    )
    .unwrap();
    fs::write(
        sampler.join("src/lib.rs"),
        r#"#![no_std]

use core::time::Duration;
use phoxal::{api::Error, behavior::Context, port::StateOut};
use shared::Pulse;

#[phoxal::ports]
pub struct Ports {
    pub sample: StateOut<Pulse>,
}

pub struct Sample {
    ports: Ports,
}

#[phoxal::behavior(ports = Ports)]
impl Sample {
    fn new(ports: Ports) -> Self {
        Self { ports }
    }

    #[phoxal::step(hz = 100)]
    fn publish(&mut self, _: &Context) -> Result<(), Error> {
        self.ports.sample.publish_for(Pulse { reading: 42 }, Duration::from_millis(100))
    }
}
"#,
    )
    .unwrap();
}

fn release(repository: &Path, tag: &str) -> String {
    git(repository, &["add", "."]);
    git(repository, &["commit", "--quiet", "-m", tag]);
    git(repository, &["tag", tag]);
    git(repository, &["rev-parse", "HEAD"])
}

fn decode(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn manifest(directory: &Path) -> DocumentMut {
    fs::read_to_string(directory.join("Cargo.toml"))
        .unwrap()
        .parse()
        .unwrap()
}

fn local_dependency(project: &Path, directory: &Path, name: &str) -> PathBuf {
    let declaring = manifest(directory);
    let dependency = &declaring["dependencies"][name];
    let path = Path::new(dependency["path"].as_str().unwrap());
    assert!(path.is_relative(), "{}", path.display());
    let target = directory.join(path).canonicalize().unwrap();
    assert!(target.starts_with(project), "{}", target.display());
    assert_eq!(
        dependency["package"].as_str(),
        manifest(&target)["package"]["name"].as_str()
    );
    target
}

#[test]
fn published_system_copy_keeps_a_package_shared_by_two_scenarios() {
    let scratch = tempfile::tempdir().unwrap();
    let repository = scratch.path().join("catalog");
    write_catalog(&repository);
    let repeat = repository.join("systems/cube/repeat.scenario.xml");
    fs::write(
        &repeat,
        fs::read_to_string(&repeat)
            .unwrap()
            .replace("tests/repeat/Cargo.toml", "tests/settle/Cargo.toml"),
    )
    .unwrap();
    git(&repository, &["init", "--quiet"]);
    let commit = release(&repository, "v1.0.0");
    let command = || {
        let mut command = cli();
        command
            .env("PHOXAL_LIBRARY_CACHE", scratch.path().join("cache"))
            .env("PHOXAL_STATE_DIR", scratch.path().join("state"));
        command
    };
    decode(
        command()
            .args(["library", "fetch", "--repository"])
            .arg(&repository)
            .args(["--tag", "v1.0.0", "--commit", &commit])
            .output()
            .unwrap(),
    );
    let project = scratch.path().join("phoxal").join("copy");
    decode(
        command()
            .args(["project", "create-from-system", SYSTEM_UID])
            .args([
                "--tag",
                "v1.0.0",
                "--commit",
                &commit,
                "--name",
                "Editable cube",
            ])
            .arg("--destination")
            .arg(&project)
            .output()
            .unwrap(),
    );
    let validated = decode(
        command()
            .args(["project", "validate"])
            .arg(&project)
            .output()
            .unwrap(),
    );
    assert_eq!(validated["library"]["commit"], commit);
    for scenario in ["scenario.xml", "repeat.scenario.xml"] {
        assert!(
            fs::read_to_string(project.join(scenario))
                .unwrap()
                .contains("tests/settle/Cargo.toml")
        );
    }
    assert!(project.join("tests/settle/src/lib.rs").is_file());
    assert!(!project.join("tests/repeat").exists());
}

#[test]
fn bundled_library_resolves_exact_pins_without_an_installed_cache() {
    const ASSEMBLY: &str = "uid://fivcukrkfivcukrkfivcukrkfi";
    const LEAF: &str = "uid://5u2vlk3f5ybyl3faf6d5pozqym";
    let scratch = tempfile::tempdir().unwrap();
    let repository = scratch.path().join("catalog");
    write_catalog(&repository);
    fs::create_dir_all(repository.join("components/assembly")).unwrap();
    fs::create_dir_all(repository.join("components/leaf")).unwrap();
    fs::write(
        repository.join("components/assembly/component.xml"),
        format!(
            r#"<component schema="1" uid="{ASSEMBLY}" version="1.0.0" name="Linked assembly">
  <include id="member" path="../leaf/component.xml" ownership="external" uid="{LEAF}"/>
  <primary child="member"/>
</component>"#
        ),
    )
    .unwrap();
    let leaf = format!(
        r#"<component schema="1" uid="{LEAF}" version="1.0.0" name="Library leaf">
  <solid id="body" geometry="box" size="0.03 0.02 0.01"/>
  <primary body="body"/>
</component>"#
    );
    fs::write(repository.join("components/leaf/component.xml"), &leaf).unwrap();
    git(&repository, &["init", "--quiet"]);
    let commit = release(&repository, "v1.0.0");
    let contents = scratch.path().join("Phoxal.app/Contents");
    let resources = contents.join("Resources/.phoxal-release-library");
    decode(
        cli()
            .env("PHOXAL_LIBRARY_CACHE", &resources)
            .args(["library", "fetch", "--repository"])
            .arg(&repository)
            .args(["--tag", "v1.0.0", "--commit", &commit])
            .output()
            .unwrap(),
    );
    let binary = contents.join("MacOS/phoxal-studio");
    fs::create_dir_all(binary.parent().unwrap()).unwrap();
    let original = env!("CARGO_BIN_EXE_phoxal-studio");
    fs::hard_link(original, &binary)
        .or_else(|_| fs::copy(original, &binary).map(|_| ()))
        .unwrap();
    let cache = scratch.path().join("empty-cache");
    let command = || {
        let mut command = Command::new(&binary);
        command
            .env("PHOXAL_LIBRARY_CACHE", &cache)
            .env("PHOXAL_STATE_DIR", scratch.path().join("state"));
        command
    };

    let default = decode(command().args(["library", "search"]).output().unwrap());
    assert_eq!(default["catalog"]["origin"], "builtin");
    assert_eq!(default["catalog"]["commit"], commit);
    let exact = decode(
        command()
            .args(["library", "search", "--tag", "v1.0.0", "--commit", &commit])
            .output()
            .unwrap(),
    );
    assert_eq!(exact, default);
    let project = scratch.path().join("copy");
    let created = decode(
        command()
            .args(["project", "create-from-system", SYSTEM_UID])
            .args([
                "--tag",
                "v1.0.0",
                "--commit",
                &commit,
                "--name",
                "Editable cube",
            ])
            .arg("--destination")
            .arg(&project)
            .output()
            .unwrap(),
    );
    assert_eq!(created["library"]["commit"], commit);
    assert!(!cache.exists());

    let pin = decode(
        command()
            .current_dir(&project)
            .args([
                "project", "pin", ASSEMBLY, "--tag", "v1.0.0", "--commit", &commit,
            ])
            .output()
            .unwrap(),
    );
    let alias = pin["alias"].as_str().unwrap();
    let local_library = project.join(".phoxal-release-library");
    fs::rename(&resources, scratch.path().join("removed-resources")).unwrap();
    let system = fs::read(project.join("system.xml")).unwrap();
    let before = fs::read(project.join("project.xml")).unwrap();
    let copy = |alias: &str| {
        command()
            .current_dir(&project)
            .args(["component", "copy", "--library-alias", alias])
            .output()
            .unwrap()
    };
    let unknown = copy("missing");
    assert!(!unknown.status.success());
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("no Library alias missing"));
    assert_eq!(fs::read(project.join("project.xml")).unwrap(), before);
    let copied = decode(copy(alias));
    assert_ne!(copied["uid"], ASSEMBLY);
    let report = decode(
        command()
            .current_dir(&project)
            .args(["project", "validate"])
            .output()
            .unwrap(),
    );
    assert_eq!(report["library"]["commit"], commit);
    let dependency = report["library"]["dependencies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|pin| pin["uid"] == LEAF)
        .unwrap()["id"]
        .as_str()
        .unwrap();
    let entry = copied["entry"].as_str().unwrap();
    let definition = report["definitions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|definition| definition["entry"] == entry)
        .unwrap();
    assert_eq!(definition["origin"]["uid"], ASSEMBLY);
    assert_eq!(definition["origin"]["version"], "1.0.0");
    let source = fs::read_to_string(entry).unwrap();
    assert!(source.contains(&format!("dependency=\"{dependency}\"")));
    assert_eq!(fs::read(project.join("system.xml")).unwrap(), system);
    assert_eq!(
        fs::read_to_string(
            local_library
                .join("v1.0.0")
                .join(&commit)
                .join("source/components/leaf/component.xml")
        )
        .unwrap(),
        leaf
    );
    assert!(!cache.exists());

    let absent = command()
        .args(["library", "search", "--builtin"])
        .output()
        .unwrap();
    assert!(!absent.status.success());
    assert!(String::from_utf8_lossy(&absent.stderr).contains("bundle has no offline Library"));
}

#[test]
fn replaces_an_attached_library_component_with_its_editable_copy() {
    let scratch = tempfile::tempdir().unwrap();
    let repository = scratch.path().join("catalog");
    let part = repository.join("components/chassis");
    fs::create_dir_all(&part).unwrap();
    let uid = "uid://fivcukrkfivcukrkfivcukrkfi";
    fs::write(
        part.join("component.xml"),
        format!(
            r#"<component schema="1" uid="{uid}" version="1.0.0" name="Chassis">
  <solid id="body" geometry="box" size="0.03 0.02 0.01"/>
  <solid id="cover" geometry="glb" asset="cover.glb" collider="convex"/>
  <primary body="body"/>
</component>"#
        ),
    )
    .unwrap();
    let model = super::test_data::path(
        "library/components/power-and-safety/makita-bl1860b/assets/model.glb",
    );
    let different_model =
        super::test_data::path("library/components/sensing/bno085-imu/assets/model.glb");
    fs::copy(model, part.join("cover.glb")).unwrap();
    git(&repository, &["init", "--quiet"]);
    let commit = release(&repository, "v1.0.0");
    let project = scratch.path().join("collector");
    let run = |arguments: &[&str]| {
        cli()
            .env("PHOXAL_LIBRARY_CACHE", scratch.path().join("cache"))
            .env("PHOXAL_STATE_DIR", scratch.path().join("state"))
            .current_dir(if project.is_dir() {
                &project
            } else {
                scratch.path()
            })
            .args(arguments)
            .output()
            .unwrap()
    };
    decode(run(&[
        "library",
        "fetch",
        "--repository",
        repository.to_str().unwrap(),
        "--tag",
        "v1.0.0",
        "--commit",
        &commit,
    ]));
    decode(run(&[
        "project",
        "create",
        "--name",
        "Collector",
        "--destination",
        project.to_str().unwrap(),
    ]));
    let pin = decode(run(&[
        "project", "pin", uid, "--tag", "v1.0.0", "--commit", &commit,
    ]));
    let alias = pin["alias"].as_str().unwrap();
    let bracket = decode(run(&[
        "component",
        "create",
        "--name",
        "Bracket",
        "--folder",
        "bracket",
    ]));
    let bracket = bracket["definition"].as_str().unwrap();
    let path = project.join(bracket);
    let source = fs::read_to_string(&path).unwrap().replacen(
        "/>",
        r#">
  <solid id="bracket" geometry="box" size="0.03 0.02 0.01"/>
  <primary body="bracket"/>
</component>"#,
        1,
    );
    fs::write(path, source).unwrap();
    let system = project.join("system.xml");
    let before = fs::read_to_string(&system).unwrap().replacen(
        "/>",
        &format!(
            r#">
<include id="frame" ownership="library" dependency="{alias}" position="0.03 0 0"/>
<include id="bracket" ownership="owned" path="{bracket}"/>
<primary child="frame"/>
<attachment id="frame_attachment" a="frame.solid:body" b="bracket.solid:bracket" frame_a="-0.015 0 0" frame_b="0.015 0 0"/>
<attachment id="cover_attachment" a="frame.solid:cover" b="bracket.solid:bracket" frame_a="-0.015 0 0" frame_b="0.015 0 0"/>
</system>"#
        ),
        1,
    );
    fs::write(&system, &before).unwrap();
    let copied = decode(run(&["component", "copy", "--library-alias", alias]));
    let path = PathBuf::from(copied["entry"].as_str().unwrap());
    let copied = path
        .strip_prefix(project.canonicalize().unwrap())
        .unwrap()
        .to_str()
        .unwrap();
    let original_copy = fs::read_to_string(&path).unwrap();
    let asset = original_copy
        .split("asset=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    let asset = path.parent().unwrap().join(asset);
    let original_asset = fs::read(&asset).unwrap();
    let apply = |dry_run: bool| {
        let revisions = decode(run(&[
            "project",
            "revisions",
            "--definition",
            "system.xml",
            "--definition",
            copied,
        ]));
        let revision = |definition| {
            &revisions["documents"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["definition"] == definition)
                .unwrap()["document_revision"]
        };
        fs::write(
            project.join("replace.json"),
            json!({"documents":[{
                "definition":"system.xml", "if_revision":revision("system.xml"),
                "edits":[{
                    "op":"replace_component", "id":"frame", "component":copied,
                    "component_if_revision":revision(copied)
                }]
            }]})
            .to_string(),
        )
        .unwrap();
        let mut arguments = vec!["project", "apply", "--input", "replace.json"];
        if dry_run {
            arguments.push("--dry-run");
        }
        run(&arguments)
    };
    let rejected = |diagnostic: &str| {
        let output = apply(false);
        assert!(!output.status.success());
        let message = String::from_utf8_lossy(&output.stderr);
        assert!(message.contains(diagnostic), "{message}");
        assert_eq!(fs::read_to_string(&system).unwrap(), before);
    };
    for (changed, diagnostic) in [
        (
            original_copy.replace("0.03 0.02 0.01", "0.04 0.02 0.01"),
            "changes the geometry of attached Solid frame/body",
        ),
        (
            original_copy.replace(r#"id="body" "#, r#"id="body" position="0.0000005 0 0" "#),
            "changes the pose of attached Solid frame/body",
        ),
        (
            original_copy.replace(&format!(r#" from-uid="{uid}" from-version="1.0.0""#), ""),
            "Choose an editable copy of the installed Library Component",
        ),
    ] {
        assert_ne!(changed, original_copy);
        fs::write(&path, changed).unwrap();
        rejected(diagnostic);
    }
    let renamed = original_copy.replace(r#"name="Chassis""#, r#"name="Editable chassis""#);
    fs::write(&path, &renamed).unwrap();
    fs::copy(different_model, &asset).unwrap();
    rejected("differs from the original asset");
    fs::write(asset, original_asset).unwrap();

    let preview = decode(apply(true));
    assert_eq!(fs::read_to_string(&system).unwrap(), before);
    let after = decode(apply(false));
    assert_eq!(after["documents"], preview["documents"]);
    let saved = fs::read_to_string(&system).unwrap();
    assert!(
        saved.contains(&format!(r#"ownership="owned" path="{copied}""#)),
        "{saved}"
    );
    for attachment in before
        .lines()
        .filter(|line| line.starts_with("<attachment"))
    {
        assert!(saved.contains(attachment), "{saved}");
    }
    assert_eq!(fs::read_to_string(path).unwrap(), renamed);
}

#[test]
#[ignore = "requires a provisioned managed build and runtime environment"]
fn published_system_copy_keeps_shared_scenario_cargo_dependencies_portable() {
    let scratch = tempfile::tempdir().unwrap();
    let repository = scratch.path().join("catalog");
    write_catalog(&repository);
    git(&repository, &["init", "--quiet"]);
    let first = release(&repository, "v1.0.0");
    fs::write(
        repository.join("rust/leaf/src/lib.rs"),
        "#![no_std]\npub const REVISION: &str = \"second\";\n",
    )
    .unwrap();
    let second = release(&repository, "v2.0.0");

    let command = || {
        let mut command = cli();
        command
            .env("PHOXAL_LIBRARY_CACHE", scratch.path().join("cache"))
            .env("PHOXAL_STATE_DIR", scratch.path().join("state"));
        command
    };
    let fetch = |tag: &str, commit: &str| {
        decode(
            command()
                .args(["library", "fetch", "--repository"])
                .arg(&repository)
                .args(["--tag", tag, "--commit", commit])
                .output()
                .unwrap(),
        )
    };
    let create = |tag: &str, commit: &str, destination: &Path| {
        command()
            .args(["project", "create-from-system", SYSTEM_UID])
            .args(["--tag", tag, "--commit", commit, "--name", "Editable cube"])
            .arg("--destination")
            .arg(destination)
            .output()
            .unwrap()
    };
    let installed_first = fetch("v1.0.0", &first);
    let installed_second = fetch("v2.0.0", &second);

    let original_destination = scratch.path().join("copy");
    assert_eq!(
        decode(create("v1.0.0", &first, &original_destination))["library"]["commit"],
        first
    );
    let moved_parent = scratch.path().join("moved Projects");
    fs::create_dir(&moved_parent).unwrap();
    let project = moved_parent.join("cube");
    fs::rename(&original_destination, &project).unwrap();
    let project = project.canonicalize().unwrap();
    let result = decode(
        command()
            .args(["project", "validate"])
            .arg(&project)
            .output()
            .unwrap(),
    );
    assert_eq!(result["library"]["commit"], first);
    assert_eq!(result["length_unit"], "mm");
    let scenarios = result["definitions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|definition| definition["kind"] == "scenario")
        .count();
    assert_eq!(scenarios, 2);

    let first_shared = local_dependency(&project, &project.join("tests/settle"), "shared");
    let second_shared = local_dependency(&project, &project.join("tests/repeat"), "shared");
    assert_eq!(first_shared, second_shared);
    let bundled = project
        .join(".phoxal-release-library/v1.0.0")
        .join(&first)
        .join("source");
    assert_eq!(first_shared, bundled.join("rust/shared"));
    assert_eq!(
        local_dependency(&project, &bundled.join("behaviors/sampler"), "shared"),
        first_shared
    );
    let copied_leaf = local_dependency(&project, &first_shared, "leaf");
    let original = Path::new(installed_first["source"].as_str().unwrap());
    for package in ["rust/shared", "rust/leaf", "behaviors/sampler"] {
        assert_eq!(
            fs::read(bundled.join(package).join("Cargo.toml")).unwrap(),
            fs::read(original.join(package).join("Cargo.toml")).unwrap()
        );
    }
    assert_eq!(
        manifest(&first_shared)["package"]["name"].as_str(),
        Some("fixture-rust-shared")
    );
    assert_eq!(
        manifest(&copied_leaf)["lib"]["name"].as_str(),
        Some("fixture_leaf_api")
    );
    assert_eq!(
        fs::read(copied_leaf.join("src/lib.rs")).unwrap(),
        fs::read(original.join("rust/leaf/src/lib.rs")).unwrap()
    );
    let mut shared_count = 0;
    let mut pending = vec![project.clone()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                pending.push(entry.path());
            } else if entry.file_name() == "Cargo.toml"
                && manifest(entry.path().parent().unwrap())["package"]["name"]
                    .as_str()
                    .is_some_and(|name| name.starts_with("fixture-rust-shared"))
            {
                shared_count += 1;
            }
        }
    }
    assert_eq!(shared_count, 1);

    let cache = scratch.path().join("cache");
    let unavailable = scratch.path().join("unavailable Library cache");
    fs::rename(&cache, &unavailable).unwrap();
    let report_path = scratch.path().join("scenario.json");
    let run = command()
        .args(["test", "--seed", "7", "--report"])
        .arg(&report_path)
        .arg(project.join("scenario.xml"))
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}\n{}",
        fs::read_to_string(&report_path).unwrap_or_default(),
        String::from_utf8_lossy(&run.stderr)
    );
    let report: Value = serde_json::from_slice(&fs::read(report_path).unwrap()).unwrap();
    assert_eq!(report["results"][0]["status"], "Passed", "{report}");
    fs::rename(unavailable, cache).unwrap();

    let foreign = Path::new(installed_second["source"].as_str().unwrap())
        .join("rust/leaf")
        .canonicalize()
        .unwrap();
    let source = repository.join("rust/shared/Cargo.toml");
    let mut shared = manifest(source.parent().unwrap());
    shared["dependencies"]["leaf"]["path"] = toml_edit::value(foreign.to_str().unwrap());
    fs::write(source, shared.to_string()).unwrap();
    let outside = release(&repository, "v3.0.0");
    fetch("v3.0.0", &outside);
    let rejected_destination = scratch.path().join("rejected copy");
    let rejected = create("v3.0.0", &outside, &rejected_destination);
    assert!(!rejected.status.success());
    let error = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        error.contains("outside the installed Library snapshot"),
        "{error}"
    );
    assert!(error.contains(foreign.to_str().unwrap()), "{error}");
    assert!(rejected.stdout.is_empty());
    assert!(!rejected_destination.exists());
}
