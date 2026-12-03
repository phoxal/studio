//! Independent-source navigation for one availability repair. No document or Run is copied.
use super::*;

#[derive(Clone)]
pub struct LinkedExposureOpen {
    back: Box<LinkedExposureReturn>,
}
#[derive(Clone)]
pub struct LinkedExposureReturn {
    entry: PathBuf,
    visit: crate::app::Visit,
    history: Vec<crate::app::Visit>,
    assignment: AssignmentTask,
    leaf: RelativeOccurrencePath,
    source: PathBuf,
    pub(super) owner_name: String,
    pub(super) requested: Option<ObjectId>,
}
pub(super) fn request_open(
    editor: &mut Editor,
    leaf: &RelativeOccurrencePath,
) -> Result<(), String> {
    if has_draft(editor)
        || crate::construction::has_draft(editor)
        || crate::mechanism_edit::has_draft(editor)
    {
        return Err(
            "Apply or cancel the current draft before opening a linked resource source".into(),
        );
    }
    let form = editor
        .integration
        .form
        .as_ref()
        .ok_or("Reopen the resource connection task")?;
    let Task::Assignment(assignment) = &form.task else {
        return Err("Open availability from a System resource task".into());
    };
    if form.document.kind() != Kind::System {
        return Err("Open availability from a System resource task".into());
    }
    if editor.active.as_ref() != Some(&form.source)
        || editor
            .document()
            .is_none_or(|d| d.digest() != form.revision)
    {
        return Err("Source changed; reopen the resource connection before navigating".into());
    }
    if !owners(editor)
        .iter()
        .any(|(candidate, _, editable)| candidate == leaf && !*editable)
    {
        return Err("This linked resource owner is no longer available".into());
    }
    let source = resource_source(editor, leaf)
        .cloned()
        .ok_or("This resource source is no longer available")?;
    let session = editor.session.as_ref().ok_or("No source session")?;
    let open = LinkedExposureOpen {
        back: Box::new(LinkedExposureReturn {
            entry: session.entry.clone(),
            visit: crate::app::Visit {
                source: form.source.clone(),
                kind: form.document.kind(),
                occurrence: editor.occurrence.clone(),
                view: form.camera.as_ref().map_or_else(
                    || editor.view.clone(),
                    |camera| camera.restored_view(editor),
                ),
                selection: session.selection.clone(),
                additional: editor.construction.additional.clone(),
            },
            history: editor.history.clone(),
            assignment: (**assignment).clone(),
            leaf: leaf.clone(),
            source,
            owner_name: form.document.header().name.clone(),
            requested: None,
        }),
    };
    // The existing request path retains drafts and presents Save/Discard before switching roots.
    editor.request(crate::app::Intent::OpenResourceExposure(Box::new(open)));
    Ok(())
}
pub(in crate::integration_ui) fn open_linked_root(
    editor: &mut Editor,
    open: LinkedExposureOpen,
) -> Result<(), String> {
    editor.execute(crate::app::Intent::OpenSource(open.back.source.clone()))?;
    let document = editor
        .document()
        .ok_or("Linked resource source did not open")?;
    if document.kind() != Kind::Component || document.is_composite_component() {
        return Err("Open the integrated Component that owns the resource".into());
    }
    let task = Task::Exposure(Box::new(Exposure {
        origin_source:editor.active.clone().unwrap(),origin_scope:Vec::new(),
        origin_name:document.header().name.clone(),assignment:open.back.assignment.clone(),leaf:None,selected:None,exposed:None,
        notice:Some("This is the independent source. Its changes may affect other uses. Save availability before returning to the original task.".into()),
        return_to:Some(open.back),
    }));
    begin(editor, task);
    Ok(())
}
pub(in crate::integration_ui) fn return_linked_root(
    editor: &mut Editor,
    back: LinkedExposureReturn,
) -> Result<(), String> {
    // Reopen saved source through the existing retain-Run navigation, then validate the old address.
    editor.execute(crate::app::Intent::OpenSource(back.entry))?;
    for child in &back.visit.occurrence {
        editor.enter(child)?;
    }
    if editor.active.as_ref() != Some(&back.visit.source) {
        open_current(editor, None, false);
        return Err(
            "The original resource owner changed. Review Setup in the containing definition."
                .into(),
        );
    }
    let same_history = editor.resolved.as_ref().is_some_and(|root| {
        back.history.iter().all(|visit| {
            root.occurrences
                .iter()
                .any(|o| o.path.instances == visit.occurrence && o.source == visit.source)
        })
    });
    if same_history {
        editor.history = back.history;
    }
    editor.view = back.visit.view;
    editor.construction.additional = back.visit.additional;
    editor.session.as_mut().unwrap().selection = back.visit.selection;
    open_current(editor, None, false);
    let document = editor.document().unwrap();
    let same_leaf = resource_source(editor, &back.leaf) == Some(&back.source);
    let requested = back.requested.map(|member| ResourceTarget::Child {
        child: back.leaf,
        member,
    });
    let recommendation = requested
        .as_ref()
        .filter(|target| same_leaf && charging_targets(editor, &document, true).contains(target))
        .cloned();
    let notice = if recommendation.is_some() {
        "Battery availability is saved. Review and Apply the connection explicitly.".into()
    } else if requested.is_some() && !same_leaf {
        "The Component occurrence now points to a different source. Choose the current resource before applying the connection.".into()
    } else if requested.is_some() {
        "This availability edit was not saved. The connection is unchanged.".into()
    } else {
        "No availability change was made. The connection is unchanged.".into()
    };
    let mut assignment = back.assignment;
    assignment.recommendation = recommendation;
    assignment.notice = Some(notice);
    resume_assignment(editor, assignment)
}
