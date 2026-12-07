//! Screen-space dimension lines and leaders anchored to projected model geometry.
use super::{Role, egui, theme};
use egui::{Pos2, Rect, Stroke, Vec2};

#[derive(Clone, Copy)]
pub(in crate::construction::sketch) enum Geometry {
    Linear {
        endpoints: [Pos2; 2],
        outside: Vec2,
    },
    Radial {
        center: Pos2,
        rims: [Pos2; 4],
        diameter: bool,
    },
    Offset {
        witnesses: [Option<[Pos2; 2]>; 8],
    },
}

pub(super) enum Layout {
    Linear {
        geometry: [Pos2; 2],
        dimension: [Pos2; 2],
        label: Rect,
    },
    Radial {
        origin: Pos2,
        rim: Pos2,
        elbow: Pos2,
        label: Rect,
        diameter: bool,
    },
    Offset {
        witnesses: [Pos2; 2],
        tip: Pos2,
        elbow: Pos2,
        label: Rect,
    },
}

impl Geometry {
    pub(in crate::construction::sketch) fn line(endpoints: [Pos2; 2]) -> Self {
        let [a, b] = endpoints;
        let edge = b - a;
        let mut outside = egui::vec2(edge.y, -edge.x).normalized();
        if outside.y > 0. || (outside.y == 0. && outside.x > 0.) {
            outside = -outside;
        }
        Self::Linear { endpoints, outside }
    }

    pub(in crate::construction::sketch) fn outward(self, winding: f64) -> Self {
        match self {
            Self::Linear { endpoints, .. } if winding != 0. && winding.is_finite() => {
                let outside =
                    (endpoints[1] - endpoints[0]).normalized().rot90() * -(winding.signum() as f32);
                Self::Linear { endpoints, outside }
            }
            _ => self,
        }
    }

    pub(in crate::construction::sketch) fn diameter(center: Pos2, radius: f32) -> Self {
        Self::Radial {
            center,
            rims: [
                egui::vec2(0.8, -0.6),
                egui::vec2(-0.8, -0.6),
                egui::vec2(-0.8, 0.6),
                egui::vec2(0.8, 0.6),
            ]
            .map(|direction| center + radius * direction),
            diameter: true,
        }
    }

    pub(super) fn circular_bounds(self) -> Option<Rect> {
        match self {
            Self::Radial {
                center,
                rims,
                diameter: true,
            } => {
                let radius = center.distance(rims[0]);
                Some(Rect::from_center_size(center, Vec2::splat(2. * radius)))
            }
            _ => None,
        }
    }

    pub(super) fn place(
        self,
        size: Vec2,
        bounds: Rect,
        occupied: &[Rect],
        obstacles: &[Rect],
    ) -> Option<Layout> {
        let fits = |layout: &Layout| {
            let label = layout.label();
            bounds.contains_rect(label)
                && occupied
                    .iter()
                    .all(|other| !label.expand(5.).intersects(*other))
        };
        match self {
            Self::Linear { endpoints, outside } => {
                let [a, b] = endpoints;
                if a.distance(b) < 15. || !bounds.expand(4.).intersects(Rect::from_two_pos(a, b)) {
                    return None;
                }
                let space = 15. + (outside.x.abs() * size.x + outside.y.abs() * size.y) * 0.4;
                [
                    space,
                    space + 22.,
                    0.65 * space,
                    0.40 * space,
                    -space,
                    -space - 22.,
                ]
                .into_iter()
                .flat_map(|offset| {
                    let dimension = endpoints.map(|point| point + offset * outside);
                    [0.5, 0.2, 0.8]
                        .into_iter()
                        .map(move |fraction| Layout::Linear {
                            geometry: endpoints,
                            dimension,
                            label: Rect::from_center_size(
                                dimension[0].lerp(dimension[1], fraction),
                                size,
                            ),
                        })
                })
                .find(|layout| {
                    let Layout::Linear { dimension, .. } = layout else {
                        unreachable!("linear dimension candidates")
                    };
                    fits(layout)
                        && obstacles
                            .iter()
                            .all(|region| clip_line(*dimension, region.expand(3.)).is_none())
                })
            }
            Self::Offset { witnesses } => {
                let candidates = witnesses.into_iter().flatten().filter(|witnesses| {
                    witnesses
                        .iter()
                        .all(|&point| bounds.expand(3.).contains(point))
                });
                candidates
                    .flat_map(|witnesses| {
                        [witnesses, [witnesses[1], witnesses[0]]]
                            .into_iter()
                            .flat_map(move |[start, tip]| {
                                let direction = (tip - start).normalized();
                                [direction, direction.rot90(), -direction.rot90()]
                                    .into_iter()
                                    .flat_map(move |direction| {
                                        [18., 36.].into_iter().map(move |length| {
                                            let elbow = tip + length * direction;
                                            let side = if direction.x < 0. { -1. } else { 1. };
                                            let label = Rect::from_center_size(
                                                elbow + egui::vec2(side * (9. + size.x * 0.5), 0.),
                                                size,
                                            );
                                            Layout::Offset {
                                                witnesses,
                                                tip,
                                                elbow,
                                                label,
                                            }
                                        })
                                    })
                            })
                    })
                    .find(fits)
            }
            Self::Radial {
                center,
                rims,
                diameter,
            } => [1., -1.]
                .into_iter()
                .flat_map(|shelf| {
                    rims.into_iter()
                        .filter(|&rim| bounds.expand(2.).contains(rim))
                        .flat_map(move |rim| {
                            let radial = rim - center;
                            let radius = radial.length();
                            let outward = radial / radius;
                            let side = shelf * if outward.x >= 0. { 1. } else { -1. };
                            let origin = if diameter { center - radial } else { center };
                            [18., 36.]
                                .into_iter()
                                .filter(move |_| radius.is_finite() && radius >= 5.)
                                .map(move |offset| {
                                    let elbow = rim + offset * outward;
                                    let label = Rect::from_center_size(
                                        elbow + egui::vec2(side * (12. + size.x * 0.5), 0.),
                                        size,
                                    );
                                    Layout::Radial {
                                        origin,
                                        rim,
                                        elbow,
                                        label,
                                        diameter,
                                    }
                                })
                        })
                })
                .find(fits),
        }
    }
}

impl Layout {
    pub(super) fn label(&self) -> Rect {
        match self {
            Self::Linear { label, .. }
            | Self::Radial { label, .. }
            | Self::Offset { label, .. } => *label,
        }
    }

    pub(super) fn paint(&self, painter: &egui::Painter, role: Role, color: egui::Color32) {
        let stroke = Stroke::new(1., color);
        let primary = |points: [Pos2; 2]| {
            if role == Role::Driving {
                painter.line_segment(points, stroke);
            } else {
                let bounds = painter.clip_rect();
                if let Some([a, b]) = clip_line(points, bounds) {
                    painter.extend(egui::Shape::dashed_line(&[a, b], stroke, 4., 3.));
                }
            }
        };
        match *self {
            Self::Linear {
                geometry,
                dimension: [a, b],
                ..
            } => {
                for (from, to) in geometry.into_iter().zip([a, b]) {
                    let extend = (to - from).normalized();
                    painter.line_segment([from + 4. * extend, to + 5. * extend], stroke);
                }
                primary([a, b]);
                let direction = (b - a).normalized();
                arrow(painter, a, direction, stroke, role);
                arrow(painter, b, -direction, stroke, role);
            }
            Self::Offset {
                witnesses,
                tip,
                elbow,
                label,
            } => {
                primary(witnesses);
                let witness = (witnesses[1] - witnesses[0]).normalized().rot90() * 4.;
                for point in witnesses {
                    painter.line_segment([point - witness, point + witness], stroke);
                }
                primary([tip, elbow]);
                let label_edge = if elbow.x < label.center().x {
                    label.left()
                } else {
                    label.right()
                };
                primary([elbow, egui::pos2(label_edge, elbow.y)]);
            }
            Self::Radial {
                origin,
                rim,
                elbow,
                label,
                diameter,
            } => {
                primary([origin, elbow]);
                let edge = if elbow.x < label.center().x {
                    label.left()
                } else {
                    label.right()
                };
                primary([elbow, egui::pos2(edge, elbow.y)]);
                let direction = (elbow - rim).normalized();
                arrow(painter, rim, direction, stroke, role);
                if diameter {
                    arrow(painter, origin, -direction, stroke, role);
                } else if painter.clip_rect().contains(origin) {
                    painter.line_segment(
                        [origin - egui::vec2(4., 0.), origin + egui::vec2(4., 0.)],
                        stroke,
                    );
                    painter.line_segment(
                        [origin - egui::vec2(0., 4.), origin + egui::vec2(0., 4.)],
                        stroke,
                    );
                }
            }
        }
    }
}

fn arrow(painter: &egui::Painter, tip: Pos2, back: Vec2, stroke: Stroke, role: Role) {
    let edge = egui::vec2(-back.y, back.x) * 2.5;
    let base = tip + back * 7.;
    let points = vec![base + edge, tip, base - edge];
    if role == Role::Driving {
        painter.add(egui::Shape::convex_polygon(
            points,
            stroke.color,
            Stroke::NONE,
        ));
    } else {
        painter.add(egui::Shape::line(points, stroke));
    }
}

// Limit dashed segments to the visible canvas even when an arc center is far away.
fn clip_line([a, b]: [Pos2; 2], bounds: Rect) -> Option<[Pos2; 2]> {
    let delta = b - a;
    let mut lower: f32 = 0.;
    let mut upper: f32 = 1.;
    for (p, q) in [
        (-delta.x, a.x - bounds.left()),
        (delta.x, bounds.right() - a.x),
        (-delta.y, a.y - bounds.top()),
        (delta.y, bounds.bottom() - a.y),
    ] {
        if p == 0. {
            if q < 0. {
                return None;
            }
        } else if p < 0. {
            lower = lower.max(q / p);
        } else {
            upper = upper.min(q / p);
        }
    }
    (lower <= upper).then_some([a + lower * delta, a + upper * delta])
}

pub(super) fn label_background(painter: &egui::Painter, label: Rect, hovered: bool) {
    painter.rect_filled(
        label,
        3.,
        if hovered {
            theme::SELECTED.color()
        } else {
            theme::VIEWPORT_SURFACE.color()
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arc_leader_tries_another_exact_point_when_the_apex_is_near_the_edge() {
        let center = egui::pos2(130., 75.);
        let apex = egui::pos2(180., 75.);
        let lower_rim = egui::pos2(130., 125.);
        let bounds = Rect::from_min_size(Pos2::ZERO, egui::vec2(200., 180.));
        let layout = Geometry::Radial {
            center,
            rims: [apex, lower_rim, apex, lower_rim],
            diameter: false,
        }
        .place(egui::vec2(50., 20.), bounds, &[], &[])
        .unwrap();
        let Layout::Radial { rim, label, .. } = layout else {
            panic!("expected a radial leader");
        };
        assert_eq!(rim, lower_rim);
        assert!(bounds.contains_rect(label));
    }

    #[test]
    fn a_closed_contour_offsets_a_bottom_dimension_outside_its_geometry() {
        let endpoints = [egui::pos2(40., 80.), egui::pos2(120., 80.)];
        let bounds = Rect::from_min_size(Pos2::ZERO, egui::vec2(170., 150.));
        let layout = Geometry::line(endpoints)
            .outward(1.)
            .place(egui::vec2(40., 20.), bounds, &[], &[])
            .unwrap();
        assert!(layout.label().top() > endpoints[0].y);
    }

    #[test]
    fn a_compact_linear_label_moves_along_its_line_to_clear_a_hole() {
        let geometry = Geometry::line([egui::pos2(28., 190.), egui::pos2(28., 10.)]);
        let bounds = Rect::from_min_size(Pos2::ZERO, egui::vec2(180., 200.));
        let hole = Geometry::diameter(egui::pos2(85., 100.), 24.)
            .circular_bounds()
            .unwrap();
        let label = geometry
            .place(egui::vec2(46., 22.), bounds, &[hole], &[])
            .unwrap()
            .label();
        assert!(bounds.contains_rect(label));
        assert!(!label.intersects(hole));
        assert_ne!(label.center().y, 100.);
    }

    #[test]
    fn a_compact_dimension_line_avoids_a_hole_when_it_has_to_move_inside() {
        let geometry = Geometry::line([egui::pos2(36., 190.), egui::pos2(36., 10.)]);
        let bounds = Rect::from_min_size(Pos2::ZERO, egui::vec2(180., 200.));
        let hole = Geometry::diameter(egui::pos2(75., 145.), 10.)
            .circular_bounds()
            .unwrap();
        let Layout::Linear {
            dimension, label, ..
        } = geometry
            .place(egui::vec2(46., 22.), bounds, &[hole], &[hole])
            .unwrap()
        else {
            panic!("expected a linear dimension");
        };
        assert!(bounds.contains_rect(label));
        assert!(dimension[0].x > hole.right());
        assert!(clip_line(dimension, hole.expand(3.)).is_none());
    }
}
