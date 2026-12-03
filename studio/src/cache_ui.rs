//! Review and clear only owned, reproducible artifacts, using the ordinary build lease.
use crate::{
    app::Editor,
    preparation::Job,
    ui::{icons::Icon, quantity::file_size, theme, widgets},
};
use bevy_egui::egui;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

const TARGETS: [(&str, &str); 5] = [
    ("drivers", "Driver builds"),
    ("driver-checks", "Driver checks"),
    ("scenarios", "Scenario builds"),
    ("hardware-checks", "Hardware checks"),
    ("cargo-resolution", "Dependency resolution cache"),
];
const TAG: &str = "Signature: 8a477f597d28d172789f06886806bc55";
#[derive(Default)]
pub(crate) struct State {
    pub open: bool,
    scan: Option<Job<Report>>,
    clear: Option<Job<u64>>,
    report: Option<Report>,
    message: Option<String>,
    error: Option<String>,
    refit: bool,
    reset: crate::state::PreferenceReset,
    pending_reset: Option<crate::state::PreferenceReset>,
    previous: Option<crate::state::Preferences>,
    reset_layout: bool,
}
struct Report {
    root: PathBuf,
    groups: Vec<Group>,
    skipped: usize,
}
struct Group {
    id: &'static str,
    selected: bool,
    name: &'static str,
    paths: Vec<PathBuf>,
    bytes: u64,
}
impl Report {
    fn selected_bytes(&self) -> u64 {
        self.groups
            .iter()
            .filter(|g| g.selected)
            .map(|g| g.bytes)
            .sum()
    }
    fn bytes(&self) -> u64 {
        self.groups.iter().map(|g| g.bytes).sum()
    }
}
fn cancelled(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        Err("Cache review cancelled".into())
    } else {
        Ok(())
    }
}
fn exists(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(m) => Ok(m.is_dir() && !m.file_type().is_symlink()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}
fn size(path: &Path, cancel: &AtomicBool) -> Result<u64, String> {
    cancelled(cancel)?;
    let metadata = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e.to_string()),
    };
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            return Ok(metadata.blocks().saturating_mul(512));
        }
        #[cfg(not(unix))]
        return Ok(metadata.len());
    }
    let mut total = 0u64;
    for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
        total = total.saturating_add(size(&entry.map_err(|e| e.to_string())?.path(), cancel)?);
    }
    Ok(total)
}
fn generated_package(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let Some((kind, digest)) = name.rsplit_once('-') else {
        return false;
    };
    if kind.is_empty()
        || !kind
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
        || digest.len() != 64
        || !digest.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return false;
    }
    if !exists(path).unwrap_or(false) {
        return false;
    }
    let manifest = path.join("Cargo.toml");
    let Ok(metadata) = fs::symlink_metadata(&manifest) else {
        return false;
    };
    if !metadata.is_file() || metadata.file_type().is_symlink() || metadata.len() > 1024 * 1024 {
        return false;
    }
    let Ok(text) = fs::read_to_string(manifest) else {
        return false;
    };
    let Ok(doc) = text.parse::<toml_edit::DocumentMut>() else {
        return false;
    };
    if matches!(kind, "program" | "editor") {
        return doc
            .get("package")
            .and_then(|package| package.get("metadata"))
            .and_then(|metadata| metadata.get("phoxal-program-source"))
            .and_then(toml_edit::Item::as_str)
            .is_some_and(|source| Path::new(source).is_absolute());
    }
    let field = |table: &str, key: &str| {
        doc.get(table)
            .and_then(|v| v.as_table_like())
            .and_then(|v| v.get(key))
            .and_then(|v| v.as_str())
    };
    let target = format!("phoxal_captured_{kind}_{digest}");
    let library = field("lib", "name") == Some(target.as_str())
        && field("lib", "path").is_none_or(|path| path == "src/lib.rs");
    let executable = doc
        .get("bin")
        .and_then(toml_edit::Item::as_array_of_tables)
        .is_some_and(|targets| {
            targets.len() == 1
                && targets.get(0).is_some_and(|bin| {
                    bin.get("name").and_then(toml_edit::Item::as_str) == Some(target.as_str())
                        && bin.get("path").and_then(toml_edit::Item::as_str) == Some("src/main.rs")
                })
        });
    field("package", "name") == Some(format!("phoxal-captured-{kind}").as_str())
        && (library || executable)
}
fn inspect(root: &Path, cancel: &AtomicBool) -> Result<Report, String> {
    cancelled(cancel)?;
    if fs::symlink_metadata(root).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err("The cache location is a symbolic link. Choose a regular PHOXAL_BUILD_CACHE directory before clearing it.".into());
    }
    let mut report = Report {
        root: root.to_path_buf(),
        groups: vec![],
        skipped: 0,
    };
    if !exists(root)? {
        return Ok(report);
    }
    report.root = root.canonicalize().map_err(|e| e.to_string())?;
    for (folder, name) in TARGETS {
        let path = report.root.join(folder);
        let tag = path.join("CACHEDIR.TAG");
        let tagged = exists(&path)?
            && fs::symlink_metadata(&tag)
                .is_ok_and(|m| m.is_file() && !m.file_type().is_symlink() && m.len() < 4096)
            && fs::read_to_string(&tag).is_ok_and(|s| s.starts_with(TAG));
        if tagged {
            let bytes = size(&path, cancel)?;
            report.groups.push(Group {
                id: folder,
                selected: true,
                name,
                paths: vec![path],
                bytes,
            });
        } else if path.try_exists().unwrap_or(false) {
            report.skipped += 1;
        }
    }
    let packages = report.root.join("packages");
    if exists(&packages)? {
        let mut group = Group {
            id: "packages",
            selected: true,
            name: "Generated Rust packages",
            paths: vec![],
            bytes: 0,
        };
        for entry in fs::read_dir(packages).map_err(|e| e.to_string())? {
            cancelled(cancel)?;
            let path = entry.map_err(|e| e.to_string())?.path();
            if generated_package(&path) {
                group.bytes = group.bytes.saturating_add(size(&path, cancel)?);
                group.paths.push(path);
            } else {
                report.skipped += 1;
            }
        }
        report.groups.push(group);
    }
    Ok(report)
}
fn clear(root: &Path, selected: &[&str], cancel: &AtomicBool) -> Result<u64, String> {
    // Validate before creating a lease directory, then recheck under the lock.
    inspect(root, cancel)?;
    let _lease = crate::powered::build::lease_at(root, cancel)?;
    let report = inspect(root, cancel)?;
    let mut removed = 0;
    for group in report.groups.iter().filter(|g| selected.contains(&g.id)) {
        for path in &group.paths {
            cancelled(cancel)?;
            fs::remove_dir_all(path).map_err(|e|format!("Could not finish clearing {}: {e}. Some cache may already have been removed; remaining files can be retried.",path.display()))?;
        }
        removed += group.bytes;
    }
    Ok(removed)
}
pub(crate) fn busy(editor: &Editor) -> bool {
    editor.cache.open || editor.cache.clear.is_some()
}
pub(crate) fn begin(editor: &mut Editor) {
    editor.cache.open = true;
    if editor.cache.scan.is_some() || editor.cache.clear.is_some() {
        return;
    }
    editor.cache.report = None;
    editor.cache.reset = Default::default();
    editor.cache.previous = None;
    editor.cache.message = None;
    editor.cache.error = None;
    match crate::bindings::artifact_directory() {
        Ok(root) => editor.cache.scan = Some(Job::spawn(move |cancel| inspect(&root, &cancel))),
        Err(error) => editor.cache.error = Some(error),
    }
}
pub(crate) fn cancel(editor: &mut Editor) {
    if editor.cache.clear.is_some() {
        editor.cache.open = false;
    } else {
        let reset_layout = editor.cache.reset_layout;
        editor.cache = State {
            reset_layout,
            ..Default::default()
        };
    }
}
pub(crate) fn poll(editor: &mut Editor) {
    if let Some(result) = editor.cache.scan.as_mut().and_then(Job::poll) {
        editor.cache.scan = None;
        editor.cache.refit = true;
        match result {
            Ok(report) => editor.cache.report = Some(report),
            Err(e) => editor.cache.error = Some(e),
        }
    }
    if let Some(result) = editor.cache.clear.as_mut().and_then(Job::poll) {
        editor.cache.clear = None;
        editor.cache.refit = true;
        match result {
            Ok(_) => {
                let reset = editor.cache.pending_reset.take().unwrap_or_default();
                if reset.any() {
                    let next = editor.preferences.reset(reset);
                    if let Err(error) = next.save() {
                        editor.cache.error = Some(format!(
                            "Build cache cleared, but settings were not reset: {error}"
                        ));
                        return;
                    }
                    editor.cache.previous = Some(std::mem::replace(&mut editor.preferences, next));
                    editor.preferences.configure_view(&mut editor.view);
                    editor.cache.reset_layout = reset.layout;
                }
                let message = if reset.any() {
                    "Cleared cache and reset the selected settings."
                } else {
                    "Cleared the selected build cache."
                };
                tracing::info!("{message}");
                editor.cache.message = Some(message.into());
                editor.cache.report = None;
            }
            Err(e) => editor.cache.error = Some(e),
        }
    }
}
/// Remove egui's remembered panel sizes as well as the persisted layout.
pub(crate) fn reset_layout_context(ctx: &egui::Context, editor: &mut Editor) {
    if std::mem::take(&mut editor.cache.reset_layout) {
        ctx.data_mut(|d| {
            for id in ["structure", "app-console"] {
                d.remove::<egui::containers::panel::PanelState>(egui::Id::new(id));
            }
        });
    }
}
pub(crate) fn show(ctx: &egui::Context, editor: &mut Editor) {
    if !editor.cache.open {
        return;
    }
    let build_busy = editor.run.preparing
        || crate::driver_check::building(editor)
        || crate::software_check::building(editor)
        || crate::software_check::build_pending(editor)
        || editor
            .scenarios
            .snapshot
            .as_ref()
            .is_some_and(|s| s.phase == crate::scenario::task::Phase::Preparing);
    let mut confirm = false;
    let mut close = false;
    let mut undo = false;
    let has_draft = editor.has_editor_draft();
    widgets::dialog::show(ctx, "cache-manager", "Clear Cache and Settings", |ui| {
        if std::mem::take(&mut editor.cache.refit) {
            widgets::dialog::refit(ui.ctx());
        }
        widgets::dialog::header(
            ui,
            Icon::Clear,
            "Cache and saved settings",
            "Local Studio data",
        );
        widgets::dialog::body(ui, "cache-review", |ui| {
            ui.weak("Projects keep their dependency locks and recovery drafts. Active Runs retain their captured data.");
            ui.add_space(12.);
            if editor.cache.scan.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Measuring local cache…");
                });
            } else if editor.cache.clear.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Clearing cache…");
                });
                ui.weak("You can close this window while cleanup finishes.");
            } else if let Some(message) = &editor.cache.message {
                ui.colored_label(theme::SUCCESS.color(), message);
                if editor.cache.previous.is_some() {
                    undo =
                        widgets::action(ui, "Undo settings reset", widgets::Action::Ordinary, true)
                            .clicked();
                }
            } else if let Some(report) = &mut editor.cache.report {
                ui.weak("Selected for removal");
                ui.label(
                    egui::RichText::new(
                        if report.selected_bytes() == 0 && editor.cache.reset.any() {
                            "App settings".into()
                        } else {
                            file_size(report.selected_bytes())
                        },
                    )
                    .font(crate::ui::typography::semibold(28.)),
                );
                ui.weak(format!(
                    "{} of managed build cache on disk",
                    file_size(report.bytes())
                ));
                if report.bytes() == 0 {
                    ui.weak("The managed cache is already empty.");
                }
                ui.add_space(8.);
                ui.label(egui::RichText::new("Build cache").strong());
                for group in &mut report.groups {
                    let (icon, subtitle) = match group.id {
                        "drivers" => (
                            crate::ui::icons::Icon::Driver,
                            "Compiled Drivers for simulation Runs",
                        ),
                        "driver-checks" => (
                            crate::ui::icons::Icon::Check,
                            "Output from automatic code checks",
                        ),
                        "scenarios" => {
                            (crate::ui::icons::Icon::Scene, "Compiled Scenario programs")
                        }
                        "hardware-checks" => (Icon::Check, "Compiled Hardware checks"),
                        "cargo-resolution" => (Icon::FileCode, "Cached Cargo dependency lookups"),
                        _ => (
                            crate::ui::icons::Icon::FileCode,
                            "Temporary Rust build wrappers",
                        ),
                    };
                    ui.push_id(group.id, |ui| {
                        widgets::choice_card::SelectionRow {
                            title: group.name,
                            subtitle,
                            detail: &file_size(group.bytes),
                            icon: Some(icon),
                            enabled: group.bytes > 0,
                        }
                        .show(ui, &mut group.selected);
                    });
                }
                ui.add_space(12.);
                let reset = &mut editor.cache.reset;
                let selected = [reset.settings, reset.layout, reset.library]
                    .into_iter()
                    .filter(|selected| *selected)
                    .count();
                let title = if selected == 0 {
                    "Reset app settings".into()
                } else {
                    format!("Reset app settings ({selected} selected)")
                };
                widgets::dialog::disclosure(
                    ui,
                    &title,
                    egui::Id::new("cache-reset-settings"),
                    false,
                    |ui| {
                        for (id, title, subtitle, icon, value, enabled) in [
                            (
                                "preferences",
                                "Application preferences",
                                "Navigation, units, display scale and preferred tools",
                                crate::ui::icons::Icon::Settings,
                                &mut reset.settings,
                                !has_draft,
                            ),
                            (
                                "layout",
                                "Saved interface layout",
                                "Panel positions, sizes and detached windows",
                                crate::ui::icons::Icon::PanelLeft,
                                &mut reset.layout,
                                true,
                            ),
                            (
                                "library",
                                "Recent work & organization",
                                "Recent list, favorites, tags and sorting",
                                crate::ui::icons::Icon::Folder,
                                &mut reset.library,
                                true,
                            ),
                        ] {
                            ui.push_id(id, |ui| {
                            widgets::choice_card::SelectionRow { title, subtitle, detail: "Reset", icon: Some(icon), enabled }.show(ui, value)
                                .on_disabled_hover_text("Apply or cancel property drafts before resetting application preferences.");
                        });
                        }
                    },
                );
                if reset.any() {
                    ui.colored_label(
                        theme::WARNING.color(),
                        "Selected settings return to defaults.",
                    );
                }
                widgets::dialog::disclosure(
                    ui,
                    "Cache location",
                    egui::Id::new("cache-location"),
                    false,
                    |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(report.root.display().to_string())
                                    .small()
                                    .monospace(),
                            )
                            .wrap(),
                        );
                    },
                );
                if report.skipped > 0 {
                    ui.weak(if report.skipped == 1 {
                        "1 unrecognized item will stay in place.".into()
                    } else {
                        format!("{} unrecognized items will stay in place.", report.skipped)
                    });
                }
            }
            if build_busy {
                ui.colored_label(
                    theme::WARNING.color(),
                    "Wait for the current build or test preparation to finish before clearing.",
                );
            }
            if let Some(error) = &editor.cache.error {
                ui.colored_label(theme::ERROR.color(), error);
            }
        });
        let actions = widgets::dialog::Footer {
            accept: "",
            enabled: false,
            dismiss: if editor.cache.message.is_some() || editor.cache.clear.is_some() {
                "Close"
            } else {
                "Cancel"
            },
            remove: Some(widgets::dialog::Removal {
                label: if editor.cache.reset.any() { "Clear selected" } else { "Clear Cache" },
                enabled: !build_busy
                    && editor.cache.scan.is_none()
                    && editor.cache.clear.is_none()
                    && editor.cache.message.is_none()
                    && (editor.cache.reset.any() || editor.cache.report.as_ref().is_some_and(|r| r.selected_bytes() > 0)),
                help: "Clear only selected build categories and reset selected app settings. Project files and recovery drafts are kept.",
            }),
        }.show(ui);
        confirm = actions.remove;
        close = actions.dismiss;
    });
    if confirm && let Some(report) = &editor.cache.report {
        let root = report.root.clone();
        let selected: Vec<_> = report
            .groups
            .iter()
            .filter(|g| g.selected)
            .map(|g| g.id)
            .collect();
        editor.cache.error = None;
        editor.cache.pending_reset = Some(editor.cache.reset);
        editor.cache.clear = Some(Job::spawn(move |cancel| clear(&root, &selected, &cancel)));
    }
    if undo && let Some(previous) = editor.cache.previous.take() {
        match previous.save() {
            Ok(()) => {
                editor.preferences = previous;
                editor.preferences.configure_view(&mut editor.view);
                editor.cache.reset_layout = true;
                editor.cache.message = Some("Previous app settings restored".into());
            }
            Err(error) => {
                editor.cache.previous = Some(previous);
                editor.cache.error = Some(error);
            }
        }
    }
    if close {
        cancel(editor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ALL: &[&str] = &[
        "drivers",
        "driver-checks",
        "scenarios",
        "hardware-checks",
        "cargo-resolution",
        "packages",
    ];
    fn fixtures() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("cache");
        for (folder, _) in TARGETS {
            let path = root.join(folder);
            fs::create_dir_all(path.join("debug")).unwrap();
            fs::write(path.join("CACHEDIR.TAG"), TAG).unwrap();
            fs::write(path.join("debug/artifact"), vec![0; 128]).unwrap();
        }
        let package = root
            .join("packages")
            .join(format!("host-{}", "a".repeat(64)));
        fs::create_dir_all(package.join("src")).unwrap();
        fs::write(
            package.join("Cargo.toml"),
            format!(
                "[package]\nname='phoxal-captured-host'\n[lib]\nname='phoxal_captured_host_{}'\n",
                "a".repeat(64)
            ),
        )
        .unwrap();
        fs::write(package.join("src/lib.rs"), "generated host").unwrap();
        (dir, root)
    }

    #[test]
    fn executable_wrappers_are_disposable_only_with_the_matching_target() {
        let (_dir, root) = fixtures();
        let digest = "b".repeat(64);
        let package = root.join("packages").join(format!("native_host-{digest}"));
        fs::create_dir(&package).unwrap();
        let manifest = package.join("Cargo.toml");
        let source = format!(
            "[package]\nname='phoxal-captured-native_host'\n[[bin]]\nname='phoxal_captured_native_host_{digest}'\npath='src/main.rs'\n"
        );
        fs::write(&manifest, &source).unwrap();
        assert!(generated_package(&package));
        fs::write(&manifest, source.replace("src/main.rs", "src/custom.rs")).unwrap();
        assert!(!generated_package(&package));
    }

    #[cfg(unix)]
    #[test]
    fn sparse_vm_images_use_allocated_disk_blocks() {
        use std::{io::Write as _, os::unix::fs::MetadataExt as _};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("disk.img");
        let mut disk = fs::File::create(&path).unwrap();
        disk.write_all(&[1; 4096]).unwrap();
        disk.set_len(64 * 1024 * 1024).unwrap();
        let metadata = disk.metadata().unwrap();
        let allocated = size(&path, &AtomicBool::new(false)).unwrap();
        assert_eq!(allocated, metadata.blocks() * 512);
        assert!(allocated < metadata.len());
    }
    #[test]
    fn resetting_layout_releases_retained_panel_sizes_without_discarding_the_document() {
        let (_project, mut editor) = Editor::testing_rover();
        let source = editor.document().unwrap().digest();
        let ctx = egui::Context::default();
        for id in ["structure", "app-console"] {
            ctx.data_mut(|d| {
                d.insert_persisted(
                    egui::Id::new(id),
                    egui::containers::panel::PanelState {
                        outer_rect: egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(299., 360.),
                        ),
                    },
                )
            });
        }
        editor.cache.reset_layout = true;
        cancel(&mut editor);
        reset_layout_context(&ctx, &mut editor);
        for id in ["structure", "app-console"] {
            assert!(egui::containers::panel::PanelState::load(&ctx, egui::Id::new(id)).is_none());
        }
        assert!(!editor.cache.reset_layout);
        assert_eq!(editor.document().unwrap().digest(), source);
    }

    #[test]
    fn selected_categories_are_the_only_directories_removed() {
        for selected in ALL {
            let (_dir, root) = fixtures();
            let before = inspect(&root, &AtomicBool::new(false)).unwrap();
            let selected_bytes = before
                .groups
                .iter()
                .find(|g| g.id == *selected)
                .unwrap()
                .bytes;
            assert_eq!(clear(&root, &[], &AtomicBool::new(false)).unwrap(), 0);
            assert_eq!(
                clear(&root, &[*selected], &AtomicBool::new(false)).unwrap(),
                selected_bytes
            );
            for group in &before.groups {
                for path in &group.paths {
                    assert_eq!(
                        path.exists(),
                        group.id != *selected,
                        "{} must respect the selection",
                        group.name
                    );
                }
            }
            assert_eq!(
                inspect(&root, &AtomicBool::new(false)).unwrap().bytes(),
                before.bytes() - selected_bytes
            );
        }
    }
    #[test]
    fn clearing_removes_generated_artifacts_preserves_source_settings_recovery_and_unknown_items() {
        let (dir, root) = fixtures();
        for name in [
            "project/system.xml",
            "project/dependency-locks/wheel/simulation/aarch64-unknown-linux-gnu/Cargo.lock",
            "state/workbench.json",
            "project/.phoxal/recovery.json",
            "cache/packages/user-source/Cargo.toml",
            "cache/unrelated/file",
        ] {
            let path = dir.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "keep exactly").unwrap();
        }
        let before = inspect(&root, &AtomicBool::new(false)).unwrap();
        assert!(before.bytes() > 384);
        assert_eq!(before.skipped, 1);
        assert_eq!(
            clear(&root, ALL, &AtomicBool::new(false)).unwrap(),
            before.bytes()
        );
        assert_eq!(inspect(&root, &AtomicBool::new(false)).unwrap().bytes(), 0);
        for name in [
            "project/system.xml",
            "project/dependency-locks/wheel/simulation/aarch64-unknown-linux-gnu/Cargo.lock",
            "state/workbench.json",
            "project/.phoxal/recovery.json",
            "cache/packages/user-source/Cargo.toml",
            "cache/unrelated/file",
        ] {
            assert_eq!(
                fs::read_to_string(dir.path().join(name)).unwrap(),
                "keep exactly"
            );
        }
        let _next_build = crate::powered::build::lease_at(&root, &AtomicBool::new(false)).unwrap();
        assert!(root.join(".phoxal-cache.lock").is_file());
    }
    #[cfg(unix)]
    #[test]
    fn symlinked_cache_roots_targets_and_nested_directories_never_delete_external_data() {
        use std::os::unix::fs::symlink;
        let (dir, root) = fixtures();
        let outside = dir.path().join("project");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("source.xml"), "keep").unwrap();
        symlink(&outside, root.join("drivers/debug/source-link")).unwrap();
        fs::remove_dir_all(root.join("scenarios")).unwrap();
        symlink(&outside, root.join("scenarios")).unwrap();
        let alias = dir.path().join("alias");
        symlink(&root, &alias).unwrap();
        assert!(clear(&alias, ALL, &AtomicBool::new(false)).is_err());
        clear(&root, ALL, &AtomicBool::new(false)).unwrap();
        assert_eq!(
            fs::read_to_string(outside.join("source.xml")).unwrap(),
            "keep"
        );
        assert!(root.join("scenarios").is_symlink());
    }
    #[test]
    fn custom_cache_location_without_generated_markers_is_never_treated_as_a_project_to_remove() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("drivers")).unwrap();
        fs::write(root.join("drivers/Cargo.toml"), "authored").unwrap();
        let package = root
            .join("packages")
            .join(format!("host-{}", "b".repeat(64)));
        fs::create_dir_all(&package).unwrap();
        fs::write(package.join("Cargo.toml"), "[package]\nname='authored'").unwrap();
        assert_eq!(clear(root, ALL, &AtomicBool::new(false)).unwrap(), 0);
        assert_eq!(
            fs::read_to_string(root.join("drivers/Cargo.toml")).unwrap(),
            "authored"
        );
        assert!(package.join("Cargo.toml").is_file());
    }
    #[test]
    fn cancelled_cleanup_preserves_artifacts_and_a_busy_build_is_not_interrupted() {
        let (_dir, root) = fixtures();
        let bytes = inspect(&root, &AtomicBool::new(false)).unwrap().bytes();
        assert!(clear(&root, ALL, &AtomicBool::new(true)).is_err());
        let held = crate::powered::build::lease_at(&root, &AtomicBool::new(false)).unwrap();
        let mut cleanup = Job::spawn({
            let root = root.clone();
            move |cancel| clear(&root, ALL, &cancel)
        });
        std::thread::sleep(std::time::Duration::from_millis(40));
        assert!(cleanup.poll().is_none());
        assert_eq!(
            inspect(&root, &AtomicBool::new(false)).unwrap().bytes(),
            bytes
        );
        cleanup.cancelled.store(true, Ordering::Release);
        drop(held);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            if let Some(result) = cleanup.poll() {
                assert!(result.is_err());
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(
            inspect(&root, &AtomicBool::new(false)).unwrap().bytes(),
            bytes
        );
    }
    #[test]
    fn build_lease_holds_an_os_file_lock_until_drop() {
        let (_dir, root) = fixtures();
        let lease = crate::powered::build::lease_at(&root, &AtomicBool::new(false)).unwrap();
        let contender = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(root.join(".phoxal-cache.lock"))
            .unwrap();
        assert!(matches!(
            contender.try_lock(),
            Err(fs::TryLockError::WouldBlock)
        ));
        drop(lease);
        contender.try_lock().unwrap();
    }
    #[test]
    fn asynchronous_review_fits_its_report_once_and_disables_clearing_during_builds() {
        let (_cache_dir, root) = fixtures();
        let (_project, mut editor) = Editor::testing_rover();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("native-tool-window"), true);
            d.insert_temp(
                egui::Id::new("native-modal-id"),
                "cache-manager".to_string(),
            );
        });
        editor.cache.open = true;
        editor.cache.scan = Some(Job::spawn(move |cancel| inspect(&root, &cancel)));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while editor.cache.scan.is_some() {
            poll(&mut editor);
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let draw = |editor: &mut Editor, height| {
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(580., height),
                    )),
                    ..Default::default()
                },
                |ui| show(ui.ctx(), editor),
            );
            let disabled = output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .find(|(_, n)| n.label() == Some("Clear Cache"))
                .unwrap()
                .1
                .is_disabled();
            output.drop_without_applying_deltas();
            disabled
        };
        editor.run.preparing = true;
        assert!(draw(&mut editor, 200.));
        assert!(
            ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::new("native-modal-refit")))
                .unwrap()
        );
        let height = ctx
            .data(|d| d.get_temp::<f32>(egui::Id::new("native-modal-content-height")))
            .unwrap();
        assert!(
            height > 300.,
            "completed review must measure beyond its small loading surface: {height}"
        );
        editor.run.preparing = false;
        assert!(!draw(&mut editor, height));
        assert!(
            !ctx.data(|d| d.get_temp::<bool>(egui::Id::new("native-modal-refit")))
                .unwrap_or(false),
            "ordinary frames must retain the user's chosen window size"
        );
    }
    #[test]
    fn reviewed_clear_action_runs_to_completion_and_cancel_is_inert() {
        let (dir, root) = fixtures();
        fs::create_dir(dir.path().join("project")).unwrap();
        let mut session = crate::documents::DocumentSession::create(
            dir.path().join("project"),
            crate::source::Kind::System,
            phoxal::model::identity::DefinitionUid::from_bytes([209; 16]).unwrap(),
            "Cache review",
        )
        .unwrap();
        session.save().unwrap();
        let mut editor = Editor::testing(session);
        let original = editor.document().unwrap().digest();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        let draw = |editor: &mut Editor, events| {
            let out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(700., 650.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| show(ui.ctx(), editor),
            );
            let nodes = out
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .clone();
            out.drop_without_applying_deltas();
            nodes
        };
        let click = |editor: &mut Editor, label: &str| {
            draw(editor, vec![]);
            let nodes = draw(editor, vec![]);
            let target = nodes
                .iter()
                .find(|(_, n)| n.label() == Some(label))
                .unwrap()
                .0;
            draw(
                editor,
                vec![egui::Event::AccessKitActionRequest(
                    egui::accesskit::ActionRequest {
                        action: egui::accesskit::Action::Click,
                        target_tree: egui::accesskit::TreeId::ROOT,
                        target_node: target,
                        data: None,
                    },
                )],
            );
        };
        editor.cache.open = true;
        editor.cache.report = Some(inspect(&root, &AtomicBool::new(false)).unwrap());
        click(&mut editor, "Cancel");
        assert!(!editor.cache.open);
        assert!(root.join("drivers").exists());
        editor.cache.open = true;
        editor.cache.report = Some(inspect(&root, &AtomicBool::new(false)).unwrap());
        let names: Vec<_> = editor
            .cache
            .report
            .as_ref()
            .unwrap()
            .groups
            .iter()
            .map(|g| g.name)
            .collect();
        for name in names {
            click(&mut editor, name);
        }
        assert_eq!(editor.cache.report.as_ref().unwrap().selected_bytes(), 0);
        assert!(
            draw(&mut editor, vec![])
                .iter()
                .any(|(_, n)| n.label() == Some("Clear Cache") && n.is_disabled())
        );
        click(&mut editor, "Scenario builds");
        let selected_bytes = editor.cache.report.as_ref().unwrap().selected_bytes();
        let total = editor.cache.report.as_ref().unwrap().bytes();
        assert!(selected_bytes > 0 && selected_bytes < total);
        click(&mut editor, "Clear Cache");
        assert!(editor.cache.clear.is_some());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while editor.cache.clear.is_some() {
            poll(&mut editor);
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(
            editor
                .cache
                .message
                .as_ref()
                .unwrap()
                .starts_with("Cleared the selected build cache")
        );
        assert_eq!(
            inspect(&root, &AtomicBool::new(false)).unwrap().bytes(),
            total - selected_bytes
        );
        assert!(!root.join("scenarios").exists());
        assert!(root.join("drivers").exists());
        assert!(root.join("driver-checks").exists());
        assert!(
            fs::read_dir(root.join("packages"))
                .unwrap()
                .next()
                .is_some()
        );
        editor.preferences.pan_sensitivity = 2.5;
        editor.preferences.structure_width = 299.;
        editor.preferences.recents = vec![dir.path().join("keep-this/system.xml")];
        editor.cache = State::default();
        editor.cache.open = true;
        let mut report = inspect(&root, &AtomicBool::new(false)).unwrap();
        for group in &mut report.groups {
            group.selected = false;
        }
        editor.cache.report = Some(report);
        click(&mut editor, "Reset app settings");
        click(&mut editor, "Application preferences");
        click(&mut editor, "Clear selected");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while editor.cache.clear.is_some() {
            poll(&mut editor);
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(
            editor.preferences.pan_sensitivity,
            crate::state::Preferences::default().pan_sensitivity
        );
        assert_eq!(editor.preferences.structure_width, 299.);
        assert_eq!(
            editor.preferences.recents,
            vec![dir.path().join("keep-this/system.xml")]
        );
        assert!(root.join("drivers").exists());
        click(&mut editor, "Undo settings reset");
        assert_eq!(editor.preferences.pan_sensitivity, 2.5);
        assert_eq!(editor.document().unwrap().digest(), original);
    }
}
