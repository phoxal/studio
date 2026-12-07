//! Stable named point references for the Sketch symmetry constraints.
use super::{CadLength, ComponentSketch, SketchConstructionLine, SketchSegmentRef};
use crate::model::identity::ObjectId;
use nalgebra::{DMatrix, DVector, Dyn, linalg::SVD};
use std::collections::{BTreeMap, BTreeSet};

type Coordinates = [f64; 2];
type Decomposition = SVD<f64, Dyn, Dyn>;
type PointUpdate = (usize, [CadLength; 2]);

const CONFLICT: &str = "Point symmetry conflicts with the Sketch coordinates.";

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SketchSymmetryAxis {
    X,
    Y,
    Segment(SketchSegmentRef),
}

impl SketchSymmetryAxis {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "x" => Some(Self::X),
            "y" => Some(Self::Y),
            _ => None,
        }
    }

    pub fn segment(&self) -> Option<&SketchSegmentRef> {
        match self {
            Self::X | Self::Y => None,
            Self::Segment(segment) => Some(segment),
        }
    }

    pub fn name(&self) -> Option<&'static str> {
        match self {
            Self::X => Some("x"),
            Self::Y => Some("y"),
            Self::Segment(_) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SketchPointSymmetry {
    pub first: ObjectId,
    pub second: ObjectId,
    pub axis: SketchSymmetryAxis,
}

impl SketchPointSymmetry {
    pub fn references(&self, point: &ObjectId) -> bool {
        &self.first == point || &self.second == point
    }
}

impl ComponentSketch {
    pub const MAX_POINT_SYMMETRIES: usize = 64;

    /// Resolve the connected points together. A drag supplies a temporary target in sketch metres.
    pub fn solve_point_symmetries(
        &mut self,
        drag: Option<(&ObjectId, Coordinates)>,
    ) -> Result<usize, String> {
        if self.point_symmetries.len() > Self::MAX_POINT_SYMMETRIES
            || self.points.len() > Self::MAX_POINTS
        {
            return Err("The Sketch exceeds the point symmetry limits.".into());
        }
        let midpoints = self.resolved_midpoints()?;
        let (updates, freedoms) = if self.point_symmetries.is_empty() {
            (Vec::new(), 0)
        } else {
            self.resolve_symmetries(drag, &midpoints)?
        };
        for (index, coordinates) in updates {
            self.points[index].position = coordinates;
        }
        for (point, midpoint) in self.points.iter_mut().zip(midpoints) {
            if let Some(position) = midpoint {
                point.position = position;
            }
        }
        Ok(freedoms)
    }

    fn resolve_symmetries(
        &self,
        drag: Option<(&ObjectId, Coordinates)>,
        midpoints: &[Option<[CadLength; 2]>],
    ) -> Result<(Vec<PointUpdate>, usize), String> {
        let members: BTreeSet<_> = self
            .point_symmetries
            .iter()
            .flat_map(|relation| [&relation.first, &relation.second])
            .collect();
        let mut points = Vec::new();
        let mut indices = BTreeMap::new();
        let mut free_coordinates = 0;
        for (index, point) in self.points.iter().enumerate() {
            if members.contains(&point.id) {
                indices.insert(&point.id, points.len());
                let midpoint = midpoints[index].as_ref();
                points.push(Point {
                    index,
                    position: midpoint
                        .unwrap_or(&point.position)
                        .each_ref()
                        .map(CadLength::metres),
                    variables: point.position.each_ref().map(|coordinate| {
                        (midpoint.is_none() && coordinate.is_literal()).then(|| {
                            let index = free_coordinates;
                            free_coordinates += 1;
                            index
                        })
                    }),
                });
            }
        }

        let mut used = BTreeSet::new();
        let mut mirrors = Vec::new();
        for relation in &self.point_symmetries {
            let resolve = |id| {
                indices
                    .get(id)
                    .copied()
                    .ok_or_else(|| format!("Point symmetry uses missing point {id}."))
            };
            let first = resolve(&relation.first)?;
            let second = resolve(&relation.second)?;
            if first == second {
                return Err("Point symmetry needs two distinct points.".into());
            }
            if !used.insert((first.min(second), first.max(second), &relation.axis)) {
                return Err("These points already share that symmetry.".into());
            }
            let [anchor, end] = match &relation.axis {
                SketchSymmetryAxis::X => [[0.; 2], [1., 0.]],
                SketchSymmetryAxis::Y => [[0.; 2], [0., 1.]],
                SketchSymmetryAxis::Segment(line) => self
                    .straight_segment(line)
                    .filter(|[start, end]| SketchConstructionLine::has_valid_length(*start, *end))
                    .ok_or_else(|| {
                        format!(
                            "Symmetry needs a straight mirror line on {} (segment {}).",
                            line.owner,
                            line.edge + 1
                        )
                    })?,
            };
            let [dx, dy] = subtract(end, anchor);
            let length = dx.hypot(dy);
            mirrors.push(Mirror {
                points: [first, second],
                anchor,
                tangent: [dx / length, dy / length],
            });
        }

        let focus = drag
            .and_then(|(id, target)| {
                indices.get(id).map(|&index| {
                    let point = points[index];
                    point
                        .variables
                        .into_iter()
                        .zip(subtract(target, point.position))
                        .filter_map(|(variable, requested)| Some((variable?, requested)))
                        .collect::<Vec<_>>()
                })
            })
            .unwrap_or_default();
        if focus.iter().any(|(_, target)| !target.is_finite()) {
            return Err("The Sketch point target must be finite.".into());
        }
        let (delta, freedoms) = solve(&points, &mirrors, free_coordinates, &focus)?;
        let positions = points
            .iter()
            .map(|point| {
                std::array::from_fn(|axis| {
                    point.position[axis] + point.variables[axis].map_or(0., |index| delta[index])
                })
            })
            .collect::<Vec<_>>();

        if mirrors.iter().any(|mirror| !mirror.satisfied(&positions)) {
            return Err(CONFLICT.into());
        }
        let updates = points
            .into_iter()
            .zip(positions)
            .filter(|(point, _)| midpoints[point.index].is_none())
            .map(|(point, position)| {
                let mut coordinates = self.points[point.index].position.clone();
                for (value, solved) in coordinates.iter_mut().zip(position) {
                    if value.is_literal() && (solved - value.metres()).abs() > 1e-12 {
                        *value = CadLength::literal_metres(solved)
                            .ok_or("Point symmetry exceeds the Sketch coordinate limits.")?;
                    }
                }
                Ok((point.index, coordinates))
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok((updates, freedoms))
    }
}

#[derive(Clone, Copy)]
struct Point {
    index: usize,
    position: Coordinates,
    variables: [Option<usize>; 2],
}

struct Mirror {
    points: [usize; 2],
    anchor: Coordinates,
    tangent: Coordinates,
}

impl Mirror {
    // Reflected points have equal tangent coordinates and opposite normal coordinates.
    fn residuals(&self, first: Coordinates, second: Coordinates) -> Coordinates {
        let [tx, ty] = self.tangent;
        let [dx, dy] = subtract(second, first);
        let [ax, ay] = subtract(first, self.anchor);
        let [bx, by] = subtract(second, self.anchor);
        [tx * dx + ty * dy, -ty * (ax + bx) + tx * (ay + by)]
    }

    fn satisfied(&self, positions: &[Coordinates]) -> bool {
        let [first, second] = self.points.map(|index| positions[index]);
        let tolerance = 1e-10
            + first
                .into_iter()
                .chain(second)
                .chain(self.anchor)
                .map(f64::abs)
                .fold(0., f64::max)
                * 1e-12;
        self.residuals(first, second)
            .into_iter()
            .all(|error| error.abs() <= tolerance)
    }
}

fn subtract([x, y]: Coordinates, [u, v]: Coordinates) -> Coordinates {
    [x - u, y - v]
}

fn solve(
    points: &[Point],
    mirrors: &[Mirror],
    free_coordinates: usize,
    focus: &[(usize, f64)],
) -> Result<(DVector<f64>, usize), String> {
    if free_coordinates == 0 {
        return Ok((DVector::zeros(0), 0));
    }
    let mut coefficients = DMatrix::zeros(mirrors.len() * 2, free_coordinates);
    let mut offsets = DVector::zeros(mirrors.len() * 2);
    for (index, mirror) in mirrors.iter().enumerate() {
        let [first, second] = mirror.points.map(|index| points[index]);
        let [tx, ty] = mirror.tangent;
        let row = index * 2;
        for (point, sign) in [(first, -1.), (second, 1.)] {
            for (axis, (tangent, normal)) in [(tx, -ty), (ty, tx)].into_iter().enumerate() {
                if let Some(column) = point.variables[axis] {
                    coefficients[(row, column)] = sign * tangent;
                    coefficients[(row + 1, column)] = normal;
                }
            }
        }
        let [tangent, normal] = mirror.residuals(first.position, second.position);
        offsets[row] = -tangent;
        offsets[row + 1] = -normal;
    }

    let dimension = coefficients.nrows().max(coefficients.ncols());
    let svd = decompose(coefficients)?;
    let tolerance = 8. * f64::EPSILON * dimension as f64 * svd.singular_values[0];
    let rank = svd.rank(tolerance);
    let freedoms = free_coordinates - rank;
    let mut delta = svd.solve(&offsets, tolerance).map_err(str::to_owned)?;
    if !focus.is_empty() && freedoms > 0 {
        // Remove the hard constraint directions from the requested coordinate changes.
        // Projecting in this nullspace keeps the constraints exact while following the pointer.
        let basis = svd
            .v_t
            .as_ref()
            .expect("right singular vectors")
            .rows(0, rank);
        let selection = DMatrix::from_fn(free_coordinates, focus.len(), |row, col| {
            f64::from(row == focus[col].0)
        });
        let directions = &selection - basis.transpose() * (basis * &selection);
        let projected = selection.transpose() * &directions;
        let requested = DVector::from_iterator(
            focus.len(),
            focus.iter().map(|&(index, target)| target - delta[index]),
        );
        let weights = projected_drag_weights(projected, &requested);
        delta += directions * weights;
    }
    Ok((delta, freedoms))
}

fn projected_drag_weights(matrix: DMatrix<f64>, requested: &DVector<f64>) -> DVector<f64> {
    const TOLERANCE: f64 = 1e-12;
    // The projected coordinate matrix is positive semidefinite and at most 2 × 2.
    let a = matrix[(0, 0)];
    if requested.len() == 1 {
        return if a > TOLERANCE {
            requested / a
        } else {
            DVector::zeros(1)
        };
    }
    let b = (matrix[(0, 1)] + matrix[(1, 0)]) * 0.5;
    let d = matrix[(1, 1)];
    let largest = (a + d + (a - d).hypot(2. * b)) * 0.5;
    if largest <= TOLERANCE {
        return DVector::zeros(2);
    }
    let determinant = a.mul_add(d, -b * b);
    if determinant / largest <= TOLERANCE {
        // A rank-one matrix has pseudoinverse P / trace(P)² up to roundoff.
        return (matrix * requested) / largest.powi(2);
    }
    DVector::from_vec(vec![
        d.mul_add(requested[0], -b * requested[1]) / determinant,
        a.mul_add(requested[1], -b * requested[0]) / determinant,
    ])
}

fn decompose(coefficients: DMatrix<f64>) -> Result<Decomposition, String> {
    SVD::try_new(coefficients, true, true, 5. * f64::EPSILON, 1024)
        .ok_or_else(|| "The Sketch solver could not resolve point symmetry.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::{CadLength, Definition, Edit, SourceDocument};

    const SOURCE: &str = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
      <cad_parameter name="height" value="40 mm"/>
      <cad_parameter name="inset" value="8 mm"/>
      <sketch id="layout" plane="xy">
        <sketch_point id="ll" x="-20 mm" y="inset - height / 2"/>
        <sketch_point id="lr" x="24 mm" y="-11 mm"/>
        <sketch_point id="ul" x="-16 mm" y="15 mm"/>
        <sketch_point id="ur" x="18 mm" y="18 mm"/>
        <point_symmetry first="ll" second="lr" axis="y"/>
        <point_symmetry first="ll" second="ul" axis="x"/>
        <point_symmetry first="ul" second="ur" axis="y"/>
      </sketch>
    </component>"#;

    fn sketch(document: &SourceDocument) -> &ComponentSketch {
        assert!(document.is_valid(), "{:?}", document.issues());
        let Definition::Assembly(component) = document.definition() else {
            panic!("expected Component");
        };
        &component.sketches[0]
    }

    #[test]
    fn dragging_mirrored_points_projects_onto_the_free_axis_and_keeps_source_references() {
        let source = SourceDocument::parse(SOURCE).unwrap();
        let original = sketch(&source);
        let upper_right = original.points[3].id.clone();
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            for reversed in [false, true] {
                let mut candidate = original.clone();
                candidate.point_symmetries = order
                    .into_iter()
                    .map(|index| {
                        let mut relation = original.point_symmetries[index].clone();
                        if reversed {
                            std::mem::swap(&mut relation.first, &mut relation.second);
                        }
                        relation
                    })
                    .collect();
                for x in [0.015, 0.024, 0.029] {
                    assert_eq!(
                        candidate.solve_point_symmetries(Some((&upper_right, [x, 0.019]))),
                        Ok(1)
                    );
                    for (i, [x, y]) in [[-x, -0.012], [x, -0.012], [-x, 0.012], [x, 0.012]]
                        .into_iter()
                        .enumerate()
                    {
                        let [actual_x, actual_y] = candidate.points[i]
                            .position
                            .each_ref()
                            .map(CadLength::metres);
                        assert!((actual_x - x).abs() < 1e-10 && (actual_y - y).abs() < 1e-10);
                    }
                }
                let edited = source
                    .apply(&Edit::UpsertSketch(candidate.clone()))
                    .unwrap();
                assert_eq!(sketch(&edited).point_symmetries, candidate.point_symmetries);
                assert_eq!(
                    sketch(&edited).points[0].position[1].expression(),
                    "inset - height / 2"
                );
            }
        }
    }

    #[test]
    fn conflicting_expression_anchors_cannot_replace_the_saved_sketch() {
        let source = SourceDocument::parse(SOURCE).unwrap();
        let mut candidate = sketch(&source).clone();
        candidate.points[1].position[1] =
            CadLength::parse_expression("-inset", &[("inset".into(), 0.008)].into()).unwrap();
        let unchanged = candidate.clone();
        assert!(candidate.solve_point_symmetries(None).is_err());
        assert_eq!(candidate, unchanged);
        assert!(source.apply(&Edit::UpsertSketch(candidate)).is_err());
    }

    #[test]
    fn angled_drag_uses_the_nearest_admissible_position() {
        let source = SourceDocument::parse(
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
          <cad_parameter name="fixed_y" value="9 mm"/>
          <sketch id="layout" plane="xy">
            <sketch_point id="left" x="-12 mm" y="fixed_y"/>
            <sketch_point id="right" x="19 mm" y="10 mm"/>
            <construction_line id="guide" x="0" y="-15 mm" end_x="0" end_y="15 mm"/>
            <point_symmetry first="left" second="right" line="guide"/>
          </sketch>
        </component>"#,
        )
        .unwrap();
        let initial = sketch(&source);
        let right = &initial.points[1].id;
        let anchor = [0.013, -0.024];
        for angle in [
            -165_f64, -135., -105., -75., -45., -15., 0., 15., 30., 45., 60., 75., 90., 105., 135.,
            165.,
        ] {
            let (sin, cos) = angle.to_radians().sin_cos();
            let normal = [-sin, cos];
            let (sin_twice, cos_twice) = (2. * angle).to_radians().sin_cos();
            let reachable = [cos_twice, sin_twice];
            let transverse = [-sin_twice, cos_twice];
            let reflect = |position: Coordinates| {
                let [x, y] = subtract(position, anchor);
                let distance = x * normal[0] + y * normal[1];
                std::array::from_fn(|axis| position[axis] - 2. * distance * normal[axis])
            };
            let lengths =
                |position: Coordinates| position.map(|x| CadLength::literal_metres(x).unwrap());
            for start in [-0.029, -0.012, 0.006] {
                let mut draft = initial.clone();
                draft.construction_lines[0].start = lengths(anchor);
                draft.construction_lines[0].end =
                    lengths([anchor[0] + cos * 0.053, anchor[1] + sin * 0.053]);
                draft.points[0].position[0] = CadLength::literal_metres(start).unwrap();
                draft.points[1].position = lengths(reflect([start, 0.009]));
                let origin = draft.points[1].metres();
                for step in -7..=7 {
                    let shift = f64::from(step) * 0.002;
                    let target = std::array::from_fn(|axis| {
                        origin[axis] + shift * reachable[axis] + 0.011 * transverse[axis]
                    });
                    assert_eq!(draft.solve_point_symmetries(Some((right, target))), Ok(1));
                    let correct = reflect([start + shift, 0.009]);
                    for (coordinate, expected) in draft.points[1].metres().into_iter().zip(correct)
                    {
                        assert!(
                            (coordinate - expected).abs() < 1e-10,
                            "{angle} {start} {step}: {coordinate} {expected}"
                        );
                    }
                    assert_eq!(draft.points[0].position[1].expression(), "fixed_y");
                }
                draft.points[0].position[1] = CadLength::literal_metres(0.009).unwrap();
                let target = [origin[0] + 0.006, origin[1] - 0.004];
                assert_eq!(draft.solve_point_symmetries(Some((right, target))), Ok(2));
                for (point, expected) in draft.points.iter().zip([reflect(target), target]) {
                    for (coordinate, expected) in point.metres().into_iter().zip(expected) {
                        assert!((coordinate - expected).abs() < 1e-10);
                    }
                }
            }
        }
    }

    #[test]
    fn mirror_line_follows_edited_endpoints_and_persists_its_identity() {
        let source = SourceDocument::parse(
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
          <cad_parameter name="anchor_x" value="-12 mm"/>
          <cad_parameter name="anchor_y" value="9 mm"/>
          <sketch id="layout" plane="xy">
            <sketch_point id="fixed" x="anchor_x" y="anchor_y"/>
            <sketch_point id="free" x="16 mm" y="7 mm"/>
            <construction_line id="guide" x="0" y="-15 mm" end_x="0" end_y="15 mm"/>
            <point_symmetry first="fixed" second="free" line="guide" edge="1"/>
          </sketch>
        </component>"#,
        )
        .unwrap();
        let baseline = sketch(&source);
        for angle in [0_f64, 15., 45., 73., 90., 135.] {
            let (sin, cos) = angle.to_radians().sin_cos();
            for start in [[0., 0.], [0.023, -0.035]] {
                for length in [-0.08, -0.006, 0.006, 0.08] {
                    let mut candidate = baseline.clone();
                    let line = &mut candidate.construction_lines[0];
                    let end = [start[0] + cos * length, start[1] + sin * length];
                    let lengths = |position: [f64; 2]| {
                        position.map(|x| CadLength::literal_metres(x).unwrap())
                    };
                    line.start = lengths(start);
                    line.end = lengths(end);
                    let distance = (-0.012 - start[0]) * -sin + (0.009 - start[1]) * cos;
                    let expected = [-0.012 + 2. * distance * sin, 0.009 - 2. * distance * cos];
                    assert_eq!(candidate.solve_point_symmetries(None), Ok(0));
                    let saved = source
                        .apply(&Edit::UpsertSketch(candidate.clone()))
                        .unwrap();
                    let sketch = sketch(&saved);
                    assert_eq!(sketch.point_symmetries, baseline.point_symmetries);
                    assert_eq!(sketch.points[0].position, baseline.points[0].position);
                    for (actual, expected) in sketch.points[1].metres().into_iter().zip(expected) {
                        assert!(
                            (actual - expected).abs() < 1e-10,
                            "{angle} {start:?} {length} {actual} {expected}"
                        );
                    }
                }
            }
        }
    }
}
