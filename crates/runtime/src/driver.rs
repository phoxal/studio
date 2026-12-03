//! Admit bounded Driver replies from the native control channel.
use phoxal::driver::{Action, Outcome, Reply, Request, decode_reply};

use crate::error::{Error, Result, module_error};

pub(crate) fn checked_reply(bytes: &[u8], request: &Request) -> Result<Reply> {
    let reply =
        decode_reply(bytes).map_err(|_| module_error("Malformed workbench callback reply"))?;
    if !reply.matches(request) {
        return Err(module_error(
            "Callback identity does not match the captured invocation",
        ));
    }
    match (&request.action, &reply.outcome) {
        (Action::Describe | Action::Boot { .. }, Outcome::SetupFailed(message)) => {
            Err(Error::Trap(message.clone()))
        }
        (_, Outcome::Fault(error)) => {
            Err(Error::Trap(format!("Driver callback failed: {error:?}")))
        }
        (Action::PortRead(read), Outcome::PortRead(Ok(Some(sample)))) => {
            sample
                .validate_kind(read.kind)
                .map_err(|_| module_error("Invalid port sample lifetime"))?;
            Ok(reply)
        }
        (Action::Describe, Outcome::Metadata(_))
        | (Action::PortCommand(_), Outcome::PortCommand(_))
        | (Action::PortRead(_), Outcome::PortRead(_))
        | (Action::Query { .. }, Outcome::Rejected(_))
        | (Action::Boot { .. } | Action::Tick, Outcome::Applied(_)) => Ok(reply),
        (Action::Query { id }, Outcome::Value { id: returned, .. }) if id == returned => Ok(reply),
        _ => Err(module_error(
            "Callback outcome does not match the invocation",
        )),
    }
}
