// Compiled into the captured Host application for its admitted links.
mod system_ports {
    extern crate alloc;

    use self::alloc::{
        boxed::Box,
        collections::VecDeque,
        format,
        rc::{Rc, Weak},
        string::String,
        sync::Arc,
        task::Wake,
        vec::Vec,
    };
    use core::{
        cell::RefCell,
        future::Future,
        pin::Pin,
        sync::atomic::{AtomicBool, Ordering},
        task::{Context as TaskContext, Poll, Waker},
        time::Duration,
    };
    use phoxal::{
        api::{Api, Error},
        behavior::{Behavior, Context as LogicalContext},
        driver::{self, BoxedEntry, Context, Driver, Entry, Outcome, Request},
        physical::{CameraFrame, MAX_NATIVE_CAMERA_PIXELS},
        port::{
            Bind, Bindings, CameraPacket, Delivery, Direction, Epoch, Kind, Lifetime,
            Contract, LocalPortCapture, LocalPortTransfer, MAX_PACKET_BYTES, NamedPort, Packet,
            PortRead, PortSample, Ports, ReadKind, Stamp, WireCommand,
        },
    };

    const MAX_QUEUED_PER_LINK: usize = 8;
    const MAX_QUEUED_CALLBACKS: usize = 8;
    const MAX_CAPTURED_TRANSFERS: usize = 16;
    const MAX_CAPTURED_BYTES: usize = 8 * 1024;
    const CALLBACK_DEADLINE: Duration = Duration::from_secs(1);
    // Previous and current captures plus a frame being staged. Fan-out shares each buffer.
    const MAX_RETAINED_CAMERA_PIXELS: usize = 3 * MAX_NATIVE_CAMERA_PIXELS;

    #[derive(Clone, Copy)]
    pub(super) struct Endpoint(pub(super) usize, pub(super) &'static str);

    struct Link {
        from: Option<(usize, String)>,
        target: Target,
        queue: VecDeque<Publication>,
        sequence: u64,
        delivery: Option<Delivery>,
    }
    #[derive(Clone)]
    struct Publication {
        message: Message,
        staged_at: u64,
        sequence: u64,
    }

    #[derive(Clone)]
    struct Message {
        body: Body,
        stamp: Stamp,
    }

    #[derive(Clone)]
    enum Body {
        Inline(Vec<u8>),
        Camera(Rc<CameraFrame>),
    }

    impl Message {
        fn inline(self) -> Result<Packet, Error> {
            match self.body {
                Body::Inline(payload) => Ok(Packet {
                    payload,
                    stamp: self.stamp,
                }),
                Body::Camera(_) => Err(Error::InvalidFrame),
            }
        }
    }
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Ingress {
        Local,
        External,
    }

    enum Target {
        Input {
            slot: usize,
            port: String,
            ingress: Ingress,
        },
        Scenario(&'static str),
        LiveObservation,
    }
    impl Link {
        fn feeds(&self, slot: usize, port: &str) -> bool {
            matches!(&self.target, Target::Input { slot: receiver, port: input, .. } if *receiver == slot && input == port)
        }

        fn accepts(&self, slot: usize, port: &str, source: Ingress) -> bool {
            self.feeds(slot, port)
                && matches!(self.target, Target::Input { ingress, .. } if ingress == source)
        }

        fn originates_at(&self, slot: usize, port: &str) -> bool {
            self.from.as_ref()
                .is_some_and(|from| from.0 == slot && from.1 == port)
        }

        fn reserve(&mut self, delivery: Delivery, now: u64) -> Result<(), Error> {
            if self.delivery.is_some_and(|existing| existing != delivery) {
                return Err(Error::InvalidFrame);
            }
            if delivery.retains_latest() {
                return Ok(());
            }
            self.queue.retain(|item| item.message.stamp.live_at(now));
            if self.queue.len() >= MAX_QUEUED_PER_LINK && !matches!(self.target, Target::LiveObservation) {
                return Err(Error::Capacity);
            }
            Ok(())
        }

        fn push(&mut self, delivery: Delivery, message: Message, now: u64) {
            self.delivery = Some(delivery);
            if delivery.retains_latest() {
                // Preserve the previous boundary's value while staging its replacement.
                let visible = self.queue.iter().rposition(|item| item.staged_at < now);
                if let Some(index) = visible {
                    self.queue.drain(..index);
                    self.queue.truncate(1);
                } else {
                    self.queue.clear();
                }
            } else if matches!(self.target, Target::LiveObservation) && self.queue.len() >= MAX_QUEUED_PER_LINK {
                self.queue.pop_front();
            }
            self.sequence += 1;
            self.queue.push_back(Publication {
                message,
                staged_at: now,
                sequence: self.sequence,
            });
        }

        fn visible(&self, now: u64) -> impl Iterator<Item = &Publication> {
            let retained = self.delivery.is_some_and(Delivery::retains_latest);
            let visible = self
                .queue
                .iter()
                .take_while(move |item| item.staged_at < now);
            let latest = retained
                .then(|| visible.clone().last())
                .flatten()
                .map(|item| item.sequence);
            visible.filter(move |item| {
                (!retained || latest == Some(item.sequence)) && item.message.stamp.live_at(now)
            })
        }

        fn read(&mut self, delivery: Delivery, now: u64) -> Result<Option<Message>, Error> {
            if self.delivery.is_some_and(|actual| actual != delivery) {
                return Err(Error::InvalidFrame);
            }
            if delivery.retains_latest() {
                return Ok(self.visible(now).next().map(|item| item.message.clone()));
            }
            self.queue.retain(|item| item.message.stamp.live_at(now));
            Ok(self
                .queue
                .pop_front_if(|item| item.staged_at < now)
                .map(|item| item.message))
        }

        fn discard_old_camera_frames(&mut self, now: u64) {
            if let Some(latest) = self.queue.back()
                && latest.staged_at < now
                && matches!(latest.message.body, Body::Camera(_))
            {
                let keep = usize::from(latest.message.stamp.live_at(now));
                self.queue.drain(..self.queue.len() - keep);
            }
        }
    }

    struct Bus {
        now: u64,
        epoch: Option<Epoch>,
        links: Vec<Link>,
        camera_frames: Vec<(Weak<CameraFrame>, usize)>,
        local_links: usize,
        public_outputs: Option<Vec<(u8, usize, String)>>,
        port_capture: Option<LocalPortCapture>,
        captured_bytes: usize,
    }

    impl Bus {
        fn publish(
            &mut self,
            slot: usize,
            path: &str,
            delivery: Delivery,
            body: Body,
            lifetime: Lifetime,
        ) -> Result<(), Error> {
            let now = self.now;
            let stamp = lifetime.stamp(delivery, now, self.epoch.ok_or(Error::Unavailable)?)?;
            let matches = |link: &Link| link.originates_at(slot, path);
            if delivery.kind() == Kind::Command && !self.links.iter().any(matches) {
                return Err(Error::Unavailable);
            }
            // Reserve every fan-out delivery before staging any of them.
            for link in self.links.iter_mut().filter(|link| matches(link)) {
                link.reserve(delivery, now)?;
            }
            for (index, link) in self
                .links
                .iter_mut()
                .enumerate()
                .filter(|(_, link)| matches(link))
            {
                link.push(
                    delivery,
                    Message {
                        body: body.clone(),
                        stamp,
                    },
                    now,
                );
                if self.public_outputs.is_none()
                    && index < self.local_links
                    && let Some(capture) = &mut self.port_capture
                    && let Body::Inline(payload) = &body
                {
                    capture_transfer(
                        capture,
                        &mut self.captured_bytes,
                        index as u8,
                        delivery,
                        stamp,
                        payload,
                    );
                }
            }
            if let Some(outputs) = &self.public_outputs
                && let Some(capture) = &mut self.port_capture
                && let Body::Inline(payload) = &body
                && delivery.kind() != Kind::Command
            {
                for (id, _, _) in outputs
                    .iter()
                    .filter(|(_, source, endpoint)| *source == slot && endpoint == path)
                {
                    capture_transfer(capture, &mut self.captured_bytes, *id, delivery, stamp, payload);
                }
            }
            Ok(())
        }
    }

    fn capture_transfer(
        capture: &mut LocalPortCapture,
        bytes: &mut usize,
        link: u8,
        delivery: Delivery,
        stamp: Stamp,
        payload: &[u8],
    ) {
        if capture.transfers.len() == MAX_CAPTURED_TRANSFERS
            || *bytes + payload.len() > MAX_CAPTURED_BYTES
        {
            capture.omitted = capture.omitted.saturating_add(1);
            return;
        }
        *bytes += payload.len();
        capture.transfers.push(LocalPortTransfer {
            link,
            delivery,
            stamp,
            payload: payload.to_vec(),
        });
    }

    #[derive(Clone)]
    pub(super) struct Network(Rc<RefCell<Bus>>);
    impl Network {
        pub(super) fn observe_public_outputs(&self, outputs: Vec<(u8, usize, String)>) {
            self.0.borrow_mut().public_outputs = Some(outputs);
        }

        pub(super) fn new(
            links: &[(Endpoint, Endpoint)],
            readers: &[(Endpoint, &'static str)],
            writers: &[Endpoint],
        ) -> Self {
            Self(Rc::new(RefCell::new(Bus {
                now: 0,
                epoch: None,
                camera_frames: Vec::new(),
                local_links: links.len(),
                public_outputs: None,
                port_capture: None,
                captured_bytes: 0,
                links: links
                    .iter()
                    .map(|&(from, to)| Link {
                        from: Some((from.0, from.1.into())),
                        target: Target::Input {
                            slot: to.0,
                            port: to.1.into(),
                            ingress: Ingress::Local,
                        },
                        queue: VecDeque::new(),
                        sequence: 0,
                        delivery: None,
                    })
                    .chain(readers.iter().map(|&(from, reader)| Link {
                        from: Some((from.0, from.1.into())),
                        target: Target::Scenario(reader),
                        queue: VecDeque::new(),
                        sequence: 0,
                        delivery: None,
                    }))
                    .chain(writers.iter().map(|&to| Link {
                        from: None,
                        target: Target::Input {
                            slot: to.0,
                            port: to.1.into(),
                            ingress: Ingress::External,
                        },
                        queue: VecDeque::new(),
                        sequence: 0,
                        delivery: None,
                    }))
                    .collect(),
            })))
        }

        #[allow(dead_code)]
        pub(super) fn expose_live_export<P: Ports>(&self, slot: usize, port: &str) -> Result<(), Error> {
            let endpoint = P::endpoint(port).ok_or(Error::InvalidMetadata)?;
            self.expose_live(slot, port, endpoint)
        }

        #[allow(dead_code)]
        pub(super) fn expose_live_program<P: Ports>(&self, slot: usize) -> Result<(), Error> {
            let Some(fields) = P::PORTS.iter().find_map(|field| match field.contract {
                Contract::Group(children) if field.name == "public" && field.public => Some(children),
                _ => None,
            }) else {
                return Ok(());
            };
            self.expose_live_group(slot, "public", fields)
        }

        fn expose_live_group(&self, slot: usize, prefix: &str, fields: &[NamedPort]) -> Result<(), Error> {
            for field in fields.iter().filter(|field| field.public) {
                let path = phoxal::port::field_path(prefix, field.name);
                if !phoxal::port::valid_path(&path) {
                    return Err(Error::InvalidMetadata);
                }
                match field.contract {
                    Contract::Endpoint(endpoint) => self.expose_live(slot, &path, endpoint)?,
                    Contract::Group(children) => self.expose_live_group(slot, &path, children)?,
                }
            }
            Ok(())
        }

        fn expose_live(&self, slot: usize, port: &str, endpoint: phoxal::port::Endpoint) -> Result<(), Error> {
            if matches!(endpoint.payload, phoxal::payload::Schema::Camera { .. }) {
                return Ok(());
            }
            match (endpoint.direction, endpoint.kind) {
                (Direction::Input, Kind::Command) => match self.expose_command(slot, port) {
                    Err(Error::Authority) => Ok(()), // Local producers retain exclusive ownership.
                    result => result,
                },
                (Direction::Output, Kind::State | Kind::Event) => {
                    let mut bus = self.0.borrow_mut();
                    if bus.links.iter().any(|link| {
                        link.originates_at(slot, port) && matches!(link.target, Target::LiveObservation)
                    }) {
                        return Ok(());
                    }
                    if bus.links.len() >= 256 {
                        return Err(Error::Capacity);
                    }
                    bus.links.push(Link {
                        from: Some((slot, port.into())),
                        target: Target::LiveObservation,
                        queue: VecDeque::new(),
                        sequence: 0,
                        delivery: None,
                    });
                    Ok(())
                }
                _ => Ok(()),
            }
        }

        pub(super) fn bind(&self, slot: usize) -> Bound {
            Bound {
                slot,
                network: self.clone(),
                allowed_ports: None,
            }
        }

        #[allow(dead_code)]
        pub(super) fn expose_command(&self, slot: usize, port: &str) -> Result<(), Error> {
            let mut bus = self.0.borrow_mut();
            if bus.links.iter().any(|link| link.feeds(slot, port)) {
                return Err(Error::Authority);
            }
            if bus.links.len() >= 256 {
                return Err(Error::Capacity);
            }
            bus.links.push(Link {
                from: None,
                target: Target::Input {
                    slot,
                    port: port.into(),
                    ingress: Ingress::External,
                },
                queue: VecDeque::new(),
                sequence: 0,
                delivery: None,
            });
            Ok(())
        }

        pub(super) fn clock(&self, entry: BoxedEntry) -> BoxedEntry {
            Box::new(Clocked {
                entry,
                network: self.clone(),
                sequence: 0,
            })
        }
    }

    struct Clocked {
        entry: BoxedEntry,
        network: Network,
        sequence: u64,
    }
    impl Entry for Clocked {
        fn invoke(&mut self, request: &Request) -> Outcome {
            if request.sequence <= self.sequence {
                return Outcome::Fault(Error::Replay);
            }
            self.sequence = request.sequence;
            {
                let mut bus = self.network.0.borrow_mut();
                if request.time_ns < bus.now {
                    return Outcome::Fault(Error::Replay);
                }
                if request.action != driver::Action::Describe {
                    let epoch = Epoch {
                        run: request.run_generation,
                        host: Some(request.host_generation),
                    };
                    if *bus.epoch.get_or_insert(epoch) != epoch {
                        return Outcome::Fault(Error::StaleGeneration);
                    }
                    bus.now = request.time_ns;
                }
                bus.port_capture = request.capture_ports.then(LocalPortCapture::default);
                bus.captured_bytes = 0;
            }
            let mut outcome = self.entry.invoke(request);
            if let Outcome::Applied(effects) = &mut outcome {
                effects.port_capture = self.network.0.borrow_mut().port_capture.take();
            }
            outcome
        }
    }

    impl Bus {
        fn reserve_camera(&mut self, pixels: usize) -> bool {
            for link in &mut self.links {
                link.discard_old_camera_frames(self.now);
            }
            self.camera_frames
                .retain(|(frame, _)| frame.strong_count() != 0);
            let retained: usize = self.camera_frames.iter().map(|(_, pixels)| pixels).sum();
            retained + pixels <= MAX_RETAINED_CAMERA_PIXELS
        }
    }

    #[derive(Clone)]
    pub(super) struct Bound {
        slot: usize,
        network: Network,
        allowed_ports: Option<&'static [&'static str]>,
    }
    impl Bound {
        // Only wrappers with a custom simulation mapping restrict the provider's ports.
        #[allow(dead_code)]
        pub(super) fn restrict(&self, ports: &'static [&'static str]) -> Self {
            Self {
                allowed_ports: Some(ports),
                ..self.clone()
            }
        }

        fn authorize(&self, path: &str) -> Result<(), Error> {
            if self.allowed_ports.is_none_or(|ports| ports.contains(&path)) {
                Ok(())
            } else {
                Err(Error::Authority)
            }
        }

        fn new_publications(&self, port: &str, previous: &mut u64) -> Vec<u64> {
            let bus = self.network.0.borrow();
            let Some(link) = bus.links.iter().find(|link| link.feeds(self.slot, port)) else {
                return Vec::new();
            };
            let mut sequences = Vec::new();
            for item in link.visible(bus.now) {
                if item.sequence > *previous {
                    *previous = item.sequence;
                    sequences.push(item.sequence);
                }
            }
            sequences
        }

        fn has_publication(&self, port: &str, sequence: u64) -> bool {
            let bus = self.network.0.borrow();
            bus.links
                .iter()
                .find(|link| link.feeds(self.slot, port))
                .is_some_and(|link| link.visible(bus.now).any(|item| item.sequence == sequence))
        }

        pub(super) fn stage_external<P: Bind + Ports>(&self, command: &WireCommand) -> Result<(), Error> {
            let mut bus = self.network.0.borrow_mut();
            let now = bus.now;
            command
                .stamp
                .admit(now, bus.epoch.ok_or(Error::Unavailable)?)?;
            let delivery = command.delivery();
            let link = bus
                .links
                .iter_mut()
                .find(|link| link.accepts(self.slot, &command.path, Ingress::External))
                .ok_or(Error::Authority)?;
            if P::endpoint(&command.path).and_then(|endpoint| endpoint.command_delivery) != Some(delivery) {
                return Err(Error::InvalidFrame);
            }
            P::validate_command(&command.path, &command.payload)?;
            link.reserve(delivery, now)?;
            link.push(
                delivery,
                Message {
                    body: Body::Inline(command.payload.clone()),
                    stamp: command.stamp,
                },
                now,
            );
            Ok(())
        }

        pub(super) fn read_external<P: Ports>(
            &self,
            request: &PortRead,
        ) -> Result<Option<PortSample>, Error> {
            let mut bus = self.network.0.borrow_mut();
            let now = bus.now;
            let link = bus
                .links
                .iter_mut()
                .find(|link| {
                    let reader = match link.target {
                        Target::Scenario(reader) => reader == request.reader,
                        Target::LiveObservation => request.reader == "studio",
                        Target::Input { .. } => false,
                    };
                    reader && link.originates_at(self.slot, &request.path)
                })
                .ok_or(Error::Authority)?;
            let port = P::endpoint(&request.path).ok_or(Error::Unavailable)?;
            if port.direction != Direction::Output || port.kind != request.kind.port_kind() {
                return Err(Error::InvalidMetadata);
            }
            let delivery = match request.kind {
                ReadKind::State => Delivery::State,
                ReadKind::Event => Delivery::Event,
            };
            link.read(delivery, now)?
                .map(|message| {
                    message.inline().map(|packet| PortSample {
                        stamp: packet.stamp,
                        payload: packet.payload,
                    })
                })
                .transpose()
        }
    }

    impl Bindings for Bound {
        fn send(
            &self,
            path: &str,
            delivery: Delivery,
            payload: Vec<u8>,
            lifetime: Lifetime,
        ) -> Result<(), Error> {
            self.authorize(path)?;
            if payload.len() > MAX_PACKET_BYTES {
                return Err(Error::Capacity);
            }
            self.network.0.borrow_mut().publish(
                self.slot,
                path,
                delivery,
                Body::Inline(payload),
                lifetime,
            )
        }

        fn receive(&self, path: &str, delivery: Delivery) -> Result<Option<Packet>, Error> {
            self.authorize(path)?;
            let mut bus = self.network.0.borrow_mut();
            let now = bus.now;
            let Some(link) = bus
                .links
                .iter_mut()
                .find(|link| link.feeds(self.slot, path))
            else {
                return Ok(None);
            };
            link.read(delivery, now)?.map(Message::inline).transpose()
        }

        fn send_camera(
            &self,
            path: &str,
            frame: CameraFrame,
            lifetime: Lifetime,
        ) -> Result<(), Error> {
            self.authorize(path)?;
            if !frame.valid() {
                return Err(Error::InvalidFrame);
            }
            let mut bus = self.network.0.borrow_mut();
            if bus.links.iter().any(|link| {
                link.originates_at(self.slot, path) && matches!(link.target, Target::Scenario(_))
            }) {
                return Err(Error::Authority);
            }
            let pixels = frame.pixel_count();
            if !bus.reserve_camera(pixels) {
                return Ok(());
            }
            let frame = Rc::new(frame);
            bus.publish(
                self.slot,
                path,
                Delivery::State,
                Body::Camera(frame.clone()),
                lifetime,
            )?;
            bus.camera_frames.push((Rc::downgrade(&frame), pixels));
            Ok(())
        }

        fn receive_camera(&self, path: &str) -> Result<Option<CameraPacket>, Error> {
            self.authorize(path)?;
            let mut bus = self.network.0.borrow_mut();
            let now = bus.now;
            let Some(link) = bus
                .links
                .iter_mut()
                .find(|link| link.feeds(self.slot, path))
            else {
                return Ok(None);
            };
            link.read(Delivery::State, now)?
                .map(|message| match message.body {
                    Body::Camera(frame) => Ok(CameraPacket {
                        frame: (*frame).clone(),
                        stamp: message.stamp,
                    }),
                    Body::Inline(_) => Err(Error::InvalidFrame),
                })
                .transpose()
        }
    }

    struct Callback {
        name: &'static str,
        admitted: Duration,
        input: Option<(&'static str, u64)>,
    }

    struct Notify(AtomicBool);

    impl Wake for Notify {
        fn wake(self: Arc<Self>) {
            self.wake_by_ref();
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.0.store(true, Ordering::Release);
        }
    }

    type CallbackFuture<B> = Pin<Box<dyn Future<Output = (B, Result<(), Error>)>>>;

    struct InFlight<B> {
        callback: Callback,
        ready: Arc<Notify>,
        future: CallbackFuture<B>,
    }

    struct Scheduled<B> {
        behavior: Option<B>,
        previous: Duration,
        queued: VecDeque<Callback>,
        input_sequences: Vec<u64>,
        active: Option<InFlight<B>>,
        bindings: Bound,
    }

    impl<B: Behavior + 'static> Scheduled<B> {
        fn enqueue(&mut self, callback: Callback) -> Result<(), Error> {
            if self.queued.len() >= MAX_QUEUED_CALLBACKS {
                return Err(Error::Capacity);
            }
            self.queued.push_back(callback);
            Ok(())
        }

        fn poll_callbacks(&mut self, now: Duration) -> Result<(), Error> {
            loop {
                if self.active.is_none() {
                    let Some(callback) = self.queued.pop_front() else {
                        return Ok(());
                    };
                    if callback.input.is_some_and(|(port, sequence)| {
                        !self.bindings.has_publication(port, sequence)
                    }) {
                        continue;
                    }
                    let name = callback.name;
                    let logical = LogicalContext::at(now);
                    let mut behavior = self.behavior.take().ok_or(Error::Unavailable)?;
                    self.active = Some(InFlight {
                        callback,
                        ready: Arc::new(Notify(AtomicBool::new(true))),
                        future: Box::pin(async move {
                            let result = behavior.invoke(name, &logical).await;
                            (behavior, result)
                        }),
                    });
                }
                let active = self.active.as_mut().expect("callback selected above");
                if now.saturating_sub(active.callback.admitted) >= CALLBACK_DEADLINE {
                    return Err(Error::Expired);
                }
                if !active.ready.0.swap(false, Ordering::AcqRel) {
                    return Ok(());
                }
                let waker = Waker::from(Arc::clone(&active.ready));
                // A self-wake schedules the next boundary instead of spinning here.
                match active
                    .future
                    .as_mut()
                    .poll(&mut TaskContext::from_waker(&waker))
                {
                    Poll::Pending => return Ok(()),
                    Poll::Ready((behavior, result)) => {
                        self.active = None;
                        self.behavior = Some(behavior);
                        result?;
                    }
                }
            }
        }
    }

    impl<B> Default for Scheduled<B> {
        fn default() -> Self {
            Self {
                behavior: None,
                previous: Duration::ZERO,
                queued: VecDeque::new(),
                input_sequences: Vec::new(),
                active: None,
                bindings: Network::new(&[], &[], &[]).bind(0),
            }
        }
    }
    impl<B> Api for Scheduled<B> {}
    impl<B: Behavior + 'static> Driver for Scheduled<B>
    where
        B::Ports: Bind,
    {
        fn read_port(&mut self, request: &PortRead) -> Result<Option<PortSample>, Error> {
            self.bindings.read_external::<B::Ports>(request)
        }

        fn stage_port(&mut self, command: &WireCommand) -> Result<(), Error> {
            self.bindings.stage_external::<B::Ports>(command)
        }

        fn tick(&mut self, context: &mut Context<'_>) -> Result<(), Error> {
            let now = Duration::from_nanos(context.now_ns());
            // Superseded State and expired queued commands no longer have a trigger.
            self.queued.retain(|callback| {
                callback
                    .input
                    .is_none_or(|(port, sequence)| self.bindings.has_publication(port, sequence))
            });
            for step in B::STEPS {
                let due = step.due_between(self.previous, now);
                if due > (MAX_QUEUED_CALLBACKS - self.queued.len()) as u128 {
                    return Err(Error::Capacity);
                }
                for _ in 0..due {
                    self.enqueue(Callback {
                        name: step.name,
                        admitted: now,
                        input: None,
                    })?;
                }
            }
            for (index, on) in B::INPUTS.iter().enumerate() {
                let sequences = self
                    .bindings
                    .new_publications(on.port, &mut self.input_sequences[index]);
                for sequence in sequences {
                    self.enqueue(Callback {
                        name: on.name,
                        admitted: now,
                        input: Some((on.port, sequence)),
                    })?;
                }
            }
            self.previous = now;
            self.poll_callbacks(now)
        }
    }

    pub(super) fn behavior<B>(
        revision: [u8; 32],
        bindings: Bound,
        settings: &'static str,
        instance: &'static str,
    ) -> BoxedEntry
    where
        B: Behavior + 'static,
        B::Ports: Bind,
        B::Settings: 'static,
    {
        let settings =
            B::decode_settings(settings).map_err(|error| format!("{instance} settings: {error}"));
        driver::instance_with_settings(revision, settings, move |settings| {
            let previous = Duration::from_nanos(bindings.network.0.borrow().now);
            let ports = B::Ports::bind_path("", bindings.clone());
            let value = B::construct(ports, settings)
                .map_err(|error| format!("{instance} constructor: {error:?}"))?;
            Ok(Scheduled {
                behavior: Some(value),
                previous,
                queued: VecDeque::new(),
                input_sequences: self::alloc::vec![0; B::INPUTS.len()],
                active: None,
                bindings,
            })
        })
    }
}
