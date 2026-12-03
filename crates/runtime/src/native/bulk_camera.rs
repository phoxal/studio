//! Stream admitted camera frames to a captured Linux Host.

use std::{
    collections::BTreeMap,
    io::{self, Write as _},
    os::unix::net::{UnixListener, UnixStream},
    path::Path,
    time::{Duration, Instant},
};

use phoxal::{
    native::{
        CameraKey,
        camera::{Layout, Token, bulk},
    },
    physical::CameraFrame,
};

use super::{DeadlineIo, interrupt::HostSockets};

pub(in crate::native) struct Cameras {
    socket: Socket,
    channels: BTreeMap<CameraKey, Channel>,
}

enum Socket {
    Pending {
        listener: UnixListener,
        allocation: Vec<u8>,
    },
    Connected(UnixStream),
}

struct Channel {
    layout: Layout,
    current: Option<Token>,
}

impl Cameras {
    pub(in crate::native) fn bind(
        directory: &Path,
        layouts: &[(CameraKey, Layout)],
    ) -> io::Result<Self> {
        let allocation = bulk::encode_allocation(layouts)?;
        let listener = UnixListener::bind(directory.join("bulk"))?;
        listener.set_nonblocking(true)?;
        let channels = layouts
            .iter()
            .map(|&(key, layout)| {
                (
                    key,
                    Channel {
                        layout,
                        current: None,
                    },
                )
            })
            .collect();
        Ok(Self {
            socket: Socket::Pending {
                listener,
                allocation,
            },
            channels,
        })
    }

    pub(in crate::native) fn stage(
        &mut self,
        key: CameraKey,
        sampled_at_ns: u64,
        frame: &CameraFrame,
    ) -> io::Result<(Token, bool)> {
        let channel = self
            .channels
            .get_mut(&key)
            .ok_or_else(|| io::Error::other("camera is absent from the captured VM allocation"))?;
        if !channel.layout.matches(frame) {
            return Err(io::Error::other(
                "camera frame differs from the captured layout",
            ));
        }
        let token = bulk::token(key, channel.current, sampled_at_ns)?;
        let changed = channel.current != Some(token);
        channel.current = Some(token);
        Ok((token, changed))
    }

    pub(in crate::native) fn initialize(
        &mut self,
        deadline: Instant,
        interrupt: &HostSockets,
    ) -> io::Result<()> {
        if let Socket::Pending {
            listener,
            allocation,
        } = &self.socket
        {
            // The launcher connects locally before it starts the guest.
            let local_deadline = deadline.min(Instant::now() + Duration::from_secs(2));
            let mut stream = loop {
                interrupt.check()?;
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        let remaining = local_deadline.saturating_duration_since(Instant::now());
                        if remaining.is_zero() {
                            return Err(io::Error::other(
                                "VM launcher did not connect the camera stream",
                            ));
                        }
                        std::thread::sleep(Duration::from_millis(2).min(remaining));
                    }
                    Err(error) => return Err(error),
                }
            };
            stream.set_nonblocking(false)?;
            interrupt.attach_bulk(&stream)?;
            DeadlineIo {
                stream: &mut stream,
                deadline,
            }
            .write_all(allocation)?;
            self.socket = Socket::Connected(stream);
        }
        Ok(())
    }

    pub(in crate::native) fn send(
        &mut self,
        frames: &[(Token, &CameraFrame)],
        deadline: Instant,
    ) -> io::Result<()> {
        let Socket::Connected(stream) = &mut self.socket else {
            return Err(io::Error::other("VM camera stream is unavailable"));
        };
        let mut output = DeadlineIo { stream, deadline };
        for &(token, frame) in frames {
            bulk::write_sample(&mut output, token, frame)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::{Host, RunInterrupt};
    use nix::{errno::Errno, sys::signal::kill, unistd::Pid};
    use phoxal::{
        driver::{Action, Request, Sample, SampleValue},
        native::{DriverRequest, camera::Format, read_frame},
        physical::{CameraPixels, Validity},
    };
    use std::{io::Read as _, os::unix::process::CommandExt as _, process::Command, sync::Arc};

    #[test]
    fn interrupted_camera_write_reaps_the_application() {
        let timeout = Duration::from_secs(3);
        let directory = tempfile::tempdir().unwrap();
        let [width, height] = [1920, 1080];
        let intrinsics = [960., 960., 960., 540.];
        let layout = Layout::new(width, height, Format::Rgb8, intrinsics).unwrap();
        let key = CameraKey {
            slot: 0,
            resource: 0,
        };
        let layouts = [(key, layout)];
        let cameras = Cameras::bind(directory.path(), &layouts).unwrap();
        let layout_bytes = bulk::encode_allocation(&layouts).unwrap();
        let mut camera_peer = UnixStream::connect(directory.path().join("bulk")).unwrap();
        camera_peer.set_read_timeout(Some(timeout)).unwrap();
        let (stream, mut control_peer) = UnixStream::pair().unwrap();
        control_peer.set_read_timeout(Some(timeout)).unwrap();
        let sockets = Arc::new(HostSockets::new(&stream).unwrap());
        let child = Command::new("/bin/sleep")
            .arg("30")
            .process_group(0)
            .spawn()
            .unwrap();
        let pid = Pid::from_raw(child.id() as i32);
        let mut host = Host {
            child: Some(child),
            interrupt: sockets,
            stream: Some(stream),
            scratch: Some(directory),
            bulk_cameras: Some(cameras),
            camera: None,
            driver_cameras: BTreeMap::new(),
        };
        let interrupt = RunInterrupt::default();
        interrupt.track(&host);
        let pixel = [64, 128, 255];
        let request = Request {
            slot: key.slot,
            run_generation: 1,
            host_generation: 1,
            sequence: 1,
            time_ns: 1,
            deadline_ns: 2,
            action: Action::Tick,
            samples: vec![Sample {
                resource: key.resource,
                value: Some(SampleValue::Camera(CameraFrame {
                    width,
                    height,
                    intrinsics,
                    pixels: CameraPixels::Rgb(
                        vec![pixel; usize::from(width) * usize::from(height)].into(),
                    ),
                })),
                sampled_at_ns: 0,
                valid_until_ns: 2,
                validity: Validity::Fresh,
            }],
            capture_ports: false,
        };

        std::thread::scope(|scope| {
            let stop = scope.spawn(|| {
                let mut allocation = vec![0; layout_bytes.len()];
                camera_peer.read_exact(&mut allocation).unwrap();
                assert_eq!(allocation, layout_bytes);
                let callback = read_frame(&mut control_peer).unwrap().unwrap();
                let decoded = DriverRequest::decode(&callback).unwrap();
                let mut token = [0; Token::ENCODED_LEN];
                camera_peer.read_exact(&mut token).unwrap();
                assert_eq!(decoded.cameras[0].token, token);
                let mut first_pixel = [0; 3];
                camera_peer.read_exact(&mut first_pixel).unwrap();
                assert_eq!(first_pixel, pixel);
                // Keep both peer sockets open while Stop interrupts the incomplete frame.
                interrupt.interrupt();
            });
            let started = Instant::now();
            assert!(host.call_driver(&request, timeout).is_err());
            stop.join().unwrap();
            assert!(started.elapsed() < Duration::from_secs(1));
        });
        assert_eq!(kill(pid, None), Err(Errno::ESRCH));
    }
}
