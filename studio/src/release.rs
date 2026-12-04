//! Freeze a saved Project with already captured applications.
mod evidence;
pub(crate) mod hardware;
mod import;
mod layout;
pub(crate) mod reference;
pub(crate) mod seal;
mod source;
pub(crate) mod ui;
pub(crate) mod verify;

use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Seek, Write as _},
    path::{Component, Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use phoxal_tooling::project::Project;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use zip::{ZipWriter, write::SimpleFileOptions};

use crate::{
    model::identity::SourceDigest,
    powered::{
        Artifact, ArtifactProvenance, HostMode,
        build::{
            hardware::Candidate as HardwareCandidate,
            standalone::{Capture, SimulationTarget},
        },
        raspbian_packages::Selection,
    },
    resolution, scenario,
};

#[derive(Clone)]
enum Candidate {
    Build(SimulationTarget, Arc<Capture>),
    Scenario(evidence::Evidence),
    Imported(Arc<import::ImportedEvidence>),
    ImportedBuild(Arc<import::ImportedBuild>),
    Hardware(
        Arc<HardwareCandidate>,
        Option<Arc<phoxal_host::management::hardware::TestReport>>,
    ),
    ImportedHardware(Arc<import::ImportedHardware>),
}

impl Candidate {
    fn raspbian_packages(&self) -> Result<Option<&Selection>, String> {
        Ok(match self {
            Self::Build(_, capture) => capture.artifact.raspbian_packages.as_ref(),
            Self::Scenario(evidence) => evidence
                .capture
                .subject_artifact()?
                .2
                .raspbian_packages
                .as_ref(),
            Self::Imported(evidence) => evidence.raspbian_packages.as_ref(),
            Self::ImportedBuild(build) => build.raspbian_packages.as_ref(),
            Self::Hardware(candidate, _) => candidate.raspbian_packages.as_ref(),
            Self::ImportedHardware(candidate) => candidate.receipt.raspbian_packages.as_ref(),
        })
    }

    fn label(&self) -> String {
        match self {
            Self::Build(target, _) => target.label().into(),
            Self::Scenario(evidence) => {
                let scenario = &evidence.capture.scene.root.root().header().name;
                let count = evidence.report.results.len();
                let cases = if count == 1 { "case" } else { "cases" };
                let mode = evidence.capture.scene.host_mode.label();
                format!("{scenario} · {mode} · {count} passing {cases}")
            }
            Self::Imported(evidence) => evidence.seal.scenario_path.clone().unwrap_or_default(),
            Self::ImportedBuild(build) => build.target.into(),
            Self::Hardware(candidate, _) => {
                hardware::target_name(candidate.bundle.manifest().target()).into()
            }
            Self::ImportedHardware(candidate) => {
                hardware::target_name(candidate.bundle.manifest().target()).into()
            }
        }
    }

    fn validate(
        &self,
        project: &Project,
        root: &resolution::ResolvedRoot,
        frozen: &source::Snapshot,
        output: &Path,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let tracks_output = match self {
            Self::Build(_, capture) => capture.artifact.tracks_build_output(output)?,
            Self::Scenario(evidence) => evidence.capture.tracks_output(output)?,
            Self::Hardware(candidate, _) => candidate.inputs.tracks_output(output)?,
            Self::Imported(_) | Self::ImportedBuild(_) | Self::ImportedHardware(_) => false,
        };
        if tracks_output {
            return Err("Choose a ZIP destination outside the captured Rust packages.".into());
        }
        self.validate_source(project, root, frozen, cancel)
    }

    fn validate_source(
        &self,
        project: &Project,
        root: &resolution::ResolvedRoot,
        frozen: &source::Snapshot,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        if let Some(selection) = self.raspbian_packages()? {
            selection.require_saved(layout::owner(project)?)?;
        }
        match self {
            Self::Build(target, capture) => require_current(*target, capture, root, frozen),
            Self::Scenario(evidence) => evidence.validate(project, frozen),
            Self::Imported(evidence) => evidence.seal.require_matches(project, frozen),
            Self::ImportedBuild(build) => build.seal.require_matches(project, frozen),
            Self::Hardware(candidate, report) => {
                if let Some(report) = report {
                    report.require_candidate(candidate.bundle.staged().id())?;
                }
                hardware::require_built(project, root, frozen, candidate, cancel)
            }
            Self::ImportedHardware(candidate) => {
                crate::powered::build::hardware::require_candidate_target(
                    root,
                    candidate.bundle.manifest(),
                )?;
                candidate.receipt.require_source(project, frozen)
            }
        }
    }

    fn source_dependencies(
        &self,
        project: &Project,
        system: &resolution::ResolvedRoot,
        frozen: &source::Snapshot,
    ) -> Result<BTreeSet<PathBuf>, String> {
        let dependencies = match self {
            Self::Scenario(evidence) => frozen.dependencies(&evidence.capture.scene.root),
            Self::Imported(evidence) => {
                let scenario = evidence
                    .seal
                    .scenario_path
                    .as_ref()
                    .ok_or("The test artifact has no sealed Scenario path.")?;
                let root = resolution::resolve(layout::owner(project)?.join(scenario))?;
                root.require_valid()?;
                frozen.dependencies(&root)
            }
            Self::Build(..)
            | Self::ImportedBuild(_)
            | Self::Hardware(..)
            | Self::ImportedHardware(_) => frozen.dependencies(system),
        };
        Ok(dependencies)
    }
}

#[derive(Serialize)]
struct Manifest<'a> {
    schema: u16,
    name: &'a str,
    project_uid: &'a str,
    project_manifest: PathBuf,
    system_uid: &'a str,
    system_revision: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    library: Option<LibraryRecord<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sdk: Option<SdkRecord<'a>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    linked_projects: Vec<ProjectRecord<'a>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    reference_only: Vec<reference::Group>,
    artifacts: Vec<Application>,
    files: BTreeMap<String, FileRecord>,
}

#[derive(Serialize)]
struct LibraryRecord<'a> {
    tag: &'a str,
    commit: &'a str,
    directory: PathBuf,
}

#[derive(Serialize)]
struct SdkRecord<'a> {
    package: &'static str,
    version: &'a str,
    directory: PathBuf,
}

#[derive(Serialize)]
struct ProjectRecord<'a> {
    name: &'a str,
    uid: &'a str,
    manifest: PathBuf,
    revision: String,
}

#[derive(Deserialize, Serialize)]
struct FileRecord {
    bytes: usize,
    sha256: String,
}

impl FileRecord {
    fn new(bytes: &[u8]) -> Self {
        Self {
            bytes: bytes.len(),
            sha256: format!("{:x}", Sha256::digest(bytes)),
        }
    }

    fn matches(&self, bytes: &[u8]) -> bool {
        self.bytes == bytes.len() && self.sha256 == format!("{:x}", Sha256::digest(bytes))
    }
}

fn portable_path(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && path.components().all(|part| {
            matches!(part, Component::Normal(name) if name.to_str().is_some_and(|name| {
                !name.contains(['\\', ':']) && !name.chars().any(char::is_control)
            }))
        })
        && path.components().collect::<PathBuf>().as_os_str() == path.as_os_str()
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Application {
    Simulation(SimulationApplication),
    Hardware(HardwareApplication),
}

#[derive(Serialize)]
struct SimulationApplication {
    target: &'static str,
    host: String,
    transport: &'static str,
    rust_target: Option<String>,
    profile: Option<&'static str>,
    step_ns: u64,
    source_revision: String,
    executable: String,
    cargo_lock: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    raspbian_packages: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    compile_only: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    qualification: Option<Qualification>,
}

#[derive(Serialize)]
struct HardwareApplication {
    target: phoxal_host::Target,
    host: String,
    rust_target: String,
    candidate_sha256: String,
    source_revision: String,
    manifest: String,
    source_seal: String,
    executable: String,
    cargo_lock: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    test_report: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    raspbian_packages: Option<String>,
}

#[derive(Serialize)]
struct Qualification {
    cases: usize,
    scenario_source_revision: String,
    scenario_transport: &'static str,
    scenario_rust_target: String,
    report: String,
    program: String,
    cargo_lock: String,
}

pub(crate) fn require_name(name: &str) -> Result<&str, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 96 || name.chars().any(char::is_control) {
        return Err("Enter a release name of up to 96 characters.".into());
    }
    Ok(name)
}

pub(crate) struct SelectedArtifacts<'a> {
    pub(crate) builds: &'a [PathBuf],
    pub(crate) tested: &'a [PathBuf],
    pub(crate) hardware: &'a [PathBuf],
}

pub(crate) fn export_selected(
    project: &Project,
    name: &str,
    SelectedArtifacts {
        builds,
        tested,
        hardware,
    }: SelectedArtifacts<'_>,
    reference_only: &[PathBuf],
    output: &Path,
    cancel: &AtomicBool,
) -> Result<usize, String> {
    let count = builds.len() + tested.len() + hardware.len();
    if count == 0 || count > 8 {
        return Err("Select between one and eight artifact directories.".into());
    }
    let candidates = builds
        .iter()
        .map(|directory| {
            import::ImportedBuild::read(directory, project, cancel)
                .map(|build| Candidate::ImportedBuild(Arc::new(build)))
        })
        .chain(tested.iter().map(|directory| {
            import::ImportedEvidence::read(directory, project, cancel)
                .map(|evidence| Candidate::Imported(Arc::new(evidence)))
        }))
        .chain(hardware.iter().map(|directory| {
            import::ImportedHardware::read(directory, cancel)
                .map(|candidate| Candidate::ImportedHardware(Arc::new(candidate)))
        }))
        .collect::<Result<Vec<_>, _>>()?;
    export(
        project,
        name,
        &candidates,
        reference_only,
        output,
        ExportContext {
            reviewed_source: None,
            cancel,
            progress: &|_| {},
        },
    )?;
    Ok(count)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ExportStage {
    CaptureSources,
    CheckArtifacts,
    WriteArchive,
    VerifyInputs,
}

struct ExportContext<'a> {
    reviewed_source: Option<&'a seal::SourceSeal>,
    cancel: &'a AtomicBool,
    progress: &'a dyn Fn(ExportStage),
}

fn export(
    project: &Project,
    name: &str,
    candidates: &[Candidate],
    reference_only: &[PathBuf],
    output: &Path,
    ExportContext {
        reviewed_source,
        cancel,
        progress,
    }: ExportContext<'_>,
) -> Result<(), String> {
    check_cancel(cancel)?;
    let name = require_name(name)?;
    if candidates.is_empty() {
        return Err("Select at least one captured build or passing Scenario.".into());
    }
    let system = project.require_system()?;
    let filename = output.file_name().ok_or("Choose a release ZIP file.")?;
    if output.extension().and_then(|part| part.to_str()) != Some("zip") {
        return Err("Use the .zip extension for the release file.".into());
    }
    let directory = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()
        .map_err(|error| format!("{}: {error}", output.display()))?;
    let output: PathBuf = directory.join(filename);
    if output.symlink_metadata().is_ok() {
        return Err(format!("A file already exists at {}.", output.display()));
    }

    progress(ExportStage::CaptureSources);
    let frozen = source::Snapshot::capture(project, cancel)?;
    let mut omitted = reference::select(&frozen, reference_only)?;
    if let Some(reviewed) = reviewed_source
        && *reviewed != seal::SourceSeal::from_snapshot(project, None, &frozen)?
    {
        return Err(
            "The saved source changed after review. Reopen Create Release to check it again."
                .into(),
        );
    }
    if frozen.tracks_output(&output) {
        return Err(
            "Choose a ZIP destination outside the Project's authored Rust packages.".into(),
        );
    }
    progress(ExportStage::CheckArtifacts);
    let root = resolution::resolve(system)?;
    root.require_valid()?;
    for candidate in candidates {
        candidate.validate(project, &root, &frozen, &output, cancel)?;
        if !omitted.is_empty() {
            let dependencies = candidate.source_dependencies(project, &root, &frozen)?;
            reference::require_available(&candidate.label(), &dependencies, omitted.keys())?;
        }
    }

    let document = root.root();
    let uid = document
        .header()
        .uid
        .as_ref()
        .ok_or("The System has no definition UID.")?;
    let mut manifest = Manifest {
        schema: 1,
        name,
        project_uid: project.uid.as_str(),
        project_manifest: Path::new("project").join(&frozen.project_manifest),
        system_uid: uid.as_str(),
        system_revision: hex(document.digest().as_bytes()),
        library: frozen.library.as_ref().map(|library| LibraryRecord {
            tag: library.release.tag(),
            commit: library.release.commit(),
            directory: Path::new("project").join(&library.directory),
        }),
        sdk: frozen.sdk.as_ref().map(|sdk| SdkRecord {
            package: crate::powered::build::SDK_PACKAGE,
            version: &sdk.version,
            directory: Path::new("project").join(&sdk.directory),
        }),
        linked_projects: frozen
            .linked_projects
            .iter()
            .map(|project| ProjectRecord {
                name: &project.name,
                uid: &project.uid,
                manifest: Path::new("project").join(&project.manifest),
                revision: hex(project.revision.as_bytes()),
            })
            .collect(),
        reference_only: Vec::new(),
        artifacts: Vec::new(),
        files: BTreeMap::new(),
    };
    progress(ExportStage::WriteArchive);
    let mut staged = tempfile::Builder::new()
        .prefix(".phoxal-release-")
        .tempfile_in(&directory)
        .map_err(|error| format!("{}: {error}", directory.display()))?;
    let mut zip = ZipWriter::new(staged.as_file_mut());
    for (path, file) in &frozen.files {
        check_cancel(cancel)?;
        let archived = Path::new("project").join(path);
        if !omitted.is_empty() && reference::omit(&frozen, &mut omitted, &archived, file) {
            continue;
        }
        let relative = path.to_str().ok_or("Release source paths must be UTF-8.")?;
        write_file(
            &mut zip,
            format!("project/{relative}"),
            &file.bytes,
            file.executable,
            &mut manifest.files,
        )?;
    }
    reference::validate_records(&omitted, cancel)?;
    manifest.reference_only = omitted.into_values().collect();
    for (index, candidate) in candidates.iter().enumerate() {
        check_cancel(cancel)?;
        let application = write_application(
            &mut zip,
            candidate,
            index + 1,
            project,
            &frozen,
            &mut manifest.files,
        )?;
        manifest.artifacts.push(application);
    }
    zip.start_file("release.json", SimpleFileOptions::default())
        .map_err(|error| error.to_string())?;
    serde_json::to_writer_pretty(&mut zip, &manifest).map_err(|error| error.to_string())?;
    zip.write_all(b"\n").map_err(|error| error.to_string())?;
    zip.finish().map_err(|error| error.to_string())?;
    staged
        .as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;

    progress(ExportStage::VerifyInputs);
    frozen.require_current(cancel)?;
    for candidate in candidates {
        candidate.validate(project, &root, &frozen, &output, cancel)?;
    }
    check_cancel(cancel)?;
    staged
        .persist_noclobber(&output)
        .map_err(|error| format!("{}: {}", output.display(), error.error))?;
    Ok(())
}

struct ApplicationInput<'a> {
    target: &'static str,
    host: String,
    mode: HostMode,
    rust_target: Option<String>,
    profile: Option<&'static str>,
    step_ns: u64,
    source_revision: String,
    executable: &'a [u8],
    cargo_lock: &'a [u8],
    raspbian_packages: Option<String>,
    compile_only: bool,
    qualification: Option<TestInput<'a>>,
}

struct TestInput<'a> {
    cases: usize,
    source_revision: String,
    transport: HostMode,
    rust_target: &'a str,
    report: &'a [u8],
    program: &'a [u8],
    cargo_lock: &'a [u8],
}

fn write_application<W: std::io::Write + Seek>(
    zip: &mut ZipWriter<W>,
    candidate: &Candidate,
    number: usize,
    project: &Project,
    frozen: &source::Snapshot,
    files: &mut BTreeMap<String, FileRecord>,
) -> Result<Application, String> {
    let raspbian_packages = candidate
        .raspbian_packages()?
        .map(|selection| {
            let directory = Path::new("project").join(
                frozen
                    .project_manifest
                    .parent()
                    .ok_or("The release Project has no directory.")?,
            );
            let archived = directory.join(selection.relative_path());
            let path = archived
                .to_str()
                .ok_or("Raspberry Pi package selection paths must be UTF-8.")?;
            if let Some(existing) = files.get(path) {
                if !existing.matches(selection.contents()) {
                    return Err(format!(
                        "The selected artifacts use conflicting Raspberry Pi OS packages at {path}."
                    ));
                }
            } else {
                write_file(zip, path.to_owned(), selection.contents(), false, files)?;
            }
            Ok(path.to_owned())
        })
        .transpose()?;
    let (artifact, host, mode, step_ns, evidence) = match candidate {
        Candidate::Build(_, capture) => (
            &capture.artifact,
            &capture.host,
            HostMode::LinuxVm,
            capture.step_ns,
            None,
        ),
        Candidate::Scenario(evidence) => {
            let (_, host, artifact) = evidence.capture.subject_artifact()?;
            let scene = &evidence.capture.scene;
            (
                artifact,
                host,
                scene.host_mode,
                scene.environment.step_ns,
                Some(evidence),
            )
        }
        Candidate::Imported(evidence) => {
            return write_payload(
                zip,
                number,
                ApplicationInput {
                    target: evidence.target,
                    host: evidence.host.clone(),
                    mode: evidence.mode,
                    rust_target: Some(evidence.rust_target.clone()),
                    profile: evidence.profile,
                    step_ns: evidence.step_ns,
                    source_revision: evidence.source_revision.clone(),
                    executable: &evidence.executable,
                    cargo_lock: &evidence.cargo_lock,
                    raspbian_packages,
                    compile_only: false,
                    qualification: Some(TestInput {
                        cases: evidence.cases,
                        source_revision: evidence.scenario_source_revision.clone(),
                        transport: evidence.scenario_transport,
                        rust_target: &evidence.scenario_rust_target,
                        report: &evidence.report,
                        program: &evidence.program,
                        cargo_lock: &evidence.program_cargo_lock,
                    }),
                },
                files,
            );
        }
        Candidate::ImportedBuild(build) => {
            return write_payload(
                zip,
                number,
                ApplicationInput {
                    target: build.target,
                    host: build.host.clone(),
                    mode: build.mode,
                    rust_target: Some(build.rust_target.clone()),
                    profile: build.profile,
                    step_ns: build.step_ns,
                    source_revision: build.source_revision.clone(),
                    executable: &build.executable,
                    cargo_lock: &build.cargo_lock,
                    raspbian_packages,
                    compile_only: build.compile_only,
                    qualification: None,
                },
                files,
            );
        }
        Candidate::Hardware(candidate, report) => {
            let metadata = candidate.bundle.files()[0];
            let receipt = hardware::Receipt::capture(
                project,
                frozen,
                metadata,
                candidate.raspbian_packages.as_ref(),
            )?
            .bytes()?;
            let report = report
                .as_deref()
                .map(serde_json::to_vec_pretty)
                .transpose()
                .map_err(|error| error.to_string())?;
            return write_hardware(
                zip,
                &candidate.bundle,
                metadata,
                &receipt,
                report.as_deref(),
                raspbian_packages,
                files,
            );
        }
        Candidate::ImportedHardware(candidate) => {
            return write_hardware(
                zip,
                &candidate.bundle,
                &candidate.metadata,
                &candidate.receipt_bytes,
                candidate.report.as_deref(),
                raspbian_packages,
                files,
            );
        }
    };
    let (target, rust_target, profile) = artifact_target(artifact);
    let executable = artifact.captured_executable()?;
    let report = evidence
        .map(|evidence| scenario::report_bytes(&evidence.report))
        .transpose()?;
    let qualification = evidence
        .zip(report.as_deref())
        .map(|(evidence, report)| TestInput {
            cases: evidence.report.results.len(),
            source_revision: hex(&evidence.capture.program_source_revision),
            transport: evidence.capture.program_transport(),
            rust_target: evidence.capture.program_rust_target(),
            report,
            program: &evidence.capture.program,
            cargo_lock: evidence.capture.program_cargo_lock(),
        });
    write_payload(
        zip,
        number,
        ApplicationInput {
            target,
            host: host.to_string(),
            mode,
            rust_target,
            profile,
            step_ns,
            source_revision: hex(&artifact.source_revision),
            executable: &executable,
            cargo_lock: artifact.cargo_lock(),
            raspbian_packages,
            compile_only: false,
            qualification,
        },
        files,
    )
}

fn write_payload<W: std::io::Write + Seek>(
    zip: &mut ZipWriter<W>,
    number: usize,
    app: ApplicationInput<'_>,
    files: &mut BTreeMap<String, FileRecord>,
) -> Result<Application, String> {
    let target = app.target;
    let (directory, qualification) = match app.qualification {
        Some(test) => {
            let run = format!("{target}/run-{number}");
            let qualification = write_evidence(zip, &run, test, files)?;
            (
                format!("artifacts/scenario-tested/{run}"),
                Some(qualification),
            )
        }
        None => (format!("artifacts/simulation/{target}"), None),
    };
    let executable = format!("{directory}/application");
    let cargo_lock = format!("{directory}/Cargo.lock");
    write_file(zip, executable.clone(), app.executable, true, files)?;
    write_file(zip, cargo_lock.clone(), app.cargo_lock, false, files)?;
    Ok(Application::Simulation(SimulationApplication {
        target: app.target,
        host: app.host,
        transport: app.mode.transport(),
        rust_target: app.rust_target,
        profile: app.profile,
        step_ns: app.step_ns,
        source_revision: app.source_revision,
        executable,
        cargo_lock,
        raspbian_packages: app.raspbian_packages,
        compile_only: app.compile_only.then_some(true),
        qualification,
    }))
}

fn write_hardware<W: std::io::Write + Seek>(
    zip: &mut ZipWriter<W>,
    bundle: &phoxal_host::candidate::Bundle,
    metadata: &[u8],
    receipt: &[u8],
    report: Option<&[u8]>,
    raspbian_packages: Option<String>,
    files: &mut BTreeMap<String, FileRecord>,
) -> Result<Application, String> {
    let manifest = bundle.manifest();
    let directory = format!(
        "artifacts/hardware/{}",
        hardware::target_slug(manifest.target())
    );
    let manifest_path = format!("{directory}/hardware.json");
    let source_seal = format!("{directory}/{}", hardware::RECEIPT);
    let executable = format!("{directory}/application");
    let cargo_lock = format!("{directory}/Cargo.lock");
    let [_, application, lock] = bundle.files();
    write_file(zip, manifest_path.clone(), metadata, false, files)?;
    write_file(zip, source_seal.clone(), receipt, false, files)?;
    write_file(zip, executable.clone(), application, false, files)?;
    write_file(zip, cargo_lock.clone(), lock, false, files)?;
    let test_report = report
        .map(|bytes| {
            let path = format!("{directory}/{}", hardware::TEST_REPORT);
            write_file(zip, path.clone(), bytes, false, files)?;
            Ok::<_, String>(path)
        })
        .transpose()?;
    Ok(Application::Hardware(HardwareApplication {
        target: manifest.target(),
        host: manifest.gpio_requirements().host.clone(),
        rust_target: manifest.gpio_requirements().target.clone(),
        candidate_sha256: bundle.staged().id().into(),
        source_revision: manifest.source_revision().into(),
        manifest: manifest_path,
        source_seal,
        executable,
        cargo_lock,
        test_report,
        raspbian_packages,
    }))
}

fn artifact_target(artifact: &Artifact) -> (&'static str, Option<String>, Option<&'static str>) {
    let ArtifactProvenance {
        profile,
        rust_target,
    } = artifact.provenance;
    let slug = if rust_target == "armv7-unknown-linux-gnueabihf" {
        "raspberry-pi-2b"
    } else if profile.starts_with("Jetson Orin CPU") {
        "jetson-orin"
    } else {
        "managed-linux"
    };
    (slug, Some(rust_target.into()), Some(profile))
}

fn write_evidence<W: std::io::Write + Seek>(
    zip: &mut ZipWriter<W>,
    slug: &str,
    test: TestInput<'_>,
    files: &mut BTreeMap<String, FileRecord>,
) -> Result<Qualification, String> {
    let report = format!("qualification/{slug}/report.json");
    let filename = scenario::PROGRAM_FILENAME;
    let program = format!("qualification/{slug}/{filename}");
    let lock = format!("qualification/{slug}/Cargo.lock");
    write_file(zip, report.clone(), test.report, false, files)?;
    write_file(zip, program.clone(), test.program, true, files)?;
    write_file(zip, lock.clone(), test.cargo_lock, false, files)?;
    Ok(Qualification {
        cases: test.cases,
        scenario_source_revision: test.source_revision,
        scenario_transport: test.transport.transport(),
        scenario_rust_target: test.rust_target.to_owned(),
        report,
        program,
        cargo_lock: lock,
    })
}

fn require_current(
    target: SimulationTarget,
    capture: &Capture,
    root: &resolution::ResolvedRoot,
    frozen: &source::Snapshot,
) -> Result<(), String> {
    if !capture.source_matches(root) || capture.artifact.rust_inputs().changed() {
        return Err(format!(
            "{} is Outdated. Build the saved System again.",
            target.label()
        ));
    }
    capture.artifact.require_compiler_inputs()?;
    require_built_source(
        &capture.root,
        capture.asset_revisions.as_ref().map_err(Clone::clone)?,
        &capture.artifact.rust_inputs(),
        frozen,
    )
}

fn require_built_source(
    root: &resolution::ResolvedRoot,
    assets: &BTreeMap<PathBuf, SourceDigest>,
    inputs: &crate::powered::build::CheckedInputs,
    frozen: &source::Snapshot,
) -> Result<(), String> {
    require_built_files(root, assets, frozen)?;
    inputs.require_frozen(|path| frozen.bytes_for(path), None)
}

fn require_built_files(
    root: &resolution::ResolvedRoot,
    assets: &BTreeMap<PathBuf, SourceDigest>,
    frozen: &source::Snapshot,
) -> Result<(), String> {
    let matches = |path: &Path, expected: SourceDigest| {
        frozen
            .bytes_for(path)
            .is_some_and(|bytes| SourceDigest::capture(bytes) == expected)
    };
    for (path, expected) in &root.project_manifests {
        if !matches(path, *expected) {
            return Err(
                "The frozen Project differs from the Build. Build the saved System again.".into(),
            );
        }
    }
    for (path, document) in &root.definitions {
        if !matches(path, document.document.digest()) {
            return Err(format!(
                "Definition {} differs from the Build. Build the saved System again.",
                path.display()
            ));
        }
    }
    for (path, expected) in assets {
        if !matches(path, *expected) {
            return Err(format!(
                "Asset {} changed after Build. Build the saved System again.",
                path.display()
            ));
        }
    }
    Ok(())
}

fn write_file<W: std::io::Write + Seek>(
    zip: &mut ZipWriter<W>,
    path: String,
    bytes: &[u8],
    executable: bool,
    records: &mut BTreeMap<String, FileRecord>,
) -> Result<(), String> {
    if records.contains_key(&path) {
        return Err(format!("The release contains more than one {path}."));
    }
    let permissions = if executable { 0o755 } else { 0o644 };
    zip.start_file(
        &path,
        SimpleFileOptions::default().unix_permissions(permissions),
    )
    .map_err(|error| error.to_string())?;
    zip.write_all(bytes).map_err(|error| error.to_string())?;
    records.insert(path, FileRecord::new(bytes));
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Release creation cancelled.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Read as _};

    use super::*;

    #[test]
    fn archive_keeps_separate_scenario_evidence_for_the_same_target() {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let mut files = BTreeMap::new();
        let mut receipts = Vec::new();
        for (index, report) in [b"first".as_slice(), b"second"].into_iter().enumerate() {
            let application = write_payload(
                &mut zip,
                index + 1,
                ApplicationInput {
                    target: "jetson-orin",
                    host: "controller".into(),
                    mode: HostMode::LinuxVm,
                    rust_target: None,
                    profile: None,
                    step_ns: 1_000_000,
                    source_revision: "system".into(),
                    executable: b"host application",
                    cargo_lock: b"host lock",
                    raspbian_packages: None,
                    compile_only: false,
                    qualification: Some(TestInput {
                        cases: 1,
                        source_revision: "scenario".into(),
                        transport: HostMode::LinuxVm,
                        rust_target: "aarch64-unknown-linux-gnu",
                        report,
                        program: report,
                        cargo_lock: b"scenario lock",
                    }),
                },
                &mut files,
            )
            .unwrap();
            let Application::Simulation(application) = application else {
                panic!("expected a Simulation application");
            };
            let qualification = application.qualification.unwrap();
            receipts.push((application.executable, qualification.report, report));
        }
        let mut archive = zip::ZipArchive::new(zip.finish().unwrap()).unwrap();
        assert_ne!(receipts[0].0, receipts[1].0);
        assert_eq!(files.len(), 10);
        for (executable, report_path, expected) in receipts {
            assert!(archive.by_name(&executable).is_ok());
            let mut report = Vec::new();
            archive
                .by_name(&report_path)
                .unwrap()
                .read_to_end(&mut report)
                .unwrap();
            assert_eq!(report, expected);
        }
    }
}
