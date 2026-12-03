//! One reviewed welcome preference transaction: global catalog plus selected-work assignments.
use super::*;
use crate::state::{Preferences, TagDefinition};
use std::collections::BTreeSet;
pub(super) struct Draft {
    pub assigned: BTreeSet<String>,
    pub catalog: BTreeMap<String, TagDefinition>,
    name: String,
    focus_name: bool,
    pub error: Option<String>,
}
impl Draft {
    pub fn new(preferences: &Preferences, path: &Path) -> Self {
        let mut preferences = preferences.clone();
        preferences.ensure_tag_catalog();
        Self {
            assigned: preferences
                .work_metadata
                .get(path)
                .map(|m| m.tags.iter().cloned().collect())
                .unwrap_or_default(),
            catalog: preferences.tag_catalog,
            name: String::new(),
            focus_name: true,
            error: None,
        }
    }
    pub fn ready(&self) -> bool {
        self.name.trim().is_empty()
    }
    fn validate_name(&self) -> Result<String, String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("Enter a tag name.".into());
        }
        if name.chars().count() > 48 || name.chars().any(char::is_control) {
            return Err("Use up to 48 characters without line breaks.".into());
        }
        if self
            .catalog
            .keys()
            .any(|existing| existing.to_lowercase() == name.to_lowercase())
        {
            return Err("That tag already exists. Choose it from Global tags.".into());
        }
        if self.assigned.len() >= 16 {
            return Err(
                "Remove a tag before adding another. A work can have up to 16 tags.".into(),
            );
        }
        Ok(name.into())
    }
    fn create(&mut self) -> Result<(), String> {
        let name = self.validate_name()?;
        self.catalog.insert(name.clone(), TagDefinition::random());
        self.assigned.insert(name);
        self.name.clear();
        self.error = None;
        Ok(())
    }
    pub fn commit(&self, preferences: &mut Preferences, path: &Path) -> Result<(), String> {
        if self.assigned.len() > 16
            || self
                .assigned
                .iter()
                .any(|name| !self.catalog.contains_key(name))
        {
            return Err("Choose up to 16 existing tags before saving.".into());
        }
        let mut next = preferences.clone();
        next.tag_catalog = self.catalog.clone();
        next.work_metadata
            .entry(path.to_path_buf())
            .or_default()
            .tags = self.assigned.iter().cloned().collect();
        next.save()?;
        *preferences = next;
        Ok(())
    }
    pub fn show(&mut self, ui: &mut egui::Ui) {
        use widgets::tag::{self, Action, Tag};
        ui.label(egui::RichText::new("On this work").font(typography::semibold(15.)));
        ui.weak("Remove a chip to unassign it. The global tag is kept.");
        if self.assigned.is_empty() {
            ui.add_space(6.);
            ui.weak("No tags assigned yet.");
        }
        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8., 8.);
            for name in &self.assigned {
                if tag::chip(
                    ui,
                    Tag {
                        name,
                        color: self.catalog[name].color,
                    },
                    Action::Remove,
                )
                .clicked()
                {
                    remove = Some(name.clone());
                }
            }
        });
        if let Some(name) = remove {
            self.assigned.remove(&name);
            self.error = None;
        }
        ui.add_space(20.);
        ui.separator();
        ui.add_space(12.);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Global tags").font(typography::semibold(15.)));
            ui.weak(format!("{}", self.catalog.len()));
        });
        ui.weak("Reuse tags across Systems, Scenes and Scenarios.");
        if self.catalog.is_empty() {
            ui.add_space(6.);
            ui.weak("Create your first tag below.");
        }
        let mut add = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8., 8.);
            for (name, definition) in &self.catalog {
                let mode = if self.assigned.contains(name) {
                    Action::Assigned
                } else {
                    Action::Add
                };
                if tag::chip(
                    ui,
                    Tag {
                        name,
                        color: definition.color,
                    },
                    mode,
                )
                .clicked()
                {
                    add = Some(name.clone());
                }
            }
        });
        if let Some(name) = add {
            if self.assigned.len() < 16 {
                self.assigned.insert(name);
                self.error = None;
            } else {
                self.error = Some(
                    "Remove a tag before adding another. A work can have up to 16 tags.".into(),
                );
            }
        }
        ui.add_space(20.);
        let label = ui.label("New tag");
        let valid = self.validate_name();
        let field = widgets::text_field::with_enabled_action(
            ui,
            &mut self.name,
            "Create & add",
            valid.is_ok(),
        );
        let response = field.field.labelled_by(label.id);
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, ui.is_enabled(), "New tag")
        });
        if std::mem::take(&mut self.focus_name) {
            response.request_focus();
        }
        if response.changed() {
            self.error = None;
        }
        let enter = response.lost_focus()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        if (field.action.clicked() || enter)
            && let Err(error) = self.create()
        {
            self.error = Some(error);
        }
        ui.weak("Each new tag gets a random color. Save applies the catalog and this work's tags together.");
        if !self.name.trim().is_empty() {
            ui.weak("Create the tag or clear its name before saving.");
        }
        if !self.name.trim().is_empty()
            && let Err(error) = self.validate_name()
        {
            ui.colored_label(theme::WARNING.color(), error);
        }
        if let Some(error) = &self.error {
            ui.colored_label(theme::ERROR.color(), error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn welcome_tags_are_global_colored_and_only_committed_as_one_reviewed_draft() {
        let a = Path::new("arm/system.xml");
        let b = Path::new("rover/system.xml");
        let mut preferences = Preferences::default();
        let mut draft = Draft::new(&preferences, a);
        draft.name = "Motion, lab".into();
        assert!(!draft.ready());
        draft.create().unwrap();
        assert!(draft.ready());
        let color = draft.catalog["Motion, lab"].color;
        assert!((color as usize) < theme::TAG_COLORS.len());
        assert!(preferences.tag_catalog.is_empty());
        draft.commit(&mut preferences, a).unwrap();
        assert_eq!(preferences.work_metadata[a].tags, ["Motion, lab"]);
        let mut preferences: Preferences =
            serde_json::from_slice(&serde_json::to_vec(&preferences).unwrap()).unwrap();
        let mut second = Draft::new(&preferences, b);
        assert_eq!(second.catalog["Motion, lab"].color, color);
        assert!(second.assigned.is_empty());
        second.assigned.insert("Motion, lab".into());
        second.commit(&mut preferences, b).unwrap();
        assert_eq!(preferences.work_metadata[b].tags, ["Motion, lab"]);
        let mut cancelled = Draft::new(&preferences, a);
        cancelled.assigned.clear();
        cancelled.name = "Discard me".into();
        cancelled.create().unwrap();
        drop(cancelled);
        assert_eq!(preferences.work_metadata[a].tags, ["Motion, lab"]);
        assert!(!preferences.tag_catalog.contains_key("Discard me"));
        let mut remove = Draft::new(&preferences, a);
        remove.assigned.clear();
        remove.commit(&mut preferences, a).unwrap();
        assert!(preferences.work_metadata[a].tags.is_empty());
        assert_eq!(preferences.tag_catalog["Motion, lab"].color, color);
        assert_eq!(preferences.work_metadata[b].tags, ["Motion, lab"]);
        preferences.work_metadata.clear();
        preferences.recent(b.into());
        assert_eq!(preferences.tag_catalog["Motion, lab"].color, color);
    }
    #[test]
    fn welcome_existing_tag_assignments_get_one_stable_global_color_and_names_are_validated() {
        let path = Path::new("scene.xml");
        let mut preferences = Preferences::default();
        preferences
            .work_metadata
            .entry(path.into())
            .or_default()
            .tags = vec!["Robotics".into()];
        preferences.ensure_tag_catalog();
        let color = preferences.tag_catalog["Robotics"];
        preferences.ensure_tag_catalog();
        assert_eq!(preferences.tag_catalog["Robotics"], color);
        let mut draft = Draft::new(&preferences, path);
        for name in ["", "robotics", "ROBOTICS", "new\nline"] {
            draft.name = name.into();
            assert!(draft.create().is_err());
        }
        draft.name = "x".repeat(49);
        assert!(draft.create().is_err());
        draft.name = "  Research  ".into();
        draft.create().unwrap();
        assert!(draft.assigned.contains("Research"));
        draft.assigned = (0..16).map(|i| format!("Tag {i}")).collect();
        draft.name = "One too many".into();
        assert!(draft.create().is_err());
    }
    #[test]
    fn welcome_tag_task_creates_and_reuses_chips_without_source_writes() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("system.xml");
        let mut session = crate::documents::DocumentSession::create(
            directory.path(),
            Kind::System,
            phoxal::model::identity::DefinitionUid::from_bytes([9; 16]).unwrap(),
            "Tag review",
        )
        .unwrap();
        session.save().unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let mut editor = Editor::testing(session);
        editor.execute(Intent::Close).unwrap();
        editor.preferences = Default::default();
        let mut state = State::default();
        library::act(Action::Tags(path.clone()), &mut state, &mut editor);
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        let draw = |editor: &mut Editor, state: &mut State, events| {
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000., 800.),
                    )),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |_| library::dialogs(&ctx, state, editor),
            );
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
        draw(&mut editor, &mut state, vec![]);
        draw(&mut editor, &mut state, vec![]);
        let nodes = draw(&mut editor, &mut state, vec![]);
        let click = |editor: &mut Editor,
                     state: &mut State,
                     nodes: &Vec<(egui::accesskit::NodeId, egui::accesskit::Node)>,
                     label: &str| {
            let rect = nodes
                .iter()
                .find(|(_, n)| {
                    n.label() == Some(label)
                        && matches!(
                            n.role(),
                            egui::accesskit::Role::Button | egui::accesskit::Role::TextInput
                        )
                })
                .unwrap_or_else(|| panic!("missing {label}"))
                .1
                .bounds()
                .unwrap();
            let pos = egui::pos2(
                ((rect.x0 + rect.x1) / 2.) as f32,
                ((rect.y0 + rect.y1) / 2.) as f32,
            );
            for pressed in [true, false] {
                draw(
                    editor,
                    state,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            pressed,
                            button: egui::PointerButton::Primary,
                            modifiers: Default::default(),
                        },
                    ],
                );
            }
        };
        assert!(
            nodes
                .iter()
                .any(|(_, node)| node.label() == Some("New tag"))
        );
        assert!(ctx.text_edit_focused());
        draw(
            &mut editor,
            &mut state,
            vec![egui::Event::Text("Mechanism".into())],
        );
        let nodes = draw(&mut editor, &mut state, vec![]);
        assert!(
            matches!(&state.task,Some(library::Task::Tags { draft,.. }) if draft.name == "Mechanism")
        );
        assert!(
            nodes
                .iter()
                .any(|(_, n)| n.label() == Some("Save tags") && n.is_disabled())
        );
        click(&mut editor, &mut state, &nodes, "Create & add");
        let nodes = draw(&mut editor, &mut state, vec![]);
        assert!(
            nodes
                .iter()
                .any(|(_, n)| n.label() == Some("Remove tag Mechanism"))
        );
        assert!(
            nodes
                .iter()
                .any(|(_, n)| n.label() == Some("Tag Mechanism already assigned"))
        );
        assert!(editor.preferences.tag_catalog.is_empty());
        click(&mut editor, &mut state, &nodes, "Save tags");
        assert!(state.task.is_none());
        assert_eq!(editor.preferences.work_metadata[&path].tags, ["Mechanism"]);
        library::act(Action::Tags(path.clone()), &mut state, &mut editor);
        let nodes = draw(&mut editor, &mut state, vec![]);
        click(&mut editor, &mut state, &nodes, "Remove tag Mechanism");
        let nodes = draw(&mut editor, &mut state, vec![]);
        assert!(
            nodes
                .iter()
                .any(|(_, n)| n.label() == Some("Add tag Mechanism"))
        );
        click(&mut editor, &mut state, &nodes, "Cancel");
        assert!(state.task.is_none());
        assert_eq!(editor.preferences.work_metadata[&path].tags, ["Mechanism"]);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert!(editor.session.is_none());
    }
}
