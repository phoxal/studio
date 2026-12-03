//! Shared attachment measurements over applied source and prepared collision geometry.
use crate::{
    assembly::{Address, Constraint, Graph},
    assets::{
        self, Prepared,
        clearance::{self, CONTACT_TOLERANCE_M, Outcome, VOLUME_TOLERANCE_MM3},
    },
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
    time::{Duration, Instant},
};

const PAIR_LIMIT: usize = 4096;
const CAD_INSPECTION_TIME: Duration = Duration::from_secs(8);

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
    pub(crate) method: Method,
}

#[derive(Debug, Serialize)]
pub(crate) struct Unavailable {
    #[serde(flatten)]
    pub(crate) pair: Pair,
    pub(crate) reason: String,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Method {
    Cad,
    Collider,
}

struct Measurement {
    metric: Metric,
    points: [[f64; 3]; 2],
}

#[derive(Serialize)]
#[serde(tag = "metric", content = "value")]
pub(crate) enum Metric {
    #[serde(rename = "cad_gap_m")]
    CadGap(f64),
    #[serde(rename = "cad_overlap_mm3")]
    CadOverlap(f64),
    #[serde(rename = "collider_gap_m")]
    ColliderGap(f64),
    #[serde(rename = "collider_interference_m")]
    ColliderInterference(f64),
}

impl Metric {
    pub(crate) fn is_gap(&self) -> bool {
        matches!(self, Self::CadGap(_) | Self::ColliderGap(_))
    }

    fn compare(&self, other: &Self) -> std::cmp::Ordering {
        let sort = |metric: &Self| match *metric {
            Self::CadOverlap(volume) => (true, volume),
            Self::CadGap(metres)
            | Self::ColliderGap(metres)
            | Self::ColliderInterference(metres) => (false, metres),
        };
        let (volume, size) = sort(self);
        let (other_volume, other_size) = sort(other);
        volume
            .cmp(&other_volume)
            .then_with(|| size.total_cmp(&other_size))
    }
}

#[derive(Serialize)]
pub(crate) struct Report {
    source: PathBuf,
    frame: &'static str,
    contact_tolerance_m: f64,
    cad_volume_tolerance_mm3: f64,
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
    let graph = super::mount_frames::graph(&root, cancel)?;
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
        cad_volume_tolerance_mm3: VOLUME_TOLERANCE_MM3,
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
    let started = Instant::now();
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
        let (method, fit) = if let [Some(first), Some(second)] = prepared
            && [first, second]
                .iter()
                .all(|asset| asset.source_format() == crate::model::GeometryFormat::Step)
        {
            let timeout = CAD_INSPECTION_TIME
                .saturating_sub(started.elapsed())
                .min(Duration::from_secs(3));
            (
                Method::Cad,
                cad_fit(bodies, [first, second], timeout, cancel),
            )
        } else {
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
            (Method::Collider, fit)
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
            Ok(None) => result.contacts.push(Contact { pair, method }),
            Err(reason) => result.unavailable.push(Unavailable { pair, reason }),
        }
    }
    if cancel.load(Ordering::Acquire) {
        return Err("Attachment inspection cancelled".into());
    }
    result.marks.sort_by(|a, b| b.metric.compare(&a.metric));
    Ok(result)
}

fn cad_fit(
    bodies: [&crate::assembly::Body; 2],
    assets: [&crate::imported::Asset; 2],
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Option<Measurement>, String> {
    match clearance::measure(bodies, assets.map(Some), Pose::default(), timeout, cancel)? {
        Outcome::Separated {
            minimum_m,
            witnesses_m,
        } => Ok(Some(Measurement {
            metric: Metric::CadGap(minimum_m),
            points: witnesses_m,
        })),
        Outcome::Interference {
            overlap_mm3,
            centre_m,
        } => Ok(Some(Measurement {
            metric: Metric::CadOverlap(overlap_mm3),
            points: [centre_m; 2],
        })),
        Outcome::Contact { .. } => Ok(None),
    }
}
