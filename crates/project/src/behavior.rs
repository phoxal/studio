//! Shared templates for standalone, Project and System-created Behavior packages.
use phoxal_tooling::{
    format::xml::escape,
    model::identity::DefinitionUid,
    source::{INITIAL_VERSION, SCHEMA_VERSION, SourceDocument},
};
use std::path::{Path, PathBuf};

const STARTER: &str = r#"#![no_std]

use phoxal::prelude::*;

#[phoxal::ports]
pub struct Ports {}

#[derive(Initialize)]
pub struct Starter {
    pub ports: Ports,
}

#[phoxal::behavior(ports = Ports)]
impl Starter {
    #[phoxal::step(hz = 1)]
    fn update(&mut self) -> Result<(), Error> {
        Ok(())
    }
}
"#;

pub fn starter_behavior_definition(
    uid: &DefinitionUid,
    name: &str,
) -> Result<SourceDocument, String> {
    let definition = format!(
        "<behavior schema=\"{SCHEMA_VERSION}\" version=\"{INITIAL_VERSION}\" uid=\"{uid}\" name=\"{}\" entry=\"Starter\"/>\n",
        escape(name),
    );
    let document = SourceDocument::parse(&definition).map_err(|error| error.to_string())?;
    if let Some(issue) = document.issues().first() {
        return Err(issue.diagnostic.to_string());
    }
    Ok(document)
}

pub fn starter_behavior_rust_files(package: &Path, uid: &DefinitionUid) -> [(PathBuf, Vec<u8>); 2] {
    let manifest = crate::starter_rust_manifest(&format!("phoxal-behavior-{}", uid.token()));
    [
        (package.join("Cargo.toml"), manifest.into_bytes()),
        (package.join("src/lib.rs"), STARTER.as_bytes().to_vec()),
    ]
}
