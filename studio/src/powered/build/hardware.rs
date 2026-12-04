//! Resolve runtime requirements and compile-check each selected physical System.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use crate::{
    file_io::FileStamp,
    linux_setup::Stage,
    resolution::{Occurrence, ResolvedRoot},
    resources::{Origin, Scope, physical::DriverHost},
    runtime::native::linux_vm::apt,
    source::{Assembly, Definition, HostTarget, Kind},
};

mod application;
mod candidate;

pub(crate) use candidate::{Candidate, CandidateStage, build_candidate};
mod gpio;
mod serial;
mod usb;

pub(crate) use gpio::gpio_requirements;
pub(crate) use serial::serial_requirements;
pub(crate) use usb::usb_requirements;

use super::{
    CargoOutput, CheckedInputs, apt_requirements, cargo_metadata_on, cargo_resolution,
    composition::{self, SystemContract},
    ensure_driver_cache, generated_package, lease, linked_application_manifest,
    linux_environment::{self, CheckEnvironment, Profile},
    program_bindings, resolved_sdk, workspace,
};

pub(crate) struct HardwareRequirements {
    pub(crate) system: Scope,
    pub(crate) host: Origin,
    pub(crate) target: HostTarget,
    pub(crate) runtime_apt: Vec<apt::Requirement>,
}

pub(crate) struct HardwareCheck {
    pub(crate) system: Scope,
    pub(crate) target: HostTarget,
    pub(crate) host: Origin,
    pub(crate) runtime_apt: Vec<apt::Requirement>,
    pub(crate) success: bool,
    pub(crate) diagnostics: String,
    pub(crate) rust_inputs: Result<CheckedInputs, String>,
    pub(crate) constructor: ConstructorCoverage,
}

pub(crate) enum ConstructorCoverage {
    Included,
    Skipped(String),
}

impl ConstructorCoverage {
    pub(crate) fn label(&self, success: bool) -> &'static str {
        match self {
            Self::Included if success => "Hardware application constructor checked",
            Self::Included => "Hardware application constructor included in compile check",
            Self::Skipped(_) => "Packages and typed connections only",
        }
    }

    pub(crate) fn skip_reason(&self) -> Option<&str> {
        match self {
            Self::Included => None,
            Self::Skipped(reason) => Some(reason),
        }
    }
}

pub(crate) fn check_system(
    root: &ResolvedRoot,
    cancel: &AtomicBool,
    progress: &dyn Fn(Option<Stage>),
) -> Result<HardwareCheck, String> {
    if root.root().kind() != Kind::System {
        return Err("Open the System to check its hardware application.".into());
    }
    let assignments = crate::resources::physical::resolve(root)?;
    check(root, &assignments, cancel, progress)?
        .into_iter()
        .find(|result| result.system.is_empty())
        .ok_or_else(|| {
            "Choose a physical Host and add a Driver, Behavior or Controller to check.".into()
        })
}

impl HardwareRequirements {
    pub(crate) fn host_request(&self) -> Result<phoxal_host::Request, String> {
        let target = development_target(&self.target)?;
        phoxal_host::Request::new(target, self.runtime_apt.iter().map(ToString::to_string))
    }
}

pub(crate) fn development_target(target: &HostTarget) -> Result<phoxal_host::Target, String> {
    use super::linux_environment::Profile;

    match Profile::select(Some(target)) {
        Ok(Profile::RaspberryPi) => Ok(phoxal_host::Target::RaspberryPi2B),
        Ok(Profile::JetsonCpu) => Ok(phoxal_host::Target::JetsonOrinNano),
        Ok(Profile::Virtual) | Err(_) => Err(format!(
            "Choose a supported Raspberry Pi 2B or Jetson Orin Nano Development Host target. The selected target is {}/{}/{} ({}).",
            target.os, target.arch, target.environment, target.rust_target
        )),
    }
}

pub(crate) fn require_candidate_target(
    root: &ResolvedRoot,
    manifest: &phoxal_host::candidate::Manifest,
) -> Result<(), String> {
    let uid = root.root().header().uid.as_ref().map(|uid| uid.as_str());
    let host = root
        .system_host(&[])
        .ok_or("The saved System has no Computing Host.")?;
    if uid != Some(manifest.system_uid())
        || host.to_string() != manifest.gpio_requirements().host
        || development_target(host_target(root, host)?)? != manifest.target()
    {
        return Err(
            "The candidate belongs to a different System or Development Host target.".into(),
        );
    }
    Ok(())
}

pub(crate) fn requirements(
    root: &ResolvedRoot,
    assignments: &BTreeMap<Scope, DriverHost>,
    cancel: &AtomicBool,
    progress: &dyn Fn(Stage),
) -> Result<Vec<HardwareRequirements>, String> {
    let _lease = lease(cancel)?;
    Ok(prepare_systems(
        root,
        assignments,
        Preparation::Requirements(progress),
        cancel,
    )?
    .into_iter()
    .map(|system| system.requirements)
    .collect())
}

pub(crate) fn check(
    root: &ResolvedRoot,
    assignments: &BTreeMap<Scope, DriverHost>,
    cancel: &AtomicBool,
    progress: &dyn Fn(Option<Stage>),
) -> Result<Vec<HardwareCheck>, String> {
    super::settings::check(root)?;
    let _lease = lease(cancel)?;
    prepare_systems(root, assignments, Preparation::Check(progress), cancel)?
        .into_iter()
        .map(|system| system.check(cancel))
        .collect()
}

const INPUTS_CHANGED: &str = "The hardware application's Rust inputs changed during the compile check. Check the current source again.";

#[derive(Clone, Copy)]
enum Preparation<'a> {
    Requirements(&'a dyn Fn(Stage)),
    Check(&'a dyn Fn(Option<Stage>)),
    Candidate,
}

impl Preparation<'_> {
    const fn uses_constructor(self) -> bool {
        matches!(self, Self::Check(_) | Self::Candidate)
    }
}

struct PreparedSystem {
    directory: PathBuf,
    source: PathBuf,
    application: String,
    requirements: HardwareRequirements,
    metadata: serde_json::Value,
    preparation_inputs: BTreeMap<PathBuf, FileStamp>,
    constructor: Option<ConstructorCoverage>,
}

impl PreparedSystem {
    fn check(self, cancel: &AtomicBool) -> Result<HardwareCheck, String> {
        let HardwareRequirements {
            system,
            host,
            target,
            runtime_apt,
        } = self.requirements;
        // Cargo checks host-side proc macros and build dependencies as well as
        // libraries for the target. Its target-filtered metadata can omit the
        // actual host inputs, so use the complete locked graph for freshness.
        let compiler_metadata = locked_metadata(&self.directory, None, cancel)?;
        let inputs = CheckedInputs::capture_hardware(&compiler_metadata, &self.directory, cancel)?;
        let reviewed = inputs
            .reviewed_files()
            .map_err(|_| INPUTS_CHANGED.to_owned())?;

        let rust_target = target.rust_target.as_str();
        let metadata = locked_metadata(&self.directory, Some(rust_target), cancel)?;
        // The first resolution is allowed to prepare Cargo.lock. Only its
        // agreement with the locked resolution under our captured files makes
        // its APT declarations and package selection usable here.
        if metadata != self.metadata {
            return Err(INPUTS_CHANGED.into());
        }
        if locked_metadata(&self.directory, None, cancel)? != compiler_metadata {
            return Err(INPUTS_CHANGED.into());
        }
        let verify = || -> Result<(), String> {
            if self
                .preparation_inputs
                .iter()
                .any(|(path, stamp)| FileStamp::read(path).as_ref() != Some(stamp))
            {
                return Err(INPUTS_CHANGED.into());
            }
            reviewed.verify_current().map_err(|_| INPUTS_CHANGED.into())
        };
        verify()?;
        let cache = crate::bindings::artifact_directory()?
            .canonicalize()
            .map_err(|error| format!("Cannot open the Build cache: {error}"))?
            .join("hardware-checks");
        ensure_driver_cache(&cache)?;
        let builder =
            linux_environment::physical_builder(&target, &metadata, &cache, &self.source, cancel)?;
        if builder.cargo_target != rust_target {
            return Err("The hardware builder selected a different Rust target.".into());
        }
        let lockfile = self.directory.join("Cargo.lock");
        let lock = FileStamp::read(&lockfile).ok_or("Hardware check has no Cargo lockfile.")?;
        let result =
            builder.check_hardware(&self.directory, &compiler_metadata, &inputs, &cache, cancel)?;
        verify()?;
        builder.require_current(Some(&self.source))?;
        if FileStamp::read(&lockfile).as_ref() != Some(&lock) {
            return Err(INPUTS_CHANGED.into());
        }

        Ok(HardwareCheck {
            system,
            host,
            target,
            runtime_apt,
            success: result.output.success,
            diagnostics: result.output.diagnostics(),
            rust_inputs: result
                .compiler_inputs
                .map(|()| inputs)
                .map_err(|error| error.to_string()),
            constructor: self
                .constructor
                .expect("check preparation records the constructor coverage"),
        })
    }
}

pub(super) fn locked_metadata(
    directory: &Path,
    target: Option<&str>,
    cancel: &AtomicBool,
) -> Result<serde_json::Value, String> {
    let (output, _) =
        cargo_resolution::metadata(directory, target, cargo_resolution::Request::Locked, cancel)?;
    read_metadata(output)
}

fn read_metadata(output: CargoOutput) -> Result<serde_json::Value, String> {
    if !output.success || output.truncated {
        return Err(format!(
            "Could not resolve hardware Cargo inputs.\n{}",
            output.diagnostics()
        ));
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("Could not read hardware Cargo metadata: {error}"))
}

fn capture_input(inputs: &mut BTreeMap<PathBuf, FileStamp>, path: &Path) -> Result<(), String> {
    let stamp = FileStamp::read(path).ok_or_else(|| {
        format!(
            "Cannot capture the hardware Cargo input at {}.",
            path.display()
        )
    })?;
    if let Some(previous) = inputs.get(path) {
        if *previous != stamp {
            return Err(INPUTS_CHANGED.into());
        }
    } else {
        inputs.insert(path.to_path_buf(), stamp);
    }
    Ok(())
}

fn prepare_systems(
    root: &ResolvedRoot,
    assignments: &BTreeMap<Scope, DriverHost>,
    preparation: Preparation<'_>,
    cancel: &AtomicBool,
) -> Result<Vec<PreparedSystem>, String> {
    let bindings = program_bindings(root);
    let mut result = Vec::new();
    for occurrence in &root.occurrences {
        let document = &root.definitions[&occurrence.source].document;
        if document.kind() != Kind::System {
            continue;
        }
        let Definition::Assembly(system) = document.definition() else {
            continue;
        };
        let scope = &occurrence.path.instances;
        let drivers = assignments
            .iter()
            .filter(|(driver, _)| driver.starts_with(scope));
        if drivers.clone().next().is_none() && system.integration.programs().next().is_none() {
            continue;
        }
        let host = root
            .system_host(scope)
            .ok_or("Choose a Computing Host for this executable System.")?;
        let target = host_target(root, host)?;
        match preparation {
            Preparation::Requirements(_) if target.os.as_str() != "linux" => continue,
            Preparation::Requirements(progress) => {
                super::managed_check_readiness()?.prepare(cancel, progress)?;
            }
            Preparation::Check(progress) => {
                let profile = Profile::select(Some(target))?;
                linux_environment::hardware_check_readiness(profile)?
                    .prepare(cancel, |stage| progress(Some(stage)))?;
                progress(None);
                CheckEnvironment::open(profile)?;
            }
            Preparation::Candidate => (),
        }
        let mut inputs = BTreeMap::new();
        let mut preparation_inputs = BTreeMap::new();
        for program in system.integration.programs() {
            let (manifest, _) = root.program_code(&occurrence.source, program)?;
            if preparation.uses_constructor() {
                capture_input(&mut preparation_inputs, &manifest)?;
            }
            inputs.insert(manifest, None);
        }
        let mut driver_inputs = BTreeMap::new();
        for (scope, assignment) in drivers {
            let manifest = &assignment.manifest;
            let canonical = manifest
                .canonicalize()
                .map_err(|error| format!("Cannot open {}: {error}", manifest.display()))?;
            if !bindings.sources.contains_key(&canonical) {
                return Err(format!(
                    "Driver workspace {} must remain inside its owning Component.",
                    manifest.display()
                ));
            }
            if !inputs.get(&canonical).is_some_and(Option::is_some) {
                if preparation.uses_constructor() {
                    capture_input(&mut preparation_inputs, &canonical)?;
                    let hardware = canonical
                        .parent()
                        .expect("Driver manifest has a parent")
                        .join("hardware/Cargo.toml");
                    capture_input(&mut preparation_inputs, &hardware)?;
                }
                let (layout, _) = workspace::layout(&canonical, cancel)?;
                inputs.insert(canonical.clone(), Some(layout));
            }
            driver_inputs.insert(scope.clone(), canonical);
        }
        let contract = match preparation {
            Preparation::Requirements(_) => SystemContract::default(),
            Preparation::Check(_) | Preparation::Candidate => {
                composition::system_contract(root, occurrence, system)?
            }
        };
        let factory = preparation.uses_constructor().then_some(FactorySource {
            root,
            occurrence,
            system,
            drivers: driver_inputs,
        });
        let (directory, application, constructor) = prepare(
            inputs,
            &bindings,
            target,
            preparation,
            contract,
            factory,
            cancel,
        )
        .map_err(|error| format!("{} on {host}: {error}", occurrence.source.display()))?;
        if preparation.uses_constructor() {
            capture_input(&mut preparation_inputs, &directory.join("Cargo.toml"))?;
            let source = if matches!(preparation, Preparation::Candidate) {
                "src/main.rs"
            } else {
                "src/lib.rs"
            };
            capture_input(&mut preparation_inputs, &directory.join(source))?;
        }
        let rust_target = target.rust_target.as_str();
        let graph = match preparation {
            Preparation::Requirements(_) => None,
            Preparation::Check(_) => Some(super::effective_locks::Graph::HardwareCheck),
            Preparation::Candidate => Some(super::effective_locks::Graph::Hardware),
        };
        let (output, _) = match graph {
            Some(graph) => super::effective_locks::metadata(
                &root.entry,
                &occurrence.definition,
                graph,
                rust_target,
                &directory,
                cancel,
            )?,
            None => cargo_metadata_on(&directory, Some(rust_target), cancel)?,
        };
        let metadata = read_metadata(output)?;
        resolved_sdk(&metadata)?;
        let runtime_apt = if target.os.as_str() == "linux" {
            apt_requirements::selected_packages(&metadata, Profile::select(Some(target))?)?
                .runtime
                .into_values()
                .collect()
        } else {
            Vec::new()
        };
        result.push(PreparedSystem {
            directory,
            source: root.entry.clone(),
            application,
            metadata,
            preparation_inputs,
            constructor,
            requirements: HardwareRequirements {
                system: scope.clone(),
                host: host.clone(),
                target: target.clone(),
                runtime_apt,
            },
        });
    }
    Ok(result)
}

struct FactorySource<'a> {
    root: &'a ResolvedRoot,
    occurrence: &'a Occurrence,
    system: &'a Assembly,
    drivers: BTreeMap<Scope, PathBuf>,
}

pub(super) fn host_target<'a>(
    root: &'a ResolvedRoot,
    host: &Origin,
) -> Result<&'a HostTarget, String> {
    host_computing(root, host)?
        .target
        .as_ref()
        .ok_or_else(|| format!("Choose a physical target for Computing Host {host}."))
}

pub(super) fn host_computing<'a>(
    root: &'a ResolvedRoot,
    host: &Origin,
) -> Result<&'a crate::source::Computing, String> {
    root.occurrences
        .iter()
        .find(|occurrence| occurrence.path.instances == host.scope)
        .and_then(
            |occurrence| match root.definitions[&occurrence.source].document.definition() {
                Definition::Assembly(assembly) => assembly
                    .computing
                    .iter()
                    .find(|computing| computing.id == host.capability),
                _ => None,
            },
        )
        .ok_or_else(|| format!("Computing Host {host} is unavailable."))
}

fn prepare(
    inputs: BTreeMap<PathBuf, Option<workspace::Layout>>,
    bindings: &super::ProgramBindings<'_>,
    target: &HostTarget,
    preparation: Preparation<'_>,
    SystemContract { mut code, packages }: SystemContract,
    factory: Option<FactorySource<'_>>,
    cancel: &AtomicBool,
) -> Result<(PathBuf, String, Option<ConstructorCoverage>), String> {
    let kind = match preparation {
        Preparation::Requirements(_) => "hardware_requirements",
        Preparation::Check(_) => {
            code.push_str(&workspace::physical_target_assertion(target));
            "hardware_system_check"
        }
        Preparation::Candidate => {
            code.push_str(&workspace::physical_target_assertion(target));
            "hardware_application"
        }
    };
    let mut selected = Vec::new();
    let mut providers = BTreeMap::new();
    for (index, (path, layout)) in inputs.iter().enumerate() {
        let alias = format!("selected_{index}");
        if let Some(layout) = layout {
            if preparation.uses_constructor() {
                let shared = packages.get(path);
                let api_alias = shared.map_or_else(
                    || format!("selected_api_{index}"),
                    |(alias, _)| alias.clone(),
                );
                if let Some(assertion) = layout.provider_assertion(&api_alias, &alias)? {
                    code.push_str(&assertion);
                    let entry = layout.provider_entry()?.expect("checked provider entry");
                    providers.insert(path.clone(), format!("::{alias}{entry}"));
                    if shared.is_none() {
                        selected.push((api_alias, path.as_path(), Some(&layout.api)));
                    }
                }
            }
            selected.push((alias, path.as_path(), Some(&layout.hardware)));
        } else if !packages.contains_key(path) {
            selected.push((alias, path.as_path(), None));
        }
    }
    let contracts = packages
        .iter()
        .map(|(path, (alias, package))| (alias.as_str(), path.as_path(), Some(package)));
    let selected = selected
        .iter()
        .map(|(alias, path, package)| (alias.as_str(), *path, *package));
    let mut manifest = linked_application_manifest(kind, contracts.chain(selected), bindings)?;
    let mut cadences = String::new();
    let constructor = factory
        .map(|factory| {
            factory.append_application(&mut code, &mut cadences, &providers, &packages, cancel)
        })
        .transpose()?;
    if matches!(constructor, Some(ConstructorCoverage::Included)) {
        manifest["lib"]["crate-type"] = toml_edit::value(toml_edit::Array::from_iter(["rlib"]));
        code.push_str("\n#[allow(dead_code)] mod hardware_resource_wire {\n");
        code.push_str(include_str!(
            "../../../../crates/host/src/resources/protocol.rs"
        ));
        code.push_str("\n}\n");
        let mut serde = toml_edit::InlineTable::new();
        serde.insert("version", "1".into());
        serde.insert("features", toml_edit::Array::from_iter(["derive"]).into());
        manifest["dependencies"]["serde"] = toml_edit::value(serde);
        manifest["dependencies"]["serde_json"] = toml_edit::value("1");
    }
    manifest["dependencies"]["phoxal"]["features"] =
        toml_edit::value(toml_edit::Array::from_iter(["std"]));
    let (directory, application) = if matches!(preparation, Preparation::Candidate) {
        if let Some(ConstructorCoverage::Skipped(reason)) = &constructor {
            return Err(reason.clone());
        }
        code.push_str("fn physical_cadences() -> Vec<hardware_resource_wire::Cadence> {\nuse hardware_resource_wire::Cadence;\nvec![\n");
        code.push_str(&cadences);
        code.push_str("]\n}\n");
        code.push_str(include_str!("./composition/hardware_resources.rs"));
        super::generated_application(kind, manifest, &code)?
    } else {
        generated_package(kind, manifest, &code)?
    };
    let directory = directory
        .canonicalize()
        .map_err(|error| format!("Cannot open the generated hardware application: {error}"))?;
    Ok((directory, application, constructor))
}

#[cfg(all(test, target_os = "macos", target_arch = "aarch64"))]
mod tests {
    use std::fs;

    use super::*;
    use phoxal::model::identity::ObjectId;

    #[test]
    #[ignore = "requires the managed Linux builder"]
    fn hardware_check_rejects_runtime_apt_changed_before_the_input_capture() {
        const TARGET: &str = "aarch64-unknown-linux-gnu";
        let scratch = tempfile::tempdir().unwrap();
        let directory = scratch.path().canonicalize().unwrap();
        fs::create_dir(directory.join("src")).unwrap();
        fs::write(directory.join("src/lib.rs"), "pub fn check() {}\n").unwrap();
        let manifest = directory.join("Cargo.toml");
        let original = concat!(
            "[package]\nname = 'hardware-apt-race'\nversion = '0.0.0'\nedition = '2024'\n",
            "[package.metadata.phoxal.requirements.apt]\nruntime = ['proof-runtime=1.0']\n",
            "[workspace]\n",
        );
        fs::write(&manifest, original).unwrap();
        let cancel = AtomicBool::new(false);
        let (output, _) = cargo_metadata_on(&directory, Some(TARGET), &cancel).unwrap();
        let metadata = read_metadata(output).unwrap();
        let runtime_apt = apt_requirements::selected_packages(&metadata, Profile::Virtual)
            .unwrap()
            .runtime
            .into_values()
            .collect::<Vec<_>>();
        assert_eq!(runtime_apt[0].to_string(), "proof-runtime=1.0");

        fs::write(&manifest, original.replace("1.0", "2.0")).unwrap();
        let stale = PreparedSystem {
            source: manifest,
            directory,
            application: String::new(),
            metadata,
            preparation_inputs: BTreeMap::new(),
            requirements: HardwareRequirements {
                system: Vec::new(),
                host: Origin {
                    scope: Vec::new(),
                    capability: ObjectId::new("computer").unwrap(),
                },
                target: HostTarget {
                    os: ObjectId::new("linux").unwrap(),
                    arch: ObjectId::new("aarch64").unwrap(),
                    environment: ObjectId::new("ubuntu-24-04").unwrap(),
                    rust_target: ObjectId::new(TARGET).unwrap(),
                },
                runtime_apt,
            },
            constructor: Some(ConstructorCoverage::Included),
        };
        assert_eq!(stale.check(&cancel).err().as_deref(), Some(INPUTS_CHANGED));
    }
}
