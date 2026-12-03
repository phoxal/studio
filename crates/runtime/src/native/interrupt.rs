//! Close native Host I/O from the Run supervisor while the simulation thread owns the child.
use super::Host;
use std::{
    io,
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, Default)]
pub struct RunInterrupt {
    inner: Arc<RunSockets>,
}

#[derive(Default)]
struct RunSockets {
    stopped: AtomicBool,
    hosts: Mutex<Vec<Weak<HostSockets>>>,
}

impl RunInterrupt {
    pub fn track(&self, host: &Host) {
        let mut hosts = self
            .inner
            .hosts
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if self.is_interrupted() {
            host.interrupt.interrupt();
        } else {
            hosts.retain(|host| host.strong_count() != 0);
            hosts.push(Arc::downgrade(&host.interrupt));
        }
    }

    pub fn has_hosts(&self) -> bool {
        self.inner
            .hosts
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .iter()
            .any(|host| host.strong_count() != 0)
    }

    pub fn interrupt(&self) {
        self.inner.stopped.store(true, Ordering::Release);
        let mut hosts = self
            .inner
            .hosts
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        for host in hosts.drain(..).filter_map(|host| host.upgrade()) {
            host.interrupt();
        }
    }

    pub fn is_interrupted(&self) -> bool {
        self.inner.stopped.load(Ordering::Acquire)
    }
}

pub(super) struct HostSockets {
    stopped: AtomicBool,
    sockets: Mutex<Sockets>,
}

struct Sockets {
    control: Option<UnixStream>,
    bulk: Option<UnixStream>,
}

impl HostSockets {
    pub(super) fn new(control: &UnixStream) -> io::Result<Self> {
        Ok(Self {
            stopped: AtomicBool::new(false),
            sockets: Mutex::new(Sockets {
                control: Some(control.try_clone()?),
                bulk: None,
            }),
        })
    }

    pub(super) fn check(&self) -> io::Result<()> {
        if self.stopped.load(Ordering::Acquire) {
            Err(io::ErrorKind::Interrupted.into())
        } else {
            Ok(())
        }
    }

    pub(super) fn attach_bulk(&self, bulk: &UnixStream) -> io::Result<()> {
        let mut sockets = self
            .sockets
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.check()?;
        sockets.bulk = Some(bulk.try_clone()?);
        Ok(())
    }

    fn interrupt(&self) {
        self.stopped.store(true, Ordering::Release);
        let sockets = self
            .sockets
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        for endpoint in [sockets.control.as_ref(), sockets.bulk.as_ref()]
            .into_iter()
            .flatten()
        {
            let _ = endpoint.shutdown(Shutdown::Both);
        }
    }

    pub(super) fn close(&self) {
        let mut sockets = self
            .sockets
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        sockets.control = None;
        sockets.bulk = None;
    }
}
