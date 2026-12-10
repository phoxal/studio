//! Explicit owned-closure copies. Publication never overwrites an existing destination.
mod linked_component;
mod published_system;

use crate::catalog;
use crate::save;
use crate::session::DocumentSession;
use phoxal_tooling::library::Index;
use phoxal_tooling::model::identity::{DefinitionUid, InstanceId, SourceDigest};
use phoxal_tooling::project::{LibraryPin, MANIFEST, Project};
use phoxal_tooling::resolution::{self, ResolvedRoot};
use phoxal_tooling::source::{
    AnchorTarget, Definition, DefinitionOrigin, Edit, Endpoint, Include, Kind, Placement, Primary,
    Reference, SceneReference, SourceDocument, SourceLink,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use published_system::PublishedSystem;
pub use published_system::plan_project_from_system;

const GIT_METADATA: [(&str, &str); 2] = [
    (
        ".gitignore",
        "# Phoxal local caches and build outputs.\n.phoxal/\ntarget/\n.DS_Store\n",
    ),
    (
        ".gitattributes",
        "* text=auto\n*.xml text eol=lf\n*.rs text eol=lf\n*.glb binary\n",
    ),
];

enum CopyIdentity {
    Independent {
        uid: DefinitionUid,
        name: Option<String>,
    },
    ProjectScenarioScene {
        uid: DefinitionUid,
        name: String,
    },
    ScenarioSubject {
        uid: DefinitionUid,
        existing: bool,
        git: bool,
    },
    FirstSave {
        name: String,
        existing: bool,
        git: bool,
    },
    SimulationSnapshot,
    PublishedSystem {
        uid: DefinitionUid,
        project: Box<PublishedSystem>,
    },
}

const MAX_FILES: usize = 16384;
const MAX_BYTES: usize = 128 * 1024 * 1024;

/// A captured copy preview. No filesystem mutation or Cargo execution occurs during planning.
pub struct CopyPlan {
    destination: PathBuf,
    existing: bool,
    entry: PathBuf,
    definitions: usize,
    published_scenarios: Vec<String>,
    file_count: usize,
    byte_count: usize,
    /// Shared owned ancestors included to isolate the selected occurrence.
    copied_from: Vec<InstanceId>,
    external_references: Vec<PathBuf>,
    source_revisions: BTreeMap<PathBuf, SourceDigest>,
    inputs: BTreeMap<PathBuf, SourceDigest>,
    files: BTreeMap<PathBuf, Vec<u8>>,
    executable_files: BTreeSet<PathBuf>,
    retarget: Option<(PathBuf, InstanceId)>,
    project_manifest: Option<PathBuf>,
    scenario_project: Option<Project>,
}

/// Identity and initial simulation step for an independent Scenario package.
pub struct ScenarioPackage<'a> {
    pub name: &'a str,
    pub uid: DefinitionUid,
    pub scene_uid: DefinitionUid,
    pub step_ns: u64,
}

/// Reuse a declared editable copy, or import the bundled Component and register it in one save.
pub fn ensure_builtin_component(
    project: &mut Project,
    selected: &Path,
    expected: &DefinitionOrigin,
    copy_uid: DefinitionUid,
) -> Result<PathBuf, String> {
    import_definition(project, selected, expected, copy_uid, Kind::Component, None)
}

/// Reuse a declared editable copy, or import the bundled Behavior and register it in one save.
pub fn ensure_builtin_behavior(
    project: &mut Project,
    selected: &Path,
    expected: &DefinitionOrigin,
    copy_uid: DefinitionUid,
) -> Result<PathBuf, String> {
    import_definition(project, selected, expected, copy_uid, Kind::Behavior, None)
}

/// Register a new editable Component copy from an exact available Library release.
pub fn copy_installed_component(
    project: &mut Project,
    pin: &LibraryPin,
    selected: &Path,
    expected: &DefinitionOrigin,
    copy_uid: DefinitionUid,
) -> Result<PathBuf, String> {
    import_definition(
        project,
        selected,
        expected,
        copy_uid,
        Kind::Component,
        Some(pin),
    )
}

fn import_definition(
    project: &mut Project,
    selected: &Path,
    expected: &DefinitionOrigin,
    copy_uid: DefinitionUid,
    kind: Kind,
    pin: Option<&LibraryPin>,
) -> Result<PathBuf, String> {
    let folder = match kind {
        Kind::Component => "components",
        Kind::Behavior => "behaviors",
        _ => unreachable!("Library import supports Components and Behaviors"),
    };
    let kind_name = kind.label();
    let manifest = &project.manifest;
    let owner = manifest.parent().ok_or("The Project has no directory.")?;
    if manifest.file_name().is_none_or(|name| name != MANIFEST)
        || !manifest.symlink_metadata().is_ok_and(|file| file.is_file())
        || manifest.canonicalize().ok().as_ref() != Some(manifest)
    {
        return Err("Choose a Project with an ordinary local project.xml file.".into());
    }
    if catalog::catalog_source(manifest) {
        return Err("Library Projects are read-only.".into());
    }
    if save::pending(owner) {
        return Err(format!(
            "Recover the unfinished Project save before importing a {kind_name}."
        ));
    }
    let before = resolution::read_text(manifest, phoxal_tooling::format::MAX_BYTES)?;
    if SourceDigest::capture(before.as_bytes()) != project.revision {
        return Err("The Project manifest changed. Reopen the Library and try again.".into());
    }

    if !selected.symlink_metadata().is_ok_and(|file| file.is_file())
        || selected.canonicalize().ok().as_deref() != Some(selected)
    {
        return Err(format!(
            "Choose an ordinary {kind_name} source from the Library."
        ));
    }
    let installed = if let Some(pin) = pin {
        if project
            .library
            .as_ref()
            .is_some_and(|library| library.release != pin.release)
        {
            return Err(
                "Choose a Component from the exact Library snapshot this Project uses.".into(),
            );
        }
        let project_source = pin.release.project_source(owner)?;
        let snapshot = if selected.starts_with(&project_source) {
            project_source
        } else {
            pin.release.available_source()?
        };
        let index = Index::scan(&snapshot)?;
        if pin.uid != expected.uid || index.by_uid(&pin.uid)?.1.path != selected {
            return Err("The exact Library pin does not resolve to the selected Component.".into());
        }
        Some(index)
    } else {
        let builtin =
            catalog::builtin_library_directory().ok_or("The bundled Library is unavailable.")?;
        if !selected.starts_with(builtin.join(folder)) {
            return Err(format!(
                "Choose a {kind_name} source from the bundled Library."
            ));
        }
        None
    };
    let mut source = DocumentSession::open(selected)?;
    let original = source.root();
    if original.kind() != kind
        || original.header().uid.as_ref() != Some(&expected.uid)
        || original.header().version != expected.version
    {
        return Err(format!(
            "The selected {kind_name} changed. Reopen the Library and try again."
        ));
    }
    if let Some(issue) = original.issues().first() {
        return Err(format!("{}:{}", selected.display(), issue.diagnostic));
    }
    let mut copy_uid_exists = copy_uid == project.uid
        || installed
            .as_ref()
            .is_some_and(|index| index.by_uid(&copy_uid).is_ok())
        || project
            .library
            .as_ref()
            .is_some_and(|library| library.definitions.values().any(|uid| uid == &copy_uid));
    for entry in &project.definitions {
        let document = resolution::read_source(entry)?;
        if pin.is_none()
            && document.kind() == kind
            && document.header().origin.as_ref() == Some(expected)
        {
            return Ok(entry.clone());
        }
        copy_uid_exists |= document.header().uid.as_ref() == Some(&copy_uid);
    }
    if copy_uid_exists {
        return Err("The copy UID already belongs to a Project definition.".into());
    }

    let destination = owner.join(folder);
    let mut created = Vec::new();
    let mut acquired_journal = false;
    let imported: Result<_, String> = (|| {
        match destination.symlink_metadata() {
            Ok(metadata)
                if metadata.is_dir()
                    && destination.canonicalize().ok().as_ref() == Some(&destination) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {
                save::reserve_directory(&destination, &mut created)?;
            }
            _ => {
                return Err(format!(
                    "Choose a Project with an ordinary {folder} directory."
                ));
            }
        }
        let target = destination.join(copy_uid.token());
        let (mut plan, linked) = match pin.zip(installed.as_ref()) {
            Some((pin, index)) if source.root().is_composite_component() => {
                let (plan, linked) = linked_component::plan(
                    &mut source,
                    &target,
                    copy_uid,
                    project,
                    &before,
                    &pin.release,
                    index,
                )?;
                (plan, Some(linked))
            }
            _ => (source.plan_extract(selected, &target, copy_uid)?, None),
        };
        if pin.is_some() && linked.is_none() {
            let source_package = selected.parent().ok_or("The Component has no package.")?;
            if let Some(reference) = plan.external_references().first().or_else(|| {
                plan.inputs
                    .keys()
                    .find(|path| !path.starts_with(source_package))
            }) {
                return Err(format!(
                    "A Project copy needs a self-contained Component. The package refers to {}.",
                    reference.display(),
                ));
            }
            if plan.files.keys().any(|path| {
                path.strip_prefix(&plan.destination).is_ok_and(|relative| {
                    relative.iter().any(|part| {
                        [
                            ".phoxal",
                            ".phoxal-save-journal",
                            ".phoxal-copy-staging",
                            MANIFEST,
                        ]
                        .iter()
                        .any(|blocked| part == *blocked)
                    })
                })
            }) {
                return Err("Remove generated state and nested Project manifests from the published Component before copying it.".into());
            }
        }
        let definition = SourceDocument::parse(
            std::str::from_utf8(
                plan.files
                    .get(&plan.entry)
                    .ok_or_else(|| format!("The copy has no {kind_name} source."))?,
            )
            .map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?;
        if definition.header().origin.as_ref() != Some(expected) {
            return Err(format!(
                "The selected {kind_name} changed. Reopen the Library and try again."
            ));
        }

        save::reserve_directory(&plan.destination, &mut created)?;
        let parents = plan
            .files
            .keys()
            .flat_map(|path| {
                path.ancestors()
                    .skip(1)
                    .take_while(|parent| *parent != plan.destination)
            })
            .collect::<BTreeSet<_>>();
        // Path order reserves each parent before its descendants.
        for parent in parents {
            save::reserve_directory(parent, &mut created)?;
        }
        let (manifest_base, manifest_text) = linked
            .as_ref()
            .map_or((&*project, before.as_str()), |plan| {
                (&plan.project, plan.manifest.as_str())
            });
        let (updated, after) = match kind {
            Kind::Component => {
                manifest_base.with_component(manifest_text, &plan.entry, &definition)
            }
            Kind::Behavior => manifest_base.with_behavior(manifest_text, &plan.entry, &definition),
            _ => unreachable!("Library import supports Components and Behaviors"),
        }?;
        if updated.library != manifest_base.library {
            return Err("The Project Library changed. Reopen the Library and try again.".into());
        }
        let mut changes = std::mem::take(&mut plan.files)
            .into_iter()
            .map(|(path, after)| save::FileChange {
                path,
                before: None,
                after,
            })
            .collect::<Vec<_>>();
        changes.push(save::FileChange {
            path: manifest.clone(),
            before: Some(before),
            after: after.into_bytes(),
        });
        save::transaction_checked(owner, &changes, || {
            acquired_journal = true;
            if !manifest.symlink_metadata().is_ok_and(|file| file.is_file())
                || manifest.canonicalize().ok().as_ref() != Some(manifest)
            {
                return Err("The Project manifest path changed during the copy.".into());
            }
            for path in changes
                .iter()
                .filter(|change| change.before.is_none())
                .map(|change| &change.path)
            {
                let parent = path.parent().ok_or("A copied source has no directory.")?;
                if parent.canonicalize().ok().as_deref() != Some(parent) {
                    return Err(format!("Copy destination {} changed.", parent.display()));
                }
                match path.symlink_metadata() {
                    Err(error) if error.kind() == ErrorKind::NotFound => {}
                    Err(error) => return Err(format!("{}: {error}", path.display())),
                    Ok(_) => return Err(format!("Cannot save over {}.", path.display())),
                }
            }
            plan.validate_session(&mut source)?;
            plan.validate_inputs()?;
            if let Some(linked) = linked {
                linked.validate(&updated, &plan.entry, Arc::new(definition))?;
            }
            Ok(())
        })?;
        Ok((updated, plan.entry))
    })();
    if imported.is_err() && (!acquired_journal || !save::pending(owner)) {
        for directory in created
            .iter()
            .rev()
            .filter(|directory| directory.canonicalize().ok().as_ref() == Some(directory))
        {
            let _ = fs::remove_dir(directory);
        }
    }
    let (updated, entry) = imported?;
    *project = updated;
    Ok(entry)
}

pub(crate) fn relative(from: &Path, to: &Path) -> Result<String, String> {
    let a = from.components().collect::<Vec<_>>();
    let b = to.components().collect::<Vec<_>>();
    let common = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    if common == 0 {
        return Err("copy paths have no shared filesystem root".into());
    }
    let mut path = PathBuf::new();
    for _ in common..a.len() {
        path.push("..");
    }
    for part in &b[common..] {
        path.push(part.as_os_str());
    }
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| "copy paths must be UTF-8".into())
}

fn library_pin(
    source: &Path,
    alias: &InstanceId,
) -> Result<phoxal_tooling::project::LibraryPin, String> {
    use phoxal_tooling::project::{Project, directory};
    let owner = directory(source).ok_or_else(|| {
        format!(
            "The Project for {} must declare Library dependency {alias}.",
            source.display()
        )
    })?;
    Project::open(owner)?.library_pin(alias).ok_or_else(|| {
        format!(
            "Project {} has no Library dependency named {alias}.",
            owner.display()
        )
    })
}

fn include_source(source: &Path, reference: &Reference) -> Result<PathBuf, String> {
    match reference {
        Reference::Owned(path) | Reference::External(path) => source
            .parent()
            .unwrap()
            .join(path)
            .canonicalize()
            .map_err(|error| error.to_string()),
        Reference::Library(alias) => library_pin(source, alias)?.source(),
    }
}
fn destination(path: &Path, existing: bool, create_parent: bool) -> Result<PathBuf, String> {
    let parent = path.parent().ok_or("destination has no parent")?;
    let mut ancestor = parent;
    let mut canonical_parent = loop {
        match ancestor.canonicalize() {
            Ok(canonical) => break canonical,
            Err(error)
                if create_parent
                    && error.kind() == std::io::ErrorKind::NotFound
                    && ancestor
                        .symlink_metadata()
                        .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound) =>
            {
                ancestor = ancestor.parent().ok_or_else(|| error.to_string())?;
            }
            Err(error) => return Err(error.to_string()),
        }
    };
    let remainder = parent.strip_prefix(ancestor).expect("destination ancestor");
    if !canonical_parent.is_dir()
        || remainder
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
    {
        return Err("Choose a valid parent folder for the copy.".into());
    }
    canonical_parent.push(remainder);
    let name = path.file_name().ok_or("choose a package directory")?;
    let path = canonical_parent.join(name);
    if catalog::catalog_source(&path) {
        return Err("Library sources are read-only. Choose a working folder.".into());
    }
    if existing {
        if !path
            .symlink_metadata()
            .is_ok_and(|metadata| metadata.is_dir())
            || Kind::ALL
                .iter()
                .any(|kind| path.join(kind.entry()).symlink_metadata().is_ok())
        {
            return Err("Choose a real folder without an existing Phoxal definition.".into());
        }
    } else if path.symlink_metadata().is_ok() {
        return Err("This destination already exists. Choose a new folder.".into());
    }
    Ok(path)
}

fn copied_uid(root: &DefinitionUid, old: &DefinitionUid, binding: &str) -> DefinitionUid {
    let mut hash = Sha256::new();
    hash.update(b"phoxal-owned-copy-v1");
    hash.update(root.as_str());
    hash.update(old.as_str());
    hash.update(binding);
    let mut id = [0; 16];
    id.copy_from_slice(&hash.finalize()[..16]);
    id[0] |= 1;
    DefinitionUid::from_bytes(id).expect("nonzero derived copy identity")
}
struct Builder<'a> {
    first_save_buffers: Option<&'a BTreeMap<PathBuf, crate::RustBuffer>>,
    root: &'a ResolvedRoot,
    preserve_identity: bool,
    simulation_snapshot: bool,
    root_name: Option<String>,
    plan: CopyPlan,
    mapping: BTreeMap<PathBuf, PathBuf>,
    identities: BTreeMap<PathBuf, DefinitionUid>,
    children: BTreeMap<(PathBuf, InstanceId), PathBuf>,
    cargo: BTreeMap<PathBuf, CargoCopy>,
    pinned_cargo: BTreeSet<PathBuf>,
    published: Option<Box<PublishedSystem>>,
}
#[derive(Clone)]
struct CargoCopy {
    source: PathBuf,
    owner: PathBuf,
    new_owner: PathBuf,
    identity: DefinitionUid,
}
fn visit_path_dependencies(
    table: &mut dyn toml_edit::TableLike,
    visit: &mut impl FnMut(&mut toml_edit::Item, &str) -> Result<(), String>,
) -> Result<(), String> {
    use toml_edit::Item;

    fn visit_group(
        group: &mut dyn toml_edit::TableLike,
        visit: &mut impl FnMut(&mut Item, &str) -> Result<(), String>,
    ) -> Result<(), String> {
        for (_, dependency) in group.iter_mut() {
            if let Some(path) = dependency
                .get("path")
                .and_then(Item::as_str)
                .map(str::to_owned)
            {
                visit(dependency, &path)?;
            }
        }
        Ok(())
    }

    for key in [
        "dependencies",
        "dev-dependencies",
        "build-dependencies",
        "replace",
    ] {
        if let Some(group) = table.get_mut(key).and_then(Item::as_table_like_mut) {
            visit_group(group, visit)?;
        }
    }
    if let Some(targets) = table.get_mut("target").and_then(Item::as_table_like_mut) {
        for target in targets
            .iter_mut()
            .filter_map(|(_, item)| item.as_table_like_mut())
        {
            visit_path_dependencies(target, visit)?;
        }
    }
    if let Some(patches) = table.get_mut("patch").and_then(Item::as_table_like_mut) {
        for patch in patches
            .iter_mut()
            .filter_map(|(_, item)| item.as_table_like_mut())
        {
            visit_group(patch, visit)?;
        }
    }
    if let Some(workspace) = table.get_mut("workspace").and_then(Item::as_table_like_mut) {
        visit_path_dependencies(workspace, visit)?;
    }
    Ok(())
}

impl Builder<'_> {
    fn cargo_dependencies(&mut self, package: &Path, pinned: bool) -> Result<Vec<PathBuf>, String> {
        let bytes = self.input(&package.join("Cargo.toml"))?;
        let mut manifest = std::str::from_utf8(&bytes)
            .map_err(|error| error.to_string())?
            .parse::<toml_edit::DocumentMut>()
            .map_err(|error| error.to_string())?;
        let mut dependencies = Vec::new();
        visit_path_dependencies(manifest.as_table_mut(), &mut |_, path| {
            let source = package
                .join(path)
                .canonicalize()
                .map_err(|error| format!("{}: Cargo path {path}: {error}", package.display()))?;
            if pinned && let Some(project) = &self.published {
                project.require_cargo_source(&source)?;
                if Path::new(path).is_absolute()
                    || path.contains('\\')
                    || path.chars().any(char::is_control)
                {
                    return Err(format!(
                        "{}: use a relative Cargo dependency path within the pinned Library for {path}.",
                        package.display()
                    ));
                }
            }
            dependencies.push(source);
            Ok(())
        })?;
        Ok(dependencies)
    }

    fn add_cargo(&mut self, target: PathBuf, copy: CargoCopy) -> Result<(), String> {
        match self.cargo.entry(target) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(copy);
            }
            std::collections::btree_map::Entry::Occupied(entry) => {
                let previous = entry.get();
                if previous.source != copy.source || previous.identity != copy.identity {
                    return Err(format!(
                        "Cargo copies conflict at {}.",
                        entry.key().display()
                    ));
                }
            }
        }
        Ok(())
    }

    fn collect_published(&mut self, source: &Path) -> Result<PathBuf, String> {
        let project = self
            .published
            .as_ref()
            .ok_or("Missing published Project.")?;
        let relative = project.relative_owned(source)?;
        let target = self.plan.destination.join(relative);
        let original = self
            .root
            .definitions
            .get(source)
            .and_then(|definition| definition.document.header().uid.as_ref())
            .ok_or("Owned definition has no identity.")?;
        let uid = copied_uid(&self.identities[&self.plan.entry], original, relative);
        self.collect(source, target.clone(), uid, None)?;
        Ok(target)
    }

    fn published_child(source: &Path, kind: Kind, include: &Include) -> Result<PathBuf, String> {
        let path = include_source(source, &include.reference)?;
        if kind == Kind::Scene
            && matches!(include.reference, Reference::External(_))
            && let Some(owner) = phoxal_tooling::project::reference_directory(&path)
        {
            return Ok(Project::open(owner)?.require_system()?.to_path_buf());
        }
        Ok(path)
    }

    fn published_scene(source: &Path, link: &SourceLink) -> Result<PathBuf, String> {
        match &link.reference {
            SceneReference::Local(path) => {
                include_source(source, &Reference::External(path.clone()))
            }
            SceneReference::Library(alias) => library_pin(source, alias)?.source(),
        }
    }

    fn discover_cargo(&mut self) -> Result<(), String> {
        let mut visited = std::collections::BTreeSet::new();
        while let Some((target, copy)) = self
            .cargo
            .iter()
            .find(|(target, _)| !visited.contains(*target))
            .map(|(a, b)| (a.clone(), b.clone()))
        {
            if visited.len() >= 512 {
                return Err("copy exceeds 512 Cargo packages".into());
            }
            visited.insert(target);
            for source in self.cargo_dependencies(&copy.source, false)? {
                if let Some(project) = &self.published {
                    project.require_cargo_source(&source)?;
                    if !project.owns(&source) {
                        self.pinned_cargo.insert(source);
                    } else if !self.cargo.values().any(|copy| copy.source == source) {
                        let (target, dependency) =
                            project.cargo_dependency(source, &self.plan.destination)?;
                        self.add_cargo(target, dependency)?;
                    }
                } else if let Ok(relative) = source.strip_prefix(&copy.owner) {
                    let new = copy.new_owner.join(relative);
                    self.add_cargo(
                        new,
                        CargoCopy {
                            source,
                            ..copy.clone()
                        },
                    )?;
                } else {
                    self.plan.external_references.push(source);
                }
            }
        }
        let mut visited = BTreeSet::new();
        while let Some(package) = self.pinned_cargo.difference(&visited).next().cloned() {
            if self.cargo.len() + visited.len() >= 512 {
                return Err("copy exceeds 512 Cargo packages".into());
            }
            for source in self.cargo_dependencies(&package, true)? {
                self.pinned_cargo.insert(source);
            }
            visited.insert(package);
        }
        Ok(())
    }
    fn collect(
        &mut self,
        source: &Path,
        new_path: PathBuf,
        uid: DefinitionUid,
        selected: Option<&[InstanceId]>,
    ) -> Result<(), String> {
        if let Some(existing) = self.mapping.get(&new_path) {
            return if existing == source {
                Ok(())
            } else {
                Err(format!(
                    "Copy definitions collide at {}.",
                    new_path.display()
                ))
            };
        }
        let doc = &self
            .root
            .definitions
            .get(source)
            .ok_or("copy definition is unresolved")?
            .document;
        if !self.preserve_identity
            && self
                .root
                .definitions
                .values()
                .any(|d| d.document.header().uid.as_ref() == Some(&uid))
        {
            return Err("copy identity already exists; create a fresh identity".into());
        }
        if self.identities.values().any(|id| id == &uid) {
            return Err("copy identities collide".into());
        }
        self.mapping.insert(new_path.clone(), source.to_path_buf());
        self.identities.insert(new_path.clone(), uid.clone());
        let manifest = crate::rust_manifest(source, doc);
        if self.published.is_some()
            && let Definition::Scenario(scenario) = doc.definition()
        {
            if let Some(template) = &scenario.template {
                let scene = Self::published_scene(source, template)?;
                if self.published.as_ref().unwrap().owns(&scene) {
                    self.collect_published(&scene)?;
                } else {
                    self.plan.external_references.push(scene);
                }
            }
            for template in &scenario.spawn_templates {
                let path = include_source(source, &Reference::External(template.path.clone()))?;
                if !self.published.as_ref().unwrap().owns(&path) {
                    return Err(format!(
                        "{} uses a spawn template outside the published Project. Copy the passive Component into the Project before publishing it.",
                        source.display()
                    ));
                }
                self.collect_published(&path)?;
            }
        }
        if let Some(integration) = doc.definition().integration() {
            for program in &integration.behaviors {
                if let Some(project) = &self.published {
                    let behavior = self
                        .root
                        .behavior_sources
                        .get(&(source.to_path_buf(), program.id.clone()))
                        .ok_or("Behavior source is unresolved.")?;
                    if project.owns(behavior) {
                        self.collect_published(behavior)?;
                        continue;
                    }
                }
                let (manifest, _) = self.root.program_code(source, program)?;
                self.plan.external_references.push(manifest);
            }
        }
        if let Some(manifest) = manifest {
            let manifest = manifest
                .strip_prefix(source.parent().ok_or("Missing source directory")?)
                .map_err(|_| "Cargo manifest escapes its owning document")?
                .to_owned();
            if Path::new(&manifest)
                .components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
            {
                return Err(
                    "Move this Cargo manifest inside its source package before copying".into(),
                );
            }
            let original_manifest = source
                .parent()
                .unwrap()
                .join(&manifest)
                .canonicalize()
                .map_err(|error| {
                    format!("{}: {}: {error}", source.display(), manifest.display())
                })?;
            if let Some(project) = &self.published {
                project.require_cargo_source(&original_manifest)?;
            }
            if self.published.is_some()
                && doc.kind() == Kind::Scenario
                && original_manifest.parent() == self.root.entry.parent()
            {
                return Err(format!(
                    "{} needs a Scenario Cargo package below the published Project root.",
                    source.display()
                ));
            }
            let package = original_manifest.parent().unwrap().to_path_buf();
            if let Some(project) = &self.published {
                let (target, copy) = project.cargo_dependency(package, &self.plan.destination)?;
                self.add_cargo(target, copy)?;
            } else {
                self.add_cargo(
                    new_path
                        .parent()
                        .unwrap()
                        .join(&manifest)
                        .parent()
                        .unwrap()
                        .to_path_buf(),
                    CargoCopy {
                        source: package,
                        owner: source.parent().unwrap().to_path_buf(),
                        new_owner: new_path.parent().unwrap().to_path_buf(),
                        identity: uid.clone(),
                    },
                )?;
            }
        }
        for child in doc.definition().children() {
            if let Some(project) = &self.published {
                let path = Self::published_child(source, doc.kind(), child)?;
                let child_document = &self
                    .root
                    .definitions
                    .get(&path)
                    .ok_or_else(|| {
                        format!("{} is not a resolved occurrence source.", path.display())
                    })?
                    .document;
                let target = if path == self.root.entry {
                    self.plan.entry.clone()
                } else if child_document.kind() != Kind::System
                    && project.owns(&path)
                    && (matches!(child.reference, Reference::Owned(_)) || project.declares(&path))
                {
                    self.collect_published(&path)?
                } else {
                    self.plan.external_references.push(path);
                    continue;
                };
                self.children
                    .insert((new_path.clone(), child.id.clone()), target);
                continue;
            }
            match &child.reference {
                reference
                    if matches!(child.reference, Reference::Owned(_))
                        || selected.is_some_and(|route| route == [child.id.clone()]) =>
                {
                    // An approved Component creation can still be unsaved.
                    // The resolver has admitted its exact owned declaration
                    // even before there is a file to canonicalize.
                    let resolved_owned = matches!(reference, Reference::Owned(_))
                        .then(|| {
                            self.root.occurrences.iter().find_map(|occurrence| {
                                occurrence.declaration.as_ref().and_then(|(owner, id)| {
                                    (owner == source && id == &child.id)
                                        .then(|| occurrence.source.clone())
                                })
                            })
                        })
                        .flatten();
                    let path = match resolved_owned {
                        Some(path) => path,
                        None => include_source(source, reference)?,
                    };
                    let child_doc = &self
                        .root
                        .definitions
                        .get(&path)
                        .ok_or("owned copy dependency is unresolved")?
                        .document;
                    let original_uid = child_doc
                        .header()
                        .uid
                        .as_ref()
                        .ok_or("owned child has no identity")?;
                    let (child_uid, target) = if self.preserve_identity {
                        let package = self.root.entry.parent().unwrap();
                        let relative = path
                            .strip_prefix(package)
                            .map_err(|_| "Owned source escapes the untitled package")?;
                        (original_uid.clone(), self.plan.destination.join(relative))
                    } else {
                        let child_uid = copied_uid(&uid, original_uid, child.id.as_str());
                        let target = if doc.kind() == Kind::Scene
                            && child_doc.kind() == Kind::System
                            && selected.is_some_and(|route| route == [child.id.clone()])
                        {
                            new_path.with_file_name(Kind::System.entry())
                        } else {
                            new_path
                                .parent()
                                .unwrap()
                                .join(if child_doc.kind() == Kind::Component {
                                    "components"
                                } else {
                                    "systems"
                                })
                                .join(child_uid.token())
                                .join(child_doc.kind().entry())
                        };
                        (child_uid, target)
                    };
                    self.children
                        .insert((new_path.clone(), child.id.clone()), target.clone());
                    let route = selected
                        .filter(|route| route.first() == Some(&child.id))
                        .map(|route| &route[1..]);
                    self.collect(&path, target, child_uid, route)?;
                }
                reference => {
                    self.plan
                        .external_references
                        .push(include_source(source, reference)?);
                }
            }
        }
        Ok(())
    }
    fn input(&mut self, path: &Path) -> Result<Vec<u8>, String> {
        if fs::metadata(path).map_err(|e| e.to_string())?.len() > MAX_BYTES as u64 {
            return Err("copy input exceeds 128 MiB".into());
        }
        let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        self.plan
            .inputs
            .insert(path.to_path_buf(), SourceDigest::capture(&bytes));
        if let Some(buffer) = self
            .first_save_buffers
            .and_then(|files| files.get(path))
            .filter(|f| f.dirty())
        {
            if buffer.baseline.as_bytes() != bytes {
                return Err(format!(
                    "{} changed before first Save. Resolve the external edit and retry.",
                    path.display()
                ));
            }
            return Ok(buffer.text.as_bytes().to_owned());
        }
        Ok(bytes)
    }
    fn add(&mut self, path: PathBuf, bytes: Vec<u8>) -> Result<(), String> {
        if let Some(previous) = self.plan.files.get(&path) {
            return if previous == &bytes {
                Ok(())
            } else {
                Err("copy inputs collide at a destination path".into())
            };
        }
        if !path.starts_with(&self.plan.destination) {
            return Err("copied input escapes the destination package".into());
        }
        self.plan.byte_count = self
            .plan
            .byte_count
            .checked_add(bytes.len())
            .ok_or("copy size overflow")?;
        if self.plan.byte_count > MAX_BYTES || self.plan.files.len() >= MAX_FILES {
            return Err("copy exceeds 128 MiB or 16384 files".into());
        }
        self.plan.files.insert(path, bytes);
        Ok(())
    }
    fn cargo_tree(&mut self, from: &Path, to: &Path) -> Result<(), String> {
        for entry in fs::read_dir(from).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry.file_name();
            if [
                "target",
                ".git",
                ".idea",
                ".vscode",
                ".DS_Store",
                ".phoxal",
                ".phoxal-save-journal",
                ".phoxal-copy-staging",
            ]
            .iter()
            .any(|n| name == *n)
            {
                continue;
            }
            let source = entry.path();
            // Rewritten definition XML is emitted by the source copy, including a
            // Behavior definition alongside its Cargo manifest.
            if (self.root.definitions.contains_key(&source)
                && (self.published.is_some() || self.mapping.values().any(|path| path == &source)))
                || self
                    .published
                    .as_ref()
                    .is_some_and(|project| project.declares(&source))
            {
                continue;
            }
            if self.published.is_some() && name == MANIFEST {
                continue;
            }
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            if kind.is_symlink() {
                return Err(format!(
                    "{} is a symlink; use ordinary Cargo source before copying",
                    source.display()
                ));
            }
            let target = to.join(name);
            if kind.is_dir() {
                self.cargo_tree(&source, &target)?;
            } else if kind.is_file() {
                let mut bytes = self.input(&source)?;
                if entry.file_name() == "Cargo.toml" {
                    let mut manifest = std::str::from_utf8(&bytes)
                        .map_err(|e| e.to_string())?
                        .parse::<toml_edit::DocumentMut>()
                        .map_err(|e| e.to_string())?;
                    self.relocate_manifest(&mut manifest, from, to)?;
                    bytes = manifest.to_string().into_bytes();
                }
                self.add(target, bytes)?;
            } else {
                return Err("Cargo copy contains a non-ordinary filesystem entry".into());
            }
        }
        Ok(())
    }

    fn bundle_library(&mut self, from: &Path, to: &Path) -> Result<(), String> {
        for entry in fs::read_dir(from).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            let source = entry.path();
            let target = to.join(entry.file_name());
            let kind = entry.file_type().map_err(|error| error.to_string())?;
            if kind.is_dir() {
                self.bundle_library(&source, &target)?;
            } else if kind.is_file() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let metadata = entry.metadata().map_err(|error| error.to_string())?;
                    if metadata.permissions().mode() & 0o111 != 0 {
                        self.plan.executable_files.insert(target.clone());
                    }
                }
                let bytes = self.input(&source)?;
                self.add(target, bytes)?;
            } else {
                return Err(format!(
                    "{} is not an ordinary Library file.",
                    source.display()
                ));
            }
        }
        Ok(())
    }

    fn mapped_path(&mut self, from: &Path, to: &Path, value: &str) -> Result<PathBuf, String> {
        let original = from
            .join(value)
            .canonicalize()
            .map_err(|e| format!("Cargo path {value}: {e}"))?;
        let mapped = self
            .cargo
            .iter()
            .filter_map(|(new, old)| {
                original.strip_prefix(&old.source).ok().map(|suffix| {
                    (
                        (
                            new.components()
                                .zip(to.components())
                                .take_while(|(a, b)| a == b)
                                .count(),
                            old.source.components().count(),
                        ),
                        new.join(suffix),
                    )
                })
            })
            .max_by_key(|(depth, _)| *depth)
            .map(|(_, p)| p);
        if let Some(target) = mapped {
            Ok(target)
        } else if let Some(project) = &self.published {
            if self.pinned_cargo.contains(&original) {
                let relative = original
                    .strip_prefix(&project.snapshot)
                    .expect("validated Library Cargo source");
                Ok(project
                    .bundled_snapshot(&self.plan.destination)
                    .join(relative))
            } else {
                Err(format!(
                    "Cargo path {} is outside the copied packages.",
                    original.display()
                ))
            }
        } else {
            self.plan.external_references.push(original.clone());
            Ok(original)
        }
    }
    fn relocate_path(&mut self, from: &Path, to: &Path, value: &str) -> Result<String, String> {
        relative(to, &self.mapped_path(from, to, value)?)
    }
    fn relocate_manifest(
        &mut self,
        manifest: &mut toml_edit::DocumentMut,
        from: &Path,
        to: &Path,
    ) -> Result<(), String> {
        visit_path_dependencies(manifest.as_table_mut(), &mut |item, value| {
            let target = self.mapped_path(from, to, value)?;
            item["path"] = toml_edit::value(relative(to, &target)?);
            if let Some(identity) = self
                .cargo
                .iter()
                .filter(|(new, _)| target.starts_with(new))
                .max_by_key(|(new, _)| new.components().count())
                .map(|(_, copy)| copy.identity.clone())
            {
                let original = from.join(value).canonicalize().map_err(|e| e.to_string())?;
                let bytes = self.input(&original.join("Cargo.toml"))?;
                let dependency = std::str::from_utf8(&bytes)
                    .map_err(|e| e.to_string())?
                    .parse::<toml_edit::DocumentMut>()
                    .map_err(|e| e.to_string())?;
                let name = dependency
                    .get("package")
                    .and_then(|p| p.get("name"))
                    .and_then(toml_edit::Item::as_str)
                    .ok_or("owned path dependency needs an ordinary package name")?;
                item["package"] = toml_edit::value(format!("{name}-copy-{}", identity.token()));
            }
            Ok(())
        })?;
        if !self.preserve_identity
            && let Some(name) = manifest
                .get("package")
                .and_then(|p| p.get("name"))
                .and_then(toml_edit::Item::as_str)
                .map(str::to_owned)
        {
            // Package names must differ so Cargo can link original and copy together.
            // The Rust library target keeps its name so module_path!-based public API
            // identities and authored configuration/input references remain stable.
            if (manifest.get("lib").is_some() || from.join("src/lib.rs").is_file())
                && manifest
                    .get("lib")
                    .and_then(|lib| lib.get("name"))
                    .is_none()
            {
                manifest["lib"]["name"] = toml_edit::value(name.replace('-', "_"));
            }
            let identity = self
                .cargo
                .iter()
                .filter(|(new, _)| to.starts_with(new))
                .max_by_key(|(new, _)| new.components().count())
                .map(|(_, copy)| &copy.identity)
                .ok_or("copied Cargo package has no owning definition")?;
            manifest["package"]["name"] =
                toml_edit::value(format!("{name}-copy-{}", identity.token()));
        }
        // Ordinary package targets may intentionally use shared source outside the Cargo directory.
        for key in ["lib", "bin", "example", "test", "bench"] {
            if let Some(item) = manifest.get_mut(key) {
                let mut relocate = |table: &mut dyn toml_edit::TableLike| -> Result<(), String> {
                    if let Some(path) = table
                        .get("path")
                        .and_then(toml_edit::Item::as_str)
                        .map(str::to_owned)
                    {
                        table.insert(
                            "path",
                            toml_edit::value(self.relocate_path(from, to, &path)?),
                        );
                    }
                    Ok(())
                };
                if let Some(table) = item.as_table_like_mut() {
                    relocate(table)?;
                } else if let Some(tables) = item.as_array_of_tables_mut() {
                    for table in tables.iter_mut() {
                        relocate(table)?;
                    }
                }
            }
        }
        Ok(())
    }
    fn finish(mut self) -> Result<CopyPlan, String> {
        self.discover_cargo()?;
        if !self.pinned_cargo.is_empty() {
            let project = self.published.as_ref().unwrap();
            let snapshot = project.snapshot.clone();
            let destination = project.bundled_snapshot(&self.plan.destination);
            self.bundle_library(&snapshot, &destination)?;
        }
        for (target, source) in self.mapping.clone() {
            let original = &self.root.definitions[&source].document;
            let mut doc = if self.preserve_identity {
                original.as_ref().clone()
            } else if catalog::catalog_source(&source) {
                original
                    .customize(&self.identities[&target])
                    .map_err(|e| e.to_string())?
            } else {
                original
                    .reidentify(&self.identities[&target])
                    .map_err(|e| e.to_string())?
            };
            if target == self.plan.entry
                && let Some(name) = &self.root_name
            {
                doc = doc
                    .apply(&Edit::RenameRoot(name.clone()))
                    .map_err(|e| e.to_string())?;
            }
            for child in original.definition().children() {
                let mut include = child.clone();
                if let Some(new) = self.children.get(&(target.clone(), child.id.clone())) {
                    let path = relative(target.parent().unwrap(), new)?;
                    include.reference = if self.published.is_some()
                        && matches!(child.reference, Reference::External(_))
                    {
                        Reference::External(path)
                    } else {
                        Reference::Owned(path)
                    };
                    include.package_entry = None;
                    include.expected_uid = Some(self.identities[new].clone());
                } else if let Some(project) = self.published.as_mut() {
                    let old = Self::published_child(&source, original.kind(), child)?;
                    let dependency = &self
                        .root
                        .definitions
                        .get(&old)
                        .ok_or_else(|| format!("{} changed during copy review.", old.display()))?
                        .document;
                    include.reference = Reference::Library(project.dependency(&old, dependency)?);
                    include.expected_uid = None;
                    include.package_entry = None;
                } else if let Reference::Library(alias) = &child.reference
                    && !self.simulation_snapshot
                {
                    if library_pin(&source, alias)? != library_pin(&target, alias)? {
                        return Err(format!(
                            "The destination Project must declare the same Library dependency {alias}."
                        ));
                    }
                } else {
                    let old = include_source(&source, &child.reference)?;
                    include.reference =
                        Reference::External(relative(target.parent().unwrap(), &old)?);
                }
                if let Some(package) = &include.package_entry {
                    let package = source
                        .parent()
                        .unwrap()
                        .join(package)
                        .canonicalize()
                        .map_err(|error| error.to_string())?;
                    include.package_entry = Some(relative(target.parent().unwrap(), &package)?);
                }
                doc = doc
                    .apply(&Edit::ReplaceInclude(include))
                    .map_err(|error| error.to_string())?;
            }
            if let Some(integration) = original.definition().integration() {
                for program in &integration.behaviors {
                    if let Some(project) = &mut self.published {
                        let behavior = self
                            .root
                            .behavior_sources
                            .get(&(source.clone(), program.id.clone()))
                            .ok_or("Behavior source is unresolved.")?;
                        let reference = if project.owns(behavior) {
                            let copy = self
                                .plan
                                .destination
                                .join(project.relative_owned(behavior)?);
                            Reference::External(relative(target.parent().unwrap(), &copy)?)
                        } else {
                            let document = &self.root.definitions[behavior].document;
                            Reference::Library(project.dependency(behavior, document)?)
                        };
                        doc = doc
                            .rebase_behavior(&program.id, &reference)
                            .map_err(|e| e.to_string())?;
                        continue;
                    }
                    match &program.code {
                        phoxal_tooling::source::ProgramCode::Behavior(Reference::Library(
                            alias,
                        )) if !self.simulation_snapshot => {
                            if library_pin(&source, alias)? != library_pin(&target, alias)? {
                                return Err(format!(
                                    "The destination Project must declare the same Library dependency {alias}."
                                ));
                            }
                        }
                        phoxal_tooling::source::ProgramCode::Behavior(reference) => {
                            let original_path = include_source(&source, reference)?;
                            doc = doc
                                .rebase_behavior(
                                    &program.id,
                                    &Reference::External(relative(
                                        target.parent().unwrap(),
                                        &original_path,
                                    )?),
                                )
                                .map_err(|error| error.to_string())?;
                        }
                        _ => {}
                    }
                }
            }
            if let Definition::Scenario(scenario) = original.definition()
                && let Some(project) = &mut self.published
            {
                let parent = target.parent().unwrap();
                if let Some(template) = &scenario.template {
                    let mut template = template.clone();
                    let source = Self::published_scene(&source, &template)?;
                    if project.owns(&source) {
                        let path = self.plan.destination.join(project.relative_owned(&source)?);
                        template.reference = SceneReference::Local(relative(parent, &path)?);
                        template.uid = self.identities.get(&path).cloned().ok_or_else(|| {
                            format!("{} changed during copy review.", source.display())
                        })?;
                    } else {
                        let dependency = &self
                            .root
                            .definitions
                            .get(&source)
                            .ok_or_else(|| {
                                format!("{} changed during copy review.", source.display())
                            })?
                            .document;
                        template.reference =
                            SceneReference::Library(project.dependency(&source, dependency)?);
                    }
                    doc = doc
                        .apply(&Edit::SetTemplate(template))
                        .map_err(|e| e.to_string())?;
                }
                for template in &scenario.spawn_templates {
                    let mut template = template.clone();
                    let source =
                        include_source(&source, &Reference::External(template.path.clone()))?;
                    let path = self.plan.destination.join(project.relative_owned(&source)?);
                    template.uid = self.identities.get(&path).cloned().ok_or_else(|| {
                        format!("{} changed during copy review.", source.display())
                    })?;
                    template.path = relative(parent, &path)?;
                    doc = doc
                        .apply(&Edit::SetSpawnTemplate(template))
                        .map_err(|e| e.to_string())?;
                }
            } else if let Definition::Scenario(scenario) = original.definition() {
                let rebase = |path: &str| {
                    let old = source
                        .parent()
                        .unwrap()
                        .join(path)
                        .canonicalize()
                        .map_err(|error| error.to_string())?;
                    relative(target.parent().unwrap(), &old)
                };
                if let Some(template) = &scenario.template {
                    match &template.reference {
                        SceneReference::Local(path) => {
                            let mut template = template.clone();
                            template.reference = SceneReference::Local(rebase(path)?);
                            doc = doc
                                .apply(&Edit::SetTemplate(template))
                                .map_err(|error| error.to_string())?;
                        }
                        SceneReference::Library(alias) => {
                            if library_pin(&source, alias)? != library_pin(&target, alias)? {
                                return Err(format!(
                                    "The destination Project must declare the same Library Scene dependency {alias}."
                                ));
                            }
                        }
                    }
                }
                for template in &scenario.spawn_templates {
                    let mut template = template.clone();
                    let original_path = source
                        .parent()
                        .unwrap()
                        .join(&template.path)
                        .canonicalize()
                        .map_err(|error| error.to_string())?;
                    template.path = relative(target.parent().unwrap(), &original_path)?;
                    self.plan.external_references.push(original_path);
                    doc = doc
                        .apply(&Edit::SetSpawnTemplate(template))
                        .map_err(|error| error.to_string())?;
                }
            }
            if let Definition::Assembly(component) = original.definition() {
                for mut solid in component.solids.iter().cloned() {
                    if let Some(asset) = solid.geometry.external_asset_mut() {
                        let path = source
                            .parent()
                            .unwrap()
                            .join(asset.as_str())
                            .canonicalize()
                            .map_err(|e| e.to_string())?;
                        let bytes = self.input(&path)?;
                        let digest = Sha256::digest(&bytes)
                            .iter()
                            .map(|v| format!("{v:02x}"))
                            .collect::<String>();
                        let new = self
                            .plan
                            .destination
                            .join("assets")
                            .join(digest)
                            .join(path.file_name().ok_or("asset has no filename")?);
                        self.add(new.clone(), bytes)?;
                        *asset = relative(target.parent().unwrap(), &new)?;
                        doc = doc
                            .apply(&Edit::ReplaceSolid(solid))
                            .map_err(|e| e.to_string())?;
                    }
                }
            }
            if self.published.is_some()
                && let Some(issue) = doc.issues().first()
            {
                return Err(format!("{}:{}", target.display(), issue.diagnostic));
            }
            self.add(target, doc.write().into_bytes())?;
        }
        for (to, copy) in self.cargo.clone() {
            self.cargo_tree(&copy.source, &to)?;
        }
        if let Some(project) = &self.published {
            let manifest = self.plan.destination.join(MANIFEST);
            let entries = self
                .mapping
                .iter()
                .filter(|(target, source)| {
                    **target == self.plan.entry
                        || project.declares(source)
                        || matches!(
                            self.root.definitions[*source].document.kind(),
                            Kind::Scene | Kind::Scenario
                        )
                })
                .map(|(target, _)| target.as_path())
                .collect::<Vec<_>>();
            let bytes = project
                .manifest(&self.plan.destination, &self.identities, &entries)?
                .into_bytes();
            self.add(manifest.clone(), bytes)?;
            self.plan.project_manifest = Some(manifest);
        }
        self.plan.definitions = self.mapping.len();
        self.plan.file_count = self.plan.files.len();
        self.plan.external_references.sort();
        self.plan.external_references.dedup();
        Ok(self.plan)
    }
}
impl DocumentSession {
    fn copy_plan(
        &mut self,
        source: &Path,
        destination_path: &Path,
        identity: CopyIdentity,
        copied_from: Vec<InstanceId>,
        retarget: Option<(PathBuf, InstanceId)>,
        selected_route: Option<Vec<InstanceId>>,
    ) -> Result<CopyPlan, String> {
        let mut root = self.resolve()?;
        root.require_valid()?;
        if self
            .files()
            .values()
            .any(|f| f.conflict.is_some() || !f.drafts.is_empty())
        {
            return Err("finish field drafts and resolve source conflicts before copying".into());
        }
        let first_save = matches!(&identity, CopyIdentity::FirstSave { .. });
        let simulation_snapshot = matches!(&identity, CopyIdentity::SimulationSnapshot);
        let preserve_identity =
            simulation_snapshot || matches!(&identity, CopyIdentity::FirstSave { .. });
        let (root_name, existing, git) = match &identity {
            CopyIdentity::FirstSave {
                name,
                existing,
                git,
            } => (Some(name.clone()), *existing, *git),
            CopyIdentity::Independent { name, .. } => (name.clone(), false, false),
            CopyIdentity::ProjectScenarioScene { name, .. } => (Some(name.clone()), false, false),
            CopyIdentity::ScenarioSubject { existing, git, .. } => (None, *existing, *git),
            CopyIdentity::PublishedSystem { .. } => (None, false, false),
            CopyIdentity::SimulationSnapshot => (None, false, false),
        };
        let project_scenario = matches!(&identity, CopyIdentity::ProjectScenarioScene { .. });
        let published_project = matches!(&identity, CopyIdentity::PublishedSystem { .. });
        let destination = if project_scenario {
            // Project Scenario review admits its destination even before the scenarios directory exists.
            destination_path.to_path_buf()
        } else {
            destination(destination_path, existing, published_project)?
        };
        if preserve_identity && destination.starts_with(&self.package) {
            return Err("Choose a location outside the untitled package.".into());
        }
        if retarget.is_some() && !destination.starts_with(&self.package) {
            return Err("Make Unique destination must be inside the owning package".into());
        }
        let doc = &root
            .definitions
            .get(source)
            .ok_or("copy source is not resolved")?
            .document;
        let entry = destination.join(doc.kind().entry());
        let (uid, published) = match identity {
            CopyIdentity::Independent { uid, .. }
            | CopyIdentity::ProjectScenarioScene { uid, .. }
            | CopyIdentity::ScenarioSubject { uid, .. } => (uid, None),
            CopyIdentity::FirstSave { .. } | CopyIdentity::SimulationSnapshot => (
                doc.header()
                    .uid
                    .clone()
                    .ok_or("Untitled document has no identity")?,
                None,
            ),
            CopyIdentity::PublishedSystem { uid, project } => (uid, Some(project)),
        };
        let scenarios = published
            .as_ref()
            .map(|project| project.scenarios(&mut root))
            .transpose()?
            .unwrap_or_default();
        let inputs = if published.is_some() || project_scenario {
            root.definitions
                .iter()
                .filter_map(|(path, source)| {
                    // The copy uses the applied preview. Check its live revision separately
                    // from the saved bytes that guard the publication against external edits.
                    let digest = if project_scenario
                        && let Some(state) = self.files().get(path).filter(|state| state.editable)
                    {
                        SourceDigest::capture(state.baseline_source()?.as_bytes())
                    } else {
                        source.document.digest()
                    };
                    Some((path.clone(), digest))
                })
                .chain(
                    root.project_manifests
                        .iter()
                        .map(|(path, digest)| (path.clone(), *digest)),
                )
                .collect()
        } else {
            BTreeMap::new()
        };
        let plan = CopyPlan {
            destination,
            existing,
            entry: entry.clone(),
            definitions: 0,
            published_scenarios: scenarios
                .iter()
                .map(|path| root.definitions[path].document.header().name.clone())
                .collect(),
            file_count: 0,
            byte_count: 0,
            copied_from,
            external_references: Vec::new(),
            source_revisions: self
                .files()
                .iter()
                .map(|(p, s)| (p.clone(), s.document.digest()))
                .collect(),
            inputs,
            files: BTreeMap::new(),
            executable_files: BTreeSet::new(),
            retarget,
            project_manifest: None,
            scenario_project: None,
        };
        let mut builder = Builder {
            first_save_buffers: first_save.then_some(self.rust_buffers()),
            root: &root,
            preserve_identity,
            simulation_snapshot,
            root_name,
            plan,
            mapping: BTreeMap::new(),
            identities: BTreeMap::new(),
            children: BTreeMap::new(),
            cargo: BTreeMap::new(),
            pinned_cargo: BTreeSet::new(),
            published,
        };
        builder.collect(source, entry, uid, selected_route.as_deref())?;
        for scenario in scenarios {
            builder.collect_published(&scenario)?;
        }
        if git {
            for (name, contents) in GIT_METADATA {
                let path = builder.plan.destination.join(name);
                if path.symlink_metadata().is_err() {
                    builder.add(path, contents.as_bytes().to_vec())?;
                }
            }
        }
        builder.finish()
    }
    /// Extract an independently openable root, preserving intentional external dependencies.
    pub fn plan_extract(
        &mut self,
        source: &Path,
        destination: &Path,
        uid: DefinitionUid,
    ) -> Result<CopyPlan, String> {
        self.plan_independent_copy(source, destination, uid, None)
    }

    /// Publish a tested placement and an independent copy of its Scene as a Scenario package.
    pub fn plan_scenario_from_scene(
        &mut self,
        destination: &Path,
        uid: DefinitionUid,
        scene_uid: DefinitionUid,
        name: String,
        primary: InstanceId,
    ) -> Result<CopyPlan, String> {
        if self.root().kind() != Kind::Scene || uid == scene_uid {
            return Err("A Scenario needs a distinct authored Scene.".into());
        }
        let root = self.resolve()?;
        let placement = root
            .occurrences
            .iter()
            .find(|occurrence| {
                occurrence.path.instances.as_slice() == std::slice::from_ref(&primary)
            })
            .ok_or("Keep the selected System in the Scene before saving its Scenario.")?;
        let source = &root.definitions[&placement.source].document;
        let component = match source.kind() {
            Kind::Component => Some(source),
            Kind::System => None,
            _ => return Err("Choose a Component or System placement for the Scenario.".into()),
        };
        let mut plan = self.copy_plan(
            &self.entry.clone(),
            destination,
            CopyIdentity::Independent {
                uid: scene_uid.clone(),
                name: Some(format!("{name} world")),
            },
            Vec::new(),
            None,
            component.is_none().then(|| vec![primary.clone()]),
        )?;
        let scene_bytes = plan
            .files
            .remove(&plan.entry)
            .ok_or("Missing copied Scene.")?;
        let scene = SourceDocument::parse(
            std::str::from_utf8(&scene_bytes).map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?;
        let mut subject = scene
            .definition()
            .children()
            .iter()
            .find(|child| child.id == primary)
            .cloned()
            .ok_or("The copy is missing the selected placement.")?;
        if let Some(component) = component {
            let uid = copied_uid(&uid, &placement.definition, "component-subject");
            let member_id = InstanceId::new("component").expect("valid occurrence ID");
            let member = Include {
                id: member_id.clone(),
                pose: Default::default(),
                placement: Placement::Free,
                parameters: std::mem::take(&mut subject.parameters),
                ..subject.clone()
            };
            if let Placement::Fixed(anchor) = &mut subject.placement
                && let AnchorTarget::Body(endpoint) = &mut anchor.endpoint
            {
                *endpoint = match endpoint.clone() {
                    Endpoint::Solid(solid) => Endpoint::Body {
                        path: vec![member_id.clone()],
                        solid,
                    },
                    Endpoint::Body { mut path, solid } => {
                        path.insert(0, member_id.clone());
                        Endpoint::Body { path, solid }
                    }
                    Endpoint::Mount { .. } => {
                        return Err("A placement anchor requires a Solid.".into());
                    }
                };
            }
            let mut document = crate::scenario::seed(Kind::System, &uid, &component.header().name)
                .and_then(|doc| doc.apply(&Edit::AddInclude(member)))
                .map_err(|error| error.to_string())?;
            if matches!(component.definition(), Definition::Assembly(assembly) if assembly.primary.is_some())
            {
                document = document
                    .apply(&Edit::SetPrimary(Primary::Child(member_id)))
                    .map_err(|error| error.to_string())?;
            }
            let system = plan.destination.join(Kind::System.entry());
            plan.add_document(system, document)?;
            plan.definitions += 1;
            subject.reference = Reference::Owned(Kind::System.entry().into());
            subject.expected_uid = Some(uid);
            subject.package_entry = None;
        } else if !matches!(subject.reference, Reference::Owned(_)) {
            return Err("The copy does not own the selected System placement.".into());
        }
        let id = phoxal_tooling::model::identity::ObjectId::new(primary.as_str())
            .map_err(|error| error.to_string())?;
        let scene = scene
            .apply(&Edit::Remove(id))
            .map_err(|error| error.to_string())?;
        plan.byte_count -= scene_bytes.len();
        plan.add_scenario(&name, &uid, scene_uid, subject, scene, 1)
    }

    /// Save the temporary Scene and its tested placement beside the existing Project System.
    pub fn plan_project_scenario_from_scene(
        &mut self,
        project: &Project,
        folder: &str,
        uid: DefinitionUid,
        scene_uid: DefinitionUid,
        name: String,
        primary: InstanceId,
    ) -> Result<CopyPlan, String> {
        if self.root().kind() != Kind::Scene {
            return Err("Open the preview Scene before saving its Scenario.".into());
        }
        let destination = crate::scenario::reviewed_destination(project, folder)?;
        let root = self.resolve()?;
        root.require_valid()?;
        let placed = root
            .occurrences
            .iter()
            .find(|occurrence| {
                occurrence.path.instances.as_slice() == std::slice::from_ref(&primary)
                    && occurrence.declaration.as_ref()
                        == Some(&(self.entry.clone(), primary.clone()))
            })
            .ok_or("Keep the Project System in the preview before saving its Scenario.")?;
        if placed.source != project.require_system()?
            || root.definitions[&placed.source].document.kind() != Kind::System
        {
            return Err("The preview subject must be the saved System from this Project.".into());
        }
        let children = root.root().definition().children();
        let owned_participants = children
            .iter()
            .filter(|child| child.id != primary && matches!(child.reference, Reference::Owned(_)))
            .map(|child| &child.id)
            .collect::<BTreeSet<_>>();
        if root.occurrences.iter().any(|occurrence| {
            matches!(occurrence.path.instances.as_slice(), [child] if owned_participants.contains(child))
                && root.definitions[&occurrence.source].document.kind() == Kind::System
        }) {
            return Err("Place additional Systems as external references before saving a Project Scenario.".into());
        }
        crate::scenario::require_fresh_uids(project, &root, &uid, &scene_uid)?;
        let mut subject = children
            .iter()
            .find(|child| child.id == primary && matches!(child.reference, Reference::External(_)))
            .cloned()
            .ok_or("The preview System must refer to the saved Project System.")?;
        subject.reference = Reference::Owned(relative(&destination, &placed.source)?);
        subject.expected_uid = Some(placed.definition.clone());
        subject.package_entry = None;
        let mut plan = self.copy_plan(
            &self.entry.clone(),
            &destination,
            CopyIdentity::ProjectScenarioScene {
                uid: scene_uid.clone(),
                name: format!("{name} world"),
            },
            Vec::new(),
            None,
            None,
        )?;
        let scene_bytes = plan
            .files
            .remove(&plan.entry)
            .ok_or("Missing copied Scene.")?;
        let scene = SourceDocument::parse(
            std::str::from_utf8(&scene_bytes).map_err(|error| error.to_string())?,
        )
        .and_then(|document| {
            let id = phoxal_tooling::model::identity::ObjectId::new(primary.as_str())
                .expect("valid occurrence ID");
            document.apply(&Edit::Remove(id))
        })
        .map_err(|error| error.to_string())?;
        plan.byte_count -= scene_bytes.len();
        plan.scenario_project = Some(project.clone());
        plan.add_scenario(&name, &uid, scene_uid, subject, scene, 1)
    }

    /// Start a separate Scenario package from an explicitly selected saved System.
    pub fn plan_scenario_from_system(
        &mut self,
        destination: &Path,
        package: ScenarioPackage<'_>,
        existing: bool,
        git: bool,
    ) -> Result<CopyPlan, String> {
        let ScenarioPackage {
            name,
            uid,
            scene_uid,
            step_ns,
        } = package;
        if self.root().kind() != Kind::System || uid == scene_uid {
            return Err("Choose a saved System for the new Scenario package.".into());
        }
        let source = self.entry.clone();
        let definition = self
            .root()
            .header()
            .uid
            .as_ref()
            .ok_or("The System needs an exact UID.")?;
        let copy_uid = copied_uid(&uid, definition, "subject");
        let subject = Include {
            id: InstanceId::new("subject").expect("valid Scenario subject ID"),
            reference: Reference::Owned(Kind::System.entry().into()),
            expected_uid: Some(copy_uid.clone()),
            package_entry: None,
            label: None,
            pose: Default::default(),
            placement: Placement::Free,
            parameters: Default::default(),
        };
        let scene = crate::scenario::environment_document(name, &scene_uid, step_ns)?;
        let plan = self.copy_plan(
            &source,
            destination,
            CopyIdentity::ScenarioSubject {
                uid: copy_uid,
                existing,
                git,
            },
            Vec::new(),
            None,
            None,
        )?;
        plan.add_scenario(name, &uid, scene_uid, subject, scene, 2)
    }

    fn plan_independent_copy(
        &mut self,
        source: &Path,
        destination: &Path,
        uid: DefinitionUid,
        name: Option<String>,
    ) -> Result<CopyPlan, String> {
        self.copy_plan(
            source,
            destination,
            CopyIdentity::Independent { uid, name },
            Vec::new(),
            None,
            None,
        )
    }
    /// Move an untitled package to its first authored location, retaining source and occurrence IDs.
    pub fn plan_first_save(
        &mut self,
        destination: &Path,
        name: String,
        existing: bool,
        git: bool,
    ) -> Result<CopyPlan, String> {
        self.copy_plan(
            &self.entry.clone(),
            destination,
            CopyIdentity::FirstSave {
                name,
                existing,
                git,
            },
            Vec::new(),
            None,
            None,
        )
    }

    /// Stage the applied source for simulation under a caller-owned temporary directory.
    pub fn stage_simulation_snapshot(
        &mut self,
        source: &Path,
        destination: &Path,
    ) -> Result<PathBuf, String> {
        self.copy_plan(
            source,
            destination,
            CopyIdentity::SimulationSnapshot,
            Vec::new(),
            None,
            None,
        )?
        .commit(self)
    }

    /// Isolate a selected occurrence, explicitly including shared owned ancestors when needed.
    pub fn plan_make_unique(
        &mut self,
        selected: &[InstanceId],
        destination: &Path,
        uid: DefinitionUid,
    ) -> Result<CopyPlan, String> {
        if selected.is_empty() {
            return Err("the root is already independently owned; Extract it instead".into());
        }
        let root = self.resolve()?;
        root.require_valid()?;
        let occurrence = |scope: &[InstanceId]| {
            root.occurrences
                .iter()
                .find(|o| o.path.instances == scope)
                .ok_or_else(|| "selected occurrence is unresolved".to_owned())
        };
        let mut pivot = selected.len();
        for depth in 1..selected.len() {
            let ancestor = occurrence(&selected[..depth])?;
            if root
                .occurrences
                .iter()
                .filter(|o| o.source == ancestor.source)
                .count()
                > 1
            {
                pivot = depth;
                break;
            }
        }
        for depth in pivot..selected.len() {
            let ancestor = occurrence(&selected[..depth])?;
            let (parent, id) = ancestor
                .declaration
                .as_ref()
                .ok_or("ancestor has no owner")?;
            let include = root.definitions[parent]
                .document
                .definition()
                .children()
                .iter()
                .find(|c| &c.id == id)
                .ok_or("ancestor declaration is absent")?;
            if !matches!(include.reference, Reference::Owned(_)) {
                return Err(format!(
                    "Make Unique on linked ancestor {} explicitly before isolating its descendant",
                    id
                ));
            }
        }
        let target = occurrence(&selected[..pivot])?;
        let (parent, child) = target
            .declaration
            .clone()
            .ok_or("selected occurrence has no declaration")?;
        self.writable(&parent)?;
        self.copy_plan(
            &target.source,
            destination,
            CopyIdentity::Independent { uid, name: None },
            selected[..pivot].to_vec(),
            Some((parent, child)),
            Some(selected[pivot..].to_vec()),
        )
    }
}
impl CopyPlan {
    fn add_scenario(
        mut self,
        name: &str,
        uid: &DefinitionUid,
        scene_uid: DefinitionUid,
        subject: Include,
        scene: SourceDocument,
        new_definitions: usize,
    ) -> Result<Self, String> {
        self.entry = self.destination.join(Kind::Scenario.entry());
        if self.scenario_project.is_none()
            && phoxal_tooling::project::directory(&self.entry).is_some()
        {
            return Err(
                "Choose a separate folder outside an existing Project for this Scenario package."
                    .into(),
            );
        }
        let scenario = crate::scenario::scenario_document(name, uid, scene_uid, subject)?;
        let scene_path = self.destination.join(crate::scenario::WORLD);
        self.definitions += new_definitions;
        self.add_document(scene_path, scene)?;
        self.add_document(self.entry.clone(), scenario)?;
        Ok(self)
    }

    /// Check the live document owner before starting asynchronous publication.
    pub fn check_source(&self, session: &mut DocumentSession) -> Result<(), String> {
        self.validate_session(session)
    }
    fn add_document(&mut self, path: PathBuf, document: SourceDocument) -> Result<(), String> {
        let bytes = document.write().into_bytes();
        self.byte_count += bytes.len();
        if self.files.insert(path, bytes).is_some() {
            return Err("The copy already contains this Scenario package destination.".into());
        }
        self.file_count = self.files.len();
        if self.byte_count > MAX_BYTES || self.file_count > MAX_FILES {
            return Err("copy exceeds its file or byte budget".into());
        }
        Ok(())
    }

    pub fn destination(&self) -> &Path {
        &self.destination
    }
    pub fn entry(&self) -> &Path {
        &self.entry
    }
    pub fn definitions(&self) -> usize {
        self.definitions
    }

    pub fn published_scenarios(&self) -> &[String] {
        &self.published_scenarios
    }

    /// Whether this Project includes the exact Library files used by its Cargo dependencies.
    pub fn bundles_library(&self) -> bool {
        let bundled = self
            .destination
            .join(phoxal_tooling::library::BUNDLED_CACHE);
        self.files.keys().any(|path| path.starts_with(&bundled))
    }
    pub fn file_count(&self) -> usize {
        self.file_count
    }
    pub fn byte_count(&self) -> usize {
        self.byte_count
    }
    pub fn copied_from(&self) -> &[InstanceId] {
        &self.copied_from
    }
    pub fn external_references(&self) -> &[PathBuf] {
        &self.external_references
    }
    pub fn scenario_project_owner(&self) -> Option<&Path> {
        self.scenario_project.as_ref()?.manifest.parent()
    }
    fn validate_session(&self, session: &mut DocumentSession) -> Result<(), String> {
        session.refresh();
        if self.source_revisions.iter().any(|(p, d)| {
            session.files().get(p).is_none_or(|s| {
                s.document.digest() != *d || s.conflict.is_some() || !s.drafts.is_empty()
            })
        }) {
            return Err("copy preview is out of date; review current source again".into());
        }
        if let Some((parent, _)) = &self.retarget {
            session.writable(parent)?;
        }
        Ok(())
    }
    fn validate_inputs(&self) -> Result<(), String> {
        for (path, digest) in &self.inputs {
            if !fs::read(path).is_ok_and(|bytes| SourceDigest::capture(&bytes) == *digest) {
                return Err(format!(
                    "{} changed after copy preview; review again",
                    path.display()
                ));
            }
        }
        Ok(())
    }
    /// Synchronous convenience for document tools; native UI may publish on a worker.
    pub fn commit(self, session: &mut DocumentSession) -> Result<PathBuf, String> {
        self.validate_session(session)?;
        self.publish()?.apply(session)
    }
    /// Publish immutable files without touching the mutable document session.
    pub fn publish(self) -> Result<PublishedCopy, String> {
        if self.scenario_project.is_some() {
            return Err("An owned Scenario requires the Project's write owner.".into());
        }
        self.validate_inputs()?;
        let create_parent = self.project_manifest.is_some();
        if destination(&self.destination, self.existing, create_parent)? != self.destination {
            return Err("The destination's parent folder changed. Review the copy again.".into());
        }
        if create_parent {
            let parent = self
                .destination
                .parent()
                .expect("Project destination parent");
            fs::create_dir_all(parent)
                .map_err(|error| format!("Cannot create {}: {error}", parent.display()))?;
            if destination(&self.destination, self.existing, false)? != self.destination {
                return Err(
                    "The destination's parent folder changed. Review the copy again.".into(),
                );
            }
        }
        if !self.existing {
            fs::create_dir(&self.destination)
                .map_err(|e| format!("cannot claim new copy destination: {e}"))?;
        } else {
            for path in self.files.keys() {
                let mut candidate = path.as_path();
                while candidate != self.destination {
                    match candidate.symlink_metadata() {
                        Ok(metadata) if candidate != path && metadata.is_dir() => (),
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                        _ => return Err(format!("Cannot save over {}", candidate.display())),
                    }
                    candidate = candidate
                        .parent()
                        .expect("staged path is within the package");
                }
            }
        }
        let stage = self.destination.join(".phoxal-copy-staging");
        fs::create_dir(&stage).map_err(|e| e.to_string())?;
        let mut ordered = self
            .files
            .keys()
            .filter(|p| *p != &self.entry && Some(*p) != self.project_manifest.as_ref())
            .cloned()
            .collect::<Vec<_>>();
        ordered.push(self.entry.clone());
        ordered.extend(self.project_manifest.iter().cloned());
        let result = (|| -> Result<(), String> {
            for (index, path) in ordered.iter().enumerate() {
                let staged = stage.join(index.to_string());
                let mut file = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&staged)
                    .map_err(|e| e.to_string())?;
                #[cfg(unix)]
                if self.executable_files.contains(path) {
                    use std::os::unix::fs::PermissionsExt;
                    file.set_permissions(fs::Permissions::from_mode(0o755))
                        .map_err(|error| error.to_string())?;
                }
                file.write_all(&self.files[path])
                    .and_then(|_| file.sync_all())
                    .map_err(|e| e.to_string())?;
            }
            for (index, path) in ordered.iter().enumerate() {
                let staged = stage.join(index.to_string());
                fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
                fs::hard_link(&staged, path).map_err(|e| {
                    format!(
                        "copy publication refused to overwrite {}: {e}",
                        path.display()
                    )
                })?;
            }
            fs::File::open(&self.destination)
                .and_then(|f| f.sync_all())
                .map_err(|e| e.to_string())?;
            Ok(())
        })();
        // The staging directory contains only this operation's private, immutable links.
        // On failure keep the destination for explicit recovery, never recursively erase it.
        result.map_err(|error| {
            format!(
                "{error}; incomplete copy retained at {} with no reference change",
                self.destination.display()
            )
        })?;
        for (index, path) in ordered.iter().enumerate() {
            let staged = stage.join(index.to_string());
            if !fs::read(&staged).is_ok_and(|bytes| bytes == self.files[path]) {
                return Err(
                    "copy staging changed; completed files retained for explicit recovery".into(),
                );
            }
            fs::remove_file(staged).map_err(|e| e.to_string())?;
        }
        fs::remove_dir(&stage).map_err(|e| e.to_string())?;
        Ok(PublishedCopy { plan: self })
    }

    #[cfg(unix)]
    pub fn publish_project_scenario(
        mut self,
        lease: &crate::ownership::WriteLease,
    ) -> Result<PublishedCopy, String> {
        let mut project = self
            .scenario_project
            .clone()
            .ok_or("The reviewed Scenario has no Project.")?;
        if Some(lease.owner()) != self.scenario_project_owner() {
            return Err("Open the owning Project before saving its Scenario.".into());
        }
        lease.verify_current()?;
        let source = self
            .files
            .get(&self.entry)
            .ok_or("The reviewed Scenario source is missing.")?;
        let scenario =
            SourceDocument::parse(std::str::from_utf8(source).map_err(|error| error.to_string())?)
                .map_err(|error| error.to_string())?;
        let files = std::mem::take(&mut self.files);
        crate::scenario::publish(&mut project, &self.destination, &scenario, files, || {
            lease.verify_current()?;
            self.validate_inputs()
        })?;
        Ok(PublishedCopy { plan: self })
    }
}
/// Published owned bytes awaiting the session owner's checked reference transaction.
pub struct PublishedCopy {
    plan: CopyPlan,
}
impl PublishedCopy {
    pub fn entry(&self) -> &Path {
        &self.plan.entry
    }
    /// A stale source or edited copy is retained without changing any reference.
    pub fn apply(self, session: &mut DocumentSession) -> Result<PathBuf, String> {
        let plan = self.plan;
        if plan.scenario_project.is_some() {
            // Publication already admitted the source and registered the new Scenario atomically.
            return Ok(plan.entry);
        }
        plan.validate_session(session)
            .map_err(|e| format!("{e}; copied root retained at {}", plan.entry.display()))?;
        plan.validate_inputs()
            .map_err(|e| format!("{e}; copied root retained at {}", plan.entry.display()))?;
        for (path, expected) in &plan.files {
            if !fs::read(path).is_ok_and(|bytes| bytes == *expected) {
                return Err(format!(
                    "Copied file {} changed before reference adoption; retained for review",
                    path.display()
                ));
            }
        }
        if let Some((parent, child)) = &plan.retarget {
            let original = &session.files()[parent].document;
            let mut include = original
                .definition()
                .children()
                .iter()
                .find(|include| &include.id == child)
                .cloned()
                .ok_or("The copied occurrence is no longer in its owner")?;
            let copied = resolution::read_source(&plan.entry)?;
            include.reference = Reference::Owned(relative(parent.parent().unwrap(), &plan.entry)?);
            include.expected_uid = copied.header().uid.clone();
            include.package_entry = None;
            let document = original
                .apply(&Edit::ReplaceInclude(include))
                .map_err(|error| error.to_string())?;
            session.commit(parent, Arc::new(document));
            session.sync_ownership();
        }
        Ok(plan.entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copying_a_scenario_keeps_spawn_templates_linked() {
        let uid = |byte| DefinitionUid::from_bytes([byte; 16]).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let authoring = temp.path().join("authoring");
        let templates = authoring.join("templates");
        let copies = temp.path().join("copies");
        fs::create_dir_all(&templates).unwrap();
        fs::create_dir(&copies).unwrap();
        let parcel = templates.join("component.xml");
        fs::write(
            &parcel,
            format!(r#"<component schema="1" uid="{}" name="Parcel"/>"#, uid(31)),
        )
        .unwrap();
        let subject = authoring.join("system.xml");
        fs::write(
            subject,
            format!(r#"<system schema="1" uid="{}" name="Reference"/>"#, uid(32)),
        )
        .unwrap();
        let scene = authoring.join("scene.xml");
        fs::write(
            &scene,
            format!(
                r#"<scene schema="1" uid="{}" name="Scene">
            </scene>"#,
                uid(33),
            ),
        )
        .unwrap();
        let entry = authoring.join("scenario.xml");
        fs::write(
            &entry,
            format!(
                r#"<scenario schema="1" uid="{}" name="Scenario">
            <template uid="{}" path="scene.xml"/>
            <include id="reference" path="system.xml" ownership="owned" uid="{}"/>
            <spawn_template id="parcel" uid="{}" path="templates/component.xml"/>
        </scenario>"#,
                uid(34),
                uid(33),
                uid(32),
                uid(31)
            ),
        )
        .unwrap();

        let mut session = DocumentSession::open(&entry).unwrap();
        let plan = session
            .plan_independent_copy(
                &entry.canonicalize().unwrap(),
                &copies.join("experiment"),
                uid(35),
                None,
            )
            .unwrap();
        assert_eq!(plan.external_references(), [parcel.canonicalize().unwrap()]);
        let copied = plan.commit(&mut session).unwrap();
        let resolved = resolution::resolve(copied).unwrap();
        resolved.require_valid().unwrap();
        let instance = InstanceId::new("parcel").unwrap();
        assert_eq!(
            resolved.spawn_templates[&instance][0].source,
            parcel.canonicalize().unwrap()
        );
        assert_eq!(
            resolved.world.unwrap().environment_source,
            scene.canonicalize().unwrap()
        );
        assert!(
            resolved
                .occurrences
                .iter()
                .all(|occurrence| occurrence.definition != uid(31))
        );
    }

    #[test]
    fn first_save_relocates_owned_files_and_keeps_source_and_occurrence_ids() {
        let temp = tempfile::tempdir().unwrap();
        let drafts = temp.path().join("drafts");
        let scratch = drafts.join("untitled");
        let owned = scratch.join("owned");
        fs::create_dir_all(&owned).unwrap();
        let uid = |value| DefinitionUid::from_bytes([value; 16]).unwrap();
        let root = scratch.join("scene.xml");
        let child = owned.join("component.xml");
        let shared = temp.path().join("shared.xml");
        fs::write(
            &root,
            format!(
                r#"<scene schema="1" uid="{}" name="Untitled Scene">
                <include id="left" uid="{}" ownership="owned" path="owned/component.xml"/>
                <include id="right" uid="{}" ownership="owned" path="owned/component.xml" position="1 0 0"/>
                <include id="linked" uid="{}" ownership="external" path="../../shared.xml"/>
                </scene>"#,
                uid(21), uid(22), uid(22), uid(23),
            ),
        ).unwrap();
        fs::write(
            &child,
            format!(
                r#"<component schema="1" uid="{}" name="Part">
                <solid id="body" geometry="glb" asset="cube.glb"/><primary body="body"/>
                </component>"#,
                uid(22)
            ),
        )
        .unwrap();
        let glb = include_bytes!("../../../tests/fixtures/workbench/imported/assets/cube.glb");
        fs::write(owned.join("cube.glb"), glb).unwrap();
        fs::write(
            &shared,
            format!(r#"<system schema="1" uid="{}" name="Shared"/>"#, uid(23)),
        )
        .unwrap();

        let destination = temp.path().join("saved");
        fs::create_dir(&destination).unwrap();
        fs::write(destination.join(".gitignore"), "user-owned").unwrap();
        let mut session = DocumentSession::open(&root).unwrap();
        let original = session.resolve().unwrap();
        original.require_valid().unwrap();
        session
            .apply(
                &root.canonicalize().unwrap(),
                &[Edit::RenameRoot("Working name".into())],
            )
            .unwrap();
        let plan = session
            .plan_first_save(&destination, "Workshop".into(), true, true)
            .unwrap();
        assert_eq!(plan.external_references(), [shared.canonicalize().unwrap()]);

        // A collision after preview must keep both the destination file and the current draft.
        let concurrent = destination.join("owned");
        fs::write(&concurrent, "another writer").unwrap();
        let error = plan
            .commit(&mut session)
            .expect_err("destination collision");
        assert!(error.contains("Cannot save over"), "{error}");
        assert_eq!(fs::read_to_string(&concurrent).unwrap(), "another writer");
        assert!(!destination.join("scene.xml").exists());
        assert_eq!(session.root().header().name, "Working name");

        let interrupted = temp.path().join("interrupted");
        let mut plan = session
            .plan_first_save(&interrupted, "Workshop".into(), false, false)
            .unwrap();
        // Force a filesystem failure after an earlier staged file is published.
        let blocked = plan.destination.join("blocked");
        plan.files
            .insert(blocked.clone(), b"published file".to_vec());
        plan.files
            .insert(blocked.join("child"), b"cannot publish".to_vec());
        let error = plan
            .commit(&mut session)
            .expect_err("publication interrupted");
        assert!(error.contains("incomplete copy retained"), "{error}");
        assert_eq!(fs::read(&blocked).unwrap(), b"published file");
        assert!(!interrupted.join("scene.xml").exists());
        assert_eq!(session.root().header().name, "Working name");

        fs::remove_file(concurrent).unwrap();
        let entry = session
            .plan_first_save(&destination, "Workshop".into(), true, true)
            .unwrap()
            .commit(&mut session)
            .unwrap();
        let resolved = resolution::resolve(&entry).unwrap();
        resolved.require_valid().unwrap();
        assert_eq!(
            resolved.definitions[&entry].document.header().name,
            "Workshop"
        );
        assert_eq!(
            resolved.definitions[&entry].document.header().uid,
            Some(uid(21))
        );
        assert_eq!(
            resolved
                .occurrences
                .iter()
                .map(|o| &o.path)
                .collect::<Vec<_>>(),
            original
                .occurrences
                .iter()
                .map(|o| &o.path)
                .collect::<Vec<_>>()
        );
        assert_eq!(resolved.assets.len(), 1);
        assert_eq!(
            fs::read(resolved.assets.iter().next().unwrap()).unwrap(),
            glb
        );
        assert_eq!(
            fs::read_to_string(destination.join(".gitignore")).unwrap(),
            "user-owned"
        );
        assert!(destination.join(".gitattributes").is_file());
        assert!(
            root.is_file(),
            "the recoverable draft remains until the application adopts the new source"
        );
    }
}
