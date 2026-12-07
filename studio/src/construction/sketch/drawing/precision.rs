//! Numeric input for the pending step of a click-to-draw gesture.
use super::{Point, egui, fits, theme, valid_dimension};
use crate::ui::{quantity, widgets};
use bevy::math::DVec2;
use phoxal_geometry::sketch::{Curve, Point2};

#[derive(Clone, Copy)]
pub(super) enum Placement {
    Rectangle,
    CenterRectangle,
    Circle,
    DiameterCircle,
    Line,
    MidpointLine,
    ArcThrough,
    ArcEnd,
    TangentArc(Point2),
    Point,
    SecondPoint,
    ThirdPoint(&'static str),
}

#[derive(Clone, Copy)]
enum Measure {
    Length,
    Coordinate,
    Angle,
}

#[derive(Default)]
pub(super) struct FieldActions {
    pub(super) submit: bool,
    pub(super) cancel: bool,
    pub(super) changed: bool,
}

pub(super) struct Input {
    text: [String; 2],
    length: (&'static str, f64),
    angle: (&'static str, f64),
}

impl Input {
    pub(super) fn new(ctx: &egui::Context) -> Self {
        Self {
            text: Default::default(),
            length: quantity::preferred(ctx, "m", 1.),
            angle: quantity::preferred(ctx, "rad", 1.),
        }
    }

    pub(super) fn entered(&self) -> bool {
        self.text.iter().any(|text| !text.trim().is_empty())
    }

    pub(super) fn clear(&mut self) -> bool {
        let entered = self.entered();
        self.text = Default::default();
        entered
    }

    pub(super) fn values(&self, placement: Placement) -> Result<[Option<f64>; 2], &'static str> {
        let mut values = [None; 2];
        for (index, field) in placement.fields().iter().enumerate() {
            values[index] = self.value(index, field.1)?;
        }
        Ok(values)
    }

    fn value(&self, index: usize, measure: Measure) -> Result<Option<f64>, &'static str> {
        let text = self.text[index].trim();
        if text.is_empty() {
            return Ok(None);
        }
        let (unit, factor) = self.unit(measure);
        let value = quantity::parse(text, unit).map_err(|_| match measure {
            Measure::Angle => "Enter a valid angle.",
            _ => "Enter a valid length.",
        })? * factor;
        if !value.is_finite() {
            return Err("Enter a finite value.");
        }
        match measure {
            Measure::Length if !valid_dimension(value) => Err("Use a size from 1 µm to 1,000 m."),
            Measure::Coordinate if !fits([value, 0.]) => {
                Err("Keep sketch coordinates within ±1,000 m.")
            }
            _ => Ok(Some(value)),
        }
    }

    fn unit(&self, measure: Measure) -> (&'static str, f64) {
        match measure {
            Measure::Angle => self.angle,
            _ => self.length,
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        placement: Placement,
        anchor: Point,
        cursor: Option<Point>,
        focus_first: bool,
    ) -> FieldActions {
        let hints = cursor.map(|point| placement.measured(anchor, point));
        let fields = placement.fields();
        let mut actions = FieldActions::default();
        ui.columns(fields.len(), |columns| {
            for (index, (column, &(name, measure))) in columns.iter_mut().zip(fields).enumerate() {
                let (unit, factor) = self.unit(measure);
                let label = format!("{name} ({})", quantity::symbol(unit));
                let hint = hints.map_or_else(
                    || "From pointer".to_string(),
                    |values| {
                        let decimals = match measure {
                            Measure::Angle if unit == "deg" => 3,
                            Measure::Angle => 6,
                            _ => super::super::sketch_length_precision(unit),
                        };
                        quantity::compact_trimmed(values[index] / factor, decimals)
                    },
                );
                let id = column.id().with(("drawing-measure", name));
                let response = widgets::text_field::labeled_with(
                    column,
                    &label,
                    &mut self.text[index],
                    |edit| edit.id(id).hint_text(hint),
                );
                actions.changed |= response.changed();
                if index == 0 && focus_first && response.enabled() {
                    response.request_focus();
                }
                if response.enabled() && (response.has_focus() || response.lost_focus()) {
                    if column.input_mut(|input| {
                        input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                    }) {
                        actions.submit = true;
                        response.request_focus();
                    }
                    if column.input_mut(|input| {
                        input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                    }) {
                        actions.cancel = true;
                        response.surrender_focus();
                    }
                }
                if self.value(index, measure).is_err() {
                    column.painter().rect_stroke(
                        response.rect,
                        theme::FIELD_RADIUS,
                        egui::Stroke::new(1., theme::ERROR.color()),
                        egui::StrokeKind::Inside,
                    );
                }
            }
        });
        actions
    }
}

pub(super) fn input_region(bounds: egui::Rect, anchor: egui::Pos2) -> Option<egui::Rect> {
    let bounds = bounds.shrink(8.);
    let width = bounds.width().min(252.);
    let height = 172.;
    if width < 188. || bounds.height() < height {
        return None;
    }
    let left = if anchor.x + 14. + width <= bounds.right() {
        anchor.x + 14.
    } else {
        anchor.x - 14. - width
    };
    let top = if anchor.y + 16. + height <= bounds.bottom() {
        anchor.y + 16.
    } else {
        anchor.y - 16. - height
    };
    let pos = egui::pos2(
        left.clamp(bounds.left(), bounds.right() - width),
        top.clamp(bounds.top(), bounds.bottom() - height),
    );
    Some(egui::Rect::from_min_size(pos, egui::vec2(width, height)))
}

pub(super) fn paint_shortcut(painter: &egui::Painter, bounds: egui::Rect, anchor: egui::Pos2) {
    let color = theme::TEXT.color();
    let label = painter.layout_no_wrap(
        "Tab · Exact input".into(),
        egui::FontId::proportional(12.),
        color,
    );
    let padding = egui::vec2(6., 3.);
    let size = label.size() + 2. * padding;
    let place = |offset| egui::Rect::from_min_size(anchor + offset, size);
    if let Some(badge) = [
        egui::vec2(14., 16.),
        egui::vec2(-14. - size.x, 16.),
        egui::vec2(14., -16. - size.y),
        egui::vec2(-14. - size.x, -16. - size.y),
    ]
    .map(place)
    .into_iter()
    .find(|rect| bounds.shrink(4.).contains_rect(*rect))
    {
        painter.rect_filled(badge, 4., theme::VIEWPORT_SURFACE.color());
        painter.rect_stroke(
            badge,
            4.,
            egui::Stroke::new(1., theme::VIEWPORT_EDGE.color()),
            egui::StrokeKind::Inside,
        );
        painter.galley(badge.min + padding, label, color);
    }
}

impl Placement {
    fn fields(self) -> &'static [(&'static str, Measure)] {
        use Measure::{Angle, Coordinate, Length};
        match self {
            Self::Rectangle | Self::CenterRectangle => &[("Width", Length), ("Height", Length)],
            Self::Circle | Self::DiameterCircle => &[("Diameter", Length)],
            Self::Line | Self::MidpointLine => &[("Length", Length), ("Angle", Angle)],
            Self::ArcThrough => &[("Through X", Coordinate), ("Through Y", Coordinate)],
            Self::ArcEnd => &[("End X", Coordinate), ("End Y", Coordinate)],
            Self::TangentArc(_) => &[("Radius", Length), ("Sweep", Angle)],
            Self::Point | Self::SecondPoint | Self::ThirdPoint(_) => {
                &[("X", Coordinate), ("Y", Coordinate)]
            }
        }
    }

    pub(super) fn measured(self, anchor: Point, point: Point) -> [f64; 2] {
        let [dx, dy] = (DVec2::from(point) - DVec2::from(anchor)).to_array();
        match self {
            Self::Rectangle => [dx.abs(), dy.abs()],
            Self::CenterRectangle => [2. * dx.abs(), 2. * dy.abs()],
            Self::Circle => [2. * dx.hypot(dy), 0.],
            Self::DiameterCircle => [dx.hypot(dy), 0.],
            Self::Line => [dx.hypot(dy), dy.atan2(dx)],
            Self::MidpointLine => [2. * dx.hypot(dy), dy.atan2(dx)],
            Self::TangentArc(direction) => {
                match Curve::tangent_arc(anchor.into(), direction, point.into()) {
                    Some(Curve::Circular { radius, sweep, .. }) => [radius, sweep],
                    _ => [0., std::f64::consts::FRAC_PI_2],
                }
            }
            Self::ArcThrough
            | Self::ArcEnd
            | Self::Point
            | Self::SecondPoint
            | Self::ThirdPoint(_) => point,
        }
    }

    pub(super) fn point(
        self,
        anchor: Point,
        cursor: Option<Point>,
        exact: [Option<f64>; 2],
    ) -> Point {
        let pointer = cursor.unwrap_or(anchor);
        let measured = self.measured(anchor, pointer);
        let [a, b] = std::array::from_fn(|i| exact[i].unwrap_or(measured[i]));
        match self {
            Self::Rectangle | Self::CenterRectangle => {
                let multiplier = if matches!(self, Self::CenterRectangle) {
                    0.5
                } else {
                    1.
                };
                [
                    anchor[0] + multiplier * a.copysign(pointer[0] - anchor[0]),
                    anchor[1] + multiplier * b.copysign(pointer[1] - anchor[1]),
                ]
            }
            Self::Circle | Self::DiameterCircle => {
                let direction = (DVec2::from(pointer) - DVec2::from(anchor))
                    .try_normalize()
                    .unwrap_or(DVec2::X);
                let radius = if matches!(self, Self::Circle) {
                    a * 0.5
                } else {
                    a
                };
                (DVec2::from(anchor) + radius * direction).to_array()
            }
            Self::Line | Self::MidpointLine => {
                let (sine, cosine) = b.sin_cos();
                let offset = if matches!(self, Self::MidpointLine) {
                    a / 2.
                } else {
                    a
                };
                let clean_axis = |value: f64| {
                    if value.abs() <= 4. * f64::EPSILON {
                        0.
                    } else {
                        value
                    }
                };
                [
                    anchor[0] + offset * clean_axis(cosine),
                    anchor[1] + offset * clean_axis(sine),
                ]
            }
            Self::TangentArc(direction) => {
                let (sine, cosine) = b.abs().sin_cos();
                (Point2::from(anchor)
                    + a * (sine * direction + (1. - cosine) * b.signum() * direction.perp()))
                .to_array()
            }
            Self::ArcThrough
            | Self::ArcEnd
            | Self::Point
            | Self::SecondPoint
            | Self::ThirdPoint(_) => [a, b],
        }
    }

    pub(super) fn action(self, construction: bool) -> &'static str {
        match self {
            Self::Rectangle | Self::CenterRectangle => "Place Rectangle",
            Self::Circle | Self::DiameterCircle => "Place Circle",
            Self::Line if construction => "Place Construction Line",
            Self::Line | Self::MidpointLine => "Place Segment",
            Self::ArcThrough => "Set Through Point",
            Self::ArcEnd | Self::TangentArc(_) => "Place Arc",
            Self::Point => "Place Point",
            Self::SecondPoint => "Set Second Point",
            Self::ThirdPoint(action) => action,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(text: [&str; 2]) -> Input {
        Input {
            text: text.map(str::to_string),
            length: ("mm", 0.001),
            angle: ("deg", std::f64::consts::PI / 180.),
        }
    }

    #[test]
    fn rectangle_dimensions_lock_independently_and_follow_the_pointer_quadrant() {
        let fields = input(["10 cm", "60"]);
        let values = fields.values(Placement::Rectangle).unwrap();
        assert_eq!(values, [Some(0.1), Some(0.06)]);
        assert_eq!(
            Placement::Rectangle.point([0., 0.], Some([-0.02, 0.045]), values),
            [-0.1, 0.06],
        );
        let values = input(["100", ""]).values(Placement::Rectangle).unwrap();
        assert_eq!(
            Placement::Rectangle.point([0., 0.], Some([0.02, -0.035]), values),
            [0.1, -0.035],
        );
    }

    #[test]
    fn circle_line_and_arc_have_exact_engineering_inputs() {
        let values = input(["32", ""]).values(Placement::Circle).unwrap();
        assert_eq!(Placement::Circle.point([0., 0.], None, values), [0.016, 0.]);
        let values = input(["25", "90 deg"]).values(Placement::Line).unwrap();
        assert_eq!(Placement::Line.point([0., 0.], None, values), [0., 0.025]);
        assert_eq!(
            Placement::MidpointLine.point([0., 0.], None, values),
            [0., 0.0125],
        );
        let through = input(["-15", "20"]);
        for stage in [Placement::ArcThrough, Placement::ArcEnd] {
            let values = through.values(stage).unwrap();
            assert_eq!(stage.point([0., 0.], None, values), [-0.015, 0.02]);
        }
    }

    #[test]
    fn incomplete_units_and_out_of_range_values_are_not_applied() {
        for value in ["0", "-1", "3 deg", "1500 m", "10 mm +"] {
            assert!(input([value, "60"]).values(Placement::Rectangle).is_err());
        }
        assert!(input(["-15", "0"]).values(Placement::ArcEnd).is_ok());
    }

    #[test]
    fn input_region_flips_away_from_viewport_edges() {
        let clear = egui::Rect::from_min_size(egui::pos2(300., 100.), egui::vec2(360., 500.));
        for pointer in [
            clear.left_top() + egui::vec2(18., 18.),
            clear.right_bottom() - egui::vec2(18., 18.),
        ] {
            let region = input_region(clear, pointer).unwrap();
            assert!(clear.contains_rect(region));
            assert!(!region.contains(pointer));
            assert!(region.distance_to_pos(pointer) < 24.);
        }
    }
}
