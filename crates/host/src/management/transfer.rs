//! Transfer a verified hardware export through bounded Zenoh requests.

use std::{net::SocketAddr, path::Path, time::Duration};

use phoxal_runtime::elf::MAX_APPLICATION_BYTES;
use serde::{Deserialize, Serialize};

use crate::candidate::{Bundle, LOCK_LIMIT, MANIFEST_LIMIT, Staged};

use super::{QUERY_LIMIT, SCHEMA, request, require_runtime, wire_error, with_session};

pub(super) const BEGIN: &str = "phoxal/development-host/v1/stage-begin";
pub(super) const CHUNK: &str = "phoxal/development-host/v1/stage-chunk";
pub(super) const COMMIT: &str = "phoxal/development-host/v1/stage-commit";
pub(super) const TRANSFER_LIMIT: Duration = Duration::from_secs(300);
const COMMIT_LIMIT: Duration = Duration::from_secs(90);
const CHUNK_LIMIT: usize = 48 * 1024;
const OFFSET_BYTES: usize = size_of::<u64>();

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Transfer {
    schema: u32,
    candidate: String,
    manifest_bytes: usize,
    application_bytes: usize,
    lock_bytes: usize,
}

impl Transfer {
    pub(super) fn for_bundle(bundle: &Bundle) -> Self {
        let [manifest, application, lock] = bundle.files();
        Self {
            schema: SCHEMA,
            candidate: bundle.staged().candidate,
            manifest_bytes: manifest.len(),
            application_bytes: application.len(),
            lock_bytes: lock.len(),
        }
    }

    fn size(&self) -> Result<usize, String> {
        if self.schema != SCHEMA
            || self.candidate.len() != 64
            || !(1..=MANIFEST_LIMIT).contains(&self.manifest_bytes)
            || !(1..=MAX_APPLICATION_BYTES).contains(&self.application_bytes)
            || !(1..=LOCK_LIMIT).contains(&self.lock_bytes)
        {
            return Err("Invalid hardware candidate transfer schema, identity or size.".into());
        }
        Ok(self.manifest_bytes + self.application_bytes + self.lock_bytes)
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Received {
    bytes: usize,
}

/// Store the exact exported hardware candidate on the enrolled Host without starting it.
pub async fn stage(state: &Path, address: SocketAddr, export: &Path) -> Result<Staged, String> {
    require_runtime()?;
    let path = export.to_owned();
    let bundle = tokio::task::spawn_blocking(move || Bundle::from_directory(&path))
        .await
        .map_err(wire_error)??;
    stage_bundle(state, address, &bundle).await
}

pub async fn stage_bundle(
    state: &Path,
    address: SocketAddr,
    bundle: &Bundle,
) -> Result<Staged, String> {
    let expected = bundle.staged();
    let transfer = Transfer::for_bundle(bundle);
    transfer.size()?;
    let header = serde_json::to_vec(&transfer).map_err(wire_error)?;
    with_session(state, address, TRANSFER_LIMIT, async |session, _| {
        let received: Received = request(session, BEGIN, header, QUERY_LIMIT).await?;
        if received.bytes != 0 {
            return Err("The Development Host returned an invalid transfer offset.".into());
        }
        let mut bytes: usize = 0;
        for chunk in bundle
            .files()
            .into_iter()
            .flat_map(|file| file.chunks(CHUNK_LIMIT))
        {
            let mut payload = Vec::with_capacity(OFFSET_BYTES + chunk.len());
            payload.extend_from_slice(&(bytes as u64).to_be_bytes());
            payload.extend_from_slice(chunk);
            let received: Received = request(session, CHUNK, payload, QUERY_LIMIT).await?;
            bytes += chunk.len();
            if received.bytes != bytes {
                return Err("The Development Host returned an invalid transfer offset.".into());
            }
        }
        let staged: Staged = request(session, COMMIT, Vec::new(), COMMIT_LIMIT).await?;
        if staged != expected {
            return Err(
                "The Development Host staged receipt differs from the hardware export.".into(),
            );
        }
        Ok(staged)
    })
    .await
}

#[cfg(target_os = "linux")]
pub(super) use linux::Upload;

#[cfg(target_os = "linux")]
mod linux {
    use std::{
        io::{Read as _, Seek as _, SeekFrom},
        path::PathBuf,
        sync::Arc,
    };

    use tokio::{
        fs::File,
        io::AsyncWriteExt as _,
        sync::{OwnedSemaphorePermit, Semaphore},
    };
    use zenoh::bytes::ZBytes;

    use super::{super::PAYLOAD_LIMIT, *};
    use crate::{
        candidate::{receive_file, stage_bundle},
        enrollment::{ServerTrust, trust_is_current},
    };

    pub(in crate::management) struct Upload {
        transfer: Transfer,
        file: File,
        received: usize,
        size: usize,
        permit: OwnedSemaphorePermit,
    }

    impl Upload {
        pub(in crate::management) async fn begin(
            payload: Option<&ZBytes>,
            store: PathBuf,
            limit: Arc<Semaphore>,
        ) -> Result<Self, String> {
            let payload = payload
                .filter(|payload| payload.len() <= PAYLOAD_LIMIT)
                .ok_or("Missing or oversized hardware candidate transfer header.")?;
            let transfer: Transfer = serde_json::from_slice(&payload.to_bytes())
                .map_err(|_| "Invalid hardware candidate transfer header.")?;
            let size = transfer.size()?;
            let permit = limit.try_acquire_owned().map_err(|_| {
                "Another hardware candidate is being transferred to this Development Host. Try again."
            })?;
            // The receive file is unlinked and cannot become a runnable or visible candidate.
            let temporary = tokio::task::spawn_blocking(move || receive_file(&store))
                .await
                .map_err(wire_error)??;
            Ok(Self {
                transfer,
                file: File::from_std(temporary),
                received: 0,
                size,
                permit,
            })
        }

        pub(in crate::management) async fn append(
            &mut self,
            payload: Option<&ZBytes>,
        ) -> Result<Vec<u8>, String> {
            let payload = payload
                .filter(|payload| {
                    (OFFSET_BYTES + 1..=OFFSET_BYTES + CHUNK_LIMIT).contains(&payload.len())
                })
                .ok_or("Missing or oversized hardware candidate chunk.")?;
            let raw = payload.to_bytes();
            let (offset, chunk) = raw.split_at(OFFSET_BYTES);
            let offset = u64::from_be_bytes(offset.try_into().map_err(wire_error)?);
            if offset != self.received as u64 || chunk.len() > self.size - self.received {
                return Err(
                    "Hardware candidate chunks must arrive in order within the declared size."
                        .into(),
                );
            }
            self.file.write_all(chunk).await.map_err(wire_error)?;
            self.received += chunk.len();
            Self::ack(self.received)
        }

        pub(in crate::management) fn ack(bytes: usize) -> Result<Vec<u8>, String> {
            serde_json::to_vec(&Received { bytes }).map_err(wire_error)
        }

        pub(in crate::management) async fn commit(
            mut self,
            store: PathBuf,
            state: PathBuf,
            trust: Arc<ServerTrust>,
        ) -> Result<Vec<u8>, String> {
            if self.received != self.size {
                return Err("The hardware candidate transfer is incomplete.".into());
            }
            self.file.flush().await.map_err(wire_error)?;
            let mut file = self.file.into_std().await;
            tokio::task::spawn_blocking(move || {
                let _permit = self.permit;
                let bundle = read_bundle(&mut file, &self.transfer)?;
                if bundle.staged().candidate != self.transfer.candidate {
                    return Err("The hardware candidate does not match the declared identity.".into());
                }
                if !matches!(trust_is_current(&state, &trust), Ok(true)) {
                    return Err("The Development Host's workstation trust changed. Connect again with an approved identity.".into());
                }
                let staged = stage_bundle(&bundle, &store)?;
                serde_json::to_vec(&staged).map_err(wire_error)
            })
            .await
            .map_err(wire_error)?
        }
    }

    fn read_bundle(file: &mut std::fs::File, transfer: &Transfer) -> Result<Bundle, String> {
        file.seek(SeekFrom::Start(0)).map_err(wire_error)?;
        let mut read = |size| {
            let mut bytes = vec![0; size];
            file.read_exact(&mut bytes).map_err(wire_error)?;
            Ok::<_, String>(bytes)
        };
        let manifest = read(transfer.manifest_bytes)?;
        let application = read(transfer.application_bytes)?;
        let lock = read(transfer.lock_bytes)?;
        Bundle::from_transfer(&manifest, application, lock)
    }
}
