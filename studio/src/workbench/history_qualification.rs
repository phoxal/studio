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
                egui::vec2(1440., 900.),
            )),
            focused: true,
            time: Some(ctx.input(|i| i.time) + 1. / 60.),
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
fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}
fn disabled(nodes: &[(egui::accesskit::NodeId, egui::accesskit::Node)], label: &str) -> bool {
    nodes
        .iter()
        .find(|(_, n)| n.label() == Some(label))
        .unwrap_or_else(|| panic!("Missing {label}"))
        .1
        .is_disabled()
}

#[test]
fn recovering_source_frames_restored_geometry_and_keeps_field_drafts() {
    let folder = tempfile::tempdir().unwrap();
    let mut session = crate::documents::DocumentSession::create(
        folder.path(),
        Kind::Component,
        phoxal::model::identity::DefinitionUid::from_bytes([185; 16]).unwrap(),
        "Recovery framing",
    )
    .unwrap();
    session.save().unwrap();
    let path = session.entry.clone();
    let mut editor = Editor::testing(session);
    let mut solid = crate::construction::new_solid(crate::source::Geometry::Box([0.1; 3]));
    solid.pose.position = [3., 2., 0.05];
    let draft = DraftKey {
        object: Some(solid.id.clone()),
        field: "construction.size0@mm".into(),
    };
    editor.apply(&[Edit::AddSolid(solid)]).unwrap();
    editor
        .session
        .as_mut()
        .unwrap()
        .set_draft(&path, draft.clone(), "180".into())
        .unwrap();
    editor.persist_recovery().unwrap();
    drop(editor);

    let mut editor = Editor::testing(crate::documents::DocumentSession::open(&path).unwrap());
    editor.recovery = Recovery::load(&path).unwrap();
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    frame(&ctx, &mut editor, vec![]);
    assert_ne!(editor.view.pivot, [3., 2., 0.05]);
    let nodes = frame(&ctx, &mut editor, vec![]);
    let target = nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Recover"))
        .unwrap()
        .0;
    frame(
        &ctx,
        &mut editor,
        vec![egui::Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                action: egui::accesskit::Action::Click,
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node: target,
                data: None,
            },
        )],
    );
    assert!(editor.recovery.is_none());
    assert!(editor.error.is_none());
    let restored = crate::viewport::bodies(&editor).into_iter().next().unwrap();
    assert_eq!(restored.pose.position, [3., 2., 0.05]);
    let bounds = crate::viewport::projected_bounds(&editor, &restored).unwrap();
    let clear = crate::workbench::design_overlay::frame_rect(&editor);
    assert!(
        bounds.is_positive() && clear.contains_rect(bounds),
        "{bounds:?} outside {clear:?}"
    );
    assert_eq!(
        editor.session.as_ref().unwrap().files()[&path].drafts[&draft],
        "180"
    );
}

#[test]
fn history_availability_and_button_shortcuts_preserve_text_undo_and_source_ownership() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("component.xml");
    std::fs::write(&path,format!(r#"<component schema="1" uid="{}" name="History"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/></component>"#,phoxal::model::identity::DefinitionUid::from_bytes([184;16]).unwrap())).unwrap();
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
    let original = editor.document().unwrap().source().to_owned();
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    frame(&ctx, &mut editor, vec![]);
    let nodes = frame(&ctx, &mut editor, vec![]);
    assert!(disabled(&nodes, "Undo"));
    assert!(disabled(&nodes, "Redo"));
    let body = ObjectId::new("body").unwrap();
    editor
        .apply(&[Edit::Rename {
            id: body.clone(),
            label: "Changed".into(),
        }])
        .unwrap();
    let changed = editor.document().unwrap().source().to_owned();
    let nodes = frame(&ctx, &mut editor, vec![]);
    assert!(!disabled(&nodes, "Undo"));
    assert!(disabled(&nodes, "Redo"));
    history(&mut editor, false);
    let nodes = frame(&ctx, &mut editor, vec![]);
    assert!(disabled(&nodes, "Undo"));
    assert!(!disabled(&nodes, "Redo"));
    let header = nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Search"))
        .unwrap()
        .0;
    frame(
        &ctx,
        &mut editor,
        vec![egui::Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                action: egui::accesskit::Action::Focus,
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node: header,
                data: None,
            },
        )],
    );
    assert_eq!(ctx.memory(|m| m.focused()).unwrap().accesskit_id(), header);
    editor.native_actions.push(UiAction::Redo);
    frame(
        &ctx,
        &mut editor,
        vec![key(
            egui::Key::Z,
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        )],
    );
    assert_eq!(editor.document().unwrap().source(), changed);
    // The non-AppKit route must also work while a button owns keyboard focus.
    frame(
        &ctx,
        &mut editor,
        vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
    );
    assert_eq!(editor.document().unwrap().source(), original);
    editor
        .apply(&[Edit::Rename {
            id: body.clone(),
            label: "Name field".into(),
        }])
        .unwrap();
    let changed = editor.document().unwrap().source().to_owned();
    let Definition::Assembly(c) = editor.document().unwrap().definition().clone() else {
        panic!()
    };
    crate::construction::open_solid(&mut editor, c.solids[0].clone());
    frame(&ctx, &mut editor, vec![]);
    let nodes = frame(&ctx, &mut editor, vec![]);
    let field_node = &nodes
        .iter()
        .find(|(_, n)| {
            n.role() == egui::accesskit::Role::TextInput && n.value() == Some("Name field")
        })
        .unwrap()
        .1;
    assert!(
        field_node.labelled_by().iter().any(|label| nodes
            .iter()
            .any(|(id, node)| id == label && node.value() == Some("Name"))),
        "the editable value needs its persistent Name label"
    );
    let field = field_node.bounds().unwrap();
    let at = egui::pos2(
        ((field.x0 + field.x1) / 2.) as f32,
        ((field.y0 + field.y1) / 2.) as f32,
    );
    for pressed in [true, false] {
        frame(
            &ctx,
            &mut editor,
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
    assert!(ctx.text_edit_focused());
    frame(&ctx, &mut editor, vec![egui::Event::Text(" draft".into())]);
    assert!(crate::construction::has_draft(&editor));
    editor.native_actions.push(UiAction::Undo);
    frame(
        &ctx,
        &mut editor,
        vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
    );
    assert_eq!(
        editor.document().unwrap().source(),
        changed,
        "text undo must not consume source history"
    );
    assert!(!crate::construction::has_draft(&editor));
}

#[test]
fn structure_add_accessible_names_identify_the_owner_group_and_preserve_menu_actions() {
    for (kind, groups) in [
        (
            Kind::Component,
            vec![("Solids", "Box"), ("Components", "From File…")],
        ),
        (Kind::System, vec![("Components", "From File…")]),
        (
            Kind::Scene,
            vec![("Participants", "From File…"), ("Participants", "Box")],
        ),
    ] {
        let folder = tempfile::tempdir().unwrap();
        let mut session = crate::documents::DocumentSession::create(
            folder.path(),
            kind,
            phoxal::model::identity::DefinitionUid::from_bytes([185; 16]).unwrap(),
            "Accessible root",
        )
        .unwrap();
        session.save().unwrap();
        let mut editor = Editor::testing(session);
        let before = editor.document().unwrap().source().to_owned();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        frame(&ctx, &mut editor, vec![]);
        for (group, action) in groups {
            let nodes = frame(&ctx, &mut editor, vec![]);
            let (target, node) = nodes
                .iter()
                .find(|(_, n)| n.label() == Some(format!("Add to {group}").as_str()))
                .unwrap_or_else(|| panic!("Missing named Add control for {kind:?}/{group}"));
            assert_eq!(node.role(), egui::accesskit::Role::Button);
            assert!(!node.is_disabled());
            // Traverse real focus and open the same menu without clicking a glyph.
            let mut visited = Vec::new();
            for _ in 0..40 {
                if let Some(id) = ctx.memory(|m| m.focused()) {
                    visited.push(
                        nodes
                            .iter()
                            .find(|(node_id, _)| id.accesskit_id() == *node_id)
                            .and_then(|(_, node)| node.label()),
                    );
                }
                if ctx
                    .memory(|m| m.focused())
                    .is_some_and(|id| id.accesskit_id() == *target)
                {
                    break;
                }
                frame(
                    &ctx,
                    &mut editor,
                    vec![key(egui::Key::Tab, egui::Modifiers::NONE)],
                );
            }
            assert!(
                ctx.memory(|m| m.focused())
                    .is_some_and(|id| id.accesskit_id() == *target),
                "Keyboard focus did not reach {kind:?}/{group}: {visited:?}"
            );
            frame(
                &ctx,
                &mut editor,
                vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
            );
            let nodes = frame(&ctx, &mut editor, vec![]);
            assert!(
                nodes.iter().any(|(_, n)| n.label() == Some(action)),
                "{kind:?}/{group} must open its actual contextual Add menu"
            );
            frame(
                &ctx,
                &mut editor,
                vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
            );
            assert_eq!(editor.document().unwrap().source(), before);
            assert!(editor.new_root.is_none());
        }
    }
}

#[test]
fn native_copy_copies_selected_welcome_text_without_an_editable_field() {
    let directory = tempfile::tempdir().unwrap();
    let mut session = crate::documents::DocumentSession::create(
        directory.path(),
        Kind::System,
        phoxal::model::identity::DefinitionUid::from_bytes([185; 16]).unwrap(),
        "Copy review",
    )
    .unwrap();
    session.save().unwrap();
    let mut editor = Editor::testing(session);
    editor.execute(Intent::Close).unwrap();
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    let mut clipboard = bevy_egui::EguiClipboard::default();
    let mut draw = |editor: &mut Editor, events| {
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1440., 900.),
                )),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| show(ui.ctx(), editor, &mut clipboard),
        )
    };
    draw(&mut editor, vec![]).drop_without_applying_deltas();
    let output = draw(&mut editor, vec![]);
    let text = "Opened documents appear here.";
    let bounds = output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some(text) || n.value() == Some(text))
        .unwrap()
        .1
        .bounds()
        .unwrap();
    output.drop_without_applying_deltas();
    let start = egui::pos2(bounds.x0 as f32, ((bounds.y0 + bounds.y1) / 2.) as f32);
    let end = egui::pos2(bounds.x1 as f32, start.y);
    let pointer = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    draw(
        &mut editor,
        vec![egui::Event::PointerMoved(start), pointer(start, true)],
    )
    .drop_without_applying_deltas();
    draw(&mut editor, vec![egui::Event::PointerMoved(end)]).drop_without_applying_deltas();
    draw(&mut editor, vec![pointer(end, false)]).drop_without_applying_deltas();
    assert!(
        !ctx.text_edit_focused(),
        "read-only label selection must not require an editable field"
    );
    assert!(
        ctx.plugin::<egui::text_selection::LabelSelectionState>()
            .lock()
            .has_selection()
    );
    editor.native_actions.push(UiAction::Copy);
    let output = draw(
        &mut editor,
        vec![key(egui::Key::C, egui::Modifiers::COMMAND)],
    );
    let copied: Vec<_> = output
        .platform_output
        .commands
        .iter()
        .filter_map(|command| {
            if let egui::OutputCommand::CopyText(text) = command {
                Some(text.as_str())
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        copied,
        [text],
        "native Copy must reach read-only text selection exactly once"
    );
    output.drop_without_applying_deltas();
    assert!(editor.session.is_none());
}

fn invalid_draft(applied_change: bool) -> (tempfile::TempDir, Editor, String) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("component.xml");
    let original = format!(
        r#"<component schema="1" uid="{}" name="Draft recovery"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/></component>"#,
        phoxal::model::identity::DefinitionUid::from_bytes([186; 16]).unwrap()
    );
    std::fs::write(&path, &original).unwrap();
    let mut editor = Editor::testing(crate::documents::DocumentSession::open(&path).unwrap());
    let id = ObjectId::new("body").unwrap();
    if applied_change {
        editor
            .apply(&[Edit::Rename {
                id: id.clone(),
                label: "Applied name".into(),
            }])
            .unwrap();
    }
    let path = editor.active.clone().unwrap();
    editor
        .session
        .as_mut()
        .unwrap()
        .set_draft(
            &path,
            DraftKey {
                object: Some(id),
                field: "construction.position0@m".into(),
            },
            "1 +".into(),
        )
        .unwrap();
    let Definition::Assembly(c) = editor.document().unwrap().definition().clone() else {
        panic!()
    };
    crate::construction::open_solid(&mut editor, c.solids[0].clone());
    assert!(editor.has_active_editor_draft());
    (folder, editor, original)
}

#[test]
fn save_preserves_invalid_fields_and_undo_cancels_the_task_before_source_history() {
    let (_folder, mut editor, original) = invalid_draft(true);
    let path = editor.active.clone().unwrap();
    let applied = editor.document().unwrap().write();
    editor.save().unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), applied);
    assert!(editor.has_editor_draft());
    assert!(Recovery::load(&path).unwrap().is_some());
    assert!(history_available(&editor, false));
    assert!(!history_available(&editor, true));
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    frame(&ctx, &mut editor, vec![]);
    editor.native_actions.push(UiAction::Undo);
    frame(&ctx, &mut editor, vec![]);
    assert!(!editor.has_editor_draft());
    assert_eq!(editor.document().unwrap().write(), applied);
    assert!(editor.error.is_none());
    editor.native_actions.push(UiAction::Undo);
    frame(&ctx, &mut editor, vec![]);
    assert_eq!(editor.document().unwrap().source(), original);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), applied);
    history(&mut editor, true);
    assert_eq!(editor.document().unwrap().write(), applied);
}

#[test]
fn draft_without_source_history_can_be_undone_and_quit_always_offers_a_choice() {
    let (_folder, mut editor, original) = invalid_draft(false);
    assert!(!editor.session.as_ref().unwrap().has_undo());
    assert!(history_available(&editor, false));
    editor.request(Intent::Quit);
    assert!(matches!(editor.pending, Some(Intent::Quit)));
    assert!(!editor.quit);
    assert!(editor.error.is_none());
    let ctx = egui::Context::default();
    crate::ui::install(&ctx);
    ctx.enable_accesskit();
    frame(&ctx, &mut editor, vec![]);
    let nodes = frame(&ctx, &mut editor, vec![]);
    assert!(!disabled(&nodes, "Save Source"));
    assert!(!disabled(&nodes, "Don't save"));
    cancel_native_dialog(&mut editor, "unsaved-root");
    assert!(editor.pending.is_none());
    assert!(editor.has_editor_draft());
    history(&mut editor, false);
    assert!(!editor.has_editor_draft());
    assert_eq!(editor.document().unwrap().source(), original);
    editor.request(Intent::Quit);
    assert!(editor.quit);
}

#[test]
fn closing_with_invalid_fields_can_save_applied_source_or_discard_without_touching_disk() {
    for (intent, save) in [
        (Intent::Quit, true),
        (Intent::Quit, false),
        (Intent::Close, true),
        (Intent::Close, false),
    ] {
        let (_folder, mut editor, original) = invalid_draft(true);
        let path = editor.active.clone().unwrap();
        let applied = editor.document().unwrap().write();
        editor.persist_recovery().unwrap();
        editor.request(intent.clone());
        assert!(editor.pending.is_some());
        editor.continue_pending(save).unwrap();
        assert!(editor.pending.is_none());
        assert!(editor.error.is_none());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            if save {
                applied.as_str()
            } else {
                original.as_str()
            }
        );
        assert!(Recovery::load(&path).unwrap().is_none());
        editor.persist_recovery().unwrap();
        assert!(Recovery::load(&path).unwrap().is_none());
        match intent {
            Intent::Quit => assert!(editor.quit),
            Intent::Close => assert!(editor.session.is_none()),
            _ => unreachable!(),
        }
    }
}

#[test]
fn save_failure_keeps_close_confirmation_and_draft_available_for_discard() {
    let (_folder, mut editor, _) = invalid_draft(true);
    let path = editor.active.clone().unwrap();
    editor.request(Intent::Quit);
    let external = editor
        .document()
        .unwrap()
        .source()
        .replace("Applied name", "External name");
    std::fs::write(&path, &external).unwrap();
    assert!(editor.continue_pending(true).is_err());
    assert!(!editor.quit);
    assert!(matches!(editor.pending, Some(Intent::Quit)));
    assert!(editor.has_editor_draft());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), external);
    editor.continue_pending(false).unwrap();
    assert!(editor.quit);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), external);
}
