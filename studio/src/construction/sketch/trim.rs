//! Pick and remove one span of an authored sketch boundary.
use super::profile_fields::Outline;
use super::{egui, theme};
use crate::source::{CadLength, CadProfile, SketchPath, SketchPathSegment, SketchProfile};
use bevy::math::DVec2;
use phoxal::model::identity::ObjectId;
use phoxal_geometry::sketch::{Curve, TOLERANCE, profile_curves};
use std::ops::RangeInclusive;

const PICK_RADIUS: f32 = 8.;
const MIN_SPAN: f64 = 1e-6;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    OpenPath(usize),
    Profile(usize),
}

#[derive(Default)]
pub(super) struct Session {
    boundaries: Vec<Boundary>,
    open_count: usize,
    pub(super) message: Option<&'static str>,
}

struct Boundary {
    edges: Vec<Edge>,
    target: Option<Target>,
    protected: Option<&'static str>,
}

struct Edge {
    curve: Curve,
    authored: Option<([CadLength; 2], SketchPathSegment)>,
}

pub(super) struct Path {
    pub(super) start: [CadLength; 2],
    pub(super) segments: Vec<SketchPathSegment>,
}

pub(super) struct Edit {
    pub(super) target: Target,
    pub(super) remaining: Vec<Path>,
}

impl Session {
    pub(super) fn with_paths(open_count: usize) -> Self {
        Self {
            open_count,
            ..Self::default()
        }
    }

    /// Remove selected segments without subdividing the retained curves at crossings.
    pub(super) fn remove_segments(
        self,
        target: Target,
        segments: &[usize],
    ) -> Result<Edit, &'static str> {
        let boundary = self
            .boundaries
            .iter()
            .find(|boundary| boundary.target == Some(target))
            .ok_or("Correct the selected geometry before removing a segment.")?;
        if let Some(reason) = boundary.protected {
            return Err(reason);
        }
        let first = *segments
            .first()
            .ok_or("Select a line or an arc to remove.")?;
        if segments.iter().any(|&segment| {
            boundary
                .edges
                .get(segment)
                .is_none_or(|edge| edge.curve.periodic())
        }) {
            return Err("Select a line or an arc to remove.");
        }
        let count = boundary.edges.len();
        let start = if matches!(target, Target::Profile(_)) {
            first + 1
        } else {
            0
        };
        let mut remaining = Vec::new();
        let mut pieces = Vec::new();
        for segment in (start..start + count).map(|index| index % count) {
            if segments.contains(&segment) {
                if !pieces.is_empty() {
                    remaining.push(make_path(std::mem::take(&mut pieces))?);
                }
            } else {
                pieces.push(boundary.edges[segment].span(0.0..=1.0)?);
            }
        }
        if !pieces.is_empty() {
            remaining.push(make_path(pieces)?);
        }
        let removed_path = usize::from(matches!(target, Target::OpenPath(_)));
        if self.open_count.saturating_sub(removed_path) + remaining.len()
            > crate::source::ComponentSketch::MAX_OPEN_PATHS
        {
            return Err("Remove an unused path to make room for the remaining geometry.");
        }
        Ok(Edit { target, remaining })
    }

    pub(super) fn open_path(&mut self, index: usize, path: SketchPath) {
        let mut start = path.start;
        let mut edges = Vec::with_capacity(path.segments.len());
        for segment in path.segments {
            let end = segment.end.clone();
            if let Some(edge) = Edge::authored(start, segment) {
                edges.push(edge);
            } else {
                // Skip an unresolved path instead of editing a different segment index.
                return;
            }
            start = end;
        }
        self.boundaries.push(Boundary {
            edges,
            target: Some(Target::OpenPath(index)),
            protected: None,
        });
    }

    pub(super) fn profile(
        &mut self,
        index: usize,
        profile: SketchProfile,
        linked: impl FnOnce(&ObjectId) -> bool,
    ) {
        let protected = if linked(&profile.id) {
            Some("A CAD feature uses this profile.")
        } else if !profile.cutouts.is_empty() {
            Some("This profile has cutouts and must stay closed.")
        } else if constrained(&profile.exterior) {
            Some("An open path cannot preserve this profile’s linked dimensions or constraints.")
        } else {
            None
        };
        if let Some(edges) = profile_edges(profile.exterior) {
            self.boundaries.push(Boundary {
                edges,
                target: Some(Target::Profile(index)),
                protected,
            });
        }
        for cutout in profile.cutouts {
            if let Some(edges) = profile_edges(cutout) {
                self.boundaries.push(Boundary {
                    edges,
                    target: None,
                    protected: None,
                });
            }
        }
    }

    pub(super) fn guide(&mut self, [start, end]: [[f64; 2]; 2]) {
        if let Some(curve) = Curve::segment(DVec2::from(start), None, DVec2::from(end)) {
            self.boundaries.push(Boundary {
                edges: vec![Edge::new(curve)],
                target: None,
                protected: None,
            });
        }
    }

    pub(super) fn canvas(
        &mut self,
        view: &Outline,
        pointer: egui::Pos2,
        sketch_point: [f64; 2],
        clicked: bool,
    ) -> Option<Edit> {
        let result = self.pick(DVec2::from(sketch_point), pointer, |p| view.project(p));
        match result {
            Ok(Some((pick, edit))) => {
                let points = pick
                    .curve
                    .outline(pick.span.clone())
                    .map(|point| view.project(point.to_array()))
                    .collect::<Vec<_>>();
                let color = theme::ERROR.color();
                for endpoint in [points[0], points[points.len() - 1]] {
                    view.painter.circle_filled(endpoint, 3.25, color);
                }
                view.painter
                    .add(egui::Shape::line(points, egui::Stroke::new(2.5, color)));
                self.message = None;
                if clicked {
                    return Some(edit);
                }
            }
            Err(error) => self.message = Some(error),
            Ok(None) if clicked => self.message = Some("Click a sketch segment to trim it."),
            Ok(None) => self.message = None,
        }
        None
    }

    fn pick(
        &self,
        point: DVec2,
        pointer: egui::Pos2,
        project: impl Fn([f64; 2]) -> egui::Pos2,
    ) -> Result<Option<(Pick, Edit)>, &'static str> {
        let mut nearest = None;
        let mut distance = PICK_RADIUS.powi(2);
        for (index, boundary) in self.boundaries.iter().enumerate() {
            if boundary.target.is_none() {
                continue;
            }
            for (segment, edge) in boundary.edges.iter().enumerate() {
                let parameter = edge.curve.closest(point);
                let candidate =
                    pointer.distance_sq(project(edge.curve.point(parameter).to_array()));
                if candidate < distance {
                    distance = candidate;
                    nearest = Some((index, segment, parameter));
                }
            }
        }
        let Some((index, segment, parameter)) = nearest else {
            return Ok(None);
        };
        let boundary = &self.boundaries[index];
        if let Some(error) = boundary.protected {
            return Err(error);
        }
        let curve = boundary.edges[segment].curve;
        let Some(span) = self.span(index, segment, parameter)? else {
            return Err("A circle needs two distinct crossings to be trimmed.");
        };
        let pick = Pick {
            index,
            segment,
            curve,
            span,
        };
        let edit = self.edit(&pick)?;
        Ok(Some((pick, edit)))
    }

    fn span(
        &self,
        index: usize,
        segment: usize,
        parameter: f64,
    ) -> Result<Option<RangeInclusive<f64>>, &'static str> {
        let curve = self.boundaries[index].edges[segment].curve;
        let periodic = curve.periodic();
        let mut cuts = if periodic { Vec::new() } else { vec![0., 1.] };
        for (other_index, boundary) in self.boundaries.iter().enumerate() {
            for (other_segment, edge) in boundary.edges.iter().enumerate() {
                if (index, segment) == (other_index, other_segment) {
                    continue;
                }
                curve
                    .intersections(edge.curve, &mut cuts)
                    .map_err(|_| "Overlapping segments make this trim ambiguous.")?;
            }
        }
        if periodic {
            for t in &mut cuts {
                *t = t.rem_euclid(1.);
            }
        }
        cuts.sort_by(f64::total_cmp);
        cuts.dedup_by(|a, b| curve.span_length(&((*a).min(*b)..=(*a).max(*b))) < TOLERANCE);
        if cuts.len() < 2 {
            return Ok(None);
        }
        let right = cuts.partition_point(|cut| *cut <= parameter);
        let span = match (periodic, right) {
            (true, 0) => (cuts[cuts.len() - 1] - 1.)..=cuts[0],
            (true, right) if right == cuts.len() => cuts[right - 1]..=(cuts[0] + 1.),
            (false, right) if right == cuts.len() => cuts[right - 2]..=cuts[right - 1],
            (_, right) => cuts[right - 1]..=cuts[right],
        };
        Ok(Some(span))
    }

    fn edit(&self, pick: &Pick) -> Result<Edit, &'static str> {
        let boundary = &self.boundaries[pick.index];
        let target = boundary.target.expect("Pick has an editable target");
        let edge = &boundary.edges[pick.segment];
        let lo = *pick.span.start();
        let hi = *pick.span.end();
        let before = &boundary.edges[..pick.segment];
        let after = &boundary.edges[pick.segment + 1..];
        let mut remaining = Vec::new();
        if edge.curve.periodic() {
            remaining.push(make_path([edge.span(hi..=(lo + 1.))?])?);
        } else {
            let prefix = edge.partial(0.0..=lo)?;
            let suffix = edge.partial(hi..=1.)?;
            let author = |edge: &Edge| edge.span(0.0..=1.);
            match target {
                Target::OpenPath(_) => {
                    if !before.is_empty() || prefix.is_some() {
                        let pieces = before.iter().map(author).collect::<Result<Vec<_>, _>>()?;
                        remaining.push(make_path(pieces.into_iter().chain(prefix))?);
                    }
                    if !after.is_empty() || suffix.is_some() {
                        let pieces = after.iter().map(author).collect::<Result<Vec<_>, _>>()?;
                        remaining.push(make_path(suffix.into_iter().chain(pieces))?);
                    }
                }
                Target::Profile(_) => {
                    let pieces = after
                        .iter()
                        .chain(before)
                        .map(author)
                        .collect::<Result<Vec<_>, _>>()?;
                    remaining.push(make_path(suffix.into_iter().chain(pieces).chain(prefix))?);
                }
            }
        }
        let removed_path = usize::from(matches!(target, Target::OpenPath(_)));
        if self.open_count - removed_path + remaining.len()
            > crate::source::ComponentSketch::MAX_OPEN_PATHS
        {
            return Err("Remove an unused path to make room for the remaining geometry.");
        }
        Ok(Edit { target, remaining })
    }
}

struct Pick {
    index: usize,
    segment: usize,
    curve: Curve,
    span: RangeInclusive<f64>,
}

type Piece = ([CadLength; 2], SketchPathSegment);

impl Edge {
    fn new(curve: Curve) -> Self {
        Self {
            curve,
            authored: None,
        }
    }

    fn authored(start: [CadLength; 2], segment: SketchPathSegment) -> Option<Self> {
        let curve = Curve::segment(
            metres(&start),
            segment.through.as_ref().map(metres),
            metres(&segment.end),
        )?;
        Some(Self {
            curve,
            authored: Some((start, segment)),
        })
    }

    fn partial(&self, range: RangeInclusive<f64>) -> Result<Option<Piece>, &'static str> {
        if range.end() <= range.start() {
            Ok(None)
        } else {
            self.span(range).map(Some)
        }
    }

    fn span(&self, range: RangeInclusive<f64>) -> Result<Piece, &'static str> {
        let start = *range.start();
        let end = *range.end();
        if start == 0.
            && end == 1.
            && let Some(authored) = &self.authored
        {
            return Ok(authored.clone());
        }
        if self.curve.span_length(&range) < MIN_SPAN {
            return Err("Trim would leave a segment shorter than 1 µm.");
        }
        let at = |t| literal_point(self.curve.point(t));
        let first = if start == 0.
            && let Some((point, _)) = &self.authored
        {
            point.clone()
        } else {
            at(start)?
        };
        let last = if end == 1.
            && let Some((_, segment)) = &self.authored
        {
            segment.end.clone()
        } else {
            at(end)?
        };
        let valid = |through: Option<&[CadLength; 2]>| {
            SketchPathSegment::valid_points(
                metres(&first).to_array(),
                through.map(|p| metres(p).to_array()),
                metres(&last).to_array(),
            )
        };
        let existing = self
            .authored
            .as_ref()
            .and_then(|(_, segment)| segment.through.as_ref());
        let through = if let Some(point) = existing
            && self
                .curve
                .fraction_at(metres(point))
                .is_some_and(|t| start < t && t < end)
            && valid(Some(point))
        {
            Some(point.clone())
        } else {
            self.curve
                .through(start, end)
                .map(literal_point)
                .transpose()?
        };
        if !valid(through.as_ref()) {
            return Err("Trim would leave a segment too small to keep.");
        }
        Ok((first, SketchPathSegment { end: last, through }))
    }
}

fn make_path(pieces: impl IntoIterator<Item = Piece>) -> Result<Path, &'static str> {
    let mut pieces = pieces.into_iter();
    let (start, first) = pieces.next().ok_or("Trim needs a remaining boundary.")?;
    let segments = std::iter::once(first)
        .chain(pieces.map(|(_, segment)| segment))
        .collect::<Vec<_>>();
    if segments.len() > SketchPath::MAX_SEGMENTS {
        return Err("Trim would leave more than 64 segments in one path.");
    }
    Ok(Path { start, segments })
}

fn metres(point: &[CadLength; 2]) -> DVec2 {
    DVec2::from(point.each_ref().map(CadLength::metres))
}

fn literal_point(point: DVec2) -> Result<[CadLength; 2], &'static str> {
    let [x, y] = point.to_array().map(CadLength::literal_metres);
    x.zip(y)
        .map(|(x, y)| [x, y])
        .ok_or("Trim would create a point outside the Sketch limits.")
}

fn constrained(profile: &CadProfile) -> bool {
    match profile {
        CadProfile::Rectangle { center, size } => {
            center.iter().chain(size).any(|p| !p.is_literal())
        }
        CadProfile::Circle { center, diameter } => {
            center.iter().chain([diameter]).any(|p| !p.is_literal())
        }
        CadProfile::Contour(contour) => contour
            .segments()
            .iter()
            .any(|segment| segment.axis.is_some()),
        CadProfile::Polygon(_) => false,
    }
}

fn profile_edges(profile: CadProfile) -> Option<Vec<Edge>> {
    let curves = profile_curves(&profile)?;
    let edges = match profile {
        CadProfile::Rectangle { .. } | CadProfile::Circle { .. } => {
            curves.into_iter().map(Edge::new).collect()
        }
        CadProfile::Polygon(points) => curves
            .into_iter()
            .zip(points.iter().zip(points.iter().cycle().skip(1)))
            .map(|(curve, (start, end))| Edge {
                curve,
                authored: Some((
                    start.clone(),
                    SketchPathSegment {
                        end: end.clone(),
                        through: None,
                    },
                )),
            })
            .collect(),
        CadProfile::Contour(contour) => {
            let segments = contour.segments();
            curves
                .into_iter()
                .zip(segments.iter().zip(segments.iter().cycle().skip(1)))
                .map(|(curve, (start, end))| {
                    let authored = match (&start.start, &end.start) {
                        ([Some(ax), Some(ay)], [Some(bx), Some(by)]) => Some((
                            [ax.clone(), ay.clone()],
                            SketchPathSegment {
                                end: [bx.clone(), by.clone()],
                                through: start.through.clone(),
                            },
                        )),
                        _ => None,
                    };
                    Edge { curve, authored }
                })
                .collect()
        }
    };
    Some(edges)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dimensions([x, y]: [f64; 2]) -> [CadLength; 2] {
        [x, y].map(|value| CadLength::literal_metres(value).unwrap())
    }

    fn line(start: [f64; 2], end: [f64; 2]) -> SketchPath {
        SketchPath {
            id: ObjectId::new("line").unwrap(),
            start: dimensions(start),
            segments: vec![SketchPathSegment {
                end: dimensions(end),
                through: None,
            }],
        }
    }

    fn circle() -> SketchProfile {
        SketchProfile {
            id: ObjectId::new("circle").unwrap(),
            exterior: CadProfile::Circle {
                center: dimensions([0., 0.]),
                diameter: CadLength::literal_metres(0.06).unwrap(),
            },
            cutouts: Vec::new(),
        }
    }

    fn project([x, y]: [f64; 2]) -> egui::Pos2 {
        egui::pos2((x * 8000.) as f32, (y * 8000.) as f32)
    }

    fn pick(session: &Session, point: [f64; 2]) -> Result<Option<(Pick, Edit)>, &'static str> {
        session.pick(DVec2::from(point), project(point), project)
    }

    #[test]
    fn removing_an_interior_segment_preserves_its_neighbors_and_their_expressions() {
        let mut path = line([-0.06, 0.], [-0.02, 0.]);
        let middle = SketchPathSegment {
            end: dimensions([0.02, 0.]),
            through: None,
        };
        let rise = CadLength::parse_expression("rise", &[("rise".into(), 0.02)].into()).unwrap();
        let arc = SketchPathSegment {
            end: dimensions([0.06, 0.]),
            through: Some([dimensions([0.04, 0.])[0].clone(), rise]),
        };
        path.segments.extend([middle.clone(), arc.clone()]);
        let mut session = Session::with_paths(1);
        session.open_path(0, path.clone());
        session.guide([[0., -0.02], [0., 0.02]]);
        let edit = session.remove_segments(Target::OpenPath(0), &[1]).unwrap();
        let [first, second] = edit.remaining.as_slice() else {
            panic!("expected two paths");
        };
        assert_eq!(first.start, path.start);
        assert_eq!(first.segments, path.segments[..1]);
        assert_eq!(second.start, middle.end);
        assert_eq!(second.segments, [arc]);

        let mut full = Session::with_paths(crate::source::ComponentSketch::MAX_OPEN_PATHS);
        full.open_path(0, path);
        assert!(
            matches!(full.remove_segments(Target::OpenPath(0), &[1]), Err(message) if message.contains("make room"))
        );
    }

    #[test]
    fn opening_a_polygon_keeps_the_other_edges_and_respects_cad_dependencies() {
        let profile = SketchProfile {
            id: ObjectId::new("outline").unwrap(),
            exterior: CadProfile::Polygon(
                [[0., 0.], [0.02, 0.], [0.02, 0.02], [0., 0.02]]
                    .into_iter()
                    .map(dimensions)
                    .collect(),
            ),
            cutouts: Vec::new(),
        };
        let mut session = Session::default();
        session.profile(0, profile.clone(), |_| true);
        assert!(matches!(
            session.remove_segments(Target::Profile(0), &[1]),
            Err("A CAD feature uses this profile.")
        ));
        let mut session = Session::default();
        session.profile(0, profile, |_| false);
        let edit = session.remove_segments(Target::Profile(0), &[1]).unwrap();
        let [path] = edit.remaining.as_slice() else {
            panic!("expected a single open outline");
        };
        assert_eq!(path.start, dimensions([0.02, 0.02]));
        assert_eq!(
            path.segments
                .iter()
                .map(|segment| segment.end.clone())
                .collect::<Vec<_>>(),
            [[0., 0.02], [0., 0.], [0.02, 0.]].map(dimensions)
        );
    }

    #[test]
    fn trimming_between_guides_preserves_two_ordered_paths() {
        let mut session = Session::with_paths(1);
        session.open_path(0, line([-0.06, 0.], [0.06, 0.]));
        for x in [-0.02, 0.02] {
            session.guide([[x, -0.02], [x, 0.02]]);
        }
        let (_, edit) = pick(&session, [0., 0.]).unwrap().unwrap();
        let [left, right] = edit.remaining.as_slice() else {
            panic!("expected two paths")
        };
        assert!(edit.target == Target::OpenPath(0));
        assert_eq!(metres(&left.start), DVec2::new(-0.06, 0.));
        assert_eq!(metres(&right.segments[0].end), DVec2::new(0.06, 0.));
        assert!((metres(&left.segments[0].end).x + 0.02).abs() < 1e-12);
        assert!((metres(&right.start).x - 0.02).abs() < 1e-12);
    }

    #[test]
    fn trimming_a_circle_across_its_seam_retains_one_exact_arc() {
        let mut session = Session::default();
        session.profile(0, circle(), |_| false);
        session.guide([[0., -0.06], [0., 0.06]]);
        for side in [-1., 1.] {
            let (_, edit) = pick(&session, [side * 0.03, 0.]).unwrap().unwrap();
            let [path] = edit.remaining.as_slice() else {
                panic!("expected an open arc")
            };
            let [arc] = path.segments.as_slice() else {
                panic!("expected one arc segment")
            };
            let start = metres(&path.start);
            let end = metres(&arc.end);
            let through = metres(arc.through.as_ref().unwrap());
            assert!(start.x.abs() < 1e-12 && end.x.abs() < 1e-12);
            assert!((start.y + end.y).abs() < 1e-12);
            assert!((through.x + side * 0.03).abs() < 1e-12 && through.y.abs() < 1e-12);
        }
    }

    #[test]
    fn arc_intersections_use_the_finite_curve_and_ignore_its_extension() {
        let mut session = Session::with_paths(1);
        let mut arc = line([-0.03, 0.], [0.03, 0.]);
        arc.segments[0].through = Some(dimensions([0., 0.03]));
        session.open_path(0, arc);
        session.guide([[0., -0.05], [0., -0.01]]);
        session.guide([[0., 0.02], [0., 0.05]]);
        let (_, edit) = pick(&session, [-0.024, 0.018]).unwrap().unwrap();
        let [path] = edit.remaining.as_slice() else {
            panic!("expected one retained arc")
        };
        assert!(metres(&path.start).distance(DVec2::new(0., 0.03)) < 1e-12);
        assert_eq!(metres(&path.segments[0].end), DVec2::new(0.03, 0.));
        assert!((metres(path.segments[0].through.as_ref().unwrap()).length() - 0.03).abs() < 1e-12);
    }

    #[test]
    fn two_circles_make_exact_crossings_and_keep_the_clicked_side_out() {
        let mut session = Session::default();
        session.profile(0, circle(), |_| false);
        let mut cutter = circle();
        let CadProfile::Circle { center, .. } = &mut cutter.exterior else {
            unreachable!()
        };
        *center = dimensions([0.03, 0.]);
        session.profile(1, cutter, |_| true);
        let (_, edit) = pick(&session, [-0.03, 0.]).unwrap().unwrap();
        let [path] = edit.remaining.as_slice() else {
            panic!("expected an exact open arc")
        };
        let start = metres(&path.start);
        let end = metres(&path.segments[0].end);
        let through = metres(path.segments[0].through.as_ref().unwrap());
        assert!((start.x - 0.015).abs() < 1e-12 && (end.x - 0.015).abs() < 1e-12);
        assert!((start.y + end.y).abs() < 1e-12);
        assert!(through.distance(DVec2::new(0.03, 0.)) < 1e-12);
    }

    #[test]
    fn retained_arc_reuses_its_authored_through_expression() {
        let mut session = Session::with_paths(1);
        let mut arc = line([-0.03, 0.], [0.03, 0.]);
        let through_y =
            CadLength::parse_expression("rise", &[("rise".into(), 0.018)].into()).unwrap();
        arc.segments[0].through = Some([dimensions([0.024, 0.])[0].clone(), through_y]);
        session.open_path(0, arc);
        session.guide([[0., 0.02], [0., 0.05]]);
        let (_, edit) = pick(&session, [-0.024, 0.018]).unwrap().unwrap();
        let [path] = edit.remaining.as_slice() else {
            panic!("expected one retained arc")
        };
        assert_eq!(
            path.segments[0].through.as_ref().unwrap()[1].expression(),
            "rise"
        );
    }

    #[test]
    fn trim_rejects_protected_and_ambiguous_spans() {
        let mut session = Session::default();
        session.profile(0, circle(), |_| true);
        assert!(matches!(
            pick(&session, [0.03, 0.]),
            Err("A CAD feature uses this profile.")
        ));
        let mut session = Session::with_paths(1);
        session.open_path(0, line([-0.06, 0.], [0.06, 0.]));
        session.guide([[-0.03, 0.], [0.01, 0.]]);
        assert!(
            matches!(pick(&session, [0.03, 0.]), Err(message) if message.contains("ambiguous"))
        );
    }
}
