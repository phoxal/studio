//! Create an ordinary, editable setup from a reusable design or scene.
//! A detached run uses the same placement rules with a caller-owned directory.
pub(crate) mod starter;

use crate::{app::Editor, documents::DocumentSession, source::*};
use phoxal::model::identity::{DefinitionUid, InstanceId, ObjectId};
use std::path::{Path, PathBuf};

const CAMERA_TARGET: &str = "camera_target";
pub(crate) const EMPTY_SYSTEM_HELP: &str = "Add a component before placing this robot in a room.";

pub(crate) fn placement_blocker(editor: &Editor) -> Option<&'static str> {
    if editor.edit_in_progress_except_occurrence_inspection() || editor.recovery.is_some() {
        Some("Finish the current edit or recovery first.")
    } else if editor
        .graph
        .as_ref()
        .is_some_and(|graph| graph.assembly_disconnected(&editor.occurrence))
    {
        Some("Connect the loose parts before placing the robot.")
    } else {
        None
    }
}

#[derive(Clone)]
pub(crate) struct Origin {
    source: PathBuf,
    owner: Option<PathBuf>,
    name: String,
    uid: DefinitionUid,
    draft: Option<Box<DocumentSession>>,
}

impl Origin {
    pub(crate) fn saved(path: &Path, document: &SourceDocument) -> Result<Self, String> {
        Ok(Self {
            source: path.into(),
            owner: None,
            name: document.header().name.clone(),
            uid: document
                .header()
                .uid
                .clone()
                .ok_or("The definition needs an identity.")?,
            draft: None,
        })
    }

    pub(crate) fn copies_draft(&self) -> bool {
        self.draft.is_some()
    }

    pub(crate) fn selected(editor: &Editor) -> Result<Self, String> {
        if let Some(reason) = placement_blocker(editor) {
            return Err(reason.into());
        }
        let source = editor.active.as_ref().ok_or("Open a design first.")?;
        let document = editor.document().ok_or("Open a design first.")?;
        if !document.kind().is_assembly() && document.kind() != Kind::Scene {
            return Err("Choose a robot, component or environment.".into());
        }
        let mut origin = Self::saved(source, &document)?;
        let local = editor.untitled() || editor.source_dirty();
        if local {
            if document.kind() == Kind::Scene {
                return Err("Save the environment before linking it to another setup.".into());
            }
            origin.draft = editor.session.clone().map(Box::new);
        } else {
            origin.owner = package_entry(editor, source)?;
        }
        Ok(origin)
    }
}

/// A saved design stays linked. A draft belongs to this new setup from the outset.
/// The originating document can then be edited, closed or discarded independently.
pub(crate) fn create(directory: &Path, origin: Option<Origin>) -> Result<DocumentSession, String> {
    let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes())
        .map_err(|error| error.to_string())?;
    let name = origin
        .as_ref()
        .map_or_else(|| "Empty room".to_owned(), |d| format!("{} setup", d.name));
    let mut origin = origin;
    let snapshot = if let Some(origin) = origin.as_mut()
        && let Some(mut draft) = origin.draft.take()
    {
        Some(draft.stage_setup_design(&origin.source, directory)?)
    } else {
        std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
        None
    };
    let mut session = DocumentSession::create(directory, Kind::Scenario, uid, &name)?;
    let Some(origin) = origin else {
        crate::project_seed::save(&mut session, Kind::Scenario, &name)?;
        return DocumentSession::open_independent(&session.entry);
    };
    let owned = snapshot.is_some();
    let source = snapshot.unwrap_or(origin.source);
    let document = crate::resolution::read_source(&source)?;
    if document.header().uid.as_ref() != Some(&origin.uid) {
        return Err("The selected design changed. Reopen it before placing it.".into());
    }
    if document.kind() == Kind::Scene {
        let template = SourceLink {
            reference: SceneReference::Local(crate::assembly_ui::local_reference(
                &session.package,
                &source,
            )?),
            uid: origin.uid,
            step_ns: None,
        };
        session.apply(&session.entry.clone(), &[Edit::SetTemplate(template)])?;
        crate::project_seed::save_room(&mut session, None, Vec::new())?;
        return DocumentSession::open_independent(&session.entry);
    }
    let mut placement = primary_placement(
        &session.package,
        &source,
        &document,
        origin.owner.as_deref(),
    )?;
    if owned {
        placement.reference = Reference::Owned(document.kind().entry().into());
    }
    let files = if document.kind() == Kind::Component {
        stage_scenario_component(&session.package, &mut placement, &source, &document)?
    } else {
        Vec::new()
    };
    session.apply(
        &session.entry.clone(),
        &[Edit::AddInclude(placement.clone())],
    )?;
    crate::project_seed::save_room(&mut session, owned.then_some(&source), files)?;
    let mut session = DocumentSession::open_independent(&session.entry)?;
    let root = session.resolve()?;
    root.require_valid()?;
    let graph = crate::assembly::Graph::build(&root);
    graph.require_valid()?;
    if !graph.bodies.is_empty() {
        let (ready, errors) = crate::assets::prepare(
            crate::assets::requests(&root),
            &std::sync::atomic::AtomicBool::new(false),
        )?;
        if !errors.is_empty() {
            return Err(errors.join("\n"));
        }
        crate::scene_ui::anchor_terrain(&mut placement, &graph, &[]);
        placement.pose.position[2] = crate::scene_ui::prepared_ground_offset(
            &graph,
            &ready,
            std::slice::from_ref(&placement.id),
        )?;
        session.apply(&session.entry.clone(), &[Edit::ReplaceInclude(placement)])?;
        session.save()?;
    } else if !crate::app::scenario_has_execution(&document, Some(&root)) {
        let plan = crate::resources::Plan::devices(
            &root,
            root.world.as_ref().unwrap().environment.step_ns,
        );
        if !plan
            .demand_w
            .keys()
            .any(|consumer| plan.has_simulation_power(consumer))
        {
            return Err(if document.kind() == Kind::System {
                EMPTY_SYSTEM_HELP
            } else {
                "Add geometry or a Driver before placing this Component in a room."
            }
            .into());
        }
    }
    if document.kind() == Kind::Component
        && let Some(pose) = camera_target(&session.resolve()?)
    {
        add_target(&mut session, pose)?;
    }
    session.resolve()?.require_valid()?;
    DocumentSession::open_independent(&session.entry)
}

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
    let occurrence = InstanceId::new(CAMERA_TARGET).unwrap();
    let (mut component, draft) = scene.begin_component_draft_at(
        &scene.entry,
        "Camera target",
        uid,
        occurrence.clone(),
        pose,
    )?;
    let mut solid = crate::construction::new_solid(Geometry::Box([0.3, 0.3, 0.01]));
    solid.id = ObjectId::new("board").unwrap();
    solid.visual.color = Some([1., 0.46, 0.07, 1.]);
    let primary = Primary::Body(solid.id.clone());
    component.apply(
        &draft.path,
        &[Edit::AddSolid(solid), Edit::SetPrimary(primary)],
    )?;
    scene.finish_component_draft(&draft, &component, None)?;
    let mut target = scene
        .root()
        .definition()
        .children()
        .iter()
        .find(|include| include.id == occurrence)
        .ok_or("The camera target is missing from this check.")?
        .clone();
    target.placement = Placement::Fixed(Anchor {
        endpoint: AnchorTarget::Primary,
        pose: Pose::default(),
    });
    scene.apply(&scene.entry.clone(), &[Edit::ReplaceInclude(target)])?;
    scene.save()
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
    let plan = crate::resources::Plan::devices(&root, Environment::DEFAULT_SCENE_STEP_NS);
    let executes = crate::app::scenario_has_execution(document, Some(&root));
    if !executes && plan.demand_w.is_empty() {
        return Ok(Vec::new());
    }

    let primary = crate::assembly::Graph::build(&root).primary(&[]).is_ok();
    let (path, text) =
        stage_component_system(package, placement, &document.header().name, None, primary)?;
    if !executes {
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
