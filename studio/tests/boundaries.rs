//! Verify the single executable, publication policy, and internal Cargo boundaries.
#[path = "../../tests/support/test_data.rs"]
mod test_data;

use serde::Deserialize;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const STUDIO_PACKAGES: &[&str] = &[
    "phoxal-studio",
    "phoxal-tooling",
    "phoxal-project",
    "phoxal-geometry",
    "phoxal-runtime",
    "phoxal-host",
];

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    manifest_path: PathBuf,
    publish: Option<Vec<String>>,
    targets: Vec<Target>,
    dependencies: Vec<Dependency>,
}

#[derive(Deserialize)]
struct Dependency {
    name: String,
    req: String,
    path: Option<PathBuf>,
    source: Option<String>,
}

#[derive(Deserialize)]
struct Target {
    name: String,
    kind: Vec<String>,
}

fn cargo_metadata(manifest: &Path, options: &[&str]) -> Metadata {
    let output = Command::new(env!("CARGO"))
        .args(["metadata", "--offline", "--locked", "--format-version", "1"])
        .arg("--manifest-path")
        .arg(manifest)
        .args(options)
        .output()
        .expect("run cargo metadata");
    assert!(
        output.status.success(),
        "cargo metadata failed for {}: {}",
        manifest.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice::<Metadata>(&output.stdout).expect("parse cargo metadata")
}

fn active_package_names(manifest: &Path, target: &str, features: Option<&str>) -> BTreeSet<String> {
    // Cargo metadata unifies features across the workspace, even for a member manifest.
    // Cargo tree reports the normal, build, and dev edges selected for this package.
    let mut command = Command::new(env!("CARGO"));
    command
        .args(["tree", "--offline", "--locked", "--no-default-features"])
        .arg("--manifest-path")
        .arg(manifest)
        .args(["--target", target, "--edges", "normal,build,dev"])
        .args([
            "--color",
            "never",
            "--prefix",
            "none",
            "--format",
            "package {p}",
        ]);
    if let Some(features) = features {
        command.args(["--features", features]);
    }
    let output = command.output().expect("run cargo tree");
    assert!(
        output.status.success(),
        "cargo tree failed for {}: {}",
        manifest.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    let names: BTreeSet<_> = String::from_utf8(output.stdout)
        .expect("cargo tree must be UTF-8")
        .lines()
        .filter_map(|line| line.strip_prefix("package "))
        .map(|line| {
            line.split_whitespace()
                .next()
                .expect("Cargo package name")
                .to_owned()
        })
        .collect();
    assert!(
        !names.is_empty(),
        "empty dependency tree for {}",
        manifest.display()
    );
    names
}

fn check_local_package(repo: &Path, package: &Package) {
    if !package.manifest_path.starts_with(repo) {
        return;
    }
    assert_eq!(
        package.publish.as_deref(),
        Some(&[][..]),
        "Local package {} must declare publish = false",
        package.manifest_path.display()
    );
    let binaries: Vec<_> = package
        .targets
        .iter()
        .filter(|target| target.kind.iter().any(|kind| kind == "bin"))
        .map(|target| target.name.as_str())
        .collect();
    if package.name == "phoxal-studio" {
        assert_eq!(binaries, ["phoxal-studio"]);
        assert!(
            package
                .targets
                .iter()
                .flat_map(|target| &target.kind)
                .all(|kind| matches!(kind.as_str(), "bin" | "test" | "custom-build")),
            "Studio may expose only its binary and its test targets"
        );
    } else if package.name == "phoxal-host" {
        assert_eq!(binaries, ["phoxal-host"]);
    } else if STUDIO_PACKAGES.contains(&package.name.as_str()) {
        assert!(binaries.is_empty(), "{} is library-only", package.name);
    }
}

fn host_target() -> String {
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let output = Command::new(rustc)
        .args(["--version", "--verbose"])
        .output()
        .expect("query the Rust compiler");
    assert!(output.status.success(), "rustc failed to report its host");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .expect("rustc host target triple")
        .to_owned()
}

fn check_authored_dependencies(package: &Package) {
    let path = package.manifest_path.display();
    if let Some(sdk) = package.dependencies.iter().find(|dep| dep.name == "phoxal") {
        assert!(
            sdk.path.is_none()
                && sdk.req.starts_with('=')
                && sdk.source.as_deref().is_some_and(|source| {
                    source.starts_with("registry+") || source.starts_with("sparse+")
                }),
            "{path}: declare Phoxal by exact registry version"
        );
    }
    assert!(
        package
            .dependencies
            .iter()
            .all(|dep| !STUDIO_PACKAGES.contains(&dep.name.as_str())),
        "{path} exposes an internal Studio package"
    );
}

fn check_authored_snapshot(root: &Path) {
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory).unwrap() {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            if kind.is_dir()
                && !entry.file_name().to_string_lossy().starts_with('.')
                && entry.file_name() != "target"
            {
                pending.push(entry.path());
            } else if kind.is_file() && entry.file_name() == "Cargo.toml" {
                for package in cargo_metadata(&entry.path(), &["--no-deps"]).packages {
                    check_local_package(root, &package);
                    check_authored_dependencies(&package);
                }
            }
        }
    }
}

#[test]
#[ignore = "requires a Git checkout and offline metadata for all repository packages"]
fn package_boundaries() {
    let application = Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo = application
        .parent()
        .unwrap()
        .canonicalize()
        .expect("find repository");
    assert!(
        !application.join("src/lib.rs").exists(),
        "Studio is binary-only"
    );

    // Include Studio-owned packages and fixtures, including newly added local packages.
    let output = Command::new("git")
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
            "--",
            "Cargo.toml",
            "**/Cargo.toml",
        ])
        .current_dir(&repo)
        .output()
        .expect("list repository manifests");
    assert!(
        output.status.success(),
        "git ls-files failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let paths = String::from_utf8(output.stdout).expect("manifest paths must be UTF-8");
    for path in paths.split_terminator('\0').collect::<BTreeSet<_>>() {
        let manifest = repo.join(path);
        if manifest.is_file() {
            for package in cargo_metadata(&manifest, &["--no-deps"]).packages {
                check_local_package(&repo, &package);
                if path.starts_with("tests/fixtures/") {
                    check_authored_dependencies(&package);
                }
            }
        }
    }

    for snapshot in ["library", "examples"] {
        check_authored_snapshot(&test_data::path(snapshot));
    }

    let desktop = [
        "bevy",
        "bevy_egui",
        "egui",
        "egui_extras",
        "wgpu",
        "winit",
        "rfd",
        "muda",
    ];
    let execution = ["cmake", "rapier3d-f64", "gltf", "image", "glam"];
    let sdk_forbidden = [
        &desktop[..],
        &execution,
        &["xmlparser", "toml_edit"],
        STUDIO_PACKAGES,
    ]
    .concat();
    let tooling_forbidden = [
        &desktop[..],
        &execution,
        &[
            "phoxal-studio",
            "phoxal-project",
            "phoxal-geometry",
            "phoxal-runtime",
        ],
    ]
    .concat();
    let project_forbidden = [
        &desktop[..],
        &execution,
        &["phoxal-studio", "phoxal-geometry", "phoxal-runtime"],
    ]
    .concat();
    let geometry_forbidden = [
        &desktop[..],
        &["cmake", "phoxal-studio", "phoxal-project", "phoxal-runtime"],
    ]
    .concat();
    let runtime_forbidden = [
        &desktop[..],
        &[
            "rapier3d-f64",
            "gltf",
            "image",
            "glam",
            "phoxal-studio",
            "phoxal-project",
            "phoxal-tooling",
            "phoxal-geometry",
        ],
    ]
    .concat();
    // The Studio workspace also resolves platform dependencies for its native application.
    // Only the active platform's package sources are required for offline graph checks.
    let host = host_target();
    let studio = cargo_metadata(
        &application.join("Cargo.toml"),
        &["--filter-platform", &host],
    );
    for package in &studio.packages {
        check_local_package(&repo, package);
    }
    let sdk = studio
        .packages
        .iter()
        .find(|package| package.name == "phoxal")
        .expect("Studio resolves the portable SDK");
    assert!(
        sdk.id
            .starts_with("git+https://github.com/phoxal/phoxal.git?rev=")
    );
    assert_eq!(sdk.publish.as_deref(), Some(&[][..]));
    for (manifest, features, forbidden) in [
        (
            sdk.manifest_path.clone(),
            Some("std"),
            sdk_forbidden.as_slice(),
        ),
        (
            repo.join("crates/tooling/Cargo.toml"),
            None,
            tooling_forbidden.as_slice(),
        ),
        (
            repo.join("crates/project/Cargo.toml"),
            None,
            project_forbidden.as_slice(),
        ),
        (
            repo.join("crates/geometry/Cargo.toml"),
            None,
            geometry_forbidden.as_slice(),
        ),
        (
            repo.join("crates/runtime/Cargo.toml"),
            None,
            runtime_forbidden.as_slice(),
        ),
    ] {
        let packages = active_package_names(&manifest, &host, features);
        let unexpected: Vec<_> = packages
            .iter()
            .filter(|name| forbidden.contains(&name.as_str()))
            .collect();
        assert!(
            unexpected.is_empty(),
            "{} has forbidden dependencies: {unexpected:?}",
            manifest.display()
        );
    }
}
