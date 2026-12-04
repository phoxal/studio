//! A bounded snapshot of the authored Project and its exact pinned Library inputs.
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsStr,
    fs, io,
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use toml_edit::{DocumentMut, Item, TableLike};

use crate::{
    bindings::RELEASE_SDK_DIR,
    file_io, format, imported,
    model::identity::SourceDigest,
    powered::build::{
        DEFAULT_REGISTRY, SDK_PACKAGE, dependency_package, native_inputs, sdk_override,
    },
    resolution::{self, DefinitionSource},
    source::{Definition, ProgramCode, Reference, SceneReference},
};
use phoxal_tooling::{
    library,
    project::{self, Project},
};

use super::layout::{self, Layout};

pub(super) const MAX_FILES: usize = 16_384;
pub(super) const MAX_BYTES: usize = 128 * 1024 * 1024;
const MAX_PACKAGES: usize = 512;
#[derive(PartialEq, Eq)]
pub(super) struct File {
    pub(super) bytes: Vec<u8>,
    pub(super) executable: bool,
}

pub(super) struct Snapshot {
    project: Project,
    base: PathBuf,
    pub(super) files: BTreeMap<PathBuf, File>,
    locations: BTreeMap<PathBuf, PathBuf>,
    pub(super) library: Option<BundledLibrary>,
    pub(super) sdk: Option<BundledSdk>,
    pub(super) project_manifest: PathBuf,
    pub(super) linked_projects: Vec<LinkedProject>,
    pub(super) reference_groups: BTreeMap<PathBuf, String>,
    package_directories: BTreeSet<PathBuf>,
}

#[derive(PartialEq, Eq)]
pub(super) struct LinkedProject {
    pub(super) manifest: PathBuf,
    pub(super) uid: String,
    pub(super) name: String,
    pub(super) revision: SourceDigest,
}

#[derive(PartialEq, Eq)]
pub(super) struct BundledLibrary {
    pub(super) release: library::Release,
    pub(super) directory: PathBuf,
    source: PathBuf,
}

impl BundledLibrary {
    fn capture(project: &Project, base: &Path) -> Result<Option<Self>, String> {
        let Some(pin) = &project.library else {
            return Ok(None);
        };
        let owner = layout::owner(project)?;
        Ok(Some(Self {
            source: pin.release.project_source(owner)?,
            directory: pin
                .release
                .directory(&path_in(base, owner)?.join(library::BUNDLED_CACHE))
                .join("source"),
            release: pin.release.clone(),
        }))
    }
}

#[derive(PartialEq, Eq)]
pub(super) struct BundledSdk {
    pub(super) version: String,
    pub(super) directory: PathBuf,
    source: PathBuf,
}

impl BundledSdk {
    fn location(&self, path: &Path) -> Option<PathBuf> {
        let relative = path.strip_prefix(&self.source).ok()?;
        Some(self.directory.join(relative))
    }
}

impl Snapshot {
    pub(super) fn project_directory(&self) -> Result<&Path, String> {
        super::layout::owner(&self.project)
    }

    pub(super) fn capture(project: &Project, cancel: &AtomicBool) -> Result<Self, String> {
        let owner = project
            .manifest
            .parent()
            .ok_or("Project has no directory.")?;
        if owner.canonicalize().ok().as_deref() != Some(owner) {
            return Err("The saved Project directory changed.".into());
        }
        let saved = Project::open(&project.manifest)?;
        if saved.revision != project.revision {
            return Err("The saved Project manifest changed. Review the release again.".into());
        }
        saved.require_system()?;
        let layout = Layout::discover(saved.clone(), cancel)?;
        let mut snapshot = Self {
            project_manifest: path_in(&layout.base, &saved.manifest)?.to_path_buf(),
            project: saved,
            base: layout.base.clone(),
            files: BTreeMap::new(),
            locations: BTreeMap::new(),
            library: None,
            sdk: None,
            linked_projects: Vec::new(),
            reference_groups: BTreeMap::new(),
            package_directories: BTreeSet::new(),
        };
        let mut total_bytes = 0;
        for (directory, project) in &layout.projects {
            let bundled = BundledLibrary::capture(project, &layout.base)?;
            let mut source = Inventory::new(directory, bundled.as_ref(), cancel);
            source.layout = Some(&layout);
            source.primary = directory == owner;
            source.capture_project(project, &layout)?;
            total_bytes += source.bytes;
            if snapshot.files.len() + source.files.len() > MAX_FILES || total_bytes > MAX_BYTES {
                return Err("Linked source exceeds the release file or byte limit.".into());
            }
            if source
                .files
                .keys()
                .any(|path| snapshot.files.contains_key(path))
            {
                return Err("Linked Projects have overlapping release paths.".into());
            }
            snapshot.files.extend(source.files);
            snapshot.locations.extend(source.locations);
            snapshot.package_directories.extend(source.walked);
            if source.primary {
                snapshot.sdk = source.sdk;
                snapshot.library = bundled;
            } else {
                snapshot.reference_groups.insert(
                    archive_directory(path_in(&layout.base, directory)?),
                    project.name.clone(),
                );
                snapshot.linked_projects.push(LinkedProject {
                    manifest: path_in(&layout.base, &project.manifest)?.to_path_buf(),
                    uid: project.uid.to_string(),
                    name: project.name.clone(),
                    revision: project.revision,
                });
            }
        }
        for directory in &layout.loose_packages {
            let path = archive_directory(path_in(&layout.base, directory)?);
            let name = directory
                .file_name()
                .unwrap_or(directory.as_os_str())
                .to_string_lossy()
                .into_owned();
            snapshot.reference_groups.insert(path, name);
        }
        for path in layout.definitions.keys().chain(&layout.assets) {
            if !snapshot.locations.contains_key(path) {
                return Err(format!(
                    "{} could not be included in the resolved release source.",
                    path.display()
                ));
            }
        }
        Ok(snapshot)
    }

    pub(super) fn bytes_for(&self, path: &Path) -> Option<&[u8]> {
        self.files
            .get(self.locations.get(path)?)
            .map(|file| file.bytes.as_slice())
    }

    pub(super) fn reference_group(&self, archived_path: &Path) -> Option<&PathBuf> {
        let primary = archive_directory(self.project_manifest.parent()?);
        self.reference_groups
            .keys()
            .filter(|directory| archived_path.starts_with(directory))
            .max_by_key(|directory| directory.components().count())
            .filter(|directory| {
                !archived_path.starts_with(&primary)
                    || directory.starts_with(&primary) && **directory != primary
            })
    }

    pub(super) fn dependencies(&self, root: &resolution::ResolvedRoot) -> BTreeSet<PathBuf> {
        root.project_manifests
            .keys()
            .chain(root.definitions.keys())
            .chain(&root.assets)
            .chain(root.behavior_sources.values())
            .filter_map(|path| {
                let relative = self.locations.get(path)?;
                // Cache inputs can be copied into multiple Projects. Their authored
                // owners, rather than a relocated copy, determine the restriction.
                (path.strip_prefix(&self.base).ok() == Some(relative)).then_some(relative)
            })
            .filter_map(|path| self.reference_group(&Path::new("project").join(path)))
            .cloned()
            .collect()
    }

    pub(super) fn tracks_output(&self, output: &Path) -> bool {
        self.package_directories.iter().any(|path| {
            output.strip_prefix(path).is_ok_and(|relative| {
                relative
                    .components()
                    .all(|part| portable_name(part.as_os_str()))
            })
        })
    }

    pub(super) fn require_current(&self, cancel: &AtomicBool) -> Result<(), String> {
        let current = Self::capture(&self.project, cancel)?;
        if current.files != self.files
            || current.locations != self.locations
            || current.linked_projects != self.linked_projects
            || current.reference_groups != self.reference_groups
        {
            return Err("The saved Project files changed. Review the release again.".into());
        }
        Ok(())
    }
}

fn archive_directory(path: &Path) -> PathBuf {
    Path::new("project").join(path).components().collect()
}

struct Inventory<'a> {
    owner: &'a Path,
    library: Option<&'a BundledLibrary>,
    layout: Option<&'a Layout>,
    primary: bool,
    sdk: Option<BundledSdk>,
    sdk_registries: BTreeSet<String>,
    cancel: &'a AtomicBool,
    excluded_roots: Vec<PathBuf>,
    files: BTreeMap<PathBuf, File>,
    locations: BTreeMap<PathBuf, PathBuf>,
    bytes: usize,
    definitions: BTreeSet<PathBuf>,
    cargo: BTreeSet<PathBuf>,
    library_packages: crate::library_cargo::Packages,
    walked: BTreeSet<PathBuf>,
    notice_directories: BTreeSet<PathBuf>,
    entries: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LinkScope {
    Source,
    External,
    PinnedLibrary,
}

impl<'a> Inventory<'a> {
    fn new(owner: &'a Path, library: Option<&'a BundledLibrary>, cancel: &'a AtomicBool) -> Self {
        let excluded_roots = [
            crate::bindings::artifact_directory().ok(),
            Some(crate::state::state_directory()),
            Some(library::cache_directory()),
            std::env::var_os("CARGO_HOME").map(PathBuf::from),
            std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from),
        ]
        .into_iter()
        .flatten()
        .filter_map(|path| path.canonicalize().ok())
        .filter(|path| path.starts_with(owner) && path != owner)
        .collect();
        Self {
            owner,
            library,
            layout: None,
            primary: true,
            sdk: None,
            sdk_registries: BTreeSet::new(),
            cancel,
            excluded_roots,
            files: BTreeMap::new(),
            locations: BTreeMap::new(),
            bytes: 0,
            definitions: BTreeSet::new(),
            cargo: BTreeSet::new(),
            library_packages: Default::default(),
            walked: BTreeSet::new(),
            notice_directories: BTreeSet::new(),
            entries: 0,
        }
    }

    fn check_cancel(&self) -> Result<(), String> {
        if self.cancel.load(Ordering::Acquire) {
            return Err("Release source capture cancelled.".into());
        }
        Ok(())
    }

    fn base(&self) -> &Path {
        self.layout
            .map_or(self.owner, |layout| layout.base.as_path())
    }

    fn owns(&self, path: &Path) -> bool {
        if let Some(layout) = self.layout {
            layout.project_of(path) == Some(self.owner)
        } else {
            path.starts_with(self.owner)
        }
    }

    fn local_package(&self, path: &Path) -> Option<&Path> {
        if self.owns(path) {
            Some(self.owner)
        } else if self.primary
            && let Some(layout) = self.layout
            && layout.project_of(path).is_none()
        {
            layout.loose_root(path)
        } else {
            None
        }
    }

    fn root_for(&self, path: &Path) -> Result<&Path, String> {
        if let Some(sdk) = &self.sdk
            && sdk.location(path).is_some()
        {
            Ok(&sdk.source)
        } else if let Some(library) = self.library
            && path.starts_with(&library.source)
        {
            Ok(&library.source)
        } else if let Some(root) = self.local_package(path) {
            Ok(root)
        } else {
            Err(format!(
                "{} is outside the saved Project, its pinned Library, and the captured SDK.",
                path.display()
            ))
        }
    }

    fn relative(&self, path: &Path) -> Result<PathBuf, String> {
        let root = self.root_for(path)?;
        let relative = path
            .strip_prefix(root)
            .expect("release source root contains the path");
        if relative
            .components()
            .any(|part| !matches!(part, Component::Normal(name) if portable_name(name)))
            || self
                .excluded_roots
                .iter()
                .any(|root| path.starts_with(root))
        {
            return Err(format!(
                "{} is excluded from release source.",
                path.display()
            ));
        }
        Ok(
            if let Some(relative) = self.sdk.as_ref().and_then(|sdk| sdk.location(path)) {
                relative
            } else if let Some(library) = self.library
                && root == library.source
            {
                library.directory.join(relative)
            } else {
                path_in(self.base(), path)?.to_path_buf()
            },
        )
    }

    fn add(
        &mut self,
        path: &Path,
        limit: usize,
        expected: Option<SourceDigest>,
    ) -> Result<(), String> {
        self.check_cancel()?;
        let root = self.root_for(path)?;
        let relative = self.relative(path)?;
        if (root == self.owner && project::directory(path) != Some(self.owner))
            || path.canonicalize().ok().as_deref() != Some(path)
        {
            return Err(format!(
                "{} must be an ordinary file in the Project or its pinned Library.",
                path.display()
            ));
        }
        let check = |bytes: &[u8]| {
            if expected.is_some_and(|digest| digest != SourceDigest::capture(bytes)) {
                return Err(format!(
                    "{} changed during release source capture.",
                    path.display()
                ));
            }
            Ok(())
        };
        if let Some(captured) = self.files.get(&relative) {
            return check(&captured.bytes);
        }
        if self.files.len() >= MAX_FILES {
            return Err(format!("Release source exceeds {MAX_FILES} files."));
        }
        let bytes = file_io::read(path, limit.min(MAX_BYTES - self.bytes))
            .map_err(|error| format!("{}: {error}", path.display()))?;
        check(&bytes)?;
        let executable = executable(path)?;
        if let Some(parent) = path.parent() {
            let directories = parent
                .ancestors()
                .take_while(|path| path.starts_with(root))
                .map(Path::to_path_buf)
                .collect::<Vec<_>>();
            self.notice_directories.extend(directories);
        }
        self.bytes += bytes.len();
        self.locations.insert(path.to_path_buf(), relative.clone());
        self.files.insert(relative, File { bytes, executable });
        Ok(())
    }

    /// Check the authored spelling before following any raw reference.
    fn link(&self, declaring: &Path, value: &str) -> Result<PathBuf, String> {
        let root = self.root_for(declaring)?;
        self.link_in(declaring, value, root, LinkScope::Source)
    }

    fn external_link(&self, declaring: &Path, value: &str) -> Result<PathBuf, String> {
        let root = self.root_for(declaring)?;
        if root == self.owner
            || self
                .layout
                .and_then(|layout| layout.loose_root(declaring))
                .is_some_and(|package| package == root)
        {
            let path = self.link_in(declaring, value, self.base(), LinkScope::External)?;
            if self.local_package(&path).is_some()
                || self
                    .layout
                    .is_some_and(|layout| layout.admits_external_path(&path))
            {
                return Ok(path);
            }
            return Err(format!(
                "{} does not identify a captured definition or linked Project.",
                path.display()
            ));
        }
        self.link(declaring, value)
    }

    fn link_in(
        &self,
        declaring: &Path,
        value: &str,
        root: &Path,
        scope: LinkScope,
    ) -> Result<PathBuf, String> {
        let mut path = declaring
            .parent()
            .ok_or("Source has no directory.")?
            .to_path_buf();
        let invalid = || {
            format!(
                "{}: use an ordinary relative reference within its release source for {value}.",
                declaring.display()
            )
        };
        if value.is_empty() || value.contains('\\') || value.chars().any(char::is_control) {
            return Err(invalid());
        }
        for part in Path::new(value).components() {
            match part {
                Component::CurDir => {}
                Component::ParentDir if path != root => {
                    path.pop();
                }
                Component::Normal(name)
                    if portable_name(name)
                        || (scope == LinkScope::PinnedLibrary
                            && path == root
                            && name == library::BUNDLED_CACHE) =>
                {
                    path.push(name);
                    if scope == LinkScope::Source {
                        if self.root_for(&path)? != root {
                            return Err(invalid());
                        }
                        self.relative(&path)?;
                    }
                    let info = path
                        .symlink_metadata()
                        .map_err(|error| format!("{}: {error}", path.display()))?;
                    if !info.is_dir() && !info.is_file() {
                        return Err(invalid());
                    }
                }
                _ => return Err(invalid()),
            }
        }
        Ok(path)
    }

    fn manifest_references(&self, manifest: &Path) -> Result<(), String> {
        let file = &self.files[&self.relative(manifest)?];
        let text = std::str::from_utf8(&file.bytes).map_err(|error| error.to_string())?;
        let syntax = format::xml::Syntax::parse(text).map_err(|error| error.to_string())?;
        for element in syntax.elements() {
            let field = match element.name() {
                "project" => "entry",
                "definition" => "path",
                _ => continue,
            };
            let path = element
                .attribute(field)
                .ok_or("A saved Project source path is missing.")?;
            self.link(manifest, path.value())?;
        }
        Ok(())
    }

    fn capture_project(&mut self, project: &Project, layout: &Layout) -> Result<(), String> {
        self.check_cancel()?;
        self.add(&project.manifest, format::MAX_BYTES, Some(project.revision))?;
        self.manifest_references(&project.manifest)?;
        for source in layout.definitions.values() {
            if self.local_package(&source.path).is_some()
                && library::bundled_snapshot(&source.path).is_none()
            {
                self.capture_definition(source)?;
            }
        }
        for asset in &layout.assets {
            if self.local_package(asset).is_some() && library::bundled_snapshot(asset).is_none() {
                self.add(asset, imported::MAX_SOURCE_BYTES, None)?;
            }
        }
        if let (Some(pin), Some(bundled)) = (&project.library, self.library) {
            let index = library::Index::scan(&bundled.source)?;
            for uid in pin.definitions.values() {
                let path = &index.by_uid(uid)?.1.path;
                if self.definitions.contains(path) {
                    continue;
                }
                let root = resolution::resolve(path)?;
                root.require_valid()?;
                crate::assets::mount_frames::exchange_graph(&root, self.cancel)?.require_valid()?;
                for source in root.definitions.values() {
                    self.capture_definition(source)?;
                }
                for asset in &root.assets {
                    self.add(asset, imported::MAX_SOURCE_BYTES, None)?;
                }
            }
        }
        self.read_cargo()?;
        self.read_sdk(&project.entry)?;
        self.read_notices()?;
        self.check_cancel()
    }

    fn capture_definition(&mut self, source: &DefinitionSource) -> Result<(), String> {
        self.add(
            &source.path,
            format::MAX_BYTES,
            Some(source.document.digest()),
        )?;
        if self.definitions.insert(source.path.clone()) {
            self.inspect_definition(source)?;
        }
        Ok(())
    }

    fn inspect_definition(&mut self, source: &DefinitionSource) -> Result<(), String> {
        let definition = source.document.definition();
        let local = |reference: &Reference| match reference {
            Reference::Owned(path) => self.link(&source.path, path).map(|_| ()),
            Reference::External(path) => self.external_link(&source.path, path).map(|_| ()),
            Reference::Library(_) => Ok(()),
        };
        for child in definition.children() {
            local(&child.reference)?;
            if let Some(package) = &child.package_entry {
                self.external_link(&source.path, package)?;
            }
        }
        if let Some(integration) = definition.integration() {
            for behavior in &integration.behaviors {
                if let ProgramCode::Behavior(reference) = &behavior.code {
                    local(reference)?;
                }
            }
        }
        let mut cargo = Vec::new();
        match definition {
            Definition::Assembly(assembly) => {
                for path in assembly
                    .solids
                    .iter()
                    .filter_map(|solid| solid.geometry.external_asset())
                {
                    self.link(&source.path, path)?;
                }
                if let Some(driver) = &assembly.integration.driver {
                    cargo.push(self.link(&source.path, &driver.manifest)?);
                }
                if assembly.integration.controller_program().is_some() {
                    cargo.push(self.link(&source.path, "controller/Cargo.toml")?);
                }
            }
            Definition::Behavior { .. } => cargo.push(self.link(&source.path, "Cargo.toml")?),
            Definition::Scenario(scenario) => {
                if let Some(template) = &scenario.template {
                    match &template.reference {
                        SceneReference::Local(path) => {
                            self.external_link(&source.path, path)?;
                        }
                        SceneReference::Library(_) => {}
                    }
                }
                for template in &scenario.spawn_templates {
                    self.external_link(&source.path, &template.path)?;
                }
                if let Some(program) = &scenario.program {
                    cargo.push(self.link(&source.path, &program.manifest)?);
                }
            }
            Definition::Scene(_) => {}
        }
        self.cargo.extend(cargo);
        Ok(())
    }

    fn read_cargo(&mut self) -> Result<(), String> {
        let mut visited = BTreeSet::new();
        while let Some(manifest) = self.cargo.pop_first() {
            self.check_cancel()?;
            if !visited.insert(manifest.clone()) {
                continue;
            }
            if visited.len() > MAX_PACKAGES {
                return Err(format!(
                    "Release source exceeds {MAX_PACKAGES} Cargo packages."
                ));
            }
            self.add(&manifest, format::MAX_BYTES, None)?;
            let contents = &self.files[&self.relative(&manifest)?].bytes;
            let document = parse_manifest(&manifest, contents)?;
            let directory = manifest
                .parent()
                .ok_or("Cargo manifest has no directory.")?;
            self.inspect_cargo(&manifest, &document)?;
            if document.get("package").is_some_and(Item::is_table_like) {
                self.walk_package(directory)?;
                for input in native_inputs::declared(&manifest, &document)? {
                    self.add_native_input(&input)?;
                }
            } else {
                let lock = directory.join("Cargo.lock");
                if lock.symlink_metadata().is_ok() {
                    self.add(&lock, MAX_BYTES, None)?;
                }
            }
        }
        Ok(())
    }

    fn add_native_input(&mut self, input: &native_inputs::Input) -> Result<(), String> {
        self.check_cancel()?;
        let relative = self.relative(&input.path)?;
        if let Some(file) = self.files.get(&relative) {
            return input.verify(&file.bytes);
        }
        if self.files.len() >= MAX_FILES || input.bytes > MAX_BYTES - self.bytes {
            return Err("Native inputs exceed the release file or byte limit.".into());
        }
        let source = input.materialize(self.cancel)?;
        let bytes = input.read(&source)?;
        self.bytes += bytes.len();
        self.locations.insert(input.path.clone(), relative.clone());
        self.files.insert(
            relative,
            File {
                bytes,
                executable: false,
            },
        );
        Ok(())
    }

    fn read_sdk(&mut self, context: &Path) -> Result<(), String> {
        for registry in std::mem::take(&mut self.sdk_registries) {
            let Some((source, version)) = sdk_override(SDK_PACKAGE, &registry, context)? else {
                continue;
            };
            // A crate already reached by a Project's authored path dependency keeps its original location.
            if self.walked.contains(&source) {
                continue;
            }
            self.cargo.insert(source.join("Cargo.toml"));
            let directory = path_in(self.base(), self.owner)?.join(RELEASE_SDK_DIR);
            self.sdk = Some(BundledSdk {
                version,
                directory,
                source,
            });
            return self.read_cargo();
        }
        Ok(())
    }

    fn inspect_cargo(&mut self, manifest: &Path, document: &DocumentMut) -> Result<(), String> {
        self.dependencies(manifest, document.as_table())?;
        if let Some(workspace) = document.get("workspace").and_then(Item::as_table_like) {
            for group in ["members", "default-members"] {
                if let Some(members) = workspace.get(group).and_then(Item::as_array) {
                    for member in members {
                        let path = member
                            .as_str()
                            .ok_or("Cargo workspace member must be a path.")?;
                        if path.contains(['*', '?', '[', ']']) {
                            return Err(format!(
                                "{}: release source needs an explicit local Cargo workspace member for {path}.",
                                manifest.display()
                            ));
                        }
                        self.cargo_directory(manifest, path, LinkScope::Source)?;
                    }
                }
            }
        } else if let Some(path) = document
            .get("package")
            .and_then(|package| package.get("workspace"))
            .and_then(Item::as_str)
        {
            self.cargo_directory(manifest, path, LinkScope::Source)?;
        } else if let Some(workspace) = self.inherited_workspace(manifest)? {
            self.cargo.insert(workspace);
        } else if inherits_workspace(document.as_table()) {
            return Err(format!(
                "{}: include the inherited Cargo workspace inside the Project before creating a release.",
                manifest.display()
            ));
        }
        if let Some(package) = document.get("package").and_then(Item::as_table_like) {
            for field in ["build", "readme", "license-file"] {
                if let Some(path) = package.get(field).and_then(Item::as_str) {
                    let path = self.link(manifest, path)?;
                    self.add(&path, MAX_BYTES, None)?;
                }
            }
        }
        for kind in ["lib", "bin", "example", "test", "bench"] {
            if let Some(target) = document.get(kind) {
                if let Some(target) = target.as_table_like() {
                    self.target_source(manifest, target)?;
                } else if let Some(targets) = target.as_array_of_tables() {
                    for target in targets {
                        self.target_source(manifest, target)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn target_source(&mut self, manifest: &Path, target: &dyn TableLike) -> Result<(), String> {
        if let Some(path) = target.get("path").and_then(Item::as_str) {
            let path = self.link(manifest, path)?;
            self.add(&path, MAX_BYTES, None)?;
        }
        Ok(())
    }

    fn dependencies(&mut self, manifest: &Path, table: &dyn TableLike) -> Result<(), String> {
        for name in [
            "dependencies",
            "dev-dependencies",
            "build-dependencies",
            "replace",
        ] {
            if let Some(group) = table.get(name).and_then(Item::as_table_like) {
                self.dependency_group(manifest, group)?;
            }
        }
        if let Some(targets) = table.get("target").and_then(Item::as_table_like) {
            for target in targets.iter().filter_map(|(_, item)| item.as_table_like()) {
                self.dependencies(manifest, target)?;
            }
        }
        if let Some(patches) = table.get("patch").and_then(Item::as_table_like) {
            for patch in patches.iter().filter_map(|(_, item)| item.as_table_like()) {
                self.dependency_group(manifest, patch)?;
            }
        }
        if let Some(workspace) = table.get("workspace").and_then(Item::as_table_like) {
            self.dependencies(manifest, workspace)?;
        }
        Ok(())
    }

    fn dependency_group(&mut self, manifest: &Path, group: &dyn TableLike) -> Result<(), String> {
        for (alias, dependency) in group.iter() {
            if crate::library_cargo::requested(dependency) {
                let library = self.library.ok_or_else(|| {
                    format!(
                        "{} requires a Project Library pin to use {alias}.",
                        manifest.display()
                    )
                })?;
                let pinned = self.library_packages.resolve_in_snapshot(
                    &library.release,
                    &library.source,
                    alias,
                    dependency,
                )?;
                self.cargo.insert(pinned);
            } else if let Some(path) = dependency.get("path").and_then(Item::as_str) {
                self.cargo_directory(manifest, path, LinkScope::PinnedLibrary)?;
            } else if self.sdk.is_none()
                && dependency_package(alias, dependency) == SDK_PACKAGE
                && (dependency.is_str() || dependency.get("version").is_some_and(Item::is_str))
                && dependency.get("git").is_none()
            {
                let registry = dependency
                    .get("registry")
                    .and_then(Item::as_str)
                    .unwrap_or(DEFAULT_REGISTRY);
                self.sdk_registries.insert(registry.to_owned());
            }
            if dependency
                .get("git")
                .and_then(Item::as_str)
                .is_some_and(|url| url.starts_with("file:") || Path::new(url).is_absolute())
            {
                return Err(format!(
                    "{}: a local Git dependency cannot be relocated with this Project.",
                    manifest.display()
                ));
            }
        }
        Ok(())
    }

    fn cargo_directory(
        &mut self,
        manifest: &Path,
        value: &str,
        scope: LinkScope,
    ) -> Result<(), String> {
        let directory = self.link(manifest, value).or_else(|error| {
            let Some(library) = self.library.filter(|_| scope == LinkScope::PinnedLibrary) else {
                return Err(error);
            };
            if self.root_for(manifest)? != self.owner || !library.source.starts_with(self.owner) {
                return Err(error);
            }
            // Copied Scenarios and pinned Behaviors must compile with the same Cargo package.
            // Allow the Project to reference only its exact bundled Library by relative path.
            let directory = self.link_in(manifest, value, self.owner, LinkScope::PinnedLibrary)?;
            if self.root_for(&directory)? != library.source {
                return Err(error);
            }
            self.relative(&directory)?;
            Ok(directory)
        })?;
        let candidate = directory.join("Cargo.toml");
        if !candidate
            .symlink_metadata()
            .is_ok_and(|metadata| metadata.is_file())
        {
            return Err(format!(
                "{} must name an ordinary local Cargo manifest.",
                candidate.display()
            ));
        }
        self.cargo.insert(candidate);
        Ok(())
    }

    fn inherited_workspace(&self, manifest: &Path) -> Result<Option<PathBuf>, String> {
        let root = self.root_for(manifest)?;
        let directory = manifest
            .parent()
            .ok_or("Cargo manifest has no directory.")?;
        for ancestor in directory
            .ancestors()
            .skip(1)
            .take_while(|path| path.starts_with(root))
        {
            let candidate = ancestor.join("Cargo.toml");
            match candidate.symlink_metadata() {
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(format!("{}: {error}", candidate.display())),
                Ok(_) => {}
            }
            let bytes = file_io::read(&candidate, format::MAX_BYTES)
                .map_err(|error| format!("{}: {error}", candidate.display()))?;
            if parse_manifest(&candidate, &bytes)?
                .get("workspace")
                .is_some()
            {
                return Ok(Some(candidate));
            }
        }
        Ok(None)
    }

    fn walk_package(&mut self, directory: &Path) -> Result<(), String> {
        self.check_cancel()?;
        if !self.walked.insert(directory.to_path_buf()) {
            return Ok(());
        }
        let root = self.root_for(directory)?.to_path_buf();
        let depth = directory
            .strip_prefix(&root)
            .expect("release source root contains the package")
            .components()
            .count();
        if depth > resolution::MAX_DEPTH {
            return Err("Cargo source directory nesting exceeds the release limit.".into());
        }
        for entry in
            fs::read_dir(directory).map_err(|error| format!("{}: {error}", directory.display()))?
        {
            self.check_cancel()?;
            self.entries += 1;
            if self.entries > 2 * MAX_FILES {
                return Err("Cargo package directory inventory exceeds the release limit.".into());
            }
            let entry = entry.map_err(|error| error.to_string())?;
            let path = entry.path();
            if self.relative(&path).is_err() || project::is_dependency_lock_directory(&path) {
                continue;
            }
            let kind = entry.file_type().map_err(|error| error.to_string())?;
            if kind.is_dir() {
                if self.root_for(&path).ok() == Some(root.as_path())
                    && (root != self.owner
                        || project::directory(&path.join("Cargo.toml")) == Some(self.owner))
                {
                    self.walk_package(&path)?;
                }
            } else if kind.is_file() {
                self.add(&path, MAX_BYTES, None)?;
            } else {
                return Err(format!(
                    "{} must be an ordinary Cargo package file.",
                    path.display()
                ));
            }
        }
        Ok(())
    }

    fn read_notices(&mut self) -> Result<(), String> {
        for directory in std::mem::take(&mut self.notice_directories) {
            let library_directory = self
                .library
                .is_some_and(|library| directory.starts_with(&library.source));
            let entries = fs::read_dir(&directory)
                .map_err(|error| format!("{}: {error}", directory.display()))?;
            for entry in entries {
                self.check_cancel()?;
                let entry = entry.map_err(|error| format!("{}: {error}", directory.display()))?;
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                let stem = name.split(['.', '-']).next().unwrap_or(name);
                let notice = matches!(stem, "LICENSE" | "COPYING" | "NOTICE");
                let provenance =
                    library_directory && matches!(name, "provenance.json" | "SHA256SUMS");
                if notice || provenance {
                    self.add(&entry.path(), format::MAX_BYTES, None)?;
                }
            }
        }
        Ok(())
    }
}

fn path_in<'a>(base: &Path, path: &'a Path) -> Result<&'a Path, String> {
    let relative = path
        .strip_prefix(base)
        .map_err(|_| format!("{} is outside the release layout.", path.display()))?;
    if relative
        .components()
        .any(|part| !matches!(part, Component::Normal(name) if portable_name(name)))
    {
        return Err(format!(
            "{} cannot be represented in a portable release.",
            path.display()
        ));
    }
    Ok(relative)
}

fn parse_manifest(path: &Path, bytes: &[u8]) -> Result<DocumentMut, String> {
    std::str::from_utf8(bytes)
        .map_err(|error| format!("{}: {error}", path.display()))?
        .parse()
        .map_err(|error| format!("{}: {error}", path.display()))
}

fn inherits_workspace(table: &dyn TableLike) -> bool {
    table.get("workspace").and_then(Item::as_bool) == Some(true)
        || table
            .iter()
            .any(|(_, item)| item.as_table_like().is_some_and(inherits_workspace))
}

fn portable_name(name: &OsStr) -> bool {
    name.to_str().is_some_and(|name| {
        !name.starts_with('.')
            && !name.contains('\\')
            && !name.chars().any(char::is_control)
            && ![
                "target",
                "cache",
                "build-cache",
                "credentials",
                "credentials.toml",
                "credentials.json",
            ]
            .iter()
            .any(|excluded| name.eq_ignore_ascii_case(excluded))
    })
}

pub(super) fn executable(path: &Path) -> Result<bool, String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let metadata = path
            .symlink_metadata()
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if !metadata.is_file() {
            return Err(format!(
                "{} must be an ordinary source file.",
                path.display()
            ));
        }
        Ok(metadata.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_released_library_asset_carries_its_upstream_license_and_provenance() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().canonicalize().unwrap();
        let owner = root.join("project");
        let source = root.join("library");
        let assets = source.join("components/arm/assets");
        fs::create_dir(&owner).unwrap();
        fs::create_dir_all(&assets).unwrap();
        for path in [
            source.join("LICENSE"),
            source.join("NOTICE.md"),
            assets.join("arm.glb"),
            assets.join("LICENSE.upstream"),
            assets.join("provenance.json"),
            assets.join("SHA256SUMS"),
            assets.join("unused.glb"),
        ] {
            fs::write(&path, path.file_name().unwrap().as_encoded_bytes()).unwrap();
        }
        let release = library::Release::new("v0.1.0", &"a".repeat(40)).unwrap();
        let library = BundledLibrary {
            directory: release
                .directory(Path::new(library::BUNDLED_CACHE))
                .join("source"),
            release,
            source,
        };
        let cancel = AtomicBool::new(false);
        let mut inventory = Inventory::new(&owner, Some(&library), &cancel);
        inventory
            .add(&assets.join("arm.glb"), MAX_BYTES, None)
            .unwrap();
        inventory.read_notices().unwrap();

        for path in [
            "LICENSE",
            "NOTICE.md",
            "components/arm/assets/LICENSE.upstream",
            "components/arm/assets/provenance.json",
            "components/arm/assets/SHA256SUMS",
        ] {
            let key = library.directory.join(path);
            assert_eq!(
                inventory.files[&key].bytes,
                fs::read(library.source.join(path)).unwrap()
            );
        }
        assert!(
            !inventory
                .files
                .contains_key(&library.directory.join("components/arm/assets/unused.glb"))
        );
    }

    #[test]
    fn release_keeps_project_links_and_loose_participants_relative_after_extraction() {
        let temporary = tempfile::tempdir().unwrap();
        let folder = temporary.path().canonicalize().unwrap();
        let project_folder = folder.join("layout/projects/indicator");
        let peer = folder.join("layout/fixtures/peer");
        let loose = folder.join("layout/fixtures/loose");
        let write = |path: &Path, content: &str| {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        };
        write(
            &project_folder.join("project.xml"),
            r#"<project schema="1" uid="uid://i5duor2hi5duor2hi5duor2hi4" name="Portable" entry="scene.xml"><definition path="scene.xml"/><definition path="system.xml"/></project>"#,
        );
        write(
            &project_folder.join("system.xml"),
            r#"<system schema="1" uid="uid://jrgeytcmjrgeytcmjrgeytcmjq"/>"#,
        );
        let scene = r#"<scene schema="1" uid="uid://lpev5dagkvkz3jubb3f6cpbkge"><include id="peer" ownership="external" path="../../fixtures/peer/project.xml" uid="uid://5kxlp5nn345u4vx2izkwd6wbve" placement="free"/><include id="loose" ownership="external" path="../../fixtures/loose/component.xml" uid="uid://djwhigjvffdnlatgdfwp5dkmoq" placement="free"/></scene>"#;
        write(&project_folder.join("scene.xml"), scene);
        write(
            &peer.join("project.xml"),
            r#"<project schema="1" uid="uid://xumotjjoirhz3nu4ecsw55vrs4" name="Peer" entry="system.xml"><definition path="system.xml"/><definition path="component.xml"/></project>"#,
        );
        write(
            &peer.join("system.xml"),
            r#"<system schema="1" uid="uid://5kxlp5nn345u4vx2izkwd6wbve"><include id="body" ownership="owned" path="component.xml"/><primary child="body"/></system>"#,
        );
        write(
            &peer.join("component.xml"),
            r#"<component schema="1" uid="uid://jbeeqscijbeeqscijbeeqscija"><solid id="body" geometry="box" size="0.2 0.2 0.2"/></component>"#,
        );
        write(&peer.join("LICENSE"), "Fixture license text");
        write(&peer.join(".env"), "Fixture excluded from the release");
        write(
            &loose.join("component.xml"),
            r#"<component schema="1" uid="uid://djwhigjvffdnlatgdfwp5dkmoq"><solid id="shape" geometry="box" size="0.2 0.2 0.2"/></component>"#,
        );

        let project = Project::open(&project_folder).unwrap();
        let cancel = AtomicBool::new(false);
        let capture = Snapshot::capture(&project, &cancel).unwrap();
        assert_eq!(
            capture.project_manifest,
            Path::new("projects/indicator/project.xml")
        );
        assert_eq!(capture.linked_projects.len(), 1);
        assert_eq!(
            capture.linked_projects[0].manifest,
            Path::new("fixtures/peer/project.xml")
        );
        assert_eq!(capture.bytes_for(&project.entry), Some(scene.as_bytes()));
        assert_eq!(
            capture.bytes_for(&peer.join("LICENSE")),
            Some(b"Fixture license text".as_slice())
        );
        assert!(!capture.locations.contains_key(&peer.join(".env")));

        let peer_directory = PathBuf::from("project/fixtures/peer");
        let loose_directory = PathBuf::from("project/fixtures/loose");
        assert_eq!(capture.reference_groups[&peer_directory], "Peer");
        assert_eq!(capture.reference_groups[&loose_directory], "loose");
        assert_eq!(
            capture.dependencies(&resolution::resolve(&project.entry).unwrap()),
            BTreeSet::from([peer_directory.clone(), loose_directory])
        );
        assert!(
            capture
                .dependencies(&resolution::resolve(project.require_system().unwrap()).unwrap())
                .is_empty()
        );
        let mut omitted = super::super::reference::select(&capture, &[peer_directory]).unwrap();
        let hidden = capture
            .files
            .iter()
            .filter_map(|(path, file)| {
                let path = Path::new("project").join(path);
                super::super::reference::omit(&capture, &mut omitted, &path, file).then_some(path)
            })
            .collect::<BTreeSet<_>>();
        assert_eq!(
            hidden,
            ["LICENSE", "component.xml", "project.xml", "system.xml"]
                .map(|file| Path::new("project/fixtures/peer").join(file))
                .into()
        );

        let extracted = folder.join("extracted");
        for (path, file) in &capture.files {
            let path = extracted.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, &file.bytes).unwrap();
        }
        let project = Project::open(extracted.join(&capture.project_manifest)).unwrap();
        let root = resolution::resolve(&project.entry).unwrap();
        root.require_valid().unwrap();
        assert!(
            root.definitions
                .contains_key(&extracted.join("fixtures/peer/system.xml"))
        );
        assert!(
            root.definitions
                .contains_key(&extracted.join("fixtures/loose/component.xml"))
        );
        let recaptured = Snapshot::capture(&project, &cancel).unwrap();
        assert!(capture.files == recaptured.files);
        write(&peer.join("LICENSE"), "Changed after review");
        assert!(capture.require_current(&cancel).is_err());
    }

    #[test]
    fn archived_sdk_resolves_versioned_dependencies_and_captures_only_the_package_closure() {
        let temporary = tempfile::tempdir().unwrap();
        let owner = temporary.path().canonicalize().unwrap();
        let context = owner.join("system.xml");
        let archive = owner.join(RELEASE_SDK_DIR);
        let sdk = archive.clone();
        let macros = archive.join("macros");
        let write = |path: &Path, content: &str| {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        };
        write(&owner.join("project.xml"), "<project/>");
        let application = owner.join("app/Cargo.toml");
        write(
            &application,
            "[package]\nname = 'app'\nversion = '0.1.0'\n[dependencies]\nphoxal = '=1.0.0-alpha.1'\n",
        );
        write(
            &sdk.join("Cargo.toml"),
            "[workspace]\nmembers = ['macros']\n[workspace.package]\nversion = '1.0.0-alpha.1'\n[workspace.dependencies]\nphoxal-macros = { path = 'macros' }\n[package]\nname = 'phoxal'\nversion.workspace = true\n[dependencies]\nphoxal-macros.workspace = true\n",
        );
        write(
            &sdk.join("src/lib.rs"),
            "pub const TEST_VERSION: &str = \"test\";\n",
        );
        write(
            &macros.join("Cargo.toml"),
            "[package]\nname = 'phoxal-macros'\nversion.workspace = true\n",
        );
        write(&macros.join("src/lib.rs"), "pub struct Fixture;\n");
        write(&archive.join("LICENSE"), "Fixture license text");
        write(
            &owner.join("unrelated.txt"),
            "Outside the SDK package closure",
        );
        write(&sdk.join("target/generated"), "Build cache data");

        let cancel = AtomicBool::new(false);
        let mut inventory = Inventory::new(&owner, None, &cancel);
        inventory.cargo.insert(application);
        inventory.read_cargo().unwrap();
        assert_eq!(
            sdk_override(SDK_PACKAGE, DEFAULT_REGISTRY, &context).unwrap(),
            Some((sdk.clone(), "1.0.0-alpha.1".into()))
        );
        inventory.read_sdk(&context).unwrap();
        inventory.read_notices().unwrap();
        for path in [
            sdk.join("src/lib.rs"),
            macros.join("src/lib.rs"),
            archive.join("LICENSE"),
        ] {
            let relative = path.strip_prefix(&owner).unwrap();
            assert_eq!(inventory.files[relative].bytes, fs::read(&path).unwrap());
        }
        for excluded in ["unrelated.txt", "target/generated"] {
            assert!(
                !inventory
                    .files
                    .contains_key(&Path::new(RELEASE_SDK_DIR).join(excluded))
            );
        }
        fs::remove_file(sdk.join("Cargo.toml")).unwrap();
        assert!(
            sdk_override(SDK_PACKAGE, DEFAULT_REGISTRY, &context)
                .unwrap_err()
                .contains("bundled Phoxal SDK is incomplete")
        );
    }

    #[test]
    fn release_captures_pinned_library_sources_and_licenses() {
        let temporary = tempfile::tempdir().unwrap();
        let owner = temporary.path().canonicalize().unwrap();
        let release =
            library::Release::new("v1.2.3", "0123456789abcdef0123456789abcdef01234567").unwrap();
        let directory = release
            .directory(Path::new(library::BUNDLED_CACHE))
            .join("source");
        let source = owner.join(&directory);
        let write = |path: &Path, content: &str| {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        };
        write(
            &owner.join("project.xml"),
            r#"<project schema="1" uid="uid://i5duor2hi5duor2hi5duor2hi4" name="Portable" entry="system.xml"><definition path="system.xml"/><library release="v1.2.3" commit="0123456789abcdef0123456789abcdef01234567"><dependency id="base" uid="uid://jbeeqscijbeeqscijbeeqscija"/><dependency id="spare" uid="uid://djwhigjvffdnlatgdfwp5dkmoq"/></library></project>"#,
        );
        write(
            &owner.join("system.xml"),
            r#"<system schema="1" uid="uid://jrgeytcmjrgeytcmjrgeytcmjq"><include id="base" label="Base" ownership="library" dependency="base"/></system>"#,
        );
        write(
            &source.join("base/component.xml"),
            r#"<component schema="1" version="1.0.0" uid="uid://jbeeqscijbeeqscijbeeqscija"><include id="part" label="Part" ownership="owned" path="part/component.xml"/></component>"#,
        );
        write(
            &source.join("base/part/component.xml"),
            r#"<component schema="1" version="1.0.0" uid="uid://lpev5dagkvkz3jubb3f6cpbkge"><solid id="shape" geometry="box" size="0.2 0.2 0.2"/></component>"#,
        );
        write(
            &source.join("spare/component.xml"),
            r#"<component schema="1" version="1.0.0" uid="uid://djwhigjvffdnlatgdfwp5dkmoq"/>"#,
        );
        write(&source.join("LICENSE"), "Fixture license text");
        write(&source.join("unrelated.txt"), "Outside the pinned closure");

        let project = Project::open(&owner).unwrap();
        project.validate_library().unwrap();
        let cancel = AtomicBool::new(false);
        let snapshot = Snapshot::capture(&project, &cancel).unwrap();
        let bundled = snapshot.library.as_ref().unwrap();
        assert_eq!(bundled.release, release);
        assert_eq!(bundled.directory, directory);
        for path in [
            "base/component.xml",
            "base/part/component.xml",
            "spare/component.xml",
            "LICENSE",
        ] {
            let original = fs::read(source.join(path)).unwrap();
            assert_eq!(
                snapshot.bytes_for(&source.join(path)),
                Some(original.as_slice())
            );
            assert_eq!(snapshot.files[&directory.join(path)].bytes, original);
        }
        assert!(
            !snapshot
                .files
                .contains_key(&directory.join("unrelated.txt"))
        );
        snapshot.require_current(&cancel).unwrap();
        write(&source.join("LICENSE"), "Changed after review");
        assert!(snapshot.require_current(&cancel).is_err());
    }

    #[test]
    fn release_admits_cargo_dependencies_from_only_the_exact_bundled_library() {
        let temporary = tempfile::tempdir().unwrap();
        let owner = temporary.path().canonicalize().unwrap();
        let pinned =
            library::Release::new("v1.2.3", "0123456789abcdef0123456789abcdef01234567").unwrap();
        let foreign =
            library::Release::new("v1.2.3", "fedcba9876543210fedcba9876543210fedcba98").unwrap();
        let write = |path: &Path, content: &str| {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        };
        write(
            &owner.join("project.xml"),
            &format!(
                r#"<project schema="1" uid="uid://i5duor2hi5duor2hi5duor2hi4" name="Portable" entry="system.xml">
  <definition path="system.xml"/>
  <definition path="component.xml"/>
  <definition path="environment.scene.xml"/>
  <definition path="verify.scenario.xml"/>
  <library release="{}" commit="{}"/>
</project>"#,
                pinned.tag(),
                pinned.commit(),
            ),
        );
        write(
            &owner.join("system.xml"),
            r#"<system schema="1" uid="uid://jrgeytcmjrgeytcmjrgeytcmjq"><include id="part" ownership="owned" path="component.xml"/><primary child="part"/></system>"#,
        );
        write(
            &owner.join("component.xml"),
            r#"<component schema="1" uid="uid://jbeeqscijbeeqscijbeeqscija"><solid id="shape" geometry="box" size="0.2 0.2 0.2"/><primary body="shape"/></component>"#,
        );
        write(
            &owner.join("environment.scene.xml"),
            r#"<scene schema="1" uid="uid://lpev5dagkvkz3jubb3f6cpbkge"/>"#,
        );
        write(
            &owner.join("verify.scenario.xml"),
            r#"<scenario schema="1" uid="uid://djwhigjvffdnlatgdfwp5dkmoq">
  <template path="environment.scene.xml" uid="uid://lpev5dagkvkz3jubb3f6cpbkge"/>
  <include id="subject" ownership="owned" path="system.xml" uid="uid://jrgeytcmjrgeytcmjrgeytcmjq" placement="free"/>
  <program id="verify" manifest="tests/verify/Cargo.toml" timeout_ns="2000000000"/>
</scenario>"#,
        );
        let package = |release: &library::Release| {
            release
                .directory(Path::new(library::BUNDLED_CACHE))
                .join("source/rust/api")
        };
        for release in [&pinned, &foreign] {
            let directory = owner.join(package(release));
            write(
                &directory.join("Cargo.toml"),
                "[package]\nname = 'shared-api'\nversion = '0.1.0'\npublish = false\n",
            );
            write(&directory.join("src/lib.rs"), "pub struct Shared;\n");
        }
        let relative = |release: &library::Release| {
            format!(
                "../../{}/{}/{}/source/rust/api",
                library::BUNDLED_CACHE,
                release.tag(),
                release.commit(),
            )
        };
        let manifest = owner.join("tests/verify/Cargo.toml");
        write(
            &manifest.with_file_name("src").join("lib.rs"),
            "pub struct Verify;\n",
        );
        let application = "[package]\nname = 'verify'\nversion = '0.1.0'\npublish = false\n";
        let with_dependency = |release: &library::Release| {
            format!(
                "{application}[dependencies]\nshared-api = {{ path = '{}' }}\n",
                relative(release),
            )
        };
        let original = with_dependency(&pinned);
        write(&manifest, &original);
        let project = Project::open(&owner).unwrap();
        let cancel = AtomicBool::new(false);
        let captured = Snapshot::capture(&project, &cancel).unwrap();
        assert_eq!(captured.library.as_ref().unwrap().release, pinned);
        assert_eq!(captured.bytes_for(&manifest), Some(original.as_bytes()));
        assert_eq!(
            captured.files[&package(&pinned).join("src/lib.rs")].bytes,
            b"pub struct Shared;\n",
        );
        assert!(
            !captured
                .files
                .contains_key(&package(&foreign).join("src/lib.rs")),
        );

        let git_dependency = |release: &library::Release| {
            format!(
                "{application}[dependencies]\nshared-api = {{ git = '{}', rev = '{}' }}\n",
                crate::library_cargo::REPOSITORY,
                release.commit(),
            )
        };
        let exact_git = git_dependency(&pinned);
        write(&manifest, &exact_git);
        let captured = Snapshot::capture(&project, &cancel).unwrap();
        assert_eq!(captured.bytes_for(&manifest), Some(exact_git.as_bytes()));
        assert_eq!(
            captured.files[&package(&pinned).join("src/lib.rs")].bytes,
            b"pub struct Shared;\n",
        );
        write(&manifest, &git_dependency(&foreign));
        let error = Snapshot::capture(&project, &cancel).err().unwrap();
        assert!(error.contains(pinned.commit()), "{error}");

        write(&manifest, &with_dependency(&foreign));
        let error = Snapshot::capture(&project, &cancel)
            .err()
            .expect("a dependency into a different bundled commit must be rejected");
        assert!(error.contains(&relative(&foreign)), "{error}");
        write(
            &manifest,
            &format!(
                "{application}[lib]\npath = '{}/src/lib.rs'\n",
                relative(&pinned)
            ),
        );
        let error = Snapshot::capture(&project, &cancel)
            .err()
            .expect("a Cargo target source may not cross into even the pinned Library");
        assert!(error.contains(&relative(&pinned)), "{error}");

        let pinned_path = relative(&pinned);
        for (relationship, manifest_contents) in [
            (
                "package.workspace",
                format!("{application}workspace = '{pinned_path}'\n"),
            ),
            (
                "workspace.members",
                format!("{application}[workspace]\nmembers = ['{pinned_path}']\n"),
            ),
            (
                "workspace.default-members",
                format!("{application}[workspace]\ndefault-members = ['{pinned_path}']\n"),
            ),
        ] {
            write(&manifest, &manifest_contents);
            let error = Snapshot::capture(&project, &cancel)
                .err()
                .unwrap_or_else(|| panic!("a Cargo {relationship} path must stay in the Project"));
            assert!(error.contains(&pinned_path), "{relationship}: {error}");
        }
    }
}
