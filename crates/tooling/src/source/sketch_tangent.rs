//! A circular continuation driven by a named path or construction line endpoint.
use super::{CadLength, ComponentSketch, SketchPath, SketchPathSegment};
use crate::{
    model::identity::ObjectId,
    sketch::{Curve, Point2},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SketchTangentArc {
    pub source: ObjectId,
    pub at_start: bool,
    pub target: ObjectId,
}

impl ComponentSketch {
    pub(super) fn evaluate_tangent_arc(
        &mut self,
        relation: &SketchTangentArc,
    ) -> Result<(), String> {
        let (start, tangent) = self
            .tangent_endpoint(&relation.source, relation.at_start)
            .ok_or("The tangent source endpoint is missing.")?;
        let target = self
            .open_paths
            .iter_mut()
            .find(|path| path.id == relation.target)
            .ok_or("The tangent arc is missing.")?;
        let [segment] = target.segments.as_mut_slice() else {
            return Err("The tangent target must be one open arc.".into());
        };
        if segment.through.is_none() {
            return Err("The tangent target must be an arc.".into());
        }
        let end = metres(&segment.end);
        let through = Curve::tangent_arc(start, tangent, end)
            .ok_or("Choose an arc end away from the tangent line.")?
            .point(0.5);
        if !SketchPathSegment::valid_points(
            start.to_array(),
            Some(through.to_array()),
            end.to_array(),
        ) {
            return Err("The tangent arc is too small to resolve.".into());
        }
        target.start = authored(start)?;
        segment.through = Some(authored(through)?);
        Ok(())
    }

    fn tangent_endpoint(&self, source: &ObjectId, at_start: bool) -> Option<(Point2, Point2)> {
        if let Some(path) = self.open_paths.iter().find(|path| &path.id == source) {
            return path_endpoint(path, at_start);
        }
        let line = self
            .construction_lines
            .iter()
            .find(|line| &line.id == source)?;
        let [start, end] = line.endpoints().map(Point2::from);
        let curve = Curve::segment(start, None, end)?;
        Some((
            if at_start { start } else { end },
            curve.outward_tangent(at_start),
        ))
    }
}

fn path_endpoint(path: &SketchPath, at_start: bool) -> Option<(Point2, Point2)> {
    let index = if at_start {
        0
    } else {
        path.segments.len().checked_sub(1)?
    };
    let segment = path.segments.get(index)?;
    let start = index
        .checked_sub(1)
        .map_or(&path.start, |previous| &path.segments[previous].end);
    let (start, end) = (metres(start), metres(&segment.end));
    let curve = Curve::segment(start, segment.through.as_ref().map(metres), end)?;
    Some((
        if at_start { start } else { end },
        curve.outward_tangent(at_start),
    ))
}

fn metres(point: &[CadLength; 2]) -> Point2 {
    point.each_ref().map(CadLength::metres).into()
}

fn authored(point: Point2) -> Result<[CadLength; 2], String> {
    let coordinate = |value: f64| {
        CadLength::literal_metres(value).ok_or("The tangent arc is outside the Sketch limits.")
    };
    Ok([coordinate(point.x)?, coordinate(point.y)?])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::{Definition, SourceDocument};

    #[test]
    fn resolves_tangent_and_offset_chains_after_source_edits() {
        let source = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
  <cad_parameter name="rise" value="0"/>
  <sketch id="layout" plane="xy">
    <offset source="arc" target="outset" distance="2 mm"/>
    <tangent_arc id="next" source="outset" end_x="10 mm" end_y="27 mm"/>
    <tangent_arc id="arc" source="guide" end_x="10 mm" end_y="10 mm"/>
    <open_path id="outset" x="0" y="0"><path_segment end_x="20 mm" end_y="0"/></open_path>
    <construction_line id="guide" x="-20 mm" y="rise" end_x="0" end_y="rise"/>
  </sketch>
</component>"#;
        let arcs = |source: &str| {
            let document = SourceDocument::parse(source).unwrap();
            assert!(document.issues().is_empty(), "{:?}", document.issues());
            let Definition::Assembly(component) = document.definition() else {
                panic!("expected Component")
            };
            let sketch = &component.sketches[0];
            assert_eq!(sketch.tangent_arcs.len(), 2);
            let curve = |name| {
                let path = sketch
                    .open_paths
                    .iter()
                    .find(|path| path.id.as_str() == name)
                    .unwrap();
                Curve::segment(
                    metres(&path.start),
                    path.segments[0].through.as_ref().map(metres),
                    metres(&path.segments[0].end),
                )
                .unwrap()
            };
            [curve("arc"), curve("outset"), curve("next")]
        };
        for (input, start_y) in [
            (source.to_owned(), 0.),
            (source.replace("value=\"0\"", "value=\"2 mm\""), 0.002),
        ] {
            let [arc, offset, next] = arcs(&input);
            assert!(arc.point(0.).distance(Point2::new(0., start_y)) < 1e-12);
            assert!(arc.outward_tangent(true).distance(Point2::new(-1., 0.)) < 1e-12);
            assert!(arc.point(1.).distance(Point2::new(0.01, 0.01)) < 1e-12);
            assert!(offset.point(1.).distance(next.point(0.)) < 1e-12);
            assert!(
                offset
                    .outward_tangent(false)
                    .dot(next.outward_tangent(true))
                    < -1. + 1e-12
            );
        }
        let cycle = source.replace("source=\"guide\"", "source=\"next\"");
        let invalid = SourceDocument::parse(&cycle).unwrap();
        assert!(
            invalid
                .issues()
                .iter()
                .any(|issue| issue.diagnostic.message.contains("cycle"))
        );
    }
}
