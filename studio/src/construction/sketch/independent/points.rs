//! Reference points share drawing, selection and history with the other Sketch geometry.
use super::{Draft, ObjectId, Outline, Selection, theme, widgets};
use crate::construction::sketch::profile_fields::{PointDraft, fits};
use crate::source::{SketchPoint, SketchSegmentRef};
use crate::ui::icons::Icon;
use crate::ui::quantity;
use bevy_egui::egui;

pub(super) struct ReferencePoint {
    pub(super) id: ObjectId,
    pub(super) coordinates: PointDraft,
    pub(super) midpoint: Option<SketchSegmentRef>,
}

impl ReferencePoint {
    pub(super) fn from_source(point: &SketchPoint) -> Self {
        Self {
            id: point.id.clone(),
            coordinates: PointDraft::from_cad(0, &point.position),
            midpoint: point.midpoint.clone(),
        }
    }

    pub(super) fn authored(&self) -> Result<SketchPoint, String> {
        Ok(SketchPoint {
            id: self.id.clone(),
            position: self.coordinates.authored()?,
            midpoint: self.midpoint.clone(),
        })
    }

    pub(super) fn label(&self) -> String {
        self.id
            .as_str()
            .strip_prefix("point_")
            .map_or_else(|| self.id.to_string(), |number| format!("Point {number}"))
    }

    pub(super) fn move_to(&mut self, position: [f64; 2]) -> Result<Option<&'static str>, String> {
        if !fits(position) {
            return Err("Keep Sketch coordinates within ±1,000 m.".into());
        }
        let authored = self.coordinates.authored()?;
        let editable = authored
            .each_ref()
            .map(crate::source::CadLength::is_literal);
        let notice = match editable {
            [false, false] => return Err("Both coordinates follow expressions.".into()),
            [false, true] => Some("X follows an expression."),
            [true, false] => Some("Y follows an expression."),
            [true, true] => None,
        };
        let next = std::array::from_fn(|axis| {
            if editable[axis] {
                position[axis]
            } else {
                self.coordinates.position[axis]
            }
        });
        self.coordinates.set_position(next);
        Ok(notice)
    }
}

impl Draft {
    pub(in crate::construction::sketch) fn show_selected_point(&mut self, ui: &mut egui::Ui) {
        if let Some(Selection::Point(index)) = self.selected_item() {
            ui.strong(self.reference_points[index].label());
            if let Some(segment) = &self.reference_points[index].midpoint {
                let source = self.segment_label(segment);
                let point = &mut self.reference_points[index];
                let (unit, factor) = quantity::preferred(ui.ctx(), "m", 1.);
                let precision = super::super::sketch_length_precision(unit);
                ui.columns(2, |columns| {
                    for ((column, axis), value) in columns
                        .iter_mut()
                        .zip(["X", "Y"])
                        .zip(point.coordinates.position)
                    {
                        column.weak(axis);
                        column.label(format!(
                            "{} {unit}",
                            quantity::coordinate(value / factor, precision)
                        ));
                    }
                });
                let detach = egui::containers::Sides::new()
                    .height(30.)
                    .show(
                        ui,
                        |ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(format!("Midpoint · {source}")).weak(),
                                )
                                .truncate(),
                            )
                            .on_hover_text(format!("This point follows the midpoint of {source}."));
                        },
                        |ui| {
                            widgets::button::toolbar_icon(
                                ui,
                                Icon::Clear,
                                "Detach midpoint",
                                "Keep this point at its current coordinates.",
                                None,
                                true,
                            )
                            .clicked()
                        },
                    )
                    .1;
                if detach {
                    point.midpoint = None;
                }
            } else {
                self.show_solved_point(ui, index);
            }
            ui.separator();
        }
    }

    pub(super) fn uses_midpoint_source(&self, owner: &ObjectId) -> bool {
        self.reference_points.iter().any(|point| {
            point
                .midpoint
                .as_ref()
                .is_some_and(|segment| &segment.owner == owner)
        })
    }

    pub(super) fn paint_point_midpoints(&self, view: &Outline, occupied: &mut Vec<egui::Rect>) {
        let color = theme::ACCENT.color();
        for point in self
            .reference_points
            .iter()
            .filter(|point| point.midpoint.is_some())
        {
            let center = view.project(point.coordinates.position) + egui::vec2(-13., 13.);
            let rect = egui::Rect::from_center_size(center, egui::Vec2::splat(16.));
            occupied.push(rect);
            view.painter.rect(
                rect,
                3.,
                theme::CANVAS.color(),
                egui::Stroke::new(1., color),
                egui::StrokeKind::Inside,
            );
            view.painter.add(egui::Shape::closed_line(
                vec![
                    center + egui::vec2(0., -4.),
                    center + egui::vec2(4., 3.),
                    center + egui::vec2(-4., 3.),
                ],
                egui::Stroke::new(1.3, color),
            ));
        }
    }

    pub(in crate::construction::sketch) fn can_add_point(&self) -> bool {
        self.reference_points.len() < crate::source::ComponentSketch::MAX_POINTS
    }

    pub(super) fn add_point(
        &mut self,
        position: [f64; 2],
        midpoint: Option<SketchSegmentRef>,
    ) -> Result<(), String> {
        if !self.can_add_point() {
            return Err("This Sketch already has 64 points.".into());
        }
        let id = loop {
            let number = self.next_point;
            self.next_point = number.checked_add(1).unwrap_or(1);
            let id = ObjectId::new(format!("point_{number}")).unwrap();
            if !self.contains(&id) {
                break id;
            }
        };
        self.focus(Some(Selection::Point(self.reference_points.len())));
        self.reference_points.push(ReferencePoint {
            id,
            coordinates: PointDraft::new(0, position),
            midpoint,
        });
        Ok(())
    }

    pub(in crate::construction::sketch) fn point_count(&self) -> usize {
        self.reference_points.len()
    }
}
