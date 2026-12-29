use super::*;
#[cfg(test)]
use crate::run::PlaybackAction;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

fn fixture() -> (tempfile::TempDir, Editor) {
    let directory = tempfile::tempdir().unwrap();
    let uid = |n| phoxal::model::identity::DefinitionUid::from_bytes([n; 16]).unwrap();
    std::fs::write(directory.path().join("part.xml"),format!(r#"<component schema="1" uid="{}" name="Physical part"><solid id="body" geometry="box" size="0.2 0.2 0.1"/><primary body="body"/></component>"#,uid(231))).unwrap();
    std::fs::write(directory.path().join("system.xml"),format!(r#"<system schema="1" uid="{}" name="Robot"><include id="left" ownership="owned" path="part.xml"/><include id="right" ownership="owned" path="part.xml" position="0.2 0 0"/><attachment id="join" a="left.solid:body" b="right.solid:body" frame_a="0.2 0 0"/></system>"#,uid(232))).unwrap();
    std::fs::write(directory.path().join("scene.xml"),format!(r#"<scene schema="1" uid="{}" name="A deliberately long Scene name for the compact shared workspace header"><environment gravity="0 0 0" ground="false"/><include id="robot" label="Robot" ownership="owned" path="system.xml"/><include id="charger" label="Charger" ownership="owned" path="part.xml" position="0.8 0 0" placement="fixed"><anchor endpoint="primary"/></include></scene>"#,uid(233))).unwrap();
    let mut editor = Editor::testing(
        crate::documents::DocumentSession::open(directory.path().join("scene.xml")).unwrap(),
    );
    editor.preferences.structure_width = 280.;
    editor.resolved.as_ref().unwrap().require_valid().unwrap();
    (directory, editor)
}
fn wait(editor: &mut Editor, predicate: impl Fn(&Editor) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        editor.run.poll();
        if predicate(editor) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{:?} {:?}",
            editor.run.state.mode,
            editor.run.error
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}
fn context() -> egui::Context {
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    ctx
}

#[test]
fn scene_panels_keep_environment_fields_and_framing_inside_the_canvas() {
    let (_directory, mut editor) = fixture();
    let ctx = context();
    let desktop = egui::vec2(1440., 900.);
    let compact = egui::vec2(1024., 640.);
    let before = editor.document().unwrap().digest();
    draw(&ctx, &mut editor, desktop);
    crate::viewport::fit_all(&mut editor);
    let fit_before_environment = editor.frame_request;
    let camera = editor.view.clone();
    click(&ctx, &mut editor, desktop, "Environment");
    draw(&ctx, &mut editor, desktop);
    assert_eq!(editor.frame_request, fit_before_environment);
    assert!(editor.view == camera);
    for size in [desktop, compact] {
        let nodes = draw(&ctx, &mut editor, size);
        let browser = crate::ui_qualification::structure_rect(&ctx);
        let inspector = ui::panels::object_rect(&ctx).unwrap();
        let orientation = widgets::orientation::bounds(editor.canvas);
        let frame = crate::workbench::design_overlay::frame_rect(&editor);
        assert!(browser.right() <= editor.canvas.left() + 1.);
        assert!(editor.canvas.contains_rect(inspector));
        assert!(!orientation.intersects(inspector));
        assert!(browser.height() >= editor.canvas.height());
        assert!(frame.left() >= browser.right() - 1.);
        assert!(frame.right() < inspector.left());
        assert!(nodes.contains_key("Hide Inspector") && nodes.contains_key("Done"));
        crate::viewport::fit_all(&mut editor);
        for body in crate::viewport::bodies(&editor) {
            let bounds = crate::viewport::projected_bounds(&editor, &body).unwrap();
            assert!(
                editor.canvas.expand(1.).contains_rect(bounds),
                "{bounds:?} outside {:?}",
                editor.canvas
            );
        }
    }

    let narrow = egui::vec2(900., 640.);
    let nodes = draw(&ctx, &mut editor, narrow);
    assert!(nodes.contains_key("Hide Browser") && nodes.contains_key("Hide Inspector"));
    click(&ctx, &mut editor, narrow, "Hide Browser");
    assert!(draw(&ctx, &mut editor, narrow).contains_key("Done"));
    click(&ctx, &mut editor, narrow, "Show Browser");
    assert!(draw(&ctx, &mut editor, desktop).contains_key("Hide Inspector"));

    click(&ctx, &mut editor, desktop, "Hide Inspector");
    assert!(draw(&ctx, &mut editor, desktop).contains_key("Show Inspector"));
    assert!(crate::scene_ui::environment_open(&editor));
    click(&ctx, &mut editor, desktop, "Show Inspector");
    assert!(draw(&ctx, &mut editor, desktop).contains_key("Done"));
    assert_eq!(editor.document().unwrap().digest(), before);
}

#[test]
fn environment_fits_its_collapsed_fields_and_resizes_when_lighting_opens() {
    let (_directory, mut editor) = fixture();
    let ctx = crate::ui_qualification::context();
    let size = egui::vec2(1280., 720.);
    let before = editor.document().unwrap().digest();
    click(&ctx, &mut editor, size, "Environment");

    let compact = draw(&ctx, &mut editor, size);
    let card = ui::panels::object_rect(&ctx).unwrap();
    let footer = compact["Done"].0;
    assert!((8. ..=12.).contains(&(f64::from(card.bottom()) - footer.y1)));
    assert!(compact["Lighting"].0.y1 < footer.y0);

    click(&ctx, &mut editor, size, "Lighting");
    let expanded = draw(&ctx, &mut editor, size);
    let taller = ui::panels::object_rect(&ctx).unwrap();
    assert!(taller.height() > card.height());
    assert!(editor.canvas.contains_rect(taller));
    assert!(expanded["Done"].0.y1 < f64::from(taller.bottom()));
    let globe = expanded["Sun direction preview"].0;
    let azimuth = expanded["Azimuth"].0;
    assert!(azimuth.x0 > globe.x1 && azimuth.y1 < globe.y1);

    click(&ctx, &mut editor, size, "Lighting");
    draw(&ctx, &mut editor, size);
    assert_eq!(ui::panels::object_rect(&ctx).unwrap(), card);
    assert_eq!(editor.document().unwrap().digest(), before);
}

#[test]
fn entity_navigation_preserves_scene_drafts_and_closes_the_clean_inspector() {
    let (directory, initial) = fixture();
    let scene = initial.active.clone().unwrap();
    drop(initial);
    let uid = phoxal::model::identity::DefinitionUid::from_bytes([230; 16]).unwrap();
    std::fs::write(
        directory.path().join("project.xml"),
        format!(r#"<project schema="1" uid="{uid}" name="Scene workflow" entry="scene.xml"><definition path="scene.xml"/><definition path="system.xml"/></project>"#),
    ).unwrap();
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(&scene).unwrap());
    let ctx = context();
    let size = egui::vec2(1280., 800.);
    let before = editor.document().unwrap().digest();
    click(&ctx, &mut editor, size, "Show Project");
    click(&ctx, &mut editor, size, "Environment");
    assert!(draw(&ctx, &mut editor, size).contains_key("Gravity Z"));
    let system = "Robot, Project System definition";
    let deadline = Instant::now() + Duration::from_secs(5);
    while !draw(&ctx, &mut editor, size).contains_key(system) {
        assert!(Instant::now() < deadline, "Project System did not load");
        std::thread::sleep(Duration::from_millis(5));
    }
    toggle(&ctx, &mut editor, size, "Built-in ground");
    let nodes = draw(&ctx, &mut editor, size);
    assert!(nodes[system].1 && nodes["Design"].1);
    assert!(activity::test_active(&editor));
    assert!(crate::scene_ui::has_spatial_draft(&editor));
    click(&ctx, &mut editor, size, "Cancel");
    click(&ctx, &mut editor, size, "Environment");
    click(&ctx, &mut editor, size, "Open Robot in a new tab");
    click(&ctx, &mut editor, size, "Devices");
    let nodes = draw(&ctx, &mut editor, size);
    assert!(!nodes.contains_key("Gravity Z"));
    assert!(!crate::scene_ui::environment_open(&editor));
    click(&ctx, &mut editor, size, "Back in navigation");
    click(&ctx, &mut editor, size, "Back in navigation");
    let nodes = draw(&ctx, &mut editor, size);
    assert!(nodes.contains_key("Environment") && nodes.contains_key("Hide Browser"));
    assert_eq!(editor.document().unwrap().digest(), before);
}

#[cfg(unix)]
#[test]
fn console_spans_the_window_in_simulation_and_hardware() {
    let (_directory, mut editor) = fixture();
    let ctx = context();
    let size = egui::vec2(1280., 800.);
    let assert_console = |editor: &mut Editor| {
        assert!(draw(&ctx, editor, size).contains_key("Close Console"));
        let console = egui::containers::panel::PanelState::load(&ctx, egui::Id::new("app-console"))
            .unwrap()
            .outer_rect;
        assert_eq!(console.x_range(), ctx.viewport_rect().x_range());
    };
    click(&ctx, &mut editor, size, "Console");
    assert_console(&mut editor);
    click(&ctx, &mut editor, size, "Console");
    assert!(!draw(&ctx, &mut editor, size).contains_key("Hardware"));
    assert!(!editor.console);
    let project = crate::scenario::qualification::fixture();
    let mut editor = Editor::testing(
        crate::documents::DocumentSession::open(project.path().join("system.xml")).unwrap(),
    );
    crate::workbench::activity::show_test(&mut editor);
    click(&ctx, &mut editor, size, "Console");
    click(&ctx, &mut editor, size, "Hardware Test");
    assert_console(&mut editor);
}

#[test]
fn scene_names_follow_selection_and_the_view_menu_during_playback() {
    let (_directory, mut editor) = fixture();
    let source = editor.active.clone().unwrap();
    let digest = editor.document().unwrap().digest();
    editor
        .run
        .prepare(source, crate::powered::HostMode::LinuxVm);
    wait(&mut editor, |e| e.run.state.mode == Mode::Running);
    editor.run.action(PlaybackAction::Pause).unwrap();
    wait(&mut editor, |e| e.run.state.mode == Mode::Paused);
    let tick = editor.run.state.observation.as_ref().unwrap().tick;
    let ctx = context();
    let size = egui::vec2(1280., 800.);
    let robot = "Select Robot in the viewport";
    let charger = "Select Charger in the viewport";
    let labels = draw(&ctx, &mut editor, size);
    let browser = crate::ui_qualification::structure_rect(&ctx);
    assert!(browser.right() <= editor.canvas.left() + 1.);
    assert!(labels.contains_key("Hide Browser"));
    assert!(
        labels.contains_key(
            "Scene · A deliberately long Scene name for the compact shared workspace header"
        ),
        "the document tab keeps the Scene identity during playback"
    );
    assert!(!labels.contains_key(robot));
    assert!(!labels.contains_key(charger));
    editor.select(ObjectId::new("robot").unwrap());
    crate::run_ui::select_root(&mut editor);
    let labels = draw(&ctx, &mut editor, size);
    assert!(labels.contains_key(robot));
    assert!(!labels.contains_key(charger));
    for viewport in [egui::vec2(1440., 900.), egui::vec2(1024., 640.)] {
        draw(&ctx, &mut editor, viewport);
        let bounds = |id| {
            egui::AreaState::load(&ctx, egui::Id::new(id))
                .unwrap()
                .rect()
        };
        let browser = crate::ui_qualification::structure_rect(&ctx);
        let quick_view = bounds("run-quick-view");
        assert!(editor.canvas.contains_rect(quick_view));
        assert!(quick_view.left() > browser.right());
    }
    click(&ctx, &mut editor, size, "View");
    click(&ctx, &mut editor, size, "Show All Names");
    assert!(editor.view.all_scene_names);
    let labels = draw(&ctx, &mut editor, size);
    assert!(labels.contains_key(robot) && labels.contains_key(charger));
    click(&ctx, &mut editor, size, "Show All Names");
    assert!(!editor.view.all_scene_names);
    assert!(!draw(&ctx, &mut editor, size).contains_key(charger));
    assert_eq!(editor.run.state.observation.as_ref().unwrap().tick, tick);
    assert_eq!(editor.document().unwrap().digest(), digest);
}

#[test]
fn opening_run_data_preserves_the_camera_and_capture() {
    let (_directory, mut editor) = fixture();
    let ctx = context();
    let size = egui::vec2(1280., 800.);
    click(&ctx, &mut editor, size, "Play");
    wait(&mut editor, |e| e.run.state.mode == Mode::Running);
    click(&ctx, &mut editor, size, "Pause");
    wait(&mut editor, |e| e.run.state.mode == Mode::Paused);
    crate::viewport::fit_all(&mut editor);
    let before = editor.frame_request;
    let camera = editor.view.clone();
    let tick = editor.run.state.observation.as_ref().unwrap().tick;
    click(&ctx, &mut editor, size, "Run options");
    click(&ctx, &mut editor, size, "View run data");
    let nodes = draw(&ctx, &mut editor, size);
    assert!(nodes.contains_key("Close analysis") && nodes.contains_key("Hide Browser"));
    assert!(nodes.contains_key("Frame all") && !nodes.contains_key("Frame selection"));
    assert_eq!(editor.frame_request, before);
    assert!(editor.view == camera);
    editor.select(ObjectId::new("robot").unwrap());
    crate::run_ui::select_root(&mut editor);
    assert!(draw(&ctx, &mut editor, size).contains_key("Frame selection"));

    let compact = egui::vec2(948., 640.);
    let nodes = draw(&ctx, &mut editor, compact);
    assert!(nodes.contains_key("Hide Browser") && nodes.contains_key("Close analysis"));
    assert!(editor.canvas.width() >= 360.);
    click(&ctx, &mut editor, compact, "Close analysis");
    let nodes = draw(&ctx, &mut editor, compact);
    assert!(nodes.contains_key("Hide Browser") && !nodes.contains_key("Close analysis"));
    assert_eq!(editor.run.state.mode, Mode::Paused);
    assert_eq!(editor.run.state.observation.as_ref().unwrap().tick, tick);
}

#[test]
fn scenario_header_distinguishes_scene_and_subject_from_the_project() {
    let path = crate::documents::library_directory()
        .unwrap()
        .join("systems/robots/robot-v1/depth_stop.scenario.xml");
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
    let ctx = context();
    let size = egui::vec2(1024., 640.);
    for _ in 0..3 {
        crate::ui_qualification::frame_size(&ctx, &mut editor, Vec::new(), size);
    }
    let labels = crate::ui_qualification::frame_size(&ctx, &mut editor, Vec::new(), size);
    let scenario = "Scenario · Robot V1 · Depth-guided stop";
    let scene = "Scene · Robot V1 obstacle-stop trial";
    let subject = "System under test · Phoxal Robot V1";
    for label in [scenario, scene, subject, "Read-only definition"] {
        assert!(labels.contains_key(label), "{label} is missing: {labels:?}");
    }
    assert!(labels[scenario].y < labels[scene].y);
    assert!(labels[scene].x < labels[subject].x);
    assert_eq!(labels[scene].y, labels[subject].y);
}

#[test]
fn scene_box_keyboard_confirmation_and_cancellation_share_one_transaction() {
    let (directory, mut editor) = fixture();
    let ctx = context();
    let size = egui::vec2(1024., 720.);
    let before = editor.document().unwrap().digest();
    let key = |key| {
        [true, false]
            .map(|pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .into()
    };
    draw(&ctx, &mut editor, size);
    click(&ctx, &mut editor, size, "Add to Scene");
    click(&ctx, &mut editor, size, "Box");
    assert!(editor.construction.placing.is_some());
    frame(&ctx, &mut editor, size, key(egui::Key::Escape));
    assert!(editor.construction.placing.is_none());
    assert_eq!(editor.document().unwrap().digest(), before);
    assert!(
        !directory.path().join("components").exists(),
        "Cancel does not create a package"
    );

    click(&ctx, &mut editor, size, "Add to Scene");
    click(&ctx, &mut editor, size, "Box");
    frame(&ctx, &mut editor, size, key(egui::Key::Enter));
    assert!(editor.construction.placing.is_none());
    assert_eq!(editor.document().unwrap().definition().children().len(), 3);
    let resolved = editor.resolved.as_ref().unwrap();
    resolved.require_valid().unwrap();
    let cube = resolved
        .definitions
        .values()
        .find(|entry| entry.document.header().name == "Cube")
        .expect("Box placement must resolve a physical definition");
    assert_eq!(cube.document.kind(), Kind::Component);
    assert!(editor.session.as_mut().unwrap().undo().unwrap());
    assert_eq!(editor.document().unwrap().digest(), before);
}

#[test]
fn empty_scene_intro_uses_the_existing_placement_flow() {
    let directory = tempfile::tempdir().unwrap();
    let mut session = crate::documents::DocumentSession::create(
        directory.path(),
        Kind::Scene,
        phoxal::model::identity::DefinitionUid::from_bytes([234; 16]).unwrap(),
        "Empty Scene",
    )
    .unwrap();
    session.save().unwrap();
    let mut editor = Editor::testing(session);
    let before = editor.document().unwrap().digest();
    let ctx = context();
    let size = egui::vec2(1280., 800.);
    let key = |key| {
        [true, false]
            .map(|pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .into()
    };
    assert!(draw(&ctx, &mut editor, size).contains_key("Add a participant"));
    click(&ctx, &mut editor, size, "Add a participant");
    let menu = draw(&ctx, &mut editor, size);
    for label in ["From Library…", "Create Component…", "From File…", "Box"] {
        assert!(!menu[label].1, "{label} should be available");
    }
    click(&ctx, &mut editor, size, "Box");
    assert!(editor.construction.placing.is_some());
    assert!(!draw(&ctx, &mut editor, size).contains_key("Add a participant"));
    frame(&ctx, &mut editor, size, key(egui::Key::Escape));
    assert!(draw(&ctx, &mut editor, size).contains_key("Add a participant"));
    assert_eq!(editor.document().unwrap().digest(), before);
    assert!(!directory.path().join("components").exists());

    click(&ctx, &mut editor, size, "Add a participant");
    click(&ctx, &mut editor, size, "Box");
    frame(&ctx, &mut editor, size, key(egui::Key::Enter));
    assert_eq!(editor.document().unwrap().definition().children().len(), 1);
    assert!(!draw(&ctx, &mut editor, size).contains_key("Add a participant"));
    editor.native_actions.push(UiAction::Undo);
    assert!(draw(&ctx, &mut editor, size).contains_key("Add a participant"));
    assert_eq!(editor.document().unwrap().digest(), before);
    click(&ctx, &mut editor, size, "Dismiss getting started");
    assert!(!draw(&ctx, &mut editor, size).contains_key("Add a participant"));
    click(&ctx, &mut editor, size, "Add to Scene");
    assert!(draw(&ctx, &mut editor, size).contains_key("Box"));
}

#[test]
fn catalog_occurrences_show_placement_without_exposing_edits() {
    let entry = crate::documents::library_directory()
        .unwrap()
        .join("scenes/packaging-line/scene.xml");
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(entry).unwrap());
    let id = ObjectId::new("cell").unwrap();
    editor.preferences.length_unit = "mm".into();
    editor.select(id.clone());
    let ctx = context();
    let labels =
        crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], egui::vec2(1050., 730.));
    assert!(labels.contains_key("Read-only placement"));
    assert!(labels.contains_key("Initial position (mm)"));
    let [x, y, z] = ["X 0", "Y 0", "Z 700"].map(|label| labels[label]);
    assert!(x.x < y.x && y.x < z.x && (x.y - z.y).abs() < 1.);
    assert!(!labels.contains_key("Edit placement…"));
    assert!(!labels.contains_key("Place on Ground"));
    crate::scene_ui::open_placement(&mut editor, &id);
    assert!(!crate::scene_ui::spatial_task_open(&editor));
}
fn frame(
    ctx: &egui::Context,
    editor: &mut Editor,
    size: egui::Vec2,
    events: Vec<egui::Event>,
) -> BTreeMap<String, (egui::accesskit::Rect, bool)> {
    let output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            focused: true,
            events,
            ..Default::default()
        },
        |ui| crate::workbench::show(ui.ctx(), editor, &mut bevy_egui::EguiClipboard::default()),
    );
    let nodes = &output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes;
    ctx.data_mut(|data| {
        let ids = nodes
            .iter()
            .filter_map(|(id, node)| Some((node.label()?.to_owned(), *id)))
            .collect::<BTreeMap<_, _>>();
        data.insert_temp(egui::Id::new("scene-test-node-ids"), ids);
    });
    let nodes = output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .filter_map(|(_, node)| {
            Some((
                node.label()?.to_owned(),
                (node.bounds()?, node.is_disabled()),
            ))
        })
        .collect();
    output.drop_without_applying_deltas();
    nodes
}

fn toggle(ctx: &egui::Context, editor: &mut Editor, size: egui::Vec2, label: &str) {
    draw(ctx, editor, size);
    let ids = ctx
        .data(|data| {
            data.get_temp::<BTreeMap<String, egui::accesskit::NodeId>>(egui::Id::new(
                "scene-test-node-ids",
            ))
        })
        .unwrap();
    frame(
        ctx,
        editor,
        size,
        vec![egui::Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                action: egui::accesskit::Action::Click,
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node: ids[label],
                data: None,
            },
        )],
    );
    assert!(
        crate::scene_ui::has_draft(editor),
        "{label} should create an unapplied edit"
    );
}
fn draw(
    ctx: &egui::Context,
    editor: &mut Editor,
    size: egui::Vec2,
) -> BTreeMap<String, (egui::accesskit::Rect, bool)> {
    frame(ctx, editor, size, vec![]);
    frame(ctx, editor, size, vec![])
}
fn click(ctx: &egui::Context, editor: &mut Editor, size: egui::Vec2, label: &str) {
    let nodes = draw(ctx, editor, size);
    let (rect, disabled) = nodes
        .get(label)
        .unwrap_or_else(|| panic!("missing {label}: {:?}", nodes.keys()));
    assert!(!disabled, "{label} is unavailable");
    let point = egui::pos2(
        ((rect.x0 + rect.x1) / 2.) as f32,
        ((rect.y0 + rect.y1) / 2.) as f32,
    );
    for pressed in [true, false] {
        frame(
            ctx,
            editor,
            size,
            vec![
                egui::Event::PointerMoved(point),
                egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
}

#[test]
fn scene_add_refuses_unapplied_source_changes_before_writing_a_component_package() {
    fn files(path: &std::path::Path) -> BTreeMap<std::path::PathBuf, String> {
        use sha2::Digest;
        let mut result = BTreeMap::new();
        for entry in std::fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                result.extend(files(&path));
            } else {
                result.insert(
                    path.clone(),
                    format!("{:x}", sha2::Sha256::digest(std::fs::read(path).unwrap())),
                );
            }
        }
        result
    }
    for placement in [true, false] {
        let (directory, mut editor) = fixture();
        let ctx = context();
        let size = egui::vec2(1280., 720.);
        if placement {
            crate::scene_ui::open_placement(&mut editor, &ObjectId::new("charger").unwrap());
            assert!(!crate::scene_ui::has_draft(&editor));
            toggle(&ctx, &mut editor, size, "Fixed to Environment");
        } else {
            crate::scene_ui::open_environment(&mut editor);
            assert!(!crate::scene_ui::has_draft(&editor));
            toggle(&ctx, &mut editor, size, "Built-in ground");
        }
        let before = files(directory.path());
        assert!(crate::scene_ui::cube(&mut editor).is_err());
        assert_eq!(
            files(directory.path()),
            before,
            "rejected Add must not create orphan packages"
        );
        assert!(
            crate::scene_ui::has_draft(&editor),
            "the source task is retained"
        );
        assert!(crate::scene_ui::cancel(&mut editor));
    }
}

#[test]
fn a_clean_placement_form_can_close_when_entering_the_authored_definition() {
    let (_directory, mut editor) = fixture();
    let ctx = context();
    let size = egui::vec2(1280., 720.);
    let object = ObjectId::new("robot").unwrap();
    crate::scene_ui::open_placement(&mut editor, &object);
    assert!(draw(&ctx, &mut editor, size).contains_key("Done"));
    assert!(crate::scene_ui::draft_status(&editor).is_none());
    editor.select(object);
    open_selected(&mut editor);
    assert_eq!(editor.document().unwrap().kind(), Kind::System);
    assert!(!draw(&ctx, &mut editor, size).contains_key("Robot · Initial placement"));
}

#[test]
fn viewport_view_options_are_inert_during_a_retained_paused_run() {
    let (_directory, mut editor) = fixture();
    let source = editor.document().unwrap().digest();
    editor.run.prepare(
        editor.session.as_ref().unwrap().entry.clone(),
        crate::powered::HostMode::LinuxVm,
    );
    wait(&mut editor, |e| e.run.state.mode == Mode::Running);
    editor.run.action(PlaybackAction::Pause).unwrap();
    wait(&mut editor, |e| e.run.state.mode == Mode::Paused);
    let observation = editor.run.state.observation.clone().unwrap();
    let prepared = editor.run.state.prepared.clone().unwrap();
    let ctx = context();
    let size = egui::vec2(1280., 932.);
    let captured_ground = crate::viewport::captured_ground(&editor);
    assert_eq!(captured_ground, Some(false));
    assert!(editor.view.grid_visible(captured_ground));
    assert!(!editor.view.axes_visible(captured_ground));
    click(&ctx, &mut editor, size, "View");
    let nodes = draw(&ctx, &mut editor, size);
    assert!(nodes.contains_key("Contact points"));
    assert!(!nodes.contains_key("Transform objects"));
    for label in [
        "Grid",
        "World axes",
        "Joint markers",
        "Capability markers",
        "Collision shapes",
        "Contact points",
        "Centers of mass",
    ] {
        click(&ctx, &mut editor, size, label);
        assert!(egui::Popup::is_any_open(&ctx));
    }
    assert!(!editor.view.grid_visible(captured_ground));
    assert!(editor.view.axes_visible(captured_ground));
    assert!(editor.view.grid_visible(None));
    assert!(editor.view.axes_visible(None));
    assert!(editor.view.joint_markers);
    assert!(editor.view.capability_frames);
    assert!(editor.view.collisions);
    assert!(editor.view.contact_marks);
    assert!(editor.view.mass_centers);
    click(&ctx, &mut editor, size, "Orthographic");
    assert!(editor.view.orthographic);
    assert_eq!(editor.document().unwrap().digest(), source);
    assert!(!editor.dirty());
    assert_eq!(editor.run.state.mode, Mode::Paused);
    assert!(std::sync::Arc::ptr_eq(
        &observation,
        editor.run.state.observation.as_ref().unwrap()
    ));
    assert!(std::sync::Arc::ptr_eq(
        &prepared,
        editor.run.state.prepared.as_ref().unwrap()
    ));
    editor.run.stop().unwrap();
    wait(&mut editor, |e| e.run.state.mode == Mode::Stopped);
}

#[test]
fn empty_scene_context_does_not_offer_actions_for_a_previously_selected_occurrence() {
    let (_directory, mut editor) = fixture();
    let ctx = context();
    let size = egui::vec2(1280., 720.);
    editor.select(ObjectId::new("robot").unwrap());
    draw(&ctx, &mut editor, size);
    let area = crate::workbench::design_overlay::frame_rect(&editor);
    let point = area.left_top() + egui::vec2(20., 200.);
    assert!(crate::viewport::pick(&editor, point).is_none());
    let browser = crate::ui_qualification::structure_rect(&ctx);
    let right_click = |editor: &mut Editor, point| {
        for pressed in [true, false] {
            frame(
                &ctx,
                editor,
                size,
                vec![
                    egui::Event::PointerMoved(point),
                    egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Secondary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
    };
    right_click(&mut editor, browser.left_top() + egui::vec2(18., 16.));
    assert!(!draw(&ctx, &mut editor, size).contains_key("Frame all"));
    right_click(&mut editor, point);
    let nodes = draw(&ctx, &mut editor, size);
    assert!(nodes.contains_key("Frame all"));
    for unrelated in [
        "Remove",
        "Edit initial placement…",
        "Open Component",
        "Open System",
    ] {
        assert!(
            !nodes.contains_key(unrelated),
            "empty-space context must not target the old selection"
        );
    }
}

#[test]
fn escape_closes_the_scene_add_menu_before_cancelling_the_underlying_task() {
    let (_directory, mut editor) = fixture();
    let ctx = context();
    let size = egui::vec2(1280., 720.);
    let source = editor.document().unwrap().digest();
    crate::scene_ui::open_placement(&mut editor, &ObjectId::new("charger").unwrap());
    click(&ctx, &mut editor, size, "Add to Participants");
    let nodes = draw(&ctx, &mut editor, size);
    assert!(!nodes["Box"].1);
    let escape = || egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&ctx, &mut editor, size, vec![escape()]);
    assert!(
        draw(&ctx, &mut editor, size).contains_key("Charger · Initial placement"),
        "closing a menu must not cancel the source task underneath it"
    );
    assert!(!draw(&ctx, &mut editor, size).contains_key("Box"));
    frame(&ctx, &mut editor, size, vec![escape()]);
    assert!(
        !draw(&ctx, &mut editor, size).contains_key("Charger · Initial placement"),
        "a deliberate subsequent Escape may cancel the task"
    );
    assert_eq!(editor.document().unwrap().digest(), source);
}

#[test]
fn captured_encoder_inspection_shows_the_sample_instead_of_joint_truth() {
    let (directory, seed) = fixture();
    drop(seed);
    let path = directory.path().join("part.xml");
    let uid = phoxal::model::identity::DefinitionUid::from_bytes([231; 16]).unwrap();
    let unpowered_uid = phoxal::model::identity::DefinitionUid::from_bytes([235; 16]).unwrap();
    let unpowered = std::fs::read_to_string(&path)
        .unwrap()
        .replace(uid.as_str(), unpowered_uid.as_str());
    std::fs::write(directory.path().join("unpowered.xml"), unpowered).unwrap();
    // Only the left branch needs a powered encoder. Preserve the other bodies without adding
    // another Battery to the same System.
    for entry in ["system.xml", "scene.xml"] {
        let path = directory.path().join(entry);
        let source = std::fs::read_to_string(&path).unwrap().replace(
            r#"path="part.xml" position"#,
            r#"path="unpowered.xml" position"#,
        );
        std::fs::write(path, source).unwrap();
    }
    std::fs::write(path,format!(r#"<component schema="1" uid="{uid}" name="Physical part">
<solid id="body" geometry="box" size="0.2 0.2 0.1"/><solid id="shaft" geometry="box" size="0.02 0.02 0.02" position="0 0 0.1"/>
<joint id="axle" label="Axle" kind="rotational" a="body" b="shaft" frame_a="0 0 0.1" axis="0 0 1" initial="0.123456"><encoder period_ns="10000000" freshness_ns="30000000" resolution="0.01" power_w="1"/></joint>
<primary body="body"/><battery id="cell" body="body" capacity_j="1000" initial_j="1000" max_w="10" voltage="12"/>
</component>"#)).unwrap();
    let mut editor = Editor::testing(
        crate::documents::DocumentSession::open(directory.path().join("scene.xml")).unwrap(),
    );
    let ctx = context();
    editor.run.prepare(
        editor.session.as_ref().unwrap().entry.clone(),
        crate::powered::HostMode::LinuxVm,
    );
    wait(&mut editor, |e| e.run.state.mode == Mode::Running);
    editor.run.action(PlaybackAction::Pause).unwrap();
    wait(&mut editor, |e| e.run.state.mode == Mode::Paused);
    let joint = editor
        .run
        .state
        .prepared
        .as_ref()
        .unwrap()
        .graph
        .constraints
        .iter()
        .find(|constraint| constraint.joint.is_some())
        .unwrap()
        .address
        .clone();
    let tick = editor.run.state.observation.as_ref().unwrap().tick;
    editor.run.action(PlaybackAction::Step).unwrap();
    wait(&mut editor, |e| {
        e.run.state.observation.as_ref().is_some_and(|observation| {
            observation.tick > tick && observation.powered.encoders.contains_key(&joint)
        })
    });
    let obs = editor.run.state.observation.clone().unwrap();
    let sample = &obs.powered.encoders[&joint];
    assert_eq!(sample.validity, phoxal::physical::Validity::Fresh);
    assert_ne!(
        sample.value.unwrap().position,
        obs.coordinates[&joint],
        "the qualified quantized sample differs from physics truth"
    );
    editor.run.inspector.open = true;
    fn labels(ctx: &egui::Context, editor: &mut Editor) -> Vec<String> {
        let output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1024., 720.),
                )),
                ..Default::default()
            },
            |ui| crate::workbench::show(ui.ctx(), editor, &mut bevy_egui::EguiClipboard::default()),
        );
        let result = output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .flat_map(|(_, node)| {
                [node.label(), node.value()]
                    .into_iter()
                    .flatten()
                    .map(str::to_owned)
            })
            .collect();
        output.drop_without_applying_deltas();
        result
    }
    editor.run.inspector.selection = Some(crate::run_ui::Selection::Encoder(joint.clone()));
    labels(&ctx, &mut editor);
    let encoder = labels(&ctx, &mut editor);
    assert!(
        encoder.iter().any(|label| label == "Measured position"),
        "{encoder:?}"
    );
    assert!(encoder.iter().any(|label| label == "Measured velocity"));
    assert!(encoder.iter().any(|label| label == "°/s"));
    assert!(encoder.iter().any(|label| label == "Fresh"));
    assert!(!encoder.iter().any(|label| label == "Joint position"));
    assert!(!encoder.iter().any(|label| label == "Joint speed"));
    assert!(encoder.iter().any(|label| label == "Driver logs"));
    assert!(
        !encoder
            .iter()
            .any(|label| label.starts_with("Showing ") && label.ends_with("Driver logs"))
    );
    assert!(
        editor.canvas.width() >= 400.,
        "narrow deliberate inspection retains 400 points beside the permanent hierarchy"
    );
    editor.run.inspector.selection = Some(crate::run_ui::Selection::Joint(joint));
    labels(&ctx, &mut editor);
    let physics = labels(&ctx, &mut editor);
    assert!(physics.iter().any(|label| label == "Joint position"));
    assert!(
        physics.iter().any(|label| label == "Joint speed"),
        "Joint inspection must show its instantaneous physical velocity: {physics:?}"
    );
    assert!(physics.iter().any(|label| label == "°/s"));
    assert!(!physics.iter().any(|label| label == "Measured position"));
    assert!(
        std::sync::Arc::ptr_eq(&obs, editor.run.state.observation.as_ref().unwrap()),
        "read-only navigation does not step or replace the captured observation"
    );
    editor.run.stop().unwrap();
    wait(&mut editor, |e| e.run.state.mode == Mode::Stopped);
}

#[test]
fn scene_chrome_and_transport_slots_remain_compact_across_lifecycle_states_and_widths() {
    let (_directory, mut editor) = fixture();
    editor.run.prepare(
        editor.session.as_ref().unwrap().entry.clone(),
        crate::powered::HostMode::LinuxVm,
    );
    wait(&mut editor, |e| e.run.state.mode == Mode::Running);
    editor.run.action(PlaybackAction::Pause).unwrap();
    wait(&mut editor, |e| e.run.state.mode == Mode::Paused);
    let retained = editor.run.state.clone();
    for size in [
        egui::vec2(1440., 900.),
        egui::vec2(1280., 800.),
        egui::vec2(1024., 640.),
    ] {
        let mut original = None;
        for (mode, enabled) in [
            (Mode::Stopped, [true, false, false, false, true]),
            (Mode::Running, [false, true, false, true, true]),
            (Mode::Paused, [true, false, true, true, true]),
            (Mode::Faulted, [false, false, false, true, true]),
        ] {
            editor.run.state = retained.clone();
            editor.run.state.mode = mode;
            let ctx = context();
            let nodes = draw(&ctx, &mut editor, size);
            let panel = |name| {
                egui::containers::panel::PanelState::load(&ctx, egui::Id::new(name))
                    .unwrap()
                    .outer_rect
            };
            let header = panel("document-tabs");
            assert!(
                (header.height() - 54.).abs() < 1.,
                "the single-line tab strip should stay 54 pt high at {size:?}: {header:?}"
            );
            assert!(!nodes.contains_key("Hardware"));
            let top = header.bottom();
            let board = mode != Mode::Stopped;
            assert_eq!(nodes.contains_key("Views"), board);
            let workbench_chrome = editor.canvas.top() - top - if board { 67. } else { 0. };
            assert!(
                (52. ..=56.).contains(&workbench_chrome),
                "one padded toolbar should sit above the viewport at {size:?}: {workbench_chrome}"
            );
            let transport = panel("scene-playback");
            assert!(
                egui::Rect::from_min_size(egui::Pos2::ZERO, size).contains_rect(transport),
                "the whole transport must fit in the window at {size:?}: {transport:?}"
            );
            let bottom = if editor.run.replay.bounds().is_some() {
                let timeline = panel("recording");
                assert!((timeline.bottom() - transport.top()).abs() < 1.);
                assert!(
                    timeline.height() <= 42.,
                    "timeline wraps at {size:?}: {timeline:?}"
                );
                timeline.top()
            } else {
                transport.top()
            };
            if board {
                assert!((editor.canvas.bottom() - bottom).abs() < 1.);
                assert!(nodes.contains_key("Layout"));
            } else {
                let tray = panel("scenario-results");
                assert!((tray.top() - editor.canvas.bottom()).abs() < 1.);
                assert!((tray.bottom() - bottom).abs() < 1.);
            }
            assert!((transport.left() - editor.canvas.left()).abs() < 1.);
            assert!(
                transport.right() + 1. >= editor.canvas.right() && editor.canvas.width() > 200.
            );
            let mut slots = Vec::new();
            for ((label, allowed), index) in [
                if mode == Mode::Paused {
                    "Resume"
                } else {
                    "Play"
                },
                "Pause",
                "Step",
                "Stop",
                "Run options",
            ]
            .into_iter()
            .zip(enabled)
            .zip(0..)
            {
                let (rect, disabled) = nodes
                    .get(label)
                    .unwrap_or_else(|| panic!("missing {label}: {:?}", nodes.keys()));
                assert_eq!(!disabled, allowed, "{label} in {mode:?}");
                assert!(
                    rect.y0 >= f64::from(transport.top())
                        && rect.y1 <= f64::from(transport.bottom()),
                    "{label} must fit vertically within the viewport transport at {size:?}: {rect:?}"
                );
                assert!(
                    rect.x0 >= f64::from(transport.left())
                        && rect.x1 <= f64::from(transport.right()),
                    "slot {index} must fit horizontally within the viewport transport at {size:?}: {rect:?}"
                );
                slots.push(*rect);
            }
            if let Some(expected) = &original {
                assert_eq!(
                    &slots, expected,
                    "buttons must not move between lifecycle states"
                );
            } else {
                original = Some(slots);
            }
            for old in [
                "Software & resources",
                "Create Internal Component",
                "Add Cube",
            ] {
                assert!(!nodes.contains_key(old), "obsolete global entry {old}");
            }
        }
    }
}

#[test]
fn recent_signals_survive_pause_and_stop_while_authored_setup_stays_editable() {
    let (_directory, mut editor) = fixture();
    let ctx = context();
    let size = egui::vec2(1280., 800.);
    let robot = ObjectId::new("robot").unwrap();
    editor.select(robot.clone());
    click(&ctx, &mut editor, size, "Play");
    wait(&mut editor, |e| {
        e.run.state.mode == Mode::Running
            && e.run
                .state
                .observation
                .as_ref()
                .is_some_and(|o| o.time_ns > 0)
    });
    crate::run_ui::open_inspection(&mut editor);
    click(&ctx, &mut editor, size, "Pause");
    wait(&mut editor, |e| e.run.state.mode == Mode::Paused);
    let paused_time = editor.run.state.observation.as_ref().unwrap().time_ns;
    let observation = editor.run.state.observation.as_ref().unwrap();
    let recent = observation.trace.as_ref().unwrap().recent.lock().unwrap();
    assert!(recent.frames.front().unwrap().time_ns < paused_time);
    assert_eq!(recent.frames.back().unwrap().time_ns, paused_time);
    drop(recent);
    let paused = draw(&ctx, &mut editor, size);
    assert!(paused.contains_key("Step"));
    let labels = crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], size);
    assert!(labels.contains_key("Simulation only"));
    assert_eq!(editor.run.state.mode, Mode::Paused);

    click(&ctx, &mut editor, size, "Stop");
    wait(&mut editor, |e| e.run.state.mode == Mode::Stopped);
    crate::run_ui::open_inspection(&mut editor);
    let stopped = crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], size);
    assert!(stopped.contains_key("Captured run · Read only"));
    assert!(!stopped.contains_key("Capture from previous setup"));
    editor
        .apply(&[Edit::RenameRoot("Edited setup".into())])
        .unwrap();
    let setup = editor.document().unwrap().digest();
    let stale = crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], size);
    assert!(stale.contains_key("Capture from previous setup"));
    assert!(!stale.contains_key("Captured run · Read only"));
    assert!(draw(&ctx, &mut editor, size).contains_key("Transform objects"));
    click(&ctx, &mut editor, size, "Transform");
    click(&ctx, &mut editor, size, "Edit Position & Rotation…");
    let draft = draw(&ctx, &mut editor, size);
    assert!(draft.contains_key("Done"));
    let form_labels = crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], size);
    assert!(form_labels.contains_key("Position & Rotation"));
    assert!(!form_labels.contains_key("Transform Robot"));
    assert!(draft["Play"].1);
    assert!(crate::workbench::spatial::has_draft(&editor));
    assert_eq!(editor.document().unwrap().digest(), setup);
    click(&ctx, &mut editor, size, "Done");
    assert!(!draw(&ctx, &mut editor, size)["Play"].1);
    assert!(draw(&ctx, &mut editor, size).contains_key("Transform objects"));
    assert!(crate::scene_ui::can_edit_placement(&editor));
}

#[test]
fn scene_design_round_trip_restarts_from_an_unsaved_component() {
    for in_project in [false, true] {
        let (directory, mut editor) = fixture();
        let scene = editor.active.clone().unwrap();
        if in_project {
            let uid = phoxal::model::identity::DefinitionUid::from_bytes([230; 16]).unwrap();
            std::fs::write(
                directory.path().join("project.xml"),
                format!(r#"<project schema="1" uid="{uid}" name="Scene workflow" entry="scene.xml"><definition path="scene.xml"/><definition path="system.xml"/></project>"#),
            ).unwrap();
            drop(editor);
            editor = Editor::testing(crate::documents::DocumentSession::open(&scene).unwrap());
        }
        editor.resolved.as_ref().unwrap().require_valid().unwrap();
        let original = std::fs::read(&scene).unwrap();
        let ctx = context();
        let size = egui::vec2(1024., 640.);

        click(&ctx, &mut editor, size, "Play");
        wait(&mut editor, |e| e.run.state.mode == Mode::Running);
        editor.view.yaw = 0.63;
        let captured = editor.run.state.prepared.clone().unwrap();
        click(&ctx, &mut editor, size, "Design");
        wait(&mut editor, |e| e.run.state.mode == Mode::Paused);
        let design = draw(&ctx, &mut editor, size);
        assert!(design.contains_key("Hide Browser"), "{design:?}");
        assert!(design.contains_key("Preview Scene"));
        assert!(!design.contains_key("Play"));
        assert!(!crate::viewport::runtime(&editor));

        editor.view.yaw = 0.94;
        click(&ctx, &mut editor, size, "Add");
        click(&ctx, &mut editor, size, "Create Component…");
        let source = editor.active.clone().unwrap();
        assert_ne!(source, scene);
        assert!(crate::viewport::modeling_context::visible(&editor));
        let body = crate::construction::new_solid(crate::source::Geometry::Box([0.04; 3]));
        editor
            .apply(&[
                Edit::AddSolid(body.clone()),
                Edit::SetPrimary(crate::source::Primary::Body(body.id)),
            ])
            .unwrap();
        click(&ctx, &mut editor, size, "Finish Component");
        assert_eq!(editor.active.as_ref(), Some(&scene));
        assert!(editor.source_dirty());
        assert!(!source.exists());
        let modified = editor.document().unwrap().digest();
        click(&ctx, &mut editor, size, "Preview Scene");
        assert!((editor.view.yaw - 0.63).abs() < 1e-6);
        assert!(std::sync::Arc::ptr_eq(
            &captured,
            editor.run.state.prepared.as_ref().unwrap()
        ));
        assert!(!captured.root.definitions.contains_key(&source));

        click(&ctx, &mut editor, size, "Restart with changes");
        wait(&mut editor, |e| {
            e.run.state.prepared.as_ref().is_some_and(|run| {
                run.root.root().digest() == modified && run.root.definitions.contains_key(&source)
            })
        });
        assert_eq!(editor.run.state.mode, Mode::Paused);
        assert!(editor.source_dirty());
        assert!(!source.exists());
        assert_eq!(std::fs::read(&scene).unwrap(), original);
        click(&ctx, &mut editor, size, "Design");
        assert!((editor.view.yaw - 0.94).abs() < 1e-6);
        assert!(editor.session.as_ref().unwrap().has_undo());
    }
}

#[test]
fn scene_assembly_is_a_design_action_and_recovers_an_unsaved_project_participant() {
    use phoxal::model::identity::{DefinitionUid, InstanceId};

    let (directory, seed) = fixture();
    let scene = seed.active.clone().unwrap();
    drop(seed);
    let uid = |byte| DefinitionUid::from_bytes([byte; 16]).unwrap();
    let manifest = directory.path().join("project.xml");
    std::fs::write(
        &manifest,
        format!(r#"<project schema="1" uid="{}" name="Bench" entry="scene.xml"><definition path="scene.xml"/><definition path="system.xml"/></project>"#, uid(230)),
    ).unwrap();
    let mut session = crate::documents::DocumentSession::open(&scene).unwrap();
    let (mut draft, staged) = session
        .begin_component_draft(
            &scene,
            "Adapter",
            uid(234),
            InstanceId::new("adapter").unwrap(),
        )
        .unwrap();
    let body = crate::construction::new_solid(crate::source::Geometry::Box([0.04; 3]));
    draft
        .apply(
            &staged.path,
            &[
                Edit::AddSolid(body.clone()),
                Edit::SetPrimary(crate::source::Primary::Body(body.id)),
            ],
        )
        .unwrap();
    session
        .finish_component_draft(&staged, &draft, None)
        .unwrap();
    let mut editor = Editor::testing(session);
    let ctx = context();
    let size = egui::vec2(1024., 640.);
    editor.select(ObjectId::new("robot").unwrap());
    assert!(!draw(&ctx, &mut editor, size).contains_key("Create Assembly"));

    click(&ctx, &mut editor, size, "Design");
    editor.select(ObjectId::new("robot").unwrap());
    assert!(draw(&ctx, &mut editor, size)["Create Assembly"].1);
    editor.select(ObjectId::new("charger").unwrap());
    crate::construction::select(&mut editor, ObjectId::new("adapter").unwrap(), true);
    assert!(!draw(&ctx, &mut editor, size)["Create Assembly"].1);
    click(&ctx, &mut editor, size, "Create Assembly");
    let group = editor.active.clone().unwrap();
    let tools = draw(&ctx, &mut editor, size);
    assert!(tools.contains_key("Design"));
    assert!(tools.contains_key("Placement"));
    assert!(tools.contains_key("Connections"));
    assert!(group.ends_with("components/assembly-1/component.xml"));
    assert_eq!(editor.document().unwrap().definition().children().len(), 2);

    let session = editor.session.as_ref().unwrap();
    crate::state::Recovery::persist(session).unwrap();
    let saved = crate::documents::DocumentSession::open(&scene).unwrap();
    let mut restored = crate::state::Recovery::load(saved.recovery_key())
        .unwrap()
        .unwrap()
        .restore(&saved)
        .unwrap();
    let root = restored.resolve().unwrap();
    root.require_valid().unwrap();
    assert!(root.definitions.contains_key(&group));
    assert!(root.occurrences.iter().any(|occurrence| {
        occurrence.source == staged.path
            && occurrence
                .path
                .instances
                .iter()
                .map(InstanceId::as_str)
                .eq(["assembly-1", "adapter"])
    }));
    assert!(!group.exists() && !staged.path.exists());
    click(&ctx, &mut editor, size, "Return to simulation");
    assert_eq!(editor.active.as_ref(), Some(&scene));
}

#[test]
fn captured_nested_component_opens_in_design_and_returns_to_the_same_run() {
    use phoxal::model::identity::InstanceId;

    let (_directory, mut editor) = fixture();
    let scene = editor.active.clone().unwrap();
    let digest = editor.document().unwrap().digest();
    let ctx = context();
    let size = egui::vec2(1280., 800.);
    click(&ctx, &mut editor, size, "Play");
    wait(&mut editor, |e| e.run.state.mode == Mode::Running);

    let id = |value| InstanceId::new(value).unwrap();
    let scope = vec![id("robot"), id("left")];
    let captured = editor.run.state.prepared.clone().unwrap();
    editor.view.yaw = 0.62;
    editor.run.inspector.selection = Some(crate::run_ui::Selection::Occurrence(scope.clone()));
    crate::run_ui::open_inspection(&mut editor);
    click(&ctx, &mut editor, size, "Open in Design");
    wait(&mut editor, |e| e.run.state.mode == Mode::Paused);
    assert_eq!(editor.occurrence, scope);
    assert_eq!(editor.document().unwrap().kind(), Kind::Component);

    click(&ctx, &mut editor, size, "Return to simulation");
    assert_eq!(editor.active.as_ref(), Some(&scene));
    assert_eq!(editor.document().unwrap().digest(), digest);
    assert_eq!(editor.view.yaw, 0.62);
    assert!(std::sync::Arc::ptr_eq(
        &captured,
        editor.run.state.prepared.as_ref().unwrap()
    ));

    let body = ObjectId::new("body").unwrap();
    editor.run.inspector.selection =
        Some(crate::run_ui::Selection::Solid(crate::assembly::Address {
            scope,
            object: body.clone(),
        }));
    click(&ctx, &mut editor, size, "Open in Design");
    assert_eq!(editor.selected(), Some(&body));
    assert!(editor.back() && editor.back());
    editor
        .apply(&[Edit::Remove(ObjectId::new("robot").unwrap())])
        .unwrap();
    click(&ctx, &mut editor, size, "Preview Scene");
    assert!(draw(&ctx, &mut editor, size)["Open in Design"].1);
    assert!(std::sync::Arc::ptr_eq(
        &captured,
        editor.run.state.prepared.as_ref().unwrap()
    ));
}

#[test]
fn stale_capture_can_be_reset_or_restarted_from_the_docked_run_view() {
    let (_directory, mut editor) = fixture();
    let ctx = context();
    let size = egui::vec2(1024., 640.);
    click(&ctx, &mut editor, size, "Play");
    wait(&mut editor, |e| e.run.state.mode == Mode::Running);
    click(&ctx, &mut editor, size, "Pause");
    wait(&mut editor, |e| e.run.state.mode == Mode::Paused);
    let captured = editor.run.state.prepared.clone().unwrap();
    let before_reset = editor
        .run
        .state
        .observation
        .as_ref()
        .unwrap()
        .identity
        .clone();
    editor
        .apply(&[Edit::RenameRoot("Current Scene".into())])
        .unwrap();
    let digest = editor.document().unwrap().digest();

    draw(&ctx, &mut editor, size);
    let labels = crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], size);
    let message = labels["Capture out of date"];
    let restart = draw(&ctx, &mut editor, size)["Restart with changes"].0;
    assert!(
        f64::from(message.x) < restart.x0
            && (restart.y0..=restart.y1).contains(&f64::from(message.y)),
        "the warning must sit beside its action: {message:?} and {restart:?}"
    );

    click(&ctx, &mut editor, size, "Run options");
    click(&ctx, &mut editor, size, "Reset capture");
    wait(&mut editor, |e| {
        e.run.state.observation.as_ref().unwrap().identity != before_reset
    });
    assert!(std::sync::Arc::ptr_eq(
        &captured,
        editor.run.state.prepared.as_ref().unwrap()
    ));
    assert!(crate::run_ui::source_changed(&editor));
    crate::run_ui::open_inspection(&mut editor);
    let nodes = draw(&ctx, &mut editor, size);
    assert!(nodes.contains_key("Close analysis"));
    assert!(!nodes["Restart with changes"].1);
    let labels = crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], size);
    assert!(labels.contains_key("Capture from previous setup"));

    click(&ctx, &mut editor, size, "Restart with changes");
    wait(&mut editor, |e| {
        e.run
            .state
            .prepared
            .as_ref()
            .is_some_and(|run| run.root.definitions[&run.root.entry].document.digest() == digest)
    });
    assert_eq!(editor.run.state.mode, Mode::Paused);
    assert_eq!(editor.run.state.observation.as_ref().unwrap().time_ns, 0);
    assert!(!crate::run_ui::source_changed(&editor));
    let nodes = draw(&ctx, &mut editor, size);
    assert!(!nodes.contains_key("Restart with changes"));
    assert!(nodes.contains_key("Close analysis"));
    let labels = crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], size);
    assert!(!labels.contains_key("Capture from previous setup"));
}

#[test]
fn actual_scene_play_pause_step_reset_stop_and_definition_navigation_use_the_retained_worker() {
    let (_directory, mut editor) = fixture();
    let ctx = context();
    let size = egui::vec2(1280., 720.);
    let source = editor.document().unwrap().digest();
    crate::scene_ui::open_placement(&mut editor, &ObjectId::new("charger").unwrap());
    assert!(!draw(&ctx, &mut editor, size)["Play"].1);
    toggle(&ctx, &mut editor, size, "Fixed to Environment");
    let nodes = draw(&ctx, &mut editor, size);
    assert!(
        nodes["Play"].1,
        "resolve the source task before creating a capture"
    );
    assert!(
        editor
            .apply(&[Edit::RenameRoot("Independent source change".into())])
            .is_err()
    );
    assert!(
        editor
            .enter(&phoxal::model::identity::InstanceId::new("robot").unwrap())
            .is_err()
    );
    editor.save().unwrap();
    assert!(editor.has_editor_draft());
    assert_eq!(editor.document().unwrap().digest(), source);
    assert!(crate::scene_ui::cancel(&mut editor));
    click(&ctx, &mut editor, size, "Play");
    wait(&mut editor, |e| e.run.state.mode == Mode::Running);
    click(&ctx, &mut editor, size, "Pause");
    wait(&mut editor, |e| e.run.state.mode == Mode::Paused);
    let capture = editor.run.state.prepared.clone().unwrap();
    let identity = editor
        .run
        .state
        .observation
        .as_ref()
        .unwrap()
        .identity
        .clone();
    let tick = editor.run.state.observation.as_ref().unwrap().tick;
    click(&ctx, &mut editor, size, "Step");
    wait(&mut editor, |e| {
        e.run.state.observation.as_ref().unwrap().tick == tick + 1
    });
    editor.select(ObjectId::new("charger").unwrap());
    frame(
        &ctx,
        &mut editor,
        size,
        vec![egui::Event::Key {
            key: egui::Key::Delete,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert_eq!(
        editor.document().unwrap().digest(),
        source,
        "captured objects must not expose source deletion through keyboard tools"
    );
    editor
        .enter(&phoxal::model::identity::InstanceId::new("robot").unwrap())
        .unwrap();
    let nodes = draw(&ctx, &mut editor, size);
    for name in ["Play", "Pause", "Step", "Stop", "Run options"] {
        assert!(
            !nodes.contains_key(name),
            "System navigation must not gain playback"
        );
    }
    assert!(std::sync::Arc::ptr_eq(
        &capture,
        editor.run.state.prepared.as_ref().unwrap()
    ));
    click(&ctx, &mut editor, size, "Return to simulation");
    assert_eq!(editor.document().unwrap().kind(), Kind::Scene);
    click(&ctx, &mut editor, size, "Run options");
    click(&ctx, &mut editor, size, "Reset capture");
    wait(&mut editor, |e| {
        e.run
            .state
            .observation
            .as_ref()
            .unwrap()
            .identity
            .generation
            != identity.generation
    });
    assert_eq!(editor.run.state.mode, Mode::Paused);
    assert_eq!(editor.run.state.observation.as_ref().unwrap().time_ns, 0);
    click(&ctx, &mut editor, size, "Stop");
    wait(&mut editor, |e| e.run.state.mode == Mode::Stopped);
    let nodes = draw(&ctx, &mut editor, size);
    assert!(!nodes["Play"].1);
    for name in ["Pause", "Step", "Stop"] {
        assert!(
            nodes[name].1,
            "finished observations cannot reactivate {name}"
        );
    }
    click(&ctx, &mut editor, size, "Run options");
    let capture_menu = draw(&ctx, &mut editor, size);
    assert!(!capture_menu["View run data"].1);
    assert!(capture_menu["Reset capture"].1);
    assert_eq!(editor.document().unwrap().digest(), source);
    editor
        .apply(&[Edit::Rename {
            id: ObjectId::new("charger").unwrap(),
            label: "Authored Charger".into(),
        }])
        .unwrap();
    // Keep the new preparation pending while inspecting the last stopped capture.
    let entry = editor.session.as_ref().unwrap().entry.clone();
    editor.run.prepare(entry, crate::powered::HostMode::LinuxVm);
    let nodes = draw(&ctx, &mut editor, size);
    assert!(nodes.contains_key("Authored Charger"));
    assert!(
        !nodes.contains_key("Charger"),
        "a fresh preparation must not resurrect the finished capture's Structure"
    );
    assert!(nodes["Play"].1);
    assert!(nodes["Stop"].1);
    assert!(!nodes["Cancel preparation"].1);
    let labels = crate::ui_qualification::frame_size(&ctx, &mut editor, vec![], size);
    assert!(
        labels.contains_key("Restarting simulation") || labels.contains_key("Starting simulation")
    );
    assert!(!labels.contains_key("Simulation · Preparing"));
    assert!(crate::scene_ui::cube(&mut editor).is_err());
    click(&ctx, &mut editor, size, "Cancel preparation");
    assert!(!editor.run.preparing);
    assert_eq!(editor.run.state.mode, Mode::Stopped);
    assert!(!draw(&ctx, &mut editor, size).contains_key("Cancel preparation"));
}
