use nalgebra::Vector3;

use super::{SolidSection, cad::extrude_frame, offset_frame, rotation, solid_section};
use crate::{
    model::Axis,
    source::{CadBase, Geometry, Pose},
};

/// A planar side of the current stock or an end of an authored extrusion.
/// Its position is rebuilt from the Solid instead of a stored pick coordinate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SketchProjectedFace {
    Side(Axis),
    ExtrusionStart,
    ExtrusionEnd,
}

impl SketchProjectedFace {
    const CANDIDATES: [Self; 8] = [
        Self::Side(Axis::PositiveX),
        Self::Side(Axis::NegativeX),
        Self::Side(Axis::PositiveY),
        Self::Side(Axis::NegativeY),
        Self::Side(Axis::PositiveZ),
        Self::Side(Axis::NegativeZ),
        Self::ExtrusionStart,
        Self::ExtrusionEnd,
    ];

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "extrusion-start" => Some(Self::ExtrusionStart),
            "extrusion-end" => Some(Self::ExtrusionEnd),
            side => Axis::parse(side).map(Self::Side),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Side(side) => side.name(),
            Self::ExtrusionStart => "extrusion-start",
            Self::ExtrusionEnd => "extrusion-end",
        }
    }

    fn local_plane(self, geometry: &Geometry) -> Option<(Vector3<f64>, Vector3<f64>)> {
        let stock_side = |side: Axis, half_extent| {
            let normal = Vector3::from(side.vector());
            (normal * half_extent, normal)
        };
        match (self, geometry) {
            (Self::Side(side), Geometry::Box(size)) => {
                let axis = Vector3::from(side.vector()).abs().iamax();
                Some(stock_side(side, size[axis] / 2.))
            }
            (
                Self::Side(side @ (Axis::PositiveZ | Axis::NegativeZ)),
                Geometry::Cylinder { length, .. },
            ) => Some(stock_side(side, length / 2.)),
            (_, Geometry::Cad(cad)) => match (&cad.base, self) {
                (CadBase::Box { size, .. }, Self::Side(side)) => {
                    let axis = Vector3::from(side.vector()).abs().iamax();
                    Some(stock_side(side, size[axis] / 2.))
                }
                (
                    CadBase::Cylinder { length, .. },
                    Self::Side(side @ (Axis::PositiveZ | Axis::NegativeZ)),
                ) => Some(stock_side(side, length / 2.)),
                (CadBase::Sweep { sweep, .. }, Self::ExtrusionStart | Self::ExtrusionEnd) => {
                    let (frame, depth) = extrude_frame(sweep)?;
                    let normal = rotation(frame) * Vector3::z();
                    let origin = Vector3::from(frame.position);
                    Some(match self {
                        Self::ExtrusionStart => (origin, -depth.signum() * normal),
                        _ => (origin + normal * depth, depth.signum() * normal),
                    })
                }
                _ => None,
            },
            _ => None,
        }
    }

    pub(super) fn project(
        self,
        geometry: &Geometry,
        solid: Pose,
        sketch: Pose,
    ) -> Result<SolidSection, &'static str> {
        let (origin, normal) = self
            .local_plane(geometry)
            .ok_or("The source Solid no longer has the referenced face.")?;
        let orientation = rotation(solid);
        let sketch_normal = rotation(sketch) * Vector3::z();
        if sketch_normal.cross(&(orientation * normal)).norm() > super::ANGLE_EPSILON {
            return Err("The source face is no longer parallel to the Sketch.");
        }
        let world_origin = Vector3::from(solid.position) + orientation * origin;
        let offset = sketch_normal.dot(&(world_origin - Vector3::from(sketch.position)));
        solid_section(geometry, solid, offset_frame(sketch, offset))
    }
}

/// Identify an authored face from the exact picked surface in the Component frame.
pub fn identify_projected_face(
    geometry: &Geometry,
    solid: Pose,
    picked: Pose,
) -> Option<SketchProjectedFace> {
    let inverse = rotation(solid).inverse();
    let origin = inverse * (Vector3::from(picked.position) - Vector3::from(solid.position));
    let normal = inverse * (rotation(picked) * Vector3::z());
    SketchProjectedFace::CANDIDATES.into_iter().find(|face| {
        face.local_plane(geometry).is_some_and(|(point, axis)| {
            axis.dot(&normal) >= 1. - 1e-10 && axis.dot(&(origin - point)).abs() <= 1e-8
        })
    })
}
