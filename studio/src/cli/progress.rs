//! Plain stderr progress for commands that produce machine-readable results.
use std::{
    borrow::Cow,
    io::{self, Write},
    sync::{Arc, Mutex, mpsc},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const HEARTBEAT: Duration = Duration::from_secs(3);

pub(super) struct Progress {
    phase: Arc<Mutex<Phase>>,
    stop: mpsc::Sender<()>,
    reporter: Option<JoinHandle<()>>,
}

struct Phase {
    label: Cow<'static, str>,
    started: Instant,
    reported: Instant,
}

impl Phase {
    fn heartbeat(&mut self, now: Instant, output: &mut impl Write) {
        if now.duration_since(self.reported) >= HEARTBEAT {
            let elapsed = now.duration_since(self.started).as_secs();
            let _ = writeln!(output, "{} ({elapsed}s elapsed)", self.label);
            self.reported = now;
        }
    }
}

impl Progress {
    pub(super) fn start(label: impl Into<Cow<'static, str>>) -> Result<Self, String> {
        let label = label.into();
        let now = Instant::now();
        let _ = writeln!(io::stderr().lock(), "{label}");
        let phase = Arc::new(Mutex::new(Phase {
            label,
            started: now,
            reported: now,
        }));
        let (stop, finished) = mpsc::channel();
        let active = Arc::clone(&phase);
        let reporter = thread::Builder::new()
            .name("cli-progress".into())
            .spawn(move || {
                while let Err(mpsc::RecvTimeoutError::Timeout) =
                    finished.recv_timeout(Duration::from_secs(1))
                {
                    if let Ok(mut phase) = active.lock() {
                        phase.heartbeat(Instant::now(), &mut io::stderr().lock());
                    }
                }
            })
            .map_err(|error| format!("Cannot start progress reporting: {error}"))?;
        Ok(Self {
            phase,
            stop,
            reporter: Some(reporter),
        })
    }

    pub(super) fn set(&self, label: impl Into<Cow<'static, str>>) {
        let label = label.into();
        if let Ok(mut phase) = self.phase.lock()
            && phase.label != label
        {
            let now = Instant::now();
            let _ = writeln!(io::stderr().lock(), "{label}");
            *phase = Phase {
                label,
                started: now,
                reported: now,
            };
        }
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(reporter) = self.reporter.take() {
            let _ = reporter.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quiet_phase_reports_elapsed_time_at_bounded_intervals() {
        let started = Instant::now();
        let mut phase = Phase {
            label: "Compiling application…".into(),
            started,
            reported: started,
        };
        let mut output = Vec::new();
        phase.heartbeat(started + Duration::from_secs(2), &mut output);
        assert!(output.is_empty());
        phase.heartbeat(started + Duration::from_secs(3), &mut output);
        phase.heartbeat(started + Duration::from_secs(4), &mut output);
        phase.heartbeat(started + Duration::from_secs(6), &mut output);
        assert_eq!(
            String::from_utf8(output).unwrap(),
            "Compiling application… (3s elapsed)\nCompiling application… (6s elapsed)\n"
        );
    }
}
