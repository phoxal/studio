//! Create a Scenario with its Project System and a new local Scene.

mod program;
pub use program::ScenarioProgramPackage;

use crate::{catalog, save};
use phoxal_tooling::{
    format::{MAX_BYTES, xml::escape},
    model::identity::{DefinitionUid, InstanceId},
    project::{MANIFEST, Project},
    resolution::{self, ResolvedRoot},
    source::{
        Definition, Edit, Environment, INITIAL_VERSION, Include, Kind, Placement, Reference,
        SCHEMA_VERSION, SceneReference, SourceDocument, SourceLink,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::ErrorKind,
    path::{Component, Path, PathBuf},
};

pub(super) const WORLD: &str = "world.scene.xml";

/// Save a new Scenario, its companion Scene and its Project declaration in one transaction.
pub fn create_owned_scenario(
    project: &mut Project,
    folder: &str,
    uid: DefinitionUid,
    scene_uid: DefinitionUid,
    name: &str,
    step_ns: u64,
    program: Option<&ScenarioProgramPackage>,
) -> Result<PathBuf, String> {
    let destination = reviewed_destination(project, folder)?;
    let name = name.trim();
    if name.is_empty() || name.chars().any(char::is_control) {
        return Err("Enter a Scenario name without control characters.".into());
    }
    let system_path = project.require_system()?.to_path_buf();
    let system = resolution::resolve(&system_path)?;
    let source = system.root();
    if source.kind() != Kind::System {
        return Err("The Project's root system.xml must contain a System.".into());
    }
    let system_uid = source
        .header()
        .uid
        .as_ref()
        .ok_or("The System needs a definition UID.")?;
    let system_revision = source.digest();
    require_fresh_uids(project, &system, &uid, &scene_uid)?;
    let (mut scenario, scene) = scenario_sources(name, uid, scene_uid, system_uid, step_ns)?;

    let mut files = BTreeMap::from([(destination.join(WORLD), scene.write().into_bytes())]);
    if let Some(program) = program {
        scenario = scenario
            .apply(&Edit::SetProgram(program.test().clone()))
            .map_err(|error| error.to_string())?;
        let package = destination.join(program.directory());
        files.extend(
            program
                .files()
                .into_iter()
                .map(|(name, contents)| (package.join(name), contents.as_bytes().to_vec())),
        );
    }
    files.insert(
        destination.join(Kind::Scenario.entry()),
        scenario.write().into_bytes(),
    );
    publish(project, &destination, &scenario, files, || {
        if !ordinary_file(&system_path)
            || resolution::read_source(&system_path)?.digest() != system_revision
        {
            return Err("The saved System changed. Reopen Create Scenario and try again.".into());
        }
        Ok(())
    })
}

pub(super) fn reviewed_destination(project: &Project, folder: &str) -> Result<PathBuf, String> {
    if !matches!(
        Path::new(folder).components().next(),
        Some(Component::Normal(part)) if part == folder
    ) || folder
        .chars()
        .any(|character| character.is_control() || character == '\\')
    {
        return Err("Enter one ordinary Scenario folder name.".into());
    }
    let manifest = &project.manifest;
    let owner = manifest.parent().ok_or("The Project has no directory.")?;
    if manifest.file_name().is_none_or(|file| file != MANIFEST) || !ordinary_file(manifest) {
        return Err("Choose a Project with an ordinary local project.xml file.".into());
    }
    if catalog::catalog_source(manifest) {
        return Err("Library Projects are read-only.".into());
    }
    if save::pending(owner) {
        return Err("Recover the unfinished Project save before creating a Scenario.".into());
    }
    if phoxal_tooling::project::revision(manifest)? != project.revision {
        return Err(
            "The Project manifest changed. Reopen the Project before creating a Scenario.".into(),
        );
    }
    let system = project.require_system()?;
    if system != owner.join(Kind::System.entry()) || !ordinary_file(system) {
        return Err("A Project Scenario requires its saved root system.xml.".into());
    }
    let scenarios = owner.join("scenarios");
    let directory = scenarios.join(folder);
    match scenarios.symlink_metadata() {
        Ok(metadata) if metadata.is_dir() && canonical(&scenarios) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        _ => return Err("Use an ordinary scenarios directory in the Project.".into()),
    }
    absent(&directory).map_err(|_| {
        format!(
            "{} already exists or cannot be reserved. Choose a new Scenario folder.",
            directory.display()
        )
    })?;
    Ok(directory)
}

pub(super) fn publish(
    project: &mut Project,
    directory: &Path,
    scenario: &SourceDocument,
    mut files: BTreeMap<PathBuf, Vec<u8>>,
    check: impl FnOnce() -> Result<(), String>,
) -> Result<PathBuf, String> {
    let folder = directory
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("Choose a Scenario folder.")?;
    if reviewed_destination(project, folder)? != directory {
        return Err("Save the Scenario inside its owning Project's scenarios folder.".into());
    }
    let manifest = &project.manifest;
    let owner = manifest.parent().expect("validated Project folder");
    let scenarios = directory.parent().expect("validated Scenario folder");
    let entry = directory.join(Kind::Scenario.entry());
    let before = resolution::read_text(manifest, MAX_BYTES)?;
    let entry_bytes = files
        .remove(&entry)
        .ok_or("The staged Scenario is missing.")?;
    if entry_bytes != scenario.source().as_bytes() || !files.contains_key(&directory.join(WORLD)) {
        return Err("The staged Scenario or companion Scene changed after review.".into());
    }
    let mut parents = BTreeSet::new();
    for path in files.keys() {
        let relative = path
            .strip_prefix(directory)
            .map_err(|_| "A staged file escapes the Scenario folder.")?;
        if relative.as_os_str().is_empty()
            || relative
                .components()
                .any(|part| !matches!(part, Component::Normal(_)))
        {
            return Err("A staged file escapes the Scenario folder.".into());
        }
        parents.extend(
            path.ancestors()
                .skip(1)
                .take_while(|parent| *parent != directory)
                .map(Path::to_path_buf),
        );
    }
    let mut created = Vec::new();
    let result = (|| -> Result<Project, String> {
        match scenarios.symlink_metadata() {
            Ok(metadata) if metadata.is_dir() && canonical(scenarios) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {
                save::reserve_directory(scenarios, &mut created)?;
            }
            _ => return Err("Use an ordinary scenarios directory in the Project.".into()),
        }
        save::reserve_directory(directory, &mut created)?;
        for parent in parents {
            save::reserve_directory(&parent, &mut created)?;
        }
        let (updated, after) = project.with_scenario(&before, &entry, scenario)?;
        let mut changes = files
            .into_iter()
            .map(|(path, after)| save::FileChange {
                path,
                before: None,
                after,
            })
            .collect::<Vec<_>>();
        changes.push(save::FileChange {
            path: entry.clone(),
            before: None,
            after: entry_bytes,
        });
        changes.push(save::FileChange {
            path: manifest.clone(),
            before: Some(before),
            after: after.into_bytes(),
        });
        save::transaction_checked(owner, &changes, || {
            if !ordinary_file(manifest) || !canonical(directory) {
                return Err(
                    "The Project paths changed. Reopen Create Scenario and try again.".into(),
                );
            }
            for change in changes.iter().filter(|change| change.path != *manifest) {
                let parent = change.path.parent().expect("checked staged file");
                if !canonical(parent) {
                    return Err(format!(
                        "{} changed during Scenario save.",
                        parent.display()
                    ));
                }
                absent(&change.path)?;
            }
            check()
        })?;
        Ok(updated)
    })();
    if result.is_err() && !save::pending(owner) {
        for path in created.iter().rev().filter(|path| canonical(path)) {
            let _ = fs::remove_dir(path);
        }
    }
    *project = result?;
    Ok(entry)
}

fn absent(path: &Path) -> Result<(), String> {
    match path.symlink_metadata() {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("{}: {error}", path.display())),
        Ok(_) => Err(format!("A source already exists at {}.", path.display())),
    }
}

fn canonical(path: &Path) -> bool {
    path.canonicalize()
        .is_ok_and(|resolved| resolved.as_os_str() == path.as_os_str())
}

fn ordinary_file(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|metadata| metadata.is_file())
        && canonical(path)
}

pub(super) fn require_fresh_uids(
    project: &Project,
    system: &ResolvedRoot,
    scenario_uid: &DefinitionUid,
    scene_uid: &DefinitionUid,
) -> Result<(), String> {
    let matches = |uid: &DefinitionUid| uid == scenario_uid || uid == scene_uid;
    let document_matches = |document: &SourceDocument| {
        document.header().uid.as_ref().is_some_and(matches)
            || matches!(document.definition(), Definition::Scenario(scenario)
                if scenario.template.as_ref().is_some_and(|link| matches(&link.uid)))
    };
    let duplicate = "The Scenario and Scene need distinct, fresh definition UIDs.";
    if scenario_uid == scene_uid
        || matches(&project.uid)
        || project
            .library
            .as_ref()
            .is_some_and(|library| library.definitions.values().any(matches))
        || system
            .definitions
            .values()
            .any(|source| document_matches(&source.document))
    {
        return Err(duplicate.into());
    }
    for path in &project.definitions {
        if !system.definitions.contains_key(path)
            && document_matches(resolution::read_source(path)?.as_ref())
        {
            return Err(duplicate.into());
        }
    }
    Ok(())
}

fn scenario_sources(
    name: &str,
    uid: DefinitionUid,
    scene_uid: DefinitionUid,
    system_uid: &DefinitionUid,
    step_ns: u64,
) -> Result<(SourceDocument, SourceDocument), String> {
    let scene = environment_document(name, &scene_uid, step_ns)?;
    let scenario = scenario_document(
        name,
        &uid,
        scene_uid,
        Include {
            id: InstanceId::new("subject").expect("valid Scenario subject ID"),
            reference: Reference::Owned(format!("../../{}", Kind::System.entry())),
            expected_uid: Some(system_uid.clone()),
            package_entry: None,
            label: None,
            pose: Default::default(),
            placement: Placement::Free,
            parameters: Default::default(),
        },
    )?;
    Ok((scenario, scene))
}

pub(super) fn seed(
    kind: Kind,
    uid: &DefinitionUid,
    name: &str,
) -> Result<SourceDocument, phoxal_tooling::format::Diagnostic> {
    let kind = kind.name();
    SourceDocument::parse(&format!(
        "<{kind} schema=\"{SCHEMA_VERSION}\" uid=\"{uid}\" version=\"{INITIAL_VERSION}\" name=\"{}\"/>\n",
        escape(name),
    ))
}

pub(super) fn environment_document(
    name: &str,
    uid: &DefinitionUid,
    step_ns: u64,
) -> Result<SourceDocument, String> {
    let scene = seed(Kind::Scene, uid, &format!("{name} world"))
        .and_then(|doc| {
            doc.apply(&Edit::SetEnvironment(Environment {
                step_ns,
                ..Environment::default()
            }))
        })
        .map_err(|error| error.to_string())?;
    if let Some(issue) = scene.issues().first() {
        return Err(issue.diagnostic.to_string());
    }
    Ok(scene)
}

pub(super) fn scenario_document(
    name: &str,
    uid: &DefinitionUid,
    scene_uid: DefinitionUid,
    subject: Include,
) -> Result<SourceDocument, String> {
    let scenario = seed(Kind::Scenario, uid, name)
        .and_then(|doc| {
            doc.apply(&Edit::SetTemplate(SourceLink {
                reference: SceneReference::Local(WORLD.into()),
                uid: scene_uid,
                step_ns: None,
            }))
        })
        .and_then(|doc| doc.apply(&Edit::AddInclude(subject)))
        .map_err(|error| error.to_string())?;
    if let Some(issue) = scenario.issues().first() {
        return Err(issue.diagnostic.to_string());
    }
    Ok(scenario)
}
