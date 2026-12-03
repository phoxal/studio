//! Project batch adapters for reusable Behavior occurrences and typed port connections.

use phoxal::model::identity::{InstanceId, ObjectId};
use phoxal_tooling::source::{
    Connection, Definition, Edit, Kind, PortExport, PortPath, PortReference, Reference,
    SourceDocument,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct AttachBehavior {
    /// A stable new occurrence ID in the System.
    id: String,
    source: Source,
}

#[derive(Deserialize, JsonSchema, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Source {
    Local {
        /// A Behavior definition declared in the same Project, relative to project.xml.
        definition: PathBuf,
    },
    Library {
        /// An existing dependency alias from the Project's exact installed snapshot.
        alias: String,
    },
}

impl AttachBehavior {
    /// Build one source edit without importing packages or changing the Project's snapshot.
    pub(in crate::studio_session) fn into_edit(
        self,
        owner: &Path,
        document: &SourceDocument,
        local: impl FnOnce(&Path) -> Result<(PathBuf, Arc<SourceDocument>), String>,
        pinned: impl FnOnce(&InstanceId) -> Result<(PathBuf, Arc<SourceDocument>), String>,
    ) -> Result<Edit, String> {
        if document.kind() != Kind::System {
            return Err("Behaviors are attached to a System".into());
        }
        let id = unused_id(document, &self.id)?;
        let (path, behavior, source) = match self.source {
            Source::Local { definition } => {
                let (path, behavior) = local(&definition)?;
                let folder = owner.parent().ok_or("System has no package directory.")?;
                let reference = crate::assembly_ui::local_reference(folder, &path)?;
                (path, behavior, Reference::External(reference))
            }
            Source::Library { alias } => {
                let alias = InstanceId::new(alias).map_err(|error| error.to_string())?;
                let (path, behavior) = pinned(&alias)?;
                (path, behavior, Reference::Library(alias))
            }
        };
        validate_package(&path, &behavior)?;
        Ok(Edit::AddBehavior { id, source })
    }
}

#[derive(Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct ConnectPorts {
    /// A stable new connection ID in the System.
    id: String,
    /// Output occurrence and Rust port path, such as motion.left.velocity.
    from: String,
    /// Input occurrence and Rust port path, such as left.motor.velocity.
    to: String,
}

impl ConnectPorts {
    /// Author a manual connection for the shared Rust contract checker.
    pub(in crate::studio_session) fn into_edit(
        self,
        document: &SourceDocument,
    ) -> Result<Edit, String> {
        if document.kind() != Kind::System {
            return Err(
                "Connections between Behaviors, Controllers and Components belong to a System"
                    .into(),
            );
        }
        let id = unused_id(document, &self.id)?;
        let from = PortReference::parse(self.from.trim())
            .ok_or("Enter an output as an occurrence ID followed by its Rust port path.")?;
        let to = PortReference::parse(self.to.trim())
            .ok_or("Enter an input as an occurrence ID followed by its Rust port path.")?;
        Ok(Edit::SetConnection(Connection {
            id,
            from,
            to,
            confirmation: None,
        }))
    }
}

#[derive(Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::studio_session) struct ExportControllerPort {
    /// Public Controller path, such as drive or feedback.encoders.
    port: String,
    /// Existing System endpoint, such as motion.drive.
    target: String,
}

impl ExportControllerPort {
    pub(in crate::studio_session) fn into_edit(self) -> Result<Edit, String> {
        let port = PortPath::new(self.port.trim()).ok_or("Enter a public Rust port path.")?;
        let target = PortReference::parse(self.target.trim())
            .ok_or("Enter a target occurrence followed by its Rust port path.")?;
        Ok(Edit::AddControllerExport(PortExport { port, target }))
    }
}

fn unused_id(document: &SourceDocument, value: &str) -> Result<ObjectId, String> {
    let id = ObjectId::new(value).map_err(|error| error.to_string())?;
    if document.object_element(id.as_str()).is_some() {
        return Err(format!("{id} is already in use"));
    }
    Ok(id)
}

fn validate_package(path: &Path, behavior: &SourceDocument) -> Result<(), String> {
    if !matches!(
        behavior.definition(),
        Definition::Behavior { entry: Some(_) }
    ) {
        return Err("Choose a Behavior definition with a Rust entry.".into());
    }
    if let Some(issue) = behavior.issues().first() {
        return Err(format!("{}:{}", path.display(), issue.diagnostic));
    }
    let manifest = path.with_file_name("Cargo.toml");
    let resolved = manifest
        .canonicalize()
        .map_err(|error| format!("{}: {error}", manifest.display()))?;
    let folder = path.parent().ok_or("Behavior has no package directory.")?;
    if !resolved.is_file() || !resolved.starts_with(folder) {
        return Err("Behavior Cargo manifest escaped its owning package.".into());
    }
    if crate::powered::build::read_manifest(&resolved)?
        .get("package")
        .is_none()
    {
        return Err("The Behavior needs a Cargo.toml with a [package] table.".into());
    }
    Ok(())
}
