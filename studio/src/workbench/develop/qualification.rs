use super::*;
use crate::documents::DocumentSession;

pub(super) fn fixture() -> (tempfile::TempDir, Editor) {
    let directory = tempfile::tempdir().unwrap();
    let sample = crate::test_data::path("examples/getting-started/button-indicator");
    crate::run::testing::copy(
        &sample,
        directory.path(),
        &crate::bindings::sdk_directory().unwrap(),
    );
    let editor =
        Editor::testing(DocumentSession::open(directory.path().join("system.xml")).unwrap());
    (directory, editor)
}

fn frame(
    ctx: &egui::Context,
    editor: &mut Editor,
    event: Option<egui::Event>,
) -> Vec<(egui::accesskit::NodeId, egui::accesskit::Node)> {
    frame_at_size(ctx, editor, egui::vec2(1280., 800.), event)
}

fn frame_at_size(
    ctx: &egui::Context,
    editor: &mut Editor,
    size: egui::Vec2,
    event: Option<egui::Event>,
) -> Vec<(egui::accesskit::NodeId, egui::accesskit::Node)> {
    let output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            focused: true,
            events: event.into_iter().collect(),
            ..Default::default()
        },
        |ui| crate::workbench::show(ui.ctx(), editor, &mut bevy_egui::EguiClipboard::default()),
    );
    let nodes = output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .clone();
    output.drop_without_applying_deltas();
    nodes
}

fn activate(ctx: &egui::Context, editor: &mut Editor, name: &str) {
    activate_control(ctx, editor, name, |node| node.label() == Some(name));
}

fn activate_control(
    ctx: &egui::Context,
    editor: &mut Editor,
    name: &str,
    matches: impl Fn(&egui::accesskit::Node) -> bool,
) {
    let nodes = frame(ctx, editor, None);
    let (target, _) = nodes
        .iter()
        .find(|(_, node)| matches(node))
        .unwrap_or_else(|| panic!("Missing control {name}"));
    frame(
        ctx,
        editor,
        Some(egui::Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                action: egui::accesskit::Action::Click,
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node: *target,
                data: None,
            },
        )),
    );
    frame(ctx, editor, None);
}

#[test]
fn creating_a_behavior_in_develop_registers_the_package_with_its_project() {
    let dir = tempfile::tempdir().unwrap();
    let uid = phoxal::model::identity::DefinitionUid::from_bytes([32; 16]).unwrap();
    let mut session = DocumentSession::create(dir.path(), Kind::System, uid, "Bench").unwrap();
    crate::project_seed::save(&mut session, Kind::System, "Bench").unwrap();
    let manifest = dir.path().join("project.xml").canonicalize().unwrap();
    let mut editor = Editor::testing(DocumentSession::open(session.entry.clone()).unwrap());
    let ctx = crate::ui_qualification::context();
    activate(&ctx, &mut editor, "Develop");
    activate(&ctx, &mut editor, "Add to Behaviors");
    activate(&ctx, &mut editor, "Create Behavior…");
    frame(
        &ctx,
        &mut editor,
        Some(egui::Event::Text("Review Signal".into())),
    );
    activate(&ctx, &mut editor, "Create and Save");
    let project = phoxal_tooling::project::Project::open(&manifest).unwrap();
    let path = manifest
        .parent()
        .unwrap()
        .join("behaviors/review-signal/behavior.xml");
    assert!(project.definitions.contains(&path));
    let saved = DocumentSession::open(&session.entry).unwrap();
    assert_eq!(
        saved
            .root()
            .definition()
            .integration()
            .unwrap()
            .behaviors
            .len(),
        1
    );
    assert!(
        frame(&ctx, &mut editor, None)
            .iter()
            .any(|(_, n)| n.label() == Some("Review Signal"))
    );
    activate(&ctx, &mut editor, "Undo");
    assert!(
        editor
            .document()
            .unwrap()
            .definition()
            .integration()
            .unwrap()
            .behaviors
            .is_empty()
    );
    assert!(path.exists());
}

#[test]
fn browser_search_reports_empty_and_escape_restores_each_document() {
    fn verify(editor: &mut Editor) {
        let ctx = crate::ui_qualification::context();
        let before = editor.document().unwrap().digest();
        let entry = editor.active.clone();
        let contains = |editor: &mut Editor, text: &str| {
            frame(&ctx, editor, None)
                .iter()
                .any(|(_, n)| n.label() == Some(text) || n.value() == Some(text))
        };
        activate(&ctx, editor, "Search Browser");
        frame(&ctx, editor, Some(egui::Event::Text("nomatch999".into())));
        assert!(contains(editor, "No matching objects"), "{entry:?}");
        frame(
            &ctx,
            editor,
            Some(egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }),
        );
        assert!(!contains(editor, "No matching objects"));
        assert!(!contains(editor, "Filter Browser"));
        assert_eq!(editor.active, entry);
        assert_eq!(editor.document().unwrap().digest(), before);
    }
    let (dir, mut editor) = fixture();
    verify(&mut editor);
    Activity::Develop.select(&mut editor);
    verify(&mut editor);
    let ctx = crate::ui_qualification::context();
    activate(&ctx, &mut editor, "Open Indicator in a new tab");
    crate::code_editor::poll(&mut editor);
    assert_eq!(editor.document().unwrap().kind(), Kind::Behavior);
    verify(&mut editor);
    drop(editor);
    let mut component =
        Editor::testing(DocumentSession::open(dir.path().join("component/component.xml")).unwrap());
    verify(&mut component);
    Activity::Develop.select(&mut component);
    verify(&mut component);
    let worlds = crate::scenario::qualification::fixture();
    for file in ["scene.xml", "scenario.xml"] {
        let mut world = Editor::testing(DocumentSession::open(worlds.path().join(file)).unwrap());
        Activity::Design.select(&mut world);
        verify(&mut world);
    }
}

#[test]
fn reciprocal_view_links_retain_selection_and_history_reuses_the_source_tab() {
    let (_directory, mut editor) = fixture();
    let ctx = crate::ui_qualification::context();
    let system = editor.active.clone().unwrap();
    for action in ["Develop", "Host", "Show Hardware"] {
        activate(&ctx, &mut editor, action);
    }
    assert_eq!(editor.activity.develop.page, Page::Hardware);
    assert_eq!(editor.activity.develop.selection, Selection::Host);
    activate(&ctx, &mut editor, "Indicator");
    assert_eq!(editor.activity.develop.page, Page::Hardware);
    let target = editor.activity.develop.selection.clone();
    activate(&ctx, &mut editor, "Show Software");
    assert_eq!(editor.activity.develop.page, Page::Software);
    assert_eq!(editor.activity.develop.selection, target);
    activate(&ctx, &mut editor, "Open in new tab");
    crate::code_editor::poll(&mut editor);
    let behavior = editor.active.clone().unwrap();
    assert_ne!(system, behavior);
    activate(&ctx, &mut editor, "Back in navigation");
    assert_eq!(editor.active.as_ref(), Some(&system));
    assert_eq!(editor.activity.develop.selection, target);
    activate(&ctx, &mut editor, "Forward in navigation");
    assert_eq!(editor.active.as_ref(), Some(&behavior));
    assert_eq!(editor.document_tabs().len(), 2);
    activate(&ctx, &mut editor, "Back in navigation");
    editor.close_document_tab(&behavior);
    assert_eq!(editor.document_tabs().len(), 1);
    assert!(!editor.navigation.can_move(true));
}

#[test]
fn browser_groups_indent_children_and_share_a_cancellable_behavior_task() {
    let (_directory, mut editor) = fixture();
    let before = editor.document().unwrap().digest();
    let ctx = crate::ui_qualification::context();
    activate(&ctx, &mut editor, "Develop");
    for width in [1024., 1440.] {
        let size = egui::vec2(width, 800.);
        frame_at_size(&ctx, &mut editor, size, None);
        let nodes = frame_at_size(&ctx, &mut editor, size, None);
        let bounds = |name: &str| {
            nodes
                .iter()
                .find_map(|(_, n)| (n.label() == Some(name)).then(|| n.bounds()).flatten())
                .unwrap_or_else(|| panic!("Missing {name}"))
        };
        for (parent, child) in [
            ("Behaviors", "Indicator"),
            ("Drivers", "Button and indicator"),
        ] {
            assert!(bounds(child).x0 >= bounds(parent).x0 + 14., "{child}");
            assert!(bounds(child).y0 >= bounds(parent).y1);
        }
        assert!(bounds("Add to Behaviors").x0 >= bounds("Behaviors").x1);
    }
    activate(&ctx, &mut editor, "Collapse Behaviors");
    activate(&ctx, &mut editor, "Hide Inspector");
    activate(&ctx, &mut editor, "Add to Behaviors");
    activate(&ctx, &mut editor, "Create Behavior…");
    assert!(!editor.preferences.inspector_hidden);
    assert!(!editor.activity.develop.behaviors_collapsed);
    frame(
        &ctx,
        &mut editor,
        Some(egui::Event::Text("Draft name".into())),
    );
    activate(&ctx, &mut editor, "Drivers");
    activate(&ctx, &mut editor, "Add to Behaviors");
    assert!(
        frame(&ctx, &mut editor, None)
            .iter()
            .any(|(_, n)| n.value() == Some("Draft name"))
    );
    activate(&ctx, &mut editor, "Cancel");
    activate(&ctx, &mut editor, "Inspect Behavior Indicator");
    assert!(matches!(
        editor.activity.develop.selection,
        Selection::Node(NodeKey::Behavior(_))
    ));
    assert_eq!(editor.document().unwrap().digest(), before);
    activate(&ctx, &mut editor, "Hide Browser");
    activate(&ctx, &mut editor, "Add Behavior");
    activate(&ctx, &mut editor, "Create Behavior…");
    activate(&ctx, &mut editor, "Cancel");
    assert!(!editor.source_dirty());
}

#[test]
fn graph_panels_keep_node_positions_and_restore_the_workspace() {
    let (_directory, mut editor) = fixture();
    let before = editor.document().unwrap().digest();
    let ctx = crate::ui_qualification::context();
    activate(&ctx, &mut editor, "Develop");
    let graph_node = |editor: &mut Editor| {
        frame(&ctx, editor, None)
            .into_iter()
            .find_map(|(_, node)| {
                (node.label() == Some("Indicator · Behavior · indicator"))
                    .then(|| node.bounds())
                    .flatten()
            })
            .expect("Indicator graph node")
    };
    let initial = graph_node(&mut editor);
    for action in [
        "Hide Inspector",
        "Hide Browser",
        "Show Browser",
        "Show Inspector",
        "Maximize Work Area",
    ] {
        activate(&ctx, &mut editor, action);
        assert_eq!(graph_node(&mut editor), initial, "{action} moved the graph");
    }
    let labels = frame(&ctx, &mut editor, None);
    assert!(
        labels
            .iter()
            .all(|(_, node)| { !matches!(node.label(), Some("Hide Inspector" | "Hide Browser")) })
    );
    activate(&ctx, &mut editor, "Indicator · Behavior · indicator");
    assert!(crate::workbench::work_area_maximized(&editor));
    activate(&ctx, &mut editor, "Restore Work Area");
    activate(&ctx, &mut editor, "Hide Inspector");
    activate(&ctx, &mut editor, "Table");
    let labels = frame(&ctx, &mut editor, None);
    assert!(
        labels
            .iter()
            .any(|(_, node)| node.label() == Some("Show Inspector"))
    );
    activate(&ctx, &mut editor, "Graph");
    assert_eq!(graph_node(&mut editor), initial);
    assert_eq!(editor.document().unwrap().digest(), before);
}

#[test]
fn development_views_keep_the_same_selection_panels_and_graph_camera() {
    for theme in [egui::Theme::Light, egui::Theme::Dark] {
        let (_directory, mut editor) = fixture();
        let ctx = crate::ui_qualification::context();
        ctx.set_theme(theme);
        let before = editor.document().unwrap().digest();
        for action in ["Develop", "Indicator · Behavior · indicator", "Zoom in"] {
            activate(&ctx, &mut editor, action);
        }
        let selection = editor.activity.develop.selection.clone();
        assert!(matches!(selection, Selection::Node(NodeKey::Behavior(_))));
        let bounds = |editor: &mut Editor, label: &str| {
            frame_at_size(&ctx, editor, egui::vec2(1280., 720.), None)
                .into_iter()
                .find_map(|(_, node)| {
                    (node.label() == Some(label))
                        .then(|| node.bounds())
                        .flatten()
                })
                .unwrap_or_else(|| panic!("Missing {label}"))
        };
        let home = bounds(&mut editor, "Home");
        let system_label = format!("System · {}", editor.document().unwrap().header().name);
        let document = bounds(&mut editor, &system_label);
        assert!(
            home.x1 < document.x0,
            "Home and document must have separate hit targets: {home:?} {document:?}"
        );
        let browser = crate::ui_qualification::structure_rect(&ctx);
        let software = bounds(&mut editor, "Software");
        assert!(
            f64::from(browser.right()) <= software.x0 && f64::from(browser.top()) <= software.y0
        );
        let viewport = bounds(&mut editor, "Frame all");
        assert!(
            software.y1 <= viewport.y0,
            "toolbar clipped by viewport: {software:?} {viewport:?}"
        );
        let node = bounds(&mut editor, "Indicator · Behavior · indicator");
        let panels = |editor: &mut Editor| {
            ["Hide Browser", "Hide Inspector"].map(|label| bounds(editor, label))
        };
        let initial = panels(&mut editor);
        for action in ["Table", "Hardware", "Software", "Graph"] {
            activate(&ctx, &mut editor, action);
            assert_eq!(panels(&mut editor), initial, "{action}");
            assert_eq!(editor.activity.develop.selection, selection);
        }
        assert_eq!(
            bounds(&mut editor, "Indicator · Behavior · indicator"),
            node
        );
        for action in [
            "Hide Inspector",
            "Composition",
            "Hardware",
            "Software",
            "Indicator · Behavior · indicator",
        ] {
            activate(&ctx, &mut editor, action);
            assert!(editor.preferences.inspector_hidden);
        }
        assert_eq!(editor.document().unwrap().digest(), before);
    }
}

#[test]
fn quick_divider_drags_resize_both_panels_and_survive_view_changes() {
    let (_directory, mut editor) = fixture();
    let ctx = crate::ui_qualification::context();
    activate(&ctx, &mut editor, "Develop");
    let draw = |editor: &mut Editor, events| {
        crate::ui_qualification::frame_size(&ctx, editor, events, egui::vec2(1280., 720.))
    };
    let browser = egui::Id::new("structure");
    let inspector = workspace::inspector_id(&editor);
    let rect = |id| {
        egui::containers::panel::PanelState::load(&ctx, id)
            .unwrap()
            .outer_rect
    };
    draw(&mut editor, vec![]);
    let left = rect(browser);
    let right = rect(inspector);
    for (start, delta) in [(left.right_center(), 46.), (right.left_center(), -40.)] {
        let end = start + egui::vec2(delta, 0.);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        draw(
            &mut editor,
            vec![
                egui::Event::PointerMoved(start),
                button(start, true),
                egui::Event::PointerMoved(end),
                button(end, false),
            ],
        );
        draw(&mut editor, vec![]);
    }
    for action in [
        "Table",
        "Hardware",
        "Software",
        "Graph",
        "Hide Inspector",
        "Show Inspector",
    ] {
        activate(&ctx, &mut editor, action);
        draw(&mut editor, vec![]);
        assert_eq!(rect(browser).width(), left.width() + 46., "{action}");
        assert_eq!(rect(inspector).width(), right.width() + 40., "{action}");
    }
}

#[test]
fn simulation_from_a_connection_returns_to_the_selected_table_row() {
    let (_directory, mut editor) = fixture();
    let system = editor.active.clone().unwrap();
    let ctx = crate::ui_qualification::context();
    for action in [
        "Develop",
        "Connection observe_button",
        "Table",
        "Test in simulation",
    ] {
        activate(&ctx, &mut editor, action);
    }
    assert!(editor.quick_simulation(), "{:?}", editor.error);
    assert_eq!(editor.simulation_parent(), Some(system.as_path()));
    assert_eq!(editor.run.state.mode, crate::run::Mode::Stopped);
    activate(&ctx, &mut editor, "Develop");
    assert_eq!(editor.active.as_ref(), Some(&system));
    assert!(editor.activity.develop.table);
    assert_eq!(editor.selected().unwrap().as_str(), "observe_button");
    assert!(matches!(
        editor.activity.develop.selection,
        Selection::Connection(_)
    ));
}

#[test]
fn a_new_connection_stays_in_the_inspector_across_representations() {
    let (_directory, mut editor) = fixture();
    let ctx = crate::ui_qualification::context();
    activate(&ctx, &mut editor, "Develop");
    for action in ["Add connection", "Table", "Hardware", "Software", "Graph"] {
        activate(&ctx, &mut editor, action);
        assert!(editor.activity.develop.connection.is_some(), "{action}");
        assert_eq!(editor.activity.develop.selection, Selection::NewConnection);
    }
    activate(&ctx, &mut editor, "Cancel");
    assert!(editor.activity.develop.connection.is_none());
    assert!(!editor.dirty());
}

#[test]
fn reusable_source_has_its_own_tab_and_keeps_unsaved_text_and_cursor() {
    let (_directory, mut editor) = fixture();
    let system = editor.active.clone().unwrap();
    let ctx = crate::ui_qualification::context();
    for action in [
        "Develop",
        "Indicator · Behavior · indicator",
        "Table",
        "Hardware",
    ] {
        activate(&ctx, &mut editor, action);
        assert_eq!(editor.active.as_ref(), Some(&system));
    }
    let selection = editor.activity.develop.selection.clone();
    let width = crate::ui_qualification::structure_rect(&ctx).width();
    activate(&ctx, &mut editor, "Open in new tab");
    crate::code_editor::poll(&mut editor);
    frame(&ctx, &mut editor, None);
    let behavior = editor.active.clone().unwrap();
    assert_eq!(editor.document().unwrap().kind(), Kind::Behavior);
    let labels = frame(&ctx, &mut editor, None);
    assert!(
        !labels
            .iter()
            .any(|(_, node)| node.label() == Some("Develop"))
    );
    for label in [
        "Browser",
        "Search Browser",
        "Hide Browser",
        "Inspector",
        "USED BY",
    ] {
        assert!(
            labels
                .iter()
                .any(|(_, node)| node.label() == Some(label) || node.value() == Some(label)),
            "missing {label}"
        );
    }
    assert_eq!(crate::ui_qualification::structure_rect(&ctx).width(), width);
    let file = behavior.with_file_name("src/lib.rs");
    let saved = std::fs::read_to_string(&file).unwrap();
    crate::ui_qualification::focus_text_input(&ctx, &mut editor, &saved);
    frame(
        &ctx,
        &mut editor,
        Some(egui::Event::Text("// Draft".into())),
    );
    let cursor = crate::workbench::source_editor::cursor(&editor).unwrap();
    activate(&ctx, &mut editor, "Go to tab");
    assert_eq!(editor.active.as_ref(), Some(&system));
    frame(&ctx, &mut editor, None);
    assert_eq!(editor.activity.develop.selection, selection);
    assert_eq!(editor.activity.develop.page, Page::Hardware);
    assert!(editor.activity.develop.table);
    activate(&ctx, &mut editor, "Go to Indicator tab");
    assert_eq!(editor.active.as_ref(), Some(&behavior));
    assert_eq!(editor.document_tabs().len(), 2);
    frame(&ctx, &mut editor, None);
    assert_eq!(
        crate::workbench::source_editor::cursor(&editor),
        Some(cursor)
    );
    assert!(
        editor.session.as_ref().unwrap().rust_buffers()[&file]
            .text
            .contains("// Draft")
    );
    assert_eq!(std::fs::read_to_string(file).unwrap(), saved);
}

#[test]
fn component_develop_leaves_its_solid_inspector_in_design() {
    let (directory, _) = fixture();
    let source = directory.path().join("component/component.xml");
    let mut editor = Editor::testing(DocumentSession::open(source).unwrap());
    let before = editor.document().unwrap().digest();
    let ctx = crate::ui_qualification::context();
    activate(&ctx, &mut editor, "Housing");
    let has = |editor: &mut Editor, label| {
        frame(&ctx, editor, None)
            .iter()
            .any(|(_, node)| node.label() == Some(label))
    };
    assert!(has(&mut editor, "Position & Rotation"));
    activate(&ctx, &mut editor, "Develop");
    assert!(has(&mut editor, "Configure Driver"));
    let browser = crate::ui_qualification::structure_rect(&ctx);
    activate(&ctx, &mut editor, "Source");
    let nodes = frame(&ctx, &mut editor, None);
    let bounds = |name: &str| {
        nodes
            .iter()
            .find_map(|(_, node)| {
                (node.label() == Some(name))
                    .then(|| node.bounds())
                    .flatten()
            })
            .unwrap_or_else(|| panic!("missing {name}"))
    };
    assert!(bounds("Driver").x1 <= bounds("Source").x0);
    assert!(bounds("Source").x1 <= bounds("Find in file").x0);
    assert_eq!(crate::ui_qualification::structure_rect(&ctx), browser);
    activate(&ctx, &mut editor, "Driver");
    assert!(has(&mut editor, "Configure Driver"));
    assert!(!has(&mut editor, "Find in file"));
    assert!(!has(&mut editor, "Position & Rotation"));
    activate(&ctx, &mut editor, "Design");
    assert!(has(&mut editor, "Position & Rotation"));
    assert_eq!(editor.document().unwrap().digest(), before);
}

#[test]
fn simulation_only_hardware_test_offers_configuration_before_starting_a_build() {
    let (_directory, mut editor) = fixture();
    let ctx = crate::ui_qualification::context();
    activate(&ctx, &mut editor, "Hardware Test");
    let nodes = frame(&ctx, &mut editor, None);
    assert!(
        !nodes
            .iter()
            .any(|(_, n)| n.label() == Some("Build Candidate"))
    );
    activate(&ctx, &mut editor, "Configure Host");
    assert_eq!(Activity::current(&editor), Activity::Develop);
    assert_eq!(editor.activity.develop.page, Page::Hardware);
    assert_eq!(editor.activity.develop.selection, Selection::Host);
    assert!(!editor.dirty());
}

#[test]
fn system_host_platform_edit_writes_only_the_owning_component_and_undoes() {
    let (directory, mut editor) = fixture();
    let ctx = crate::ui_qualification::context();
    for action in ["Develop", "Hardware", "Open Host Component…"] {
        activate(&ctx, &mut editor, action);
    }
    let system = directory.path().join("system.xml");
    let system_before = std::fs::read(&system).unwrap();
    let component = directory.path().join("component/component.xml");
    let original = editor.document().unwrap();
    assert_eq!(
        editor.active.as_ref(),
        Some(&component.canonicalize().unwrap())
    );

    activate_control(&ctx, &mut editor, "Simulation only platform", |node| {
        node.role() == egui::accesskit::Role::ComboBox && node.value() == Some("Simulation only")
    });
    activate(&ctx, &mut editor, "Raspberry Pi OS Trixie");
    assert_eq!(editor.document().unwrap().digest(), original.digest());
    activate(&ctx, &mut editor, "Apply");
    let applied = editor.document().unwrap();
    let crate::source::Definition::Assembly(assembly) = applied.definition() else {
        panic!("the Host owner is a Component");
    };
    let target = assembly.computing[0].target.as_ref().unwrap();
    assert_eq!(target.os.as_str(), "linux");
    assert_eq!(target.arch.as_str(), "armv7");
    assert_eq!(target.environment.as_str(), "raspbian-trixie");
    assert_eq!(target.rust_target.as_str(), "armv7-unknown-linux-gnueabihf");
    assert_eq!(applied.object_name(&assembly.computing[0].id), "Panel Host");

    editor.save().unwrap();
    assert_eq!(
        std::fs::read_to_string(&component).unwrap(),
        applied.source()
    );
    assert_eq!(std::fs::read(system).unwrap(), system_before);
    assert!(editor.session.as_mut().unwrap().undo().unwrap());
    editor.refresh().unwrap();
    assert_eq!(editor.document().unwrap().digest(), original.digest());
}

#[test]
fn library_system_keeps_inspection_available_in_both_develop_pages() {
    let catalog = crate::documents::library_directory().unwrap();
    let source = catalog.join("systems/robots/robot-v1/system.xml");
    let mut editor = Editor::testing(DocumentSession::open(source).unwrap());
    assert!(!editor.editable());
    let before = editor.document().unwrap().digest();
    let ctx = crate::ui_qualification::context();
    activate(&ctx, &mut editor, "Develop");
    let labels = |editor: &mut Editor| {
        frame(&ctx, editor, None)
            .into_iter()
            .filter_map(|(_, node)| node.label().or_else(|| node.value()).map(str::to_owned))
            .collect::<Vec<_>>()
    };
    let software = labels(&mut editor);
    for label in ["Read-only", "Graph", "Table", "Build"] {
        assert!(
            software.iter().any(|entry| entry == label),
            "{label}: {software:?}"
        );
    }
    for label in ["Add connection", "Validate", "Behavior"] {
        assert!(!software.iter().any(|entry| entry == label));
    }
    let route = software
        .iter()
        .find(|label| label.starts_with("Connection "))
        .unwrap();
    activate(&ctx, &mut editor, route);
    let inspector = labels(&mut editor);
    assert!(matches!(
        editor.activity.develop.selection,
        Selection::Connection(_)
    ));
    assert!(
        inspector
            .iter()
            .any(|entry| entry == "No current validation result")
    );
    assert!(
        !inspector
            .iter()
            .any(|entry| entry == "Replace endpoint" || entry == "Remove connection")
    );
    activate(&ctx, &mut editor, "Motion");
    let behavior = labels(&mut editor);
    for label in [
        "Implementation",
        "Library Rust package · Read-only",
        "System settings · Read-only",
        "Ports (3)",
    ] {
        assert!(
            behavior.iter().any(|entry| entry == label),
            "{label}: {behavior:?}"
        );
    }
    assert!(!behavior.iter().any(|entry| entry == "Open Code"));
    activate(&ctx, &mut editor, "Left DDSM115");
    let driver = labels(&mut editor);
    for label in [
        "Implementation",
        "Library Rust package · Read-only",
        "Driver settings",
        "View settings…",
    ] {
        assert!(
            driver.iter().any(|entry| entry == label),
            "{label}: {driver:?}"
        );
    }
    activate(&ctx, &mut editor, "Hardware");
    let hardware = labels(&mut editor);
    assert!(hardware.iter().any(|entry| entry == "Read-only"));
    assert!(hardware.iter().any(|entry| entry == "System Host"));
    assert!(!hardware.iter().any(|entry| entry == "Add cable"
        || entry.starts_with("Edit cable")
        || entry == "Check compilation"));
    assert_eq!(editor.document().unwrap().digest(), before);
}

#[test]
fn graph_browser_and_table_share_selection_without_an_authored_change() {
    let (_directory, mut editor) = fixture();
    let doc = editor.document().unwrap();
    let original = doc.digest();
    let composition = Composition::read(&mut editor, &doc);
    assert_eq!(composition.nodes.len(), 2);
    assert_eq!(composition.edges.len(), 2);
    assert!(
        composition
            .node(&NodeKey::Driver(vec![InstanceId::new("controls").unwrap()]))
            .is_some()
    );
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    frame(&ctx, &mut editor, None);
    activate(&ctx, &mut editor, "Develop");
    assert!(!editor.activity.develop.table);
    activate(&ctx, &mut editor, "Connection observe_button");
    let connection = ObjectId::new("observe_button").unwrap();
    assert_eq!(editor.selected(), Some(&connection));
    activate(&ctx, &mut editor, "Table");
    assert!(editor.activity.develop.table);
    let nodes = frame(&ctx, &mut editor, None);
    let table = nodes
        .iter()
        .filter_map(|(_, node)| node.label().or_else(|| node.value()))
        .collect::<Vec<_>>();
    assert!(
        table.contains(&"Validate to see payload types."),
        "Table controls: {table:?}"
    );
    for label in ["Unchecked", "Unavailable", "Payload"] {
        assert!(!table.contains(&label), "Table controls: {table:?}");
    }
    assert_eq!(
        editor.activity.develop.selection,
        Selection::Connection(connection)
    );
    activate(
        &ctx,
        &mut editor,
        "Indicator · light.set to Button and indicator · light.set",
    );
    activate(&ctx, &mut editor, "Graph");
    assert_eq!(
        editor.selected(),
        Some(&ObjectId::new("set_indicator").unwrap())
    );
    activate(&ctx, &mut editor, "Button and indicator");
    assert!(matches!(
        editor.activity.develop.selection,
        Selection::Node(NodeKey::Driver(_))
    ));
    assert_eq!(editor.selected().unwrap().as_str(), "controls");
    assert_eq!(editor.document().unwrap().digest(), original);
    assert!(!editor.source_dirty());
}

#[test]
fn selecting_controller_public_mappings_keeps_authored_connections_and_source_intact() {
    let directory = tempfile::tempdir().unwrap();
    let sample = crate::test_data::path("examples/robotics/differential-drive");
    crate::run::testing::copy(
        &sample,
        directory.path(),
        &crate::bindings::sdk_directory().unwrap(),
    );
    let mut editor =
        Editor::testing(DocumentSession::open(directory.path().join("system.xml")).unwrap());
    let doc = editor.document().unwrap();
    let original = doc.digest();
    let composition = Composition::read(&mut editor, &doc);
    assert_eq!(
        composition
            .edges
            .iter()
            .filter(|edge| matches!(edge.id, EdgeId::Connection(_)))
            .count(),
        4
    );
    let targets: Vec<_> = composition
        .edges
        .iter()
        .filter_map(|edge| match &edge.id {
            EdgeId::PublicMapping(port) => Some((port.as_str(), edge.to.1.as_str())),
            EdgeId::Connection(_) => None,
        })
        .collect();
    assert_eq!(
        targets,
        [
            ("drive", "drive"),
            ("odometry", "estimate"),
            ("left_encoder", "encoder.state")
        ]
    );
    let controller = composition.node(&NodeKey::Controller).unwrap();
    assert!(controller.ports.iter().all(|port| !port.connectable));

    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    frame(&ctx, &mut editor, None);
    activate(&ctx, &mut editor, "Develop");
    activate(&ctx, &mut editor, "Public mapping drive");
    assert_eq!(
        editor.activity.develop.selection,
        Selection::PublicMapping("drive".into())
    );
    assert!(editor.selected().is_none());
    assert_eq!(editor.document().unwrap().digest(), original);
    assert!(!editor.source_dirty());
}

#[test]
fn linked_setting_reveals_its_solids_and_only_applies_an_eligible_pick_on_confirmation() {
    use crate::{assembly::Address, workbench::design_setting_geometry as geometry};

    let temp = tempfile::tempdir().unwrap();
    let source = "examples/robotics/differential-drive";
    crate::run::testing::copy_repository_paths(
        temp.path(),
        &[source, "library/behaviors/differential-drive"],
    );
    let mut editor = Editor::testing(
        DocumentSession::open(temp.path().join(source).join("system.xml")).unwrap(),
    );
    let original = editor.document().unwrap().digest();
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    activate(&ctx, &mut editor, "Develop");
    activate(&ctx, &mut editor, "Motion");
    activate(&ctx, &mut editor, "Reveal Track width geometry");
    let left: Address = "left/wheel".parse().unwrap();
    let right: Address = "right/wheel".parse().unwrap();
    let electronics: Address = "electronics/case".parse().unwrap();
    assert_eq!(geometry::highlighted(&editor, &left), Some(true));
    assert_eq!(geometry::highlighted(&editor, &right), Some(true));
    assert_eq!(geometry::highlighted(&editor, &electronics), Some(false));
    activate(&ctx, &mut editor, "Back to setting");
    assert_eq!(editor.document().unwrap().digest(), original);

    activate(&ctx, &mut editor, "Edit Wheel radius");
    activate(&ctx, &mut editor, "Pick Solid in viewport");
    frame(&ctx, &mut editor, None);
    let click_solid = |editor: &mut Editor, address: &Address| {
        let body = crate::viewport::bodies(editor)
            .into_iter()
            .find(|body| &body.address == address)
            .unwrap();
        let bounds = crate::viewport::projected_bounds(editor, &body).unwrap();
        let visible = bounds.intersect(editor.canvas);
        let point = (1..5)
            .flat_map(|x| {
                (1..5).map(move |y| {
                    visible.min
                        + egui::vec2(
                            visible.width() * x as f32 / 5.,
                            visible.height() * y as f32 / 5.,
                        )
                })
            })
            .find(|point| {
                crate::viewport::surface(editor, *point).is_some_and(|hit| &hit.body == address)
            })
            .expect("visible surface for the requested Solid");
        frame(&ctx, editor, Some(egui::Event::PointerMoved(point)));
        for pressed in [true, false] {
            frame(
                &ctx,
                editor,
                Some(egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }),
            );
        }
    };
    click_solid(&mut editor, &electronics);
    assert!(geometry::active(&editor));
    click_solid(&mut editor, &right);
    assert!(software_active(&editor));
    assert_eq!(editor.document().unwrap().digest(), original);
    activate(&ctx, &mut editor, "Apply");
    let after = editor.document().unwrap();
    let motion = &after.definition().integration().unwrap().behaviors[0];
    let crate::source::ProgramSetting::Design(crate::source::DesignSetting::CylinderRadius {
        solid,
        region: None,
    }) = &motion.settings["wheel_radius"]
    else {
        panic!("expected a geometry link")
    };
    assert_eq!(solid.to_string(), "right.solid:wheel");
    assert!(editor.session.as_mut().unwrap().undo().unwrap());
    editor.refresh().unwrap();
    assert_eq!(editor.document().unwrap().digest(), original);
}

#[test]
fn track_width_summary_identifies_both_wheels_when_their_regions_have_the_same_name() {
    let source = crate::test_data::path("examples/robotics/differential-drive/hub/system.xml");
    let mut editor = Editor::testing(DocumentSession::open(source).unwrap());
    let ctx = crate::ui_qualification::context();
    activate(&ctx, &mut editor, "Develop");
    activate(&ctx, &mut editor, "Motion");

    let nodes = frame(&ctx, &mut editor, None);
    let endpoints = nodes
        .iter()
        .filter_map(|(_, node)| node.label().or_else(|| node.value()))
        .find(|label| {
            label.contains("Left hub motor / Rotor and tire · Rubber tread")
                && label.contains("Right hub motor / Rotor and tire · Rubber tread")
        });
    assert!(
        endpoints.is_some(),
        "Both occurrences should be named in the track-width row."
    );
}

#[test]
#[ignore = "requires the managed Linux builder"]
fn behavior_settings_use_compiled_fields_and_preserve_edit_undo() {
    use std::time::{Duration, Instant};

    let temp = tempfile::tempdir().unwrap();
    let source = "examples/robotics/differential-drive";
    crate::run::testing::copy_repository_paths(
        temp.path(),
        &[source, "library/behaviors/differential-drive"],
    );
    let path = temp.path().join(source).join("system.xml");
    let xml = std::fs::read_to_string(&path).unwrap().replacen(
        r#"<setting name="wheel_radius" measure="cylinder_radius" solid="left.solid:wheel"/>"#,
        r#"<setting name="wheel_radius" value="0.07"/>"#,
        1,
    );
    std::fs::write(&path, xml).unwrap();
    let mut editor = Editor::testing(DocumentSession::open(&path).unwrap());
    let original = editor.document().unwrap().digest();
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    activate(&ctx, &mut editor, "Develop");
    activate(&ctx, &mut editor, "Motion");
    activate(&ctx, &mut editor, "Validate");
    let deadline = Instant::now() + Duration::from_secs(90);
    while crate::software_check::building(&editor) {
        crate::software_check::poll(&mut editor);
        assert!(Instant::now() < deadline, "Validation did not finish");
        std::thread::sleep(Duration::from_millis(16));
    }
    assert!(
        crate::software_check::last_check_passed_for_source(&mut editor),
        "Expected a successful Rust validation, got {:?}",
        crate::software_check::validation_status(&mut editor)
    );
    activate(&ctx, &mut editor, "System validation");
    let validation = frame(&ctx, &mut editor, None);
    assert!(validation.iter().any(|(_, node)| {
        node.label().or_else(|| node.value()) == Some("Ports from last validation")
    }));
    assert_eq!(
        editor.activity.develop.selection,
        Selection::Node(NodeKey::Behavior(ObjectId::new("motion").unwrap()))
    );
    activate(&ctx, &mut editor, "System validation");

    let nodes = frame(&ctx, &mut editor, None);
    let bounds = |label| {
        nodes
            .iter()
            .find_map(|(_, node)| {
                (node.label().or_else(|| node.value()) == Some(label))
                    .then(|| node.bounds())
                    .flatten()
            })
            .unwrap_or_else(|| panic!("missing visible label {label}"))
    };
    let settings = bounds("Operating settings (5)");
    let track = bounds("460 mm");
    let radius = bounds("70 mm");
    assert!(settings.y1 < radius.y0 && radius.y1 < track.y0);
    assert!(bounds("20 rad/s").y1 - settings.y0 < 330.);
    let wide_node = bounds("Motion · Behavior · motion");

    let compact = egui::vec2(1024., 640.);
    frame_at_size(&ctx, &mut editor, compact, None);
    let compact_nodes = frame_at_size(&ctx, &mut editor, compact, None);
    let route_node = |name| {
        compact_nodes
            .iter()
            .find_map(|(_, node)| {
                (node.label() == Some(name))
                    .then(|| node.bounds())
                    .flatten()
            })
            .unwrap_or_else(|| panic!("missing compact graph node {name}"))
    };
    let compact_motion = route_node("Motion · Behavior · motion");
    let compact_odometry = route_node("Odometry · Behavior · odometry");
    assert!(compact_motion.x0 > 100. && compact_odometry.x1 < 770.);
    assert!(compact_motion.x1 - compact_motion.x0 < wide_node.x1 - wide_node.x0);

    activate(&ctx, &mut editor, "Edit Track width");
    activate_control(&ctx, &mut editor, "Value source", |node| {
        node.value() == Some("Solid origin distance")
    });
    activate(&ctx, &mut editor, "Manual value");
    let nodes = frame(&ctx, &mut editor, None);
    assert!(
        nodes.iter().any(|(_, node)| node.value() == Some("460")),
        "Manual track width should start at 460 mm. Visible values: {:?}",
        nodes
            .iter()
            .filter_map(|(_, node)| node.value())
            .collect::<Vec<_>>(),
    );
    activate(&ctx, &mut editor, "Apply");
    let document = editor.document().unwrap();
    let motion = &document.definition().integration().unwrap().behaviors[0];
    let crate::source::ProgramSetting::Literal(track_width) = &motion.settings["track_width"]
    else {
        panic!("Expected an applied manual track width");
    };
    assert!((track_width.parse::<f64>().unwrap() - 0.46).abs() < 1e-12);
    activate(&ctx, &mut editor, "Undo");
    assert_eq!(editor.document().unwrap().digest(), original);

    activate(&ctx, &mut editor, "Edit Maximum wheel speed");
    frame(&ctx, &mut editor, Some(egui::Event::Text("invalid".into())));
    let nodes = frame(&ctx, &mut editor, None);
    assert!(nodes.iter().any(|(_, node)| {
        node.value().or_else(|| node.label()) == Some("Enter a finite number.")
    }));
    assert!(!nodes.iter().any(|(_, node)| node.label() == Some("Apply")));
    for key in [egui::Key::Enter, egui::Key::Escape] {
        frame(
            &ctx,
            &mut editor,
            Some(egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }),
        );
        assert_eq!(editor.document().unwrap().digest(), original);
    }
    activate(&ctx, &mut editor, "Edit Maximum wheel speed");
    frame(
        &ctx,
        &mut editor,
        Some(egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        }),
    );
    frame(&ctx, &mut editor, Some(egui::Event::Text("21".into())));
    frame(
        &ctx,
        &mut editor,
        Some(egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }),
    );
    let updated = editor.document().unwrap();
    assert_eq!(
        updated.definition().integration().unwrap().behaviors[0].settings["maximum_wheel_speed"],
        crate::source::ProgramSetting::Literal("21".into())
    );
    activate(&ctx, &mut editor, "Undo");
    assert_eq!(editor.document().unwrap().digest(), original);
    activate(&ctx, &mut editor, "Edit Maximum wheel speed");
    activate(&ctx, &mut editor, "Use default");
    assert_ne!(editor.document().unwrap().digest(), original);
    let nodes = frame(&ctx, &mut editor, None);
    assert!(
        nodes
            .iter()
            .any(|(_, node)| node.value().or_else(|| node.label()) == Some("Rust default"))
    );
    assert!(
        nodes
            .iter()
            .any(|(_, node)| node.label() == Some("Settings changed"))
    );
    activate(&ctx, &mut editor, "Undo");
    assert_eq!(editor.document().unwrap().digest(), original);
    activate(&ctx, &mut editor, "Edit Maximum wheel speed");
    activate(&ctx, &mut editor, "Edit JSON");
    frame(&ctx, &mut editor, None);
    let nodes = frame(&ctx, &mut editor, None);
    assert!(
        nodes
            .iter()
            .any(|(_, node)| node.label().or_else(|| node.value()) == Some("JSON value"))
    );
    activate(&ctx, &mut editor, "Cancel");
    assert_eq!(editor.document().unwrap().digest(), original);

    activate(&ctx, &mut editor, "Edit Wheel radius");
    let nodes = frame(&ctx, &mut editor, None);
    assert!(
        nodes
            .iter()
            .any(|(_, node)| node.label() == Some("Wheel radius (mm)")
                || node.value() == Some("Wheel radius (mm)"))
    );
    assert!(nodes.iter().any(|(_, node)| node.value() == Some("70")));
    frame(
        &ctx,
        &mut editor,
        Some(egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        }),
    );
    frame(&ctx, &mut editor, Some(egui::Event::Text("72".into())));
    activate(&ctx, &mut editor, "Edit JSON");
    let nodes = frame(&ctx, &mut editor, None);
    assert!(
        nodes
            .iter()
            .any(|(_, node)| node.label() == Some("JSON value (m)")
                || node.value() == Some("JSON value (m)"))
    );
    assert!(nodes.iter().any(|(_, node)| node.value() == Some("0.072")));
    activate(&ctx, &mut editor, "Edit value");
    frame(&ctx, &mut editor, None);
    frame(
        &ctx,
        &mut editor,
        Some(egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }),
    );
    let document = editor.document().unwrap();
    let motion = &document.definition().integration().unwrap().behaviors[0];
    assert_eq!(
        motion.settings["wheel_radius"],
        crate::source::ProgramSetting::Literal("0.072".into())
    );
    assert!(editor.session.as_mut().unwrap().undo().unwrap());
    editor.refresh().unwrap();
    assert_eq!(editor.document().unwrap().digest(), original);
}

#[test]
fn repeated_drivers_show_occurrence_names_and_keep_stable_port_addresses() {
    let (_directory, mut editor) = fixture();
    let mut duplicate = editor.document().unwrap().definition().children()[0].clone();
    duplicate.id = InstanceId::new("spare_controls").unwrap();
    duplicate.label = Some("Right controls".into());
    editor
        .apply(&[
            crate::source::Edit::Rename {
                id: ObjectId::new("controls").unwrap(),
                label: "Left controls".into(),
            },
            crate::source::Edit::AddInclude(duplicate),
        ])
        .unwrap();
    let digest = editor.document().unwrap().digest();
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    activate(&ctx, &mut editor, "Develop");
    activate(&ctx, &mut editor, "Left controls");
    assert_eq!(editor.selected().unwrap().as_str(), "controls");
    activate(&ctx, &mut editor, "Right controls");
    assert_eq!(editor.selected().unwrap().as_str(), "spare_controls");

    use crate::workbench::system::connections::endpoint_label;
    for (address, label) in [
        ("controls.light.set", "Left controls · light.set"),
        ("spare_controls.light.set", "Right controls · light.set"),
        ("indicator.light.set", "indicator.light.set"),
    ] {
        let port = crate::source::PortReference::parse(address).unwrap();
        assert_eq!(endpoint_label(&editor, &port), label);
        assert_eq!(port.to_string(), address);
    }
    assert_eq!(editor.document().unwrap().digest(), digest);

    activate(&ctx, &mut editor, "Open Left controls in a new tab");
    crate::code_editor::poll(&mut editor);
    assert_eq!(editor.document().unwrap().kind(), Kind::Component);
    activate(&ctx, &mut editor, "Design");
    let component = editor.active.clone();
    let system = editor.parked_systems().next().unwrap().entry.clone();
    editor.request(crate::app::Intent::Open(system));
    let labels = frame(&ctx, &mut editor, None);
    for label in ["Go to Left controls tab", "Go to Right controls tab"] {
        assert!(
            labels.iter().any(|(_, node)| node.label() == Some(label)),
            "missing {label}"
        );
    }
    activate(&ctx, &mut editor, "Go to Right controls tab");
    assert_eq!(editor.active, component);
    assert_eq!(Activity::current(&editor), Activity::Design);
    assert_eq!(editor.document_tabs().len(), 2);
}

#[test]
fn hardware_shows_authored_host_resources_and_wires_without_changing_software_selection() {
    let (directory, initial) = fixture();
    drop(initial);
    let folder = directory.path();
    let component = folder.join("component/component.xml");
    let component_xml = std::fs::read_to_string(&component)
        .unwrap()
        .replace(
            r#"fuel_per_callback="1000000"/>"#,
            r#"fuel_per_callback="1000000"><hardware_requirement id="output" interface="signal" kind="gpio"/></driver>"#,
        )
        .replace("</component>", r#"<interface id="signal" kind="gpio"/></component>"#);
    std::fs::write(&component, component_xml).unwrap();
    let board = folder.join("board.xml");
    std::fs::write(
        &board,
        r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Bench board">
            <computing id="board" profile="phoxal.virtual.v1" os="linux" arch="aarch64"
                environment="jetson-linux" rust_target="aarch64-unknown-linux-gnu"/>
            <interface id="pin" kind="gpio" host="board"/>
            <interface id="spare" kind="gpio" host="board"/>
            <interface id="usb" kind="usb" role="host" host="board"/>
        </component>"#,
    )
    .unwrap();
    let system = folder.join("system.xml");
    let xml = std::fs::read_to_string(&system)
        .unwrap()
        .replace(
            r#"<host component="controls" computing="controller"/>"#,
            r#"<include id="bench" ownership="owned" path="board.xml"/>
               <host component="bench" computing="board"/>"#,
        )
        .replace(
            "</system>",
            r#"<wire id="bench_gpio_control_signal" from="bench.pin" to="controls.signal"/></system>"#,
        );
    std::fs::write(&system, xml).unwrap();
    let mut editor = Editor::testing(DocumentSession::open(system).unwrap());
    let original = editor.document().unwrap().digest();
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    frame(&ctx, &mut editor, None);
    activate(&ctx, &mut editor, "Develop");
    activate(&ctx, &mut editor, "Connection observe_button");
    activate(&ctx, &mut editor, "Table");
    let selection = editor.activity.develop.selection.clone();
    assert!(editor.activity.develop.table);

    activate(&ctx, &mut editor, "Hardware");
    assert_eq!(editor.activity.develop.page, Page::Hardware);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
    let nodes = loop {
        let nodes = frame(&ctx, &mut editor, None);
        if nodes.iter().any(|(_, node)| {
            node.label() == Some("Export GPIO requirements…") && !node.is_disabled()
        }) || std::time::Instant::now() >= until
        {
            break nodes;
        }
        std::thread::yield_now();
    };
    let has = |label| {
        nodes
            .iter()
            .any(|(_, node)| node.label().or_else(|| node.value()) == Some(label))
    };
    for label in [
        "System Host",
        "Physical target",
        "Operating system",
        "Linux",
        "Architecture",
        "ARM64",
        "Platform",
        "Jetson Linux",
        "Build details",
        "Open Host Component…",
        "Component interfaces",
        "Check compilation",
        "System resources",
        "Physical wiring",
        "Bench board",
        "bench_gpio_control_signal",
        "bench.pin",
        "controls.signal",
        "GPIO requirements",
        "controls/output",
        "bench/pin",
    ] {
        assert!(
            has(label),
            "missing {label} in Hardware: {:?}",
            nodes
                .iter()
                .filter_map(|(_, node)| node.label().or_else(|| node.value()))
                .collect::<Vec<_>>()
        );
    }
    assert!(!has("aarch64-unknown-linux-gnu"));
    activate(&ctx, &mut editor, "Build details");
    assert!(frame(&ctx, &mut editor, None).iter().any(|(_, node)| {
        node.label().or_else(|| node.value()) == Some("aarch64-unknown-linux-gnu")
    }));
    assert!(nodes.iter().any(|(_, node)| {
        node.label() == Some("Export GPIO requirements…") && !node.is_disabled()
    }));
    let bounds = |label| {
        nodes.iter().filter_map(move |(_, node)| {
            (node.label().or_else(|| node.value()) == Some(label))
                .then(|| node.bounds())
                .flatten()
        })
    };
    let cable = bounds("bench_gpio_control_signal").next().unwrap();
    let style = ctx.style_of(ctx.theme());
    let full_label_width = ctx.fonts_mut(|fonts| {
        fonts
            .layout_no_wrap(
                "bench_gpio_control_signal".into(),
                egui::TextStyle::Monospace.resolve(&style),
                theme::TEXT.color(),
            )
            .size()
            .x
    });
    assert!(cable.x1 - cable.x0 + 1. >= f64::from(full_label_width));
    let endpoint = bounds("bench.pin")
        .find(|port| port.x0 > cable.x0 && (port.y0 - cable.y0).abs() < 24.)
        .expect("address in the cable row");
    assert!(bounds("Bench board").any(|name| {
        (name.x0 - endpoint.x0).abs() <= 1. && name.y0 < endpoint.y0 && endpoint.y0 - name.y0 < 24.
    }));
    for label in ["Behaviors", "Drivers", "Hide Inspector", "Hide Browser"] {
        assert!(has(label), "missing persistent control {label}");
    }
    for label in ["Graph", "Table", "Add connection", "Play", "Stop"] {
        assert!(!has(label), "{label} belongs to a different view");
    }
    assert_eq!(editor.run.state.mode, crate::run::Mode::Stopped);
    assert!(!editor.run.preparing);

    activate(&ctx, &mut editor, "Software");
    let nodes = frame(&ctx, &mut editor, None);
    assert!(nodes.iter().any(|(_, node)| node.label() == Some("Graph")));
    assert!(
        !nodes
            .iter()
            .any(|(_, node)| node.value() == Some("System Host")
                || node.label() == Some("Check compilation"))
    );
    assert_eq!(editor.activity.develop.selection, selection);
    assert!(editor.activity.develop.table);
    assert_eq!(editor.selected().unwrap().as_str(), "observe_button");
    assert_eq!(editor.document().unwrap().digest(), original);
    assert!(!editor.source_dirty());

    activate(&ctx, &mut editor, "Hardware");
    // The interface inventory is below Host setup and virtualizes its rows.
    let scroll_to_interfaces = |editor: &mut Editor| {
        frame(
            &ctx,
            editor,
            Some(egui::Event::PointerMoved(egui::pos2(640., 580.))),
        );
        for _ in 0..10 {
            frame(
                &ctx,
                editor,
                Some(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    phase: egui::TouchPhase::Move,
                    delta: egui::vec2(0., -80.),
                    modifiers: egui::Modifiers::NONE,
                }),
            );
        }
    };
    scroll_to_interfaces(&mut editor);
    activate(&ctx, &mut editor, "Connect bench.spare");
    let draft = frame(&ctx, &mut editor, None);
    assert!(draft.iter().any(|(_, node)| {
        node.role() == egui::accesskit::Role::ComboBox && node.value() == Some("bench.spare")
    }));
    assert!(
        draft
            .iter()
            .any(|(_, node)| node.label() == Some("Connect") && node.is_disabled())
    );
    assert!(
        draft
            .iter()
            .any(|(_, node)| { node.label() == Some("Check compilation") && node.is_disabled() })
    );
    assert!(draft.iter().any(|(_, node)| {
        node.label() == Some("Export GPIO requirements…") && node.is_disabled()
    }));
    activate(&ctx, &mut editor, "Cancel");
    let restored = frame(&ctx, &mut editor, None);
    assert!(restored.iter().any(|(_, node)| {
        node.label() == Some("Check compilation")
            && node.is_disabled() != crate::linux_setup::supported()
    }));
    assert_eq!(editor.document().unwrap().digest(), original);

    scroll_to_interfaces(&mut editor);
    activate(&ctx, &mut editor, "Connect bench.usb");
    let no_peer = frame(&ctx, &mut editor, None);
    assert!(no_peer.iter().any(|(_, node)| {
        node.role() == egui::accesskit::Role::ComboBox
            && node.value() == Some("bench.usb")
            && !node.is_disabled()
    }));
    assert!(no_peer.iter().any(|(_, node)| {
        node.role() == egui::accesskit::Role::ComboBox
            && node.value() == Some("No compatible interface")
            && node.is_disabled()
    }));
    let field_bounds = |value: &str| {
        no_peer
            .iter()
            .find_map(|(_, node)| {
                (node.role() == egui::accesskit::Role::ComboBox && node.value() == Some(value))
                    .then(|| node.bounds())
                    .flatten()
            })
            .expect("visible cable endpoint")
    };
    let first = field_bounds("bench.usb");
    let second = field_bounds("No compatible interface");
    assert!(
        first.x1 < second.x0 && (first.y0 - second.y0).abs() <= 1.,
        "paired cable fields must share a top edge: {first:?} {second:?}"
    );
    assert!(no_peer.iter().any(|(_, node)| {
        node.label()
            .or_else(|| node.value())
            .is_some_and(|label| label.contains("a free USB device port"))
    }));
    activate(&ctx, &mut editor, "Cancel");
    assert_eq!(editor.document().unwrap().digest(), original);

    scroll_to_interfaces(&mut editor);
    activate(
        &ctx,
        &mut editor,
        "Edit cable bench_gpio_control_signal from bench.pin",
    );
    let connected = frame(&ctx, &mut editor, None);
    assert!(connected.iter().any(|(_, node)| {
        node.role() == egui::accesskit::Role::ComboBox && node.value() == Some("bench.pin")
    }));
    activate(&ctx, &mut editor, "Cancel");
    assert_eq!(editor.document().unwrap().digest(), original);
    activate(&ctx, &mut editor, "Edit cable bench_gpio_control_signal");
    editor
        .apply(&[crate::source::Edit::RenameRoot("Changed System".into())])
        .unwrap();
    let stale = frame(&ctx, &mut editor, None);
    assert!(
        stale
            .iter()
            .any(|(_, node)| { node.label() == Some("Disconnect") && node.is_disabled() })
    );
    assert!(stale.iter().any(|(_, node)| {
        node.label()
            .or_else(|| node.value())
            .is_some_and(|text| text.starts_with("The System source changed."))
    }));
    activate(&ctx, &mut editor, "Cancel");
    let unsaved = frame(&ctx, &mut editor, None);
    assert!(unsaved.iter().any(|(_, node)| {
        node.label() == Some("Export GPIO requirements…") && node.is_disabled()
    }));
    assert!(unsaved.iter().any(|(_, node)| {
        node.label().or_else(|| node.value()) == Some("Save the System changes before exporting.")
    }));
    activate(&ctx, &mut editor, "Undo");
    assert_eq!(editor.document().unwrap().digest(), original);

    activate(&ctx, &mut editor, "Edit cable bench_gpio_control_signal");
    let render_revision = editor.revision;
    editor.refresh().unwrap();
    assert_ne!(editor.revision, render_revision);
    assert_eq!(editor.document().unwrap().digest(), original);
    let nodes = frame(&ctx, &mut editor, None);
    assert!(
        nodes
            .iter()
            .any(|(_, node)| { node.label() == Some("Disconnect") && !node.is_disabled() }),
        "Refreshing the viewport must leave the unchanged cable draft usable."
    );
    activate(&ctx, &mut editor, "Disconnect");
    let updated = editor.document().unwrap();
    let crate::source::Definition::Assembly(system) = updated.definition() else {
        panic!("expected System")
    };
    assert!(system.physical_wires().is_empty());
    assert_eq!(system.integration.connections.len(), 2);
    activate(&ctx, &mut editor, "Undo");
    assert_eq!(editor.document().unwrap().digest(), original);

    activate(&ctx, &mut editor, "Edit cable bench_gpio_control_signal");
    let nodes = frame(&ctx, &mut editor, None);
    let (first, _) = nodes
        .iter()
        .find(|(_, node)| {
            node.role() == egui::accesskit::Role::ComboBox && node.value() == Some("bench.pin")
        })
        .expect("first cable endpoint chooser");
    frame(
        &ctx,
        &mut editor,
        Some(egui::Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                action: egui::accesskit::Action::Click,
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node: *first,
                data: None,
            },
        )),
    );
    activate(&ctx, &mut editor, "bench.spare · GPIO");
    let original_board = std::fs::read_to_string(&board).unwrap();
    let changed_board =
        original_board.replace(r#"<interface id="spare" kind="gpio" host="board"/>"#, "");
    assert_ne!(original_board, changed_board);
    std::fs::write(&board, changed_board).unwrap();
    activate(&ctx, &mut editor, "Apply");
    assert!(
        editor.error.as_ref().is_some_and(|error| {
            error.contains("Component interface bench.spare is unavailable.")
        }),
        "{:?}",
        editor.error
    );
    assert_eq!(editor.document().unwrap().digest(), original);
    assert!(!editor.source_dirty());
}

#[test]
#[ignore = "requires the managed Linux builder"]
fn hardware_check_reports_applied_source_requirements_and_freshness() {
    use std::{
        fs,
        time::{Duration, Instant},
    };

    let (directory, initial) = fixture();
    drop(initial);
    let component = directory.path().join("component/component.xml");
    let xml = fs::read_to_string(&component).unwrap();
    let physical = xml.replace(
        r#"label="Panel Host""#,
        r#"label="Panel Host" os="linux" arch="aarch64" environment="jetson-linux" rust_target="aarch64-unknown-linux-gnu""#,
    );
    assert_ne!(physical, xml);
    fs::write(&component, physical).unwrap();
    let manifest = directory.path().join("behaviors/indicator/Cargo.toml");
    let cargo = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, format!("{cargo}\n[package.metadata.phoxal.requirements.apt]\nruntime = [\"proof-runtime=2.0\"]\n")).unwrap();
    fs::write(
        manifest.with_file_name("build.rs"),
        r#"fn main() {
    assert_eq!(std::env::consts::OS, "linux");
    let interfaces = std::fs::read_dir("/sys/class/net").unwrap().count();
    assert_eq!(interfaces, 1);
    assert!(std::path::Path::new("/sys/class/net/lo").exists());
    println!("cargo::rerun-if-changed=build.rs");
}
"#,
    )
    .unwrap();
    let system = directory.path().join("system.xml");
    let original = fs::read(&system).unwrap();
    let mut editor = Editor::testing(DocumentSession::open(&system).unwrap());
    editor
        .apply(&[crate::source::Edit::RenameRoot("Applied hardware".into())])
        .unwrap();
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    frame(&ctx, &mut editor, None);
    activate(&ctx, &mut editor, "Develop");
    activate(&ctx, &mut editor, "Hardware");

    let wait_for = |editor: &mut Editor, expected: &str| {
        let deadline = Instant::now() + Duration::from_secs(90);
        loop {
            crate::software_check::poll(editor);
            let labels = frame(&ctx, editor, None)
                .into_iter()
                .filter_map(|(_, node)| node.label().or_else(|| node.value()).map(str::to_owned))
                .collect::<Vec<_>>();
            if labels.iter().any(|label| label == expected) {
                return labels;
            }
            assert!(
                Instant::now() < deadline,
                "Missing {expected}. Visible labels: {labels:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    activate(&ctx, &mut editor, "Check compilation");
    assert!(frame(&ctx, &mut editor, None).iter().any(|(_, node)| {
        node.label().or_else(|| node.value()) == Some("Checking compilation…")
    }));
    activate(&ctx, &mut editor, "Cancel check");
    assert!(frame(&ctx, &mut editor, None).iter().any(|(_, node)| {
        node.label().or_else(|| node.value()) == Some("Canceling compilation…")
    }));
    wait_for(&mut editor, "Compilation check canceled");
    activate(&ctx, &mut editor, "Check compilation");

    let collapsed = wait_for(&mut editor, "Application constructor checked");
    assert!(!collapsed.iter().any(|label| label == "proof-runtime=2.0"));
    crate::software_check::hardware::expire_rust_freshness(&mut editor);
    for refresh_started in [false, true] {
        if refresh_started {
            crate::software_check::poll(&mut editor);
        }
        assert!(
            frame(&ctx, &mut editor, None).iter().any(|(_, node)| {
                node.label().or_else(|| node.value()) == Some("Application constructor checked")
            }),
            "The last compilation result disappeared with refresh_started={refresh_started}"
        );
    }
    activate(&ctx, &mut editor, "Check details");
    let labels = wait_for(&mut editor, "proof-runtime=2.0");
    for label in [
        "Managed Linux",
        "controls/controller",
        "aarch64-unknown-linux-gnu",
    ] {
        assert!(
            labels.iter().any(|actual| actual == label),
            "Missing {label}: {labels:?}"
        );
    }
    assert_eq!(fs::read(&system).unwrap(), original);
    assert!(editor.source_dirty());
    assert_eq!(editor.run.state.mode, crate::run::Mode::Stopped);
    assert!(!editor.run.preparing);

    editor
        .apply(&[crate::source::Edit::RenameRoot("New hardware draft".into())])
        .unwrap();
    let outdated = wait_for(&mut editor, "Outdated");
    assert!(
        !outdated
            .iter()
            .any(|label| label == "Application constructor checked")
    );
    super::super::history(&mut editor, false);
    wait_for(&mut editor, "Application constructor checked");

    let manifest = directory
        .path()
        .join("component/driver/hardware/Cargo.toml");
    let marked = fs::read_to_string(&manifest).unwrap();
    let mut packages: toml_edit::DocumentMut = marked.parse().unwrap();
    packages["package"]["metadata"]["phoxal"]
        .as_table_like_mut()
        .unwrap()
        .remove("hardware")
        .unwrap();
    fs::write(&manifest, packages.to_string()).unwrap();
    wait_for(&mut editor, "Outdated");
    activate(&ctx, &mut editor, "Check compilation");
    let skipped = wait_for(&mut editor, "Package and connection checks passed");
    assert!(
        skipped.iter().any(|label| label
            == "Driver controls does not declare a hardware Provider in its Cargo manifest."),
        "{skipped:?}"
    );
    assert!(
        !skipped
            .iter()
            .any(|label| label == "Application constructor checked")
    );
    fs::write(&manifest, marked).unwrap();

    fs::write(
        directory.path().join("behaviors/indicator/src/lib.rs"),
        "compile_error!(\"changed hardware Behavior\");",
    )
    .unwrap();
    wait_for(&mut editor, "Outdated");
    activate(&ctx, &mut editor, "Check compilation");
    let failed = wait_for(&mut editor, "Compilation check failed");
    assert!(
        failed.iter().any(|label| label == "Compiler diagnostics"),
        "{failed:?}"
    );
    assert!(
        !failed
            .iter()
            .any(|label| label == "Application constructor checked")
    );
    assert_eq!(fs::read(&system).unwrap(), original);
}

#[test]
#[ignore = "requires the managed Linux builder"]
fn hardware_check_does_not_read_rust_inputs_outside_the_project_packages() {
    use std::{
        fs,
        time::{Duration, Instant},
    };

    let (directory, initial) = fixture();
    drop(initial);
    let component = directory.path().join("component/component.xml");
    let xml = fs::read_to_string(&component).unwrap();
    let physical = xml.replace(
        r#"label="Panel Host""#,
        r#"label="Panel Host" os="linux" arch="aarch64" environment="jetson-linux" rust_target="aarch64-unknown-linux-gnu""#,
    );
    assert_ne!(physical, xml);
    fs::write(&component, physical).unwrap();
    let external = directory.path().join("external-config.txt");
    fs::write(&external, "first version").unwrap();
    let behavior = directory.path().join("behaviors/indicator/src/lib.rs");
    let code = fs::read_to_string(&behavior).unwrap();
    fs::write(
        &behavior,
        format!("{code}\nconst _: &str = include_str!(\"../../../external-config.txt\");\n"),
    )
    .unwrap();
    let system = directory.path().join("system.xml");
    let mut editor = Editor::testing(DocumentSession::open(&system).unwrap());
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    frame(&ctx, &mut editor, None);
    activate(&ctx, &mut editor, "Develop");
    activate(&ctx, &mut editor, "Hardware");
    activate(&ctx, &mut editor, "Check compilation");

    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        crate::software_check::poll(&mut editor);
        let labels = frame(&ctx, &mut editor, None)
            .into_iter()
            .filter_map(|(_, node)| node.label().or_else(|| node.value()).map(str::to_owned))
            .collect::<Vec<_>>();
        if labels
            .iter()
            .any(|label| label == "Compilation check failed")
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "The undeclared input did not fail compilation: {labels:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    activate(&ctx, &mut editor, "Compiler diagnostics");
    let labels = frame(&ctx, &mut editor, None)
        .into_iter()
        .filter_map(|(_, node)| node.label().or_else(|| node.value()).map(str::to_owned))
        .collect::<Vec<_>>();
    assert!(
        labels
            .iter()
            .any(|label| label == "Compilation check failed"),
        "{labels:?}"
    );
    assert!(
        labels
            .iter()
            .any(|label| label.contains("external-config.txt")),
        "{labels:?}"
    );
}

#[test]
fn assemble_and_develop_follow_the_same_component_occurrence() {
    let (_directory, mut editor) = fixture();
    let original = editor.document().unwrap().digest();
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    frame(&ctx, &mut editor, None);
    activate(&ctx, &mut editor, "Button and indicator");
    assert!(crate::assembly_ui::inspecting_occurrence(&editor));
    activate(&ctx, &mut editor, "Develop");
    let driver = Selection::Node(NodeKey::Driver(vec![InstanceId::new("controls").unwrap()]));
    assert_eq!(editor.activity.develop.selection, driver);
    let nodes = frame(&ctx, &mut editor, None);
    let validate = nodes
        .iter()
        .find(|(_, node)| node.label() == Some("Validate"))
        .unwrap();
    assert!(
        !validate.1.is_disabled(),
        "Clean Design inspection blocks Validate"
    );
    assert!(!crate::assembly_ui::inspecting_occurrence(&editor));
    activate(&ctx, &mut editor, "Composition");
    assert!(editor.selected().is_none());
    activate(&ctx, &mut editor, "Button and indicator");
    activate(&ctx, &mut editor, "Assemble");
    assert_eq!(editor.selected().unwrap().as_str(), "controls");
    assert!(crate::assembly_ui::inspecting_occurrence(&editor));

    let nodes = frame(&ctx, &mut editor, None);
    let (field, _) = nodes
        .iter()
        .find(|(_, node)| {
            node.role() == egui::accesskit::Role::TextInput
                && node.value() == Some("Button and indicator")
        })
        .expect("The Design occurrence name field");
    frame(
        &ctx,
        &mut editor,
        Some(egui::Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                action: egui::accesskit::Action::Focus,
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node: *field,
                data: None,
            },
        )),
    );
    frame(&ctx, &mut editor, Some(egui::Event::Text("-draft".into())));
    assert!(crate::assembly_ui::has_changes(&editor));
    activate(&ctx, &mut editor, "Develop");
    assert_eq!(editor.activity.develop.selection, driver);
    assert!(crate::assembly_ui::inspecting_occurrence(&editor));
    assert!(crate::assembly_ui::has_changes(&editor));
    activate(&ctx, &mut editor, "Assemble");
    assert!(frame(&ctx, &mut editor, None).iter().any(|(_, node)| {
        node.role() == egui::accesskit::Role::TextInput
            && node.value().is_some_and(|name| name.contains("-draft"))
    }));
    assert_eq!(editor.document().unwrap().digest(), original);
    assert!(!editor.source_dirty());
}

#[test]
fn a_composite_keeps_its_driver_paths_separate_across_workspace_changes() {
    let (directory, initial) = fixture();
    drop(initial);
    let folder = directory.path();
    let uid = phoxal::model::identity::DefinitionUid::from_bytes([74; 16]).unwrap();
    std::fs::write(
        folder.join("pair.component.xml"),
        format!(
            r#"<component schema="1" uid="{uid}" version="0.1.0" name="Pair">
<include id="first" ownership="owned" path="component/component.xml"/>
<include id="second" ownership="owned" path="component/component.xml"/>
</component>"#
        ),
    )
    .unwrap();
    let system = folder.join("system.xml");
    let source = std::fs::read_to_string(&system).unwrap().replace(
        "</system>",
        r#"<include id="pair" ownership="owned" path="pair.component.xml"/></system>"#,
    );
    std::fs::write(&system, &source).unwrap();
    let mut editor = Editor::testing(DocumentSession::open(system).unwrap());
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    frame(&ctx, &mut editor, None);
    activate(&ctx, &mut editor, "pair");
    activate(&ctx, &mut editor, "Develop");
    assert_eq!(
        editor.activity.develop.selection,
        Selection::Component(InstanceId::new("pair").unwrap())
    );
    let doc = editor.document().unwrap();
    let composition = Composition::read(&mut editor, &doc);
    let nested = composition
        .nodes
        .iter()
        .find(|n| n.display_title() == "pair / second")
        .unwrap();
    assert_eq!(nested.detail(), "Button and indicator");
    assert_eq!(nested.subtitle, "Driver · Button and indicator");
    activate(&ctx, &mut editor, "Inspect Driver pair / second");
    activate(&ctx, &mut editor, "Assemble");
    assert_eq!(editor.selected().unwrap().as_str(), "pair");
    activate(&ctx, &mut editor, "Develop");
    assert_eq!(
        editor.activity.develop.selection,
        Selection::Node(NodeKey::Driver(vec![
            InstanceId::new("pair").unwrap(),
            InstanceId::new("second").unwrap(),
        ]))
    );
    assert_eq!(editor.document().unwrap().source(), source);
    assert!(!editor.source_dirty());
}

#[test]
fn browser_and_graph_show_driver_occurrence_names_and_disambiguate_repeated_behaviors() {
    let (directory, mut editor) = fixture();
    let system = directory.path().join("system.xml").canonicalize().unwrap();
    let document = editor.document().unwrap();
    let behavior = directory.path().join("behaviors/indicator/behavior.xml");
    editor
        .attach_behavior(system, document.digest(), behavior)
        .unwrap();
    let mut duplicate = document.definition().children()[0].clone();
    duplicate.id = InstanceId::new("backup-controls").unwrap();
    duplicate.label = Some("Backup controls".into());
    duplicate.pose.position[0] += 0.3;
    let driver = NodeKey::Driver(vec![duplicate.id.clone()]);
    editor
        .apply(&[crate::source::Edit::AddInclude(duplicate)])
        .unwrap();

    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    frame(&ctx, &mut editor, None);
    activate(&ctx, &mut editor, "Develop");
    let nodes = frame(&ctx, &mut editor, None);
    for label in [
        "indicator · Indicator",
        "indicator-2 · Indicator",
        "Button and indicator",
        "Backup controls",
        "indicator · Indicator · Behavior",
        "indicator-2 · Indicator · Behavior",
        "Button and indicator · Driver",
        "Backup controls · Driver · Button and indicator",
    ] {
        assert_eq!(
            nodes
                .iter()
                .filter(|(_, node)| node.label() == Some(label))
                .count(),
            1,
            "expected one selectable occurrence for {label}"
        );
    }
    activate(&ctx, &mut editor, "indicator-2 · Indicator");
    assert_eq!(
        editor.activity.develop.selection,
        Selection::Node(NodeKey::Behavior(ObjectId::new("indicator-2").unwrap()))
    );
    activate(&ctx, &mut editor, "Backup controls");
    assert_eq!(editor.activity.develop.selection, Selection::Node(driver));
}

#[test]
fn graph_labels_two_unlabeled_copies_of_the_same_driver_by_occurrence() {
    let (_directory, mut editor) = fixture();
    let mut copy = editor.document().unwrap().definition().children()[0].clone();
    copy.id = InstanceId::new("spare_controls").unwrap();
    copy.label = None;
    copy.pose.position[0] += 0.3;
    editor
        .apply(&[crate::source::Edit::AddInclude(copy)])
        .unwrap();
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    activate(&ctx, &mut editor, "Develop");
    for (label, occurrence) in [
        ("controls · Driver", "controls"),
        ("spare_controls · Driver", "spare_controls"),
    ] {
        activate(&ctx, &mut editor, label);
        assert_eq!(editor.selected().unwrap().as_str(), occurrence);
    }
}

#[test]
fn add_controller_opens_its_source_and_save_keeps_it_with_the_system() {
    let (dir, mut editor) = fixture();
    let owner = editor.active.clone().unwrap();
    let before = std::fs::read_to_string(&owner).unwrap();
    let ctx = crate::ui_qualification::context();
    activate(&ctx, &mut editor, "Develop");
    activate(&ctx, &mut editor, "Table");
    activate(&ctx, &mut editor, "Add Controller");
    assert_eq!(std::fs::read_to_string(&owner).unwrap(), before);
    assert!(!editor.source_dirty());
    activate(&ctx, &mut editor, "Create Controller");
    assert_eq!(editor.active.as_ref(), Some(&owner));
    assert!(
        !frame(&ctx, &mut editor, None)
            .iter()
            .any(|(_, node)| node.label() == Some("Open Code"))
    );
    activate(&ctx, &mut editor, "Software");
    assert!(editor.activity.develop.table);
    assert!(!editor.activity.source_shown);
    activate(&ctx, &mut editor, "Controller code");
    crate::code_editor::poll(&mut editor);
    assert!(editor.activity.source_shown);
    activate(&ctx, &mut editor, "Hardware");
    assert_eq!(editor.activity.develop.page, Page::Hardware);
    assert!(!editor.activity.source_shown);
    activate(&ctx, &mut editor, "Software");
    assert!(editor.activity.develop.table);
    activate(&ctx, &mut editor, "Open Code");
    crate::code_editor::poll(&mut editor);
    assert!(editor.activity.source_shown);
    let source = dir
        .path()
        .join("controller/src/lib.rs")
        .canonicalize()
        .unwrap();
    assert!(
        editor
            .session
            .as_ref()
            .unwrap()
            .rust_buffers()
            .contains_key(&source)
    );
    assert_eq!(std::fs::read_to_string(&owner).unwrap(), before);
    assert!(editor.dirty());
    let session = editor.session.as_mut().unwrap();
    assert!(session.add_rust_controller().is_err());
    let authored = std::fs::read_to_string(&source).unwrap() + "\n// Authored controller logic.\n";
    session.edit_rust_file(&source, authored.clone()).unwrap();
    session.save().unwrap();
    assert!(session.undo().unwrap());
    assert!(
        session
            .root()
            .definition()
            .integration()
            .unwrap()
            .controller
            .is_none()
    );
    session.add_rust_controller().unwrap();
    session.save().unwrap();
    assert_eq!(std::fs::read_to_string(&source).unwrap(), authored);
    let reopened = DocumentSession::open(owner).unwrap();
    assert!(
        reopened
            .root()
            .definition()
            .integration()
            .unwrap()
            .controller_program()
            .is_some()
    );
}

#[test]
fn add_controller_preserves_an_existing_unattached_package() {
    let (dir, mut editor) = fixture();
    let package = dir.path().join("controller");
    std::fs::create_dir(&package).unwrap();
    let manifest = package.join("Cargo.toml");
    std::fs::write(&manifest, "[package]\nname = \"existing\"\n").unwrap();
    let session = editor.session.as_mut().unwrap();
    let previous = session.root().digest();
    assert!(session.add_rust_controller().is_err());
    assert_eq!(session.root().digest(), previous);
    assert_eq!(
        std::fs::read_to_string(manifest).unwrap(),
        "[package]\nname = \"existing\"\n"
    );
    assert!(!package.join("src").exists());
}
