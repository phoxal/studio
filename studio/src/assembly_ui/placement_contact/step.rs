//! Exact STEP evidence for deliberate placement. All poses come from the staged graph.
use super::Bodies;
use crate::{
    assembly::{Address, Body, Graph},
    assets::{self, Prepared, step::PlacedPart},
    imported::Asset,
    model::GeometryFormat,
    preparation::Job,
    source::Geometry,
};
use bevy::math::{DMat3, DQuat, DVec3};
use phoxal_geometry::fastener::{Inspection, MAX_PARTS};

type Candidate = (Address, Address);
const TWO_FASTENERS: usize = 2;

struct Request {
    parts: Vec<PlacedPart>,
    addresses: Vec<Address>,
    pairs: Vec<(usize, usize)>,
}

impl Request {
    fn parent(&self, inspection: &Inspection) -> Result<Option<Candidate>, FitError> {
        let screws = (0..self.parts.len()).collect::<Vec<_>>();
        let mut candidate = None;
        let mut single = false;
        for &(parent, moving) in &self.pairs {
            let count = inspection
                .seated_locations(moving, parent, &screws)
                .and_then(|head| {
                    inspection
                        .seated_locations(parent, moving, &screws)
                        .map(|tail| head.max(tail))
                })
                .map_err(|_| FitError::Unavailable)?;
            if count >= TWO_FASTENERS {
                if candidate
                    .replace((
                        self.addresses[parent].clone(),
                        self.addresses[moving].clone(),
                    ))
                    .is_some()
                {
                    return Err(FitError::Ambiguous);
                }
            } else if count == 1 {
                single = true;
            }
        }
        if candidate.is_none() && single {
            return Err(FitError::SingleFastener);
        }
        Ok(candidate)
    }
}

pub(super) enum FitError {
    Ambiguous,
    SingleFastener,
    Unavailable,
}
impl FitError {
    pub(super) fn message(&self) -> &'static str {
        match self {
            Self::Ambiguous => {
                "STEP fasteners fit more than one body pair. Choose the attachment bodies."
            }
            Self::SingleFastener => {
                "One seated STEP fastener was found. Choose the attachment bodies."
            }
            Self::Unavailable => {
                "STEP fastener fit could not be verified. Choose the attachment bodies."
            }
        }
    }
}

pub(super) type Fit = Result<Option<Candidate>, FitError>;

struct Bounds {
    center: DVec3,
    half_extents: DVec3,
}

impl Bounds {
    fn new(body: &Body, asset: &Asset) -> Self {
        let lo = DVec3::from_array(asset.bounds.0);
        let hi = DVec3::from_array(asset.bounds.1);
        let rotation = DQuat::from_array(body.pose.rotation);
        let axes = DMat3::from_quat(rotation);
        let half = (hi - lo) * 0.5;
        Self {
            center: DVec3::from_array(body.pose.position) + rotation * ((lo + hi) * 0.5),
            half_extents: axes.x_axis.abs() * half.x
                + axes.y_axis.abs() * half.y
                + axes.z_axis.abs() * half.z,
        }
    }

    fn near(&self, other: &Self) -> bool {
        // Pad the tessellated bounds past their deflection. The native kernel decides fit.
        let limit = self.half_extents + other.half_extents + DVec3::splat(0.0001);
        (self.center - other.center).abs().cmple(limit).all()
    }
}

fn prepared<'a>(body: &Body, assets: &'a Prepared) -> Option<&'a Asset> {
    let key = assets::key(&body.source, &body.solid.geometry)?;
    assets
        .get(&key)
        .map(AsRef::as_ref)
        .filter(|asset| asset.source_format() == GeometryFormat::Step)
}

pub(super) fn start(
    bodies: &Bodies,
    graph: &Graph,
    assets: &Prepared,
) -> Result<Option<Job<Fit>>, FitError> {
    let mut nearby = Vec::new();
    let moving = bodies
        .moving
        .iter()
        .filter_map(|address| {
            let body = &graph.bodies[address];
            let asset = prepared(body, assets)?;
            Some(Bounds::new(body, asset))
        })
        .collect::<Vec<_>>();
    if moving.is_empty() {
        return Ok(None);
    }
    for (address, body) in &graph.bodies {
        if !address.scope.starts_with(&bodies.scope) {
            continue;
        }
        let step = match &body.solid.geometry {
            Geometry::Cad(_) => true,
            Geometry::Imported { asset, .. } => {
                GeometryFormat::from_path(std::path::Path::new(asset)) == Some(GeometryFormat::Step)
            }
            _ => false,
        };
        if !step {
            continue;
        }
        let asset = prepared(body, assets).ok_or(FitError::Unavailable)?;
        let bounds = Bounds::new(body, asset);
        if moving.iter().any(|placed| bounds.near(placed)) {
            nearby.push((address, body, asset, bounds));
            if nearby.len() > MAX_PARTS {
                return Err(FitError::Unavailable);
            }
        }
    }
    if nearby.len() < 2 {
        return Ok(None);
    }
    let mut pairs = Vec::new();
    for (child, (address, _, _, child_bounds)) in nearby.iter().enumerate() {
        if !bodies.moving.contains(*address) {
            continue;
        }
        for (parent, (address, _, _, parent_bounds)) in nearby.iter().enumerate() {
            if !bodies.moving.contains(*address) && child_bounds.near(parent_bounds) {
                pairs.push((parent, child));
            }
        }
    }
    if pairs.is_empty() {
        return Ok(None);
    }
    let request = Request {
        parts: nearby
            .iter()
            .map(|(_, body, asset, _)| {
                PlacedPart::new(asset.source.clone(), asset.settings, body.pose)
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| FitError::Unavailable)?,
        addresses: nearby
            .into_iter()
            .map(|(address, _, _, _)| address.clone())
            .collect(),
        pairs,
    };
    Ok(Some(Job::spawn(move |cancel| {
        Ok(assets::step::inspect(&request.parts, &cancel)
            .map_err(|_| FitError::Unavailable)
            .and_then(|report| request.parent(&report)))
    })))
}
