//! Present the selected Scenario report and its explicit export action.
mod logs;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy_egui::egui;

use crate::app::Editor;
use crate::preparation::Job;
use crate::scenario::{Assertion, BatchReport, Report, Status};
use crate::ui::icons::Icon;
use crate::ui::{theme, widgets};

use super::editing;

const MAX_ASSERTION_ROWS: usize = 200;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Drawer {
    #[default]
    Collapsed,
    Expanded,
    Maximized,
}

#[derive(Default)]
pub(super) struct State {
    open: bool,
    drawer: Drawer,
    selected_case: usize,
    viewed: Option<Arc<BatchReport>>,
    export: Option<Job<Option<PathBuf>>>,
}

pub(super) struct Visit {
    report: Arc<BatchReport>,
    selected_case: usize,
    drawer: Drawer,
    folder: bool,
}

impl Visit {
    pub(super) fn label(&self) -> &'static str {
        if self.folder {
            "Back to folder results"
        } else {
            "Back to results"
        }
    }

    pub(super) fn is_current(&self, editor: &Editor) -> bool {
        current_report(editor).is_some_and(|report| Arc::ptr_eq(report, &self.report))
    }
}

impl State {
    pub(super) fn reset(&mut self) {
        self.open = false;
        self.drawer = Drawer::Collapsed;
        self.viewed = None;
        self.selected_case = 0;
    }

    pub(super) fn replace_current_run(&mut self) {
        if !self.open || self.viewed.is_none() {
            self.reset();
        }
    }
}

pub(super) fn poll_export(editor: &mut Editor) {
    if let Some(result) = editor.scenarios.results.export.as_mut().and_then(Job::poll) {
        editor.scenarios.results.export = None;
        if let Err(error) = result {
            editor.scenarios.error = Some(error);
        }
    }
}

fn export_report(ui: &mut egui::Ui, editor: &mut Editor, report: &Arc<BatchReport>) {
    if widgets::button::toolbar_icon(
        ui,
        Icon::Save,
        "Export report…",
        "Save the complete test report as JSON",
        None,
        editor.scenarios.results.export.is_none(),
    )
    .clicked()
    {
        let report = report.clone();
        #[cfg(target_os = "macos")]
        let lease = crate::native_menu::begin_dialog();
        let selected = rfd::AsyncFileDialog::new()
            .set_title("Export test report")
            .set_file_name("scenario-report.json")
            .add_filter("JSON", &["json"])
            .save_file();
        editor.scenarios.results.export = Some(Job::spawn(move |_| {
            #[cfg(target_os = "macos")]
            let _lease = lease;
            let path = bevy::tasks::futures_lite::future::block_on(selected)
                .map(|file| file.path().to_path_buf());
            if let Some(path) = &path {
                crate::scenario::export(&report, path)?;
            }
            Ok(path)
        }));
    }
}

fn diagnostic(ui: &mut egui::Ui, case: &Report) {
    let shown = case.detail.chars().take(2000).collect::<String>();
    ui.label(shown);
    if case.detail.chars().count() > 2000 {
        ui.weak("Diagnostic truncated in the view; the full text is retained in the report.");
        if ui.button("Copy full diagnostic").clicked() {
            ui.ctx().copy_text(case.detail.clone());
        }
    }
}

fn check_summary(case: &Report) -> String {
    let (ratio, unit) = check_count(case);
    format!("{ratio} {unit}")
}

fn check_count(case: &Report) -> (String, &'static str) {
    let checks = case.assertions.len();
    let passed = case
        .assertions
        .iter()
        .filter(|entry| entry.assertion.passed)
        .count();
    if case.status == Status::Failed {
        (format!("{}/{checks}", checks - passed), "failed")
    } else {
        (format!("{passed}/{checks}"), "checks")
    }
}

pub(super) fn test_outcome(report: &BatchReport) -> (&'static str, widgets::dialog::Tone) {
    use Status::*;
    use widgets::dialog::Tone;
    let Some(status) = report.outcome() else {
        return ("Mixed outcomes", Tone::Warning);
    };
    let tone = match status {
        Passed => Tone::Success,
        Cancelled | Unfinished => Tone::Warning,
        _ => Tone::Error,
    };
    (status.label(), tone)
}

pub(super) fn status_color(status: Status) -> egui::Color32 {
    use Status::*;
    match status {
        Passed => theme::SUCCESS.color(),
        Cancelled | Unfinished => theme::WARNING.color(),
        _ => theme::ERROR.color(),
    }
}

fn displayed_assertions(assertions: &[Assertion]) -> impl Iterator<Item = &Assertion> {
    assertions
        .iter()
        .filter(|entry| !entry.assertion.passed)
        .chain(assertions.iter().filter(|entry| entry.assertion.passed))
        .take(MAX_ASSERTION_ROWS)
}

#[cfg(test)]
#[test]
fn failures_recorded_after_the_render_limit_are_shown_first() {
    let assertions: Vec<_> = (0..204)
        .map(|time_ns| Assertion {
            time_ns,
            assertion: phoxal::scenario::Assertion {
                name: format!("Check {time_ns}"),
                passed: ![201, 203].contains(&time_ns),
                detail: String::new(),
                bodies: Vec::new(),
            },
        })
        .collect();
    let shown: Vec<_> = displayed_assertions(&assertions)
        .map(|entry| entry.time_ns)
        .collect();
    assert_eq!(shown.len(), MAX_ASSERTION_ROWS);
    assert_eq!(shown[..2], [201, 203]);
    assert!(shown[2..].iter().copied().eq(0..198));
    assert!(assertions.iter().map(|entry| entry.time_ns).eq(0..204));
}

fn assertion_rows(
    ui: &mut egui::Ui,
    assertions: &[Assertion],
    mut evidence: impl FnMut(&mut egui::Ui, &Assertion),
) {
    for (index, assertion) in displayed_assertions(assertions).enumerate() {
        let (status, color) = if assertion.assertion.passed {
            ("Pass", theme::SUCCESS.color())
        } else {
            ("Fail", theme::ERROR.color())
        };
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!("{:.3} s", assertion.time_ns as f64 / 1e9))
                        .monospace()
                        .weak(),
                )
                .extend(),
            );
            ui.add_space(theme::GAP);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
                ui.colored_label(color, status);
                ui.add_space(4.);
                ui.add(
                    egui::Label::new(egui::RichText::new(&assertion.assertion.name).strong())
                        .wrap(),
                );
            });
        });
        if !assertion.assertion.detail.is_empty() {
            ui.weak(&assertion.assertion.detail);
        }
        if !assertion.assertion.passed && !assertion.assertion.bodies.is_empty() {
            ui.push_id(index, |ui| evidence(ui, assertion));
        }
        ui.separator();
    }
    if assertions.len() > MAX_ASSERTION_ROWS {
        ui.weak(format!("Showing {MAX_ASSERTION_ROWS} checks with failures first. Export the complete report for all records in run order."));
    }
}

fn failure_capture<'a>(
    editor: &'a Editor,
    case: &Report,
) -> Option<(&'a crate::run::Prepared, u64)> {
    let snapshot = super::owned_snapshot(editor)?;
    let observation = snapshot.state.observation.as_ref()?;
    let prepared = snapshot.state.prepared.as_ref()?;
    (snapshot.phase == super::Phase::Finished
        && editor.scenarios.replacement.is_none()
        && case_matches_capture(editor, case))
    .then_some((prepared, observation.time_ns))
}

fn inspect_failure(editor: &mut Editor, body: crate::assembly::Address) -> Result<(), String> {
    if !super::visual_active(editor) {
        super::view_final_state(editor)?;
    } else if editor.scenarios.results.drawer == Drawer::Maximized {
        editor.scenarios.results.drawer = Drawer::Expanded;
    }
    editor.system_follow = None;
    editor.scenarios.inspector.selection = Some(crate::run_ui::Selection::Solid(body.clone()));
    crate::run_ui::open_inspection(editor);
    editor.revision = editor.revision.wrapping_add(1);
    crate::viewport::fit_bodies(editor, vec![body]);
    Ok(())
}

fn recorded_observation(
    ui: &mut egui::Ui,
    case: &Report,
    time_ns: u64,
    body: &phoxal::scenario::ObjectTarget,
    path: &str,
) {
    let sample = (case.truth_time_ns == Some(time_ns))
        .then(|| case.truth.iter().find(|sample| &sample.body == body))
        .flatten();
    if let Some(sample) = sample {
        ui.collapsing(format!("Recorded observation · {path}"), |ui| {
            ui.weak(format!("{:.3} s · World frame", time_ns as f64 / 1e9));
            use widgets::inspector::{numeric_readout, vector};
            vector(ui, "Solid origin", "m", sample.truth.position_m);
            vector(
                ui,
                "Linear velocity",
                "m/s",
                sample.truth.linear_velocity_m_s,
            );
            numeric_readout(ui, "Contacts", f64::from(sample.truth.contacts), "");
            if let Some(force) = sample.truth.contact_normal_force_n {
                numeric_readout(ui, "Normal force", force, "N");
            }
        });
    } else {
        ui.weak(format!("Referenced Solid · {path}"));
    }
}

fn case_details(ui: &mut egui::Ui, editor: &mut Editor, case: &Report) {
    if !matches!(
        case.status,
        Status::Passed | Status::Failed | Status::PreparationFailed
    ) {
        diagnostic(ui, case);
    }
    if !case.host_faults.is_empty() {
        let title = format!("Host faults ({})", case.host_faults.len());
        egui::CollapsingHeader::new(egui::RichText::new(title).color(theme::WARNING.color())).show(
            ui,
            |ui| {
                for (host, fault) in &case.host_faults {
                    ui.label(format!("{host} · {:.3} s", fault.time_ns as f64 / 1e9));
                    ui.weak(&fault.message);
                }
            },
        );
    }
    let capture = failure_capture(editor, case);
    let mut selected = None;
    assertion_rows(ui, &case.assertions, |ui, check| {
        for (index, target) in check.assertion.bodies.iter().enumerate() {
            ui.push_id(index, |ui| {
                let path = format!("{}/{}", target.scope.join("/"), target.object);
                if let Some((prepared, time_ns)) = capture
                    && time_ns == check.time_ns
                    && let Ok(body) = crate::scenario::validate_body(prepared, target)
                {
                    let name = crate::ui::object_summary::captured_label(
                        prepared,
                        &body.scope,
                        &body.object,
                    );
                    if ui
                        .button(format!("Inspect {name}"))
                        .on_hover_text(&path)
                        .clicked()
                    {
                        selected = Some(body);
                    }
                } else {
                    recorded_observation(ui, case, check.time_ns, target, &path);
                }
            });
        }
    });
    if let Some(body) = selected
        && let Err(error) = inspect_failure(editor, body)
    {
        editor.fail(error);
    }
    ui.collapsing("Case information", |ui| {
        let (caption, help) = viewport_caption(editor, case);
        let caption = ui.weak(caption);
        if let Some(help) = help {
            caption.on_hover_text(help);
        }
        ui.weak(format!("Test {} · seed {}", case.scenario, case.seed));
        if let Some(scale) = case.parameters.gravity_scale {
            ui.label(format!("Gravity scale · {scale}×"));
        }
        if let Some(friction) = case.parameters.ground_friction {
            ui.label(format!("Ground friction · {friction}"));
        }
        if !case.scenario_source.is_empty() {
            ui.weak(&case.scenario_source);
        }
        if let Some(mode) = case.host_transport {
            ui.weak(format!("{} Hosts", mode.label()));
        }
        if matches!(case.status, Status::Passed | Status::Failed) {
            diagnostic(ui, case);
        }
    });
    if !case.physical_inputs.is_empty() {
        ui.collapsing("Physical test inputs", |ui| {
            for input in case.physical_inputs.iter().take(200) {
                use phoxal::scenario::Stimulus;
                let label = match &input.stimulus {
                    Stimulus::Force {
                        target,
                        force_n,
                        duration_ns,
                        ..
                    } => format!(
                        "Apply force to {}/{} · ({:.2}, {:.2}, {:.2}) N · {:.3} s",
                        target.scope.join("/"),
                        target.object,
                        force_n[0],
                        force_n[1],
                        force_n[2],
                        *duration_ns as f64 / 1e9
                    ),
                    Stimulus::ReleaseForce { target } => {
                        format!(
                            "Release force on {}/{}",
                            target.scope.join("/"),
                            target.object
                        )
                    }
                    Stimulus::InitialPlacement {
                        target, position_m, ..
                    } => format!(
                        "Initial placement {} · ({:.3}, {:.3}, {:.3}) m",
                        target.occurrence, position_m[0], position_m[1], position_m[2]
                    ),
                    Stimulus::Runtime(mutation) => {
                        use phoxal::scenario::RuntimeMutation;
                        match mutation {
                            RuntimeMutation::Spawn { template, .. } => {
                                format!("Spawn {}", template.id)
                            }
                            RuntimeMutation::Clone { .. } => "Clone occurrence".into(),
                            RuntimeMutation::SetPose { .. } => "Reposition occurrence".into(),
                            RuntimeMutation::Remove { .. } => "Remove occurrence".into(),
                        }
                    }
                    Stimulus::RetireHost { target } => format!(
                        "Retire virtual Host {}/{}",
                        target.scope.join("/"),
                        target.object
                    ),
                    Stimulus::Environment {
                        gravity_scale,
                        ground_friction,
                    } => {
                        let mut values = Vec::new();
                        if let Some(scale) = gravity_scale {
                            values.push(format!("Gravity {scale}×"));
                        }
                        if let Some(friction) = ground_friction {
                            values.push(format!("Ground friction {friction}"));
                        }
                        values.join(" · ")
                    }
                };
                ui.label(format!("{:.3} s · {label}", input.time_ns as f64 / 1e9));
                ui.weak(&input.detail);
            }
            if case.physical_inputs.len() > 200 {
                ui.weak(
                    "Showing the first 200 physical inputs; export the complete ordered report.",
                );
            }
        });
    }
    if !case.public_requests.is_empty() {
        ui.label(format!(
            "Controller commands · {} requested · {} resolved · {} outstanding",
            case.public_requests.len(),
            case.public_responses.len(),
            case.unresolved_public_tickets.len()
        ));
        ui.collapsing("Controller command results", |ui| {
            for response in case.public_responses.iter().take(200) {
                ui.label(format!(
                    "{} · {} · {:.3} s · {}",
                    response.request.occurrence,
                    crate::run_observation::call_action(&response.request),
                    response.resolved_at_ns as f64 / 1e9,
                    crate::run_observation::call_outcome(response)
                ));
            }
            if case.public_responses.len() > 200 {
                ui.weak("Showing the first 200 responses. Export the full report for all results.");
            }
        });
    }
}

pub(crate) fn tray_drawer(editor: &Editor) -> Option<Drawer> {
    (results_visible(editor)
        && !editing(editor)
        && super::owner(editor).is_ok()
        && selected_report(editor).is_some())
    .then_some(editor.scenarios.results.drawer)
}

pub(crate) fn set_tray_drawer(editor: &mut Editor, drawer: Drawer) {
    editor.scenarios.results.drawer = drawer;
}

pub(crate) fn tray_export(ui: &mut egui::Ui, editor: &mut Editor) {
    if let Some(report) = selected_report(editor).cloned() {
        export_report(ui, editor, &report);
    }
}

pub(crate) fn tray_summary(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    include_details: bool,
    compact: bool,
) {
    let Some(report) = selected_report(editor).cloned() else {
        return;
    };
    let outcome = report.outcome();
    let label = outcome.map_or("Mixed outcomes", Status::label);
    let color = outcome.map_or_else(|| theme::WARNING.color(), status_color);
    let single_case = match report.results.as_slice() {
        [case] if report.not_run.is_empty() => Some(case),
        _ => None,
    };
    let count = single_case
        .filter(|case| !case.assertions.is_empty())
        .map(check_count);
    let verdict = match count.as_ref() {
        Some((ratio, _)) if outcome == Some(Status::Failed) => format!("{ratio} checks failed"),
        Some((ratio, unit)) => format!("{label} · {ratio} {unit}"),
        None => label.into(),
    };
    let text = if compact {
        let compact_label = outcome.map_or("Mixed", Status::label);
        let visible = count.map_or_else(
            || compact_label.into(),
            |(ratio, _)| format!("{compact_label} · {ratio}"),
        );
        egui::RichText::new(visible).small()
    } else {
        egui::RichText::new(&verdict)
    };
    let response = ui.add(egui::Label::new(text.color(color)).truncate());
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_value(verdict.as_str()));
    response.on_hover_text(verdict);
    if !include_details {
        return;
    }
    if let Some(case) = report.results.get(editor.scenarios.results.selected_case) {
        if !super::visual_active(editor) && case_matches_capture(editor, case) {
            super::show_capture_freshness(ui, editor);
        }
        setup_warnings(ui, case);
    }
    if ui.available_width() > 54. {
        let detail = single_case.map_or_else(
            || format!("{} cases", report.results.len() + report.not_run.len()),
            |case| format!("Seed {}", case.seed),
        );
        ui.separator();
        ui.weak(detail);
    }
}

pub(crate) fn tray_body(ui: &mut egui::Ui, editor: &mut Editor, show_setup: bool) {
    if let Some(report) = selected_report(editor).cloned() {
        if show_setup && let Some(case) = report.results.get(editor.scenarios.results.selected_case)
        {
            if !super::visual_active(editor) && case_matches_capture(editor, case) {
                super::show_capture_freshness(ui, editor);
            }
            setup_warnings(ui, case);
        }
        let multiple = report.results.len() > 1 || !report.not_run.is_empty();
        report_body(ui, editor, &report, multiple);
    }
}

fn setup_warnings(ui: &mut egui::Ui, case: &Report) {
    let count = case.setup_warnings.len();
    if count == 0 {
        return;
    }
    let label = if count == 1 {
        "1 setup warning".into()
    } else {
        format!("{count} setup warnings")
    };
    let button = ui
        .button(egui::RichText::new(label).color(theme::WARNING.color()))
        .on_hover_text("Review setup warnings for this test case");
    egui::Popup::from_toggle_button_response(&button)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .width(300.)
        .show(|ui| {
            ui.strong("Setup warnings");
            egui::ScrollArea::vertical()
                .max_height(220.)
                .show(ui, |ui| {
                    for warning in &case.setup_warnings {
                        ui.label(warning);
                    }
                });
        });
    ui.add_space(4.);
}

fn report_body(ui: &mut egui::Ui, editor: &mut Editor, report: &BatchReport, multiple: bool) {
    if multiple {
        let passed = report
            .results
            .iter()
            .filter(|case| case.status == Status::Passed)
            .count();
        ui.colored_label(
            if report.passed() {
                theme::SUCCESS.color()
            } else {
                theme::SECONDARY.color()
            },
            format!(
                "{passed} of {} cases passed",
                report.results.len() + report.not_run.len()
            ),
        );
    }
    if let Some(error) = &editor.scenarios.error {
        ui.colored_label(theme::ERROR.color(), error);
    }
    if report.cancelled {
        if report.results.is_empty() {
            ui.colored_label(theme::WARNING.color(), "Cancelled");
        }
        match report.not_run.len() {
            0 => {}
            1 => {
                ui.label("1 case did not start");
            }
            count => {
                ui.label(format!("{count} cases did not start"));
            }
        }
    }
    let selected = editor.scenarios.results.selected_case;
    let mut packages = BTreeMap::<&str, Vec<(usize, &Report)>>::new();
    for (index, case) in report.results.iter().enumerate() {
        packages
            .entry(&case.scenario_source)
            .or_default()
            .push((index, case));
    }
    let mixed_packages = packages.len() > 1;
    let owner_directory = editor
        .active
        .as_deref()
        .and_then(Path::parent)
        .map(Path::to_path_buf);
    let folder = mixed_packages.then(|| {
        owner_directory
            .as_deref()
            .filter(|folder| {
                packages
                    .keys()
                    .all(|source| Path::new(source).starts_with(folder))
            })
            .or_else(|| {
                let path = Path::new(packages.keys().next()?);
                path.parent()?.ancestors().find(|folder| {
                    packages
                        .keys()
                        .all(|source| Path::new(source).starts_with(folder))
                })
            })
            .unwrap_or(Path::new(""))
    });
    let case_choice = |case: &Report| {
        if let Some(folder) = folder {
            format!("{} · {}", package_path(case, folder), case_label(case))
        } else {
            case_label(case)
        }
    };
    if report.results.len() <= 1 {
        result_details(ui, editor, report, 0, None);
    } else if ui.available_width() < 550. {
        let label = report
            .results
            .get(selected)
            .map(case_choice)
            .unwrap_or_default();
        widgets::form::stacked_choice(ui, "report-case", "Test case", &label, |ui| {
            for (index, case) in report.results.iter().enumerate() {
                ui.selectable_value(
                    &mut editor.scenarios.results.selected_case,
                    index,
                    case_choice(case),
                )
                .on_hover_text(&case.scenario);
            }
        });
        result_details(
            ui,
            editor,
            report,
            editor.scenarios.results.selected_case,
            folder,
        );
    } else {
        let height = ui.available_height();
        ui.horizontal_top(|ui| {
            let list_width = (ui.available_width() * 0.25).clamp(180., 280.);
            ui.allocate_ui_with_layout(
                egui::vec2(list_width, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("scenario-case-list")
                        .show(ui, |ui| {
                            for (group, (source, cases)) in packages.iter().enumerate() {
                                if let Some(folder) = folder {
                                    if group > 0 {
                                        ui.add_space(10.);
                                        ui.separator();
                                    }
                                    let case = cases[0].1;
                                    package_heading(ui, case, folder);
                                }
                                for &(index, case) in cases {
                                    let label = case_label(case);
                                    let icon = if case.status == Status::Passed {
                                        Icon::Check
                                    } else {
                                        Icon::Warning
                                    };
                                    let row = (widgets::tree::TreeRow {
                                        label: &label,
                                        icon,
                                        icon_color: status_color(case.status),
                                        selected: selected == index,
                                        muted: false,
                                    })
                                    .show(ui)
                                    .on_hover_text(&case.scenario);
                                    if mixed_packages {
                                        ui.ctx().accesskit_node_builder(row.id, |node| {
                                            node.set_label(case_choice(case));
                                            node.set_description(*source);
                                        });
                                    }
                                    if row.clicked() {
                                        editor.scenarios.results.selected_case = index;
                                    }
                                }
                            }
                        });
                },
            );
            ui.separator();
            result_details(
                ui,
                editor,
                report,
                editor.scenarios.results.selected_case,
                folder,
            );
        });
    }
}

fn package_path(case: &Report, folder: &Path) -> String {
    if case.scenario_source.is_empty() {
        return "Unknown Scenario source".into();
    }
    let source = Path::new(&case.scenario_source);
    source
        .strip_prefix(folder)
        .unwrap_or(source)
        .display()
        .to_string()
}

fn package_heading(ui: &mut egui::Ui, case: &Report, folder: &Path) {
    if let Some(name) = &case.scenario_name {
        ui.add(egui::Label::new(egui::RichText::new(name).strong()).truncate())
            .on_hover_text(name);
    }
    ui.add(egui::Label::new(egui::RichText::new(package_path(case, folder)).weak()).truncate())
        .on_hover_text(&case.scenario_source);
}

fn case_label(case: &Report) -> String {
    format!(
        "{} · seed {} · {}",
        display_case_name(&case.scenario),
        case.seed,
        case.status.label()
    )
}

fn display_case_name(test: &str) -> String {
    test.replace('_', " ")
}

fn result_details(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    report: &BatchReport,
    index: usize,
    package: Option<&Path>,
) {
    let case = report.results.get(index);
    ui.vertical(|ui| {
        egui::ScrollArea::vertical()
            .id_salt((
                "scenario-selected-result",
                index,
                case.and_then(|case| case.run.as_deref()),
            ))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if let Some(error) = &report.preparation_error {
                    preparation_failure(ui, error, |ui| {
                        if !super::visual_active(editor) {
                            crate::run_ui::readiness::show(ui, editor, None);
                            if ui.button("Open Console").clicked() {
                                crate::workbench::open_console(editor);
                            }
                        }
                    });
                }
                let Some(case) = case else {
                    if report.preparation_error.is_none() {
                        ui.weak("No executed case results.");
                    }
                    return;
                };
                if let Some(folder) = package {
                    package_heading(ui, case, folder);
                }
                case_result(ui, editor, case, index, report.results.len() > 1);
            });
    });
}

fn case_result(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    case: &Report,
    index: usize,
    show_case_summary: bool,
) {
    let show_logs = logs::selected(ui, case, index);
    if case.status == Status::PreparationFailed {
        ui.push_id(index, |ui| {
            preparation_failure(ui, &case.detail, |ui| {
                if let Some((source, manifest)) = current_test_package(editor, case)
                    && ui.button("Open test code…").clicked()
                    && let Err(error) = crate::code_editor::open(editor, &source, &manifest)
                {
                    editor.scenarios.error = Some(error);
                }
                if !super::visual_active(editor)
                    && editor.active.as_deref() == Some(Path::new(&case.scenario_source))
                {
                    crate::run_ui::readiness::show(ui, editor, None);
                }
            });
            case_details(ui, editor, case);
        });
        return;
    }
    let can_view_final = can_view_final_state(editor, case);
    let show_duration =
        !super::visual_active(editor) || show_case_summary && !case_matches_capture(editor, case);
    let no_checks = case.assertions.is_empty() && case.status == Status::Passed;
    if !show_logs && (show_case_summary || can_view_final || show_duration || no_checks) {
        ui.horizontal_wrapped(|ui| {
            if show_case_summary {
                ui.colored_label(
                    status_color(case.status),
                    egui::RichText::new(case.status.label()).strong(),
                );
                if !case.assertions.is_empty() {
                    ui.label(check_summary(case));
                }
            }
            if no_checks {
                ui.weak("No assertions recorded");
            }
            if show_duration {
                ui.weak(format!(
                    "{:.3} s simulated",
                    case.logical_duration_ns as f64 / 1e9
                ));
            }
            if can_view_final
                && ui.button("Show final state").clicked()
                && let Err(error) = super::view_final_state(editor)
            {
                editor.fail(error);
            }
        });
    }
    // Selecting a different result does not swap the displayed world.
    if super::visual_active(editor) && !case_matches_capture(editor, case) {
        let (caption, help) = viewport_caption(editor, case);
        let response = ui.weak(caption);
        if let Some(help) = help {
            response.on_hover_text(help);
        }
    }
    if show_logs {
        ui.push_id(index, |ui| logs::show(ui, editor, case));
    } else {
        ui.push_id(index, |ui| case_details(ui, editor, case));
    }
}

fn case_matches_capture(editor: &Editor, case: &Report) -> bool {
    editor.scenarios.snapshot.as_ref().is_some_and(|snapshot| {
        snapshot.captured_source() == Some(Path::new(&case.scenario_source))
            && snapshot.seed == Some(case.seed)
            && snapshot
                .state
                .observation
                .as_ref()
                .is_some_and(|observation| case.matches_execution(&observation.identity))
    })
}

fn viewport_caption(editor: &Editor, case: &Report) -> (String, Option<String>) {
    if super::visual_active(editor) {
        let snapshot = editor.scenarios.snapshot.as_ref().unwrap();
        if snapshot.state.observation.is_some()
            && let (Some(test), Some(seed)) = (&snapshot.case, snapshot.seed)
        {
            let caption = if case_matches_capture(editor, case) {
                "Viewport · Selected test capture".into()
            } else {
                format!(
                    "Viewport · Displayed test capture · {} · Seed {seed}",
                    display_case_name(test)
                )
            };
            return (
                caption,
                snapshot
                    .captured_source()
                    .map(|path| path.display().to_string()),
            );
        }
        return ("Viewport · Test preparation".into(), None);
    }
    let caption = if crate::viewport::runtime(editor) {
        "Viewport · Free simulation"
    } else {
        "Viewport · Scenario setup"
    };
    (caption.into(), None)
}

fn current_test_package(editor: &Editor, case: &Report) -> Option<(PathBuf, PathBuf)> {
    use crate::source::Definition;
    let (source, document) = super::owner(editor).ok()?;
    let Definition::Scenario(scenario) = document.definition() else {
        return None;
    };
    let program = scenario.program.as_ref()?;
    if source != Path::new(&case.scenario_source) || program.id.as_str() != case.scenario {
        return None;
    }
    let manifest = source.parent()?.join(&program.manifest);
    manifest.is_file().then_some((source, manifest))
}

fn preparation_failure(ui: &mut egui::Ui, diagnostic: &str, actions: impl FnOnce(&mut egui::Ui)) {
    let summary_line = diagnostic
        .lines()
        .find_map(|line| line.trim().strip_prefix("error: "))
        .or_else(|| {
            diagnostic.lines().map(str::trim).find(|line| {
                !(line.is_empty()
                    || line.starts_with("Scenario ") && line.ends_with(" preparation failed."))
            })
        })
        .unwrap_or("Review the preparation details below.");
    let mut chars = summary_line.chars();
    let mut summary: String = chars.by_ref().take(240).collect();
    if chars.next().is_some() {
        summary.push('…');
    }
    widgets::dialog::notice(
        ui,
        widgets::dialog::Tone::Error,
        "Test did not start",
        &summary,
    );
    ui.horizontal_wrapped(actions);
    if summary != diagnostic {
        widgets::diagnostics::disclosure(ui, "Preparation details", diagnostic);
    }
}

fn can_view_final_state(editor: &Editor, case: &Report) -> bool {
    !super::visual_active(editor) && case_matches_capture(editor, case)
}

pub(super) fn results_showing(editor: &Editor) -> bool {
    editor.scenarios.results.open && super::owned_snapshot(editor).is_some()
}

pub(crate) fn results_visible(editor: &Editor) -> bool {
    results_showing(editor)
        && crate::workbench::activity::test_active(editor)
        && !crate::workbench::work_area_maximized(editor)
}

pub(crate) fn results_expanded(editor: &Editor) -> bool {
    results_visible(editor)
        && crate::workbench::test_results_selected(editor)
        && editor.scenarios.results.drawer != Drawer::Collapsed
}

pub(crate) fn collapse_results(editor: &mut Editor) {
    editor.scenarios.results.drawer = Drawer::Collapsed;
}

pub(super) fn expand_current_results(editor: &mut Editor) {
    if retained_report(editor).is_some() || editor.scenarios.results.viewed.is_some() {
        crate::workbench::select_test_results(editor);
        editor.scenarios.results.open = true;
        editor.scenarios.results.drawer = Drawer::Expanded;
    }
}

pub(crate) fn dismiss_results(editor: &mut Editor) {
    editor.scenarios.results.open = false;
}

pub(crate) fn resume_results(editor: &mut Editor) {
    crate::workbench::select_test_results(editor);
    editor.scenarios.results.open = true;
}

pub(super) fn visit(editor: &Editor) -> Option<Visit> {
    let state = &editor.scenarios.results;
    let report = selected_report(editor)?.clone();
    Some(Visit {
        report,
        selected_case: state.selected_case,
        drawer: state.drawer,
        folder: editor.scenarios.snapshot.as_ref().is_some_and(|snapshot| {
            matches!(snapshot.target.as_ref(), super::Target::Folder { .. })
        }),
    })
}

pub(super) fn resume_visit(editor: &mut Editor, visit: Visit) {
    crate::workbench::restore_work_area(editor);
    let is_current = visit.is_current(editor);
    let state = &mut editor.scenarios.results;
    state.viewed = (!is_current).then_some(visit.report);
    state.selected_case = visit.selected_case;
    state.drawer = visit.drawer;
    resume_results(editor);
}

fn current_report(editor: &Editor) -> Option<&Arc<BatchReport>> {
    super::owned_snapshot(editor)?.results.as_ref()
}

fn retained_report(editor: &Editor) -> Option<&Arc<BatchReport>> {
    editor.scenarios.snapshot.as_ref()?.results.as_ref()
}

pub(super) fn selected_report(editor: &Editor) -> Option<&Arc<BatchReport>> {
    if let Some(report) = &editor.scenarios.results.viewed
        && results_showing(editor)
    {
        return Some(report);
    }
    current_report(editor)
}

pub(super) fn open_results(editor: &mut Editor) {
    crate::workbench::restore_work_area(editor);
    open_latest_results(editor);
}

pub(super) fn open_latest_results(editor: &mut Editor) {
    crate::workbench::select_test_results(editor);
    if editor.scenarios.results.open && editor.scenarios.results.viewed.is_none() {
        editor.scenarios.results.drawer = Drawer::Expanded;
    } else {
        let selected = latest_case(editor);
        select_latest(editor, Drawer::Expanded, selected);
    }
}

pub(super) fn present_latest_results(editor: &mut Editor) {
    if editor.scenarios.results.viewed.is_none()
        && let Some(report) = retained_report(editor)
    {
        let drawer = if report.passed() {
            Drawer::Collapsed
        } else {
            Drawer::Expanded
        };
        let latest = latest_case(editor);
        let selected = if report.results.get(latest).is_some_and(issue_case) {
            latest
        } else {
            report.results.iter().position(issue_case).unwrap_or(latest)
        };
        if drawer == Drawer::Expanded {
            crate::workbench::select_test_results(editor);
        }
        select_latest(editor, drawer, selected);
    }
}

fn issue_case(case: &Report) -> bool {
    matches!(
        case.status,
        Status::Failed | Status::Faulted | Status::TimedOut | Status::PreparationFailed
    )
}

fn latest_case(editor: &Editor) -> usize {
    if editor.scenarios.visual || editor.scenarios.parked_view.is_some() {
        editor
            .scenarios
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.visible_result())
            .map_or(0, |(index, _)| index)
    } else {
        0
    }
}

fn select_latest(editor: &mut Editor, drawer: Drawer, selected_case: usize) {
    let state = &mut editor.scenarios.results;
    state.viewed = None;
    state.selected_case = selected_case;
    state.open = true;
    state.drawer = drawer;
}

pub(super) fn sidebar_result(ui: &mut egui::Ui, editor: &mut Editor) {
    let displayed = selected_report(editor);
    let (detail, icon, icon_color) = match displayed {
        Some(report) => {
            let (label, tone) = test_outcome(report);
            let (icon, color) = match tone {
                widgets::dialog::Tone::Success => (Icon::Check, theme::SUCCESS.color()),
                widgets::dialog::Tone::Error => (Icon::Warning, theme::ERROR.color()),
                _ => (Icon::Warning, theme::WARNING.color()),
            };
            (label, icon, color)
        }
        None => return,
    };
    let results = widgets::tree::TreeRow {
        label: "Results",
        icon,
        icon_color,
        selected: results_showing(editor),
        muted: false,
    };
    if results
        .action(ui, detail, false)
        .on_hover_text("Open the latest result")
        .clicked()
    {
        open_results(editor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assertion_times_keep_a_right_column_at_narrow_and_wide_widths() {
        let make_row = |name: &str, time_ns, passed| Assertion {
            time_ns,
            assertion: phoxal::scenario::Assertion {
                name: name.into(),
                passed,
                detail: String::new(),
                bodies: Vec::new(),
            },
        };
        let first = "Left shaft turns in its commanded direction";
        let second = "Left housing stays fixed";
        let rows = [
            make_row(first, 154_000_000, true),
            make_row(second, 10_200_000_000, false),
        ];
        for width in [280., 880.] {
            let ctx = crate::ui_qualification::context();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 200.),
                    )),
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default()
                        .show(ui, |ui| assertion_rows(ui, &rows, |_, _| {}));
                },
            );
            output.textures_delta.clear();
            let nodes = &output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes;
            let bounds = |label| {
                nodes
                    .iter()
                    .find(|(_, node)| node.label().or_else(|| node.value()) == Some(label))
                    .and_then(|(_, node)| node.bounds())
                    .unwrap_or_else(|| panic!("Missing {label:?} at {width}"))
            };
            let times = [bounds("0.154 s"), bounds("10.200 s")];
            assert!((times[0].x1 - times[1].x1).abs() < 1.);
            for (title, time) in [bounds(first), bounds(second)].into_iter().zip(times) {
                assert!(
                    title.x1 + 4. <= time.x0,
                    "{title:?} overlaps {time:?} at {width}"
                );
                assert!(time.x1 > f64::from(width - 24.) && time.x1 <= f64::from(width));
            }
            output.drop_without_applying_deltas();
        }
    }
}
