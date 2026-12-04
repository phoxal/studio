//! Resolve the VM image for the selected simulation packages.

mod pi_sysroot;

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    os::unix::fs::MetadataExt as _,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

use serde_json::Value;
use sha2::{Digest as _, Sha256};

use super::{
    CargoOutput,
    apt_requirements::{self, Packages, selected_packages},
    command,
    linux_builder::Builder,
};
use crate::{
    linux_setup::{self, SetupPlan},
    resources::{Origin, Plan},
    runtime::native::linux_vm::{ApplicationTarget, BUILD_TARGET, Environment, apt},
    source::HostTarget,
};

const PROVISIONER: &[u8] =
    include_bytes!("../../../../crates/runtime/platform/linux-vm/provision_guest.rs");
const SELECTOR: &[u8] = include_bytes!("../../../../crates/runtime/platform/linux-vm/apt.rs");

pub(super) const PI_TARGET: &str = "armv7-unknown-linux-gnueabihf";

#[derive(Clone, Copy)]
pub(crate) struct HostPlatform {
    pub(crate) label: &'static str,
    arch: &'static str,
    environment: &'static str,
    rust_target: &'static str,
    profile: Profile,
}

impl HostPlatform {
    const JETSON: Self = Self {
        label: "Jetson Linux",
        arch: "aarch64",
        environment: "jetson-linux",
        rust_target: BUILD_TARGET,
        profile: Profile::JetsonCpu,
    };
    const RASPBERRY_PI: Self = Self {
        label: "Raspberry Pi OS Trixie",
        arch: "armv7",
        environment: "raspbian-trixie",
        rust_target: PI_TARGET,
        profile: Profile::RaspberryPi,
    };
    pub(crate) const SUPPORTED: [Self; 2] = [Self::JETSON, Self::RASPBERRY_PI];

    fn matches(self, target: &HostTarget) -> bool {
        target.os.as_str() == "linux"
            && target.arch.as_str() == self.arch
            && target.environment.as_str() == self.environment
            && target.rust_target.as_str() == self.rust_target
    }

    pub(crate) fn for_target(target: &HostTarget) -> Option<Self> {
        Self::SUPPORTED
            .into_iter()
            .find(|platform| platform.matches(target))
    }

    pub(crate) fn authored_target(self) -> HostTarget {
        let id =
            |value| phoxal::model::identity::ObjectId::new(value).expect("valid built-in target");
        HostTarget {
            os: id("linux"),
            arch: id(self.arch),
            environment: id(self.environment),
            rust_target: id(self.rust_target),
        }
    }
}

pub(super) fn is_raspberry_pi_2(target: &HostTarget) -> bool {
    HostPlatform::RASPBERRY_PI.matches(target)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Profile {
    Virtual,
    JetsonCpu,
    RaspberryPi,
}

impl Profile {
    pub(super) fn select(target: Option<&HostTarget>) -> Result<Self, String> {
        let Some(target) = target else {
            return Ok(Self::Virtual);
        };
        let os = target.os.as_str();
        let arch = target.arch.as_str();
        let environment = target.environment.as_str();
        let rust_target = target.rust_target.as_str();
        HostPlatform::for_target(target)
            .map(|platform| platform.profile)
            .ok_or_else(|| format!(
                "Managed Linux does not support the authored Host target {os}/{arch}/{environment} ({rust_target})."
            ))
    }

    pub(super) fn cargo_target(self) -> &'static str {
        match self {
            Self::Virtual | Self::JetsonCpu => BUILD_TARGET,
            Self::RaspberryPi => PI_TARGET,
        }
    }

    pub(super) fn apt_environment(self) -> &'static str {
        match self {
            Self::Virtual => "ubuntu-24-04",
            Self::JetsonCpu => HostPlatform::JETSON.environment,
            Self::RaspberryPi => HostPlatform::RASPBERRY_PI.environment,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Virtual => "Virtual Linux ARM64",
            Self::JetsonCpu => "Jetson Orin CPU · Ubuntu 24.04 ARM64",
            Self::RaspberryPi => "Raspberry Pi 2B · Raspberry Pi OS Trixie ARM32",
        }
    }

    fn identity(self) -> &'static [u8] {
        match self {
            Self::Virtual => b"phoxal-virtual-linux-arm64-v1",
            Self::JetsonCpu => b"phoxal-jetson-orin-cpu-ubuntu-24.04-arm64-v1",
            Self::RaspberryPi => b"phoxal-raspberry-pi-2b-raspbian-trixie-arm32-v1",
        }
    }
}

/// The installed Linux environments needed by the actual executable Hosts in a plan.
#[derive(Clone, Default)]
pub(crate) struct LinuxHosts(BTreeMap<Profile, Origin>, bool);

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LinuxReadiness {
    Ready,
    Setup(SetupPlan),
}

impl LinuxReadiness {
    pub(crate) fn prepare(
        self,
        cancel: &AtomicBool,
        progress: impl Fn(linux_setup::Stage),
    ) -> Result<(), String> {
        match self {
            Self::Ready => Ok(()),
            Self::Setup(plan) => plan.install(cancel, progress),
        }
    }
}

impl LinuxHosts {
    pub(crate) fn from_plan(plan: &Plan) -> Result<Self, String> {
        let mut profiles = BTreeMap::new();
        for host in plan.execution.values().collect::<BTreeSet<_>>() {
            let profile = Profile::select(plan.computing[host].target.as_ref())
                .map_err(|error| format!("Computing Host {host}: {error}"))?;
            profiles.entry(profile).or_insert_with(|| host.clone());
        }
        Ok(Self(profiles, false))
    }

    pub(crate) fn with_scenario(mut self) -> Self {
        self.1 = true;
        self
    }

    pub(crate) fn readiness(&self) -> Result<LinuxReadiness, String> {
        self.required_setup(profile_setup)
    }

    fn required_setup(
        &self,
        mut inspect: impl FnMut(Profile) -> Result<SetupPlan, String>,
    ) -> Result<LinuxReadiness, String> {
        let mut setup = SetupPlan::default();
        let scenario_uses_separate_profile = self.1 && !self.0.contains_key(&Profile::Virtual);
        let distinguish_hosts = self.0.len() > 1 || scenario_uses_separate_profile;
        for (&profile, host) in &self.0 {
            let needed = inspect(profile).map_err(|error| {
                if distinguish_hosts {
                    format!("Computing Host {host}: {error}")
                } else {
                    error
                }
            })?;
            setup.standard |= needed.standard;
            setup.pi_builder |= needed.pi_builder;
            setup.pi_runtime |= needed.pi_runtime;
        }
        if scenario_uses_separate_profile {
            let needed =
                inspect(Profile::Virtual).map_err(|error| format!("Scenario runner: {error}"))?;
            setup.standard |= needed.standard;
        }
        Ok(if setup.is_empty() {
            LinuxReadiness::Ready
        } else {
            LinuxReadiness::Setup(setup)
        })
    }
}

pub(super) fn simulation_readiness(profile: Profile) -> Result<LinuxReadiness, String> {
    profile_setup(profile).map(readiness)
}

pub(super) fn managed_check_readiness() -> Result<LinuxReadiness, String> {
    setup_if_required(Profile::Virtual, virtual_builder()).map(readiness)
}

pub(super) fn hardware_check_readiness(profile: Profile) -> Result<LinuxReadiness, String> {
    let builder = CheckEnvironment::open(profile);
    let setup = if profile == Profile::RaspberryPi {
        if builder.is_err()
            && linux_setup::supported()
            && linux_setup::pi_builder::setup_required()?
        {
            SetupPlan {
                standard: linux_setup::standard_setup_required()?,
                pi_builder: true,
                ..SetupPlan::default()
            }
        } else {
            builder.map(|_| SetupPlan::default())?
        }
    } else {
        setup_if_required(profile, builder)?
    };
    with_resolution_builder(profile, setup).map(readiness)
}

fn readiness(setup: SetupPlan) -> LinuxReadiness {
    if setup.is_empty() {
        LinuxReadiness::Ready
    } else {
        LinuxReadiness::Setup(setup)
    }
}

fn profile_setup(profile: Profile) -> Result<SetupPlan, String> {
    with_resolution_builder(profile, setup_if_required(profile, Backend::open(profile))?)
}

fn with_resolution_builder(profile: Profile, mut setup: SetupPlan) -> Result<SetupPlan, String> {
    // Cross-target compilation has its own sysroot. Cargo resolution still uses the shared builder.
    if profile != Profile::Virtual
        && !setup.standard
        && let LinuxReadiness::Setup(resolution) = managed_check_readiness()?
    {
        setup.standard = resolution.standard;
    }
    Ok(setup)
}

fn setup_if_required(
    profile: Profile,
    environment: Result<impl Sized, String>,
) -> Result<SetupPlan, String> {
    let Err(error) = environment else {
        return Ok(SetupPlan::default());
    };
    if linux_setup::supported() {
        if profile == Profile::RaspberryPi {
            let setup = linux_setup::pi_runtime::setup_plan()?;
            if !setup.is_empty() {
                return Ok(setup);
            }
        } else if may_setup_standard(profile) && linux_setup::standard_setup_required()? {
            return Ok(SetupPlan {
                standard: true,
                ..SetupPlan::default()
            });
        }
    }
    Err(error)
}

fn may_setup_standard(profile: Profile) -> bool {
    match profile {
        Profile::RaspberryPi => false,
        Profile::JetsonCpu => true,
        // A new default installation cannot repair a manually configured environment.
        Profile::Virtual => [
            "PHOXAL_LINUX_VM_IMAGE",
            "PHOXAL_LINUX_VM_BUILD_IMAGE",
            "PHOXAL_LINUX_VM_LAUNCHER",
        ]
        .iter()
        .all(|variable| std::env::var_os(variable).is_none()),
    }
}

pub(super) struct Prepared {
    pub environment: Environment,
    pub revision: [u8; 32],
    pub builder: Builder,
    pi_runtime_seed: Option<[u8; 32]>,
}

impl Prepared {
    pub(super) fn require_current(&self) -> Result<(), String> {
        self.builder.require_current(None)?;
        if let Some(runtime_seed) = self.pi_runtime_seed {
            let (_, runtime_revision) = linux_setup::pi_runtime::environment()?;
            if runtime_revision != runtime_seed {
                return Err(
                    "The Raspberry Pi simulation environment changed during capture.".into(),
                );
            }
        }
        Ok(())
    }
}

pub(super) struct Backend {
    pub profile: Profile,
    images: Images,
}

enum Images {
    Aarch64 {
        runtime: Environment,
        builder: Environment,
    },
    RaspberryPi(Box<Prepared>),
}

impl Backend {
    pub(super) fn open(profile: Profile) -> Result<Self, String> {
        let images = match profile {
            Profile::Virtual if !may_setup_standard(profile) => {
                let installation = linux_setup::directory();
                Images::Aarch64 {
                    runtime: Environment::configured(&installation)
                        .map_err(|error| error.to_string())?,
                    builder: virtual_builder()?,
                }
            }
            Profile::Virtual | Profile::JetsonCpu => {
                let (runtime, builder) = linux_setup::managed_environments()?;
                Images::Aarch64 { runtime, builder }
            }
            Profile::RaspberryPi => {
                let (environment, revision) = linux_setup::pi_runtime::environment()?;
                let builder = raspberry_pi_builder()?;
                Images::RaspberryPi(Box::new(Prepared {
                    environment,
                    revision,
                    pi_runtime_seed: Some(revision),
                    builder,
                }))
            }
        };
        Ok(Self { profile, images })
    }

    pub(super) fn cargo_target(&self) -> &'static str {
        self.profile.cargo_target()
    }

    pub(super) fn prepare(
        self,
        metadata: &Value,
        cache: &Path,
        source: Option<&Path>,
        cancel: &AtomicBool,
    ) -> Result<Prepared, String> {
        match self.images {
            Images::Aarch64 { runtime, builder } => {
                prepare_aarch64(self.profile, metadata, cache, runtime, builder, cancel)
            }
            Images::RaspberryPi(mut prepared) => {
                let packages =
                    selected_packages(metadata, self.profile)?.for_simulation_sysroot()?;
                prepared.builder =
                    prepare_pi_builder(prepared.builder, packages, cache, source, cancel)?;
                let sysroot = prepared
                    .builder
                    .sysroot
                    .as_ref()
                    .ok_or("Raspberry Pi sysroot is missing")?;
                prepared.environment = prepared
                    .environment
                    .with_pi_sysroot(sysroot)
                    .map_err(|error| error.to_string())?;
                prepared.revision = Sha256::new()
                    .chain_update(prepared.revision)
                    .chain_update(prepared.builder.revision)
                    .finalize()
                    .into();
                Ok(*prepared)
            }
        }
    }
}

pub(super) fn virtual_builder() -> Result<Environment, String> {
    if may_setup_standard(Profile::Virtual) {
        return linux_setup::managed_environments().map(|(_, builder)| builder);
    }
    Environment::configured_builder(&linux_setup::directory())
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "The managed build environment is missing. Restore the builder paired with this runtime, then try again.".into())
}

pub(super) enum CheckEnvironment {
    Virtual(Environment),
    Jetson(Environment),
    RaspberryPi(Builder),
}

impl CheckEnvironment {
    pub(super) fn open(profile: Profile) -> Result<Self, String> {
        Ok(match profile {
            Profile::Virtual => Self::Virtual(virtual_builder()?),
            Profile::JetsonCpu => Self::Jetson(linux_setup::managed_environments()?.1),
            Profile::RaspberryPi => Self::RaspberryPi(raspberry_pi_builder()?),
        })
    }

    pub(super) fn cargo_target(&self) -> &'static str {
        self.profile().cargo_target()
    }

    fn profile(&self) -> Profile {
        match self {
            Self::Virtual(_) => Profile::Virtual,
            Self::Jetson(_) => Profile::JetsonCpu,
            Self::RaspberryPi(_) => Profile::RaspberryPi,
        }
    }

    pub(super) fn prepare(
        self,
        metadata: &Value,
        cache: &Path,
        cancel: &AtomicBool,
    ) -> Result<Builder, String> {
        self.prepare_for_source(metadata, cache, None, cancel)
    }

    fn prepare_for_source(
        self,
        metadata: &Value,
        cache: &Path,
        source: Option<&Path>,
        cancel: &AtomicBool,
    ) -> Result<Builder, String> {
        let profile = self.profile();
        let packages = selected_packages(metadata, profile)?;
        let seed = match self {
            Self::Virtual(seed) | Self::Jetson(seed) => seed,
            Self::RaspberryPi(builder) => {
                return prepare_pi_builder(builder, packages, cache, source, cancel);
            }
        };
        aarch64_builder(profile, seed, packages.native_build()?, cache, cancel)
    }
}

pub(super) fn raspberry_pi_builder() -> Result<Builder, String> {
    let (environment, sysroot, revision) = linux_setup::pi_builder::builder()?;
    Ok(Builder {
        environment,
        revision,
        pi_seed_revision: Some(revision),
        cargo_target: PI_TARGET,
        target: ApplicationTarget::ArmHardFloat,
        sysroot: Some(sysroot),
        sysroot_apt: None,
        raspbian_packages: None,
    })
}

pub(super) fn physical_builder(
    target: &HostTarget,
    metadata: &Value,
    cache: &Path,
    source: &Path,
    cancel: &AtomicBool,
) -> Result<Builder, String> {
    CheckEnvironment::open(Profile::select(Some(target))?)?.prepare_for_source(
        metadata,
        cache,
        Some(source),
        cancel,
    )
}

fn aarch64_builder(
    profile: Profile,
    seed: Environment,
    packages: BTreeMap<String, apt::Requirement>,
    cache: &Path,
    cancel: &AtomicBool,
) -> Result<Builder, String> {
    let cargo_target = profile.cargo_target();
    let (environment, revision) = resolve_image(
        profile,
        seed,
        "build",
        packages.into_values().collect(),
        cache,
        cancel,
    )?;
    Ok(Builder {
        environment,
        revision,
        cargo_target,
        pi_seed_revision: None,
        target: ApplicationTarget::Aarch64,
        sysroot: None,
        sysroot_apt: None,
        raspbian_packages: None,
    })
}

pub(super) fn prepare_pi_builder(
    mut builder: Builder,
    packages: Packages,
    cache: &Path,
    source: Option<&Path>,
    cancel: &AtomicBool,
) -> Result<Builder, String> {
    if !packages.target_build.is_empty() {
        let seed = builder
            .sysroot
            .as_ref()
            .ok_or("Raspberry Pi sysroot is missing")?;
        let (sysroot, revision, selection) = pi_sysroot::prepare(
            &builder.environment,
            seed,
            &packages.target_build,
            cache,
            source,
            cancel,
        )?;
        builder.sysroot = Some(sysroot);
        builder.raspbian_packages = Some(selection);
        let requirements = packages.target_build.into_values().collect::<Vec<_>>();
        let wire = apt::encode_request(&requirements).map_err(|error| error.to_string())?;
        builder.revision = Sha256::new()
            .chain_update(b"phoxal-pi-sysroot-requirements-v2\0")
            .chain_update(builder.revision)
            .chain_update(revision)
            .chain_update(&wire)
            .finalize()
            .into();
        builder.sysroot_apt = Some(wire);
    }
    let requirements = pi_builder_requirements(packages.builder)?;
    if requirements.is_empty() {
        return Ok(builder);
    }
    let (environment, revision) = resolve_image(
        Profile::RaspberryPi,
        builder.environment,
        "build",
        requirements,
        cache,
        cancel,
    )?;
    builder.environment = environment;
    builder.revision = Sha256::new()
        .chain_update(b"phoxal-pi-native-builder-v1\0")
        .chain_update(builder.revision)
        .chain_update(revision)
        .finalize()
        .into();
    Ok(builder)
}

fn pi_builder_requirements(
    mut builder: BTreeMap<String, apt::Requirement>,
) -> Result<Vec<apt::Requirement>, String> {
    if !builder.is_empty() {
        // APT must preserve the cross compiler and all pinned support packages,
        // including when a requested host tool depends on one of them.
        for requirement in linux_setup::pi_builder::toolchain_packages()? {
            apt_requirements::merge(
                &mut builder,
                "Pinned Raspberry Pi toolchain",
                "builder",
                requirement,
            )?;
        }
    }
    Ok(builder.into_values().collect())
}

fn prepare_aarch64(
    profile: Profile,
    metadata: &Value,
    cache: &Path,
    runtime: Environment,
    builder: Environment,
    cancel: &AtomicBool,
) -> Result<Prepared, String> {
    let mut packages = selected_packages(metadata, profile)?;
    let runtime_packages = std::mem::take(&mut packages.runtime);
    let build_packages = packages.native_build()?;
    let (environment, revision) = resolve_image(
        profile,
        runtime,
        "runtime",
        runtime_packages.into_values().collect(),
        cache,
        cancel,
    )?;
    let builder = aarch64_builder(profile, builder, build_packages, cache, cancel)?;
    Ok(Prepared {
        environment,
        revision,
        builder,
        pi_runtime_seed: None,
    })
}

fn resolve_image(
    profile: Profile,
    environment: Environment,
    role: &str,
    requirements: Vec<apt::Requirement>,
    cache: &Path,
    cancel: &AtomicBool,
) -> Result<(Environment, [u8; 32]), String> {
    let seed = environment.image_directory();
    let stamp =
        image_stamp(seed).map_err(|error| format!("Cannot identify Linux VM seed: {error}"))?;
    let image_cache = cache.join("linux-images");
    let seed_identity = if requirements.is_empty() && role == "runtime" {
        stamp
    } else {
        fs::create_dir_all(&image_cache).map_err(|error| error.to_string())?;
        seed_digest(&environment, &image_cache, stamp, cancel)?
    };
    let mut hash = Sha256::new();
    hash.update(b"phoxal-linux-image-v4\0");
    hash.update(profile.identity());
    hash.update([0]);
    hash.update(role);
    hash.update([0]);
    hash.update(seed_identity);
    hash.update(profile.cargo_target());
    hash.update(PROVISIONER);
    hash.update(SELECTOR);
    for requirement in &requirements {
        hash.update([0]);
        hash.update(requirement.to_string());
    }
    let key: [u8; 32] = hash.finalize().into();
    if requirements.is_empty() {
        return Ok((environment, key));
    }
    let destination = image_cache.join(hex(&key));
    let receipt = destination.join("packages.tsv");
    if !destination.exists() {
        let staging = tempfile::Builder::new()
            .prefix("provisioning-")
            .tempdir_in(&image_cache)
            .map_err(|error| error.to_string())?;
        let install = environment
            .provision(staging.path(), &requirements)
            .map_err(|error| format!("Cannot prepare the Linux provisioning clone: {error}"))?;
        if image_stamp(seed).map_err(|error| error.to_string())? != stamp {
            return Err("The Linux VM seed changed while preparing the provisioning clone".into());
        }
        let output = checked_output(command(install, cancel)?, "Linux VM APT provisioning")?;
        let packages = output
            .strip_prefix(b"OK\n")
            .filter(|bytes| !bytes.is_empty())
            .ok_or("The Linux provisioner did not return an installed-package manifest")?;
        verify_packages(packages, &requirements)?;
        fs::write(staging.path().join("packages.tsv"), packages)
            .map_err(|error| error.to_string())?;
        fs::remove_file(staging.path().join("request")).map_err(|error| error.to_string())?;
        if cancel.load(Ordering::Acquire) {
            return Err("Preparation cancelled".into());
        }
        fs::rename(staging.path(), &destination).map_err(|error| {
            format!(
                "Cannot publish the provisioned Linux image at {}: {error}",
                destination.display()
            )
        })?;
    }
    if !destination.join("disk").is_file() || !destination.join("efi").is_file() {
        return Err(format!(
            "Provisioned Linux image is incomplete at {}",
            destination.display()
        ));
    }
    let installed = fs::read(&receipt)
        .map_err(|error| format!("Cannot read {}: {error}", receipt.display()))?;
    verify_packages(&installed, &requirements)?;
    let identity = Sha256::new()
        .chain_update(key)
        .chain_update(installed)
        .finalize()
        .into();
    Ok((environment.with_image(destination), identity))
}

fn checked_output(output: CargoOutput, operation: &str) -> Result<Vec<u8>, String> {
    if output.success && !output.truncated {
        return Ok(output.stdout);
    }
    Err(format!(
        "{operation} failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    ))
}

fn verify_packages(manifest: &[u8], requirements: &[apt::Requirement]) -> Result<(), String> {
    let manifest = std::str::from_utf8(manifest).map_err(|error| error.to_string())?;
    for package in requirements {
        let installed = manifest.lines().any(|line| {
            line.split_once('\t').is_some_and(|(name, version)| {
                name.split(':').next() == Some(&package.name)
                    && !version.is_empty()
                    && package
                        .version
                        .as_deref()
                        .is_none_or(|required| required == version)
            })
        });
        if !installed {
            return Err(format!("Linux VM package receipt is missing {package}"));
        }
    }
    Ok(())
}

pub(super) fn image_stamp(directory: &Path) -> std::io::Result<[u8; 32]> {
    let mut hash = Sha256::new();
    for name in ["disk", "efi"] {
        let meta = fs::metadata(directory.join(name))?;
        hash.update(meta.dev().to_le_bytes());
        hash.update(meta.ino().to_le_bytes());
        hash.update(meta.len().to_le_bytes());
        hash.update(meta.mtime().to_le_bytes());
        hash.update(meta.mtime_nsec().to_le_bytes());
        hash.update(meta.ctime().to_le_bytes());
        hash.update(meta.ctime_nsec().to_le_bytes());
    }
    Ok(hash.finalize().into())
}

fn seed_digest(
    environment: &Environment,
    cache: &Path,
    stamp: [u8; 32],
    cancel: &AtomicBool,
) -> Result<[u8; 32], String> {
    let stamp_file = cache.join(format!("seed-{}.sha256", hex(&stamp)));
    if let Ok(bytes) = fs::read(&stamp_file)
        && let Ok(digest) = bytes.try_into()
    {
        return Ok(digest);
    }
    let output = checked_output(
        command(environment.digest_command(), cancel)?,
        "Hashing the Linux VM seed",
    )?;
    let result: [u8; 32] = output.try_into().map_err(|_| "Invalid Linux seed digest")?;
    if image_stamp(environment.image_directory()).map_err(|error| error.to_string())? != stamp {
        return Err("The Linux VM seed changed during capture".into());
    }
    fs::write(stamp_file, result).map_err(|error| error.to_string())?;
    Ok(result)
}

pub(super) fn hex(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::{
        HostTarget, LinuxHosts, LinuxReadiness, Origin, PI_TARGET, Plan, Profile, SetupPlan,
        pi_builder_requirements, selected_packages, verify_packages,
    };
    use crate::{linux_setup::pi_builder, runtime::native::linux_vm::apt::Requirement};
    use serde_json::{Value, json};

    fn package(id: &str, phases: Value) -> Value {
        json!({
            "id": id,
            "manifest_path": format!("{id}/Cargo.toml"),
            "metadata": {"phoxal": {"requirements": {"apt": phases}}}
        })
    }

    fn metadata(driver: Value, dependency: Value) -> Value {
        json!({
            "resolve": {"root": "wrapper", "nodes": [
                {"id": "wrapper", "deps": [{"pkg":"driver", "dep_kinds":[{"kind":null}]}]},
                {"id": "driver", "deps": [{"pkg":"dependency", "dep_kinds":[{"kind":null}]}]},
                {"id": "dependency", "deps": []},
                {"id": "hardware", "deps": []}
            ]},
            "packages": [driver, dependency, package("hardware", json!({"runtime": ["--bad"]}))]
        })
    }

    #[test]
    fn managed_linux_profiles_distinguish_virtual_and_authored_targets() {
        use phoxal::model::identity::ObjectId;

        let id = |value| ObjectId::new(value).unwrap();
        let virtual_host = Profile::select(None).unwrap();
        assert_eq!(virtual_host, Profile::Virtual);
        assert_eq!(virtual_host.cargo_target(), "aarch64-unknown-linux-gnu");

        let jetson = HostTarget {
            os: id("linux"),
            arch: id("aarch64"),
            environment: id("jetson-linux"),
            rust_target: id("aarch64-unknown-linux-gnu"),
        };
        let jetson_cpu = Profile::select(Some(&jetson)).unwrap();
        assert_eq!(jetson_cpu, Profile::JetsonCpu);
        assert_eq!(jetson_cpu.cargo_target(), "aarch64-unknown-linux-gnu");

        let generic_linux = HostTarget {
            environment: id("ubuntu-24-04"),
            ..jetson
        };
        assert!(
            Profile::select(Some(&generic_linux))
                .unwrap_err()
                .contains("does not support the authored Host target")
        );

        let pi = HostTarget {
            arch: id("armv7"),
            environment: id("raspbian-trixie"),
            rust_target: id("armv7-unknown-linux-gnueabihf"),
            ..generic_linux
        };
        assert_eq!(Profile::select(Some(&pi)).unwrap(), Profile::RaspberryPi);
        assert_eq!(Profile::RaspberryPi.cargo_target(), PI_TARGET);
        let other_armv7 = HostTarget {
            environment: id("raspbian-bookworm"),
            ..pi
        };
        assert!(
            Profile::select(Some(&other_armv7))
                .unwrap_err()
                .contains("does not support the authored Host target")
        );
    }

    #[test]
    fn mixed_world_setup_unions_executable_profiles_and_scenario_requirements() {
        use crate::source::Computing;
        use phoxal::model::identity::{InstanceId, ObjectId};

        let id = |name| ObjectId::new(name).unwrap();
        let target = |arch, environment, rust_target| HostTarget {
            os: id("linux"),
            arch: id(arch),
            environment: id(environment),
            rust_target: id(rust_target),
        };
        let jetson = target("aarch64", "jetson-linux", "aarch64-unknown-linux-gnu");
        let pi = target("armv7", "raspbian-trixie", PI_TARGET);
        let unsupported = target("armv7", "raspbian-bookworm", PI_TARGET);
        let mut plan = Plan::default();
        for (name, target, executable) in [
            ("virtual", None, true),
            ("jetson", Some(jetson), true),
            ("pi-a", Some(pi.clone()), true),
            ("pi-b", Some(pi), true),
            ("passive", Some(unsupported), false),
        ] {
            let scope = vec![InstanceId::new(name).unwrap()];
            let origin = Origin {
                scope: scope.clone(),
                capability: id("board"),
            };
            plan.computing.insert(
                origin.clone(),
                Computing {
                    id: id("board"),
                    body: None,
                    profile: "phoxal.virtual.v1".into(),
                    target,
                },
            );
            if executable {
                plan.execution.insert(scope, origin);
            }
        }
        let hosts = LinuxHosts::from_plan(&plan).unwrap();
        let mut single = hosts.clone();
        single.0.retain(|profile, _| *profile == Profile::Virtual);
        let reason = "The managed build environment is missing.";
        assert_eq!(
            single.required_setup(|_| Err(reason.into())).unwrap_err(),
            reason
        );
        let mut checked = Vec::new();
        let pending = hosts
            .required_setup(|profile| {
                checked.push(profile);
                Ok(if profile == Profile::RaspberryPi {
                    SetupPlan {
                        pi_runtime: true,
                        ..SetupPlan::default()
                    }
                } else {
                    SetupPlan {
                        standard: true,
                        ..SetupPlan::default()
                    }
                })
            })
            .unwrap();
        assert_eq!(
            checked,
            [Profile::Virtual, Profile::JetsonCpu, Profile::RaspberryPi]
        );
        assert_eq!(
            pending,
            LinuxReadiness::Setup(SetupPlan {
                standard: true,
                pi_builder: false,
                pi_runtime: true,
            })
        );
        assert_eq!(
            hosts.required_setup(|_| Ok(SetupPlan::default())).unwrap(),
            LinuxReadiness::Ready
        );

        let failed = hosts
            .required_setup(|profile| {
                if profile == Profile::RaspberryPi {
                    Err("The installed Pi receipt is stale.".into())
                } else {
                    Ok(SetupPlan {
                        standard: true,
                        ..SetupPlan::default()
                    })
                }
            })
            .unwrap_err();
        assert_eq!(
            failed,
            "Computing Host pi-a/board: The installed Pi receipt is stale."
        );
    }

    #[test]
    fn selected_simulation_packages_merge_pins_and_keep_build_and_runtime_distinct() {
        let cargo = metadata(
            package(
                "driver",
                json!({"runtime": ["libzstd1", "libc6"], "build": ["clang"]}),
            ),
            package(
                "dependency",
                json!({"runtime": ["libc6=2.39-0ubuntu8.7"], "build": ["clang"]}),
            ),
        );
        let packages = selected_packages(&cargo, Profile::Virtual).unwrap();
        assert_eq!(
            packages
                .runtime
                .values()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            ["libc6=2.39-0ubuntu8.7", "libzstd1"]
        );
        assert!(packages.builder.is_empty());
        assert_eq!(packages.target_build.keys().collect::<Vec<_>>(), ["clang"]);
        assert_eq!(
            packages.native_build().unwrap().keys().collect::<Vec<_>>(),
            ["clang"]
        );
    }

    #[test]
    fn host_tools_only_provision_the_builder_and_shared_packages_reach_both_images() {
        let mut derive = package("derive", json!({"runtime": ["derive-runtime"]}));
        derive["targets"] = json!([{"kind":["proc-macro"]}]);
        let cargo = json!({
            "resolve": {"root":"app", "nodes":[
                {"id":"app", "deps":[
                    {"pkg":"shared", "dep_kinds":[{"kind":null}, {"kind":"build"}]},
                    {"pkg":"build-tool", "dep_kinds":[{"kind":"build"}]},
                    {"pkg":"derive", "dep_kinds":[{"kind":null}]},
                    {"pkg":"development", "dep_kinds":[{"kind":"dev"}]}
                ]},
                {"id":"shared", "deps":[]},
                {"id":"build-tool", "deps":[]},
                {"id":"derive", "deps":[{"pkg":"utility", "dep_kinds":[{"kind":null}]}]},
                {"id":"utility", "deps":[]},
                {"id":"development", "deps":[]}
            ]},
            "packages":[
                package("app", json!({"builder":["app-tool"], "build":["app-build"], "runtime":["app-runtime"]})),
                package("shared", json!({"runtime":["shared-runtime"]})),
                package("build-tool", json!({"build":["build-tool-dev"], "runtime":["build-tool-runtime"]})),
                derive,
                package("utility", json!({"runtime":["utility-runtime"]})),
                package("development", json!({"runtime":["--not-an-apt-selector"]}))
            ]
        });
        let packages = selected_packages(&cargo, Profile::Virtual).unwrap();
        assert_eq!(
            packages
                .builder
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            [
                "app-tool",
                "build-tool-dev",
                "build-tool-runtime",
                "derive-runtime",
                "shared-runtime",
                "utility-runtime"
            ]
        );
        assert_eq!(
            packages.target_build.keys().collect::<Vec<_>>(),
            ["app-build"]
        );
        assert_eq!(
            packages
                .runtime
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["app-runtime", "shared-runtime"]
        );
        assert!(packages.native_build().unwrap().contains_key("app-build"));
    }

    #[test]
    fn apt_environment_disambiguates_arm64_targets_and_cross_build_roles() {
        let cargo = json!({
            "resolve": {"root":"app", "nodes":[
                {"id":"app", "deps":[
                    {"pkg":"shared", "dep_kinds":[{"kind":null}, {"kind":"build"}]}
                ]},
                {"id":"shared", "deps":[]}
            ]},
            "packages":[
                package("app", json!({
                    "builder":["gperf"],
                    "target":{
                        "ubuntu-24-04":{"runtime":["virtual-runtime"]},
                        "jetson-linux":{"runtime":["jetson-runtime"]},
                        "raspbian-trixie":{"runtime":["pi-runtime"]}
                    }
                })),
                package("shared", json!({
                    "build":["libusb-1.0-0-dev"],
                    "target":{
                        "ubuntu-24-04":{"build":["libusb-1.0-0-dev=2:1.0.27-1"]},
                        "raspbian-trixie":{"build":["libusb-1.0-0-dev=2:1.0.28-1"]}
                    }
                }))
            ]
        });
        for (profile, runtime, target_build) in [
            (
                Profile::Virtual,
                "virtual-runtime",
                "libusb-1.0-0-dev=2:1.0.27-1",
            ),
            (Profile::JetsonCpu, "jetson-runtime", "libusb-1.0-0-dev"),
            (
                Profile::RaspberryPi,
                "pi-runtime",
                "libusb-1.0-0-dev=2:1.0.28-1",
            ),
        ] {
            let packages = selected_packages(&cargo, profile).unwrap();
            assert_eq!(packages.runtime.keys().collect::<Vec<_>>(), [runtime]);
            assert_eq!(
                packages.target_build["libusb-1.0-0-dev"].to_string(),
                target_build
            );
            assert_eq!(
                packages.builder["libusb-1.0-0-dev"].to_string(),
                "libusb-1.0-0-dev=2:1.0.27-1"
            );
            assert!(packages.builder.contains_key("gperf"));
        }
    }

    #[test]
    fn apt_environment_reports_unknown_targets_and_conflicting_selected_versions() {
        let cargo = |apt| metadata(package("driver", apt), package("dependency", json!({})));
        let unknown = cargo(json!({"target":{"raspian":{"build":["zlib1g-dev"]}}}));
        let error = selected_packages(&unknown, Profile::Virtual).err().unwrap();
        assert!(error.contains("driver/Cargo.toml") && error.contains("unknown APT environment"));

        let conflicting = cargo(json!({
            "build":["zlib1g-dev=1"],
            "target":{"raspbian-trixie":{"build":["zlib1g-dev=2"]}}
        }));
        assert!(selected_packages(&conflicting, Profile::Virtual).is_ok());
        let error = selected_packages(&conflicting, Profile::RaspberryPi)
            .err()
            .unwrap();
        assert!(error.contains("driver/Cargo.toml") && error.contains("conflicting"));
    }

    #[test]
    fn pi_builder_keeps_toolchain_pins_separate_from_arm32_selectors() {
        let cargo = |apt| metadata(package("driver", apt), package("dependency", json!({})));
        let empty = pi_builder_requirements(
            selected_packages(&cargo(json!({})), Profile::RaspberryPi)
                .unwrap()
                .builder,
        )
        .unwrap();
        assert!(empty.is_empty());

        let metadata = cargo(json!({"builder": ["gperf", "gcc-arm-linux-gnueabihf"]}));
        let selected = pi_builder_requirements(
            selected_packages(&metadata, Profile::Virtual)
                .unwrap()
                .builder,
        )
        .unwrap();
        let text = selected.iter().map(ToString::to_string).collect::<Vec<_>>();
        assert!(text.contains(&"gperf".into()));
        assert!(text.contains(&"gcc-arm-linux-gnueabihf=4:13.2.0-7ubuntu1".into()));
        assert_eq!(
            text.len(),
            pi_builder::toolchain_packages().unwrap().len() + 1
        );

        let conflicting = cargo(json!({"builder": ["gcc-arm-linux-gnueabihf=1"]}));
        let error = pi_builder_requirements(
            selected_packages(&conflicting, Profile::Virtual)
                .unwrap()
                .builder,
        )
        .unwrap_err();
        assert!(
            error.contains("Pinned Raspberry Pi toolchain") && error.contains("conflicting"),
            "{error}"
        );

        let target = cargo(
            json!({"build": ["libc6-dev"], "runtime": ["libusb-1.0-0=1"], "builder": ["gperf"]}),
        );
        let packages = selected_packages(&target, Profile::Virtual)
            .unwrap()
            .for_simulation_sysroot()
            .unwrap();
        assert_eq!(
            packages
                .target_build
                .values()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            ["libc6-dev", "libusb-1.0-0=1"]
        );
        assert_eq!(packages.builder.keys().collect::<Vec<_>>(), ["gperf"]);

        let conflicting = cargo(json!({"build": ["libc6=1"], "runtime": ["libc6=2"]}));
        assert!(
            selected_packages(&conflicting, Profile::Virtual)
                .unwrap()
                .for_simulation_sysroot()
                .is_err()
        );
    }

    #[test]
    fn selected_conflicts_and_apt_actions_fail_with_the_authored_manifest() {
        for (selector, expected) in [
            ("libzstd1=2", "conflicting"),
            ("https://example.com/package.deb", "Debian package"),
            ("--allow-unauthenticated", "Debian package"),
        ] {
            let cargo = metadata(
                package("driver", json!({"runtime": ["libzstd1=1"]})),
                package("dependency", json!({"runtime": [selector]})),
            );
            let error = selected_packages(&cargo, Profile::Virtual).err().unwrap();
            assert!(
                error.contains("dependency/Cargo.toml") && error.contains(expected),
                "{error}"
            );
        }
    }

    #[test]
    fn receipt_requires_an_installed_version_for_each_selector() {
        let exact: Requirement = "libzstd1=1".parse().unwrap();
        let unpinned: Requirement = "tzdata".parse().unwrap();
        assert!(
            verify_packages(
                b"libzstd1:arm64\t1\ntzdata\t2\n",
                &[exact.clone(), unpinned]
            )
            .is_ok()
        );
        assert!(verify_packages(b"libzstd1:arm64\t2\n", &[exact]).is_err());
    }
}
