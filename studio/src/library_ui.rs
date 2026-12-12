//! Browse the offline Library and its authored resource metadata.
use crate::{
    app::{Editor, Intent},
    preparation::Job,
    resources::{IssueKind, Plan},
    source::{
        Assembly, Definition, DefinitionOrigin, DefinitionVersion, Kind, SimulationProvider,
        SourceDocument,
    },
    ui::{self, icons::Icon, widgets},
};
use bevy_egui::egui;
use phoxal::model::identity::{DefinitionUid, InstanceId, SourceDigest};
use phoxal_tooling::library::{Release, bundled_snapshot};
use phoxal_tooling::project::{self, LibraryPin, Project};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub(crate) mod preview;

#[derive(Clone, Copy)]
pub(crate) enum Mode {
    Open,
    AddComponent,
    AddBehavior,
    AddSystem,
    SceneTemplate,
    SimulationScene,
}

impl Mode {
    fn picks_scene(self) -> bool {
        matches!(self, Self::SceneTemplate | Self::SimulationScene)
    }
}
struct Entry {
    path: PathBuf,
    title: String,
    kind: Kind,
    version: DefinitionVersion,
    uid: DefinitionUid,
    category: String,
    tags: Vec<String>,
    searchable: String,
}
impl Entry {
    fn matches_query(&self, query: &str) -> bool {
        query
            .to_lowercase()
            .split_whitespace()
            .all(|word| self.searchable.contains(word))
    }
}
pub(crate) struct Library {
    mode: Mode,
    query: String,
    kind_filter: Option<Kind>,
    category: Option<String>,
    selected: Option<PathBuf>,
    details: Option<Result<Details, String>>,
    preview: preview::Preview,
    detail_open: bool,
    catalog: Catalog,
    project: Option<Project>,
    destination: Option<(PathBuf, SourceDigest)>,
    component_destination: Option<ComponentDestination>,
    owned_copies: Vec<(DefinitionOrigin, PathBuf)>,
    importing: Option<Job<Imported>>,
    error: Option<String>,
}

pub(crate) const SCENE_PICKER_ROUTE: &str = "scenario-library-scene";

struct ComponentDestination {
    source: PathBuf,
    occurrence: Vec<InstanceId>,
    revision: SourceDigest,
}

enum Imported {
    Bundled {
        project: Project,
        origin: DefinitionOrigin,
        path: PathBuf,
    },
    Editable {
        project: Project,
        path: PathBuf,
    },
}

impl Library {
    fn selected_entry(&self) -> Option<&Entry> {
        let selected = self.selected.as_ref()?;
        self.catalog
            .entries
            .iter()
            .find(|entry| &entry.path == selected)
    }

    fn selected_pin(&self) -> Option<LibraryPin> {
        self.project.as_ref()?;
        let entry = self.selected_entry()?;
        let reusable = matches!(entry.kind, Kind::Component | Kind::Behavior | Kind::System);
        let scene_for_project =
            entry.kind == Kind::Scene && matches!(self.mode, Mode::Open | Mode::SceneTemplate);
        if !reusable && !scene_for_project {
            return None;
        }
        Some(LibraryPin {
            uid: entry.uid.clone(),
            release: self.catalog.release.clone()?,
        })
    }

    fn selected_bundle(&self) -> Option<(Kind, DefinitionOrigin)> {
        if self.project.is_none() || self.catalog.release.is_some() {
            return None;
        }
        let entry = self
            .selected_entry()
            .filter(|entry| matches!(entry.kind, Kind::Component | Kind::Behavior))?;
        Some((
            entry.kind,
            DefinitionOrigin {
                uid: entry.uid.clone(),
                version: entry.version.clone(),
            },
        ))
    }

    fn pinned_alias(&self, pin: &LibraryPin) -> Option<&InstanceId> {
        let library = self.project.as_ref()?.library.as_ref()?;
        if library.release != pin.release {
            return None;
        }
        library
            .definitions
            .iter()
            .find_map(|(alias, uid)| (uid == &pin.uid).then_some(alias))
    }

    fn project_copy(&self) -> Option<&Path> {
        let (_, origin) = self.selected_bundle()?;
        self.owned_copies
            .iter()
            .find(|(existing, _)| existing == &origin)
            .map(|(_, copy)| copy.as_path())
    }

    fn begin_editable_copy(&mut self, editor: &Editor) -> Result<(), String> {
        let mut project = self
            .project
            .as_ref()
            .filter(|project| can_open_project_copy(editor, project))
            .cloned()
            .ok_or("Open this Project before creating an editable copy.")?;
        let entry = self
            .selected_entry()
            .filter(|entry| entry.kind == Kind::Component)
            .ok_or("Choose a Component.")?;
        let pin = self
            .selected_pin()
            .ok_or("Choose a Component from a versioned Library snapshot.")?;
        let origin = DefinitionOrigin {
            uid: entry.uid.clone(),
            version: entry.version.clone(),
        };
        let source = entry.path.clone();
        let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes())
            .map_err(|error| error.to_string())?;
        let owner =
            editor.authoring_lease(project.manifest.parent().expect("Project directory"))?;
        self.error = None;
        self.importing = Some(Job::spawn(move |_| {
            owner.verify_current()?;
            let path = phoxal_project::copy_installed_component(
                &mut project,
                &pin,
                &source,
                &origin,
                uid,
            )?;
            Ok(Imported::Editable { project, path })
        }));
        Ok(())
    }
}

fn can_open_project_copy(editor: &Editor, project: &Project) -> bool {
    editor
        .session
        .as_ref()
        .is_some_and(|session| session.project_manifest() == Some(project.manifest.as_path()))
        && !editor.edit_in_progress()
        && !editor.has_scene_return()
        && !crate::try_system::owns_session(editor)
        && !crate::scenario_ui::visual_active(editor)
        && editor.recovery.is_none()
}

#[derive(Default)]
struct Catalog {
    entries: Vec<Entry>,
    diagnostics: Vec<String>,
    release: Option<Release>,
}

fn discover(root: &Path) -> Catalog {
    let mut catalog = Catalog::default();
    for (kind, directory) in [
        (Kind::Component, "components"),
        (Kind::System, "systems"),
        (Kind::Behavior, "behaviors"),
        (Kind::Scene, "scenes"),
    ] {
        let mut remaining = 512;
        let folder = root.join(directory);
        discover_packages(
            &mut catalog,
            &folder,
            kind,
            kind.is_assembly() || kind == Kind::Behavior,
            &mut remaining,
        );
    }
    catalog
        .entries
        .sort_by(|a, b| (&a.category, &a.title, &a.path).cmp(&(&b.category, &b.title, &b.path)));
    catalog.diagnostics.sort();
    catalog
}

fn discover_packages(
    catalog: &mut Catalog,
    folder: &Path,
    kind: Kind,
    allow_groups: bool,
    remaining: &mut usize,
) {
    let candidates = match std::fs::read_dir(folder) {
        Ok(candidates) => candidates,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            catalog
                .diagnostics
                .push(format!("{}: {error}", folder.display()));
            return;
        }
    };
    for candidate in candidates {
        if *remaining == 0 {
            break;
        }
        *remaining -= 1;
        let candidate = match candidate {
            Ok(candidate) => candidate,
            Err(error) => {
                catalog
                    .diagnostics
                    .push(format!("{}: {error}", folder.display()));
                continue;
            }
        };
        let package = candidate.path();
        match candidate.file_type() {
            Ok(file_type) if file_type.is_dir() => {}
            Ok(_) => continue,
            Err(error) => {
                catalog
                    .diagnostics
                    .push(format!("{}: {error}", package.display()));
                continue;
            }
        }
        let path = package.join(kind.entry());
        // A category can include support directories, such as a shared Rust crate.
        // Only a directory containing the definition entry is a catalog resource.
        if matches!(path.try_exists(), Ok(false)) {
            if allow_groups {
                discover_packages(catalog, &package, kind, false, remaining);
            }
            continue;
        }
        match read_entry(&path, kind) {
            Ok(entry) => catalog.entries.push(entry),
            Err(error) => catalog
                .diagnostics
                .push(format!("{}: {error}", path.display())),
        }
    }
}

fn read_entry(path: &Path, kind: Kind) -> Result<Entry, String> {
    let bytes =
        crate::file_io::read(path, crate::format::MAX_BYTES).map_err(|error| error.to_string())?;
    let source = std::str::from_utf8(&bytes).map_err(|error| error.to_string())?;
    let document = SourceDocument::parse(source).map_err(|error| error.to_string())?;
    if document.kind() != kind {
        return Err("Wrong catalog entry kind".into());
    }
    if let Some(issue) = document.issues().first() {
        return Err(issue.diagnostic.to_string());
    }
    let (category, tags, capabilities) = match document.definition() {
        Definition::Assembly(assembly) => (
            assembly.category.clone(),
            assembly.tags.clone(),
            authored_capabilities(assembly).collect::<Vec<_>>(),
        ),
        Definition::Behavior { .. } => ("Behavior".into(), Vec::new(), Vec::new()),
        _ => ("Environment".into(), Vec::new(), Vec::new()),
    };
    let header = document.header();
    let searchable = [header.name.as_str(), category.as_str(), kind.label()]
        .into_iter()
        .chain(tags.iter().map(String::as_str))
        .chain(capabilities)
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    Ok(Entry {
        path: path.to_owned(),
        title: header.name.clone(),
        kind,
        version: header.version.clone(),
        uid: header.uid.clone().ok_or("Missing Library definition UID")?,
        category,
        tags,
        searchable,
    })
}

fn authored_capabilities(assembly: &Assembly) -> impl Iterator<Item = &'static str> {
    [
        (
            assembly
                .joints
                .iter()
                .any(|joint| joint.actuation.is_some()),
            "Joint actuation",
        ),
        (
            assembly.joints.iter().any(|joint| joint.encoder.is_some()),
            "Joint encoder",
        ),
        (
            assembly.joints.iter().any(|joint| joint.brake.is_some()),
            "Joint brake",
        ),
        (!assembly.lights.is_empty(), "Light output"),
        (!assembly.vacuums.is_empty(), "Vacuum gripper"),
        (
            assembly.lights.iter().any(|light| light.beam.is_some()),
            "Direct light beam",
        ),
        (!assembly.computing.is_empty(), "Computing Host"),
        (!assembly.imus.is_empty(), "IMU"),
        (!assembly.contact_sensors.is_empty(), "Contact sensor"),
        (!assembly.perception_sensors.is_empty(), "Perception"),
        (
            assembly
                .perception_sensors
                .iter()
                .any(|sensor| sensor.camera.is_some()),
            "Camera",
        ),
        (
            assembly
                .perception_sensors
                .iter()
                .any(|sensor| sensor.camera.is_none()),
            "Range sensor",
        ),
        (!assembly.charge_ports.is_empty(), "Charging port"),
        (!assembly.batteries.is_empty(), "Battery"),
    ]
    .into_iter()
    .filter_map(|(present, name)| present.then_some(name))
}

fn driver_member_source(manifest: &Path) -> impl Iterator<Item = &'static str> {
    let workspace = crate::file_io::read(manifest, 64 * 1024)
        .ok()
        .and_then(|bytes| {
            std::str::from_utf8(&bytes)
                .ok()?
                .parse::<toml_edit::DocumentMut>()
                .ok()
        });
    [
        ("hardware", "Hardware Driver member present"),
        ("simulation", "Simulation Driver member present"),
    ]
    .into_iter()
    .filter_map(move |(member, description)| {
        let members = workspace
            .as_ref()?
            .get("workspace")?
            .get("members")?
            .as_array()?;
        let declared = members
            .iter()
            .filter_map(toml_edit::Value::as_str)
            .any(|path| Path::new(path) == Path::new(member));
        (declared && manifest.with_file_name(member).join("Cargo.toml").is_file())
            .then_some(description)
    })
}

struct Details {
    revision: SourceDigest,
    scene: Option<SceneFacts>,
    physical: Option<PhysicalFacts>,
    battery: Option<[f64; 3]>,
    capabilities: BTreeSet<&'static str>,
    resources: Vec<&'static str>,
    authored_support: BTreeSet<&'static str>,
    fidelity: Vec<(String, String)>,
}

struct SceneFacts {
    step_ns: u64,
    ground: bool,
    placements: usize,
    frames: usize,
}

#[derive(Default)]
struct PhysicalFacts {
    components: usize,
    solids: usize,
    joints: usize,
    mounts: usize,
    mass_kg: Option<f64>,
}

impl PhysicalFacts {
    fn read(root: &crate::resolution::ResolvedRoot, assembly: &Assembly) -> Self {
        let mut facts = Self {
            mounts: assembly.mounts.len() + assembly.mount_exports.len(),
            mass_kg: Some(0.),
            ..Self::default()
        };
        for occurrence in &root.occurrences {
            let Definition::Assembly(part) =
                root.definitions[&occurrence.source].document.definition()
            else {
                continue;
            };
            facts.components += usize::from(
                !occurrence.path.instances.is_empty() && part.kind() == Kind::Component,
            );
            facts.joints += part.joints.len();
            facts.solids += part.solids.len();
            for solid in &part.solids {
                match (&mut facts.mass_kg, &solid.mass) {
                    (Some(total), crate::source::MassProperties::Manual { mass, .. })
                        if !solid.manual_mass_review =>
                    {
                        *total += mass;
                    }
                    _ => facts.mass_kg = None,
                }
            }
        }
        facts.mass_kg = facts.mass_kg.filter(|mass| *mass > 0.);
        facts
    }

    fn show(&self, ui: &mut egui::Ui, battery: Option<[f64; 3]>) {
        for (label, count) in [
            ("Solids", self.solids),
            ("Component instances", self.components),
            ("Joints", self.joints),
            ("Mounts at this level", self.mounts),
        ] {
            if count > 0 || label == "Solids" {
                widgets::inspector::readout(ui, label, &count.to_string(), "");
            }
        }
        if let Some(mass) = self.mass_kg {
            widgets::inspector::numeric_readout(ui, "Authored mass", mass, "kg");
        }
        if let Some([capacity, power, voltage]) = battery {
            for (label, value, unit) in [
                ("Battery capacity", capacity, "Wh"),
                ("Battery output limit", power, "W"),
                ("Nominal voltage", voltage, "V"),
            ] {
                widgets::inspector::readout(ui, label, &ui::quantity::compact(value, 2), unit);
            }
        }
    }
}

impl Details {
    fn read(path: &Path) -> Result<Self, String> {
        let root = crate::resolution::resolve(path)?;
        root.require_valid()?;
        let mut capabilities = BTreeSet::new();
        let mut authored_support = BTreeSet::new();
        for definition in root.definitions.values() {
            match definition.document.definition() {
                Definition::Assembly(assembly) => {
                    capabilities.extend(authored_capabilities(assembly));
                    authored_support.extend(assembly.simulation_mappings.iter().map(|mapping| {
                        if mapping.provider == SimulationProvider::Custom {
                            "Custom simulation ports declared"
                        } else {
                            "Built-in simulation port mappings"
                        }
                    }));
                    if let Some(driver) = &assembly.integration.driver
                        && let Some(parent) = definition.path.parent()
                    {
                        let manifest = parent.join(&driver.manifest);
                        let mut members = driver_member_source(&manifest).peekable();
                        if members.peek().is_none() {
                            authored_support.insert("Driver package declared");
                        }
                        authored_support.extend(members);
                    }
                }
                Definition::Behavior { entry: Some(_) } => {
                    authored_support.insert("Behavior Rust entry declared");
                }
                _ => {}
            }
        }
        let plan = Plan::resolve(
            &root,
            root.world
                .as_ref()
                .map_or(2_000_000, |world| world.environment.step_ns),
        );
        let battery = plan
            .system_power
            .get(&Vec::new())
            .and_then(|origin| plan.batteries.get(origin))
            .map(|battery| {
                [
                    battery.capacity_j / 3600.,
                    battery.maximum_w,
                    battery.voltage,
                ]
            });
        let needs_power = plan
            .demand_w
            .keys()
            .any(|consumer| !plan.has_simulation_power(consumer))
            || plan.issues.iter().any(|issue| {
                matches!(
                    issue.kind,
                    IssueKind::PhysicalPower | IssueKind::ComputingPower(_)
                )
            });
        let needs_host = plan.issues.iter().any(|issue| {
            matches!(
                issue.kind,
                IssueKind::Execution | IssueKind::RequiredExecution
            )
        });
        let mut resources = Vec::new();
        if needs_power {
            resources.push("Needs power from its containing System");
        } else if !plan.power.is_empty() {
            resources.push("Power supplied within the package");
        }
        if !plan.external_power.is_empty() {
            resources.push("External simulation power");
        }
        if needs_host {
            resources.push("Needs a System Host");
        } else if !plan.execution.is_empty() {
            resources.push("Computing supplied within the package");
        }
        if plan.issues.iter().any(|issue| {
            !matches!(
                issue.kind,
                IssueKind::PhysicalPower
                    | IssueKind::ComputingPower(_)
                    | IssueKind::Execution
                    | IssueKind::RequiredExecution
            )
        }) {
            resources.push("Resource setup needs review");
        }
        let fidelity = crate::file_io::read(&path.with_file_name("README.md"), 64 * 1024)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .map_or_else(Vec::new, |readme| model_quality(&readme));
        let scene = match root.root().definition() {
            Definition::Scene(scene) => Some(SceneFacts {
                step_ns: scene.environment.step_ns,
                ground: scene.environment.ground,
                placements: scene.occurrences.len(),
                frames: scene.frames.len(),
            }),
            _ => None,
        };
        let physical = match root.root().definition() {
            Definition::Assembly(assembly) => Some(PhysicalFacts::read(&root, assembly)),
            _ => None,
        };
        Ok(Self {
            revision: root.root().digest(),
            scene,
            physical,
            battery,
            capabilities,
            resources,
            authored_support,
            fidelity,
        })
    }

    fn show(&self, ui: &mut egui::Ui, entry: &Entry, release: Option<&Release>) {
        if self.physical.is_some() || !self.capabilities.is_empty() {
            detail_section(ui, "Capabilities");
            if self.capabilities.is_empty() {
                ui.weak("No capabilities declared.");
            } else {
                ui.horizontal_wrapped(|ui| {
                    for capability in &self.capabilities {
                        detail_tag(ui, capability);
                    }
                });
            }
        }
        if let Some(physical) = &self.physical {
            detail_section(ui, "Physical characteristics");
            physical.show(ui, self.battery);
        }
        if self.physical.is_some()
            || !self.authored_support.is_empty()
            || !self.resources.is_empty()
        {
            detail_section(ui, "Implementation availability");
            if self.authored_support.is_empty() {
                ui.weak("No Driver or simulation port mappings declared.");
            }
            for description in self.authored_support.iter().chain(&self.resources) {
                ui.label(*description);
            }
        }
        if self.physical.is_some() || !self.fidelity.is_empty() {
            detail_section(ui, "Documented model fidelity");
            if self.fidelity.is_empty() {
                ui.weak("No fidelity ratings documented.");
            }
            for (quality, description) in &self.fidelity {
                ui.add_space(ui::theme::GAP);
                detail_tag(ui, quality);
                ui.label(description);
            }
        }
        detail_section(ui, "Provenance");
        let source = release.map_or_else(
            || "Development catalog".into(),
            |release| {
                let origin = if bundled_snapshot(&entry.path).is_some() {
                    "Bundled Library"
                } else {
                    "Installed Library"
                };
                format!("{origin} {}", release.tag())
            },
        );
        widgets::inspector::readout(ui, "Source", &source, "");
        widgets::inspector::readout(ui, "Definition version", &entry.version.to_string(), "");
        egui::CollapsingHeader::new("Source identity").show(ui, |ui| {
            ui.label(entry.uid.as_str());
            if let Some(release) = release {
                ui.label(release.commit());
            }
        });
    }
}

fn detail_section(ui: &mut egui::Ui, heading: &str) {
    ui.add_space(ui::theme::GAP * 2.);
    ui.separator();
    ui.label(
        egui::RichText::new(heading)
            .strong()
            .color(ui::theme::TEXT.color()),
    );
}

fn detail_tag(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let padding = egui::Margin::symmetric(7, 3);
    let text = ui.painter().layout_no_wrap(
        label.into(),
        egui::TextStyle::Small.resolve(ui.style()),
        ui::theme::TEXT.color(),
    );
    ui.allocate_ui_with_layout(
        text.size() + padding.sum(),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            egui::Frame::new()
                .fill(ui::theme::CHROME.color())
                .corner_radius(ui::theme::FIELD_RADIUS)
                .inner_margin(padding)
                .show(ui, |ui| ui.add(egui::Label::new(text).extend()));
        },
    )
    .response
}

fn model_quality(readme: &str) -> Vec<(String, String)> {
    readme
        .lines()
        .filter_map(|line| {
            let mut columns = line.trim().strip_prefix('|')?.split('|').map(str::trim);
            let quality = columns.next()?;
            let description = columns.next()?;
            (matches!(
                quality,
                "Verified" | "Sourced" | "Derived" | "Calibrated" | "Approximate" | "Unsupported"
            ) && !description.is_empty())
            .then(|| (quality.to_owned(), description.to_owned()))
        })
        .take(10)
        .collect()
}
pub(crate) fn open(editor: &mut Editor, mode: Mode) {
    let component_destination = if matches!(mode, Mode::AddComponent) {
        editor
            .active
            .as_ref()
            .zip(editor.document())
            .map(|(source, document)| ComponentDestination {
                source: source.clone(),
                occurrence: editor.occurrence.clone(),
                revision: document.digest(),
            })
    } else {
        None
    };
    let destination = match mode {
        Mode::SceneTemplate => match crate::scenario_ui::library_template_destination(editor) {
            Ok(destination) => Some(destination),
            Err(error) => return editor.fail(error),
        },
        Mode::SimulationScene => editor
            .active
            .clone()
            .zip(editor.document().map(|document| document.digest())),
        _ => None,
    };
    let manifest = matches!(
        mode,
        Mode::AddComponent | Mode::AddSystem | Mode::SceneTemplate
    )
    .then(|| editor.active.as_deref().and_then(project_manifest))
    .flatten();
    open_browser(editor, mode, manifest.as_deref());
    if let Some(library) = editor.library.as_mut() {
        library.destination = destination;
        library.component_destination = component_destination;
    }
}

pub(crate) fn open_for_project(editor: &mut Editor, manifest: &Path) {
    open_browser(editor, Mode::Open, Some(manifest));
}

pub(crate) fn open_for_behavior(editor: &mut Editor, owner: PathBuf, revision: SourceDigest) {
    let manifest = project_manifest(&owner);
    open_browser(editor, Mode::AddBehavior, manifest.as_deref());
    if let Some(library) = editor.library.as_mut() {
        library.destination = Some((owner, revision));
    }
}

fn project_manifest(definition: &Path) -> Option<PathBuf> {
    phoxal_tooling::project::directory(definition)
        .map(|directory| directory.join(phoxal_tooling::project::MANIFEST))
}

fn open_browser(editor: &mut Editor, mode: Mode, manifest: Option<&Path>) {
    if let Err(error) = editor.require_no_design_draft() {
        editor.fail(error);
        return;
    }
    let project = manifest.map(Project::open).transpose();
    let (project, error) = match project {
        Ok(project) => (project, None),
        Err(error) => (None, Some(error)),
    };
    let pinned_release = project
        .as_ref()
        .and_then(|project| project.library.as_ref().map(|library| &library.release));
    let catalog = match pinned_release {
        Some(release) => release
            .available_source()
            .map(|source| (source, Some(release.clone()))),
        None => crate::documents::library_catalog()
            .map(|selection| (selection.source, selection.release)),
    };
    let (catalog, error) = match catalog {
        Ok((source, release)) => {
            let mut catalog = discover(&source);
            catalog.release = release;
            (catalog, error)
        }
        Err(catalog_error) => (Catalog::default(), error.or(Some(catalog_error))),
    };
    let project = project.filter(|project| !crate::documents::catalog_source(&project.manifest));
    let owned_copies = project
        .as_ref()
        .filter(|_| catalog.release.is_none())
        .into_iter()
        .flat_map(|project| &project.definitions)
        .filter_map(|path| {
            let doc = crate::resolution::read_source(path).ok()?;
            if !matches!(doc.kind(), Kind::Component | Kind::Behavior) {
                return None;
            }
            Some((doc.header().origin.clone()?, path.clone()))
        })
        .collect();
    editor.library = Some(Library {
        mode,
        catalog,
        error,
        query: String::new(),
        category: None,
        kind_filter: None,
        selected: None,
        details: None,
        preview: preview::Preview::default(),
        detail_open: false,
        project,
        destination: None,
        component_destination: None,
        owned_copies,
        importing: None,
    });
}

pub(crate) fn cancel(editor: &mut Editor) {
    if editor
        .library
        .as_ref()
        .is_some_and(|library| library.importing.is_none())
    {
        editor.library = None;
    }
}

pub(crate) fn show(ctx: &egui::Context, editor: &mut Editor) {
    let Some(mut library) = editor.library.take() else {
        return;
    };
    if let Some(result) = library.importing.as_mut().and_then(Job::poll) {
        library.importing = None;
        match result {
            Ok(Imported::Bundled {
                project,
                origin,
                path: copy,
            }) => {
                library.project = Some(project);
                library.owned_copies.push((origin, copy.clone()));
                library.error = None;
                if matches!(library.mode, Mode::AddBehavior) {
                    match attach_to_system(editor, &library, copy) {
                        Ok(()) => return,
                        Err(error) => library.error = Some(error),
                    }
                }
            }
            Ok(Imported::Editable { project, path }) => {
                let opened = if can_open_project_copy(editor, &project) {
                    editor.select_design_target(&path)
                } else {
                    Err("Return to the Project to find the new resource in the Design navigation menu.".into())
                };
                library.project = Some(project);
                match opened {
                    Ok(()) => {
                        crate::workbench::activity::show_design(editor);
                        widgets::dialog::close(ctx, "system-library");
                        return;
                    }
                    Err(error) => library.error = Some(format!("Component copy saved. {error}")),
                }
            }
            Err(error) => library.error = Some(error),
        }
    }
    let importing = library.importing.is_some();
    let mut open = true;
    let mut complete = false;
    let scene_picker = library.mode.picks_scene();
    let scenario_name = scene_picker
        .then(|| {
            editor
                .document()
                .map(|document| document.header().name.clone())
        })
        .flatten();
    let (title, route) = if scene_picker {
        ("Choose Scene", SCENE_PICKER_ROUTE)
    } else {
        ("Offline Library", "system-library")
    };
    widgets::dialog::task_window(ctx, title)
        .route(route)
        .open(&mut open)
        .default_width(440.)
        .resizable(true)
        .show(ctx, |ui| {
            let scenario_context = scenario_name.as_ref().map_or_else(
                || "Scenario environment".into(),
                |name| format!("Environment for {name}"),
            );
            let context = match library.mode {
                Mode::Open => library
                    .project
                    .as_ref()
                    .map_or("Reusable definitions", |project| project.name.as_str()),
                Mode::AddComponent => "Choose a reusable Component",
                Mode::AddBehavior => "Choose a reusable Behavior",
                Mode::AddSystem => "Choose a reusable Component or System",
                Mode::SceneTemplate => &scenario_context,
                Mode::SimulationScene => "Free simulation",
            };
            let context = library.catalog.release.as_ref().map_or_else(
                || context.to_owned(),
                |release| format!("{context} · Library {}", release.tag()),
            );
            widgets::dialog::header(
                ui,
                if scene_picker {
                    Icon::Scene
                } else {
                    Icon::Folder
                },
                match library.mode {
                    Mode::SceneTemplate => "Link a Library Scene",
                    Mode::SimulationScene => "Choose a Library Scene",
                    _ => "Library",
                },
                &context,
            );
            if importing {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Adding to the Project…");
                });
            }
            if let Some(error) = &library.error {
                ui.colored_label(ui::theme::ERROR.color(), error);
            }
            let wide = ui.available_width() >= if scene_picker { 640. } else { 806. };
            let compact_detail = !wide && library.detail_open;
            ui.add_enabled_ui(!importing, |ui| {
                if wide {
                    browser_panes(ui, &mut library);
                } else if compact_detail {
                    if widgets::button::icon_action(
                        ui,
                        Icon::Back,
                        "Back to results",
                        widgets::Action::Ordinary,
                        true,
                    )
                    .clicked()
                    {
                        library.detail_open = false;
                    }
                    ui.push_id(library.selected.clone(), |ui| {
                        widgets::dialog::body(ui, "library-details", |ui| {
                            details_panel(ui, &mut library)
                        });
                    });
                } else {
                    browser_search(ui, &mut library);
                    if !scene_picker {
                        ui.collapsing("Filters", |ui| filters(ui, &mut library));
                    }
                    let matches = matching_entries(&mut library);
                    widgets::dialog::body(ui, "library-entries", |ui| {
                        catalog_rows(ui, &mut library, &matches)
                    });
                }
            });
            let show_actions = wide || compact_detail;
            let pin = library.selected_pin();
            let alias = pin
                .as_ref()
                .and_then(|pin| library.pinned_alias(pin))
                .cloned();
            let has_project_copy = library.project_copy().is_some();
            let bundle = library.selected_bundle();
            let project_action =
                matches!(library.mode, Mode::Open) && (pin.is_some() || bundle.is_some());
            let available = match library.mode {
                Mode::AddComponent => {
                    (pin.is_some() || bundle.is_some()) && library.component_destination.is_some()
                }
                Mode::AddBehavior => pin.is_some() || bundle.is_some(),
                Mode::SceneTemplate => pin.is_some(),
                _ => true,
            };
            let added = has_project_copy || alias.is_some();
            let details_ready = library.details.as_ref().is_some_and(Result::is_ok);
            if show_actions
                && matches!(library.mode, Mode::Open)
                && pin.is_some()
                && library
                    .selected_entry()
                    .is_some_and(|entry| entry.kind == Kind::Component)
            {
                let can_copy = library
                    .project
                    .as_ref()
                    .is_some_and(|project| can_open_project_copy(editor, project));
                if widgets::action(
                    ui,
                    "Create Editable Copy",
                    widgets::Action::Ordinary,
                    details_ready && can_copy && !importing,
                )
                .on_hover_text("Create a new local Component and open it in Design.")
                .on_disabled_hover_text(
                    "Return to the Project and finish the active task to create a copy.",
                )
                .clicked()
                    && let Err(error) = library.begin_editable_copy(editor)
                {
                    library.error = Some(error);
                }
            }
            if show_actions
                && matches!(library.mode, Mode::Open)
                && let Some(entry) = library
                    .selected_entry()
                    .filter(|entry| entry.kind == Kind::System)
                && let Some(release) = &library.catalog.release
                && widgets::action(
                    ui,
                    "Create Project from System…",
                    widgets::Action::Ordinary,
                    details_ready && !importing,
                )
                .clicked()
            {
                match crate::reuse_ui::begin_published_system(
                    editor,
                    LibraryPin {
                        uid: entry.uid.clone(),
                        release: release.clone(),
                    },
                    entry.path.clone(),
                    entry.title.clone(),
                ) {
                    Ok(()) => complete = true,
                    Err(error) => library.error = Some(error),
                }
            }
            if matches!(library.mode, Mode::SceneTemplate) && library.catalog.release.is_none() {
                ui.weak("Install a Library release to link a reusable Scene to this Project.");
            } else if scene_picker && show_actions && details_ready && available {
                ui.weak(if added {
                    "Save the Scenario to keep the link."
                } else {
                    "Linking adds a Project dependency. Save the Scenario to keep the link."
                });
            }
            if show_actions && details_ready && matches!(library.mode, Mode::AddComponent) {
                if let Some(alias) = alias {
                    ui.weak(format!(
                        "Added to Project as {alias}. The dependency stays if you cancel placement."
                    ));
                } else if has_project_copy {
                    ui.weak("The editable Project copy stays if you cancel placement.");
                } else if bundle.is_some() && available {
                    ui.weak("Add an editable copy to this Project before placing it.");
                } else if available {
                    ui.weak("Add an exact Library dependency to this Project before placing it.");
                } else {
                    ui.weak("Create or open an editable saved Project to use this Component.");
                }
            }
            let actions = ui
                .add_enabled_ui(!importing, |ui| {
                    widgets::dialog::Footer {
                        accept: if show_actions {
                            match library.mode {
                                Mode::Open if project_action && added => "Added to Project",
                                Mode::Open if project_action => "Add to Project",
                                Mode::Open => "Open Read-only",
                                Mode::AddComponent if added => "Place Component",
                                Mode::AddComponent => "Add to Project",
                                Mode::AddSystem => "Review selection",
                                Mode::AddBehavior => "Add Behavior",
                                Mode::SceneTemplate => "Link Scene",
                                Mode::SimulationScene => "Use Scene",
                            }
                        } else {
                            ""
                        },
                        enabled: details_ready && available && !(project_action && added),
                        dismiss: if scene_picker { "Cancel" } else { "Close" },
                        remove: None,
                    }
                    .show_with_secondary(
                        ui,
                        (show_actions && project_action).then_some(widgets::dialog::Secondary {
                            label: if has_project_copy {
                                "Open Project Copy"
                            } else {
                                "Open Read-only"
                            },
                            enabled: details_ready,
                        }),
                    )
                })
                .inner;
            if actions.dismiss {
                complete = true;
            }
            if !complete
                && library.importing.is_none()
                && (actions.accept || actions.secondary)
                && let Some(path) = library.selected.clone()
            {
                match activate(editor, &mut library, path, actions.secondary) {
                    Ok(close) => complete = close,
                    Err(error) => library.error = Some(error),
                }
            }
        });
    if open && !complete || library.importing.is_some() {
        editor.library = Some(library);
    }
}

fn activate(
    editor: &mut Editor,
    library: &mut Library,
    path: PathBuf,
    open_source: bool,
) -> Result<bool, String> {
    if open_source {
        editor.request(Intent::Open(
            library.project_copy().map_or(path, Path::to_path_buf),
        ));
        return Ok(true);
    }
    if matches!(library.mode, Mode::AddComponent) {
        return activate_component(editor, library, path);
    }
    if matches!(library.mode, Mode::SimulationScene) {
        let (owner, revision) = library.destination.as_ref().ok_or("Open a System first.")?;
        if editor
            .document()
            .is_none_or(|document| document.digest() != *revision)
        {
            return Err("The System changed. Choose a Scene again from Test.".into());
        }
        crate::workbench::select_simulation_scene(editor, owner, path)?;
        return Ok(true);
    }
    let pin = library.selected_pin();
    if matches!(library.mode, Mode::SceneTemplate) {
        let destination = library
            .destination
            .as_ref()
            .ok_or("Open the Scenario setup first.")?;
        if let Some(project) = &library.project
            && project_manifest(&destination.0).as_ref() != Some(&project.manifest)
        {
            return Err("The Scenario's Project changed. Choose the Scene again.".into());
        }
        if library.project.is_none() {
            let uid = crate::resolution::read_source(&path)?
                .header()
                .uid
                .clone()
                .ok_or("The Library Scene needs a UID.")?;
            crate::scenario_ui::review_library_template(editor, destination, &path, &uid)?;
            crate::scenario_ui::link_template(editor, &path)?;
            return Ok(true);
        }
        let pin = pin
            .as_ref()
            .ok_or("Choose a Scene from a versioned Library snapshot.")?;
        crate::scenario_ui::review_library_template(editor, destination, &path, &pin.uid)?;
    }
    let mut alias = None;
    if let Some(pin) = &pin
        && let Some(project) = library.project.as_mut()
    {
        let _owner =
            editor.authoring_lease(project.manifest.parent().expect("Project directory"))?;
        alias = Some(crate::documents::ensure_library_pin(project, pin, &path)?);
        if matches!(library.mode, Mode::Open) {
            library.error = None;
            return Ok(false);
        }
    }
    if matches!(library.mode, Mode::Open | Mode::AddBehavior)
        && library.project_copy().is_none()
        && let Some((kind, origin)) = library.selected_bundle()
    {
        begin_bundled_import(editor, library, path, kind, origin)?;
        return Ok(false);
    }
    match library.mode {
        Mode::Open => editor.request(Intent::Open(path)),
        Mode::AddComponent => unreachable!("handled by activate_component"),
        Mode::SimulationScene => unreachable!("handled by the simulation Scene picker"),
        Mode::AddSystem => {
            let source = library.project_copy().map_or(path, Path::to_path_buf);
            crate::assembly_ui::use_catalog(editor, source)?;
        }
        Mode::AddBehavior => {
            let source = library.project_copy().map_or(path, Path::to_path_buf);
            attach_to_system(editor, library, source)?;
        }
        Mode::SceneTemplate => {
            let alias = alias.ok_or("The Library Scene dependency could not be saved.")?;
            let uid = pin.ok_or("The selected Library Scene is unavailable.")?.uid;
            if let Some(project) = &library.project {
                editor.update_project_presentation(project);
            }
            crate::scenario_ui::link_library_template(editor, alias, uid)?;
        }
    }
    Ok(true)
}

fn activate_component(
    editor: &mut Editor,
    library: &mut Library,
    path: PathBuf,
) -> Result<bool, String> {
    let destination = library
        .component_destination
        .as_ref()
        .ok_or("Open an editable assembly in a saved Project.")?;
    let project = library
        .project
        .as_ref()
        .ok_or("Create or open an editable saved Project.")?;
    let owner = project
        .manifest
        .parent()
        .ok_or("The Project has no folder.")?;
    if !editor.editable()
        || editor.edit_in_progress()
        || editor.active.as_ref() != Some(&destination.source)
        || editor.occurrence != destination.occurrence
        || editor
            .document()
            .is_none_or(|doc| doc.digest() != destination.revision || !doc.can_include_components())
        || project::directory(&destination.source) != Some(owner)
        || project::revision(&project.manifest)? != project.revision
    {
        return Err("The destination or Project changed. Open the Library again.".into());
    }

    let entry = library.selected_entry().ok_or("Choose a Component.")?;
    let revision = library
        .details
        .as_ref()
        .and_then(|details| details.as_ref().ok())
        .ok_or("Review the Component details first.")?
        .revision;
    if entry.path != path || path.canonicalize().ok().as_ref() != Some(&path) {
        return Err("The Component source changed. Open the Library again.".into());
    }
    let document = crate::resolution::read_source(&path)?;
    if document.digest() != revision
        || document.kind() != Kind::Component
        || document.header().uid.as_ref() != Some(&entry.uid)
        || document.header().version != entry.version
    {
        return Err("The Component source changed. Open the Library again.".into());
    }
    if let Some(pin) = library.selected_pin() {
        if let Some(alias) = library.pinned_alias(&pin) {
            if pin.source()? != path {
                return Err("The Project dependency does not resolve to this Component.".into());
            }
            crate::assembly_ui::use_project_component_reference(
                editor,
                path,
                Some(alias.clone()),
                project.manifest.clone(),
                project.revision,
                revision,
            )?;
            return Ok(true);
        }

        let _lease = editor.authoring_lease(owner)?;
        let project = library.project.as_mut().ok_or("Open a saved Project.")?;
        crate::documents::ensure_library_pin(project, &pin, &path)?;
        library.error = None;
        return Ok(false);
    }

    let (_, origin) = library
        .selected_bundle()
        .ok_or("Choose a Component from the bundled Library.")?;
    if let Some(copy) = library.project_copy() {
        if !project
            .definitions
            .iter()
            .any(|entry| entry.as_path() == copy)
            || copy.canonicalize().ok().as_deref() != Some(copy)
            || project::directory(copy) != Some(owner)
        {
            return Err("The Project copy changed. Open the Library again.".into());
        }
        let document = crate::resolution::read_source(copy)?;
        if document.kind() != Kind::Component || document.header().origin.as_ref() != Some(&origin)
        {
            return Err("The Project copy changed. Open the Library again.".into());
        }
        crate::assembly_ui::use_project_component_reference(
            editor,
            copy.to_path_buf(),
            None,
            project.manifest.clone(),
            project.revision,
            document.digest(),
        )?;
        return Ok(true);
    }

    begin_bundled_import(editor, library, path, Kind::Component, origin)?;
    Ok(false)
}

fn begin_bundled_import(
    editor: &Editor,
    library: &mut Library,
    path: PathBuf,
    kind: Kind,
    origin: DefinitionOrigin,
) -> Result<(), String> {
    let mut project = library.project.clone().ok_or("Open a saved Project.")?;
    let revision = library
        .details
        .as_ref()
        .and_then(|details| details.as_ref().ok())
        .ok_or("Review the Library resource details first.")?
        .revision;
    let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes())
        .map_err(|error| error.to_string())?;
    let import = if kind == Kind::Behavior {
        crate::documents::ensure_builtin_behavior
    } else {
        crate::documents::ensure_builtin_component
    };
    let owner = editor.authoring_lease(project.manifest.parent().expect("Project directory"))?;
    library.error = None;
    library.importing = Some(Job::spawn(move |_| {
        owner.verify_current()?;
        if path.canonicalize().ok().as_ref() != Some(&path)
            || crate::resolution::read_source(&path)?.digest() != revision
        {
            return Err("The Library resource changed. Open the Library again.".into());
        }
        let copy = import(&mut project, &path, &origin, uid)?;
        Ok(Imported::Bundled {
            project,
            origin,
            path: copy,
        })
    }));
    Ok(())
}

fn attach_to_system(editor: &mut Editor, library: &Library, source: PathBuf) -> Result<(), String> {
    let (owner, revision) = library
        .destination
        .as_ref()
        .ok_or("Choose an editable System in Develop.")?;
    editor.attach_behavior(owner.clone(), *revision, source)
}

fn browser_panes(ui: &mut egui::Ui, library: &mut Library) {
    const CATEGORY_WIDTH: f32 = 184.;
    const DETAIL_WIDTH: f32 = 320.;
    const FOOTER_HEIGHT: f32 = 80.;
    let gap = ui.spacing().item_spacing;
    let scene_picker = library.mode.picks_scene();
    let action_space = match library.mode {
        Mode::Open if library.catalog.release.is_some() => ui::theme::CONTROL_HEIGHT + gap.y,
        Mode::AddComponent | Mode::SceneTemplate => {
            ui.text_style_height(&egui::TextStyle::Small) + gap.y
        }
        _ => 0.,
    };
    let height = (ui.available_height() - FOOTER_HEIGHT - action_space - 2. * gap.y).max(24.);
    let category_space = if scene_picker {
        0.
    } else {
        CATEGORY_WIDTH + gap.x
    };
    let detail_gap = 10.;
    let results_width = ui.available_width() - category_space - DETAIL_WIDTH - gap.x - detail_gap;
    ui.horizontal_top(|ui| {
        if !scene_picker {
            pane(ui, CATEGORY_WIDTH, height, |ui| {
                scroll(ui, "library-categories", height, |ui| filters(ui, library));
            });
        }
        pane(ui, results_width, height, |ui| {
            let top = ui.cursor().top();
            browser_search(ui, library);
            let matches = matching_entries(library);
            scroll(
                ui,
                "library-entries",
                (height - (ui.cursor().top() - top)).max(24.),
                |ui| {
                    catalog_rows(ui, library, &matches);
                },
            );
        });
        ui.add_space(detail_gap);
        pane(ui, DETAIL_WIDTH, height, |ui| {
            let detail_id = ("library-details", library.selected.clone());
            scroll(ui, detail_id, height, |ui| details_panel(ui, library));
        });
    });
}

fn browser_search(ui: &mut egui::Ui, library: &mut Library) {
    search(ui, library);
    if library.mode.picks_scene() {
        filters(ui, library);
    }
}

fn pane(ui: &mut egui::Ui, width: f32, height: f32, contents: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, height),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_width(width);
            contents(ui);
        },
    );
}

fn scroll(
    ui: &mut egui::Ui,
    id: impl egui::AsIdSalt,
    height: f32,
    contents: impl FnOnce(&mut egui::Ui),
) {
    ui.spacing_mut().scroll = ui::theme::solid_scroll_style();
    egui::ScrollArea::vertical()
        .id_salt(id)
        .max_height(height)
        .auto_shrink([false, false])
        .show(ui, contents);
}

fn eligible(mode: Mode, kind: Kind) -> bool {
    match mode {
        Mode::Open => true,
        Mode::AddComponent => kind == Kind::Component,
        Mode::AddBehavior => kind == Kind::Behavior,
        Mode::AddSystem => kind.is_assembly(),
        Mode::SceneTemplate | Mode::SimulationScene => kind == Kind::Scene,
    }
}

fn matching_entries(library: &mut Library) -> Vec<usize> {
    let query = library.query.trim().to_lowercase();
    let matches: Vec<_> = library
        .catalog
        .entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            (passes_filter(library, entry) && entry.matches_query(&query)).then_some(index)
        })
        .collect();
    if library.selected.as_ref().is_some_and(|path| {
        !matches
            .iter()
            .any(|index| &library.catalog.entries[*index].path == path)
    }) {
        library.selected = None;
        library.details = None;
        library.preview = preview::Preview::default();
        library.detail_open = false;
    }
    matches
}

fn passes_filter(library: &Library, entry: &Entry) -> bool {
    eligible(library.mode, entry.kind)
        && library.kind_filter.is_none_or(|kind| kind == entry.kind)
        && library
            .category
            .as_ref()
            .is_none_or(|category| category == &entry.category)
}

fn search(ui: &mut egui::Ui, library: &mut Library) {
    let (label, placeholder) = if library.mode.picks_scene() {
        ("Search Scenes", "Search Scene names or categories")
    } else {
        (
            "Search Library",
            "Search names, categories, or capabilities",
        )
    };
    widgets::text_field::search_at_height(ui, &mut library.query, label, placeholder, 28.);
}

fn filters(ui: &mut egui::Ui, library: &mut Library) {
    let previous = library.kind_filter;
    let kinds = [
        (Kind::Component, "Components"),
        (Kind::Behavior, "Behaviors"),
        (Kind::System, "Systems"),
        (Kind::Scene, "Scene templates"),
    ];
    if kinds
        .iter()
        .filter(|(kind, _)| eligible(library.mode, *kind))
        .count()
        > 1
    {
        ui.selectable_value(&mut library.kind_filter, None, "All resources");
        for (kind, name) in kinds {
            if eligible(library.mode, kind) {
                ui.selectable_value(&mut library.kind_filter, Some(kind), name);
            }
        }
        ui.add_space(ui::theme::GAP);
    }
    if library.kind_filter != previous {
        library.category = None;
    }
    let categories = library
        .catalog
        .entries
        .iter()
        .filter(|entry| {
            eligible(library.mode, entry.kind)
                && library.kind_filter.is_none_or(|kind| kind == entry.kind)
        })
        .map(|entry| entry.category.as_str())
        .filter(|category| !category.is_empty())
        .collect::<BTreeSet<_>>();
    if categories.len() > 1 {
        let selected = library
            .category
            .as_deref()
            .unwrap_or("All categories")
            .to_owned();
        widgets::form::combo(ui, "library-category", &selected, |ui| {
            widgets::form::menu_choice(ui, &mut library.category, None, "All categories");
            for category in categories {
                widgets::form::menu_choice(
                    ui,
                    &mut library.category,
                    Some(category.to_owned()),
                    category,
                );
            }
        })
        .widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, "Library category")
        });
    }
}

fn catalog_rows(ui: &mut egui::Ui, library: &mut Library, matches: &[usize]) {
    for &index in matches {
        let entry = &library.catalog.entries[index];
        let show_kind = library.kind_filter.is_none() && !library.mode.picks_scene();
        let category = &entry.category;
        let tags = entry.tags.join(", ");
        let subtitle = if show_kind && category == entry.kind.label() {
            tags
        } else if tags.is_empty() {
            category.clone()
        } else {
            format!("{category} · {tags}")
        };
        let response = ui
            .push_id(&entry.path, |ui| {
                widgets::button::selected_item(
                    ui,
                    Icon::definition(entry.kind),
                    &entry.title,
                    &subtitle,
                    if show_kind { entry.kind.label() } else { "" },
                    widgets::button::ItemState {
                        available: true,
                        selected: library.selected.as_ref() == Some(&entry.path),
                        tags: &[],
                        detail: None,
                        height: 58.,
                        trailing_width: 0.,
                    },
                )
            })
            .inner;
        if response.clicked() {
            if library.selected.as_ref() != Some(&entry.path) {
                library.selected = Some(entry.path.clone());
                library.details = Some(Details::read(&entry.path));
                library.preview = preview::Preview::default();
            }
            library.detail_open = true;
        }
    }
    if matches.is_empty() && library.error.is_none() {
        ui.weak("No matching Library packages.");
        if widgets::action(ui, "Clear filters", widgets::Action::Ordinary, true).clicked() {
            library.category = None;
            library.kind_filter = None;
            library.query.clear();
        }
    }
    if !library.catalog.diagnostics.is_empty() {
        ui.collapsing(
            format!(
                "Unavailable packages ({})",
                library.catalog.diagnostics.len()
            ),
            |ui| {
                for diagnostic in &library.catalog.diagnostics {
                    ui.label(diagnostic);
                }
            },
        );
    }
}

fn details_panel(ui: &mut egui::Ui, library: &mut Library) {
    let Some(entry) = library
        .catalog
        .entries
        .iter()
        .find(|entry| library.selected.as_ref() == Some(&entry.path))
    else {
        ui.weak(if library.mode.picks_scene() {
            "Select a Scene to review its environment."
        } else {
            "Select a resource to review its model and details."
        });
        return;
    };
    ui.heading(&entry.title);
    if library.mode.picks_scene() {
        match &library.details {
            Some(Ok(details)) => scene_details(ui, library, entry, details),
            Some(Err(error)) => {
                ui.colored_label(ui::theme::WARNING.color(), error);
            }
            None => (),
        }
        return;
    }
    if entry.kind.label() == entry.category {
        ui.weak(&entry.category);
    } else {
        ui.weak(format!("{} · {}", entry.kind.label(), entry.category));
    }
    match &library.details {
        Some(Ok(details)) => {
            if details
                .physical
                .as_ref()
                .is_some_and(|facts| facts.solids > 0)
            {
                ui.add_space(ui::theme::GAP);
                library.preview.show(ui, &entry.path);
            }
            details.show(ui, entry, library.catalog.release.as_ref());
        }
        Some(Err(error)) => {
            ui.colored_label(ui::theme::WARNING.color(), error);
        }
        None => (),
    }
}

fn scene_details(ui: &mut egui::Ui, library: &Library, entry: &Entry, details: &Details) {
    if let Some(release) = &library.catalog.release {
        let pinned = library
            .project
            .as_ref()
            .and_then(|project| project.library.as_ref())
            .is_some_and(|library| &library.release == release);
        let source = if pinned {
            "Project Library"
        } else if bundled_snapshot(&entry.path).is_some() {
            "Bundled Library"
        } else {
            "Installed Library"
        };
        ui.weak(format!("{source} {} · Read-only", release.tag()));
    }
    ui.label(format!("Scene version {}", entry.version));
    if let Some(scene) = &details.scene {
        ui.add_space(ui::theme::GAP);
        let step = (scene.step_ns as f64 / 1_000_000.).to_string();
        widgets::inspector::readout(ui, "Scene physics step", &step, "ms");
        widgets::inspector::readout(ui, "Ground", if scene.ground { "On" } else { "Off" }, "");
        widgets::inspector::readout(ui, "Placements", &scene.placements.to_string(), "");
        widgets::inspector::readout(ui, "Frames", &scene.frames.to_string(), "");
    }
    egui::CollapsingHeader::new("Source identity").show(ui, |ui| {
        ui.label(entry.uid.as_str());
        if let Some(release) = &library.catalog.release {
            ui.label(release.commit());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_capability_labels_wrap_as_whole_chips() {
        let ctx = crate::ui_qualification::context();
        let labels = [
            "Battery",
            "Camera",
            "Computing Host",
            "IMU",
            "Joint actuation",
            "Joint encoder",
            "Light",
        ];
        ctx.run_ui(Default::default(), |ui| {
            ui.allocate_ui(egui::vec2(260., 120.), |ui| {
                ui.set_width(260.);
                let right = ui.max_rect().right();
                let chips = ui
                    .horizontal_wrapped(|ui| labels.map(|label| detail_tag(ui, label).rect))
                    .inner;
                let first_row = chips[0].center().y;
                assert!(chips.iter().any(|rect| rect.top() > first_row));
                for rect in chips {
                    assert!(rect.right() <= right, "{rect:?} exceeded {right}");
                    assert!(rect.height() < 24., "{rect:?} split its label");
                }
            });
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn scene_picker_keeps_the_release_review_and_link_visible_at_both_widths() {
        let (_folder, mut editor) = Editor::testing_rover();
        open_browser(&mut editor, Mode::SceneTemplate, None);
        let library = editor.library.as_mut().unwrap();
        library.catalog = discover(&crate::test_data::path("library"));
        library.catalog.release = Some(Release::new("v1.0.0", &"1".repeat(40)).unwrap());
        library.error = None;
        let entry = library
            .catalog
            .entries
            .iter()
            .find(|entry| entry.title == "Packaging bench")
            .unwrap();
        library.selected = Some(entry.path.clone());
        library.details = Some(Details::read(&entry.path));
        library.detail_open = true;
        let ctx = crate::ui_qualification::context();
        ctx.data_mut(|data| {
            data.insert_temp(egui::Id::new("native-tool-window"), true);
            data.insert_temp(
                egui::Id::new("native-modal-id"),
                SCENE_PICKER_ROUTE.to_owned(),
            );
        });
        for size in [egui::vec2(820., 520.), egui::vec2(560., 420.)] {
            let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(viewport),
                    ..Default::default()
                },
                |ui| show(ui.ctx(), &mut editor),
            );
            let visible = output
                .shapes
                .iter()
                .filter_map(|clipped| {
                    let egui::Shape::Text(text) = &clipped.shape else {
                        return None;
                    };
                    let rect = egui::Rect::from_min_size(text.pos, text.galley.size());
                    viewport
                        .intersect(clipped.clip_rect)
                        .contains_rect(rect)
                        .then(|| text.galley.job.text.clone())
                })
                .collect::<Vec<_>>();
            output.drop_without_applying_deltas();
            for label in [
                "Packaging bench",
                "Installed Library v1.0.0 · Read-only",
                "Scene physics step",
                "Cancel",
                "Link Scene",
            ] {
                assert!(
                    visible.iter().any(|text| text == label),
                    "{label} was clipped at {size:?}"
                );
            }
        }
    }

    #[test]
    fn wide_native_library_shows_multiple_results_and_the_footer() {
        let (_folder, mut editor) = Editor::testing_rover();
        open(&mut editor, Mode::AddComponent);
        let library = editor.library.as_mut().unwrap();
        library.catalog = discover(&crate::test_data::path("library"));
        library.catalog.release = Some(Release::new("v1.0.0", &"01".repeat(20)).unwrap());
        library.error = None;
        let entry = library
            .catalog
            .entries
            .iter()
            .find(|entry| entry.title == "Rigid Egg")
            .unwrap();
        library.selected = Some(entry.path.clone());
        library.details = Some(Details::read(&entry.path));
        let titles = library
            .catalog
            .entries
            .iter()
            .filter(|entry| entry.kind == Kind::Component)
            .map(|entry| entry.title.clone())
            .collect::<BTreeSet<_>>();
        let ctx = crate::ui_qualification::context();
        ctx.data_mut(|data| {
            data.insert_temp(egui::Id::new("native-tool-window"), true);
            data.insert_temp(
                egui::Id::new("native-modal-id"),
                "system-library".to_owned(),
            );
        });
        for (size, minimum_rows) in [(egui::vec2(1120., 752.), 5), (egui::vec2(860., 520.), 3)] {
            let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(viewport),
                    ..Default::default()
                },
                |ui| {
                    show(ui.ctx(), &mut editor);
                },
            );
            let visible = output
                .shapes
                .iter()
                .filter_map(|clipped| {
                    let egui::Shape::Text(text) = &clipped.shape else {
                        return None;
                    };
                    let rect = egui::Rect::from_min_size(text.pos, text.galley.size());
                    (viewport.intersect(clipped.clip_rect).contains_rect(rect))
                        .then_some((rect, text.galley.job.text.as_str()))
                })
                .collect::<Vec<_>>();
            let count = visible
                .iter()
                .filter(|(rect, label)| {
                    rect.left() > 208. && rect.right() < size.x - 344. && titles.contains(*label)
                })
                .count();
            assert!(
                count >= minimum_rows,
                "only {count} visible results at {size:?}"
            );
            assert!(
                visible.iter().any(|(_, label)| *label == "Close"),
                "Library footer clipped at {size:?}"
            );
            assert!(
                visible.iter().any(|(_, label)| {
                    *label == "Choose a reusable Component · Library v1.0.0"
                })
            );
            output.drop_without_applying_deltas();
        }
    }

    #[test]
    fn compact_library_details_return_to_the_same_filtered_list() {
        use crate::ui_qualification::{context, frame};
        let (_folder, mut editor) = Editor::testing_rover();
        open(&mut editor, Mode::Open);
        editor.library.as_mut().unwrap().query = "packaging bench".into();
        let ctx = context();
        let rows = frame(&ctx, &mut editor, vec![]);
        assert!(rows.contains_key("Packaging bench · Scene"));
        assert!(!rows.contains_key("Open Read-only"));
        // These clicks switch between different pages, so the target is expected to disappear.
        let activate = |editor: &mut Editor, name| {
            frame(&ctx, editor, vec![]);
            let id = ctx
                .data(|data| {
                    data.get_temp::<std::collections::BTreeMap<String, u64>>(egui::Id::new(
                        "control-test-widget-ids",
                    ))
                })
                .unwrap()[name];
            frame(
                &ctx,
                editor,
                vec![egui::Event::AccessKitActionRequest(
                    egui::accesskit::ActionRequest {
                        action: egui::accesskit::Action::Click,
                        target_tree: egui::accesskit::TreeId::ROOT,
                        target_node: egui::accesskit::NodeId(id),
                        data: None,
                    },
                )],
            );
        };
        activate(&mut editor, "Packaging bench · Scene");
        let details = frame(&ctx, &mut editor, vec![]);
        assert!(details.contains_key("Open Read-only"));
        assert!(!details.contains_key("Search Library"));
        activate(&mut editor, "Back to results");
        let rows = frame(&ctx, &mut editor, vec![]);
        assert!(
            rows.contains_key("Search Library") && rows.contains_key("Packaging bench · Scene")
        );
        assert_eq!(editor.library.as_ref().unwrap().query, "packaging bench");
        activate(&mut editor, "Close");
        assert!(editor.library.is_none());
    }

    #[test]
    fn library_labels_the_reusable_hub_as_a_component() {
        use crate::ui_qualification::{context, frame};
        let (_folder, mut editor) = Editor::testing_rover();
        open(&mut editor, Mode::Open);
        editor.library.as_mut().unwrap().query = "DDSM115".into();
        let rows = frame(&context(), &mut editor, vec![]);
        assert!(rows.contains_key("Waveshare DDSM115 · Component"));
        assert!(!rows.contains_key("Waveshare DDSM115 · System"));
    }

    #[test]
    fn library_component_placement_saves_the_pin_before_preview() {
        use crate::documents::DocumentSession;

        let folder = tempfile::tempdir().unwrap();
        let manifest = folder.path().join("project.xml");
        let system = folder.path().join("system.xml");
        let original = r#"<system schema="1" uid="uid://jrgeytcmjrgeytcmjrgeytcmjq"/>"#;
        std::fs::write(&manifest, r#"<project schema="1" uid="uid://i5duor2hi5duor2hi5duor2hi4" name="Library placement" entry="system.xml"><definition path="system.xml"/></project>"#).unwrap();
        std::fs::write(&system, original).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&manifest).unwrap());
        open(&mut editor, Mode::AddComponent);
        let mut library = editor.library.take().unwrap();
        let catalog = crate::documents::library_catalog().unwrap();
        let release = catalog.release.expect("Install the test Library snapshot");
        let source = catalog
            .source
            .join("components/fixtures-and-terrain/egg/component.xml");
        library.selected = Some(source.clone());
        library.details = Some(Details::read(&source));

        assert!(!activate(&mut editor, &mut library, source.clone(), false).unwrap());
        assert!(!crate::assembly_ui::placing_reference(&editor));
        let pin = library.selected_pin().unwrap();
        let stored = Project::open(&manifest).unwrap().library.unwrap();
        assert_eq!(stored.release, release);
        assert!(stored.definitions.values().any(|uid| uid == &pin.uid));
        assert_eq!(pin.source().unwrap(), source);
        assert!(activate(&mut editor, &mut library, source, false).unwrap());
        assert!(crate::assembly_ui::placing_reference(&editor));
        assert!(
            editor
                .document()
                .unwrap()
                .definition()
                .children()
                .is_empty()
        );
        assert_eq!(std::fs::read_to_string(system).unwrap(), original);
    }

    #[test]
    fn robot_v1_catalog_contains_valid_reusable_hardware() {
        let root = crate::test_data::path("library");
        let catalog = discover(&root);
        assert!(catalog.diagnostics.is_empty(), "{:?}", catalog.diagnostics);
        let robot = root.join("systems/robots/robot-v1/system.xml");
        assert!(
            catalog
                .entries
                .iter()
                .any(|entry| entry.path == robot && entry.kind == Kind::System),
            "Robot V1 is missing from the catalog"
        );

        for directory in [
            "computing-and-communications/jetson-orin-nano",
            "computing-and-communications/waveshare-ax210",
            "computing-and-communications/waveshare-usb-rs485",
            "lighting-and-indicators/ir-illuminator-48",
            "lighting-and-indicators/worklight-20w",
            "motion-and-mechanics/ddsm115",
            "power-and-safety/emergency-stop",
            "power-and-safety/ina226-power-monitor",
            "power-and-safety/makita-bl1860b",
            "power-and-safety/pololu-d24v90f5",
            "power-and-safety/xl4015-buck",
            "sensing/bno085-imu",
            "sensing/gnss-active-antenna",
            "sensing/oak-d-lite-af",
            "sensing/realsense-d435",
            "sensing/rplidar-a1",
            "sensing/tfmini-s",
            "sensing/vl53l1x",
            "sensing/vl53l5cx",
            "sensing/zed-f9p-rtk",
        ] {
            let path = root
                .join("components")
                .join(directory)
                .join("component.xml");
            assert!(
                catalog
                    .entries
                    .iter()
                    .any(|entry| entry.path == path && entry.kind == Kind::Component),
                "{directory} is missing from the catalog"
            );
        }

        let camera = Details::read(&root.join("components/sensing/oak-d-lite-af/component.xml"))
            .expect("The OAK-D Lite physical/camera Component must resolve");
        assert!(camera.capabilities.contains("Perception"));
        let camera_facts = camera.physical.unwrap();
        assert!(camera_facts.solids > 0);
        assert_eq!(camera_facts.components, 1);

        let battery =
            Details::read(&root.join("components/power-and-safety/makita-bl1860b/component.xml"))
                .expect("The Makita pack must be a resolvable reusable energy Component");
        assert_eq!(battery.battery.unwrap()[0], 108.);
        assert!(battery.physical.unwrap().mass_kg.is_some());

        let wheel =
            Details::read(&root.join("components/motion-and-mechanics/ddsm115/component.xml"))
                .expect("The imported wheel model must resolve");
        let wheel_facts = wheel.physical.unwrap();
        assert_eq!(wheel_facts.components, 0);
        assert_eq!((wheel_facts.solids, wheel_facts.joints), (2, 1));
        assert_eq!(wheel_facts.mass_kg, Some(0.765));

        let robot = Details::read(&root.join("systems/robots/robot-v1/system.xml"))
            .expect("The composed Robot V1 and all of its children must resolve");
        assert!(robot.capabilities.contains("Joint actuation"));
        assert!(robot.capabilities.contains("Joint encoder"));
        let robot_facts = robot.physical.unwrap();
        assert!(robot_facts.components >= 12);
        assert!(robot_facts.solids >= 12);
        assert!(robot_facts.joints >= 2);
    }

    #[test]
    fn malformed_package_keeps_valid_systems_and_scenes_discoverable() {
        let folder = tempfile::tempdir().unwrap();
        for (relative, source) in [
            (
                "systems/cube/system.xml",
                r#"<system schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Cube"/>"#,
            ),
            (
                "systems/motion/wheel/system.xml",
                r#"<system schema="1" uid="uid://ambqgaydambqgaydambqgaydam" name="Wheel"/>"#,
            ),
            ("systems/motion/broken/system.xml", "<unclosed"),
            (
                "scenes/room/scene.xml",
                r#"<scene schema="1" uid="uid://aibaeaqcaibaeaqcaibaeaqcai" name="Room"/>"#,
            ),
        ] {
            let path = folder.path().join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, source).unwrap();
        }
        let catalog = discover(folder.path());
        assert_eq!(
            catalog
                .entries
                .iter()
                .map(|entry| entry.title.as_str())
                .collect::<BTreeSet<_>>(),
            BTreeSet::from(["Cube", "Room", "Wheel"])
        );
        assert_eq!(catalog.diagnostics.len(), 1);
        assert!(catalog.diagnostics[0].contains("broken/system.xml"));
    }

    #[test]
    fn blue_led_and_esp32_are_reusable_library_entries_with_sourced_fidelity() {
        let root = crate::test_data::path("library");
        let catalog = discover(&root);
        for (directory, capability, spec) in [
            (
                "lighting-and-indicators/blue-led",
                "Direct light beam",
                "0.9 cd",
            ),
            (
                "computing-and-communications/esp32-devkitc-v4",
                "Computing Host",
                "38 header pins",
            ),
        ] {
            let path = root
                .join("components")
                .join(directory)
                .join("component.xml");
            assert!(catalog.entries.iter().any(|entry| entry.path == path));
            let details = Details::read(&path).unwrap();
            assert!(details.capabilities.contains(capability));
            assert!(
                details
                    .resources
                    .contains(&"Needs power from its containing System")
            );
            assert!(
                details
                    .fidelity
                    .iter()
                    .any(|(quality, text)| quality == "Sourced" && text.contains(spec))
            );
        }
    }

    #[test]
    fn motor_details_report_capabilities_requirements_and_documented_limits() {
        let motor = crate::test_data::path(
            "library/components/motion-and-mechanics/dc-gearmotor/component.xml",
        );
        let details = Details::read(&motor).unwrap();
        assert_eq!(
            details.capabilities,
            BTreeSet::from(["Joint actuation", "Joint brake", "Joint encoder"])
        );
        assert_eq!(
            details.resources,
            [
                "Needs power from its containing System",
                "Needs a System Host"
            ]
        );
        assert!(
            details
                .fidelity
                .iter()
                .any(|(quality, text)| quality == "Unsupported" && text.contains("backlash"))
        );
    }
}
