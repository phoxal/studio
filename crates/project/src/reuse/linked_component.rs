//! Customize one installed Composite while retaining its exact Library members.

use super::{CopyPlan, destination};
use crate::{library_pin::next_alias, session::DocumentSession};
use phoxal_tooling::{
    library::{Index, Release},
    model::identity::DefinitionUid,
    project::{LibraryPin, Project},
    resolution::{self, ResolvedRoot},
    source::{Edit, Kind, Reference, SourceDocument},
};
use std::{collections::BTreeMap, path::Path, sync::Arc};

pub(super) struct LinkedCopy {
    pub(super) project: Project,
    pub(super) manifest: String,
    original: ResolvedRoot,
}

pub(super) fn plan(
    session: &mut DocumentSession,
    target: &Path,
    copy_uid: DefinitionUid,
    project: &Project,
    before: &str,
    release: &Release,
    index: &Index,
) -> Result<(CopyPlan, LinkedCopy), String> {
    let destination = destination(target, false, false)?;
    let entry = destination.join(Kind::Component.entry());
    let original = session.resolve()?;
    original.require_valid()?;
    let mut document = original
        .root()
        .customize(&copy_uid)
        .map_err(|error| error.to_string())?;
    let mut project = project.clone();
    let mut manifest = before.to_owned();
    for mut include in original.root().definition().children().iter().cloned() {
        let occurrence = original
            .occurrences
            .iter()
            .find(|occurrence| {
                occurrence.path.instances.as_slice() == std::slice::from_ref(&include.id)
            })
            .ok_or_else(|| format!("Component occurrence {} is unresolved.", include.id))?;
        let member = &original.definitions[&occurrence.source].document;
        let published = index.definition(&occurrence.definition, &member.header().version)?;
        if published.kind != Kind::Component || published.path != occurrence.source {
            return Err(format!(
                "Component occurrence {} does not resolve to an exact definition in Library {}.",
                include.id,
                release.tag(),
            ));
        }
        let existing = project.library.as_ref().and_then(|library| {
            library
                .definitions
                .iter()
                .find_map(|(alias, uid)| (uid == &occurrence.definition).then(|| alias.clone()))
        });
        let alias = if let Some(alias) = existing {
            alias
        } else {
            let alias = next_alias(&project, &published.path)?;
            let pin = LibraryPin {
                uid: occurrence.definition.clone(),
                release: release.clone(),
            };
            (project, manifest) = project.with_library_pin(&manifest, &alias, &pin)?;
            alias
        };
        include.reference = Reference::Library(alias);
        include.expected_uid = None;
        include.package_entry = None;
        document = document
            .apply(&Edit::ReplaceInclude(include))
            .map_err(|error| error.to_string())?;
    }
    let bytes = document.write().into_bytes();
    let copy = CopyPlan {
        destination,
        existing: false,
        entry: entry.clone(),
        definitions: 1,
        published_scenarios: Vec::new(),
        file_count: 1,
        byte_count: bytes.len(),
        copied_from: Vec::new(),
        external_references: Vec::new(),
        source_revisions: original
            .definitions
            .iter()
            .map(|(path, source)| (path.clone(), source.document.digest()))
            .collect(),
        inputs: original.project_manifests.clone(),
        absent_inputs: Vec::new(),
        files: BTreeMap::from([(entry, bytes)]),
        executable_files: Default::default(),
        retarget: None,
        project_manifest: None,
    };
    Ok((
        copy,
        LinkedCopy {
            project,
            manifest,
            original,
        },
    ))
}

impl LinkedCopy {
    pub(super) fn validate(
        self,
        project: &Project,
        entry: &Path,
        document: Arc<SourceDocument>,
    ) -> Result<(), String> {
        let candidate = resolution::resolve_staged_project_source(project, entry, document)?;
        candidate.require_valid().map_err(|error| {
            format!(
                "The Composite's members could not stay linked to this Library snapshot.\n{error}"
            )
        })?;
        let sources_match = candidate.definitions.len() == self.original.definitions.len()
            && self
                .original
                .definitions
                .iter()
                .filter(|(path, _)| **path != self.original.entry)
                .all(|(path, previous)| {
                    candidate.definitions.get(path).is_some_and(|source| {
                        !source.editable && source.document.digest() == previous.document.digest()
                    })
                });
        let members_match = candidate.occurrences.len() == self.original.occurrences.len()
            && self
                .original
                .occurrences
                .iter()
                .zip(&candidate.occurrences)
                .filter(|(previous, _)| !previous.path.instances.is_empty())
                .all(|(previous, next)| {
                    previous.path.instances == next.path.instances
                        && previous.source == next.source
                        && previous.definition == next.definition
                        && previous.label == next.label
                        && previous.pose == next.pose
                        && previous.placement == next.placement
                        && previous.parameters == next.parameters
                });
        if !sources_match || !members_match || candidate.assets != self.original.assets {
            return Err(
                "Localizing this Composite would change its linked members or their assets.".into(),
            );
        }
        Ok(())
    }
}
