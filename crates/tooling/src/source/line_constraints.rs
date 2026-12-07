//! Directed relationships between straight entities on one Sketch plane.
use super::{CadLength, CadProfile, ComponentSketch, SketchConstructionLine, SketchPathSegment};
use crate::model::identity::ObjectId;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SketchLineRelation {
    Parallel,
    Perpendicular,
    Equal,
}

impl SketchLineRelation {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "parallel" => Some(Self::Parallel),
            "perpendicular" => Some(Self::Perpendicular),
            "equal" => Some(Self::Equal),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Parallel => "parallel",
            Self::Perpendicular => "perpendicular",
            Self::Equal => "equal",
        }
    }

    fn oriented(self, [x, y]: [f64; 2]) -> [f64; 2] {
        if self == Self::Perpendicular {
            [-y, x]
        } else {
            [x, y]
        }
    }
}

/// A zero-based segment of an exterior, path or construction line.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SketchSegmentRef {
    pub owner: ObjectId,
    pub edge: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SketchLineConstraint {
    pub relation: SketchLineRelation,
    pub reference: SketchSegmentRef,
    pub driven: SketchSegmentRef,
    /// Orientation relative to the reference, chosen when creating an angular relationship.
    pub reversed: bool,
}

impl SketchLineConstraint {
    pub fn references(&self, owner: &ObjectId) -> bool {
        &self.reference.owner == owner || &self.driven.owner == owner
    }

    pub fn nearest_orientation(
        relation: SketchLineRelation,
        [reference_start, reference_end]: [[f64; 2]; 2],
        [driven_start, driven_end]: [[f64; 2]; 2],
    ) -> bool {
        let [x, y] = relation.oriented(subtract(reference_end, reference_start));
        let [dx, dy] = subtract(driven_end, driven_start);
        relation != SketchLineRelation::Equal && x * dx + y * dy < 0.
    }

    fn endpoint(
        &self,
        reference: [[f64; 2]; 2],
        driven: [[f64; 2]; 2],
        start: Point,
    ) -> Option<Point> {
        if !SketchConstructionLine::has_valid_length(reference[0], reference[1])
            || !SketchConstructionLine::has_valid_length(driven[0], driven[1])
        {
            return None;
        }
        let [rx, ry] = subtract(reference[1], reference[0]);
        let [dx, dy] = subtract(driven[1], driven[0]);
        let reference_length = rx.hypot(ry);
        let driven_length = dx.hypot(dy);
        let [x, y] = match self.relation {
            SketchLineRelation::Equal => {
                let ratio = reference_length / driven_length;
                [dx * ratio, dy * ratio]
            }
            relation => {
                let sign = if self.reversed { -1. } else { 1. };
                let scale = sign * driven_length / reference_length;
                relation.oriented([rx * scale, ry * scale])
            }
        };
        let end = [start[0] + x, start[1] + y];
        end.iter()
            .all(|coordinate| CadLength::literal_metres(*coordinate).is_some())
            .then_some(end)
    }
}

fn subtract([x, y]: [f64; 2], [u, v]: [f64; 2]) -> [f64; 2] {
    [x - u, y - v]
}

type Point = [f64; 2];

#[derive(Clone, Copy)]
struct Edge {
    points: [Point; 2],
    anchors: [[usize; 2]; 2],
    /// Only endpoints with independent literal coordinates may move.
    writable_end: Option<usize>,
}

impl ComponentSketch {
    pub const MAX_LINE_CONSTRAINTS: usize = 64;

    pub fn straight_segment(&self, key: &SketchSegmentRef) -> Option<[Point; 2]> {
        self.constraint_edge(key).map(|edge| edge.points)
    }

    /// Straight authored entities with the same indices used by Sketch relationships.
    pub fn straight_segments(&self) -> impl Iterator<Item = (SketchSegmentRef, [Point; 2])> {
        let guides = self.construction_lines.iter().map(|line| {
            let key = SketchSegmentRef {
                owner: line.id.clone(),
                edge: 0,
            };
            (key, line.endpoints())
        });
        let paths = self.open_paths.iter().flat_map(|path| {
            let mut start = path.start.each_ref().map(CadLength::metres);
            path.segments
                .iter()
                .enumerate()
                .filter_map(move |(edge, segment)| {
                    let end = segment.end.each_ref().map(CadLength::metres);
                    let points = [start, end];
                    start = end;
                    segment.through.is_none().then(|| {
                        (
                            SketchSegmentRef {
                                owner: path.id.clone(),
                                edge,
                            },
                            points,
                        )
                    })
                })
        });
        let profiles = self
            .profiles
            .iter()
            .filter(|profile| profile.section.is_none() && profile.source_paths.is_empty())
            .flat_map(|profile| {
                let count = match &profile.exterior {
                    CadProfile::Rectangle { .. } => 4,
                    CadProfile::Polygon(points) => points.len(),
                    CadProfile::Contour(contour) => contour.segments().len(),
                    CadProfile::Circle { .. } => 0,
                };
                (0..count).filter_map(|edge| {
                    let key = SketchSegmentRef {
                        owner: profile.id.clone(),
                        edge,
                    };
                    let points = self.straight_segment(&key)?;
                    Some((key, points))
                })
            });
        guides.chain(paths).chain(profiles)
    }

    pub(super) fn preserves_revolution_axis(
        &self,
        replacement: &Self,
        line: &SketchSegmentRef,
    ) -> bool {
        let single_path = |sketch: &Self| {
            sketch.open_paths.iter().any(|path| {
                path.id == line.owner
                    && matches!(path.segments.as_slice(), [segment] if segment.through.is_none())
            })
        };
        (line.edge == 0 && single_path(self) && single_path(replacement))
            || self.preserves_segment_identity(replacement, line)
    }

    /// Full geometry replacements can carry positional references only when their ordering is known.
    pub fn preserves_segment_identity(&self, replacement: &Self, key: &SketchSegmentRef) -> bool {
        replacement.straight_segment(key).is_some()
            && self.preserves_segment_owner(replacement, key)
    }

    pub(super) fn preserves_segment_owner(
        &self,
        replacement: &Self,
        key: &SketchSegmentRef,
    ) -> bool {
        if self
            .construction_lines
            .iter()
            .any(|line| line.id == key.owner)
        {
            return replacement
                .construction_lines
                .iter()
                .any(|line| line.id == key.owner);
        }
        if let Some(path) = self.open_paths.iter().find(|path| path.id == key.owner) {
            return replacement.open_paths.contains(path);
        }
        let before = self.profiles.iter().find(|profile| profile.id == key.owner);
        let after = replacement
            .profiles
            .iter()
            .find(|profile| profile.id == key.owner);
        before.zip(after).is_some_and(|(before, after)| {
            // Rectangle sides have a fixed order even when their dimensions change.
            matches!(
                (&before.exterior, &after.exterior),
                (CadProfile::Rectangle { .. }, CadProfile::Rectangle { .. })
            ) || before.exterior == after.exterior
        })
    }

    fn solve_line_constraints(&self) -> Result<Vec<(SketchSegmentRef, Point)>, String> {
        let mut writers = BTreeSet::new();
        let mut edges = Vec::with_capacity(self.line_constraints.len());
        for constraint in &self.line_constraints {
            let reference = self
                .constraint_edge(&constraint.reference)
                .ok_or("Select a straight reference segment.")?;
            let driven = self
                .constraint_edge(&constraint.driven)
                .ok_or("Select a straight segment to adjust.")?;
            let vertex = driven
                .writable_end
                .ok_or("The second segment’s endpoint uses an expression or an axis constraint.")?;
            if !writers.insert((&constraint.driven.owner, vertex)) {
                return Err("The second endpoint already has a relationship.".into());
            }
            edges.push((constraint, reference, driven, vertex));
        }
        let mut solved = BTreeMap::new();
        let mut updates = Vec::with_capacity(edges.len());
        while updates.len() < edges.len() {
            let previous = updates.len();
            for &(constraint, reference, driven, vertex) in &edges {
                let target = (&constraint.driven.owner, vertex);
                if solved.contains_key(&target) {
                    continue;
                }
                let resolve = |owner, anchors: [usize; 2], coordinates: Point| {
                    let coordinate = |axis| {
                        let address = (owner, anchors[axis]);
                        if let Some(update) = solved.get(&address) {
                            let update: &Point = update;
                            Some(update[axis])
                        } else if writers.contains(&address) {
                            None
                        } else {
                            Some(coordinates[axis])
                        }
                    };
                    Some([coordinate(0)?, coordinate(1)?])
                };
                let at = |edge: Edge, owner, index: usize| {
                    resolve(owner, edge.anchors[index], edge.points[index])
                };
                let (Some(a), Some(b), Some(start)) = (
                    at(reference, &constraint.reference.owner, 0),
                    at(reference, &constraint.reference.owner, 1),
                    at(driven, &constraint.driven.owner, 0),
                ) else {
                    continue;
                };
                let end = constraint
                    .endpoint([a, b], driven.points, start)
                    .ok_or("A related segment is too short or outside the Sketch limits.")?;
                let end = std::array::from_fn(|axis| {
                    let old = driven.points[1][axis];
                    let new = end[axis];
                    let tolerance = 16. * f64::EPSILON * old.abs().max(new.abs()).max(0.001);
                    if (old - new).abs() <= tolerance {
                        old
                    } else {
                        new
                    }
                });
                solved.insert(target, end);
                updates.push((constraint.driven.clone(), end));
            }
            if updates.len() == previous {
                return Err("The selected relationships depend on each other in a cycle.".into());
            }
        }
        Ok(updates)
    }

    /// Validate and resolve endpoints, retaining independent expressions. Driven endpoints
    /// are literals so removing a constraint preserves the currently evaluated geometry.
    pub fn evaluate_line_constraints(&mut self) -> Result<Vec<(SketchSegmentRef, Point)>, String> {
        let updates = self.solve_line_constraints()?;
        let mut previous = Vec::with_capacity(updates.len());
        for (key, end) in &updates {
            let coordinates = self.segment_end_mut(key);
            previous.push(
                coordinates
                    .each_ref()
                    .map(|coordinate| (**coordinate).clone()),
            );
            for (coordinate, value) in coordinates.into_iter().zip(end) {
                if coordinate.metres() != *value {
                    *coordinate =
                        CadLength::literal_metres(*value).expect("a solved endpoint is in bounds");
                }
            }
        }
        if let Err(message) = self.validate_projected_edges(&updates) {
            for ((key, _), end) in updates.iter().zip(previous) {
                for (coordinate, value) in self.segment_end_mut(key).into_iter().zip(end) {
                    *coordinate = value;
                }
            }
            return Err(message);
        }
        Ok(updates)
    }

    fn validate_projected_edges(
        &self,
        updates: &[(SketchSegmentRef, Point)],
    ) -> Result<(), String> {
        for path in self
            .open_paths
            .iter()
            .filter(|path| updates.iter().any(|(key, _)| key.owner == path.id))
        {
            let mut start = path.start.each_ref().map(CadLength::metres);
            for segment in &path.segments {
                let end = segment.end.each_ref().map(CadLength::metres);
                let through = segment
                    .through
                    .as_ref()
                    .map(|point| point.each_ref().map(CadLength::metres));
                if !SketchPathSegment::valid_points(start, through, end) {
                    return Err(
                        "A relationship collapses a path segment or straightens an arc.".into(),
                    );
                }
                start = end;
            }
        }
        for profile in self
            .profiles
            .iter()
            .filter(|profile| updates.iter().any(|(key, _)| key.owner == profile.id))
        {
            let valid = match &profile.exterior {
                CadProfile::Contour(contour) => {
                    let segments = contour.evaluated_segments().collect::<Vec<_>>();
                    segments
                        .iter()
                        .enumerate()
                        .all(|(index, &(start, through))| {
                            let end = segments[(index + 1) % segments.len()].0;
                            SketchPathSegment::valid_points(start, through, end)
                        })
                }
                CadProfile::Polygon(points) => points.iter().enumerate().all(|(index, start)| {
                    let end = &points[(index + 1) % points.len()];
                    SketchConstructionLine::has_valid_length(
                        start.each_ref().map(CadLength::metres),
                        end.each_ref().map(CadLength::metres),
                    )
                }),
                _ => true,
            };
            if !valid {
                return Err(
                    "A relationship collapses a profile edge or straightens an arc.".into(),
                );
            }
        }
        Ok(())
    }

    fn constraint_edge(&self, key: &SketchSegmentRef) -> Option<Edge> {
        let index = key.edge;
        let point = |value: &[CadLength; 2]| value.each_ref().map(CadLength::metres);
        let edge = |start: &[CadLength; 2], end: &[CadLength; 2], next| Edge {
            points: [point(start), point(end)],
            anchors: [[index; 2], [next; 2]],
            writable_end: end.iter().all(CadLength::is_literal).then_some(next),
        };
        if let Some(line) = self
            .construction_lines
            .iter()
            .find(|line| line.id == key.owner)
        {
            return (index == 0).then(|| edge(&line.start, &line.end, 1));
        }
        if let Some(path) = self.open_paths.iter().find(|path| path.id == key.owner) {
            let segment = path.segments.get(index)?;
            let start = if index == 0 {
                &path.start
            } else {
                &path.segments[index - 1].end
            };
            return segment
                .through
                .is_none()
                .then(|| edge(start, &segment.end, index + 1));
        }
        let profile = self.profiles.iter().find(|profile| {
            profile.id == key.owner && profile.source_paths.is_empty() && profile.section.is_none()
        })?;
        match &profile.exterior {
            CadProfile::Contour(contour) => {
                let segments = contour.segments();
                if segments.get(index)?.through.is_some() {
                    return None;
                }
                let next = (index + 1) % segments.len();
                let anchors = [contour.anchors(index)?, contour.anchors(next)?];
                let writable = anchors[1] == [next; 2]
                    && segments[next]
                        .start
                        .iter()
                        .all(|coordinate| coordinate.as_ref().is_some_and(CadLength::is_literal))
                    && (0..segments.len()).all(|vertex| {
                        vertex == next
                            || !contour
                                .anchors(vertex)
                                .expect("valid contour vertex")
                                .contains(&next)
                    });
                let points = [index, next].map(|vertex| {
                    contour
                        .evaluated_segments()
                        .nth(vertex)
                        .expect("valid contour vertex")
                        .0
                });
                Some(Edge {
                    points,
                    anchors,
                    writable_end: writable.then_some(next),
                })
            }
            CadProfile::Polygon(points) => {
                let start = points.get(index)?;
                let next = (index + 1) % points.len();
                Some(edge(start, &points[next], next))
            }
            CadProfile::Rectangle { size, center } if index < 4 => {
                let [x, y] = point(center);
                let [w, h] = point(size).map(|value| value * 0.5);
                let corners = [
                    [x - w, y - h],
                    [x + w, y - h],
                    [x + w, y + h],
                    [x - w, y + h],
                ];
                let next = (index + 1) % corners.len();
                Some(Edge {
                    points: [corners[index], corners[next]],
                    anchors: [[index; 2], [next; 2]],
                    writable_end: None,
                })
            }
            _ => None,
        }
    }

    fn segment_end_mut(&mut self, key: &SketchSegmentRef) -> [&mut CadLength; 2] {
        if let Some(line) = self
            .construction_lines
            .iter_mut()
            .find(|line| line.id == key.owner)
        {
            return line.end.each_mut();
        }
        if let Some(path) = self.open_paths.iter_mut().find(|path| path.id == key.owner) {
            return path.segments[key.edge].end.each_mut();
        }
        let profile = self
            .profiles
            .iter_mut()
            .find(|profile| profile.id == key.owner)
            .expect("a solved profile exists");
        match &mut profile.exterior {
            CadProfile::Contour(contour) => contour.line_end_mut(key.edge),
            CadProfile::Polygon(points) => {
                let next = (key.edge + 1) % points.len();
                points[next].each_mut()
            }
            _ => unreachable!("only writable endpoints are solved"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::{Definition, Edit, SourceDocument};

    const SOURCE: &str = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
        <cad_parameter name="rise" value="30 mm"/>
        <sketch id="layout" plane="xy">
            <open_path id="reference" x="0" y="0">
                <path_segment end_x="40 mm" end_y="rise"/>
            </open_path>
            <construction_line id="parallel" x="0" y="80 mm" end_x="20 mm" end_y="80 mm"/>
            <construction_line id="normal" x="80 mm" y="0" end_x="80 mm" end_y="15 mm"/>
            <open_path id="equal" x="0" y="-20 mm">
                <path_segment end_x="15 mm" end_y="-20 mm"/>
            </open_path>
            <line_constraint kind="perpendicular" reference="parallel" reference_edge="1" driven="normal" driven_edge="1"/>
            <line_constraint kind="parallel" reference="reference" reference_edge="1" driven="parallel" driven_edge="1"/>
            <line_constraint kind="equal" reference="reference" reference_edge="1" driven="equal" driven_edge="1"/>
        </sketch>
    </component>"#;

    fn sketch(document: &SourceDocument) -> &ComponentSketch {
        assert!(document.is_valid(), "{:?}", document.issues());
        let Definition::Assembly(component) = document.definition() else {
            panic!("expected an integrated Component");
        };
        &component.sketches[0]
    }

    fn delta(sketch: &ComponentSketch, owner: &str) -> Point {
        let key = SketchSegmentRef {
            owner: ObjectId::new(owner).unwrap(),
            edge: 0,
        };
        let [start, end] = sketch.straight_segment(&key).expect("fixture edge");
        subtract(end, start)
    }

    fn nearly(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-12,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn resolves_out_of_order_relationships_and_preserves_source_inputs_after_an_edit() {
        let document = SourceDocument::parse(SOURCE).unwrap();
        let original = sketch(&document);
        let [x, y] = delta(original, "parallel");
        nearly(x, 0.016);
        nearly(y, 0.012);
        let [x, y] = delta(original, "normal");
        nearly(x, -0.009);
        nearly(y, 0.012);
        nearly(delta(original, "equal")[0], 0.05);
        let mut renamed = original.clone();
        renamed.label = "Guides".into();
        let written = document
            .apply(&Edit::UpsertSketch(renamed.clone()))
            .unwrap();
        assert_eq!(sketch(&written), &renamed);
        let changed = SourceDocument::parse(
            &written
                .source()
                .replace("value=\"30 mm\"", "value=\"0 mm\""),
        )
        .unwrap();
        let changed = sketch(&changed);
        let [x, y] = delta(changed, "parallel");
        nearly(x, 0.02);
        nearly(y, 0.);
        let [x, y] = delta(changed, "normal");
        nearly(x, 0.);
        nearly(y, 0.015);
        nearly(delta(changed, "equal")[0], 0.04);
    }

    #[test]
    fn removing_a_loaded_relationship_keeps_the_evaluated_endpoint() {
        let document = SourceDocument::parse(SOURCE).unwrap();
        let mut draft = sketch(&document).clone();
        let evaluated = delta(&draft, "equal");
        draft
            .line_constraints
            .retain(|constraint| constraint.relation != SketchLineRelation::Equal);
        let saved = document.apply(&Edit::UpsertSketch(draft)).unwrap();
        assert_eq!(delta(sketch(&saved), "equal"), evaluated);
    }

    #[test]
    fn rejects_cycles_and_protects_driven_endpoint_expressions() {
        for (invalid, expected) in [
            (
                SOURCE.replace(
                    "reference=\"reference\" reference_edge=\"1\" driven=\"parallel\"",
                    "reference=\"normal\" reference_edge=\"1\" driven=\"parallel\"",
                ),
                "depend on each other in a cycle",
            ),
            (
                SOURCE.replace("end_x=\"20 mm\"", "end_x=\"rise\""),
                "endpoint uses an expression",
            ),
        ] {
            let document = SourceDocument::parse(&invalid).unwrap();
            assert!(
                document
                    .issues()
                    .iter()
                    .any(|issue| issue.diagnostic.to_string().contains(expected))
            );
        }
    }
}
