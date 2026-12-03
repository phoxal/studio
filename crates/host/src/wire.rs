//! Bounded JSON for an inventory response tied to its originating request.

use serde::Deserialize;

use crate::{
    Host, Observation, PackageReport, REQUEST_LIMIT, Report, Request, SCHEMA, Target, inventory,
    package_status,
};

/// Size budget for the JSON report. This includes JSON overhead on the bounded probe output.
pub const REPORT_LIMIT: usize =
    2 * (inventory::PACKAGES_LIMIT + inventory::OS_LIMIT) + 2 * REQUEST_LIMIT;
const ERROR_LIMIT: usize = 4096;

#[derive(Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
enum WireReport {
    Observed {
        schema: u32,
        target: Target,
        expected_dpkg_architecture: String,
        host: Host,
        packages: Vec<PackageReport>,
    },
    Unavailable {
        schema: u32,
        target: Target,
        expected_dpkg_architecture: String,
        error: String,
    },
}

impl Report {
    /// Serialize the current report within the wire size budget.
    pub fn to_json(&self) -> Result<Vec<u8>, String> {
        let bytes = serde_json::to_vec(self).map_err(|error| error.to_string())?;
        require_report_size(&bytes)?;
        Ok(bytes)
    }

    /// Admit one complete report whose observations match the originating request.
    /// An unavailable report has no package observations and relies on the caller for correlation.
    pub fn from_json(request: &Request, bytes: &[u8]) -> Result<Self, String> {
        require_report_size(bytes)?;
        let wire: WireReport = serde_json::from_slice(bytes)
            .map_err(|error| format!("Invalid package inspection report: {error}"))?;
        let (schema, target, reported_architecture, observation) = match wire {
            WireReport::Observed {
                schema,
                target,
                expected_dpkg_architecture,
                host,
                packages,
            } => (
                schema,
                target,
                expected_dpkg_architecture,
                Observation::Observed { host, packages },
            ),
            WireReport::Unavailable {
                schema,
                target,
                expected_dpkg_architecture,
                error,
            } => (
                schema,
                target,
                expected_dpkg_architecture,
                Observation::Unavailable { error },
            ),
        };
        if schema != SCHEMA {
            return Err(format!(
                "Unsupported package inspection report schema {schema}."
            ));
        }
        let expected = request.target.architecture();
        if target != request.target || reported_architecture != expected {
            return Err("Package inspection report target does not match its request.".into());
        }
        match &observation {
            Observation::Observed { host, packages } => {
                validate_observation(request, host, packages)?
            }
            Observation::Unavailable { error } => {
                if error.trim().is_empty()
                    || error.len() > ERROR_LIMIT
                    || error.chars().any(char::is_control)
                {
                    return Err("Invalid package inspection failure message.".into());
                }
            }
        }
        Ok(Self {
            schema,
            target,
            expected_dpkg_architecture: expected,
            observation,
        })
    }
}

fn require_report_size(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() > REPORT_LIMIT {
        return Err("Package inspection report exceeds its byte limit.".into());
    }
    Ok(())
}

fn validate_observation(
    request: &Request,
    host: &Host,
    packages: &[PackageReport],
) -> Result<(), String> {
    let expected = request.target.architecture();
    if !inventory::valid_native_architecture(&host.dpkg_architecture)
        || host.architecture_matches != (host.dpkg_architecture == expected)
        || !host.os.valid_report()
    {
        return Err("Invalid Host observation in package inspection report.".into());
    }
    if packages.len() != request.packages.len() {
        return Err(
            "Package inspection report must describe every requested selector exactly once.".into(),
        );
    }
    for (package, requirement) in packages.iter().zip(request.packages.values()) {
        if package.requirement != requirement.to_string() {
            return Err("Package inspection report selectors do not match its request.".into());
        }
        let mut previous_architecture = None;
        for installed in &package.installed {
            if !inventory::valid_installed(
                &requirement.name,
                &installed.version,
                &installed.architecture,
            ) || previous_architecture
                .is_some_and(|previous| previous >= installed.architecture.as_str())
            {
                return Err(format!(
                    "Invalid installed evidence for {}.",
                    package.requirement
                ));
            }
            previous_architecture = Some(installed.architecture.as_str());
        }
        if package.status != package_status(requirement, &package.installed, expected) {
            return Err(format!(
                "Package status contradicts installed evidence for {}.",
                package.requirement
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::{Inventory, evaluate};

    #[test]
    fn observed_report_requires_exact_requested_package_evidence() {
        let request = Request::new(Target::RaspberryPi2B, ["missing", "libcamera=2.0"]).unwrap();
        let inventory = Inventory::from_probe(
            b"ID=raspbian\nPRETTY_NAME=\"Raspberry Pi OS\"\n",
            b"armhf\n",
            b"libcamera\t2.1\tarmhf\tinstalled\tok\nlibcamera\t2.0\tarm64\tinstalled\tok\n",
        )
        .unwrap();
        let bytes = evaluate(&request, inventory).to_json().unwrap();
        assert_eq!(
            Report::from_json(&request, &bytes)
                .unwrap()
                .to_json()
                .unwrap(),
            bytes
        );
        let different = Request::new(Target::RaspberryPi2B, ["missing", "libcamera=2.1"]).unwrap();
        assert!(Report::from_json(&different, &bytes).is_err());
        let other_target =
            Request::new(Target::JetsonOrinNano, ["missing", "libcamera=2.0"]).unwrap();
        assert!(Report::from_json(&other_target, &bytes).is_err());
        let observed: Value = serde_json::from_slice(&bytes).unwrap();
        for (field, value) in [
            ("/host/architecture_matches", json!(false)),
            ("/host/dpkg_architecture", json!("all")),
            ("/packages/0/status", json!("installed")),
            ("/packages/0/installed/0/version", json!("invalid")),
            ("/packages/0/installed/1/architecture", json!("arm64")),
            ("/packages/0/requirement", json!("missing")),
            ("/packages", json!([])),
        ] {
            let mut tampered = observed.clone();
            *tampered.pointer_mut(field).unwrap() = value;
            let bytes = serde_json::to_vec(&tampered).unwrap();
            assert!(Report::from_json(&request, &bytes).is_err(), "{field}");
        }
    }

    #[test]
    fn unavailable_report_preserves_strict_status_shape_and_bounds() {
        let request = Request::new(Target::JetsonOrinNano, ["libusb"]).unwrap();
        let unavailable = Report {
            schema: SCHEMA,
            target: request.target,
            expected_dpkg_architecture: request.target.architecture(),
            observation: Observation::Unavailable {
                error: "No OS inventory.".into(),
            },
        }
        .to_json()
        .unwrap();
        assert_eq!(
            Report::from_json(&request, &unavailable)
                .unwrap()
                .to_json()
                .unwrap(),
            unavailable
        );
        let mut with_packages: Value = serde_json::from_slice(&unavailable).unwrap();
        with_packages["packages"] = json!([]);
        assert!(Report::from_json(&request, &serde_json::to_vec(&with_packages).unwrap()).is_err());
        let duplicated = format!(
            "{{\"schema\":1,{}",
            std::str::from_utf8(&unavailable[1..]).unwrap()
        );
        assert!(Report::from_json(&request, duplicated.as_bytes()).is_err());
        assert!(Report::from_json(&request, &vec![b' '; REPORT_LIMIT + 1]).is_err());
    }
}
