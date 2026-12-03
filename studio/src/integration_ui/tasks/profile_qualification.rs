use super::qualification::{click, frame};
use super::*;
#[cfg(test)]
use crate::run::PlaybackAction;

fn computing_editor(unsupported: bool) -> (tempfile::TempDir, Editor) {
    let (directory, mut editor) = Editor::testing_rover();
    let session = editor.session.as_mut().unwrap();
    let root = session.package.clone();
    let path = root
        .join("components/electronics/components/computing/component.xml")
        .canonicalize()
        .unwrap();
    let Definition::Assembly(component) = session.files()[&path].document.definition() else {
        panic!()
    };
    let mut original = component.computing[0].clone();
    let mut spare = original.clone();
    spare.id = ObjectId::new("spare").unwrap();
    if unsupported {
        original.profile = "unqualified.physical.board".into();
    }
    session
        .apply(
            &path,
            &[Edit::SetComputing(original), Edit::SetComputing(spare)],
        )
        .unwrap();
    editor.refresh().unwrap();
    (directory, editor)
}
fn ctx() -> egui::Context {
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.style_mut_of(ctx.theme(), |s| s.animation_time = 0.);
    ctx
}
#[test]
fn unsupported_profile_review_targets_one_capability_among_several_and_requires_apply() {
    let (_directory, mut editor) = computing_editor(true);
    let issue = Plan::resolve(editor.resolved.as_ref().unwrap(), step(&editor))
        .issues
        .into_iter()
        .find(|i| i.message.contains("Unsupported virtual Board Profile"))
        .unwrap();
    open_issue(&mut editor, &issue);
    assert!(
        matches!(&editor.integration.form.as_ref().unwrap().task,Task::Feature(id) if id.as_str()=="computer"),
        "Review must open the affected profile rather than a generic Setup loop"
    );
    let before = editor.document().unwrap().source().to_owned();
    let ctx = ctx();
    frame(&ctx, &mut editor, vec![]);
    let labels = frame(&ctx, &mut editor, vec![]);
    assert!(
        labels
            .iter()
            .any(|(s, _)| s.contains("unqualified.physical.board"))
    );
    click(&ctx, &mut editor, &labels, "Use virtual Board Profile");
    assert!(has_draft(&editor));
    assert_eq!(editor.document().unwrap().source(), before);
    let labels = frame(&ctx, &mut editor, vec![]);
    click(&ctx, &mut editor, &labels, "Cancel");
    assert_eq!(editor.document().unwrap().source(), before);
    open_issue(&mut editor, &issue);
    frame(&ctx, &mut editor, vec![]);
    let labels = frame(&ctx, &mut editor, vec![]);
    click(&ctx, &mut editor, &labels, "Use virtual Board Profile");
    let labels = frame(&ctx, &mut editor, vec![]);
    click(&ctx, &mut editor, &labels, "Apply");
    assert!(editor.integration.form.is_none());
    let document = editor.document().unwrap();
    let Definition::Assembly(component) = document.definition() else {
        panic!()
    };
    assert!(
        component
            .computing
            .iter()
            .all(|c| c.profile == "phoxal.virtual.v1")
    );
    assert!(
        !Plan::resolve(editor.resolved.as_ref().unwrap(), step(&editor))
            .issues
            .iter()
            .any(|i| i.message.contains("Unsupported virtual Board Profile"))
    );
    assert!(editor.session.as_mut().unwrap().undo().unwrap());
    editor.refresh().unwrap();
    assert_eq!(editor.document().unwrap().source(), before);
}
#[test]
fn system_host_reports_profile_and_capacity_problems_at_the_selected_capability() {
    for unsupported in [true, false] {
        let (_directory, mut editor) = computing_editor(unsupported);
        if !unsupported {
            let path = editor
                .session
                .as_ref()
                .unwrap()
                .package
                .join("components/drive/component.xml")
                .canonicalize()
                .unwrap();
            let session = editor.session.as_mut().unwrap();
            let mut driver = session.files()[&path]
                .document
                .definition()
                .integration()
                .unwrap()
                .driver
                .clone()
                .unwrap();
            driver.memory_bytes = 10 * 1024 * 1024;
            session
                .apply(&path, &[Edit::SetDriver(Some(driver))])
                .unwrap();
            editor.refresh().unwrap();
        }
        let root = editor.resolved.as_ref().unwrap();
        let selection = root.system_host(&[]).unwrap().clone();
        let plan = Plan::resolve(root, step(&editor));
        let issue = plan.issues.iter().find(|issue| {
            issue.scope == selection.scope
                && matches!(&issue.kind, IssueKind::ComputingCapacity(id) if id == &selection.capability)
        }).unwrap();
        assert_eq!(selection.capability.as_str(), "computer");
        open_issue(&mut editor, issue);
        assert!(
            matches!(&editor.integration.form.as_ref().unwrap().task, Task::Feature(id) if id == &selection.capability)
        );
        assert_eq!(
            editor.resolved.as_ref().unwrap().system_host(&[]),
            Some(&selection)
        );
        assert!(!has_draft(&editor));
    }
}

#[test]
fn deliberate_linked_profile_repair_retains_the_real_paused_run_and_exact_feature() {
    use std::time::{Duration, Instant};
    for save_required in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let component = dir.path().join("component.xml");
        let scene = dir.path().join("scene.xml");
        let source = r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Electronics"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/><battery id="cell" body="body" capacity_j="100" initial_j="100" max_w="10" voltage="12"/><computing id="computer" body="body" profile="phoxal.virtual.v1"/><computing id="spare" body="body" profile="phoxal.virtual.v1"/></component>"#;
        std::fs::write(&component, source).unwrap();
        std::fs::write(&scene,r#"<scene schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Retained Scene"><environment ground="false" gravity="0 0 0"/><include id="electronics" ownership="external" path="component.xml"/></scene>"#).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(&scene).unwrap());
        editor
            .run
            .prepare(scene.clone(), crate::powered::HostMode::LinuxVm);
        let deadline = Instant::now() + Duration::from_secs(10);
        while editor.run.state.observation.is_none() {
            editor.run.poll();
            assert!(Instant::now() < deadline, "{:?}", editor.run.error);
            std::thread::sleep(Duration::from_millis(2));
        }
        editor.run.action(PlaybackAction::Pause).unwrap();
        while editor.run.state.mode != crate::run::Mode::Paused {
            editor.run.poll();
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        }
        let capture = editor.run.state.prepared.clone().unwrap();
        let observation = editor.run.state.observation.as_ref().unwrap();
        let identity = observation.identity.clone();
        let time = observation.time_ns;
        let view = editor.view.clone();
        std::fs::write(
            &component,
            source.replacen("phoxal.virtual.v1", "unqualified.physical.board", 1),
        )
        .unwrap();
        editor.session.as_mut().unwrap().refresh();
        editor.refresh().unwrap();
        let issue = Plan::resolve(editor.resolved.as_ref().unwrap(), step(&editor))
            .issues
            .into_iter()
            .find(|i| matches!(i.kind, IssueKind::ComputingCapacity(_)))
            .unwrap();
        if save_required {
            editor
                .apply(&[Edit::RenameRoot("Edited Scene".into())])
                .unwrap();
        }
        open_issue(&mut editor, &issue);
        if save_required {
            assert!(!editor.editable());
            assert!(
                matches!(&editor.pending,Some(crate::app::Intent::OpenResourceEditor{issue:Some(issue),..}) if matches!(&issue.kind,IssueKind::ComputingCapacity(id) if id.as_str()=="computer"))
            );
            let intent = editor.pending.take().unwrap();
            editor.save().unwrap();
            editor.execute(intent).unwrap();
        }
        assert!(editor.editable());
        assert!(
            matches!(&editor.integration.form.as_ref().unwrap().task,Task::Feature(id) if id.as_str()=="computer")
        );
        assert!(std::sync::Arc::ptr_eq(
            &capture,
            editor.run.state.prepared.as_ref().unwrap()
        ));
        assert_eq!(editor.run.state.mode, crate::run::Mode::Paused);
        cancel(&mut editor);
        editor.execute(crate::app::Intent::ReturnToScene).unwrap();
        editor.run.poll();
        assert!(std::sync::Arc::ptr_eq(
            &capture,
            editor.run.state.prepared.as_ref().unwrap()
        ));
        assert_eq!(editor.run.state.mode, crate::run::Mode::Paused);
        let observation = editor.run.state.observation.as_ref().unwrap();
        assert_eq!(observation.identity, identity);
        assert_eq!(observation.time_ns, time);
        assert!(editor.view == view);
        assert_eq!(
            editor.session.as_ref().unwrap().entry,
            scene.canonicalize().unwrap()
        );
    }
}
