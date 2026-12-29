//! Assign one physical material to a local Solid by picking or dropping in the viewport.
use super::{clear_preview, egui, tool_panel, widgets};
use crate::{
    app::Editor,
    source::{Definition, Edit, Solid, SourceDocument},
    ui::material::{Draft, SolidMaterialChoice, SolidMaterialOption},
};
use phoxal::model::identity::{ObjectId, SourceDigest};
use std::path::PathBuf;

pub(crate) const TITLE: &str = "Physical Material";

pub(super) struct Task {
    source: PathBuf,
    revision: SourceDigest,
    materials: Draft,
    solid: Option<ObjectId>,
    choice: Option<SolidMaterialOption>,
    drag: Option<MaterialDrag>,
    search: String,
    local: bool,
    preview: Option<Preview>,
    error: Option<String>,
}

#[derive(PartialEq, Eq)]
struct Assignment {
    solid: ObjectId,
    material: SolidMaterialChoice,
}

struct Preview {
    assignment: Assignment,
    edits: Result<Vec<Edit>, String>,
}

struct MaterialDrag {
    origin: egui::Pos2,
    option: SolidMaterialOption,
}

fn primary_event(input: &egui::InputState, pressed: bool) -> Option<egui::Pos2> {
    input.events.iter().rev().find_map(|event| match event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: event_pressed,
            ..
        } if *event_pressed == pressed => Some(*pos),
        _ => None,
    })
}

fn solids(document: &crate::source::SourceDocument) -> &[Solid] {
    match document.definition() {
        Definition::Assembly(component) => &component.solids,
        _ => &[],
    }
}

pub(crate) fn available(editor: &Editor) -> bool {
    editor.editable() && !editor.edit_in_progress() && has_solids(editor)
}

pub(crate) fn has_solids(editor: &Editor) -> bool {
    editor
        .document()
        .is_some_and(|doc| !solids(&doc).is_empty())
}

pub(crate) fn begin(editor: &mut Editor) {
    if !available(editor) {
        return;
    }
    let (Some(source), Some(document)) = (editor.active.clone(), editor.document()) else {
        return;
    };
    let solid = editor
        .selected()
        .filter(|&id| solids(&document).iter().any(|solid| &solid.id == id))
        .cloned();
    super::cancel(editor);
    editor.construction.material_assignment = Some(Task {
        source,
        revision: document.digest(),
        materials: Draft::new(&document),
        solid,
        choice: None,
        drag: None,
        search: String::new(),
        local: false,
        preview: None,
        error: None,
    });
}

impl Task {
    fn current(&self, editor: &Editor) -> bool {
        editor.editable()
            && editor.active.as_ref() == Some(&self.source)
            && editor
                .document()
                .is_some_and(|doc| doc.digest() == self.revision)
    }

    fn edits(document: &SourceDocument, assignment: &Assignment) -> Result<Vec<Edit>, String> {
        let mut solid = solids(document)
            .iter()
            .find(|solid| solid.id == assignment.solid)
            .ok_or("Choose a Solid in this Component.")?
            .clone();
        let original = solid.physical.clone();
        let mut materials = Draft::new(document);
        materials.assign_solid(&mut solid, &assignment.material)?;
        if solid.physical == original && !materials.changed() {
            return Ok(Vec::new());
        }
        let mut edits = materials.edits();
        edits.push(Edit::ReplaceSolid(solid));
        Ok(edits)
    }

    fn update_preview(&mut self, editor: &mut Editor) {
        let assignment = if self.current(editor) {
            self.solid
                .as_ref()
                .zip(self.choice.as_ref())
                .map(|(solid, option)| Assignment {
                    solid: solid.clone(),
                    material: option.choice.clone(),
                })
        } else {
            None
        };
        if self.preview.as_ref().map(|preview| &preview.assignment) == assignment.as_ref() {
            return;
        }
        clear_preview(editor);
        self.error = None;
        self.preview = assignment
            .zip(editor.document())
            .map(|(assignment, document)| {
                let edits = Self::edits(&document, &assignment);
                if let Ok(edits) = &edits
                    && !edits.is_empty()
                {
                    editor.construction.graph =
                        crate::mechanism_edit::preview_graph(editor, edits).ok();
                    editor.revision = editor.revision.wrapping_add(1);
                }
                Preview { assignment, edits }
            });
    }

    pub(super) fn has_changes(&self) -> bool {
        self.preview
            .as_ref()
            .is_some_and(|preview| preview.edits.as_ref().is_ok_and(|edits| !edits.is_empty()))
    }

    fn apply(&self, editor: &mut Editor) -> Result<(), String> {
        if !self.current(editor) {
            return Err(
                "The Component changed. Reopen Physical Material to use its current Solids.".into(),
            );
        }
        let preview = self
            .preview
            .as_ref()
            .ok_or("Choose a Solid and a material.")?;
        let edits = preview.edits.as_ref().map_err(Clone::clone)?;
        if !edits.is_empty() {
            if let Some(warning) = editor.apply_to_checked(&self.source, edits, |_| Ok(()))? {
                editor.fail(warning);
            }
            crate::workbench::object_editor::select_for_task(
                editor,
                preview.assignment.solid.clone(),
            );
        }
        Ok(())
    }

    fn commit(mut self, editor: &mut Editor) -> Option<Self> {
        self.update_preview(editor);
        match self.apply(editor) {
            Ok(()) => {
                clear_preview(editor);
                None
            }
            Err(error) => {
                self.error = Some(error);
                Some(self)
            }
        }
    }

    pub(super) fn show(mut self, root: &mut egui::Ui, editor: &mut Editor) -> Option<Self> {
        let Some(document) = editor.document() else {
            clear_preview(editor);
            return None;
        };
        let current = self.current(editor);
        let actions = tool_panel::panel(root, TITLE, tool_panel::Context::Pick, TITLE, |ui| {
            tool_panel::body(ui, |ui| {
                ui.add_enabled_ui(current, |ui| {
                    let name = self.solid.as_ref().map(|id| document.object_name(id));
                    widgets::form::choice(
                        ui,
                        "physical-material-solid",
                        "Solid",
                        name.as_deref().unwrap_or("Choose a Solid"),
                        |ui| {
                            ui.selectable_value(&mut self.solid, None, "Choose a Solid");
                            for solid in solids(&document) {
                                ui.selectable_value(
                                    &mut self.solid,
                                    Some(solid.id.clone()),
                                    document.object_name(&solid.id),
                                );
                            }
                        },
                    );
                    ui.weak("Drag a material onto a Solid, or select both and apply.");
                    self.options(ui);
                });
                self.update_preview(editor);
                if !current {
                    ui.weak("The Component changed. Reopen Physical Material.");
                } else if let Some(error) = self
                    .error
                    .as_ref()
                    .or_else(|| self.preview.as_ref()?.edits.as_ref().err())
                {
                    ui.colored_label(crate::ui::theme::ERROR.color(), error);
                }
            });
            tool_panel::actions(
                ui,
                "Apply Material",
                current
                    && self
                        .preview
                        .as_ref()
                        .is_some_and(|preview| preview.edits.is_ok()),
            )
        });
        if actions.cancel
            || root.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            clear_preview(editor);
            None
        } else if actions.accept {
            self.commit(editor)
        } else {
            Some(self)
        }
    }

    fn options(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.local, false, "Library presets");
            ui.selectable_value(&mut self.local, true, "In this Component");
        });
        let search = widgets::text_field::search(
            ui,
            &mut self.search,
            "Search physical materials",
            "Search materials…",
        );
        let (local, library) = self.materials.solid_options();
        let options = if self.local {
            local
        } else {
            match library {
                Ok(options) => options,
                Err(error) => {
                    ui.weak(error);
                    return;
                }
            }
        };
        let query = self.search.to_lowercase();
        let matches = |option: &SolidMaterialOption| {
            let name = option.name.to_lowercase();
            query.split_whitespace().all(|term| name.contains(term))
        };
        let matching: Vec<_> = options.into_iter().filter(matches).collect();
        if let Some(selected) = &self.choice
            && !matching
                .iter()
                .any(|option| option.choice == selected.choice)
        {
            widgets::inspector::readout(ui, "Selected material", &selected.name, "");
        }
        if matching.is_empty() {
            ui.weak("No matching materials");
            return;
        }
        let mut list = egui::ScrollArea::vertical()
            .id_salt(self.local)
            .auto_shrink([false, true])
            .scroll_source(
                egui::scroll_area::ScrollSource::SCROLL_BAR
                    | egui::scroll_area::ScrollSource::MOUSE_WHEEL,
            )
            .max_height(162.);
        if search.changed() {
            list = list.vertical_scroll_offset(0.);
        }
        list.show(ui, |ui| {
            for option in matching {
                self.option(ui, option);
            }
        });
    }

    fn option(&mut self, ui: &mut egui::Ui, option: SolidMaterialOption) {
        let selected = self
            .choice
            .as_ref()
            .is_some_and(|choice| choice.choice == option.choice);
        let swatch = egui::Id::new("material-swatch");
        let response = ui
            .add_enabled_ui(option.available, |ui| {
                egui::Button::selectable(
                    selected,
                    (
                        egui::Atom::custom(swatch, egui::Vec2::splat(12.)),
                        option.name.as_str(),
                        egui::Atom::grow(),
                    ),
                )
                .truncate()
                .min_size(egui::vec2(
                    ui.available_width(),
                    ui.spacing().interact_size.y,
                ))
                .sense(egui::Sense::click_and_drag())
                .atom_ui(ui)
            })
            .inner;
        if let (Some(color), Some(rect)) = (option.color, response.rect(swatch)) {
            let [r, g, b] = color.map(|channel| (channel * 255.).round() as u8);
            ui.painter()
                .rect_filled(rect, 2., egui::Color32::from_rgb(r, g, b));
        }
        let row = response.response;
        crate::ui::theme::focus(ui, &row);
        if row.enabled()
            && let Some(origin) = ui.input(|input| primary_event(input, true))
            && row.interact_rect.contains(origin)
            && ui.ctx().layer_id_at(origin) == Some(row.layer_id)
        {
            self.drag = Some(MaterialDrag {
                origin,
                option: option.clone(),
            });
        }
        if row.clicked() {
            self.choice = Some(option);
            self.error = None;
        }
    }
}

pub(super) fn canvas(editor: &mut Editor, response: &egui::Response, allowed: bool) -> bool {
    let Some(mut task) = editor.construction.material_assignment.take() else {
        return false;
    };
    editor.viewport_hover = None;
    let (release, primary_down) = response
        .ctx
        .input(|input| (primary_event(input, false), input.pointer.primary_down()));
    let pointer = release.or_else(|| response.ctx.pointer_latest_pos());
    // The press, move and release can arrive in one native input batch.
    // Retain the press target until the release is hit-tested on the canvas.
    let dragging = task
        .drag
        .as_ref()
        .is_some_and(|drag| pointer.is_some_and(|pointer| pointer.distance(drag.origin) >= 5.));
    if allowed && task.current(editor) && !response.ctx.input(|input| input.modifiers.alt) {
        let clicked = response.clicked_by(egui::PointerButton::Primary);
        if dragging || clicked {
            let pointer = pointer.filter(|pos| editor.canvas.contains(*pos));
            let hit = pointer
                .and_then(|pos| crate::viewport::surface(editor, pos))
                .filter(|hit| hit.body.scope == editor.occurrence);
            if dragging {
                editor.viewport_hover = pointer.filter(|_| hit.is_some());
                response.ctx.set_cursor_icon(if hit.is_some() {
                    egui::CursorIcon::Copy
                } else {
                    egui::CursorIcon::NotAllowed
                });
                if release.is_some()
                    && let Some(hit) = hit
                    && let Some(drag) = task.drag.take()
                {
                    task.solid = Some(hit.body.object);
                    task.choice = Some(drag.option);
                    editor.construction.material_assignment = task.commit(editor);
                    return true;
                }
            } else if let Some(hit) = hit {
                task.solid = Some(hit.body.object);
                task.error = None;
                task.update_preview(editor);
            }
        }
    }
    if release.is_some() || !primary_down {
        task.drag = None;
    }
    editor.construction.material_assignment = Some(task);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{documents::DocumentSession, source::MaterialRef, ui_qualification as ui};

    #[test]
    fn material_selection_previews_without_editing_and_drop_applies_to_the_target() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(
            &path,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Material test">
<physical_material id="aluminum" name="Aluminum 6061" density="2700" appearance_color="0.72 0.73 0.75"/>
<solid id="near" geometry="box" position="0 -0.035 0" size="0.018 0.018 0.018"/>
<solid id="far" geometry="box" position="0 0.035 0" size="0.018 0.018 0.018"/>
<primary body="near"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(DocumentSession::open(path).unwrap());
        let ctx = ui::context();
        editor.select(ObjectId::new("near").unwrap());
        crate::viewport::fit_all(&mut editor);
        begin(&mut editor);
        ui::click(&ctx, &mut editor, "In this Component");
        ui::frame(&ctx, &mut editor, vec![]);
        let body = crate::viewport::bodies(&editor)
            .into_iter()
            .find(|body| body.address.object.as_str() == "far")
            .unwrap();
        let target = crate::viewport::projected_bounds(&editor, &body)
            .unwrap()
            .center();
        assert_eq!(
            crate::viewport::surface(&editor, target)
                .unwrap()
                .id
                .as_str(),
            "far"
        );
        let empty = egui::pos2(editor.canvas.center().x, editor.canvas.top() + 50.);
        assert!(crate::viewport::surface(&editor, empty).is_none());
        let original = editor.document().unwrap().digest();
        let color = |editor: &Editor, id: &str| {
            crate::viewport::bodies(editor)
                .into_iter()
                .find(|body| body.address.object.as_str() == id)
                .unwrap()
                .color
        };
        let unassigned = color(&editor, "near");
        let alloy = [0.72, 0.73, 0.75, 1.];
        ui::click(&ctx, &mut editor, "Aluminum 6061");
        assert_eq!(color(&editor, "near"), alloy);
        assert_eq!(color(&editor, "far"), unassigned);
        assert!(super::super::has_unapplied_changes(&editor));
        for pressed in [true, false] {
            ui::frame(
                &ctx,
                &mut editor,
                vec![
                    egui::Event::PointerMoved(target),
                    egui::Event::PointerButton {
                        pos: target,
                        pressed,
                        button: egui::PointerButton::Primary,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(color(&editor, "near"), unassigned);
        assert_eq!(color(&editor, "far"), alloy);
        assert_eq!(editor.document().unwrap().digest(), original);
        assert!(!editor.session.as_ref().unwrap().has_undo());
        ui::click(&ctx, &mut editor, "Cancel");
        assert_eq!(color(&editor, "far"), unassigned);
        assert_eq!(editor.document().unwrap().digest(), original);
        assert!(!super::super::has_unapplied_changes(&editor));

        begin(&mut editor);
        ui::click(&ctx, &mut editor, "In this Component");
        let row = ui::frame(&ctx, &mut editor, vec![])["Aluminum 6061"];
        let drag = |editor: &mut Editor, target, batched| {
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: egui::Modifiers::NONE,
            };
            ui::frame(&ctx, editor, vec![egui::Event::PointerMoved(row)]);
            if batched {
                ui::frame(
                    &ctx,
                    editor,
                    vec![
                        button(row, true),
                        egui::Event::PointerMoved(target),
                        button(target, false),
                    ],
                );
            } else {
                ui::frame(&ctx, editor, vec![button(row, true)]);
                ui::frame(&ctx, editor, vec![egui::Event::PointerMoved(target)]);
                assert!(
                    editor
                        .construction
                        .material_assignment
                        .as_ref()
                        .unwrap()
                        .drag
                        .is_some()
                );
                ui::frame(&ctx, editor, vec![button(target, false)]);
            }
            ui::frame(&ctx, editor, vec![]);
        };
        drag(&mut editor, empty, false);
        assert_eq!(editor.document().unwrap().digest(), original);
        assert!(editor.construction.material_assignment.is_some());
        drag(&mut editor, target, true);
        assert!(editor.construction.material_assignment.is_none());
        assert!(super::super::editing(&editor).is_none());
        let document = editor.document().unwrap();
        assert_eq!(solids(&document)[0].physical, MaterialRef::Default);
        assert_eq!(
            solids(&document)[1].physical,
            MaterialRef::Local(ObjectId::new("aluminum").unwrap())
        );
    }
}
