//! One application-wide Settings task. Drafts never edit authored source.
use crate::{
    app::Editor,
    preparation::Job,
    state::{Appearance, Preferences},
    ui::{icons::Icon, modal, theme, typography, widgets},
};
use bevy_egui::egui;
use std::path::PathBuf;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Category {
    #[default]
    Interface,
    Viewport,
    Measurements,
    Files,
}
impl Category {
    const ALL: [Self; 4] = [
        Self::Interface,
        Self::Viewport,
        Self::Measurements,
        Self::Files,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Interface => "Interface",
            Self::Viewport => "Viewport",
            Self::Measurements => "Measurements",
            Self::Files => "Files & editors",
        }
    }
    fn icon(self) -> Icon {
        match self {
            Self::Interface => Icon::Settings,
            Self::Viewport => Icon::Focus,
            Self::Measurements => Icon::Move,
            Self::Files => Icon::FileCode,
        }
    }
}
#[derive(Clone, PartialEq)]
struct Values {
    appearance: Appearance,
    orbit: f32,
    pan: f32,
    navigation: crate::state::NavigationInput,
    zoom: f32,
    invert_x: bool,
    invert_y: bool,
    unit: String,
    angle: String,
    decimals: usize,
    location: String,
    editor: Option<crate::code_editor::Configuration>,
    solid_editor: Option<crate::code_editor::Configuration>,
}
impl From<&Preferences> for Values {
    fn from(p: &Preferences) -> Self {
        Self {
            appearance: p.appearance,
            orbit: p.orbit_sensitivity,
            pan: p.pan_sensitivity,
            navigation: p.navigation_input,
            zoom: p.zoom_sensitivity,
            invert_x: p.invert_orbit_x,
            invert_y: p.invert_orbit_y,
            unit: p.length_unit.clone(),
            angle: p.angle_unit.clone(),
            decimals: p.decimals,
            location: p.new_work_location.clone(),
            editor: p.code_editor.clone(),
            solid_editor: p.solid_editor.clone(),
        }
    }
}
impl Values {
    fn reset_page(&mut self, category: Category, defaults: Self) {
        match category {
            Category::Interface => self.appearance = defaults.appearance,
            Category::Viewport => {
                self.orbit = defaults.orbit;
                self.pan = defaults.pan;
                self.navigation = defaults.navigation;
                self.zoom = defaults.zoom;
                self.invert_x = defaults.invert_x;
                self.invert_y = defaults.invert_y;
            }
            Category::Measurements => {
                self.unit = defaults.unit;
                self.angle = defaults.angle;
                self.decimals = defaults.decimals;
            }
            Category::Files => {
                self.location = defaults.location;
                self.editor = defaults.editor;
                self.solid_editor = defaults.solid_editor;
            }
        }
    }

    fn validate(&self) -> Result<(), String> {
        if !self.orbit.is_finite()
            || self.orbit <= 0.
            || !self.pan.is_finite()
            || self.pan <= 0.
            || !self.zoom.is_finite()
            || self.zoom <= 0.
        {
            return Err("Navigation speeds must be positive.".into());
        }
        if !matches!(self.unit.as_str(), "m" | "mm")
            || !matches!(self.angle.as_str(), "deg" | "rad")
            || self.decimals > 8
        {
            return Err("Choose metres or millimetres and up to 8 decimal places.".into());
        }
        let path = self.location.trim();
        if path.is_empty()
            || path.contains('\0')
            || !(path == "~" || path.starts_with("~/") || std::path::Path::new(path).is_absolute())
        {
            return Err("New work folder must be an absolute path or start with ~/.".into());
        }
        Ok(())
    }
    fn apply(&self, preferences: &mut Preferences) -> Result<(), String> {
        self.validate()?;
        let mut next = preferences.clone();
        next.appearance = self.appearance;
        next.orbit_sensitivity = self.orbit;
        next.pan_sensitivity = self.pan;
        next.navigation_input = self.navigation;
        next.zoom_sensitivity = self.zoom;
        next.invert_orbit_x = self.invert_x;
        next.invert_orbit_y = self.invert_y;
        next.length_unit = self.unit.clone();
        next.angle_unit = self.angle.clone();
        next.decimals = self.decimals;
        next.new_work_location = self.location.trim().into();
        next.code_editor = self.editor.clone();
        next.solid_editor = self.solid_editor.clone();
        next.save()?;
        *preferences = next;
        Ok(())
    }
}
struct Draft {
    values: Values,
    baseline: Values,
    error: Option<String>,
    notice: Option<String>,
}
#[derive(Clone, Copy)]
enum Choice {
    Folder,
    Editor,
    SolidEditor,
}
#[derive(Default)]
pub struct State {
    draft: Option<Draft>,
    category: Category,
    search: String,
    picker: Option<Job<Option<PathBuf>>>,
    before_reset: Option<Values>,
}
pub(crate) fn open(editor: &mut Editor) {
    editor.settings = true;
}

pub(crate) fn open_measurements(editor: &mut Editor) {
    editor.settings_ui.category = Category::Measurements;
    editor.settings_ui.search.clear();
    open(editor);
}

pub fn cancel(editor: &mut Editor) {
    editor.settings = false;
    editor.settings_ui.draft = None;
    editor.settings_ui.picker = None;
    editor.settings_ui.before_reset = None;
}
pub fn show(ctx: &egui::Context, editor: &mut Editor) {
    if !editor.settings {
        cancel(editor);
        return;
    }
    let units_locked = editor.has_editor_draft();
    let mut state = std::mem::take(&mut editor.settings_ui);
    if state.draft.is_none() {
        let values = Values::from(&editor.preferences);
        state.draft = Some(Draft {
            baseline: values.clone(),
            values,
            error: None,
            notice: None,
        });
    }
    if let Some(result) = state.picker.as_mut().and_then(Job::poll) {
        state.picker = None;
        let draft = state.draft.as_mut().unwrap();
        match result {
            Ok(Some(path)) => draft.values.location = path.display().to_string(),
            Ok(None) => (),
            Err(error) => draft.error = Some(error),
        }
    }
    if let Some((purpose, choice)) = editor.code_editor.settings_choice.take() {
        let draft = state.draft.as_mut().unwrap();
        match purpose {
            crate::code_editor::Purpose::Code => {
                draft.values.editor = Some(choice.clone());
                draft.baseline.editor = Some(choice);
            }
            crate::code_editor::Purpose::Solid => {
                draft.values.solid_editor = Some(choice.clone());
                draft.baseline.solid_editor = Some(choice);
            }
        }
        // The chooser's explicit Save owns this preference. Other settings
        // remain drafts, so cancelling this parent must not revert that save.
        draft.notice = Some(
            if purpose == crate::code_editor::Purpose::Code {
                "Code editor saved."
            } else {
                "Solid CAD tool saved."
            }
            .into(),
        );
    }
    let mut apply = false;
    let mut close = false;
    let mut choose = None;
    widgets::dialog::show(ctx, "settings", "Phoxal Settings", |ui| {
        widgets::dialog::header(
            ui,
            Icon::Settings,
            "Studio preferences",
            "Applies across documents",
        );
        let short = ui.available_width() < 650.
            || ctx
                .data(|d| d.get_temp::<f32>(egui::Id::new("native-modal-max-height")))
                .is_some_and(|h| h < 420.);
        ui.horizontal(|ui| {
            let width = (ui.available_width() - if short { 208. } else { 38. }).max(72.);
            ui.allocate_ui_with_layout(
                egui::vec2(width, theme::CONTROL_HEIGHT),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    widgets::text_field::search(
                        ui,
                        &mut state.search,
                        "Filter settings",
                        "Search settings",
                    );
                },
            );
            if short {
                egui::ComboBox::from_id_salt("settings-category")
                    .width(156.)
                    .selected_text(state.category.label())
                    .show_ui(ui, |ui| {
                        for category in Category::ALL {
                            if ui
                                .selectable_value(&mut state.category, category, category.label())
                                .clicked()
                            {
                                state.search.clear();
                            }
                        }
                    })
                    .response
                    .widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::ComboBox,
                            true,
                            "Settings category",
                        )
                    });
            }
            let reset = widgets::button::toolbar_icon(
                ui,
                Icon::Reset,
                "Reset settings…",
                "Reset this page or all settings.",
                None,
                true,
            );
            widgets::submenu::popup(&reset, |ui| reset_menu(ui, &mut state));
        });
        ui.add_space(8.);
        modal::body_reserving(ui, "settings-content", 88., |ui| {
            if short {
                settings_content(ui, &mut state, &mut choose, units_locked);
            } else {
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(180., 0.),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.label(
                                egui::RichText::new("Preferences")
                                    .small()
                                    .color(theme::SECONDARY.color()),
                            );
                            ui.add_space(8.);
                            for category in Category::ALL {
                                let selected =
                                    state.category == category && state.search.trim().is_empty();
                                let response = widgets::button::list_action(
                                    ui,
                                    category.icon(),
                                    category.label(),
                                    true,
                                );
                                ui.ctx().accesskit_node_builder(response.id, |n| {
                                    n.set_selected(selected)
                                });
                                if selected {
                                    ui.painter().rect_stroke(
                                        response.rect,
                                        theme::BUTTON_RADIUS,
                                        egui::Stroke::new(1.5, theme::ACCENT.color()),
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                if response.clicked() {
                                    state.category = category;
                                    state.search.clear();
                                }
                                ui.add_space(4.);
                            }
                        },
                    );
                    ui.add_space(20.);
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), 0.),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| settings_content(ui, &mut state, &mut choose, units_locked),
                    );
                });
            }
        });
        let draft = state.draft.as_mut().unwrap();
        let validation = draft.values.validate().and_then(|()| {
            if units_locked
                && (draft.values.angle != editor.preferences.angle_unit
                    || draft.values.unit != editor.preferences.length_unit)
            {
                Err("Apply or cancel property drafts before changing measurement units.".into())
            } else {
                Ok(())
            }
        });
        if let Some(error) = draft.error.as_ref().or_else(|| validation.as_ref().err()) {
            ui.colored_label(theme::ERROR.color(), error);
        } else if let Some(notice) = &draft.notice {
            ui.weak(notice);
        }
        let dirty = draft.values != draft.baseline;
        let actions = widgets::dialog::Footer {
            accept: "Apply",
            enabled: dirty && validation.is_ok() && state.picker.is_none(),
            dismiss: if dirty { "Cancel" } else { "Done" },
            remove: None,
        }
        .show(ui);
        apply = actions.accept;
        close = actions.dismiss;
    });
    if apply {
        let draft = state.draft.as_mut().unwrap();
        match draft.values.apply(&mut editor.preferences) {
            Ok(()) => {
                editor.preferences.configure_view(&mut editor.view);
                draft.baseline = draft.values.clone();
                draft.error = None;
                draft.notice = Some("Settings applied.".into());
            }
            Err(error) => {
                tracing::error!(%error, "Cannot save settings");
                draft.error = Some(error);
            }
        }
    }
    if let Some(choice) = choose {
        match choice {
            Choice::Folder => {
                state.picker = Some(crate::dialogs::pick_folder(
                    "Choose default folder for new work",
                ))
            }
            Choice::Editor => crate::code_editor::choose(
                editor,
                state.draft.as_ref().unwrap().values.editor.clone(),
            ),
            Choice::SolidEditor => crate::code_editor::choose_solid(
                editor,
                state.draft.as_ref().unwrap().values.solid_editor.clone(),
            ),
        }
    }
    editor.settings_ui = state;
    if close {
        cancel(editor);
    }
}
fn reset_menu(ui: &mut egui::Ui, state: &mut State) {
    ui.set_min_width(200.);
    let draft = state.draft.as_mut().unwrap();
    let reset_page = state.category != Category::Interface
        && state.search.trim().is_empty()
        && widgets::submenu::command(
            ui,
            Icon::Reset,
            "Reset this page",
            "",
            true,
            "Restore defaults for this category in the current draft.",
        );
    let reset_all = widgets::submenu::command(
        ui,
        Icon::Reset,
        "Reset all settings",
        "",
        true,
        "Restore defaults for every category in the current draft.",
    );
    if reset_page || reset_all {
        state.before_reset = Some(draft.values.clone());
        let defaults = Values::from(&Preferences::default());
        if reset_all {
            draft.values = defaults;
        } else {
            draft.values.reset_page(state.category, defaults);
        }
        draft.notice = Some("Defaults restored in this draft. Apply to save them.".into());
        draft.error = None;
        ui.close();
    }
    if state.before_reset.is_some()
        && widgets::submenu::command(
            ui,
            Icon::Undo,
            "Undo reset",
            "",
            true,
            "Restore the values from before the last reset.",
        )
    {
        draft.values = state.before_reset.take().unwrap();
        draft.notice = None;
        draft.error = None;
        ui.close();
    }
}

fn field(
    ui: &mut egui::Ui,
    category: Category,
    label: &str,
    help: &str,
    query: &str,
    control: impl FnOnce(&mut egui::Ui, egui::Id),
) -> usize {
    if !query.is_empty()
        && !format!("{} {label} {help}", category.label())
            .to_lowercase()
            .contains(query)
    {
        return 0;
    }
    widgets::form::row(ui, label, help, control);
    1
}
fn speed_control(
    ui: &mut egui::Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    label: egui::Id,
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
                    .speed(0.01)
                    .max_decimals(2)
                    .suffix("×"),
            )
            .labelled_by(label);
        slider.union(entry)
    })
    .inner
}
fn settings_content(
    ui: &mut egui::Ui,
    state: &mut State,
    choose: &mut Option<Choice>,
    units_locked: bool,
) {
    let query = state.search.trim().to_lowercase();
    let mut count = 0;
    let values = &mut state.draft.as_mut().unwrap().values;
    for category in Category::ALL {
        if query.is_empty() && state.category != category {
            continue;
        }
        // Categories and fields are explicit UI, not a registry or a second configuration owner.
        if query.is_empty() {
            ui.label(egui::RichText::new(category.label()).font(typography::semibold(17.)));
            ui.add_space(16.);
        }
        match category {
            Category::Interface => {
                count += field(
                    ui,
                    category,
                    "Appearance",
                    "Apply a theme to Studio and the viewport, or follow the system appearance.",
                    &query,
                    |ui, label| {
                        widgets::form::radio_options(
                            ui,
                            label,
                            &mut values.appearance,
                            &[
                                (Appearance::System, "System"),
                                (Appearance::Light, "Light"),
                                (Appearance::Dark, "Dark"),
                            ],
                        );
                    },
                );
                count += field(
                    ui,
                    category,
                    "Display scale",
                    "Studio follows the system display scale.",
                    &query,
                    |ui, label| {
                        ui.add_enabled_ui(false, |ui| {
                            widgets::form::radio_options(
                                ui,
                                label,
                                &mut 100,
                                &[
                                    (75, "75%"),
                                    (90, "90%"),
                                    (100, "100%"),
                                    (110, "110%"),
                                    (125, "125%"),
                                    (150, "150%"),
                                ],
                            );
                        });
                    },
                );
            }
            Category::Viewport => {
                count += field(
                    ui,
                    category,
                    "Navigation input",
                    "Trackpad: two fingers pan, Shift + two fingers orbit, pinch zoom. Mouse: wheel zoom, middle drag pan, right drag orbit.",
                    &query,
                    |ui, label| {
                        widgets::form::combo(
                            ui,
                            "navigation-input",
                            values.navigation.label(),
                            |ui| {
                                for value in crate::state::NavigationInput::ALL {
                                    ui.selectable_value(
                                        &mut values.navigation,
                                        value,
                                        value.label(),
                                    )
                                    .on_hover_text(value.help());
                                }
                            },
                        )
                        .labelled_by(label);
                    },
                );
                count += field(
                    ui,
                    category,
                    "Orbit speed",
                    "How quickly dragging turns the camera around its focus.",
                    &query,
                    |ui, label| {
                        let mut speed = values.orbit / 0.008;
                        let response = speed_control(ui, &mut speed, 0.125..=6.25, label);
                        if response.changed() {
                            values.orbit = speed * 0.008;
                        }
                    },
                );
                count += field(
                    ui,
                    category,
                    "Pan speed",
                    "How quickly panning moves the camera's focus.",
                    &query,
                    |ui, label| {
                        let mut speed = values.pan;
                        let response = speed_control(ui, &mut speed, 0.25..=4., label);
                        if response.changed() {
                            values.pan = speed;
                        }
                    },
                );
                count += field(
                    ui,
                    category,
                    "Zoom speed",
                    "How quickly scrolling changes camera distance.",
                    &query,
                    |ui, label| {
                        let mut speed = values.zoom / 0.002;
                        let response = speed_control(ui, &mut speed, 0.05..=10., label);
                        if response.changed() {
                            values.zoom = speed * 0.002;
                        }
                    },
                );
                for (label, help, value, icon) in [
                    (
                        "Invert horizontal orbit",
                        "Reverse the camera’s horizontal drag direction.",
                        &mut values.invert_x,
                        Icon::Rotate,
                    ),
                    (
                        "Invert vertical orbit",
                        "Reverse the camera’s vertical drag direction.",
                        &mut values.invert_y,
                        Icon::Rotate,
                    ),
                ] {
                    if query.is_empty()
                        || format!("{} {label} {help}", category.label())
                            .to_lowercase()
                            .contains(&query)
                    {
                        count += 1;
                        ui.push_id(label, |ui| {
                            widgets::choice_card::SelectionRow {
                                title: label,
                                subtitle: help,
                                detail: "",
                                icon: Some(icon),
                                enabled: true,
                            }
                            .show(ui, value);
                        });
                    }
                }
            }
            Category::Measurements => {
                count += field(
                    ui,
                    category,
                    "Angle units",
                    "Used for angular properties, rates and inspection. Source values remain radians.",
                    &query,
                    |ui, label| {
                        ui.add_enabled_ui(!units_locked, |ui| {
                            widgets::form::combo(
                                ui,
                                "settings-angle-unit",
                                if values.angle == "rad" {
                                    "Radians (rad)"
                                } else {
                                    "Degrees (°)"
                                },
                                |ui| {
                                    ui.selectable_value(
                                        &mut values.angle,
                                        "deg".into(),
                                        "Degrees (°)",
                                    );
                                    ui.selectable_value(
                                        &mut values.angle,
                                        "rad".into(),
                                        "Radians (rad)",
                                    );
                                },
                            )
                            .labelled_by(label)
                        })
                        .response
                        .on_disabled_hover_text(
                            "Apply or cancel property drafts before changing angle units.",
                        );
                    },
                );
                count += field(
                    ui,
                    category,
                    "Length units",
                    "Used in authoring fields. Source quantities stay in canonical SI units.",
                    &query,
                    |ui, label| {
                        let selected = if values.unit == "mm" {
                            "Millimetres (mm)"
                        } else {
                            "Metres (m)"
                        };
                        widgets::form::combo(ui, "settings-unit", selected, |ui| {
                            ui.selectable_value(&mut values.unit, "m".into(), "Metres (m)");
                            ui.selectable_value(&mut values.unit, "mm".into(), "Millimetres (mm)");
                        })
                        .labelled_by(label);
                    },
                );
                count += field(
                    ui,
                    category,
                    "Decimal places",
                    "Display precision for quantities. Design uses equivalent precision in metres and radians. Select a field to edit its exact value.",
                    &query,
                    |ui, label| {
                        ui.add_sized(
                            [ui.available_width(), theme::CONTROL_HEIGHT],
                            egui::DragValue::new(&mut values.decimals).range(0..=8),
                        )
                        .labelled_by(label);
                    },
                );
            }
            Category::Files => {
                count += field(
                    ui,
                    category,
                    "New work folder",
                    "Default location for new Systems, Scenes and Scenarios.",
                    &query,
                    |ui, label| {
                        let response =
                            widgets::text_field::with_action(ui, &mut values.location, "Browse…");
                        response.field.labelled_by(label);
                        if response.action.clicked() {
                            *choose = Some(Choice::Folder);
                        }
                    },
                );
                for (purpose, title, help, selected, choice) in [
                    (
                        crate::code_editor::Purpose::Code,
                        "Rust editor",
                        "Application used when opening Driver and Scenario source code.",
                        &values.editor,
                        Choice::Editor,
                    ),
                    (
                        crate::code_editor::Purpose::Solid,
                        "Solid CAD tool",
                        "Default application for Open in CAD.",
                        &values.solid_editor,
                        Choice::SolidEditor,
                    ),
                ] {
                    count += field(ui, category, title, help, &query, |ui, label| {
                        ui.horizontal_wrapped(|ui| {
                            crate::code_editor::selected_application(
                                ui,
                                selected.as_ref(),
                                purpose,
                            )
                            .labelled_by(label);
                            if widgets::button::animated_icon_action(
                                ui,
                                if purpose == crate::code_editor::Purpose::Code {
                                    Icon::FileCode
                                } else {
                                    Icon::Solid
                                },
                                if selected.is_some() {
                                    "Change…"
                                } else {
                                    "Choose…"
                                },
                                true,
                            )
                            .on_hover_text("Choose and save the application used across Studio.")
                            .clicked()
                            {
                                *choose = Some(choice);
                            }
                        });
                    });
                }
            }
        }
    }
    if count == 0 {
        ui.weak("No matching settings. Try another name or category.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{documents::DocumentSession, source::Kind};
    use phoxal::model::identity::DefinitionUid;

    fn editor() -> (tempfile::TempDir, Editor) {
        let dir = tempfile::tempdir().unwrap();
        let mut session = DocumentSession::create(
            dir.path(),
            Kind::System,
            DefinitionUid::from_bytes([19; 16]).unwrap(),
            "Settings review",
        )
        .unwrap();
        session.save().unwrap();
        let mut editor = Editor::testing(session);
        editor.preferences = Preferences::default();
        editor.settings = true;
        (dir, editor)
    }

    #[test]
    fn applying_settings_preserves_work_catalog_source_and_camera_pose() {
        let (dir, mut editor) = editor();
        let source = std::fs::read(dir.path().join("system.xml")).unwrap();
        let path = dir.path().join("system.xml");
        editor.preferences.recent(path.clone());
        editor
            .preferences
            .work_metadata
            .entry(path.clone())
            .or_default()
            .tags = vec!["Robotics".into()];
        editor.preferences.ensure_tag_catalog();
        let catalog = editor.preferences.tag_catalog.clone();
        editor.view.pivot = [1.25, -2., 3.];
        editor.view.yaw = 0.6;
        editor.view.distance = 8.;
        let mut expected = editor.view.clone();
        let mut values = Values::from(&editor.preferences);
        values.appearance = Appearance::Light;
        values.pan = 2.;
        values.invert_x = true;
        values.unit = "mm".into();
        values.decimals = 5;
        values.location = dir.path().join("new-work").display().to_string();
        values.apply(&mut editor.preferences).unwrap();
        editor.preferences.configure_view(&mut editor.view);
        expected.pan_sensitivity = 2.;
        expected.invert_x = true;
        assert!(editor.view == expected);
        assert_eq!(editor.preferences.appearance, Appearance::Light);
        assert_eq!(editor.preferences.recents, vec![path.clone()]);
        assert_eq!(
            editor.preferences.work_metadata[&path].tags,
            vec!["Robotics"]
        );
        assert_eq!(editor.preferences.tag_catalog, catalog);
        assert_eq!(std::fs::read(path).unwrap(), source);
        assert!(!editor.dirty());
        assert!(!dir.path().join("new-work").exists());
        editor.begin_create(Kind::Scene);
        assert_eq!(editor.new_root.as_ref().unwrap().location, values.location);
    }

    #[test]
    fn invalid_values_do_not_replace_preferences_and_native_close_discards_drafts() {
        let (_dir, mut editor) = editor();
        let before = serde_json::to_value(&editor.preferences).unwrap();
        let mut values = Values::from(&editor.preferences);
        for invalid in ["", "relative/folder"] {
            values.location = invalid.into();
            assert!(values.apply(&mut editor.preferences).is_err());
            assert_eq!(serde_json::to_value(&editor.preferences).unwrap(), before);
        }
        values = Values::from(&editor.preferences);
        values.pan = f32::NAN;
        assert!(values.apply(&mut editor.preferences).is_err());
        editor.settings_ui.draft = Some(Draft {
            baseline: Values::from(&editor.preferences),
            values,
            error: None,
            notice: None,
        });
        crate::workbench::cancel_native_dialog(&mut editor, "settings");
        assert!(!editor.settings);
        assert!(editor.settings_ui.draft.is_none());
        assert_eq!(serde_json::to_value(&editor.preferences).unwrap(), before);
    }

    #[test]
    fn display_scale_stays_at_100_percent_with_an_older_profile_and_zoom_shortcuts() {
        let (_dir, mut editor) = editor();
        editor.preferences =
            serde_json::from_str(r#"{"ui_scale":1.5,"length_unit":"mm"}"#).unwrap();
        assert_eq!(editor.preferences.length_unit, "mm");
        assert_eq!(editor.preferences.appearance, Appearance::System);

        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("native-tool-window"), true);
            d.insert_temp(egui::Id::new("native-modal-id"), "settings".to_owned());
        });
        let size = egui::vec2(900., 560.);
        frame(&ctx, &mut editor, size, vec![]).drop_without_applying_deltas();
        for key in [egui::Key::Equals, egui::Key::Minus] {
            frame(
                &ctx,
                &mut editor,
                size,
                vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                }],
            )
            .drop_without_applying_deltas();

            let output = frame(&ctx, &mut editor, size, vec![]);
            assert_eq!(ctx.zoom_factor(), 1.);
            let nodes = &output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes;
            let scales: Vec<_> = nodes
                .iter()
                .filter_map(|(_, node)| {
                    (node.role() == egui::accesskit::Role::RadioButton
                        && node.label().is_some_and(|label| label.ends_with('%')))
                    .then_some(node)
                })
                .collect();
            assert!(!scales.is_empty());
            assert!(scales.iter().all(|node| node.is_disabled()));
            let selected: Vec<_> = scales
                .iter()
                .filter(|node| node.toggled() == Some(egui::accesskit::Toggled::True))
                .filter_map(|node| node.label())
                .collect();
            assert_eq!(selected, ["100%"]);
            output.drop_without_applying_deltas();
        }
    }

    fn frame(
        ctx: &egui::Context,
        editor: &mut Editor,
        size: egui::Vec2,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            },
            |_| show(ctx, editor),
        )
    }

    #[test]
    fn saving_editor_from_child_survives_parent_cancel_without_applying_other_drafts() {
        for purpose in [
            crate::code_editor::Purpose::Code,
            crate::code_editor::Purpose::Solid,
        ] {
            let (directory, mut editor) = editor();
            let source = std::fs::read(directory.path().join("system.xml")).unwrap();
            let app = directory.path().join("RustRover.app");
            std::fs::create_dir(&app).unwrap();
            let choice = crate::code_editor::Configuration::Application(app);
            let parent = egui::Context::default();
            crate::ui::install(&parent);
            parent.enable_accesskit();
            parent.data_mut(|d| {
                d.insert_temp(egui::Id::new("native-tool-window"), true);
                d.insert_temp(egui::Id::new("native-modal-id"), "settings".to_owned());
            });
            let size = egui::vec2(900., 720.);
            frame(&parent, &mut editor, size, vec![]).drop_without_applying_deltas();
            editor.settings_ui.category = Category::Files;
            let original_pan = editor.preferences.pan_sensitivity;
            editor.settings_ui.draft.as_mut().unwrap().values.pan = original_pan * 2.;
            match purpose {
                crate::code_editor::Purpose::Code => {
                    crate::code_editor::choose(&mut editor, Some(choice.clone()))
                }
                crate::code_editor::Purpose::Solid => {
                    crate::code_editor::choose_solid(&mut editor, Some(choice.clone()))
                }
            }
            let child = egui::Context::default();
            crate::ui::install(&child);
            child.enable_accesskit();
            child.data_mut(|d| {
                d.insert_temp(egui::Id::new("native-tool-window"), true);
                d.insert_temp(egui::Id::new("native-modal-id"), "code-editor".to_owned());
            });
            let mut render_child = |events| {
                child.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        events,
                        ..Default::default()
                    },
                    |_| crate::code_editor::show(&child, &mut editor),
                )
            };
            render_child(vec![]).drop_without_applying_deltas();
            let output = render_child(vec![]);
            let target = output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .find(|(_, node)| {
                    node.label()
                        == Some(if purpose == crate::code_editor::Purpose::Code {
                            "Save editor"
                        } else {
                            "Save CAD tool"
                        })
                })
                .unwrap()
                .0;
            output.drop_without_applying_deltas();
            render_child(vec![egui::Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::Click,
                    target_tree: egui::accesskit::TreeId::ROOT,
                    target_node: target,
                    data: None,
                },
            )])
            .drop_without_applying_deltas();
            assert!(!crate::code_editor::busy(&editor));
            assert_eq!(purpose.preference(&editor.preferences), Some(&choice));
            let output = frame(&parent, &mut editor, size, vec![]);
            let nodes = &output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes;
            assert!(
                nodes
                    .iter()
                    .any(|(_, node)| node.value() == Some("RustRover")
                        || node.label() == Some("RustRover"))
            );
            assert!(
                nodes
                    .iter()
                    .any(|(_, node)| node.label() == Some("Change…"))
            );
            output.drop_without_applying_deltas();
            let draft = editor.settings_ui.draft.as_ref().unwrap();
            let (value, baseline) = if purpose == crate::code_editor::Purpose::Code {
                (&draft.values.editor, &draft.baseline.editor)
            } else {
                (&draft.values.solid_editor, &draft.baseline.solid_editor)
            };
            assert_eq!(value, &Some(choice.clone()));
            assert_eq!(baseline, &Some(choice.clone()));
            assert_ne!(draft.values.pan, draft.baseline.pan);
            cancel(&mut editor);
            editor.settings = true;
            frame(&parent, &mut editor, size, vec![]).drop_without_applying_deltas();
            assert_eq!(purpose.preference(&editor.preferences), Some(&choice));
            assert_eq!(editor.preferences.pan_sensitivity, original_pan);
            assert_eq!(
                std::fs::read(directory.path().join("system.xml")).unwrap(),
                source
            );
        }
    }
    #[test]
    fn tool_rows_share_change_actions_and_have_no_individual_reset() {
        let (_directory, mut editor) = editor();
        editor.preferences.code_editor = Some(crate::code_editor::Configuration::Application(
            "/Applications/RustRover.app".into(),
        ));
        editor.preferences.solid_editor = Some(crate::code_editor::Configuration::Application(
            "/Applications/Blender.app".into(),
        ));
        editor.settings_ui.category = Category::Files;
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        frame(&ctx, &mut editor, egui::vec2(900., 720.), vec![]).drop_without_applying_deltas();
        let output = frame(&ctx, &mut editor, egui::vec2(900., 720.), vec![]);
        let nodes = output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .clone();
        output.drop_without_applying_deltas();
        assert_eq!(
            nodes
                .iter()
                .filter(|(_, n)| n.label() == Some("Change…"))
                .count(),
            2
        );
        assert!(!nodes.iter().any(|(_, n)| n.label() == Some("Reset")));
        assert!(nodes.iter().any(
            |(_, n)| n.label() == Some("Solid CAD tool") || n.value() == Some("Solid CAD tool")
        ));
    }
    #[test]
    fn search_reaches_other_categories_and_narrow_layout_keeps_actions_accessible() {
        for size in [
            egui::vec2(900., 720.),
            egui::vec2(560., 400.),
            egui::vec2(420., 300.),
        ] {
            let (_dir, mut editor) = editor();
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            ctx.enable_accesskit();
            ctx.data_mut(|d| {
                d.insert_temp(egui::Id::new("native-tool-window"), true);
                d.insert_temp(egui::Id::new("native-modal-id"), "settings".to_string());
                d.insert_temp(egui::Id::new("native-modal-max-height"), size.y);
            });
            frame(&ctx, &mut editor, size, vec![]).drop_without_applying_deltas();
            editor.settings_ui.search = "rust editor".into();
            let out = frame(&ctx, &mut editor, size, vec![]);
            let nodes = out
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .clone();
            out.drop_without_applying_deltas();
            assert!(
                nodes
                    .iter()
                    .any(|(_, n)| n.label() == Some("Not selected")
                        || n.value() == Some("Not selected")),
                "{:?}",
                nodes
                    .iter()
                    .map(|(_, n)| (n.role(), n.label(), n.value()))
                    .collect::<Vec<_>>()
            );
            assert!(nodes.iter().any(|(_, n)| n.label() == Some("Choose…")));
            assert!(!nodes.iter().any(|(_, n)| n.label() == Some("Orbit speed")));
            for label in ["Done", "Apply"] {
                let node = &nodes
                    .iter()
                    .find(|(_, n)| n.label() == Some(label))
                    .unwrap()
                    .1;
                let r = node.bounds().unwrap();
                assert!(
                    r.x0 >= 0. && r.y0 >= 0. && r.x1 <= size.x as f64 && r.y1 <= size.y as f64,
                    "{label} at {r:?} in {size:?}"
                );
            }
        }
    }

    #[test]
    fn settings_done_cancel_and_apply_follow_the_last_applied_navigation_preference() {
        let (_dir, mut editor) = editor();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("native-tool-window"), true);
            d.insert_temp(egui::Id::new("native-modal-id"), "settings".to_owned());
        });
        let size = egui::vec2(900., 720.);
        let nodes = |editor: &mut Editor| {
            let output = frame(&ctx, editor, size, vec![]);
            let nodes = output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .clone();
            output.drop_without_applying_deltas();
            nodes
        };
        let clean = nodes(&mut editor);
        assert!(clean.iter().any(|(_, n)| n.label() == Some("Done")));
        assert!(!clean.iter().any(|(_, n)| n.label() == Some("Cancel")));
        editor.settings_ui.draft.as_mut().unwrap().values.navigation =
            crate::state::NavigationInput::Trackpad;
        let dirty = nodes(&mut editor);
        assert!(dirty.iter().any(|(_, n)| n.label() == Some("Cancel")));
        let target = dirty
            .iter()
            .find(|(_, n)| n.label() == Some("Apply"))
            .unwrap()
            .0;
        frame(
            &ctx,
            &mut editor,
            size,
            vec![egui::Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::Click,
                    target_tree: egui::accesskit::TreeId::ROOT,
                    target_node: target,
                    data: None,
                },
            )],
        )
        .drop_without_applying_deltas();
        assert_eq!(
            editor.preferences.navigation_input,
            crate::state::NavigationInput::Trackpad
        );
        assert!(
            nodes(&mut editor)
                .iter()
                .any(|(_, n)| n.label() == Some("Done"))
        );
        editor.settings_ui.draft.as_mut().unwrap().values.navigation =
            crate::state::NavigationInput::Mouse;
        cancel(&mut editor);
        assert_eq!(
            editor.preferences.navigation_input,
            crate::state::NavigationInput::Trackpad
        );
        assert!(!editor.dirty());
    }
}
