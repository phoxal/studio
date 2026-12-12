//! The initial Rust package shared by native and command-line Scenario authoring.

use phoxal::model::identity::{DefinitionUid, ObjectId};
use phoxal_tooling::source::TestProgram;
use std::path::{Path, PathBuf};

const STARTER: &str = r#"#![no_std]

use phoxal::prelude::*;

#[phoxal::scenario]
async fn test(ctx: ScenarioContext) -> Result<(), Error> {
    ctx.unfinished("Replace this call with a check of the simulated world.")
}
"#;

pub struct ScenarioProgramPackage {
    directory: PathBuf,
    test: TestProgram,
    manifest: String,
    readme: String,
}

impl ScenarioProgramPackage {
    pub const DEFAULT_DEADLINE_NS: u64 = 5_000_000_000;

    pub fn manifest_path(id: &ObjectId) -> String {
        format!("scenarios/{id}/Cargo.toml")
    }

    pub fn new(id: ObjectId, timeout_ns: u64, uid: &DefinitionUid) -> Self {
        let mut manifest = toml_edit::DocumentMut::new();
        manifest["package"] = toml_edit::Item::Table(toml_edit::Table::new());
        manifest["dependencies"] = toml_edit::Item::Table(toml_edit::Table::new());
        manifest["package"]["name"] = toml_edit::value(format!("phoxal-scenario-{}", uid.token()));
        manifest["package"]["version"] = toml_edit::value("0.0.0");
        manifest["package"]["edition"] = toml_edit::value("2024");
        manifest["package"]["publish"] = toml_edit::value(false);
        manifest["dependencies"]["phoxal"]["version"] =
            toml_edit::value(format!("={}", phoxal::VERSION));
        manifest["dependencies"]["phoxal"]["default-features"] = toml_edit::value(false);
        let seconds = timeout_ns as f64 / 1e9;
        let readme = format!(
            "# Scenario {id}\n\n\
             Edit `src/lib.rs` to replace the unfinished result with checks.\n\
             The test has {seconds} logical seconds to finish.\n\
             From the folder containing `scenario.xml`, run `phoxal-studio test scenario.xml --report result.json`.\n\n\
             Use `world::body(&[\"subject\", \"chassis\"], \"deck\")?` to look up a Solid by its occurrence path and ID.\n\
             Use your Scenario's actual occurrence and Solid IDs.\n\
             Read its initial and final poses with `ctx.body(solid).await?`, then use `ctx.check` to report an assertion.\n\
             For example, use `ctx.check_range(\"Deck height\", Displacement::meters(pose.position_m[2]), Displacement::meters(0.1)..=Displacement::meters(0.5))?;` followed by `Ok(())`.\n\n\
             To command or observe the System, declare ports with `#[phoxal::ports]` and set `#[phoxal::scenario(ports = Ports)]`.\n\
             Run `phoxal-studio system ports` from the Project directory and choose a public address in `controller_ports`.\n\
             Use the port's `payload_rust` package and type in your Rust program.\n\
             For a Library package, declare `git = \"https://github.com/phoxal/library.git\"` so Studio resolves it from the exact Project pin.\n\
             For a Project-owned Rust package, use an ordinary relative Cargo path to the parent directory of `local_manifest`.\n\
             Add dependencies under `[dependencies]` in the test package's `Cargo.toml`.\n\
             See `phoxal-studio project edit-schema --grouped` for `export_controller_port` and `connect_scenario_port`.\n"
        );
        Self {
            directory: Path::new("scenarios").join(id.as_str()),
            test: TestProgram {
                manifest: Self::manifest_path(&id),
                id,
                timeout_ns,
            },
            manifest: manifest.to_string(),
            readme,
        }
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn test(&self) -> &TestProgram {
        &self.test
    }

    pub fn files(&self) -> [(&'static str, &str); 3] {
        [
            ("Cargo.toml", &self.manifest),
            ("src/lib.rs", STARTER),
            ("README.md", &self.readme),
        ]
    }
}
