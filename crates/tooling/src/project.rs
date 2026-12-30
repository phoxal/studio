//! Schema 1 Project entry points and owned definition paths.
use crate::format::xml::{Syntax, escape};
use crate::library::{Index, Release};
use crate::model::identity::{DefinitionUid, InstanceId, SourceDigest};
use crate::resolution::{MAX_DEFINITIONS, read_source, read_text};
use crate::source::{Kind, SCHEMA_VERSION, SourceDocument};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::ErrorKind,
    path::{Component, Path, PathBuf},
};

pub const MANIFEST: &str = "project.xml";
pub const DEPENDENCY_LOCKS: &str = "dependency-locks";

/// New packages declare their own files. A relocated design can retain the
/// original display unit, Library release and exact dependency identities.
pub fn manifest_source<'a>(
    uid: &DefinitionUid,
    name: &str,
    entry: &Path,
    files: impl Iterator<Item = &'a PathBuf>,
    settings: Option<&Project>,
) -> Result<String, String> {
    use std::fmt::Write as _;
    let directory = entry.parent().ok_or("Missing destination directory.")?;
    let relative = |path: &Path| -> Result<String, String> {
        let local = path
            .strip_prefix(directory)
            .ok()
            .and_then(Path::to_str)
            .ok_or("Only local definitions can be declared in a new Project.")?;
        definition_path(local)?;
        Ok(local.to_owned())
    };
    let mut xml = format!(
        r#"<project schema="{}" uid="{}" name="{}" entry="{}""#,
        SCHEMA_VERSION,
        uid,
        escape(name),
        escape(&relative(entry)?)
    );
    if let Some(unit) = settings.and_then(|project| project.length_unit) {
        write!(xml, " length_unit=\"{}\"", unit.as_str()).unwrap();
    }
    xml.push_str(">\n");
    for path in files {
        let local = relative(path)?;
        writeln!(xml, "  <definition path=\"{}\"/>", escape(&local)).unwrap();
    }
    if let Some(library) = settings.and_then(|project| project.library.as_ref()) {
        writeln!(
            xml,
            "  <library release=\"{}\" commit=\"{}\">",
            library.release.tag(),
            library.release.commit()
        )
        .unwrap();
        for (alias, uid) in &library.definitions {
            writeln!(xml, "    <dependency id=\"{alias}\" uid=\"{uid}\"/>").unwrap();
        }
        xml.push_str("  </library>\n");
    }
    xml.push_str("</project>\n");
    Ok(xml)
}

/// Effective application locks belong to the Project, outside individual Cargo packages.
pub fn is_dependency_lock_directory(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name == DEPENDENCY_LOCKS)
        && path
            .parent()
            .is_some_and(|parent| parent.join(MANIFEST).is_file())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LengthDisplayUnit {
    Metres,
    Millimetres,
}

impl LengthDisplayUnit {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Metres => "m",
            Self::Millimetres => "mm",
        }
    }

    pub const fn metres_per_unit(self) -> f64 {
        match self {
            Self::Metres => 1.,
            Self::Millimetres => 0.001,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Project {
    pub manifest: PathBuf,
    pub revision: SourceDigest,
    pub uid: DefinitionUid,
    pub name: String,
    /// An authored display preference. An unset value follows the Application default.
    pub length_unit: Option<LengthDisplayUnit>,
    /// The definition to open when the Project opens.
    pub entry: PathBuf,
    /// The sole locally owned System, when the Project has one.
    pub system: Option<PathBuf>,
    pub definitions: Vec<PathBuf>,
    pub library: Option<ProjectLibrary>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectLibrary {
    pub release: Release,
    pub definitions: BTreeMap<InstanceId, DefinitionUid>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryPin {
    pub uid: DefinitionUid,
    pub release: Release,
}

struct StagedDefinition<'a> {
    entry: &'a Path,
    relative: &'a str,
    kind: Kind,
}

impl LibraryPin {
    pub fn source(&self) -> Result<PathBuf, String> {
        Ok(Index::open(&self.release)?
            .by_uid(&self.uid)?
            .1
            .path
            .clone())
    }

    pub fn project_source(&self, owner: &Path) -> Result<PathBuf, String> {
        let index = Index::scan(&self.release.project_source(owner)?)?;
        Ok(index.by_uid(&self.uid)?.1.path.clone())
    }
}

/// Paths passed by definition resolution are already canonical.
pub fn directory(path: &Path) -> Option<&Path> {
    path.parent()?
        .ancestors()
        .take_while(|parent| {
            !parent
                .file_name()
                .is_some_and(|name| name == crate::library::BUNDLED_CACHE)
        })
        .find(|parent| parent.join(MANIFEST).is_file())
}

/// Recognize an explicit Project directory or manifest without searching ancestors.
pub fn reference_directory(path: &Path) -> Option<&Path> {
    if path.is_dir() && path.join(MANIFEST).is_file() {
        Some(path)
    } else if path.file_name().is_some_and(|name| name == MANIFEST) {
        path.parent()
    } else {
        None
    }
}

impl Project {
    pub fn require_system(&self) -> Result<&Path, String> {
        self.system
            .as_deref()
            .ok_or_else(|| format!("{} does not declare a System", self.manifest.display()))
    }

    pub fn validate_library(&self) -> Result<(), String> {
        let Some(library) = self
            .library
            .as_ref()
            .filter(|pin| !pin.definitions.is_empty())
        else {
            return Ok(());
        };
        let owner = self.manifest.parent().ok_or("Project has no directory.")?;
        let index = Index::scan(&library.release.project_source(owner)?)?;
        for (alias, uid) in &library.definitions {
            index
                .by_uid(uid)
                .map_err(|error| format!("{alias}: {error}"))?;
        }
        Ok(())
    }

    pub fn library_pin(&self, alias: &InstanceId) -> Option<LibraryPin> {
        let library = self.library.as_ref()?;
        Some(LibraryPin {
            uid: library.definitions.get(alias)?.clone(),
            release: library.release.clone(),
        })
    }

    /// Update the General settings of the captured Project manifest.
    pub fn with_general(
        &self,
        before: &str,
        name: &str,
        length_unit: Option<LengthDisplayUnit>,
    ) -> Result<(Self, String), String> {
        if name.trim().is_empty() {
            return Err("Enter a Project name.".into());
        }
        let mut syntax = self.manifest_syntax(before)?;
        if syntax
            .root()
            .attribute("name")
            .is_none_or(|field| field.value() != name)
        {
            syntax = syntax
                .set_attribute(0, "name", name)
                .map_err(|error| error.to_string())?;
        }
        match (
            syntax.root().attribute("length_unit"),
            length_unit.map(LengthDisplayUnit::as_str),
        ) {
            (Some(current), None) => {
                syntax = syntax
                    .edit(&[(current.span(), String::new())])
                    .map_err(|error| error.to_string())?;
            }
            (current, Some(unit)) if current.is_none_or(|field| field.value() != unit) => {
                syntax = syntax
                    .set_attribute(0, "length_unit", unit)
                    .map_err(|error| error.to_string())?;
            }
            _ => {}
        }
        let after = syntax.source().to_owned();
        let candidate = Self::parse(&self.manifest, &after, None)
            .map_err(|error| format!("{}: {error}", self.manifest.display()))?;
        if candidate.uid != self.uid
            || candidate.entry != self.entry
            || candidate.system != self.system
            || candidate.definitions != self.definitions
            || candidate.library != self.library
        {
            return Err("The Project's owned source or Library snapshot changed. Reopen the Project and try again.".into());
        }
        Ok((candidate, after))
    }

    /// Append a typed Library dependency to the captured manifest and validate the result.
    pub fn with_library_pin(
        &self,
        before: &str,
        alias: &InstanceId,
        pin: &LibraryPin,
    ) -> Result<(Self, String), String> {
        let syntax = self.manifest_syntax(before)?;
        let dependency = format!("    <dependency id=\"{alias}\" uid=\"{}\"/>", pin.uid);
        let (parent, record) = if let Some(library) = &self.library {
            if library.release != pin.release {
                return Err(format!(
                    "This Project pins Library {} at {}.",
                    library.release.tag(),
                    library.release.commit()
                ));
            }
            let parent = syntax
                .elements()
                .iter()
                .position(|element| element.parent() == Some(0) && element.name() == "library")
                .ok_or("The Project Library snapshot changed.")?;
            (parent, dependency)
        } else {
            (
                0,
                format!(
                    "  <library release=\"{}\" commit=\"{}\">\n{dependency}\n  </library>",
                    pin.release.tag(),
                    pin.release.commit()
                ),
            )
        };
        self.append_manifest_record(syntax, parent, &record, None)
    }

    /// Replace the exact snapshot while preserving the Project's declared definitions and aliases.
    pub fn with_library_release(
        &self,
        before: &str,
        release: &Release,
    ) -> Result<(Self, String), String> {
        let library = self
            .library
            .as_ref()
            .ok_or("This Project has no pinned Library snapshot.")?;
        if &library.release == release {
            return Err("This Project already uses the selected Library snapshot.".into());
        }
        let syntax = self.manifest_syntax(before)?;
        let parent = syntax
            .elements()
            .iter()
            .position(|element| element.parent() == Some(0) && element.name() == "library")
            .ok_or("The Project Library snapshot changed.")?;
        let syntax = syntax
            .set_attribute(parent, "release", release.tag())
            .and_then(|syntax| syntax.set_attribute(parent, "commit", release.commit()))
            .map_err(|error| error.to_string())?;
        let after = syntax.source().to_owned();
        let candidate = Self::parse(&self.manifest, &after, None)
            .map_err(|error| format!("{}: {error}", self.manifest.display()))?;
        if candidate.entry != self.entry
            || candidate.system != self.system
            || candidate.definitions != self.definitions
            || candidate
                .library
                .as_ref()
                .map(|library| &library.definitions)
                != Some(&library.definitions)
        {
            return Err(
                "The Project's owned source or Library aliases changed. Reopen it and try again."
                    .into(),
            );
        }
        Ok((candidate, after))
    }

    /// Register a valid Component staged for an atomic Project save.
    /// The file must be absent and its destination directory must already be reserved.
    pub fn with_component(
        &self,
        before: &str,
        planned_entry: &Path,
        definition: &SourceDocument,
    ) -> Result<(Self, String), String> {
        if definition.kind() != Kind::Component {
            return Err("Only a Component can be registered by this import.".into());
        }
        self.with_definition(before, planned_entry, definition)
    }

    /// Register Components and Behaviors or retract Components during an assembly save.
    pub fn with_assembly_changes(
        &self,
        before: &str,
        additions: &[(&Path, &SourceDocument)],
        removals: &BTreeSet<PathBuf>,
    ) -> Result<String, String> {
        let mut syntax = self.manifest_syntax(before)?;
        let package = self.manifest.parent().ok_or("Project has no directory")?;
        for path in removals {
            if path == &self.entry
                || !self.definitions.contains(path)
                || read_source(path)?.kind() != Kind::Component
            {
                return Err(format!(
                    "Cannot retract the Project Component declaration at {}.",
                    path.display()
                ));
            }
            let relative = path
                .strip_prefix(package)
                .ok()
                .and_then(Path::to_str)
                .ok_or("Choose a Component path inside this Project.")?;
            let record = syntax
                .elements()
                .iter()
                .position(|element| {
                    element.name() == "definition"
                        && element.parent() == Some(0)
                        && element
                            .attribute("path")
                            .is_some_and(|attribute| attribute.value() == relative)
                })
                .ok_or("A retracted Component lacks a matching Project declaration.")?;
            let span = syntax.elements()[record].span();
            let bytes = syntax.source().as_bytes();
            // An ordinary save appends one newline, the indented declaration
            // and a trailing newline. Retract exactly those bytes on Undo.
            if span.start >= 3
                && bytes.get(span.start - 3..span.start) == Some(b"\n  ")
                && bytes.get(span.end) == Some(&b'\n')
            {
                syntax = syntax
                    .edit(&[(span.start - 3..span.end + 1, String::new())])
                    .map_err(|error| error.to_string())?;
            } else {
                syntax = syntax
                    .remove_element(record)
                    .map_err(|error| error.to_string())?;
            }
        }
        let mut staged = Vec::with_capacity(additions.len());
        for &(path, document) in additions {
            if !matches!(document.kind(), Kind::Component | Kind::Behavior) {
                return Err(
                    "Only Components and Behaviors can be registered by this transaction.".into(),
                );
            }
            let definition = self.staged_definition(path, document)?;
            let record = format!("  <definition path=\"{}\"/>", escape(definition.relative));
            syntax = syntax
                .append_child(0, &record)
                .map_err(|error| error.to_string())?;
            staged.push(definition);
        }
        let after = syntax.source().to_owned();
        let candidate = Self::parse_with_staged(&self.manifest, &after, &staged)?;
        if candidate.entry != self.entry || candidate.system != self.system {
            return Err(
                "The Project's startup or System changed during assembly registration.".into(),
            );
        }
        Ok(after)
    }

    /// Register a valid Behavior staged for an atomic Project save.
    /// The file must be absent and its destination directory must already be reserved.
    pub fn with_behavior(
        &self,
        before: &str,
        planned_entry: &Path,
        definition: &SourceDocument,
    ) -> Result<(Self, String), String> {
        if definition.kind() != Kind::Behavior {
            return Err("Only a Behavior can be registered by this import.".into());
        }
        self.with_definition(before, planned_entry, definition)
    }

    /// Register the only local System at the Project root.
    pub fn with_system(
        &self,
        before: &str,
        definition: &SourceDocument,
    ) -> Result<(Self, String), String> {
        if self.system.is_some() {
            return Err("This Project already owns a System.".into());
        }
        if definition.kind() != Kind::System {
            return Err("A Project System requires a System definition.".into());
        }
        let package = self.manifest.parent().ok_or("Project has no directory")?;
        self.with_definition(before, &package.join(Kind::System.entry()), definition)
    }

    /// Register a Scene staged in a reserved Project Scene directory.
    pub fn with_scene(
        &self,
        before: &str,
        planned_entry: &Path,
        definition: &SourceDocument,
    ) -> Result<(Self, String), String> {
        self.with_world(before, planned_entry, definition, Kind::Scene, "scenes")
    }

    /// Register a Scenario staged in a reserved Project Scenario directory.
    pub fn with_scenario(
        &self,
        before: &str,
        planned_entry: &Path,
        definition: &SourceDocument,
    ) -> Result<(Self, String), String> {
        self.with_world(
            before,
            planned_entry,
            definition,
            Kind::Scenario,
            "scenarios",
        )
    }

    fn with_world(
        &self,
        before: &str,
        planned_entry: &Path,
        definition: &SourceDocument,
        kind: Kind,
        collection: &str,
    ) -> Result<(Self, String), String> {
        let directory = self
            .manifest
            .parent()
            .ok_or("Project has no directory")?
            .join(collection);
        if definition.kind() != kind
            || planned_entry
                .file_name()
                .is_none_or(|name| name != kind.entry())
            || planned_entry.parent().and_then(Path::parent) != Some(directory.as_path())
        {
            return Err(format!(
                "Choose a {} at {collection}/<folder>/{}.",
                kind.label(),
                kind.entry()
            ));
        }
        self.with_definition(before, planned_entry, definition)
    }

    fn with_definition(
        &self,
        before: &str,
        planned_entry: &Path,
        definition: &SourceDocument,
    ) -> Result<(Self, String), String> {
        let staged = self.staged_definition(planned_entry, definition)?;
        let record = format!("  <definition path=\"{}\"/>", escape(staged.relative));
        let (project, after) =
            self.append_manifest_record(self.manifest_syntax(before)?, 0, &record, Some(staged))?;
        let system = if definition.kind() == Kind::System {
            Some(planned_entry)
        } else {
            self.system.as_deref()
        };
        if project.entry != self.entry || project.system.as_deref() != system {
            return Err("The Project's owned source changed. Reopen it and try again.".into());
        }
        Ok((project, after))
    }

    fn staged_definition<'a>(
        &self,
        planned_entry: &'a Path,
        definition: &SourceDocument,
    ) -> Result<StagedDefinition<'a>, String> {
        let kind = definition.kind();
        if let Some(issue) = definition.issues().first() {
            return Err(format!("{}:{}", planned_entry.display(), issue.diagnostic));
        }
        let package = self.manifest.parent().ok_or("Project has no directory")?;
        let relative = planned_entry
            .strip_prefix(package)
            .ok()
            .and_then(Path::to_str)
            .ok_or("Choose a definition path inside this Project.")?;
        definition_path(relative)?;
        let parent = planned_entry
            .parent()
            .ok_or("Definition has no directory")?;
        let file = planned_entry
            .file_name()
            .ok_or("Definition has no filename")?;
        let canonical = parent
            .canonicalize()
            .map_err(|error| format!("{}: {error}", parent.display()))?
            .join(file);
        if relative.chars().any(char::is_control)
            || canonical.as_os_str() != planned_entry.as_os_str()
            || !parent.is_dir()
            || directory(planned_entry) != Some(package)
            || self
                .manifest
                .file_name()
                .is_none_or(|name| name != MANIFEST)
            || !self
                .manifest
                .symlink_metadata()
                .is_ok_and(|file| file.is_file())
        {
            return Err(format!(
                "Use an ordinary {} path owned by this Project.",
                kind.label()
            ));
        }
        match planned_entry.symlink_metadata() {
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{}: {error}", planned_entry.display())),
            Ok(_) => {
                return Err(format!(
                    "The {} path already exists: {}",
                    kind.label(),
                    planned_entry.display()
                ));
            }
        }
        Ok(StagedDefinition {
            entry: planned_entry,
            relative,
            kind,
        })
    }

    fn manifest_syntax(&self, before: &str) -> Result<Syntax, String> {
        if SourceDigest::capture(before.as_bytes()) != self.revision {
            return Err("The Project manifest changed. Reopen the Project and try again.".into());
        }
        Syntax::parse(before).map_err(|error| error.to_string())
    }

    fn append_manifest_record(
        &self,
        syntax: Syntax,
        parent: usize,
        record: &str,
        staged: Option<StagedDefinition<'_>>,
    ) -> Result<(Self, String), String> {
        let syntax = syntax
            .append_child(parent, record)
            .map_err(|error| error.to_string())?;
        let after = syntax.source().to_owned();
        let project = Self::parse(&self.manifest, &after, staged)
            .map_err(|error| format!("{}: {error}", self.manifest.display()))?;
        Ok((project, after))
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path
            .as_ref()
            .canonicalize()
            .map_err(|error| error.to_string())?;
        let manifest = if path.is_dir() {
            path.ancestors()
                .map(|dir| dir.join(MANIFEST))
                .find(|path| path.is_file())
                .ok_or_else(|| format!("No project.xml in {}", path.display()))?
        } else if path.file_name().is_some_and(|name| name == MANIFEST) {
            path
        } else {
            return Err("Choose a Project directory or project.xml.".into());
        };
        let text = read_text(&manifest, crate::format::MAX_BYTES)?;
        Self::parse(&manifest, &text, None)
            .map_err(|error| format!("{}: {error}", manifest.display()))
    }

    fn parse(
        manifest: &Path,
        text: &str,
        staged: Option<StagedDefinition<'_>>,
    ) -> Result<Self, String> {
        Self::parse_with_staged(manifest, text, staged.as_slice())
    }

    fn parse_with_staged(
        manifest: &Path,
        text: &str,
        staged: &[StagedDefinition<'_>],
    ) -> Result<Self, String> {
        let syntax = Syntax::parse(text).map_err(|error| error.to_string())?;
        let root = syntax.root();
        let error = |element, message: &str| syntax.diagnostic(element, message).to_string();
        let required = |element: usize, field: &str| {
            syntax.elements()[element]
                .attribute(field)
                .map(|attribute| attribute.value())
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| error(element, &format!("missing Project {field}")))
        };
        if root.name() != "project" || required(0, "schema")? != SCHEMA_VERSION {
            return Err(error(0, "expected a schema 1 Project"));
        }
        if root.attributes().iter().any(|attribute| {
            !["schema", "uid", "name", "entry", "length_unit"].contains(&attribute.name())
        }) {
            return Err(error(0, "unsupported Project attribute"));
        }
        let uid =
            DefinitionUid::new(required(0, "uid")?).map_err(|_| error(0, "invalid Project UID"))?;
        let name = required(0, "name")?.to_owned();
        let length_unit = match root.attribute("length_unit").map(|field| field.value()) {
            None => None,
            Some("m") => Some(LengthDisplayUnit::Metres),
            Some("mm") => Some(LengthDisplayUnit::Millimetres),
            Some(_) => return Err(error(0, "Project length_unit must be m or mm")),
        };
        let package = manifest.parent().ok_or("Project has no directory")?;
        let entry = local_definition(package, required(0, "entry")?)
            .map_err(|message| error(0, &message))?;
        let mut system = None;
        let mut definitions = Vec::new();
        let mut library: Option<(usize, ProjectLibrary)> = None;
        let mut seen = BTreeSet::new();
        if syntax.elements().len() > MAX_DEFINITIONS + 1 {
            return Err(error(0, "Project definition limit exceeded"));
        }
        for (index, child) in syntax.elements().iter().enumerate().skip(1) {
            if child.name() == "library" && child.parent() == Some(0) {
                if library.is_some() {
                    return Err(error(
                        index,
                        "a Project can pin at most one Library snapshot",
                    ));
                }
                if child
                    .attributes()
                    .iter()
                    .any(|attribute| !["release", "commit"].contains(&attribute.name()))
                {
                    return Err(error(index, "unsupported Library snapshot attribute"));
                }
                let release = Release::new(required(index, "release")?, required(index, "commit")?)
                    .map_err(|message| error(index, &message))?;
                library = Some((
                    index,
                    ProjectLibrary {
                        release,
                        definitions: BTreeMap::new(),
                    },
                ));
                continue;
            }
            if child.name() == "dependency" {
                let Some((parent, library)) = &mut library else {
                    return Err(error(
                        index,
                        "a Library dependency requires a pinned snapshot",
                    ));
                };
                if child.parent() != Some(*parent)
                    || child
                        .attributes()
                        .iter()
                        .any(|attribute| !["id", "uid"].contains(&attribute.name()))
                {
                    return Err(error(
                        index,
                        "expected a UID dependency inside the Library snapshot",
                    ));
                }
                let alias = InstanceId::new(required(index, "id")?)
                    .map_err(|_| error(index, "invalid Library dependency ID"))?;
                let uid = DefinitionUid::new(required(index, "uid")?)
                    .map_err(|_| error(index, "invalid Library definition UID"))?;
                if library.definitions.insert(alias, uid).is_some() {
                    return Err(error(index, "duplicate Library dependency ID"));
                }
                continue;
            }
            if child.name() != "definition"
                || child.parent() != Some(0)
                || child
                    .attributes()
                    .iter()
                    .any(|attribute| attribute.name() != "path")
            {
                return Err(error(index, "expected an owned Project definition path"));
            }
            let relative = required(index, "path")?;
            let (path, kind) = match staged.iter().find(|staged| staged.relative == relative) {
                Some(staged) => (staged.entry.to_path_buf(), staged.kind),
                None => {
                    let path = local_definition(package, relative)
                        .map_err(|message| error(index, &message))?;
                    let document = read_source(&path).map_err(|message| error(index, &message))?;
                    (path, document.kind())
                }
            };
            if !seen.insert(path.clone()) {
                return Err(error(index, "duplicate Project definition path"));
            }
            if kind == Kind::System {
                if system.is_some() {
                    return Err(error(index, "a Project can own at most one System"));
                }
                system = Some((index, path.clone()));
            }
            definitions.push(path);
        }
        if syntax
            .texts()
            .iter()
            .any(|text| !text.value().trim().is_empty())
        {
            return Err(error(0, "Project fields use attributes"));
        }
        if !seen.contains(&entry) {
            return Err(error(
                0,
                "Project entry must be one of its declared definitions",
            ));
        }
        let system_entry = Kind::System.entry();
        if let Some((index, path)) = &system
            && (required(*index, "path")? != system_entry || path != &package.join(system_entry))
        {
            return Err(error(
                *index,
                "the Project System must be declared at root system.xml",
            ));
        }
        Ok(Self {
            manifest: manifest.to_path_buf(),
            revision: SourceDigest::capture(text.as_bytes()),
            uid,
            name,
            length_unit,
            entry,
            system: system.map(|(_, path)| path),
            definitions,
            library: library.map(|(_, library)| library),
        })
    }
}

pub fn revision(path: &Path) -> Result<SourceDigest, String> {
    read_text(path, crate::format::MAX_BYTES).map(|text| SourceDigest::capture(text.as_bytes()))
}

fn definition_path(relative: &str) -> Result<&Path, String> {
    let path = Path::new(relative);
    if path.extension().is_none_or(|extension| extension != "xml")
        || path.file_name().is_some_and(|name| name == MANIFEST)
        || path
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(format!(
            "expected a Project-owned XML definition path, found {relative}"
        ));
    }
    Ok(path)
}

fn local_definition(package: &Path, relative: &str) -> Result<PathBuf, String> {
    let path = package
        .join(definition_path(relative)?)
        .canonicalize()
        .map_err(|error| format!("{relative}: {error}"))?;
    if !path.is_file() || directory(&path) != Some(package) {
        return Err(format!(
            "{relative} does not name a file owned by this Project"
        ));
    }
    Ok(path)
}
