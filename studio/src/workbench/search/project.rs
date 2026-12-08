//! Search applied Project source and reveal exact authored identities.
use super::super::{
    activity::{self, Activity},
    develop, structure,
};
use crate::{
    app::Editor,
    preparation::Job,
    resolution::{self, Overlay, ResolvedRoot},
    source::{CadBase, Definition, Geometry, Kind, SourceDocument},
    ui::icons::Icon,
};
use bevy_egui::egui;
use phoxal::model::identity::{InstanceId, ObjectId, SourceDigest};
use phoxal_tooling::project::Project;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) struct Entry {
    pub(super) label: String,
    pub(super) detail: String,
    pub(super) icon: Icon,
    site: Arc<Site>,
    focus: Focus,
}

#[derive(Default)]
pub(super) struct Index {
    pub(super) rows: Vec<Entry>,
    pub(super) skipped: usize,
}

struct Site {
    project: Arc<PathBuf>,
    root: PathBuf,
    scope: Vec<InstanceId>,
    source: PathBuf,
    digest: SourceDigest,
    kind: Kind,
}

enum Focus {
    Definition,
    Object(ObjectId),
    Cad { solid: ObjectId, feature: ObjectId },
    Software(develop::SearchTarget),
    TestProgram(ObjectId),
}

impl Site {
    fn verify(&self, root: &ResolvedRoot) -> Result<(), String> {
        let same_occurrence = if self.scope.is_empty() {
            self.source == root.entry
        } else {
            root.occurrences.iter().any(|occurrence| {
                occurrence.path.instances == self.scope && occurrence.source == self.source
            })
        };
        if self.root == root.entry
            && same_occurrence
            && root.definitions.get(&self.source).is_some_and(|source| {
                source.document.kind() == self.kind && source.document.digest() == self.digest
            })
        {
            Ok(())
        } else {
            Err("This search result changed. Reopen Search Project to refresh it.".into())
        }
    }

    fn location(&self) -> String {
        let folder = self
            .project
            .parent()
            .expect("Project manifest has a parent");
        if self.scope.is_empty() {
            relative(&self.source, folder)
        } else {
            format!(
                "{} / {}",
                relative(&self.root, folder),
                occurrence_path(&self.scope)
            )
        }
    }

    fn push(
        self: &Arc<Self>,
        entries: &mut Vec<Entry>,
        label: String,
        detail: String,
        icon: Icon,
        focus: Focus,
    ) {
        entries.push(Entry {
            label,
            detail: format!("{} · {detail}", self.location()),
            icon,
            site: self.clone(),
            focus,
        });
    }
}

pub(super) fn entries(editor: &Editor) -> Job<Index> {
    let manifest = activity::project_manifest(editor).map(Path::to_path_buf);
    let overlay = editor
        .live_authoring_session()
        .map(|session| {
            session
                .files()
                .iter()
                .filter(|(_, source)| source.editable && source.is_dirty())
                .map(|(path, source)| (path.clone(), source.document.clone()))
                .collect()
        })
        .unwrap_or_default();
    Job::spawn(move |cancel| {
        let Some(manifest) = manifest else {
            return Ok(Index::default());
        };
        index(&Project::open(manifest)?, &overlay, &cancel)
    })
}

fn index(project: &Project, overlay: &Overlay, cancel: &AtomicBool) -> Result<Index, String> {
    let manifest = Arc::new(project.manifest.clone());
    let mut index = Index::default();
    let mut indexed_hierarchy = BTreeSet::new();
    // Visit the sole System first, then index independent Component roots not placed in it.
    let roots = project.system.iter().chain(
        project
            .definitions
            .iter()
            .filter(|path| Some(*path) != project.system.as_ref()),
    );
    for path in roots {
        if cancel.load(Ordering::Acquire) {
            return Err("Project search canceled.".into());
        }
        let Ok(root) = resolution::resolve_with(path, overlay) else {
            index.skipped += 1;
            continue;
        };
        let document = root.root();
        let site = Arc::new(Site {
            project: manifest.clone(),
            root: root.entry.clone(),
            scope: Vec::new(),
            source: root.entry.clone(),
            digest: document.digest(),
            kind: document.kind(),
        });
        site.push(
            &mut index.rows,
            document.header().name.clone(),
            document.kind().label().into(),
            Icon::definition(document.kind()),
            Focus::Definition,
        );
        add_document(&mut index.rows, &site, document, &root, true);
        if !document.kind().is_assembly() || !indexed_hierarchy.insert(path.clone()) {
            continue;
        }
        for occurrence in root
            .occurrences
            .iter()
            .filter(|entry| !entry.path.instances.is_empty())
        {
            if cancel.load(Ordering::Acquire) {
                return Err("Project search canceled.".into());
            }
            let source = &root.definitions[&occurrence.source];
            let document = source.document.as_ref();
            let site = Arc::new(Site {
                project: manifest.clone(),
                root: root.entry.clone(),
                scope: occurrence.path.instances.clone(),
                source: occurrence.source.clone(),
                digest: document.digest(),
                kind: document.kind(),
            });
            // A linked Driver is part of the authored System's software composition.
            if root.root().kind() == Kind::System
                && document
                    .definition()
                    .integration()
                    .is_some_and(|i| i.driver.is_some())
            {
                let name = occurrence
                    .label
                    .as_deref()
                    .unwrap_or(&document.header().name);
                site.push(
                    &mut index.rows,
                    format!("{name} Driver"),
                    "Driver".into(),
                    Icon::Driver,
                    Focus::Software(develop::SearchTarget::Driver(site.scope.clone())),
                );
            }
            // Linked definitions are searchable at their authored placement in this Project.
            indexed_hierarchy.insert(occurrence.source.clone());
            add_document(
                &mut index.rows,
                &site,
                document,
                &root,
                occurrence.source_editable,
            );
        }
    }
    Ok(index)
}

fn add_document(
    rows: &mut Vec<Entry>,
    site: &Arc<Site>,
    document: &SourceDocument,
    root: &ResolvedRoot,
    editable: bool,
) {
    for (id, label, context, icon) in structure::rows(document, Some(root), &site.scope) {
        let detail = if id.as_str() == label {
            context
        } else {
            format!("{context} · {id}")
        };
        let detail = if editable {
            detail
        } else {
            format!("Linked · Read only · {detail}")
        };
        let focus = match document.definition() {
            Definition::Scenario(scenario)
                if scenario
                    .program
                    .as_ref()
                    .is_some_and(|program| program.id == id) =>
            {
                Focus::TestProgram(id)
            }
            _ => Focus::Object(id),
        };
        site.push(rows, label, detail, icon, focus);
    }
    let Definition::Assembly(assembly) = document.definition() else {
        return;
    };
    if editable {
        for solid in &assembly.solids {
            let Geometry::Cad(cad) = &solid.geometry else {
                continue;
            };
            let base = match &cad.base {
                CadBase::Box { .. } => "Box base",
                CadBase::Cylinder { .. } => "Cylinder base",
                CadBase::Step { .. } => "STEP base",
                CadBase::Sweep { sweep, .. } => sweep.operation.name(),
            };
            for (id, operation) in std::iter::once((cad.base.id(), base)).chain(
                cad.features
                    .iter()
                    .map(|feature| (feature.id(), feature.operation.name())),
            ) {
                site.push(
                    rows,
                    id.to_string(),
                    format!("CAD {operation} · {}", document.object_name(&solid.id)),
                    Icon::Solid,
                    Focus::Cad {
                        solid: solid.id.clone(),
                        feature: id.clone(),
                    },
                );
            }
        }
    }
    let integration = &assembly.integration;
    for behavior in &integration.behaviors {
        let display_name = root
            .behavior_sources
            .get(&(site.source.clone(), behavior.id.clone()))
            .and_then(|path| root.definitions.get(path))
            .map(|source| source.document.header().name.as_str());
        site.push(
            rows,
            behavior.id.to_string(),
            display_name.map_or_else(|| "Behavior".into(), |name| format!("Behavior · {name}")),
            Icon::FileCode,
            Focus::Software(develop::SearchTarget::Behavior(behavior.id.clone())),
        );
    }
    if integration.controller.is_some() {
        let program = integration.controller_program();
        site.push(
            rows,
            "Controller".into(),
            program.map_or_else(|| "Public ports".into(), |program| program.id.to_string()),
            Icon::System,
            Focus::Software(develop::SearchTarget::Controller {
                executable: program.is_some(),
            }),
        );
    }
    for connection in &integration.connections {
        site.push(
            rows,
            connection.id.to_string(),
            format!("Connection · {} → {}", connection.from, connection.to),
            Icon::Connect,
            Focus::Software(develop::SearchTarget::Connection(connection.id.clone())),
        );
    }
}

fn relative(path: &Path, folder: &Path) -> String {
    path.strip_prefix(folder)
        .unwrap_or(path)
        .display()
        .to_string()
}

fn occurrence_path(scope: &[InstanceId]) -> String {
    scope
        .iter()
        .map(InstanceId::as_str)
        .collect::<Vec<_>>()
        .join("/")
}

pub(super) fn reveal(editor: &mut Editor, ctx: &egui::Context, entry: &Entry) -> bool {
    if let Err(error) = open(editor, ctx, entry) {
        editor.fail(error);
        return false;
    }
    true
}

fn open(editor: &mut Editor, ctx: &egui::Context, entry: &Entry) -> Result<(), String> {
    let site = &entry.site;
    if activity::project_manifest(editor) != Some(site.project.as_path()) {
        return Err("This search result belongs to a different Project.".into());
    }
    let (destination, scope) = match &entry.focus {
        Focus::Software(_) => (Activity::Develop, &[][..]),
        _ if site.kind.is_world() => (Activity::Test, site.scope.as_slice()),
        _ if site.kind == Kind::Behavior => (Activity::Develop, site.scope.as_slice()),
        _ => (Activity::Design, site.scope.as_slice()),
    };
    activity::open_authored_target(editor, destination, &site.root, scope, |root| {
        site.verify(root)
    })?;
    match &entry.focus {
        Focus::Definition => {}
        Focus::Object(id) => {
            editor.select(id.clone());
            super::super::object_editor::selection_clicked(editor);
        }
        Focus::Cad { solid, feature } => {
            crate::construction::reveal_cad_feature(editor, solid, feature)?
        }
        Focus::Software(target) => develop::reveal_search_target(editor, ctx, target),
        Focus::TestProgram(id) => crate::scenario_ui::open_program(editor, id.clone()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{documents::DocumentSession, source::Edit};

    #[test]
    fn project_search_reveals_both_linked_twin_arm_shafts_read_only() {
        const TWIN_ARMS: &str = "examples/robotics/twin-arm";
        let folder = tempfile::tempdir().unwrap();
        crate::run::testing::copy_repository_paths(
            folder.path(),
            &[
                TWIN_ARMS,
                "examples/hardware-benches/tt-flywheel-bench/behaviors/spin",
                "library/components/motion-and-mechanics/tt-gearmotor",
            ],
        );
        let project = Project::open(folder.path().join(TWIN_ARMS)).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&project.entry).unwrap());
        editor.sync_project_presentation();
        let results = index(&project, &Overlay::new(), &AtomicBool::new(false)).unwrap();
        let shafts: Vec<_> = results
            .rows
            .iter()
            .filter(|entry| entry.label == "Dual output shaft")
            .collect();
        assert_eq!(shafts.len(), 2);
        let ctx = egui::Context::default();
        for (entry, scope) in shafts
            .into_iter()
            .zip(["left_arm/shoulder", "right_arm/shoulder"])
        {
            assert!(
                entry
                    .detail
                    .starts_with(&format!("system.xml / {scope} · Linked · Read only"))
            );
            assert!(reveal(&mut editor, &ctx, entry), "{scope}");
            assert_eq!(Activity::current(&editor), Activity::Design);
            assert_eq!(occurrence_path(&editor.occurrence), scope);
            assert_eq!(editor.selected().map(ObjectId::as_str), Some("shaft"));
            assert!(!editor.editable());
        }
        assert!(!editor.source_dirty());
    }

    #[test]
    fn project_search_reveals_exact_reused_occurrence_and_rejects_changed_source() {
        let folder = crate::scenario::qualification::fixture();
        let system = folder.path().join("system.xml").canonicalize().unwrap();
        let scenario = folder.path().join("scenario.xml").canonicalize().unwrap();
        let text = std::fs::read_to_string(&system).unwrap().replace(
            "  <primary",
            "  <include id=\"spare\" ownership=\"owned\" path=\"components/cube/component.xml\"/>\n  <primary",
        );
        std::fs::write(&system, text).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(&system).unwrap());
        editor.sync_project_presentation();
        let ctx = egui::Context::default();
        let collect = |editor: &Editor| {
            let mut job = entries(editor);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                if let Some(result) = job.poll() {
                    break result.unwrap().rows;
                }
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        };
        let rows = collect(&editor);
        let right = rows
            .iter()
            .find(|entry| {
                matches!(&entry.focus, Focus::Object(id) if id.as_str() == "body")
                    && occurrence_path(&entry.site.scope) == "spare"
            })
            .unwrap();
        let left = rows
            .iter()
            .find(|entry| {
                matches!(&entry.focus, Focus::Object(id) if id.as_str() == "body")
                    && occurrence_path(&entry.site.scope) == "geometry"
            })
            .unwrap();
        let scenario_row = rows
            .iter()
            .find(|entry| entry.site.root == scenario && matches!(entry.focus, Focus::Definition))
            .unwrap();
        assert_ne!(left.detail, right.detail);
        assert!(reveal(&mut editor, &ctx, right));
        assert_eq!(Activity::current(&editor), Activity::Design);
        assert_eq!(editor.occurrence, right.site.scope);
        assert_eq!(editor.selected().map(ObjectId::as_str), Some("body"));
        editor
            .apply(&[Edit::RenameRoot("Applied renamed geometry".into())])
            .unwrap();
        assert!(reveal(&mut editor, &ctx, scenario_row));
        assert_eq!(Activity::current(&editor), Activity::Test);
        assert_eq!(editor.active.as_deref(), Some(scenario.as_path()));
        assert!(!reveal(&mut editor, &ctx, left));
        assert_eq!(Activity::current(&editor), Activity::Test);
        assert_eq!(editor.active.as_deref(), Some(scenario.as_path()));
        assert!(editor.source_dirty());
        let refreshed = collect(&editor);
        assert!(
            refreshed
                .iter()
                .any(|entry| entry.label == "Applied renamed geometry")
        );
    }
}
