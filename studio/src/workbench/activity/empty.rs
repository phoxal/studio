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
            "No System, Component or Scene is open",
            "Create a System or Component, or open a Scene in this Project.",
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
    #[test]
    fn scene_only_project_keeps_its_context_in_design_and_simulation() {
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().canonicalize().unwrap();
        let scene = folder.join("scene.xml");
        let manifest = folder.join("project.xml");
        let project_xml = r#"<project schema="1" uid="uid://fivcukrkfivcukrkfivcukrkfi" name="Scene workspace review" entry="scene.xml"><definition path="scene.xml"/></project>"#;
        let scene_xml = r#"<scene schema="1" uid="uid://borkpyxqfjc3jlsgajq6vn3744" name="Only Scene"><environment ground="true"/></scene>"#;
        std::fs::write(&manifest, project_xml).unwrap();
        std::fs::write(&scene, scene_xml).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&scene).unwrap());
        let ctx = context();

        click(&ctx, &mut editor, "Design");
        let design = frame(&ctx, &mut editor, vec![]);
        assert!(design.contains_key("Scene · Only Scene"));
        assert!(design.contains_key("Add"));
        assert!(design.contains_key("Preview Scene"));
        assert!(!design.contains_key(OPEN_RESOURCES));

        assert!(!design.contains_key("Develop"));
        click(&ctx, &mut editor, "Preview Scene");
        let simulation = frame(&ctx, &mut editor, vec![]);
        assert!(simulation.contains_key("Play"));
        assert!(!simulation.contains_key("Hardware"));
        click(&ctx, &mut editor, "Design");
        assert_eq!(Activity::current(&editor), Activity::Design);
        assert_eq!(editor.active.as_ref(), Some(&scene));
        assert_eq!(editor.session.as_ref().unwrap().recovery_key(), manifest);
        assert_eq!(std::fs::read_to_string(&manifest).unwrap(), project_xml);
        assert_eq!(std::fs::read_to_string(&scene).unwrap(), scene_xml);
    }
}
