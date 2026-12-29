//! Mutable project sessions over the source tooling's immutable documents.
mod behavior;
mod catalog;
mod definition;
mod general;
mod library_fetch;
mod library_pin;
mod library_update;
#[cfg(unix)]
pub mod ownership;
mod reuse;
mod save;
mod scenario;
mod session;
mod system;

pub use behavior::{starter_behavior_definition, starter_behavior_rust_files};
pub use catalog::{
    LibraryCatalog, builtin_library_catalog, builtin_library_directory, catalog_source,
    library_catalog, library_directory,
};
pub use definition::{create_owned_behavior, create_owned_component, create_owned_scene};
pub use general::save_project_general;
pub use library_fetch::{fetch_library, fetch_project_library};
pub use library_pin::ensure_library_pin;
pub use library_update::{LibraryUpdate, LibraryUpdateDependency, plan_library_update};
pub use reuse::{
    CopyPlan, PublishedCopy, ScenarioPackage, copy_installed_component, ensure_builtin_behavior,
    ensure_builtin_component, plan_project_from_system,
};
pub use save::{recover, recover_source};
pub use scenario::{ScenarioProgramPackage, create_owned_scenario};
pub use session::{
    ComponentDraft, ConflictChoice, DocumentSession, DocumentState, DraftKey, MAX_SOURCE_BYTES,
    ProjectEditPreview, ProjectEditRevision, ProjectEdits, RecoveredSource, Selection,
    rust_library_file, rust_manifest, starter_rust_manifest,
};
pub use system::create_owned_system;
