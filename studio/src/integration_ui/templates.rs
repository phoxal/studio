//! Starting points for the authored Driver workspace.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Starter {
    Blank,
    #[default]
    Heartbeat,
}
impl Starter {
    pub(super) fn files(self, package: &str) -> [(&'static str, String); 6] {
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
        let api = match self {
            Self::Blank => "#![no_std]\n",
            Self::Heartbeat => include_str!("templates/heartbeat_api.rs"),
        };
        let simulation = match self {
            Self::Blank => include_str!("templates/blank.rs"),
            Self::Heartbeat => include_str!("templates/heartbeat.rs"),
        };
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
}

fn package_manifest(package: &str) -> String {
    format!(
        "[package]\nname = {package:?}\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n"
    )
}
