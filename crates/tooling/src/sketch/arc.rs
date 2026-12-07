//! Analytic arc through three authored Sketch points.
use super::Point2;
use std::f64::consts::TAU;

#[derive(Debug, PartialEq, Eq)]
pub enum ArcError {
    Repeated,
    Collinear,
    Unresolved,
}

pub struct Arc {
    pub center: Point2,
    pub radius: f64,
    pub start_angle: f64,
    pub sweep: f64,
    pub through_fraction: f64,
}

impl Arc {
    pub fn from_points(
        start: [f64; 2],
        through: [f64; 2],
        end: [f64; 2],
    ) -> Result<Self, ArcError> {
        if start == through || through == end || start == end {
            return Err(ArcError::Repeated);
        }
        let [start, through, end] = [start, through, end].map(Point2::from_array);
        let through_offset = through - start;
        let end_offset = end - start;
        let span = through_offset.length().max(end_offset.length());
        if span <= 0. || !span.is_finite() {
            return Err(ArcError::Unresolved);
        }
        if through_offset.perp_dot(end_offset) == 0. {
            return Err(ArcError::Collinear);
        }
        let b = through_offset / span;
        let c = end_offset / span;
        let cross = b.perp_dot(c);
        if cross.abs() <= 16. * f64::EPSILON {
            return Err(ArcError::Unresolved);
        }
        let center = start
            + (b.perp() * c.length_squared() - c.perp() * b.length_squared())
                * (span / (2. * cross));
        let angle = |point: Point2| {
            let offset = point - center;
            offset.y.atan2(offset.x)
        };
        let start_angle = angle(start);
        let through_angle = (angle(through) - start_angle).rem_euclid(TAU);
        let end_angle = (angle(end) - start_angle).rem_euclid(TAU);
        let (sweep, through_fraction) = if through_angle < end_angle {
            (end_angle, through_angle / end_angle)
        } else {
            (end_angle - TAU, (through_angle - TAU) / (end_angle - TAU))
        };
        (0. < through_fraction && through_fraction < 1.)
            .then_some(Self {
                center,
                radius: (start - center).length(),
                start_angle,
                sweep,
                through_fraction,
            })
            .ok_or(ArcError::Unresolved)
    }

    pub fn point(&self, fraction: f64) -> [f64; 2] {
        let angle = self.start_angle + fraction * self.sweep;
        (self.center + self.radius * Point2::new(angle.cos(), angle.sin())).to_array()
    }

    pub fn outline(&self, start: [f64; 2], end: [f64; 2]) -> Vec<[f64; 2]> {
        let steps = (self.sweep.abs() * 8.).ceil().clamp(4., 48.) as usize;
        std::iter::once(start)
            .chain((1..steps).map(|step| self.point(step as f64 / steps as f64)))
            .chain(std::iter::once(end))
            .collect()
    }
}
