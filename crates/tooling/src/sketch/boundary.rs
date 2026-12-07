//! Containment and separation of exact line and circular-arc boundaries.
use super::Curve;
use super::Point2;
use crate::source::{CadLength, CadProfile, SketchProfile};

pub struct Boundary(Vec<Curve>);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CutoutFit {
    Outside,
    OverlapsCutout,
    AtLimit,
    Fits,
}

impl Boundary {
    pub fn new(profile: &CadProfile) -> Option<Self> {
        let curves = profile_curves(profile)?;
        (!curves.is_empty()).then_some(Self(curves))
    }

    pub fn contains(&self, inner: &Self) -> bool {
        self.separated(inner) && self.contains_point(inner.0[0].point(0.))
    }

    /// The caller can test all enclosing profiles before choosing a destination.
    pub fn cutout_fit(&self, inner: &Self, cutouts: &[CadProfile]) -> CutoutFit {
        if !self.contains(inner) {
            CutoutFit::Outside
        } else if cutouts.len() >= SketchProfile::MAX_CUTOUTS {
            CutoutFit::AtLimit
        } else if cutouts
            .iter()
            .all(|profile| Self::new(profile).is_some_and(|existing| existing.disjoint(inner)))
        {
            CutoutFit::Fits
        } else {
            CutoutFit::OverlapsCutout
        }
    }

    pub fn disjoint(&self, other: &Self) -> bool {
        self.separated(other)
            && !self.contains_point(other.0[0].point(0.))
            && !other.contains_point(self.0[0].point(0.))
    }

    fn separated(&self, other: &Self) -> bool {
        let mut crossings = Vec::with_capacity(2);
        for &a in &self.0 {
            for &b in &other.0 {
                if a.intersections(b, &mut crossings).is_err()
                    || !crossings.is_empty()
                    || [0., 1.].into_iter().any(|t| {
                        b.fraction_at(a.point(t)).is_some() || a.fraction_at(b.point(t)).is_some()
                    })
                {
                    return false;
                }
            }
        }
        true
    }

    fn contains_point(&self, point: Point2) -> bool {
        self.0
            .iter()
            .map(|curve| ray_crossings(*curve, point))
            .sum::<usize>()
            % 2
            == 1
    }
}

pub fn profile_curves(profile: &CadProfile) -> Option<Vec<Curve>> {
    let metres = |point: &[CadLength; 2]| Point2::from(point.each_ref().map(CadLength::metres));
    let edges = |points: &[Point2]| {
        points
            .iter()
            .zip(points.iter().cycle().skip(1))
            .map(|(&start, &end)| Curve::segment(start, None, end))
            .collect::<Option<Vec<_>>>()
    };
    match profile {
        CadProfile::Rectangle { center, size } => {
            let center = metres(center);
            let half = metres(size) * 0.5;
            edges(&[
                center - half,
                center + Point2::new(half.x, -half.y),
                center + half,
                center + Point2::new(-half.x, half.y),
            ])
        }
        CadProfile::Circle { center, diameter } => {
            Some(vec![Curve::circle(metres(center), diameter.metres() * 0.5)])
        }
        CadProfile::Polygon(points) => edges(&points.iter().map(metres).collect::<Vec<_>>()),
        CadProfile::Contour(contour) => {
            let evaluated = contour.evaluated_segments().collect::<Vec<_>>();
            evaluated
                .iter()
                .zip(evaluated.iter().cycle().skip(1))
                .map(|(&(start, through), &(end, _))| {
                    Curve::segment(start.into(), through.map(Point2::from), end.into())
                })
                .collect()
        }
    }
}

fn ray_crossings(curve: Curve, point: Point2) -> usize {
    // Split arcs at Y extrema to count half-open crossings without double-counting vertices.
    let mut breaks = [0., 1., 1., 1.];
    if let Curve::Circular { center, radius, .. } = curve {
        for (slot, y) in breaks[1..3].iter_mut().zip([-radius, radius]) {
            *slot = curve.fraction_at(center + Point2::new(0., y)).unwrap_or(1.);
        }
        breaks.sort_by(f64::total_cmp);
    }
    breaks
        .windows(2)
        .filter(|pair| {
            let [mut left, mut right] = [pair[0], pair[1]];
            let start = curve.point(left);
            let end = curve.point(right);
            if (start.y > point.y) == (end.y > point.y) {
                return false;
            }
            if let Curve::Line { .. } = curve {
                let t = (point.y - start.y) / (end.y - start.y);
                return start.x + t * (end.x - start.x) > point.x;
            }
            for _ in 0..52 {
                let mid = left.midpoint(right);
                if (curve.point(mid).y > point.y) == (start.y > point.y) {
                    left = mid;
                } else {
                    right = mid;
                }
            }
            curve.point(left.midpoint(right)).x > point.x
        })
        .count()
}
