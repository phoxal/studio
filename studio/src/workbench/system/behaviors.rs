//! Inspect program dependencies already used by a System.
use super::*;
use crate::source::{ProgramCode, Reference};
use phoxal_tooling::project;
pub(in crate::workbench) fn inspect(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    program: &crate::source::Program,
) {
    let Some((owner, document)) = editor.active.clone().zip(editor.document()) else {
        return;
    };
    let revision = document.digest();
    let source = editor.resolved.as_ref().and_then(|root| {
        let path = root
            .behavior_sources
            .get(&(owner.clone(), program.id.clone()))?;
        let document = &root.definitions.get(path)?.document;
        matches!(
            document.definition(),
            Definition::Behavior { entry: Some(_) }
        )
        .then(|| (path.clone(), document.header().name.clone()))
    });
    ui.push_id(program.id.as_str(), |ui| {
        if !super::program_settings::editing(ui.ctx(), editor, program, revision) {
            ui.strong("Implementation");
            if let Some((path, name)) = source {
                let library = matches!(&program.code, ProgramCode::Behavior(Reference::Library(_)))
                    || crate::documents::catalog_source(&path);
                let folder = project::directory(&owner);
                let origin = if library {
                    "Library Rust package · Read-only"
                } else if folder.is_some_and(|folder| path.starts_with(folder)) {
                    "Project Rust package"
                } else if folder.is_none()
                    && owner
                        .parent()
                        .is_some_and(|folder| path.starts_with(folder))
                {
                    "Local Rust package"
                } else {
                    "Linked Rust package"
                };
                ui.weak(origin).on_hover_text(path.display().to_string());
                crate::workbench::workspace::source_action(ui, editor, &path, &name);
            } else {
                ui.colored_label(theme::WARNING.color(), "Behavior source unavailable.");
            }
        }
        super::program_settings::show(ui, editor, revision, program);
    });
}
