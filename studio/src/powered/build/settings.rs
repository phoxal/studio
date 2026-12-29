//! Bind authored design dimensions before constructing a Host program.
use crate::{
    assembly::Graph,
    resolution::{Occurrence, ResolvedRoot},
    source::{Program, ProgramSetting},
};
use std::{fmt::Write as _, sync::atomic::AtomicBool};

pub(super) fn resolve(
    graph: &Graph,
    owner: &Occurrence,
    program: &Program,
) -> Result<String, String> {
    let mut fields = Vec::with_capacity(program.settings.len());
    for (name, setting) in &program.settings {
        let value = match setting {
            ProgramSetting::Literal(value) => value.clone(),
            ProgramSetting::Design(setting) => {
                phoxal_geometry::design_settings::resolve(graph, &owner.path.instances, setting)
                    .map_err(|error| {
                        format!(
                            "{}: {} {} setting {name}: {error}",
                            owner.source.display(),
                            program.kind.name(),
                            program.id,
                        )
                    })?
                    .to_string()
            }
        };
        fields.push(format!("{name:?}:{value}"));
    }
    Ok(format!("{{{}}}", fields.join(",")))
}

pub(super) fn check(root: &ResolvedRoot) -> Result<(), String> {
    if design_programs(root).next().is_none() {
        return Ok(());
    }
    validate_source(root)
}

pub(crate) fn validate_source(root: &ResolvedRoot) -> Result<(), String> {
    validated_graph(root).map(drop)
}

pub(crate) fn validated_graph(root: &ResolvedRoot) -> Result<Graph, String> {
    validated_graph_with_cancel(root, &AtomicBool::new(false))
}

pub(crate) fn validated_graph_with_cancel(
    root: &ResolvedRoot,
    cancel: &AtomicBool,
) -> Result<Graph, String> {
    crate::preparation::check_cancelled(cancel)?;
    let graph = crate::assembly::Graph::build(root);
    graph.require_valid()?;
    for (owner, program) in design_programs(root) {
        resolve(&graph, owner, program)?;
    }
    Ok(graph)
}

fn design_programs(root: &ResolvedRoot) -> impl Iterator<Item = (&Occurrence, &Program)> {
    root.occurrences.iter().flat_map(|occurrence| {
        root.definitions[&occurrence.source]
            .document
            .definition()
            .integration()
            .into_iter()
            .flat_map(|integration| integration.programs())
            .filter(|program| {
                program
                    .settings
                    .values()
                    .any(|setting| matches!(setting, ProgramSetting::Design(_)))
            })
            .map(move |program| (occurrence, program))
    })
}

/// A design length binds only to a public Rust field of the same quantity.
pub(super) fn contract(code: &mut String, entry: &str, program: &Program) {
    for (name, setting) in &program.settings {
        if matches!(setting, ProgramSetting::Design(_)) {
            writeln!(
                code,
                "const _: fn(&<{entry} as phoxal::behavior::Behavior>::Settings) = |settings| {{\n    let _: &phoxal::api::Displacement = &settings.r#{name};\n}};",
            )
            .unwrap();
        }
    }
}
