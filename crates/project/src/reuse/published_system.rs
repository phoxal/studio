//! Prepare a new Project from a System in an exact Library snapshot.

use super::{CargoCopy, CopyIdentity, CopyPlan, DocumentSession, copied_uid};
use phoxal_tooling::{
    format::xml::escape,
    library::{Index, Release},
    model::identity::{DefinitionUid, InstanceId},
    project::{self, LibraryPin, Project},
    resolution::{self, MAX_DEFINITIONS, ResolvedRoot},
    source::{Definition, Kind, SCHEMA_VERSION, SourceDocument},
};
use std::{
    collections::BTreeMap,
    fmt::Write as _,
    path::{Path, PathBuf},
};

/// Plan an editable copy without writing files or changing the Library snapshot.
pub fn plan_project_from_system(
    pin: &LibraryPin,
    destination: &Path,
    project_uid: DefinitionUid,
    system_uid: DefinitionUid,
    name: &str,
) -> Result<CopyPlan, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().any(char::is_control) {
        return Err("Enter a Project name without control characters.".into());
    }
    if project_uid == system_uid || project_uid == pin.uid || system_uid == pin.uid {
        return Err("The new Project and System need distinct, fresh UIDs.".into());
    }
    let snapshot = pin.release.available_source()?;
    let index = Index::scan(&snapshot)?;
    let (version, entry) = index.by_uid(&pin.uid)?;
    if entry.kind != Kind::System {
        return Err("Choose a published System from the Library.".into());
    }
    let source = entry.path.clone();
    let mut session = DocumentSession::open(&source)?;
    let document = session.root();
    if document.kind() != Kind::System
        || document.header().uid.as_ref() != Some(&pin.uid)
        || &document.header().version != version
    {
        return Err("The Library System changed. Reopen the Library.".into());
    }
    let source_project = project::directory(&source)
        .map(Project::open)
        .transpose()?
        .filter(|project| project.system.as_deref() == Some(source.as_path()));
    if source_project
        .as_ref()
        .is_some_and(|project| project.uid == project_uid || project.uid == system_uid)
    {
        return Err("The new Project and System need distinct, fresh UIDs.".into());
    }
    let project = PublishedSystem {
        uid: project_uid,
        name: name.into(),
        release: pin.release.clone(),
        snapshot,
        owner: source
            .parent()
            .ok_or("System has no package directory.")?
            .into(),
        index,
        aliases: BTreeMap::new(),
        source_project,
    };
    session.copy_plan(
        &source,
        destination,
        CopyIdentity::PublishedSystem {
            uid: system_uid,
            project: Box::new(project),
        },
        Vec::new(),
        None,
        None,
    )
}

pub(super) struct PublishedSystem {
    uid: DefinitionUid,
    name: String,
    release: Release,
    pub(super) snapshot: PathBuf,
    owner: PathBuf,
    index: Index,
    aliases: BTreeMap<DefinitionUid, InstanceId>,
    source_project: Option<Project>,
}

impl PublishedSystem {
    pub(super) fn require_cargo_source(&self, source: &Path) -> Result<(), String> {
        if source.starts_with(&self.snapshot) {
            Ok(())
        } else {
            Err(format!(
                "Cargo path {} is outside the installed Library snapshot. Use a dependency from this release.",
                source.display()
            ))
        }
    }

    pub(super) fn cargo_dependency(
        &self,
        source: PathBuf,
        destination: &Path,
    ) -> Result<(PathBuf, CargoCopy), String> {
        let binding = self.relative_owned(&source)?;
        let identity = copied_uid(&self.uid, &self.uid, binding);
        Ok((
            destination.join(binding),
            CargoCopy {
                source,
                owner: self.owner.clone(),
                new_owner: destination.to_path_buf(),
                identity,
            },
        ))
    }

    pub(super) fn bundled_snapshot(&self, destination: &Path) -> PathBuf {
        self.release
            .directory(&destination.join(phoxal_tooling::library::BUNDLED_CACHE))
            .join("source")
    }

    pub(super) fn owns(&self, path: &Path) -> bool {
        path.starts_with(&self.owner)
            && (self.source_project.is_none() || project::directory(path) == Some(&self.owner))
    }

    pub(super) fn declares(&self, path: &Path) -> bool {
        self.source_project
            .as_ref()
            .is_some_and(|project| project.definitions.iter().any(|source| source == path))
    }

    pub(super) fn relative_owned<'a>(&self, path: &'a Path) -> Result<&'a str, String> {
        if !self.owns(path) {
            return Err(format!(
                "{} must belong to the System package.",
                path.display()
            ));
        }
        package_relative(&self.owner, path)
    }

    pub(super) fn scenarios(&self, root: &mut ResolvedRoot) -> Result<Vec<PathBuf>, String> {
        let Some(project) = &self.source_project else {
            return Ok(Vec::new());
        };
        if project::revision(&project.manifest)? != project.revision
            || root
                .project_manifests
                .insert(project.manifest.clone(), project.revision)
                .is_some_and(|revision| revision != project.revision)
        {
            return Err("The published Project changed. Reopen the Library.".into());
        }
        let mut paths = Vec::new();
        for path in &project.definitions {
            let document = resolution::read_source(path)?;
            let Definition::Scenario(scenario) = document.definition() else {
                continue;
            };
            let resolved = resolution::resolve(path)?;
            resolved.require_valid()?;
            if document.digest() != resolved.root().digest() {
                return Err(format!("{} changed during copy review.", path.display()));
            }
            let subject = scenario
                .participants
                .first()
                .ok_or_else(|| format!("{} has an invalid System subject.", path.display()))?;
            if !resolved.occurrences.iter().any(|occurrence| {
                occurrence.path.instances == [subject.id.clone()] && occurrence.source == root.entry
            }) {
                return Err(format!(
                    "{} does not place the selected published System as its subject.",
                    path.display()
                ));
            }
            merge_closure(root, resolved)?;
            paths.push(path.clone());
        }
        Ok(paths)
    }

    pub(super) fn dependency(
        &mut self,
        source: &Path,
        document: &SourceDocument,
    ) -> Result<InstanceId, String> {
        let header = document.header();
        let uid = header
            .uid
            .as_ref()
            .ok_or("Library dependency has no UID.")?;
        let (version, entry) = self.index.by_uid(uid)?;
        if entry.path != source || entry.kind != document.kind() || version != &header.version {
            return Err(format!(
                "{} is not the exact definition in Library {}.",
                source.display(),
                self.release.tag()
            ));
        }
        if let Some(alias) = self.aliases.get(uid) {
            return Ok(alias.clone());
        }
        let alias = InstanceId::new(format!("library-{}", uid.token()))
            .map_err(|error| error.to_string())?;
        self.aliases.insert(uid.clone(), alias.clone());
        Ok(alias)
    }

    pub(super) fn manifest(
        &self,
        destination: &Path,
        definitions: &BTreeMap<PathBuf, DefinitionUid>,
        entries: &[&Path],
    ) -> Result<String, String> {
        if definitions.values().any(|uid| uid == &self.uid) || self.aliases.contains_key(&self.uid)
        {
            return Err("The Project UID already belongs to a definition.".into());
        }
        if self.aliases.len() + entries.len() + 1 > MAX_DEFINITIONS {
            return Err("The copy exceeds the Project definition limit.".into());
        }
        let mut text = format!(
            "<project schema=\"{SCHEMA_VERSION}\" uid=\"{}\" name=\"{}\" entry=\"system.xml\"",
            self.uid,
            escape(&self.name),
        );
        if let Some(unit) = self
            .source_project
            .as_ref()
            .and_then(|project| project.length_unit)
        {
            write!(text, " length_unit=\"{}\"", unit.as_str()).unwrap();
        }
        text.push_str(">\n");
        for entry in entries {
            let path = package_relative(destination, entry)?;
            writeln!(text, "  <definition path=\"{}\"/>", escape(path)).unwrap();
        }
        writeln!(
            text,
            "  <library release=\"{}\" commit=\"{}\">",
            self.release.tag(),
            self.release.commit(),
        )
        .unwrap();
        for (uid, alias) in &self.aliases {
            writeln!(text, "    <dependency id=\"{alias}\" uid=\"{uid}\"/>").unwrap();
        }
        text.push_str("  </library>\n</project>\n");
        Ok(text)
    }
}

fn merge_closure(root: &mut ResolvedRoot, closure: ResolvedRoot) -> Result<(), String> {
    for (path, definition) in closure.definitions {
        if root
            .definitions
            .get(&path)
            .is_some_and(|existing| existing.document.digest() != definition.document.digest())
        {
            return Err(format!("{} changed during copy review.", path.display()));
        }
        root.definitions.entry(path).or_insert(definition);
    }
    if root.definitions.len() > MAX_DEFINITIONS {
        return Err("The copy exceeds the definition limit.".into());
    }
    for (path, revision) in closure.project_manifests {
        if root
            .project_manifests
            .insert(path.clone(), revision)
            .is_some_and(|existing| existing != revision)
        {
            return Err(format!("{} changed during copy review.", path.display()));
        }
    }
    for (owner, behavior) in closure.behavior_sources {
        if root
            .behavior_sources
            .get(&owner)
            .is_some_and(|existing| existing != &behavior)
        {
            return Err(format!("{} changed during copy review.", owner.0.display()));
        }
        root.behavior_sources.entry(owner).or_insert(behavior);
    }
    Ok(())
}

fn package_relative<'a>(package: &Path, path: &'a Path) -> Result<&'a str, String> {
    path.strip_prefix(package)
        .ok()
        .and_then(Path::to_str)
        .filter(|relative| !relative.is_empty() && !relative.chars().any(char::is_control))
        .ok_or_else(|| format!("{} must belong to the System package.", path.display()))
}
