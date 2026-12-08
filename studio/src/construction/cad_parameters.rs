//! Edit Solid-local and shared Component CAD length parameters.

use crate::ui::quantity::display_length;
use std::path::{Path, PathBuf};

use phoxal::model::identity::{ObjectId, SourceDigest};

use super::{Editor, cad_edit, cad_task, egui, theme, widgets};
use crate::source::{Assembly, CadGeometry, CadParameter, Definition, Edit, Kind};

pub(super) const TITLE: &str = "CAD Parameters";

pub(super) struct ComponentTask {
    owner: PathBuf,
    revision: SourceDigest,
    fields: Task,
}

impl ComponentTask {
    pub(super) fn new(editor: &Editor) -> Option<Self> {
        let document = editor.document()?;
        let Definition::Assembly(component) = document.definition() else {
            return None;
        };
        if document.kind() != Kind::Component || document.is_composite_component() {
            return None;
        }
        Some(Self {
            owner: editor.active.clone()?,
            revision: document.digest(),
            fields: Task::with_parameters(None, &component.cad_parameters),
        })
    }

    pub(super) fn has_changes(&self) -> bool {
        self.fields.has_changes()
    }

    pub(super) fn show(mut self, root: &mut egui::Ui, editor: &mut Editor) -> Option<Self> {
        if editor.active.as_ref() != Some(&self.owner) {
            return None;
        }
        if self.fields.poll(editor, &self.owner, self.revision) {
            let mut applied = Self::new(editor)?;
            if let Some(selected) = applied
                .fields
                .parameters
                .iter()
                .position(|entry| entry.parameter.name == self.fields.name.trim())
            {
                applied.fields.select(selected);
            }
            self = applied;
        }
        let source_current = editor.document()?.digest() == self.revision;
        let dismiss = cad_task::panel(
            root,
            TITLE,
            cad_task::Context::Label("Shared Component dimensions"),
            TITLE,
            |ui| {
                cad_task::body(ui, |ui| self.fields.show_fields(ui, source_current));
                let dismiss = if self.fields.has_changes() {
                    "Cancel"
                } else {
                    "Done"
                };
                self.fields
                    .actions(ui, editor, &self.owner, None, source_current, dismiss)
            },
        );
        (!dismiss).then_some(self)
    }

    pub(super) fn preview(&self, editor: &Editor) -> Option<&cad_edit::Prepared> {
        if editor.active.as_ref() != Some(&self.owner)
            || editor.document()?.digest() != self.revision
        {
            return None;
        }
        self.fields.prepared()
    }
}

pub(super) struct Task {
    parameters: Vec<Parameter>,
    component_only: bool,
    can_add: bool,
    selected: usize,
    name: String,
    expression: String,
    preview: cad_edit::Preview<(String, String)>,
    feedback: Option<cad_edit::PreviewError>,
}

struct Parameter {
    parameter: CadParameter,
    shared: bool,
}

impl Parameter {
    fn choice_label(&self, component_only: bool) -> String {
        if self.shared && !component_only {
            return format!("{} · Component", self.parameter.name);
        }
        self.parameter.name.clone()
    }
}

impl Task {
    pub(super) fn new(cad: &CadGeometry, component: &[CadParameter]) -> Self {
        Self::with_parameters(Some(cad), component)
    }

    fn with_parameters(cad: Option<&CadGeometry>, component: &[CadParameter]) -> Self {
        let local = cad.map_or(&[][..], |cad| cad.parameters.as_slice());
        let parameters = local
            .iter()
            .map(|value| Parameter {
                parameter: value.clone(),
                shared: false,
            })
            .chain(component.iter().map(|value| Parameter {
                parameter: value.clone(),
                shared: true,
            }))
            .collect();
        let mut task = Self {
            parameters,
            component_only: cad.is_none(),
            can_add: if cad.is_none() {
                component.len() < Assembly::MAX_CAD_PARAMETERS
            } else {
                local.len() < CadGeometry::MAX_PARAMETERS
            },
            selected: 0,
            name: String::new(),
            expression: String::new(),
            preview: cad_edit::Preview::default(),
            feedback: None,
        };
        task.select(0);
        task
    }

    fn select(&mut self, index: usize) {
        self.selected = index;
        let previous = self.parameters.get(index);
        self.name = previous.map_or(String::new(), |entry| entry.parameter.name.clone());
        self.expression = previous.map_or(String::new(), |entry| {
            entry.parameter.value.expression().into()
        });
        self.preview.reset();
        self.feedback = None;
    }

    pub(super) fn has_changes(&self) -> bool {
        self.preview.building()
            || self.feedback.is_some()
            || match self.parameters.get(self.selected) {
                Some(entry) => self.expression != entry.parameter.value.expression(),
                None => !self.name.is_empty() || !self.expression.is_empty(),
            }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        editor: &Editor,
        owner: &Path,
        solid: &ObjectId,
        source_current: bool,
    ) -> bool {
        ui.heading(TITLE);
        self.show_fields(ui, source_current);
        let dismiss = if self.has_changes() { "Cancel" } else { "Back" };
        self.actions(ui, editor, owner, Some(solid), source_current, dismiss)
    }

    fn show_fields(&mut self, ui: &mut egui::Ui, source_current: bool) {
        ui.add_enabled_ui(source_current, |ui| {
            let mut selected = self.selected;
            let new = if self.component_only {
                "New Parameter…"
            } else {
                "New Solid Parameter…"
            };
            let shown = self.parameters.get(selected).map_or_else(
                || new.to_owned(),
                |parameter| parameter.choice_label(self.component_only),
            );
            if !self.parameters.is_empty() || !self.component_only {
                widgets::form::stacked_choice(ui, "cad-parameter", "Parameter", &shown, |ui| {
                    for (index, parameter) in self.parameters.iter().enumerate() {
                        widgets::form::menu_choice(
                            ui,
                            &mut selected,
                            index,
                            &parameter.choice_label(self.component_only),
                        );
                    }
                    if self.can_add {
                        widgets::form::menu_choice(ui, &mut selected, self.parameters.len(), new);
                    }
                });
            }
            if selected != self.selected {
                self.select(selected);
            }
            if let Some(entry) = self.parameters.get(self.selected) {
                ui.label(format!(
                    "Current value {}",
                    display_length(ui.ctx(), entry.parameter.value.metres())
                ));
                if entry.shared && !self.component_only {
                    ui.label("Shared Component parameter. Applying can rebuild other Solids.");
                }
            } else if widgets::text_field::labeled(ui, "Name", &mut self.name).changed() {
                self.feedback = None;
            }
            if widgets::text_field::labeled(ui, "Length expression", &mut self.expression)
                .on_hover_text("Enter a length with units or reference another parameter.")
                .changed()
            {
                self.feedback = None;
            }
            if self.component_only
                && self.has_changes()
                && let Ok(value) = CadParameter::preview_component_edit(
                    self.parameters.iter().map(|entry| &entry.parameter),
                    self.name.trim(),
                    self.expression.trim(),
                )
            {
                ui.weak(format!(
                    "Value {}",
                    display_length(ui.ctx(), value.metres())
                ));
            }
        });
        self.preview.progress(ui);
        if !source_current {
            ui.colored_label(
                theme::WARNING.color(),
                "Source changed. Reopen CAD Parameters to edit the current values.",
            );
        }
        if let Some(error) = &self.feedback {
            ui.colored_label(theme::ERROR.color(), error.message());
        }
    }

    fn actions(
        &mut self,
        ui: &mut egui::Ui,
        editor: &Editor,
        owner: &Path,
        solid: Option<&ObjectId>,
        source_current: bool,
        dismiss: &str,
    ) -> bool {
        let changed = self.parameters.get(self.selected).is_none_or(|entry| {
            self.expression.trim() != entry.parameter.value.expression().trim()
        });
        let accept = if self.component_only && self.selected == self.parameters.len() {
            "Add Parameter"
        } else {
            "Apply"
        };
        let candidate = (source_current
            && changed
            && !self.name.trim().is_empty()
            && !self.expression.trim().is_empty())
        .then(|| {
            (
                self.name.trim().to_owned(),
                self.expression.trim().to_owned(),
            )
        });
        let edit = candidate.as_ref().map(|_| self.edit(solid));
        self.preview.update(ui, candidate, &mut self.feedback, |_| {
            let edit = edit.expect("a scheduled parameter change has an edit")?;
            match (&edit, solid) {
                (Edit::SetCadParameter { .. }, Some(solid)) => {
                    cad_edit::prepare_solid(editor, owner, solid, None, vec![edit])
                }
                _ => cad_edit::prepare_for_definition(editor, owner, vec![edit]),
            }
        });
        let enabled = self.preview.ready();
        let (submit, close) = if self.component_only {
            let actions = cad_task::actions_with_dismiss(ui, accept, enabled, dismiss);
            (actions.accept, actions.cancel)
        } else {
            let actions = widgets::dialog::Footer {
                accept,
                enabled,
                dismiss,
                remove: None,
            }
            .show(ui);
            (actions.accept, actions.dismiss)
        };
        if submit {
            self.preview.apply();
        }
        close
    }

    fn edit(&self, solid: Option<&ObjectId>) -> Result<Edit, String> {
        let name = self.name.trim();
        if self.selected == self.parameters.len()
            && self
                .parameters
                .iter()
                .any(|entry| entry.parameter.name == name)
        {
            return Err(format!("A parameter named {name} already exists."));
        }
        let name = name.into();
        let expression = self.expression.trim().into();
        if let Some(solid) = solid.filter(|_| {
            self.parameters
                .get(self.selected)
                .is_none_or(|parameter| !parameter.shared)
        }) {
            Ok(Edit::SetCadParameter {
                solid: solid.clone(),
                name,
                expression,
            })
        } else {
            Ok(Edit::SetComponentCadParameter { name, expression })
        }
    }

    pub(super) fn poll(
        &mut self,
        editor: &mut Editor,
        owner: &Path,
        revision: SourceDigest,
    ) -> bool {
        match self.preview.poll(editor, owner, revision) {
            Ok(applied) => applied,
            Err(error) => {
                self.feedback = Some(error);
                false
            }
        }
    }

    pub(super) fn prepared(&self) -> Option<&cad_edit::Prepared> {
        self.preview.prepared()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn component_properties_open_shared_parameters_before_the_first_solid() {
        use crate::ui_qualification::{click, context, frame};
        use std::time::{Duration, Instant};

        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://gxc5zxjpczzq5pqaaaaaaaaaam" name="Plate"/>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        let ctx = context();
        click(&ctx, &mut editor, "Component properties");
        click(&ctx, &mut editor, TITLE);
        let before = editor.document().unwrap().digest();
        assert!(super::super::feature_task_active(&editor));
        assert!(!editor.has_unapplied_editor_draft());

        fn fields(editor: &mut Editor) -> &mut Task {
            &mut editor
                .construction
                .component_parameters
                .as_mut()
                .unwrap()
                .fields
        }
        let wait_for = |editor: &mut Editor, condition: fn(&Task) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(3);
            while !condition(fields(editor)) {
                assert!(Instant::now() < deadline, "Parameter draft did not resolve");
                frame(&ctx, editor, vec![]);
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        let task = fields(&mut editor);
        task.name = "width".into();
        task.expression = "unknown_parameter".into();
        wait_for(&mut editor, |task| task.feedback.is_some());
        assert_eq!(editor.document().unwrap().digest(), before);

        let add = |editor: &mut Editor, name: &str, expression: &str, value: f64| {
            let task = fields(editor);
            task.select(task.parameters.len());
            task.name = name.to_owned();
            task.expression = expression.to_owned();
            let original = editor.document().unwrap().digest();
            wait_for(editor, |task| task.preview.ready());
            assert_eq!(editor.document().unwrap().digest(), original);
            click(&ctx, editor, "Add Parameter");
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                frame(&ctx, editor, vec![]);
                let task = fields(editor);
                assert!(task.feedback.is_none());
                if let Some(selected) = task.parameters.get(task.selected) {
                    assert_eq!(selected.parameter.name, name);
                    assert!((selected.parameter.value.metres() - value).abs() < 1e-12);
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "Component parameter was not applied"
                );
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        add(&mut editor, "width", "60 mm", 0.06);
        add(&mut editor, "hole_x", "width / 2 - 8 mm", 0.022);
        add(&mut editor, "inset", "9 mm", 0.009);
        fields(&mut editor).select(1);
        fields(&mut editor).expression = "width / 2 - inset".into();
        let controls = frame(&ctx, &mut editor, vec![]);
        assert!(
            controls.contains_key(&format!("Value {}", display_length(&ctx, 0.021))),
            "{controls:?}"
        );
        wait_for(&mut editor, |task| task.preview.ready());
        click(&ctx, &mut editor, "Apply");
        frame(&ctx, &mut editor, vec![]);
        assert_eq!(
            fields(&mut editor).parameters[1]
                .parameter
                .value
                .expression(),
            "width / 2 - inset"
        );
        let applied = editor.document().unwrap().digest();
        fields(&mut editor).expression = "20 mm".into();
        click(&ctx, &mut editor, "Cancel");
        assert!(!super::super::feature_task_active(&editor));
        assert_eq!(editor.document().unwrap().digest(), applied);
    }

    #[test]
    #[ignore = "requires the Open Cascade worker"]
    fn shared_parameter_previews_each_affected_solid_before_applying() {
        use crate::ui_qualification::{click, context, frame};
        use crate::viewport::{ProjectedBody, ProjectionCache, project};
        use bevy::prelude::{App, Assets, Image, Mesh, StandardMaterial, Update};
        use std::time::{Duration, Instant};

        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("component.xml");
        let xml = r#"<component schema="1" uid="uid://gxc5zxjpczzq5pqaaaaaaaaaam" name="Plate pair">
  <cad_parameter name="thickness" value="8 mm"/>
  <sketch id="outlines" plane="xy">
    <profile id="left"><rectangle x="-45 mm" width="60 mm" height="40 mm"/></profile>
    <profile id="right"><rectangle x="45 mm" width="60 mm" height="40 mm"/></profile>
  </sketch>
  <solid id="left" geometry="cad"><cad><extrude id="stock" sketch="outlines" profile="left" depth="thickness"/></cad></solid>
  <solid id="right" geometry="cad"><cad><extrude id="stock" sketch="outlines" profile="right" depth="thickness"/></cad></solid>
  <primary body="left"/>
</component>"#;
        std::fs::write(&source, xml).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(&source).unwrap());
        let before = editor.document().unwrap().digest();
        let ctx = context();
        let change = |editor: &mut Editor, expression: &str, metres: f64| {
            editor
                .construction
                .component_parameters
                .as_mut()
                .unwrap()
                .fields
                .expression = expression.into();
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                let labels = frame(&ctx, editor, vec![]);
                let previews: Vec<_> =
                    crate::construction::cad_dimension_previews(editor).collect();
                if previews.len() == 2
                    && previews.iter().all(|draft| {
                        let (lo, hi) = draft.geometry.asset.bounds;
                        let smallest = (0..3)
                            .map(|axis| hi[axis] - lo[axis])
                            .fold(f64::INFINITY, f64::min);
                        (smallest - metres).abs() < 1e-6
                    })
                {
                    break;
                }
                assert!(Instant::now() < deadline, "{labels:?}");
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(editor.document().unwrap().digest(), before);
        };
        click(&ctx, &mut editor, "Component properties");
        click(&ctx, &mut editor, TITLE);
        change(&mut editor, "12 mm", 0.012);
        change(&mut editor, "15 mm", 0.015);
        let (ready, errors) = crate::assets::prepare(
            crate::assets::requests(editor.resolved.as_ref().unwrap()),
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(ready.len(), 2);
        editor.assets.ready = ready;
        let mut renderer = App::new();
        renderer
            .insert_resource(editor)
            .init_resource::<ProjectionCache>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .init_resource::<Assets<Image>>()
            .add_systems(Update, project);
        renderer.update();
        let world = renderer.world_mut();
        assert_eq!(world.query::<&ProjectedBody>().iter(world).count(), 0);
        let mut editor = world.remove_resource::<Editor>().unwrap();
        click(&ctx, &mut editor, "Cancel");
        assert!(
            crate::construction::cad_dimension_previews(&editor)
                .next()
                .is_none()
        );
        assert_eq!(editor.document().unwrap().digest(), before);
        click(&ctx, &mut editor, "Component properties");
        click(&ctx, &mut editor, TITLE);
        change(&mut editor, "15 mm", 0.015);
        click(&ctx, &mut editor, "Apply");
        frame(&ctx, &mut editor, vec![]);
        assert_ne!(editor.document().unwrap().digest(), before);
        assert!(
            crate::construction::cad_dimension_previews(&editor)
                .next()
                .is_none()
        );
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        assert_eq!(editor.document().unwrap().digest(), before);
    }

    #[test]
    fn browsing_cad_parameters_stays_clean_but_unapplied_text_protects_quit() {
        use crate::{
            app::Intent,
            documents::DocumentSession,
            source::Definition,
            ui_qualification::{click, context, frame},
        };

        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("component.xml");
        let xml = r#"<component schema="1" uid="uid://gxc5zxjpczzq5pqaaaaaaaaaam" name="Bracket">
  <cad_parameter name="stock_width" value="60 mm"/>
  <sketch id="outline" label="Outline" plane="xy">
    <profile id="main"><rectangle width="stock_width" height="40 mm"/></profile>
  </sketch>
  <solid id="plate" geometry="cad" collider="convex">
    <cad>
      <parameter name="thickness" value="8 mm"/>
      <extrude id="stock" sketch="outline" profile="main" depth="thickness"/>
    </cad>
  </solid>
  <primary body="plate"/>
</component>"#;
        std::fs::write(&source, xml).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(source.clone()).unwrap());
        let document = editor.document().unwrap();
        let Definition::Assembly(component) = document.definition() else {
            panic!("expected an integrated Component");
        };
        let solid_id = component.solids[0].id.clone();
        super::super::open_solid(&mut editor, component.solids[0].clone());
        let ctx = context();
        click(&ctx, &mut editor, "Edit CAD Parameters…");
        fn task(editor: &mut Editor) -> &mut Task {
            let form = editor.construction.solid.as_mut().unwrap();
            let Some(super::super::CadPanel::Parameters(task)) = form.cad_panel.as_mut() else {
                panic!("expected the CAD parameter panel");
            };
            task
        }
        task(&mut editor).select(1);
        let labels = frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("CAD Parameters"));
        assert!(
            labels.contains_key("Shared Component parameter. Applying can rebuild other Solids.")
        );
        assert!(
            matches!(task(&mut editor).edit(Some(&solid_id)), Ok(Edit::SetComponentCadParameter { name, expression })
            if name == "stock_width" && expression == "60 mm")
        );
        task(&mut editor).select(0);
        assert!(
            matches!(task(&mut editor).edit(Some(&solid_id)), Ok(Edit::SetCadParameter { name, expression, .. })
            if name == "thickness" && expression == "8 mm")
        );
        task(&mut editor).select(1);
        assert!(!labels.contains_key("Unsaved changes"));
        assert!(!editor.title().contains("Draft edits"));
        assert!(editor.edit_in_progress());

        task(&mut editor).expression = "stock_width +".into();
        let labels = frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("Draft edits"));
        assert!(!labels.contains_key("Unsaved changes"));
        editor.request(Intent::Quit);
        assert!(matches!(editor.pending, Some(Intent::Quit)));
        assert!(frame(&ctx, &mut editor, vec![]).contains_key("Unapplied edits"));
        assert_eq!(task(&mut editor).expression, "stock_width +");
        editor.pending = None;

        {
            let task = task(&mut editor);
            task.select(task.parameters.len());
            task.name = "blank".into();
        }
        assert!(
            editor.has_unapplied_editor_draft(),
            "an incomplete new parameter is a draft",
        );
        editor.request(Intent::Quit);
        assert!(matches!(editor.pending, Some(Intent::Quit)));
        editor.pending = None;

        task(&mut editor).select(1);
        editor.request(Intent::Quit);
        assert!(editor.pending.is_none());
        assert!(editor.quit);
        assert_eq!(std::fs::read_to_string(source).unwrap(), xml);
    }

    #[test]
    fn parameter_values_keep_precision_in_the_document_length_unit() {
        let ctx = egui::Context::default();
        assert_eq!(display_length(&ctx, 0.008), "0.008 m");
        assert_eq!(display_length(&ctx, 1.25e-13), "1.25e-13 m");
        ctx.data_mut(|data| {
            data.insert_temp(egui::Id::new("display-length-unit"), String::from("mm"))
        });
        assert_eq!(display_length(&ctx, 0.008), "8 mm");
        assert_eq!(display_length(&ctx, 0.00775), "7.75 mm");
        assert_eq!(display_length(&ctx, 1.234e-8), "0.00001234 mm");
        assert_eq!(display_length(&ctx, 8.5e-13), "8.5e-10 mm");
    }
}
