//! Native main-thread File/Edit/View menus for root documents.
use crate::app::{Editor, Intent, PickerPurpose, UiAction};
use crate::source::Kind;
use bevy::prelude::*;
use bevy_egui::EguiContexts;
use muda::{
    Menu, MenuItem, PredefinedMenuItem, Submenu,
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
pub(crate) struct NativeMenu {
    _menu: Menu,
    recents: Submenu,
    paths: Vec<PathBuf>,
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
    fn new() -> Result<Self, muda::Error> {
        let menu = Menu::new();
        let mut items = BTreeMap::new();
        let app = Submenu::new("Phoxal", true);
        app.append(&PredefinedMenuItem::about(Some("About Phoxal"), None))?;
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
        add(
            &app,
            &mut items,
            "quit",
            "Quit Phoxal",
            Some((Code::KeyQ, false)),
        )?;
        menu.append(&app)?;
        let file = Submenu::new("File", true);
        let new = Submenu::new("New", true);
        for (id, label, key) in [
            ("component", "Component…", None),
            ("system", "System…", Some((Code::KeyN, false))),
            ("scenario", "Scenario…", None),
            ("scene", "Scene…", None),
        ] {
            add(&new, &mut items, id, label, key)?;
        }
        file.append(&new)?;
        add(
            &file,
            &mut items,
            "open",
            "Open…",
            Some((Code::KeyO, false)),
        )?;
        let recents = Submenu::new("Open Recent", true);
        file.append(&recents)?;
        file.append(&PredefinedMenuItem::separator())?;
        add(&file, &mut items, "save", "Save", Some((Code::KeyS, false)))?;
        add(
            &file,
            &mut items,
            "close",
            "Close Root",
            Some((Code::KeyW, false)),
        )?;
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
        menu.append(&edit)?;
        let view = Submenu::new("View", true);
        for (id, label) in [
            ("console", "Toggle Console"),
            ("grid", "Toggle Grid"),
            ("orthographic", "Toggle Orthographic"),
            ("frame", "Frame Selection"),
            ("properties", "Definition Properties"),
        ] {
            add(&view, &mut items, id, label, None)?;
        }
        menu.append(&view)?;
        let window = Submenu::new("Window", true);
        window.append_items(&[
            &PredefinedMenuItem::minimize(None),
            &PredefinedMenuItem::maximize(None),
            &PredefinedMenuItem::fullscreen(None),
        ])?;
        menu.append(&window)?;
        window.set_as_windows_menu_for_nsapp();
        menu.init_for_nsapp();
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
            paths: Vec::new(),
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
            for (index, path) in editor.preferences.recents.iter().take(20).enumerate() {
                self.recents.append(&MenuItem::with_id(
                    format!("recent-{index}"),
                    path.display().to_string(),
                    true,
                    None,
                ))?;
            }
            self.paths = editor.preferences.recents.clone();
        }
        for id in ["save", "close", "properties"] {
            self.items[id].set_enabled(editor.session.is_some());
        }
        let blocked = crate::ui::modal::blocks_owner(editor);
        let designing = editor.design_draft.is_some();
        for (id, item) in &self.items {
            if !matches!(
                id.as_str(),
                "close"
                    | "quit"
                    | "undo"
                    | "redo"
                    | "cut"
                    | "copy"
                    | "paste"
                    | "all"
                    | "save"
                    | "properties"
            ) {
                item.set_enabled(
                    !blocked
                        && !(designing
                            && matches!(
                                id.as_str(),
                                "component" | "system" | "scenario" | "scene" | "open"
                            )),
                );
            }
        }
        self.recents.set_enabled(!blocked && !designing);
        let save = &self.items["save"];
        let label = if crate::try_system::active(editor) {
            "Save as Scenario…"
        } else if editor.untitled() {
            "Save…"
        } else {
            "Save"
        };
        if save.text() != label {
            save.set_text(label);
        }
        save.set_enabled(!blocked && editor.can_save_work());
        self.items["properties"].set_enabled(!blocked && editor.session.is_some());
        self.items["close"].set_enabled(editor.session.is_some() || editor.native_modal.is_some());
        for (id, redo) in [("undo", false), ("redo", true)] {
            self.items[id].set_enabled(
                text_edit_focused || crate::workbench::history_available(editor, redo),
            );
        }
        Ok(())
    }
}
pub fn setup(world: &mut World) {
    match NativeMenu::new() {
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
        match event.id.0.as_str() {
            "component" => editor.new_document(Kind::Component),
            "system" => editor.new_document(Kind::System),
            "scenario" => editor.begin_create(Kind::Scenario),
            "scene" => editor.new_document(Kind::Scene),
            "open" => editor.picker(PickerPurpose::Open),
            "save" => {
                if let Err(e) = editor.save_work() {
                    editor.fail(e);
                }
            }
            "close" => {
                if let Some(id) = editor.native_modal.clone() {
                    crate::workbench::cancel_native_dialog(&mut editor, &id);
                } else {
                    editor.request(Intent::Close);
                }
            }
            "quit" => editor.request(Intent::Quit),
            "settings" => editor.settings = true,
            "clear-cache" => crate::cache_ui::begin(&mut editor),
            "undo" => editor.native_actions.push(UiAction::Undo),
            "redo" => editor.native_actions.push(UiAction::Redo),
            "cut" => editor.native_actions.push(UiAction::Cut),
            "copy" => editor.native_actions.push(UiAction::Copy),
            "paste" => editor.native_actions.push(UiAction::Paste),
            "all" => editor.native_actions.push(UiAction::SelectAll),
            "console" => crate::workbench::toggle_console(&mut editor),
            "grid" => {
                let ground = crate::viewport::captured_ground(&editor);
                let visible = !editor.view.grid_visible(ground);
                editor.view.set_grid_visible(ground, visible);
            }
            "orthographic" => editor.view.orthographic = !editor.view.orthographic,
            "frame" => crate::viewport::fit(&mut editor),
            "properties" => editor.properties = true,
            id => {
                if let Some(index) = id
                    .strip_prefix("recent-")
                    .and_then(|s| s.parse::<usize>().ok())
                    && let Some(path) = menu.paths.get(index)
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
