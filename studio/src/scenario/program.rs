//! A captured Scenario executable and its private, bounded process per case.
use super::*;
use crate::runtime::native::{Host, RunInterrupt, linux_vm};
use std::time::Duration;

const CALLBACK_TIMEOUT: Duration = Duration::from_millis(200);
#[derive(Clone)]
pub(super) struct Image(Arc<linux_vm::Image>);

impl Image {
    pub(super) fn new(image: linux_vm::Image) -> Self {
        Self(Arc::new(image))
    }

    pub(super) fn start(&self, interrupt: &RunInterrupt) -> Result<Running, String> {
        if interrupt.is_interrupted() {
            return Err("Scenario cancelled before starting its executable.".into());
        }
        let host = self.0.start(&[]).map_err(|error| error.to_string())?;
        interrupt.track(&host);
        Ok(Running::Active {
            host,
            startup_timeout: Some(linux_vm::STARTUP_TIMEOUT),
        })
    }
}

pub(super) enum Running {
    Active {
        host: Host,
        startup_timeout: Option<Duration>,
    },
    Retired,
}

impl Running {
    pub(super) fn call(&mut self, request: &contract::Request) -> Result<contract::Reply, String> {
        match self {
            Self::Active {
                host,
                startup_timeout,
            } => host.call_scenario(request, startup_timeout.take().unwrap_or(CALLBACK_TIMEOUT)),
            Self::Retired => Err(crate::runtime::Error::Retired),
        }
        .map_err(|error| error.to_string())
    }

    pub(super) fn retire(&mut self) {
        *self = Self::Retired;
    }

    #[cfg(test)]
    pub(super) fn retired(&self) -> bool {
        matches!(self, Self::Retired)
    }
}

/// The batch's existing cancellation flag closes a native Scenario callback's blocking socket.
pub(super) fn interruptible<T>(cancelled: &AtomicBool, run: impl FnOnce(&RunInterrupt) -> T) -> T {
    let interrupt = RunInterrupt::default();
    struct Finished<'a> {
        done: &'a AtomicBool,
        watcher: std::thread::Thread,
    }
    impl Drop for Finished<'_> {
        fn drop(&mut self) {
            self.done.store(true, Ordering::Release);
            self.watcher.unpark();
        }
    }
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let watcher = scope.spawn(|| {
            while !done.load(Ordering::Acquire) {
                if cancelled.load(Ordering::Acquire) {
                    interrupt.interrupt();
                    break;
                }
                std::thread::park_timeout(Duration::from_millis(10));
            }
        });
        let _finished = Finished {
            done: &done,
            watcher: watcher.thread().clone(),
        };
        run(&interrupt)
    })
}
