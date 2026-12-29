//! Non-executing setup checks over the current resolved world and resource plan.
use super::*;
use crate::integration_ui::{self, timing};
use crate::powered::{
    HostMode,
    build::{LinuxHosts, LinuxReadiness},
};
use crate::resources::{Issue, IssueKind, Plan, SamplingTarget, Scope};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone)]
struct Checks {
    entry: PathBuf,
    revision: u64,
    host_mode: HostMode,
    devices_only: bool,
    linux_hosts: Result<LinuxHosts, String>,
    issues: Arc<[Issue]>,
}

fn repair_label(kind: &IssueKind) -> &'static str {
    match kind {
        IssueKind::Execution => "Review Component…",
        IssueKind::RequiredExecution => "Choose System Host…",
        IssueKind::DriverPeriod => "Review callback period…",
        IssueKind::ComputingCapacity(_) => "Review Computing limits…",
        IssueKind::PerceptionBudget(_) => "Review sensor…",
        IssueKind::ComputingPower(_) | IssueKind::PhysicalPower | IssueKind::PowerSelection => {
            "Review power supply…"
        }
        _ => "Review setup…",
    }
}

pub(crate) struct Setup {
    issues: Arc<[Issue]>,
    world_problem: Option<String>,
    checking_assets: bool,
    scenario_test: bool,
    test_source_error: Option<String>,
    linux: Result<LinuxReadiness, String>,
}

pub(crate) fn inspect(ctx: &egui::Context, editor: &Editor) -> Option<Setup> {
    inspect_world(Some(ctx), editor, false)
}

pub(crate) fn inspect_test(ctx: &egui::Context, editor: &Editor) -> Option<Setup> {
    inspect_world(Some(ctx), editor, true)
}

pub(super) fn inspect_command(editor: &Editor) -> Option<Setup> {
    inspect_world(None, editor, false)
}

/// Keep the reason for stopping next to Play, even with the Console closed.
fn world_problem(editor: &Editor, root: &crate::resolution::ResolvedRoot) -> Option<String> {
    if let Some(source) = root.diagnostics.first() {
        let path = source
            .path
            .strip_prefix(&root.package)
            .ok()
            .or_else(|| {
                let origin = root.definitions.get(&source.path)?;
                source.path.strip_prefix(&origin.package).ok()
            })
            .unwrap_or(&source.path);
        let issue = &source.issue.diagnostic;
        return Some(format!(
            "{}:{}:{}\n{}",
            path.display(),
            issue.line,
            issue.column,
            issue.message
        ));
    }
    if let Some(issue) = editor.graph.as_ref().and_then(|graph| graph.issues.first()) {
        return Some(issue.clone());
    }
    editor.assets.errors.first().map(ToString::to_string)
}

fn inspect_world(
    ctx: Option<&egui::Context>,
    editor: &Editor,
    scenario_test: bool,
) -> Option<Setup> {
    let root = editor.resolved.as_ref()?;
    let world = root.world.as_ref()?;
    let host_mode = if scenario_test {
        HostMode::LinuxVm
    } else {
        editor.run.host_mode()
    };
    let devices_only = !scenario_test && crate::try_system::devices_only(editor);
    let key = egui::Id::new(("world-setup-checks", devices_only));
    let cached = ctx.and_then(|ctx| ctx.data(|data| data.get_temp::<Checks>(key)));
    let checks = cached
        .filter(|checks| {
            checks.entry == root.entry
                && checks.revision == editor.revision
                && checks.host_mode == host_mode
                && checks.devices_only == devices_only
        })
        .unwrap_or_else(|| {
            let step_ns = world.environment.step_ns;
            let plan = if devices_only {
                Plan::devices(root, step_ns)
            } else {
                Plan::resolve(root, step_ns)
            };
            let linux_hosts = if !devices_only && host_mode == HostMode::LinuxVm {
                LinuxHosts::from_plan(&plan)
            } else {
                Ok(LinuxHosts::default())
            };
            let issues = plan.issues;
            let checks = Checks {
                entry: root.entry.clone(),
                revision: editor.revision,
                host_mode,
                devices_only,
                linux_hosts,
                issues: issues.into(),
            };
            if let Some(ctx) = ctx {
                ctx.data_mut(|data| data.insert_temp(key, checks.clone()));
            }
            checks
        });
    let test_source_error = if scenario_test
        && let crate::source::Definition::Scenario(scenario) = root.root().definition()
        && let Some(program) = &scenario.program
    {
        crate::scenario::program_manifest(root, program).err()
    } else {
        None
    };
    let linux = if test_source_error.is_some() {
        Ok(LinuxReadiness::Ready)
    } else {
        checks.linux_hosts.and_then(|hosts| {
            if scenario_test {
                hosts.with_scenario().readiness()
            } else {
                hosts.readiness()
            }
        })
    };
    Some(Setup {
        issues: checks.issues,
        world_problem: world_problem(editor, root),
        checking_assets: editor.assets.is_loading(),
        scenario_test,
        test_source_error,
        linux,
    })
}

pub(crate) fn show(ui: &mut egui::Ui, editor: &mut Editor, ready: Option<&str>) {
    if let Some(setup) = inspect_test(ui.ctx(), editor) {
        setup.show(ui, editor, ready, None);
    }
}

impl Setup {
    #[cfg(unix)]
    pub(super) fn require_playable(&self) -> Result<(), String> {
        if let Some(reason) = self.source_blocker() {
            return Err(reason.to_owned());
        }
        self.linux.as_ref().map(|_| ()).map_err(Clone::clone)
    }

    pub(crate) fn blocked(&self) -> bool {
        self.source_blocker().is_some() || self.linux.is_err()
    }

    pub(crate) fn test_source_error(&self) -> Option<&str> {
        self.test_source_error.as_deref()
    }

    fn source_blocker(&self) -> Option<&str> {
        self.test_source_error
            .as_deref()
            .or(self.world_problem.as_deref())
            .or_else(|| {
                self.issues
                    .iter()
                    .find(|issue| !self.scenario_test || !issue.warning_in_scenario())
                    .map(|issue| issue.message.as_str())
            })
    }

    pub(super) fn show(
        self,
        ui: &mut egui::Ui,
        editor: &mut Editor,
        ready: Option<&str>,
        invoker: Option<egui::Id>,
    ) {
        if let Some(anchor) = self.status(ui, ready) {
            self.repair_menu(&anchor, editor, invoker);
        }
    }

    pub(crate) fn status(&self, ui: &mut egui::Ui, ready: Option<&str>) -> Option<egui::Response> {
        if !self.blocked() && !self.issues.is_empty() {
            return Some(
                ui.button(egui::RichText::new("Setup warnings").color(theme::WARNING.color())),
            );
        }
        if !self.blocked() {
            if self.checking_assets {
                ui.weak("Checking setup…");
            } else if let Ok(LinuxReadiness::Setup(plan)) = self.linux {
                let download_mb = plan.download_size() as f64 / 1e6;
                let action = if self.scenario_test { "Run" } else { "Play" };
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!("{action} downloads {download_mb:.0} MB"))
                            .color(theme::SECONDARY.color()),
                    )
                    .extend(),
                )
                .on_hover_text(plan.download_notice());
            } else if let Some(ready) = ready {
                ui.colored_label(theme::SUCCESS.color(), ready)
                    .on_hover_text(
                        "Setup checks passed. Play checks the files and builds only when needed.",
                    );
            }
            return None;
        }
        let label = if self.test_source_error.is_some() {
            "Test source unavailable"
        } else if self.linux.is_err() && self.source_blocker().is_none() {
            "Build unavailable"
        } else {
            "Setup needed"
        };
        Some(ui.button(egui::RichText::new(label).color(theme::WARNING.color())))
    }

    pub(crate) fn repair_menu(
        self,
        anchor: &egui::Response,
        editor: &mut Editor,
        invoker: Option<egui::Id>,
    ) {
        let Self {
            issues,
            world_problem,
            scenario_test,
            test_source_error,
            linux,
            ..
        } = self;
        let mut repair = None;
        let align = if anchor.rect.center().y > anchor.ctx.viewport_rect().center().y {
            egui::RectAlign::TOP_START
        } else {
            egui::RectAlign::BOTTOM_START
        };
        widgets::submenu::popup_invoked(anchor, invoker, align, |ui| {
            ui.set_width(360_f32.min(ui.ctx().viewport_rect().width() - 32.));
            egui::ScrollArea::vertical()
                .max_height(300.)
                .show(ui, |ui| {
                    if let Some(error) = &test_source_error {
                        ui.label(error);
                        ui.weak("Restore the manifest or choose another one in Configure test.");
                    }
                    if scenario_test && issues.iter().any(Issue::warning_in_scenario) {
                        ui.weak("Drivers without a Computing Host stay inactive during the test.");
                    }
                    if let Some(problem) = &world_problem {
                        ui.add(egui::Label::new(problem).wrap().selectable(true));
                        let console = ui.button("Open Console");
                        widgets::submenu::register_item(
                            ui,
                            &console,
                            egui::accesskit::Role::MenuItem,
                        );
                        if console.clicked() {
                            crate::workbench::open_current_issues(editor);
                            crate::scenario_ui::cancel_native_task(editor, false);
                            crate::scenario_ui::dismiss_results(editor);
                            ui.close();
                        }
                    }
                    if issues
                        .iter()
                        .any(|issue| matches!(issue.kind, IssueKind::Sampling(..)))
                    {
                        ui.weak(timing::Context::for_editor(editor).rule());
                    }
                    let mut groups = BTreeMap::<&Scope, Vec<&Issue>>::new();
                    for issue in issues.iter() {
                        groups.entry(&issue.scope).or_default().push(issue);
                    }
                    for (scope, issues) in groups {
                        ui.add_space(4.);
                        ui.strong(integration_ui::scope_name(editor, scope));
                        for (index, issue) in issues.into_iter().enumerate() {
                            let row = ui
                                .push_id((scope, index), |ui| issue_row(ui, editor, issue))
                                .inner;
                            widgets::submenu::register_item(
                                ui,
                                &row,
                                egui::accesskit::Role::MenuItem,
                            );
                            if row.clicked() {
                                repair = Some(issue.clone());
                                ui.close();
                            }
                        }
                    }
                    if let Err(error) = &linux {
                        ui.label(error);
                    }
                });
        });
        if let Some(issue) = repair {
            crate::scenario_ui::review_setup(editor);
            crate::scenario_ui::dismiss_results(editor);
            crate::integration_ui::open_issue(editor, &issue);
        }
    }
}

fn issue_row(ui: &mut egui::Ui, editor: &Editor, issue: &Issue) -> egui::Response {
    if let IssueKind::Sampling(target, sampling) = &issue.kind {
        let capability = integration_ui::sampling_name(editor, issue, target);
        let detail = timing::mismatch_summary(**sampling);
        let label = format!("{capability} · {detail}");
        let button = egui::Button::new(&label)
            .shortcut_text("›")
            .wrap()
            .min_size(egui::vec2(ui.available_width(), 32.));
        let response = ui.add(button);
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_label(label.as_str()));
        theme::focus(ui, &response);
        response.on_hover_text("Review timing in Properties")
    } else {
        if let IssueKind::PerceptionBudget(id) = &issue.kind {
            ui.strong(integration_ui::sampling_name(
                editor,
                issue,
                &SamplingTarget::Capability(id.clone()),
            ));
        }
        ui.label(&issue.message);
        ui.button(repair_label(&issue.kind))
    }
}
