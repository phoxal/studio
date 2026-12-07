use super::{Fields, edited_length, egui, literal_length, show_point, theme};
use crate::source::{CadLength, SketchConstructionLine};
use phoxal::model::identity::ObjectId;

pub(super) struct Draft {
    pub(super) id: ObjectId,
    pub(super) endpoints: [[f64; 2]; 2],
    original: Option<SketchConstructionLine>,
    fields: Fields,
}

impl Draft {
    pub(super) fn new(id: ObjectId, start: [f64; 2], end: [f64; 2]) -> Self {
        Self {
            id,
            endpoints: [start, end],
            original: None,
            fields: Fields::default(),
        }
    }

    pub(super) fn from_source(line: &SketchConstructionLine) -> Self {
        Self {
            id: line.id.clone(),
            endpoints: line.endpoints(),
            original: Some(line.clone()),
            fields: Fields::default(),
        }
    }

    pub(super) fn label(&self) -> String {
        self.id
            .as_str()
            .strip_prefix("line_")
            .and_then(|number| number.parse::<usize>().ok())
            .map_or_else(
                || format!("Construction line · {}", self.id),
                |number| format!("Construction line {number}"),
            )
    }

    pub(super) fn valid(&self) -> bool {
        let [start, end] = self.endpoints;
        self.fields.all_valid() && SketchConstructionLine::has_valid_length(start, end)
    }

    pub(super) fn set_dragged_point(&mut self, index: usize, position: [f64; 2]) {
        self.endpoints[index] = position;
        self.fields = Fields::default();
    }

    pub(super) fn length_unavailable(&self) -> Option<String> {
        self.original.as_ref().and_then(|line| {
            line.end
                .iter()
                .any(|length| !length.is_literal())
                .then(|| "Edit the endpoint expression to change this length.".into())
        })
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui) {
        super::PaletteTarget::Dimensions.reveal(ui);
        self.fields.valid = true;
        let [start, end] = &mut self.endpoints;
        show_point(
            ui,
            &mut self.fields,
            start,
            [("start-x", "Start X"), ("start-y", "Start Y")],
        );
        ui.add_space(6.);
        show_point(
            ui,
            &mut self.fields,
            end,
            [("end-x", "End X"), ("end-y", "End Y")],
        );
        if !SketchConstructionLine::has_valid_length(*start, *end) {
            ui.colored_label(
                theme::ERROR.color(),
                "Keep the endpoints at least 1 µm apart.",
            );
        }
    }

    pub(super) fn authored(&self) -> Result<SketchConstructionLine, String> {
        let [start, end] = self.endpoints;
        let point = |[x, y]: [f64; 2],
                     original: Option<&[CadLength; 2]>|
         -> Result<[CadLength; 2], String> {
            match original {
                Some([old_x, old_y]) => Ok([edited_length(x, old_x)?, edited_length(y, old_y)?]),
                None => Ok([literal_length(x)?, literal_length(y)?]),
            }
        };
        Ok(SketchConstructionLine {
            id: self.id.clone(),
            start: point(start, self.original.as_ref().map(|line| &line.start))?,
            end: point(end, self.original.as_ref().map(|line| &line.end))?,
        })
    }
}

pub(super) fn paint(painter: &egui::Painter, points: [egui::Pos2; 2], stroke: egui::Stroke) {
    if let Some(visible) = clip_segment(points, painter.clip_rect().expand(stroke.width)) {
        painter.extend(egui::Shape::dashed_line(&visible, stroke, 6., 4.));
    }
}

pub(super) fn clip_segment(
    [start, end]: [egui::Pos2; 2],
    rect: egui::Rect,
) -> Option<[egui::Pos2; 2]> {
    if !start.is_finite() || !end.is_finite() {
        return None;
    }
    let delta = end - start;
    let (mut enter, mut exit) = (0_f32, 1_f32);
    for (origin, distance, min, max) in [
        (start.x, delta.x, rect.min.x, rect.max.x),
        (start.y, delta.y, rect.min.y, rect.max.y),
    ] {
        if distance == 0. {
            if origin < min || origin > max {
                return None;
            }
        } else {
            let a = (min - origin) / distance;
            let b = (max - origin) / distance;
            enter = enter.max(a.min(b));
            exit = exit.min(a.max(b));
        }
    }
    // Clip before tessellating so zooming into a long reference stays cheap.
    (enter < exit).then(|| [start + enter * delta, start + exit * delta])
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Rect, pos2};

    #[test]
    fn long_lines_are_clipped_before_dash_tessellation() {
        let rect = Rect::from_min_max(pos2(0., 0.), pos2(100., 100.));
        let [start, end] = clip_segment([pos2(-1e6, 30.), pos2(1e6, 30.)], rect).unwrap();
        assert!((start.x - 0.).abs() < 0.1);
        assert!((end.x - 100.).abs() < 0.1);
        assert_eq!([start.y, end.y], [30., 30.]);
        assert!(clip_segment([pos2(-1e6, 300.), pos2(1e6, 300.)], rect).is_none());
    }
}
