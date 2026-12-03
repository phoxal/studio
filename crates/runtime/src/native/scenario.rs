//! The isolated Scenario executable uses the existing bounded native control channel.
use super::{Error, Host};
use phoxal::scenario::{self, Reply, Request};
use std::time::Duration;

impl Host {
    /// Check one Scenario callback and retire the process if its boundary is violated.
    pub fn call_scenario(
        &mut self,
        request: &Request,
        timeout: Duration,
    ) -> Result<Reply, crate::Error> {
        let result = (|| {
            let bytes = scenario::encode_request(request).map_err(|_| crate::Error::Bounds)?;
            let reply = self
                .exchange(&bytes, timeout)
                .map_err(|error| match error {
                    Error::Retired => crate::Error::Retired,
                    Error::InvalidRequest => crate::Error::Bounds,
                    error => crate::Error::Trap(error.to_string()),
                })?;
            crate::scenario::checked_reply(&reply, request)
        })();
        if result.is_err() {
            self.retire();
        }
        result
    }
}
