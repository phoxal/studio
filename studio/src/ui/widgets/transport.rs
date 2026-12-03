//! Content-sized playback status, with stable controls across lifecycle changes.
use super::*;

pub(crate) fn panel(root: &mut egui::Ui, id: &'static str, controls: impl FnOnce(&mut egui::Ui)) {
    egui::Panel::bottom(id)
        .frame(
            egui::Frame::NONE
                .fill(theme::SURFACE.color())
                .inner_margin(egui::Margin::symmetric(12, 5)),
        )
        .show(root, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6., 4.);
            ui.horizontal_wrapped(controls);
        });
}

pub fn pace(
    ui: &mut egui::Ui,
    current: crate::run::Pacing,
    enabled: bool,
) -> Option<crate::run::Pacing> {
    use crate::run::Pacing;
    let (label, icon) = match current {
        Pacing::Realtime => ("Realtime", Icon::Realtime),
        Pacing::Fast => ("Fast", Icon::Fast),
    };
    pace_menu(ui, current, label, icon, enabled)
}

fn pace_menu(
    ui: &mut egui::Ui,
    current: crate::run::Pacing,
    label: &str,
    icon: Icon,
    enabled: bool,
) -> Option<crate::run::Pacing> {
    use crate::run::Pacing;
    let button = button::dropdown_action(ui, icon, label, Action::Ordinary, enabled)
        .on_hover_text("Choose how quickly the simulation runs.");
    let mut next = None;
    submenu::popup(&button, |ui| {
        for (value, label, help) in [
            (Pacing::Realtime, "Realtime", "Run at wall-clock speed."),
            (
                Pacing::Fast,
                "Fast",
                "Run as quickly as the workload allows with the same physics step.",
            ),
        ] {
            if ui
                .selectable_label(current == value, label)
                .on_hover_text(help)
                .clicked()
            {
                next = Some(value);
                ui.close();
            }
        }
    });
    next.filter(|value| *value != current)
}

pub enum Speed {
    Hidden,
    Visible(Option<f64>),
}

pub fn status(
    ui: &mut egui::Ui,
    label: &str,
    elapsed_ns: Option<u64>,
    speed: Speed,
    color: egui::Color32,
    states: &[&str],
) -> egui::Response {
    let time = elapsed_ns.map_or_else(
        || "--:--.---".into(),
        |elapsed_ns| {
            let millis = elapsed_ns / 1_000_000;
            format!(
                "{:02}:{:02}.{:03}",
                millis / 60_000,
                millis / 1000 % 60,
                millis % 1000
            )
        },
    );
    let small = egui::TextStyle::Small.resolve(ui.style());
    let clock = egui::FontId::monospace(15.);
    let rate = egui::FontId::monospace(13.);
    let speed = match speed {
        Speed::Hidden => None,
        Speed::Visible(ratio) => {
            Some(ratio.map_or_else(|| "—".into(), |ratio| format!("{ratio:.2}×")))
        }
    };
    let (time_width, speed_width) = ui.fonts_mut(|fonts| {
        let mut width = |value: &str, font: &egui::FontId| {
            fonts
                .layout_no_wrap(value.into(), font.clone(), color)
                .size()
                .x
                .ceil()
        };
        let clock_width = width(&time, &clock);
        let time_width = states
            .iter()
            .chain(std::iter::once(&label))
            .map(|label| width(label, &small))
            .fold(clock_width, f32::max);
        let speed_width = speed.as_deref().map_or(0., |speed| {
            width(speed, &rate)
                .max(width("00.00×", &rate))
                .max(width("Actual speed", &small))
        });
        (time_width, speed_width)
    });
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.;
        let top_down = egui::Layout::top_down(egui::Align::Min);
        ui.allocate_ui_with_layout(egui::vec2(time_width, 32.), top_down, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            ui.label(egui::RichText::new(time).font(clock))
                .on_hover_text("Elapsed simulation time.");
            ui.colored_label(color, egui::RichText::new(label).small());
        });
        if let Some(speed) = speed {
            ui.allocate_ui_with_layout(egui::vec2(speed_width, 32.), top_down, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                ui.label(egui::RichText::new(speed).font(rate))
                    .on_hover_text("Measured simulation seconds per wall-clock second.");
                ui.weak(egui::RichText::new("Actual speed").small())
                    .on_hover_text("Measured during playback.");
            });
        }
    })
    .response
}
