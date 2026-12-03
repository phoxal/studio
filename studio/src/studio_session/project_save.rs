//! Acknowledge the exact applied Project drafts and save them through the Studio owner.

use std::path::PathBuf;

use phoxal_tooling::project::{self, Project};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::{Editor, hex, project_batch};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct State {
    save_revision: String,
    definitions: Vec<PathBuf>,
}

impl State {
    pub(super) fn capture(editor: &Editor, id: Uuid, project: &Project) -> Option<Self> {
        editor.require_no_design_draft().ok()?;
        let session = editor.session.as_ref()?;
        let owner = project.manifest.parent()?;
        if session.recovery_key() != project.manifest || session.journal_owner() != owner {
            return None;
        }
        editor.authoring_lease(owner).ok()?;

        let mut hash = Sha256::new();
        hash.update(b"phoxal.project.save.v1\0");
        hash.update(id.as_bytes());
        let manifest = project.manifest.as_os_str().as_encoded_bytes();
        hash.update((manifest.len() as u64).to_le_bytes());
        hash.update(manifest);
        hash.update(project.revision.as_bytes());
        let mut definitions = Vec::new();
        for (path, state) in session.files().iter().filter(|(_, state)| state.is_dirty()) {
            if !state.editable {
                return None;
            }
            let relative = path.strip_prefix(owner).ok()?;
            let bytes = relative.as_os_str().as_encoded_bytes();
            hash.update((bytes.len() as u64).to_le_bytes());
            hash.update(bytes);
            hash.update(state.document.digest().as_bytes());
            definitions.push(relative.to_path_buf());
        }
        Some(Self {
            save_revision: hex(&hash.finalize()),
            definitions,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    pub(super) target: project_batch::Target,
    pub(super) expected: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Report {
    project: PathBuf,
    saved: Vec<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    save: Option<State>,
    #[serde(skip_serializing_if = "Option::is_none")]
    warning: Option<String>,
}

impl Request {
    pub(super) fn execute(
        self,
        editor: &mut Editor,
        id: Uuid,
        live: impl Fn() -> bool,
    ) -> Result<Report, String> {
        let session = project_batch::live_session(editor)?;
        if session.has_pending_save() {
            return Err("Recover the pending Project save before saving again.".into());
        }
        let project = self.target.current_project()?;
        let state = State::capture(editor, id, &project)
            .ok_or("Open the editable Project and resolve any linked drafts before saving.")?;
        if self.expected != state.save_revision {
            return Err("revision_conflict: The Project save set changed. Run project revisions before saving again.".into());
        }
        let owner = project
            .manifest
            .parent()
            .ok_or("The Project has no directory.")?;
        let lease = editor.authoring_lease(owner)?;
        let check = || {
            lease.verify_current()?;
            if project::revision(&project.manifest)? != project.revision {
                return Err(
                    "The Project manifest changed. Run project revisions before saving again."
                        .into(),
                );
            }
            if !live() {
                return Err("The requesting command expired or disconnected.".into());
            }
            Ok(())
        };
        check()?;
        let warning = if state.definitions.is_empty() {
            None
        } else {
            editor.save_checked(check)?
        };
        let warning = warning.or_else(|| {
            editor.session.as_ref().filter(|session| session.has_pending_save()).map(|_| {
                "The Project source was saved. Finish save journal recovery before editing again.".into()
            })
        });
        Ok(Report {
            save: State::capture(editor, id, &project),
            project: project.manifest,
            saved: state.definitions,
            warning,
        })
    }
}
