//! Inspect authored GPIO routes and export a review request from the saved System.
use std::{
    collections::BTreeMap,
    io::Write as _,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use egui_extras::{Column, TableBuilder};
use phoxal::model::identity::{InstanceId, SourceDigest};

use super::{Editor, Icon, egui, heading, theme, widgets};
use crate::{
    file_io::FileStamp,
    powered::build::{hardware::gpio_requirements, settings},
    preparation::Job,
    resolution::{self, Overlay, ResolvedRoot},
    source::InterfaceKind,
};

const DEFAULT_FILENAME: &str = "gpio-requirements.json";
const STALE: &str = "The System source changed. Review the current wiring before exporting again.";

#[derive(Default)]
pub(in crate::workbench::develop) struct GpioRequirements {
    view: Option<View>,
    export: Option<Export>,
    feedback: Option<Feedback>,
}

struct View {
    checked_revision: u64,
    inputs: Sources,
    rows: Vec<Row>,
    pending: Option<Job<Inspection>>,
    result: Option<Result<Arc<Inspection>, String>>,
}

struct Sources {
    definitions: Overlay,
    manifests: BTreeMap<PathBuf, SourceDigest>,
}

impl Sources {
    fn capture(root: &ResolvedRoot) -> Self {
        Self {
            definitions: root
                .definitions
                .iter()
                .map(|(path, source)| (path.clone(), source.document.clone()))
                .collect(),
            manifests: root.project_manifests.clone(),
        }
    }

    fn matches(&self, root: &ResolvedRoot) -> bool {
        self.definitions.len() == root.definitions.len()
            && self.manifests == root.project_manifests
            && self.definitions.iter().all(|(path, captured)| {
                root.definitions.get(path).is_some_and(|source| {
                    Arc::ptr_eq(captured, &source.document)
                        || captured.source() == source.document.source()
                })
            })
    }
}

struct Row {
    requirement: String,
    interfaces: Option<String>,
}

struct Inspection {
    system: PathBuf,
    sources: Sources,
    routes: BTreeMap<String, String>,
}

enum Export {
    Choosing {
        snapshot: Arc<Inspection>,
        dialog: Job<Option<PathBuf>>,
    },
    Writing(Job<PathBuf>),
}

enum Feedback {
    Saved(PathBuf),
    Error(String),
}

impl View {
    fn start(root: &ResolvedRoot, system: &Path, scope: &[InstanceId], revision: u64) -> Self {
        let mut rows = Vec::new();
        for occurrence in &root.occurrences {
            let Some(relative) = occurrence.path.instances.strip_prefix(scope) else {
                continue;
            };
            let source = &root.definitions[&occurrence.source].document;
            let Some(driver) = source
                .definition()
                .integration()
                .and_then(|i| i.driver.as_ref())
            else {
                continue;
            };
            for resource in &driver.hardware_requirements {
                if resource.kind == InterfaceKind::Gpio {
                    rows.push(Row {
                        requirement: relative
                            .iter()
                            .map(|id| id.as_str())
                            .chain(std::iter::once(resource.id.as_str()))
                            .collect::<Vec<_>>()
                            .join("/"),
                        interfaces: None,
                    });
                }
            }
        }
        rows.sort_unstable_by(|a, b| a.requirement.cmp(&b.requirement));
        let inputs = Sources::capture(root);
        let pending = (!rows.is_empty()).then(|| {
            let system = system.to_owned();
            let direct = (root.entry == system).then(|| root.clone());
            let overlay = inputs.definitions.clone();
            Job::spawn(move |_| {
                let root = match direct {
                    Some(root) => root,
                    None => resolution::resolve_with(&system, &overlay)?,
                };
                let request = gpio_requirements(&root)?;
                let routes = request
                    .requirements
                    .into_iter()
                    .map(|mut needed| {
                        needed.occurrence.push(needed.requirement);
                        (needed.occurrence.join("/"), needed.interfaces.join(", "))
                    })
                    .collect();
                Ok(Inspection {
                    system,
                    sources: Sources::capture(&root),
                    routes,
                })
            })
        });
        Self {
            checked_revision: revision,
            inputs,
            rows,
            pending,
            result: None,
        }
    }

    fn poll(&mut self) {
        let Some(result) = self.pending.as_mut().and_then(Job::poll) else {
            return;
        };
        self.pending = None;
        if let Ok(inspection) = &result {
            for row in &mut self.rows {
                row.interfaces = inspection.routes.get(&row.requirement).cloned();
            }
        }
        self.result = Some(result.map(Arc::new));
    }
}

impl Inspection {
    fn write(&self, path: PathBuf, cancel: &AtomicBool) -> Result<PathBuf, String> {
        let destination = Destination::capture(path)?;
        let path = &destination.path;
        let root = self.read_saved()?;
        if root.definitions.contains_key(path)
            || root.project_manifests.contains_key(path)
            || root.assets.contains(path)
        {
            return Err(
                "Choose a separate JSON file outside the System's source and assets.".into(),
            );
        }
        settings::validate_source(&root)?;
        let bytes = gpio_requirements(&root)?.to_json()?;
        let saved = (|| {
            let mut file =
                tempfile::NamedTempFile::new_in(path.parent().expect("chosen directory"))?;
            file.write_all(&bytes)?;
            file.as_file().sync_all()?;
            Ok::<_, std::io::Error>(file)
        })()
        .map_err(|error| format!("{}: {error}", path.display()))?;
        self.read_saved()?;
        if cancel.load(Ordering::Acquire) {
            return Err("GPIO requirements export canceled.".into());
        }
        destination.publish(saved)
    }

    fn read_saved(&self) -> Result<ResolvedRoot, String> {
        let root = resolution::resolve(&self.system)?;
        if root.entry != self.system || !self.sources.matches(&root) {
            return Err(STALE.into());
        }
        Ok(root)
    }
}

struct Destination {
    path: PathBuf,
    original: Option<FileStamp>,
}

impl Destination {
    fn capture(mut path: PathBuf) -> Result<Self, String> {
        let add_extension = path.extension().is_none();
        match path.extension() {
            None => {
                path.set_extension("json");
            }
            Some(extension) if extension.eq_ignore_ascii_case("json") => {}
            Some(_) => return Err("Use a .json filename for the GPIO requirements file.".into()),
        }
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let directory = parent
            .canonicalize()
            .map_err(|error| format!("{}: {error}", parent.display()))?;
        let path = directory.join(path.file_name().ok_or("Choose a JSON filename.")?);
        let original = match path.symlink_metadata() {
            Ok(_) if add_extension => {
                return Err(format!(
                    "{} already exists. Choose its full .json filename to replace it.",
                    path.display()
                ));
            }
            Ok(_) => Some(
                FileStamp::read(&path)
                    .ok_or_else(|| format!("{}: Choose an ordinary JSON file.", path.display()))?,
            ),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        Ok(Self { path, original })
    }

    fn publish(self, file: tempfile::NamedTempFile) -> Result<PathBuf, String> {
        let result = if let Some(original) = self.original {
            if FileStamp::read(&self.path) != Some(original) {
                return Err("The export destination changed. Choose it again.".into());
            }
            // The native save panel confirmed replacing this existing file.
            file.persist(&self.path)
        } else {
            file.persist_noclobber(&self.path)
        };
        result.map_err(|error| format!("{}: {}", self.path.display(), error.error))?;
        Ok(self.path)
    }
}

fn blocked(editor: &Editor) -> Option<&'static str> {
    if crate::try_system::active(editor) {
        Some("Open the saved System to export its GPIO requirements.")
    } else if editor.activity.develop.cable.is_some()
        || editor.has_unapplied_editor_draft()
        || editor.edit_in_progress_except_occurrence_inspection()
    {
        Some("Apply or cancel the current edit before exporting.")
    } else if editor.source_dirty() {
        Some("Save the System changes before exporting.")
    } else {
        None
    }
}

impl GpioRequirements {
    fn choose_result(
        &mut self,
        result: Result<Option<PathBuf>, String>,
        snapshot: Arc<Inspection>,
        can_export: bool,
    ) {
        match result {
            Ok(None) => {}
            Ok(Some(path)) if can_export => {
                self.export = Some(Export::Writing(Job::spawn(move |cancel| {
                    snapshot.write(path, &cancel)
                })));
            }
            Ok(Some(_)) => self.feedback = Some(Feedback::Error(STALE.into())),
            Err(error) => self.feedback = Some(Feedback::Error(error)),
        }
    }

    fn poll(&mut self, blocked: bool) {
        match &mut self.export {
            Some(Export::Choosing { snapshot, dialog }) => {
                let Some(result) = dialog.poll() else {
                    return;
                };
                let snapshot = snapshot.clone();
                let current = self
                    .view
                    .as_ref()
                    .and_then(|view| view.result.as_ref()?.as_ref().ok())
                    .is_some_and(|inspection| Arc::ptr_eq(inspection, &snapshot));
                self.export = None;
                self.choose_result(result, snapshot, current && !blocked);
            }
            Some(Export::Writing(job)) => {
                let Some(result) = job.poll() else {
                    return;
                };
                self.export = None;
                self.feedback = Some(match result {
                    Ok(path) => Feedback::Saved(path),
                    Err(error) => Feedback::Error(error),
                });
            }
            None => {}
        }
    }
}

pub(super) fn show(ui: &mut egui::Ui, editor: &mut Editor) {
    let Some((root, system)) = editor.resolved.as_ref().zip(editor.active.as_deref()) else {
        return;
    };
    let blocked = blocked(editor);
    let state = &mut editor.activity.develop.gpio;
    let refresh = match state.view.as_mut() {
        Some(view) if view.checked_revision != editor.revision => {
            view.checked_revision = editor.revision;
            !view.inputs.matches(root)
        }
        Some(_) => false,
        None => true,
    };
    if refresh {
        state.view = Some(View::start(
            root,
            system,
            &editor.occurrence,
            editor.revision,
        ));
        state.feedback = None;
    }
    let view = state.view.as_mut().expect("initialized GPIO view");
    view.poll();
    state.poll(blocked.is_some());
    let view = state.view.as_ref().expect("initialized GPIO view");
    if view.rows.is_empty() && state.feedback.is_none() && state.export.is_none() {
        return;
    }

    ui.add_space(theme::SECTION_GAP);
    ui.separator();
    let action = "Export GPIO requirements…";
    let snapshot = view.result.as_ref().and_then(|result| result.as_ref().ok());
    let enabled = snapshot.is_some() && state.export.is_none() && blocked.is_none();
    let clicked = ui
        .horizontal_wrapped(|ui| {
            heading(ui, "GPIO requirements");
            let export = |ui: &mut egui::Ui| {
                widgets::button::icon_action(
                    ui,
                    Icon::Save,
                    action,
                    widgets::Action::Ordinary,
                    enabled,
                )
                .on_hover_text("Save the authored GPIO routes as a JSON review request.")
                .clicked()
            };
            let width = widgets::button::icon_action_size(ui, action).x;
            if ui.available_width() >= width {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), export)
                    .inner
            } else {
                export(ui)
            }
        })
        .inner;
    if clicked && let Some(snapshot) = snapshot {
        state.feedback = None;
        state.export = Some(Export::Choosing {
            snapshot: snapshot.clone(),
            dialog: crate::dialogs::save_file(
                "Export GPIO requirements",
                "JSON",
                &["json"],
                DEFAULT_FILENAME,
            ),
        });
    }
    show_rows(ui, view);
    if let Some(reason) = blocked {
        ui.weak(reason);
    }
    if let Some(Err(detail)) = &view.result {
        ui.label(detail.lines().next().unwrap_or(detail))
            .on_hover_text(detail);
    }
    if matches!(state.export, Some(Export::Writing(_))) {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Writing GPIO requirements…");
        });
    }
    match &state.feedback {
        Some(Feedback::Saved(path)) => {
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy();
            ui.colored_label(theme::SUCCESS.color(), format!("Saved {name}"))
                .on_hover_text(path.display().to_string());
        }
        Some(Feedback::Error(error)) => {
            ui.colored_label(theme::ERROR.color(), error);
        }
        None => {}
    }
}

fn show_rows(ui: &mut egui::Ui, view: &View) {
    if view.rows.is_empty() {
        return;
    }
    TableBuilder::new(ui)
        .id_salt("hardware-gpio-requirements")
        .max_scroll_height(180.)
        .auto_shrink([false, true])
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .column(Column::remainder().clip(true))
        .column(Column::remainder().clip(true))
        .header(theme::CONTROL_HEIGHT, |mut row| {
            for title in ["Driver requirement", "Host interface"] {
                row.col(|ui| {
                    widgets::inspector::caption(ui, title);
                });
            }
        })
        .body(|body| {
            body.rows(theme::CONTROL_HEIGHT, view.rows.len(), |mut row| {
                let entry = &view.rows[row.index()];
                row.col(|ui| {
                    identifier(ui, &entry.requirement);
                });
                row.col(|ui| match &entry.interfaces {
                    Some(interfaces) => identifier(ui, interfaces),
                    None if view.pending.is_some() => {
                        ui.weak("Resolving…");
                    }
                    None => {
                        ui.weak("Unavailable");
                    }
                });
            });
        });
}

fn identifier(ui: &mut egui::Ui, path: &str) {
    ui.add(egui::Label::new(egui::RichText::new(path).monospace()).truncate())
        .on_hover_text(path);
}

#[cfg(test)]
mod tests {
    use std::fs;

    use phoxal_host::gpio_review::Request;

    use super::*;

    fn led_system() -> ResolvedRoot {
        resolution::resolve(crate::test_data::path(
            "examples/hardware-benches/gpio-led-bench/system.xml",
        ))
        .unwrap()
    }

    fn inspection(root: &ResolvedRoot) -> Inspection {
        Inspection {
            system: root.entry.clone(),
            sources: Sources::capture(root),
            routes: BTreeMap::new(),
        }
    }

    #[test]
    fn gpio_export_replaces_confirmed_json_and_preserves_it_on_stale_source() {
        let mut root = led_system();
        let source = fs::read(&root.entry).unwrap();
        let directory = tempfile::tempdir().unwrap();
        let output = directory.path().join(DEFAULT_FILENAME);
        fs::write(&output, b"{}\n").unwrap();
        let cancel = AtomicBool::new(false);
        let path = inspection(&root).write(output.clone(), &cancel).unwrap();
        assert_eq!(path, output.canonicalize().unwrap());
        let written = fs::read(&path).unwrap();
        let request = Request::from_json(&written).unwrap();
        assert_eq!(request.host, "computer/cpu");
        assert_eq!(request.requirements[0].interfaces, ["computer/gpio"]);
        assert_eq!(request.requirements[0].occurrence, ["indicator"]);
        let extensionless = path.with_extension("");
        assert!(inspection(&root).write(extensionless, &cancel).is_err());
        assert_eq!(fs::read(&path).unwrap(), written);

        let host = root
            .definitions
            .iter_mut()
            .find(|(path, _)| path.ends_with("components/host/component.xml"))
            .map(|(_, host)| host)
            .unwrap();
        let newer = host
            .document
            .source()
            .replace("Application Host", "New Host");
        host.document = Arc::new(crate::source::SourceDocument::parse(&newer).unwrap());
        let error = inspection(&root).write(output, &cancel).unwrap_err();
        assert_eq!(error, STALE);
        assert_eq!(fs::read(&path).unwrap(), written);
        assert_eq!(fs::read(&root.entry).unwrap(), source);
    }

    #[test]
    fn gpio_export_cancel_or_destination_error_does_not_publish() {
        let root = led_system();
        let snapshot = Arc::new(inspection(&root));
        let mut state = GpioRequirements::default();
        state.choose_result(Ok(None), snapshot.clone(), true);
        assert!(state.export.is_none() && state.feedback.is_none());

        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join(DEFAULT_FILENAME);
        state.choose_result(Ok(Some(file.clone())), snapshot.clone(), false);
        assert!(matches!(state.feedback, Some(Feedback::Error(ref detail)) if detail == STALE));
        assert!(!file.exists());

        fs::create_dir(&file).unwrap();
        let error = snapshot
            .write(file.clone(), &AtomicBool::new(false))
            .unwrap_err();
        assert!(error.contains("Choose an ordinary JSON file"), "{error}");
        assert!(file.is_dir());
        let cancelled = directory.path().join("cancelled.json");
        assert!(
            snapshot
                .write(cancelled.clone(), &AtomicBool::new(true))
                .is_err()
        );
        assert!(!cancelled.exists());

        let link = directory.path().join("source.json");
        std::os::unix::fs::symlink(&root.entry, &link).unwrap();
        let original = fs::read(&root.entry).unwrap();
        assert!(
            snapshot
                .write(link.clone(), &AtomicBool::new(false))
                .is_err()
        );
        assert!(link.symlink_metadata().unwrap().file_type().is_symlink());
        assert_eq!(fs::read(&root.entry).unwrap(), original);
    }
}
