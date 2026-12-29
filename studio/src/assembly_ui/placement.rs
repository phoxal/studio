//! Review new mechanical Components and independent Scene occurrences.
mod candidate;
pub(super) mod tentative;

use super::*;
use bevy::math::DVec3;

pub(super) fn begin_review(editor: &mut Editor, path: PathBuf) -> Result<(), String> {
    let target = OccurrenceSource::read(&path)?;
    let owner_project = editor
        .active
        .as_deref()
        .and_then(phoxal_tooling::project::directory);
    let owned = target
        .project
        .as_ref()
        .is_some_and(|(manifest, _)| manifest.parent() == owner_project)
        || editor.session.as_ref().is_some_and(|session| {
            target.definition.starts_with(&session.package)
                && (session
                    .files()
                    .get(&target.definition)
                    .is_some_and(|source| source.editable)
                    || owner_project
                        .and_then(|path| phoxal_tooling::project::Project::open(path).ok())
                        .is_some_and(|project| project.definitions.contains(&target.definition)))
        });
    let include = reference(editor, &target, owned, None)?;
    let project = target
        .project
        .filter(|_| !owned)
        .map(|(manifest, revision)| ReferenceProject {
            manifest,
            revision,
            owner: false,
        });
    let reference_path = project.as_ref().map_or_else(
        || target.definition.clone(),
        |project| project.manifest.clone(),
    );
    let form = reference_review(
        editor,
        target.definition,
        include,
        reference_path,
        project,
        None,
    )?;
    open_review(editor, form)
}

pub(super) fn begin_project_review(
    editor: &mut Editor,
    path: PathBuf,
    library_alias: Option<InstanceId>,
    manifest: PathBuf,
    revision: phoxal::model::identity::SourceDigest,
    target_revision: phoxal::model::identity::SourceDigest,
) -> Result<(), String> {
    let target = OccurrenceSource {
        definition: path.clone(),
        project: None,
    };
    let owned = library_alias.is_none()
        && editor
            .session
            .as_ref()
            .is_some_and(|session| path.starts_with(&session.package));
    let include = reference(editor, &target, owned, library_alias)?;
    let form = reference_review(
        editor,
        target.definition,
        include,
        path,
        Some(ReferenceProject {
            manifest,
            revision,
            owner: true,
        }),
        Some(target_revision),
    )?;
    open_review(editor, form)
}

fn open_review(editor: &mut Editor, form: ReferenceReview) -> Result<(), String> {
    match editor.document().map(|document| document.kind()) {
        Some(Kind::System | Kind::Component | Kind::Scene | Kind::Scenario) => {
            tentative::begin(editor, form)
        }
        _ => {
            Err("Open a System, composite Component, or Scene before placing a definition.".into())
        }
    }
}

fn reference_review(
    editor: &Editor,
    path: PathBuf,
    include: Include,
    reference_path: PathBuf,
    project: Option<ReferenceProject>,
    target_revision: Option<phoxal::model::identity::SourceDigest>,
) -> Result<ReferenceReview, String> {
    let source = crate::resolution::read_source(&path)?;
    if target_revision.is_some_and(|revision| source.digest() != revision) {
        return Err("The Component source changed. Reopen the Project Component picker.".into());
    }
    Ok(ReferenceReview {
        source: editor.active.clone().ok_or("No active source")?,
        scope: editor.occurrence.clone(),
        revision: editor.authoring_digest()?,
        target_revision: source.digest(),
        definition_name: source.header().name.clone(),
        kind: source.kind(),
        path,
        reference_path,
        project,
        include,
    })
}

fn verify_reference(form: &ReferenceReview) -> Result<(), String> {
    use phoxal_tooling::project;
    if let Some(saved) = &form.project {
        let package = saved.manifest.parent();
        let wrong_owner = saved.owner && project::directory(&form.source) != package;
        let wrong_target = saved.owner
            && !matches!(form.include.reference, Reference::Library(_))
            && project::directory(&form.path) != package;
        if wrong_owner || wrong_target || project::revision(&saved.manifest)? != saved.revision {
            return Err("Project changed. Cancel and choose the Project again.".into());
        }
    }
    verify_target(&form.path, form.target_revision)
}

fn verify_target(
    path: &Path,
    revision: phoxal::model::identity::SourceDigest,
) -> Result<(), String> {
    if path.canonicalize().ok().as_deref() != Some(path)
        || crate::resolution::read_source(path)?.digest() != revision
    {
        return Err("The chosen source changed. Cancel and choose it again.".into());
    }
    Ok(())
}

fn bounds(
    graph: &Graph,
    scope: &[InstanceId],
    ready: &crate::assets::Prepared,
    child: &[InstanceId],
    moving: bool,
) -> Option<(DVec3, DVec3)> {
    let mut low = DVec3::splat(f64::INFINITY);
    let mut high = DVec3::splat(f64::NEG_INFINITY);
    for body in graph.bodies.values().filter(|b| {
        b.address.scope.starts_with(scope) && b.address.scope.starts_with(child) == moving
    }) {
        let (lo, hi) = if let Ok((shape, intrinsic)) = mechanics::primitive(&body.solid.geometry) {
            let aabb = shape.compute_aabb(&(mechanics::rigid(body.pose) * intrinsic));
            (
                DVec3::from_array(aabb.mins.to_array()),
                DVec3::from_array(aabb.maxs.to_array()),
            )
        } else {
            let key = crate::assets::key(&body.source, &body.solid.geometry)?;
            let asset = ready.get(&key)?;
            let mut lo = DVec3::splat(f64::INFINITY);
            let mut hi = DVec3::splat(f64::NEG_INFINITY);
            for corner in 0..8 {
                let point = std::array::from_fn(|i| {
                    if corner & (1 << i) == 0 {
                        asset.bounds.0[i]
                    } else {
                        asset.bounds.1[i]
                    }
                });
                let point = DVec3::from_array(mechanics::point(body.pose, point));
                lo = lo.min(point);
                hi = hi.max(point);
            }
            (lo, hi)
        };
        low = low.min(lo);
        high = high.max(hi);
    }
    (low.is_finite() && high.is_finite()).then_some((low, high))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::DocumentSession;

    fn editor() -> (tempfile::TempDir, Editor, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root_folder = dir.path().join("robot");
        let linked_folder = dir.path().join("linked");
        std::fs::create_dir(&root_folder).unwrap();
        std::fs::create_dir(&linked_folder).unwrap();
        let child = linked_folder.join("component.xml");
        std::fs::write(
            &child,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Linked mechanism">
          <solid id="body" geometry="box" size="0.1 0.1 0.1"/>
          <solid id="moving" geometry="box" size="0.04 0.04 0.04" position="0 0 0.2"/>
          <joint id="hinge" kind="rotational" a="body" b="moving" frame_a="0 0 0.2" axis="0 0 1"/>
          <primary body="body"/>
        </component>"#,
        )
        .unwrap();
        let uid = phoxal::model::identity::DefinitionUid::from_bytes([230; 16]).unwrap();
        std::fs::write(
            root_folder.join("base.xml"),
            format!(
                r#"<component schema="1" uid="{uid}" name="Base">
          <solid id="base" geometry="box" size="0.1 0.1 0.1"/>
          <primary body="base"/>
        </component>"#
            ),
        )
        .unwrap();
        let root = root_folder.join("system.xml");
        std::fs::write(&root, r#"<system schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Owner"><include id="base" ownership="owned" path="base.xml"/><primary child="base"/></system>"#).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&root).unwrap());
        editor.canvas = egui::Rect::from_min_max(egui::pos2(250., 96.), egui::pos2(1280., 920.));
        (dir, editor, child.canonicalize().unwrap())
    }
    fn frame(
        ctx: &egui::Context,
        editor: &mut Editor,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280., 960.),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                let response = ui.allocate_rect(editor.canvas, egui::Sense::click_and_drag());
                super::super::canvas(editor, &response, ctx);
                super::super::show(ctx, editor);
            },
        )
    }
    fn click(ctx: &egui::Context, editor: &mut Editor, point: egui::Pos2) {
        for pressed in [true, false] {
            frame(
                ctx,
                editor,
                vec![
                    egui::Event::PointerMoved(point),
                    egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            )
            .drop_without_applying_deltas();
        }
    }
    fn action(ctx: &egui::Context, editor: &mut Editor, label: &str) {
        action_at(ctx, editor, label, None);
    }
    fn action_at(ctx: &egui::Context, editor: &mut Editor, label: &str, index: Option<usize>) {
        frame(ctx, editor, vec![]).drop_without_applying_deltas();
        let output = frame(ctx, editor, vec![]);
        let mut points = output.shapes.iter().filter_map(|shape| {
            if let egui::Shape::Text(t) = &shape.shape
                && t.galley.job.text == label
            {
                Some(egui::Rect::from_min_size(t.pos, t.galley.size()).center())
            } else {
                None
            }
        });
        let point = match index {
            Some(index) => points.nth(index),
            None => points.next_back(),
        }
        .unwrap_or_else(|| panic!("missing {label}"));
        output.drop_without_applying_deltas();
        click(ctx, editor, point);
    }
    fn wait(ctx: &egui::Context, editor: &mut Editor, ready: impl Fn(&Editor) -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !ready(editor) {
            frame(ctx, editor, vec![]).drop_without_applying_deltas();
            assert!(
                std::time::Instant::now() < deadline,
                "placement did not settle"
            );
            std::thread::yield_now();
        }
    }
    fn ready(ctx: &egui::Context, editor: &mut Editor) {
        wait(ctx, editor, |editor| tentative::graph(editor).is_some());
    }
    fn published(ctx: &egui::Context, editor: &mut Editor) {
        wait(ctx, editor, |editor| editor.assembly.tentative.is_none());
    }
    fn has_text(ctx: &egui::Context, editor: &mut Editor, text: &str) -> bool {
        let output = frame(ctx, editor, vec![]);
        let found = output.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(shape) if shape.galley.job.text.contains(text))
        });
        output.drop_without_applying_deltas();
        found
    }

    fn project(editor: &Editor, point: [f64; 3]) -> egui::Pos2 {
        let view = editor.view.transform();
        let point = view
            .compute_affine()
            .inverse()
            .transform_point3(crate::camera::point(point));
        let scale = editor.canvas.height() / (-point.z * crate::camera::VERTICAL_FACTOR);
        editor.canvas.center() + egui::vec2(point.x, -point.y) * scale
    }

    #[test]
    fn scene_insertion_previews_ground_contact_and_commits_the_reviewed_pose_in_one_edit() {
        let (_directory, assembly, child) = editor();
        let scene = assembly
            .active
            .as_ref()
            .unwrap()
            .with_file_name("ground.scene.xml");
        drop(assembly);
        let uid = phoxal::model::identity::DefinitionUid::from_bytes([235; 16]).unwrap();
        std::fs::write(
            &scene,
            format!("<scene schema=\"1\" uid=\"{uid}\"><environment ground=\"true\"/></scene>"),
        )
        .unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&scene).unwrap());
        editor.canvas = egui::Rect::from_min_max(egui::pos2(250., 96.), egui::pos2(1280., 920.));
        let original = editor.document().unwrap().digest();
        let source = std::fs::read(&child).unwrap();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);

        begin_review(&mut editor, child.clone()).unwrap();
        ready(&ctx, &mut editor);
        assert!(has_text(&ctx, &mut editor, "Name in this Scene"));
        let mut pose = tentative::pose(&editor).unwrap();
        assert_eq!(pose.position, [0., 0., 0.05]);
        pose.position[0] = -0.4;
        tentative::set_pose(&mut editor, pose).unwrap();
        action(&ctx, &mut editor, "Cancel");
        assert_eq!(editor.document().unwrap().digest(), original);

        begin_review(&mut editor, child.clone()).unwrap();
        ready(&ctx, &mut editor);
        tentative::set_pose(&mut editor, pose).unwrap();
        action(&ctx, &mut editor, "Place Component");
        published(&ctx, &mut editor);
        let document = editor.document().unwrap();
        let [occurrence] = document.definition().children() else {
            panic!("Expected one confirmed Scene occurrence");
        };
        assert!(matches!(occurrence.placement, Placement::Free));
        assert_eq!(occurrence.pose, pose);
        assert_eq!(std::fs::read(child).unwrap(), source);
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), original);
    }

    #[test]
    fn preview_recovers_offscreen_handles_once_and_cancel_respects_camera_gestures() {
        let (_dir, mut editor, child) = editor();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        editor.view.pivot = [5., 0., 0.];
        let before = editor.view.clone();
        begin_review(&mut editor, child.clone()).unwrap();
        ready(&ctx, &mut editor);
        let point = project(&editor, tentative::pose(&editor).unwrap().position);
        let panel = crate::ui::panels::object_rect(&ctx).unwrap();
        assert!(
            editor.canvas.shrink(50.).contains(point) && !panel.expand(50.).contains(point),
            "{point:?} vs {panel:?}"
        );
        action(&ctx, &mut editor, "Cancel");
        assert!(editor.view == before);
        begin_review(&mut editor, child).unwrap();
        ready(&ctx, &mut editor);
        editor.view.orbit(egui::vec2(60., 40.));
        let changed = editor.view.clone();
        action(&ctx, &mut editor, "Cancel");
        assert!(editor.view == changed);
    }

    #[test]
    fn place_two_library_motors_and_a_camera_and_try_the_unsaved_assembly() {
        use crate::{
            assembly::Address,
            run::{
                Mode,
                live_inspector::{Direct, Lease},
            },
            ui_qualification,
        };
        use std::{
            collections::BTreeMap,
            time::{Duration, Instant},
        };
        let (directory, mut editor, _) = editor();
        let original = std::fs::read(editor.active.as_ref().unwrap()).unwrap();
        let motor = "library/components/motion-and-mechanics/ddsm115";
        let camera = "library/components/sensing/realsense-d435";
        crate::run::testing::copy_repository_paths(directory.path(), &[motor, camera]);
        let ctx = ui_qualification::context();
        let mut ids = Vec::new();
        for (i, (model, position, rotation, body)) in [
            (
                motor,
                [0., 0.07, -0.01],
                -std::f64::consts::FRAC_PI_2,
                "stator",
            ),
            (
                motor,
                [0., -0.07, -0.01],
                std::f64::consts::FRAC_PI_2,
                "stator",
            ),
            (camera, [0., 0., 0.075], 0., "hardware.solid:housing"),
        ]
        .into_iter()
        .enumerate()
        {
            let source = directory
                .path()
                .join(model)
                .join("component.xml")
                .canonicalize()
                .unwrap();
            use_catalog(&mut editor, source).unwrap();
            ready(&ctx, &mut editor);
            let id = tentative::child(&editor).unwrap().clone();
            let pose = Pose {
                position,
                rotation: bevy::math::DQuat::from_rotation_x(rotation).to_array(),
            };
            tentative::set_pose(&mut editor, pose).unwrap();
            action(&ctx, &mut editor, "Place Component");
            published(&ctx, &mut editor);
            let a = Endpoint::parse("base.solid:base").unwrap();
            let b = Endpoint::parse(&if i == 2 {
                format!("{id}.{body}")
            } else {
                format!("{id}.solid:{body}")
            })
            .unwrap();
            let document = editor.document().unwrap();
            let attached = document
                .definition()
                .attachments()
                .iter()
                .find(|j| j.b == b)
                .unwrap();
            assert_eq!(attached.a, a);
            ids.push(id);
        }
        let digest = editor.document().unwrap().digest();
        assert!(editor.source_dirty());
        let until = Instant::now() + Duration::from_secs(8);
        while editor.assets.ready.len() < 3 {
            editor.poll();
            assert!(Instant::now() < until, "missing assets");
            std::thread::sleep(Duration::from_millis(5));
        }
        ui_qualification::click(&ctx, &mut editor, "Devices");
        let labels =
            ui_qualification::frame_size(&ctx, &mut editor, vec![], egui::vec2(1280., 720.));
        assert!(labels.contains_key("Try manually"));
        for label in [
            "Graph",
            "Table",
            "Add Behavior",
            "Create Driver",
            "Add Controller",
            "Build",
        ] {
            assert!(!labels.contains_key(label));
        }
        ui_qualification::click(&ctx, &mut editor, "Try manually");
        assert!(
            editor.pending.is_none(),
            "Temporary simulation must not require saving or discarding the robot."
        );
        let until = Instant::now() + Duration::from_secs(10);
        let wait = |editor: &mut Editor, time_ns: u64| {
            while editor.run.state.mode != Mode::Running
                || editor
                    .run
                    .state
                    .observation
                    .as_ref()
                    .is_none_or(|o| o.time_ns < time_ns)
            {
                editor.poll();
                assert!(
                    Instant::now() < until
                        && editor.error.is_none()
                        && editor.run.error.is_none()
                        && editor.run.state.error.is_none(),
                    "Manual run did not start. {:?} {:?} {:?}",
                    editor.error,
                    editor.run.error,
                    editor.run.state.error
                );
                std::thread::sleep(Duration::from_millis(4));
            }
        };
        wait(&mut editor, 100_000_000);
        let prepared = editor.run.state.prepared.clone().unwrap();
        assert!(prepared.devices_only && prepared.allows_direct());
        assert_eq!(prepared.graph.constraints.len(), 5);
        let labels =
            ui_qualification::frame_size(&ctx, &mut editor, vec![], egui::vec2(1280., 720.));
        assert!(
            labels.contains_key("D435 depth stream · Depth")
                && labels.contains_key("D435 color stream · RGB"),
            "Missing camera views: {:?}",
            labels.keys()
        );
        assert!(
            !labels.contains_key("Open camera"),
            "The manual sidebar duplicates the visible camera feeds"
        );
        assert!(labels["Check alignment"].y < 650.);
        ui_qualification::click(&ctx, &mut editor, "Check alignment");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let frame = ui_qualification::frame(&ctx, &mut editor, vec![]);
            if frame.contains_key("Alignment check results") {
                assert!(
                    frame
                        .keys()
                        .any(|label| label.starts_with("Facing in world axes"))
                );
                break;
            }
            assert!(
                Instant::now() < deadline,
                "Missing alignment results: {:?}",
                frame.keys()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        let start = editor.run.state.observation.clone().unwrap();
        assert_eq!(start.powered.perception.len(), 2);
        let base: Address = "subject/base/base".parse().unwrap();
        assert!(
            prepared.graph.bodies[&base].pose.position[2] >= 0.060,
            "The rover starts below the ground: {:?}",
            prepared.graph.bodies[&base].pose.position
        );
        let commands: BTreeMap<Address, Direct> = ids[..2]
            .iter()
            .enumerate()
            .map(|(i, id)| {
                (
                    format!("subject/{id}/axle").parse().unwrap(),
                    Direct::Velocity(if i == 0 { 2. } else { -2. }),
                )
            })
            .collect();
        for step in 1..=8 {
            editor
                .run
                .command_devices(
                    start.identity.clone(),
                    Some(Lease {
                        commands: commands.clone(),
                        until: Instant::now() + Duration::from_millis(150),
                    }),
                )
                .unwrap();
            wait(&mut editor, start.time_ns + step * 40_000_000);
        }
        let moving = editor.run.state.observation.clone().unwrap();
        assert!(
            moving.poses[&base].position[0].abs() > 0.005,
            "{:?}",
            moving.poses[&base].position
        );
        for (id, command) in &commands {
            let Direct::Velocity(v) = command else {
                unreachable!()
            };
            assert!(moving.powered.encoders[id].value.unwrap().velocity * v > 0.);
        }
        editor
            .run
            .command_devices(start.identity.clone(), None)
            .unwrap();
        wait(&mut editor, moving.time_ns + 50_000_000);
        assert!(
            editor
                .run
                .state
                .observation
                .as_ref()
                .unwrap()
                .actuation
                .values()
                .all(|a| a.target.is_none())
        );
        ui_qualification::click(&ctx, &mut editor, "Back to devices");
        assert!(editor.pending.is_none());
        assert!(editor.try_system.is_none());
        assert_eq!(editor.document().unwrap().digest(), digest);
        assert!(editor.source_dirty());
        assert_eq!(
            std::fs::read(editor.active.as_ref().unwrap()).unwrap(),
            original
        );
    }
    #[test]
    fn linked_placement_can_cancel_then_commit_one_occurrence_and_undo() {
        let (_dir, mut editor, child) = editor();
        let before = editor.document().unwrap().digest();
        let child_bytes = std::fs::read(&child).unwrap();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        begin_review(&mut editor, child.clone()).unwrap();
        ready(&ctx, &mut editor);
        assert!(
            editor
                .apply(&[Edit::Rename {
                    id: ObjectId::new("base").unwrap(),
                    label: "Blocked".into(),
                }])
                .is_err()
        );
        action(&ctx, &mut editor, "Cancel");
        assert!(editor.assembly.tentative.is_none());
        assert_eq!(editor.document().unwrap().digest(), before);
        begin_review(&mut editor, child.clone()).unwrap();
        ready(&ctx, &mut editor);
        let part = tentative::child(&editor).unwrap().clone();
        let pose = Pose {
            position: [0.30, 0., 0.],
            ..Default::default()
        };
        tentative::set_pose(&mut editor, pose).unwrap();
        assert_eq!(editor.document().unwrap().digest(), before);
        action(&ctx, &mut editor, "Place Component");
        published(&ctx, &mut editor);
        let document = editor.document().unwrap();
        let placed = document
            .definition()
            .children()
            .iter()
            .find(|entry| entry.id == part)
            .unwrap();
        assert_eq!(
            placed.reference,
            Reference::External("../linked/component.xml".into())
        );
        assert_eq!(
            placed.expected_uid,
            crate::resolution::read_source(&child).unwrap().header().uid
        );
        assert_eq!(placed.pose, pose);
        let offsets = document.definition().attachments();
        assert_eq!(offsets.len(), 1);
        assert_eq!(
            offsets[0].method,
            crate::source::AttachmentMethod::Placement
        );
        assert_eq!(offsets[0].b.child(), Some(&part));
        let graph = editor.graph.as_ref().unwrap();
        graph.require_attachment_frames().unwrap();
        assert!(!graph.assembly_disconnected(&[]));
        assert_eq!(graph.bodies.len(), 3);
        assert_eq!(
            graph
                .constraints
                .iter()
                .filter(|c| c.joint.is_some())
                .count(),
            1
        );
        let moved = Pose {
            position: [0.3, 0.12, 0.],
            ..Default::default()
        };
        let edits = crate::workbench::spatial::move_component_edits(
            graph,
            document.definition(),
            &[],
            &part,
            moved,
        )
        .unwrap();
        editor.apply(&edits).unwrap();
        let graph = editor.graph.as_ref().unwrap();
        graph.require_attachment_frames().unwrap();
        assert_eq!(graph.placements[&vec![part.clone()]], moved);
        assert_eq!(
            graph.placements[&vec![phoxal::model::identity::InstanceId::new("base").unwrap()]],
            Pose::default()
        );
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), document.digest());
        assert!(!editor.session.as_ref().unwrap().files()[&child].editable);
        assert_eq!(std::fs::read(child).unwrap(), child_bytes);
        assert!(editor.session.as_mut().unwrap().undo().unwrap());
        editor.refresh().unwrap();
        assert_eq!(editor.document().unwrap().digest(), before);
        assert!(!editor.session.as_ref().unwrap().has_undo());
    }

    #[test]
    fn imported_link_prepares_the_real_geometry_before_changing_source() {
        let (_dir, mut editor, child) = editor();
        let asset = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/fixtures/workbench/imported/assets/cube.glb");
        std::fs::copy(asset, child.parent().unwrap().join("cube.glb")).unwrap();
        std::fs::write(&child, r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Imported module"><solid id="body" geometry="glb" asset="cube.glb" collider="convex"/><primary body="body"/></component>"#).unwrap();
        let before = editor.document().unwrap().digest();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        begin_review(&mut editor, child).unwrap();
        assert!(tentative::graph(&editor).is_none());
        ready(&ctx, &mut editor);
        let scope = vec![tentative::child(&editor).unwrap().clone()];
        let address = crate::assembly::Address {
            scope,
            object: ObjectId::new("body").unwrap(),
        };
        let body = &tentative::graph(&editor).unwrap().bodies[&address];
        let key = crate::assets::key(&body.source, &body.solid.geometry).unwrap();
        let asset = &tentative::assets(&editor).unwrap()[&key];
        let center = (DVec3::from_array(asset.bounds.0) + DVec3::from_array(asset.bounds.1)) * 0.5;
        let point = project(&editor, mechanics::point(body.pose, center.to_array()));
        assert_eq!(
            crate::viewport::surface(&editor, point).unwrap().body,
            address
        );
        assert_eq!(editor.document().unwrap().digest(), before);
    }

    #[test]
    fn known_owned_definition_reuse_keeps_its_ownership() {
        let (_dir, mut editor, _) = editor();
        let child = editor.active.as_ref().unwrap().with_file_name("base.xml");
        let before = editor.document().unwrap().digest();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        begin_review(&mut editor, child).unwrap();
        ready(&ctx, &mut editor);
        let part = tentative::child(&editor).unwrap().clone();
        assert_eq!(editor.document().unwrap().digest(), before);
        action(&ctx, &mut editor, "Place Component");
        published(&ctx, &mut editor);
        let document = editor.document().unwrap();
        let placed = document
            .definition()
            .children()
            .iter()
            .find(|entry| entry.id == part)
            .unwrap();
        assert_eq!(placed.reference, Reference::Owned("base.xml".into()));
    }

    #[test]
    fn changed_destination_and_selected_source_reject_the_tentative_placement() {
        let (_dir, mut editor, child) = editor();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let picker = ReferencePicker {
            source: editor.active.clone().unwrap(),
            scope: editor.occurrence.clone(),
            revision: editor.document().unwrap().digest(),
            job: Job::spawn(|_| Ok(None)),
        };
        assert!(picker.current(&editor));
        editor.occurrence.push(InstanceId::new("other").unwrap());
        assert!(!picker.current(&editor));
        editor.occurrence.clear();
        begin_review(&mut editor, child.clone()).unwrap();
        ready(&ctx, &mut editor);
        let source = editor.active.clone().unwrap();
        editor
            .session
            .as_mut()
            .unwrap()
            .apply(&source, &[Edit::RenameRoot("New owner".into())])
            .unwrap();
        editor.refresh().unwrap();
        assert!(!picker.current(&editor));
        let changed = editor.document().unwrap().digest();
        assert!(has_text(&ctx, &mut editor, "The destination changed"));
        assert!(tentative::graph(&editor).is_none());
        assert!(tentative::cancel(&mut editor));
        begin_review(&mut editor, child.clone()).unwrap();
        ready(&ctx, &mut editor);
        let text = std::fs::read_to_string(&child)
            .unwrap()
            .replace("Linked mechanism", "Changed mechanism");
        std::fs::write(child, text).unwrap();
        action(&ctx, &mut editor, "Place Component");
        assert!(has_text(&ctx, &mut editor, "The chosen source changed"));
        assert_eq!(editor.document().unwrap().digest(), changed);
    }
}
