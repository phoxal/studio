//! Resolve declared APT packages in the selected Cargo dependency graph.

use crate::runtime::native::linux_vm::apt;
use serde_json::{Map, Value};

use super::linux_environment::Profile;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct Packages {
    pub(super) builder: BTreeMap<String, apt::Requirement>,
    pub(super) target_build: BTreeMap<String, apt::Requirement>,
    pub(super) runtime: BTreeMap<String, apt::Requirement>,
}

impl Packages {
    pub(super) fn native_build(mut self) -> Result<BTreeMap<String, apt::Requirement>, String> {
        for requirement in self.target_build.into_values() {
            merge(
                &mut self.builder,
                "Selected Cargo packages",
                "build",
                requirement,
            )?;
        }
        Ok(self.builder)
    }

    pub(super) fn for_simulation_sysroot(mut self) -> Result<Self, String> {
        // The Pi build and simulation runtime use the same mounted target disk.
        for requirement in std::mem::take(&mut self.runtime).into_values() {
            merge(
                &mut self.target_build,
                "Selected Cargo packages",
                "sysroot",
                requirement,
            )?;
        }
        Ok(self)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Compilation {
    Host,
    Target,
}

pub(super) fn selected_packages(metadata: &Value, profile: Profile) -> Result<Packages, String> {
    let nodes: BTreeMap<_, _> = metadata["resolve"]["nodes"]
        .as_array()
        .ok_or("Cargo metadata did not include the selected Linux dependency graph")?
        .iter()
        .filter_map(|node| Some((node["id"].as_str()?, node["deps"].as_array()?)))
        .collect();
    let packages = metadata["packages"]
        .as_array()
        .ok_or("Cargo metadata missing packages")?;
    let proc_macros = packages
        .iter()
        .filter_map(|package| {
            let is_macro = package["targets"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|target| {
                    target["kind"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|kind| kind == "proc-macro")
                });
            package["id"].as_str().filter(|_| is_macro)
        })
        .collect::<BTreeSet<_>>();
    let mut active = BTreeSet::new();
    let mut pending = vec![(
        metadata["resolve"]["root"]
            .as_str()
            .ok_or("Cargo metadata did not identify the selected wrapper")?,
        Compilation::Target,
    )];
    while let Some((id, compilation)) = pending.pop() {
        if active.insert((id, compilation)) {
            let dependencies = nodes
                .get(id)
                .ok_or("Cargo metadata is missing a selected dependency")?;
            for dependency in *dependencies {
                let package = dependency["pkg"]
                    .as_str()
                    .ok_or("Cargo metadata is missing a dependency package")?;
                let kinds = dependency["dep_kinds"]
                    .as_array()
                    .ok_or("Cargo metadata is missing dependency kinds")?;
                for kind in kinds {
                    let child = match kind.get("kind") {
                        Some(Value::Null) if proc_macros.contains(package) => Compilation::Host,
                        Some(Value::Null) => compilation,
                        Some(kind) if kind == "build" => Compilation::Host,
                        Some(kind) if kind == "dev" => continue,
                        _ => {
                            return Err("Cargo metadata contains an invalid dependency kind".into());
                        }
                    };
                    pending.push((package, child));
                }
            }
        }
    }
    let mut result = Packages::default();
    for package in packages {
        let Some(id) = package["id"].as_str() else {
            continue;
        };
        let host = active.contains(&(id, Compilation::Host));
        let target = active.contains(&(id, Compilation::Target));
        if !host && !target {
            continue;
        }
        let Some(declared) = package["metadata"]["phoxal"]["requirements"].get("apt") else {
            continue;
        };
        let path = package["manifest_path"].as_str().unwrap_or("Cargo.toml");
        let table = declared
            .as_object()
            .ok_or_else(|| format!("{path}: requirements.apt must be a table"))?;
        add_table(&mut result, path, table, None, host, target)?;
        if let Some(declared) = table.get("target") {
            let targets = declared
                .as_object()
                .ok_or_else(|| format!("{path}: requirements.apt.target must be a table"))?;
            for (environment, requirements) in targets {
                if ![Profile::Virtual, Profile::JetsonCpu, Profile::RaspberryPi]
                    .into_iter()
                    .any(|supported| supported.apt_environment() == environment)
                {
                    return Err(format!("{path}: unknown APT environment {environment:?}."));
                }
                let requirements = requirements.as_object().ok_or_else(|| {
                    format!("{path}: requirements.apt.target.{environment} must be a table")
                })?;
                // Build dependencies and procedural macros execute on the shared Ubuntu builder.
                add_table(
                    &mut result,
                    path,
                    requirements,
                    Some(environment),
                    host && environment == Profile::Virtual.apt_environment(),
                    target && environment == profile.apt_environment(),
                )?;
            }
        }
    }
    Ok(result)
}

fn add_table(
    result: &mut Packages,
    path: &str,
    table: &Map<String, Value>,
    environment: Option<&str>,
    host: bool,
    target: bool,
) -> Result<(), String> {
    let name = match environment {
        Some(environment) => format!("requirements.apt.target.{environment}"),
        None => "requirements.apt".into(),
    };
    for (phase, entries) in table {
        let (builder, target_build, runtime) = match phase.as_str() {
            "target" if environment.is_none() => continue,
            "builder" if environment.is_none() => (true, false, false),
            "build" => (host, target, false),
            "runtime" => (host, false, target),
            _ => {
                return Err(format!(
                    "{path}: unknown APT requirements phase {name}.{phase}."
                ));
            }
        };
        let entries = entries.as_array().ok_or_else(|| {
            format!("{path}: {name}.{phase} must be an array of package selectors")
        })?;
        for entry in entries {
            let input = entry
                .as_str()
                .ok_or_else(|| format!("{path}: {name}.{phase} selectors must be strings"))?;
            let requirement: apt::Requirement = input
                .parse()
                .map_err(|error| format!("{path}: {name}.{phase} selector {input:?}: {error}"))?;
            if builder {
                merge(&mut result.builder, path, "builder", requirement.clone())?;
            }
            if target_build {
                merge(
                    &mut result.target_build,
                    path,
                    "target build",
                    requirement.clone(),
                )?;
            }
            if runtime {
                merge(&mut result.runtime, path, "runtime", requirement)?;
            }
        }
    }
    Ok(())
}

pub(super) fn merge(
    packages: &mut BTreeMap<String, apt::Requirement>,
    path: &str,
    phase: &str,
    requirement: apt::Requirement,
) -> Result<(), String> {
    if let Some(previous) = packages.get(&requirement.name)
        && let Some(version) = &previous.version
    {
        if requirement
            .version
            .as_ref()
            .is_some_and(|requested| requested != version)
        {
            return Err(format!(
                "{path}: conflicting APT {phase} selectors {previous} and {requirement}"
            ));
        }
        return Ok(());
    }
    packages.insert(requirement.name.clone(), requirement);
    if packages.len() > apt::MAX_PACKAGES {
        return Err(format!("{path}: too many APT {phase} requirements"));
    }
    Ok(())
}
