//! Explicit Solid authoring gestures. A completed gesture is one source transaction.
pub(crate) mod cad_canvas;
mod cad_edge_treatment;
mod cad_edit;
mod cad_features;
mod cad_hole;
mod cad_parameters;
mod cad_repetition;
mod cad_shell;
pub(crate) mod cad_task;
pub(crate) mod cad_timeline;
mod geometry_import;
mod joint_endpoints;
pub(crate) mod joint_motion;
pub(crate) mod joint_reference;
pub(crate) mod material_assignment;
pub(crate) mod primitive;
pub(crate) mod sketch;
mod solid_export;
mod step_replacement;
mod stock_hover;
use crate::{
    app::Editor,
    mechanics,
    preparation::Job,
    ui::{icons::Icon, theme, widgets},
    viewport::SurfaceHit,
};
use crate::{documents::DraftKey, source::*};
use bevy::math::{DQuat, DVec3, EulerRot};
use bevy_egui::egui;
use phoxal::model::identity::{ObjectId, SourceDigest};
pub(crate) use solid_export::ROUTE as SOLID_EXPORT_ROUTE;
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};

struct ImportedFile {
    label: String,
    geometry: Geometry,
    asset: Arc<crate::imported::Asset>,
    input: Arc<[u8]>,
}

impl ImportedFile {
    fn mesh(label: String, asset: Arc<crate::imported::Asset>) -> Self {
        Self {
            label,
            geometry: crate::assets::imported_geometry(&asset),
            input: asset.source.clone(),
            asset,
        }
    }
}

struct PreparedGeometry {
    owner: PathBuf,
    revision: SourceDigest,
    key: crate::assets::Key,
    import_label: String,
    asset: Arc<crate::imported::Asset>,
    input: Arc<[u8]>,
}

#[derive(Default)]
pub struct State {
    pub graph: Option<crate::assembly::Graph>,
    pub placing: Option<Solid>,
    primitive: Option<primitive::Task>,
    duplicate: Option<primitive::Duplicate>,
    sketch: Option<sketch::Task>,
    pub(crate) sketch_profile: Option<sketch::ProfileSelection>,
    solid: Option<SolidForm>,
    material_assignment: Option<material_assignment::Task>,
    component_parameters: Option<cad_parameters::ComponentTask>,
    cad_target: Option<CadTarget>,
    viewport_selections: BTreeMap<ObjectId, ViewportSelection>,
    export: Option<solid_export::Task>,
    joint: Option<JointForm>,
    pub additional: BTreeSet<ObjectId>,
    pub joint_preview: Option<BTreeMap<ObjectId, Pose>>,
    pub(crate) connect_pick: Option<Option<ConnectReference>>,
    connect_feedback: Option<String>,
    import: geometry_import::State,
    prepared_geometry: Option<PreparedGeometry>,
    stock_hover: stock_hover::Hover,
}
impl State {
    pub(crate) fn remember_viewport_selection(&mut self, selection: ViewportSelection) {
        self.viewport_selections
            .insert(selection.surface.id.clone(), selection);
    }

    pub(crate) fn clear_selection(&mut self) {
        self.additional.clear();
        self.viewport_selections.clear();
    }

    pub(crate) fn forget_selection(&mut self, id: &ObjectId) {
        self.additional.remove(id);
        self.viewport_selections.remove(id);
    }

    pub(crate) fn place_solid(&mut self, solid: Solid) {
        self.primitive = None;
        self.duplicate = None;
        self.prepared_geometry = None;
        self.placing = Some(solid);
    }

    fn place_prepared_import(&mut self, mut solid: Solid, prepared: PreparedGeometry) {
        solid.pose.position[2] = -prepared.asset.bounds.0[2];
        self.placing = Some(solid);
        self.prepared_geometry = Some(prepared);
    }

    pub(crate) fn prepared_preview(
        &self,
    ) -> Option<(&crate::assets::Key, &Arc<crate::imported::Asset>)> {
        let prepared = self.prepared_geometry.as_ref()?;
        Some((&prepared.key, &prepared.asset))
    }

    fn cancel_placement(&mut self) -> bool {
        self.primitive = None;
        self.duplicate = None;
        self.prepared_geometry = None;
        self.placing.take().is_some()
    }
}
struct SolidForm {
    previewed: Option<(Solid, Vec<MaterialDefinition>)>,
    numeric_valid: bool,
    camera: crate::viewport::EditorFraming,
    original: Solid,
    original_name: String,
    manual_draft: Option<MassProperties>,
    section: usize,
    name: String,
    source: PathBuf,
    revision: phoxal::model::identity::SourceDigest,
    solid: Solid,
    materials: crate::ui::material::Draft,
    fields: Fields,
    error: Option<String>,
    cad_panel: Option<CadPanel>,
    replacement: Option<step_replacement::Task>,
}
enum CadPanel {
    Parameters(cad_parameters::Task),
    Features(cad_features::Task),
    Hole(Box<cad_hole::Task>),
    EdgeTreatment(Box<cad_edge_treatment::Task>),
    Shell(Box<cad_shell::Task>),
    Repetition(Box<cad_repetition::Task>),
}

impl CadPanel {
    fn stock_picker(&self) -> Option<(stock_hover::Tool, bool)> {
        Some(match self {
            Self::Hole(task) => (stock_hover::Tool::Hole, task.can_pick()),
            Self::EdgeTreatment(task) => (stock_hover::Tool::Edge, task.can_pick()),
            Self::Shell(task) => (stock_hover::Tool::Shell, task.can_pick()),
            _ => return None,
        })
    }

    fn feature_command(&self) -> Option<&'static str> {
        match self {
            Self::Hole(_) => Some("Hole"),
            Self::EdgeTreatment(task) => Some(task.command_label()),
            Self::Shell(_) => Some("Shell"),
            Self::Repetition(task) => Some(task.label()),
            Self::Parameters(_) | Self::Features(_) => None,
        }
    }

    fn feature_title(&self) -> Option<&'static str> {
        match self {
            Self::EdgeTreatment(task) => Some(task.title()),
            Self::Repetition(task) => Some(task.title()),
            _ => self.feature_command(),
        }
    }

    fn editing_feature(&self) -> Option<&ObjectId> {
        match self {
            Self::EdgeTreatment(task) => task.editing_feature(),
            Self::Repetition(task) => task.editing_feature(),
            _ => None,
        }
    }
}

enum CadTool {
    Parameters,
    Features,
    Hole,
    EdgeTreatment(cad_edge_treatment::Kind),
    Shell,
    Repetition { mirror: bool },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CadCommand {
    Hole,
    Fillet,
    Chamfer,
    Shell,
    Pattern,
    Mirror,
    Move,
    AlignPlane,
}

struct CadTarget {
    command: CadCommand,
    pending: Option<(ObjectId, FirstStockPick)>,
    feedback: Option<String>,
}

pub(crate) struct ViewportSelection {
    revision: SourceDigest,
    surface: SurfaceHit,
    face: Option<crate::viewport::PlanarFacePick>,
    stock: Option<crate::viewport::StockSelection>,
}

pub(crate) enum ConnectReference {
    Solid(ObjectId),
    Surface(SurfaceHit),
}

impl ConnectReference {
    fn id(&self) -> &ObjectId {
        match self {
            Self::Solid(id) => id,
            Self::Surface(hit) => &hit.id,
        }
    }

    fn surface(&self) -> Option<&SurfaceHit> {
        match self {
            Self::Solid(_) => None,
            Self::Surface(hit) => Some(hit),
        }
    }
}

enum FirstStockPick {
    Edge(PendingStockPick<Option<crate::assets::StockEdgeHit>>),
    Face(PendingStockPick<crate::assets::step::StockFaceReport>),
}

impl CadCommand {
    fn label(self) -> &'static str {
        match self {
            Self::Hole => "Hole",
            Self::Fillet => "Fillet",
            Self::Chamfer => "Chamfer",
            Self::Shell => "Shell",
            Self::Pattern => "Pattern",
            Self::Mirror => "Mirror",
            Self::Move => "Move",
            Self::AlignPlane => "Align to Plane",
        }
    }

    fn target_hint(self) -> &'static str {
        match self {
            Self::Hole => "Select a planar face on a CAD Solid.",
            Self::Fillet | Self::Chamfer => "Select a straight base edge on a CAD Solid.",
            Self::Shell => "Select a planar face to remove from the CAD Solid.",
            Self::Pattern | Self::Mirror => "Select a CAD Solid with an active repeatable feature.",
            Self::Move => "Select a Solid or an occurrence to move.",
            Self::AlignPlane => "Select a moving part, then pick its destination plane.",
        }
    }

    fn uses_object_placement(self) -> bool {
        matches!(self, Self::Move | Self::AlignPlane)
    }

    fn stock_tool(self) -> Option<stock_hover::Tool> {
        match self {
            Self::Hole => Some(stock_hover::Tool::Hole),
            Self::Fillet | Self::Chamfer => Some(stock_hover::Tool::Edge),
            Self::Shell => Some(stock_hover::Tool::Shell),
            _ => None,
        }
    }

    fn selection_label(self) -> (&'static str, &'static str) {
        match self {
            Self::Hole => ("Entry face", "Select a planar face"),
            Self::Fillet | Self::Chamfer => ("Edges", "Select straight edges"),
            Self::Shell => ("Openings", "Select planar faces"),
            Self::Pattern | Self::Mirror => ("Solid", "Select a CAD Solid"),
            Self::Move | Self::AlignPlane => ("Moving parts", "Select parts"),
        }
    }

    fn apply_label(self) -> &'static str {
        match self {
            Self::Hole => "Add Hole",
            Self::Fillet => "Add Fillet",
            Self::Chamfer => "Add Chamfer",
            Self::Shell => "Add Shell",
            Self::Pattern => "Add Pattern",
            Self::Mirror => "Add Mirror",
            Self::Move => "Apply",
            Self::AlignPlane => "Apply Alignment",
        }
    }

    fn accepts(self, geometry: &Geometry) -> bool {
        matches!(geometry, Geometry::Cad(cad)
            if cad.features.len() < CadGeometry::MAX_FEATURES
                && (!self.repeats_feature()
                    || cad.active_features().any(|feature| feature.operation.can_repeat())))
    }

    fn repeats_feature(self) -> bool {
        matches!(self, Self::Pattern | Self::Mirror)
    }
}

pub(crate) fn cad_command_available(editor: &Editor, command: CadCommand) -> bool {
    selected_cad_command_available(editor, command)
        || (editor.editable()
            && !editor.edit_in_progress()
            && editor.document().is_some_and(|doc| match command {
                CadCommand::Move => doc.kind().is_assembly() || doc.kind().is_world(),
                CadCommand::AlignPlane => doc.kind().is_assembly(),
                _ => doc.kind() == Kind::Component && !doc.is_composite_component(),
            }))
}

pub(crate) fn begin_cad_command(editor: &mut Editor, command: CadCommand) {
    if selected_cad_command_available(editor, command) {
        let selection = (command.stock_tool().is_some() || command.repeats_feature())
            .then(|| take_viewport_selection(editor)?.stock)
            .flatten();
        begin_selected_cad_command(editor, command);
        if let Some(selection) = selection {
            if command.repeats_feature() {
                select_repetition_source(editor, Ok(selection));
            } else {
                select_cad_reference(editor, Ok(selection), false);
            }
        }
    } else if cad_command_available(editor, command) {
        editor.construction.cad_target = Some(CadTarget {
            command,
            pending: None,
            feedback: None,
        });
        editor.revision = editor.revision.wrapping_add(1);
    }
}

pub(crate) fn capture_viewport_selection(
    editor: &Editor,
    surface: SurfaceHit,
    pointer: Option<egui::Pos2>,
) -> Option<ViewportSelection> {
    if !crate::workbench::activity::design_active(editor)
        || !surface.body.scope.starts_with(&editor.occurrence)
    {
        return None;
    }
    let target = crate::viewport::PlanarTarget::Solid(surface.body.clone());
    let face = pointer
        .filter(|_| surface.body.scope == editor.occurrence)
        .and_then(|pointer| crate::viewport::capture_planar_face(editor, target, pointer).ok());
    let revision = face
        .as_ref()
        .map(|face| face.revision)
        .or_else(|| editor.authoring_digest().ok())?;
    let stock = pointer.filter(|_| face.is_some()).and_then(|pointer| {
        crate::viewport::StockSelection::capture(
            editor,
            &surface.body,
            pointer,
            "Select geometry on the current Solid.",
        )
        .ok()
    });
    Some(ViewportSelection {
        revision,
        surface,
        face,
        stock,
    })
}

pub(crate) fn preselected_attachment_bodies(
    editor: &Editor,
) -> [Option<&crate::assembly::Address>; 2] {
    preselected_attachment_surfaces(editor).map(|selection| {
        selection
            .filter(|surface| surface.body.scope.len() > editor.occurrence.len())
            .map(|surface| &surface.body)
    })
}

pub(crate) fn preselected_attachment_surfaces(editor: &Editor) -> [Option<&SurfaceHit>; 2] {
    let primary = editor.selected();
    let mut additional = editor.construction.additional.iter();
    let first = additional.next();
    if additional.next().is_some() {
        return [None, None];
    }
    let revision = editor.authoring_digest().ok();
    let surface = |id| {
        let selection = editor.construction.viewport_selections.get(id?)?;
        (revision == Some(selection.revision)
            && selection.surface.body.scope.starts_with(&editor.occurrence))
        .then_some(&selection.surface)
    };
    match (first, primary) {
        (Some(first), primary) => [surface(Some(first)), surface(primary)],
        (None, primary) => [surface(primary), None],
    }
}

fn take_viewport_selection(editor: &mut Editor) -> Option<ViewportSelection> {
    if !editor.construction.additional.is_empty() {
        return None;
    }
    let id = editor.selected()?.clone();
    editor
        .construction
        .viewport_selections
        .remove(&id)
        .filter(|selection| viewport_selection_current(editor, selection))
}

fn viewport_selection_current(editor: &Editor, selection: &ViewportSelection) -> bool {
    editor.occurrence == selection.surface.body.scope
        && editor.authoring_digest().as_ref() == Ok(&selection.revision)
}

pub(crate) fn picking_cad_target(editor: &Editor) -> bool {
    editor.construction.cad_target.is_some()
}

pub(crate) fn cad_target_is(editor: &Editor, command: CadCommand) -> bool {
    editor
        .construction
        .cad_target
        .as_ref()
        .is_some_and(|target| target.command == command)
}

pub(crate) fn begin_move_repick(editor: &mut Editor) {
    editor.construction.cad_target = Some(CadTarget {
        command: CadCommand::Move,
        pending: None,
        feedback: None,
    });
}

pub(crate) fn end_move_repick(editor: &mut Editor) {
    if cad_target_is(editor, CadCommand::Move) {
        editor.construction.cad_target = None;
    }
}

pub(crate) fn move_pick_feedback(editor: &Editor) -> Option<&str> {
    let task = editor.construction.cad_target.as_ref()?;
    (task.command == CadCommand::Move).then(|| {
        task.feedback
            .as_deref()
            .unwrap_or("Choose a Solid or occurrence to load its current position and rotation.")
    })
}

pub(crate) fn move_browser_pick(editor: &mut Editor, id: &ObjectId) -> bool {
    if cad_target_is(editor, CadCommand::Move) {
        accept_cad_target(editor, id.clone());
        return true;
    }
    false
}

fn cad_target_guidance(editor: &Editor, command: CadCommand) -> &'static str {
    if command == CadCommand::Move && editor.document().is_some_and(|doc| doc.kind().is_world()) {
        return "Select a participant in the viewport or the browser.";
    }
    let has_target = if command.uses_object_placement() {
        editor
            .graph
            .as_ref()
            .is_some_and(|graph| !graph.bodies.is_empty())
    } else {
        editor.document().is_some_and(|doc| {
            matches!(doc.definition(), Definition::Assembly(component)
                if component.solids.iter().any(|solid| command.accepts(&solid.geometry)))
        })
    };
    if has_target {
        command.target_hint()
    } else if command.uses_object_placement() {
        "Add a Solid or an occurrence to use this tool."
    } else if command.repeats_feature() {
        "Create a Hole or Boolean feature before repeating it."
    } else {
        "Create or import a CAD Solid to use this tool."
    }
}

pub(crate) fn selected_cad_command_available(editor: &Editor, command: CadCommand) -> bool {
    if command.uses_object_placement() {
        return editor.editable()
            && !editor.edit_in_progress_except_occurrence_inspection()
            && match command {
                CadCommand::Move => crate::workbench::spatial::transform_available(editor),
                CadCommand::AlignPlane => crate::workbench::spatial::alignment_available(editor),
                _ => unreachable!("only placement tools use object selection"),
            };
    }
    if !editor.editable() || !editor.construction.additional.is_empty() {
        return false;
    }
    let history = if command.repeats_feature() {
        editor
            .selected()
            .and_then(|solid| current_feature_history(editor, solid))
    } else {
        None
    };
    let clean_history =
        history.is_some_and(cad_features::Task::clean) && !editor.has_unapplied_editor_draft();
    if editor.edit_in_progress() && !clean_history {
        return false;
    }
    let Some(document) = editor.document() else {
        return false;
    };
    let Definition::Assembly(component) = document.definition() else {
        return false;
    };
    component
        .solids
        .iter()
        .any(|solid| editor.selected() == Some(&solid.id) && command.accepts(&solid.geometry))
}

pub(crate) fn begin_selected_cad_command(editor: &mut Editor, command: CadCommand) {
    if !selected_cad_command_available(editor, command) {
        return;
    }
    match command {
        CadCommand::Move => {
            crate::workbench::spatial::open_exact(editor);
            return;
        }
        CadCommand::AlignPlane => {
            crate::workbench::spatial::align_to_plane(editor);
            return;
        }
        _ => {}
    }
    let Some(solid) = editor.document().and_then(|doc| {
        let Definition::Assembly(component) = doc.definition() else {
            return None;
        };
        component
            .solids
            .iter()
            .find(|solid| editor.selected() == Some(&solid.id))
            .cloned()
    }) else {
        return;
    };
    let tool = match command {
        CadCommand::Hole => CadTool::Hole,
        CadCommand::Fillet => CadTool::EdgeTreatment(cad_edge_treatment::Kind::Fillet),
        CadCommand::Chamfer => CadTool::EdgeTreatment(cad_edge_treatment::Kind::Chamfer),
        CadCommand::Shell => CadTool::Shell,
        CadCommand::Pattern => CadTool::Repetition { mirror: false },
        CadCommand::Mirror => CadTool::Repetition { mirror: true },
        CadCommand::Move | CadCommand::AlignPlane => {
            unreachable!("placement tools use the spatial editor")
        }
    };
    let history = command.repeats_feature() && current_feature_history(editor, &solid.id).is_some();
    let seed = if history {
        selected_history_feature(editor, &solid.id).cloned()
    } else {
        open_solid(editor, solid);
        None
    };
    if let Some(mut form) = editor.construction.solid.take() {
        form.cad_panel = cad_panel(editor, &form, tool);
        if let (Some(CadPanel::Repetition(task)), Some(seed)) = (&mut form.cad_panel, seed) {
            task.preselect(&seed);
        }
        editor.construction.solid = Some(form);
    }
}

impl SolidForm {
    fn changed(&self) -> bool {
        self.solid != self.original || self.name != self.original_name || self.materials.changed()
    }

    fn has_draft(&self) -> bool {
        self.cad_panel
            .as_ref()
            .is_some_and(|panel| !matches!(panel, CadPanel::Features(_)))
            || self.has_unapplied_changes()
    }

    fn has_unapplied_changes(&self) -> bool {
        let cad_changes = match self.cad_panel.as_ref() {
            Some(CadPanel::Parameters(task)) => task.has_changes(),
            Some(CadPanel::Features(task)) => !task.clean(),
            Some(CadPanel::Repetition(task)) => task.has_changes(),
            Some(CadPanel::Hole(task)) => task.has_changes(),
            Some(CadPanel::EdgeTreatment(task)) => task.has_changes(),
            Some(CadPanel::Shell(task)) => task.has_changes(),
            None => false,
        };
        cad_changes
            || self.replacement.is_some()
            || !self.fields.dirty.is_empty()
            || self.changed()
            || self.materials.showing_editor()
            || !self.numeric_valid
    }

    fn fields_valid(&self) -> bool {
        self.fields.valid_except(|key| {
            self.solid.mass == MassProperties::Derived && is_manual_mass_field(key)
        })
    }
    fn physics_valid(&self) -> bool {
        let prepared = self.solid.geometry.requires_preparation();
        let step = match &self.solid.geometry {
            Geometry::Cad(_) => true,
            Geometry::Imported { asset, .. } => {
                crate::model::GeometryFormat::from_path(Path::new(asset))
                    == Some(crate::model::GeometryFormat::Step)
            }
            _ => false,
        };
        self.solid.mass.is_valid()
            && (!prepared || self.solid.collider != Collider::Exact)
            && (!prepared
                || self.solid.collider == Collider::Compound
                || (step && self.solid.collider == Collider::Convex)
                || self.solid.mass != MassProperties::Derived)
            && (self.solid.collider != Collider::Convex || self.solid.regions.is_empty())
    }
}

pub(crate) fn appearance_target(editor: &Editor) -> Option<&ObjectId> {
    let form = editor.construction.solid.as_ref()?;
    (form.section == 1
        && editor.active.as_ref() == Some(&form.source)
        && crate::workbench::activity::design_active(editor))
    .then_some(&form.solid.id)
}

struct JointForm {
    source: PathBuf,
    revision: phoxal::model::identity::SourceDigest,
    a: Solid,
    b: Solid,
    fields: Fields,
    kind: JointKind,
    align: bool,
    axis_confirmed: bool,
    limited: bool,
    precision_open: bool,
    preview_motion: Option<f64>,
    moving_group: BTreeMap<ObjectId, Pose>,
    motion_drag: cad_canvas::Drag,
    surfaces: [Option<crate::viewport::SurfaceHit>; 2],
    endpoint_pick: Option<joint_endpoints::End>,
    reference: joint_reference::State,
    aligned: Option<Pose>,
    error: Option<String>,
}
#[derive(Default)]
pub(crate) struct Fields {
    values: BTreeMap<String, String>,
    // Exact-entry baselines belong to this source task, not to transient viewport values.
    baselines: BTreeMap<String, String>,
    // Keep applied values separate from focus baselines and live previews.
    originals: BTreeMap<String, (f64, f64)>,
    dirty: BTreeSet<String>,
    invalid: BTreeSet<String>,
    unreviewed: BTreeSet<String>,
    retired_drafts: BTreeSet<String>,
    pub valid: bool,
}
impl Fields {
    pub(crate) fn has_changes(&self) -> bool {
        !self.dirty.is_empty()
    }
    pub(crate) fn all_valid(&self) -> bool {
        self.valid_except(|_| false)
    }
    fn valid_except(&self, ignore: impl Fn(&str) -> bool) -> bool {
        self.invalid.iter().all(|key| ignore(key))
            && self.unreviewed.iter().all(|key| ignore(key))
            && self.values.iter().all(|(key, value)| {
                let unit = key.rsplit_once('@').map_or("", |(_, unit)| unit);
                ignore(key)
                    || if unit == "srgb-hex" {
                        widgets::color::parse_hex(value).is_some()
                    } else {
                        widgets::numeric::Spec::new(unit, 0.01).parse(value).is_ok()
                    }
            })
    }
    pub fn load(editor: &Editor, id: &ObjectId) -> Self {
        Self::load_with_prefix(editor, id, "")
    }
    pub fn load_with_prefix(editor: &Editor, id: &ObjectId, prefix: &str) -> Self {
        let mut result = Self::default();
        if let Some(state) = editor
            .active
            .as_ref()
            .and_then(|p| editor.session.as_ref()?.files().get(p))
        {
            for (key, value) in &state.drafts {
                if key.object.as_ref() == Some(id) && key.field.starts_with(prefix) {
                    result.values.insert(key.field.clone(), value.clone());
                    result.dirty.insert(key.field.clone());
                    result.unreviewed.insert(key.field.clone());
                }
            }
        }
        result
    }
    pub fn number(
        &mut self,
        ui: &mut egui::Ui,
        key: &str,
        label: &str,
        value: f64,
        display: (&str, f64),
        positive: bool,
    ) -> f64 {
        self.number_with_spec(ui, key, label, value, display, |spec| {
            if positive {
                spec.hard_range = Some(f64::MIN_POSITIVE..=1e12);
            }
        })
    }

    pub(crate) fn number_with_spec(
        &mut self,
        ui: &mut egui::Ui,
        key: &str,
        label: &str,
        value: f64,
        display: (&str, f64),
        configure: impl FnOnce(&mut widgets::numeric::Spec<'_>),
    ) -> f64 {
        let (unit, factor) = crate::ui::quantity::preferred(ui.ctx(), display.0, display.1);
        let field = format!("construction.{key}@{unit}");
        let original = *self
            .originals
            .entry(field.clone())
            .or_insert((value / factor, value));
        let text = self
            .values
            .entry(field.clone())
            .or_insert_with(|| (value / factor).to_string());
        ui.label(if unit.is_empty() {
            label.to_owned()
        } else {
            format!("{label} ({})", crate::ui::quantity::symbol(unit))
        });
        let mut spec = widgets::numeric::Spec::for_geometry(
            ui.ctx(),
            unit,
            if matches!(unit, "mm" | "deg" | "deg/s") {
                1.
            } else {
                0.01
            },
        );
        configure(&mut spec);
        let before = text.clone();
        let id = ui.id().with(key);
        let edit = widgets::numeric::show(ui, id, label, None, text, &spec, ui.available_width());
        if edit.response.as_ref().is_some_and(|response| {
            response.gained_focus()
                || (response.has_focus() && !self.baselines.contains_key(&field))
        }) {
            if spec.parse(&before).is_ok() {
                self.baselines.insert(field.clone(), before.clone());
            } else {
                self.baselines
                    .entry(field.clone())
                    .or_insert_with(|| (value / factor).to_string());
            }
        }
        if edit.cancel && !edit.drag_started && edit.focused == Some(id) {
            *text = self
                .baselines
                .remove(&field)
                .unwrap_or_else(|| (value / factor).to_string());
        } else if edit.apply && spec.parse(text).is_ok() {
            self.baselines.insert(field.clone(), text.clone());
        }
        if edit
            .response
            .as_ref()
            .is_some_and(|response| response.lost_focus())
            && spec.parse(text).is_ok()
        {
            self.baselines.remove(&field);
        }
        if *text != before {
            self.dirty.insert(field.clone());
        }
        if spec.parse(text).is_ok_and(|v| v == original.0) {
            self.dirty.remove(&field);
        }
        self.unreviewed.remove(&field);
        match spec.parse(text) {
            Ok(v) if v.is_finite() => {
                self.invalid.remove(&field);
                if self.dirty.contains(&format!("construction.{key}@{unit}")) {
                    v * factor
                } else {
                    original.1
                }
            }
            result => {
                self.invalid.insert(field);
                self.valid = false;
                ui.colored_label(
                    theme::ERROR.color(),
                    result.err().as_deref().unwrap_or("Enter a finite value."),
                );
                value
            }
        }
    }

    pub(crate) fn count(
        &mut self,
        ui: &mut egui::Ui,
        key: &str,
        label: &str,
        value: u16,
        unit: &str,
        range: std::ops::RangeInclusive<u16>,
    ) -> u16 {
        self.number_with_spec(ui, key, label, f64::from(value), (unit, 1.), |spec| {
            spec.integer = true;
            spec.precision = 0;
            spec.step = 1.;
            spec.hard_range = Some(f64::from(*range.start())..=f64::from(*range.end()));
        }) as u16
    }

    /// Present physical timing settings in milliseconds while retaining exact source nanoseconds.
    pub(crate) fn duration_ms(
        &mut self,
        ui: &mut egui::Ui,
        key: &str,
        label: &str,
        value_ns: u64,
        allow_zero: bool,
    ) -> u64 {
        const NS_PER_MS: f64 = 1_000_000.;
        let field = format!("construction.{key}@ms");
        let previous = format!("construction.{key}@s");
        if let Some(text) = self.values.remove(&previous) {
            self.values.entry(field.clone()).or_insert_with(|| {
                crate::ui::quantity::parse(&text, "s")
                    .map(|seconds| (seconds * 1000.).to_string())
                    .unwrap_or(text)
            });
            self.dirty.insert(field);
            self.dirty.remove(&previous);
            self.invalid.remove(&previous);
            self.unreviewed.remove(&previous);
            self.retired_drafts.insert(previous);
        }
        let value_ms = value_ns as f64 / NS_PER_MS;
        let adjusted = self.number_with_spec(ui, key, label, value_ms, ("ms", 1.), |spec| {
            spec.step = if value_ns == 0 {
                0.1
            } else {
                10_f64
                    .powf((value_ms / 2.).log10().floor())
                    .clamp(1. / NS_PER_MS, 1.)
            };
            spec.precision = 6;
            spec.trim_trailing_zeros = true;
            spec.hard_range = Some(
                (if allow_zero { 0. } else { 1. / NS_PER_MS })..=(u64::MAX as f64 / NS_PER_MS),
            );
        });
        if adjusted == value_ms {
            value_ns
        } else {
            (adjusted * NS_PER_MS).round() as u64
        }
    }

    pub(crate) fn suggest_duration_ms(&mut self, key: &str, value_ns: u64) {
        let field = format!("construction.{key}@ms");
        self.values
            .insert(field.clone(), crate::ui::quantity::milliseconds(value_ns));
        self.invalid.remove(&field);
        self.baselines.remove(&field);
        self.dirty.insert(field);
    }
    pub fn vector(
        &mut self,
        ui: &mut egui::Ui,
        key: &str,
        label: &str,
        value: [f64; 3],
        display: (&str, f64),
        positive: bool,
    ) -> [f64; 3] {
        self.vector_with_spec(ui, key, label, value, display, |spec| {
            if positive {
                spec.hard_range = Some(f64::MIN_POSITIVE..=1e12);
            }
            spec.round_coordinate =
                !positive && matches!(spec.unit, "m" | "cm" | "mm" | "deg" | "rad" | "°");
        })
    }

    pub(crate) fn vector_with_spec(
        &mut self,
        ui: &mut egui::Ui,
        key: &str,
        label: &str,
        value: [f64; 3],
        display: (&str, f64),
        configure: impl FnOnce(&mut widgets::numeric::Spec<'_>),
    ) -> [f64; 3] {
        let (unit, factor) = crate::ui::quantity::preferred(ui.ctx(), display.0, display.1);
        ui.label(if unit.is_empty() {
            label.to_owned()
        } else {
            format!("{label} ({})", crate::ui::quantity::symbol(unit))
        });
        let mut spec = widgets::numeric::Spec::for_geometry(
            ui.ctx(),
            unit,
            if matches!(unit, "mm" | "deg") {
                1.
            } else {
                0.01
            },
        );
        configure(&mut spec);
        self.components(ui, key, value, factor, &spec, |ui, id, values| {
            widgets::vector::edit_with_spec(ui, id, label, values, &spec)
        })
    }
    /// Color shares exact drafts and recovery with spatial values, with bounded sRGB channels.
    pub fn color<const N: usize>(
        &mut self,
        ui: &mut egui::Ui,
        key: &str,
        label: &str,
        value: [f64; N],
    ) -> [f64; N] {
        let mut spec = widgets::numeric::Spec::new("", 0.01);
        spec.hard_range = Some(0. ..=1.);
        let hex_key = format!("construction.{key}@srgb-hex");
        let mut hex_draft = self.values.remove(&hex_key);
        let color = self.components(ui, key, value, 1., &spec, |ui, id, values| {
            widgets::color::edit(ui, id, label, values, &value, &spec, &mut hex_draft)
        });
        if let Some(text) = hex_draft {
            self.unreviewed.remove(&hex_key);
            if widgets::color::parse_hex(&text).is_some() {
                self.invalid.remove(&hex_key);
                self.dirty.remove(&hex_key);
            } else {
                self.invalid.insert(hex_key.clone());
                self.dirty.insert(hex_key.clone());
                self.valid = false;
            }
            self.values.insert(hex_key, text);
        }
        color
    }

    fn discard_color(&mut self, key: &str) {
        self.discard_fields(&format!("construction.{key}"));
    }

    pub(crate) fn discard_number(&mut self, key: &str) {
        self.discard_fields(&format!("construction.{key}@"));
    }

    fn discard_fields(&mut self, prefix: &str) {
        let removed = self
            .values
            .keys()
            .filter(|field| field.starts_with(prefix))
            .cloned()
            .collect::<Vec<_>>();
        for field in removed {
            self.values.remove(&field);
            self.baselines.remove(&field);
            self.originals.remove(&field);
            self.dirty.remove(&field);
            self.invalid.remove(&field);
            self.unreviewed.remove(&field);
            self.retired_drafts.insert(field);
        }
    }

    fn components<const N: usize>(
        &mut self,
        ui: &mut egui::Ui,
        key: &str,
        value: [f64; N],
        factor: f64,
        spec: &widgets::numeric::Spec<'_>,
        draw: impl FnOnce(&mut egui::Ui, egui::Id, &mut [String; N]) -> widgets::numeric::Edit,
    ) -> [f64; N] {
        let unit = spec.unit;
        let mut values = std::array::from_fn::<_, N, _>(|i| {
            self.values
                .entry(format!("construction.{key}{i}@{unit}"))
                .or_insert_with(|| (value[i] / factor).to_string())
                .clone()
        });
        let before = values.clone();
        let id = ui.id().with(key);
        let edit = draw(ui, id, &mut values);
        let mut result = value;
        for (i, mut text) in values.into_iter().enumerate() {
            let field = format!("construction.{key}{i}@{unit}");
            let original = *self
                .originals
                .entry(field.clone())
                .or_insert((value[i] / factor, value[i]));
            let axis = if i == 0 { id } else { id.with(i) };
            let response = ui.ctx().read_response(axis);
            if response.as_ref().is_some_and(|response| {
                response.gained_focus()
                    || (response.has_focus() && !self.baselines.contains_key(&field))
            }) {
                if spec.parse(&before[i]).is_ok() {
                    self.baselines.insert(field.clone(), before[i].clone());
                } else {
                    self.baselines
                        .entry(field.clone())
                        .or_insert_with(|| (value[i] / factor).to_string());
                }
            }
            if edit.cancel && !edit.drag_started && edit.focused == Some(axis) {
                text = self
                    .baselines
                    .remove(&field)
                    .unwrap_or_else(|| (value[i] / factor).to_string());
            } else if edit.apply && edit.focused == Some(axis) && spec.parse(&text).is_ok() {
                self.baselines.insert(field.clone(), text.clone());
            }
            if response
                .as_ref()
                .is_some_and(|response| response.lost_focus())
                && spec.parse(&text).is_ok()
            {
                self.baselines.remove(&field);
            }
            self.unreviewed.remove(&field);
            if before[i] != text {
                self.dirty.insert(field.clone());
            }
            if spec.parse(&text).is_ok_and(|v| v == original.0) {
                self.dirty.remove(&field);
            }
            match spec.parse(&text) {
                Ok(v) if v.is_finite() => {
                    self.invalid.remove(&field);
                    result[i] = if self.dirty.contains(&field) {
                        v * factor
                    } else {
                        original.1
                    };
                }
                _ => {
                    self.invalid.insert(field);
                    self.valid = false;
                }
            }
            self.values
                .insert(format!("construction.{key}{i}@{unit}"), text);
        }
        if !self.valid {
            widgets::numeric::invalidate_form(ui.ctx());
        }
        result
    }
    pub fn persist(&self, editor: &mut Editor, path: &std::path::Path, id: &ObjectId) {
        if let Some(session) = &mut editor.session {
            for (field, value) in &self.values {
                let key = DraftKey {
                    object: Some(id.clone()),
                    field: field.clone(),
                };
                if !self.dirty.contains(field) {
                    if session
                        .files()
                        .get(path)
                        .is_some_and(|s| s.drafts.contains_key(&key))
                        && let Err(error) = session.clear_draft(path, &key)
                    {
                        tracing::error!(%error, "Cannot clear restored property draft");
                    }
                    continue;
                }
                if session.files().get(path).and_then(|s| s.drafts.get(&key)) != Some(value)
                    && let Err(e) = session.set_draft(path, key, value.clone())
                {
                    tracing::error!(%e,"Cannot retain property draft");
                }
            }
            for field in &self.retired_drafts {
                let key = DraftKey {
                    object: Some(id.clone()),
                    field: field.clone(),
                };
                if session
                    .files()
                    .get(path)
                    .is_some_and(|file| file.drafts.contains_key(&key))
                    && let Err(error) = session.clear_draft(path, &key)
                {
                    tracing::error!(%error, "Cannot clear superseded property draft");
                }
            }
        }
    }
}
pub fn clear_fields(editor: &mut Editor, path: &std::path::Path, id: &ObjectId) {
    if let Some(session) = &mut editor.session {
        let keys = session
            .files()
            .get(path)
            .map(|s| {
                s.drafts
                    .keys()
                    .filter(|k| {
                        k.object.as_ref() == Some(id) && k.field.starts_with("construction.")
                    })
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        for key in keys {
            let _ = session.clear_draft(path, &key);
        }
    }
}
pub fn id(prefix: &str) -> ObjectId {
    ObjectId::new(format!("{prefix}_{}", uuid::Uuid::new_v4().simple())).unwrap()
}
fn physical_regions(
    ui: &mut egui::Ui,
    solid: &mut Solid,
    materials: &mut crate::ui::material::Draft,
    asset: Option<&crate::imported::Asset>,
    create_enabled: bool,
) {
    let count = solid
        .regions
        .iter()
        .filter(|region| region.physical != MaterialRef::Default)
        .count();
    let title = format!("Region materials · {count} assigned");
    widgets::dialog::disclosure(ui, &title, egui::Id::new("solid-regions"), false, |ui| {
        let mut names: BTreeSet<_> = solid
            .regions
            .iter()
            .map(|region| region.material.clone())
            .collect();
        if matches!(solid.collider, Collider::Compound | Collider::StaticMesh)
            && let Some(asset) = asset
        {
            let used: BTreeSet<_> = asset.primitives.iter().map(|part| part.material).collect();
            let mut available = BTreeMap::new();
            for (index, material) in asset.materials.iter().enumerate() {
                if let Some(name) = material.name.as_deref()
                    && !name.trim().is_empty()
                    && name.len() <= 128
                {
                    available
                        .entry(name)
                        .and_modify(|eligible| *eligible = false)
                        .or_insert_with(|| used.contains(&index));
                }
            }
            names.extend(
                available
                    .into_iter()
                    .filter(|(_, eligible)| *eligible)
                    .map(|(name, _)| name.to_owned()),
            );
        }
        if names.is_empty() {
            ui.weak(if asset.is_some() {
                "No uniquely named material regions. All surfaces use the Solid material."
            } else {
                "Region names become available when the imported geometry is ready."
            });
            return;
        }
        ui.weak("Each region inherits the Solid material until you assign its own.");
        for name in names {
            ui.push_id(&name, |ui| {
                let index = solid
                    .regions
                    .iter()
                    .position(|region| region.material == name);
                let mut selected =
                    index.map_or(MaterialRef::Default, |i| solid.regions[i].physical.clone());
                let caption = materials.assignment_name(&selected, Some(&solid.physical));
                widgets::dialog::disclosure(
                    ui,
                    &format!("{name} · {caption}"),
                    egui::Id::new("material"),
                    false,
                    |ui| {
                        if solid.collider == Collider::Convex {
                            if let Some(i) = index
                                && ui.button("Clear assignment").clicked()
                            {
                                solid.regions.remove(i);
                            }
                            return;
                        }
                        if index.is_none() && solid.regions.len() >= 64 {
                            ui.weak("This Solid already has 64 region assignments.");
                            return;
                        }
                        materials.pick(
                            ui,
                            &mut selected,
                            crate::ui::material::Assignment::Region(name.clone()),
                            Some(&solid.physical),
                            create_enabled,
                        );
                        match index {
                            Some(i)
                                if solid.regions[i].cylinder.is_none()
                                    && selected == MaterialRef::Default
                                    && !materials.showing_editor() =>
                            {
                                solid.regions.remove(i);
                            }
                            Some(i) => solid.regions[i].physical = selected,
                            None if selected != MaterialRef::Default
                                || materials.showing_editor() =>
                            {
                                solid.regions.push(PhysicalRegion {
                                    material: name.clone(),
                                    physical: selected,
                                    cylinder: None,
                                });
                            }
                            None => {}
                        }
                    },
                );
            });
            if materials.showing_editor() {
                break;
            }
        }
    });
}

pub fn new_solid(g: Geometry) -> Solid {
    Solid {
        id: id("solid"),
        pose: Pose::default(),
        geometry: g,
        visual: VisualMaterial {
            color: None,
            import_color: None,
        },
        physical: MaterialRef::Default,
        regions: Vec::new(),
        collider: Collider::Exact,
        mass: MassProperties::Derived,
        manual_mass_review: false,
        linear_damping: 0.,
        angular_damping: 0.,
        rolling_resistance_m: 0.,
    }
}

pub(crate) fn new_cad_sweep_edits(
    component: &Assembly,
    id: ObjectId,
    label: Option<String>,
    base: ObjectId,
    sweep: CadSweep,
) -> Vec<Edit> {
    let mut solid = new_solid(Geometry::Cad(Box::new(CadGeometry {
        parameters: Vec::new(),
        base: CadBase::Sweep { id: base, sweep },
        features: Vec::new(),
    })));
    solid.id = id;
    solid.collider = Collider::Convex;
    solid_placement_edits(component, solid, label)
}

pub(crate) fn solid_placement_edits(
    component: &Assembly,
    solid: Solid,
    label: Option<String>,
) -> Vec<Edit> {
    let id = solid.id.clone();
    let mut edits = vec![Edit::AddSolid(solid)];
    if let Some(label) = label {
        edits.push(Edit::Rename {
            id: id.clone(),
            label,
        });
    }
    if component.solids.is_empty()
        && component.integration.children.is_empty()
        && component.primary.is_none()
    {
        edits.push(Edit::SetPrimary(Primary::Body(id)));
    }
    edits
}

pub(crate) fn imported_collider(geometry: &Geometry, asset: &crate::imported::Asset) -> Collider {
    if matches!(geometry, Geometry::Imported { .. }) && asset.volumes.is_ok() {
        Collider::Compound
    } else {
        Collider::Convex
    }
}

pub(crate) fn add_menu(ui: &mut egui::Ui, editor: &mut Editor) {
    if !editor.document().is_some_and(|document| {
        document.kind() == crate::source::Kind::Component && !document.is_composite_component()
    }) {
        return;
    }
    if has_draft(editor)
        || crate::mechanism_edit::has_draft(editor)
        || crate::integration_ui::has_draft(editor)
    {
        ui.weak("Apply or cancel the current draft first");
        return;
    }
    primitive_menu(ui, editor);
    widgets::submenu::separator(ui);
    if widgets::submenu::command(
        ui,
        Icon::Folder,
        "Import Geometry…",
        "",
        can_begin_sketch(editor),
        "Open a GLB mesh, a single STEP body for CAD, or a STEP assembly as rigid geometry.",
    ) {
        begin_import(editor);
        ui.close();
    }
}

pub(crate) fn primitive_menu(ui: &mut egui::Ui, editor: &mut Editor) {
    let size = primitive::initial_extent(editor);
    for (label, icon, geometry) in [
        (
            "Box",
            crate::ui::icons::Icon::Solid,
            Geometry::Box([size; 3]),
        ),
        (
            "Cylinder",
            crate::ui::icons::Icon::Cylinder,
            Geometry::Cylinder {
                radius: size / 2.,
                length: size,
            },
        ),
        (
            "Sphere",
            crate::ui::icons::Icon::Sphere,
            Geometry::Sphere(size / 2.),
        ),
    ] {
        if widgets::submenu::command(
            ui,
            icon,
            label,
            "",
            true,
            "Place this shape in the viewport.",
        ) {
            cancel(editor);
            crate::workbench::spatial::cancel(editor);
            let task = primitive::Task::new(&geometry);
            let mut solid = new_solid(geometry);
            solid.pose.position[2] = size / 2.;
            editor.construction.place_solid(solid);
            editor.construction.primitive = task;
            editor.revision += 1;
            ui.close();
        }
    }
}

pub(crate) fn begin_import(editor: &mut Editor) {
    geometry_import::begin(editor);
}

pub(crate) fn import_active(editor: &Editor) -> bool {
    editor.construction.import.active()
}

pub(crate) fn import_progress(ui: &egui::Ui, editor: &mut Editor, bounds: egui::Rect) -> bool {
    geometry_import::progress(ui, editor, bounds)
}

pub(crate) fn pending_import_label(editor: &Editor) -> Option<&str> {
    editor
        .construction
        .prepared_geometry
        .as_ref()
        .map(|preview| preview.import_label.as_str())
}

pub(crate) fn placing_step_assembly(editor: &Editor) -> bool {
    editor.construction.placing.as_ref().is_some_and(|solid| {
        matches!(&solid.geometry, Geometry::Imported { asset, .. }
            if crate::model::GeometryFormat::from_path(Path::new(asset)) == Some(crate::model::GeometryFormat::Step))
    })
}

pub(crate) fn cancel_placement(editor: &mut Editor) {
    editor.construction.cancel_placement();
    editor.revision = editor.revision.wrapping_add(1);
}
pub(crate) fn begin_connect(editor: &mut Editor) {
    if has_draft(editor)
        || crate::mechanism_edit::has_draft(editor)
        || crate::integration_ui::has_draft(editor)
    {
        editor.fail("Apply or cancel the current editor draft before connecting objects".into());
        return;
    }
    if let Some((first, second)) = selected_joint_solids(editor) {
        let surfaces = [&first.id, &second.id].map(|id| selected_joint_surface(editor, id));
        start_joint(editor, first, second, surfaces);
        return;
    }
    let reference = selected_joint_reference(editor);
    cancel(editor);
    crate::mechanism_edit::cancel(editor);
    crate::integration_ui::cancel(editor);
    crate::assembly_ui::cancel(editor);
    if crate::workbench::activity::design_active(editor) && joint_component(editor).is_none() {
        crate::assembly_ui::surface_attachment::begin(editor);
        return;
    }
    editor.construction.connect_pick = Some(reference);
    editor.construction.connect_feedback = None;
}

fn joint_component(editor: &Editor) -> Option<Arc<SourceDocument>> {
    editor
        .document()
        .filter(|doc| doc.kind() == Kind::Component && !doc.is_composite_component())
}

fn selected_joint_reference(editor: &Editor) -> Option<ConnectReference> {
    let id = editor.selected()?.clone();
    let document = joint_component(editor)?;
    let Definition::Assembly(component) = document.definition() else {
        return None;
    };
    if !editor.construction.additional.is_empty()
        || !component.solids.iter().any(|solid| solid.id == id)
    {
        return None;
    }
    Some(match selected_joint_surface(editor, &id) {
        Some(surface) => ConnectReference::Surface(surface),
        None => ConnectReference::Solid(id),
    })
}

fn selected_joint_surface(editor: &Editor, id: &ObjectId) -> Option<SurfaceHit> {
    editor
        .construction
        .viewport_selections
        .get(id)
        .filter(|selection| viewport_selection_current(editor, selection))
        .map(|selection| selection.surface.clone())
}

fn selected_joint_solids(editor: &Editor) -> Option<(Solid, Solid)> {
    let second = editor.selected()?;
    let mut additional = editor.construction.additional.iter();
    let first = additional.next()?;
    if additional.next().is_some() {
        return None;
    }
    let document = joint_component(editor)?;
    let Definition::Assembly(component) = document.definition() else {
        return None;
    };
    let solid = |id| {
        component
            .solids
            .iter()
            .find(|solid| &solid.id == id)
            .cloned()
    };
    Some((solid(first)?, solid(second)?))
}

pub(crate) fn can_begin_sketch(editor: &Editor) -> bool {
    !editor.edit_in_progress()
}

pub(crate) fn begin_sketch(editor: &mut Editor) {
    if can_begin_sketch(editor) {
        if let Some(face) = take_viewport_selection(editor).and_then(|selection| selection.face) {
            sketch::begin_on_face(editor, Ok(face));
        } else {
            sketch::begin_independent(editor);
        }
    }
}

pub(crate) fn begin_sketch_sweep(editor: &mut Editor, kind: sketch::SweepKind) {
    sketch::begin_new_sweep(editor, kind);
}

pub(crate) fn open_sketch(editor: &mut Editor, id: &ObjectId) {
    if editor.editable() {
        sketch::begin_existing(editor, id);
    }
}

pub(crate) fn sketch_add_menu(ui: &mut egui::Ui, editor: &mut Editor) {
    if widgets::submenu::command(
        ui,
        Icon::Sketch,
        "Create Sketch",
        "",
        can_begin_sketch(editor),
        "Start a blank Sketch on a plane.",
    ) {
        begin_sketch(editor);
        ui.close();
    }
}

pub(crate) fn begin_sketch_on_face(
    editor: &mut Editor,
    pick: Result<crate::viewport::PlanarFacePick, String>,
) {
    sketch::begin_on_face(editor, pick);
}

pub(crate) fn stock_edge_treatment_actions(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    body: &crate::assembly::Address,
    pointer: egui::Pos2,
) {
    let Some(document) = editor.document() else {
        return;
    };
    let Definition::Assembly(component) = document.definition() else {
        return;
    };
    let Some(solid) = component
        .solids
        .iter()
        .find(|solid| solid.id == body.object)
        .cloned()
    else {
        return;
    };
    let Geometry::Cad(cad) = &solid.geometry else {
        return;
    };
    let enabled = can_begin_sketch(editor) && cad.features.len() < CadGeometry::MAX_FEATURES;
    for (label, kind) in [
        ("Fillet This Edge…", cad_edge_treatment::Kind::Fillet),
        ("Chamfer This Edge…", cad_edge_treatment::Kind::Chamfer),
    ] {
        if widgets::submenu::command(
            ui,
            Icon::Solid,
            label,
            "",
            enabled,
            "Select a nearby visible straight edge from this CAD base.",
        ) {
            let selection = editor.authoring_digest().and_then(|revision| {
                let pick = crate::viewport::prepare_stock_edge(editor, body, pointer)?;
                let parameters = cad_parameter_values(&component.cad_parameters, &cad.parameters);
                let mut task = cad_edge_treatment::Task::new(
                    cad,
                    parameters,
                    kind,
                    editor.length_display_unit(),
                );
                task.select_from_viewport(revision, Ok(pick), true);
                Ok(task)
            });
            match selection {
                Ok(task) => {
                    open_solid(editor, solid);
                    if let Some(form) = &mut editor.construction.solid
                        && form.solid.id == body.object
                    {
                        form.cad_panel = Some(CadPanel::EdgeTreatment(Box::new(task)));
                    }
                }
                Err(error) => editor.fail(error),
            }
            ui.close();
            return;
        }
    }
}

struct PendingStockPick<T> {
    revision: SourceDigest,
    pick: crate::assets::StockPick<T>,
    pose: Pose,
    explicit: bool,
}

struct StockResult<T> {
    revision: SourceDigest,
    base_digest: Option<[u8; 32]>,
    pose: Pose,
    explicit: bool,
    result: Result<T, String>,
}

impl<T: Send + 'static> PendingStockPick<T> {
    fn new(
        revision: SourceDigest,
        (pick, pose): (crate::assets::StockPick<T>, Pose),
        explicit: bool,
    ) -> Self {
        Self {
            revision,
            pick,
            pose,
            explicit,
        }
    }

    fn poll(&mut self) -> Option<StockResult<T>> {
        Some(StockResult {
            revision: self.revision,
            base_digest: self.pick.base_digest,
            pose: self.pose,
            explicit: self.explicit,
            result: self.pick.job.poll()?,
        })
    }
}

enum FirstStockResult {
    Edge(StockResult<Option<crate::assets::StockEdgeHit>>),
    Face(StockResult<crate::assets::step::StockFaceReport>),
}

impl FirstStockPick {
    fn poll(&mut self) -> Option<FirstStockResult> {
        match self {
            Self::Edge(pick) => pick.poll().map(FirstStockResult::Edge),
            Self::Face(pick) => pick.poll().map(FirstStockResult::Face),
        }
    }
}

impl FirstStockResult {
    fn compatible(&self, editor: &Editor, command: CadCommand) -> Result<(), String> {
        let (revision, hit) = match self {
            Self::Edge(pick) => (pick.revision, pick.result.as_ref().map(Option::is_some)),
            Self::Face(pick) => (
                pick.revision,
                pick.result.as_ref().map(|report| {
                    report
                        .hit
                        .as_ref()
                        .is_some_and(|hit| crate::model::Axis::parse(&hit.side).is_some())
                }),
            ),
        };
        if editor.authoring_digest().as_ref() != Ok(&revision) {
            return Err("Geometry changed. Choose the reference again in the viewport.".into());
        }
        if !hit.map_err(Clone::clone)? {
            return Err(command.target_hint().into());
        }
        Ok(())
    }
}

fn cad_modifier(editor: &Editor) -> Option<(&SolidForm, &CadPanel)> {
    let form = editor.construction.solid.as_ref()?;
    let panel = form.cad_panel.as_ref()?;
    (matches!(
        panel,
        CadPanel::Hole(_)
            | CadPanel::EdgeTreatment(_)
            | CadPanel::Shell(_)
            | CadPanel::Repetition(_)
    ) && editor.active.as_ref() == Some(&form.source)
        && editor
            .document()
            .is_some_and(|doc| doc.digest() == form.revision))
    .then_some((form, panel))
}

pub(crate) fn cad_selection_label(editor: &Editor) -> Option<&'static str> {
    if editor.construction.material_assignment.is_some() {
        return Some(if editor.construction.graph.is_some() {
            "Material preview"
        } else {
            "Assign Material"
        });
    }
    let (_, panel) = cad_modifier(editor)?;
    let (label, preview) = match panel {
        CadPanel::Hole(task) => ("Place Hole", &task.preview),
        CadPanel::EdgeTreatment(task) => ("Select Edges", &task.preview),
        CadPanel::Shell(task) => ("Select Openings", &task.preview),
        CadPanel::Repetition(task) => (task.label(), &task.preview),
        _ => return None,
    };
    Some(if preview.ready() {
        "3D Preview"
    } else if preview.pending() {
        if preview.prepared().is_some() {
            "Updating preview"
        } else {
            "Preparing preview"
        }
    } else {
        label
    })
}

pub(crate) struct SolidPreview<'a> {
    pub(crate) replace: Option<&'a ObjectId>,
    pub(crate) solid: &'a Solid,
    pub(crate) pose: Pose,
    pub(crate) geometry: &'a crate::assets::PreparedCad,
}

pub(crate) fn cad_modifier_preview(editor: &Editor) -> Option<SolidPreview<'_>> {
    let (form, panel) = cad_modifier(editor)?;
    let preview = match panel {
        CadPanel::Hole(task) => &task.preview,
        CadPanel::EdgeTreatment(task) => &task.preview,
        CadPanel::Shell(task) => &task.preview,
        CadPanel::Repetition(task) => &task.preview,
        _ => return None,
    };
    let graph = editor.graph.as_ref()?;
    let body = graph.bodies.get(&crate::assembly::Address {
        scope: editor.occurrence.clone(),
        object: form.solid.id.clone(),
    })?;
    let frame = graph.placements.get(&editor.occurrence)?;
    preview.solid(&form.solid.id, mechanics::relative(*frame, body.pose))
}

pub(crate) fn cad_dimension_previews(editor: &Editor) -> impl Iterator<Item = SolidPreview<'_>> {
    let prepared = editor
        .construction
        .component_parameters
        .as_ref()
        .and_then(|task| task.preview(editor))
        .or_else(|| {
            let form = editor.construction.solid.as_ref()?;
            if editor.active.as_ref() != Some(&form.source)
                || editor.document()?.digest() != form.revision
            {
                return None;
            }
            match form.cad_panel.as_ref()? {
                CadPanel::Parameters(task) => task.prepared(),
                CadPanel::Features(task) => task.prepared(),
                _ => None,
            }
        });
    prepared
        .into_iter()
        .flat_map(cad_edit::Prepared::solids)
        .filter_map(|draft| {
            let graph = editor.graph.as_ref()?;
            let body = graph.bodies.get(&crate::assembly::Address {
                scope: editor.occurrence.clone(),
                object: draft.solid.id.clone(),
            })?;
            let frame = graph.placements.get(&editor.occurrence)?;
            Some(SolidPreview {
                replace: Some(&draft.solid.id),
                solid: &draft.solid,
                pose: mechanics::relative(*frame, body.pose),
                geometry: &draft.geometry,
            })
        })
}

pub(crate) fn selected_cad_segments(editor: &Editor) -> impl Iterator<Item = [[f64; 3]; 2]> + '_ {
    let panel = cad_modifier(editor).map(|(_, panel)| panel);
    panel
        .and_then(|panel| match panel {
            CadPanel::EdgeTreatment(task) => Some(task.visible_segments()),
            _ => None,
        })
        .into_iter()
        .flatten()
        .chain(
            panel
                .and_then(|panel| match panel {
                    CadPanel::Shell(task) => Some(task.segments()),
                    _ => None,
                })
                .into_iter()
                .flatten(),
        )
}

pub(crate) fn selected_cad_face_markers(
    editor: &Editor,
) -> impl Iterator<Item = ([f64; 3], [f64; 3])> + '_ {
    cad_modifier(editor)
        .and_then(|(_, panel)| match panel {
            CadPanel::Shell(task) => Some(task.markers()),
            _ => None,
        })
        .into_iter()
        .flatten()
        .chain(cad_modifier(editor).and_then(|(_, panel)| match panel {
            CadPanel::Repetition(task) => task.face_marker(),
            _ => None,
        }))
}

pub(crate) fn cad_pattern_axis_markers(
    editor: &Editor,
) -> impl Iterator<Item = ([f64; 3], [f64; 3])> + '_ {
    cad_modifier(editor)
        .and_then(|(_, panel)| match panel {
            CadPanel::Repetition(task) => Some(task.axis_markers()),
            _ => None,
        })
        .into_iter()
        .flatten()
        .flatten()
}

pub(crate) fn cad_hole_outline(editor: &Editor) -> Option<([f64; 3], [f64; 3], f64)> {
    match cad_modifier(editor)?.1 {
        CadPanel::Hole(task) => task.outline(),
        _ => None,
    }
}

pub(crate) fn cad_reference_input(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    response: &egui::Response,
    allowed: bool,
) -> bool {
    if material_assignment::canvas(editor, response, allowed) {
        return true;
    }
    if editor.construction.cad_target.is_some() {
        cad_target_input(ui, editor, response, allowed);
        return true;
    }
    let task = cad_modifier(editor);
    if matches!(task, Some((_, CadPanel::Repetition(_)))) {
        let allowed = allowed && !response.ctx.input(|input| input.modifiers.alt);
        let mut form = editor
            .construction
            .solid
            .take()
            .expect("active repetition task");
        let blocked = if let Some(CadPanel::Repetition(task)) = &mut form.cad_panel {
            let current = editor.editable()
                && editor
                    .document()
                    .is_some_and(|doc| doc.digest() == form.revision);
            current && task.viewport(ui, editor, &form.solid.id, allowed)
        } else {
            false
        };
        editor.construction.solid = Some(form);
        if allowed
            && !blocked
            && response.clicked()
            && let Some(pointer) = response.interact_pointer_pos()
        {
            pick_repetition_reference(editor, pointer);
        }
        return true;
    }
    let owns_input = task.is_some();
    let hole = matches!(task, Some((_, CadPanel::Hole(_))));
    let allowed = allowed && !response.ctx.input(|input| input.modifiers.alt);
    if hole {
        let mut form = editor.construction.solid.take().expect("active Hole task");
        if let Some(CadPanel::Hole(task)) = &mut form.cad_panel {
            task.sketch_points(ui, editor, &form.solid, response, allowed);
        }
        editor.construction.solid = Some(form);
    }
    let task = cad_modifier(editor);
    let active = task.and_then(|(form, panel)| {
        let (tool, enabled) = panel.stock_picker()?;
        let body = crate::assembly::Address {
            scope: editor.occurrence.clone(),
            object: form.solid.id.clone(),
        };
        Some((stock_hover::Target { body, tool }, enabled))
    });
    let mut blocked = false;
    if active
        .as_ref()
        .is_some_and(|(target, _)| target.tool == stock_hover::Tool::Edge)
    {
        let mut form = editor.construction.solid.take().expect("active CAD task");
        if let Some(CadPanel::EdgeTreatment(task)) = &mut form.cad_panel {
            blocked = task.viewport(ui, editor, &form.solid.id, allowed);
        }
        editor.construction.solid = Some(form);
    }
    let pointer_allowed = allowed && !blocked;
    let pointer = (pointer_allowed && !response.dragged())
        .then(|| response.hover_pos())
        .flatten();
    let clicked = pointer_allowed && response.clicked();
    stock_hover::show(ui, editor, active, if clicked { None } else { pointer });
    if clicked && let Some(pointer) = response.interact_pointer_pos() {
        pick_cad_geometry(editor, pointer);
    }
    owns_input
}

fn cad_target_input(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    response: &egui::Response,
    allowed: bool,
) {
    let target = editor
        .construction
        .cad_target
        .as_ref()
        .expect("active target picker");
    let command = target.command;
    let pointer = (allowed
        && target.pending.is_none()
        && !response.dragged()
        && !response.ctx.input(|input| input.modifiers.alt))
    .then(|| response.hover_pos().or(response.interact_pointer_pos()))
    .flatten();
    if command.uses_object_placement() {
        if let Some(id) = pointer.and_then(|pointer| crate::viewport::pick(editor, pointer)) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            if response.clicked() {
                accept_cad_target(editor, id);
            }
        }
        return;
    }
    let body = pointer.and_then(|pointer| crate::viewport::surface(editor, pointer))
        .map(|hit| hit.body)
        .filter(|body| body.scope == editor.occurrence && editor.document().is_some_and(|doc| {
            matches!(doc.definition(), Definition::Assembly(component)
                if component.solids.iter().any(|solid| solid.id == body.object && command.accepts(&solid.geometry)))
        }));
    let tool = command.stock_tool();
    let hover = body
        .clone()
        .zip(tool)
        .map(|(body, tool)| (stock_hover::Target { body, tool }, true));
    stock_hover::show(ui, editor, hover, pointer);
    if tool.is_none() && body.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if !response.clicked() || pointer.is_none() {
        return;
    }
    if let Some((pointer, body)) = pointer.zip(body) {
        if let Some(tool) = tool {
            let pick = prepare_first_stock_pick(editor, &body, pointer, tool);
            let target = editor
                .construction
                .cad_target
                .as_mut()
                .expect("active target picker");
            match pick {
                Ok(pick) => {
                    target.pending = Some((body.object, pick));
                    target.feedback = None;
                    ui.ctx().request_repaint();
                }
                Err(error) => target.feedback = Some(error),
            }
        } else {
            accept_cad_target(editor, body.object);
            if command.repeats_feature() {
                pick_repetition_reference(editor, pointer);
            }
        }
    } else {
        let feedback = cad_target_guidance(editor, command);
        editor
            .construction
            .cad_target
            .as_mut()
            .expect("active target picker")
            .feedback = Some(feedback.into());
    }
}

fn pick_repetition_reference(editor: &mut Editor, pointer: egui::Pos2) {
    if !matches!(cad_modifier(editor), Some((_, CadPanel::Repetition(_)))) {
        return;
    }
    let mut form = editor
        .construction
        .solid
        .take()
        .expect("active repetition task");
    if let Some(CadPanel::Repetition(task)) = &mut form.cad_panel {
        task.pick_viewport(editor, &form.solid.id, pointer);
    }
    editor.construction.solid = Some(form);
}

fn select_repetition_source(
    editor: &mut Editor,
    selection: Result<crate::viewport::StockSelection, String>,
) {
    if !matches!(cad_modifier(editor), Some((_, CadPanel::Repetition(_)))) {
        return;
    }
    let mut form = editor
        .construction
        .solid
        .take()
        .expect("active repetition task");
    if let Some(CadPanel::Repetition(task)) = &mut form.cad_panel {
        task.pick_source(editor, selection);
    }
    editor.construction.solid = Some(form);
}

fn prepare_first_stock_pick(
    editor: &Editor,
    body: &crate::assembly::Address,
    pointer: egui::Pos2,
    tool: stock_hover::Tool,
) -> Result<FirstStockPick, String> {
    let revision = editor.authoring_digest()?;
    let selection =
        crate::viewport::StockSelection::capture(editor, body, pointer, tool.reference_hint())?;
    match tool {
        stock_hover::Tool::Edge => Ok(FirstStockPick::Edge(PendingStockPick::new(
            revision,
            selection.edge(editor)?,
            true,
        ))),
        stock_hover::Tool::Hole | stock_hover::Tool::Shell => Ok(FirstStockPick::Face(
            PendingStockPick::new(revision, selection.face(editor)?, true),
        )),
    }
}

fn accept_cad_target(editor: &mut Editor, id: ObjectId) {
    let Some(mut target) = editor.construction.cad_target.take() else {
        return;
    };
    if target.command == CadCommand::Move && crate::workbench::spatial::move_task_active(editor) {
        if let Err(message) = crate::workbench::spatial::replace_move_target(editor, id) {
            target.feedback = Some(message);
            editor.construction.cad_target = Some(target);
        }
        return;
    }
    let previous_selection = editor
        .session
        .as_ref()
        .and_then(|session| session.selection.clone());
    let previous_additional = editor.construction.additional.clone();
    editor.select(id);
    if selected_cad_command_available(editor, target.command) {
        begin_selected_cad_command(editor, target.command);
    } else {
        if let Some(session) = &mut editor.session {
            session.selection = previous_selection;
        }
        editor.construction.additional = previous_additional;
        target.feedback = Some(target.command.target_hint().into());
        editor.construction.cad_target = Some(target);
    }
}

fn poll_cad_target(editor: &mut Editor) {
    let Some(target) = &mut editor.construction.cad_target else {
        return;
    };
    let Some((id, pick)) = target
        .pending
        .as_mut()
        .and_then(|(id, pick)| Some((id.clone(), pick.poll()?)))
    else {
        return;
    };
    target.pending = None;
    let command = target.command;
    if let Err(error) = pick.compatible(editor, command) {
        editor
            .construction
            .cad_target
            .as_mut()
            .expect("active target picker")
            .feedback = Some(error);
        return;
    }
    accept_cad_target(editor, id);
    if let Some(mut form) = editor.construction.solid.take() {
        match (form.cad_panel.as_mut(), pick) {
            (Some(CadPanel::EdgeTreatment(task)), FirstStockResult::Edge(pick)) => {
                task.accept_pick(editor, pick)
            }
            (Some(CadPanel::Hole(task)), FirstStockResult::Face(pick)) => {
                task.accept_pick(editor, pick)
            }
            (Some(CadPanel::Shell(task)), FirstStockResult::Face(pick)) => {
                task.accept_pick(editor, pick)
            }
            _ => {}
        }
        editor.construction.solid = Some(form);
    }
}

pub(crate) fn hovered_cad_segments(editor: &Editor) -> &[[[f64; 3]; 2]] {
    if (picking_cad_target(editor) || cad_selection_label(editor).is_some())
        && !sketch::active(editor)
    {
        editor.construction.stock_hover.segments()
    } else {
        &[]
    }
}

pub(crate) fn cad_edge_guide(editor: &Editor) -> Option<crate::imported::DisplaySegment> {
    let (_, CadPanel::EdgeTreatment(task)) = cad_modifier(editor)? else {
        return None;
    };
    task.guide_segment()
}

fn pick_cad_geometry(editor: &mut Editor, pointer: egui::Pos2) {
    let Some((form, panel)) = cad_modifier(editor) else {
        return;
    };
    let Some((tool, true)) = panel.stock_picker() else {
        return;
    };
    let body = crate::assembly::Address {
        scope: editor.occurrence.clone(),
        object: form.solid.id.clone(),
    };
    let selection =
        crate::viewport::StockSelection::capture(editor, &body, pointer, tool.reference_hint());
    select_cad_reference(editor, selection, true);
}

fn select_cad_reference(
    editor: &mut Editor,
    selection: Result<crate::viewport::StockSelection, String>,
    explicit: bool,
) {
    let Some((form, panel)) = cad_modifier(editor) else {
        return;
    };
    let Some((tool, true)) = panel.stock_picker() else {
        return;
    };
    if selection
        .as_ref()
        .is_ok_and(|selection| selection.address.object != form.solid.id)
    {
        return;
    }
    let Ok(revision) = editor.authoring_digest() else {
        return;
    };
    if tool != stock_hover::Tool::Edge {
        let pick = selection.and_then(|selection| selection.face(editor));
        match editor
            .construction
            .solid
            .as_mut()
            .and_then(|form| form.cad_panel.as_mut())
        {
            Some(CadPanel::Hole(task)) => task.select_from_viewport(revision, pick, explicit),
            Some(CadPanel::Shell(task)) => task.select_from_viewport(revision, pick, explicit),
            _ => {}
        }
    } else {
        let pick = selection.and_then(|selection| selection.edge(editor));
        if let Some(CadPanel::EdgeTreatment(task)) = editor
            .construction
            .solid
            .as_mut()
            .and_then(|form| form.cad_panel.as_mut())
        {
            task.select_from_viewport(revision, pick, explicit);
        }
    }
}

pub(crate) fn has_draft(editor: &Editor) -> bool {
    sketch::active(editor)
        || picking_cad_target(editor)
        || editor.construction.material_assignment.is_some()
        || editor.construction.component_parameters.is_some()
        || crate::workbench::spatial::has_draft(editor)
        || has_other_draft(editor)
        || editor
            .construction
            .solid
            .as_ref()
            .is_some_and(SolidForm::has_draft)
}
pub(crate) fn has_unapplied_changes(editor: &Editor) -> bool {
    sketch::has_unapplied_changes(editor)
        || editor
            .construction
            .material_assignment
            .as_ref()
            .is_some_and(material_assignment::Task::has_changes)
        || editor
            .construction
            .component_parameters
            .as_ref()
            .is_some_and(cad_parameters::ComponentTask::has_changes)
        || crate::workbench::spatial::has_unapplied_changes(editor)
        || has_other_draft(editor)
        || editor
            .construction
            .solid
            .as_ref()
            .is_some_and(SolidForm::has_unapplied_changes)
}
fn has_other_draft(editor: &Editor) -> bool {
    crate::workbench::object_editor::has_draft(editor)
        || crate::assembly_ui::has_changes(editor)
        || editor.construction.joint.is_some()
}
pub(crate) fn editing(editor: &Editor) -> Option<&ObjectId> {
    editor.construction.solid.as_ref().map(|f| &f.solid.id)
}
pub(crate) fn cad_feature_editor_open(editor: &Editor) -> bool {
    editor.construction.solid.as_ref().is_some_and(|form| {
        editor.active.as_ref() == Some(&form.source)
            && matches!(form.cad_panel, Some(CadPanel::Features(_)))
    })
}
pub(crate) fn connecting(editor: &Editor) -> bool {
    editor.construction.joint.is_some()
}
pub(crate) fn draft_status(editor: &Editor) -> Option<&'static str> {
    if let Some(status) = sketch::draft_status(editor) {
        return Some(status);
    }
    if let Some(status) = crate::workbench::spatial::draft_status(editor) {
        return Some(status);
    }
    if let Some((_, panel)) = cad_modifier(editor) {
        let preview = match panel {
            CadPanel::Hole(task) => &task.preview,
            CadPanel::EdgeTreatment(task) => &task.preview,
            CadPanel::Shell(task) => &task.preview,
            CadPanel::Repetition(task) => &task.preview,
            _ => unreachable!("a CAD modifier owns a preview"),
        };
        if preview.pending() {
            return Some(if preview.prepared().is_some() {
                "Updating CAD preview…"
            } else {
                "Preparing CAD preview…"
            });
        }
        if preview.ready() {
            return Some("Exact CAD preview");
        }
    }
    let fields = editor
        .construction
        .solid
        .as_ref()
        .map(|f| &f.fields)
        .or_else(|| editor.construction.joint.as_ref().map(|f| &f.fields))?;
    if !fields.all_valid() {
        Some("Editor draft invalid · source unchanged")
    } else if has_unapplied_changes(editor) {
        Some("Editor draft · not applied")
    } else {
        None
    }
}

pub(crate) fn adjusting_cad_edges(editor: &Editor) -> bool {
    cad_modifier(editor).is_some_and(|(_, panel)| matches!(panel, CadPanel::EdgeTreatment(_)))
}
pub(crate) fn length_display(editor: &Editor) -> (&'static str, f64) {
    let unit = editor.length_display_unit();
    (unit.as_str(), unit.metres_per_unit())
}
/// A clean property view follows committed viewport edits; an unapplied draft never rebases silently.
pub(crate) fn refresh_clean(editor: &mut Editor) {
    if has_draft(editor) {
        return;
    }
    let Some(form) = editor.construction.solid.take() else {
        return;
    };
    refresh_solid_form(editor, form);
}

fn refresh_solid_form(editor: &mut Editor, mut form: SolidForm) {
    if editor.active.as_ref() != Some(&form.source) {
        editor.construction.solid = Some(form);
        return;
    }
    if let Some(doc) = editor.document()
        && let Definition::Assembly(c) = doc.definition()
        && let Some(solid) = c.solids.iter().find(|s| s.id == form.solid.id)
    {
        let revision = doc.digest();
        if form.revision != revision {
            form.materials = crate::ui::material::Draft::new(&doc);
            if let Some(CadPanel::Features(task)) = &mut form.cad_panel {
                if let Geometry::Cad(cad) = &solid.geometry {
                    task.refresh(
                        cad,
                        cad_parameter_values(&c.cad_parameters, &cad.parameters),
                        doc.cad_feature_labels(&solid.id).collect(),
                    );
                } else {
                    form.cad_panel = None;
                }
            }
        }
        form.revision = revision;
        form.original = solid.clone();
        form.solid = solid.clone();
        form.name = doc.object_name(&solid.id);
        form.original_name = form.name.clone();
        form.fields = Fields::default();
        editor.construction.solid = Some(form);
    } else {
        form.camera.restore(editor);
        clear_preview(editor);
    }
}
pub fn open_solid(editor: &mut Editor, solid: Solid) {
    if crate::mechanism_edit::has_draft(editor)
        || crate::integration_ui::has_draft(editor)
        || crate::ui::material::has_draft(editor)
    {
        editor.fail("Apply or cancel the current editor draft first".into());
        return;
    }
    crate::mechanism_edit::cancel(editor);
    crate::integration_ui::cancel(editor);
    let Some(doc) = editor.document() else {
        return;
    };
    if has_draft(editor) {
        editor.fail("Apply or cancel the current Solid draft first".into());
        return;
    }
    cancel(editor);
    editor.materials = None;
    if editor.selected() != Some(&solid.id) || !editor.construction.additional.is_empty() {
        editor.select(solid.id.clone());
    }
    editor.construction.solid = Some(SolidForm {
        previewed: None,
        numeric_valid: true,
        camera: crate::viewport::EditorFraming::new(editor),
        original: match doc.definition() {
            Definition::Assembly(c) => c
                .solids
                .iter()
                .find(|s| s.id == solid.id)
                .cloned()
                .unwrap_or_else(|| solid.clone()),
            _ => solid.clone(),
        },
        original_name: doc.object_name(&solid.id),
        manual_draft: None,
        section: 0,
        name: doc.object_name(&solid.id),
        source: editor.active.clone().unwrap(),
        revision: doc.digest(),
        fields: Fields::load(editor, &solid.id),
        materials: crate::ui::material::Draft::new(&doc),
        solid,
        error: None,
        cad_panel: None,
        replacement: None,
    });
}

pub(crate) fn open_solid_physics(editor: &mut Editor, solid: Solid) {
    let id = solid.id.clone();
    open_solid(editor, solid);
    if let Some(form) = &mut editor.construction.solid
        && form.solid.id == id
    {
        form.section = 2;
    }
}

fn open_feature_history(editor: &mut Editor, solid: Solid, selected: Option<&ObjectId>) {
    let inspect_failure = editor.editable()
        && editor.construction.additional.is_empty()
        && selected.is_some()
        && selected == failed_history_feature(editor, &solid.id);
    if !feature_history_available(editor, &solid.id) && !inspect_failure {
        return;
    }
    crate::workbench::design_overlay::reveal_inspector(editor, "solid-editor");
    if let Some(form) = &mut editor.construction.solid
        && form.solid.id == solid.id
        && let Some(CadPanel::Features(task)) = &mut form.cad_panel
    {
        if let Some(feature) = selected {
            task.select(feature);
        }
        return;
    }
    let Geometry::Cad(cad) = &solid.geometry else {
        return;
    };
    let Some(document) = editor.document() else {
        return;
    };
    let Definition::Assembly(component) = document.definition() else {
        return;
    };
    let parameters = cad_parameter_values(&component.cad_parameters, &cad.parameters);
    let mut task = cad_features::Task::new(
        cad,
        parameters,
        document.cad_feature_labels(&solid.id).collect(),
        editor.length_display_unit(),
    );
    if let Some(feature) = selected {
        task.select(feature);
    }
    let id = solid.id.clone();
    let frame_when_ready = crate::viewport::model_frame_awaits_geometry(editor);
    open_solid(editor, solid);
    if let Some(form) = &mut editor.construction.solid
        && form.solid.id == id
    {
        form.cad_panel = Some(CadPanel::Features(task));
        if frame_when_ready {
            // Opening the history selects the Solid, so renew the frame request for that selection.
            crate::viewport::fit(editor);
        }
    }
}

fn change_feature_history(
    editor: &mut Editor,
    solid: Solid,
    feature: &ObjectId,
    change: cad_features::HistoryChange,
) {
    if !feature_history_available(editor, &solid.id) {
        return;
    }
    let id = solid.id.clone();
    open_feature_history(editor, solid, Some(feature));
    let Some(mut form) = editor.construction.solid.take() else {
        return;
    };
    if form.solid.id == id
        && let Some(CadPanel::Features(task)) = &mut form.cad_panel
        && task.selection() == Some(feature)
    {
        task.start_history_change(editor, &form.source, &id, change);
    }
    editor.construction.solid = Some(form);
}

fn cad_parameter_values(
    component: &[CadParameter],
    solid: &[CadParameter],
) -> BTreeMap<String, f64> {
    component
        .iter()
        .chain(solid)
        .map(|parameter| (parameter.name.clone(), parameter.value.metres()))
        .collect()
}

pub(crate) fn open_component_parameters(editor: &mut Editor) {
    if !editor.editable() || editor.edit_in_progress_except_occurrence_inspection() {
        return;
    }
    if let Some(task) = cad_parameters::ComponentTask::new(editor) {
        cancel(editor);
        editor.construction.component_parameters = Some(task);
    }
}

fn cad_panel(editor: &Editor, form: &SolidForm, tool: CadTool) -> Option<CadPanel> {
    let Geometry::Cad(cad) = &form.solid.geometry else {
        return None;
    };
    let document = editor.document()?;
    let Definition::Assembly(component) = document.definition() else {
        return None;
    };
    let parameters = || cad_parameter_values(&component.cad_parameters, &cad.parameters);
    let unit = editor.length_display_unit();
    Some(match tool {
        CadTool::Parameters => {
            CadPanel::Parameters(cad_parameters::Task::new(cad, &component.cad_parameters))
        }
        CadTool::Features => CadPanel::Features(cad_features::Task::new(
            cad,
            parameters(),
            document.cad_feature_labels(&form.solid.id).collect(),
            unit,
        )),
        CadTool::Hole => {
            let center = crate::assets::key(&form.source, &form.solid.geometry)
                .and_then(|key| editor.assets.ready.get(&key))
                .map_or([0.; 3], |asset| {
                    let (low, high) = asset.bounds;
                    std::array::from_fn(|axis| low[axis].midpoint(high[axis]))
                });
            CadPanel::Hole(Box::new(cad_hole::Task::new(
                cad,
                parameters(),
                center,
                unit,
            )))
        }
        CadTool::EdgeTreatment(treatment) => CadPanel::EdgeTreatment(Box::new(
            cad_edge_treatment::Task::new(cad, parameters(), treatment, unit),
        )),
        CadTool::Shell => CadPanel::Shell(Box::new(cad_shell::Task::new(cad, parameters(), unit))),
        CadTool::Repetition { mirror } => {
            CadPanel::Repetition(Box::new(cad_repetition::Task::new(
                cad,
                parameters(),
                document.cad_feature_labels(&form.solid.id).collect(),
                mirror,
                unit,
            )))
        }
    })
}

fn begin_cad_feature_edit(editor: &mut Editor, solid: &Solid, feature: &ObjectId) -> bool {
    if !feature_history_available(editor, &solid.id) {
        return false;
    }
    let Geometry::Cad(cad) = &solid.geometry else {
        return false;
    };
    let Some(feature) = cad.active_features().find(|item| item.id() == feature) else {
        return false;
    };
    let Some(document) = editor.document() else {
        return false;
    };
    let Definition::Assembly(component) = document.definition() else {
        return false;
    };
    let parameters = cad_parameter_values(&component.cad_parameters, &cad.parameters);
    let unit = editor.length_display_unit();
    let panel = match &feature.operation {
        crate::source::CadOperation::EdgeTreatment {
            edges, treatment, ..
        } => CadPanel::EdgeTreatment(Box::new(cad_edge_treatment::Task::edit(
            cad,
            feature.id(),
            edges,
            treatment,
            parameters,
            unit,
        ))),
        crate::source::CadOperation::Repeat { source, placement } => {
            let task = cad_repetition::Task::edit(
                cad,
                feature.id(),
                source,
                placement,
                parameters,
                document.cad_feature_labels(&solid.id).collect(),
                unit,
            );
            CadPanel::Repetition(Box::new(task))
        }
        _ => return false,
    };
    let frame_when_ready = crate::viewport::model_frame_awaits_geometry(editor);
    if current_feature_history(editor, &solid.id).is_none() {
        open_solid(editor, solid.clone());
    }
    let Some(mut form) = editor.construction.solid.take() else {
        return false;
    };
    if form.solid.id != solid.id {
        editor.construction.solid = Some(form);
        return false;
    }
    form.camera = crate::viewport::EditorFraming::for_feature(editor);
    form.cad_panel = Some(panel);
    editor.construction.solid = Some(form);
    if frame_when_ready {
        // The selected Solid can change the revision of the pending fit.
        crate::viewport::fit(editor);
    }
    true
}

pub(crate) fn frame_edited_feature(editor: &mut Editor, panel: egui::Rect) {
    if !editor.construction.solid.as_ref().is_some_and(|form| {
        form.cad_panel
            .as_ref()
            .and_then(CadPanel::editing_feature)
            .is_some()
    }) {
        return;
    }
    let mut form = editor
        .construction
        .solid
        .take()
        .expect("active feature editor");
    form.camera
        .fit_feature_layout(editor, &form.solid.id, panel);
    editor.construction.solid = Some(form);
}

pub(crate) fn reveal_cad_feature(
    editor: &mut Editor,
    solid: &ObjectId,
    feature: &ObjectId,
) -> Result<(), String> {
    let document = editor.document().ok_or("The Solid source is unresolved.")?;
    let Definition::Assembly(assembly) = document.definition() else {
        return Err("The Solid source is unavailable.".into());
    };
    let solid = assembly
        .solids
        .iter()
        .find(|candidate| &candidate.id == solid)
        .ok_or("The Solid no longer exists.")?;
    let Geometry::Cad(cad) = &solid.geometry else {
        return Err("The Solid no longer has CAD features.".into());
    };
    if cad.base.id() != feature && !cad.features.iter().any(|item| item.id() == feature) {
        return Err("The CAD feature no longer exists.".into());
    }
    if !feature_history_available(editor, &solid.id) {
        return Err("The CAD feature editor is unavailable at this occurrence.".into());
    }
    open_feature_history(editor, solid.clone(), Some(feature));
    Ok(())
}

fn current_feature_history<'a>(
    editor: &'a Editor,
    solid: &ObjectId,
) -> Option<&'a cad_features::Task> {
    let form = editor.construction.solid.as_ref()?;
    if &form.solid.id == solid
        && editor.active.as_ref() == Some(&form.source)
        && editor
            .document()
            .is_some_and(|document| document.digest() == form.revision)
        && let Some(CadPanel::Features(task)) = &form.cad_panel
    {
        Some(task)
    } else {
        None
    }
}

fn feature_history_available(editor: &Editor, solid: &ObjectId) -> bool {
    editor.editable()
        && current_feature_history(editor, solid)
            .map_or_else(|| !editor.edit_in_progress(), cad_features::Task::clean)
}

fn selected_history_feature<'a>(editor: &'a Editor, solid: &ObjectId) -> Option<&'a ObjectId> {
    if let Some(task) = current_feature_history(editor, solid) {
        return task.selection();
    }
    let (form, panel) = cad_modifier(editor)?;
    if &form.solid.id == solid {
        panel.editing_feature()
    } else {
        None
    }
}

fn failed_history_feature<'a>(editor: &'a Editor, solid: &ObjectId) -> Option<&'a ObjectId> {
    current_feature_history(editor, solid)?.failed_feature(solid)
}
#[cfg(test)]
fn begin_joint(
    editor: &mut Editor,
    a: Solid,
    b: Solid,
    hits: Option<(crate::viewport::SurfaceHit, crate::viewport::SurfaceHit)>,
) {
    let surfaces = hits.map_or([None, None], |(a, b)| [Some(a), Some(b)]);
    start_joint(editor, a, b, surfaces);
}

pub(crate) fn start_joint(
    editor: &mut Editor,
    a: Solid,
    b: Solid,
    surfaces: [Option<crate::viewport::SurfaceHit>; 2],
) {
    if has_draft(editor)
        || crate::mechanism_edit::has_draft(editor)
        || crate::integration_ui::has_draft(editor)
    {
        editor.fail("Apply or cancel the current editor draft before connecting bodies".into());
        return;
    }
    cancel(editor);
    crate::workbench::spatial::cancel(editor);
    crate::mechanism_edit::cancel(editor);
    crate::integration_ui::cancel(editor);
    if editor.selected() != Some(&b.id)
        || editor.construction.additional.len() != 1
        || !editor.construction.additional.contains(&a.id)
    {
        select(editor, a.id.clone(), false);
        select(editor, b.id.clone(), true);
    }
    let Some(doc) = editor.document() else {
        return;
    };
    let hits = match &surfaces {
        [Some(a), Some(b)] => Some((a.clone(), b.clone())),
        [None, None] => facing_surfaces(&a, &b, &editor.occurrence),
        _ => None,
    };
    let surface = surfaces
        .iter()
        .flatten()
        .next()
        .or(hits.as_ref().map(|(a, _)| a));
    let mut fields = Fields::default();
    let p = surface.map(|hit| hit.position).unwrap_or_else(|| {
        ((DVec3::from_array(a.pose.position) + DVec3::from_array(b.pose.position)) * 0.5).to_array()
    });
    let cylindrical = [&a, &b]
        .into_iter()
        .find(|solid| solid.geometry.solid_cylinder().is_some());
    let (p, axis) = if let Some(solid) = cylindrical {
        let axis = DQuat::from_array(solid.pose.rotation) * DVec3::Z;
        let origin = DVec3::from_array(solid.pose.position);
        let point = origin + axis * (DVec3::from_array(p) - origin).dot(axis);
        (point.to_array(), axis.to_array())
    } else {
        (p, surface.map_or([0., 0., 1.], |hit| hit.normal))
    };
    for (i, value) in p.into_iter().enumerate() {
        fields
            .values
            .insert(format!("construction.anchor{i}@m"), value.to_string());
    }
    let axis_confirmed = cylindrical.is_some() || surface.is_some();
    for (i, value) in axis.into_iter().enumerate() {
        fields
            .values
            .insert(format!("construction.axis{i}@"), value.to_string());
    }
    let aligned = hits.map(|(ha, hb)| {
        let turn =
            DQuat::from_rotation_arc(DVec3::from_array(hb.normal), -DVec3::from_array(ha.normal));
        let rotation = turn * DQuat::from_array(b.pose.rotation);
        let offset = turn * (DVec3::from_array(hb.position) - DVec3::from_array(b.pose.position));
        Pose {
            position: (DVec3::from_array(ha.position) - offset).to_array(),
            rotation: rotation.to_array(),
        }
    });
    let moving_group = joint_motion::moving_group(editor, &a, &b);
    editor.construction.joint = Some(JointForm {
        source: editor.active.clone().unwrap(),
        revision: doc.digest(),
        a,
        b,
        fields,
        kind: JointKind::Fixed,
        align: false,
        axis_confirmed,
        limited: false,
        precision_open: false,
        preview_motion: None,
        moving_group,
        motion_drag: Default::default(),
        surfaces,
        endpoint_pick: None,
        reference: Default::default(),
        aligned,
        error: None,
    });
}
/// Infer facing points only for qualified analytic primitives with distinct centres.
/// Imported or coincident geometry requires explicit surface picking for Align.
fn facing_surfaces(
    a: &Solid,
    b: &Solid,
    scope: &[phoxal::model::identity::InstanceId],
) -> Option<(crate::viewport::SurfaceHit, crate::viewport::SurfaceHit)> {
    use rapier3d::{parry::query::Ray, prelude::Vector};
    let direction = (DVec3::from_array(b.pose.position) - DVec3::from_array(a.pose.position))
        .try_normalize()?;
    let hit = |solid: &Solid, direction: DVec3| {
        let (shape, local) = mechanics::primitive(&solid.geometry).ok()?;
        let ray = Ray::new(
            Vector::from_array(solid.pose.position),
            Vector::from_array(direction.to_array()),
        );
        let hit = shape.cast_ray_and_get_normal(
            &(mechanics::rigid(solid.pose) * local),
            &ray,
            f64::INFINITY,
            false,
        )?;
        let mut normal = DVec3::from_array(hit.normal.to_array()).try_normalize()?;
        if normal.dot(direction) < 0. {
            normal = -normal;
        }
        Some(crate::viewport::SurfaceHit {
            body: crate::assembly::Address {
                scope: scope.to_vec(),
                object: solid.id.clone(),
            },
            id: solid.id.clone(),
            position: (ray.origin + ray.dir * hit.time_of_impact).to_array(),
            normal: normal.to_array(),
        })
    };
    Some((hit(a, direction)?, hit(b, -direction)?))
}
pub(crate) fn selected(editor: &Editor, id: &ObjectId) -> bool {
    editor.selected() == Some(id) || editor.construction.additional.contains(id)
}
pub fn select(editor: &mut Editor, id: ObjectId, shift: bool) {
    let Some(primary) = editor.selected().cloned().filter(|_| shift) else {
        editor.select(id);
        crate::run_ui::select_root(editor);
        return;
    };
    editor.construction.viewport_selections.remove(&id);
    let mut additional = editor.construction.additional.clone();
    if id == primary {
        if let Some(next) = additional.pop_first() {
            editor.select_primary(next);
            editor.construction.additional = additional;
        } else {
            if let Some(session) = &mut editor.session {
                session.selection = None;
            }
            editor.construction.additional.clear();
            editor.revision += 1;
        }
    } else if additional.remove(&id) {
        editor.construction.additional = additional;
        editor.revision += 1;
    } else {
        let physical = |id: &ObjectId| {
            editor.document().is_some_and(|doc| {
            doc.definition().children().iter().any(|child|child.id.as_str()==id.as_str())
                || matches!(doc.definition(),Definition::Assembly(c) if c.solids.iter().any(|solid|&solid.id==id))
        })
        };
        if !physical(&primary) || !physical(&id) {
            editor.fail("Shift-selection combines Solids and System occurrences in this owner. Select a Joint, Attachment or feature separately.".into());
            return;
        }
        additional.insert(primary);
        editor.select_primary(id);
        editor.construction.additional = additional;
    }
    crate::run_ui::select_root(editor);
}

pub(crate) fn duplicate_and_move(editor: &mut Editor, mut solid: Solid, label: String) {
    if !editor.editable() || editor.edit_in_progress() {
        return;
    }
    cancel(editor);
    crate::workbench::spatial::cancel(editor);
    let draft = primitive::Duplicate::new(label, solid.pose);
    solid.id = id("copy");
    editor.construction.place_solid(solid);
    editor.construction.duplicate = Some(draft);
    editor.revision = editor.revision.wrapping_add(1);
}

fn next_solid_label(
    document: &SourceDocument,
    solids: &[Solid],
    preferred: Option<&str>,
) -> String {
    let names = solids
        .iter()
        .map(|solid| document.object_name(&solid.id))
        .collect::<BTreeSet<_>>();
    if let Some(proposed) = preferred.filter(|name| !names.contains(*name)) {
        return proposed.to_owned();
    }
    let first = if preferred.is_some() { 2 } else { 1 };
    let stem = preferred.unwrap_or("Solid");
    (first..=names.len() + 1)
        .map(|index| format!("{stem} {index}"))
        .find(|name| !names.contains(name))
        .expect("one label per existing Solid")
}

pub(crate) fn accept_placement(editor: &mut Editor) {
    editor.construction.primitive = None;
    let duplicate = editor.construction.duplicate.take();
    let Some(solid) = editor.construction.placing.take() else {
        return;
    };
    editor.revision = editor.revision.wrapping_add(1);
    let prepared = editor.construction.prepared_geometry.take();
    if prepared.as_ref().is_some_and(|preview| {
        editor.active.as_ref() != Some(&preview.owner)
            || !editor.editable()
            || editor
                .document()
                .is_none_or(|doc| doc.digest() != preview.revision)
    }) {
        editor.fail("The Component source changed. Start the Solid placement again.".into());
        return;
    }
    if editor
        .document()
        .is_some_and(|doc| doc.definition().world().is_some())
    {
        if let Err(error) = crate::scene_ui::cube_at(editor, solid.pose) {
            editor.construction.placing = Some(solid);
            editor.fail(error);
        }
        return;
    }
    let document = editor.document().filter(|document| {
        document.kind() == Kind::Component && !document.is_composite_component()
    });
    let Some(Definition::Assembly(component)) = document.as_ref().map(|doc| doc.definition())
    else {
        editor.fail("Open an editable integrated Component to place a Solid.".into());
        return;
    };
    if let Some(preview) = &prepared
        && let Err(error) = publish_import(editor, preview)
    {
        editor.construction.placing = Some(solid);
        editor.construction.prepared_geometry = prepared;
        editor.fail(error);
        return;
    }
    let preferred = duplicate
        .as_ref()
        .map(|draft| draft.label.as_str())
        .or_else(|| {
            prepared
                .as_ref()
                .map(|preview| preview.import_label.as_str())
        });
    let label = next_solid_label(document.as_ref().unwrap(), &component.solids, preferred);
    let edits = solid_placement_edits(component, solid.clone(), Some(label));
    match editor.apply(&edits) {
        Ok(()) => {
            if prepared.is_some() {
                crate::workbench::spatial::select_only(editor);
            }
            if let Some(preview) = prepared
                && let Some(key) = crate::assets::key(&preview.owner, &solid.geometry)
            {
                editor.assets.ready.insert(key, preview.asset);
            }
            editor.select(solid.id.clone());
            if let Some(Definition::Assembly(c)) =
                editor.document().as_ref().map(|d| d.definition())
                && c.solids.len() == 1
                && c.integration.children.is_empty()
            {
                crate::viewport::fit(editor);
            }
            open_solid(editor, solid);
        }
        Err(e) => editor.fail(e),
    }
}

pub(crate) fn placement_prompt(editor: &Editor) -> Option<&'static str> {
    if let Some(task) = &editor.construction.primitive {
        Some(task.prompt())
    } else if editor.construction.duplicate.is_some() {
        Some("Duplicate and move · Drag or enter offsets · Return to create")
    } else {
        None
    }
}

pub(crate) fn placement_keys(editor: &mut Editor, ctx: &egui::Context) {
    if editor.construction.primitive.is_some() || editor.construction.duplicate.is_some() {
        return;
    }
    if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        cancel_placement(editor);
    } else if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
        accept_placement(editor);
    }
}

pub(crate) fn connect_target(
    editor: &Editor,
    hit: &crate::viewport::SurfaceHit,
) -> Result<(), String> {
    if let Some((form, end)) = editor
        .construction
        .joint
        .as_ref()
        .and_then(|form| form.endpoint_pick.map(|end| (form, end)))
    {
        return joint_endpoints::compatible(editor, hit, end.other(form));
    }
    let local = local_joint_picker(editor);
    if local && hit.body.scope != editor.occurrence {
        return Err("Choose a surface on a Solid in this Component.".into());
    }
    if editor
        .construction
        .connect_pick
        .as_ref()
        .and_then(Option::as_ref)
        .is_some_and(|first| match first {
            ConnectReference::Solid(id) => id == &hit.id,
            ConnectReference::Surface(first) => first.body == hit.body,
        })
    {
        return Err(if local {
            "Choose a different Solid for this reference.".into()
        } else {
            "Choose a different body".into()
        });
    }
    let graph = editor.graph.as_ref().ok_or("Mechanism is unresolved")?;
    crate::assembly_ui::endpoint(graph, &editor.occurrence, hit).map(|_| ())
}

pub(crate) fn local_joint_picker(editor: &Editor) -> bool {
    editor.construction.connect_pick.is_some() && joint_component(editor).is_some()
}

pub(crate) fn replacing_joint_endpoint(editor: &Editor) -> bool {
    joint_endpoints::replacing(editor)
}

pub(crate) fn fixed_joint_surface(editor: &Editor) -> Option<&crate::viewport::SurfaceHit> {
    joint_endpoints::fixed_surface(editor).or_else(|| {
        editor
            .construction
            .connect_pick
            .as_ref()
            .and_then(Option::as_ref)
            .and_then(ConnectReference::surface)
    })
}

fn accept_connect_hit(editor: &mut Editor, hit: SurfaceHit) {
    editor.construction.connect_feedback = None;
    let Some(first) = editor.construction.connect_pick.take().flatten() else {
        editor.construction.connect_pick = Some(Some(ConnectReference::Surface(hit)));
        return;
    };
    if let Some((a, b)) = local_joint_pair(editor, &first, &hit) {
        start_joint(editor, a, b, [first.surface().cloned(), Some(hit)]);
    } else if let ConnectReference::Surface(first) = first {
        if let Err(error) = crate::assembly_ui::connect_surfaces(editor, &first, &hit) {
            editor.construction.connect_pick = Some(Some(ConnectReference::Surface(first)));
            editor.fail(error);
        }
    } else {
        editor.construction.connect_pick = Some(None);
        editor.construction.connect_feedback = Some("Choose a Solid in this Component.".into());
    }
}

pub(crate) fn local_joint_pair(
    editor: &Editor,
    first: &ConnectReference,
    second: &SurfaceHit,
) -> Option<(Solid, Solid)> {
    let doc = editor.document()?;
    if doc.kind() != Kind::Component
        || first
            .surface()
            .is_some_and(|first| first.body.scope != editor.occurrence)
        || second.body.scope != editor.occurrence
        || first.id() == &second.id
    {
        return None;
    }
    let Definition::Assembly(component) = doc.definition() else {
        return None;
    };
    let solid = |id| {
        component
            .solids
            .iter()
            .find(|solid| &solid.id == id)
            .cloned()
    };
    Some((solid(first.id())?, solid(&second.id)?))
}

pub fn canvas(editor: &mut Editor, response: &egui::Response, ctx: &egui::Context) -> bool {
    if editor.construction.placing.is_some() {
        if response.hovered()
            && let Some(pos) = ctx.pointer_hover_pos()
        {
            let (o, d) = editor.view.ray(editor.canvas, pos);
            let o = DVec3::from_array(crate::camera::canonical(o));
            let d = DVec3::from_array(crate::camera::canonical(d));
            if d.z.abs() > 1e-10 {
                let t = -o.z / d.z;
                if t > 0. {
                    let p = o + d * t;
                    let snap = if ctx.input(|i| i.modifiers.shift) {
                        0.001
                    } else {
                        0.01
                    };
                    let s = editor.construction.placing.as_ref().unwrap();
                    let bottom = match &s.geometry {
                        Geometry::Imported { .. } | Geometry::Cad(_) => {
                            let Some(asset) = editor
                                .construction
                                .prepared_preview()
                                .map(|(_, asset)| asset)
                                .or_else(|| {
                                    let key =
                                        crate::assets::key(editor.active.as_ref()?, &s.geometry)?;
                                    editor.assets.ready.get(&key)
                                })
                            else {
                                return true;
                            };
                            // Decoding already applies node transforms, source axes and scale.
                            asset.bounds.0[2]
                        }
                        _ => -crate::viewport::extent(&s.geometry)[2] * 0.5,
                    };
                    let next = [
                        (p.x / snap).round() * snap,
                        (p.y / snap).round() * snap,
                        -bottom,
                    ];
                    let s = editor.construction.placing.as_mut().unwrap();
                    if s.pose.position != next {
                        s.pose.position = next;
                        editor.revision += 1;
                    }
                    if response.clicked() && !ctx.input(|i| i.modifiers.alt) {
                        accept_placement(editor);
                    }
                }
            }
        }
        return true;
    }
    if joint_endpoints::replacing(editor) {
        if response.clicked() && !crate::ui::click_modifiers(ctx, response).alt {
            let hit = response
                .interact_pointer_pos()
                .and_then(|point| crate::viewport::surface(editor, point));
            joint_endpoints::replace(editor, hit);
        }
        return true;
    }
    if editor.construction.connect_pick.is_some() {
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            cancel(editor);
            return true;
        }
        if response.clicked() && !crate::ui::click_modifiers(ctx, response).alt {
            let hit = response
                .interact_pointer_pos()
                .and_then(|point| crate::viewport::surface(editor, point));
            let hit = hit
                .ok_or_else(|| "Choose a visible surface.".into())
                .and_then(|hit| {
                    connect_target(editor, &hit)?;
                    Ok(hit)
                });
            let Ok(hit) = hit else {
                editor.construction.connect_feedback = hit.err();
                return true;
            };
            accept_connect_hit(editor, hit);
        }
        return true;
    }
    false
}
pub fn show(ctx: &egui::Context, editor: &mut Editor) {
    crate::ui::measurements(ctx, editor);
    if editor.pending.is_some() || editor.error.is_some() || editor.recovery.is_some() {
        return;
    }
    if editor.construction.sketch.is_some() || feature_task_active(editor) {
        return;
    }
    solid_window(ctx, editor);
    solid_export::show(ctx, editor);
}

pub(crate) fn feature_task_active(editor: &Editor) -> bool {
    crate::workbench::spatial::alignment_active(editor)
        || crate::workbench::spatial::move_task_active(editor)
        || crate::workbench::spatial::placement_task_active(editor)
        || crate::assembly_ui::placement_contact::task_active(editor)
        || crate::assembly_ui::current_attachment::active(editor)
        || crate::assembly_ui::surface_attachment::active(editor)
        || crate::assembly_ui::mount_connection::active(editor)
        || crate::assembly_ui::mount::active(editor)
        || local_joint_picker(editor)
        || connecting(editor)
        || picking_cad_target(editor)
        || component_parameters_active(editor)
        || editor.construction.material_assignment.is_some()
        || sketch::operation_active(editor)
        || sketch::picking_plane(editor)
        || editor.construction.solid.as_ref().is_some_and(|form| {
            editor.active.as_ref() == Some(&form.source)
                && form
                    .cad_panel
                    .as_ref()
                    .and_then(CadPanel::feature_title)
                    .is_some()
        })
}

pub(crate) fn component_parameters_active(editor: &Editor) -> bool {
    editor.construction.component_parameters.is_some()
}

pub(crate) fn active_feature_title(editor: &Editor) -> Option<&'static str> {
    if crate::workbench::spatial::alignment_active(editor) {
        return Some("Align");
    }
    if crate::workbench::spatial::move_task_active(editor) {
        return Some("Move");
    }
    if crate::workbench::spatial::placement_task_active(editor)
        || crate::assembly_ui::placement_contact::task_active(editor)
        || crate::assembly_ui::current_attachment::active(editor)
        || crate::assembly_ui::surface_attachment::active(editor)
        || crate::assembly_ui::mount_connection::active(editor)
    {
        return Some("Attach");
    }
    if local_joint_picker(editor) || connecting(editor) {
        return Some("Joint");
    }
    if crate::assembly_ui::mount::active(editor) {
        return Some("Mount");
    }
    if component_parameters_active(editor) {
        return Some(cad_parameters::TITLE);
    }
    if editor.construction.material_assignment.is_some() {
        return Some(material_assignment::TITLE);
    }
    if let Some(target) = &editor.construction.cad_target {
        return Some(target.command.label());
    }
    if let Some(kind) = sketch::operation_kind(editor) {
        return Some(match kind {
            sketch::SweepKind::Extrusion => "Extrude",
            sketch::SweepKind::Revolution => "Revolve",
        });
    }
    cad_modifier(editor)?.1.feature_command()
}

pub(crate) fn feature_task(root: &mut egui::Ui, editor: &mut Editor) -> egui::Rect {
    let key = egui::Id::new(cad_task::PANEL_RECT);
    root.data_mut(|data| data.remove::<egui::Rect>(key));
    show_feature_task(root, editor);
    if !feature_task_active(editor) {
        crate::ui::panels::reset_cad_task(root.ctx());
    }
    root.data(|data| data.get_temp(key))
        .unwrap_or(egui::Rect::NOTHING)
}

fn show_feature_task(root: &mut egui::Ui, editor: &mut Editor) {
    if crate::workbench::spatial::alignment_active(editor) {
        crate::workbench::spatial::alignment_task(root, editor);
        return;
    }
    if crate::workbench::spatial::move_task_active(editor) {
        crate::workbench::spatial::move_task(root, editor);
        return;
    }
    if crate::workbench::spatial::placement_task_active(editor) {
        crate::workbench::spatial::placement_task(root, editor);
        return;
    }
    if crate::assembly_ui::placement_contact::task_active(editor) {
        crate::assembly_ui::placement_contact::task(root, editor);
        return;
    }
    if crate::assembly_ui::current_attachment::active(editor) {
        crate::assembly_ui::current_attachment::task(root, editor);
        return;
    }
    if crate::assembly_ui::surface_attachment::active(editor) {
        crate::assembly_ui::surface_attachment::task(root, editor);
        return;
    }
    if crate::assembly_ui::mount_connection::active(editor) {
        crate::assembly_ui::mount_connection::task(root, editor);
        return;
    }
    if crate::assembly_ui::mount::active(editor) {
        crate::assembly_ui::mount::task(root, editor);
        return;
    }
    if local_joint_picker(editor) {
        joint_endpoints::picker(root, editor);
        return;
    }
    if connecting(editor) {
        joint_window(root, editor);
        return;
    }
    if let Some(task) = editor.construction.material_assignment.take() {
        editor.construction.material_assignment = task.show(root, editor);
        return;
    }
    if let Some(task) = editor.construction.component_parameters.take() {
        editor.construction.component_parameters = task.show(root, editor);
        return;
    }
    poll_cad_target(editor);
    if editor.construction.cad_target.is_some() {
        cad_target_panel(root, editor);
        return;
    }
    if sketch::picking_plane(editor) {
        sketch::choose_start_plane(root, editor);
        return;
    }
    if sketch::operation_active(editor) {
        sketch::operation_panel(root, editor);
        return;
    }
    let Some(mut form) = editor.construction.solid.take() else {
        return;
    };
    let Some(panel) = &mut form.cad_panel else {
        editor.construction.solid = Some(form);
        return;
    };
    let Some(title) = panel.feature_title() else {
        editor.construction.solid = Some(form);
        return;
    };
    let applied = match panel {
        CadPanel::Hole(task) => task.poll(editor, &form.source, form.revision),
        CadPanel::EdgeTreatment(task) => task.poll(editor, &form.source, form.revision),
        CadPanel::Shell(task) => task.poll(editor, &form.source, form.revision),
        CadPanel::Repetition(task) => task.poll(editor, &form.source, form.revision),
        _ => unreachable!("only modeling operations use this Task Panel"),
    };
    let history = panel.editing_feature().cloned();
    if applied {
        clear_preview(editor);
        form.camera.restore(editor);
        if let Some(feature) = history {
            let _ = reveal_cad_feature(editor, &form.solid.id, &feature);
        }
        root.ctx().request_repaint();
        return;
    }
    let editable = editor.editable()
        && editor
            .document()
            .is_some_and(|doc| doc.digest() == form.revision);
    let context = if let Some(feature) = &history {
        let document = editor.document();
        let label = document.as_ref().and_then(|document| {
            document
                .cad_feature_labels(&form.solid.id)
                .find_map(|(id, label)| (id == feature.as_str()).then_some(label))
        });
        Cow::Owned(format!(
            "{} · {}",
            label.unwrap_or(feature.as_str()),
            form.original_name
        ))
    } else {
        Cow::Borrowed(form.original_name.as_str())
    };
    let command = panel.feature_command().unwrap_or(title);
    let cancel = cad_task::panel(
        root,
        title,
        cad_task::Context::Label(&context),
        command,
        |ui| match panel {
            CadPanel::Hole(task) => task.show(ui, editor, &form.source, &form.solid.id, editable),
            CadPanel::EdgeTreatment(task) => {
                task.show(ui, editor, &form.source, &form.solid.id, editable)
            }
            CadPanel::Shell(task) => task.show(ui, editor, &form.source, &form.solid.id, editable),
            CadPanel::Repetition(task) => {
                task.show(ui, editor, &form.source, &form.solid.id, editable)
            }
            _ => unreachable!("only modeling operations use this Task Panel"),
        },
    );
    if cancel {
        clear_preview(editor);
        if let Some(feature) = history {
            form.camera.restore(editor);
            let _ = reveal_cad_feature(editor, &form.solid.id, &feature);
            return;
        }
        form.cad_panel = None;
    }
    editor.construction.solid = Some(form);
}

fn cad_target_panel(root: &mut egui::Ui, editor: &mut Editor) {
    let command = editor
        .construction
        .cad_target
        .as_ref()
        .expect("active target picker")
        .command;
    let guidance = cad_target_guidance(editor, command);
    let target = editor
        .construction
        .cad_target
        .as_mut()
        .expect("active target picker");
    let (label, action) = command.selection_label();
    let working = target.pending.is_some();
    let cancel = cad_task::panel(
        root,
        command.label(),
        cad_task::Context::Pick,
        command.label(),
        |ui| {
            cad_task::body(ui, |ui| {
                if cad_task::selection(ui, label, action, !working, !working) {
                    target.feedback = None;
                }
                if working {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Checking geometry…");
                    });
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(50));
                } else if let Some(feedback) = &target.feedback {
                    ui.colored_label(theme::WARNING.color(), feedback);
                } else {
                    ui.weak(guidance);
                }
            });
            cad_task::actions(ui, command.apply_label(), false).cancel
        },
    );
    if cancel {
        self::cancel(editor);
    }
}

pub(crate) fn exporting_solid(editor: &Editor) -> bool {
    editor.construction.export.is_some()
}

pub(crate) fn cancel_solid_export(editor: &mut Editor) {
    editor.construction.export = None;
}
fn clear_preview(editor: &mut Editor) {
    if editor.construction.graph.take().is_some() {
        editor.revision = editor.revision.wrapping_add(1);
    }
}
pub fn cancel(editor: &mut Editor) -> bool {
    let mut changed = sketch::cancel(editor);
    changed |= editor.construction.cad_target.take().is_some();
    changed |= editor.construction.component_parameters.take().is_some();
    if editor.construction.material_assignment.take().is_some() {
        clear_preview(editor);
        changed = true;
    }
    changed |= editor.construction.import.cancel();
    if let Some(form) = editor.construction.solid.take() {
        if form.fields.has_changes() {
            clear_fields(editor, &form.source, &form.solid.id);
        }
        form.camera.restore(editor);
        clear_preview(editor);
        changed = true;
    }
    changed |= editor.construction.joint.take().is_some();
    changed |= editor.construction.cancel_placement();
    if editor.construction.connect_pick.take().is_some() {
        changed = true;
    }
    editor.construction.connect_feedback = None;
    if changed {
        editor.construction.joint_preview = None;
        editor.revision = editor.revision.wrapping_add(1);
    }
    changed
}
fn solid_window(ctx: &egui::Context, editor: &mut Editor) {
    if editor.construction.solid.as_ref().is_some_and(|form| {
        editor
            .document()
            .is_some_and(|doc| doc.digest() != form.revision)
    }) {
        refresh_clean(editor);
    }
    let Some(mut form) = editor.construction.solid.take() else {
        return;
    };
    if editor.active.as_ref() != Some(&form.source) {
        clear_preview(editor);
        editor.construction.solid = Some(form);
        return;
    }
    let mut open = true;
    let mut apply = false;
    let mut cancel = false;
    let mut edit_sweep = None;
    let mut edit_feature = None;
    let mut edit_sketch = None;
    let mut cad_tool = None;
    let mut back_from_cad = false;
    let mut assign_material = None;
    let mut replacement_action = step_replacement::Action::Wait;
    if let Some(task) = form.replacement.take() {
        match task.poll(editor, &form.source, &form.original) {
            Ok(next) => form.replacement = next,
            Err(error) => form.error = Some(error),
        }
    }
    let cad_applied = match &mut form.cad_panel {
        Some(CadPanel::Parameters(task)) => task.poll(editor, &form.source, form.revision),
        Some(CadPanel::Features(task)) => {
            task.poll(editor, &form.source, &form.solid.id, form.revision)
        }
        _ => false,
    };
    if cad_applied {
        clear_preview(editor);
        if matches!(form.cad_panel, Some(CadPanel::Features(_))) {
            refresh_solid_form(editor, form);
        } else {
            form.camera.restore(editor);
        }
        return;
    }
    let (unit, factor) = length_display(editor);
    let source_current = editor
        .document()
        .is_some_and(|doc| doc.digest() == form.revision);
    let title = if form.materials.creating_assignment() {
        "Create material · Assign to Solid".into()
    } else {
        format!("{} · Solid", form.original_name)
    };
    let window=widgets::dialog::object_editor(ctx,title).route("solid-editor").id(egui::Id::new(("solid-properties", &editor.active, &form.solid.id))).open(&mut open).show(ctx,|ui| widgets::numeric::form_scope(ui, |ui| {
        form.fields.valid=true;
        let editable=editor.editable() && editor.construction.sketch.is_none();
        if let Some(panel) = &mut form.cad_panel {
            back_from_cad = match panel {
                CadPanel::Parameters(task) => task.show(ui, editor, &form.source, &form.solid.id, editable && source_current),
                CadPanel::Features(task) => match task.show(ui, editor, &form.source, &form.solid.id, editable && source_current) {
                    cad_features::Action::Wait => false,
                    cad_features::Action::Back => true,
                    cad_features::Action::EditSweep(feature) => {
                        edit_sweep = Some((feature, true));
                        true
                    }
                    cad_features::Action::EditFeature(feature) => {
                        edit_feature = Some(feature);
                        true
                    }
                    cad_features::Action::EditSketch(sketch) => {
                        edit_sketch = Some(sketch);
                        true
                    }
                },
                _ => unreachable!("modeling operations are docked outside the Solid Inspector"),
            };
            return;
        }
        if let Some(task) = &form.replacement {
            replacement_action = task.show(ui, editable && source_current);
            if let Some(error) = &form.error {
                ui.colored_label(theme::ERROR.color(), error);
            }
            return;
        }
        if form.materials.showing_editor() {
            let result = form.materials.assignment_editor(ui, editable && source_current, Some((&form.name, form.error.as_deref())), |id, target| {
                let mut solid = form.solid.clone();
                if let Some(target) = target {
                    target.apply_to_solid(&mut solid, MaterialRef::Local(id.clone()));
                }
                editor.document().map_or_else(Vec::new, |doc| doc.material_users_with_solid(id, &solid, &form.name))
            });
            if let Some((target, material)) = result {
                let mut solid = form.solid.clone();
                target.apply_to_solid(&mut solid, material);
                assign_material = Some(solid);
            }
            if !form.materials.showing_editor() {
                form.solid.regions.retain(|region| region.cylinder.is_some() || region.physical != MaterialRef::Default);
            }
            return;
        }
        widgets::tabs::select(ui, egui::Id::new(("solid-section", &form.solid.id)), &mut form.section, &["Geometry", "Appearance", "Physics"]);
        if form.section == 0 {
            let disabled = if editor.design_draft.is_some() {
                Some("Finish the Component before exporting its Solid.")
            } else if !source_current || form.has_draft() {
                Some("Apply or cancel the current Solid edits before exporting.")
            } else if !crate::assets::SolidExport::supports(&form.original.geometry) {
                Some("GLB is a display mesh. Choose a primitive, CAD Solid or STEP source.")
            } else {
                None
            };
            let response = widgets::button::icon_action(
                ui, Icon::Save, "Export Solid…", widgets::Action::Ordinary,
                disabled.is_none() && !exporting_solid(editor),
            );
            let response = if let Some(reason) = disabled {
                response.on_disabled_hover_text(reason)
            } else {
                response.on_hover_text("Export this Solid’s applied geometry as STEP, STL or 3MF.")
            };
            if response.clicked() {
                form.error = solid_export::begin(ctx, editor, &form.source, &form.solid.id).err();
            }
        }
        ui.add_enabled_ui(editable,|ui| {
            let fields = |ui: &mut egui::Ui| {
            if form.section==0 {
            widgets::text_field::labeled(ui, "Name", &mut form.name);
            crate::workbench::relationships::related(ui, editor, &form.solid.id);

            let can_edit_cad = source_current && !form.has_draft();
            match &mut form.solid.geometry {
                Geometry::Box(s)=>*s=form.fields.vector(ui, "size", "Dimensions", *s, (unit, factor), true),
                Geometry::Sphere(r)=>*r=form.fields.number(ui, "radius", "Radius", *r, (unit, factor), true),
                Geometry::Cylinder{radius,length}|Geometry::Capsule{radius,length}=>{
                    *radius=form.fields.number(ui, "radius", "Radius", *radius, (unit, factor), true);
                    *length=form.fields.number(ui, "length", "Length", *length, (unit, factor), true);
                }
                Geometry::Imported{asset,scale,up,forward}=>{
                    let format = crate::model::GeometryFormat::from_path(Path::new(asset.as_str()))
                        .map_or("geometry", crate::model::GeometryFormat::label);
                    if widgets::button::animated_icon_action(ui,crate::ui::icons::Icon::Solid,"Open in CAD…",!crate::code_editor::busy(editor)&&!crate::code_editor::launching(editor)).on_hover_text("Open this Solid's original geometry in a CAD tool.").clicked() {
                        let selected=crate::assets::key(&form.source,&Geometry::Imported{asset:asset.clone(),scale:*scale,up:*up,forward:*forward});
                        match selected.as_ref().and_then(crate::assets::Key::file_path) {
                            Some(path) if editor.resolved.as_ref().is_some_and(|r|r.assets.contains(path))=>{
                                if let Err(error)=crate::code_editor::open_solid(editor,&form.source,path) {form.error=Some(error);}
                            }
                            _=>form.error=Some("The authored geometry file is missing or outside this resolved package. Restore or replace its source reference before opening an editor.".into()),
                        }
                    }
                    if editable {
                        ui.weak("Edits to this file update every Solid that uses it. Restart an existing Run to load them.");
                    }
                    widgets::dialog::disclosure(ui, &format!("{format} file details"), egui::Id::new("solid-geometry-file"), false, |ui| {
                        ui.label("Path in project");
                        ui.add(egui::Label::new(asset.as_str()).wrap().selectable(true));
                    });
                    *scale=form.fields.number(ui, "scale", "Uniform scale", *scale, ("", 1.), true);
                    for (label, direction) in [("Source up", up), ("Source forward", forward)] {
                        widgets::form::stacked_choice(ui, label, label, direction.name(), |ui| {
                            for axis in axes() {
                                widgets::form::menu_choice(ui, direction, axis, axis.name());
                            }
                        });
                    }
                    if let Some(asset)=crate::assets::key(&form.source,&form.solid.geometry).and_then(|key|editor.assets.ready.get(&key)) {
                        for (label,point) in [("Minimum",asset.bounds.0),("Maximum",asset.bounds.1)] {
                            ui.label(format!("Bounds {label}: [{}] {unit}",point.map(|value|crate::ui::quantity::compact(value/factor,3)).join(", ")));
                        }
                    }
                }
                Geometry::Cad(cad) => {
                    let has_features = !cad.features.is_empty();
                    let has_room = cad.features.len() < CadGeometry::MAX_FEATURES;
                    let can_add = can_edit_cad && has_room;
                    let can_repeat = cad.active_features().any(|feature| feature.operation.can_repeat());
                    if !has_features {
                        match &mut cad.base {
                            CadBase::Box { size, .. } => {
                                *size = form.fields.vector(ui, "size", "Dimensions", *size, (unit, factor), true);
                            }
                            CadBase::Cylinder { radius, length, .. } => {
                                *radius = form.fields.number(ui, "radius", "Radius", *radius, (unit, factor), true);
                                *length = form.fields.number(ui, "length", "Length", *length, (unit, factor), true);
                            }
                            _ => {}
                        }
                    }
                    if let Some(kind) = sketch::edit_kind(cad) {
                        let base = cad.base.id().clone();
                        if ui
                            .add_enabled(can_edit_cad, egui::Button::new(kind.edit_label()))
                            .on_hover_text("Review the operation using its linked Sketch profile.")
                            .clicked()
                        {
                            edit_sweep = Some((base, false));
                        }
                    }
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(can_edit_cad, egui::Button::new("Edit CAD Parameters…"))
                            .clicked()
                        {
                            cad_tool = Some(CadTool::Parameters);
                        }
                        if has_features
                            && ui.add_enabled(can_edit_cad, egui::Button::new("Edit CAD Features…")).clicked()
                        {
                            cad_tool = Some(CadTool::Features);
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        if ui.add_enabled(can_add, egui::Button::new("Add Hole…"))
                            .on_disabled_hover_text(if has_room {
                                "Finish the current Solid edit before adding a hole."
                            } else {
                                "A CAD Solid can contain up to 64 features."
                            })
                            .clicked()
                        {
                            cad_tool = Some(CadTool::Hole);
                        }
                        for (label, treatment) in [
                            ("Add Fillet…", cad_edge_treatment::Kind::Fillet),
                            ("Add Chamfer…", cad_edge_treatment::Kind::Chamfer),
                        ] {
                            if ui.add_enabled(can_add, egui::Button::new(label)).clicked() {
                                cad_tool = Some(CadTool::EdgeTreatment(treatment));
                            }
                        }
                        if ui.add_enabled(can_add, egui::Button::new("Add Shell…")).clicked() {
                            cad_tool = Some(CadTool::Shell);
                        }
                        if can_repeat {
                            for (label, mirror) in [("Pattern…", false), ("Mirror…", true)] {
                                if ui.add_enabled(can_add, egui::Button::new(label)).clicked() {
                                    cad_tool = Some(CadTool::Repetition { mirror });
                                }
                            }
                        }
                    });
                }
            }
            if ui.add_enabled(source_current && !form.has_draft() && form.solid.regions.is_empty(), egui::Button::new("Replace geometry…"))
                .on_hover_text("Review an external STEP as the new base for this Solid.")
                .clicked() {
                form.error = None;
                form.replacement = Some(step_replacement::Task::start());
            }
            }
            if form.section==0 {
                if form.fields.unreviewed.iter().any(|key| key.starts_with("construction.position") || key.starts_with("construction.rotation")) {
                    widgets::dialog::reveal_disclosure(ui, egui::Id::new("solid-pose"));
                }
                let pose = widgets::dialog::disclosure(ui, "Position & Rotation", egui::Id::new("solid-pose"), false, |ui| {
            form.solid.pose.position=form.fields.vector(ui, "position", "Position", form.solid.pose.position, (unit, factor), false);
            let (x,y,z)=DQuat::from_array(form.solid.pose.rotation).to_euler(EulerRot::XYZ);
            let angles=form.fields.vector(ui, "rotation", "Rotation XYZ", [x.to_degrees(),y.to_degrees(),z.to_degrees()], ("deg", 1.), false);
            if angles!=[x.to_degrees(),y.to_degrees(),z.to_degrees()] {form.solid.pose.rotation=DQuat::from_euler(EulerRot::XYZ,angles[0].to_radians(),angles[1].to_radians(),angles[2].to_radians()).to_array();}
                });
                if pose.header_response.clicked() && pose.body_response.is_some() {
                    pose.header_response.scroll_to_me(Some(egui::Align::Min));
                }
            }
            if form.section==1 {
                solid_appearance(ui, &mut form, editor);
            }
            if form.section == 2 {
                solid_physics(ui, &mut form, editor, (unit, factor));
            }
            form.numeric_valid = widgets::numeric::form_valid(ctx);
            if source_current {
                ui.add_space(6.);
                ui.weak(if form.has_draft() { "Unapplied changes" } else { "Applied settings" });
            }
            if let Some(error)=&form.error {ui.colored_label(theme::ERROR.color(),error);}
            if !source_current{ui.colored_label(theme::WARNING.color(),"Source changed. Close and reopen this Solid to review current values.");}
            if matches!(form.solid.geometry,Geometry::Imported{..}) && form.solid.geometry != form.original.geometry {
                ui.weak("Apply prepares the changed import. The viewport retains its previous source geometry until then.");
            }
            if !form.fields_valid(){ui.colored_label(theme::WARNING.color(),"Review unfinished fields in the editor sections, or Cancel to discard the draft.");}
            if !form.physics_valid() && form.section != 2 {
                ui.weak("Review mass and collision settings in Physics before applying.");
            }
            };
            let footer = if widgets::dialog::uses_compact_footer(ctx) { 48. } else { 64. };
            widgets::dialog::compact_body_with_footer(ui, "solid-properties-body", footer, fields);
        });
        let draft = form.has_draft();
        let actions = widgets::dialog::Footer {
            accept: if draft { "Apply" } else { "" },
            enabled: editable
                && form.changed()
                && source_current
                && form.fields.valid
                && form.fields_valid()
                && form.materials.valid()
                && form.numeric_valid
                && form.physics_valid(),
            dismiss: if draft { "Cancel" } else { "Done" },
            remove: None,
        }.show(ui);
        apply = actions.accept;
        cancel = actions.dismiss;
    }));
    if let Some(window) = window {
        form.camera.update_panel(editor, window.response.rect);
    }
    if open
        && !form.has_draft()
        && let Some(tool) = cad_tool
    {
        form.cad_panel = cad_panel(editor, &form, tool);
    }
    if back_from_cad {
        form.cad_panel = None;
    }
    if (edit_sketch.is_some() || edit_sweep.is_some() || edit_feature.is_some())
        && open
        && !cancel
        && !form.has_draft()
    {
        form.camera.restore(editor);
        clear_preview(editor);
        if let Some((feature, return_to_history)) = edit_sweep {
            sketch::begin_edit(editor, &form.solid, &feature, return_to_history);
        } else if let Some(feature) = edit_feature {
            begin_cad_feature_edit(editor, &form.solid, &feature);
        } else if let Some(id) = edit_sketch {
            open_sketch(editor, &id);
        }
        return;
    }
    match replacement_action {
        step_replacement::Action::Back => {
            form.replacement = None;
            form.error = None;
        }
        step_replacement::Action::Apply => {
            if let Some(step_replacement::Task::Review(proposal)) = form.replacement.take() {
                match step_replacement::apply(editor, &form.source, form.revision, &proposal) {
                    Ok(()) => {
                        form.camera.restore(editor);
                        clear_preview(editor);
                        return;
                    }
                    Err(error) => {
                        form.error = Some(error);
                        form.replacement = Some(step_replacement::Task::Review(proposal));
                    }
                }
            }
        }
        step_replacement::Action::Wait => {}
    }
    if form.replacement.is_some() && open {
        editor.construction.solid = Some(form);
        return;
    }
    if let Some(solid) = assign_material {
        let mut edits = form.materials.edits();
        edits.push(Edit::ReplaceSolid(solid));
        match editor.apply(&edits) {
            Ok(()) => {
                form.materials.finish_assignment(true);
                form.error = None;
                form.solid = form.original.clone();
                form.materials = crate::ui::material::Draft::new(
                    &editor.document().expect("applied Solid source"),
                );
                editor.construction.solid = Some(form);
                clear_preview(editor);
                refresh_clean(editor);
                return;
            }
            Err(error) => form.error = Some(error),
        }
    }
    let mut edits = form.materials.edits();
    edits.push(Edit::ReplaceSolid(form.solid.clone()));
    let previewable = form.numeric_valid
        && form.fields.valid
        && form.fields_valid()
        && form.materials.valid()
        && form.physics_valid()
        && (form.solid != form.original || form.materials.changed())
        && editor
            .document()
            .is_some_and(|doc| doc.digest() == form.revision)
        && (!matches!(form.solid.geometry, Geometry::Imported { .. })
            || form.solid.geometry == form.original.geometry);
    if previewable {
        let definitions = form.materials.changed_definitions();
        let unchanged = form.previewed.as_ref().is_some_and(|(solid, materials)| {
            solid == &form.solid && materials.iter().eq(definitions)
        });
        if !unchanged {
            editor.construction.graph = crate::mechanism_edit::preview_graph(editor, &edits).ok();
            form.previewed = Some((
                form.solid.clone(),
                form.materials.changed_definitions().cloned().collect(),
            ));
            editor.revision = editor.revision.wrapping_add(1);
        }
    } else {
        clear_preview(editor);
        form.previewed = None;
    }
    if apply {
        let result = (|| {
            let doc = editor.document().ok_or("source closed")?;
            if doc.digest() != form.revision {
                return Err("Source changed while this editor was open. Cancel and reopen to review the current definition.".into());
            }
            let next = edits.iter().try_fold((*doc).clone(), |source, edit| {
                source.apply(edit).map_err(|error| error.to_string())
            })?;
            if !next.is_valid() {
                return Err(next
                    .issues()
                    .iter()
                    .map(|i| i.diagnostic.to_string())
                    .collect::<Vec<_>>()
                    .join("\n"));
            }
            if form.name != form.original_name {
                edits.push(Edit::Rename {
                    id: form.solid.id.clone(),
                    label: form.name.clone(),
                });
            }
            editor.apply(&edits)?;
            clear_fields(editor, &form.source, &form.solid.id);
            Ok::<_, String>(())
        })();
        match result {
            Ok(()) => {
                form.camera.restore(editor);
                clear_preview(editor);
                return;
            }
            Err(e) => form.error = Some(e),
        }
    }
    if !open || cancel {
        clear_fields(editor, &form.source, &form.solid.id);
        form.camera.restore(editor);
        clear_preview(editor);
        return;
    }
    if editor.editable() {
        form.fields.persist(editor, &form.source, &form.solid.id);
    }
    editor.construction.solid = Some(form);
}
fn solid_appearance(ui: &mut egui::Ui, form: &mut SolidForm, editor: &mut Editor) {
    let visual = &mut form.solid.visual;
    if matches!(form.solid.geometry, Geometry::Imported { .. }) {
        form.fields.discard_color("surface-color");
        let label = ui.label("Color source");
        let mut override_color = visual.import_color.is_some();
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 12.;
            widgets::form::radio_options(
                ui,
                label.id,
                &mut override_color,
                &[(false, "Imported colors"), (true, "Override color")],
            );
        });
        if override_color {
            let [r, g, b, _] = visual.surface_color(None);
            visual.import_color = Some(form.fields.color(
                ui,
                "import-color",
                "Surface color",
                visual.import_color.unwrap_or([r, g, b]),
            ));
            ui.weak("Keeps the imported transparency.");
        } else {
            form.fields.discard_color("import-color");
            visual.import_color = None;
        }
    } else {
        let material = form.materials.resolve(&form.solid.physical);
        let label = ui.label("Color source");
        let mut override_color = visual.color.is_some();
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 12.;
            widgets::form::radio_options(
                ui,
                label.id,
                &mut override_color,
                &[(false, "Physical material"), (true, "Override color")],
            );
        });
        if override_color {
            visual.color = Some(form.fields.color(
                ui,
                "surface-color",
                "Surface color",
                visual.surface_color(material.as_ref()),
            ));
        } else {
            form.fields.discard_color("surface-color");
            visual.color = None;
            if let Some(material) = &material {
                widgets::inspector::readout(ui, "Material", material.name(), "");
            }
        }
    }

    if editor.view.cad_display == crate::camera::CadDisplay::ColorByComponent
        && widgets::button::action(ui, "Show Solid colors", widgets::Action::Ordinary, true)
            .on_hover_text("Switch the viewport from Color by Component to Shaded with Edges.")
            .clicked()
    {
        editor.view.cad_display = crate::camera::CadDisplay::ShadedWithEdges;
    }
}

fn solid_physics(ui: &mut egui::Ui, form: &mut SolidForm, editor: &Editor, length: (&str, f64)) {
    let material_create_enabled = !form.changed() && form.fields_valid() && form.numeric_valid;
    let imported = matches!(form.solid.geometry, Geometry::Imported { .. });
    let asset = crate::assets::key(&form.source, &form.solid.geometry)
        .and_then(|key| editor.assets.ready.get(&key))
        .map(std::sync::Arc::as_ref);
    ui.strong("Physical material");
    form.materials.pick(
        ui,
        &mut form.solid.physical,
        crate::ui::material::Assignment::Solid,
        None,
        material_create_enabled,
    );
    ui.separator();
    let collision = |collider| match collider {
        Collider::Exact => "Exact primitive",
        Collider::Convex => "Convex hull",
        Collider::Compound => "Convex parts",
        Collider::Cylinders => "Contact cylinders",
        Collider::StaticMesh => "Fixed triangle mesh",
    };

    let label = collision(form.solid.collider);
    if imported && form.solid.collider != Collider::Cylinders {
        widgets::form::choice(ui, "collision-policy", "Collision shape", label, |ui| {
            for policy in [Collider::Convex, Collider::Compound, Collider::StaticMesh] {
                ui.selectable_value(&mut form.solid.collider, policy, collision(policy));
            }
        });
    } else {
        widgets::inspector::readout(ui, "Collision shape", label, "");
    }
    match form.solid.collider {
        Collider::StaticMesh => {
            ui.weak("Keeps concave surfaces. Use a fixed placement for this single-Solid System.");
        }
        Collider::Cylinders => {
            ui.weak("The System XML defines these cylinders and their dimensions.");
        }
        Collider::Convex if !form.solid.regions.is_empty() => {
            ui.colored_label(
                theme::WARNING.color(),
                "Clear region assignments below before using a convex hull.",
            );
            if ui.button("Clear region assignments").clicked() {
                form.solid.regions.clear();
            }
        }
        _ => {}
    }

    if form.solid.collider == Collider::Compound
        && let Some(asset) = asset
        && let Err(error) = &asset.volumes
    {
        ui.colored_label(
            theme::WARNING.color(),
            format!("Convex parts unavailable. Choose Convex hull or repair the source geometry. {error}"),
        );
    }
    let materials = form.materials.capture_solid(&form.solid);
    let result = |solid: &Solid| {
        materials
            .clone()
            .and_then(|m| mechanics::mass(solid, &m, asset))
    };
    let mut manual = matches!(form.solid.mass, MassProperties::Manual { .. });
    let calculated = if manual {
        let mut solid = form.solid.clone();
        solid.mass = MassProperties::Derived;
        result(&solid)
    } else {
        result(&form.solid)
    };
    widgets::form::choice(
        ui,
        "mass-mode",
        "Mass properties",
        if manual { "Manual" } else { "Calculated" },
        |ui| {
            ui.add_enabled_ui(calculated.is_ok(), |ui| {
                ui.selectable_value(&mut manual, false, "Calculated");
            });
            ui.selectable_value(&mut manual, true, "Manual");
        },
    );
    let switched = manual != matches!(form.solid.mass, MassProperties::Manual { .. });
    if switched {
        if manual {
            form.solid.manual_mass_review = form.original.manual_mass_review;
            form.solid.mass = form.manual_draft.take().unwrap_or_else(|| {
                calculated.as_ref().map_or(
                    MassProperties::Manual {
                        mass: 0.,
                        center: [0.; 3],
                        inertia: [0.; 6],
                    },
                    |(properties, _)| mechanics::manual_mass(*properties),
                )
            });
        } else {
            form.manual_draft = Some(std::mem::replace(
                &mut form.solid.mass,
                MassProperties::Derived,
            ));
            form.solid.manual_mass_review = false;
        }
    }
    let current = if manual {
        result(&form.solid)
    } else {
        calculated
    };
    match current {
        Ok((properties, _)) if form.solid.mass.is_valid() => {
            widgets::inspector::numeric_readout(ui, "Mass", properties.mass() * 1000., "g");
            let center = properties
                .local_com
                .to_array()
                .map(|value| crate::ui::quantity::compact_trimmed(value / length.1, 4));
            widgets::inspector::readout(ui, "Center in Solid", &center.join(", "), length.0);
        }
        Ok(_) => {
            ui.colored_label(
                theme::WARNING.color(),
                "Enter a positive mass and a valid inertia tensor.",
            );
        }
        Err(error) => {
            ui.colored_label(theme::WARNING.color(), error);
        }
    }
    if imported && (form.solid.collider != Collider::Convex || !form.solid.regions.is_empty()) {
        physical_regions(
            ui,
            &mut form.solid,
            &mut form.materials,
            asset,
            material_create_enabled,
        );
    }
    if manual {
        if form.solid.manual_mass_review {
            ui.colored_label(
                theme::WARNING.color(),
                "Review manual mass and inertia for the changed geometry.",
            );
        }
        if switched
            || form
                .fields
                .unreviewed
                .iter()
                .any(|key| is_manual_mass_field(key))
        {
            widgets::dialog::reveal_disclosure(ui, egui::Id::new("solid-mass"));
        }
        widgets::dialog::disclosure(
            ui,
            "Manual mass inputs",
            egui::Id::new("solid-mass"),
            false,
            |ui| {
                ui.weak(
                    "Manual mass and inertia replace the values calculated from material density.",
                );
                if form.solid.manual_mass_review
                    && ui.button("Confirm manual mass and inertia").clicked()
                {
                    form.solid.manual_mass_review = false;
                }
                if let MassProperties::Manual {
                    mass,
                    center,
                    inertia,
                } = &mut form.solid.mass
                {
                    *mass = form.fields.number_with_spec(
                        ui,
                        "mass",
                        "Mass",
                        *mass,
                        ("kg", 1.),
                        |spec| {
                            spec.hard_range = Some(f64::MIN_POSITIVE..=1e12);
                            spec.precision = 6;
                            spec.trim_trailing_zeros = true;
                            spec.step = 0.001;
                        },
                    );
                    *center =
                        form.fields
                            .vector(ui, "center", "Center of mass", *center, length, false);
                    for (index, label) in ["Ixx", "Iyy", "Izz", "Ixy", "Ixz", "Iyz"]
                        .into_iter()
                        .enumerate()
                    {
                        inertia[index] = form.fields.number(
                            ui,
                            label,
                            label,
                            inertia[index],
                            ("kg m²", 1.),
                            index < 3,
                        );
                    }
                }
            },
        );
    }
    widgets::dialog::disclosure(
        ui,
        "Advanced dynamics",
        egui::Id::new("solid-damping"),
        false,
        |ui| {
            form.solid.linear_damping = form.fields.number(
                ui,
                "linear_damping",
                "Linear damping",
                form.solid.linear_damping,
                ("s⁻¹", 1.),
                false,
            );
            form.solid.angular_damping = form.fields.number(
                ui,
                "angular_damping",
                "Angular damping",
                form.solid.angular_damping,
                ("s⁻¹", 1.),
                false,
            );
            ui.weak("A zero rolling resistance arm gives free rolling.");
            form.solid.rolling_resistance_m = form.fields.number(
                ui,
                "rolling_resistance",
                "Rolling resistance arm",
                form.solid.rolling_resistance_m,
                ("mm", 0.001),
                false,
            );
            form.fields.valid &= form.solid.linear_damping >= 0.
                && form.solid.angular_damping >= 0.
                && form.solid.rolling_resistance_m >= 0.;
        },
    );
}

fn is_manual_mass_field(field: &str) -> bool {
    field.starts_with("construction.mass@")
        || field.starts_with("construction.center")
        || field.starts_with("construction.I")
}

fn axes() -> [crate::model::Axis; 6] {
    use crate::model::Axis::*;
    [
        PositiveX, NegativeX, PositiveY, NegativeY, PositiveZ, NegativeZ,
    ]
}

pub(crate) fn default_joint_limits(kind: JointKind, initial: f64) -> [f64; 2] {
    if kind == JointKind::Linear {
        [initial - 0.05, initial + 0.05]
    } else {
        [-std::f64::consts::PI, std::f64::consts::PI]
    }
}

fn joint_anchor(editor: &Editor, form: &JointForm) -> [f64; 3] {
    let (unit, factor) = length_display(editor);
    std::array::from_fn(|index| {
        let field = format!("construction.anchor{index}");
        if let Some(text) = form.fields.values.get(&format!("{field}@{unit}")) {
            widgets::numeric::Spec::new(unit, 0.01)
                .parse(text)
                .unwrap_or(f64::NAN)
                * factor
        } else {
            form.fields
                .values
                .get(&format!("{field}@m"))
                .and_then(|text| widgets::numeric::Spec::new("m", 0.01).parse(text).ok())
                .unwrap_or(f64::NAN)
        }
    })
}

fn commit_joint(editor: &mut Editor, form: &JointForm) -> Result<(), String> {
    if editor.document().ok_or("source closed")?.digest() != form.revision {
        return Err("Source changed. Cancel and review before connecting.".into());
    }
    if form.kind != JointKind::Fixed && !form.axis_confirmed {
        return Err("Choose the Joint axis before connecting these Solids".into());
    }
    let number = |key: &str| {
        let unit = key.rsplit('@').next().unwrap_or("");
        form.fields
            .values
            .get(key)
            .ok_or_else(|| format!("Missing {key}"))
            .and_then(|s| widgets::numeric::Spec::new(unit, 0.01).parse(s))
    };
    let anchor = joint_anchor(editor, form);
    let axis = DVec3::from_array(std::array::from_fn(|i| {
        number(&format!("construction.axis{i}@")).unwrap_or(f64::NAN)
    }));
    if !axis.is_finite() || axis.length() < 1e-9 {
        return Err("Choose a nonzero finite Joint axis".into());
    }
    let axis = axis.normalize();
    let mut b = form.b.clone();
    let mut edits = Vec::new();
    if form.align {
        b.pose = form
            .aligned
            .ok_or("Pick explicit surfaces before using Align")?;
        let graph = editor.graph.as_ref().ok_or("Mechanism is unresolved")?;
        let address = |id: &ObjectId| crate::assembly::Address {
            scope: editor.occurrence.clone(),
            object: id.clone(),
        };
        let nodes = graph
            .bodies
            .keys()
            .filter(|a| a.scope.starts_with(&editor.occurrence))
            .cloned()
            .collect();
        let groups = graph.groups(&nodes);
        let group = groups
            .iter()
            .find(|g| g.contains(&address(&b.id)))
            .ok_or("Moving Solid is missing")?;
        if group.contains(&address(&form.a.id)) {
            return Err("Align surfaces would move an already connected body against itself. Use Keep positions or disconnect the existing connection.".into());
        }
        let base = graph.placements[&editor.occurrence];
        let local_delta = mechanics::compose(
            b.pose,
            mechanics::source(mechanics::rigid(form.b.pose).inverse()),
        );
        let delta = mechanics::compose(
            mechanics::compose(base, local_delta),
            mechanics::source(mechanics::rigid(base).inverse()),
        );
        edits.extend(crate::mechanism_edit::group_edits(
            graph,
            editor.document().unwrap().definition(),
            &editor.occurrence,
            group,
            delta,
        )?);
    }
    let [frame_a, frame_b] = mechanics::joint_frames(form.a.pose, b.pose, anchor)?;
    let limits = if form.kind == JointKind::Fixed || !form.limited {
        None
    } else {
        let (unit, factor) = if form.kind == JointKind::Rotational {
            if editor.preferences.angle_unit == "rad" {
                ("rad", 1.)
            } else {
                ("deg", std::f64::consts::PI / 180.)
            }
        } else {
            length_display(editor)
        };
        Some([
            number(&format!("construction.minimum@{unit}"))? * factor,
            number(&format!("construction.maximum@{unit}"))? * factor,
        ])
    };
    let joint = Joint {
        id: id("joint"),
        kind: form.kind,
        a: form.a.id.clone(),
        b: b.id,
        frame_a,
        frame_b,
        collide: true,
        axis: axis.to_array(),
        initial: 0.,
        limits,
        actuation: None,
        encoder: None,
        brake: None,
        mechanics: None,
    };
    let mut next = (*editor.document().unwrap()).clone();
    let label = format!(
        "{} ↔ {}",
        next.object_name(&joint.a),
        next.object_name(&joint.b)
    );
    let joint_id = joint.id.clone();
    edits.push(Edit::AddJoint(joint));
    edits.push(Edit::Rename {
        id: joint_id,
        label,
    });
    for edit in &edits {
        next = next.apply(edit).map_err(|e| e.to_string())?;
    }
    if !next.is_valid() {
        return Err(next
            .issues()
            .iter()
            .map(|i| i.diagnostic.to_string())
            .collect::<Vec<_>>()
            .join("\n"));
    }
    editor.apply(&edits)
}
pub(crate) fn axis_name(axis: [f64; 3]) -> &'static str {
    let Some(axis) = DVec3::from_array(axis).try_normalize() else {
        return "Choose a nonzero axis";
    };
    for i in 0..3 {
        if axis[i].abs() > 1. - 1e-8 {
            return [["+X", "-X"], ["+Y", "-Y"], ["+Z", "-Z"]][i][usize::from(axis[i] < 0.)];
        }
    }
    "Custom direction · viewport arrow"
}
pub(crate) fn joint_guide(editor: &Editor) -> Option<(Pose, [f64; 3], JointKind, bool)> {
    let form = editor.construction.joint.as_ref()?;
    if form.endpoint_pick.is_some()
        || editor.active.as_ref() != Some(&form.source)
        || editor
            .document()
            .is_none_or(|document| document.digest() != form.revision)
    {
        return None;
    }
    let anchor = joint_anchor(editor, form);
    let axis = joint_motion::direction(form)?;
    if !anchor.iter().all(|v| v.is_finite()) {
        return None;
    }
    Some((
        Pose {
            position: anchor,
            ..Default::default()
        },
        axis.to_array(),
        form.kind,
        form.kind != JointKind::Fixed && form.axis_confirmed,
    ))
}
fn joint_window(root: &mut egui::Ui, editor: &mut Editor) {
    let Some(mut form) = editor.construction.joint.take() else {
        return;
    };
    if editor.active.as_ref() != Some(&form.source) {
        editor.construction.joint = Some(form);
        return;
    }
    let ctx = root.ctx().clone();
    let actions = cad_task::panel(
        root,
        "Create Joint",
        cad_task::Context::None,
        "Joint",
        |ui| {
            form.fields.valid = true;
            cad_task::body(ui, |ui| {
                if let Some(doc) = editor.document() {
                    joint_endpoints::review(ui, &doc, &mut form);
                }
                if let Some(error) = &form.error {
                    ui.colored_label(theme::ERROR.color(), error);
                }
                if form.endpoint_pick.is_some() {
                    return;
                }
                ui.add_space(6.);
                let previous_kind = form.kind;
                ui.horizontal_wrapped(|ui| {
                    for (kind, label, description) in [
                        (JointKind::Fixed, "Fixed", "Hold the solids together"),
                        (JointKind::Rotational, "Rotational", "Rotate about one axis"),
                        (JointKind::Linear, "Linear", "Slide along one axis"),
                    ] {
                        let style = if form.kind == kind {
                            widgets::Action::Primary
                        } else {
                            widgets::Action::Ordinary
                        };
                        if widgets::button::icon_action(
                            ui,
                            crate::ui::icons::Icon::joint(kind),
                            label,
                            style,
                            true,
                        )
                        .on_hover_text(description)
                        .clicked()
                        {
                            form.kind = kind;
                        }
                    }
                });
                if previous_kind != form.kind {
                    form.preview_motion = None;
                    form.motion_drag = Default::default();
                }
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut form.align, false, "Keep positions");
                    ui.add_enabled_ui(form.aligned.is_some(), |ui| {
                        ui.selectable_value(&mut form.align, true, "Align surfaces");
                    })
                    .response
                    .on_disabled_hover_text("Pick a surface on each Solid to align them.");
                });
                ui.weak(if form.align {
                    "The connected Solid and its connected bodies move to the reference surface."
                } else {
                    "Both Solids keep their current positions."
                });
                joint_reference::controls(ui, editor, &mut form);
                let axis = std::array::from_fn(|i| {
                    form.fields
                        .values
                        .get(&format!("construction.axis{i}@"))
                        .and_then(|input| widgets::numeric::Spec::new("", 0.01).parse(input).ok())
                        .unwrap_or(0.)
                });
                if form.kind != JointKind::Fixed {
                    ui.add_space(6.);
                    let direction = form.axis_confirmed.then(|| axis_name(axis));
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Component axis");
                        for (index, label) in ["+X", "+Y", "+Z"].into_iter().enumerate() {
                            if ui
                                .selectable_label(direction == Some(label), label)
                                .clicked()
                            {
                                for i in 0..3 {
                                    form.fields.values.insert(
                                        format!("construction.axis{i}@"),
                                        if i == index { "1" } else { "0" }.into(),
                                    );
                                }
                                form.axis_confirmed = true;
                                form.reference.use_coordinates();
                            }
                        }
                    });
                    match direction {
                        None => {
                            ui.colored_label(
                                theme::WARNING.color(),
                                "Choose a direction or enter one below.",
                            );
                        }
                        Some(name) if !["+X", "+Y", "+Z"].contains(&name) => {
                            ui.weak(name);
                        }
                        _ => {}
                    }
                }
                if let Some(range) = joint_motion::range(editor, &form) {
                    let suffix = if form.kind == JointKind::Rotational {
                        "°"
                    } else {
                        " mm"
                    };
                    let mut amount = form
                        .preview_motion
                        .unwrap_or(0.)
                        .clamp(*range.start(), *range.end());
                    ui.horizontal_wrapped(|ui| {
                        let travel = ui.add(egui::Slider::new(&mut amount, range).suffix(suffix).text("Test travel"))
                            .on_hover_text("Move the connected parts in the viewport. The authored joint position stays unchanged.");
                        let reset = ui.add_enabled(form.preview_motion.is_some(), egui::Button::new("Reset").small()).clicked();
                        if reset {
                            form.preview_motion = None;
                        } else if travel.changed() || form.preview_motion.is_some() {
                            form.preview_motion = Some(amount);
                        }
                    });
                } else if form.kind != JointKind::Fixed && form.axis_confirmed {
                    if form.moving_group.is_empty() {
                        ui.weak("Motion preview needs two mechanically separate groups.");
                    } else {
                        ui.weak("Enter valid travel limits to preview motion.");
                    }
                }
                let anchor = joint_anchor(editor, &form);
                let heading = if form.kind == JointKind::Fixed {
                    "Anchor coordinates"
                } else {
                    "Anchor, direction and travel limits"
                };
                widgets::dialog::tracked_disclosure(
                    ui,
                    heading,
                    egui::Id::new("joint-precision"),
                    &mut form.precision_open,
                    |ui| {
                        let updated_anchor = form.fields.vector(
                            ui,
                            "anchor",
                            "Anchor in Component",
                            anchor,
                            ("m", 1.),
                            false,
                        );
                        if updated_anchor != anchor {
                            form.reference.use_coordinates();
                        }
                        if form.kind != JointKind::Fixed {
                            let edited = form.fields.vector(
                                ui,
                                "axis",
                                "Direction in Component",
                                axis,
                                ("", 1.),
                                false,
                            );
                            if edited != axis {
                                form.axis_confirmed = true;
                                form.reference.use_coordinates();
                            }
                            widgets::choice_card::toggle(ui, &mut form.limited, "Limit travel");
                            if form.limited {
                                let unit = if form.kind == JointKind::Rotational {
                                    "rad"
                                } else {
                                    "m"
                                };
                                let [lower, upper] = default_joint_limits(form.kind, 0.);
                                form.fields.number(
                                    ui,
                                    "minimum",
                                    "Lower limit",
                                    lower,
                                    (unit, 1.),
                                    false,
                                );
                                form.fields.number(
                                    ui,
                                    "maximum",
                                    "Upper limit",
                                    upper,
                                    (unit, 1.),
                                    false,
                                );
                            }
                        }
                    },
                );
            });
            let ready = editor.editable()
                && !form.reference.picking()
                && form.endpoint_pick.is_none()
                && (form.kind == JointKind::Fixed || form.axis_confirmed)
                && form.fields.valid
                && form.fields.all_valid()
                && widgets::numeric::form_valid(&ctx);
            cad_task::actions(ui, "Create Joint", ready)
        },
    );
    let mut commit = actions.accept;
    let mut cancel = actions.cancel;
    if !ctx.text_edit_focused() && !egui::Popup::is_any_open(&ctx) {
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            cancel |= form.endpoint_pick.take().is_none();
            form.error = None;
        }
        commit |= (form.kind == JointKind::Fixed || form.axis_confirmed)
            && !form.reference.picking()
            && form.endpoint_pick.is_none()
            && form.fields.all_valid()
            && form.fields.valid
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
    }
    if commit {
        match commit_joint(editor, &form) {
            Ok(()) => {
                editor.construction.joint_preview = None;
                return;
            }
            Err(error) => form.error = Some(error),
        }
    }
    let preview = (!cancel && form.endpoint_pick.is_none())
        .then(|| joint_motion::poses(editor, &form))
        .flatten();
    if editor.construction.joint_preview != preview {
        editor.construction.joint_preview = preview;
        editor.revision = editor.revision.wrapping_add(1);
    }
    if !cancel {
        editor.construction.joint = Some(form);
    }
}
pub fn poll(editor: &mut Editor) {
    geometry_import::poll(editor);
}

pub(crate) fn imported_solid_label(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let label: String = stem
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();
    let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
    if label.is_empty() {
        "Imported Solid".into()
    } else {
        label
    }
}

fn stage_import(editor: &mut Editor, owner: PathBuf, imported: ImportedFile) -> Result<(), String> {
    if editor.active.as_ref() != Some(&owner) || !editor.editable() {
        return Err(
            "Import owner changed. Choose the file again in the intended Component.".into(),
        );
    }
    let document = editor.document().ok_or("No import source")?;
    let revision = document.digest();
    let first_solid = matches!(document.definition(), Definition::Assembly(component) if component.solids.is_empty())
        && editor.design_draft.is_none();
    let ImportedFile {
        label,
        geometry,
        asset,
        input,
    } = imported;
    let key = crate::assets::import_preview_key(&owner, &geometry).ok_or("Invalid asset path")?;
    let mut solid = new_solid(geometry);
    solid.collider = imported_collider(&solid.geometry, &asset);
    editor.construction.place_prepared_import(
        solid,
        PreparedGeometry {
            owner,
            revision,
            key,
            import_label: label,
            asset,
            input,
        },
    );
    if first_solid {
        crate::viewport::fit_all(editor);
    }
    editor.revision = editor.revision.wrapping_add(1);
    Ok(())
}

fn publish_import(editor: &mut Editor, import: &PreparedGeometry) -> Result<(), String> {
    editor.verify_write_owner()?;
    let package = &editor.session.as_ref().ok_or("No import package")?.package;
    let input = import.key.input_path().ok_or("Invalid asset path")?;
    let bytes = import.input.as_ref();
    if let Some(draft) = &mut editor.design_draft {
        return draft.assets.publish(&import.owner, package, input, bytes);
    }
    let owner = import.owner.parent().ok_or("Invalid asset owner")?;
    let relative = input
        .strip_prefix(owner)
        .ok()
        .and_then(Path::to_str)
        .ok_or("Invalid package asset path")?;
    if let Some(path) =
        crate::assets::replacement::asset_destination(&import.owner, package, relative, bytes)?
    {
        crate::assets::replacement::publish_immutable(&path, bytes)?;
    }
    Ok(())
}

#[cfg(test)]
mod qualification {
    use super::*;
    use crate::documents::DocumentSession;
    use phoxal::model::identity::DefinitionUid;

    #[test]
    #[ignore = "requires the native Open Cascade worker"]
    fn step_assembly_placement_preserves_every_supplier_body_and_the_original_file() {
        use crate::model::GeometryFormat;
        use std::sync::atomic::AtomicBool;

        let supplier = crate::test_data::path(
            "library/components/motion-and-mechanics/tt-gearmotor/assets/tt-gearmotor.step",
        );
        let original = std::fs::read(&supplier).unwrap();
        let stages = std::cell::RefCell::new(Vec::new());
        let imported = geometry_import::load(
            &supplier,
            GeometryFormat::Step,
            &AtomicBool::new(false),
            |stage| {
                stages.borrow_mut().push(stage);
            },
        )
        .unwrap();
        assert_eq!(
            stages.into_inner(),
            [
                crate::assets::StepImportStage::Inspect,
                crate::assets::StepImportStage::Preview
            ],
        );
        assert_eq!(imported.asset.source_format(), GeometryFormat::Step);
        assert_eq!(imported.input.as_ref(), original.as_slice());
        assert_eq!(imported.asset.primitives.len(), 16);
        let Geometry::Imported { asset, .. } = &imported.geometry else {
            panic!("a supplier assembly must remain an imported STEP Solid");
        };
        assert_eq!(
            GeometryFormat::from_path(Path::new(asset)),
            Some(GeometryFormat::Step)
        );

        let (temp, mut editor, _, _) = fixture(0.4);
        let destination = temp.path().join(asset);
        let owner = editor.active.clone().unwrap();
        let original_source = editor.document().unwrap().digest();
        stage_import(&mut editor, owner, imported).unwrap();
        assert!(placing_step_assembly(&editor));
        assert!(!destination.exists());
        assert_eq!(editor.document().unwrap().digest(), original_source);
        accept_placement(&mut editor);
        assert_eq!(std::fs::read(destination).unwrap(), original);
    }

    #[test]
    fn opening_cad_history_keeps_the_initial_frame_request_while_geometry_loads() {
        let solid = ObjectId::new("tray").unwrap();
        let feature = ObjectId::new("cavity").unwrap();
        for manual_zoom in [false, true] {
            let package = tempfile::tempdir().unwrap();
            let source = package.path().join("component.xml");
            std::fs::write(
                &source,
                r#"<component schema="1" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u" name="Tray">
              <solid id="tray" geometry="cad"><cad>
                <box id="stock" size="0.06 0.038 0.024"/>
                <shell id="cavity" feature="stock" open="+Z" thickness="2 mm"/>
              </cad></solid><primary body="tray"/>
            </component>"#,
            )
            .unwrap();
            let mut editor = Editor::testing(DocumentSession::open(&source).unwrap());
            crate::viewport::fit(&mut editor);
            assert!(crate::viewport::model_frame_awaits_geometry(&editor));
            if manual_zoom {
                editor.view.distance *= 1.5;
            }
            let distance = editor.view.distance;
            reveal_cad_feature(&mut editor, &solid, &feature).unwrap();
            assert_eq!(editor.selected(), Some(&solid));
            assert_eq!(
                crate::viewport::model_frame_awaits_geometry(&editor),
                !manual_zoom
            );
            assert_eq!(editor.view.distance, distance);
        }
    }

    #[test]
    fn solid_geometry_export_opens_the_format_and_destination_task() {
        use crate::ui_qualification::{click, context, frame};

        let (_temp, mut editor, housing, _) = fixture(0.4);
        open_solid(&mut editor, housing.clone());
        let ctx = context();
        click(&ctx, &mut editor, "Export Solid…");
        let labels = frame(&ctx, &mut editor, vec![]);
        assert!(exporting_solid(&editor));
        assert!(labels.contains_key("Format"));
        assert!(labels.contains_key("Choose destination…"));

        editor
            .apply(&[Edit::RenameRoot("Renamed Component".into())])
            .unwrap();
        assert!(!frame(&ctx, &mut editor, vec![]).contains_key("Solid changed"));
        let mut changed = housing;
        changed.geometry = Geometry::Box([0.3, 0.1, 0.1]);
        editor.apply(&[Edit::ReplaceSolid(changed)]).unwrap();
        assert!(frame(&ctx, &mut editor, vec![]).contains_key("Solid changed"));

        crate::workbench::cancel_native_dialog(&mut editor, SOLID_EXPORT_ROUTE);
        assert!(!exporting_solid(&editor));
        assert!(editor.construction.solid.is_some());
    }

    #[test]
    fn imported_preview_only_copies_the_asset_when_placement_is_confirmed() {
        let (temp, mut editor, _, _) = fixture(0.4);
        let owner = editor.active.clone().unwrap();
        let before = editor.document().unwrap().digest();
        let bytes: Arc<[u8]> =
            include_bytes!("../../tests/fixtures/workbench/imported/assets/cube.glb")
                .as_slice()
                .into();
        let label = imported_solid_label(Path::new("positioning/Wheel hub.glb"));
        let asset = Arc::new(
            crate::imported::decode(
                bytes.clone(),
                crate::model::GltfSettings::default(),
                &std::sync::atomic::AtomicBool::new(false),
            )
            .unwrap(),
        );
        stage_import(
            &mut editor,
            owner.clone(),
            ImportedFile::mesh(label.clone(), asset.clone()),
        )
        .unwrap();
        let (preview_key, _) = editor.construction.prepared_preview().unwrap();
        let path = preview_key.file_path().unwrap().to_path_buf();
        let ghost = crate::viewport::bodies(&editor).pop().unwrap();
        assert_eq!(ghost.asset.as_ref(), Some(preview_key));
        assert_eq!(ghost.pose.position[2], -asset.bounds.0[2]);
        assert!(!temp.path().join("assets").exists());

        assert!(cancel(&mut editor));
        assert!(editor.construction.prepared_preview().is_none());
        assert!(!temp.path().join("assets").exists());
        assert_eq!(editor.document().unwrap().digest(), before);

        stage_import(&mut editor, owner, ImportedFile::mesh(label, asset)).unwrap();
        std::fs::create_dir(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"conflicting").unwrap();
        accept_placement(&mut editor);
        assert!(editor.construction.prepared_preview().is_some());
        assert_eq!(std::fs::read(&path).unwrap(), b"conflicting");
        assert_eq!(editor.document().unwrap().digest(), before);

        std::fs::remove_file(&path).unwrap();
        accept_placement(&mut editor);
        assert!(editor.construction.prepared_preview().is_none());
        assert_eq!(std::fs::read(&path).unwrap().as_slice(), bytes.as_ref());
        let Definition::Assembly(system) = editor.document().unwrap().definition().clone() else {
            panic!("Expected a System")
        };
        let package = temp.path().canonicalize().unwrap();
        assert_eq!(system.solids.len(), 3);
        let solid = system
            .solids
            .iter()
            .find(|solid| {
                matches!(&solid.geometry,
                    Geometry::Imported { asset, .. } if package.join(asset) == path
                )
            })
            .unwrap();
        assert_eq!(
            editor.document().unwrap().object_name(&solid.id),
            "Wheel hub"
        );
    }

    #[test]
    fn in_context_import_is_removed_on_cancel_and_retained_by_finish_and_save() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let uid = DefinitionUid::from_bytes([177; 16]).unwrap();
        let mut source =
            DocumentSession::create(&root, crate::source::Kind::System, uid, "Robot").unwrap();
        source.save().unwrap();
        let file = source.entry.clone();
        let original = std::fs::read(&file).unwrap();
        let mut editor = Editor::testing(source);
        let bytes: Arc<[u8]> =
            include_bytes!("../../tests/fixtures/workbench/imported/assets/cube.glb")
                .as_slice()
                .into();
        let asset = Arc::new(
            crate::imported::decode(
                bytes.clone(),
                crate::model::GltfSettings::default(),
                &std::sync::atomic::AtomicBool::new(false),
            )
            .unwrap(),
        );

        let place = |editor: &mut Editor, name| {
            crate::assembly_ui::design::begin(editor, name).unwrap();
            let owner = editor.active.clone().unwrap();
            stage_import(
                editor,
                owner.clone(),
                ImportedFile::mesh("Imported housing".into(), asset.clone()),
            )
            .unwrap();
            let path = editor
                .construction
                .prepared_preview()
                .unwrap()
                .0
                .file_path()
                .unwrap()
                .to_path_buf();
            assert!(!path.exists());
            accept_placement(editor);
            assert!(editor.error.is_none(), "{:?}", editor.error);
            assert!(!owner.exists());
            assert_eq!(std::fs::read(&path).unwrap().as_slice(), bytes.as_ref());
            assert_eq!(std::fs::read(&file).unwrap(), original);
            (owner, path)
        };
        let (abandoned, geometry) = place(&mut editor, "Abandoned");
        crate::assembly_ui::design::cancel(&mut editor);
        assert!(!geometry.exists());
        assert!(!abandoned.parent().unwrap().exists());

        let (owner, path) = place(&mut editor, "Finished");
        crate::assembly_ui::design::finish(&mut editor).unwrap();
        assert!(!owner.exists());
        assert_eq!(std::fs::read(&path).unwrap().as_slice(), bytes.as_ref());
        editor.save().unwrap();
        assert!(owner.is_file());
        assert_eq!(std::fs::read(path).unwrap().as_slice(), bytes.as_ref());
    }

    #[test]
    fn step_placement_publishes_the_original_source_and_keeps_the_render_mesh_private() {
        let (temp, mut editor, _, _) = fixture(0.4);
        let owner = editor.active.clone().unwrap();
        let source: Arc<[u8]> = std::fs::read(crate::test_data::path(
            "library/components/sensing/realsense-d435/assets/realsense-d435.step",
        ))
        .unwrap()
        .into();
        let evaluated = [source.as_ref(), b"\n"].concat();
        let mesh: Arc<[u8]> =
            include_bytes!("../../tests/fixtures/workbench/imported/assets/cube.glb")
                .as_slice()
                .into();
        let step = crate::model::GeometryFormat::Step;
        let asset = Arc::new(
            crate::imported::decode_step(
                evaluated.into(),
                mesh.clone(),
                "step-mass-v1 unavailable",
                "cad-edges-v1\n",
                step.settings(),
                &std::sync::atomic::AtomicBool::new(false),
            )
            .unwrap()
            .with_cad_base(&source),
        );
        assert_ne!(asset.mesh_digest(), asset.source_digest);
        assert_eq!(asset.mesh_bytes().as_ref(), mesh.as_ref());
        let geometry = Geometry::Cad(Box::new(CadGeometry {
            parameters: Vec::new(),
            base: CadBase::Step {
                id: ObjectId::new("base").unwrap(),
                asset: "assets/housing.step".into(),
            },
            features: Vec::new(),
        }));
        stage_import(
            &mut editor,
            owner,
            ImportedFile {
                label: "Camera housing".into(),
                geometry,
                asset,
                input: source.clone(),
            },
        )
        .unwrap();
        let (key, _) = editor.construction.prepared_preview().unwrap();
        let path = key.input_path().unwrap().to_path_buf();
        assert_eq!(path.extension().unwrap(), "step");
        assert!(!path.exists());
        accept_placement(&mut editor);
        assert!(editor.error.is_none(), "{:?}", editor.error);
        assert_eq!(std::fs::read(&path).unwrap().as_slice(), source.as_ref());
        assert!(
            editor
                .document()
                .unwrap()
                .source()
                .contains("<step id=\"base\" asset=\"assets/housing.step\"/>")
        );
        assert_eq!(
            std::fs::read_dir(temp.path().join("assets"))
                .unwrap()
                .count(),
            1
        );
        assert!(
            editor
                .resolved
                .as_ref()
                .unwrap()
                .assets
                .contains(&path.canonicalize().unwrap())
        );
    }

    #[test]
    fn a_joint_opens_from_two_selected_solids_at_their_existing_positions() {
        let (_temp, mut editor, first, second) = fixture(0.4);
        let original = editor.document().unwrap().digest();
        select(&mut editor, first.id.clone(), false);
        select(&mut editor, second.id.clone(), true);
        begin_connect(&mut editor);
        assert!(editor.construction.connect_pick.is_none());
        let form = editor.construction.joint.as_ref().unwrap();
        assert_eq!((&form.a.id, &form.b.id), (&first.id, &second.id));
        assert_eq!(form.kind, JointKind::Fixed);
        assert!(!form.align);
        assert_eq!(form.b.pose, second.pose);
        assert_eq!(editor.document().unwrap().digest(), original);
    }

    #[test]
    fn a_single_preselected_solid_becomes_the_first_joint_reference() {
        for from_viewport in [false, true] {
            let (_temp, mut editor, first, second) = fixture(0.4);
            let before = editor.document().unwrap().digest();
            editor.canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280., 720.));
            editor.view.axis(1, 1.);
            crate::viewport::fit_all(&mut editor);
            let point = |editor: &Editor, solid: &Solid| {
                crate::workbench::spatial::project(editor, DVec3::from_array(solid.pose.position))
                    .unwrap()
            };
            let at = point(&editor, &first);
            let first_hit = crate::viewport::surface(&editor, at).unwrap();
            assert_eq!(first_hit.id, first.id);
            let selection = from_viewport
                .then(|| capture_viewport_selection(&editor, first_hit.clone(), Some(at)).unwrap());
            select(&mut editor, first.id.clone(), false);
            if let Some(selection) = selection {
                editor.construction.remember_viewport_selection(selection);
            }
            begin_connect(&mut editor);
            assert!(cancel(&mut editor));
            begin_connect(&mut editor);
            let reference = editor
                .construction
                .connect_pick
                .as_ref()
                .unwrap()
                .as_ref()
                .unwrap();
            assert_eq!(reference.id(), &first.id);
            assert_eq!(
                reference.surface().map(|hit| hit.position),
                from_viewport.then_some(first_hit.position)
            );
            assert!(connect_target(&editor, &first_hit).is_err());

            let connected_hit = crate::viewport::surface(&editor, point(&editor, &second)).unwrap();
            assert_eq!(connected_hit.id, second.id);
            connect_target(&editor, &connected_hit).unwrap();
            accept_connect_hit(&mut editor, connected_hit);
            let form = editor.construction.joint.as_ref().unwrap();
            assert_eq!((&form.a.id, &form.b.id), (&first.id, &second.id));
            assert_eq!(form.aligned.is_some(), from_viewport);
            assert!(!form.align);
            assert_eq!(editor.document().unwrap().digest(), before);
        }
    }

    #[test]
    fn joint_reuses_both_viewport_surfaces_in_the_original_selection_order() {
        for from_viewport in [[true, true], [true, false], [false, true], [false, false]] {
            let (_temp, mut editor, first, second) = fixture(0.4);
            let before = editor.document().unwrap().digest();
            editor.canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280., 720.));
            editor.view.axis(1, 1.);
            crate::viewport::fit_all(&mut editor);
            let mut picked = [None, None];
            for (index, solid) in [&first, &second].into_iter().enumerate() {
                let at = crate::workbench::spatial::project(
                    &editor,
                    DVec3::from_array(solid.pose.position),
                )
                .unwrap();
                let selection = from_viewport[index].then(|| {
                    let hit = crate::viewport::surface(&editor, at).unwrap();
                    assert_eq!(hit.id, solid.id);
                    picked[index] = Some(hit.position);
                    capture_viewport_selection(&editor, hit, (index == 0).then_some(at)).unwrap()
                });
                select(&mut editor, solid.id.clone(), index != 0);
                if let Some(selection) = selection {
                    editor.construction.remember_viewport_selection(selection);
                }
            }
            for _ in 0..2 {
                begin_connect(&mut editor);
                let form = editor.construction.joint.as_ref().unwrap();
                assert_eq!((&form.a.id, &form.b.id), (&first.id, &second.id));
                assert_eq!(
                    form.surfaces
                        .each_ref()
                        .map(|hit| hit.as_ref().map(|hit| hit.position)),
                    picked
                );
                // Two plain primitive selections still support inferred facing surfaces.
                assert_eq!(form.aligned.is_some(), from_viewport[0] == from_viewport[1]);
                assert!(!form.align);
                assert!(cancel(&mut editor));
            }
            select(&mut editor, first.id.clone(), true);
            select(&mut editor, first.id, true);
            begin_connect(&mut editor);
            let form = editor.construction.joint.as_ref().unwrap();
            assert!(
                form.surfaces[1].is_none(),
                "a deselected surface cannot return through the Browser"
            );
            assert_eq!(editor.document().unwrap().digest(), before);
        }
    }

    #[test]
    fn joint_picker_rejects_a_second_surface_on_the_same_body() {
        let (_temp, mut editor, first, second) = fixture(0.4);
        let hit = |id: ObjectId| crate::viewport::SurfaceHit {
            body: crate::assembly::Address {
                scope: vec![],
                object: id.clone(),
            },
            id,
            position: [0.; 3],
            normal: [0., 0., 1.],
        };
        let first = hit(first.id);
        editor.construction.connect_pick = Some(None);
        assert!(connect_target(&editor, &first).is_ok());
        editor.construction.connect_pick = Some(Some(ConnectReference::Surface(first.clone())));
        let another_surface = crate::viewport::SurfaceHit {
            position: [0.01, 0., 0.],
            ..first
        };
        assert_eq!(
            connect_target(&editor, &another_surface).unwrap_err(),
            "Choose a different Solid for this reference."
        );
        assert!(connect_target(&editor, &hit(second.id)).is_ok());
    }

    #[test]
    fn joint_replacement_retains_the_other_surface_and_stays_a_draft() {
        let (_temp, mut editor, reference, connected) = fixture(0.4);
        let before = editor.document().unwrap().digest();
        let hit = |solid: &Solid, position, normal| crate::viewport::SurfaceHit {
            body: crate::assembly::Address {
                scope: vec![],
                object: solid.id.clone(),
            },
            id: solid.id.clone(),
            position,
            normal,
        };
        let first = hit(&reference, [0.01, 0., 0.1], [0., 0., 1.]);
        let second = hit(&connected, [0., 0., 0.35], [0., 0., -1.]);
        begin_joint(
            &mut editor,
            reference.clone(),
            connected.clone(),
            Some((first.clone(), second.clone())),
        );
        let form = editor.construction.joint.as_mut().unwrap();
        form.kind = JointKind::Rotational;
        form.endpoint_pick = Some(joint_endpoints::End::Reference);
        joint_endpoints::replace(&mut editor, Some(second.clone()));
        let form = editor.construction.joint.as_ref().unwrap();
        assert!(form.error.as_ref().unwrap().contains("different Solid"));
        assert_eq!(form.a.id, reference.id);

        let moved = hit(&reference, [0.02, 0., 0.1], first.normal);
        joint_endpoints::replace(&mut editor, Some(moved.clone()));
        let form = editor.construction.joint.as_ref().unwrap();
        assert!(form.endpoint_pick.is_none());
        assert!(form.error.is_none());
        assert_eq!(form.kind, JointKind::Rotational);
        assert_eq!(form.surfaces[0].as_ref().unwrap().position, moved.position);
        assert_eq!(form.surfaces[1].as_ref().unwrap().position, second.position);
        assert_eq!(editor.document().unwrap().digest(), before);
    }

    #[test]
    fn linear_joint_uses_millimetre_anchor_and_limits_in_preview_and_source() {
        let (_temp, mut editor, first, second) = fixture(0.4);
        editor.preferences.length_unit = "mm".into();
        begin_joint(&mut editor, first.clone(), second, None);
        let form = editor.construction.joint.as_mut().unwrap();
        form.kind = JointKind::Linear;
        form.limited = true;
        form.axis_confirmed = true;
        for (name, value) in [
            ("anchor0", "42"),
            ("anchor1", "-4"),
            ("anchor2", "185"),
            ("minimum", "-25"),
            ("maximum", "75"),
        ] {
            form.fields
                .values
                .insert(format!("construction.{name}@mm"), value.into());
        }
        let (preview, _, _, _) = joint_guide(&editor).unwrap();
        let form = editor.construction.joint.take().unwrap();
        commit_joint(&mut editor, &form).unwrap();
        let document = editor.document().unwrap();
        let Definition::Assembly(system) = document.definition() else {
            panic!("Expected a System")
        };
        let joint = &system.joints[0];
        assert_eq!(joint.limits, Some([-0.025, 0.075]));
        let anchor = mechanics::compose(first.pose, joint.frame_a).position;
        for ((preview, actual), expected) in preview
            .position
            .into_iter()
            .zip(anchor)
            .zip([0.042, -0.004, 0.185])
        {
            assert!((preview - expected).abs() < 1e-12);
            assert!((actual - expected).abs() < 1e-12);
        }
    }

    #[test]
    fn solid_properties_distinguish_applied_values_from_a_draft() {
        use crate::ui_qualification::{click, context, frame};
        let (_temp, mut editor, housing, _) = fixture(0.15);
        let source = editor.document().unwrap().digest();
        open_solid(&mut editor, housing);
        let ctx = context();

        let labels = frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("Done"));
        let status = labels["Applied settings"];
        let fields = labels["Position & Rotation"];
        assert!((0. ..48.).contains(&(status.y - fields.y)));
        assert!(labels["Done"].y > status.y);
        assert!(!labels.contains_key("Apply"));
        editor
            .construction
            .solid
            .as_mut()
            .unwrap()
            .name
            .push_str(" draft");
        let labels = frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("Apply"));
        assert!(labels.contains_key("Cancel"));
        assert_eq!(labels["Unapplied changes"].y, status.y);
        click(&ctx, &mut editor, "Cancel");
        assert!(editor.construction.solid.is_none());
        assert_eq!(editor.document().unwrap().digest(), source);
    }

    #[test]
    fn preview_tracks_each_shared_definition_edit_and_cancel_restores_source() {
        let (_temp, mut editor, housing, shaft) = fixture(0.15);
        let id = ObjectId::new("rubber").unwrap();
        let material = MaterialDefinition {
            id: id.clone(),
            name: "Rubber".into(),
            properties: PhysicalMaterial::default(),
            provenance: None,
            preset: None,
            appearance_color: None,
        };
        let mut housing = housing;
        housing.physical = MaterialRef::Local(id.clone());
        let mut shaft = shaft;
        shaft.physical = housing.physical.clone();
        editor
            .apply(&[
                Edit::SetMaterial(material),
                Edit::ReplaceSolid(housing.clone()),
                Edit::ReplaceSolid(shaft),
            ])
            .unwrap();
        let original = editor.document().unwrap().source().to_owned();
        open_solid(&mut editor, housing);
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        editor
            .construction
            .solid
            .as_mut()
            .unwrap()
            .materials
            .open_assignment(
                &crate::ui::material::Assignment::Solid,
                &MaterialRef::Local(id.clone()),
                false,
            );
        for density in [1100., 1250., 1450.] {
            let form = editor.construction.solid.as_mut().unwrap();
            form.materials.test_definition(&id).properties.density = density;
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1440., 900.),
                    )),
                    ..Default::default()
                },
                |ui| solid_window(ui.ctx(), &mut editor),
            )
            .drop_without_applying_deltas();
            let graph = editor.construction.graph.as_ref().unwrap();
            assert_eq!(graph.bodies.len(), 2);
            for body in graph.bodies.values() {
                assert_eq!(body.materials.primary.properties.density, density);
            }
            assert_eq!(editor.document().unwrap().source(), original);
        }
        editor
            .construction
            .solid
            .as_mut()
            .unwrap()
            .materials
            .finish_assignment(false);
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1440., 900.),
                )),
                ..Default::default()
            },
            |ui| solid_window(ui.ctx(), &mut editor),
        )
        .drop_without_applying_deltas();
        assert!(
            editor.construction.solid.is_some(),
            "Cancel returns to the Solid editor"
        );
        assert!(editor.construction.graph.is_none());
        assert_eq!(editor.document().unwrap().source(), original);
    }

    #[test]
    fn imported_ghost_places_the_decoded_bottom_on_the_plane_in_one_transaction() {
        fn frame(ctx: &egui::Context, editor: &mut Editor, events: Vec<egui::Event>) {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(editor.canvas),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let response = ui.allocate_rect(editor.canvas, egui::Sense::click_and_drag());
                    canvas(editor, &response, ctx);
                },
            )
            .drop_without_applying_deltas();
        }
        let original = std::fs::read(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../tests/fixtures/workbench/imported/assets/cube.glb"),
        )
        .unwrap();
        let length = u32::from_le_bytes(original[12..16].try_into().unwrap()) as usize;
        let mut json: serde_json::Value =
            serde_json::from_slice(&original[20..20 + length]).unwrap();
        json["nodes"][0]["translation"] = serde_json::json!([0.1, 0.2, 0.3]);
        let mut json = serde_json::to_vec(&json).unwrap();
        while !json.len().is_multiple_of(4) {
            json.push(b' ');
        }
        let mut bytes = b"glTF".to_vec();
        bytes.extend(2u32.to_le_bytes());
        bytes.extend(((20 + json.len() + original.len() - 20 - length) as u32).to_le_bytes());
        bytes.extend((json.len() as u32).to_le_bytes());
        bytes.extend(b"JSON");
        bytes.extend(json);
        bytes.extend(&original[20 + length..]);
        for (up, forward) in [
            (crate::model::Axis::PositiveY, crate::model::Axis::PositiveZ),
            (crate::model::Axis::PositiveZ, crate::model::Axis::PositiveX),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let mut session = DocumentSession::create(
                temp.path(),
                Kind::Component,
                DefinitionUid::from_bytes([204; 16]).unwrap(),
                "Imported placement",
            )
            .unwrap();
            session.save().unwrap();
            std::fs::write(temp.path().join("cube.glb"), &bytes).unwrap();
            let mut editor = Editor::testing(session);
            let before = editor.document().unwrap().digest();
            let solid = new_solid(Geometry::Imported {
                asset: "cube.glb".into(),
                scale: 2.,
                up,
                forward,
            });
            let asset = Arc::new(
                crate::imported::decode(
                    bytes.clone().into(),
                    crate::model::GltfSettings {
                        unit_scale: 2.,
                        source_up: up,
                        source_forward: forward,
                    },
                    &std::sync::atomic::AtomicBool::new(false),
                )
                .unwrap(),
            );
            editor.assets.ready.insert(
                crate::assets::key(editor.active.as_ref().unwrap(), &solid.geometry).unwrap(),
                asset.clone(),
            );
            editor.construction.placing = Some(solid.clone());
            editor.canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 600.));
            editor.view.pivot = [0.; 3];
            editor.view.distance = 2.;
            let ctx = egui::Context::default();
            let pointer = editor.canvas.center();
            frame(&ctx, &mut editor, vec![]);
            frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(pointer)]);
            let ghost = editor.construction.placing.as_ref().unwrap();
            assert!(
                (ghost.pose.position[2] + asset.bounds.0[2]).abs() < 1e-12,
                "the transformed mesh bottom must rest on the plane: {:?}, {:?}",
                ghost.pose.position,
                asset.bounds
            );
            assert_eq!(editor.document().unwrap().digest(), before);
            frame(
                &ctx,
                &mut editor,
                vec![
                    egui::Event::PointerButton {
                        pos: pointer,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerButton {
                        pos: pointer,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            let document = editor.document().unwrap();
            let Definition::Assembly(component) = document.definition() else {
                panic!()
            };
            assert_eq!(component.solids.len(), 1);
            assert_eq!(component.primary, Some(Primary::Body(solid.id.clone())));
            assert!((component.solids[0].pose.position[2] + asset.bounds.0[2]).abs() < 1e-12);
            assert!(editor.session.as_mut().unwrap().undo().unwrap());
            assert_eq!(editor.document().unwrap().digest(), before);
            assert!(editor.session.as_mut().unwrap().redo().unwrap());
            assert_ne!(editor.document().unwrap().digest(), before);
        }
    }

    #[test]
    fn imported_manual_mass_editor_keeps_actions_visible_and_inertia_reachable_after_resize() {
        fn draw(
            ctx: &egui::Context,
            editor: &mut Editor,
            size: egui::Vec2,
            events: Vec<egui::Event>,
        ) -> Vec<(String, egui::Rect, egui::Rect)> {
            if widgets::dialog::is_native(ctx) {
                ctx.data_mut(|data| {
                    data.insert_temp(
                        egui::Id::new("native-utility-route"),
                        "solid-editor".to_owned(),
                    );
                });
            }
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    events,
                    ..Default::default()
                },
                |ui| solid_window(ui.ctx(), editor),
            );
            fn collect(
                shape: &egui::Shape,
                clip: egui::Rect,
                text: &mut Vec<(String, egui::Rect, egui::Rect)>,
            ) {
                match shape {
                    egui::Shape::Text(label) => text.push((
                        label.galley.job.text.clone(),
                        label.galley.rect.translate(label.pos.to_vec2()),
                        clip,
                    )),
                    egui::Shape::Vec(shapes) => {
                        for shape in shapes {
                            collect(shape, clip, text);
                        }
                    }
                    _ => {}
                }
            }
            let mut text = Vec::new();
            for shape in &output.shapes {
                collect(&shape.shape, shape.clip_rect, &mut text);
            }
            output.drop_without_applying_deltas();
            text
        }
        let fixture =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures/workbench/imported");
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        std::fs::create_dir(root.join("assets")).unwrap();
        for file in ["component.xml", "assets/cube.glb"] {
            std::fs::copy(fixture.join(file), root.join(file)).unwrap();
        }
        for native in [false, true] {
            for size in [egui::vec2(480., 480.), egui::vec2(900., 740.)] {
                let mut editor = Editor::testing(DocumentSession::open(root).unwrap());
                let source = editor.document().unwrap().digest();
                let (assets, errors) = crate::assets::prepare(
                    crate::assets::requests(editor.resolved.as_ref().unwrap()),
                    &std::sync::atomic::AtomicBool::new(false),
                )
                .unwrap();
                assert!(errors.is_empty());
                editor.assets.ready = assets;
                let Definition::Assembly(component) =
                    editor.document().unwrap().definition().clone()
                else {
                    panic!()
                };
                let mut solid = component.solids[0].clone();
                solid.mass = MassProperties::Manual {
                    mass: 1.,
                    center: [0.; 3],
                    inertia: [0.01, 0.01, 0.01, 0., 0., 0.],
                };
                open_solid(&mut editor, solid.clone());
                editor
                    .construction
                    .solid
                    .as_mut()
                    .unwrap()
                    .name
                    .push_str(" draft");
                let ctx = egui::Context::default();
                crate::ui::install(&ctx);
                ctx.style_mut_of(ctx.theme(), |style| style.animation_time = 0.);
                ctx.data_mut(|data| data.insert_temp(egui::Id::new("native-tool-window"), native));
                let large = egui::vec2(1600., 1600.);
                let mut text = Vec::new();
                for _ in 0..3 {
                    text = draw(&ctx, &mut editor, large, vec![]);
                }
                let physics = text
                    .iter()
                    .find(|(label, _, _)| label == "Physics")
                    .expect("Physics task tab must be reachable")
                    .1
                    .center();
                draw(
                    &ctx,
                    &mut editor,
                    large,
                    vec![
                        egui::Event::PointerMoved(physics),
                        egui::Event::PointerButton {
                            pos: physics,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        },
                        egui::Event::PointerButton {
                            pos: physics,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                for _ in 0..3 {
                    text = draw(&ctx, &mut editor, large, vec![]);
                }
                let mass_inputs = text
                    .iter()
                    .find(|(label, _, _)| label == "Manual mass inputs")
                    .expect("manual inputs should be available in Physics")
                    .1
                    .center();
                draw(
                    &ctx,
                    &mut editor,
                    large,
                    vec![
                        egui::Event::PointerMoved(mass_inputs),
                        egui::Event::PointerButton {
                            pos: mass_inputs,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        },
                        egui::Event::PointerButton {
                            pos: mass_inputs,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                for _ in 0..3 {
                    text = draw(&ctx, &mut editor, size, vec![]);
                }
                let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
                for action in ["Apply", "Cancel"] {
                    let (_, rect, clip) = text.iter().find(|(label,_,_)| label == action).unwrap_or_else(|| panic!("{action} must remain visible after expanding manual mass and resizing to {size:?}, native={native}"));
                    assert!(
                        viewport.contains_rect(*rect) && clip.contains_rect(*rect),
                        "{action}: {rect:?}, clip={clip:?}, viewport={viewport:?}"
                    );
                }
                // Use the space between the Physics tab and the bottom actions even
                // when the prior scroll offset places every input outside the clip.
                let tab = text
                    .iter()
                    .find(|(label, _, _)| label == "Physics")
                    .unwrap()
                    .1;
                let footer = text
                    .iter()
                    .find(|(label, _, _)| label == "Apply")
                    .unwrap()
                    .1;
                let pointer = egui::pos2(tab.center().x, (tab.bottom() + footer.top()) * 0.5);
                draw(
                    &ctx,
                    &mut editor,
                    size,
                    vec![
                        egui::Event::PointerMoved(pointer),
                        egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            phase: egui::TouchPhase::Move,
                            delta: egui::vec2(0., -10000.),
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
                for _ in 0..4 {
                    text = draw(&ctx, &mut editor, size, vec![]);
                }
                // Advanced dynamics follows inertia, so the last field can sit above the scroll end.
                for _ in 0..32 {
                    if text.iter().any(|(label, rect, clip)| {
                        label == "Iyz (kg m²)" && clip.contains_rect(*rect)
                    }) {
                        break;
                    }
                    draw(
                        &ctx,
                        &mut editor,
                        size,
                        vec![
                            egui::Event::PointerMoved(pointer),
                            egui::Event::MouseWheel {
                                unit: egui::MouseWheelUnit::Point,
                                phase: egui::TouchPhase::Move,
                                delta: egui::vec2(0., 16.),
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                    );
                    for _ in 0..4 {
                        text = draw(&ctx, &mut editor, size, vec![]);
                    }
                }
                let (_, rect, clip) = text
                    .iter()
                    .find(|(label, _, _)| label == "Iyz (kg m²)")
                    .unwrap_or_else(||panic!("the final inertia field must be reachable by scrolling the body: native={native}, size={size:?}, pointer={pointer:?}, labels={text:?}"));
                assert!(
                    viewport.contains_rect(*rect) && clip.contains_rect(*rect),
                    "Iyz: {rect:?}, clip={clip:?}"
                );
                assert_eq!(
                    editor.document().unwrap().digest(),
                    source,
                    "layout and scrolling cannot author source changes"
                );
                assert_eq!(editor.construction.solid.as_ref().unwrap().solid, solid);
            }
        }
    }

    pub(super) fn fixture(z: f64) -> (tempfile::TempDir, Editor, Solid, Solid) {
        let temp = tempfile::tempdir().unwrap();
        let mut session = DocumentSession::create(
            temp.path(),
            Kind::Component,
            DefinitionUid::from_bytes([201; 16]).unwrap(),
            "Native Joint regression",
        )
        .unwrap();
        let mut housing = new_solid(Geometry::Box([0.2, 0.1, 0.1]));
        housing.pose.position = [0., 0., 0.05];
        let mut shaft = new_solid(Geometry::Cylinder {
            radius: 0.025,
            length: 0.1,
        });
        shaft.pose.position = [0., 0., z];
        let entry = session.entry.clone();
        session
            .apply(
                &entry,
                &[
                    Edit::AddSolid(housing.clone()),
                    Edit::AddSolid(shaft.clone()),
                    Edit::SetPrimary(Primary::Body(housing.id.clone())),
                ],
            )
            .unwrap();
        session.save().unwrap();
        (temp, Editor::testing(session), housing, shaft)
    }

    #[test]
    fn selection_joint_align_preserves_already_touching_primitive_surfaces() {
        let (_temp, mut editor, housing, shaft) = fixture(0.15);
        let source = editor.document().unwrap().digest();
        begin_joint(&mut editor, housing, shaft.clone(), None);
        let form = editor.construction.joint.as_ref().unwrap();
        assert!(
            crate::assembly::coincident(form.aligned.unwrap(), shaft.pose),
            "Align must not place the cylinder's centre inside the housing"
        );
        assert_eq!(
            editor.document().unwrap().digest(),
            source,
            "preview must remain inert"
        );
        assert!(cancel(&mut editor));
        assert_eq!(editor.document().unwrap().digest(), source);
    }

    #[test]
    fn connect_requires_an_explicit_axis_when_surfaces_are_ambiguous_and_limits_are_optional() {
        let (_temp, mut editor, a, mut b) = fixture(0.4);
        b.pose = a.pose;
        editor
            .apply(&[Edit::SetPose {
                id: b.id.clone(),
                pose: b.pose,
            }])
            .unwrap();
        begin_joint(&mut editor, a.clone(), b, None);
        let mut form = editor.construction.joint.take().unwrap();
        assert_eq!(form.kind, JointKind::Fixed);
        form.kind = JointKind::Rotational;
        // An explicitly cleared axis represents a geometrically ambiguous selection.
        form.axis_confirmed = false;
        assert!(
            commit_joint(&mut editor, &form)
                .unwrap_err()
                .contains("Choose the Joint axis")
        );
        let original = editor.document().unwrap().digest();
        form.axis_confirmed = true;
        commit_joint(&mut editor, &form).unwrap();
        let Definition::Assembly(c) = editor.document().unwrap().definition().clone() else {
            panic!()
        };
        assert!(c.joints[0].limits.is_none());
        editor.session.as_mut().unwrap().undo().unwrap();
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), original);
        // The basic Connect view leaves coordinates and optional travel controls collapsed.
        begin_joint(&mut editor, a, form.b, None);
        editor.construction.joint.as_mut().unwrap().kind = JointKind::Rotational;
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1440., 900.),
            )),
            ..Default::default()
        };
        for _ in 0..2 {
            ctx.run_ui(input.clone(), |ui| joint_window(ui, &mut editor))
                .drop_without_applying_deltas();
        }
        let output = ctx.run_ui(input, |ui| joint_window(ui, &mut editor));
        fn text(shape: &egui::Shape, result: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(s) => result.push(s.galley.job.text.clone()),
                egui::Shape::Vec(v) => {
                    for s in v {
                        text(s, result)
                    }
                }
                _ => {}
            }
        }
        let mut labels = Vec::new();
        for shape in &output.shapes {
            text(&shape.shape, &mut labels);
        }
        output.drop_without_applying_deltas();
        assert!(
            labels
                .iter()
                .any(|s| s == "Anchor, direction and travel limits")
        );
        assert!(!labels.iter().any(|s| s == "Anchor in Component (m)"
            || s == "Limit travel"
            || s == "Lower limit (rad)"));
        assert!(labels.iter().any(|s| s == "Create Joint"));
    }

    #[test]
    fn selection_joint_modes_commit_matching_frames_in_one_undo_unit_without_a_physics_jump() {
        use phoxal::model::identity::RunGeneration;
        for align in [false, true] {
            let (temp, mut editor, housing, shaft) = fixture(0.4);
            let source = editor.document().unwrap().digest();
            begin_joint(&mut editor, housing.clone(), shaft.clone(), None);
            let mut form = editor.construction.joint.take().unwrap();
            form.kind = JointKind::Rotational;
            form.align = align;
            form.limited = true;
            for (key, value) in [("minimum", "-90"), ("maximum", "90")] {
                form.fields
                    .values
                    .insert(format!("construction.{key}@deg"), value.into());
            }
            commit_joint(&mut editor, &form).unwrap();
            let document = editor.document().unwrap();
            let Definition::Assembly(component) = document.definition() else {
                panic!()
            };
            let moving = component.solids.iter().find(|s| s.id == shaft.id).unwrap();
            assert!((moving.pose.position[2] - if align { 0.15 } else { 0.4 }).abs() < 1e-12);
            let joint = &component.joints[0];
            assert!(crate::assembly::coincident(
                mechanics::compose(housing.pose, joint.frame_a),
                mechanics::compose(moving.pose, joint.frame_b)
            ));
            assert_eq!(
                joint.limits,
                Some([-std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_2])
            );
            assert_eq!(joint.initial, 0.);
            let session = editor.session.as_mut().unwrap();
            assert!(session.undo().unwrap());
            assert_eq!(
                session.root().digest(),
                source,
                "one undo must restore placement and remove the Joint"
            );
            assert!(session.redo().unwrap());
            session.save().unwrap();
            let scene = temp.path().join("scene.xml");
            std::fs::write(&scene,format!("<scene schema=\"1\" uid=\"{}\" name=\"Joint check\"><environment gravity=\"0 0 0\" ground=\"false\"/><include id=\"mechanism\" ownership=\"owned\" path=\"component.xml\"/></scene>",DefinitionUid::from_bytes([202;16]).unwrap())).unwrap();
            let prepared =
                crate::run::Prepared::capture(&scene, &std::sync::atomic::AtomicBool::new(false))
                    .unwrap();
            let mut simulation =
                crate::run::Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
            let before = simulation.observation();
            for _ in 0..100 {
                simulation.step().unwrap();
            }
            let after = simulation.observation();
            for (body, pose) in &before.poses {
                assert!(
                    crate::assembly::coincident(*pose, after.poses[body]),
                    "Joint startup jumped for {body}, Align={align}"
                );
            }
        }
    }

    #[test]
    fn implicit_joint_align_does_not_guess_imported_or_coincident_surfaces() {
        let (_temp, mut editor, mut housing, shaft) = fixture(0.05);
        begin_joint(&mut editor, housing.clone(), shaft.clone(), None);
        assert!(
            editor
                .construction
                .joint
                .as_ref()
                .unwrap()
                .aligned
                .is_none()
        );
        housing.geometry = Geometry::Imported {
            asset: "part.glb".into(),
            scale: 1.,
            up: crate::model::Axis::PositiveZ,
            forward: crate::model::Axis::PositiveX,
        };
        assert!(facing_surfaces(&housing, &shaft, &[]).is_none());
    }
    #[test]
    fn restored_numeric_fields_clear_retained_drafts_without_authoring_source() {
        for vector in [false, true] {
            let (_temp, mut editor, solid, _) = fixture(0.05);
            let path = editor.active.clone().unwrap();
            let original_source = editor.document().unwrap().digest();
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            let mut fields = Fields::default();
            let original = [0.12345678901234567, 0.2, 0.3];
            let mut value = original;
            let mut draw = |events| {
                let mut id = egui::Id::NULL;
                ctx.run_ui(
                    egui::RawInput {
                        focused: true,
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        fields.valid = true;
                        id = ui.id().with("test");
                        if vector {
                            value = fields.vector(ui, "test", "Position", value, ("m", 1.), false);
                        } else {
                            value[0] =
                                fields.number(ui, "test", "Length", value[0], ("m", 1.), false);
                        }
                    },
                )
                .drop_without_applying_deltas();
                fields.persist(&mut editor, &path, &solid.id);
                (
                    id,
                    value,
                    fields.has_changes(),
                    editor.session.as_ref().unwrap().files()[&path].drafts.len(),
                )
            };
            let (id, _, _, _) = draw(vec![]);
            ctx.memory_mut(|m| m.request_focus(id));
            draw(vec![]);
            let key = |key, modifiers| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            };
            let (_, _, dirty, retained) = draw(vec![
                key(egui::Key::A, egui::Modifiers::COMMAND),
                egui::Event::Text("0.5 /".into()),
            ]);
            assert!(dirty && retained == 1);
            let (_, restored, dirty, retained) =
                draw(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
            assert_eq!(restored, original);
            assert!(!dirty);
            assert_eq!(retained, 0);
            assert_eq!(editor.document().unwrap().digest(), original_source);
        }
    }

    #[test]
    fn color_drafts_keep_precision_validate_channel_ranges_and_restore_escape_baselines() {
        fn check<const N: usize>(original: [f64; N]) {
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            let mut fields = Fields::default();
            let mut value = original;
            let mut draw = |events| {
                let mut id = egui::Id::NULL;
                ctx.run_ui(
                    egui::RawInput {
                        focused: true,
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        fields.valid = true;
                        id = ui.id().with("color");
                        widgets::dialog::reveal_disclosure(ui, id.with("channels"));
                        value = fields.color(ui, "color", "Color", value);
                    },
                )
                .drop_without_applying_deltas();
                (id, value, fields.all_valid(), fields.has_changes())
            };
            let (id, shown, valid, _) = draw(vec![]);
            assert_eq!(shown, original);
            assert!(valid);
            ctx.memory_mut(|memory| memory.request_focus(id));
            draw(vec![]);
            let key = |key, modifiers| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            };
            let (_, shown, valid, dirty) = draw(vec![
                key(egui::Key::A, egui::Modifiers::COMMAND),
                egui::Event::Text("2".into()),
            ]);
            assert!(!valid, "Out-of-range channels must block Apply");
            assert!(dirty);
            assert_eq!(shown, original);
            let (_, shown, valid, dirty) =
                draw(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
            assert!(valid);
            assert!(
                !dirty,
                "Escape to the original value must clear phantom draft status"
            );
            assert_eq!(shown, original);
            ctx.memory_mut(|memory| memory.request_focus(id));
            draw(vec![]);
            let (_, shown, valid, dirty) = draw(vec![
                key(egui::Key::A, egui::Modifiers::COMMAND),
                egui::Event::Text("0.25 + 0.25".into()),
                key(egui::Key::Enter, egui::Modifiers::NONE),
            ]);
            assert!(valid);
            assert!(dirty);
            assert_eq!(shown[0], 0.5);
            assert_eq!(&shown[1..], &original[1..]);
        }
        check([0.12345678901234567, 0.75, 0.2]);
        check([0.12345678901234567, 0.75, 0.2, 0.4567890123456789]);
    }

    #[test]
    fn hex_edits_update_the_color_draft_and_escape_restores_exact_channels() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let mut fields = Fields::default();
        let original = [0.12345678901234567, 0.75, 0.2, 0.4567890123456789];
        let mut value = original;
        let mut draw = |events| {
            let mut id = egui::Id::NULL;
            ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    fields.valid = true;
                    id = ui.id().with("color").with("hex");
                    value = fields.color(ui, "color", "Color", value);
                },
            )
            .drop_without_applying_deltas();
            (id, value, fields.all_valid(), fields.has_changes())
        };
        let (id, _, _, _) = draw(vec![]);
        ctx.memory_mut(|memory| memory.request_focus(id));
        draw(vec![]);
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let replace = |text: &str| {
            vec![
                key(egui::Key::A, egui::Modifiers::COMMAND),
                egui::Event::Text(text.into()),
            ]
        };
        let (_, shown, valid, dirty) = draw(replace("#22"));
        assert!(!valid && dirty, "Incomplete hex should block Apply");
        assert_eq!(shown, original);
        let (_, shown, valid, dirty) = draw(replace("#4080ff"));
        assert!(
            valid && dirty,
            "Valid text alone should make an applicable draft"
        );
        assert_eq!(shown, [64. / 255., 128. / 255., 1., original[3]]);

        let (_, shown, valid, dirty) = draw(replace("#1FBF33"));
        assert!(
            valid && !dirty,
            "Returning to the displayed original hex must retain exact channels"
        );
        assert_eq!(shown, original);
        draw(replace("#4080FF"));
        let (_, shown, valid, dirty) = draw(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
        assert!(valid && !dirty);
        assert_eq!(shown, original);
    }

    #[test]
    fn physical_durations_keep_source_nanoseconds_and_recover_seconds_drafts() {
        let (_temp, mut editor, solid, _) = fixture(0.05);
        let path = editor.active.clone().unwrap();
        let before = editor.document().unwrap().digest();
        let key = |unit: &str| DraftKey {
            object: Some(solid.id.clone()),
            field: format!("construction.sample@{unit}"),
        };
        editor
            .session
            .as_mut()
            .unwrap()
            .set_draft(&path, key("s"), "0.0025".into())
            .unwrap();
        let mut fields = Fields::load(&editor, &solid.id);
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let mut render = |events| {
            let mut id = egui::Id::NULL;
            let mut period = 0;
            ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    fields.valid = true;
                    id = ui.id().with("sample");
                    period = fields.duration_ms(ui, "sample", "Sample period", 2_000_001, false);
                    assert_eq!(
                        fields.duration_ms(ui, "long", "Long interval", u64::MAX - 1000, false),
                        u64::MAX - 1000,
                    );
                    assert_eq!(
                        fields.duration_ms(ui, "delay", "Delivery delay", 0, true),
                        0
                    );
                },
            )
            .drop_without_applying_deltas();
            fields.persist(&mut editor, &path, &solid.id);
            (id, period, fields.all_valid())
        };
        let (id, period, valid) = render(vec![]);
        assert!(valid);
        assert_eq!(period, 2_500_000);
        ctx.memory_mut(|memory| memory.request_focus(id));
        render(vec![]);
        let keypress = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let (_, period, valid) = render(vec![keypress(egui::Key::ArrowUp, egui::Modifiers::NONE)]);
        assert!(valid);
        assert_eq!(period, 3_500_000);
        let (_, period, valid) = render(vec![
            keypress(egui::Key::A, egui::Modifiers::COMMAND),
            egui::Event::Text("750 us + 1 ns".into()),
        ]);
        assert!(valid);
        assert_eq!(period, 750_001);
        let drafts = &editor.session.as_ref().unwrap().files()[&path].drafts;
        assert_eq!(
            drafts.get(&key("ms")).map(String::as_str),
            Some("750 us + 1 ns")
        );
        assert!(!drafts.contains_key(&key("s")));
        assert_eq!(editor.document().unwrap().digest(), before);
    }

    #[test]
    fn cancelling_partial_expressions_restores_scalar_and_vector_edit_baselines() {
        for vector in [false, true] {
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("display-angle-unit"), "rad".to_owned()));
            let mut fields = Fields::default();
            let mut value = [0.1, 0.2, 0.30000000000000004];
            let original = value;
            let mut id = egui::Id::NULL;
            let mut draw = |events| {
                let output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(440., 240.),
                        )),
                        focused: true,
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        fields.valid = true;
                        if vector {
                            id = ui.id().with("rotation");
                            value = fields.vector(
                                ui,
                                "rotation",
                                "Rotation XYZ",
                                value,
                                ("rad", 1.),
                                false,
                            );
                        } else {
                            id = ui.id().with("angle");
                            value[2] =
                                fields.number(ui, "angle", "Angle", value[2], ("rad", 1.), false);
                        }
                    },
                );
                output.drop_without_applying_deltas();
                (id, value, fields.all_valid())
            };
            let (id, _, _) = draw(vec![]);
            let active = if vector { id.with(2usize) } else { id };
            ctx.memory_mut(|memory| memory.request_focus(active));
            draw(vec![]);
            let key = |key, modifiers| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            };
            let (_, valid_prefix, _) = draw(vec![
                key(egui::Key::A, egui::Modifiers::COMMAND),
                egui::Event::Text("pi".into()),
            ]);
            assert_eq!(valid_prefix[2], std::f64::consts::PI);
            let (_, _, valid) = draw(vec![egui::Event::Text(" /".into())]);
            assert!(!valid);
            let (_, cancelled, valid) = draw(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
            assert!(valid);
            assert_eq!(
                cancelled, original,
                "Cancellation must discard valid prefixes as well as unfinished text; vector={vector}"
            );

            ctx.memory_mut(|memory| memory.request_focus(id));
            draw(vec![]);
            draw(vec![
                key(egui::Key::A, egui::Modifiers::COMMAND),
                egui::Event::Text("1.25".into()),
            ]);
            let (_, accepted, valid) = draw(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
            assert!(valid);
            assert_eq!(accepted[if vector { 0 } else { 2 }], 1.25);

            ctx.memory_mut(|memory| memory.request_focus(active));
            draw(vec![]);
            draw(vec![
                key(egui::Key::A, egui::Modifiers::COMMAND),
                egui::Event::Text("pi".into()),
            ]);
            let (_, _, valid) = draw(vec![egui::Event::Text(" /".into())]);
            assert!(!valid);
            let (_, cancelled, valid) = draw(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
            assert!(valid);
            assert_eq!(
                cancelled, accepted,
                "Enter establishes the next baseline; cancelling Z preserves accepted X; vector={vector}"
            );
        }
    }
}
