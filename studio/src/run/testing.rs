//! Shared real-source fixtures for execution and desktop qualification.
use crate::run::Prepared;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

pub(crate) fn starter() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/starter");
    copy(&path, dir.path(), Path::new("."));
    let entry = dir.path().join("scenario.xml");
    (dir, entry)
}

pub(crate) fn two_rovers() -> (tempfile::TempDir, PathBuf) {
    let (dir, entry) = starter();
    let xml = std::fs::read_to_string(&entry).unwrap();
    let second = xml
        .lines()
        .find(|line| line.contains("id=\"rover\""))
        .unwrap()
        .replace("id=\"rover\"", "id=\"second\"")
        .replace("-0.52 0", "-0.52 1.5");
    std::fs::write(
        &entry,
        xml.replace("</scenario>", &format!("{second}\n</scenario>")),
    )
    .unwrap();
    (dir, entry)
}

pub(crate) fn copy(from: &Path, to: &Path, sdk: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        if matches!(
            entry.file_name().to_str(),
            Some("target" | ".phoxal" | ".git" | ".DS_Store")
        ) {
            continue;
        }
        assert!(!entry.file_type().unwrap().is_symlink());
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target, sdk);
        } else if entry.file_name() == "Cargo.toml" {
            let mut manifest = std::fs::read_to_string(entry.path())
                .unwrap()
                .parse::<toml_edit::DocumentMut>()
                .unwrap();
            for group in ["dependencies", "build-dependencies"] {
                if manifest
                    .get(group)
                    .and_then(|table| table.get("phoxal"))
                    .is_some()
                {
                    manifest[group]["phoxal"]["path"] = toml_edit::value(sdk.to_str().unwrap());
                }
            }
            std::fs::write(target, manifest.to_string()).unwrap();
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Copy authored fixtures with their relative dependency paths intact.
pub(crate) fn copy_repository_paths(destination: &Path, paths: &[&str]) {
    let sdk = crate::bindings::sdk_directory().unwrap();
    for path in paths {
        copy(&crate::test_data::path(path), &destination.join(path), &sdk);
    }
}

pub(crate) fn copy_rover(destination: &Path) -> PathBuf {
    const ROVER: &str = "examples/robotics/controlled-rover";
    copy_repository_paths(destination, &[ROVER]);
    destination.join(ROVER)
}

pub(crate) fn fixture() -> (tempfile::TempDir, Arc<Prepared>) {
    let folder = tempfile::tempdir().unwrap();
    let entry = copy_rover(folder.path()).join("scene.xml");
    let capture = Prepared::capture(&entry, &AtomicBool::new(false)).unwrap();
    (folder, capture)
}

pub(crate) fn switch_fixture() -> (tempfile::TempDir, Arc<Prepared>) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("scene.xml");
    std::fs::copy(
        crate::test_data::path(
            "examples/robotics/controlled-rover/interventions/button/component.xml",
        ),
        folder.path().join("component.xml"),
    )
    .unwrap();
    std::fs::write(&path, r#"<scene schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Switch review"><environment step_ns="2000000"/><include id="robot" ownership="owned" path="component.xml"/></scene>"#).unwrap();
    let capture = Prepared::capture(&path, &AtomicBool::new(false)).unwrap();
    (folder, capture)
}
