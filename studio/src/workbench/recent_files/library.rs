//! File discovery and organization. DocumentSession owns source edits and copies.
use super::*;
use crate::documents::{CopyPlan, DocumentSession};
use phoxal::model::identity::DefinitionUid;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) enum Picker {
    Locate(PathBuf),
    Scan,
    Destination,
}
pub(super) struct Scan {
    folder: PathBuf,
    entries: Vec<(PathBuf, Entry, bool)>,
    warning: Option<String>,
}
pub(super) enum Task {
    RemoveMissing(Vec<PathBuf>),
    Rename {
        session: Box<DocumentSession>,
        name: String,
        error: Option<String>,
    },
    Tags {
        path: PathBuf,
        draft: tags::Draft,
    },
    Duplicate {
        path: PathBuf,
        destination: String,
        preparing: Option<Job<CopyPlan>>,
        plan: Option<Box<CopyPlan>>,
        error: Option<String>,
        refit: bool,
    },
}
fn save(editor: &mut Editor) {
    if let Err(error) = editor.preferences.save() {
        editor.fail(error);
    }
}
fn read_entry(path: &Path) -> Result<(PathBuf, Entry, bool), String> {
    let source = crate::resolution::read_source(path)?;
    let entry = Entry {
        stamp: EntryStamp {
            source: file_stamp(path),
            manifest: None,
        },
        project_folder: None,
        title: source.header().name.clone(),
        kind: Some(source.kind()),
        available: true,
    };
    Ok((path.to_owned(), entry, true))
}

fn discover_entry(
    path: &Path,
    projects: &mut BTreeMap<PathBuf, Option<(Project, Entry)>>,
) -> Result<(PathBuf, Entry, bool), String> {
    if let Some(folder) = project::directory(path)
        && let Some((project, entry)) = projects.entry(folder.to_owned()).or_insert_with(|| {
            let manifest = folder.join(project::MANIFEST);
            if !manifest.symlink_metadata().ok()?.is_file() {
                return None;
            }
            let project = Project::open(manifest).ok()?;
            let stamp = EntryStamp::read(&project.entry);
            let entry = Entry::for_project(&project, stamp)?;
            Some((project, entry))
        })
        && (path == project.manifest
            || project
                .definitions
                .iter()
                .any(|definition| definition == path))
    {
        return Ok((project.entry.clone(), entry.clone(), true));
    }
    read_entry(path)
}

/// Bounded, cancellable discovery. Directory traversal skips symlinks and never loads dependencies.
fn scan(folder: &Path, cancelled: &AtomicBool) -> Result<Scan, String> {
    let folder = folder.canonicalize().map_err(|e| e.to_string())?;
    let mut pending = vec![(folder.clone(), 0)];
    let mut entries = BTreeMap::new();
    let mut projects = BTreeMap::new();
    let mut visited = 0;
    let mut skipped = 0;
    let mut bounded = false;
    while let Some((folder, depth)) = pending.pop() {
        if cancelled.load(Ordering::Acquire) {
            return Err("Scan cancelled".into());
        }
        let children = match std::fs::read_dir(&folder) {
            Ok(r) => r,
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        for child in children {
            if cancelled.load(Ordering::Acquire) {
                return Err("Scan cancelled".into());
            }
            visited += 1;
            if visited > 20_000 || entries.len() >= 512 {
                bounded = true;
                break;
            }
            let Ok(child) = child else {
                skipped += 1;
                continue;
            };
            let Ok(kind) = child.file_type() else {
                skipped += 1;
                continue;
            };
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                let name = child.file_name();
                let name = name.to_string_lossy();
                if name.starts_with('.') || matches!(name.as_ref(), "target" | "node_modules") {
                    continue;
                }
                if depth < 16 {
                    pending.push((child.path(), depth + 1));
                } else {
                    bounded = true;
                }
            } else if kind.is_file()
                && child.path().extension().is_some_and(|e| e == "xml")
                && let Ok((path, entry, selected)) = discover_entry(&child.path(), &mut projects)
            {
                entries.insert(path, (entry, selected));
            }
        }
        if visited > 20_000 || entries.len() >= 512 {
            break;
        }
    }
    Ok(Scan {
        folder,
        entries: entries.into_iter().map(|(p, (e, s))| (p, e, s)).collect(),
        warning: if bounded || skipped > 0 {
            Some(format!(
                "Search limits: up to 512 items, 20,000 entries and 16 folder levels. {skipped} unreadable entries skipped. Choose a more specific folder if needed."
            ))
        } else {
            None
        },
    })
}
pub(super) fn act(action: Action, state: &mut State, editor: &mut Editor) {
    match action {
        Action::Create(kind) => editor.new_document(kind),
        Action::Recent(path) => {
            let source = state
                .entries
                .get(&path)
                .and_then(|entry| entry.project_folder.as_ref())
                .map_or(path, |folder| folder.join(project::MANIFEST));
            editor.request(Intent::Open(source));
        }
        Action::Reveal(folder) => {
            if let Err(error) = super::super::header::reveal(&folder) {
                editor.fail(format!("Cannot reveal {}: {error}", folder.display()));
            }
        }
        Action::Scan => {
            state.picker = Some((
                Picker::Scan,
                crate::dialogs::pick_folder("Find Projects and standalone files"),
            ));
        }
        Action::Sort => {
            editor.preferences.work_sort = state.sort;
            save(editor);
        }
        Action::Forget(path) => {
            editor.preferences.recents.retain(|p| p != &path);
            editor.preferences.work_metadata.remove(&path);
            state.selected = None;
            state.notice = Some("Removed from the list. Files were kept.".into());
            save(editor);
        }
        Action::Locate(path) => {
            let directory = path.ancestors().skip(1).find(|parent| parent.is_dir());
            let title = format!("Locate {}", state.entries[&path].title);
            let picker = crate::dialogs::pick_source_with_title(&title, directory);
            state.picker = Some((Picker::Locate(path), picker));
        }
        Action::RemoveMissing => {
            let paths: Vec<_> = editor
                .preferences
                .recents
                .iter()
                .filter(|path| !path.is_file())
                .cloned()
                .collect();
            if !paths.is_empty() {
                state.task = Some(Task::RemoveMissing(paths));
            }
        }
        Action::Favorite(path) => {
            let meta = editor.preferences.work_metadata.entry(path).or_default();
            meta.favorite = !meta.favorite;
            save(editor);
        }
        Action::Tags(path) => {
            let draft = tags::Draft::new(&editor.preferences, &path);
            state.task = Some(Task::Tags { path, draft });
        }
        Action::Rename(path) => {
            let result = (|| -> Result<DocumentSession, String> {
                let session = DocumentSession::open(&path)?;
                if crate::state::Recovery::load(session.recovery_key())?.is_some() {
                    return Err("This source has recoverable edits. Open it and resolve recovery before renaming.".into());
                }
                Ok(session)
            })();
            match result {
                Ok(session) => {
                    let name = session.root().header().name.clone();
                    state.task = Some(Task::Rename {
                        session: Box::new(session),
                        name,
                        error: None,
                    });
                }
                Err(e) => editor.fail(e),
            }
        }
        Action::Duplicate(path) => {
            let base = format!(
                "{}-copy",
                path.parent()
                    .and_then(Path::file_name)
                    .unwrap_or_default()
                    .to_string_lossy()
            );
            let parent = path
                .parent()
                .and_then(Path::parent)
                .unwrap_or(Path::new("/"));
            let mut destination = parent.join(&base);
            for index in 2..10_000 {
                if !destination.exists() {
                    break;
                }
                destination = parent.join(format!("{base}-{index}"));
            }
            state.task = Some(Task::Duplicate {
                path,
                destination: destination.display().to_string(),
                preparing: None,
                plan: None,
                error: None,
                refit: false,
            });
        }
    }
}
fn relink(
    editor: &mut Editor,
    state: &mut State,
    previous: &Path,
    selection: &Path,
) -> Result<(), String> {
    let mut preferences = editor.preferences.clone();
    if previous.is_file() || !preferences.recents.iter().any(|path| path == previous) {
        return Err("This entry is no longer missing from Recents.".into());
    }
    let source = selection
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let source = if source.is_dir() {
        source.join(project::MANIFEST)
    } else {
        source
    };
    let (path, entry, _) = discover_entry(&source, &mut BTreeMap::new())?;
    if let Some(previous_metadata) = preferences.work_metadata.remove(previous) {
        let metadata = preferences.work_metadata.entry(path.clone()).or_default();
        let mut previous_metadata = previous_metadata;
        if previous_metadata.last_opened() > metadata.last_opened() {
            std::mem::swap(metadata, &mut previous_metadata);
        }
        metadata.favorite |= previous_metadata.favorite;
        for tag in previous_metadata.tags {
            if !metadata.tags.contains(&tag) {
                metadata.tags.push(tag);
            }
        }
    }
    if preferences.recents.contains(&path) {
        preferences.recents.retain(|recent| recent != previous);
    } else if let Some(recent) = preferences
        .recents
        .iter_mut()
        .find(|recent| *recent == previous)
    {
        *recent = path.clone();
    }
    preferences
        .work_metadata
        .entry(path.clone())
        .or_default()
        .last_title = Some(entry.title.clone());
    preferences.save()?;
    editor.preferences = preferences;
    state.availability = Availability::All;
    state.search.clear();
    state.notice = Some(format!("Location updated for {}.", entry.title));
    state.selected = Some(path);
    Ok(())
}

fn remove_missing(paths: &[PathBuf], state: &mut State, editor: &mut Editor) {
    editor
        .preferences
        .recents
        .retain(|path| !paths.contains(path) || path.is_file());
    editor
        .preferences
        .work_metadata
        .retain(|path, _| editor.preferences.recents.contains(path));
    state.notice = Some("Missing entries removed from Recents. Files were kept.".into());
    save(editor);
}

pub(super) fn poll(state: &mut State, editor: &mut Editor) {
    if let Some(result) = state.picker.as_mut().and_then(|(_, job)| job.poll()) {
        let (purpose, _) = state.picker.take().unwrap();
        match result {
            Ok(Some(path)) => match purpose {
                Picker::Locate(previous) => {
                    if let Err(error) = relink(editor, state, &previous, &path) {
                        editor.fail(error);
                    }
                }
                Picker::Scan => state.scan = Some(Job::spawn(move |token| scan(&path, &token))),
                Picker::Destination => {
                    if let Some(Task::Duplicate {
                        destination, plan, ..
                    }) = &mut state.task
                    {
                        let leaf = Path::new(destination)
                            .file_name()
                            .unwrap_or_default()
                            .to_owned();
                        *destination = path.join(leaf).display().to_string();
                        *plan = None;
                    }
                }
            },
            Ok(None) => (),
            Err(e) => editor.fail(e),
        }
    }
    if let Some(result) = state.scan.as_mut().and_then(Job::poll) {
        state.scan = None;
        match result {
            Ok(mut scan) => {
                for (path, entry, selected) in &mut scan.entries {
                    *selected = !editor.preferences.recents.iter().any(|recent| {
                        recent == path
                            || entry.project_folder.as_ref().is_some_and(|folder| {
                                state
                                    .entries
                                    .get(recent)
                                    .and_then(|known| known.project_folder.as_ref())
                                    == Some(folder)
                            })
                    });
                }
                state.found = Some(scan);
            }
            Err(e) => editor.fail(e),
        }
    }
    if let Some(Task::Duplicate {
        preparing,
        plan,
        error,
        refit,
        ..
    }) = &mut state.task
        && let Some(result) = preparing.as_mut().and_then(Job::poll)
    {
        *preparing = None;
        *refit = true;
        match result {
            Ok(p) => *plan = Some(Box::new(p)),
            Err(e) => *error = Some(e),
        }
    }
    if let Some(result) = state.publishing.as_mut().and_then(Job::poll) {
        state.publishing = None;
        match result {
            Ok(path) => {
                editor.preferences.recent(path.clone());
                save(editor);
                state.notice = Some("Independent copy created. Linked sources remain shared; original files were kept.".into());
                state.selected = Some(path);
                state.search.clear();
            }
            Err(e) => editor.fail(e),
        }
    }
}
pub(super) fn dialogs(ctx: &egui::Context, state: &mut State, editor: &mut Editor) {
    if state.scan.is_some() || state.publishing.is_some() {
        let writing = state.publishing.is_some();
        widgets::dialog::show(
            ctx,
            "work-progress",
            if writing {
                "Creating independent copy"
            } else {
                "Finding work in folder"
            },
            |ui| {
                widgets::dialog::header(
                    ui,
                    if writing {
                        Icon::Duplicate
                    } else {
                        Icon::Search
                    },
                    if writing {
                        "Creating independent copy"
                    } else {
                        "Finding work in folder"
                    },
                    "Recents",
                );
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(if writing {
                        "Publishing reviewed files…"
                    } else {
                        "Looking for Projects and standalone files…"
                    });
                });
                if !writing
                    && widgets::action(ui, "Cancel search", widgets::Action::Ordinary, true)
                        .clicked()
                {
                    state.scan = None;
                }
            },
        );
    }
    if let Some(found) = &mut state.found {
        let mut add = false;
        let mut cancel = false;
        let response =
            widgets::dialog::show(ctx, "work-discoveries", "Work found in folder", |ui| {
                widgets::dialog::header(
                    ui,
                    Icon::Search,
                    "Work found in folder",
                    &found.folder.display().to_string(),
                );
                if let Some(warning) = &found.warning {
                    ui.colored_label(theme::WARNING.color(), warning);
                }
                if found.entries.is_empty() {
                    ui.weak("No Projects or standalone Phoxal files found in this folder.");
                    widgets::dialog::footer(ui, |ui| {
                        cancel =
                            widgets::action(ui, "Close", widgets::Action::Ordinary, true).clicked();
                    });
                    return;
                }
                crate::ui::modal::body(ui, "scan-results", |ui| {
                    for (path, entry, selected) in &mut found.entries {
                        ui.push_id(&*path, |ui| {
                            let (location, detail) = entry.project_folder.as_ref().map_or_else(
                                || (path.as_path(), kind_label(entry.kind)),
                                |folder| (folder.as_path(), "Project"),
                            );
                            let relative = location.strip_prefix(&found.folder).unwrap_or(location);
                            let location_label = if relative.as_os_str().is_empty() {
                                "Selected folder".into()
                            } else {
                                relative.display().to_string()
                            };
                            widgets::choice_card::SelectionRow {
                                title: &entry.title,
                                subtitle: &location_label,
                                detail,
                                icon: Some(entry.kind.map_or(Icon::Folder, Icon::definition)),
                                enabled: true,
                            }
                            .show(ui, selected);
                        });
                    }
                });
                let count = found.entries.iter().filter(|(_, _, s)| *s).count();
                let actions =
                    crate::ui::modal::actions(ui, &format!("Add to Recents ({count})"), count > 0);
                add = actions.apply;
                cancel = actions.cancel;
            });
        if add {
            let found = state.found.take().unwrap();
            let mut count = 0;
            for (path, _, selected) in found.entries.into_iter().rev() {
                if selected {
                    editor.preferences.recent(path);
                    count += 1;
                }
            }
            save(editor);
            state.search.clear();
            state.notice = Some(format!("Added {count} to Recents."));
        } else if cancel || response.should_close() {
            state.found = None;
        }
    }
    let Some(mut task) = state.task.take() else {
        return;
    };
    let mut done = false;
    let mut browse = false;
    let mut apply = false;
    let title = match &task {
        Task::RemoveMissing(paths) => {
            let noun = if paths.len() == 1 { "entry" } else { "entries" };
            format!("Remove {} missing {noun} from Recents?", paths.len())
        }
        Task::Rename { .. } => "Rename work".into(),
        Task::Tags { path, .. } => state
            .entries
            .get(path)
            .map(|entry| format!("Tags · {}", entry.title))
            .unwrap_or_else(|| "Manage tags".into()),
        Task::Duplicate { .. } => "Duplicate work".into(),
    };
    let response = widgets::dialog::show(ctx, "work-task", &title, |ui| {
        let icon = match task {
            Task::RemoveMissing(_) => Icon::Close,
            Task::Rename { .. } => Icon::Rename,
            Task::Tags { .. } => Icon::Tags,
            Task::Duplicate { .. } => Icon::Duplicate,
        };
        let subject = match &task {
            Task::RemoveMissing(_) => "Recents",
            Task::Duplicate { path, .. } => state
                .entries
                .get(path)
                .map_or("Work library", |entry| entry.title.as_str()),
            _ => "Work library",
        };
        widgets::dialog::header(ui, icon, &title, subject);
        if let Task::Duplicate { refit, .. } = &mut task
            && std::mem::take(refit)
            && widgets::dialog::is_native(ui.ctx())
        {
            widgets::dialog::refit(ui.ctx());
        }
        widgets::dialog::body(ui, "work-task-form", |ui| match &mut task {
            Task::RemoveMissing(_) => {
                ui.label("Files on disk are kept.");
            }
            Task::Rename {
                session,
                name,
                error,
            } => {
                widgets::text_field::labeled(ui, "Name", name);
                ui.add_space(16.);
                widgets::text_field::read_only(
                    ui,
                    "Location",
                    &session.entry.display().to_string(),
                );
                ui.add_space(12.);
                ui.weak(
                    "Changes the authored name. Folder paths, identities and links stay the same.",
                );
                if let Some(e) = error {
                    ui.colored_label(theme::ERROR.color(), &*e);
                }
            }
            Task::Tags { draft, .. } => draft.show(ui),
            Task::Duplicate {
                destination,
                preparing,
                plan,
                error,
                ..
            } => {
                if let Some(preview) = plan.as_ref() {
                    let definitions = preview.definitions();
                    let files = preview.file_count();
                    ui.label(format!(
                        "{definitions} {} · {files} {} · {} KiB",
                        if definitions == 1 {
                            "definition"
                        } else {
                            "definitions"
                        },
                        if files == 1 { "file" } else { "files" },
                        preview.byte_count().div_ceil(1024)
                    ));
                    let folder = preview.destination();
                    ui.label("New folder");
                    widgets::destination::show(ui, folder, folder.parent().unwrap_or(folder));
                    ui.add_space(12.);
                    ui.label("The copy has its own definitions and files.");
                    if !preview.external_references().is_empty() {
                        widgets::dialog::disclosure(
                            ui,
                            &format!("Shared sources ({})", preview.external_references().len()),
                            ui.id().with("duplicate-shared-sources"),
                            false,
                            |ui| {
                                ui.weak("Changes to these sources affect both the original and the copy.");
                                for path in preview.external_references() {
                                    ui.add(egui::Label::new(path.display().to_string()).wrap());
                                }
                            },
                        );
                    }
                    if widgets::action(ui, "Edit destination", widgets::Action::Ordinary, true)
                        .clicked()
                    {
                        *plan = None;
                        if widgets::dialog::is_native(ui.ctx()) {
                            widgets::dialog::refit(ui.ctx());
                        }
                    }
                } else {
                    let label = ui.label("New folder");
                    let field = widgets::text_field::with_action(ui, destination, "Browse…");
                    field.field.labelled_by(label.id);
                    browse = field.action.clicked();
                    ui.add_space(12.);
                    ui.weak(
                        "Review the owned source and linked dependencies before creating the copy.",
                    );
                    if preparing.is_some() {
                        ui.spinner();
                    }
                }
                if let Some(e) = error {
                    ui.colored_label(theme::ERROR.color(), &*e);
                }
            }
        });
        let (label, enabled) = match &task {
            Task::RemoveMissing(_) => ("Remove from Recents", true),
            Task::Rename { name, .. } => ("Rename", !name.trim().is_empty()),
            Task::Tags { draft, .. } => ("Save tags", draft.ready()),
            Task::Duplicate {
                preparing, plan, ..
            } => (
                if plan.is_some() {
                    "Create reviewed copy"
                } else {
                    "Review copy"
                },
                preparing.is_none() && state.picker.is_none(),
            ),
        };
        let actions = crate::ui::modal::actions(ui, label, enabled);
        apply = actions.apply;
        done = actions.cancel;
    });
    if apply {
        match &mut task {
            Task::RemoveMissing(paths) => {
                remove_missing(paths, state, editor);
                done = true;
            }
            Task::Rename {
                session,
                name,
                error,
            } => {
                let path = session.entry.clone();
                match session
                    .apply(&path, &[Edit::RenameRoot(name.trim().into())])
                    .and_then(|_| session.save())
                {
                    Ok(()) => {
                        done = true;
                        state.entries.remove(&path);
                        editor
                            .preferences
                            .work_metadata
                            .entry(path)
                            .or_default()
                            .last_title = Some(session.root().header().name.clone());
                        save(editor);
                        state.notice =
                            Some("Authored name updated. Folder and links were kept.".into());
                    }
                    Err(e) => *error = Some(e),
                }
            }
            Task::Tags { path, draft } => match draft.commit(&mut editor.preferences, path) {
                Ok(()) => done = true,
                Err(e) => draft.error = Some(e),
            },
            Task::Duplicate {
                path,
                destination,
                preparing,
                plan,
                error,
                ..
            } => {
                if let Some(plan) = plan.take() {
                    state.publishing = Some(Job::spawn(move |_| {
                        plan.publish()
                            .map(|published| published.entry().to_path_buf())
                    }));
                    done = true;
                } else {
                    let path = path.clone();
                    let destination = PathBuf::from(&*destination);
                    *preparing = Some(Job::spawn(move |_| {
                        let mut session = DocumentSession::open(&path)?;
                        if crate::state::Recovery::load(session.recovery_key())?.is_some() {
                            return Err("Open the source and resolve its recoverable edits before duplicating.".into());
                        }
                        let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes())
                            .map_err(|e| e.to_string())?;
                        session.plan_extract(&path, &destination, uid)
                    }));
                    *error = None;
                }
            }
        }
    }
    if !done && !response.should_close() {
        state.task = Some(task);
    } else {
        widgets::dialog::close(ctx, "work-task");
    }
    if browse {
        state.picker = Some((
            Picker::Destination,
            crate::dialogs::pick_folder("Choose parent folder for the copy"),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(folder: &Path, kind: Kind, name: &str, uid: u8) -> PathBuf {
        std::fs::create_dir_all(folder).unwrap();
        let mut session = DocumentSession::create(
            folder,
            kind,
            DefinitionUid::from_bytes([uid; 16]).unwrap(),
            name,
        )
        .unwrap();
        session.save().unwrap();
        session.entry
    }
    fn editor() -> (tempfile::TempDir, Editor) {
        let temp = tempfile::tempdir().unwrap();
        let path = fixture(temp.path(), Kind::System, "Existing", 1);
        let mut editor = Editor::testing(DocumentSession::open(path).unwrap());
        editor.execute(Intent::Close).unwrap();
        editor.preferences = Default::default();
        (temp, editor)
    }
    #[test]
    fn recent_files_scan_is_inert_bounded_cancellable_and_skips_caches_and_symlinks() {
        let temp = tempfile::tempdir().unwrap();
        let path = fixture(&temp.path().join("arm"), Kind::System, "Arm", 2);
        let scene = fixture(&temp.path().join("world"), Kind::Scene, "World", 3);
        // Discovery reads only this source; its deliberately missing include is not resolved.
        std::fs::write(temp.path().join("system.xml"), format!("<system schema=\"1\" uid=\"{}\" name=\"Unresolved\"><include id=\"missing\" ownership=\"external\" path=\"missing.xml\"/></system>", DefinitionUid::from_bytes([4;16]).unwrap())).unwrap();
        let original = std::fs::read(&path).unwrap();
        fixture(&temp.path().join("target"), Kind::System, "Ignored", 5);
        std::fs::write(temp.path().join("bad.xml"), "<invalid/>").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(temp.path(), temp.path().join("cycle")).unwrap();
        let found = scan(temp.path(), &AtomicBool::new(false)).unwrap();
        assert_eq!(found.entries.len(), 3);
        assert!(found.entries.iter().any(|(p, _, _)| p == &scene));
        assert!(
            found
                .entries
                .iter()
                .any(|(_, e, _)| e.title == "Unresolved")
        );
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert!(!path.parent().unwrap().join(".phoxal").exists());
        assert!(scan(temp.path(), &AtomicBool::new(true)).is_err());
    }

    #[test]
    fn recent_files_discovery_lists_a_project_once_alongside_standalone_files() {
        let temp = tempfile::tempdir().unwrap();
        let project_folder = temp.path().join("field-robot");
        let system = fixture(&project_folder, Kind::System, "Drive System", 2);
        let component = fixture(&project_folder.join("camera"), Kind::Component, "Camera", 3);
        let scene = fixture(&temp.path().join("floor"), Kind::Scene, "Test Floor", 4);
        std::fs::write(
            project_folder.join(project::MANIFEST),
            format!(
                r#"<project schema="1" uid="{}" name="Field Robot" entry="system.xml">
                    <definition path="system.xml"/>
                    <definition path="camera/component.xml"/>
                </project>"#,
                DefinitionUid::from_bytes([6; 16]).unwrap()
            ),
        )
        .unwrap();
        let found = scan(temp.path(), &AtomicBool::new(false)).unwrap();
        assert_eq!(found.entries.len(), 2);
        let (_, project, _) = found
            .entries
            .iter()
            .find(|(path, _, _)| path == &system)
            .unwrap();
        assert_eq!(project.title, "Field Robot");
        assert_eq!(project.project_folder.as_deref(), system.parent());
        assert!(
            found
                .entries
                .iter()
                .any(|(path, entry, _)| path == &scene && entry.project_folder.is_none())
        );
        assert!(!found.entries.iter().any(|(path, _, _)| path == &component));
    }

    #[test]
    fn recent_files_scan_reports_a_partial_result_when_its_document_bound_is_reached() {
        let temp = tempfile::tempdir().unwrap();
        let text = format!(
            "<system schema=\"1\" uid=\"{}\" name=\"Part\"/>",
            DefinitionUid::from_bytes([2; 16]).unwrap()
        );
        for index in 0..513 {
            std::fs::write(temp.path().join(format!("part-{index}.xml")), &text).unwrap();
        }
        let found = scan(temp.path(), &AtomicBool::new(false)).unwrap();
        assert_eq!(found.entries.len(), 512);
        assert!(found.warning.as_ref().unwrap().contains("512 items"));
    }
    #[test]
    fn recent_files_organization_persists_and_removal_never_deletes_source() {
        let (temp, mut editor) = editor();
        let path = temp.path().join("system.xml");
        let bytes = std::fs::read(&path).unwrap();
        let mut state = State::default();
        let (path, _, _) = read_entry(&path).unwrap();
        editor.preferences.recent(path.clone());
        editor.preferences.recent(path.clone());
        assert_eq!(editor.preferences.recents.len(), 1);
        act(Action::Favorite(path.clone()), &mut state, &mut editor);
        editor
            .preferences
            .work_metadata
            .get_mut(&path)
            .unwrap()
            .tags = vec!["robot".into()];
        editor.preferences.work_sort = WorkSort::Name;
        let restored: crate::state::Preferences =
            serde_json::from_slice(&serde_json::to_vec(&editor.preferences).unwrap()).unwrap();
        assert_eq!(restored.work_sort.label(), "Name");
        assert!(restored.work_metadata[&path].favorite);
        assert_eq!(restored.work_metadata[&path].tags, ["robot"]);
        let missing = temp.path().join("absent.xml");
        editor.preferences.recent(missing);
        act(Action::RemoveMissing, &mut state, &mut editor);
        let Some(Task::RemoveMissing(paths)) = state.task.take() else {
            panic!("expected confirmation");
        };
        remove_missing(&paths, &mut state, &mut editor);
        assert_eq!(
            editor.preferences.recents.as_slice(),
            std::slice::from_ref(&path)
        );
        act(Action::Forget(path.clone()), &mut state, &mut editor);
        assert!(editor.preferences.recents.is_empty());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert!(editor.session.is_none());
    }
    #[test]
    fn recent_files_locate_replaces_only_the_missing_entry_and_keeps_metadata() {
        let (temp, mut editor) = editor();
        let other = temp.path().join("another-missing.xml");
        let previous = temp.path().join("old/system.xml");
        let replacement = temp.path().join("system.xml").canonicalize().unwrap();
        editor.preferences.recents = vec![other.clone(), previous.clone()];
        editor.preferences.work_metadata.insert(
            previous.clone(),
            serde_json::from_str(r#"{"favorite":true,"tags":["robot"],"opened_at":42}"#).unwrap(),
        );
        let mut state = State {
            availability: Availability::Missing,
            search: "old".into(),
            ..State::default()
        };
        assert!(relink(&mut editor, &mut state, &previous, &other).is_err());
        assert!(state.availability == Availability::Missing);
        assert_eq!(
            editor.preferences.recents,
            [other.clone(), previous.clone()]
        );
        relink(&mut editor, &mut state, &previous, &replacement).unwrap();
        assert_eq!(editor.preferences.recents, [other, replacement.clone()]);
        assert!(state.availability == Availability::All);
        assert!(state.search.is_empty());
        assert_eq!(state.selected.as_ref(), Some(&replacement));
        assert!(!editor.preferences.work_metadata.contains_key(&previous));
        let metadata = &editor.preferences.work_metadata[&replacement];
        assert!(metadata.favorite);
        assert_eq!(metadata.tags, ["robot"]);
        assert_eq!(metadata.last_opened(), Some(42));
        assert!(editor.session.is_none());
    }
    #[test]
    fn recent_files_sort_uses_names_types_modified_times_and_stable_favorites() {
        let temp = tempfile::tempdir().unwrap();
        let a = fixture(&temp.path().join("z"), Kind::System, "Alpha", 2);
        let b = fixture(&temp.path().join("a"), Kind::Scene, "Zulu", 3);
        let mut state = State {
            sort: WorkSort::Name,
            ..Default::default()
        };
        let paths = [b.clone(), a.clone()];
        assert_eq!(ordered(&mut state, &paths), [a.clone(), b.clone()]);
        state.sort = WorkSort::Location;
        assert_eq!(ordered(&mut state, &paths), [b.clone(), a.clone()]);
        state.sort = WorkSort::LastEdited;
        std::fs::File::options()
            .write(true)
            .open(&a)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(50))
            .unwrap();
        assert_eq!(ordered(&mut state, &paths), [b.clone(), a.clone()]);
        state.metadata.entry(a.clone()).or_default().favorite = true;
        assert_eq!(ordered(&mut state, &paths), [a, b]);
    }
    #[test]
    fn recent_files_duplicate_uses_existing_owned_copy_and_preserves_original() {
        let temp = tempfile::tempdir().unwrap();
        let path = fixture(&temp.path().join("original"), Kind::System, "Part", 2);
        let bytes = std::fs::read(&path).unwrap();
        let destination = temp.path().join("copy");
        let mut session = DocumentSession::open(&path).unwrap();
        let plan = session
            .plan_extract(
                &path,
                &destination,
                DefinitionUid::from_bytes([3; 16]).unwrap(),
            )
            .unwrap();
        assert!(!destination.exists());
        let published = plan.publish().unwrap();
        let copy = DocumentSession::open(published.entry()).unwrap();
        assert_ne!(copy.root().header().uid, session.root().header().uid);
        assert_eq!(copy.root().header().name, "Part");
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert!(
            session
                .plan_extract(
                    &path,
                    &destination,
                    DefinitionUid::from_bytes([4; 16]).unwrap()
                )
                .is_err()
        );
    }
    #[test]
    fn recent_files_task_keeps_navigation_and_create_shortcuts_from_discarding_drafts() {
        let (_temp, mut editor) = editor();
        editor.recent_files.task = Some(Task::Tags {
            path: PathBuf::from("example.xml"),
            draft: tags::Draft::new(&editor.preferences, Path::new("example.xml")),
        });
        editor.request(Intent::Close);
        assert!(matches!(editor.pending, Some(Intent::Close)));
        assert!(editor.error.is_none());
        editor.pending = None;
        editor.begin_create(Kind::Scene);
        assert!(editor.new_root.is_none());
        editor.picker(PickerPurpose::Open);
        assert!(editor.picker.is_none());
        assert!(matches!(&editor.recent_files.task, Some(Task::Tags { .. })));
    }
}
