//! Camera-scaled guides with world-anchored lines and continuous density changes.
use super::palette;
use crate::camera::View;
use bevy::prelude::*;

#[derive(Clone, Copy)]
struct Line {
    a: [f64; 3],
    b: [f64; 3],
    color: [f32; 3],
    alpha: [f32; 2],
}
fn smooth(value: f64) -> f64 {
    let t = value.clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn lines(view: &View, mut emit: impl FnMut(Line)) {
    let distance = f64::from(view.distance).max(f64::from(crate::camera::MIN_DISTANCE));
    let scale = (distance / 8.).log10();
    let spacing = 10_f64.powf(scale.floor());
    let fade = (1. - smooth(scale - scale.floor())) as f32;
    // Coverage changes continuously with zoom, independently of the density level.
    let radius = distance * 4.;
    let center = [view.pivot[0], view.pivot[1]];
    let mut line = |axis: usize, offset: f64, color: [f32; 3], alpha: f32| {
        let other = 1 - axis;
        let edge = 1. - smooth(((offset - center[other]).abs() / radius - 0.75) * 4.);
        let alpha = alpha * edge as f32;
        if alpha <= 0.0001 {
            return;
        }
        let points = [-1., -0.75, 0.75, 1.].map(|t| {
            let mut point = [0.; 3];
            point[axis] = center[axis] + radius * t;
            point[other] = offset;
            point
        });
        for (index, opacity) in [[0., alpha], [alpha, alpha], [alpha, 0.]]
            .into_iter()
            .enumerate()
        {
            emit(Line {
                a: points[index],
                b: points[index + 1],
                color,
                alpha: opacity,
            });
        }
    };
    for (step, alpha, minor) in [
        (spacing, palette::GRID_ALPHA * fade, true),
        (spacing * 10., palette::GRID_ALPHA, false),
    ] {
        for axis in 0..2 {
            let other = 1 - axis;
            let first = ((center[other] - radius) / step).ceil() as i64;
            let last = ((center[other] + radius) / step).floor() as i64;
            for index in first..=last {
                // Coarse lines already own multiples of ten; never brighten them by double drawing.
                if index == 0 || (minor && index % 10 == 0) {
                    continue;
                }
                line(axis, index as f64 * step, palette::GRID, alpha);
            }
        }
    }
}
/// Clip an infinite world axis to the actual camera frustum, independently of grid density.
fn axis_line(view: &View, aspect: f64, axis: usize) -> Option<Line> {
    use bevy::math::DVec3;
    if !aspect.is_finite() || aspect <= 0. {
        return None;
    }
    let transform = view.transform();
    let inverse = transform.rotation.inverse();
    let origin = (inverse * -transform.translation).as_dvec3();
    let mut direction = [0.; 3];
    direction[axis] = 1.;
    let direction = (inverse * crate::camera::point(direction)).as_dvec3();
    let [near, far] = view.clip_depths().map(f64::from);
    let (x, y, perspective) = if view.orthographic {
        let height = f64::from(view.distance * crate::camera::VERTICAL_FACTOR) * 0.5;
        (height * aspect, height, 0.)
    } else {
        let tangent = (std::f64::consts::PI / 8.).tan();
        (tangent * aspect, tangent, 1.)
    };
    let mut low = f64::NEG_INFINITY;
    let mut high = f64::INFINITY;
    for (normal, offset) in [
        (DVec3::NEG_Z, -near),
        (DVec3::Z, far),
        (DVec3::new(1., 0., -x * perspective), x * (1. - perspective)),
        (
            DVec3::new(-1., 0., -x * perspective),
            x * (1. - perspective),
        ),
        (DVec3::new(0., 1., -y * perspective), y * (1. - perspective)),
        (
            DVec3::new(0., -1., -y * perspective),
            y * (1. - perspective),
        ),
    ] {
        let at_origin = normal.dot(origin) + offset;
        let slope = normal.dot(direction);
        if slope.abs() < 1e-12 {
            if at_origin < 0. {
                return None;
            }
        } else if slope > 0. {
            low = low.max(-at_origin / slope);
        } else {
            high = high.min(-at_origin / slope);
        }
    }
    if low > high || !low.is_finite() || !high.is_finite() {
        return None;
    }
    let mut a = [0.; 3];
    let mut b = a;
    a[axis] = low;
    b[axis] = high;
    Some(Line {
        a,
        b,
        color: palette::AXIS[axis],
        alpha: [1.; 2],
    })
}
// Keep the nearby reference crisp, then let it settle into the same ground haze as
// the grid. This depends on continuous camera scale, never the grid density decade.
fn axis_opacity(view: &View, point: [f64; 3]) -> f32 {
    let distance = f64::from(view.distance).max(f64::from(crate::camera::MIN_DISTANCE));
    let radius = ((point[0] - view.pivot[0]).hypot(point[1] - view.pivot[1])) / distance;
    let haze = ((radius - 1.5) / 1.5).max(0.);
    (-haze * haze).exp() as f32
}
fn axis_segments(view: &View, aspect: f64, axis: usize, mut emit: impl FnMut(Line)) {
    let Some(line) = axis_line(view, aspect, axis) else {
        return;
    };
    let distance = f64::from(view.distance).max(f64::from(crate::camera::MIN_DISTANCE));
    // Sample opacity around the visible ground, rather than interpolating across
    // one huge frustum segment (which would leave the horizon bright).
    let mut previous = line.a;
    for index in -64..=65 {
        let t = if index == 65 {
            line.b[axis]
        } else {
            view.pivot[axis] + f64::from(index) * distance / 8.
        };
        if t <= line.a[axis] || (index != 65 && t >= line.b[axis]) {
            continue;
        }
        let mut next = [0.; 3];
        next[axis] = t;
        emit(Line {
            a: previous,
            b: next,
            alpha: [previous, next].map(|point| palette::AXIS_ALPHA * axis_opacity(view, point)),
            ..line
        });
        previous = next;
    }
}
pub(super) fn draw(
    gizmos: &mut Gizmos,
    view: &View,
    aspect: f64,
    grid: Option<f32>,
    axes: bool,
    opacity: f32,
) {
    let mut emit = |line: Line| {
        let [r, g, b] = line.color;
        gizmos.line_gradient(
            crate::camera::point(line.a),
            crate::camera::point(line.b),
            Color::srgba(r, g, b, line.alpha[0] * opacity),
            Color::srgba(r, g, b, line.alpha[1] * opacity),
        );
    };
    // Give colored references depth ownership at intersections with ordinary grid lines.
    if axes {
        for axis in 0..2 {
            axis_segments(view, aspect, axis, &mut emit);
        }
    }
    if let Some(intensity) = grid {
        lines(view, |mut line| {
            line.alpha = line.alpha.map(|alpha| alpha * intensity);
            emit(line);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn colored_axis_geometry_continues_beyond_the_grid_patch() {
        for distance in [1e-6, 0.1, 6., 8., 80., 1e5] {
            for pitch in [0.01, 0.08, -0.08] {
                let view = View {
                    distance,
                    yaw: 3.12,
                    pitch,
                    ..Default::default()
                };
                let line = axis_line(&view, 1.6, 0).expect("the X axis crosses this shallow view");
                assert!(
                    line.a[0].abs().max(line.b[0].abs()) > f64::from(distance) * 100.,
                    "an axis must continue well beyond the old four-distance grid radius: {distance}, {pitch}"
                );
                assert_eq!(line.a[1], 0.);
                assert_eq!(line.b[1], 0.);
            }
        }
    }
    #[test]
    fn colored_axes_cover_visible_world_coordinates_across_projection_pan_and_zoom() {
        for orthographic in [false, true] {
            for distance in [1e-6, 0.1, 6., 8., 79.9, 1e5] {
                for aspect in [0.5, 1., 1.8, 3.2] {
                    for (yaw, pitch) in [
                        (3.12, 0.01),
                        (-0.95, 0.48),
                        (0.2, -0.08),
                        (0., std::f32::consts::FRAC_PI_2),
                    ] {
                        let view = View {
                            distance,
                            yaw,
                            pitch,
                            orthographic,
                            pivot: [f64::from(distance) * 2., f64::from(distance) * -0.4, 0.],
                            ..Default::default()
                        };
                        let transform = view.transform();
                        let inverse = transform.rotation.inverse();
                        let [near, far] = view.clip_depths();
                        for axis in 0..2 {
                            let segment = axis_line(&view, aspect, axis);
                            if let Some(line) = segment {
                                assert!(line.a.iter().chain(line.b.iter()).all(|v| v.is_finite()));
                                assert_eq!(line.alpha, [1., 1.]);
                            }
                            for factor in
                                [-1000., -100., -10., -4., -1., 0., 1., 4., 10., 100., 1000.]
                            {
                                let t = f64::from(distance) * factor;
                                let mut point = [0.; 3];
                                point[axis] = t;
                                let camera =
                                    inverse * (crate::camera::point(point) - transform.translation);
                                let depth = -camera.z;
                                if depth <= near || depth >= far {
                                    continue;
                                }
                                let height = if orthographic {
                                    view.distance * crate::camera::VERTICAL_FACTOR * 0.5
                                } else {
                                    depth * (std::f32::consts::PI / 8.).tan()
                                };
                                let ndc = camera.truncate() / height;
                                if f64::from(ndc.x).abs() < aspect * 0.99 && ndc.y.abs() < 0.99 {
                                    let line = segment.expect("a visible world-axis point cannot disappear when panning or changing density");
                                    let tolerance = f64::from(distance) * 0.001;
                                    assert!(
                                        t >= line.a[axis] - tolerance
                                            && t <= line.b[axis] + tolerance
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn axis_haze_is_grounded_continuous_and_independent_of_density() {
        for distance in [1e-6, 0.1, 6., 8., 80., 1e5] {
            let view = View {
                distance,
                ..Default::default()
            };
            let d = f64::from(distance);
            assert_eq!(axis_opacity(&view, [d, 0., 0.]), 1.);
            assert!(axis_opacity(&view, [3. * d, 0., 0.]) > 0.3);
            assert!(axis_opacity(&view, [4. * d, 0., 0.]) < 0.07);
            assert!(axis_opacity(&view, [6. * d, 0., 0.]) < 0.001);
            let mut previous: Option<Line> = None;
            let mut count = 0;
            axis_segments(&view, 1.6, 0, |line| {
                assert_eq!(line.a[2], 0.);
                assert_eq!(line.b[2], 0.);
                assert!(line.alpha.iter().all(|a| (0. ..=1.).contains(a)));
                if let Some(prev) = previous {
                    assert_eq!(prev.b, line.a);
                    assert_eq!(prev.alpha[1], line.alpha[0]);
                }
                previous = Some(line);
                count += 1;
            });
            assert!(count > 0 && count <= 130);
            let before = View {
                distance: distance * (1. - 1e-5),
                ..view.clone()
            };
            let after = View {
                distance: distance * (1. + 1e-5),
                ..view
            };
            let point = [3.5 * d, 0., 0.];
            assert!((axis_opacity(&before, point) - axis_opacity(&after, point)).abs() < 0.001);
        }
    }
    #[test]
    fn grid_density_and_extent_do_not_jump_at_zoom_thresholds() {
        for boundary in [0.000008, 0.0008, 0.8, 8., 80., 8000.] {
            let sample = |distance: f32| {
                let mut result = Vec::new();
                lines(
                    &View {
                        distance,
                        ..Default::default()
                    },
                    |line| {
                        if line.a[0] != line.b[0] && line.alpha[0] == line.alpha[1] {
                            result.push(line);
                        }
                    },
                );
                result
            };
            let before = sample(boundary * (1. - 1e-5));
            let after = sample(boundary * (1. + 1e-5));
            for line in before.iter().filter(|line| line.alpha[0] > 0.001) {
                let next = after
                    .iter()
                    .find(|next| (next.a[1] - line.a[1]).abs() < f64::from(boundary) * 1e-7)
                    .expect(
                        "visible lines must retain their world coordinate across a density change",
                    );
                assert!((line.alpha[0] - next.alpha[0]).abs() < 0.001);
                assert!((line.a[0] - next.a[0]).abs() < f64::from(boundary) * 0.001);
            }
        }
    }
    #[test]
    fn grid_is_bounded_and_anchored_while_zooming_and_panning_across_scales() {
        for distance in [1e-6, 0.1, 6., 8., 79.9, 1e5] {
            let view = View {
                distance,
                pivot: [13.2, -4.3, 0.],
                ..Default::default()
            };
            let mut count = 0;
            lines(&view, |line| {
                count += 1;
                assert!(line.a.iter().chain(line.b.iter()).all(|v| v.is_finite()));
                assert!(line.alpha.iter().all(|a| (0. ..=1.).contains(a)));
                assert_eq!(line.a[2], 0.);
                assert_eq!(line.b[2], 0.);
                assert!(line.a[0] == line.b[0] || line.a[1] == line.b[1]);
            });
            assert!(
                count > 0 && count < 5000,
                "bounded grid work at {distance}: {count}"
            );
        }
    }
}
