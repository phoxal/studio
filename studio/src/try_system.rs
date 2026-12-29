//! A temporary Scene for simulating a Component or System through the ordinary Run.
use crate::{
    app::{AuthoringLease, Editor, Intent, Visit},
    documents::DocumentSession,
    source::*,
};
use phoxal::model::identity::{DefinitionUid, InstanceId, ObjectId};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

pub(crate) const CAMERA_TARGET: &str = "camera_target";
pub(crate) const PREVIEW_LABEL: &str = "Simulation preview";
pub(crate) const EMPTY_SYSTEM_HELP: &str =
    "Create or add a Component before opening this System’s simulation.";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Preview {
    Default,
    Free,
    Devices,
}

pub(crate) struct Temporary {
    preview: Preview,
    pub directory: tempfile::TempDir,
    pub origin: PathBuf,
    origin_occurrence: Vec<InstanceId>,
    pub entry: PathBuf,
    pub visit: Visit,
    pub history: Vec<Visit>,
    pub origin_owner: Option<AuthoringLease>,
    pub origin_draft: Option<DocumentSession>,
    staged_draft: Option<DraftRevision>,
    pub subject: InstanceId,
    pub environment: Option<String>,
}

type DraftRevision = BTreeMap<PathBuf, Arc<SourceDocument>>;

fn draft_revision(session: &DocumentSession) -> DraftRevision {
    session
        .files()
        .iter()
        .filter(|(_, file)| file.editable)
        .map(|(path, file)| (path.clone(), file.document.clone()))
        .collect()
}

pub(crate) fn draft_changed(editor: &Editor) -> bool {
    let Some(preview) = &editor.try_system else {
        return false;
    };
    let Some(staged) = &preview.staged_draft else {
        return false;
    };
    let origin = if editor.has_preview_return() {
        editor.session.as_ref()
    } else {
        preview.origin_draft.as_ref()
    };
    origin.is_some_and(|session| {
        !session
            .files()
            .iter()
            .filter(|(_, file)| file.editable)
            .map(|(path, file)| (path, file.document.source()))
            .eq(staged
                .iter()
                .map(|(path, document)| (path, document.source())))
    })
}

pub(crate) fn refresh_draft(editor: &mut Editor) -> Result<(), String> {
    if !active(editor) || !draft_changed(editor) {
        return Ok(());
    }
    let preview = editor.try_system.as_ref().unwrap();
    let mut origin = preview
        .origin_draft
        .clone()
        .ok_or("The preview has no retained source.")?;
    let revision = draft_revision(&origin);
    let resolved = origin.resolve()?;
    let selected = resolved
        .occurrences
        .iter()
        .find(|occurrence| occurrence.path.instances == preview.origin_occurrence);
    if selected.is_none_or(|occurrence| occurrence.source != preview.origin) {
        return Err("The original occurrence was removed or replaced. Restore it in the source definition, or open a new simulation preview for the replacement.".into());
    }
    let document = resolved.definitions[&preview.origin].document.clone();
    let directory = tempfile::Builder::new()
        .prefix("draft-")
        .tempdir_in(preview.directory.path())
        .map_err(|error| error.to_string())?;
    let source =
        origin.stage_simulation_snapshot(&preview.origin, &directory.path().join("design"))?;
    let staged = stage_preview(
        directory,
        &source,
        &document,
        None,
        None,
        preview.preview,
        0.,
    )?;
    let staged_include = &staged.root.root().definition().children()[0];
    let target = staged
        .root
        .occurrences
        .iter()
        .find(|occurrence| {
            occurrence.path.instances.as_slice() == std::slice::from_ref(&staged.subject)
        })
        .ok_or("Could not resolve the updated simulation subject.")?;
    let mut scene = editor
        .session
        .clone()
        .ok_or("The preview Scene is no longer open.")?;
    let mut subject = scene
        .root()
        .definition()
        .children()
        .iter()
        .find(|include| include.id == preview.subject)
        .cloned()
        .ok_or("The preview subject is no longer placed in this Scene.")?;
    subject.reference = Reference::External(crate::assembly_ui::local_reference(
        &scene.package,
        &target.source,
    )?);
    subject
        .expected_uid
        .clone_from(&staged_include.expected_uid);
    subject.package_entry = None;
    let selection = scene.selection.clone();
    scene.apply(&scene.entry.clone(), &[Edit::ReplaceInclude(subject)])?;
    scene.selection = selection;
    let resolved = scene.resolve()?;
    resolved.require_valid()?;
    scene.save_with_new_files_checked(Vec::new(), || editor.verify_write_owner())?;
    // The preview root owns all versions. A retained run and Scene Undo may still use earlier files.
    let _ = staged.directory.keep();
    editor.session = Some(scene);
    editor.adopt_resolution(resolved);
    editor.try_system.as_mut().unwrap().staged_draft = Some(revision);
    Ok(())
}
pub(crate) fn active(editor: &Editor) -> bool {
    owns_session(editor)
        && editor
            .session
            .as_ref()
            .is_some_and(|session| editor.active.as_ref() == Some(&session.entry))
}

pub(crate) fn owns_session(editor: &Editor) -> bool {
    editor.try_system.as_ref().is_some_and(|t| {
        editor
            .session
            .as_ref()
            .is_some_and(|s| s.entry.starts_with(t.directory.path()))
    })
}

pub(crate) fn devices_only(editor: &Editor) -> bool {
    owns_session(editor)
        && editor
            .try_system
            .as_ref()
            .is_some_and(|setup| setup.preview == Preview::Devices)
}

pub(crate) fn free_simulation(editor: &Editor) -> bool {
    active(editor)
        && editor
            .try_system
            .as_ref()
            .is_some_and(|setup| setup.environment.is_some())
}

pub(crate) fn leaves_preview(intent: &Intent) -> bool {
    matches!(
        intent,
        Intent::Open(_)
            | Intent::Untitled(_)
            | Intent::New { edit_now: true, .. }
            | Intent::Close
            | Intent::Quit
    )
}

pub(crate) fn review_close(editor: &Editor, intent: &Intent) -> bool {
    (matches!(intent, Intent::ClosePreview)
        && (!devices_only(editor) || editor.dirty() || editor.has_editor_draft()))
        || leaves_preview(intent)
            && (owns_session(editor)
                || editor.has_preview_return()
                    && !editor.dirty()
                    && !editor.has_editor_draft()
                    && !editor.welcome.busy())
}

pub(crate) fn empty_world(editor: &Editor) -> bool {
    active(editor)
        && editor
            .graph
            .as_ref()
            .is_some_and(|graph| graph.bodies.is_empty())
}

pub(crate) fn available(editor: &Editor) -> bool {
    !editor.has_preview_return()
        && editor.run.state.mode == crate::run::Mode::Stopped
        && !editor.run.preparing
        && editor
            .document()
            .is_some_and(|document| document.kind().is_assembly())
        && editor.active.as_ref().is_some_and(|source| {
            editor
                .try_system
                .as_ref()
                .is_none_or(|preview| !source.starts_with(preview.directory.path()))
        })
}

pub(crate) fn begin(editor: &mut Editor) -> Result<(), String> {
    begin_in(editor, None, Preview::Default)
}

pub(crate) fn begin_in(
    editor: &mut Editor,
    template: Option<&Path>,
    preview: Preview,
) -> Result<(), String> {
    let source = editor
        .active
        .clone()
        .ok_or("Open a Component or System first")?;
    let document = editor
        .document()
        .ok_or("Open a Component or System first.")?;
    if !document.kind().is_assembly() {
        return Err("Open a Component or System to preview its simulation.".into());
    }
    if !available(editor) {
        return Err(
            "Stop the current simulation and open an authored Component or System to start a preview".into(),
        );
    }
    if editor.has_editor_draft() {
        return Err("Apply or cancel the current editor draft before starting a preview.".into());
    }
    let height = if preview == Preview::Devices {
        let graph = editor
            .graph
            .as_ref()
            .ok_or("Resolve the assembly before trying its devices.")?;
        let frame = graph
            .placements
            .get(&editor.occurrence)
            .copied()
            .unwrap_or_default();
        crate::scene_ui::prepared_ground_offset_in(
            graph,
            &editor.assets.ready,
            &editor.occurrence,
            frame,
        )?
    } else {
        0.
    };
    let origin_owner = editor.suspend_write_owner()?;
    let use_draft = editor.source_dirty();
    let owner = if use_draft {
        None
    } else {
        package_entry(editor, &source)?
    };
    let origin = editor
        .session
        .as_mut()
        .ok_or("Open a source package first")?;
    let origin_entry = origin.entry.clone();
    let visit = Visit {
        source: source.clone(),
        kind: document.kind(),
        occurrence: editor.occurrence.clone(),
        view: editor.view.clone(),
        selection: origin.selection.clone(),
        additional: editor.construction.additional.clone(),
    };
    let history = editor.history.clone();
    let directory = preview_directory()?;
    let draft_source = if use_draft {
        Some(origin.stage_simulation_snapshot(&source, &directory.path().join("design"))?)
    } else {
        None
    };
    let origin_draft = use_draft.then(|| origin.clone());
    let staged_draft = origin_draft.as_ref().map(draft_revision);
    let StagedPreview {
        directory,
        root,
        subject,
        environment,
    } = stage_preview(
        directory,
        draft_source.as_deref().unwrap_or(&source),
        &document,
        owner.as_deref(),
        template,
        preview,
        height,
    )?;
    require_usable_world(&root, document.kind())?;
    let entry = root.entry;
    let previous = editor.try_system.replace(Temporary {
        preview,
        directory,
        origin: source,
        origin_occurrence: visit.occurrence.clone(),
        entry: origin_entry,
        visit,
        history,
        origin_owner,
        origin_draft,
        staged_draft,
        subject: subject.clone(),
        environment,
    });
    if let Err(error) = editor.open_document(entry, false) {
        editor.try_system = previous;
        return Err(error);
    }
    editor.select(ObjectId::new(subject.as_str()).unwrap());
    crate::viewport::fit_all(editor);
    Ok(())
}

fn require_usable_world(root: &crate::resolution::ResolvedRoot, kind: Kind) -> Result<(), String> {
    let graph = crate::assembly::Graph::build(root);
    if !graph.issues.is_empty() {
        return Err(format!(
            "Correct the physical relationships before opening the simulation.\n{}",
            graph.issues.join("\n")
        ));
    }
    if graph.bodies.is_empty() {
        let step_ns = root.world.as_ref().unwrap().environment.step_ns;
        let plan = crate::resources::Plan::resolve(root, step_ns);
        plan.require_valid()?;
        require_preview_content(&graph, &plan, kind)?;
    }
    Ok(())
}

pub(crate) struct StagedPreview {
    pub(crate) directory: tempfile::TempDir,
    pub(crate) root: crate::resolution::ResolvedRoot,
    subject: InstanceId,
    environment: Option<String>,
}

pub(crate) fn stage_saved_preview(
    source: &crate::resolution::ResolvedRoot,
) -> Result<StagedPreview, String> {
    let directory = tempfile::Builder::new()
        .prefix("phoxal-run-assembly-")
        .tempdir()
        .map_err(|error| error.to_string())?;
    let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes())
        .map_err(|error| error.to_string())?;
    let mut session = DocumentSession::create(
        directory.path(),
        Kind::Scenario,
        uid,
        &source.root().header().name,
    )?;
    let ScenarioSubject { placement, files } =
        scenario_subject(&session.package, &source.entry, source.root(), None)?;
    let subject = placement.id.clone();
    session.apply(&session.entry.clone(), &[Edit::AddInclude(placement)])?;
    session.save_with_new_files(files)?;
    let root = session.resolve()?;
    root.require_valid()?;
    Ok(StagedPreview {
        directory,
        root,
        subject,
        environment: Some("Default ground".to_owned()),
    })
}

pub(crate) struct ScenarioSubject {
    pub(crate) placement: Include,
    pub(crate) files: Vec<(PathBuf, Vec<u8>)>,
}

pub(crate) fn scenario_subject(
    package: &Path,
    source: &Path,
    document: &SourceDocument,
    owner: Option<&Path>,
) -> Result<ScenarioSubject, String> {
    let mut placement = primary_placement(package, source, document, owner)?;
    let files = if document.kind() == Kind::Component {
        stage_scenario_component(package, &mut placement, source, document)?
    } else {
        Vec::new()
    };
    Ok(ScenarioSubject { placement, files })
}

fn preview_directory() -> Result<tempfile::TempDir, String> {
    tempfile::Builder::new()
        .prefix("phoxal-try-system-")
        .tempdir_in(
            std::env::temp_dir()
                .canonicalize()
                .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())
}

fn stage_preview(
    directory: tempfile::TempDir,
    source: &Path,
    document: &SourceDocument,
    owner: Option<&Path>,
    template: Option<&Path>,
    preview: Preview,
    height: f64,
) -> Result<StagedPreview, String> {
    let uid =
        DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes()).map_err(|e| e.to_string())?;
    let mut session =
        DocumentSession::create(directory.path(), Kind::Scene, uid, &document.header().name)?;
    let mut primary = primary_placement(&session.package, source, document, owner)?;
    primary.pose.position[2] = height;
    let (mut environment, mut edits) = match template {
        Some(path) => {
            let (name, edits, subject) = scene_setup(path, &session.package)?;
            primary.id = subject;
            (Some(name), edits)
        }
        None => (
            (preview != Preview::Default).then(|| "Default ground".to_owned()),
            Vec::new(),
        ),
    };
    let subject = primary.id.clone();
    edits.push(Edit::AddInclude(primary.clone()));
    session.apply(&session.entry.clone(), &edits)?;
    session.save()?;
    let review = |root: &crate::resolution::ResolvedRoot| {
        root.require_valid().map_err(|error| {
            format!(
                "Correct this {} before opening its simulation.\n{error}",
                document.kind().label()
            )
        })
    };
    let mut root = session.resolve()?;
    review(&root)?;
    if document.kind() == Kind::Component {
        let files = component_preview_system(
            &session.package,
            &mut primary,
            &root,
            &document.header().name,
            preview == Preview::Devices,
        )?;
        if !files.is_empty() {
            session.apply(&session.entry.clone(), &[Edit::ReplaceInclude(primary)])?;
            session.save_with_new_files(files)?;
            root = session.resolve()?;
            review(&root)?;
        }
        if preview == Preview::Devices
            && template.is_none()
            && let Some(pose) = camera_target(&root)
        {
            add_target(&mut session, pose)?;
            root = session.resolve()?;
            review(&root)?;
            environment = Some("Camera target".into());
        }
    }
    Ok(StagedPreview {
        directory,
        root,
        subject,
        environment,
    })
}

/// A standalone camera would otherwise face an empty plane at grazing incidence.
/// Keep the board out of robot motion checks and every authored environment.
fn camera_target(root: &crate::resolution::ResolvedRoot) -> Option<Pose> {
    let graph = crate::assembly::Graph::build(root);
    if graph.bodies.len() != 1 {
        return None;
    }
    let body = graph.bodies.values().next()?;
    let model = graph.assembly(&body.address.scope)?;
    let sensor = model
        .perception_sensors
        .iter()
        .find(|s| s.camera.is_some() && s.min_m < 1. && s.max_m > 1.)?;
    let frame = crate::mechanics::compose(body.pose, sensor.pose);
    let mut target = crate::mechanics::compose(
        frame,
        Pose {
            position: [0., 0., 1.005],
            ..Default::default()
        },
    );
    // A downward-facing camera can already see the floor.
    if target.position[2] < 0. {
        return None;
    }
    target.position[2] = target.position[2].max(0.15);
    Some(target)
}

fn add_target(scene: &mut DocumentSession, pose: Pose) -> Result<(), String> {
    let uid =
        DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes()).map_err(|e| e.to_string())?;
    let mut component = DocumentSession::create(
        &scene.package,
        Kind::Component,
        uid.clone(),
        "Camera target",
    )?;
    let mut solid = crate::construction::new_solid(Geometry::Box([0.3, 0.3, 0.01]));
    solid.id = ObjectId::new("board").unwrap();
    solid.visual.color = Some([1., 0.46, 0.07, 1.]);
    let primary = Primary::Body(solid.id.clone());
    component.apply(
        &component.entry.clone(),
        &[Edit::AddSolid(solid), Edit::SetPrimary(primary)],
    )?;
    let target = Include {
        id: InstanceId::new(CAMERA_TARGET).unwrap(),
        reference: Reference::Owned(Kind::Component.entry().into()),
        expected_uid: Some(uid),
        package_entry: None,
        label: Some("Camera target".into()),
        pose,
        placement: Placement::Fixed(Anchor {
            endpoint: AnchorTarget::Primary,
            pose: Pose::default(),
        }),
        parameters: Default::default(),
    };
    scene.apply(&scene.entry.clone(), &[Edit::AddInclude(target)])?;
    let xml = component.root().write();
    scene.save_with_new_files(vec![(component.entry, xml.into_bytes())])
}

pub(crate) fn require_preview_content(
    graph: &crate::assembly::Graph,
    plan: &crate::resources::Plan,
    kind: Kind,
) -> Result<(), String> {
    if !graph.bodies.is_empty()
        || !plan.drivers.is_empty()
        || plan
            .demand_w
            .keys()
            .any(|consumer| plan.has_simulation_power(consumer))
    {
        return Ok(());
    }
    Err(if kind == Kind::System {
        EMPTY_SYSTEM_HELP
    } else {
        "Add geometry or a Driver before opening this Component’s simulation."
    }
    .into())
}

fn scene_setup(path: &Path, package: &Path) -> Result<(String, Vec<Edit>, InstanceId), String> {
    let root = crate::resolution::resolve(path)?;
    root.require_valid()?;
    let document = root.root();
    let Definition::Scene(scene) = document.definition() else {
        return Err("Choose a Scene XML file for free simulation.".into());
    };
    let mut edits = vec![Edit::SetEnvironment(scene.environment.clone())];
    edits.extend(
        document
            .materials()
            .values()
            .cloned()
            .map(Edit::SetMaterial),
    );
    edits.extend(scene.frames.iter().cloned().map(Edit::SetFrame));
    for mut include in scene.occurrences.iter().cloned() {
        let scope = std::slice::from_ref(&include.id);
        let occurrence = root
            .occurrences
            .iter()
            .find(|occurrence| occurrence.path.instances == scope)
            .ok_or_else(|| format!("Could not resolve Scene participant {}.", include.id))?;
        let parent = root.entry.parent().unwrap();
        let target = match &include.reference {
            Reference::External(relative) => parent.join(relative),
            _ => occurrence.source.clone(),
        };
        let target = target.canonicalize().map_err(|error| error.to_string())?;
        include.package_entry = match (&include.reference, &include.package_entry) {
            (Reference::External(_), Some(entry)) => {
                let entry = parent
                    .join(entry)
                    .canonicalize()
                    .map_err(|error| error.to_string())?;
                Some(crate::assembly_ui::local_reference(package, &entry)?)
            }
            (Reference::Owned(_), _)
                if occurrence.source.parent() != Some(occurrence.package.as_path()) =>
            {
                let entry = root
                    .occurrence_package_entry(scope)
                    .ok_or_else(|| format!("Could not resolve the package for {}.", include.id))?;
                Some(crate::assembly_ui::local_reference(package, &entry)?)
            }
            _ => None,
        };
        include.reference =
            Reference::External(crate::assembly_ui::local_reference(package, &target)?);
        include.expected_uid = Some(occurrence.definition.clone());
        edits.push(Edit::AddInclude(include));
    }
    let subject = (0..)
        .map(|index| {
            if index == 0 {
                "subject".to_owned()
            } else {
                format!("subject_{index}")
            }
        })
        .find(|id| {
            !scene
                .occurrences
                .iter()
                .any(|entry| entry.id.as_str() == id)
                && !scene.frames.iter().any(|frame| frame.id.as_str() == id)
        })
        .expect("a finite Scene cannot use all subject IDs");
    Ok((
        document.header().name.clone(),
        edits,
        InstanceId::new(subject).unwrap(),
    ))
}

fn component_preview_system(
    package: &Path,
    placement: &mut Include,
    component_scene: &crate::resolution::ResolvedRoot,
    name: &str,
    devices_only: bool,
) -> Result<Vec<(PathBuf, Vec<u8>)>, String> {
    let plan = if devices_only {
        crate::resources::Plan::devices(component_scene, Environment::DEFAULT_SCENE_STEP_NS)
    } else {
        crate::resources::Plan::resolve(component_scene, Environment::DEFAULT_SCENE_STEP_NS)
    };
    let scope = std::slice::from_ref(&placement.id);
    let host = if plan.drivers.is_empty() {
        let needs_supply = plan.demand_w.keys().any(|consumer| {
            consumer
                .simulation_scope()
                .is_some_and(|load| load.starts_with(scope))
                && !plan.has_simulation_power(consumer)
        });
        if !needs_supply {
            return Ok(Vec::new());
        }
        None
    } else {
        let mut hosts = plan
            .computing
            .iter()
            .filter(|(_, computing)| crate::resources::virtual_profile(&computing.profile).is_ok());
        let (host, _) = hosts.next().ok_or(
            "This Component has a Driver but no compatible Computing capability. Add Computing or try it in a System with a Host.",
        )?;
        if hosts.next().is_some() {
            return Err("This Component has several Computing capabilities. Open its simulation from a System with a selected Host.".into());
        }
        let descendants = host
            .scope
            .strip_prefix(scope)
            .ok_or("The preview Computing is outside the Component")?;
        Some((descendants, &host.capability))
    };
    let has_primary = crate::assembly::Graph::build(component_scene)
        .primary(scope)
        .is_ok();
    let (path, source) = stage_component_system(package, placement, name, host, has_primary)?;
    Ok(vec![(path, source.into_bytes())])
}

pub(crate) fn stage_component_system(
    package: &Path,
    placement: &mut Include,
    name: &str,
    host: Option<(&[InstanceId], &ObjectId)>,
    has_primary: bool,
) -> Result<(PathBuf, String), String> {
    let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes())
        .map_err(|error| error.to_string())?;
    let mut system = DocumentSession::create(package, Kind::System, uid.clone(), name)?;
    let part = InstanceId::new("component").unwrap();
    let mut include = placement.clone();
    // The outer System carries the Scene placement. Do not apply it a second time.
    include.pose = Pose::default();
    include.placement = Placement::Free;
    include.id = part.clone();
    let mut edits = vec![Edit::AddInclude(include)];
    if let Some((descendants, computing)) = host {
        let mut host_path = vec![part.clone()];
        host_path.extend_from_slice(descendants);
        let component = RelativeOccurrencePath::from_instances(&host_path)
            .ok_or("The Computing path is too deep. Choose a Host in the containing System.")?;
        edits.push(Edit::SetSystemHost(Some(SystemHost {
            component,
            computing: computing.clone(),
        })));
    }
    if has_primary {
        edits.push(Edit::SetPrimary(Primary::Child(part)));
    }
    system.apply(&system.entry.clone(), &edits)?;
    placement.reference = Reference::Owned(Kind::System.entry().into());
    placement.expected_uid = Some(uid);
    placement.package_entry = None;
    let source = system.root().write();
    Ok((system.entry, source))
}

/// Provide a simulation-only Host for an independently placed powered Component.
fn stage_scenario_component(
    package: &Path,
    placement: &mut Include,
    source: &Path,
    document: &SourceDocument,
) -> Result<Vec<(PathBuf, Vec<u8>)>, String> {
    let root = crate::resolution::resolve(source)?;
    let plan = crate::resources::Plan::resolve(&root, Environment::DEFAULT_SCENE_STEP_NS);
    if plan.drivers.is_empty() && plan.demand_w.is_empty() {
        return Ok(Vec::new());
    }

    let primary = crate::assembly::Graph::build(&root).primary(&[]).is_ok();
    let (path, text) =
        stage_component_system(package, placement, &document.header().name, None, primary)?;
    if plan.drivers.is_empty() {
        return Ok(vec![(path, text.into_bytes())]);
    }
    let mut system = SourceDocument::parse(&text).map_err(|error| error.to_string())?;
    let host_uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes())
        .map_err(|error| error.to_string())?;
    let host = InstanceId::new("simulation_host").unwrap();
    let computing = ObjectId::new("computer").unwrap();
    let file = "simulation-host.component.xml";
    let host_source = format!(
        r#"<component schema="{}" version="{}" uid="{host_uid}" name="Simulation Host"><computing id="{computing}" profile="phoxal.virtual.v1"/></component>"#,
        crate::source::SCHEMA_VERSION,
        crate::source::INITIAL_VERSION,
    );
    system = system
        .apply(&Edit::AddInclude(Include {
            id: host.clone(),
            reference: Reference::Owned(file.into()),
            expected_uid: Some(host_uid),
            package_entry: None,
            label: None,
            pose: Pose::default(),
            placement: Placement::Free,
            parameters: Default::default(),
        }))
        .map_err(|error| error.to_string())?;
    system = system
        .apply(&Edit::SetSystemHost(Some(SystemHost {
            component: RelativeOccurrencePath::from_instances(&[host]).unwrap(),
            computing,
        })))
        .map_err(|error| error.to_string())?;
    if let Definition::Assembly(component) = document.definition()
        && !component.simulation_mappings.is_empty()
    {
        let mut controller = String::from("<controller>");
        for mapping in &component.simulation_mappings {
            let port = phoxal_tooling::format::xml::escape(&mapping.port.to_string());
            controller.push_str(&format!(
                r#"<export_port port="{port}" target="component.{port}"/>"#
            ));
        }
        controller.push_str("</controller>");
        let text = system
            .syntax()
            .append_child(0, &controller)
            .map_err(|error| error.to_string())?;
        system = SourceDocument::parse(text.source()).map_err(|error| error.to_string())?;
    }
    Ok(vec![
        (path, system.write().into_bytes()),
        (package.join(file), host_source.into_bytes()),
    ])
}

pub(crate) fn package_entry(editor: &Editor, source: &Path) -> Result<Option<PathBuf>, String> {
    let Some(root) = editor.resolved.as_ref() else {
        return Ok(None);
    };
    if root
        .definitions
        .get(source)
        .is_none_or(|definition| source.parent() == Some(definition.package.as_path()))
    {
        return Ok(None);
    }
    let selected = root.occurrences.iter().find(|occurrence| {
        occurrence.source == source && occurrence.path.instances == editor.occurrence
    });
    let occurrence =
        selected.or_else(|| root.occurrences.iter().find(|item| item.source == source));
    occurrence
        .and_then(|item| root.occurrence_package_entry(&item.path.instances))
        .map(Some)
        .ok_or_else(|| format!("Cannot identify the package entry for {}", source.display()))
}

pub(crate) fn return_to_source(editor: &mut Editor) {
    if active(editor) {
        editor.request(Intent::ReturnFromTry);
    }
}

/// Narrow repair affordances for the ordinary first-part journey, using existing edits.
pub(crate) fn correction(ui: &mut bevy_egui::egui::Ui, editor: &mut Editor, message: &str) {
    use crate::ui::{icons::Icon, widgets};
    if message != EMPTY_SYSTEM_HELP
        && !message.starts_with("Add geometry or a Driver")
        && !message.starts_with("Correct this System")
        && !message.starts_with("Correct this Component")
        && !message.starts_with("Correct the physical relationships")
    {
        return;
    }
    let Some(doc) = editor.document() else {
        return;
    };
    if let Definition::Assembly(component) = doc.definition() {
        if component.solids.is_empty() && component.integration.children.is_empty() {
            if doc.kind() == Kind::System {
                if widgets::button::icon_action(
                    ui,
                    Icon::Plus,
                    "Create Component…",
                    widgets::Action::Primary,
                    editor.editable(),
                )
                .clicked()
                {
                    editor.error = None;
                    crate::assembly_ui::create_internal_component(editor);
                }
                if widgets::button::icon_action(
                    ui,
                    Icon::System,
                    "Use existing source",
                    widgets::Action::Ordinary,
                    editor.editable(),
                )
                .clicked()
                {
                    editor.error = None;
                    crate::assembly_ui::use_existing(editor);
                }
                return;
            }
            let button = widgets::button::dropdown_action(
                ui,
                Icon::Plus,
                "Add Solid",
                widgets::Action::Ordinary,
                editor.editable(),
            );
            widgets::submenu::popup(&button, |ui| crate::construction::add_menu(ui, editor));
            if editor.construction.placing.is_some() {
                editor.error = None;
            }
        } else if component.primary.is_none() {
            ui.label(format!(
                "Choose the body used to attach this {}.",
                doc.kind().label()
            ));
            let button = widgets::button::dropdown_action(
                ui,
                Icon::System,
                "Choose primary body",
                widgets::Action::Ordinary,
                editor.editable(),
            );
            widgets::submenu::popup(&button, |ui| {
                for solid in &component.solids {
                    if ui.button(doc.object_name(&solid.id)).clicked() {
                        match editor.apply(&[Edit::SetPrimary(Primary::Body(solid.id.clone()))]) {
                            Ok(()) => editor.error = None,
                            Err(error) => editor.fail(error),
                        }
                        ui.close();
                    }
                }
                for child in &component.integration.children {
                    if editor.graph.as_ref().is_some_and(|g| {
                        g.primary(&crate::assembly::child_scope(&editor.occurrence, &child.id))
                            .is_ok()
                    }) && ui
                        .button(doc.object_name(&ObjectId::new(child.id.as_str()).unwrap()))
                        .clicked()
                    {
                        match editor.apply(&[Edit::SetPrimary(Primary::Child(child.id.clone()))]) {
                            Ok(()) => editor.error = None,
                            Err(error) => editor.fail(error),
                        }
                        ui.close();
                    }
                }
            });
        }
    }
}

pub(crate) fn primary_placement(
    package: &std::path::Path,
    source: &std::path::Path,
    system: &SourceDocument,
    owner: Option<&std::path::Path>,
) -> Result<Include, String> {
    let uid = system
        .header()
        .uid
        .clone()
        .ok_or("The System has no definition UID")?;
    let reference = crate::assembly_ui::local_reference(package, source)?;
    let package_entry = owner
        .map(|path| crate::assembly_ui::local_reference(package, path))
        .transpose()?;
    Ok(Include {
        id: InstanceId::new("subject").unwrap(),
        reference: Reference::External(reference),
        expected_uid: Some(uid),
        package_entry,
        label: Some(system.header().name.clone()),
        pose: Pose::default(),
        placement: Placement::Free,
        parameters: Default::default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_entry_keeps_the_prepared_subject_while_loading_a_scene_participant() {
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/workbench/imported");
        let directory = tempfile::tempdir().unwrap();
        let package = directory.path();
        let part = package.join("component.xml");
        let asset = package.join("assets/cube.glb");
        std::fs::create_dir(package.join("assets")).unwrap();
        std::fs::copy(fixture.join("assets/cube.glb"), &asset).unwrap();
        std::fs::copy(fixture.join("component.xml"), &part).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&part).unwrap());
        let wait_for_assets = |editor: &mut Editor| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while editor.assets.is_loading() {
                editor.poll();
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            assert!(
                editor.assets.errors.is_empty(),
                "{:?}",
                editor.assets.errors
            );
        };
        wait_for_assets(&mut editor);
        let (key, prepared) = editor.assets.ready.first_key_value().unwrap();
        let (key, prepared) = (key.clone(), prepared.clone());

        editor.execute(Intent::OpenSimulationPreview).unwrap();
        assert!(active(&editor));
        assert!(!editor.assets.is_loading());
        assert!(std::sync::Arc::ptr_eq(
            &prepared,
            &editor.assets.ready[&key]
        ));
        editor.execute(Intent::ReturnFromTry).unwrap();
        assert!(!editor.assets.is_loading());
        assert!(std::sync::Arc::ptr_eq(
            &prepared,
            &editor.assets.ready[&key]
        ));
        editor.execute(Intent::ClosePreview).unwrap();

        let template = package.join("scene.xml");
        let marker = std::fs::read_to_string(&part)
            .unwrap()
            .replace(
                "uid://6adzfypdoipezscbhzsowfk6ta",
                "uid://fivcukrkfivcukrkfivcukrkfi",
            )
            .replace("assets/cube.glb", "assets/marker.glb");
        std::fs::write(package.join("marker.component.xml"), marker).unwrap();
        std::fs::copy(&asset, package.join("assets/marker.glb")).unwrap();
        std::fs::write(
            &template,
            r#"<scene schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Bench">
  <include id="marker" ownership="owned" path="marker.component.xml" position="2 0 0"/>
</scene>"#,
        )
        .unwrap();
        begin_in(&mut editor, Some(&template), Preview::Free).unwrap();
        assert!(std::sync::Arc::ptr_eq(
            &prepared,
            &editor.assets.ready[&key]
        ));
        wait_for_assets(&mut editor);
        assert_eq!(editor.assets.ready.len(), 2);
        assert!(std::sync::Arc::ptr_eq(
            &prepared,
            &editor.assets.ready[&key]
        ));

        std::fs::write(&asset, b"changed GLB").unwrap();
        editor.execute(Intent::ReturnFromTry).unwrap();
        assert!(!editor.assets.ready.contains_key(&key));
        assert!(editor.assets.is_loading());
    }

    fn part() -> (tempfile::TempDir, Editor) {
        let dir = tempfile::tempdir().unwrap();
        let uid = |id| DefinitionUid::from_bytes([id; 16]).unwrap();
        std::fs::write(dir.path().join("component.xml"), format!(r#"<component schema="1" uid="{}" name="Review geometry"><solid id="body" geometry="box" size="0.2 0.2 0.2"/><primary body="body"/></component>"#, uid(38))).unwrap();
        let path = dir.path().join("system.xml");
        std::fs::write(&path, format!(r#"<system schema="1" uid="{}" name="Review part"><include id="body" ownership="owned" path="component.xml"/><primary child="body"/></system>"#, uid(37))).unwrap();
        (dir, Editor::testing(DocumentSession::open(path).unwrap()))
    }

    #[test]
    fn restart_uses_latest_unsaved_draft_and_keeps_capture_during_cancellation() {
        use crate::run::{Mode, PlaybackAction};
        use crate::ui_qualification::{click, context};
        use std::time::{Duration, Instant};

        fn until(editor: &mut Editor, condition: impl Fn(&Editor) -> bool) {
            let deadline = Instant::now() + Duration::from_secs(8);
            while !condition(editor) {
                editor.poll();
                assert!(Instant::now() < deadline, "{:?}", editor.run.error);
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        let (_directory, mut editor) = part();
        let origin = editor.active.clone().unwrap();
        let original = std::fs::read(&origin).unwrap();
        editor
            .apply(&[Edit::RenameRoot("First draft".into())])
            .unwrap();
        begin(&mut editor).unwrap();
        let scene = editor.active.clone().unwrap();
        let context = context();
        click(&context, &mut editor, "Play");
        until(&mut editor, |editor| editor.run.state.mode == Mode::Running);
        editor.run.action(PlaybackAction::Pause).unwrap();
        until(&mut editor, |editor| editor.run.state.mode == Mode::Paused);
        let captured = editor.run.state.prepared.clone().unwrap();

        editor.request(Intent::ReturnFromTry);
        editor
            .apply(&[Edit::RenameRoot("Second draft".into())])
            .unwrap();
        editor.view.yaw = 0.6;
        assert!(draft_changed(&editor));
        editor.request(Intent::ReturnToScene);
        assert_eq!(editor.active.as_ref(), Some(&scene));
        assert!(crate::run_ui::source_changed(&editor));
        click(&context, &mut editor, "Restart with changes");
        assert!(editor.run.preparing);
        editor.run.cancel_preparation();
        assert_eq!(editor.run.state.mode, Mode::Paused);
        assert!(Arc::ptr_eq(
            editor.run.state.prepared.as_ref().unwrap(),
            &captured
        ));
        assert!(crate::run_ui::source_changed(&editor));
        click(&context, &mut editor, "Restart with changes");
        until(&mut editor, |editor| {
            editor
                .run
                .state
                .prepared
                .as_ref()
                .is_some_and(|prepared| !Arc::ptr_eq(prepared, &captured))
        });
        assert_eq!(editor.run.state.mode, Mode::Paused);
        assert!(!crate::run_ui::source_changed(&editor));
        let run = editor.run.state.prepared.as_ref().unwrap();
        assert!(
            run.root
                .definitions
                .values()
                .any(|definition| definition.document.header().name == "Second draft")
        );
        editor.request(Intent::ReturnFromTry);
        assert_eq!(editor.view.yaw, 0.6);
        assert!(editor.source_dirty());
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        assert_eq!(editor.document().unwrap().header().name, "First draft");
        assert_eq!(std::fs::read(&origin).unwrap(), original);
    }

    #[test]
    fn a_removed_preview_occurrence_leaves_the_paused_capture_available_for_retry() {
        let (_directory, mut editor) = part();
        editor
            .apply(&[Edit::RenameRoot("Edited bench".into())])
            .unwrap();
        editor.enter(&InstanceId::new("body").unwrap()).unwrap();
        begin(&mut editor).unwrap();
        let preview = editor.active.clone().unwrap();
        let capture =
            crate::run::Prepared::capture(&preview, &std::sync::atomic::AtomicBool::new(false))
                .unwrap();
        editor.run.state.prepared = Some(capture.clone());
        editor.run.state.mode = crate::run::Mode::Paused;
        editor.request(Intent::ReturnFromTry);
        assert!(editor.back());
        editor
            .apply(&[
                Edit::ClearPrimary,
                Edit::Remove(ObjectId::new("body").unwrap()),
            ])
            .unwrap();
        editor.request(Intent::ReturnToScene);
        assert_eq!(editor.active.as_ref(), Some(&preview));
        assert!(crate::run_ui::source_changed(&editor));
        let error = refresh_draft(&mut editor).unwrap_err();
        assert!(
            error.contains("original occurrence was removed or replaced"),
            "{error}"
        );
        assert!(Arc::ptr_eq(
            editor.run.state.prepared.as_ref().unwrap(),
            &capture
        ));
        editor.request(Intent::ReturnFromTry);
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        editor.request(Intent::ReturnToScene);
        refresh_draft(&mut editor).unwrap();
        assert_eq!(editor.run.state.mode, crate::run::Mode::Paused);
        assert!(!crate::run_ui::source_changed(&editor));
    }

    #[test]
    fn free_setup_preserves_a_scene_as_read_only_sources_and_chooses_a_distinct_subject() {
        let (_directory, mut editor) = part();
        let system = editor.active.clone().unwrap();
        let scene = system.with_file_name("scene.xml");
        let scene_uid = DefinitionUid::from_bytes([41; 16]).unwrap();
        let component_uid = DefinitionUid::from_bytes([38; 16]).unwrap();
        let original = format!(
            r#"<scene schema="1" uid="{scene_uid}" name="Rough test floor">
  <physical_material id="rough" name="Rough floor" friction="1.2"/>
  <environment ground="true" gravity="0 0 -3" physical_material="rough"/>
  <include id="subject" ownership="owned" path="component.xml" uid="{component_uid}" position="1 0 0.1"/>
</scene>"#
        );
        std::fs::write(&scene, &original).unwrap();
        editor
            .execute(Intent::FreeSimulation(Some(scene.clone())))
            .unwrap();
        let setup = editor.try_system.as_ref().unwrap();
        assert_eq!(setup.subject.as_str(), "subject_1");
        assert_eq!(setup.environment.as_deref(), Some("Rough test floor"));
        assert_eq!(editor.selected().unwrap().as_str(), "subject_1");
        let resolved = editor.resolved.as_ref().unwrap();
        resolved.require_valid().unwrap();
        assert_eq!(
            resolved.world.as_ref().unwrap().environment.gravity,
            [0., 0., -3.]
        );
        assert_eq!(resolved.root().materials().len(), 1);
        assert!(
            resolved
                .occurrences
                .iter()
                .filter(|item| item.path.instances.len() == 1)
                .all(|item| !item.source_editable)
        );
        assert_eq!(resolved.root().definition().children().len(), 2);
        assert!(
            resolved
                .root()
                .definition()
                .children()
                .iter()
                .all(|item| matches!(item.reference, Reference::External(_)))
        );
        assert_eq!(std::fs::read_to_string(scene).unwrap(), original);
    }

    #[test]
    fn open_confirmation_names_the_destination_and_keeps_preview_until_confirmed() {
        use crate::ui_qualification::{click, context, frame_size};

        let (_directory, mut editor) = part();
        let origin = editor.active.clone().unwrap();
        editor.execute(Intent::OpenSimulationPreview).unwrap();
        let preview = editor.active.clone().unwrap();
        editor.request(Intent::Open(origin.clone()));
        let ctx = context();
        let size = bevy_egui::egui::vec2(1280., 800.);
        frame_size(&ctx, &mut editor, vec![], size);
        let labels = frame_size(&ctx, &mut editor, vec![], size);
        assert!(labels.contains_key("system.xml"));
        assert!(labels.contains_key("Open and close preview"));
        click(&ctx, &mut editor, "Keep preview");
        assert_eq!(editor.active.as_ref(), Some(&preview));
        assert!(editor.pending.is_none() && preview.exists());

        editor.request(Intent::Open(origin.clone()));
        click(&ctx, &mut editor, "Open and close preview");
        assert_eq!(editor.active.as_ref(), Some(&origin));
        assert!(!preview.exists());
    }
    #[test]
    fn returning_to_source_keeps_applied_setup_and_prevents_accidental_replacement() {
        let (_dir, mut editor) = part();
        let origin = editor.active.clone().unwrap();
        let original = std::fs::read(&origin).unwrap();
        let name = editor.document().unwrap().header().name.clone();
        editor.execute(Intent::OpenSimulationPreview).unwrap();
        assert!(active(&editor));
        assert_eq!(editor.document().unwrap().header().name, name);
        let preview = editor.active.clone().unwrap();
        crate::scene_ui::place_on_ground(&mut editor).unwrap();
        assert!(editor.source_dirty());
        assert!(editor.title().contains("Simulation preview"));
        assert!(!editor.title().contains(preview.to_str().unwrap()));
        editor.request(Intent::ReturnFromTry);
        assert!(
            editor.pending.is_none(),
            "Returning keeps the preview directly"
        );
        assert_eq!(editor.active.as_ref(), Some(&origin));
        assert!(editor.has_preview_return());
        assert!(!available(&editor));
        editor.request(Intent::ReturnToScene);
        assert!(active(&editor));
        assert_eq!(editor.active.as_ref(), Some(&preview));
        assert_eq!(
            editor.document().unwrap().definition().children()[0]
                .pose
                .position[2],
            0.1
        );

        editor.request(Intent::Open(origin.clone()));
        assert!(matches!(editor.pending, Some(Intent::Open(_))));
        crate::workbench::cancel_native_dialog(&mut editor, "unsaved-root");
        editor.request(Intent::Close);
        assert!(matches!(editor.pending, Some(Intent::Close)));
        crate::workbench::cancel_native_dialog(&mut editor, "unsaved-root");
        assert!(active(&editor) && preview.exists());
        editor.request(Intent::ClosePreview);
        editor.continue_pending(false).unwrap();
        assert_eq!(editor.active.as_ref(), Some(&origin));
        assert!(!preview.exists());
        assert!(!editor.has_preview_return());
        assert!(available(&editor));
        assert_eq!(std::fs::read(&origin).unwrap(), original);
    }

    #[test]
    fn closing_a_retained_preview_keeps_authored_edits_and_recovery() {
        let (_dir, mut editor) = part();
        let origin = editor.active.clone().unwrap();
        let original = std::fs::read(&origin).unwrap();
        editor.execute(Intent::OpenSimulationPreview).unwrap();
        let preview = editor.active.clone().unwrap();
        editor.request(Intent::ReturnFromTry);
        editor
            .apply(&[Edit::RenameRoot("Uncommitted System name".into())])
            .unwrap();
        let edited = editor.document().unwrap().digest();
        assert!(crate::state::Recovery::load(&origin).unwrap().is_some());
        editor.request(Intent::ClosePreview);
        editor.continue_pending(false).unwrap();
        assert!(!preview.exists());
        assert!(editor.source_dirty());
        assert!(crate::state::Recovery::load(&origin).unwrap().is_some());
        assert_eq!(editor.document().unwrap().digest(), edited);
        assert_eq!(std::fs::read(&origin).unwrap(), original);
        crate::state::Recovery::discard(&origin).unwrap();
    }

    #[test]
    fn temporary_scene_keeps_origin_placement_source_and_ordinary_capture_ownership() {
        let (_dir, mut editor) = part();
        let origin = editor.active.clone().unwrap();
        let bytes = std::fs::read(&origin).unwrap();
        editor.execute(Intent::OpenSimulationPreview).unwrap();
        assert!(active(&editor));
        assert_eq!(
            crate::workbench::dashboard::layout_owner(&editor, false),
            format!("quick/{}", origin.display())
        );
        assert!(
            editor
                .preferences
                .recents
                .iter()
                .all(|p| !p.starts_with(editor.try_system.as_ref().unwrap().directory.path()))
        );
        let entry = editor.session.as_ref().unwrap().entry.clone();
        let prepared =
            crate::run::Prepared::capture(&entry, &std::sync::atomic::AtomicBool::new(false))
                .unwrap();
        assert_eq!(prepared.graph.bodies.len(), 1);
        assert!(prepared.powered.hosts.is_empty());
        let mut simulation = crate::run::Simulation::new(
            prepared,
            phoxal::model::identity::RunGeneration::new(1).unwrap(),
        )
        .unwrap();
        simulation.step().unwrap();
        let Definition::Scene(scene) = editor.document().unwrap().definition().clone() else {
            panic!()
        };
        assert!(scene.environment.ground);
        assert_eq!(scene.occurrences[0].pose, Pose::default());
        assert_eq!(scene.occurrences[0].placement, Placement::Free);
        crate::scene_ui::place_on_ground(&mut editor).unwrap();
        assert_eq!(
            editor.document().unwrap().definition().children()[0]
                .pose
                .position[2],
            0.1
        );
        assert_eq!(std::fs::read(&origin).unwrap(), bytes);
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(
            editor.document().unwrap().definition().children()[0].pose,
            Pose::default()
        );
        editor.execute(Intent::OpenSource(origin.clone())).unwrap();
        assert!(!active(&editor));
        editor.execute(Intent::ReturnToScene).unwrap();
        assert!(active(&editor));
        assert_eq!(editor.active.as_ref(), Some(&entry));
        editor.execute(Intent::Close).unwrap();
        assert!(!entry.exists());
        assert_eq!(std::fs::read(&origin).unwrap(), bytes);
    }
    #[test]
    fn saving_temporary_scene_copies_only_its_owned_closure_and_keeps_the_subject_linked() {
        use crate::ui_qualification::{click, context, focus_text_input, frame};
        use bevy_egui::egui;
        let (_dir, mut editor) = part();
        let origin = editor.active.clone().unwrap();
        let original = std::fs::read(&origin).unwrap();
        editor.execute(Intent::OpenSimulationPreview).unwrap();
        let preview_uid = editor.document().unwrap().header().uid.clone();
        crate::scene_ui::place_on_ground(&mut editor).unwrap();
        assert!(editor.source_dirty());
        let ctx = context();
        editor.save_work().unwrap();
        let replace = |editor: &mut Editor, current: &str, value: &str| {
            focus_text_input(&ctx, editor, current);
            frame(
                &ctx,
                editor,
                vec![egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                }],
            );
            frame(&ctx, editor, vec![egui::Event::Text(value.into())]);
        };
        replace(&mut editor, "Review part Scenario", "Light Pulse");
        assert!(frame(&ctx, &mut editor, vec![]).contains_key("light-pulse"));
        replace(&mut editor, "light-pulse", "lab trial");
        replace(&mut editor, "Light Pulse", "Light Pulse Test");
        assert!(frame(&ctx, &mut editor, vec![]).contains_key("lab trial"));
        click(&ctx, &mut editor, "Review destination");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        let review = loop {
            let labels = frame(&ctx, &mut editor, vec![]);
            if labels.contains_key("Save Scenario") {
                break labels;
            }
            editor.poll();
            assert!(
                std::time::Instant::now() < deadline,
                "copy review did not finish"
            );
        };
        assert!(review.contains_key(
            "Creates a local copy of the System and saves its initial placement in this Scenario."
        ));
        assert!(review.contains_key("The environment is saved as a separate Scene."));
        click(&ctx, &mut editor, "Save Scenario");
        while !editor.reuse.saved_scenario {
            editor.poll();
            assert!(
                std::time::Instant::now() < deadline,
                "saving the Scenario did not finish"
            );
        }
        let saved = editor.active.as_ref().unwrap().clone();
        assert!(!active(&editor));
        assert!(editor.try_system.is_none());
        assert!(!editor.can_return_from_scenario());
        let document = editor.document().unwrap();
        assert_eq!(document.kind(), Kind::Scenario);
        assert_eq!(document.header().name, "Light Pulse Test");
        assert_ne!(document.header().uid, preview_uid);
        assert_eq!(saved.parent().unwrap().file_name().unwrap(), "lab trial");
        assert!(frame(&ctx, &mut editor, vec![]).contains_key("Scenario saved"));
        let root = editor.resolved.as_ref().unwrap();
        assert!(root.diagnostics.is_empty());
        let scene_path = saved.with_file_name("world.scene.xml");
        assert_eq!(root.world.as_ref().unwrap().environment_source, scene_path);
        assert_eq!(root.definitions[&scene_path].document.kind(), Kind::Scene);
        assert_eq!(root.occurrences[1].pose.position[2], 0.1);
        assert_ne!(
            root.definitions[&scene_path].document.header().uid,
            preview_uid
        );
        assert_eq!(
            root.occurrences[1].source,
            saved.with_file_name("system.xml")
        );
        assert_eq!(std::fs::read(&origin).unwrap(), original);
        assert!(saved.exists());
        click(&ctx, &mut editor, "Change Scene");
        click(&ctx, &mut editor, "Open Scene");
        assert_eq!(editor.active.as_ref(), Some(&scene_path));
        editor.request(Intent::Open(saved.clone()));
        assert_eq!(editor.active.as_ref(), Some(&saved));
    }

    #[test]
    fn saving_project_preview_registers_scenario_and_keeps_its_exact_system() {
        use crate::ui_qualification::{click, context, frame};
        use phoxal_tooling::project::Project;
        use std::{
            fs,
            time::{Duration, Instant},
        };

        let (_directory, editor) = part();
        let system = editor.active.clone().unwrap();
        let parent = system.parent().unwrap();
        let original = fs::read(&system).unwrap();
        let uid = editor.document().unwrap().header().uid.clone();
        drop(editor);
        let manifest = parent.join("project.xml");
        let identity = DefinitionUid::from_bytes([209; 16]).unwrap();
        fs::write(
            &manifest,
            format!(
                r#"<project schema="1" uid="{identity}" name="Preview Project" entry="system.xml">
  <definition path="system.xml"/>
</project>"#,
            ),
        )
        .unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&system).unwrap());
        editor.execute(Intent::OpenSimulationPreview).unwrap();
        crate::scene_ui::place_on_ground(&mut editor).unwrap();
        let mut subject = editor.document().unwrap().definition().children()[0].clone();
        subject.placement = Placement::Fixed(Anchor {
            endpoint: AnchorTarget::Primary,
            pose: Pose::default(),
        });
        let mut environment = editor
            .document()
            .unwrap()
            .definition()
            .world()
            .unwrap()
            .environment
            .clone();
        environment.gravity = [0., 0., -4.];
        editor
            .apply(&[
                Edit::ReplaceInclude(subject.clone()),
                Edit::SetEnvironment(environment.clone()),
            ])
            .unwrap();
        let temporary = editor.active.clone().unwrap();
        let preview_folder = temporary.parent().unwrap();
        let independent = tempfile::tempdir().unwrap();
        let other = independent.path().canonicalize().unwrap();
        let other_system = other.join("system.xml");
        let other_id = DefinitionUid::from_bytes([210; 16]).unwrap();
        let other_project = DefinitionUid::from_bytes([211; 16]).unwrap();
        fs::write(
            &other_system,
            format!(r#"<system schema="1" uid="{other_id}"/>"#),
        )
        .unwrap();
        fs::write(
            other.join("project.xml"),
            format!(r#"<project schema="1" uid="{other_project}" name="Independent" entry="system.xml"><definition path="system.xml"/></project>"#),
        ).unwrap();
        let mut external = primary_placement(
            preview_folder,
            &other_system,
            &crate::resolution::read_source(&other_system).unwrap(),
            None,
        )
        .unwrap();
        external.id = InstanceId::new("observer").unwrap();
        external.pose.position = [2., 0., 0.];
        editor.apply(&[Edit::AddInclude(external.clone())]).unwrap();

        let second_id = DefinitionUid::from_bytes([212; 16]).unwrap();
        fs::write(
            preview_folder.join("second.xml"),
            format!(r#"<system schema="1" uid="{second_id}"/>"#),
        )
        .unwrap();
        let second = InstanceId::new("second").unwrap();
        editor
            .apply(&[Edit::AddInclude(Include {
                id: second.clone(),
                reference: Reference::Owned("second.xml".into()),
                expected_uid: Some(second_id),
                ..external.clone()
            })])
            .unwrap();
        let project = Project::open(parent).unwrap();
        let actual = editor
            .session
            .as_mut()
            .unwrap()
            .plan_project_scenario_from_scene(
                &project,
                "extra-owned-system",
                DefinitionUid::from_bytes([213; 16]).unwrap(),
                DefinitionUid::from_bytes([214; 16]).unwrap(),
                "Extra owned System".into(),
                subject.id.clone(),
            );
        let rejection = actual.err().expect("a second owned System is invalid");
        assert!(
            rejection.contains("Place additional Systems as external references"),
            "{rejection}"
        );
        assert!(!parent.join("scenarios").exists());
        editor
            .apply(&[Edit::Remove(ObjectId::new(second.as_str()).unwrap())])
            .unwrap();
        assert!(editor.source_dirty());
        assert!(
            fs::read_to_string(&temporary)
                .unwrap()
                .contains("position=\"0 0 0\"")
        );

        let lease = editor
            .try_system
            .as_ref()
            .unwrap()
            .origin_owner
            .clone()
            .unwrap();
        let stale = editor
            .session
            .as_mut()
            .unwrap()
            .plan_project_scenario_from_scene(
                &project,
                "changed-input",
                DefinitionUid::from_bytes([215; 16]).unwrap(),
                DefinitionUid::from_bytes([216; 16]).unwrap(),
                "Changed input".into(),
                subject.id.clone(),
            )
            .unwrap();
        let original_observer = fs::read(&other_system).unwrap();
        fs::write(
            &other_system,
            [original_observer.as_slice(), b"\n"].concat(),
        )
        .unwrap();
        let failure = stale.publish_project_scenario(&lease).err().unwrap();
        assert!(failure.contains("changed after copy preview"), "{failure}");
        assert!(!parent.join("scenarios/changed-input").exists());
        fs::write(&other_system, original_observer).unwrap();

        let ctx = context();
        crate::reuse_ui::save_scenario(&mut editor);
        let labels = frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("Project Scenarios"));
        assert!(labels.contains_key("The Scenario uses this Project’s System."));
        assert!(!labels.contains_key("Choose parent folder…"));
        let destination = "scenarios/review-part-scenario/scenario.xml";
        assert!(labels.contains_key(destination));
        click(&ctx, &mut editor, "Review destination");
        let deadline = Instant::now() + Duration::from_secs(12);
        let review = loop {
            let labels = frame(&ctx, &mut editor, vec![]);
            if labels.contains_key("Save Scenario") {
                break labels;
            }
            editor.poll();
            assert!(
                Instant::now() < deadline,
                "Project Scenario review did not finish"
            );
        };
        assert!(review.contains_key(
            "Uses the existing Project System and saves its initial placement in this Scenario."
        ));
        assert!(review.contains_key("The environment is saved as a separate Scene."));
        assert!(review.contains_key(destination));
        click(&ctx, &mut editor, "Save Scenario");
        while !editor.reuse.saved_scenario {
            editor.poll();
            assert!(
                Instant::now() < deadline,
                "Project Scenario save did not finish"
            );
        }
        let saved = parent.join(destination);
        assert_eq!(editor.active.as_deref(), Some(saved.as_path()));
        assert!(!temporary.exists());
        assert!(!saved.with_file_name("system.xml").exists());
        assert!(!saved.with_file_name("project.xml").exists());
        assert_eq!(fs::read(&system).unwrap(), original);
        let project = Project::open(parent).unwrap();
        assert_eq!(project.entry, system);
        assert_eq!(project.require_system().unwrap(), system);
        assert!(project.definitions.contains(&saved));

        let resolved = editor.resolved.as_ref().unwrap();
        resolved.require_valid().unwrap();
        assert_eq!(resolved.world.as_ref().unwrap().environment, environment);
        let placed = resolved
            .occurrences
            .iter()
            .find(|occurrence| {
                occurrence.path.instances.as_slice() == std::slice::from_ref(&subject.id)
            })
            .unwrap();
        assert_eq!(placed.source, system);
        assert_eq!(Some(&placed.definition), uid.as_ref());
        assert_eq!(placed.pose.position, [0., 0., 0.1]);
        assert_eq!(placed.pose, subject.pose);
        assert_eq!(placed.placement, subject.placement);
        let scene =
            crate::resolution::read_source(&saved.with_file_name("world.scene.xml")).unwrap();
        let participants = scene.definition().children();
        assert_eq!(participants.len(), 1);
        assert_eq!(participants[0].id, external.id);
        assert!(matches!(participants[0].reference, Reference::External(_)));
        let observer = resolved
            .occurrences
            .iter()
            .find(|occurrence| {
                occurrence.path.instances.as_slice() == std::slice::from_ref(&external.id)
            })
            .unwrap();
        assert_eq!(observer.source, other_system);
        assert_eq!(observer.definition, other_id);
        assert_eq!(observer.pose, external.pose);
    }

    #[test]
    fn nested_preview_preserves_shared_assets_and_returns_to_the_original_occurrence() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let nested = root.join("parts");
        std::fs::create_dir(&nested).unwrap();
        let part = nested.join("component.xml");
        let system = root.join("system.xml");
        let entry = root.join("scene.xml");
        let uid = |n| DefinitionUid::from_bytes([n; 16]).unwrap();
        let mesh = crate::test_data::path("library/components/robots/ur5e/assets/base.glb");
        std::fs::copy(mesh, root.join("base.glb")).unwrap();
        std::fs::write(
            &part,
            format!(
                r#"<component schema="1" uid="{}" name="Shared geometry"><solid id="body" geometry="glb" asset="../base.glb" collider="convex"/><primary body="body"/></component>"#,
                uid(39)
            ),
        )
        .unwrap();
        std::fs::write(
            &system,
            format!(
                r#"<system schema="1" uid="{}" name="Owner"><include id="nested" ownership="owned" path="parts/component.xml"/></system>"#,
                uid(40)
            ),
        )
        .unwrap();
        std::fs::write(
            &entry,
            format!(
                r#"<scene schema="1" uid="{}" name="Original Scene"><include id="assembly" ownership="owned" path="system.xml"/></scene>"#,
                uid(42)
            ),
        )
        .unwrap();
        let assembly = InstanceId::new("assembly").unwrap();
        let child = InstanceId::new("nested").unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&entry).unwrap());
        editor.enter(&assembly).unwrap();
        editor.enter(&child).unwrap();
        editor.execute(Intent::OpenSimulationPreview).unwrap();
        let preview = editor.session.as_ref().unwrap().entry.clone();
        let document = editor.document().unwrap();
        let subject = &document.definition().children()[0];
        assert!(matches!(subject.reference, Reference::External(_)));
        assert_eq!(subject.expected_uid.as_ref(), Some(&uid(39)));
        assert!(subject.package_entry.is_some());
        let prepared =
            crate::run::Prepared::capture(&preview, &std::sync::atomic::AtomicBool::new(false))
                .unwrap();
        assert_eq!(prepared.graph.bodies.len(), 1);
        assert_eq!(prepared.assets.len(), 1);
        editor.run.state.prepared = Some(prepared);
        editor.run.state.mode = crate::run::Mode::Paused;
        editor.execute(Intent::ReturnFromTry).unwrap();
        assert_eq!(editor.session.as_ref().unwrap().entry, entry);
        assert_eq!(editor.active.as_ref(), Some(&part));
        assert_eq!(editor.occurrence, [assembly, child]);
        assert!(!available(&editor));
        editor.run.state.mode = crate::run::Mode::Stopped;
        assert!(!available(&editor));
        editor.run.state.mode = crate::run::Mode::Paused;
        assert!(editor.back());
        assert_eq!(editor.active.as_ref(), Some(&system));
        assert!(editor.back());
        assert_eq!(editor.active.as_ref(), Some(&entry));
        assert!(editor.has_preview_return());
        assert!(!crate::viewport::runtime(&editor));
        editor.execute(Intent::ReturnToScene).unwrap();
        assert!(active(&editor));
        assert!(crate::viewport::runtime(&editor));

        let session = editor.session.as_mut().unwrap();
        let saved = session
            .plan_extract(&preview, &root.join("saved"), uid(41))
            .unwrap()
            .commit(session)
            .unwrap();
        editor.execute(Intent::Open(saved.clone())).unwrap();
        assert!(!preview.exists());
        crate::run::Prepared::capture(&saved, &std::sync::atomic::AtomicBool::new(false)).unwrap();
    }

    #[test]
    fn empty_system_does_not_replace_the_current_document() {
        let (_dir, mut editor) = part();
        let id = ObjectId::new("body").unwrap();
        editor
            .apply(&[Edit::ClearPrimary, Edit::Remove(id)])
            .unwrap();
        editor.save().unwrap();
        let origin = editor.active.clone();
        assert!(
            editor
                .execute(Intent::OpenSimulationPreview)
                .unwrap_err()
                .contains("Create or add a Component")
        );
        assert_eq!(editor.active, origin);
        assert!(editor.try_system.is_none());
    }

    #[test]
    fn component_sensor_uses_simulation_supply_in_try_without_a_host() {
        use crate::resources::Consumer;
        use crate::run::{Prepared, Simulation};
        use phoxal::{model::identity::RunGeneration, physical::Validity};
        use std::{fs, sync::atomic::AtomicBool};

        let source = crate::test_data::path("library/components/sensing/vl53l1x/component.xml")
            .canonicalize()
            .unwrap();
        let original = fs::read(&source).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&source).unwrap());
        begin(&mut editor).unwrap();

        let subject = InstanceId::new("subject").unwrap();
        let scope = vec![subject.clone(), InstanceId::new("component").unwrap()];
        let prepared =
            Prepared::capture(editor.active.as_ref().unwrap(), &AtomicBool::new(false)).unwrap();
        assert!(prepared.powered.hosts.is_empty());
        assert!(
            prepared
                .powered
                .plan
                .has_external_power(&Consumer::Physical(scope.clone()))
        );
        let mut simulation = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
        for _ in 0..30 {
            simulation.step().unwrap();
        }
        let sensor = crate::assembly::Address {
            scope: scope.clone(),
            object: ObjectId::new("range").unwrap(),
        };
        assert_eq!(
            simulation.observation().powered.perception[&sensor].validity,
            Validity::Fresh
        );

        let destination = tempfile::tempdir().unwrap();
        let session = editor.session.as_mut().unwrap();
        let saved = session
            .plan_scenario_from_scene(
                &destination.path().join("saved-preview"),
                DefinitionUid::from_bytes([53; 16]).unwrap(),
                DefinitionUid::from_bytes([54; 16]).unwrap(),
                "Sensor test".into(),
                subject,
            )
            .unwrap()
            .commit(session)
            .unwrap();
        let saved = crate::resolution::resolve(saved).unwrap();
        saved.require_valid().unwrap();
        assert!(saved.occurrences.iter().any(|occurrence| {
            occurrence.path.instances == scope && occurrence.source == source
        }));
        assert!(!saved.definitions[&source].editable);
        assert_eq!(fs::read(&source).unwrap(), original);
    }

    #[test]
    #[ignore = "requires a provisioned managed build and runtime environment"]
    fn component_driver_runs_in_an_owned_try_system_without_a_solid() {
        use crate::run::{Prepared, Simulation};
        use phoxal::model::identity::RunGeneration;
        use std::{fs, sync::atomic::AtomicBool};

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        let source = format!(
            r#"<component schema="1" uid="{}" name="Logic board">
  <battery id="cell" capacity_j="100" max_w="10" voltage="5"/>
  <computing id="cpu" profile="phoxal.virtual.v1"/>
  <driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="131072" fuel_per_callback="1000000"/>
</component>"#,
            DefinitionUid::from_bytes([52; 16]).unwrap()
        );
        fs::write(&path, &source).unwrap();
        let driver = directory.path().join("driver");
        fs::create_dir_all(driver.join("src")).unwrap();
        let sdk = crate::bindings::sdk_directory().unwrap();
        fs::write(
            driver.join("Cargo.toml"),
            format!(
                r#"[package]
name = "try-logical-driver"
version = "0.0.0"
edition = "2024"
publish = false

[dependencies]
phoxal = {{ path = "{}", default-features = false }}
"#,
                sdk.display()
            ),
        )
        .unwrap();

        fs::write(
            driver.join("src/lib.rs"),
            r#"#![no_std]
use phoxal::{api::{Error, Seconds}, driver::{Context, Driver, Level}};
#[derive(Default)]
struct Controller;
#[phoxal::api]
impl Controller {
    #[query(range = (0.0, 1.0))]
    pub fn uptime(&self) -> Result<Seconds, Error> { Ok(Seconds(1.0)) }
}
#[phoxal::driver]
impl Driver for Controller {
    fn tick(&mut self, ctx: &mut Context<'_>) -> Result<(), Error> {
        ctx.log(Level::Info, "logical controller tick")
    }
}
"#,
        )
        .unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&path).unwrap());
        begin(&mut editor).unwrap();
        assert!(empty_world(&editor));
        let ctx = crate::ui_qualification::context();
        let labels = crate::ui_qualification::frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("No physical geometry"));
        assert!(!labels.contains_key("Edit placement…"));
        assert!(!labels.contains_key("Transform objects"));
        let prepared =
            Prepared::capture(editor.active.as_ref().unwrap(), &AtomicBool::new(false)).unwrap();
        assert!(prepared.graph.bodies.is_empty());
        assert_eq!(prepared.powered.hosts.len(), 1);
        let host = prepared.powered.hosts.keys().next().unwrap();
        assert_eq!(host.to_string(), "subject/component/cpu");
        assert_eq!(
            prepared
                .root
                .occurrences
                .iter()
                .find(|item| item.path.instances == host.scope)
                .unwrap()
                .source,
            path.canonicalize().unwrap()
        );
        let mut run = Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
        for _ in 0..10 {
            run.step().unwrap();
        }
        let observation = run.observation();
        assert!(observation.poses.is_empty());
        assert!(observation.powered.host_faults.is_empty());
        assert!(
            observation
                .powered
                .logs
                .iter()
                .any(|log| log.message == "logical controller tick")
        );
        let session = editor.session.as_mut().unwrap();
        let saved = session
            .plan_scenario_from_scene(
                &directory.path().join("saved-preview"),
                DefinitionUid::from_bytes([50; 16]).unwrap(),
                DefinitionUid::from_bytes([51; 16]).unwrap(),
                "Logic test".into(),
                InstanceId::new("subject").unwrap(),
            )
            .unwrap()
            .commit(session)
            .unwrap();
        let preview = editor.active.clone().unwrap();
        editor.execute(Intent::Open(saved.clone())).unwrap();
        assert!(!preview.exists());
        let root = crate::resolution::resolve(&saved).unwrap();
        root.require_valid().unwrap();
        let subject = [InstanceId::new("subject").unwrap()];
        assert_eq!(
            root.system_host(&subject).unwrap().to_string(),
            "subject/component/cpu"
        );
        assert_eq!(fs::read_to_string(path).unwrap(), source);
    }

    #[test]
    fn try_preserves_resource_and_assembly_validation() {
        let (directory, editor) = part();
        let path = editor.active.clone().unwrap();
        drop(editor);
        let source = std::fs::read_to_string(&path).unwrap();
        let disconnected = source.replace(
            "</system>",
            r#"<include id="another" ownership="owned" path="component.xml" position="1 0 0"/></system>"#,
        );
        std::fs::write(&path, disconnected).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&path).unwrap());
        assert!(
            begin(&mut editor)
                .unwrap_err()
                .contains("disconnected physical groups")
        );
        drop(editor);

        let logical = directory.path().join("logic.xml");
        let driver = directory.path().join("driver");
        std::fs::create_dir_all(&driver).unwrap();
        std::fs::write(
            driver.join("Cargo.toml"),
            "[package]\nname = \"missing-host\"\nversion = \"0.0.0\"\n",
        )
        .unwrap();
        std::fs::write(&logical, format!(r#"<component schema="1" uid="{}" name="Missing Host">
  <driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="131072" fuel_per_callback="1000000"/>
</component>"#, DefinitionUid::from_bytes([51; 16]).unwrap())).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&logical).unwrap());
        let origin = editor.active.clone();
        let error = begin(&mut editor).unwrap_err();
        assert!(
            error.contains("no compatible Computing capability"),
            "{error}"
        );
        assert_eq!(editor.active, origin);
    }
}
