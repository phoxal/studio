//! Real Cargo Host applications, captured before the Run worker receives any active authority.
use super::*;

pub(crate) mod composition;
pub(crate) mod dep_witness;
mod diagnostics;
pub(crate) use diagnostics::{AuthoredCode, DiagnosticOrigin, authored_source};
pub(crate) mod driver_settings;
mod fingerprint;
pub(crate) use fingerprint::{CheckedInputs, ReviewedInputs, fingerprint};
mod apt_requirements;
mod cargo_resolution;
mod effective_locks;
pub(crate) mod hardware;
mod linux_builder;
mod linux_environment;
pub(crate) use linux_environment::{HostPlatform, LinuxHosts, LinuxReadiness};
mod linux_metadata;
mod mapping;
pub(crate) mod native_inputs;
mod port_inventory_artifact;
pub(crate) mod scenario;
pub(crate) mod settings;
pub(crate) mod standalone;
pub(crate) mod workspace;
use sha2::{Digest, Sha256};
use std::{
    fs,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

fn rust_field_path(port: &crate::source::PortPath) -> String {
    port.as_str()
        .split('.')
        .map(|field| format!(".r#{field}"))
        .collect()
}

/// Cargo command evidence for this preparation, not global or concurrent build activity.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct CargoBuilds {
    pub metadata_commands: u32,
    pub rustc_commands: u32,
    pub rebuilt_artifacts: u32,
    pub artifact_counts_complete: bool,
}
impl Default for CargoBuilds {
    fn default() -> Self {
        Self {
            metadata_commands: 0,
            rustc_commands: 0,
            rebuilt_artifacts: 0,
            artifact_counts_complete: true,
        }
    }
}
impl CargoBuilds {
    pub fn add(&mut self, other: &Self) {
        self.metadata_commands += other.metadata_commands;
        self.rustc_commands += other.rustc_commands;
        self.rebuilt_artifacts += other.rebuilt_artifacts;
        self.artifact_counts_complete &= other.artifact_counts_complete;
    }
    pub(crate) fn artifacts(&mut self, output: &CargoOutput) {
        self.artifact_counts_complete &= !output.truncated;
        for line in output.stdout.split(|b| *b == b'\n') {
            if let Ok(value) = serde_json::from_slice::<serde_json::Value>(line)
                && value["reason"] == "compiler-artifact"
                && value["fresh"] == false
            {
                self.rebuilt_artifacts += 1;
            }
        }
    }
}
pub(crate) struct Lease {
    file: fs::File,
}
impl Drop for Lease {
    fn drop(&mut self) {
        // A subprocess can temporarily inherit the descriptor between fork and exec.
        let _ = self.file.unlock();
    }
}
pub(crate) fn lease(cancel: &AtomicBool) -> Result<Lease, String> {
    lease_at(&crate::bindings::artifact_directory()?, cancel)
}
/// Builds and maintenance share one lock across Studio and CLI processes.
pub(crate) fn lease_at(root: &std::path::Path, cancel: &AtomicBool) -> Result<Lease, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Preparation cancelled".into());
    }
    fs::create_dir_all(root).map_err(|e| format!("Cannot access build cache: {e}"))?;
    lease_file(&root.join(".phoxal-cache.lock"), cancel)
}

fn lease_file(path: &Path, cancel: &AtomicBool) -> Result<Lease, String> {
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK);
    }
    let file = options
        .open(path)
        .map_err(|error| format!("Cannot open {}: {error}", path.display()))?;
    if !file
        .metadata()
        .map_err(|error| error.to_string())?
        .is_file()
    {
        return Err(format!("{} must be an ordinary file.", path.display()));
    }
    acquire_lease(file, path, cancel)
}

fn acquire_lease(file: fs::File, path: &Path, cancel: &AtomicBool) -> Result<Lease, String> {
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err("Preparation cancelled".into());
        }
        match file.try_lock() {
            Ok(()) => return Ok(Lease { file }),
            Err(fs::TryLockError::WouldBlock) => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(fs::TryLockError::Error(error)) => {
                return Err(format!("Cannot lock {}: {error}", path.display()));
            }
        }
    }
}
pub(crate) const DEFAULT_REGISTRY: &str = "crates-io";
pub(crate) const SDK_PACKAGE: &str = "phoxal";

pub(crate) enum BindingSource<'a> {
    Driver(&'a crate::source::SourceDocument),
    Scenario(&'a ResolvedRoot),
}

impl BindingSource<'_> {
    pub(super) fn render(&self) -> Result<String, String> {
        match self {
            Self::Driver(document) => crate::bindings::driver_source(document),
            Self::Scenario(root) => crate::bindings::scenario_source(root),
        }
        .map_err(|error| error.to_string())
    }
}

pub(crate) struct ProgramBindings<'a> {
    context: &'a Path,
    pub(super) sources: BTreeMap<PathBuf, BindingSource<'a>>,
}

impl<'a> ProgramBindings<'a> {
    pub(super) fn for_source(context: &'a Path) -> Self {
        Self {
            context,
            sources: BTreeMap::new(),
        }
    }
}

pub(crate) fn program_bindings(root: &ResolvedRoot) -> ProgramBindings<'_> {
    let mut bindings = ProgramBindings::for_source(&root.entry);
    for (source, resolved) in &root.definitions {
        let document = &resolved.document;
        let (manifest, binding) = match document.definition() {
            Definition::Assembly(component)
                if document.kind() == crate::source::Kind::Component =>
            {
                let Some(driver) = &component.integration.driver else {
                    continue;
                };
                (&driver.manifest, BindingSource::Driver(document))
            }
            Definition::Scenario(scenario) if source == &root.entry => {
                let Some(program) = &scenario.program else {
                    continue;
                };
                (&program.manifest, BindingSource::Scenario(root))
            }
            _ => continue,
        };
        if let Some(owner) = source.parent()
            && let Ok(path) = owner.join(manifest).canonicalize()
            && path.starts_with(owner)
        {
            bindings.sources.insert(path, binding);
        }
    }
    bindings
}

pub(crate) enum ProgramProject {
    DriverWorkspace(PathBuf),
    Staged { manifest: PathBuf, lease: Lease },
}

/// Resolve the authored workspace or prepare a standalone project with generated bindings.
pub(crate) fn program_project(
    owner: &Path,
    entry: Option<&Path>,
    cancel: &AtomicBool,
) -> Result<ProgramProject, String> {
    let root = crate::resolution::resolve(owner)?;
    let requested = entry
        .map(Path::canonicalize)
        .transpose()
        .map_err(|error| error.to_string())?;
    let manifest = match root.root().definition() {
        Definition::Assembly(component) if root.root().kind() == crate::source::Kind::Component => {
            component
                .integration
                .driver
                .as_ref()
                .map(|driver| &driver.manifest)
        }
        Definition::Scenario(scenario) => {
            scenario.program.as_ref().map(|program| &program.manifest)
        }
        _ => None,
    }
    .ok_or("Open a Component with a Driver or a Scenario with a Rust program")?;
    let manifest = root
        .entry
        .parent()
        .ok_or("Program has no owner directory")?
        .join(manifest)
        .canonicalize()
        .map_err(|error| error.to_string())?;
    if requested.as_ref().is_some_and(|path| path != &manifest) {
        return Err("The Rust package changed; reopen its owning source".into());
    }
    let bindings = program_bindings(&root);
    let binding = bindings
        .sources
        .get(&manifest)
        .ok_or("Program manifest must remain inside its owning package")?;
    let mut authored = read_manifest(&manifest)?;
    if matches!(binding, BindingSource::Driver(_)) && workspace::declared(&authored) {
        return Ok(ProgramProject::DriverWorkspace(manifest));
    }
    let (package, dependency) = phoxal_dependency(&authored, &manifest)?;
    let registry = dependency
        .get("registry")
        .and_then(toml_edit::Item::as_str)
        .unwrap_or(DEFAULT_REGISTRY)
        .to_owned();
    if dependency.get("path").is_none()
        && let Some((sdk, _)) = sdk_override(package, &registry, &root.entry)?
    {
        let package = package.to_owned();
        authored["patch"][&registry][&package]["path"] =
            toml_edit::value(sdk.to_str().ok_or("SDK path must be UTF-8")?);
    }
    let mut packages =
        super::packages::Packages::new(BTreeMap::from([(manifest.clone(), authored)]), &bindings);
    if requested.is_some() {
        packages.for_editor(&manifest);
    }
    let lease = lease(cancel)?;
    let project = packages.relocate(&manifest)?;
    Ok(ProgramProject::Staged {
        manifest: project,
        lease,
    })
}

fn phoxal_dependency<'a>(
    manifest: &'a toml_edit::DocumentMut,
    path: &Path,
) -> Result<(&'a str, &'a toml_edit::Item), String> {
    manifest
        .get("dependencies")
        .and_then(toml_edit::Item::as_table_like)
        .and_then(|table| {
            table
                .iter()
                .filter_map(|(name, item)| {
                    let dependency =
                        if item.get("workspace").and_then(toml_edit::Item::as_bool) == Some(true) {
                            manifest.get("workspace")?.get("dependencies")?.get(name)?
                        } else {
                            item
                        };
                    Some((dependency_package(name, dependency), dependency))
                })
                .find(|(package, _)| is_sdk_package(package))
        })
        .ok_or_else(|| format!("{} must declare a Phoxal dependency", path.display()))
}

pub(super) fn is_sdk_package(name: &str) -> bool {
    name == SDK_PACKAGE
}

pub(crate) fn sdk_override(
    package: &str,
    registry: &str,
    context: &Path,
) -> Result<Option<(PathBuf, String)>, String> {
    let explicit = std::env::var_os("PHOXAL_SDK_ROOT").is_some();
    if package != SDK_PACKAGE || (registry != DEFAULT_REGISTRY && !explicit) {
        return Ok(None);
    }
    let bundled = phoxal_tooling::project::directory(context)
        .map(crate::bindings::bundled_sdk)
        .transpose()?
        .flatten();
    let path = bundled.map_or_else(crate::bindings::sdk_directory, Ok)?;
    let manifest = read_manifest(&path.join("Cargo.toml"))?;
    let local = manifest
        .get("package")
        .and_then(toml_edit::Item::as_table_like)
        .ok_or("The local Phoxal SDK needs a Cargo package table")?;
    if local.get("name").and_then(toml_edit::Item::as_str) != Some(package) {
        return Ok(None);
    }
    let version = local.get("version");
    let version = if version
        .and_then(|item| item.get("workspace"))
        .and_then(toml_edit::Item::as_bool)
        == Some(true)
    {
        manifest
            .get("workspace")
            .and_then(|workspace| workspace.get("package"))
            .and_then(|package| package.get("version"))
    } else {
        version
    }
    .and_then(toml_edit::Item::as_str)
    .ok_or("The local Phoxal SDK needs a Cargo package version")?;
    Ok(Some((path, version.to_owned())))
}

/// Authored programs and generated Host glue exchange types from one resolved SDK.
fn linked_application_manifest<'a>(
    kind: &str,
    inputs: impl IntoIterator<Item = (&'a str, &'a Path, Option<&'a workspace::Package>)>,
    bindings: &ProgramBindings<'_>,
) -> Result<toml_edit::DocumentMut, String> {
    let mut sdk = None;
    let mut sdk_package = None;
    let mut registry = None;
    let mut requirements = BTreeSet::new();
    let mut programs = Vec::new();
    let mut parsed = BTreeMap::new();
    for (alias, path, implementation) in inputs {
        let path = path
            .canonicalize()
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let manifest = read_manifest(&path)?;
        let name = manifest
            .get("package")
            .and_then(|package| package.get("name"))
            .and_then(toml_edit::Item::as_str)
            .ok_or_else(|| format!("{} needs a Cargo package name", path.display()))?
            .to_owned();
        let (package, dependency) = phoxal_dependency(&manifest, &path)?;
        if let Some(previous) = &sdk_package
            && previous != package
        {
            return Err(format!(
                "One Host application needs a common Phoxal SDK package. {} selects {package}, while another program selects {previous}.",
                path.display()
            ));
        }
        sdk_package = Some(package.to_owned());
        if dependency.get("git").is_some() {
            return Err(format!(
                "{} must select Phoxal by registry version or local SDK path",
                path.display()
            ));
        }

        let owner = path
            .parent()
            .ok_or("Cargo manifest has no package directory")?;
        let local_path = dependency
            .get("path")
            .and_then(toml_edit::Item::as_str)
            .map(|source| owner.join(source));
        let configured_registry = dependency.get("registry").and_then(toml_edit::Item::as_str);
        if local_path.is_none() || configured_registry.is_some() {
            let selected = configured_registry.unwrap_or(DEFAULT_REGISTRY);
            if let Some(previous) = &registry
                && previous != selected
            {
                return Err(format!(
                    "One Host application needs a common Phoxal registry. {} selects {selected}, while another program selects {previous}.",
                    path.display()
                ));
            }
            registry = Some(selected.to_owned());
        }
        let requirement = dependency
            .as_str()
            .or_else(|| dependency.get("version").and_then(toml_edit::Item::as_str));
        if let Some(requirement) = requirement
            && requirement.trim() != "*"
        {
            // Make Cargo's implicit caret explicit before intersecting requirements.
            for part in requirement.split(',').map(str::trim) {
                let wildcard = part.split('.').any(|part| matches!(part, "*" | "x" | "X"));
                if part.starts_with(|c: char| c.is_ascii_digit()) && !wildcard {
                    requirements.insert(format!("^{part}"));
                } else {
                    requirements.insert(part.to_owned());
                }
            }
        }
        if let Some(source) = local_path {
            let source = source.canonicalize().map_err(|error| {
                format!(
                    "Phoxal SDK declared in {} is unavailable: {error}",
                    path.display()
                )
            })?;
            if let Some(previous) = &sdk
                && previous != &source
            {
                return Err(format!(
                    "One Host application needs a common Phoxal SDK checkout. {} selects {}.",
                    path.display(),
                    source.display()
                ));
            }
            sdk = Some(source);
        }
        if let Some(implementation) = implementation {
            programs.push((
                alias,
                implementation.manifest.clone(),
                implementation.name.clone(),
            ));
        } else {
            programs.push((alias, path.clone(), name));
            parsed.insert(path, manifest);
        }
    }
    let sdk_package = sdk_package.as_deref().unwrap_or(SDK_PACKAGE);
    let registry = registry.as_deref().unwrap_or(DEFAULT_REGISTRY);
    let development_sdk = if sdk.is_none()
        && let Some((path, version)) = sdk_override(sdk_package, registry, bindings.context)?
    {
        requirements.insert(format!("={version}"));
        Some(path)
    } else {
        None
    };
    let requirement = if requirements.is_empty() {
        "*".to_owned()
    } else {
        requirements.into_iter().collect::<Vec<_>>().join(", ")
    };
    let mut manifest = toml_edit::DocumentMut::new();
    manifest["package"]["name"] = toml_edit::value(format!("phoxal-captured-{kind}"));
    manifest["package"]["version"] = toml_edit::value("0.0.0");
    manifest["package"]["edition"] = toml_edit::value("2024");
    manifest["package"]["publish"] = toml_edit::value(false);
    manifest["lib"]["crate-type"] = toml_edit::value(toml_edit::Array::from_iter(["rlib"]));
    manifest["profile"]["release"]["panic"] = toml_edit::value("abort");
    manifest["profile"]["release"]["opt-level"] = toml_edit::value("s");
    manifest["profile"]["release"]["lto"] = toml_edit::value(true);
    manifest["dependencies"]["phoxal"]["package"] = toml_edit::value(sdk_package);
    manifest["dependencies"]["phoxal"]["version"] = toml_edit::value(requirement);
    manifest["dependencies"]["phoxal"]["default-features"] = toml_edit::value(false);
    if let Some(path) = &sdk {
        manifest["dependencies"]["phoxal"]["path"] =
            toml_edit::value(path.to_string_lossy().as_ref());
    } else if registry != DEFAULT_REGISTRY {
        manifest["dependencies"]["phoxal"]["registry"] = toml_edit::value(registry);
    }
    if let Some(path) = sdk.or(development_sdk) {
        manifest["patch"][registry][sdk_package]["path"] =
            toml_edit::value(path.to_string_lossy().as_ref());
    }

    let mut packages = super::packages::Packages::new(parsed, bindings);
    for (alias, path, name) in programs {
        let source = packages.relocate(&path)?;
        manifest["dependencies"][alias]["package"] = toml_edit::value(name);
        manifest["dependencies"][alias]["path"] = toml_edit::value(
            source
                .parent()
                .ok_or("Cargo manifest has no package directory")?
                .to_string_lossy()
                .as_ref(),
        );
        manifest["dependencies"][alias]["default-features"] = toml_edit::value(false);
    }
    Ok(manifest)
}

pub(crate) fn dependency_package<'a>(name: &'a str, item: &'a toml_edit::Item) -> &'a str {
    item.get("package")
        .and_then(toml_edit::Item::as_str)
        .unwrap_or(name)
}

pub(crate) fn read_manifest(path: &Path) -> Result<toml_edit::DocumentMut, String> {
    fs::read_to_string(path)
        .map_err(|error| format!("Cannot read {}: {error}", path.display()))?
        .parse()
        .map_err(|error| format!("Cannot read {}: {error}", path.display()))
}

pub(crate) fn resolved_sdk(metadata: &serde_json::Value) -> Result<&str, String> {
    let nodes = metadata["resolve"]["nodes"]
        .as_array()
        .ok_or("Cargo metadata missing resolution")?;
    let packages = metadata["packages"]
        .as_array()
        .ok_or("Cargo metadata missing packages")?;
    let root = nodes
        .iter()
        .find(|node| node["id"] == metadata["resolve"]["root"])
        .ok_or("Cargo metadata missing wrapper")?;
    let dependencies = root["deps"]
        .as_array()
        .ok_or("Cargo metadata missing wrapper dependencies")?;
    let sdk = dependencies
        .iter()
        .find(|dep| dep["name"] == "phoxal")
        .ok_or("Cargo did not resolve the wrapper SDK")?;
    let sdk_packages: BTreeMap<_, _> = packages
        .iter()
        .filter(|package| package["name"].as_str().is_some_and(is_sdk_package))
        .filter_map(|package| Some((package["id"].as_str()?, package["version"].as_str()?)))
        .collect();
    for program in dependencies.iter().filter(|dep| dep["pkg"] != sdk["pkg"]) {
        let program_id = &program["pkg"];
        let node = nodes
            .iter()
            .find(|node| &node["id"] == program_id)
            .ok_or("Cargo metadata missing program resolution")?;
        for dependency in node["deps"]
            .as_array()
            .ok_or("Cargo metadata missing program dependencies")?
        {
            let is_sdk = dependency["pkg"]
                .as_str()
                .is_some_and(|id| sdk_packages.contains_key(id));
            let is_declared_sdk = dependency["dep_kinds"].as_array().is_some_and(|kinds| {
                kinds
                    .iter()
                    .any(|kind| kind["kind"].is_null() && kind["target"].is_null())
            });
            if is_sdk && is_declared_sdk && dependency["pkg"] != sdk["pkg"] {
                let name = program["name"].as_str().unwrap_or("program");
                return Err(format!(
                    "{name} resolves a different Phoxal SDK from its wrapper. Use SDK versions with a common Cargo resolution."
                ));
            }
        }
    }
    sdk["pkg"]
        .as_str()
        .and_then(|id| sdk_packages.get(id).copied())
        .ok_or_else(|| "Cargo metadata missing SDK version".into())
}

pub(crate) fn local_inputs(metadata: &serde_json::Value) -> Result<Vec<(String, PathBuf)>, String> {
    let mut inputs = BTreeSet::new();
    for package in metadata["packages"]
        .as_array()
        .ok_or("Cargo metadata missing packages")?
    {
        let original = package["metadata"]["phoxal-program-source"].as_str();
        if !package["source"].is_null()
            || (package["id"] == metadata["resolve"]["root"] && original.is_none())
        {
            continue;
        }
        let name = package["name"].as_str().ok_or("Package name missing")?;
        let version = package["version"]
            .as_str()
            .ok_or("Package version missing")?;
        let manifest = package["manifest_path"]
            .as_str()
            .ok_or("Package manifest missing")?;
        let directory = Path::new(manifest)
            .parent()
            .ok_or("Package directory missing")?;
        inputs.insert((format!("{name}-{version}"), directory.to_path_buf()));
        if let Some(original) = original {
            let bindings = directory.join("target/phoxal");
            if bindings.is_dir() {
                inputs.insert((format!("{name}-{version}-bindings"), bindings));
            }
            inputs.insert((
                format!("{name}-{version}-original"),
                PathBuf::from(original),
            ));
        }
    }
    Ok(inputs.into_iter().collect())
}

fn cargo_metadata_on(
    directory: &Path,
    target: Option<&str>,
    cancel: &AtomicBool,
) -> Result<(CargoOutput, u32), String> {
    cargo_resolution::metadata(
        directory,
        target,
        cargo_resolution::Request::Resolve,
        cancel,
    )
}

/// Check the saved definition and its Rust contracts through the CLI and Studio's common builder.
pub(crate) fn check_definition(
    source: &Path,
    cancel: &AtomicBool,
    progress: impl Fn(Option<crate::linux_setup::Stage>),
) -> Result<Vec<CargoOutput>, String> {
    let root = crate::resolution::resolve(source)?;
    if root.root().kind() == crate::source::Kind::Component
        && let Some(manifest) = phoxal_project::rust_manifest(&root.entry, root.root())
    {
        let (output, inputs) = check_driver_source(&root.entry, &manifest, cancel, progress)?;
        if inputs.changed() {
            return Err("The Driver source changed during the check. Check again.".into());
        }
        return Ok(vec![output]);
    }
    let mut outputs = Vec::new();
    if let Some(output) = composition::check(&root, cancel, &progress)? {
        let done = !output.success
            || output.truncated
            || !matches!(root.root().definition(), Definition::Scenario(setup) if setup.program.is_some());
        outputs.push(output);
        if done {
            return Ok(outputs);
        }
    }
    let ProgramProject::Staged {
        manifest,
        lease: _lease,
    } = program_project(source, None, cancel)?
    else {
        return Err("Check a Driver through its Component or workspace manifest.".into());
    };
    outputs.push(check_relocated_program(
        manifest.parent().ok_or("Missing prepared Cargo package")?,
        cancel,
        |stage| progress(Some(stage)),
    )?);
    Ok(outputs)
}

pub(crate) fn check_relocated_program(
    directory: &Path,
    cancel: &AtomicBool,
    progress: impl Fn(crate::linux_setup::Stage),
) -> Result<CargoOutput, String> {
    managed_check_readiness()?.prepare(cancel, progress)?;
    let environment =
        linux_environment::CheckEnvironment::open(linux_environment::Profile::Virtual)?;
    let (output, _) = cargo_metadata_on(directory, Some(environment.cargo_target()), cancel)?;
    if !output.success || output.truncated {
        return Err(format!(
            "Could not resolve the Rust package.\n{}",
            output.diagnostics()
        ));
    }
    let metadata = serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("Could not read the selected Cargo dependencies: {error}"))?;
    let (output, inputs) = check_managed_package(environment, directory, None, &metadata, cancel)?;
    if inputs.changed() {
        return Err("The Rust source changed during the check. Check again.".into());
    }
    Ok(output)
}

/// Stable generated wrapper inputs let Cargo reuse its own fingerprints on warm preparation.
/// Call under the build cache lease. Captured bytes remain independent of these disposable files.
pub(crate) fn generated_package(
    kind: &str,
    manifest: toml_edit::DocumentMut,
    code: &str,
) -> Result<(PathBuf, String), String> {
    generated_wrapper(kind, manifest, code, true)
}

pub(crate) fn generated_application(
    kind: &str,
    manifest: toml_edit::DocumentMut,
    code: &str,
) -> Result<(PathBuf, String), String> {
    generated_wrapper(kind, manifest, code, false)
}

fn generated_wrapper(
    kind: &str,
    mut manifest: toml_edit::DocumentMut,
    code: &str,
    library: bool,
) -> Result<(PathBuf, String), String> {
    // Prepared applications own their resolution even when the artifact cache
    // sits under the checkout of an unrelated Cargo workspace.
    manifest
        .entry("workspace")
        .or_insert(toml_edit::Item::Table(toml_edit::Table::new()));
    let key = Sha256::new()
        .chain_update(manifest.to_string().as_bytes())
        .chain_update([u8::from(library)])
        .chain_update(code.as_bytes())
        .finalize();
    let key = key.iter().map(|b| format!("{b:02x}")).collect::<String>();
    // Distinct wrapper packages must have distinct output names.
    // Cargo freshness alone cannot restore a shared filename overwritten by another wrapper.
    let target = format!("phoxal_captured_{kind}_{key}");
    let source_path = if library {
        manifest["lib"]["name"] = toml_edit::value(&target);
        "src/lib.rs"
    } else {
        manifest.remove("lib");
        manifest["package"]["autolib"] = toml_edit::value(false);
        let mut bin = toml_edit::Table::new();
        bin["name"] = toml_edit::value(&target);
        bin["path"] = toml_edit::value("src/main.rs");
        let mut targets = toml_edit::ArrayOfTables::new();
        targets.push(bin);
        manifest["bin"] = toml_edit::Item::ArrayOfTables(targets);
        "src/main.rs"
    };
    let manifest = manifest.to_string();
    let directory = crate::bindings::artifact_directory()?
        .join("packages")
        .join(format!("{kind}-{key}"));
    fs::create_dir_all(directory.join("src")).map_err(|e| e.to_string())?;
    for (name, content) in [("Cargo.toml", manifest.as_str()), (source_path, code)] {
        let path = directory.join(name);
        if fs::read(&path).ok().as_deref() != Some(content.as_bytes()) {
            fs::write(path, content).map_err(|e| e.to_string())?;
        }
    }
    Ok((directory, target))
}

pub(crate) struct DriverApplication {
    pub(crate) directory: PathBuf,
    executable: String,
    discovery_commands: u32,
    compiled_manifests: Vec<(PathBuf, PathBuf)>,
    runtime_inventory: composition::RuntimeInventory,
}

pub(crate) struct ApplicationProgram<'a> {
    program: &'a crate::source::Program,
    entry: &'a str,
    settings: String,
}

struct HostComposition<'a> {
    root: &'a ResolvedRoot,
    graph: &'a crate::assembly::Graph,
    plan: &'a Plan,
    bindings: ProgramBindings<'a>,
}

impl<'a> HostComposition<'a> {
    fn new(root: &'a ResolvedRoot, graph: &'a crate::assembly::Graph, plan: &'a Plan) -> Self {
        Self {
            root,
            graph,
            plan,
            bindings: program_bindings(root),
        }
    }

    fn application(
        &self,
        drivers: &[DriverInstance],
        routes: &composition::Routing,
        cancel: &AtomicBool,
    ) -> Result<DriverApplication, String> {
        let inputs = drivers
            .iter()
            .map(|driver| {
                let (path, program) = if let Some(program) = self.plan.programs.get(&driver.scope) {
                    let (manifest, entry) = self.root.program_code(&driver.source, program)?;
                    let scope = self
                        .root
                        .system_owner(&driver.scope)
                        .ok_or("The application program has no System occurrence.")?;
                    let settings = settings::resolve(self.graph, scope, program)?;
                    (
                        manifest,
                        Some(ApplicationProgram {
                            program,
                            entry,
                            settings,
                        }),
                    )
                } else {
                    (
                        driver
                            .source
                            .parent()
                            .ok_or("System has no package directory")?
                            .join(&driver.configuration.manifest),
                        None,
                    )
                };
                Ok((
                    path,
                    &*self.root.definitions[&driver.source].document,
                    program,
                ))
            })
            .collect::<Result<Vec<_>, String>>()?;
        driver_application(
            "native_host",
            inputs
                .iter()
                .map(|(path, document, program)| (path.as_path(), *document, program.as_ref())),
            &self.bindings,
            routes,
            cancel,
        )
    }
}

pub(crate) fn check_driver_source(
    source: &Path,
    manifest: &Path,
    cancel: &AtomicBool,
    progress: impl Fn(Option<crate::linux_setup::Stage>),
) -> Result<(CargoOutput, CheckedInputs), String> {
    let root = crate::resolution::resolve(source)?;
    root.require_valid()?;
    managed_check_readiness()?.prepare(cancel, |stage| progress(Some(stage)))?;
    progress(None);
    let environment =
        linux_environment::CheckEnvironment::open(linux_environment::Profile::Virtual)?;
    let _lease = lease(cancel)?;
    let application = driver_application(
        "driver_check",
        [(manifest, root.root(), None)],
        &program_bindings(&root),
        &composition::Routing::default(),
        cancel,
    )?;
    let (output, _) = cargo_metadata_on(
        &application.directory,
        Some(environment.cargo_target()),
        cancel,
    )?;
    if !output.success || output.truncated {
        return Err(format!(
            "Could not resolve the Driver package.\n{}",
            output.diagnostics()
        ));
    }
    let metadata = serde_json::from_slice(&output.stdout)
        .map_err(|_| "Cargo returned incomplete Driver package metadata.")?;
    resolved_sdk(&metadata)?;
    check_managed_package(
        environment,
        &application.directory,
        Some(&application.executable),
        &metadata,
        cancel,
    )
}

fn check_managed_package(
    environment: linux_environment::CheckEnvironment,
    directory: &Path,
    binary: Option<&str>,
    metadata: &serde_json::Value,
    cancel: &AtomicBool,
) -> Result<(CargoOutput, CheckedInputs), String> {
    let inputs = CheckedInputs::capture(metadata)?;
    let cache = crate::bindings::artifact_directory()?
        .canonicalize()
        .map_err(|error| format!("Cannot open the Build cache: {error}"))?
        .join("driver-checks");
    let builder = environment.prepare(metadata, &cache, cancel)?;
    let output = builder.check(directory, binary, &inputs, &cache, cancel)?;
    Ok((output, inputs))
}

/// Capture the same packages, generated bindings and locked offline dependencies used by Check.
pub(crate) fn language_server(
    owner: &Path,
    directory: &Path,
    progress: &crate::software_check::CheckProgress,
    cancel: &AtomicBool,
) -> Result<(Command, PathBuf, ReviewedInputs), String> {
    let root = crate::resolution::resolve(owner)?;
    let source = phoxal_project::rust_manifest(&root.entry, root.root())
        .ok_or("This definition has no Rust package.")?;
    managed_check_readiness()?.prepare(cancel, |stage| progress.update(Some(stage)))?;
    progress.update(None);
    let environment =
        linux_environment::CheckEnvironment::open(linux_environment::Profile::Virtual)?;
    let _lease = lease(cancel)?;
    let mut manifest = linked_application_manifest(
        "language",
        [("authored", source.as_path(), None)],
        &program_bindings(&root),
    )?;
    manifest["dependencies"]["phoxal"]
        .as_table_like_mut()
        .unwrap()
        .remove("features");
    if root.root().kind() == crate::source::Kind::Component {
        for member in ["hardware", "simulation"] {
            let path = source.with_file_name(member);
            if path.join("Cargo.toml").is_file() {
                let member_manifest = read_manifest(&path.join("Cargo.toml"))?;
                let name = member_manifest["package"]["name"]
                    .as_str()
                    .ok_or("Missing Driver package name.")?;
                manifest["dependencies"][member]["path"] =
                    toml_edit::value(path.to_str().ok_or("Non-UTF-8 Driver path.")?);
                manifest["dependencies"][member]["package"] = toml_edit::value(name);
            }
        }
    }
    let (package, _) = generated_package("language", manifest, "")?;
    let (output, _) = cargo_metadata_on(&package, Some(environment.cargo_target()), cancel)?;
    if !output.success || output.truncated {
        return Err(output.diagnostics());
    }
    let metadata = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("Invalid Cargo metadata: {e}"))?;
    let inputs = CheckedInputs::capture(&metadata)?;
    let cache = crate::bindings::artifact_directory()?.join("software-checks");
    let builder = environment.prepare(&metadata, &cache, cancel)?;
    let command = builder.language_server(directory, &package, &inputs, &cache, cancel)?;
    Ok((command, package, inputs.reviewed_files()?))
}

pub(crate) fn managed_check_readiness() -> Result<LinuxReadiness, String> {
    linux_environment::managed_check_readiness()
}

pub(crate) fn hardware_check_readiness(
    target: &crate::source::HostTarget,
) -> Result<LinuxReadiness, String> {
    let profile = linux_environment::Profile::select(Some(target))?;
    linux_environment::hardware_check_readiness(profile)
}

/// Discover advisory Driver metadata in a managed process without booting the Driver.
fn describe_component_driver(
    root: &ResolvedRoot,
    source: &Path,
    cancel: &AtomicBool,
) -> Result<Metadata, String> {
    let document = &root
        .definitions
        .get(source)
        .ok_or("The selected Component is missing from the captured source.")?
        .document;
    let resources = crate::bindings::driver_resources(document)?;
    let configuration = document
        .definition()
        .integration()
        .and_then(|integration| integration.driver.as_ref())
        .ok_or("The selected Component has no Driver.")?;
    let owner = source
        .parent()
        .ok_or("The Component has no source folder.")?;
    let manifest = owner.join(&configuration.manifest);
    let canonical_manifest = manifest
        .canonicalize()
        .map_err(|error| format!("Cannot open {}: {error}", manifest.display()))?;
    if !canonical_manifest.starts_with(owner) || !canonical_manifest.is_file() {
        return Err(
            "The Driver manifest must be an ordinary file inside the Component folder.".into(),
        );
    }

    let backend = linux_environment::Backend::open(linux_environment::Profile::Virtual)
        .map_err(|error| format!("Cannot prepare Driver settings: {error}"))?;
    let _lease = lease(cancel)?;
    let source_stamp = |path: &Path| {
        crate::file_io::read(path, crate::format::MAX_BYTES)
            .map(Sha256::digest)
            .map_err(|error| format!("Cannot read {}: {error}", path.display()))
    };
    let before_source = source_stamp(source)?;
    let before_manifest = source_stamp(&canonical_manifest)?;
    let application = driver_application(
        "driver_describe",
        [(canonical_manifest.as_path(), document.as_ref(), None)],
        &ProgramBindings {
            context: source,
            sources: BTreeMap::from([(
                canonical_manifest.clone(),
                BindingSource::Driver(document),
            )]),
        },
        &composition::Routing::default(),
        cancel,
    )?;
    let (output, _) =
        cargo_metadata_on(&application.directory, Some(backend.cargo_target()), cancel)?;
    if !output.success {
        return Err(output.diagnostics());
    }
    let resolution = serde_json::from_slice(&output.stdout).map_err(|error| error.to_string())?;
    resolved_sdk(&resolution)?;
    let inputs = CheckedInputs::capture(&resolution)?;
    let target = crate::bindings::artifact_directory()?
        .canonicalize()
        .map_err(|error| format!("Cannot access Driver build cache: {error}"))?
        .join("drivers");
    let prepared = backend.prepare(&resolution, &target, Some(source), cancel)?;
    let built = prepared.builder.compile(
        &application.directory,
        &application.executable,
        &inputs,
        &target,
        cancel,
    )?;
    if !built.output.success {
        return Err(built.output.diagnostics());
    }
    prepared.require_current()?;
    let image = application::Image::capture(&built.artifact, prepared.environment)
        .map_err(|error| error.to_string())?;
    let driver = DriverInstance {
        scope: Vec::new(),
        source: source.to_path_buf(),
        configuration: configuration.clone(),
    };
    let metadata = describe_host(&image, &[driver], cancel)?
        .into_iter()
        .next()
        .ok_or("The Component Driver did not describe its metadata.")?;
    if metadata.revision != *document.digest().as_bytes() || metadata.resources != resources {
        return Err(format!(
            "{}: Driver metadata does not match the captured Component bindings.",
            source.display()
        ));
    }
    if cancel.load(Ordering::Acquire) {
        return Err("Preparation cancelled".into());
    }
    if before_source != source_stamp(source)?
        || manifest.canonicalize().ok().as_deref() != Some(canonical_manifest.as_path())
        || before_manifest != source_stamp(&canonical_manifest)?
        || inputs.changed()
    {
        return Err("Driver source or a local dependency changed during metadata discovery. Retry the check.".into());
    }
    Ok(metadata)
}

/// Resolve each declared simulation port provider before capturing a Host application.
pub(crate) fn driver_application<'a>(
    kind: &str,
    inputs: impl IntoIterator<
        Item = (
            &'a Path,
            &'a crate::source::SourceDocument,
            Option<&'a ApplicationProgram<'a>>,
        ),
    >,
    bindings: &ProgramBindings<'_>,
    routes: &composition::Routing,
    cancel: &AtomicBool,
) -> Result<DriverApplication, String> {
    use std::collections::btree_map::Entry;
    use std::fmt::Write as _;

    struct Dependency {
        alias: String,
        factory: String,
        implementation: Option<workspace::Package>,
        custom: Option<(String, workspace::Package)>,
        has_port_providers: bool,
    }

    let mut dependencies = BTreeMap::<PathBuf, Dependency>::new();
    let mut factories = Vec::new();
    let mut constructors = Vec::new();
    let mut port_types = Vec::new();
    let mut discovery_commands = 0;
    let mut uses_component_provider = false;
    let links = &routes.links;
    let mut composition = !links.is_empty()
        || !routes.readers.is_empty()
        || !routes.writers.is_empty()
        || !routes.live_ports.is_empty();
    let mut code = String::from(crate::runtime::native::linux_vm::APPLICATION_SOURCE);
    for (slot_index, (manifest, document, program)) in inputs.into_iter().enumerate() {
        let manifest = manifest.canonicalize().map_err(|error| {
            format!(
                "Driver manifest {} is unavailable: {error}",
                manifest.display()
            )
        })?;
        let index = dependencies.len();
        let selected = match dependencies.entry(manifest.clone()) {
            Entry::Occupied(existing) => existing.into_mut(),
            Entry::Vacant(slot) => {
                let alias = format!("driver_{index}");
                let authored = read_manifest(&manifest)?;
                let Definition::Assembly(assembly) = document.definition() else {
                    return Err("An application program needs an assembly source owner".into());
                };
                if program.is_none()
                    && (document.kind() != crate::source::Kind::Component
                        || document.is_composite_component())
                {
                    return Err("A Driver must belong to an integrated Component".into());
                }
                let mappings = &assembly.simulation_mappings;
                let has_port_providers = program.is_none() && !mappings.is_empty();
                let mut custom = None;
                let (implementation, factory) = if let Some(ApplicationProgram {
                    program, ..
                }) = program
                {
                    let package = authored["package"]["name"].as_str().ok_or_else(|| {
                        format!(
                            "{} must name a {} Cargo package",
                            manifest.display(),
                            program.kind.name()
                        )
                    })?;
                    (
                        Some(workspace::Package {
                            name: package.to_owned(),
                            manifest: manifest.clone(),
                        }),
                        String::new(),
                    )
                } else if workspace::declared(&authored) {
                    if !bindings.sources.contains_key(&manifest) {
                        return Err("Driver workspace must remain inside its owning source".into());
                    }
                    let (layout, commands) = workspace::layout(&manifest, cancel)?;
                    discovery_commands += commands;
                    let physical = crate::bindings::driver_resource_source(document)?;
                    let uses_custom = mappings
                        .iter()
                        .any(|port| port.provider == crate::source::SimulationProvider::Custom);
                    match layout.simulation {
                        implementation if has_port_providers => {
                            custom = match (uses_custom, implementation) {
                                (true, Some(provider)) => {
                                    Some((format!("custom_{index}"), provider))
                                }
                                (true, None) => {
                                    return Err(format!(
                                        "{} declares custom simulation ports. Add the simulation workspace member.",
                                        manifest.display()
                                    ));
                                }
                                (false, Some(_)) => {
                                    return Err(format!(
                                        "{} includes a simulation workspace member. Use custom_port to declare the ports it provides.",
                                        manifest.display()
                                    ));
                                }
                                (false, None) => None,
                            };
                            uses_component_provider = true;
                            let provider = mapping::source(
                                &alias,
                                mappings,
                                custom.as_ref().map(|(name, _)| name.as_str()),
                            );
                            writeln!(code, "mod physical_{index} {{ {physical} {provider} }}")
                                .expect("writing to a String");
                            (Some(layout.api), format!("physical_{index}::connected"))
                        }
                        Some(implementation) => {
                            let factory = format!("factory_{index}");
                            writeln!(
                                code,
                                "mod physical_{index} {{ {physical} }}\n\
                                 fn {factory}() -> phoxal::driver::BoxedEntry {{\n\
                                 phoxal::driver::instance::<{alias}::Simulation>(physical_{index}::CONFIGURATION_REVISION, physical_{index}::RESOURCES)\n\
                                 }}"
                            ).expect("writing to a String");
                            (Some(implementation), factory)
                        }
                        None => {
                            return Err(format!(
                                "{} needs a simulation provider. Add Component mappings or a simulation workspace member.",
                                manifest.display()
                            ));
                        }
                    }
                } else if has_port_providers {
                    return Err(format!(
                        "Component simulation port providers require a Driver workspace at {}.",
                        manifest.display()
                    ));
                } else {
                    (None, format!("{alias}::__phoxal_driver_instance"))
                };
                slot.insert(Dependency {
                    alias,
                    factory,
                    implementation,
                    custom,
                    has_port_providers,
                })
            }
        };
        if let Some(ApplicationProgram {
            program,
            entry,
            settings,
        }) = program
        {
            composition = true;
            let factory = format!("{}{}", selected.alias, composition::rust_type_path(entry));
            settings::contract(&mut code, &factory, program);
            let ports = composition::program_ports(&factory);
            let controller = program.kind == crate::source::ProgramKind::Controller;
            if controller {
                composition::public_contract(&mut code, &ports);
            }
            port_types.push(Some(ports));
            let instance = format!("{} {}", program.kind.name(), program.id);
            constructors.push(format!(
                "system_ports::behavior::<{}>({:?}, network.bind({slot_index}), {settings:?}, {instance:?})",
                factory,
                document.digest().as_bytes(),
            ));
        } else {
            port_types.push(
                selected
                    .has_port_providers
                    .then(|| format!("{}::Ports", selected.alias)),
            );
            let connected_ports = links
                .iter()
                .flat_map(|link| {
                    [
                        (link.to == slot_index).then_some(&link.input),
                        (link.from == slot_index).then_some(&link.output),
                    ]
                    .into_iter()
                    .flatten()
                })
                .chain(
                    routes
                        .readers
                        .iter()
                        .chain(&routes.writers)
                        .filter(|route| route.slot == slot_index)
                        .map(|route| &route.port),
                )
                .chain(routes.live_ports.iter().filter_map(|(slot, path)| {
                    (*slot == slot_index).then_some(path.as_ref()).flatten()
                }))
                .map(|port| format!("{:?}", port.as_str()))
                .collect::<BTreeSet<_>>();
            if selected.has_port_providers {
                composition = true;
                constructors.push(format!(
                    "{}(network.bind({slot_index}), &[{}])",
                    selected.factory,
                    connected_ports.into_iter().collect::<Vec<_>>().join(",")
                ));
            } else if connected_ports.is_empty() {
                constructors.push(format!("{}()", selected.factory));
            } else {
                return Err("Connected Driver has no bound simulation provider".into());
            }
        }
        factories.push(selected.factory.as_str().to_owned());
    }
    let runtime_inventory = composition::RuntimeInventory::append(&mut code, &port_types, routes);
    let retain_inventory = if runtime_inventory.retained() {
        "std::hint::black_box(&PHOXAL_PORTS);"
    } else {
        ""
    };
    if uses_component_provider {
        code.push_str(mapping::DRIVER);
    }
    if composition {
        code.push_str(composition::RUNTIME);
        composition::runtime_contracts(&mut code, links, &port_types);
        writeln!(code, "extern crate alloc;\nfn create_application() -> Result<phoxal::driver::Application, phoxal::api::Error> {{
            let network = system_ports::Network::new(&[").unwrap();
        for link in links {
            writeln!(
                code,
                "(system_ports::Endpoint({}, {:?}), system_ports::Endpoint({}, {:?})),",
                link.from,
                link.output.as_str(),
                link.to,
                link.input.as_str()
            )
            .unwrap();
        }
        code.push_str("], &[\n");
        for reader in &routes.readers {
            writeln!(
                code,
                "(system_ports::Endpoint({}, {:?}), {:?}),",
                reader.slot,
                reader.port.as_str(),
                reader.id
            )
            .unwrap();
        }
        code.push_str("], &[\n");
        for writer in &routes.writers {
            writeln!(
                code,
                "system_ports::Endpoint({}, {:?}),",
                writer.slot,
                writer.port.as_str()
            )
            .unwrap();
        }
        code.push_str("]);\n");
        for (slot, path) in &routes.live_ports {
            let ports = port_types[*slot]
                .as_deref()
                .ok_or("Public Controller endpoint has no typed simulation provider")?;
            if let Some(path) = path {
                writeln!(
                    code,
                    "network.expose_live_export::<{ports}>({slot}, {:?})?;",
                    path.as_str()
                )
                .expect("writing to a String");
            } else {
                writeln!(code, "network.expose_live_program::<{ports}>({slot})?;")
                    .expect("writing to a String");
            }
        }
        code.push_str("phoxal::driver::Application::from_entries(alloc::vec![\n");
        for constructor in &constructors {
            writeln!(code, "network.clock({constructor}),").unwrap();
        }
        code.push_str("])\n}\n");
        writeln!(code, "fn main() -> std::io::Result<()> {{
            {retain_inventory}
            let application = create_application().map_err(|error| std::io::Error::other(format!(\"cannot initialize Host: {{error:?}}\")))?;
            serve_vm(application)
        }}").expect("writing to a String");
    } else {
        let factories = factories.join(",");
        writeln!(code, "fn main() -> std::io::Result<()> {{
            let application = phoxal::driver::Application::new(&[{factories}])
                .map_err(|error| std::io::Error::other(format!(\"cannot initialize Host: {{error:?}}\")))?;
            serve_vm(application)
        }}").expect("writing to a String");
    }
    let mut manifest = linked_application_manifest(
        kind,
        dependencies.iter().flat_map(|(path, dependency)| {
            std::iter::once((
                dependency.alias.as_str(),
                path.as_path(),
                dependency.implementation.as_ref(),
            ))
            .chain(
                dependency
                    .custom
                    .iter()
                    .map(|(alias, package)| (alias.as_str(), path.as_path(), Some(package))),
            )
        }),
        bindings,
    )?;
    manifest["dependencies"]["phoxal"]["features"] =
        toml_edit::value(toml_edit::Array::from_iter(["std"]));
    let mut socket = toml_edit::InlineTable::new();
    socket.insert("version", toml_edit::Value::from("=0.5.10"));
    socket.insert(
        "features",
        toml_edit::Value::Array(toml_edit::Array::from_iter(["all"])),
    );
    manifest["dependencies"]["socket2"] = toml_edit::value(socket);
    let compiled_manifests = dependencies
        .iter()
        .flat_map(|(original, dependency)| {
            std::iter::once(dependency.alias.as_str())
                .chain(dependency.custom.iter().map(|(alias, _)| alias.as_str()))
                .filter_map(|alias| {
                    let directory = manifest["dependencies"][alias]["path"].as_str()?;
                    Some((Path::new(directory).join("Cargo.toml"), original.clone()))
                })
        })
        .collect();
    let (directory, executable) = generated_application(kind, manifest, &code)?;
    Ok(DriverApplication {
        directory,
        executable,
        discovery_commands,
        compiled_manifests,
        runtime_inventory,
    })
}

#[derive(Clone)]
pub struct CompilerDiagnostic {
    pub message: String,
    pub file: Option<PathBuf>,
    pub line: u64,
    pub column: u64,
    pub(crate) origin: DiagnosticOrigin,
}
#[derive(Clone)]
pub struct BuildDriver {
    pub name: String,
    pub source: PathBuf,
    pub manifest: PathBuf,
}
#[derive(Clone)]
pub struct BuildFailure {
    pub host: Origin,
    pub drivers: Vec<BuildDriver>,
    pub diagnostics: Vec<CompilerDiagnostic>,
    pub output: String,
    pub truncated: bool,
}
pub(crate) struct CargoOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub success: bool,
    pub truncated: bool,
}
impl CargoOutput {
    pub(crate) fn compiler_messages(&self) -> impl Iterator<Item = serde_json::Value> + '_ {
        self.stdout.split(|byte| *byte == b'\n').filter_map(|line| {
            let value: serde_json::Value = serde_json::from_slice(line).ok()?;
            (value["reason"] == "compiler-message").then_some(value)
        })
    }

    /// Cargo's artifact records are build metadata, not actionable compiler diagnostics.
    pub(crate) fn diagnostics(&self) -> String {
        let mut rendered = String::new();
        let mut truncated = self.truncated;
        for value in self.compiler_messages() {
            if let Some(text) = value["message"]["rendered"].as_str() {
                append_output(&mut rendered, text, &mut truncated);
            }
        }
        append_output(
            &mut rendered,
            &String::from_utf8_lossy(&self.stderr),
            &mut truncated,
        );
        if truncated {
            rendered.push_str("\nCompiler diagnostics truncated at the bounded retention limit.\n");
        }
        rendered
    }
}
impl BuildFailure {
    pub(crate) fn editable_source(&self) -> Option<&AuthoredCode> {
        let ordinary =
            |path: &Path| path.is_file() && path.canonicalize().is_ok_and(|actual| actual == path);
        self.diagnostics.iter().find_map(|diagnostic| {
            let DiagnosticOrigin::Authored(code) = &diagnostic.origin else {
                return None;
            };
            (code.editable && ordinary(&code.source) && ordinary(&code.manifest)).then_some(code)
        })
    }

    fn capture(
        root: &ResolvedRoot,
        host: &Origin,
        drivers: &[DriverInstance],
        output: CargoOutput,
        metadata: Option<&serde_json::Value>,
        sources: Option<&diagnostics::Sources>,
    ) -> Self {
        let mut diagnostics = Vec::new();
        let mut rendered = String::new();
        let mut truncated = output.truncated;
        for value in output.compiler_messages() {
            let message = &value["message"];
            if let Some(text) = message["rendered"].as_str() {
                append_output(&mut rendered, text, &mut truncated);
            }
            if message["level"] != "error" {
                continue;
            }
            if diagnostics.len() == 64 {
                truncated = true;
                continue;
            }
            let span = message["spans"]
                .as_array()
                .and_then(|spans| spans.iter().find(|s| s["is_primary"] == true));
            let package = metadata
                .and_then(|metadata| metadata["packages"].as_array())
                .and_then(|packages| {
                    packages
                        .iter()
                        .find(|package| package["id"] == value["package_id"])
                });
            let file = span
                .and_then(|s| s["file_name"].as_str())
                .map(PathBuf::from)
                .map(|file| {
                    if file.is_absolute() {
                        return file;
                    }
                    package
                        .and_then(|p| p["manifest_path"].as_str())
                        .and_then(|p| Path::new(p).parent())
                        .map_or(file.clone(), |root| root.join(file))
                });
            let origin = sources
                .zip(file.as_deref())
                .map_or(DiagnosticOrigin::Unattributed, |(sources, file)| {
                    sources.identify(file, package)
                });
            diagnostics.push(CompilerDiagnostic {
                message: message["message"]
                    .as_str()
                    .unwrap_or("Compiler error")
                    .to_owned(),
                file,
                line: span.and_then(|s| s["line_start"].as_u64()).unwrap_or(0),
                column: span.and_then(|s| s["column_start"].as_u64()).unwrap_or(0),
                origin,
            });
        }
        append_output(
            &mut rendered,
            &String::from_utf8_lossy(&output.stderr),
            &mut truncated,
        );
        let drivers = drivers
            .iter()
            .filter_map(|driver| {
                let manifest = driver.source.parent()?.join(&driver.configuration.manifest);
                let names = (1..=driver.scope.len())
                    .filter_map(|len| {
                        root.occurrences
                            .iter()
                            .find(|o| o.path.instances == driver.scope[..len])
                            .map(|o| {
                                o.label.clone().unwrap_or_else(|| {
                                    root.definitions[&o.source].document.header().name.clone()
                                })
                            })
                    })
                    .collect::<Vec<_>>();
                Some(BuildDriver {
                    name: names.join(" / "),
                    source: driver.source.clone(),
                    manifest,
                })
            })
            .collect();
        Self {
            host: host.clone(),
            drivers,
            diagnostics,
            output: format!("Run build failed:\n{rendered}"),
            truncated,
        }
    }
    fn report(
        self,
        report: Option<&std::sync::mpsc::SyncSender<PreparationUpdate>>,
        cancel: &AtomicBool,
    ) -> String {
        let error = self.output.clone();
        if let Some(report) = report
            && !cancel.load(Ordering::Acquire)
        {
            let _ = report.try_send(PreparationUpdate::BuildFailed(self));
        }
        error
    }
}
fn append_output(destination: &mut String, text: &str, truncated: &mut bool) {
    let mut end = text
        .len()
        .min((1024 * 1024usize).saturating_sub(destination.len()));
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    destination.push_str(&text[..end]);
    *truncated |= end < text.len();
}
pub(crate) fn command(command: Command, cancel: &AtomicBool) -> Result<CargoOutput, String> {
    command_with_progress(command, cancel, || {})
}

pub(crate) fn registry_lookup_failed(diagnostics: &str) -> bool {
    diagnostics.contains("Could not resolve host")
}

pub(crate) fn command_with_progress(
    mut command: Command,
    cancel: &AtomicBool,
    mut poll: impl FnMut(),
) -> Result<CargoOutput, String> {
    let program = command.get_program().to_string_lossy().into_owned();
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|e| format!("Could not start {program}: {e}"))?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    fn collect(mut stream: impl std::io::Read) -> (Vec<u8>, bool) {
        const MAX_OUTPUT: usize = 1024 * 1024;
        let mut retained = Vec::new();
        let mut truncated = false;
        let mut bytes = [0; 8192];
        while let Ok(n) = stream.read(&mut bytes) {
            if n == 0 {
                break;
            }
            let count = n.min(MAX_OUTPUT - retained.len());
            retained.extend_from_slice(&bytes[..count]);
            truncated |= count < n;
        }
        (retained, truncated)
    }
    let out = std::thread::spawn(move || collect(stdout));
    let err = std::thread::spawn(move || collect(stderr));
    let start = Instant::now();
    let result = loop {
        if cancel.load(Ordering::Acquire) || start.elapsed() > Duration::from_secs(300) {
            #[cfg(unix)]
            {
                let _ = nix::sys::signal::killpg(
                    nix::unistd::Pid::from_raw(child.id() as i32),
                    nix::sys::signal::Signal::SIGKILL,
                );
            }
            let _ = child.kill();
            let _ = child.wait();
            break Err(format!("{program} was cancelled or exceeded five minutes"));
        }
        poll();
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(e.to_string());
            }
        }
    };
    let (stdout, out_truncated) = out.join().map_err(|_| "Cargo output reader failed")?;
    let (stderr, err_truncated) = err.join().map_err(|_| "Cargo diagnostic reader failed")?;
    Ok(CargoOutput {
        stdout,
        stderr,
        success: result?.success(),
        truncated: out_truncated || err_truncated,
    })
}

pub fn prepare(
    root: &ResolvedRoot,
    graph: &crate::assembly::Graph,
    plan: Plan,
    step_ns: u64,
    cancel: &AtomicBool,
    report: Option<&std::sync::mpsc::SyncSender<PreparationUpdate>>,
    free: bool,
) -> Result<Prepared, String> {
    plan.require_valid()?;
    let mut linux = plan
        .execution
        .values()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|origin| {
            linux_environment::Profile::select(plan.computing[origin].target.as_ref())
                .and_then(linux_environment::Backend::open)
                .map(|backend| (origin.clone(), backend))
                .map_err(|error| format!("Computing Host {origin}: {error}"))
        })
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    let routes_by_host = composition::runtime_links(root, &plan, free)?;
    let empty_routes = composition::Routing::default();
    let mut hosts = BTreeMap::new();
    let composition = HostComposition::new(root, graph, &plan);
    let mut reported_metadata = 0;
    for (origin, computer) in &plan.computing {
        let routes = routes_by_host.get(origin).unwrap_or(&empty_routes);
        let drivers = plan
            .drivers
            .iter()
            .filter(|d| plan.execution.get(&d.scope) == Some(origin))
            .cloned()
            .collect::<Vec<_>>();
        if drivers.is_empty() {
            continue;
        }
        if cancel.load(Ordering::Acquire) {
            return Err("Preparation cancelled".into());
        }
        let profile = crate::resources::virtual_profile(&computer.profile)?;
        let _lease = lease(cancel)?;
        let DriverApplication {
            directory,
            executable,
            discovery_commands,
            compiled_manifests,
            runtime_inventory,
        } = composition.application(&drivers, routes, cancel)?;
        let backend = linux
            .remove(origin)
            .ok_or_else(|| format!("No managed build profile selected for {origin}."))?;
        let rust_target = backend.cargo_target();
        let system = root
            .system_owner(&origin.scope)
            .ok_or("Simulation Host has no owning System.")?;
        let mut builds = CargoBuilds {
            metadata_commands: discovery_commands,
            ..Default::default()
        };
        let project_source = effective_locks::simulation_context(&root.entry, &system.source);
        let (output, commands) = effective_locks::metadata(
            project_source,
            &system.definition,
            effective_locks::Graph::Simulation,
            rust_target,
            &directory,
            cancel,
        )
        .map_err(|error| {
            BuildFailure::capture(
                root,
                origin,
                &drivers,
                CargoOutput {
                    stdout: Vec::new(),
                    stderr: error.into_bytes(),
                    success: false,
                    truncated: false,
                },
                None,
                None,
            )
            .report(report, cancel)
        })?;
        builds.metadata_commands += commands;
        if !output.success {
            return Err(
                BuildFailure::capture(root, origin, &drivers, output, None, None)
                    .report(report, cancel),
            );
        }
        let metadata: serde_json::Value =
            serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
        resolved_sdk(&metadata)?;
        let rust_inputs = CheckedInputs::capture(&metadata)?;
        let target = crate::bindings::artifact_directory()?
            .canonicalize()
            .map_err(|error| format!("Cannot access Driver build cache: {error}"))?
            .join("drivers");
        ensure_driver_cache(&target)?;
        let (selected, commands) = cargo_resolution::metadata(
            &directory,
            Some(rust_target),
            cargo_resolution::Request::Locked,
            cancel,
        )?;
        builds.metadata_commands += commands;
        if !selected.success {
            return Err(BuildFailure::capture(
                root,
                origin,
                &drivers,
                selected,
                Some(&metadata),
                None,
            )
            .report(report, cancel));
        }
        let selected =
            serde_json::from_slice(&selected.stdout).map_err(|error| error.to_string())?;
        let provenance = ArtifactProvenance {
            profile: backend.profile.label(),
            rust_target,
        };
        let vm = backend.prepare(&selected, &target, Some(project_source), cancel)?;
        let built = vm
            .builder
            .compile(&directory, &executable, &rust_inputs, &target, cancel)
            .map_err(|error| {
                BuildFailure::capture(
                    root,
                    origin,
                    &drivers,
                    CargoOutput {
                        stdout: Vec::new(),
                        stderr: error.into_bytes(),
                        success: false,
                        truncated: false,
                    },
                    Some(&metadata),
                    None,
                )
                .report(report, cancel)
            })?;
        let builder_revision = Sha256::new()
            .chain_update(vm.builder.revision)
            .chain_update(built.toolchain)
            .finalize();
        builds.rustc_commands += u32::from(built.invoked);
        let compiler_inputs = built.compiler_inputs;
        let output = built.output;
        let bytes = built.artifact;
        builds.artifacts(&output);
        if !output.success {
            let sources =
                diagnostics::Sources::new(&directory, &compiled_manifests, root, &plan, &drivers);
            return Err(BuildFailure::capture(
                root,
                origin,
                &drivers,
                output,
                Some(&metadata),
                Some(&sources),
            )
            .report(report, cancel));
        }
        if rust_inputs.changed() {
            return Err(
                "Driver source or a local dependency changed during capture; retry preparation"
                    .into(),
            );
        }
        if cancel.load(Ordering::Acquire) {
            return Err("Preparation cancelled".into());
        }
        let live_ports = Arc::new(runtime_inventory.read(&bytes, &drivers)?);
        let executable_digest = Sha256::digest(&bytes).into();
        let executable_size = bytes.len();
        let runtime_image = vm.environment.image_directory();
        let runtime_stamp = linux_environment::image_stamp(runtime_image)
            .map_err(|error| format!("Cannot identify the captured Linux VM image: {error}"))?;
        let image = application::Image::capture(&bytes, vm.environment.clone())
            .map_err(|error| error.to_string())?;
        vm.require_current()?;
        if linux_environment::image_stamp(runtime_image).map_err(|error| error.to_string())?
            != runtime_stamp
        {
            return Err(
                "The Linux VM runtime image changed during capture; retry preparation".into(),
            );
        }
        let mut source_hash = Sha256::new();
        source_hash.update(rust_inputs.revision());
        source_hash.update(vm.revision);
        source_hash.update(builder_revision);
        let cargo_lock: Arc<[u8]> = fs::read(directory.join("Cargo.lock"))
            .map_err(|error| error.to_string())?
            .into();
        source_hash.update(&cargo_lock);
        let source_revision = source_hash.finalize().into();
        let expected = drivers
            .iter()
            .map(|driver| {
                let document = &root.definitions[&driver.source].document;
                let resources = if plan.programs.contains_key(&driver.scope) {
                    Vec::new()
                } else {
                    crate::bindings::driver_resources(document)?
                };
                Ok(linux_metadata::Expected {
                    revision: *document.digest().as_bytes(),
                    resources,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let cache = linux_metadata::Cache::new(
            &target,
            &executable_digest,
            &source_revision,
            &runtime_stamp,
            (profile.memory_bytes, profile.maximum_callback_fuel),
        );
        let cached = cache.read(&expected);
        let descriptions = match cached {
            Some(descriptions) => descriptions,
            None => {
                let descriptions = describe_host(&image, &drivers, cancel)?;
                for ((metadata, expected), driver) in
                    descriptions.iter().zip(&expected).zip(&drivers)
                {
                    if metadata.revision != expected.revision {
                        return Err(format!(
                            "{}: Driver bindings are stale. Prepare the Driver again against the current System.",
                            driver.source.display()
                        ));
                    }
                    if metadata.resources != expected.resources {
                        return Err(format!(
                            "{}: compiled physical bindings do not match captured features",
                            driver.source.display()
                        ));
                    }
                }
                if !cancel.load(Ordering::Acquire) {
                    cache.write(&descriptions);
                }
                descriptions
            }
        };
        let mut slots = Vec::new();
        for (driver, metadata) in drivers.into_iter().zip(descriptions) {
            let is_program = plan.programs.contains_key(&driver.scope);
            if !is_program
                && let Some(report) = report
                && !cancel.load(Ordering::Acquire)
                && reported_metadata < PREPARATION_REPORT_CAPACITY - 1
            {
                // Reserve one bounded channel slot for the terminal build failure.
                reported_metadata += 1;
                let _ = report.try_send(PreparationUpdate::Metadata(MetadataUpdate {
                    source: driver.source.clone(),
                    metadata: metadata.clone(),
                }));
            }
            let configuration_owner = || {
                let scope = driver
                    .scope
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("/");
                if scope.is_empty() {
                    driver.source.display().to_string()
                } else {
                    format!("{} ({scope})", driver.source.display())
                }
            };
            let configuration = phoxal::driver::resolve_configuration(
                metadata.configuration.as_ref(),
                driver
                    .configuration
                    .configuration
                    .as_ref()
                    .map(|selection| (selection.type_id.as_str(), selection.values.as_slice())),
            )
            .map_err(|detail| format!("{}: {detail}", configuration_owner()))?;
            slots.push(Slot {
                driver,
                metadata,
                configuration,
            });
        }
        hosts.insert(
            origin.clone(),
            Artifact {
                image,
                local_links: routes.links.clone().into(),
                live_ports,
                provenance,
                executable_digest,
                executable_size,
                source_revision,
                cargo_lock,
                raspbian_packages: vm.builder.raspbian_packages,
                compiler_inputs,
                slots,
                profile,
                inputs: rust_inputs,
                builds,
            },
        );
    }
    Prepared::from_hosts(root, plan, hosts, step_ns)
}

fn describe_host(
    image: &application::Image,
    drivers: &[DriverInstance],
    cancel: &AtomicBool,
) -> Result<Vec<Metadata>, String> {
    let mut host = image.start(&[]).map_err(|error| error.to_string())?;
    drivers
        .iter()
        .enumerate()
        .map(|(slot, driver)| {
            if cancel.load(Ordering::Acquire) {
                return Err("Preparation cancelled".into());
            }
            let request = Request {
                slot: slot as u32,
                run_generation: 1,
                host_generation: 1,
                sequence: 1,
                time_ns: 0,
                deadline_ns: driver.configuration.tick_ns.min(1_000_000_000),
                action: Action::Describe,
                samples: Vec::new(),
                capture_ports: false,
            };
            match host
                .call_driver(&request)
                .map_err(|error| error.to_string())?
                .outcome
            {
                Outcome::Metadata(metadata) => Ok(metadata),
                _ => Err("Driver did not publish Rust metadata".into()),
            }
        })
        .collect()
}

fn ensure_driver_cache(path: &Path) -> Result<(), String> {
    // A fresh VM cache shares the same cache ownership marker as Cargo target directories.
    match fs::create_dir(path) {
        Ok(()) => fs::write(
            path.join("CACHEDIR.TAG"),
            "Signature: 8a477f597d28d172789f06886806bc55\n",
        )
        .map_err(|error| format!("Cannot mark Driver build cache: {error}")),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && path.is_dir() => Ok(()),
        Err(error) => Err(format!("Cannot create Driver build cache: {error}")),
    }
}

#[cfg(test)]
mod qualification {
    use super::*;

    #[test]
    fn cache_lease_releases_the_lock_while_an_inherited_descriptor_is_open() {
        let dir = tempfile::tempdir().unwrap();
        let lease = lease_at(dir.path(), &AtomicBool::new(false)).unwrap();
        let inherited = lease.file.try_clone().unwrap();
        let contender = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(dir.path().join(".phoxal-cache.lock"))
            .unwrap();
        assert!(matches!(
            contender.try_lock(),
            Err(fs::TryLockError::WouldBlock)
        ));
        drop(lease);
        contender.try_lock().unwrap();
        drop(inherited);
    }

    #[test]
    fn cargo_primary_span_uses_its_actual_package_not_the_generated_host_directory() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("system.xml");
        let uid = phoxal::model::identity::DefinitionUid::from_bytes([236; 16]).unwrap();
        std::fs::write(
            &source,
            format!(r#"<system schema="1" uid="{uid}" name="Diagnostic proof"/>"#),
        )
        .unwrap();
        let root = crate::resolution::resolve(&source).unwrap();
        let primary = serde_json::json!({"reason":"compiler-message","package_id":"actual-driver","message":{"level":"error","message":"missing field","rendered":"error: missing field\n","spans":[{"file_name":"generated.rs","line_start":1,"column_start":1,"is_primary":false},{"file_name":"src/lib.rs","line_start":17,"column_start":9,"is_primary":true}]}});
        let warning = serde_json::json!({"reason":"compiler-message","package_id":"actual-driver","message":{"level":"warning","message":"unused field","rendered":"warning: unused field\n","spans":[]}});
        let metadata = serde_json::json!({"packages":[{"id":"unrelated","manifest_path":dir.path().join("wrong/Cargo.toml")},{"id":"actual-driver","manifest_path":dir.path().join("driver/Cargo.toml")}]});
        let output = CargoOutput {
            stdout: format!("{warning}\n{primary}\n").into_bytes(),
            stderr: b"Cargo compilation failed\n".to_vec(),
            success: false,
            truncated: false,
        };
        let failure = BuildFailure::capture(
            &root,
            &Origin {
                scope: vec![],
                capability: phoxal::model::identity::ObjectId::new("cpu").unwrap(),
            },
            &[],
            output,
            Some(&metadata),
            None,
        );
        assert_eq!(failure.diagnostics.len(), 1);
        assert_eq!(
            failure.diagnostics[0].file,
            Some(dir.path().join("driver/src/lib.rs"))
        );
        assert_eq!(failure.diagnostics[0].line, 17);
        assert_eq!(failure.diagnostics[0].column, 9);
        assert!(failure.output.contains("warning: unused field"));
        assert!(failure.output.contains("error: missing field"));
        assert!(failure.output.contains("Cargo compilation failed"));
        assert!(!failure.truncated);
    }
    #[test]
    fn retained_compiler_output_stays_bounded_and_reports_utf8_safe_truncation() {
        let mut output = "a".repeat(1024 * 1024 - 1);
        let mut truncated = false;
        append_output(&mut output, "é!", &mut truncated);
        assert_eq!(output.len(), 1024 * 1024 - 1);
        assert!(truncated);
        assert!(output.is_char_boundary(output.len()));
        append_output(&mut output, "x", &mut truncated);
        assert_eq!(output.len(), 1024 * 1024);
        append_output(&mut output, "more compiler output", &mut truncated);
        assert_eq!(output.len(), 1024 * 1024);
        assert!(truncated);
    }
}
