//! Scope and navigation for the Design command bar.

use std::path::Path;

use super::*;

pub(crate) fn reference_toggle(
    ui: &mut egui::Ui,
    visible: bool,
    compact: bool,
    enabled: bool,
) -> bool {
    const LABEL: &str = "Assembly references";
    const HELP: &str =
        "Show the installed parts as read-only geometry while editing this Component.";
    if compact {
        return widgets::button::toolbar_icon(ui, Icon::View, LABEL, HELP, Some(visible), enabled)
            .clicked();
    }
    let response = ui.add_enabled(
        enabled,
        egui::Button::new(LABEL)
            .selected(visible)
            .min_size(egui::vec2(0., theme::COMPACT_CONTROL_HEIGHT)),
    );
    theme::focus(ui, &response);
    response
        .on_hover_text(HELP)
        .on_disabled_hover_text("Finish or cancel the current pick to change assembly references.")
        .clicked()
}

pub(super) fn role(doc: &crate::source::SourceDocument) -> Option<&'static str> {
    match doc.kind() {
        Kind::System => Some("System Assembly"),
        Kind::Scene => Some("Scene Assembly"),
        Kind::Scenario => Some("Scenario Setup"),
        Kind::Component if doc.is_composite_component() => Some("Component Assembly"),
        Kind::Component => Some("Component Design"),
        _ => None,
    }
}

pub(super) fn distinct_breadcrumb(editor: &Editor, name: &str) -> Option<String> {
    let path = breadcrumb(editor, name);
    let Some(work_name) = header::work_name(editor) else {
        return Some(path);
    };
    if path == work_name {
        return None;
    }
    let trail = path
        .strip_prefix(work_name)
        .and_then(|path| path.strip_prefix(" › "));
    Some(match trail {
        Some(rest) => rest.to_owned(),
        None => path,
    })
}

pub(super) fn actions(ui: &mut egui::Ui, editor: &mut Editor) {
    if editor.design_draft.is_some() {
        if widgets::button::action(
            ui,
            "Finish Component",
            widgets::Action::Primary,
            !editor.edit_in_progress(),
        )
        .on_hover_text("Place this Component and return to the assembly.")
        .on_disabled_hover_text("Apply or cancel the current edit first.")
        .clicked()
        {
            if let Err(error) = crate::assembly_ui::design::finish(editor) {
                editor.fail(error);
            }
        } else if widgets::button::action(ui, "Cancel design", widgets::Action::Ordinary, true)
            .on_hover_text("Cancel this Component design and return to the assembly.")
            .clicked()
        {
            crate::assembly_ui::design::request_cancel(editor);
        }
    }
}

pub(super) fn show_draft(ui: &mut egui::Ui, editor: &mut Editor, name: &str) {
    let trail = ancestors(editor);
    draft_heading(ui, editor, "Component Design", name, &trail);
}

pub(super) fn breadcrumb(editor: &Editor, name: &str) -> String {
    let trail = ancestors(editor);
    if trail.is_empty() {
        return name.to_owned();
    }
    let destination = active_occurrence(editor)
        .filter(|occurrence| *occurrence != name)
        .map_or_else(
            || name.to_owned(),
            |occurrence| format!("{occurrence} · {name}"),
        );
    format!("{trail} › {destination}")
}

pub(super) fn navigation(ui: &mut egui::Ui, editor: &mut Editor, manifest: Option<&Path>) -> bool {
    if let Some(parent) = editor.history.last() {
        let name = visit_name(editor, parent).unwrap_or_else(|| parent.kind.label());
        if widgets::submenu::command(
            ui,
            Icon::Back,
            &format!("Back to {name}"),
            "",
            !editor.edit_in_progress(),
            "Return to the containing assembly and restore its view.",
        ) {
            editor.back();
            return true;
        }
    }
    if let Some(manifest) = manifest {
        let enabled = !editor.edit_in_progress_except_occurrence_inspection()
            && editor.recovery.is_none()
            && !crate::scenario_ui::has_draft(editor);
        match design_targets::choices(ui, editor, manifest, enabled) {
            design_targets::Choice::Loading => return true,
            design_targets::Choice::None => {}
            design_targets::Choice::Open(target) => {
                if let Err(error) = editor.select_design_target(&target) {
                    editor.fail(error);
                }
                return true;
            }
        }
    }
    false
}

#[derive(Clone)]
struct Rename {
    name: String,
    focus: bool,
}

fn draft_heading(ui: &mut egui::Ui, editor: &mut Editor, scope: &str, name: &str, trail: &str) {
    let key = ui.make_persistent_id(("rename-component", &editor.active));
    let enabled = !editor.edit_in_progress() && editor.editable();
    let mut rename = ui
        .data(|data| data.get_temp::<Rename>(key))
        .filter(|_| enabled);
    if let Some(draft) = &mut rename {
        let field = ui.add(
            egui::TextEdit::singleline(&mut draft.name)
                .id(key.with("name"))
                .hint_text("Component name")
                .desired_width((ui.available_width() - 90.).clamp(88., 240.)),
        );
        if std::mem::take(&mut draft.focus) {
            widgets::tree::select_name(&field, &draft.name);
        }
        let enter = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        let escape = (field.has_focus() || field.lost_focus())
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let name = draft.name.trim();
        let apply = widgets::button::toolbar_icon(
            ui,
            Icon::Check,
            "Apply Component name",
            "Apply name",
            None,
            !name.is_empty(),
        )
        .clicked();
        let cancel = widgets::button::toolbar_icon(
            ui,
            Icon::Close,
            "Cancel rename",
            "Cancel rename",
            None,
            true,
        )
        .clicked();
        if escape || cancel {
            rename = None;
        } else if (enter || apply) && !name.is_empty() {
            match editor.apply(&[Edit::RenameRoot(name.to_owned())]) {
                Ok(()) => rename = None,
                Err(error) => editor.fail(error),
            }
        } else if enter {
            field.request_focus();
        }
    } else {
        editing_title(ui, name, 42.);
        if widgets::button::toolbar_icon(
            ui,
            Icon::Rename,
            "Rename Component",
            "Rename Component",
            None,
            enabled,
        )
        .clicked()
        {
            rename = Some(Rename {
                name: name.to_owned(),
                focus: true,
            });
        }
        if ui.available_width() >= 160. {
            ui.separator();
            ui.colored_label(theme::ACCENT.color(), scope);
            if !trail.is_empty() {
                ui.label(egui::RichText::new("·").weak());
                let in_reference = crate::viewport::modeling_context::visible(editor);
                let location = if in_reference {
                    format!("Reference · {trail}")
                } else {
                    format!("in {trail}")
                };
                ui.add(egui::Label::new(egui::RichText::new(&location).weak()).truncate())
                    .on_hover_text(if in_reference {
                        format!("Read-only assembly reference · {trail}")
                    } else {
                        location
                    });
            }
        }
    }
    ui.data_mut(|data| {
        if let Some(rename) = rename {
            data.insert_temp(key, rename);
        } else {
            data.remove::<Rename>(key);
        }
    });
}

fn editing_title(ui: &mut egui::Ui, name: &str, trailing: f32) {
    let title = format!("Editing {name}");
    let font = crate::ui::typography::semibold(16.);
    let width = ui.fonts_mut(|fonts| {
        fonts
            .layout_no_wrap(title.clone(), font.clone(), theme::TEXT.color())
            .size()
            .x
    });
    let available = (ui.available_width() - trailing).clamp(40., 300.);
    ui.add_sized(
        egui::vec2(available.min(width), theme::COMPACT_CONTROL_HEIGHT),
        egui::Label::new(egui::RichText::new(&title).font(font)).truncate(),
    )
    .on_hover_text(title);
}

fn active_occurrence(editor: &Editor) -> Option<&str> {
    if editor.design_draft.is_some() {
        return None;
    }
    let id = editor.occurrence.last()?;
    editor
        .resolved
        .as_ref()?
        .occurrences
        .iter()
        .find(|item| {
            item.path.instances == editor.occurrence && Some(&item.source) == editor.active.as_ref()
        })
        .map(|item| item.label.as_deref().unwrap_or(id.as_str()))
}

fn visit_name<'a>(editor: &'a Editor, visit: &'a crate::app::Visit) -> Option<&'a str> {
    let occurrence = editor.resolved.as_ref().and_then(|root| {
        root.occurrences
            .iter()
            .find(|item| item.source == visit.source && item.path.instances == visit.occurrence)
    });
    occurrence
        .and_then(|item| item.label.as_deref())
        .or_else(|| {
            editor
                .session
                .as_ref()?
                .files()
                .get(&visit.source)
                .map(|state| state.document.header().name.as_str())
        })
}

fn ancestors(editor: &Editor) -> String {
    editor
        .history
        .iter()
        .filter_map(|visit| visit_name(editor, visit))
        .collect::<Vec<_>>()
        .join(" › ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        documents::DocumentSession,
        ui_qualification::{click, context, frame, frame_size},
    };
    use phoxal::model::identity::{DefinitionUid, InstanceId};

    #[test]
    fn design_scopes_follow_the_active_definition_and_its_own_cad_history() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let files = [
            (
                "system.xml",
                "system",
                "Robot",
                r#"<include id="module" ownership="owned" path="module/component.xml"/><primary child="module"/>"#,
            ),
            (
                "module/component.xml",
                "component",
                "Module",
                r#"<include id="plate" ownership="owned" path="plate/component.xml"/>
                   <include id="spacer" ownership="owned" path="spacer/component.xml" position="0.2 0 0"/>
                   <primary child="plate"/>"#,
            ),
            (
                "module/plate/component.xml",
                "component",
                "Plate",
                r#"<solid id="plate" geometry="cad"><cad><box id="stock" size="0.06 0.03 0.012"/>
                   <hole id="bore" center="0 0" diameter="0.004" depth="through"/></cad></solid>
                   <primary body="plate"/>"#,
            ),
            (
                "module/spacer/component.xml",
                "component",
                "Spacer",
                r#"<solid id="spacer" geometry="box" size="0.04 0.04 0.02"/><primary body="spacer"/>"#,
            ),
        ];
        for (index, (path, kind, name, contents)) in files.into_iter().enumerate() {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let uid = DefinitionUid::from_bytes([index as u8 + 1; 16]).unwrap();
            std::fs::write(
                path,
                format!(r#"<{kind} schema="1" uid="{uid}" name="{name}">{contents}</{kind}>"#),
            )
            .unwrap();
        }
        let manifest = root.join("project.xml");
        std::fs::write(&manifest, r#"<project schema="1" uid="uid://swfa4qrzdd5hnxjtzmi4tgcpum" name="Bench project" entry="system.xml">
          <definition path="system.xml"/>
          <definition path="module/plate/component.xml"/>
        </project>"#).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&manifest).unwrap());
        let ctx = context();
        let assert_scope = |editor: &mut Editor, active: &str, cad: bool| {
            let labels = frame(&ctx, editor, vec![]);
            for role in ["System Assembly", "Component Assembly", "Component Design"] {
                assert_eq!(labels.contains_key(role), role == active, "{role}");
            }
            assert_eq!(labels.contains_key("CAD Timeline"), cad);
            assert_eq!(labels.contains_key("Hole · bore"), cad);
        };
        let instance = |id| InstanceId::new(id).unwrap();
        assert_scope(&mut editor, "System Assembly", false);
        let scope = frame(&ctx, &mut editor, vec![]);
        assert!(scope.contains_key("Assembly Browser"));
        assert!(!scope.contains_key("Design Target"));
        let open_choice = |editor: &mut Editor, menu, choice| {
            click(&ctx, editor, menu);
            let stop = std::time::Instant::now() + std::time::Duration::from_secs(3);
            while !frame(&ctx, editor, vec![]).contains_key(choice) {
                assert!(std::time::Instant::now() < stop, "missing {choice}");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            click(&ctx, editor, choice);
        };
        open_choice(&mut editor, "Robot", "Component · Plate");
        assert!(editor.occurrence.is_empty());
        assert_scope(&mut editor, "Component Design", true);
        open_choice(&mut editor, "Plate", "System · Robot");
        assert_scope(&mut editor, "System Assembly", false);
        crate::assembly_ui::design::begin(&mut editor, "Mounting Bracket").unwrap();
        let draft_path = editor.active.clone().unwrap();
        let minimum = frame_size(&ctx, &mut editor, vec![], egui::vec2(1280., 800.));
        assert!(crate::viewport::modeling_context::visible(&editor));
        assert!(minimum.contains_key("Editing Mounting Bracket"));
        assert_eq!(
            minimum["Editing Mounting Bracket"].y,
            minimum["Finish Component"].y
        );
        assert!(minimum["Editing Mounting Bracket"].x < minimum["Rename Component"].x);
        assert!(minimum["Rename Component"].x < minimum["Cancel design"].x);
        assert!(minimum.contains_key("Sketch"));
        assert!(minimum["Cancel design"].x < minimum["Finish Component"].x);
        assert!(minimum["Finish Component"].x < 1280.);
        assert!(!minimum.contains_key("Done"));
        assert!(!minimum.contains_key("Design Target"));
        click(&ctx, &mut editor, "Cancel design");
        assert_eq!(
            editor.active.as_ref().unwrap(),
            &root.join("system.xml").canonicalize().unwrap()
        );
        assert!(!draft_path.exists());
        editor.enter(&instance("module")).unwrap();
        assert_scope(&mut editor, "Component Assembly", false);
        editor.enter(&instance("plate")).unwrap();
        assert_scope(&mut editor, "Component Design", true);
        let controls = frame(&ctx, &mut editor, vec![]);
        assert!(controls.contains_key("Component Browser"));
        assert!(!controls.contains_key("Done"));
        open_choice(
            &mut editor,
            "Robot › Module › plate · Plate",
            "Back to Module",
        );
        assert_scope(&mut editor, "Component Assembly", false);
        editor.enter(&instance("spacer")).unwrap();
        let spacer = frame(&ctx, &mut editor, vec![]);
        assert!(spacer.contains_key("Component Design"));
        assert!(spacer.contains_key("CAD Timeline"));
        assert!(!spacer.contains_key("Hole · bore"));
    }

    #[test]
    fn edited_design_requires_explicit_discard_and_defaults_to_keep_editing() {
        use crate::assembly_ui::design;

        let directory = tempfile::tempdir().unwrap();
        let uid = DefinitionUid::from_bytes([181; 16]).unwrap();
        let mut document =
            DocumentSession::create(directory.path(), Kind::System, uid, "Robot").unwrap();
        document.save().unwrap();
        let parent = document.entry.clone();
        let mut editor = Editor::testing(document);
        design::begin(&mut editor, "Bracket").unwrap();
        let draft = editor.active.clone();
        let ctx = context();
        let key = |key| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };

        click(&ctx, &mut editor, "Rename Component");
        frame(&ctx, &mut editor, vec![]);
        frame(
            &ctx,
            &mut editor,
            vec![
                egui::Event::Text("Unapplied name".into()),
                key(egui::Key::Escape),
            ],
        );
        assert_eq!(editor.document().unwrap().header().name, "Bracket");
        click(&ctx, &mut editor, "Rename Component");
        frame(&ctx, &mut editor, vec![]);
        frame(
            &ctx,
            &mut editor,
            vec![
                egui::Event::Text("Machined bracket".into()),
                key(egui::Key::Enter),
            ],
        );
        assert_eq!(editor.document().unwrap().header().name, "Machined bracket");

        click(&ctx, &mut editor, "Cancel design");
        let dialog = frame(&ctx, &mut editor, vec![]);
        assert!(dialog.contains_key("Discard design"));
        let keep = ctx.data(|data| {
            data.get_temp::<std::collections::BTreeMap<String, u64>>(egui::Id::new(
                "control-test-widget-ids",
            ))
            .unwrap()["Keep editing"]
        });
        assert_eq!(
            ctx.memory(|memory| memory.focused())
                .unwrap()
                .accesskit_id()
                .0,
            keep
        );
        frame(&ctx, &mut editor, vec![key(egui::Key::Enter)]);
        assert!(!design::confirming_discard(&editor));
        assert_eq!(editor.active, draft);

        click(&ctx, &mut editor, "Cancel design");
        frame(&ctx, &mut editor, vec![key(egui::Key::Escape)]);
        assert!(!design::confirming_discard(&editor));
        assert_eq!(editor.active, draft);

        click(&ctx, &mut editor, "Cancel design");
        super::super::cancel_native_dialog(&mut editor, design::DISCARD_ROUTE);
        assert!(!design::confirming_discard(&editor));
        assert_eq!(editor.document().unwrap().header().name, "Machined bracket");

        click(&ctx, &mut editor, "Cancel design");
        click(&ctx, &mut editor, "Discard design");
        assert!(editor.design_draft.is_none());
        assert_eq!(editor.active.as_ref(), Some(&parent));
        assert!(!draft.unwrap().exists());
    }
}
