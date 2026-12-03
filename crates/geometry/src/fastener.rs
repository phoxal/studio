//! Fit rules for exact cylindrical walls measured by the native STEP worker.
use std::{
    collections::{BTreeMap, BTreeSet},
    f64::consts::TAU,
};

pub const MAX_PARTS: usize = 8;
pub const MAX_REPORT_BYTES: usize = 2 * 1024 * 1024;
const MAX_FACES: usize = 12_000;
const MAX_CYLINDRICAL_FACES: usize = 128;
const MAX_MEMBERS: usize = 32;
type Vector = [f64; 3];
type Member = (usize, usize);
const AXIS_TOLERANCE_MM: f64 = 0.015;
const END_TOLERANCE_MM: f64 = 0.02;
const MAX_INTERFERENCE_MM3: f64 = 0.001;
const ANGULAR_TOLERANCE: f64 = 1e-5;

fn sub(a: Vector, b: Vector) -> Vector {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: Vector, b: Vector) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}
fn cross(a: Vector, b: Vector) -> Vector {
    std::array::from_fn(|i| a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3])
}
fn norm(v: Vector) -> f64 {
    dot(v, v).sqrt()
}

#[derive(Clone, Copy, PartialEq)]
enum Surface {
    Bore,
    Outer,
}

#[derive(Clone, Copy)]
struct Cylinder {
    solid: usize,
    surface: Surface,
    radius: f64,
    span: f64,
    start: Vector,
    end: Vector,
    radial: Vector,
    tangent: Vector,
}

impl Cylinder {
    fn axis(self) -> Vector {
        let axis = sub(self.end, self.start);
        let length = norm(axis);
        axis.map(|value| value / length)
    }

    fn length(self) -> f64 {
        norm(sub(self.end, self.start))
    }

    fn interval(self, other: Self) -> [f64; 2] {
        let axis = self.axis();
        let a = dot(sub(other.start, self.start), axis);
        let b = dot(sub(other.end, self.start), axis);
        [a.min(b), a.max(b)]
    }

    fn coaxial(self, other: Self) -> bool {
        let axis = self.axis();
        norm(cross(axis, other.axis())) <= ANGULAR_TOLERANCE
            && [other.start, other.end]
                .into_iter()
                .all(|point| norm(cross(axis, sub(point, self.start))) <= AXIS_TOLERANCE_MM)
    }

    fn same_wall(self, other: Self) -> bool {
        let [low, high] = self.interval(other);
        self.solid == other.solid
            && self.surface == other.surface
            && (self.radius - other.radius).abs() <= 1e-5
            && low.abs() <= END_TOLERANCE_MM
            && (high - self.length()).abs() <= END_TOLERANCE_MM
            && self.coaxial(other)
    }

    fn engaged(self, bore: Self) -> bool {
        let [low, high] = self.interval(bore);
        let depth = high.min(self.length()) - low.max(0.);
        let clearance = bore.radius - self.radius;
        self.coaxial(bore)
            && (0. ..=0.25_f64.min(self.radius * 0.20)).contains(&clearance)
            && depth >= bore.length().min(self.length()).min(self.radius) * 0.75
    }

    fn headed_by(self, head: Self) -> bool {
        let [low, high] = self.interval(head);
        self.solid == head.solid
            && head.radius >= self.radius * 1.4
            && self.coaxial(head)
            && ((low - self.length()).abs() <= END_TOLERANCE_MM || high.abs() <= END_TOLERANCE_MM)
    }
}

/// STEP exporters can split one physical bore at seams or use opposite cylinder axes.
fn complete_walls(faces: &[Cylinder]) -> Vec<Cylinder> {
    let mut groups: Vec<Vec<Cylinder>> = Vec::new();
    for face in faces {
        match groups.iter_mut().find(|g| g[0].same_wall(*face)) {
            Some(group) => group.push(*face),
            None => groups.push(vec![*face]),
        }
    }
    groups
        .into_iter()
        .filter_map(|group| {
            let basis = group[0];
            let axis = basis.axis();
            let second = cross(axis, basis.radial);
            let mut segments = Vec::new();
            for face in group {
                let angle = dot(second, face.radial).atan2(dot(basis.radial, face.radial));
                let direction = dot(cross(face.radial, face.tangent), axis);
                let start = if direction >= 0. {
                    angle
                } else {
                    angle - face.span
                }
                .rem_euclid(TAU);
                let end = start + face.span;
                segments.push((start, end.min(TAU)));
                if end > TAU {
                    segments.push((0., end - TAU));
                }
            }
            segments.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut end: f64 = 0.;
            for (start, next) in segments {
                if start > end + ANGULAR_TOLERANCE {
                    return None;
                }
                end = end.max(next);
            }
            (end >= TAU - ANGULAR_TOLERANCE).then_some(basis)
        })
        .collect()
}

#[derive(Default)]
pub struct Inspection {
    kernel: String,
    parts: Vec<Vec<Cylinder>>,
    topology: Vec<(usize, usize)>,
    pairs: BTreeMap<(usize, usize), Separation>,
    members: BTreeMap<(Member, Member), Separation>,
}

#[derive(Clone, Copy)]
struct Separation {
    distance: f64,
    common_volume: f64,
}

impl Separation {
    fn parse(distance: &str, common_volume: &str) -> Result<Self, String> {
        let distance = number(distance)?;
        let common_volume = number(common_volume)?;
        if distance < 0. || common_volume < 0. {
            return Err("Invalid STEP separation".into());
        }
        Ok(Self {
            distance,
            common_volume,
        })
    }

    fn clears(self) -> bool {
        self.common_volume <= MAX_INTERFERENCE_MM3
    }

    fn seats(self) -> bool {
        self.clears() && self.distance <= END_TOLERANCE_MM
    }
}

impl Inspection {
    /// Parse a complete report for the STEP files in request order.
    pub fn parse(report_text: &str, parts: usize) -> Result<Self, String> {
        if !(1..=MAX_PARTS).contains(&parts) || report_text.len() > MAX_REPORT_BYTES {
            return Err("STEP inspection exceeds the report limit".into());
        }
        let mut report = Self {
            parts: vec![Vec::new(); parts],
            topology: vec![(0, 0); parts],
            ..Self::default()
        };
        for line in report_text.lines() {
            let fields = line.split_ascii_whitespace().collect::<Vec<_>>();
            match fields.as_slice() {
                ["step-fit-v2", version] if report.kernel.is_empty() => {
                    report.kernel = (*version).into();
                }
                ["part", id, solids, faces] => {
                    let topology = report
                        .topology
                        .get_mut(index(id)?)
                        .ok_or("Invalid part index")?;
                    let (solids, faces) = (index(solids)?, index(faces)?);
                    if *topology != (0, 0)
                        || solids == 0
                        || solids > MAX_MEMBERS
                        || solids > faces
                        || faces > MAX_FACES
                    {
                        return Err("Invalid STEP part topology".into());
                    }
                    *topology = (solids, faces);
                }
                ["pair", a, b, distance, volume] => {
                    let (a, b) = (index(a)?, index(b)?);
                    if a >= b
                        || b >= parts
                        || report
                            .pairs
                            .insert((a, b), Separation::parse(distance, volume)?)
                            .is_some()
                    {
                        return Err("Invalid STEP shape comparison".into());
                    }
                }
                ["member", a, a_solid, b, b_solid, distance, volume] => {
                    let a = (index(a)?, index(a_solid)?);
                    let b = (index(b)?, index(b_solid)?);
                    if a >= b
                        || b.0 >= parts
                        || a.1 >= MAX_MEMBERS
                        || b.1 >= MAX_MEMBERS
                        || report.members.len() >= MAX_MEMBERS * (MAX_MEMBERS - 1) / 2
                        || report
                            .members
                            .insert((a, b), Separation::parse(distance, volume)?)
                            .is_some()
                    {
                        return Err("Invalid STEP member comparison".into());
                    }
                }
                ["cylinder", id, solid, surface, radius, span, points @ ..]
                    if points.len() == 12 =>
                {
                    let vector = |i: usize| -> Result<Vector, String> {
                        Ok([
                            number(points[i])?,
                            number(points[i + 1])?,
                            number(points[i + 2])?,
                        ])
                    };
                    let cylinder = Cylinder {
                        solid: index(solid)?,
                        surface: match *surface {
                            "bore" => Surface::Bore,
                            "outer" => Surface::Outer,
                            _ => return Err("Invalid cylinder surface".into()),
                        },
                        radius: number(radius)?,
                        span: number(span)?,
                        start: vector(0)?,
                        end: vector(3)?,
                        radial: vector(6)?,
                        tangent: vector(9)?,
                    };
                    if !cylinder.length().is_finite()
                        || cylinder.length() <= 0.
                        || cylinder.radius <= 0.
                        || cylinder.span <= 0.
                        || cylinder.span > TAU + ANGULAR_TOLERANCE
                        || (norm(cylinder.radial) - 1.).abs() > ANGULAR_TOLERANCE
                        || (norm(cylinder.tangent) - 1.).abs() > ANGULAR_TOLERANCE
                        || dot(cylinder.radial, cylinder.axis()).abs() > ANGULAR_TOLERANCE
                        || dot(cylinder.tangent, cylinder.axis()).abs() > ANGULAR_TOLERANCE
                        || dot(cylinder.radial, cylinder.tangent).abs() > ANGULAR_TOLERANCE
                    {
                        return Err("Invalid cylinder dimensions".into());
                    }
                    let walls = report
                        .parts
                        .get_mut(index(id)?)
                        .ok_or("Invalid cylinder part index")?;
                    if walls.len() >= MAX_CYLINDRICAL_FACES {
                        return Err("STEP cylindrical face limit exceeded".into());
                    }
                    walls.push(cylinder);
                }
                _ => return Err(format!("Unexpected kernel record {line:?}")),
            }
        }
        let member_count: usize = report.topology.iter().map(|(solids, _)| solids).sum();
        if report.kernel.is_empty()
            || report.topology.iter().any(|(solids, _)| *solids == 0)
            || report.pairs.len() != parts * (parts - 1) / 2
            || member_count > MAX_MEMBERS
            || report.members.len()
                != member_count.saturating_mul(member_count.saturating_sub(1)) / 2
            || report
                .members
                .keys()
                .any(|&(a, b)| a.1 >= report.topology[a.0].0 || b.1 >= report.topology[b.0].0)
        {
            return Err("Incomplete STEP inspection".into());
        }
        for (part, &(solids, _)) in report.parts.iter_mut().zip(&report.topology) {
            if part.iter().any(|wall| wall.solid >= solids) {
                return Err("Invalid cylinder solid index".into());
            }
            *part = complete_walls(part);
        }
        Ok(report)
    }

    fn pair(&self, a: usize, b: usize) -> Result<Separation, String> {
        self.pairs
            .get(&(a.min(b), a.max(b)))
            .copied()
            .ok_or_else(|| "Missing shape comparison".into())
    }

    fn member(&self, a: Member, b: Member) -> Option<Separation> {
        self.members.get(&(a.min(b), a.max(b))).copied()
    }

    fn bores(&self, part: usize) -> impl Iterator<Item = Cylinder> + '_ {
        self.parts[part]
            .iter()
            .copied()
            .filter(|wall| wall.surface == Surface::Bore)
    }

    /// Count distinct seated screw locations with the head on the `head_side` part.
    /// Other STEP parts can provide screws, as can separate members inside either endpoint.
    pub fn seated_locations(
        &self,
        head_side: usize,
        tail_side: usize,
        screws: &[usize],
    ) -> Result<usize, String> {
        if head_side >= self.parts.len()
            || tail_side >= self.parts.len()
            || screws.iter().any(|&screw| screw >= self.parts.len())
        {
            return Err("Invalid STEP part index".into());
        }
        if !self.pair(head_side, tail_side)?.seats() {
            return Ok(0);
        }
        let mut fastened = BTreeSet::new();
        let screw_parts: BTreeSet<_> = screws
            .iter()
            .copied()
            .chain([head_side, tail_side])
            .collect();
        for part in screw_parts {
            if part != head_side
                && part != tail_side
                && !(self.pair(head_side, part)?.seats() && self.pair(tail_side, part)?.clears())
            {
                continue;
            }
            for solid in 0..self.topology[part].0 {
                let screw = (part, solid);
                let surfaces = self.parts[part]
                    .iter()
                    .copied()
                    .filter(|wall| wall.solid == solid && wall.surface == Surface::Outer);
                let mut matches =
                    self.bores(head_side)
                        .enumerate()
                        .filter_map(|(index, through)| {
                            let through_member = (head_side, through.solid);
                            if !self
                                .member(screw, through_member)
                                .is_some_and(Separation::seats)
                            {
                                return None;
                            }
                            let fits = surfaces.clone().any(|shaft| {
                                shaft.engaged(through)
                                    && surfaces.clone().any(|head| {
                                        shaft.headed_by(head)
                                            && self.bores(tail_side).any(|bore| {
                                                let tail_member = (tail_side, bore.solid);
                                                self.member(screw, tail_member)
                                                    .is_some_and(Separation::clears)
                                                    && self
                                                        .member(through_member, tail_member)
                                                        .is_some_and(Separation::seats)
                                                    && spans_both_bores(shaft, head, through, bore)
                                            })
                                    })
                            });
                            fits.then_some(index)
                        });
                if let (Some(index), None) = (matches.next(), matches.next()) {
                    fastened.insert(index);
                }
            }
        }
        Ok(fastened.len())
    }

    pub fn kernel(&self) -> &str {
        &self.kernel
    }

    pub fn topology(&self, part: usize) -> Option<(usize, usize)> {
        self.topology.get(part).copied()
    }

    pub fn bore_count(&self, part: usize) -> usize {
        self.parts.get(part).map_or(0, |walls| {
            walls
                .iter()
                .filter(|wall| wall.surface == Surface::Bore)
                .count()
        })
    }
}

fn spans_both_bores(shaft: Cylinder, head: Cylinder, through: Cylinder, tail: Cylinder) -> bool {
    let [low, high] = shaft.interval(through);
    let [head_low, head_high] = shaft.interval(head);
    let [tail_low, tail_high] = shaft.interval(tail);
    shaft.engaged(tail)
        && (((high - head_low).abs() <= END_TOLERANCE_MM && tail_high <= low + END_TOLERANCE_MM)
            || ((low - head_high).abs() <= END_TOLERANCE_MM && tail_low >= high - END_TOLERANCE_MM))
}

fn index(field: &str) -> Result<usize, String> {
    field
        .parse()
        .map_err(|_| "Invalid STEP record index".into())
}

fn number(field: &str) -> Result<f64, String> {
    let value = field
        .parse::<f64>()
        .map_err(|_| "Invalid STEP measurement")?;
    if !value.is_finite() {
        return Err("Nonfinite STEP measurement".into());
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_opposed_cylinder_seams_without_counting_duplicate_or_missing_coverage() {
        let half = Cylinder {
            solid: 0,
            surface: Surface::Bore,
            radius: 1.5,
            span: TAU / 2.,
            start: [0., 0., 0.],
            end: [0., 0., 5.],
            radial: [1., 0., 0.],
            tangent: [0., 1., 0.],
        };
        let opposite_axis = Cylinder {
            start: half.end,
            end: half.start,
            tangent: [0., -1., 0.],
            ..half
        };
        assert_eq!(complete_walls(&[half, opposite_axis]).len(), 1);
        assert!(complete_walls(&[half, half]).is_empty());
        assert!(
            complete_walls(&[
                half,
                Cylinder {
                    span: TAU / 2. - 0.05,
                    ..opposite_axis
                }
            ])
            .is_empty()
        );
        assert!(
            complete_walls(&[
                half,
                Cylinder {
                    solid: 1,
                    ..opposite_axis
                }
            ])
            .is_empty()
        );
    }
}
