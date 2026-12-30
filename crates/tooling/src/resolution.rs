//! Inert path-based closure and occurrence provenance. No compiler or execution dependencies.
use crate::{
    model::identity::{DefinitionUid, InstanceId, ObjectId, SourceDigest},
    resources::Origin,
    source::{
        BATTERY_CHARGE_PARAMETER, Definition, DefinitionVersion, Driver, DriverConfiguration,
        Environment, Include, Issue, Kind, Placement, Pose, Program, ProgramCode, Reference,
        RelativeOccurrencePath, SourceDocument, SourceLink, SpawnTemplate, SystemHost,
        is_battery_parameter,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read as _,
    path::{Path, PathBuf},
    sync::Arc,
};

pub const MAX_DEFINITIONS: usize = 512;
pub const MAX_OCCURRENCES: usize = 4096;
pub const MAX_DEPTH: usize = 128;
pub type Overlay = BTreeMap<PathBuf, Arc<SourceDocument>>;
#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub path: PathBuf,
    pub issue: Issue,
}
impl core::fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}:{}", self.path.display(), self.issue.diagnostic)
    }
}
impl core::error::Error for Diagnostic {}
#[derive(Clone, Debug)]
pub struct DefinitionSource {
    pub path: PathBuf,
    pub package: PathBuf,
    pub document: Arc<SourceDocument>,
    pub editable: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct OccurrencePath {
    pub root: DefinitionUid,
    pub instances: Vec<InstanceId>,
}
#[derive(Clone, Debug)]
pub struct Occurrence {
    pub path: OccurrencePath,
    pub source: PathBuf,
    pub definition: DefinitionUid,
    pub package: PathBuf,
    /// Whether this occurrence path admits editing the source definition.
    pub source_editable: bool,
    pub declaration: Option<(PathBuf, InstanceId)>,
    pub label: Option<String>,
    pub pose: Pose,
    pub placement: Placement,
    pub parameters: BTreeMap<String, f64>,
}
#[derive(Clone, Debug)]
pub struct World {
    pub environment: Environment,
    pub environment_source: PathBuf,
    pub primary: Option<InstanceId>,
}
#[derive(Clone, Debug)]
pub struct ResolvedRoot {
    pub entry: PathBuf,
    pub package: PathBuf,
    pub definitions: BTreeMap<PathBuf, DefinitionSource>,
    pub occurrences: Vec<Occurrence>,
    /// Effective System overrides indexed by the full Driver occurrence path.
    pub driver_configurations: BTreeMap<Vec<InstanceId>, DriverConfiguration>,
    system_hosts: BTreeMap<Vec<InstanceId>, Origin>,
    pub spawn_templates: BTreeMap<InstanceId, Vec<Occurrence>>,
    pub assets: BTreeSet<PathBuf>,
    // Keep unavailable paths out of the verified inputs, but notice when they return.
    unavailable: BTreeSet<PathBuf>,
    pub project_manifests: BTreeMap<PathBuf, SourceDigest>,
    pub behavior_sources: BTreeMap<(PathBuf, ObjectId), PathBuf>,
    pub diagnostics: Vec<Diagnostic>,
    pub world: Option<World>,
}
impl ResolvedRoot {
    /// The authored occurrence under test in this Scenario, if it has one.
    pub fn scenario_subject(&self) -> Option<&InstanceId> {
        let Definition::Scenario(scenario) = self.root().definition() else {
            return None;
        };
        scenario.participants.first().map(|subject| &subject.id)
    }

    /// Display an explicit occurrence label or the authored name of an unnamed Scenario subject.
    pub fn occurrence_name<'a>(&'a self, occurrence: &'a Occurrence) -> &'a str {
        if let Some(label) = occurrence.label.as_deref() {
            return label;
        }
        let scope = &occurrence.path.instances;
        if let Some(id) = scope.last()
            && !matches!(scope.as_slice(), [subject] if Some(subject) == self.scenario_subject())
        {
            return id.as_str();
        }
        &self.definitions[&occurrence.source].document.header().name
    }

    /// Settings for this installation, with Component values already merged into System overrides.
    pub fn driver_configuration<'a>(
        &'a self,
        scope: &[InstanceId],
        driver: &'a Driver,
    ) -> Option<&'a DriverConfiguration> {
        self.driver_configurations
            .get(scope)
            .or(driver.configuration.as_ref())
    }

    /// Recover the concrete definition entry governing an occurrence's owned package paths.
    pub fn occurrence_package_entry(&self, scope: &[InstanceId]) -> Option<PathBuf> {
        let mut occurrence = self
            .occurrences
            .iter()
            .find(|entry| entry.path.instances == scope)?;
        let package = occurrence.package.as_path();
        loop {
            let Some((owner, id)) = &occurrence.declaration else {
                return Some(occurrence.source.clone());
            };
            let declaration = self
                .definitions
                .get(owner)?
                .document
                .definition()
                .children()
                .iter()
                .find(|child| &child.id == id)?;
            match &declaration.reference {
                Reference::External(_) => {
                    if let Some(relative) = &declaration.package_entry {
                        let entry = owner.parent()?.join(relative).canonicalize().ok()?;
                        return (entry.parent() == Some(package)).then_some(entry);
                    }
                    return Some(occurrence.source.clone());
                }
                Reference::Library(_) => return Some(occurrence.source.clone()),
                Reference::Owned(_) => {
                    let (_, parent_scope) = occurrence.path.instances.split_last()?;
                    let parent = self.occurrences.iter().find(|candidate| {
                        candidate.path.instances == parent_scope && &candidate.source == owner
                    });
                    if let Some(parent) = parent.filter(|parent| parent.package == package) {
                        occurrence = parent;
                    } else if parent.is_none() && owner.parent() == Some(package) {
                        // A linked Scene supplies the declaration but has no occurrence of its own.
                        return Some(owner.clone());
                    } else {
                        // A declared Scene can own the Project's root System across its own directory.
                        return (occurrence.source.parent() == Some(package))
                            .then(|| occurrence.source.clone());
                    }
                }
            }
        }
    }

    /// Find the independent System that owns a resolved occurrence or Rust task scope.
    pub fn system_owner(&self, scope: &[InstanceId]) -> Option<&Occurrence> {
        let system_scope = match self.root().kind() {
            Kind::System => &[][..],
            Kind::Scene | Kind::Scenario => scope.get(..1)?,
            Kind::Component | Kind::Behavior => return None,
        };
        self.occurrences.iter().find(|occurrence| {
            occurrence.path.instances.as_slice() == system_scope
                && self.definitions[&occurrence.source].document.kind() == Kind::System
        })
    }

    /// Resolve an authored Host selection for this exact independent System occurrence.
    pub fn system_host(&self, system: &[InstanceId]) -> Option<&Origin> {
        self.system_hosts.get(system)
    }

    /// List authored Computing choices for one exact System occurrence, without checking execution readiness.
    pub fn system_host_candidates(
        &self,
        system: &[InstanceId],
    ) -> Vec<(SystemHost, &DefinitionSource)> {
        if self
            .system_owner(system)
            .is_none_or(|owner| owner.path.instances.as_slice() != system)
        {
            return Vec::new();
        }

        let mut choices = Vec::new();
        for occurrence in &self.occurrences {
            let Some(relative) = occurrence.path.instances.strip_prefix(system) else {
                continue;
            };
            let Some(component) = RelativeOccurrencePath::from_instances(relative) else {
                continue;
            };
            let source = &self.definitions[&occurrence.source];
            let document = &source.document;
            if document.kind() != Kind::Component || document.is_composite_component() {
                continue;
            }
            let Definition::Assembly(definition) = document.definition() else {
                continue;
            };
            for computing in &definition.computing {
                choices.push((
                    SystemHost {
                        component: component.clone(),
                        computing: computing.id.clone(),
                    },
                    source,
                ));
            }
        }
        choices.sort_by(|(a, _), (b, _)| {
            (&a.component, &a.computing).cmp(&(&b.component, &b.computing))
        });
        choices
    }

    pub fn program_code<'a>(
        &'a self,
        owner: &'a Path,
        program: &'a Program,
    ) -> Result<(PathBuf, &'a str), String> {
        match &program.code {
            ProgramCode::Controller(entry) => {
                let manifest = owner.parent().unwrap().join("controller/Cargo.toml");
                let resolved = manifest
                    .canonicalize()
                    .map_err(|error| format!("{}: {error}", manifest.display()))?;
                if !resolved.starts_with(owner.parent().unwrap()) {
                    return Err("Controller Cargo manifest escaped its owning System.".into());
                }
                Ok((resolved, entry))
            }
            ProgramCode::Behavior(_) => {
                let path = self
                    .behavior_sources
                    .get(&(owner.to_path_buf(), program.id.clone()))
                    .ok_or_else(|| format!("Unresolved Behavior {}", program.id))?;
                let Some(Definition::Behavior { entry: Some(entry) }) = self
                    .definitions
                    .get(path)
                    .map(|source| source.document.definition())
                else {
                    return Err(format!("{} has no valid public Rust entry", path.display()));
                };
                let manifest = path.with_file_name("Cargo.toml");
                let resolved = manifest
                    .canonicalize()
                    .map_err(|error| format!("{}: {error}", manifest.display()))?;
                if !resolved.is_file() || !resolved.starts_with(path.parent().unwrap()) {
                    return Err("Behavior Cargo manifest escaped its owning package.".into());
                }
                Ok((resolved, entry))
            }
        }
    }
    pub fn scene_controller(&self, id: &str) -> Result<&Occurrence, String> {
        if self.world.is_none() {
            return Err("A Controller caller requires a resolved Scene".into());
        }
        let occurrence = self.occurrences.iter()
            .find(|occurrence| matches!(occurrence.path.instances.as_slice(), [entry] if entry.as_str() == id))
            .ok_or_else(|| format!("{id} must name an independent Scene System"))?;
        self.definitions[&occurrence.source]
            .document
            .definition()
            .integration()
            .and_then(|integration| integration.controller.as_ref())
            .ok_or_else(|| format!("{id} has no public Controller"))?;
        Ok(occurrence)
    }

    /// Re-resolve the definition before using a restored path. The path may now
    /// lead to a different file or outside the owning package.
    pub fn has_restored_reference(&self) -> bool {
        self.unavailable
            .iter()
            .any(|path| path.canonicalize().is_ok())
    }

    pub fn is_valid(&self) -> bool {
        self.diagnostics.is_empty()
    }
    pub fn require_valid(&self) -> Result<(), String> {
        if self.is_valid() {
            Ok(())
        } else {
            Err(self
                .diagnostics
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n"))
        }
    }
    pub fn root(&self) -> &SourceDocument {
        &self.definitions[&self.entry].document
    }

    pub fn scene_document(&self) -> Option<&SourceDocument> {
        let source = &self.world.as_ref()?.environment_source;
        self.definitions
            .get(source)
            .map(|source| source.document.as_ref())
    }
}
pub fn entry(path: impl AsRef<Path>) -> Result<PathBuf, String> {
    let path = path.as_ref();
    if path
        .file_name()
        .is_some_and(|name| name == crate::project::MANIFEST)
        || path.is_dir() && path.join(crate::project::MANIFEST).is_file()
    {
        return crate::project::Project::open(path).map(|project| project.entry);
    }
    if path.is_dir() {
        let entries = Kind::ALL
            .into_iter()
            .map(|k| path.join(k.entry()))
            .filter(|p| p.is_file())
            .collect::<Vec<_>>();
        match entries.as_slice() {
            [entry] => entry.canonicalize().map_err(|e| e.to_string()),
            [] => Err("This folder has no Phoxal document. Choose a project.xml, component.xml, system.xml, scene.xml, or scenario.xml file.".into()),
            _ => {
                let filenames = entries.iter().filter_map(|path| path.file_name()?.to_str()).collect::<Vec<_>>().join(", ");
                Err(format!("This folder contains multiple Phoxal documents. Choose the file you want to open ({filenames})."))
            }
        }
    } else {
        path.canonicalize()
            .map_err(|e| format!("{}: {e}", path.display()))
    }
}
pub fn read_source(path: &Path) -> Result<Arc<SourceDocument>, String> {
    let text = read_text(path, crate::format::MAX_BYTES)?;
    SourceDocument::parse(&text)
        .map(Arc::new)
        .map_err(|e| format!("{}:{e}", path.display()))
}
pub fn read_text(path: &Path, bound: usize) -> Result<String, String> {
    let file = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("expected ordinary source file".into());
    }
    let mut text = String::new();
    file.take(bound as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    if text.len() > bound {
        return Err("source byte limit exceeded".into());
    }
    Ok(text)
}
pub fn resolve(path: impl AsRef<Path>) -> Result<ResolvedRoot, String> {
    resolve_with(path, &Overlay::new())
}
pub fn resolve_with(path: impl AsRef<Path>, overlay: &Overlay) -> Result<ResolvedRoot, String> {
    let path = path.as_ref();
    let entry = entry(path).or_else(|error| {
        overlay
            .get(path)
            .filter(|document| absent_definition_path(path, document.kind()))
            .map(|_| path.to_path_buf())
            .ok_or(error)
    })?;
    resolve_entry(entry, overlay, None, &mut LibraryIndexes::new())
}

/// Resolve a direct relative reference from a canonical source location without requiring
/// staged directories to exist. Only leading parent traversal can bypass absent directories.
pub fn relative_reference_candidate(source: &Path, relative: &str) -> Option<PathBuf> {
    use std::path::Component;

    if relative.is_empty()
        || relative.contains('\\')
        || relative.chars().any(char::is_control)
        || relative.starts_with("uid:")
    {
        return None;
    }
    let mut candidate = source.parent()?.to_path_buf();
    let mut descending = false;
    for component in Path::new(relative).components() {
        match component {
            Component::ParentDir if !descending && candidate.pop() => {}
            Component::Normal(name) => {
                candidate.push(name);
                descending = true;
            }
            Component::CurDir => {}
            _ => return None,
        }
    }
    descending.then_some(candidate)
}

/// Confirm that a staged Component XML can be created at an ordinary, absent path.
pub fn absent_component_path(path: &Path) -> bool {
    absent_definition_path(path, Kind::Component)
}

/// A typed draft can resolve at its intended XML path before publication.
pub fn absent_definition_path(path: &Path, kind: Kind) -> bool {
    use std::{io::ErrorKind, path::Component};

    if !path.is_absolute()
        || path.file_name().is_none_or(|name| name != kind.entry())
        || !path
            .components()
            .skip(1)
            .all(|part| matches!(part, Component::Normal(_)))
        || !path
            .symlink_metadata()
            .is_err_and(|error| error.kind() == ErrorKind::NotFound)
    {
        return false;
    }
    for parent in path.ancestors().skip(1) {
        match parent.symlink_metadata() {
            Ok(metadata) => {
                return metadata.is_dir() && parent.canonicalize().ok().as_deref() == Some(parent);
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(_) => return false,
        }
    }
    false
}

/// Resolve each saved definition using this exact Project manifest in memory.
/// Referenced independent Projects still resolve using their own saved manifests.
pub fn resolve_project_sources(
    project: &crate::project::Project,
    mut inspect: impl FnMut(ResolvedRoot) -> Result<(), String>,
) -> Result<(), String> {
    let mut releases = LibraryIndexes::new();
    let overlay = Overlay::new();
    for source in &project.definitions {
        inspect(resolve_project_source(
            project,
            source,
            &overlay,
            &mut releases,
        )?)?;
    }
    Ok(())
}

/// Inspect edits to one declared Project source against a candidate manifest.
/// Independent Projects keep their own saved dependencies.
pub fn resolve_project_overlay(
    project: &crate::project::Project,
    source: &Path,
    overlay: &Overlay,
) -> Result<ResolvedRoot, String> {
    if !project.definitions.iter().any(|entry| entry == source) {
        return Err("Choose a definition declared in this Project.".into());
    }
    resolve_project_source(project, source, overlay, &mut LibraryIndexes::new())
}

fn resolve_project_source(
    project: &crate::project::Project,
    source: &Path,
    overlay: &Overlay,
    releases: &mut LibraryIndexes,
) -> Result<ResolvedRoot, String> {
    let owner = project
        .manifest
        .parent()
        .ok_or("Project has no directory.")?;
    let entry = entry(source)?;
    if entry != source || crate::project::directory(&entry) != Some(owner) {
        return Err(format!(
            "{} is no longer owned by this Project.",
            source.display()
        ));
    }
    resolve_entry(entry, overlay, Some(project), releases)
}

/// Resolve a staged definition against the candidate Project manifest before either is saved.
pub fn resolve_staged_project_source(
    project: &crate::project::Project,
    entry: &Path,
    document: Arc<SourceDocument>,
) -> Result<ResolvedRoot, String> {
    let parent = entry
        .parent()
        .ok_or("The staged definition has no directory.")?;
    if !project.definitions.iter().any(|path| path == entry)
        || parent.canonicalize().ok().as_deref() != Some(parent)
        || crate::project::directory(entry) != project.manifest.parent()
        || !entry
            .symlink_metadata()
            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
    {
        return Err("The staged definition must be an absent path owned by this Project.".into());
    }
    let overlay = Overlay::from([(entry.to_path_buf(), document)]);
    resolve_entry(
        entry.to_path_buf(),
        &overlay,
        Some(project),
        &mut LibraryIndexes::new(),
    )
}

type LibraryIndexes = BTreeMap<PathBuf, Result<crate::library::Index, String>>;

fn local_scenario_participant(scenario: &Path, target: &Path) -> bool {
    let enclosing_project = crate::project::directory(scenario);
    scenario.parent().is_some_and(|package| {
        Some(package) != enclosing_project && target != scenario && target.starts_with(package)
    }) && enclosing_project == crate::project::directory(target)
}

fn resolve_entry(
    entry: PathBuf,
    overlay: &Overlay,
    project: Option<&crate::project::Project>,
    releases: &mut LibraryIndexes,
) -> Result<ResolvedRoot, String> {
    let package = entry
        .parent()
        .ok_or("entry requires a package directory")?
        .to_path_buf();
    let document = overlay
        .get(&entry)
        .cloned()
        .map(Ok)
        .unwrap_or_else(|| read_source(&entry))?;
    let world = match document.definition() {
        Definition::Scenario(scenario) => Some(World {
            environment: crate::source::Environment::default(),
            environment_source: entry.clone(),
            primary: scenario
                .participants
                .first()
                .map(|subject| subject.id.clone()),
        }),
        definition => definition.world().map(|world| World {
            environment: world.environment.clone(),
            environment_source: entry.clone(),
            primary: None,
        }),
    };
    let mut resolver = Resolver {
        result: ResolvedRoot {
            entry: entry.clone(),
            package: package.clone(),
            definitions: BTreeMap::new(),
            occurrences: Vec::new(),
            driver_configurations: BTreeMap::new(),
            system_hosts: BTreeMap::new(),
            spawn_templates: BTreeMap::new(),
            assets: BTreeSet::new(),
            unavailable: BTreeSet::new(),
            project_manifests: BTreeMap::new(),
            behavior_sources: BTreeMap::new(),
            diagnostics: Vec::new(),
            world,
        },
        overlay,
        identities: BTreeMap::new(),
        projects: project
            .and_then(|project| {
                project
                    .manifest
                    .parent()
                    .map(|owner| (owner.to_path_buf(), Ok(project.clone())))
            })
            .into_iter()
            .collect(),
        releases,
        library_cache: crate::library::cache_directory().canonicalize().ok(),
        stack: Vec::new(),
        bytes: 0,
        occurrence_count: 0,
        spawn_template: None,
    };
    if document.kind().is_world() {
        match resolver.declared_project(&entry) {
            Ok(Some(project)) => {
                resolver.result.package = project.manifest.parent().unwrap().to_path_buf();
            }
            Ok(None) => {}
            Err(error) => resolver.error(&entry, &document, 0, None, &error),
        }
    }
    if resolver
        .result
        .package
        .join(".phoxal-save-journal")
        .exists()
    {
        resolver.error(
            &entry,
            &document,
            0,
            None,
            "unfinished package save; recover the save journal before admission",
        );
    }
    let root = document.header().uid.clone();
    resolver.visit(
        entry,
        package,
        document,
        root.map(|root| OccurrencePath {
            root,
            instances: Vec::new(),
        }),
        None,
        true,
    );
    resolver.check_world();
    resolver.check_system_selections();
    if resolver.result.is_valid() {
        let issues = crate::resources::physical::topology_issues(&resolver.result);
        resolver.result.diagnostics.extend(issues);
    }
    Ok(resolver.result)
}

fn integrated_component<'a>(
    documents: &BTreeMap<&[InstanceId], &'a SourceDocument>,
    owner: &[InstanceId],
    path: &RelativeOccurrencePath,
) -> Option<(Vec<InstanceId>, &'a SourceDocument)> {
    let mut scope = owner.to_vec();
    let mut instances = path.instances().peekable();
    while let Some(instance) = instances.next() {
        scope.push(instance.clone());
        let candidate = documents.get(scope.as_slice()).copied()?;
        let has_descendant = instances.peek().is_some();
        if candidate.kind() != Kind::Component
            || candidate.is_composite_component() != has_descendant
        {
            return None;
        }
        if !has_descendant {
            return Some((scope, candidate));
        }
    }
    None
}

fn passive_spawn_source(document: &SourceDocument) -> bool {
    let Definition::Assembly(component) = document.definition() else {
        return false;
    };
    document.kind() == Kind::Component
        && component.integration.driver.is_none()
        && component.integration.behaviors.is_empty()
        && component.integration.controller.is_none()
        && component.batteries.is_empty()
        && component.computing.is_empty()
        && component.charge_ports.is_empty()
        && component.contact_sensors.is_empty()
        && component.imus.is_empty()
        && component.perception_sensors.is_empty()
        && component.lights.is_empty()
        && component.vacuums.is_empty()
        && component.joints.iter().all(|joint| {
            joint.actuation.is_none() && joint.encoder.is_none() && joint.brake.is_none()
        })
}

struct SourceScope<'a> {
    source: &'a Path,
    package: &'a Path,
    document: &'a SourceDocument,
}
struct Resolver<'a> {
    result: ResolvedRoot,
    overlay: &'a Overlay,
    identities: BTreeMap<(Option<PathBuf>, DefinitionUid, DefinitionVersion), PathBuf>,
    projects: BTreeMap<PathBuf, Result<crate::project::Project, String>>,
    releases: &'a mut LibraryIndexes,
    library_cache: Option<PathBuf>,
    stack: Vec<PathBuf>,
    bytes: usize,
    occurrence_count: usize,
    spawn_template: Option<InstanceId>,
}
impl Resolver<'_> {
    fn check_system_selections(&mut self) {
        if !self.result.definitions.values().any(|source| {
            source
                .document
                .definition()
                .integration()
                .is_some_and(|integration| {
                    integration.system_host.is_some()
                        || !integration.driver_configurations.is_empty()
                        || source.document.kind() == Kind::System
                            && !integration.assignments.is_empty()
                })
        }) {
            return;
        }
        let documents = self
            .result
            .occurrences
            .iter()
            .map(|occurrence| {
                (
                    occurrence.path.instances.as_slice(),
                    self.result.definitions[&occurrence.source]
                        .document
                        .as_ref(),
                )
            })
            .collect::<BTreeMap<_, _>>();
        for owner in &self.result.occurrences {
            let document = documents[owner.path.instances.as_slice()];
            let Some(integration) = document.definition().integration() else {
                continue;
            };
            if let Some(selection) = &integration.system_host {
                let host =
                    integrated_component(&documents, &owner.path.instances, &selection.component);
                let effective = match host {
                    Some((scope, target))
                        if matches!(target.definition(), Definition::Assembly(component)
                        if component.computing.iter().any(|computing| computing.id == selection.computing)) =>
                    {
                        Ok(Origin {
                            scope,
                            capability: selection.computing.clone(),
                        })
                    }
                    Some(_) => Err((
                        "computing",
                        format!(
                            "{} has no Computing capability named {}",
                            selection.component, selection.computing
                        ),
                    )),
                    None => Err((
                        "component",
                        format!(
                            "The System Host path {} must name an integrated Component",
                            selection.component
                        ),
                    )),
                };
                match effective {
                    Ok(host) => {
                        self.result
                            .system_hosts
                            .insert(owner.path.instances.clone(), host);
                    }
                    Err((field, message)) => {
                        let element = document
                            .syntax()
                            .elements()
                            .iter()
                            .position(|element| {
                                element.parent() == Some(0) && element.name() == "host"
                            })
                            .expect("parsed System Host selection retains its authored element");
                        self.result.diagnostics.push(Diagnostic {
                            path: owner.source.clone(),
                            issue: document.issue(element, Some(field), &message),
                        });
                    }
                }
            }
            for (component, overrides) in &integration.driver_configurations {
                let effective = (|| {
                    let missing = "Driver configuration must target an integrated Component Driver";
                    let (scope, target) =
                        integrated_component(&documents, &owner.path.instances, component)
                            .ok_or(missing)?;
                    let driver = target
                        .definition()
                        .integration()
                        .and_then(|integration| integration.driver.as_ref())
                        .ok_or(missing)?;
                    let configuration = match &driver.configuration {
                        Some(defaults) => defaults.with_overrides(overrides)?,
                        None => overrides.clone(),
                    };
                    Ok::<_, String>((scope, configuration))
                })();
                match effective {
                    Ok((scope, configuration)) => {
                        self.result
                            .driver_configurations
                            .insert(scope, configuration);
                    }
                    Err(message) => {
                        let component = component.to_string();
                        let element = document
                            .syntax()
                            .elements()
                            .iter()
                            .position(|element| {
                                element.name() == "driver_configuration"
                                    && element
                                        .attribute("component")
                                        .is_some_and(|attribute| attribute.value() == component)
                            })
                            .expect("parsed Driver configuration retains its authored element");
                        self.result.diagnostics.push(Diagnostic {
                            path: owner.source.clone(),
                            issue: document.issue(element, Some("component"), &message),
                        });
                    }
                }
            }
        }
    }

    fn visit_behavior(&mut self, scope: &SourceScope<'_>, program: &Program) {
        let element = scope
            .document
            .object_element(program.id.as_str())
            .unwrap_or(0);
        let ProgramCode::Behavior(reference) = &program.code else {
            return;
        };
        let path = match reference {
            Reference::Owned(path) | Reference::External(path) => {
                self.local_path(scope, element, "path", path, false)
            }
            Reference::Library(alias) => match self.pinned_path(scope.source, alias) {
                Ok(path) => Some(path),
                Err(error) => {
                    self.error(
                        scope.source,
                        scope.document,
                        element,
                        Some("dependency"),
                        &error,
                    );
                    None
                }
            },
        };
        let Some(path) = path else {
            return;
        };
        let document = match self
            .overlay
            .get(&path)
            .cloned()
            .map(Ok)
            .unwrap_or_else(|| read_source(&path))
        {
            Ok(document) if document.kind() == Kind::Behavior => document,
            Ok(_) => {
                self.error(
                    scope.source,
                    scope.document,
                    element,
                    None,
                    "A Behavior occurrence requires a Behavior definition.",
                );
                return;
            }
            Err(error) => {
                self.error(scope.source, scope.document, element, None, &error);
                return;
            }
        };
        let package = path.parent().unwrap().to_path_buf();
        self.result.behavior_sources.insert(
            (scope.source.to_path_buf(), program.id.clone()),
            path.clone(),
        );
        self.visit(path, package, document, None, None, false);
    }
    fn project(&mut self, owner: &Path) -> Result<&crate::project::Project, String> {
        let project = self
            .projects
            .entry(owner.to_path_buf())
            .or_insert_with(|| crate::project::Project::open(owner.join(crate::project::MANIFEST)))
            .as_ref();
        let project = match project {
            Ok(project) => project,
            Err(error) => {
                let path = owner.join(crate::project::MANIFEST);
                if let Ok(revision) = crate::project::revision(&path) {
                    self.result.project_manifests.insert(path, revision);
                }
                return Err(error.clone());
            }
        };
        self.result
            .project_manifests
            .insert(project.manifest.clone(), project.revision);
        Ok(project)
    }

    fn check_project_system(&mut self, owner: Option<&Path>, target: &Path) -> Result<(), String> {
        if let Some(owner) = owner
            && self.project(owner)?.system.as_deref() != Some(target)
        {
            return Err("A System in a Project must be its declared root system.xml.".into());
        }
        Ok(())
    }

    fn declared_project(
        &mut self,
        source: &Path,
    ) -> Result<Option<&crate::project::Project>, String> {
        let Some(owner) = crate::project::directory(source) else {
            return Ok(None);
        };
        let project = self.project(owner)?;
        Ok(project
            .definitions
            .iter()
            .any(|definition| definition == source)
            .then_some(project))
    }

    fn owned_occurrence_path(
        &mut self,
        scope: &SourceScope<'_>,
        element: usize,
        relative: &str,
    ) -> Option<(PathBuf, PathBuf)> {
        // Only an explicitly owned, staged Component can resolve before its
        // ordinary file and directories are created by the save journal.
        let staged = (scope.document.kind().is_assembly() || scope.document.kind().is_world())
            .then(|| relative_reference_candidate(scope.source, relative))
            .flatten()
            .filter(|path| {
                path.starts_with(scope.package)
                    && self
                        .overlay
                        .get(path)
                        .is_some_and(|document| document.kind() == Kind::Component)
                    && absent_component_path(path)
            });
        let staged_component = staged.is_some();
        let path = match staged {
            Some(path) => path,
            None => self.local_path(scope, element, "path", relative, false)?,
        };
        if scope.document.kind() == Kind::Scenario {
            if local_scenario_participant(scope.source, &path) {
                let package = path.parent().expect("participant source has a directory");
                return Some((path.clone(), package.to_path_buf()));
            }
            if crate::project::directory(scope.source).is_none() {
                self.error(
                    scope.source,
                    scope.document,
                    element,
                    Some("path"),
                    "An owned Scenario participant must be in the Scenario's package.",
                );
                return None;
            }
            let owned = self.declared_project(scope.source).and_then(|project| {
                let project = project.ok_or("Declare the setup in its owning Project.")?;
                if !staged_component && !project.definitions.contains(&path) {
                    return Err(
                        "Declare this participant in the Project or link it as external.".into(),
                    );
                }
                Ok(project.manifest.parent().unwrap().to_path_buf())
            });
            return match owned {
                Ok(package) => Some((path, package)),
                Err(error) => {
                    self.error(scope.source, scope.document, element, Some("path"), &error);
                    None
                }
            };
        }
        if path != self.result.entry {
            if path.starts_with(scope.package) {
                return Some((path, scope.package.to_path_buf()));
            }
            if scope.document.kind() == Kind::Scene
                && let Ok(Some(project)) = self.declared_project(scope.source)
                && project.system.as_deref() == Some(path.as_path())
            {
                return Some((path, project.manifest.parent().unwrap().to_path_buf()));
            }
        }
        self.error(
            scope.source,
            scope.document,
            element,
            Some("path"),
            "owned reference escapes its package or points at its root/ancestor",
        );
        None
    }

    fn external_occurrence_path(
        &mut self,
        scope: &SourceScope<'_>,
        element: usize,
        relative: &str,
        package_entry: Option<&str>,
    ) -> Option<(PathBuf, bool)> {
        let path = self.local_path(scope, element, "path", relative, false)?;
        if scope.document.kind() != Kind::Scene {
            return Some((path, false));
        }
        let Some(owner) = crate::project::reference_directory(&path) else {
            return Some((path, false));
        };
        let system = self.external_project_system(owner, package_entry);
        match system {
            Ok(system) => Some((system, true)),
            Err(error) => {
                self.error(scope.source, scope.document, element, Some("path"), &error);
                None
            }
        }
    }

    fn external_project_system(
        &mut self,
        owner: &Path,
        package_entry: Option<&str>,
    ) -> Result<PathBuf, String> {
        if package_entry.is_some() {
            return Err("A Project reference already establishes its own package context.".into());
        }
        if owner.join(".phoxal-save-journal").exists() {
            return Err(format!(
                "{} has an unfinished package save; recover it before admission",
                owner.display()
            ));
        }
        Ok(self.project(owner)?.require_system()?.to_path_buf())
    }

    fn pinned_path(&mut self, source: &Path, alias: &InstanceId) -> Result<PathBuf, String> {
        if self.library_snapshot(source).is_some() {
            return Err(
                "Dependencies inside a Library release use paths within that release.".into(),
            );
        }
        let owner = crate::project::directory(source)
            .ok_or("A Library reference requires a project.xml.")?;
        let pin = self
            .project(owner)?
            .library_pin(alias)
            .ok_or_else(|| format!("Project has no Library dependency named {alias}."))?;
        let snapshot = pin.release.project_source(owner)?;
        let index = self
            .releases
            .entry(snapshot.clone())
            .or_insert_with(|| crate::library::Index::scan(&snapshot))
            .as_ref()
            .map_err(Clone::clone)?;
        Ok(index.by_uid(&pin.uid)?.1.path.clone())
    }

    fn library_snapshot(&self, path: &Path) -> Option<PathBuf> {
        crate::library::bundled_snapshot(path)
            .or_else(|| crate::library::containing(self.library_cache.as_deref()?, path))
    }

    fn occurrences(&mut self) -> &mut Vec<Occurrence> {
        if let Some(id) = &self.spawn_template {
            self.result.spawn_templates.entry(id.clone()).or_default()
        } else {
            &mut self.result.occurrences
        }
    }

    fn owned_package(&self, entry: &Path, target: &Path) -> Result<PathBuf, String> {
        let package = entry
            .parent()
            .ok_or("containing package has no directory")?;
        if !target.starts_with(package) || target == entry {
            return Err("linked owned System must be inside its containing package".into());
        }
        let mut pending = vec![entry.to_path_buf()];
        let mut visited = BTreeSet::new();
        let mut bytes = 0;
        while let Some(path) = pending.pop() {
            if !visited.insert(path.clone()) {
                continue;
            }
            if visited.len() > MAX_DEFINITIONS {
                return Err("containing package exceeds the definition limit".into());
            }
            let doc = self
                .overlay
                .get(&path)
                .cloned()
                .map(Ok)
                .unwrap_or_else(|| read_source(&path))?;
            bytes += doc.source().len();
            if bytes > 32 * 1024 * 1024 {
                return Err("containing package exceeds the source budget".into());
            }
            for child in doc.definition().children() {
                let Reference::Owned(relative) = &child.reference else {
                    continue;
                };
                let Ok(child) = path.parent().unwrap().join(relative).canonicalize() else {
                    continue;
                };
                if !child.starts_with(package) {
                    continue;
                }
                if child == target {
                    return Ok(package.to_path_buf());
                }
                pending.push(child);
            }
        }
        Err("linked System is no longer owned by the declared package".into())
    }

    fn check_world(&mut self) {
        let entry = self.result.entry.clone();
        let document = self.result.root().clone();
        if let Definition::Scenario(scenario) = document.definition() {
            let mut overrides = BTreeSet::new();
            for placement in &scenario.overrides {
                if scenario
                    .participants
                    .iter()
                    .any(|local| local.id == placement.occurrence)
                {
                    self.error(&entry, &document, 0, None, "Edit the Scenario participant directly. Overrides apply to the linked Scene's occurrences.");
                    continue;
                }
                if !overrides.insert(&placement.occurrence)
                    || !self.result.occurrences.iter().any(|occurrence| {
                        occurrence.path.instances == [placement.occurrence.clone()]
                    })
                {
                    self.error(
                        &entry,
                        &document,
                        0,
                        None,
                        &format!(
                            "duplicate or unresolved override for {}",
                            placement.occurrence
                        ),
                    );
                }
            }
        }
    }

    fn visit_template(
        &mut self,
        source: &SourceScope<'_>,
        link: &SourceLink,
        primary: Option<InstanceId>,
        occurrence: Option<OccurrencePath>,
    ) {
        let i = source
            .document
            .syntax()
            .elements()
            .iter()
            .position(|element| element.name() == "template")
            .unwrap();
        let (path, field) = match &link.reference {
            crate::source::SceneReference::Local(relative) => {
                let Some(path) = self.local_path(source, i, "path", relative, false) else {
                    return;
                };
                if self.library_snapshot(source.source).is_none()
                    && self.library_snapshot(&path).is_some()
                    && crate::project::directory(source.source).is_some()
                {
                    self.error(
                        source.source,
                        source.document,
                        i,
                        Some("path"),
                        "Link a cached Library Scene through a Project dependency.",
                    );
                    return;
                }
                (path, "path")
            }
            crate::source::SceneReference::Library(alias) => {
                match self.pinned_path(source.source, alias) {
                    Ok(path) => (path, "dependency"),
                    Err(error) => {
                        self.error(
                            source.source,
                            source.document,
                            i,
                            Some("dependency"),
                            &error,
                        );
                        return;
                    }
                }
            }
        };
        let template = self
            .overlay
            .get(&path)
            .cloned()
            .map(Ok)
            .unwrap_or_else(|| read_source(&path));
        let template = match template {
            Ok(template) if template.kind() != Kind::Scene => {
                self.error(
                    source.source,
                    source.document,
                    i,
                    Some(field),
                    "The linked template must be a Scene.",
                );
                return;
            }
            Ok(template) if template.header().uid.as_ref() == Some(&link.uid) => template,
            Ok(_) => {
                self.error(
                    source.source,
                    source.document,
                    i,
                    Some("uid"),
                    "linked Scene does not match the expected definition UID",
                );
                return;
            }
            Err(error) => {
                self.error(source.source, source.document, i, Some(field), &error);
                return;
            }
        };
        let Definition::Scene(scene) = template.definition() else {
            unreachable!()
        };
        let project = self.declared_project(&path);
        let project_error = match project {
            Ok(Some(project))
                if project
                    .manifest
                    .with_file_name(".phoxal-save-journal")
                    .exists() =>
            {
                Some(format!(
                    "{} has an unfinished package save; recover it before admission",
                    project.manifest.display()
                ))
            }
            Ok(_) => None,
            Err(error) => Some(error),
        };
        if let Some(error) = project_error {
            self.error(source.source, source.document, i, Some(field), &error);
            return;
        }
        let mut environment = scene.environment.clone();
        if let Some(step) = link.step_ns {
            environment.step_ns = step;
        }
        self.result.world = Some(World {
            environment,
            environment_source: path.clone(),
            primary,
        });
        let package = path.parent().unwrap().to_path_buf();
        self.visit(path, package, template, occurrence, None, false);
    }

    fn visit_spawn_template(
        &mut self,
        source: &SourceScope<'_>,
        template: &SpawnTemplate,
        root: &OccurrencePath,
    ) {
        let i = source
            .document
            .object_element(template.id.as_str())
            .unwrap();
        let Some(path) = self.local_path(source, i, "path", &template.path, false) else {
            return;
        };
        let document = self
            .overlay
            .get(&path)
            .cloned()
            .map(Ok)
            .unwrap_or_else(|| read_source(&path));
        let document = match document {
            Ok(doc)
                if doc.kind() == Kind::Component
                    && doc.header().uid.as_ref() == Some(&template.uid) =>
            {
                doc
            }
            Ok(_) => {
                self.error(
                    source.source,
                    source.document,
                    i,
                    Some("path"),
                    "spawn template must reference a passive Component with the expected UID; place Systems in the Scene before execution",
                );
                return;
            }
            Err(error) => {
                self.error(source.source, source.document, i, Some("path"), &error);
                return;
            }
        };
        let (package, editable) = self.result.definitions.get(&path).map_or_else(
            || (path.parent().unwrap().to_path_buf(), false),
            |definition| (definition.package.clone(), definition.editable),
        );
        let occurrence = OccurrencePath {
            root: root.root.clone(),
            instances: vec![template.id.clone()],
        };
        self.spawn_template = Some(template.id.clone());
        self.visit(path, package, document, Some(occurrence), None, editable);
        self.spawn_template = None;
        if let Some(non_passive) = self
            .result
            .spawn_templates
            .get(&template.id)
            .into_iter()
            .flatten()
            .find(|occurrence| {
                !passive_spawn_source(&self.result.definitions[&occurrence.source].document)
            })
        {
            let message = format!(
                "spawn template includes {}; all Components must be passive, with no Driver, Behaviors, Controller or active physical capabilities",
                non_passive.source.display(),
            );
            self.error(source.source, source.document, i, Some("path"), &message);
        }
    }
    fn error(
        &mut self,
        path: &Path,
        doc: &SourceDocument,
        element: usize,
        field: Option<&str>,
        message: &str,
    ) {
        self.result.diagnostics.push(Diagnostic {
            path: path.to_path_buf(),
            issue: doc.issue(element, field, message),
        });
    }
    fn local_path(
        &mut self,
        scope: &SourceScope<'_>,
        i: usize,
        field: &str,
        value: &str,
        owned: bool,
    ) -> Option<PathBuf> {
        let SourceScope {
            source,
            package,
            document: doc,
        } = *scope;
        if value.chars().any(char::is_control)
            || Path::new(value).is_absolute()
            || value.contains("\\")
            || value.starts_with("uid:")
        {
            self.error(
                source,
                doc,
                i,
                Some(field),
                "references require explicit relative local paths",
            );
            return None;
        }
        let joined = source.parent().unwrap().join(value);
        let canonical = match joined.canonicalize().or_else(|error| {
            if error.kind() == std::io::ErrorKind::NotFound
                && doc.kind() == Kind::Component
                && self.overlay.contains_key(source)
                && absent_component_path(source)
                && let Some(candidate) = relative_reference_candidate(source, value)
            {
                return candidate.canonicalize();
            }
            Err(error)
        }) {
            Ok(p) => p,
            Err(e) => {
                self.result.unavailable.insert(joined);
                let name = &doc.header().name;
                let message = match e.kind() {
                    std::io::ErrorKind::NotFound => format!(
                        "“{value}” is missing from {name}. Restore the file at that location or update the link."
                    ),
                    std::io::ErrorKind::PermissionDenied => format!(
                        "Cannot open “{value}” for {name}. Check access to the file and its folder."
                    ),
                    _ => format!("Cannot open “{value}” for {name}. {e}"),
                };
                self.error(source, doc, i, Some(field), &message);
                return None;
            }
        };
        let source_snapshot = self.library_snapshot(source);
        let target_snapshot = self.library_snapshot(&canonical);
        if source_snapshot.is_some() && source_snapshot != target_snapshot {
            self.error(
                source,
                doc,
                i,
                Some(field),
                "A cached Library definition may only reference files within its release.",
            );
            return None;
        }
        if owned && (!canonical.starts_with(package) || canonical == self.result.entry) {
            self.error(
                source,
                doc,
                i,
                Some(field),
                "owned reference escapes its package or points at its root/ancestor",
            );
            return None;
        }
        if field == "manifest" && !canonical.is_file() {
            self.error(
                source,
                doc,
                i,
                Some(field),
                "Cargo manifest must be an ordinary file",
            );
            return None;
        }
        Some(canonical)
    }
    /// Only the independent test session prepares optional test code.
    /// Still reject escaping paths and existing links outside the owning package.
    fn scenario_path(&mut self, scope: &SourceScope<'_>, i: usize, value: &str) {
        let SourceScope {
            source,
            package,
            document: doc,
        } = *scope;
        let invalid = |this: &mut Self| {
            this.error(
                source,
                doc,
                i,
                Some("manifest"),
                "Scenario manifest requires an owned relative Cargo path inside its package",
            )
        };
        if value.is_empty()
            || value.chars().any(char::is_control)
            || value.contains('\\')
            || value.starts_with("uid:")
            || Path::new(value).is_absolute()
        {
            invalid(self);
            return;
        }
        let mut joined = source.parent().unwrap().to_path_buf();
        for part in Path::new(value).components() {
            match part {
                std::path::Component::Normal(name) => joined.push(name),
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir if joined != package => {
                    joined.pop();
                }
                _ => {
                    invalid(self);
                    return;
                }
            }
        }
        if !joined.starts_with(package) || joined == *source {
            invalid(self);
            return;
        }
        let ancestor = joined.ancestors().find(|path| path.exists());
        if ancestor
            .and_then(|path| path.canonicalize().ok())
            .is_none_or(|path| !path.starts_with(package))
        {
            invalid(self);
        }
    }
    fn visit(
        &mut self,
        path: PathBuf,
        package: PathBuf,
        doc: Arc<SourceDocument>,
        occurrence: Option<OccurrencePath>,
        include: Option<&Include>,
        editable: bool,
    ) {
        let snapshot = self.library_snapshot(&path);
        let declaration = self
            .stack
            .last()
            .zip(include)
            .map(|(parent, child)| (parent.clone(), child.id.clone()));
        if self.stack.len() > MAX_DEPTH || self.occurrence_count >= MAX_OCCURRENCES {
            self.error(
                &path,
                &doc,
                0,
                None,
                "resolution occurrence/depth budget exceeded",
            );
            return;
        }
        if self.stack.contains(&path) {
            self.error(&path, &doc, 0, None, "dependency cycle");
            return;
        }
        let owned_by_scenario = include
            .is_some_and(|child| matches!(child.reference, Reference::Owned(_)))
            && self.stack.last().is_some_and(|parent| {
                self.result.definitions[parent].document.kind() == Kind::Scenario
                    && local_scenario_participant(parent, &path)
            });
        let ownership = if doc.kind() == Kind::System && !owned_by_scenario {
            self.check_project_system(crate::project::directory(&path), &path)
        } else {
            Ok(())
        };
        let editable = editable && snapshot.is_none() && ownership.is_ok();
        let scenario_world = self
            .result
            .definitions
            .get(&self.result.entry)
            .is_some_and(|root| root.document.kind() == Kind::Scenario);
        if let Some(previous) = self.result.definitions.get_mut(&path) {
            if previous.package != package || (!scenario_world && previous.editable != editable) {
                self.error(
                    &path,
                    &doc,
                    0,
                    None,
                    "same definition reached with ambiguous package ownership",
                );
                return;
            }
            if previous.document.digest() != doc.digest() {
                self.error(&path, &doc, 0, None, "definition changed during resolution");
                return;
            }
            // The Scenario and its Scene can place the same definition at distinct addresses.
            // Only the owned path grants source editing. Scene placements remain independent.
            previous.editable |= editable;
        } else {
            if self.result.definitions.len() >= MAX_DEFINITIONS
                || self.bytes.saturating_add(doc.source().len()) > 32 * 1024 * 1024
            {
                self.error(&path, &doc, 0, None, "source closure budget exceeded");
                return;
            }
            self.bytes += doc.source().len();
            if let Some(uid) = &doc.header().uid {
                // Independent Projects in the same Scene may use different exact Library snapshots.
                let identity = (snapshot, uid.clone(), doc.header().version.clone());
                if let Some(previous) = self.identities.get(&identity)
                    && previous != &path
                {
                    self.error(
                        &path,
                        &doc,
                        0,
                        Some("uid"),
                        "duplicate definition identity at a different source path",
                    );
                    return;
                }
                self.identities.insert(identity, path.clone());
            }
            self.result
                .diagnostics
                .extend(doc.issues().iter().cloned().map(|issue| Diagnostic {
                    path: path.clone(),
                    issue,
                }));
            self.result.definitions.insert(
                path.clone(),
                DefinitionSource {
                    path: path.clone(),
                    package: package.clone(),
                    document: doc.clone(),
                    editable,
                },
            );
        }
        if let Err(error) = ownership {
            self.error(&path, &doc, 0, None, &error);
            return;
        }
        if (include.is_some() || path == self.result.entry || self.spawn_template.is_some())
            && let (Some(instance), Some(uid)) = (occurrence.as_ref(), doc.header().uid.as_ref())
        {
            self.occurrence_count += 1;
            self.occurrences().push(Occurrence {
                path: instance.clone(),
                source: path.clone(),
                definition: uid.clone(),
                package: package.clone(),
                source_editable: editable,
                declaration,
                label: include.and_then(|i| i.label.clone()),
                pose: include.map(|i| i.pose).unwrap_or_default(),
                placement: include
                    .map(|i| i.placement.clone())
                    .unwrap_or(Placement::Free),
                parameters: include
                    .map(|i| {
                        i.parameters
                            .iter()
                            .filter_map(|(k, v)| v.parse::<f64>().ok().map(|v| (k.clone(), v)))
                            .collect()
                    })
                    .unwrap_or_default(),
            });
        }
        self.stack.push(path.clone());
        let scope = SourceScope {
            source: &path,
            package: &package,
            document: &doc,
        };
        if doc.kind() == Kind::Behavior {
            self.local_path(&scope, 0, "manifest", "Cargo.toml", true);
        }
        if let Some(integration) = doc.definition().integration() {
            for program in &integration.behaviors {
                self.visit_behavior(&scope, program);
            }
        }
        if let Definition::Assembly(c) = doc.definition() {
            for solid in &c.solids {
                if let Some(asset) = solid.geometry.external_asset() {
                    let i = doc.object_element(solid.id.as_str()).unwrap();
                    if let Some(asset) = self.local_path(&scope, i, "asset", asset, true) {
                        if asset.is_file() {
                            self.result.assets.insert(asset);
                        } else {
                            self.error(
                                &path,
                                &doc,
                                i,
                                Some("asset"),
                                "asset must be an ordinary file",
                            );
                        }
                    }
                }
            }
        }
        if let Some(driver) = doc
            .definition()
            .integration()
            .and_then(|i| i.driver.as_ref())
        {
            let i = doc
                .syntax()
                .elements()
                .iter()
                .position(|e| e.name() == "driver")
                .unwrap();
            self.local_path(&scope, i, "manifest", &driver.manifest, true);
        }
        if let Definition::Scenario(scenario) = doc.definition() {
            if let Some(program) = &scenario.program {
                self.scenario_path(
                    &scope,
                    doc.object_element(program.id.as_str()).unwrap(),
                    &program.manifest,
                );
            }
            if let Some(template) = &scenario.template {
                let primary = scenario
                    .participants
                    .first()
                    .map(|subject| subject.id.clone());
                self.visit_template(&scope, template, primary, occurrence.clone());
            }
            if let Some(root) = &occurrence {
                for template in &scenario.spawn_templates {
                    self.visit_spawn_template(&scope, template, root);
                }
            }
        }
        let authored_root = self.result.definitions[&self.result.entry].document.clone();
        for declared in doc.definition().children() {
            let i = doc.object_element(declared.id.as_str()).unwrap();
            let mut effective = declared.clone();
            if doc.kind() == Kind::Scene
                && let Definition::Scenario(scenario) = authored_root.definition()
                && let Some(placement) = scenario
                    .overrides
                    .iter()
                    .find(|placement| placement.occurrence == declared.id)
            {
                if let Some(pose) = placement.pose {
                    effective.pose = pose;
                }
                if let Some(value) = &placement.placement {
                    effective.placement = value.clone();
                }
                effective.parameters.extend(placement.parameters.clone());
            }
            let child = &effective;
            let target = match &child.reference {
                Reference::Owned(s) => self
                    .owned_occurrence_path(&scope, i, s)
                    .map(|(path, package)| (path, Some(package), false)),
                Reference::External(s) => self
                    .external_occurrence_path(&scope, i, s, child.package_entry.as_deref())
                    .map(|(path, project_reference)| (path, None, project_reference)),
                Reference::Library(alias) => match self.pinned_path(&path, alias) {
                    Ok(target) => Some((target, None, false)),
                    Err(error) => {
                        self.error(&path, &doc, i, Some("dependency"), &error);
                        None
                    }
                },
            };
            let Some((child_path, owned_package, project_reference)) = target else {
                continue;
            };
            let owned = owned_package.is_some();
            let child_doc = match self
                .overlay
                .get(&child_path)
                .cloned()
                .map(Ok)
                .unwrap_or_else(|| read_source(&child_path))
            {
                Ok(v) => v,
                Err(e) => {
                    self.error(&path, &doc, i, Some("path"), &e);
                    continue;
                }
            };
            if !child_doc.kind().is_assembly() {
                self.error(
                    &path,
                    &doc,
                    i,
                    Some("path"),
                    "an occurrence must reference a Component or System",
                );
                continue;
            }
            if project_reference && child_doc.kind() != Kind::System {
                self.error(
                    &path,
                    &doc,
                    i,
                    Some("path"),
                    "A Project reference must resolve to the Project's declared System.",
                );
                continue;
            }
            if doc.kind().is_assembly() && child_doc.kind() != Kind::Component {
                self.error(
                    &path,
                    &doc,
                    i,
                    Some("path"),
                    "An assembly can include only Components. Place independent Systems in a Scene.",
                );
                continue;
            }
            if owned
                && child_doc.kind() == Kind::System
                && !(doc.kind() == Kind::Scenario && local_scenario_participant(&path, &child_path))
            {
                let owner = crate::project::directory(&path);
                if owner != crate::project::directory(&child_path) {
                    self.error(
                        &path,
                        &doc,
                        i,
                        Some("ownership"),
                        "Reference another Project's System as external.",
                    );
                    continue;
                }
                if let Err(error) = self.check_project_system(owner, &child_path) {
                    self.error(&path, &doc, i, Some("path"), &error);
                    continue;
                }
            }
            if let Some(expected) = &child.expected_uid
                && child_doc.header().uid.as_ref() != Some(expected)
            {
                self.error(
                    &path,
                    &doc,
                    i,
                    Some("uid"),
                    "linked definition identity changed",
                );
                continue;
            }
            for (name, value) in &child.parameters {
                if is_battery_parameter(name) {
                    let available = matches!(child_doc.definition(), Definition::Assembly(system)
                        if system.configurable_battery().is_some());
                    let valid = value.parse::<f64>().ok().is_some_and(|value| {
                        if name == BATTERY_CHARGE_PARAMETER {
                            (0. ..=1.).contains(&value)
                        } else {
                            value.is_finite() && value > 0.
                        }
                    });
                    if !available || !valid {
                        self.error(&path, &doc, i, None,
                            "Battery override requires a configurable local pack, a charge fraction from 0 to 1, and positive finite capacity in joules");
                    }
                    continue;
                }
                let exposed = match child_doc.definition() {
                    Definition::Assembly(c) => c.parameters.iter().find(|p| &p.name == name),
                    _ => None,
                };
                let Some(exposed) = exposed else {
                    self.error(
                        &path,
                        &doc,
                        i,
                        None,
                        "occurrence parameter is not exposed by its definition",
                    );
                    continue;
                };
                let Definition::Assembly(c) = child_doc.definition() else {
                    unreachable!()
                };
                let joint = c.joints.iter().find(|j| j.id == exposed.joint);
                let coordinate = value.parse::<f64>().ok().filter(|v| v.is_finite());
                if coordinate.is_none()
                    || joint.is_none_or(|j| {
                        j.limits
                            .is_some_and(|[min, max]| coordinate.is_none_or(|v| v < min || v > max))
                    })
                {
                    self.error(
                        &path,
                        &doc,
                        i,
                        None,
                        "exposed initial-coordinate override is invalid or outside limits",
                    );
                }
            }
            let child_occurrence = occurrence.as_ref().map(|p| {
                let mut p = p.clone();
                p.instances.push(child.id.clone());
                p
            });
            if let Some(child_occurrence) = &child_occurrence
                && self
                    .occurrences()
                    .iter()
                    .any(|resolved| resolved.path == *child_occurrence)
            {
                self.error(
                    &path,
                    &doc,
                    i,
                    Some("id"),
                    "duplicate occurrence identity in the resolved world",
                );
                continue;
            }
            let child_package = if let Some(package) = owned_package {
                package
            } else if let Some(package_entry) = &child.package_entry {
                let Some(entry) = self.local_path(&scope, i, "package", package_entry, false)
                else {
                    continue;
                };
                match self.owned_package(&entry, &child_path) {
                    Ok(package) => package,
                    Err(error) => {
                        self.error(&path, &doc, i, Some("package"), &error);
                        continue;
                    }
                }
            } else {
                child_path.parent().unwrap().to_path_buf()
            };
            self.visit(
                child_path,
                child_package,
                child_doc,
                child_occurrence,
                Some(child),
                editable && owned,
            );
        }
        self.stack.pop();
    }
}
