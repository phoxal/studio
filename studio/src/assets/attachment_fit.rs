//! Shared attachment measurements over applied source and prepared collision geometry.
use crate::{
    assembly::{Address, Constraint, Graph},
    assets::{self, Prepared, clearance::CONTACT_TOLERANCE_M},
    mechanics,
    source::{Kind, Pose},
};
use phoxal::model::identity::InstanceId;
use phoxal_geometry::contact::CollisionShape;
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

const PAIR_LIMIT: usize = 4096;

#[derive(Default, Serialize)]
pub(crate) struct Inspection {
    pub(crate) marks: Vec<Mark>,
    pub(crate) contacts: Vec<Contact>,
    pub(crate) gaps: usize,
    pub(crate) interference: usize,
    pub(crate) checked: usize,
    pub(crate) unavailable: Vec<Unavailable>,
    pub(crate) omitted: usize,
}

#[derive(Debug, Serialize)]
pub(crate) struct Pair {
    pub(crate) attachment: String,
    solids: [String; 2],
    parent_offset: Offset,
    attached_offset: Offset,
    pub(crate) label: String,
    #[serde(skip)]
    pub(crate) endpoint_names: [String; 2],
}

#[derive(Debug, Serialize)]
struct Offset {
    position_m: [f64; 3],
    rotation_xyzw: [f64; 4],
}

impl From<Pose> for Offset {
    fn from(pose: Pose) -> Self {
        Self {
            position_m: pose.position,
            rotation_xyzw: pose.rotation,
        }
    }
}

#[derive(Serialize)]
pub(crate) struct Mark {
    #[serde(flatten)]
    pub(crate) pair: Pair,
    #[serde(flatten)]
    pub(crate) metric: Metric,
    #[serde(rename = "witnesses_m")]
    pub(crate) points: [[f64; 3]; 2],
}

#[derive(Serialize)]
pub(crate) struct Contact {
    #[serde(flatten)]
    pub(crate) pair: Pair,
}

#[derive(Debug, Serialize)]
pub(crate) struct Unavailable {
    #[serde(flatten)]
    pub(crate) pair: Pair,
    pub(crate) reason: String,
}

struct Measurement {
    metric: Metric,
    points: [[f64; 3]; 2],
}

#[derive(Serialize)]
#[serde(tag = "metric", content = "value")]
pub(crate) enum Metric {
    #[serde(rename = "collider_gap_m")]
    ColliderGap(f64),
    #[serde(rename = "collider_interference_m")]
    ColliderInterference(f64),
}

impl Metric {
    pub(crate) fn is_gap(&self) -> bool {
        matches!(self, Self::ColliderGap(_))
    }

    fn compare(&self, other: &Self) -> std::cmp::Ordering {
        let metres = |metric: &Self| match *metric {
            Self::ColliderGap(value) | Self::ColliderInterference(value) => value,
        };
        metres(self).total_cmp(&metres(other))
    }
}

#[derive(Serialize)]
pub(crate) struct Report {
    source: PathBuf,
    frame: &'static str,
    contact_tolerance_m: f64,
    preparation_issues: Vec<String>,
    #[serde(flatten)]
    inspection: Inspection,
}

pub(crate) fn inspect_saved(
    source: &Path,
    target: Option<&str>,
    cancel: &AtomicBool,
) -> Result<Report, String> {
    let root = crate::resolution::resolve(source)?;
    root.require_valid()?;
    if root.root().kind() != Kind::System {
        return Err(
            "Attachment fit requires the System definition that owns the attachments.".into(),
        );
    }
    let graph = crate::assembly::Graph::build(&root);
    graph.require_valid()?;
    let selected_attachment = |constraint: &Constraint| {
        target.is_none_or(|target| constraint.address.to_string() == target)
    };
    let mut selected = pairs(&graph, &[], selected_attachment).peekable();
    if let Some(target) = target
        && selected.peek().is_none()
    {
        return Err(format!(
            "Unknown attachment {target:?}. Use its full occurrence path and ID."
        ));
    }
    let keys = selected
        .take(PAIR_LIMIT)
        .flat_map(|constraint| [&constraint.a, &constraint.b])
        .filter_map(|address| {
            let body = &graph.bodies[address];
            assets::key(&body.source, &body.solid.geometry)
        })
        .collect::<BTreeSet<_>>();
    let mut requests = assets::requests(&root);
    requests.retain(|key, _| keys.contains(key));
    let (prepared, preparation_issues) = assets::prepare(requests, cancel)?;
    let inspection = measure(&graph, &[], &prepared, selected_attachment, cancel)?;
    Ok(Report {
        source: root.entry,
        frame: "system",
        contact_tolerance_m: CONTACT_TOLERANCE_M,
        preparation_issues,
        inspection,
    })
}

fn pairs<'a>(
    graph: &'a Graph,
    scope: &'a [InstanceId],
    includes: impl Fn(&Constraint) -> bool + 'a,
) -> impl Iterator<Item = &'a Constraint> {
    graph.constraints.iter().filter(move |constraint| {
        constraint.joint.is_none()
            && constraint.address.scope.starts_with(scope)
            && includes(constraint)
    })
}

pub(crate) fn measure(
    graph: &Graph,
    scope: &[InstanceId],
    assets: &Prepared,
    includes: impl Fn(&Constraint) -> bool,
    cancel: &AtomicBool,
) -> Result<Inspection, String> {
    let mut result = Inspection::default();
    let mut shapes = BTreeMap::<&Address, Result<CollisionShape, String>>::new();
    let world = mechanics::rigid(graph.placements.get(scope).copied().unwrap_or_default());
    let to_scope = mechanics::source(world.inverse());
    for constraint in pairs(graph, scope, includes) {
        if cancel.load(Ordering::Acquire) {
            return Err("Attachment inspection cancelled".into());
        }
        if result.checked >= PAIR_LIMIT {
            result.omitted += 1;
            continue;
        }
        result.checked += 1;
        let [a, b] = [&constraint.a, &constraint.b];
        let endpoint_names = [a, b].map(|address| graph.names[address].clone());
        let address = &constraint.address;
        let attachment = graph
            .assembly(&address.scope)
            .and_then(|owner| {
                owner
                    .integration
                    .attachments
                    .iter()
                    .find(|attachment| attachment.id == address.object)
            })
            .ok_or_else(|| format!("Attachment {address} has no authored offsets."))?;
        let pair = Pair {
            attachment: address.to_string(),
            solids: [a.to_string(), b.to_string()],
            parent_offset: attachment.frame_a.into(),
            attached_offset: attachment.frame_b.into(),
            label: format!("{} and {}", endpoint_names[0], endpoint_names[1]),
            endpoint_names,
        };
        let bodies = [&graph.bodies[a], &graph.bodies[b]];
        let prepared = bodies.map(|body| {
            assets::key(&body.source, &body.solid.geometry)
                .and_then(|key| assets.get(&key))
                .map(AsRef::as_ref)
        });
        for ((address, body), asset) in [a, b].into_iter().zip(bodies).zip(prepared) {
            shapes
                .entry(address)
                .or_insert_with(|| CollisionShape::new(body, asset));
        }
        let fit = match (&shapes[a], &shapes[b]) {
            (Ok(a), Ok(b)) => a.separation(b).map(|distance| {
                let metric = if distance.metres > 0. {
                    Metric::ColliderGap(distance.metres)
                } else {
                    Metric::ColliderInterference(-distance.metres)
                };
                (distance.metres.abs() > CONTACT_TOLERANCE_M).then_some(Measurement {
                    metric,
                    points: distance.points,
                })
            }),
            (Err(error), _) | (_, Err(error)) => Err(error.clone()),
        };
        match fit {
            Ok(Some(Measurement { metric, points })) => {
                if metric.is_gap() {
                    result.gaps += 1;
                } else {
                    result.interference += 1;
                }
                result.marks.push(Mark {
                    pair,
                    metric,
                    points: points.map(|point| mechanics::point(to_scope, point)),
                });
            }
            Ok(None) => result.contacts.push(Contact { pair }),
            Err(reason) => result.unavailable.push(Unavailable { pair, reason }),
        }
    }
    if cancel.load(Ordering::Acquire) {
        return Err("Attachment inspection cancelled".into());
    }
    result.marks.sort_by(|a, b| b.metric.compare(&a.metric));
    Ok(result)
}
