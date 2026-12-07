//! Close unbranched outlines from authored Sketch paths while retaining exact expressions.
use super::Point2;
use super::{Curve, TOLERANCE};
use crate::source::{CadContour, CadContourSegment, CadLength, SketchPath, SketchPathSegment};
use std::collections::BTreeSet;

type Point = [CadLength; 2];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum End {
    Start,
    Finish,
}

impl End {
    pub const BOTH: [Self; 2] = [Self::Start, Self::Finish];

    pub fn label(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Finish => "end",
        }
    }

    fn point(self, path: &SketchPath) -> &Point {
        match self {
            Self::Start => &path.start,
            Self::Finish => &path.segments.last().expect("open path has segments").end,
        }
    }
}

pub enum Connection {
    Open(SketchPath),
    Closed(CadContour),
}

/// Join two ends as a single authored vertex. Keep the second point and its expressions.
pub fn connect(
    mut moving: SketchPath,
    moving_end: End,
    fixed: &SketchPath,
    fixed_end: End,
) -> Result<Connection, &'static str> {
    let target = fixed_end.point(fixed);
    if moving_end
        .point(&moving)
        .iter()
        .zip(target)
        .any(|(before, after)| !before.is_literal() && before.expression() != after.expression())
    {
        return Err(
            "The moving endpoint uses an expression. Select that endpoint second to keep it.",
        );
    }
    match moving_end {
        End::Start => moving.start = target.clone(),
        End::Finish => {
            moving
                .segments
                .last_mut()
                .expect("open path has segments")
                .end = target.clone()
        }
    }

    let result = if moving.id == fixed.id {
        moving
    } else {
        if moving.segments.len() + fixed.segments.len() > SketchPath::MAX_SEGMENTS {
            return Err("The joined path would exceed 64 segments.");
        }
        let mut result = fixed.clone();
        match fixed_end {
            End::Start => {
                if moving_end == End::Start {
                    reverse(&mut moving);
                }
                moving.segments.append(&mut result.segments);
                result.start = moving.start;
                result.segments = moving.segments;
            }
            End::Finish => {
                if moving_end == End::Finish {
                    reverse(&mut moving);
                }
                result.segments.append(&mut moving.segments);
            }
        }
        result
    };
    let vertices = std::iter::once(&result.start).chain(result.segments.iter().map(|s| &s.end));
    if vertices.zip(&result.segments).any(|(start, segment)| {
        !SketchPathSegment::valid_points(
            metres(start).to_array(),
            segment
                .through
                .as_ref()
                .map(|point| metres(point).to_array()),
            metres(&segment.end).to_array(),
        )
    }) {
        return Err(
            "Making these endpoints coincident would collapse a segment or straighten an arc.",
        );
    }
    if metres(End::Start.point(&result)).distance(metres(End::Finish.point(&result))) <= TOLERANCE {
        join_paths(&[result])
            .map(Connection::Closed)
            .map_err(|error| error.message())
    } else {
        Ok(Connection::Open(result))
    }
}

fn reverse(path: &mut SketchPath) {
    let mut previous = path.start.clone();
    for segment in &mut path.segments {
        std::mem::swap(&mut previous, &mut segment.end);
    }
    path.start = previous;
    path.segments.reverse();
}

#[derive(Debug, PartialEq, Eq)]
pub enum OutlineError {
    Open,
    Branch,
    Separate,
    TooManySegments,
    InvalidSegment,
    ConflictingDimensions,
    Intersections,
}

impl OutlineError {
    pub fn message(&self) -> &'static str {
        match self {
            Self::Open => "The outline is open. Add a joining path or deselect a disconnected one.",
            Self::Branch => "More than two ends meet. Deselect a path at that junction.",
            Self::Separate => "Select one closed outline at a time.",
            Self::TooManySegments => "Use at most 64 segments for a profile.",
            Self::InvalidSegment => "Check that the outline has distinct points and valid arcs.",
            Self::ConflictingDimensions => {
                "Joined ends use different expressions. Use the same expression at their joint."
            }
            Self::Intersections => {
                "The outline crosses or overlaps itself. Trim the crossing or deselect a path."
            }
        }
    }
}

/// Recognize the connected component that contains the newly completed path.
pub fn closed_component(
    paths: &[Option<SketchPath>],
    seed: usize,
) -> Option<(CadContour, Vec<usize>)> {
    let ends = paths
        .iter()
        .map(|path| {
            let path = path.as_ref()?;
            Some([metres(&path.start), metres(&path.segments.last()?.end)])
        })
        .collect::<Vec<_>>();
    ends.get(seed)?.as_ref()?;
    let mut pending = vec![seed];
    let mut members = BTreeSet::from([seed]);
    while let Some(index) = pending.pop() {
        let ends_here = ends[index].expect("member of the connected component");
        for (next, endpoints) in ends.iter().enumerate() {
            if let Some(endpoints) = endpoints
                && ends_here
                    .iter()
                    .any(|a| endpoints.iter().any(|b| a.distance(*b) <= TOLERANCE))
                && members.insert(next)
            {
                pending.push(next);
            }
        }
    }
    let inputs = members
        .iter()
        .map(|&index| paths[index].as_ref().unwrap())
        .collect::<Vec<_>>();
    recognize(&inputs)
        .ok()
        .map(|contour| (contour, members.into_iter().collect()))
}

pub fn join_paths(paths: &[SketchPath]) -> Result<CadContour, OutlineError> {
    let paths = paths.iter().collect::<Vec<_>>();
    recognize(&paths)
}

fn recognize(paths: &[&SketchPath]) -> Result<CadContour, OutlineError> {
    let segments = paths.iter().map(|path| path.segments.len()).sum::<usize>();
    if segments > CadContour::MAX_SEGMENTS {
        return Err(OutlineError::TooManySegments);
    }
    let mut ends = Vec::with_capacity(paths.len() * 2);
    for path in paths {
        ends.push(&path.start);
        ends.push(
            &path
                .segments
                .last()
                .ok_or(OutlineError::InvalidSegment)?
                .end,
        );
    }
    let mates = match_ends(&ends)?;
    let mut entry = 0;
    let mut visited = vec![false; paths.len()];
    let mut contour = Vec::with_capacity(segments);
    loop {
        let index = entry / 2;
        if visited.get(index).copied().unwrap_or(true) {
            return Err(OutlineError::Separate);
        }
        visited[index] = true;
        let path = &paths[index];
        let joined = merge_points(ends[entry], ends[mates[entry]])?;
        append_path(&mut contour, path, joined, entry % 2 == 1);
        // The paired end of the opposite vertex is the next path's entry.
        entry = mates[entry ^ 1];
        if entry == 0 {
            break;
        }
    }
    if visited.contains(&false) {
        return Err(OutlineError::Separate);
    }
    let contour = CadContour::new(contour).map_err(|_| OutlineError::InvalidSegment)?;
    validate_curves(&contour)?;
    Ok(contour)
}

fn match_ends(ends: &[&Point]) -> Result<Vec<usize>, OutlineError> {
    let points = ends.iter().map(|point| metres(point)).collect::<Vec<_>>();
    if points.is_empty() {
        return Err(OutlineError::Open);
    }
    let mut mates = vec![None; points.len()];
    for (index, point) in points.iter().enumerate() {
        for (next, candidate) in points.iter().enumerate().skip(index + 1) {
            if point.distance(*candidate) > TOLERANCE {
                continue;
            }
            if mates[index].replace(next).is_some() || mates[next].replace(index).is_some() {
                return Err(OutlineError::Branch);
            }
        }
    }
    mates
        .into_iter()
        .collect::<Option<_>>()
        .ok_or(OutlineError::Open)
}

fn merge_points(first: &Point, second: &Point) -> Result<Point, OutlineError> {
    let merge = |axis| {
        let a: &CadLength = &first[axis];
        let b: &CadLength = &second[axis];
        if a.expression() == b.expression() || b.is_literal() {
            Ok(a.clone())
        } else if a.is_literal() {
            Ok(b.clone())
        } else {
            Err(OutlineError::ConflictingDimensions)
        }
    };
    Ok([merge(0)?, merge(1)?])
}

fn append_path(
    contour: &mut Vec<CadContourSegment>,
    path: &SketchPath,
    joined: Point,
    reversed: bool,
) {
    let mut first = Some(joined);
    let vertices =
        std::iter::once(&path.start).chain(path.segments.iter().map(|segment| &segment.end));
    let mut append = |point: &Point, segment: &SketchPathSegment| {
        let start = first.take().unwrap_or_else(|| point.clone());
        contour.push(CadContourSegment::unconstrained(
            start,
            segment.through.clone(),
        ));
    };
    if reversed {
        for (point, segment) in vertices
            .skip(1)
            .zip(&path.segments)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            append(point, segment);
        }
    } else {
        for (point, segment) in vertices.zip(&path.segments) {
            append(point, segment);
        }
    }
}

pub fn validate_curves(contour: &CadContour) -> Result<(), OutlineError> {
    let points = contour.evaluated_segments().collect::<Vec<_>>();
    let mut curves = Vec::with_capacity(points.len());
    for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
        if !SketchPathSegment::valid_points(a.0, a.1, b.0) {
            return Err(OutlineError::InvalidSegment);
        }
        let curve = Curve::segment(Point2::from(a.0), a.1.map(Point2::from), Point2::from(b.0))
            .ok_or(OutlineError::InvalidSegment)?;
        curves.push(curve);
    }
    validate_chain(&curves, true)
}

pub(super) fn validate_chain(curves: &[Curve], closed: bool) -> Result<(), OutlineError> {
    let mut cuts = Vec::with_capacity(2);
    for (index, curve) in curves.iter().copied().enumerate() {
        for (next, other) in curves.iter().copied().enumerate().skip(index + 1) {
            let next_point = (next == index + 1).then(|| curve.point(1.));
            let wrap = (closed && index == 0 && next + 1 == curves.len()).then(|| curve.point(0.));
            let allowed = [next_point, wrap];
            let unexpected = |point: Point2| {
                !allowed
                    .iter()
                    .flatten()
                    .any(|allowed| allowed.distance(point) <= TOLERANCE)
            };
            // Collinear edges that meet only at an endpoint have no analytic cut.
            if [0., 1.].into_iter().any(|a| {
                let point = curve.point(a);
                unexpected(point)
                    && [0., 1.]
                        .into_iter()
                        .any(|b| point.distance(other.point(b)) <= TOLERANCE)
            }) {
                return Err(OutlineError::Intersections);
            }
            cuts.clear();
            if curve.intersections(other, &mut cuts).is_err()
                || cuts.iter().any(|t| unexpected(curve.point(*t)))
            {
                return Err(OutlineError::Intersections);
            }
        }
    }
    Ok(())
}

fn metres(point: &Point) -> Point2 {
    Point2::from(point.each_ref().map(CadLength::metres))
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoxal::model::identity::ObjectId;

    fn point(coords: [f64; 2]) -> Point {
        coords.map(|value| CadLength::literal_metres(value).unwrap())
    }

    fn line_path(vertices: &[[f64; 2]]) -> SketchPath {
        SketchPath {
            id: ObjectId::new("source").unwrap(),
            start: point(vertices[0]),
            segments: vertices[1..]
                .iter()
                .map(|&vertex| SketchPathSegment {
                    end: point(vertex),
                    through: None,
                })
                .collect(),
        }
    }

    #[test]
    fn connects_different_paths_at_the_fixed_expression_in_either_direction() {
        let mut fixed = line_path(&[[0., 0.], [0.02, 0.]]);
        fixed.segments[0].end[0] =
            CadLength::parse_expression("width", &[("width".into(), 0.02)].into()).unwrap();
        let mut moving = line_path(&[[0.03, 0.], [0.04, 0.01]]);
        moving.id = ObjectId::new("moving").unwrap();
        for end in End::BOTH {
            let Connection::Open(path) = connect(moving.clone(), end, &fixed, End::Finish).unwrap()
            else {
                panic!("expected an open path");
            };
            assert_eq!(path.id, fixed.id);
            assert_eq!(path.start, fixed.start);
            assert_eq!(path.segments[0].end[0].expression(), "width");
            assert_eq!(path.segments.len(), 2);
            let opposite = if end == End::Start {
                End::Finish
            } else {
                End::Start
            };
            assert_eq!(&path.segments[1].end, opposite.point(&moving));
        }
    }

    #[test]
    fn closes_a_region_when_the_other_ends_already_meet() {
        let plate = line_path(&[[0., 0.02], [0., 0.], [0.04, 0.], [0.04, 0.02]]);
        let mut cap = line_path(&[[0., 0.02], [0.035, 0.027]]);
        cap.id = ObjectId::new("cap").unwrap();
        let Connection::Closed(contour) = connect(cap, End::Finish, &plate, End::Finish).unwrap()
        else {
            panic!("expected a closed profile");
        };
        assert_eq!(
            contour
                .evaluated_segments()
                .map(|(vertex, _)| vertex)
                .collect::<Vec<_>>(),
            [[0., 0.02], [0., 0.], [0.04, 0.], [0.04, 0.02]],
        );
    }

    #[test]
    fn refuses_to_move_a_formula_or_collapse_an_edge() {
        let fixed = line_path(&[[0.02, 0.], [0.04, 0.]]);
        let mut moving = line_path(&[[0.01, 0.], [0.02, 0.]]);
        moving.id = ObjectId::new("moving").unwrap();
        moving.start[0] =
            CadLength::parse_expression("width", &[("width".into(), 0.01)].into()).unwrap();
        assert!(matches!(
            connect(moving.clone(), End::Start, &fixed, End::Start),
            Err(error) if error.contains("uses an expression")
        ));
        moving.start = point([0.01, 0.]);
        assert!(matches!(
            connect(moving, End::Start, &fixed, End::Start),
            Err(error) if error.contains("collapse a segment")
        ));
    }

    #[test]
    fn closes_trimmed_outline_with_reverse_path_and_exact_shared_vertex() {
        let outline = line_path(&[[0., 0.02], [0., 0.], [0.04, 0.], [0.04, 0.02]]);
        let mut cap = line_path(&[[0., 0.02], [0.04 + 1e-10, 0.02]]);
        cap.start[1] =
            CadLength::parse_expression("height", &[("height".into(), 0.02)].into()).unwrap();
        let result = join_paths(&[outline, cap]).unwrap();
        assert_eq!(
            result
                .evaluated_segments()
                .map(|(vertex, _)| vertex)
                .collect::<Vec<_>>(),
            vec![[0., 0.02], [0., 0.], [0.04, 0.], [0.04 + 1e-10, 0.02]],
        );
        assert_eq!(
            result.segments()[0].start[1].as_ref().unwrap().expression(),
            "height"
        );
    }

    #[test]
    fn reverses_arc_without_changing_its_curvature_or_expression() {
        let diameter = line_path(&[[-0.03, 0.], [0.03, 0.]]);
        let mut arc = line_path(&[[-0.03, 0.], [0.03, 0.]]);
        let radius = CadLength::parse_expression("rise", &[("rise".into(), 0.03)].into()).unwrap();
        arc.segments[0].through = Some([CadLength::literal_metres(0.).unwrap(), radius]);
        let contour = join_paths(&[diameter, arc]).unwrap();
        assert_eq!(
            contour.evaluated_segments().collect::<Vec<_>>(),
            vec![([-0.03, 0.], None), ([0.03, 0.], Some([0., 0.03]))],
        );
        assert_eq!(
            contour.segments()[1].through.as_ref().unwrap()[1].expression(),
            "rise"
        );
    }

    #[test]
    fn rejects_gaps_branches_separate_loops_and_crossed_outlines() {
        let path = line_path(&[[0., 0.], [0.02, 0.], [0.02, 0.02]]);
        assert_eq!(
            join_paths(std::slice::from_ref(&path)),
            Err(OutlineError::Open)
        );
        assert_eq!(
            join_paths(&[path.clone(), line_path(&[[0.02, 0.02], [0., 0.]]), path]),
            Err(OutlineError::Branch),
        );
        let a = line_path(&[[0., 0.], [0.01, 0.], [0.01, 0.01], [0., 0.]]);
        let b = line_path(&[[0.02, 0.], [0.03, 0.], [0.03, 0.01], [0.02, 0.]]);
        assert_eq!(join_paths(&[a, b]), Err(OutlineError::Separate));
        let bow = line_path(&[[0., 0.], [0.02, 0.02], [0., 0.02], [0.02, 0.], [0., 0.]]);
        assert_eq!(join_paths(&[bow]), Err(OutlineError::Intersections));
    }

    #[test]
    fn rejects_distinct_expressions_at_the_same_joint() {
        let mut outline = line_path(&[[0., 0.02], [0., 0.], [0.04, 0.], [0.04, 0.02]]);
        let mut cap = line_path(&[[0., 0.02], [0.04, 0.02]]);
        for (coordinate, expr) in [
            (&mut outline.start[1], "plate_height"),
            (&mut cap.start[1], "cap_height"),
        ] {
            *coordinate = CadLength::parse_expression(expr, &[(expr.into(), 0.02)].into()).unwrap();
        }
        assert_eq!(
            join_paths(&[outline, cap]),
            Err(OutlineError::ConflictingDimensions)
        );
    }
}
