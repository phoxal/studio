//! Studio's window and rendering-free commands share one executable.

extern crate alloc;

use phoxal_geometry::{assembly, imported, mechanics};
use phoxal_project as documents;
use phoxal_runtime as runtime;
use phoxal_tooling::{bindings, format, model, resolution, resources, source};
use std::path::PathBuf;
use std::process::ExitCode;

mod analysis_ui;
mod app;
mod assembly_ui;
mod assets;
mod behavior_package;
mod cache_ui;
mod camera;
mod cli;
mod code_editor;
mod component_replacement;
mod construction;
mod diagnostics;
mod dialogs;
mod driver_check;
mod file_io;
mod integration_ui;
mod language;
mod library_cargo;
mod library_ui;
mod linux_setup;
mod mechanism_edit;
mod native_input;
#[cfg(target_os = "macos")]
mod native_menu;
mod powered;
mod preparation;
mod project_seed;
mod project_settings;
mod release;
mod reuse_ui;
mod run;
mod run_observation;
mod run_ui;
mod scenario;
mod scenario_ui;
mod scene_ui;
mod settings;
mod software_check;
mod state;
#[cfg(unix)]
mod studio_session;
#[cfg(test)]
#[path = "../../tests/support/test_data.rs"]
mod test_data;
mod try_system;
mod ui;
#[cfg(test)]
mod ui_qualification;
mod viewport;
mod workbench;

fn main() -> ExitCode {
    cli::dispatch(open_workbench)
}

fn open_workbench(root: Option<PathBuf>) -> ExitCode {
    use std::process::Termination as _;

    diagnostics::install();
    diagnostics::welcome();
    app::run(root).report()
}
