//! Temporary camera and model snapshot for a CLI viewport capture.
use super::{
    ProjectedBody, ProjectionCache, SceneCamera, SectionCap, body_bounds, body_corners, fit_points,
    projection_for,
};
use bevy::camera::{Exposure, RenderTarget, primitives::MeshAabb, visibility::RenderLayers};
use bevy::ecs::{schedule::ScheduleLabel, system::SystemParam};
use bevy::light::{CascadeShadowConfigBuilder, NotShadowCaster, Skybox, cluster::ClusterConfig};
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy_egui::{EguiContext, EguiSchedule, egui};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, sync::atomic::AtomicBool};

use crate::{
    assets::attachment_fit::{Inspection, measure},
    preparation::Job,
    workbench::{attachment_inspection, spatial},
};

pub(crate) const SIZE: UVec2 = UVec2::new(1280, 960);
const LAYER: usize = 1;
type Lens = (
    &'static Camera,
    &'static Skybox,
    &'static Exposure,
    &'static DistanceFog,
);

type Surface = (
    &'static ProjectedBody,
    &'static Mesh3d,
    &'static super::selection::SurfaceMaterial,
    &'static Transform,
    Has<NotShadowCaster>,
);

type GroundSurface = (
    &'static Mesh3d,
    &'static MeshMaterial3d<StandardMaterial>,
    &'static Transform,
    &'static Visibility,
);

type CapSurface = (
    &'static SectionCap,
    &'static Mesh3d,
    &'static MeshMaterial3d<StandardMaterial>,
    &'static Transform,
);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Preset {
    #[default]
    Isometric,
    Front,
    Rear,
    Left,
    Right,
    Top,
    Bottom,
}

impl Preset {
    fn view(self) -> crate::camera::View {
        let mut view = crate::camera::View::default();
        match self {
            Self::Isometric => {
                view.yaw = -std::f32::consts::FRAC_PI_4;
                view.pitch = (1. / 3_f32.sqrt()).asin();
                view.orthographic = true;
            }
            Self::Front => view.axis(0, 1.),
            Self::Rear => view.axis(0, -1.),
            Self::Left => view.axis(1, 1.),
            Self::Right => view.axis(1, -1.),
            Self::Top => view.axis(2, 1.),
            Self::Bottom => view.axis(2, -1.),
        }
        view
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct View {
    pub preset: Preset,
    pub target: Option<String>,
    pub isolate: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlay: Option<Overlay>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Overlay {
    AttachmentFit,
}

impl View {
    fn matches(&self, address: &str) -> bool {
        self.target.as_deref().is_none_or(|target| {
            address == target
                || address
                    .strip_prefix(target)
                    .is_some_and(|rest| rest.starts_with('/'))
        })
    }
}

pub(crate) struct Scene {
    pub root: Entity,
    pub target: Handle<Image>,
    pending_fit: Option<Box<FitJob>>,
    pub fit: Option<FitSummary>,
}

struct FitJob {
    camera: Entity,
    view: crate::camera::View,
    job: Job<Inspection>,
}

struct FitModel {
    graph: crate::assembly::Graph,
    scope: Vec<phoxal::model::identity::InstanceId>,
    assets: crate::assets::Prepared,
}

impl FitModel {
    fn capture(editor: &crate::app::Editor, request: &View) -> Result<Option<Self>, String> {
        if request.overlay.is_none() {
            return Ok(None);
        }
        if !attachment_inspection::available(editor) {
            return Err("Attachment fit requires applied System geometry.".into());
        }
        if attachment_inspection::has_geometry_preview(editor) {
            return Err(
                "Apply or cancel the geometry preview before capturing attachment fit.".into(),
            );
        }
        if editor.assets.is_loading() {
            return Err("Studio is still preparing attachment geometry. Retry capture.".into());
        }
        let graph = editor
            .graph
            .as_ref()
            .ok_or("The System has no applied assembly.")?;
        Ok(Some(Self {
            graph: graph.clone(),
            scope: editor.occurrence.clone(),
            assets: editor.assets.ready.clone(),
        }))
    }

    fn measure(self, target: &View, cancel: &AtomicBool) -> Result<Inspection, String> {
        measure(
            &self.graph,
            &self.scope,
            &self.assets,
            |pair| target.matches(&pair.a.to_string()) || target.matches(&pair.b.to_string()),
            cancel,
        )
    }
}

pub(crate) fn prepare_fit(
    editor: &crate::app::Editor,
    request: &View,
    cancel: &AtomicBool,
) -> Result<Option<Inspection>, String> {
    FitModel::capture(editor, request)?
        .map(|model| model.measure(request, cancel))
        .transpose()
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct FitSummary {
    checked: usize,
    gaps: usize,
    interference: usize,
    unavailable: usize,
}

#[derive(Component)]
struct FitOverlay {
    view: crate::camera::View,
    inspection: Inspection,
}

#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
struct FitPass;

pub(crate) fn install(app: &mut App) {
    app.add_systems(FitPass, paint_fit);
}

fn paint_fit(mut overlays: Query<(&FitOverlay, &mut EguiContext)>) {
    for (overlay, mut context) in &mut overlays {
        let ctx = context.get_mut();
        crate::ui::install(ctx);
        let canvas = ctx.content_rect();
        egui::Area::new(egui::Id::new("independent-attachment-fit"))
            .fixed_pos(canvas.min)
            .interactable(false)
            .show(ctx, |ui| {
                ui.set_min_size(canvas.size());
                ui.set_clip_rect(canvas);
                attachment_inspection::paint(
                    ui,
                    canvas,
                    canvas.left_top() + egui::vec2(16., 16.),
                    &overlay.inspection,
                    None,
                    |point| spatial::project_view(&overlay.view, canvas, point),
                );
            });
    }
}

fn attach_fit(
    commands: &mut Commands,
    camera: Entity,
    view: crate::camera::View,
    inspection: Inspection,
) -> FitSummary {
    let summary = FitSummary {
        checked: inspection.checked,
        gaps: inspection.gaps,
        interference: inspection.interference,
        unavailable: inspection.unavailable.len() + inspection.omitted,
    };
    commands
        .entity(camera)
        .insert((EguiSchedule::new(FitPass), FitOverlay { view, inspection }));
    summary
}

impl Scene {
    pub(crate) fn poll_fit(&mut self, commands: &mut Commands) -> Result<bool, String> {
        let Some(pending) = &mut self.pending_fit else {
            return Ok(true);
        };
        let Some(inspection) = pending.job.poll() else {
            return Ok(false);
        };
        let inspection = inspection?;
        let pending = self.pending_fit.take().expect("completed overlay job");
        self.fit = Some(attach_fit(
            commands,
            pending.camera,
            pending.view,
            inspection,
        ));
        Ok(true)
    }
}

#[derive(SystemParam)]
pub(crate) struct Renderer<'w, 's> {
    cache: Option<Res<'w, ProjectionCache>>,
    images: Option<ResMut<'w, Assets<Image>>>,
    meshes: Option<Res<'w, Assets<Mesh>>>,
    materials: Option<ResMut<'w, Assets<StandardMaterial>>>,
    camera: Query<'w, 's, Lens, With<SceneCamera>>,
    sun: Query<'w, 's, (&'static DirectionalLight, &'static Transform), With<super::lighting::Sun>>,
    spots: Query<'w, 's, (&'static SpotLight, &'static Transform), Without<RenderLayers>>,
    ground: Query<'w, 's, GroundSurface, With<super::lighting::Ground>>,
    surfaces: Query<'w, 's, Surface>,
    section_caps: Query<'w, 's, CapSurface>,
}

impl Renderer<'_, '_> {
    pub fn spawn(
        &mut self,
        commands: &mut Commands,
        editor: &crate::app::Editor,
        request: &View,
        size: UVec2,
        prepared_fit: Option<Inspection>,
    ) -> Result<Scene, String> {
        let cache = self
            .cache
            .as_deref()
            .ok_or("The Studio viewport is still preparing.")?;
        if cache.revision != Some(editor.revision) {
            return Err("The Studio model is updating. Retry capture.".into());
        }
        if request.isolate && request.target.is_none() {
            return Err("Isolation requires a Solid or occurrence address.".into());
        }
        let fit_model = if prepared_fit.is_none() {
            FitModel::capture(editor, request)?
        } else {
            None
        };
        let (camera, sky, exposure, fog) = self
            .camera
            .single()
            .map_err(|_| "The Studio camera is still preparing.")?;
        let materials = self
            .materials
            .as_deref_mut()
            .ok_or("The Studio renderer is still preparing.")?;
        let images = self
            .images
            .as_deref_mut()
            .ok_or("The Studio renderer is still preparing.")?;
        let mut visible = BTreeSet::new();
        let mut focused = BTreeSet::new();
        let mut points = Vec::new();
        for (index, body) in cache.bodies.iter().enumerate() {
            let focus = request.matches(&body.address.to_string());
            if !focus && request.isolate {
                continue;
            }
            if focus {
                focused.insert(index);
                if cache.section.is_none() {
                    let (low, high) = body_bounds(editor, body).ok_or_else(|| {
                        format!(
                            "Geometry for {} is still preparing or unavailable.",
                            body.address
                        )
                    })?;
                    points.extend(body_corners(body.pose, low, high));
                }
            }
            visible.insert(index);
        }
        if focused.is_empty() {
            return Err(request.target.as_ref().map_or_else(
                || "The selected viewport has no Solid geometry.".into(),
                |target| format!("No Solid or occurrence matches {target} in the displayed model."),
            ));
        }
        if cache.section.is_some() {
            let meshes = self
                .meshes
                .as_deref()
                .ok_or("The Studio renderer is still preparing.")?;
            for (body, mesh, _, transform, _) in &self.surfaces {
                if !focused.contains(&body.0) {
                    continue;
                }
                let bounds = meshes
                    .get(mesh)
                    .and_then(MeshAabb::get_aabb)
                    .ok_or_else(|| {
                        format!(
                            "Section geometry for {} is unavailable.",
                            cache.bodies[body.0].address
                        )
                    })?;
                let low = bounds.min();
                let high = bounds.max();
                points.extend((0..8).map(|corner| {
                    let position = Vec3::from_array(std::array::from_fn(|axis| {
                        if corner & (1 << axis) == 0 {
                            low[axis]
                        } else {
                            high[axis]
                        }
                    }));
                    transform.transform_point(position)
                }));
            }
            if points.is_empty() {
                return Err(if request.target.is_some() {
                    "The section hides the requested target. Adjust the offset or flip the section."
                } else {
                    "The section hides all visible Solids. Adjust the offset or flip the section."
                }
                .into());
            }
        }
        let mut view = request.preset.view();
        fit_points(&mut view, &points, size.x as f32 / size.y as f32);
        let distance = view.distance;
        let mut fog = fog.clone();
        fog.falloff = FogFalloff::Linear {
            start: distance * 1.3,
            end: distance * 10.,
        };
        let mut clusters = ClusterConfig::default();
        if let ClusterConfig::FixedZ { z_config, .. } = &mut clusters {
            z_config.first_slice_depth = (distance * 0.2).clamp(1e-6, 5.);
        }
        let target = images.add(Image::new_target_texture(
            size.x,
            size.y,
            // Egui's image-target pass uses the offscreen RGBA pipeline.
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
        let layer = RenderLayers::layer(LAYER);
        let mut root = commands.spawn((Transform::IDENTITY, Visibility::Inherited));
        let mut capture_camera = None;
        root.with_children(|children| {
            capture_camera = Some(
                children
                    .spawn((
                        Camera3d::default(),
                        Camera {
                            clear_color: camera.clear_color,
                            ..default()
                        },
                        RenderTarget::from(target.clone()),
                        layer.clone(),
                        view.transform(),
                        projection_for(&view),
                        sky.clone(),
                        *exposure,
                        fog,
                        clusters,
                    ))
                    .id(),
            );
            if let Ok((sun, transform)) = self.sun.single() {
                let shadow_scale = (distance * 0.2).clamp(1e-3, 1.);
                children.spawn((
                    *sun,
                    *transform,
                    layer.clone(),
                    CascadeShadowConfigBuilder {
                        minimum_distance: 0.1 * shadow_scale,
                        first_cascade_far_bound: 10. * shadow_scale,
                        maximum_distance: 150. * shadow_scale,
                        ..default()
                    }
                    .build(),
                ));
            }
            for (spot, transform) in &self.spots {
                children.spawn((*spot, *transform, layer.clone()));
            }
            if !request.isolate
                && let Ok((mesh, material, transform, visibility)) = self.ground.single()
                && *visibility != Visibility::Hidden
            {
                children.spawn((mesh.clone(), material.clone(), *transform, layer.clone()));
            }
            for (body, mesh, material, transform, no_shadow) in &self.surfaces {
                if !visible.contains(&body.0) {
                    continue;
                }
                let Some(snapshot) = materials.get(&material.original).cloned() else {
                    continue;
                };
                let mut entity = children.spawn((
                    mesh.clone(),
                    MeshMaterial3d(materials.add(snapshot)),
                    *transform,
                    layer.clone(),
                ));
                if no_shadow {
                    entity.insert(NotShadowCaster);
                }
            }
            for (cap, mesh, material, transform) in &self.section_caps {
                if visible.contains(&cap.0) {
                    children.spawn((
                        mesh.clone(),
                        material.clone(),
                        *transform,
                        layer.clone(),
                        NotShadowCaster,
                    ));
                }
            }
        });
        let root = root.id();
        let camera = capture_camera.expect("independent camera was spawned");
        let fit =
            prepared_fit.map(|inspection| attach_fit(commands, camera, view.clone(), inspection));
        let pending_fit = fit_model.map(|model| {
            let target = request.clone();
            Box::new(FitJob {
                camera,
                view,
                job: Job::spawn(move |cancel| model.measure(&target, &cancel)),
            })
        });
        Ok(Scene {
            root,
            target,
            pending_fit,
            fit,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn independent_camera_paints_the_measured_attachment_witnesses() {
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/fixtures/workbench/attachment-fit/system.xml");
        let graph = crate::assembly::Graph::build(&crate::resolution::resolve(&source).unwrap());
        let inspection = measure(
            &graph,
            &[],
            &crate::assets::Prepared::new(),
            |_| true,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!((inspection.gaps, inspection.interference), (1, 1));
        let mut view = Preset::Isometric.view();
        view.distance = 1.2;
        let canvas =
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(SIZE.x as f32, SIZE.y as f32));
        let expected = inspection
            .marks
            .iter()
            .map(|mark| {
                let point = spatial::project_view(&view, canvas, mark.points[0].into()).unwrap();
                let color = if mark.metric.is_gap() {
                    crate::ui::theme::WARNING.color()
                } else {
                    crate::ui::theme::ERROR.color()
                };
                (point, color)
            })
            .collect::<Vec<_>>();
        let mut app = App::new();
        install(&mut app);
        let mut context = EguiContext::default();
        let ctx = context.get_mut().clone();
        app.world_mut()
            .spawn((context, FitOverlay { view, inspection }));
        let mut draw = || {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(canvas),
                    ..Default::default()
                },
                |_| app.world_mut().run_schedule(FitPass),
            )
        };
        draw().drop_without_applying_deltas();
        let mut output = draw();
        let primitives =
            ctx.tessellate(std::mem::take(&mut output.shapes), output.pixels_per_point);
        output.drop_without_applying_deltas();
        for (point, color) in expected {
            assert!(
                primitives.iter().any(|primitive| {
                    matches!(&primitive.primitive, egui::epaint::Primitive::Mesh(mesh)
                    if mesh.vertices.iter().any(|vertex|
                        vertex.color == color && vertex.pos.distance(point) < 7.))
                }),
                "The witness at {point:?} should have its measurement color."
            );
        }
    }

    #[test]
    fn framing_addresses_match_complete_paths() {
        let view = View {
            preset: Preset::Top,
            target: Some("rover/left".into()),
            isolate: true,
            overlay: None,
        };
        assert!(view.matches("rover/left"));
        assert!(view.matches("rover/left/tire"));
        assert!(!view.matches("rover/left-wheel/tire"));
        assert!(!view.matches("other/rover/left"));
    }
}
