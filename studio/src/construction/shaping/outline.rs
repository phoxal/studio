//! A closed polygon with a fixed origin. Only the resulting solid is persisted.
use super::{Fields, egui, theme, widgets};
pub(super) struct Drawing {
    pub points: Vec<[f64; 2]>,
    current: usize,
    drag_scale: Option<f64>,
    fields: Fields,
}
impl Drawing {
    pub fn new(turning: bool) -> Self {
        let r = if turning { 0.01 } else { 0.04 };
        Self {
            points: vec![
                [-r, -r * 0.5],
                [r, -r * 0.5],
                [r * 0.5, r * 0.5],
                [-r * 0.5, r * 0.5],
            ],
            current: 0,
            drag_scale: None,
            fields: Fields::default(),
        }
    }
    fn select(&mut self, index: usize) {
        self.current = index;
        self.fields = Fields::default();
    }
    fn pick(&mut self, pointer: egui::Pos2, screen: &[egui::Pos2], point: [f64; 2], add: bool) {
        if let Some(i) = (0..screen.len()).min_by(|&a, &b| {
            pointer
                .distance_sq(screen[a])
                .total_cmp(&pointer.distance_sq(screen[b]))
        }) && pointer.distance(screen[i]) <= 10.
        {
            self.select(i);
        } else if add && self.points.len() < phoxal_geometry::prototype::MAX_POINTS {
            let distance = |i: usize| {
                let a = screen[i];
                let d = screen[(i + 1) % screen.len()] - a;
                let t = ((pointer - a).dot(d) / d.length_sq().max(0.001)).clamp(0., 1.);
                pointer.distance_sq(a + d * t)
            };
            let edge = (0..screen.len())
                .min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
                .unwrap();
            self.points.insert(edge + 1, point);
            self.select(edge + 1);
        }
    }
    fn canvas(&mut self, ui: &mut egui::Ui) {
        let size = egui::vec2(ui.available_width(), 138.);
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Other, true, "Profile outline")
        });
        let plot = rect.shrink(12.);
        let center = plot.center();
        let half = plot.size() * 0.5;
        let scale = self.drag_scale.unwrap_or_else(|| {
            self.points
                .iter()
                .map(|&[x, y]| (x.abs() / f64::from(half.x)).max(y.abs() / f64::from(half.y)))
                .fold(0.000001, f64::max)
                * 1.25
        });
        let step = 10f64.powf((scale * 4.).log10().ceil());
        let project =
            |p: &[f64; 2]| center + egui::vec2((p[0] / scale) as f32, (-p[1] / scale) as f32);
        let screen = self.points.iter().map(project).collect::<Vec<_>>();
        let unproject = |p: egui::Pos2| {
            let d = plot.clamp(p) - center;
            [d.x, -d.y].map(|v| (f64::from(v) * scale / step).round() * step)
        };
        if response.clicked()
            && let Some(p) = response.interact_pointer_pos()
        {
            self.pick(p, &screen, unproject(p), true);
        }
        if response.drag_started()
            && let Some(start) = ui.input(|i| i.pointer.press_origin())
            && screen.iter().any(|p| start.distance(*p) <= 10.)
        {
            self.pick(start, &screen, unproject(start), false);
            self.drag_scale = Some(scale);
        }
        if self.drag_scale.is_some()
            && let Some(p) = response.interact_pointer_pos()
        {
            self.points[self.current] = unproject(p);
            self.fields = Fields::default();
        }
        if response.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
            self.drag_scale = None;
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4., theme::SURFACE.color());
        let grid = (step / scale) as f32;
        for axis in [egui::Vec2::X, egui::Vec2::Y] {
            let count = (half.dot(axis) / grid).ceil() as i32;
            for k in -count..=count {
                let c = center + axis * grid * k as f32;
                let d = axis.rot90() * rect.width().max(rect.height());
                let color = if k == 0 {
                    theme::SECONDARY.color()
                } else {
                    theme::DIVIDER.color()
                };
                painter.line_segment([c - d, c + d], (1., color));
            }
        }
        let color = theme::ACCENT.color();
        painter.add(egui::Shape::closed_line(
            self.points.iter().map(project).collect(),
            (2., color),
        ));
        for (i, p) in self.points.iter().enumerate() {
            painter.circle(
                project(p),
                if i == self.current { 5. } else { 3.5 },
                if i == self.current {
                    color
                } else {
                    theme::SURFACE.color()
                },
                (1.5, color),
            );
        }
        response.on_hover_text(
            "Click to insert a corner on the nearest edge. Drag a corner to move it.",
        );
    }
    pub fn show(&mut self, ui: &mut egui::Ui, display: (&str, f64)) -> bool {
        self.canvas(ui);
        ui.horizontal_wrapped(|ui| {
            let summary = format!("Corner {} of {}", self.current + 1, self.points.len());
            widgets::form::combo(ui, "corner", &summary, |ui| {
                for i in 0..self.points.len() {
                    if ui
                        .selectable_label(i == self.current, format!("Corner {}", i + 1))
                        .clicked()
                    {
                        self.select(i);
                        ui.close();
                    }
                }
            });
        });
        self.fields.valid = true;
        ui.push_id(self.current, |ui| {
            ui.columns(2, |cols| {
                let p = &mut self.points[self.current];
                p[0] = self.fields.number(
                    &mut cols[0],
                    "horizontal",
                    "Horizontal",
                    p[0],
                    display,
                    false,
                );
                p[1] =
                    self.fields
                        .number(&mut cols[1], "vertical", "Vertical", p[1], display, false);
            })
        });
        ui.horizontal_wrapped(|ui| {
            if widgets::button::action(
                ui,
                "Insert",
                widgets::Action::Ordinary,
                self.points.len() < phoxal_geometry::prototype::MAX_POINTS,
            )
            .on_hover_text("Add a corner halfway along the next edge.")
            .clicked()
            {
                let [x, y] = self.points[self.current];
                let [u, v] = self.points[(self.current + 1) % self.points.len()];
                self.points
                    .insert(self.current + 1, [(x + u) * 0.5, (y + v) * 0.5]);
                self.select(self.current + 1);
                self.fields.valid = true;
            }
            if widgets::button::action(
                ui,
                "Remove",
                widgets::Action::Ordinary,
                self.points.len() > 3,
            )
            .on_hover_text("Remove this corner. A profile needs at least three.")
            .clicked()
            {
                self.points.remove(self.current);
                self.select(self.current % self.points.len());
                self.fields.valid = true;
            }
            ui.weak("Drag to reshape");
        });
        self.fields.valid
    }
}
