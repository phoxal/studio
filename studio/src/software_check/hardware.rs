//! Compile-check the active System's authored hardware application without starting it.
use std::sync::atomic::Ordering;

use super::{
    CheckInputs, CheckProgress, Job, Overlay, RustFreshness, RustStatus, SourceDigest, Target,
    resolution,
};
use crate::{
    app::Editor,
    powered::build::{
        LinuxReadiness,
        hardware::{HardwareCheck, check_system},
        hardware_check_readiness,
    },
    resolution::ResolvedRoot,
    source::HostTarget,
    ui::{icons::Icon, theme, widgets},
};
use bevy_egui::egui;

#[derive(Default)]
pub(super) struct State {
    pending: Option<Pending>,
    last: Option<Report>,
    canceled: Option<Target>,
}

struct Pending {
    target: Target,
    source: SourceDigest,
    progress: CheckProgress,
    job: Job<Completed>,
}

impl Pending {
    fn request_cancel(&self) {
        self.job.cancelled.store(true, Ordering::Release);
    }

    fn cancel_requested(&self) -> bool {
        self.job.cancelled.load(Ordering::Acquire)
    }
}

struct Completed {
    inputs: CheckInputs,
    result: Result<HardwareCheck, String>,
}

struct Report {
    target: Target,
    source: SourceDigest,
    inputs: Option<CheckInputs>,
    result: Result<HardwareCheck, String>,
    rust: Option<RustFreshness>,
    checked_revision: Option<(u64, bool)>,
}

impl Report {
    fn source_matches(
        &mut self,
        source: SourceDigest,
        root: Option<&ResolvedRoot>,
        revision: u64,
    ) -> bool {
        if self.source != source {
            return false;
        }
        if let Some((checked, matches)) = self.checked_revision
            && checked == revision
        {
            return matches;
        }
        let matches = self
            .inputs
            .as_ref()
            .is_some_and(|inputs| root.is_some_and(|root| inputs.current(root)));
        self.checked_revision = Some((revision, matches));
        matches
    }
}

pub(super) fn running(editor: &Editor) -> bool {
    editor.software_check.hardware.pending.is_some()
}

#[cfg(test)]
pub(crate) fn expire_rust_freshness(editor: &mut Editor) {
    editor
        .software_check
        .hardware
        .last
        .as_mut()
        .and_then(|report| report.rust.as_mut())
        .expect("hardware check with verified Rust inputs")
        .expire();
}

fn start(editor: &mut Editor, target: Target, source: SourceDigest) {
    let Some(session) = &editor.session else {
        return;
    };
    let overlay: Overlay = session
        .files()
        .iter()
        .map(|(path, file)| (path.clone(), file.document.clone()))
        .collect();
    let system = target.system.clone();
    let progress = CheckProgress::default();
    let worker_progress = progress.clone();
    let job = Job::spawn(move |cancel| {
        let root = resolution::resolve_with(system, &overlay)?;
        let inputs = CheckInputs::capture(&root);
        let result = check_system(&root, &cancel, &|stage| worker_progress.update(stage));
        Ok(Completed { inputs, result })
    });
    let state = &mut editor.software_check.hardware;
    state.canceled = None;
    state.pending = Some(Pending {
        target,
        source,
        progress,
        job,
    });
}

pub(super) fn poll(editor: &mut Editor) {
    if editor.software_check.hardware.pending.is_none()
        && editor.software_check.hardware.last.is_none()
    {
        return;
    }
    let target = Target::current(editor);
    let state = &mut editor.software_check.hardware;
    if let Some((target, source)) = target.as_ref()
        && let Some(report) = &mut state.last
        && &report.target == target
        && report.source_matches(*source, editor.resolved.as_ref(), editor.revision)
        && let Some(rust) = &mut report.rust
    {
        rust.poll();
    }
    let Some(pending) = &mut state.pending else {
        return;
    };
    if target
        .as_ref()
        .is_none_or(|(target, _)| target != &pending.target)
    {
        pending.request_cancel();
    }
    let Some(result) = pending.job.poll() else {
        return;
    };
    let pending = state.pending.take().expect("a completed hardware check");
    if pending.cancel_requested() {
        state.canceled = Some(pending.target);
        return;
    }
    let Pending { target, source, .. } = pending;
    let (inputs, result) = match result {
        Ok(Completed { inputs, result }) => (Some(inputs), result),
        Err(error) => (None, Err(error)),
    };
    let rust = result
        .as_ref()
        .ok()
        .and_then(|check| check.rust_inputs.as_ref().ok())
        .cloned()
        .map(RustFreshness::new);
    state.last = Some(Report {
        target,
        source,
        inputs,
        result,
        rust,
        checked_revision: None,
    });
}

pub(crate) fn show(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    host_target: Option<&HostTarget>,
    editing_cable: bool,
) {
    let Some((target, source)) = Target::current(editor) else {
        return;
    };
    if let Some(pending) = &editor.software_check.hardware.pending {
        ui.horizontal_wrapped(|ui| {
            ui.spinner();
            if pending.cancel_requested() {
                ui.label("Canceling compilation…");
            } else {
                if let Some(stage) = pending.progress.stage() {
                    ui.label(stage.compact_label()).on_hover_text(stage.label());
                } else {
                    ui.label("Checking compilation…");
                }
                if widgets::button::action(ui, "Cancel check", widgets::Action::Ordinary, true)
                    .clicked()
                {
                    pending.request_cancel();
                }
            }
        });
        return;
    }
    let editing = editing_cable || editor.edit_in_progress();
    let readiness = host_target
        .filter(|_| editor.editable())
        .map(hardware_check_readiness);
    match &readiness {
        Some(Ok(LinuxReadiness::Ready)) => {
            ui.colored_label(theme::SUCCESS.color(), "Build environment ready")
                .on_hover_text("The local tools are ready for this target.");
        }
        Some(Ok(LinuxReadiness::Setup(setup))) => {
            let bytes = setup.build_download_size() as f64;
            let size = if bytes >= 1e9 {
                format!("{:.2} GB", bytes / 1e9)
            } else {
                format!("{:.0} MB", bytes / 1e6)
            };
            ui.weak(format!("First check · {size} download"));
        }
        Some(Err(error)) => {
            ui.colored_label(theme::WARNING.color(), "Build environment unavailable");
            widgets::diagnostics::disclosure(ui, "Environment details", error);
        }
        None => {}
    }
    if editor.editable()
        && widgets::button::icon_action(
            ui,
            Icon::Check,
            "Check compilation",
            widgets::Action::Ordinary,
            readiness.as_ref().is_some_and(Result::is_ok)
                && !editing
                && !super::building(editor)
                && !super::build_pending(editor)
                && !crate::cache_ui::busy(editor)
                && !crate::try_system::active(editor),
        )
        .on_hover_text(
            "Check the applied System for its physical target in the managed Linux builder.",
        )
        .on_disabled_hover_text(if host_target.is_none() {
            "Choose a System Host with a physical target."
        } else if readiness.as_ref().is_some_and(Result::is_err) {
            "Review Environment details for this target."
        } else if editing {
            "Apply or cancel the current edit before checking compilation."
        } else {
            "Finish active preparation before checking compilation."
        })
        .clicked()
    {
        start(editor, target.clone(), source);
        return;
    }
    let state = &mut editor.software_check.hardware;
    let canceled = state.canceled.as_ref() == Some(&target);
    if canceled {
        ui.weak("Compilation check canceled");
    }
    let Some(report) = state.last.as_mut().filter(|report| report.target == target) else {
        return;
    };
    let source_changed = report.source != source
        || report.inputs.is_some()
            && !report.source_matches(source, editor.resolved.as_ref(), editor.revision);
    ui.add_space(theme::GAP);
    show_report(ui, report, source_changed, canceled);
}

fn show_report(ui: &mut egui::Ui, report: &Report, source_changed: bool, canceled: bool) {
    let rust = report.rust.as_ref().map(RustFreshness::status);
    if !source_changed
        && let Some(due) = report
            .rust
            .as_ref()
            .and_then(RustFreshness::time_until_review)
    {
        ui.ctx().request_repaint_after(due);
    }
    let outdated = source_changed || rust == Some(RustStatus::Outdated);
    let previous = outdated || canceled;
    if !canceled && outdated {
        ui.colored_label(theme::WARNING.color(), "Outdated");
        ui.weak("Inputs changed. Check compilation again.");
    }
    let check = match &report.result {
        Ok(check) => check,
        Err(error) => {
            if !outdated && !canceled {
                ui.colored_label(theme::ERROR.color(), "Compilation check failed");
            }
            widgets::diagnostics::disclosure(ui, "Check diagnostics", error);
            return;
        }
    };
    if !outdated && !canceled {
        let (status, color) = if !check.success {
            ("Compilation check failed", theme::ERROR.color())
        } else {
            // A background review retains the last completed result until a change is found.
            let partial = check.constructor.skip_reason().is_some();
            match (partial, rust.is_some()) {
                (true, false) => (
                    "Package and connection checks passed · freshness unknown",
                    theme::WARNING.color(),
                ),
                (false, false) => (
                    "Application constructor checked · freshness unknown",
                    theme::WARNING.color(),
                ),
                (true, true) => (
                    "Package and connection checks passed",
                    theme::WARNING.color(),
                ),
                (false, true) => ("Application constructor checked", theme::SUCCESS.color()),
            }
        };
        ui.colored_label(color, status);
        if let Some(reason) = check.constructor.skip_reason() {
            ui.weak(reason);
        }
    }
    if !outdated && !canceled && !check.success && !check.diagnostics.is_empty() {
        widgets::diagnostics::disclosure(ui, "Compiler diagnostics", &check.diagnostics);
    }
    widgets::dialog::disclosure(
        ui,
        "Check details",
        ui.make_persistent_id("hardware-check-details"),
        false,
        |ui| show_details(ui, check, previous),
    );
}

fn show_details(ui: &mut egui::Ui, check: &HardwareCheck, previous: bool) {
    if previous {
        ui.weak(if check.success {
            "Previous compilation check passed"
        } else {
            "Previous compilation check failed"
        });
        ui.label(check.constructor.label(check.success));
    }
    if previous && let Some(reason) = check.constructor.skip_reason() {
        ui.weak(reason);
    }
    use widgets::inspector::readout;
    readout(ui, "Build environment", "Managed Linux", "");
    readout(ui, "Host", &check.host.to_string(), "");
    readout(
        ui,
        "Target environment",
        check.target.environment.as_str(),
        "",
    );
    ui.weak("Rust target");
    ui.add(
        egui::Label::new(egui::RichText::new(check.target.rust_target.as_str()).monospace())
            .wrap()
            .selectable(true),
    );
    if check.runtime_apt.is_empty() {
        ui.weak("No runtime APT packages declared.");
    } else {
        ui.strong("Runtime APT packages");
        for requirement in &check.runtime_apt {
            ui.label(requirement.to_string());
        }
    }
    if check.success
        && let Err(error) = &check.rust_inputs
    {
        widgets::diagnostics::disclosure(ui, "Rust freshness diagnostics", error);
    }
    if (check.success || previous) && !check.diagnostics.is_empty() {
        widgets::diagnostics::disclosure(ui, "Compiler diagnostics", &check.diagnostics);
    }
}
