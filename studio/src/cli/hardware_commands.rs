//! Wire the CLI's bounded JSON lines to the active supervisor.

use std::{
    io::{BufRead, Read, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use phoxal_host::management::hardware::{
    self, COMMAND_INPUT_LIMIT, CommandInput, CommandReceipt, ControllerCommand,
};

use super::HardwareEndpoint;

pub(super) async fn supervise(
    endpoint: &HardwareEndpoint,
    test: &str,
    duration: u64,
) -> Result<bool, String> {
    let (send, commands) = tokio::sync::mpsc::channel(8);
    let rejected = Arc::new(AtomicBool::new(false));
    let failures = Arc::clone(&rejected);
    std::thread::Builder::new()
        .name("phoxal-controller-input".into())
        .spawn(move || {
            if let Err(error) = read_commands(send, &failures) {
                failures.store(true, Ordering::Release);
                let _ = writeln!(std::io::stderr(), "{error}");
            }
        })
        .map_err(|error| format!("Cannot read Controller commands: {error}"))?;

    let status = hardware::supervise_with_commands(
        &endpoint.enrollment,
        endpoint.address,
        test,
        duration,
        commands,
        || false,
        |receipt| {
            if !matches!(receipt, CommandReceipt::Staged { .. }) {
                rejected.store(true, Ordering::Release);
            }
            write_line(&receipt)
        },
    )
    .await?;
    let faulted = status
        .run
        .as_ref()
        .is_some_and(|run| matches!(run.state, hardware::HardwareState::Faulted { .. }));
    write_line(&status)?;
    Ok(!faulted && !rejected.load(Ordering::Acquire))
}

fn read_commands(
    send: tokio::sync::mpsc::Sender<CommandInput>,
    failures: &AtomicBool,
) -> Result<(), String> {
    let mut input = std::io::stdin().lock();
    let mut line = Vec::new();
    loop {
        line.clear();
        let count = input
            .by_ref()
            .take((COMMAND_INPUT_LIMIT + 1) as u64)
            .read_until(b'\n', &mut line)
            .map_err(|error| format!("Cannot read the Controller command: {error}"))?;
        if count == 0 {
            return Ok(());
        }
        if count > COMMAND_INPUT_LIMIT {
            return Err("The Controller input line exceeds its byte limit.".into());
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let Ok(command) = serde_json::from_slice::<ControllerCommand>(&line) else {
            failures.store(true, Ordering::Release);
            let _ = writeln!(
                std::io::stderr(),
                "Invalid Controller command JSON. Supply id, port, mode, ttl_ms and value."
            );
            continue;
        };
        let id = command.id;
        match CommandInput::new(command) {
            Ok(command) => {
                if send.blocking_send(command).is_err() {
                    return Ok(());
                }
            }
            Err(error) => {
                failures.store(true, Ordering::Release);
                write_line(&CommandReceipt::rejected(id, error))?;
            }
        }
    }
}

fn write_line(value: &impl serde::Serialize) -> Result<(), String> {
    let mut output = std::io::stdout().lock();
    serde_json::to_writer(&mut output, value).map_err(|error| error.to_string())?;
    writeln!(output)
        .and_then(|()| output.flush())
        .map_err(|error| error.to_string())
}
