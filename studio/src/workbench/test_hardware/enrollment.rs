use std::{
    fs,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
};

use bevy_egui::egui;
use phoxal_host::enrollment::{self, HostInvitation};

use crate::{
    dialogs,
    preparation::Job,
    state::PendingHostEnrollment,
    ui::{
        theme,
        widgets::{self, surface::Surface},
    },
};

use super::{heading, ordinary, primary};

#[derive(Default)]
pub(super) struct Flow {
    review: Option<HostInvitation>,
    verification: String,
    saved: Option<Saved>,
    saved_visible: bool,
    task: Option<Task>,
    problem: Option<(&'static str, String)>,
}

enum Task {
    Open(Job<Option<PathBuf>>),
    Read(Job<HostInvitation>),
    Save(Job<Option<PathBuf>>),
    Export(Job<Saved>),
}

pub(super) struct Saved {
    pub(super) directory: PathBuf,
    pub(super) pending: PendingHostEnrollment,
    host_name: String,
}

impl Saved {
    pub(super) fn restore(root: &Path, pending: &PendingHostEnrollment) -> Option<Self> {
        let directory = managed_directory(root, &pending.host_fingerprint)?;
        let status = enrollment::status(&directory).ok()?;
        if status.expected_host_fingerprint()? != pending.host_fingerprint
            || status.fingerprint() != pending.workstation_fingerprint
        {
            return None;
        }
        Some(Self {
            directory,
            pending: pending.clone(),
            host_name: status.server_name()?.into(),
        })
    }
}

pub(super) fn known_directory(fingerprint: &str) -> Option<PathBuf> {
    let directory = managed_directory(&crate::state::state_directory(), fingerprint)?;
    let status = enrollment::status(&directory).ok()?;
    (status.expected_host_fingerprint()? == fingerprint).then_some(directory)
}

pub(super) fn is_managed_directory(path: &Path) -> bool {
    let Some(fingerprint) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    managed_directory(&crate::state::state_directory(), fingerprint).as_deref() == Some(path)
}

fn managed_directory(root: &Path, fingerprint: &str) -> Option<PathBuf> {
    (fingerprint.len() == 64
        && fingerprint
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')))
    .then(|| root.join("host-enrollment").join(fingerprint))
}

impl Flow {
    pub(super) fn begin(&mut self) {
        self.clear_review();
        self.task = Some(Task::Open(dialogs::pick_file(
            "Open Host Invitation",
            "Host invitation",
            &["json"],
        )));
    }

    fn clear_review(&mut self) {
        self.review = None;
        self.verification.clear();
        self.problem = None;
        self.task = None;
    }

    pub(super) fn remember(&mut self, saved: Saved) {
        self.clear_review();
        self.saved = Some(saved);
        self.saved_visible = true;
    }

    pub(super) fn request_hidden(&self) -> bool {
        self.saved.is_some() && !self.saved_visible
    }

    pub(super) fn reveal_request(&mut self) {
        self.saved_visible = true;
    }

    pub(super) fn connected(&mut self, host: &str) {
        if self
            .saved
            .as_ref()
            .is_some_and(|saved| saved.pending.host_fingerprint == host)
        {
            *self = Self::default();
        }
    }

    pub(super) fn busy(&self) -> bool {
        self.task.is_some()
    }

    pub(super) fn poll(&mut self) -> Option<Saved> {
        let next = match self.task.as_mut()? {
            Task::Open(job) => match job.poll()? {
                Ok(Some(path)) => Some(Task::Read(Job::spawn(move |_| {
                    HostInvitation::read(&path).map_err(|error| {
                        let filename = path.file_name().unwrap_or(path.as_os_str());
                        format!("{} · {error}", filename.to_string_lossy())
                    })
                }))),
                Ok(None) => None,
                Err(error) => {
                    self.problem = Some(("Couldn’t open the invitation", error));
                    None
                }
            },
            Task::Read(job) => {
                match job.poll()? {
                    Ok(invitation) => self.review = Some(invitation),
                    Err(error) => self.problem = Some(("Couldn’t read the Host invitation", error)),
                }
                None
            }
            Task::Save(job) => match job.poll()? {
                Ok(Some(output)) => {
                    let invitation = self.review.clone().expect("reviewed invitation");
                    let expected = self.verification.trim().to_owned();
                    let root = crate::state::state_directory();
                    Some(Task::Export(Job::spawn(move |_| {
                        export(&root, &invitation, &expected, output)
                    })))
                }
                Ok(None) => None,
                Err(error) => {
                    self.problem = Some(("Couldn’t choose an export location", error));
                    None
                }
            },
            Task::Export(job) => {
                let result = job.poll()?;
                self.task = None;
                match result {
                    Ok(saved) => return Some(saved),
                    Err(error) => {
                        self.problem = Some(("Couldn’t save the enrollment request", error))
                    }
                }
                None
            }
        };
        self.task = next;
        None
    }

    /// Returns true while enrollment owns the connection panel.
    pub(super) fn show(&mut self, ui: &mut egui::Ui) -> bool {
        if self.review.is_none() && self.task.is_none() && self.problem.is_none() {
            if self.saved_visible
                && let Some(saved) = &self.saved
            {
                if saved_request(ui, saved) {
                    self.saved_visible = false;
                }
                ui.add_space(10.);
            }
            return false;
        }

        heading(ui, "Enroll a Development Host");
        if let Some((title, error)) = &self.problem {
            ui.colored_label(theme::ERROR.color(), *title);
            ui.label(error);
        }
        let busy = self.busy();
        if let Some(invitation) = &self.review {
            ui.label(format!("Host · {}", invitation.server_name()));
            fingerprint(ui, "Invitation fingerprint", invitation.fingerprint());
            ui.add_space(6.);
            ui.add_enabled_ui(!busy, |ui| {
                widgets::text_field::labeled_with(
                    ui,
                    "Fingerprint from the Host terminal",
                    &mut self.verification,
                    |edit| {
                        edit.hint_text(
                            "Paste the fingerprint shown when the invitation was created",
                        )
                    },
                );
            });
            let entered = self.verification.trim();
            let matched = entered == invitation.fingerprint();
            if matched {
                ui.colored_label(theme::SUCCESS.color(), "Host fingerprint verified");
            } else if entered.len() >= 64 {
                ui.colored_label(
                    theme::ERROR.color(),
                    "Fingerprints don’t match. Check the Host terminal.",
                );
            }
            ui.horizontal_wrapped(|ui| {
                if primary(ui, "Save Enrollment Request…", matched && !busy).clicked() {
                    self.problem = None;
                    self.task = Some(Task::Save(dialogs::save_file(
                        "Save Workstation Enrollment Request",
                        "Enrollment request",
                        &["json"],
                        "phoxal-workstation-request.json",
                    )));
                }
                if ordinary(ui, "Cancel", !busy).clicked() {
                    self.clear_review();
                }
            });
        } else if !busy {
            ui.weak("Choose the JSON invitation created with phoxal-host enrollment offer.");
            ui.horizontal_wrapped(|ui| {
                if primary(ui, "Open Another Invitation…", true).clicked() {
                    self.begin();
                }
                if ordinary(ui, "Cancel", true).clicked() {
                    self.clear_review();
                }
            });
        }
        if let Some(task) = &self.task {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak(match task {
                    Task::Open(_) => "Choose the invitation from the Host.",
                    Task::Read(_) => "Reading the Host invitation…",
                    Task::Save(_) => "Choose where to save the enrollment request.",
                    Task::Export(_) => "Saving the enrollment request…",
                });
            });
        }
        true
    }
}

fn saved_request(ui: &mut egui::Ui, saved: &Saved) -> bool {
    Surface::Card.show_full(ui, |ui| {
        heading(ui, "Enrollment request saved");
        ui.label(&saved.host_name);
        let file = &saved.pending.request;
        let filename = file.file_name().unwrap_or(file.as_os_str());
        ui.weak(filename.to_string_lossy())
            .on_hover_text(file.display().to_string());
        ui.add_space(4.);
        ui.label("Send the file and verify this fingerprint with the Host operator. Connect after they approve the request.");
        ui.add_space(6.);
        fingerprint(ui, "Workstation fingerprint", &saved.pending.workstation_fingerprint);
        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            if ordinary(ui, "Copy Fingerprint", true).clicked() {
                ui.ctx().copy_text(saved.pending.workstation_fingerprint.clone());
            }
            ordinary(ui, "Hide Request", true).clicked()
        }).inner
    }).inner
}

fn fingerprint(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.label(label);
    for row in value.as_bytes().chunks(32) {
        ui.horizontal_wrapped(|ui| {
            for group in row.chunks(16) {
                ui.monospace(std::str::from_utf8(group).expect("ASCII fingerprint"));
            }
        })
        .response
        .on_hover_text(value);
    }
}

fn export(
    root: &Path,
    invitation: &HostInvitation,
    expected: &str,
    output: PathBuf,
) -> Result<Saved, String> {
    let host = invitation.fingerprint();
    let directory = managed_directory(root, host).ok_or("Invalid Host fingerprint.")?;
    let parent = directory.parent().expect("managed enrollment parent");
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(parent)
        .map_err(|error| format!("Couldn’t open private workstation storage: {error}"))?;
    let workstation = invitation.request(&directory, expected, &output)?;
    Ok(Saved {
        directory,
        pending: PendingHostEnrollment {
            request: output,
            host_fingerprint: host.into(),
            workstation_fingerprint: workstation.fingerprint().into(),
        },
        host_name: invitation.server_name().into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verification_gates_export_and_the_result_keeps_the_private_identity_local() {
        let scratch = tempfile::tempdir().unwrap();
        let invitation_path = scratch.path().join("invitation.json");
        let host_path = scratch.path().join("host");
        enrollment::offer(&host_path, "bench.test", &invitation_path).unwrap();
        let invitation = HostInvitation::read(&invitation_path).unwrap();
        let mut flow = Flow {
            review: Some(invitation.clone()),
            ..Flow::default()
        };
        let context = crate::ui_qualification::context();
        let render = |flow: &mut Flow| {
            let result = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(320., 460.),
                    )),
                    ..Default::default()
                },
                |ui| {
                    flow.show(ui);
                },
            );
            let nodes = result
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .clone();
            result.drop_without_applying_deltas();
            nodes.into_iter().map(|(_, node)| node).collect::<Vec<_>>()
        };
        flow.verification = "0".repeat(64);
        let rejected = render(&mut flow);
        assert!(
            rejected
                .iter()
                .any(|node| node.value()
                    == Some("Fingerprints don’t match. Check the Host terminal."))
        );
        assert!(
            rejected
                .iter()
                .any(|node| node.label() == Some("Save Enrollment Request…") && node.is_disabled())
        );

        flow.verification = format!("{}\n", invitation.fingerprint());
        assert!(render(&mut flow).iter().any(|node| node.label() == Some("Save Enrollment Request…") && !node.is_disabled()));

        let output = scratch.path().join("request.json");
        let profile = scratch.path().join("profile");
        let saved = export(
            &profile,
            &invitation,
            flow.verification.trim(),
            output.clone(),
        )
        .unwrap();
        assert_eq!(
            saved.directory,
            profile
                .join("host-enrollment")
                .join(invitation.fingerprint())
        );
        assert!(saved.directory.join("identity.json").is_file());
        assert!(
            !std::fs::read_to_string(&output)
                .unwrap()
                .contains("private_key")
        );
        enrollment::approve(&host_path, &output, &saved.pending.workstation_fingerprint).unwrap();
        flow.remember(saved);
        assert!(
            render(&mut flow)
                .iter()
                .any(|node| node.label() == Some("Copy Fingerprint"))
        );
    }

    #[test]
    fn a_reopened_request_requires_the_same_bound_workstation_identity() {
        let scratch = tempfile::tempdir().unwrap();
        let invitation_path = scratch.path().join("invitation.json");
        enrollment::offer(&scratch.path().join("host"), "bench.test", &invitation_path).unwrap();
        let invitation = HostInvitation::read(&invitation_path).unwrap();
        let saved = export(
            scratch.path(),
            &invitation,
            invitation.fingerprint(),
            scratch.path().join("request.json"),
        )
        .unwrap();
        let project = scratch.path().join("project.xml");
        let mut preferences = crate::state::Preferences::default();
        preferences
            .hardware_enrollments
            .insert(project.clone(), saved.pending);
        let bytes = serde_json::to_vec(&preferences).unwrap();
        let preferences: crate::state::Preferences = serde_json::from_slice(&bytes).unwrap();
        let pending = &preferences.hardware_enrollments[&project];
        let restored = Saved::restore(scratch.path(), pending).unwrap();
        assert_eq!(restored.directory, saved.directory);
        assert_eq!(restored.host_name, "bench.test");
        assert_eq!(
            restored.pending.request,
            scratch.path().join("request.json")
        );

        let mut unrelated = pending.clone();
        unrelated.workstation_fingerprint = "0".repeat(64);
        assert!(Saved::restore(scratch.path(), &unrelated).is_none());
        fs::remove_dir_all(&saved.directory).unwrap();
        assert!(Saved::restore(scratch.path(), pending).is_none());
    }
}
