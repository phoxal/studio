//! Keep creation within the current Project when a workspace has no open target.

use super::{Activity, navigation};
use crate::{
    app::Editor,
    project_settings,
    ui::{icons::Icon, theme, widgets},
};
use bevy_egui::egui;

const OPEN_RESOURCES: &str = "Open Project Resources…";

pub(super) fn show(ui: &mut egui::Ui, editor: &mut Editor, activity: Activity) {
    let (title, guidance) = match activity {
        Activity::Design => (
            "No System or Component is open",
            "Create a System or Component in this Project.",
        ),
        Activity::Develop => (
            "No System, Component, or Behavior is open",
            "Create a System to compose software or a Component to develop a Driver.",
        ),
        Activity::Test => return,
    };
    let Some(manifest) = navigation::project_manifest(editor) else {
        return;
    };
    ui.strong(title);
    ui.weak(guidance);
    ui.add_space(theme::GAP);
    if widgets::button::icon_action(
        ui,
        Icon::Settings,
        OPEN_RESOURCES,
        widgets::Action::Primary,
        true,
    )
    .clicked()
    {
        let manifest = manifest.to_path_buf();
        project_settings::open_resources(editor, manifest);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        documents::DocumentSession,
        ui_qualification::{click, context, frame},
    };
    use std::{
        fs,
        time::{Duration, Instant},
    };

    #[test]
    fn scene_only_project_offers_its_resources_from_design_and_develop() {
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().canonicalize().unwrap();
        let scene = folder.join("scene.xml");
        let manifest = folder.join("project.xml");
        let project_xml = r#"<project schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Empty workspace review" entry="scene.xml"><definition path="scene.xml"/></project>"#;
        let scene_xml = r#"<scene schema="1" uid="uid://borkpyxqfjc3jlsgajq6vn3744" name="Only Scene"><environment ground="true"/></scene>"#;
        fs::write(&manifest, project_xml).unwrap();
        fs::write(&scene, scene_xml).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&scene).unwrap());
        let ctx = context();

        for (activity, title) in [
            (Activity::Design, "No System or Component is open"),
            (
                Activity::Develop,
                "No System, Component, or Behavior is open",
            ),
        ] {
            click(&ctx, &mut editor, activity.label());
            let labels = frame(&ctx, &mut editor, vec![]);
            assert_eq!(Activity::current(&editor), activity);
            assert!(labels.contains_key(title));
            for foreign_control in [
                "Only Scene",
                "Owned source",
                "Save",
                "Design Target",
                "Definition details…",
                "Open Definition…",
            ] {
                assert!(
                    !labels.contains_key(foreign_control),
                    "{activity:?} landing exposed {foreign_control}"
                );
            }
            click(&ctx, &mut editor, OPEN_RESOURCES);
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let labels = frame(&ctx, &mut editor, vec![]);
                if labels.contains_key("Create System…") && labels.contains_key("Create Component…")
                {
                    assert!(labels.contains_key("Only Scene"));
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "Project Resources did not load: {labels:?}"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            click(&ctx, &mut editor, "Close");
            assert!(editor.project_settings.is_none());
            assert!(editor.picker.is_none());
            assert_eq!(editor.active.as_ref(), Some(&scene));
            assert_eq!(editor.session.as_ref().unwrap().recovery_key(), manifest);
        }
        assert_eq!(fs::read_to_string(&manifest).unwrap(), project_xml);
        assert_eq!(fs::read_to_string(&scene).unwrap(), scene_xml);
    }
}
