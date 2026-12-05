//! Own and revoke the device grants independently of the Driver callback stream.

use std::{
    io::{self, Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use phoxal::native::{read_frame, write_frame};
use rustix::event::{PollFd, PollFlags, Timespec, poll};

use crate::resources::{
    ResourceBroker, RunWindow,
    protocol::{ApplicationLayout, Reply},
};

use super::StopReport;

const FRAME_TIMEOUT: Duration = Duration::from_millis(250);

pub(super) struct Worker {
    control: Interrupt,
    events: Receiver<Event>,
    task: JoinHandle<StopReport>,
    window: Arc<OnceLock<RunWindow>>,
}

pub(super) struct Interrupt {
    commands: UnixStream,
    stopped: Arc<AtomicBool>,
}

impl Interrupt {
    pub(super) fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        let _ = self.commands.shutdown(Shutdown::Write);
    }
}

enum Event {
    Bound(ApplicationLayout),
    Completed(Result<(), String>),
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub(super) enum Command {
    CheckCold = b'C',
    Activate = b'A',
}

impl Worker {
    pub(super) fn start(
        socket: UnixStream,
        reserve: impl FnOnce() -> Result<ResourceBroker, String> + Send + 'static,
    ) -> Result<Self, String> {
        let (commands, control) = UnixStream::pair().map_err(|error| error.to_string())?;
        commands
            .set_write_timeout(Some(FRAME_TIMEOUT))
            .map_err(|error| error.to_string())?;
        let (send, events) = mpsc::sync_channel(2);
        let stopped = Arc::new(AtomicBool::new(false));
        let revoked = Arc::clone(&stopped);
        let window = Arc::new(OnceLock::new());
        let clock = Arc::clone(&window);
        let task = thread::Builder::new()
            .name("phoxal-resources".into())
            .spawn(move || match reserve() {
                Ok(mut broker) => {
                    let fault = serve(socket, control, &mut broker, &send, &revoked, &clock).err();
                    let release_failures = broker.stop();
                    let (serial_release_failures, ddsm115_brake_acknowledgements) =
                        broker.release_serial_buses();
                    StopReport {
                        resource_fault: fault,
                        release_failures,
                        serial_release_failures,
                        ddsm115_brake_acknowledgements,
                    }
                }
                Err(error) => StopReport {
                    resource_fault: Some(error),
                    ..StopReport::default()
                },
            })
            .map_err(|error| format!("Cannot start resource supervision: {error}"))?;
        Ok(Self {
            control: Interrupt { commands, stopped },
            events,
            task,
            window,
        })
    }

    pub(super) fn bound_layout(&self, timeout: Duration) -> Result<ApplicationLayout, String> {
        match self.events.recv_timeout(timeout) {
            Ok(Event::Bound(slots)) => Ok(slots),
            Ok(Event::Completed(_)) => Err("Unexpected resource supervisor message.".into()),
            Err(error) => Err(format!(
                "hardware resource binding did not complete: {error}"
            )),
        }
    }

    pub(super) fn command(&mut self, command: Command, timeout: Duration) -> Result<(), String> {
        self.control
            .commands
            .write_all(&[command as u8])
            .map_err(|error| format!("resource supervisor is unavailable: {error}"))?;
        match self.events.recv_timeout(timeout) {
            Ok(Event::Completed(result)) => result,
            Ok(Event::Bound(_)) => Err("Unexpected resource supervisor message.".into()),
            Err(error) => Err(format!(
                "resource supervisor did not complete the request: {error}"
            )),
        }
    }

    pub(super) fn is_finished(&self) -> bool {
        self.task.is_finished()
    }

    pub(super) fn start_clock(&self, window: RunWindow) -> Result<(), String> {
        self.window
            .set(window)
            .map_err(|_| "The resource clock has already started.".into())
    }

    pub(super) fn is_stopping(&self) -> bool {
        self.control.stopped.load(Ordering::Acquire)
    }

    pub(super) fn interrupt_handle(&self) -> Result<Interrupt, String> {
        Ok(Interrupt {
            commands: self
                .control
                .commands
                .try_clone()
                .map_err(|error| error.to_string())?,
            stopped: Arc::clone(&self.control.stopped),
        })
    }

    pub(super) fn revoke(&self) {
        self.control.stop();
    }

    pub(super) fn join(self) -> StopReport {
        self.task.join().unwrap_or_else(|_| StopReport {
            resource_fault: Some("resource supervisor exited unexpectedly.".into()),
            ..StopReport::default()
        })
    }
}

fn serve(
    mut socket: UnixStream,
    mut control: UnixStream,
    broker: &mut ResourceBroker,
    events: &SyncSender<Event>,
    stopped: &AtomicBool,
    window: &OnceLock<RunWindow>,
) -> Result<(), String> {
    loop {
        if stopped.load(Ordering::Acquire) {
            return Ok(());
        }
        let clock = window.get().copied();
        broker.service_resources(Instant::now(), clock)?;
        let (supervisor, application) =
            readable(&control, &socket, broker.next_expiry(Instant::now(), clock))
                .map_err(|e| e.to_string())?;
        if stopped.load(Ordering::Acquire) {
            return Ok(());
        }
        let command = if supervisor {
            let mut input = [0];
            // End of the supervisor stream always takes precedence over resource traffic.
            if control.read(&mut input).map_err(|e| e.to_string())? == 0 {
                return Ok(());
            }
            Some(input[0])
        } else {
            None
        };

        if application {
            let deadline = Instant::now() + FRAME_TIMEOUT;
            let frame = read_frame(&mut FrameIo {
                stream: &mut socket,
                broker,
                stopped,
                deadline,
                clock: window,
            });
            if stopped.load(Ordering::Acquire) {
                return Ok(());
            }
            let request = frame
                .map_err(|error| format!("resource application request failed: {error}"))?
                .ok_or("The hardware application closed its resource connection.")?;
            let clock = window.get().copied();
            broker.service_resources(Instant::now(), clock)?;
            if stopped.load(Ordering::Acquire) {
                return Ok(());
            }
            let reply = broker.handle(&request, clock)?;
            let encoded = serde_json::to_vec(&reply).map_err(|e| e.to_string())?;
            let sent = write_frame(
                &mut FrameIo {
                    stream: &mut socket,
                    broker,
                    stopped,
                    deadline,
                    clock: window,
                },
                &encoded,
            );
            if reply == Reply::Failed {
                return Err("A resource operation failed during hardware execution.".into());
            }
            if stopped.load(Ordering::Acquire) {
                return Ok(());
            }
            sent.map_err(|error| format!("resource application reply failed: {error}"))?;
            if let Reply::UsbOpened { grant } = reply {
                if clock.is_none_or(|window| Instant::now() >= window.end) {
                    return Err("USB authority expired before descriptor delivery.".into());
                }
                let file = broker
                    .usb_file(grant)
                    .ok_or("Reserved USB device is unavailable.")?;
                phoxal::native::usb::send(&socket, file).map_err(|error| {
                    format!("Cannot deliver the reserved USB descriptor: {error}")
                })?;
            }
            if let Some(layout) = broker.take_layout() {
                notify(events, Event::Bound(layout))?;
            }
        }
        if let Some(command) = command {
            if stopped.load(Ordering::Acquire) {
                return Ok(());
            }
            let result = if command == Command::CheckCold as u8 {
                broker.require_cold_initialization()
            } else if command == Command::Activate as u8 {
                broker.activate()
            } else {
                Err("Unknown resource supervisor request.".into())
            };
            notify(events, Event::Completed(result))?;
        }
    }
}

fn notify(events: &SyncSender<Event>, event: Event) -> Result<(), String> {
    events
        .try_send(event)
        .map_err(|_| "The hardware supervisor stopped accepting resource events.".into())
}

fn readable(
    supervisor: &UnixStream,
    app: &UnixStream,
    expiry: Option<Instant>,
) -> io::Result<(bool, bool)> {
    let mut fds = [
        PollFd::new(supervisor, PollFlags::IN),
        PollFd::new(app, PollFlags::IN),
    ];
    loop {
        let timeout = expiry
            .map(|end| Timespec::try_from(end.saturating_duration_since(Instant::now())))
            .transpose()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        match poll(&mut fds, timeout.as_ref()) {
            Ok(_) => return Ok((!fds[0].revents().is_empty(), !fds[1].revents().is_empty())),
            Err(rustix::io::Errno::INTR) => {}
            Err(error) => return Err(error.into()),
        }
    }
}

struct FrameIo<'a> {
    stream: &'a mut UnixStream,
    broker: &'a mut ResourceBroker,
    stopped: &'a AtomicBool,
    deadline: Instant,
    clock: &'a OnceLock<RunWindow>,
}

impl FrameIo<'_> {
    fn transfer(
        &mut self,
        mut io: impl FnMut(&mut UnixStream, Duration) -> io::Result<usize>,
    ) -> io::Result<usize> {
        loop {
            if self.stopped.load(Ordering::Acquire) {
                return Err(io::ErrorKind::ConnectionAborted.into());
            }
            self.broker
                .service_resources(Instant::now(), self.clock.get().copied())
                .map_err(io::Error::other)?;
            let now = Instant::now();
            if now >= self.deadline {
                return Err(io::ErrorKind::TimedOut.into());
            }
            let expiry = self
                .broker
                .next_expiry(now, self.clock.get().copied())
                .unwrap_or(self.deadline)
                .min(self.deadline);
            if let Some(timeout) = expiry
                .checked_duration_since(now)
                .filter(|left| !left.is_zero())
            {
                match io(self.stream, timeout) {
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::TimedOut
                                | io::ErrorKind::WouldBlock
                                | io::ErrorKind::Interrupted
                        ) => {}
                    result => return result,
                }
            }
        }
    }
}

impl Read for FrameIo<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.transfer(|stream, timeout| {
            stream.set_read_timeout(Some(timeout))?;
            stream.read(buffer)
        })
    }
}

impl Write for FrameIo<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.transfer(|stream, timeout| {
            stream.set_write_timeout(Some(timeout))?;
            stream.write(bytes)
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        gpio_review::{Mode, Selection},
        resources::{Binding, Gpio, GpioOwner, Requirement},
        serial_inventory::Reservation,
        serial_review::{ClaimedBus, SerialMode, Station},
    };

    fn send(app: &mut UnixStream, frame: &[u8], reply: Reply) {
        write_frame(&mut *app, frame).unwrap();
        let bytes = read_frame(app).unwrap().unwrap();
        assert_eq!(serde_json::from_slice::<Reply>(&bytes).unwrap(), reply);
    }

    fn start(duration: Duration) -> (Worker, UnixStream, Receiver<(bool, Instant)>, Instant) {
        let (socket, mut app) = UnixStream::pair().unwrap();
        let (writes, observed) = mpsc::channel();
        let mut worker = Worker::start(socket, move || {
            let selection = Selection {
                occurrence: vec!["indicator".into()],
                requirement: "output".into(),
                interface: "computer/gpio".into(),
                chip: "fixture".into(),
                offset: 0,
                line_name: None,
                mode: Mode::Output { safe: false },
            };
            let lease = GpioOwner::default().admit([Binding {
                requirement: Requirement {
                    occurrence: selection.occurrence.clone(),
                    id: selection.requirement.clone(),
                },
                endpoint: "fixture/0".into(),
                gpio: Gpio::Output {
                    safe: false,
                    write: Box::new(move |value| {
                        writes.send((value, Instant::now())).unwrap();
                        Ok(())
                    }),
                },
            }])?;
            ResourceBroker::new(lease, &[selection])
        })
        .unwrap();
        send(
            &mut app,
            br#"{"op":"bind","occurrence":["indicator"],"requirement":"output","direction":"output"}"#,
            Reply::Bound { grant: 0 },
        );
        send(
            &mut app,
            br#"{"op":"ready","cadences":[{"kind":"driver","period_ns":10000000}]}"#,
            Reply::Accepted,
        );
        let limit = Duration::from_secs(2);
        assert_eq!(worker.bound_layout(limit).unwrap().cadences.len(), 1);
        worker.command(Command::CheckCold, limit).unwrap();
        worker.command(Command::Activate, limit).unwrap();
        let start = Instant::now();
        worker
            .start_clock(RunWindow {
                start,
                end: start + duration,
            })
            .unwrap();
        (worker, app, observed, start)
    }

    #[test]
    fn a_lost_or_partial_application_stream_restores_safe_outputs_without_a_callback() {
        for truncate in [false, true] {
            let (worker, mut app, writes, _) = start(Duration::from_secs(30));
            send(
                &mut app,
                br#"{"op":"write","grant":0,"value":true,"valid_until_ns":30000000000}"#,
                Reply::Accepted,
            );
            if truncate {
                app.write_all(&[1]).unwrap();
            } else {
                app.shutdown(std::net::Shutdown::Both).unwrap();
            }
            let report = worker.join();
            let diagnostic = report.resource_fault.unwrap();
            let expected = if truncate {
                "request failed"
            } else {
                "closed its resource connection"
            };
            assert!(diagnostic.contains(expected), "{diagnostic}");
            assert!(report.release_failures.is_empty());
            assert_eq!(
                writes
                    .try_iter()
                    .map(|(value, _)| value)
                    .collect::<Vec<_>>(),
                [true, false]
            );
        }
    }

    #[test]
    fn a_partial_resource_frame_cannot_delay_serial_braking_until_the_frame_timeout() {
        const REPLY: [u8; 10] = [1, 2, 0, 0, 0, 0, 0, 0, 0, 34];
        let (serial, mut peer) = Reservation::fixture_pair();
        let (socket, mut app) = UnixStream::pair().unwrap();
        let limit = Duration::from_secs(2);
        app.set_read_timeout(Some(limit)).unwrap();
        let mut worker = Worker::start(socket, move || {
            let mut broker = ResourceBroker::new(GpioOwner::default().admit([])?, &[])?;
            broker.add_serial_buses(vec![ClaimedBus {
                alias: "test UART".into(),
                baud: 115200,
                mode: SerialMode::Ddsm115 {
                    stations: vec![Station {
                        occurrence: vec!["wheel".into()],
                        requirement: "serial".into(),
                        address: 1,
                        max_rpm: Some(50),
                    }],
                    reply_timeout: None,
                },
                port: serial,
            }])?;
            Ok(broker)
        })
        .unwrap();
        send(&mut app, br#"{"op":"bind","occurrence":["wheel"],"requirement":"serial","direction":"ddsm115_drive"}"#, Reply::DriveBound { grant: 0, minimum_valid_ns: 30_000_000 });
        send(
            &mut app,
            br#"{"op":"ready","cadences":[{"kind":"driver","period_ns":10000000}]}"#,
            Reply::Accepted,
        );
        worker.bound_layout(limit).unwrap();
        worker.command(Command::CheckCold, limit).unwrap();
        worker.command(Command::Activate, limit).unwrap();
        let start = Instant::now();
        worker
            .start_clock(RunWindow {
                start,
                end: start + limit,
            })
            .unwrap();
        send(&mut app, br#"{"op":"query","grant":0}"#, Reply::Pending);
        assert_eq!(read_serial_frame(&mut peer)[1], 0x74);
        peer.write_all(&REPLY).unwrap();
        loop {
            write_frame(&mut app, br#"{"op":"query","grant":0}"#).unwrap();
            let reply = read_frame(&mut app).unwrap().unwrap();
            match serde_json::from_slice::<Reply>(&reply).unwrap() {
                Reply::Sample { .. } => break,
                Reply::Pending => assert!(start.elapsed() < Duration::from_millis(100)),
                other => panic!("unexpected status reply: {other:?}"),
            }
        }
        let deadline = start.elapsed() + Duration::from_millis(150);
        let command = format!(
            r#"{{"op":"drive","grant":0,"rpm":40,"valid_until_ns":{}}}"#,
            deadline.as_nanos()
        );
        send(&mut app, command.as_bytes(), Reply::Accepted);
        assert_eq!(read_serial_frame(&mut peer)[..4], [1, 0x64, 0, 40]);
        peer.write_all(&REPLY).unwrap();
        app.write_all(&[1]).unwrap();
        assert_eq!(
            read_serial_frame(&mut peer),
            [1, 0x74, 0, 0, 0, 0, 0, 0, 0, 4]
        );
        peer.write_all(&REPLY).unwrap();
        assert_eq!(
            read_serial_frame(&mut peer),
            [1, 0x64, 0, 0, 0, 0, 0, 0xff, 0, 0xd1]
        );
        assert!(
            !worker.is_finished(),
            "braking must precede the frame watchdog"
        );
        peer.write_all(&REPLY).unwrap();
        worker.revoke();
        worker.join().require_clean().unwrap();
    }

    fn read_serial_frame(peer: &mut std::fs::File) -> [u8; 10] {
        let limit = Instant::now() + Duration::from_secs(1);
        let mut frame = [0; 10];
        let mut read = 0;
        while read < frame.len() {
            assert!(Instant::now() < limit, "serial fixture frame timed out");
            match peer.read(&mut frame[read..]) {
                Ok(length) => read += length,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(1))
                }
                Err(error) => panic!("serial fixture read failed: {error}"),
            }
        }
        frame
    }

    #[test]
    fn expiry_restores_gpio_with_idle_or_partial_input_before_the_frame_timeout() {
        for partial in [false, true] {
            let (worker, mut app, writes, started) = start(if partial {
                Duration::from_millis(60)
            } else {
                Duration::from_secs(30)
            });
            send(
                &mut app,
                br#"{"op":"write","grant":0,"value":true,"valid_until_ns":0}"#,
                Reply::Expired,
            );
            assert!(writes.try_recv().is_err());
            send(
                &mut app,
                if partial {
                    br#"{"op":"write","grant":0,"value":true,"valid_until_ns":30000000000}"#
                } else {
                    br#"{"op":"write","grant":0,"value":true,"valid_until_ns":60000000}"#
                },
                Reply::Accepted,
            );
            assert!(writes.try_recv().unwrap().0);
            if partial {
                app.write_all(&[1]).unwrap();
            }
            let (value, safe_at) = writes.recv_timeout(Duration::from_millis(180)).unwrap();
            assert!(!value);
            assert!(safe_at >= started + Duration::from_millis(60));
            assert!(
                !worker.is_finished(),
                "expiry must precede retiring the resource stream"
            );
            worker.revoke();
            let report = worker.join();
            assert!(report.resource_fault.is_none(), "{report:?}");
            assert!(report.release_failures.is_empty());
        }
    }
}
