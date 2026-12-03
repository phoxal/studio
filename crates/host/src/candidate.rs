//! Exact hardware candidate manifests and bounded artifact verification.

use phoxal::model::identity::DefinitionUid;
use phoxal_runtime::elf::{ApplicationTarget, MAX_APPLICATION_BYTES};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

#[cfg(unix)]
use crate::Report;
use crate::{Request, Target, gpio_review, serial_review};

mod bundle;
pub use bundle::Bundle;
#[cfg(target_os = "linux")]
mod store;
#[cfg(target_os = "linux")]
pub use store::{Capture, inspect_packages, open_staged, stage};
#[cfg(target_os = "linux")]
pub(crate) use store::{check_store, receive_file, stage_bundle};

const SCHEMA: u32 = 1;
#[cfg(unix)]
const MANIFEST: &str = "hardware.json";
const APPLICATION: &str = "application";
const CARGO_LOCK: &str = "Cargo.lock";
pub(crate) const MANIFEST_LIMIT: usize = 2 * gpio_review::INPUT_LIMIT;
pub(crate) const LOCK_LIMIT: usize = 8 * 1024 * 1024;

#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Staged {
    pub(crate) schema: u32,
    pub(crate) candidate: String,
    pub(crate) system_uid: String,
    pub(crate) source_revision: String,
    pub(crate) target: Target,
    pub(crate) logical_host: String,
    pub(crate) status: String,
}

impl Staged {
    pub fn id(&self) -> &str {
        &self.candidate
    }
}

#[cfg(unix)]
#[derive(Debug, Serialize)]
pub struct PackageInspection {
    schema: u32,
    candidate: String,
    pub packages_match: bool,
    pub packages: Report,
}

#[cfg(unix)]
impl PackageInspection {
    pub(crate) fn new(candidate: String, packages: Report) -> Self {
        Self {
            schema: SCHEMA,
            candidate,
            packages_match: packages.compatible_packages(),
            packages,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    HardwareApplication,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    schema: u32,
    kind: Kind,
    system_uid: String,
    source_revision: String,
    target: Target,
    runtime_apt: Vec<String>,
    gpio: gpio_review::Request,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    serial: Option<serial_review::Request>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    usb: Option<crate::usb_bindings::Request>,
    executable: File,
    cargo_lock: File,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct File {
    bytes: usize,
    sha256: String,
}

pub struct ResourceRequirements {
    pub gpio: gpio_review::Request,
    pub serial: Option<serial_review::Request>,
    pub usb: Option<crate::usb_bindings::Request>,
}

impl Manifest {
    pub fn capture(
        system_uid: &DefinitionUid,
        source_revision: [u8; 32],
        packages: &Request,
        resources: ResourceRequirements,
        application: &[u8],
        cargo_lock: &[u8],
    ) -> Result<Self, String> {
        let candidate = Self {
            schema: SCHEMA,
            kind: Kind::HardwareApplication,
            system_uid: system_uid.to_string(),
            source_revision: source_revision
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
            target: packages.target,
            runtime_apt: packages
                .packages
                .values()
                .map(ToString::to_string)
                .collect(),
            gpio: resources.gpio,
            serial: resources.serial,
            usb: resources.usb,
            executable: File {
                bytes: application.len(),
                sha256: sha256(application),
            },
            cargo_lock: File {
                bytes: cargo_lock.len(),
                sha256: sha256(cargo_lock),
            },
        };
        candidate.validate()?;
        candidate.verify(application, cargo_lock)?;
        Ok(candidate)
    }

    pub fn from_json(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MANIFEST_LIMIT {
            return Err("Hardware candidate manifest exceeds 1 MiB.".into());
        }
        let manifest: Self = serde_json::from_slice(bytes)
            .map_err(|error| format!("Invalid hardware candidate manifest: {error}"))?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn to_json(&self) -> Result<Vec<u8>, String> {
        self.validate()?;
        let bytes = serde_json::to_vec(self).map_err(|error| error.to_string())?;
        if bytes.len() > MANIFEST_LIMIT {
            return Err("Hardware candidate manifest exceeds 1 MiB.".into());
        }
        Ok(bytes)
    }

    pub fn package_request(&self) -> Result<Request, String> {
        Request::new(self.target, &self.runtime_apt)
    }

    pub fn target(&self) -> Target {
        self.target
    }

    pub fn system_uid(&self) -> &str {
        &self.system_uid
    }

    pub fn source_revision(&self) -> &str {
        &self.source_revision
    }

    pub fn gpio_requirements(&self) -> &gpio_review::Request {
        &self.gpio
    }

    pub fn serial_requirements(&self) -> Option<&serial_review::Request> {
        self.serial.as_ref()
    }

    pub fn usb_requirements(&self) -> Option<&crate::usb_bindings::Request> {
        self.usb.as_ref()
    }

    fn validate(&self) -> Result<(), String> {
        if self.schema != SCHEMA {
            return Err(format!(
                "Unsupported hardware candidate schema {}.",
                self.schema
            ));
        }
        DefinitionUid::new(self.system_uid.as_str())
            .map_err(|_| "Hardware candidate has an invalid System UID.")?;
        if !is_sha256(&self.source_revision) {
            return Err("Hardware candidate has an invalid source revision.".into());
        }
        self.package_request()?;
        self.gpio.validate()?;
        let rust_target = match self.target {
            Target::RaspberryPi2B => "armv7-unknown-linux-gnueabihf",
            Target::JetsonOrinNano => "aarch64-unknown-linux-gnu",
        };
        if self.gpio.target != rust_target {
            return Err("GPIO requirements target does not match the hardware artifact.".into());
        }
        if let Some(serial) = &self.serial {
            serial.validate()?;
            if serial.target != self.target || serial.host != self.gpio.host {
                return Err(
                    "Serial requirements target or Host does not match the hardware artifact."
                        .into(),
                );
            }
            let gpio = self
                .gpio
                .requirements
                .iter()
                .map(|item| (item.occurrence.as_slice(), item.requirement.as_str()))
                .collect::<std::collections::BTreeSet<_>>();
            if serial
                .buses
                .iter()
                .flat_map(|bus| &bus.requirements)
                .any(|item| gpio.contains(&(item.occurrence.as_slice(), item.requirement.as_str())))
            {
                return Err(
                    "A hardware requirement cannot be captured as both GPIO and serial.".into(),
                );
            }
        }
        if let Some(usb) = &self.usb {
            usb.validate()?;
            if usb.target != self.target || usb.host != self.gpio.host {
                return Err(
                    "USB requirements target or Host does not match the hardware artifact.".into(),
                );
            }
            for requirement in &usb.requirements {
                if self.gpio.requirements.iter().any(|item| {
                    item.occurrence == requirement.occurrence
                        && item.requirement == requirement.requirement
                }) || self
                    .serial
                    .iter()
                    .flat_map(|serial| &serial.buses)
                    .any(|bus| {
                        bus.interfaces
                            .iter()
                            .any(|port| port.origin == requirement.host_interface)
                            || bus.requirements.iter().any(|item| {
                                item.occurrence == requirement.occurrence
                                    && item.requirement == requirement.requirement
                            })
                    })
                {
                    return Err(
                        "A raw USB requirement or Host interface overlaps GPIO or serial.".into(),
                    );
                }
            }
        }
        self.executable
            .validate(APPLICATION, MAX_APPLICATION_BYTES)?;
        self.cargo_lock.validate(CARGO_LOCK, LOCK_LIMIT)?;
        Ok(())
    }

    /// Check exact bytes and the Linux ELF ABI before a candidate becomes visible in the store.
    pub fn verify(&self, application: &[u8], cargo_lock: &[u8]) -> Result<(), String> {
        self.executable.verify(APPLICATION, application)?;
        self.cargo_lock.verify(CARGO_LOCK, cargo_lock)?;
        let target = match self.target {
            Target::RaspberryPi2B => ApplicationTarget::ArmHardFloat,
            Target::JetsonOrinNano => ApplicationTarget::Aarch64,
        };
        target
            .validate_elf(application)
            .map_err(|error| error.to_string())
    }
}

impl File {
    fn validate(&self, name: &str, max: usize) -> Result<(), String> {
        if !(1..=max).contains(&self.bytes) || !is_sha256(&self.sha256) {
            return Err(format!(
                "Invalid size or SHA-256 for hardware candidate {name}."
            ));
        }
        Ok(())
    }

    fn verify(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() != self.bytes || sha256(bytes) != self.sha256 {
            return Err(format!(
                "Hardware candidate {name} differs from its manifest."
            ));
        }
        Ok(())
    }
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[cfg(test)]
pub(crate) mod tests {
    use serde_json::{Value, json};

    use super::*;

    pub(crate) const LOCK: &[u8] = b"version = 4\n";

    pub(crate) fn fixture() -> (Vec<u8>, Value) {
        let mut application = vec![0; 64];
        application[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        application[16] = 2;
        application[18] = 183;
        application[20] = 1;
        application[52] = 64;
        let manifest = json!({
            "schema": 1,
            "kind": "hardware_application",
            "system_uid": "uid://fivcukrkfivcukrkfivcukrkfi",
            "source_revision": "a".repeat(64),
            "target": "jetson_orin_nano",
            "runtime_apt": ["libgpio=1.0", "libusb-1.0-0"],
            "gpio": {
                "schema": 1,
                "target": "aarch64-unknown-linux-gnu",
                "host": "computer/cpu",
                "requirements": [{
                    "occurrence": ["indicator"],
                    "requirement": "output",
                    "interfaces": ["computer/gpio"]
                }]
            },
            "executable": {"bytes": application.len(), "sha256": sha256(&application)},
            "cargo_lock": {"bytes": LOCK.len(), "sha256": sha256(LOCK)}
        });
        (application, manifest)
    }

    #[test]
    fn exact_hardware_manifest_keeps_build_identity_and_both_resource_requests() {
        let (application, value) = fixture();
        let manifest = Manifest::from_json(&serde_json::to_vec_pretty(&value).unwrap()).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&manifest.to_json().unwrap()).unwrap(),
            value
        );
        assert_eq!(
            serde_json::to_value(manifest.package_request().unwrap()).unwrap()["runtime_apt"],
            value["runtime_apt"]
        );
        assert_eq!(
            manifest.gpio_requirements().requirements[0].occurrence,
            ["indicator"]
        );
        manifest.verify(&application, LOCK).unwrap();
        assert!(
            manifest
                .verify(&application, b"version = 5\n")
                .unwrap_err()
                .contains(CARGO_LOCK)
        );
    }

    #[test]
    fn serial_topology_is_content_addressed_and_must_match_the_candidate_host() {
        let (_, mut value) = fixture();
        let initial = Manifest::from_json(&serde_json::to_vec(&value).unwrap()).unwrap();
        value["serial"] = json!({
            "schema": 1,
            "target": "jetson_orin_nano",
            "host": "computer/cpu",
            "buses": [{
                "id": "computer/usb",
                "interfaces": [{"origin": "computer/usb", "kind": "usb"}],
                "requirements": [{
                    "occurrence": ["receiver"],
                    "requirement": "serial",
                    "component_interface": "receiver/bus"
                }]
            }]
        });
        let manifest = Manifest::from_json(&serde_json::to_vec(&value).unwrap()).unwrap();
        assert_ne!(
            sha256(&initial.to_json().unwrap()),
            sha256(&manifest.to_json().unwrap())
        );
        assert_eq!(
            manifest.serial_requirements().unwrap().buses[0].id,
            "computer/usb"
        );
        for (path, replacement) in [
            ("/serial/host", json!("other/cpu")),
            ("/serial/target", json!("raspberry_pi_2b")),
            (
                "/serial/buses/0/interfaces/0/origin",
                json!("computer/other"),
            ),
        ] {
            let mut invalid = value.clone();
            *invalid.pointer_mut(path).unwrap() = replacement;
            assert!(Manifest::from_json(&serde_json::to_vec(&invalid).unwrap()).is_err());
        }
        let requirement = value.pointer_mut("/serial/buses/0/requirements/0").unwrap();
        requirement["occurrence"] = json!(["indicator"]);
        requirement["requirement"] = json!("output");
        assert!(
            Manifest::from_json(&serde_json::to_vec(&value).unwrap())
                .unwrap_err()
                .contains("both GPIO and serial")
        );
    }

    #[test]
    fn rejects_simulation_receipts_mixed_targets_and_bounded_input_violations() {
        let (_, value) = fixture();
        for (field, invalid) in [
            ("/kind", json!("simulation")),
            ("/source_revision", json!("newer")),
            ("/schema", json!(2)),
            ("/gpio/target", json!("armv7-unknown-linux-gnueabihf")),
            ("/executable/bytes", json!(MAX_APPLICATION_BYTES + 1)),
            ("/cargo_lock/sha256", json!("a".repeat(63))),
            ("/runtime_apt", json!(["libgpio=1.0", "libgpio=2.0"])),
        ] {
            let mut changed = value.clone();
            *changed.pointer_mut(field).unwrap() = invalid;
            assert!(
                Manifest::from_json(&serde_json::to_vec(&changed).unwrap()).is_err(),
                "{field}"
            );
        }
        let mut changed = value;
        changed["compile_only"] = json!(true);
        assert!(Manifest::from_json(&serde_json::to_vec(&changed).unwrap()).is_err());
        assert!(Manifest::from_json(&vec![b' '; MANIFEST_LIMIT + 1]).is_err());
    }

    #[test]
    fn digest_agreement_cannot_admit_an_executable_for_the_wrong_architecture() {
        let (mut application, mut value) = fixture();
        application[18] = 62;
        value["executable"]["sha256"] = json!(sha256(&application));
        let manifest = Manifest::from_json(&serde_json::to_vec(&value).unwrap()).unwrap();
        assert!(
            manifest
                .verify(&application, LOCK)
                .unwrap_err()
                .contains("AArch64")
        );
    }
}
