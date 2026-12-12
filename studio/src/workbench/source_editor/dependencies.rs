//! Stage edits to the selected manifest through the ordinary source buffer.
use super::*;

#[derive(Default)]
pub(super) struct Draft {
    name: String,
    version: String,
    error: Option<String>,
}

fn change(text: &str, name: &str, version: Option<&str>) -> Result<String, String> {
    use toml_edit::{DocumentMut, Item, Table, value};
    if name.is_empty()
        || name.len() > 64
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err("Enter a Cargo package name.".into());
    }
    if name == "phoxal" {
        return Err("Studio manages the SDK version.".into());
    }
    let mut doc = text.parse::<DocumentMut>().map_err(|e| e.to_string())?;
    if doc.get("package").is_none() {
        return Err("Choose a package manifest.".into());
    }
    let table = doc
        .entry("dependencies")
        .or_insert(Item::Table(Table::new()))
        .as_table_mut()
        .ok_or("Edit the inline dependencies directly in Cargo.toml.")?;
    if table.get(name).is_some_and(|item| !item.is_str()) {
        return Err(
            "Edit detailed dependencies directly in Cargo.toml to preserve their options.".into(),
        );
    }
    if let Some(version) = version {
        semver::VersionReq::parse(version)
            .map_err(|_| "Enter a Cargo version requirement, such as 1.0.")?;
        let mut replacement = value(version);
        if let Some(old) = table.get(name).and_then(Item::as_value) {
            *replacement.as_value_mut().unwrap().decor_mut() = old.decor().clone();
        }
        table.insert(name, replacement);
    } else {
        table
            .remove(name)
            .ok_or("This dependency is not declared.")?;
    }
    Ok(doc.to_string())
}

pub(super) fn show(ui: &mut egui::Ui, editor: &mut Editor, state: &mut State) {
    let Some(path) = state.selected.clone() else {
        return;
    };
    let Some(file) = editor
        .session
        .as_ref()
        .and_then(|session| session.rust_buffers().get(&path))
    else {
        return;
    };
    let editable = editor.editable() && editor.recovery.is_none() && state.conflict.is_none();
    if !editable {
        return;
    }
    let draft = &mut state.dependency;
    let mut next = None;
    egui::CollapsingHeader::new("Manage dependencies")
        .id_salt(&path)
        .show(ui, |ui| {
            ui.label("Package");
            ui.add(
                egui::TextEdit::singleline(&mut draft.name)
                    .hint_text("serde")
                    .desired_width(ui.available_width()),
            );
            ui.label("Version requirement");
            ui.add(
                egui::TextEdit::singleline(&mut draft.version)
                    .hint_text("1.0")
                    .desired_width(ui.available_width()),
            );
            let name = draft.name.trim();
            let existing = state
                .outline
                .groups
                .get("Dependencies")
                .and_then(|deps| deps.iter().find(|dep| dep.name == name));
            if let Some(current) = existing {
                ui.weak(format!("Declared as {}", current.detail));
            }
            ui.horizontal_wrapped(|ui| {
                let action = if existing.is_some() { "Update" } else { "Add" };
                if ui
                    .add_enabled(
                        !name.is_empty() && !draft.version.trim().is_empty(),
                        egui::Button::new(action),
                    )
                    .clicked()
                {
                    next = Some(change(&file.text, name, Some(draft.version.trim())));
                }
                if existing.is_some() && ui.button("Remove").clicked() {
                    next = Some(change(&file.text, name, None));
                }
            });
            if let Some(error) = &draft.error {
                ui.colored_label(theme::ERROR.color(), error);
            }
            ui.weak("Review the manifest before saving.");
        });
    if let Some(result) = next {
        match result.and_then(|text| panels::record_edit(editor, state, &path, text, false)) {
            Ok(()) => state.dependency = Draft::default(),
            Err(error) => state.dependency.error = Some(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn version_changes_preserve_comments_sdk_and_detailed_entries() {
        let original = "[package]\nname = 'motor'\n[dependencies]\nphoxal = '1'\nother = { path = '../other' }\nserde = '1' # data\n";
        for key in ["phoxal", "other", "bad.name"] {
            assert!(change(original, key, Some("2")).is_err());
            assert!(change(original, key, None).is_err());
        }
        assert!(change(original, "serde", Some("invalid")).is_err());
        let updated = change(original, "serde", Some("1.2")).unwrap();
        assert!(updated.contains("serde = \"1.2\" # data"));
        let added = change(&updated, "log", Some("0.4")).unwrap();
        assert_eq!(change(&added, "log", None).unwrap(), updated);
    }
}
