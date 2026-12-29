//! Navigation for current authored Problems. The source witness stays separate from log text.
use super::super::{activity, activity::Activity, develop, object_editor};
use crate::{
    app::Editor,
    assembly::Address,
    resolution::{Diagnostic, ResolvedRoot},
    source::{Definition, Issue, Kind, SourceDocument},
};
use bevy_egui::egui;
use phoxal::model::identity::{InstanceId, ObjectId};
use std::{path::PathBuf, sync::Arc};

#[derive(Clone)]
pub(super) struct Target {
    root: PathBuf,
    source: PathBuf,
    document: Arc<SourceDocument>,
    scope: Vec<InstanceId>,
    context: String,
    workspace: Activity,
    focus: Focus,
    issue: Option<Issue>,
}

#[derive(Clone)]
enum Focus {
    Definition,
    Object(ObjectId),
    Software(develop::SearchTarget),
    Hardware,
    TestProgram(ObjectId),
    ReviewAttachment(ObjectId),
}

impl Target {
    pub(super) fn context(&self) -> &str {
        &self.context
    }

    pub(super) fn action_label(&self) -> &'static str {
        if matches!(self.focus, Focus::ReviewAttachment(_)) {
            return "Review attachment…";
        }
        if matches!(self.focus, Focus::Definition) {
            return "Open owning definition…";
        }
        match self.workspace {
            Activity::Design => activity::open_design_label(self.document.kind()),
            Activity::Develop => "Open in Develop",
            Activity::Test => "Open in Test",
        }
    }

    pub(super) fn available(&self, editor: &Editor) -> bool {
        editor
            .resolved
            .as_ref()
            .is_some_and(|root| root.entry == self.root)
            && editor.design_draft.is_none()
            && !editor.edit_in_progress_except_occurrence_inspection()
            && !develop::has_cable_draft(editor)
            && !crate::scenario_ui::has_draft(editor)
            && !crate::ui::modal::task_owns_input(editor)
            && (self.workspace != Activity::Test
                || (!editor.run.preparing && editor.run.state.mode == crate::run::Mode::Stopped))
    }

    pub(super) fn reveal(&self, editor: &mut Editor, ctx: &egui::Context) -> Result<(), String> {
        if editor
            .resolved
            .as_ref()
            .is_none_or(|root| root.entry != self.root)
        {
            return Err("This problem belongs to a different source context.".into());
        }
        if !self.available(editor) {
            return Err("Finish the current task before opening this problem.".into());
        }
        activity::open_authored_target(editor, self.workspace, &self.root, &self.scope, |root| {
            let source = if self.scope.is_empty() {
                Some(&root.entry)
            } else {
                root.occurrences
                    .iter()
                    .find(|occurrence| occurrence.path.instances == self.scope)
                    .map(|occurrence| &occurrence.source)
            };
            if source != Some(&self.source)
                || root.definitions.get(&self.source).is_none_or(|current| {
                    !Arc::ptr_eq(&current.document, &self.document)
                        && current.document.digest() != self.document.digest()
                })
                || self.issue.as_ref().is_some_and(|issue| {
                    !root
                        .diagnostics
                        .iter()
                        .any(|item| item.path == self.source && item.issue == *issue)
                })
            {
                return Err("The problem’s source changed. Review the current Problems.".into());
            }
            Ok(())
        })?;
        match &self.focus {
            Focus::Definition => editor.properties = true,
            Focus::Object(id) => {
                editor.select(id.clone());
                object_editor::selection_clicked(editor);
            }
            Focus::Software(target) => develop::reveal_search_target(editor, ctx, target),
            Focus::Hardware => develop::reveal_hardware(editor),
            Focus::TestProgram(id) => crate::scenario_ui::open_program(editor, id.clone()),
            Focus::ReviewAttachment(id) => {
                editor.select(id.clone());
                if editor.editable() {
                    crate::mechanism_edit::edit_attachment(editor, id);
                } else {
                    object_editor::selection_clicked(editor);
                }
            }
        }
        Ok(())
    }
}

pub(super) fn source(editor: &Editor, diagnostic: &Diagnostic) -> Option<Target> {
    let root = editor.resolved.as_ref()?;
    let document = &root.definitions.get(&diagnostic.path)?.document;
    let (scope, shared) = if diagnostic.path == root.entry {
        (&[][..], 0)
    } else {
        definition_scope(root, &diagnostic.path, &editor.occurrence)?
    };
    let elements = document.syntax().elements();
    let ancestry = std::iter::successors(Some(diagnostic.issue.element), |&index| {
        elements.get(index)?.parent()
    });
    let id = diagnostic
        .issue
        .object
        .as_deref()
        .or_else(|| {
            ancestry.clone().find_map(|index| {
                elements
                    .get(index)?
                    .attribute("id")
                    .map(|attr| attr.value())
            })
        })
        .filter(|id| {
            // An invalid duplicate can have the same textual ID as a different rendered object.
            elements
                .iter()
                .filter(|element| {
                    element
                        .attribute("id")
                        .is_some_and(|attr| attr.value() == *id)
                        && !element
                            .parent()
                            .is_some_and(|parent| elements[parent].name() == "cad")
                })
                .take(2)
                .count()
                == 1
        })
        .and_then(|id| ObjectId::new(id).ok());
    let (workspace, focus) = ancestry
        .filter_map(|index| elements.get(index))
        .find_map(|element| focus(document, element.name(), id.as_ref()))
        .unwrap_or((workspace(document.kind()), Focus::Definition));
    let mut context = context(document, scope);
    if shared > 1 {
        context.push_str(&format!(" · Shared source across {shared} occurrences"));
    }
    Some(Target {
        root: root.entry.clone(),
        source: diagnostic.path.clone(),
        document: document.clone(),
        scope: scope.to_vec(),
        context,
        workspace,
        focus,
        issue: Some(diagnostic.issue.clone()),
    })
}

/// Repeated instances of the same authored definition share source problems. Prefer the
/// active branch (and writable context on ties) and describe the shared source explicitly.
fn definition_scope<'a>(
    root: &'a ResolvedRoot,
    definition: &std::path::Path,
    active: &[InstanceId],
) -> Option<(&'a [InstanceId], usize)> {
    let mut best = None;
    let mut shared = 0;
    for occurrence in root
        .occurrences
        .iter()
        .filter(|entry| entry.source == definition)
    {
        shared += 1;
        let scope = occurrence.path.instances.as_slice();
        let common = active.iter().zip(scope).take_while(|(a, b)| a == b).count();
        let score = (scope == active, common, occurrence.source_editable);
        if best.is_none_or(|(_, old)| score > old) {
            best = Some((scope, score));
        }
    }
    Some((best?.0, shared))
}

pub(super) fn attachment(editor: &Editor, address: &Address) -> Option<Target> {
    let root = editor.resolved.as_ref()?;
    let (source, editable) = if address.scope.is_empty() {
        (&root.entry, root.definitions.get(&root.entry)?.editable)
    } else {
        let occurrence = root
            .occurrences
            .iter()
            .find(|entry| entry.path.instances == address.scope)?;
        (&occurrence.source, occurrence.source_editable)
    };
    let document = &root.definitions.get(source)?.document;
    if !document
        .definition()
        .integration()?
        .attachments
        .iter()
        .any(|a| a.id == address.object)
    {
        return None;
    }
    Some(Target {
        root: root.entry.clone(),
        source: source.clone(),
        document: document.clone(),
        scope: address.scope.clone(),
        context: format!(
            "{} · {}",
            context(document, &address.scope),
            document.object_name(&address.object)
        ),
        workspace: Activity::Design,
        focus: if editable {
            Focus::ReviewAttachment(address.object.clone())
        } else {
            Focus::Object(address.object.clone())
        },
        issue: None,
    })
}

fn context(document: &SourceDocument, scope: &[InstanceId]) -> String {
    if scope.is_empty() {
        return document.header().name.clone();
    }
    let path = scope
        .iter()
        .map(InstanceId::as_str)
        .collect::<Vec<_>>()
        .join("/");
    format!("{path} · {}", document.header().name)
}

fn workspace(kind: Kind) -> Activity {
    match kind {
        Kind::Component | Kind::System => Activity::Design,
        Kind::Behavior => Activity::Develop,
        Kind::Scene | Kind::Scenario => Activity::Test,
    }
}

fn focus(
    document: &SourceDocument,
    record: &str,
    id: Option<&ObjectId>,
) -> Option<(Activity, Focus)> {
    let integration = document.definition().integration();
    match record {
        "host" | "wire" if document.kind() == Kind::System => {
            return Some((Activity::Develop, Focus::Hardware));
        }
        "behavior" | "connection" | "controller" if document.kind() == Kind::System => {
            let integration = integration?;
            let target = match record {
                "behavior" => id
                    .filter(|id| {
                        integration
                            .behaviors
                            .iter()
                            .any(|program| program.id == **id)
                    })
                    .cloned()
                    .map(develop::SearchTarget::Behavior),
                "connection" => id
                    .filter(|id| integration.connections.iter().any(|link| link.id == **id))
                    .cloned()
                    .map(develop::SearchTarget::Connection),
                _ => integration
                    .controller
                    .as_ref()
                    .map(|_| develop::SearchTarget::Controller {
                        executable: integration.controller_program().is_some(),
                    }),
            };
            return Some((
                Activity::Develop,
                target.map_or(Focus::Definition, Focus::Software),
            ));
        }
        "driver" | "driver_configuration" => return Some((Activity::Develop, Focus::Definition)),
        "program" => {
            if let Definition::Scenario(scenario) = document.definition()
                && let Some(program) = &scenario.program
                && Some(&program.id) == id
            {
                return Some((Activity::Test, Focus::TestProgram(program.id.clone())));
            }
        }
        _ => {}
    }
    let id = id.filter(|id| contains_object(document, id))?;
    Some((workspace(document.kind()), Focus::Object(id.clone())))
}

fn contains_object(document: &SourceDocument, id: &ObjectId) -> bool {
    let definition = document.definition();
    if document.materials().contains_key(id)
        || definition
            .children()
            .iter()
            .any(|child| child.id.as_str() == id.as_str())
    {
        return true;
    }
    match definition {
        Definition::Assembly(assembly) => {
            macro_rules! any {
                ($($field:ident),*) => {
                    $(assembly.$field.iter().any(|item| item.id == *id))||*
                };
            }
            any!(
                solids,
                joints,
                mounts,
                mount_exports,
                batteries,
                computing,
                charge_ports,
                contact_sensors,
                perception_sensors,
                imus,
                lights,
                vacuums
            ) || assembly
                .integration
                .attachments
                .iter()
                .any(|attachment| attachment.id == *id)
        }
        Definition::Scene(scene) => scene.frames.iter().any(|frame| frame.id == *id),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::DocumentSession;

    #[test]
    fn problem_reveals_the_exact_nested_twin_arm_attachment_from_test() {
        let directory = tempfile::tempdir().unwrap();
        crate::run::testing::copy_repository_paths(
            directory.path(),
            &[
                "examples/robotics/twin-arm",
                "examples/hardware-benches/tt-flywheel-bench/behaviors/spin",
                "library/components/motion-and-mechanics/tt-gearmotor",
            ],
        );
        let scene = directory
            .path()
            .join("examples/robotics/twin-arm/scene.xml")
            .canonicalize()
            .unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&scene).unwrap());
        editor.sync_project_presentation();
        let ctx = egui::Context::default();
        let address = Address {
            scope: ["rig", "right_arm"]
                .into_iter()
                .map(|id| InstanceId::new(id).unwrap())
                .collect(),
            object: ObjectId::new("link_mount").unwrap(),
        };
        let target = attachment(&editor, &address).unwrap();
        assert!(target.context().starts_with("rig/right_arm · "));
        assert_eq!(target.action_label(), "Review attachment…");
        assert!(target.available(&editor));
        editor.view.yaw = 0.91;
        target.reveal(&mut editor, &ctx).unwrap();
        assert_eq!(Activity::current(&editor), Activity::Design);
        assert_eq!(editor.occurrence, address.scope);
        assert_eq!(editor.selected(), Some(&address.object));
        assert_eq!(
            crate::mechanism_edit::editing(&editor),
            Some(address.object)
        );
        assert!(!editor.source_dirty());
        assert!(crate::mechanism_edit::cancel(&mut editor));
        activity::open_test_target(&mut editor, &scene).unwrap();
        assert_eq!(editor.active.as_deref(), Some(scene.as_path()));
        assert_eq!(editor.view.yaw, 0.91);
    }

    #[test]
    fn source_problem_reveals_the_authored_include_and_checks_for_staleness() {
        let directory = crate::scenario::qualification::fixture();
        let world = directory
            .path()
            .join("scenario.xml")
            .canonicalize()
            .unwrap();
        let system = directory.path().join("system.xml").canonicalize().unwrap();
        let original = std::fs::read_to_string(&system).unwrap();
        let invalid = original.replace("components/cube/component.xml", "components/missing.xml");
        std::fs::write(&system, invalid).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&world).unwrap());
        let diagnostic = editor
            .resolved
            .as_ref()
            .unwrap()
            .diagnostics
            .iter()
            .find(|issue| {
                issue.path == system
                    && issue.issue.object.as_deref() == Some("geometry")
                    && issue.issue.field.as_deref() == Some("path")
            })
            .unwrap();
        let target = source(&editor, diagnostic).unwrap();
        let ctx = egui::Context::default();
        assert_eq!(target.action_label(), "Open in Assemble");
        editor.settings = true;
        assert!(!target.available(&editor));
        assert!(target.reveal(&mut editor, &ctx).is_err());
        assert_eq!(editor.active.as_deref(), Some(world.as_path()));
        editor.settings = false;
        target.reveal(&mut editor, &ctx).unwrap();
        assert_eq!(editor.active.as_deref(), Some(system.as_path()));
        assert_eq!(editor.selected().map(ObjectId::as_str), Some("geometry"));
        assert_eq!(editor.occurrence[0].as_str(), "cube");
        std::fs::write(&system, original).unwrap();
        editor.refresh().unwrap();
        assert!(target.reveal(&mut editor, &ctx).is_err());
        assert!(!editor.source_dirty());
    }
}
