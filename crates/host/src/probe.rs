//! Bounded stdout capture for the fixed Linux package probes.

use std::{
    io::{self, Read as _},
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

pub(super) fn query(
    program: &str,
    arguments: &[&str],
    limit: usize,
    deadline: Instant,
) -> Result<Vec<u8>, String> {
    let run = || -> io::Result<Vec<u8>> {
        remaining(deadline)?;
        let mut child = Command::new(program)
            .env_clear()
            .env("LC_ALL", "C")
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let (bytes, status) = thread::scope(|threads| {
            let result = (|| -> io::Result<(Vec<u8>, ExitStatus)> {
                let stdout = child.stdout.take().expect("piped inventory output");
                let (writer, reader) = mpsc::sync_channel(1);
                thread::Builder::new().spawn_scoped(threads, move || {
                    let _ = writer.send(read_bounded(stdout, limit));
                })?;
                let bytes =
                    reader
                        .recv_timeout(remaining(deadline)?)
                        .map_err(|error| match error {
                            RecvTimeoutError::Timeout => timed_out(),
                            RecvTimeoutError::Disconnected => {
                                io::Error::other("probe output reader exited")
                            }
                        })??;
                Ok((bytes, wait(&mut child, deadline)?))
            })();
            if result.is_err() {
                // The fixed package commands own their stdout. Closing it also frees the reader.
                let _ = child.kill();
                let _ = child.wait();
            }
            result
        })?;
        if !status.success() {
            return Err(io::Error::other(format!("exited with {status}")));
        }
        Ok(bytes)
    };
    run().map_err(|error| format!("Could not query local package data with {program}: {error}"))
}

pub(super) fn read_bounded(reader: impl io::Read, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::Error::other("output exceeds its byte limit"));
    }
    Ok(bytes)
}

pub(super) fn wait(child: &mut Child, deadline: Instant) -> io::Result<ExitStatus> {
    loop {
        let remaining = remaining(deadline)?;
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        thread::sleep(remaining.min(Duration::from_millis(5)));
    }
}

fn remaining(deadline: Instant) -> io::Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .ok_or_else(timed_out)
}

fn timed_out() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "Host probe deadline exceeded")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_probe_captures_stdout_and_ends_excess_work() {
        let deadline = || Instant::now() + Duration::from_secs(2);
        assert_eq!(
            query("/usr/bin/printf", &["armhf\n"], 64, deadline()).unwrap(),
            b"armhf\n"
        );
        let overflow = query("/usr/bin/yes", &[], 64, deadline()).unwrap_err();
        assert!(overflow.contains("byte limit"), "{overflow}");

        let started = Instant::now();
        let stalled = query(
            "/bin/sleep",
            &["10"],
            64,
            started + Duration::from_millis(50),
        )
        .unwrap_err();
        assert!(stalled.contains("deadline exceeded"), "{stalled}");
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
