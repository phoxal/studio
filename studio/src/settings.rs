//! One application-wide Settings task. Drafts never edit authored source.
use crate::{
    app::Editor,
    preparation::Job,
    state::{Appearance, Preferences},
    ui::{icons::Icon, theme, typography, widgets},
};
use bevy_egui::egui;
use std::path::PathBuf;

mod pages;
use pages::Page;

#[derive(Clone, PartialEq)]
struct Values {
    appearance: Appearance,
    mass_unit: crate::state::MassUnit,
    build_output_on_start: bool,
    console_capacity: usize,
    interface: crate::state::Interface,
    view: crate::state::ViewDefaults,
    sketch: crate::state::SketchDisplay,
    reopen_last: bool,
    show_recents: bool,
    translation_snap: f64,
    angular_snap: f64,
    sort: crate::state::WorkSort,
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
            mass_unit: p.mass_unit,
            build_output_on_start: p.build_output_on_start,
            console_capacity: p.console_capacity,
            interface: p.interface,
            sketch: p.sketch_display,
            reopen_last: p.reopen_last,
            show_recents: p.show_recents,
            translation_snap: p.translation_snap,
            angular_snap: p.angular_snap,
            sort: p.work_sort,
            view: p.view_defaults,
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
    fn update_view(&self, before: &Values, view: &mut crate::camera::View) {
        if self.view.grid != before.view.grid {
            view.grid = self.view.grid;
            view.design_grid = self.view.grid;
        }
        if self.view.axes != before.view.axes {
            view.world_axes = self.view.axes;
        }
        if self.view.joints != before.view.joints {
            view.joint_markers = self.view.joints;
        }
        if self.view.capabilities != before.view.capabilities {
            view.capability_frames = self.view.capabilities;
        }
        if self.view.contacts != before.view.contacts {
            view.contact_marks = self.view.contacts;
        }
        if self.view.mass_centers != before.view.mass_centers {
            view.mass_centers = self.view.mass_centers;
        }
    }

    fn reset_page(&mut self, page: Page, defaults: Self) {
        match page {
            Page::Appearance => {
                self.appearance = defaults.appearance;
                self.interface = defaults.interface;
            }
            Page::General => {
                self.reopen_last = defaults.reopen_last;
                self.show_recents = defaults.show_recents;
                self.sort = defaults.sort;
            }
            Page::Viewport => {
                self.view.grid = defaults.view.grid;
                self.view.axes = defaults.view.axes;
                self.view.grid_intensity = defaults.view.grid_intensity;
                self.view.background = defaults.view.background;
            }
            Page::Navigation => {
                self.navigation = defaults.navigation;
                self.orbit = defaults.orbit;
                self.zoom = defaults.zoom;
                self.pan = defaults.pan;
                self.invert_x = defaults.invert_x;
                self.invert_y = defaults.invert_y;
            }
            Page::Modeling => {
                self.sketch = defaults.sketch;
                self.translation_snap = defaults.translation_snap;
                self.angular_snap = defaults.angular_snap;
            }
            Page::Units => {
                self.unit = defaults.unit;
                self.angle = defaults.angle;
                self.mass_unit = defaults.mass_unit;
                self.decimals = defaults.decimals;
            }
            Page::Editors => {
                self.editor = defaults.editor;
                self.solid_editor = defaults.solid_editor;
            }
            Page::Build => self.build_output_on_start = defaults.build_output_on_start,
            Page::Diagnostics => self.console_capacity = defaults.console_capacity,
            Page::Projects => self.location = defaults.location,
            Page::Simulation => {
                self.view.joints = defaults.view.joints;
                self.view.capabilities = defaults.view.capabilities;
            }
            Page::Physics => {
                self.view.contacts = defaults.view.contacts;
                self.view.mass_centers = defaults.view.mass_centers;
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
        if !(1e-12..=1e6).contains(&self.translation_snap)
            || !(0.001..=180.).contains(&self.angular_snap)
        {
            return Err("Choose positive snap increments and a rotation of up to 180°.".into());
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
        next.mass_unit = self.mass_unit;
        next.build_output_on_start = self.build_output_on_start;
        next.console_capacity = self.console_capacity;
        next.interface = self.interface;
        next.sketch_display = self.sketch;
        next.reopen_last = self.reopen_last;
        next.show_recents = self.show_recents;
        next.translation_snap = self.translation_snap;
        next.angular_snap = self.angular_snap;
        next.work_sort = self.sort;
        next.view_defaults = self.view;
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
    category: Page,
    picker: Option<Job<Option<PathBuf>>>,
    before_reset: Option<Values>,
}
pub(crate) fn open(editor: &mut Editor) {
    editor.settings = true;
}

pub(crate) fn open_measurements(editor: &mut Editor) {
    editor.settings_ui.category = Page::Units;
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
    let mut accept = false;
    let mut close = false;
    let mut choose = None;
    widgets::dialog::show(ctx, "settings", "Phoxal Settings", |ui| {
        let bounds = ui.available_rect_before_wrap();
        let body = bounds.with_max_y(bounds.bottom() - 57.);
        let sidebar = body.with_max_x(body.left() + 192.);
        ui.painter().rect_filled(sidebar, 0., theme::CHROME.color());
        let mut nav = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("settings-navigation")
                .max_rect(sidebar.shrink2(egui::vec2(12., 14.))),
        );
        egui::ScrollArea::vertical()
            .id_salt("pages")
            .show(&mut nav, |ui| pages::sidebar(ui, &mut state.category));
        ui.painter().vline(
            sidebar.right(),
            body.y_range(),
            egui::Stroke::new(1., theme::DIVIDER.color()),
        );
        let page_rect = body
            .with_min_x(sidebar.right() + 1.)
            .shrink2(egui::vec2(20., 12.));
        let mut page = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(state.category)
                .max_rect(page_rect),
        );
        page.set_clip_rect(page_rect);
        // Reserve the scrollbar gutter on every page so fields stay aligned when switching.
        let form_width = page.available_width() - page.spacing().scroll.allocated_width();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(&mut page, |ui| {
                ui.set_max_width(form_width);
                pages::content(
                    ui,
                    state.category,
                    &mut state.draft.as_mut().unwrap().values,
                    &mut choose,
                    units_locked,
                );
            });
        let draft = state.draft.as_ref().unwrap();
        let validation = draft.values.validate().and_then(|()| {
            if units_locked
                && (draft.values.angle != editor.preferences.angle_unit
                    || draft.values.unit != editor.preferences.length_unit
                    || draft.values.mass_unit != editor.preferences.mass_unit)
            {
                Err("Apply or cancel property drafts before changing measurement units.".into())
            } else {
                Ok(())
            }
        });
        let dirty = draft.values != draft.baseline;
        let enabled = validation.is_ok() && state.picker.is_none();
        let error = draft
            .error
            .as_ref()
            .or_else(|| validation.as_ref().err())
            .cloned();
        let message = error.as_ref().or(draft.notice.as_ref()).cloned();
        let footer = bounds.with_min_y(body.bottom());
        #[cfg(target_os = "macos")]
        crate::ui::modal::resize::pin_footer(ui, footer.top() - 2.);
        ui.painter().hline(
            footer.x_range(),
            footer.top(),
            egui::Stroke::new(1., theme::DIVIDER.color()),
        );
        let mut bar = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(footer.shrink2(egui::vec2(16., 8.)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        bar.spacing_mut().item_spacing.x = 8.;
        let reset = widgets::button::icon_action(
            &mut bar,
            Icon::Reset,
            "Restore Defaults",
            widgets::Action::Toolbar,
            true,
        );
        widgets::submenu::popup(&reset, |ui| reset_menu(ui, &mut state));
        bar.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            accept = widgets::button::action_with_min_width(
                ui,
                "OK",
                widgets::Action::Primary,
                enabled,
                76.,
            )
            .clicked();
            apply = widgets::button::action_with_min_width(
                ui,
                "Apply",
                widgets::Action::Ordinary,
                dirty && enabled,
                76.,
            )
            .clicked();
            close = widgets::button::action_with_min_width(
                ui,
                "Cancel",
                widgets::Action::Ordinary,
                true,
                76.,
            )
            .clicked();
            if let Some(message) = message {
                ui.add(
                    egui::Label::new(egui::RichText::new(&message).small().color(
                        if error.is_some() {
                            theme::ERROR.color()
                        } else {
                            theme::SECONDARY.color()
                        },
                    ))
                    .truncate(),
                )
                .on_hover_text(message);
            }
        });
        if accept && !dirty {
            close = true;
            accept = false;
        }
        ui.advance_cursor_after_rect(bounds);
    });
    if apply || accept {
        let draft = state.draft.as_mut().unwrap();
        match draft.values.apply(&mut editor.preferences) {
            Ok(()) => {
                editor.preferences.configure_view(&mut editor.view);
                draft.values.update_view(&draft.baseline, &mut editor.view);
                close |= accept;
                draft.baseline = draft.values.clone();
                state.before_reset = None;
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
    let reset_page = widgets::submenu::command(
        ui,
        Icon::Reset,
        "Reset this page",
        "",
        true,
        "Restore this page’s defaults in the current draft.",
    );
    let reset_all = widgets::submenu::command(
        ui,
        Icon::Reset,
        "Reset all settings",
        "",
        true,
        "Restore defaults for every category in the current draft.",
    );
    if reset_all || reset_page {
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
    fn saved_defaults_reach_new_views_and_unrelated_edits_preserve_view_overrides() {
        let (_, mut editor) = editor();
        let baseline = Values::from(&editor.preferences);
        let mut values = baseline.clone();
        values.view.grid = false;
        values.view.joints = true;
        values.interface.accent = crate::state::Accent::Teal;
        values.mass_unit = crate::state::MassUnit::Grams;
        values.sketch.snap = false;
        editor.view.world_axes = false;
        values.apply(&mut editor.preferences).unwrap();
        values.update_view(&baseline, &mut editor.view);
        assert!(!editor.view.grid && !editor.view.world_axes && editor.view.joint_markers);
        let saved: Preferences =
            serde_json::from_slice(&serde_json::to_vec(&editor.preferences).unwrap()).unwrap();
        let new_view = saved.view();
        assert!(!new_view.grid && new_view.world_axes && new_view.joint_markers);
        assert!(!saved.sketch_display.snap);
        assert_eq!(saved.interface.accent, crate::state::Accent::Teal);
        let ctx = egui::Context::default();
        crate::ui::measurements(&ctx, &editor);
        assert_eq!(crate::ui::quantity::preferred(&ctx, "kg", 1.), ("g", 0.001));
        values.reset_page(Page::Viewport, baseline);
        assert!(values.view.grid && values.view.joints);
        assert!(!values.sketch.snap);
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
            assert!(
                nodes
                    .iter()
                    .any(|(_, node)| node.role() == egui::accesskit::Role::ComboBox
                        && node.is_disabled()
                        && node.value() == Some("100%"))
            );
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
    fn settings_sliders_fill_the_value_column_and_unit_choices_have_separate_rows() {
        use egui::accesskit::Role;
        let (_dir, mut editor) = editor();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("native-tool-window"), true);
            d.insert_temp(egui::Id::new("native-modal-id"), "settings".to_owned());
        });
        for size in [egui::vec2(760., 460.), egui::vec2(1120., 690.)] {
            let mut tracks = Vec::new();
            for page in [Page::Viewport, Page::Navigation, Page::Units] {
                editor.settings_ui.category = page;
                frame(&ctx, &mut editor, size, vec![]).drop_without_applying_deltas();
                let output = frame(&ctx, &mut editor, size, vec![]);
                let nodes = &output
                    .platform_output
                    .accesskit_update
                    .as_ref()
                    .unwrap()
                    .nodes;
                if page == Page::Units {
                    let mut fields: Vec<_> = nodes
                        .iter()
                        .filter(|(_, n)| n.role() == Role::ComboBox)
                        .map(|(_, n)| n.bounds().unwrap())
                        .collect();
                    fields.sort_by(|a, b| a.y0.total_cmp(&b.y0));
                    assert_eq!(fields.len(), 3);
                    for pair in fields.windows(2) {
                        assert_eq!(pair[0].x0, pair[1].x0);
                        assert!(pair[1].y0 - pair[0].y1 >= 8., "{pair:?}");
                    }
                } else {
                    tracks.extend(
                        nodes
                            .iter()
                            .filter(|(_, n)| n.role() == Role::Slider)
                            .map(|(_, n)| n.bounds().unwrap()),
                    );
                }
                output.drop_without_applying_deltas();
            }
            assert_eq!(tracks.len(), 4);
            for track in &tracks {
                assert!((tracks[0].x0 - track.x0).abs() <= 1.);
                assert!((tracks[0].x1 - track.x1).abs() <= 1., "{tracks:?}");
                assert!(track.x1 - track.x0 >= f64::from(size.x) - 490., "{track:?}");
                assert!(track.x1 < f64::from(size.x) - 72.);
            }
        }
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
            editor.settings_ui.category = Page::Editors;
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
        editor.settings_ui.category = Page::Editors;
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
    fn sidebar_and_footer_stay_accessible_at_the_minimum_size() {
        for size in [egui::vec2(900., 720.), egui::vec2(760., 460.)] {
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
            editor.settings_ui.category = Page::Editors;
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
            for label in ["Cancel", "Apply", "OK", "Restore Defaults"] {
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
    fn settings_ok_cancel_and_apply_follow_the_last_applied_navigation_preference() {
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
        assert!(clean.iter().any(|(_, n)| n.label() == Some("OK")));
        assert!(clean.iter().any(|(_, n)| n.label() == Some("Cancel")));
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
                .any(|(_, n)| n.label() == Some("OK"))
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
