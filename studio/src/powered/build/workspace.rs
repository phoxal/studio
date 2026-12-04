//! Managed checks against the original authored Driver workspace packages.
use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use serde_json::Value;

use super::{
    CargoOutput, DEFAULT_REGISTRY, cargo_metadata_on, cargo_resolution, check_managed_package,
    generated_package, lease,
    linux_environment::{self, CheckEnvironment, PI_TARGET, Profile},
};
use crate::runtime::native::linux_vm::{BUILD_TARGET, apt};
use crate::source::HostTarget;

#[derive(Clone, Copy, clap::ValueEnum)]
pub(crate) enum Mode {
    Api,
    Simulation,
    Hardware,
}

impl Mode {
    fn label(self) -> &'static str {
        match self {
            Self::Api => "shared API",
            Self::Simulation => "simulation",
            Self::Hardware => "hardware",
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Target<'a> {
    Rust(&'a str),
    Physical(&'a HostTarget),
}

pub(super) struct Package {
    pub(super) name: String,
    pub(super) manifest: PathBuf,
}

pub(super) struct Layout {
    pub(super) api: Package,
    pub(super) simulation: Option<Package>,
    pub(super) hardware: Package,
    hardware_metadata: Option<Value>,
    registry_sdk: Option<RegistrySdk>,
}

struct RegistrySdk {
    name: String,
    registry: String,
}

pub(crate) fn declared(manifest: &toml_edit::DocumentMut) -> bool {
    manifest
        .get("workspace")
        .is_some_and(toml_edit::Item::is_table_like)
}

fn canonical_manifest(manifest: &Path) -> Result<PathBuf, String> {
    let manifest = manifest.canonicalize().map_err(|error| {
        format!(
            "Cannot open Driver workspace {}: {error}",
            manifest.display()
        )
    })?;
    manifest
        .parent()
        .filter(|path| {
            path.file_name().is_some_and(|name| name == "driver")
                && manifest
                    .file_name()
                    .is_some_and(|name| name == "Cargo.toml")
        })
        .ok_or("Choose the owning Driver's driver/Cargo.toml workspace manifest")?;
    Ok(manifest)
}

pub(super) fn layout(manifest: &Path, cancel: &AtomicBool) -> Result<(Layout, u32), String> {
    let manifest = canonical_manifest(manifest)?;
    let root = manifest
        .parent()
        .expect("validated Driver workspace directory");
    let authored = super::read_manifest(&manifest)?;
    if !declared(&authored) {
        return Err(format!(
            "{} must define a Driver Cargo workspace",
            manifest.display()
        ));
    }
    let (name, sdk) = super::phoxal_dependency(&authored, &manifest)?;
    let registry_sdk = sdk.get("path").is_none().then(|| RegistrySdk {
        name: name.into(),
        registry: sdk
            .get("registry")
            .and_then(toml_edit::Item::as_str)
            .unwrap_or(DEFAULT_REGISTRY)
            .into(),
    });
    let (output, commands) =
        cargo_resolution::metadata(root, None, cargo_resolution::Request::Layout, cancel)?;
    if !output.success {
        return Err(format!(
            "Cannot read Driver workspace layout.\n{}",
            output.diagnostics()
        ));
    }
    let metadata: Value = serde_json::from_slice(&output.stdout)
        .map_err(|_| "Cargo returned incomplete Driver workspace metadata")?;
    let packages = metadata["packages"]
        .as_array()
        .ok_or("Cargo did not list Driver workspace packages")?;
    let api = package(packages, &manifest)
        .ok_or("driver/Cargo.toml must also define the shared API package")?;
    let hardware = package(packages, &root.join("hardware/Cargo.toml"))
        .ok_or("Add hardware/Cargo.toml as a Driver workspace member")?;
    let simulation = package(packages, &root.join("simulation/Cargo.toml"));
    if simulation.is_none() && root.join("simulation/Cargo.toml").is_file() {
        return Err("Add simulation/Cargo.toml to the Driver workspace members".into());
    }
    for (mode, implementation) in [
        (Mode::Simulation, simulation),
        (Mode::Hardware, Some(hardware)),
    ] {
        if let Some(implementation) = implementation {
            require_shared_api(api, implementation, root, mode)?;
        }
    }
    let layout = Layout {
        api: Package::from_metadata(api)?,
        hardware: Package::from_metadata(hardware)?,
        hardware_metadata: hardware["metadata"]["phoxal"].get("hardware").cloned(),
        simulation: simulation.map(Package::from_metadata).transpose()?,
        registry_sdk,
    };
    Ok((layout, commands))
}

impl Layout {
    pub(super) fn provider_entry(&self) -> Result<Option<String>, String> {
        let Some(metadata) = &self.hardware_metadata else {
            return Ok(None);
        };
        let manifest = &self.hardware.manifest;
        let table = metadata.as_object().ok_or_else(|| {
            format!(
                "{}: package.metadata.phoxal.hardware must be a table",
                manifest.display()
            )
        })?;
        let Some(provider) = table.get("provider") else {
            return Ok(None);
        };
        let entry = provider
            .as_str()
            .filter(|path| {
                path.len() <= 128
                    && !path.contains('.')
                    && phoxal::port::valid_path(&path.replace("::", "."))
            })
            .ok_or_else(|| {
                format!(
                    "{}: package.metadata.phoxal.hardware.provider must name a public Rust type path such as Hardware or gpio::Hardware",
                    manifest.display()
                )
            })?;
        Ok(Some(super::composition::rust_type_path(entry)))
    }

    /// Generate a compiler-only witness for a hardware member that opts into the provider contract.
    pub(super) fn provider_assertion(
        &self,
        api: &str,
        implementation: &str,
    ) -> Result<Option<String>, String> {
        let manifest = &self.hardware.manifest;
        Ok(self.provider_entry()?.map(|entry| {
            format!(
                "const _: fn() = || {{\n    fn require_provider<P: ::phoxal::hardware::Provider<Ports = ::{api}::Ports>>() {{}}\n    require_provider::<::{implementation}{entry}>(); // package.metadata.phoxal.hardware.provider in {manifest:?}\n}};\n"
            )
        }))
    }
}

fn require_shared_api(
    api: &Value,
    implementation: &Value,
    root: &Path,
    mode: Mode,
) -> Result<(), String> {
    if dependencies(implementation).any(|dependency| {
        dependency["kind"].is_null()
            && dependency["optional"] == false
            && dependency["target"].is_null()
            && dependency["name"] == api["name"]
            && dependency["path"].as_str().map(Path::new) == Some(root)
    }) {
        Ok(())
    } else {
        Err(format!(
            "The {} Driver package must depend on the shared API at path \"..\"",
            mode.label()
        ))
    }
}

impl Package {
    fn from_metadata(package: &Value) -> Result<Self, String> {
        let name = package["name"]
            .as_str()
            .ok_or("Cargo did not name the Driver package")?;
        let manifest = package["manifest_path"]
            .as_str()
            .ok_or("Cargo did not name the Driver package manifest")?;
        Ok(Self {
            name: name.into(),
            manifest: manifest.into(),
        })
    }
}

pub(crate) struct Check {
    pub(crate) output: CargoOutput,
    pub(crate) runtime_apt: Option<Result<Vec<apt::Requirement>, String>>,
}

pub(super) fn physical_target_assertion(target: &HostTarget) -> String {
    let (target_cfg, message) = if linux_environment::is_raspberry_pi_2(target) {
        // Rust reports "arm" for the ARMv7 target and identifies hard float separately.
        (
            concat!(
                r#"target_os = "linux", target_arch = "arm", target_env = "gnu", "#,
                r#"target_abi = "eabihf", target_pointer_width = "32", target_endian = "little""#,
            )
            .into(),
            format!(
                "Rust target {} must report 32-bit little-endian ARM GNU hard float on Linux for this Raspberry Pi 2B Host",
                target.rust_target
            ),
        )
    } else {
        (
            format!(
                "target_os = {:?}, target_arch = {:?}",
                target.os.as_str(),
                target.arch.as_str()
            ),
            format!(
                "Rust target {} must report OS {} and architecture {} for this Host",
                target.rust_target, target.os, target.arch
            ),
        )
    };
    format!("#[cfg(not(all({target_cfg})))]\ncompile_error!({message:?});\n")
}

pub(crate) fn check(
    manifest: &Path,
    mode: Mode,
    target: Option<Target<'_>>,
    cancel: &AtomicBool,
    progress: impl Fn(crate::linux_setup::Stage),
) -> Result<Check, String> {
    let profile = match target {
        None | Some(Target::Rust(BUILD_TARGET)) => Profile::Virtual,
        Some(Target::Rust(PI_TARGET)) => Profile::RaspberryPi,
        Some(Target::Rust(target)) => {
            return Err(format!(
                "Managed Driver checks do not support Rust target {target}."
            ));
        }
        Some(Target::Physical(target)) => Profile::select(Some(target))?,
    };
    let manifest = canonical_manifest(manifest)?;
    linux_environment::hardware_check_readiness(profile)?.prepare(cancel, progress)?;
    let environment = CheckEnvironment::open(profile)?;
    let (layout, _) = layout(&manifest, cancel)?;
    let selected = match mode {
        Mode::Api => None,
        Mode::Simulation => layout.simulation.as_ref(),
        Mode::Hardware => Some(&layout.hardware),
    };
    let assertion = if matches!(mode, Mode::Hardware) {
        layout.provider_assertion("driver_api", "driver_implementation")?
    } else {
        None
    };
    let mut wrapper = if assertion.is_some() {
        let mut wrapper = super::linked_application_manifest(
            "driver_workspace",
            [
                (
                    "driver_api",
                    layout.api.manifest.as_path(),
                    Some(&layout.api),
                ),
                (
                    "driver_implementation",
                    layout.api.manifest.as_path(),
                    Some(&layout.hardware),
                ),
            ],
            &super::ProgramBindings::for_source(&manifest),
        )?;
        wrapper.remove("lib");
        wrapper["dependencies"]["phoxal"]
            .as_table_like_mut()
            .expect("the linked manifest declares the SDK")
            .remove("features");
        wrapper
    } else {
        let mut wrapper = toml_edit::DocumentMut::new();
        wrapper["package"]["name"] = toml_edit::value("phoxal-driver-workspace-check");
        wrapper["package"]["version"] = toml_edit::value("0.0.0");
        wrapper["package"]["edition"] = toml_edit::value("2024");
        wrapper["package"]["publish"] = toml_edit::value(false);
        wrapper
    };
    wrapper["workspace"] = toml_edit::Item::Table(toml_edit::Table::new());
    add_dependency(&mut wrapper, "driver_api", &layout.api)?;
    let mut code = "#![no_std]\nextern crate driver_api;\n".to_owned();
    if let Some(implementation) = selected {
        add_dependency(&mut wrapper, "driver_implementation", implementation)?;
        code.push_str("extern crate driver_implementation;\n");
    }
    if let Some(assertion) = assertion {
        code.push_str(&assertion);
    }
    if let Some(Target::Physical(target)) = target {
        code.push_str(&physical_target_assertion(target));
    }
    if let Some(RegistrySdk { name, registry }) = layout.registry_sdk
        && let Some((path, _)) = super::sdk_override(&name, &registry, &manifest)?
    {
        wrapper["patch"][&registry][&name]["path"] =
            toml_edit::value(path.to_str().ok_or("SDK path must be UTF-8")?);
    }

    let _lease = lease(cancel)?;
    let (directory, _) = generated_package("driver_workspace", wrapper, &code)?;
    let (output, _) = cargo_metadata_on(&directory, Some(environment.cargo_target()), cancel)?;
    if !output.success || output.truncated {
        return Err(format!(
            "Could not resolve the Driver {} check.\n{}",
            mode.label(),
            output.diagnostics()
        ));
    }
    let metadata = serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("Could not read the selected Cargo dependencies: {error}"))?;
    let runtime_apt = (matches!(mode, Mode::Hardware)
        && matches!(target, Some(Target::Physical(target)) if target.os.as_str() == "linux"))
    .then(|| {
        Ok(
            super::apt_requirements::selected_packages(&metadata, profile)?
                .runtime
                .into_values()
                .collect(),
        )
    });
    let (output, inputs) = check_managed_package(environment, &directory, None, &metadata, cancel)?;
    if inputs.changed() {
        return Err("The Driver source changed during the check. Check again.".into());
    }
    Ok(Check {
        output,
        runtime_apt,
    })
}

fn dependencies(package: &Value) -> impl Iterator<Item = &Value> {
    package["dependencies"].as_array().into_iter().flatten()
}

fn package<'a>(packages: &'a [Value], manifest: &Path) -> Option<&'a Value> {
    packages
        .iter()
        .find(|package| package["manifest_path"].as_str().map(Path::new) == Some(manifest))
}

fn add_dependency(
    wrapper: &mut toml_edit::DocumentMut,
    alias: &str,
    package: &Package,
) -> Result<(), String> {
    let directory = package
        .manifest
        .parent()
        .and_then(Path::to_str)
        .ok_or("Cargo did not return the Driver package directory")?;
    wrapper["dependencies"][alias]["package"] = toml_edit::value(&package.name);
    wrapper["dependencies"][alias]["path"] = toml_edit::value(directory);
    Ok(())
}
