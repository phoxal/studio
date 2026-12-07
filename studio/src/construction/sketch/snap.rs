//! Sketch drawing targets and their viewport cues.

use super::{Profile, cutouts, egui, profile_fields::Outline, theme};
use phoxal::model::identity::ObjectId;
use phoxal_geometry::sketch::Arc;

type Point = [f64; 2];

pub(super) const PICK_RADIUS: f32 = 8.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    Origin,
    Point,
    Endpoint,
    Midpoint,
    LinkedMidpoint,
    Grid,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Origin => "Origin",
            Self::Point => "Sketch Point",
            Self::Endpoint => "Endpoint",
            Self::Midpoint => "Midpoint",
            Self::LinkedMidpoint => "Link to midpoint",
            Self::Grid => "Grid",
        }
    }

    pub(super) fn paint(self, view: &Outline, point: Point) {
        let painter = &view.painter;
        let center = view.project(point);
        let surface = theme::SURFACE.color();
        let color = theme::ACCENT.color();
        let stroke = egui::Stroke::new(1.6, color);
        painter.circle_filled(center, 7.5, surface);
        match self {
            Self::Origin => {
                painter.circle_stroke(center, 4.5, stroke);
                painter.line_segment(
                    [center - egui::vec2(6., 0.), center + egui::vec2(6., 0.)],
                    stroke,
                );
                painter.line_segment(
                    [center - egui::vec2(0., 6.), center + egui::vec2(0., 6.)],
                    stroke,
                );
            }
            Self::Point => super::paint_reference_point(painter, center, stroke),
            Self::Endpoint => {
                painter.rect_stroke(
                    egui::Rect::from_center_size(center, egui::Vec2::splat(9.)),
                    1.,
                    stroke,
                    egui::StrokeKind::Middle,
                );
            }
            Self::Grid => {
                for axis in [egui::Vec2::X, egui::Vec2::Y] {
                    painter.line_segment([center - 4. * axis, center + 4. * axis], stroke);
                }
            }
            Self::Midpoint | Self::LinkedMidpoint => {
                painter.add(egui::Shape::closed_line(
                    vec![
                        center + egui::vec2(0., -5.),
                        center + egui::vec2(5., 4.),
                        center + egui::vec2(-5., 4.),
                    ],
                    stroke,
                ));
            }
        }
        let text = theme::TEXT.color();
        let label =
            painter.layout_no_wrap(self.label().into(), egui::FontId::proportional(12.), text);
        let bounds = painter.clip_rect().shrink(4.);
        let padding = egui::vec2(6., 3.);
        let size = label.size() + padding * 2.;
        if size.x > bounds.width() || size.y > bounds.height() {
            return;
        }
        let right = center.x + 12.;
        let x = if right + size.x <= bounds.right() {
            right
        } else {
            center.x - size.x - 12.
        };
        let position = egui::pos2(
            x.clamp(bounds.left(), bounds.right() - size.x),
            (center.y - size.y - 7.).clamp(bounds.top(), bounds.bottom() - size.y),
        );
        let badge = egui::Rect::from_min_size(position, size);
        painter.rect_filled(badge, 4., surface);
        painter.rect_stroke(
            badge,
            4.,
            egui::Stroke::new(1., theme::BORDER.color()),
            egui::StrokeKind::Inside,
        );
        painter.galley(position + padding, label, text);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Target<'a> {
    pub(super) point: Point,
    pub(super) kind: Kind,
    pub(super) midpoint: Option<(&'a ObjectId, usize)>,
}

pub(super) fn segment<'a>(
    start: Point,
    through: Option<Point>,
    end: Point,
    source: Option<(&'a ObjectId, usize)>,
) -> impl Iterator<Item = Target<'a>> {
    let midpoint = match through {
        Some(through) => Arc::from_points(start, through, end)
            .ok()
            .map(|arc| arc.point(0.5)),
        None if start != end => Some([start[0].midpoint(end[0]), start[1].midpoint(end[1])]),
        None => None,
    };
    [start, end]
        .into_iter()
        .map(|point| Target {
            point,
            kind: Kind::Endpoint,
            midpoint: None,
        })
        .chain(midpoint.map(|point| Target {
            point,
            kind: Kind::Midpoint,
            midpoint: source,
        }))
}

pub(super) fn profile<'a>(
    profile: &Profile,
    center: Point,
    owner: Option<&'a ObjectId>,
) -> Vec<Target<'a>> {
    match profile {
        Profile::Circle(_) => Vec::new(),
        Profile::Contour(contour) => contour.snap_targets(owner).collect(),
        Profile::Rectangle(_) | Profile::Polygon(_) => cutouts::outline(profile, center)
            .windows(2)
            .enumerate()
            .flat_map(|(index, edge)| {
                segment(edge[0], None, edge[1], owner.map(|owner| (owner, index)))
            })
            .collect(),
    }
}

pub(super) fn closest<'a>(
    pointer: egui::Pos2,
    targets: impl Iterator<Item = Target<'a>>,
    bounds: egui::Rect,
    project: impl Fn(Point) -> egui::Pos2,
) -> Option<Target<'a>> {
    std::iter::once(Target {
        point: [0.; 2],
        kind: Kind::Origin,
        midpoint: None,
    })
    .chain(targets)
    .filter_map(|target| {
        let point = project(target.point);
        let distance = pointer.distance_sq(point);
        (bounds.contains(point) && distance <= PICK_RADIUS.powi(2)).then_some((target, distance))
    })
    .min_by(|(a, da), (b, db)| da.total_cmp(db).then(a.kind.cmp(&b.kind)))
    .map(|(target, _)| target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_the_nearest_visible_point_and_prioritizes_coincident_origin_and_endpoints() {
        let project = |[x, y]: Point| egui::pos2(x as f32, y as f32);
        let bounds = egui::Rect::from_min_max(egui::pos2(-10., -15.), egui::pos2(30., 15.));
        let targets = [
            Target {
                point: [0., 0.],
                kind: Kind::Endpoint,
                midpoint: None,
            },
            Target {
                point: [18., 0.],
                kind: Kind::Midpoint,
                midpoint: None,
            },
            Target {
                point: [18., 0.],
                kind: Kind::Endpoint,
                midpoint: None,
            },
            Target {
                point: [32., 0.],
                kind: Kind::Endpoint,
                midpoint: None,
            },
        ];
        let pick = |x, y| closest(egui::pos2(x, y), targets.into_iter(), bounds, project);
        assert_eq!(pick(2., 1.).unwrap().kind, Kind::Origin);
        assert_eq!(pick(17., 1.), Some(targets[2]));
        assert!(pick(29., 1.).is_none());
        assert!(pick(18., 9.).is_none());
    }

    #[test]
    fn extracts_the_true_midpoint_of_a_line_and_of_an_off_center_three_point_arc() {
        let line = segment([0.01, 0.02], None, [0.03, 0.04], None)
            .last()
            .unwrap();
        assert_eq!(
            line,
            Target {
                point: [0.02, 0.03],
                kind: Kind::Midpoint,
                midpoint: None
            }
        );
        let start = [0.04, 0.];
        let through = [0.02, (0.04_f64.powi(2) - 0.02_f64.powi(2)).sqrt()];
        let end = [-0.04, 0.];
        let arc = segment(start, Some(through), end, None).last().unwrap();
        assert_eq!(arc.kind, Kind::Midpoint);
        assert!(arc.point[0].abs() < 1e-12);
        assert!((arc.point[1] - 0.04).abs() < 1e-12);
    }
}
