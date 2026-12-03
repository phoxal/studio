//! Minimum distance and shared volume of two exact placed Solids.

use super::{export::exact_part, measurement, step};
use crate::{
    assembly::{Address, Body, Graph},
    imported::Asset,
    mechanics,
    resolution::ResolvedRoot,
    source::Pose,
};
use serde::{Deserialize, Serialize};
use std::{sync::atomic::AtomicBool, time::Duration};

pub(super) const CONTACT_TOLERANCE_M: f64 = 1e-6;
pub(super) const VOLUME_TOLERANCE_MM3: f64 = 0.001;
pub(crate) const QUERY_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    pub(crate) solids: [String; 2],
}

#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct Report {
    frame: measurement::Frame,
    root: measurement::Revision,
    solids: [Solid; 2],
    contact_tolerance_m: f64,
    overlap_tolerance_mm3: f64,
    #[serde(flatten)]
    outcome: Outcome,
}

#[derive(Debug, Deserialize, Serialize)]
struct Solid {
    address: String,
    owner: measurement::Revision,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum Outcome {
    Separated {
        minimum_m: f64,
        witnesses_m: [[f64; 3]; 2],
    },
    Contact {
        witnesses_m: [[f64; 3]; 2],
    },
    Interference {
        overlap_mm3: f64,
        centre_m: [f64; 3],
    },
}

pub(crate) fn report(
    root: &ResolvedRoot,
    request: Request,
    cancel: &AtomicBool,
) -> Result<Report, String> {
    if !root.root().kind().is_assembly() {
        return Err("Clearance requires a Component or System definition.".into());
    }
    root.require_valid()?;
    let graph = super::mount_frames::exchange_graph(root, cancel)?;
    graph.require_valid()?;
    let [a, b] = request.solids;
    let bodies = [body(&graph, &a.parse()?)?, body(&graph, &b.parse()?)?];
    if bodies[0].address == bodies[1].address {
        return Err("Choose two distinct Solids.".into());
    }
    let (prepared, keys) = measurement::prepare_pair(root, bodies, cancel)?;
    let assets = keys.each_ref().map(|key| {
        key.as_ref()
            .and_then(|key| prepared.get(key))
            .map(AsRef::as_ref)
    });
    let outcome = measure(bodies, assets, Pose::default(), QUERY_TIMEOUT, cancel)?;
    Ok(Report {
        frame: measurement::Frame::Root,
        root: measurement::Revision::capture(root, &root.entry),
        solids: bodies.map(|body| Solid {
            address: body.address.to_string(),
            owner: measurement::Revision::capture(root, &body.source),
        }),
        contact_tolerance_m: CONTACT_TOLERANCE_M,
        overlap_tolerance_mm3: VOLUME_TOLERANCE_MM3,
        outcome,
    })
}

pub(super) fn body<'a>(graph: &'a Graph, address: &Address) -> Result<&'a Body, String> {
    graph
        .bodies
        .get(address)
        .ok_or_else(|| format!("Unknown Solid {address}. Use its occurrence path and Solid ID."))
}

pub(crate) fn measure(
    [a, b]: [&Body; 2],
    [asset_a, asset_b]: [Option<&Asset>; 2],
    frame: Pose,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Outcome, String> {
    if timeout.is_zero() {
        return Err("The inspection reached its CAD measurement time limit.".into());
    }
    let part = |body: &Body, asset| {
        exact_part(
            body.address.to_string(),
            &body.solid.geometry,
            asset,
            mechanics::relative(frame, body.pose),
        )
        .map_err(|error| format!("{}: {error}", body.address))
    };
    let fit = step::separation(&[part(a, asset_a)?, part(b, asset_b)?], timeout, cancel)?;
    Ok(if fit.overlap_mm3 > VOLUME_TOLERANCE_MM3 {
        Outcome::Interference {
            overlap_mm3: fit.overlap_mm3,
            centre_m: fit.overlap_centre_m,
        }
    } else if fit.gap_m > CONTACT_TOLERANCE_M {
        Outcome::Separated {
            minimum_m: fit.gap_m,
            witnesses_m: fit.witnesses_m,
        }
    } else {
        Outcome::Contact {
            witnesses_m: fit.witnesses_m,
        }
    })
}
