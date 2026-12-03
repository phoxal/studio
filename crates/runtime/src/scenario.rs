//! Admit bounded Scenario replies from the native control channel.
use crate::error::{Error, Result, module_error};
use phoxal::scenario::{self, Action, Outcome, Reply, Request};

pub(crate) fn checked_reply(bytes: &[u8], request: &Request) -> Result<Reply> {
    let reply = scenario::decode_reply(bytes)
        .map_err(|_| module_error("Malformed Scenario callback reply"))?;
    if !reply.matches(request) {
        return Err(module_error("Scenario callback identity mismatch"));
    }
    match (&request.action, &reply.outcome) {
        (Action::Describe, Outcome::Metadata(_)) => {}
        (Action::Step, Outcome::Applied(output)) => output
            .validate()
            .map_err(|_| module_error("Invalid bounded Scenario output"))?,
        (_, Outcome::Fault(error)) => {
            return Err(Error::Trap(format!("Scenario callback failed: {error:?}")));
        }
        _ => return Err(module_error("Scenario callback outcome mismatch")),
    }
    Ok(reply)
}
