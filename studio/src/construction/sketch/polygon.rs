//! Ordered two-dimensional vertices for a sketch extrusion draft.
use super::{
    CadLength, CadProfile, egui,
    profile_fields::{Outline, PointDraft, PointDrag},
    theme, widgets,
};

const MIN_VERTICES: usize = 3;
const MAX_VERTICES: usize = 64;

pub(super) struct Polygon {
    vertices: Vec<PointDraft>,
    selected: usize,
    next_id: usize,
    drag: Option<PointDrag<usize>>,
}

impl Default for Polygon {
    fn default() -> Self {
        Self::from_coords([[-0.03, -0.015], [0.03, -0.015], [0., 0.025]])
    }
}

impl Polygon {
    pub(super) fn from_coords<const N: usize>(points: [[f64; 2]; N]) -> Self {
        let vertices = points
            .into_iter()
            .enumerate()
            .map(|(id, position)| PointDraft::new(id, position))
            .collect();
        Self {
            vertices,
            selected: 0,
            next_id: N,
            drag: None,
        }
    }

    pub(super) fn from_cad(points: &[[CadLength; 2]]) -> Self {
        Self {
            vertices: points
                .iter()
                .enumerate()
                .map(|(id, point)| PointDraft::from_cad(id, point))
                .collect(),
            selected: 0,
            next_id: points.len(),
            drag: None,
        }
    }

    pub(super) fn outline(&self) -> Vec<[f64; 2]> {
        let mut points = self.points().collect::<Vec<_>>();
        points.extend(points.first().copied());
        points
    }

    pub(super) fn points(&self) -> impl Iterator<Item = [f64; 2]> + '_ {
        self.vertices.iter().map(|vertex| vertex.position)
    }

    pub(super) fn show_vertex(&mut self, ui: &mut egui::Ui, index: usize) {
        self.vertices[index].show(ui);
    }

    pub(super) fn select_vertex(&mut self, vertex: usize) {
        self.selected = vertex;
    }

    pub(super) fn set_line_end(&mut self, index: usize, end: [f64; 2]) {
        let next = (index + 1) % self.vertices.len();
        self.set_vertex(next, end);
    }

    pub(super) fn set_vertex(&mut self, index: usize, position: [f64; 2]) {
        self.vertices[index].set_position(position);
    }

    pub(super) fn vertex_selection(&self) -> (usize, usize) {
        (self.selected, self.vertices.len())
    }

    pub(super) fn valid(&self) -> bool {
        (MIN_VERTICES..=MAX_VERTICES).contains(&self.vertices.len())
            && self.vertices.iter().all(PointDraft::valid)
    }

    pub(super) fn authored(&self) -> Result<CadProfile, String> {
        if !(MIN_VERTICES..=MAX_VERTICES).contains(&self.vertices.len()) {
            return Err("Use 3 to 64 polygon vertices.".into());
        }
        if let Some(index) = self.vertices.iter().position(|vertex| !vertex.valid()) {
            return Err(format!("Use valid coordinates for vertex {}.", index + 1));
        }
        self.vertices
            .iter()
            .map(PointDraft::authored)
            .collect::<Result<Vec<_>, _>>()
            .map(CadProfile::Polygon)
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui, topology_locked: bool) {
        let count = self.vertices.len();
        if count == 0 {
            ui.colored_label(theme::ERROR.color(), "Use 3 to 64 polygon vertices.");
            return;
        }
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("polygon-vertex")
                .selected_text(format!("Vertex {} of {count}", self.selected + 1))
                .show_ui(ui, |ui| {
                    for index in 0..count {
                        ui.selectable_value(
                            &mut self.selected,
                            index,
                            format!("Vertex {}", index + 1),
                        );
                    }
                });
            let insert = widgets::button::action(
                ui,
                "Insert on edge",
                widgets::Action::Ordinary,
                count < MAX_VERTICES && self.drag.is_none() && !topology_locked,
            )
            .on_disabled_hover_text("Remove line relationships before changing the outline.")
            .on_hover_text("Insert between this vertex and the next, following the outline.");
            if insert.clicked() {
                let [x, y] = self.vertices[self.selected].position;
                let [next_x, next_y] = self.vertices[(self.selected + 1) % count].position;
                self.selected += 1;
                self.vertices.insert(
                    self.selected,
                    PointDraft::new(self.next_id, [x.midpoint(next_x), y.midpoint(next_y)]),
                );
                self.next_id += 1;
            }
            if widgets::button::action(
                ui,
                "Remove vertex",
                widgets::Action::Ordinary,
                self.vertices.len() > MIN_VERTICES && self.drag.is_none() && !topology_locked,
            )
            .on_disabled_hover_text("Remove line relationships before changing the outline.")
            .clicked()
            {
                self.vertices.remove(self.selected);
                self.selected = self.selected.min(self.vertices.len() - 1);
            }
        });
        self.show_vertex(ui, self.selected);
        if let Some(index) = self.vertices.iter().position(|vertex| !vertex.valid()) {
            ui.colored_label(
                theme::ERROR.color(),
                format!("Vertex {} needs coordinates within ±1,000 m.", index + 1),
            );
        }
    }

    pub(super) fn thumbnail(&mut self, ui: &mut egui::Ui) {
        let Some(mut view) =
            Outline::new_interactive(ui, self.vertices.iter().map(|vertex| vertex.position))
        else {
            self.drag = None;
            return;
        };
        self.canvas(ui, &mut view);
    }

    pub(super) fn canvas(&mut self, ui: &egui::Ui, view: &mut Outline) {
        if self.vertices.is_empty() {
            self.drag = None;
            return;
        }
        self.drag_point(ui, view);
        if ui.is_enabled()
            && view.response.clicked()
            && let Some(pointer) = view.response.interact_pointer_pos()
            && let Some(index) = PointDrag::hit(
                view,
                pointer,
                self.vertices
                    .iter()
                    .enumerate()
                    .map(|(index, vertex)| (index, vertex.position)),
            )
        {
            self.selected = index;
        }
        let outline = self
            .vertices
            .iter()
            .map(|vertex| view.project(vertex.position))
            .collect::<Vec<_>>();
        let selected = outline[self.selected];
        for point in &outline {
            view.painter.circle_filled(*point, 2.5, view.line_color());
        }
        view.painter.add(egui::Shape::closed_line(
            outline,
            egui::Stroke::new(1.5, view.line_color()),
        ));
        view.painter
            .circle_filled(selected, 4.5, theme::ACCENT.color());
    }

    pub(super) fn drag_point(&mut self, ui: &egui::Ui, view: &mut Outline) -> Option<usize> {
        let (id, position) = PointDrag::update(
            &mut self.drag,
            view,
            ui,
            self.vertices
                .iter()
                .map(|vertex| (vertex.id, vertex.position)),
        )?;
        let (index, vertex) = self
            .vertices
            .iter_mut()
            .enumerate()
            .find(|(_, vertex)| vertex.id == id)?;
        self.selected = index;
        vertex.set_position(position);
        Some(index)
    }
}
