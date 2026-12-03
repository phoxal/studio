//! The Run supervisor can revoke native Host I/O while a simulation boundary is blocked.
use crate::runtime::native::RunInterrupt;
mod transport;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, SyncSender},
    },
    thread::{self, JoinHandle},
};
use transport::Transport;

#[derive(Clone)]
struct Active {
    epoch: u64,
    interrupt: RunInterrupt,
}

#[derive(Clone)]
pub(super) struct Link {
    active: Arc<Mutex<Option<Active>>>,
    notify: SyncSender<()>,
}

impl Link {
    pub(super) fn bind(&self, epoch: u64, interrupt: RunInterrupt) {
        *self
            .active
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(Active { epoch, interrupt });
        self.wake();
    }

    fn wake(&self) {
        // A single notification covers all requests currently visible in the epoch.
        let _ = self.notify.try_send(());
    }
}

pub(super) struct Management {
    link: Option<Link>,
    thread: Option<JoinHandle<()>>,
    #[cfg(test)]
    delivered: Arc<AtomicU64>,
}

impl Management {
    pub(super) fn start(requested: Arc<AtomicU64>) -> Self {
        let active = Arc::new(Mutex::new(None::<Active>));
        let observed = active.clone();
        let (notify, receive) = mpsc::sync_channel(1);
        #[cfg(test)]
        let delivered = Arc::new(AtomicU64::new(0));
        #[cfg(test)]
        let evidence = delivered.clone();
        let thread = thread::spawn(move || {
            let mut transport = None;
            while receive.recv().is_ok() {
                let active = observed
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .clone();
                let Some(active) = active else {
                    continue;
                };
                if !active.interrupt.has_hosts() {
                    if requested.load(Ordering::Acquire) > active.epoch {
                        active.interrupt.interrupt();
                    }
                    continue;
                }
                let session = match &mut transport {
                    Some(session) => Ok(session),
                    None => Transport::open("phoxal/run/management/stop")
                        .map(|session| transport.insert(session)),
                };
                let epoch = requested.load(Ordering::Acquire);
                if epoch <= active.epoch {
                    continue;
                }
                match session.and_then(|session| session.deliver_stop(epoch)) {
                    Ok(()) => {
                        #[cfg(test)]
                        evidence.store(epoch, Ordering::Release);
                    }
                    Err(error) => {
                        tracing::warn!(%error, "Run Stop used local interruption after a management transport failure");
                        transport = None;
                    }
                }
                // The already accepted Stop must revoke authority even if the local session failed.
                active.interrupt.interrupt();
            }
        });
        Self {
            link: Some(Link { active, notify }),
            thread: Some(thread),
            #[cfg(test)]
            delivered,
        }
    }

    pub(super) fn link(&self) -> &Link {
        self.link.as_ref().expect("running management supervisor")
    }

    pub(super) fn stop(&self) {
        self.link().wake();
    }

    #[cfg(test)]
    pub(super) fn delivered(&self) -> u64 {
        self.delivered.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(super) fn tracks_hosts(&self) -> bool {
        self.link()
            .active
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|active| active.interrupt.has_hosts())
    }
}

impl Drop for Management {
    fn drop(&mut self) {
        self.link = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
