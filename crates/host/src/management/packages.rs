//! Check the Host's installed packages against an exact, staged hardware build.

use std::{net::SocketAddr, path::Path, time::Duration};

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::{
    REPORT_LIMIT, Report,
    candidate::{Bundle, PackageInspection},
};

use super::{SCHEMA, request_bytes, require_runtime, wire_error, with_session};

pub(super) const CHECK_PACKAGES: &str = "phoxal/development-host/v1/check-packages";
pub(super) const PACKAGE_REPLY_LIMIT: usize = REPORT_LIMIT + 4096;
const PACKAGE_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PackageRequest {
    pub schema: u32,
    pub candidate: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PackageReply<'a> {
    schema: u32,
    candidate: String,
    packages_match: bool,
    #[serde(borrow)]
    packages: &'a RawValue,
}

/// Inspect the installed Linux packages for a previously staged export.
pub async fn check_packages(
    state: &Path,
    address: SocketAddr,
    export: &Path,
) -> Result<PackageInspection, String> {
    require_runtime()?;
    let path = export.to_owned();
    let bundle = tokio::task::spawn_blocking(move || Bundle::from_directory(&path))
        .await
        .map_err(wire_error)??;
    check_bundle(state, address, &bundle).await
}

pub async fn check_bundle(
    state: &Path,
    address: SocketAddr,
    bundle: &Bundle,
) -> Result<PackageInspection, String> {
    let candidate = bundle.staged().candidate;
    let request = bundle.package_request()?;
    let data = serde_json::to_vec(&PackageRequest {
        schema: SCHEMA,
        candidate: candidate.clone(),
    })
    .map_err(wire_error)?;
    let reply = with_session(state, address, PACKAGE_TIMEOUT, async |session, _| {
        request_bytes(
            session,
            CHECK_PACKAGES,
            data,
            PACKAGE_TIMEOUT,
            PACKAGE_REPLY_LIMIT,
        )
        .await
    })
    .await?;
    let result: PackageReply<'_> = serde_json::from_slice(&reply).map_err(wire_error)?;
    if result.schema != SCHEMA || result.candidate != candidate {
        return Err(
            "The package inspection does not match the selected hardware candidate.".into(),
        );
    }
    let report = Report::from_json(&request, result.packages.get().as_bytes())?;
    if result.packages_match != report.compatible_packages() {
        return Err("The package inspection returned inconsistent readiness.".into());
    }
    Ok(PackageInspection::new(candidate, report))
}
