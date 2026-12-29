//! Navigation and controls for the application-wide preference draft.
use super::*;
use crate::{
    state::{Accent, NavigationInput, WorkSort},
    ui::icons,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum Page {
    #[default]
    Appearance,
    General,
    Diagnostics,
    Build,
    Viewport,
    Navigation,
    Modeling,
    Units,
    Editors,
    Simulation,
    Physics,
    Projects,
}

const GROUPS: &[(&str, &[Page])] = &[
    ("Application", &[Page::Appearance, Page::General]),
    (
        "Design and assembly",
        &[
            Page::Viewport,
            Page::Navigation,
            Page::Modeling,
            Page::Units,
        ],
    ),
    ("Develop", &[Page::Editors, Page::Build]),
    (
        "Test",
        &[Page::Simulation, Page::Physics, Page::Diagnostics],
    ),
    ("Project", &[Page::Projects]),
];

impl Page {
    fn presentation(self) -> (&'static str, Icon, &'static str) {
        match self {
            Self::Appearance => (
                "Appearance",
                Icon::View,
                "Customize the look and behavior of Phoxal Studio.",
            ),
            Self::General => (
                "General",
                Icon::Settings,
                "Choose what to open at startup and how Home displays your work.",
            ),
            Self::Build => (
                "Build & Execution",
                Icon::Play,
                "Choose how Studio presents managed simulation builds.",
            ),
            Self::Diagnostics => (
                "Diagnostics & Logs",
                Icon::List,
                "Choose how many messages the Console keeps before discarding the oldest.",
            ),
            Self::Viewport => (
                "Viewport",
                Icon::Box,
                "Customize the engineering viewport and its reference guides.",
            ),
            Self::Navigation => (
                "Navigation",
                Icon::Rotate,
                "Adjust the camera for your mouse or trackpad.",
            ),
            Self::Modeling => (
                "CAD & Modeling",
                Icon::Sketch,
                "Choose Sketch guides and snapping increments.",
            ),
            Self::Units => (
                "Units & Precision",
                Icon::PointDistance,
                "Set display units and precision. A Project can specify its own length unit.",
            ),
            Self::Editors => (
                "External Editors",
                Icon::FileCode,
                "Choose and save the application Studio opens for each file type.",
            ),
            Self::Simulation => (
                "Simulation",
                Icon::Experiment,
                "Choose the markers shown by default in new views.",
            ),
            Self::Physics => (
                "Physics",
                Icon::Joint,
                "Choose the physical overlays shown by default in new views.",
            ),
            Self::Projects => (
                "Projects",
                Icon::Folder,
                "Choose the default folder for newly created work.",
            ),
        }
    }
}

pub(super) fn sidebar(ui: &mut egui::Ui, current: &mut Page) {
    for (index, &(group, pages)) in GROUPS.iter().enumerate() {
        if index != 0 {
            ui.add_space(6.);
            ui.separator();
            ui.add_space(5.);
        }
        ui.label(
            egui::RichText::new(group.to_uppercase())
                .font(typography::semibold(10.))
                .color(theme::SECONDARY.color()),
        );
        ui.add_space(2.);
        for &page in pages {
            let (label, icon, _) = page.presentation();
            let selected = page == *current;
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.), egui::Sense::click());
            let text = if selected {
                egui::Color32::WHITE
            } else {
                theme::TEXT.color()
            };
            if selected || response.hovered() {
                ui.painter().rect_filled(
                    rect,
                    4.,
                    if selected {
                        theme::selected_button()
                    } else {
                        theme::HOVER.color()
                    },
                );
            }
            icons::paint_sized(
                ui.painter(),
                egui::pos2(rect.left() + 15., rect.center().y),
                icon,
                text,
                15.,
            );
            ui.painter().text(
                egui::pos2(rect.left() + 31., rect.center().y),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(13.),
                text,
            );
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, label)
            });
            theme::focus(ui, &response);
            if response.clicked() {
                *current = page;
            }
        }
    }
}

pub(super) fn content(
    ui: &mut egui::Ui,
    page: Page,
    values: &mut Values,
    choose: &mut Option<Choice>,
    units_locked: bool,
) {
    let (label, icon, description) = page.presentation();
    let group = GROUPS
        .iter()
        .find(|(_, pages)| pages.contains(&page))
        .unwrap()
        .0;
    ui.horizontal(|ui| {
        let (badge, _) = ui.allocate_exact_size(egui::Vec2::splat(34.), egui::Sense::hover());
        ui.painter().rect_filled(badge, 6., theme::RAISED.color());
        icons::paint_sized(ui.painter(), badge.center(), icon, theme::TEXT.color(), 20.);
        ui.add_space(4.);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            ui.weak(egui::RichText::new(group).small());
            ui.label(egui::RichText::new(label).font(typography::semibold(18.)));
        });
    });
    ui.add_space(4.);
    ui.weak(description);
    ui.add_space(8.);
    ui.separator();
    ui.add_space(8.);
    ui.spacing_mut().interact_size.y = theme::CONTROL_HEIGHT;
    ui.spacing_mut().item_spacing = egui::vec2(8., 10.);
    match page {
        Page::Appearance => {
            heading(ui, "Theme");
            appearance(ui, values);
            ui.add_space(8.);
            heading(ui, "Interface");
            choice(
                ui,
                "Interface density",
                &mut values.interface.comfortable,
                &[(false, "Compact"), (true, "Comfortable")],
            );
            ui.checkbox(
                &mut values.interface.toolbar_labels,
                "Show viewport toolbar labels",
            );
            ui.checkbox(&mut values.interface.tooltips, "Show tooltips");
            ui.checkbox(
                &mut values.interface.reduce_motion,
                "Reduce interface motion",
            );
        }
        Page::General => {
            ui.checkbox(&mut values.reopen_last, "Reopen last document on startup");
            ui.checkbox(&mut values.show_recents, "Show recent documents on Home");
            choice(
                ui,
                "Sort recent documents",
                &mut values.sort,
                &[
                    (WorkSort::LastOpened, "Last opened"),
                    (WorkSort::LastEdited, "Last edited"),
                    (WorkSort::Name, "Name"),
                    (WorkSort::Type, "Type"),
                    (WorkSort::Location, "Location"),
                ],
            );
        }
        Page::Build => {
            ui.checkbox(
                &mut values.build_output_on_start,
                "Open Build Output when a build starts",
            );
        }
        Page::Diagnostics => {
            choice(
                ui,
                "Retained messages",
                &mut values.console_capacity,
                &[
                    (100, "100"),
                    (500, "500"),
                    (1000, "1,000"),
                    (5000, "5,000"),
                    (10000, "10,000"),
                ],
            );
        }
        Page::Viewport => viewport(ui, values),
        Page::Navigation => {
            row(ui, "Navigation input", |ui, id| {
                ui.scope(|ui| {
                    ui.set_width(field_width(ui));
                    widgets::form::combo(ui, "navigation-input", values.navigation.label(), |ui| {
                        for mode in NavigationInput::ALL {
                            widgets::form::menu_choice(
                                ui,
                                &mut values.navigation,
                                mode,
                                mode.label(),
                            );
                        }
                    })
                    .labelled_by(id);
                });
                ui.weak(egui::RichText::new(values.navigation.help()).small());
            });
            ui.add_space(8.);
            heading(ui, "Camera sensitivity");
            for (name, value, factor, range) in [
                ("Orbit speed", &mut values.orbit, 0.008, 0.05..=10.),
                ("Pan speed", &mut values.pan, 1., 0.25..=4.),
                ("Zoom speed", &mut values.zoom, 0.002, 0.05..=10.),
            ] {
                row(ui, name, |ui, id| {
                    let mut speed = *value / factor;
                    if slider(ui, &mut speed, range, id, "×", 0.01).changed() {
                        *value = speed * factor;
                    }
                });
            }
            ui.add_space(8.);
            heading(ui, "Orbit direction");
            ui.checkbox(&mut values.invert_x, "Invert horizontal orbit");
            ui.checkbox(&mut values.invert_y, "Invert vertical orbit");
        }
        Page::Modeling => {
            heading(ui, "Sketch display");
            let sketch = &mut values.sketch;
            ui.checkbox(&mut sketch.dimensions, "Show dimensions");
            ui.checkbox(&mut sketch.constraints, "Show constraints");
            ui.checkbox(&mut sketch.profiles, "Show profiles");
            ui.checkbox(&mut sketch.points, "Show points");
            ui.checkbox(&mut sketch.grid, "Show Sketch grid");
            ui.add_space(8.);
            heading(ui, "Snapping");
            ui.checkbox(&mut sketch.snap, "Snap while drawing");
            let factor = if values.unit == "mm" { 0.001 } else { 1. };
            row(ui, "Translation snap", |ui, id| {
                let mut distance = values.translation_snap / factor;
                if ui
                    .add_sized(
                        [108., theme::CONTROL_HEIGHT],
                        egui::DragValue::new(&mut distance)
                            .range(1e-6..=1e6)
                            .max_decimals(6)
                            .suffix(format!(" {}", values.unit)),
                    )
                    .labelled_by(id)
                    .changed()
                {
                    values.translation_snap = distance * factor;
                }
            });
            row(ui, "Rotation snap", |ui, id| {
                ui.add_sized(
                    [108., theme::CONTROL_HEIGHT],
                    egui::DragValue::new(&mut values.angular_snap)
                        .range(0.001..=180.)
                        .suffix("°"),
                )
                .labelled_by(id);
            });
        }
        Page::Units => units(ui, values, units_locked),
        Page::Editors => {
            for (purpose, title, selected, action) in [
                (
                    crate::code_editor::Purpose::Code,
                    "Rust editor",
                    &values.editor,
                    Choice::Editor,
                ),
                (
                    crate::code_editor::Purpose::Solid,
                    "Solid CAD tool",
                    &values.solid_editor,
                    Choice::SolidEditor,
                ),
            ] {
                row(ui, title, |ui, id| {
                    ui.horizontal(|ui| {
                        crate::code_editor::selected_application(ui, selected.as_ref(), purpose)
                            .labelled_by(id);
                        if ui
                            .button(if selected.is_some() {
                                "Change…"
                            } else {
                                "Choose…"
                            })
                            .clicked()
                        {
                            *choose = Some(action);
                        }
                    });
                });
            }
        }
        Page::Simulation => {
            ui.checkbox(&mut values.view.joints, "Show joint markers");
            ui.checkbox(&mut values.view.capabilities, "Show capability markers");
        }
        Page::Physics => {
            ui.checkbox(&mut values.view.contacts, "Show contact marks");
            ui.checkbox(&mut values.view.mass_centers, "Show centers of mass");
        }
        Page::Projects => {
            row(ui, "New work folder", |ui, id| {
                let r = widgets::text_field::with_action(ui, &mut values.location, "Browse…");
                r.field.labelled_by(id);
                if r.action.clicked() {
                    *choose = Some(Choice::Folder);
                }
            });
        }
    }
}

fn heading(ui: &mut egui::Ui, title: &str) {
    ui.label(egui::RichText::new(title).font(typography::semibold(14.)));
}

fn row(ui: &mut egui::Ui, label: &str, control: impl FnOnce(&mut egui::Ui, egui::Id)) {
    ui.push_id(label, |ui| widgets::form::control_row(ui, label, control));
}

fn field_width(ui: &egui::Ui) -> f32 {
    ui.available_width().min(224.)
}

fn choice<T: PartialEq + Clone>(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut T,
    options: &[(T, &str)],
) {
    let selected = options
        .iter()
        .find(|(option, _)| option == value)
        .map_or("", |(_, s)| *s);
    row(ui, label, |ui, id| {
        egui::ComboBox::from_id_salt(label)
            .width(field_width(ui))
            .selected_text(selected)
            .show_ui(ui, |ui| {
                for (option, name) in options {
                    widgets::form::menu_choice(ui, value, option.clone(), name);
                }
            })
            .response
            .labelled_by(id);
    });
}

fn appearance(ui: &mut egui::Ui, v: &mut Values) {
    row(ui, "Appearance", |ui, id| {
        widgets::form::radio_options(
            ui,
            id,
            &mut v.appearance,
            &[
                (Appearance::System, "System"),
                (Appearance::Light, "Light"),
                (Appearance::Dark, "Dark"),
            ],
        )
    });
    row(ui, "Accent color", |ui, _| {
        ui.horizontal(|ui| {
            for accent in Accent::ALL {
                let selected = accent == v.interface.accent;
                let (rect, r) =
                    ui.allocate_exact_size(egui::Vec2::splat(24.), egui::Sense::click());
                let fill = theme::accent_color(accent, egui::Theme::Light);
                ui.painter().rect_filled(rect, 4., fill);
                if selected {
                    icons::paint_sized(
                        ui.painter(),
                        rect.center(),
                        Icon::Check,
                        egui::Color32::WHITE,
                        16.,
                    );
                }
                r.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::RadioButton,
                        true,
                        selected,
                        accent.label(),
                    )
                });
                theme::focus(ui, &r);
                if r.on_hover_text(accent.label()).clicked() {
                    v.interface.accent = accent;
                }
            }
        });
    });
    row(ui, "UI scale", |ui, id| {
        let width = field_width(ui);
        ui.add_enabled_ui(false, |ui| {
            egui::ComboBox::from_id_salt("scale")
                .width(width)
                .selected_text("100%")
                .show_ui(ui, |_| {})
                .response
                .labelled_by(id);
        });
        ui.weak(egui::RichText::new("System display scale").small());
    });
}

fn viewport(ui: &mut egui::Ui, v: &mut Values) {
    choice(
        ui,
        "Background",
        &mut v.view.background,
        &[
            (Appearance::System, "Follow interface"),
            (Appearance::Light, "Light"),
            (Appearance::Dark, "Dark"),
        ],
    );
    ui.checkbox(&mut v.view.grid, "Show grid");
    row(ui, "Grid intensity", |ui, id| {
        slider(ui, &mut v.view.grid_intensity, 0..=100, id, "%", 1.);
    });
    ui.checkbox(&mut v.view.axes, "Show world axes");
}

fn units(ui: &mut egui::Ui, values: &mut Values, locked: bool) {
    use crate::state::MassUnit;
    ui.add_enabled_ui(!locked, |ui| {
        choice(
            ui,
            "Length units",
            &mut values.unit,
            &[
                ("mm".into(), "Millimeters (mm)"),
                ("m".into(), "Meters (m)"),
            ],
        );
        choice(
            ui,
            "Angle units",
            &mut values.angle,
            &[
                ("deg".into(), "Degrees (°)"),
                ("rad".into(), "Radians (rad)"),
            ],
        );
        choice(
            ui,
            "Mass units",
            &mut values.mass_unit,
            &[
                (MassUnit::Automatic, "Automatic"),
                (MassUnit::Kilograms, "Kilograms (kg)"),
                (MassUnit::Grams, "Grams (g)"),
            ],
        );
    })
    .response
    .on_disabled_hover_text("Apply or cancel property drafts before changing measurement units.");
    row(ui, "Decimal places", |ui, id| {
        ui.add_sized(
            [72., theme::CONTROL_HEIGHT],
            egui::DragValue::new(&mut values.decimals).range(0..=8),
        )
        .labelled_by(id);
    });
}

fn slider<T: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    value: &mut T,
    range: std::ops::RangeInclusive<T>,
    label: egui::Id,
    suffix: &str,
    step: f64,
) -> egui::Response {
    ui.horizontal(|ui| {
        let value_width = 72.;
        ui.spacing_mut().slider_width =
            (ui.available_width() - value_width - ui.spacing().item_spacing.x).max(24.);
        let slider = ui
            .add(egui::Slider::new(value, range.clone()).show_value(false))
            .labelled_by(label);
        let entry = ui
            .add_sized(
                [value_width, theme::CONTROL_HEIGHT],
                egui::DragValue::new(value)
                    .range(range)
                    .speed(step)
                    .max_decimals(2)
                    .suffix(suffix),
            )
            .labelled_by(label);
        slider.union(entry)
    })
    .inner
}
