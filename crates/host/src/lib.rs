//! Inspect development Hosts and own scoped GPIO resources for local test execution.

#[allow(
    dead_code,
    reason = "the selector module also defines the guest provisioning header"
)]
#[path = "../../runtime/platform/linux-vm/apt.rs"]
mod apt;
pub mod candidate;
#[cfg(target_os = "linux")]
mod controller_observation;
#[cfg(unix)]
pub mod enrollment;
#[cfg(target_os = "linux")]
pub mod execution;
pub mod gpio_inventory;
pub mod gpio_review;
mod inventory;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(unix)]
pub mod management;
#[cfg(any(target_os = "linux", all(test, unix)))]
mod probe;
mod resource_names;
pub mod resources;
pub mod serial_inventory;
pub mod serial_review;
pub mod usb_bindings;
pub mod usb_inventory;
mod wire;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize, Serializer};

pub use inventory::{Inventory, OperatingSystem};
pub use wire::REPORT_LIMIT;

pub const REQUEST_LIMIT: usize = apt::REQUEST_LIMIT;
const SCHEMA: u32 = 1;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    #[serde(rename = "raspberry_pi_2b")]
    RaspberryPi2B,
    JetsonOrinNano,
}

impl Target {
    fn architecture(self) -> &'static str {
        match self {
            Self::RaspberryPi2B => "armhf",
            Self::JetsonOrinNano => "arm64",
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireRequest {
    schema: u32,
    target: Target,
    runtime_apt: Vec<String>,
}

#[derive(Debug)]
pub struct Request {
    target: Target,
    packages: BTreeMap<String, apt::Requirement>,
}

impl Request {
    pub fn from_json(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > REQUEST_LIMIT {
            return Err("Package inspection request exceeds 32 KiB.".into());
        }
        let input: WireRequest = serde_json::from_slice(bytes)
            .map_err(|error| format!("Invalid package inspection request: {error}"))?;
        if input.schema != SCHEMA {
            return Err(format!(
                "Unsupported package inspection schema {}.",
                input.schema
            ));
        }
        Self::new(input.target, input.runtime_apt)
    }

    pub fn new(
        target: Target,
        selectors: impl IntoIterator<Item = impl AsRef<str>>,
    ) -> Result<Self, String> {
        let mut packages = BTreeMap::new();
        for selector in selectors {
            if packages.len() == apt::MAX_PACKAGES {
                return Err("Too many runtime APT requirements.".into());
            }
            let selector = selector.as_ref();
            let requirement: apt::Requirement = selector
                .parse()
                .map_err(|error| format!("Invalid runtime APT selector {selector:?}: {error}"))?;
            let name = requirement.name.clone();
            if packages.insert(name.clone(), requirement).is_some() {
                return Err(format!("Duplicate runtime APT requirement for {name}."));
            }
        }
        let request = Self { target, packages };
        let wire = serde_json::to_vec(&request).map_err(|error| error.to_string())?;
        if wire.len() > REQUEST_LIMIT {
            return Err("Package inspection request exceeds 32 KiB.".into());
        }
        Ok(request)
    }
}

impl Serialize for Request {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        WireRequest {
            schema: SCHEMA,
            target: self.target,
            runtime_apt: self.packages.values().map(ToString::to_string).collect(),
        }
        .serialize(serializer)
    }
}

#[derive(Debug, Serialize)]
pub struct Report {
    schema: u32,
    target: Target,
    expected_dpkg_architecture: &'static str,
    #[serde(flatten)]
    pub observation: Observation,
}

impl Report {
    pub fn compatible_packages(&self) -> bool {
        matches!(
            &self.observation,
            Observation::Observed { host, packages } if host.architecture_matches
                && packages.iter().all(|package| package.status == PackageStatus::Installed)
        )
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Observation {
    Observed {
        host: Host,
        packages: Vec<PackageReport>,
    },
    Unavailable {
        error: String,
    },
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Host {
    pub os: OperatingSystem,
    pub dpkg_architecture: String,
    pub architecture_matches: bool,
}

#[derive(Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PackageReport {
    pub requirement: String,
    pub status: PackageStatus,
    pub installed: Vec<Installed>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PackageStatus {
    Installed,
    Missing,
    WrongVersion,
    WrongArchitecture,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Installed {
    pub version: String,
    pub architecture: String,
}

/// Compare declared runtime packages with a captured inventory. This checks neither
/// executable compatibility nor availability of peripheral resources.
pub fn evaluate(request: &Request, inventory: Inventory) -> Report {
    let expected = request.target.architecture();
    let host = Host {
        os: inventory.os,
        architecture_matches: inventory.architecture == expected,
        dpkg_architecture: inventory.architecture,
    };
    let packages = request
        .packages
        .values()
        .map(|requirement| {
            let installed = inventory
                .packages
                .get(&requirement.name)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let status = package_status(requirement, installed, expected);
            PackageReport {
                requirement: requirement.to_string(),
                status,
                installed: installed.to_vec(),
            }
        })
        .collect();
    Report {
        schema: SCHEMA,
        target: request.target,
        expected_dpkg_architecture: expected,
        observation: Observation::Observed { host, packages },
    }
}

fn package_status(
    requirement: &apt::Requirement,
    installed: &[Installed],
    expected: &str,
) -> PackageStatus {
    let mut compatible = installed
        .iter()
        .filter(|package| package.architecture == expected || package.architecture == "all")
        .peekable();
    if installed.is_empty() {
        PackageStatus::Missing
    } else if compatible.peek().is_none() {
        PackageStatus::WrongArchitecture
    } else if compatible.any(|package| {
        requirement
            .version
            .as_ref()
            .is_none_or(|version| version == &package.version)
    }) {
        PackageStatus::Installed
    } else {
        PackageStatus::WrongVersion
    }
}

/// Read package and operating-system facts from this process's local Linux Host.
/// This operation cannot install packages or acquire application or actuator authority.
pub fn inspect_local(request: &Request) -> Report {
    #[cfg(target_os = "linux")]
    let inventory = linux::capture(!request.packages.is_empty());
    #[cfg(not(target_os = "linux"))]
    let inventory = Err("Local package inspection is available on Linux development Hosts.".into());

    match inventory {
        Ok(inventory) => evaluate(request, inventory),
        Err(error) => Report {
            schema: SCHEMA,
            target: request.target,
            expected_dpkg_architecture: request.target.architecture(),
            observation: Observation::Unavailable { error },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_package_states_keep_target_and_installed_architecture_distinct() {
        let request = Request::from_json(br#"{
            "schema": 1,
            "target": "raspberry_pi_2b",
            "runtime_apt": ["libgpio=2:1.0-1", "libcamera=2.0", "libmotor", "readme", "missing", "removed", "damaged"]
        }"#).unwrap();
        let inventory = Inventory::from_probe(
            b"ID=raspbian\nVERSION_ID='13'\nVERSION_CODENAME=trixie\nPRETTY_NAME=\"Raspberry Pi OS \\\"Trixie\\\"\"\n",
            b"armhf\n",
            concat!(
                "libgpio\t2:1.0-1\tarmhf\tinstalled\tok\n",
                "libgpio\t2:1.1-1\tarm64\tinstalled\tok\n",
                "libcamera\t2.0\tarm64\tinstalled\tok\n",
                "libcamera\t2.1\tarmhf\tinstalled\tok\n",
                "libmotor\t1.0\tarm64\tinstalled\tok\n",
                "readme\t1.0\tall\tinstalled\tok\n",
                "removed\t\tarmhf\tconfig-files\tok\n",
                "damaged\t2.0\tarmhf\tinstalled\treinstreq\n",
            ).as_bytes(),
        ).unwrap();
        let report = evaluate(&request, inventory);
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["schema"], 1);
        assert_eq!(json["target"], "raspberry_pi_2b");
        assert_eq!(json["status"], "observed");
        assert_eq!(json["expected_dpkg_architecture"], "armhf");
        let Observation::Observed { host, packages } = report.observation else {
            panic!("missing observations");
        };
        assert!(host.architecture_matches);
        assert_eq!(
            host.os.pretty_name.as_deref(),
            Some("Raspberry Pi OS \"Trixie\"")
        );
        let statuses: BTreeMap<_, _> = packages
            .iter()
            .map(|item| (item.requirement.as_str(), item.status))
            .collect();
        assert_eq!(
            statuses,
            BTreeMap::from([
                ("damaged", PackageStatus::Missing),
                ("libcamera=2.0", PackageStatus::WrongVersion),
                ("libgpio=2:1.0-1", PackageStatus::Installed),
                ("libmotor", PackageStatus::WrongArchitecture),
                ("missing", PackageStatus::Missing),
                ("readme", PackageStatus::Installed),
                ("removed", PackageStatus::Missing),
            ])
        );
    }

    #[test]
    fn generated_request_fits_the_input_budget() {
        let packages = (0..apt::MAX_PACKAGES).map(|id| {
            let name = format!("pkg{id:03}{}", "x".repeat(122));
            format!("{name}={}", "1".repeat(128))
        });
        let error = Request::new(Target::RaspberryPi2B, packages).unwrap_err();
        assert!(error.contains("32 KiB"), "{error}");
    }

    #[test]
    fn malformed_requests_and_inventory_fail_explicitly() {
        for json in [
            &br#"{"schema": 2, "target": "raspberry_pi_2b", "runtime_apt": []}"#[..],
            br#"{"schema": 1, "target": "other", "runtime_apt": []}"#,
            br#"{"schema": 1, "target": "jetson_orin_nano", "runtime_apt": [], "root": "/tmp"}"#,
            br#"{"schema": 1, "target": "jetson_orin_nano", "runtime_apt": ["camera", "camera=2"]}"#,
            br#"{"schema": 1, "target": "jetson_orin_nano", "runtime_apt": ["--force=yes"]}"#,
        ] {
            assert!(Request::from_json(json).is_err(), "{json:?}");
        }
        assert!(Request::from_json(&vec![b' '; REQUEST_LIMIT + 1]).is_err());
        assert!(Inventory::from_probe(b"ID=\"missing quote\n", b"arm64\n", b"").is_err());
        assert!(Inventory::from_probe(b"ID=ubuntu\n", b"armhf\narm64\n", b"").is_err());
        assert!(
            Inventory::from_probe(b"ID=ubuntu\n", b"arm64\n", b"motor\t2.0\tarm64\tinstalled")
                .is_err()
        );
    }

    #[test]
    fn a_valid_package_result_does_not_hide_a_native_architecture_mismatch() {
        let request = Request::new(Target::JetsonOrinNano, ["documentation"]).unwrap();
        let inventory = Inventory::from_probe(
            b"ID=raspbian\n",
            b"armhf\n",
            b"documentation\t1.0\tall\tinstalled\tok\n",
        )
        .unwrap();
        let report = serde_json::to_value(evaluate(&request, inventory)).unwrap();
        assert_eq!(report["expected_dpkg_architecture"], "arm64");
        assert_eq!(report["host"]["architecture_matches"], false);
        assert_eq!(report["packages"][0]["status"], "installed");
    }
}
