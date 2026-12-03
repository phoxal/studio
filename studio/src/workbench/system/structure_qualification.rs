use super::*;
use std::{collections::BTreeMap, path::PathBuf};

fn fixture(name: &str) -> (tempfile::TempDir, Editor) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/fixtures/workbench/structure")
        .join(name);
    let directory = tempfile::tempdir().unwrap();
    for file in ["system.xml", "mechanism.xml", "module.xml", "empty.xml"] {
        std::fs::copy(
            path.parent().unwrap().join(file),
            directory.path().join(file),
        )
        .unwrap();
    }
    let editor = Editor::testing(
        crate::documents::DocumentSession::open(directory.path().join(name)).unwrap(),
    );
    assert!(
        editor.document().unwrap().is_valid(),
        "{:?}",
        editor.document().unwrap().issues()
    );
    (directory, editor)
}
fn frame(
    ctx: &egui::Context,
    editor: &mut Editor,
    events: Vec<egui::Event>,
) -> BTreeMap<String, egui::accesskit::Node> {
    let output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                ctx.data(|data| data.get_temp(egui::Id::new("structure-test-size")))
                    .unwrap_or(egui::vec2(1440., 900.)),
            )),
            focused: true,
            events,
            ..Default::default()
        },
        |ui| {
            crate::ui::modal::begin(ui.ctx());
            crate::workbench::show(ui.ctx(), editor, &mut bevy_egui::EguiClipboard::default());
        },
    );
    let nodes = output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .flat_map(|(_, n)| {
            [n.label(), n.value()]
                .into_iter()
                .flatten()
                .map(|text| (text.to_owned(), n.clone()))
        })
        .fold(
            BTreeMap::<String, egui::accesskit::Node>::new(),
            |mut nodes, (label, node)| {
                // AccessKit update order is not layout order. Prefer the Structure row
                // when the viewport header repeats the same object name.
                let left =
                    |node: &egui::accesskit::Node| node.bounds().map_or(f64::MAX, |rect| rect.x0);
                match nodes.get_mut(&label) {
                    Some(current) if left(&node) < left(current) => *current = node,
                    Some(_) => {}
                    None => {
                        nodes.insert(label, node);
                    }
                }
                nodes
            },
        );
    output.drop_without_applying_deltas();
    nodes
}
fn context() -> egui::Context {
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    ctx
}
fn set_test_width(ctx: &egui::Context, width: f32) {
    let height = if width <= 1024. { 640. } else { 900. };
    ctx.data_mut(|data| {
        data.insert_temp(
            egui::Id::new("structure-test-size"),
            egui::vec2(width, height),
        );
    });
}
fn sidebar_bounds(ctx: &egui::Context) -> egui::Rect {
    let panel = egui::AreaState::load(ctx, egui::Id::new("design-browser-overlay"))
        .unwrap()
        .rect();
    assert!(
        (223.5..=248.5).contains(&panel.width()),
        "Expected an anchored Browser; got {panel:?}"
    );
    panel
}
fn assert_horizontal_containment(sidebar: egui::Rect, label: &str, node: &egui::accesskit::Node) {
    let bounds = node.bounds().unwrap();
    assert!(
        bounds.x0 >= f64::from(sidebar.left()) - 0.5
            && bounds.x1 <= f64::from(sidebar.right()) + 0.5,
        "{label} lies outside Structure {sidebar:?}: {bounds:?}"
    );
}
fn click(ctx: &egui::Context, editor: &mut Editor, name: &str, button: egui::PointerButton) {
    frame(ctx, editor, vec![]);
    let nodes = frame(ctx, editor, vec![]);
    let rect = nodes
        .get(name)
        .unwrap_or_else(|| panic!("missing {name}: {:?}", nodes.keys()))
        .bounds()
        .unwrap();
    let pos = egui::pos2(
        ((rect.x0 + rect.x1) / 2.) as f32,
        ((rect.y0 + rect.y1) / 2.) as f32,
    );
    for pressed in [true, false] {
        frame(
            ctx,
            editor,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
}

#[test]
fn design_overlays_keep_selection_and_frame_it_in_the_clear_canvas() {
    use egui::PointerButton::Primary;

    let (_fixture, mut editor) = fixture("mechanism.xml");
    let ctx = context();
    click(&ctx, &mut editor, "Housing", Primary);
    for width in [1440., 1024.] {
        set_test_width(&ctx, width);
        frame(&ctx, &mut editor, vec![]);
        let nodes = frame(&ctx, &mut editor, vec![]);
        let browser = sidebar_bounds(&ctx);
        let inspector = ui::panels::object_rect(&ctx).unwrap();
        let visible = crate::workbench::design_overlay::frame_rect(&editor);
        assert!(editor.canvas.contains_rect(browser));
        assert!(editor.canvas.contains_rect(inspector));
        assert!(browser.height() < editor.canvas.height());
        assert!(inspector.height() < editor.canvas.height());
        assert!(visible.left() > browser.right());
        assert!(visible.right() < inspector.left());
        assert!(nodes.contains_key("Hide Inspector"));
        crate::viewport::fit(&mut editor);
        let housing = crate::viewport::bodies(&editor)
            .into_iter()
            .find(|body| body.address.object.as_str() == "housing")
            .unwrap();
        let at = crate::workbench::spatial::project(
            &editor,
            bevy::math::DVec3::from_array(housing.pose.position),
        )
        .unwrap();
        assert!(
            visible.contains(at),
            "{at:?} is obscured by the overlay panels"
        );
    }

    set_test_width(&ctx, 900.);
    frame(&ctx, &mut editor, vec![]);
    let panels = editor.activity.design_overlay.shown;
    assert!(panels.palette && !panels.browser);
    click(&ctx, &mut editor, "Show Component Browser", Primary);
    frame(&ctx, &mut editor, vec![]);
    let panels = editor.activity.design_overlay.shown;
    assert!(panels.browser && !panels.palette);
    set_test_width(&ctx, 1440.);
    frame(&ctx, &mut editor, vec![]);
    let panels = editor.activity.design_overlay.shown;
    assert!(panels.browser && panels.palette);

    click(&ctx, &mut editor, "Hide Inspector", Primary);
    assert!(frame(&ctx, &mut editor, vec![]).contains_key("Show Inspector"));
    assert!(ui::panels::object_rect(&ctx).is_none());
    assert_eq!(editor.selected().unwrap().as_str(), "housing");
    click(&ctx, &mut editor, "Show Inspector", Primary);
    frame(&ctx, &mut editor, vec![]);
    assert!(ui::panels::object_rect(&ctx).is_some());
}

#[test]
fn reopening_the_inspector_moves_occluded_geometry_without_resetting_the_camera() {
    use egui::PointerButton::Primary;

    let (_fixture, mut editor) = fixture("mechanism.xml");
    let ctx = context();
    set_test_width(&ctx, 1280.);
    frame(&ctx, &mut editor, vec![]);
    editor.view.axis(2, 1.);
    editor.view.distance = 1.5;
    editor.view.pivot = [0.; 3];
    let initial_view = editor.view.clone();
    let source = editor.document().unwrap().digest();

    click(&ctx, &mut editor, "Housing", Primary);
    frame(&ctx, &mut editor, vec![]);
    assert!(editor.view == initial_view, "clear geometry moved");
    let inspector = ui::panels::object_rect(&ctx).unwrap();
    let housing = crate::viewport::bodies(&editor)
        .into_iter()
        .find(|body| body.address.object.as_str() == "housing")
        .unwrap();
    let bounds = crate::viewport::projected_bounds(&editor, &housing).unwrap();
    editor
        .view
        .pan(inspector.center() - bounds.center(), editor.canvas.height());
    let panned_view = editor.view.clone();
    frame(&ctx, &mut editor, vec![]);
    let obscured = crate::viewport::projected_bounds(&editor, &housing).unwrap();
    assert!(inspector.intersects(obscured));
    assert!(editor.view == panned_view, "an open panel undid manual pan");

    click(&ctx, &mut editor, "Hide Inspector", Primary);
    frame(&ctx, &mut editor, vec![]);
    assert!(
        editor.view == panned_view,
        "closing the panel moved the camera"
    );
    click(&ctx, &mut editor, "Show Inspector", Primary);
    frame(&ctx, &mut editor, vec![]);
    let bounds = crate::viewport::projected_bounds(&editor, &housing).unwrap();
    let clear = crate::workbench::design_overlay::frame_rect(&editor);
    assert!(clear.contains_rect(bounds), "{bounds:?} outside {clear:?}");
    assert_eq!(editor.view.distance, panned_view.distance);
    assert_eq!(editor.view.yaw, panned_view.yaw);
    assert_eq!(editor.view.pitch, panned_view.pitch);
    assert_eq!(editor.view.roll, panned_view.roll);
    assert!(editor.view.orthographic);
    assert_eq!(editor.selected().unwrap().as_str(), "housing");
    assert_eq!(editor.document().unwrap().digest(), source);
    assert!(!editor.source_dirty());
}

#[test]
fn empty_structure_keeps_joint_discovery_and_optional_behavior_at_narrow_widths() {
    for width in [1024., 1200., 1440.] {
        let (_fixture, mut editor) = fixture("empty.xml");
        let source = editor.document().unwrap().digest();
        let ctx = context();
        set_test_width(&ctx, width);
        frame(&ctx, &mut editor, vec![]);
        let nodes = frame(&ctx, &mut editor, vec![]);
        let sidebar = sidebar_bounds(&ctx);
        for name in [
            "Component Browser",
            "Solids",
            "Joints",
            "Add to Solids",
            "Add to Joints",
        ] {
            let node = nodes.get(name).unwrap_or_else(|| panic!("missing {name}"));
            assert_horizontal_containment(sidebar, name, node);
        }
        assert!(!nodes.contains_key("Included Components"));
        assert!(!nodes.contains_key("Add two local Solids."));
        click(
            &ctx,
            &mut editor,
            "Add to Joints",
            egui::PointerButton::Primary,
        );
        let nodes = frame(&ctx, &mut editor, vec![]);
        assert!(nodes["Connect two Solids…"].is_disabled());
        assert_eq!(editor.document().unwrap().digest(), source);
    }
}

#[test]
fn connection_menus_reach_picking_only_when_two_parts_exist() {
    use egui::PointerButton::Primary;

    let (_folder, mut editor) = fixture("empty.xml");
    let ctx = context();
    let escape = || egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    click(&ctx, &mut editor, "Mechanics", Primary);
    for count in 0..=2 {
        let nodes = frame(&ctx, &mut editor, vec![]);
        let instruction = match count {
            0 => "Add two local Solids.",
            1 => "Add one more local Solid.",
            _ => "Use + to connect two Solids.",
        };
        assert!(!nodes.contains_key(instruction));
        assert_eq!(nodes["Joint"].is_disabled(), count < 2);
        if count == 2 {
            click(&ctx, &mut editor, "Joint", Primary);
            assert!(editor.construction.connect_pick.is_some());
            frame(&ctx, &mut editor, vec![escape()]);
            assert!(editor.construction.connect_pick.is_none());
            click(&ctx, &mut editor, "Add to Joints", Primary);
            assert!(!frame(&ctx, &mut editor, vec![])["Connect two Solids…"].is_disabled());
        } else {
            frame(&ctx, &mut editor, vec![escape()]);
            assert!(editor.construction.connect_pick.is_none());
            let mut solid = crate::construction::new_solid(crate::source::Geometry::Box([0.1; 3]));
            solid.pose.position[0] = f64::from(count) * 0.2;
            let primary = crate::source::Primary::Body(solid.id.clone());
            let mut edits = vec![Edit::AddSolid(solid)];
            if count == 0 {
                edits.push(Edit::SetPrimary(primary));
            }
            editor.apply(&edits).unwrap();
        }
    }
}

#[test]
fn selected_joint_exposes_endpoints_and_independent_features_in_the_viewport() {
    for width in [1320., 1440.] {
        let (_fixture, mut editor) = fixture("mechanism.xml");
        let ctx = context();
        let original = editor.document().unwrap().digest();
        set_test_width(&ctx, width);
        frame(&ctx, &mut editor, vec![]);
        click(&ctx, &mut editor, "Hinge", egui::PointerButton::Primary);
        click(
            &ctx,
            &mut editor,
            "Toggle details for housing",
            egui::PointerButton::Primary,
        );
        click(
            &ctx,
            &mut editor,
            "Toggle details for arm",
            egui::PointerButton::Primary,
        );
        let nodes = frame(&ctx, &mut editor, vec![]);
        let sidebar = sidebar_bounds(&ctx);
        assert_eq!(editor.selected().unwrap().as_str(), "hinge");
        assert_eq!(
            nodes["Hinge"].description(),
            Some("Rotational · Housing ↔ Arm")
        );
        assert!(nodes.contains_key("Rotational Joint"));
        for name in [
            "Cell",
            "Controller",
            "Status light",
            "Actuation",
            "Encoder",
            "Brake",
        ] {
            let node = nodes
                .get(name)
                .unwrap_or_else(|| panic!("missing owned row {name}"));
            assert_horizontal_containment(sidebar, name, node);
        }
        assert!(nodes.contains_key("Mounts"));
        assert!(!nodes["Add to Mounts"].is_disabled());
        assert_horizontal_containment(sidebar, "Add to Mounts", &nodes["Add to Mounts"]);
        assert!(!nodes.contains_key("Connections") && !nodes.contains_key("Attachments"));
        assert!(!crate::mechanism_edit::has_draft(&editor));
        assert!(!crate::integration_ui::has_draft(&editor));
        assert_eq!(editor.document().unwrap().digest(), original);
    }
}

#[test]
fn contextual_rename_and_duplicate_preserve_ids_relationships_and_one_undo() {
    let (directory, mut editor) = fixture("mechanism.xml");
    let ctx = context();
    let source = editor.document().unwrap().digest();
    frame(&ctx, &mut editor, vec![]);
    click(&ctx, &mut editor, "Housing", egui::PointerButton::Secondary);
    let nodes = frame(&ctx, &mut editor, vec![]);
    assert!(
        nodes["Duplicate"].is_disabled(),
        "capabilities cannot be silently omitted from a Solid copy"
    );
    click(&ctx, &mut editor, "Rename…", egui::PointerButton::Primary);
    let nodes = frame(&ctx, &mut editor, vec![]);
    assert!(nodes.contains_key("Object name"));
    assert_eq!(editor.document().unwrap().digest(), source);
    frame(
        &ctx,
        &mut editor,
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    crate::assembly_ui::rename_object(&mut editor, &ObjectId::new("housing").unwrap());
    frame(&ctx, &mut editor, vec![]);
    click(
        &ctx,
        &mut editor,
        "Object name",
        egui::PointerButton::Primary,
    );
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
            egui::Event::Text("Enclosure".into()),
        ],
    );
    assert_eq!(editor.document().unwrap().digest(), source);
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
    let doc = editor.document().unwrap();
    assert_eq!(
        doc.object_name(&ObjectId::new("housing").unwrap()),
        "Enclosure"
    );
    let Definition::Assembly(c) = doc.definition() else {
        panic!()
    };
    assert_eq!(c.joints[0].a.as_str(), "housing");
    crate::workbench::history(&mut editor, false);
    assert_eq!(editor.document().unwrap().digest(), source);

    editor
        .execute(crate::app::Intent::Open(
            directory.path().join("system.xml"),
        ))
        .unwrap();
    let source = editor.document().unwrap().digest();
    let id = ObjectId::new("sensor").unwrap();
    duplicate(&mut editor, &id).unwrap();
    let doc = editor.document().unwrap();
    assert_eq!(doc.definition().children().len(), 3);
    assert_eq!(
        doc.definition().children()[1].reference,
        doc.definition().children()[2].reference
    );
    assert_eq!(doc.definition().integration().unwrap().attachments.len(), 1);
    crate::workbench::history(&mut editor, false);
    assert_eq!(editor.document().unwrap().digest(), source);
}

#[test]
fn attachments_have_one_canonical_structure_row_with_both_readable_endpoints() {
    let (_fixture, mut editor) = fixture("system.xml");
    let source = editor.document().unwrap().digest();
    let ctx = context();
    frame(&ctx, &mut editor, vec![]);
    let nodes = frame(&ctx, &mut editor, vec![]);
    assert!(!nodes.contains_key("Sensor attachment"));
    assert!(nodes["Components"].bounds().unwrap().y0 < nodes["Connections"].bounds().unwrap().y0);
    click(
        &ctx,
        &mut editor,
        "Connections",
        egui::PointerButton::Primary,
    );
    let output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1440., 900.),
            )),
            focused: true,
            ..Default::default()
        },
        |ui| {
            crate::workbench::show(
                ui.ctx(),
                &mut editor,
                &mut bevy_egui::EguiClipboard::default(),
            )
        },
    );
    let nodes = &output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes;
    let rows = nodes
        .iter()
        .filter(|(_, n)| {
            n.label() == Some("Sensor attachment") && n.bounds().is_some_and(|b| b.x0 < 280.)
        })
        .collect::<Vec<_>>();
    assert_eq!(
        rows.len(),
        1,
        "Attachment must appear once, outside the endpoint branches"
    );
    let description = rows[0].1.description().unwrap();
    assert!(
        description.contains("Housing") && description.contains("Sensor module"),
        "{description}"
    );
    assert!(nodes.iter().any(|(_, n)| n.label() == Some("Connections")));
    output.drop_without_applying_deltas();
    click(
        &ctx,
        &mut editor,
        "Sensor attachment",
        egui::PointerButton::Primary,
    );
    assert_eq!(editor.selected().unwrap().as_str(), "sensor_attachment");
    assert_eq!(editor.document().unwrap().digest(), source);
}

#[test]
fn inline_rename_keeps_the_row_icon_metadata_and_surrounding_geometry() {
    for (id, name) in [("housing", "Housing"), ("hinge", "Hinge")] {
        let (_fixture, mut editor) = fixture("mechanism.xml");
        let ctx = context();
        frame(&ctx, &mut editor, vec![]);
        click(&ctx, &mut editor, name, egui::PointerButton::Primary);
        for _ in 0..24 {
            frame(&ctx, &mut editor, vec![]);
        }
        let before = frame(&ctx, &mut editor, vec![]);
        let original = editor.document().unwrap().digest();
        let id = ObjectId::new(id).unwrap();
        super::super::object_editor::begin_rename(&mut editor, &id);
        for _ in 0..2 {
            frame(&ctx, &mut editor, vec![]);
        }
        let editing = frame(&ctx, &mut editor, vec![]);
        for label in ["Housing", "Arm", "Hinge", "Solids", "Joints"] {
            assert_eq!(
                editing[label].bounds(),
                before[label].bounds(),
                "{label} must not move when {name} is renamed"
            );
        }
        let row = editing[name].bounds().unwrap();
        let field = editing["Object name"].bounds().unwrap();
        assert!(
            field.x0 >= row.x0 + 26.
                && field.x1 <= row.x1
                && field.y0 >= row.y0
                && field.y1 <= row.y1,
            "Only the name is editable: field {field:?}, row {row:?}"
        );
        assert!(
            field.y1 - field.y0 <= 22.,
            "Tree names must not use form padding"
        );
        assert_eq!(editor.document().unwrap().digest(), original);
        // Like a native tree rename, the current name starts selected.
        frame(
            &ctx,
            &mut editor,
            vec![egui::Event::Text("Renamed part".into())],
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
        assert_eq!(editor.document().unwrap().object_name(&id), "Renamed part");
        crate::workbench::history(&mut editor, false);
        assert_eq!(editor.document().unwrap().digest(), original);
    }
}

#[test]
fn owners_keep_compact_previews_and_reveal_capability_names_only_when_requested() {
    for width in [1050., 1200., 1440.] {
        let (_fixture, mut editor) = fixture("mechanism.xml");
        let original = editor.document().unwrap().digest();
        let ctx = context();
        set_test_width(&ctx, width);
        for _ in 0..2 {
            frame(&ctx, &mut editor, vec![]);
        }
        let nodes = frame(&ctx, &mut editor, vec![]);
        let sidebar = sidebar_bounds(&ctx);
        assert_horizontal_containment(sidebar, "Capabilities", &nodes["Capabilities"]);
        assert!(
            !nodes.contains_key("Controller") && !nodes.contains_key("Actuation"),
            "Solid and Joint capability rows start collapsed"
        );
        assert!(
            !nodes.contains_key("Power") && !nodes.contains_key("Materials"),
            "Power and Materials must not occupy independent Structure sections"
        );
        for owner in ["housing", "arm", "hinge"] {
            let label = format!("Toggle details for {owner}");
            assert_horizontal_containment(sidebar, &label, &nodes[&label]);
        }
        for (label, node) in &nodes {
            if label.contains(" on Housing")
                || label.contains(" on Hinge")
                || label == "Cell · Battery"
            {
                assert_horizontal_containment(sidebar, label, node);
            }
        }
        click(
            &ctx,
            &mut editor,
            "Cell · Battery",
            egui::PointerButton::Primary,
        );
        let nodes = frame(&ctx, &mut editor, vec![]);
        assert_eq!(editor.selected().unwrap().as_str(), "cell");
        assert!(
            nodes.contains_key("Cell") && nodes.contains_key("Controller"),
            "Viewport/preview selection reveals the owning collection"
        );
        click(
            &ctx,
            &mut editor,
            "Actuation on Hinge",
            egui::PointerButton::Primary,
        );
        let nodes = frame(&ctx, &mut editor, vec![]);
        assert_eq!(
            crate::mechanism_edit::editing(&editor).unwrap().as_str(),
            "hinge"
        );
        assert!(
            nodes.contains_key("Enable Actuation"),
            "The specific Joint section must open"
        );
        assert_eq!(editor.document().unwrap().digest(), original);
    }
}

#[test]
fn accepting_an_unchanged_readable_capability_name_does_not_author_source() {
    let (_fixture, mut editor) = fixture("mechanism.xml");
    let original = editor.document().unwrap().digest();
    let ctx = context();
    let id = ObjectId::new("cell").unwrap();
    super::super::object_editor::begin_rename(&mut editor, &id);
    for _ in 0..3 {
        frame(&ctx, &mut editor, vec![]);
    }
    let nodes = frame(&ctx, &mut editor, vec![]);
    assert_eq!(nodes["Object name"].value(), Some("Cell"));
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
    assert_eq!(editor.document().unwrap().digest(), original);
    assert!(!editor.dirty());
}

#[test]
fn scrolled_capabilities_keep_owner_context_and_return_without_changing_selection() {
    for width in [1320., 1380., 1440.] {
        let (directory, _) = fixture("mechanism.xml");
        let path = directory.path().join("mechanism.xml");
        let source = std::fs::read_to_string(&path).unwrap();
        let probes = (0..48).map(|i| format!(r#"<imu id="probe_{i:02}" body="housing" model="ideal" position="0 0 0" period_ns="2000000" freshness_ns="6000000" power_w="0.01"/>"#)).collect::<String>();
        std::fs::write(
            &path,
            source.replace("</component>", &(probes + "</component>")),
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(&path).unwrap());
        let original = editor.document().unwrap().digest();
        let camera = editor.view.clone();
        let ctx = context();
        set_test_width(&ctx, width);
        ctx.style_mut_of(ctx.theme(), |style| {
            style.animation_time = 0.;
            style.scroll_animation.duration = egui::Rangef::new(0., 0.);
        });
        for _ in 0..3 {
            frame(&ctx, &mut editor, vec![]);
        }
        editor.select(ObjectId::new("probe_43").unwrap());
        for _ in 0..5 {
            frame(&ctx, &mut editor, vec![]);
        }
        let nodes = frame(&ctx, &mut editor, vec![]);
        let sidebar = sidebar_bounds(&ctx);
        assert!(
            nodes.contains_key("Structure context: Solids › Housing › IMUs"),
            "Missing breadcrumb: {:?}, IMUs {:?}, Probe43 {:?}, search {:?}",
            nodes
                .keys()
                .filter(|k| k.starts_with("Structure context"))
                .collect::<Vec<_>>(),
            nodes.get("IMUs").and_then(|n| n.bounds()),
            nodes.get("Probe 43").and_then(|n| n.bounds()),
            nodes
                .get("Search Component Browser")
                .and_then(|n| n.bounds())
        );
        for name in ["Scroll to Solids", "Scroll to Housing", "Scroll to IMUs"] {
            assert_horizontal_containment(sidebar, name, &nodes[name]);
        }
        click(
            &ctx,
            &mut editor,
            "Scroll to Housing",
            egui::PointerButton::Primary,
        );
        for _ in 0..5 {
            frame(&ctx, &mut editor, vec![]);
        }
        let nodes = frame(&ctx, &mut editor, vec![]);
        assert!(
            !nodes.contains_key("Scroll to Housing"),
            "The original owner header should be visible again"
        );
        assert_eq!(editor.selected().unwrap().as_str(), "probe_43");
        assert_eq!(editor.document().unwrap().digest(), original);
        assert!(editor.view == camera);
        click(
            &ctx,
            &mut editor,
            "Toggle details for housing",
            egui::PointerButton::Primary,
        );
        for _ in 0..3 {
            frame(&ctx, &mut editor, vec![]);
        }
        let nodes = frame(&ctx, &mut editor, vec![]);
        assert!(
            !nodes.keys().any(|k| k.starts_with("Structure context:")),
            "A collapsed owner must not retain context"
        );
        assert!(!nodes.contains_key("Included Components"));
        assert!(!nodes.contains_key("Components"));
    }
}
