//! Capture saved authoring geometry without opening a document session.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use crate::{
    assembly::{Address, Graph},
    assets::{self, Key},
    imported::Asset,
    resolution,
};

pub(super) struct Captured {
    pub entry: PathBuf,
    pub label: String,
    pub graph: Graph,
    pub assets: BTreeMap<Key, Arc<Asset>>,
    asset_bindings: BTreeMap<Address, Key>,
}

impl Captured {
    pub(super) fn retained_asset_bytes(&self) -> usize {
        self.assets
            .values()
            .map(|asset| asset.retained_bytes())
            .sum()
    }

    /// Use the asset identity captured with the geometry so later disk changes do not hide it.
    pub(super) fn asset_key(&self, address: &Address) -> Option<&Key> {
        self.asset_bindings.get(address)
    }
}

pub(super) fn capture(path: &Path, cancel: &AtomicBool) -> Result<Captured, String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Reference preparation cancelled".into());
    }
    let root = resolution::resolve(path)?;
    root.require_valid()?;
    let document = root.root();
    if !document.kind().is_assembly() {
        return Err("Choose a saved Component or System for the Design reference.".into());
    }
    let label = document.header().name.clone();
    // Design can reference saved parts at their authored poses before they are connected for Run.
    let graph = assets::mount_frames::exchange_graph(&root, cancel)?;
    graph.require_valid()?;
    if graph.bodies.is_empty() {
        return Err("The selected definition has no Solids to display.".into());
    }
    let requests = assets::requests(&root);
    let mut asset_bindings = BTreeMap::new();
    for (address, body) in &graph.bodies {
        if body.solid.geometry.requires_preparation() {
            let key = assets::key(&body.source, &body.solid.geometry)
                .filter(|key| requests.contains_key(key))
                .ok_or_else(|| format!("Geometry is unavailable for reference Solid {address}."))?;
            asset_bindings.insert(address.clone(), key);
        }
    }
    let (assets, errors) = assets::prepare(requests, cancel)?;
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    if cancel.load(Ordering::Acquire) {
        return Err("Reference preparation cancelled".into());
    }
    Ok(Captured {
        entry: root.entry,
        label,
        graph,
        assets,
        asset_bindings,
    })
}
