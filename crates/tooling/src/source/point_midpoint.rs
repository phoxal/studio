//! Resolve named Sketch points against the actual segment geometry.
use super::{CadLength, ComponentSketch, SketchSegmentRef, path_curves};
use crate::sketch::{Curve, Point2, profile_curves};

impl ComponentSketch {
    pub fn segment_midpoint(&self, key: &SketchSegmentRef) -> Option<[f64; 2]> {
        if let Some(line) = self
            .construction_lines
            .iter()
            .find(|line| line.id == key.owner)
        {
            let [start, end] = line.endpoints().map(Point2::from);
            return (key.edge == 0)
                .then(|| Curve::segment(start, None, end))
                .flatten()
                .map(|curve| curve.point(0.5).to_array());
        }
        let curves = if let Some(path) = self.open_paths.iter().find(|path| path.id == key.owner) {
            path_curves(path)?
        } else {
            let profile = self
                .profiles
                .iter()
                .find(|profile| profile.id == key.owner && profile.section.is_none())?;
            profile_curves(&profile.exterior)?
        };
        let curve = *curves.get(key.edge)?;
        (!curve.periodic()).then(|| curve.point(0.5).to_array())
    }

    pub fn preserves_midpoint_identity(&self, replacement: &Self, key: &SketchSegmentRef) -> bool {
        replacement.segment_midpoint(key).is_some()
            && self.preserves_segment_owner(replacement, key)
    }

    pub(super) fn resolved_midpoints(&self) -> Result<Vec<Option<[CadLength; 2]>>, String> {
        self.points
            .iter()
            .map(|point| {
                let Some(segment) = &point.midpoint else {
                    return Ok(None);
                };
                let position = self.segment_midpoint(segment).ok_or_else(|| {
                    format!(
                        "Point {} needs a midpoint on {} (segment {}).",
                        point.id,
                        segment.owner,
                        segment.edge + 1
                    )
                })?;
                let [x, y] = position.map(CadLength::literal_metres);
                x.zip(y).map(|(x, y)| Some([x, y])).ok_or_else(|| {
                    format!(
                        "The midpoint of {} exceeds the Sketch coordinate limits.",
                        segment.owner
                    )
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::{Definition, Edit, SourceDocument};

    const SOURCE: &str = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
  <sketch id="layout" plane="xy">
    <construction_line id="guide" x="-28 mm" y="-12 mm" end_x="-12 mm" end_y="-8 mm"/>
    <open_path id="path" x="12 mm" y="2 mm">
      <path_segment end_x="20 mm" end_y="2 mm"/>
      <path_segment through_x="24 mm" through_y="6 mm" end_x="20 mm" end_y="10 mm"/>
    </open_path>
    <profile id="rectangle"><rectangle width="60 mm" height="50 mm"/></profile>
    <sketch_point id="mount" midpoint="guide"/>
    <sketch_point id="arc" midpoint="path" edge="2"/>
    <sketch_point id="side" midpoint="rectangle" edge="2"/>
    <sketch_point id="mirror" x="20 mm" y="-10 mm"/>
    <point_symmetry first="mount" second="mirror" axis="y"/>
  </sketch>
</component>"#;

    #[test]
    fn midpoint_points_follow_geometry_and_anchor_symmetric_coordinates() {
        let document = SourceDocument::parse(SOURCE).unwrap();
        let Definition::Assembly(component) = document.definition() else {
            panic!("expected Component");
        };
        assert!(document.is_valid(), "{:?}", document.issues());
        let mut sketch = component.sketches[0].clone();
        let check = |sketch: &ComponentSketch, index: usize, expected: [f64; 2]| {
            for (position, expected) in sketch.points[index].metres().into_iter().zip(expected) {
                assert!((position - expected).abs() < 1e-12);
            }
        };
        check(&sketch, 0, [-0.020, -0.010]);
        check(&sketch, 1, [0.024, 0.006]);
        check(&sketch, 2, [0.030, 0.]);
        sketch.construction_lines[0].end[0] = CadLength::literal_metres(-0.006).unwrap();
        let edited = document.apply(&Edit::UpsertSketch(sketch)).unwrap();
        assert!(edited.source().contains("midpoint=\"guide\" edge=\"1\""));
        let Definition::Assembly(component) = edited.definition() else {
            panic!("expected Component");
        };
        let sketch = &component.sketches[0];
        check(sketch, 0, [-0.017, -0.010]);
        check(sketch, 3, [0.017, -0.010]);
    }

    #[test]
    fn rejects_midpoint_points_with_invalid_geometry_or_coordinates() {
        for invalid in [
            "midpoint=\"missing\"",
            "midpoint=\"guide\" edge=\"2\"",
            "midpoint=\"path\" edge=\"0\"",
            "midpoint=\"guide\" x=\"2 mm\"",
            "edge=\"1\" x=\"2 mm\" y=\"3 mm\"",
        ] {
            let source = SOURCE.replacen("midpoint=\"guide\"", invalid, 1);
            let document = SourceDocument::parse(&source).unwrap();
            assert!(!document.is_valid(), "{invalid}");
        }
    }
}
