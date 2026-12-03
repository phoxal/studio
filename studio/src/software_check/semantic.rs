//! Review a selected System connection and retain evidence until it is explicitly applied.
use std::sync::Arc;

use phoxal::model::identity::InstanceId;

use crate::{
    powered::build::{
        ReviewedInputs,
        composition::{self, PairDecision, PairDetails, PairReview},
    },
    source::Connection,
};

use super::{
    CheckInputs, CheckProgress, Editor, Job, Overlay, RustFreshness, RustStatus, SourceDigest,
    Stage, Target, resolution,
};

pub(super) struct Review {
    target: Target,
    source: SourceDigest,
    occurrence: Vec<InstanceId>,
    inputs: CheckInputs,
    connection: Connection,
    state: State,
}

enum State {
    Checking(Job<Checked>, CheckProgress),
    Finished(Result<Box<Checked>, String>),
}

struct Checked {
    inputs: CheckInputs,
    decision: PairDecision,
    details: Option<Arc<PairDetails>>,
    rust: RustFreshness,
}

pub(crate) enum Status {
    Checking(Option<Stage>),
    Reviewed {
        decision: PairDecision,
        details: Option<Arc<PairDetails>>,
        current: bool,
    },
    Failed(String),
}

pub(crate) struct Admission {
    pub confirmation: Option<u128>,
    pub files: Arc<ReviewedInputs>,
}

pub(crate) fn start(editor: &mut Editor, connection: Connection) -> Result<(), String> {
    let (target, source) = Target::current(editor).ok_or("Open the System in Develop.")?;
    let inputs = CheckInputs::capture(
        editor
            .resolved
            .as_ref()
            .ok_or("The System is unresolved.")?,
    );
    let session = editor
        .session
        .as_ref()
        .ok_or("Open a Project or System first.")?;
    let overlay: Overlay = session
        .files()
        .iter()
        .map(|(path, state)| (path.clone(), state.document.clone()))
        .collect();
    let system = target.system.clone();
    let candidate = connection.clone();
    let progress = CheckProgress::default();
    let worker_progress = progress.clone();
    let job = Job::spawn(move |cancel| {
        let root = resolution::resolve_with(system, &overlay)?;
        let inputs = CheckInputs::capture(&root);
        let PairReview {
            decision,
            details,
            inputs: rust,
        } = composition::review_pair(&root, &candidate, &cancel, &|stage| {
            worker_progress.update(stage)
        })?;
        Ok(Checked {
            inputs,
            decision,
            details: details.map(Arc::new),
            rust: RustFreshness::reviewed(rust)?,
        })
    });
    super::compatibility::cancel(editor);
    editor.software_check.semantic = Some(Review {
        target,
        source,
        occurrence: editor.occurrence.clone(),
        inputs,
        connection,
        state: State::Checking(job, progress),
    });
    Ok(())
}

fn current(editor: &Editor, review: &Review) -> bool {
    Target::current(editor)
        .is_some_and(|(target, source)| review.target == target && review.source == source)
        && review.occurrence == editor.occurrence
        && editor
            .resolved
            .as_ref()
            .is_some_and(|root| review.inputs.current(root))
}

pub(super) fn poll(editor: &mut Editor) {
    let Some(mut review) = editor.software_check.semantic.take() else {
        return;
    };
    if !current(editor, &review) {
        return;
    }
    if let State::Checking(job, _) = &mut review.state
        && let Some(result) = job.poll()
    {
        review.state = State::Finished(result.and_then(|checked| {
            if editor.resolved.as_ref().is_some_and(|root| checked.inputs.current(root)) {
                Ok(Box::new(checked))
            } else {
                Err("Source or Library changed during connection review. Review the current pair again.".into())
            }
        }));
    }
    if let State::Finished(Ok(checked)) = &mut review.state {
        checked.rust.poll();
    }
    editor.software_check.semantic = Some(review);
}

pub(crate) fn status(editor: &mut Editor, connection: &Connection) -> Option<Status> {
    let review = editor.software_check.semantic.as_ref()?;
    if &review.connection != connection || !current(editor, review) {
        cancel(editor);
        return None;
    }
    Some(match &review.state {
        State::Checking(_, progress) => Status::Checking(progress.stage()),
        State::Finished(Ok(checked)) if checked.rust.status() != RustStatus::Outdated => {
            Status::Reviewed {
                decision: checked.decision,
                details: checked.details.clone(),
                current: checked.rust.status() == RustStatus::Verified,
            }
        }
        State::Finished(Ok(_)) => Status::Failed(
            "Rust inputs changed or could not be read. Review this connection again.".into(),
        ),
        State::Finished(Err(error)) => Status::Failed(error.clone()),
    })
}

pub(crate) fn admit(
    editor: &Editor,
    connection: &Connection,
    confirm: bool,
) -> Result<Admission, String> {
    let Some(review) = editor
        .software_check
        .semantic
        .as_ref()
        .filter(|review| &review.connection == connection && current(editor, review))
    else {
        return Err("Review the current connection before applying.".into());
    };
    let State::Finished(Ok(checked)) = &review.state else {
        return Err("Wait for a current Rust contract review.".into());
    };
    let confirmation = match (checked.decision, confirm) {
        (PairDecision::Nominal, false) => None,
        (PairDecision::Structural { revision }, true) => Some(revision),
        _ => return Err("Confirm the reviewed Rust contracts before applying.".into()),
    };
    let files = checked
        .rust
        .reviewed_inputs()
        .ok_or("Wait for a current Rust contract review.")?;
    Ok(Admission {
        confirmation,
        files,
    })
}

pub(crate) fn cancel(editor: &mut Editor) {
    editor.software_check.semantic = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{powered::build::CheckedInputs, source::PortReference};
    use phoxal::model::identity::ObjectId;
    use std::fs;

    #[test]
    fn structural_admission_requires_explicit_confirmation_and_same_pair() {
        let folder = tempfile::tempdir().unwrap();
        let system = folder.path().join("system.xml");
        fs::write(
            &system,
            r#"<system schema="1" uid="uid://5xznrh2synb5jnc4vguhojdpha"/>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(&system).unwrap());
        let package = folder.path().join("code");
        fs::create_dir(&package).unwrap();
        let manifest = package.join("Cargo.toml");
        fs::write(
            &manifest,
            "[package]\nname = 'reviewed'\nversion = '0.1.0'\n",
        )
        .unwrap();
        let code = package.join("lib.rs");
        fs::write(&code, "pub struct Payload;").unwrap();
        let inputs = CheckedInputs::capture(&serde_json::json!({
            "packages": [{
                "id": "reviewed", "name": "reviewed", "version": "0.1.0", "manifest_path": manifest,
                "targets": [{"kind": ["lib"], "name": "reviewed", "src_path": code}],
            }],
        }))
        .unwrap();
        let connection = Connection {
            id: ObjectId::new("reviewed").unwrap(),
            from: PortReference::parse("left.data").unwrap(),
            to: PortReference::parse("right.data").unwrap(),
            confirmation: None,
        };
        let (target, source) = Target::current(&editor).unwrap();
        let root = editor.resolved.as_ref().unwrap();
        editor.software_check.semantic = Some(Review {
            target,
            source,
            occurrence: editor.occurrence.clone(),
            inputs: CheckInputs::capture(root),
            connection: connection.clone(),
            state: State::Finished(Ok(Box::new(Checked {
                inputs: CheckInputs::capture(root),
                decision: PairDecision::Structural {
                    revision: u128::MAX,
                },
                details: None,
                rust: RustFreshness::reviewed(inputs).unwrap(),
            }))),
        });
        assert!(admit(&editor, &connection, false).is_err());
        let other_id = Connection {
            id: ObjectId::new("other").unwrap(),
            ..connection.clone()
        };
        assert!(admit(&editor, &other_id, true).is_err());
        let other_input = Connection {
            to: PortReference::parse("another.data").unwrap(),
            ..connection.clone()
        };
        assert!(admit(&editor, &other_input, true).is_err());
        editor.occurrence.push(InstanceId::new("other").unwrap());
        assert!(admit(&editor, &connection, true).is_err());
        editor.occurrence.clear();
        let admitted = admit(&editor, &connection, true).unwrap();
        assert_eq!(admitted.confirmation, Some(u128::MAX));
        admitted.files.verify_current().unwrap();
        fs::write(&code, "pub struct UpdatedPayload;").unwrap();
        assert!(admitted.files.verify_current().is_err());
    }
}
