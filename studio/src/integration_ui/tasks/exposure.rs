//! Expose a Component's Battery for an authored charging connection.
use super::*;
#[cfg(test)]
use crate::run::PlaybackAction;
mod linked;
pub(crate) use linked::{LinkedExposureOpen, LinkedExposureReturn};
pub(in crate::integration_ui) use linked::{open_linked_root, return_linked_root};

#[derive(Clone)]
pub(in crate::integration_ui) struct Exposure {
    origin_source: PathBuf,
    origin_scope: Vec<InstanceId>,
    origin_name: String,
    assignment: AssignmentTask,
    leaf: Option<RelativeOccurrencePath>,
    selected: Option<ResourceTarget>,
    exposed: Option<ObjectId>,
    notice: Option<String>,
    // An independent root keeps only the repair's return address, never another document session.
    return_to: Option<Box<LinkedExposureReturn>>,
}
impl Exposure {
    pub(super) fn has_draft(&self) -> bool {
        self.selected.is_some() && self.exposed.is_none()
    }
}
fn resource_source<'a>(editor: &'a Editor, path: &RelativeOccurrencePath) -> Option<&'a PathBuf> {
    let scope = editor
        .occurrence
        .iter()
        .chain(path.instances())
        .cloned()
        .collect::<Vec<_>>();
    editor
        .resolved
        .as_ref()?
        .occurrences
        .iter()
        .find(|occurrence| occurrence.path.instances == scope)
        .map(|occurrence| &occurrence.source)
}

pub(super) fn owners(editor: &Editor) -> Vec<(RelativeOccurrencePath, String, bool)> {
    let (Some(document), Some(session)) = (editor.document(), &editor.session) else {
        return Vec::new();
    };
    if document.kind() != Kind::System {
        return Vec::new();
    }
    super::super::resource_occurrences(editor, &document)
        .into_iter()
        .filter_map(|(path, label, source)| {
            let Definition::Assembly(component) = source.definition() else {
                return None;
            };
            if source.kind() != Kind::Component
                || source.is_composite_component()
                || component.batteries.is_empty()
            {
                return None;
            }
            let source = resource_source(editor, &path)?;
            if crate::documents::catalog_source(source) {
                return None;
            }
            let editable = session
                .files()
                .get(source)
                .is_some_and(|state| state.editable);
            Some((path, label, editable))
        })
        .collect()
}
pub(super) fn start(editor: &mut Editor, leaf: RelativeOccurrencePath) {
    if has_draft(editor)
        || crate::construction::has_draft(editor)
        || crate::mechanism_edit::has_draft(editor)
    {
        editor
            .fail("Apply or cancel the current draft before opening another resource owner".into());
        return;
    }
    let Some(form) = editor.integration.form.as_ref() else {
        return;
    };
    let Task::Assignment(assignment) = &form.task else {
        return;
    };
    if editor.active.as_ref() != Some(&form.source)
        || editor
            .document()
            .is_none_or(|document| document.digest() != form.revision)
    {
        editor.fail("Source changed; reopen the resource connection before navigating".into());
        return;
    }
    if !owners(editor)
        .iter()
        .any(|(candidate, _, editable)| candidate == &leaf && *editable)
    {
        editor.fail(
            "This resource owner is linked or unavailable. Open its source explicitly.".into(),
        );
        return;
    }
    let task = Exposure {
        origin_source: form.source.clone(),
        origin_scope: editor.occurrence.clone(),
        origin_name: form.document.header().name.clone(),
        assignment: (**assignment).clone(),
        leaf: Some(leaf.clone()),
        selected: None,
        exposed: None,
        notice: None,
        return_to: None,
    };
    if let Err(error) = leaf.instances().try_for_each(|child| editor.enter(child)) {
        while editor.occurrence.len() > task.origin_scope.len() && editor.back() {}
        if editor.active.as_ref() == Some(&task.origin_source)
            && editor.occurrence == task.origin_scope
            && editor.integration.form.is_none()
        {
            open_current(editor, None, false);
            if let Err(restore_error) = resume_assignment(editor, task.assignment) {
                editor.fail(restore_error);
                return;
            }
        }
        editor.fail(error);
        return;
    }
    begin(editor, Task::Exposure(Box::new(task)));
}
pub(super) fn open_linked_source(editor: &mut Editor, child: &RelativeOccurrencePath) {
    if let Err(error) = linked::request_open(editor, child) {
        editor.fail(error);
    }
}
fn return_to_parent(editor: &mut Editor) -> Result<(), String> {
    if has_draft(editor) {
        return Err("Apply or cancel this exposure draft before returning".into());
    }
    let Some(form) = editor.integration.form.as_ref() else {
        return Err("No resource task".into());
    };
    let Task::Exposure(task) = &form.task else {
        return Err("No exposure task".into());
    };
    let mut task = (**task).clone();
    if let Some(mut back) = task.return_to.take() {
        back.requested = task.exposed.clone();
        editor.request(crate::app::Intent::ReturnResourceExposure(back));
        return Ok(());
    }
    let leaf = task.leaf.ok_or("Missing resource occurrence path")?;
    if !editor
        .occurrence
        .iter()
        .eq(task.origin_scope.iter().chain(leaf.instances()))
    {
        return Err("Resource navigation changed; reopen the original connection".into());
    }
    let recommendation = task.exposed.take().map(|member| ResourceTarget::Child {
        child: leaf,
        member,
    });
    while editor.occurrence.len() > task.origin_scope.len() {
        if !editor.back() {
            return Err("The containing resource owner is unavailable".into());
        }
    }
    if editor.active.as_ref() != Some(&task.origin_source) || editor.occurrence != task.origin_scope
    {
        return Err("The original connection owner changed; reopen its requirement".into());
    }
    open_current(editor, None, false);
    let mut assignment = task.assignment;
    assignment.recommendation = recommendation;
    if assignment.recommendation.is_some() {
        assignment.notice =
            Some("Battery is available. The requirement is still unconnected.".into());
    }
    resume_assignment(editor, assignment)
}

pub(in crate::integration_ui) fn dismiss(editor: &mut Editor) -> bool {
    let Some(Form {
        task: Task::Exposure(task),
        ..
    }) = &mut editor.integration.form
    else {
        return false;
    };
    task.selected = None;
    if let Err(error) = return_to_parent(editor) {
        editor.fail(error);
    }
    true
}

fn expose(editor: &mut Editor, form: &mut Form, task: &mut Exposure) -> bool {
    let Some(target) = task.selected.clone() else {
        return false;
    };
    if !matches!(target, ResourceTarget::Local { .. })
        || !charging_targets(editor, &form.document, true).contains(&target)
    {
        form.error = Some("This resource is no longer available; reopen its owner".into());
        return false;
    }
    let id = unique(&form.document, "charging_storage");
    if apply(
        editor,
        form,
        &[Edit::SetProvider(ResourceBoundary {
            id: id.clone(),
            kind: ResourceKind::ChargingStorage,
            target,
        })],
    ) {
        task.exposed = Some(id);
        true
    } else {
        false
    }
}
fn breadcrumb(editor: &Editor, task: &Exposure) -> String {
    let mut names = vec![task.origin_name.clone()];
    if let Some(root) = &editor.resolved {
        for len in task.origin_scope.len() + 1..=editor.occurrence.len() {
            let Some(occurrence) = root
                .occurrences
                .iter()
                .find(|o| o.path.instances == editor.occurrence[..len])
            else {
                break;
            };
            let label = occurrence
                .declaration
                .as_ref()
                .and_then(|(owner, id)| {
                    root.definitions[owner]
                        .document
                        .definition()
                        .children()
                        .iter()
                        .find(|c| &c.id == id)
                        .and_then(|c| c.label.clone())
                })
                .unwrap_or_else(|| {
                    root.definitions[&occurrence.source]
                        .document
                        .header()
                        .name
                        .clone()
                });
            names.push(label);
        }
    }
    names.join(" / ")
}
pub(super) fn show(ctx: &egui::Context, editor: &mut Editor, mut form: Form) {
    let Task::Exposure(mut task) = form.task.clone() else {
        return;
    };
    if form.camera.is_none() {
        form.camera = Some(crate::viewport::EditorFraming::new(editor));
    }
    let breadcrumb = breadcrumb(editor, &task);
    let parent = task
        .return_to
        .as_ref()
        .map_or_else(|| task.origin_name.clone(), |back| back.owner_name.clone());
    let providers = charging_targets(editor, &form.document, true)
        .into_iter()
        .filter(|provider| matches!(provider, ResourceTarget::Local { .. }))
        .collect::<Vec<_>>();
    let mut open = true;
    let mut commit = false;
    let mut back = false;
    let window = widgets::dialog::task_window(ctx, "Make Battery available")
        .route("integration-editor")
        .id(egui::Id::new(("expose-resource", &form.source)))
        .open(&mut open)
        .show(ctx, |ui| {
            widgets::dialog::header(ui, Icon::Battery, "Make Battery available", &breadcrumb);
            widgets::dialog::body(ui, "expose-resource-body", |ui| {
                if task.exposed.is_none() && !providers.is_empty() {
                    ui.label(format!("Choose a Battery to make available to {parent}."));
                }
                if let Some(error) = &form.error {
                    ui.colored_label(theme::ERROR.color(), error);
                }
                if let Some(notice) = &task.notice {
                    ui.colored_label(theme::ACCENT.color(), notice);
                }
                if task.exposed.is_some() {
                    ui.colored_label(
                        theme::SUCCESS.color(),
                        format!("Battery available to {parent}"),
                    );
                }
                ui.add_enabled_ui(editor.editable() && task.exposed.is_none(), |ui| {
                    for provider in &providers {
                        widgets::choice_card::SelectionRow {
                            title: &human_choice(editor, &form.document, provider, true),
                            subtitle: "",
                            detail: "",
                            icon: Some(Icon::Battery),
                            enabled: true,
                        }
                        .select_value(
                            ui,
                            &mut task.selected,
                            Some(provider.clone()),
                        );
                    }
                });
                if providers.is_empty() {
                    ui.label("This Component has no Battery to make available.");
                }
                widgets::dialog::disclosure(
                    ui,
                    "Advanced source details",
                    ui.id().with("source-details"),
                    false,
                    |ui| {
                        if let Some(target) = &task.selected {
                            ui.label(format!("Resource: {}", resource_target(target)));
                        }
                        if let Some(id) = &task.exposed {
                            ui.label(format!("Typed interface: {id}"));
                        }
                    },
                );
            });
            let full = format!("Return to {parent}");
            let back_label =
                if widgets::button::action_size(ui, &full).x + 24. <= ui.available_width() {
                    &full
                } else {
                    "Return to task"
                };
            let draft = task.has_draft();
            let actions = widgets::dialog::Footer {
                accept: if draft { "Apply availability" } else { "" },
                enabled: editor.editable() && draft,
                dismiss: if draft { "Cancel draft" } else { back_label },
                remove: None,
            }
            .show(ui);
            commit = actions.accept;
            back = actions.dismiss;
        });
    if let Some(window) = window {
        form.camera
            .as_mut()
            .unwrap()
            .update(editor, window.response.rect);
    }
    if commit && expose(editor, &mut form, &mut task) {
        refit_task_window(ctx);
    }
    form.task = Task::Exposure(task);
    editor.integration.form = Some(form);
    if back || !open {
        dismiss(editor);
        refit_task_window(ctx);
    }
}

#[cfg(test)]
mod qualification {
    use super::super::qualification::{click, frame};
    use super::*;

    fn fixture(linked: bool) -> (tempfile::TempDir, Editor) {
        let dir = tempfile::tempdir().unwrap();
        let uid = |n| phoxal::model::identity::DefinitionUid::from_bytes([n; 16]).unwrap();
        std::fs::write(dir.path().join("electronics.xml"),format!(r#"<component schema="1" uid="{}" name="Electronics"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/><battery id="cell" body="body" capacity_j="20" initial_j="20" max_w="5" voltage="12"/></component>"#,uid(225))).unwrap();
        std::fs::write(dir.path().join("chassis.xml"),format!(r#"<component schema="1" uid="{}" name="Chassis"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/><charge_port id="socket" body="body" storage="integrated" role="receiver" max_w="3" reach="0.03"/><requirement id="storage" kind="charging_storage" target="socket.storage"/></component>"#,uid(226))).unwrap();
        let root = dir.path().join("system.xml");
        std::fs::write(&root,format!(r#"<system schema="1" uid="{}" name="Rover"><include id="chassis" label="Chassis" ownership="owned" path="chassis.xml"/><include id="electronics" label="Electronics" ownership="{}" path="electronics.xml" position="1 0 0"/></system>"#,uid(227),if linked {"external"}else{"owned"})).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(root).unwrap());
        assert!(
            editor.resolved.as_ref().unwrap().diagnostics.is_empty(),
            "{:?}",
            editor.resolved.as_ref().unwrap().diagnostics
        );
        let issue = Plan::resolve(editor.resolved.as_ref().unwrap(), step(&editor))
            .issues
            .into_iter()
            .find(|i| matches!(i.kind, IssueKind::ChargingStorage(_)))
            .unwrap();
        open_issue(&mut editor, &issue);
        (dir, editor)
    }
    fn labels(ctx: &egui::Context, editor: &mut Editor) -> Vec<(String, egui::Rect)> {
        frame(ctx, editor, vec![]);
        frame(ctx, editor, vec![])
    }
    fn press(ctx: &egui::Context, editor: &mut Editor, label: &str) {
        let text = labels(ctx, editor);
        let label = if label.starts_with("Return to ") && !text.iter().any(|(s, _)| s == label) {
            if text.iter().any(|(s, _)| s == "Return to task") {
                "Return to task"
            } else {
                "Return"
            }
        } else {
            label
        };
        click(ctx, editor, &text, label);
    }
    fn source(editor: &Editor, name: &str) -> String {
        editor
            .session
            .as_ref()
            .unwrap()
            .files()
            .iter()
            .find(|(p, _)| p.file_name().unwrap() == name)
            .unwrap()
            .1
            .document
            .source()
            .to_owned()
    }
    #[test]
    fn exposing_component_storage_leaves_the_system_unassigned_until_applied() {
        let (_dir, mut editor) = fixture(false);
        let system = source(&editor, "system.xml");
        let component = source(&editor, "electronics.xml");
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.style_mut_of(ctx.theme(), |s| s.animation_time = 0.);
        press(
            &ctx,
            &mut editor,
            "Make Battery available from Electronics…",
        );
        press(&ctx, &mut editor, "Cell");
        assert!(has_draft(&editor));
        assert!(
            !editor.back(),
            "a selected resource remains an editor draft"
        );
        editor.error = None;
        press(&ctx, &mut editor, "Cancel draft");
        assert_eq!(source(&editor, "electronics.xml"), component);

        press(
            &ctx,
            &mut editor,
            "Make Battery available from Electronics…",
        );
        press(&ctx, &mut editor, "Cell");
        press(&ctx, &mut editor, "Apply availability");
        assert_ne!(source(&editor, "electronics.xml"), component);
        assert_eq!(source(&editor, "system.xml"), system);
        press(&ctx, &mut editor, "Return to Rover");
        assert!(editor.occurrence.is_empty());
        assert!(
            labels(&ctx, &mut editor)
                .iter()
                .any(|(text, _)| text.contains("still unconnected"))
        );
        assert!(!has_draft(&editor));

        press(&ctx, &mut editor, "Electronics / Cell");
        press(&ctx, &mut editor, "Apply connection");
        let plan = Plan::resolve(editor.resolved.as_ref().unwrap(), step(&editor));
        assert!(plan.issues.is_empty(), "{:?}", plan.issues);
        let (port, battery) = plan.charging_storage.iter().next().unwrap();
        assert!(port.scope.iter().map(InstanceId::as_str).eq(["chassis"]));
        assert!(
            battery
                .scope
                .iter()
                .map(InstanceId::as_str)
                .eq(["electronics"])
        );
        assert_eq!(battery.capability.as_str(), "cell");
        cancel(&mut editor);
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(source(&editor, "system.xml"), system);
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(source(&editor, "electronics.xml"), component);
    }

    #[test]
    fn composite_resource_exposure_returns_the_exact_leaf_to_the_system() {
        for linked in [false, true] {
            let (dir, editor) = fixture(linked);
            drop(editor);
            let composite = dir.path().join("electronics.xml");
            let leaf = dir.path().join("battery.xml");
            let system = dir.path().join("system.xml");
            let original_system = std::fs::read_to_string(&system).unwrap();
            std::fs::rename(&composite, &leaf).unwrap();
            let original_composite = r#"<component schema="1" uid="uid://bgsdl2qykjd5zloxlzuy2ag7eu" name="Electronics">
  <include id="battery" label="Battery" ownership="owned" path="battery.xml"/>
  <primary child="battery"/>
</component>"#;
            std::fs::write(&composite, original_composite).unwrap();
            let mut editor =
                Editor::testing(crate::documents::DocumentSession::open(&system).unwrap());
            let issue = Plan::resolve(editor.resolved.as_ref().unwrap(), step(&editor))
                .issues
                .into_iter()
                .find(|issue| matches!(issue.kind, IssueKind::ChargingStorage(_)))
                .unwrap();
            open_issue(&mut editor, &issue);
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.);

            if linked {
                press(
                    &ctx,
                    &mut editor,
                    "Open Battery (electronics/battery) source…",
                );
            } else {
                press(
                    &ctx,
                    &mut editor,
                    "Make Battery available from Battery (electronics/battery)…",
                );
            }
            assert_eq!(editor.active.as_ref(), Some(&leaf.canonicalize().unwrap()));
            press(&ctx, &mut editor, "Cell");
            press(&ctx, &mut editor, "Apply availability");
            press(&ctx, &mut editor, "Return to Rover");
            if linked {
                continue_pending(&mut editor, true);
            }

            assert!(editor.occurrence.is_empty());
            let Task::Assignment(assignment) = &editor.integration.form.as_ref().unwrap().task
            else {
                panic!("the System assignment must resume");
            };
            assert!(assignment.original.is_none() && assignment.selected.is_none());
            assert!(matches!(
                assignment.recommendation.as_ref(),
                Some(ResourceTarget::Child { child, .. }) if child.to_string() == "electronics/battery"
            ));
            assert_eq!(source(&editor, "electronics.xml"), original_composite);
            assert_eq!(source(&editor, "system.xml"), original_system);
            press(&ctx, &mut editor, "Electronics / Battery / Cell");
            press(&ctx, &mut editor, "Apply connection");
            let plan = Plan::resolve(editor.resolved.as_ref().unwrap(), step(&editor));
            assert!(plan.issues.is_empty(), "{:?}", plan.issues);
            let battery = plan.charging_storage.values().next().unwrap();
            assert!(
                battery
                    .scope
                    .iter()
                    .map(InstanceId::as_str)
                    .eq(["electronics", "battery"])
            );
        }
    }

    #[test]
    fn changed_source_refuses_an_old_exposure_draft_and_preserves_both_inputs() {
        let (_dir, mut editor) = fixture(false);
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.style_mut_of(ctx.theme(), |s| s.animation_time = 0.);
        press(
            &ctx,
            &mut editor,
            "Make Battery available from Electronics…",
        );
        press(&ctx, &mut editor, "Cell");
        let path = editor.active.clone().unwrap();
        editor
            .session
            .as_mut()
            .unwrap()
            .apply(
                &path,
                &[Edit::Rename {
                    id: ObjectId::new("body").unwrap(),
                    label: "Changed outside the task".into(),
                }],
            )
            .unwrap();
        editor.refresh().unwrap();
        let changed = source(&editor, "electronics.xml");
        press(&ctx, &mut editor, "Apply availability");
        assert_eq!(source(&editor, "electronics.xml"), changed);
        assert!(has_draft(&editor));
        assert!(
            editor
                .integration
                .form
                .as_ref()
                .unwrap()
                .error
                .as_ref()
                .unwrap()
                .contains("Source changed")
        );
        let Task::Exposure(task) = &editor.integration.form.as_ref().unwrap().task else {
            panic!()
        };
        assert!(
            task.selected.is_some(),
            "the rejected draft must remain visible until Cancel"
        );
        assert!(task.exposed.is_none());
        press(&ctx, &mut editor, "Cancel draft");
        assert_eq!(source(&editor, "electronics.xml"), changed);
        assert!(!has_draft(&editor));
    }
    #[test]
    fn linked_repair_keeps_parent_drafts_and_resumes_the_exact_connection_after_save() {
        let (dir, mut editor) = fixture(true);
        cancel(&mut editor);
        editor
            .apply(&[Edit::Rename {
                id: ObjectId::new("chassis").unwrap(),
                label: "Updated Chassis".into(),
            }])
            .unwrap();
        let root_before = source(&editor, "system.xml");
        let external_before = std::fs::read(dir.path().join("electronics.xml")).unwrap();
        let issue = Plan::resolve(editor.resolved.as_ref().unwrap(), step(&editor))
            .issues
            .into_iter()
            .find(|i| matches!(i.kind, IssueKind::ChargingStorage(_)))
            .unwrap();
        open_issue(&mut editor, &issue);
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.style_mut_of(ctx.theme(), |s| s.animation_time = 0.);
        let view = editor.view.clone();
        press(&ctx, &mut editor, "Open Electronics source…");
        assert!(matches!(
            editor.pending,
            Some(crate::app::Intent::OpenResourceExposure(_))
        ));
        assert_eq!(
            editor.active.as_ref().unwrap().file_name().unwrap(),
            "system.xml"
        );
        editor.pending = None; // Cancel the ordinary unsaved-root prompt.
        assert!(matches!(
            editor.integration.form.as_ref().unwrap().task,
            Task::Assignment(_)
        ));
        assert_eq!(source(&editor, "system.xml"), root_before);
        assert_eq!(
            std::fs::read(dir.path().join("electronics.xml")).unwrap(),
            external_before
        );
        press(&ctx, &mut editor, "Open Electronics source…");
        continue_pending(&mut editor, true);
        assert!(editor.editable());
        assert!(matches!(
            editor.integration.form.as_ref().unwrap().task,
            Task::Exposure(_)
        ));
        press(&ctx, &mut editor, "Cell");
        press(&ctx, &mut editor, "Apply availability");
        assert_eq!(
            std::fs::read(dir.path().join("electronics.xml")).unwrap(),
            external_before,
            "Apply is still an unsaved source edit"
        );
        press(&ctx, &mut editor, "Return to Rover");
        assert!(matches!(
            editor.pending,
            Some(crate::app::Intent::ReturnResourceExposure(_))
        ));
        continue_pending(&mut editor, true);
        assert_eq!(source(&editor, "system.xml"), root_before);
        assert!(editor.occurrence.is_empty());
        assert!(editor.view == view);
        assert!(
            !editor.session.as_ref().unwrap().files()
                [&dir.path().join("electronics.xml").canonicalize().unwrap()]
                .editable
        );
        let Task::Assignment(task) = &editor.integration.form.as_ref().unwrap().task else {
            panic!()
        };
        assert!(task.selected.is_none() && task.original.is_none());
        assert!(task.recommendation.is_some());
        assert!(
            task.notice
                .as_ref()
                .unwrap()
                .contains("availability is saved")
        );
        press(&ctx, &mut editor, "Electronics / Cell");
        press(&ctx, &mut editor, "Apply connection");
        let plan = Plan::resolve(editor.resolved.as_ref().unwrap(), step(&editor));
        assert!(plan.issues.is_empty(), "{:?}", plan.issues);
        assert_eq!(
            plan.charging_storage
                .values()
                .next()
                .unwrap()
                .scope
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>(),
            ["electronics"]
        );
    }
    fn continue_pending(editor: &mut Editor, save: bool) {
        let intent = editor
            .pending
            .clone()
            .expect("the existing unsaved-root prompt must own admission");
        if save {
            editor.save().unwrap();
        } else {
            crate::state::Recovery::discard(&editor.session.as_ref().unwrap().entry).unwrap();
        }
        editor.execute(intent).unwrap();
        editor.pending = None;
    }
    #[test]
    fn discarding_independent_availability_never_creates_a_phantom_recommendation() {
        let (dir, mut editor) = fixture(true);
        let before = std::fs::read(dir.path().join("electronics.xml")).unwrap();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.style_mut_of(ctx.theme(), |s| s.animation_time = 0.);
        press(&ctx, &mut editor, "Open Electronics source…");
        press(&ctx, &mut editor, "Cell");
        press(&ctx, &mut editor, "Apply availability");
        let changed = source(&editor, "electronics.xml");
        press(&ctx, &mut editor, "Return to Rover");
        assert!(editor.pending.is_some());
        editor.pending = None;
        assert_eq!(
            source(&editor, "electronics.xml"),
            changed,
            "canceling the switch must keep the source edit and task"
        );
        assert!(matches!(
            editor.integration.form.as_ref().unwrap().task,
            Task::Exposure(_)
        ));
        press(&ctx, &mut editor, "Return to Rover");
        continue_pending(&mut editor, false);
        assert_eq!(
            std::fs::read(dir.path().join("electronics.xml")).unwrap(),
            before
        );
        let Task::Assignment(task) = &editor.integration.form.as_ref().unwrap().task else {
            panic!()
        };
        assert!(task.recommendation.is_none() && task.selected.is_none());
        assert!(task.notice.as_ref().unwrap().contains("not saved"));
        assert!(
            editor
                .document()
                .unwrap()
                .definition()
                .integration()
                .unwrap()
                .assignments
                .is_empty()
        );
        assert!(
            labels(&ctx, &mut editor)
                .iter()
                .any(|(s, _)| s.contains("No compatible Battery"))
        );
    }
    #[test]
    fn returning_to_a_changed_requirement_refuses_the_stale_task_without_writing() {
        let (dir, mut editor) = fixture(true);
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.style_mut_of(ctx.theme(), |s| s.animation_time = 0.);
        press(&ctx, &mut editor, "Open Electronics source…");
        press(&ctx, &mut editor, "Cell");
        press(&ctx, &mut editor, "Apply availability");
        editor.save().unwrap();
        let path = dir.path().join("system.xml");
        let changed = SourceDocument::parse(&std::fs::read_to_string(&path).unwrap())
            .unwrap()
            .apply(&Edit::Remove(ObjectId::new("chassis").unwrap()))
            .unwrap();
        std::fs::write(&path, changed.source()).unwrap();
        press(&ctx, &mut editor, "Return to Rover");
        assert!(
            editor
                .error
                .as_ref()
                .unwrap()
                .contains("original requirement changed")
        );
        assert!(matches!(
            editor.integration.form.as_ref().unwrap().task,
            Task::Overview
        ));
        assert_eq!(editor.document().unwrap().source(), changed.source());
        assert_eq!(std::fs::read_to_string(path).unwrap(), changed.source());
    }

    #[test]
    fn linked_repair_returns_inside_the_scene_without_replacing_its_paused_worker_capture() {
        use std::time::{Duration, Instant};
        let (dir, editor) = fixture(true);
        drop(editor);
        let system = dir.path().join("system.xml");
        let electronics = dir.path().join("electronics.xml");
        let read = |path: &std::path::Path| {
            SourceDocument::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
        };
        let system_missing = read(&system)
            .apply(&Edit::AddAttachment(Attachment {
                id: ObjectId::new("board_mount").unwrap(),
                a: Endpoint::Body {
                    path: vec![InstanceId::new("chassis").unwrap()],
                    solid: ObjectId::new("body").unwrap(),
                },
                b: Endpoint::Body {
                    path: vec![InstanceId::new("electronics").unwrap()],
                    solid: ObjectId::new("body").unwrap(),
                },
                frame_a: Pose {
                    position: [1., 0., 0.],
                    ..Default::default()
                },
                frame_b: Pose::default(),
                collide: false,
                method: AttachmentMethod::Explicit,
                geometry_a: None,
                geometry_b: None,
            }))
            .unwrap();
        let electronics_missing = std::fs::read_to_string(&electronics).unwrap();
        std::fs::write(
            &electronics,
            read(&electronics)
                .apply(&Edit::SetProvider(ResourceBoundary {
                    id: ObjectId::new("storage").unwrap(),
                    kind: ResourceKind::ChargingStorage,
                    target: ResourceTarget::Local {
                        object: ObjectId::new("cell").unwrap(),
                        member: "storage".into(),
                    },
                }))
                .unwrap()
                .source(),
        )
        .unwrap();
        std::fs::write(
            &system,
            system_missing
                .apply(&Edit::SetAssignment(Assignment {
                    requirement: ResourceTarget::Child {
                        child: InstanceId::new("chassis").unwrap().into(),
                        member: ObjectId::new("storage").unwrap(),
                    },
                    provider: ResourceTarget::Child {
                        child: InstanceId::new("electronics").unwrap().into(),
                        member: ObjectId::new("storage").unwrap(),
                    },
                }))
                .unwrap()
                .source(),
        )
        .unwrap();
        let scene = dir.path().join("scene.xml");
        std::fs::write(&scene,format!(r#"<scene schema="1" uid="{}" name="Captured Rover"><environment ground="false" gravity="0 0 0"/><include id="robot" ownership="owned" path="system.xml"/></scene>"#,phoxal::model::identity::DefinitionUid::from_bytes([229;16]).unwrap())).unwrap();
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
        let identity = editor
            .run
            .state
            .observation
            .as_ref()
            .unwrap()
            .identity
            .clone();
        let time = editor.run.state.observation.as_ref().unwrap().time_ns;
        // An external source edit creates a repair in authored state after capture.
        std::fs::write(&system, system_missing.source()).unwrap();
        std::fs::write(&electronics, &electronics_missing).unwrap();
        editor.session.as_mut().unwrap().refresh();
        editor.refresh().unwrap();
        editor.enter(&InstanceId::new("robot").unwrap()).unwrap();
        let parent_history_view = editor.history[0].view.clone();
        let issue = Plan::resolve(editor.resolved.as_ref().unwrap(), step(&editor))
            .issues
            .into_iter()
            .find(|i| matches!(i.kind, IssueKind::ChargingStorage(_)))
            .unwrap();
        open_issue(&mut editor, &issue);
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.style_mut_of(ctx.theme(), |s| s.animation_time = 0.);
        let view = editor.view.clone();
        press(&ctx, &mut editor, "Open Electronics source…");
        assert!(std::sync::Arc::ptr_eq(
            &capture,
            editor.run.state.prepared.as_ref().unwrap()
        ));
        press(&ctx, &mut editor, "Cell");
        press(&ctx, &mut editor, "Apply availability");
        press(&ctx, &mut editor, "Return to Rover");
        continue_pending(&mut editor, true);
        editor.run.poll();
        assert_eq!(
            editor.session.as_ref().unwrap().entry,
            scene.canonicalize().unwrap()
        );
        assert_eq!(
            editor
                .occurrence
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>(),
            ["robot"]
        );
        assert_eq!(
            editor.active.as_ref(),
            Some(&system.canonicalize().unwrap())
        );
        assert!(editor.view == view);
        assert!(editor.history[0].view == parent_history_view);
        assert!(std::sync::Arc::ptr_eq(
            &capture,
            editor.run.state.prepared.as_ref().unwrap()
        ));
        assert_eq!(editor.run.state.mode, crate::run::Mode::Paused);
        assert_eq!(
            editor.run.state.observation.as_ref().unwrap().identity,
            identity
        );
        assert_eq!(editor.run.state.observation.as_ref().unwrap().time_ns, time);
        assert!(!editor.run.preparing);
        assert!(
            matches!(&editor.integration.form.as_ref().unwrap().task,Task::Assignment(task) if task.original.is_none() && task.selected.is_none() && task.recommendation.is_some())
        );
        assert!(
            !editor.session.as_ref().unwrap().files()[&electronics.canonicalize().unwrap()]
                .editable
        );
    }

    #[test]
    fn linked_return_actions_stay_visible_with_a_long_owner_name() {
        let (_dir, mut editor) = fixture(true);
        cancel(&mut editor);
        editor
            .apply(&[Edit::RenameRoot("Wide Rover W".repeat(16))])
            .unwrap();
        editor.save().unwrap();
        let issue = Plan::resolve(editor.resolved.as_ref().unwrap(), step(&editor))
            .issues
            .into_iter()
            .find(|i| matches!(i.kind, IssueKind::ChargingStorage(_)))
            .unwrap();
        open_issue(&mut editor, &issue);
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.style_mut_of(ctx.theme(), |s| s.animation_time = 0.);
        open_linked_source(&mut editor, &InstanceId::new("electronics").unwrap().into());
        assert_eq!(
            editor.active.as_ref().unwrap().file_name().unwrap(),
            "electronics.xml"
        );
        let text = labels(&ctx, &mut editor);
        for label in ["Make Battery available", "Return to task"] {
            let rect = text
                .iter()
                .find(|(s, _)| s == label)
                .unwrap_or_else(|| panic!("Missing {label}: {text:?}"))
                .1;
            assert!(
                rect.left() >= 0.
                    && rect.right() <= 1280.
                    && rect.top() >= 96.
                    && rect.bottom() <= 680.,
                "unreachable {label}: {rect:?}"
            );
        }
    }

    #[test]
    fn exposure_navigation_refuses_linked_owners_and_never_offers_scene_wiring() {
        let (dir, mut editor) = fixture(true);
        let before = source(&editor, "electronics.xml");
        assert_eq!(owners(&editor).len(), 1);
        assert!(!owners(&editor)[0].2);
        start(&mut editor, InstanceId::new("electronics").unwrap().into());
        assert!(editor.occurrence.is_empty());
        assert!(editor.error.as_ref().unwrap().contains("linked"));
        assert_eq!(source(&editor, "electronics.xml"), before);
        editor.error = None;
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        press(&ctx, &mut editor, "Open Electronics source…");
        assert_eq!(
            editor.active.as_ref(),
            Some(&dir.path().join("electronics.xml").canonicalize().unwrap())
        );
        assert!(
            editor.editable(),
            "the explicit source action opens an independent editable root"
        );
        assert!(editor.occurrence.is_empty());
        assert_eq!(source(&editor, "electronics.xml"), before);
        drop(editor);
        let scene = dir.path().join("scene.xml");
        std::fs::write(&scene,format!(r#"<scene schema="1" uid="{}" name="Independent"><include id="battery" ownership="owned" path="electronics.xml"/></scene>"#,phoxal::model::identity::DefinitionUid::from_bytes([228;16]).unwrap())).unwrap();
        let editor = Editor::testing(crate::documents::DocumentSession::open(scene).unwrap());
        assert!(owners(&editor).is_empty());
    }
}
