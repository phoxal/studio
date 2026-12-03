//! Managed Linux evidence for a replacement that participates in simulated software.

use super::{Stamp, changed_input, verify_digest};
use crate::{
    assets,
    powered::build::{
        ReviewedInputs,
        standalone::{Build, Capture},
    },
    resolution::ResolvedRoot,
};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) struct Proof {
    capture: Capture,
    rust: ReviewedInputs,
    assets: BTreeMap<PathBuf, Stamp>,
}

impl Proof {
    pub(super) fn prepare(root: ResolvedRoot, cancel: &AtomicBool) -> Result<Self, String> {
        let entry = root.entry.clone();
        Self::prepare_build(root, cancel).map_err(|error| {
            format!(
                "{}: Managed Linux replacement build failed. {error}",
                entry.display()
            )
        })
    }

    fn prepare_build(root: ResolvedRoot, cancel: &AtomicBool) -> Result<Self, String> {
        let capture = Build::new(root, 2_000_000, cancel)?.prepare(cancel, None, |_| {})?;
        capture.artifact.require_compiler_inputs()?;
        let rust = capture.artifact.rust_inputs().reviewed_files()?;
        let mut remaining = assets::MAX_PREPARED_BYTES;
        let mut assets = BTreeMap::new();
        for (path, revision) in capture.asset_revisions.as_ref().map_err(Clone::clone)? {
            if cancel.load(Ordering::Acquire) {
                return Err("Replacement preparation cancelled.".into());
            }
            let stamp = verify_digest(path, *revision.as_bytes(), &mut remaining)?;
            assets.insert(path.clone(), stamp);
        }
        let proof = Self {
            capture,
            rust,
            assets,
        };
        proof.verify_current(&proof.capture.root)?;
        Ok(proof)
    }

    pub(super) fn verify_current(&self, candidate: &ResolvedRoot) -> Result<(), String> {
        if !self.capture.source_matches(candidate) || self.assets.keys().ne(candidate.assets.iter())
        {
            return Err(format!(
                "{} changed after the managed Linux replacement build. Review the replacement again.",
                candidate.entry.display()
            ));
        }
        self.rust.verify_current()?;
        for (path, stamp) in &self.assets {
            if Stamp::read(path).as_ref() != Some(stamp) {
                return Err(changed_input(path));
            }
        }
        Ok(())
    }
}
