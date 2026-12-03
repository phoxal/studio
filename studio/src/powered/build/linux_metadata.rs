//! Reuse validated descriptions of the exact captured Linux Host image.
use phoxal::driver::{self, Metadata, ResourceDescription};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
};

pub(super) struct Expected {
    pub revision: [u8; 32],
    pub resources: Vec<ResourceDescription>,
}

pub(super) struct Cache {
    key: [u8; 32],
    path: PathBuf,
}

impl Cache {
    pub(super) fn new(
        target: &Path,
        executable: &[u8; 32],
        source: &[u8; 32],
        runtime: &[u8; 32],
        (memory_bytes, maximum_callback_fuel): (u64, u64),
    ) -> Self {
        // The captured source revision includes the Linux runtime and builder image revisions.
        let key: [u8; 32] = Sha256::new()
            .chain_update(b"phoxal-linux-host-metadata-v1\0")
            .chain_update(executable)
            .chain_update(source)
            .chain_update(runtime)
            .chain_update(memory_bytes.to_le_bytes())
            .chain_update(maximum_callback_fuel.to_le_bytes())
            .finalize()
            .into();
        let path = target
            .join("linux-host-metadata")
            .join(super::linux_environment::hex(&key));
        Self { key, path }
    }

    fn checksum(&self, payload: &[u8]) -> [u8; 32] {
        Sha256::new()
            .chain_update(self.key)
            .chain_update(payload)
            .finalize()
            .into()
    }

    pub(super) fn read(&self, expected: &[Expected]) -> Option<Vec<Metadata>> {
        let maximum = self.key.len() + expected.len() * driver::MAX_BYTES;
        let mut bytes = Vec::new();
        fs::File::open(&self.path)
            .ok()?
            .take((maximum + 1) as u64)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() > maximum {
            return None;
        }
        let (checksum, payload) = bytes.split_first_chunk::<32>()?;
        if *checksum != self.checksum(payload) {
            return None;
        }
        let descriptions: Vec<Metadata> = serde_json::from_slice(payload).ok()?;
        (descriptions.len() == expected.len()
            && descriptions
                .iter()
                .zip(expected)
                .all(|(metadata, expected)| {
                    metadata.validate().is_ok()
                        && metadata.revision == expected.revision
                        && metadata.resources == expected.resources
                }))
        .then_some(descriptions)
    }

    pub(super) fn write(&self, metadata: &[Metadata]) {
        let result = (|| -> std::io::Result<()> {
            let payload = serde_json::to_vec(metadata)?;
            if payload.len() > metadata.len() * driver::MAX_BYTES {
                return Ok(());
            }
            let directory = self.path.parent().expect("metadata cache directory");
            fs::create_dir_all(directory)?;
            let mut file = tempfile::NamedTempFile::new_in(directory)?;
            file.write_all(&self.checksum(&payload))?;
            file.write_all(&payload)?;
            file.persist(&self.path)?;
            Ok(())
        })();
        if let Err(error) = result {
            tracing::debug!(%error, "Could not cache Linux Host metadata");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_rejects_corrupt_or_misplaced_metadata_and_changed_slot_contracts() {
        let directory = tempfile::tempdir().unwrap();
        let limits = (131_072, 1_000_000);
        let cache = Cache::new(directory.path(), &[1; 32], &[2; 32], &[3; 32], limits);
        let other = Cache::new(directory.path(), &[1; 32], &[2; 32], &[4; 32], limits);
        let metadata = Metadata {
            sdk_revision: [4; 32],
            revision: [5; 32],
            queries: Vec::new(),
            events: Vec::new(),
            configuration: None,
            resources: Vec::new(),
        };
        let mut slots = [Expected {
            revision: metadata.revision,
            resources: Vec::new(),
        }];
        assert!(cache.read(&slots).is_none());
        cache.write(std::slice::from_ref(&metadata));
        assert_eq!(cache.read(&slots).unwrap(), std::slice::from_ref(&metadata));
        assert!(cache.read(&[]).is_none());
        fs::copy(&cache.path, &other.path).unwrap();
        assert!(other.read(&slots).is_none());
        slots[0].revision = [3; 32];
        assert!(cache.read(&slots).is_none());
        slots[0].revision = metadata.revision;
        let mut bytes = fs::read(&cache.path).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(&cache.path, bytes).unwrap();
        assert!(cache.read(&slots).is_none());
        cache.write(std::slice::from_ref(&metadata));
        assert_eq!(cache.read(&slots).unwrap(), [metadata]);
    }
}
