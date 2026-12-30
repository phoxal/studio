//! Presentation preferences and explicitly recoverable drafts, separate from authored source.
use crate::camera::View;
use crate::documents::{DocumentSession, DraftKey};
use phoxal::model::identity::ObjectId;
use phoxal_tooling::resolution::MAX_DEFINITIONS;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

const DEFAULT_NEW_WORK_LOCATION: &str = "~/phoxal";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum NavigationInput {
    #[default]
    Automatic,
    Trackpad,
    Mouse,
}
impl NavigationInput {
    pub const ALL: [Self; 3] = [Self::Automatic, Self::Trackpad, Self::Mouse];
    pub fn label(self) -> &'static str {
        match self {
            Self::Automatic => "Automatic",
            Self::Trackpad => "Trackpad",
            Self::Mouse => "Mouse",
        }
    }
    pub fn help(self) -> &'static str {
        match self {
            Self::Automatic => "Use trackpad gestures and mouse wheel zoom with no mode switch.",
            Self::Trackpad => {
                "Two fingers pan, Shift + two fingers orbit, and pinch zooms. No click or mouse is required."
            }
            Self::Mouse => {
                "Wheel zooms, Shift + wheel pans, middle drag pans and right drag orbits."
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub(crate) enum Accent {
    Blue,
    Violet,
    Rose,
    Orange,
    Gold,
    Green,
    #[default]
    Teal,
    Slate,
}

impl Accent {
    pub(crate) const ALL: [Self; 8] = [
        Self::Blue,
        Self::Violet,
        Self::Rose,
        Self::Orange,
        Self::Gold,
        Self::Green,
        Self::Teal,
        Self::Slate,
    ];
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Blue => "Blue",
            Self::Violet => "Violet",
            Self::Rose => "Rose",
            Self::Orange => "Orange",
            Self::Gold => "Gold",
            Self::Green => "Green",
            Self::Teal => "Teal",
            Self::Slate => "Slate",
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MassUnit {
    #[default]
    Automatic,
    Grams,
    Kilograms,
}
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Interface {
    pub accent: Accent,
    pub comfortable: bool,
    pub toolbar_labels: bool,
    pub tooltips: bool,
    pub reduce_motion: bool,
}

impl Default for Interface {
    fn default() -> Self {
        Self {
            accent: Accent::default(),
            comfortable: false,
            toolbar_labels: true,
            tooltips: true,
            reduce_motion: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ViewDefaults {
    pub background: Appearance,
    pub grid: bool,
    pub grid_intensity: u8,
    pub axes: bool,
    pub joints: bool,
    pub capabilities: bool,
    pub contacts: bool,
    pub mass_centers: bool,
}

impl Default for ViewDefaults {
    fn default() -> Self {
        Self {
            background: Appearance::System,
            grid: true,
            grid_intensity: 50,
            axes: true,
            joints: false,
            capabilities: false,
            contacts: false,
            mass_centers: false,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub recents: Vec<PathBuf>,
    pub work_sort: WorkSort,
    pub work_metadata: BTreeMap<PathBuf, WorkMetadata>,
    pub tag_catalog: BTreeMap<String, TagDefinition>,
    pub(crate) project_explorer: ProjectExplorer,
    pub structure_width: f32,
    pub structure_collapsed: bool,
    pub inspector_hidden: bool,
    pub inspector_width: f32,
    pub(crate) controller_inputs: BTreeMap<String, Vec<String>>,
    pub inspection_height: f32,
    pub console_height: f32,
    pub(crate) blueprints: BTreeMap<String, crate::workbench::dashboard::Layout>,
    pub panel_layouts: crate::ui::panels::Layouts,
    pub(crate) appearance: Appearance,
    pub(crate) mass_unit: MassUnit,
    pub(crate) build_output_on_start: bool,
    pub(crate) console_capacity: usize,
    pub(crate) interface: Interface,
    pub(crate) view_defaults: ViewDefaults,
    pub(crate) reopen_last: bool,
    pub(crate) show_recents: bool,
    pub pan_sensitivity: f32,
    pub navigation_input: NavigationInput,
    pub invert_orbit_x: bool,
    pub invert_orbit_y: bool,
    pub new_work_location: String,
    pub orbit_sensitivity: f32,
    pub zoom_sensitivity: f32,
    pub length_unit: String,
    pub angle_unit: String,
    pub decimals: usize,
    pub code_editor: Option<crate::code_editor::Configuration>,
    pub solid_editor: Option<crate::code_editor::Configuration>,
    pub translation_snap: f64,
    pub angular_snap: f64,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) hardware_hosts: BTreeMap<PathBuf, HardwareHost>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) hardware_enrollments: BTreeMap<PathBuf, PendingHostEnrollment>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ProjectExplorer {
    pub width: f32,
    pub collapsed: bool,
    pub expanded: [bool; 5],
}

impl Default for ProjectExplorer {
    fn default() -> Self {
        Self {
            width: 240.,
            collapsed: true,
            expanded: [true; 5],
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct HardwareHost {
    pub address: std::net::SocketAddr,
    pub enrollment: PathBuf,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct PendingHostEnrollment {
    pub host_fingerprint: String,
    pub workstation_fingerprint: String,
    pub request: PathBuf,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            recents: Vec::new(),
            work_sort: WorkSort::default(),
            work_metadata: BTreeMap::new(),
            tag_catalog: BTreeMap::new(),
            project_explorer: ProjectExplorer::default(),
            structure_width: 248.,
            structure_collapsed: false,
            inspector_hidden: false,
            inspector_width: 284.,
            controller_inputs: BTreeMap::new(),
            inspection_height: 224.,
            console_height: 180.,
            blueprints: Default::default(),
            panel_layouts: Default::default(),
            appearance: Appearance::default(),
            mass_unit: MassUnit::default(),
            build_output_on_start: false,
            console_capacity: 500,
            interface: Interface::default(),
            view_defaults: ViewDefaults::default(),
            reopen_last: false,
            show_recents: true,
            pan_sensitivity: 1.,
            navigation_input: NavigationInput::default(),
            invert_orbit_x: false,
            invert_orbit_y: false,
            new_work_location: DEFAULT_NEW_WORK_LOCATION.into(),
            orbit_sensitivity: 0.008,
            zoom_sensitivity: 0.002,
            length_unit: "mm".into(),
            angle_unit: "deg".into(),
            decimals: 3,
            code_editor: None,
            solid_editor: None,
            translation_snap: 0.01,
            angular_snap: 15.,
            hardware_hosts: BTreeMap::new(),
            hardware_enrollments: BTreeMap::new(),
        }
    }
}
/// Local Recents metadata. Opening a file never edits the authored source.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkMetadata {
    pub favorite: bool,
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    opened_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) last_title: Option<String>,
}
impl WorkMetadata {
    pub(crate) fn last_opened(&self) -> Option<i64> {
        self.opened_at
    }

    pub(crate) fn opened_date(&self) -> Option<String> {
        let local =
            chrono::DateTime::from_timestamp(self.last_opened()?, 0)?.with_timezone(&chrono::Local);
        let calendar = local.naive_utc().checked_add_offset(*local.offset())?;
        Some(calendar.date().to_string())
    }
}
/// A tag retains its color across files and sessions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagDefinition {
    pub color: u8,
}
impl TagDefinition {
    pub fn random() -> Self {
        Self {
            color: uuid::Uuid::new_v4().as_bytes()[0] % crate::ui::theme::TAG_COLORS.len() as u8,
        }
    }
}
#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkSort {
    #[default]
    LastOpened,
    LastEdited,
    Name,
    Type,
    Location,
}
impl WorkSort {
    pub fn label(self) -> &'static str {
        match self {
            Self::LastOpened => "Last opened",
            Self::LastEdited => "Last edited",
            Self::Name => "Name",
            Self::Type => "Type",
            Self::Location => "Location",
        }
    }
}
pub(crate) fn state_directory() -> PathBuf {
    if let Some(path) = std::env::var_os("PHOXAL_STATE_DIR") {
        return path.into();
    }
    if cfg!(target_os = "macos") {
        PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
            .join("Library/Application Support/Phoxal Studio")
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")
            })
            .join("phoxal")
    }
}

pub(crate) fn resolve_work_location(location: &str) -> Result<PathBuf, String> {
    let location = location.trim();
    if location.is_empty() {
        return Err("Choose a location.".into());
    }
    let path = if location == "~" || location.starts_with("~/") {
        let home = std::env::var_os("HOME")
            .ok_or("Home folder is unavailable; choose an absolute location.")?;
        PathBuf::from(home).join(location.strip_prefix("~/").unwrap_or(""))
    } else {
        PathBuf::from(location)
    };
    if !path.is_absolute() {
        return Err("Use an absolute location or a home-relative path (~/).".into());
    }
    Ok(path)
}
/// User-selected app state, independent from generated builds and project recovery.
#[derive(Clone, Copy, Default)]
pub(crate) struct PreferenceReset {
    pub settings: bool,
    pub layout: bool,
    pub library: bool,
}
impl PreferenceReset {
    pub fn any(self) -> bool {
        self.settings || self.layout || self.library
    }
}
impl Preferences {
    pub fn load() -> Self {
        Self::load_at(&state_directory().join("workbench.json"))
    }
    fn load_at(path: &Path) -> Self {
        let mut preferences: Self = fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if preferences.new_work_location == "~/Projects/Phoxal" {
            preferences.new_work_location = DEFAULT_NEW_WORK_LOCATION.into();
        }
        preferences.ensure_tag_catalog();
        preferences
    }
    pub fn ensure_tag_catalog(&mut self) {
        for name in self.work_metadata.values().flat_map(|m| &m.tags) {
            self.tag_catalog
                .entry(name.clone())
                .or_insert_with(TagDefinition::random);
        }
    }
    pub fn save(&self) -> Result<(), String> {
        #[cfg(not(test))]
        {
            self.save_at(&state_directory().join("workbench.json"))
        }
        #[cfg(test)]
        Ok(())
    }
    fn save_at(&self, path: &Path) -> Result<(), String> {
        atomic_json(path, self)
    }
    /// Reset only selected owned fields; defaults automatically cover new ordinary preferences.
    pub(crate) fn reset(&self, choices: PreferenceReset) -> Self {
        let mut next = if choices.settings {
            Self::default()
        } else {
            self.clone()
        };
        let layout = if choices.layout {
            Self::default()
        } else {
            self.clone()
        };
        next.project_explorer = layout.project_explorer;
        next.structure_width = layout.structure_width;
        next.structure_collapsed = layout.structure_collapsed;
        next.inspector_hidden = layout.inspector_hidden;
        next.inspector_width = layout.inspector_width;
        next.inspection_height = layout.inspection_height;
        next.console_height = layout.console_height;
        next.panel_layouts = layout.panel_layouts;
        next.blueprints = layout.blueprints;
        let library = if choices.library {
            Self::default()
        } else {
            self.clone()
        };
        next.recents = library.recents;
        next.work_sort = library.work_sort;
        next.work_metadata = library.work_metadata;
        next.tag_catalog = library.tag_catalog;
        next
    }
    pub fn recent(&mut self, path: PathBuf) {
        self.recents.retain(|p| p != &path);
        self.recents.insert(0, path);
        self.recents.truncate(512);
        self.work_metadata
            .retain(|path, _| self.recents.contains(path));
    }
    pub(crate) fn opened(&mut self, session: &DocumentSession) {
        self.recent(session.entry.clone());
        let meta = self.work_metadata.entry(session.entry.clone()).or_default();
        meta.opened_at = Some(chrono::Utc::now().timestamp());
        meta.last_title = Some(session.root().header().name.clone());
    }

    pub(crate) fn recent_title(&self, path: &Path) -> Option<&str> {
        self.work_metadata.get(path)?.last_title.as_deref()
    }

    pub fn configure_view(&self, view: &mut View) {
        view.orbit_sensitivity = self.orbit_sensitivity;
        view.pan_sensitivity = self.pan_sensitivity;
        view.zoom_sensitivity = self.zoom_sensitivity;
        view.invert_x = self.invert_orbit_x;
        view.invert_y = self.invert_orbit_y;
    }
    pub fn view(&self) -> View {
        let defaults = self.view_defaults;
        let mut view = View {
            grid: defaults.grid,
            design_grid: defaults.grid,
            world_axes: defaults.axes,
            joint_markers: defaults.joints,
            capability_frames: defaults.capabilities,
            contact_marks: defaults.contacts,
            mass_centers: defaults.mass_centers,
            ..View::default()
        };
        self.configure_view(&mut view);
        view
    }
}
#[derive(Serialize, Deserialize)]
pub struct Recovery {
    #[serde(rename = "entry")]
    key: PathBuf,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    project_roots: BTreeSet<PathBuf>,
    files: Vec<RecoveryFile>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    rust_files: BTreeMap<PathBuf, (PathBuf, String, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    component_removals: Vec<RecoveryComponentRemoval>,
}
#[derive(Serialize, Deserialize)]
struct RecoveryFile {
    path: PathBuf,
    source: String,
    baseline: Option<String>,
    drafts: Vec<(Option<String>, String, String)>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecoveryComponentRemoval {
    path: PathBuf,
    baseline: String,
}
fn recovery_path(key: &Path) -> Result<PathBuf, String> {
    let parent = key.parent().ok_or("recovery owner has no directory")?;
    let cache = parent.join(".phoxal");
    if cache.exists()
        && !cache
            .canonicalize()
            .map_err(|e| e.to_string())?
            .starts_with(parent)
    {
        return Err("recovery directory escapes the root package".into());
    }
    let filename = key.file_name().ok_or("recovery owner has no file name")?;
    let name = if filename == phoxal_tooling::project::MANIFEST {
        std::ffi::OsString::from("project-recovery.json")
    } else {
        let mut name = filename.to_os_string();
        name.push(".recovery.json");
        name
    };
    let path = cache.join(name);
    if path
        .symlink_metadata()
        .is_ok_and(|m| m.file_type().is_symlink())
    {
        return Err("recovery file must not be a symbolic link".into());
    }
    Ok(path)
}

pub fn dirty(session: &DocumentSession) -> bool {
    source_dirty(session)
        || session
            .files()
            .values()
            .any(|source| !source.drafts.is_empty())
}

pub(crate) fn source_dirty(session: &DocumentSession) -> bool {
    session.recovered_sources().values().any(|f| f.dirty())
        || session.pending_component_removals().next().is_some()
        || session.files().values().any(|source| source.is_dirty())
}
impl Recovery {
    pub(crate) fn source_drafts(&self) -> impl Iterator<Item = (&Path, &str)> {
        self.rust_files
            .iter()
            .map(|(path, (_, _, text))| (path.as_path(), text.as_str()))
    }

    fn check_scope(&self, key: &Path) -> Result<(), String> {
        if self.key != key {
            return Err("recovery belongs to a different root".into());
        }
        if self.project_roots.len() > MAX_DEFINITIONS {
            return Err("recovery has too many Project definitions".into());
        }
        if self.component_removals.len() > MAX_DEFINITIONS {
            return Err("recovery has too many pending Component removals".into());
        }
        let mut removals = BTreeSet::new();
        for record in &self.component_removals {
            if !removals.insert(&record.path) {
                return Err(format!(
                    "recovery repeats Component removal {}",
                    record.path.display()
                ));
            }
        }
        Ok(())
    }

    /// Untitled documents have no recent-file entry. Offer the most recent
    /// interrupted edit before creating another starter room. A damaged or
    /// already open draft must not hide an older intact one.
    pub(crate) fn interrupted_drafts(folder: &Path) -> Vec<PathBuf> {
        let Ok(entries) = folder.canonicalize().and_then(fs::read_dir) else {
            return Vec::new();
        };
        let mut candidates: Vec<_> = entries
            .flatten()
            .filter(|item| item.file_type().is_ok_and(|kind| kind.is_dir()))
            .flat_map(|item| {
                ["scenario.xml", "scene.xml", "system.xml", "component.xml"]
                    .map(|name| item.path().join(name))
            })
            .filter_map(|path| {
                let recovery = recovery_path(&path).ok()?.metadata().ok()?;
                if !path.is_file() || !recovery.is_file() {
                    return None;
                }
                Some((recovery.modified().ok()?, path))
            })
            .collect();
        candidates.sort_unstable_by(|a, b| b.cmp(a));
        candidates.into_iter().map(|(_, path)| path).collect()
    }

    pub fn load(key: &Path) -> Result<Option<Self>, String> {
        let path = recovery_path(key)?;
        if !path.exists() {
            return Ok(None);
        }
        let size = fs::metadata(&path).map_err(|e| e.to_string())?.len();
        if size > 64 * 1024 * 1024 {
            return Err("recovery data exceeds its bound".into());
        }
        let value: Self = serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        value.check_scope(key)?;
        Ok(Some(value))
    }
    pub fn persist(session: &DocumentSession) -> Result<(), String> {
        Self::persist_checked(session, || Ok(()))
    }
    pub(crate) fn persist_checked(
        session: &DocumentSession,
        check: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let key = session.recovery_key();
        if !dirty(session) {
            check()?;
            return Self::discard(key);
        }
        let files = session
            .files()
            .iter()
            .filter(|(_, s)| s.is_dirty() || !s.drafts.is_empty())
            .map(|(path, s)| RecoveryFile {
                path: path.clone(),
                source: s.document.write(),
                baseline: s.baseline_source().map(ToString::to_string),
                drafts: s
                    .drafts
                    .iter()
                    .map(|(k, v)| {
                        (
                            k.object.as_ref().map(ToString::to_string),
                            k.field.clone(),
                            v.clone(),
                        )
                    })
                    .collect(),
            })
            .collect();
        let recovery = Self {
            key: key.to_path_buf(),
            rust_files: session
                .recovered_sources()
                .iter()
                .filter(|(_, f)| f.dirty())
                .map(|(path, f)| {
                    (
                        path.clone(),
                        (f.owner.clone(), f.baseline.clone(), f.text.clone()),
                    )
                })
                .collect(),
            project_roots: session.project_roots().map(Path::to_path_buf).collect(),
            files,
            component_removals: session
                .pending_component_removals()
                .map(|(path, baseline)| RecoveryComponentRemoval {
                    path: path.to_path_buf(),
                    baseline: baseline.to_owned(),
                })
                .collect(),
        };
        recovery.check_scope(key)?;
        atomic_json_checked(&recovery_path(key)?, &recovery, check)
    }
    pub fn discard(key: &Path) -> Result<(), String> {
        let path = recovery_path(key)?;
        if path.exists() {
            fs::remove_file(path).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    pub fn restore(&self, session: &DocumentSession) -> Result<DocumentSession, String> {
        self.check_scope(session.recovery_key())?;
        let mut session = session.clone();
        for path in &self.project_roots {
            session.admit_project_recovery_root(path)?;
        }
        // Establish edit scope from root and parent Includes before restoring their children.
        let entry = session.entry.clone();
        let is_root =
            |file: &RecoveryFile| file.path == entry || self.project_roots.contains(&file.path);
        let mut ordered: Vec<_> = self.files.iter().collect();
        ordered.sort_by_key(|file| (!is_root(file), file.path.components().count()));
        while !ordered.is_empty() {
            let remaining = ordered.len();
            let mut deferred = Vec::new();
            for file in ordered {
                if file.baseline.is_none()
                    && !session.files().contains_key(&file.path)
                    && !session.can_restore_new_component(&file.path)
                {
                    deferred.push(file);
                    continue;
                }
                let mut drafts = BTreeMap::new();
                for (object, field, value) in &file.drafts {
                    drafts.insert(
                        DraftKey {
                            object: object
                                .as_ref()
                                .map(ObjectId::new)
                                .transpose()
                                .map_err(|e| e.to_string())?,
                            field: field.clone(),
                        },
                        value.clone(),
                    );
                }
                session.restore_draft(&file.path, &file.source, file.baseline.clone(), drafts)?;
            }
            if deferred.len() == remaining {
                return Err(format!(
                    "Recovery cannot admit a new Component without its owning assembly: {}",
                    deferred[0].path.display()
                ));
            }
            ordered = deferred;
        }
        for (path, (owner, baseline, text)) in &self.rust_files {
            session.restore_rust_file(owner, path, baseline, text)?;
        }
        for record in &self.component_removals {
            session.restore_component_removal(&record.path, &record.baseline)?;
        }
        Ok(session)
    }
}
fn atomic_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    atomic_json_checked(path, value, || Ok(()))
}

fn atomic_json_checked(
    path: &Path,
    value: &impl Serialize,
    check: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let parent = path.parent().ok_or("state has no directory")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let temp = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    fs::write(&temp, bytes).map_err(|e| e.to_string())?;
    if let Err(error) = check() {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    fs::rename(temp, path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::{Edit, Reference};
    use phoxal::model::identity::{DefinitionUid, InstanceId};
    use phoxal_tooling::project::Project;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct Folder(PathBuf);
    impl Folder {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "phoxal-recovery-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path.canonicalize().unwrap())
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn definition(kind: &str, id: u8, name: &str) -> String {
        format!(
            "<{kind} schema=\"1\" uid=\"{}\" name=\"{name}\"/>",
            DefinitionUid::from_bytes([id; 16]).unwrap()
        )
    }

    fn project_fixture() -> (Folder, PathBuf, PathBuf, PathBuf) {
        let folder = Folder::new();
        let system = folder.0.join("system.xml");
        let sibling = folder.0.join("sibling.xml");
        let manifest = folder.0.join(phoxal_tooling::project::MANIFEST);
        fs::write(&system, definition("system", 1, "Robot")).unwrap();
        fs::write(&sibling, definition("component", 2, "Sibling")).unwrap();
        fs::write(
            &manifest,
            format!(
                r#"<project schema="1" uid="{}" name="Robot" entry="system.xml">
    <definition path="system.xml"/>
    <definition path="sibling.xml"/>
</project>"#,
                DefinitionUid::from_bytes([3; 16]).unwrap()
            ),
        )
        .unwrap();
        (folder, manifest, system, sibling)
    }

    fn finish_bracket(session: &mut DocumentSession, system: &Path) -> PathBuf {
        let (mut candidate, draft) = session
            .begin_component_draft(
                system,
                "Bracket",
                DefinitionUid::from_bytes([4; 16]).unwrap(),
                InstanceId::new("bracket").unwrap(),
            )
            .unwrap();
        candidate
            .apply(&draft.path, &[Edit::RenameRoot("Modeled bracket".into())])
            .unwrap();
        session
            .finish_component_draft(&draft, &candidate, None)
            .unwrap();
        draft.path
    }
    #[test]
    fn work_folder_default_migrates_without_overwriting_a_custom_location() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workbench.json");
        for (saved, expected) in [
            ("~/Projects/Phoxal", "~/phoxal"),
            ("~/Robotics", "~/Robotics"),
        ] {
            let preferences = Preferences {
                new_work_location: saved.into(),
                ..Default::default()
            };
            preferences.save_at(&path).unwrap();
            assert_eq!(Preferences::load_at(&path).new_work_location, expected);
        }
    }

    #[test]
    fn configuration_reset_is_selective_persisted_and_recovers_after_missing_or_invalid_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("profile/workbench.json");
        let mut original = Preferences {
            navigation_input: NavigationInput::Trackpad,
            pan_sensitivity: 2.,
            length_unit: "m".into(),
            structure_width: 299.,
            structure_collapsed: true,
            console_height: 360.,
            ..Default::default()
        };
        original.panel_layouts.update("console", |p| {
            p.detached = true;
            p.position = Some([230., 340.]);
        });
        original.recents.push(dir.path().join("project/system.xml"));
        original.work_metadata.insert(
            original.recents[0].clone(),
            WorkMetadata {
                favorite: true,
                tags: vec!["Review".into()],
                opened_at: Some(1_700_000_000),
                last_title: Some("Review".into()),
            },
        );
        original.ensure_tag_catalog();
        let before = serde_json::to_value(&original).unwrap();
        let defaults = serde_json::to_value(Preferences::default()).unwrap();
        for mask in 0..8 {
            let choices = PreferenceReset {
                settings: mask & 1 != 0,
                layout: mask & 2 != 0,
                library: mask & 4 != 0,
            };
            original.reset(choices).save_at(&path).unwrap();
            let loaded = serde_json::to_value(Preferences::load_at(&path)).unwrap();
            for (key, value) in before.as_object().unwrap() {
                let cleared = match key.as_str() {
                    "structure_width"
                    | "structure_collapsed"
                    | "inspector_width"
                    | "inspector_hidden"
                    | "inspection_height"
                    | "console_height"
                    | "blueprints"
                    | "panel_layouts" => choices.layout,
                    "recents" | "work_sort" | "work_metadata" | "tag_catalog" => choices.library,
                    _ => choices.settings,
                };
                assert_eq!(
                    &loaded[key],
                    if cleared { &defaults[key] } else { value },
                    "mask {mask}: {key}"
                );
            }
        }
        fs::remove_file(&path).unwrap();
        let fresh = Preferences::load_at(&path);
        assert_eq!(fresh.length_unit, "mm");
        assert_eq!(serde_json::to_value(&fresh).unwrap(), defaults);
        fresh.save_at(&path).unwrap();
        assert!(path.is_file());
        fs::write(&path, b"interrupted old settings").unwrap();
        assert_eq!(
            serde_json::to_value(Preferences::load_at(&path)).unwrap(),
            defaults
        );
        Preferences::load_at(&path).save_at(&path).unwrap();
        assert!(serde_json::from_slice::<Preferences>(&fs::read(&path).unwrap()).is_ok());
    }

    #[test]
    fn recovered_rust_drafts_save_once_and_never_overwrite_later_external_edits() {
        let folder = Folder::new();
        let owner = folder.0.join("behavior.xml");
        fs::write(
            &owner,
            format!(
                r#"<behavior schema="1" uid="{}" version="0.1.0" name="Draft" entry="Draft"/>"#,
                DefinitionUid::from_bytes([37; 16]).unwrap()
            ),
        )
        .unwrap();
        let manifest = folder.0.join("Cargo.toml");
        fs::write(&manifest, "[package]\nname='draft'\nversion='0.1.0'\n").unwrap();
        fs::create_dir(folder.0.join("src")).unwrap();
        let path = folder.0.join("src/lib.rs");
        let (original, draft, external) = ("// original", "// recovered", "// external");
        fs::write(&path, original).unwrap();
        let mut session = DocumentSession::open(&owner).unwrap();
        session
            .restore_rust_file(&owner, &path, original, draft)
            .unwrap();
        Recovery::persist(&session).unwrap();
        let recovery = Recovery::load(&owner).unwrap().unwrap();
        let saved = DocumentSession::open(&owner).unwrap();
        let mut restored = recovery.restore(&saved).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        assert!(dirty(&restored));
        fs::write(&path, external).unwrap();
        assert!(restored.save().is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), external);
        assert!(recovery.restore(&saved).is_err());
        assert_eq!(
            recovery.source_drafts().next(),
            Some((path.as_path(), draft))
        );
        fs::write(&path, original).unwrap();
        restored.save().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), draft);
        assert!(restored.recovered_sources().is_empty());
        assert!(!dirty(&recovery.restore(&saved).unwrap()));
        fs::write(&path, external).unwrap();
        restored.save().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), external);
        Recovery::persist(&restored).unwrap();
        assert!(Recovery::load(&owner).unwrap().is_none());
    }

    #[test]
    fn recovery_restores_source_and_field_drafts_without_overwriting_disk() {
        let folder = Folder::new();
        let path = folder.0.join("component.xml");
        let original = definition("component", 1, "Saved");
        fs::write(&path, &original).unwrap();
        let mut session = DocumentSession::open(&path).unwrap();
        session
            .apply(&path, &[Edit::RenameRoot("Unsaved".into())])
            .unwrap();
        session
            .set_draft(
                &path,
                DraftKey {
                    object: None,
                    field: "name".into(),
                },
                "Still typing".into(),
            )
            .unwrap();
        Recovery::persist(&session).unwrap();
        let recovery = Recovery::load(&path).unwrap().unwrap();
        let restored = recovery
            .restore(&DocumentSession::open(&path).unwrap())
            .unwrap();
        assert_eq!(restored.root().header().name, "Unsaved");
        assert_eq!(
            restored.files()[&path].drafts.values().next().unwrap(),
            "Still typing"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }
    #[test]
    fn recovery_retains_linked_drafts_but_never_grants_write_authority() {
        let folder = Folder::new();
        let child_dir = folder.0.join("part");
        fs::create_dir(&child_dir).unwrap();
        let child = child_dir.join("component.xml");
        let original = definition("component", 2, "Child");
        fs::write(&child, &original).unwrap();
        let root = folder.0.join("system.xml");
        fs::write(&root,format!("<system schema=\"1\" uid=\"{}\" name=\"Parent\"><include id=\"part\" ownership=\"owned\" path=\"part/component.xml\"/></system>",DefinitionUid::from_bytes([1;16]).unwrap())).unwrap();
        let mut session = DocumentSession::open(&root).unwrap();
        session
            .apply(&child, &[Edit::RenameRoot("Pending".into())])
            .unwrap();
        let mut reference = session.root().definition().children()[0].clone();
        reference.reference = Reference::External("part/component.xml".into());
        session
            .apply(&root, &[Edit::ReplaceInclude(reference)])
            .unwrap();
        Recovery::persist(&session).unwrap();
        let recovery = Recovery::load(&root).unwrap().unwrap();
        let mut restored = recovery
            .restore(&DocumentSession::open(&root).unwrap())
            .unwrap();
        assert_eq!(restored.files()[&child].document.header().name, "Pending");
        assert!(!restored.files()[&child].editable);
        assert!(restored.save().is_err());
        assert_eq!(fs::read_to_string(child).unwrap(), original);
    }

    #[test]
    fn project_recovery_admits_independent_roots_and_preserves_the_opened_root() {
        let folder = Folder::new();
        let system = folder.0.join("system.xml");
        let parts = folder.0.join("parts");
        fs::create_dir(&parts).unwrap();
        let bracket = parts.join("bracket.xml");
        let saved_system = definition("system", 1, "Robot");
        let saved_bracket = definition("component", 2, "Bracket");
        fs::write(&system, &saved_system).unwrap();
        fs::write(&bracket, &saved_bracket).unwrap();
        let manifest = folder.0.join("project.xml");
        fs::write(
            &manifest,
            format!(
                r#"<project schema="1" uid="{}" name="Robot" entry="system.xml">
    <definition path="system.xml"/>
    <definition path="parts/bracket.xml"/>
</project>"#,
                DefinitionUid::from_bytes([3; 16]).unwrap()
            ),
        )
        .unwrap();

        let mut session = DocumentSession::open(&system).unwrap();
        session
            .apply(&system, &[Edit::RenameRoot("Robot draft".into())])
            .unwrap();
        session
            .select_project_root(&bracket, &[crate::source::Kind::Component])
            .unwrap();
        session
            .apply(&bracket, &[Edit::RenameRoot("Bracket draft".into())])
            .unwrap();
        let field = DraftKey {
            object: None,
            field: "name".into(),
        };
        session
            .set_draft(&bracket, field.clone(), "Still typing".into())
            .unwrap();
        assert_eq!(session.recovery_key(), manifest);
        Recovery::persist(&session).unwrap();

        let reopened = DocumentSession::open(&system).unwrap();
        let mut recovery = Recovery::load(reopened.recovery_key()).unwrap().unwrap();
        let restored = recovery.restore(&reopened).unwrap();
        assert_eq!(restored.entry, system);
        assert_eq!(restored.root().header().name, "Robot draft");
        assert_eq!(
            restored.files()[&bracket].document.header().name,
            "Bracket draft"
        );
        assert_eq!(restored.files()[&bracket].drafts[&field], "Still typing");
        assert_eq!(fs::read_to_string(&system).unwrap(), saved_system);
        assert_eq!(fs::read_to_string(&bracket).unwrap(), saved_bracket);

        let undeclared = parts.join("undeclared.xml");
        fs::write(&undeclared, definition("component", 4, "Undeclared")).unwrap();
        recovery.project_roots.insert(undeclared);
        assert!(recovery.restore(&reopened).is_err());
        assert_eq!(reopened.root().header().name, "Robot");
        assert!(!reopened.files().contains_key(&bracket));
    }

    #[test]
    fn project_recovery_restores_component_creation_and_existing_drafts() {
        let (_folder, manifest, system, sibling) = project_fixture();
        let original_manifest = fs::read(&manifest).unwrap();
        let original_system = fs::read(&system).unwrap();
        let original_sibling = fs::read(&sibling).unwrap();
        let mut session = DocumentSession::open(&system).unwrap();
        session
            .apply(&system, &[Edit::RenameRoot("Robot draft".into())])
            .unwrap();
        session.admit_project_recovery_root(&sibling).unwrap();
        session
            .apply(&sibling, &[Edit::RenameRoot("Sibling draft".into())])
            .unwrap();
        let child = finish_bracket(&mut session, &system);
        let field = DraftKey {
            object: None,
            field: "name".into(),
        };
        session
            .set_draft(&child, field.clone(), "Still typing".into())
            .unwrap();
        Recovery::persist(&session).unwrap();

        let reopened = DocumentSession::open(&system).unwrap();
        let recovery = Recovery::load(reopened.recovery_key()).unwrap().unwrap();
        let mut restored = recovery.restore(&reopened).unwrap();
        assert_eq!(restored.root().header().name, "Robot draft");
        assert_eq!(
            restored.files()[&sibling].document.header().name,
            "Sibling draft"
        );
        assert_eq!(
            restored.files()[&child].document.header().name,
            "Modeled bracket"
        );
        assert_eq!(restored.files()[&child].drafts[&field], "Still typing");
        assert!(restored.files()[&child].editable);
        assert_eq!(
            restored.root().definition().children()[0].id.as_str(),
            "bracket"
        );
        assert!(!child.parent().unwrap().exists());
        assert_eq!(fs::read(&manifest).unwrap(), original_manifest);
        assert_eq!(fs::read(&system).unwrap(), original_system);
        assert_eq!(fs::read(&sibling).unwrap(), original_sibling);

        restored.save().unwrap();
        assert!(child.is_file());
        assert!(
            Project::open(&manifest)
                .unwrap()
                .definitions
                .contains(&child)
        );
    }

    #[test]
    fn project_recovery_retracts_only_the_exact_saved_component() {
        let (_folder, manifest, system, sibling) = project_fixture();
        let mut session = DocumentSession::open(&system).unwrap();
        let child = finish_bracket(&mut session, &system);
        session.save().unwrap();
        let saved_child = fs::read(&child).unwrap();
        let saved_manifest = fs::read(&manifest).unwrap();
        let saved_system = fs::read(&system).unwrap();
        assert!(session.undo().unwrap());
        session.admit_project_recovery_root(&sibling).unwrap();
        session
            .apply(&sibling, &[Edit::RenameRoot("Sibling draft".into())])
            .unwrap();
        Recovery::persist(&session).unwrap();

        let reopened = DocumentSession::open(&system).unwrap();
        let recovery = Recovery::load(reopened.recovery_key()).unwrap().unwrap();
        fs::write(&child, definition("component", 4, "External edit")).unwrap();
        assert!(recovery.restore(&reopened).is_err());
        assert!(reopened.files().contains_key(&child));
        assert!(!reopened.files().contains_key(&sibling));
        assert_eq!(fs::read(&manifest).unwrap(), saved_manifest);
        assert_eq!(fs::read(&system).unwrap(), saved_system);

        fs::write(&child, &saved_child).unwrap();
        let mut restored = recovery.restore(&reopened).unwrap();
        assert!(restored.root().definition().children().is_empty());
        assert_eq!(
            restored.files()[&sibling].document.header().name,
            "Sibling draft"
        );
        assert_eq!(
            restored
                .pending_component_removals()
                .map(|(path, _)| path)
                .collect::<Vec<_>>(),
            vec![child.as_path()]
        );
        assert_eq!(fs::read(&child).unwrap(), saved_child);
        assert_eq!(fs::read(&manifest).unwrap(), saved_manifest);
        assert_eq!(fs::read(&system).unwrap(), saved_system);

        restored.save().unwrap();
        assert!(!child.exists());
        assert!(
            !Project::open(&manifest)
                .unwrap()
                .definitions
                .contains(&child)
        );
        assert_eq!(
            DocumentSession::open(&sibling)
                .unwrap()
                .root()
                .header()
                .name,
            "Sibling draft"
        );
    }
}
