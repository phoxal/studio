//! Show exact Mount frames for Design inspection and connection tasks.

use bevy::{math::DVec3, prelude::*};
use phoxal::model::identity::{InstanceId, ObjectId, SourceDigest};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use super::{Body, runtime};
use crate::{
    app::Editor,
    assembly::{Graph, Interface, child_scope},
    assembly_ui::{MountMarkers, connection_mount_markers},
    camera, mechanics,
    source::{Definition, Endpoint, Kind, Pose},
};

#[derive(Default, Reflect, GizmoConfigGroup)]
pub(crate) struct ConnectionGizmos;

pub(crate) struct OverlayPlugin;

impl Plugin for OverlayPlugin {
    fn build(&self, app: &mut App) {
        app.insert_gizmo_config(
            ConnectionGizmos,
            GizmoConfig {
                // A Mount may sit on a back face or between touching parts.
                depth_bias: -1.,
                line: GizmoLineConfig {
                    width: 2.5,
                    ..default()
                },
                ..default()
            },
        );
    }
}

#[derive(Default)]
pub(super) struct Cache {
    selection: Option<Selection>,
    connection: Option<(u64, Option<SourceDigest>)>,
    accessible: Option<Accessible>,
}

struct Selection {
    revision: u64,
    source: PathBuf,
    scope: Vec<InstanceId>,
    id: ObjectId,
    mount: Option<Interface>,
}

struct Accessible {
    revision: u64,
    source: PathBuf,
    scope: Vec<InstanceId>,
    mounts: Vec<Interface>,
}

impl Cache {
    fn resolve(&mut self, editor: &Editor, id: &ObjectId) -> Option<&Interface> {
        let root = editor.resolved.as_ref()?;
        let source = editor.active.as_ref()?;
        let scope = &editor.occurrence;
        if self.selection.as_ref().is_none_or(|selection| {
            selection.revision != editor.revision
                || &selection.source != source
                || &selection.scope != scope
                || &selection.id != id
        }) {
            let visible = root.occurrences.iter().any(|occurrence| {
                occurrence.path.instances == *scope && &occurrence.source == source
            });
            let mount = if visible {
                editor
                    .graph
                    .as_ref()
                    .and_then(|graph| graph.mount(scope, id).ok())
            } else {
                None
            };
            self.selection = Some(Selection {
                revision: editor.revision,
                source: source.clone(),
                scope: scope.clone(),
                id: id.clone(),
                mount,
            });
        }
        self.selection.as_ref()?.mount.as_ref()
    }

    fn connection_current(&mut self, editor: &Editor, expected: SourceDigest) -> bool {
        if self
            .connection
            .is_none_or(|(revision, _)| revision != editor.revision)
        {
            self.connection = Some((editor.revision, editor.authoring_digest().ok()));
        }
        self.connection.and_then(|(_, captured)| captured) == Some(expected)
    }

    fn accessible(&mut self, editor: &Editor, graph: &Graph) -> &[Interface] {
        let Some(source) = editor.active.as_ref() else {
            return &[];
        };
        let scope = &editor.occurrence;
        if self.accessible.as_ref().is_none_or(|available| {
            available.revision != editor.revision
                || &available.source != source
                || &available.scope != scope
        }) {
            self.accessible = Some(Accessible {
                revision: editor.revision,
                source: source.clone(),
                scope: scope.clone(),
                mounts: accessible_mounts(editor, graph),
            });
        }
        self.accessible
            .as_ref()
            .map_or(&[], |available| available.mounts.as_slice())
    }
}

pub(super) fn draw(
    gizmos: &mut Gizmos,
    overlay: &mut Gizmos<ConnectionGizmos>,
    editor: &Editor,
    bodies: &[Body],
    cache: &mut Cache,
) {
    let scale = f64::from(editor.view.distance);
    if let Some(task) = connection_mount_markers(editor) {
        for marker in connection_frames(editor, bodies, cache, task) {
            draw_frame(overlay, marker.pose, scale, marker.emphasis);
        }
    } else if crate::assembly_ui::mount::active(editor) && !runtime(editor) {
        let draft =
            crate::assembly_ui::mount::displayed_reference(editor).and_then(|(address, frame)| {
                let frame = frame?;
                let body = bodies.iter().find(|body| body.address == address)?;
                body_ready(editor, body).then(|| mechanics::compose(body.pose, frame))
            });
        for frame in export_frames(editor, bodies) {
            if Some(frame) != draft {
                draw_frame(overlay, frame, scale, Emphasis::Candidate);
            }
        }
        if let Some(frame) = draft {
            draw_frame(overlay, frame, scale, Emphasis::Selected);
        }
    } else {
        let selected = selected_frame(editor, bodies, cache);
        for frame in accessible_frames(editor, bodies, cache) {
            if Some(frame) != selected {
                draw_frame(overlay, frame, scale, Emphasis::Available);
            }
        }
        if let Some(frame) = selected {
            if editor.view.mount_markers {
                draw_frame(overlay, frame, scale, Emphasis::Selected);
            } else {
                draw_frame(gizmos, frame, scale, Emphasis::Selected);
            }
        }
    }
}

fn export_frames(editor: &Editor, bodies: &[Body]) -> Vec<Pose> {
    let Some(graph) = &editor.graph else {
        return Vec::new();
    };
    crate::assembly_ui::mount::export_candidates(editor)
        .filter_map(|endpoint| {
            let interface = graph.endpoint(&editor.occurrence, &endpoint).ok()?;
            let body = bodies
                .iter()
                .find(|body| body.address == interface.body && body_ready(editor, body))?;
            Some(connection_frame(&interface, body, Pose::default()))
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Emphasis {
    Available,
    Candidate,
    Selected,
    Fixed,
    Moving,
}

struct Marker {
    pose: Pose,
    emphasis: Emphasis,
}

fn draw_frame<Group: GizmoConfigGroup>(
    gizmos: &mut Gizmos<Group>,
    frame: Pose,
    scale: f64,
    emphasis: Emphasis,
) {
    let (size, origin_size, opacity, center) = match emphasis {
        Emphasis::Available => (0.028, 0.0028, 0.50, Color::srgba(0.72, 0.76, 0.81, 0.62)),
        Emphasis::Candidate => (0.033, 0.0033, 0.68, Color::srgb(0.72, 0.76, 0.81)),
        Emphasis::Selected => (0.045, 0.045 * 0.07, 1., Color::srgb(0.93, 0.95, 0.98)),
        Emphasis::Fixed => (0.052, 0.0058, 1., Color::srgb(0.98, 0.82, 0.55)),
        Emphasis::Moving => (0.047, 0.0033, 1., Color::srgb(0.48, 0.87, 0.98)),
    };
    let length = scale * size;
    let origin = camera::point(frame.position);
    for (axis, color) in [
        ([length, 0., 0.], Color::srgba(1., 0.25, 0.25, opacity)),
        ([0., length, 0.], Color::srgba(0.25, 1., 0.25, opacity)),
        ([0., 0., length], Color::srgba(0.25, 0.5, 1., opacity)),
    ] {
        gizmos.line(origin, camera::point(mechanics::point(frame, axis)), color);
    }
    gizmos.sphere(
        Isometry3d::from_translation(origin),
        (scale * origin_size) as f32,
        center,
    );
}

fn connection_frames(
    editor: &Editor,
    bodies: &[Body],
    cache: &mut Cache,
    task: MountMarkers<'_>,
) -> Vec<Marker> {
    if runtime(editor) || !crate::workbench::activity::design_active(editor) {
        return Vec::new();
    }
    let revision = match task {
        MountMarkers::Unavailable => return Vec::new(),
        MountMarkers::Picking { revision, .. } | MountMarkers::Reviewing { revision, .. } => {
            revision
        }
    };
    if !cache.connection_current(editor, revision) {
        return Vec::new();
    }
    let scope = &editor.occurrence;
    let tentative = crate::assembly_ui::tentative_active(editor);
    let preview_graph = tentative
        .then(|| crate::workbench::spatial::preview_graph(editor))
        .flatten();
    let Some(graph) = preview_graph
        .or_else(|| crate::assembly_ui::placement_graph(editor))
        .or(editor.graph.as_ref())
    else {
        return Vec::new();
    };
    let Some(base) = graph.placements.get(scope).copied() else {
        return Vec::new();
    };
    let visible = bodies
        .iter()
        .filter(|body| body_ready(editor, body))
        .map(|body| (&body.address, body))
        .collect::<BTreeMap<_, _>>();
    let preview = matches!(task, MountMarkers::Reviewing { .. })
        || crate::assembly_ui::mount_connection::active(editor);
    let marker = |endpoint: &Endpoint, offset: Pose, emphasis| {
        let interface = graph.endpoint(scope, endpoint).ok()?;
        let displayed = visible.get(&interface.body)?;
        if !preview
            && displayed.pose != mechanics::relative(base, graph.bodies.get(&interface.body)?.pose)
        {
            return None;
        }
        Some(Marker {
            pose: connection_frame(&interface, displayed, offset),
            emphasis,
        })
    };
    match task {
        MountMarkers::Unavailable => Vec::new(),
        MountMarkers::Picking {
            choices,
            fixed,
            moving,
            ..
        } => {
            let fixed_child = choices
                .get(fixed)
                .and_then(|(_, endpoint)| endpoint.child());
            let moving_child = choices
                .get(moving)
                .and_then(|(_, endpoint)| endpoint.child());
            let both =
                fixed_child.is_some() && moving_child.is_some() && fixed_child != moving_child;
            choices
                .iter()
                .enumerate()
                .filter_map(|(index, (_, endpoint))| {
                    let emphasis = if index == fixed {
                        Emphasis::Fixed
                    } else if index == moving {
                        Emphasis::Moving
                    } else if both
                        || fixed_child
                            .or(moving_child)
                            .is_some_and(|child| endpoint.child() == Some(child))
                    {
                        return None;
                    } else {
                        Emphasis::Candidate
                    };
                    marker(endpoint, Pose::default(), emphasis)
                })
                .collect()
        }
        MountMarkers::Reviewing { fixed, moving, .. } => [
            marker(fixed.0, fixed.1, Emphasis::Fixed),
            marker(moving.0, moving.1, Emphasis::Moving),
        ]
        .into_iter()
        .flatten()
        .collect(),
    }
}

fn connection_frame(interface: &Interface, body: &Body, offset: Pose) -> Pose {
    mechanics::compose(body.pose, mechanics::compose(interface.frame, offset))
}

fn connection_candidates<'a>(
    editor: &Editor,
    choices: impl Iterator<Item = (usize, &'a Endpoint)>,
) -> Vec<(usize, bevy_egui::egui::Pos2)> {
    let Some(graph) = &editor.graph else {
        return Vec::new();
    };
    let bodies = super::bodies(editor);
    let visible: BTreeMap<_, _> = bodies
        .iter()
        .filter(|body| body_ready(editor, body))
        .map(|body| (&body.address, body))
        .collect();
    choices
        .filter_map(|(index, endpoint)| {
            let interface = graph.endpoint(&editor.occurrence, endpoint).ok()?;
            let body = visible.get(&interface.body)?;
            let frame = connection_frame(&interface, body, Pose::default());
            let screen =
                crate::workbench::spatial::project(editor, DVec3::from_array(frame.position))?;
            editor.canvas.contains(screen).then_some((index, screen))
        })
        .collect()
}

pub(crate) fn pick_marker<'a, 'label>(
    ui: &bevy_egui::egui::Ui,
    editor: &Editor,
    response: &bevy_egui::egui::Response,
    pointer: bevy_egui::egui::Pos2,
    choices: impl Iterator<Item = (usize, &'a Endpoint)>,
    label: impl Fn(usize) -> &'label str,
) -> Result<Option<usize>, ()> {
    use bevy_egui::egui;
    let mut hits: Vec<_> = connection_candidates(editor, choices)
        .into_iter()
        .map(|(index, screen)| (index, screen, pointer.distance(screen)))
        .filter(|(_, _, distance)| *distance <= 12.)
        .collect();
    hits.sort_by(|a, b| a.2.total_cmp(&b.2));
    if matches!(hits.as_slice(), [first, second, ..] if second.2 - first.2 <= 3.) {
        return Err(());
    }
    let Some((index, screen, _)) = hits.first().copied() else {
        return Ok(None);
    };
    response.ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    ui.painter().circle_stroke(
        screen,
        8.,
        egui::Stroke::new(1.75, crate::ui::theme::ACCENT.color()),
    );
    egui::Tooltip::for_enabled(response)
        .at_pointer()
        .show(|ui| ui.label(label(index)));
    Ok(Some(index))
}

fn accessible_mounts(editor: &Editor, graph: &Graph) -> Vec<Interface> {
    let Some((root, source)) = editor.resolved.as_ref().zip(editor.active.as_ref()) else {
        return Vec::new();
    };
    let scope = &editor.occurrence;
    if !root
        .occurrences
        .iter()
        .any(|occurrence| occurrence.path.instances == *scope && &occurrence.source == source)
    {
        return Vec::new();
    }
    let Some(owner) = graph.assembly(scope) else {
        return Vec::new();
    };
    let mut result = Vec::new();
    let mut seen = BTreeSet::new();
    let mut include_mount = |scope: &[InstanceId], id: &ObjectId| {
        if let Ok(interface) = graph.mount(scope, id) {
            let signature = (
                interface.body.clone(),
                interface.frame.position.map(f64::to_bits),
                interface.frame.rotation.map(f64::to_bits),
            );
            if seen.insert(signature) {
                result.push(interface);
            }
        }
    };
    for mount in &owner.mounts {
        include_mount(scope, &mount.id);
    }
    // Compose through one public boundary. The Graph follows only declared exports.
    for child in &owner.integration.children {
        let child = child_scope(scope, &child.id);
        if let Some(component) = graph.assembly(&child) {
            for mount in &component.mounts {
                include_mount(&child, &mount.id);
            }
            for export in &component.mount_exports {
                include_mount(&child, &export.id);
            }
        }
    }
    result
}

fn accessible_frames(editor: &Editor, bodies: &[Body], cache: &mut Cache) -> Vec<Pose> {
    if !editor.view.mount_markers
        || runtime(editor)
        || !crate::workbench::activity::design_active(editor)
    {
        return Vec::new();
    }
    let Some(graph) = editor.graph.as_ref() else {
        return Vec::new();
    };
    let Some(base) = graph.placements.get(&editor.occurrence).copied() else {
        return Vec::new();
    };
    let shown = bodies
        .iter()
        .filter(|body| body_ready(editor, body))
        .map(|body| (&body.address, body))
        .collect::<BTreeMap<_, _>>();
    cache
        .accessible(editor, graph)
        .iter()
        .filter_map(|interface| {
            displayed_frame(graph, base, interface, shown.get(&interface.body)?)
        })
        .collect()
}

fn body_ready(editor: &Editor, body: &Body) -> bool {
    !body.geometry.requires_preparation()
        || body
            .asset
            .as_ref()
            .is_some_and(|key| super::asset(editor, key).is_some())
}

fn displayed_frame(graph: &Graph, base: Pose, interface: &Interface, body: &Body) -> Option<Pose> {
    let authored = graph.bodies.get(&interface.body)?;
    // A temporary movement must not leave an authored frame floating at an earlier pose.
    if body.pose != mechanics::relative(base, authored.pose) {
        return None;
    }
    Some(mechanics::compose(body.pose, interface.frame))
}

fn selected_frame(editor: &Editor, bodies: &[Body], cache: &mut Cache) -> Option<Pose> {
    if runtime(editor) || !crate::workbench::activity::design_active(editor) {
        return None;
    }
    let id = editor.selected()?;
    let document = editor
        .document()
        .filter(|document| document.kind() == Kind::Component)?;
    let Definition::Assembly(component) = document.definition() else {
        return None;
    };
    if !component.mounts.iter().any(|mount| &mount.id == id)
        && !component
            .mount_exports
            .iter()
            .any(|export| &export.id == id)
    {
        return None;
    }
    let interface = cache.resolve(editor, id)?;
    let scope = &editor.occurrence;
    let graph = editor.graph.as_ref()?;
    let base = *graph.placements.get(scope)?;
    let displayed = bodies
        .iter()
        .find(|displayed| displayed.address == interface.body)?;
    displayed_frame(graph, base, interface, displayed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoxal::model::identity::DefinitionUid;
    use std::fs;

    fn fixture() -> (tempfile::TempDir, Editor) {
        let folder = tempfile::tempdir().unwrap();
        let write = |file: &str, tag: &str, key, body: &str| {
            let path = folder.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let uid = DefinitionUid::from_bytes([key; 16]).unwrap();
            fs::write(
                path,
                format!("<{tag} schema=\"1\" uid=\"{uid}\">{body}</{tag}>\n"),
            )
            .unwrap();
        };
        write(
            "carrier/block/component.xml",
            "component",
            41,
            r#"
            <solid id="block" geometry="box" size="0.3 0.3 0.3" position="1 0 0" rotation="0 0 0.7071067811865475 0.7071067811865476"/>
            <mount id="pin" body="block" position="0.1 0.2 0.3" rotation="0.7071067811865475 0 0 0.7071067811865476"/>
            <mount id="private" body="block" position="0.4 0.5 0.6"/>"#,
        );
        write(
            "carrier/component.xml",
            "component",
            42,
            r#"
            <include id="block" path="block/component.xml" ownership="owned" position="0 2 0"/>
            <mount_export id="socket" child="block" mount="pin"/>
            <mount_export id="spare" child="block" mount="pin"/>"#,
        );
        write(
            "system.xml",
            "system",
            43,
            r#"
            <include id="right" path="carrier/component.xml" ownership="owned" position="-8 4 0"/>
            <include id="left" path="carrier/component.xml" ownership="owned" position="10 -2 3" rotation="0 0 1 0"/>"#,
        );

        let session =
            crate::documents::DocumentSession::open(folder.path().join("system.xml")).unwrap();
        (folder, Editor::testing(session))
    }

    #[test]
    fn passive_overlay_shows_only_exact_mounts_accessible_from_the_active_scope() {
        let (_folder, mut editor) = fixture();
        let mut cache = Cache::default();
        let bodies = super::super::bodies;

        let mut system = bodies(&editor);
        assert!(accessible_frames(&editor, &system, &mut cache).is_empty());
        editor.view.mount_markers = true;
        let frames = accessible_frames(&editor, &system, &mut cache);
        // Each repeated Component exports two names for the same frame. Its private Mount
        // stays hidden even though the Solid that owns it is visible.
        assert_eq!(frames.len(), 2);
        for expected in [[-7.2, 6.1, 0.3], [9.2, -4.1, 3.3]] {
            assert!(frames.iter().any(|frame| {
                frame
                    .position
                    .into_iter()
                    .zip(expected)
                    .all(|(a, b)| (a - b).abs() < 1e-12)
            }));
        }
        system[0].pose.position[0] += 0.1;
        assert_eq!(accessible_frames(&editor, &system, &mut cache).len(), 1);

        editor.enter(&InstanceId::new("left").unwrap()).unwrap();
        editor.view.mount_markers = true;
        let local = bodies(&editor);
        assert_eq!(accessible_frames(&editor, &local, &mut cache).len(), 2);
        assert!(accessible_frames(&editor, &[], &mut cache).is_empty());
        editor.select(ObjectId::new("socket").unwrap());
        editor.view.mount_markers = false;
        assert!(accessible_frames(&editor, &local, &mut cache).is_empty());
        assert!(selected_frame(&editor, &local, &mut cache).is_some());
    }

    #[test]
    fn selected_export_marker_matches_the_exact_active_visible_solid() {
        let (_folder, mut editor) = fixture();
        let mut cache = Cache::default();
        let bodies = super::super::bodies;
        editor.enter(&InstanceId::new("right").unwrap()).unwrap();
        let right = bodies(&editor);
        assert!(editor.back());
        editor.enter(&InstanceId::new("left").unwrap()).unwrap();
        let mut left = bodies(&editor);
        editor.select(ObjectId::new("pin").unwrap());
        assert!(selected_frame(&editor, &left, &mut cache).is_none());
        editor.select(ObjectId::new("socket").unwrap());
        let frame = selected_frame(&editor, &left, &mut cache).unwrap();
        let near = |actual: [f64; 3], expected: [f64; 3]| {
            assert!(
                actual
                    .into_iter()
                    .zip(expected)
                    .all(|(a, b)| (a - b).abs() < 1e-12),
                "{actual:?} vs {expected:?}"
            );
        };
        near(frame.position, [0.8, 2.1, 0.3]);
        near(mechanics::point(frame, [0., 1., 0.]), [0.8, 2.1, 1.3]);
        assert!(selected_frame(&editor, &right, &mut cache).is_none());
        left[0].pose.position[0] += 0.1;
        assert!(selected_frame(&editor, &left, &mut cache).is_none());
    }

    #[test]
    fn connection_markers_follow_public_choices_and_exact_preview_frames() {
        let (_folder, mut editor) = fixture();
        let revision = editor.authoring_digest().unwrap();
        let choices = [
            "left.mount:socket",
            "left.mount:spare",
            "right.mount:socket",
            "right.mount:spare",
            "right.mount:pin",
        ]
        .map(|name| (name.to_owned(), Endpoint::parse(name).unwrap()));
        let pick = |fixed, moving| MountMarkers::Picking {
            revision,
            choices: &choices,
            fixed,
            moving,
        };
        let mut cache = Cache::default();
        let mut displayed = super::super::bodies(&editor);
        let none = usize::MAX;
        let roles = |markers: Vec<Marker>| {
            markers
                .into_iter()
                .map(|marker| marker.emphasis)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            roles(connection_frames(
                &editor,
                &displayed,
                &mut cache,
                pick(none, none)
            )),
            [Emphasis::Candidate; 4]
        );
        assert_eq!(
            roles(connection_frames(
                &editor,
                &displayed,
                &mut cache,
                pick(0, none)
            )),
            [Emphasis::Fixed, Emphasis::Candidate, Emphasis::Candidate]
        );
        assert_eq!(
            roles(connection_frames(
                &editor,
                &displayed,
                &mut cache,
                pick(none, 2)
            )),
            [Emphasis::Candidate, Emphasis::Candidate, Emphasis::Moving]
        );
        assert_eq!(
            roles(connection_frames(
                &editor,
                &displayed,
                &mut cache,
                pick(0, 2)
            )),
            [Emphasis::Fixed, Emphasis::Moving]
        );

        let graph = editor.graph.as_ref().unwrap();
        let fixed = graph.endpoint(&[], &choices[0].1).unwrap();
        let moving = graph.endpoint(&[], &choices[2].1).unwrap();
        let adjustment = Pose {
            position: [0.02, 0., 0.],
            rotation: [0., 0., 1., 0.],
        };
        let wanted = mechanics::compose(graph.world(&fixed).unwrap(), adjustment);
        let moved = mechanics::compose(
            wanted,
            mechanics::source(mechanics::rigid(moving.frame).inverse()),
        );
        displayed
            .iter_mut()
            .find(|body| body.address == moving.body)
            .unwrap()
            .pose = moved;
        let review = || MountMarkers::Reviewing {
            revision,
            fixed: (&choices[0].1, adjustment),
            moving: (&choices[2].1, Pose::default()),
        };
        let marks = connection_frames(&editor, &displayed, &mut cache, review());
        assert_eq!(marks.len(), 2);
        for marker in marks {
            for axis in [[0.; 3], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]] {
                let actual = mechanics::point(marker.pose, axis);
                let expected = mechanics::point(wanted, axis);
                assert!(
                    actual
                        .into_iter()
                        .zip(expected)
                        .all(|(a, b)| (a - b).abs() < 1e-12)
                );
            }
        }
        displayed.retain(|body| body.address != moving.body);
        assert_eq!(
            roles(connection_frames(&editor, &displayed, &mut cache, review())),
            [Emphasis::Fixed]
        );
        editor
            .apply(&[crate::source::Edit::RenameRoot("Revised assembly".into())])
            .unwrap();
        assert!(connection_frames(&editor, &displayed, &mut cache, review()).is_empty());
    }
}
