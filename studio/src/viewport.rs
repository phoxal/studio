//! Presentation-only geometry and camera. This module owns no simulation world or clock.
use crate::source::{Geometry, Pose};
use crate::{app::Editor, camera};
use bevy::{
    camera::{ScalingMode, Viewport},
    light::cluster::ClusterConfig,
    prelude::*,
};
use phoxal::model::identity::{InstanceId, ObjectId};
use rapier3d::{
    parry::query::{Ray, RayIntersection},
    prelude::Vector,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Weak},
};
mod grid;
pub(crate) mod headless;
mod imported;
pub(crate) mod independent;
pub(crate) mod lighting;
pub(crate) mod measurement;
pub(crate) mod modeling_context;
pub(crate) mod optics;
mod outlines;
mod palette;
pub(crate) mod png;
pub(crate) mod section;
pub(crate) mod selection;
pub(crate) mod system_camera;

#[derive(Default, Reflect, GizmoConfigGroup)]
struct AlignmentGizmos;

pub(crate) struct OutlinePlugin;

impl Plugin for OutlinePlugin {
    fn build(&self, app: &mut App) {
        outlines::install(app);
        app.insert_gizmo_config(
            AlignmentGizmos,
            GizmoConfig {
                depth_bias: -0.000035,
                line: GizmoLineConfig {
                    width: 3.,
                    ..default()
                },
                ..default()
            },
        )
        .add_systems(Update, draw_alignment_hover.after(update_camera));
    }
}

fn draw_alignment_hover(editor: Res<Editor>, mut gizmos: Gizmos<AlignmentGizmos>) {
    let color = Color::srgba(0.10, 0.63, 0.92, 0.92);
    for edge in crate::workbench::spatial::hovered_alignment_boundary(&editor) {
        for pair in edge.windows(2) {
            gizmos.line(camera::point(pair[0]), camera::point(pair[1]), color);
        }
    }
}

#[derive(Component)]
pub struct SceneCamera;
#[derive(Component)]
pub struct PreviewBody;
// Both indices refer to ProjectionCache::bodies. The projection owns its
// entities and replaces them together whenever the visible model changes.
#[derive(Component)]
pub struct ProjectedBody(usize);
#[derive(Component)]
struct SectionCap(usize);
pub type ProjectedEntities<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static ProjectedBody>,
        &'static mut Transform,
    ),
    With<PreviewBody>,
>;
#[derive(Resource, Default)]
pub struct ProjectionCache {
    revision: Option<u64>,
    capture: Option<CapturedModel>,
    pub bodies: Vec<Body>,
    gpu: imported::Cache,
    reference_entities: Vec<Entity>,
    reference_materials: ReferenceMaterials,
    collision_visible: bool,
    inspection_coloring: Option<camera::SurfaceStyle>,
    section_active: bool,
    section: Option<section::Projection>,
    collision_edges: BTreeMap<crate::assembly::Address, CollisionGuide>,
}

/// Only poses change between observations of one captured model. A weak
/// reference lets a closed room release its geometry and program state.
struct CapturedModel {
    prepared: Weak<crate::run::Prepared>,
    scope: Vec<InstanceId>,
    spawned: BTreeMap<crate::assembly::Address, crate::run::RuntimeBody>,
}

impl ProjectionCache {
    fn update_poses(&mut self, editor: &Editor) -> bool {
        let run = editor.displayed_run();
        let (Some(model), Some(prepared), Some(observation)) =
            (&self.capture, &run.prepared, &run.observation)
        else {
            return false;
        };
        let scope = visible_scope(editor);
        if !model.prepared.ptr_eq(&Arc::downgrade(prepared))
            || model.scope != scope
            || model.spawned != observation.runtime_bodies
        {
            return false;
        }
        let base = prepared
            .graph
            .placements
            .get(scope)
            .copied()
            .unwrap_or_default();
        for body in &mut self.bodies {
            let Some(&pose) = observation.poses.get(&body.address) else {
                // A partial frame needs the same fallback as initial projection.
                return false;
            };
            body.pose = crate::mechanics::relative(base, pose);
        }
        true
    }
}

#[derive(Default)]
struct ReferenceMaterials {
    assembly: Option<Handle<StandardMaterial>>,
    temporary: Option<Handle<StandardMaterial>>,
}

fn reference_material(
    handle: &mut Option<Handle<StandardMaterial>>,
    materials: &mut Assets<StandardMaterial>,
    [red, green, blue, alpha]: [f32; 4],
    unlit: bool,
) -> Handle<StandardMaterial> {
    handle
        .get_or_insert_with(|| {
            materials.add(StandardMaterial {
                base_color: Color::srgba(red, green, blue, alpha),
                alpha_mode: AlphaMode::Blend,
                unlit,
                perceptual_roughness: 0.8,
                ..default()
            })
        })
        .clone()
}
struct CollisionGuide {
    solid: crate::source::Solid,
    asset: Option<[u8; 32]>,
    edges: Vec<[[f64; 3]; 2]>,
}
pub struct Body {
    pub address: crate::assembly::Address,
    pub asset: Option<crate::assets::Key>,
    pub selection: ObjectId,
    pub pose: Pose,
    pub geometry: Geometry,
    pub color: [f64; 4],
    import_color: Option<[f64; 3]>,
    solid_color: bool,
}
impl Body {
    fn transform(&self) -> Transform {
        Transform::from_translation(camera::point(self.pose.position))
            .with_rotation(camera::rotation(self.pose.rotation))
    }
}

pub(crate) fn runtime(editor: &Editor) -> bool {
    if crate::scenario_ui::visual_active(editor) {
        editor.displayed_capture().is_some()
    } else {
        crate::run_ui::scene_visible(editor)
            && !editor.run.editing_start
            && editor.displayed_run().mode != crate::run::Mode::Stopped
    }
}

pub(crate) fn captured_ground(editor: &Editor) -> Option<bool> {
    runtime(editor).then(|| {
        editor
            .displayed_run()
            .prepared
            .as_ref()
            .is_some_and(|capture| capture.environment.ground)
    })
}

fn visible_scope(editor: &Editor) -> &[InstanceId] {
    if crate::scenario_ui::visual_active(editor) {
        &[]
    } else {
        &editor.occurrence
    }
}

pub fn bodies(editor: &Editor) -> Vec<Body> {
    let runtime = runtime(editor);
    let graph = if runtime {
        editor.displayed_run().prepared.as_ref().map(|p| &p.graph)
    } else {
        crate::workbench::spatial::preview_graph(editor)
            .or(editor.construction.graph.as_ref())
            .or(editor.mechanism.graph.as_ref())
            .or(crate::assembly_ui::placement_graph(editor))
            .or(editor.graph.as_ref())
    };
    let (Some(graph), Some(active)) = (graph, &editor.active) else {
        return Vec::new();
    };
    let scope = visible_scope(editor);
    let base = graph.placements.get(scope).copied().unwrap_or_default();
    let mut result = Vec::new();
    let visibility = (!runtime)
        .then(|| crate::workbench::solid_visibility::current(editor))
        .flatten();
    for body in graph.bodies.values() {
        if !body.address.scope.starts_with(scope) {
            continue;
        }
        let local = &body.address.scope[scope.len()..];
        if visibility.is_some_and(|view| !view.includes(local.is_empty(), &body.solid.id)) {
            continue;
        }
        let selection = local
            .first()
            .map(|id| ObjectId::new(id.as_str()).unwrap())
            .unwrap_or_else(|| body.solid.id.clone());
        let world = if runtime {
            editor
                .displayed_run()
                .observation
                .as_ref()
                .and_then(|o| o.poses.get(&body.address))
                .copied()
                .unwrap_or(body.pose)
        } else {
            body.pose
        };
        let pose = crate::mechanics::relative(base, world);
        let pose = if runtime || editor.mechanism.graph.is_some() {
            pose
        } else {
            crate::assembly_ui::preview_pose(editor, &body.address, pose)
        };
        let pose = editor
            .construction
            .joint_preview
            .as_ref()
            .filter(|_| !runtime && local.is_empty())
            .and_then(|poses| poses.get(&body.solid.id))
            .copied()
            .unwrap_or(pose);
        result.push(Body {
            asset: if runtime {
                editor
                    .displayed_run()
                    .prepared
                    .as_ref()
                    .and_then(|p| p.asset_bindings.get(&body.address))
                    .cloned()
            } else {
                crate::assets::key(&body.source, &body.solid.geometry)
            },
            address: body.address.clone(),
            selection,
            pose,
            geometry: body.solid.geometry.clone(),
            import_color: body.solid.visual.import_color,
            solid_color: false,
            color: body.surface_color(),
        });
    }
    if runtime
        && let Some(prepared) = editor.displayed_run().prepared.as_ref()
        && let Some(observation) = editor.displayed_run().observation.as_ref()
    {
        result.extend(
            observation
                .runtime_bodies
                .iter()
                .filter_map(|(address, runtime_body)| {
                    let body = prepared.spawned_body(runtime_body)?;
                    let pose = *observation.poses.get(address)?;
                    Some(Body {
                        address: address.clone(),
                        asset: crate::assets::key(&body.source, &body.solid.geometry),
                        selection: ObjectId::new(address.scope.get(scope.len())?.as_str()).ok()?,
                        pose: crate::mechanics::relative(base, pose),
                        geometry: body.solid.geometry.clone(),
                        color: body.surface_color(),
                        import_color: body.solid.visual.import_color,
                        solid_color: false,
                    })
                }),
        );
    }
    if crate::scenario_ui::visual_active(editor) {
        return result;
    }
    let preview = (!runtime)
        .then(|| crate::construction::shape_preview(editor))
        .flatten();
    if let Some(product) = preview {
        result.retain(|body| {
            body.address.scope != editor.occurrence
                || (body.address.object != product.solid.id
                    && Some(&body.address.object) != product.tool.as_ref())
        });
    }
    if let Some(s) = preview
        .map(|p| &p.solid)
        .or(editor.construction.placing.as_ref())
    {
        result.push(Body {
            asset: editor
                .construction
                .prepared_preview()
                .map(|(key, _)| key.clone())
                .or_else(|| crate::assets::key(active, &s.geometry)),
            address: crate::assembly::Address {
                scope: editor.occurrence.clone(),
                object: s.id.clone(),
            },
            selection: s.id.clone(),
            pose: s.pose,
            geometry: s.geometry.clone(),
            color: if preview.is_some() {
                palette::SHAPE
            } else {
                palette::PLACEMENT
            },
            import_color: s.visual.import_color,
            solid_color: preview.is_some() || !matches!(s.geometry, Geometry::Imported { .. }),
        });
    }
    result
}
pub fn setup_scene(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.insert_resource(GlobalAmbientLight {
        color: Color::WHITE,
        brightness: 1600.,
        ..default()
    });
    let backdrops = lighting::Backdrops::new(&mut images, &mut materials);
    backdrops.spawn_ground(&mut commands, &mut meshes);
    commands.spawn((
        Camera3d::default(),
        SceneCamera,
        ClusterConfig::default(),
        DistanceFog {
            color: Color::srgb_from_array(palette::DARK.fog),
            directional_light_color: Color::NONE,
            falloff: FogFalloff::Linear {
                start: 12.,
                end: 60.,
            },
            ..default()
        },
        bevy::light::Skybox {
            image: Some(backdrops.dark_sky.clone()),
            brightness: 1. / bevy::camera::Exposure::OVERCAST.exposure(),
            ..default()
        },
        Transform::default(),
        bevy::camera::Exposure::OVERCAST,
        Camera {
            order: 0,
            ..default()
        },
    ));
    commands.insert_resource(backdrops);
    commands.spawn((
        lighting::Sun,
        DirectionalLight {
            illuminance: 30000.,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(3., 6., 4.).looking_at(Vec3::ZERO, Vec3::Y),
    ));
}

pub fn setup_workbench(mut commands: Commands) {
    commands.spawn((
        Camera2d,
        bevy_egui::PrimaryEguiContext,
        Camera {
            order: 1,
            clear_color: bevy::camera::ClearColorConfig::None,
            ..default()
        },
    ));
}
fn mesh(geometry: &Geometry) -> Option<Mesh> {
    Some(match geometry {
        Geometry::Box(size) => {
            Cuboid::from_size(Vec3::new(size[1] as f32, size[2] as f32, size[0] as f32)).into()
        }
        Geometry::Sphere(radius) => Sphere::new(*radius as f32).mesh().ico(4).ok()?,
        Geometry::Cylinder { radius, length } => Cylinder::new(*radius as f32, *length as f32)
            .mesh()
            .resolution(48)
            .into(),
        Geometry::Capsule { radius, length } if length >= &(2. * radius) => {
            Capsule3d::new(*radius as f32, (*length - 2. * radius) as f32)
                .mesh()
                .longitudes(32)
                .latitudes(16)
                .into()
        }
        _ => return None,
    })
}
pub fn extent(geometry: &Geometry) -> [f64; 3] {
    match geometry {
        Geometry::Box(s) => *s,
        Geometry::Sphere(r) => [2. * r; 3],
        Geometry::Cylinder { radius, length } | Geometry::Capsule { radius, length } => {
            [2. * radius, 2. * radius, *length]
        }
        Geometry::Imported { .. } => [0.; 3],
    }
}
pub fn fit_all(editor: &mut Editor) {
    editor.system_follow = None;
    frame(editor, FrameTarget::All);
}

pub(crate) fn fit_assembly_reference(editor: &mut Editor) {
    if modeling_context::visible(editor) {
        frame(editor, FrameTarget::AssemblyReference);
    }
}

pub(crate) fn fit_temporary_references(editor: &mut Editor) {
    if modeling_context::temporary_info(editor).next().is_some() {
        frame(editor, FrameTarget::TemporaryReference);
    }
}

/// Reveal a new occurrence once, keeping the camera untouched when its
/// geometry and translation handles are already clear of the properties panel.
pub(crate) fn reveal_placement(editor: &mut Editor, panel: bevy_egui::egui::Rect) {
    let Some(child) = crate::assembly_ui::placement_child(editor) else {
        return;
    };
    let canvas = editor.canvas;
    let clear = crate::ui::panels::viewport_clear_frame(canvas, panel);
    if !clear.is_positive() || !clear.is_finite() {
        return;
    }
    let bodies = bodies(editor);
    let mut moving = bodies
        .iter()
        .filter(|b| b.address.scope.get(editor.occurrence.len()) == Some(child))
        .peekable();
    if moving.peek().is_none()
        || moving.all(|b| {
            projected_bounds(editor, b).is_some_and(|rect| clear.shrink(64.).contains_rect(rect))
        })
    {
        return;
    }
    let Some(points) = frame_points(editor, &FrameTarget::All, &bodies) else {
        return;
    };
    if points.is_empty() {
        return;
    }
    fit_clear_area(editor, clear, &points);
}

pub(crate) fn frame_shape(editor: &mut Editor, panel: bevy_egui::egui::Rect, force: bool) {
    let Some((target, tool)) = crate::construction::shape_targets(editor) else {
        return;
    };
    let bodies = bodies(editor);
    let clear = crate::ui::panels::viewport_clear_frame(editor.canvas, panel);
    let mut points = Vec::new();
    let mut visible = !force;
    for body in bodies.iter().filter(|b| {
        b.address.scope == editor.occurrence
            && (&b.address.object == target || Some(&b.address.object) == tool)
    }) {
        let Some((lo, hi)) = body_bounds(editor, body) else {
            continue;
        };
        visible &= projected_pose_bounds(editor, body.pose, (lo, hi))
            .is_some_and(|r| clear.shrink(18.).contains_rect(r) && r.width().max(r.height()) > 56.);
        points.extend(body_corners(body.pose, lo, hi));
    }
    if !visible && !points.is_empty() {
        fit_clear_area(editor, clear, &points);
    }
}

fn fit_clear_area(editor: &mut Editor, clear: bevy_egui::egui::Rect, points: &[Vec3]) {
    let canvas = editor.canvas;
    let safe = clear.shrink(40.);

    if !safe.is_positive() {
        return;
    }
    fit_points(&mut editor.view, points, canvas_aspect(safe));
    editor.view.distance = (editor.view.distance * canvas.height() / safe.height()).min(100000.);
    let shift = safe.center() - canvas.center();
    editor.view.pan(
        shift / editor.view.pan_sensitivity.max(0.01),
        canvas.height(),
    );
    editor.pending_frame = None;
    editor.frame_request = editor.frame_request.wrapping_add(1);
}

fn canvas_aspect(canvas: bevy_egui::egui::Rect) -> f32 {
    if canvas.is_finite() && canvas.is_positive() {
        canvas.width().max(1.) / canvas.height().max(1.)
    } else {
        1.
    }
}

enum FrameTarget {
    Selection,
    All,
    Bodies(Vec<crate::assembly::Address>),
    System(Vec<phoxal::model::identity::InstanceId>),
    AssemblyReference,
    TemporaryReference,
}

pub(crate) struct PendingFrame {
    view: camera::View,
    revision: u64,
    target: FrameTarget,
}

pub(crate) fn model_frame_awaits_geometry(editor: &Editor) -> bool {
    editor.pending_frame.as_ref().is_some_and(|pending| {
        matches!(pending.target, FrameTarget::Selection | FrameTarget::All)
            && pending.view == editor.view
            && pending.revision == editor.revision
    })
}

/// Axis snaps and projection changes retain an active fit while its geometry loads.
pub(crate) fn keep_pending_frame_after_view_preset(editor: &mut Editor, before: &camera::View) {
    if let Some(pending) = editor.pending_frame.as_mut()
        && &pending.view == before
        && pending.revision == editor.revision
    {
        pending.view = editor.view.clone();
    }
}

pub(crate) fn set_camera_projection(editor: &mut Editor, orthographic: bool) {
    let before = editor.view.clone();
    editor.view.orthographic = orthographic;
    keep_pending_frame_after_view_preset(editor, &before);
}

/// Retry after geometry or Run data changes, while honoring intervening user edits and camera moves.
pub(crate) fn resume_pending_frame(editor: &mut Editor, previous_revision: u64) {
    if let Some(pending) = editor.pending_frame.take()
        && pending.view == editor.view
        && pending.revision == previous_revision
    {
        frame(editor, pending.target);
    }
}

fn frame(editor: &mut Editor, target: FrameTarget) {
    let before = editor.view.clone();
    fit_contents(editor, target);
    if editor.pending_frame.is_none() {
        crate::workbench::remember_view(editor, before);
        editor.frame_request = editor.frame_request.wrapping_add(1);
    }
}

fn inspecting_capture(editor: &Editor) -> bool {
    runtime(editor) && (crate::scenario_ui::visual_active(editor) || editor.run.inspector.open)
}
fn displayed_selection(editor: &Editor, body: &Body, inspecting: bool) -> bool {
    if let Some(selected) =
        crate::workbench::design_setting_geometry::highlighted(editor, &body.address)
    {
        selected
    } else if inspecting {
        crate::run_ui::highlighted(editor, &body.address)
    } else if let Some(target) = crate::assembly_ui::surface_repick_target(editor) {
        target == &body.address
    } else if let Some(highlighted) =
        crate::assembly_ui::attachment_review_highlight(editor, &body.address)
    {
        highlighted
    } else {
        authoring_selected(editor, body)
    }
}

fn authoring_selected(editor: &Editor, body: &Body) -> bool {
    if crate::construction::selected(editor, &body.selection) {
        return true;
    }
    let Some(selected) = editor.selected() else {
        return false;
    };
    if body.address.scope == editor.occurrence
        && let Some(document) = editor.document()
        && let crate::source::Definition::Assembly(component) = document.definition()
    {
        let target = component
            .batteries
            .iter()
            .filter_map(|c| Some((&c.id, c.body.as_ref()?)))
            .chain(
                component
                    .computing
                    .iter()
                    .filter_map(|c| Some((&c.id, c.body.as_ref()?))),
            )
            .chain(component.charge_ports.iter().map(|c| (&c.id, &c.body)))
            .chain(component.imus.iter().map(|c| (&c.id, &c.body)))
            .chain(component.contact_sensors.iter().map(|c| (&c.id, &c.body)))
            .chain(
                component
                    .perception_sensors
                    .iter()
                    .map(|c| (&c.id, &c.body)),
            )
            .chain(component.lights.iter().map(|c| (&c.id, &c.body)))
            .find(|(id, _)| *id == selected)
            .map(|(_, body)| body);
        if target == Some(&body.address.object) {
            return true;
        }
    }
    let Some(graph) = editor.mechanism.graph.as_ref().or(editor.graph.as_ref()) else {
        return false;
    };
    graph.constraints.iter().any(|joint| {
        joint.address.scope == editor.occurrence
            && joint.address.object == *selected
            && (joint.a == body.address || joint.b == body.address)
    })
}

pub fn fit(editor: &mut Editor) {
    editor.system_follow = None;
    if crate::construction::shaping_active(editor) {
        frame_shape(
            editor,
            crate::workbench::design_overlay::task_rect(editor),
            true,
        );
    } else {
        frame(editor, FrameTarget::Selection);
    }
}

pub(crate) fn fit_pair(editor: &mut Editor, parts: [crate::assembly::Address; 2]) {
    fit_bodies(editor, parts.into());
}
pub(crate) fn fit_bodies(editor: &mut Editor, bodies: Vec<crate::assembly::Address>) {
    frame(editor, FrameTarget::Bodies(bodies));
}
fn fit_contents(editor: &mut Editor, mut target: FrameTarget) {
    editor.pending_frame = None;
    if matches!(target, FrameTarget::Selection)
        && let Some(pose) = crate::scene_ui::frame::selected_pose(editor)
    {
        editor.view.pivot = pose.position;
        return;
    }
    let bodies = bodies(editor);
    if matches!(target, FrameTarget::Selection)
        && bodies.is_empty()
        && editor.selected().is_none()
        && editor.construction.additional.is_empty()
        && crate::assembly_ui::surface_repick_target(editor).is_none()
        && modeling_context::visible(editor)
        && editor.document().is_some_and(|doc| {
            matches!(doc.definition(), crate::source::Definition::Assembly(assembly) if assembly.solids.is_empty())
        })
    {
        target = FrameTarget::AssemblyReference;
    }
    let Some(points) = frame_points(editor, &target, &bodies) else {
        // Keep the current view until the actual bounds are ready. A
        // camera/source/selection change cancels this deferred request.
        editor.pending_frame = Some(PendingFrame {
            view: editor.view.clone(),
            revision: editor.revision,
            target,
        });
        return;
    };
    fit_points(&mut editor.view, &points, canvas_aspect(editor.canvas));
}

fn frame_points(editor: &Editor, target: &FrameTarget, bodies: &[Body]) -> Option<Vec<Vec3>> {
    let mut points = Vec::new();
    if matches!(
        target,
        FrameTarget::AssemblyReference | FrameTarget::TemporaryReference
    ) {
        for reference in modeling_context::references(editor)
            .into_iter()
            .filter(|reference| {
                matches!(reference.target, modeling_context::Target::Assembly(_))
                    == matches!(target, FrameTarget::AssemblyReference)
            })
        {
            let prepared = reference.asset.map(AsRef::as_ref);
            if let Some((low, high)) = geometry_bounds(reference.geometry, prepared) {
                points.extend(body_corners(reference.pose, low, high));
            } else if editor.assets.is_loading() {
                return None;
            }
        }
        return Some(points);
    }
    let selected = editor.selected();
    let pick_target = crate::assembly_ui::surface_repick_target(editor);
    let inspected = inspecting_capture(editor);
    let mut filtered = bodies
        .iter()
        .filter(|b| match target {
            FrameTarget::All => true,
            FrameTarget::Bodies(parts) => parts.contains(&b.address),
            FrameTarget::System(scope) => b.address.scope.starts_with(scope),
            FrameTarget::AssemblyReference | FrameTarget::TemporaryReference => false,
            FrameTarget::Selection if inspected => {
                crate::run_ui::inspector(editor).selection.is_none()
                    || crate::run_ui::highlighted(editor, &b.address)
            }
            FrameTarget::Selection if pick_target.is_some() => pick_target == Some(&b.address),
            FrameTarget::Selection if crate::workbench::spatial::transform_available(editor) => {
                crate::workbench::spatial::highlighted(editor, &b.address)
            }
            FrameTarget::Selection => selected.is_none() || authoring_selected(editor, b),
        })
        .collect::<Vec<_>>();
    if filtered.is_empty() && matches!(target, FrameTarget::Selection) {
        filtered = bodies
            .iter()
            .filter(|body| selected.is_none() || authoring_selected(editor, body))
            .collect();
    }
    // Frame the landing as well as the authored height. Play, Step and Reset
    // must not need to move the user's camera to keep a falling box in view.
    let mut falling = BTreeSet::new();
    let whole_room = matches!(target, FrameTarget::All)
        || (matches!(target, FrameTarget::Selection)
            && selected.is_none()
            && filtered.len() == bodies.len());
    if whole_room
        && !runtime(editor)
        && editor.occurrence.is_empty()
        && let Some(root) = &editor.resolved
        && let Some(world) = &root.world
        && world.environment.ground
        && world.environment.gravity[2] < 0.
    {
        for occurrence in &root.occurrences {
            if let [id] = occurrence.path.instances.as_slice()
                && matches!(occurrence.placement, crate::source::Placement::Free)
            {
                falling.insert(id);
            }
        }
    }
    for b in filtered {
        if let Some((low, high)) = body_bounds(editor, b) {
            let corners = body_corners(b.pose, low, high);
            points.extend(corners);
            if b.address
                .scope
                .first()
                .is_some_and(|id| falling.contains(id))
            {
                points.extend(
                    corners
                        .into_iter()
                        .filter(|p| p.y > 0.)
                        .map(|p| p.with_y(0.)),
                );
            }
        } else if editor.assets.is_loading() || editor.assets.errors.is_empty() {
            return None;
        }
    }
    Some(points)
}

pub(crate) fn body_bounds(editor: &Editor, body: &Body) -> Option<([f64; 3], [f64; 3])> {
    geometry_bounds(
        &body.geometry,
        body.asset
            .as_ref()
            .and_then(|key| asset(editor, key))
            .map(AsRef::as_ref),
    )
}

fn geometry_bounds(
    geometry: &Geometry,
    prepared: Option<&crate::imported::Asset>,
) -> Option<([f64; 3], [f64; 3])> {
    if geometry.requires_preparation() {
        return prepared.map(|asset| asset.bounds);
    }
    let size = extent(geometry);
    Some((
        size.map(|value| -value * 0.5),
        size.map(|value| value * 0.5),
    ))
}

pub(crate) fn body_corners(pose: Pose, low: [f64; 3], high: [f64; 3]) -> [Vec3; 8] {
    std::array::from_fn(|corner| {
        let local = std::array::from_fn(|axis| {
            if corner & (1 << axis) == 0 {
                low[axis]
            } else {
                high[axis]
            }
        });
        camera::point(crate::mechanics::point(pose, local))
    })
}

fn projection_for(view: &camera::View) -> Projection {
    let [near, far] = view.clip_depths();
    if view.orthographic {
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::FixedVertical {
                viewport_height: view.distance * camera::VERTICAL_FACTOR,
            },
            near,
            far,
            ..OrthographicProjection::default_3d()
        })
    } else {
        Projection::Perspective(PerspectiveProjection {
            fov: std::f32::consts::FRAC_PI_4,
            near,
            far,
            ..default()
        })
    }
}

fn fit_points(view: &mut camera::View, points: &[Vec3], aspect: f32) {
    let low = points
        .iter()
        .copied()
        .fold(Vec3::splat(f32::INFINITY), Vec3::min);
    let high = points
        .iter()
        .copied()
        .fold(Vec3::splat(f32::NEG_INFINITY), Vec3::max);
    if low.is_finite() && high.is_finite() {
        let center = (low + high) * 0.5;
        // Normalize translation/distance before deriving orientation, so repeated Frame
        // requests do not accumulate looking-at roundoff from the previous fitted view.
        let mut direction = view.clone();
        direction.pivot = [0.; 3];
        direction.distance = 1.;
        let orientation = direction.transform().rotation;
        let inverse = orientation.inverse();
        // Fit oriented geometry to the actual projection, leaving an 11% border per side.
        // A bounding sphere around every thin body otherwise adds substantial empty space.
        let size = Vec2::new(aspect, 1.) * (camera::VERTICAL_FACTOR * 0.5 * 0.78);
        let distance = points.iter().fold(camera::MIN_DISTANCE, |distance, point| {
            let point = inverse * (*point - center);
            let transverse = (point.truncate().abs() / size).max_element();
            let required = if view.orthographic {
                transverse.max(point.z.abs() / 99.)
            } else {
                (transverse + point.z).max(point.z + camera::MIN_DISTANCE)
            };
            distance.max(required)
        });
        view.distance = distance.clamp(camera::MIN_DISTANCE, 100000.);
        view.pivot = camera::canonical(center);
    }
}

fn solid_material(color: [f64; 4]) -> StandardMaterial {
    let [red, green, blue, alpha] = color.map(|channel| channel as f32);
    StandardMaterial {
        base_color: Color::srgba(red, green, blue, alpha),
        alpha_mode: if alpha < 1. {
            AlphaMode::Blend
        } else {
            AlphaMode::Opaque
        },
        perceptual_roughness: 0.7,
        ..default()
    }
}

fn inspection_coloring(editor: &Editor) -> Option<camera::SurfaceStyle> {
    (matches!(
        editor.view.surface_style,
        camera::SurfaceStyle::ColorByComponent | camera::SurfaceStyle::ColorBySolid
    ) && crate::workbench::activity::design_active(editor)
        && !runtime(editor)
        && editor.construction.placing.is_none()
        && crate::assembly_ui::placement_child(editor).is_none()
        && crate::workbench::spatial::preview_graph(editor).is_none())
    .then_some(editor.view.surface_style)
}

pub(crate) fn component_browser_colors(
    editor: &Editor,
) -> Option<BTreeMap<Vec<InstanceId>, [f64; 4]>> {
    (inspection_coloring(editor) == Some(camera::SurfaceStyle::ColorByComponent))
        .then(|| component_colors(editor, &[]))
}

fn component_colors(editor: &Editor, visible: &[Body]) -> BTreeMap<Vec<InstanceId>, [f64; 4]> {
    let scopes: BTreeSet<_> = editor
        .graph
        .iter()
        .flat_map(|graph| graph.bodies.keys().map(|address| &address.scope))
        .chain(visible.iter().map(|body| &body.address.scope))
        .collect();
    scopes
        .into_iter()
        .enumerate()
        .map(|(index, scope)| (scope.clone(), palette::component(index)))
        .collect()
}

fn solid_colors(editor: &Editor, visible: &[Body]) -> BTreeMap<crate::assembly::Address, [f64; 4]> {
    let addresses: BTreeSet<_> = editor
        .graph
        .iter()
        .flat_map(|graph| graph.bodies.keys())
        .chain(visible.iter().map(|body| &body.address))
        .collect();
    addresses
        .into_iter()
        .enumerate()
        .map(|(index, address)| (address.clone(), palette::component(index)))
        .collect()
}

fn section_surface(
    cut: Option<&mut section::Cut>,
    mesh: &Handle<Mesh>,
    meshes: &mut Assets<Mesh>,
) -> Option<Handle<Mesh>> {
    let surface = cut.zip(meshes.get(mesh)).map(|(cut, mesh)| cut.clip(mesh));
    match surface {
        None | Some(section::Surface::Whole) => Some(mesh.clone()),
        Some(section::Surface::Clipped(clipped)) => Some(meshes.add(*clipped)),
        Some(section::Surface::Hidden) => None,
    }
}

fn section_cap(
    cut: Option<section::Cut>,
    body_index: usize,
    transform: Transform,
    solid_color: Option<[f64; 4]>,
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) {
    if let Some(cap) = cut.and_then(section::Cut::finish) {
        let [red, green, blue] = solid_color.map_or_else(
            || [0.94, 0.61, 0.21],
            |[red, green, blue, _]| [red as f32, green as f32, blue as f32],
        );
        let material = StandardMaterial {
            base_color: Color::srgb(red, green, blue),
            unlit: true,
            ..default()
        };
        commands.spawn((
            PreviewBody,
            SectionCap(body_index),
            Mesh3d(meshes.add(cap)),
            MeshMaterial3d(materials.add(material)),
            transform,
            bevy::light::NotShadowCaster,
        ));
    }
}

pub fn project(
    mut commands: Commands,
    editor: Res<Editor>,
    mut cache: ResMut<ProjectionCache>,
    mut old: ProjectedEntities<'_, '_>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let coloring = inspection_coloring(&editor);
    let section_active = section::active(&editor);
    let section_projection = section::projection(&editor);
    if cache.revision == Some(editor.revision)
        && cache.collision_visible == editor.view.collisions
        && cache.inspection_coloring == coloring
        && cache.section_active == section_active
        && cache.section == section_projection
    {
        return;
    }
    cache.revision = Some(editor.revision);
    let captured = runtime(&editor) && editor.displayed_run().observation.is_some();
    let motion = captured
        && editor.active.is_some()
        && editor.construction.placing.is_none()
        && !section_active
        && coloring.is_none();
    if motion && cache.collision_visible == editor.view.collisions && cache.update_poses(&editor) {
        for (_, index, mut transform) in &mut old {
            let Some(index) = index else { continue };
            let body = &cache.bodies[index.0];
            transform.set_if_neq(body.transform());
        }
        return;
    }
    cache.inspection_coloring = coloring;
    cache.section_active = section_active;
    cache.section = section_projection;
    for entity in cache.reference_entities.drain(..) {
        commands.entity(entity).despawn();
    }
    cache.capture = if motion {
        let run = editor.displayed_run();
        run.prepared
            .as_ref()
            .zip(run.observation.as_ref())
            // A newly spawned body may arrive before its first pose. Do not
            // treat the partial projection as the complete model.
            .filter(|(_, observation)| {
                observation
                    .runtime_bodies
                    .keys()
                    .all(|id| observation.poses.contains_key(id))
            })
            .map(|(prepared, observation)| CapturedModel {
                prepared: Arc::downgrade(prepared),
                scope: visible_scope(&editor).to_vec(),
                spawned: observation.runtime_bodies.clone(),
            })
    } else {
        None
    };
    for (entity, _, _) in &old {
        commands.entity(entity).despawn();
    }
    let preview = bodies(&editor);
    let components = (coloring == Some(camera::SurfaceStyle::ColorByComponent))
        .then(|| component_colors(&editor, &preview));
    let solids = (coloring == Some(camera::SurfaceStyle::ColorBySolid))
        .then(|| solid_colors(&editor, &preview));
    for (body_index, body) in preview.iter().enumerate() {
        let transform = body.transform();
        let solid_color = solids
            .as_ref()
            .and_then(|colors| colors.get(&body.address))
            .copied();
        let inspection_color = solid_color
            .or_else(|| {
                components
                    .as_ref()
                    .and_then(|colors| colors.get(&body.address.scope))
                    .copied()
            })
            .map(|[r, g, b, _]| [r, g, b, body.color[3]]);
        let prepared = body.asset.as_ref().and_then(|k| asset(editor.as_ref(), k));
        let geometry = &body.geometry;
        let Some(mesh) = mesh(geometry) else {
            let Some(asset) = prepared else {
                continue;
            };
            let gpu = cache
                .gpu
                .get(asset, &mut meshes, &mut materials, &mut images);
            let uniform = body
                .solid_color
                .then(|| materials.add(solid_material(inspection_color.unwrap_or(body.color))));
            let recolor = inspection_color
                .map(|[r, g, b, _]| [r, g, b])
                .or(body.import_color);
            if recolor.is_some() {
                gpu.prepare_inspection(asset, &mut meshes, &mut images);
            }
            let inspection = gpu.inspection.as_ref().filter(|_| recolor.is_some());
            let mesh = inspection.map_or(&gpu.meshes, |view| &view.meshes);
            let (low, high) = asset.bounds;
            let span = (bevy::math::DVec3::from_array(high) - bevy::math::DVec3::from_array(low))
                .max_element();
            let mut cut = section_projection.map(|plane| plane.cut(transform, span));
            let colors = inspection.zip(recolor).filter(|_| uniform.is_none()).map(
                |(inspection, [r, g, b])| {
                    inspection
                        .materials
                        .iter()
                        .zip(&gpu.materials)
                        .map(|(neutral, source)| {
                            let mut display = if inspection_color.is_some() {
                                neutral.clone()
                            } else {
                                materials
                                    .get(source)
                                    .expect("live imported material")
                                    .clone()
                            };
                            display.base_color_texture = neutral.base_color_texture.clone();
                            display.base_color = Color::srgba(
                                r as f32,
                                g as f32,
                                b as f32,
                                neutral.base_color.alpha(),
                            );
                            materials.add(display)
                        })
                        .collect::<Vec<_>>()
                },
            );
            let has_emitter = lighting::body_assembly(&editor, &body.address, captured)
                .is_some_and(|system| {
                    system
                        .lights
                        .iter()
                        .any(|light| light.body == body.address.object && light.beam.is_some())
                });
            let mut outline = outlines::Outline::from_asset(asset)
                .and_then(|outline| outline.sectioned(cut.as_ref()));
            for (index, p) in asset.primitives.iter().enumerate() {
                let Some(handle) = section_surface(cut.as_mut(), &mesh[index], &mut meshes) else {
                    continue;
                };
                let material = uniform
                    .as_ref()
                    .or_else(|| colors.as_ref().map(|colors| &colors[p.material]))
                    .unwrap_or(&gpu.materials[p.material]);
                let mut surface = commands.spawn((
                    PreviewBody,
                    ProjectedBody(body_index),
                    Mesh3d(handle),
                    selection::SurfaceMaterial::new(material.clone()),
                    MeshMaterial3d(material.clone()),
                    transform,
                ));
                if let Some(outline) = outline.take() {
                    surface.insert(outline);
                }
                // The emitter's angular profile already accounts for its lens. A blended
                // cover around the source must not turn into an opaque shell in the shadow map.
                if has_emitter && asset.materials[p.material].alpha == crate::imported::Alpha::Blend
                {
                    surface.insert(bevy::light::NotShadowCaster);
                }
            }
            section_cap(
                cut,
                body_index,
                transform,
                solid_color,
                &mut commands,
                &mut meshes,
                &mut materials,
            );
            continue;
        };
        let span = extent(geometry).into_iter().fold(0., f64::max);
        let mut cut = section_projection.map(|plane| plane.cut(transform, span));
        let mesh = match cut.as_mut().map(|cut| cut.clip(&mesh)) {
            None | Some(section::Surface::Whole) => mesh,
            Some(section::Surface::Clipped(mesh)) => *mesh,
            Some(section::Surface::Hidden) => continue,
        };
        let material = materials.add(solid_material(inspection_color.unwrap_or(body.color)));
        let mut surface = commands.spawn((
            PreviewBody,
            ProjectedBody(body_index),
            Mesh3d(meshes.add(mesh)),
            selection::SurfaceMaterial::new(material.clone()),
            MeshMaterial3d(material),
            transform,
        ));
        if let Some(outline) = outlines::Outline::primitive(geometry)
            .and_then(|outline| outline.sectioned(cut.as_ref()))
        {
            surface.insert(outline);
        }
        section_cap(
            cut,
            body_index,
            transform,
            solid_color,
            &mut commands,
            &mut meshes,
            &mut materials,
        );
    }
    let references = if section_active {
        Vec::new()
    } else {
        modeling_context::references(&editor)
    };
    for reference in references {
        let (handle, color, unlit) = match &reference.target {
            modeling_context::Target::Assembly(_) => (
                &mut cache.reference_materials.assembly,
                palette::ASSEMBLY_REFERENCE,
                false,
            ),
            modeling_context::Target::Temporary { .. } => (
                &mut cache.reference_materials.temporary,
                palette::TEMPORARY_REFERENCE,
                true,
            ),
        };
        let material = reference_material(handle, &mut materials, color, unlit);
        let handles = if let Some(mesh) = mesh(reference.geometry) {
            vec![meshes.add(mesh)]
        } else if let Some(asset) = reference.asset {
            cache
                .gpu
                .get(asset, &mut meshes, &mut materials, &mut images)
                .meshes
                .clone()
        } else {
            continue;
        };
        let transform = Transform::from_translation(camera::point(reference.pose.position))
            .with_rotation(camera::rotation(reference.pose.rotation));
        cache
            .reference_entities
            .extend(handles.into_iter().map(|mesh| {
                commands
                    .spawn((
                        Mesh3d(mesh),
                        MeshMaterial3d(material.clone()),
                        transform,
                        bevy::light::NotShadowCaster,
                    ))
                    .id()
            }));
    }
    cache.collision_visible = editor.view.collisions;
    if editor.view.collisions {
        cache
            .collision_edges
            .retain(|address, _| preview.iter().any(|b| &b.address == address));
        for body in preview.iter() {
            let Some(solid) = collision_solid(&editor, body) else {
                continue;
            };
            let asset = body
                .asset
                .as_ref()
                .and_then(|key| asset(&editor, key))
                .map(|a| a.cache_key);
            if cache
                .collision_edges
                .get(&body.address)
                .is_some_and(|guide| guide.solid == *solid && guide.asset == asset)
            {
                continue;
            }
            cache.collision_edges.insert(
                body.address.clone(),
                CollisionGuide {
                    solid: solid.clone(),
                    asset,
                    edges: collision_edges(&editor, body),
                },
            );
        }
    } else {
        cache.collision_edges.clear();
    }
    cache.bodies = preview;
    let live = live_asset_keys(&editor);
    cache
        .gpu
        .retain(&live, &mut meshes, &mut materials, &mut images);
}
/// Draw the existing qualified physics shapes, never a visual-mesh or bounds substitute.
fn collision_solid<'a>(editor: &'a Editor, body: &Body) -> Option<&'a crate::source::Solid> {
    if !runtime(editor)
        && body.address.scope == editor.occurrence
        && let Some(product) = crate::construction::shape_preview(editor)
        && body.address.object == product.solid.id
    {
        return Some(&product.solid);
    }
    let graph = if runtime(editor) {
        editor.displayed_run().prepared.as_ref().map(|p| &p.graph)
    } else {
        editor
            .spatial
            .preview
            .as_ref()
            .or(editor.construction.graph.as_ref())
            .or(editor.mechanism.graph.as_ref())
            .or(editor.graph.as_ref())
    };
    graph
        .and_then(|g| g.bodies.get(&body.address))
        .map(|b| &b.solid)
}
fn collision_edges(editor: &Editor, body: &Body) -> Vec<[[f64; 3]; 2]> {
    use rapier3d::parry::shape::TypedShape;
    let Some(solid) = collision_solid(editor, body) else {
        return Vec::new();
    };
    let asset = body.asset.as_ref().and_then(|key| asset(editor, key));
    let Ok((parts, _)) = crate::mechanics::collision_parts(solid, asset.map(AsRef::as_ref)) else {
        return Vec::new();
    };
    let mut edges = Vec::new();
    for part in parts {
        let (points, indices) = match part.shape.as_typed_shape() {
            TypedShape::Cuboid(shape) => shape.to_outline(),
            TypedShape::Ball(shape) => shape.to_outline(24),
            TypedShape::Capsule(shape) => shape.to_outline(24),
            TypedShape::Cylinder(shape) => shape.to_outline(24),
            TypedShape::ConvexPolyhedron(shape) => {
                let (points, triangles) = shape.to_trimesh();
                let mut edges = BTreeSet::new();
                for [a, b, c] in triangles {
                    for [a, b] in [[a, b], [b, c], [c, a]] {
                        edges.insert([a.min(b), a.max(b)]);
                    }
                }
                (points, edges.into_iter().collect())
            }
            _ => continue,
        };
        edges.extend(
            indices
                .into_iter()
                .map(|pair| pair.map(|i| (part.pose * points[i as usize]).to_array())),
        );
    }
    edges
}

fn selected_capability(editor: &Editor, body: &Body, id: &ObjectId) -> bool {
    if runtime(editor) {
        match &crate::run_ui::inspector(editor).selection {
            Some(
                crate::run_ui::Selection::Imu(address)
                | crate::run_ui::Selection::ChargePort(address),
            ) => address.scope == body.address.scope && &address.object == id,
            _ => false,
        }
    } else {
        body.address.scope == editor.occurrence && editor.selected() == Some(id)
    }
}
#[derive(PartialEq)]
pub struct CameraSettings {
    view: camera::View,
    rect: bevy_egui::egui::Rect,
    scale: f32,
    size: UVec2,
}

#[derive(Default)]
pub struct CameraState {
    settings: Option<CameraSettings>,
}

pub(crate) fn canvas_viewport(
    rect: bevy_egui::egui::Rect,
    scale: f32,
    window: UVec2,
) -> Option<Viewport> {
    if !rect.is_positive() || !rect.is_finite() || !scale.is_finite() || scale <= 0. {
        return None;
    }
    let position = UVec2::new(
        (rect.min.x * scale).max(0.) as u32,
        (rect.min.y * scale).max(0.) as u32,
    );
    if position.x >= window.x || position.y >= window.y {
        return None;
    }
    let maximum = UVec2::new(
        (rect.max.x * scale).max(0.) as u32,
        (rect.max.y * scale).max(0.) as u32,
    )
    .min(window);
    if maximum.x <= position.x || maximum.y <= position.y {
        return None;
    }
    Some(Viewport {
        physical_position: position,
        physical_size: maximum - position,
        ..default()
    })
}

pub fn update_camera(
    editor: Res<Editor>,
    cache: Res<ProjectionCache>,
    mut cameras: Query<
        (
            &mut Camera,
            &mut Transform,
            &mut Projection,
            &mut DistanceFog,
            &mut ClusterConfig,
        ),
        With<SceneCamera>,
    >,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    zoom: Query<&bevy_egui::EguiZoomFactor, With<bevy_egui::PrimaryEguiContext>>,
    mut gizmos: Gizmos,
    mut state: Local<CameraState>,
) {
    let Ok(window) = windows.single() else {
        return;
    };
    let rect = editor.canvas;
    let scale = window.scale_factor() * zoom.single().map_or(1., |z| z.zoom_factor);
    let settings = CameraSettings {
        view: editor.view.clone(),
        rect,
        scale,
        size: UVec2::new(window.physical_width(), window.physical_height()),
    };
    if state.settings.as_ref() != Some(&settings) {
        for (mut camera, mut transform, mut projection, mut fog, mut clusters) in &mut cameras {
            // View-scale depth treatment affects rendered guides, never physical illumination or sensors.
            fog.falloff = FogFalloff::Linear {
                start: editor.view.distance * 1.3,
                end: editor.view.distance * 10.,
            };
            *transform = editor.view.transform();
            // Bevy's five-metre first slice collapses the remaining slices in a desktop-scale
            // scene. Scale that slice with the framing so sub-metre emitters remain visible.
            if let ClusterConfig::FixedZ { z_config, .. } = &mut *clusters {
                z_config.first_slice_depth = (editor.view.distance * 0.2).clamp(1e-6, 5.);
            }
            *projection = projection_for(&editor.view);
            let viewport = canvas_viewport(rect, scale, settings.size);
            camera.is_active = viewport.is_some() && crate::workbench::has_model_viewport(&editor);
            camera.viewport = viewport;
        }
        state.settings = Some(settings);
    }
    let captured = runtime(&editor);
    let inspecting = inspecting_capture(&editor);
    let observation = captured
        .then(|| editor.displayed_run().observation.as_deref())
        .flatten();
    let mark_size = f64::from(editor.view.distance) * 0.016;
    if editor.view.sensor_rays
        && let Some((prepared, obs)) = editor.displayed_run().prepared.as_ref().zip(observation)
    {
        for (id, sample) in &obs.powered.perception {
            if sample.validity != phoxal::physical::Validity::Fresh {
                continue;
            }
            let Some(phoxal::driver::SampleValue::Range(scan)) = sample.value.as_ref() else {
                continue;
            };
            let Some(sensor) = prepared
                .graph
                .assembly(&id.scope)
                .and_then(|a| a.perception_sensors.iter().find(|s| s.id == id.object))
            else {
                continue;
            };
            let body = crate::assembly::Address {
                scope: id.scope.clone(),
                object: sensor.body.clone(),
            };
            let Some(pose) = obs.poses.get(&body) else {
                continue;
            };
            let frame = crate::mechanics::rigid(*pose) * crate::mechanics::rigid(sensor.pose);
            for (index, hit) in scan
                .returns
                .iter()
                .enumerate()
                .step_by(scan.returns.len().div_ceil(256).max(1))
            {
                let angle = scan.first_angle.0 + index as f64 * scan.angle_step.0;
                let (sin, cos) = angle.sin_cos();
                let direction = frame.rotation * rapier3d::prelude::Vector::new(sin, 0., cos);
                let end =
                    frame.translation + direction * hit.map_or(sensor.max_m, |distance| distance.0);
                let color = if hit.is_some() {
                    Color::srgb(0.82, 0.65, 1.)
                } else {
                    Color::srgb(0.46, 0.36, 0.64)
                };
                gizmos.line(
                    camera::point(frame.translation.to_array()),
                    camera::point(end.to_array()),
                    color,
                );
            }
        }
    }
    if editor.view.contact_marks
        && let Some(snapshot) =
            observation.and_then(|observation| observation.contact_snapshot.as_ref())
    {
        for mark in &snapshot.pairs {
            let origin = camera::point(mark.representative_point);
            let end = camera::point(std::array::from_fn(|axis| {
                mark.representative_point[axis] + mark.representative_normal[axis] * mark_size
            }));
            let color = Color::srgb(0.31, 0.86, 0.94);
            gizmos.line(origin, end, color);
            gizmos.sphere(
                Isometry3d::from_translation(origin),
                (mark_size * 0.11) as f32,
                color,
            );
        }
    }
    let section_active = section::active(&editor);
    let displayed = if section_active {
        &[][..]
    } else {
        cache.bodies.as_slice()
    };
    let lens = if captured {
        crate::run_ui::inspector(&editor).lens.as_deref()
    } else {
        crate::assembly_ui::placement_lens(&editor)
    };
    if let Some(lens) = lens {
        lens.draw(
            &mut gizmos,
            displayed,
            f64::from(editor.view.distance) * 0.20,
        );
    }
    for body in displayed {
        if editor.view.collisions
            && let Some(edges) = cache.collision_edges.get(&body.address)
        {
            for [a, b] in &edges.edges {
                gizmos.line(
                    camera::point(crate::mechanics::point(body.pose, *a)),
                    camera::point(crate::mechanics::point(body.pose, *b)),
                    Color::srgb(1., 0.65, 0.2),
                );
            }
        }
        if editor.view.mass_centers
            && displayed_selection(&editor, body, inspecting)
            && let Some(state) =
                observation.and_then(|observation| observation.bodies.get(&body.address))
        {
            let center = camera::point(crate::mechanics::point(body.pose, state.center_of_mass));
            gizmos.sphere(
                Isometry3d::from_translation(center),
                (mark_size * 0.3) as f32,
                Color::srgb(0.91, 0.86, 0.3),
            );
        }
        let Some(component) = lighting::body_assembly(&editor, &body.address, captured) else {
            continue;
        };
        lighting::lights_on_body(
            component,
            &body.address,
            observation,
            |_, pose, rgb, beam, on| {
                if beam.is_some() {
                    return;
                }
                let [r, g, b] = if on {
                    rgb.map(|v| v as f32)
                } else {
                    [0.16, 0.18, 0.2]
                };
                let frame = crate::mechanics::compose(body.pose, pose);
                let color = Color::srgb(r, g, b);
                let point = |segment| {
                    let angle = segment as f64 * std::f64::consts::TAU / 24.;
                    camera::point(crate::mechanics::point(
                        frame,
                        [0.008 * angle.cos(), 0.008 * angle.sin(), 0.],
                    ))
                };
                let center = camera::point(frame.position);
                for segment in 0..24 {
                    gizmos.line(point(segment), point(segment + 1), color);
                    if on {
                        gizmos.line(center, point(segment), color);
                    }
                }
            },
        );
        if editor.view.capability_frames {
            for port in component.charge_ports.iter().filter(|p| {
                p.body == body.address.object && selected_capability(&editor, body, &p.id)
            }) {
                let frame = crate::mechanics::compose(body.pose, port.pose);
                let color = if port.role == crate::source::ChargeRole::Source {
                    Color::srgb(1., 0.6, 0.14)
                } else {
                    Color::srgb(0.1, 0.95, 0.78)
                };
                gizmos.line(
                    camera::point(frame.position),
                    camera::point(crate::mechanics::point(frame, [0., 0., port.reach])),
                    color,
                );
                for segment in 0..32 {
                    let point = |n| {
                        let angle = n as f64 * std::f64::consts::TAU / 32.;
                        crate::mechanics::point(
                            frame,
                            [port.reach * angle.cos(), port.reach * angle.sin(), 0.],
                        )
                    };
                    gizmos.line(
                        camera::point(point(segment)),
                        camera::point(point(segment + 1)),
                        color,
                    );
                }
            }
            for sensor in component.imus.iter().filter(|s| {
                s.body == body.address.object && selected_capability(&editor, body, &s.id)
            }) {
                let frame = crate::mechanics::compose(body.pose, sensor.pose);
                for (axis, color) in [
                    ([0.06, 0., 0.], Color::srgb(1., 0.25, 0.25)),
                    ([0., 0.06, 0.], Color::srgb(0.25, 1., 0.25)),
                    ([0., 0., 0.06], Color::srgb(0.25, 0.5, 1.)),
                ] {
                    gizmos.line(
                        camera::point(frame.position),
                        camera::point(crate::mechanics::point(frame, axis)),
                        color,
                    );
                }
            }
        }
    }

    let captured_ground = captured_ground(&editor);
    let grid_visible = editor.view.grid_visible(captured_ground);
    let axes_visible = editor.view.axes_visible(captured_ground);
    if grid_visible || axes_visible {
        grid::draw(
            &mut gizmos,
            &editor.view,
            f64::from(rect.width() / rect.height().max(1.)),
            grid_visible.then_some(
                f32::from(editor.preferences.view_defaults.grid_intensity.min(100)) / 50.,
            ),
            axes_visible,
            if section_active { 0.30 } else { 1. },
        );
    }
}

#[derive(Clone)]
pub struct SurfaceHit {
    pub body: crate::assembly::Address,
    pub id: ObjectId,
    pub position: [f64; 3],
    pub normal: [f64; 3],
}
fn reference_hit<'a>(
    editor: &'a Editor,
    ray: &Ray,
    range: f64,
) -> Option<(f64, modeling_context::Reference<'a>)> {
    modeling_context::references(editor)
        .into_iter()
        .filter_map(|reference| {
            let hit = cast_surface(
                reference.geometry,
                reference.asset.map(AsRef::as_ref),
                reference.pose,
                ray,
                range,
            )?;
            Some((hit.time_of_impact, reference))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

fn surface_ray(editor: &Editor, cursor: bevy_egui::egui::Pos2) -> Option<(Ray, f64)> {
    let (origin, direction) = editor.view.ray(editor.canvas, cursor);
    let (_, forward) = editor.view.ray(editor.canvas, editor.canvas.center());
    let range = f64::from(editor.view.clip_depths()[1]) / f64::from(direction.dot(forward));
    (range.is_finite() && range > 0.).then(|| {
        (
            Ray::new(
                Vector::from_array(camera::canonical(origin)),
                Vector::from_array(camera::canonical(direction)),
            ),
            range,
        )
    })
}

/// Frozen geometry and ray for one visible Solid in the active assembly frame.
pub(crate) struct AlignmentSurface {
    pub(crate) body: crate::assembly::Address,
    pub(crate) selection: ObjectId,
    geometry: Geometry,
    pose: Pose,
    prepared: Option<Arc<crate::imported::Asset>>,
    origin: [f64; 3],
    direction: [f64; 3],
    range: f64,
}

impl AlignmentSurface {
    pub(crate) fn plane(self) -> crate::preparation::Job<crate::assets::PlanarFace> {
        crate::preparation::Job::spawn(move |cancel| {
            crate::assets::planar_face(
                &self.geometry,
                self.prepared.as_deref(),
                self.pose,
                self.origin,
                self.direction,
                self.range,
                &cancel,
            )
        })
    }

    pub(crate) fn point(self) -> crate::preparation::Job<[f64; 3]> {
        crate::preparation::Job::spawn(move |cancel| {
            crate::assets::pick_surface_point(
                &self.geometry,
                self.prepared.as_deref(),
                self.pose,
                self.origin,
                self.direction,
                self.range,
                &cancel,
            )
        })
    }
}

pub(crate) fn alignment_surface(
    editor: &Editor,
    cursor: bevy_egui::egui::Pos2,
) -> Result<Option<AlignmentSurface>, String> {
    if !editor.canvas.contains(cursor) {
        return Err("Choose a visible Solid in the active assembly.".into());
    }
    let (ray, range) = surface_ray(editor, cursor).ok_or("The viewport ray is unavailable.")?;
    let origin = ray.origin.to_array();
    let direction = ray.dir.to_array();
    Ok(bodies(editor)
        .into_iter()
        .filter_map(|body| {
            let prepared = body.asset.as_ref().and_then(|key| asset(editor, key));
            let hit = cast_surface(
                &body.geometry,
                prepared.map(AsRef::as_ref),
                body.pose,
                &ray,
                range,
            )?;
            Some((hit.time_of_impact, body, prepared))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, body, prepared)| AlignmentSurface {
            body: body.address,
            selection: body.selection,
            geometry: body.geometry,
            pose: body.pose,
            prepared: prepared.cloned(),
            origin,
            direction,
            range,
        }))
}

pub fn surface(editor: &Editor, position: bevy_egui::egui::Pos2) -> Option<SurfaceHit> {
    surface_among(editor, position, &bodies(editor))
}

pub(crate) fn surface_among(
    editor: &Editor,
    position: bevy_egui::egui::Pos2,
    bodies: &[Body],
) -> Option<SurfaceHit> {
    let (origin, direction) = editor.view.ray(editor.canvas, position);
    let origin = Vector::from_array(camera::canonical(origin));
    let direction = Vector::from_array(camera::canonical(direction));
    let ray = Ray::new(origin, direction);
    let mut nearest: Option<(f64, SurfaceHit)> = None;
    for body in bodies {
        if editor
            .construction
            .placing
            .as_ref()
            .is_some_and(|s| s.id == body.selection)
        {
            continue;
        }
        let prepared = body
            .asset
            .as_ref()
            .and_then(|key| asset(editor, key))
            .map(AsRef::as_ref);
        if let Some(hit) = cast_surface(&body.geometry, prepared, body.pose, &ray, f64::INFINITY)
            && nearest
                .as_ref()
                .is_none_or(|(t, _)| hit.time_of_impact < *t)
        {
            nearest = Some((
                hit.time_of_impact,
                SurfaceHit {
                    body: body.address.clone(),
                    id: body.selection.clone(),
                    position: (origin + direction * hit.time_of_impact).to_array(),
                    normal: hit.normal.to_array(),
                },
            ));
        }
    }
    nearest.map(|(_, hit)| hit)
}

fn cast_surface(
    geometry: &Geometry,
    prepared: Option<&crate::imported::Asset>,
    pose: Pose,
    ray: &Ray,
    range: f64,
) -> Option<RayIntersection> {
    let pose = crate::mechanics::rigid(pose);
    if let Ok((shape, local)) = crate::mechanics::primitive(geometry) {
        return shape.cast_ray_and_get_normal(&(pose * local), ray, range, false);
    }
    let prepared = prepared?;
    let local = ray.inverse_transform_by(&pose);
    let hit = prepared.trace(&local, range, crate::imported::SurfaceSample::Geometry)?;
    Some(RayIntersection::new(
        hit.distance,
        pose.rotation * hit.normal,
        rapier3d::parry::shape::FeatureId::Unknown,
    ))
}

pub fn pick(editor: &Editor, position: bevy_egui::egui::Pos2) -> Option<ObjectId> {
    surface(editor, position).map(|h| h.id)
}

/// Conservative screen bounds of the same authored/captured geometry used by picking and rendering.
pub(crate) fn projected_bounds(editor: &Editor, body: &Body) -> Option<bevy_egui::egui::Rect> {
    projected_pose_bounds(editor, body.pose, body_bounds(editor, body)?)
}

/// Project local bounds through a pose in the authored occurrence coordinate system.
pub(crate) fn projected_pose_bounds(
    editor: &Editor,
    pose: Pose,
    (low, high): ([f64; 3], [f64; 3]),
) -> Option<bevy_egui::egui::Rect> {
    use bevy_egui::egui::Rect;
    let mut bounds = Rect::NOTHING;
    for corner in 0..8 {
        let local = std::array::from_fn(|axis| {
            if corner & (1 << axis) == 0 {
                low[axis]
            } else {
                high[axis]
            }
        });
        if let Some(point) = crate::workbench::spatial::project(
            editor,
            bevy::math::DVec3::from_array(crate::mechanics::point(pose, local)),
        ) {
            bounds.extend_with(point);
        }
    }
    (bounds.is_finite() && bounds.is_positive()).then_some(bounds)
}

fn asset<'a>(
    editor: &'a Editor,
    key: &crate::assets::Key,
) -> Option<&'a std::sync::Arc<crate::imported::Asset>> {
    if runtime(editor) {
        editor.displayed_run().prepared.as_ref()?.assets.get(key)
    } else {
        editor
            .construction
            .prepared_preview()
            .filter(|(preview, _)| *preview == key)
            .map(|(_, asset)| asset)
            .or_else(|| {
                crate::assembly_ui::placement_assets(editor).and_then(|assets| assets.get(key))
            })
            .or_else(|| editor.assets.ready.get(key))
    }
}

fn live_asset_keys(editor: &Editor) -> BTreeSet<[u8; 32]> {
    editor
        .assets
        .ready
        .values()
        .chain(
            crate::assembly_ui::placement_assets(editor)
                .into_iter()
                .flat_map(|assets| assets.values()),
        )
        .chain(modeling_context::temporary_assets(editor))
        .chain(
            editor
                .construction
                .prepared_preview()
                .map(|(_, asset)| asset),
        )
        .chain(
            editor
                .displayed_run()
                .prepared
                .iter()
                .flat_map(|capture| capture.assets.values()),
        )
        .map(|asset| asset.cache_key)
        .collect()
}

/// A small renderer-owned sky gradient. This is presentation, never authored illumination or sensor data.
fn workbench_sky(backdrop: &palette::Backdrop) -> Image {
    use bevy::{
        asset::RenderAssetUsages,
        render::render_resource::{
            Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
        },
    };
    let side = 32u32;
    let mut pixels = Vec::with_capacity((side * side * 6 * 4) as usize);
    for face in 0..6 {
        for y in 0..side {
            for x in 0..side {
                let u = 2. * (x as f32 + 0.5) / side as f32 - 1.;
                let v = 2. * (y as f32 + 0.5) / side as f32 - 1.;
                let direction = match face {
                    0 => Vec3::new(1., -v, -u),
                    1 => Vec3::new(-1., -v, u),
                    2 => Vec3::new(u, 1., v),
                    3 => Vec3::new(u, -1., -v),
                    4 => Vec3::new(u, -v, 1.),
                    _ => Vec3::new(-u, -v, -1.),
                }
                .normalize();
                let blend = (direction.y * 0.5 + 0.5).clamp(0., 1.);
                for (bottom, top) in backdrop.sky_bottom.into_iter().zip(backdrop.sky_top) {
                    pixels.push((bottom + (top - bottom) * blend) as u8);
                }
                pixels.push(255);
            }
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 6,
        },
        TextureDimension::D2,
        pixels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::Cube),
        ..default()
    });
    image
}

#[cfg(test)]
mod qualification {
    use super::*;
    use bevy_egui::egui;

    #[test]
    fn design_section_caps_have_no_model_identity_and_closing_restores_the_projection() {
        let folder = tempfile::tempdir().unwrap();
        let component = folder.path().join("part.component.xml");
        let source = r#"<component schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi">
  <solid id="body" geometry="box" size="0.1 0.1 0.1"/>
  <primary body="body"/>
</component>"#;
        std::fs::write(&component, source).unwrap();
        let system = folder.path().join("system.xml");
        std::fs::write(
            &system,
            r#"<system schema="1" uid="uid://gizdemrsgizdemrsgizdemrsgi">
  <include id="left" ownership="owned" path="part.component.xml"/>
  <include id="right" ownership="owned" path="part.component.xml" position="0.22 0 0"/>
  <primary child="left"/>
</system>"#,
        )
        .unwrap();
        for owner in [&component, &system] {
            let editor = Editor::testing(crate::documents::DocumentSession::open(owner).unwrap());
            let digest = editor.authoring_digest().unwrap();
            let body_count = bodies(&editor).len();
            let mut app = App::new();
            app.insert_resource(editor)
                .init_resource::<ProjectionCache>()
                .init_resource::<Assets<Mesh>>()
                .init_resource::<Assets<StandardMaterial>>()
                .init_resource::<Assets<Image>>()
                .add_systems(Update, project);
            let projection = |app: &mut App| {
                let world = app.world_mut();
                let mut query = world.query_filtered::<Option<&ProjectedBody>, With<PreviewBody>>();
                query.iter(world).fold((0, 0), |(bodies, caps), identity| {
                    if identity.is_some() {
                        (bodies + 1, caps)
                    } else {
                        (bodies, caps + 1)
                    }
                })
            };
            app.update();
            assert_eq!(projection(&mut app), (body_count, 0));
            section::begin(&mut app.world_mut().resource_mut::<Editor>());
            app.update();
            assert_eq!(projection(&mut app), (body_count, body_count));
            let ctx = crate::ui_qualification::context();
            let original_plane = section::projection(app.world().resource::<Editor>()).unwrap();
            crate::ui_qualification::click(
                &ctx,
                &mut app.world_mut().resource_mut::<Editor>(),
                "Flip",
            );
            app.update();
            assert!(
                section::projection(app.world().resource::<Editor>()).unwrap() != original_plane
            );
            assert_eq!(projection(&mut app), (body_count, body_count));
            crate::ui_qualification::click(
                &ctx,
                &mut app.world_mut().resource_mut::<Editor>(),
                "Flip",
            );
            assert!(
                section::projection(app.world().resource::<Editor>()).unwrap() == original_plane
            );
            let editor = app.world().resource::<Editor>();
            assert_eq!(editor.authoring_digest().unwrap(), digest);
            assert!(!editor.source_dirty());
            assert_eq!(bodies(editor).len(), body_count);
            section::close(&mut app.world_mut().resource_mut::<Editor>());
            app.update();
            assert_eq!(projection(&mut app), (body_count, 0));
        }
        assert_eq!(std::fs::read_to_string(component).unwrap(), source);
    }

    #[test]
    fn design_section_leaves_physics_and_rgb_depth_samples_equivalent() {
        use phoxal::{driver::SampleValue, model::identity::RunGeneration, physical::CameraPixels};
        use std::{fs, sync::atomic::AtomicBool};
        let folder = tempfile::tempdir().unwrap();
        let install = |name, source| fs::write(folder.path().join(name), source).unwrap();
        install(
            "part.xml",
            r#"<component schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi">
  <solid id="body" geometry="box" size="0.5 0.5 0.2" mass="0.24" center="0 0 0" inertia="0.006 0.006 0.01 0 0 0" color="0.78 0.08 0.05 1"/>
  <primary body="body"/>
</component>"#,
        );
        install(
            "camera.xml",
            r#"<component schema="1" uid="uid://w3rfpjucsjhepimbd6tc5hm7ba">
  <solid id="housing" geometry="box" size="0.12 0.14 0.02"/>
  <primary body="housing"/>
  <camera id="rgb" body="housing" position="0 0 0.011" format="rgb" width="16" height="12" intrinsics="8 8 8 6" min_m="0.02" max_m="5" period_ns="2000000" freshness_ns="4000000" power_w="0.3"/>
  <camera id="depth" body="housing" position="0 0 0.011" format="depth" width="16" height="12" intrinsics="8 8 8 6" min_m="0.02" max_m="5" period_ns="2000000" freshness_ns="4000000" power_w="0.3"/>
  <battery id="supply" body="housing" voltage="5" max_w="10" capacity_j="100" initial_j="100"/>
</component>"#,
        );
        install(
            "camera.system.xml",
            r#"<system schema="1" uid="uid://7ta7xxryip76yz3q62afeq6yim">
  <include id="sensor" path="camera.xml" ownership="owned"/>
  <primary child="sensor"/>
</system>"#,
        );
        install(
            "scene.xml",
            r#"<scene schema="1" uid="uid://we3vatt3yneutl4pzlz2mroymq">
  <environment ground="false" step_ns="2000000"/>
  <include id="camera" path="camera.system.xml" ownership="owned" placement="fixed"><anchor endpoint="primary"/></include>
  <include id="part" path="part.xml" ownership="owned" position="0 0 1" placement="free"/>
</scene>"#,
        );
        let run = || {
            let prepared = crate::run::Prepared::capture(
                &folder.path().join("scene.xml"),
                &AtomicBool::new(false),
            )
            .unwrap();
            let mut simulation =
                crate::run::Simulation::new(prepared, RunGeneration::INITIAL).unwrap();
            for _ in 0..3 {
                simulation.step().unwrap();
            }
            let observation = simulation.observation();
            let part = crate::assembly::Address {
                scope: vec![InstanceId::new("part").unwrap()],
                object: ObjectId::new("body").unwrap(),
            };
            let state = &observation.bodies[&part];
            let frames = ["rgb", "depth"].map(|id| {
                let address = crate::assembly::Address {
                    scope: [
                        InstanceId::new("camera").unwrap(),
                        InstanceId::new("sensor").unwrap(),
                    ]
                    .into(),
                    object: ObjectId::new(id).unwrap(),
                };
                let Some(SampleValue::Camera(frame)) =
                    &simulation.powered_observation().perception[&address].value
                else {
                    panic!("camera frame {id} unavailable");
                };
                frame.pixels.clone()
            });
            (
                observation.poses[&part],
                state.mass_kg,
                state.principal_inertia,
                frames,
            )
        };
        let before = run();
        assert!(before.0.position[2] < 1., "the free target must fall");
        assert!((before.1 - 0.24).abs() < 1e-9);
        assert!(matches!(before.3[0], CameraPixels::Rgb(_)));
        assert!(
            matches!(&before.3[1], CameraPixels::Depth(depth) if depth.iter().any(|&value| value != 0))
        );
        let mut editor = Editor::testing(
            crate::documents::DocumentSession::open(folder.path().join("part.xml")).unwrap(),
        );
        section::begin(&mut editor);
        assert!(section::projection(&editor).is_some());
        assert_eq!(run(), before);
    }

    #[test]
    fn design_component_colors_group_repeated_occurrences_without_editing_materials() {
        let folder = tempfile::tempdir().unwrap();
        let part = folder.path().join("part.component.xml");
        let part_source = r#"<component schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi">
  <solid id="body" geometry="box" size="0.1 0.1 0.1" color="0.3 0.3 0.3 1"/>
  <solid id="cap" geometry="box" size="0.04 0.04 0.04" position="0 0 0.07" color="0.8 0.3 0.2 1"/>
  <primary body="body"/>
</component>"#;
        std::fs::write(&part, part_source).unwrap();
        let system = folder.path().join("system.xml");
        let system_source = r#"<system schema="1" uid="uid://gizdemrsgizdemrsgizdemrsgi">
  <include id="left" ownership="owned" path="part.component.xml"/>
  <include id="right" ownership="owned" path="part.component.xml" position="0.22 0 0"/>
  <primary child="left"/>
</system>"#;
        std::fs::write(&system, system_source).unwrap();
        let editor = Editor::testing(crate::documents::DocumentSession::open(&system).unwrap());
        let mut app = App::new();
        app.insert_resource(editor)
            .init_resource::<ProjectionCache>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .init_resource::<Assets<Image>>()
            .add_systems(Update, project);
        let colors = |app: &mut App| {
            let world = app.world_mut();
            let mut query = world.query::<(&ProjectedBody, &MeshMaterial3d<StandardMaterial>)>();
            let assets = world.resource::<Assets<StandardMaterial>>();
            query
                .iter(world)
                .map(|(body, handle)| (body.0, assets.get(&handle.0).unwrap().base_color))
                .collect::<BTreeMap<_, _>>()
        };
        app.update();
        let authored = colors(&mut app);
        assert_eq!(authored.len(), 4);
        app.world_mut().resource_mut::<Editor>().view.surface_style =
            camera::SurfaceStyle::ColorByComponent;
        app.update();
        let inspection = colors(&mut app);
        let [left_body, left_cap, right_body, right_cap] = inspection
            .values()
            .copied()
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        assert_eq!(left_body, left_cap);
        assert_eq!(right_body, right_cap);
        assert_ne!(left_body, right_body);
        assert_ne!(inspection, authored);
        assert!(!app.world().resource::<Editor>().source_dirty());

        app.world_mut().resource_mut::<Editor>().view.surface_style =
            camera::SurfaceStyle::ColorBySolid;
        app.update();
        let parts = colors(&mut app).into_values().collect::<Vec<_>>();
        for (index, color) in parts.iter().enumerate() {
            assert!(!parts[..index].contains(color));
        }

        app.world_mut().resource_mut::<Editor>().view.surface_style =
            camera::SurfaceStyle::ShadedWithEdges;
        app.update();
        assert_eq!(authored, colors(&mut app));
        assert_eq!(std::fs::read_to_string(part).unwrap(), part_source);
        assert_eq!(std::fs::read_to_string(system).unwrap(), system_source);
    }

    #[test]
    fn projection_follows_spawn_motion_removal_and_review_of_an_earlier_frame() {
        use crate::run::{Mode, Prepared, Readout, Simulation};
        use crate::scenario::task::{Phase, Snapshot, Target};
        use phoxal::model::identity::RunGeneration;
        use phoxal::scenario::{
            RuntimeMutation, RuntimeOccurrence, RuntimePose, SpawnTemplateTarget, Stimulus,
        };

        let folder = crate::scenario::qualification::fixture();
        let path = folder.path().join("runtime-occurrences.scenario.xml");
        let capture = Prepared::capture(&path, &Default::default()).unwrap();
        let mut run = Simulation::new(capture.clone(), RunGeneration::INITIAL).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(&path).unwrap());
        editor.scenarios.snapshot = Some(Snapshot {
            revision: 1,
            phase: Phase::Paused,
            owner: editor.active.clone().unwrap(),
            target: Arc::new(Target::Scenario { seeds: vec![] }),
            case: None,
            seed: Some(7),
            assertions: 0,
            program_inputs: None,
            folder_failures: Default::default(),
            state: Readout {
                mode: Mode::Paused,
                prepared: Some(capture),
                ..Default::default()
            },
            results: None,
        });
        editor.scenarios.visual = true;
        let mut app = App::new();
        app.insert_resource(editor)
            .init_resource::<ProjectionCache>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .init_resource::<Assets<Image>>()
            .add_systems(Update, (project, selection::update).chain());

        let mut project_frame = |observation| {
            let mut editor = app.world_mut().resource_mut::<Editor>();
            editor
                .scenarios
                .snapshot
                .as_mut()
                .unwrap()
                .state
                .observation = Some(Arc::new(observation));
            editor.revision += 1;
            app.update();
            let world = app.world_mut();
            let mut query = world.query::<(&ProjectedBody, &Transform)>();
            let cache = world.resource::<ProjectionCache>();
            let expected = bodies(world.resource::<Editor>());
            assert_eq!(cache.bodies.len(), expected.len());
            assert_eq!(query.iter(world).count(), expected.len());
            for (index, transform) in query.iter(world) {
                let body = &expected[index.0];
                assert_eq!(cache.bodies[index.0].address, body.address);
                assert_eq!(*transform, body.transform());
            }
            expected.len()
        };
        let initial = project_frame(run.observation());
        let occurrence = RuntimeOccurrence {
            session: run.observation().identity.run.to_string(),
            sequence: 2,
            slot: 0,
        };
        let spawn = RuntimeMutation::Spawn {
            template: SpawnTemplateTarget {
                id: "parcel".into(),
                definition: "uid://naly7ynisncajidttvfvot6rqu".into(),
            },
            occurrence: occurrence.clone(),
            pose: RuntimePose {
                position_m: [1., 0., 1.],
                rotation_xyzw: [0., 0., 0., 1.],
            },
        };
        run.admit_scenario_stimuli(2, &[Stimulus::Runtime(spawn)], 0)
            .unwrap();
        let spawned = run.observation();
        let mut partial = spawned.clone();
        let address = partial.runtime_bodies.keys().next().unwrap();
        partial.poses.remove(address);
        let count = initial + spawned.runtime_bodies.len();
        assert_eq!(project_frame(partial), count - 1);
        assert_eq!(project_frame(spawned.clone()), count);
        run.step().unwrap();
        assert_eq!(project_frame(run.observation()), count);
        let now = run.observation().time_ns;
        let remove = RuntimeMutation::Remove { occurrence };
        run.admit_scenario_stimuli(3, &[Stimulus::Runtime(remove)], now)
            .unwrap();
        assert_eq!(project_frame(run.observation()), initial);
        assert_eq!(project_frame(spawned), count);
    }

    #[test]
    fn captured_motion_reuses_entities_meshes_and_materials() {
        use std::sync::{Arc, atomic::AtomicBool};
        let folder = tempfile::tempdir().unwrap();
        let component = folder.path().join("component.xml");
        std::fs::write(&component, r#"<component schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Cube"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/></component>"#).unwrap();
        let scene = folder.path().join("scene.xml");
        std::fs::write(&scene, r#"<scene schema="1" uid="uid://gizdemrsgizdemrsgizdemrsgi" name="Motion"><environment ground="false"/><include id="cube" ownership="owned" path="component.xml" position="0 0 1"/></scene>"#).unwrap();
        let capture = crate::run::Prepared::capture(&scene, &AtomicBool::new(false)).unwrap();
        let mut simulation = crate::run::Simulation::new(
            capture.clone(),
            phoxal::model::identity::RunGeneration::INITIAL,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(&scene).unwrap());
        editor.view.surface_style = camera::SurfaceStyle::ColorByComponent;
        editor.run.state.prepared = Some(capture);
        editor.run.state.observation = Some(Arc::new(simulation.observation()));
        editor.run.state.mode = crate::run::Mode::Paused;
        let mut app = App::new();
        app.insert_resource(editor)
            .init_resource::<ProjectionCache>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .init_resource::<Assets<Image>>()
            .add_systems(Update, (project, selection::update).chain());
        app.update();
        let mut entities = app
            .world_mut()
            .query_filtered::<Entity, With<ProjectedBody>>();
        let entity = entities.single(app.world()).unwrap();
        let original = *app.world().get::<Transform>(entity).unwrap();
        let mesh_count = app.world().resource::<Assets<Mesh>>().len();
        let material_count = app.world().resource::<Assets<StandardMaterial>>().len();
        assert!(
            app.world()
                .resource::<ProjectionCache>()
                .inspection_coloring
                .is_none()
        );
        for _ in 0..32 {
            simulation.step().unwrap();
            let mut editor = app.world_mut().resource_mut::<Editor>();
            editor.run.state.observation = Some(Arc::new(simulation.observation()));
            editor.revision += 1;
            app.update();
            assert!(
                app.world().get::<ProjectedBody>(entity).is_some(),
                "A motion observation must preserve the rendered entity"
            );
            assert_eq!(app.world().resource::<Assets<Mesh>>().len(), mesh_count);
            assert_eq!(
                app.world().resource::<Assets<StandardMaterial>>().len(),
                material_count
            );
        }
        let current = *app.world().get::<Transform>(entity).unwrap();
        assert_ne!(current.translation, original.translation);
        assert_eq!(
            current.translation,
            camera::point(
                simulation
                    .observation()
                    .poses
                    .values()
                    .next()
                    .unwrap()
                    .position
            )
        );
        let world = app.world();
        let index = world.get::<ProjectedBody>(entity).unwrap().0;
        let address = world.resource::<ProjectionCache>().bodies[index]
            .address
            .clone();
        let original = world
            .get::<selection::SurfaceMaterial>(entity)
            .unwrap()
            .original
            .clone();
        assert_eq!(
            world
                .get::<MeshMaterial3d<StandardMaterial>>(entity)
                .unwrap()
                .0,
            original
        );
        {
            let mut editor = app.world_mut().resource_mut::<Editor>();
            editor.run.inspector.open = true;
            editor.run.inspector.selection = Some(crate::run_ui::Selection::Solid(address));
        }
        app.update();
        let world = app.world();
        let captured = world.get::<selection::SurfaceMaterial>(entity).unwrap();
        let selected = &world
            .get::<MeshMaterial3d<StandardMaterial>>(entity)
            .unwrap()
            .0;
        assert!(captured.outlined(), "the selected box needs a visible edge");
        assert_eq!(
            selected, &original,
            "selection should preserve the surface color"
        );
        assert_eq!(captured.original, original);
        let materials = world.resource::<Assets<StandardMaterial>>();
        assert_eq!(
            materials.get(&original).unwrap().emissive,
            materials.get(selected).unwrap().emissive
        );
        let selected_color = materials.get(selected).unwrap().base_color;
        {
            let mut editor = app.world_mut().resource_mut::<Editor>();
            editor.run.inspector.selection = None;
            editor.canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 600.));
            editor.view.pivot = camera::canonical(current.translation);
            editor.viewport_hover = Some(editor.canvas.center());
        }
        app.update();
        let world = app.world();
        let hovered = &world
            .get::<MeshMaterial3d<StandardMaterial>>(entity)
            .unwrap()
            .0;
        let materials = world.resource::<Assets<StandardMaterial>>();
        assert_ne!(hovered, &original);
        assert_ne!(materials.get(hovered).unwrap().base_color, selected_color);
        assert!(
            !world
                .get::<selection::SurfaceMaterial>(entity)
                .unwrap()
                .outlined()
        );
        app.world_mut().resource_mut::<Editor>().viewport_hover = None;
        app.update();
        assert_eq!(
            app.world()
                .get::<MeshMaterial3d<StandardMaterial>>(entity)
                .unwrap()
                .0,
            original
        );
    }

    #[test]
    fn frame_all_includes_other_scene_objects_without_changing_inspection_or_capture() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("component.xml"), r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/></component>"#).unwrap();
        let path = dir.path().join("scene.xml");
        std::fs::write(&path, r#"<scene schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi"><include id="left" ownership="owned" path="component.xml" placement="free"/><include id="right" ownership="owned" path="component.xml" position="2 0 0" placement="free"/></scene>"#).unwrap();
        let prepared =
            crate::run::Prepared::capture(&path, &std::sync::atomic::AtomicBool::new(false))
                .unwrap();
        let simulation = crate::run::Simulation::new(
            prepared.clone(),
            phoxal::model::identity::RunGeneration::INITIAL,
        )
        .unwrap();
        let observation = std::sync::Arc::new(simulation.observation());
        let selected = prepared.graph.bodies.keys().next().unwrap().clone();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        let source = editor.document().unwrap().source().to_owned();
        editor.canvas = egui::Rect::from_min_size(egui::pos2(220., 96.), egui::vec2(1200., 720.));
        editor.run.state = crate::run::Readout {
            mode: crate::run::Mode::Paused,
            resetting: false,
            prepared: Some(prepared),
            observation: Some(observation.clone()),
            error: None,
            pacing: crate::run::Pacing::Realtime,
        };
        editor.run.inspector.open = true;
        let selection = crate::run_ui::Selection::Solid(selected);
        editor.run.inspector.selection = Some(selection.clone());
        fit(&mut editor);
        let selected_distance = editor.view.distance;
        fit_all(&mut editor);
        assert!(
            editor.view.distance > selected_distance,
            "Frame All must include the other independent Scene occurrence"
        );
        for pose in observation.poses.values() {
            assert!(
                editor.canvas.contains(
                    crate::workbench::spatial::project(
                        &editor,
                        bevy::math::DVec3::from_array(pose.position)
                    )
                    .unwrap()
                )
            );
        }
        assert_eq!(editor.run.inspector.selection.as_ref(), Some(&selection));
        assert!(std::sync::Arc::ptr_eq(
            editor.run.state.observation.as_ref().unwrap(),
            &observation
        ));
        assert_eq!(editor.run.state.mode, crate::run::Mode::Paused);
        assert_eq!(editor.document().unwrap().source(), source);
    }
    #[test]
    fn framing_a_pair_ignores_other_bodies() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("component.xml");
        std::fs::write(&path, r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um"><solid id="base" geometry="box" size="0.2 0.2 0.1"/><solid id="bracket" geometry="box" size="0.1 0.1 0.1" position="0.2 0 0"/><solid id="other" geometry="box" size="0.1 0.1 0.1" position="0 8 0"/></component>"#).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        editor.canvas = egui::Rect::from_min_size(egui::pos2(250., 120.), egui::vec2(640., 600.));
        editor.view.orthographic = true;
        let bodies = bodies(&editor);
        let body = |id| {
            bodies
                .iter()
                .find(|body| body.address.object.as_str() == id)
                .unwrap()
        };
        let base = body("base");
        let bracket = body("bracket");
        fit_pair(&mut editor, [base.address.clone(), bracket.address.clone()]);
        for part in [base, bracket] {
            assert!(
                editor
                    .canvas
                    .shrink(12.)
                    .contains_rect(projected_bounds(&editor, part).unwrap())
            );
        }
        assert!(
            !projected_bounds(&editor, body("other"))
                .is_some_and(|bounds| editor.canvas.intersects(bounds))
        );
    }

    #[test]
    fn framing_fits_rotated_geometry_legibly_in_wide_and_tall_viewports() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("component.xml");
        std::fs::write(&path,r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um"><solid id="chassis" geometry="box" size="2 0.6 0.05" position="0.2 -0.3 0.4" rotation="0 0 0.3826834323650898 0.9238795325112867"/></component>"#).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        let source = editor.document().unwrap().source().to_owned();
        let body = bodies(&editor).pop().unwrap();
        let points: Vec<_> = (0..8)
            .map(|corner| {
                let local = std::array::from_fn(|axis| {
                    let half = [1., 0.3, 0.025][axis];
                    if corner & (1 << axis) == 0 {
                        -half
                    } else {
                        half
                    }
                });
                bevy::math::DVec3::from_array(crate::mechanics::point(body.pose, local))
            })
            .collect();
        for size in [egui::vec2(1200., 720.), egui::vec2(560., 780.)] {
            for orthographic in [false, true] {
                editor.canvas = egui::Rect::from_min_size(egui::pos2(220., 96.), size);
                editor.view.orthographic = orthographic;
                let orientation = (editor.view.yaw, editor.view.pitch, editor.view.roll);
                fit_all(&mut editor);
                let projected = points
                    .iter()
                    .map(|point| crate::workbench::spatial::project(&editor, *point).unwrap())
                    .collect::<Vec<_>>();
                let mut bounds = egui::Rect::NOTHING;
                for point in projected {
                    assert!(
                        editor.canvas.shrink(12.).contains(point),
                        "actual geometry must fit: {size:?}, ortho={orthographic}, {point:?}"
                    );
                    bounds.extend_with(point);
                }
                let occupancy = (bounds.width() / size.x).max(bounds.height() / size.y);
                assert!(
                    (0.60..=0.85).contains(&occupancy),
                    "geometry must be readable without excessive empty space: {size:?}, ortho={orthographic}, occupancy={occupancy}"
                );
                assert_eq!(
                    (editor.view.yaw, editor.view.pitch, editor.view.roll),
                    orientation
                );
                assert_eq!(editor.document().unwrap().source(), source);
            }
        }
    }
    #[test]
    fn retained_inspection_does_not_suppress_authored_component_selection_rendering() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        let source = r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um">
  <solid id="housing" geometry="box" size="0.1 0.1 0.1"/>
  <solid id="ball" geometry="sphere" radius="0.025" position="0.2 0 0"/>
  <primary body="housing"/>
</component>"#;
        std::fs::write(&path, source).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(&path).unwrap());
        editor.select(ObjectId::new("housing").unwrap());
        editor.view.surface_style = camera::SurfaceStyle::Shaded;
        // This flag remains set when navigating out of a captured Scene's Inspector.
        editor.run.inspector.open = true;
        let mut app = App::new();
        app.insert_resource(editor)
            .init_resource::<ProjectionCache>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .init_resource::<Assets<Image>>()
            .add_systems(Update, (project, selection::update).chain());
        app.update();
        let mut surfaces = app.world_mut().query::<(
            &ProjectedBody,
            &selection::SurfaceMaterial,
            &MeshMaterial3d<StandardMaterial>,
        )>();
        let housing = ObjectId::new("housing").unwrap();
        let ball = ObjectId::new("ball").unwrap();
        let mut appearance = |world: &World, id: &ObjectId| {
            let (_, surface, material) = surfaces
                .iter(world)
                .find(|(body, _, _)| {
                    &world.resource::<ProjectionCache>().bodies[body.0]
                        .address
                        .object
                        == id
                })
                .unwrap();
            (surface.outlined(), surface.original == material.0)
        };
        assert_eq!(appearance(app.world(), &housing), (true, true));
        assert_eq!(appearance(app.world(), &ball), (false, true));

        app.world_mut()
            .resource_mut::<Editor>()
            .select(ball.clone());
        app.update();
        assert_eq!(appearance(app.world(), &housing), (false, true));
        assert_eq!(appearance(app.world(), &ball), (false, false));
        assert!(!app.world().resource::<Editor>().source_dirty());
        assert_eq!(std::fs::read_to_string(path).unwrap(), source);
    }
    #[test]
    fn capability_task_selection_highlights_and_frames_its_actual_solid_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("component.xml");
        std::fs::write(&path,r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um"><solid id="board" geometry="box" size="0.1 0.1 0.1"/><solid id="other" geometry="box" size="0.1 0.1 0.1" position="1 0 0"/><computing id="cpu" body="board" profile="phoxal.virtual.v1"/></component>"#).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(&path).unwrap());
        let before = editor.document().unwrap().source().to_owned();
        crate::integration_ui::open_feature(&mut editor, ObjectId::new("cpu").unwrap());
        assert_eq!(editor.selected().unwrap().as_str(), "cpu");
        let selected = bodies(&editor)
            .into_iter()
            .filter(|body| authoring_selected(&editor, body))
            .map(|body| body.address.object.to_string())
            .collect::<Vec<_>>();
        assert_eq!(selected, vec!["board"]);
        fit(&mut editor);
        assert_eq!(editor.view.pivot, [0.; 3]);
        assert_eq!(editor.document().unwrap().source(), before);
        // A feature highlights its body for context but does not become a transformable Solid.
        let ctx = bevy_egui::egui::Context::default();
        let output = ctx.run_ui(
            bevy_egui::egui::RawInput {
                events: vec![bevy_egui::egui::Event::Key {
                    key: bevy_egui::egui::Key::W,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: bevy_egui::egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| crate::workbench::spatial::shortcuts(ui.ctx(), &mut editor),
        );
        output.drop_without_applying_deltas();
        assert!(!crate::workbench::spatial::transform_available(&editor));
        assert!(
            crate::workbench::spatial::selected_edits(&editor, Pose::default()).is_err(),
            "selecting a capability must not make it an ordinary transformable Solid"
        );
        assert_eq!(editor.document().unwrap().source(), before);
    }
    fn imported_scene() -> (tempfile::TempDir, std::path::PathBuf) {
        use phoxal::model::identity::DefinitionUid;
        let temp = tempfile::tempdir().unwrap();
        let uid = |n| DefinitionUid::from_bytes([n; 16]).unwrap();
        std::fs::copy(
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../tests/fixtures/workbench/imported/assets/cube.glb"),
            temp.path().join("shape.glb"),
        )
        .unwrap();
        std::fs::write(temp.path().join("component.xml"), format!(r#"<component schema="1" uid="{}" name="Imported"><solid id="mesh" geometry="glb" asset="shape.glb" scale="1" up="+Z" forward="+X" collider="convex" mass="1" center="0 0 0" inertia="0.01 0.01 0.01 0 0 0"/><primary body="mesh"/></component>"#,uid(217))).unwrap();
        let scene = temp.path().join("scene.xml");
        std::fs::write(&scene,format!(r#"<scene schema="1" uid="{}" name="Scene"><include id="subject" ownership="owned" path="component.xml"/></scene>"#,uid(218))).unwrap();
        (temp, scene)
    }

    #[test]
    fn scenario_opened_from_a_component_frames_imported_geometry_in_play_and_setup() {
        use crate::ui_qualification::{click, context, frame};
        use crate::workbench::activity;

        let (_temp, scene) = imported_scene();
        let session =
            crate::documents::DocumentSession::open(scene.with_file_name("component.xml")).unwrap();
        let mut editor = Editor::testing(session);
        let ctx = context();
        frame(&ctx, &mut editor, vec![]);
        editor.new_scenario_from_active();
        assert!(activity::setup_active(&editor));
        assert!(model_frame_awaits_geometry(&editor));
        click(&ctx, &mut editor, "Play");
        assert!(editor.run.preparing);
        assert!(model_frame_awaits_geometry(&editor));

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while editor.run.state.mode != crate::run::Mode::Running {
            editor.poll();
            assert!(editor.run.error.is_none(), "{:?}", editor.run.error);
            assert!(std::time::Instant::now() < deadline, "Play did not start");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let check_framing = |editor: &Editor| {
            assert!(editor.pending_frame.is_none());
            let body = bodies(editor).pop().unwrap();
            let bounds = projected_bounds(editor, &body).unwrap();
            let frame = editor.canvas;
            assert!(frame.contains_rect(bounds), "{bounds:?} outside {frame:?}");
            let occupancy = (bounds.width() / frame.width()).max(bounds.height() / frame.height());
            assert!((0.6..=0.85).contains(&occupancy), "occupancy={occupancy}");
        };
        check_framing(&editor);
        click(&ctx, &mut editor, "Edit start");
        frame(&ctx, &mut editor, vec![]);
        assert!(activity::setup_active(&editor));
        check_framing(&editor);
    }

    #[test]
    fn deferred_frame_survives_runtime_and_asset_updates_until_bounds_arrive() {
        let (_temp, scene) = imported_scene();
        let captured =
            crate::run::Prepared::capture(&scene, &std::sync::atomic::AtomicBool::new(false))
                .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(&scene).unwrap());
        editor.assets.ready.clear();
        editor.view.distance = 100.;
        let refresh = |editor: &mut Editor| {
            let previous_revision = editor.revision;
            editor.revision += 1;
            resume_pending_frame(editor, previous_revision);
        };

        fit_all(&mut editor);
        assert!(model_frame_awaits_geometry(&editor));
        crate::ui_qualification::click(&crate::ui_qualification::context(), &mut editor, "Play");
        assert!(editor.run.preparing);
        assert!(model_frame_awaits_geometry(&editor));
        editor.run.cancel_preparation();
        refresh(&mut editor);
        assert!(model_frame_awaits_geometry(&editor));
        assert_eq!(editor.view.distance, 100.);

        editor.run.state.prepared = Some(captured.clone());
        editor.run.state.mode = crate::run::Mode::Running;
        refresh(&mut editor);
        assert!(editor.pending_frame.is_none());
        assert!(editor.view.distance < 10.);

        editor.run.state.mode = crate::run::Mode::Stopped;
        editor.view.distance = 100.;
        fit_all(&mut editor);
        assert!(model_frame_awaits_geometry(&editor));
        editor.view.yaw += 0.1;
        let adjusted = editor.view.clone();
        editor.run.state.prepared = Some(captured);
        editor.run.state.mode = crate::run::Mode::Paused;
        refresh(&mut editor);
        assert!(editor.pending_frame.is_none());
        assert!(editor.view == adjusted);
    }

    #[test]
    fn camera_presets_keep_the_deferred_fit_until_the_user_moves_the_camera() {
        use crate::ui_qualification::{click, context, frame};

        let (_temp, scene) = imported_scene();
        let source = scene.with_file_name("component.xml");
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(source).unwrap());
        let (ready, errors) = crate::assets::prepare(
            crate::assets::requests(editor.resolved.as_ref().unwrap()),
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        let context = context();
        let initial_view = editor.view.clone();
        let wait_for_geometry = |editor: &mut Editor| {
            editor.assets = Default::default();
            editor.view = initial_view.clone();
            editor.view.distance = 100.;
            fit_all(editor);
            assert!(model_frame_awaits_geometry(editor));
        };
        let load_geometry = |editor: &mut Editor| {
            editor.assets.ready.clone_from(&ready);
            let revision = editor.revision;
            editor.revision += 1;
            resume_pending_frame(editor, revision);
            assert!(editor.pending_frame.is_none());
        };
        for (command, axis, sign) in [
            ("Front view (+X)", 0, 1.),
            ("Rear view (-X)", 0, -1.),
            ("Left view (+Y)", 1, 1.),
            ("Right view (-Y)", 1, -1.),
            ("Top view (+Z)", 2, 1.),
            ("Bottom view (-Z)", 2, -1.),
        ] {
            wait_for_geometry(&mut editor);

            let mut snapped = editor.view.clone();
            snapped.axis(axis, sign);
            click(&context, &mut editor, command);
            assert!(editor.view == snapped, "{command} did not snap the camera");

            load_geometry(&mut editor);
            assert!(
                editor.view.distance < snapped.distance,
                "{command} stayed zoomed out"
            );
            assert_eq!(editor.view.yaw, snapped.yaw);
            assert_eq!(editor.view.pitch, snapped.pitch);
            assert!(editor.view.orthographic);
        }

        wait_for_geometry(&mut editor);
        click(&context, &mut editor, "Bottom view (-Z)");
        click(
            &context,
            &mut editor,
            "Toggle perspective and orthographic projection",
        );
        assert!(model_frame_awaits_geometry(&editor));
        load_geometry(&mut editor);
        assert!(!editor.view.orthographic);
        assert_eq!(editor.view.pitch, -std::f32::consts::FRAC_PI_2);
        assert!(editor.view.distance < 10.);

        wait_for_geometry(&mut editor);
        frame(&context, &mut editor, vec![]);
        let cursor = editor.canvas.center();
        frame(
            &context,
            &mut editor,
            vec![
                egui::Event::PointerMoved(cursor),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    phase: egui::TouchPhase::Move,
                    delta: egui::vec2(0., 4.),
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert_ne!(editor.view.distance, 100.);
        assert!(!model_frame_awaits_geometry(&editor));
        click(&context, &mut editor, "Bottom view (-Z)");
        assert!(!model_frame_awaits_geometry(&editor));
        let authored_view = editor.view.clone();
        load_geometry(&mut editor);
        assert!(editor.view == authored_view);
    }

    #[test]
    fn initial_fit_uses_visible_solids_when_an_import_fails() {
        let (temp, scene) = imported_scene();
        let source = temp.path().join("component.xml");
        let text = std::fs::read_to_string(&source).unwrap().replace(
            "<primary body=\"mesh\"/>",
            r#"<solid id="pin" geometry="box" size="0.04 0.02 0.01"/><primary body="pin"/>"#,
        );
        std::fs::write(&source, text).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(&scene).unwrap());
        editor.view.distance = 100.;
        editor.assets.ready.clear();
        fit_all(&mut editor);
        assert!(model_frame_awaits_geometry(&editor));
        // Complete the failed import while keeping the authored primitive available.
        editor.assets = Default::default();
        editor
            .assets
            .errors
            .push("Missing imported geometry".to_owned().into());
        let revision = editor.revision;
        resume_pending_frame(&mut editor, revision);
        assert!(editor.pending_frame.is_none());
        assert!(editor.view.distance < 1.);
    }

    #[test]
    fn captured_gpu_geometry_survives_source_watch_and_is_released_with_its_capture() {
        use crate::documents::DocumentSession;
        let (_temp, scene) = imported_scene();
        let captured =
            crate::run::Prepared::capture(&scene, &std::sync::atomic::AtomicBool::new(false))
                .unwrap();
        let old_asset = captured.assets.values().next().unwrap().clone();
        let mut editor = Editor::testing(DocumentSession::open(&scene).unwrap());
        editor.run.state.prepared = Some(captured);
        editor.run.state.mode = crate::run::Mode::Paused;
        // Asset refresh clears the live preview while decoding an export. The Run still owns
        // old bytes; its GPU handles must remain valid even with no authoring cache entry.
        editor.assets.ready.clear();
        let body = bodies(&editor).pop().unwrap();
        let edges = collision_edges(&editor, &body);
        assert!(
            !edges.is_empty(),
            "captured collision guides must survive source asset refresh"
        );
        for point in edges.iter().flatten() {
            for (axis, value) in point.iter().enumerate() {
                assert!(*value >= old_asset.bounds.0[axis] - 1e-8);
                assert!(*value <= old_asset.bounds.1[axis] + 1e-8);
            }
        }
        let mut cache = imported::Cache::default();
        let mut meshes = Assets::default();
        let mut materials = Assets::default();
        let mut images = Assets::default();
        let gpu = cache.get(&old_asset, &mut meshes, &mut materials, &mut images);
        let mesh = gpu.meshes[0].clone();
        let material = gpu.materials[0].clone();
        cache.retain(
            &live_asset_keys(&editor),
            &mut meshes,
            &mut materials,
            &mut images,
        );
        assert!(
            meshes.get(&mesh).is_some(),
            "source refresh evicted captured Run geometry"
        );
        assert!(materials.get(&material).is_some());
        // The Run may remain captured while navigating an authored System, or after Stop
        // for retained observations. Neither presentation mode transfers its asset ownership.
        editor.run.state.mode = crate::run::Mode::Stopped;
        assert!(live_asset_keys(&editor).contains(&old_asset.cache_key));
        editor.run.state.prepared = None;
        cache.retain(
            &live_asset_keys(&editor),
            &mut meshes,
            &mut materials,
            &mut images,
        );
        assert!(meshes.get(&mesh).is_none());
        assert!(materials.get(&material).is_none());
    }

    #[test]
    fn collision_guides_keep_qualified_primitive_dimensions_and_canonical_axis() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("component.xml");
        std::fs::write(&path, r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um"><solid id="body" geometry="cylinder" radius="0.1" length="0.8"/></component>"#).unwrap();
        let editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        let source = editor.document().unwrap().digest();
        let body = bodies(&editor).pop().unwrap();
        let edges = collision_edges(&editor, &body);
        assert!(!edges.is_empty());
        let points = edges.iter().flatten();
        let high = points.clone().fold([f64::NEG_INFINITY; 3], |p, q| {
            std::array::from_fn(|i| p[i].max(q[i]))
        });
        let low = points.fold([f64::INFINITY; 3], |p, q| {
            std::array::from_fn(|i| p[i].min(q[i]))
        });
        for i in 0..3 {
            assert!((high[i] - [0.1, 0.1, 0.4][i]).abs() < 1e-8);
            assert!((low[i] + [0.1, 0.1, 0.4][i]).abs() < 1e-8);
        }
        assert_eq!(editor.document().unwrap().digest(), source);
    }
}
