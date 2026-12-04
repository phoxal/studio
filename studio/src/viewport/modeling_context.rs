//! Read-only modeling references in the active Component's authoring frame.
mod temporary;

use crate::{
    app::Editor,
    assembly::{Address, Body, Graph},
    imported::Asset,
    mechanics,
    preparation::Job,
    source::{Geometry, Kind, Pose},
};
use phoxal::model::identity::InstanceId;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

pub(crate) struct State {
    root: PathBuf,
    // Only explicit hidden overrides are stored for the root being edited.
    hidden: BTreeMap<Vec<InstanceId>, PathBuf>,
}

pub(crate) struct TemporaryState {
    root: PathBuf,
    owner: PathBuf,
    occurrence: Vec<InstanceId>,
    references: Vec<(u64, temporary::Captured)>,
    pending: Option<Pending>,
}

enum Pending {
    Picking(Job<Option<PathBuf>>),
    Loading(Job<temporary::Captured>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Assembly(Address),
    Temporary { generation: u64, address: Address },
}

pub(super) struct Reference<'a> {
    pub target: Target,
    pub geometry: &'a Geometry,
    pub pose: Pose,
    pub asset: Option<&'a Arc<Asset>>,
}

impl TemporaryState {
    fn matches(&self, editor: &Editor) -> bool {
        scope(editor).is_some_and(|(root, owner, occurrence)| {
            root == self.root && owner == self.owner && occurrence == self.occurrence
        })
    }

    fn admit(&mut self, generation: u64, reference: temporary::Captured) -> Result<(), String> {
        let replacement = self
            .references
            .iter()
            .position(|(_, current)| current.entry == reference.entry);
        let retained: usize = self
            .references
            .iter()
            .enumerate()
            .filter(|(index, _)| Some(*index) != replacement)
            .map(|(_, (_, current))| current.retained_asset_bytes())
            .sum();
        if retained + reference.retained_asset_bytes() > crate::assets::MAX_PREPARED_BYTES {
            return Err("Temporary references exceed the 256 MiB prepared geometry limit. Remove a reference and try again.".into());
        }
        let captured = (generation, reference);
        if let Some(index) = replacement {
            self.references[index] = captured;
        } else {
            self.references.push(captured);
        }
        Ok(())
    }
}

struct Context<'a> {
    root: &'a Path,
    owner: &'a Path,
    occurrence: &'a [InstanceId],
    parent: &'a [InstanceId],
    graph: &'a Graph,
    frame: Pose,
}

impl<'a> Context<'a> {
    fn bodies(&self) -> impl Iterator<Item = &'a Body> {
        self.graph.bodies.values().filter(|body| {
            body.address.scope.starts_with(self.parent)
                && !body.address.scope.starts_with(self.occurrence)
        })
    }

    fn hidden(&self, state: &State) -> bool {
        self.root == state.root
            && state
                .hidden
                .get(self.occurrence)
                .is_some_and(|owner| owner == self.owner)
    }
}

fn integrated_design(editor: &Editor) -> bool {
    if super::runtime(editor)
        || !crate::workbench::activity::design_active(editor)
        || !editor.editable()
    {
        return false;
    }
    editor.document().is_some_and(|document| {
        document.kind() == Kind::Component && !document.is_composite_component()
    })
}

fn scope(editor: &Editor) -> Option<(&Path, &Path, &[InstanceId])> {
    Some((
        &editor.resolved.as_ref()?.entry,
        editor.active.as_deref()?,
        &editor.occurrence,
    ))
}

fn current(editor: &Editor) -> Option<Context<'_>> {
    if !integrated_design(editor) {
        return None;
    }

    let root = editor.resolved.as_ref()?;
    let owner = editor.active.as_deref()?;
    let occurrence = editor.occurrence.as_slice();
    let (child, direct_parent) = occurrence.split_last()?;
    let active = root
        .occurrences
        .iter()
        .find(|entry| entry.source == owner && entry.path.instances == occurrence)?;
    let (parent_source, declared_id) = active.declaration.as_ref()?;
    if declared_id != child {
        return None;
    }

    let graph = editor.graph.as_ref()?;
    let parent = if let Some(system) = root.system_owner(occurrence) {
        system.path.instances.as_slice()
    } else if direct_parent.is_empty()
        && root
            .world
            .as_ref()
            .is_some_and(|world| &world.environment_source == parent_source)
    {
        direct_parent
    } else {
        // A standalone composite has no owning System. Its direct assembly parent
        // still provides an unambiguous local context.
        root.occurrences.iter().find(|entry| {
            &entry.source == parent_source && entry.path.instances == direct_parent
        })?;
        graph.assembly(direct_parent)?;
        direct_parent
    };
    let frame = *graph.placements.get(occurrence)?;
    Some(Context {
        root: &root.entry,
        owner,
        occurrence,
        parent,
        graph,
        frame,
    })
}

pub(crate) fn available(editor: &Editor) -> bool {
    current(editor).is_some_and(|context| context.bodies().next().is_some())
}

fn visible_context(editor: &Editor) -> Option<Context<'_>> {
    current(editor).filter(|context| {
        !editor
            .modeling_context
            .as_ref()
            .is_some_and(|state| context.hidden(state))
    })
}

pub(crate) fn visible(editor: &Editor) -> bool {
    visible_context(editor).is_some_and(|context| context.bodies().next().is_some())
}

pub(crate) fn toggle(editor: &mut Editor) {
    let Some(context) = current(editor).filter(|context| context.bodies().next().is_some()) else {
        return;
    };
    let root = context.root.to_owned();
    let owner = context.owner.to_owned();
    let occurrence = context.occurrence.to_vec();
    let state = editor.modeling_context.get_or_insert_with(|| State {
        root: root.clone(),
        hidden: BTreeMap::new(),
    });
    if state.root != root {
        state.root = root;
        state.hidden.clear();
    }
    if state.hidden.get(&occurrence) == Some(&owner) {
        state.hidden.remove(&occurrence);
    } else {
        state.hidden.insert(occurrence, owner);
    }
    if state.hidden.is_empty() {
        editor.modeling_context = None;
    }
    editor.revision = editor.revision.wrapping_add(1);
}

pub(crate) fn can_load_temporary(editor: &Editor) -> bool {
    integrated_design(editor) && scope(editor).is_some()
}

pub(crate) fn temporary_busy(editor: &Editor) -> bool {
    editor
        .temporary_reference
        .as_ref()
        .is_some_and(|state| state.matches(editor) && state.pending.is_some())
}

pub(crate) fn choose_temporary(editor: &mut Editor) {
    if !can_load_temporary(editor) || temporary_busy(editor) {
        return;
    }
    let Some((root, owner, occurrence)) = scope(editor) else {
        return;
    };
    let (root, owner, occurrence) = (root.to_owned(), owner.to_owned(), occurrence.to_vec());
    let mut state = editor
        .temporary_reference
        .take()
        .filter(|state| state.matches(editor))
        .unwrap_or(TemporaryState {
            root,
            owner,
            occurrence,
            references: Vec::new(),
            pending: None,
        });
    state.pending = Some(Pending::Picking(crate::dialogs::pick_file(
        "Load temporary reference",
        "Component or System XML",
        &["xml"],
    )));
    editor.temporary_reference = Some(state);
}

pub(crate) fn poll_temporary(editor: &mut Editor) {
    let Some(mut state) = editor.temporary_reference.take() else {
        return;
    };
    if !state.matches(editor) {
        if !state.references.is_empty() {
            editor.revision = editor.revision.wrapping_add(1);
        }
        return;
    }
    let mut loaded = false;
    match state.pending.take() {
        Some(Pending::Picking(mut job)) => match job.poll() {
            None => state.pending = Some(Pending::Picking(job)),
            Some(Ok(Some(file))) => {
                state.pending = Some(Pending::Loading(Job::spawn(move |cancel| {
                    temporary::capture(&file, &cancel)
                })))
            }
            Some(Ok(None)) => {}
            Some(Err(error)) => editor.fail(error),
        },
        Some(Pending::Loading(mut job)) => match job.poll() {
            None => state.pending = Some(Pending::Loading(job)),
            Some(Ok(reference)) => {
                let revision = editor.revision.wrapping_add(1);
                match state.admit(revision, reference) {
                    Ok(()) => {
                        editor.revision = revision;
                        loaded = true;
                    }
                    Err(error) => editor.fail(error),
                }
            }
            Some(Err(error)) => editor.fail(error),
        },
        None => {}
    }
    if !state.references.is_empty() || state.pending.is_some() {
        editor.temporary_reference = Some(state);
    }
    if loaded && super::bodies(editor).is_empty() {
        super::fit_temporary_references(editor);
    }
}

pub(crate) fn clear_temporary(editor: &mut Editor) {
    if editor.temporary_reference.take().is_some() {
        editor.revision = editor.revision.wrapping_add(1);
    }
}

pub(crate) fn cancel_temporary_load(editor: &mut Editor) {
    if let Some(state) = &mut editor.temporary_reference {
        state.pending = None;
    }
}

pub(crate) fn remove_temporary(editor: &mut Editor, generation: u64) {
    if let Some(state) = &mut editor.temporary_reference {
        let previous = state.references.len();
        state
            .references
            .retain(|(current, _)| *current != generation);
        if state.references.len() != previous {
            editor.revision = editor.revision.wrapping_add(1);
        }
    }
}

fn temporary_snapshots(editor: &Editor) -> impl Iterator<Item = &(u64, temporary::Captured)> {
    editor
        .temporary_reference
        .as_ref()
        .filter(|state| state.matches(editor))
        .into_iter()
        .flat_map(|state| &state.references)
}

pub(crate) fn temporary_info(editor: &Editor) -> impl Iterator<Item = (u64, &str, &Path)> {
    let visible = integrated_design(editor);
    temporary_snapshots(editor)
        .filter(move |_| visible)
        .map(|(generation, snapshot)| {
            (
                *generation,
                snapshot.label.as_str(),
                snapshot.entry.as_path(),
            )
        })
}

pub(super) fn temporary_assets(editor: &Editor) -> impl Iterator<Item = &Arc<Asset>> {
    temporary_snapshots(editor).flat_map(|(_, snapshot)| snapshot.assets.values())
}

pub(crate) fn has_target(editor: &Editor, target: &Target) -> bool {
    match target {
        Target::Assembly(address) => visible_context(editor)
            .is_some_and(|context| context.bodies().any(|body| &body.address == address)),
        Target::Temporary {
            generation,
            address,
        } => {
            integrated_design(editor)
                && temporary_snapshots(editor).any(|(current, snapshot)| {
                    current == generation && snapshot.graph.bodies.contains_key(address)
                })
        }
    }
}

pub(super) fn references(editor: &Editor) -> Vec<Reference<'_>> {
    let mut references = Vec::new();
    if let Some(context) = visible_context(editor) {
        references.extend(context.bodies().map(|body| {
            Reference {
                target: Target::Assembly(body.address.clone()),
                geometry: &body.solid.geometry,
                pose: mechanics::relative(context.frame, body.pose),
                asset: crate::assets::key(&body.source, &body.solid.geometry)
                    .and_then(|key| editor.assets.ready.get(&key)),
            }
        }));
    }
    if integrated_design(editor) {
        for (generation, snapshot) in temporary_snapshots(editor) {
            references.extend(snapshot.graph.bodies.values().map(|body| {
                Reference {
                    target: Target::Temporary {
                        generation: *generation,
                        address: body.address.clone(),
                    },
                    geometry: &body.solid.geometry,
                    pose: body.pose,
                    asset: snapshot
                        .asset_key(&body.address)
                        .and_then(|key| snapshot.assets.get(key)),
                }
            }));
        }
    }
    references
}
