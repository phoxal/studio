//! Hit-test, edit and paint the same sketch geometry in the viewport.
use super::{Boundary, Draft, Outline, Profile, draw_outline, egui, outline_distance_sq, theme};
use super::{Point, PointDrag};
use crate::construction::sketch::{
    construction_line,
    profile_selection::{innermost, inside_outline},
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Selection {
    Profile(usize),
    ConstructionLine(usize),
    OpenPath(usize),
    Point(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Picked {
    Whole,
    Segment(usize),
    Point(Point),
    Cutout(usize),
    CutoutPoint { index: usize, point: Point },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Pick {
    pub(super) item: Selection,
    // Focus after drawing or via the palette has no destructive keyboard action.
    pub(super) part: Option<Picked>,
}

impl Pick {
    pub(super) const fn new(item: Selection, part: Picked) -> Self {
        Self {
            item,
            part: Some(part),
        }
    }
}

enum Geometry {
    Point([f64; 2]),
    Edge(Vec<[f64; 2]>),
    Guide([[f64; 2]; 2]),
}

impl Draft {
    pub(super) fn mirror_lines(&self) -> Vec<(crate::source::SketchSegmentRef, [[f64; 2]; 2])> {
        self.geometry()
            .into_iter()
            .filter_map(|(pick, geometry)| {
                if matches!(geometry, Geometry::Point(_)) {
                    return None;
                }
                let key = self.line_from_pick(pick)?;
                let [start, end] = self.line_points(&key)?;
                crate::source::SketchConstructionLine::has_valid_length(start, end)
                    .then_some((key, [start, end]))
            })
            .collect()
    }

    pub(super) fn focus(&mut self, item: Option<Selection>) {
        self.point_drag = None;
        self.drag_notice = None;
        self.selection.clear();
        self.selection
            .extend(item.map(|item| Pick { item, part: None }));
        self.reset_selection_feedback();
    }

    pub(super) fn primary(&self) -> Option<Pick> {
        match self.selection.as_slice() {
            [pick] => Some(*pick),
            _ => None,
        }
    }

    pub(super) fn selected_item(&self) -> Option<Selection> {
        self.primary().map(|pick| pick.item)
    }

    pub(super) fn set_pick(&mut self, pick: Option<Pick>, extend: bool) {
        self.drag_notice = None;
        if !extend {
            self.selection.clear();
        }
        if let Some(pick) = pick {
            let at = self.selection.iter().position(|&selected| selected == pick);
            if let Some(at) = at {
                self.selection.remove(at);
            } else {
                self.selection.retain(|selected| selected.part.is_some());
                self.selection.push(pick);
            }
        }
        self.region_notice = None;
        self.reset_selection_feedback();
        if let Some(pick) = self.primary() {
            self.focus_part(pick);
        }
    }

    fn focus_part(&mut self, pick: Pick) {
        match (pick.item, pick.part) {
            (
                Selection::Profile(index),
                Some(
                    Picked::Segment(segment)
                    | Picked::Point(Point::Vertex(segment) | Point::Arc(segment)),
                ),
            ) => match &mut self.profiles[index].shape {
                Profile::Contour(contour) => contour.select_segment(segment),
                Profile::Polygon(polygon) => polygon.select_vertex(segment),
                _ => {}
            },
            (
                Selection::Profile(index),
                Some(Picked::Cutout(cutout) | Picked::CutoutPoint { index: cutout, .. }),
            ) => self.profiles[index].cutouts.select(cutout),
            (
                Selection::OpenPath(index),
                Some(Picked::Segment(segment) | Picked::Point(Point::Arc(segment))),
            ) => {
                self.open_paths[index].select_segment(segment);
            }
            (Selection::OpenPath(index), Some(Picked::Point(Point::Vertex(vertex)))) => {
                let path = &mut self.open_paths[index];
                let last = path.vertices().count() - 2;
                path.select_segment(vertex.min(last));
            }
            _ => {}
        }
    }

    pub(super) fn viewport_selection(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut Outline,
        selecting: bool,
        show_points: bool,
    ) -> Option<Pick> {
        if !selecting {
            self.point_drag = None;
            self.drag_notice = None;
            return None;
        }
        let modifiers = crate::ui::click_modifiers(ui.ctx(), &view.response);
        let extend = modifiers.shift || modifiers.command || modifiers.ctrl;
        let point = view.response.interact_pointer_pos();
        let mut geometry = self.geometry();
        if self.selecting_dimension {
            geometry.retain(|(pick, _)| self.accepts_dimension(*pick));
            let hit = |pointer| {
                self.hit(view, &geometry, pointer)
                    .filter(|pick| self.accepts_dimension(*pick))
            };
            let hover = view
                .response
                .hover_pos()
                .filter(|_| ui.is_enabled())
                .and_then(hit);
            if ui.is_enabled()
                && !modifiers.alt
                && view.response.clicked_by(egui::PointerButton::Primary)
                && let Some(pick) = point.and_then(hit)
            {
                self.set_pick(Some(pick), false);
                if !self.request_viewport_dimension() {
                    super::super::PaletteTarget::Dimensions.request(ui.ctx());
                }
                ui.ctx().request_repaint();
            }
            return hover;
        }
        // Paint the diamond over coincident handles and give it the same priority when picking or dragging.
        geometry.rotate_right(self.reference_points.len());
        if !show_points {
            geometry.retain(|(pick, _)| {
                !matches!(pick.item, Selection::Point(_)) || self.selection.contains(pick)
            });
        }
        let hover = view
            .response
            .hover_pos()
            .filter(|_| ui.is_enabled())
            .and_then(|pointer| self.hit(view, &geometry, pointer));
        if ui.is_enabled()
            && !modifiers.alt
            && view.response.clicked_by(egui::PointerButton::Primary)
        {
            let pick = point.and_then(|pointer| self.hit(view, &geometry, pointer));
            if pick.is_some() || !extend {
                self.set_pick(pick, extend);
            }
        }
        let points = geometry
            .iter()
            .filter_map(|(pick, geometry)| match geometry {
                Geometry::Point(position) if self.can_drag_point(*pick) => Some((*pick, *position)),
                _ => None,
            })
            .collect::<Vec<_>>();
        let movement = ui
            .add_enabled_ui(!extend, |ui| {
                PointDrag::update(&mut self.point_drag, view, ui, points)
            })
            .inner;
        if let Some((pick, position)) = movement {
            self.set_pick(Some(pick), false);
            self.drag_notice = match self.move_point(pick, position) {
                Ok(notice) => notice.map(str::to_owned),
                Err(reason) => Some(format!("Move blocked. {reason}")),
            };
            ui.ctx().request_repaint();
        }
        if self.point_drag.is_some() || movement.is_some() {
            None
        } else {
            hover
        }
    }

    fn hit(
        &self,
        view: &Outline,
        geometry: &[(Pick, Geometry)],
        pointer: egui::Pos2,
    ) -> Option<Pick> {
        let closest = |points| {
            geometry
                .iter()
                .filter_map(|(pick, geometry)| {
                    let distance = match geometry {
                        Geometry::Point(position) if points => {
                            view.project(*position).distance_sq(pointer)
                        }
                        Geometry::Edge(outline) if !points => {
                            outline_distance_sq(view, pointer, outline.iter().copied())?
                        }
                        Geometry::Guide(line) if !points => {
                            outline_distance_sq(view, pointer, line.iter().copied())?
                        }
                        _ => return None,
                    };
                    (distance <= 64.).then_some((*pick, distance))
                })
                .min_by(|(_, a), (_, b)| a.total_cmp(b))
                .map(|(pick, _)| pick)
        };
        closest(true).or_else(|| closest(false)).or_else(|| {
            let location = view.unproject(pointer);
            let mut profiles = self.profiles.iter().enumerate().filter(|(_, profile)| {
                inside_outline(&profile.outline(), location)
                    && !profile
                        .cutouts
                        .outlines()
                        .any(|hole| inside_outline(&hole, location))
            });
            let first = profiles.next()?;
            let index = if let Some(second) = profiles.next() {
                let hits: Vec<_> = [first, second].into_iter().chain(profiles).collect();
                let boundaries = hits
                    .iter()
                    .map(|(_, profile)| Boundary::new(&profile.authored().ok()?.exterior))
                    .collect::<Option<Vec<_>>>()?;
                hits[innermost(&boundaries)?].0
            } else {
                first.0
            };
            Some(Pick::new(Selection::Profile(index), Picked::Whole))
        })
    }

    pub(super) fn paint_geometry(
        &self,
        view: &Outline,
        drawing: bool,
        hover: Option<Pick>,
        join: Option<&super::profile_join::Session>,
        show_points: bool,
    ) {
        if !drawing {
            for (index, profile) in self.profiles.iter().enumerate() {
                let region = Pick::new(Selection::Profile(index), Picked::Whole);
                let selected = self.selection.contains(&region);
                if (selected || hover == Some(region)) && !profile.source_paths.is_empty() {
                    let color = theme::ACCENT.color();
                    draw_outline(view, &profile.outline(), egui::Stroke::new(2.5, color));
                }
            }
        }
        let geometry = self.geometry();
        for (pick, geometry) in geometry
            .iter()
            .filter(|(_, geometry)| !matches!(geometry, Geometry::Point(_)))
            .chain(
                geometry
                    .iter()
                    .filter(|(_, geometry)| matches!(geometry, Geometry::Point(_))),
            )
        {
            let joining = matches!(pick.item, Selection::OpenPath(index) if join.is_some_and(|session| session.contains(index)));
            let active = !drawing
                && self.selection.iter().any(|selected| {
                    selected == pick
                        || (selected.item == pick.item
                            && match selected.part {
                                None | Some(Picked::Whole) => {
                                    !matches!(geometry, Geometry::Point(_))
                                        || matches!(pick.item, Selection::Point(_))
                                }
                                Some(Picked::CutoutPoint { index, .. }) => {
                                    pick.part == Some(Picked::Cutout(index))
                                }
                                _ => false,
                            })
                });
            let hovered = !drawing
                && (hover == Some(*pick)
                    || matches!(hover, Some(Pick { item, part: Some(Picked::Whole) })
                        if item == pick.item
                            && matches!(item, Selection::Profile(_))
                            && matches!(pick.part, Some(Picked::Whole | Picked::Segment(_)))));
            let section = match pick.item {
                Selection::Profile(index) => self.profiles[index].section_color(),
                _ => None,
            };
            let stroke = if let Some(color) = section {
                egui::Stroke::new(if active || hovered { 2.8 } else { 1.8 }, color)
            } else if active || joining {
                egui::Stroke::new(2.5, theme::ACCENT.color())
            } else if hovered {
                egui::Stroke::new(2., theme::ACCENT.color().gamma_multiply(0.74))
            } else {
                egui::Stroke::new(1.5, theme::SECONDARY.color())
            };
            match geometry {
                Geometry::Edge(outline) => draw_outline(view, outline, stroke),
                Geometry::Guide(points) => construction_line::paint(
                    &view.painter,
                    points.map(|point| view.project(point)),
                    stroke,
                ),
                Geometry::Point(point)
                    if (show_points && (!drawing || matches!(pick.item, Selection::Point(_))))
                        || active
                        || hovered
                        || (joining && join.is_some_and(|s| !s.ready())) =>
                {
                    let center = view.project(*point);
                    if matches!(pick.item, Selection::Point(_)) {
                        super::super::paint_reference_point(&view.painter, center, stroke);
                    } else if active || hovered {
                        view.painter
                            .circle_filled(center, 4.5, theme::CANVAS.color());
                        view.painter.circle_stroke(center, 4.5, stroke);
                    } else if matches!(
                        pick.part,
                        Some(
                            Picked::Point(Point::Arc(_) | Point::Center)
                                | Picked::Cutout(_)
                                | Picked::CutoutPoint {
                                    point: Point::Arc(_),
                                    ..
                                }
                        )
                    ) {
                        view.painter.circle_stroke(center, 2.8, stroke);
                    } else {
                        view.painter.circle_filled(center, 2.2, stroke.color);
                    }
                }
                Geometry::Point(_) => {}
            }
        }
    }

    fn geometry(&self) -> Vec<(Pick, Geometry)> {
        let mut geometry = Vec::new();
        for (index, profile) in self.profiles.iter().enumerate() {
            let item = Selection::Profile(index);
            if profile.section.is_some() {
                geometry.extend(
                    std::iter::once(profile.outline())
                        .chain(profile.cutouts.outlines())
                        .map(|outline| (Pick::new(item, Picked::Whole), Geometry::Edge(outline))),
                );
                continue;
            }
            // A shared center picks the inner boundary, just as a region pick prefers the innermost outline.
            for (index, (shape, center)) in profile.cutouts.shapes().enumerate() {
                if matches!(shape, Profile::Circle(_) | Profile::Rectangle(_)) {
                    geometry.push((
                        Pick::new(item, Picked::Cutout(index)),
                        Geometry::Point(center),
                    ));
                } else {
                    for_outline_point(shape, |point, position| {
                        let pick = Pick::new(item, Picked::CutoutPoint { index, point });
                        geometry.push((pick, Geometry::Point(position)));
                    });
                }
            }
            if profile.source_paths.is_empty() {
                let exterior = profile.outline();
                match &profile.shape {
                    Profile::Contour(contour) => {
                        geometry.extend(contour.curves().enumerate().map(|(segment, edge)| {
                            (
                                Pick::new(item, Picked::Segment(segment)),
                                Geometry::Edge(edge),
                            )
                        }));
                    }
                    Profile::Circle(_) => {
                        geometry.push((Pick::new(item, Picked::Whole), Geometry::Edge(exterior)));
                        geometry.push((
                            Pick::new(item, Picked::Point(Point::Center)),
                            Geometry::Point(profile.center),
                        ));
                    }
                    Profile::Rectangle(_) | Profile::Polygon(_) => {
                        for (i, edge) in exterior.windows(2).enumerate() {
                            geometry.push((
                                Pick::new(item, Picked::Segment(i)),
                                Geometry::Edge(edge.to_vec()),
                            ));
                            if matches!(profile.shape, Profile::Rectangle(_)) {
                                geometry.push((
                                    Pick::new(item, Picked::Point(Point::Vertex(i))),
                                    Geometry::Point(edge[0]),
                                ));
                            }
                        }
                        if matches!(profile.shape, Profile::Rectangle(_)) {
                            geometry.push((
                                Pick::new(item, Picked::Point(Point::Center)),
                                Geometry::Point(profile.center),
                            ));
                        }
                    }
                }
                for_outline_point(&profile.shape, |point, position| {
                    geometry.push((
                        Pick::new(item, Picked::Point(point)),
                        Geometry::Point(position),
                    ));
                });
            }
            geometry.extend(profile.cutouts.outlines().enumerate().map(|(index, edge)| {
                (Pick::new(item, Picked::Cutout(index)), Geometry::Edge(edge))
            }));
        }

        for (index, line) in self.construction_lines.iter().enumerate() {
            let item = Selection::ConstructionLine(index);
            geometry.push((
                Pick::new(item, Picked::Whole),
                Geometry::Guide(line.endpoints),
            ));
            geometry.extend(
                line.endpoints
                    .into_iter()
                    .enumerate()
                    .map(|(index, point)| {
                        (
                            Pick::new(item, Picked::Point(Point::Vertex(index))),
                            Geometry::Point(point),
                        )
                    }),
            );
        }
        for (index, path) in self.open_paths.iter().enumerate() {
            let item = Selection::OpenPath(index);
            geometry.extend(path.outlines().enumerate().map(|(segment, edge)| {
                (
                    Pick::new(item, Picked::Segment(segment)),
                    Geometry::Edge(edge),
                )
            }));
            geometry.extend(path.vertices().enumerate().map(|(index, point)| {
                (
                    Pick::new(item, Picked::Point(Point::Vertex(index))),
                    Geometry::Point(point),
                )
            }));
            geometry.extend(path.through_points().map(|(index, point)| {
                (
                    Pick::new(item, Picked::Point(Point::Arc(index))),
                    Geometry::Point(point),
                )
            }));
        }
        geometry.extend(
            self.reference_points
                .iter()
                .enumerate()
                .map(|(index, point)| {
                    (
                        Pick::new(Selection::Point(index), Picked::Whole),
                        Geometry::Point(point.coordinates.position),
                    )
                }),
        );
        geometry
    }
}

fn for_outline_point(shape: &Profile, mut add: impl FnMut(Point, [f64; 2])) {
    match shape {
        Profile::Polygon(polygon) => {
            for (index, position) in polygon.points().enumerate() {
                add(Point::Vertex(index), position);
            }
        }
        Profile::Contour(contour) => {
            for (index, arc, position) in contour.control_points() {
                let point = if arc {
                    Point::Arc(index)
                } else {
                    Point::Vertex(index)
                };
                add(point, position);
            }
        }
        _ => {}
    }
}
