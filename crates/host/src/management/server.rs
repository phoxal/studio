//! Serve a bounded, isolated Zenoh session for each admitted TLS peer.

use std::{
    future::Future,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
};

use tokio::{
    net::{TcpListener, TcpStream, UnixStream},
    sync::Semaphore,
    task::{JoinSet, spawn_blocking},
    time::timeout,
};
use tokio_rustls::TlsAcceptor;
use zenoh::{handlers::FifoChannel, query::Query};

use crate::{
    OperatingSystem,
    candidate::{check_store, inspect_packages},
    enrollment::{ServerTrust, Workstation, server_trust, trust_is_current},
};

use super::{
    CONNECT_LIMIT, HostEnvironment, HostStatus, INSPECT, Inspect, PAYLOAD_LIMIT, QUERY_LIMIT,
    SCHEMA, SandboxStatus,
    discovery::Advertisement,
    forward,
    hardware::{ACTIVATE, Hardware, OBSERVE, PORTS, PREPARE, RENEW, STATUS, STOP, SUPERVISE},
    open_zenoh,
    packages::{CHECK_PACKAGES, PACKAGE_REPLY_LIMIT, PackageRequest},
    private_socket_directory, require_alpn,
    transfer::{BEGIN, CHUNK, COMMIT, TRANSFER_LIMIT, Upload},
    wire_error,
};

const MAX_CONNECTIONS: usize = 8;
const OPERATIONS: &str = "phoxal/development-host/v1/*";
const IDLE_LIMIT: std::time::Duration =
    QUERY_LIMIT.saturating_add(std::time::Duration::from_secs(2));

struct HostFacts {
    architecture: String,
    operating_system: OperatingSystem,
    environment: HostEnvironment,
    fingerprint: String,
    name: String,
}

impl HostFacts {
    fn report_host(&self) -> super::hardware::ReportHost {
        super::hardware::ReportHost::capture(
            &self.fingerprint,
            &self.architecture,
            &self.operating_system,
            self.environment,
        )
    }
}

pub struct Server {
    listener: TcpListener,
    context: Arc<Context>,
    advertisement: Option<Advertisement>,
}

struct Context {
    state: PathBuf,
    store: PathBuf,
    facts: HostFacts,
    uploads: Arc<Semaphore>,
    package_checks: Arc<Semaphore>,
    hardware: Arc<Hardware>,
}

impl Server {
    pub async fn bind(
        state: &Path,
        store: &Path,
        address: SocketAddr,
        environment: HostEnvironment,
        gpio_bindings: Option<&Path>,
        serial_bindings: Option<&Path>,
        usb_bindings: Option<&Path>,
    ) -> Result<Self, String> {
        super::require_runtime()?;
        let state = std::path::absolute(state).map_err(wire_error)?;
        let store = std::path::absolute(store).map_err(wire_error)?;
        let gpio_bindings = gpio_bindings
            .map(std::path::absolute)
            .transpose()
            .map_err(wire_error)?;
        let serial_bindings = serial_bindings
            .map(std::path::absolute)
            .transpose()
            .map_err(wire_error)?;
        let usb_bindings = usb_bindings
            .map(std::path::absolute)
            .transpose()
            .map_err(wire_error)?;
        let path = state.clone();
        let store_path = store.clone();
        let facts = spawn_blocking(move || {
            let trust = server_trust(&path)?;
            check_store(&store_path)?;
            let inventory = crate::linux::capture(false)?;
            Ok::<_, String>(HostFacts {
                architecture: inventory.architecture,
                operating_system: inventory.os,
                environment,
                fingerprint: trust.fingerprint,
                name: trust.server_name,
            })
        })
        .await
        .map_err(wire_error)??;
        let listener = TcpListener::bind(address).await.map_err(|error| {
            format!("Cannot listen for Development Host management at {address}: {error}")
        })?;
        Ok(Self {
            listener,
            advertisement: None,
            context: Arc::new(Context {
                hardware: Arc::new(Hardware::new(
                    state.clone(),
                    store.clone(),
                    gpio_bindings,
                    serial_bindings,
                    usb_bindings,
                    facts.report_host(),
                )),
                state,
                store,
                facts,
                uploads: Arc::new(Semaphore::new(1)),
                package_checks: Arc::new(Semaphore::new(1)),
            }),
        })
    }

    pub fn local_addr(&self) -> Result<SocketAddr, String> {
        self.listener.local_addr().map_err(wire_error)
    }

    pub fn advertise(&mut self) -> Result<(), String> {
        let facts = &self.context.facts;
        if self.advertisement.is_none() {
            self.advertisement =
                Advertisement::start(self.local_addr()?, &facts.name, &facts.fingerprint)?;
        }
        Ok(())
    }

    pub async fn run(self, shutdown: impl Future<Output = ()>) -> Result<(), String> {
        let hardware = StopOnDrop(Arc::clone(&self.context.hardware));
        let mut peers = JoinSet::new();
        tokio::pin!(shutdown);
        let result = loop {
            tokio::select! {
                biased;
                _ = &mut shutdown => break Ok(()),
                _ = peers.join_next(), if !peers.is_empty() => {},
                connection = self.listener.accept() => {
                    let (socket, _) = match connection {
                        Ok(pair) => pair,
                        Err(error) => break Err(format!("Cannot accept a Development Host connection: {error}")),
                    };
                    if peers.len() < MAX_CONNECTIONS {
                        let context = Arc::clone(&self.context);
                        peers.spawn(async move {
                            // Unauthenticated, malformed and idle peers affect only their own session.
                            if let Err(error) = serve_peer(socket, context).await {
                                tracing::debug!(%error, "Development Host management session ended");
                            }
                        });
                    }
                }
            }
        };
        hardware.0.request_shutdown();
        peers.shutdown().await;
        let supervisor = Arc::clone(&hardware.0);
        let retired = spawn_blocking(move || supervisor.shutdown())
            .await
            .map_err(wire_error)?;
        result.and(retired)
    }
}

struct StopOnDrop(Arc<Hardware>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.request_shutdown();
    }
}

async fn serve_peer(socket: TcpStream, context: Arc<Context>) -> Result<(), String> {
    let path = context.state.clone();
    let trust = Arc::new(
        spawn_blocking(move || server_trust(&path))
            .await
            .map_err(wire_error)??,
    );
    socket.set_nodelay(true).map_err(wire_error)?;
    let tls = timeout(
        CONNECT_LIMIT,
        TlsAcceptor::from(Arc::clone(&trust.config)).accept(socket),
    )
    .await
    .map_err(|_| "An incoming TLS handshake expired.")?
    .map_err(wire_error)?;
    require_alpn(tls.get_ref().1.alpn_protocol())?;
    let workstation = Workstation::authenticated(tls.get_ref().1.peer_certificates())?;

    timeout(TRANSFER_LIMIT, async move {
        let directory = private_socket_directory()?;
        let path = directory.path().join("z");
        let session = open_zenoh(&path, true).await?;
        let result = async {
            let queryable = session
                .declare_queryable(OPERATIONS)
                .with(FifoChannel::new(1))
                .await
                .map_err(wire_error)?;
            let unix = UnixStream::connect(&path).await.map_err(wire_error)?;
            let respond = async {
                let mut upload = None;
                loop {
                    let query = timeout(IDLE_LIMIT, queryable.recv_async())
                        .await
                        .map_err(|_| "The session expired while waiting for a request.")?
                        .map_err(wire_error)?;
                    match respond_to(&query, &context, &trust, &workstation, &mut upload).await {
                        Ok(bytes) => query
                            .reply(query.key_expr(), bytes)
                            .await
                            .map_err(wire_error)?,
                        Err(error) => query.reply_err(error).await.map_err(wire_error)?,
                    }
                }
            };
            tokio::select! {
                result = respond => result,
                result = forward(unix, tls) => result,
            }
        }
        .await;
        let _ = session.close().await;
        result
    })
    .await
    .map_err(|_| "The incoming management session ended at its deadline.")?
}

async fn respond_to(
    query: &Query,
    context: &Context,
    trust: &Arc<ServerTrust>,
    workstation: &Workstation,
    upload: &mut Option<Upload>,
) -> Result<Vec<u8>, String> {
    let payload = query.payload();
    match query.key_expr().as_str() {
        INSPECT => inspect(payload, context, trust).await,
        CHECK_PACKAGES => check_packages(payload, context, trust).await,
        key @ (ACTIVATE | OBSERVE | PORTS | PREPARE | RENEW | STATUS | STOP | SUPERVISE) => {
            require_current_trust(&context.state, trust).await?;
            context.hardware.respond(key, payload, workstation).await
        }
        BEGIN if upload.is_none() => {
            require_current_trust(&context.state, trust).await?;
            *upload = Some(
                Upload::begin(payload, context.store.clone(), Arc::clone(&context.uploads)).await?,
            );
            Upload::ack(0)
        }
        BEGIN => Err("A hardware candidate transfer is already open on this connection.".into()),
        CHUNK => {
            let mut active = upload
                .take()
                .ok_or("Begin the hardware candidate transfer first.")?;
            let receipt = active.append(payload).await?;
            *upload = Some(active);
            Ok(receipt)
        }
        COMMIT if payload.is_none_or(|value| value.is_empty()) => {
            let active = upload
                .take()
                .ok_or("Begin the hardware candidate transfer first.")?;
            active
                .commit(
                    context.store.clone(),
                    context.state.clone(),
                    Arc::clone(trust),
                )
                .await
        }
        _ => Err("Unsupported Development Host request.".into()),
    }
}

async fn check_packages(
    payload: Option<&zenoh::bytes::ZBytes>,
    context: &Context,
    trust: &Arc<ServerTrust>,
) -> Result<Vec<u8>, String> {
    let payload = payload
        .filter(|bytes| bytes.len() <= PAYLOAD_LIMIT)
        .ok_or("Missing or oversized package inspection request.")?;
    let request: PackageRequest = serde_json::from_slice(&payload.to_bytes())
        .map_err(|_| "Invalid package inspection request.")?;
    if request.schema != SCHEMA {
        return Err("Unsupported package inspection schema.".into());
    }
    require_current_trust(&context.state, trust).await?;
    let permit = Arc::clone(&context.package_checks)
        .try_acquire_owned()
        .map_err(|_| "The Development Host is already checking a candidate. Try again.")?;
    let store = context.store.clone();
    let report = spawn_blocking(move || {
        let _permit = permit;
        inspect_packages(&store, &request.candidate)
    })
    .await
    .map_err(wire_error)??;
    require_current_trust(&context.state, trust).await?;
    let bytes = serde_json::to_vec(&report).map_err(wire_error)?;
    if bytes.len() > PACKAGE_REPLY_LIMIT {
        return Err("The package inspection report exceeds its byte limit.".into());
    }
    Ok(bytes)
}

async fn inspect(
    payload: Option<&zenoh::bytes::ZBytes>,
    context: &Context,
    trust: &Arc<ServerTrust>,
) -> Result<Vec<u8>, String> {
    let payload = payload
        .filter(|bytes| bytes.len() <= PAYLOAD_LIMIT)
        .ok_or("Missing or oversized inspection request.")?;
    let request: Inspect =
        serde_json::from_slice(&payload.to_bytes()).map_err(|_| "Invalid inspection request.")?;
    if request.schema != SCHEMA {
        return Err("Unsupported Development Host inspection schema.".into());
    }
    require_current_trust(&context.state, trust).await?;
    let sandbox = match spawn_blocking(crate::execution::verify_sandbox)
        .await
        .map_err(wire_error)?
    {
        Ok(()) => SandboxStatus::Ready,
        Err(diagnostic) => SandboxStatus::Blocked { diagnostic },
    };
    serde_json::to_vec(&HostStatus {
        schema: SCHEMA,
        fingerprint: trust.fingerprint.clone(),
        service_version: env!("CARGO_PKG_VERSION").into(),
        architecture: context.facts.architecture.clone(),
        operating_system: context.facts.operating_system.clone(),
        environment: context.facts.environment,
        sandbox,
    })
    .map_err(wire_error)
}

async fn require_current_trust(state: &Path, trust: &Arc<ServerTrust>) -> Result<(), String> {
    let state = state.to_owned();
    let trust = Arc::clone(trust);
    if matches!(
        spawn_blocking(move || trust_is_current(&state, &trust))
            .await
            .map_err(wire_error)?,
        Ok(true)
    ) {
        return Ok(());
    }
    Err("The Development Host's workstation trust changed. Connect again with an approved identity.".into())
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::fs::PermissionsExt as _};

    use super::*;
    use crate::{
        candidate::{
            Bundle,
            tests::{LOCK, fixture},
        },
        enrollment, management,
    };

    #[test]
    fn enrolled_peer_inspects_and_stages_but_cannot_publish_partial_uploads() {
        super::super::runtime().unwrap().block_on(async {
            let scratch = tempfile::tempdir().unwrap();
            let host = scratch.path().join("host");
            let client = scratch.path().join("workstation");
            let invitation = scratch.path().join("invitation.json");
            let request = scratch.path().join("request.json");
            let host_info = enrollment::offer(&host, "localhost", &invitation).unwrap();
            let host_id = serde_json::to_value(host_info).unwrap()["fingerprint"]
                .as_str()
                .unwrap()
                .to_owned();
            let workstation =
                enrollment::request(&client, &invitation, &host_id, &request).unwrap();
            let workstation_info = serde_json::to_value(workstation).unwrap();
            enrollment::approve(
                &host,
                &request,
                workstation_info["fingerprint"].as_str().unwrap(),
            )
            .unwrap();

            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let store = scratch.path().join("store");
            fs::create_dir(&store).unwrap();
            fs::set_permissions(&store, fs::Permissions::from_mode(0o700)).unwrap();
            let facts = HostFacts {
                architecture: "arm64".into(),
                operating_system: OperatingSystem::default(),
                environment: HostEnvironment::Emulated,
                fingerprint: host_id.clone(),
                name: "localhost".into(),
            };
            let context = Arc::new(Context {
                hardware: Arc::new(Hardware::new(
                    host.clone(),
                    store.clone(),
                    None,
                    None,
                    None,
                    facts.report_host(),
                )),
                state: host.clone(),
                store: store.clone(),
                facts,
                uploads: Arc::new(Semaphore::new(1)),
                package_checks: Arc::new(Semaphore::new(1)),
            });
            let server = Server {
                listener,
                advertisement: None,
                context: Arc::clone(&context),
            };
            let (send, receive) = tokio::sync::oneshot::channel();
            let task = tokio::spawn(server.run(async move {
                let _ = receive.await;
            }));
            let stalled_peer = TcpStream::connect(address).await.unwrap();
            let status = management::inspect(&client, address).await.unwrap();
            assert_eq!(status.fingerprint, host_id);
            assert_eq!(status.architecture, "arm64");

            let export = scratch.path().join("export");
            fs::create_dir(&export).unwrap();
            let (application, manifest) = fixture();
            fs::write(export.join("application"), &application).unwrap();
            fs::write(export.join("Cargo.lock"), LOCK).unwrap();
            fs::write(
                export.join("hardware.json"),
                serde_json::to_vec(&manifest).unwrap(),
            )
            .unwrap();

            let bundle = Bundle::from_directory(&export).unwrap();
            let header =
                serde_json::to_vec(&super::super::transfer::Transfer::for_bundle(&bundle)).unwrap();
            management::with_session(&client, address, QUERY_LIMIT, async |session, _| {
                let _: serde_json::Value =
                    management::request(session, BEGIN, header.clone(), QUERY_LIMIT).await?;
                Ok(())
            })
            .await
            .unwrap();
            let permit = timeout(QUERY_LIMIT, context.uploads.acquire())
                .await
                .unwrap()
                .unwrap();
            assert!(fs::read_dir(&store).unwrap().next().is_none());
            drop(permit);

            management::with_session(&client, address, QUERY_LIMIT, async |session, _| {
                let _: serde_json::Value =
                    management::request(session, BEGIN, header, QUERY_LIMIT).await?;
                let mut chunk = 0u64.to_be_bytes().to_vec();
                chunk.push(b'{');
                let _: serde_json::Value =
                    management::request(session, CHUNK, chunk, QUERY_LIMIT).await?;
                let error = management::request::<serde_json::Value>(
                    session,
                    COMMIT,
                    Vec::new(),
                    QUERY_LIMIT,
                )
                .await
                .unwrap_err();
                assert!(error.contains("transfer is incomplete"), "{error}");
                Ok(())
            })
            .await
            .unwrap();
            assert!(fs::read_dir(&store).unwrap().next().is_none());
            let missing = management::check_packages(&client, address, &export)
                .await
                .unwrap_err();
            assert!(
                missing.contains("Cannot read staged candidate"),
                "{missing}"
            );
            let staged = management::stage(&client, address, &export).await.unwrap();
            assert_eq!(staged, bundle.staged());
            management::with_session(&client, address, QUERY_LIMIT, async |session, _| {
                let old_prepare = serde_json::to_vec(&serde_json::json!({
                    "schema": SCHEMA,
                    "id": staged.candidate,
                }))
                .unwrap();
                let error = management::request::<serde_json::Value>(
                    session,
                    management::hardware::PREPARE,
                    old_prepare,
                    QUERY_LIMIT,
                )
                .await
                .unwrap_err();
                assert!(
                    error.contains("Unsupported hardware test schema."),
                    "{error}"
                );
                Ok(())
            })
            .await
            .unwrap();
            let stale = management::hardware::activate(
                &client,
                address,
                "00000000000000000000000000000000",
                1000,
            )
            .await
            .unwrap_err();
            assert!(stale.contains("stale"), "{stale}");
            assert!(
                management::hardware::status(&client, address)
                    .await
                    .unwrap()
                    .run
                    .is_none()
            );
            let unconfigured = management::hardware::prepare(&client, address, &staged.candidate)
                .await
                .unwrap_err();
            assert!(unconfigured.contains("--gpio-bindings"), "{unconfigured}");
            assert!(
                management::hardware::status(&client, address)
                    .await
                    .unwrap()
                    .run
                    .is_none()
            );
            assert_eq!(
                fs::read(store.join(&staged.candidate).join("application")).unwrap(),
                application
            );
            assert_eq!(
                management::stage(&client, address, &export).await.unwrap(),
                staged
            );
            assert_eq!(fs::read_dir(&store).unwrap().count(), 1);
            let remote = management::check_packages(&client, address, &export)
                .await
                .unwrap();
            let local = inspect_packages(&store, &staged.candidate).unwrap();
            assert_eq!(
                serde_json::to_vec(&remote).unwrap(),
                serde_json::to_vec(&local).unwrap()
            );

            let old_trust = Arc::new(server_trust(&host).unwrap());
            enrollment::reset(&host).unwrap();
            let request = serde_json::to_vec(&Inspect { schema: SCHEMA })
                .unwrap()
                .into();
            let stale = inspect(Some(&request), &context, &old_trust)
                .await
                .unwrap_err();
            assert!(stale.contains("trust changed"));
            assert!(management::inspect(&client, address).await.is_err());
            drop(stalled_peer);
            send.send(()).unwrap();
            task.await.unwrap().unwrap();
        });
    }
}
