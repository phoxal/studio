//! Zenoh management over mutually authenticated, enrollment-scoped TLS streams.

pub mod discovery;
pub mod hardware;
mod packages;
pub use packages::{check_bundle, check_packages};
#[cfg(target_os = "linux")]
mod server;
#[cfg(target_os = "linux")]
pub use server::Server;
mod transfer;
pub use transfer::{stage, stage_bundle};

use std::{future, net::SocketAddr, os::unix::fs::PermissionsExt, path::Path, time::Duration};

use serde::{Deserialize, Serialize};
use tokio::{
    io::{self, AsyncRead, AsyncWrite},
    net::{TcpStream, UnixListener, UnixStream},
    time::{Instant, timeout, timeout_at},
};
use tokio_rustls::TlsConnector;
use zenoh::{Config, Session};

use crate::{
    OperatingSystem,
    enrollment::{ALPN, ClientTrust, client_trust},
};

const INSPECT: &str = "phoxal/development-host/v1/inspect";
const SCHEMA: u32 = 1;
const CONNECT_LIMIT: Duration = Duration::from_secs(5);
const QUERY_LIMIT: Duration = Duration::from_secs(6);
const PAYLOAD_LIMIT: usize = 16 * 1024;

/// A bounded Tokio executor compatible with Zenoh's blocking lifecycle operations.
pub fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .map_err(wire_error)
}

fn require_runtime() -> Result<(), String> {
    if tokio::runtime::Handle::try_current()
        .is_ok_and(|handle| handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread)
    {
        return Ok(());
    }
    Err("Development Host management requires a multithread Tokio runtime for Zenoh.".into())
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HostStatus {
    schema: u32,
    pub fingerprint: String,
    pub service_version: String,
    pub architecture: String,
    pub operating_system: OperatingSystem,
    #[serde(default)]
    pub environment: HostEnvironment,
    pub sandbox: SandboxStatus,
}

/// Execution environment declared by the Development Host operator.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HostEnvironment {
    #[default]
    Unspecified,
    Physical,
    Emulated,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum SandboxStatus {
    Ready,
    Blocked { diagnostic: String },
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Inspect {
    schema: u32,
}

/// Inspect the Development Host using the workstation's saved endpoint identity.
pub async fn inspect(state: &Path, address: SocketAddr) -> Result<HostStatus, String> {
    with_session(state, address, QUERY_LIMIT, async |session, fingerprint| {
        let payload = serde_json::to_vec(&Inspect { schema: SCHEMA }).map_err(wire_error)?;
        let status: HostStatus = request(session, INSPECT, payload, QUERY_LIMIT).await?;
        if status.schema != SCHEMA || status.fingerprint != fingerprint {
            return Err(
                "The inspection reply does not match the enrolled Development Host.".into(),
            );
        }
        Ok(status)
    })
    .await
}

async fn with_session<T>(
    state: &Path,
    address: SocketAddr,
    deadline: Duration,
    operation: impl AsyncFnOnce(&Session, &str) -> Result<T, String>,
) -> Result<T, String> {
    require_runtime()?;
    let path = state.to_owned();
    let ClientTrust {
        config,
        name,
        fingerprint,
    } = tokio::task::spawn_blocking(move || client_trust(&path))
        .await
        .map_err(wire_error)??;
    let tls = timeout(CONNECT_LIMIT, async {
        let socket = TcpStream::connect(address)
            .await
            .map_err(|error| format!("Cannot reach the Development Host at {address}: {error}"))?;
        socket
            .set_nodelay(true)
            .map_err(|error| error.to_string())?;
        TlsConnector::from(config)
            .connect(name, socket)
            .await
            .map_err(|error| format!("Cannot authenticate the Development Host: {error}"))
    })
    .await
    .map_err(|_| "Timed out connecting to the Development Host.")??;
    require_alpn(tls.get_ref().1.alpn_protocol())?;

    let directory = private_socket_directory()?;
    let path = directory.path().join("z");
    let listener = UnixListener::bind(&path)
        .map_err(|error| format!("Cannot open the private workstation socket: {error}"))?;
    // Zenoh's session builder waits synchronously even when awaited. Forward the
    // handshake on a separate task so it can progress while the builder waits.
    let mut forwarding = tokio::task::JoinSet::new();
    forwarding.spawn(async move {
        let (unix, _) = listener.accept().await.map_err(|error| error.to_string())?;
        forward(unix, tls).await
    });
    let bridge = async {
        forwarding
            .join_next()
            .await
            .ok_or("The authenticated connection closed before inspection.")?
            .map_err(wire_error)??;
        // A graceful EOF can arrive after the reply bytes have entered the local socket.
        // Let the query consume those bytes or reach its own bounded timeout.
        future::pending().await
    };
    let query = async {
        let session = open_zenoh(&path, false).await?;
        let result = operation(&session, &fingerprint).await;
        Ok((result, session))
    };
    let expires = Instant::now() + deadline;
    let result = timeout_at(expires, async {
        tokio::select! {
            biased;
            result = query => result,
            result = bridge => result,
        }
    })
    .await;
    let result = match result {
        Ok(Ok((result, session))) => {
            // Closing the session can close the bridge. The completed operation
            // owns its outcome even if transport teardown reports a reset.
            let _ = timeout_at(expires, session.close()).await;
            result
        }
        Ok(Err(error)) => Err(error),
        Err(_) => Err("The authenticated Development Host request timed out.".into()),
    };
    forwarding.shutdown().await;
    result
}

async fn request<T: serde::de::DeserializeOwned>(
    session: &Session,
    key: &str,
    payload: Vec<u8>,
    reply_limit: Duration,
) -> Result<T, String> {
    let bytes = request_bytes(session, key, payload, reply_limit, PAYLOAD_LIMIT).await?;
    serde_json::from_slice(&bytes).map_err(wire_error)
}

async fn request_bytes(
    session: &Session,
    key: &str,
    payload: Vec<u8>,
    reply_limit: Duration,
    size_limit: usize,
) -> Result<Vec<u8>, String> {
    let replies = session
        .get(key)
        .payload(payload)
        .timeout(reply_limit)
        .await
        .map_err(wire_error)?;
    let reply = replies
        .recv_async()
        .await
        .map_err(|_| "The authenticated Development Host did not answer the request.")?;
    let sample = reply.result().map_err(|error| {
        let bytes = error.payload();
        if bytes.len() > PAYLOAD_LIMIT {
            return "The Development Host returned an oversized error.".into();
        }
        format!(
            "Development Host request failed: {}",
            String::from_utf8_lossy(&bytes.to_bytes())
        )
    })?;
    if sample.key_expr().as_str() != key || sample.payload().len() > size_limit {
        return Err("The Development Host returned an invalid reply.".into());
    }
    Ok(sample.payload().to_bytes().into_owned())
}

fn private_socket_directory() -> Result<tempfile::TempDir, String> {
    tempfile::Builder::new()
        .prefix("px-host-")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")
        .map_err(|error| format!("Cannot create a private management socket directory: {error}"))
}

async fn open_zenoh(path: &Path, listen: bool) -> Result<Session, String> {
    let path = path
        .to_str()
        .ok_or("The management socket path is invalid.")?;
    let endpoint =
        serde_json::to_string(&[format!("unixsock-stream/{path}")]).map_err(wire_error)?;
    let mut config = Config::default();
    for (key, value) in [
        ("mode", "\"peer\""),
        ("scouting/multicast/enabled", "false"),
        ("scouting/gossip/enabled", "false"),
        ("scouting/delay", "0"),
        ("listen/endpoints", "[]"),
        ("connect/endpoints", "[]"),
        ("connect/timeout_ms", "2500"),
        ("connect/exit_on_failure", "true"),
        ("adminspace/enabled", "false"),
    ] {
        config.insert_json5(key, value).map_err(wire_error)?;
    }
    // The Host only receives small requests and chunks. Workstations can receive a package report.
    let message_size = if listen {
        65_536
    } else {
        packages::PACKAGE_REPLY_LIMIT + 4096
    };
    config
        .insert_json5(
            "transport/link/rx/max_message_size",
            &message_size.to_string(),
        )
        .map_err(wire_error)?;
    let key = if listen {
        "listen/endpoints"
    } else {
        "connect/endpoints"
    };
    config.insert_json5(key, &endpoint).map_err(wire_error)?;
    zenoh::open(config).await.map_err(wire_error)
}

async fn forward(
    mut local: UnixStream,
    mut tls: impl AsyncRead + AsyncWrite + Unpin,
) -> Result<(), String> {
    io::copy_bidirectional(&mut local, &mut tls)
        .await
        .map_err(|error| format!("The authenticated management connection closed: {error}"))?;
    Ok(())
}

fn require_alpn(negotiated: Option<&[u8]>) -> Result<(), String> {
    if negotiated != Some(ALPN) {
        return Err("The peer did not negotiate the Phoxal Development Host protocol.".into());
    }
    Ok(())
}

fn wire_error(error: impl std::fmt::Display) -> String {
    format!("Development Host management: {error}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspection_reports_the_declared_environment_and_defaults_to_unspecified() {
        let mut reply = serde_json::json!({
            "schema": 1,
            "fingerprint": "fixture",
            "service_version": "0.1.0",
            "architecture": "arm64",
            "operating_system": OperatingSystem::default(),
            "sandbox": {"status": "ready"},
        });
        let status: HostStatus = serde_json::from_value(reply.clone()).unwrap();
        assert_eq!(status.environment, HostEnvironment::Unspecified);

        for (wire, expected) in [
            ("physical", HostEnvironment::Physical),
            ("emulated", HostEnvironment::Emulated),
        ] {
            reply["environment"] = wire.into();
            let status: HostStatus = serde_json::from_value(reply.clone()).unwrap();
            assert_eq!(status.environment, expected);
            assert_eq!(serde_json::to_value(status).unwrap()["environment"], wire);
        }
        reply["environment"] = "virtual".into();
        assert!(serde_json::from_value::<HostStatus>(reply).is_err());
    }

    #[test]
    fn a_current_thread_executor_returns_a_diagnostic_instead_of_entering_zenoh() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let result = runtime.block_on(inspect(
            Path::new("missing-enrollment"),
            "127.0.0.1:1".parse().unwrap(),
        ));
        assert!(
            result
                .unwrap_err()
                .contains("requires a multithread Tokio runtime")
        );
    }
}
