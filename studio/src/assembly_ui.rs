//! Parent-owned connection and reuse actions. Private bodies never become source edit targets.
pub(crate) mod design;
pub(crate) mod mount;
mod placement;
pub(crate) mod placement_contact;
mod project_picker;
mod replacement;
use crate::source::*;
use crate::{
    app::Editor,
    assembly::{self, Graph, Interface},
    mechanics,
    preparation::Job,
    ui::{icons::Icon, theme, widgets},
    workbench::spatial::{FrameControl, FrameManipulator},
};
use bevy::math::{DQuat, DVec3};
use bevy_egui::egui;
#[cfg(test)]
use phoxal::model::identity::DefinitionUid;
use phoxal::model::identity::{InstanceId, ObjectId};
pub(crate) use placement::tentative::PlacementTool;
pub(crate) use project_picker::ROUTE as PROJECT_COMPONENT_PICKER_ROUTE;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
#[derive(Default)]
pub struct State {
    picker: Option<ReferencePicker>,
    project_picker: Option<project_picker::State>,
    tentative: Option<placement::tentative::Draft>,
    replacement: Option<replacement::Draft>,
    attach: Option<Attach>,
    named: Option<Named>,
    occurrence: Option<OccurrenceForm>,
    mount: Option<mount::Draft>,
}
struct ReferencePicker {
    source: PathBuf,
    scope: Vec<InstanceId>,
    revision: phoxal::model::identity::SourceDigest,
    job: Job<Option<PathBuf>>,
}

impl ReferencePicker {
    fn current(&self, editor: &Editor) -> bool {
        editor.editable()
            && editor.active.as_ref() == Some(&self.source)
            && editor.occurrence == self.scope
            && editor
                .document()
                .is_some_and(|document| document.digest() == self.revision)
    }
}

struct ReferenceReview {
    source: PathBuf,
    scope: Vec<InstanceId>,
    revision: phoxal::model::identity::SourceDigest,
    target_revision: phoxal::model::identity::SourceDigest,
    definition_name: String,
    kind: Kind,
    path: PathBuf,
    reference_path: PathBuf,
    project: Option<ReferenceProject>,
    include: Include,
}

struct ReferenceProject {
    manifest: PathBuf,
    revision: phoxal::model::identity::SourceDigest,
    owner: bool,
}

struct OccurrenceSource {
    definition: PathBuf,
    project: Option<(PathBuf, phoxal::model::identity::SourceDigest)>,
}

impl OccurrenceSource {
    fn read(path: &std::path::Path) -> Result<Self, String> {
        use phoxal_tooling::project::{self, Project};
        let path = path
            .canonicalize()
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if let Some(directory) = project::reference_directory(&path) {
            let project = Project::open(directory.join(project::MANIFEST))?;
            return Ok(Self {
                definition: project.require_system()?.to_path_buf(),
                project: Some((project.manifest, project.revision)),
            });
        }
        Ok(Self {
            definition: crate::resolution::entry(path)?,
            project: None,
        })
    }
}
struct OccurrenceForm {
    source: PathBuf,
    revision: phoxal::model::identity::SourceDigest,
    id: ObjectId,
    include: Option<Include>,
    battery: Option<PackSettings>,
    name: String,
    original_name: String,
    error: Option<String>,
}
struct PackSettings {
    fields: crate::construction::Fields,
    defaults: (f64, f64),
    original: (f64, f64),
    capacity_j: f64,
    charge: f64,
    valid: bool,
    reset: bool,
}

impl PackSettings {
    fn read(editor: &Editor, include: &Include) -> Option<Self> {
        if editor.document()?.kind() == Kind::Component {
            return None;
        }
        let scope = assembly::child_scope(&editor.occurrence, &include.id);
        let root = editor.resolved.as_ref()?;
        let occurrence = root
            .occurrences
            .iter()
            .find(|occurrence| occurrence.path.instances == scope)?;
        let Definition::Assembly(system) =
            root.definitions[&occurrence.source].document.definition()
        else {
            return None;
        };
        let battery = system.configurable_battery()?;
        let defaults = (battery.capacity_j, battery.initial_j / battery.capacity_j);
        let capacity_j = occurrence
            .parameters
            .get(BATTERY_CAPACITY_PARAMETER)
            .copied()
            .unwrap_or(defaults.0);
        let charge = occurrence
            .parameters
            .get(BATTERY_CHARGE_PARAMETER)
            .copied()
            .unwrap_or(defaults.1);
        Some(Self {
            fields: Default::default(),
            defaults,
            original: (capacity_j, charge),
            capacity_j,
            charge,
            valid: true,
            reset: false,
        })
    }

    fn show(&mut self, ui: &mut egui::Ui, include: &Include) {
        widgets::dialog::section(ui, "Battery");
        self.fields.valid = true;
        self.capacity_j = self.fields.number(
            ui,
            "pack-capacity",
            "Usable capacity",
            self.capacity_j,
            ("Wh", 3600.),
            true,
        );
        self.charge = self.fields.number(
            ui,
            "pack-charge",
            "Starting charge",
            self.charge,
            ("%", 0.01),
            false,
        );
        self.valid = self.fields.all_valid() && (0. ..=1.).contains(&self.charge);
        if self.fields.all_valid() && !self.valid {
            ui.colored_label(
                theme::WARNING.color(),
                "Starting charge must be between 0% and 100%.",
            );
        }
        if (include
            .parameters
            .keys()
            .any(|name| is_battery_parameter(name))
            || self.fields.has_changes())
            && ui.button("Use Pack Defaults").clicked()
        {
            self.fields = Default::default();
            (self.capacity_j, self.charge) = self.defaults;
            self.reset = true;
            self.valid = true;
        }
    }

    fn dirty(&self) -> bool {
        self.reset || self.fields.has_changes()
    }

    fn edits(&self, include: &Include) -> impl Iterator<Item = Edit> {
        let child = include.id.clone();
        let reset = self.reset;
        [
            (
                BATTERY_CAPACITY_PARAMETER,
                self.capacity_j,
                self.original.0,
                self.defaults.0,
            ),
            (
                BATTERY_CHARGE_PARAMETER,
                self.charge,
                self.original.1,
                self.defaults.1,
            ),
        ]
        .into_iter()
        .filter(move |&(_, value, original, _)| value != original || reset)
        .map(
            move |(name, value, _, default)| Edit::SetOccurrenceParameter {
                child: child.clone(),
                name: name.into(),
                value: (value != default).then(|| value.to_string()),
            },
        )
    }
}

impl OccurrenceForm {
    fn dirty(&self) -> bool {
        self.name.trim() != self.original_name
            || self.battery.as_ref().is_some_and(PackSettings::dirty)
    }
}
pub fn occurrence_properties(editor: &mut Editor, id: &ObjectId) {
    if crate::construction::has_draft(editor)
        || crate::mechanism_edit::has_draft(editor)
        || crate::integration_ui::has_draft(editor)
        || has_changes(editor)
    {
        editor
            .fail("Apply or cancel the current editor draft before renaming another object".into());
        return;
    }
    let Some(doc) = editor.document() else { return };
    let include = doc
        .definition()
        .children()
        .iter()
        .find(|c| c.id.as_str() == id.as_str())
        .cloned();
    if include.is_none() {
        return;
    }
    editor.assembly.occurrence = Some(OccurrenceForm {
        source: editor.active.clone().unwrap(),
        revision: doc.digest(),
        id: id.clone(),
        battery: include
            .as_ref()
            .and_then(|include| PackSettings::read(editor, include)),
        include,
        name: doc.object_name(id),
        original_name: doc.object_name(id),
        error: None,
    });
}

pub(crate) fn rename_object(editor: &mut Editor, id: &ObjectId) {
    crate::workbench::object_editor::begin_rename(editor, id);
}
#[derive(Default)]
struct Named {
    a: usize,
    b: usize,
    placement: Option<placement_contact::Draft>,
    mounts: Option<MountSelection>,
    error: Option<String>,
}
struct MountSelection {
    source: PathBuf,
    scope: Vec<InstanceId>,
    revision: phoxal::model::identity::SourceDigest,
    choices: Vec<(String, Endpoint)>,
}
struct MountAlignment {
    scope: Vec<InstanceId>,
    adjustment_failed: bool,
}
struct Attach {
    source: PathBuf,
    revision: phoxal::model::identity::SourceDigest,
    a: Endpoint,
    b: Endpoint,
    frame_a: Pose,
    frame_b: Pose,
    base_frame_a: Pose,
    adjustment_axis: [f64; 3],
    flip: bool,
    twist: f64,
    fields: crate::construction::Fields,
    preview: Vec<Edit>,
    collide: bool,
    error: Option<String>,
    overlap: Option<Job<AttachmentReview>>,
    review: Option<AttachmentReview>,
    repick: Option<SurfaceRepick>,
    frame_on_open: bool,
    mount_alignment: Option<MountAlignment>,
    manipulator: FrameManipulator,
}
#[derive(Default)]
struct AttachmentReview {
    cad: Option<Result<crate::assets::clearance::Outcome, String>>,
    warnings: Vec<String>,
}

impl AttachmentReview {
    fn unavailable(error: String) -> Self {
        Self {
            warnings: vec![format!("Overlap review unavailable: {error}")],
            ..Self::default()
        }
    }
}

struct SurfaceRepick {
    bodies: [assembly::Address; 2],
    fixed: Option<crate::viewport::SurfaceHit>,
    feedback: Option<String>,
}
impl SurfaceRepick {
    fn new(bodies: [assembly::Address; 2]) -> Self {
        Self {
            bodies,
            fixed: None,
            feedback: None,
        }
    }

    fn target(&self) -> &assembly::Address {
        &self.bodies[usize::from(self.fixed.is_some())]
    }
}
pub(crate) fn local_reference(from: &Path, to: &Path) -> Result<String, String> {
    let from = from.components().collect::<Vec<_>>();
    let to = to.components().collect::<Vec<_>>();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    if common == 0 {
        return Err(
            "Sources must be on the same filesystem; copy the package explicitly before using it"
                .into(),
        );
    }
    let mut path = PathBuf::new();
    for _ in common..from.len() {
        path.push("..");
    }
    for item in &to[common..] {
        path.push(item.as_os_str());
    }
    path.to_str()
        .map(str::to_owned)
        .ok_or("source path is not UTF-8".into())
}
pub(crate) fn pinned_catalog_reference(
    source: &Path,
    target: &Path,
    document: &SourceDocument,
) -> Result<Option<InstanceId>, String> {
    use phoxal_tooling::{library, project};
    let snapshot = library::bundled_snapshot(target).or_else(|| {
        library::cache_directory()
            .canonicalize()
            .ok()
            .and_then(|cache| library::containing(&cache, target))
    });
    let Some(snapshot) = snapshot else {
        return Ok(None);
    };
    let owner = project::directory(source)
        .ok_or("Open a Project and declare a Library dependency before adding this definition.")?;
    let project = project::Project::open(owner)?;
    let library = project
        .library
        .as_ref()
        .ok_or("Add the definition to the Project from its Library snapshot before using it.")?;
    if library.release.project_source(owner)? != snapshot {
        return Err(format!(
            "The Project uses Library {} at {}. Choose a definition from that snapshot.",
            library.release.tag(),
            library.release.commit(),
        ));
    }
    let alias = library
        .definitions
        .iter()
        .find_map(|(alias, uid)| (Some(uid) == document.header().uid.as_ref()).then_some(alias))
        .ok_or("Add this definition to the Project before using it.")?;
    let pin = project
        .library_pin(alias)
        .ok_or("The Library dependency is unavailable.")?;
    if pin.project_source(owner)? != target {
        return Err("The Library dependency does not resolve to the selected definition.".into());
    }
    Ok(Some(alias.clone()))
}

fn reference(
    editor: &Editor,
    target: &OccurrenceSource,
    owned: bool,
    library_alias: Option<InstanceId>,
) -> Result<Include, String> {
    let owner = editor.document().ok_or("No active source")?;
    if !owner.can_include_components() {
        return Err(
            "Open an empty or composite Component, a System, or a Scene to add an occurrence"
                .into(),
        );
    }
    let definition = &target.definition;
    let doc = if owned {
        editor
            .session
            .as_ref()
            .and_then(|s| s.files().get(definition))
            .map(|s| s.document.clone())
    } else {
        None
    }
    .map_or_else(|| crate::resolution::read_source(definition), Ok)?;
    let source = editor.active.as_ref().ok_or("no open source")?;
    if owner.kind().is_assembly() && doc.kind() != Kind::Component {
        return Err("Choose a Component source for this assembly".into());
    }
    if !doc.kind().is_assembly() {
        return Err("Choose a Component or System source".into());
    }
    if owned && !definition.starts_with(&editor.session.as_ref().unwrap().package) {
        return Err("Owned source escapes root".into());
    }
    let library_alias = match library_alias {
        Some(alias) => Some(alias),
        // A temporary test setup uses the exact local Library snapshot without editing a Project.
        None if !owned && !crate::try_system::active(editor) => {
            pinned_catalog_reference(source, definition, &doc)?
        }
        None => None,
    };
    let reference = if let Some(alias) = library_alias {
        Reference::Library(alias)
    } else {
        let path = if let Some((manifest, _)) = target.project.as_ref().filter(|_| !owned) {
            manifest
        } else {
            definition
        };
        let path = local_reference(source.parent().unwrap(), path)?;
        if owned {
            Reference::Owned(path)
        } else {
            Reference::External(path)
        }
    };
    let child = InstanceId::new(format!("part_{}", uuid::Uuid::new_v4().simple())).unwrap();
    Ok(Include {
        id: child.clone(),
        expected_uid: if matches!(reference, Reference::Owned(_) | Reference::Library(_)) {
            None
        } else {
            doc.header().uid.clone()
        },
        package_entry: None,
        reference,
        label: Some({
            let mut label = doc.header().name.clone();
            let mut suffix = 2;
            while editor
                .document()
                .unwrap()
                .definition()
                .children()
                .iter()
                .any(|child| child.label.as_deref() == Some(label.as_str()))
            {
                label = format!("{} {suffix}", doc.header().name);
                suffix += 1;
            }
            label
        }),
        pose: Pose::default(),
        placement: Placement::Free,
        parameters: BTreeMap::new(),
    })
}
fn add_reference(editor: &mut Editor, include: Include) -> Result<(), String> {
    let child = include.id.clone();
    let edits = reference_edits(editor.document().unwrap().as_ref(), include);
    editor.apply(&edits)?;
    editor.select(ObjectId::new(child.as_str()).unwrap());
    Ok(())
}
pub(crate) fn reference_edits(document: &SourceDocument, include: Include) -> Vec<Edit> {
    let child = include.id.clone();
    let forward = matches!(document.definition(), Definition::Assembly(c)
        if c.primary.is_none() && c.solids.is_empty() && c.integration.children.is_empty());
    let mut edits = vec![Edit::AddInclude(include)];
    if forward {
        edits.push(Edit::SetPrimary(Primary::Child(child.clone())));
    }
    edits
}
pub(crate) fn include_at(editor: &mut Editor, path: PathBuf, pose: Pose) -> Result<(), String> {
    let mut include = reference(editor, &OccurrenceSource::read(&path)?, true, None)?;
    include.pose = pose;
    add_reference(editor, include)
}
pub(crate) fn remove(editor: &mut Editor, selected: ObjectId) -> Result<(), String> {
    let document = editor.document().ok_or("no source owner")?;
    mount::check_removal(editor, &document, &selected)?;
    let definition = document.definition();
    let Some(child) = definition
        .children()
        .iter()
        .find(|child| child.id.as_str() == selected.as_str())
    else {
        if !document.removal_dependencies(&selected).is_empty() {
            crate::workbench::object_editor::review_removal(editor, &selected);
            return Ok(());
        }
        editor.apply(&[Edit::Remove(selected.clone())])?;
        crate::workbench::object_editor::removed(editor, &selected);
        return Ok(());
    };
    let references = |target: &ResourceTarget| matches!(target,ResourceTarget::Child{child:path,..} if path.first()==&child.id);
    let endpoint = |target: &Endpoint| target.child() == Some(&child.id);
    let mut edits = Vec::new();
    if let Some(integration) = definition.integration() {
        if integration
            .system_host
            .as_ref()
            .is_some_and(|host| host.component.first() == &child.id)
        {
            edits.push(Edit::SetSystemHost(None));
        }
        for attachment in &integration.attachments {
            if endpoint(&attachment.a) || endpoint(&attachment.b) {
                edits.push(Edit::Remove(attachment.id.clone()));
            }
        }
        for boundary in integration
            .requirements
            .iter()
            .chain(&integration.providers)
        {
            if references(&boundary.target) {
                edits.push(Edit::Remove(boundary.id.clone()));
            }
        }
    }
    let assignments = definition
        .integration()
        .map_or(&[][..], |integration| integration.assignments.as_slice());
    for assignment in assignments {
        if references(&assignment.requirement) || references(&assignment.provider) {
            edits.push(Edit::RemoveAssignment(assignment.requirement.clone()));
        }
    }
    if let Definition::Assembly(component) = definition
        && component.primary.as_ref() == Some(&Primary::Child(child.id.clone()))
    {
        edits.push(Edit::ClearPrimary);
    }
    edits.push(Edit::Remove(selected.clone()));
    editor.apply(&edits)?;
    crate::workbench::object_editor::removed(editor, &selected);
    Ok(())
}

pub(crate) fn endpoint(
    graph: &Graph,
    scope: &[InstanceId],
    hit: &crate::viewport::SurfaceHit,
) -> Result<(Endpoint, Interface), String> {
    let endpoint =
        body_endpoint(scope, &hit.body).ok_or("Surface is outside the current System")?;
    let interface = graph.endpoint(scope, &endpoint)?;
    Ok((endpoint, interface))
}

fn body_endpoint(scope: &[InstanceId], address: &assembly::Address) -> Option<Endpoint> {
    let path = address.scope.strip_prefix(scope)?;
    Some(if path.is_empty() {
        Endpoint::Solid(address.object.clone())
    } else {
        Endpoint::Body {
            path: path.to_vec(),
            solid: address.object.clone(),
        }
    })
}
pub fn canvas(editor: &mut Editor, response: &egui::Response, ctx: &egui::Context) -> bool {
    if tentative_active(editor) || editor.assembly.replacement.is_some() {
        return true;
    }
    if !picking_surfaces(editor) {
        return false;
    }
    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        cancel_surface_repick(editor);
        return true;
    }
    if response.clicked()
        && !ctx.input(|i| i.modifiers.alt)
        && let Some(pos) = response.interact_pointer_pos()
        && let Some(hit) = crate::viewport::surface(editor, pos)
    {
        pick_attachment_surface(editor, hit);
    }
    true
}

fn pick_attachment_surface(editor: &mut Editor, hit: crate::viewport::SurfaceHit) {
    let Some(mut attach) = editor.assembly.attach.take() else {
        return;
    };
    if let Some(repick) = &mut attach.repick
        && repick.target() == &hit.body
    {
        if let Some(fixed) = &repick.fixed {
            match connection(editor, fixed, &hit) {
                Ok(mut replacement) => {
                    replacement.collide = attach.collide;
                    attach = replacement;
                }
                Err(error) => repick.feedback = Some(error),
            }
        } else {
            repick.fixed = Some(hit);
            repick.feedback = None;
        }
        editor.revision = editor.revision.wrapping_add(1);
    }
    editor.assembly.attach = Some(attach);
}

pub(crate) fn picking_surfaces(editor: &Editor) -> bool {
    surface_repick(editor).is_some()
}

pub(crate) use mount::{viewport as mount_viewport, viewport_active as mount_viewport_active};

fn surface_repick(editor: &Editor) -> Option<&SurfaceRepick> {
    editor.assembly.attach.as_ref()?.repick.as_ref()
}

pub(crate) fn surface_repick_target(editor: &Editor) -> Option<&assembly::Address> {
    Some(surface_repick(editor)?.target())
}

pub(crate) fn surface_repick_fixed(editor: &Editor) -> Option<&crate::viewport::SurfaceHit> {
    surface_repick(editor)?.fixed.as_ref()
}

pub(crate) fn surface_pick_guidance(editor: &Editor) -> Option<String> {
    let attach = editor.assembly.attach.as_ref()?;
    let pick = attach.repick.as_ref()?;
    let (step, part) = if pick.fixed.is_some() {
        (2, &attach.b)
    } else {
        (1, &attach.a)
    };
    if let Some(error) = &pick.feedback {
        return Some(format!("{step} of 2 · {error}"));
    }
    let name = attachment_endpoint_name(editor, part);
    Some(format!("{step} of 2 · Pick a surface on {name}"))
}

pub(crate) fn cancel_surface_repick(editor: &mut Editor) -> bool {
    if let Some(attach) = &mut editor.assembly.attach
        && attach.repick.take().is_some()
    {
        editor.revision = editor.revision.wrapping_add(1);
        return true;
    }
    false
}

fn attachment_pair(editor: &Editor, attach: &Attach) -> Option<[assembly::Address; 2]> {
    let graph = editor.graph.as_ref()?;
    let body = |endpoint: &Endpoint| {
        graph
            .endpoint(&editor.occurrence, endpoint)
            .ok()
            .map(|interface| interface.body)
    };
    let a = body(&attach.a)?;
    let b = body(&attach.b)?;
    (a != b).then_some([a, b])
}
fn connection(
    editor: &Editor,
    a: &crate::viewport::SurfaceHit,
    b: &crate::viewport::SurfaceHit,
) -> Result<Attach, String> {
    let graph = editor.graph.as_ref().ok_or("no resolved mechanism")?;
    let (ea, ia) = endpoint(graph, &editor.occurrence, a)?;
    let (eb, ib) = endpoint(graph, &editor.occurrence, b)?;
    if ia.body == ib.body {
        return Err("Choose two distinct physical bodies".into());
    }
    let base = graph
        .placements
        .get(&editor.occurrence)
        .copied()
        .unwrap_or_default();
    let world_a = mechanics::point(base, a.position);
    let world_b = mechanics::point(base, b.position);
    let q = DQuat::from_array(base.rotation);
    let rotation = DQuat::from_rotation_arc(
        q * DVec3::from_array(b.normal),
        -(q * DVec3::from_array(a.normal)),
    );
    let transform = Pose {
        position: (DVec3::from_array(world_a) - rotation * DVec3::from_array(world_b)).to_array(),
        rotation: rotation.to_array(),
    };
    let moved = mechanics::compose(transform, graph.bodies[&ib.body].pose);
    let anchor = Pose {
        position: world_a,
        rotation: graph.bodies[&ia.body].pose.rotation,
    };
    let frame_a = mechanics::relative(graph.world(&ia)?, anchor);
    let frame_b = mechanics::relative(mechanics::compose(moved, ib.frame), anchor);
    let preview = move_group(editor, &ib.body, &ia.body, transform)?;
    Ok(Attach {
        source: editor.active.clone().unwrap(),
        revision: editor.authoring_digest()?,
        a: ea,
        b: eb,
        frame_a,
        frame_b,
        base_frame_a: frame_a,
        adjustment_axis: (DQuat::from_array(anchor.rotation).inverse()
            * q
            * DVec3::from_array(a.normal))
        .to_array(),
        flip: false,
        twist: 0.,
        fields: Default::default(),
        preview,
        collide: false,
        error: None,
        overlap: None,
        review: None,
        repick: None,
        frame_on_open: false,
        mount_alignment: None,
        manipulator: FrameManipulator::default(),
    })
}

pub(crate) fn attachment_viewport_active(editor: &Editor) -> bool {
    editor.assembly.attach.as_ref().is_some_and(|attach| {
        attach.repick.is_none() && (attach.mount_alignment.is_some() || !attach.preview.is_empty())
    })
}

pub(crate) fn attachment_viewport(ui: &mut egui::Ui, editor: &mut Editor, allowed: bool) -> bool {
    let Some(mut attach) = editor.assembly.attach.take() else {
        return false;
    };
    let pose = (|| {
        let graph = editor.graph.as_ref()?;
        let scope = graph.placements.get(&editor.occurrence).copied()?;
        let endpoint = graph.endpoint(&editor.occurrence, &attach.a).ok()?;
        let parent = mechanics::relative(scope, graph.world(&endpoint).ok()?);
        let frame = mechanics::compose(parent, attach.base_frame_a);
        let normal = DVec3::from_array(attach.adjustment_axis).try_normalize()?;
        let normal = DQuat::from_array(frame.rotation) * normal;
        Some((
            Pose {
                position: frame.position,
                rotation: (DQuat::from_axis_angle(normal, attach.twist)
                    * DQuat::from_rotation_arc(DVec3::Z, normal))
                .to_array(),
            },
            normal,
        ))
    })();
    let mut consumed = false;
    if let Some((pose, axis)) = pose {
        let (changed, owns) = attach.manipulator.show(
            ui,
            editor,
            pose,
            FrameControl::Twist,
            allowed
                && attachment_source_current(editor, &attach).unwrap_or(false)
                && attach.fields.all_valid(),
        );
        consumed = owns;
        if let Some(next) = changed {
            let before = DQuat::from_array(pose.rotation) * DVec3::X;
            let after = DQuat::from_array(next.rotation) * DVec3::X;
            let old = attach.twist;
            attach.twist += axis.dot(before.cross(after)).atan2(before.dot(after));
            match adjust_attachment(editor, &mut attach) {
                Ok(()) => {
                    attach.fields = Default::default();
                    attach.error = None;
                    if let Some(alignment) = &mut attach.mount_alignment {
                        alignment.adjustment_failed = false;
                    }
                    editor.revision = editor.revision.wrapping_add(1);
                    ui.ctx().request_repaint();
                }
                Err(error) => {
                    attach.twist = old;
                    attach.error = Some(error);
                }
            }
        }
    }
    editor.assembly.attach = Some(attach);
    consumed
}
fn attachment_endpoint_name(editor: &Editor, endpoint: &Endpoint) -> String {
    editor
        .document()
        .map(|doc| {
            crate::workbench::relationships::label(
                &doc,
                editor.resolved.as_ref(),
                &editor.occurrence,
                endpoint,
            )
        })
        .unwrap_or_else(|| "Unavailable object".into())
}
fn adjust_attachment(editor: &Editor, attach: &mut Attach) -> Result<(), String> {
    if !attachment_source_current(editor, attach)? {
        return Err("Source or geometry changed; cancel and review the attachment again".into());
    }
    let graph = editor.graph.as_ref().ok_or("Unresolved mechanism")?;
    let frame = oriented_attachment_frame(
        attach.base_frame_a,
        attach.adjustment_axis,
        attach.flip,
        attach.twist,
    )?;
    let document = editor.document().ok_or("The authoring source closed")?;
    let edits = align_attachment_frames(
        graph,
        document.definition(),
        &editor.occurrence,
        [&attach.a, &attach.b],
        [frame, attach.frame_b],
    )?;
    attach.frame_a = frame;
    attach.preview = edits;
    attach.review = None;
    attach.overlap = None;
    Ok(())
}

pub(crate) fn oriented_attachment_frame(
    base: Pose,
    axis: [f64; 3],
    flip: bool,
    twist_rad: f64,
) -> Result<Pose, String> {
    let axis = DVec3::from_array(axis)
        .try_normalize()
        .ok_or("Invalid picked surface normal")?;
    let tangent = DQuat::from_rotation_arc(DVec3::Z, axis) * DVec3::X;
    let rotation = DQuat::from_axis_angle(axis, twist_rad)
        * if flip {
            DQuat::from_axis_angle(tangent, std::f64::consts::PI)
        } else {
            DQuat::IDENTITY
        };
    Ok(mechanics::compose(
        base,
        Pose {
            rotation: rotation.to_array(),
            ..Default::default()
        },
    ))
}

/// Move the complete disconnected group until the reviewed attachment frames coincide.
pub(crate) fn align_attachment_frames(
    graph: &Graph,
    definition: &Definition,
    scope: &[InstanceId],
    [parent, attached]: [&Endpoint; 2],
    [frame_a, frame_b]: [Pose; 2],
) -> Result<Vec<Edit>, String> {
    let fixed = graph.endpoint(scope, parent)?;
    let moving = graph.endpoint(scope, attached)?;
    let group = attachment_group(graph, scope, &moving.body, &fixed.body)?;
    let desired = mechanics::compose(
        mechanics::compose(graph.world(&fixed)?, frame_a),
        mechanics::source(mechanics::rigid(frame_b).inverse()),
    );
    let delta = mechanics::compose(
        desired,
        mechanics::source(mechanics::rigid(graph.world(&moving)?).inverse()),
    );
    crate::mechanism_edit::group_edits(graph, definition, scope, &group, delta)
}
fn attachment_source_current(editor: &Editor, attach: &Attach) -> Result<bool, String> {
    Ok(editor.active.as_ref() == Some(&attach.source)
        && attach
            .mount_alignment
            .as_ref()
            .is_none_or(|alignment| alignment.scope == editor.occurrence)
        && editor.authoring_digest()? == attach.revision)
}
fn overlap_job(editor: &Editor, attach: &Attach) -> Result<Job<AttachmentReview>, String> {
    let graph = editor.graph.as_ref().ok_or("No resolved mechanism")?;
    let body = graph.endpoint(&editor.occurrence, &attach.b)?.body;
    let parent = graph.endpoint(&editor.occurrence, &attach.a)?.body;
    let nodes = graph
        .bodies
        .keys()
        .filter(|a| a.scope.starts_with(&editor.occurrence))
        .cloned()
        .collect();
    let moving = graph
        .groups(&nodes)
        .into_iter()
        .find(|g| g.contains(&body))
        .ok_or("Moving group is missing")?;
    let candidate = crate::mechanism_edit::preview_graph(editor, &attach.preview)?;
    let scope = editor.occurrence.clone();
    let assets = editor.assets.ready.clone();
    Ok(Job::spawn(move |cancel| {
        let pair = [&candidate.bodies[&parent], &candidate.bodies[&body]];
        let prepared = pair.map(|body| {
            crate::assets::key(&body.source, &body.solid.geometry)
                .and_then(|key| assets.get(&key))
                .map(AsRef::as_ref)
                .filter(|asset| asset.source_format() == crate::model::GeometryFormat::Step)
        });
        let cad = if prepared.iter().all(Option::is_some) {
            Some(crate::assets::clearance::measure(
                pair,
                prepared,
                Pose::default(),
                std::time::Duration::from_secs(3),
                &cancel,
            ))
        } else {
            None
        };
        let bodies = candidate
            .bodies
            .into_values()
            .filter(|body| body.address.scope.starts_with(&scope))
            .collect();
        let warnings = review_overlap(bodies, assets, moving, &candidate.names, &cancel)?;
        Ok(AttachmentReview { cad, warnings })
    }))
}
fn review_overlap(
    bodies: Vec<assembly::Body>,
    assets: crate::assets::Prepared,
    moving: std::collections::BTreeSet<assembly::Address>,
    names: &std::collections::BTreeMap<assembly::Address, String>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Vec<String>, String> {
    use phoxal_geometry::contact::CollisionShape;
    use std::sync::atomic::Ordering;
    let name = |address: &assembly::Address| {
        names
            .get(address)
            .cloned()
            .unwrap_or_else(|| address.to_string())
    };
    let mut warnings = Vec::new();
    let mut shapes = Vec::new();
    for body in bodies {
        if cancel.load(Ordering::Acquire) {
            return Err("Overlap review cancelled".into());
        }
        let asset =
            crate::assets::key(&body.source, &body.solid.geometry).and_then(|k| assets.get(&k));
        match CollisionShape::new(&body, asset.map(std::sync::Arc::as_ref)) {
            Ok(shape) => shapes.push((body.address, shape)),
            Err(e) => {
                if warnings.len() < 8 {
                    warnings.push(format!("{}: overlap unknown, {e}", name(&body.address)));
                }
            }
        }
    }
    let mut queries = 0;
    let mut overlaps = 0;
    for (i, (a, sa)) in shapes.iter().enumerate() {
        for (b, sb) in &shapes[i + 1..] {
            if moving.contains(a) == moving.contains(b) || !sa.bounds_overlap(sb) {
                continue;
            }
            if cancel.load(Ordering::Acquire) {
                return Err("Overlap review cancelled".into());
            }
            queries += 1;
            if queries > 4096 {
                warnings.push("Overlap review reached its 4096 candidate-pair bound; remaining pairs are unknown".into());
                return Ok(warnings);
            }
            match sa.within(sb, 0.) {
                Ok(Some(contact)) => {
                    let scale = sa.smallest_extent().min(sb.smallest_extent());
                    if contact.metres < -((scale * 0.1).max(1e-6)) {
                        overlaps += 1;
                        if warnings.len() < 8 {
                            warnings.push(format!(
                                "{} and {}: {:.3} mm penetration in collision shapes",
                                name(a),
                                name(b),
                                -contact.metres * 1000.
                            ));
                        }
                    }
                }
                Ok(None) => {}
                Err(_) => {
                    if warnings.len() < 8 {
                        warnings.push(format!(
                            "{} and {}: collision-shape penetration query unavailable",
                            name(a),
                            name(b),
                        ));
                    }
                }
            }
        }
    }
    if overlaps > 8 {
        warnings.push(format!(
            "{overlaps} significantly overlapping collision-shape pairs in total"
        ));
    }
    Ok(warnings)
}
fn move_group(
    editor: &Editor,
    moving: &assembly::Address,
    fixed: &assembly::Address,
    transform: Pose,
) -> Result<Vec<Edit>, String> {
    let graph = editor.graph.as_ref().ok_or("Unresolved mechanism")?;
    let group = attachment_group(graph, &editor.occurrence, moving, fixed)?;
    crate::mechanism_edit::group_edits(
        graph,
        editor.document().unwrap().definition(),
        &editor.occurrence,
        &group,
        transform,
    )
}

fn attachment_group(
    graph: &Graph,
    scope: &[InstanceId],
    moving: &assembly::Address,
    fixed: &assembly::Address,
) -> Result<std::collections::BTreeSet<assembly::Address>, String> {
    let nodes = graph
        .bodies
        .keys()
        .filter(|a| a.scope.starts_with(scope))
        .cloned()
        .collect();
    let group = graph
        .groups(&nodes)
        .into_iter()
        .find(|g| g.contains(moving))
        .ok_or("Moving body is missing")?;
    if group.contains(fixed) {
        return Err("These bodies are already connected. Disconnect an attachment before moving a constrained group.".into());
    }
    Ok(group)
}
fn source_summary(
    ui: &mut egui::Ui,
    name: Option<&str>,
    linked: bool,
    uses: usize,
    path: Option<&std::path::Path>,
) {
    widgets::surface::Surface::Inset.show(ui, |ui| {
        ui.set_width(ui.available_width());
        if let Some(name) = name {
            ui.label(
                egui::RichText::new("Source definition")
                    .small()
                    .color(theme::SECONDARY.color()),
            );
            ui.strong(name);
        }
        let ownership = if linked {
            "Linked definition"
        } else {
            "Owned definition"
        };
        let context = match uses {
            0 => ownership.to_owned(),
            1 => format!("{ownership} · 1 use"),
            count => format!("{ownership} · {count} uses"),
        };
        ui.label(
            egui::RichText::new(context)
                .small()
                .color(theme::SECONDARY.color()),
        );
        if let Some(path) = path {
            widgets::dialog::disclosure(
                ui,
                "Source location",
                egui::Id::new("system-source-location"),
                false,
                |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(path.display().to_string())
                                .small()
                                .monospace(),
                        )
                        .wrap()
                        .selectable(true),
                    );
                },
            );
        }
    });
}
fn refresh_occurrence(editor: &mut Editor) {
    let Some(mut form) = editor.assembly.occurrence.take() else {
        return;
    };
    if !form.dirty()
        && editor.active.as_ref() == Some(&form.source)
        && let Some(doc) = editor.document()
        && doc.digest() != form.revision
    {
        let include = doc
            .definition()
            .children()
            .iter()
            .find(|c| c.id.as_str() == form.id.as_str())
            .cloned();
        if include.is_none() {
            return;
        }
        form.name = doc.object_name(&form.id);
        form.original_name = form.name.clone();
        form.battery = include
            .as_ref()
            .and_then(|include| PackSettings::read(editor, include));
        form.include = include;
        form.revision = doc.digest();
        form.error = None;
    }
    editor.assembly.occurrence = Some(form);
}
pub(crate) fn occurrence_kind(editor: &Editor, id: &ObjectId) -> Option<Kind> {
    let root = editor.resolved.as_ref()?;
    let occurrence = root.occurrences.iter().find(|occurrence| {
        occurrence
            .path
            .instances
            .split_last()
            .is_some_and(|(child, parent)| {
                parent == editor.occurrence && child.as_str() == id.as_str()
            })
    })?;
    Some(root.definitions.get(&occurrence.source)?.document.kind())
}

pub(crate) fn open_occurrence_label(editor: &Editor, id: &ObjectId) -> &'static str {
    match occurrence_kind(editor, id) {
        Some(Kind::Component) => "Open Component",
        _ => "Open System",
    }
}

pub fn show(ctx: &egui::Context, editor: &mut Editor) {
    crate::ui::measurements(ctx, editor);
    if editor.pending.is_some() || editor.error.is_some() || editor.recovery.is_some() {
        return;
    }
    project_picker::show(ctx, editor);
    placement::tentative::show(ctx, editor);
    replacement::show(ctx, editor);
    if tentative_active(editor) || editor.assembly.replacement.is_some() {
        return;
    }
    named_window(ctx, editor);
    mount::show(ctx, editor);
    refresh_occurrence(editor);
    if let Some(mut form) = editor.assembly.occurrence.take() {
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        let kind = occurrence_kind(editor, &form.id).unwrap_or(Kind::System);
        let title = format!("{} · {}", form.original_name, kind.label());
        let name_label = match editor.document().map(|doc| doc.kind()) {
            Some(Kind::Scenario) => "Name in this Scenario",
            Some(Kind::Scene) => "Name in this Scene",
            _ => "Name in this assembly",
        };
        let source_current = editor.active.as_ref() == Some(&form.source)
            && editor
                .document()
                .is_some_and(|d| d.digest() == form.revision);
        let mut enter = false;
        let mut rename = false;
        let can_edit = source_current && editor.editable();
        let battery_draft = form.battery.as_ref().is_some_and(PackSettings::dirty);
        widgets::dialog::object_editor(ctx,title).route("assembly-editor")
            .id(egui::Id::new(("occurrence-properties", &form.source, &form.id)))
            .open(&mut open).default_width(390.).show(ctx,|ui|{
            let reserved = if battery_draft { 48. } else { 0. };
            widgets::dialog::body_with_footer(ui, "occurrence-properties-body", reserved, |ui| {
                let field = ui.make_persistent_id("occurrence-name");
                let focused = ui.memory(|memory| memory.has_focus(field) || memory.had_focus_last_frame(field));
                if focused && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                    form.name.clone_from(&form.original_name);
                    form.error = None;
                    ui.memory_mut(|memory| memory.surrender_focus(field));
                }
                if can_edit {
                    let response = widgets::text_field::labeled_with(ui, name_label, &mut form.name, |edit| edit.id(field));
                    let confirmed = focused && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
                    if confirmed {
                        response.surrender_focus();
                    }
                    rename = (confirmed || response.lost_focus()) && !form.name.trim().is_empty()
                        && form.name.trim() != form.original_name;
                    if response.changed() {
                        form.error = None;
                    }
                    if form.name.trim().is_empty() {
                        ui.colored_label(theme::ERROR.color(), "Enter a name.");
                    }
                } else {
                    widgets::text_field::read_only(ui, name_label, &form.name);
                }
                    if let Some(include) = &form.include {
                        let scope = assembly::child_scope(&editor.occurrence, &include.id);
                        let source = editor.resolved.as_ref().and_then(|r| r.occurrences.iter().find(|o|o.path.instances==scope).map(|o|o.source.clone()));
                        let definition = source.as_ref().and_then(|path| editor.resolved.as_ref()?.definitions.get(path));
                        let uses = source.as_ref().map_or(0, |path| editor.resolved.as_ref().map_or(0, |r|r.occurrences.iter().filter(|o|&o.source==path).count()));
                        let linked = !matches!(include.reference, Reference::Owned(_));
                        let can_navigate = source_current && !form.dirty();
                        ui.add_space(4.);
                        ui.horizontal_wrapped(|ui| {
                            enter = widgets::button::icon_action(ui, crate::ui::icons::Icon::definition(kind), open_occurrence_label(editor, &form.id), widgets::Action::Ordinary, can_navigate)
                                .on_hover_text("Enter this occurrence's definition. Owned edits affect every use of that source; linked definitions remain read-only here.").clicked();
                        });
                        ui.add_space(6.);
                        source_summary(ui, Some(definition.map_or("Unavailable definition", |d|d.document.header().name.as_str())), linked, uses, source.as_deref());
                    }
                    if let (Some(battery), Some(include)) = (&mut form.battery, &form.include) {
                        ui.add_space(6.);
                        ui.add_enabled_ui(source_current && editor.editable(), |ui| battery.show(ui, include));
                    }
                    crate::workbench::relationships::related(ui, editor, &form.id);
                if !source_current {ui.colored_label(theme::WARNING.color(),"Source changed. Close and reopen this occurrence before editing.");}
                if let Some(error) = &form.error {ui.colored_label(theme::ERROR.color(),error);}
            });
            if battery_draft {
                let actions = widgets::dialog::Footer {
                    accept: "Apply", enabled: can_edit && form.battery.as_ref().is_some_and(|battery| battery.valid),
                    dismiss: "Cancel", remove: None,
                }.show(ui);
                apply = actions.accept;
                cancel = actions.dismiss;
            }
        });
        if rename && open && !cancel {
            let name = form.name.trim().to_owned();
            match editor.apply(&[Edit::Rename {
                id: form.id.clone(),
                label: name.clone(),
            }]) {
                Ok(()) => {
                    form.name.clone_from(&name);
                    form.original_name = name;
                    if let Some(document) = editor.document() {
                        form.revision = document.digest();
                    }
                }
                Err(error) => form.error = Some(error),
            }
        }
        if enter {
            if let Some(include) = &form.include
                && let Err(error) = editor.enter(&include.id)
            {
                editor.fail(error);
            }
        } else if apply {
            let result = if editor.active.as_ref() != Some(&form.source)
                || editor
                    .document()
                    .is_none_or(|d| d.digest() != form.revision)
            {
                Err("The owning definition changed; reopen Occurrence properties".into())
            } else {
                let mut edits = Vec::new();
                if let (Some(battery), Some(include)) = (&form.battery, &form.include) {
                    edits.extend(battery.edits(include));
                }
                editor.apply(&edits)
            };
            if let Err(error) = result {
                form.error = Some(error);
                editor.assembly.occurrence = Some(form);
            }
        } else if open && !cancel {
            editor.assembly.occurrence = Some(form);
        }
    }
    if !picking_surfaces(editor)
        && let Some(mut attach) = editor.assembly.attach.take()
    {
        if !attach.manipulator.dragging() && attach.overlap.is_none() && attach.review.is_none() {
            match overlap_job(editor, &attach) {
                Ok(job) => attach.overlap = Some(job),
                Err(e) => attach.review = Some(AttachmentReview::unavailable(e)),
            }
        }
        if let Some(result) = attach.overlap.as_mut().and_then(Job::poll) {
            attach.overlap = None;
            attach.review = Some(result.unwrap_or_else(AttachmentReview::unavailable));
        }
        let mut cancel = false;
        let mut commit = false;
        let mut open = true;
        let mut frame = false;
        let mut repick = false;
        let mount_alignment = attach.mount_alignment.is_some();
        let parts = attachment_pair(editor, &attach);
        let before = (attach.flip, attach.twist);
        attach.fields.valid = true;
        let keeps_positions = !mount_alignment && attach.preview.is_empty();
        widgets::dialog::object_editor(ctx, if mount_alignment { "Review Mount Alignment" } else { "Review attachment" }).route("assembly-editor")
            .id(egui::Id::new(("attachment-review", &attach.source, format!("{:?}", attach.a), format!("{:?}", attach.b))))
            .open(&mut open)
            .show(ctx, |ui| {
                widgets::dialog::body_with_footer(ui, "attachment-review-body", 48., |ui| {
                    if mount_alignment {
                        crate::workbench::relationships::endpoints(ui, editor, ("Fixed Mount", &attach.a), ("Moving Mount", &attach.b));
                        ui.weak("Match the authored frames. The fixed Mount stays in place.");
                    } else {
                        crate::workbench::relationships::endpoints(ui, editor, ("Parent", &attach.a), ("Attached", &attach.b));
                    }
                    if keeps_positions {
                        ui.weak("The attachment keeps both parts in their current positions.");
                    } else if !mount_alignment {
                        ui.weak("The second body and its connected parts move into alignment with the first.");
                    }
                    ui.weak("Applying the attachment creates a rigid connection.");
                    ui.horizontal_wrapped(|ui| {
                        frame = widgets::action(ui,"Frame both parts",widgets::Action::Ordinary,
                            parts.is_some() && editor.canvas.width() > 1.).clicked();
                        if !mount_alignment && !keeps_positions {
                            repick = widgets::action(ui,"Pick new surfaces…",widgets::Action::Ordinary,
                                parts.is_some() && editor.editable())
                                .on_hover_text("Pick new contact surfaces on the same two parts. Escape returns to this alignment.")
                                .clicked();
                        }
                    });
                    if let Some(review) = &attach.review {
                        if let Some(cad) = &review.cad {
                            use crate::assets::clearance::Outcome;
                            use crate::ui::quantity;
                            match cad {
                                Ok(Outcome::Separated { minimum_m, .. }) => {
                                    ui.label(format!("CAD gap {} mm", quantity::compact(*minimum_m * 1000., 3)));
                                }
                                Ok(Outcome::Contact { .. }) => { ui.label("CAD surfaces in contact"); }
                                Ok(Outcome::Interference { overlap_mm3, .. }) => {
                                    ui.colored_label(theme::WARNING.color(), format!("CAD overlap {} mm³", quantity::compact(*overlap_mm3, 3)));
                                }
                                Err(reason) => { ui.weak("CAD fit unavailable").on_hover_text(reason); }
                            }
                        }
                        if review.warnings.is_empty() {
                            ui.weak("No significant collision-shape overlap.");
                        } else {
                            ui.colored_label(theme::WARNING.color(), "Review collision-shape overlap.")
                                .on_hover_text("Simulation collision shapes can overlap even when there is clearance in the CAD geometry.");
                            widgets::dialog::disclosure(ui, "Overlap details", egui::Id::new("attachment-overlap-details"), true, |ui| {
                                for warning in &review.warnings {
                                    ui.colored_label(theme::WARNING.color(), warning);
                                }
                            });
                        }
                    } else if attach.manipulator.dragging() {
                        ui.weak("Release the handle to check the attachment fit.");
                    } else {
                        ui.horizontal(|ui| {
                            ui.spinner();
                        ui.weak("Checking attachment fit…");
                        });
                    }
                    if !keeps_positions {
                        ui.add_space(6.);
                        ui.separator();
                        ui.strong(if mount_alignment { "Match Frames" } else { "Alignment" });
                        widgets::choice_card::toggle(ui, &mut attach.flip,"Flip facing direction");
                        ui.weak("Drag the viewport ring to adjust the twist.");
                        attach.twist=attach.fields.number(ui,"attachment-twist","Twist around the attachment axis",attach.twist,("rad",1.),false);
                    }
                    ui.add_space(6.);
                    ui.separator();
                    ui.strong("Contact");
                    widgets::choice_card::toggle(ui, &mut attach.collide, "Keep contact between attached bodies");
                    if let Some(e) = &attach.error {
                        ui.colored_label(theme::ERROR.color(), e);
                    }
                });
                let actions = widgets::dialog::Footer {
                    accept: "Apply attachment", enabled: attach.review.is_some() && attach.fields.all_valid() && attach.fields.valid
                        && attach.mount_alignment.as_ref().is_none_or(|alignment| editor.editable() && !alignment.adjustment_failed),
                    dismiss: "Cancel", remove: None,
                }.show(ui);
                commit = actions.accept;
                cancel = actions.dismiss;
            });
        cancel |= !open;
        if before != (attach.flip, attach.twist) && attach.fields.all_valid() && attach.fields.valid
        {
            match adjust_attachment(editor, &mut attach) {
                Ok(()) => {
                    if let Some(alignment) = &mut attach.mount_alignment {
                        alignment.adjustment_failed = false;
                        attach.error = None;
                        editor.revision = editor.revision.wrapping_add(1);
                    }
                }
                Err(error) => {
                    if let Some(alignment) = &mut attach.mount_alignment {
                        alignment.adjustment_failed = true;
                    }
                    attach.error = Some(error);
                }
            }
            commit = false;
        }
        if !cancel && (frame || repick) {
            if repick && let Some(bodies) = &parts {
                attach.repick = Some(SurfaceRepick::new(bodies.clone()));
                editor.revision = editor.revision.wrapping_add(1);
            }
            editor.assembly.attach = Some(attach);
            if let Some(parts) = parts {
                crate::viewport::fit_pair(editor, parts);
            }
        } else if commit {
            editor.revision += 1;
            let result = (|| {
                if !attachment_source_current(editor, &attach)? {
                    return Err(
                        "Source or geometry changed; cancel and review the attachment again".into(),
                    );
                }
                let mut edits = attach.preview.clone();
                let mut attachment = Attachment {
                    id: crate::construction::id("attachment"),
                    a: attach.a.clone(),
                    b: attach.b.clone(),
                    frame_a: attach.frame_a,
                    frame_b: attach.frame_b,
                    collide: attach.collide,
                    method: AttachmentMethod::Explicit,
                    geometry_a: None,
                    geometry_b: None,
                };
                crate::assets::acknowledge_attachment(
                    editor.graph.as_ref().ok_or("Unresolved mechanism")?,
                    &editor.assets.ready,
                    &editor.occurrence,
                    &mut attachment,
                )?;
                edits.push(Edit::AddAttachment(attachment));
                if mount_alignment {
                    if let Some(warning) =
                        editor.apply_to_checked(&attach.source, &edits, |_| Ok(()))?
                    {
                        editor.fail(warning);
                    }
                    Ok(())
                } else {
                    editor.apply(&edits)
                }
            })();
            match result {
                Ok(()) => {}
                Err(e) => {
                    attach.error = Some(e);
                    editor.assembly.attach = Some(attach);
                }
            }
        } else if !cancel {
            editor.assembly.attach = Some(attach);
        } else {
            editor.revision += 1;
        }
    }
}
pub fn poll(editor: &mut Editor) {
    placement_contact::poll(editor);
    let Some(result) = editor
        .assembly
        .picker
        .as_mut()
        .and_then(|picker| picker.job.poll())
    else {
        return;
    };
    let picker = editor
        .assembly
        .picker
        .take()
        .expect("completed reference picker");
    let result = result.and_then(|path| {
        let Some(path) = path else {
            return Ok(());
        };
        if !picker.current(editor) || editor.has_editor_draft() {
            return Err("The placement destination changed. Choose the source again.".into());
        }
        placement::begin_review(editor, path)
    });
    if let Err(error) = result {
        editor.fail(error);
    }
}
pub fn cancel(editor: &mut Editor) -> bool {
    let changed = editor.assembly.picker.take().is_some()
        | editor.assembly.project_picker.take().is_some()
        | placement::tentative::cancel(editor)
        | replacement::cancel(editor)
        | editor.assembly.attach.take().is_some()
        | editor.assembly.named.take().is_some()
        | editor.assembly.occurrence.take().is_some()
        | editor.assembly.mount.take().is_some();
    if changed {
        editor.revision = editor.revision.wrapping_add(1);
    }
    changed
}

pub(crate) fn has_draft(editor: &Editor) -> bool {
    has_task_outside_occurrence_inspection(editor) || inspecting_occurrence(editor)
}

pub(crate) fn inspecting_occurrence(editor: &Editor) -> bool {
    editor.assembly.occurrence.is_some()
}

pub(crate) fn dismiss_clean_occurrence(editor: &mut Editor) -> bool {
    if editor
        .assembly
        .occurrence
        .as_ref()
        .is_some_and(|form| !form.dirty())
    {
        editor.assembly.occurrence = None;
        return true;
    }
    false
}

pub(crate) fn occurrence_has_changes(editor: &Editor) -> bool {
    editor
        .assembly
        .occurrence
        .as_ref()
        .is_some_and(OccurrenceForm::dirty)
}

pub(crate) fn has_task_outside_occurrence_inspection(editor: &Editor) -> bool {
    editor.assembly.attach.is_some()
        || editor.assembly.project_picker.is_some()
        || editor.assembly.tentative.is_some()
        || editor.assembly.replacement.is_some()
        || editor.assembly.picker.is_some()
        || editor.assembly.named.is_some()
        || editor.assembly.mount.is_some()
}

pub(crate) fn editing(editor: &Editor) -> Option<&ObjectId> {
    editor
        .assembly
        .occurrence
        .as_ref()
        .map(|form| &form.id)
        .or_else(|| editor.assembly.mount.as_ref().map(|draft| &draft.id))
}
pub(crate) fn frame_attachment_on_open(editor: &mut Editor) {
    let Some(attach) = editor
        .assembly
        .attach
        .as_ref()
        .filter(|attach| attach.frame_on_open)
    else {
        return;
    };
    let Some(parts) = attachment_pair(editor, attach) else {
        return;
    };
    editor
        .assembly
        .attach
        .as_mut()
        .expect("active attachment")
        .frame_on_open = false;
    crate::viewport::fit_pair(editor, parts);
}

pub(crate) fn reviewing_attachment(editor: &Editor) -> bool {
    editor.assembly.attach.is_some() && !picking_surfaces(editor)
}

pub(crate) fn reviewing_replacement(editor: &Editor) -> bool {
    editor.assembly.replacement.is_some()
}

pub(crate) fn attachment_review_highlight(
    editor: &Editor,
    address: &assembly::Address,
) -> Option<bool> {
    let attach = editor.assembly.attach.as_ref()?;
    if attach.repick.is_some() {
        return None;
    }
    Some(
        editor.active.as_ref() == Some(&attach.source)
            && attachment_pair(editor, attach).is_some_and(|pair| pair.contains(address)),
    )
}

pub(crate) enum MountMarkers<'a> {
    Unavailable,
    Picking {
        revision: phoxal::model::identity::SourceDigest,
        choices: &'a [(String, Endpoint)],
        fixed: usize,
        moving: usize,
    },
    Reviewing {
        revision: phoxal::model::identity::SourceDigest,
        fixed: (&'a Endpoint, Pose),
        moving: (&'a Endpoint, Pose),
    },
}

/// The connection task owns the overlay until it closes, including when stale.
pub(crate) fn connection_mount_markers(editor: &Editor) -> Option<MountMarkers<'_>> {
    if editor.assembly.tentative.is_some() {
        return Some(placement::tentative::markers(editor).unwrap_or(MountMarkers::Unavailable));
    }
    let current = |source: &Path, scope: &[InstanceId]| {
        editor.active.as_deref() == Some(source)
            && editor.occurrence == scope
            && editor.pending.is_none()
            && editor.error.is_none()
            && editor.recovery.is_none()
    };
    if let Some(attach) = &editor.assembly.attach
        && let Some(alignment) = &attach.mount_alignment
    {
        return Some(
            if current(&attach.source, &alignment.scope) && !alignment.adjustment_failed {
                MountMarkers::Reviewing {
                    revision: attach.revision,
                    fixed: (&attach.a, attach.frame_a),
                    moving: (&attach.b, attach.frame_b),
                }
            } else {
                MountMarkers::Unavailable
            },
        );
    }
    let named = editor.assembly.named.as_ref()?;
    let selection = named.mounts.as_ref()?;
    Some(if current(&selection.source, &selection.scope) {
        MountMarkers::Picking {
            revision: selection.revision,
            choices: &selection.choices,
            fixed: named.a,
            moving: named.b,
        }
    } else {
        MountMarkers::Unavailable
    })
}

pub(crate) fn has_changes(editor: &Editor) -> bool {
    editor.assembly.tentative.is_some()
        || editor.assembly.replacement.is_some()
        || editor.assembly.attach.is_some()
        || editor.assembly.named.is_some()
        || mount::has_changes(editor)
        || occurrence_has_changes(editor)
}

pub(crate) fn draft_status(editor: &Editor) -> Option<&'static str> {
    if let Some(draft) = &editor.assembly.tentative {
        return Some(draft.status());
    }
    if editor.assembly.replacement.is_some() {
        return Some("Component replacement · review");
    }
    if let Some(status) = editor
        .assembly
        .mount
        .as_ref()
        .and_then(mount::Draft::status)
    {
        return Some(status);
    }
    if selecting_placement_parent(editor) {
        return Some(if checking_fasteners(editor) {
            "Placement preview · checking STEP fasteners"
        } else {
            "Placement preview · choose an attachment parent"
        });
    }
    let attach = editor.assembly.attach.as_ref()?;
    Some(if attach.repick.is_some() {
        "Choosing attachment surfaces"
    } else if attach.fields.all_valid() {
        "Attachment preview · not applied"
    } else {
        "Editor draft invalid · source unchanged"
    })
}

fn checking_fasteners(editor: &Editor) -> bool {
    editor
        .assembly
        .named
        .as_ref()
        .and_then(|form| form.placement.as_ref())
        .is_some_and(placement_contact::Draft::checking_fasteners)
}

pub(crate) fn selecting_placement_parent(editor: &Editor) -> bool {
    editor
        .assembly
        .named
        .as_ref()
        .is_some_and(|form| form.placement.is_some())
}

pub fn preview_pose(editor: &Editor, address: &assembly::Address, pose: Pose) -> Pose {
    let edits = if !editor.mechanism.preview.is_empty() {
        &editor.mechanism.preview
    } else if let Some(attach) = &editor.assembly.attach {
        if attach.repick.is_some()
            || editor.active.as_ref() != Some(&attach.source)
            || attach
                .mount_alignment
                .as_ref()
                .is_some_and(|alignment| alignment.scope != editor.occurrence)
        {
            return pose;
        }
        &attach.preview
    } else {
        return pose;
    };
    let Some(doc) = editor.document() else {
        return pose;
    };
    for edit in edits {
        if let Edit::SetPose { id, pose: new } = edit {
            let old = if address.scope == editor.occurrence && address.object == *id {
                if let Definition::Assembly(c) = doc.definition() {
                    c.solids.iter().find(|s| s.id == *id).map(|s| s.pose)
                } else {
                    None
                }
            } else if address.scope.starts_with(&editor.occurrence)
                && address
                    .scope
                    .get(editor.occurrence.len())
                    .is_some_and(|child| child.as_str() == id.as_str())
            {
                doc.definition()
                    .children()
                    .iter()
                    .find(|c| c.id.as_str() == id.as_str())
                    .map(|c| c.pose)
            } else {
                None
            };
            if let Some(old) = old {
                return mechanics::compose(
                    mechanics::compose(*new, mechanics::source(mechanics::rigid(old).inverse())),
                    pose,
                );
            }
        }
    }
    pose
}

pub(crate) fn attachment_bodies(editor: &Editor) -> Vec<(String, Endpoint)> {
    let Some(graph) = &editor.graph else {
        return Vec::new();
    };
    body_choices(graph, &editor.occurrence)
        .into_iter()
        .filter(|(_, endpoint)| endpoint.child().is_some())
        .collect()
}

pub(crate) fn body_choices(graph: &Graph, scope: &[InstanceId]) -> Vec<(String, Endpoint)> {
    let prefix = format!("{} / ", graph.scope_name(scope));
    graph
        .bodies
        .keys()
        .filter_map(|address| {
            let endpoint = body_endpoint(scope, address)?;
            let name = &graph.names[address];
            Some((
                name.strip_prefix(&prefix).unwrap_or(name).to_owned(),
                endpoint,
            ))
        })
        .collect()
}
fn named_window(ctx: &egui::Context, editor: &mut Editor) {
    let Some(mut form) = editor.assembly.named.take() else {
        return;
    };
    let body_choices;
    let choices = if let Some(mounts) = &form.mounts {
        mounts.choices.as_slice()
    } else {
        body_choices = attachment_bodies(editor);
        body_choices.as_slice()
    };
    let (parents, children) = form.placement.as_ref().map_or((choices, choices), |draft| {
        (draft.parents.as_slice(), draft.children.as_slice())
    });
    let mounts = form.mounts.is_some();
    let placing = form.placement.is_some();
    let checking = form
        .placement
        .as_ref()
        .is_some_and(placement_contact::Draft::checking_fasteners);
    let mut open = true;
    let mut preview = false;
    let mut cancel = false;
    widgets::dialog::object_editor(
        ctx,
        if placing {
            "Attach at placement"
        } else if mounts {
            "Connect Mounts"
        } else {
            "Connect bodies"
        },
    )
    .route("assembly-editor")
    .id(egui::Id::new((
        if mounts {
            "connect-mounts"
        } else {
            "connect-bodies"
        },
        &editor.active,
    )))
    .open(&mut open)
    .show(ctx, |ui| {
        widgets::numeric::form_scope(ui, |ui| {
            widgets::dialog::body_with_footer(ui, "named-attachment-body", 104., |ui| {
                if checking {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Checking STEP fastener fit…");
                    });
                    return;
                }
                if let Some(draft) = &form.placement {
                    ui.weak(draft.reason);
                } else if mounts {
                    ui.weak("Review matches the moving Mount frame to the fixed Mount frame.");
                } else if choices.len() < 2 {
                    ui.colored_label(
                        theme::WARNING.color(),
                        "Add at least two bodies to connect them.",
                    );
                } else {
                    ui.weak("The attachment keeps both bodies in their current positions.");
                }
                let labels = if mounts {
                    ["Fixed Mount", "Moving Mount"]
                } else {
                    ["Parent body", "Attached body"]
                };
                let placeholders = if mounts {
                    ["Choose fixed Mount…", "Choose moving Mount…"]
                } else {
                    ["Choose parent body…", "Choose attached body…"]
                };
                for ((label, placeholder), (index, choices)) in labels
                    .into_iter()
                    .zip(placeholders)
                    .zip([(&mut form.a, parents), (&mut form.b, children)])
                {
                    let selected = choices
                        .get(*index)
                        .map_or(placeholder, |(name, _)| name.as_str());
                    widgets::form::choice(ui, label, label, selected, |ui| {
                        for (i, (name, _)) in choices.iter().enumerate() {
                            widgets::form::menu_choice(ui, index, i, name);
                        }
                    });
                }
                if let Some(e) = &form.error {
                    ui.colored_label(theme::ERROR.color(), e);
                }
            });
            let pair = parents.get(form.a).zip(children.get(form.b));
            let different_children = pair.is_some_and(|(a, b)| a.1.child() != b.1.child());
            if !placing && pair.is_some() && !different_children {
                ui.colored_label(
                    theme::WARNING.color(),
                    if mounts {
                        "Choose Mounts on different Components."
                    } else {
                        "Choose bodies on different Component occurrences."
                    },
                );
            }
            let actions = widgets::dialog::Footer {
                accept: if checking {
                    ""
                } else if placing {
                    "Place and attach"
                } else if mounts {
                    "Review Mount Alignment"
                } else {
                    "Review attachment"
                },
                enabled: !checking && pair.is_some() && (placing || different_children),
                dismiss: "Cancel",
                remove: None,
            }
            .show(ui);
            preview = actions.accept;
            cancel = actions.dismiss;
        });
    });
    if preview {
        let result = parents
            .get(form.a)
            .zip(children.get(form.b))
            .ok_or_else(|| {
                if mounts {
                    "Choose both Mounts"
                } else {
                    "Choose both attachment bodies"
                }
                .to_owned()
            })
            .and_then(|(a, b)| match (&form.mounts, &form.placement) {
                (Some(mounts), _) => {
                    match_mount_frames(editor, mounts, a.1.clone(), b.1.clone()).map(Some)
                }
                (None, Some(draft)) => draft
                    .commit(editor, a.1.clone(), b.1.clone(), AttachmentMethod::Explicit)
                    .map(|()| None),
                (None, None) => {
                    attachment_at_current_pose(editor, a.1.clone(), b.1.clone()).map(Some)
                }
            });
        match result {
            Ok(attach) => {
                editor.assembly.attach = attach;
                editor.revision = editor.revision.wrapping_add(1);
                return;
            }
            Err(e) => form.error = Some(e),
        }
    }
    if open && !cancel {
        editor.assembly.named = Some(form);
    } else if placing {
        editor.revision = editor.revision.wrapping_add(1);
    }
}

/// Capture coincident attachment frames for two currently disconnected physical bodies.
pub(crate) fn rigid_frames_at_current_pose(
    graph: &Graph,
    scope: &[InstanceId],
    parent: &Endpoint,
    attached: &Endpoint,
) -> Result<(Pose, Pose), String> {
    let parent = graph.endpoint(scope, parent)?;
    let attached = graph.endpoint(scope, attached)?;
    attachment_group(graph, scope, &attached.body, &parent.body)?;
    Ok((
        mechanics::relative(graph.world(&parent)?, graph.world(&attached)?),
        Pose::default(),
    ))
}

fn attachment_at_current_pose(editor: &Editor, a: Endpoint, b: Endpoint) -> Result<Attach, String> {
    let graph = editor.graph.as_ref().ok_or("Unresolved mechanism")?;
    let (frame_a, frame_b) = rigid_frames_at_current_pose(graph, &editor.occurrence, &a, &b)?;
    Ok(Attach {
        source: editor.active.clone().ok_or("The authoring source closed")?,
        revision: editor.authoring_digest()?,
        a,
        b,
        frame_a,
        frame_b,
        base_frame_a: frame_a,
        adjustment_axis: [0., 0., 1.],
        flip: false,
        twist: 0.,
        fields: Default::default(),
        preview: Vec::new(),
        collide: false,
        error: None,
        overlap: None,
        review: None,
        repick: None,
        frame_on_open: true,
        mount_alignment: None,
        manipulator: FrameManipulator::default(),
    })
}

fn match_mount_frames(
    editor: &Editor,
    selection: &MountSelection,
    fixed: Endpoint,
    moving: Endpoint,
) -> Result<Attach, String> {
    let (Endpoint::Mount { child: a, .. }, Endpoint::Mount { child: b, .. }) = (&fixed, &moving)
    else {
        return Err("Choose a fixed and moving Mount.".into());
    };
    if a == b {
        return Err("Choose Mounts on different Components.".into());
    }
    if editor.active.as_ref() != Some(&selection.source) || editor.occurrence != selection.scope {
        return Err("The owning assembly changed. Cancel and choose Mounts again.".into());
    }
    let mut attach = attachment_at_current_pose(editor, fixed, moving)?;
    if attach.revision != selection.revision {
        return Err("Source or geometry changed. Cancel and choose Mounts again.".into());
    }
    attach.mount_alignment = Some(MountAlignment {
        scope: selection.scope.clone(),
        adjustment_failed: false,
    });
    attach.base_frame_a = Pose::default();
    adjust_attachment(editor, &mut attach)?;
    Ok(attach)
}

pub(crate) fn can_connect_mounts(editor: &Editor) -> bool {
    mount::can_connect(editor)
}

pub(crate) fn can_attach_at_current_positions(editor: &Editor) -> bool {
    if !editor.document().is_some_and(|document| {
        document.kind() == Kind::System || document.is_composite_component()
    }) {
        return false;
    }
    let Some(graph) = &editor.graph else {
        return false;
    };
    if !graph.assembly_disconnected(&editor.occurrence) {
        return false;
    }
    let mut children = graph.bodies.keys().filter_map(|body| {
        body.scope
            .strip_prefix(editor.occurrence.as_slice())?
            .first()
    });
    let Some(first) = children.next() else {
        return false;
    };
    children.any(|child| child != first)
}

pub(crate) fn current_positions_menu(ui: &mut egui::Ui, editor: &mut Editor) {
    if !can_attach_at_current_positions(editor) {
        return;
    }
    let available = editor.editable()
        && !editor.edit_in_progress_except_occurrence_inspection()
        && !occurrence_has_changes(editor);
    let help = if occurrence_has_changes(editor) {
        "Apply or cancel the changes in the occurrence editor first."
    } else {
        "Choose two bodies to attach. Both parts keep their position and rotation."
    };
    if widgets::submenu::command(
        ui,
        Icon::Connect,
        "Attach at current positions…",
        "",
        available,
        help,
    ) {
        named_connection(editor);
        ui.close();
    }
}

pub(crate) fn connections_menu(ui: &mut egui::Ui, editor: &mut Editor) {
    current_positions_menu(ui, editor);
    if can_connect_mounts(editor) {
        connect_mounts_menu(ui, editor);
    }
}

pub(crate) fn connect_mounts_menu(ui: &mut egui::Ui, editor: &mut Editor) {
    let enabled = editor.editable()
        && !editor.edit_in_progress()
        && !crate::workbench::object_editor::has_draft(editor)
        && !crate::workbench::spatial::has_draft(editor)
        && can_connect_mounts(editor);
    if widgets::action(ui, "Connect Mounts", widgets::Action::Ordinary, enabled).clicked() {
        match begin_mount_selection(editor) {
            Ok(()) => {}
            Err(error) => editor.fail(error),
        }
        ui.close();
    }
}

fn begin_mount_selection(editor: &mut Editor) -> Result<(), String> {
    let mounts = MountSelection {
        source: editor.active.clone().ok_or("The authoring source closed")?,
        scope: editor.occurrence.clone(),
        revision: editor.authoring_digest()?,
        choices: mount::connection_choices(editor),
    };
    crate::workbench::restore_work_area_for_panel(editor, "assembly-editor");
    editor.assembly.named = Some(Named {
        a: usize::MAX,
        b: usize::MAX,
        mounts: Some(mounts),
        ..Default::default()
    });
    editor.revision = editor.revision.wrapping_add(1);
    Ok(())
}

/// Narrow authoring entries shared by Structure and the point-to-point Connect tool.
pub(crate) fn create_internal_component(editor: &mut Editor) {
    if let Err(error) = design::begin_new(editor) {
        editor.fail(error);
    }
}
pub(crate) fn use_existing(editor: &mut Editor) {
    if crate::construction::has_draft(editor)
        || crate::mechanism_edit::has_draft(editor)
        || crate::integration_ui::has_draft(editor)
        || crate::scene_ui::has_draft(editor)
    {
        editor.fail("Apply or cancel the current draft before using another definition".into());
        return;
    }
    crate::construction::cancel(editor);
    crate::mechanism_edit::cancel(editor);
    crate::integration_ui::cancel(editor);
    crate::workbench::spatial::cancel(editor);
    let Some((source, document)) = editor.active.clone().zip(editor.document()) else {
        return;
    };
    editor.assembly.picker = Some(ReferencePicker {
        source,
        scope: editor.occurrence.clone(),
        revision: document.digest(),
        job: crate::dialogs::pick_file(
            if document.kind().is_assembly() {
                "Choose an existing Component"
            } else {
                "Choose a Component, System or Project"
            },
            "Phoxal root XML",
            &["xml"],
        ),
    });
}

pub(crate) fn can_use_project_component(editor: &Editor) -> bool {
    project_picker::available(editor)
}

pub(crate) fn use_project_component(editor: &mut Editor) {
    project_picker::open(editor);
}

pub(crate) fn can_replace_project_component(editor: &Editor, child: &InstanceId) -> bool {
    project_picker::can_replace(editor, child)
}

pub(crate) fn replace_project_component(editor: &mut Editor, child: &InstanceId) {
    project_picker::replace(editor, child);
}

pub(crate) fn choosing_project_component(editor: &Editor) -> bool {
    editor.assembly.project_picker.is_some()
}
pub(crate) fn placement_graph(editor: &Editor) -> Option<&Graph> {
    if let Some(graph) = placement::tentative::graph(editor) {
        return Some(graph);
    }
    editor
        .assembly
        .named
        .as_ref()
        .and_then(|form| form.placement.as_ref())
        .map(|draft| &draft.graph)
}
pub(crate) fn placing_reference(editor: &Editor) -> bool {
    tentative_active(editor)
}
pub(crate) fn placement_child(editor: &Editor) -> Option<&InstanceId> {
    placement::tentative::child(editor)
}
pub(crate) fn placement_kind(editor: &Editor) -> Option<Kind> {
    editor
        .assembly
        .tentative
        .as_ref()
        .map(placement::tentative::Draft::kind)
}
pub(crate) fn placement_assets(editor: &Editor) -> Option<&crate::assets::Prepared> {
    placement::tentative::assets(editor)
}
pub(crate) fn tentative_active(editor: &Editor) -> bool {
    editor.assembly.tentative.is_some()
}
pub(crate) fn tentative_pose(editor: &Editor) -> Option<Pose> {
    placement::tentative::pose(editor)
}
pub(crate) fn tentative_tool(editor: &Editor) -> Option<PlacementTool> {
    placement::tentative::tool(editor)
}
pub(crate) fn preview_tentative_pose(editor: &Editor, pose: Pose) -> Result<Graph, String> {
    placement::tentative::preview_pose(editor, pose)
}
pub(crate) fn set_tentative_pose(editor: &mut Editor, pose: Pose) -> Result<(), String> {
    placement::tentative::set_pose(editor, pose)
}
pub(crate) fn escape_placement(editor: &mut Editor) -> bool {
    placement::tentative::cancel(editor)
        || replacement::cancel(editor)
        || editor.assembly.project_picker.take().is_some()
        || cancel_surface_repick(editor)
}
pub(crate) fn named_connection(editor: &mut Editor) {
    if editor.edit_in_progress_except_occurrence_inspection() || occurrence_has_changes(editor) {
        editor.fail("Apply or cancel the current editor draft before connecting objects".into());
        return;
    }
    crate::construction::cancel(editor);
    crate::mechanism_edit::cancel(editor);
    crate::integration_ui::cancel(editor);
    dismiss_clean_occurrence(editor);
    crate::workbench::restore_work_area_for_panel(editor, "assembly-editor");
    editor.assembly.named = Some(Named {
        a: usize::MAX,
        b: usize::MAX,
        ..Default::default()
    });
}
pub(crate) fn connect_surfaces(
    editor: &mut Editor,
    a: &crate::viewport::SurfaceHit,
    b: &crate::viewport::SurfaceHit,
) -> Result<(), String> {
    editor.assembly.attach = Some(connection(editor, a, b)?);
    editor.revision += 1;
    Ok(())
}

pub(crate) fn use_catalog(editor: &mut Editor, path: PathBuf) -> Result<(), String> {
    if !editor.editable() || editor.has_editor_draft() {
        return Err("Finish the current source task before using a Library definition".into());
    }
    placement::begin_review(editor, path)
}

pub(crate) fn use_project_component_reference(
    editor: &mut Editor,
    path: PathBuf,
    alias: Option<InstanceId>,
    manifest: PathBuf,
    project_revision: phoxal::model::identity::SourceDigest,
    target_revision: phoxal::model::identity::SourceDigest,
) -> Result<(), String> {
    if !editor.editable() || editor.has_editor_draft() {
        return Err("Finish the current source task before using a Library definition".into());
    }
    placement::begin_project_review(
        editor,
        path,
        alias,
        manifest,
        project_revision,
        target_revision,
    )
}

#[cfg(test)]
mod qualification {
    use super::*;
    fn task_editor() -> (tempfile::TempDir, Editor) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("child.xml"), r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Module"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><mount id="socket" body="body" position="0.05 0 0"/><mount id="plug" body="body" position="-0.05 0 0"/><primary body="body"/></component>"#).unwrap();
        let path = dir.path().join("system.xml");
        std::fs::write(&path,r#"<system schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Nested assembly"><include id="left" ownership="owned" path="child.xml"/><include id="right" ownership="owned" path="child.xml" position="0.2 0 0"/><primary child="left"/></system>"#).unwrap();
        (
            dir,
            Editor::testing(crate::documents::DocumentSession::open(path).unwrap()),
        )
    }

    #[test]
    fn replacing_attachment_surfaces_preserves_contact_and_leaves_source_untouched() {
        let (_dir, mut editor) = task_editor();
        let source = editor.authoring_digest().unwrap();
        let surface = |child, position| crate::viewport::SurfaceHit {
            id: ObjectId::new(child).unwrap(),
            body: assembly::Address {
                scope: vec![InstanceId::new(child).unwrap()],
                object: ObjectId::new("body").unwrap(),
            },
            position,
            normal: [0., 0., 1.],
        };
        let left = surface("left", [0., 0., 0.05]);
        let right = surface("right", [0.2, 0., 0.05]);
        connect_surfaces(&mut editor, &left, &right).unwrap();
        let pair = attachment_pair(&editor, editor.assembly.attach.as_ref().unwrap()).unwrap();
        assert_eq!(pair, [left.body.clone(), right.body.clone()]);
        let draft = editor.assembly.attach.as_mut().unwrap();
        draft.collide = true;
        draft.repick = Some(SurfaceRepick::new(pair.clone()));
        let original_frame = draft.frame_a;
        let new_left = || surface("left", [0.02, 0., 0.05]);

        pick_attachment_surface(&mut editor, surface("right", [0.2, 0., 0.05]));
        assert_eq!(surface_repick_target(&editor), Some(&left.body));
        assert!(surface_repick_fixed(&editor).is_none());
        assert!(
            surface_pick_guidance(&editor)
                .unwrap()
                .starts_with("1 of 2")
        );
        pick_attachment_surface(&mut editor, new_left());
        assert_eq!(surface_repick_target(&editor), Some(&right.body));
        assert_eq!(
            surface_repick_fixed(&editor).unwrap().position,
            new_left().position
        );
        assert!(
            surface_pick_guidance(&editor)
                .unwrap()
                .starts_with("2 of 2")
        );
        assert!(escape_placement(&mut editor));
        assert!(surface_repick_target(&editor).is_none());
        assert!(surface_repick_fixed(&editor).is_none());
        let draft = editor.assembly.attach.as_mut().unwrap();
        assert_eq!(draft.frame_a, original_frame);
        assert!(draft.collide);
        assert!(draft.repick.is_none());

        draft.repick = Some(SurfaceRepick::new(pair));
        pick_attachment_surface(&mut editor, new_left());
        pick_attachment_surface(&mut editor, right);
        let draft = editor.assembly.attach.as_ref().unwrap();
        assert_eq!(draft.frame_a.position, [0.02, 0., 0.05]);
        assert!(draft.collide);
        assert!(draft.repick.is_none());
        assert_eq!(editor.authoring_digest().unwrap(), source);
    }

    #[test]
    fn connecting_bodies_from_the_list_preserves_the_current_gap() {
        let (_dir, mut editor) = task_editor();
        let body = |child| Endpoint::Body {
            path: vec![InstanceId::new(child).unwrap()],
            solid: ObjectId::new("body").unwrap(),
        };
        let graph = editor.graph.as_ref().unwrap();
        let left = graph.endpoint(&[], &body("left")).unwrap();
        let right = graph.endpoint(&[], &body("right")).unwrap();
        let expected = graph.world(&right).unwrap();
        let draft = attachment_at_current_pose(&editor, body("left"), body("right")).unwrap();
        assert!(draft.preview.is_empty());
        assert_eq!(
            mechanics::compose(graph.world(&left).unwrap(), draft.frame_a),
            expected
        );
        let attachment = Attachment {
            id: ObjectId::new("body_link").unwrap(),
            a: draft.a,
            b: draft.b,
            frame_a: draft.frame_a,
            frame_b: draft.frame_b,
            collide: false,
            geometry_a: None,
            method: AttachmentMethod::Explicit,
            geometry_b: None,
        };
        editor.apply(&[Edit::AddAttachment(attachment)]).unwrap();
        let graph = editor.graph.as_ref().unwrap();
        assert_eq!(graph.world(&right).unwrap(), expected);
        assert_eq!(
            graph
                .constraints
                .iter()
                .find(|constraint| constraint.address.object.as_str() == "body_link")
                .unwrap()
                .b,
            right.body
        );
    }

    #[test]
    fn mount_alignment_cannot_reuse_choices_after_the_source_changes() {
        let (_dir, mut editor) = task_editor();
        begin_mount_selection(&mut editor).unwrap();
        let selection = editor.assembly.named.take().unwrap().mounts.unwrap();
        let endpoint = |child, mount| Endpoint::Mount {
            child: InstanceId::new(child).unwrap(),
            mount: ObjectId::new(mount).unwrap(),
        };
        let fixed = endpoint("left", "socket");
        let moving = endpoint("right", "plug");
        assert_eq!(selection.choices.len(), 4);
        assert!(selection.choices.iter().any(|(_, point)| point == &fixed));
        assert!(selection.choices.iter().any(|(_, point)| point == &moving));
        let draft = match_mount_frames(&editor, &selection, fixed.clone(), moving.clone()).unwrap();
        assert!(!draft.preview.is_empty());
        assert_eq!(editor.authoring_digest().unwrap(), selection.revision);

        editor
            .apply(&[Edit::Rename {
                id: ObjectId::new("right").unwrap(),
                label: "Renamed module".into(),
            }])
            .unwrap();
        assert!(!attachment_source_current(&editor, &draft).unwrap());
        assert!(
            match_mount_frames(&editor, &selection, fixed, moving)
                .err()
                .unwrap()
                .contains("Source or geometry changed")
        );
    }

    #[test]
    fn native_placement_retains_but_does_not_render_its_occurrence_parent() {
        let (dir, mut editor) = task_editor();
        occurrence_properties(&mut editor, &ObjectId::new("left").unwrap());
        placement::begin_review(&mut editor, dir.path().join("child.xml")).unwrap();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        crate::ui::panels::install(&ctx, &editor.preferences.panel_layouts);
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("native-tool-window"), true);
            d.insert_temp(
                egui::Id::new("native-utility-route"),
                "assembly-editor".to_owned(),
            );
        });
        for _ in 0..2 {
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(560., 620.),
                    )),
                    ..Default::default()
                },
                |ui| {
                    crate::workbench::native_dialogs(
                        ui.ctx(),
                        &mut editor,
                        &mut bevy_egui::EguiClipboard::default(),
                    );
                },
            );
            let nodes = &output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes;
            let placement_visible = nodes
                .iter()
                .any(|(_, n)| n.label() == Some("Place Component"));
            let parent_visible = nodes
                .iter()
                .any(|(_, n)| matches!(n.label(), Some("Open Component" | "Remove")));
            output.drop_without_applying_deltas();
            assert!(placement_visible);
            assert!(
                !parent_visible,
                "The saved parent must not be drawn inside its native child task"
            );
        }
        assert_eq!(editing(&editor).unwrap().as_str(), "left");
        assert!(escape_placement(&mut editor));
        assert_eq!(editing(&editor).unwrap().as_str(), "left");
    }

    #[test]
    fn attachment_flip_twist_preview_is_inert_and_commits_the_whole_group_in_one_undo() {
        use crate::assembly::Address;
        let (dir, mut editor) = task_editor();
        let before = editor.document().unwrap().source().to_owned();
        let child_before = std::fs::read(dir.path().join("child.xml")).unwrap();
        let hit = |child: &str, x: f64, normal| crate::viewport::SurfaceHit {
            body: Address {
                scope: vec![InstanceId::new(child).unwrap()],
                object: ObjectId::new("body").unwrap(),
            },
            id: ObjectId::new(child).unwrap(),
            position: [x, 0., 0.],
            normal,
        };
        let mut attach = connection(
            &editor,
            &hit("left", 0.05, [1., 0., 0.]),
            &hit("right", 0.15, [-1., 0., 0.]),
        )
        .unwrap();
        attach.twist = std::f64::consts::FRAC_PI_2;
        attach.flip = true;
        adjust_attachment(&editor, &mut attach).unwrap();
        assert_eq!(editor.document().unwrap().source(), before);
        assert!(
            attach.review.is_none(),
            "orientation must be reviewed again"
        );
        let mut edits = attach.preview.clone();
        edits.push(Edit::AddAttachment(Attachment {
            id: ObjectId::new("join").unwrap(),
            a: attach.a,
            b: attach.b,
            frame_a: attach.frame_a,
            frame_b: attach.frame_b,
            collide: false,
            geometry_a: None,
            method: AttachmentMethod::Explicit,
            geometry_b: None,
        }));
        editor.apply(&edits).unwrap();
        let graph = editor.graph.as_ref().unwrap();
        let Definition::Assembly(component) = editor.document().unwrap().definition().clone()
        else {
            panic!()
        };
        let joint = &component.integration.attachments[0];
        let a = mechanics::compose(
            graph
                .world(&graph.endpoint(&[], &joint.a).unwrap())
                .unwrap(),
            joint.frame_a,
        );
        let b = mechanics::compose(
            graph
                .world(&graph.endpoint(&[], &joint.b).unwrap())
                .unwrap(),
            joint.frame_b,
        );
        assert!((DVec3::from_array(a.position) - DVec3::from_array(b.position)).length() < 1e-12);
        assert!(DQuat::from_array(a.rotation).angle_between(DQuat::from_array(b.rotation)) < 1e-10);
        assert_eq!(
            std::fs::read(dir.path().join("child.xml")).unwrap(),
            child_before
        );
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().source(), before);
        assert!(!editor.session.as_mut().unwrap().undo().unwrap());
    }

    #[test]
    fn attachment_task_protects_its_unapplied_parameters_from_independent_source_changes() {
        let (_dir, mut editor) = task_editor();
        let before = editor.document().unwrap().digest();
        named_connection(&mut editor);
        assert!(crate::construction::has_draft(&editor));
        assert!(
            editor
                .apply(&[Edit::Rename {
                    id: ObjectId::new("left").unwrap(),
                    label: "Changed".into()
                }])
                .unwrap_err()
                .contains("draft")
        );
        assert!(
            editor
                .enter(&InstanceId::new("left").unwrap())
                .unwrap_err()
                .contains("draft")
        );
        assert_eq!(editor.document().unwrap().digest(), before);
        assert!(
            editor.assembly.named.is_some(),
            "refusals must preserve the pending connection"
        );
        cancel(&mut editor);
        assert!(!crate::construction::has_draft(&editor));
        editor
            .apply(&[Edit::Rename {
                id: ObjectId::new("left").unwrap(),
                label: "Changed".into(),
            }])
            .unwrap();
        assert_ne!(editor.document().unwrap().digest(), before);
    }

    #[test]
    fn named_and_long_attachment_tasks_leave_document_tools_and_actions_visible() {
        for preview in [false, true] {
            let (_dir, mut editor) = task_editor();
            let left = "Left drive with an intentionally long occurrence name";
            let right = "Right drive with another intentionally long occurrence name";
            if preview {
                editor
                    .apply(&[
                        Edit::Rename {
                            id: ObjectId::new("left").unwrap(),
                            label: left.into(),
                        },
                        Edit::Rename {
                            id: ObjectId::new("right").unwrap(),
                            label: right.into(),
                        },
                    ])
                    .unwrap();
                editor.assembly.attach = Some(Attach {
                    source: editor.active.clone().unwrap(), revision: editor.authoring_digest().unwrap(),
                    a: Endpoint::Body { path: vec![InstanceId::new("left").unwrap()], solid: ObjectId::new("body").unwrap() }, b: Endpoint::Body { path: vec![InstanceId::new("right").unwrap()], solid: ObjectId::new("body").unwrap() },
                    frame_a: Pose::default(), frame_b: Pose::default(), base_frame_a:Pose::default(), adjustment_axis:[0.,0.,1.], flip:false, twist:0., fields:Default::default(), preview: vec![], collide: false, error: None,
                    overlap: None, review: Some(AttachmentReview { warnings: (0..30).map(|i|format!("Body pair {i}: overlap needs review before attaching this System.")).collect(), ..AttachmentReview::default() }), repick: None, frame_on_open: false, mount_alignment: None, manipulator: FrameManipulator::default(),
                });
            } else {
                named_connection(&mut editor);
            }
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            let draw = |editor: &mut Editor| {
                ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1280., 720.),
                        )),
                        ..Default::default()
                    },
                    |ui| show(ui.ctx(), editor),
                )
            };
            draw(&mut editor).drop_without_applying_deltas();
            let output = draw(&mut editor);
            let labels: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|s| {
                    if let egui::Shape::Text(t) = &s.shape {
                        Some((
                            t.galley.job.text.clone(),
                            egui::Rect::from_min_size(t.pos, t.galley.size()),
                            s.clip_rect,
                        ))
                    } else {
                        None
                    }
                })
                .collect();
            for label in [
                if preview {
                    "Review attachment"
                } else {
                    "Connect bodies"
                },
                if preview {
                    "Apply attachment"
                } else {
                    "Review attachment"
                },
                "Cancel",
            ] {
                let (_, rect, clip) = labels
                    .iter()
                    .find(|(s, _, _)| s == label)
                    .unwrap_or_else(|| panic!("missing {label}: {labels:?}"));
                assert!(
                    rect.top() >= 96. && rect.bottom() <= 708. && clip.contains_rect(*rect),
                    "clipped {label}: {rect:?} {clip:?}"
                );
            }
            output.drop_without_applying_deltas();
        }
    }

    #[test]
    fn invalid_attachment_twist_is_distinct_from_valid_source_and_cancel_keeps_the_owner() {
        use crate::assembly::Address;
        let (_dir, mut editor) = task_editor();
        let before = editor.document().unwrap().digest();
        let hit = |child: &str, x: f64, normal| crate::viewport::SurfaceHit {
            body: Address {
                scope: vec![InstanceId::new(child).unwrap()],
                object: ObjectId::new("body").unwrap(),
            },
            id: ObjectId::new(child).unwrap(),
            position: [x, 0., 0.],
            normal,
        };
        let attach = connection(
            &editor,
            &hit("left", 0.05, [1., 0., 0.]),
            &hit("right", 0.15, [-1., 0., 0.]),
        )
        .unwrap();
        editor.assembly.attach = Some(attach);
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        let draw = |editor: &mut Editor, events| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280., 720.),
                    )),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    crate::workbench::show(
                        ui.ctx(),
                        editor,
                        &mut bevy_egui::EguiClipboard::default(),
                    )
                },
            )
        };
        draw(&mut editor, vec![]).drop_without_applying_deltas();
        let output = draw(&mut editor, vec![]);
        let point = output
            .platform_output
            .accesskit_update
            .as_ref()
            .and_then(|update| {
                update.nodes.iter().find_map(|(_, node)| {
                    if node.label() != Some("Twist around the attachment axis") {
                        return None;
                    }
                    let bounds = node.bounds()?;
                    Some(egui::pos2(
                        ((bounds.x0 + bounds.x1) / 2.) as f32,
                        ((bounds.y0 + bounds.y1) / 2.) as f32,
                    ))
                })
            });
        output.drop_without_applying_deltas();
        let point = point.expect("the actual Twist field is visible");
        for pressed in [true, false] {
            draw(
                &mut editor,
                vec![
                    egui::Event::PointerMoved(point),
                    egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            )
            .drop_without_applying_deltas();
        }
        draw(
            &mut editor,
            vec![
                egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                },
                egui::Event::Text("pi /".into()),
            ],
        )
        .drop_without_applying_deltas();
        let output = draw(&mut editor, vec![]);
        let text = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>();
        output.drop_without_applying_deltas();
        let text = text.iter().map(String::as_str).collect::<Vec<_>>();
        assert!(text.contains(&"Editor draft invalid · source unchanged"));
        assert!(!text.contains(&"Source valid"));
        assert!(text.contains(&"pi /"));
        assert_eq!(editor.document().unwrap().digest(), before);
        cancel(&mut editor);
        assert!(draft_status(&editor).is_none());
        assert_eq!(editor.document().unwrap().digest(), before);
    }

    #[test]
    fn removing_a_scene_occurrence_preserves_the_other_occurrence_and_its_source() {
        let directory = tempfile::tempdir().unwrap();
        let uid = |n| DefinitionUid::from_bytes([n; 16]).unwrap();
        std::fs::write(directory.path().join("nested.xml"),format!(r#"<component schema="1" uid="{}" name="Nested instrument"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/></component>"#,uid(196))).unwrap();
        let part = directory.path().join("part.xml");
        std::fs::write(&part,format!(r#"<system schema="1" uid="{}" name="Instrument"><include id="base" ownership="owned" path="nested.xml"/><primary child="base"/>
<include id="child" ownership="owned" path="nested.xml" position="0.2 0 0"/>
<attachment id="nested_mount" a="base.solid:body" b="child.solid:body" frame_a="0.2 0 0"/></system>"#,uid(194))).unwrap();
        let before_part = std::fs::read(&part).unwrap();
        let scene = directory.path().join("scene.xml");
        std::fs::write(
            &scene,
            format!(
                r#"<scene schema="1" uid="{}" name="Independent objects">
<include id="left" ownership="owned" path="part.xml"/>
<include id="left_extra" ownership="owned" path="part.xml" position="1 0 0"/>
</scene>"#,
                uid(195)
            ),
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(&scene).unwrap());
        let before = editor.document().unwrap().source().to_owned();
        remove(&mut editor, ObjectId::new("left").unwrap()).unwrap();
        let Definition::Scene(current) = editor.document().unwrap().definition().clone() else {
            panic!()
        };
        assert_eq!(current.occurrences.len(), 1);
        assert_eq!(current.occurrences[0].id.as_str(), "left_extra");
        assert_eq!(std::fs::read(&part).unwrap(), before_part);
        editor.session.as_mut().unwrap().undo().unwrap();
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().source(), before);
        editor.session.as_mut().unwrap().redo().unwrap();
        editor.refresh().unwrap();
        let Definition::Scene(current) = editor.document().unwrap().definition().clone() else {
            panic!()
        };
        assert_eq!(current.occurrences.len(), 1);
        assert_eq!(current.occurrences[0].id.as_str(), "left_extra");
        editor.resolved.as_ref().unwrap().require_valid().unwrap();
    }
    #[test]
    fn removing_an_attached_occurrence_cleans_only_its_owner_relations_and_is_one_undo() {
        let (_directory, mut editor) = Editor::testing_rover();
        let root = editor.session.as_ref().unwrap().package.clone();
        let original = editor.document().unwrap();
        let before = original.source().to_owned();
        let host = original
            .definition()
            .integration()
            .unwrap()
            .system_host
            .clone()
            .unwrap();
        let drive = root.join("components/drive/component.xml");
        let drive_bytes = std::fs::read(&drive).unwrap();
        remove(&mut editor, ObjectId::new("left").unwrap()).unwrap();
        let doc = editor.document().unwrap();
        assert!(
            doc.is_valid(),
            "removing an attached occurrence must retain valid parent source: {:?}",
            doc.issues()
        );
        let integration = doc.definition().integration().unwrap();
        assert_eq!(integration.children.len(), 3);
        assert_eq!(
            integration
                .attachments
                .iter()
                .map(|attachment| attachment.id.as_str())
                .collect::<Vec<_>>(),
            ["electronics_to_chassis", "right_to_chassis"]
        );
        assert_eq!(integration.system_host.as_ref(), Some(&host));
        editor.resolved.as_ref().unwrap().require_valid().unwrap();
        editor.graph.as_ref().unwrap().require_valid().unwrap();
        assert_eq!(
            std::fs::read(&drive).unwrap(),
            drive_bytes,
            "shared definition bytes are outside the removal transaction"
        );
        editor.session.as_mut().unwrap().undo().unwrap();
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().source(), before);
        editor.session.as_mut().unwrap().redo().unwrap();
        editor.refresh().unwrap();
        editor.resolved.as_ref().unwrap().require_valid().unwrap();
        editor.graph.as_ref().unwrap().require_valid().unwrap();
    }
    #[test]
    fn removing_the_host_occurrence_clears_its_selection_without_retargeting_the_primary() {
        let temp = tempfile::tempdir().unwrap();
        let uid = |n| DefinitionUid::from_bytes([n; 16]).unwrap();
        let child = temp.path().join("child.xml");
        std::fs::write(&child,format!(r#"<component schema="1" uid="{}" name="Unit"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/>
<computing id="cpu" body="body" profile="phoxal.virtual.v1"/>
</component>"#,uid(183))).unwrap();
        let entry = temp.path().join("system.xml");
        std::fs::write(&entry,format!(r#"<system schema="1" uid="{}" name="Wrapper"><include id="left" ownership="owned" path="child.xml"/><include id="right" ownership="owned" path="child.xml" position="0.1 0 0"/>
<primary child="left"/>
<attachment id="connection" a="left.solid:body" b="right.solid:body" frame_a="0.05 0 0" frame_b="-0.05 0 0"/>
<host component="left" computing="cpu"/>
</system>"#,uid(184))).unwrap();
        let session = crate::documents::DocumentSession::open(&entry).unwrap();
        let before = session.root().source().to_owned();
        let child_before = std::fs::read(&child).unwrap();
        let mut editor = Editor::testing(session);
        remove(&mut editor, ObjectId::new("left").unwrap()).unwrap();
        let doc = editor.document().unwrap();
        assert!(doc.is_valid(), "{:?}", doc.issues());
        let Definition::Assembly(component) = doc.definition() else {
            panic!()
        };
        assert_eq!(
            component.primary, None,
            "removing the primary child must not silently choose a different one"
        );
        assert!(component.integration.attachments.is_empty());
        assert!(component.integration.assignments.is_empty());
        assert!(component.integration.requirements.is_empty());
        assert!(component.integration.providers.is_empty());
        assert!(component.integration.system_host.is_none());
        assert_eq!(component.integration.children.len(), 1);
        assert_eq!(component.integration.children[0].id.as_str(), "right");
        assert_eq!(
            component.integration.children[0].pose.position,
            [0.1, 0., 0.]
        );
        assert_eq!(std::fs::read(&child).unwrap(), child_before);
        editor.session.as_mut().unwrap().undo().unwrap();
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().source(), before);
        editor.session.as_mut().unwrap().redo().unwrap();
        editor.refresh().unwrap();
        assert!(editor.document().unwrap().is_valid());
    }
    #[test]
    fn a_blank_assembly_can_design_and_test_a_component_before_its_first_save() {
        let directory = tempfile::tempdir().unwrap();
        let session = crate::documents::DocumentSession::create(
            directory.path(),
            Kind::System,
            DefinitionUid::from_bytes([93; 16]).unwrap(),
            "New assembly",
        )
        .unwrap();
        let entry = session.entry.clone();
        let mut editor = Editor::testing(session);

        design::begin_new(&mut editor).unwrap();
        let component = editor.active.clone().unwrap();
        assert_eq!(editor.document().unwrap().header().name, "Component 1");
        let body = crate::construction::new_solid(Geometry::Box([0.1; 3]));
        let primary = Primary::Body(body.id.clone());
        editor
            .apply(&[Edit::AddSolid(body), Edit::SetPrimary(primary)])
            .unwrap();
        design::finish(&mut editor).unwrap();
        assert_eq!(editor.active.as_ref(), Some(&entry));
        assert!(!entry.exists() && !component.exists());

        editor.request(crate::app::Intent::OpenSimulationPreview);
        assert!(
            editor.pending.is_none(),
            "opening Test must not request a save"
        );
        assert!(editor.error.is_none(), "{:?}", editor.error);
        let preview = editor.active.clone().unwrap();
        let candidate = crate::run::Prepared::capture(&preview, &AtomicBool::new(false)).unwrap();
        let mut simulation =
            crate::run::Simulation::new(candidate, phoxal::model::identity::RunGeneration::INITIAL)
                .unwrap();
        simulation.step().unwrap();
        assert_eq!(simulation.observation().poses.len(), 1);
        assert!(!entry.exists() && !component.exists());
        editor.request(crate::app::Intent::ReturnFromTry);
        assert_eq!(editor.active.as_ref(), Some(&entry));
        assert!(editor.session.as_ref().unwrap().has_undo());
        assert_eq!(editor.document().unwrap().definition().children().len(), 1);
        editor.request(crate::app::Intent::ReturnToScene);
        assert!(editor.pending.is_none());
        assert_eq!(editor.active.as_ref(), Some(&preview));
        assert!(!entry.exists() && !component.exists());
    }

    #[test]
    fn designing_a_component_keeps_the_assembly_unchanged_until_finished() {
        let directory = tempfile::tempdir().unwrap();
        let mut session = crate::documents::DocumentSession::create(
            directory.path(),
            Kind::System,
            DefinitionUid::from_bytes([92; 16]).unwrap(),
            "Machine",
        )
        .unwrap();
        session.save().unwrap();
        let mut editor = Editor::testing(session);
        let system = editor.active.clone().unwrap();
        let original = editor.document().unwrap().digest();
        design::begin(&mut editor, "Discarded bracket").unwrap();
        let discarded = editor.active.clone().unwrap();
        let shape = crate::construction::new_solid(Geometry::Box([0.1; 3]));
        editor.apply(&[Edit::AddSolid(shape.clone())]).unwrap();
        design::cancel(&mut editor);
        assert_eq!(editor.active.as_ref(), Some(&system));
        assert_eq!(editor.document().unwrap().digest(), original);
        assert!(!editor.session.as_ref().unwrap().has_undo());
        assert!(!discarded.exists());

        design::begin(&mut editor, "Chassis").unwrap();
        assert_eq!(editor.document().unwrap().header().name, "Chassis");
        let child = editor.active.clone().unwrap();
        assert!(!child.exists());
        assert_eq!(editor.history.len(), 1);
        editor.apply(&[Edit::AddSolid(shape.clone())]).unwrap();
        editor
            .apply(&[Edit::SetPrimary(Primary::Body(shape.id.clone()))])
            .unwrap();
        design::finish(&mut editor).unwrap();
        assert_eq!(editor.active.as_ref(), Some(&system));
        assert!(editor.history.is_empty());
        let session = editor.session.as_mut().unwrap();
        assert!(session.undo().unwrap());
        assert_eq!(session.root().digest(), original);
        assert!(!session.has_undo());
        assert!(session.redo().unwrap());
        editor.save().unwrap();
        assert!(child.is_file());
        let entry = editor.session.as_ref().unwrap().entry.clone();
        let root = crate::resolution::resolve(&entry).unwrap();
        root.require_valid().unwrap();
        assert_eq!(root.root().definition().children().len(), 1);
        let reference = root.root().definition().children()[0].clone();
        assert!(matches!(reference.reference, Reference::Owned(_)));
        assert!(
            root.definitions[&child]
                .document
                .source()
                .contains(shape.id.as_str())
        );
        editor.select(ObjectId::new(reference.id.as_str()).unwrap());
        remove(&mut editor, ObjectId::new(reference.id.as_str()).unwrap()).unwrap();
        assert!(
            child.is_file(),
            "Removing a reference must retain its owned source package"
        );
    }
    use std::{collections::BTreeSet, sync::atomic::AtomicBool};
    fn body(id: &str, x: f64) -> assembly::Body {
        let mut solid = crate::construction::new_solid(Geometry::Sphere(0.1));
        solid.id = ObjectId::new(id).unwrap();
        let address = assembly::Address {
            scope: Vec::new(),
            object: solid.id.clone(),
        };
        assembly::Body {
            address,
            solid,
            source: PathBuf::from("/system.xml"),
            pose: Pose {
                position: [x, 0., 0.],
                ..Default::default()
            },
            materials: Default::default(),
        }
    }
    #[test]
    fn overlap_review_distinguishes_penetration_contact_internal_pairs_and_unavailable_geometry() {
        let a = body("a", 0.);
        let b = body("b", 0.15);
        let moving = BTreeSet::from([b.address.clone()]);
        let cancel = AtomicBool::new(false);
        let names = std::collections::BTreeMap::from([
            (a.address.clone(), "Base".into()),
            (b.address.clone(), "Sub-system / Bracket".into()),
        ]);
        let review = review_overlap(
            vec![a.clone(), b.clone()],
            Default::default(),
            moving.clone(),
            &names,
            &cancel,
        )
        .unwrap();
        assert!(
            review
                .iter()
                .any(|r| r.contains("Base and Sub-system / Bracket: 50.000 mm penetration")),
            "{review:?}"
        );
        let contact = body("b", 0.2);
        assert!(
            review_overlap(
                vec![a.clone(), contact],
                Default::default(),
                moving.clone(),
                &names,
                &cancel
            )
            .unwrap()
            .is_empty()
        );
        assert!(
            review_overlap(
                vec![a.clone(), b.clone()],
                Default::default(),
                BTreeSet::from([a.address.clone(), b.address.clone()]),
                &names,
                &cancel
            )
            .unwrap()
            .is_empty()
        );
        let mut unknown = b;
        unknown.solid.geometry = Geometry::Imported {
            asset: "missing.glb".into(),
            scale: 1.,
            up: crate::model::Axis::PositiveY,
            forward: crate::model::Axis::PositiveZ,
        };
        unknown.solid.collider = Collider::Convex;
        assert!(
            review_overlap(
                vec![a, unknown],
                Default::default(),
                moving,
                &names,
                &cancel
            )
            .unwrap()
            .iter()
            .any(|r| r.contains("overlap unknown"))
        );
    }
    #[test]
    fn overlap_review_has_bounded_work_and_cancellation() {
        let mut bodies = Vec::new();
        let mut moving = BTreeSet::new();
        for i in 0..200 {
            let b = body(&format!("body_{i}"), 0.);
            if i < 100 {
                moving.insert(b.address.clone());
            }
            bodies.push(b);
        }
        let review = review_overlap(
            bodies,
            Default::default(),
            moving,
            &Default::default(),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(review.len() <= 10, "warning output must stay bounded");
        assert!(
            review
                .iter()
                .any(|r| r.contains("4096 candidate-pair bound"))
        );
        assert!(
            review_overlap(
                vec![body("a", 0.)],
                Default::default(),
                Default::default(),
                &Default::default(),
                &AtomicBool::new(true)
            )
            .unwrap_err()
            .contains("cancelled")
        );
    }
}
