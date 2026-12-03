//! Project the exact reachable GPIO Host interfaces from a resolved System.

use phoxal_host::gpio_review::{MAX_CANDIDATES, MAX_REQUIREMENTS, Needed, Request};

use crate::{
    resolution::ResolvedRoot,
    resources::physical,
    source::{InterfaceKind, Kind},
};

/// Prepare a binding review from one System's authored topology.
///
/// The caller decides when to capture the saved source. This projection does not open Cargo
/// packages or local GPIO devices.
pub(crate) fn gpio_requirements(root: &ResolvedRoot) -> Result<Request, String> {
    project_gpio(root, true)
}

pub(super) fn project_gpio(root: &ResolvedRoot, review_only: bool) -> Result<Request, String> {
    root.require_valid()?;
    if root.root().kind() != Kind::System {
        return Err(
            "Choose a saved System or a Project with its own System for GPIO review.".into(),
        );
    }
    let assignments = physical::resolve(root)?;
    let host = root
        .system_host(&[])
        .ok_or("Choose a Computing Host with a supported physical target for GPIO review.")?;
    let first = assignments
        .values()
        .next()
        .ok_or("This System has no authored GPIO Driver requirements to review.")?;
    super::development_target(&first.target)?;

    let mut requirements = Vec::new();
    for (occurrence, assignment) in &assignments {
        if &assignment.host != host || assignment.target != first.target {
            return Err("GPIO review requires one selected physical Computing Host.".into());
        }
        let occurrence: Vec<_> = occurrence.iter().map(ToString::to_string).collect();
        let driver = || occurrence.join("/");
        for binding in &assignment.bindings {
            if binding.kind != InterfaceKind::Gpio {
                if review_only {
                    return Err(format!(
                        "GPIO review requires GPIO-only hardware requirements. {}/{} requires {}.",
                        driver(),
                        binding.requirement,
                        binding.kind.label(),
                    ));
                }
                continue;
            }
            if requirements.len() == MAX_REQUIREMENTS {
                return Err(format!(
                    "A GPIO binding review permits at most {MAX_REQUIREMENTS} requirements."
                ));
            }
            let interfaces: Vec<_> = binding
                .candidates
                .iter()
                .filter(|interface| interface.kind == InterfaceKind::Gpio)
                .take(MAX_CANDIDATES + 1)
                .map(|interface| interface.origin.to_string())
                .collect();
            if interfaces.is_empty() {
                return Err(format!(
                    "Selected physical Host {host} does not reach a GPIO Host interface for {}/{}.",
                    driver(),
                    binding.requirement,
                ));
            }
            if interfaces.len() > MAX_CANDIDATES {
                return Err(format!(
                    "GPIO requirement {}/{} reaches more than {MAX_CANDIDATES} Host interfaces.",
                    driver(),
                    binding.requirement,
                ));
            }
            requirements.push(Needed {
                occurrence: occurrence.clone(),
                requirement: binding.requirement.to_string(),
                interfaces,
            });
        }
    }
    if review_only && requirements.is_empty() {
        return Err("This System has no authored GPIO Driver requirements to review.".into());
    }
    let request = Request {
        schema: 1,
        target: first.target.rust_target.to_string(),
        host: host.to_string(),
        requirements,
    };
    request.validate()?;
    Ok(request)
}
