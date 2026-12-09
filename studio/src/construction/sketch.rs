//! Edit a Component Sketch or review a Solid operation on one saved profile.
mod annotation;
mod construction_line;
mod contour;
mod cutouts;
mod drawing;
mod expressions;
mod face_projection;
pub(crate) mod history;
mod independent;
mod linked;
mod offset;
mod open_path;
mod plane_picker;
mod polygon;
mod profile_fields;
mod profile_join;
mod profile_selection;
pub(super) use profile_selection::inside_outline;
mod reference_line;
mod section;
mod snap;
mod sweep;
mod sweep_canvas;
mod trim;
mod viewport_plane;

use super::{Fields, cad_edit, cad_parameter_values, cad_task};
use crate::{
    app::Editor,
    source::{
        Assembly, CadContourAxis, CadGeometry, CadLength, CadPlane, CadProfile, CadSketchPlane,
        Definition, Edit, Geometry, Kind, Pose, SketchLineRelation, Solid, SourceDocument,
    },
    ui::{
        icons::{self, Icon},
        theme, widgets,
    },
    viewport::modeling_context,
    workbench::design_overlay::{Panels, Side},
};
use bevy::math::{DQuat, DVec3, EulerRot};
use bevy_egui::egui;
use contour::Contour;
use drawing::{Drawing, Output as DrawingOutput, Tool as DrawingTool};
use expressions::Dimensions;
use phoxal::model::identity::{InstanceId, ObjectId, SourceDigest};
use polygon::Polygon;
pub(crate) use profile_selection::Selection as ProfileSelection;
use std::{
    borrow::Cow,
    collections::BTreeMap,
    path::PathBuf,
    time::{Duration, Instant},
};
use sweep::Draft as SweepDraft;
pub(crate) use sweep::Kind as SweepKind;

const RECTANGLE_FIELDS: [(&str, &str); 2] =
    [("sketch-width", "Width"), ("sketch-height", "Height")];

pub(super) struct Task {
    owner: PathBuf,
    scope: Vec<InstanceId>,
    revision: SourceDigest,
    name: String,
    previous_view: crate::camera::View,
    aligned_plane: Option<Pose>,
    mode: Mode,
    plane: CadSketchPlane,
    custom_pose: Option<Pose>,
    plane_fields: Fields,
    drawing: Drawing,
    drawing_tool: Option<DrawingTool>,
    sweep_after_finish: Option<SweepKind>,
    curve_edit: Option<CurveEdit>,
    profile_join: Option<profile_join::Session>,
    coincident: Option<independent::Coincident>,
    point_symmetry: Option<independent::PointSymmetry>,
    collapse_browser: Option<bool>,
    collapse_palette: bool,
    slice: bool,
    panel_priority: Side,
    reference_line: Option<reference_line::Capture>,
    plane_choice: plane_picker::State,
    face_label: Option<String>,
    face_boundary: Vec<Vec<[f64; 2]>>,
    face_outline: Option<Result<plane_picker::FaceProfile, &'static str>>,
    face_projection: Option<face_projection::Projection>,
    section_plan_view: Option<crate::camera::View>,
    history: history::History,
    review: cad_edit::Review,
    error: Option<String>,
}

enum Mode {
    Sketch(Box<independent::Draft>),
    Operation(Box<linked::Task>),
}

enum CurveEdit {
    Intersection(trim::Session),
    Offset(offset::Session),
}

enum Profile {
    Rectangle([f64; 2]),
    Circle(f64),
    Polygon(Polygon),
    Contour(Contour),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProfileKind {
    Rectangle,
    Circle,
    Polygon,
    Contour,
}

impl ProfileKind {
    const ALL: [Self; 4] = [Self::Rectangle, Self::Circle, Self::Polygon, Self::Contour];

    fn label(self) -> &'static str {
        match self {
            Self::Rectangle => "Rectangle",
            Self::Circle => "Circle",
            Self::Polygon => "Polygon",
            Self::Contour => "Contour",
        }
    }
}

impl Profile {
    fn kind(&self) -> ProfileKind {
        match self {
            Self::Rectangle(_) => ProfileKind::Rectangle,
            Self::Circle(_) => ProfileKind::Circle,
            Self::Polygon(_) => ProfileKind::Polygon,
            Self::Contour(_) => ProfileKind::Contour,
        }
    }

    fn from_cad(profile: &CadProfile) -> Self {
        match profile {
            CadProfile::Rectangle { size, .. } => {
                Self::Rectangle(size.each_ref().map(CadLength::metres))
            }
            CadProfile::Circle { diameter, .. } => Self::Circle(diameter.metres()),
            CadProfile::Polygon(points) => Self::Polygon(Polygon::from_cad(points)),
            CadProfile::Contour(contour) => Self::Contour(Contour::from_cad(contour)),
        }
    }

    fn valid(&self) -> bool {
        match self {
            Self::Rectangle(size) => size.iter().copied().all(valid_dimension),
            Self::Circle(diameter) => valid_dimension(*diameter),
            Self::Polygon(polygon) => polygon.valid(),
            Self::Contour(contour) => contour.valid(),
        }
    }

    fn authored(&self, original: Option<&CadProfile>) -> Result<CadProfile, String> {
        let zero = CadLength::literal_metres(0.).unwrap();
        let center = [zero.clone(), zero];
        match (self, original) {
            (Self::Rectangle([width, height]), None) => Ok(CadProfile::Rectangle {
                center,
                size: [literal_length(*width)?, literal_length(*height)?],
            }),
            (Self::Circle(diameter), None) => Ok(CadProfile::Circle {
                center,
                diameter: literal_length(*diameter)?,
            }),
            (Self::Rectangle([width, height]), Some(CadProfile::Rectangle { center, size })) => {
                Ok(CadProfile::Rectangle {
                    center: center.clone(),
                    size: [
                        edited_length(*width, &size[0])?,
                        edited_length(*height, &size[1])?,
                    ],
                })
            }
            (Self::Circle(value), Some(CadProfile::Circle { center, diameter })) => {
                Ok(CadProfile::Circle {
                    center: center.clone(),
                    diameter: edited_length(*value, diameter)?,
                })
            }
            (Self::Polygon(polygon), None | Some(CadProfile::Polygon(_))) => polygon.authored(),
            (Self::Contour(contour), None | Some(CadProfile::Contour(_))) => contour.authored(),
            _ => Err("Keep the existing sketch profile type".into()),
        }
    }

    fn show_fields(
        &mut self,
        ui: &mut egui::Ui,
        fields: &mut Fields,
        expressions: Option<&BTreeMap<String, f64>>,
        topology_locked: bool,
        length_driven: bool,
    ) {
        match self {
            Self::Rectangle(size) => {
                for ((key, label), length) in RECTANGLE_FIELDS.into_iter().zip(size) {
                    *length = sketch_size(ui, fields, key, label, *length);
                }
            }
            Self::Circle(diameter) => {
                *diameter = sketch_size(ui, fields, "sketch-diameter", "Diameter", *diameter);
            }
            Self::Polygon(polygon) => polygon.show(ui, topology_locked),
            Self::Contour(contour) => contour.show(ui, expressions, topology_locked, length_driven),
        }
    }
}

pub(super) fn begin_independent(editor: &mut Editor) {
    if active(editor) {
        return;
    }
    begin_component_sketch(editor, None);
    if picking_plane(editor) && !plane_picker::has_faces(editor) {
        plane_picker::frame_origin(editor);
    }
}

pub(super) fn begin_existing(editor: &mut Editor, id: &ObjectId) {
    begin_component_sketch(editor, Some(id));
}

fn begin_component_sketch(editor: &mut Editor, existing: Option<&ObjectId>) {
    let Some((owner, document)) = editor.active.clone().zip(editor.document()) else {
        return;
    };
    if !super::can_begin_sketch(editor)
        || !editor.editable()
        || document.kind() != Kind::Component
        || document.is_composite_component()
    {
        return;
    }
    let Definition::Assembly(component) = document.definition() else {
        return;
    };
    let (name, plane, draft) = if let Some(id) = existing {
        let Some(sketch) = component.sketches.iter().find(|sketch| &sketch.id == id) else {
            return;
        };
        (
            if sketch.label.trim().is_empty() {
                sketch.id.to_string()
            } else {
                sketch.label.clone()
            },
            sketch.plane,
            independent::Draft::from_source(sketch, &component.cad_parameters),
        )
    } else {
        if component.sketches.len() >= crate::source::ComponentSketch::MAX_PER_COMPONENT {
            editor.fail("This Component already has the maximum number of Sketches.".into());
            return;
        }
        let (number, id) = (1..)
            .map(|number| (number, ObjectId::new(format!("sketch_{number}")).unwrap()))
            .find(|(_, id)| document.object_element(id.as_str()).is_none())
            .expect("the bounded Component source cannot occupy every Sketch ID");
        let name = format!("Sketch {number}");
        (
            name.clone(),
            CadSketchPlane::Principal(CadPlane::Xy),
            independent::Draft::new(id, name, &component.cad_parameters),
        )
    };
    crate::workbench::spatial::cancel(editor);
    editor.construction.cancel_placement();
    let mut task = Task::new(
        editor,
        owner,
        &document,
        name,
        Mode::Sketch(Box::new(draft)),
    );
    task.plane = plane;
    if existing.is_none() {
        task.plane_choice = plane_picker::State::picking();
    }
    editor.construction.sketch = Some(task);
}

pub(super) fn begin_on_face(
    editor: &mut Editor,
    pick: Result<crate::viewport::PlanarFacePick, String>,
) {
    if !super::can_begin_sketch(editor) {
        return;
    }
    match pick {
        Ok(pick) => {
            begin_component_sketch(editor, None);
            if let Some(task) = &mut editor.construction.sketch {
                task.plane_choice = plane_picker::State::capture(pick);
            }
        }
        Err(error) => editor.fail(error),
    }
}

pub(super) fn begin_new_sweep(editor: &mut Editor, kind: SweepKind) {
    let Some((owner, document)) = editor.active.clone().zip(editor.document()) else {
        return;
    };
    let Some(component) = sketch_owner(&document) else {
        return;
    };
    if !super::can_begin_sketch(editor) || !editor.editable() {
        return;
    }
    let solid = (1..)
        .map(|number| ObjectId::new(format!("solid_{number}")).unwrap())
        .find(|id| document.object_element(id.as_str()).is_none())
        .expect("the bounded Component source cannot occupy every Solid ID");
    let bodies = crate::viewport::bodies(editor);
    let stocks: Vec<_> = component
        .solids
        .iter()
        .filter_map(|solid| {
            let Geometry::Cad(cad) = &solid.geometry else {
                return None;
            };
            if cad.features.len() >= CadGeometry::MAX_FEATURES {
                return None;
            }
            let body = bodies.iter().find(|body| {
                body.address.scope == editor.occurrence && body.address.object == solid.id
            })?;
            Some(linked::Stock {
                solid: solid.id.clone(),
                label: document.object_name(&solid.id),
                feature: cad_edit::next_feature(cad, kind.name()),
                solid_from_component: crate::mechanics::relative(body.pose, Pose::default()),
            })
        })
        .collect();
    let stock = stocks
        .iter()
        .position(|stock| editor.selected() == Some(&stock.solid))
        .or_else(|| (stocks.len() == 1).then_some(0));
    let parameters = cad_parameter_values(&component.cad_parameters, &[]);
    let target = linked::Target::Create {
        solid,
        mode: None,
        stocks,
        stock,
    };
    let mut operation = linked::Task::new(kind, target, parameters);
    operation.restrict_to_sketch(editor.selected(), component);
    let preselected = profile_selection::current(editor, &document);
    let initial = {
        let mut candidates = operation.profiles(component);
        let first = candidates.next();
        if let Some(key) = preselected {
            first
                .into_iter()
                .chain(candidates)
                .find(|(sketch, profile)| sketch.id == key.sketch && profile.id == key.profile)
        } else {
            first.filter(|_| candidates.next().is_none())
        }
    };
    if let Some((sketch, profile)) = initial {
        operation.choose(linked::ProfileKey::new(sketch, profile), sketch, component);
    }
    super::cancel(editor);
    enter_operation(editor, owner, &document, operation);
}

pub(super) fn begin_edit(
    editor: &mut Editor,
    solid: &Solid,
    feature: &ObjectId,
    return_to_history: bool,
) {
    if active(editor) || !editor.editable() {
        return;
    }
    let Geometry::Cad(cad) = &solid.geometry else {
        return;
    };
    let Some(sweep) = cad.sweep(feature) else {
        return;
    };
    let Some((owner, document)) = editor.active.clone().zip(editor.document()) else {
        return;
    };
    let Some(component) = sketch_owner(&document) else {
        return;
    };
    let parameters = cad_parameter_values(&component.cad_parameters, &cad.parameters);
    enter_operation(
        editor,
        owner,
        &document,
        linked::Task::edit(solid, feature, sweep, parameters, return_to_history),
    );
}

fn enter_operation(
    editor: &mut Editor,
    owner: PathBuf,
    document: &SourceDocument,
    operation: linked::Task,
) {
    crate::workbench::spatial::cancel(editor);
    editor.construction.cancel_placement();
    let name = operation.label().to_owned();
    editor.construction.sketch = Some(Task::new(
        editor,
        owner,
        document,
        name,
        Mode::Operation(Box::new(operation)),
    ));
}

pub(super) fn edit_kind(cad: &CadGeometry) -> Option<SweepKind> {
    cad.sweep(cad.base.id())
        .map(|sweep| SweepKind::from_cad(&sweep.operation))
}

pub(super) fn has_compatible_profile(component: &Assembly, kind: SweepKind) -> bool {
    linked::compatible_profiles(component, kind)
        .next()
        .is_some()
}

fn sketch_owner(document: &SourceDocument) -> Option<&Assembly> {
    match document.definition() {
        Definition::Assembly(component)
            if document.kind() == Kind::Component && !document.is_composite_component() =>
        {
            Some(component)
        }
        _ => None,
    }
}

fn has_linked_solids(component: &Assembly, sketch: &ObjectId) -> bool {
    linked_solids(component, sketch).next().is_some()
}

fn linked_solids<'a>(
    component: &'a Assembly,
    sketch: &'a ObjectId,
) -> impl Iterator<Item = &'a crate::source::Solid> {
    component.solids.iter().filter(
        move |solid| matches!(&solid.geometry, Geometry::Cad(cad) if cad.uses_sketch(sketch)),
    )
}

pub(crate) fn edited_sketch_solids(editor: &Editor) -> Vec<ObjectId> {
    let Some(Mode::Sketch(draft)) = editor
        .construction
        .sketch
        .as_ref()
        .filter(|task| task.plane_choice.ready() && task.face_projection.is_none())
        .map(|task| &task.mode)
    else {
        return Vec::new();
    };
    editor
        .document()
        .as_deref()
        .and_then(sketch_owner)
        .map_or_else(Vec::new, |component| {
            linked_solids(component, draft.id())
                .map(|solid| solid.id.clone())
                .collect()
        })
}

pub(crate) fn active(editor: &Editor) -> bool {
    editor.construction.sketch.is_some()
}

pub(crate) fn picking_plane(editor: &Editor) -> bool {
    editor
        .construction
        .sketch
        .as_ref()
        .is_some_and(|task| !task.plane_choice.ready())
}

pub(crate) fn solid_preview(editor: &Editor) -> Option<super::SolidPreview<'_>> {
    let task = editor.construction.sketch.as_ref()?;
    let Mode::Operation(operation) = &task.mode else {
        return None;
    };
    if !task.source_current(editor) {
        return None;
    }
    let document = editor.document()?;
    let prepared = operation
        .displayed(sketch_owner(&document)?)?
        .solid(operation.solid()?)?;
    Some(super::SolidPreview {
        replace: operation.replaced_solid(),
        solid: &prepared.solid,
        pose: prepared.solid.pose,
        geometry: &prepared.geometry,
    })
}

pub(crate) fn additional_solid_previews(editor: &Editor) -> Vec<super::SolidPreview<'_>> {
    let Some(task) = &editor.construction.sketch else {
        return Vec::new();
    };
    let Mode::Operation(operation) = &task.mode else {
        return Vec::new();
    };
    if operation.additional.is_empty() || !task.source_current(editor) {
        return Vec::new();
    }
    let Some(document) = editor.document() else {
        return Vec::new();
    };
    let Some(prepared) =
        sketch_owner(&document).and_then(|component| operation.displayed(component))
    else {
        return Vec::new();
    };
    prepared
        .solids()
        .filter(|solid| operation.solid() != Some(&solid.solid.id))
        .map(|solid| super::SolidPreview {
            replace: None,
            solid: &solid.solid,
            pose: solid.solid.pose,
            geometry: &solid.geometry,
        })
        .collect()
}

pub(super) fn has_unapplied_changes(editor: &Editor) -> bool {
    editor
        .construction
        .sketch
        .as_ref()
        .is_some_and(|task| match &task.mode {
            Mode::Sketch(draft) => {
                task.plane_choice.ready()
                    && (task.busy()
                        || !task.sketch_valid()
                        || draft.changed(task.plane)
                        || draft.unapplied_dimension())
            }
            Mode::Operation(operation) => operation.has_changes(),
        })
}

pub(crate) fn drawing_active(editor: &Editor) -> bool {
    editor
        .construction
        .sketch
        .as_ref()
        .is_some_and(|task| matches!(task.mode, Mode::Sketch(_)))
}

pub(crate) fn projection_view_active(editor: &Editor) -> bool {
    !editor.view.orthographic
        && editor
            .construction
            .sketch
            .as_ref()
            .is_some_and(|task| task.face_projection.is_some())
}

pub(crate) fn hovered_face_segments(editor: &Editor) -> impl Iterator<Item = [[f64; 3]; 2]> + '_ {
    editor
        .construction
        .sketch
        .as_ref()
        .into_iter()
        .flat_map(plane_picker::hovered_face_segments)
}

enum SketchIssue<'a> {
    Geometry(Cow<'a, str>),
    Constraint(&'a str),
}

impl SketchIssue<'_> {
    fn title(&self) -> &'static str {
        match self {
            Self::Geometry(_) => "Invalid Geometry",
            Self::Constraint(_) => "Conflicting Constraints",
        }
    }

    fn detail(&self) -> &str {
        match self {
            Self::Geometry(detail) => detail,
            Self::Constraint(detail) => detail,
        }
    }
}

pub(super) fn draft_status(editor: &Editor) -> Option<&'static str> {
    let task = editor.construction.sketch.as_ref()?;
    if let Mode::Operation(operation) = &task.mode {
        if !task.source_current(editor) {
            return None;
        }
        let document = editor.document()?;
        let component = sketch_owner(&document)?;
        return operation
            .progress(component)
            .or_else(|| operation.prepared(component).map(|_| "Exact preview"));
    }
    Some(match task.sketch_issue()? {
        SketchIssue::Geometry(_) => "Sketch · Invalid Geometry",
        SketchIssue::Constraint(_) => "Sketch · Conflicting Constraints",
    })
}

pub(crate) fn can_finish_into_sweep(editor: &Editor) -> bool {
    editor.construction.sketch.as_ref().is_some_and(|task| {
        !task.busy()
            && task.sketch_ready()
            && task.profile_join.is_none()
            && task.curve_edit.is_none()
            && matches!(&task.mode, Mode::Sketch(draft) if draft.counts()[0] > 0)
    })
}

pub(crate) fn finish_into_sweep(editor: &mut Editor, kind: SweepKind) {
    if !can_finish_into_sweep(editor) {
        return;
    }
    if let Some(task) = &mut editor.construction.sketch {
        task.sweep_after_finish = Some(kind);
    }
    finish(editor);
}

pub(crate) fn operation_active(editor: &Editor) -> bool {
    active(editor) && !drawing_active(editor)
}

pub(super) fn operation_kind(editor: &Editor) -> Option<SweepKind> {
    match &editor.construction.sketch.as_ref()?.mode {
        Mode::Operation(operation) => Some(operation.kind()),
        Mode::Sketch(_) => None,
    }
}

pub(crate) fn picking_operation_profile(editor: &Editor) -> bool {
    matches!(
        editor.construction.sketch.as_ref().map(|task| &task.mode),
        Some(Mode::Operation(operation)) if operation.picking_profile()
    )
}

pub(crate) fn frame_operation(editor: &mut Editor) {
    if picking_operation_profile(editor) {
        frame_operation_profiles(editor, false);
    } else if picking_operation_axis(editor) || operation_axis_crosses_profile(editor) {
        frame_operation_profiles(editor, true);
    } else if let Some(Task {
        mode: Mode::Operation(operation),
        ..
    }) = &editor.construction.sketch
    {
        let context = operation.context_solid().cloned();
        crate::viewport::fit_solid_preview(editor, context.as_ref(), false);
    }
}

pub(crate) fn picking_operation_axis(editor: &Editor) -> bool {
    matches!(
        editor.construction.sketch.as_ref().map(|task| &task.mode),
        Some(Mode::Operation(operation)) if operation.picking_axis()
    )
}

pub(crate) fn frame_editing(editor: &mut Editor) {
    let Some(task) = editor.construction.sketch.take() else {
        return;
    };
    if let Some(plane) = task.frame() {
        task.frame_profile(
            editor,
            plane,
            crate::workbench::design_overlay::sketch_frame_rect(editor),
        );
    }
    editor.construction.sketch = Some(task);
}

pub(crate) fn operation_axis_crosses_profile(editor: &Editor) -> bool {
    let Some(Task {
        mode: Mode::Operation(operation),
        ..
    }) = &editor.construction.sketch
    else {
        return false;
    };
    editor
        .document()
        .as_deref()
        .and_then(sketch_owner)
        .is_some_and(|component| operation.crossing_axis(component))
}

pub(crate) fn paint_selected(
    ui: &egui::Ui,
    editor: &mut Editor,
    response: &egui::Response,
    picking: bool,
) -> bool {
    if active(editor) {
        return false;
    }
    let Some((id, document)) = editor.selected().zip(editor.document()) else {
        return false;
    };
    let Definition::Assembly(component) = document.definition() else {
        return false;
    };
    let Some(sketch) = component.sketches.iter().find(|sketch| &sketch.id == id) else {
        return false;
    };
    let frame = offset_plane(sketch.plane, sketch.offset.metres());
    let painter = ui.painter_at(editor.canvas);
    let stroke = egui::Stroke::new(1.5, theme::SECONDARY.color());
    if editor.preferences.sketch_display.points {
        for point in &sketch.points {
            if let Some(center) = viewport_plane::project(editor, frame, point.metres()) {
                paint_reference_point(&painter, center, stroke);
            }
        }
    }
    for line in &sketch.construction_lines {
        let [start, end] = line
            .endpoints()
            .map(|point| viewport_plane::project(editor, frame, point));
        if let Some((start, end)) = start.zip(end) {
            construction_line::paint(&painter, [start, end], stroke);
        }
    }
    for path in sketch
        .open_paths
        .iter()
        .filter(|path| !sketch.path_drives_profile(&path.id))
    {
        for points in open_path::source_outlines(path) {
            paint_projected_outline(&painter, editor, frame, &points, stroke);
        }
    }
    let hit = profile_selection::paint(
        editor,
        response,
        sketch
            .profiles
            .iter()
            .map(|profile| (sketch, profile, frame)),
        profile_selection::current(editor, &document),
        picking && editor.editable() && !editor.edit_in_progress(),
        false,
        &painter,
    );
    match hit {
        profile_selection::Pick::Profile(key) => {
            profile_selection::select(editor, &document, key);
            ui.ctx().request_repaint();
            true
        }
        profile_selection::Pick::Overlap => true,
        profile_selection::Pick::None => false,
    }
}

pub(super) fn paint_reference_point(
    painter: &egui::Painter,
    center: egui::Pos2,
    stroke: egui::Stroke,
) {
    painter.add(egui::Shape::closed_line(
        [
            egui::vec2(0., -4.),
            egui::vec2(4., 0.),
            egui::vec2(0., 4.),
            egui::vec2(-4., 0.),
        ]
        .map(|offset| center + offset)
        .to_vec(),
        stroke,
    ));
}
fn paint_projected_outline(
    painter: &egui::Painter,
    editor: &Editor,
    frame: Pose,
    points: &[[f64; 2]],
    stroke: egui::Stroke,
) {
    for edge in points.windows(2) {
        let first = viewport_plane::project(editor, frame, edge[0]);
        let second = viewport_plane::project(editor, frame, edge[1]);
        if let Some((first, second)) = first.zip(second) {
            painter.line_segment([first, second], stroke);
        }
    }
}

pub(crate) fn advance(ctx: &egui::Context, editor: &mut Editor) {
    let Some(mut task) = editor.construction.sketch.take() else {
        return;
    };
    if !task.source_current(editor) {
        task.restore_view(editor);
        ctx.request_repaint();
        return;
    }
    plane_picker::poll(&mut task, editor, ctx);
    if let Some(frame) = task.frame()
        && let Mode::Sketch(draft) = &mut task.mode
        && let Some(component) = editor.document().as_deref().and_then(sketch_owner)
    {
        draft.refresh_sections(frame, component);
    }
    if let Some(frame) = task.frame()
        && let Mode::Sketch(draft) = &task.mode
        && let Some(projection) = &mut task.face_projection
        && let Some(result) = projection.advance(editor, frame, draft.id())
    {
        task.error = result.err();
        ctx.request_repaint();
    }
    if let Some(frame) = task.frame()
        && let Some(capture) = &mut task.reference_line
        && let Some([start, end]) = capture.advance(editor, frame)
    {
        task.reference_line = None;
        task.accept_drawing(DrawingOutput::ConstructionLine { start, end }, None);
        task.drawing_tool = None;
        task.record_history();
        ctx.request_repaint();
    }
    if let Mode::Operation(operation) = &mut task.mode
        && let Some(document) = editor.document()
        && let Some(component) = sketch_owner(&document)
    {
        operation.advance_preview(
            ctx,
            editor,
            &task.owner,
            &document,
            component,
            Instant::now(),
        );
    }
    if task
        .review
        .poll_definition(editor, &task.owner, task.revision)
    {
        task.complete(editor);
        ctx.request_repaint();
        return;
    }
    if task.busy()
        || task
            .face_projection
            .as_ref()
            .is_some_and(face_projection::Projection::pending)
        || task
            .reference_line
            .as_ref()
            .is_some_and(reference_line::Capture::pending)
    {
        ctx.request_repaint_after(Duration::from_millis(50));
    }
    editor.construction.sketch = Some(task);
}

pub(crate) fn draft_counts(editor: &Editor, id: &ObjectId) -> Option<[usize; 4]> {
    let task = editor.construction.sketch.as_ref()?;
    match &task.mode {
        Mode::Sketch(draft) if draft.id() == id => {
            let [profiles, paths, lines] = draft.counts();
            Some([profiles, paths, lines, draft.point_count()])
        }
        _ => None,
    }
}

pub(crate) fn browser_hidden(editor: &Editor) -> bool {
    editor
        .construction
        .sketch
        .as_ref()
        .and_then(|task| task.collapse_browser)
        .unwrap_or(crate::workbench::browser_collapsed(editor))
}

pub(crate) fn panels(editor: &Editor) -> Panels {
    editor
        .construction
        .sketch
        .as_ref()
        .map_or_else(Panels::default, |task| task.panels(editor))
}

pub(crate) fn slice_plane(editor: &Editor) -> Option<Pose> {
    let task = editor.construction.sketch.as_ref()?;
    (task.slice && drawing_active(editor))
        .then(|| task.frame())
        .flatten()
}

fn palette_command(task: &Task) -> Option<&'static str> {
    if matches!(task.curve_edit, Some(CurveEdit::Offset(_))) {
        Some("Offset")
    } else if let Some(symmetry) = &task.point_symmetry {
        Some(symmetry.title())
    } else {
        task.face_projection
            .as_ref()
            .map(face_projection::Projection::title)
    }
}

pub(crate) fn command_panel_title(editor: &Editor) -> Option<&'static str> {
    editor
        .construction
        .sketch
        .as_ref()
        .and_then(palette_command)
}

pub(crate) fn palette(ui: &mut egui::Ui, editor: &mut Editor) -> bool {
    let fit = crate::workbench::design_overlay::sketch_frame_rect(editor);
    let document = editor.document();
    let projection_ready = editor
        .construction
        .sketch
        .as_ref()
        .and_then(|task| task.face_projection.as_ref())
        .is_some_and(|projection| projection.ready(editor));
    let has_reference = modeling_context::visible(editor)
        || modeling_context::temporary_info(editor).next().is_some();
    let mut look_at = false;
    let display = &mut editor.preferences.sketch_display;
    let Some(task) = &mut editor.construction.sketch else {
        return false;
    };
    let task_busy = task.busy();
    let panel_title = palette_command(task).unwrap_or("Sketch Palette");
    widgets::panel_header::section(ui, panel_title, |_| {});
    if let Some(symmetry) = &mut task.point_symmetry
        && let Mode::Sketch(draft) = &mut task.mode
    {
        let actions = symmetry.panel(ui, draft);
        if actions.accept
            && let Some(symmetry) = task.point_symmetry.take()
        {
            symmetry.apply(draft);
            task.error = None;
            task.review.error = None;
            task.record_history();
        } else if actions.cancel {
            task.point_symmetry = None;
        }
        return false;
    }
    if let Some(CurveEdit::Offset(offset)) = &mut task.curve_edit
        && let Mode::Sketch(draft) = &mut task.mode
    {
        let capacity = draft.offset_capacity();
        let actions = widgets::numeric::form_scope(ui, |ui| {
            offset.panel(ui, capacity, task.error.as_deref())
        });
        if actions.accept {
            let component = document.as_deref().and_then(sketch_owner);
            let sketch = draft.id().clone();
            let result = offset.outputs(capacity).and_then(|outputs| {
                draft.apply_offset(task.plane, outputs, |profile| {
                    component
                        .is_some_and(|component| profile_is_in_use(component, &sketch, profile))
                })
            });
            task.error = result.err();
            if task.error.is_none() {
                task.curve_edit = None;
                task.review.error = None;
                task.record_history();
            }
        } else if actions.cancel {
            task.curve_edit = None;
            task.error = None;
        }
        return false;
    }
    if let Some(projection) = &mut task.face_projection
        && let Mode::Sketch(draft) = &mut task.mode
    {
        let capacity = draft.section_capacity();
        match projection.show(
            ui,
            projection_ready,
            capacity,
            !editor.view.orthographic,
            task.error.as_deref(),
        ) {
            face_projection::Action::Wait => {}
            face_projection::Action::Reselect => {
                projection.reselect();
                task.error = None;
            }
            face_projection::Action::ChangeTarget(target) => {
                projection.set_target(target);
                task.error = None;
            }
            face_projection::Action::ChangeView => {
                if let Some(plan) = task.section_plan_view.take() {
                    editor.view = plan;
                } else if let Some(plane) = task.frame() {
                    task.section_plan_view = Some(editor.view.clone());
                    viewport_plane::orient_preview(&mut editor.view, plane);
                    crate::viewport::fit_all_in(editor, fit);
                }
            }
            face_projection::Action::Add => {
                let mut applied = false;
                if projection_ready {
                    if let Some((id, source, section)) = projection.replacement() {
                        task.error = draft.replace_section(task.plane, id, source, section).err();
                        applied = task.error.is_none();
                    } else if projection
                        .preview()
                        .is_some_and(|preview| preview.fits(capacity))
                        && let Some((preview, link)) = task
                            .face_projection
                            .take()
                            .and_then(face_projection::Projection::take_preview)
                    {
                        draft.add_section(preview, link);
                        applied = true;
                    }
                }
                if applied {
                    task.face_projection = None;
                    task.error = None;
                    task.review.error = None;
                    task.record_history();
                }
            }
            face_projection::Action::Cancel => {
                task.face_projection = None;
                task.error = None;
            }
        }
        return false;
    }
    if let (Mode::Sketch(draft), Some(document)) = (&task.mode, document.as_deref())
        && let Some(reference) = &draft.face_reference
    {
        plane_picker::face_reference_info(ui, reference, document, task.plane);
    } else if let Some(label) = &task.face_label {
        ui.weak(label);
    }
    if !task.review.busy() {
        task.show_sketch_status(ui);
    }
    if let Mode::Sketch(draft) = &mut task.mode {
        draft.show_point_symmetry_status(ui);
        if !task_busy
            && task.drawing_tool.is_none()
            && task.curve_edit.is_none()
            && task.reference_line.is_none()
            && task.profile_join.is_none()
            && task.coincident.is_none()
            && !draft.selecting_dimension
            && let Some(action) = draft.show_section_link(ui, |id| {
                document
                    .as_deref()
                    .map_or_else(|| id.to_string(), |doc| doc.object_name(id))
            })
        {
            match action {
                independent::SectionLinkAction::Replace { profile, face } => {
                    task.face_projection =
                        Some(face_projection::Projection::replace(profile, face));
                    task.error = None;
                    task.panel_priority = Side::Palette;
                }
                independent::SectionLinkAction::Detach => {
                    task.record_history();
                }
            }
        }
    }
    if let Mode::Sketch(draft) = &task.mode
        && document
            .as_deref()
            .and_then(sketch_owner)
            .is_some_and(|component| has_linked_solids(component, draft.id()))
    {
        ui.weak("Linked Solids rebuild when you finish.");
    }
    if let Some(tool) = task.drawing_tool
        && !task.drawing.precision_open()
        && task.drawing.problem().is_none()
    {
        ui.label(task.drawing.hint(tool));
        if tool == DrawingTool::Point || task.drawing.can_enter_precision() {
            ui.weak("Press Tab in the viewport for exact input.");
        }
        if task.can_finish_open() {
            ui.weak("Press Return to finish the open path.");
        }
        ui.separator();
    }
    if let Some(CurveEdit::Intersection(curve_edit)) = &task.curve_edit {
        ui.label(curve_edit.tool.prompt());
        if let Some(message) = curve_edit.message {
            ui.colored_label(theme::WARNING.color(), message);
        }
        ui.separator();
    }
    if !task_busy
        && task.curve_edit.is_none()
        && task.drawing_tool.is_none()
        && task.profile_join.is_none()
        && task.coincident.is_none()
        && task.reference_line.is_none()
        && let Mode::Sketch(draft) = &mut task.mode
    {
        let component = document.as_deref().and_then(sketch_owner);
        let sketch = draft.id().clone();
        widgets::numeric::form_scope(ui, |ui| {
            if !draft.selecting_dimension {
                draft.show_selected_point(ui);
            }
            draft.show_selected_offset(ui);
            draft.show_selected_tangent_arc(ui, |profile| {
                component.is_some_and(|component| profile_is_in_use(component, &sketch, profile))
            });
        });
    }
    crate::ui::panels::fitted_body(ui, "sketch-palette-fields", 0., |ui| {
        widgets::numeric::form_scope(ui, |ui| {
            if task.review.busy() {
                task.review.progress(ui);
            } else if let Some(component) = document.as_deref().and_then(sketch_owner) {
                match &mut task.mode {
                    Mode::Sketch(draft) => {
                        if task.curve_edit.is_none()
                            && task.drawing_tool.is_none()
                            && task.profile_join.is_none()
                            && task.coincident.is_none()
                            && task.reference_line.is_none()
                            && !draft.selecting_dimension
                        {
                            draft.show_selected_symmetry(ui);
                        }
                        if draft.selecting_dimension {
                            cad_task::selection(
                                ui,
                                "Dimension",
                                "Select sketch geometry",
                                true,
                                true,
                            );
                            ui.weak("Pick a line, arc, circle or dimensioned profile.");
                        }
                        if task.drawing_tool.is_none()
                            && task.reference_line.is_none()
                            && task.face_projection.is_none()
                            && task.curve_edit.is_none()
                            && let Some(outline) = &task.face_outline
                        {
                            let available = outline.is_ok() && draft.can_add();
                            let action = widgets::button::action(
                                ui,
                                "Project face outline",
                                widgets::Action::Ordinary,
                                available,
                            )
                            .on_hover_text(
                                "Copy the selected face’s exact outline into this Sketch.",
                            );
                            let action = if let Err(reason) = outline {
                                action.on_disabled_hover_text(*reason)
                            } else {
                                action.on_disabled_hover_text(
                                    "This Sketch has reached its profile limit.",
                                )
                            };
                            if action.clicked()
                                && let Some(Ok(profile)) = task.face_outline.take()
                            {
                                draft.add_face_profile(profile);
                            }
                        }
                        let construction = task.drawing_tool == Some(DrawingTool::ConstructionLine);
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Line type");
                            let enabled = !task_busy
                                && !draft.editing_dimension()
                                && !task.drawing.unfinished();
                            ui.add_enabled_ui(enabled, |ui| {
                                if ui.selectable_label(!construction, "Normal").clicked()
                                    && construction
                                {
                                    task.drawing_tool = Some(DrawingTool::Line);
                                }
                                if ui
                                    .add_enabled(
                                        draft.can_add_line(),
                                        egui::Button::selectable(construction, "Construction"),
                                    )
                                    .on_hover_text("Draw a dashed reference line.")
                                    .clicked()
                                {
                                    task.drawing.cancel();
                                    task.reference_line = None;
                                    task.face_projection = None;
                                    task.curve_edit = None;
                                    task.profile_join = None;
                                    task.coincident = None;
                                    task.drawing_tool = Some(DrawingTool::ConstructionLine);
                                }
                            });
                        });
                        if let Some(active) = task.drawing_tool
                            && !active.variants().is_empty()
                        {
                            ui.label("Placement");
                            ui.horizontal_wrapped(|ui| {
                                for &(tool, option) in active.variants() {
                                    if ui
                                        .add_enabled(
                                            tool.available(draft),
                                            egui::Button::selectable(active == tool, option),
                                        )
                                        .clicked()
                                        && active != tool
                                    {
                                        task.drawing.cancel();
                                        task.drawing_tool = Some(tool);
                                    }
                                }
                            });
                        }
                        ui.horizontal(|ui| {
                            look_at = widgets::button::icon_action(
                                ui,
                                Icon::Focus,
                                "Look At",
                                widgets::Action::Ordinary,
                                true,
                            )
                            .on_hover_text("Look straight at the Sketch plane.")
                            .clicked();
                            ui.checkbox(&mut task.slice, "Slice").on_hover_text(
                                "Hide solid geometry between you and the Sketch plane.",
                            );
                        });
                        widgets::dialog::disclosure(
                            ui,
                            "Display",
                            ui.id().with("sketch-display"),
                            true,
                            |ui| {
                                let columns = if ui.available_width() >= 264. { 2 } else { 1 };
                                egui::Grid::new("sketch-display-options")
                                    .num_columns(columns)
                                    .spacing(egui::vec2(12., 3.))
                                    .show(ui, |ui| {
                                        let options = [
                                            ("Show Grid", &mut display.grid),
                                            ("Snap to Geometry", &mut display.snap),
                                            ("Show Profile Fill", &mut display.profiles),
                                            ("Show Points", &mut display.points),
                                            ("Show Dimensions", &mut display.dimensions),
                                            ("Show Constraints", &mut display.constraints),
                                        ];
                                        for (index, (label, checked)) in
                                            options.into_iter().enumerate()
                                        {
                                            ui.checkbox(checked, label);
                                            if (index + 1).is_multiple_of(columns) {
                                                ui.end_row();
                                            }
                                        }
                                    });
                            },
                        );
                        if task.drawing_tool.is_none() {
                            ui.separator();
                        }
                        let (empty, can_add_line) = (draft.is_empty(), draft.can_add_line());
                        let inline = draft.editing_dimension();
                        ui.add_enabled_ui(!inline, |ui| {
                            sketch_tools(ui, task, component, empty, has_reference, can_add_line);
                            if task.curve_edit.is_none()
                                && task.profile_join.is_none()
                                && task.coincident.is_none()
                                && task.drawing_tool.is_none()
                                && task.face_projection.is_none()
                            {
                                ui.add_enabled_ui(task.reference_line.is_none(), |ui| {
                                    dimensions(ui, task, component)
                                });
                            }
                        });
                    }
                    Mode::Operation(_) => unreachable!("only Sketch Editing uses the Palette"),
                }
            }
            if let Some(error) = &task.error {
                ui.colored_label(theme::ERROR.color(), error);
            }
            task.review.diagnostic(ui);
        });
    });
    look_at
}

pub(super) fn operation_panel(root: &mut egui::Ui, editor: &mut Editor) {
    let Some(document) = editor.document() else {
        return;
    };
    let Some(component) = sketch_owner(&document) else {
        return;
    };
    let editable = editor.editable()
        && editor
            .construction
            .sketch
            .as_ref()
            .is_some_and(|task| task.source_current(editor) && !task.busy());
    let Some(Task {
        name,
        mode: Mode::Operation(operation),
        ..
    }) = &mut editor.construction.sketch
    else {
        return;
    };
    let target = operation
        .context_solid()
        .map(|id| document.object_name(id))
        .unwrap_or_else(|| operation.destination_label().into());
    let command = match operation.kind() {
        SweepKind::Extrusion => "Extrude",
        SweepKind::Revolution => "Revolve",
    };
    let was_picking_replacement = operation.picking_replacement();
    let was_picking_axis = operation.picking_axis();
    let actions = cad_task::panel(
        root,
        name,
        cad_task::Context::Label(&target),
        command,
        |ui| {
            cad_task::body(ui, |ui| {
                ui.add_enabled_ui(editable, |ui| operation.show(ui, component, &document));
                ui.add_space(theme::GAP);
                if editable {
                    operation.show_preview(ui, component);
                } else {
                    ui.weak("The source changed. Cancel and reopen this operation.");
                }
            });
            if operation.picking_replacement() {
                cad_task::actions(ui, "Keep profile", editable)
            } else if operation.picking_axis() {
                cad_task::actions(ui, "Keep axis", editable)
            } else {
                let ready = editable && operation.prepared(component).is_some();
                let progress = if editable {
                    operation.progress(component)
                } else {
                    None
                };
                cad_task::actions_with_progress(
                    ui,
                    operation.finish_label(),
                    ready,
                    "Cancel",
                    progress,
                )
            }
        },
    );
    if actions.accept && (operation.keep_profile() || operation.keep_axis()) {
        root.ctx().request_repaint();
    } else if actions.accept {
        finish(editor);
    } else if actions.cancel {
        leave(editor);
    } else if !was_picking_replacement && operation.picking_replacement() {
        frame_operation_profiles(editor, false);
    } else if !was_picking_axis && operation.picking_axis() {
        frame_operation_profiles(editor, true);
    }
}

fn sketch_tools(
    ui: &mut egui::Ui,
    task: &mut Task,
    component: &Assembly,
    empty: bool,
    has_reference: bool,
    can_add_line: bool,
) {
    if let Some(coincident) = &mut task.coincident {
        if let Mode::Sketch(draft) = &mut task.mode {
            let sketch = draft.id().clone();
            if coincident.show(draft, ui, |profile| {
                profile_is_in_use(component, &sketch, profile)
            }) {
                task.coincident = None;
                task.review.error = None;
            }
        }
        return;
    }
    if let Some(join) = &mut task.profile_join {
        if let Mode::Sketch(draft) = &task.mode {
            draft.show_join(ui, join);
        }
        return;
    }
    if task.curve_edit.is_some() {
        offer_profile_join(ui, task);
        return;
    }
    if let Some(capture) = &task.reference_line {
        capture.show(ui);
        if widgets::button::action(ui, "Cancel Projection", widgets::Action::Ordinary, true)
            .clicked()
        {
            task.reference_line = None;
        }
        ui.add_space(8.);
        return;
    }

    if let Mode::Sketch(draft) = &task.mode
        && let Some(notice) = draft.region_notice
    {
        ui.colored_label(theme::ACCENT.color(), notice.text());
    }
    if task.drawing_tool.is_some() {
        return;
    } else if empty {
        ui.weak("Choose a tool to start drawing.");
    }
    if task.drawing_tool.is_none()
        && matches!(&task.mode, Mode::Sketch(draft) if draft.has_open_paths())
    {
        let id = ui.id().with("path-tools");
        widgets::dialog::disclosure(ui, "Path tools", id, false, |ui| {
            offer_profile_join(ui, task);
        });
        if task.profile_join.is_some() {
            return;
        }
    }
    if !has_reference {
        return;
    }

    if widgets::button::action(
        ui,
        "Project Reference Line",
        widgets::Action::Ordinary,
        can_add_line,
    )
    .on_hover_text("Pick two surface points to add a dashed line on this Sketch plane.")
    .on_disabled_hover_text("Remove a construction line to add another.")
    .clicked()
    {
        task.drawing.cancel();
        task.drawing_tool = None;
        task.error = None;
        task.reference_line = Some(reference_line::Capture::default());
    }
    ui.add_space(8.);
}

fn offer_profile_join(ui: &mut egui::Ui, task: &mut Task) {
    let Mode::Sketch(draft) = &task.mode else {
        return;
    };
    if !draft.has_open_paths() {
        return;
    }
    if widgets::button::action(
        ui,
        "Create Profile from Paths…",
        widgets::Action::Ordinary,
        draft.can_add() && draft.valid(),
    )
    .on_hover_text("Select open paths that form one closed outline.")
    .on_disabled_hover_text("Free a profile slot and correct invalid Sketch geometry first.")
    .clicked()
    {
        task.error = None;
        task.curve_edit = None;
        task.profile_join = Some(draft.start_join());
    }
    ui.add_space(6.);
}

fn task_progress(ui: &mut egui::Ui, label: &str) {
    ui.horizontal(|ui| {
        ui.spinner();
        ui.label(label);
    });
}

pub(super) fn choose_start_plane(ui: &mut egui::Ui, editor: &mut Editor) {
    plane_picker::panel(ui, editor);
}

pub(crate) fn editing_label(editor: &Editor) -> Option<String> {
    let task = editor.construction.sketch.as_ref()?;
    let Mode::Sketch(draft) = &task.mode else {
        return None;
    };
    if let Some(coincident) = &task.coincident {
        Some(format!("Coincident · {}", coincident.prompt()))
    } else if task.profile_join.is_some() {
        Some(format!("Create Profile · {}", task.name))
    } else if !panels(editor).palette && draft.selection_count() > 1 {
        Some(format!(
            "Editing {} · {} selected",
            task.name,
            draft.selection_count()
        ))
    } else {
        Some(format!("Editing {}", task.name))
    }
}

pub(crate) fn editing_controls(ui: &mut egui::Ui, editor: &mut Editor, compact: bool) {
    let displayed = panels(editor);
    let document = editor.document();
    let component = document.as_deref().and_then(sketch_owner);
    let assembly_reference =
        modeling_context::available(editor).then(|| modeling_context::visible(editor));
    let Some(task) = &mut editor.construction.sketch else {
        return;
    };
    let ready = !task.busy() && task.sketch_ready();
    let issue = task.sketch_issue();
    let unavailable = issue
        .as_ref()
        .map_or(
            "Complete the current input or correct invalid fields first.",
            SketchIssue::detail,
        )
        .to_owned();
    let can_finish_open = task.can_finish_open();
    let task_busy = task.busy();
    let offset_active = matches!(task.curve_edit, Some(CurveEdit::Offset(_)));
    let (label, enabled, help) = if task.point_symmetry.is_some() {
        ("Finish Sketch", false, "Add or cancel Symmetry first.")
    } else if offset_active {
        ("Finish Sketch", false, "Add or cancel the Offset first.")
    } else if let Some(join) = &task.profile_join {
        (
            "Create Profile",
            join.ready(),
            "Select paths that form one closed outline.",
        )
    } else if can_finish_open {
        (
            "Finish Open Path",
            true,
            "Keep the lines and arcs in this Sketch as an open path.",
        )
    } else {
        ("Finish Sketch", ready, unavailable.as_str())
    };
    let done = task.coincident.is_none()
        && widgets::button::action(ui, label, widgets::Action::Primary, enabled)
            .on_disabled_hover_text(help)
            .clicked();
    let cancel_label = if task.point_symmetry.is_some() {
        "Cancel Symmetry"
    } else if offset_active {
        "Cancel Offset"
    } else if task.coincident.is_some() {
        "Cancel Coincident"
    } else if task.profile_join.is_some() {
        "Cancel"
    } else {
        "Cancel Sketch"
    };
    let cancel = if compact {
        widgets::button::toolbar_icon(ui, Icon::Close, cancel_label, cancel_label, None, true)
    } else {
        widgets::button::action(ui, cancel_label, widgets::Action::Ordinary, true)
    }
    .on_hover_text("Cancel without applying changes.")
    .clicked();

    let palette_action = if displayed.palette {
        "Hide Sketch Palette"
    } else {
        "Show Sketch Palette"
    };
    if widgets::button::toolbar_icon(
        ui,
        Icon::PanelRight,
        palette_action,
        palette_action,
        None,
        true,
    )
    .clicked()
    {
        task.collapse_palette = displayed.palette;
        if !displayed.palette {
            task.panel_priority = Side::Palette;
        }
        ui.ctx().request_repaint();
    }
    let browser_action = if displayed.browser {
        "Hide Component Browser"
    } else {
        "Show Component Browser"
    };
    if widgets::button::toolbar_icon(
        ui,
        Icon::PanelLeft,
        browser_action,
        browser_action,
        None,
        true,
    )
    .clicked()
    {
        task.collapse_browser = Some(displayed.browser);
        if !displayed.browser {
            task.panel_priority = Side::Browser;
        }
        ui.ctx().request_repaint();
    }
    let toggle_reference = assembly_reference.is_some_and(|visible| {
        crate::workbench::reference_toggle(
            ui,
            visible,
            true,
            !task_busy && task.reference_line.is_none(),
        )
    });
    if task.point_symmetry.is_some() {
        if cancel {
            task.point_symmetry = None;
        }
    } else if offset_active {
        if cancel {
            task.curve_edit = None;
            task.error = None;
        }
    } else if let Some(coincident) = &task.coincident {
        if let Some(error) = coincident.problem() {
            widgets::button::toolbar_icon(ui, Icon::Error, error, error, None, false);
        }
        if cancel {
            task.coincident = None;
        }
    } else if task.profile_join.is_some() {
        if done
            && let (Some(join), Mode::Sketch(draft)) = (task.profile_join.take(), &mut task.mode)
        {
            task.error = draft.apply_join(join).err();
            task.review.error = None;
        } else if cancel {
            task.profile_join = None;
        }
    } else if done && can_finish_open {
        task.finish_open(component);
    } else if done {
        task.sweep_after_finish = None;
        finish(editor);
    } else if cancel {
        leave(editor);
    }
    if toggle_reference {
        modeling_context::toggle(editor);
    }
}

pub(crate) fn complete_sketch_tool(ctx: &egui::Context, editor: &mut Editor) {
    let document = editor.document();
    let Some(task) = &mut editor.construction.sketch else {
        return;
    };
    if matches!(
        task.drawing_tool,
        Some(DrawingTool::Point | DrawingTool::TangentArc)
    ) && !task.drawing.precision_open()
        && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
    {
        task.drawing_tool = None;
        task.drawing.cancel();
        return;
    }
    let can_complete = matches!(task.curve_edit, Some(CurveEdit::Intersection(_)))
        || (task.can_finish_open() && !task.drawing.precision_open());
    if can_complete
        && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
        && task.curve_edit.take().is_none()
    {
        task.finish_open(document.as_deref().and_then(sketch_owner));
    }
}

pub(crate) fn dimension_shortcut(ctx: &egui::Context, editor: &mut Editor) {
    let Some(task) = &mut editor.construction.sketch else {
        return;
    };
    if task.busy()
        || !task.plane_choice.ready()
        || task.reference_line.is_some()
        || task.face_projection.is_some()
        || task.curve_edit.is_some()
        || task.profile_join.is_some()
        || task.coincident.is_some()
        || task.point_symmetry.is_some()
    {
        return;
    }
    let Mode::Sketch(draft) = &mut task.mode else {
        return;
    };
    if task.drawing_tool == Some(DrawingTool::Point) && !task.drawing.can_enter_precision() {
        task.drawing.point_precision(ctx);
    } else if task.drawing_tool.is_some() && task.drawing.can_enter_precision() {
        task.drawing.request_precision();
    } else if !task.drawing.unfinished()
        && !draft.editing_dimension()
        && draft.has_dimension_geometry()
    {
        task.drawing_tool = None;
        if activate_dimension(ctx, draft) {
            task.collapse_palette = false;
            task.panel_priority = Side::Palette;
        }
    }
}

fn activate_dimension(ctx: &egui::Context, draft: &mut independent::Draft) -> bool {
    if draft.has_dimension_selection() {
        if draft.request_viewport_dimension() {
            return false;
        }
        PaletteTarget::Dimensions.request(ctx);
    } else {
        draft.selecting_dimension = true;
    }
    true
}

pub(crate) fn canvas_tools(ui: &mut egui::Ui, editor: &mut Editor) {
    use crate::workbench::cad_commands::{CAD_ICON_SIZE, Mark, sketch_tool};

    let document = editor.document();
    let component = document.as_deref().and_then(sketch_owner);
    let has_section_source = component.is_some_and(|component| !component.solids.is_empty())
        || modeling_context::visible(editor)
        || modeling_context::temporary_info(editor).next().is_some();
    let Some(task) = &mut editor.construction.sketch else {
        return;
    };
    let task_busy = task.busy();
    if let Mode::Sketch(draft) = &mut task.mode {
        let can_select = !task_busy && !draft.editing_dimension();
        let can_draw = can_select && task.point_symmetry.is_none();
        let construction = task.drawing_tool == Some(DrawingTool::ConstructionLine);
        let can_edit_geometry = can_draw
            && !task.drawing.unfinished()
            && task.reference_line.is_none()
            && task.curve_edit.is_none()
            && task.profile_join.is_none()
            && task.coincident.is_none();
        let precise_drawing = can_draw
            && task.drawing_tool.is_some_and(|tool| {
                tool == DrawingTool::Point || task.drawing.can_enter_precision()
            });
        let has_dimensions = can_edit_geometry && draft.has_dimension_geometry();

        ui.scope(|ui| {
            if sketch_tool(
                ui,
                "Select",
                "Click geometry to select it. Cmd/Ctrl-click to toggle items.",
                can_select,
                Some(
                    task.drawing_tool.is_none()
                        && task.reference_line.is_none()
                        && task.face_projection.is_none()
                        && task.curve_edit.is_none()
                        && task.profile_join.is_none()
                        && task.coincident.is_none()
                        && task.point_symmetry.is_none()
                        && !draft.selecting_dimension,
                ),
                false,
                |painter, center, color| {
                    icons::paint_sized(painter, center, Icon::Select, color, CAD_ICON_SIZE)
                },
            )
            .clicked()
            {
                task.drawing_tool = None;
                task.drawing.cancel();
                task.reference_line = None;
                task.face_projection = None;
                task.curve_edit = None;
                task.profile_join = None;
                task.coincident = None;
                task.point_symmetry = None;
                draft.cancel_dimension();
            }

            let point_active = task.drawing_tool == Some(DrawingTool::Point);
            let trim_active = matches!(&task.curve_edit, Some(CurveEdit::Intersection(edit)) if edit.tool == trim::Tool::Trim);
            let extend_active = matches!(&task.curve_edit, Some(CurveEdit::Intersection(edit)) if edit.tool == trim::Tool::Extend);
            let can_extend = can_draw && !task.drawing.unfinished()
                && (extend_active || draft.can_edit_curve(trim::Tool::Extend));
            let mut draw = |ui: &mut egui::Ui, tool: DrawingTool, menu: bool| {
                let tool = task.drawing_tool.filter(|active| active.same_group(tool)).unwrap_or(tool);
                let available = (!construction || matches!(tool, DrawingTool::ConstructionLine | DrawingTool::Point))
                    && tool.available(draft);
                let help = if !can_draw {
                    "Wait for the sketch plane to be available."
                } else if tool == DrawingTool::Point {
                    "Place reference points on the active Sketch plane."
                } else if construction && tool != DrawingTool::ConstructionLine {
                    "Turn off Construction to draw a profile."
                } else if construction {
                    "Draw a dashed reference through two endpoints."
                } else if !available {
                    "Remove existing geometry to make room."
                } else {
                    "Draw on the active sketch plane."
                };
                let glyph = |painter: &egui::Painter, center, color| tool.paint_icon(painter, center, color);
                let active = task.drawing_tool.is_some_and(|active| tool.same_group(active));
                let chosen = if menu {
                    widgets::submenu::command_with_glyph(
                        ui, tool.label(), "", can_draw && available, help, glyph,
                    )
                } else {
                    sketch_tool(
                        ui, tool.label(), help, can_draw && available, Some(active), false, glyph,
                    ).clicked()
                };
                if chosen {
                    draft.region_notice = None;
                    task.reference_line = None;
                    task.face_projection = None;
                    task.curve_edit = None;
                    task.profile_join = None;
                    task.coincident = None;
                    task.drawing_tool = Some(tool);
                    if menu {
                        ui.close();
                    }
                }
            };
            for tool in [
                if construction { DrawingTool::ConstructionLine } else { DrawingTool::Line },
                DrawingTool::Rectangle,
                DrawingTool::Circle,
                DrawingTool::Arc,
            ] {
                draw(ui, tool, false);
            }
            let more = sketch_tool(
                ui,
                "More tools",
                "Place a Sketch point or extend a curve.",
                can_draw,
                Some(point_active || extend_active),
                true,
                |painter, center, color| icons::paint_sized(painter, center, Icon::More, color, CAD_ICON_SIZE),
            );
            let mut extend = false;
            widgets::submenu::popup(&more, |ui| {
                draw(ui, DrawingTool::Point, true);
                extend = widgets::submenu::command(
                    ui, Icon::Extend, trim::Tool::Extend.label(), "", can_extend,
                    "Extend an open line or arc to the next sketch intersection.",
                );
                if extend {
                    ui.close();
                }
            });
            ui.separator();
            let trim = sketch_tool(
                ui,
                trim::Tool::Trim.label(),
                "Remove a span between sketch intersections.",
                can_draw && !task.drawing.unfinished() && (trim_active || draft.can_edit_curve(trim::Tool::Trim)),
                Some(trim_active),
                false,
                |painter, center, color| icons::paint_sized(painter, center, Icon::Trim, color, CAD_ICON_SIZE),
            ).clicked();
            if trim || extend {
                let (tool, active) = if trim { (trim::Tool::Trim, trim_active) } else { (trim::Tool::Extend, extend_active) };
                task.drawing_tool = None;
                task.drawing.cancel();
                task.reference_line = None;
                task.face_projection = None;
                task.profile_join = None;
                task.coincident = None;
                task.error = None;
                task.curve_edit = (!active).then(|| start_curve_edit(draft, component, tool));
            }
            let offset_active = matches!(task.curve_edit, Some(CurveEdit::Offset(_)));
            if sketch_tool(
                ui,
                "Offset",
                "Create a parallel copy of a selected line, arc, path, or profile.",
                can_draw && !task.drawing.unfinished() && (offset_active || draft.can_offset()),
                Some(offset_active),
                false,
                |painter, center, color| {
                    icons::paint_sized(painter, center, Icon::Offset, color, CAD_ICON_SIZE)
                },
            )
            .clicked()
            {
                task.drawing_tool = None;
                task.drawing.cancel();
                task.reference_line = None;
                task.face_projection = None;
                task.profile_join = None;
                task.coincident = None;
                task.error = None;
                draft.cancel_dimension();
                task.curve_edit = (!offset_active).then(|| CurveEdit::Offset(draft.start_offset()));
                if !offset_active {
                    task.collapse_palette = false;
                    task.panel_priority = Side::Palette;
                }
            }
            if sketch_tool(
                ui,
                "Dimension",
                if precise_drawing {
                    "Open exact input beside the drawing point (Tab in the viewport)."
                } else if has_dimensions {
                    "Pick geometry to edit a dimension in the viewport (D)."
                } else {
                    "Draw geometry with an editable dimension."
                },
                precise_drawing || has_dimensions,
                Some(draft.selecting_dimension),
                false,
                |painter, center, color| {
                    Mark::Ruler.paint_sized(painter, center, color, CAD_ICON_SIZE)
                },
            )
            .clicked()
            {
                if precise_drawing {
                    if task.drawing_tool == Some(DrawingTool::Point) && !task.drawing.can_enter_precision() {
                        task.drawing.point_precision(ui.ctx());
                    } else {
                        task.drawing.request_precision();
                    }
                } else {
                    task.drawing_tool = None;
                    if activate_dimension(ui.ctx(), draft) {
                        task.collapse_palette = false;
                        task.panel_priority = Side::Palette;
                    }
                }
            }
            let line = draft.selected_contour().is_some();
            let endpoints = draft.has_open_paths() && draft.valid();
            let equal = draft.can_link_diameters();
            let line_pair = draft.can_link_lines();
            let remove_equal = draft.can_unlink_diameters();
            let constraints = sketch_tool(
                ui,
                "Constraints",
                "Relate Sketch lines, circles, and points.",
                can_edit_geometry && !draft.is_empty(),
                task.point_symmetry.as_ref().map(|_| true),
                true,
                |painter, center, color| {
                    icons::paint_sized(painter, center, Icon::Constraint, color, CAD_ICON_SIZE)
                },
            );
            widgets::submenu::popup(&constraints, |ui| {
                let current = draft
                    .selected_contour()
                    .and_then(|contour| contour.selected_axis());
                for (axis, label, icon, help) in [
                    (
                        Some(CadContourAxis::Horizontal),
                        "Horizontal",
                        Icon::Horizontal,
                        "Keep both endpoints at the same Y coordinate.",
                    ),
                    (
                        Some(CadContourAxis::Vertical),
                        "Vertical",
                        Icon::Vertical,
                        "Keep both endpoints at the same X coordinate.",
                    ),
                    (
                        None,
                        "Remove Axis Constraint",
                        Icon::Clear,
                        "Free this line without moving its endpoints.",
                    ),
                ] {
                    let enabled = line && axis != current;
                    if widgets::submenu::command(ui, icon, label, "", enabled, help)
                        && let Some(contour) = draft.selected_contour()
                    {
                        contour.apply_axis(axis);
                        draft.solve_line_constraints();
                        task.review.error = None;
                        ui.close();
                    }
                }
                ui.separator();
                for (relation, label, icon, help) in [
                    (
                        SketchLineRelation::Parallel,
                        "Parallel",
                        Icon::Parallel,
                        "Turn the second segment parallel to the first and keep its length.",
                    ),
                    (
                        SketchLineRelation::Perpendicular,
                        "Perpendicular",
                        Icon::Perpendicular,
                        "Turn the second segment 90° to the first and keep its length.",
                    ),
                ] {
                    if widgets::submenu::command(ui, icon, label, "", line_pair, help) {
                        draft.apply_line_relationship(relation);
                        task.error = None;
                        task.review.error = None;
                        ui.close();
                    }
                }
                if widgets::submenu::command(
                    ui,
                    Icon::Equal,
                    "Equal",
                    "",
                    equal || line_pair,
                    if line_pair {
                        "Match the second segment’s length to the first."
                    } else {
                        "Select two straight segments or two unlinked circles. The first size is used for both."
                    },
                ) {
                    if line_pair {
                        draft.apply_line_relationship(SketchLineRelation::Equal);
                    } else {
                        draft.link_diameters();
                    }
                    task.error = None;
                    task.review.error = None;
                    ui.close();
                }
                use crate::source::SketchSymmetryAxis;
                ui.separator();
                for (axis, label, help) in [
                    (None, "Symmetry", "Mirror two named Sketch points across a straight Sketch segment."),
                    (Some(SketchSymmetryAxis::X), "Symmetry across X", "Mirror two named Sketch points across the Sketch X axis."),
                    (Some(SketchSymmetryAxis::Y), "Symmetry across Y", "Mirror two named Sketch points across the Sketch Y axis."),
                ] {
                    if widgets::submenu::command(
                        ui,
                        Icon::Constraint,
                        label,
                        "",
                        draft.can_start_symmetry(axis.is_none()),
                        help,
                    ) {
                        draft.cancel_dimension();
                        task.drawing_tool = None;
                        task.drawing.cancel();
                        task.face_projection = None;
                        task.point_symmetry = Some(draft.start_symmetry(axis));
                        task.error = None;
                        task.review.error = None;
                        task.collapse_palette = false;
                        task.panel_priority = Side::Palette;
                        ui.close();
                    }
                }
                if widgets::submenu::command(
                    ui,
                    Icon::Clear,
                    "Remove Equal",
                    "",
                    remove_equal,
                    "Free the linked diameters and keep their current sizes.",
                ) {
                    draft.unlink_diameters();
                    task.review.error = None;
                    ui.close();
                }
                if widgets::submenu::command(
                    ui,
                    Icon::Coincident,
                    "Coincident",
                    "",
                    endpoints,
                    "Pick an open-path endpoint to move, then the endpoint to keep in place.",
                ) {
                    task.drawing_tool = None;
                    task.drawing.cancel();
                    task.coincident = Some(independent::Coincident::default());
                    task.error = None;
                    ui.close();
                }
            });
            if has_section_source {
                let reference = sketch_tool(
                    ui, "Reference", "Project or intersect geometry on this Sketch plane.",
                    can_draw && !task.drawing.unfinished(),
                    Some(task.face_projection.is_some()), true,
                    |painter, center, color| Mark::ProjectFace.paint_sized(painter, center, color, CAD_ICON_SIZE),
                );
                widgets::submenu::popup(&reference, |ui| {
                    for (projection, mark, capacity, help) in [
                        (
                            face_projection::Projection::default(),
                            Mark::ProjectFace,
                            draft.can_add(),
                            "Project the exact outline of a parallel face onto this Sketch.",
                        ),
                        (
                            face_projection::Projection::intersect(),
                            Mark::Intersect,
                            draft.section_capacity().iter().any(|capacity| *capacity != 0),
                            "Add geometry where a Solid, face, or edge meets the Sketch plane.",
                        ),
                    ] {
                        if widgets::submenu::command_with_glyph(
                            ui, projection.title(), "", capacity, help,
                            |painter, center, color| mark.paint_sized(painter, center, color, 16.),
                        ) {
                            task.drawing_tool = None;
                            task.drawing.cancel();
                            task.reference_line = None;
                            task.profile_join = None;
                            task.coincident = None;
                            task.curve_edit = None;
                            task.error = None;
                            task.face_projection = Some(projection);
                            task.collapse_palette = false;
                            task.panel_priority = Side::Palette;
                            draft.cancel_dimension();
                            ui.close();
                        }
                    }
                });
            }

        });
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PaletteTarget {
    Dimensions,
}

impl PaletteTarget {
    fn request(self, ctx: &egui::Context) {
        ctx.data_mut(|data| data.insert_temp(egui::Id::new("sketch-palette-target"), self));
    }

    fn take(self, ui: &egui::Ui) -> bool {
        let id = egui::Id::new("sketch-palette-target");
        ui.data_mut(|data| {
            let requested = data.get_temp::<Self>(id) == Some(self);
            if requested {
                data.remove::<Self>(id);
            }
            requested
        })
    }

    fn reveal(self, ui: &egui::Ui) {
        if self.take(ui) {
            ui.scroll_to_cursor(Some(egui::Align::Center));
        }
    }
}

pub(crate) fn finish(editor: &mut Editor) {
    let Some(mut task) = editor.construction.sketch.take() else {
        return;
    };
    if task.source_current(editor) && !task.busy() {
        let document = editor.document().expect("current Sketch source");
        let Some(component) = sketch_owner(&document) else {
            return;
        };
        if let Mode::Operation(operation) = &mut task.mode {
            if let Some(prepared) = operation.take_prepared(component) {
                match cad_edit::admit(editor, &task.owner, task.revision, prepared) {
                    Ok(()) => {
                        task.complete(editor);
                        return;
                    }
                    Err(error) => operation.failed_to_apply(component, error),
                }
            }
            editor.construction.sketch = Some(task);
            return;
        }
        if !task.sketch_ready() {
            editor.construction.sketch = Some(task);
            return;
        }
        let Mode::Sketch(draft) = &mut task.mode else {
            unreachable!()
        };
        let sketch = draft.id().clone();
        draft.recognize_regions(|profile| profile_is_in_use(component, &sketch, profile));
        let result = draft.authored(task.plane).map(|sketch| {
            if draft.unchanged(&sketch) {
                Vec::new()
            } else {
                vec![Edit::UpsertSketch(sketch)]
            }
        });
        task.error = None;
        match result {
            Ok(edits) if edits.is_empty() => {
                task.complete(editor);
                return;
            }
            Ok(edits) => {
                // An invalid source may omit Solid recipes that the repaired Sketch restores.
                if has_linked_solids(component, draft.id()) || !document.is_valid() {
                    task.review.start_for_definition(editor, &task.owner, edits);
                } else {
                    match editor.apply(&edits) {
                        Ok(()) => {
                            task.complete(editor);
                            return;
                        }
                        Err(error) => task.error = Some(error),
                    }
                }
            }
            Err(error) => task.error = Some(error),
        }
    }
    editor.construction.sketch = Some(task);
}

pub(crate) fn cancel(editor: &mut Editor) -> bool {
    let Some(task) = editor.construction.sketch.take() else {
        return false;
    };
    task.restore_view(editor);
    true
}

pub(crate) fn leave(editor: &mut Editor) {
    if let Some(task) = editor.construction.sketch.take() {
        task.return_to_design(editor);
    }
}

pub(crate) fn escape(editor: &mut Editor) {
    if let Some(task) = &mut editor.construction.sketch {
        if let Mode::Operation(operation) = &mut task.mode
            && (operation.keep_profile() || operation.keep_axis())
        {
            return;
        }
        if let Mode::Sketch(draft) = &mut task.mode
            && draft.cancel_dimension()
        {
            return;
        }
        if task.point_symmetry.take().is_some()
            || task.coincident.take().is_some()
            || task.profile_join.take().is_some()
        {
            return;
        }
        if task.curve_edit.take().is_some() {
            task.error = None;
            return;
        }
        if task.reference_line.take().is_some() {
            return;
        }
        if task.face_projection.take().is_some() {
            task.error = None;
            return;
        }
        if task.drawing.clear_precision() {
            return;
        }
        if task.drawing_tool.take().is_some() {
            task.drawing.cancel();
            return;
        }
        if let Mode::Sketch(draft) = &mut task.mode
            && draft.dismiss_selection()
        {
            return;
        }
    }
    leave(editor);
}

pub(crate) fn canvas(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    response: &egui::Response,
    input_allowed: bool,
    over_panel: bool,
) {
    if operation_active(editor) {
        operation_canvas(ui, editor, response, input_allowed, over_panel);
        return;
    }
    let input_allowed = input_allowed && !over_panel;
    let Some(mut task) = editor.construction.sketch.take() else {
        return;
    };
    if !task.plane_choice.ready() {
        plane_picker::canvas(ui, editor, response, input_allowed, &mut task);
    } else if let Some(plane) = task.frame() {
        let orbit = task.face_projection.is_some();
        if task.aligned_plane != Some(plane) {
            viewport_plane::align(&mut editor.view, plane);
            if task.aligned_plane.is_none() {
                task.frame_profile(
                    editor,
                    plane,
                    crate::workbench::design_overlay::sketch_frame_rect(editor),
                );
            }
            task.aligned_plane = Some(plane);
        } else if !orbit && let Some(plan) = task.section_plan_view.take() {
            editor.view = plan;
        }
        let pointer_free = input_allowed && !task.busy();
        let can_pan =
            pointer_free && !matches!(&task.mode, Mode::Sketch(draft) if draft.editing_dimension());
        if can_pan && response.hovered() && !response.dragged() {
            crate::workbench::scroll_sketch(ui, editor);
        }
        if orbit {
            let plan = (can_pan && response.dragged() && editor.view.orthographic)
                .then(|| editor.view.clone());
            crate::workbench::navigation::viewport_drag(ui, editor, response, can_pan);
            if !editor.view.orthographic
                && let Some(plan) = plan
            {
                task.section_plan_view = Some(plan);
            }
        } else if can_pan
            && (response.dragged_by(egui::PointerButton::Middle)
                || response.dragged_by(egui::PointerButton::Secondary))
        {
            editor.view.pan(
                ui.input(|input| input.pointer.delta()),
                editor.canvas.height(),
            );
        }
        ui.scope(|ui| {
            if !pointer_free {
                ui.disable();
            }
            task.draw(ui, editor, response, plane);
        });
    }
    editor.construction.sketch = Some(task);
}

fn operation_canvas(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    response: &egui::Response,
    input_allowed: bool,
    over_panel: bool,
) {
    let visible_preview = solid_preview(editor).is_some();
    let Some(task) = editor.construction.sketch.as_ref() else {
        return;
    };
    let Mode::Operation(_) = &task.mode else {
        return;
    };
    let document = editor.document();
    let Some(component) = document.as_deref().and_then(sketch_owner) else {
        return;
    };
    let panel = crate::workbench::design_overlay::task_rect(editor);
    let orientation =
        crate::ui::widgets::orientation::show_avoiding(ui, &mut editor.view, editor.canvas, panel);
    let pointer_free = input_allowed && !over_panel && !orientation.blocks_pointer;
    crate::workbench::navigate_preview(ui, editor, response, pointer_free);
    let task = editor.construction.sketch.as_ref().unwrap();
    let Mode::Operation(operation) = &task.mode else {
        return;
    };
    let extending = pointer_free
        && !operation.picking_profile()
        && !operation.picking_axis()
        && !operation.manipulator.active()
        && operation.can_add_profiles()
        && crate::ui::click_modifiers(ui.ctx(), response).shift
        && operation
            .bound_profile(component)
            .is_some_and(|(sketch, _)| sketch.profiles.len() > 1);
    if operation.picking_profile() || extending {
        let sketch = operation.key.as_ref().map(|key| &key.sketch);
        let hit = profile_selection::paint(
            editor,
            response,
            operation
                .profiles(component)
                .filter(|(candidate, _)| !extending || sketch.is_none_or(|id| &candidate.id == id))
                .map(|(sketch, profile)| (sketch, profile, operation.profile_frame(sketch))),
            operation.key.as_ref(),
            pointer_free && !task.busy(),
            extending,
            &ui.painter_at(editor.canvas),
        );
        if let profile_selection::Pick::Profile(key) = hit
            && let Some((sketch, _)) = linked::profile(component, &key)
            && let Some(Task {
                mode: Mode::Operation(operation),
                ..
            }) = &mut editor.construction.sketch
        {
            if extending && operation.key.is_some() {
                operation.toggle_additional(key);
            } else {
                operation.choose(key, sketch, component);
            }
            ui.ctx().request_repaint();
        }
    } else if operation.picking_axis() {
        if let Some(pick) = sweep_canvas::pick_axis_line(
            ui,
            editor,
            response,
            operation,
            component,
            pointer_free && !task.busy(),
        ) {
            let mut task = editor
                .construction
                .sketch
                .take()
                .expect("axis picker is active");
            let Mode::Operation(operation) = &mut task.mode else {
                unreachable!()
            };
            match pick {
                sweep_canvas::AxisPick::Sketch(line) => {
                    operation.choose_axis_line(crate::source::CadRevolutionReference::Sketch(line));
                }
                sweep_canvas::AxisPick::Solid(cursor) => operation.pick_solid_axis(editor, cursor),
            }
            editor.construction.sketch = Some(task);
            ui.ctx().request_repaint();
        }
    } else {
        let clear = crate::workbench::design_overlay::frame_rect(editor).shrink(8.);
        let Some(mut task) = editor.construction.sketch.take() else {
            return;
        };
        let editable = task.source_current(editor) && !task.busy();
        let Mode::Operation(operation) = &mut task.mode else {
            unreachable!()
        };
        let (accept, cancel) = sweep_canvas::show(
            ui,
            editor,
            operation,
            component,
            clear,
            visible_preview,
            sweep_canvas::Input {
                pointer: pointer_free && editable,
                keyboard: input_allowed && editable,
            },
        );
        let ready = operation.prepared(component).is_some();
        editor.construction.sketch = Some(task);
        if cancel {
            leave(editor);
        } else if accept && ready {
            ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
            finish(editor);
        }
    }
}

fn frame_operation_profiles(editor: &mut Editor, bound_only: bool) {
    let Some(document) = editor.document() else {
        return;
    };
    let Some(component) = sketch_owner(&document) else {
        return;
    };
    let Some(Task {
        mode: Mode::Operation(operation),
        ..
    }) = &editor.construction.sketch
    else {
        return;
    };
    let profiles = if bound_only {
        operation
            .bound_profile(component)
            .into_iter()
            .collect::<Vec<_>>()
    } else {
        operation.profiles(component).collect()
    };
    let mut points: Vec<_> = profiles
        .into_iter()
        .flat_map(|(sketch, profile)| {
            let frame = operation.profile_frame(sketch);
            outline(&profile.exterior)
                .into_iter()
                .map(move |point| (frame, point))
        })
        .collect();
    if operation.picking_axis()
        && let Some((sketch, _)) = operation.bound_profile(component)
    {
        let frame = operation.profile_frame(sketch);
        viewport_plane::align(&mut editor.view, frame);
        points.extend(component.sketches.iter().flat_map(|source| {
            let frame = operation.profile_frame(source);
            sketch
                .revolution_lines(source)
                .flat_map(move |(_, line)| line.map(|point| (frame, point)))
        }));
    }
    let Some(&(first, _)) = points.first() else {
        return;
    };
    if points.iter().all(|(frame, _)| *frame == first) {
        viewport_plane::align(&mut editor.view, first);
    }
    let mut world: Vec<_> = points
        .into_iter()
        .map(|(frame, [x, y])| {
            let point = DVec3::from_array(frame.position)
                + DQuat::from_array(frame.rotation) * DVec3::new(x, y, 0.);
            crate::camera::point(point.to_array())
        })
        .collect();
    if operation.picking_axis() {
        for body in crate::viewport::bodies(editor)
            .into_iter()
            .filter(|body| body.address.scope == editor.occurrence)
        {
            if let Some((low, high)) = crate::viewport::body_bounds(editor, &body) {
                world.extend(crate::viewport::body_corners(body.pose, low, high));
            }
        }
    }
    let canvas = editor.canvas;
    let mut available = crate::workbench::design_overlay::model_frame_rect(editor);
    let orientation = crate::ui::widgets::orientation::bounds(canvas);
    if available.intersects(orientation) {
        let inset = (available.right() - orientation.left() + 8.).min(available.width() / 3.);
        available.max.x -= inset;
    }
    crate::viewport::fit_model_points_in(editor, &world, available);
}

fn dimensions(ui: &mut egui::Ui, task: &mut Task, component: &Assembly) {
    if let Mode::Sketch(draft) = &mut task.mode {
        let sketch = draft.id().clone();
        draft.show(
            ui,
            !task.drawing.unfinished(),
            task.drawing_tool.is_none(),
            |profile| profile_is_in_use(component, &sketch, profile),
        );
        if ui.input(|input| !input.raw.events.is_empty()) {
            draft.refresh_derived_geometry();
        }
    }
    let plane = plane_name(task.plane);
    let settings = ui.id().with("sketch-settings");
    let show_settings =
        task.face_label.is_none() && matches!(&task.mode, Mode::Sketch(draft) if draft.is_empty());
    widgets::dialog::disclosure(
        ui,
        &format!("Sketch settings · {plane}"),
        settings,
        show_settings,
        |ui| {
            let original_plane = task.plane;
            choose_plane(ui, task);
            if let CadSketchPlane::Custom(pose) = &mut task.plane {
                custom_plane(ui, &mut task.plane_fields, pose);
            }
            if task.plane != original_plane {
                task.face_label = None;
                task.face_boundary.clear();
                task.face_outline = None;
                if let Mode::Sketch(draft) = &mut task.mode {
                    draft.face_reference = None;
                }
            }
            if let Mode::Sketch(draft) = &mut task.mode {
                draft.show_offset(ui);
            }
        },
    );
}

fn plane_name(plane: CadSketchPlane) -> &'static str {
    match plane {
        CadSketchPlane::Principal(CadPlane::Xy) => "XY",
        CadSketchPlane::Principal(CadPlane::Xz) => "XZ",
        CadSketchPlane::Principal(CadPlane::Yz) => "YZ",
        CadSketchPlane::Custom(_) => "Custom plane",
    }
}

pub(crate) fn remove_picked_geometry(editor: &mut Editor) {
    let document = editor.document();
    let Some(component) = document.as_deref().and_then(sketch_owner) else {
        return;
    };
    let Some(task) = &mut editor.construction.sketch else {
        return;
    };
    if task.busy()
        || !task.plane_choice.ready()
        || task.drawing_tool.is_some()
        || task.reference_line.is_some()
        || task.face_projection.is_some()
        || task.curve_edit.is_some()
        || task.profile_join.is_some()
        || task.coincident.is_some()
        || task.point_symmetry.is_some()
    {
        return;
    }
    if let Mode::Sketch(draft) = &mut task.mode {
        if draft.editing_dimension() {
            return;
        }
        let sketch = draft.id().clone();
        if draft.remove_picked(|profile| profile_is_in_use(component, &sketch, profile)) {
            task.error = None;
            task.review.error = None;
        }
    }
}

const CENTER_FIELDS: [(&str, &str); 2] = [("center-x", "Center X"), ("center-y", "Center Y")];

fn show_center(ui: &mut egui::Ui, fields: &mut Fields, center: &mut [f64; 2]) {
    show_point(ui, fields, center, CENTER_FIELDS);
}

fn set_dragged_center(fields: &mut Fields, center: &mut [f64; 2], position: [f64; 2]) {
    for ((coordinate, value), (field, _)) in center.iter_mut().zip(position).zip(CENTER_FIELDS) {
        if *coordinate != value {
            fields.discard_number(field);
            *coordinate = value;
        }
    }
}

fn show_point(
    ui: &mut egui::Ui,
    fields: &mut Fields,
    point: &mut [f64; 2],
    keys: [(&str, &str); 2],
) {
    let (_, factor) = crate::ui::quantity::preferred(ui.ctx(), "m", 1.);
    ui.columns(2, |columns| {
        for ((column, coordinate), (field, label)) in columns.iter_mut().zip(point).zip(keys) {
            *coordinate =
                fields.number_with_spec(column, field, label, *coordinate, ("m", 1.), |spec| {
                    sketch_length_spec(spec);
                    spec.round_coordinate = true;
                    spec.hard_range = Some(-1e3 / factor..=1e3 / factor);
                });
        }
    });
}

fn sketch_length_spec(spec: &mut widgets::numeric::Spec<'_>) {
    spec.precision = sketch_length_precision(spec.unit);
    if spec.unit != "mm" {
        spec.step = 0.001;
    }
    spec.trim_trailing_zeros = true;
}

fn sketch_length_precision(unit: &str) -> usize {
    match unit {
        "mm" => 3,
        "cm" => 4,
        _ => 6,
    }
}

fn sketch_size(ui: &mut egui::Ui, fields: &mut Fields, key: &str, label: &str, length: f64) -> f64 {
    let (_, factor) = crate::ui::quantity::preferred(ui.ctx(), "m", 1.);
    fields.number_with_spec(ui, key, label, length, ("m", 1.), |spec| {
        sketch_length_spec(spec);
        spec.hard_range = Some(1e-6 / factor..=1e3 / factor);
    })
}

fn choose_plane(ui: &mut egui::Ui, task: &mut Task) {
    let plane_name = |plane| match plane {
        Some(CadPlane::Xy) => "XY",
        Some(CadPlane::Xz) => "XZ",
        Some(CadPlane::Yz) => "YZ",
        None => "Custom plane",
    };
    let original = match task.plane {
        CadSketchPlane::Principal(plane) => Some(plane),
        CadSketchPlane::Custom(_) => None,
    };
    let mut plane = original;
    let selected = plane_name(original);
    widgets::form::stacked_choice(ui, "sketch-plane", "Sketch plane", selected, |ui| {
        for choice in [
            Some(CadPlane::Xy),
            Some(CadPlane::Xz),
            Some(CadPlane::Yz),
            None,
        ] {
            widgets::form::menu_choice(ui, &mut plane, choice, plane_name(choice));
        }
    });
    if plane != original {
        task.plane = match (plane, task.plane) {
            (Some(plane), CadSketchPlane::Custom(pose)) => {
                task.custom_pose = Some(pose);
                CadSketchPlane::Principal(plane)
            }
            (Some(plane), _) => CadSketchPlane::Principal(plane),
            (None, previous) => {
                CadSketchPlane::Custom(task.custom_pose.take().unwrap_or_else(|| previous.frame()))
            }
        };
    }
}

pub(super) fn offset_plane(plane: CadSketchPlane, offset: f64) -> Pose {
    let mut plane = plane.frame();
    plane.position = (DVec3::from_array(plane.position)
        + DQuat::from_array(plane.rotation) * DVec3::Z * offset)
        .to_array();
    plane
}

fn custom_plane(ui: &mut egui::Ui, fields: &mut Fields, pose: &mut Pose) {
    fields.valid = true;
    pose.position = fields.vector_with_spec(
        ui,
        "plane-origin",
        "Component-local origin",
        pose.position,
        ("m", 1.),
        |spec| {
            sketch_length_spec(spec);
            spec.round_coordinate = true;
        },
    );
    let (x, y, z) = DQuat::from_array(pose.rotation).to_euler(EulerRot::XYZ);
    let previous = [x, y, z];
    let [x, y, z] = fields.vector(
        ui,
        "plane-rotation",
        "Rotation XYZ",
        previous,
        ("rad", 1.),
        false,
    );
    if fields.valid && [x, y, z] != previous {
        pose.rotation = DQuat::from_euler(EulerRot::XYZ, x, y, z).to_array();
    }
    if fields.valid && !valid_origin(pose.position) {
        ui.colored_label(
            theme::ERROR.color(),
            "Keep each origin coordinate between −1,000 m and 1,000 m.",
        );
    }
}

fn valid_origin(position: [f64; 3]) -> bool {
    position
        .into_iter()
        .all(|value| (-1e3..=1e3).contains(&value))
}

fn valid_dimension(value: f64) -> bool {
    (1e-6..=1e3).contains(&value)
}

impl Task {
    fn new(
        editor: &Editor,
        owner: PathBuf,
        source: &SourceDocument,
        name: String,
        mode: Mode,
    ) -> Self {
        Self {
            owner,
            scope: editor.occurrence.clone(),
            revision: source.digest(),
            name,
            previous_view: editor.view.clone(),
            aligned_plane: None,
            mode,
            plane: CadSketchPlane::Principal(CadPlane::Xy),
            custom_pose: None,
            plane_fields: Fields::default(),
            drawing: Drawing::default(),
            drawing_tool: None,
            sweep_after_finish: None,
            curve_edit: None,
            profile_join: None,
            coincident: None,
            point_symmetry: None,
            collapse_browser: None,
            collapse_palette: false,
            slice: false,
            panel_priority: Side::Palette,
            reference_line: None,
            plane_choice: plane_picker::State::Ready,
            face_label: None,
            face_boundary: Vec::new(),
            face_outline: None,
            face_projection: None,
            section_plan_view: None,
            history: history::History::default(),
            review: cad_edit::Review::default(),
            error: None,
        }
    }

    fn same_occurrence(&self, editor: &Editor) -> bool {
        editor.active.as_ref() == Some(&self.owner) && editor.occurrence == self.scope
    }

    fn source_current(&self, editor: &Editor) -> bool {
        self.same_occurrence(editor)
            && editor.editable()
            && editor
                .document()
                .is_some_and(|document| document.digest() == self.revision)
    }

    fn restore_view(&self, editor: &mut Editor) {
        if self.same_occurrence(editor) {
            editor.view = self.previous_view.clone();
            editor.preferences.configure_view(&mut editor.view);
        }
        editor.revision = editor.revision.wrapping_add(1);
    }

    fn complete(&self, editor: &mut Editor) {
        match &self.mode {
            Mode::Sketch(draft) => {
                self.restore_view(editor);
                editor.select(draft.id().clone());
                if let Some(kind) = self.sweep_after_finish {
                    begin_new_sweep(editor, kind);
                    return;
                }
                let linked = editor.document().is_some_and(|document| {
                    sketch_owner(&document)
                        .is_some_and(|component| has_linked_solids(component, draft.id()))
                });
                if !draft.is_empty()
                    && !linked
                    && let Some(plane) = self.frame()
                {
                    self.frame_profile(editor, plane, editor.canvas);
                }
            }
            Mode::Operation(operation) => {
                if let Some(id) = operation.solid() {
                    if matches!(operation.target, linked::Target::Create { .. }) {
                        editor.select(id.clone());
                    } else {
                        self.reopen_solid(editor, operation, id);
                    }
                }
            }
        }
    }

    fn return_to_design(&self, editor: &mut Editor) {
        self.restore_view(editor);
        if let Mode::Operation(operation) = &self.mode
            && let linked::Target::Edit { solid: id, .. } = &operation.target
        {
            self.reopen_solid(editor, operation, id);
        }
    }

    fn reopen_solid(&self, editor: &mut Editor, operation: &linked::Task, id: &ObjectId) {
        if self.same_occurrence(editor)
            && let Some(document) = editor.document()
            && let Some(component) = sketch_owner(&document)
            && let Some(solid) = component.solids.iter().find(|solid| &solid.id == id)
        {
            editor.select(id.clone());
            if let linked::Target::Edit {
                feature,
                return_to_history: true,
                ..
            } = &operation.target
            {
                super::open_feature_history(editor, solid.clone(), Some(feature));
            } else {
                super::open_solid(editor, solid.clone());
            }
        }
    }

    fn busy(&self) -> bool {
        self.plane_choice.checking() || self.review.busy()
    }

    fn sketch_issue(&self) -> Option<SketchIssue<'_>> {
        let Mode::Sketch(draft) = &self.mode else {
            return None;
        };
        if !self.plane_choice.ready() {
            return None;
        }
        if let Some(reason) = draft.constraint_problem() {
            return Some(SketchIssue::Constraint(reason));
        }
        if let Some(reason) = self.drawing.problem() {
            return Some(SketchIssue::Geometry(reason.into()));
        }
        if !self.valid_plane() {
            return Some(SketchIssue::Geometry(
                "Correct the custom plane in Sketch settings.".into(),
            ));
        }
        draft
            .geometry_problem()
            .map(|reason| SketchIssue::Geometry(reason.into()))
    }

    fn show_sketch_status(&self, ui: &mut egui::Ui) {
        let Mode::Sketch(draft) = &self.mode else {
            return;
        };
        if !self.plane_choice.ready() {
            return;
        }
        if let Some(issue) = self.sketch_issue() {
            widgets::dialog::notice(
                ui,
                widgets::dialog::Tone::Error,
                issue.title(),
                issue.detail(),
            );
        } else {
            let [profiles, open_paths, guides] = draft.counts();
            let paths = open_paths + usize::from(self.drawing.has_open_geometry());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 12.;
                if profiles > 0 {
                    ui.label(format!("Closed Profiles · {profiles}"));
                }
                if paths > 0 {
                    ui.label(format!("Open Geometry · {paths}"));
                }
                let points = draft.point_count();
                if points > 0 {
                    ui.label(format!("Points · {points}"));
                }
                if profiles == 0 && paths == 0 && points == 0 {
                    let label = if self.drawing.unfinished() {
                        "Drawing in progress".into()
                    } else if guides > 0 {
                        format!("Construction Geometry · {guides}")
                    } else {
                        "Empty Sketch".into()
                    };
                    ui.weak(label);
                }
            });
        }
        ui.separator();
    }

    fn sketch_ready(&self) -> bool {
        self.coincident.is_none()
            && self.point_symmetry.is_none()
            && self.sketch_valid()
            && matches!(&self.mode, Mode::Sketch(draft) if !draft.editing_dimension())
    }

    fn sketch_valid(&self) -> bool {
        matches!(&self.mode, Mode::Sketch(draft) if draft.valid())
            && self.plane_choice.ready()
            && !self.drawing.unfinished()
            && self.face_projection.is_none()
            && !self
                .reference_line
                .as_ref()
                .is_some_and(reference_line::Capture::started)
            && self.valid_plane()
    }

    fn frame(&self) -> Option<Pose> {
        match &self.mode {
            Mode::Sketch(draft) if self.plane_choice.ready() => {
                Some(offset_plane(self.plane, draft.offset))
            }
            _ => None,
        }
    }

    fn can_finish_open(&self) -> bool {
        matches!(&self.mode, Mode::Sketch(draft) if draft.can_add_path())
            && !self.busy()
            && self.drawing.can_finish_open()
    }

    fn finish_open(&mut self, component: Option<&Assembly>) {
        if let Some(output) = self.drawing.finish_open() {
            self.accept_drawing(output, component);
        }
    }

    fn accept_drawing(&mut self, output: DrawingOutput, component: Option<&Assembly>) {
        if let Mode::Sketch(draft) = &mut self.mode {
            let repeat = match &output {
                DrawingOutput::ConstructionLine { .. } => Some(DrawingTool::ConstructionLine),
                DrawingOutput::Point(..) => Some(DrawingTool::Point),
                DrawingOutput::TangentArc { .. } => Some(DrawingTool::TangentArc),
                _ => None,
            };
            let sketch = draft.id().clone();
            self.error = draft
                .accept_geometry(output, |profile| {
                    component
                        .is_some_and(|component| profile_is_in_use(component, &sketch, profile))
                })
                .err();
            self.review.error = None;
            self.drawing_tool = repeat.filter(|tool| tool.available(draft));
        }
    }

    fn panels(&self, editor: &Editor) -> Panels {
        Panels {
            browser: !self.collapse_browser.unwrap_or_else(|| {
                editor.preferences.structure_collapsed
                    || crate::workbench::work_area_maximized(editor)
            }),
            palette: !self.collapse_palette,
        }
        .arrange(editor.canvas, self.panel_priority)
    }

    fn frame_profile(&self, editor: &mut Editor, plane: Pose, fit: egui::Rect) {
        let Mode::Sketch(draft) = &self.mode else {
            return;
        };
        let include_guides = !modeling_context::visible(editor);
        let mut points = draft.points(include_guides).peekable();
        if points.peek().is_some() {
            frame_points(editor, plane, points, fit.size());
        } else if !self.face_boundary.is_empty() {
            frame_points(
                editor,
                plane,
                self.face_boundary.iter().flatten().copied(),
                fit.size(),
            );
        } else if !crate::viewport::bodies(editor).is_empty() {
            crate::viewport::fit_all_in(editor, fit);
            return;
        } else {
            editor.view.pivot = plane.position;
            if !modeling_context::visible(editor)
                && modeling_context::temporary_info(editor).next().is_none()
            {
                editor.view.distance = 0.16 / crate::camera::VERTICAL_FACTOR;
            }
        }
        let shift = fit.center() - editor.canvas.center();
        let scale = f64::from(
            editor.view.distance * crate::camera::VERTICAL_FACTOR / editor.canvas.height().max(1.),
        );
        let delta = DVec3::new(f64::from(-shift.x), f64::from(shift.y), 0.) * scale;
        editor.view.pivot = (DVec3::from_array(editor.view.pivot)
            + DQuat::from_array(plane.rotation) * delta)
            .to_array();
    }

    fn draw(&mut self, ui: &mut egui::Ui, editor: &Editor, response: &egui::Response, plane: Pose) {
        if !editor.view.orthographic
            && Self::project_geometry(
                &mut self.face_projection,
                &mut self.error,
                ui,
                editor,
                response,
                plane,
            )
        {
            return;
        }
        let clear = crate::workbench::design_overlay::sketch_frame_rect(editor);
        let Some(mut view) = profile_fields::Outline::viewport(ui, response, editor, plane) else {
            return;
        };
        let display = editor.preferences.sketch_display;
        let grid = view.grid_spacing().filter(|_| display.grid);
        view.sketch_guides(grid);
        view.sketch_status(plane_name(self.plane), grid, display.snap);
        match &mut self.mode {
            Mode::Sketch(draft) => {
                if draft.is_empty() && self.face_projection.is_none() {
                    let stroke = egui::Stroke::new(1.25, theme::SECONDARY.color());
                    for wire in &self.face_boundary {
                        let points = wire.iter().map(|&point| view.project(point)).collect();
                        view.painter.add(egui::Shape::line(points, stroke));
                    }
                }
                if let Some(symmetry) = &mut self.point_symmetry {
                    draft.canvas(
                        ui,
                        &mut view,
                        true,
                        None,
                        crate::state::SketchDisplay {
                            points: true,
                            ..display
                        },
                        clear,
                    );
                    symmetry.canvas(draft, ui, &view);
                    return;
                }
                if let Some(coincident) = &mut self.coincident {
                    draft.canvas(ui, &mut view, true, None, display, clear);
                    let document = editor.document();
                    let component = document.as_deref().and_then(sketch_owner);
                    let sketch = draft.id().clone();
                    if coincident.canvas(draft, ui, &view, |profile| {
                        component.is_some_and(|c| profile_is_in_use(c, &sketch, profile))
                    }) {
                        self.coincident = None;
                        self.review.error = None;
                        ui.ctx().request_repaint();
                    }
                    return;
                }
                if let Some(join) = &mut self.profile_join {
                    if ui.is_enabled()
                        && response.clicked_by(egui::PointerButton::Primary)
                        && !crate::ui::click_modifiers(ui.ctx(), response).alt
                        && let Some(pointer) = response.interact_pointer_pos()
                    {
                        draft.pick_path(&view, pointer, join);
                        ui.ctx().request_repaint();
                    }
                    draft.canvas(ui, &mut view, true, Some(join), display, clear);
                    return;
                }
                draft.canvas(
                    ui,
                    &mut view,
                    self.drawing_tool.is_some()
                        || self.reference_line.is_some()
                        || self.face_projection.is_some()
                        || self.curve_edit.is_some(),
                    None,
                    display,
                    clear,
                );
                if Self::project_geometry(
                    &mut self.face_projection,
                    &mut self.error,
                    ui,
                    editor,
                    response,
                    plane,
                ) {
                    return;
                }
                if let Some(CurveEdit::Offset(offset)) = &mut self.curve_edit {
                    let pointer = response.hover_pos().filter(|_| ui.is_enabled());
                    let clicked = response.clicked_by(egui::PointerButton::Primary)
                        && !crate::ui::click_modifiers(ui.ctx(), response).alt;
                    offset.canvas(&view, pointer, clicked);
                    return;
                }
                if let Some(CurveEdit::Intersection(curve_edit)) = &mut self.curve_edit {
                    if ui.is_enabled()
                        && let Some(pointer) = response.hover_pos()
                        && let Some(point) = viewport_plane::unproject(editor, plane, pointer)
                    {
                        let clicked = response.clicked_by(egui::PointerButton::Primary)
                            && !crate::ui::click_modifiers(ui.ctx(), response).alt;
                        if let Some(edit) = curve_edit.canvas(&view, pointer, point, clicked) {
                            let tool = curve_edit.tool;
                            draft.apply_trim(edit);
                            self.review.error = None;
                            let document = editor.document();
                            let component = document.as_deref().and_then(sketch_owner);
                            let sketch = draft.id().clone();
                            draft.recognize_regions(|profile| {
                                component.is_some_and(|c| profile_is_in_use(c, &sketch, profile))
                            });
                            self.curve_edit = Some(start_curve_edit(draft, component, tool));
                            ui.ctx().request_repaint();
                        }
                    } else {
                        curve_edit.message = None;
                    }
                    return;
                }
                if let Some(capture) = &mut self.reference_line {
                    capture.paint(ui, editor, plane);
                    if ui.is_enabled()
                        && response.clicked_by(egui::PointerButton::Primary)
                        && !crate::ui::click_modifiers(ui.ctx(), response).alt
                        && let Some(pointer) = response.interact_pointer_pos()
                    {
                        capture.pick(editor, pointer);
                    }
                    return;
                }
                if let Some(tool) = self.drawing_tool
                    && let Some(output) =
                        self.drawing
                            .canvas(ui, &view, (editor, plane, clear), tool, draft)
                {
                    let document = editor.document();
                    self.accept_drawing(output, document.as_deref().and_then(sketch_owner));
                }
            }
            Mode::Operation(_) => {}
        }
    }

    fn project_geometry(
        projection: &mut Option<face_projection::Projection>,
        error: &mut Option<String>,
        ui: &mut egui::Ui,
        editor: &Editor,
        response: &egui::Response,
        plane: Pose,
    ) -> bool {
        let Some(projection) = projection else {
            return false;
        };
        if let Some(preview) = projection.preview().filter(|_| projection.ready(editor)) {
            preview.paint(
                &ui.painter_at(editor.canvas),
                editor,
                plane,
                egui::Stroke::new(2., projection.preview_color()),
            );
        } else if let Err(problem) = projection.canvas(ui, editor, response, plane) {
            *error = Some(problem);
        }
        true
    }

    fn valid_plane(&self) -> bool {
        self.plane_fields.all_valid()
            && match self.plane {
                CadSketchPlane::Custom(pose) => {
                    valid_origin(pose.position) && DQuat::from_array(pose.rotation).is_normalized()
                }
                CadSketchPlane::Principal(_) => true,
            }
    }
}

fn frame_points(
    editor: &mut Editor,
    plane: Pose,
    points: impl Iterator<Item = [f64; 2]>,
    available: egui::Vec2,
) {
    let mut points = points.map(bevy::math::DVec2::from_array);
    let Some(first) = points.next() else {
        return;
    };
    let (low, high) = points.fold((first, first), |(low, high), point| {
        (low.min(point), high.max(point))
    });
    let center = low.midpoint(high);
    editor.view.pivot = (DVec3::from_array(plane.position)
        + DQuat::from_array(plane.rotation) * center.extend(0.))
    .to_array();
    let extent = high - low;
    let width = f64::from(available.x.max(1.));
    let height = f64::from(available.y.max(1.));
    let height =
        (extent.x / width).max(extent.y / height) * f64::from(editor.canvas.height().max(1.)) * 1.5;
    editor.view.distance = (height as f32 / crate::camera::VERTICAL_FACTOR)
        .clamp(crate::camera::MIN_DISTANCE, 100_000.);
}

fn start_curve_edit(
    draft: &independent::Draft,
    component: Option<&Assembly>,
    tool: trim::Tool,
) -> CurveEdit {
    let mut session = draft.start_trim(|profile| {
        component.is_some_and(|component| profile_is_in_use(component, draft.id(), profile))
    });
    session.tool = tool;
    CurveEdit::Intersection(session)
}

fn profile_is_in_use(component: &Assembly, sketch: &ObjectId, profile: &ObjectId) -> bool {
    component.solids.iter().any(|solid| {
        matches!(&solid.geometry, Geometry::Cad(cad) if cad.sweeps().any(|sweep|
            sweep.binding.sketch == *sketch && sweep.binding.profile == *profile))
    })
}

pub(super) fn outline(profile: &CadProfile) -> Vec<[f64; 2]> {
    let center = cutouts::shape_center(profile)
        .map_or([0.; 2], |point| point.each_ref().map(CadLength::metres));
    cutouts::outline(&Profile::from_cad(profile), center)
}

fn literal_length(metres: f64) -> Result<CadLength, String> {
    CadLength::literal_metres(metres).ok_or_else(|| "Invalid sketch dimension".into())
}

fn edited_length(metres: f64, original: &CadLength) -> Result<CadLength, String> {
    if metres == original.metres() {
        Ok(original.clone())
    } else {
        literal_length(metres)
    }
}

#[cfg(test)]
mod qualification {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn sketch_status_distinguishes_geometry_from_conflicting_constraints() {
        use crate::ui_qualification::{context, focus_text_input, frame};

        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("component.xml");
        std::fs::write(&source, r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
  <sketch id="layout" plane="xy">
    <profile id="plate"><rectangle width="120 mm" height="60 mm"/>
      <cutout><circle x="-28 mm" diameter="16 mm"/></cutout>
      <cutout><circle x="28 mm" diameter="16 mm"/></cutout>
    </profile>
    <open_path id="datum" x="-34 mm" y="-46 mm"><path_segment end_x="34 mm" end_y="-46 mm"/></open_path>
    <equal_diameters first="plate" first_cutout="1" second="plate" second_cutout="2"/>
  </sketch>
</component>"#).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        let digest = editor.document().unwrap().digest();
        begin_existing(&mut editor, &ObjectId::new("layout").unwrap());
        let ctx = context();
        let labels = frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("Closed Profiles · 1"), "{labels:?}");
        assert!(labels.contains_key("Open Geometry · 1"), "{labels:?}");

        let plane = CadSketchPlane::Principal(CadPlane::Xy);
        let pos = viewport_plane::project(&editor, plane.frame(), [0., 0.015]).unwrap();
        frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(
                &ctx,
                &mut editor,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        focus_text_input(&ctx, &mut editor, "120");
        let edit_width = |editor: &mut Editor, width: &str| {
            frame(
                &ctx,
                editor,
                vec![
                    egui::Event::Key {
                        key: egui::Key::A,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::COMMAND,
                    },
                    egui::Event::Paste(width.into()),
                ],
            );
            frame(&ctx, editor, vec![])
        };
        let labels = edit_width(&mut editor, "-5 mm");
        assert!(labels.contains_key("Invalid Geometry"), "{labels:?}");
        assert_eq!(draft_status(&editor), Some("Sketch · Invalid Geometry"));
        assert!(!editor.construction.sketch.as_ref().unwrap().sketch_ready());

        let labels = edit_width(&mut editor, "60 mm");
        assert!(labels.contains_key("Conflicting Constraints"), "{labels:?}");
        assert!(
            labels
                .keys()
                .any(|label| label.contains("Resize the profile")),
            "{labels:?}"
        );
        assert_eq!(
            draft_status(&editor),
            Some("Sketch · Conflicting Constraints")
        );
        assert!(!editor.construction.sketch.as_ref().unwrap().sketch_ready());

        let labels = edit_width(&mut editor, "120 mm");
        assert!(labels.contains_key("Closed Profiles · 1"), "{labels:?}");
        assert!(labels.contains_key("Open Geometry · 1"), "{labels:?}");
        assert_eq!(draft_status(&editor), None);
        assert!(editor.construction.sketch.as_ref().unwrap().sketch_ready());
        assert_eq!(editor.document().unwrap().digest(), digest);
    }

    #[test]
    fn sketch_point_drags_keep_constraints_and_leave_rejected_geometry_untouched() {
        use crate::ui_qualification::{context, frame};

        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("component.xml");
        std::fs::write(&source, r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
  <cad_parameter name="tip_height" value="60 mm"/>
  <sketch id="outline" plane="xy">
    <profile id="rim"><contour>
      <line x="-55 mm" y="-35 mm" axis="horizontal"/>
      <line x="55 mm"/>
      <arc x="55 mm" y="35 mm" through_x="0 mm" through_y="tip_height"/>
      <line x="-55 mm" y="35 mm"/>
    </contour></profile>
    <construction_line id="guide" x="-35 mm" y="-50 mm" end_x="35 mm" end_y="-50 mm"/>
    <line_constraint kind="parallel" reference="rim" reference_edge="1" driven="guide" driven_edge="1"/>
  </sketch>
</component>"#).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        let digest = editor.document().unwrap().digest();
        begin_existing(&mut editor, &ObjectId::new("outline").unwrap());
        let ctx = context();
        frame(&ctx, &mut editor, vec![]);
        frame(&ctx, &mut editor, vec![]);
        let plane = CadSketchPlane::Principal(CadPlane::Xy);
        let draft = |editor: &Editor| {
            let Mode::Sketch(draft) = &editor.construction.sketch.as_ref().unwrap().mode else {
                panic!("expected a Sketch draft");
            };
            draft.authored(plane).unwrap()
        };
        let drag = |editor: &mut Editor, from, to| {
            let from = viewport_plane::project(editor, plane.frame(), from).unwrap();
            let to = viewport_plane::project(editor, plane.frame(), to).unwrap();
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(&ctx, editor, vec![egui::Event::PointerMoved(from)]);
            frame(&ctx, editor, vec![button(from, true)]);
            frame(&ctx, editor, vec![egui::Event::PointerMoved(to)]);
            frame(&ctx, editor, vec![button(to, false)]);
            frame(&ctx, editor, vec![])
        };

        let original = draft(&editor);
        let labels = drag(&mut editor, [0., 0.06], [0., 0.049]);
        assert!(
            labels
                .keys()
                .any(|label| label.starts_with("Y follows an expression")),
            "{labels:?}"
        );
        assert!(labels.contains_key("tip_height"), "{labels:?}");
        assert!(labels.contains_key("Parameters"), "{labels:?}");
        assert!(
            labels.contains_key("60 mm") || labels.contains_key("0.06 m"),
            "{labels:?}"
        );
        assert_eq!(draft(&editor), original);

        let start = viewport_plane::project(&editor, plane.frame(), [0., 0.06]).unwrap();
        let end = viewport_plane::project(&editor, plane.frame(), [0.012, 0.05]).unwrap();
        frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(start)]);
        let labels = frame(
            &ctx,
            &mut editor,
            vec![
                egui::Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerMoved(end),
                egui::Event::PointerButton {
                    pos: end,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert!(
            labels
                .keys()
                .any(|label| label.starts_with("Y follows an expression")),
            "{labels:?}"
        );
        let after_arc = draft(&editor);
        let CadProfile::Contour(contour) = &after_arc.profiles[0].exterior else {
            panic!("expected a contour")
        };
        let [x, y] = contour.segments()[2].through.as_ref().unwrap();
        assert!(x.metres() > 0.01);
        assert!(!y.is_literal());
        assert_eq!(y.metres(), 0.06);

        drag(&mut editor, [0.055, -0.035], [0.065, -0.04]);
        let moved = draft(&editor);
        let CadProfile::Contour(contour) = &moved.profiles[0].exterior else {
            panic!("expected a contour")
        };
        let points = contour
            .evaluated_segments()
            .map(|(start, _)| start)
            .collect::<Vec<_>>();
        assert!(points[1][0] > 0.06 && points[1][1] < -0.036, "{points:?}");
        assert_eq!(points[0][1], points[1][1]);
        assert_eq!(moved.line_constraints, original.line_constraints);
        assert_eq!(moved.construction_lines, original.construction_lines);

        let labels = drag(&mut editor, points[1], points[0]);
        assert!(
            labels
                .keys()
                .any(|label| label.starts_with("Move blocked.")),
            "{labels:?}"
        );
        assert_eq!(draft(&editor), moved);
        let labels = drag(&mut editor, [0.035, -0.05], [0.037, -0.065]);
        assert!(
            labels
                .keys()
                .any(|label| label.contains("follows a line relationship")),
            "{labels:?}"
        );
        assert_eq!(draft(&editor), moved);
        assert_eq!(editor.document().unwrap().digest(), digest);
    }

    #[test]
    fn finishing_a_profile_with_extrude_uses_the_same_sweep_and_preserves_a_cancelled_source() {
        use crate::ui_qualification::{click, context, frame};

        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um">
  <sketch id="layout" plane="xy">
    <profile id="outline"><rectangle width="60 mm" height="40 mm"/></profile>
  </sketch>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        let original = editor.document().unwrap().digest();
        let id = ObjectId::new("layout").unwrap();
        let ctx = context();

        for shortcut in [false, true] {
            begin_existing(&mut editor, &id);
            frame(&ctx, &mut editor, Vec::new());
            if shortcut {
                frame(
                    &ctx,
                    &mut editor,
                    vec![egui::Event::Key {
                        key: egui::Key::E,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            } else {
                click(&ctx, &mut editor, "Extrude");
            }
            assert!(operation_active(&editor));
            assert!(!picking_operation_profile(&editor));
            click(&ctx, &mut editor, "Cancel");
            assert!(!active(&editor));
            assert_eq!(editor.document().unwrap().digest(), original);
        }
    }

    #[test]
    fn shape_variants_draw_the_previewed_geometry_and_cancel_as_one_sketch() {
        use crate::ui_qualification::{click, context, frame};

        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Shape variants"/>"#,
        ).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        let original = editor.document().unwrap().digest();
        let ctx = context();
        let cases: [(&str, &str, &[[f64; 2]]); 6] = [
            ("Rectangle", "Center", &[[0., 0.], [0.03, 0.02]]),
            (
                "Rectangle",
                "Three-point",
                &[[-0.03, -0.02], [0.02, -0.01], [0.02, 0.02]],
            ),
            ("Circle", "Two-point", &[[-0.02, 0.], [0.02, 0.]]),
            (
                "Circle",
                "Three-point",
                &[[-0.02, 0.], [0., 0.02], [0.02, 0.]],
            ),
            ("Line", "Midpoint", &[[0., 0.], [0.02, 0.]]),
            ("Arc", "Center point", &[[0., 0.], [0.02, 0.], [0., 0.025]]),
        ];
        for (command, variant, points) in cases {
            click(&ctx, &mut editor, "Sketch");
            click(&ctx, &mut editor, "XY");
            click(&ctx, &mut editor, command);
            click(&ctx, &mut editor, variant);
            editor.preferences.sketch_display.snap = false;
            let plane = editor
                .construction
                .sketch
                .as_ref()
                .and_then(Task::frame)
                .unwrap();
            for point in points {
                let pos = viewport_plane::project(&editor, plane, *point).unwrap();
                for pressed in [true, false] {
                    frame(
                        &ctx,
                        &mut editor,
                        vec![
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                    );
                }
            }
            let task = editor.construction.sketch.as_ref().unwrap();
            let Mode::Sketch(draft) = &task.mode else {
                panic!("expected Sketch");
            };
            let authored = draft.authored(task.plane).unwrap();
            match (
                authored.profiles.as_slice(),
                authored.open_paths.as_slice(),
                command,
            ) {
                ([profile], [], "Rectangle") if variant == "Center" => {
                    let CadProfile::Rectangle { size, .. } = &profile.exterior else {
                        panic!("expected a centered rectangle");
                    };
                    assert!((size[0].metres() - 0.06).abs() < 1e-6);
                    assert!((size[1].metres() - 0.04).abs() < 1e-6);
                }
                ([profile], [], "Rectangle") => {
                    let CadProfile::Polygon(vertices) = &profile.exterior else {
                        panic!("expected a rotated rectangle");
                    };
                    assert_eq!(vertices.len(), 4);
                }
                ([profile], [], "Circle") => {
                    let CadProfile::Circle { diameter, .. } = &profile.exterior else {
                        panic!("expected a circle");
                    };
                    assert!((diameter.metres() - 0.04).abs() < 1e-6);
                }
                ([], [path], "Line") => {
                    assert_eq!(path.segments.len(), 1);
                    assert!(path.segments[0].through.is_none());
                    assert!((path.start[0].metres() + 0.02).abs() < 1e-6);
                    assert!((path.segments[0].end[0].metres() - 0.02).abs() < 1e-6);
                }
                ([], [path], "Arc") => {
                    assert_eq!(path.segments.len(), 1);
                    let through = path.segments[0].through.as_ref().unwrap();
                    assert!((through[0].metres().hypot(through[1].metres()) - 0.02).abs() < 1e-6);
                    assert!((path.segments[0].end[1].metres() - 0.02).abs() < 1e-6);
                }
                _ => panic!("unexpected {command} {variant}: {:?}", task.error),
            }
            click(&ctx, &mut editor, "Cancel Sketch");
            assert_eq!(editor.document().unwrap().digest(), original);
        }
    }

    #[test]
    fn midpoint_snapping_uses_the_point_click_modifier() {
        use crate::ui_qualification::{click, context, frame_size};

        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Midpoint review">
  <sketch id="layout" plane="xy">
    <construction_line id="guide" x="-30 mm" y="12 mm" end_x="30 mm" end_y="12 mm"/>
  </sketch>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        begin_existing(&mut editor, &ObjectId::new("layout").unwrap());
        let ctx = context();
        click(&ctx, &mut editor, "More tools");
        click(&ctx, &mut editor, "Point");
        let size = egui::vec2(1280., 720.);
        frame_size(&ctx, &mut editor, vec![], size);
        let plane = editor
            .construction
            .sketch
            .as_ref()
            .and_then(Task::frame)
            .unwrap();
        let midpoint = viewport_plane::project(&editor, plane, [0., 0.012]).unwrap();
        for (pos, modifiers) in [
            (midpoint + egui::vec2(3., 2.), egui::Modifiers::ALT),
            (midpoint, egui::Modifiers::NONE),
        ] {
            for pressed in [true, false] {
                frame_size(
                    &ctx,
                    &mut editor,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers,
                        },
                    ],
                    size,
                );
            }
        }
        let task = editor.construction.sketch.as_ref().unwrap();
        let Mode::Sketch(draft) = &task.mode else {
            panic!("expected Sketch")
        };
        let sketch = draft.authored(task.plane).unwrap();
        let [free, linked] = sketch.points.as_slice() else {
            panic!("expected two points")
        };
        assert!(free.midpoint.is_none());
        assert!((free.metres()[0]).abs() > 0.0001);
        assert_eq!(linked.midpoint.as_ref().unwrap().owner.as_str(), "guide");
        assert_eq!(linked.metres(), [0., 0.012]);
    }

    #[test]
    fn look_at_fits_the_sketch_around_widened_and_moved_panels() {
        use crate::ui_qualification::{context, frame_size};

        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um">
  <sketch id="layout" plane="xy">
    <profile id="outline"><rectangle width="80 mm" height="50 mm"/></profile>
  </sketch>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        begin_existing(&mut editor, &ObjectId::new("layout").unwrap());
        let ctx = context();
        let size = egui::vec2(1280., 720.);
        let route = "sketch-palette-overlay";
        let redraw = |editor: &mut Editor| {
            frame_size(&ctx, editor, vec![], size);
            frame_size(&ctx, editor, vec![], size)
        };
        let projected = |editor: &Editor| {
            let plane = editor
                .construction
                .sketch
                .as_ref()
                .and_then(Task::frame)
                .unwrap();
            let point = |p| viewport_plane::project(editor, plane, p).unwrap();
            egui::Rect::from_two_pos(point([-0.04, -0.025]), point([0.04, 0.025]))
        };

        redraw(&mut editor);
        for position in [None, Some([-495., 0.])] {
            let previous = editor.view.clone();
            crate::ui::panels::update(&ctx, route, |layout| {
                layout.size = Some([500., 400.]);
                layout.position = position;
            });
            let controls = redraw(&mut editor);
            let palette = ctx.memory(|memory| memory.area_rect(route)).unwrap();
            assert!(editor.view == previous);
            assert!(palette.intersects(projected(&editor)));

            let at = controls["Look At"];
            for pressed in [true, false] {
                frame_size(
                    &ctx,
                    &mut editor,
                    vec![
                        egui::Event::PointerMoved(at),
                        egui::Event::PointerButton {
                            pos: at,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    size,
                );
            }
            let clear = crate::workbench::design_overlay::sketch_frame_rect(&editor);
            let bounds = projected(&editor);
            assert!(clear.contains_rect(bounds), "{bounds:?} outside {clear:?}");
            assert!(!palette.intersects(bounds));
        }
    }

    #[test]
    fn sketch_palette_fits_the_open_sections_and_keeps_drawing_guidance_visible() {
        use crate::ui_qualification::{click, context, frame_size};

        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um">
  <sketch id="layout" plane="xy">
    <profile id="outline"><rectangle width="40 mm" height="24 mm"/></profile>
  </sketch>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        begin_existing(&mut editor, &ObjectId::new("layout").unwrap());
        let ctx = context();
        let size = egui::vec2(1280., 720.);
        let route = "sketch-palette-overlay";
        let palette = || ctx.memory(|memory| memory.area_rect(route)).unwrap();
        let redraw = |editor: &mut Editor| {
            frame_size(&ctx, editor, vec![], size);
            frame_size(&ctx, editor, vec![], size)
        };
        let open = redraw(&mut editor);
        assert_eq!(open["Show Grid"].y, open["Snap to Geometry"].y);
        let expanded = palette();
        click(&ctx, &mut editor, "Display");
        let closed = redraw(&mut editor);
        let collapsed = palette();
        assert!(expanded.height() > collapsed.height() + 60.);
        assert!(!closed.contains_key("Show Grid"));
        assert!(palette().contains(closed["Sketch settings · XY"]));

        click(&ctx, &mut editor, "Circle");
        let drawing = redraw(&mut editor);
        assert!(drawing["Click the circle center."].y < drawing["Display"].y);
        assert!(palette().height() < collapsed.height());

        crate::ui::panels::update(&ctx, route, |layout| layout.size = Some([224., 400.]));
        click(&ctx, &mut editor, "Display");
        let narrow = redraw(&mut editor);
        assert!(narrow["Show Grid"].y < narrow["Snap to Geometry"].y);
        assert!(palette().contains(narrow["Click the circle center."]));
        assert!(editor.canvas.contains_rect(palette()));
        frame_size(
            &ctx,
            &mut editor,
            vec![
                egui::Event::PointerMoved(palette().center()),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    phase: egui::TouchPhase::Move,
                    delta: egui::vec2(0., -160.),
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            size,
        );
        let scrolled = redraw(&mut editor);
        assert!(palette().contains(scrolled["Show Constraints"]));
        assert_eq!(
            scrolled["Click the circle center."],
            narrow["Click the circle center."]
        );
    }

    #[test]
    fn selected_sketch_point_coordinates_keep_their_position_and_keyboard_focus() {
        use crate::ui_qualification::{context, focus_text_input, frame, frame_size};

        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Point review">
  <cad_parameter name="hole_x" value="22 mm"/>
  <sketch id="layout" plane="xy">
    <construction_line id="guide" x="-30 mm" y="12 mm" end_x="30 mm" end_y="12 mm"/>
    <sketch_point id="point_1" x="0 mm" y="12 mm"/>
  </sketch>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        begin_existing(&mut editor, &ObjectId::new("layout").unwrap());
        let ctx = context();
        let size = egui::vec2(1280., 720.);
        frame_size(&ctx, &mut editor, vec![], size);
        let plane = editor
            .construction
            .sketch
            .as_ref()
            .and_then(Task::frame)
            .unwrap();
        let pos = viewport_plane::project(&editor, plane, [0., 0.012]).unwrap();
        for pressed in [true, false] {
            frame_size(
                &ctx,
                &mut editor,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                size,
            );
        }
        let labels = frame_size(&ctx, &mut editor, vec![], size);
        let palette = ctx
            .memory(|memory| memory.area_rect("sketch-palette-overlay"))
            .unwrap();
        for axis in ["X", "Y"] {
            let control = labels[axis];
            assert!(
                palette.contains(control),
                "{axis} falls outside the Sketch Palette"
            );
            assert!(
                control.y < labels["Display"].y,
                "{axis} follows display options"
            );
        }
        frame(&ctx, &mut editor, vec![]);
        let disclosure = ctx.data(|data| {
            data.get_temp::<std::collections::BTreeMap<String, u64>>(egui::Id::new(
                "control-test-widget-ids",
            ))
            .unwrap()["Coordinate expressions"]
        });
        frame(
            &ctx,
            &mut editor,
            vec![egui::Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::Click,
                    target_tree: egui::accesskit::TreeId::ROOT,
                    target_node: egui::accesskit::NodeId(disclosure),
                    data: None,
                },
            )],
        );
        focus_text_input(&ctx, &mut editor, "0 mm");
        let coordinate_focus = ctx.memory(|memory| memory.focused());
        frame(
            &ctx,
            &mut editor,
            vec![
                egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                },
                egui::Event::Text("-".into()),
            ],
        );
        assert!(frame(&ctx, &mut editor, vec![]).contains_key("Invalid Geometry"));
        assert_eq!(ctx.memory(|memory| memory.focused()), coordinate_focus);
        frame(&ctx, &mut editor, vec![egui::Event::Text("hole_x".into())]);
        let task = editor.construction.sketch.as_ref().unwrap();
        let Mode::Sketch(draft) = &task.mode else {
            panic!("expected Sketch")
        };
        let point = &draft.authored(task.plane).unwrap().points[0];
        assert_eq!(point.position[0].expression(), "-hole_x");
        assert_eq!(point.metres(), [-0.022, 0.012]);
    }

    #[test]
    fn sketch_overlays_leave_the_canvas_full_width_and_own_panel_clicks() {
        use crate::ui_qualification::{click, context, frame_size};

        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Panel review">
  <sketch id="layout" label="Datum layout" plane="xy">
    <profile id="outline"><rectangle width="60 mm" height="40 mm"/></profile>
  </sketch>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        let id = ObjectId::new("layout").unwrap();
        begin_existing(&mut editor, &id);
        let ctx = context();
        click(&ctx, &mut editor, "Circle");
        let size = egui::vec2(1024., 640.);
        frame_size(&ctx, &mut editor, vec![], size);
        let labels = frame_size(&ctx, &mut editor, vec![], size);
        let context = labels
            .iter()
            .find(|(label, _)| label.contains("Editing Datum layout"))
            .unwrap();
        assert!(context.1.y < labels["Circle"].y);
        assert!((labels["Finish Sketch"].y - labels["Circle"].y).abs() <= 2.);
        let names = [
            "Select",
            "Line",
            "Rectangle",
            "Circle",
            "Arc",
            "Trim",
            "Dimension",
            "Constraints",
        ];
        assert!(
            names
                .iter()
                .all(|name| (labels[*name].y - labels["Circle"].y).abs() < 1.)
        );
        let distance_to_canvas = editor.canvas.top() - labels["Circle"].y;
        assert!(
            distance_to_canvas < 33.,
            "tool row reaches {distance_to_canvas} points above the canvas"
        );
        let output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events: vec![egui::Event::PointerMoved(editor.canvas.center())],
                ..Default::default()
            },
            |ui| crate::workbench::show(ui.ctx(), &mut editor, &mut Default::default()),
        );
        for name in names {
            assert!(
                output.shapes.iter().any(|entry| {
                    matches!(&entry.shape, egui::Shape::Text(text)
                    if text.galley.text() == name
                        && entry.clip_rect.contains_rect(text.visual_bounding_rect())
                        && text.visual_bounding_rect().bottom() <= editor.canvas.top())
                }),
                "{name} should be visible in the Sketch toolbar"
            );
        }
        output.drop_without_applying_deltas();
        let browser = ctx
            .memory(|memory| memory.area_rect("design-browser-overlay"))
            .unwrap();
        let palette = ctx
            .memory(|memory| memory.area_rect("sketch-palette-overlay"))
            .unwrap();
        assert!(
            editor.canvas.contains_rect(browser) && editor.canvas.contains_rect(palette),
            "Viewport {:?}, Browser {browser:?}, Palette {palette:?}",
            editor.canvas,
        );
        assert!((palette.top() - browser.top()).abs() <= 1.);
        assert!(palette.left() > browser.right());
        assert!(editor.canvas.width() > 900.);
        assert!(browser.height() < editor.canvas.height() * 0.8);

        let click_at = |editor: &mut Editor, pos, size| {
            for pressed in [true, false] {
                frame_size(
                    &ctx,
                    editor,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    size,
                );
            }
        };
        let unfinished = |editor: &Editor| {
            editor
                .construction
                .sketch
                .as_ref()
                .unwrap()
                .drawing
                .unfinished()
        };
        for panel in [browser, palette] {
            click_at(&mut editor, panel.left_top() + egui::vec2(4., 5.), size);
            assert!(!unfinished(&editor));
        }
        let point = editor.canvas.center();
        click_at(&mut editor, point, size);
        assert!(unfinished(&editor));

        let narrow = egui::vec2(840., 640.);
        frame_size(&ctx, &mut editor, vec![], narrow);
        let labels = frame_size(&ctx, &mut editor, vec![], narrow);
        assert!(labels.contains_key("Hide Sketch Palette"));
        assert!(labels.contains_key("Show Component Browser"));
        assert!(labels.contains_key("Sketch Palette"));
        assert!(!labels.contains_key("Component Browser"));
        assert!(!panels(&editor).browser && panels(&editor).palette);
        click_at(&mut editor, labels["Show Component Browser"], narrow);
        let labels = frame_size(&ctx, &mut editor, vec![], narrow);
        assert!(labels.contains_key("Component Browser"));
        assert!(!labels.contains_key("Sketch Palette"));
        assert!(panels(&editor).browser && !panels(&editor).palette);

        frame_editing(&mut editor);
        let fit = panels(&editor).fit_rect(editor.canvas);
        let plane = editor
            .construction
            .sketch
            .as_ref()
            .and_then(Task::frame)
            .unwrap();
        for corner in [[-0.03, -0.02], [0.03, 0.02]] {
            assert!(fit.contains(viewport_plane::project(&editor, plane, corner).unwrap()));
        }
        frame_size(&ctx, &mut editor, vec![], size);
        assert!(panels(&editor).browser && panels(&editor).palette);
    }

    #[test]
    fn sketch_canvas_labels_the_snap_target_before_placing_geometry() {
        use crate::ui_qualification::{click, context, frame};

        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um">
  <sketch id="layout" plane="xy">
    <construction_line id="guide" x="-40 mm" y="-24 mm" end_x="40 mm" end_y="-24 mm"/>
    <profile id="outline"><rectangle x="12 mm" y="18 mm" width="40 mm" height="24 mm"/></profile>
  </sketch>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        let digest = editor.document().unwrap().digest();
        begin_existing(&mut editor, &ObjectId::new("layout").unwrap());
        let ctx = context();
        frame(&ctx, &mut editor, vec![]);
        click(&ctx, &mut editor, "Circle");
        frame(&ctx, &mut editor, vec![]);
        let plane = editor
            .construction
            .sketch
            .as_ref()
            .and_then(Task::frame)
            .unwrap();

        let label_visible = |editor: &mut Editor, point, label: &str, focused| {
            let pointer =
                viewport_plane::project(editor, plane, point).unwrap() + egui::vec2(3., -2.);
            let output = ctx.run_ui(
                egui::RawInput {
                    focused,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1440., 900.),
                    )),
                    events: vec![egui::Event::PointerMoved(pointer)],
                    ..Default::default()
                },
                |ui| crate::workbench::show(ui.ctx(), editor, &mut Default::default()),
            );
            let visible = output.shapes.iter().any(|entry| {
                matches!(&entry.shape, egui::Shape::Text(text) if text.galley.text() == label
                    && entry.clip_rect.contains_rect(text.visual_bounding_rect())
                    && (label.contains("Grid") || text.visual_bounding_rect().distance_to_pos(pointer) < 70.)
                    && editor.canvas.contains_rect(text.visual_bounding_rect()))
            });
            output.drop_without_applying_deltas();
            visible
        };
        for (point, label) in [
            ([0., 0.], "Origin"),
            ([-0.04, -0.024], "Endpoint"),
            ([0., -0.024], "Midpoint"),
            ([0.032, 0.03], "Endpoint"),
            ([0.012, 0.03], "Midpoint"),
        ] {
            assert!(
                label_visible(&mut editor, point, label, true),
                "{label} at {point:?}"
            );
        }
        assert!(!label_visible(&mut editor, [0., 0.], "Origin", false));
        frame(&ctx, &mut editor, vec![]);
        click(&ctx, &mut editor, "Show Profile Fill");
        click(&ctx, &mut editor, "Show Constraints");
        click(&ctx, &mut editor, "Show Grid");
        click(&ctx, &mut editor, "Snap to Geometry");
        let display = editor.preferences.sketch_display;
        assert!(!display.profiles && !display.constraints && !display.grid && !display.snap);
        assert!(matches!(
            editor.construction.sketch.as_ref().unwrap().drawing_tool,
            Some(drawing::Tool::Circle)
        ));
        assert!(label_visible(
            &mut editor,
            [0., 0.],
            "XY · Grid off · Snap off",
            true
        ));
        assert!(!label_visible(&mut editor, [0., 0.], "Origin", true));
        assert_eq!(editor.document().unwrap().digest(), digest);
        assert!(!editor.has_unapplied_editor_draft());
    }

    #[test]
    fn exact_rectangle_is_previewed_before_it_is_applied_to_the_sketch() {
        use crate::ui_qualification::{click, context, frame};

        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Precise drawing">
  <sketch id="layout" plane="xy" offset="0 m"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        let original = editor.document().unwrap().digest();
        let plane = CadSketchPlane::Principal(CadPlane::Xy);
        begin_existing(&mut editor, &ObjectId::new("layout").unwrap());
        let ctx = context();
        assert!(
            frame(&ctx, &mut editor, vec![])
                .keys()
                .any(|label| label.contains("Editing layout"))
        );
        click(&ctx, &mut editor, "Hide Sketch Palette");
        click(&ctx, &mut editor, "Rectangle");
        let pos = viewport_plane::project(&editor, plane.frame(), [-0.03, -0.02]).unwrap();
        for pressed in [true, false] {
            frame(
                &ctx,
                &mut editor,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        let key = |key| {
            [true, false].map(|pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
        };
        let pointer = viewport_plane::project(&editor, plane.frame(), [0.02, 0.02]).unwrap();
        frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(pointer)]);
        let enter_precision = |editor: &mut Editor| {
            frame(&ctx, editor, key(egui::Key::Tab).to_vec());
            let labels = frame(&ctx, editor, vec![]);
            let title = labels["Exact input"];
            assert!(title.distance(pointer) < 120.);
            assert!(labels.contains_key("Show Sketch Palette"));
        };
        enter_precision(&mut editor);
        frame(&ctx, &mut editor, vec![egui::Event::Text("0".into())]);
        let invalid = frame(&ctx, &mut editor, key(egui::Key::Enter).to_vec());
        assert!(invalid.contains_key("Use a size from 1 µm to 1,000 m."));
        frame(&ctx, &mut editor, key(egui::Key::Escape).to_vec());
        assert!(!frame(&ctx, &mut editor, vec![]).contains_key("Exact input"));
        enter_precision(&mut editor);
        frame(
            &ctx,
            &mut editor,
            vec![egui::Event::Text("100.125 mm".into())],
        );
        frame(&ctx, &mut editor, key(egui::Key::Tab).to_vec());
        frame(
            &ctx,
            &mut editor,
            vec![egui::Event::Text("60.375 mm".into())],
        );
        let draft = |editor: &Editor| {
            let Mode::Sketch(draft) = &editor.construction.sketch.as_ref().unwrap().mode else {
                panic!("expected the Sketch editor");
            };
            draft.authored(plane).unwrap()
        };
        assert!(draft(&editor).profiles.is_empty());
        frame(&ctx, &mut editor, key(egui::Key::Enter).to_vec());
        let sketch = draft(&editor);
        let [profile] = sketch.profiles.as_slice() else {
            panic!("expected one placed rectangle");
        };
        let CadProfile::Rectangle { size, .. } = &profile.exterior else {
            panic!("expected a rectangle");
        };
        for (size, expected) in size.iter().zip([0.100125, 0.060375]) {
            assert!((size.metres() - expected).abs() < 1e-12);
        }
        assert_eq!(editor.document().unwrap().digest(), original);
        click(&ctx, &mut editor, "Finish Sketch");
        assert_ne!(editor.document().unwrap().digest(), original);
    }

    #[test]
    fn trim_extend_and_open_path_use_sketch_history_until_finish() {
        use crate::ui_qualification::{click, context, frame};

        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um">
  <sketch id="layout" plane="xy">
    <construction_line id="datum" x="-28 mm" y="-25 mm" end_x="-28 mm" end_y="25 mm"/>
    <construction_line id="right" x="14 mm" y="-25 mm" end_x="14 mm" end_y="25 mm"/>
    <open_path id="left" x="-14 mm" y="-25 mm"><path_segment end_x="-14 mm" end_y="25 mm"/></open_path>
    <line_constraint kind="parallel" reference="datum" reference_edge="1" driven="left" driven_edge="1"/>
  </sketch>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        let original = editor.document().unwrap().digest();
        let id = ObjectId::new("layout").unwrap();
        begin_existing(&mut editor, &id);
        let ctx = context();
        frame(&ctx, &mut editor, vec![]);
        assert!(!crate::workbench::history_available(&editor, false));
        let paths = |editor: &Editor| {
            let task = editor.construction.sketch.as_ref().unwrap();
            let Mode::Sketch(draft) = &task.mode else {
                panic!("expected a Sketch");
            };
            draft.authored(task.plane).unwrap().open_paths
        };
        let pick = |editor: &mut Editor, point| {
            let task = editor.construction.sketch.as_ref().unwrap();
            let pos = viewport_plane::project(editor, task.frame().unwrap(), point).unwrap();
            let clear = crate::workbench::design_overlay::sketch_frame_rect(editor);
            assert!(
                clear.contains(pos),
                "{point:?} projects to {pos:?} outside {clear:?}"
            );
            for pressed in [true, false] {
                frame(
                    &ctx,
                    editor,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        let key = |editor: &mut Editor, key, modifiers| {
            frame(
                &ctx,
                editor,
                [true, false]
                    .map(|pressed| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers,
                    })
                    .to_vec(),
            );
        };
        let initial_paths = paths(&editor);
        assert_eq!(initial_paths.len(), 1);
        click(&ctx, &mut editor, "Line");
        pick(&mut editor, [-0.023, 0.006]);
        pick(&mut editor, [0.023, 0.006]);
        assert_eq!(paths(&editor), initial_paths);
        assert!(
            editor
                .construction
                .sketch
                .as_ref()
                .unwrap()
                .can_finish_open()
        );
        key(&mut editor, egui::Key::Enter, egui::Modifiers::NONE);
        let before_trim = paths(&editor);
        assert_eq!(before_trim.len(), 2);
        click(&ctx, &mut editor, "Trim");
        pick(&mut editor, [-0.014, -0.01]);
        let labels = frame(&ctx, &mut editor, vec![]);
        assert!(
            labels.contains_key("Remove the Sketch relationship before trimming this geometry.")
        );
        assert_eq!(paths(&editor), before_trim);
        pick(&mut editor, [0., 0.006]);
        let trimmed = paths(&editor);
        assert_eq!(trimmed.len(), 3);
        assert_eq!(trimmed[0], before_trim[0]);
        assert_eq!(trimmed[1].id, before_trim[1].id);
        assert!((trimmed[1].segments[0].end[0].metres() + 0.014).abs() < 1e-10);
        assert!((trimmed[2].start[0].metres() - 0.014).abs() < 1e-10);

        click(&ctx, &mut editor, "Undo");
        assert_eq!(paths(&editor), before_trim);
        key(
            &mut editor,
            egui::Key::Z,
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        );
        assert_eq!(paths(&editor), trimmed);
        for expected in [2, 1] {
            key(&mut editor, egui::Key::Z, egui::Modifiers::COMMAND);
            assert_eq!(paths(&editor).len(), expected);
        }
        assert!(!crate::workbench::history_available(&editor, false));
        click(&ctx, &mut editor, "Redo");
        assert_eq!(paths(&editor), before_trim);
        click(&ctx, &mut editor, "More tools");
        click(&ctx, &mut editor, "Extend");
        pick(&mut editor, [-0.022, 0.006]);
        let extended = paths(&editor);
        assert_eq!(extended[0], before_trim[0]);
        assert_eq!(extended[1].id, before_trim[1].id);
        assert!((extended[1].start[0].metres() + 0.028).abs() < 1e-10);
        assert_eq!(extended[1].segments, before_trim[1].segments);
        key(&mut editor, egui::Key::Enter, egui::Modifiers::NONE);
        assert!(
            editor
                .construction
                .sketch
                .as_ref()
                .unwrap()
                .curve_edit
                .is_none()
        );
        click(&ctx, &mut editor, "Undo");
        assert_eq!(paths(&editor), before_trim);
        click(&ctx, &mut editor, "Redo");
        assert_eq!(paths(&editor), extended);
        assert_eq!(editor.document().unwrap().digest(), original);
        click(&ctx, &mut editor, "Finish Sketch");
        assert!(!active(&editor));
        assert_ne!(editor.document().unwrap().digest(), original);
        click(&ctx, &mut editor, "Undo");
        assert_eq!(editor.document().unwrap().digest(), original);
    }

    #[test]
    fn independent_points_place_repeat_snap_and_save_without_a_profile() {
        use crate::ui_qualification::{click, context, frame};

        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("component.xml");
        std::fs::write(
            &file,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
            <sketch id="layout" plane="xy">
                <construction_line id="guide" x="-30 mm" y="12 mm" end_x="30 mm" end_y="12 mm"/>
            </sketch>
        </component>"#,
        )
        .unwrap();
        let mut editor =
            Editor::testing(crate::documents::DocumentSession::open(file.clone()).unwrap());
        let original = editor.document().unwrap().digest();
        begin_existing(&mut editor, &ObjectId::new("layout").unwrap());
        let ctx = context();
        let sketch = |editor: &Editor| {
            let task = editor.construction.sketch.as_ref().unwrap();
            let Mode::Sketch(draft) = &task.mode else {
                panic!("expected Sketch");
            };
            draft.authored(task.plane).unwrap()
        };
        let plane = CadSketchPlane::Principal(CadPlane::Xy).frame();
        let click_at = |editor: &mut Editor, point, offset| {
            frame(&ctx, editor, vec![]);
            let pos = viewport_plane::project(editor, plane, point).unwrap() + offset;
            frame(&ctx, editor, vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                frame(
                    &ctx,
                    editor,
                    vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
        };
        let key = |editor: &mut Editor, key| {
            frame(
                &ctx,
                editor,
                [true, false]
                    .map(|pressed| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                    .to_vec(),
            );
        };

        click(&ctx, &mut editor, "More tools");
        click(&ctx, &mut editor, "Point");
        click_at(&mut editor, [0., 0.012], egui::vec2(3., -2.));
        assert_eq!(sketch(&editor).points[0].metres(), [0., 0.012]);
        click_at(&mut editor, [-0.03, 0.012], egui::Vec2::ZERO);
        let placed = sketch(&editor);
        assert!(placed.profiles.is_empty() && placed.open_paths.is_empty());
        assert_eq!(placed.points.len(), 2);
        assert_eq!(placed.points[1].metres(), [-0.03, 0.012]);

        key(&mut editor, egui::Key::Enter);
        click_at(&mut editor, [-0.03, 0.012], egui::Vec2::ZERO);
        assert!(frame(&ctx, &mut editor, vec![]).contains_key("Remove Point"));
        key(&mut editor, egui::Key::Backspace);
        assert_eq!(sketch(&editor).points, placed.points[..1]);
        assert_eq!(
            sketch(&editor).construction_lines,
            placed.construction_lines
        );
        click(&ctx, &mut editor, "Undo");
        assert_eq!(sketch(&editor), placed);
        click(&ctx, &mut editor, "Redo");
        assert_eq!(sketch(&editor).points, placed.points[..1]);
        click(&ctx, &mut editor, "Undo");
        click(&ctx, &mut editor, "Finish Sketch");
        assert_ne!(editor.document().unwrap().digest(), original);
        editor.save().unwrap();
        drop(editor);
        let editor = Editor::testing(crate::documents::DocumentSession::open(file).unwrap());
        let document = editor.document().unwrap();
        let Definition::Assembly(component) = document.definition() else {
            panic!("expected Component");
        };
        assert_eq!(component.sketches, [placed]);
    }

    #[test]
    fn offsets_select_a_profile_and_preselected_path_and_share_sketch_history() {
        use crate::ui_qualification::{click, context, focus_text_input, frame};

        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("component.xml");
        std::fs::write(&file, r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
  <sketch id="layout" plane="xy">
    <profile id="plate"><rectangle width="60 mm" height="40 mm"/></profile>
    <open_path id="datum" x="-26 mm" y="-34 mm"><path_segment end_x="26 mm" end_y="-34 mm"/></open_path>
  </sketch>
</component>"#).unwrap();
        let mut editor =
            Editor::testing(crate::documents::DocumentSession::open(file.clone()).unwrap());
        let original = editor.document().unwrap().digest();
        begin_existing(&mut editor, &ObjectId::new("layout").unwrap());
        let ctx = context();
        let authored = |editor: &Editor| {
            let task = editor.construction.sketch.as_ref().unwrap();
            let Mode::Sketch(draft) = &task.mode else {
                panic!("expected Sketch");
            };
            draft.authored(task.plane).unwrap()
        };
        let pick = |editor: &mut Editor, point| {
            frame(&ctx, editor, vec![]);
            let pos = viewport_plane::project(
                editor,
                CadSketchPlane::Principal(CadPlane::Xy).frame(),
                point,
            )
            .unwrap();
            for pressed in [true, false] {
                frame(
                    &ctx,
                    editor,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        let base = authored(&editor);
        click(&ctx, &mut editor, "Offset");
        pick(&mut editor, [-0.030, 0.]);
        let layout = frame(&ctx, &mut editor, vec![]);
        assert!(layout.contains_key("plate · Rectangle"), "{layout:?}");
        click(&ctx, &mut editor, "Offset inward");
        click(&ctx, &mut editor, "Add Offset");
        let inset = authored(&editor);
        assert_eq!(inset.profiles.len(), 1);
        assert_eq!(inset.profiles[0].exterior, base.profiles[0].exterior);
        let [CadProfile::Rectangle { size, .. }] = inset.profiles[0].cutouts.as_slice() else {
            panic!("expected a rectangular inset");
        };
        assert!((size[0].metres() - 0.058).abs() < 1e-10);
        assert!((size[1].metres() - 0.038).abs() < 1e-10);
        click(&ctx, &mut editor, "Undo");
        assert_eq!(authored(&editor), base);
        click(&ctx, &mut editor, "Redo");
        assert_eq!(authored(&editor), inset);
        assert_eq!(inset.offsets.len(), 1);
        assert_eq!(inset.offsets[0].target.cutout, Some(0));

        pick(&mut editor, [0., -0.034]);
        click(&ctx, &mut editor, "Offset");
        let layout = frame(&ctx, &mut editor, vec![]);
        assert!(layout.contains_key("Open path · datum"), "{layout:?}");
        click(&ctx, &mut editor, "Symmetric");
        click(&ctx, &mut editor, "Add Offset");
        let offset = authored(&editor);
        assert_eq!(offset.open_paths.len(), 3);
        assert_eq!(offset.open_paths[0], base.open_paths[0]);
        for (path, expected) in offset.open_paths[1..].iter().zip([-0.033, -0.035]) {
            assert!((path.start[1].metres() - expected).abs() < 1e-10);
            assert!((path.segments[0].end[1].metres() - expected).abs() < 1e-10);
        }
        click(&ctx, &mut editor, "Undo");
        assert_eq!(authored(&editor), inset);
        click(&ctx, &mut editor, "Redo");
        assert_eq!(authored(&editor), offset);
        assert_eq!(editor.document().unwrap().digest(), original);
        click(&ctx, &mut editor, "Finish Sketch");
        assert!(!active(&editor));
        assert_ne!(editor.document().unwrap().digest(), original);
        click(&ctx, &mut editor, "Undo");
        assert_eq!(editor.document().unwrap().digest(), original);
        click(&ctx, &mut editor, "Redo");
        editor.save().unwrap();
        let reopened = tempfile::tempdir().unwrap();
        let saved = reopened.path().join("component.xml");
        std::fs::copy(file, &saved).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(saved).unwrap());
        begin_existing(&mut editor, &ObjectId::new("layout").unwrap());
        assert_eq!(authored(&editor), offset);
        pick(&mut editor, [0., -0.035]);
        let layout = frame(&ctx, &mut editor, vec![]);
        assert!(layout.contains_key("Offset from datum"), "{layout:?}");
        focus_text_input(&ctx, &mut editor, "1");
        frame(
            &ctx,
            &mut editor,
            vec![
                egui::Event::Key {
                    key: egui::Key::A,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                },
                egui::Event::Paste("5 mm".into()),
            ],
        );
        frame(
            &ctx,
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let changed = authored(&editor);
        assert!((changed.open_paths[2].start[1].metres() + 0.039).abs() < 1e-10);
        click(&ctx, &mut editor, "Detach Offset");
        let detached = authored(&editor);
        assert_eq!(detached.offsets.len(), 2);
        assert_eq!(detached.open_paths, changed.open_paths);
        click(&ctx, &mut editor, "Undo");
        assert_eq!(authored(&editor), changed);
    }

    #[test]
    fn backspace_removes_only_the_picked_profile_and_finishing_undoes_as_one_edit() {
        use crate::ui_qualification::{click, context, frame};

        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Plate">
  <sketch id="layout" plane="xy" offset="0 m">
    <profile id="plate"><rectangle width="40 mm" height="30 mm"/></profile>
    <profile id="round"><circle x="50 mm" diameter="20 mm"/></profile>
  </sketch>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        let original = editor.document().unwrap().digest();
        let plane = CadSketchPlane::Principal(CadPlane::Xy);
        begin_existing(&mut editor, &ObjectId::new("layout").unwrap());
        let ctx = context();
        frame(&ctx, &mut editor, vec![]);
        let backspace = |pressed| egui::Event::Key {
            key: egui::Key::Backspace,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let profiles = |editor: &Editor| {
            let Mode::Sketch(draft) = &editor.construction.sketch.as_ref().unwrap().mode else {
                panic!("expected a sketch draft");
            };
            draft
                .authored(plane)
                .unwrap()
                .profiles
                .into_iter()
                .map(|profile| profile.id)
                .collect::<Vec<_>>()
        };
        frame(&ctx, &mut editor, vec![backspace(true), backspace(false)]);
        assert_eq!(profiles(&editor).len(), 2);
        let pos = viewport_plane::project(&editor, plane.frame(), [0.06, 0.]).unwrap();
        for pressed in [true, false] {
            frame(
                &ctx,
                &mut editor,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        frame(&ctx, &mut editor, vec![backspace(true), backspace(false)]);
        assert_eq!(profiles(&editor), [ObjectId::new("plate").unwrap()]);
        assert_eq!(editor.document().unwrap().digest(), original);
        click(&ctx, &mut editor, "Finish Sketch");
        assert_ne!(editor.document().unwrap().digest(), original);
        click(&ctx, &mut editor, "Undo");
        assert_eq!(editor.document().unwrap().digest(), original);
    }

    #[test]
    fn select_picks_regions_points_lines_and_arcs_and_deletes_a_group() {
        use crate::ui_qualification::{click, context, frame};

        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Plate">
  <sketch id="layout" plane="xy" offset="0 m">
    <profile id="plate"><rectangle width="90 mm" height="50 mm"/>
      <cutout><circle diameter="14 mm"/></cutout></profile>
    <open_path id="curve" x="-38 mm" y="-35 mm">
      <path_segment end_x="-20 mm" end_y="-35 mm"/>
      <path_segment end_x="-4 mm" end_y="-35 mm" through_x="-12 mm" through_y="-40 mm"/>
    </open_path>
  </sketch>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        let original = editor.document().unwrap().digest();
        let plane = CadSketchPlane::Principal(CadPlane::Xy).frame();
        begin_existing(&mut editor, &ObjectId::new("layout").unwrap());
        let ctx = context();
        frame(&ctx, &mut editor, vec![]);
        let pick = |editor: &mut Editor, location, modifiers| {
            let pos = viewport_plane::project(editor, plane, location).unwrap();
            for pressed in [true, false] {
                frame(
                    &ctx,
                    editor,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers,
                        },
                    ],
                );
            }
            frame(&ctx, editor, vec![])
        };
        assert!(
            pick(&mut editor, [0.029, 0.012], egui::Modifiers::NONE)
                .contains_key("Profile selected")
        );
        assert!(pick(&mut editor, [0., 0.], egui::Modifiers::NONE).contains_key("Cutout selected"));
        assert!(
            pick(&mut editor, [0., 0.0035], egui::Modifiers::NONE).contains_key("Choose geometry")
        );
        let cutout = pick(&mut editor, [0.007, 0.], egui::Modifiers::NONE);
        assert!(cutout.contains_key("Cutout selected"));
        assert!(cutout.contains_key("Diameter (mm)"));
        assert!(!cutout.contains_key("Width (mm)"));
        assert!(
            pick(&mut editor, [-0.038, -0.035], egui::Modifiers::NONE)
                .contains_key("Point selected")
        );
        assert!(
            pick(&mut editor, [-0.012, -0.04], egui::Modifiers::NONE)
                .contains_key("Arc point selected")
        );
        assert!(
            pick(&mut editor, [-0.029, -0.035], egui::Modifiers::NONE)
                .contains_key("Line selected")
        );
        assert!(
            pick(&mut editor, [-0.008, -0.0392], egui::Modifiers::COMMAND)
                .contains_key("2 items selected")
        );
        let key = |pressed| egui::Event::Key {
            key: egui::Key::Backspace,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&ctx, &mut editor, vec![key(true), key(false)]);
        let Mode::Sketch(draft) = &editor.construction.sketch.as_ref().unwrap().mode else {
            panic!("expected a Sketch draft");
        };
        assert_eq!(draft.counts(), [1, 0, 0]);
        assert_eq!(editor.document().unwrap().digest(), original);
        click(&ctx, &mut editor, "Finish Sketch");
        assert_ne!(editor.document().unwrap().digest(), original);
        click(&ctx, &mut editor, "Undo");
        assert_eq!(editor.document().unwrap().digest(), original);
    }

    #[test]
    fn extrude_chooses_one_visible_profile_without_changing_the_sketch() {
        use crate::ui_qualification::{click, context, frame};

        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Picker">
  <sketch id="layout" plane="xy" offset="0 m">
    <profile id="plate"><rectangle width="40 mm" height="30 mm"/>
      <cutout><circle diameter="10 mm"/></cutout></profile>
    <profile id="round"><circle x="18 mm" diameter="18 mm"/></profile>
  </sketch>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        let document = editor.document().unwrap();
        let ctx = context();
        click(&ctx, &mut editor, "Extrude");
        frame(&ctx, &mut editor, vec![]);
        assert!(picking_operation_profile(&editor));

        let click_profile = |editor: &mut Editor, point| {
            let plane = CadSketchPlane::Principal(CadPlane::Xy).frame();
            let pos = viewport_plane::project(editor, plane, point).unwrap();
            for pressed in [true, false] {
                frame(
                    &ctx,
                    editor,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        click_profile(&mut editor, [0., 0.]);
        assert!(
            picking_operation_profile(&editor),
            "the cutout is not material"
        );
        click_profile(&mut editor, [0.015, 0.]);
        assert!(
            picking_operation_profile(&editor),
            "overlap needs explicit choice"
        );
        click_profile(&mut editor, [-0.015, 0.]);
        let Some(Task {
            mode: Mode::Operation(operation),
            ..
        }) = &mut editor.construction.sketch
        else {
            panic!("expected an extrusion task");
        };
        assert_eq!(operation.key.as_ref().unwrap().profile.as_str(), "plate");
        operation.drag_number(0.007);
        let current = "layout · plate · Rectangle · 1\u{a0}cutout";
        for keyboard in [true, false] {
            click(&ctx, &mut editor, current);
            assert!(picking_operation_profile(&editor));
            let labels = frame(&ctx, &mut editor, vec![]);
            assert!(labels.contains_key("Keep profile"));
            assert!(!labels.contains_key("Extrusion depth (mm)"));
            if keyboard {
                let events = [true, false].map(|pressed| egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                });
                frame(&ctx, &mut editor, events.to_vec());
            } else {
                click(&ctx, &mut editor, "Keep profile");
            }
            assert!(!picking_operation_profile(&editor));
            let Some(Task {
                mode: Mode::Operation(operation),
                ..
            }) = &editor.construction.sketch
            else {
                panic!("profile dismissal must preserve the operation draft");
            };
            assert_eq!(operation.key.as_ref().unwrap().profile.as_str(), "plate");
            assert_eq!(operation.exact_number(), 0.007);
        }
        escape(&mut editor);
        assert!(!operation_active(&editor));
        assert_eq!(editor.document().unwrap().digest(), document.digest());
    }

    #[test]
    #[ignore = "requires PHOXAL_STEP_IMPORTER to name the native CAD worker"]
    fn existing_sweeps_rebuild_a_replacement_profile_in_one_history_entry() {
        for (tag, fields) in [
            ("extrude", "depth=\"6 mm\""),
            (
                "revolve",
                "axis=\"y\" axis_offset=\"0 mm\" angle=\"240 deg\"",
            ),
        ] {
            for (base, mode) in [
                ("", ""),
                (r#"<box id="stock" size="0.16 0.16 0.16"/>"#, "cut"),
                (r#"<box id="stock" size="0.16 0.032 0.032"/>"#, "add"),
                (r#"<box id="stock" size="0.16 0.048 0.048"/>"#, "intersect"),
            ] {
                let folder = tempfile::tempdir().unwrap();
                let source = folder.path().join("component.xml");
                let mode_attribute = if mode.is_empty() {
                    String::new()
                } else {
                    format!(" mode=\"{mode}\"")
                };
                let text = format!(
                    r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Sweep rebinding">
  <sketch id="before" label="First sketch" plane="xy">
    <profile id="profile_1"><rectangle x="14 mm" y="16 mm" width="8 mm" height="6 mm"/></profile>
  </sketch>
  <sketch id="after" label="Second sketch" plane="xz">
    <profile id="profile_1"><circle x="24 mm" y="18 mm" diameter="10 mm"/></profile>
  </sketch>
  <solid id="body" geometry="cad" position="0.02 0 0">
    <cad>{base}<{tag} id="sweep" label="Retained feature" sketch="before" profile="profile_1" binding_position="-0.006 0 0" binding_rotation="0 0 0 1" {fields}{mode_attribute}/></cad>
  </solid>
</component>"#
                );
                std::fs::write(&source, &text).unwrap();
                let mut editor = Editor::testing(
                    crate::documents::DocumentSession::open(source.clone()).unwrap(),
                );
                let ctx = crate::ui_qualification::context();
                let document = editor.document().unwrap();
                assert!(document.is_valid(), "{:?}", document.issues());
                let component = sketch_owner(&document).unwrap();
                let feature = ObjectId::new("sweep").unwrap();
                begin_edit(&mut editor, &component.solids[0], &feature, false);
                let original = "First sketch · Rectangle";
                crate::ui_qualification::click(&ctx, &mut editor, original);
                assert!(picking_operation_profile(&editor));
                let labels = crate::ui_qualification::frame(&ctx, &mut editor, vec![]);
                assert!(labels.contains_key(original) && labels.contains_key("Sketch profile"));

                let Some(Task {
                    mode: Mode::Operation(task),
                    ..
                }) = &mut editor.construction.sketch
                else {
                    panic!("expected a sweep editor");
                };
                let alternative = &component.sketches[1];
                let key = linked::ProfileKey::new(alternative, &alternative.profiles[0]);
                let projected = task.profile_frame(alternative);
                assert!((projected.position[0] - 0.014).abs() < 1e-12);
                task.choose(key, alternative, component);
                assert!(!picking_operation_profile(&editor));
                assert_eq!(editor.document().unwrap().digest(), document.digest());
                let deadline = Instant::now() + Duration::from_secs(8);
                while solid_preview(&editor).is_none() {
                    advance(&ctx, &mut editor);
                    assert!(
                        Instant::now() < deadline,
                        "{tag}, mode={mode}, {:?}",
                        crate::ui_qualification::frame(&ctx, &mut editor, vec![])
                    );
                    std::thread::sleep(Duration::from_millis(10));
                }
                let old_draft = solid_preview(&editor).unwrap().geometry.key.clone();
                let size = egui::vec2(1280., 720.);
                let frame = |editor: &mut Editor| {
                    crate::ui_qualification::frame_size(&ctx, editor, vec![], size)
                };
                frame(&mut editor);
                let ready_controls = frame(&mut editor);
                let Some(Task {
                    mode: Mode::Operation(task),
                    ..
                }) = &mut editor.construction.sketch
                else {
                    panic!("expected a sweep editor");
                };
                task.drag_number(if tag == "revolve" { 250. } else { 0.007 });
                advance(&ctx, &mut editor);
                assert_eq!(draft_status(&editor), Some("Updating exact preview"));
                assert_eq!(solid_preview(&editor).unwrap().geometry.key, old_draft);
                let pending_controls = frame(&mut editor);
                for label in ["Profile", "Apply", "Cancel"] {
                    assert_eq!(pending_controls[label], ready_controls[label], "{label}");
                }
                finish(&mut editor);
                assert!(operation_active(&editor));
                assert_eq!(editor.document().unwrap().digest(), document.digest());

                let deadline = Instant::now() + Duration::from_secs(8);
                while draft_status(&editor) == Some("Updating exact preview") {
                    advance(&ctx, &mut editor);
                    assert!(Instant::now() < deadline, "{tag}, mode={mode}");
                    std::thread::sleep(Duration::from_millis(10));
                }
                assert_ne!(solid_preview(&editor).unwrap().geometry.key, old_draft);
                finish(&mut editor);
                assert!(!operation_active(&editor));
                let applied = editor.document().unwrap();
                let updated = sketch_owner(&applied).unwrap();
                let Geometry::Cad(cad) = &updated.solids[0].geometry else {
                    panic!()
                };
                let binding = &cad.sweep(&feature).unwrap().binding;
                assert_eq!(binding.sketch.as_str(), "after");
                assert_eq!(binding.profile.as_str(), "profile_1");
                assert_eq!(binding.solid_from_component.position, [-0.006, 0., 0.]);
                assert!(applied.source().contains("label=\"Retained feature\""));
                if mode.is_empty() {
                    assert!(cad.features.is_empty());
                } else {
                    let crate::source::CadOperation::Sweep { mode: saved, .. } =
                        &cad.features[0].operation
                    else {
                        panic!("expected a boolean sweep feature");
                    };
                    assert_eq!(saved.name(), mode);
                }
                if tag == "revolve" {
                    assert!(matches!(
                        cad.sweep(&feature).unwrap().operation,
                        crate::source::CadSweepOperation::Revolve {
                            axis: crate::source::CadAxis::Z,
                            ..
                        }
                    ));
                }
                assert!(editor.session.as_mut().unwrap().undo().unwrap());
                editor.refresh().unwrap();
                assert_eq!(editor.document().unwrap().digest(), document.digest());
                assert!(!editor.session.as_mut().unwrap().undo().unwrap());
                assert!(editor.session.as_mut().unwrap().redo().unwrap());
                editor.refresh().unwrap();
                assert_eq!(editor.document().unwrap().digest(), applied.digest());
                assert_eq!(std::fs::read_to_string(source).unwrap(), text);
            }
        }
    }

    #[test]
    #[ignore = "requires PHOXAL_STEP_IMPORTER to name the native CAD worker"]
    fn exact_sweep_preview_replaces_stale_results_and_applies_in_one_edit() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("component.xml");
        let text = r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Preview owner">
  <sketch id="sketch_1" label="Plate layout" plane="xy" offset="0 m">
    <profile id="profile_1"><rectangle x="0 m" y="50 mm" width="60 mm" height="40 mm"/></profile>
    <profile id="profile_2"><rectangle x="0.15 m" y="0 m" width="30 mm" height="20 mm"/></profile>
  </sketch>
</component>"#;
        std::fs::write(&source, text).unwrap();
        let mut editor =
            Editor::testing(crate::documents::DocumentSession::open(source.clone()).unwrap());
        editor.canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900., 640.));
        let document = editor.document().unwrap();
        let sketch = &sketch_owner(&document).unwrap().sketches[0];
        let ctx = egui::Context::default();
        let wait_for_preview = |editor: &mut Editor| {
            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline {
                advance(&ctx, editor);
                if solid_preview(editor).is_some() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("native worker did not produce the preview");
        };
        editor.select(sketch.id.clone());
        profile_selection::select(
            &mut editor,
            &document,
            linked::ProfileKey::new(sketch, &sketch.profiles[0]),
        );
        begin_new_sweep(&mut editor, SweepKind::Extrusion);
        finish(&mut editor);
        assert!(
            operation_active(&editor),
            "pending preparation cannot apply"
        );
        wait_for_preview(&mut editor);
        let first = solid_preview(&editor).unwrap();
        let first_key = first.geometry.key.clone();
        let (low, high) = first.geometry.asset.bounds;
        assert!(((high[2] - low[2]) - 0.012).abs() < 1e-5);
        assert!(crate::viewport::bodies(&editor).is_empty());
        assert!(!editor.assets.ready.contains_key(&first_key));
        assert_eq!(editor.document().unwrap().digest(), document.digest());

        let Some(Task {
            mode: Mode::Operation(operation),
            ..
        }) = &mut editor.construction.sketch
        else {
            panic!("expected an active sweep")
        };
        operation.choose(
            linked::ProfileKey {
                sketch: sketch.id.clone(),
                profile: sketch.profiles[1].id.clone(),
            },
            sketch,
            sketch_owner(&document).unwrap(),
        );
        assert!(solid_preview(&editor).is_none());
        finish(&mut editor);
        assert_eq!(editor.document().unwrap().digest(), document.digest());
        wait_for_preview(&mut editor);
        let second = solid_preview(&editor).unwrap();
        assert_ne!(&first_key, &second.geometry.key);
        let id = second.solid.id.clone();
        let key = second.geometry.key.clone();
        assert!(second.geometry.asset.bounds.0[0] > 0.10);
        let Some(Task {
            mode: Mode::Operation(operation),
            ..
        }) = &mut editor.construction.sketch
        else {
            panic!("expected an active sweep");
        };
        operation.toggle_additional(linked::ProfileKey::new(sketch, &sketch.profiles[0]));
        assert!(solid_preview(&editor).is_none());
        wait_for_preview(&mut editor);
        let extra = additional_solid_previews(&editor);
        let [extra] = extra.as_slice() else {
            panic!("both selected profiles should produce a live preview");
        };
        assert_ne!(extra.solid.id, id);
        assert!(extra.geometry.asset.bounds.1[0] < 0.1);
        let extra_key = extra.geometry.key.clone();
        let extra_asset = Arc::clone(&extra.geometry.asset);
        let asset = Arc::clone(&solid_preview(&editor).unwrap().geometry.asset);
        assert_eq!(editor.document().unwrap().digest(), document.digest());
        finish(&mut editor);
        assert!(!operation_active(&editor));
        assert_eq!(crate::viewport::bodies(&editor).len(), 2);
        let applied = editor.document().unwrap();
        let names: Vec<_> = sketch_owner(&applied)
            .unwrap()
            .solids
            .iter()
            .map(|solid| applied.object_name(&solid.id))
            .collect();
        assert_eq!(names, ["Solid 1", "Solid 2"]);
        assert!(
            editor
                .document()
                .unwrap()
                .object_element(id.as_str())
                .is_some()
        );
        assert!(Arc::ptr_eq(&editor.assets.ready[&key], &asset));
        assert!(Arc::ptr_eq(&editor.assets.ready[&extra_key], &extra_asset));
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), document.digest());
        assert!(!editor.session.as_mut().unwrap().undo().unwrap());
        assert_eq!(std::fs::read_to_string(source).unwrap(), text);

        begin_new_sweep(&mut editor, SweepKind::Revolution);
        assert!(solid_preview(&editor).is_none());
        let Some(Task {
            mode: Mode::Operation(operation),
            ..
        }) = &mut editor.construction.sketch
        else {
            panic!("expected an active profile picker");
        };
        assert!(
            operation.picking_profile(),
            "two compatible profiles require a choice"
        );
        operation.choose(
            linked::ProfileKey::new(sketch, &sketch.profiles[0]),
            sketch,
            sketch_owner(&document).unwrap(),
        );
        let before_revolve = editor.view.clone();
        wait_for_preview(&mut editor);
        let revolution = solid_preview(&editor).unwrap();
        let (low, high) = revolution.geometry.asset.bounds;
        assert!(high[2] - low[2] > 0.13);
        assert!(
            (low[2] + high[2]).abs() < 1e-5,
            "the revolution uses the Sketch origin"
        );
        frame_operation(&mut editor);
        editor.view.yaw += 0.4;
        leave(&mut editor);
        assert!(
            editor.view == before_revolve,
            "Cancel restores the opening camera"
        );
        assert!(solid_preview(&editor).is_none());
        assert_eq!(editor.document().unwrap().digest(), document.digest());
        // The original authored body list remains empty throughout both previews.
        assert!(crate::viewport::bodies(&editor).is_empty());
    }

    #[test]
    #[ignore = "requires PHOXAL_STEP_IMPORTER to name the native CAD worker"]
    fn revolution_picks_a_straight_sketch_axis_and_keeps_its_source() {
        use crate::ui_qualification::{click, context, frame};
        const SOURCE: &str = r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Axis Picker">
  <cad_parameter name="tip_height" value="4 mm"/>
  <sketch id="layout" label="Wheel Section" plane="xy">
    <profile id="profile_1"><circle x="3 mm" y="18 mm" diameter="10 mm"/></profile>
    <construction_line id="wheel_axis" x="-20 mm" y="-3 mm" end_x="18 mm" end_y="tip_height"/>
    <construction_line id="crossing" x="-20 mm" y="18 mm" end_x="18 mm" end_y="18 mm"/>
    <open_path id="straight" x="-20 mm" y="-10 mm"><path_segment end_x="18 mm" end_y="-10 mm"/></open_path>
    <open_path id="arc" x="-20 mm" y="28 mm"><path_segment through_x="-13 mm" through_y="34 mm" end_x="-6 mm" end_y="28 mm"/></open_path>
  </sketch>
</component>"#;
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("component.xml");
        std::fs::write(&source, SOURCE).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        let ctx = context();
        let original = editor.document().unwrap();
        assert!(original.is_valid(), "{:?}", original.issues());
        let sketch = &sketch_owner(&original).unwrap().sketches[0];
        click(&ctx, &mut editor, "Create");
        click(&ctx, &mut editor, "Revolve");
        click(&ctx, &mut editor, "X axis");
        let point = |editor: &mut Editor, local| {
            let pos = viewport_plane::project(editor, sketch.plane.frame(), local).unwrap();
            frame(&ctx, editor, vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                frame(
                    &ctx,
                    editor,
                    vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
        };
        assert!(picking_operation_axis(&editor));
        point(&mut editor, [-0.013, 0.034]);
        assert!(
            picking_operation_axis(&editor),
            "an arc cannot be an axis line"
        );
        point(&mut editor, [-0.005, 0.018]);
        assert!(!picking_operation_axis(&editor));
        let wait_until = |editor: &mut Editor, ready: fn(&Editor) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(8);
            while !ready(editor) {
                advance(&ctx, editor);
                assert!(
                    Instant::now() < deadline,
                    "{:?}",
                    frame(&ctx, editor, vec![])
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        wait_until(&mut editor, operation_axis_crosses_profile);
        assert!(solid_preview(&editor).is_none());
        click(&ctx, &mut editor, "crossing");
        point(&mut editor, [0., -0.010]);
        wait_until(&mut editor, |editor| {
            draft_status(editor) == Some("Exact preview")
        });
        click(&ctx, &mut editor, "straight");
        point(&mut editor, [-0.001, 0.0005]);
        wait_until(&mut editor, |editor| {
            draft_status(editor) == Some("Exact preview")
        });
        finish(&mut editor);

        let applied = editor.document().unwrap();
        let component = sketch_owner(&applied).unwrap();
        let solid = &component.solids[0];
        let Geometry::Cad(cad) = &solid.geometry else {
            panic!("expected a CAD Solid")
        };
        let base = cad.base.id();
        let sweep = cad.sweep(base).unwrap();
        assert_eq!(
            sweep.evaluated_axis_line(),
            component.sketches[0]
                .straight_segment(&crate::source::SketchSegmentRef {
                    owner: ObjectId::new("wheel_axis").unwrap(),
                    edge: 0,
                })
                .map(|ends| ends.map(|[x, y]| [x, y, 0.]))
        );
        assert!(applied.source().contains("axis=\"line:wheel_axis\""));
        let rebuilt = applied
            .apply(&Edit::SetComponentCadParameter {
                name: "tip_height".into(),
                expression: "7 mm".into(),
            })
            .unwrap();
        let Geometry::Cad(updated) = &sketch_owner(&rebuilt).unwrap().solids[0].geometry else {
            panic!("expected a CAD Solid")
        };
        assert!(
            (updated.sweep(base).unwrap().evaluated_axis_line().unwrap()[1][1] - 0.007).abs()
                < 1e-12
        );
        let mut without_axis = component.sketches[0].clone();
        without_axis
            .construction_lines
            .retain(|line| line.id.as_str() != "wheel_axis");
        assert!(applied.apply(&Edit::UpsertSketch(without_axis)).is_err());

        begin_edit(&mut editor, solid, base, false);
        click(&ctx, &mut editor, "wheel_axis");
        click(&ctx, &mut editor, "Keep axis");
        assert!(!picking_operation_axis(&editor));
        assert_eq!(editor.document().unwrap().digest(), applied.digest());
        leave(&mut editor);
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), original.digest());
        assert!(editor.session.as_mut().unwrap().redo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), applied.digest());
    }

    #[test]
    #[ignore = "requires PHOXAL_STEP_IMPORTER to name the native CAD worker"]
    fn revolution_axis_resolves_profile_edges_and_path_segments() {
        use crate::ui_qualification::{click, context, focus_text_input, frame};
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Axis Edges">
  <sketch id="layout" label="Wheel Section" plane="xy">
    <profile id="rim"><rectangle x="3 mm" y="18 mm" width="10 mm" height="10 mm"/></profile>
    <open_path id="guide" x="-20 mm" y="-6 mm">
      <path_segment end_x="18 mm" end_y="-1 mm"/>
      <path_segment through_x="25 mm" through_y="0 mm" end_x="27 mm" end_y="7 mm"/>
      <path_segment end_x="24 mm" end_y="28 mm"/>
    </open_path>
  </sketch>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        let ctx = context();
        let plane = CadSketchPlane::Principal(CadPlane::Xy).frame();
        let point = |editor: &mut Editor, local| {
            let pos = viewport_plane::project(editor, plane, local).unwrap();
            frame(&ctx, editor, vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                frame(
                    &ctx,
                    editor,
                    vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
        };
        let wait_for_preview = |editor: &mut Editor| {
            let deadline = Instant::now() + Duration::from_secs(8);
            while draft_status(editor) != Some("Exact preview") {
                advance(&ctx, editor);
                assert!(
                    Instant::now() < deadline,
                    "{:?}",
                    frame(&ctx, editor, vec![])
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        click(&ctx, &mut editor, "Create");
        click(&ctx, &mut editor, "Revolve");
        let Some(Task {
            mode: Mode::Operation(operation),
            ..
        }) = &mut editor.construction.sketch
        else {
            panic!("expected a Revolve draft")
        };
        operation.drag_number(180.);
        click(&ctx, &mut editor, "X axis");
        point(&mut editor, [-0.002, 0.023]);
        assert!(
            picking_operation_axis(&editor),
            "two edges meeting at a corner need an explicit choice"
        );
        point(&mut editor, [0.025, 0.]);
        assert!(
            picking_operation_axis(&editor),
            "a curved segment cannot drive a line axis"
        );
        point(&mut editor, [0.003, 0.023]);
        wait_for_preview(&mut editor);
        click(&ctx, &mut editor, "rim · Edge 3");
        focus_text_input(&ctx, &mut editor, "rim · Edge 3");
        frame(
            &ctx,
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::Space,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let labels = frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("guide · Segment 3"), "{labels:?}");
        assert!(!labels.contains_key("guide · Segment 2"), "{labels:?}");
        click(&ctx, &mut editor, "guide · Segment 3");
        wait_for_preview(&mut editor);
        finish(&mut editor);
        let applied = editor.document().unwrap();
        assert!(applied.source().contains("axis=\"line:guide:3\""));
        let component = sketch_owner(&applied).unwrap();
        let solid = &component.solids[0];
        let Geometry::Cad(cad) = &solid.geometry else {
            panic!("expected a CAD Solid")
        };
        let base = cad.base.id();
        let mut sketch = component.sketches[0].clone();
        sketch.open_paths[0].segments.remove(0);
        let rejected = applied.apply(&Edit::UpsertSketch(sketch)).unwrap_err();
        assert!(
            rejected
                .message
                .contains("would change the Revolution axis")
        );
        let rectangle_axis = applied
            .apply(&Edit::SetCadSweepOperation {
                solid: solid.id.clone(),
                feature: base.clone(),
                operation: crate::source::CadSweepOperation::RevolveAboutLine {
                    line: crate::source::CadRevolutionReference::Sketch(
                        crate::source::CadRevolutionLine {
                            sketch: None,
                            segment: crate::source::SketchSegmentRef {
                                owner: ObjectId::new("rim").unwrap(),
                                edge: 2,
                            },
                        },
                    ),
                    project_axis: true,
                    angle: crate::source::CadAngle::literal_degrees(180.).unwrap(),
                },
            })
            .unwrap();
        let mut sketch = sketch_owner(&rectangle_axis).unwrap().sketches[0].clone();
        let CadProfile::Rectangle { size, .. } = &mut sketch.profiles[0].exterior else {
            panic!("expected a Rectangle")
        };
        size[1] = CadLength::literal_metres(0.012).unwrap();
        let edited = rectangle_axis.apply(&Edit::UpsertSketch(sketch)).unwrap();
        let Geometry::Cad(updated) = &sketch_owner(&edited).unwrap().solids[0].geometry else {
            panic!("expected a CAD Solid")
        };
        let [start, end] = updated.sweep(base).unwrap().evaluated_axis_line().unwrap();
        assert!((start[1] - 0.024).abs() < 1e-12 && (end[1] - 0.024).abs() < 1e-12);
    }

    #[test]
    #[ignore = "requires PHOXAL_STEP_IMPORTER to name the native CAD worker"]
    fn revolution_picks_and_rebuilds_an_axis_from_another_sketch() {
        use crate::ui_qualification::{click, context, focus_text_input, frame};
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("component.xml");
        std::fs::write(&source, r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Separate Axis Sketch">
  <cad_parameter name="shift" value="5 mm"/>
  <sketch id="section" label="Wheel Section" plane="xy">
    <profile id="profile_1"><circle x="3 mm" y="18 mm" diameter="10 mm"/></profile>
  </sketch>
  <sketch id="datum" label="Axle Datum" plane="xz" offset="shift">
    <construction_line id="axle" x="-20 mm" y="-3 mm" end_x="18 mm" end_y="7 mm"/>
    <construction_line id="normal" x="-20 mm" y="-3 mm" end_x="-20 mm" end_y="10 mm"/>
    <open_path id="arc" x="-15 mm" y="0 mm"><path_segment through_x="-7 mm" through_y="6 mm" end_x="4 mm" end_y="0 mm"/></open_path>
  </sketch>
</component>"#).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        let ctx = context();
        click(&ctx, &mut editor, "Create");
        click(&ctx, &mut editor, "Revolve");
        let Some(Task {
            mode: Mode::Operation(operation),
            ..
        }) = &mut editor.construction.sketch
        else {
            panic!("expected a Revolve draft")
        };
        operation.drag_number(180.);
        click(&ctx, &mut editor, "X axis");
        focus_text_input(&ctx, &mut editor, "X axis");
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&ctx, &mut editor, vec![key(egui::Key::Space)]);
        let labels = frame(&ctx, &mut editor, vec![]);
        assert!(labels.contains_key("Axle Datum · axle"), "{labels:?}");
        assert!(!labels.contains_key("Axle Datum · normal"), "{labels:?}");
        assert!(!labels.contains_key("Axle Datum · arc"), "{labels:?}");
        frame(&ctx, &mut editor, vec![key(egui::Key::Escape)]);
        let datum = offset_plane(CadSketchPlane::Principal(CadPlane::Xz), 0.005);
        let pos = viewport_plane::project(&editor, datum, [-0.001, 0.002]).unwrap();
        frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(
                &ctx,
                &mut editor,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        assert!(!picking_operation_axis(&editor));
        let deadline = Instant::now() + Duration::from_secs(8);
        while solid_preview(&editor).is_none() {
            advance(&ctx, &mut editor);
            assert!(
                Instant::now() < deadline,
                "{:?}",
                frame(&ctx, &mut editor, vec![])
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        finish(&mut editor);
        let applied = editor.document().unwrap();
        assert!(applied.source().contains("axis=\"line:datum/axle\""));
        let projection = |document: &SourceDocument, expected_y: f64| {
            let component = sketch_owner(document).unwrap();
            let Geometry::Cad(cad) = &component.solids[0].geometry else {
                panic!("expected a CAD Solid")
            };
            let [a, b] = cad
                .sweep(cad.base.id())
                .unwrap()
                .evaluated_axis_line()
                .unwrap();
            assert!((a[0] + 0.020).abs() < 1e-12 && (b[0] - 0.018).abs() < 1e-12);
            assert!((a[1] - expected_y).abs() < 1e-12 && (b[1] - expected_y).abs() < 1e-12);
            assert_eq!([a[2], b[2]], [0.; 2]);
        };
        projection(&applied, -0.005);
        let datum = &sketch_owner(&applied).unwrap().sketches[1];
        let rejected = applied.apply(&Edit::Remove(datum.id.clone())).unwrap_err();
        assert!(rejected.message.contains("CAD feature"));
        let mut no_axis = datum.clone();
        no_axis.construction_lines.remove(0);
        assert!(
            applied
                .apply(&Edit::UpsertSketch(no_axis))
                .unwrap_err()
                .message
                .contains("would change the Revolution axis")
        );
        let updated = applied
            .apply(&Edit::SetComponentCadParameter {
                name: "shift".into(),
                expression: "8 mm".into(),
            })
            .unwrap();
        projection(&updated, -0.008);
        let session = editor.session.as_mut().unwrap();
        assert!(session.undo().unwrap());
        assert!(session.redo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), applied.digest());
    }

    #[test]
    #[ignore = "requires PHOXAL_STEP_IMPORTER to name the native CAD worker"]
    fn project_axis_changes_the_exact_revolution_and_survives_history() {
        use crate::ui_qualification::{click, context, frame};
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("component.xml");
        std::fs::write(&source, r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Offset Axle">
  <sketch id="section" label="Wheel Section" plane="xy" offset="7 mm">
    <profile id="rim"><rectangle x="3 mm" y="18 mm" width="10 mm" height="10 mm"/></profile>
  </sketch>
  <sketch id="datum" label="Axle Datum" plane="xy" offset="17 mm">
    <construction_line id="axle" x="-20 mm" y="-5 mm" end_x="18 mm" end_y="-5 mm"/>
  </sketch>
  <solid id="wheel" geometry="cad"><cad><revolve id="turn" sketch="section" profile="rim" axis="line:datum/axle" angle="60 deg"/></cad></solid>
  <primary body="wheel"/>
</component>"#).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        let ctx = context();
        let original = editor.document().unwrap();
        let feature = ObjectId::new("turn").unwrap();
        let begin = |editor: &mut Editor, document: &SourceDocument| {
            begin_edit(
                editor,
                &sketch_owner(document).unwrap().solids[0],
                &feature,
                false,
            );
        };
        begin(&mut editor, &original);
        click(&ctx, &mut editor, "Project axis");
        let wait_for_preview = |editor: &mut Editor| {
            let deadline = Instant::now() + Duration::from_secs(8);
            while solid_preview(editor).is_none() {
                advance(&ctx, editor);
                assert!(
                    Instant::now() < deadline,
                    "{:?}",
                    frame(&ctx, editor, vec![])
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            solid_preview(editor).unwrap().geometry.asset.bounds
        };
        let original_axis_bounds = wait_for_preview(&mut editor);
        click(&ctx, &mut editor, "Apply");
        let spatial = editor.document().unwrap();
        assert!(spatial.source().contains("project_axis=\"false\""));
        let Geometry::Cad(cad) = &sketch_owner(&spatial).unwrap().solids[0].geometry else {
            panic!("expected a CAD Solid")
        };
        let sweep = cad.sweep(&feature).unwrap();
        let [a, b] = sweep.evaluated_axis_line().unwrap();
        assert!((a[2] - 0.010).abs() < 1e-12 && (b[2] - 0.010).abs() < 1e-12);
        assert!(
            matches!(&sweep.operation, crate::source::CadSweepOperation::RevolveAboutLine { project_axis: false, angle, .. } if (angle.radians().to_degrees() - 60.).abs() < 1e-12)
        );

        begin(&mut editor, &spatial);
        click(&ctx, &mut editor, "Project axis");
        let projected_bounds = wait_for_preview(&mut editor);
        assert!(original_axis_bounds.0[1] - projected_bounds.0[1] > 0.008);
        click(&ctx, &mut editor, "Cancel");
        assert_eq!(editor.document().unwrap().digest(), spatial.digest());
        let session = editor.session.as_mut().unwrap();
        assert!(session.undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), original.digest());
        assert!(editor.session.as_mut().unwrap().redo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), spatial.digest());
    }

    #[test]
    #[ignore = "requires PHOXAL_STEP_IMPORTER to name the native CAD worker"]
    fn revolution_picks_a_solid_edge_and_cylindrical_face() {
        use crate::source::CadRevolutionSolidGeometry;
        use crate::ui_qualification::{click, context, frame};
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("component.xml");
        std::fs::write(&source, r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Solid Axis Review">
  <sketch id="profile" label="Wheel Section" plane="xz">
    <profile id="rim"><rectangle x="25 mm" y="12 mm" width="8 mm" height="10 mm"/></profile>
  </sketch>
  <solid id="pin" label="Axle" geometry="cylinder" radius="0.004" length="0.022"/>
  <solid id="stock" label="Fixture" geometry="box" position="-0.012 -0.02 0" size="0.015 0.008 0.024"/>
  <primary body="pin"/>
</component>"#).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        let ctx = context();
        click(&ctx, &mut editor, "Create");
        click(&ctx, &mut editor, "Revolve");
        let Some(Task {
            mode: Mode::Operation(operation),
            ..
        }) = &mut editor.construction.sketch
        else {
            panic!("expected a Revolve draft")
        };
        operation.drag_number(60.);
        click(&ctx, &mut editor, "X axis");
        let plane = CadSketchPlane::Principal(CadPlane::Xz).frame();
        let pick = |editor: &mut Editor, local| {
            let pos = viewport_plane::project(editor, plane, local).unwrap();
            assert!(editor.canvas.contains(pos));
            frame(&ctx, editor, vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                frame(
                    &ctx,
                    editor,
                    vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
        };
        let until = |editor: &mut Editor, label| {
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                let labels = frame(&ctx, editor, vec![]);
                if labels.contains_key(label) {
                    return;
                }
                assert!(Instant::now() < deadline, "{label}: {labels:?}");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        pick(&mut editor, [-0.012, 0.]);
        until(
            &mut editor,
            "Choose a straight edge or the side of a cylinder.",
        );
        assert!(picking_operation_axis(&editor));
        pick(&mut editor, [-0.0193, 0.]);
        until(&mut editor, "Exact preview");
        click(&ctx, &mut editor, "Project axis");
        until(&mut editor, "Exact preview");
        click(&ctx, &mut editor, "Create Solid");
        let applied = editor.document().unwrap();
        assert!(applied.source().contains("axis=\"edge:stock\""));
        assert!(applied.source().contains("project_axis=\"false\""));
        let solid = &sketch_owner(&applied).unwrap().solids[2];
        let Geometry::Cad(cad) = &solid.geometry else {
            panic!("expected a CAD Solid")
        };
        let feature = cad.base.id().clone();
        begin_edit(&mut editor, solid, &feature, false);
        click(&ctx, &mut editor, "Fixture · Straight edge");
        pick(&mut editor, [0., 0.]);
        until(&mut editor, "Exact preview");
        click(&ctx, &mut editor, "Apply");
        let replaced = editor.document().unwrap();
        let Geometry::Cad(cad) = &sketch_owner(&replaced).unwrap().solids[2].geometry else {
            panic!("expected a CAD Solid")
        };
        let crate::source::CadSweepOperation::RevolveAboutLine {
            line: crate::source::CadRevolutionReference::Solid(axis),
            angle,
            ..
        } = &cad.sweep(&feature).unwrap().operation
        else {
            panic!("expected an axis from a Solid surface")
        };
        assert_eq!(axis.solid.as_str(), "pin");
        assert_eq!(axis.kind, CadRevolutionSolidGeometry::CylindricalFace);
        assert!((angle.radians().to_degrees() - 60.).abs() < 1e-12);
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), applied.digest());
    }

    #[test]
    fn revolve_tab_focuses_the_viewport_angle_with_the_pointer_over_the_inspector() {
        use crate::ui_qualification::{context, frame};

        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Sweep owner">
  <sketch id="section" plane="xy" offset="0 m">
    <profile id="profile"><rectangle x="0 m" y="0.02 m" width="0.01 m" height="0.01 m"/></profile>
  </sketch>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        let document = editor.document().unwrap();
        let ctx = context();
        frame(&ctx, &mut editor, vec![]);
        begin_new_sweep(&mut editor, SweepKind::Revolution);
        frame(&ctx, &mut editor, vec![]);
        let labels = frame(&ctx, &mut editor, vec![]);
        let over_inspector = labels["Axis offset"];
        frame(
            &ctx,
            &mut editor,
            vec![egui::Event::PointerMoved(over_inspector)],
        );
        frame(
            &ctx,
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let angle = ctx
            .data(|data| {
                data.get_temp::<std::collections::BTreeMap<String, u64>>(egui::Id::new(
                    "control-test-focusable-ids",
                ))
            })
            .and_then(|nodes| nodes.get("360").copied())
            .expect("the viewport angle must stay editable");
        assert_eq!(
            ctx.memory(|memory| memory.focused().map(|id| id.accesskit_id().0)),
            Some(angle)
        );
        assert_eq!(editor.document().unwrap().digest(), document.digest());
    }

    #[test]
    fn independent_sketch_keeps_profiles_without_a_solid_and_finishes_as_one_edit() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Sketch owner"/>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        let digest = editor.document().unwrap().digest();
        editor.canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900., 640.));
        editor.view.distance = 10.;

        begin_independent(&mut editor);
        assert!(picking_plane(&editor));
        assert!(!editor.has_unapplied_editor_draft());
        crate::ui_qualification::click(&crate::ui_qualification::context(), &mut editor, "XY");
        let task = editor.construction.sketch.as_mut().unwrap();
        assert!(task.sketch_ready());
        let endpoints = [[-0.045, 0.02], [0.09, 0.02]];
        task.accept_drawing(
            DrawingOutput::ConstructionLine {
                start: endpoints[0],
                end: endpoints[1],
            },
            None,
        );
        assert_eq!(task.drawing_tool.map(DrawingTool::label), Some("Line"));
        finish(&mut editor);
        assert!(!active(&editor));
        let guide_document = editor.document().unwrap();
        let component = sketch_owner(&guide_document).unwrap();
        let [sketch] = component.sketches.as_slice() else {
            panic!("expected a standalone Sketch");
        };
        assert!(component.solids.is_empty());
        assert!(sketch.profiles.is_empty());
        assert_eq!(sketch.construction_lines[0].endpoints(), endpoints);
        assert!(!has_compatible_profile(component, SweepKind::Extrusion));
        assert!(!has_compatible_profile(component, SweepKind::Revolution));

        begin_existing(&mut editor, &sketch.id);
        assert!(active(&editor));
        assert!(!editor.has_unapplied_editor_draft());
        let task = editor.construction.sketch.as_mut().unwrap();
        task.accept_drawing(
            DrawingOutput::Profile {
                center: [0.01, 0.],
                shape: Profile::Rectangle([0.04, 0.02]),
            },
            None,
        );
        task.accept_drawing(
            DrawingOutput::Profile {
                center: [0.08, 0.],
                shape: Profile::Circle(0.03),
            },
            None,
        );
        assert!(task.sketch_ready());
        assert!(editor.has_unapplied_editor_draft());
        finish(&mut editor);
        assert!(!active(&editor));

        let document = editor.document().unwrap();
        let Definition::Assembly(component) = document.definition() else {
            panic!("expected the owning Component");
        };
        assert!(component.solids.is_empty());
        let [sketch] = component.sketches.as_slice() else {
            panic!("expected one standalone Sketch");
        };
        let [rectangle, circle] = sketch.profiles.as_slice() else {
            panic!("expected both completed profiles");
        };
        assert_eq!(sketch.construction_lines[0].endpoints(), endpoints);
        assert_ne!(rectangle.id, circle.id);
        assert!(matches!(rectangle.exterior, CadProfile::Rectangle { .. }));
        assert!(matches!(circle.exterior, CadProfile::Circle { .. }));
        assert_eq!(editor.selected(), Some(&sketch.id));
        assert!(editor.view.distance < 1., "the saved Sketch stays in view");

        begin_existing(&mut editor, &sketch.id);
        assert!(active(&editor));
        finish(&mut editor);
        assert!(!active(&editor));
        assert_eq!(editor.document().unwrap().digest(), document.digest());
        editor.session.as_mut().unwrap().undo().unwrap();
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), guide_document.digest());
        editor.session.as_mut().unwrap().undo().unwrap();
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), digest);
    }
}
