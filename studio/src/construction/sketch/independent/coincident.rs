//! Pick a moving endpoint and a fixed endpoint for a persistent shared path vertex.

use super::{
    Contour, Draft, Outline, Profile, Selection, drawing, egui, open_path, theme, widgets,
};
use phoxal::model::identity::ObjectId;
use phoxal_geometry::sketch::{Connection, End, connect};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Endpoint {
    path: usize,
    end: End,
}

#[derive(Default)]
pub(in crate::construction::sketch) struct Coincident {
    moving: Option<Endpoint>,
    error: Option<String>,
}

impl Coincident {
    pub(in crate::construction::sketch) fn prompt(&self) -> &'static str {
        if self.moving.is_some() {
            "Pick the endpoint to keep"
        } else {
            "Pick the endpoint to move"
        }
    }

    pub(in crate::construction::sketch) fn problem(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub(in crate::construction::sketch) fn show(
        &mut self,
        draft: &mut Draft,
        ui: &mut egui::Ui,
        linked: impl Fn(&ObjectId) -> bool,
    ) -> bool {
        let mut next = None;
        widgets::form::stacked_choice(
            ui,
            "coincident-endpoint",
            if self.moving.is_some() {
                "Fixed endpoint"
            } else {
                "Moving endpoint"
            },
            "Choose an endpoint",
            |ui| {
                for (endpoint, _) in draft
                    .endpoints()
                    .filter(|(point, _)| Some(*point) != self.moving)
                {
                    let path = &draft.open_paths[endpoint.path];
                    let label = format!("{} · {}", path.label(), endpoint.end.label());
                    widgets::form::menu_choice(ui, &mut next, Some(endpoint), &label);
                }
            },
        );
        if let Some(moving) = self.moving {
            let path = &draft.open_paths[moving.path];
            ui.weak(format!(
                "Moving {} · {}",
                path.label().to_lowercase(),
                moving.end.label()
            ));
            if widgets::button::action(ui, "Clear Pick", widgets::Action::Ordinary, true).clicked()
            {
                *self = Self::default();
            }
        }
        next.is_some_and(|endpoint| self.pick(draft, endpoint, linked))
    }

    pub(in crate::construction::sketch) fn canvas(
        &mut self,
        draft: &mut Draft,
        ui: &egui::Ui,
        view: &Outline,
        linked: impl Fn(&ObjectId) -> bool,
    ) -> bool {
        let response = &view.response;
        let pointer = response.hover_pos();
        let hovered = pointer.and_then(|pointer| {
            draft
                .endpoints()
                .filter(|(endpoint, _)| Some(*endpoint) != self.moving)
                .filter_map(|(endpoint, point)| {
                    let distance = pointer.distance_sq(view.project(point));
                    (distance <= 100.).then_some((endpoint, distance))
                })
                .min_by(|(_, a), (_, b)| a.total_cmp(b))
                .map(|(endpoint, _)| endpoint)
        });
        let accent = theme::ACCENT.color();
        for (endpoint, point) in draft.endpoints() {
            let center = view.project(point);
            if !response.rect.shrink(8.).contains(center) {
                continue;
            }
            if self.moving == Some(endpoint) {
                view.painter.circle_filled(center, 5., accent);
                view.painter
                    .circle_stroke(center, 8., egui::Stroke::new(1.5, accent));
            } else {
                let active = hovered == Some(endpoint);
                view.painter.circle(
                    center,
                    if active { 7. } else { 5. },
                    theme::CANVAS.color(),
                    egui::Stroke::new(
                        if active { 2. } else { 1.5 },
                        if active {
                            accent
                        } else {
                            accent.gamma_multiply(0.8)
                        },
                    ),
                );
            }
        }
        ui.is_enabled()
            && response.clicked_by(egui::PointerButton::Primary)
            && !crate::ui::click_modifiers(ui.ctx(), response).alt
            && hovered.is_some_and(|endpoint| self.pick(draft, endpoint, linked))
    }

    fn pick(
        &mut self,
        draft: &mut Draft,
        endpoint: Endpoint,
        linked: impl Fn(&ObjectId) -> bool,
    ) -> bool {
        let Some(moving) = self.moving else {
            self.moving = Some(endpoint);
            self.error = None;
            return false;
        };
        match draft.connect(moving, endpoint, linked) {
            Ok(()) => true,
            Err(error) => {
                self.error = Some(error);
                false
            }
        }
    }
}

impl Draft {
    fn endpoints(&self) -> impl Iterator<Item = (Endpoint, [f64; 2])> + '_ {
        self.open_paths
            .iter()
            .enumerate()
            .flat_map(|(path, draft)| {
                End::BOTH
                    .into_iter()
                    .zip(draft.endpoints())
                    .map(move |(end, metres)| (Endpoint { path, end }, metres))
            })
    }

    fn connect(
        &mut self,
        moving: Endpoint,
        fixed: Endpoint,
        linked: impl Fn(&ObjectId) -> bool,
    ) -> Result<(), String> {
        let moving_source = self.open_paths[moving.path].authored()?;
        let fixed_source = self.open_paths[fixed.path].authored()?;
        if [&moving_source.id, &fixed_source.id]
            .iter()
            .any(|id| self.uses_line_constraint(id))
        {
            return Err("Remove line relationships before joining these paths.".into());
        }
        match connect(moving_source, moving.end, &fixed_source, fixed.end)? {
            Connection::Open(path) => {
                self.open_paths[fixed.path] = open_path::Draft::from_source(path);
                self.open_paths.remove(moving.path);
                let index = fixed.path - usize::from(moving.path < fixed.path);
                self.focus(Some(Selection::OpenPath(index)));
                self.region_notice = None;
                self.recognize_regions(linked);
            }
            Connection::Closed(contour) => {
                self.accept_geometry(
                    drawing::Output::Profile {
                        shape: Profile::Contour(Contour::from_cad(&contour)),
                        center: [0.; 2],
                    },
                    linked,
                )?;
                let [low, high] = [moving.path.min(fixed.path), moving.path.max(fixed.path)];
                self.open_paths.remove(high);
                if low != high {
                    self.open_paths.remove(low);
                }
            }
        }
        Ok(())
    }
}
