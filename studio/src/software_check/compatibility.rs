//! An explicit compiler probe for candidate inputs in one System connection draft.

use super::{
    CheckInputs, CheckProgress, Editor, Job, Overlay, RustFreshness, RustStatus, SourceDigest,
    Stage, Target, composition, resolution,
};
use crate::{powered::build::ReviewedInputs, source::PortReference};
use std::sync::Arc;

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Query {
    pub output: PortReference,
    pub candidates: Vec<PortReference>,
    pub needs_fan_out: bool,
}

pub(crate) struct Search {
    target: Target,
    source: SourceDigest,
    inputs: CheckInputs,
    query: Query,
    state: State,
}

enum State {
    Checking(Job<Checked>, CheckProgress),
    Finished(Result<Checked, String>),
}

struct Checked {
    inputs: CheckInputs,
    ports: Vec<PortReference>,
    rust: RustFreshness,
}

pub(crate) enum Status {
    Checking(Option<Stage>),
    Compatible(Vec<PortReference>),
    Rechecking(Vec<PortReference>),
    Failed(String),
}

pub(crate) fn start(editor: &mut Editor, query: Query) -> Result<(), String> {
    let (target, source) = Target::current(editor).ok_or("Open the System in Develop.")?;
    let root = editor
        .resolved
        .as_ref()
        .ok_or("The System is unresolved.")?;
    let inputs = CheckInputs::capture(root);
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
    let request = query.clone();
    let progress = CheckProgress::default();
    let worker_progress = progress.clone();
    let job = Job::spawn(move |cancel| {
        let root = resolution::resolve_with(system, &overlay)?;
        let inputs = CheckInputs::capture(&root);
        let (ports, rust) = composition::compatible_inputs(
            &root,
            &request.output,
            &request.candidates,
            request.needs_fan_out,
            &cancel,
            &|stage| worker_progress.update(stage),
        )?;
        Ok(Checked {
            inputs,
            ports,
            rust: RustFreshness::reviewed(rust)?,
        })
    });
    editor.software_check.compatibility = Some(Search {
        target,
        source,
        inputs,
        query,
        state: State::Checking(job, progress),
    });
    Ok(())
}

fn current(editor: &Editor, search: &Search) -> bool {
    Target::current(editor)
        .is_some_and(|(target, source)| search.target == target && search.source == source)
        && editor
            .resolved
            .as_ref()
            .is_some_and(|root| search.inputs.current(root))
}

pub(crate) fn poll(editor: &mut Editor) {
    let Some(mut search) = editor.software_check.compatibility.take() else {
        return;
    };
    if !current(editor, &search) {
        return;
    }
    if let State::Checking(job, _) = &mut search.state
        && let Some(result) = job.poll()
    {
        search.state = State::Finished(result.and_then(|checked| {
            if editor.resolved.as_ref().is_some_and(|root| checked.inputs.current(root)) {
                Ok(checked)
            } else {
                Err("Source or Library changed during the compatibility check. Check the ports again.".into())
            }
        }));
    }
    if let State::Finished(Ok(checked)) = &mut search.state {
        checked.rust.poll();
    }
    editor.software_check.compatibility = Some(search);
}

pub(crate) fn status(editor: &mut Editor, query: &Query) -> Option<Status> {
    let search = editor.software_check.compatibility.as_ref()?;
    if !search.query.matches(&query.output, query.needs_fan_out) || !current(editor, search) {
        cancel(editor);
        return None;
    }
    Some(match &search.state {
        State::Checking(_, progress) => Status::Checking(progress.stage()),
        State::Finished(Ok(checked)) => match checked.rust.status() {
            RustStatus::Verified => Status::Compatible(checked.ports.clone()),
            RustStatus::Checking => Status::Rechecking(checked.ports.clone()),
            RustStatus::Outdated => Status::Failed(
                "Rust inputs changed or could not be read. Find compatible inputs again.".into(),
            ),
        },
        State::Finished(Err(error)) => Status::Failed(error.clone()),
    })
}

impl Query {
    fn matches(&self, output: &PortReference, needs_fan_out: bool) -> bool {
        self.output == *output && self.needs_fan_out == needs_fan_out
    }
}

pub(crate) fn reviewed_inputs(
    editor: &Editor,
    output: &PortReference,
    input: &PortReference,
    needs_fan_out: bool,
) -> Result<Arc<ReviewedInputs>, String> {
    let review = editor
        .software_check
        .compatibility
        .as_ref()
        .filter(|search| search.query.matches(output, needs_fan_out) && current(editor, search))
        .and_then(|search| match &search.state {
            State::Finished(Ok(checked)) if checked.ports.contains(input) => {
                checked.rust.reviewed_inputs()
            }
            _ => None,
        });
    review.ok_or("Find compatible inputs for this exact connection before applying.".into())
}

pub(crate) fn cancel(editor: &mut Editor) {
    editor.software_check.compatibility = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::powered::build::CheckedInputs;
    use std::fs;

    #[test]
    fn candidate_refresh_preserves_checked_choices_and_apply_rejects_changed_rust() {
        let directory = tempfile::tempdir().unwrap();
        let system = directory.path().join("system.xml");
        fs::write(
            &system,
            r#"<system schema="1" uid="uid://5xznrh2synb5jnc4vguhojdpha"/>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(&system).unwrap());

        let package = directory.path().join("program");
        fs::create_dir(&package).unwrap();
        let manifest = package.join("Cargo.toml");
        let code = package.join("lib.rs");
        fs::write(&manifest, "[package]\nname='probe'\nversion='0.1.0'\n").unwrap();
        fs::write(&code, "struct Checked;").unwrap();
        let rust = CheckedInputs::capture(&serde_json::json!({
            "packages": [{
                "id": "probe", "name": "probe", "version": "0.1.0", "manifest_path": manifest,
                "targets": [{ "name": "probe", "kind": ["lib"], "src_path": code }],
            }],
        }))
        .unwrap();
        let mut rust = RustFreshness::reviewed(rust).unwrap();
        let reviewed = rust.reviewed_inputs().unwrap();
        reviewed.verify_current().unwrap();
        rust.expire();

        let output = PortReference::parse("behavior.state").unwrap();
        let input = PortReference::parse("component.state").unwrap();
        let query = Query {
            output: output.clone(),
            candidates: vec![input.clone()],
            needs_fan_out: false,
        };
        let (target, source) = Target::current(&editor).unwrap();
        let inputs = CheckInputs::capture(editor.resolved.as_ref().unwrap());
        editor.software_check.compatibility = Some(Search {
            target,
            source,
            inputs: CheckInputs::capture(editor.resolved.as_ref().unwrap()),
            query,
            state: State::Finished(Ok(Checked {
                inputs,
                ports: vec![input.clone()],
                rust,
            })),
        });

        let from_refresh = Query {
            output: output.clone(),
            candidates: Vec::new(),
            needs_fan_out: false,
        };
        assert!(
            matches!(status(&mut editor, &from_refresh), Some(Status::Rechecking(ports)) if ports == [input.clone()])
        );
        assert!(reviewed_inputs(&editor, &output, &input, false).is_err());

        // A change before the periodic watcher runs must still fail the final file witness.
        fs::write(&code, "struct ChangedAfterChecking;").unwrap();
        assert!(reviewed.verify_current().is_err());
        poll(&mut editor);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            poll(&mut editor);
            match status(&mut editor, &from_refresh) {
                Some(Status::Failed(error)) => {
                    assert!(error.contains("Rust inputs changed"));
                    break;
                }
                Some(Status::Rechecking(_)) if std::time::Instant::now() < deadline => {
                    std::thread::yield_now();
                }
                _ => panic!("The stale probe should finish without admitting its prior result."),
            }
        }
        assert!(reviewed_inputs(&editor, &output, &input, false).is_err());
    }
}
