//! CLI operations over a saved Project and its declared definitions.
mod mounts;
mod ports;

use clap::{Subcommand, ValueEnum};
use phoxal::model::identity::DefinitionUid;
use phoxal_tooling::{
    library::Release,
    project::{LibraryPin, MANIFEST, Project},
    source::{Environment, Kind, Procurement, SourceDocument},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    io::Write as _,
    path::{Path, PathBuf},
};

use super::{DEFAULT_LIBRARY_REPOSITORY, driver_scope, library, validate_source};
use crate::resolution;

#[derive(Subcommand)]
pub(super) enum ProjectCommand {
    /// Create and save a blank Project with its own System.
    #[cfg(unix)]
    Create {
        /// Display name for the Project and its System.
        #[arg(long)]
        name: String,
        /// New Project directory with an existing parent.
        #[arg(long)]
        destination: PathBuf,
    },
    /// Validate or apply an atomic edit batch to owned Project definitions.
    #[cfg(unix)]
    #[command(
        after_help = "Use project edit-schema --grouped for CAD, Solid physics, Component placement, attachments, Host selection, ports, and Scenario edits. Grouped inputs support up to 128 edits across 32 owned definitions, a 1 MiB file, and a 256 KiB parsed batch. Use system inspect to discover saved Solid and Mount endpoints before connecting them. Run project revisions --definition <PATH>, repeating --definition for each target. Use --dry-run to review the candidate revisions before applying."
    )]
    Apply {
        /// Project directory, subdirectory, or project.xml.
        #[arg(long, default_value = ".")]
        project: PathBuf,
        /// Owned definition path relative to the Project, or absolute. Defaults to its System.
        #[arg(long)]
        definition: Option<PathBuf>,
        /// Current revision for a single-definition batch. Grouped batches supply revisions in JSON.
        #[arg(long)]
        if_revision: Option<String>,
        /// JSON edit batch. Use project edit-schema or project edit-schema --grouped.
        #[arg(long)]
        input: PathBuf,
        /// Validate and report the candidate revision without applying the edits.
        #[arg(long)]
        dry_run: bool,
    },
    /// Print the JSON Schema for a typed document-edit batch.
    #[cfg(unix)]
    EditSchema {
        /// Include CAD, assembly, software and Scenario operations with per-definition revisions.
        #[arg(long)]
        grouped: bool,
    },
    /// Read exact revision tokens for one or more owned definitions.
    #[cfg(unix)]
    Revisions {
        /// Project directory, subdirectory, or project.xml.
        #[arg(long, default_value = ".")]
        project: PathBuf,
        /// Declared Project-relative definition path. Repeat for each intended target.
        #[arg(long, required = true)]
        definition: Vec<PathBuf>,
    },
    /// Save the reviewed applied edits of a Project open in Studio.
    #[cfg(unix)]
    #[command(
        after_help = "Inspect the save definitions and save_revision in the output of project revisions or a live grouped project apply. This command saves the whole reviewed set through the active Studio session. Headless project apply saves its own changes immediately."
    )]
    Save {
        /// Project directory, subdirectory, or project.xml.
        #[arg(long, default_value = ".")]
        project: PathBuf,
        /// Exact save_revision for the active Studio Project.
        #[arg(long)]
        if_revision: String,
    },
    /// Create a Scenario and its local Scene for the Project's owned System.
    #[command(
        after_help = "Use --with-test to attach a starter Rust program and write an authoring guide beside its Cargo.toml. Edit the starter's checks before expecting a pass. To use existing code, attach its manifest with set_scenario_program. See project edit-schema --grouped for edits, system ports for typed endpoints, and test --help for execution."
    )]
    CreateScenario {
        /// Project directory or project.xml.
        #[arg(default_value = ".")]
        project: PathBuf,
        /// Display name for the new Scenario.
        #[arg(long)]
        name: String,
        /// Create and attach a Rust starter test with a five-second logical deadline.
        #[arg(long)]
        with_test: bool,
    },
    /// Create an editable Project from a System in an available Library snapshot.
    CreateFromSystem {
        /// Published System UID.
        uid: String,
        /// Exact Library tag, for example v1.0.0.
        #[arg(long)]
        tag: String,
        /// Full pinned Library Git commit.
        #[arg(long)]
        commit: String,
        /// Display name for the new Project.
        #[arg(long)]
        name: String,
        /// New Project folder. Missing parent folders are created.
        #[arg(long)]
        destination: PathBuf,
    },
    /// Install and verify the exact Library snapshot pinned by the Project.
    Fetch {
        /// Project directory or project.xml.
        #[arg(default_value = ".")]
        project: PathBuf,
        /// Library Git repository URL or local path.
        #[arg(long, default_value = DEFAULT_LIBRARY_REPOSITORY)]
        repository: String,
    },
    /// Add one definition from an exact available Library release to a closed Project.
    #[cfg(unix)]
    #[command(
        after_help = "Use library search to find the available Library release. The command saves the Project dependency and returns its alias for later edits."
    )]
    Pin {
        /// Published Library definition UID, as reported by library search.
        uid: String,
        /// Exact Library tag, for example v1.0.0.
        #[arg(long)]
        tag: String,
        /// Full lowercase Git commit of the snapshot.
        #[arg(long)]
        commit: String,
        /// Project directory, subdirectory, or project.xml.
        #[arg(long, default_value = ".")]
        project: PathBuf,
    },
    /// Review an installed replacement Library snapshot.
    UpdateLibrary {
        /// Project directory or project.xml.
        #[arg(default_value = ".")]
        project: PathBuf,
        /// Exact installed Library tag, for example v1.1.0.
        #[arg(long)]
        tag: String,
        /// Full commit of the installed replacement snapshot.
        #[arg(long)]
        commit: String,
        /// Save the reviewed replacement to project.xml.
        #[arg(long)]
        apply: bool,
    },
    /// List the Project's startup entry, optional System and owned definitions as JSON.
    Inspect {
        /// Project directory or project.xml.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Validate the Project and all its declared definitions without executing code.
    Validate {
        /// Project directory or project.xml.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
}

#[derive(Subcommand)]
pub(super) enum ComponentCommand {
    /// Save a new blank Component in a closed Project.
    #[cfg(unix)]
    Create {
        /// Project directory, subdirectory, or project.xml.
        #[arg(long, default_value = ".")]
        project: PathBuf,
        /// Display name for the Component.
        #[arg(long)]
        name: String,
        /// Folder below components/. Defaults to the normalized Component name.
        #[arg(long)]
        folder: Option<String>,
    },
    /// Create an editable copy of a pinned Library Component in a closed Project.
    #[cfg(unix)]
    #[command(
        after_help = "Find a Component's alias with project inspect, or add an exact pin with project pin. The copy gets its own UID and records its Library origin. Composite members stay linked to the exact snapshot. Place the returned definition or deliberately replace an occurrence with a revision-checked Project edit."
    )]
    Copy {
        /// Project directory, subdirectory, or project.xml.
        #[arg(long, default_value = ".")]
        project: PathBuf,
        /// Component alias in this Project's exact Library snapshot.
        #[arg(long)]
        library_alias: String,
    },
    /// List the Components declared by the Project as JSON.
    List {
        /// Project directory, subdirectory, or project.xml.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
}

#[derive(Subcommand)]
pub(super) enum SystemCommand {
    /// List saved occurrences, attachment endpoints, and Host choices as JSON.
    #[command(
        after_help = "Use this during assembly, including while Components are disconnected. Use the mount or solid endpoint strings in attach_rigid_at_current_pose, and host_candidates in set_system_host. Use system validate to check whether the completed System is ready for later operations."
    )]
    Inspect {
        /// Project directory, subdirectory, or project.xml.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Validate the owned System and its source closure, then print a JSON summary.
    #[command(
        after_help = "For a System still being assembled, system inspect lists available attachment endpoints and Host choices."
    )]
    Validate {
        /// Project directory, subdirectory, or project.xml.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Derive the owned System's Component quantities, procurement and modeled materials.
    Bom {
        /// Project directory, subdirectory, or project.xml.
        #[arg(default_value = ".")]
        project: PathBuf,
        /// Output format for the derived bill of materials.
        #[arg(long, value_enum, default_value = "json")]
        format: BomFormat,
    },
    /// List the saved System's physical Component interfaces and the cables that use them.
    #[command(
        after_help = "Use the path values as from and to in a set_cable Project edit. Use remove_cable to disconnect an existing cable."
    )]
    Interfaces {
        /// Project directory, subdirectory, or project.xml.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Compile and list the saved System's Rust connection ports as JSON.
    #[command(
        after_help = "Use ports[].path for connect_ports. Prefix controller_ports[].path with the System occurrence for connect_scenario_port or studio run port, for example rover.drive. A port's payload_rust reports its declared Rust type and Cargo package when available. local_manifest identifies an exact local dependency."
    )]
    Ports {
        /// Project directory, project.xml, or the exact saved System XML.
        #[arg(default_value = ".")]
        project: PathBuf,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum BomFormat {
    Json,
    Csv,
}

#[cfg(unix)]
#[derive(Subcommand)]
pub(super) enum BehaviorCommand {
    /// Discover declared fields or inspect an occurrence's authored values and bindings.
    Settings {
        #[command(subcommand)]
        command: BehaviorSettingsCommand,
    },
}

#[cfg(unix)]
#[derive(Subcommand)]
pub(super) enum BehaviorSettingsCommand {
    /// Compile a saved Behavior's declaration in the managed builder and report its fields.
    #[command(
        after_help = "Use the definition path from library inspect or behavior settings inspect. The report lists each field's type, units, and default, if any. Pass its exact name to set_behavior_setting or bind_behavior_setting in a Project edit."
    )]
    Describe {
        /// Saved Behavior XML or its package directory.
        source: PathBuf,
    },
    /// Report authored values, bindings, and current measurements as JSON.
    #[command(
        after_help = "Use behavior settings describe with the reported definition path to discover the Behavior's declared fields and defaults."
    )]
    Inspect {
        /// ID of the Behavior occurrence in the Project's System.
        #[arg(long)]
        occurrence: String,
        /// Project directory, subdirectory, or project.xml.
        #[arg(long, default_value = ".")]
        project: PathBuf,
    },
}

#[cfg(unix)]
impl BehaviorCommand {
    pub(super) fn execute(self) -> Result<(), String> {
        match self {
            Self::Settings {
                command: BehaviorSettingsCommand::Describe { source },
            } => describe_behavior(&source),
            Self::Settings {
                command:
                    BehaviorSettingsCommand::Inspect {
                        occurrence,
                        project,
                    },
            } => {
                let project = Project::open(project)?;
                crate::studio_session::inspect_behavior_settings(
                    project.require_system()?,
                    occurrence,
                )
            }
        }
    }
}

#[cfg(unix)]
fn describe_behavior(source: &Path) -> Result<(), String> {
    use crate::powered::build::composition::{self, SettingShape};

    let root = resolution::resolve(&resolution::entry(source)?)?;
    if root.root().kind() != Kind::Behavior {
        return Err("Choose a saved Behavior definition to describe its settings.".into());
    }
    let cancel = super::terminal_cancellation()?;
    let checked =
        composition::check_with_inventory(&root, &cancel, Some(&super::report_check_progress))?
            .ok_or("The saved Behavior has no Rust declaration.")?;
    if !checked.output.success {
        return Err(checked.output.diagnostics());
    }
    let declarations = checked
        .inventory
        .ok_or("The managed check did not produce a Behavior declaration.")??;
    let fields = declarations
        .settings
        .into_values()
        .next()
        .ok_or("The checked declaration has no settings record.")?;
    let settings = fields
        .into_iter()
        .map(|field| {
            let default = field
                .default
                .as_deref()
                .map(serde_json::from_str::<Value>)
                .transpose()
                .map_err(|error| {
                    format!("Setting {} has invalid default JSON: {error}", field.name)
                })?;
            let required = default.is_none() && !matches!(&field.shape, SettingShape::Optional(_));
            Ok(json!({
                "name": field.name,
                "description": field.description,
                "type": field.shape,
                "required": required,
                "public": field.public,
                "default": default,
                "range": field.range,
            }))
        })
        .collect::<Result<Vec<_>, String>>()?;
    write_json(json!({
        "definition": definition_report(&root.entry, root.root()),
        "document_revision": revision_hex(root.root().digest().as_bytes()),
        "settings": settings,
    }))
}

impl ProjectCommand {
    pub(super) fn execute(self) -> Result<(), String> {
        match self {
            #[cfg(unix)]
            Self::Create { name, destination } => create_project(&destination, &name),
            #[cfg(unix)]
            Self::Apply {
                project,
                definition,
                if_revision,
                input,
                dry_run,
            } => apply(
                &project,
                definition.as_deref(),
                &input,
                if_revision,
                dry_run,
            ),
            #[cfg(unix)]
            Self::EditSchema { grouped } => crate::studio_session::edit_schema(grouped),
            #[cfg(unix)]
            Self::Revisions {
                project,
                definition,
            } => crate::studio_session::project_revisions(&Project::open(project)?, definition),
            #[cfg(unix)]
            Self::Save {
                project,
                if_revision,
            } => crate::studio_session::save_project(&Project::open(project)?, if_revision),
            Self::CreateScenario {
                project,
                name,
                with_test,
            } => create_scenario(&project, &name, with_test),
            Self::CreateFromSystem {
                uid,
                tag,
                commit,
                name,
                destination,
            } => create_from_system(&uid, &tag, &commit, &name, &destination),
            Self::Fetch {
                project,
                repository,
            } => fetch(&project, &repository),
            #[cfg(unix)]
            Self::Pin {
                uid,
                tag,
                commit,
                project,
            } => pin(&project, &uid, &tag, &commit),
            Self::UpdateLibrary {
                project,
                tag,
                commit,
                apply,
            } => update_library(&project, &tag, &commit, apply),
            Self::Inspect { project } => inspect(&project, false),
            Self::Validate { project } => inspect(&project, true),
        }
    }
}

#[cfg(unix)]
fn apply(
    project: &Path,
    definition: Option<&Path>,
    input: &Path,
    if_revision: Option<String>,
    dry_run: bool,
) -> Result<(), String> {
    let project = Project::open(project)?;
    let Some(if_revision) = if_revision else {
        if definition.is_some() {
            return Err("Use --if-revision with --definition. A grouped batch supplies each definition and revision in JSON.".into());
        }
        return crate::studio_session::apply_project(&project, input, dry_run);
    };
    let entry = if let Some(definition) = definition {
        let path = project.manifest.parent().unwrap().join(definition);
        let entry = path
            .canonicalize()
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if !project.definitions.contains(&entry) {
            return Err(format!(
                "{} is outside the Project's owned definition list.",
                path.display()
            ));
        }
        entry
    } else {
        project.require_system()?.to_owned()
    };
    crate::studio_session::edit(input, if_revision, Some(&entry), None, dry_run)
}

fn fresh_uid() -> Result<DefinitionUid, String> {
    DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes()).map_err(|error| error.to_string())
}

#[cfg(unix)]
fn create_project(destination: &Path, name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() || name.chars().any(char::is_control) {
        return Err("Enter a nonempty Project name without control characters.".into());
    }
    let directory_name = destination
        .file_name()
        .ok_or("Choose a new Project folder.")?;
    let parent = destination
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let parent = parent
        .canonicalize()
        .map_err(|error| format!("Cannot open Project parent {}: {error}", parent.display()))?;
    if phoxal_project::catalog_source(&parent) {
        return Err("Library sources are read-only. Choose a working folder.".into());
    }
    let directory = parent.join(directory_name);
    let uid = fresh_uid()?;
    std::fs::create_dir(&directory).map_err(|error| {
        format!(
            "Cannot reserve new Project folder {}: {error}",
            directory.display()
        )
    })?;
    let owner = phoxal_project::ownership::WriteLease::acquire(&directory)
        .map_err(|error| format!("Reserved new folder {}. {error}", directory.display()))?;
    let created = (|| {
        crate::studio_session::require_closed(owner.owner())?;
        let mut session =
            crate::documents::DocumentSession::create(&directory, Kind::System, uid, name)?;
        owner.verify_current()?;
        crate::project_seed::save(&mut session, Kind::System, name)?;
        let project = Project::open(directory.join(MANIFEST))?;
        Ok::<_, String>((project, session))
    })();
    if created.is_err() && owner.verify_current().is_ok() {
        // Only this operation's empty reserved directory can be removed.
        let _ = std::fs::remove_dir(&directory);
    }
    let (project, session) = created?;
    write_created_definition(&project, &session.entry, session.root())
}

#[cfg(unix)]
fn acquire_project_write(
    project: &mut Project,
) -> Result<phoxal_project::ownership::WriteLease, String> {
    let owner = project
        .manifest
        .parent()
        .ok_or("The Project has no directory.")?;
    let lease = crate::studio_session::acquire_saved_write(owner)?;
    *project = Project::open(&project.manifest)?;
    lease.verify_current()?;
    Ok(lease)
}

fn create_scenario(path: &Path, name: &str, with_test: bool) -> Result<(), String> {
    use phoxal::model::identity::ObjectId;
    use phoxal_project::ScenarioProgramPackage;

    let mut project = Project::open(path)?;
    #[cfg(unix)]
    let _lease = acquire_project_write(&mut project)?;
    let uid = fresh_uid()?;
    let starter = with_test.then(|| {
        ScenarioProgramPackage::new(
            ObjectId::new("test").expect("valid starter test ID"),
            ScenarioProgramPackage::DEFAULT_DEADLINE_NS,
            &uid,
        )
    });
    let scenario = phoxal_project::create_owned_scenario(
        &mut project,
        &crate::app::folder_name(name),
        uid,
        fresh_uid()?,
        name,
        Environment::DEFAULT_SCENE_STEP_NS,
        starter.as_ref(),
    )?;
    write_json(json!({
        "manifest": project.manifest,
        "scenario": scenario,
        "test": starter.map(|package| {
            let folder = scenario.parent().expect("The created Scenario has a folder.");
            let directory = folder.join(package.directory());
            json!({
                "manifest": folder.join(&package.test().manifest),
                "source": directory.join("src/lib.rs"),
                "guide": directory.join("README.md"),
            })
        }),
    }))
}

fn create_from_system(
    uid: &str,
    tag: &str,
    commit: &str,
    name: &str,
    destination: &Path,
) -> Result<(), String> {
    let pin = LibraryPin {
        uid: DefinitionUid::new(uid).map_err(|error| error.to_string())?,
        release: Release::new(tag, commit)?,
    };
    let destination = std::path::absolute(destination).map_err(|error| error.to_string())?;
    let published = phoxal_project::plan_project_from_system(
        &pin,
        &destination,
        fresh_uid()?,
        fresh_uid()?,
        name,
    )?
    .publish()?;
    let system = published.entry();
    write_json(json!({
        "manifest": system.with_file_name(MANIFEST),
        "system": system,
        "library": { "release": tag, "commit": commit, "uid": uid },
    }))
}

impl ComponentCommand {
    pub(super) fn execute(self) -> Result<(), String> {
        match self {
            #[cfg(unix)]
            Self::Create {
                project,
                name,
                folder,
            } => create_component(&project, &name, folder),
            #[cfg(unix)]
            Self::Copy {
                project,
                library_alias,
            } => copy_component(&project, &library_alias),
            Self::List { project } => {
                let project = Project::open(project)?;
                let mut components = Vec::new();
                for entry in &project.definitions {
                    let document = resolution::read_source(entry)?;
                    if document.kind() == Kind::Component {
                        components.push(definition_report(entry, &document));
                    }
                }
                write_json(json!({
                    "manifest": project.manifest,
                    "components": components,
                }))
            }
        }
    }
}

#[cfg(unix)]
fn create_component(path: &Path, name: &str, folder: Option<String>) -> Result<(), String> {
    let mut project = Project::open(path)?;
    let owner = acquire_project_write(&mut project)?;
    if crate::state::Recovery::load(&project.manifest)?.is_some() {
        return Err("Studio has a Project recovery draft. Resolve it in Studio before creating a Component.".into());
    }
    let folder = folder.unwrap_or_else(|| crate::app::folder_name(name));
    owner.verify_current()?;
    let entry = phoxal_project::create_owned_component(&mut project, &folder, fresh_uid()?, name)?;
    let document = resolution::read_source(&entry)?;
    write_created_definition(&project, &entry, &document)
}

#[cfg(unix)]
fn copy_component(path: &Path, alias: &str) -> Result<(), String> {
    use phoxal::model::identity::InstanceId;
    use phoxal_tooling::source::DefinitionOrigin;

    let alias = InstanceId::new(alias).map_err(|error| error.to_string())?;
    let mut project = Project::open(path)?;
    let lease = acquire_project_write(&mut project)?;
    if crate::state::Recovery::load(&project.manifest)?.is_some() {
        return Err(
            "Studio has a Project recovery draft. Resolve it in Studio before copying a Component."
                .into(),
        );
    }
    let pin = project.library_pin(&alias).ok_or_else(|| {
        format!("This Project has no Library alias {alias}. Use project inspect to list its pins.")
    })?;
    let selected = pin.project_source(lease.owner())?;
    let source = resolution::read_source(&selected)?;
    if source.kind() != Kind::Component {
        return Err(format!(
            "Library alias {alias} does not refer to a Component."
        ));
    }
    let origin = DefinitionOrigin {
        uid: pin.uid.clone(),
        version: source.header().version.clone(),
    };
    lease.verify_current()?;
    let entry = phoxal_project::copy_installed_component(
        &mut project,
        &pin,
        &selected,
        &origin,
        fresh_uid()?,
    )?;
    let copy = resolution::read_source(&entry)?;
    write_created_definition(&project, &entry, &copy)
}

#[cfg(unix)]
fn write_created_definition(
    project: &Project,
    entry: &Path,
    document: &SourceDocument,
) -> Result<(), String> {
    let owner = project
        .manifest
        .parent()
        .ok_or("The Project has no directory.")?;
    let definition = entry
        .strip_prefix(owner)
        .map_err(|error| error.to_string())?;
    let uid = document
        .header()
        .uid
        .as_ref()
        .ok_or("The new definition has no UID.")?;
    write_json(json!({
        "manifest": project.manifest,
        "project_uid": project.uid.to_string(),
        "entry": entry,
        "definition": definition,
        "uid": uid.to_string(),
        "document_revision": revision_hex(document.digest().as_bytes()),
    }))
}

fn revision_hex(revision: &[u8; 32]) -> String {
    revision.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl SystemCommand {
    pub(super) fn execute(self) -> Result<(), String> {
        if let Self::Ports { project } = &self
            && project.is_file()
            && project
                .extension()
                .is_some_and(|extension| extension == "xml")
            && project
                .file_name()
                .is_some_and(|name| name != "project.xml")
        {
            return ports::inspect(project);
        }
        let project = match &self {
            Self::Inspect { project }
            | Self::Validate { project }
            | Self::Bom { project, .. }
            | Self::Ports { project }
            | Self::Interfaces { project } => project,
        };
        let project = Project::open(project)?;
        let path = project.require_system()?;
        match self {
            Self::Bom { format, .. } => return system_bom(&project, path, format),
            Self::Ports { .. } => return ports::inspect(path),
            Self::Interfaces { .. } => {
                let root = crate::resolution::resolve(path)?;
                let crate::source::Definition::Assembly(system) = root.root().definition() else {
                    return Err("Open the Project System to list its interfaces.".into());
                };
                let wires = system.physical_wires();
                let ports = crate::resources::physical::Wiring::for_system(&root, &[], wires, None);
                let interfaces = ports.ports.iter().map(|(path,port)| json!({
                    "path": path.to_string(), "kind": port.kind().name(), "usb_role": port.usb_role(),
                    "available": port.available(), "cables": port.cables.iter().map(|id|id.as_str()).collect::<Vec<_>>()
                })).collect::<Vec<_>>();
                return write_json(json!({"source":"saved", "system":root.entry,
                    "document_revision":revision_hex(root.root().digest().as_bytes()),
                    "interfaces":interfaces,
                    "cables":wires.iter().map(|w|json!({"id":w.id.as_str(),"from":w.from.to_string(),"to":w.to.to_string()})).collect::<Vec<_>>()
                }));
            }

            Self::Inspect { .. } | Self::Validate { .. } => {}
        }
        let system = crate::resolution::resolve(path)?;
        system.require_valid()?;
        if system.root().kind() != Kind::System {
            return Err(format!(
                "{} must contain the Project System",
                path.display()
            ));
        }
        let validate = matches!(self, Self::Validate { .. });
        let graph = if validate {
            crate::powered::build::settings::validated_graph(&system)?
        } else {
            let cancel = super::terminal_cancellation()?;
            crate::assets::mount_frames::graph(&system, &cancel)?
        };
        let mut report = system_summary(&project, &system);
        if let crate::source::Definition::Assembly(definition) = system.root().definition() {
            report["self_collision"] = json!(definition.self_collision.as_str());
        }
        report["mounts"] = json!(mounts::accessible(&system, &graph, validate)?);
        if validate {
            report["valid"] = json!(true);
        } else {
            report["source"] = json!("saved");
            report["document_revision"] = json!(revision_hex(system.root().digest().as_bytes()));
            report["assembly_issues"] = json!(graph.issues);
            report["components"] = json!(component_occurrences(&system));
            report["solids"] = json!(mounts::solids(&graph));
        }
        write_json(report)
    }
}

fn system_summary(project: &Project, system: &resolution::ResolvedRoot) -> Value {
    let requires_host = system
        .occurrences
        .iter()
        .filter_map(|occurrence| {
            system.definitions[&occurrence.source]
                .document
                .definition()
                .integration()
        })
        .any(|integration| integration.driver.is_some() || integration.programs().next().is_some());
    let host = system.system_host(&[]).map(|origin| {
        json!({
            "component": driver_scope(&origin.scope),
            "computing": origin.capability.as_str(),
        })
    });
    let host_candidates = system
        .system_host_candidates(&[])
        .into_iter()
        .map(|(host, source)| {
            json!({
                "component": host.component.to_string(),
                "computing": host.computing.as_str(),
                "name": source.document.object_name(&host.computing),
            })
        })
        .collect::<Vec<_>>();
    json!({
        "manifest": project.manifest,
        "system": definition_report(&system.entry, system.root()),
        "requires_host": requires_host,
        "host": host,
        "host_candidates": host_candidates,
        "definition_count": system.definitions.len(),
        "occurrence_count": system.occurrences.len(),
    })
}

fn component_occurrences(system: &resolution::ResolvedRoot) -> Vec<Value> {
    system
        .occurrences
        .iter()
        .filter_map(|occurrence| {
            let definition = &system.definitions[&occurrence.source].document;
            (definition.kind() == Kind::Component).then(|| {
                json!({
                    "path": driver_scope(&occurrence.path.instances),
                    "name": occurrence.label.as_deref().unwrap_or(&definition.header().name),
                    "definition": definition_report(&occurrence.source, definition),
                })
            })
        })
        .collect()
}

fn system_bom(project: &Project, path: &Path, format: BomFormat) -> Result<(), String> {
    let root = resolution::resolve(path)?;
    let report = phoxal_tooling::bom::derive(&root)?;
    if matches!(format, BomFormat::Csv) {
        return write_bom_csv(&mut std::io::stdout().lock(), &report)
            .map_err(|error| error.to_string());
    }
    let items = report.items.iter().map(|item| {
        json!({
            "uid": item.definition.uid.as_str(),
            "version": item.definition.version.to_string(),
            "name": item.name,
            "origin": item.origin.as_ref().map(|origin| json!({
                "uid": origin.uid.as_str(),
                "version": origin.version.to_string(),
            })),
            "quantity": item.quantity(),
            "occurrences": item.occurrences.iter().map(driver_scope).collect::<Vec<_>>(),
            "procurement": match &item.procurement {
                Some(Procurement::Purchased { manufacturer, part_number, product_url }) => json!({
                    "kind": "purchased",
                    "manufacturer": manufacturer,
                    "part_number": part_number,
                    "product_url": product_url,
                }),
                Some(Procurement::Manufactured { material }) => json!({
                    "kind": "manufactured",
                    "material": material,
                }),
                None => json!({ "kind": "unspecified" }),
            },
            "modeled_material": item.uniform_material().map(|material| json!({
                "id": material.id.as_str(),
                "name": material.name,
            })),
            "modeled_materials": item.modeled_materials.iter().map(|material| json!({
                "id": material.id.as_str(),
                "name": material.name,
                "provenance": material.provenance,
            })).collect::<Vec<_>>(),
            "uses_default_material": item.uses_default_material,
        })
    }).collect::<Vec<_>>();
    write_json(json!({
        "manifest": project.manifest,
        "system": {
            "uid": report.system.uid.as_str(),
            "version": report.system.version.to_string(),
            "name": report.name,
        },
        "items": items,
    }))
}

fn write_bom_csv(
    output: &mut impl std::io::Write,
    report: &phoxal_tooling::bom::SystemBom,
) -> std::io::Result<()> {
    csv_row(
        output,
        &[
            "system_uid",
            "system_version",
            "uid",
            "version",
            "name",
            "quantity",
            "occurrences",
            "procurement",
            "manufacturer",
            "part_number",
            "product_url",
            "manufacturing_material",
            "modeled_materials",
            "uses_default_material",
        ],
    )?;
    for item in &report.items {
        let (kind, manufacturer, part_number, product_url, manufacturing_material) =
            match &item.procurement {
                Some(Procurement::Purchased {
                    manufacturer,
                    part_number,
                    product_url,
                }) => (
                    "purchased",
                    manufacturer.as_deref().unwrap_or_default(),
                    part_number.as_deref().unwrap_or_default(),
                    product_url.as_deref().unwrap_or_default(),
                    "",
                ),
                Some(Procurement::Manufactured { material }) => (
                    "manufactured",
                    "",
                    "",
                    "",
                    material.as_deref().unwrap_or_default(),
                ),
                None => ("unspecified", "", "", "", ""),
            };
        let occurrences = item
            .occurrences
            .iter()
            .map(driver_scope)
            .collect::<Vec<_>>()
            .join("\n");
        let modeled_materials = item
            .modeled_materials
            .iter()
            .map(|material| material.name.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        csv_row(
            output,
            &[
                report.system.uid.as_str(),
                &report.system.version.to_string(),
                item.definition.uid.as_str(),
                &item.definition.version.to_string(),
                &item.name,
                &item.quantity().to_string(),
                &occurrences,
                kind,
                manufacturer,
                part_number,
                product_url,
                manufacturing_material,
                &modeled_materials,
                if item.uses_default_material {
                    "true"
                } else {
                    "false"
                },
            ],
        )?;
    }
    output.flush()
}

fn csv_row(output: &mut impl std::io::Write, fields: &[&str]) -> std::io::Result<()> {
    for (index, field) in fields.iter().enumerate() {
        if index != 0 {
            output.write_all(b",")?;
        }
        write!(output, "\"{}\"", field.replace('"', "\"\""))?;
    }
    output.write_all(b"\r\n")
}

fn fetch(path: &Path, repository: &str) -> Result<(), String> {
    let project = Project::open(path)?;
    let installed = phoxal_project::fetch_project_library(&project, repository)?
        .map(|(release, source)| library::release_report(&release, &source));
    write_json(json!({
        "manifest": project.manifest,
        "dependencies": project.library.as_ref().map_or(0, |library| library.definitions.len()),
        "library": installed,
    }))
}

#[cfg(unix)]
fn pin(path: &Path, uid: &str, tag: &str, commit: &str) -> Result<(), String> {
    let pin = LibraryPin {
        uid: DefinitionUid::new(uid).map_err(|error| error.to_string())?,
        release: Release::new(tag, commit)?,
    };
    let mut project = Project::open(path)?;
    let owner = acquire_project_write(&mut project)?;
    if crate::state::Recovery::load(&project.manifest)?.is_some() {
        return Err("Studio has a Project recovery draft. Resolve it in Studio before adding a Library pin.".into());
    }
    let selected = pin.source()?;
    let before = project.revision;
    owner.verify_current()?;
    let alias = phoxal_project::ensure_library_pin(&mut project, &pin, &selected)?;
    write_json(json!({
        "manifest": project.manifest,
        "manifest_revision": revision_hex(project.revision.as_bytes()),
        "alias": alias.as_str(),
        "uid": pin.uid.as_str(),
        "release": pin.release.tag(),
        "commit": pin.release.commit(),
        "changed": project.revision != before,
    }))
}

fn update_library(path: &Path, tag: &str, commit: &str, apply: bool) -> Result<(), String> {
    let mut project = Project::open(path)?;
    #[cfg(unix)]
    let lease = apply
        .then(|| acquire_project_write(&mut project))
        .transpose()?;
    let release = Release::new(tag, commit)?;
    let validate = crate::powered::build::settings::validate_source;
    let update = phoxal_project::plan_library_update(&project, &release, validate)?;
    let previous = &update.previous;
    let next = &update.next;
    let dependencies = update
        .dependencies
        .iter()
        .map(|dependency| {
            json!({
                "id": dependency.alias.as_str(),
                "uid": dependency.uid.as_str(),
                "name": dependency.name,
                "previous_version": dependency.previous_version.as_ref().map(ToString::to_string),
                "next_version": dependency.next_version.to_string(),
            })
        })
        .collect::<Vec<_>>();
    let report = json!({
        "manifest": project.manifest,
        "previous": { "release": previous.tag(), "commit": previous.commit() },
        "next": { "release": next.tag(), "commit": next.commit() },
        "dependencies": dependencies,
        "applied": apply,
    });
    if apply {
        #[cfg(unix)]
        if let Some(lease) = &lease {
            lease.verify_current()?;
        }
        update.apply(&mut project, validate)?;
    }
    write_json(report)
}

fn inspect(path: &Path, validate: bool) -> Result<(), String> {
    let project = Project::open(path)?;
    if validate {
        project.validate_library()?;
    }
    let library = project.library.as_ref().map(|library| {
        let dependencies = library
            .definitions
            .iter()
            .map(|(id, uid)| json!({ "id": id.as_str(), "uid": uid.to_string() }))
            .collect::<Vec<_>>();
        json!({
            "release": library.release.tag(),
            "commit": library.release.commit(),
            "dependencies": dependencies,
        })
    });
    let mut definitions = Vec::new();
    let mut identities = BTreeSet::new();
    for entry in &project.definitions {
        let document = resolution::read_source(entry)?;
        let header = document.header();
        if validate {
            validate_source(entry)?;
            if let Some(uid) = &header.uid
                && !identities.insert((uid.clone(), header.version.clone()))
            {
                return Err(format!(
                    "{} duplicates Project definition {uid} version {}",
                    entry.display(),
                    header.version
                ));
            }
        }
        definitions.push(definition_report(entry, &document));
    }
    write_json(json!({
        "manifest": project.manifest,
        "uid": project.uid.to_string(),
        "name": project.name,
        "length_unit": project.length_unit.map(|unit| unit.as_str()),
        "entry": project.entry,
        "system": project.system,
        "definitions": definitions,
        "library": library,
    }))
}

fn definition_report(path: &Path, document: &SourceDocument) -> Value {
    let header = document.header();
    json!({
        "entry": path,
        "kind": document.kind().name(),
        "uid": header.uid.as_ref().map(ToString::to_string),
        "version": header.version.to_string(),
        "name": header.name,
        "origin": header.origin.as_ref().map(|origin| json!({
            "uid": origin.uid.to_string(),
            "version": origin.version.to_string(),
        })),
    })
}

fn write_json(report: Value) -> Result<(), String> {
    let mut output = std::io::stdout().lock();
    serde_json::to_writer(&mut output, &report).map_err(|error| error.to_string())?;
    writeln!(output).map_err(|error| error.to_string())
}
