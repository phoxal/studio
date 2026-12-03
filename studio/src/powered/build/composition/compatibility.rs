//! Compile candidate routes without editing source or starting an application.
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    ops::Range,
    path::Path,
    sync::atomic::AtomicBool,
};

use phoxal::port::Direction;
use serde_json::Value;

use super::{
    super::{CheckedInputs, cargo_metadata_on, resolved_sdk},
    CONTRACTS, CargoOutput, Dependencies, endpoint, generated_package, lease,
    linked_application_manifest, mapped_endpoint, open_contract_builder, rust_field_path,
};
use crate::{
    resolution::ResolvedRoot,
    source::{Kind, PortReference},
};

const BATCH_SIZE: usize = 16;
const KIND: &str = "system_port_compatibility";

/// Keep inputs whose nominal Rust connection witnesses compile, in draft order.
/// An unrelated compilation error leaves the probe unverified.
pub(crate) fn compatible_inputs(
    root: &ResolvedRoot,
    output: &PortReference,
    candidates: &[PortReference],
    needs_fan_out: bool,
    cancel: &AtomicBool,
    progress: &dyn Fn(Option<crate::linux_setup::Stage>),
) -> Result<(Vec<PortReference>, CheckedInputs), String> {
    if candidates.is_empty() {
        return Err("Choose at least one input for the Rust port check.".into());
    }
    root.require_valid()?;
    if root.root().kind() != Kind::System {
        return Err("Check compatible inputs from an open System.".into());
    }
    let occurrence = root
        .occurrences
        .iter()
        .find(|occurrence| occurrence.path.instances.is_empty() && occurrence.source == root.entry)
        .ok_or("The checked System has no resolved root occurrence.")?;
    let mut dependencies = Dependencies {
        packages: BTreeMap::new(),
    };
    let source = endpoint(root, occurrence, output)?;
    if !mapped_endpoint(root, &source, Direction::Output) {
        return Err(format!("{output} needs a mapped Component output."));
    }
    let source_ports = dependencies.ports(root, &source)?;
    let source_field = rust_field_path(&source.port);
    let mut code = CONTRACTS.to_owned();
    if needs_fan_out {
        writeln!(
            code,
            "#[allow(dead_code)]\nfn check_fan_out(from: &{source_ports}) {{\n    require_fan_out(&from{source_field});\n}}"
        )
        .unwrap();
    }
    let mut batches = Vec::new();
    let mut features = toml_edit::Table::new();
    for index in 0..BATCH_SIZE.min(candidates.len()) {
        features.insert(
            &format!("skip_{index}"),
            toml_edit::value(toml_edit::Array::new()),
        );
    }
    for (batch, chunk) in candidates.chunks(BATCH_SIZE).enumerate() {
        let feature = format!("batch_{batch}");
        features.insert(&feature, toml_edit::value(toml_edit::Array::new()));
        let mut spans = Vec::new();
        for (index, candidate) in chunk.iter().enumerate() {
            let target = endpoint(root, occurrence, candidate)?;
            if !mapped_endpoint(root, &target, Direction::Input) {
                return Err(format!("{candidate} needs a mapped Component input."));
            }
            let target_ports = dependencies.ports(root, &target)?;
            let target_field = rust_field_path(&target.port);
            writeln!(
                code,
                "#[cfg(all(feature = {feature:?}, not(feature = \"skip_{index}\")))]\n\
                #[allow(dead_code)]\nfn probe_{batch}_{index}(from: &{source_ports}, to: &{target_ports}) {{"
            )
            .unwrap();
            let start = code.len();
            writeln!(code, "    connect(&from{source_field}, &to{target_field});").unwrap();
            spans.push(start..code.len());
            code.push_str("}\n");
        }
        batches.push((feature, spans));
    }

    let environment = open_contract_builder(cancel, Some(progress))?;
    let _lease = lease(cancel)?;
    let mut manifest = linked_application_manifest(
        KIND,
        dependencies
            .packages
            .iter()
            .map(|(path, (alias, package))| (alias.as_str(), path.as_path(), Some(package))),
        &crate::powered::build::ProgramBindings::for_source(&root.entry),
    )?;
    manifest["dependencies"]["phoxal"]
        .as_table_like_mut()
        .unwrap()
        .remove("features");
    manifest["lib"]["crate-type"] = toml_edit::value(toml_edit::Array::from_iter(["rlib"]));
    manifest["features"] = toml_edit::Item::Table(features);
    let (directory, target) = generated_package(KIND, manifest, &code)?;
    let source_file = directory
        .join("src/lib.rs")
        .canonicalize()
        .map_err(|error| format!("Cannot resolve the generated port check source: {error}"))?;
    let (metadata, _) = cargo_metadata_on(&directory, Some(environment.cargo_target()), cancel)?;
    if !metadata.success || metadata.truncated {
        return Err(unverified(&metadata));
    }
    let metadata: Value = serde_json::from_slice(&metadata.stdout)
        .map_err(|error| format!("Cannot read Cargo's port check metadata: {error}"))?;
    let package = metadata["resolve"]["root"]
        .as_str()
        .ok_or("Cargo did not identify the generated port check package.")?;
    resolved_sdk(&metadata)?;
    let inputs = CheckedInputs::capture(&metadata)?;
    let cache = crate::bindings::artifact_directory()?.join("software-checks");
    let builder = environment.prepare(&metadata, &cache, cancel)?;

    let mut compatible = Vec::new();
    for ((feature, spans), chunk) in batches.into_iter().zip(candidates.chunks(BATCH_SIZE)) {
        let output = builder.check_features(&directory, &feature, &inputs, &cache, cancel)?;
        let excluded =
            rejected_candidates(&output, package, &target, &source_file, &spans, &["E0271"])
                .ok_or_else(|| unverified(&output))?;
        if excluded.len() == chunk.len() {
            continue;
        }
        if !excluded.is_empty() {
            let mut features = feature;
            for index in &excluded {
                write!(features, ",skip_{index}").unwrap();
            }
            let confirmed =
                builder.check_features(&directory, &features, &inputs, &cache, cancel)?;
            if !confirmed.success
                || rejected_candidates(
                    &confirmed,
                    package,
                    &target,
                    &source_file,
                    &spans,
                    &["E0271"],
                )
                .is_none()
            {
                return Err(unverified(&confirmed));
            }
        }
        compatible.extend(
            chunk
                .iter()
                .enumerate()
                .filter(|(index, _)| !excluded.contains(index))
                .map(|(_, candidate)| candidate.clone()),
        );
    }
    if inputs.changed() {
        return Err(
            "Rust sources changed during the port check. Check compatible inputs again.".into(),
        );
    }
    Ok((compatible, inputs))
}

pub(super) fn rejected_candidates(
    output: &CargoOutput,
    package: &str,
    target: &str,
    source: &Path,
    spans: &[Range<usize>],
    mismatch_codes: &[&str],
) -> Option<BTreeSet<usize>> {
    if output.truncated {
        return None;
    }
    let mut completed = None;
    let mut rejected = BTreeSet::new();
    for line in output
        .stdout
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
    {
        let record: Value = serde_json::from_slice(line).ok()?;
        let message = &record["message"];
        match record["reason"].as_str()? {
            "build-finished" => {
                if completed.replace(record["success"].as_bool()?).is_some() {
                    return None;
                }
            }
            "compiler-message" => {
                match message["level"].as_str()? {
                    "error" => {}
                    "warning" | "note" | "help" | "failure-note" => continue,
                    _ => return None,
                }
                if record["package_id"] != package
                    || record["target"]["name"] != target
                    || !message["code"]["code"]
                        .as_str()
                        .is_some_and(|code| mismatch_codes.contains(&code))
                {
                    return None;
                }
                let mut primary = message["spans"]
                    .as_array()?
                    .iter()
                    .filter(|span| span["is_primary"] == true);
                let span = primary.next()?;
                let file = Path::new(span["file_name"].as_str()?);
                let start = usize::try_from(span["byte_start"].as_u64()?).ok()?;
                let end = usize::try_from(span["byte_end"].as_u64()?).ok()?;
                if primary.next().is_some()
                    || (file != source && file != Path::new("src/lib.rs"))
                    || start >= end
                {
                    return None;
                }
                rejected.insert(
                    spans
                        .iter()
                        .position(|expected| expected.start <= start && end <= expected.end)?,
                );
            }
            _ => {}
        }
    }
    // Only complete, exclusively known mismatch failures can narrow the second pass.
    (completed == Some(output.success) && output.success == rejected.is_empty()).then_some(rejected)
}

pub(super) fn unverified(output: &CargoOutput) -> String {
    let diagnostics = output.diagnostics();
    if diagnostics.trim().is_empty() {
        return "Cargo did not return a complete port check result. Check compatible inputs again."
            .into();
    }
    format!("Could not verify Rust port compatibility.\n{diagnostics}")
}
