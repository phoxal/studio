use super::{
    Draft, Outline, Pick, Picked, Profile, Selection, egui, equal_diameters, theme, widgets,
};
use crate::{
    source::{CadContourAxis, SketchLineConstraint, SketchLineRelation, SketchSegmentRef},
    ui::icons::{self, Icon},
};

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Constraint {
    Lines(SketchLineConstraint),
    Diameters([equal_diameters::Circle; 2]),
    Axis(SketchSegmentRef, CadContourAxis),
}

impl Constraint {
    fn kind(&self) -> (&'static str, Icon) {
        match self {
            Self::Lines(line) => match line.relation {
                SketchLineRelation::Parallel => ("Parallel", Icon::Parallel),
                SketchLineRelation::Perpendicular => ("Perpendicular", Icon::Perpendicular),
                SketchLineRelation::Equal => ("Equal length", Icon::Equal),
            },
            Self::Diameters(_) => ("Equal diameter", Icon::Equal),
            Self::Axis(_, CadContourAxis::Horizontal) => ("Horizontal", Icon::Horizontal),
            Self::Axis(_, CadContourAxis::Vertical) => ("Vertical", Icon::Vertical),
        }
    }
}

pub(super) struct Glyph {
    pub(super) constraint: Constraint,
    pub(super) center: egui::Pos2,
}

impl Draft {
    pub(super) fn constraint_glyphs(&self, view: &Outline) -> Vec<Glyph> {
        let mut glyphs = self.diameter_glyphs(view);
        self.line_constraint_glyphs(view, &mut glyphs);
        for profile in &self.profiles {
            if let Profile::Contour(contour) = &profile.shape {
                glyphs.extend(contour.axis_glyphs(view).map(|(edge, axis, center)| Glyph {
                    constraint: Constraint::Axis(
                        SketchSegmentRef {
                            owner: profile.id.clone(),
                            edge,
                        },
                        axis,
                    ),
                    center,
                }));
            }
        }
        glyphs
    }

    pub(super) fn interact_constraints(
        &mut self,
        ui: &mut egui::Ui,
        view: &Outline,
        glyphs: &[Glyph],
    ) -> (Vec<egui::Rect>, Option<usize>, bool) {
        let mut bounds = Vec::new();
        let mut hovered = None;
        let mut hit = None;
        let mut remove = false;
        let mut dismiss = false;
        for (index, glyph) in glyphs.iter().enumerate() {
            let rect = egui::Rect::from_center_size(glyph.center, egui::Vec2::splat(18.));
            bounds.push(rect);
            if !view.response.rect.contains_rect(rect)
                || self.point_drag.is_some()
                || self.editing_dimension()
            {
                continue;
            }
            let (label, _) = glyph.constraint.kind();
            let response = ui.interact(
                rect,
                view.response.id.with(("constraint", index)),
                egui::Sense::click(),
            );
            let selected = self.constraint.as_ref() == Some(&glyph.constraint);
            response.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::SelectableLabel,
                    ui.is_enabled(),
                    selected,
                    label,
                )
            });
            if response.contains_pointer() {
                hovered = Some(index);
            }
            if response.clicked() && !crate::ui::click_modifiers(ui.ctx(), &response).alt {
                hit = Some(glyph.constraint.clone());
            }
            if selected
                && ui.memory(|memory| {
                    memory.has_focus(response.id) || memory.had_focus_last_frame(response.id)
                })
            {
                remove |= ui.input_mut(|input| {
                    input.consume_key(egui::Modifiers::NONE, egui::Key::Delete)
                        || input.consume_key(egui::Modifiers::NONE, egui::Key::Backspace)
                });
                dismiss |= ui
                    .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            }
            response.on_hover_text(format!(
                "{label}. Select to show its geometry. Delete removes the relationship."
            ));
        }
        let picked = hit.is_some();
        if remove {
            self.remove_constraint();
            ui.ctx().request_repaint();
        } else if dismiss {
            self.focus(None);
        } else if let Some(constraint) = hit {
            self.select_constraint(constraint);
        }
        (
            bounds,
            hovered,
            picked || remove || dismiss || hovered.is_some(),
        )
    }

    pub(super) fn paint_constraints(
        &self,
        view: &Outline,
        glyphs: Vec<Glyph>,
        rects: &[egui::Rect],
        hover: Option<usize>,
    ) {
        for (index, (glyph, rect)) in glyphs.into_iter().zip(rects).enumerate() {
            let selected = self.constraint.as_ref() == Some(&glyph.constraint);
            let color = theme::ACCENT.color();
            view.painter.rect(
                *rect,
                3.,
                if selected {
                    theme::SELECTED.color()
                } else {
                    theme::CANVAS.color()
                },
                egui::Stroke::new(
                    if selected || hover == Some(index) {
                        2.
                    } else {
                        1.
                    },
                    color,
                ),
                egui::StrokeKind::Inside,
            );
            icons::paint_sized(
                &view.painter,
                glyph.center,
                glyph.constraint.kind().1,
                color,
                12.,
            );
        }
    }

    fn select_constraint(&mut self, constraint: Constraint) {
        let picks = match &constraint {
            Constraint::Lines(line) => [&line.reference, &line.driven]
                .into_iter()
                .filter_map(|segment| self.segment_pick(segment))
                .collect(),
            Constraint::Diameters(pair) => pair
                .iter()
                .filter_map(|circle| self.circle_pick(circle))
                .collect(),
            Constraint::Axis(segment, _) => self.segment_pick(segment).into_iter().collect(),
        };
        self.focus(None);
        self.selection = picks;
        self.constraint = Some(constraint);
    }

    fn segment_pick(&self, segment: &SketchSegmentRef) -> Option<Pick> {
        if let Some(index) = self
            .construction_lines
            .iter()
            .position(|line| line.id == segment.owner)
        {
            return Some(Pick::new(Selection::ConstructionLine(index), Picked::Whole));
        }
        let item = if let Some(index) = self
            .open_paths
            .iter()
            .position(|path| path.id() == &segment.owner)
        {
            Selection::OpenPath(index)
        } else {
            Selection::Profile(
                self.profiles
                    .iter()
                    .position(|profile| profile.id == segment.owner)?,
            )
        };
        Some(Pick::new(item, Picked::Segment(segment.edge)))
    }

    pub(super) fn show_constraint(&mut self, ui: &mut egui::Ui, selecting: bool) -> bool {
        let Some(constraint) = &self.constraint else {
            return false;
        };
        let (label, _) = constraint.kind();
        ui.strong(label);
        if widgets::button::action(
            ui,
            "Remove Constraint",
            widgets::Action::Ordinary,
            selecting,
        )
        .clicked()
        {
            self.remove_constraint();
        }
        true
    }

    pub(in crate::construction::sketch) fn remove_constraint(&mut self) -> bool {
        let Some(constraint) = self.constraint.take() else {
            return false;
        };
        match constraint {
            Constraint::Lines(line) => self
                .lines
                .constraints
                .retain(|candidate| candidate != &line),
            Constraint::Diameters(pair) => {
                self.equal_diameters.retain(|candidate| candidate != &pair)
            }
            Constraint::Axis(segment, axis) => {
                if let Some(profile) = self
                    .profiles
                    .iter_mut()
                    .find(|profile| profile.id == segment.owner)
                    && let Profile::Contour(contour) = &mut profile.shape
                {
                    contour.select_segment(segment.edge);
                    if contour.selected_axis() == Some(axis) {
                        contour.apply_axis(None);
                    }
                }
            }
        }
        self.focus(None);
        self.solve_line_constraints();
        true
    }
}
