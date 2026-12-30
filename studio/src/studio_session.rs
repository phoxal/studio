//! Private local discovery of the live document owner.
mod document_edit;
mod project_save;
mod run_control;
mod run_observation;
mod solid_inspection;
use crate::assets::measurement;
pub(crate) use run_observation::Query as RunQuery;
pub(crate) mod viewport_capture;
use document_edit::project_batch;
pub(crate) use document_edit::project_batch::{
    ComponentReplacementRequest, ReviewedComponentReplacement, review_component_replacement,
};
pub(crate) use run_control::Action as RunAction;

use bevy::prelude::{App, Commands, Last, ResMut, Resource, Startup};
use nix::unistd::geteuid;
use phoxal_project::ownership::WriteLease;
use phoxal_tooling::project::Project;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{self, Write as _};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use std::{borrow::Cow, fs};
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader,
};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot};
use tokio::task::JoinSet;
use tokio::time::timeout;
use uuid::Uuid;

use crate::{app::Editor, documents::DocumentSession};

const PROTOCOL: u32 = 1;
// Grouped edits are serialized without indentation. Reserve space for the request envelope.
const REQUEST_BYTES: usize = project_batch::MAX_GROUP_BYTES + 16 * 1024;
const RESPONSE_BYTES: usize = 64 * 1024;
const CLIENTS: usize = 8;
const IO_TIMEOUT: Duration = Duration::from_secs(2);
const CAPTURE_TIMEOUT: Duration = Duration::from_secs(8);
const VIEWPORT_TIMEOUT: Duration = Duration::from_secs(16);
const LIVE_TIMEOUT: Duration = Duration::from_secs(6);
const HOLD_TIMEOUT: Duration = Duration::from_secs(12);
const GEOMETRY_TIMEOUT: Duration = Duration::from_secs(42);
const REPLACEMENT_TIMEOUT: Duration = Duration::from_secs(330);
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(48);
const REQUEST_TIMEOUT: Duration = Duration::from_millis(400);

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Session {
    id: Uuid,
    project: PathBuf,
    package: PathBuf,
    entry: PathBuf,
    name: String,
    definition_uid: Option<String>,
    definition_version: String,
    document_revision: String,
    dirty: bool,
    recovery_pending: bool,
    run_status: RunStatus,
    untitled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RunStatus {
    Stopped,
    Preparing,
    Running,
    Paused,
    Faulted,
}

impl RunStatus {
    fn from_readout(preparing: bool, state: &crate::run::Readout) -> Self {
        if preparing {
            return Self::Preparing;
        }
        match state.mode {
            crate::run::Mode::Stopped => Self::Stopped,
            crate::run::Mode::Running => Self::Running,
            crate::run::Mode::Paused => Self::Paused,
            crate::run::Mode::Faulted => Self::Faulted,
        }
    }
}

impl Session {
    fn from_editor(id: Uuid, editor: &Editor) -> Option<Self> {
        let session = editor.live_authoring_session()?;
        if editor.quit || editor.untitled() {
            return None;
        }
        Some(Self::from_document(id, editor, session))
    }

    fn for_run(id: Uuid, editor: &Editor) -> Option<Self> {
        if editor.quit {
            return None;
        }
        Some(Self::from_document(
            id,
            editor,
            editor.live_authoring_session()?,
        ))
    }

    fn from_document(
        id: Uuid,
        editor: &Editor,
        session: &crate::documents::DocumentSession,
    ) -> Self {
        let document = session.root();
        let run_status = RunStatus::from_readout(editor.run.preparing, editor.displayed_run());
        Self {
            id,
            project: phoxal_tooling::project::directory(&session.entry)
                .unwrap_or(&session.package)
                .to_path_buf(),
            package: session.package.clone(),
            entry: session.entry.clone(),
            name: document.header().name.clone(),
            definition_uid: document.header().uid.as_ref().map(ToString::to_string),
            definition_version: document.header().version.to_string(),
            document_revision: hex(document.digest().as_bytes()),
            dirty: crate::state::dirty(session),
            recovery_pending: editor.recovery.is_some(),
            run_status,
            untitled: editor.untitled(),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    protocol: u32,
    operation: Operation,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Operation {
    Inspect,
    CaptureViewport {
        entry: PathBuf,
        #[serde(default)]
        view: Option<crate::viewport::independent::View>,
    },
    Edit(document_edit::Request),
    PreviewEdit(document_edit::Request),
    EditProject(project_batch::Request),
    InspectProjectDefinitions(project_batch::Inspect),
    SaveProject(project_save::Request),
    InspectAuthoring {
        entry: PathBuf,
        query: AuthoringQuery,
    },
    MeasureGeometry {
        entry: PathBuf,
        request: measurement::Request,
    },
    Run(run_control::Request),
    Hold(run_control::Hold),
    PublicPort(run_control::PublicPort),
    Observe(run_observation::Request),
}

#[derive(Serialize, Deserialize)]
struct Reply {
    protocol: u32,
    id: Uuid,
    result: Response,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Response {
    Session(Advertisement),
    Viewport(viewport_capture::Header),
    Error(String),
    Edit(document_edit::Outcome),
    ProjectEdits(project_batch::Report),
    ProjectRevisions(project_batch::Revisions),
    ProjectSaved(project_save::Report),
    Authoring(AuthoringReport),
    GeometryMeasurement(measurement::Report),
    Run(run_control::Outcome),
    Held(crate::run::input::Receipt),
    PublicPort(crate::powered::live::Receipt),
    Observation(run_observation::Report),
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum AuthoringQuery {
    BehaviorSettings { occurrence: String },
    InspectedSolid { address: String },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum AuthoringReport {
    BehaviorSettings(document_edit::behavior::Inventory),
    InspectedSolid(Box<solid_inspection::Report>),
}

impl AuthoringQuery {
    fn inspect(
        self,
        root: &crate::resolution::ResolvedRoot,
        cached: Option<&crate::assembly::Graph>,
        prepared: Option<&crate::assets::Prepared>,
    ) -> Result<AuthoringReport, String> {
        match self {
            Self::BehaviorSettings { occurrence } => {
                document_edit::behavior::inspect(root, &occurrence, cached)
                    .map(AuthoringReport::BehaviorSettings)
            }
            Self::InspectedSolid { address } => solid_inspection::inspect(root, &address, prepared)
                .map(|report| AuthoringReport::InspectedSolid(Box::new(report))),
        }
    }

    fn live(self, editor: &Editor, id: Uuid, entry: &Path) -> Result<AuthoringReport, String> {
        let root = authoring_root(editor, id, entry)?;
        let cached = if matches!(&root, Cow::Borrowed(_)) {
            editor.graph.as_ref()
        } else {
            None
        };
        self.inspect(root.as_ref(), cached, Some(&editor.assets.ready))
    }
}

fn authoring_root<'a>(
    editor: &'a Editor,
    id: Uuid,
    entry: &Path,
) -> Result<Cow<'a, crate::resolution::ResolvedRoot>, String> {
    let active =
        Session::from_editor(id, editor).ok_or("Studio no longer has the Project open.")?;
    if active.entry == entry && editor.design_draft.is_none() {
        return editor
            .resolved
            .as_ref()
            .filter(|root| {
                root.entry == entry
                    && hex(root.root().digest().as_bytes()) == active.document_revision
            })
            .map(Cow::Borrowed)
            .ok_or_else(|| "Wait for Studio to finish resolving the open document.".into());
    }
    let project = editor
        .live_authoring_session()
        .expect("advertised session has source");
    project.resolve_project_document(entry).map(Cow::Owned)
}

#[derive(Serialize, Deserialize)]
struct Advertisement {
    session: Option<Session>,
    // Retained tab leases also exclude detached writers.
    reserved_packages: Vec<PathBuf>,
}

impl Advertisement {
    fn from_editor(id: Uuid, editor: &Editor) -> Self {
        let session = Session::for_run(id, editor);
        let reserved_packages = editor
            .tab_leases()
            .map(|lease| lease.owner().to_owned())
            .filter(|path| {
                session
                    .as_ref()
                    .is_none_or(|active| active.project != *path && active.package != *path)
            })
            .collect();
        Self {
            session,
            reserved_packages,
        }
    }
}

enum UiRequest {
    Inspect(oneshot::Sender<Advertisement>),
    Capture(viewport_capture::Capture),
    Edit {
        request: document_edit::Request,
        dry_run: bool,
        expires: Instant,
        reply: oneshot::Sender<document_edit::Outcome>,
    },
    EditProject {
        request: project_batch::Request,
        expires: Instant,
        reply: oneshot::Sender<Result<project_batch::Report, String>>,
    },
    InspectProjectDefinitions {
        request: project_batch::Inspect,
        expires: Instant,
        reply: oneshot::Sender<Result<project_batch::Revisions, String>>,
    },
    SaveProject {
        request: project_save::Request,
        expires: Instant,
        reply: oneshot::Sender<Result<project_save::Report, String>>,
    },
    InspectAuthoring {
        entry: PathBuf,
        query: AuthoringQuery,
        expires: Instant,
        reply: oneshot::Sender<Result<AuthoringReport, String>>,
    },
    MeasureGeometry {
        entry: PathBuf,
        request: measurement::Request,
        expires: Instant,
        reply: oneshot::Sender<Result<measurement::Report, String>>,
    },
    Run {
        request: run_control::Request,
        expires: Instant,
        reply: oneshot::Sender<Result<run_control::Outcome, String>>,
    },
    Hold {
        request: run_control::Hold,
        expires: Instant,
        reply: oneshot::Sender<Result<crate::run::input::Receipt, String>>,
    },
    PublicPort {
        request: run_control::PublicPort,
        expires: Instant,
        reply: oneshot::Sender<Result<crate::powered::live::Receipt, String>>,
    },
    Observe {
        entry: PathBuf,
        reply: oneshot::Sender<Result<run_observation::Published, String>>,
    },
}

#[derive(Resource)]
struct Endpoint {
    id: Uuid,
    requests: mpsc::Receiver<UiRequest>,
    shutdown: Option<oneshot::Sender<()>>,
    worker: Option<JoinHandle<()>>,
    run: run_control::State,
    project_geometry: Option<ProjectGeometryRequest>,
    measurement: Option<MeasurementRequest>,
}

struct ProjectGeometryRequest {
    validation: project_batch::PendingGeometry,
    expires: Instant,
    reply: oneshot::Sender<Result<project_batch::Report, String>>,
}

struct MeasurementRequest {
    job: crate::preparation::Job<measurement::Report>,
    expires: Instant,
    reply: oneshot::Sender<Result<measurement::Report, String>>,
}

// The listener owns the name until shutdown, including partially initialized starts.
struct SocketPath(PathBuf);

impl Drop for SocketPath {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl Endpoint {
    fn start(directory: &Path, uid: u32) -> io::Result<Self> {
        let id = Uuid::new_v4();
        let path = socket_path(directory, id);
        let listener = std::os::unix::net::UnixListener::bind(&path)?;
        let path = SocketPath(path);
        listener.set_nonblocking(true)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let listener = {
            let _context = runtime.enter();
            UnixListener::from_std(listener)?
        };
        let (shutdown, stop) = oneshot::channel();
        let (send, requests) = mpsc::channel(CLIENTS);
        let worker = thread::Builder::new()
            .name("studio-session".into())
            .spawn(move || {
                runtime.block_on(serve(listener, id, uid, send, stop));
                drop(runtime);
                drop(path);
            })?;
        Ok(Self {
            id,
            requests,
            shutdown: Some(shutdown),
            worker: Some(worker),
            run: run_control::State::default(),
            project_geometry: None,
            measurement: None,
        })
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        if let Some(stop) = self.shutdown.take() {
            let _ = stop.send(());
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub(super) fn install(app: &mut App) {
    crate::viewport::independent::install(app);
    app.init_resource::<viewport_capture::State>()
        .add_systems(Startup, register)
        .add_systems(Last, answer);
}

fn register(mut commands: Commands) {
    let uid = geteuid().as_raw();
    match registry(uid, true).and_then(|path| Endpoint::start(&path, uid)) {
        Ok(endpoint) => commands.insert_resource(endpoint),
        Err(error) => tracing::warn!(%error, "Could not register the local Studio session"),
    }
}

fn answer(
    endpoint: Option<ResMut<Endpoint>>,
    mut editor: ResMut<Editor>,
    mut renderer: viewport_capture::Renderer,
) {
    renderer.advance();
    let Some(mut endpoint) = endpoint else {
        return;
    };
    if let Some(mut pending) = endpoint.project_geometry.take() {
        let live = || !pending.reply.is_closed() && Instant::now() < pending.expires;
        if live() {
            if let Some(result) = pending.validation.poll(&mut editor, live) {
                let _ = pending
                    .reply
                    .send(result.map(|report| report.with_save(&editor, endpoint.id)));
            } else {
                endpoint.project_geometry = Some(pending);
            }
        }
    }
    if let Some(mut pending) = endpoint.measurement.take()
        && !pending.reply.is_closed()
        && Instant::now() < pending.expires
    {
        if let Some(result) = pending.job.poll() {
            let _ = pending.reply.send(result);
        } else {
            endpoint.measurement = Some(pending);
        }
    }
    for _ in 0..CLIENTS {
        let Ok(request) = endpoint.requests.try_recv() else {
            break;
        };
        match request {
            UiRequest::Inspect(reply) => {
                if !reply.is_closed() {
                    let _ = reply.send(Advertisement::from_editor(endpoint.id, &editor));
                }
            }
            UiRequest::Capture(request) => {
                let session = Session::for_run(endpoint.id, &editor);
                renderer.capture(&editor, session, request);
            }
            UiRequest::Edit {
                request,
                dry_run,
                expires,
                reply,
            } => {
                let live = || !reply.is_closed() && Instant::now() < expires;
                if live() {
                    let session = Session::from_editor(endpoint.id, &editor);
                    let result = document_edit::apply(&mut editor, session, request, dry_run, live);
                    let _ = reply.send(result);
                }
            }
            UiRequest::EditProject {
                request,
                expires,
                reply,
            } => {
                let live = || !reply.is_closed() && Instant::now() < expires;
                if live() {
                    if request.group.needs_geometry() && endpoint.project_geometry.is_some() {
                        let _ =
                            reply.send(Err("Studio is already preparing a geometry edit.".into()));
                        continue;
                    }
                    match project_batch::start_live(&mut editor, request, live) {
                        Ok(project_batch::Live::Applied(report)) => {
                            let _ = reply.send(Ok(report.with_save(&editor, endpoint.id)));
                        }
                        Ok(project_batch::Live::Preparing(validation)) => {
                            endpoint.project_geometry = Some(ProjectGeometryRequest {
                                validation,
                                expires,
                                reply,
                            });
                        }
                        Err(error) => {
                            let _ = reply.send(Err(error));
                        }
                    }
                }
            }
            UiRequest::InspectProjectDefinitions {
                request,
                expires,
                reply,
            } => {
                if !reply.is_closed() && Instant::now() < expires {
                    let _ = reply.send(request.live(&editor, endpoint.id));
                }
            }
            UiRequest::SaveProject {
                request,
                expires,
                reply,
            } => {
                let live = || !reply.is_closed() && Instant::now() < expires;
                if live() {
                    let result = if endpoint.project_geometry.is_some() {
                        Err("Studio is preparing a Project edit. Wait for it to finish before saving.".into())
                    } else {
                        request.execute(&mut editor, endpoint.id, live)
                    };
                    let _ = reply.send(result);
                }
            }
            UiRequest::InspectAuthoring {
                entry,
                query,
                expires,
                reply,
            } => {
                if !reply.is_closed() && Instant::now() < expires {
                    let _ = reply.send(query.live(&editor, endpoint.id, &entry));
                }
            }
            UiRequest::MeasureGeometry {
                entry,
                request,
                expires,
                reply,
            } => {
                if reply.is_closed() || Instant::now() >= expires {
                    continue;
                }
                if endpoint.measurement.is_some() {
                    let _ =
                        reply.send(Err("Studio is already preparing a CLI measurement.".into()));
                    continue;
                }
                match authoring_root(&editor, endpoint.id, &entry) {
                    Ok(root) => {
                        let root = root.into_owned();
                        let job = crate::preparation::Job::spawn(move |cancel| {
                            request.evaluate(&root, &cancel)
                        });
                        endpoint.measurement = Some(MeasurementRequest {
                            job,
                            expires,
                            reply,
                        });
                    }
                    Err(error) => {
                        let _ = reply.send(Err(error));
                    }
                }
            }
            UiRequest::Run {
                request,
                expires,
                reply,
            } => {
                let live = || !reply.is_closed() && Instant::now() < expires;
                if live() {
                    let session = Session::for_run(endpoint.id, &editor);
                    let result = endpoint.run.apply(&mut editor, session, request, live);
                    let _ = reply.send(result);
                }
            }
            UiRequest::Hold {
                request,
                expires,
                reply,
            } => {
                let session = Session::for_run(endpoint.id, &editor);
                endpoint
                    .run
                    .hold(&mut editor, session, request, expires, reply);
            }
            UiRequest::PublicPort {
                request,
                expires,
                reply,
            } => {
                let session = Session::for_run(endpoint.id, &editor);
                endpoint
                    .run
                    .queue_public_port(&editor, session, request, expires, reply);
            }
            UiRequest::Observe { entry, reply } => {
                if !reply.is_closed() {
                    let session = Session::for_run(endpoint.id, &editor);
                    let _ = reply.send(run_observation::Published::read(&editor, session, &entry));
                }
            }
        }
    }
}

async fn serve(
    listener: UnixListener,
    id: Uuid,
    uid: u32,
    requests: mpsc::Sender<UiRequest>,
    mut stop: oneshot::Receiver<()>,
) {
    let clients = Arc::new(Semaphore::new(CLIENTS));
    let capture = Arc::new(Semaphore::new(1));
    loop {
        tokio::select! {
            biased;
            _ = &mut stop => break,
            result = listener.accept() => {
                let (stream, _) = match result {
                    Ok(connection) => connection,
                    Err(error) => {
                        tracing::warn!(%error, "Studio session listener stopped");
                        break;
                    }
                };
                if let Ok(permit) = Arc::clone(&clients).try_acquire_owned() {
                    let requests = requests.clone();
                    let capture = capture.clone();
                    tokio::spawn(async move {
                        let _permit = permit;
                        let _ = respond(stream, id, uid, requests, capture).await;
                    });
                }
            }
        }
    }
}

async fn respond(
    mut stream: UnixStream,
    id: Uuid,
    uid: u32,
    requests: mpsc::Sender<UiRequest>,
    capture: Arc<Semaphore>,
) -> io::Result<()> {
    same_user(&stream, uid)?;
    let mut input = BufReader::new(&mut stream);
    let bytes = timeout(REQUEST_TIMEOUT, read_line(&mut input, REQUEST_BYTES))
        .await
        .map_err(io::Error::other)??;
    let request: Request = serde_json::from_slice(&bytes)?;
    if request.protocol != PROTOCOL {
        return Err(io::Error::other("Unsupported Studio session protocol"));
    }
    let limit = match &request.operation {
        Operation::EditProject(request) => edit_budget(&request.group) + IO_TIMEOUT,
        _ => CONNECTION_TIMEOUT,
    };
    timeout(
        limit,
        reply_to_operation(stream, id, requests, capture, request.operation),
    )
    .await
    .map_err(io::Error::other)?
}

fn edit_budget(group: &project_batch::Group) -> Duration {
    if group.needs_replacement_review() {
        REPLACEMENT_TIMEOUT
    } else if group.needs_geometry() {
        GEOMETRY_TIMEOUT
    } else {
        LIVE_TIMEOUT
    }
}

async fn reply_to_operation(
    mut stream: UnixStream,
    id: Uuid,
    requests: mpsc::Sender<UiRequest>,
    capture: Arc<Semaphore>,
    operation: Operation,
) -> io::Result<()> {
    let (result, png, _capture_permit) = match operation {
        Operation::Inspect => {
            let (send, receive) = oneshot::channel();
            requests
                .try_send(UiRequest::Inspect(send))
                .map_err(io::Error::other)?;
            crate::preparation::wake();
            let session = receive.await.map_err(io::Error::other)?;
            (Response::Session(session), Vec::new(), None)
        }
        Operation::CaptureViewport { entry, view } => {
            match timeout(
                VIEWPORT_TIMEOUT,
                capture_result(&mut stream, &requests, capture, entry, view),
            )
            .await
            {
                Ok(Ok((header, png, permit))) => (Response::Viewport(header), png, Some(permit)),
                Ok(Err(error)) => (Response::Error(error), Vec::new(), None),
                Err(_) => (
                    Response::Error("Studio viewport capture timed out.".into()),
                    Vec::new(),
                    None,
                ),
            }
        }
        operation @ (Operation::Edit(_) | Operation::PreviewEdit(_)) => {
            let dry_run = matches!(&operation, Operation::PreviewEdit(_));
            let (Operation::Edit(request) | Operation::PreviewEdit(request)) = operation else {
                unreachable!()
            };
            let outcome = live_reply(&mut stream, &requests, LIVE_TIMEOUT, |expires, reply| {
                UiRequest::Edit {
                    request,
                    dry_run,
                    expires,
                    reply,
                }
            })
            .await?;
            (Response::Edit(outcome), Vec::new(), None)
        }
        Operation::EditProject(request) => {
            let budget = edit_budget(&request.group);
            let result = live_reply(&mut stream, &requests, budget, |expires, reply| {
                UiRequest::EditProject {
                    request,
                    expires,
                    reply,
                }
            })
            .await?;
            let response = match result {
                Ok(report) => Response::ProjectEdits(report),
                Err(error) => Response::Error(error),
            };
            (response, Vec::new(), None)
        }
        Operation::InspectProjectDefinitions(request) => {
            let result = live_reply(&mut stream, &requests, LIVE_TIMEOUT, |expires, reply| {
                UiRequest::InspectProjectDefinitions {
                    request,
                    expires,
                    reply,
                }
            })
            .await?;
            let response = match result {
                Ok(report) => Response::ProjectRevisions(report),
                Err(error) => Response::Error(error),
            };
            (response, Vec::new(), None)
        }
        Operation::SaveProject(request) => {
            let result = live_reply(&mut stream, &requests, LIVE_TIMEOUT, |expires, reply| {
                UiRequest::SaveProject {
                    request,
                    expires,
                    reply,
                }
            })
            .await?;
            let response = match result {
                Ok(report) => Response::ProjectSaved(report),
                Err(error) => Response::Error(error),
            };
            (response, Vec::new(), None)
        }
        Operation::InspectAuthoring { entry, query } => {
            let result = live_reply(&mut stream, &requests, LIVE_TIMEOUT, |expires, reply| {
                UiRequest::InspectAuthoring {
                    entry,
                    query,
                    expires,
                    reply,
                }
            })
            .await?;
            let response = match result {
                Ok(report) => Response::Authoring(report),
                Err(error) => Response::Error(error),
            };
            (response, Vec::new(), None)
        }
        Operation::MeasureGeometry { entry, request } => {
            let result = live_reply(
                &mut stream,
                &requests,
                GEOMETRY_TIMEOUT,
                |expires, reply| UiRequest::MeasureGeometry {
                    entry,
                    request,
                    expires,
                    reply,
                },
            )
            .await?;
            let response = match result {
                Ok(report) => Response::GeometryMeasurement(report),
                Err(error) => Response::Error(error),
            };
            (response, Vec::new(), None)
        }
        Operation::Run(request) => {
            let outcome = live_reply(&mut stream, &requests, LIVE_TIMEOUT, |expires, reply| {
                UiRequest::Run {
                    request,
                    expires,
                    reply,
                }
            })
            .await?;
            let result = match outcome {
                Ok(run) => Response::Run(run),
                Err(error) => Response::Error(error),
            };
            (result, Vec::new(), None)
        }
        Operation::Hold(request) => {
            let outcome = live_reply(&mut stream, &requests, HOLD_TIMEOUT, |expires, reply| {
                UiRequest::Hold {
                    request,
                    expires,
                    reply,
                }
            })
            .await?;
            let result = match outcome {
                Ok(receipt) => Response::Held(receipt),
                Err(error) => Response::Error(error),
            };
            (result, Vec::new(), None)
        }
        Operation::PublicPort(request) => {
            let outcome = live_reply(&mut stream, &requests, LIVE_TIMEOUT, |expires, reply| {
                UiRequest::PublicPort {
                    request,
                    expires,
                    reply,
                }
            })
            .await?;
            let response = match outcome {
                Ok(receipt) => Response::PublicPort(receipt),
                Err(error) => Response::Error(error),
            };
            (response, Vec::new(), None)
        }
        Operation::Observe(request) => {
            let permit = if matches!(request.query, RunQuery::Camera { .. }) {
                match capture.try_acquire_owned() {
                    Ok(permit) => Some(permit),
                    Err(_) => {
                        return reply_error(
                            &mut stream,
                            id,
                            "Studio is already capturing an image",
                        )
                        .await;
                    }
                }
            } else {
                None
            };
            let observed = live_reply(&mut stream, &requests, LIVE_TIMEOUT, |_, reply| {
                UiRequest::Observe {
                    entry: request.entry,
                    reply,
                }
            })
            .await?;
            let (result, permit) = match observed {
                Ok(published) => {
                    tokio::task::spawn_blocking(move || (published.answer(request.query), permit))
                        .await
                        .map_err(io::Error::other)?
                }
                Err(error) => (Err(error), permit),
            };
            match result {
                Ok((report, png)) => (Response::Observation(report), png, permit),
                Err(error) => (Response::Error(error), Vec::new(), permit),
            }
        }
    };
    let mut bytes = serde_json::to_vec(&Reply {
        protocol: PROTOCOL,
        id,
        result,
    })?;
    bytes.push(b'\n');
    if bytes.len() > RESPONSE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Studio session reply exceeds the message limit",
        ));
    }
    stream.write_all(&bytes).await?;
    stream.write_all(&png).await
}

async fn reply_error(stream: &mut UnixStream, id: Uuid, error: &str) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(&Reply {
        protocol: PROTOCOL,
        id,
        result: Response::Error(error.into()),
    })?;
    bytes.push(b'\n');
    stream.write_all(&bytes).await
}

async fn live_reply<T>(
    stream: &mut UnixStream,
    requests: &mpsc::Sender<UiRequest>,
    budget: Duration,
    make_request: impl FnOnce(Instant, oneshot::Sender<T>) -> UiRequest,
) -> io::Result<T> {
    let (reply, mut receive) = oneshot::channel();
    requests
        .try_send(make_request(Instant::now() + budget, reply))
        .map_err(io::Error::other)?;
    crate::preparation::wake();
    let mut extra = [0];
    let result = tokio::select! {
        biased;
        _ = stream.read(&mut extra) => {
            Err(io::Error::new(io::ErrorKind::ConnectionAborted, "Studio client disconnected"))
        }
        outcome = timeout(budget, &mut receive) => outcome
            .map_err(io::Error::other).and_then(|reply| reply.map_err(io::Error::other)),
    };
    if result.is_err() {
        drop(receive);
        crate::preparation::wake();
    }
    result
}

async fn capture_result(
    stream: &mut UnixStream,
    requests: &mpsc::Sender<UiRequest>,
    capture: Arc<Semaphore>,
    entry: PathBuf,
    view: Option<crate::viewport::independent::View>,
) -> Result<(viewport_capture::Header, Vec<u8>, OwnedSemaphorePermit), String> {
    let permit = capture
        .try_acquire_owned()
        .map_err(|_| "Studio is already capturing the viewport")?;
    let (reply, receive) = oneshot::channel();
    requests
        .try_send(UiRequest::Capture(viewport_capture::Capture {
            entry,
            view,
            reply,
        }))
        .map_err(|_| "Studio is busy. Retry capture.")?;
    crate::preparation::wake();
    let mut unexpected = [0_u8; 1];
    let frame = tokio::select! {
        biased;
        _ = stream.read(&mut unexpected) => return Err("Studio viewport client disconnected".into()),
        result = receive => result.map_err(|_| "Studio closed during capture")??,
    };
    tokio::task::spawn_blocking(move || frame.encode().map(|(header, png)| (header, png, permit)))
        .await
        .map_err(|_| "Could not encode the Studio viewport")?
}

async fn read_line(input: &mut (impl AsyncBufRead + Unpin), limit: usize) -> io::Result<Vec<u8>> {
    let mut reader = input.take((limit + 1) as u64);
    let mut bytes = Vec::new();
    reader.read_until(b'\n', &mut bytes).await?;
    if bytes.len() > limit || !bytes.ends_with(b"\n") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid Studio session message",
        ));
    }
    Ok(bytes)
}

fn same_user(stream: &UnixStream, uid: u32) -> io::Result<()> {
    if stream.peer_cred()?.uid() == uid {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Studio session belongs to another user",
        ))
    }
}

fn registry(uid: u32, create: bool) -> io::Result<PathBuf> {
    // A short local name stays within Unix socket address limits even for deeply nested Projects.
    let state = std::path::absolute(crate::state::state_directory())?;
    let hash = Sha256::digest(state.as_os_str().as_encoded_bytes());
    let directory = PathBuf::from(format!("/tmp/phoxal-studio-{uid}-{}", hex(&hash[..8])));
    if create {
        match fs::DirBuilder::new().mode(0o700).create(&directory) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    match directory.symlink_metadata() {
        Ok(meta) if meta.is_dir() && meta.uid() == uid && meta.mode() & 0o777 == 0o700 => {
            Ok(directory)
        }
        Err(error) => Err(error),
        _ => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Studio session directory must be private and owned by this user",
        )),
    }
}

fn socket_path(directory: &Path, id: Uuid) -> PathBuf {
    directory.join(format!("{id}.sock"))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

async fn request(
    path: &Path,
    id: Uuid,
    uid: u32,
    operation: Operation,
) -> io::Result<Option<(Response, BufReader<UnixStream>)>> {
    let mut stream = match UnixStream::connect(path).await {
        Ok(stream) => stream,
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    same_user(&stream, uid)?;
    let mut bytes = serde_json::to_vec(&Request {
        protocol: PROTOCOL,
        operation,
    })?;
    bytes.push(b'\n');
    if bytes.len() > REQUEST_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Studio session request exceeds the message limit",
        ));
    }
    stream.write_all(&bytes).await?;
    let mut input = BufReader::new(stream);
    let reply: Reply = serde_json::from_slice(&read_line(&mut input, RESPONSE_BYTES).await?)?;
    if reply.protocol != PROTOCOL || reply.id != id {
        return Err(io::Error::other("Unexpected Studio session reply"));
    }
    Ok(Some((reply.result, input)))
}

async fn query(path: &Path, id: Uuid, uid: u32) -> io::Result<Option<Advertisement>> {
    match request(path, id, uid, Operation::Inspect).await? {
        None => Ok(None),
        Some((Response::Session(advertisement), _))
            if advertisement.session.iter().all(|session| session.id == id) =>
        {
            Ok(Some(advertisement))
        }
        _ => Err(io::Error::other("Expected Studio session details")),
    }
}

#[derive(Default)]
struct Discovery {
    sessions: Vec<Session>,
    drafts: Vec<Session>,
    reserved_packages: Vec<PathBuf>,
}

impl Discovery {
    fn for_runs(mut self) -> Vec<Session> {
        self.sessions.append(&mut self.drafts);
        self.sessions.sort_by(|left, right| {
            (&left.project, &left.entry, left.id).cmp(&(&right.project, &right.entry, right.id))
        });
        self.sessions
    }

    fn require_closed(&self, package: &Path) -> Result<(), String> {
        if self
            .sessions
            .iter()
            .flat_map(|session| [&session.package, &session.project])
            .chain(&self.reserved_packages)
            .any(|open| open.starts_with(package) || package.starts_with(open))
        {
            return Err("Studio owns this package or an overlapping source. Open the intended root in Studio or close its owning session to use the saved source.".into());
        }
        Ok(())
    }
}

pub(crate) fn require_closed(package: &Path) -> Result<(), String> {
    discover(None)?.require_closed(package)
}

pub(crate) fn acquire_saved_write(owner: &Path) -> Result<WriteLease, String> {
    let lease = WriteLease::acquire(owner)?;
    require_closed(lease.owner())?;
    Ok(lease)
}

pub(crate) fn acquire_saved_entry_write(entry: &Path) -> Result<WriteLease, String> {
    let session = DocumentSession::open(entry)?;
    acquire_saved_write(session.journal_owner())
}

fn discover(id: Option<Uuid>) -> Result<Discovery, String> {
    let uid = geteuid().as_raw();
    let directory = match registry(uid, false) {
        Ok(path) => path,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Discovery::default()),
        Err(error) => return Err(format!("Could not discover Studio sessions. {error}")),
    };
    let entries = fs::read_dir(directory).map_err(|error| error.to_string())?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    runtime.block_on(async {
        let mut requests = JoinSet::new();
        for entry in entries {
            let entry = entry.map_err(|error| error.to_string())?;
            let path = entry.path();
            let Some(candidate) = path
                .file_stem()
                .and_then(|stem| Uuid::parse_str(stem.to_str()?).ok())
            else {
                continue;
            };
            if id.is_some_and(|id| candidate != id)
                || path.extension().and_then(|extension| extension.to_str()) != Some("sock")
            {
                continue;
            }
            match path.symlink_metadata() {
                Ok(meta) if meta.file_type().is_socket() && meta.uid() == uid => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Ok(_) => continue,
                Err(error) => return Err(error.to_string()),
            }
            requests.spawn(async move {
                match timeout(IO_TIMEOUT, query(&path, candidate, uid)).await {
                    Ok(result) => result.map_err(|error| {
                        format!("Studio session {candidate} could not reply. {error}")
                    }),
                    Err(_) => Err(format!("Studio session {candidate} did not reply in time")),
                }
            });
        }
        let mut result = Discovery::default();
        while let Some(reply) = requests.join_next().await {
            if let Some(advertisement) = reply.map_err(|error| error.to_string())?? {
                if let Some(session) = advertisement.session {
                    if session.untitled {
                        result.reserved_packages.push(session.package.clone());
                        result.drafts.push(session);
                    } else {
                        result.sessions.push(session);
                    }
                }
                result
                    .reserved_packages
                    .extend(advertisement.reserved_packages);
            }
        }
        result.sessions.sort_by(|left, right| {
            (&left.project, &left.entry, left.id).cmp(&(&right.project, &right.entry, right.id))
        });
        Ok(result)
    })
}

fn select(sessions: &[Session], path: &Path, explicit: bool) -> Result<Option<Session>, String> {
    let mut sessions = sessions.iter().collect::<Vec<_>>();
    if explicit {
        sessions.retain(|session| {
            path == session.entry
                || path == session.project
                || path == session.package
                || path == session.project.join(phoxal_tooling::project::MANIFEST)
        });
    } else {
        let depth = |session: &Session| {
            [&session.project, &session.package]
                .into_iter()
                .filter(|folder| path.starts_with(folder))
                .map(|folder| folder.components().count())
                .max()
        };
        if let Some(best) = sessions.iter().filter_map(|session| depth(session)).max() {
            sessions.retain(|session| depth(session) == Some(best));
        } else {
            sessions.clear();
        }
    }
    match sessions.len() {
        0 => Ok(None),
        1 => Ok(Some(sessions[0].clone())),
        _ => Err(format!(
            "Multiple Studio sessions match {}. Use studio list and pass --session.",
            path.display()
        )),
    }
}

fn print_json(value: &impl Serialize) -> Result<(), String> {
    let mut output = io::stdout().lock();
    serde_json::to_writer(&mut output, value).map_err(|error| error.to_string())?;
    writeln!(output).map_err(|error| error.to_string())
}

pub(super) fn list() -> Result<(), String> {
    print_json(&discover(None)?.for_runs())
}

pub(super) fn edit_schema(grouped: bool) -> Result<(), String> {
    print_json(&document_edit::schema(grouped))
}

fn project_session(project: &Project) -> Result<Option<Session>, String> {
    let directory = project
        .manifest
        .parent()
        .ok_or("The Project has no directory.")?;
    let open = discover(None)?;
    let mut matching = open
        .sessions
        .iter()
        .filter(|session| session.project == directory);
    let Some(session) = matching.next() else {
        open.require_closed(directory)?;
        return Ok(None);
    };
    if matching.next().is_some()
        || open
            .reserved_packages
            .iter()
            .any(|owner| owner.starts_with(directory) || directory.starts_with(owner))
    {
        return Err("Several Studio sessions hold this Project. Close competing sessions before using the CLI.".into());
    }
    Ok(Some(session.clone()))
}

fn project_exchange(session: Session, operation: Operation) -> Result<Response, String> {
    exchange(session, operation, None)
}

fn exchange(
    session: Session,
    operation: Operation,
    cancel: Option<&AtomicBool>,
) -> Result<Response, String> {
    let public_port = matches!(&operation, Operation::PublicPort(_) | Operation::Hold(_));
    let uid = geteuid().as_raw();
    let directory = registry(uid, false).map_err(|error| error.to_string())?;
    let path = socket_path(&directory, session.id);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    let budget = match &operation {
        Operation::Hold(_) => HOLD_TIMEOUT + IO_TIMEOUT,
        Operation::MeasureGeometry { .. } => GEOMETRY_TIMEOUT + IO_TIMEOUT,
        Operation::EditProject(request) => edit_budget(&request.group) + IO_TIMEOUT,
        _ => CAPTURE_TIMEOUT,
    };
    let result = runtime.block_on(async {
        let response = timeout(budget, request(&path, session.id, uid, operation));
        let Some(cancel) = cancel else {
            return Ok(response.await);
        };
        tokio::select! {
            response = response => Ok(response),
            () = wait_for_cancel(cancel) => Err("geometry measurement cancelled."),
        }
    })?;
    match result {
        Ok(Ok(Some((Response::Error(error), _)))) => Err(error),
        Ok(Ok(Some((response, _)))) => Ok(response),
        _ if public_port => Err("Studio did not confirm the Controller request. Inspect the Run before retrying.".into()),
        _ => Err("Studio did not confirm the Project operation. Inspect the current revisions before retrying.".into()),
    }
}

async fn wait_for_cancel(cancel: &AtomicBool) {
    while !cancel.load(Ordering::Acquire) {
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

pub(super) fn project_revisions(
    project: &Project,
    definitions: Vec<PathBuf>,
) -> Result<(), String> {
    let query = project_batch::Inspect {
        target: project_batch::Target::new(project),
        definitions,
    };
    let Some(session) = project_session(project)? else {
        return print_json(&query.saved()?);
    };
    match project_exchange(session, Operation::InspectProjectDefinitions(query))? {
        Response::ProjectRevisions(report) => print_json(&report),
        _ => Err("Unexpected Studio reply while inspecting the Project.".into()),
    }
}

pub(super) fn save_project(project: &Project, expected: String) -> Result<(), String> {
    if expected.len() != 64 || !expected.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("Use the save_revision returned by project revisions or project apply.".into());
    }
    let session = project_session(project)?.ok_or_else(|| {
        format!(
            "Open {} in Studio before saving applied Project edits. Saved CLI edits persist when applied.",
            project.manifest.display()
        )
    })?;
    let request = project_save::Request {
        target: project_batch::Target::new(project),
        expected,
    };
    match project_exchange(session, Operation::SaveProject(request))? {
        Response::ProjectSaved(report) => print_json(&report),
        _ => Err("Unexpected Studio reply while saving the Project.".into()),
    }
}

pub(super) fn apply_project(project: &Project, input: &Path, dry_run: bool) -> Result<(), String> {
    let request = project_batch::Request {
        target: project_batch::Target::new(project),
        dry_run,
        group: project_batch::Group::load(input)?,
    };
    let exact = request.group.needs_geometry();
    let task = if request.group.needs_replacement_review() {
        "Reviewing Component replacement"
    } else {
        "Validating Project edits"
    };
    let Some(session) = project_session(project)? else {
        use std::sync::atomic::{AtomicBool, Ordering};
        let cancelled = Arc::new(AtomicBool::new(false));
        if exact {
            let signal = Arc::clone(&cancelled);
            ctrlc::set_handler(move || signal.store(true, Ordering::Release))
                .map_err(|error| error.to_string())?;
            let _ = writeln!(io::stderr(), "{task}");
        }
        let report = project_batch::apply_saved(request, require_closed, &cancelled)?;
        return print_json(&report);
    };
    if exact {
        let _ = writeln!(io::stderr(), "{task} in Studio");
    }
    match project_exchange(session, Operation::EditProject(request))? {
        Response::ProjectEdits(report) => print_json(&report),
        _ => Err("Unexpected Studio reply while editing the Project.".into()),
    }
}

fn target_path(project: Option<&Path>) -> Result<PathBuf, String> {
    let path = match project {
        Some(path) => path.to_path_buf(),
        None => std::env::current_dir().map_err(|error| error.to_string())?,
    };
    path.canonicalize()
        .map_err(|error| format!("{}: {error}", path.display()))
}

fn no_live(path: &Path) -> String {
    format!(
        "No open Studio session for {}. Use studio list to see open Projects.",
        path.display()
    )
}

fn resolve(project: Option<&Path>, session: Option<&str>) -> Result<Session, String> {
    resolve_session(project, session, |discovery| discovery.sessions)
}

fn resolve_run(project: Option<&Path>, session: Option<&str>) -> Result<Session, String> {
    resolve_session(project, session, Discovery::for_runs)
}

fn resolve_session(
    project: Option<&Path>,
    session: Option<&str>,
    candidates: impl FnOnce(Discovery) -> Vec<Session>,
) -> Result<Session, String> {
    if let Some(session) = session {
        let id = Uuid::parse_str(session).map_err(|_| "Use a session ID from studio list")?;
        candidates(discover(Some(id))?)
            .pop()
            .ok_or_else(|| "Studio session is closed or has no matching document open.".into())
    } else {
        let path = target_path(project)?;
        select(&candidates(discover(None)?), &path, project.is_some())?
            .ok_or_else(|| no_live(&path))
    }
}

enum Target {
    Live(Session),
    Saved(PathBuf),
}

fn document_target(project: Option<&Path>, id: Option<&str>) -> Result<Target, String> {
    if id.is_some() {
        return resolve(project, id).map(Target::Live);
    }
    let path = target_path(project)?;
    let open = discover(None)?;
    if let Some(session) = select(&open.sessions, &path, project.is_some())? {
        return Ok(Target::Live(session));
    }
    let nearest = if project.is_none() {
        path.ancestors()
            .find(|directory| {
                directory.join(phoxal_tooling::project::MANIFEST).is_file()
                    || crate::source::Kind::ALL
                        .iter()
                        .any(|kind| directory.join(kind.entry()).is_file())
            })
            .unwrap_or(&path)
    } else {
        &path
    };
    let entry =
        crate::resolution::entry(nearest).map_err(|error| format!("{} {error}", no_live(&path)))?;
    open.require_closed(entry.parent().ok_or("The saved root has no package")?)?;
    Ok(Target::Saved(entry))
}

pub(super) fn inspect(project: Option<&Path>, session: Option<&str>) -> Result<(), String> {
    match document_target(project, session)? {
        Target::Live(session) => print_json(&session),
        Target::Saved(entry) => print_json(&document_edit::inspect_saved(&entry)?),
    }
}

pub(super) fn inspect_behavior_settings(system: &Path, occurrence: String) -> Result<(), String> {
    inspect_authoring(system, AuthoringQuery::BehaviorSettings { occurrence })
}

pub(super) fn inspect_solid(source: &Path, address: String) -> Result<(), String> {
    inspect_authoring(source, AuthoringQuery::InspectedSolid { address })
}

fn authoring_target(entry: &Path) -> Result<Target, String> {
    if let Some(directory) = phoxal_tooling::project::directory(entry)
        && let project = Project::open(directory)?
        && project
            .definitions
            .iter()
            .any(|definition| definition == entry)
    {
        Ok(project_session(&project)?.map_or_else(|| Target::Saved(entry.into()), Target::Live))
    } else {
        document_target(Some(entry), None)
    }
}

pub(super) fn measure_geometry(
    source: &Path,
    request: measurement::Request,
    cancel: &AtomicBool,
) -> Result<measurement::Report, String> {
    let entry = crate::resolution::entry(source)?;
    match authoring_target(&entry)? {
        Target::Live(session) => {
            match exchange(
                session,
                Operation::MeasureGeometry { entry, request },
                Some(cancel),
            )? {
                Response::GeometryMeasurement(report) => Ok(report),
                _ => Err("Unexpected Studio reply while measuring surfaces.".into()),
            }
        }
        Target::Saved(entry) => request.evaluate(&crate::resolution::resolve(entry)?, cancel),
    }
}

fn inspect_authoring(source: &Path, query: AuthoringQuery) -> Result<(), String> {
    let entry = crate::resolution::entry(source)?;
    let report = match authoring_target(&entry)? {
        Target::Live(session) => {
            match project_exchange(session, Operation::InspectAuthoring { entry, query })? {
                Response::Authoring(report) => report,
                _ => return Err("Unexpected Studio reply while inspecting authored source.".into()),
            }
        }
        Target::Saved(entry) => query.inspect(&crate::resolution::resolve(entry)?, None, None)?,
    };
    match report {
        AuthoringReport::BehaviorSettings(inventory) => print_json(&inventory),
        AuthoringReport::InspectedSolid(report) => print_json(&report),
    }
}

pub(super) fn run(
    control: Option<(RunAction, String)>,
    project: Option<&Path>,
    id: Option<&str>,
) -> Result<(), String> {
    let session = resolve_run(project, id)?;
    let uid = geteuid().as_raw();
    let directory = registry(uid, false).map_err(|error| error.to_string())?;
    let path = socket_path(&directory, session.id);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    let operation = Operation::Run(run_control::Request {
        entry: session.entry.clone(),
        control: control.map(|(action, expected_state)| run_control::Control {
            action,
            expected_state,
        }),
    });
    let response = runtime.block_on(async {
        timeout(CAPTURE_TIMEOUT, request(&path, session.id, uid, operation)).await
    });
    match response {
        Ok(Ok(Some((Response::Run(outcome), _)))) => print_json(&outcome),
        Ok(Ok(Some((Response::Error(error), _)))) => Err(error),
        Ok(Ok(None)) => Err("Studio closed before the Run request.".into()),
        _ => Err("Studio did not confirm the request. Inspect the Run before retrying.".into()),
    }
}

pub(super) fn hold(
    devices: Vec<crate::run::input::Device>,
    duration_ms: u64,
    expected_state: String,
    project: Option<&Path>,
    id: Option<&str>,
) -> Result<(), String> {
    let session = resolve_run(project, id)?;
    let request = run_control::Hold {
        entry: session.entry.clone(),
        expected_state,
        duration_ms,
        devices,
    };
    match project_exchange(session, Operation::Hold(request))? {
        Response::Held(receipt) => print_json(&receipt),
        _ => Err("Expected a manual input receipt from Studio.".into()),
    }
}

pub(super) fn public_port(
    call: crate::powered::live::Call,
    expected_state: String,
    project: Option<&Path>,
    id: Option<&str>,
) -> Result<(), String> {
    let session = resolve_run(project, id)?;
    let request = run_control::PublicPort {
        entry: session.entry.clone(),
        expected_state,
        call,
    };
    match project_exchange(session, Operation::PublicPort(request))? {
        Response::PublicPort(receipt) => print_json(&receipt),
        _ => Err("Expected a live Controller receipt from Studio.".into()),
    }
}

pub(super) fn observe(
    query: RunQuery,
    output: Option<&Path>,
    project: Option<&Path>,
    id: Option<&str>,
) -> Result<(), String> {
    if let Some(output) = output {
        crate::viewport::png::require_new(output)?;
    }
    let session = resolve_run(project, id)?;
    let uid = geteuid().as_raw();
    let directory = registry(uid, false).map_err(|error| error.to_string())?;
    let path = socket_path(&directory, session.id);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    let operation = Operation::Observe(run_observation::Request {
        entry: session.entry.clone(),
        query,
    });
    let data = runtime
        .block_on(async {
            timeout(CAPTURE_TIMEOUT, async {
                let (response, mut input) = request(&path, session.id, uid, operation)
                    .await
                    .map_err(|error| error.to_string())?
                    .ok_or("Studio closed before publishing the observation.")?;
                let mut report = match response {
                    Response::Observation(report) => report,
                    Response::Error(error) => return Err(error),
                    _ => return Err("Expected a Studio Run observation.".into()),
                };
                if let Some(output) = output {
                    let png = read_png(&mut input, report.png_bytes).await?;
                    crate::viewport::png::publish(output, &png)?;
                    report.data["path"] = serde_json::json!(output);
                } else if report.png_bytes != 0 {
                    return Err("Unexpected image in the Studio observation.".into());
                }
                Ok(report.data)
            })
            .await
        })
        .map_err(|_| "Studio did not return the observation in time.")??;
    print_json(&data)
}

pub(super) fn edit(
    input: &Path,
    expected_revision: String,
    project: Option<&Path>,
    id: Option<&str>,
    dry_run: bool,
) -> Result<(), String> {
    document_edit::require_revision(&expected_revision)?;
    let bytes = crate::file_io::read(input, document_edit::MAX_INPUT_BYTES)
        .map_err(|error| format!("{}: {error}", input.display()))?;
    let batch: document_edit::Batch =
        serde_json::from_slice(&bytes).map_err(|error| format!("{}: {error}", input.display()))?;
    batch.require_size()?;
    let session = match document_target(project, id)? {
        Target::Live(session) => session,
        Target::Saved(entry) => {
            let request = document_edit::Request {
                entry,
                expected_revision,
                batch,
            };
            let result = document_edit::apply_saved(request, dry_run, |package| {
                discover(None)?.require_closed(package)
            })?;
            return print_json(&result);
        }
    };
    if id.is_some()
        && discover(None)?
            .sessions
            .iter()
            .filter(|other| other.entry == session.entry)
            .count()
            > 1
    {
        return Err("This root is open in multiple Studio sessions. Close the duplicate session before editing.".into());
    }
    let uid = geteuid().as_raw();
    let directory = registry(uid, false).map_err(|error| error.to_string())?;
    let path = socket_path(&directory, session.id);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    let request = document_edit::Request {
        entry: session.entry,
        expected_revision,
        batch,
    };
    let operation = if dry_run {
        Operation::PreviewEdit(request)
    } else {
        Operation::Edit(request)
    };
    let response = runtime.block_on(async {
        timeout(
            CAPTURE_TIMEOUT,
            self::request(&path, session.id, uid, operation),
        )
        .await
    });
    match response {
        Ok(Ok(Some((Response::Edit(Ok(applied)), _)))) => print_json(&applied),
        Ok(Ok(Some((Response::Edit(Err(rejected)), _)))) => Err(rejected.to_string()),
        Ok(Ok(None)) => Err("Studio closed before the edit request".into()),
        _ => Err(
            "Studio did not confirm the edit. Inspect the current revision before retrying.".into(),
        ),
    }
}

pub(super) fn capture_viewport(
    output: &Path,
    project: Option<&Path>,
    id: Option<&str>,
    view: Option<crate::viewport::independent::View>,
) -> Result<(), String> {
    crate::viewport::png::require_new(output)?;
    let session = resolve_run(project, id)?;
    let uid = geteuid().as_raw();
    let directory = registry(uid, false).map_err(|error| error.to_string())?;
    let path = socket_path(&directory, session.id);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    let (header, png) = runtime.block_on(timeout_capture(&path, &session, uid, view))?;
    crate::viewport::png::publish(output, &png)?;
    let mut response = serde_json::json!({
        "path": output,
        "session": session.id,
        "entry": header.entry,
        "document_revision": header.document_revision,
        "width": header.width,
        "height": header.height,
        "view": header.view,
    });
    if let Some(fit) = header.attachment_fit {
        response["attachment_fit"] =
            serde_json::to_value(fit).map_err(|error| error.to_string())?;
    }
    print_json(&response)
}

async fn timeout_capture(
    path: &Path,
    session: &Session,
    uid: u32,
    view: Option<crate::viewport::independent::View>,
) -> Result<(viewport_capture::Header, Vec<u8>), String> {
    timeout(VIEWPORT_TIMEOUT, async {
        let (response, mut input) = request(
            path,
            session.id,
            uid,
            Operation::CaptureViewport {
                entry: session.entry.clone(),
                view: view.clone(),
            },
        )
        .await
        .map_err(|error| error.to_string())?
        .ok_or("Studio closed before viewport capture")?;
        let header = match response {
            Response::Viewport(header) => header,
            Response::Error(error) => return Err(error),
            _ => return Err("Expected a Studio viewport PNG".into()),
        };
        if header.entry != session.entry || header.view != view {
            return Err("Unexpected Studio viewport response".into());
        }
        let png = read_png(&mut input, header.bytes).await?;
        Ok((header, png))
    })
    .await
    .map_err(|_| "Studio did not return a viewport capture in time")?
}

async fn read_png(input: &mut BufReader<UnixStream>, bytes: usize) -> Result<Vec<u8>, String> {
    if !(24..=crate::viewport::png::MAX_PNG_BYTES).contains(&bytes) {
        return Err("Studio returned an invalid PNG size.".into());
    }
    let mut png = vec![0; bytes];
    input
        .read_exact(&mut png)
        .await
        .map_err(|error| error.to_string())?;
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("Studio returned an invalid PNG.".into());
    }
    Ok(png)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{documents::DocumentSession, source::Edit};

    const SOURCE: &str = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="On disk">
        <solid id="body" geometry="box" size="0.1 0.1 0.1"/>
        <primary body="body"/>
    </component>"#;

    fn open_checkout(dir: &Path) -> Editor {
        fs::create_dir(dir).unwrap();
        let file = dir.join("system.xml");
        fs::write(&file, SOURCE).unwrap();
        Editor::testing(DocumentSession::open(&file).unwrap())
    }

    #[test]
    fn routes_distinct_checkouts_with_the_same_uid_by_path() {
        let root = tempfile::tempdir().unwrap();
        let first = open_checkout(&root.path().join("first"));
        let second = open_checkout(&root.path().join("second"));
        let sessions = || {
            [&first, &second]
                .into_iter()
                .map(|editor| Session::from_editor(Uuid::new_v4(), editor).unwrap())
                .collect::<Vec<_>>()
        };
        let first_path = &first.session.as_ref().unwrap().package;
        let second_path = &second.session.as_ref().unwrap().package;
        let explicit = select(&sessions(), first_path, true).unwrap().unwrap();
        let implicit = select(&sessions(), &second_path.join("assets"), false)
            .unwrap()
            .unwrap();
        assert_eq!(explicit.project, *first_path);
        assert_eq!(implicit.project, *second_path);
        assert_eq!(explicit.definition_uid, implicit.definition_uid);
        assert!(select(&sessions(), root.path(), false).unwrap().is_none());

        let duplicate =
            [Uuid::new_v4(), Uuid::new_v4()].map(|id| Session::from_editor(id, &first).unwrap());
        assert!(
            select(&duplicate, first_path, true)
                .unwrap_err()
                .contains("Multiple Studio sessions")
        );
    }

    #[test]
    fn in_context_component_design_preserves_live_parent_and_refuses_publication() {
        let directory = tempfile::tempdir().unwrap();
        let manifest = directory.path().join("project.xml");
        let entry = directory.path().join("system.xml");
        let source =
            r#"<system schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="On disk"/>"#;
        fs::write(
            &manifest,
            r#"<project schema="1" uid="uid://lsbwihbo4zfwxfmwrbdv7d2a3a" name="Test" entry="system.xml"><definition path="system.xml"/></project>"#,
        )
        .unwrap();
        fs::write(&entry, source).unwrap();
        let project = Project::open(&manifest).unwrap();
        let entry = project.require_system().unwrap().to_path_buf();
        let mut documents = DocumentSession::open(&entry).unwrap();
        documents
            .apply(&entry, &[Edit::RenameRoot("Before design".into())])
            .unwrap();
        let mut editor = Editor::testing(documents);
        let id = Uuid::new_v4();
        let before = Session::from_editor(id, &editor).unwrap();
        let save = project_save::State::capture(&editor, id, &project).unwrap();

        crate::assembly_ui::design::begin(&mut editor, "New part").unwrap();
        editor
            .apply(&[Edit::RenameRoot("Local part edit".into())])
            .unwrap();
        assert_eq!(editor.document().unwrap().header().name, "Local part edit");
        let during = Session::from_editor(id, &editor).unwrap();
        assert_eq!(during.name, before.name);
        assert_eq!(during.document_revision, before.document_revision);
        assert!(during.dirty);
        assert!(
            authoring_root(&editor, id, &entry)
                .unwrap()
                .root()
                .definition()
                .children()
                .is_empty()
        );
        assert!(project_save::State::capture(&editor, id, &project).is_none());

        let save = project_save::Request {
            target: project_batch::Target::new(&project),
            expected: serde_json::to_value(save).unwrap()["save_revision"]
                .as_str()
                .unwrap()
                .to_owned(),
        };
        let edit: document_edit::Request = serde_json::from_value(serde_json::json!({
            "entry": entry,
            "expected_revision": before.document_revision,
            "batch": {"edits": [{"op": "rename_definition", "name": "CLI edit"}]},
        }))
        .unwrap();
        assert!(
            document_edit::apply(&mut editor, Some(during), edit, false, || true)
                .unwrap_err()
                .to_string()
                .contains(crate::app::DESIGN_DRAFT_FINISH)
        );
        assert!(
            save.execute(&mut editor, id, || true)
                .err()
                .unwrap()
                .contains(crate::app::DESIGN_DRAFT_FINISH)
        );
        assert!(!editor.can_save_work());
        assert!(editor.save_work().is_err());
        assert!(editor.select_design_target(&entry).is_err());
        assert!(!editor.back());
        editor.request(crate::app::Intent::Quit);
        assert!(!editor.quit);
        assert_eq!(
            editor.error.as_deref(),
            Some(crate::app::DESIGN_DRAFT_FINISH)
        );
        assert_eq!(fs::read_to_string(&entry).unwrap(), source);

        editor.error = None;
        crate::assembly_ui::design::cancel(&mut editor);
        assert_eq!(editor.document().unwrap().header().name, "Before design");
        let parent = editor.session.as_mut().unwrap();
        parent.undo().unwrap();
        assert_eq!(parent.root().header().name, "On disk");
        assert!(project_save::State::capture(&editor, id, &project).is_some());
    }

    #[test]
    fn serves_concurrent_inspections_with_the_unsaved_document_and_retires_its_socket() {
        let directory = tempfile::tempdir_in("/tmp").unwrap();
        let mut editor = open_checkout(&directory.path().join("project"));
        let document = editor.session.as_mut().unwrap();
        let entry = document.entry.clone();
        document
            .apply(&entry, &[Edit::RenameRoot("Open draft".into())])
            .unwrap();
        let uid = geteuid().as_raw();
        let endpoint = Endpoint::start(directory.path(), uid).unwrap();
        let id = endpoint.id;
        let path = socket_path(directory.path(), id);
        let mut app = App::new();
        app.insert_resource(endpoint)
            .insert_resource(editor)
            .init_resource::<viewport_capture::State>()
            .add_systems(Last, answer);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let serve = async {
            for _ in 0..100 {
                app.update();
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let (first, second, ()) = runtime.block_on(async {
            tokio::join!(
                timeout(IO_TIMEOUT, query(&path, id, uid)),
                timeout(IO_TIMEOUT, query(&path, id, uid)),
                serve
            )
        });
        let first = first.unwrap().unwrap().unwrap().session.unwrap();
        let second = second.unwrap().unwrap().unwrap().session.unwrap();
        assert_eq!(first.document_revision, second.document_revision);
        assert_eq!(first.name, "Open draft");
        assert!(first.dirty);
        assert_eq!(fs::read_to_string(entry).unwrap(), SOURCE);
        drop(app);
        assert!(!path.exists());
    }

    #[test]
    fn a_disconnected_client_cancels_its_queued_edit() {
        let directory = tempfile::tempdir_in("/tmp").unwrap();
        let uid = geteuid().as_raw();
        let mut endpoint = Endpoint::start(directory.path(), uid).unwrap();
        let path = socket_path(directory.path(), endpoint.id);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let mut client = UnixStream::connect(path).await.unwrap();
            let request = serde_json::json!({
                "protocol": PROTOCOL,
                "operation": {
                    "edit": {
                        "entry": directory.path().join("system.xml"),
                        "expected_revision": "0".repeat(64),
                        "batch": {"edits": [{"op": "rename_definition", "name": "Cancelled"}]}
                    }
                }
            });
            client
                .write_all(format!("{request}\n").as_bytes())
                .await
                .unwrap();
            let pending = timeout(IO_TIMEOUT, endpoint.requests.recv())
                .await
                .unwrap()
                .unwrap();
            let UiRequest::Edit { mut reply, .. } = pending else {
                panic!("Expected an enqueued edit");
            };
            assert!(!reply.is_closed());
            drop(client);
            timeout(IO_TIMEOUT, reply.closed()).await.unwrap();
        });
    }

    #[test]
    fn a_disconnected_viewport_client_releases_its_pending_capture() {
        let directory = tempfile::tempdir_in("/tmp").unwrap();
        let uid = geteuid().as_raw();
        let mut endpoint = Endpoint::start(directory.path(), uid).unwrap();
        let path = socket_path(directory.path(), endpoint.id);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let mut client = UnixStream::connect(path).await.unwrap();
            let request = Request {
                protocol: PROTOCOL,
                operation: Operation::CaptureViewport {
                    entry: directory.path().join("system.xml"),
                    view: Some(crate::viewport::independent::View {
                        preset: crate::viewport::independent::Preset::Isometric,
                        target: None,
                        isolate: false,
                        overlay: Some(crate::viewport::independent::Overlay::AttachmentFit),
                    }),
                },
            };
            let mut bytes = serde_json::to_vec(&request).unwrap();
            bytes.push(b'\n');
            client.write_all(&bytes).await.unwrap();
            let pending = timeout(IO_TIMEOUT, endpoint.requests.recv())
                .await
                .unwrap()
                .unwrap();
            let UiRequest::Capture(mut capture) = pending else {
                panic!("Expected an enqueued viewport capture");
            };
            assert!(!capture.reply.is_closed());
            drop(client);
            timeout(IO_TIMEOUT, capture.reply.closed()).await.unwrap();
        });
    }
}
