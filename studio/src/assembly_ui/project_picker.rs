//! Place one Component from the saved Project index or an exact installed pin.
use super::{Editor, Job, placement, replacement, theme, widgets};
use crate::component_replacement::{self, Candidates};
use crate::studio_session::ComponentReplacementRequest;
use crate::ui::icons::Icon;
use bevy_egui::egui;
use phoxal::model::identity::{InstanceId, SourceDigest};
use phoxal_tooling::{
    library::Index,
    project::{self, Project},
    resolution::read_source,
    source::Kind,
};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

pub(crate) const ROUTE: &str = "project-component-picker";

pub(super) struct State {
    owner: PathBuf,
    occurrence: Vec<InstanceId>,
    owner_revision: SourceDigest,
    replacement: Option<Replacement>,
    contents: Contents,
    query: String,
    selected: Option<usize>,
    error: Option<String>,
}

#[derive(Clone)]
struct Replacement {
    id: InstanceId,
    current_name: String,
    current_source: PathBuf,
    candidates: Candidates,
}

enum Contents {
    Loading(Job<Snapshot>),
    Ready(Box<Snapshot>),
    Failed(String),
}

struct Snapshot {
    project: Project,
    components: Vec<Entry>,
    unavailable: Vec<String>,
}

struct Entry {
    name: String,
    detail: String,
    path: PathBuf,
    revision: SourceDigest,
    alias: Option<InstanceId>,
}

impl Snapshot {
    fn read(
        manifest: &Path,
        owner: &Path,
        replacement: Option<&Replacement>,
        cancelled: &AtomicBool,
    ) -> Result<Self, String> {
        let project = Project::open(manifest)?;
        if project.manifest != manifest {
            return Err("Open a Component from the active Project folder.".into());
        }
        let package = manifest.parent().ok_or("Project folder is unavailable")?;
        let current = replacement.map(|selection| selection.current_source.as_path());
        let candidates = replacement.map_or(&Candidates::Any, |selection| &selection.candidates);
        let mut components = Vec::new();
        let mut unavailable = Vec::new();
        for path in project.definitions.iter().filter(|path| *path != owner) {
            check_cancelled(cancelled)?;
            if current == Some(path.as_path()) {
                continue;
            }
            let detail = path
                .strip_prefix(package)
                .unwrap_or(path)
                .display()
                .to_string();
            collect(
                path,
                detail,
                None,
                candidates,
                &mut components,
                &mut unavailable,
            );
        }
        if matches!(candidates, Candidates::Any)
            && let Some(library) = project
                .library
                .as_ref()
                .filter(|pin| !pin.definitions.is_empty())
        {
            check_cancelled(cancelled)?;
            match library
                .release
                .project_source(package)
                .and_then(|root| Index::scan(&root))
            {
                Ok(index) => {
                    for (alias, uid) in &library.definitions {
                        check_cancelled(cancelled)?;
                        match index.by_uid(uid) {
                            Ok((version, entry))
                                if entry.kind == Kind::Component
                                    && current != Some(entry.path.as_path()) =>
                            {
                                let detail = format!(
                                    "{alias} · {version} · Library {}",
                                    library.release.tag()
                                );
                                collect(
                                    &entry.path,
                                    detail,
                                    Some(alias.clone()),
                                    candidates,
                                    &mut components,
                                    &mut unavailable,
                                );
                            }
                            Ok(_) => {}
                            Err(error) => unavailable.push(format!("{alias} · {error}")),
                        }
                    }
                }
                Err(error) => unavailable.push(error),
            }
        }
        components.sort_by(|left, right| {
            left.name
                .to_lowercase()
                .cmp(&right.name.to_lowercase())
                .then_with(|| left.detail.cmp(&right.detail))
        });
        Ok(Self {
            project,
            components,
            unavailable,
        })
    }
}

fn check_cancelled(cancelled: &AtomicBool) -> Result<(), String> {
    if cancelled.load(Ordering::Acquire) {
        return Err("Project Component selection cancelled.".into());
    }
    Ok(())
}

fn collect(
    path: &Path,
    detail: String,
    alias: Option<InstanceId>,
    candidates: &Candidates,
    entries: &mut Vec<Entry>,
    unavailable: &mut Vec<String>,
) {
    if matches!(candidates, Candidates::DetachFirst) {
        return;
    }
    let document = match read_source(path) {
        Ok(document) if document.kind() == Kind::Component => document,
        Ok(_) => return,
        Err(error) => {
            unavailable.push(format!("{detail} · {error}"));
            return;
        }
    };
    if let Candidates::EditableCopy(origin) = candidates
        && document.header().origin.as_ref() != Some(origin)
    {
        return;
    }
    if let Some(issue) = document.issues().first() {
        unavailable.push(format!("{detail} · {}", issue.diagnostic));
        return;
    }
    entries.push(Entry {
        name: if document.header().name.is_empty() {
            path.file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(&detail)
                .to_owned()
        } else {
            document.header().name.clone()
        },
        detail,
        path: path.to_path_buf(),
        revision: document.digest(),
        alias,
    });
}

pub(super) fn available(editor: &Editor) -> bool {
    can_choose_component(editor)
        && !editor.edit_in_progress_except_occurrence_inspection()
        && !super::occurrence_has_changes(editor)
}

fn can_choose_component(editor: &Editor) -> bool {
    editor.editable()
        && !editor.untitled()
        && !crate::try_system::active(editor)
        && editor.document().is_some_and(|document| {
            document.kind().is_assembly() && document.can_include_components()
        })
        && editor
            .active
            .as_deref()
            .and_then(project::directory)
            .is_some()
}

pub(super) fn open(editor: &mut Editor) {
    open_picker(editor, None);
}

pub(super) fn can_replace(editor: &Editor, child: &InstanceId) -> bool {
    available(editor) && replace_selection(editor, child).is_some()
}

pub(super) fn replace(editor: &mut Editor, child: &InstanceId) {
    if can_replace(editor, child)
        && let Some(selection) = replace_selection(editor, child)
    {
        open_picker(editor, Some(selection));
    }
}

fn replace_selection(editor: &Editor, child: &InstanceId) -> Option<Replacement> {
    let root = editor.resolved.as_ref()?;
    let owner = editor.document()?;
    if owner.kind() != Kind::System || !editor.occurrence.is_empty() {
        return None;
    }
    let current = root
        .occurrences
        .iter()
        .find(|occurrence| occurrence.path.instances.as_slice() == std::slice::from_ref(child))?;
    let current_source = current.source.clone();
    let definition = root.definitions.get(&current_source)?;
    (definition.document.kind() == Kind::Component).then(|| Replacement {
        id: child.clone(),
        current_name: definition.document.header().name.clone(),
        current_source,
        candidates: component_replacement::candidates(root, child),
    })
}

fn open_picker(editor: &mut Editor, replacement: Option<Replacement>) {
    if !available(editor) {
        return;
    }
    let Some((owner, owner_revision, project)) = editor.active.as_ref().and_then(|path| {
        Some((
            path.clone(),
            editor.document()?.digest(),
            project::directory(path)?,
        ))
    }) else {
        return;
    };
    let manifest = project.join(project::MANIFEST);
    let for_job = owner.clone();
    let selection = replacement.clone();
    super::dismiss_clean_occurrence(editor);
    editor.assembly.project_picker = Some(State {
        owner,
        occurrence: editor.occurrence.clone(),
        owner_revision,
        replacement,
        contents: Contents::Loading(Job::spawn(move |cancelled| {
            Snapshot::read(&manifest, &for_job, selection.as_ref(), &cancelled)
        })),
        query: String::new(),
        selected: None,
        error: None,
    });
}

pub(super) fn show(ctx: &egui::Context, editor: &mut Editor) {
    let Some(mut state) = editor.assembly.project_picker.take() else {
        return;
    };
    if let Contents::Loading(job) = &mut state.contents
        && let Some(result) = job.poll()
    {
        state.contents = match result {
            Ok(snapshot) => Contents::Ready(Box::new(snapshot)),
            Err(error) => Contents::Failed(error),
        };
        widgets::dialog::refit(ctx);
    }
    let mut open = true;
    let mut actions = widgets::dialog::FooterResponse::default();
    let (title, review_label) = if state.replacement.is_some() {
        ("Choose Replacement Component", "Review replacement")
    } else {
        ("Use Component from Project", "Review placement")
    };
    widgets::dialog::task_window(ctx, title)
        .route(ROUTE)
        .open(&mut open)
        .show(ctx, |ui| {
            let project_name = match &state.contents {
                Contents::Ready(snapshot) => snapshot.project.name.as_str(),
                _ => "Saved Project",
            };
            let subtitle = state.replacement.as_ref().map(|selection| {
                format!("Replacing {}", selection.current_name)
            });
            widgets::dialog::header(ui, Icon::Hardware, title, subtitle.as_deref().unwrap_or(project_name));
            let candidates = state.replacement.as_ref().map_or(&Candidates::Any, |selection| &selection.candidates);
            let compact = !matches!(candidates, Candidates::Any)
                && matches!(&state.contents, Contents::Ready(snapshot) if snapshot.components.len() <= 1);
            if matches!(state.contents, Contents::Ready(_)) && !compact {
                widgets::text_field::search(
                    ui,
                    &mut state.query,
                    "Search Components",
                    "Name, path, or pin",
                );
            }
            let mut contents = |ui: &mut egui::Ui| match &state.contents {
                Contents::Loading(_) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Reading the saved Project…");
                    });
                }
                Contents::Failed(error) => widgets::dialog::notice(
                    ui,
                    widgets::dialog::Tone::Error,
                    "Could not read the Project",
                    error,
                ),
                Contents::Ready(snapshot) => {
                    if entries(ui, snapshot, candidates, &state.query, &mut state.selected) {
                        state.error = None;
                    }
                }
            };
            if compact {
                contents(ui);
            } else {
                widgets::dialog::body(ui, "project-components", contents);
            }
            if let Some(error) = &state.error {
                ui.colored_label(theme::ERROR.color(), error);
            }
            actions = widgets::dialog::Footer {
                accept: review_label,
                enabled: state.selected.is_some(),
                dismiss: "Cancel",
                remove: None,
            }
            .show(ui);
        });
    if !open || actions.dismiss {
        return;
    }
    if actions.accept
        && let (Contents::Ready(snapshot), Some(index)) = (&state.contents, state.selected)
    {
        match review(editor, &state, snapshot, &snapshot.components[index]) {
            Ok(()) => return,
            Err(error) => state.error = Some(error),
        }
    }
    editor.assembly.project_picker = Some(state);
}

fn entries(
    ui: &mut egui::Ui,
    snapshot: &Snapshot,
    candidates: &Candidates,
    query: &str,
    selected: &mut Option<usize>,
) -> bool {
    let previous = *selected;
    let query = query.trim().to_lowercase();
    let matches = |entry: &Entry| {
        entry.name.to_lowercase().contains(&query) || entry.detail.to_lowercase().contains(&query)
    };
    if selected.is_some_and(|index| !matches(&snapshot.components[index])) {
        *selected = None;
    }
    let mut found = false;
    for (index, entry) in snapshot
        .components
        .iter()
        .enumerate()
        .filter(|(_, entry)| matches(entry))
    {
        found = true;
        ui.push_id(index, |ui| {
            widgets::choice_card::SelectionRow {
                title: &entry.name,
                subtitle: if matches!(candidates, Candidates::EditableCopy(_)) {
                    "Editable Project copy"
                } else {
                    &entry.detail
                },
                detail: "",
                icon: Some(if entry.alias.is_some() {
                    Icon::Folder
                } else {
                    Icon::Hardware
                }),
                enabled: true,
            }
            .select_value(ui, selected, Some(index))
            .on_hover_text(entry.path.display().to_string());
        });
    }
    if !found {
        let message = if snapshot.components.is_empty() {
            match candidates {
                Candidates::Any => "This Project has no available Components.",
                Candidates::EditableCopy(_) => {
                    "Create an editable copy of this Library Component to keep its direct Solid attachments."
                }
                Candidates::DetachFirst => {
                    "Detach this Component before replacing it. You can reconnect the new bodies after placement."
                }
            }
        } else {
            "No Components match this search."
        };
        ui.weak(message);
    }
    if !snapshot.unavailable.is_empty() {
        ui.collapsing("Unavailable Project entries", |ui| {
            for error in &snapshot.unavailable {
                ui.weak(error);
            }
        });
    }
    previous != *selected
}

fn review(
    editor: &mut Editor,
    state: &State,
    snapshot: &Snapshot,
    entry: &Entry,
) -> Result<(), String> {
    if !editor.editable()
        || editor.active.as_ref() != Some(&state.owner)
        || editor.occurrence != state.occurrence
        || editor
            .document()
            .is_none_or(|document| document.digest() != state.owner_revision)
        || editor.edit_in_progress()
    {
        return Err("The destination changed. Reopen the Project Component picker.".into());
    }
    let project = &snapshot.project;
    if project::directory(&state.owner) != project.manifest.parent()
        || project::revision(&project.manifest)? != project.revision
    {
        return Err("The saved Project changed. Reopen the Project Component picker.".into());
    }
    if entry.path.canonicalize().ok().as_ref() != Some(&entry.path) {
        return Err("The Component source changed. Reopen the Project Component picker.".into());
    }
    if let Some(selection) = &state.replacement {
        return replacement::begin(
            editor,
            ComponentReplacementRequest {
                manifest: project.manifest.clone(),
                manifest_revision: project.revision,
                owner: state.owner.clone(),
                owner_revision: state.owner_revision,
                id: selection.id.clone(),
                target: entry.path.clone(),
                target_revision: entry.revision,
                alias: entry.alias.clone(),
            },
            selection.current_name.clone(),
            entry.name.clone(),
        );
    }
    placement::begin_project_review(
        editor,
        entry.path.clone(),
        entry.alias.clone(),
        project.manifest.clone(),
        project.revision,
        entry.revision,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::DocumentSession;
    use phoxal::model::identity::ObjectId;

    #[test]
    fn placement_and_replacement_can_close_clean_inspection_but_preserve_pending_edits() {
        let folder = tempfile::tempdir().unwrap();
        let manifest = folder.path().join("project.xml");
        std::fs::write(&manifest, r#"<project schema="1" uid="uid://i5duor2hi5duor2hi5duor2hi4" name="Replacement" entry="system.xml"><definition path="system.xml"/><definition path="component.xml"/></project>"#).unwrap();
        std::fs::write(folder.path().join("system.xml"), r#"<system schema="1" uid="uid://jrgeytcmjrgeytcmjrgeytcmjq"><include id="base" label="Base" ownership="owned" path="component.xml"/></system>"#).unwrap();
        std::fs::write(folder.path().join("component.xml"), r#"<component schema="1" uid="uid://jbeeqscijbeeqscijbeeqscija"><solid id="part" geometry="box" size="0.2 0.2 0.2"/></component>"#).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&manifest).unwrap());
        let child = InstanceId::new("base").unwrap();
        crate::assembly_ui::occurrence_properties(&mut editor, &ObjectId::new("base").unwrap());

        assert!(can_replace(&editor, &child));
        assert!(available(&editor));
        let form = editor.assembly.occurrence.as_mut().unwrap();
        form.name = "Edited".into();
        assert!(!can_replace(&editor, &child));
        assert!(!available(&editor));
        open(&mut editor);
        replace(&mut editor, &child);
        crate::assembly_ui::named_connection(&mut editor);
        assert!(editor.assembly.project_picker.is_none());
        assert!(editor.assembly.named.is_none());
        assert_eq!(editor.assembly.occurrence.as_ref().unwrap().name, "Edited");

        editor.assembly.occurrence.as_mut().unwrap().name = "Base".into();
        editor.error = None;
        open(&mut editor);
        assert!(editor.assembly.project_picker.is_some());
        assert!(editor.assembly.occurrence.is_none());
        assert!(crate::assembly_ui::escape_placement(&mut editor));
        crate::assembly_ui::occurrence_properties(&mut editor, &ObjectId::new("base").unwrap());
        replace(&mut editor, &child);
        assert!(editor.assembly.project_picker.is_some());
        assert!(editor.assembly.occurrence.is_none());
    }
}
