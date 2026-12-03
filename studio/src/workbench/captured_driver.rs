//! Resolve a Scenario log's captured Driver to its current authored occurrence.

use super::{activity, activity::Activity, develop};
use crate::{
    app::Editor,
    resolution::ResolvedRoot,
    scenario::{Report, SessionLog},
};
use bevy_egui::egui;
use phoxal::model::identity::InstanceId;
use std::path::{Path, PathBuf};

pub(crate) struct Destination {
    root: PathBuf,
    system: Vec<InstanceId>,
    system_definition: String,
    driver: Vec<InstanceId>,
    source: PathBuf,
    definition: String,
}

impl Destination {
    pub(crate) fn for_log(
        editor: &Editor,
        case: &Report,
        log: &SessionLog,
    ) -> Result<Self, String> {
        let entry = Path::new(&case.scenario_source);
        let resolved = editor.resolved.as_ref().ok_or("Open the Project first.")?;
        if resolved.entry == entry {
            return Self::from_case(resolved, case, log, true);
        }
        let session = editor.session.as_ref().ok_or("Open the Project first.")?;
        let resolved = session
            .resolve_project_document(entry)
            .map_err(|_| "Open this result’s Scenario to inspect its Driver.")?;
        let target = Self::from_case(&resolved, case, log, false)?;
        session
            .project_document(&target.root)
            .map_err(|_| "Open this result’s Scenario to inspect its Driver.")?;
        Ok(target)
    }

    fn from_case(
        root: &ResolvedRoot,
        case: &Report,
        log: &SessionLog,
        in_current_root: bool,
    ) -> Result<Self, String> {
        let scope = log
            .scope
            .iter()
            .map(InstanceId::new)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "This message has no authored occurrence address.")?;
        find_driver(root, &scope, &log.source, &log.definition)?;
        let system = root
            .system_owner(&scope)
            .ok_or("This Driver has no authored System.")?;
        let system_definition = system.definition.to_string();
        if !case.source_revisions.contains_key(&system_definition) {
            return Err("The captured Driver’s System is no longer available.".into());
        }
        let (system_scope, driver) = scope.split_at(system.path.instances.len());
        if driver.is_empty() {
            return Err("This message has no authored Driver occurrence.".into());
        }
        let (entry, system) = if in_current_root {
            (root.entry.clone(), system_scope.to_vec())
        } else {
            (system.source.clone(), Vec::new())
        };
        Ok(Self {
            root: entry,
            system,
            system_definition,
            driver: driver.to_vec(),
            source: log.source.clone(),
            definition: log.definition.clone(),
        })
    }

    pub(crate) fn open(&self, editor: &mut Editor, ctx: &egui::Context) -> Result<(), String> {
        let scope = self
            .system
            .iter()
            .chain(&self.driver)
            .cloned()
            .collect::<Vec<_>>();
        activity::open_authored_target(
            editor,
            Activity::Develop,
            &self.root,
            &self.system,
            |root| {
                find_driver(root, &scope, &self.source, &self.definition)?;
                if root.system_owner(&scope).is_none_or(|system| {
                    system.path.instances != self.system
                        || system.definition.to_string() != self.system_definition
                }) {
                    return Err("The captured Driver’s System is no longer available.".into());
                }
                Ok(())
            },
        )?;
        develop::reveal_search_target(
            editor,
            ctx,
            &develop::SearchTarget::Driver(self.driver.clone()),
        );
        Ok(())
    }
}

fn find_driver(
    root: &ResolvedRoot,
    scope: &[InstanceId],
    source: &Path,
    definition: &str,
) -> Result<(), String> {
    let matched = root.occurrences.iter().any(|occurrence| {
        occurrence.path.instances == scope
            && occurrence.source == source
            && occurrence.definition.to_string() == definition
            && root
                .definitions
                .get(&occurrence.source)
                .is_some_and(|item| {
                    item.document
                        .definition()
                        .integration()
                        .is_some_and(|assembly| assembly.driver.is_some())
                })
    });
    matched.then_some(()).ok_or_else(|| {
        "The captured Driver has no matching occurrence in the current source.".into()
    })
}
