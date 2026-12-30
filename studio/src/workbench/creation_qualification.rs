//! Creation exercises the real form, source owner and independent root admission.
use super::*;
fn frame(
    ctx: &egui::Context,
    editor: &mut Editor,
    events: Vec<egui::Event>,
) -> Vec<(egui::accesskit::NodeId, egui::accesskit::Node)> {
    let output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280., 720.),
            )),
            focused: true,
            events,
            ..Default::default()
        },
        |ui| show(ui.ctx(), editor, &mut bevy_egui::EguiClipboard::default()),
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
fn click(ctx: &egui::Context, editor: &mut Editor, at: egui::Pos2) {
    for pressed in [true, false] {
        frame(
            ctx,
            editor,
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
}
fn button(
    nodes: &[(egui::accesskit::NodeId, egui::accesskit::Node)],
    label: &str,
) -> (egui::Pos2, bool) {
    let node = &nodes
        .iter()
        .filter(|(_, n)| {
            matches!(
                n.role(),
                egui::accesskit::Role::Button
                    | egui::accesskit::Role::MenuItem
                    | egui::accesskit::Role::Tab
            ) && n.label() == Some(label)
        })
        .max_by_key(|(_, n)| !n.is_disabled())
        .unwrap_or_else(|| panic!("Missing {label}"))
        .1;
    let bounds = node.bounds().unwrap();
    (
        egui::pos2(
            ((bounds.x0 + bounds.x1) / 2.) as f32,
            ((bounds.y0 + bounds.y1) / 2.) as f32,
        ),
        node.is_disabled(),
    )
}
fn editor(directory: &std::path::Path) -> Editor {
    let mut session = crate::documents::DocumentSession::create(
        directory,
        Kind::System,
        phoxal::model::identity::DefinitionUid::from_bytes([189; 16]).unwrap(),
        "Original",
    )
    .unwrap();
    session.save().unwrap();
    let mut editor = Editor::testing(session);
    editor.execute(Intent::Close).unwrap();
    editor
}
#[test]
fn creation_popup_keyboard_navigation_stays_out_of_recent_work() {
    let directory = tempfile::tempdir().unwrap();
    let mut editor = editor(directory.path());
    editor
        .preferences
        .recents
        .push(directory.path().join("system.xml"));
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    frame(&ctx, &mut editor, vec![]);
    let nodes = frame(&ctx, &mut editor, vec![]);
    click(&ctx, &mut editor, button(&nodes, "New Document…").0);
    for _ in 0..3 {
        frame(&ctx, &mut editor, vec![]);
    }
    let key = |key| {
        vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]
    };
    for expected in ["Component", "Scene"] {
        let nodes = frame(&ctx, &mut editor, key(egui::Key::ArrowDown));
        let focused = ctx.memory(|memory| memory.focused().map(|id| id.accesskit_id()));
        assert!(
            nodes
                .iter()
                .any(|(id, node)| Some(*id) == focused && node.label() == Some(expected))
        );
    }
    frame(&ctx, &mut editor, vec![]);
    frame(&ctx, &mut editor, key(egui::Key::Enter));
    let document = editor.document().unwrap();
    assert_eq!(document.kind(), Kind::Scene);
    assert_eq!(
        document.header().name,
        "Untitled Scene",
        "Enter must open a new draft from the menu"
    );
    assert_ne!(editor.active, Some(directory.path().join("system.xml")));
    assert!(editor.pending.is_none());
}
#[test]
fn start_empty_opens_an_editable_room_without_a_document_picker() {
    let directory = tempfile::tempdir().unwrap();
    let mut editor = editor(directory.path());
    let ctx = crate::ui_qualification::context();
    frame(&ctx, &mut editor, vec![]);
    let nodes = frame(&ctx, &mut editor, vec![]);
    click(&ctx, &mut editor, button(&nodes, "Start empty").0);
    assert!(editor.untitled());
    assert_eq!(editor.document().unwrap().kind(), Kind::Scenario);
    assert!(
        editor
            .document()
            .unwrap()
            .definition()
            .children()
            .is_empty()
    );
    assert!(crate::workbench::activity::setup_active(&editor));
}

#[test]
fn creation_opens_each_independent_empty_editor_from_only_name_and_location() {
    let directory = tempfile::tempdir().unwrap();
    let mut editor = editor(directory.path());
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    frame(&ctx, &mut editor, vec![]);
    for (kind, label) in [(Kind::System, "System"), (Kind::Scene, "Scene")] {
        editor.begin_create(kind);
        assert!(
            editor.picker.is_none(),
            "choosing a type opens its form before any native picker"
        );
        frame(&ctx, &mut editor, vec![]);
        let nodes = frame(&ctx, &mut editor, vec![]);
        assert!(button(&nodes, &format!("Create {label}")).1);
        assert!(ctx.text_edit_focused());
        let name = format!("Review {label}");
        frame(&ctx, &mut editor, vec![egui::Event::Text(name.clone())]);
        let nodes = frame(&ctx, &mut editor, vec![]);
        let location = nodes
            .iter()
            .find(|(_, n)| {
                n.role() == egui::accesskit::Role::TextInput && n.value() == Some("~/phoxal")
            })
            .unwrap()
            .1
            .bounds()
            .unwrap();
        click(
            &ctx,
            &mut editor,
            egui::pos2(
                (location.x0 + 20.) as f32,
                ((location.y0 + location.y1) / 2.) as f32,
            ),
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
                egui::Event::Text(directory.path().display().to_string()),
            ],
        );
        let destination = editor.new_root.as_ref().unwrap().destination().unwrap();
        assert_eq!(
            destination,
            directory
                .path()
                .join(format!("review-{}", label.to_lowercase()))
        );
        assert!(
            !destination.exists(),
            "draft fields never create source or folders"
        );
        let nodes = frame(&ctx, &mut editor, vec![]);
        let (at, disabled) = button(&nodes, &format!("Create {label}"));
        assert!(!disabled);
        click(&ctx, &mut editor, at);
        assert!(
            editor.new_root.is_none(),
            "{:?}",
            editor.new_root.as_ref().and_then(|f| f.error.as_ref())
        );
        assert_eq!(editor.document().unwrap().kind(), kind);
        assert_eq!(editor.document().unwrap().header().name, name);
        assert_eq!(
            editor.active.as_ref().unwrap(),
            &destination.join(kind.entry()).canonicalize().unwrap()
        );
        assert!(
            editor
                .document()
                .unwrap()
                .definition()
                .children()
                .is_empty()
        );
        assert!(
            editor
                .document()
                .unwrap()
                .definition()
                .integration()
                .is_none_or(|i| i.driver.is_none() && i.assignments.is_empty())
        );
        assert!(editor.run.state.prepared.is_none());
        assert!(!destination.join("Cargo.toml").exists());
        assert!(!destination.join(".gitignore").exists());
        assert!(!destination.join(".gitattributes").exists());
        if kind != Kind::Scene {
            assert!(!destination.join("scene.xml").exists());
        }
        let nodes = frame(&ctx, &mut editor, vec![]);
        if kind != Kind::Scene {
            assert!(!nodes.iter().any(|(_, n)| n.label() == Some("Play")));
        }
        editor.execute(Intent::Close).unwrap();
    }
}
#[test]
fn return_saves_the_room_from_either_field_and_retains_an_invalid_destination() {
    for parent_field in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let mut editor = editor(directory.path());
        let ctx = crate::ui_qualification::context();
        editor.new_document(Kind::Scenario);
        editor.save_work().unwrap();
        let new = editor.new_root.as_mut().unwrap();
        new.parent_location = directory.path().display().to_string();
        new.update_location();
        let press = |editor: &mut Editor, key| {
            for pressed in [true, false] {
                frame(
                    &ctx,
                    editor,
                    vec![egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
        };
        for _ in 0..3 {
            frame(&ctx, &mut editor, vec![]);
        }
        let name = "Desk test";
        frame(&ctx, &mut editor, vec![egui::Event::Text(name.into())]);
        assert_eq!(editor.new_root.as_ref().unwrap().name, name);
        let destination = editor.new_root.as_ref().unwrap().destination().unwrap();
        if parent_field {
            press(&mut editor, egui::Key::Tab);
            press(&mut editor, egui::Key::Tab);
        }
        let field = ctx.memory(|m| m.focused()).unwrap();
        let nodes = frame(&ctx, &mut editor, vec![]);
        assert!(nodes.iter().any(|(id, node)| *id == field.accesskit_id()
            && node.value()
                == Some(if parent_field {
                    directory.path().to_str().unwrap()
                } else {
                    name
                })));
        std::fs::create_dir(&destination).unwrap();
        press(&mut editor, egui::Key::Enter);
        assert!(editor.untitled() && editor.new_root.is_some());
        assert_eq!(ctx.memory(|m| m.focused()), Some(field));
        assert!(std::fs::read_dir(&destination).unwrap().next().is_none());
        std::fs::remove_dir(&destination).unwrap();
        press(&mut editor, egui::Key::Enter);
        assert!(!editor.untitled());
        assert!(editor.new_root.is_none());
        let saved = destination.join("scenario.xml").canonicalize().unwrap();
        assert_eq!(editor.active.as_deref(), Some(saved.as_path()));
    }
}

#[test]
fn creation_cancel_and_failed_destination_preserve_source_and_form_drafts() {
    let directory = tempfile::tempdir().unwrap();
    let mut editor = editor(directory.path());
    let original = std::fs::read_to_string(directory.path().join("system.xml")).unwrap();
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    frame(&ctx, &mut editor, vec![]);
    editor.begin_create(Kind::System);
    let new = editor.new_root.as_mut().unwrap();
    new.name = "Cancelled part".into();
    new.parent_location = directory.path().display().to_string();
    new.update_location();
    let destination = new.destination().unwrap();
    frame(&ctx, &mut editor, vec![]);
    let nodes = frame(&ctx, &mut editor, vec![]);
    click(&ctx, &mut editor, button(&nodes, "Cancel").0);
    assert!(editor.new_root.is_none());
    assert!(!destination.exists());
    editor.begin_create(Kind::System);
    let new = editor.new_root.as_mut().unwrap();
    new.name = "..".into();
    new.parent_location = directory.path().display().to_string();
    new.update_location();
    assert!(new.destination().is_err());
    new.name = "Occupied".into();
    new.update_location();
    let occupied = new.destination().unwrap();
    std::fs::create_dir(&occupied).unwrap();
    let existing = occupied.join("scene.xml");
    std::fs::write(&existing, "keep existing data").unwrap();
    frame(&ctx, &mut editor, vec![]);
    let nodes = frame(&ctx, &mut editor, vec![]);
    click(&ctx, &mut editor, button(&nodes, "Create System").0);
    let new = editor.new_root.as_ref().unwrap();
    assert_eq!(new.name, "Occupied");
    assert!(new.destination().is_err());
    assert!(editor.session.is_none());
    assert_eq!(
        std::fs::read_to_string(existing).unwrap(),
        "keep existing data"
    );
    assert_eq!(
        std::fs::read_to_string(directory.path().join("system.xml")).unwrap(),
        original
    );
}

#[test]
fn empty_component_entry_yields_to_placement_and_has_no_dead_back_action() {
    let directory = tempfile::tempdir().unwrap();
    let mut session = crate::documents::DocumentSession::create(
        directory.path(),
        Kind::Component,
        phoxal::model::identity::DefinitionUid::from_bytes([188; 16]).unwrap(),
        "First part",
    )
    .unwrap();
    session.save().unwrap();
    let mut editor = Editor::testing(session);
    let digest = editor.document().unwrap().digest();
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    frame(&ctx, &mut editor, vec![]);
    let nodes = frame(&ctx, &mut editor, vec![]);
    assert!(
        !nodes.iter().any(|(_, n)| n.label() == Some("Back")),
        "an independent root has no fake back destination"
    );
    click(&ctx, &mut editor, button(&nodes, "Solid").0);
    let nodes = frame(&ctx, &mut editor, vec![]);
    click(&ctx, &mut editor, button(&nodes, "Box").0);
    let nodes = frame(&ctx, &mut editor, vec![]);
    assert!(editor.construction.placing.is_some());
    assert!(
        !nodes
            .iter()
            .any(|(_, n)| n.label() == Some("Start with a shape or mesh")),
        "the introductory controls must not intercept placement"
    );
    assert_eq!(editor.document().unwrap().digest(), digest);
    let center = editor.canvas.center();
    click(&ctx, &mut editor, center);
    assert_eq!(editor.document().unwrap().digest(), digest);
    crate::ui_qualification::click(&ctx, &mut editor, "Create Box");
    assert_ne!(editor.document().unwrap().digest(), digest);
    assert!(editor.construction.placing.is_none());
    assert!(
        matches!(editor.document().unwrap().definition(),Definition::Assembly(c) if c.solids.len()==1)
    );
    crate::construction::cancel(&mut editor);
    history(&mut editor, false);
    assert_eq!(
        editor.document().unwrap().digest(),
        digest,
        "placement remains one source Undo"
    );
}

#[test]
fn component_introduction_dismissal_is_local_and_does_not_hide_construction_or_change_source() {
    let directory = tempfile::tempdir().unwrap();
    let mut session = crate::documents::DocumentSession::create(
        directory.path(),
        Kind::Component,
        phoxal::model::identity::DefinitionUid::from_bytes([187; 16]).unwrap(),
        "Dismiss review",
    )
    .unwrap();
    session.save().unwrap();
    let mut editor = Editor::testing(session);
    let digest = editor.document().unwrap().digest();
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    frame(&ctx, &mut editor, vec![]);
    let nodes = frame(&ctx, &mut editor, vec![]);
    assert!(
        nodes
            .iter()
            .any(|(_, n)| n.role() == egui::accesskit::Role::Button && n.label() == Some("View"))
    );
    click(
        &ctx,
        &mut editor,
        button(&nodes, "Dismiss getting started").0,
    );
    let nodes = frame(&ctx, &mut editor, vec![]);
    assert!(!nodes.iter().any(|(_, n)| n.label() == Some("Add Solid")));
    assert!(
        !nodes
            .iter()
            .any(|(_, n)| n.label() == Some("Start with a shape or mesh"))
    );
    assert_eq!(editor.document().unwrap().digest(), digest);
    click(&ctx, &mut editor, button(&nodes, "Add to Solids").0);
    let nodes = frame(&ctx, &mut editor, vec![]);
    assert!(
        !button(&nodes, "Box").1,
        "ordinary construction stays available after dismissal"
    );
    assert_eq!(editor.document().unwrap().digest(), digest);
}

#[test]
fn in_context_creation_numbers_names_without_a_dialog_and_finishes_as_one_edit() {
    use crate::ui_qualification::{click, context, frame};

    let folder = tempfile::tempdir().unwrap();
    let owner = folder.path().join("system.xml");
    std::fs::write(
        &owner,
        r#"<system schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Assembly">
          <include id="mount" label="component 1" ownership="owned" path="mount.xml"/>
          <include id="support" label="Existing support" ownership="owned" path="support.xml"/>
          <primary child="mount"/>
        </system>"#,
    )
    .unwrap();
    for (path, name, uid) in [
        ("mount.xml", "Mount", [190; 16]),
        ("support.xml", "Component 2", [191; 16]),
    ] {
        let uid = phoxal::model::identity::DefinitionUid::from_bytes(uid).unwrap();
        std::fs::write(
            folder.path().join(path),
            format!(r#"<component schema="1" uid="{uid}" name="{name}"/>"#),
        )
        .unwrap();
    }
    let original = std::fs::read(&owner).unwrap();
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(&owner).unwrap());
    let digest = editor.document().unwrap().digest();
    let ctx = context();
    let begin = |editor: &mut Editor| {
        click(&ctx, editor, "Add to Components");
        click(&ctx, editor, "Create Component…");
        let labels = frame(&ctx, editor, vec![]);
        assert!(labels.contains_key("Finish Component"));
        assert!(!labels.contains_key("New Component name"));
        editor.active.clone().unwrap()
    };
    let cancelled = begin(&mut editor);
    assert_eq!(editor.document().unwrap().header().name, "Component 3");
    click(&ctx, &mut editor, "Cancel design");
    assert_eq!(editor.document().unwrap().digest(), digest);
    assert!(!cancelled.parent().unwrap().exists());
    assert!(!editor.session.as_ref().unwrap().has_undo());

    let child = begin(&mut editor);
    assert_eq!(child, cancelled);
    assert_eq!(editor.document().unwrap().header().name, "Component 3");
    editor
        .apply(&[Edit::RenameRoot("Base frame".into())])
        .unwrap();
    click(&ctx, &mut editor, "Finish Component");
    let id = editor.selected().unwrap().clone();
    assert_eq!(id.as_str(), "component-3");
    assert_eq!(editor.document().unwrap().object_name(&id), "Base frame");
    assert_eq!(std::fs::read(&owner).unwrap(), original);
    assert!(!child.exists());

    super::history(&mut editor, false);
    assert_eq!(editor.document().unwrap().digest(), digest);
    assert!(!editor.session.as_ref().unwrap().has_undo());
    super::history(&mut editor, true);
    assert_eq!(editor.document().unwrap().object_name(&id), "Base frame");
    editor.save().unwrap();
    let next = begin(&mut editor);
    assert_eq!(editor.document().unwrap().header().name, "Component 4");
    click(&ctx, &mut editor, "Cancel design");
    assert!(!next.exists());

    let mut reopened = crate::documents::DocumentSession::open(folder.path()).unwrap();
    let resolved = reopened.resolve().unwrap();
    resolved.require_valid().unwrap();
    assert_eq!(
        resolved.definitions[&child].document.header().name,
        "Base frame"
    );
    assert_eq!(reopened.root().object_name(&id), "Base frame");
}

#[test]
fn create_scenario_from_system_selects_the_saved_primary_without_changing_it() {
    let directory = tempfile::tempdir().unwrap();
    let mut editor = editor(directory.path());
    let system = crate::setup::starter::instantiate(directory.path())
        .unwrap()
        .with_file_name("system.xml");
    let original = crate::resolution::read_source(&system).unwrap();
    editor.execute(Intent::Open(system.clone())).unwrap();
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    frame(&ctx, &mut editor, vec![]);
    let nodes = frame(&ctx, &mut editor, vec![]);
    click(&ctx, &mut editor, button(&nodes, "Place in a room").0);
    let draft = editor.session.as_ref().unwrap();
    assert!(editor.untitled());
    assert_eq!(draft.root().kind(), Kind::Scenario);
    assert_eq!(draft.root().definition().children().len(), 1);
    let target = directory.path().join("scenarios/verify");
    editor
        .first_save(&target, "Check original".into(), true, false)
        .unwrap();
    let resolved = editor.resolved.as_ref().unwrap();
    resolved.require_valid().unwrap();
    let [subject] = resolved.root().definition().children() else {
        panic!("expected one placed System")
    };
    assert!(matches!(
        subject.reference,
        crate::source::Reference::External(_)
    ));
    assert_eq!(
        subject.expected_uid.as_ref(),
        original.header().uid.as_ref()
    );
    assert_eq!(
        resolved.world.as_ref().unwrap().primary.as_ref(),
        Some(&subject.id)
    );
    assert_eq!(
        crate::resolution::read_source(&system).unwrap().digest(),
        original.digest()
    );
}
