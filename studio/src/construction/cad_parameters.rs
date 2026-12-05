//! Edit Solid-local and shared Component CAD length parameters.

use crate::ui::quantity::display_length;
use std::path::{Path, PathBuf};

use phoxal::model::identity::{InstanceId, ObjectId, SourceDigest};

use super::{Editor, cad_edit, egui, theme, widgets};
use crate::source::{Assembly, CadGeometry, CadParameter, Definition, Edit, Geometry};

pub(super) struct EditorTask {
    owner: PathBuf,
    scope: Vec<InstanceId>,
    revision: SourceDigest,
    solid: Option<ObjectId>,
    title: String,
    task: Task,
}

pub(super) fn begin(editor: &mut Editor, solid: Option<&ObjectId>) {
    let Some((owner, document)) = editor.active.clone().zip(editor.document()) else {
        return;
    };
    let Definition::Assembly(component) = document.definition() else {
        return;
    };
    if !editor.editable() || editor.edit_in_progress() {
        return;
    }
    let cad = solid.and_then(|id| {
        component
            .solids
            .iter()
            .find_map(|solid| match &solid.geometry {
                Geometry::Cad(cad) if &solid.id == id => Some(cad.as_ref()),
                _ => None,
            })
    });
    if solid.is_some() && cad.is_none() {
        return;
    }
    editor.construction.parameters = Some(EditorTask {
        owner,
        scope: editor.occurrence.clone(),
        revision: document.digest(),
        solid: solid.cloned(),
        title: solid.map_or_else(
            || document.header().name.clone(),
            |id| document.object_name(id),
        ),
        task: Task::new(cad, &component.cad_parameters),
    });
}

pub(super) fn has_changes(editor: &Editor) -> bool {
    editor
        .construction
        .parameters
        .as_ref()
        .is_some_and(|form| form.task.has_changes())
}

pub(super) fn show(ctx: &egui::Context, editor: &mut Editor) {
    let Some(mut form) = editor.construction.parameters.take() else {
        return;
    };
    if editor.active.as_ref() != Some(&form.owner) || editor.occurrence != form.scope {
        return;
    }
    if form
        .task
        .review
        .poll_definition(editor, &form.owner, form.revision)
    {
        return;
    }
    let current = editor.editable()
        && editor
            .document()
            .is_some_and(|doc| doc.digest() == form.revision);
    let mut dismiss = false;
    let response =
        widgets::dialog::show(ctx, super::CAD_PARAMETERS_ROUTE, "CAD Parameters", |ui| {
            ui.heading("CAD Parameters");
            ui.weak(&form.title);
            dismiss = form
                .task
                .show(ui, editor, &form.owner, form.solid.as_ref(), current);
        });
    if !response.should_close() && !dismiss {
        editor.construction.parameters = Some(form);
    }
}

pub(super) struct Task {
    parameters: Vec<Parameter>,
    can_add: bool,
    shared_owner: bool,
    selected: usize,
    name: String,
    expression: String,
    review: cad_edit::Review,
}

struct Parameter {
    parameter: CadParameter,
    shared: bool,
}

impl Parameter {
    fn choice_label(&self) -> String {
        if self.shared {
            return format!("{} · Component", self.parameter.name);
        }
        self.parameter.name.clone()
    }
}

impl Task {
    fn new(cad: Option<&CadGeometry>, component: &[CadParameter]) -> Self {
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
            can_add: cad.map_or(component.len() < Assembly::MAX_CAD_PARAMETERS, |_| {
                local.len() < CadGeometry::MAX_PARAMETERS
            }),
            shared_owner: cad.is_none(),
            selected: 0,
            name: String::new(),
            expression: String::new(),
            review: cad_edit::Review::default(),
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
        self.review.error = None;
    }

    pub(super) fn has_changes(&self) -> bool {
        self.review.busy()
            || self.review.error.is_some()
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
        solid: Option<&ObjectId>,
        source_current: bool,
    ) -> bool {
        if self.review.busy() {
            self.review.progress(ui);
        } else {
            ui.add_enabled_ui(source_current, |ui| {
                let mut selected = self.selected;
                let add = if self.shared_owner {
                    "New Component Parameter…"
                } else {
                    "New Solid Parameter…"
                };
                let shown = self
                    .parameters
                    .get(selected)
                    .map_or_else(|| add.to_owned(), Parameter::choice_label);
                widgets::form::stacked_choice(ui, "cad-parameter", "Parameter", &shown, |ui| {
                    for (index, parameter) in self.parameters.iter().enumerate() {
                        widgets::form::menu_choice(
                            ui,
                            &mut selected,
                            index,
                            &parameter.choice_label(),
                        );
                    }
                    if self.can_add {
                        widgets::form::menu_choice(ui, &mut selected, self.parameters.len(), add);
                    }
                });
                if selected != self.selected {
                    self.select(selected);
                }
                if let Some(entry) = self.parameters.get(self.selected) {
                    ui.label(format!(
                        "Current value {}",
                        display_length(ui.ctx(), entry.parameter.value.metres())
                    ));
                    if entry.shared {
                        ui.label("Shared Component parameter. Applying can rebuild other Solids.");
                    }
                } else if widgets::text_field::labeled(ui, "Name", &mut self.name).changed() {
                    self.review.error = None;
                }
                if widgets::text_field::labeled(ui, "Length expression", &mut self.expression)
                    .changed()
                {
                    self.review.error = None;
                }
            });
        }
        if !source_current {
            ui.colored_label(
                theme::WARNING.color(),
                "Source changed. Reopen CAD Parameters to see the current values.",
            );
        }
        self.review.diagnostic(ui);
        let changed = self.parameters.get(self.selected).is_none_or(|entry| {
            self.expression.trim() != entry.parameter.value.expression().trim()
        });
        let actions = widgets::dialog::Footer {
            accept: if !self.review.busy() { "Apply" } else { "" },
            enabled: source_current
                && changed
                && !self.name.trim().is_empty()
                && !self.expression.trim().is_empty(),
            dismiss: if self.review.busy() { "Cancel" } else { "Back" },
            remove: None,
        }
        .show(ui);
        if actions.accept {
            match self.edit(solid) {
                Ok(edit) => self.review.start_for_definition(editor, owner, vec![edit]),
                Err(error) => self.review.error = Some(error.into()),
            }
        }
        actions.dismiss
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
        if self.shared_owner
            || self
                .parameters
                .get(self.selected)
                .is_some_and(|parameter| parameter.shared)
        {
            Ok(Edit::SetComponentCadParameter { name, expression })
        } else {
            Ok(Edit::SetCadParameter {
                solid: solid.ok_or("Choose a CAD Solid.")?.clone(),
                name,
                expression,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browsing_cad_parameters_stays_clean_but_unapplied_text_protects_quit() {
        use crate::{
            app::Intent,
            documents::DocumentSession,
            source::Definition,
            ui_qualification::{context, frame},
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
        let ctx = context();
        begin(&mut editor, Some(&solid_id));
        fn task(editor: &mut Editor) -> &mut Task {
            &mut editor.construction.parameters.as_mut().unwrap().task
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
