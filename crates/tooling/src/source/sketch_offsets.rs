//! Rebuild authored offsets after their source dimensions and line relationships resolve.
use super::{
    CadContour, CadContourSegment, CadLength, CadProfile, ComponentSketch, SketchPath,
    SketchPathSegment, SketchTangentArc,
};
use crate::model::identity::ObjectId;
use crate::sketch::{Boundary, Curve, Point2, join_paths, offset_curves, profile_curves};
use std::collections::{BTreeMap, BTreeSet};

/// A profile boundary, open path, or construction line in a Sketch.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct SketchBoundaryRef {
    pub owner: ObjectId,
    pub cutout: Option<usize>,
}

/// Offset distance measured to the left of the source's ordered geometry.
#[derive(Clone, Debug, PartialEq)]
pub struct SketchOffset {
    pub source: SketchBoundaryRef,
    pub edge: Option<usize>,
    pub target: SketchBoundaryRef,
    pub distance: CadLength,
}

enum Derived<'a> {
    Offset(&'a SketchOffset),
    Tangent(&'a SketchTangentArc),
    PathProfile(&'a ObjectId, &'a [ObjectId]),
}

impl Derived<'_> {
    fn awaits(&self, pending: impl Fn((&ObjectId, Option<usize>)) -> bool) -> bool {
        match self {
            Self::Offset(relation) => pending((&relation.source.owner, relation.source.cutout)),
            Self::Tangent(relation) => pending((&relation.source, None)),
            Self::PathProfile(_, paths) => paths.iter().any(|path| pending((path, None))),
        }
    }

    fn target(&self) -> (&ObjectId, Option<usize>) {
        match self {
            Self::Offset(relation) => (&relation.target.owner, relation.target.cutout),
            Self::Tangent(relation) => (&relation.target, None),
            Self::PathProfile(profile, _) => (profile, None),
        }
    }
}

impl ComponentSketch {
    pub const MAX_OFFSETS: usize = Self::MAX_PROFILES * (1 + super::SketchProfile::MAX_CUTOUTS)
        + Self::MAX_CONSTRUCTION_LINES
        + Self::MAX_OPEN_PATHS;

    /// Resolve derived geometry and return the remaining freedom of the symmetric points.
    pub fn evaluate_derived_geometry(&mut self) -> Result<usize, String> {
        if self.offsets.iter().any(|offset| {
            self.profiles
                .iter()
                .any(|profile| profile.id == offset.target.owner && profile.section.is_some())
        }) {
            return Err("Detach the linked outline before using it as an Offset result.".into());
        }
        let path_profiles = self
            .profiles
            .iter()
            .filter(|profile| !profile.source_paths.is_empty())
            .map(|profile| (profile.id.clone(), profile.source_paths.clone()))
            .collect::<Vec<_>>();
        if self.offsets.is_empty() && self.tangent_arcs.is_empty() && path_profiles.is_empty() {
            return self.solve_point_symmetries(None);
        }
        let offsets = self.offsets.clone();
        let tangent_arcs = self.tangent_arcs.clone();
        let relations = offsets
            .iter()
            .map(Derived::Offset)
            .chain(tangent_arcs.iter().map(Derived::Tangent))
            .chain(
                path_profiles
                    .iter()
                    .map(|(profile, paths)| Derived::PathProfile(profile, paths)),
            )
            .collect::<Vec<_>>();
        let indices = relations
            .iter()
            .enumerate()
            .map(|(index, relation)| (relation.target(), index))
            .collect::<BTreeMap<_, _>>();
        if indices.len() != relations.len() {
            return Err(if !path_profiles.is_empty() {
                "Each boundary can have one driving Sketch relationship."
            } else if tangent_arcs.is_empty() {
                "Each boundary can have one driving offset."
            } else {
                "Each boundary can have one driving offset or tangent arc."
            }
            .into());
        }
        let mut evaluated = BTreeSet::new();
        while evaluated.len() < relations.len() {
            let count = evaluated.len();
            for (index, relation) in relations.iter().enumerate() {
                if evaluated.contains(&index)
                    || relation.awaits(|source| {
                        indices
                            .get(&source)
                            .is_some_and(|parent| !evaluated.contains(parent))
                    })
                {
                    continue;
                }
                match relation {
                    Derived::Offset(relation) => {
                        self.evaluate_offset(relation).map_err(|error| {
                            format!("Offset from {}. {error}", relation.source.owner)
                        })?
                    }
                    Derived::Tangent(relation) => {
                        self.evaluate_tangent_arc(relation).map_err(|error| {
                            format!("Tangent arc from {}. {error}", relation.source)
                        })?
                    }
                    Derived::PathProfile(profile, paths) => self
                        .evaluate_path_profile(profile, paths)
                        .map_err(|error| format!("Profile {profile}. {error}"))?,
                }
                evaluated.insert(index);
            }
            if evaluated.len() == count {
                return Err(if !path_profiles.is_empty() {
                    "Sketch geometry relationships cannot depend on each other in a cycle."
                } else if tangent_arcs.is_empty() {
                    "Offsets cannot depend on each other in a cycle."
                } else {
                    "Offsets and tangent arcs cannot depend on each other in a cycle."
                }
                .into());
            }
        }
        let edited = offsets
            .iter()
            .map(|relation| &relation.target.owner)
            .chain(path_profiles.iter().map(|(profile, _)| profile))
            .collect::<BTreeSet<_>>();
        for profile in self
            .profiles
            .iter()
            .filter(|profile| edited.contains(&profile.id))
        {
            let linked_paths = !profile.source_paths.is_empty();
            let outer = Boundary::new(&profile.exterior).ok_or(if linked_paths {
                "Invalid profile boundary from linked paths."
            } else {
                "Invalid offset boundary."
            })?;
            let mut cutouts = Vec::new();
            for cutout in &profile.cutouts {
                let inner = Boundary::new(cutout).ok_or("Invalid cutout boundary.")?;
                if !outer.contains(&inner) || cutouts.iter().any(|other| !inner.disjoint(other)) {
                    return Err(if linked_paths {
                        "The linked paths must keep cutouts inside their profile and clear of each other."
                    } else {
                        "The offsets must keep cutouts inside their profile and clear of each other."
                    }
                    .into());
                }
                cutouts.push(inner);
            }
        }
        self.solve_point_symmetries(None)
    }

    fn evaluate_path_profile(
        &mut self,
        profile: &ObjectId,
        ids: &[ObjectId],
    ) -> Result<(), String> {
        if ids.len() > Self::MAX_OPEN_PATHS
            || ids.iter().collect::<BTreeSet<_>>().len() != ids.len()
        {
            return Err("Select distinct paths for the outline.".into());
        }
        let paths = ids
            .iter()
            .map(|id| {
                self.open_paths
                    .iter()
                    .find(|path| path.id == *id)
                    .cloned()
                    .ok_or_else(|| format!("The outline path {id} is missing."))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let exterior = join_paths(&paths).map_err(|error| error.message())?;
        self.profiles
            .iter_mut()
            .find(|region| &region.id == profile)
            .ok_or("The destination profile is missing.")?
            .exterior = CadProfile::Contour(exterior);
        Ok(())
    }

    fn evaluate_offset(&mut self, relation: &SketchOffset) -> Result<(), String> {
        let target = &relation.target;
        let controls_line = target.cutout.is_none()
            && self.line_constraints.iter().any(|constraint| {
                constraint.reference.owner == target.owner
                    || constraint.driven.owner == target.owner
            });
        let controls_diameter = self.equal_diameters.iter().any(|relation| {
            relation
                .0
                .iter()
                .any(|circle| circle.profile == target.owner && circle.cutout == target.cutout)
        });
        if controls_line || controls_diameter {
            return Err("Detach the offset before constraining the derived geometry.".into());
        }

        let source = &relation.source;
        let geometry = if let Some(profile) = self.boundary(source) {
            let curves = profile_curves(profile).ok_or("Invalid source boundary.")?;
            if let Some(edge) = relation.edge {
                let curve = *curves.get(edge).ok_or("The source edge is missing.")?;
                if curves.len() == 1 {
                    return Err("Use the whole circle for a circular offset.".into());
                }
                parallel(&[curve], false, relation.distance.metres())
                    .and_then(|curves| OffsetGeometry::path(&curves))?
            } else {
                let curves = parallel(&curves, true, relation.distance.metres())?;
                OffsetGeometry::profile(profile, &curves)?
            }
        } else if source.cutout.is_some() {
            return Err("The source cutout is missing.".into());
        } else if let Some(path) = self.open_paths.iter().find(|path| path.id == source.owner) {
            let curves = path_curves(path).ok_or("Invalid source path.")?;
            let curves = match relation.edge {
                Some(edge) => {
                    core::slice::from_ref(curves.get(edge).ok_or("The source edge is missing.")?)
                }
                None => &curves,
            };
            OffsetGeometry::path(&parallel(curves, false, relation.distance.metres())?)?
        } else if let Some(line) = self
            .construction_lines
            .iter()
            .find(|line| line.id == source.owner)
        {
            if relation.edge.is_some() {
                return Err("Use the whole construction line for an offset.".into());
            }
            let [start, end] = line.endpoints().map(Point2::from);
            let line = Curve::segment(start, None, end).ok_or("Invalid source line.")?;
            let curves = parallel(&[line], false, relation.distance.metres())?;
            OffsetGeometry::guide(&curves)?
        } else {
            return Err("The source geometry is missing.".into());
        };

        match geometry {
            OffsetGeometry::Profile(profile) => {
                *self
                    .boundary_mut(target)
                    .ok_or("The target boundary is missing.")? = profile;
            }
            OffsetGeometry::Path(start, segments) if target.cutout.is_none() => {
                let path = self
                    .open_paths
                    .iter_mut()
                    .find(|path| path.id == target.owner)
                    .ok_or("The target path is missing.")?;
                path.start = start;
                path.segments = segments;
            }
            OffsetGeometry::Line(start, end) if target.cutout.is_none() => {
                let line = self
                    .construction_lines
                    .iter_mut()
                    .find(|line| line.id == target.owner)
                    .ok_or("The target construction line is missing.")?;
                line.start = start;
                line.end = end;
            }
            _ => return Err("The target geometry has the wrong type.".into()),
        }
        Ok(())
    }

    fn boundary(&self, reference: &SketchBoundaryRef) -> Option<&CadProfile> {
        let profile = self.profiles.iter().find(|p| p.id == reference.owner)?;
        match reference.cutout {
            Some(index) => profile.cutouts.get(index),
            None => Some(&profile.exterior),
        }
    }

    fn boundary_mut(&mut self, reference: &SketchBoundaryRef) -> Option<&mut CadProfile> {
        let profile = self.profiles.iter_mut().find(|p| p.id == reference.owner)?;
        match reference.cutout {
            Some(index) => profile.cutouts.get_mut(index),
            None => Some(&mut profile.exterior),
        }
    }
}

pub enum OffsetGeometry {
    Profile(CadProfile),
    Path([CadLength; 2], Vec<SketchPathSegment>),
    Line([CadLength; 2], [CadLength; 2]),
}

fn parallel(curves: &[Curve], closed: bool, distance: f64) -> Result<Vec<Curve>, String> {
    offset_curves(curves, closed, distance).map_err(|error| error.message().into())
}

pub fn path_curves(path: &SketchPath) -> Option<Vec<Curve>> {
    let point = |p: &[CadLength; 2]| Point2::from(p.each_ref().map(CadLength::metres));
    let starts = std::iter::once(&path.start).chain(path.segments.iter().map(|edge| &edge.end));
    starts
        .zip(&path.segments)
        .map(|(start, edge)| {
            Curve::segment(
                point(start),
                edge.through.as_ref().map(point),
                point(&edge.end),
            )
        })
        .collect()
}

fn coordinates(point: Point2) -> Result<[CadLength; 2], String> {
    let [x, y] = point.to_array().map(CadLength::literal_metres);
    x.zip(y)
        .map(|(x, y)| [x, y])
        .ok_or_else(|| "The offset would leave the Sketch limits.".into())
}

impl OffsetGeometry {
    pub fn guide(curves: &[Curve]) -> Result<Self, String> {
        let [line @ Curve::Line { .. }] = curves else {
            return Err("Select one construction line.".into());
        };
        Ok(Self::Line(
            coordinates(line.point(0.))?,
            coordinates(line.point(1.))?,
        ))
    }

    pub fn path(curves: &[Curve]) -> Result<Self, String> {
        let first = curves.first().ok_or("Select a Sketch curve.")?;
        let start = coordinates(first.point(0.))?;
        let segments = curves
            .iter()
            .map(|curve| {
                Ok(SketchPathSegment {
                    end: coordinates(curve.point(1.))?,
                    through: curve.through(0., 1.).map(coordinates).transpose()?,
                })
            })
            .collect::<Result<_, String>>()?;
        Ok(Self::Path(start, segments))
    }

    pub fn profile(profile: &CadProfile, curves: &[Curve]) -> Result<Self, String> {
        if let [Curve::Circular { center, radius, .. }] = curves {
            return Ok(Self::Profile(CadProfile::Circle {
                center: coordinates(*center)?,
                diameter: CadLength::literal_metres(2. * radius)
                    .ok_or("The offset would leave the Sketch limits.")?,
            }));
        }
        if matches!(profile, CadProfile::Rectangle { .. }) {
            let [first, _, opposite, _] = curves else {
                return Err("A rectangular offset needs four edges.".into());
            };
            let low = first.point(0.);
            let high = opposite.point(0.);
            return Ok(Self::Profile(CadProfile::Rectangle {
                center: coordinates(low.lerp(high, 0.5))?,
                size: coordinates(high - low)?,
            }));
        }
        let segments = curves
            .iter()
            .map(|curve| {
                Ok(CadContourSegment::unconstrained(
                    coordinates(curve.point(0.))?,
                    curve.through(0., 1.).map(coordinates).transpose()?,
                ))
            })
            .collect::<Result<Vec<_>, String>>()?;
        CadContour::new(segments)
            .map(|contour| Self::Profile(CadProfile::Contour(contour)))
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::{Definition, Edit, SourceDocument};

    const SOURCE: &str = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
        <cad_parameter name="width" value="60 mm"/>
        <cad_parameter name="inset" value="3 mm"/>
        <sketch id="layout" plane="xy">
            <profile id="plate"><rectangle width="width" height="40 mm"/>
                <cutout><rectangle width="1 mm" height="1 mm"/></cutout>
            </profile>
            <construction_line id="guide" x="0" y="0" end_x="width" end_y="0"/>
            <construction_line id="first" x="0" y="0" end_x="10 mm" end_y="0"/>
            <construction_line id="second" x="0" y="0" end_x="10 mm" end_y="0"/>
            <offset source="first" target="second" distance="2 mm"/>
            <offset source="guide" target="first" distance="inset"/>
            <offset source="plate" target="plate" target_cutout="1" distance="inset"/>
        </sketch>
        <solid id="stock" geometry="cad"><cad>
            <extrude id="base" sketch="layout" profile="plate" depth="5 mm"/>
        </cad></solid>
    </component>"#;

    fn sketch(document: &SourceDocument) -> &ComponentSketch {
        assert!(document.is_valid(), "{:?}", document.issues());
        let Definition::Assembly(component) = document.definition() else {
            panic!("expected Component");
        };
        &component.sketches[0]
    }

    fn assert_geometry(sketch: &ComponentSketch, width: f64, inset: f64) {
        let CadProfile::Rectangle { size, .. } = &sketch.profiles[0].cutouts[0] else {
            panic!("expected rectangular offset");
        };
        assert!((size[0].metres() - (width - 2. * inset)).abs() < 1e-12);
        assert!((size[1].metres() - (0.04 - 2. * inset)).abs() < 1e-12);
        for (index, y) in [inset, inset + 0.002].into_iter().enumerate() {
            let [[x0, y0], [x1, y1]] = sketch.construction_lines[index + 1].endpoints();
            assert!(x0.abs() < 1e-12 && (x1 - width).abs() < 1e-12);
            assert!((y0 - y).abs() < 1e-12 && (y1 - y).abs() < 1e-12);
        }
    }

    #[test]
    fn resolves_out_of_order_offsets_and_rebuilds_after_parameter_changes() {
        let document = SourceDocument::parse(SOURCE).unwrap();
        let authored = sketch(&document);
        assert_geometry(authored, 0.06, 0.003);
        let rewritten = document
            .apply(&Edit::UpsertSketch(authored.clone()))
            .unwrap();
        let source = rewritten.source();
        assert!(source.contains("target_cutout=\"1\" distance=\"inset\""));
        let edited = source.replace("60 mm", "80 mm").replace("3 mm", "6 mm");
        let updated = SourceDocument::parse(&edited).unwrap();
        assert_geometry(sketch(&updated), 0.08, 0.006);
        assert_eq!(sketch(&updated).offsets[1].distance.expression(), "inset");
    }

    #[test]
    fn rejects_missing_duplicate_cyclic_and_collapsed_offsets() {
        let cases = [
            (
                SOURCE.replace("source=\"guide\"", "source=\"lost\""),
                "source geometry is missing",
            ),
            (
                SOURCE.replace("target=\"second\"", "target=\"first\""),
                "one driving offset",
            ),
            (
                SOURCE.replace("source=\"guide\"", "source=\"second\""),
                "in a cycle",
            ),
            (SOURCE.replace("3 mm", "25 mm"), "collapses"),
            (
                SOURCE.replace("target_cutout=\"1\"", "target_cutout=\"2\""),
                "target boundary is missing",
            ),
        ];
        for (source, expected) in cases {
            let document = SourceDocument::parse(&source).unwrap();
            assert!(
                document
                    .issues()
                    .iter()
                    .any(|issue| issue.diagnostic.to_string().contains(expected)),
                "expected {expected}: {:?}",
                document.issues()
            );
        }
    }
}
