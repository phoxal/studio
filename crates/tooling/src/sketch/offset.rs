//! Exact parallel copies of Sketch lines, circular arcs, and connected boundaries.
use super::Point2;
use super::{Curve, TOLERANCE, paths::validate_chain};
use crate::source::SketchConstructionLine;
use std::f64::consts::TAU;

const MIN_SPAN: f64 = SketchConstructionLine::MIN_LENGTH_M;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OffsetError {
    Distance,
    Disconnected,
    Collapsed,
    DisjointCorner,
    Overlaps,
}

impl OffsetError {
    pub fn message(self) -> &'static str {
        match self {
            Self::Distance => "Enter a nonzero, finite offset distance.",
            Self::Disconnected => "Select one continuous line, arc, path, or profile boundary.",
            Self::Collapsed => "This distance collapses an edge or changes the shape’s topology.",
            Self::DisjointCorner => "The offset edges no longer meet. Use a smaller distance.",
            Self::Overlaps => "The offset crosses or overlaps itself. Use a smaller distance.",
        }
    }
}

/// Offset to the left of the oriented input when the distance is positive.
/// Adjacent supporting lines and circles meet at an exact intersection.
pub fn offset_curves(
    curves: &[Curve],
    closed: bool,
    distance: f64,
) -> Result<Vec<Curve>, OffsetError> {
    if !distance.is_finite() || distance.abs() < MIN_SPAN {
        return Err(OffsetError::Distance);
    }
    let first = *curves.first().ok_or(OffsetError::Disconnected)?;
    let last = *curves.last().ok_or(OffsetError::Disconnected)?;
    if curves
        .windows(2)
        .any(|pair| pair[0].point(1.).distance(pair[1].point(0.)) > TOLERANCE)
        || (closed && last.point(1.).distance(first.point(0.)) > TOLERANCE)
    {
        return Err(OffsetError::Disconnected);
    }
    let parallels = curves
        .iter()
        .map(|&curve| parallel(curve, distance))
        .collect::<Result<Vec<_>, _>>()?;
    if matches!(parallels.as_slice(), [circle] if circle.periodic()) {
        return Ok(parallels);
    }
    let first = parallels[0];
    let last = parallels[parallels.len() - 1];
    let mut joints = Vec::with_capacity(parallels.len() + 1);
    let seam = if closed {
        join(last, first)?
    } else {
        first.point(0.)
    };
    joints.push(seam);
    for pair in parallels.windows(2) {
        joints.push(join(pair[0], pair[1])?);
    }
    joints.push(if closed { seam } else { last.point(1.) });
    let adjusted = parallels
        .into_iter()
        .zip(joints.windows(2))
        .map(|(curve, points)| between(curve, points[0], points[1]))
        .collect::<Result<Vec<_>, _>>()?;
    validate_chain(&adjusted, closed).map_err(|_| OffsetError::Overlaps)?;
    Ok(adjusted)
}

fn parallel(curve: Curve, distance: f64) -> Result<Curve, OffsetError> {
    match curve {
        Curve::Line { start, end } => {
            let shift = (end - start).normalize().perp() * distance;
            Ok(Curve::Line {
                start: start + shift,
                end: end + shift,
            })
        }
        Curve::Circular {
            center,
            radius,
            start_angle,
            sweep,
        } => {
            let radius = radius - sweep.signum() * distance;
            if radius < MIN_SPAN {
                return Err(OffsetError::Collapsed);
            }
            Ok(Curve::Circular {
                center,
                radius,
                start_angle,
                sweep,
            })
        }
    }
}

fn join(before: Curve, after: Curve) -> Result<Point2, OffsetError> {
    let end = before.point(1.);
    let start = after.point(0.);
    if start.distance(end) <= TOLERANCE {
        return Ok(end);
    }
    let score = |point: Point2| point.distance_squared(end) + point.distance_squared(start);
    before
        .support_intersections(after)
        .map_err(|_| OffsetError::Overlaps)?
        .into_iter()
        .flatten()
        .min_by(|&a, &b| score(a).total_cmp(&score(b)))
        .ok_or(OffsetError::DisjointCorner)
}

fn between(curve: Curve, start: Point2, end: Point2) -> Result<Curve, OffsetError> {
    let mut from = curve.projected_fraction(start);
    let mut to = curve.projected_fraction(end);
    let result = match curve {
        Curve::Line { .. } => Curve::Line { start, end },
        Curve::Circular {
            center,
            radius,
            start_angle,
            sweep,
        } => {
            // Choose the branch nearest the authored start and end, including when
            // an offset corner extends an arc across its parameter origin.
            let period = TAU / sweep.abs();
            from -= (from / period).round() * period;
            to += ((1. - to) / period).round() * period;
            let new_sweep = (to - from) * sweep;
            if new_sweep.abs() >= TAU {
                return Err(OffsetError::Collapsed);
            }
            Curve::Circular {
                center,
                radius,
                start_angle: start_angle + from * sweep,
                sweep: new_sweep,
            }
        }
    };
    if !from.is_finite()
        || !to.is_finite()
        || from >= to
        || result.span_length(&(0. ..=1.)) < MIN_SPAN
    {
        return Err(OffsetError::Collapsed);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(start: [f64; 2], end: [f64; 2]) -> Curve {
        Curve::segment(start.into(), None, end.into()).unwrap()
    }

    fn near(a: Point2, b: [f64; 2]) {
        assert!(a.distance(b.into()) < 1e-10, "{a:?} differs from {b:?}");
    }

    #[test]
    fn a_closed_rectangle_offsets_to_exact_inset_and_outset_corners() {
        let curves = [
            line([0., 0.], [0.06, 0.]),
            line([0.06, 0.], [0.06, 0.04]),
            line([0.06, 0.04], [0., 0.04]),
            line([0., 0.04], [0., 0.]),
        ];
        for distance in [-0.005, 0.005] {
            let result = offset_curves(&curves, true, distance).unwrap();
            near(result[0].point(0.), [distance, distance]);
            near(result[0].point(1.), [0.06 - distance, distance]);
            near(result[1].point(1.), [0.06 - distance, 0.04 - distance]);
            near(result[3].point(1.), [distance, distance]);
        }
        assert_eq!(
            offset_curves(&curves, true, 0.021).err(),
            Some(OffsetError::Collapsed)
        );
    }

    #[test]
    fn offsets_keep_a_tangent_arc_and_line_exactly_connected() {
        let center = Point2::new(0.02, 0.01);
        let arc = Curve::Circular {
            center,
            radius: 0.01,
            start_angle: -TAU / 4.,
            sweep: TAU / 4.,
        };
        let curves = [line([0., 0.], [0.02, 0.]), arc];
        for distance in [-0.003, 0.003] {
            let result = offset_curves(&curves, false, distance).unwrap();
            near(result[0].point(0.), [0., distance]);
            near(result[0].point(1.), [0.02, distance]);
            near(result[1].point(0.), [0.02, distance]);
            near(result[1].point(1.), [0.03 - distance, 0.01]);
            assert!((result[1].point(0.5).distance(center) - (0.01 - distance)).abs() < 1e-10);
        }
    }

    #[test]
    fn a_circle_offsets_about_its_original_center_and_rejects_a_collapsing_radius() {
        let center = Point2::new(0.003, -0.005);
        let input = [Curve::circle(center, 0.012)];
        let result = offset_curves(&input, true, 0.002).unwrap();
        assert!(result[0].periodic());
        near(result[0].point(0.), [0.013, -0.005]);
        assert_eq!(
            offset_curves(&input, true, 0.012).err(),
            Some(OffsetError::Collapsed)
        );
    }
}
