//! Exact associative sections and face projections in Component coordinates.
mod cad;
mod face;
use super::{
    Assembly, CadContour, CadContourSegment, CadLength, CadProfile, ComponentSketch, Geometry, Pose,
};
use crate::{model::identity::ObjectId, sketch::Boundary};
pub use face::{SketchProjectedFace, identify_projected_face};
use nalgebra::{Quaternion, UnitQuaternion, Vector3};

const LENGTH_EPSILON: f64 = 1e-10;
const ANGLE_EPSILON: f64 = 1e-10;

#[derive(Clone, Debug, PartialEq)]
pub struct SketchSectionLink {
    pub solid: ObjectId,
    pub face: Option<SketchProjectedFace>,
    /// Resolution diagnostic for a saved link whose outline cannot currently rebuild.
    pub problem: Option<String>,
}

impl SketchSectionLink {
    pub fn resolve(
        &self,
        geometry: &Geometry,
        solid: Pose,
        sketch: Pose,
    ) -> Result<SolidSection, &'static str> {
        match self.face {
            Some(face) => face.project(geometry, solid, sketch),
            None => solid_section(geometry, solid, sketch),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SolidSection {
    pub exterior: CadProfile,
    pub cutouts: Vec<CadProfile>,
}

impl Assembly {
    /// A Solid cannot provide an intersection to a Sketch from which it is built.
    pub fn solid_depends_on_sketch(&self, solid: &ObjectId, sketch: &ObjectId) -> bool {
        let mut pending = vec![solid];
        let mut visited = std::collections::BTreeSet::new();
        while let Some(id) = pending.pop() {
            if !visited.insert(id) {
                continue;
            }
            if let Some(Geometry::Cad(cad)) = self
                .solids
                .iter()
                .find(|solid| &solid.id == id)
                .map(|solid| &solid.geometry)
            {
                if cad.uses_sketch(sketch) {
                    return true;
                }
                for input in self
                    .sketches
                    .iter()
                    .filter(|input| cad.uses_sketch(&input.id))
                {
                    pending.extend(input.profiles.iter().filter_map(|profile| {
                        profile.section.as_ref().map(|section| &section.solid)
                    }));
                }
            }
        }
        false
    }
}

impl ComponentSketch {
    /// The first saved outline that needs a replacement source or detachment.
    pub fn unavailable_section(&self) -> Option<&str> {
        self.profiles
            .iter()
            .find_map(|profile| profile.section.as_ref()?.problem.as_deref())
    }

    pub(super) fn section_problem<'a>(
        &'a self,
        profile: &'a super::SketchProfile,
    ) -> Option<&'a str> {
        // Offsets can use a linked outline as input. A sweep of such an offset
        // must never rebuild from the saved repair outline if that link broke.
        std::iter::once(None)
            .chain((0..profile.cutouts.len()).map(Some))
            .find_map(|cutout| self.boundary_section_problem(&profile.id, cutout))
    }

    fn boundary_section_problem<'a>(
        &'a self,
        mut owner: &'a ObjectId,
        mut cutout: Option<usize>,
    ) -> Option<&'a str> {
        for _ in 0..=self.offsets.len() {
            if let Some(link) = self
                .profiles
                .iter()
                .find(|p| &p.id == owner)
                .and_then(|p| p.section.as_ref())
            {
                return link.problem.as_deref();
            }
            let source = &self
                .offsets
                .iter()
                .find(|relation| {
                    &relation.target.owner == owner && relation.target.cutout == cutout
                })?
                .source;
            owner = &source.owner;
            cutout = source.cutout;
        }
        None
    }
}

/// Rebuild one closed section using the current Solid pose and Sketch plane.
pub fn solid_section(
    geometry: &Geometry,
    solid: Pose,
    sketch: Pose,
) -> Result<SolidSection, &'static str> {
    let solid_inverse = rotation(solid).inverse();
    let in_solid = solid_inverse * rotation(sketch);
    let origin = solid_inverse * (Vector3::from(sketch.position) - Vector3::from(solid.position));
    let normal = in_solid * Vector3::z();
    let to_sketch = |point: Vector3<f64>| {
        let local = in_solid.inverse() * (point - origin);
        [local.x, local.y]
    };
    let distance = normal.dot(&origin);
    let profile = match geometry {
        Geometry::Box(size) => box_section(*size, origin, normal, to_sketch)?,
        Geometry::Cad(geometry) => return cad::section(geometry, origin, normal, to_sketch),
        Geometry::Sphere(radius) => {
            let radius = chord_radius(*radius, distance)?;
            circle(to_sketch(normal * distance), radius)?
        }
        Geometry::Cylinder { radius, length } => {
            round_section(*radius, *length / 2., false, normal, distance, to_sketch)?
        }
        Geometry::Capsule { radius, length } => round_section(
            *radius,
            length / 2. - radius,
            true,
            normal,
            distance,
            to_sketch,
        )?,
        _ => {
            return Err("Linking is unavailable for imported Solid geometry.");
        }
    };
    Boundary::new(&profile)
        .map(|_| SolidSection {
            exterior: profile,
            cutouts: vec![],
        })
        .ok_or("The Solid does not enclose a usable profile on this Sketch plane.")
}

pub(super) fn rotation(pose: Pose) -> UnitQuaternion<f64> {
    let [x, y, z, w] = pose.rotation;
    UnitQuaternion::new_normalize(Quaternion::new(w, x, y, z))
}

pub(super) fn offset_frame(mut frame: Pose, offset: f64) -> Pose {
    frame.position =
        (Vector3::from(frame.position) + rotation(frame) * Vector3::z() * offset).into();
    frame
}

fn box_section(
    size: [f64; 3],
    origin: Vector3<f64>,
    normal: Vector3<f64>,
    to_sketch: impl Fn(Vector3<f64>) -> [f64; 2],
) -> Result<CadProfile, &'static str> {
    let corner = |index: usize| {
        Vector3::from(std::array::from_fn(|axis| {
            size[axis]
                * if (index & (1 << axis)) == 0 {
                    -0.5
                } else {
                    0.5
                }
        }))
    };
    let mut outline = Vec::new();
    for index in 0..8 {
        let start = corner(index);
        let from = normal.dot(&(start - origin));
        if from.abs() <= LENGTH_EPSILON {
            outline.push(to_sketch(start));
        }
        for axis in (0..3).filter(|axis| index & (1 << axis) == 0) {
            let end = corner(index | (1 << axis));
            let to = normal.dot(&(end - origin));
            if from.abs() > LENGTH_EPSILON && to.abs() > LENGTH_EPSILON && from * to < 0. {
                outline.push(to_sketch(start + (end - start) * (from / (from - to))));
            }
        }
    }
    if outline.len() < 3 {
        return Err("The plane does not cut a closed profile in this Solid.");
    }
    let len = outline.len() as f64;
    let center = outline
        .iter()
        .fold([0., 0.], |[x, y], p| [x + p[0] / len, y + p[1] / len]);
    outline.sort_by(|a, b| {
        let angle = |p: &[f64; 2]| (p[1] - center[1]).atan2(p[0] - center[0]);
        angle(a).total_cmp(&angle(b))
    });
    polygon(outline)
}

fn round_section(
    radius: f64,
    half_barrel: f64,
    capped: bool,
    normal: Vector3<f64>,
    distance: f64,
    to_sketch: impl Fn(Vector3<f64>) -> [f64; 2],
) -> Result<CadProfile, &'static str> {
    if normal.xy().norm() < ANGLE_EPSILON || (capped && half_barrel == 0.) {
        let axial = normal.z * distance;
        if capped && half_barrel == 0. {
            return circle(
                to_sketch(normal * distance),
                chord_radius(radius, distance)?,
            );
        }
        let outside = (axial.abs() - half_barrel).max(0.);
        if !capped && outside > LENGTH_EPSILON {
            return Err("The plane does not cut a closed profile in this Solid.");
        }
        return circle(
            to_sketch(Vector3::z() * axial),
            chord_radius(radius, outside)?,
        );
    }
    if normal.z.abs() >= ANGLE_EPSILON {
        return Err(
            "This linked section requires a plane parallel or perpendicular to the Solid axis.",
        );
    }
    let root = normal * distance;
    let side = Vector3::z().cross(&normal) * chord_radius(radius, distance)?;
    let axial = Vector3::z() * half_barrel;
    let corners = [
        root - side - axial,
        root + side - axial,
        root + side + axial,
        root - side + axial,
    ];
    if !capped {
        return polygon(corners.map(to_sketch).to_vec());
    }
    let cap = Vector3::z() * side.norm();
    let through = [
        Some(root - axial - cap),
        None,
        Some(root + axial + cap),
        None,
    ];
    let segments = corners
        .into_iter()
        .zip(through)
        .map(|(start, through)| {
            Ok(CadContourSegment::unconstrained(
                coordinate(to_sketch(start))?,
                through.map(|p| coordinate(to_sketch(p))).transpose()?,
            ))
        })
        .collect::<Result<_, &'static str>>()?;
    CadContour::new(segments)
        .map(CadProfile::Contour)
        .map_err(|_| "The Solid does not enclose a usable profile on this Sketch plane.")
}

fn chord_radius(radius: f64, distance: f64) -> Result<f64, &'static str> {
    let distance = distance.abs();
    if distance >= radius {
        return Err("The plane does not cut a closed profile in this Solid.");
    }
    Ok(((radius - distance) * (radius + distance)).sqrt())
}

fn circle(center: [f64; 2], radius: f64) -> Result<CadProfile, &'static str> {
    Ok(CadProfile::Circle {
        center: coordinate(center)?,
        diameter: length(2. * radius)?,
    })
}

fn polygon(points: Vec<[f64; 2]>) -> Result<CadProfile, &'static str> {
    if let [a, b, c, d] = points.as_slice()
        && [(a, b), (b, c), (c, d), (d, a)]
            .into_iter()
            .all(|(from, to)| {
                ((from[0] - to[0]).abs() <= LENGTH_EPSILON)
                    != ((from[1] - to[1]).abs() <= LENGTH_EPSILON)
            })
    {
        let min: [f64; 2] = std::array::from_fn(|axis| a[axis].min(c[axis]));
        let max: [f64; 2] = std::array::from_fn(|axis| a[axis].max(c[axis]));
        return Ok(CadProfile::Rectangle {
            center: coordinate(std::array::from_fn(|axis| {
                min[axis] + (max[axis] - min[axis]) * 0.5
            }))?,
            size: coordinate(std::array::from_fn(|axis| max[axis] - min[axis]))?,
        });
    }
    points
        .into_iter()
        .map(coordinate)
        .collect::<Result<_, _>>()
        .map(CadProfile::Polygon)
}

fn coordinate([x, y]: [f64; 2]) -> Result<[CadLength; 2], &'static str> {
    Ok([length(x)?, length(y)?])
}

fn length(value: f64) -> Result<CadLength, &'static str> {
    CadLength::literal_metres(value).ok_or("The section is outside the Sketch coordinate range.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::{CadBase, Definition, Edit, SourceDocument};

    fn component(document: &SourceDocument) -> &super::super::Assembly {
        let Definition::Assembly(component) = document.definition() else {
            panic!("expected Component");
        };
        component
    }

    #[test]
    fn a_solid_move_rebuilds_the_sketch_and_its_sweep_until_detached() {
        let source = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
  <sketch id="layout" label="Section Layout" plane="xy" offset="5 mm">
    <profile id="section" section_solid="stock"><circle diameter="11 mm"/></profile>
  </sketch>
  <solid id="stock" geometry="sphere" radius="0.01"/>
  <solid id="extruded" geometry="cad"><cad>
    <extrude id="base" sketch="layout" profile="section" depth="2 mm"/>
  </cad></solid>
  <primary body="stock"/>
</component>"#;
        let document = SourceDocument::parse(source).unwrap();
        assert!(document.is_valid(), "{:?}", document.issues());
        let solid = ObjectId::new("stock").unwrap();
        let sketch_profile = |document: &SourceDocument| {
            component(document).sketches[0].profiles[0].exterior.clone()
        };
        let move_solid = |document: &SourceDocument, position| {
            document
                .apply(&Edit::SetPose {
                    id: solid.clone(),
                    pose: Pose {
                        position,
                        ..Pose::default()
                    },
                })
                .unwrap()
        };
        let after = move_solid(&document, [0.023, -0.004, 0.005]);
        assert!(after.is_valid(), "{:?}", after.issues());
        let CadProfile::Circle { center, diameter } = sketch_profile(&after) else {
            panic!("expected circular section");
        };
        assert_eq!(center.each_ref().map(CadLength::metres), [0.023, -0.004]);
        assert_eq!(diameter.metres(), 0.02);
        let Geometry::Cad(cad) = &component(&after).solids[1].geometry else {
            panic!("expected CAD sweep");
        };
        let CadBase::Sweep { sweep, .. } = &cad.base else {
            panic!("expected CAD sweep");
        };
        assert_eq!(sweep.evaluated_sketch().profile, sketch_profile(&after));
        assert!(!after.removal_dependencies(&solid).is_empty());

        let impossible_move = Edit::SetPose {
            id: solid.clone(),
            pose: Pose {
                position: [0.023, -0.004, 0.05],
                ..Pose::default()
            },
        };
        let error = after.apply(&impossible_move).unwrap_err();
        assert!(
            error
                .message
                .contains("linked outline in Sketch Section Layout")
        );
        let broken = after
            .replace_source(&after.source().replace(
                "position=\"0.023 -0.004 0.005\"",
                "position=\"0.023 -0.004 0.05\"",
            ))
            .unwrap();
        assert!(!broken.is_valid());
        assert_eq!(component(&broken).solids.len(), 1);
        let mut sketch = component(&broken).sketches[0].clone();
        let profile = &mut sketch.profiles[0];
        assert!(profile.section.take().unwrap().problem.is_some());
        let CadProfile::Circle { diameter, .. } = &profile.exterior else {
            panic!("expected saved outline");
        };
        assert_eq!(diameter.metres(), 0.011);
        let recovered = broken.apply(&Edit::UpsertSketch(sketch)).unwrap();
        assert!(recovered.is_valid(), "{:?}", recovered.issues());
        assert!(!recovered.source().contains("section_solid"));
        let moved = move_solid(&recovered, [0.05, 0., 0.]);
        assert_eq!(sketch_profile(&moved), sketch_profile(&recovered));
    }

    #[test]
    fn a_linked_bracket_resolves_forward_inputs_and_rebuilds_every_bore() {
        let source = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
  <cad_parameter name="bore" value="5 mm"/>
  <sketch id="section" plane="xy" offset="3 mm">
    <profile id="perforated" section_solid="stock">
      <rectangle width="80 mm" height="50 mm"/>
      <cutout><circle x="-31 mm" y="-16 mm" diameter="5 mm"/></cutout>
    </profile>
  </sketch>
  <solid id="sweep" geometry="cad"><cad>
    <extrude id="base" sketch="section" profile="perforated" depth="4 mm"/>
  </cad></solid>
  <solid id="stock" geometry="cad"><cad>
    <extrude id="base" sketch="layout" profile="plate" depth="6 mm"/>
    <hole id="hole" sketch="layout" point="drill" side="+Z" diameter="bore" depth="through"/>
    <linear_pattern id="grid" feature="hole" axis="x" count="2" spacing="62 mm"
        second_axis="y" second_count="2" second_spacing="32 mm"/>
  </cad></solid>
  <sketch id="layout" plane="xy">
    <profile id="plate"><rectangle width="80 mm" height="50 mm"/></profile>
    <sketch_point id="drill" x="-31 mm" y="-16 mm"/>
  </sketch>
  <primary body="stock"/>
</component>"#;
        let document = SourceDocument::parse(source).unwrap();
        assert!(document.is_valid(), "{:?}", document.issues());
        let component_before = component(&document);
        assert_eq!(component_before.sketches[0].id.as_str(), "section");
        assert_eq!(component_before.sketches[1].id.as_str(), "layout");
        let stock = ObjectId::new("stock").unwrap();
        let layout = ObjectId::new("layout").unwrap();
        let section = ObjectId::new("section").unwrap();
        assert!(component_before.solid_depends_on_sketch(&stock, &layout));
        assert!(!component_before.solid_depends_on_sketch(&stock, &section));
        assert!(
            component_before.solid_depends_on_sketch(&ObjectId::new("sweep").unwrap(), &layout)
        );

        let changed = document
            .apply(&Edit::SetComponentCadParameter {
                name: "bore".into(),
                expression: "7 mm".into(),
            })
            .unwrap();
        let profile = &component(&changed).sketches[0].profiles[0];
        assert_eq!(profile.section.as_ref().unwrap().problem, None);
        let centers = [
            [-0.031, -0.016],
            [0.031, -0.016],
            [-0.031, 0.016],
            [0.031, 0.016],
        ];
        assert_eq!(profile.cutouts.len(), centers.len());
        for (cutout, expected) in profile.cutouts.iter().zip(centers) {
            let CadProfile::Circle { center, diameter } = cutout else {
                panic!("expected a bore")
            };
            assert_eq!(diameter.metres(), 0.007);
            assert!(center.iter().zip(expected).all(|(coordinate, value)| {
                (coordinate.metres() - value).abs() < LENGTH_EPSILON
            }));
        }
        let Geometry::Cad(cad) = &component(&changed).solids[0].geometry else {
            panic!("expected the receiving sweep");
        };
        let CadBase::Sweep { sweep, .. } = &cad.base else {
            panic!("expected an extrusion")
        };
        assert_eq!(sweep.evaluated_sketch().cutouts, profile.cutouts);

        let suppressed = changed
            .apply(&Edit::SetCadFeatureSuppressed {
                solid: stock,
                feature: ObjectId::new("grid").unwrap(),
                suppressed: true,
            })
            .unwrap();
        assert_eq!(
            component(&suppressed).sketches[0].profiles[0].cutouts.len(),
            1
        );
        let mut detached = component(&changed).sketches[0].clone();
        detached.profiles[0].section = None;
        let persisted = changed.apply(&Edit::UpsertSketch(detached)).unwrap();
        let stable = persisted
            .apply(&Edit::SetComponentCadParameter {
                name: "bore".into(),
                expression: "4 mm".into(),
            })
            .unwrap();
        assert_eq!(
            component(&stable).sketches[0].profiles[0].cutouts,
            profile.cutouts
        );

        let cyclic = document
            .replace_source(&source.replace(
                r#"sketch="layout" profile="plate""#,
                r#"sketch="section" profile="perforated""#,
            ))
            .unwrap();
        assert!(!cyclic.is_valid());
        let saved = &component(&cyclic).sketches[0].profiles[0];
        assert!(saved.section.as_ref().unwrap().problem.is_some());
        assert_eq!(saved.cutouts.len(), 1);
        assert!(component(&cyclic).solids.is_empty());
    }

    #[test]
    fn bores_are_exact_for_signed_axes_and_stop_at_the_blind_floor() {
        use crate::source::{CadPlane, CadSketchPlane};
        for (plane, side) in [
            (CadPlane::Xy, ["+Z", "-Z"]),
            (CadPlane::Xz, ["-Y", "+Y"]),
            (CadPlane::Yz, ["+X", "-X"]),
        ] {
            for (sign, side) in [1., -1.].into_iter().zip(side) {
                for (depth, expected) in [("through", [1, 1, 1]), ("4 mm", [0, 0, 1])] {
                    let source = format!(
                        r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
      <solid id="stock" geometry="cad"><cad><box id="base" size="0.04 0.04 0.04"/>
        <hole id="hole" center="0 0" diameter="5 mm" side="{side}" depth="{depth}"/>
      </cad></solid><primary body="stock"/>
    </component>"#
                    );
                    let document = SourceDocument::parse(&source).unwrap();
                    assert!(document.is_valid(), "{:?}", document.issues());
                    let stock = &component(&document).solids[0];
                    let frame = CadSketchPlane::Principal(plane).frame();
                    for (offset, holes) in [-0.018, 0., 0.018].into_iter().zip(expected) {
                        let section = solid_section(
                            &stock.geometry,
                            stock.pose,
                            offset_frame(frame, offset * sign),
                        )
                        .unwrap();
                        assert!(matches!(section.exterior, CadProfile::Rectangle { .. }));
                        assert_eq!(section.cutouts.len(), holes);
                        if let [CadProfile::Circle { diameter, .. }] = section.cutouts.as_slice() {
                            assert_eq!(diameter.metres(), 0.005);
                        }
                    }
                    if depth != "through" {
                        assert!(
                            solid_section(
                                &stock.geometry,
                                stock.pose,
                                offset_frame(frame, 0.016 * sign)
                            )
                            .is_err()
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn copied_bores_follow_their_datum_without_accepting_oblique_or_merged_cuts() {
        let cases = [
            (
                r#"<mirror id="copy" feature="hole" plane="yz" offset="-2 mm"/>"#,
                Some([0.006, -0.003]),
            ),
            (
                r#"<mirror id="copy" feature="hole" plane="1 0 0" plane_distance="2 mm" offset="-4 mm"/>"#,
                Some([0.006, -0.003]),
            ),
            (
                r#"<linear_pattern id="copy" feature="hole" axis="1 0 0" count="2" spacing="12 mm"/>"#,
                Some([0.002, -0.003]),
            ),
            (
                r#"<linear_pattern id="copy" feature="hole" axis="x" count="2" spacing="-8 mm"/>"#,
                Some([-0.018, -0.003]),
            ),
            (
                r#"<linear_pattern id="copy" feature="hole" axis="x" count="2" spacing="1 mm"/>"#,
                None,
            ),
            (
                r#"<circular_pattern id="copy" feature="hole" axis="z" count="2" angle="180 deg"/>"#,
                Some([0.010, 0.003]),
            ),
            (
                r#"<circular_pattern id="copy" feature="hole" axis="x" count="2" angle="90 deg"/>"#,
                None,
            ),
        ];
        for (copy, expected) in cases {
            let source = format!(
                r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
      <solid id="stock" geometry="cad"><cad><box id="base" size="0.05 0.05 0.04"/>
        <hole id="hole" center="-0.01 -0.003" diameter="5 mm" side="+Z" depth="through"/>
        {copy}
      </cad></solid><primary body="stock"/>
    </component>"#
            );
            let document = SourceDocument::parse(&source).unwrap();
            assert!(document.is_valid(), "{copy}: {:?}", document.issues());
            let stock = &component(&document).solids[0];
            let section = solid_section(&stock.geometry, stock.pose, Pose::default());
            if let Some(expected) = expected {
                let section = section.unwrap();
                assert_eq!(section.cutouts.len(), 2);
                let CadProfile::Circle { center, .. } = &section.cutouts[1] else {
                    panic!("expected a bore");
                };
                assert!(
                    center.iter().zip(expected).all(|(coordinate, value)| {
                        (coordinate.metres() - value).abs() < LENGTH_EPSILON
                    }),
                    "{copy}: {center:?}"
                );
            } else {
                assert!(section.is_err(), "{copy}");
            }
        }
    }

    #[test]
    fn stock_face_projection_identifies_both_sides_of_every_box_axis() {
        use crate::{
            model::Axis,
            source::{CadPlane, CadSketchPlane},
        };
        let geometry = Geometry::Box([0.048, 0.032, 0.040]);
        let orientation = UnitQuaternion::from_axis_angle(&Vector3::z_axis(), 0.71);
        let solid = Pose {
            position: [0.023, -0.02, 0.011],
            rotation: orientation.coords.into(),
        };
        for (plane, sides, half_extent, expected) in [
            (
                CadPlane::Xy,
                [Axis::PositiveZ, Axis::NegativeZ],
                0.020,
                [0.048, 0.032],
            ),
            (
                CadPlane::Xz,
                [Axis::NegativeY, Axis::PositiveY],
                0.016,
                [0.048, 0.040],
            ),
            (
                CadPlane::Yz,
                [Axis::PositiveX, Axis::NegativeX],
                0.024,
                [0.032, 0.040],
            ),
        ] {
            let frame = CadSketchPlane::Principal(plane).frame();
            let oriented = Pose {
                position: solid.position,
                rotation: (orientation * rotation(frame)).coords.into(),
            };
            for (sign, side) in [1., -1.].into_iter().zip(sides) {
                let mut picked = offset_frame(oriented, sign * half_extent);
                if sign < 0. {
                    picked.rotation = (rotation(picked)
                        * UnitQuaternion::from_axis_angle(
                            &Vector3::x_axis(),
                            std::f64::consts::PI,
                        ))
                    .coords
                    .into();
                }
                let face = identify_projected_face(&geometry, solid, picked);
                assert_eq!(face, Some(SketchProjectedFace::Side(side)));
                let linked = SketchSectionLink {
                    solid: ObjectId::new("stock").unwrap(),
                    face,
                    problem: None,
                };
                let distant = offset_frame(oriented, 0.12);
                assert!(solid_section(&geometry, solid, distant).is_err());
                let section = linked.resolve(&geometry, solid, distant).unwrap();
                let CadProfile::Rectangle { size, .. } = section.exterior else {
                    panic!("expected a rectangular projection");
                };
                assert!(size.iter().zip(expected).all(|(value, expected)| {
                    (value.metres() - expected).abs() < LENGTH_EPSILON
                }));
            }
            assert!(identify_projected_face(&geometry, solid, oriented).is_none());
        }
    }

    #[test]
    fn linked_projection_distinguishes_extrusion_ends_and_protects_dependent_solids() {
        let source = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
  <cad_parameter name="width" value="60 mm"/>
  <cad_parameter name="bore" value="5 mm"/>
  <sketch id="near" label="Visible End" plane="xy" offset="40 mm">
    <profile id="outline" section_solid="stock" section_face="extrusion-end">
      <rectangle width="60 mm" height="50 mm"/>
      <cutout><circle diameter="5 mm"/></cutout>
    </profile>
  </sketch>
  <sketch id="far" plane="xy" offset="-40 mm">
    <profile id="outline" section_solid="stock" section_face="extrusion-start">
      <rectangle width="60 mm" height="50 mm"/>
    </profile>
  </sketch>
  <sketch id="base" plane="xy">
    <profile id="plate"><rectangle width="width" height="50 mm"/></profile>
  </sketch>
  <solid id="coupon" geometry="cad"><cad>
    <extrude id="base" sketch="near" profile="outline" depth="5 mm"/>
  </cad></solid>
  <solid id="stock" geometry="cad"><cad>
    <extrude id="base" sketch="base" profile="plate" depth="12 mm"/>
    <hole id="bore" side="+Z" center="0 0" diameter="bore" depth="3 mm"/>
  </cad></solid>
  <primary body="stock"/>
</component>"#;
        let document = SourceDocument::parse(source).unwrap();
        assert!(document.is_valid(), "{:?}", document.issues());
        let stock = ObjectId::new("stock").unwrap();
        let end = &component(&document).solids[1].geometry;
        for (point, rotation, expected) in [
            (0., [1., 0., 0., 0.], SketchProjectedFace::ExtrusionStart),
            (
                0.012,
                Pose::default().rotation,
                SketchProjectedFace::ExtrusionEnd,
            ),
        ] {
            assert_eq!(
                identify_projected_face(
                    end,
                    Pose::default(),
                    Pose {
                        position: [0., 0., point],
                        rotation,
                    },
                ),
                Some(expected)
            );
        }
        let changed = document
            .apply(&Edit::SetComponentCadParameter {
                name: "bore".into(),
                expression: "7 mm".into(),
            })
            .unwrap()
            .apply(&Edit::SetComponentCadParameter {
                name: "width".into(),
                expression: "80 mm".into(),
            })
            .unwrap();
        let near = &component(&changed).sketches[0];
        let far = &component(&changed).sketches[1];
        assert!(far.profiles[0].cutouts.is_empty());
        for sketch in [near, far] {
            let CadProfile::Rectangle { size, .. } = &sketch.profiles[0].exterior else {
                panic!("expected a rectangular projection");
            };
            assert_eq!(size[0].metres(), 0.08);
        }
        let [CadProfile::Circle { diameter, .. }] = near.profiles[0].cutouts.as_slice() else {
            panic!("expected one bore in the entry face");
        };
        assert_eq!(diameter.metres(), 0.007);
        let mut edited = near.clone();
        edited.label = "Inspection projection".into();
        let persisted = changed.apply(&Edit::UpsertSketch(edited)).unwrap();
        assert!(
            persisted
                .source()
                .contains(r#"section_face="extrusion-end""#)
        );
        assert!(persisted.is_valid());

        let turn = std::f64::consts::FRAC_1_SQRT_2;
        let error = persisted
            .apply(&Edit::SetPose {
                id: stock,
                pose: Pose {
                    rotation: [turn, 0., 0., turn],
                    ..Pose::default()
                },
            })
            .unwrap_err();
        assert!(
            error
                .message
                .contains("The source face is no longer parallel"),
            "{error:?}"
        );

        let malformed = source.replace(r#" section_solid="stock""#, "");
        assert!(!SourceDocument::parse(&malformed).unwrap().is_valid());
    }

    #[test]
    fn analytic_sections_follow_the_solid_axes_and_preserve_exact_arcs() {
        use crate::source::{CadPlane, CadSketchPlane};
        let cylinder = Geometry::Cylinder {
            radius: 0.01,
            length: 0.04,
        };
        let capsule = Geometry::Capsule {
            radius: 0.01,
            length: 0.04,
        };
        let stock = Geometry::Box([0.048, 0.032, 0.04]);
        for plane in [CadPlane::Xy, CadPlane::Xz, CadPlane::Yz] {
            let frame = CadSketchPlane::Principal(plane).frame();
            for offset in [-0.008, 0., 0.008] {
                let at = offset_frame(frame, offset);
                let round = solid_section(&cylinder, Pose::default(), at)
                    .unwrap()
                    .exterior;
                let capped = solid_section(&capsule, Pose::default(), at)
                    .unwrap()
                    .exterior;
                assert!(matches!(
                    solid_section(&stock, Pose::default(), at),
                    Ok(SolidSection {
                        exterior: CadProfile::Rectangle { .. },
                        ..
                    })
                ));
                if plane == CadPlane::Xy {
                    assert!(
                        matches!(round, CadProfile::Circle { diameter, .. } if diameter.metres() == 0.02)
                    );
                    assert!(
                        matches!(capped, CadProfile::Circle { diameter, .. } if diameter.metres() == 0.02)
                    );
                } else {
                    assert!(matches!(round, CadProfile::Rectangle { .. }));
                    assert!(
                        matches!(capped, CadProfile::Contour(contour) if contour.segments().iter().filter(|segment| segment.through.is_some()).count() == 2)
                    );
                }
            }
        }
    }
}
