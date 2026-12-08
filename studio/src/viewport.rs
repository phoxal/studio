//! Presentation-only geometry and camera. This module owns no simulation world or clock.
use crate::source::{CadBase, Geometry, Pose};
use crate::{app::Editor, assets::FeaturePreview, camera};
use bevy::{
    camera::{ScalingMode, Viewport},
    gizmos::config::GizmoLineStyle,
    light::cluster::ClusterConfig,
    prelude::*,
};
use phoxal::model::identity::{InstanceId, ObjectId, SourceDigest};
use rapier3d::{
    parry::query::{Ray, RayCast, RayIntersection},
    prelude::Vector,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
};
mod cad_edges;
mod grid;
pub(crate) mod headless;
mod imported;
pub(crate) mod independent;
pub(crate) mod lighting;
pub(crate) mod measurement;
pub(crate) mod modeling_context;
pub(crate) mod mount_marker;
mod palette;
pub(crate) mod section;
pub(crate) mod selection;
pub(crate) mod system_camera;
pub(crate) use mount_marker::OverlayPlugin as MountMarkerOverlayPlugin;
pub(crate) mod png;

pub(crate) const CAD_ADDED: [f64; 4] = [0.11, 0.63, 0.67, 1.];
pub(crate) const CAD_REMOVED: [f64; 4] = [0.94, 0.44, 0.22, 0.42];
pub(crate) const CAD_AFFECTED_EDGE: [f64; 4] = [0.10, 0.48, 1., 1.];

#[derive(Default, Reflect, GizmoConfigGroup)]
struct CadSelectionGizmos;

#[derive(Default, Reflect, GizmoConfigGroup)]
struct CadHoverGizmos;

#[derive(Default, Reflect, GizmoConfigGroup)]
struct CadReferenceGizmos;

pub(crate) struct CadSelectionOverlayPlugin;

impl Plugin for CadSelectionOverlayPlugin {
    fn build(&self, app: &mut App) {
        cad_edges::install(app);
        app.insert_gizmo_config(
            CadSelectionGizmos,
            GizmoConfig {
                depth_bias: -0.00005,
                line: GizmoLineConfig {
                    width: 4.,
                    ..default()
                },
                ..default()
            },
        )
        .insert_gizmo_config(
            CadHoverGizmos,
            GizmoConfig {
                depth_bias: -0.000035,
                line: GizmoLineConfig {
                    width: 3.,
                    ..default()
                },
                ..default()
            },
        )
        .insert_gizmo_config(
            CadReferenceGizmos,
            GizmoConfig {
                depth_bias: -1.,
                line: GizmoLineConfig {
                    width: 2.,
                    style: GizmoLineStyle::Dashed {
                        line_scale: 3.,
                        gap_scale: 2.,
                    },
                    ..default()
                },
                ..default()
            },
        )
        .add_systems(
            Update,
            (draw_cad_selection, draw_cad_hover).after(update_camera),
        );
    }
}

fn draw_cad_hover(
    editor: Res<Editor>,
    mut gizmos: Gizmos<CadHoverGizmos>,
    mut references: Gizmos<CadReferenceGizmos>,
) {
    let color = Color::srgba(0.10, 0.63, 0.92, 0.92);
    for &[start, end] in crate::construction::hovered_cad_segments(&editor) {
        gizmos.line(camera::point(start), camera::point(end), color);
    }
    for [start, end] in crate::construction::sketch::hovered_face_segments(&editor) {
        gizmos.line(camera::point(start), camera::point(end), color);
    }
    for edge in crate::workbench::spatial::hovered_alignment_boundary(&editor) {
        for pair in edge.windows(2) {
            gizmos.line(camera::point(pair[0]), camera::point(pair[1]), color);
        }
    }
    if !section::active(&editor)
        && let Some([start, end]) = crate::construction::cad_edge_guide(&editor)
    {
        references.line(camera::point(start), camera::point(end), color);
    }
}

fn draw_cad_selection(editor: Res<Editor>, mut gizmos: Gizmos<CadSelectionGizmos>) {
    if section::active(&editor) {
        return;
    }
    let [red, green, blue, _] = CAD_AFFECTED_EDGE.map(|channel| channel as f32);
    let color = Color::srgb(red, green, blue);
    for [start, end] in crate::construction::selected_cad_segments(&editor) {
        gizmos.line(camera::point(start), camera::point(end), color);
    }
    if let Some(preview) = cad_preview(&editor)
        && let Some(FeaturePreview::Edges(edges)) = &preview.geometry.feature
    {
        for edge in edges {
            let [start, end] = edge.map(|point| crate::mechanics::point(preview.pose, point));
            gizmos.line(camera::point(start), camera::point(end), color);
        }
    }
    let radius =
        editor.view.distance * camera::VERTICAL_FACTOR * 10. / editor.canvas.height().max(1.);
    for (point, direction) in crate::construction::cad_pattern_axis_markers(&editor) {
        let center = camera::point(point);
        let direction = camera::point(direction).normalize();
        gizmos.line(
            center - direction * radius,
            center + direction * radius,
            color,
        );
    }
    for (point, normal) in crate::construction::selected_cad_face_markers(&editor) {
        let normal = camera::point(normal).normalize();
        let center = camera::point(point) + normal * (radius * 0.025);
        let (u, v) = normal.any_orthonormal_pair();
        let corners = [u, v, -u, -v, u].map(|offset| center + offset * radius);
        gizmos.linestrip(corners, color);
        gizmos.line(center, center + normal * radius, color);
    }
    if let Some((point, normal, radius)) = crate::construction::cad_hole_outline(&editor) {
        let center = camera::point(point);
        let (u, v) = camera::point(normal).normalize().any_orthonormal_pair();
        let radius = radius as f32;
        gizmos.linestrip(
            (0..=48).map(|segment| {
                let angle = segment as f32 * std::f32::consts::TAU / 48.;
                center + (u * angle.cos() + v * angle.sin()) * radius
            }),
            color,
        );
        for axis in [u, v] {
            let arm = axis * radius * 0.32;
            gizmos.line(center - arm, center + arm, color);
        }
    }
}

#[derive(Component)]
pub struct SceneCamera;
#[derive(Component)]
pub struct PreviewBody;
#[derive(Component)]
pub struct ProjectedBody(crate::assembly::Address);
#[derive(Component)]
struct SectionCap(crate::assembly::Address);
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
    capture: Option<String>,
    pub bodies: Vec<Body>,
    gpu: imported::Cache,
    reference_entities: Vec<Entity>,
    reference_materials: ReferenceMaterials,
    editing_sketch: bool,
    cad_preview: Vec<CadPreviewStamp>,
    edited_sketch_solids: Vec<ObjectId>,
    collision_visible: bool,
    color_by_component: bool,
    section_active: bool,
    section: Option<section::Projection>,
    collision_edges: BTreeMap<crate::assembly::Address, CollisionGuide>,
}

#[derive(Default)]
struct ReferenceMaterials {
    assembly: Option<Handle<StandardMaterial>>,
    sketch: Option<Handle<StandardMaterial>>,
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
#[derive(PartialEq)]
struct CadPreviewStamp {
    key: crate::assets::Key,
    cache_key: [u8; 32],
    replace: Option<crate::assembly::Address>,
    pose: Pose,
    color: [f64; 4],
    material_change: Option<[u8; 32]>,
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
pub(crate) fn runtime(editor: &Editor) -> bool {
    if crate::scenario_ui::visual_active(editor) {
        editor.displayed_capture().is_some()
    } else {
        crate::run_ui::scene_visible(editor)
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
    let scope = if crate::scenario_ui::visual_active(editor) {
        &[][..]
    } else {
        &editor.occurrence[..]
    };
    let base = graph.placements.get(scope).copied().unwrap_or_default();
    let mut result = Vec::new();
    let placement_child = crate::assembly_ui::placement_child(editor);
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
        let placement_preview =
            !runtime && placement_child.is_some_and(|child| local.first() == Some(child));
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
            solid_color: placement_preview || matches!(body.solid.geometry, Geometry::Cad(_)),
            color: if placement_preview {
                palette::COMPONENT_PLACEMENT
            } else if !runtime
                && crate::workbench::spatial::preview_graph(editor).is_some()
                && crate::workbench::spatial::highlighted(editor, &body.address)
            {
                let [r, g, b, _] = body.surface_color();
                [r, g, b, 0.65]
            } else {
                body.surface_color()
            },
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
                        solid_color: matches!(body.solid.geometry, Geometry::Cad(_)),
                    })
                }),
        );
    }
    if crate::scenario_ui::visual_active(editor) {
        return result;
    }
    if let Some(s) = &editor.construction.placing {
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
            color: palette::PLACEMENT,
            import_color: None,
            solid_color: true,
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
fn unmodified_cad_stock(geometry: &Geometry) -> Option<Geometry> {
    let Geometry::Cad(cad) = geometry else {
        return None;
    };
    match &cad.base {
        CadBase::Box { size, .. } if cad.features.is_empty() => Some(Geometry::Box(*size)),
        _ => geometry
            .solid_cylinder()
            .map(|(radius, length)| Geometry::Cylinder { radius, length }),
    }
}
pub fn extent(geometry: &Geometry) -> [f64; 3] {
    match geometry {
        Geometry::Box(s) => *s,
        Geometry::Sphere(r) => [2. * r; 3],
        Geometry::Cylinder { radius, length } | Geometry::Capsule { radius, length } => {
            [2. * radius, 2. * radius, *length]
        }
        Geometry::Imported { .. } | Geometry::Cad(_) => [0.; 3],
    }
}
pub fn fit_all(editor: &mut Editor) {
    editor.system_follow = None;
    frame(editor, FrameTarget::All);
}

pub(crate) fn fit_all_in(editor: &mut Editor, available: bevy_egui::egui::Rect) {
    editor.system_follow = None;
    frame_in(editor, FrameTarget::All, available);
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

pub(crate) fn fit_solid_preview(
    editor: &mut Editor,
    context: Option<&ObjectId>,
    include_other_solids: bool,
) {
    let mut previews = cad_previews(editor).peekable();
    if previews.peek().is_none() {
        return;
    }
    let mut points = previews
        .flat_map(|preview| {
            let (low, high) = preview.geometry.asset.bounds;
            body_corners(preview.pose, low, high)
        })
        .collect::<Vec<_>>();
    if context.is_some() || include_other_solids {
        for body in bodies(editor).into_iter().filter(|body| {
            body.address.scope == editor.occurrence
                && (include_other_solids || context == Some(&body.address.object))
        }) {
            if let Some((low, high)) = body_bounds(editor, &body) {
                points.extend(body_corners(body.pose, low, high));
            }
        }
    }
    let available = crate::workbench::design_overlay::model_frame_rect(editor);
    fit_model_points_in(editor, &points, available);
}

pub(crate) fn fit_model_points_in(
    editor: &mut Editor,
    points: &[Vec3],
    available: bevy_egui::egui::Rect,
) {
    if editor.canvas.is_positive() && available.is_positive() {
        fit_canvas_points(
            &mut editor.view,
            points,
            editor.canvas,
            available,
            camera::MIN_DISTANCE,
        );
        editor.pending_frame = None;
        editor.frame_request = editor.frame_request.wrapping_add(1);
    } else {
        fit_model_points(editor, points, editor.canvas.width());
    }
}

pub(crate) fn fit_model_points(editor: &mut Editor, points: &[Vec3], width: f32) {
    let aspect = width.max(1.) / editor.canvas.height().max(1.);
    fit_points(&mut editor.view, points, aspect);
    editor.pending_frame = None;
    editor.frame_request = editor.frame_request.wrapping_add(1);
}

enum FrameTarget {
    Selection,
    DisplayedSelection,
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

pub(crate) struct ResizeFrame {
    view: camera::View,
    request: u64,
    source: Option<PathBuf>,
    occurrence: Vec<InstanceId>,
    selection: Option<FitSelection>,
    target: FrameTarget,
}

struct FitSelection {
    primary: Option<ObjectId>,
    additional: BTreeSet<ObjectId>,
}

impl ResizeFrame {
    fn new(editor: &Editor, target: FrameTarget) -> Self {
        Self {
            view: editor.view.clone(),
            request: editor.frame_request,
            source: editor.active.clone(),
            occurrence: editor.occurrence.clone(),
            selection: matches!(target, FrameTarget::Selection).then(|| FitSelection {
                primary: editor.selected().cloned(),
                additional: editor.construction.additional.clone(),
            }),
            target,
        }
    }

    fn current_view(&self, editor: &Editor) -> bool {
        self.view == editor.view
            && self.request == editor.frame_request
            && self.source == editor.active
            && self.occurrence == editor.occurrence
    }

    fn current_selection(&self, editor: &Editor) -> bool {
        self.selection.as_ref().is_none_or(|selected| {
            selected.primary.as_ref() == editor.selected()
                && selected.additional == editor.construction.additional
        })
    }
}

pub(crate) fn model_frame_awaits_geometry(editor: &Editor) -> bool {
    editor.pending_frame.as_ref().is_some_and(|pending| {
        matches!(pending.target, FrameTarget::Selection | FrameTarget::All)
            && pending.view == editor.view
            && pending.revision == editor.revision
    })
}

fn model_view_is_fitted(editor: &Editor) -> bool {
    // The fit remains relevant after picking the feature's Solid.
    editor
        .resize_frame
        .as_ref()
        .is_some_and(|frame| frame.current_view(editor))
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
    let available = crate::workbench::design_overlay::model_frame_rect(editor);
    frame_in(editor, target, available);
}

fn frame_in(editor: &mut Editor, target: FrameTarget, available: bevy_egui::egui::Rect) {
    let before = editor.view.clone();
    let fitted = fit_contents_in(editor, target, available);
    if editor.pending_frame.is_none() {
        crate::workbench::remember_view(editor, before);
        editor.frame_request = editor.frame_request.wrapping_add(1);
    }
    editor.resize_frame = fitted
        .filter(|target| {
            matches!(target, FrameTarget::Selection | FrameTarget::All)
                && crate::workbench::activity::design_active(editor)
        })
        .map(|target| ResizeFrame::new(editor, target));
}

/// Keep an explicit fit through layout changes while that camera is still in use.
pub(crate) fn resize_fitted_view(editor: &mut Editor, previous_canvas: bevy_egui::egui::Rect) {
    if editor.canvas.size() == previous_canvas.size() || !editor.canvas.is_positive() {
        return;
    }
    let Some(frame) = editor.resize_frame.take() else {
        return;
    };
    if !frame.current_view(editor)
        || !frame.current_selection(editor)
        || editor.system_follow.is_some()
        || editor.pending_frame.is_some()
        || crate::workbench::spatial::dragging(editor)
    {
        return;
    }
    let available = crate::workbench::design_overlay::model_frame_rect(editor);
    editor.resize_frame =
        fit_contents_in(editor, frame.target, available).map(|target| ResizeFrame {
            view: editor.view.clone(),
            target,
            ..frame
        });
}
fn inspecting_capture(editor: &Editor) -> bool {
    runtime(editor) && (crate::scenario_ui::visual_active(editor) || editor.run.inspector.open)
}
fn displayed_selection(editor: &Editor, body: &Body) -> bool {
    if let Some(selected) =
        crate::workbench::design_setting_geometry::highlighted(editor, &body.address)
    {
        selected
    } else if inspecting_capture(editor) {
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

/// Recover a clear Scene when a panel opens or the canvas narrows.
pub(crate) fn keep_scene_frame_clear(
    editor: &mut Editor,
    previous_canvas: bevy_egui::egui::Rect,
    previous_frame: bevy_egui::egui::Rect,
    panels: &[bevy_egui::egui::Rect],
) {
    use bevy_egui::egui::Rect;
    let canvas = editor.canvas;
    if editor.pending_frame.is_some()
        || editor.system_follow.is_some()
        || editor.run.grabbed.is_some()
        || crate::workbench::spatial::dragging(editor)
        || !previous_canvas.is_finite()
        || !previous_frame.is_positive()
        || !canvas.is_positive()
    {
        return;
    }
    // Both camera projections preserve the center ray and scale with canvas height.
    let scale = canvas.height() / previous_canvas.height();
    let map = |point| canvas.center() + (point - previous_canvas.center()) * scale;
    let previous = Rect::from_min_max(map(previous_frame.min), map(previous_frame.max));
    let bounds: Vec<_> = bodies(editor)
        .iter()
        .filter_map(|body| projected_bounds(editor, body))
        .collect();
    if bounds.iter().all(|body| previous.contains_rect(*body))
        && bounds.iter().any(|body| {
            !canvas.contains_rect(*body) || panels.iter().any(|panel| panel.intersects(*body))
        })
    {
        frame(editor, FrameTarget::All);
    }
}

/// Opening or widening Run data narrows the camera's horizontal field of view.
/// Recover the selected geometry only if that layout change would mostly hide it.
pub(crate) fn keep_selection_visible(editor: &mut Editor, previous: bevy_egui::egui::Rect) {
    use bevy_egui::egui::{self, Rect};
    let canvas = editor.canvas;
    if editor.system_follow.is_some()
        || !previous.is_finite()
        || !previous.is_positive()
        || !canvas.is_positive()
        || previous.width() <= canvas.width() + 1.
        || editor.pending_frame.is_some()
    {
        return;
    }
    // Project the previous viewport into the current screen coordinates. Both
    // camera projections scale with viewport height and share the same center ray.
    let old_width = previous.width() * (canvas.height() / previous.height());
    if old_width <= canvas.width() + 1. {
        return;
    }
    let old_aperture =
        Rect::from_center_size(canvas.center(), egui::vec2(old_width, canvas.height()));
    let mostly_visible = |bounds: Rect, aperture: Rect| {
        let visible = bounds.intersect(aperture);
        visible.is_positive() && visible.area() >= bounds.area() * 0.5
    };
    let mut visible_before = false;
    for body in bodies(editor)
        .iter()
        .filter(|body| displayed_selection(editor, body))
    {
        if let Some(bounds) = projected_bounds(editor, body) {
            if mostly_visible(bounds, canvas) {
                return;
            }
            visible_before |= mostly_visible(bounds, old_aperture);
        }
    }
    if visible_before {
        let distance = editor.view.distance;
        fit_contents(editor, FrameTarget::DisplayedSelection);
        editor.view.distance = editor.view.distance.max(distance);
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

/// Temporary camera framing belongs to a floating source task, never to authored geometry.
/// Closing restores the previous camera only while the user has not moved it independently.
pub(crate) struct EditorFraming {
    before: camera::View,
    framed: camera::View,
    canvas: bevy_egui::egui::Rect,
    occupied: bevy_egui::egui::Rect,
    request: u64,
    whole_scope: bool,
    feature_fit: Option<ResizeFrame>,
}
impl EditorFraming {
    pub fn new(editor: &Editor) -> Self {
        Self {
            before: editor.view.clone(),
            framed: editor.view.clone(),
            canvas: bevy_egui::egui::Rect::NOTHING,
            occupied: bevy_egui::egui::Rect::NOTHING,
            request: editor.frame_request,
            whole_scope: false,
            feature_fit: None,
        }
    }
    pub(crate) fn for_feature(editor: &mut Editor) -> Self {
        let mut framing = Self::new(editor);
        if model_view_is_fitted(editor) {
            // The Task Panel owns layout changes until this fitted view is restored.
            framing.feature_fit = editor.resize_frame.take();
        }
        framing
    }
    pub fn whole_scope(editor: &Editor) -> Self {
        Self {
            whole_scope: true,
            ..Self::new(editor)
        }
    }
    pub(crate) fn fit_initial_pair(
        &mut self,
        editor: &mut Editor,
        parts: [crate::assembly::Address; 2],
    ) {
        fit_contents(editor, FrameTarget::Bodies(parts.into()));
        self.framed = editor.view.clone();
        self.canvas = editor.canvas;
    }

    /// Keep a previously fitted Solid visible as the task opens or the canvas resizes.
    pub(crate) fn fit_feature_layout(
        &mut self,
        editor: &mut Editor,
        solid: &ObjectId,
        panel: bevy_egui::egui::Rect,
    ) {
        if self.feature_fit.is_none() {
            return;
        }
        if editor.view != self.framed || editor.frame_request != self.request {
            self.feature_fit = None;
            return;
        }
        if self.canvas == editor.canvas || !panel.is_positive() || !editor.canvas.is_positive() {
            return;
        }
        let Some(body) = bodies(editor)
            .into_iter()
            .find(|body| body.address.scope == editor.occurrence && &body.address.object == solid)
        else {
            self.canvas = editor.canvas;
            return;
        };
        let Some((low, high)) = body_bounds(editor, &body) else {
            if !editor.assets.is_loading() {
                self.canvas = editor.canvas;
            }
            return;
        };
        self.canvas = editor.canvas;
        let available = crate::workbench::design_overlay::model_frame_rect(editor);
        if available.is_positive()
            && !available.intersects(panel)
            && projected_pose_bounds(editor, body.pose, (low, high))
                .is_some_and(|bounds| !available.contains_rect(bounds))
        {
            let distance = editor.view.distance;
            fit_canvas_points(
                &mut editor.view,
                &body_corners(body.pose, low, high),
                editor.canvas,
                available,
                distance,
            );
            self.framed = editor.view.clone();
        }
    }

    /// Contextual panels preserve the camera until the user deliberately frames the model.
    pub fn update_panel(&mut self, editor: &mut Editor, occupied: bevy_egui::egui::Rect) {
        if self.request == editor.frame_request {
            return;
        }
        self.update(editor, occupied);
    }
    pub fn update(&mut self, editor: &mut Editor, occupied: bevy_egui::egui::Rect) {
        let requested = self.request != editor.frame_request;
        if !editor.canvas.is_finite()
            || (!requested
                && (editor.view != self.framed
                    || (self.canvas == editor.canvas && self.occupied == occupied)))
        {
            return;
        }
        self.request = editor.frame_request;
        if requested {
            // Preserve the deliberate full-canvas view when this temporary task closes.
            self.before = editor.view.clone();
        }
        self.canvas = editor.canvas;
        self.occupied = occupied;
        let mut left = editor.canvas;
        left.max.x = (occupied.left() - 24.).clamp(left.left(), left.right());
        let mut right = editor.canvas;
        right.min.x = (occupied.right() + 24.).clamp(right.left(), right.right());
        let available = if left.width() >= right.width() {
            left
        } else {
            right
        };
        if available.width() < 240. || available.height() < 120. {
            return;
        }
        if !requested || self.whole_scope {
            let target = if self.whole_scope {
                FrameTarget::All
            } else {
                FrameTarget::Selection
            };
            let _ = fit_contents_in(editor, target, available);
            self.framed = editor.view.clone();
            return;
        }
        if editor.pending_frame.is_some() {
            return;
        }
        let full_margin = (editor.canvas.height() / editor.canvas.width().max(1.)).max(1.);
        let available_margin = (available.height() / available.width()).max(1.);
        editor.view.distance *= available_margin / full_margin;
        let offset = available.center() - editor.canvas.center();
        let scale = editor.view.distance * camera::VERTICAL_FACTOR / editor.canvas.height();
        let orientation = editor.view.transform().rotation;
        let shift = orientation * Vec3::new(-offset.x, offset.y, 0.) * scale;
        editor.view.pivot = camera::canonical(camera::point(editor.view.pivot) + shift);
        self.framed = editor.view.clone();
    }
    pub(crate) fn restored_view(&self, editor: &Editor) -> camera::View {
        if editor.view == self.framed && editor.frame_request == self.request {
            self.before.clone()
        } else {
            editor.view.clone()
        }
    }
    pub fn restore(self, editor: &mut Editor) {
        if editor.view == self.framed && editor.frame_request == self.request {
            editor.view = self.before;
            if let Some(fit) = self.feature_fit {
                editor.resize_frame = Some(fit);
            }
        }
    }
}
pub fn fit(editor: &mut Editor) {
    editor.system_follow = None;
    frame(editor, FrameTarget::Selection);
}

pub(crate) fn fit_pair(editor: &mut Editor, parts: [crate::assembly::Address; 2]) {
    fit_bodies(editor, parts.into());
}
pub(crate) fn fit_bodies(editor: &mut Editor, bodies: Vec<crate::assembly::Address>) {
    frame(editor, FrameTarget::Bodies(bodies));
}
fn fit_contents(editor: &mut Editor, target: FrameTarget) {
    let _ = fit_contents_in(editor, target, editor.canvas);
}

fn fit_contents_in(
    editor: &mut Editor,
    mut target: FrameTarget,
    available: bevy_egui::egui::Rect,
) -> Option<FrameTarget> {
    editor.pending_frame = None;
    if matches!(target, FrameTarget::Selection)
        && let Some(pose) = crate::scene_ui::frame::selected_pose(editor)
    {
        editor.view.pivot = pose.position;
        return None;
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
        return None;
    };
    if !editor.canvas.is_finite() || !editor.canvas.is_positive() || !available.is_positive() {
        fit_points(&mut editor.view, &points, 1.);
        return None;
    }
    fit_canvas_points(
        &mut editor.view,
        &points,
        editor.canvas,
        available,
        camera::MIN_DISTANCE,
    );
    (!points.is_empty()).then_some(target)
}

fn fit_canvas_points(
    view: &mut camera::View,
    points: &[Vec3],
    canvas: bevy_egui::egui::Rect,
    available: bevy_egui::egui::Rect,
    minimum_distance: f32,
) {
    let height = canvas.height();
    let size = Vec2::new(available.width(), available.height()) / height;
    let offset = available.center() - canvas.center();
    let offset = Vec2::new(offset.x, -offset.y) / height;
    fit_points_in(view, points, size, offset, minimum_distance);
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
            FrameTarget::DisplayedSelection => displayed_selection(editor, b),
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
    for b in filtered {
        if let Some((low, high)) = body_bounds(editor, b) {
            points.extend(body_corners(b.pose, low, high));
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
        if let Some(asset) = prepared {
            return Some(asset.bounds);
        }
        return unmodified_cad_stock(geometry).and_then(|stock| geometry_bounds(&stock, None));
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
    fit_points_in(
        view,
        points,
        Vec2::new(aspect, 1.),
        Vec2::ZERO,
        camera::MIN_DISTANCE,
    );
}

fn fit_points_in(
    view: &mut camera::View,
    points: &[Vec3],
    size: Vec2,
    offset: Vec2,
    minimum_distance: f32,
) {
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
        let size = size * (camera::VERTICAL_FACTOR * 0.5 * 0.78);
        let offset = offset * camera::VERTICAL_FACTOR;
        let distance = points.iter().fold(minimum_distance, |distance, point| {
            let point = inverse * (*point - center);
            // In perspective the screen-space offset varies with the point’s depth.
            let planar = if view.orthographic {
                point.truncate()
            } else {
                point.truncate() + offset * point.z
            };
            let transverse = (planar.abs() / size).max_element();
            let required = if view.orthographic {
                transverse.max(point.z.abs() / 99.)
            } else {
                (transverse + point.z).max(point.z + camera::MIN_DISTANCE)
            };
            distance.max(required)
        });
        view.distance = distance.clamp(camera::MIN_DISTANCE, 100000.);
        view.pivot = camera::canonical(center - orientation * (offset * view.distance).extend(0.));
    }
}

fn cad_preview(editor: &Editor) -> Option<crate::construction::SolidPreview<'_>> {
    crate::construction::sketch::solid_preview(editor)
        .or_else(|| crate::construction::cad_modifier_preview(editor))
}

fn cad_previews(editor: &Editor) -> impl Iterator<Item = crate::construction::SolidPreview<'_>> {
    (!runtime(editor))
        .then_some(editor)
        .into_iter()
        .flat_map(|editor| {
            cad_preview(editor)
                .into_iter()
                .chain(crate::construction::sketch::additional_solid_previews(
                    editor,
                ))
                .chain(crate::construction::cad_dimension_previews(editor))
        })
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

fn component_coloring_active(editor: &Editor) -> bool {
    editor.view.cad_display == camera::CadDisplay::ColorByComponent
        && crate::workbench::activity::design_active(editor)
        && !runtime(editor)
        && cad_previews(editor).next().is_none()
        && !crate::construction::sketch::drawing_active(editor)
        && editor.construction.placing.is_none()
        && crate::assembly_ui::placement_child(editor).is_none()
        && crate::workbench::spatial::preview_graph(editor).is_none()
}

pub(crate) fn component_browser_colors(
    editor: &Editor,
) -> Option<BTreeMap<Vec<InstanceId>, [f64; 4]>> {
    component_coloring_active(editor).then(|| component_colors(editor, &[]))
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
    address: &crate::assembly::Address,
    transform: Transform,
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) {
    if let Some(cap) = cut.and_then(section::Cut::finish) {
        let [red, green, blue] = crate::construction::cad_timeline::solid_color(&address.object)
            .map(|channel| f32::from(channel) / 255.);
        let material = StandardMaterial {
            base_color: Color::srgb(red, green, blue),
            unlit: true,
            ..default()
        };
        commands.spawn((
            PreviewBody,
            SectionCap(address.clone()),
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
    let cad = cad_previews(&editor)
        .map(|preview| {
            let color = if preview.replace.is_none() {
                crate::ui::theme::ACCENT
                    .color()
                    .to_array()
                    .map(|channel| f64::from(channel) / 255.)
            } else {
                let material = editor
                    .document()
                    .and_then(|doc| preview.solid.physical.resolve(doc.materials()));
                preview.solid.visual.surface_color(material.as_ref())
            };
            (preview, color)
        })
        .collect::<Vec<_>>();
    let cad_stamp = cad
        .iter()
        .map(|(preview, color)| CadPreviewStamp {
            key: preview.geometry.key.clone(),
            cache_key: preview.geometry.asset.cache_key,
            replace: preview.replace.map(|id| crate::assembly::Address {
                scope: editor.occurrence.clone(),
                object: id.clone(),
            }),
            pose: preview.pose,
            color: *color,
            material_change: match &preview.geometry.feature {
                Some(FeaturePreview::Added(asset) | FeaturePreview::Removed(asset)) => {
                    Some(asset.cache_key)
                }
                _ => None,
            },
        })
        .collect();
    let edited_sketch_solids = crate::construction::sketch::edited_sketch_solids(&editor);
    let editing_sketch = crate::construction::sketch::drawing_active(&editor)
        && !crate::construction::sketch::picking_plane(&editor)
        && !crate::construction::sketch::projection_view_active(&editor);
    let color_by_component = component_coloring_active(&editor);
    let section_active = section::active(&editor);
    let section_projection = section::projection(&editor);
    if cache.revision == Some(editor.revision)
        && cache.collision_visible == editor.view.collisions
        && cache.color_by_component == color_by_component
        && cache.section_active == section_active
        && cache.section == section_projection
        && cache.cad_preview == cad_stamp
        && cache.edited_sketch_solids == edited_sketch_solids
        && cache.editing_sketch == editing_sketch
    {
        return;
    }
    cache.revision = Some(editor.revision);
    cache.editing_sketch = editing_sketch;
    cache.color_by_component = color_by_component;
    cache.section_active = section_active;
    cache.section = section_projection;
    let previous_cad = std::mem::replace(&mut cache.cad_preview, cad_stamp);
    for entity in cache.reference_entities.drain(..) {
        commands.entity(entity).despawn();
    }
    let capture = if runtime(&editor) {
        editor
            .displayed_run()
            .observation
            .as_ref()
            .map(|o| format!("run:{}:{}", o.identity.run, o.identity.generation.get()))
    } else {
        None
    };
    let projected = bodies(&editor);
    if capture.is_some()
        && previous_cad.is_empty()
        && cache.capture == capture
        && cache.collision_visible == editor.view.collisions
        && projected.len() == cache.bodies.len()
        && projected.iter().zip(&cache.bodies).all(|(a, b)| {
            a.address == b.address
                && a.asset == b.asset
                && a.geometry == b.geometry
                && a.color == b.color
                && a.import_color == b.import_color
                && a.solid_color == b.solid_color
        })
    {
        // A captured world has immutable geometry. Motion must not recreate entities,
        // ground meshes or materials on every physics observation.
        let poses = projected
            .iter()
            .map(|body| (&body.address, body))
            .collect::<BTreeMap<_, _>>();
        for (_, address, mut transform) in &mut old {
            let Some(body) = address.and_then(|address| poses.get(&address.0)) else {
                continue;
            };
            let pose = Transform::from_translation(camera::point(body.pose.position))
                .with_rotation(camera::rotation(body.pose.rotation));
            if *transform != pose {
                *transform = pose;
            }
        }
        cache.bodies = projected;
        return;
    }
    cache.capture = capture;
    for (entity, _, _) in &old {
        commands.entity(entity).despawn();
    }
    cache.bodies = projected;
    let preview = std::mem::take(&mut cache.bodies);
    let colors = color_by_component.then(|| component_colors(&editor, &preview));
    let captured = cache.capture.is_some();
    let join_stock_ids: BTreeSet<_> = cad
        .iter()
        .filter_map(|(operation, _)| {
            let id = operation.replace?;
            let keep = matches!(&operation.geometry.feature, Some(FeaturePreview::Added(_)))
                && preview.iter().any(|body| {
                    body.address.scope == editor.occurrence
                        && &body.address.object == id
                        && body
                            .asset
                            .as_ref()
                            .and_then(|key| asset(&editor, key))
                            .is_some()
                });
            keep.then_some(id)
        })
        .collect();
    let replaced_ids: BTreeSet<_> = cad
        .iter()
        .filter_map(|(operation, _)| operation.replace)
        .filter(|id| !join_stock_ids.contains(id))
        .collect();
    let replaces = |body: &Body| {
        editor.occurrence == body.address.scope && replaced_ids.contains(&body.address.object)
    };
    let hides_linked_solid = |body: &Body| {
        body.address.scope == editor.occurrence
            && edited_sketch_solids.contains(&body.address.object)
    };
    // Keep contextual geometry visible without putting opaque faces behind the
    // Sketch ink. Plane selection still needs the ordinary shaded model.
    let sketch_reference = editing_sketch.then(|| {
        reference_material(
            &mut cache.reference_materials.sketch,
            &mut materials,
            palette::SKETCH_REFERENCE,
            true,
        )
    });
    for body in preview
        .iter()
        .filter(|body| !replaces(body) && !hides_linked_solid(body))
    {
        let transform = Transform::from_translation(camera::point(body.pose.position))
            .with_rotation(camera::rotation(body.pose.rotation));
        let inspection_color = colors
            .as_ref()
            .and_then(|colors| colors.get(&body.address.scope))
            .map(|&[r, g, b, _]| [r, g, b, body.color[3]]);
        let prepared = body.asset.as_ref().and_then(|k| asset(editor.as_ref(), k));
        // Keep new analytic stock visible until the CAD worker prepares topology.
        let fallback = prepared
            .is_none()
            .then(|| unmodified_cad_stock(&body.geometry))
            .flatten();
        let geometry = fallback.as_ref().unwrap_or(&body.geometry);
        let Some(mesh) = mesh(geometry) else {
            let Some(asset) = prepared else {
                continue;
            };
            let gpu = cache
                .gpu
                .get(asset, &mut meshes, &mut materials, &mut images);
            let uniform = sketch_reference.clone().or_else(|| {
                body.solid_color
                    .then(|| materials.add(solid_material(inspection_color.unwrap_or(body.color))))
            });
            let recolor = inspection_color
                .map(|[r, g, b, _]| [r, g, b])
                .or(body.import_color)
                .filter(|_| sketch_reference.is_none());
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
            let mut outline = cad_edges::Outline::from_asset(asset)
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
                    ProjectedBody(body.address.clone()),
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
                if sketch_reference.is_some()
                    || (has_emitter
                        && asset.materials[p.material].alpha == crate::imported::Alpha::Blend)
                {
                    surface.insert(bevy::light::NotShadowCaster);
                }
            }
            section_cap(
                cut,
                &body.address,
                transform,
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
        let material = sketch_reference.clone().unwrap_or_else(|| {
            materials.add(solid_material(inspection_color.unwrap_or(body.color)))
        });
        let mut surface = commands.spawn((
            PreviewBody,
            ProjectedBody(body.address.clone()),
            Mesh3d(meshes.add(mesh)),
            selection::SurfaceMaterial::new(material.clone()),
            MeshMaterial3d(material),
            transform,
        ));
        if let Some(outline) = cad_edges::Outline::primitive(geometry)
            .and_then(|outline| outline.sectioned(cut.as_ref()))
        {
            surface.insert(outline);
        }
        if sketch_reference.is_some() {
            surface.insert(bevy::light::NotShadowCaster);
        }
        section_cap(
            cut,
            &body.address,
            transform,
            &mut commands,
            &mut meshes,
            &mut materials,
        );
    }
    for (preview, color) in &cad {
        let join_stock_visible = preview
            .replace
            .is_some_and(|id| join_stock_ids.contains(id));
        let transform = Transform::from_translation(camera::point(preview.pose.position))
            .with_rotation(camera::rotation(preview.pose.rotation));
        let change = match &preview.geometry.feature {
            Some(FeaturePreview::Added(asset)) if join_stock_visible => {
                Some((asset.as_ref(), CAD_ADDED))
            }
            Some(FeaturePreview::Removed(asset)) => Some((asset.as_ref(), CAD_REMOVED)),
            _ => None,
        };
        let result = (!join_stock_visible).then_some((preview.geometry.asset.as_ref(), *color));
        for (asset, color) in result.into_iter().chain(change) {
            let gpu = cache
                .gpu
                .get(asset, &mut meshes, &mut materials, &mut images);
            let material = materials.add(solid_material(color));
            for (index, mesh) in gpu.meshes.iter().enumerate() {
                let mut surface = commands.spawn((
                    PreviewBody,
                    Mesh3d(mesh.clone()),
                    MeshMaterial3d(material.clone()),
                    transform,
                    bevy::light::NotShadowCaster,
                ));
                if index == 0
                    && let Some(outline) = cad_edges::Outline::from_asset(asset)
                {
                    surface.insert(outline);
                }
            }
        }
    }
    let references = if section_active {
        Vec::new()
    } else {
        modeling_context::references(&editor)
    };
    for reference in references {
        let (handle, color, unlit) = match &reference.target {
            modeling_context::Target::Assembly(_) if editing_sketch => (
                &mut cache.reference_materials.sketch,
                palette::SKETCH_REFERENCE,
                true,
            ),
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
        cache.collision_edges.retain(|address, _| {
            preview
                .iter()
                .any(|b| &b.address == address && !replaces(b) && !hides_linked_solid(b))
        });
        for body in preview
            .iter()
            .filter(|body| !replaces(body) && !hides_linked_solid(body))
        {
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
    cache.edited_sketch_solids = edited_sketch_solids;
    cache.bodies = preview;
    let live = live_asset_keys(&editor);
    cache
        .gpu
        .retain(&live, &mut meshes, &mut materials, &mut images);
}
/// Draw the existing qualified physics shapes, never a visual-mesh or bounds substitute.
fn collision_solid<'a>(editor: &'a Editor, body: &Body) -> Option<&'a crate::source::Solid> {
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
    mount: mount_marker::Cache,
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
    overlays: (Gizmos, Gizmos<mount_marker::ConnectionGizmos>),
    mut state: Local<CameraState>,
) {
    let Ok(window) = windows.single() else {
        return;
    };
    let (mut gizmos, mut connection_mounts) = overlays;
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
    let observation = runtime(&editor)
        .then(|| editor.displayed_run().observation.as_deref())
        .flatten();
    let mark_size = f64::from(editor.view.distance) * 0.016;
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
        Vec::new()
    } else {
        bodies(&editor)
    };
    mount_marker::draw(
        &mut gizmos,
        &mut connection_mounts,
        &editor,
        &displayed,
        &mut state.mount,
    );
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
        let selected = displayed_selection(&editor, &body);
        if selected
            && editor.view.mass_centers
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
        lighting::lights_on_body(&editor, &body.address, |_, pose, rgb, beam, on| {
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
        });
        {
            let runtime = runtime(&editor);
            let resolved = if runtime {
                editor.displayed_run().prepared.as_ref().map(|p| &p.root)
            } else {
                editor.resolved.as_ref()
            };
            if let Some(root) = resolved
                && let Some(occurrence) = root
                    .occurrences
                    .iter()
                    .find(|o| o.path.instances == body.address.scope)
                && let crate::source::Definition::Assembly(component) =
                    root.definitions[&occurrence.source].document.definition()
            {
                for port in component.charge_ports.iter().filter(|p| {
                    editor.view.capability_frames
                        && p.body == body.address.object
                        && selected_capability(&editor, &body, &p.id)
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
                    editor.view.capability_frames
                        && s.body == body.address.object
                        && selected_capability(&editor, &body, &s.id)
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
    }

    let captured_ground = captured_ground(&editor);
    let sketch_guides = crate::construction::sketch::drawing_active(&editor)
        && !crate::construction::sketch::picking_plane(&editor);
    let grid_visible = !sketch_guides && editor.view.grid_visible(captured_ground);
    let axes_visible = editor.view.axes_visible(captured_ground)
        && !sketch_guides
        && !crate::construction::sketch::operation_active(&editor);
    if grid_visible || axes_visible {
        grid::draw(
            &mut gizmos,
            &editor.view,
            f64::from(rect.width() / rect.height().max(1.)),
            grid_visible,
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
pub(crate) fn modeling_reference_at(
    editor: &Editor,
    position: bevy_egui::egui::Pos2,
) -> Option<modeling_context::Target> {
    if !editor.canvas.contains(position) {
        return None;
    }
    let (ray, range) = surface_ray(editor, position)?;
    reference_hit(editor, &ray, range).map(|(_, hit)| hit.target)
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

fn local_authoring_body(
    editor: &Editor,
    address: &crate::assembly::Address,
) -> Result<Body, String> {
    let graph = editor
        .graph
        .as_ref()
        .ok_or("Component geometry is unresolved.")?;
    let authored = graph
        .bodies
        .get(address)
        .filter(|body| Some(&body.source) == editor.active.as_ref())
        .ok_or("The selected Solid is unavailable in this Component.")?;
    let frame = graph
        .placements
        .get(&editor.occurrence)
        .copied()
        .ok_or("The Component frame is unresolved.")?;
    let displayed = bodies(editor)
        .into_iter()
        .find(|body| &body.address == address)
        .ok_or("The selected Solid is outside the active viewport.")?;
    if displayed.pose != crate::mechanics::relative(frame, authored.pose)
        || displayed.geometry != authored.solid.geometry
    {
        return Err("Finish the current preview before picking exact geometry.".into());
    }
    Ok(displayed)
}

pub(crate) fn pick_joint_reference(
    editor: &Editor,
    hit: &SurfaceHit,
    cursor: bevy_egui::egui::Pos2,
    kind: crate::assets::step::PickKind,
) -> Result<crate::preparation::Job<Option<crate::assets::step::PickHit>>, String> {
    pick_exact_reference(editor, hit, cursor, kind, None)
}

pub(crate) fn pick_exact_reference(
    editor: &Editor,
    hit: &SurfaceHit,
    cursor: bevy_egui::egui::Pos2,
    kind: crate::assets::step::PickKind,
    fallback: Option<crate::assets::step::PickKind>,
) -> Result<crate::preparation::Job<Option<crate::assets::step::PickHit>>, String> {
    use crate::assets::step::PickRay;
    if !editor.editable() || runtime(editor) || hit.body.scope != editor.occurrence {
        return Err("Choose geometry on an editable Solid in this Component.".into());
    }
    let body = bodies(editor)
        .into_iter()
        .find(|body| body.address == hit.body)
        .ok_or("The selected Solid is unavailable.")?;
    let asset = body
        .asset
        .as_ref()
        .and_then(|key| editor.assets.ready.get(key))
        .cloned();
    let (ray, range) = surface_ray(editor, cursor).ok_or("The viewport ray is unavailable.")?;
    let tolerance = pick_tolerance(editor, cursor, &ray, hit.position)
        .ok_or("The viewport scale is unavailable.")?;
    let request = move |kind| PickRay {
        kind,
        origin: ray.origin.to_array(),
        direction: ray.dir.to_array(),
        range,
        tolerance,
    };
    Ok(crate::preparation::Job::spawn(move |cancel| {
        let pick = |kind| {
            crate::assets::pick_reference(
                &body.geometry,
                asset.as_deref(),
                body.pose,
                request(kind),
                &cancel,
            )
        };
        let hit = pick(kind)?;
        match (hit, fallback) {
            (None, Some(kind)) => pick(kind),
            (hit, _) => Ok(hit),
        }
    }))
}

fn pick_tolerance(
    editor: &Editor,
    cursor: bevy_egui::egui::Pos2,
    ray: &Ray,
    point: [f64; 3],
) -> Option<f64> {
    let horizontal = if editor.canvas.right() - cursor.x >= 6. {
        6.
    } else {
        -6.
    };
    let (adjacent, _) = surface_ray(editor, cursor + bevy_egui::egui::vec2(horizontal, 0.))?;
    let point = Vector::from_array(point);
    let depth = (point - ray.origin).dot(ray.dir);
    let displacement = (adjacent.origin + depth * adjacent.dir - point).length();
    Some(displacement.max(1e-6))
}

pub(crate) fn prepare_stock_edge(
    editor: &Editor,
    address: &crate::assembly::Address,
    cursor: bevy_egui::egui::Pos2,
) -> Result<
    (
        crate::assets::StockPick<Option<crate::assets::StockEdgeHit>>,
        Pose,
    ),
    String,
> {
    StockSelection::capture(
        editor,
        address,
        cursor,
        "Select a straight base edge on the selected Solid.",
    )?
    .edge(editor)
}

pub(crate) fn resolve_stock_edge(
    editor: &Editor,
    solid: &ObjectId,
    reference: crate::source::CadEdge,
    before: Option<&ObjectId>,
) -> Result<
    (
        crate::assets::StockPick<crate::imported::DisplaySegment>,
        Pose,
    ),
    String,
> {
    let address = crate::assembly::Address {
        scope: editor.occurrence.clone(),
        object: solid.clone(),
    };
    let displayed = local_authoring_body(editor, &address)?;
    let inputs = || {
        let Geometry::Cad(cad) = &displayed.geometry else {
            return None;
        };
        let key = displayed.asset.as_ref()?;
        Some((
            editor.resolved.as_ref()?,
            editor.active.as_deref()?,
            cad,
            key,
            editor.assets.ready.get(key)?.as_ref(),
        ))
    };
    let (root, owner, cad, key, asset) =
        inputs().ok_or("Wait for the Solid's exact geometry to finish rebuilding.")?;
    let pick = crate::assets::resolve_stock_edge(root, owner, cad, key, asset, reference, before)?;
    Ok((pick, displayed.pose))
}

pub(crate) fn prepare_stock_face(
    editor: &Editor,
    address: &crate::assembly::Address,
    cursor: bevy_egui::egui::Pos2,
) -> Result<
    (
        crate::assets::StockPick<crate::assets::step::StockFaceReport>,
        Pose,
    ),
    String,
> {
    StockSelection::capture(
        editor,
        address,
        cursor,
        "Select a planar face on the selected Solid.",
    )?
    .face(editor)
}

/// A viewport selection in the Solid's local geometry, independent of later camera motion.
pub(crate) struct StockSelection {
    pub(crate) address: crate::assembly::Address,
    owner: std::path::PathBuf,
    key: crate::assets::Key,
    pose: Pose,
    ray: crate::assets::step::PickRay,
}

impl StockSelection {
    pub(crate) fn capture(
        editor: &Editor,
        address: &crate::assembly::Address,
        cursor: bevy_egui::egui::Pos2,
        miss_hint: &str,
    ) -> Result<Self, String> {
        Self::capture_ray(editor, address, cursor, false, miss_hint)
    }

    pub(crate) fn capture_feature(
        editor: &Editor,
        address: &crate::assembly::Address,
        cursor: bevy_egui::egui::Pos2,
    ) -> Result<Self, String> {
        Self::capture_ray(
            editor,
            address,
            cursor,
            true,
            "Click the selected Solid in the viewport.",
        )
    }

    fn capture_ray(
        editor: &Editor,
        address: &crate::assembly::Address,
        cursor: bevy_egui::egui::Pos2,
        allow_through: bool,
        miss_hint: &str,
    ) -> Result<Self, String> {
        use crate::assets::step::{PickKind, PickRay};
        use bevy::math::{DQuat, DVec3};

        if runtime(editor)
            || !editor.editable()
            || !editor.has_current_occurrence()
            || address.scope != editor.occurrence
            || editor.construction.placing.is_some()
            || !editor.canvas.contains(cursor)
        {
            return Err("Choose geometry on the visible editable CAD Solid.".into());
        }
        let displayed = local_authoring_body(editor, address)?;
        if !matches!(displayed.geometry, Geometry::Cad(_)) {
            return Err("Choose geometry on a Solid with CAD history.".into());
        }
        let key = displayed
            .asset
            .ok_or("The selected Solid's exact geometry is unavailable.")?;
        let owner = editor.active.clone().ok_or("Open the Solid's Component.")?;
        let point = match surface(editor, cursor) {
            Some(hit) if &hit.body == address => hit.position,
            None if allow_through => displayed.pose.position,
            _ => return Err(miss_hint.into()),
        };
        let (ray, range) = surface_ray(editor, cursor).ok_or("The viewport ray is unavailable.")?;
        let tolerance = pick_tolerance(editor, cursor, &ray, point)
            .ok_or("The viewport scale is unavailable.")?;
        let origin = DVec3::from_array(ray.origin.to_array());
        let direction = DVec3::from_array(ray.dir.to_array());
        let inverse = DQuat::from_array(displayed.pose.rotation).conjugate();
        Ok(Self {
            address: address.clone(),
            owner,
            key,
            pose: displayed.pose,
            ray: PickRay {
                kind: PickKind::StockFace,
                origin: (inverse * (origin - DVec3::from_array(displayed.pose.position)))
                    .to_array(),
                direction: (inverse * direction).to_array(),
                range,
                tolerance,
            },
        })
    }

    pub(crate) fn edge(
        &self,
        editor: &Editor,
    ) -> Result<
        (
            crate::assets::StockPick<Option<crate::assets::StockEdgeHit>>,
            Pose,
        ),
        String,
    > {
        self.prepare(
            editor,
            crate::assets::step::PickKind::Edge,
            crate::assets::prepare_stock_edge,
        )
    }

    pub(crate) fn face(
        &self,
        editor: &Editor,
    ) -> Result<
        (
            crate::assets::StockPick<crate::assets::step::StockFaceReport>,
            Pose,
        ),
        String,
    > {
        self.prepare(
            editor,
            crate::assets::step::PickKind::StockFace,
            crate::assets::prepare_stock_face,
        )
    }

    pub(crate) fn repeat_source(
        &self,
        editor: &Editor,
    ) -> Result<crate::preparation::Job<Option<ObjectId>>, String> {
        self.prepare(
            editor,
            crate::assets::step::PickKind::Face,
            crate::assets::prepare_repeat_source,
        )
        .map(|(pick, _)| pick.job)
    }

    fn current_body(&self, editor: &Editor) -> Result<Body, String> {
        if editor.active.as_ref() != Some(&self.owner) || self.address.scope != editor.occurrence {
            return Err("Choose geometry on the active Component.".into());
        }
        let displayed = local_authoring_body(editor, &self.address)?;
        if displayed.asset.as_ref() != Some(&self.key) || displayed.pose != self.pose {
            return Err("Geometry changed. Choose the reference again in the viewport.".into());
        }
        Ok(displayed)
    }

    fn prepare<T>(
        &self,
        editor: &Editor,
        kind: crate::assets::step::PickKind,
        prepare: impl FnOnce(
            &crate::resolution::ResolvedRoot,
            &std::path::Path,
            &crate::source::CadGeometry,
            &crate::assets::Key,
            &crate::imported::Asset,
            crate::assets::step::PickRay,
        ) -> Result<crate::assets::StockPick<T>, String>,
    ) -> Result<(crate::assets::StockPick<T>, Pose), String> {
        let displayed = self.current_body(editor)?;
        let Geometry::Cad(cad) = &displayed.geometry else {
            return Err("Choose geometry on a Solid with CAD history.".into());
        };
        let asset = editor
            .assets
            .ready
            .get(&self.key)
            .ok_or("Wait for the selected Solid's exact geometry to finish rebuilding.")?;
        let root = editor
            .resolved
            .as_ref()
            .ok_or("Component geometry is unresolved.")?;
        let ray = crate::assets::step::PickRay { kind, ..self.ray };
        let pick = prepare(root, &self.owner, cad, &self.key, asset, ray)?;
        Ok((pick, self.pose))
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum PlanarTarget {
    Solid(crate::assembly::Address),
    Reference(modeling_context::Target),
}

#[derive(Clone)]
pub(crate) struct PlanarFacePick {
    pub(crate) revision: SourceDigest,
    pub(crate) target: PlanarTarget,
    geometry: Geometry,
    prepared: Option<Arc<crate::imported::Asset>>,
    pose: Pose,
    ray: Ray,
    range: f64,
}

impl PlanarFacePick {
    pub(crate) fn start(self) -> crate::preparation::Job<crate::assets::PlanarFace> {
        crate::preparation::Job::spawn(move |cancel| {
            crate::assets::planar_face(
                &self.geometry,
                self.prepared.as_deref(),
                self.pose,
                self.ray.origin.to_array(),
                self.ray.dir.to_array(),
                self.range,
                &cancel,
            )
        })
    }

    pub(crate) fn section(
        self,
        editor: &Editor,
        cursor: bevy_egui::egui::Pos2,
        plane: Pose,
        target: crate::assets::step::SectionTarget,
    ) -> Result<crate::preparation::Job<crate::assets::step::SketchSection>, String> {
        use crate::assets::step::{PickKind, PickRay, SectionTarget};
        let tolerance = if target == SectionTarget::Edge {
            let point = match &self.target {
                PlanarTarget::Solid(_) => surface(editor, cursor).map(|hit| hit.position),
                PlanarTarget::Reference(_) => reference_hit(editor, &self.ray, self.range)
                    .map(|(depth, _)| self.ray.point_at(depth).to_array()),
            };
            point
                .and_then(|point| pick_tolerance(editor, cursor, &self.ray, point))
                .ok_or("The viewport scale is unavailable.")?
        } else {
            0.
        };
        let ray = PickRay {
            kind: PickKind::Face,
            origin: self.ray.origin.to_array(),
            direction: self.ray.dir.to_array(),
            range: self.range,
            tolerance,
        };
        Ok(crate::preparation::Job::spawn(move |cancel| {
            crate::assets::sketch_section(
                &self.geometry,
                self.prepared.as_deref(),
                self.pose,
                plane,
                target,
                ray,
                &cancel,
            )
        }))
    }

    pub(crate) fn same_sample(&self, other: &Self) -> bool {
        let key = |pick: &Self| pick.prepared.as_ref().map(|asset| asset.cache_key);
        self.revision == other.revision
            && self.target == other.target
            && self.pose == other.pose
            && self.geometry == other.geometry
            && self.ray.origin == other.ray.origin
            && self.ray.dir == other.ray.dir
            && self.range == other.range
            && key(self) == key(other)
    }
}

/// Capture the foremost visible face candidate, including read-only modeling references.
pub(crate) fn planar_face_at(
    editor: &Editor,
    cursor: bevy_egui::egui::Pos2,
) -> Result<Option<PlanarFacePick>, String> {
    let Some((ray, range)) = surface_ray(editor, cursor) else {
        return Ok(None);
    };
    let solid = surface(editor, cursor)
        .filter(|hit| (Vector::from_array(hit.position) - ray.origin).dot(ray.dir) <= range);
    let reference = reference_hit(editor, &ray, range);
    let target = match (solid, reference) {
        (Some(solid), Some((depth, reference)))
            if depth + 1e-8 < (Vector::from_array(solid.position) - ray.origin).dot(ray.dir) =>
        {
            PlanarTarget::Reference(reference.target)
        }
        (Some(solid), _) => PlanarTarget::Solid(solid.body),
        (None, Some((_, reference))) => PlanarTarget::Reference(reference.target),
        (None, None) => return Ok(None),
    };
    capture_planar_face(editor, target, cursor).map(Some)
}

/// Capture the click before selecting the Solid can resize or reframe the viewport.
pub(crate) fn capture_planar_face(
    editor: &Editor,
    target: PlanarTarget,
    cursor: bevy_egui::egui::Pos2,
) -> Result<PlanarFacePick, String> {
    if runtime(editor)
        || !editor.editable()
        || !editor.has_current_occurrence()
        || !editor.document().is_some_and(|document| {
            document.kind() == crate::source::Kind::Component && !document.is_composite_component()
        })
    {
        return Err("Open an editable integrated Component to capture a planar face.".into());
    }
    if editor.construction.placing.is_some() {
        return Err("Finish Solid placement before capturing a planar face.".into());
    }
    if !editor.canvas.contains(cursor) {
        return Err("Choose a visible Solid or assembly reference.".into());
    }
    let (ray, range) = surface_ray(editor, cursor).ok_or("The viewport ray is unavailable.")?;
    let (geometry, pose, prepared) = match &target {
        PlanarTarget::Solid(address) if address.scope == editor.occurrence => {
            let displayed = local_authoring_body(editor, address)?;
            let prepared = displayed
                .asset
                .as_ref()
                .and_then(|key| editor.assets.ready.get(key))
                .cloned();
            (displayed.geometry, displayed.pose, prepared)
        }
        PlanarTarget::Solid(_) => return Err("Choose a Solid in the active Component.".into()),
        PlanarTarget::Reference(target) => {
            let (_, hit) = reference_hit(editor, &ray, range)
                .filter(|(_, hit)| &hit.target == target)
                .ok_or("Choose a visible modeling reference.")?;
            (hit.geometry.clone(), hit.pose, hit.asset.cloned())
        }
    };
    if geometry.requires_preparation() && prepared.is_none() {
        return Err("The selected Solid's exact CAD geometry is unavailable.".into());
    }
    if !crate::assets::SolidExport::supports(&geometry) {
        return Err("Choose an exact CAD Solid, STEP model or primitive.".into());
    }
    Ok(PlanarFacePick {
        revision: editor.authoring_digest()?,
        target,
        geometry,
        prepared,
        pose,
        ray,
        range,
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
    if prepared.is_none()
        && let Some(stock) = unmodified_cad_stock(geometry)
        && let Ok((shape, local)) = crate::mechanics::primitive(&stock)
    {
        return shape.cast_ray_and_get_normal(&(pose * local), ray, range, false);
    }
    let prepared = prepared?;
    let local = ray.inverse_transform_by(&pose);
    prepared.ray_hit(local.origin.to_array(), local.dir.to_array())?;
    prepared
        .primitives
        .iter()
        .filter_map(|p| p.surface.cast_ray_and_get_normal(&pose, ray, range, false))
        .min_by(|a, b| a.time_of_impact.total_cmp(&b.time_of_impact))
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
    let mut keys: BTreeSet<_> = editor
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
        .collect();
    for preview in cad_previews(editor) {
        keys.insert(preview.geometry.asset.cache_key);
        if let Some(FeaturePreview::Added(asset) | FeaturePreview::Removed(asset)) =
            &preview.geometry.feature
        {
            keys.insert(asset.cache_key);
        }
    }
    keys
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
    fn sketch_solids_are_translucent_only_after_the_plane_is_chosen() {
        let folder = tempfile::tempdir().unwrap();
        let component = folder.path().join("component.xml");
        let source = r#"<component schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi">
  <solid id="body" geometry="box" size="0.1 0.1 0.1" color="0.8 0.7 0.6 1"/>
  <sketch id="outline" plane="xy" offset="0"/>
  <primary body="body"/>
</component>"#;
        std::fs::write(&component, source).unwrap();
        let editor = Editor::testing(crate::documents::DocumentSession::open(&component).unwrap());
        let mut app = App::new();
        app.insert_resource(editor)
            .init_resource::<ProjectionCache>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .init_resource::<Assets<Image>>()
            .add_systems(Update, project);
        let surface = |app: &mut App| {
            let world = app.world_mut();
            let (material, shadow_disabled) = world
                .query_filtered::<(
                    &MeshMaterial3d<StandardMaterial>,
                    Has<bevy::light::NotShadowCaster>,
                ), With<ProjectedBody>>()
                .single(world)
                .unwrap();
            let assets = world.resource::<Assets<StandardMaterial>>();
            let material = assets.get(&material.0).unwrap();
            (material.base_color, material.alpha_mode, shadow_disabled)
        };
        app.update();
        let authored = surface(&mut app);
        crate::construction::begin_sketch(&mut app.world_mut().resource_mut::<Editor>());
        assert!(crate::construction::sketch::picking_plane(
            app.world().resource::<Editor>()
        ));
        app.update();
        assert_eq!(surface(&mut app), authored);

        assert!(crate::construction::sketch::cancel(
            &mut app.world_mut().resource_mut::<Editor>()
        ));
        crate::construction::open_sketch(
            &mut app.world_mut().resource_mut::<Editor>(),
            &ObjectId::new("outline").unwrap(),
        );
        app.update();
        assert_eq!(
            surface(&mut app),
            (Color::srgba(0.44, 0.58, 0.72, 0.16), AlphaMode::Blend, true)
        );
        assert!(crate::construction::sketch::cancel(
            &mut app.world_mut().resource_mut::<Editor>()
        ));
        app.update();
        assert_eq!(surface(&mut app), authored);
        assert_eq!(std::fs::read_to_string(component).unwrap(), source);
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
                .map(|(body, handle)| (body.0.clone(), assets.get(&handle.0).unwrap().base_color))
                .collect::<BTreeMap<_, _>>()
        };
        app.update();
        let authored = colors(&mut app);
        assert_eq!(authored.len(), 4);
        app.world_mut().resource_mut::<Editor>().view.cad_display =
            camera::CadDisplay::ColorByComponent;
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

        app.world_mut().resource_mut::<Editor>().view.cad_display =
            camera::CadDisplay::ShadedWithEdges;
        app.update();
        assert_eq!(authored, colors(&mut app));
        assert_eq!(std::fs::read_to_string(part).unwrap(), part_source);
        assert_eq!(std::fs::read_to_string(system).unwrap(), system_source);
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
        editor.view.cad_display = camera::CadDisplay::ColorByComponent;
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
        assert!(!app.world().resource::<ProjectionCache>().color_by_component);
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
        let address = world.get::<ProjectedBody>(entity).unwrap().0.clone();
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
        assert_ne!(selected, &original);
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
        assert!(
            materials.get(hovered).unwrap().base_color.to_linear().blue
                < selected_color.to_linear().blue,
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

        // A narrow Run data dock can crop the selected body even though both
        // bodies fit the wide viewport at the current zoom.
        editor.view.axis(1, 1.);
        fit_all(&mut editor);
        let wide = editor.canvas;
        let narrow = egui::Rect::from_min_size(wide.min, egui::vec2(440., wide.height()));
        let body = bodies(&editor)
            .into_iter()
            .find(|body| displayed_selection(&editor, body))
            .unwrap();
        assert!(wide.contains_rect(projected_bounds(&editor, &body).unwrap()));
        editor.canvas = narrow;
        assert!(!narrow.intersects(projected_bounds(&editor, &body).unwrap()));
        let view = editor.view.clone();
        keep_selection_visible(&mut editor, wide);
        assert!(narrow.contains_rect(projected_bounds(&editor, &body).unwrap()));
        assert_eq!(editor.view.distance, view.distance);
        assert_eq!(editor.view.yaw, view.yaw);
        assert_eq!(editor.view.pitch, view.pitch);
        assert_eq!(editor.run.inspector.selection.as_ref(), Some(&selection));
        assert!(std::sync::Arc::ptr_eq(
            editor.run.state.observation.as_ref().unwrap(),
            &observation
        ));

        let centered = editor.view.clone();
        keep_selection_visible(&mut editor, wide);
        assert!(editor.view == centered);
        editor.view.pan(egui::vec2(2000., 0.), wide.height());
        let panned = editor.view.clone();
        keep_selection_visible(&mut editor, wide);
        assert!(editor.view == panned);
    }
    #[test]
    fn resizing_reflows_the_last_fit_and_preserves_a_manual_camera() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(&path, r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae"><solid id="plate" geometry="box" size="0.08 0.05 0.006"/><primary body="plate"/></component>"#).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        editor.select(ObjectId::new("plate").unwrap());
        let compact = egui::Rect::from_min_max(egui::pos2(240., 146.), egui::pos2(1280., 474.));
        let expanded = egui::Rect::from_min_max(compact.min, egui::pos2(1780., 800.));
        let beside_inspector =
            egui::Rect::from_min_max(egui::pos2(903., compact.top()), compact.max);
        let body = bodies(&editor).pop().unwrap();
        for orthographic in [false, true] {
            for target in [FrameTarget::Selection, FrameTarget::All] {
                editor.view.orthographic = orthographic;
                editor.canvas = compact;
                frame_in(&mut editor, target, beside_inspector);
                let expected_orientation = (editor.view.yaw, editor.view.pitch);
                let request = editor.frame_request;
                assert!(beside_inspector.contains_rect(projected_bounds(&editor, &body).unwrap()));

                editor.revision = editor.revision.wrapping_add(1);
                editor.canvas = expanded;
                assert!(!expanded.contains_rect(projected_bounds(&editor, &body).unwrap()));
                resize_fitted_view(&mut editor, compact);
                assert!(expanded.contains_rect(projected_bounds(&editor, &body).unwrap()));

                editor.canvas = compact;
                resize_fitted_view(&mut editor, expanded);
                assert!(compact.contains_rect(projected_bounds(&editor, &body).unwrap()));
                assert_eq!(editor.view.orthographic, orthographic);
                assert_eq!((editor.view.yaw, editor.view.pitch), expected_orientation);
                assert_eq!(editor.frame_request, request);

                editor.view.pan(egui::vec2(80., 30.), compact.height());
                let manual = editor.view.clone();
                editor.canvas = expanded;
                resize_fitted_view(&mut editor, compact);
                assert!(editor.view == manual);
                assert!(editor.resize_frame.is_none());
            }

            editor.canvas = compact;
            fit(&mut editor);
            assert!(editor.resize_frame.is_some());
            let fitted = editor.view.clone();
            editor.select(ObjectId::new("other").unwrap());
            editor.canvas = expanded;
            resize_fitted_view(&mut editor, compact);
            assert!(editor.view == fitted);
            assert!(editor.resize_frame.is_none());
            editor.select(ObjectId::new("plate").unwrap());
        }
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
        editor.view.cad_display = camera::CadDisplay::Shaded;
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
                .find(|(body, _, _)| &body.0.object == id)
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
    fn assembly_resource_framing_keeps_the_definition_visible_and_restores_camera_and_selection() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("component.xml");
        std::fs::write(&path,r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um"><solid id="left" geometry="box" size="0.1 0.1 0.1"/><solid id="right" geometry="box" size="0.1 0.1 0.1" position="2 0 0"/><primary body="left"/></component>"#).unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(&path).unwrap());
        editor.canvas = bevy_egui::egui::Rect::NOTHING;
        fit_contents(&mut editor, FrameTarget::All);
        assert!(
            editor
                .view
                .pivot
                .iter()
                .all(|coordinate| coordinate.is_finite())
        );
        editor.canvas = bevy_egui::egui::Rect::from_min_size(
            bevy_egui::egui::Pos2::ZERO,
            bevy_egui::egui::vec2(1440., 900.),
        );
        editor.select(ObjectId::new("left").unwrap());
        let view = editor.view.clone();
        let source = editor.document().unwrap().source().to_owned();
        let occupied = bevy_egui::egui::Rect::from_min_size(
            bevy_egui::egui::pos2(1028., 104.),
            bevy_egui::egui::vec2(392., 560.),
        );
        let mut frame = EditorFraming::whole_scope(&editor);
        frame.update(&mut editor, occupied);
        let available = bevy_egui::egui::Rect::from_min_max(
            editor.canvas.min,
            bevy_egui::egui::pos2(occupied.left(), editor.canvas.bottom()),
        );
        for point in [[0., 0., 0.], [2., 0., 0.]] {
            assert!(
                available.contains(
                    crate::workbench::spatial::project(
                        &editor,
                        bevy::math::DVec3::from_array(point)
                    )
                    .unwrap()
                )
            );
        }
        assert_eq!(editor.selected().unwrap().as_str(), "left");
        assert_eq!(editor.document().unwrap().source(), source);
        frame.restore(&mut editor);
        assert!(editor.view == view);
        editor.canvas = bevy_egui::egui::Rect::from_min_size(
            bevy_egui::egui::Pos2::ZERO,
            bevy_egui::egui::vec2(700., 375.),
        );
        let occupied = bevy_egui::egui::Rect::from_min_max(
            bevy_egui::egui::pos2(315., 65.),
            editor.canvas.max,
        );
        let available = bevy_egui::egui::Rect::from_min_max(
            editor.canvas.min,
            bevy_egui::egui::pos2(occupied.left() - 24., editor.canvas.bottom()),
        );
        for orthographic in [false, true] {
            editor.view.orthographic = orthographic;
            let mut frame = EditorFraming::whole_scope(&editor);
            frame.update(&mut editor, occupied);
            for corner in frame_points(&editor, &FrameTarget::All, &bodies(&editor)).unwrap() {
                let projected = crate::workbench::spatial::project(
                    &editor,
                    bevy::math::DVec3::from_array(camera::canonical(corner)),
                )
                .unwrap();
                assert!(
                    available.contains(projected),
                    "{projected:?} outside {available:?}"
                );
            }
            frame.restore(&mut editor);
        }
        let mut frame = EditorFraming::whole_scope(&editor);
        frame.update(&mut editor, occupied);
        editor.view.yaw += 0.2;
        let deliberate = editor.view.clone();
        frame.restore(&mut editor);
        assert!(editor.view == deliberate);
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
