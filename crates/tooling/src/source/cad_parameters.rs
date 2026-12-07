//! Resolve named CAD lengths with the same arithmetic grammar as feature dimensions.

use super::{CadLength, CadParameter};
use std::collections::BTreeMap;

pub(super) struct Resolver<'a> {
    expressions: BTreeMap<&'a str, &'a str>,
    inherited: &'a BTreeMap<String, f64>,
    resolved: BTreeMap<&'a str, Result<CadLength, String>>,
    active: Vec<&'a str>,
}

impl<'a> Resolver<'a> {
    pub(super) fn new(
        expressions: impl IntoIterator<Item = (&'a str, &'a str)>,
        inherited: &'a BTreeMap<String, f64>,
    ) -> Self {
        Self {
            expressions: expressions.into_iter().collect(),
            inherited,
            resolved: BTreeMap::new(),
            active: Vec::new(),
        }
    }

    pub(super) fn resolve(&mut self, name: &str) -> Result<CadLength, String> {
        if let Some(value) = self.resolved.get(name) {
            return value.clone();
        }
        let Some((&name, &expression)) = self.expressions.get_key_value(name) else {
            return Err(format!("Unknown local parameter {name:?}"));
        };
        if let Some(start) = self.active.iter().position(|&active| active == name) {
            let mut cycle = self.active[start..].to_vec();
            cycle.push(name);
            return Err(format!(
                "Circular CAD parameter dependency: {}",
                cycle.join(" → ")
            ));
        }
        self.active.push(name);
        let value = crate::quantity::evaluate_length_with_lookup(expression, &mut |reference| {
            if let Some(value) = self.inherited.get(reference) {
                Ok(*value)
            } else {
                self.resolve(reference).map(|value| value.metres())
            }
        })
        .and_then(|(metres, _)| CadLength::evaluated(expression, metres));
        self.active.pop();
        self.resolved.insert(name, value.clone());
        value
    }
}

impl CadParameter {
    /// Evaluate a proposed shared Component parameter before applying the source edit.
    pub fn preview_component_edit<'a>(
        parameters: impl IntoIterator<Item = &'a Self>,
        name: &'a str,
        expression: &'a str,
    ) -> Result<CadLength, String> {
        let expressions = parameters
            .into_iter()
            .filter(|parameter| parameter.name != name)
            .map(|parameter| (parameter.name.as_str(), parameter.value.expression()))
            .chain(std::iter::once((name, expression)));
        Resolver::new(expressions, &BTreeMap::new()).resolve(name)
    }
}
