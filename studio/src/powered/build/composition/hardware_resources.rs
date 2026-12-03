// Compiled into managed Linux hardware applications.
// The Development Host owns hardware. The application receives only scoped proxy handles.
mod hardware_resources {
    use std::{cell::RefCell, io, os::unix::net::UnixStream, rc::Rc, time::Duration};

    use super::hardware_resource_wire::{
        ApplicationLayout, Direction, MAX_GRANTS, MAX_REPLY_BYTES, MAX_REQUEST_BYTES, Reply, Request, SOCKET,
    };
    use phoxal::{
        api::Error,
        hardware::{Ddsm115Drive, GpioInput, GpioOutput, ScopedGrants, SerialInput, SerialQuery, SerialSample, UsbDevice},
        native::{read_frame, write_frame},
    };

    const TIMEOUT: Duration = Duration::from_secs(2);
    pub(super) struct Resources(Rc<RefCell<UnixStream>>);

    impl Resources {
        pub(super) fn connect() -> io::Result<Self> {
            let path = std::env::var_os(SOCKET).ok_or_else(|| {
                io::Error::other(
                    "The hardware application must be started by its Development Host.",
                )
            })?;
            let socket = UnixStream::connect(path)?;
            socket.set_read_timeout(Some(TIMEOUT))?;
            socket.set_write_timeout(Some(TIMEOUT))?;
            Ok(Self(Rc::new(RefCell::new(socket))))
        }

        pub(super) fn ready(&self, layout: ApplicationLayout) -> io::Result<()> {
            match exchange(&self.0, &Request::Ready(layout)) {
                Ok(Reply::Accepted) => Ok(()),
                Err(Error::InvalidFrame) => Err(io::Error::other(
                    "The physical application layout exceeds the startup protocol limits.",
                )),
                _ => Err(io::Error::other(
                    "The Development Host rejected the hardware bindings, callback cadences or public Controller ports.",
                )),
            }
        }

        fn bind(
            &self,
            occurrence: &[&str],
            requirement: &str,
            direction: Direction,
        ) -> Result<u16, String> {
            match self.binding_reply(occurrence, requirement, direction)? {
                Reply::Bound { grant } if usize::from(grant) < MAX_GRANTS => Ok(grant),
                _ => Err(binding_error(occurrence, requirement)),
            }
        }

        fn binding_reply(
            &self,
            occurrence: &[&str],
            requirement: &str,
            direction: Direction,
        ) -> Result<Reply, String> {
            exchange(
                &self.0,
                &Request::Bind {
                    occurrence: occurrence.iter().map(|name| (*name).to_owned()).collect(),
                    requirement: requirement.to_owned(),
                    direction,
                },
            ).map_err(|_| binding_error(occurrence, requirement))
        }
    }

    fn binding_error(occurrence: &[&str], requirement: &str) -> String {
        format!("Development Host did not grant hardware requirement {}/{}.", occurrence.join("/"), requirement)
    }

    impl ScopedGrants for Resources {
        fn usb_device(&mut self, occurrence: &[&str], id: &str) -> Result<UsbDevice, String> {
            let grant = self.bind(occurrence, id, Direction::Usb)?;
            let socket = Rc::clone(&self.0);
            Ok(UsbDevice::bind(move || {
                match exchange(&socket, &Request::OpenUsb { grant })? {
                    Reply::UsbOpened { grant: returned } if returned == grant =>
                        phoxal::native::usb::receive(&*socket.borrow())
                            .map_err(|_| Error::InvalidFrame),
                    Reply::Denied => Err(Error::Authority),
                    Reply::Expired => Err(Error::Expired),
                    Reply::Pending | Reply::Failed => Err(Error::Unavailable),
                    _ => Err(Error::InvalidFrame),
                }
            }))
        }

        fn serial_query(&mut self, occurrence: &[&str], id: &str) -> Result<SerialQuery, String> {
            let grant = self.bind(occurrence, id, Direction::SerialQuery)?;
            Ok(serial_query(Rc::clone(&self.0), grant))
        }

        fn ddsm115_drive(&mut self, occurrence: &[&str], id: &str) -> Result<Ddsm115Drive, String> {
            let Reply::DriveBound { grant, minimum_valid_ns } =
                self.binding_reply(occurrence, id, Direction::Ddsm115Drive)?
            else {
                return Err(binding_error(occurrence, id));
            };
            if usize::from(grant) >= MAX_GRANTS || minimum_valid_ns == 0 {
                return Err(binding_error(occurrence, id));
            }
            let query = serial_query(Rc::clone(&self.0), grant);
            let socket = Rc::clone(&self.0);
            Ok(Ddsm115Drive::bind(query, Duration::from_nanos(minimum_valid_ns), move |rpm, valid_until| {
                let valid_until_ns = u64::try_from(valid_until.as_nanos()).map_err(|_| Error::OutOfRange)?;
                match exchange(&socket, &Request::Drive { grant, rpm, valid_until_ns })? {
                    Reply::Accepted => Ok(()),
                    Reply::Denied => Err(Error::Authority),
                    Reply::Expired => Err(Error::Expired),
                    Reply::OutOfRange => Err(Error::OutOfRange),
                    Reply::Failed => Err(Error::Unavailable),
                    _ => Err(Error::InvalidFrame),
                }
            }))
        }

        fn serial_input(&mut self, occurrence: &[&str], id: &str) -> Result<SerialInput, String> {
            let grant = self.bind(occurrence, id, Direction::SerialInput)?;
            let socket = Rc::clone(&self.0);
            Ok(SerialInput::bind(move |output| {
                let limit = u16::try_from(output.len()).map_err(|_| Error::OutOfRange)?;
                match exchange(&socket, &Request::Receive { grant, limit })? {
                    Reply::Data { bytes } if bytes.len() <= output.len() => {
                        output[..bytes.len()].copy_from_slice(&bytes);
                        Ok(bytes.len())
                    }
                    Reply::Denied => Err(Error::Authority),
                    Reply::Expired => Err(Error::Expired),
                    Reply::Failed => Err(Error::Unavailable),
                    _ => Err(Error::InvalidFrame),
                }
            }))
        }

        fn gpio_input(&mut self, occurrence: &[&str], id: &str) -> Result<GpioInput, String> {
            let grant = self.bind(occurrence, id, Direction::Input)?;
            let socket = Rc::clone(&self.0);
            Ok(GpioInput::bind(move || {
                match exchange(&socket, &Request::Read { grant })? {
                    Reply::Value { value } => Ok(value),
                    Reply::Denied => Err(Error::Authority),
                    Reply::Failed => Err(Error::Unavailable),
                    _ => Err(Error::InvalidFrame),
                }
            }))
        }

        fn gpio_output(&mut self, occurrence: &[&str], id: &str) -> Result<GpioOutput, String> {
            let grant = self.bind(occurrence, id, Direction::Output)?;
            let socket = Rc::clone(&self.0);
            Ok(GpioOutput::bind(move |value, valid_until| {
                let valid_until_ns =
                    u64::try_from(valid_until.as_nanos()).map_err(|_| Error::OutOfRange)?;
                match exchange(&socket, &Request::Write { grant, value, valid_until_ns })? {
                    Reply::Accepted => Ok(()),
                    Reply::Denied => Err(Error::Authority),
                    Reply::Expired => Err(Error::Expired),
                    Reply::Failed => Err(Error::Unavailable),
                    _ => Err(Error::InvalidFrame),
                }
            }))
        }
    }

    fn serial_query(socket: Rc<RefCell<UnixStream>>, grant: u16) -> SerialQuery {
        SerialQuery::bind(move || match exchange(&socket, &Request::Query { grant })? {
            Reply::Sample { bytes, requested_at_ns, kind } => Ok(Some(SerialSample {
                requested_at: Duration::from_nanos(requested_at_ns),
                bytes,
                kind,
            })),
            Reply::Pending => Ok(None),
            Reply::Denied => Err(Error::Authority),
            Reply::Expired => Err(Error::Expired),
            Reply::Failed => Err(Error::Unavailable),
            _ => Err(Error::InvalidFrame),
        })
    }

    fn exchange(socket: &RefCell<UnixStream>, request: &Request) -> Result<Reply, Error> {
        let wire = serde_json::to_vec(request).map_err(|_| Error::InvalidFrame)?;
        if wire.len() > MAX_REQUEST_BYTES {
            return Err(Error::InvalidFrame);
        }
        let mut socket = socket.try_borrow_mut().map_err(|_| Error::Unavailable)?;
        write_frame(&mut *socket, &wire).map_err(|_| Error::Unavailable)?;
        let reply = read_frame(&mut *socket)
            .map_err(|_| Error::Unavailable)?
            .ok_or(Error::Unavailable)?;
        if reply.len() > MAX_REPLY_BYTES {
            return Err(Error::InvalidFrame);
        }
        serde_json::from_slice(&reply).map_err(|_| Error::InvalidFrame)
    }
}

fn main() -> std::process::ExitCode {
    use std::{io::Write as _, process::ExitCode};

    fn report(result: std::io::Result<()>) -> ExitCode {
        match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                let message = format!("{error}\n");
                let _ = std::io::stderr().lock().write_all(message.as_bytes());
                ExitCode::FAILURE
            }
        }
    }

    match hardware_resources::Resources::connect() {
        // Report construction failures before releasing the Host's startup stream.
        Ok(mut resources) => report(run_physical_application(&mut resources)),
        Err(error) => report(Err(error)),
    }
}

fn run_physical_application(resources: &mut hardware_resources::Resources) -> std::io::Result<()> {
    let (application, controller) =
        create_physical_application(resources).map_err(std::io::Error::other)?;
    let cadences = physical_cadences();
    if cadences.len() != application.slot_count() {
        return Err(std::io::Error::other(
            "Physical callback cadences do not match the application slots.",
        ));
    }
    resources.ready(hardware_resource_wire::ApplicationLayout {
        cadences,
        controller,
    })?;
    phoxal::native::serve_driver_application(application)
}
