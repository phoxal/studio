use super::{theme, widgets};
use crate::app::Editor;
use crate::source::{
    Edit, MaterialDefinition, MaterialRef, ResolvedMaterial, Solid, SourceDocument,
};
use bevy_egui::egui;
use phoxal::model::identity::{ObjectId, SourceDigest};
use std::collections::BTreeMap;

pub(crate) struct Draft {
    editor_scope: egui::Id,
    definitions: BTreeMap<ObjectId, MaterialDefinition>,
    original: BTreeMap<ObjectId, MaterialDefinition>,
    presets: Result<Vec<MaterialDefinition>, String>,
    preset_search: String,
    editing: Option<ObjectId>,
    reveal_editor: bool,
    focus_preset_search: bool,
    assignment_edit: Option<AssignmentEdit>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Assignment {
    Solid,
    Region(String),
    Ground,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SolidMaterialChoice {
    Assignment(MaterialRef),
    Preset(ObjectId),
}

#[derive(Clone)]
pub(crate) struct SolidMaterialOption {
    pub choice: SolidMaterialChoice,
    pub name: String,
    pub color: Option<[f64; 3]>,
    pub available: bool,
}
impl Assignment {
    pub(crate) fn apply_to_solid(&self, solid: &mut Solid, material: MaterialRef) {
        match self {
            Self::Solid => solid.physical = material,
            Self::Region(name) => {
                solid
                    .regions
                    .iter_mut()
                    .find(|region| &region.material == name)
                    .expect("material region stays open")
                    .physical = material;
            }
            Self::Ground => unreachable!("Ground is not a Solid assignment"),
        }
    }
}

struct AssignmentEdit {
    target: Assignment,
    original: Option<MaterialDefinition>,
    numeric_valid: bool,
}

impl Draft {
    pub(crate) fn new(document: &SourceDocument) -> Self {
        Self {
            editor_scope: egui::Id::new(uuid::Uuid::new_v4()),
            definitions: document.materials().clone(),
            original: document.materials().clone(),
            presets: catalog(),
            preset_search: String::new(),
            editing: None,
            reveal_editor: false,
            focus_preset_search: false,
            assignment_edit: None,
        }
    }

    pub(crate) fn capture_solid(
        &self,
        solid: &Solid,
    ) -> Result<crate::mechanics::SolidMaterials, String> {
        crate::mechanics::SolidMaterials::capture(solid, &self.definitions)
    }

    pub(crate) fn resolve(&self, material: &MaterialRef) -> Option<ResolvedMaterial> {
        material.resolve(&self.definitions)
    }

    pub(crate) fn solid_options(
        &self,
    ) -> (
        Vec<SolidMaterialOption>,
        Result<Vec<SolidMaterialOption>, &str>,
    ) {
        let mut local = vec![SolidMaterialOption {
            choice: SolidMaterialChoice::Assignment(MaterialRef::Default),
            name: "Default".into(),
            color: None,
            available: true,
        }];
        local.extend(
            ordered(&self.definitions)
                .into_iter()
                .map(|material| SolidMaterialOption {
                    choice: SolidMaterialChoice::Assignment(MaterialRef::Local(
                        material.id.clone(),
                    )),
                    name: display_name(material, &self.definitions),
                    color: material.appearance_color,
                    available: true,
                }),
        );
        let library = self
            .presets
            .as_ref()
            .map_err(String::as_str)
            .map(|presets| {
                presets
                    .iter()
                    .map(|preset| SolidMaterialOption {
                        choice: SolidMaterialChoice::Preset(preset.id.clone()),
                        name: preset.name.clone(),
                        color: preset.appearance_color,
                        available: self.definitions.len() < 256
                            || self.reusable_preset(preset).is_some(),
                    })
                    .collect()
            });
        (local, library)
    }

    pub(crate) fn assign_solid(
        &mut self,
        solid: &mut Solid,
        choice: &SolidMaterialChoice,
    ) -> Result<(), String> {
        match choice {
            SolidMaterialChoice::Assignment(reference) => solid.physical = reference.clone(),
            SolidMaterialChoice::Preset(id) => {
                let preset = self
                    .presets
                    .as_ref()
                    .ok()
                    .and_then(|presets| presets.iter().find(|preset| &preset.id == id))
                    .ok_or("This material preset is unavailable.")?
                    .clone();
                if self.definitions.len() >= 256 && self.reusable_preset(&preset).is_none() {
                    return Err("This Component already has 256 materials.".into());
                }
                self.copy_preset(preset, &mut solid.physical);
            }
        }
        Ok(())
    }

    pub(crate) fn changed(&self) -> bool {
        self.definitions != self.original
    }

    pub(crate) fn valid(&self) -> bool {
        self.assignment_edit
            .as_ref()
            .is_none_or(|edit| edit.numeric_valid)
            && self.changed_definitions().all(|material| {
                name_error(material, &self.definitions).is_none() && material.properties.is_valid()
            })
    }

    #[cfg(test)]
    pub(crate) fn test_definition(&mut self, id: &ObjectId) -> &mut MaterialDefinition {
        self.definitions.get_mut(id).unwrap()
    }

    pub(crate) fn changed_definitions(&self) -> impl Iterator<Item = &MaterialDefinition> {
        self.definitions
            .values()
            .filter(|material| self.original.get(&material.id) != Some(*material))
    }

    pub(crate) fn edits(&self) -> Vec<Edit> {
        self.changed_definitions()
            .cloned()
            .map(Edit::SetMaterial)
            .collect()
    }

    pub(crate) fn name(&self, selection: &MaterialRef) -> String {
        match selection {
            MaterialRef::Default => "Default".into(),
            MaterialRef::Local(id) => self.definitions.get(id).map_or_else(
                || format!("Missing material ({id})"),
                |material| display_name(material, &self.definitions),
            ),
        }
    }

    pub(crate) fn assignment_name(
        &self,
        selection: &MaterialRef,
        inherited: Option<&MaterialRef>,
    ) -> String {
        match (selection, inherited) {
            (MaterialRef::Default, Some(parent)) => format!("Inherit · {}", self.name(parent)),
            _ => self.name(selection),
        }
    }

    pub(crate) fn pick(
        &mut self,
        ui: &mut egui::Ui,
        selection: &mut MaterialRef,
        target: Assignment,
        inherited: Option<&MaterialRef>,
        create_enabled: bool,
    ) {
        let current = self.assignment_name(selection, inherited);
        let default = self.assignment_name(&MaterialRef::Default, inherited);
        widgets::form::choice(ui, "physical-material", "Choose material", &current, |ui| {
            ui.selectable_value(selection, MaterialRef::Default, default);
            for material in ordered(&self.definitions) {
                let label = display_name(material, &self.definitions);
                ui.selectable_value(selection, MaterialRef::Local(material.id.clone()), label);
            }
        });
        let effective = match (&*selection, inherited) {
            (MaterialRef::Default, Some(parent)) => parent,
            (reference, _) => reference,
        };
        if let Some(material) = effective.resolve(&self.definitions) {
            if target == Assignment::Solid {
                widgets::dialog::disclosure(
                    ui,
                    "Material details",
                    egui::Id::new("solid-material-details"),
                    false,
                    |ui| readout(ui, &material, true),
                );
            } else {
                readout(ui, &material, target != Assignment::Ground);
            }
        }
        ui.horizontal_wrapped(|ui| {
            if let MaterialRef::Local(id) = selection
                && self.definitions.contains_key(id)
                && widgets::action(ui, "Edit material…", widgets::Action::Ordinary, true)
                    .on_hover_text("Edit this material for all of its local assignments.")
                    .clicked()
            {
                self.open_assignment(&target, selection, false);
                return;
            }
            let label = if matches!(selection, MaterialRef::Local(_)) {
                "Duplicate…"
            } else {
                "New material…"
            };
            if widgets::action(
                ui,
                label,
                widgets::Action::Ordinary,
                create_enabled && self.definitions.len() < 256,
            )
            .on_disabled_hover_text(
                "Apply or cancel the existing Solid changes before creating another material.",
            )
            .clicked()
            {
                let source = if *selection == MaterialRef::Default {
                    inherited.unwrap_or(selection)
                } else {
                    selection
                };
                self.open_assignment(&target, source, true);
                return;
            }
            if let Some(preset) = self.preset_picker(ui) {
                self.copy_preset(preset, selection);
            }
        });
    }

    pub(crate) fn showing_editor(&self) -> bool {
        self.assignment_edit.is_some()
    }

    pub(crate) fn open_assignment(
        &mut self,
        target: &Assignment,
        selection: &MaterialRef,
        create: bool,
    ) {
        let original = if create {
            self.create(selection);
            None
        } else if let MaterialRef::Local(id) = selection {
            let Some(original) = self.definitions.get(id).cloned() else {
                return;
            };
            self.editing = Some(id.clone());
            Some(original)
        } else {
            return;
        };
        self.reveal_editor = true;
        self.editor_scope = egui::Id::new(uuid::Uuid::new_v4());
        self.assignment_edit = Some(AssignmentEdit {
            target: target.clone(),
            original,
            numeric_valid: true,
        });
    }

    pub(crate) fn creating_assignment(&self) -> bool {
        self.assignment_edit
            .as_ref()
            .is_some_and(|edit| edit.original.is_none())
    }

    pub(crate) fn assignment_editor(
        &mut self,
        ui: &mut egui::Ui,
        writable: bool,
        solid: Option<(&str, Option<&str>)>,
        users: impl FnOnce(&ObjectId, Option<&Assignment>) -> Vec<String>,
    ) -> Option<(Assignment, MaterialRef)> {
        let edit = self.assignment_edit.as_ref().expect("open material editor");
        let target = edit.target.clone();
        let creating = edit.original.is_none();
        widgets::dialog::compact_body_with_footer(ui, "assignment-material-editor", 54., |ui| {
            if let Some((name, error)) = solid.filter(|_| creating) {
                ui.weak(match &target {
                    Assignment::Region(region) => {
                        format!("Assign to the {region} region of {name}.")
                    }
                    _ => format!("Assign to {name}."),
                });
                if let Some(error) = error {
                    ui.colored_label(theme::ERROR.color(), error);
                }
            } else {
                ui.weak(match target {
                    Assignment::Ground => "Apply in Environment to keep these changes.",
                    _ => "Apply in Physics to update the material’s assignments.",
                });
            }
            ui.add_enabled_ui(writable, |ui| {
                self.editor(ui, |id| users(id, creating.then_some(&target)));
            });
            if !writable {
                ui.colored_label(
                    theme::WARNING.color(),
                    "Source changed or is read-only. Cancel to return.",
                );
            }
        });
        self.assignment_edit.as_mut().unwrap().numeric_valid =
            widgets::numeric::form_valid(ui.ctx());
        let actions = widgets::dialog::Footer {
            accept: if creating {
                "Create and assign"
            } else if target == Assignment::Ground {
                "Return to Environment"
            } else {
                "Return to Solid"
            },
            enabled: writable && self.valid(),
            dismiss: "Cancel",
            remove: None,
        }
        .show(ui);
        if actions.dismiss
            || ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.finish_assignment(false);
        } else if actions.accept {
            if solid.is_some() && creating {
                let id = self.editing.clone().expect("active material definition");
                return Some((target, MaterialRef::Local(id)));
            }
            return self.finish_assignment(true);
        }
        None
    }

    pub(crate) fn finish_assignment(&mut self, keep: bool) -> Option<(Assignment, MaterialRef)> {
        let edit = self.assignment_edit.take()?;
        let id = self.editing.take().expect("active material definition");
        if !keep {
            if let Some(original) = edit.original {
                self.definitions.insert(id, original);
            } else {
                self.definitions.remove(&id);
            }
        } else if edit.original.is_none() {
            return Some((edit.target, MaterialRef::Local(id)));
        }
        None
    }

    fn preset_picker(&mut self, ui: &mut egui::Ui) -> Option<MaterialDefinition> {
        let button = widgets::action(ui, "Presets", widgets::Action::Ordinary, true)
            .on_hover_text("Browse material presets from the Library.");
        self.focus_preset_search |= button.clicked();
        let mut picked = None;
        widgets::submenu::popup(&button, |ui| {
            if let Err(error) = &self.presets {
                ui.colored_label(theme::ERROR.color(), error);
                return;
            }
            let search = widgets::text_field::search(
                ui,
                &mut self.preset_search,
                "Search material presets",
                "Search materials…",
            );
            if std::mem::take(&mut self.focus_preset_search) {
                search.request_focus();
            }
            let mut matches = self.matching_presets().peekable();
            if matches.peek().is_none() {
                ui.weak("No matching materials");
                return;
            }
            let mut list = egui::ScrollArea::vertical().max_height(240.);
            if search.changed() {
                list = list.vertical_scroll_offset(0.);
            }
            let full = self.definitions.len() >= 256;
            if full {
                ui.weak("This source has 256 materials. Select an existing preset or remove an unused material.");
            }
            list.show(ui, |ui| {
                for preset in matches {
                    let existing = self.reusable_preset(preset).is_some();
                    if ui
                        .add_enabled(!full || existing, egui::Button::new(&preset.name))
                        .clicked()
                    {
                        picked = Some(preset.clone());
                        ui.close();
                    }
                }
            });
        });
        picked
    }

    fn matching_presets(&self) -> impl Iterator<Item = &MaterialDefinition> {
        let query = self.preset_search.to_lowercase();
        self.presets.iter().flatten().filter(move |material| {
            let name = material.name.to_lowercase();
            query.split_whitespace().all(|term| name.contains(term))
        })
    }

    fn reusable_preset(&self, preset: &MaterialDefinition) -> Option<&MaterialDefinition> {
        self.definitions.values().find(|material| {
            material.preset == preset.preset
                && material.properties == preset.properties
                && material.appearance_color == preset.appearance_color
        })
    }

    fn copy_preset(&mut self, mut preset: MaterialDefinition, selection: &mut MaterialRef) {
        self.preset_search.clear();
        if let Some(existing) = self.reusable_preset(&preset) {
            *selection = MaterialRef::Local(existing.id.clone());
            self.editing = None;
        } else {
            preset.id = fresh_id();
            preset.name = self.available_name(&preset.name);
            *selection = self.stage(preset);
            self.editing = None;
        }
    }

    fn available_name(&self, base: &str) -> String {
        let mut name = base.to_owned();
        let mut version = 2;
        while self
            .definitions
            .values()
            .any(|material| material.name.to_lowercase() == name.to_lowercase())
        {
            name = format!("{base} ({version})");
            version += 1;
        }
        name
    }

    fn create(&mut self, selection: &MaterialRef) -> MaterialRef {
        let name = match selection {
            MaterialRef::Local(id) => self
                .definitions
                .get(id)
                .map(|source| format!("{} copy", source.name.chars().take(60).collect::<String>())),
            MaterialRef::Default => None,
        }
        .unwrap_or_else(|| "New material".into());
        let source = self.resolve(selection).unwrap_or_default();
        self.stage(MaterialDefinition {
            id: fresh_id(),
            name: self.available_name(&name),
            properties: source.properties,
            provenance: None,
            preset: None,
            appearance_color: source.appearance_color,
        })
    }

    fn stage(&mut self, material: MaterialDefinition) -> MaterialRef {
        let id = material.id.clone();
        self.definitions.insert(id.clone(), material);
        self.editing = Some(id.clone());
        self.reveal_editor = true;
        MaterialRef::Local(id)
    }

    pub(crate) fn editor(
        &mut self,
        ui: &mut egui::Ui,
        users: impl FnOnce(&ObjectId) -> Vec<String>,
    ) {
        let Some(id) = self.editing.clone() else {
            return;
        };
        let issue = name_error(&self.definitions[&id], &self.definitions);
        let material = self
            .definitions
            .get_mut(&id)
            .expect("active material definition");
        let reveal = std::mem::take(&mut self.reveal_editor);
        ui.push_id((self.editor_scope, id.as_str()), |ui| {
            widgets::dialog::section(ui, "Material definition");
            if reveal {
                ui.scroll_to_cursor(Some(egui::Align::TOP));
            }
            let name = widgets::text_field::labeled(ui, "Name", &mut material.name);
            if reveal {
                name.request_focus();
            }
            if let Some(error) = issue {
                ui.colored_label(theme::ERROR.color(), error);
            }
            let before = material.properties;
            widgets::Quantity::new(&mut material.properties.density)
                .label("Density")
                .unit("kg/m³")
                .range(f64::from_bits(1)..=f64::MAX)
                .row(ui);
            widgets::Quantity::new(&mut material.properties.friction)
                .label("Friction")
                .range(0.0..=4.)
                .row(ui);
            widgets::Quantity::new(&mut material.properties.restitution)
                .label("Restitution")
                .range(0.0..=1.)
                .row(ui);
            if before != material.properties {
                material.provenance = None;
            }
            let users = users(&id);
            widgets::dialog::section(ui, &format!("Assignments · {}", users.len()));
            if users.is_empty() {
                ui.weak("No assignments");
            }
            for user in users {
                ui.label(user);
            }
        });
    }
}

fn catalog() -> Result<Vec<MaterialDefinition>, String> {
    let library = crate::documents::library_catalog().map_err(|error| {
        format!("Install a Library snapshot to browse material presets. {error}")
    })?;
    let path = library.source.join("materials/presets.xml");
    let bytes = crate::file_io::read(&path, crate::format::MAX_BYTES)
        .map_err(|error| format!("Could not read the Library material presets. {error}"))?;
    let source = std::str::from_utf8(&bytes)
        .map_err(|error| format!("The Library material presets must be UTF-8. {error}"))?;
    parse_catalog(source)
}

fn parse_catalog(resource: &str) -> Result<Vec<MaterialDefinition>, String> {
    crate::source::material_presets(resource).map_err(|error| {
        format!("The material preset catalog is invalid. Install a valid Library snapshot. {error}")
    })
}

fn ordered(materials: &BTreeMap<ObjectId, MaterialDefinition>) -> Vec<&MaterialDefinition> {
    let mut ordered: Vec<_> = materials.values().collect();
    ordered.sort_by_cached_key(|material| material.name.to_lowercase());
    ordered
}

fn fresh_id() -> ObjectId {
    ObjectId::new(format!("material_{}", uuid::Uuid::new_v4().simple())).unwrap()
}

fn display_name(
    material: &MaterialDefinition,
    materials: &BTreeMap<ObjectId, MaterialDefinition>,
) -> String {
    if duplicate_name(material, materials) {
        format!("{} ({})", material.name, material.id)
    } else {
        material.name.clone()
    }
}

fn duplicate_name(
    material: &MaterialDefinition,
    materials: &BTreeMap<ObjectId, MaterialDefinition>,
) -> bool {
    let name = material.name.trim().to_lowercase();
    name == "default"
        || materials
            .values()
            .any(|other| other.id != material.id && other.name.trim().to_lowercase() == name)
}

fn name_error(
    material: &MaterialDefinition,
    materials: &BTreeMap<ObjectId, MaterialDefinition>,
) -> Option<&'static str> {
    if material.name.trim().is_empty() {
        Some("Enter a material name.")
    } else if material.name.len() > 256 || material.name.chars().any(char::is_control) {
        Some("Use up to 256 bytes with no control characters.")
    } else if duplicate_name(material, materials) {
        Some("Choose a name that is unique in this source.")
    } else {
        None
    }
}

pub(crate) fn readout(ui: &mut egui::Ui, material: &ResolvedMaterial, density: bool) {
    let p = material.properties;
    if density {
        widgets::inspector::numeric_readout(ui, "Density", p.density, "kg/m³");
    }
    widgets::inspector::numeric_readout(ui, "Friction", p.friction, "");
    widgets::inspector::numeric_readout(ui, "Restitution", p.restitution, "");
    if let Some(provenance) = material.provenance() {
        ui.weak(provenance);
    }
}

pub(crate) struct Manager {
    source: std::path::PathBuf,
    revision: SourceDigest,
    draft: Draft,
    replacement: Option<MaterialRef>,
    delete: bool,
    numeric_valid: bool,
}

pub(crate) fn open(editor: &mut Editor, id: Option<ObjectId>, create: bool) {
    if editor.has_active_editor_draft() {
        editor.fail("Apply or cancel the current editor draft before opening Materials".into());
        return;
    }
    let (Some(source), Some(document)) = (editor.active.clone(), editor.document()) else {
        return;
    };
    if create && (!editor.editable() || document.materials().len() >= 256) {
        return;
    }
    crate::construction::cancel(editor);
    crate::scene_ui::cancel(editor);
    crate::mechanism_edit::cancel(editor);
    crate::integration_ui::cancel(editor);
    let mut draft = Draft::new(&document);
    draft.editing = id;
    if create {
        draft.create(&MaterialRef::Default);
    }
    editor.materials = Some(Manager {
        source,
        revision: document.digest(),
        draft,
        replacement: None,
        delete: false,
        numeric_valid: true,
    });
}

pub(crate) fn has_draft(editor: &Editor) -> bool {
    editor
        .materials
        .as_ref()
        .is_some_and(|manager| manager.changed())
}

impl Manager {
    fn changed(&self) -> bool {
        self.draft.changed() || self.replacement.is_some() || self.delete || !self.numeric_valid
    }

    fn edits(&self, document: &SourceDocument) -> Vec<Edit> {
        let mut edits = self.draft.edits();
        if let Some(id) = &self.draft.editing {
            if let Some(to) = &self.replacement {
                edits.push(Edit::ReplaceMaterialUses {
                    from: id.clone(),
                    to: to.clone(),
                });
            }
            if self.delete && document.materials().contains_key(id) {
                edits.retain(
                    |edit| !matches!(edit, Edit::SetMaterial(material) if &material.id == id),
                );
                edits.push(Edit::Remove(id.clone()));
            }
        }
        edits
    }
}

pub(crate) fn add_menu(ui: &mut egui::Ui, editor: &mut Editor) {
    if ui.button("Manage materials…").clicked() {
        open(editor, None, false);
        ui.close();
    }
    if ui
        .add_enabled(
            editor
                .document()
                .is_some_and(|doc| doc.materials().len() < 256),
            egui::Button::new("New material…"),
        )
        .clicked()
    {
        open(editor, None, true);
        ui.close();
    }
}

pub(crate) fn structure_rows(ui: &mut egui::Ui, editor: &mut Editor, document: &SourceDocument) {
    if document.materials().is_empty() {
        ui.weak("No local materials");
    }
    for material in ordered(document.materials()) {
        structure_row(ui, editor, document, &material.id);
    }
}

pub(crate) fn structure_row(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    document: &SourceDocument,
    id: &ObjectId,
) {
    let material = &document.materials()[id];
    let label = display_name(material, document.materials());
    let count = document.material_users(&material.id).len();
    let detail = if count == 1 {
        "1 use".to_owned()
    } else {
        format!("{count} uses")
    };
    let row = widgets::tree::TreeRow {
        label: &label,
        icon: super::icons::Icon::Settings,
        icon_color: theme::SECONDARY.color(),
        selected: editor
            .materials
            .as_ref()
            .and_then(|manager| manager.draft.editing.as_ref())
            == Some(&material.id),
        muted: false,
    };
    if ui
        .push_id(&material.id, |ui| {
            row.editable(ui, &detail, "", false).response
        })
        .inner
        .clicked()
    {
        open(editor, Some(material.id.clone()), false);
    }
}

pub(crate) fn show(ctx: &egui::Context, editor: &mut Editor) {
    if editor.pending.is_some() || editor.error.is_some() || editor.recovery.is_some() {
        return;
    }
    let Some(mut manager) = editor.materials.take() else {
        return;
    };
    let Some(document) = editor
        .document()
        .filter(|_| editor.active.as_ref() == Some(&manager.source))
    else {
        return;
    };
    let editable = editor.editable();
    let current = manager.revision == document.digest();
    let mut open = true;
    let mut dismiss = false;
    let mut apply = false;
    widgets::dialog::object_editor(ctx, "Materials")
        .route("material-editor")
        .open(&mut open)
        .show(ctx, |ui| {
            widgets::numeric::form_scope(ui, |ui| {
                widgets::dialog::compact_body_with_footer(
                    ui,
                    "material-manager-fields",
                    54.,
                    |ui| {
                        if !current {
                            ui.colored_label(
                        theme::WARNING.color(),
                        "Source changed. Reopen Materials to review the current definitions.",
                    );
                        }
                        ui.weak(format!("Local to {}", document.header().name));
                        let mut target = manager
                            .draft
                            .editing
                            .clone()
                            .map_or(MaterialRef::Default, MaterialRef::Local);
                        let chosen = manager.draft.editing.as_ref().map_or_else(
                            || "Choose a material".into(),
                            |id| {
                                display_name(
                                    &manager.draft.definitions[id],
                                    &manager.draft.definitions,
                                )
                            },
                        );
                        let assignment_pending = manager.replacement.is_some() || manager.delete;
                        let can_switch =
                            !assignment_pending && manager.numeric_valid && manager.draft.valid();
                        ui.add_enabled_ui(can_switch, |ui| {
                            widgets::form::choice(
                                ui,
                                "manage-material",
                                "Material",
                                &chosen,
                                |ui| {
                                    for material in ordered(&manager.draft.definitions) {
                                        ui.selectable_value(
                                            &mut target,
                                            MaterialRef::Local(material.id.clone()),
                                            display_name(material, &manager.draft.definitions),
                                        );
                                    }
                                },
                            );
                        });
                        if let MaterialRef::Local(id) = &target {
                            manager.draft.editing = Some(id.clone());
                        }
                        ui.add_enabled_ui(editable && current, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                let can_add = manager.draft.definitions.len() < 256 && can_switch;
                                if widgets::action(ui, "New", widgets::Action::Ordinary, can_add)
                                    .clicked()
                                {
                                    manager.draft.create(&MaterialRef::Default);
                                }
                                if widgets::action(
                                    ui,
                                    "Duplicate",
                                    widgets::Action::Ordinary,
                                    can_add && matches!(target, MaterialRef::Local(_)),
                                )
                                .clicked()
                                {
                                    manager.draft.create(&target);
                                }
                                if can_switch && let Some(preset) = manager.draft.preset_picker(ui)
                                {
                                    let mut selection = MaterialRef::Default;
                                    manager.draft.copy_preset(preset, &mut selection);
                                    if let MaterialRef::Local(id) = selection {
                                        manager.draft.editing = Some(id);
                                    }
                                }
                            });
                        });
                        ui.add_enabled_ui(editable && current && !manager.delete, |ui| {
                            manager.draft.editor(ui, |id| {
                                if manager.replacement.is_some() {
                                    Vec::new()
                                } else {
                                    document.material_users(id)
                                }
                            });
                        });
                        if let Some(id) = manager.draft.editing.clone()
                            && document.materials().contains_key(&id)
                            && editable
                            && current
                        {
                            let users = document.material_users(&id);
                            if !users.is_empty() {
                                widgets::dialog::section(ui, "Replace assignments");
                                let mut replacement = manager
                                    .replacement
                                    .clone()
                                    .unwrap_or(MaterialRef::Local(id.clone()));
                                let label = match &manager.replacement {
                                    Some(MaterialRef::Local(id)) => {
                                        manager.draft.definitions[id].name.clone()
                                    }
                                    Some(MaterialRef::Default) => "Default".into(),
                                    None => "Choose a replacement".into(),
                                };
                                widgets::form::choice(
                                    ui,
                                    "replace-material",
                                    "Reassign to",
                                    &label,
                                    |ui| {
                                        ui.selectable_value(
                                            &mut replacement,
                                            MaterialRef::Local(id.clone()),
                                            "Keep current assignments",
                                        );
                                        for material in ordered(&manager.draft.definitions) {
                                            if material.id != id {
                                                ui.selectable_value(
                                                    &mut replacement,
                                                    MaterialRef::Local(material.id.clone()),
                                                    display_name(
                                                        material,
                                                        &manager.draft.definitions,
                                                    ),
                                                );
                                            }
                                        }
                                        ui.selectable_value(
                                            &mut replacement,
                                            MaterialRef::Default,
                                            "Reset to inherited or Default",
                                        );
                                    },
                                );
                                manager.replacement = (replacement
                                    != MaterialRef::Local(id.clone()))
                                .then_some(replacement);
                                if let Some(replacement) = &manager.replacement {
                                    match replacement {
                                        MaterialRef::Local(id) => ui.weak(format!(
                                            "On Apply, these assignments will use {}.",
                                            manager.draft.definitions[id].name,
                                        )),
                                        MaterialRef::Default => ui.weak("Regions inherit their Solid material. Solids and Ground use Default."),
                                    };
                                    for user in &users {
                                        ui.label(user);
                                    }
                                } else {
                                    manager.delete = false;
                                }
                            }
                            let can_remove = users.is_empty() || manager.replacement.is_some();
                            ui.add_enabled_ui(can_remove, |ui| {
                                widgets::choice_card::toggle(
                                    ui,
                                    &mut manager.delete,
                                    "Remove this material on Apply",
                                );
                            })
                            .response
                            .on_disabled_hover_text(
                                "Choose a replacement for every assignment first.",
                            );
                        }
                    },
                );
                manager.numeric_valid = widgets::numeric::form_valid(ctx);
                let actions = widgets::dialog::Footer {
                    accept: if manager.changed() { "Apply" } else { "" },
                    enabled: editable && current && manager.draft.valid() && manager.numeric_valid,
                    dismiss: if manager.changed() { "Cancel" } else { "Done" },
                    remove: None,
                }
                .show(ui);
                apply = actions.accept;
                dismiss = actions.dismiss;
            })
        });
    if apply {
        match editor.apply(&manager.edits(&document)) {
            Ok(()) => return,
            Err(error) => editor.fail(error),
        }
    }
    if open && !dismiss {
        editor.materials = Some(manager);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assigning_rubber_twice_reuses_one_definition_after_reopen() {
        let doc = SourceDocument::parse(
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Wheels">
            <solid id="left" label="Left wheel" geometry="cylinder" radius="0.08" length="0.03"/>
            <solid id="right" label="Right wheel" geometry="cylinder" radius="0.08" length="0.03"/>
        </component>"#,
        )
        .unwrap();
        let crate::source::Definition::Assembly(system) = doc.definition() else {
            panic!()
        };
        let mut left = system.solids[0].clone();
        let mut right = system.solids[1].clone();
        let mut draft = Draft::new(&doc);
        let rubber = draft
            .presets
            .as_ref()
            .unwrap()
            .iter()
            .find(|preset| preset.name == "Rubber")
            .unwrap()
            .clone();
        draft.copy_preset(rubber.clone(), &mut left.physical);
        let mut document = doc
            .apply(&draft.edits()[0])
            .unwrap()
            .apply(&Edit::ReplaceSolid(left.clone()))
            .unwrap();
        document = SourceDocument::parse(document.source()).unwrap();
        let mut draft = Draft::new(&document);
        draft.copy_preset(rubber, &mut right.physical);
        assert_eq!(right.physical, left.physical);
        assert!(draft.edits().is_empty());
        let MaterialRef::Local(id) = &left.physical else {
            panic!()
        };
        assert_eq!(
            document.material_users_with_solid(id, &right, "Right wheel"),
            ["Left wheel", "Right wheel"]
        );
        let duplicate = draft.create(&right.physical);
        assert_ne!(duplicate, right.physical);
        let MaterialRef::Local(duplicate_id) = duplicate else {
            panic!()
        };
        assert_eq!(
            draft.definitions[&duplicate_id].properties,
            draft.definitions[id].properties
        );
        assert!(draft.definitions[&duplicate_id].preset.is_none());
    }

    #[test]
    fn four_solids_share_one_material_through_save_contact_reset_restart_and_undo() {
        use crate::documents::DocumentSession;
        use crate::run::{Prepared, Simulation};
        use crate::source::{Geometry, Joint, JointKind, Kind, Pose, Primary};
        use phoxal::model::identity::{DefinitionUid, RunGeneration};
        use std::sync::atomic::AtomicBool;

        let folder = tempfile::tempdir().unwrap();
        let directory = folder.path().join("assembly");
        std::fs::create_dir(&directory).unwrap();
        let uid = DefinitionUid::from_bytes([35; 16]).unwrap();
        let mut session =
            DocumentSession::create(&directory, Kind::Component, uid.clone(), "Four solids")
                .unwrap();
        let entry = session.entry.clone();

        let mut draft = Draft::new(session.root());
        draft.open_assignment(&Assignment::Solid, &MaterialRef::Default, true);
        assert!(draft.finish_assignment(false).is_none());
        assert!(
            draft.edits().is_empty(),
            "cancelling New leaves no orphan material"
        );
        draft.open_assignment(&Assignment::Solid, &MaterialRef::Default, true);
        let id = draft.editing.clone().unwrap();
        let pending = draft.definitions.get_mut(&id).unwrap();
        pending.name = "Rubber".into();
        pending.properties.friction = 1.1;
        let (target, material) = draft.finish_assignment(true).unwrap();
        assert_eq!(target, Assignment::Solid);

        let mut edits = draft.edits();
        let mut primary: Option<ObjectId> = None;
        for index in 0..4 {
            let mut solid = crate::construction::new_solid(Geometry::Box([0.1; 3]));
            let offset = 0.3 * f64::from(index);
            solid.pose.position = [offset, 0., 0.055];
            target.apply_to_solid(&mut solid, material.clone());
            edits.push(Edit::AddSolid(solid.clone()));
            if let Some(primary) = &primary {
                edits.push(Edit::AddJoint(Joint {
                    id: ObjectId::new(format!("joint_{index}")).unwrap(),
                    kind: JointKind::Fixed,
                    a: primary.clone(),
                    b: solid.id,
                    frame_a: Pose {
                        position: [offset, 0., 0.],
                        ..Pose::default()
                    },
                    frame_b: Pose::default(),
                    collide: false,
                    axis: [1., 0., 0.],
                    initial: 0.,
                    limits: None,
                    actuation: None,
                    encoder: None,
                    brake: None,
                    mechanics: None,
                }));
            } else {
                primary = Some(solid.id.clone());
                edits.push(Edit::SetPrimary(Primary::Body(solid.id)));
            }
        }
        session.apply(&entry, &edits).unwrap();
        session.save().unwrap();
        let scene = folder.path().join("scene.xml");
        std::fs::write(
            &scene,
            format!(
                r#"<scene schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Four contacts">
                <include id="parts" uid="{uid}" ownership="owned" path="assembly/component.xml"/>
            </scene>"#
            ),
        )
        .unwrap();

        let capture = || Prepared::capture(&scene, &AtomicBool::new(false)).unwrap();
        let run = |capture, generation| Simulation::new(capture, generation).unwrap();
        let contact_friction = |simulation: &mut Simulation| {
            for _ in 0..80 {
                simulation.step().unwrap();
            }
            let pairs = simulation
                .visual_observation()
                .contact_snapshot
                .unwrap()
                .pairs;
            assert_eq!(pairs.len(), 4);
            pairs
                .into_iter()
                .map(|pair| pair.friction)
                .collect::<Vec<_>>()
        };

        let original = capture();
        let mut live = run(original.clone(), RunGeneration::INITIAL);
        let before = contact_friction(&mut live);
        assert!(
            before
                .iter()
                .all(|value| (*value - (1.1_f64 * 0.7).sqrt()).abs() < 1e-12)
        );

        let mut draft = Draft::new(session.root());
        draft.open_assignment(&Assignment::Solid, &material, false);
        draft.definitions.get_mut(&id).unwrap().properties.friction = 0.2;
        draft.finish_assignment(true);
        session.apply(&entry, &draft.edits()).unwrap();
        session.save().unwrap();
        assert_eq!(session.root().material_users(&id).len(), 4);
        assert_eq!(contact_friction(&mut live), before);
        assert_eq!(
            contact_friction(&mut run(original, RunGeneration::new(2).unwrap())),
            before
        );

        let after = contact_friction(&mut run(capture(), RunGeneration::new(3).unwrap()));
        assert!(
            after
                .iter()
                .all(|value| (*value - (0.2_f64 * 0.7).sqrt()).abs() < 1e-12)
        );
        assert!(session.undo().unwrap());
        session.save().unwrap();
        assert_eq!(
            contact_friction(&mut run(capture(), RunGeneration::new(4).unwrap())),
            before
        );
    }

    #[test]
    fn invalid_catalog_reports_a_recovery_action() {
        let error = parse_catalog(r#"<physical_materials schema="2"/>"#).unwrap_err();
        assert!(
            error.contains("preset catalog") && error.contains("Install a valid Library snapshot")
        );
    }

    #[test]
    fn library_material_presets_load_and_copy_into_a_scene() {
        let uid = phoxal::model::identity::DefinitionUid::from_bytes([42; 16]).unwrap();
        let mut scene =
            SourceDocument::parse(&format!(r#"<scene schema="1" uid="{uid}" name="Yard"/>"#))
                .unwrap();
        let mut draft = Draft::new(&scene);
        assert!(draft.presets.as_ref().unwrap().len() >= 24);
        assert!(
            draft
                .presets
                .as_ref()
                .unwrap()
                .windows(2)
                .all(|pair| pair[0].name < pair[1].name)
        );
        assert!(
            draft
                .presets
                .as_ref()
                .unwrap()
                .iter()
                .all(|material| material.properties.is_valid())
        );
        for name in ["ABS", "Rubber", "Aluminum 6061", "Concrete"] {
            assert!(
                draft
                    .presets
                    .as_ref()
                    .unwrap()
                    .iter()
                    .any(|material| material.name == name),
                "{name}"
            );
        }

        draft.preset_search = "asphalt".into();
        let asphalt: Vec<_> = draft
            .matching_presets()
            .map(|preset| (preset.name.as_str(), preset.properties.friction))
            .collect();
        assert_eq!(
            asphalt,
            [
                ("Asphalt", 0.90),
                ("Asphalt - Dry", 0.90),
                ("Asphalt - Icy", 0.03),
                ("Asphalt - Wet", 0.35),
            ],
        );

        let preset = draft
            .presets
            .as_ref()
            .unwrap()
            .iter()
            .find(|material| material.name == "Stainless Steel 304")
            .unwrap()
            .clone();
        let mut selection = MaterialRef::Default;
        draft.copy_preset(preset.clone(), &mut selection);
        let MaterialRef::Local(id) = &selection else {
            panic!("expected a local material")
        };
        let copy = &draft.definitions[id];
        assert_ne!(preset.id, copy.id);
        assert_eq!(copy.properties, preset.properties);
        assert_eq!(copy.properties.density, 7900.);
        assert_eq!(copy.provenance, preset.provenance);

        for edit in draft.edits() {
            scene = scene.apply(&edit).unwrap();
        }
        scene = scene
            .apply(&Edit::SetEnvironment(crate::source::Environment {
                ground_material: selection.clone(),
                ..Default::default()
            }))
            .unwrap();
        let reopened = SourceDocument::parse(scene.source()).unwrap();
        assert!(reopened.is_valid(), "{:?}", reopened.issues());
        assert_eq!(
            reopened
                .definition()
                .world()
                .unwrap()
                .environment
                .ground_material,
            selection
        );
    }
}
