//! Test package for the multi-host isolation and configuration fixtures.
use super::*;
pub(super) fn attach(editor: &mut Editor, form: &mut Form) {
    let directory = form.source.parent().unwrap().join(DRIVER_DIRECTORY);
    for (name, source) in files(&format!("phoxal-driver-{}", uuid::Uuid::new_v4().simple())) {
        let file = directory.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, source).unwrap();
    }
    editor
        .apply(&[Edit::SetDriver(Some(form.driver.clone()))])
        .unwrap();
    editor.save().unwrap();
    form.document = editor.document().unwrap();
}
fn files(package: &str) -> [(&'static str, String); 6] {
    let sdk = format!("={}", phoxal::VERSION);
    let mut manifest = package_manifest(package);
    manifest.push_str(&format!(
            "\n[workspace]\nmembers = [\"hardware\", \"simulation\"]\nresolver = \"3\"\n\n\
             [workspace.dependencies]\nphoxal = {{ version = {sdk:?}, default-features = false }}\n\n\
             [dependencies]\nphoxal.workspace = true\n"
        ));
    let member = |kind: &str| {
        let mut manifest = package_manifest(&format!("{package}-{kind}"));
        manifest.push_str(&format!(
                "\n[dependencies]\nphoxal.workspace = true\ndriver_api = {{ package = {package:?}, path = \"..\" }}\n"
            ));
        manifest
    };
    let api = include_str!("heartbeat_api.rs");
    let simulation = include_str!("heartbeat.rs");
    [
        ("Cargo.toml", manifest),
        ("src/lib.rs", api.into()),
        ("hardware/Cargo.toml", member("hardware")),
        (
            "hardware/src/lib.rs",
            "#![no_std]\n\npub use driver_api as api;\n".into(),
        ),
        ("simulation/Cargo.toml", member("simulation")),
        ("simulation/src/lib.rs", simulation.into()),
    ]
}

fn package_manifest(package: &str) -> String {
    format!(
        "[package]\nname = {package:?}\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n"
    )
}
