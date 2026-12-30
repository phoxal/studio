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
    tentative::begin(editor, form, None)
}

pub(super) fn begin_project_review(
    editor: &mut Editor,
    path: PathBuf,
    library_alias: Option<InstanceId>,
    project: &phoxal_tooling::project::Project,
    addition: Option<crate::documents::LibraryAddition>,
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
            manifest: project.manifest.clone(),
            revision: project.revision,
            owner: true,
        }),
        Some(target_revision),
    )?;
    tentative::begin(editor, form, addition)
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
    bounds_in_frame(graph, scope, ready, child, moving, None)
}

fn bounds_in_frame(
    graph: &Graph,
    scope: &[InstanceId],
    ready: &crate::assets::Prepared,
    child: &[InstanceId],
    moving: bool,
    frame: Option<Pose>,
) -> Option<(DVec3, DVec3)> {
    let mut low = DVec3::splat(f64::INFINITY);
    let mut high = DVec3::splat(f64::NEG_INFINITY);
    for body in graph.bodies.values().filter(|b| {
        b.address.scope.starts_with(scope) && b.address.scope.starts_with(child) == moving
    }) {
        let pose = frame.map_or(body.pose, |origin| mechanics::relative(origin, body.pose));
        let (lo, hi) = body_bounds(body, ready, pose)?;
        low = low.min(lo);
        high = high.max(hi);
    }
    (low.is_finite() && high.is_finite()).then_some((low, high))
}

fn body_bounds(
    body: &assembly::Body,
    ready: &crate::assets::Prepared,
    pose: Pose,
) -> Option<(DVec3, DVec3)> {
    Some(
        if let Ok((shape, intrinsic)) = mechanics::primitive(&body.solid.geometry) {
            let aabb = shape.compute_aabb(&(mechanics::rigid(pose) * intrinsic));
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
                let point = DVec3::from_array(mechanics::point(pose, point));
                lo = lo.min(point);
                hi = hi.max(point);
            }
            (lo, hi)
        },
    )
}

/// Keep Enter useful for successive parts, including a falling box followed by a robot.
/// Suggest the nearest clear spot along the floor, leaving the space in front of a chassis free.
pub(crate) fn room_start_x(editor: &Editor, solid: &Solid, chassis: bool) -> f64 {
    let Some(graph) = &editor.graph else {
        return 0.;
    };
    let half = DVec3::from_array(crate::viewport::extent(&solid.geometry)) * 0.5;
    clear_x(graph, &editor.assets.ready, None, (-half, half), chassis)
}

/// Keep a duplicate at its original height and orientation, with clear
/// floor space on the closer side of the original object.
pub(crate) fn room_copy_pose(
    editor: &Editor,
    id: &ObjectId,
    child: &InstanceId,
) -> Result<Pose, String> {
    if !crate::scene_ui::can_edit_placement(editor)
        || editor.edit_in_progress_except_occurrence_inspection()
    {
        return Err("Finish the current edit before duplicating an object.".into());
    }
    let mut pose = crate::scene_ui::participant(editor, id)
        .ok_or("Select an object in the room.")?
        .pose;
    let graph = editor.graph.as_ref().ok_or("Wait for the room to load.")?;
    let assets = &editor.assets.ready;
    let bounds = bounds(graph, &[], assets, std::slice::from_ref(child), true)
        .ok_or("Wait for the object's geometry to load.")?;
    let left = clear_x(graph, assets, None, bounds, true);
    let right = clear_x(graph, assets, None, bounds, false);
    pose.position[0] += if left.abs() < right.abs() {
        left
    } else {
        right
    };
    Ok(pose)
}

/// The origin of an imported model need not be at its centre. Expand each
/// obstruction by the full footprint on the opposite side of the origin.
fn clear_x(
    graph: &Graph,
    assets: &crate::assets::Prepared,
    moving: Option<&[InstanceId]>,
    (low, high): (DVec3, DVec3),
    behind: bool,
) -> f64 {
    let direction = if behind { -1. } else { 1. };
    let mut spans = Vec::new();
    for body in graph.bodies.values() {
        if moving.is_some_and(|scope| body.address.scope.starts_with(scope)) {
            continue;
        }
        let Some((lo, hi)) = body_bounds(body, assets, body.pose) else {
            continue;
        };
        // Include raised parts too. They may fall into this footprint on Play.
        if hi.z <= 0. || lo.y >= high.y + 0.15 || hi.y <= low.y - 0.15 {
            continue;
        }
        let near = lo.x - (high.x + 0.24);
        let far = hi.x + (0.24 - low.x);
        spans.push(if behind { (-far, -near) } else { (near, far) });
    }
    spans.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let mut x = 0.;
    for (near, far) in spans {
        if near > x {
            break;
        }
        if far > x {
            x = (far * 100.).ceil() / 100.;
        }
    }
    direction * x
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
                std::time::Instant::now() < deadline && editor.error.is_none(),
                "placement did not settle. {:?} {:?}",
                editor.error,
                editor
                    .assembly
                    .tentative
                    .as_ref()
                    .and_then(|draft| draft.failure())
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

    fn ramp() -> PathBuf {
        crate::test_data::path(
            "library/components/fixtures-and-terrain/continuous-ramp/component.xml",
        )
    }

    fn assert_room_plays(room: &mut DocumentSession) {
        let root = room.resolve().unwrap();
        crate::run::Prepared::capture_saved(
            root,
            crate::run::Purpose::Manual,
            &std::sync::atomic::AtomicBool::new(false),
            |_| {},
        )
        .expect("The room must be ready to play after placement");
    }

    #[test]
    fn place_in_a_room_anchors_a_standalone_fixed_mesh() {
        let folder = tempfile::tempdir().unwrap();
        let path = ramp();
        let document = crate::resolution::read_source(&path).unwrap();
        let design = crate::setup::Origin::saved(&path, &document).unwrap();
        let mut session = crate::setup::create(folder.path(), Some(design)).unwrap();
        assert_room_plays(&mut session);
    }

    #[test]
    fn cancelling_a_room_library_preview_leaves_both_project_and_room_unchanged() {
        let folder = tempfile::tempdir().unwrap();
        let room = crate::setup::create(folder.path(), None).unwrap();
        let manifest = room.package.join("project.xml");
        let before = std::fs::read(&manifest).unwrap();
        let source = room.root().digest();
        let mut editor = Editor::testing(room);
        let ctx = crate::ui_qualification::context();
        crate::library_ui::open(&mut editor, crate::library_ui::Mode::AddToRoom);
        crate::library_ui::pick_part(&mut editor, "fixtures-and-terrain/continuous-ramp").unwrap();
        ready(&ctx, &mut editor);
        action(&ctx, &mut editor, "Cancel");
        assert_eq!(editor.document().unwrap().digest(), source);
        assert!(
            std::fs::read(&manifest).unwrap() == before,
            "Cancel saved a Library dependency"
        );
        assert!(!editor.dirty());
    }

    fn preview_room_item(ctx: &egui::Context, editor: &mut Editor, query: &str) {
        use crate::ui_qualification as ui;
        ui::click(ctx, editor, "Add to room");
        ui::click(ctx, editor, "From Library…");
        ui::frame(ctx, editor, vec![]);
        ui::frame(ctx, editor, vec![egui::Event::Text(query.into())]);
        let labels = ui::frame(ctx, editor, vec![]);
        assert!(
            labels.contains_key("Preview placement"),
            "{:?}",
            labels.keys()
        );
        ui::frame(
            ctx,
            editor,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(super::placing_reference(editor), "{:?}", editor.error);
        ready(ctx, editor);
    }

    #[test]
    fn single_match_from_the_room_previews_before_placing_and_records_the_version_once() {
        for (query, place) in [
            ("continuous", "Place Component"),
            ("phoxal robot v1", "Place System"),
        ] {
            let folder = tempfile::tempdir().unwrap();
            let room = crate::setup::create(folder.path(), None).unwrap();
            let manifest = room.package.join("project.xml");
            let mut editor = Editor::testing(room);
            let ctx = crate::ui_qualification::context();
            preview_room_item(&ctx, &mut editor, query);
            assert!(
                phoxal_tooling::project::Project::open(&manifest)
                    .unwrap()
                    .library
                    .is_none()
            );
            action(&ctx, &mut editor, place);
            published(&ctx, &mut editor);
            let project = phoxal_tooling::project::Project::open(&manifest).unwrap();
            assert_eq!(project.library.unwrap().definitions.len(), 1);
            let room = editor.session.as_mut().unwrap();
            room.save().unwrap();
            assert_room_plays(room);
        }
    }

    #[test]
    fn adding_a_fixed_mesh_to_a_room_explains_why_it_stays_in_place() {
        let folder = tempfile::tempdir().unwrap();
        let room = crate::setup::create(folder.path(), None).unwrap();
        let mut editor = Editor::testing(room);
        editor.canvas = egui::Rect::from_min_max(egui::pos2(250., 96.), egui::pos2(1280., 720.));
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);

        begin_review(&mut editor, ramp()).unwrap();
        ready(&ctx, &mut editor);
        assert!(has_text(&ctx, &mut editor, "Fixed in the room"));
        assert!(!has_text(&ctx, &mut editor, "Fixed to Environment"));
        action(&ctx, &mut editor, "Place Component");
        published(&ctx, &mut editor);
        let room = editor.session.as_mut().unwrap();
        room.save().unwrap();
        assert_room_plays(room);

        // A second copy must be visible beside the first, even for an off-centre imported mesh.
        begin_review(&mut editor, ramp()).unwrap();
        ready(&ctx, &mut editor);
        let child = super::placement_child(&editor).unwrap();
        let moving = std::slice::from_ref(child);
        let graph = super::placement_graph(&editor).unwrap();
        let assets = super::placement_assets(&editor).unwrap();
        let (low, _) = bounds(graph, &[], assets, moving, true).unwrap();
        let (_, high) = bounds(graph, &[], assets, moving, false).unwrap();
        assert!(
            low.x > high.x,
            "new mesh starts at {low:?} over an existing mesh ending at {high:?}"
        );
        action(&ctx, &mut editor, "Cancel");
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
        assert!(has_text(&ctx, &mut editor, "Name in room"));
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
    fn drag_a_real_device_to_a_face_and_review_the_fit_before_placing() {
        use crate::ui_qualification as ui;
        let (_folder, mut editor, _) = editor();
        let ctx = ui::context();
        ui::click(&ctx, &mut editor, "Start empty");
        ui::click(&ctx, &mut editor, "Build a robot");
        crate::construction::accept_placement(&mut editor);
        let before = editor.document().unwrap().digest();
        let manifest = editor.session.as_ref().unwrap().package.join("project.xml");
        let project_before = std::fs::read(&manifest).unwrap();
        let input = |editor: &mut Editor, events| {
            ui::frame_size(&ctx, editor, events, egui::vec2(1280., 720.))
        };
        for _ in 0..3 {
            input(&mut editor, vec![]);
        }
        let targets = input(&mut editor, vec![]);
        let tile = targets["Fit DDSM115 motor"];
        assert!(targets.contains_key("Fit D435 camera"));
        assert!(!editor.canvas.contains(tile));
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let face = project(&editor, [0., -0.05, 0.]);
        let hit = crate::viewport::surface(&editor, face).unwrap();
        assert!(hit.normal[1] < -0.999);
        for to in [editor.canvas.min + egui::vec2(14., 14.), face] {
            input(&mut editor, vec![egui::Event::PointerMoved(tile)]);
            input(&mut editor, vec![press(tile, true)]);
            input(
                &mut editor,
                vec![egui::Event::PointerMoved(tile + egui::vec2(14., 0.))],
            );
            input(&mut editor, vec![egui::Event::PointerMoved(to)]);
            assert!(editor.assembly.tentative.is_none());
            input(&mut editor, vec![press(to, false)]);
            assert_eq!(to == face, editor.assembly.tentative.is_some());
        }
        ready(&ctx, &mut editor);
        let pose = tentative::pose(&editor).unwrap();
        assert!((pose.position[1] + 0.05).abs() < 1e-6, "{pose:?}");
        assert!((DQuat::from_array(pose.rotation) * DVec3::Z + DVec3::Y).length() < 1e-6);
        assert!(editor.library.is_none());
        assert_eq!(editor.document().unwrap().digest(), before);
        ui::click(&ctx, &mut editor, "Cancel");
        assert_eq!(std::fs::read(&manifest).unwrap(), project_before);
        assert_eq!(editor.document().unwrap().digest(), before);

        ui::click(&ctx, &mut editor, "Fit D435 camera");
        ready(&ctx, &mut editor);
        let pose = tentative::pose(&editor).unwrap();
        assert!(
            pose.position[2] > 0. && pose.position[0].abs() < 0.001,
            "{pose:?}"
        );
        assert_eq!(std::fs::read(&manifest).unwrap(), project_before);
        ui::click(&ctx, &mut editor, "Place Component");
        published(&ctx, &mut editor);
        let design = editor.document().unwrap();
        assert_eq!(design.definition().children().len(), 2);
        let Definition::Assembly(assembly) = design.definition() else {
            panic!()
        };
        assert_eq!(assembly.integration.attachments.len(), 1);
        assert!(matches!(
            assembly.integration.children.last().unwrap().reference,
            Reference::Library(_)
        ));
        assert!(
            std::fs::read_to_string(&manifest)
                .unwrap()
                .contains("realsense-d435")
        );
        ui::click(&ctx, &mut editor, "Undo");
        assert_eq!(editor.document().unwrap().digest(), before);
    }

    #[test]
    fn opening_exact_adjustment_reveals_the_camera_fields_in_a_small_window() {
        use crate::ui_qualification as ui;
        let (_folder, mut editor, _) = editor();
        let ctx = ui::context();
        ui::click(&ctx, &mut editor, "Start empty");
        ui::click(&ctx, &mut editor, "Build a robot");
        crate::construction::accept_placement(&mut editor);
        ui::click(&ctx, &mut editor, "Fit D435 camera");
        ready(&ctx, &mut editor);
        let size = egui::vec2(1280., 720.);
        for _ in 0..6 {
            ui::frame_size(&ctx, &mut editor, vec![], size);
        }
        let pos = ui::frame_size(&ctx, &mut editor, vec![], size)["Exact position and rotation"];
        for pressed in [true, false] {
            ui::frame_size(
                &ctx,
                &mut editor,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
                size,
            );
        }
        for _ in 0..30 {
            ui::frame_size(&ctx, &mut editor, vec![], size);
        }
        let controls = ui::frame_bounds(&ctx, &mut editor, vec![], size)
            .into_iter()
            .collect::<std::collections::BTreeMap<_, _>>();
        let top = controls["Exact position and rotation"];
        let confirm = controls["Place Component"];
        for label in ["Position X mm", "Rotation XYZ Z deg"] {
            let field = controls[label];
            assert!(
                field.top() >= top.bottom() && field.bottom() < confirm.top(),
                "{label}: {field:?} outside {top:?} to {confirm:?}"
            );
        }
    }

    #[test]
    fn two_quick_motor_previews_use_free_sides_and_leave_the_view_clear() {
        use crate::ui_qualification as ui;
        let (_folder, mut editor, _) = editor();
        let ctx = ui::context();
        ui::click(&ctx, &mut editor, "Start empty");
        ui::click(&ctx, &mut editor, "Build a robot");
        crate::construction::accept_placement(&mut editor);
        for (face, side) in [("Right", -1.), ("Left", 1.)] {
            ui::click(&ctx, &mut editor, "Fit DDSM115 motor");
            ready(&ctx, &mut editor);
            let pose = tentative::pose(&editor).unwrap();
            assert!(
                (pose.position[1] - side * 0.05).abs() < 1e-8,
                "{face} at {pose:?}"
            );
            let fit = ui::frame(&ctx, &mut editor, vec![]);
            assert!(fit.contains_key("Exact position and rotation"));
            assert!(!fit.contains_key("Add from Library…"));
            assert!(fit.get("Move").unwrap().y < editor.canvas.top());
            assert!(fit.get("Rotate").unwrap().y < editor.canvas.top());
            for label in ["Right", "Left", "Top", "Front", "Bottom", "Rear"] {
                assert!(fit.contains_key(label));
            }
            ui::click(&ctx, &mut editor, "Rotate");
            assert!(matches!(
                tentative::tool(&editor),
                Some(PlacementTool::Rotate)
            ));
            ui::click(&ctx, &mut editor, "Move");
            assert!(matches!(
                tentative::tool(&editor),
                Some(PlacementTool::Move)
            ));
            assert!(!fit.contains_key("Position X mm"));
            ui::click(&ctx, &mut editor, "Exact position and rotation");
            assert!(ui::frame(&ctx, &mut editor, vec![]).contains_key("Position X mm"));
            ui::click(&ctx, &mut editor, "Place Component");
            published(&ctx, &mut editor);
            let objects = ui::frame(&ctx, &mut editor, vec![]);
            assert!(
                objects.contains_key(&format!("{face} DDSM115")),
                "{:?}",
                objects.keys()
            );
            assert!(!objects.contains_key("Close object editor"));
        }
        let doc = editor.document().unwrap();
        let initial = doc.digest();
        ui::click(&ctx, &mut editor, "Fit DDSM115 motor");
        ready(&ctx, &mut editor);
        let labels = ui::frame(&ctx, &mut editor, vec![]);
        assert!(
            labels.keys().any(|label| label.contains("already here")),
            "{:?}",
            labels.keys()
        );
        ui::click(&ctx, &mut editor, "Cancel");
        assert_eq!(editor.document().unwrap().digest(), initial);
    }

    #[test]
    fn dragging_an_installed_motor_keeps_it_on_the_same_side_and_moves_the_attachment() {
        use crate::ui_qualification as ui;
        let (_folder, mut editor, _) = editor();
        let ctx = ui::context();
        ui::click(&ctx, &mut editor, "Start empty");
        ui::click(&ctx, &mut editor, "Build a robot");
        crate::construction::accept_placement(&mut editor);
        ui::click(&ctx, &mut editor, "Fit DDSM115 motor");
        ready(&ctx, &mut editor);
        let id = tentative::child(&editor).unwrap().clone();
        ui::click(&ctx, &mut editor, "Place Component");
        published(&ctx, &mut editor);
        assert!(
            !editor.assets.is_loading(),
            "Reuse the device preview already verified for this placement"
        );
        ui::frame(&ctx, &mut editor, vec![]);
        crate::viewport::fit_all(&mut editor);
        let before = editor.document().unwrap();
        let pose = before
            .definition()
            .children()
            .iter()
            .find(|c| c.id == id)
            .unwrap()
            .pose;
        let at = project(&editor, [-0.015, -0.097, -0.012]);
        let hit = crate::viewport::surface(&editor, at).unwrap();
        assert_eq!(hit.id.as_str(), id.as_str());
        let target = [
            hit.position[0] + 0.027,
            hit.position[1],
            hit.position[2] - 0.008,
        ];
        let to = project(&editor, target);
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        ui::frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(at)]);
        ui::frame(&ctx, &mut editor, vec![press(at, true)]);
        ui::frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(to)]);
        assert_eq!(editor.document().unwrap().digest(), before.digest());
        ui::frame(&ctx, &mut editor, vec![press(to, false)]);
        let after = editor.document().unwrap();
        let moved = after
            .definition()
            .children()
            .iter()
            .find(|c| c.id == id)
            .unwrap()
            .pose;
        assert!(
            (moved.position[1] - pose.position[1]).abs() < 1e-10,
            "{pose:?} -> {moved:?}"
        );
        assert!((moved.position[0] - 0.027).abs() < 0.00001, "{moved:?}");
        assert!((moved.position[2] + 0.008).abs() < 0.00001);
        assert_eq!(moved.rotation, pose.rotation);
        assert_eq!(
            before.definition().children()[0].pose,
            after.definition().children()[0].pose
        );
        assert_ne!(
            before.definition().attachments(),
            after.definition().attachments()
        );
        editor.graph.as_ref().unwrap().require_valid().unwrap();
        ui::click(&ctx, &mut editor, "Undo");
        assert_eq!(editor.document().unwrap().digest(), before.digest());
        for (command, delta) in [
            ("Offset", egui::vec2(0., -28.)),
            ("Turn", egui::vec2(27., 0.)),
        ] {
            let controls = ui::frame(&ctx, &mut editor, vec![]);
            let start = *controls
                .get(command)
                .unwrap_or_else(|| panic!("{command}: {:?}", controls.keys()));
            let end = start + delta;
            ui::frame(
                &ctx,
                &mut editor,
                vec![egui::Event::PointerMoved(start), press(start, true)],
            );
            ui::frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(end)]);
            ui::frame(&ctx, &mut editor, vec![press(end, false)]);
            let updated = editor.document().unwrap();
            let next = updated
                .definition()
                .children()
                .iter()
                .find(|c| c.id == id)
                .unwrap()
                .pose;
            if command == "Offset" {
                assert!(next.position[1] < pose.position[1] - 0.001, "{next:?}");
                assert!((next.position[2] - pose.position[2]).abs() < 1e-8);
                assert_eq!(next.rotation, pose.rotation);
            } else {
                use bevy::math::{DQuat, DVec3};
                assert!(
                    (DVec3::from_array(next.position) - DVec3::from_array(pose.position)).length()
                        < 1e-8
                );
                let rotated = DQuat::from_array(next.rotation);
                assert!((rotated * DVec3::Z + DVec3::Y).length() < 1e-8);
                assert!(
                    (rotated
                        .angle_between(DQuat::from_array(pose.rotation))
                        .to_degrees()
                        - 27.)
                        .abs()
                        < 1e-4
                );
            }
            ui::click(&ctx, &mut editor, "Undo");
            assert_eq!(editor.document().unwrap().digest(), before.digest());
        }
    }

    #[test]
    fn drag_a_fitted_motor_on_its_face_then_cancel_without_modifying_the_robot() {
        use crate::ui_qualification as ui;
        let (_folder, mut editor, _) = editor();
        let ctx = ui::context();
        ui::click(&ctx, &mut editor, "Start empty");
        ui::click(&ctx, &mut editor, "Add to room");
        ui::click(&ctx, &mut editor, "Robot chassis");
        crate::construction::accept_placement(&mut editor);
        let before = editor.document().unwrap().digest();
        search_part(&ctx, &mut editor, "ddsm115");
        ready(&ctx, &mut editor);
        ui::click(&ctx, &mut editor, "Right");
        ui::frame(&ctx, &mut editor, vec![]);
        let pose = tentative::pose(&editor).unwrap();
        let at = project(&editor, [-0.015, -0.097, -0.012]);
        let hit = crate::viewport::surface(&editor, at).unwrap();
        assert_eq!(hit.id.as_str(), tentative::child(&editor).unwrap().as_str());
        let target = [
            hit.position[0] + 0.027,
            hit.position[1],
            hit.position[2] - 0.008,
        ];
        let to = project(&editor, target);
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        ui::frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(at)]);
        ui::frame(&ctx, &mut editor, vec![press(at, true)]);
        ui::frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(to)]);
        assert_eq!(tentative::pose(&editor), Some(pose));
        ui::frame(&ctx, &mut editor, vec![press(to, false)]);
        let dragged = tentative::pose(&editor).unwrap();
        assert!(
            (dragged.position[0] - 0.027).abs() < 0.00001,
            "{pose:?} to {dragged:?}"
        );
        assert!((dragged.position[1] - pose.position[1]).abs() < 1e-10);
        assert!((dragged.position[2] + 0.008).abs() < 0.00001);
        assert_eq!(dragged.rotation, pose.rotation);
        assert_eq!(editor.document().unwrap().digest(), before);
        ui::click(&ctx, &mut editor, "Cancel");
        assert!(tentative::pose(&editor).is_none());
        assert_eq!(editor.document().unwrap().digest(), before);
    }

    #[test]
    fn a_single_wheel_is_ready_to_hold_on_the_chassis_without_arming_or_saving() {
        use crate::{assembly::Address, ui_qualification as ui};
        use std::time::{Duration, Instant};
        let (_folder, mut editor, _) = editor();
        let ctx = ui::context();
        ui::click(&ctx, &mut editor, "Start empty");
        ui::click(&ctx, &mut editor, "Add to room");
        ui::click(&ctx, &mut editor, "Robot chassis");
        crate::construction::accept_placement(&mut editor);
        let robot = editor.occurrence[0].clone();
        ui::click(&ctx, &mut editor, "Add to Components");
        ui::click(&ctx, &mut editor, "From Library…");
        crate::library_ui::pick_part(&mut editor, "motion-and-mechanics/ddsm115").unwrap();
        ready(&ctx, &mut editor);
        let id = tentative::child(&editor).unwrap().clone();
        tentative::set_pose(
            &mut editor,
            Pose {
                position: [0., 0.07, -0.01],
                rotation: bevy::math::DQuat::from_rotation_x(-std::f64::consts::FRAC_PI_2)
                    .to_array(),
            },
        )
        .unwrap();
        ui::click(&ctx, &mut editor, "Place Component");
        published(&ctx, &mut editor);
        let axis: Address = format!("{robot}/{id}/axle").parse().unwrap();
        ui::click(&ctx, &mut editor, "Return to room");
        ui::click(&ctx, &mut editor, "Play");
        let deadline = Instant::now() + Duration::from_secs(10);
        let at = loop {
            editor.poll();
            assert!(
                Instant::now() < deadline && editor.error.is_none(),
                "{:?}",
                editor.error
            );
            let labels = ui::frame(&ctx, &mut editor, Vec::new());
            if let Some(obs) = &editor.run.state.observation
                && obs.time_ns > 1_000_000_000
            {
                assert!(
                    labels.contains_key("Simulated supply"),
                    "{:?}",
                    labels.keys()
                );
                let control = labels["Hold to run"];
                assert!(
                    editor.canvas.contains(control),
                    "Control at {control:?} is outside {:?}",
                    editor.canvas
                );
                assert!(editor.canvas.contains(labels["Track controlled robot"]));
                break control;
            }
            std::thread::sleep(Duration::from_millis(8));
        };
        let setting = editor.run.inspector.manual.motor(&axis, 100.).1;
        ui::click(&ctx, &mut editor, "Reverse Waveshare DDSM115");
        assert_eq!(editor.run.inspector.manual.motor(&axis, 100.).1, -setting);
        assert!(editor.run.input.is_none());
        ui::click(&ctx, &mut editor, "Reverse Waveshare DDSM115");
        assert_eq!(editor.run.inspector.manual.motor(&axis, 100.).1, setting);
        ui::click(&ctx, &mut editor, "Track controlled robot");
        assert!(editor.system_follow.is_some());
        ui::click(&ctx, &mut editor, "Stop tracking");
        assert!(editor.system_follow.is_none());
        ui::frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(at)]);
        let press = |pressed| {
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]
        };
        ui::frame(&ctx, &mut editor, press(true));
        let start = editor.run.state.observation.as_ref().unwrap().time_ns;
        let mut peak = 0.0_f64;
        loop {
            std::thread::sleep(Duration::from_millis(10));
            editor.poll();
            ui::frame(&ctx, &mut editor, vec![]);
            assert!(
                Instant::now() < deadline && editor.error.is_none() && editor.run.input.is_some(),
                "{:?}",
                editor.error
            );
            let obs = editor.run.state.observation.as_ref().unwrap();
            let elapsed = obs.time_ns - start;
            peak = peak.max(obs.powered.encoders[&axis].value.unwrap().velocity);
            if elapsed > 200_000_000 {
                assert!(obs.actuation[&axis].target.is_some());
            }
            if elapsed > 900_000_000 {
                break;
            }
        }
        ui::frame(&ctx, &mut editor, press(false));
        assert!(editor.run.input.is_none());
        assert!(peak > 0.3, "single wheel peak encoder {peak:.3} rad/s");

        // One motor, one command. The inspector can still drive it when the
        // viewport controls are folded away.
        crate::run_ui::inspect_marker(
            &mut editor,
            crate::run_ui::Selection::Actuation(axis.clone()),
        );
        ui::frame(&ctx, &mut editor, vec![]);
        let visible = ui::frame(&ctx, &mut editor, vec![]);
        assert!(visible.contains_key("Hold to run"));
        assert!(!visible.contains_key("Hold to drive actuator"));
        assert!(!visible.contains_key("Target speed"));
        assert!(!visible.contains_key(&axis.to_string()));
        assert!(visible.contains_key("Requested effort"));

        // A short report fits below the current controls even in a compact
        // window. Scrolling them away would move the button to the inspector.
        ctx.style_mut_of(ctx.theme(), |style| {
            style.scroll_animation = egui::style::ScrollAnimation::none();
        });
        let size = egui::vec2(1280., 720.);
        let baseline = ui::frame_size(&ctx, &mut editor, vec![], size)["Hold to run"];
        ui::click(&ctx, &mut editor, "Check motion");
        while !ui::frame_size(&ctx, &mut editor, vec![], size).contains_key("Motion check results")
        {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        for _ in 0..3 {
            ui::frame_size(&ctx, &mut editor, vec![], size);
        }
        let shown = ui::frame_size(&ctx, &mut editor, vec![], size);
        assert_eq!(shown["Hold to run"].y, baseline.y);
        assert!(!shown.contains_key("Hold to drive actuator"));

        ui::click(&ctx, &mut editor, "Close check results");
        assert!(!ui::frame(&ctx, &mut editor, vec![]).contains_key("Motion check results"));
        ui::click(&ctx, &mut editor, "Hide device controls");
        let collapsed = ui::frame(&ctx, &mut editor, vec![]);
        assert!(!collapsed.contains_key("Hold to run"));
        assert!(collapsed.contains_key("Hold to drive actuator"));
        assert!(collapsed.contains_key("Target speed"));
        assert!(editor.run.input.is_none());
    }

    fn search_part(ctx: &egui::Context, editor: &mut Editor, query: &str) {
        use crate::ui_qualification as ui;

        ui::click(ctx, editor, "Add from Library…");
        let enter = || egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            modifiers: egui::Modifiers::NONE,
            pressed: true,
            repeat: false,
        };
        for _ in 0..2 {
            ui::frame(ctx, editor, vec![]);
        }
        let rows = ui::frame(ctx, editor, vec![egui::Event::Text(query.into())]);
        assert!(
            rows.keys()
                .any(|label| label.to_lowercase().contains(query)),
            "{:?}",
            rows.keys()
        );
        ui::frame(ctx, editor, vec![enter()]);
        assert!(
            editor.library.is_none(),
            "Search should open fitting for {query}"
        );
        assert!(super::placing_reference(editor));
    }

    #[test]
    fn a_reopened_linked_room_can_fit_a_motor_to_a_second_robot() {
        use crate::ui_qualification as ui;
        let (folder, mut editor, _) = editor();
        let original = editor.active.clone().unwrap();
        let before = std::fs::read(&original).unwrap();
        let room = folder.path().join("two");
        editor.new_scenario_from_active();
        editor
            .first_save(&room, "Two robots".into(), true, false)
            .unwrap();
        drop(editor);

        let mut editor =
            Editor::testing(DocumentSession::open_independent(room.join("scenario.xml")).unwrap());
        let ctx = ui::context();
        ui::click(&ctx, &mut editor, "Add to room");
        ui::click(&ctx, &mut editor, "Robot chassis");
        crate::construction::accept_placement(&mut editor);
        assert!(editor.editing_in_room());
        search_part(&ctx, &mut editor, "ddsm115");
        ready(&ctx, &mut editor);
        ui::click(&ctx, &mut editor, "Left");
        ui::click(&ctx, &mut editor, "Place Component");
        published(&ctx, &mut editor);
        editor.session.as_mut().unwrap().save().unwrap();
        let root = crate::resolution::resolve(room.join("scenario.xml")).unwrap();
        root.require_valid().unwrap();
        assert_eq!(root.root().definition().children().len(), 2);
        assert!(root.definitions.contains_key(&original));
        assert!(!root.definitions[&original].editable);
        assert_eq!(std::fs::read(&original).unwrap(), before);
        let project = phoxal_tooling::project::Project::open(&room).unwrap();
        assert_eq!(project.library.unwrap().definitions.len(), 1);
        assert!(!project.definitions.contains(&original));
    }

    #[test]
    fn fitting_a_new_device_leaves_the_saved_room_untouched_until_confirmed() {
        use crate::ui_qualification as ui;
        use std::fs;

        let (folder, mut editor, _) = editor();
        let ctx = ui::context();
        ui::click(&ctx, &mut editor, "Start empty");
        ui::click(&ctx, &mut editor, "Add to room");
        ui::click(&ctx, &mut editor, "Robot chassis");
        crate::construction::accept_placement(&mut editor);
        editor
            .first_save(&folder.path().join("room"), "My room".into(), true, false)
            .unwrap();
        assert!(editor.editing_in_room());
        let session = editor.session.as_ref().unwrap();
        let manifest = session.project_manifest().unwrap().to_path_buf();
        let room = session.entry.clone();
        let robot = editor.active.clone().unwrap();
        let saved = || [&manifest, &room, &robot].map(|path| fs::read(path).unwrap());
        let before = saved();
        let inspect = |editor: &mut Editor| {
            ui::click(&ctx, editor, "Add from Library…");
            crate::library_ui::pick_part(editor, "sensing/realsense-d435").unwrap();
            ready(&ctx, editor);
            ui::click(&ctx, editor, "Top");
        };

        inspect(&mut editor);
        ui::click(&ctx, &mut editor, "Cancel");
        assert!(!editor.source_dirty());
        assert_eq!(
            saved(),
            before,
            "Cancel must not publish the Library version"
        );

        inspect(&mut editor);
        let mut changed = before[0].clone();
        changed.push(b'\n');
        fs::write(&manifest, &changed).unwrap();
        ui::click(&ctx, &mut editor, "Place Component");
        assert!(
            editor
                .assembly
                .tentative
                .as_ref()
                .unwrap()
                .failure()
                .is_some()
        );
        assert_eq!(saved()[0], changed);
        assert!(!editor.source_dirty());
        ui::click(&ctx, &mut editor, "Cancel");
        fs::write(&manifest, &before[0]).unwrap();

        search_part(&ctx, &mut editor, "d435");
        ready(&ctx, &mut editor);
        ui::click(&ctx, &mut editor, "Top");
        assert_eq!(saved(), before);
        ui::click(&ctx, &mut editor, "Place Component");
        published(&ctx, &mut editor);
        assert_eq!(editor.document().unwrap().definition().children().len(), 2);
        let after = saved();
        assert_ne!(before[0], after[0]);
        assert_eq!(before[1..], after[1..]);
        assert!(editor.source_dirty());
        let session = editor.session.as_mut().unwrap();
        assert!(session.undo().unwrap());
        assert_eq!(
            session.resolve().unwrap().definitions[&robot]
                .document
                .definition()
                .children()
                .len(),
            1
        );
        assert!(session.redo().unwrap());
        editor.save().unwrap();
        let root = crate::resolution::resolve(room).unwrap();
        root.require_valid().unwrap();
        let design = root.definitions[&robot].document.definition();
        assert_eq!(design.children().len(), 2);
        assert_eq!(design.attachments().len(), 1);
    }

    #[test]
    fn empty_room_builds_a_robot_and_drives_the_attached_axles_without_programs() {
        use crate::{
            assembly::Address,
            run::{
                Mode,
                live_inspector::{Direct, Lease},
            },
            ui_qualification as ui,
        };
        use std::{
            collections::BTreeMap,
            time::{Duration, Instant},
        };
        let (folder, mut editor, _) = editor();
        let ctx = ui::context();
        ui::click(&ctx, &mut editor, "Start empty");
        let entry = editor.active.clone().unwrap();
        assert!(editor.untitled());
        ui::click(&ctx, &mut editor, "Add to room");
        ui::click(&ctx, &mut editor, "Robot chassis");
        assert!(editor.construction.placing.is_some(), "{:?}", editor.error);
        crate::construction::accept_placement(&mut editor);
        assert!(editor.error.is_none(), "{:?}", editor.error);
        let robot = editor.occurrence[0].clone();
        assert_eq!(
            editor.active.as_ref().unwrap().file_name().unwrap(),
            "component.xml"
        );
        assert_eq!(editor.document().unwrap().definition().children().len(), 1);
        let mut ids = Vec::new();
        for (model, face, target) in [
            ("motion-and-mechanics/ddsm115", "Left", "solid:stator"),
            ("motion-and-mechanics/ddsm115", "Right", "solid:stator"),
            ("sensing/realsense-d435", "Top", "hardware.solid:housing"),
        ] {
            if face == "Right" {
                ui::click(&ctx, &mut editor, "Add to Components");
                ui::click(&ctx, &mut editor, "From Library…");
                crate::library_ui::pick_part(&mut editor, model).unwrap();
            } else {
                search_part(
                    &ctx,
                    &mut editor,
                    if face == "Left" { "ddsm115" } else { "d435" },
                );
            }
            ready(&ctx, &mut editor);
            let id = tentative::child(&editor).unwrap().clone();
            let graph = tentative::graph(&editor).unwrap();
            let visible: Vec<_> = crate::viewport::bodies(&editor)
                .into_iter()
                .filter(|b| b.address.scope.get(1) == Some(&id))
                .collect();
            assert!(!visible.is_empty());
            for body in visible {
                assert_eq!(
                    body.color,
                    graph.bodies[&body.address].surface_color(),
                    "the preview must keep the authored finish"
                );
            }
            if face == "Top" {
                let lens = tentative::placement_lens(&editor).unwrap();
                assert_eq!(lens.address.scope[1], id);
                assert!(lens.color());
                assert_eq!(lens.view, "69.0° × 42.0° field of view");
                let previous = tentative::pose(&editor);
                ui::click(&ctx, &mut editor, "Depth");
                let lens = tentative::placement_lens(&editor).unwrap();
                assert!(!lens.color());
                assert_eq!(lens.view, "87.0° × 58.0° field of view");
                ui::click(&ctx, &mut editor, "Hide field of view");
                assert!(tentative::placement_lens(&editor).is_none());
                assert_eq!(tentative::pose(&editor), previous);
            } else {
                assert!(tentative::placement_lens(&editor).is_none());
            }
            ui::click(&ctx, &mut editor, face);
            let pose = tentative::pose(&editor).unwrap();
            let normal = bevy::math::DQuat::from_array(pose.rotation) * DVec3::Z;
            let expected = match face {
                "Left" => DVec3::Y,
                "Right" => -DVec3::Y,
                _ => DVec3::Z,
            };
            assert!(normal.distance(expected) < 1e-8, "{face} · {pose:?}");
            let offset = DVec3::from_array(pose.position).dot(expected);
            let distance = if face == "Top" { 0.0325 } else { 0.05 };
            assert!((offset - distance).abs() < 1e-10, "{face} · {pose:?}");
            assert!(DVec3::from_array(pose.position).distance(expected * distance) < 1e-10);
            ui::click(&ctx, &mut editor, "Place Component");
            published(&ctx, &mut editor);
            let b = Endpoint::parse(&format!("{id}.{target}")).unwrap();
            let document = editor.document().unwrap();
            assert!(document.definition().attachments().iter().any(
                |joint| joint.b == b && joint.a.child().is_some_and(|id| id.as_str() == "body")
            ));
            ids.push(id);
        }
        ui::click(&ctx, &mut editor, "Return to room");
        assert_eq!(editor.active, Some(entry));
        assert!(editor.source_dirty());
        let root = editor.resolved.as_ref().unwrap();
        assert!(crate::setup::starter::drive_pair(root, &robot).is_none());
        ui::click(&ctx, &mut editor, "Play");
        let deadline = Instant::now() + Duration::from_secs(8);
        let axes: BTreeMap<Address, Direct> = ids
            .iter()
            .take(2)
            .enumerate()
            .map(|(i, id)| {
                (
                    format!("{robot}/{id}/axle").parse().unwrap(),
                    Direct::Velocity(if i == 0 { 2. } else { -2. }),
                )
            })
            .collect();
        loop {
            editor.poll();
            assert!(
                Instant::now() < deadline
                    && editor.error.is_none()
                    && editor.run.error.is_none()
                    && editor.run.state.error.is_none(),
                "{:?} {:?} {:?}",
                editor.error,
                editor.run.error,
                editor.run.state.error
            );
            if editor.run.state.mode == Mode::Running
                && let Some(observation) = &editor.run.state.observation
            {
                let capture = editor.run.state.prepared.as_ref().unwrap();
                assert!(capture.allows_direct() && capture.powered.plan.execution.is_empty());
                assert_eq!(editor.run.subject.as_ref(), Some(&robot));
                assert_eq!(capture.subjects.len(), 1);
                assert_eq!(observation.powered.perception.len(), 2);
                if axes.iter().all(|(joint, command)| {
                    let Direct::Velocity(speed) = command else {
                        unreachable!()
                    };
                    observation.powered.encoders[joint]
                        .value
                        .is_some_and(|reading| reading.velocity * speed.signum() > 0.5)
                }) {
                    editor
                        .run
                        .command_devices(observation.identity.clone(), None)
                        .unwrap();
                    break;
                }
                editor
                    .run
                    .command_devices(
                        observation.identity.clone(),
                        Some(Lease {
                            commands: axes.clone(),
                            until: Instant::now() + Duration::from_millis(150),
                        }),
                    )
                    .unwrap();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let labels = ui::frame(&ctx, &mut editor, vec![]);
        assert!(!labels.contains_key("Hold to drive"));
        assert!(labels.contains_key("Color") && labels.contains_key("Depth"));
        for device in ["Waveshare DDSM115", "Waveshare DDSM115 2"] {
            assert!(
                labels.contains_key(&format!("{device} · Wheel rotation")),
                "{device}"
            );
        }
        ui::click(&ctx, &mut editor, "Stop");
        let session = editor.session.as_mut().unwrap();
        let destination = folder.path().join("my first robot");
        let saved = session
            .plan_first_save(&destination, "My first robot".into(), false, false)
            .unwrap()
            .commit(session)
            .unwrap();
        let root = crate::resolution::resolve(saved).unwrap();
        root.require_valid().unwrap();
        assert_eq!(crate::run::manual_subjects(&root), vec![robot]);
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
        let original_entry = editor.active.clone().unwrap();
        ui_qualification::click(&ctx, &mut editor, "Place in a room");
        assert!(
            editor.pending.is_none() && editor.untitled(),
            "{:?}",
            editor.error
        );
        assert!(!editor.run.preparing && editor.run.state.mode == Mode::Stopped);
        ui_qualification::click(&ctx, &mut editor, "Play");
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
        assert!(prepared.purpose == crate::run::Purpose::Manual && prepared.allows_direct());
        assert_eq!(prepared.graph.constraints.len(), 5);
        let labels =
            ui_qualification::frame_size(&ctx, &mut editor, vec![], egui::vec2(1280., 720.));
        assert!(
            labels.contains_key("Color")
                && labels.contains_key("Depth")
                && labels.contains_key("Open camera")
                && editor.canvas.contains(labels["Select a device above"])
                && labels["Select a device above"].y > labels["Open camera"].y,
            "Missing camera views: {:?}",
            labels.keys()
        );
        assert!(
            !labels.contains_key("Views") && !labels.contains_key("Hold to drive"),
            "A custom robot uses its own motors without the starter direction mapping"
        );
        assert!(labels["Check alignment"].y < 650.);
        ctx.style_mut_of(ctx.theme(), |style| {
            style.scroll_animation = egui::style::ScrollAnimation::none();
        });
        ui_qualification::click(&ctx, &mut editor, "Check alignment");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let screen = egui::vec2(1280., 720.);
            let frame = ui_qualification::frame_size(&ctx, &mut editor, vec![], screen);
            if frame.contains_key("Alignment check results") {
                assert!(
                    frame
                        .keys()
                        .any(|label| label.starts_with("Facing in world axes"))
                );
                for _ in 0..3 {
                    ui_qualification::frame_size(&ctx, &mut editor, vec![], screen);
                }
                let shown = ui_qualification::frame_size(&ctx, &mut editor, vec![], screen);
                let heading = shown["Alignment check results"];
                let reading = shown
                    .iter()
                    .find(|(s, _)| s.starts_with("Facing in world axes"))
                    .unwrap()
                    .1;
                assert!(
                    reading.y < 676. && heading.y < reading.y && heading.y > 112.,
                    "Compact alignment result fell out of view at {heading:?}, {reading:?}"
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
        editor.request(crate::app::Intent::Open(original_entry));
        assert!(editor.pending.is_none());
        assert_eq!(editor.document_tabs().len(), 2);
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
