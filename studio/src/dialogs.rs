//! Native file and application selection, owned by the desktop.
use crate::preparation::Job;

/// Construct the sheet on the UI thread, then wait without blocking the app event loop.
/// In particular, native menu synchronization must continue while Cocoa edits a path.
pub fn pick_file(title: &str, label: &str, extensions: &[&str]) -> Job<Option<std::path::PathBuf>> {
    #[cfg(target_os = "macos")]
    let lease = crate::native_menu::begin_dialog();
    let selected = rfd::AsyncFileDialog::new()
        .set_title(title)
        .add_filter(label, extensions)
        .pick_file();
    Job::spawn(move |_| {
        #[cfg(target_os = "macos")]
        let _lease = lease;
        Ok(bevy::tasks::futures_lite::future::block_on(selected)
            .map(|file| file.path().to_path_buf()))
    })
}

pub(crate) fn save_file(
    title: &str,
    label: &str,
    extensions: &[&str],
    filename: &str,
) -> Job<Option<std::path::PathBuf>> {
    #[cfg(target_os = "macos")]
    let lease = crate::native_menu::begin_dialog();
    let selected = rfd::AsyncFileDialog::new()
        .set_title(title)
        .set_file_name(filename)
        .add_filter(label, extensions)
        .save_file();
    Job::spawn(move |_| {
        #[cfg(target_os = "macos")]
        let _lease = lease;
        Ok(bevy::tasks::futures_lite::future::block_on(selected)
            .map(|file| file.path().to_path_buf()))
    })
}

/// One source-opening action. AppKit supports selecting files and folders together.
/// Other supported desktops retain the file picker supplied by rfd.
pub fn pick_source(directory: Option<&std::path::Path>) -> Job<Option<std::path::PathBuf>> {
    pick_source_with_title("Open Phoxal source", directory)
}

pub(crate) fn pick_source_with_title(
    title: &str,
    directory: Option<&std::path::Path>,
) -> Job<Option<std::path::PathBuf>> {
    #[cfg(target_os = "macos")]
    let lease = crate::native_menu::begin_dialog();
    let dialog = rfd::AsyncFileDialog::new()
        .set_title(title)
        .add_filter("Phoxal source files", &["xml"]);
    let dialog = if let Some(directory) = directory {
        dialog.set_directory(directory)
    } else {
        dialog
    };
    #[cfg(target_os = "macos")]
    let selected = dialog.pick_file_or_folder();
    #[cfg(not(target_os = "macos"))]
    let selected = dialog.pick_file();
    Job::spawn(move |_| {
        #[cfg(target_os = "macos")]
        let _lease = lease;
        Ok(bevy::tasks::futures_lite::future::block_on(selected)
            .map(|file| file.path().to_path_buf()))
    })
}

#[cfg(target_os = "macos")]
pub fn pick_folder(title: &str) -> Job<Option<std::path::PathBuf>> {
    use objc2_app_kit::{NSApplication, NSModalResponseCancel, NSModalResponseOK, NSOpenPanel};
    use objc2_foundation::NSString;

    let Some(main) = objc2::MainThreadMarker::new() else {
        return Job::spawn(|_| Err("Folder selection requires the Studio window thread.".into()));
    };
    let lease = crate::native_menu::begin_dialog();
    let panel = NSOpenPanel::openPanel(main);
    panel.setTitle(Some(&NSString::from_str("Choose Folder")));
    panel.setMessage(Some(&NSString::from_str(title)));
    panel.setPrompt(Some(&NSString::from_str("Choose Folder")));
    panel.setCanChooseDirectories(true);
    panel.setCanChooseFiles(false);
    panel.setCanCreateDirectories(true);
    panel.setAllowsMultipleSelection(false);

    let (send, receive) = std::sync::mpsc::sync_channel(1);
    let selected = panel.clone();
    let complete = block2::RcBlock::new(move |response| {
        selected.orderOut(None);
        let result = if response == NSModalResponseOK {
            selected
                .URL()
                .and_then(|url| url.to_file_path())
                .filter(|path| path.is_dir())
                .map(Some)
                .ok_or_else(|| "Choose an existing folder.".into())
        } else if response == NSModalResponseCancel {
            Ok(None)
        } else {
            Err("Studio could not open the folder picker.".into())
        };
        let _ = send.try_send(result);
    });
    if let Some(owner) = NSApplication::sharedApplication(main).keyWindow() {
        panel.beginSheetModalForWindow_completionHandler(&owner, &complete);
    } else {
        panel.beginWithCompletionHandler(&complete);
    }
    Job::spawn(move |_| {
        let _lease = lease;
        receive
            .recv()
            .unwrap_or_else(|_| Err("Studio did not receive a folder selection.".into()))
    })
}

#[cfg(not(target_os = "macos"))]
pub fn pick_folder(title: &str) -> Job<Option<std::path::PathBuf>> {
    let selected = rfd::AsyncFileDialog::new().set_title(title).pick_folder();
    Job::spawn(move |_| {
        Ok(bevy::tasks::futures_lite::future::block_on(selected)
            .map(|file| file.path().to_path_buf()))
    })
}

/// The editor chooser accepts either an app bundle or an ordinary executable.
pub fn pick_external_tool(title: &str) -> Job<Option<std::path::PathBuf>> {
    #[cfg(target_os = "macos")]
    let lease = crate::native_menu::begin_dialog();
    let dialog = rfd::AsyncFileDialog::new()
        .set_title(title)
        .set_directory("/Applications");
    #[cfg(target_os = "macos")]
    let selected = dialog.pick_file_or_folder();
    #[cfg(not(target_os = "macos"))]
    let selected = dialog.pick_file();
    Job::spawn(move |_| {
        #[cfg(target_os = "macos")]
        let _lease = lease;
        Ok(bevy::tasks::futures_lite::future::block_on(selected)
            .map(|file| file.path().to_path_buf()))
    })
}
