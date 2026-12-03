//! System-owned Driver overrides, keyed by the installed Component occurrence.
use super::*;
use crate::linux_setup::{SetupPlan, Stage};
use crate::powered::build::{LinuxReadiness, driver_settings::Mode};
use crate::preparation::Job;
use phoxal::{
    api::ConfigurationValue, driver::ConfigurationDescription, model::identity::InstanceId,
};
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

struct DriverOccurrence {
    path: RelativeOccurrencePath,
    scope: Vec<InstanceId>,
    source: PathBuf,
    revision: SourceDigest,
    defaults: Option<DriverConfiguration>,
    effective: Option<DriverConfiguration>,
}

pub(super) struct Draft {
    owner: PathBuf,
    revision: SourceDigest,
    path: RelativeOccurrencePath,
    source: PathBuf,
    component_revision: SourceDigest,
    description: Description,
    fields: Fields,
    error: Option<String>,
}

enum Description {
    Setup(Mode, SetupPlan),
    Reading {
        job: Job<Option<ConfigurationDescription>>,
        mode: Mode,
        stage: Arc<Mutex<Option<Stage>>>,
    },
    Ready(Option<ConfigurationDescription>),
    Failed(String),
}

impl Draft {
    pub(super) fn has_changes(&self) -> bool {
        self.fields.has_changes()
    }

    fn describes(&self, row: &DriverOccurrence) -> bool {
        self.path == row.path
            && self.source == row.source
            && self.component_revision == row.revision
    }

    fn read(
        editor: &Editor,
        owner: PathBuf,
        revision: SourceDigest,
        row: &DriverOccurrence,
    ) -> Option<Self> {
        editor.resolved.as_ref()?;
        Some(Self {
            owner,
            revision,
            path: row.path.clone(),
            source: row.source.clone(),
            component_revision: row.revision,
            description: Description::begin(editor, row),
            fields: Fields::default(),
            error: None,
        })
    }
}

impl Description {
    fn begin(editor: &Editor, row: &DriverOccurrence) -> Self {
        let Some(root) = editor.resolved.as_ref() else {
            return Self::Failed("The System is no longer open.".into());
        };
        let mode = match Mode::resolve(root, &row.source, &row.scope) {
            Ok(mode) => mode,
            Err(error) => return Self::Failed(error),
        };
        match mode.readiness() {
            Ok(LinuxReadiness::Ready) => Self::read(editor, &row.source, mode, None),
            Ok(LinuxReadiness::Setup(plan)) => Self::Setup(mode, plan),
            Err(error) => Self::Failed(error),
        }
    }

    fn read(editor: &Editor, source: &Path, mode: Mode, setup: Option<SetupPlan>) -> Self {
        let Some(root) = editor.resolved.clone() else {
            return Self::Failed("The System is no longer open.".into());
        };
        let source = source.to_path_buf();
        let stage = Arc::new(Mutex::new(setup.map(|_| Stage::Preparing)));
        let progress = stage.clone();
        let job = Job::spawn(move |cancel| {
            if let Some(setup) = setup {
                setup.install(&cancel, |stage| {
                    *progress.lock().unwrap_or_else(|error| error.into_inner()) = Some(stage);
                    crate::preparation::wake();
                })?;
                *progress.lock().unwrap_or_else(|error| error.into_inner()) = None;
                crate::preparation::wake();
            }
            mode.read(&root, &source, &cancel)
        });
        Self::Reading { job, mode, stage }
    }
}

fn occurrences(editor: &Editor) -> Vec<DriverOccurrence> {
    let Some(root) = &editor.resolved else {
        return Vec::new();
    };
    root.occurrences
        .iter()
        .filter_map(|occurrence| {
            let relative = occurrence
                .path
                .instances
                .strip_prefix(editor.occurrence.as_slice())?;
            let path = RelativeOccurrencePath::from_instances(relative)?;
            let document = &root.definitions.get(&occurrence.source)?.document;
            let driver = document.definition().integration()?.driver.as_ref()?;
            Some(DriverOccurrence {
                path,
                scope: occurrence.path.instances.clone(),
                source: occurrence.source.clone(),
                revision: document.digest(),
                defaults: driver.configuration.clone(),
                effective: root
                    .driver_configurations
                    .get(&occurrence.path.instances)
                    .cloned(),
            })
        })
        .collect()
}

pub(crate) fn show(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    document: &SourceDocument,
    integration: &Integration,
    selected: &RelativeOccurrencePath,
) {
    let Some(owner) = editor.active.clone() else {
        return;
    };
    let revision = document.digest();
    let rows = occurrences(editor);
    let mut draft = editor.integration.occurrence_driver.take().filter(|draft| {
        draft.owner == owner
            && draft.revision == revision
            && rows.iter().any(|row| draft.describes(row))
            && (draft.path == *selected || draft.has_changes())
    });
    if rows.is_empty() {
        return;
    }

    ui.add_space(theme::GAP);
    let editable = editor.editable() && !editor.edit_in_progress();
    let can_describe = !crate::cache_ui::busy(editor) && !editor.edit_in_progress();
    for row in rows.iter().filter(|row| &row.path == selected) {
        let authored = integration.driver_configurations.get(&row.path);
        ui.push_id(row.path.to_string(), |ui| {
            ui.strong("Driver settings");
            if let Some(mut current) = draft.take_if(|draft| draft.describes(row)) {
                ui.weak(if editable {
                    "Edits apply to this occurrence in the System."
                } else {
                    "System settings · Read-only"
                });
                let close = editor_row(ui, editor, &mut current, row, authored, editable);
                if !close {
                    draft = Some(current);
                }
                return;
            }
            ui.horizontal_wrapped(|ui| {
                ui.weak(if authored.is_some() {
                    "System overrides"
                } else if row.defaults.is_some() {
                    "Component defaults"
                } else {
                    "No overrides"
                });
                let settings = widgets::button::action(
                    ui,
                    if editable { "Review settings…" } else { "View settings…" },
                    widgets::Action::Ordinary,
                    can_describe && draft.is_none(),
                )
                .on_hover_text("Review the settings for this Driver occurrence in the System.");
                let settings = if draft.is_some() {
                    settings.on_disabled_hover_text(
                        "Apply or cancel the open Driver settings before editing another occurrence.",
                    )
                } else {
                    settings
                };
                if settings.clicked() {
                    draft = Draft::read(editor, owner.clone(), revision, row);
                }
            });
        });
    }
    editor.integration.occurrence_driver = draft;
}

fn editor_row(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    draft: &mut Draft,
    row: &DriverOccurrence,
    authored: Option<&DriverConfiguration>,
    editable: bool,
) -> bool {
    if let Description::Reading { job, .. } = &mut draft.description
        && let Some(result) = job.poll()
    {
        draft.description = match result {
            Ok(configuration) => Description::Ready(configuration),
            Err(error) => Description::Failed(error),
        };
    }

    ui.group(|ui| {
        let mut candidate = None;
        match &draft.description {
            Description::Setup(mode, plan) => {
                ui.label("Build tools are needed to read this Driver’s settings.");
                ui.weak(format!(
                    "First-time download · {:.0} MB",
                    plan.build_download_size() as f64 / 1e6
                ));
                if widgets::button::action(
                    ui,
                    "Prepare Build Tools",
                    widgets::Action::Primary,
                    !crate::cache_ui::busy(editor),
                )
                .clicked()
                {
                    draft.description = Description::read(editor, &row.source, *mode, Some(*plan));
                }
            }
            Description::Reading { mode, stage, .. } => {
                let stage = *stage.lock().unwrap_or_else(|error| error.into_inner());
                ui.horizontal_wrapped(|ui| {
                    ui.spinner();
                    ui.label(stage.map_or_else(|| mode.reading_label().into(), Stage::label));
                });
            }
            Description::Failed(error) => {
                ui.colored_label(theme::ERROR.color(), "Couldn’t read Driver settings");
                if !error.contains('\n') {
                    ui.label(error);
                }
            }
            Description::Ready(configuration) => match configuration {
                Some(description) => {
                    match edit_values(ui, &mut draft.fields, description, row, authored, editable) {
                        Ok(configuration) => candidate = configuration,
                        Err(error) => {
                            ui.colored_label(theme::ERROR.color(), error);
                        }
                    }
                }
                None => {
                    ui.label("This Driver has no configurable fields.");
                }
            },
        }
        if let Some(error) = &draft.error {
            ui.colored_label(theme::ERROR.color(), error);
        }

        let close = ui
            .horizontal_wrapped(|ui| {
                let can_reset = editable
                    && authored.is_some()
                    && !matches!(draft.description, Description::Reading { .. });
                let show_apply =
                    editable && matches!(&draft.description, Description::Ready(Some(_)));
                let retry = matches!(draft.description, Description::Failed(_))
                    && widgets::button::action(
                        ui,
                        "Retry",
                        widgets::Action::Ordinary,
                        !crate::cache_ui::busy(editor),
                    )
                    .clicked();
                let apply = show_apply
                    && widgets::button::action(
                        ui,
                        "Apply",
                        widgets::Action::Primary,
                        candidate.is_some(),
                    )
                    .clicked();
                if widgets::button::action(
                    ui,
                    if show_apply
                        || can_reset
                        || matches!(draft.description, Description::Reading { .. })
                    {
                        "Cancel"
                    } else {
                        "Close"
                    },
                    widgets::Action::Ordinary,
                    true,
                )
                .clicked()
                {
                    return true;
                }
                let reset = can_reset
                    && widgets::button::action(
                        ui,
                        "Use Component defaults",
                        widgets::Action::Ordinary,
                        true,
                    )
                    .clicked();
                let edit = if reset {
                    Some(Edit::SetDriverConfiguration {
                        component: row.path.clone(),
                        configuration: None,
                    })
                } else {
                    candidate.filter(|_| apply)
                };
                if let Some(edit) = edit {
                    match editor.apply_to_checked(&draft.owner, &[edit], |_| Ok(())) {
                        Ok(warning) => {
                            if let Some(warning) = warning {
                                editor.fail(warning);
                            }
                            return true;
                        }
                        Err(error) => draft.error = Some(error),
                    }
                }
                if retry {
                    draft.description = Description::begin(editor, row);
                }
                false
            })
            .inner;
        if !close
            && let Description::Failed(error) = &draft.description
            && error.contains('\n')
        {
            widgets::diagnostics::disclosure(ui, "Build details", error);
        }
        close
    })
    .inner
}

/// Resolve the Component default plus existing override against the current Rust contract.
fn edit_values(
    ui: &mut egui::Ui,
    fields: &mut Fields,
    description: &ConfigurationDescription,
    row: &DriverOccurrence,
    authored: Option<&DriverConfiguration>,
    editable: bool,
) -> Result<Option<Edit>, String> {
    let resolve = |values: Option<&DriverConfiguration>, owner: &str| {
        description
            .resolve(
                values.map_or(description.id.as_str(), |config| config.type_id.as_str()),
                values.map_or(&[], |config| config.values.as_slice()),
            )
            .map_err(|error| {
                format!("{owner} does not match this Driver's Rust configuration. {error:?}")
            })
    };
    let defaults = resolve(row.defaults.as_ref(), "Component configuration")?.values;
    let selected = if authored.is_some() {
        let effective = row
            .effective
            .as_ref()
            .ok_or("The System settings are incompatible with the Component configuration.")?;
        resolve(Some(effective), "System settings")?.values
    } else {
        defaults.clone()
    };
    let mut values = Vec::new();
    let mut changed = false;
    ui.add_enabled_ui(editable, |ui| {
        for ((field, default), current) in description.fields.iter().zip(defaults).zip(selected) {
            let value = fields.number_with_spec(
                ui,
                &field.name,
                &field.name.replace('_', " "),
                current,
                (field.unit.as_str(), 1.),
                |spec| spec.hard_range = Some(field.min..=field.max),
            );
            let previous = authored
                .is_some_and(|config| config.values.iter().any(|value| value.name == field.name));
            let origin =
                if row.defaults.as_ref().is_some_and(|config| {
                    config.values.iter().any(|value| value.name == field.name)
                }) {
                    "Component default"
                } else {
                    "Rust default"
                };
            ui.weak(format!("{origin} {default} {}", field.unit));
            changed |= value != current;
            if value != default || (previous && value == current) {
                values.push(ConfigurationValue {
                    name: field.name.clone(),
                    value,
                    unit: field.unit.clone(),
                });
            }
        }
    });
    if !changed || !fields.all_valid() {
        return Ok(None);
    }
    description
        .resolve(&description.id, &values)
        .map_err(|error| {
            format!("The settings are outside the Driver's Rust contract. {error:?}")
        })?;
    Ok(Some(Edit::SetDriverConfiguration {
        component: row.path.clone(),
        configuration: (!values.is_empty()).then(|| DriverConfiguration {
            type_id: description.id.clone(),
            values,
        }),
    }))
}
