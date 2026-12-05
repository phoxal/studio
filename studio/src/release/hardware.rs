//! Preserve a Development Host candidate and its saved source seal.

use std::{path::Path, sync::atomic::AtomicBool};

use phoxal_host::{Target, candidate::Manifest};
use phoxal_tooling::project::{self, Project};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::{
    powered::{
        build::hardware::{self, Candidate},
        raspbian_packages::Selection,
    },
    resolution::ResolvedRoot,
};

use super::{require_built_files, seal::SourceSeal, source::Snapshot};

pub(crate) const RECEIPT: &str = "release-source.json";
pub(super) const TEST_REPORT: &str = "hardware-test.json";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Receipt {
    source: SourceSeal,
    hardware_manifest_sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) raspbian_packages: Option<Selection>,
}

impl Receipt {
    pub(super) fn capture(
        project: &Project,
        frozen: &Snapshot,
        manifest_bytes: &[u8],
        raspbian_packages: Option<&Selection>,
    ) -> Result<Self, String> {
        Ok(Self {
            source: SourceSeal::from_snapshot(project, None, frozen)?,
            hardware_manifest_sha256: format!("{:x}", Sha256::digest(manifest_bytes)),
            raspbian_packages: raspbian_packages.cloned(),
        })
    }

    pub(super) fn bytes(&self) -> Result<Vec<u8>, String> {
        serde_json::to_vec_pretty(self).map_err(|error| error.to_string())
    }

    pub(super) fn require_bundle(
        &self,
        manifest_bytes: &[u8],
        manifest: &Manifest,
    ) -> Result<(), String> {
        if self.source.scenario_path.is_some()
            || self.source.system_uid != manifest.system_uid()
            || self.hardware_manifest_sha256 != format!("{:x}", Sha256::digest(manifest_bytes))
        {
            return Err("The hardware manifest differs from the sealed candidate.".into());
        }
        if let Some(selection) = &self.raspbian_packages {
            if manifest.target() != Target::RaspberryPi2B {
                return Err("The hardware candidate has a Raspberry Pi package lock for a different target.".into());
            }
            selection.versions()?;
        }
        Ok(())
    }

    pub(super) fn require_source(
        &self,
        project: &Project,
        frozen: &Snapshot,
    ) -> Result<(), String> {
        self.source.require_matches(project, frozen).map_err(|_| {
            "The saved Project differs from the sealed hardware candidate. Build again with --physical --release-ready.".into()
        })
    }
}

pub(crate) struct SealedHardware {
    frozen: Snapshot,
    receipt: Vec<u8>,
    raspbian_packages: Option<Selection>,
}

impl SealedHardware {
    pub(crate) fn capture(candidate: &Candidate, cancel: &AtomicBool) -> Result<Self, String> {
        let owner = project::directory(&candidate.root.entry).ok_or(
            "Choose the System declared in a saved Project to seal its hardware candidate.",
        )?;
        let project = Project::open(owner)?;
        let frozen = Snapshot::capture(&project, cancel)?;
        require_built(&project, &candidate.root, &frozen, candidate, cancel)?;
        let receipt = Receipt::capture(
            &project,
            &frozen,
            candidate.bundle.files()[0],
            candidate.raspbian_packages.as_ref(),
        )?;
        let bytes = receipt.bytes()?;
        Ok(Self {
            frozen,
            receipt: bytes,
            raspbian_packages: receipt.raspbian_packages,
        })
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.receipt
    }

    pub(crate) fn tracks_output(&self, output: &Path) -> bool {
        self.frozen.tracks_output(output)
    }

    pub(crate) fn require_current(&self, cancel: &AtomicBool) -> Result<(), String> {
        self.frozen.require_current(cancel)?;
        if let Some(selection) = &self.raspbian_packages {
            selection.require_saved(self.frozen.project_directory()?)?;
        }
        Ok(())
    }
}

pub(super) fn require_built(
    project: &Project,
    root: &ResolvedRoot,
    frozen: &Snapshot,
    candidate: &Candidate,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if candidate.root.entry != project.require_system()? {
        return Err("Choose the candidate built from this saved System.".into());
    }
    candidate.require_current(cancel)?;
    hardware::require_candidate_target(root, candidate.bundle.manifest())?;
    require_built_files(&candidate.root, &candidate.assets, frozen)?;
    candidate.inputs.require_frozen(
        |path| frozen.bytes_for(path),
        Some(&candidate.generated_application),
    )
}

pub(super) fn target_name(target: Target) -> &'static str {
    match target {
        Target::JetsonOrinNano => "Jetson Orin Nano",
        Target::RaspberryPi2B => "Raspberry Pi 2B",
    }
}

pub(super) fn target_slug(target: Target) -> &'static str {
    match target {
        Target::JetsonOrinNano => "jetson-orin-nano",
        Target::RaspberryPi2B => "raspberry-pi-2b",
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, io::Read as _};

    use phoxal::model::identity::DefinitionUid;
    use phoxal_host::{Request, candidate::ResourceRequirements};

    use super::*;

    #[test]
    fn raspberry_pi_release_carries_the_sealed_package_lock() {
        let temporary = tempfile::tempdir().unwrap();
        let owner = temporary.path().canonicalize().unwrap();
        fs::write(owner.join("project.xml"), r#"<project schema="1" uid="uid://xumotjjoirhz3nu4ecsw55vrs4" name="Pi candidate" entry="system.xml"><definition path="system.xml"/><definition path="component.xml"/></project>"#).unwrap();
        fs::write(owner.join("system.xml"), r#"<system schema="1" uid="uid://5kxlp5nn345u4vx2izkwd6wbve"><include id="computer" label="Computer" ownership="owned" path="component.xml"/><primary child="computer"/><host component="computer" computing="cpu"/></system>"#).unwrap();
        fs::write(owner.join("component.xml"), r#"<component schema="1" uid="uid://jbeeqscijbeeqscijbeeqscija"><solid id="housing" geometry="box" size="0.2 0.2 0.2"/><computing id="cpu" label="Raspberry Pi" body="housing" profile="phoxal.virtual.v1" os="linux" arch="armv7" environment="raspbian-trixie" rust_target="armv7-unknown-linux-gnueabihf"/></component>"#).unwrap();
        let selection = Selection::new(
            "1".repeat(64),
            format!("libusb-1.0-0-dev\tarmhf\t2:1.0.28-1\t{}\n", "a".repeat(64)).as_bytes(),
        )
        .unwrap();
        let path = owner.join(selection.relative_path());
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, selection.contents()).unwrap();
        let project = Project::open(&owner).unwrap();
        let cancel = AtomicBool::new(false);
        let frozen = Snapshot::capture(&project, &cancel).unwrap();
        let mut application = [0; 52];
        application[..7].copy_from_slice(b"\x7fELF\x01\x01\x01");
        application[16] = 2;
        application[18] = 40;
        application[20] = 1;
        application[36..40].copy_from_slice(&0x0500_0400_u32.to_le_bytes());
        application[40] = 52;
        let lock = b"version = 4\n";
        let manifest = Manifest::capture(
            &DefinitionUid::new("uid://5kxlp5nn345u4vx2izkwd6wbve").unwrap(),
            [0x23; 32],
            &Request::new(Target::RaspberryPi2B, ["libusb-1.0-0"]).unwrap(),
            ResourceRequirements {
                gpio: phoxal_host::gpio_review::Request {
                    schema: 1,
                    target: super::super::import::PI_TARGET.into(),
                    host: "computer/cpu".into(),
                    requirements: Vec::new(),
                },
                serial: None,
                usb: None,
            },
            &application,
            lock,
        )
        .unwrap()
        .to_json()
        .unwrap();
        let directory = owner.join("candidate");
        fs::create_dir(&directory).unwrap();
        fs::write(directory.join("hardware.json"), &manifest).unwrap();
        fs::write(directory.join("application"), application).unwrap();
        fs::write(directory.join("Cargo.lock"), lock).unwrap();
        let receipt = Receipt::capture(&project, &frozen, &manifest, Some(&selection)).unwrap();
        fs::write(directory.join(RECEIPT), receipt.bytes().unwrap()).unwrap();

        let output = owner.join("release.zip");
        let export = || {
            super::super::export_selected(
                &project,
                "Pi candidate",
                super::super::SelectedArtifacts {
                    builds: &[],
                    tested: &[],
                    hardware: std::slice::from_ref(&directory),
                },
                &[],
                &output,
                &cancel,
            )
        };
        export().unwrap();
        let original_zip = fs::read(&output).unwrap();
        let retry = owner.join("retry.zip");
        let candidate = super::super::Candidate::ImportedHardware(std::sync::Arc::new(
            super::super::import::ImportedHardware::read(&directory, &cancel).unwrap(),
        ));
        let attempt = |progress: &dyn Fn(super::super::ExportStage)| {
            super::super::export(
                &project,
                "Pi candidate",
                std::slice::from_ref(&candidate),
                &[],
                &retry,
                super::super::ExportContext {
                    reviewed_source: None,
                    cancel: &cancel,
                    progress,
                },
            )
        };
        assert!(
            attempt(&|stage| {
                if stage == super::super::ExportStage::VerifyInputs {
                    cancel.store(true, std::sync::atomic::Ordering::Release);
                }
            })
            .unwrap_err()
            .to_lowercase()
            .contains("cancel")
        );
        assert!(!retry.exists());
        assert_eq!(fs::read(&output).unwrap(), original_zip);
        cancel.store(false, std::sync::atomic::Ordering::Release);
        attempt(&|_| {}).unwrap();
        assert!(retry.is_file());
        let mut archive = zip::ZipArchive::new(fs::File::open(&output).unwrap()).unwrap();
        let manifest: serde_json::Value =
            serde_json::from_reader(archive.by_name("release.json").unwrap()).unwrap();
        let recorded = manifest["artifacts"][0]["raspbian_packages"]
            .as_str()
            .unwrap();
        assert_eq!(
            Path::new(recorded),
            Path::new("project").join(selection.relative_path())
        );
        let mut bytes = Vec::new();
        archive
            .by_name(recorded)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        assert_eq!(bytes, selection.contents());
        drop(archive);
        let extracted = owner.join("extracted");
        zip::ZipArchive::new(fs::File::open(&output).unwrap())
            .unwrap()
            .extract(&extracted)
            .unwrap();
        let verify = || super::super::verify::extracted(&extracted.join("release.json"), &cancel);
        assert!(verify().is_ok());
        fs::write(extracted.join(recorded), b"changed").unwrap();
        assert!(verify().err().unwrap().contains(recorded));
        fs::remove_file(&output).unwrap();
        fs::write(path, b"changed").unwrap();
        assert!(export().unwrap_err().contains("package selection changed"));
        assert!(!output.exists());
    }

    #[test]
    fn hardware_release_rejects_changes_to_the_manifest_application_and_saved_source() {
        let temporary = tempfile::tempdir().unwrap();
        let owner = temporary.path().canonicalize().unwrap();
        fs::write(owner.join("project.xml"), r#"<project schema="1" uid="uid://xumotjjoirhz3nu4ecsw55vrs4" name="Sealed hardware" entry="system.xml"><definition path="system.xml"/><definition path="component.xml"/></project>"#).unwrap();
        let system = owner.join("system.xml");
        let system_source = r#"<system schema="1" uid="uid://5kxlp5nn345u4vx2izkwd6wbve"><include id="computer" label="Computer" ownership="owned" path="component.xml"/><primary child="computer"/><host component="computer" computing="cpu"/></system>"#;
        fs::write(&system, system_source).unwrap();
        fs::write(owner.join("component.xml"), r#"<component schema="1" uid="uid://jbeeqscijbeeqscijbeeqscija"><solid id="housing" geometry="box" size="0.2 0.2 0.2"/><computing id="cpu" label="Jetson" body="housing" profile="phoxal.virtual.v1" os="linux" arch="aarch64" environment="jetson-linux" rust_target="aarch64-unknown-linux-gnu"/></component>"#).unwrap();
        let project = Project::open(&owner).unwrap();
        let cancel = AtomicBool::new(false);
        let frozen = Snapshot::capture(&project, &cancel).unwrap();
        let mut application = vec![0; 64];
        application[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        application[16] = 2;
        application[18] = 183;
        application[20] = 1;
        application[52] = 64;
        let lock = b"version = 4\n";
        let manifest = Manifest::capture(
            &DefinitionUid::new("uid://5kxlp5nn345u4vx2izkwd6wbve").unwrap(),
            [0x23; 32],
            &Request::new(Target::JetsonOrinNano, ["libusb-1.0-0"]).unwrap(),
            ResourceRequirements {
                gpio: phoxal_host::gpio_review::Request {
                    schema: 1,
                    target: "aarch64-unknown-linux-gnu".into(),
                    host: "computer/cpu".into(),
                    requirements: Vec::new(),
                },
                serial: None,
                usb: None,
            },
            &application,
            lock,
        )
        .unwrap()
        .to_json()
        .unwrap();
        let receipt = Receipt::capture(&project, &frozen, &manifest, None)
            .unwrap()
            .bytes()
            .unwrap();
        let directory = owner.join("candidate");
        fs::create_dir(&directory).unwrap();
        fs::write(directory.join("hardware.json"), &manifest).unwrap();
        fs::write(directory.join("application"), &application).unwrap();
        fs::write(directory.join("Cargo.lock"), lock).unwrap();
        fs::write(directory.join(RECEIPT), &receipt).unwrap();
        let output = owner.join("release.zip");
        let export = || {
            super::super::export_selected(
                &project,
                "Sealed hardware",
                super::super::SelectedArtifacts {
                    builds: &[],
                    tested: &[],
                    hardware: std::slice::from_ref(&directory),
                },
                &[],
                &output,
                &cancel,
            )
        };
        export().unwrap();
        let mut archive = zip::ZipArchive::new(fs::File::open(&output).unwrap()).unwrap();
        for (name, expected) in [
            ("hardware.json", manifest.as_slice()),
            ("application", &application),
            ("Cargo.lock", lock),
            (RECEIPT, &receipt),
        ] {
            let mut captured = Vec::new();
            archive
                .by_name(&format!("artifacts/hardware/jetson-orin-nano/{name}"))
                .unwrap()
                .read_to_end(&mut captured)
                .unwrap();
            assert_eq!(captured, expected, "changed {name}");
        }
        assert!(
            archive
                .by_name("artifacts/hardware/jetson-orin-nano/hardware-test.json")
                .is_err()
        );
        drop(archive);
        fs::remove_file(&output).unwrap();
        {
            use super::super::{Candidate, ExportContext, ExportStage, export, import};
            use std::{
                cell::RefCell,
                sync::{Arc, atomic::Ordering},
            };

            let candidate = import::ImportedHardware::read(&directory, &cancel).unwrap();
            let stages = RefCell::new(Vec::new());
            let interrupted = AtomicBool::new(false);
            let result = export(
                &project,
                "Interrupted release",
                &[Candidate::ImportedHardware(Arc::new(candidate))],
                &[],
                &output,
                ExportContext {
                    reviewed_source: None,
                    cancel: &interrupted,
                    progress: &|stage| {
                        stages.borrow_mut().push(stage);
                        if stage == ExportStage::VerifyInputs {
                            interrupted.store(true, Ordering::Release);
                        }
                    },
                },
            );
            assert!(result.unwrap_err().contains("cancel"));
            assert_eq!(
                stages.into_inner(),
                [
                    ExportStage::CaptureSources,
                    ExportStage::CheckArtifacts,
                    ExportStage::WriteArchive,
                    ExportStage::VerifyInputs,
                ]
            );
            assert!(!output.exists());
            assert!(!fs::read_dir(&owner).unwrap().flatten().any(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".phoxal-release-")
            }));
        }
        let bundle = phoxal_host::candidate::Bundle::new(
            Manifest::from_json(&manifest).unwrap(),
            application.clone(),
            lock.to_vec(),
        )
        .unwrap();
        let mut report = serde_json::json!({
            "schema": 1,
            "test": "a".repeat(32),
            "candidate_sha256": "b".repeat(64),
            "stop_reason": "duration_elapsed",
            "execution": {
                "host": {
                    "environment": "emulated", "fingerprint": "c".repeat(64),
                    "architecture": "arm64", "os_id": "ubuntu", "os_version": "24.04",
                    "service_version": "0.1.0"
                },
                "binding_digests": {"gpio": "d".repeat(64)},
                "authorized_duration_ms": 1000, "authority": "supervised",
                "slots_initialized": 2, "completed_unix_seconds": 1_790_000_000,
                "boundaries": 50, "callbacks": 100
            }
        });
        fs::write(
            directory.join(TEST_REPORT),
            serde_json::to_vec(&report).unwrap(),
        )
        .unwrap();
        assert!(export().unwrap_err().contains("different candidate"));
        assert!(!output.exists());
        report["candidate_sha256"] = bundle.staged().id().into();
        let evidence = serde_json::to_vec(&report).unwrap();
        fs::write(directory.join(TEST_REPORT), &evidence).unwrap();
        export().unwrap();
        let mut archive = zip::ZipArchive::new(fs::File::open(&output).unwrap()).unwrap();
        let manifest_json: serde_json::Value =
            serde_json::from_reader(archive.by_name("release.json").unwrap()).unwrap();
        let report_path = manifest_json["artifacts"][0]["test_report"]
            .as_str()
            .unwrap();
        let mut captured = Vec::new();
        archive
            .by_name(report_path)
            .unwrap()
            .read_to_end(&mut captured)
            .unwrap();
        assert_eq!(captured, evidence);
        assert_eq!(
            manifest_json["files"][report_path]["sha256"],
            format!("{:x}", Sha256::digest(&evidence))
        );
        drop(archive);
        fs::remove_file(&output).unwrap();

        let mut reformatted = manifest.clone();
        reformatted.push(b'\n');
        fs::write(directory.join("hardware.json"), reformatted).unwrap();
        assert!(
            export()
                .unwrap_err()
                .contains("differs from the sealed candidate")
        );
        fs::write(directory.join("hardware.json"), &manifest).unwrap();
        fs::write(directory.join("application"), b"wrong binary").unwrap();
        assert!(export().unwrap_err().contains("differs from its manifest"));
        fs::write(directory.join("application"), application).unwrap();
        fs::write(system, format!("{system_source}\n")).unwrap();
        assert!(
            export()
                .unwrap_err()
                .contains("differs from the sealed hardware candidate")
        );
        assert!(!output.exists());
    }
}
