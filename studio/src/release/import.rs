//! Read existing sealed artifacts without building or running their applications.
use std::{
    collections::BTreeMap,
    fs::File,
    io::Read as _,
    path::{Component, Path, PathBuf},
    sync::atomic::AtomicBool,
};

use nix::sys::stat::Mode;
use nix::{
    errno::Errno,
    fcntl::{OFlag, open, openat},
};
use phoxal_tooling::project::Project;
use serde::Deserialize;

use crate::{
    model::identity::RunId,
    powered::{
        HostMode,
        raspbian_packages::{self, Selection},
    },
    resolution,
    runtime::native::linux_vm::{ApplicationTarget, BUILD_TARGET},
    scenario::BatchReport,
    source::{Definition, Environment, Kind},
};

use super::{check_cancel, hardware, hex, seal::SourceSeal};

const RECEIPT_LIMIT: usize = 64 * 1024;
const ARTIFACT_RECEIPT_LIMIT: usize = RECEIPT_LIMIT + 2 * raspbian_packages::MAX_BYTES;
const ELF_LIMIT: usize = 64 * 1024 * 1024;
const LOCK_LIMIT: usize = 8 * 1024 * 1024;
const REPORT_LIMIT: usize = 64 * 1024 * 1024;
pub(super) const PI_TARGET: &str = "armv7-unknown-linux-gnueabihf";

pub(super) struct ImportedEvidence {
    pub(super) seal: SourceSeal,
    pub(super) target: &'static str,
    pub(super) host: String,
    pub(super) mode: HostMode,
    pub(super) rust_target: String,
    pub(super) profile: Option<&'static str>,
    pub(super) step_ns: u64,
    pub(super) source_revision: String,
    pub(super) scenario_source_revision: String,
    pub(super) scenario_transport: HostMode,
    pub(super) scenario_rust_target: String,
    pub(super) cases: usize,
    pub(super) executable: Vec<u8>,
    pub(super) cargo_lock: Vec<u8>,
    pub(super) raspbian_packages: Option<Selection>,
    pub(super) program: Vec<u8>,
    pub(super) program_cargo_lock: Vec<u8>,
    pub(super) report: Vec<u8>,
}

pub(super) struct ImportedBuild {
    pub(super) seal: SourceSeal,
    pub(super) target: &'static str,
    pub(super) host: String,
    pub(super) mode: HostMode,
    pub(super) rust_target: String,
    pub(super) profile: Option<&'static str>,
    pub(super) step_ns: u64,
    pub(super) source_revision: String,
    pub(super) compile_only: bool,
    pub(super) executable: Vec<u8>,
    pub(super) cargo_lock: Vec<u8>,
    pub(super) raspbian_packages: Option<Selection>,
}

pub(super) struct ImportedHardware {
    pub(super) bundle: phoxal_host::candidate::Bundle,
    pub(super) metadata: Vec<u8>,
    pub(super) receipt: hardware::Receipt,
    pub(super) receipt_bytes: Vec<u8>,
    pub(super) report: Option<Vec<u8>>,
}

impl ImportedHardware {
    pub(super) fn read(directory: &Path, cancel: &AtomicBool) -> Result<Self, String> {
        use phoxal_host::candidate::{Bundle, Manifest};

        check_cancel(cancel)?;
        let files = Directory::open(directory)?;
        let receipt_bytes = files
            .read(hardware::RECEIPT, ARTIFACT_RECEIPT_LIMIT)
            .map_err(|error| {
                format!("Export a hardware candidate with --physical --release-ready. {error}")
            })?;
        let receipt: hardware::Receipt = serde_json::from_slice(&receipt_bytes)
            .map_err(|error| format!("Invalid hardware source seal: {error}"))?;
        let metadata = files.read("hardware.json", 1024 * 1024)?;
        let manifest = Manifest::from_json(&metadata)?;
        receipt.require_bundle(&metadata, &manifest)?;
        check_cancel(cancel)?;
        let application = files.read("application", ELF_LIMIT)?;
        let cargo_lock = files.read("Cargo.lock", LOCK_LIMIT)?;
        let bundle = Bundle::new(manifest, application, cargo_lock)?;
        let report = files.read_optional(hardware::TEST_REPORT, 4096)?;
        if let Some(bytes) = &report {
            let report: phoxal_host::management::hardware::TestReport =
                serde_json::from_slice(bytes)
                    .map_err(|error| format!("Invalid hardware test report: {error}"))?;
            report.require_candidate(bundle.staged().id())?;
        }
        check_cancel(cancel)?;
        Ok(Self {
            bundle,
            metadata,
            receipt,
            receipt_bytes,
            report,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BuildReceipt {
    schema: Option<u16>,
    #[serde(rename = "output")]
    _output: PathBuf,
    #[serde(rename = "source")]
    _source: PathBuf,
    system_uid: String,
    document_revision: String,
    source_revision: String,
    host: String,
    transport: HostMode,
    rust_target: Option<String>,
    profile: Option<String>,
    compile_only: Option<bool>,
    step_ns: u64,
    executable: FileReceipt,
    cargo_lock: FileReceipt,
    raspbian_packages: Option<Selection>,
    release_source: Option<SourceSeal>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TestReceipt {
    schema: u16,
    scenario_source: PathBuf,
    scenario_uid: String,
    scenario_revision: String,
    system_uid: String,
    system_revision: String,
    subject: Vec<String>,
    host: String,
    transport: HostMode,
    rust_target: Option<String>,
    profile: Option<String>,
    step_ns: u64,
    source_revision: String,
    scenario_source_revision: Option<String>,
    scenario_transport: HostMode,
    scenario_rust_target: String,
    executable: FileReceipt,
    cargo_lock: FileReceipt,
    raspbian_packages: Option<Selection>,
    scenario_program: FileReceipt,
    scenario_cargo_lock: Option<FileReceipt>,
    report: FileReceipt,
    release_source: Option<SourceSeal>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileReceipt {
    file: String,
    bytes: usize,
    sha256: String,
}

impl ImportedBuild {
    pub(super) fn read(
        directory: &Path,
        project: &Project,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        check_cancel(cancel)?;
        let files = Directory::open(directory)?;
        let receipt: BuildReceipt =
            serde_json::from_slice(&files.read("build.json", ARTIFACT_RECEIPT_LIMIT)?)
                .map_err(|error| format!("Invalid build.json: {error}"))?;
        if receipt.schema != Some(1) {
            return Err("Expected a release-ready Build receipt with schema 1.".into());
        }
        let seal = receipt
            .release_source
            .filter(|seal| seal.scenario_path.is_none())
            .ok_or(
                "The Build has no standalone release source seal. Export a release-ready Build.",
            )?;
        if !matches_project(&seal, project, &receipt.system_uid) {
            return Err("The Build does not identify a sealed System in this Project.".into());
        }
        if !is_sha256(&receipt.source_revision)
            || !Environment::STEP_NS_RANGE.contains(&receipt.step_ns)
        {
            return Err("The Build receipt has an invalid Rust source revision or step.".into());
        }

        let target = Target::from_provenance(
            receipt.transport,
            receipt.rust_target.as_deref(),
            receipt.profile.as_deref(),
        )?;
        let compile_only = receipt.compile_only.unwrap_or(false);
        if compile_only && target.slug != "raspberry-pi-2b" {
            return Err("A compile-only Build receipt must target Raspberry Pi 2B.".into());
        }

        let source = project.require_system()?;
        let root = resolution::resolve(source)?;
        root.require_valid()?;
        let system = root.root();
        if root.entry != source
            || system.kind() != Kind::System
            || system.header().uid.as_ref().map(|uid| uid.as_str())
                != Some(receipt.system_uid.as_str())
            || hex(system.digest().as_bytes()) != receipt.document_revision
            || root
                .system_host(&[])
                .is_none_or(|host| host.to_string() != receipt.host)
        {
            return Err("The saved System or selected Host differs from the sealed Build.".into());
        }

        let (executable, cargo_lock) =
            target.read_host(&files, &receipt.executable, &receipt.cargo_lock, cancel)?;
        target.require_package_selection(project, receipt.raspbian_packages.as_ref())?;
        check_cancel(cancel)?;
        Ok(Self {
            seal,
            target: target.slug,
            host: receipt.host,
            mode: receipt.transport,
            rust_target: target.rust_target.into(),
            profile: target.profile,
            step_ns: receipt.step_ns,
            source_revision: receipt.source_revision,
            compile_only,
            executable,
            cargo_lock,
            raspbian_packages: receipt.raspbian_packages,
        })
    }
}

impl ImportedEvidence {
    pub(super) fn read(
        directory: &Path,
        project: &Project,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let files = Directory::open(directory)?;
        check_cancel(cancel)?;
        let receipt: TestReceipt =
            serde_json::from_slice(&files.read("test-artifact.json", ARTIFACT_RECEIPT_LIMIT)?)
                .map_err(|error| format!("Invalid test-artifact.json: {error}"))?;
        if receipt.schema != 1 {
            return Err("Expected test artifact receipt schema 1.".into());
        }
        let seal = receipt.release_source.as_ref().ok_or(
            "The test artifact has no release source seal. Export a release-ready test artifact.",
        )?;
        let scenario_source_revision = receipt
            .scenario_source_revision
            .as_deref()
            .filter(|digest| is_sha256(digest))
            .ok_or("The test artifact has no valid Scenario Rust source revision.")?;
        if !is_sha256(&receipt.source_revision) {
            return Err("The test artifact has no valid Host Rust source revision.".into());
        }
        let program_lock = receipt
            .scenario_cargo_lock
            .as_ref()
            .ok_or("The test artifact is missing its Scenario Cargo.lock receipt.")?;

        let target = Target::from_provenance(
            receipt.transport,
            receipt.rust_target.as_deref(),
            receipt.profile.as_deref(),
        )?;
        let sources = receipt.verify_source(project, seal)?;
        let (executable, cargo_lock) =
            target.read_host(&files, &receipt.executable, &receipt.cargo_lock, cancel)?;
        if receipt.scenario_transport != receipt.transport {
            return Err(
                "The Scenario runner transport does not match its captured execution.".into(),
            );
        }
        if receipt.scenario_transport != HostMode::LinuxVm
            || receipt.scenario_rust_target != BUILD_TARGET
        {
            return Err("The sealed Scenario must use its managed Linux ARM64 runner.".into());
        }
        let program = files.payload(
            &receipt.scenario_program,
            crate::scenario::PROGRAM_FILENAME,
            ELF_LIMIT,
            cancel,
        )?;
        ApplicationTarget::Aarch64
            .validate_elf(&program)
            .map_err(|error| format!("Invalid managed Scenario executable: {error}"))?;
        let program_cargo_lock =
            files.payload(program_lock, "scenario.Cargo.lock", LOCK_LIMIT, cancel)?;
        require_cargo_lock(
            &program_cargo_lock,
            "scenario.Cargo.lock",
            "phoxal-captured-scenario",
        )?;
        let report = files.payload(&receipt.report, "report.json", REPORT_LIMIT, cancel)?;
        let cases = receipt.verify_report(&report, &sources, scenario_source_revision)?;
        target.require_package_selection(project, receipt.raspbian_packages.as_ref())?;
        check_cancel(cancel)?;

        Ok(Self {
            seal: seal.clone(),
            target: target.slug,
            host: receipt.host,
            mode: receipt.transport,
            rust_target: target.rust_target.into(),
            profile: target.profile,
            step_ns: receipt.step_ns,
            source_revision: receipt.source_revision,
            scenario_source_revision: scenario_source_revision.into(),
            scenario_transport: receipt.scenario_transport,
            scenario_rust_target: receipt.scenario_rust_target,
            cases,
            executable,
            cargo_lock,
            raspbian_packages: receipt.raspbian_packages,
            program,
            program_cargo_lock,
            report,
        })
    }
}

impl TestReceipt {
    fn verify_source(
        &self,
        project: &Project,
        seal: &SourceSeal,
    ) -> Result<BTreeMap<String, String>, String> {
        let relative = Path::new(
            seal.scenario_path
                .as_deref()
                .ok_or("The test artifact has no sealed Scenario path.")?,
        );
        if !matches_project(seal, project, &self.system_uid)
            || relative.as_os_str().is_empty()
            || relative
                .components()
                .any(|part| !matches!(part, Component::Normal(_)))
            || relative.components().collect::<PathBuf>().as_os_str() != relative.as_os_str()
            || !self.scenario_source.is_absolute()
            || !self.scenario_source.ends_with(relative)
        {
            return Err(
                "The test artifact does not identify a sealed Scenario in this Project.".into(),
            );
        }
        let owner = project
            .manifest
            .parent()
            .ok_or("The Project has no directory.")?;
        let scenario_path = owner.join(relative);
        if !project.definitions.contains(&scenario_path) {
            return Err("The sealed Scenario is no longer declared in this Project.".into());
        }
        let root = resolution::resolve(&scenario_path)?;
        root.require_valid()?;
        if root.entry != scenario_path {
            return Err("The sealed Scenario path changed.".into());
        }
        let scenario = root.root();
        let Definition::Scenario(definition) = scenario.definition() else {
            return Err("The sealed Project definition must be a Scenario.".into());
        };
        let subject = definition
            .local_system
            .as_ref()
            .ok_or("The sealed Scenario has no System subject.")?;
        let scope = std::slice::from_ref(&subject.id);
        let system = root
            .system_owner(scope)
            .filter(|system| {
                subject.expected_uid.as_ref() == Some(&system.definition)
                    && system.definition.as_str() == self.system_uid
            })
            .ok_or("The Scenario subject no longer matches the tested System.")?;
        let system_source = project.require_system()?;
        let system_document = root
            .definitions
            .get(system_source)
            .ok_or("The tested System definition is not in the captured Scenario.")?;
        let host = root
            .system_host(scope)
            .ok_or("The tested System no longer has its selected Host.")?;
        if system.source != system_source
            || self.subject.len() != 1
            || self.subject[0] != subject.id.as_str()
            || self.host != host.to_string()
            || scenario.header().uid.as_ref().map(|uid| uid.as_str())
                != Some(self.scenario_uid.as_str())
            || hex(scenario.digest().as_bytes()) != self.scenario_revision
            || hex(system_document.document.digest().as_bytes()) != self.system_revision
            || !Environment::STEP_NS_RANGE.contains(&self.step_ns)
            || root.world.as_ref().map(|world| world.environment.step_ns) != Some(self.step_ns)
        {
            return Err(
                "The sealed Scenario, System or Host differs from the tested application.".into(),
            );
        }
        root.definitions
            .values()
            .map(|source| {
                let uid = source
                    .document
                    .header()
                    .uid
                    .as_ref()
                    .ok_or("Missing captured definition UID.")?;
                Ok((uid.to_string(), hex(source.document.digest().as_bytes())))
            })
            .collect()
    }

    fn verify_report(
        &self,
        bytes: &[u8],
        sources: &BTreeMap<String, String>,
        scenario_source_revision: &str,
    ) -> Result<usize, String> {
        let batch: BatchReport = serde_json::from_slice(bytes)
            .map_err(|error| format!("Invalid captured Scenario report: {error}"))?;
        let Some(first) = batch.results.first().filter(|_| batch.passed()) else {
            return Err(
                "The sealed Scenario report must contain a completed passing batch.".into(),
            );
        };
        if !batch.results.iter().all(|case| {
            case.run
                .as_ref()
                .is_some_and(|id| RunId::new(id.clone()).is_ok())
                && case
                    .run_generation
                    .is_some_and(|generation| generation != 0)
                && Path::new(&case.scenario_source) == self.scenario_source
                && case.step_ns == self.step_ns
                && case.host_transport == Some(self.transport)
                && case.program_binary.as_deref() == Some(self.scenario_program.sha256.as_str())
                && case.program_source.as_deref() == Some(scenario_source_revision)
                && case.program_transport == Some(self.scenario_transport)
                && case.program_rust_target.as_deref() == Some(self.scenario_rust_target.as_str())
                && &case.source_revisions == sources
                && case.asset_revisions == first.asset_revisions
                && case.driver_binaries == first.driver_binaries
                && case.driver_cargo_lock_digests == first.driver_cargo_lock_digests
                && case.driver_binaries.get(&self.host) == Some(&self.executable.sha256)
                && case.driver_cargo_lock_digests.get(&self.host) == Some(&self.cargo_lock.sha256)
                && case
                    .assertions
                    .iter()
                    .all(|assertion| assertion.assertion.passed)
        }) {
            return Err(
                "The passing report does not match the sealed Scenario and Host artifacts.".into(),
            );
        }
        Ok(batch.results.len())
    }
}

struct Target {
    slug: &'static str,
    rust_target: &'static str,
    profile: Option<&'static str>,
    elf: ApplicationTarget,
}

impl Target {
    fn require_package_selection(
        &self,
        project: &Project,
        selection: Option<&Selection>,
    ) -> Result<(), String> {
        if let Some(selection) = selection {
            if self.rust_target != PI_TARGET {
                return Err(
                    "The captured package selection requires a Raspberry Pi target.".into(),
                );
            }
            selection.require_saved(super::layout::owner(project)?)?;
        }
        Ok(())
    }

    fn from_provenance(
        transport: HostMode,
        rust_target: Option<&str>,
        profile: Option<&str>,
    ) -> Result<Self, String> {
        const VIRTUAL: &str = "Virtual Linux ARM64";
        const JETSON: &str = "Jetson Orin CPU · Ubuntu 24.04 ARM64";
        const PI: &str = "Raspberry Pi 2B · Raspberry Pi OS Trixie ARM32";
        let (slug, rust_target, profile, elf) = match (transport, rust_target, profile) {
            (HostMode::LinuxVm, Some(BUILD_TARGET), Some(JETSON)) => (
                "jetson-orin",
                BUILD_TARGET,
                Some(JETSON),
                ApplicationTarget::Aarch64,
            ),
            (HostMode::LinuxVm, Some(PI_TARGET), Some(PI)) => (
                "raspberry-pi-2b",
                PI_TARGET,
                Some(PI),
                ApplicationTarget::ArmHardFloat,
            ),
            (HostMode::LinuxVm, Some(BUILD_TARGET), Some(VIRTUAL)) => (
                "managed-linux",
                BUILD_TARGET,
                Some(VIRTUAL),
                ApplicationTarget::Aarch64,
            ),
            _ => {
                return Err("The artifact has an invalid target, transport or profile.".into());
            }
        };
        Ok(Self {
            slug,
            rust_target,
            profile,
            elf,
        })
    }

    fn read_host(
        &self,
        files: &Directory<'_>,
        executable: &FileReceipt,
        lock: &FileReceipt,
        cancel: &AtomicBool,
    ) -> Result<(Vec<u8>, Vec<u8>), String> {
        let executable = files.payload(executable, "application", ELF_LIMIT, cancel)?;
        self.elf
            .validate_elf(&executable)
            .map_err(|error| format!("Invalid captured application: {error}"))?;
        let cargo_lock = files.payload(lock, "Cargo.lock", LOCK_LIMIT, cancel)?;
        require_cargo_lock(&cargo_lock, "Cargo.lock", "phoxal-captured-native_host")?;
        Ok((executable, cargo_lock))
    }
}

struct Directory<'a> {
    path: &'a Path,
    file: File,
}

impl<'a> Directory<'a> {
    fn open(path: &'a Path) -> Result<Self, String> {
        let flags = OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC;
        let file = open(path, flags, Mode::empty())
            .map(File::from)
            .map_err(|error| {
                format!("Cannot open artifact directory {}: {error}", path.display())
            })?;
        Ok(Self { path, file })
    }

    fn read(&self, name: &str, limit: usize) -> Result<Vec<u8>, String> {
        self.read_optional(name, limit)?
            .ok_or_else(|| format!("{}: {}", self.path.join(name).display(), Errno::ENOENT))
    }

    fn read_optional(&self, name: &str, limit: usize) -> Result<Option<Vec<u8>>, String> {
        let flags = OFlag::O_RDONLY | OFlag::O_NOFOLLOW | OFlag::O_NONBLOCK | OFlag::O_CLOEXEC;
        let failure =
            |error: &dyn std::fmt::Display| format!("{}: {error}", self.path.join(name).display());
        let file = match openat(&self.file, name, flags, Mode::empty()) {
            Ok(file) => File::from(file),
            Err(Errno::ENOENT) => return Ok(None),
            Err(error) => return Err(failure(&error)),
        };
        let metadata = file.metadata().map_err(|error| failure(&error))?;
        if !metadata.is_file() || metadata.len() > limit as u64 {
            return Err(failure(&format_args!(
                "Expected an ordinary file within the {limit}-byte read limit."
            )));
        }
        let mut bytes = Vec::new();
        file.take(limit as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| failure(&error))?;
        if bytes.len() > limit {
            return Err(failure(&format_args!(
                "File exceeded the {limit}-byte read limit."
            )));
        }
        Ok(Some(bytes))
    }

    fn payload(
        &self,
        record: &FileReceipt,
        name: &str,
        limit: usize,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, String> {
        check_cancel(cancel)?;
        if record.file != name || !(1..=limit).contains(&record.bytes) || !is_sha256(&record.sha256)
        {
            return Err(format!(
                "Invalid file record for {name} in the artifact receipt."
            ));
        }
        let bytes = self.read(name, record.bytes)?;
        let digest = crate::model::identity::SourceDigest::capture(&bytes);
        if bytes.len() != record.bytes || hex(digest.as_bytes()) != record.sha256 {
            return Err(format!(
                "{name} differs from the captured file size or SHA-256."
            ));
        }
        Ok(bytes)
    }
}

fn matches_project(seal: &SourceSeal, project: &Project, system_uid: &str) -> bool {
    seal.schema == 1
        && is_sha256(&seal.source_sha256)
        && seal.project_uid == project.uid.as_str()
        && seal.system_uid == system_uid
}

fn is_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn require_cargo_lock(bytes: &[u8], name: &str, application: &str) -> Result<(), String> {
    let text = std::str::from_utf8(bytes).map_err(|error| format!("Invalid {name}: {error}"))?;
    let document =
        toml_edit::Document::parse(text).map_err(|error| format!("Invalid {name}: {error}"))?;
    if document
        .get("version")
        .and_then(toml_edit::Item::as_integer)
        != Some(4)
        || !document
            .get("package")
            .and_then(toml_edit::Item::as_array_of_tables)
            .is_some_and(|packages| {
                packages.iter().any(|package| {
                    package.get("source").is_none()
                        && package.get("name").and_then(toml_edit::Item::as_str)
                            == Some(application)
                })
            })
    {
        return Err(format!(
            "{name} must be the generated version 4 lock for {application}."
        ));
    }
    Ok(())
}
