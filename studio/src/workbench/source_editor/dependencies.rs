//! Stage edits to the selected manifest through the ordinary source buffer.
use super::*;

#[derive(Default)]
pub(super) struct Draft {
    name: String,
    from_list: bool,
    version: String,
    error: Option<String>,
}

/// Only registry requirements are owned by this form. Inherited and
/// alternate-source dependencies must retain their resolution semantics.
fn requirement<'a>(name: &str, item: &'a toml_edit::Item) -> Result<&'a str, &'static str> {
    if name == "phoxal" || item.get("package").and_then(toml_edit::Item::as_str) == Some("phoxal") {
        return Err("Studio manages the SDK version.");
    }
    if ["git", "path", "workspace"]
        .iter()
        .any(|key| item.get(*key).is_some())
    {
        return Err("Edit non-registry dependencies directly in Cargo.toml.");
    }
    item.as_str()
        .or_else(|| item.get("version")?.as_str())
        .ok_or("Edit this declaration directly in Cargo.toml.")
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
    if let Some(item) = table.get(name) {
        requirement(name, item)?;
    }
    if let Some(version) = version {
        semver::VersionReq::parse(version)
            .map_err(|_| "Enter a Cargo version requirement, such as 1.0.")?;
        let mut replacement = value(version);
        if let Some(item) = table.get_mut(name) {
            let slot = if item.is_str() {
                item
            } else {
                item.get_mut("version")
                    .ok_or("Missing version requirement.")?
            };
            if let Some(old) = slot.as_value() {
                *replacement.as_value_mut().unwrap().decor_mut() = old.decor().clone();
            }
            *slot = replacement;
        } else {
            table.insert(name, replacement);
        }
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
            let manifest = file.text.parse::<toml_edit::DocumentMut>();
            let deps = manifest
                .as_ref()
                .ok()
                .and_then(|doc| doc.get("dependencies"))
                .and_then(toml_edit::Item::as_table);
            let mut selected = if draft.from_list {
                draft.name.clone()
            } else {
                String::new()
            };
            let label = if draft.from_list {
                draft.name.as_str()
            } else {
                "New dependency"
            };
            widgets::form::stacked_choice(ui, "registry-package", "Package", label, |ui| {
                widgets::form::menu_choice(ui, &mut selected, String::new(), "New dependency");
                if let Some(deps) = deps {
                    for (name, item) in deps.iter() {
                        if requirement(name, item).is_ok() {
                            widgets::form::menu_choice(ui, &mut selected, name.to_owned(), name);
                        }
                    }
                }
            });
            if selected != draft.name && (draft.from_list || !selected.is_empty()) {
                draft.from_list = !selected.is_empty();
                draft.name = selected;
                draft.error = None;
                draft.version = deps
                    .and_then(|t| t.get(&draft.name))
                    .and_then(|item| requirement(&draft.name, item).ok())
                    .unwrap_or_default()
                    .into();
            }
            if !draft.from_list
                && ui
                    .add(
                        egui::TextEdit::singleline(&mut draft.name)
                            .hint_text("Package name")
                            .desired_width(ui.available_width()),
                    )
                    .changed()
            {
                draft.error = None;
            }
            let name = draft.name.trim();
            let existing = deps.and_then(|table| table.get(name));
            if let Some(item) = existing {
                match requirement(name, item) {
                    Ok(req) => {
                        ui.weak(format!("Current requirement · {req}"));
                    }
                    Err(help) => {
                        ui.weak(help);
                        return;
                    }
                }
            }
            ui.label("Version requirement");
            ui.add(
                egui::TextEdit::singleline(&mut draft.version)
                    .hint_text("1.0")
                    .desired_width(ui.available_width()),
            );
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
    fn registry_tables_preserve_options_and_aliases_and_protect_managed_sources() {
        let text = r#"[package]
name = "motor"
[dependencies]
sdk = { package = "phoxal", version = "1" }
shared = { workspace = true }
remote = { git = "https://example.invalid", version = "1" }
data = { package = "serde", version = "1", features = ["derive"], default-features = false } # data
[dependencies.log]
version = "0.3" # logs
optional = true
"#;
        for name in ["sdk", "shared", "remote"] {
            assert!(change(text, name, Some("2")).is_err());
            assert!(change(text, name, None).is_err());
        }
        let updated = change(text, "data", Some("1.2")).unwrap();
        let detailed = change(&updated, "log", Some("0.4")).unwrap();
        assert_eq!(
            detailed,
            text.replace("0.3", "0.4")
                .replace(r#"version = "1", features"#, r#"version = "1.2", features"#)
        );
    }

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
