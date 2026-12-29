//! Measure clearance between the same collision shapes used in simulation.

use super::measurement;
use crate::{
    assembly::{Address, Body, Graph},
    imported::Asset,
    mechanics,
    resolution::ResolvedRoot,
    source::Pose,
};
use phoxal_geometry::contact::CollisionShape;
use serde::{Deserialize, Serialize};
use std::sync::atomic::AtomicBool;

pub(super) const CONTACT_TOLERANCE_M: f64 = 1e-6;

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
        depth_m: f64,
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
    let graph = crate::assembly::Graph::build_for_exchange(root);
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
    let outcome = measure(bodies, assets, Pose::default(), cancel)?;
    Ok(Report {
        frame: measurement::Frame::Root,
        root: measurement::Revision::capture(root, &root.entry),
        solids: bodies.map(|body| Solid {
            address: body.address.to_string(),
            owner: measurement::Revision::capture(root, &body.source),
        }),
        contact_tolerance_m: CONTACT_TOLERANCE_M,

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
    cancel: &AtomicBool,
) -> Result<Outcome, String> {
    if cancel.load(std::sync::atomic::Ordering::Acquire) {
        return Err("Measurement cancelled.".into());
    }
    let shape = |body: &Body, asset| {
        CollisionShape::new(body, asset).map_err(|error| format!("{}: {error}", body.address))
    };
    let fit = shape(a, asset_a)?.separation(&shape(b, asset_b)?)?;
    let inverse = mechanics::source(mechanics::rigid(frame).inverse());
    let witnesses_m = fit.points.map(|p| mechanics::point(inverse, p));
    if fit.metres < -CONTACT_TOLERANCE_M {
        let [a, b] = witnesses_m;
        Ok(Outcome::Interference {
            depth_m: -fit.metres,
            centre_m: std::array::from_fn(|i| (a[i] + b[i]) * 0.5),
        })
    } else if fit.metres > CONTACT_TOLERANCE_M {
        Ok(Outcome::Separated {
            minimum_m: fit.metres,
            witnesses_m,
        })
    } else {
        Ok(Outcome::Contact { witnesses_m })
    }
}
