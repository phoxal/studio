use std::collections::BTreeMap;

use nalgebra::{Unit, UnitQuaternion, Vector3};

use super::{
    ANGLE_EPSILON, Boundary, CadContour, CadContourSegment, CadLength, CadProfile, LENGTH_EPSILON,
    SolidSection, box_section, circle, coordinate, offset_frame, polygon, rotation, round_section,
};
use crate::{
    sketch::CutoutFit,
    source::{
        CadBase, CadGeometry, CadHoleDepth, CadMirrorPlane, CadOperation, CadPlane, CadRepetition,
        CadSweep, CadSweepOperation, Pose,
    },
};

const STOCK: &str = "This CAD base does not support a linked section on this plane.";
const FEATURE: &str = "This section crosses CAD features that cannot be linked.";
const BOUNDARY: &str = "Linking requires separate closed outlines for the Solid and its openings.";

pub(super) fn section(
    cad: &CadGeometry,
    origin: Vector3<f64>,
    normal: Vector3<f64>,
    to_sketch: impl Fn(Vector3<f64>) -> [f64; 2],
) -> Result<SolidSection, &'static str> {
    let (mut region, axial_endpoints) = match &cad.base {
        CadBase::Box { size, .. } => {
            let axis = normal.abs().iamax();
            (
                SolidSection {
                    exterior: box_section(*size, origin, normal, &to_sketch)?,
                    cutouts: vec![],
                },
                [-size[axis] / 2., size[axis] / 2.],
            )
        }
        CadBase::Cylinder { radius, length, .. } => (
            SolidSection {
                exterior: round_section(
                    *radius,
                    length / 2.,
                    false,
                    normal,
                    normal.dot(&origin),
                    &to_sketch,
                )?,
                cutouts: vec![],
            },
            [-length / 2., length / 2.],
        ),
        CadBase::Sweep { sweep, .. } => extrusion(sweep, origin, normal, &to_sketch)?,
        CadBase::Step { .. } => return Err(STOCK),
    };
    let exterior = Boundary::new(&region.exterior).ok_or(BOUNDARY)?;
    let mut holes = BTreeMap::new();
    for feature in cad.active_features() {
        let mut add = |bore: Bore| -> Result<(), &'static str> {
            if let Some(outline) = bore.section(origin, normal, &to_sketch)? {
                let boundary = Boundary::new(&outline).ok_or(BOUNDARY)?;
                match exterior.cutout_fit(&boundary, &region.cutouts) {
                    CutoutFit::Fits => region.cutouts.push(outline),
                    CutoutFit::AtLimit => return Err("The section has too many openings to link."),
                    CutoutFit::Outside | CutoutFit::OverlapsCutout => return Err(BOUNDARY),
                }
            }
            Ok(())
        };
        match &feature.operation {
            CadOperation::Hole {
                side,
                center,
                diameter,
                depth,
            } => {
                let outward = Vector3::from(side.vector());
                if !parallel(outward, normal) {
                    return Err(FEATURE);
                }
                let axis = outward.abs().iamax();
                let [a, b] = side.plane_indices();
                let [x, y] = center.metres();
                let mut entry = Vector3::zeros();
                entry[a] = x;
                entry[b] = y;
                entry[axis] = axial_endpoints[usize::from(outward[axis] > 0.)];
                let bore = Bore {
                    entry,
                    direction: -outward,
                    radius: diameter.metres() / 2.,
                    depth: match depth {
                        CadHoleDepth::Through => None,
                        CadHoleDepth::Blind(length) => Some(length.metres()),
                    },
                };
                add(bore)?;
                holes.insert(feature.id(), bore);
            }
            CadOperation::Repeat { source, placement } => {
                holes.get(source).ok_or(FEATURE)?.copies(placement, add)?;
            }
            _ => return Err(FEATURE),
        }
    }
    Ok(region)
}

pub(super) fn extrude_frame(sweep: &CadSweep) -> Option<(Pose, f64)> {
    let CadSweepOperation::Extrude { depth, symmetric } = &sweep.operation else {
        return None;
    };
    let sketch = sweep.evaluated_sketch();
    let depth = depth.metres();
    let start = if *symmetric { -depth / 2. } else { 0. };
    Some((
        offset_frame(sketch.plane.frame(), sketch.offset.metres() + start),
        depth,
    ))
}

fn extrusion(
    sweep: &CadSweep,
    origin: Vector3<f64>,
    normal: Vector3<f64>,
    to_sketch: &impl Fn(Vector3<f64>) -> [f64; 2],
) -> Result<(SolidSection, [f64; 2]), &'static str> {
    let (frame, depth) = extrude_frame(sweep).ok_or(STOCK)?;
    let sketch = sweep.evaluated_sketch();
    let base = Vector3::from(frame.position);
    let orientation = rotation(frame);
    let axis = orientation * Vector3::z();
    if !parallel(axis, normal) {
        return Err("Linking an extrusion requires a Sketch plane parallel to its base.");
    }
    let height = (origin - base).dot(&axis);
    if height < depth.min(0.) - LENGTH_EPSILON || height > depth.max(0.) + LENGTH_EPSILON {
        return Err("The plane does not cut a closed profile in this Solid.");
    }
    let map = |[x, y]: [f64; 2]| to_sketch(base + orientation * Vector3::new(x, y, height));
    let axial = axis.abs().iamax();
    let start = base[axial];
    let end = start + axis[axial] * depth;
    Ok((
        SolidSection {
            exterior: transform(&sketch.profile, map)?,
            cutouts: sketch
                .cutouts
                .iter()
                .map(|cutout| transform(cutout, map))
                .collect::<Result<_, _>>()?,
        },
        [start.min(end), start.max(end)],
    ))
}

fn transform(
    profile: &CadProfile,
    map: impl Fn([f64; 2]) -> [f64; 2],
) -> Result<CadProfile, &'static str> {
    let metres = |point: &[CadLength; 2]| point.each_ref().map(CadLength::metres);
    match profile {
        CadProfile::Circle { center, diameter } => {
            circle(map(metres(center)), diameter.metres() / 2.)
        }
        CadProfile::Rectangle { center, size } => {
            let [x, y] = metres(center);
            let [w, h] = metres(size).map(|value| value / 2.);
            polygon(
                [
                    [x - w, y - h],
                    [x + w, y - h],
                    [x + w, y + h],
                    [x - w, y + h],
                ]
                .map(map)
                .to_vec(),
            )
        }
        CadProfile::Polygon(points) => polygon(points.iter().map(|p| map(metres(p))).collect()),
        CadProfile::Contour(contour) => {
            let segments = contour
                .evaluated_segments()
                .map(|(start, through)| {
                    Ok(CadContourSegment::unconstrained(
                        coordinate(map(start))?,
                        through.map(|p| coordinate(map(p))).transpose()?,
                    ))
                })
                .collect::<Result<_, &'static str>>()?;
            CadContour::new(segments)
                .map(CadProfile::Contour)
                .map_err(|_| BOUNDARY)
        }
    }
}

fn parallel(a: Vector3<f64>, b: Vector3<f64>) -> bool {
    a.cross(&b).norm() < ANGLE_EPSILON
}

#[derive(Clone, Copy)]
struct Bore {
    entry: Vector3<f64>,
    direction: Vector3<f64>,
    radius: f64,
    depth: Option<f64>,
}

impl Bore {
    fn section(
        self,
        origin: Vector3<f64>,
        normal: Vector3<f64>,
        to_sketch: &impl Fn(Vector3<f64>) -> [f64; 2],
    ) -> Result<Option<CadProfile>, &'static str> {
        if !parallel(self.direction, normal) {
            return Err(FEATURE);
        }
        let travel = (origin - self.entry).dot(&self.direction);
        if let Some(depth) = self.depth {
            // Match the exact worker's cutter extension beyond the entry face.
            let start = -(0.001_f64.max(depth * 1e-6));
            if (travel - start).abs() <= LENGTH_EPSILON || (travel - depth).abs() <= LENGTH_EPSILON
            {
                return Err("Move the Sketch plane away from the floor of the bore to link it.");
            }
            if travel < start || travel > depth {
                return Ok(None);
            }
        }
        circle(to_sketch(self.entry + self.direction * travel), self.radius).map(Some)
    }

    fn copies(
        self,
        placement: &CadRepetition,
        mut add: impl FnMut(Bore) -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        match placement {
            CadRepetition::Mirror { plane, offset } => {
                let (normal, distance) = match plane {
                    CadMirrorPlane::Principal(plane) => (
                        match plane {
                            CadPlane::Xy => Vector3::z(),
                            CadPlane::Xz => Vector3::y(),
                            CadPlane::Yz => Vector3::x(),
                        },
                        0.,
                    ),
                    CadMirrorPlane::Face { normal, distance_m } => {
                        (Vector3::from(normal.vector()), *distance_m)
                    }
                };
                let reflect = |vector: Vector3<f64>| vector - 2. * vector.dot(&normal) * normal;
                add(Self {
                    entry: reflect(self.entry) + 2. * (distance + offset.metres()) * normal,
                    direction: reflect(self.direction),
                    ..self
                })?;
            }
            CadRepetition::Linear {
                axis,
                count,
                spacing,
                second,
            } => {
                let column_step = Vector3::from(axis.direction().vector()) * spacing.metres();
                let (rows, row_step) = second.as_ref().map_or((1, Vector3::zeros()), |second| {
                    (
                        second.count,
                        Vector3::from(second.axis.direction().vector()) * second.spacing.metres(),
                    )
                });
                for row in 0..rows {
                    for column in u8::from(row == 0)..*count {
                        add(Self {
                            entry: self.entry
                                + column_step * f64::from(column)
                                + row_step * f64::from(row),
                            ..self
                        })?;
                    }
                }
            }
            CadRepetition::Circular {
                axis,
                count,
                center,
                angle,
            } => {
                let axis = Unit::new_normalize(Vector3::from(axis.direction().vector()));
                let center = Vector3::from(*center);
                let angle = angle.radians();
                let intervals = if angle.abs() == std::f64::consts::TAU {
                    *count
                } else {
                    count - 1
                };
                for i in 1..*count {
                    let rotation = UnitQuaternion::from_axis_angle(
                        &axis,
                        angle * f64::from(i) / f64::from(intervals),
                    );
                    add(Self {
                        entry: center + rotation * (self.entry - center),
                        direction: rotation * self.direction,
                        ..self
                    })?;
                }
            }
        }
        Ok(())
    }
}
