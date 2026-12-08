//! Author a Solid-local Mount or expose one named interface from a direct child.

mod placement;

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use bevy_egui::egui;
use phoxal::model::identity::{DefinitionUid, InstanceId, ObjectId, SourceDigest};

use crate::{
    app::Editor,
    assembly::Address,
    construction::{self, cad_task},
    preparation::Job,
    resolution::{Occurrence, ResolvedMount, ResolvedRoot},
    source::{
        Assembly, CadBase, Definition, Edit, Endpoint, Geometry, Kind, Mount, MountExport,
        MountPlacement, Pose, SourceDocument,
    },
    ui::{icons::Icon, theme, widgets},
};

const FACE_CHECK_DELAY: Duration = Duration::from_millis(120);

pub(super) struct Draft {
    pub(super) id: ObjectId,
    source: PathBuf,
    scope: Vec<InstanceId>,
    revision: SourceDigest,
    name: String,
    original_name: String,
    value: Value,
    error: Option<String>,
    face_check: Option<FaceCheck>,
    last_frame: Option<(ObjectId, Pose)>,
    picking: bool,
}

enum Value {
    Frame {
        original: Option<Mount>,
        body: Option<ObjectId>,
        placement: Box<placement::Draft>,
        solids: Vec<SolidChoice>,
    },
    Export {
        original: Option<MountExport>,
        selected: Option<usize>,
        targets: Vec<Target>,
    },
}

struct SolidChoice {
    id: ObjectId,
    label: String,
    box_base: Option<ObjectId>,
}

struct FaceCheck {
    mount: Mount,
    geometry: Geometry,
    state: FaceState,
}

enum FaceState {
    Waiting(Instant),
    Checking(Job<Pose>),
    Complete(Result<Pose, String>),
}

struct Target {
    child: InstanceId,
    id: ObjectId,
    name: String,
    witness: TargetWitness,
}

#[derive(PartialEq)]
struct TargetWitness {
    direct: (PathBuf, DefinitionUid),
    solid_owner: (PathBuf, DefinitionUid),
    mount: ResolvedMount,
}

pub(crate) fn add_menu(ui: &mut egui::Ui, editor: &mut Editor) {
    let Some(document) = editor
        .document()
        .filter(|doc| doc.kind() == Kind::Component)
    else {
        return;
    };
    let composite = document.is_composite_component();
    let text = if composite {
        "Expose Child Mount"
    } else {
        "Add Mount"
    };
    let enabled = editor.editable() && !editor.edit_in_progress();
    if widgets::action(ui, text, widgets::Action::Ordinary, enabled).clicked() {
        if let Some(draft) = Draft::new(editor, &document, None) {
            install(editor, draft);
        }
        ui.close();
    }
}

pub(crate) fn open(editor: &mut Editor, id: &ObjectId) -> bool {
    let Some(document) = editor.document() else {
        return false;
    };
    let Definition::Assembly(component) = document.definition() else {
        return false;
    };
    if !component.mounts.iter().any(|mount| &mount.id == id)
        && !component
            .mount_exports
            .iter()
            .any(|export| &export.id == id)
    {
        return false;
    }
    if editor
        .assembly
        .mount
        .as_ref()
        .is_some_and(|draft| &draft.id == id)
    {
        return true;
    }
    if editor.has_active_editor_draft() || super::has_changes(editor) {
        editor.fail("Apply or cancel the current editor draft before opening a Mount.".into());
    } else if let Some(draft) = Draft::new(editor, &document, Some(id)) {
        install(editor, draft);
    }
    true
}

fn install(editor: &mut Editor, draft: Draft) {
    construction::cancel(editor);
    crate::mechanism_edit::cancel(editor);
    crate::integration_ui::cancel(editor);
    crate::scene_ui::cancel(editor);
    super::cancel(editor);
    crate::workbench::spatial::cancel(editor);
    if !crate::workbench::activity::design_active(editor) {
        crate::workbench::restore_work_area_for_panel(editor, "assembly-editor");
    }
    if !draft.value.new_record() {
        crate::workbench::object_editor::select_for_task(editor, draft.id.clone());
    }
    editor.assembly.mount = Some(draft);
    editor.revision = editor.revision.wrapping_add(1);
}

pub(crate) fn has_changes(editor: &Editor) -> bool {
    editor.assembly.mount.as_ref().is_some_and(Draft::dirty)
}

pub(super) fn check_removal(
    editor: &Editor,
    document: &SourceDocument,
    id: &ObjectId,
) -> Result<(), String> {
    let Some(record) = document.object_element(id.as_str()) else {
        return Ok(());
    };
    if !matches!(
        document.syntax().elements()[record].name(),
        "mount" | "mount_export"
    ) {
        return Ok(());
    }
    let Some((source, root)) = editor.active.as_ref().zip(editor.resolved.as_ref()) else {
        return Ok(());
    };
    for occurrence in root
        .occurrences
        .iter()
        .chain(root.spawn_templates.values().flatten())
    {
        if &occurrence.source != source {
            continue;
        }
        let Some((owner, child)) = &occurrence.declaration else {
            continue;
        };
        let Some(parent) = root.definitions.get(owner) else {
            continue;
        };
        let Definition::Assembly(component) = parent.document.definition() else {
            continue;
        };
        if let Some(export) = component
            .mount_exports
            .iter()
            .find(|export| &export.child == child && &export.mount == id)
        {
            return Err(format!(
                "Mount {} is exposed as {} in {}. Remove or retarget that export first.",
                document.object_name(id),
                parent.document.object_name(&export.id),
                owner.display()
            ));
        }
        let uses_mount = |endpoint: &Endpoint| {
            matches!(endpoint, Endpoint::Mount { child: owner, mount }
                if owner == child && mount == id)
        };
        if let Some(attachment) = component
            .integration
            .attachments
            .iter()
            .find(|attachment| uses_mount(&attachment.a) || uses_mount(&attachment.b))
        {
            return Err(format!(
                "Mount {} is connected by {} in {}. Remove the attachment first.",
                document.object_name(id),
                parent.document.object_name(&attachment.id),
                owner.display()
            ));
        }
    }
    Ok(())
}

impl Draft {
    fn new(editor: &Editor, document: &SourceDocument, id: Option<&ObjectId>) -> Option<Self> {
        let source = editor.active.clone()?;
        let scope = editor.occurrence.clone();
        let Definition::Assembly(component) = document.definition() else {
            return None;
        };
        let value = if document.is_composite_component() {
            let original = id
                .and_then(|id| component.mount_exports.iter().find(|mount| &mount.id == id))
                .cloned();
            let targets = editor
                .resolved
                .as_ref()
                .map_or_else(Vec::new, |root| targets(root, &source, &scope, document));
            let selected = match &original {
                Some(export) => targets
                    .iter()
                    .position(|target| target.child == export.child && target.id == export.mount),
                None if targets.len() == 1 => Some(0),
                _ => None,
            };
            Value::Export {
                original,
                selected,
                targets,
            }
        } else {
            let original = id
                .and_then(|id| component.mounts.iter().find(|mount| &mount.id == id))
                .cloned();
            let mut solids = component
                .solids
                .iter()
                .map(|solid| SolidChoice {
                    id: solid.id.clone(),
                    label: document.object_name(&solid.id),
                    box_base: match &solid.geometry {
                        Geometry::Cad(cad) => match &cad.base {
                            CadBase::Box { id, .. } => Some(id.clone()),
                            _ => None,
                        },
                        _ => None,
                    },
                })
                .collect::<Vec<_>>();
            let duplicates = duplicate_names(solids.iter().map(|solid| solid.label.as_str()));
            for solid in &mut solids {
                if duplicates.contains(&solid.label) {
                    solid.label = format!("{} · {}", solid.label, solid.id);
                }
            }
            let body = match &original {
                Some(mount) => Some(mount.body.clone()),
                None => editor
                    .selected()
                    .filter(|id| solids.iter().any(|solid| &solid.id == *id))
                    .cloned()
                    .or_else(|| match solids.as_slice() {
                        [solid] => Some(solid.id.clone()),
                        _ => None,
                    }),
            };
            let placement = original.as_ref().map_or_else(
                || MountPlacement::Local(Pose::default()),
                |mount| mount.placement.clone(),
            );
            Value::Frame {
                original,
                body,
                placement: Box::new(placement::Draft::new(placement)),
                solids,
            }
        };
        let name = id.map_or_else(
            || match value {
                Value::Frame { .. } => "Mount".to_owned(),
                Value::Export { .. } => "Mount export".to_owned(),
            },
            |id| document.object_name(id),
        );
        let picking = match &value {
            Value::Frame { body, .. } => body.is_none(),
            Value::Export { selected, .. } => selected.is_none(),
        };
        Some(Self {
            id: id.cloned().unwrap_or_else(|| construction::id("mount")),
            source,
            scope,
            revision: document.digest(),
            original_name: name.clone(),
            name,
            value,
            error: None,
            face_check: None,
            last_frame: None,
            picking,
        })
    }

    fn current(&self, editor: &Editor) -> bool {
        editor.active.as_ref() == Some(&self.source)
            && editor.occurrence == self.scope
            && editor
                .document()
                .is_some_and(|doc| doc.digest() == self.revision)
    }

    fn saved_face(&self, editor: &Editor) -> Option<Result<Pose, String>> {
        let Value::Frame {
            original: Some(mount),
            ..
        } = &self.value
        else {
            return None;
        };
        if !matches!(mount.placement, MountPlacement::StockFace { .. }) {
            return None;
        }
        Some(
            editor
                .graph
                .as_ref()
                .ok_or_else(|| "Exact CAD face evidence is unavailable.".to_owned())
                .and_then(|graph| graph.mount(&self.scope, &self.id).map(|mount| mount.frame)),
        )
    }

    fn dirty(&self) -> bool {
        self.name.trim() != self.original_name || self.value.new_record() || self.value.changed()
    }

    pub(super) fn status(&self) -> Option<&'static str> {
        if self.face_pending() {
            Some("Checking exact CAD face · source unchanged")
        } else if self.dirty() && !self.value.valid() {
            Some("Mount draft incomplete · source unchanged")
        } else {
            self.dirty().then_some("Mount draft · not applied")
        }
    }

    fn face_pending(&self) -> bool {
        self.face_check
            .as_ref()
            .is_some_and(|check| !matches!(check.state, FaceState::Complete(_)))
    }

    fn update_frame(&mut self, editor: &Editor, ctx: &egui::Context, valid: bool) {
        let mount = valid
            .then(|| self.value.authored_mount(&self.id).ok().flatten())
            .flatten();
        let Some(mount) = mount else {
            self.face_check = None;
            return;
        };
        if let MountPlacement::Local(frame) = mount.placement {
            self.face_check = None;
            self.last_frame = Some((mount.body, frame));
            return;
        }
        let Some(document) = editor.document() else {
            return;
        };
        let Some(geometry) = mount_geometry(&document, &mount) else {
            return;
        };
        if self
            .face_check
            .as_ref()
            .is_none_or(|check| check.mount != mount)
        {
            let saved = match &self.value {
                Value::Frame { original, .. } if original.as_ref() == Some(&mount) => {
                    self.saved_face(editor).and_then(Result::ok)
                }
                _ => None,
            };
            self.face_check = Some(FaceCheck {
                mount,
                geometry: geometry.clone(),
                state: saved.map_or_else(
                    || FaceState::Waiting(Instant::now() + FACE_CHECK_DELAY),
                    |pose| FaceState::Complete(Ok(pose)),
                ),
            });
        }
        let check = self.face_check.as_mut().expect("linked face check");
        match &mut check.state {
            FaceState::Waiting(deadline) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    let candidate = check.mount.clone();
                    check.state = FaceState::Checking(Job::spawn(move |cancel| {
                        crate::assets::mount_frames::validate_document_mount(
                            &document, &candidate, &cancel,
                        )
                    }));
                }
                ctx.request_repaint_after(remaining);
            }
            FaceState::Checking(job) => {
                if let Some(result) = job.poll() {
                    check.state = FaceState::Complete(result);
                }
            }
            FaceState::Complete(_) => {}
        }
        if let FaceState::Complete(Ok(frame)) = check.state {
            self.last_frame = Some((check.mount.body.clone(), frame));
        }
    }

    fn apply(&self, editor: &mut Editor) -> Result<Option<String>, String> {
        if !self.current(editor) {
            return Err("The owning Component changed. Close and reopen the Mount.".into());
        }
        let mut current = editor.session.clone().ok_or("No open source session.")?;
        let root = current.resolve()?;
        if let Some(conflict) = current
            .files()
            .get(&self.source)
            .and_then(|state| state.conflict.as_ref())
        {
            return Err(conflict.clone());
        }
        let owner = root
            .definitions
            .get(&self.source)
            .filter(|source| source.document.digest() == self.revision)
            .ok_or("The owning Component changed. Close and reopen the Mount.")?;
        let edit = match &self.value {
            Value::Frame { .. } => {
                let mount = self
                    .value
                    .authored_mount(&self.id)?
                    .ok_or("The authored Mount frame is unavailable.")?;
                if matches!(mount.placement, MountPlacement::StockFace { .. })
                    && self.face_check.as_ref().is_none_or(|checked| {
                        !matches!(checked.state, FaceState::Complete(Ok(_)))
                            || checked.mount != mount
                            || mount_geometry(&owner.document, &mount) != Some(&checked.geometry)
                    })
                {
                    return Err("The CAD Mount or its Solid changed. Check the current face before applying.".into());
                }
                Edit::SetMount(mount)
            }
            Value::Export {
                selected, targets, ..
            } => {
                let target = selected
                    .and_then(|index| targets.get(index))
                    .ok_or("Choose a public Mount from a direct child.")?;
                if witness(&root, &self.source, &self.scope, &target.child, &target.id).as_ref()
                    != Some(&target.witness)
                {
                    return Err(
                        "The child Mount changed. Close and reopen the Mount export.".into(),
                    );
                }
                Edit::SetMountExport(MountExport {
                    id: self.id.clone(),
                    child: target.child.clone(),
                    mount: target.id.clone(),
                })
            }
        };
        let mut edits = Vec::new();
        if self.value.new_record() || self.value.changed() {
            edits.push(edit);
        }
        if self.name.trim() != self.original_name {
            edits.push(Edit::Rename {
                id: self.id.clone(),
                label: self.name.trim().to_owned(),
            });
        }
        editor.apply_to_checked(&self.source, &edits, |_| Ok(()))
    }
}

fn mount_geometry<'a>(document: &'a SourceDocument, mount: &Mount) -> Option<&'a Geometry> {
    let Definition::Assembly(assembly) = document.definition() else {
        return None;
    };
    assembly
        .solids
        .iter()
        .find(|solid| solid.id == mount.body)
        .map(|solid| &solid.geometry)
}

impl Value {
    fn authored_mount(&self, id: &ObjectId) -> Result<Option<Mount>, String> {
        let Self::Frame {
            body, placement, ..
        } = self
        else {
            return Ok(None);
        };
        Ok(Some(Mount {
            id: id.clone(),
            body: body
                .clone()
                .ok_or("Choose the Solid that owns this Mount.")?,
            placement: placement.placement.clone(),
        }))
    }

    fn new_record(&self) -> bool {
        match self {
            Self::Frame { original, .. } => original.is_none(),
            Self::Export { original, .. } => original.is_none(),
        }
    }

    fn title(&self) -> &'static str {
        match (self, self.new_record()) {
            (Self::Frame { .. }, true) => "Add Mount",
            (Self::Frame { .. }, false) => "Edit Mount",
            (Self::Export { .. }, true) => "Expose Child Mount",
            (Self::Export { .. }, false) => "Edit Mount Export",
        }
    }

    fn valid(&self) -> bool {
        match self {
            Self::Frame {
                body,
                solids,
                placement,
                ..
            } => current_solid(solids, body.as_ref())
                .is_some_and(|solid| placement.valid(solid.box_base.as_ref())),
            Self::Export { selected, .. } => selected.is_some(),
        }
    }

    fn changed(&self) -> bool {
        match self {
            Self::Frame {
                original,
                body,
                placement,
                ..
            } => original.as_ref().is_some_and(|old| {
                body.as_ref() != Some(&old.body)
                    || placement.placement != old.placement
                    || placement.has_changes()
            }),
            Self::Export {
                original,
                selected,
                targets,
            } => original.as_ref().is_some_and(|old| {
                selected
                    .and_then(|index| targets.get(index))
                    .is_some_and(|target| target.child != old.child || target.id != old.mount)
            }),
        }
    }

    fn fields(
        &mut self,
        ui: &mut egui::Ui,
        editor: &Editor,
        picking: &mut bool,
        viewport: bool,
        frame: Option<&(ObjectId, Pose)>,
    ) {
        match self {
            Self::Frame {
                body,
                placement,
                solids,
                ..
            } => {
                if viewport {
                    let choices: Vec<_> = solids
                        .iter()
                        .map(|solid| (solid.label.clone(), &solid.id))
                        .collect();
                    let selected = solids
                        .iter()
                        .position(|solid| Some(&solid.id) == body.as_ref());
                    let (pick, choice) = super::placement_contact::reference_picker(
                        ui,
                        [
                            "Owning Solid",
                            "Select Solid",
                            "Choose owning Solid from list",
                        ],
                        Icon::Solid,
                        &choices,
                        selected.unwrap_or(usize::MAX),
                        *picking,
                    );
                    if let Some(choice) = choice {
                        *body = Some(solids[choice].id.clone());
                        *picking = false;
                    } else if pick {
                        *picking = !*picking;
                    }
                } else {
                    let current = current_solid(solids, body.as_ref())
                        .map_or("Choose a Solid", |solid| solid.label.as_str());
                    widgets::form::stacked_choice(
                        ui,
                        "mount-solid",
                        "Owning Solid",
                        current,
                        |ui| {
                            for solid in solids.iter() {
                                widgets::form::menu_choice(
                                    ui,
                                    body,
                                    Some(solid.id.clone()),
                                    &solid.label,
                                );
                            }
                        },
                    );
                }
                let box_base =
                    current_solid(solids, body.as_ref()).and_then(|solid| solid.box_base.as_ref());
                if body.is_some() {
                    let resolved = frame
                        .filter(|(owner, _)| Some(owner) == body.as_ref())
                        .map(|(_, frame)| *frame);
                    placement.show(ui, editor, box_base, resolved);
                }
            }
            Self::Export {
                original, targets, ..
            } if targets.is_empty() => {
                ui.label("No direct child has an available public Mount.");
                if let Some(export) = original {
                    ui.weak(format!(
                        "Current reference {} / {}",
                        export.child, export.mount
                    ));
                }
            }
            Self::Export {
                original,
                selected,
                targets,
            } => {
                if viewport {
                    let choices: Vec<_> = targets
                        .iter()
                        .map(|target| (target.name.clone(), ()))
                        .collect();
                    let (pick, choice) = super::placement_contact::reference_picker(
                        ui,
                        [
                            "Child Mount",
                            "Select child Mount",
                            "Choose child Mount from list",
                        ],
                        Icon::Focus,
                        &choices,
                        selected.unwrap_or(usize::MAX),
                        *picking,
                    );
                    if let Some(choice) = choice {
                        *selected = Some(choice);
                        *picking = false;
                    } else if pick {
                        *picking = !*picking;
                    }
                    return;
                }
                let unavailable = original
                    .as_ref()
                    .map(|export| format!("{} / {} (unavailable)", export.child, export.mount));
                let current = selected
                    .and_then(|index| targets.get(index))
                    .map(|target| target.name.as_str())
                    .or(unavailable.as_deref())
                    .unwrap_or("Choose a child Mount");
                widgets::form::stacked_choice(ui, "mount-child", "Child Mount", current, |ui| {
                    for (index, target) in targets.iter().enumerate() {
                        widgets::form::menu_choice(ui, selected, Some(index), &target.name);
                    }
                });
            }
        }
    }
}

fn current_solid<'a>(
    solids: &'a [SolidChoice],
    body: Option<&ObjectId>,
) -> Option<&'a SolidChoice> {
    let body = body?;
    solids.iter().find(|solid| &solid.id == body)
}

fn child_occurrence<'a>(
    root: &'a ResolvedRoot,
    source: &Path,
    scope: &[InstanceId],
    child: &InstanceId,
) -> Option<&'a Occurrence> {
    let path = super::assembly::child_scope(scope, child);
    root.occurrences.iter().find(|occurrence| {
        occurrence.path.instances == path
            && occurrence
                .declaration
                .as_ref()
                .is_some_and(|(owner, id)| owner == source && id == child)
    })
}

fn witness(
    root: &ResolvedRoot,
    source: &Path,
    scope: &[InstanceId],
    child: &InstanceId,
    id: &ObjectId,
) -> Option<TargetWitness> {
    let direct = child_occurrence(root, source, scope, child)?;
    let mount = root.mount(&direct.path.instances, id).ok()?;
    let body = root
        .occurrences
        .iter()
        .find(|occurrence| occurrence.path.instances == mount.scope)?;
    Some(TargetWitness {
        direct: (direct.source.clone(), direct.definition.clone()),
        solid_owner: (body.source.clone(), body.definition.clone()),
        mount,
    })
}

fn targets(
    root: &ResolvedRoot,
    source: &Path,
    scope: &[InstanceId],
    document: &SourceDocument,
) -> Vec<Target> {
    let mut targets = Vec::new();
    for include in document.definition().children() {
        let Some(child) = child_occurrence(root, source, scope, &include.id) else {
            continue;
        };
        let Some(child_doc) = root
            .definitions
            .get(&child.source)
            .map(|source| &source.document)
        else {
            continue;
        };
        let Definition::Assembly(component) = child_doc.definition() else {
            continue;
        };
        let child_name = include
            .label
            .as_deref()
            .filter(|label| !label.is_empty())
            .unwrap_or(include.id.as_str());
        for id in published_ids(component) {
            let Some(witness) = witness(root, source, scope, &include.id, id) else {
                continue;
            };
            targets.push(Target {
                child: include.id.clone(),
                id: id.clone(),
                name: format!("{child_name} · {}", child_doc.object_name(id)),
                witness,
            });
        }
    }
    let duplicates = duplicate_names(targets.iter().map(|target| target.name.as_str()));
    for target in &mut targets {
        if duplicates.contains(&target.name) {
            target.name = format!("{} · {} / {}", target.name, target.child, target.id);
        }
    }
    targets
}

pub(super) fn published_ids(component: &Assembly) -> impl Iterator<Item = &ObjectId> {
    component
        .mounts
        .iter()
        .map(|mount| &mount.id)
        .chain(component.mount_exports.iter().map(|export| &export.id))
}

pub(super) fn connection_choices(editor: &Editor) -> Vec<(String, Endpoint)> {
    let Some(((root, source), document)) = editor
        .resolved
        .as_ref()
        .zip(editor.active.as_ref())
        .zip(editor.document())
    else {
        return Vec::new();
    };
    targets(root, source, &editor.occurrence, &document)
        .into_iter()
        .map(|target| {
            (
                target.name,
                Endpoint::Mount {
                    child: target.child,
                    mount: target.id,
                },
            )
        })
        .collect()
}

pub(super) fn can_connect(editor: &Editor) -> bool {
    let scope = &editor.occurrence;
    let Some(graph) = &editor.graph else {
        return false;
    };
    let Some(owner) = graph.assembly(scope) else {
        return false;
    };
    owner
        .integration
        .children
        .iter()
        .filter(|include| {
            graph
                .assembly(&super::assembly::child_scope(scope, &include.id))
                .is_some_and(|component| {
                    published_ids(component).any(|id| {
                        graph
                            .endpoint(
                                scope,
                                &Endpoint::Mount {
                                    child: include.id.clone(),
                                    mount: id.clone(),
                                },
                            )
                            .is_ok()
                    })
                })
        })
        .take(2)
        .count()
        == 2
}

fn duplicate_names<'a>(names: impl Iterator<Item = &'a str>) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    names
        .filter(|name| !seen.insert(*name))
        .map(str::to_owned)
        .collect()
}

pub(crate) fn active(editor: &Editor) -> bool {
    crate::workbench::activity::design_active(editor) && editor.assembly.mount.is_some()
}

pub(crate) fn viewport_input(ui: &egui::Ui, editor: &mut Editor, response: &egui::Response) {
    let Some(draft) = editor
        .assembly
        .mount
        .as_ref()
        .filter(|draft| draft.picking && draft.current(editor) && editor.editable())
    else {
        return;
    };
    if response.dragged() || crate::ui::click_modifiers(&response.ctx, response).alt {
        return;
    }
    let Some(pointer) = response.hover_pos().or(response.interact_pointer_pos()) else {
        return;
    };
    let mut solid = None;
    let mut child = None;
    let mut feedback = "Pick a Solid in this Component.";
    match &draft.value {
        Value::Frame { solids, .. } => {
            solid = crate::viewport::surface(editor, pointer)
                .filter(|hit| {
                    hit.body.scope == draft.scope
                        && current_solid(solids, Some(&hit.body.object)).is_some()
                })
                .map(|hit| hit.body.object);
            if solid.is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
        }
        Value::Export { targets, .. } => {
            let endpoints = targets
                .iter()
                .map(|target| Endpoint::Mount {
                    child: target.child.clone(),
                    mount: target.id.clone(),
                })
                .collect::<Vec<_>>();
            match crate::viewport::mount_marker::pick_marker(
                ui,
                editor,
                response,
                pointer,
                endpoints.iter().enumerate(),
                |index| &targets[index].name,
            ) {
                Ok(hit) => child = hit,
                Err(()) => {
                    feedback = "Mount markers overlap. Choose from the list or change the view."
                }
            }
            if child.is_none() && feedback == "Pick a Solid in this Component." {
                feedback = "Pick a child Mount marker or choose one from the list.";
            }
        }
    }
    if response.clicked() {
        let draft = editor.assembly.mount.as_mut().expect("active Mount draft");
        match (&mut draft.value, solid, child) {
            (Value::Frame { body, .. }, Some(solid), _) => *body = Some(solid),
            (Value::Export { selected, .. }, _, Some(index)) => *selected = Some(index),
            _ => {
                draft.error = Some(feedback.into());
                return;
            }
        }
        draft.picking = false;
        draft.error = None;
        editor.revision = editor.revision.wrapping_add(1);
    }
}

pub(crate) fn export_candidates(editor: &Editor) -> impl Iterator<Item = Endpoint> + '_ {
    let targets = match editor.assembly.mount.as_ref() {
        Some(Draft {
            picking: true,
            value: Value::Export { targets, .. },
            ..
        }) => targets.as_slice(),
        _ => &[],
    };
    targets.iter().map(|target| Endpoint::Mount {
        child: target.child.clone(),
        mount: target.id.clone(),
    })
}

pub(crate) fn displayed_reference(editor: &Editor) -> Option<(Address, Option<Pose>)> {
    let draft = editor
        .assembly
        .mount
        .as_ref()
        .filter(|draft| draft.current(editor))?;
    match &draft.value {
        Value::Frame {
            body: Some(body), ..
        } => {
            let address = Address {
                scope: draft.scope.clone(),
                object: body.clone(),
            };
            let frame = draft
                .last_frame
                .as_ref()
                .filter(|(owner, _)| owner == body)
                .map(|(_, frame)| *frame);
            Some((address, frame))
        }
        Value::Export {
            selected, targets, ..
        } => {
            let target = targets.get((*selected)?)?;
            let endpoint = Endpoint::Mount {
                child: target.child.clone(),
                mount: target.id.clone(),
            };
            let resolved = editor
                .graph
                .as_ref()?
                .endpoint(&draft.scope, &endpoint)
                .ok()?;
            Some((resolved.body, Some(resolved.frame)))
        }
        Value::Frame { .. } => None,
    }
}

pub(crate) fn task(root: &mut egui::Ui, editor: &mut Editor) {
    let Some(mut draft) = editor.assembly.mount.take() else {
        return;
    };
    let result = cad_task::panel(
        root,
        draft.value.title(),
        cad_task::Context::None,
        "Mount",
        |ui| form(ui, editor, &mut draft, true),
    );
    let escape =
        root.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if escape && draft.picking && displayed_choice(&draft.value) {
        draft.picking = false;
        draft.error = None;
        editor.assembly.mount = Some(draft);
    } else if !escape {
        finish(editor, draft, result);
    }
}

fn displayed_choice(value: &Value) -> bool {
    match value {
        Value::Frame { body, .. } => body.is_some(),
        Value::Export { selected, .. } => selected.is_some(),
    }
}

pub(super) fn show(ctx: &egui::Context, editor: &mut Editor) {
    if active(editor) {
        return;
    }
    let Some(mut draft) = editor.assembly.mount.take() else {
        return;
    };
    let mut open = true;
    let mut result = widgets::dialog::FooterResponse::default();
    widgets::dialog::object_editor(ctx, draft.value.title())
        .route("assembly-editor")
        .id(egui::Id::new(("mount-editor", &draft.source, &draft.id)))
        .open(&mut open)
        .show(ctx, |ui| result = form(ui, editor, &mut draft, false));
    if open {
        finish(editor, draft, result);
    }
}

fn form(
    ui: &mut egui::Ui,
    editor: &Editor,
    draft: &mut Draft,
    viewport: bool,
) -> widgets::dialog::FooterResponse {
    let current = draft.current(editor);
    let editable = current && editor.editable();
    let mut fields = |ui: &mut egui::Ui| {
        ui.add_enabled_ui(editable, |ui| {
            widgets::text_field::labeled(ui, "Name", &mut draft.name);
            draft.value.fields(
                ui,
                editor,
                &mut draft.picking,
                viewport,
                draft.last_frame.as_ref(),
            );
        });
        let valid = editable && draft.value.valid() && widgets::numeric::form_valid(ui.ctx());
        draft.update_frame(editor, ui.ctx(), valid);
        if !current {
            ui.colored_label(
                theme::WARNING.color(),
                "The owning Component changed. Close and reopen the Mount.",
            );
        } else if !editable {
            ui.weak("This Component source is read-only.");
        }
        if let Some(error) = &draft.error {
            ui.colored_label(theme::ERROR.color(), error);
        } else if let Some(check) = &draft.face_check {
            match &check.state {
                FaceState::Complete(Ok(_)) => {}
                FaceState::Complete(Err(error)) => {
                    ui.colored_label(theme::ERROR.color(), error);
                }
                _ => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.weak("Checking CAD face…");
                    });
                }
            }
        }
    };
    if viewport {
        cad_task::body(ui, &mut fields);
    } else {
        widgets::dialog::body_with_footer(ui, "mount-fields", 48., fields);
    }
    let dirty = draft.dirty();
    let face_ready = draft.value.authored_mount(&draft.id).is_ok_and(|mount| {
        mount.is_none_or(|mount| {
            matches!(mount.placement, MountPlacement::Local(_))
                || draft
                    .face_check
                    .as_ref()
                    .is_some_and(|check| matches!(check.state, FaceState::Complete(Ok(_))))
        })
    });
    widgets::dialog::Footer {
        accept: if dirty { "Apply" } else { "" },
        enabled: editable
            && dirty
            && !draft.name.trim().is_empty()
            && draft.value.valid()
            && face_ready
            && widgets::numeric::form_valid(ui.ctx()),
        dismiss: if dirty { "Cancel" } else { "Done" },
        remove: (!draft.value.new_record()).then_some(widgets::dialog::Removal {
            label: "Remove",
            enabled: editable && !dirty,
            help: "Remove this Mount from its owning Component. Undo restores it.",
        }),
    }
    .show(ui)
}

fn finish(editor: &mut Editor, mut draft: Draft, actions: widgets::dialog::FooterResponse) {
    if actions.dismiss {
        return;
    }
    if actions.remove {
        match super::remove(editor, draft.id.clone()) {
            Ok(()) => return,
            Err(error) => draft.error = Some(error),
        }
    } else if actions.accept && commit(editor, &mut draft) {
        return;
    }
    editor.assembly.mount = Some(draft);
}

fn commit(editor: &mut Editor, draft: &mut Draft) -> bool {
    match draft.apply(editor) {
        Ok(warning) => {
            crate::workbench::object_editor::select_for_task(editor, draft.id.clone());
            if let Some(warning) = warning {
                editor.fail(warning);
            }
            true
        }
        Err(error) => {
            draft.error = Some(error);
            false
        }
    }
}
