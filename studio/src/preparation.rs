//! Replaceable native preparation jobs. Cancellation drops admission, never a current Run.
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

// Desktop installs a wake callback; headless execution has no window dependency.
static WAKE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

pub fn set_wake(wake: impl Fn() + Send + Sync + 'static) {
    let _ = WAKE.set(Box::new(wake));
}
pub(crate) fn wake() {
    if let Some(wake) = WAKE.get() {
        wake();
    }
}

pub(crate) fn check_cancelled(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Preparation cancelled.".into());
    }
    Ok(())
}

pub struct Job<T, E = String> {
    pub cancelled: Arc<AtomicBool>,
    receiver: Mutex<mpsc::Receiver<Result<T, E>>>,
}
impl<T: Send + 'static> Job<T> {
    pub fn spawn(work: impl FnOnce(Arc<AtomicBool>) -> Result<T, String> + Send + 'static) -> Self {
        Self::spawn_with_error(work)
    }
}

impl<T: Send + 'static, E: From<String> + Send + 'static> Job<T, E> {
    pub(crate) fn spawn_with_error(
        work: impl FnOnce(Arc<AtomicBool>) -> Result<T, E> + Send + 'static,
    ) -> Self {
        let cancelled = Arc::new(AtomicBool::new(false));
        let token = cancelled.clone();
        let (sender, receiver) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let result =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(token.clone())))
                    .unwrap_or_else(|_| {
                        Err("Preparation worker failed; the current Run was preserved"
                            .to_owned()
                            .into())
                    });
            if !token.load(Ordering::Acquire) {
                let _ = sender.send(result);
            }
            drop(sender);
            wake();
        });
        Self {
            cancelled,
            receiver: Mutex::new(receiver),
        }
    }
    pub fn poll(&mut self) -> Option<Result<T, E>> {
        match self
            .receiver
            .get_mut()
            .unwrap_or_else(|e| e.into_inner())
            .try_recv()
        {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err("Preparation stopped before admission"
                    .to_owned()
                    .into()))
            }
        }
    }
}
impl<T, E> Drop for Job<T, E> {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}
