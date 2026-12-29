//! Planar profiles in metres. The closing edge is implicit.
use super::{Mesh, SEGMENTS};
use glam::{DVec2, DVec3};
use std::f64::consts::TAU;

#[derive(Clone, Debug)]
pub struct Profile {
    points: Vec<DVec2>,
    caps: Vec<[u32; 3]>,
}

pub const MAX_POINTS: usize = 128;

fn turn(a: DVec2, b: DVec2, c: DVec2) -> f64 {
    (b - a).perp_dot(c - a)
}

fn crosses(a: DVec2, b: DVec2, c: DVec2, d: DVec2, eps: f64) -> bool {
    if (a.max(b).min(c.max(d)) - a.min(b).max(c.min(d))).min_element() < -eps.sqrt() {
        return false;
    }
    let same_side = |x: f64, y: f64| x.min(y) > eps || x.max(y) < -eps;
    !same_side(turn(a, b, c), turn(a, b, d)) && !same_side(turn(c, d, a), turn(c, d, b))
}

impl Profile {
    pub fn rectangle(width: f64, height: f64) -> Result<Self, String> {
        if width <= 0. || height <= 0. {
            return Err("Both dimensions must be positive.".into());
        }
        let (x, y) = (width / 2., height / 2.);
        Self::polygon(&[[-x, -y], [x, -y], [x, y], [-x, y]])
    }
    pub fn circle(radius: f64) -> Result<Self, String> {
        if radius <= 0. {
            return Err("Choose a positive radius.".into());
        }
        let points = (0..SEGMENTS)
            .map(|i| {
                let (s, c) = (TAU * f64::from(i) / f64::from(SEGMENTS)).sin_cos();
                [radius * c, radius * s]
            })
            .collect::<Vec<_>>();
        Self::polygon(&points)
    }

    pub fn polygon(input: &[[f64; 2]]) -> Result<Self, String> {
        if !(3..=MAX_POINTS).contains(&input.len()) {
            return Err(format!(
                "Draw a closed profile with 3 to {MAX_POINTS} corners."
            ));
        }
        let mut points = input
            .iter()
            .copied()
            .map(DVec2::from_array)
            .collect::<Vec<_>>();
        if points
            .iter()
            .any(|p| !p.is_finite() || p.abs().max_element() > 1e4)
        {
            return Err("Use finite profile coordinates within 10 km.".into());
        }
        let n = points.len();
        let scale = points
            .iter()
            .map(|p| p.distance(points[0]))
            .fold(0., f64::max);
        let eps = scale.powi(2) * 1e-12;
        let mut area = 0.;
        for i in 0..n {
            let a = points[i];
            let b = points[(i + 1) % n];
            if a.distance(b) < 1e-7 || turn(a, b, points[(i + 2) % n]).abs() <= eps {
                return Err("Remove repeated points or corners lying on a straight line.".into());
            }
            area += turn(points[0], a, b);
            for j in (i + 2)..n {
                if (j + 1) % n != i && crosses(a, b, points[j], points[(j + 1) % n], eps) {
                    return Err("The profile crosses itself. Move or remove a corner.".into());
                }
            }
        }
        if area.abs() <= eps {
            return Err("The profile needs an enclosed area.".into());
        }
        if area < 0. {
            points.reverse();
        }
        // Ear clipping keeps concave profiles simple and the cap triangulation deterministic.
        let mut remaining = (0..n).collect::<Vec<_>>();
        let mut caps = Vec::with_capacity(n - 2);
        while remaining.len() > 2 {
            let count = remaining.len();
            let ear = (0..count)
                .find_map(|i| {
                    let indices = [
                        remaining[(i + count - 1) % count],
                        remaining[i],
                        remaining[(i + 1) % count],
                    ];
                    let [a, b, c] = indices.map(|k| points[k]);
                    if turn(a, b, c) <= eps {
                        return None;
                    }
                    let occupied = remaining.iter().any(|k| {
                        if indices.contains(k) {
                            return false;
                        }
                        let p = points[*k];
                        turn(a, b, p) >= -eps && turn(b, c, p) >= -eps && turn(c, a, p) >= -eps
                    });
                    (!occupied).then_some((i, indices.map(|k| k as u32)))
                })
                .ok_or("Simplify this profile before creating a solid.")?;
            remaining.remove(ear.0);
            caps.push(ear.1);
        }
        Ok(Self { points, caps })
    }

    /// The local Z interval determines forward, reverse and symmetric extrusion.
    pub fn extrude(&self, from: f64, to: f64) -> Result<Mesh, String> {
        if !from.is_finite() || !to.is_finite() || (to - from).abs() < 1e-7 {
            return Err("Enter a nonzero extrusion distance.".into());
        }
        let n = self.points.len() as u32;
        let vertices = [from.min(to), from.max(to)]
            .into_iter()
            .flat_map(|z| self.points.iter().map(move |p| p.extend(z)))
            .collect();
        let mut faces = Vec::new();
        for &[a, b, c] in &self.caps {
            faces.extend([[c, b, a], [a + n, b + n, c + n]]);
        }
        for i in 0..n {
            let j = (i + 1) % n;
            faces.extend([[i, j, j + n], [i, j + n, i + n]]);
        }
        Mesh::new(vertices, faces)
    }

    /// Revolve radius/height pairs about the local Z axis. A radius of zero
    /// shares one vertex across all slices, keeping the poles watertight.
    pub fn revolve(&self, offset: f64, radians: f64) -> Result<Mesh, String> {
        if !radians.is_finite() || radians <= 0. || radians > TAU {
            return Err("Use an angle greater than 0° and at most 360°.".into());
        }
        if radians < 1e-6 {
            return Err("Increase the angle. This sweep is too small to form a solid.".into());
        }
        if !offset.is_finite() {
            return Err("Enter a finite offset from the axis.".into());
        }
        let steps = (f64::from(SEGMENTS) * radians / TAU).ceil().max(1.) as usize;
        let closed = radians == TAU;
        let mut vertices = Vec::new();
        let mut rings: Vec<Vec<u32>> = Vec::new();
        for index in 0..=steps {
            if index == steps && closed {
                rings.push(rings[0].clone());
                break;
            }
            let (s, c) = (radians * index as f64 / steps as f64).sin_cos();
            let mut ring = Vec::new();
            for (i, p) in self.points.iter().enumerate() {
                let r = p.x + offset;
                if r < -1e-10 {
                    return Err("Move the profile to one side of the axis before revolving.".into());
                }
                if r.abs() < 1e-10 && index > 0 {
                    ring.push(rings[0][i]);
                } else {
                    ring.push(vertices.len() as u32);
                    vertices.push(DVec3::new(r.max(0.) * c, r.max(0.) * s, p.y));
                }
            }
            rings.push(ring);
        }
        let mut faces = Vec::new();
        if !closed {
            for &[a, b, c] in &self.caps {
                faces.push([a, b, c]);
                faces.push([c, b, a].map(|i| rings[steps][i as usize]));
            }
        }
        let n = self.points.len();
        for pair in rings.windows(2) {
            for i in 0..n {
                let j = (i + 1) % n;
                let [a, b, c, d] = [pair[0][i], pair[1][i], pair[1][j], pair[0][j]];
                if a != b {
                    faces.push([a, b, c]);
                }
                if c != d {
                    faces.push([a, c, d]);
                }
            }
        }
        Mesh::new(vertices, faces)
    }
}
