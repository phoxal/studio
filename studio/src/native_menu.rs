//! Native macOS menus and routing to Studio commands.
use crate::{
    app::{Editor, Intent, UiAction},
    workbench::{
        self,
        file_actions::{FileAction, recent_label},
    },
};
use bevy::prelude::*;
use bevy_egui::EguiContexts;
use muda::{
    CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu,
    accelerator::{Accelerator, Code, Modifiers},
};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    path::PathBuf,
    rc::{Rc, Weak},
    sync::atomic::{AtomicUsize, Ordering},
};
struct EditRouting {
    menu: Menu,
    custom: Submenu,
    cocoa: Submenu,
    native: bool,
}
impl EditRouting {
    fn set_native(&mut self, native: bool) -> Result<(), muda::Error> {
        if native == self.native {
            return Ok(());
        }
        // Cocoa inserts Writing Tools and AutoFill inside Edit. Never remove its
        // children by source indices: replace the complete known top-level slot.
        let _ = self.menu.remove_at(2);
        self.menu
            .insert(if native { &self.cocoa } else { &self.custom }, 2)?;
        if native
            && let Some(marker) = objc2::MainThreadMarker::new()
            && let Some(menu) = objc2_app_kit::NSApplication::sharedApplication(marker).mainMenu()
            && let Some(edit) = menu.itemAtIndex(2).and_then(|item| item.submenu())
        {
            // Unlike custom egui actions, Cocoa actions need responder validation
            // for text fields hosted by the native file-panel service.
            edit.setAutoenablesItems(true);
            edit.update();
        }
        self.native = native;
        Ok(())
    }
}
// AppKit menus are main-thread objects. Picker creation needs the same owner before
// Cocoa takes keyboard focus, including when no Bevy frame runs inside its sheet.
thread_local! { static EDIT_ROUTING: RefCell<Weak<RefCell<EditRouting>>> = const {RefCell::new(Weak::new())}; }
static DIALOGS: AtomicUsize = AtomicUsize::new(0);
pub struct DialogLease;
impl Drop for DialogLease {
    fn drop(&mut self) {
        DIALOGS.fetch_sub(1, Ordering::Release);
    }
}
pub fn begin_dialog() -> DialogLease {
    DIALOGS.fetch_add(1, Ordering::AcqRel);
    EDIT_ROUTING.with(|routing| {
        if let Some(routing) = routing.borrow().upgrade()
            && let Err(error) = routing.borrow_mut().set_native(true)
        {
            tracing::error!(%error, "Cannot route native dialog editing");
        }
    });
    DialogLease
}
const FILE_ACTIONS: [(&str, FileAction, Option<Code>); 6] = [
    ("new-project", FileAction::NewProject, Some(Code::KeyN)),
    ("open", FileAction::Open, Some(Code::KeyO)),
    ("library", FileAction::Library, None),
    ("save", FileAction::Save, Some(Code::KeyS)),
    ("release", FileAction::Release, None),
    ("show-folder", FileAction::ShowFolder, None),
];
const DEFINITION_IDS: [&str; 7] = [
    "definition-details",
    "copy-definition",
    "copy-progress",
    "bill-of-materials",
    "related-scenarios",
    "folder-tests",
    "close-preview",
];
const STANDALONE_IDS: [&str; 5] = [
    "new-system",
    "new-component",
    "new-scene",
    "new-scenario",
    "new-behavior",
];

fn file_action(id: &str) -> Option<FileAction> {
    FILE_ACTIONS
        .into_iter()
        .find(|(name, _, _)| *name == id)
        .map(|(_, action, _)| action)
        .or_else(|| {
            DEFINITION_IDS
                .into_iter()
                .zip(FileAction::DEFINITION)
                .find_map(|(name, action)| (name == id).then_some(action))
        })
        .or_else(|| {
            STANDALONE_IDS
                .into_iter()
                .zip(FileAction::STANDALONE)
                .find_map(|(name, kind)| (name == id).then_some(FileAction::NewStandalone(kind)))
        })
        .or_else(|| (id == "project-settings").then_some(FileAction::ProjectSettings))
}

pub(crate) struct NativeMenu {
    _menu: Menu,
    recents: Submenu,
    standalone: Submenu,
    definition: Submenu,
    paths: Vec<PathBuf>,
    recent_ids: BTreeMap<String, PathBuf>,
    recent_revision: u64,
    checks: [CheckMenuItem; 4],
    items: BTreeMap<String, MenuItem>,
    edit: Rc<RefCell<EditRouting>>,
}
fn add(
    parent: &Submenu,
    items: &mut BTreeMap<String, MenuItem>,
    id: &str,
    label: &str,
    key: Option<(Code, bool)>,
) -> Result<(), muda::Error> {
    let accelerator = key.map(|(code, shift)| {
        Accelerator::new(
            if shift {
                Modifiers::META | Modifiers::SHIFT
            } else {
                Modifiers::META
            },
            code,
        )
    });
    let item = MenuItem::with_id(id, label, true, accelerator);
    parent.append(&item)?;
    items.insert(id.into(), item);
    Ok(())
}
impl NativeMenu {
    fn new(editor: &Editor) -> Result<Self, muda::Error> {
        let menu = Menu::new();
        let mut items = BTreeMap::new();
        let app = Submenu::new("Phoxal Studio", true);
        app.append(&PredefinedMenuItem::about(
            Some("About Phoxal Studio"),
            None,
        ))?;
        add(
            &app,
            &mut items,
            "settings",
            "Settings…",
            Some((Code::Comma, false)),
        )?;
        app.append(&PredefinedMenuItem::separator())?;
        add(
            &app,
            &mut items,
            "clear-cache",
            "Clear Cache and Settings…",
            None,
        )?;
        app.append(&PredefinedMenuItem::separator())?;
        app.append_items(&[
            &PredefinedMenuItem::hide(Some("Hide Phoxal Studio")),
            &PredefinedMenuItem::hide_others(None),
            &PredefinedMenuItem::show_all(None),
            &PredefinedMenuItem::separator(),
        ])?;
        add(
            &app,
            &mut items,
            "quit",
            "Quit Phoxal Studio",
            Some((Code::KeyQ, false)),
        )?;
        menu.append(&app)?;

        let file = Submenu::new("File", true);
        let mut add_file = |parent: &Submenu, id: &str| {
            let action = file_action(id).expect("Studio file command");
            let key = FILE_ACTIONS
                .into_iter()
                .find(|(name, _, _)| *name == id)
                .and_then(|(_, _, key)| key)
                .map(|code| (code, false));
            add(parent, &mut items, id, action.label(editor), key)
        };
        let standalone = Submenu::new("New Document", true);
        for id in STANDALONE_IDS {
            add_file(&standalone, id)?;
        }
        file.append(&standalone)?;
        add_file(&file, "open")?;
        let recents = Submenu::new("Open Recent", false);
        file.append(&recents)?;
        add_file(&file, "library")?;

        file.append(&PredefinedMenuItem::separator())?;
        add_file(&file, "save")?;
        add(
            &file,
            &mut items,
            "close",
            "Close Window",
            Some((Code::KeyW, false)),
        )?;
        file.append(&PredefinedMenuItem::separator())?;
        for id in ["project-settings", "release", "show-folder"] {
            add(
                &file,
                &mut items,
                id,
                file_action(id).unwrap().label(editor),
                None,
            )?;
        }
        let definition = Submenu::new("Definition", true);
        for id in DEFINITION_IDS {
            add(
                &definition,
                &mut items,
                id,
                file_action(id).unwrap().label(editor),
                None,
            )?;
        }
        file.append(&definition)?;
        menu.append(&file)?;
        let edit = Submenu::new("Edit", true);
        for (id, label, code, shift) in [
            ("undo", "Undo", Code::KeyZ, false),
            ("redo", "Redo", Code::KeyZ, true),
            ("cut", "Cut", Code::KeyX, false),
            ("copy", "Copy", Code::KeyC, false),
            ("paste", "Paste", Code::KeyV, false),
            ("all", "Select All", Code::KeyA, false),
        ] {
            add(&edit, &mut items, id, label, Some((code, shift)))?;
        }
        edit.append(&PredefinedMenuItem::separator())?;
        add(
            &edit,
            &mut items,
            "search-project",
            "Search Project…",
            Some((Code::KeyP, false)),
        )?;
        add(
            &edit,
            &mut items,
            "find-action",
            "Find Action…",
            Some((Code::KeyP, true)),
        )?;
        menu.append(&edit)?;

        let view = Submenu::new("View", true);
        let checks = [
            ("project-panel", "Show Project"),
            ("console", "Show Console"),
            ("grid", "Show Grid"),
            ("orthographic", "Orthographic Projection"),
        ]
        .map(|(id, label)| CheckMenuItem::with_id(id, label, true, false, None));
        view.append_items(&[&checks[0], &checks[1]])?;
        add(&view, &mut items, "work-area", "Maximize Work Area", None)?;
        view.append(&PredefinedMenuItem::separator())?;
        view.append_items(&[&checks[2], &checks[3]])?;
        add(&view, &mut items, "frame", "Frame Selection", None)?;
        add(&view, &mut items, "frame-all", "Frame All", None)?;
        view.append(&PredefinedMenuItem::separator())?;
        view.append(&PredefinedMenuItem::fullscreen(None))?;
        menu.append(&view)?;

        let window = Submenu::new("Window", true);
        window.append_items(&[
            &PredefinedMenuItem::minimize(None),
            &PredefinedMenuItem::maximize(None),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::bring_all_to_front(None),
        ])?;
        menu.append(&window)?;
        menu.init_for_nsapp();
        window.set_as_windows_menu_for_nsapp();
        let cocoa = Submenu::new("Edit", true);
        cocoa.append_items(&[
            &PredefinedMenuItem::undo(None),
            &PredefinedMenuItem::redo(None),
            &PredefinedMenuItem::cut(None),
            &PredefinedMenuItem::copy(None),
            &PredefinedMenuItem::paste(None),
            &PredefinedMenuItem::select_all(None),
        ])?;
        let edit = Rc::new(RefCell::new(EditRouting {
            menu: menu.clone(),
            custom: edit,
            cocoa,
            native: false,
        }));
        EDIT_ROUTING.with(|routing| *routing.borrow_mut() = Rc::downgrade(&edit));
        Ok(Self {
            _menu: menu,
            recents,
            standalone,
            definition,
            paths: Vec::new(),
            recent_ids: BTreeMap::new(),
            recent_revision: 0,
            checks,
            items,
            edit,
        })
    }
    fn sync(&mut self, editor: &Editor, text_edit_focused: bool) -> Result<(), muda::Error> {
        let native_edit = DIALOGS.load(Ordering::Acquire) > 0
            || objc2::MainThreadMarker::new().is_some_and(|marker| {
                let app = objc2_app_kit::NSApplication::sharedApplication(marker);
                app.modalWindow().is_some()
                    || app
                        .keyWindow()
                        .is_some_and(|window| window.isSheet() || window.attachedSheet().is_some())
            });
        self.edit.borrow_mut().set_native(native_edit)?;
        if self.paths != editor.preferences.recents {
            for _ in self.recents.items() {
                let _ = self.recents.remove_at(0);
            }
            self.recent_ids.clear();
            self.recent_revision = self.recent_revision.wrapping_add(1);
            let labels = editor
                .preferences
                .recents
                .iter()
                .take(20)
                .map(|path| recent_label(path))
                .collect::<Vec<_>>();
            for (index, (path, mut label)) in editor
                .preferences
                .recents
                .iter()
                .zip(labels.iter().cloned())
                .enumerate()
            {
                if labels.iter().filter(|other| **other == label).count() > 1 {
                    label = path.display().to_string();
                }
                let id = format!("recent-{}-{index}", self.recent_revision);
                self.recents
                    .append(&MenuItem::with_id(&id, label, true, None))?;
                self.recent_ids.insert(id, path.clone());
            }
            self.paths = editor.preferences.recents.clone();
        }
        self.standalone
            .set_enabled(FileAction::NewProject.available(editor));
        self.definition.set_enabled(
            FileAction::DEFINITION
                .into_iter()
                .any(|action| action.available(editor)),
        );
        let blocked = crate::ui::modal::blocks_owner(editor);
        let workbench = editor.session.is_some();
        let viewport = workbench::has_model_viewport(editor);
        let focused_window = editor.native_modal.is_some() || editor.native_utility_focus.is_some();
        let maximized = workbench::work_area_maximized(editor);
        self.recents
            .set_enabled(!self.recent_ids.is_empty() && FileAction::Open.available(editor));
        for (id, item) in &self.items {
            if let Some(action) = file_action(id) {
                let label = action.label(editor);
                if item.text() != label {
                    item.set_text(label);
                }
                item.set_enabled(action.available(editor));
                continue;
            }
            let enabled = match id.as_str() {
                "quit" => true,
                "close" => {
                    focused_window
                        || !blocked && (!workbench || FileAction::Close.available(editor))
                }
                "undo" => {
                    text_edit_focused || !blocked && workbench::history_available(editor, false)
                }
                "redo" => {
                    text_edit_focused || !blocked && workbench::history_available(editor, true)
                }
                "cut" | "paste" | "all" => text_edit_focused,
                "copy" => true, // Read-only labels own text selections too.
                "search-project" | "find-action" => {
                    !blocked && workbench::search::native_available(editor, id == "search-project")
                }
                "work-area" => {
                    !blocked && workbench && (maximized || !editor.has_active_editor_draft())
                }
                "frame" | "frame-all" => !blocked && viewport,
                _ => !blocked,
            };
            item.set_enabled(enabled);
        }
        let close = if focused_window || !workbench {
            "Close Window"
        } else {
            FileAction::Close.label(editor)
        };
        if self.items["close"].text() != close {
            self.items["close"].set_text(close);
        }
        let work_area = if maximized {
            "Restore Work Area"
        } else {
            "Maximize Work Area"
        };
        if self.items["work-area"].text() != work_area {
            self.items["work-area"].set_text(work_area);
        }
        let ground = crate::viewport::captured_ground(editor);
        for (item, (available, checked)) in self.checks.iter().zip([
            (
                workbench::activity::project_panel_available(editor),
                workbench::activity::project_panel_visible(editor),
            ),
            (workbench, workbench::console_visible(editor)),
            (viewport, editor.view.grid_visible(ground)),
            (viewport, editor.view.orthographic),
        ]) {
            item.set_enabled(!blocked && available);
            item.set_checked(checked);
        }
        Ok(())
    }
}
pub fn setup(world: &mut World) {
    match NativeMenu::new(world.resource::<Editor>()) {
        Ok(menu) => world.insert_non_send(menu),
        Err(error) => world.resource_mut::<Editor>().fail(error.to_string()),
    }
}
pub fn events(
    menu: Option<NonSendMut<NativeMenu>>,
    mut editor: ResMut<Editor>,
    mut contexts: EguiContexts,
) {
    let Some(mut menu) = menu else {
        return;
    };
    while let Ok(event) = muda::MenuEvent::receiver().try_recv() {
        // Accelerators and queued menu events obey the same owner admission as buttons.
        if crate::ui::modal::blocks_owner(&editor)
            && !matches!(
                event.id.0.as_str(),
                "close" | "quit" | "undo" | "redo" | "cut" | "copy" | "paste" | "all"
            )
        {
            continue;
        }
        let id = event.id.0.as_str();
        if let Some(action) = file_action(id) {
            action.invoke(&mut editor);
            continue;
        }
        if menu.items.get(id).is_some_and(|item| !item.is_enabled())
            || menu
                .checks
                .iter()
                .any(|item| item.id() == &event.id && !item.is_enabled())
        {
            continue;
        }
        match id {
            "close" => {
                if let Some(id) = editor.native_modal.clone() {
                    workbench::cancel_native_dialog(&mut editor, &id);
                } else if let Some(route) = &editor.native_utility_focus {
                    editor
                        .preferences
                        .panel_layouts
                        .update(route, |layout| layout.detached = false);
                } else if editor.session.is_some() {
                    FileAction::Close.invoke(&mut editor);
                } else {
                    editor.request(Intent::Quit);
                }
            }
            "quit" => editor.request(Intent::Quit),
            "settings" => crate::settings::open(&mut editor),
            "clear-cache" => crate::cache_ui::begin(&mut editor),
            "undo" => editor.native_actions.push(UiAction::Undo),
            "redo" => editor.native_actions.push(UiAction::Redo),
            "cut" => editor.native_actions.push(UiAction::Cut),
            "copy" => editor.native_actions.push(UiAction::Copy),
            "paste" => editor.native_actions.push(UiAction::Paste),
            "all" => editor.native_actions.push(UiAction::SelectAll),
            "search-project" | "find-action" => {
                workbench::search::open_native(&mut editor, id == "search-project")
            }
            "project-panel" => workbench::activity::toggle_project(&mut editor),
            "console" => workbench::toggle_console(&mut editor),
            "work-area" => workbench::toggle_work_area(&mut editor),
            "grid" => {
                let ground = crate::viewport::captured_ground(&editor);
                let visible = !editor.view.grid_visible(ground);
                editor.view.set_grid_visible(ground, visible);
            }
            "orthographic" => {
                let orthographic = !editor.view.orthographic;
                crate::viewport::set_camera_projection(&mut editor, orthographic);
            }
            "frame" => crate::viewport::fit(&mut editor),
            "frame-all" => crate::viewport::fit_all(&mut editor),
            id => {
                if let Some(path) = menu.recent_ids.get(id)
                    && FileAction::Open.available(&editor)
                {
                    editor.request(Intent::Open(path.clone()));
                }
            }
        }
    }
    let text_edit_focused = editor.native_modal.is_some()
        || contexts.ctx_mut().is_ok_and(|ctx| ctx.text_edit_focused());
    if let Err(error) = menu.sync(&editor, text_edit_focused) {
        tracing::error!(%error,"Cannot update native menus");
    }
}
