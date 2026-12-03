//! Portable execution evidence, with the Host's physical bindings kept local.

use serde::{Deserialize, Serialize};

use super::{
    Execution, HardwareState, HardwareStatus, StopReason, valid_duration, valid_identifier,
};
use crate::management::HostEnvironment;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TestReport {
    schema: u32,
    pub test: String,
    pub candidate_sha256: String,
    pub stop_reason: StopReason,
    pub execution: Execution,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReportHost {
    pub environment: HostEnvironment,
    fingerprint: String,
    architecture: String,
    os_id: Option<String>,
    os_version: Option<String>,
    service_version: String,
}

#[cfg(target_os = "linux")]
impl ReportHost {
    pub(in crate::management) fn capture(
        fingerprint: &str,
        architecture: &str,
        os: &crate::inventory::OperatingSystem,
        environment: HostEnvironment,
    ) -> Self {
        Self {
            environment,
            fingerprint: fingerprint.into(),
            architecture: architecture.into(),
            os_id: os.id.clone(),
            os_version: os.version_id.clone(),
            service_version: env!("CARGO_PKG_VERSION").into(),
        }
    }
}

impl TestReport {
    /// Capture the released execution reported by the authenticated Development Host.
    pub fn capture(status: &HardwareStatus, test: &str) -> Result<Self, String> {
        let run = status
            .run
            .as_ref()
            .filter(|run| run.id == test && status.can_control)
            .ok_or("This workstation has no matching hardware test on the Development Host.")?;
        let HardwareState::Stopped {
            reason,
            execution: Some(execution),
        } = &run.state
        else {
            return Err("The Host has no confirmed execution report for this test.".into());
        };
        let report = Self {
            schema: 1,
            test: run.id.clone(),
            candidate_sha256: run.candidate.clone(),
            stop_reason: *reason,
            execution: execution.as_ref().clone(),
        };
        report.require_candidate(&run.candidate)?;
        Ok(report)
    }

    pub fn require_candidate(&self, candidate: &str) -> Result<(), String> {
        let host = &self.execution.host;
        if self.schema != 1
            || !valid_identifier(&self.test, 32)
            || !valid_identifier(&self.candidate_sha256, 64)
            || !valid_identifier(&host.fingerprint, 64)
            || !short_label(&host.architecture)
            || !short_label(&host.service_version)
            || host.os_id.as_deref().is_some_and(|id| !short_label(id))
            || host
                .os_version
                .as_deref()
                .is_some_and(|version| !short_label(version))
            || !self.execution.binding_digests.valid()
            || !valid_duration(self.execution.authorized_duration_ms)
            || self.execution.completed_unix_seconds <= 0
            || self.stop_reason == StopReason::PreparationExpired
        {
            return Err("Invalid hardware test report.".into());
        }
        if self.candidate_sha256 != candidate {
            return Err("The hardware test report is for a different candidate.".into());
        }
        Ok(())
    }
}

fn short_label(value: &str) -> bool {
    !value.is_empty() && value.len() <= 128 && !value.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_require_a_matching_owned_test_with_confirmed_execution() {
        let test = "a".repeat(32);
        let candidate = "b".repeat(64);
        let mut status: HardwareStatus = serde_json::from_value(serde_json::json!({
            "schema": 1,
            "run": {
                "id": test, "candidate": candidate,
                "state": {
                    "phase": "stopped", "reason": "duration_elapsed",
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
                }
            },
            "can_control": true
        }))
        .unwrap();
        let report = TestReport::capture(&status, &test).unwrap();
        assert_eq!(report.execution.host.environment, HostEnvironment::Emulated);
        assert_eq!(report.stop_reason, StopReason::DurationElapsed);
        report.require_candidate(&candidate).unwrap();
        assert!(report.require_candidate(&"e".repeat(64)).is_err());
        assert!(TestReport::capture(&status, &"e".repeat(32)).is_err());

        status.can_control = false;
        assert!(TestReport::capture(&status, &test).is_err());
        status.can_control = true;
        status.run.as_mut().unwrap().state = HardwareState::Stopped {
            reason: StopReason::Requested,
            execution: None,
        };
        assert!(TestReport::capture(&status, &test).is_err());
    }
}
