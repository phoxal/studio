use super::{Draft, ObjectId, Outline, Pick, Picked, Point, Selection, egui, open_path, widgets};
use crate::source::ComponentSketch;
use phoxal_geometry::sketch::{Curve, Point2};

pub(in crate::construction::sketch) struct TangentStart {
    pub source: ObjectId,
    pub at_start: bool,
    pub point: [f64; 2],
    pub direction: Point2,
}

impl Draft {
    pub(in crate::construction::sketch) fn tangent_start(
        &self,
        view: &Outline,
        pointer: egui::Pos2,
    ) -> Option<TangentStart> {
        let mut nearest = None;
        let mut consider = |source: &ObjectId,
                            endpoints: [[f64; 2]; 2],
                            tangent: &dyn Fn(bool) -> Option<Point2>| {
            for (index, point) in endpoints.into_iter().enumerate() {
                let at_start = index == 0;
                let screen = view.project(point);
                let distance = pointer.distance_sq(screen);
                if view.response.rect.contains(screen)
                    && distance <= super::super::snap::PICK_RADIUS.powi(2)
                    && nearest.as_ref().is_none_or(|(best, _)| distance < *best)
                    && let Some(direction) = tangent(at_start)
                {
                    nearest = Some((
                        distance,
                        TangentStart {
                            source: source.clone(),
                            at_start,
                            point,
                            direction,
                        },
                    ));
                }
            }
        };
        for path in &self.open_paths {
            consider(path.id(), path.endpoints(), &|at_start| {
                path.endpoint_tangent(at_start)
            });
        }
        for line in &self.construction_lines {
            let [start, end] = line.endpoints.map(Point2::from);
            if let Some(curve) = Curve::segment(start, None, end) {
                consider(&line.id, line.endpoints, &|at_start| {
                    Some(curve.outward_tangent(at_start))
                });
            }
        }
        nearest.map(|(_, start)| start)
    }

    pub(super) fn uses_tangent_arc(&self, owner: &ObjectId) -> bool {
        self.tangent_arcs
            .iter()
            .any(|arc| &arc.source == owner || &arc.target == owner)
    }

    pub(super) fn tangent_controls_point(&self, pick: Pick) -> bool {
        let Selection::OpenPath(index) = pick.item else {
            return false;
        };
        matches!(
            pick.part,
            Some(Picked::Point(Point::Vertex(0) | Point::Arc(_)))
        ) && self
            .tangent_arcs
            .iter()
            .any(|arc| &arc.target == self.open_paths[index].id())
    }

    pub(super) fn adopt_tangent_arcs(&mut self, sketch: &ComponentSketch) {
        for (path, resolved) in self.open_paths.iter_mut().zip(&sketch.open_paths) {
            if self
                .tangent_arcs
                .iter()
                .any(|arc| arc.target == resolved.id)
                && path.authored().as_ref() != Ok(resolved)
            {
                *path = open_path::Draft::from_source(resolved.clone());
            }
        }
    }

    pub(in crate::construction::sketch) fn show_selected_tangent_arc(
        &mut self,
        ui: &mut egui::Ui,
        linked: impl Fn(&ObjectId) -> bool,
    ) {
        let Some(Selection::OpenPath(path)) = self.selected_item() else {
            return;
        };
        let Some(index) = self
            .tangent_arcs
            .iter()
            .position(|arc| &arc.target == self.open_paths[path].id())
        else {
            return;
        };
        let relation = &self.tangent_arcs[index];
        ui.label(format!(
            "Tangent to {} · {}",
            relation.source,
            if relation.at_start { "Start" } else { "End" }
        ));
        if widgets::button::action(ui, "Detach Tangency", widgets::Action::Ordinary, true).clicked()
        {
            self.tangent_arcs.remove(index);
            self.removal_notice = None;
            self.recognize_regions(linked);
            return;
        }
        ui.add_space(6.);
        self.show_path_vertex(ui, path, 1);
        ui.separator();
    }

    pub(super) fn is_tangent_arc(&self, item: Selection) -> bool {
        matches!(item, Selection::OpenPath(index) if self.tangent_arcs.iter().any(|arc| &arc.target == self.open_paths[index].id()))
    }
}
