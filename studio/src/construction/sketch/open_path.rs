use super::{
    Fields, annotation,
    contour::arc_outline,
    edited_length, egui,
    profile_fields::{Outline, outline_distance_sq},
    show_point, snap, theme, widgets,
};
use crate::source::{CadLength, SketchPath, SketchPathSegment};
use phoxal::model::identity::ObjectId;

type Point = [f64; 2];

pub(super) struct Draft {
    original: SketchPath,
    vertices: Vec<Point>,
    through: Vec<Option<Point>>,
    fields: Vec<Fields>,
    segment: usize,
}

impl Draft {
    pub(super) fn from_source(path: SketchPath) -> Self {
        let point = |p: &[CadLength; 2]| p.each_ref().map(CadLength::metres);
        Self {
            vertices: std::iter::once(point(&path.start))
                .chain(path.segments.iter().map(|segment| point(&segment.end)))
                .collect(),
            through: path
                .segments
                .iter()
                .map(|segment| segment.through.as_ref().map(point))
                .collect(),
            fields: (0..path.segments.len())
                .map(|_| Fields::default())
                .collect(),
            original: path,
            segment: 0,
        }
    }

    pub(super) fn id(&self) -> &ObjectId {
        &self.original.id
    }

    pub(super) fn label(&self) -> String {
        self.id()
            .as_str()
            .strip_prefix("path_")
            .and_then(|number| number.parse::<usize>().ok())
            .map_or_else(
                || format!("Open path · {}", self.id()),
                |number| format!("Open path {number}"),
            )
    }

    pub(super) fn vertices(&self) -> impl Iterator<Item = Point> + Clone + '_ {
        self.vertices.iter().copied()
    }

    pub(super) fn snap_targets(&self) -> impl Iterator<Item = snap::Target<'_>> + '_ {
        self.vertices
            .windows(2)
            .zip(self.through.iter().copied())
            .enumerate()
            .flat_map(|(index, (edge, through))| {
                snap::segment(edge[0], through, edge[1], Some((self.id(), index)))
            })
    }

    pub(super) fn through_points(&self) -> impl Iterator<Item = (usize, Point)> + '_ {
        self.through
            .iter()
            .enumerate()
            .filter_map(|(index, point)| Some((index, (*point)?)))
    }

    pub(super) fn is_arc(&self, segment: usize) -> bool {
        self.through[segment].is_some()
    }

    pub(super) fn line_points(&self, segment: usize) -> Option<[Point; 2]> {
        self.through
            .get(segment)?
            .is_none()
            .then(|| [self.vertices[segment], self.vertices[segment + 1]])
    }

    pub(super) fn set_line_end(&mut self, segment: usize, end: Point) {
        self.vertices[segment + 1] = end;
    }

    pub(super) fn set_dragged_point(&mut self, index: usize, through: bool, position: Point) {
        if through {
            self.through[index] = Some(position);
            self.fields[index] = Fields::default();
        } else {
            self.vertices[index] = position;
            let last = index.min(self.fields.len() - 1);
            self.fields[index.saturating_sub(1)..=last].fill_with(Fields::default);
        }
    }

    pub(super) fn replace_vertex(&mut self, index: usize, position: Point) -> Point {
        std::mem::replace(&mut self.vertices[index], position)
    }

    pub(super) fn length_unavailable(&self, segment: usize) -> Option<String> {
        if self.line_points(segment).is_none() {
            Some("Edit the through point to change this arc.".into())
        } else if self.original.segments[segment]
            .end
            .iter()
            .any(|length| !length.is_literal())
        {
            Some("Edit the endpoint expression to change this length.".into())
        } else {
            None
        }
    }

    pub(super) fn endpoints(&self) -> [Point; 2] {
        [self.vertices[0], self.vertices[self.vertices.len() - 1]]
    }

    pub(super) fn endpoint_tangent(
        &self,
        at_start: bool,
    ) -> Option<phoxal_geometry::sketch::Point2> {
        use phoxal_geometry::sketch::Curve;
        let edge = if at_start { 0 } else { self.through.len() - 1 };
        let curve = Curve::segment(
            self.vertices[edge].into(),
            self.through[edge].map(Into::into),
            self.vertices[edge + 1].into(),
        )?;
        Some(curve.outward_tangent(at_start))
    }

    pub(super) fn outlines(&self) -> impl Iterator<Item = Vec<Point>> + '_ {
        self.vertices
            .windows(2)
            .zip(self.through.iter().copied())
            .map(|(edge, through)| outline(edge[0], through, edge[1]))
    }

    pub(super) fn measurements<'a>(
        &'a self,
        view: &'a Outline,
    ) -> impl Iterator<Item = annotation::Measurement> + 'a {
        self.vertices
            .windows(2)
            .zip(&self.through)
            .enumerate()
            .filter_map(move |(index, (edge, through))| {
                annotation::Measurement::curve(
                    view,
                    index,
                    [edge[0], edge[1]],
                    *through,
                    self.length_unavailable(index),
                )
            })
    }

    pub(super) fn segment(&self) -> usize {
        self.segment
    }

    pub(super) fn select_segment(&mut self, segment: usize) {
        self.segment = segment;
    }

    pub(super) fn nearest_segment(
        &self,
        view: &Outline,
        pointer: egui::Pos2,
    ) -> Option<(usize, f32)> {
        self.outlines()
            .enumerate()
            .filter_map(|(index, outline)| {
                let distance = outline_distance_sq(view, pointer, outline)?;
                Some((index, distance))
            })
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
    }

    pub(super) fn valid(&self) -> bool {
        self.fields.iter().all(Fields::all_valid)
            && self
                .vertices
                .windows(2)
                .zip(self.through.iter().copied())
                .all(|(edge, through)| SketchPathSegment::valid_points(edge[0], through, edge[1]))
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui) {
        super::PaletteTarget::Dimensions.reveal(ui);
        let label = |index: usize| {
            let kind = if self.through[index].is_some() {
                "Arc"
            } else {
                "Line"
            };
            format!("{} · {kind}", index + 1)
        };
        if self.through.len() > 1 {
            widgets::form::stacked_choice(
                ui,
                "path-segment",
                "Path segment",
                &label(self.segment),
                |ui| {
                    for index in 0..self.through.len() {
                        widgets::form::menu_choice(ui, &mut self.segment, index, &label(index));
                    }
                },
            );
        }
        let segment = self.segment;
        ui.push_id(segment, |ui| {
            let fields = &mut self.fields[segment];
            fields.valid = true;
            show_point(
                ui,
                fields,
                &mut self.vertices[segment],
                [("start-x", "Start X"), ("start-y", "Start Y")],
            );
            if let Some(through) = &mut self.through[segment] {
                ui.add_space(6.);
                show_point(
                    ui,
                    fields,
                    through,
                    [("through-x", "Through X"), ("through-y", "Through Y")],
                );
            }
            ui.add_space(6.);
            show_point(
                ui,
                fields,
                &mut self.vertices[segment + 1],
                [("end-x", "End X"), ("end-y", "End Y")],
            );
        });
        self.show_validity(ui);
    }

    pub(super) fn show_point(&mut self, ui: &mut egui::Ui, index: usize, through: bool) {
        let segment = self.segment;
        let fields = &mut self.fields[segment];
        fields.valid = true;
        ui.push_id(segment, |ui| {
            if through {
                if let Some(point) = &mut self.through[index] {
                    show_point(ui, fields, point, [("through-x", "X"), ("through-y", "Y")]);
                }
            } else {
                let labels = if index == segment {
                    ("start-x", "start-y")
                } else {
                    ("end-x", "end-y")
                };
                show_point(
                    ui,
                    fields,
                    &mut self.vertices[index],
                    [(labels.0, "X"), (labels.1, "Y")],
                );
            }
        });
        self.show_validity(ui);
    }

    fn show_validity(&self, ui: &mut egui::Ui) {
        if !self.valid() {
            ui.colored_label(
                theme::ERROR.color(),
                "Check for short segments or a straight arc.",
            );
        }
    }

    pub(super) fn authored(&self) -> Result<SketchPath, String> {
        let point = |[x, y]: Point, [old_x, old_y]: &[CadLength; 2]| {
            Ok::<_, String>([edited_length(x, old_x)?, edited_length(y, old_y)?])
        };
        let segments = self
            .original
            .segments
            .iter()
            .enumerate()
            .map(|(index, source)| {
                let end = point(self.vertices[index + 1], &source.end)?;
                let through = self.through[index]
                    .zip(source.through.as_ref())
                    .map(|(current, original)| point(current, original))
                    .transpose()?;
                Ok(SketchPathSegment { end, through })
            });
        Ok(SketchPath {
            id: self.original.id.clone(),
            start: point(self.vertices[0], &self.original.start)?,
            segments: segments.collect::<Result<_, String>>()?,
        })
    }
}

pub(super) fn source_outlines(path: &SketchPath) -> impl Iterator<Item = Vec<Point>> + '_ {
    let point = |p: &[CadLength; 2]| p.each_ref().map(CadLength::metres);
    let mut previous = point(&path.start);
    path.segments.iter().map(move |segment| {
        let next = point(&segment.end);
        let result = outline(previous, segment.through.as_ref().map(point), next);
        previous = next;
        result
    })
}

pub(super) fn outline(start: Point, through: Option<Point>, end: Point) -> Vec<Point> {
    through
        .and_then(|point| arc_outline(start, point, end).ok())
        .unwrap_or_else(|| vec![start, end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_a_shared_vertex_moves_both_segments_and_keeps_other_expressions() {
        let point = |p: Point| p.map(|value| CadLength::literal_metres(value).unwrap());
        let through_x =
            CadLength::parse_expression("rise", &[("rise".into(), 0.02)].into()).unwrap();
        let source = SketchPath {
            id: ObjectId::new("path_1").unwrap(),
            start: point([0., 0.]),
            segments: vec![
                SketchPathSegment {
                    end: point([0.01, 0.]),
                    through: None,
                },
                SketchPathSegment {
                    end: point([0.03, 0.]),
                    through: Some([through_x, CadLength::literal_metres(0.01).unwrap()]),
                },
            ],
        };
        let mut draft = Draft::from_source(source);
        draft.vertices[1][0] = 0.009;
        assert!(draft.valid());
        let mut outlines = draft.outlines();
        let join = *outlines.next().unwrap().last().unwrap();
        assert_eq!(join, [0.009, 0.]);
        assert_eq!(outlines.next().unwrap()[0], join);
        let saved = draft.authored().unwrap();
        assert_eq!(saved.segments[0].end[0].metres(), 0.009);
        assert_eq!(
            saved.segments[1].through.as_ref().unwrap()[0].expression(),
            "rise"
        );
    }
}
