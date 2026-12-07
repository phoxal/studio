//! Exact geometry evidence for CAD edits and attachment endpoints in a grouped Project candidate.

mod software;
pub(super) mod stock;

use crate::file_io::FileStamp as Stamp;
use crate::{
    assembly::{Address, Body, Graph},
    assets::{self, Key},
    component_replacement,
    imported::MAX_SOURCE_BYTES,
    mechanics::{self, SolidMaterials},
    source::{
        Attachment, Definition, Edit, Endpoint, Geometry, MassProperties, MaterialRef, Pose,
        ProgramCode, Reference, Solid, SourceDocument,
    },
};
use phoxal::model::identity::{InstanceId, ObjectId, SourceDigest};
use phoxal_project::{DocumentSession, ProjectEdits};
use phoxal_tooling::{
    project,
    resolution::{DefinitionSource, Occurrence, ResolvedRoot},
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(PartialEq, Eq)]
struct Owner {
    revision: SourceDigest,
    solids: BTreeMap<ObjectId, Key>,
}

#[derive(PartialEq)]
struct MechanicalEndpoint {
    address: Address,
    source: PathBuf,
    revision: SourceDigest,
    pose: Pose,
    geometry: Option<Key>,
}

#[derive(PartialEq)]
struct MechanicalInput {
    attachment: Attachment,
    endpoints: [MechanicalEndpoint; 2],
}

#[derive(PartialEq, Eq)]
struct SourceInput {
    stamp: Stamp,
    read_only_revision: Option<SourceDigest>,
}

#[derive(Default, PartialEq)]
struct Candidate {
    owners: BTreeMap<PathBuf, Owner>,
    motions: BTreeMap<PathBuf, BTreeMap<PathBuf, SourceDigest>>,
    replacements: BTreeMap<PathBuf, ReplacementRevisions>,
    stock_mounts: BTreeMap<PathBuf, BTreeMap<PathBuf, SourceDigest>>,
    attachments: BTreeMap<(PathBuf, ObjectId), MechanicalInput>,
    sources: BTreeMap<PathBuf, SourceInput>,
    source_bindings: BTreeMap<PathBuf, PathBuf>,
    geometry_bindings: BTreeMap<PathBuf, PathBuf>,
    retained_geometry: BTreeSet<(PathBuf, PathBuf)>,
}

#[derive(PartialEq, Eq)]
struct ReplacementRevisions {
    previous: BTreeMap<PathBuf, SourceDigest>,
    current: BTreeMap<PathBuf, SourceDigest>,
}

#[derive(Default)]
pub(in crate::studio_session) struct Plan {
    candidate: Candidate,
    requests: BTreeMap<Key, assets::Request>,
    mass_checks: Vec<CalculatedMass>,
    retained_assets: BTreeSet<Key>,
    software: BTreeMap<PathBuf, ResolvedRoot>,
}

struct CalculatedMass {
    solid: Solid,
    materials: SolidMaterials,
    geometry: Option<Key>,
}

fn explicit_cad_solid(edit: &Edit) -> Option<&ObjectId> {
    match edit {
        Edit::SetCadParameter { solid, .. }
        | Edit::AddCadHole { solid, .. }
        | Edit::AddCadRepetition { solid, .. }
        | Edit::SetCadRepetition { solid, .. }
        | Edit::AddCadEdgeTreatment { solid, .. }
        | Edit::AddCadShell { solid, .. }
        | Edit::AddCadBooleanSweep { solid, .. }
        | Edit::SetCadSweepOperation { solid, .. }
        | Edit::SetCadSweepProfile { solid, .. }
        | Edit::SetCadFeatureSuppressed { solid, .. }
        | Edit::RemoveCadFeature { solid, .. }
        | Edit::SetCadFeatureLengths { solid, .. } => Some(solid),
        Edit::AddSolid(body) if matches!(body.geometry, Geometry::Cad(_)) => Some(&body.id),
        _ => None,
    }
}

pub(super) fn needs_shared_cad_baseline(edits: &[Edit]) -> bool {
    edits.iter().any(|edit| {
        matches!(
            edit,
            Edit::UpsertSketch(_) | Edit::SetComponentCadParameter { .. }
        )
    })
}

fn edited_cad_solids<'a>(
    entry: &Path,
    previous: Option<&SourceDocument>,
    candidate: &'a SourceDocument,
    edits: &'a [Edit],
) -> Result<BTreeSet<&'a ObjectId>, String> {
    let mut selected = edits
        .iter()
        .filter_map(explicit_cad_solid)
        .collect::<BTreeSet<_>>();
    if !needs_shared_cad_baseline(edits) {
        return Ok(selected);
    }
    let previous = previous.ok_or("A shared CAD edit requires its previous source.")?;
    let (Definition::Assembly(previous), Definition::Assembly(candidate)) =
        (previous.definition(), candidate.definition())
    else {
        return Err("Shared CAD edits require an integrated Component.".into());
    };
    let previous = previous
        .solids
        .iter()
        .map(|solid| (&solid.id, &solid.geometry))
        .collect::<BTreeMap<_, _>>();
    for solid in &candidate.solids {
        if !matches!(solid.geometry, Geometry::Cad(_)) {
            continue;
        }
        let Some(old) = previous.get(&solid.id).copied() else {
            selected.insert(&solid.id);
            continue;
        };
        if old == &solid.geometry {
            continue;
        }
        // Equivalent expressions and suppressed features can change source without changing the worker's recipe.
        if !matches!((assets::key(entry, old), assets::key(entry, &solid.geometry)), (Some(a), Some(b)) if a == b)
        {
            selected.insert(&solid.id);
        }
    }
    Ok(selected)
}

impl Plan {
    pub(in crate::studio_session) fn include_motion(
        &mut self,
        root: &ResolvedRoot,
    ) -> Result<(), String> {
        let revisions = self.capture_mechanical_sources(root)?;
        self.candidate.motions.insert(root.entry.clone(), revisions);
        Ok(())
    }

    pub(super) fn include_motion_surface(
        &mut self,
        root: &ResolvedRoot,
        body: &Body,
        available: &mut Option<BTreeMap<Key, assets::Request>>,
    ) -> Result<Option<Key>, String> {
        if assets::measurement::asset_key(body)?.is_none() {
            return Ok(None);
        }
        let geometry = self.include_geometry(
            root,
            &root.definitions[&body.source],
            &body.solid.id,
            &body.solid.geometry,
            available,
        )?;
        self.retained_assets.insert(geometry.clone());
        Ok(Some(geometry))
    }

    pub(super) fn include_stock_mounts(&mut self, root: &ResolvedRoot) -> Result<(), String> {
        let revisions = self.capture_mechanical_sources(root)?;
        self.candidate
            .stock_mounts
            .insert(root.entry.clone(), revisions);
        Ok(())
    }

    pub(super) fn include_replacement<'a>(
        &mut self,
        previous: &ResolvedRoot,
        current: &ResolvedRoot,
        graph: &Graph,
        children: &[InstanceId],
        check_software: bool,
        attachment_owners: impl Iterator<Item = &'a PathBuf>,
    ) -> Result<(), String> {
        let mut current_revisions = self.capture_mechanical_sources(current)?;
        if check_software {
            // Prepared Attachments can add geometry acknowledgements to the provisional XML.
            // The software receipt will compare the full, final revisions of those owners.
            for owner in attachment_owners {
                current_revisions.remove(owner);
            }
        }
        let revisions = ReplacementRevisions {
            previous: self.capture_mechanical_sources(previous)?,
            current: current_revisions,
        };
        self.candidate
            .replacements
            .insert(current.entry.clone(), revisions);
        let mut available = None;
        for body in graph.bodies.values().filter(|body| {
            body.address
                .scope
                .first()
                .is_some_and(|id| children.contains(id))
                && body.solid.geometry.requires_preparation()
        }) {
            let owner = &current.definitions[&body.source];
            self.include_geometry(
                current,
                owner,
                &body.solid.id,
                &body.solid.geometry,
                &mut available,
            )?;
        }
        if check_software {
            self.capture_build_sources(current)?;
            self.software.insert(current.entry.clone(), current.clone());
        }
        Ok(())
    }

    pub(super) fn retain_replacement_endpoints(
        &mut self,
        previous: &ResolvedRoot,
        current: &ResolvedRoot,
        graph: &Graph,
        child: &InstanceId,
    ) -> Result<(), String> {
        let addresses = component_replacement::retained_solid_endpoints(previous, current, child)?;
        if addresses.is_empty() {
            return Ok(());
        }
        // Solid endpoint poses depend on authored placements and local Joints.
        // CAD-linked Mount frames are only needed when resolving Mount endpoints.
        let original = Graph::build_for_exchange(previous);
        let mut previous_assets = None;
        let mut current_assets = None;
        for address in addresses {
            let (Some(before), Some(after)) =
                (original.bodies.get(&address), graph.bodies.get(&address))
            else {
                return Err(format!("The copy must retain attached Solid {address}."));
            };
            if before.pose != after.pose {
                return Err(format!(
                    "The copy changes the pose of attached Solid {address}."
                ));
            }
            let old = &before.solid;
            let new = &after.solid;
            if !same_geometry_recipe(&old.geometry, &new.geometry)
                || old.collider != new.collider
                || old.collision_cylinders().ne(new.collision_cylinders())
            {
                return Err(format!(
                    "The copy changes the geometry of attached Solid {address}."
                ));
            }
            if old.geometry.external_asset().is_none() {
                continue;
            }
            let mut input = |root: &ResolvedRoot, body: &Body, available: &mut _| {
                self.include_geometry(
                    root,
                    &root.definitions[&body.source],
                    &body.solid.id,
                    &body.solid.geometry,
                    available,
                )?
                .input_path()
                .map(Path::to_path_buf)
                .ok_or_else(|| {
                    format!("Could not verify the geometry of attached Solid {address}.")
                })
            };
            let old_input = input(previous, before, &mut previous_assets)?;
            let new_input = input(current, after, &mut current_assets)?;
            self.candidate
                .retained_geometry
                .insert((old_input, new_input));
        }
        Ok(())
    }

    fn capture_build_sources(&mut self, root: &ResolvedRoot) -> Result<(), String> {
        let authoring_project = project::directory(&root.entry);
        for (manifest, revision) in &root.project_manifests {
            self.capture_xml(manifest, Some(*revision))?;
        }
        for source in root.definitions.values() {
            self.capture_source(source, authoring_project)?;
            let Definition::Assembly(assembly) = source.document.definition() else {
                continue;
            };
            let directory = source
                .path
                .parent()
                .ok_or("The build source has no directory.")?;
            for solid in &assembly.solids {
                let Some(relative) = solid.geometry.external_asset() else {
                    continue;
                };
                let authored = directory.join(relative);
                let canonical = authored
                    .canonicalize()
                    .map_err(|_| changed_input(&authored))?;
                if !root.assets.contains(&canonical) || !canonical.starts_with(&source.package) {
                    return Err(changed_input(&authored));
                }
                self.capture_geometry_binding(authored, &canonical)?;
            }
            for program in &assembly.integration.behaviors {
                let ProgramCode::Behavior(
                    Reference::Owned(relative) | Reference::External(relative),
                ) = &program.code
                else {
                    continue;
                };
                let authored = directory.join(relative);
                let resolved = root
                    .behavior_sources
                    .get(&(source.path.clone(), program.id.clone()))
                    .ok_or_else(|| changed_source(&authored))?;
                self.capture_source_binding(authored, resolved)?;
            }
        }
        Ok(())
    }

    fn capture_mechanical_sources(
        &mut self,
        root: &ResolvedRoot,
    ) -> Result<BTreeMap<PathBuf, SourceDigest>, String> {
        let owner = root
            .definitions
            .get(&root.entry)
            .ok_or("The mechanical edit has no owning definition.")?;
        let project = project::directory(&root.entry);
        self.capture_source(owner, project)?;
        for occurrence in &root.occurrences {
            if occurrence.declaration.is_some() {
                self.capture_occurrence(root, occurrence, project)?;
            }
        }
        Ok(root
            .definitions
            .iter()
            .filter(|(_, source)| source.document.kind().is_assembly())
            .map(|(entry, source)| (entry.clone(), source.document.digest()))
            .collect())
    }

    pub(in crate::studio_session) fn include_edits(
        &mut self,
        session: &DocumentSession,
        candidate: &DocumentSession,
        edits: &[ProjectEdits],
    ) -> Result<(), String> {
        for change in edits {
            let shared = needs_shared_cad_baseline(&change.edits);
            let physics = change
                .edits
                .iter()
                .filter_map(|edit| match edit {
                    Edit::ReplaceSolid(solid) => Some(&solid.id),
                    _ => None,
                })
                .collect::<BTreeSet<_>>();
            let materials = change
                .edits
                .iter()
                .filter_map(|edit| match edit {
                    Edit::SetMaterial(material) => Some(&material.id),
                    _ => None,
                })
                .collect::<BTreeSet<_>>();
            if !shared
                && physics.is_empty()
                && materials.is_empty()
                && !change
                    .edits
                    .iter()
                    .any(|edit| explicit_cad_solid(edit).is_some())
            {
                continue;
            }
            let entry = &change.entry;
            let root = candidate.resolve_project_document(entry)?;
            let owner = root
                .definitions
                .get(entry)
                .ok_or("The CAD candidate has no owning definition.")?;
            if !owner.editable {
                return Err(format!("{} is read-only.", entry.display()));
            }
            let previous = shared
                .then(|| session.project_document(entry))
                .transpose()?;
            if previous
                .as_ref()
                .is_some_and(|previous| previous.digest() != change.expected)
            {
                return Err(format!(
                    "{} changed while selecting the shared CAD geometry. Preview the batch again.",
                    entry.display()
                ));
            }
            let solids =
                edited_cad_solids(entry, previous.as_deref(), &owner.document, &change.edits)?;
            let mut available = None;
            let mut revisions = BTreeMap::new();
            for solid in solids {
                let (geometry, _) = super::cad::target(&owner.document, solid)
                    .map_err(|error| format!("{}: {error}", entry.display()))?;
                let key = self.include_geometry(&root, owner, solid, geometry, &mut available)?;
                revisions.insert(solid.clone(), key);
            }
            if let Definition::Assembly(component) = owner.document.definition() {
                let uses_changed_material = |reference: &MaterialRef| matches!(reference, MaterialRef::Local(id) if materials.contains(id));
                for solid in component.solids.iter().filter(|solid| {
                    solid.mass == MassProperties::Derived
                        && (physics.contains(&solid.id)
                            || uses_changed_material(&solid.physical)
                            || solid
                                .regions
                                .iter()
                                .any(|region| uses_changed_material(&region.physical)))
                }) {
                    let geometry = solid
                        .geometry
                        .requires_preparation()
                        .then(|| {
                            self.include_geometry(
                                &root,
                                owner,
                                &solid.id,
                                &solid.geometry,
                                &mut available,
                            )
                        })
                        .transpose()?;
                    self.mass_checks.push(CalculatedMass {
                        materials: SolidMaterials::capture(solid, owner.document.materials())?,
                        solid: solid.clone(),
                        geometry,
                    });
                }
            }
            self.candidate.owners.insert(
                entry.to_path_buf(),
                Owner {
                    revision: owner.document.digest(),
                    solids: revisions,
                },
            );
        }
        Ok(())
    }

    pub(in crate::studio_session) fn include_attachment(
        &mut self,
        root: &ResolvedRoot,
        graph: &Graph,
        attachment: &Attachment,
    ) -> Result<(), String> {
        let owner = root
            .definitions
            .get(&root.entry)
            .ok_or("The attachment has no owning definition.")?;
        let authoring_project = project::directory(&root.entry);
        self.capture_source(owner, authoring_project)?;
        let mut available = None;
        let mut capture_endpoint = |endpoint: &Endpoint| -> Result<MechanicalEndpoint, String> {
            let interface = graph.endpoint(&[], endpoint)?;
            let body = graph
                .bodies
                .get(&interface.body)
                .ok_or("The attachment Solid is missing.")?;
            let owner = root
                .definitions
                .get(&body.source)
                .ok_or("The attachment Solid has no owning definition.")?;
            for depth in 1..=interface.body.scope.len() {
                let scope = &interface.body.scope[..depth];
                let occurrence = root
                    .occurrences
                    .iter()
                    .find(|occurrence| occurrence.path.instances == scope)
                    .ok_or("An attachment occurrence has no owning definition.")?;
                self.capture_occurrence(root, occurrence, authoring_project)?;
            }
            let geometry = &body.solid.geometry;
            let key = geometry
                .requires_preparation()
                .then(|| {
                    self.include_geometry(root, owner, &body.solid.id, geometry, &mut available)
                })
                .transpose()?;
            if let Some(key) = &key {
                self.retained_assets.insert(key.clone());
            }
            Ok(MechanicalEndpoint {
                pose: graph.world(&interface)?,
                address: interface.body,
                source: body.source.clone(),
                revision: owner.document.digest(),
                geometry: key,
            })
        };
        let endpoints = [
            capture_endpoint(&attachment.a)?,
            capture_endpoint(&attachment.b)?,
        ];
        let input = MechanicalInput {
            attachment: attachment.clone(),
            endpoints,
        };
        if self
            .candidate
            .attachments
            .insert((root.entry.clone(), attachment.id.clone()), input)
            .is_some()
        {
            return Err(format!(
                "Attachment '{}' is staged more than once.",
                attachment.id
            ));
        }
        Ok(())
    }

    fn capture_occurrence(
        &mut self,
        root: &ResolvedRoot,
        occurrence: &Occurrence,
        authoring_project: Option<&Path>,
    ) -> Result<(), String> {
        let source = root
            .definitions
            .get(&occurrence.source)
            .ok_or("An attachment occurrence has no source definition.")?;
        self.capture_source(source, authoring_project)?;
        let (parent, id) = occurrence
            .declaration
            .as_ref()
            .ok_or("An attachment occurrence has no declaring assembly.")?;
        let include = root
            .definitions
            .get(parent)
            .and_then(|owner| {
                owner
                    .document
                    .definition()
                    .children()
                    .iter()
                    .find(|child| &child.id == id)
            })
            .ok_or("The declaring assembly has no attachment occurrence.")?;
        match &include.reference {
            Reference::Owned(relative) | Reference::External(relative) => {
                let authored = parent
                    .parent()
                    .ok_or("The declaring assembly has no source directory.")?
                    .join(relative);
                self.capture_source_binding(authored, &occurrence.source)?;
            }
            Reference::Library(_) => {
                let manifest = project::directory(parent)
                    .ok_or("The attachment's Library occurrence has no owning Project.")?
                    .join(project::MANIFEST);
                let revision = root
                    .project_manifests
                    .get(&manifest)
                    .copied()
                    .ok_or_else(|| changed_source(&manifest))?;
                self.capture_xml(&manifest, Some(revision))?;
            }
        }
        Ok(())
    }

    fn capture_source_binding(&mut self, authored: PathBuf, expected: &Path) -> Result<(), String> {
        if !authored.canonicalize().is_ok_and(|path| path == expected)
            || self
                .candidate
                .source_bindings
                .insert(authored.clone(), expected.to_path_buf())
                .is_some_and(|before| before != expected)
        {
            return Err(changed_source(&authored));
        }
        Ok(())
    }

    fn capture_geometry_binding(
        &mut self,
        authored: PathBuf,
        expected: &Path,
    ) -> Result<(), String> {
        if self
            .candidate
            .geometry_bindings
            .insert(authored.clone(), expected.to_path_buf())
            .is_some_and(|before| before != expected)
        {
            return Err(changed_input(&authored));
        }
        Ok(())
    }

    fn capture_source(
        &mut self,
        source: &DefinitionSource,
        authoring_project: Option<&Path>,
    ) -> Result<(), String> {
        // A linked definition may still be separately edited when both belong to this Project.
        let local_source =
            authoring_project.is_some() && project::directory(&source.path) == authoring_project;
        self.capture_xml(
            &source.path,
            (!source.editable && !local_source).then(|| source.document.digest()),
        )
    }

    fn capture_xml(
        &mut self,
        path: &Path,
        disk_revision: Option<SourceDigest>,
    ) -> Result<(), String> {
        let stamp = Stamp::read(path).ok_or_else(|| changed_source(path))?;
        let captured = self
            .candidate
            .sources
            .entry(path.to_path_buf())
            .or_insert_with(|| SourceInput {
                stamp: stamp.clone(),
                read_only_revision: None,
            });
        if captured.stamp != stamp {
            return Err(changed_source(path));
        }
        if let Some(revision) = disk_revision
            && captured.read_only_revision != Some(revision)
        {
            let bytes = crate::file_io::read(path, phoxal_tooling::format::MAX_BYTES)
                .map_err(|_| changed_source(path))?;
            if SourceDigest::capture(&bytes) != revision
                || Stamp::read(path).as_ref() != Some(&stamp)
            {
                return Err(changed_source(path));
            }
            captured.read_only_revision = Some(revision);
        }
        Ok(())
    }

    fn include_geometry(
        &mut self,
        root: &ResolvedRoot,
        owner: &DefinitionSource,
        solid: &ObjectId,
        geometry: &Geometry,
        available: &mut Option<BTreeMap<Key, assets::Request>>,
    ) -> Result<Key, String> {
        let entry = &owner.path;
        let key = assets::key(entry, geometry).ok_or_else(|| {
            format!(
                "{}: Could not identify geometry of Solid {solid}.",
                entry.display()
            )
        })?;
        if let Some(canonical) = key.input_path() {
            if !canonical.starts_with(&owner.package) || !root.assets.contains(canonical) {
                return Err(format!(
                    "{}: Geometry of Solid {solid} must remain inside its owning package.",
                    entry.display()
                ));
            }
            let relative = geometry
                .external_asset()
                .ok_or("Prepared geometry has no authored asset path.")?;
            let authored = entry
                .parent()
                .ok_or("The definition has no owning directory.")?
                .join(relative);
            self.capture_geometry_binding(authored, canonical)?;
        }
        if !self.requests.contains_key(&key) {
            let request = available
                .get_or_insert_with(|| assets::requests(root))
                .remove(&key)
                .ok_or_else(|| {
                    format!(
                        "{}: Geometry of Solid {solid} was not admitted.",
                        entry.display()
                    )
                })?;
            self.requests.insert(key.clone(), request);
        }
        Ok(key)
    }

    pub(in crate::studio_session) fn verify_sources(&self) -> Result<(), String> {
        self.candidate.verify_sources()
    }

    pub(in crate::studio_session) fn is_empty(&self) -> bool {
        self.requests.is_empty() && self.mass_checks.is_empty() && self.software.is_empty()
    }

    pub(super) fn checks_software(&self) -> bool {
        !self.software.is_empty()
    }

    pub(super) fn prepare(
        self,
        stock: stock::Prepared,
        cancel: &AtomicBool,
    ) -> Result<Proof, String> {
        self.candidate.verify_sources()?;
        let (mut prepared, errors) = assets::prepare(self.requests, cancel)?;
        if !errors.is_empty() {
            return Err(errors.join("\n"));
        }
        for check in self.mass_checks {
            let asset = check
                .geometry
                .and_then(|key| prepared.get(&key))
                .map(AsRef::as_ref);
            let (properties, _) = mechanics::mass(&check.solid, &check.materials, asset)
                .map_err(|error| format!("Solid {}: {error}", check.solid.id))?;
            if !mechanics::manual_mass(properties).is_valid() {
                return Err(format!(
                    "Solid {}: Calculated mass and inertia are outside the supported range.",
                    check.solid.id
                ));
            }
        }
        let mut digests = BTreeMap::new();
        for (key, asset) in &prepared {
            if let Some(path) = key.input_path() {
                let digest = asset.input_digest();
                if digests
                    .insert(path.to_path_buf(), digest)
                    .is_some_and(|before| before != digest)
                {
                    return Err(changed_input(path));
                }
            }
        }
        let mut inputs = BTreeMap::new();
        let mut remaining = assets::MAX_PREPARED_BYTES;
        for (path, digest) in digests {
            if cancel.load(Ordering::Acquire) {
                return Err("Geometry preparation cancelled.".into());
            }
            let stamp = verify_digest(&path, digest, &mut remaining)?;
            inputs.insert(path, GeometryInput { digest, stamp });
        }
        for (original, copy) in &self.candidate.retained_geometry {
            let original = inputs
                .get(original)
                .ok_or("Could not verify the original attachment geometry.")?;
            let geometry = inputs
                .get(copy)
                .ok_or("Could not verify the copied attachment geometry.")?;
            if original.digest != geometry.digest {
                return Err(format!(
                    "The copy changes the geometry of an attached Solid. {} differs from the original asset.",
                    copy.display()
                ));
            }
        }
        self.candidate.verify_sources()?;
        prepared.retain(|key, _| self.retained_assets.contains(key));
        Ok(Proof {
            candidate: self.candidate,
            inputs,
            prepared,
            stock,
            software: BTreeMap::new(),
        })
    }
}

fn same_geometry_recipe(previous: &Geometry, current: &Geometry) -> bool {
    if previous == current {
        return true;
    }
    let Some(original_asset) = previous.external_asset() else {
        return false;
    };
    let mut current = current.clone();
    let Some(copied_asset) = current.external_asset_mut() else {
        return false;
    };
    *copied_asset = original_asset.to_owned();
    previous == &current
}

impl Candidate {
    fn verify_sources(&self) -> Result<(), String> {
        for (path, expected) in &self.sources {
            if Stamp::read(path).as_ref() != Some(&expected.stamp) {
                return Err(changed_source(path));
            }
        }
        for (authored, expected) in &self.source_bindings {
            if !authored.canonicalize().is_ok_and(|path| path == *expected) {
                return Err(changed_source(authored));
            }
        }
        for (authored, expected) in &self.geometry_bindings {
            if !authored.canonicalize().is_ok_and(|path| path == *expected) {
                return Err(changed_input(authored));
            }
        }
        Ok(())
    }
}

pub(in crate::studio_session) struct Proof {
    candidate: Candidate,
    inputs: BTreeMap<PathBuf, GeometryInput>,
    prepared: assets::Prepared,
    pub(super) stock: stock::Prepared,
    software: BTreeMap<PathBuf, software::Proof>,
}

impl Proof {
    pub(in crate::studio_session) fn prepared(&self) -> &assets::Prepared {
        &self.prepared
    }

    pub(super) fn release_prepared_assets(&mut self) {
        self.prepared.clear();
    }

    pub(super) fn checked_software(&self) -> bool {
        !self.software.is_empty()
    }

    pub(super) fn prepare_software(
        &mut self,
        current: &Plan,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        self.verify_geometry(current)?;
        for (entry, root) in &current.software {
            self.software.insert(
                entry.clone(),
                software::Proof::prepare(root.clone(), cancel)?,
            );
        }
        self.verify_current(current)
    }

    /// Verify the final candidate and rehash its admitted geometry inputs before a saved write.
    pub(in crate::studio_session) fn verify(&self, current: &Plan) -> Result<(), String> {
        self.verify_current(current)?;
        self.verify_saved_inputs()?;
        self.verify_current(current)
    }

    pub(super) fn verify_saved_inputs(&self) -> Result<(), String> {
        let mut remaining = assets::MAX_PREPARED_BYTES;
        for (path, input) in &self.inputs {
            if verify_digest(path, input.digest, &mut remaining)? != input.stamp {
                return Err(changed_input(path));
            }
        }
        self.verify_captured_inputs()
    }

    /// Compare the source, poses and ordinary-file identity of bytes verified off the UI thread.
    pub(in crate::studio_session) fn verify_current(&self, current: &Plan) -> Result<(), String> {
        self.verify_geometry(current)?;
        if self.software.keys().ne(current.software.keys()) {
            return Err("The replacement software review changed. Preview the batch again.".into());
        }
        for (entry, proof) in &self.software {
            proof.verify_current(&current.software[entry])?;
        }
        Ok(())
    }

    fn verify_geometry(&self, current: &Plan) -> Result<(), String> {
        if self.candidate != current.candidate {
            return Err("Geometry candidate source changed. Preview the batch again.".into());
        }
        self.verify_captured_inputs()
    }

    pub(super) fn verify_captured_inputs(&self) -> Result<(), String> {
        self.candidate.verify_sources()?;
        for (path, input) in &self.inputs {
            if Stamp::read(path).as_ref() != Some(&input.stamp) {
                return Err(changed_input(path));
            }
        }
        Ok(())
    }
}

struct GeometryInput {
    digest: [u8; 32],
    stamp: Stamp,
}

fn verify_digest(path: &Path, digest: [u8; 32], remaining: &mut usize) -> Result<Stamp, String> {
    let before = Stamp::read(path).ok_or_else(|| changed_input(path))?;
    let bytes = crate::file_io::read(path, MAX_SOURCE_BYTES.min(*remaining)).map_err(|error| {
        format!(
            "Could not verify geometry input {}: {error}",
            path.display()
        )
    })?;
    *remaining -= bytes.len();
    if <[u8; 32]>::from(Sha256::digest(&bytes)) != digest
        || Stamp::read(path).as_ref() != Some(&before)
    {
        return Err(changed_input(path));
    }
    Ok(before)
}

fn changed_input(path: &Path) -> String {
    format!(
        "Geometry input {} changed. Preview the batch again.",
        path.display()
    )
}

fn changed_source(path: &Path) -> String {
    format!(
        "Attachment source {} changed. Preview the batch again.",
        path.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shared_cad_edit_selects_every_changed_recipe_and_skips_inactive_uses() {
        let previous = SourceDocument::parse(r#"<component schema="1" uid="uid://gxc5zxjpczzq5pqaaaaaaaaaam">
            <cad_parameter name="width" value="40 mm"/>
            <sketch id="drawing" plane="xy">
                <profile id="outer"><rectangle width="width" height="30 mm"/></profile>
            </sketch>
            <solid id="left" geometry="cad"><cad><extrude id="base" sketch="drawing" profile="outer" depth="3 mm"/></cad></solid>
            <solid id="right" geometry="cad"><cad><extrude id="base" sketch="drawing" profile="outer" depth="4 mm"/></cad></solid>
            <solid id="idle" geometry="cad"><cad>
                <box id="base" size="0.1 0.1 0.1"/>
                <extrude id="suppressed" sketch="drawing" profile="outer" depth="4 mm" mode="cut" suppressed="true"/>
            </cad></solid>
        </component>"#).unwrap();
        assert!(previous.is_valid(), "{:?}", previous.issues());
        let parameter = |expression: &str| Edit::SetComponentCadParameter {
            name: "width".into(),
            expression: expression.into(),
        };
        let shared = parameter("60 mm");
        let equivalent = parameter("0.04 m");
        let Definition::Assembly(assembly) = previous.definition() else {
            panic!("expected Component");
        };
        let mut sketch = assembly.sketches[0].clone();
        sketch.offset = crate::source::CadLength::literal_metres(0.004).unwrap();
        let draw = Edit::UpsertSketch(sketch);
        for (edit, expected) in [
            (shared, &(["left", "right"])[..]),
            (draw, &["left", "right"]),
            (equivalent, &[]),
        ] {
            let candidate = previous.apply(&edit).unwrap();
            let batch = [edit];
            let selected = edited_cad_solids(
                Path::new("component.xml"),
                Some(&previous),
                &candidate,
                &batch,
            )
            .unwrap();
            assert_eq!(
                selected.iter().map(|id| id.as_str()).collect::<Vec<_>>(),
                expected
            );
        }
    }
}
