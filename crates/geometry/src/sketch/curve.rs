//! Sketch-local intersections. Display tessellation is only used to paint the preview.
use super::Arc;
use glam::DVec2;
use std::f64::consts::TAU;
use std::ops::RangeInclusive;

pub const TOLERANCE: f64 = 1e-9;

/// Curves share a continuous span, so discrete crossing points are insufficient.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OverlappingCurves;

#[derive(Clone, Copy)]
pub enum Curve {
    Line {
        start: DVec2,
        end: DVec2,
    },
    Circular {
        center: DVec2,
        radius: f64,
        start_angle: f64,
        sweep: f64,
    },
}

impl Curve {
    pub fn segment(start: DVec2, through: Option<DVec2>, end: DVec2) -> Option<Self> {
        let Some(through) = through else {
            return (start.distance(end) > TOLERANCE).then_some(Self::Line { start, end });
        };
        let arc = Arc::from_points(start.to_array(), through.to_array(), end.to_array()).ok()?;
        Some(Self::Circular {
            center: arc.center,
            radius: arc.radius,
            start_angle: arc.start_angle,
            sweep: arc.sweep,
        })
    }

    pub fn circle(center: DVec2, radius: f64) -> Self {
        Self::Circular {
            center,
            radius,
            start_angle: 0.,
            sweep: TAU,
        }
    }

    pub fn periodic(self) -> bool {
        matches!(self, Self::Circular { sweep, .. } if sweep == TAU)
    }

    pub fn span_length(self, range: &RangeInclusive<f64>) -> f64 {
        let length = match self {
            Self::Line { start, end } => start.distance(end),
            Self::Circular { radius, sweep, .. } => radius * sweep.abs(),
        };
        length * (range.end() - range.start())
    }

    pub fn point(self, fraction: f64) -> DVec2 {
        match self {
            Self::Line { start, end } => start.lerp(end, fraction),
            Self::Circular {
                center,
                radius,
                start_angle,
                sweep,
            } => {
                let angle = start_angle + fraction * sweep;
                center + radius * DVec2::new(angle.cos(), angle.sin())
            }
        }
    }

    pub fn through(self, start: f64, end: f64) -> Option<DVec2> {
        matches!(self, Self::Circular { .. }).then(|| self.point(start.midpoint(end)))
    }

    pub fn outline(self, range: RangeInclusive<f64>) -> impl Iterator<Item = DVec2> {
        let steps = match self {
            Self::Line { .. } => 1,
            Self::Circular { sweep, .. } => (sweep.abs() * (range.end() - range.start()) * 12.)
                .ceil()
                .clamp(4., 128.) as u32,
        };
        (0..=steps).map(move |step| {
            let fraction = (range.end() - range.start()) * f64::from(step) / f64::from(steps);
            self.point(range.start() + fraction)
        })
    }

    fn projected_fraction(self, point: DVec2) -> f64 {
        match self {
            Self::Line { start, end } => {
                (point - start).dot(end - start) / end.distance_squared(start)
            }
            Self::Circular {
                center,
                start_angle,
                sweep,
                ..
            } => {
                let axis = point - center;
                if axis == DVec2::ZERO {
                    return 0.;
                }
                let angle = (axis.y.atan2(axis.x) - start_angle) * sweep.signum();
                angle.rem_euclid(TAU) / sweep.abs()
            }
        }
    }

    pub fn closest(self, point: DVec2) -> f64 {
        let fraction = self.projected_fraction(point);
        if (0. ..=1.).contains(&fraction) {
            fraction
        } else if point.distance_squared(self.point(0.)) <= point.distance_squared(self.point(1.)) {
            0.
        } else {
            1.
        }
    }

    pub fn fraction_at(self, point: DVec2) -> Option<f64> {
        if point.distance(self.point(0.)) <= TOLERANCE {
            return Some(0.);
        }
        if point.distance(self.point(1.)) <= TOLERANCE {
            return Some(1.);
        }
        let fraction = self.projected_fraction(point);
        ((0. ..=1.).contains(&fraction) && self.point(fraction).distance(point) <= TOLERANCE)
            .then_some(fraction)
    }

    pub fn intersections(self, other: Self, cuts: &mut Vec<f64>) -> Result<(), OverlappingCurves> {
        let points = match (self, other) {
            (Self::Line { start: a, end: b }, Self::Line { start: c, end: d }) => {
                let u = (b - a).normalize();
                let v = (d - c).normalize();
                let cross = u.perp_dot(v);
                if cross.abs() <= 64. * f64::EPSILON {
                    if (c - a).perp_dot(u).abs() <= TOLERANCE {
                        let near = (c - a).dot(u);
                        let far = (d - a).dot(u);
                        let start = near.min(far).max(0.);
                        let end = near.max(far).min(a.distance(b));
                        if end - start > TOLERANCE {
                            return Err(OverlappingCurves);
                        }
                    }
                    return Ok(());
                }
                [Some(a + u * ((c - a).perp_dot(v) / cross)), None]
            }
            (Self::Line { start, end }, Self::Circular { center, radius, .. })
            | (Self::Circular { center, radius, .. }, Self::Line { start, end }) => {
                let direction = (end - start).normalize();
                let foot = start + direction * (center - start).dot(direction);
                let distance = foot.distance(center);
                if distance > radius + TOLERANCE {
                    return Ok(());
                }
                let half = ((radius - distance).max(0.) * (radius + distance)).sqrt();
                [Some(foot + direction * half), Some(foot - direction * half)]
            }
            (
                Self::Circular {
                    center: a,
                    radius: r,
                    ..
                },
                Self::Circular {
                    center: b,
                    radius: s,
                    ..
                },
            ) => {
                let distance = a.distance(b);
                if distance <= TOLERANCE {
                    if (r - s).abs() <= TOLERANCE
                        && (other.interior(self.point(0.5))
                            || self.interior(other.point(0.5))
                            || [0., 1.].into_iter().any(|t| {
                                other.interior(self.point(t)) || self.interior(other.point(t))
                            }))
                    {
                        return Err(OverlappingCurves);
                    }
                    return Ok(());
                }
                if distance > r + s + TOLERANCE || distance < (r - s).abs() - TOLERANCE {
                    return Ok(());
                }
                let direction = (b - a) / distance;
                let offset = ((r - s) * (r + s) / distance + distance) * 0.5;
                let foot = a + direction * offset;
                let half = ((r - offset.abs()).max(0.) * (r + offset.abs())).sqrt();
                let perpendicular = direction.perp() * half;
                [Some(foot + perpendicular), Some(foot - perpendicular)]
            }
        };
        for point in points.into_iter().flatten() {
            if let Some(fraction) = self.fraction_at(point)
                && other.fraction_at(point).is_some()
            {
                cuts.push(fraction);
            }
        }
        Ok(())
    }

    fn interior(self, point: DVec2) -> bool {
        self.fraction_at(point)
            .is_some_and(|t| self.periodic() || (t > 0. && t < 1.))
    }
}
