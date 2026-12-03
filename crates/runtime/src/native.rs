//! Supervise one native application and its bounded control stream.

mod bulk_camera;
pub mod camera;
mod interrupt;
pub mod linux_vm;
mod scenario;
pub use interrupt::RunInterrupt;

use std::{
    collections::BTreeMap,
    fmt,
    io::{self, Read, Write},
    os::{
        fd::{AsFd, BorrowedFd, OwnedFd},
        unix::{net::UnixStream, process::CommandExt as _},
    },
    process::{Child, Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};

use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use phoxal::{
    native::{MAX_FRAME_BYTES, camera::Token, read_frame, write_frame},
    physical::CameraFrame,
};

#[derive(Debug)]
pub enum Error {
    InvalidRequest,
    Timeout,
    Transport(io::Error),
    Retired,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRequest => f.write_str("Native Host request or timeout is out of bounds"),
            Self::Timeout => f.write_str("Native Host missed its reply deadline and was retired"),
            Self::Transport(error) => write!(f, "Native Host transport failed: {error}"),
            Self::Retired => f.write_str("Native Host is retired. Start a fresh application."),
        }
    }
}

impl std::error::Error for Error {}

/// A Host subprocess owns its program state. Studio decides whether a reply is
/// admitted, and retires the process if the transport stops being trustworthy.
/// The process group is a lifecycle boundary. Operating system resource access
/// policy is supplied by the caller that configures the command.
pub struct Host {
    child: Option<Child>,
    stream: Option<UnixStream>,
    interrupt: Arc<interrupt::HostSockets>,
    scratch: Option<tempfile::TempDir>,
    bulk_cameras: Option<bulk_camera::Cameras>,
    camera: Option<camera::Subscription>,
    driver_cameras: BTreeMap<phoxal::native::CameraKey, DriverCamera>,
}

struct DriverCamera {
    publisher: camera::Publisher,
    captured_at_ns: Option<u64>,
}

impl DriverCamera {
    fn stage(
        &mut self,
        time: u64,
        frame: &phoxal::physical::CameraFrame,
    ) -> io::Result<camera::Lease> {
        use phoxal::physical::CameraPixels;
        if !self.publisher.layout().matches(frame) {
            return Err(io::Error::other(
                "camera frame differs from the captured layout",
            ));
        }
        if self.captured_at_ns != Some(time) {
            let published = match &frame.pixels {
                CameraPixels::Rgb(rgb) => self.publisher.publish(time, rgb.as_flattened())?,
                CameraPixels::Depth(depth) => {
                    let bytes: Vec<_> = depth.iter().copied().flat_map(u16::to_le_bytes).collect();
                    self.publisher.publish(time, &bytes)?
                }
            };
            if published.is_none() {
                return Err(io::Error::other(
                    "no reusable slot for the admitted camera sample",
                ));
            }
            self.captured_at_ns = Some(time);
        }
        self.publisher
            .acquire()?
            .ok_or_else(|| io::Error::other("no committed camera sample"))
    }
}

impl Host {
    /// Start an application with dedicated stdin/stdout and a new process group.
    /// Callers can configure stderr before passing the command.
    pub fn start(mut command: Command) -> Result<Self, Error> {
        let (stream, peer) = UnixStream::pair().map_err(Error::Transport)?;
        let interrupt = Arc::new(interrupt::HostSockets::new(&stream).map_err(Error::Transport)?);
        let peer_in = peer.try_clone().map_err(Error::Transport)?;
        let child = command
            .process_group(0)
            .stdin(Stdio::from(OwnedFd::from(peer_in)))
            .stdout(Stdio::from(OwnedFd::from(peer)))
            .spawn()
            .map_err(Error::Transport)?;
        Ok(Self {
            child: Some(child),
            stream: Some(stream),
            interrupt,
            scratch: None,
            bulk_cameras: None,
            camera: None,
            driver_cameras: BTreeMap::new(),
        })
    }

    /// Start a Driver application with the captured per-slot camera allocation.
    pub fn start_drivers(
        mut command: Command,
        layouts: &[(phoxal::native::CameraKey, phoxal::native::camera::Layout)],
        timeout: Duration,
    ) -> Result<Self, Error> {
        use phoxal::native::{CAMERA_KEYS_ENV, MAX_CAMERAS};
        let deadline = Instant::now()
            .checked_add(timeout)
            .filter(|_| !timeout.is_zero())
            .ok_or(Error::InvalidRequest)?;
        if layouts.len() > MAX_CAMERAS
            || layouts
                .iter()
                .map(|(_, layout)| {
                    let [width, height] = layout.dimensions();
                    usize::from(width) * usize::from(height)
                })
                .sum::<usize>()
                > phoxal::physical::MAX_NATIVE_CAMERA_PIXELS
        {
            return Err(Error::InvalidRequest);
        }
        command.env_remove(CAMERA_KEYS_ENV);
        let mut cameras = BTreeMap::new();
        for &(key, layout) in layouts {
            if key.resource as usize >= phoxal::driver::MAX_RESOURCES
                || key.slot as usize >= phoxal::driver::MAX_DRIVERS
                || cameras.contains_key(&key)
            {
                return Err(Error::InvalidRequest);
            }
            cameras.insert(
                key,
                DriverCamera {
                    publisher: camera::Publisher::new(layout).map_err(Error::Transport)?,
                    captured_at_ns: None,
                },
            );
        }
        if !cameras.is_empty() {
            command.env(
                CAMERA_KEYS_ENV,
                cameras
                    .keys()
                    .map(|key| format!("{}:{}", key.slot, key.resource))
                    .collect::<Vec<_>>()
                    .join(","),
            );
        }
        let mut host = Self::start(command)?;
        for camera in cameras.values() {
            host.attach_camera(&camera.publisher, deadline)?;
        }
        host.driver_cameras = cameras;
        Ok(host)
    }

    /// Start a Host with one admitted camera buffer on its private stream.
    pub fn start_with_camera(
        command: Command,
        camera: &camera::Publisher,
        timeout: Duration,
    ) -> Result<Self, Error> {
        let deadline = Instant::now()
            .checked_add(timeout)
            .filter(|_| !timeout.is_zero())
            .ok_or(Error::InvalidRequest)?;
        let mut host = Self::start(command)?;
        host.attach_camera(camera, deadline)?;
        host.camera = Some(camera.subscribe());
        Ok(host)
    }

    fn attach_camera(
        &mut self,
        camera: &camera::Publisher,
        deadline: Instant,
    ) -> Result<(), Error> {
        let stream = self.stream.as_mut().ok_or(Error::Retired)?;
        let io = DeadlineIo { stream, deadline };
        io.stream
            .set_write_timeout(Some(io.remaining().map_err(transport_error)?))
            .map_err(transport_error)?;
        camera.attach(io).map_err(transport_error)?;
        if Instant::now() >= deadline {
            return Err(Error::Timeout);
        }
        Ok(())
    }

    /// Deliver the newest frame after the last successful callback.
    /// At most one slot is pinned per Host and replies use the normal control deadline.
    pub fn exchange_camera(
        &mut self,
        timeout: Duration,
    ) -> Result<Option<(Token, Vec<u8>)>, Error> {
        if self.stream.is_none() {
            return Err(Error::Retired);
        }
        if timeout.is_zero() {
            return Err(Error::InvalidRequest);
        }
        let subscription = self.camera.as_ref().ok_or(Error::InvalidRequest)?;
        let Some(frame) = subscription.acquire().map_err(Error::Transport)? else {
            return Ok(None);
        };
        let token = frame.token();
        let reply = self.exchange(&token.encode(), timeout)?;
        self.camera
            .as_mut()
            .expect("successful exchange retains subscription")
            .received(token);
        Ok(Some((token, reply)))
    }

    /// Exchange one frame against one wall-clock deadline shared by reads and writes.
    /// A partial, malformed or late response retires the application.
    pub fn exchange(&mut self, request: &[u8], timeout: Duration) -> Result<Vec<u8>, Error> {
        self.exchange_with_pixels(request, &[], reply_deadline(timeout)?)
    }

    fn exchange_with_pixels(
        &mut self,
        request: &[u8],
        frames: &[(Token, &CameraFrame)],
        deadline: Instant,
    ) -> Result<Vec<u8>, Error> {
        let stream = self.stream.as_mut().ok_or(Error::Retired)?;
        if request.is_empty() || request.len() > MAX_FRAME_BYTES {
            return Err(Error::InvalidRequest);
        }
        let mut io = DeadlineIo { stream, deadline };
        let response = (|| {
            self.interrupt.check()?;
            if let Some(cameras) = &mut self.bulk_cameras {
                cameras.initialize(deadline, &self.interrupt)?;
            }
            write_frame(&mut io, request)?;
            if let Some(cameras) = &mut self.bulk_cameras {
                cameras.send(frames, deadline)?;
            }
            let reply = read_frame(&mut io)?.ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "application exited before replying",
                )
            })?;
            io.remaining()?;
            Ok(reply)
        })();
        response.map_err(|error: io::Error| {
            self.retire();
            transport_error(error)
        })
    }

    /// Validate the callback identity and outcome before returning it for Run admission.
    pub fn call_driver(
        &mut self,
        request: &phoxal::driver::Request,
        timeout: Duration,
    ) -> Result<phoxal::driver::Reply, crate::Error> {
        let deadline = reply_deadline(timeout).map_err(|_| crate::Error::Bounds)?;
        let (request_with_frames, frames, _leases) = self
            .stage_driver_request(request)
            .inspect_err(|_| self.retire())?;
        let input = request_with_frames
            .encode()
            .inspect_err(|_| self.retire())
            .map_err(|_| crate::Error::Bounds)?;
        let bytes = self
            .exchange_with_pixels(&input, &frames, deadline)
            .inspect_err(|_| self.retire())
            .map_err(|error| match error {
                Error::Retired => crate::Error::Retired,
                Error::InvalidRequest => crate::Error::Bounds,
                error => crate::Error::Trap(error.to_string()),
            })?;
        crate::driver::checked_reply(&bytes, request).inspect_err(|_| self.retire())
    }

    fn stage_driver_request<'a>(
        &mut self,
        request: &'a phoxal::driver::Request,
    ) -> Result<DriverTransfer<'a>, crate::Error> {
        use phoxal::{
            driver::SampleValue,
            native::{CameraKey, DriverRequest},
        };
        if self.stream.is_none() {
            return Err(crate::Error::Retired);
        }
        let mut projected = DriverRequest::from_callback(request);
        let mut frames = Vec::new();
        let mut leases = Vec::new();
        for reference in &mut projected.cameras {
            let sample = request
                .samples
                .iter()
                .find(|s| s.resource == reference.resource)
                .ok_or(crate::Error::Bounds)?;
            let Some(SampleValue::Camera(frame)) = &sample.value else {
                return Err(crate::Error::Bounds);
            };
            if sample.sampled_at_ns > request.time_ns || sample.valid_until_ns <= request.time_ns {
                return Err(crate::Error::Bounds);
            }
            let key = CameraKey {
                slot: request.slot,
                resource: sample.resource,
            };
            let token = if let Some(cameras) = &mut self.bulk_cameras {
                let (token, changed) = cameras
                    .stage(key, sample.sampled_at_ns, frame)
                    .map_err(|error| crate::Error::Trap(error.to_string()))?;
                if changed {
                    frames.push((token, frame));
                }
                token
            } else {
                let channel = self.driver_cameras.get_mut(&key).ok_or_else(|| {
                    crate::Error::Trap("camera is absent from captured native Driver".into())
                })?;
                let lease = channel
                    .stage(sample.sampled_at_ns, frame)
                    .map_err(|error| crate::Error::Trap(error.to_string()))?;
                let token = lease.token();
                leases.push(lease);
                token
            };
            reference.token.copy_from_slice(&token.encode());
        }
        Ok((projected, frames, leases))
    }

    /// Stop the application and close its stream. Retirement is idempotent.
    pub fn retire(&mut self) {
        self.interrupt.close();
        self.stream = None;
        self.camera = None;
        self.bulk_cameras = None;
        self.driver_cameras.clear();
        if let Some(mut child) = self.child.take() {
            let _ = killpg(Pid::from_raw(child.id() as i32), Signal::SIGKILL);
            let _ = child.kill();
            let _ = child.wait();
        }
        self.scratch = None;
    }
}

type DriverTransfer<'a> = (
    phoxal::native::DriverRequest,
    Vec<(Token, &'a CameraFrame)>,
    Vec<camera::Lease>,
);

fn reply_deadline(timeout: Duration) -> Result<Instant, Error> {
    Instant::now()
        .checked_add(timeout)
        .filter(|_| !timeout.is_zero())
        .ok_or(Error::InvalidRequest)
}

fn transport_error(error: io::Error) -> Error {
    match error.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => Error::Timeout,
        _ => Error::Transport(error),
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.retire();
    }
}

struct DeadlineIo<'a> {
    stream: &'a mut UnixStream,
    deadline: Instant,
}

impl AsFd for DeadlineIo<'_> {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }
}

impl DeadlineIo<'_> {
    fn remaining(&self) -> io::Result<Duration> {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            Err(io::ErrorKind::TimedOut.into())
        } else {
            Ok(remaining)
        }
    }
}

impl Read for DeadlineIo<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.stream.set_read_timeout(Some(self.remaining()?))?;
        self.stream.read(buffer)
    }
}

impl Write for DeadlineIo<'_> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.stream.set_write_timeout(Some(self.remaining()?))?;
        self.stream.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}
