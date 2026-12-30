//! Explicit hardware testing and its device connection controls.

mod controller;
mod enrollment;
mod state;
pub(crate) use state::{STOP_BEFORE_LEAVING, State};

use bevy_egui::egui;
use phoxal_host::{
    Observation, PackageStatus,
    management::{
        HostEnvironment, SandboxStatus,
        hardware::{ExecutionAuthority, HardwareState, StopReason},
    },
};

use crate::{
    app::Editor,
    ui::{
        self, theme,
        widgets::{self, Action as Button},
    },
};

use state::Action;

use phoxal::model::identity::DefinitionUid;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(super) struct Benches {
    selected: Option<Bench>,
    owner: Option<PathBuf>,
    scan: Option<crate::preparation::Job<Vec<Bench>>>,
    known: Vec<Bench>,
}

struct Bench {
    definition: DefinitionUid,
    path: PathBuf,
    name: String,
    detail: String,
}

fn read_bench(path: &Path, source: &Path, uid: &DefinitionUid) -> Result<Bench, String> {
    let root = crate::resolution::resolve(path)?;
    root.require_valid()?;
    let matching: Vec<_> = root
        .occurrences
        .iter()
        .filter(|item| item.source == source && &item.definition == uid)
        .map(|item| root.occurrence_name(item).to_owned())
        .collect();
    if root.root().kind() != crate::source::Kind::System || matching.is_empty() {
        return Err("Choose a saved System that references this Component.".into());
    }
    let host = root.system_host(&[]).map_or_else(
        || "No execution Host".to_owned(),
        |host| format!("Host {}", host.capability),
    );
    let detail = format!("{} · {host}", matching.join(", "));
    Ok(Bench {
        definition: root
            .root()
            .header()
            .uid
            .clone()
            .ok_or("Missing bench System UID")?,
        name: root.root().header().name.clone(),
        path: root.entry,
        detail,
    })
}

impl Benches {
    fn update(&mut self, source: &Path, uid: &DefinitionUid, recents: &[PathBuf]) {
        if self.owner.as_deref() != Some(source) {
            self.owner = Some(source.into());
            self.selected = None;
            self.known.clear();
            let beside = source.with_file_name(crate::source::Kind::System.entry());
            let paths: Vec<_> = std::iter::once(beside)
                .chain(recents.iter().take(24).cloned())
                .collect();
            let (source, uid) = (source.to_path_buf(), uid.clone());
            self.scan = Some(crate::preparation::Job::spawn(move |cancel| {
                let mut known = Vec::new();
                for path in paths {
                    if cancel.load(std::sync::atomic::Ordering::Acquire) {
                        break;
                    }
                    if crate::resolution::read_source(&path)
                        .is_ok_and(|document| document.kind() == crate::source::Kind::System)
                        && let Ok(bench) = read_bench(&path, &source, &uid)
                        && !known
                            .iter()
                            .any(|existing: &Bench| existing.path == bench.path)
                    {
                        known.push(bench);
                    }
                }
                Ok(known)
            }));
        }
        if let Some(result) = self.scan.as_mut().and_then(|job| job.poll()) {
            self.scan = None;
            self.known = result.unwrap_or_default();
        }
    }
}

pub(super) fn show(ui: &mut egui::Ui, editor: &mut Editor) {
    let content_width = (ui.available_width() - 48.).clamp(0., 1072.);
    use crate::source::Kind;

    let component = editor
        .document()
        .filter(|document| document.kind() == Kind::Component);
    if let Some((source, uid)) = editor
        .active
        .clone()
        .zip(component.as_ref().and_then(|doc| doc.header().uid.clone()))
    {
        editor
            .activity
            .component_hardware
            .update(&source, &uid, &editor.preferences.recents);
        let picker = &mut editor.activity.component_hardware_picker;
        if let Some(result) = picker.as_mut().and_then(|job| job.poll()) {
            *picker = None;
            match result.and_then(|path| {
                path.map(|path| read_bench(&path, &source, &uid))
                    .transpose()
            }) {
                Ok(Some(bench)) => editor.activity.component_hardware.selected = Some(bench),
                Ok(None) => {}
                Err(error) => editor.fail(error),
            }
        }
    }
    let system = if component.is_some() {
        editor
            .activity
            .component_hardware
            .selected
            .as_ref()
            .map(|bench| bench.path.clone())
    } else {
        editor.active.clone().filter(|_| !editor.untitled())
    };
    let owner = if component.is_some() {
        system.clone()
    } else {
        super::activity::project_manifest(editor)
            .map(std::path::Path::to_owned)
            .or_else(|| system.clone())
    };
    let mut state = std::mem::take(&mut editor.activity.hardware);
    state.sync(editor, owner.as_deref());
    state.poll(editor, ui.ctx());
    if system.is_none() && component.is_some() {
        widgets::surface::Surface::Canvas.frame().show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.add_space((ui.available_height() * 0.18).clamp(20., 120.));
            ui.vertical_centered(|ui| component_bench(ui, editor, &state));
        });
        editor.activity.hardware = state;
        return;
    }
    let available = state.controller.available() && !state.confirming;
    let active = state.run().is_some_and(|run| {
        matches!(
            run.state,
            HardwareState::Active { .. } | HardwareState::Stopping | HardwareState::Stopped { .. }
        )
    });
    if available && active && !state.controller.setup {
        inspect(ui, editor, &mut state);
        editor.activity.hardware = state;
        return;
    }
    widgets::surface::Surface::Canvas.frame().show(ui, |ui| {
        ui.set_min_size(ui.available_size());
        egui::Frame::NONE
            .inner_margin(egui::Margin {
                left: 24,
                right: 24,
                top: 18,
                bottom: 10,
            })
            .show(ui, |ui| {
                ui.set_width(content_width);
                ui.label(egui::RichText::new("Hardware test").font(ui::typography::semibold(22.)));
                if state.connection.is_none() && !state.locks_navigation() {
                    ui.weak("For physical devices. You will review the target and authorize the test before it starts.");
                }
                super::source_conflict(ui, editor);
                if system.is_some() {
                    authority_strip(ui, &mut state);
                    if available && active && ordinary(ui, "Inspect robot", true).clicked() {
                        state.controller.setup = false;
                    }
                    if !available && !state.confirming {
                        commands(ui, &mut state, editor);
                    }
                }
            });
        let mut content = egui::ScrollArea::vertical()
            .id_salt("physical-test")
            .auto_shrink([false, false]);
        if std::mem::take(&mut state.reveal_execution) {
            content = content.vertical_scroll_offset(0.);
        }
        content.show(ui, |ui| {
            egui::Frame::NONE
                .inner_margin(egui::Margin {
                    left: 24,
                    right: 24,
                    top: 0,
                    bottom: 24,
                })
                .show(ui, |ui| {
                    ui.set_width(content_width);
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                    if component.is_some() {
                        component_bench(ui, editor, &state);
                        ui.add_space(12.);
                    }
                    if system.is_none() {
                        if component.is_none() {
                            ui.weak("Save this System and assign its execution Host.");
                        }
                        return;
                    }
                    if let Some(action) = state.action().filter(|action| {
                        !matches!(
                            action,
                            Action::Refresh | Action::Stop | Action::Activate | Action::Build
                        )
                    }) {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(action.progress());
                        });
                        ui.add_space(4.);
                    }
                    if let Some(error) = &state.error {
                        ui.colored_label(theme::ERROR.color(), error);
                        ui.add_space(4.);
                    }
                    ui.separator();
                    ui.add_space(8.);
                    if ui.available_width() >= 760. {
                        let spacing = ui.spacing().item_spacing.x;
                        ui.scope(|ui| {
                            ui.spacing_mut().item_spacing.x = 24.;
                            ui.columns(2, |columns| {
                                for column in &mut *columns {
                                    column.spacing_mut().item_spacing.x = spacing;
                                }

                                host(&mut columns[1], &mut state);
                                separate(&mut columns[1]);
                                candidate(&mut columns[0], editor, &mut state, system.as_deref());
                                separate(&mut columns[0]);
                                readiness(&mut columns[0], &mut state, editor.dirty());
                                execution(&mut columns[1], &mut state, editor.dirty());
                            });
                        });
                    } else {
                        host(ui, &mut state);
                        separate(ui);
                        execution(ui, &mut state, editor.dirty());

                        separate(ui);
                        candidate(ui, editor, &mut state, system.as_deref());
                        separate(ui);
                        readiness(ui, &mut state, editor.dirty());
                    }
                });
        });
    });
    editor.activity.hardware = state;
}

fn component_bench(ui: &mut egui::Ui, editor: &mut Editor, state: &State) {
    let picker_open = editor.activity.component_hardware_picker.is_some();
    let ready = !picker_open && !state.locks_navigation() && state.can_act();
    let benches = &mut editor.activity.component_hardware;
    let bench = benches.selected.as_ref();
    let mut selected = None;
    let choose = widgets::surface::Surface::Card.frame().inner_margin(16.).show(ui, |ui| {
        ui.set_width(ui.available_width().min(534.));
        if let Some(Bench { path, name, detail,.. }) = bench {
            ui.weak("Bench System");
            ui.add(egui::Label::new(egui::RichText::new(name).font(ui::typography::semibold(16.)))
                .truncate()).on_hover_text(path.display().to_string());
            ui.weak(detail);
        } else {
                ui.label(egui::RichText::new("Test on hardware").font(ui::typography::semibold(22.)));
                ui.label("Choose a saved System with this Component, an execution Host, and device connections.");
        }
        ui.add_space(8.);
        if benches.scan.is_some() {
            ui.label("Finding recent bench Systems…");
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        for item in &benches.known {
            if bench.is_some_and(|active| active.path == item.path) {
                continue;
            }
            if widgets::button::list_action(ui, ui::icons::Icon::System, &item.name, ready)
                .on_hover_text(format!("{}\n{}", item.detail, item.path.display())).clicked()
            {
                selected = Some(item.path.clone());
            }
        }
        widgets::button::icon_action(ui, ui::icons::Icon::Folder,
                if bench.is_some() { "Change bench System…" } else { "Choose bench System…" },
            if bench.is_some() { Button::Ordinary } else { Button::Primary }, ready)
            .on_disabled_hover_text(if picker_open { "The file picker is open." } else { "Wait for the current hardware operation to finish." })
            .clicked()
    }).inner;
    if let Some(path) = selected
        && let Some((source, uid)) = editor
            .active
            .as_ref()
            .zip(editor.document().and_then(|doc| doc.header().uid.clone()))
    {
        match read_bench(&path, source, &uid) {
            Ok(bench) => editor.activity.component_hardware.selected = Some(bench),
            Err(error) => editor.fail(error),
        }
    }
    if choose {
        editor.activity.component_hardware_picker = Some(crate::dialogs::pick_file(
            "Choose a saved System containing this Component",
            "Phoxal System",
            &["xml"],
        ));
    }
}

fn authority_strip(ui: &mut egui::Ui, state: &mut State) {
    let unknown = state.execution_unknown() || state.unconfirmed_release();
    let (label, color, detail) = if unknown {
        (
            "Hardware state unknown",
            theme::ERROR.color(),
            if state.connection_error.is_some() {
                "Connection lost. Studio cannot confirm Stop or resource release."
            } else {
                "The Host no longer reports the previous test. Verify that the attached hardware is safe."
            },
        )
    } else if state.stop_requested() {
        (
            "Stop requested",
            theme::WARNING.color(),
            "Waiting for the Host to confirm resource release.",
        )
    } else if state.starting_supervision() || state.action() == Some(Action::Activate) {
        (
            "Authorizing hardware",
            theme::WARNING.color(),
            "Waiting for the Host to activate the test.",
        )
    } else if let Some(run) = state.run() {
        let (label, color) = phase(&run.state);
        let detail = match &run.state {
            HardwareState::Preparing => {
                "The Host is checking bindings and initializing the application."
            }
            HardwareState::Ready { .. } => "The application is prepared. Driver I/O is disabled.",
            HardwareState::Activating { .. } | HardwareState::Active { .. } => "",
            HardwareState::Stopped { reason, .. } => stop_reason(*reason),
            HardwareState::Faulted { .. } => "Review the failure before starting another test.",
            HardwareState::Stopping => "Waiting for the Host to confirm resource release.",
        };
        (label, color, detail)
    } else {
        return;
    };
    ui.add_space(6.);
    let fill = if unknown {
        theme::DESTRUCTIVE.color()
    } else {
        theme::STRUCTURE.color()
    };
    egui::Frame::NONE
        .fill(fill)
        .stroke(egui::Stroke::new(
            1.,
            if unknown {
                color
            } else {
                theme::DIVIDER.color()
            },
        ))
        .corner_radius(theme::CARD_RADIUS)
        .inner_margin(egui::Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 0.),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    if pinned_stop(state) {
                        stop_test(ui, state);
                    }
                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.label(
                            egui::RichText::new(label)
                                .font(ui::typography::semibold(15.))
                                .color(color),
                        );
                        if !detail.is_empty() {
                            ui.label(detail);
                        }
                        if unknown {
                            if state.connection_error.is_some() {
                                let mut facts = Vec::new();
                                if let Some(run) = state.run() {
                                    facts.push(format!(
                                        "Last Host report · {}",
                                        phase(&run.state).0
                                    ));
                                }
                                if let Some(host) = &state.connection {
                                    facts.push(format!(
                                        "Last known · {} · {}",
                                        host_heading(host.environment),
                                        state.address,
                                    ));
                                }
                                if !facts.is_empty() {
                                    ui.weak(facts.join("  |  "));
                                }
                            }
                        } else {
                            authority_context(ui, state);
                        }
                    });
                },
            );
        });
}

fn authority_context(ui: &mut egui::Ui, state: &State) {
    let mut facts = Vec::new();
    if !state.stop_requested()
        && let Some(run) = state.run()
        && let HardwareState::Active {
            authority,
            duration_ms,
        }
        | HardwareState::Activating {
            authority,
            duration_ms,
        } = run.state
    {
        let mode = match authority {
            ExecutionAuthority::Supervised => "Supervised",
            ExecutionAuthority::Autonomous => "Autonomous",
        };
        let time = if let Some(remaining) = state.remaining_ms(std::time::Instant::now()) {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(250));
            if remaining > 0 {
                format!("{} s remaining", remaining.div_ceil(1000))
            } else {
                "Time limit reached · Awaiting Host confirmation".into()
            }
        } else {
            format!("{} s maximum", duration_ms as f64 / 1000.)
        };
        facts.push(format!("{mode} · {time}"));
    }
    if let Some(host) = &state.connection {
        let address = &state.address;
        let label = match host.environment {
            HostEnvironment::Unspecified => host
                .operating_system
                .pretty_name
                .as_deref()
                .or(host.operating_system.id.as_deref())
                .unwrap_or("Development Host"),
            environment => host_heading(environment),
        };
        facts.push(format!("{label} · {address}"));
    }
    if !facts.is_empty() {
        ui.weak(facts.join("  |  "));
    }
}

pub(crate) fn stop_reason(reason: StopReason) -> &'static str {
    match reason {
        StopReason::Requested => "Stopped by the workstation",
        StopReason::PreparationExpired => "Preparation expired",
        StopReason::WorkstationRevoked => "Workstation approval was revoked",
        StopReason::ServiceStopped => "Host service stopped",
        StopReason::DurationElapsed => "Duration elapsed",
        StopReason::AuthorityExpired => "Supervision expired",
    }
}

fn pinned_stop(state: &State) -> bool {
    state.starting_supervision()
        || state.action() == Some(Action::Activate)
        || state.run().is_some_and(|run| {
            matches!(
                run.state,
                HardwareState::Activating { .. }
                    | HardwareState::Active { .. }
                    | HardwareState::Stopping
            )
        })
}

fn stop_test(ui: &mut egui::Ui, state: &mut State) {
    let stopping = state.stop_requested();
    let connected = state.connection.is_some() && state.connection_error.is_none();
    if widgets::button::action(
        ui,
        if stopping { "Stopping…" } else { "Stop Test" },
        Button::Dangerous,
        state.can_act() && connected && state.owns_run() && !stopping,
    )
    .on_disabled_hover_text(if !connected {
        "Reconnect to the Development Host to request Stop."
    } else if stopping {
        "Waiting for the Host to confirm Stop."
    } else if !state.owns_run() {
        "This test is controlled by another workstation."
    } else {
        "Waiting for the Host to finish the current request."
    })
    .clicked()
    {
        state.confirming = false;
        state.submit(Action::Stop);
    }
}

fn inspect(ui: &mut egui::Ui, editor: &mut Editor, state: &mut State) {
    use super::structure;
    use crate::ui::widgets::surface::Surface;
    if !structure::collapsed(editor) {
        structure::panel(ui, editor, |ui, editor| {
            let query = structure::heading(ui, editor, false);
            egui::ScrollArea::vertical().show(ui, |ui| state.controller.browser(ui, &query));
        });
    }
    egui::Panel::top("hardware-session")
        .frame(Surface::Chrome.frame().inner_margin(6.))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if structure::collapsed(editor) && ordinary(ui, "Show Browser", true).clicked() {
                    structure::set_collapsed(editor, false);
                }
                if ordinary(ui, "Test setup", true).clicked() {
                    state.controller.setup = true;
                }
                ui.strong("Hardware test");
                if editor
                    .document()
                    .is_some_and(|doc| doc.kind() == crate::source::Kind::Component)
                    && let Some(bench) = &editor.activity.component_hardware.selected
                {
                    ui.weak(format!("Bench · {}", bench.name));
                }
                ui.weak("Controller feedback");
            });
            authority_strip(ui, state);
            if let Some(error) = &state.error {
                ui.colored_label(theme::ERROR.color(), error);
            }
        });
    let area = ui.available_rect_before_wrap();
    editor.canvas = egui::Rect::from_min_size(area.min, egui::Vec2::ZERO);
    let robot = state.controller.has_data();
    let fields = state.controller.fields();
    std::mem::swap(state, &mut editor.activity.hardware);
    super::dashboard::show(ui, editor, area, true, robot, fields);
    std::mem::swap(state, &mut editor.activity.hardware);
    if !editor.activity.dashboard.commands_visible {
        state.controller.release();
    } else if state.controller.needs_controls() {
        let system = editor
            .activity
            .component_hardware
            .selected
            .as_ref()
            .filter(|_| {
                editor
                    .document()
                    .is_some_and(|doc| doc.kind() == crate::source::Kind::Component)
            })
            .map(|bench| bench.name.clone())
            .or_else(|| editor.document().map(|doc| doc.header().name.clone()))
            .unwrap_or_default();
        if !crate::ui::controller::floating(
            ui,
            super::dashboard::command_area(area),
            None,
            &system,
            |ui| commands(ui, state, editor),
        ) {
            state.controller.release();
        }
    }
}

pub(super) fn subscribe(editor: &mut Editor, ids: &[String]) {
    editor.activity.hardware.controller.subscribe(ids);
}

pub(super) fn data(ui: &mut egui::Ui, editor: &mut Editor) {
    let state = &mut editor.activity.hardware;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            state.controller.data(ui, state.connection_error.is_none());
        });
}

fn commands(ui: &mut egui::Ui, state: &mut State, editor: &mut Editor) {
    if state.confirming {
        return;
    }
    let unavailable = state.command_unavailable();
    let ended = state.run().is_some_and(|run| {
        matches!(
            run.state,
            HardwareState::Stopped { .. } | HardwareState::Faulted { .. }
        )
    });
    let owner = editor
        .document()
        .and_then(|d| {
            if d.kind() == crate::source::Kind::Component {
                editor
                    .activity
                    .component_hardware
                    .selected
                    .as_ref()
                    .map(|bench| bench.definition.to_string())
            } else {
                d.header().uid.as_ref().map(ToString::to_string)
            }
        })
        .unwrap_or_default();
    controller::show(
        ui,
        &mut state.controller,
        unavailable,
        ended,
        state.connection_error.is_none(),
        &mut editor.preferences,
        &owner,
    );
}

fn host(ui: &mut egui::Ui, state: &mut State) {
    let environment = state
        .connection
        .as_ref()
        .map_or(HostEnvironment::Unspecified, |host| host.environment);
    if let Some(host) = &state.connection {
        heading(ui, host_heading(environment));
        if let Some(error) = &state.connection_error {
            ui.weak("Last known Host · Connection lost");
            widgets::diagnostics::disclosure(ui, "Connection details", error);
        } else {
            ui.colored_label(theme::SUCCESS.color(), "Connected · Enrolled");
        }
        let os = &host.operating_system;
        ui.label(format!(
            "{} · {}",
            os.pretty_name
                .as_deref()
                .or(os.id.as_deref())
                .unwrap_or("Unknown operating system"),
            host.architecture
        ));
        ui.monospace(&state.address);
        egui::CollapsingHeader::new("Host details").show(ui, |ui| {
            widgets::text_field::read_only(ui, "Fingerprint", &host.fingerprint);
            if environment == HostEnvironment::Unspecified {
                ui.weak("Environment not declared");
            }
            ui.weak(format!("Service {}", host.service_version));
        });
        let sandbox_blocked = matches!(host.sandbox, SandboxStatus::Blocked { .. });
        if let SandboxStatus::Blocked { diagnostic } = &host.sandbox {
            ui.colored_label(theme::ERROR.color(), "Hardware sandbox unavailable");
            ui.weak("Check Bubblewrap on the Host, then recheck.");
            widgets::diagnostics::disclosure(ui, "Setup details", diagnostic);
        }
        ui.horizontal_wrapped(|ui| {
            if sandbox_blocked
                && ordinary(
                    ui,
                    "Recheck Host",
                    state.can_act() && state.connection_error.is_none(),
                )
                .clicked()
                && let Err(error) = state.connect()
            {
                state.connection_error = Some(error);
            }
            if ordinary(
                ui,
                "Change Host…",
                state.can_act() && !state.locks_navigation(),
            )
            .on_disabled_hover_text(STOP_BEFORE_LEAVING)
            .clicked()
            {
                state.change_host();
            }
        });
        return;
    }

    if state.enrollment_flow.show(ui) {
        return;
    }

    heading(ui, host_heading(environment));
    ui.add_enabled_ui(state.can_act(), |ui| {
        ui.horizontal_wrapped(|ui| {
            let search_action =
                if state.candidate.is_some() && state.address.is_empty() && !state.manual_address {
                    Button::Primary
                } else {
                    Button::Ordinary
                };
            if widgets::button::action(ui, "Find Nearby Hosts", search_action, !state.searching())
                .clicked()
            {
                state.find_hosts();
            }
            if ordinary(ui, "Enroll Host…", true)
                .on_hover_text("Open a one-time invitation created on the Development Host.")
                .clicked()
            {
                state.enrollment_flow.begin();
            }
            if state.enrollment_flow.request_hidden()
                && ordinary(ui, "Show Request", true).clicked()
            {
                state.enrollment_flow.reveal_request();
            }
            if ordinary(
                ui,
                if state.manual_address {
                    "Hide Address"
                } else {
                    "Enter Address…"
                },
                true,
            )
            .clicked()
            {
                state.manual_address = !state.manual_address;
                state.selected_host = None;
            }
        });
        nearby_hosts(ui, state);
        host_endpoint(ui, state);
    });
    if let Some(error) = &state.connection_error {
        ui.colored_label(
            theme::ERROR.color(),
            "Couldn’t connect to the Development Host",
        );
        ui.weak("Check that the Host is running and verify its address and enrollment.");
        widgets::diagnostics::disclosure(ui, "Connection details", error);
    }
}

fn nearby_hosts(ui: &mut egui::Ui, state: &mut State) {
    if state.searching() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.weak("Looking for Development Hosts on the local network…");
        });
    } else if let Some(error) = &state.discovery_error {
        ui.weak("Nearby Hosts are unavailable. Enter an address to connect.");
        widgets::diagnostics::disclosure(ui, "Discovery details", error);
    } else if let Some(hosts) = &state.nearby {
        if hosts.is_empty() {
            ui.weak("No nearby Hosts found. Search again or enter an address.");
            #[cfg(target_os = "macos")]
            ui.weak("Check that Phoxal is allowed in System Settings → Privacy & Security → Local Network, then search again.");
            return;
        }
        let mut selected = None;
        egui::ScrollArea::vertical()
            .id_salt("nearby-development-hosts")
            .max_height(168.)
            .show(ui, |ui| {
                for host in hosts {
                    let label = format!("{} · {}", host.name, host.address);
                    if ui
                        .add(
                            egui::Button::selectable(
                                state.selected_host.as_ref() == Some(host),
                                &label,
                            )
                            .truncate(),
                        )
                        .on_hover_text(&label)
                        .clicked()
                    {
                        selected = Some(host.clone());
                    }
                }
            });
        if let Some(host) = selected {
            state.select_host(host);
        }
    }
}

fn host_endpoint(ui: &mut egui::Ui, state: &mut State) {
    if state.manual_address {
        widgets::text_field::labeled_with(ui, "IP address and port", &mut state.address, |edit| {
            edit.hint_text("192.168.1.40:7447")
        });
    } else if let Some(host) = &state.selected_host {
        ui.weak(format!("Selected · {}", host.name));
    } else if !state.address.trim().is_empty() {
        ui.weak(format!("Remembered Host · {}", state.address));
    } else {
        return;
    }
    let has_enrollment = !state.enrollment.trim().is_empty();
    if state.manual_address {
        if enrollment::is_managed_directory(std::path::Path::new(&state.enrollment)) {
            ui.weak("Workstation enrollment saved locally")
                .on_hover_text(&state.enrollment);
        } else {
            widgets::text_field::labeled_with(
                ui,
                "Enrollment folder",
                &mut state.enrollment,
                |edit| edit.hint_text("Choose an approved workstation enrollment"),
            );
        }
    }
    ui.horizontal_wrapped(|ui| {
        let enabled = !state.address.trim().is_empty() && !state.enrollment.trim().is_empty();
        if primary(ui, "Connect", enabled)
            .on_disabled_hover_text("Choose the workstation enrollment for this Host.")
            .clicked()
            && let Err(error) = state.connect()
        {
            state.connection_error = Some(error);
        }
        if ordinary(
            ui,
            if has_enrollment {
                "Change Enrollment…"
            } else {
                "Choose Enrollment…"
            },
            true,
        )
        .on_hover_text(&state.enrollment)
        .clicked()
        {
            state.picker = Some(crate::dialogs::pick_folder(
                "Choose the workstation enrollment folder",
            ));
        }
    });
}

fn host_heading(environment: HostEnvironment) -> &'static str {
    match environment {
        HostEnvironment::Physical => "Physical Host",
        HostEnvironment::Emulated => "Emulated Host",
        HostEnvironment::Unspecified => "Development Host",
    }
}

fn candidate(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    state: &mut State,
    system: Option<&std::path::Path>,
) {
    heading(ui, "Hardware Candidate");
    let building = state.action() == Some(Action::Build);
    if !building
        && state.candidate.is_none()
        && system.is_some()
        && let Some(message) = super::devices::target_setup(editor)
    {
        ui.label(message);
        let enabled = state.can_act()
            && !state.locks_navigation()
            && editor.recovery.is_none()
            && !editor.has_unapplied_editor_draft();
        if primary(ui, "Configure Host", enabled).clicked() {
            super::devices::configure_host(editor, ui.ctx());
        }
        return;
    }
    if let Some(candidate) = &state.candidate {
        let manifest = candidate.bundle.manifest();
        let gpio = manifest.gpio_requirements();
        let buses = manifest
            .serial_requirements()
            .map_or(0, |serial| serial.buses.len());
        let usb = manifest
            .usb_requirements()
            .map_or(0, |usb| usb.requirements.len());
        let target = match gpio.target.as_str() {
            "armv7-unknown-linux-gnueabihf" => "Raspberry Pi 2B",
            "aarch64-unknown-linux-gnu" => "Jetson Orin Nano",
            target => target,
        };
        ui.label(format!("Target · {target}"));
        ui.weak(format!("System Host · {}", gpio.host));
        ui.weak(candidate_requirements(gpio.requirements.len(), buses, usb));
        if let Some(id) = &state.staged {
            ui.weak(if state.connection_error.is_some() {
                "Last known copy on Host"
            } else {
                "Stored on Host"
            });
            egui::CollapsingHeader::new("Candidate details").show(ui, |ui| {
                widgets::text_field::read_only(ui, "Candidate ID", id);
            });
        } else if state.connection.is_none() || state.connection_error.is_some() {
            ui.weak("Build complete. Connect to the Development Host to transfer.");
        } else {
            ui.weak("Build complete.");
        }
    } else if !building {
        ui.weak("Build the saved System for its configured target.");
        if state.connection.is_none() || state.connection_error.is_some() {
            ui.weak("Connect to a Host to transfer the candidate.");
        }
    }
    if building {
        let cancelling = state.cancelling_build();
        let progress = state.build_progress();
        let (heading, detail) = if cancelling {
            ("Cancelling build…", "Waiting for preparation to stop.")
        } else {
            ("Preparing candidate", progress.as_ref())
        };
        widgets::progress::status(ui, heading, None, detail, 14.);
        if ordinary(ui, "Cancel Build", !cancelling).clicked() {
            state.cancel_build();
        }
        return;
    }
    if let Some(error) = &state.build_error {
        ui.colored_label(theme::ERROR.color(), "Hardware build failed");
        widgets::diagnostics::disclosure(ui, "Build details", error);
    }
    if editor.dirty() && state.candidate.is_some() {
        ui.colored_label(
            theme::WARNING.color(),
            "Source has unsaved changes. Build the current System again.",
        );
    }
    if state.candidate_outdated {
        ui.colored_label(theme::WARNING.color(), "Candidate outdated");
    }
    let idle = state.can_act() && !state.has_open_test() && !state.locks_navigation();
    let buildable = idle
        && system.is_some()
        && editor.recovery.is_none()
        && !editor.has_unapplied_editor_draft()
        && !crate::scenario_ui::visual_active(editor);
    let dirty = editor.dirty();
    ui.horizontal_wrapped(|ui| {
        let label = if dirty {
            "Save and Build"
        } else if state.candidate.is_some() {
            "Rebuild Candidate"
        } else {
            "Build Candidate"
        };
        let appearance = if state.candidate.is_none() {
            Button::Primary
        } else {
            Button::Ordinary
        };
        if widgets::button::action(ui, label, appearance, buildable)
            .on_disabled_hover_text(if state.has_open_test() {
                STOP_BEFORE_LEAVING
            } else {
                "Resolve any open edit or recovery before building."
            })
            .clicked()
            && let Some(system) = system
        {
            let result = (|| {
                if dirty {
                    editor.save()?;
                }
                if editor
                    .document()
                    .is_some_and(|doc| doc.kind() == crate::source::Kind::Component)
                {
                    let root = crate::resolution::resolve(system)?;
                    if !root
                        .occurrences
                        .iter()
                        .any(|item| Some(&item.source) == editor.active.as_ref())
                    {
                        return Err("The selected bench no longer contains this Component.".into());
                    }
                }
                state.build(system.to_owned());
                Ok::<_, String>(())
            })();
            if let Err(error) = result {
                state.build_error = Some(error);
            }
        }
        let transfer_unavailable = if dirty || state.candidate_outdated {
            "Build the current System before transferring."
        } else if state.connection.is_none() || state.connection_error.is_some() {
            "Connect to the Development Host to transfer this candidate."
        } else {
            "Finish the current hardware operation before transferring."
        };
        if state.candidate.is_some()
            && state.staged.is_none()
            && primary(
                ui,
                "Transfer Candidate",
                idle && !dirty
                    && !state.candidate_outdated
                    && state.connection.is_some()
                    && state.connection_error.is_none(),
            )
            .on_disabled_hover_text(transfer_unavailable)
            .clicked()
        {
            state.submit(Action::Stage);
        }
    });
}

fn candidate_requirements(gpio: usize, buses: usize, usb: usize) -> String {
    let counts = [
        (gpio, "GPIO requirement", "GPIO requirements"),
        (buses, "RS485 bus", "RS485 buses"),
        (usb, "USB device", "USB devices"),
    ];
    let resources = counts
        .into_iter()
        .filter(|(count, _, _)| *count > 0)
        .map(|(count, singular, plural)| {
            let label = if count == 1 { singular } else { plural };
            format!("{count} {label}")
        })
        .collect::<Vec<_>>();
    if resources.is_empty() {
        "No device bindings required".into()
    } else {
        resources.join(" · ")
    }
}

fn readiness(ui: &mut egui::Ui, state: &mut State, dirty: bool) {
    heading(ui, "Runtime Requirements");
    if let Some(inspection) = &state.packages {
        if state.connection_error.is_some() {
            ui.weak("Last Host package check");
        }
        match &inspection.packages.observation {
            Observation::Observed { host, packages } => {
                if !host.architecture_matches {
                    ui.colored_label(
                        theme::ERROR.color(),
                        format!(
                            "Host architecture {} does not match the candidate.",
                            host.dpkg_architecture
                        ),
                    );
                } else if inspection.packages_match {
                    if state.connection_error.is_some() {
                        ui.weak("Packages were verified");
                    } else {
                        ui.colored_label(theme::SUCCESS.color(), "Runtime packages verified");
                    }
                }
                if packages.is_empty() {
                    ui.weak("This candidate declares no additional runtime packages.");
                }
                for package in packages {
                    ui.horizontal_wrapped(|ui| {
                        ui.monospace(&package.requirement);
                        let (label, color) = match package.status {
                            PackageStatus::Installed => ("Installed", theme::SECONDARY.color()),
                            PackageStatus::Missing => ("Missing", theme::ERROR.color()),
                            PackageStatus::WrongVersion => ("Wrong version", theme::ERROR.color()),
                            PackageStatus::WrongArchitecture => {
                                ("Wrong architecture", theme::ERROR.color())
                            }
                        };
                        ui.colored_label(color, label);
                    });
                }
                if !inspection.packages_match && host.architecture_matches {
                    ui.weak(
                        "Install the required versions on the Development Host, then check again.",
                    );
                }
            }
            Observation::Unavailable { error } => {
                ui.colored_label(theme::ERROR.color(), "Package check unavailable");
                widgets::diagnostics::disclosure(ui, "Details", error);
            }
        }
    } else {
        ui.weak(if state.staged.is_some() {
            "Verify the installed packages before preparing this candidate."
        } else {
            "Transfer a candidate to check its runtime requirements."
        });
    }
    let appearance = if state.packages.is_none() {
        Button::Primary
    } else {
        Button::Ordinary
    };
    if state.staged.is_some()
        && widgets::button::action(
            ui,
            "Check Packages",
            appearance,
            state.can_act()
                && !state.has_open_test()
                && state.connection_error.is_none()
                && !dirty
                && !state.candidate_outdated,
        )
        .on_disabled_hover_text("Use the current saved candidate on a connected Host.")
        .clicked()
    {
        state.submit(Action::Check);
    }
}

fn execution(ui: &mut egui::Ui, state: &mut State, dirty: bool) {
    let stopping = state.stop_requested();
    if !stopping {
        heading(ui, "Execution");
    }
    let current = state.run().cloned();
    let open = state.has_open_test();
    let unknown = state.execution_unknown();
    let connected = state.connection.is_some() && state.connection_error.is_none();
    let can_act = state.can_act() && connected;
    if state.unconfirmed_release() {
        if ordinary(ui, "Acknowledge Release", can_act && !open).clicked() {
            state.acknowledge_release();
        }
        ui.add_space(6.);
    }
    if let Some(run) = &current {
        if state.staged.as_deref() != Some(&run.candidate) {
            egui::CollapsingHeader::new(if !connected {
                "Last known test candidate"
            } else if open {
                "Host test candidate"
            } else {
                "Previous test candidate"
            })
            .show(ui, |ui| {
                widgets::text_field::read_only(ui, "Candidate ID", &run.candidate);
            });
        }
        match &run.state {
            HardwareState::Ready { slots_initialized } => {
                egui::CollapsingHeader::new("Preparation details").show(ui, |ui| {
                    ui.weak(format!("{slots_initialized} slots initialized"));
                });
                if connected
                    && state.owns_run()
                    && !state.starting_supervision()
                    && !state.ready_for_activation()
                {
                    ui.weak("Release this preparation to verify the candidate here.");
                }
            }
            HardwareState::Stopped {
                execution: Some(report),
                ..
            } => {
                if let Some(acknowledged) = report.ddsm115_brake_acknowledgements {
                    let brake = match acknowledged {
                        0 => "Brake · No acknowledgement recorded".to_owned(),
                        1 => "Brake · Acknowledged by 1 motor".to_owned(),
                        count => format!("Brake · Acknowledged by {count} motors"),
                    };
                    ui.label(brake);
                    ui.weak("Standstill · Requires a separate speed measurement");
                }
                if !state.candidate_outdated
                    && state
                        .candidate
                        .as_ref()
                        .is_some_and(|candidate| candidate.bundle.staged().id() == run.candidate)
                    && state
                        .test_report
                        .as_ref()
                        .is_some_and(|captured| captured.test == run.id)
                {
                    ui.weak("Test report available in Create Release.");
                }
                egui::CollapsingHeader::new("Execution details").show(ui, |ui| {
                    ui.weak(format!(
                        "{} schedule boundaries · {} callbacks",
                        report.boundaries, report.callbacks
                    ));
                });
            }
            HardwareState::Faulted { error } => {
                ui.colored_label(theme::ERROR.color(), error);
                if state.owns_run() && !state.acknowledged_fault() {
                    ui.weak("Check the attached hardware before continuing.");
                    if ordinary(ui, "Acknowledge Fault", can_act).clicked() {
                        state.acknowledge_fault();
                    }
                }
            }
            _ => {}
        }
        if connected && open && !state.owns_run() {
            ui.weak("This test is controlled by another workstation.");
        }
    } else {
        ui.weak("No hardware test is open.");
    }

    if let Some(error) = &state.supervision_error {
        if open && !unknown && !stopping {
            ui.weak("Studio’s supervision ended. Verify the Host’s execution state.");
        }
        widgets::diagnostics::disclosure(ui, "Supervision details", error);
    }

    if state.ready_for_activation() {
        ui.add_space(6.);
        if state.confirming {
            if let Some(host) = &state.connection {
                ui.weak(format!(
                    "{} · {}",
                    host_heading(host.environment),
                    state.address
                ));
            }
            ui.horizontal_wrapped(|ui| {
                if widgets::form::toggle_choice(ui, "Supervised", !state.autonomous).clicked() {
                    state.autonomous = false;
                }
                if widgets::form::toggle_choice(ui, "Autonomous", state.autonomous).clicked() {
                    state.autonomous = true;
                }
            });
            ui.weak(if state.autonomous {
                "The Host can keep outputs active for the full duration if Studio disconnects."
            } else {
                "Keep Studio connected. The Host stops the test if supervision is lost."
            });
            ui.add_space(4.);
            ui.scope(|ui| {
                ui.set_max_width(224.);
                widgets::text_field::labeled(ui, "Maximum duration (seconds)", &mut state.duration);
            });
            ui.horizontal_wrapped(|ui| {
                if widgets::button::action(
                    ui,
                    if state.autonomous {
                        "Activate Autonomous Test"
                    } else {
                        "Activate Supervised Test"
                    },
                    Button::Dangerous,
                    can_act && !dirty && state.duration_ms().is_some(),
                )
                .on_disabled_hover_text(
                    "Enter a positive duration and use the current saved System.",
                )
                .clicked()
                {
                    state.confirming = false;
                    state.submit(if state.autonomous {
                        Action::Activate
                    } else {
                        Action::Supervise
                    });
                }
                if ordinary(ui, "Cancel", can_act).clicked() {
                    state.confirming = false;
                }
            });
        } else if primary(ui, "Run Timed Test…", can_act && !dirty)
            .on_disabled_hover_text("Build and prepare the current saved System.")
            .clicked()
        {
            state.autonomous = false;
            state.confirming = true;
        }
    } else if !open && state.staged.is_some() {
        let checked = state
            .packages
            .as_ref()
            .is_some_and(|result| result.packages_match);
        if primary(
            ui,
            "Prepare Test",
            can_act
                && state.sandbox_ready()
                && checked
                && !dirty
                && !state.candidate_outdated
                && !state.locks_navigation(),
        )
        .on_disabled_hover_text(if connected && !state.sandbox_ready() {
            "Resolve the hardware sandbox check on the Development Host."
        } else {
            "Verify packages for the current candidate and resolve any Host fault."
        })
        .clicked()
        {
            state.submit(Action::Prepare);
        }
    }
    if open
        && state.owns_run()
        && !pinned_stop(state)
        && !stopping
        && !state.confirming
        && ordinary(ui, "Release Preparation", can_act)
            .on_disabled_hover_text("Reconnect to the Host to release the preparation.")
            .clicked()
    {
        state.confirming = false;
        state.submit(Action::Stop);
    }
    if state.locks_navigation() && !stopping && !unknown && !state.unconfirmed_release() {
        ui.weak(
            if current.as_ref().is_some_and(|run| {
                matches!(
                    run.state,
                    HardwareState::Preparing | HardwareState::Ready { .. }
                )
            }) {
                "Release the preparation before leaving Hardware."
            } else if open {
                "Stop and confirm release before leaving Hardware."
            } else {
                "Confirm the current Host state before leaving Hardware."
            },
        );
    }
}

fn phase(state: &HardwareState) -> (&'static str, egui::Color32) {
    match state {
        HardwareState::Preparing => ("Preparing", theme::ACCENT.color()),
        HardwareState::Ready { .. } => ("Ready · Disarmed", theme::SUCCESS.color()),
        HardwareState::Activating { .. } => ("Activating", theme::WARNING.color()),
        HardwareState::Active { .. } => ("Active · Device I/O enabled", theme::WARNING.color()),
        HardwareState::Stopping => ("Stop requested", theme::WARNING.color()),
        HardwareState::Stopped { .. } => ("Stopped · Resources released", theme::SUCCESS.color()),
        HardwareState::Faulted { .. } => ("Hardware fault", theme::ERROR.color()),
    }
}

pub(super) fn header_status(state: &State) -> Option<(&'static str, egui::Color32)> {
    if state.unconfirmed_release() || state.execution_unknown() {
        return Some(("Hardware · State unknown", theme::ERROR.color()));
    }
    if state.stop_requested() {
        return Some(("Hardware · Stop requested", theme::WARNING.color()));
    }
    Some(match &state.run()?.state {
        HardwareState::Preparing => ("Hardware · Preparing", theme::ACCENT.color()),
        HardwareState::Ready { .. } => ("Hardware · Disarmed", theme::SUCCESS.color()),
        HardwareState::Activating { .. } => ("Hardware · Activating", theme::WARNING.color()),
        HardwareState::Active { .. } => ("Hardware · Active", theme::WARNING.color()),
        HardwareState::Stopping => ("Hardware · Stopping", theme::WARNING.color()),
        HardwareState::Faulted { .. } => ("Hardware · Faulted", theme::ERROR.color()),
        HardwareState::Stopped { .. } => return None,
    })
}

fn heading(ui: &mut egui::Ui, title: &str) {
    ui.label(egui::RichText::new(title).font(ui::typography::semibold(14.)));
    ui.add_space(4.);
}

fn separate(ui: &mut egui::Ui) {
    ui.add_space(8.);
    ui.separator();
    ui.add_space(8.);
}

fn ordinary(ui: &mut egui::Ui, label: &str, enabled: bool) -> egui::Response {
    widgets::button::action(ui, label, Button::Ordinary, enabled)
}

fn primary(ui: &mut egui::Ui, label: &str, enabled: bool) -> egui::Response {
    widgets::button::action(ui, label, Button::Primary, enabled)
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoxal_host::management::discovery::NearbyHost;

    #[test]
    fn nearby_selection_leaves_enrollment_and_connection_explicit() {
        let context = crate::ui_qualification::context();
        let address: std::net::SocketAddr = "192.0.2.15:7447".parse().unwrap();
        let nearby = NearbyHost {
            name: "workbench.local".into(),
            address,
            fingerprint: "a".repeat(64),
        };
        let mut state = State::default();
        state.nearby = Some(vec![nearby.clone()]);
        let render = |state: &mut State| {
            let output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(520., 500.),
                    )),
                    ..Default::default()
                },
                |ui| host(ui, state),
            );
            let labels = output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .flat_map(|(_, node)| [node.label(), node.value()])
                .flatten()
                .map(str::to_owned)
                .collect::<Vec<_>>();
            output.drop_without_applying_deltas();
            labels
        };
        let choosing = render(&mut state);
        assert!(choosing.contains(&format!("workbench.local · {address}")));
        assert!(!choosing.iter().any(|label| label == "Connect"));

        state.select_host(nearby);
        assert_eq!(state.address, address.to_string());
        assert!(state.connection.is_none());
        assert!(state.action().is_none());
        let selected = render(&mut state);
        assert!(selected.iter().any(|label| label == "Choose Enrollment…"));
        assert!(selected.iter().any(|label| label == "Connect"));

        state.manual_address = true;
        state.selected_host = None;
        let manual = render(&mut state);
        assert!(manual.iter().any(|label| label == "Hide Address"));
        assert!(manual.iter().any(|value| value == &address.to_string()));
    }

    #[test]
    fn candidate_summary_only_lists_the_captured_device_requirements() {
        let summary = super::candidate_requirements;
        assert_eq!(
            summary(2, 1, 2),
            "2 GPIO requirements · 1 RS485 bus · 2 USB devices"
        );
        assert_eq!(summary(1, 0, 0), "1 GPIO requirement");
        assert_eq!(summary(0, 1, 0), "1 RS485 bus");
        assert_eq!(summary(0, 2, 0), "2 RS485 buses");
        assert_eq!(summary(0, 0, 1), "1 USB device");
        assert_eq!(summary(0, 0, 0), "No device bindings required");
    }
}
