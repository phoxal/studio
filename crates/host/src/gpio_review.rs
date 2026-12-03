//! Match authored GPIO requirements to an explicit Host-local selection without acquiring lines.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{
    gpio_inventory::{Chip, Line},
    resource_names::{valid_origin, valid_requirement},
};

/// Shared encoded byte limit for a GPIO review request or local binding file.
pub const INPUT_LIMIT: usize = 512 * 1024;
/// Maximum GPIO requirements or explicit bindings in a single review.
pub const MAX_REQUIREMENTS: usize = 512;
/// Maximum reachable Host interfaces declared for one GPIO requirement.
pub const MAX_CANDIDATES: usize = 64;
const SCHEMA: u32 = 1;
const MAX_LOCAL_NAME_BYTES: usize = 256;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub schema: u32,
    pub target: String,
    pub host: String,
    pub requirements: Vec<Needed>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Needed {
    pub occurrence: Vec<String>,
    pub requirement: String,
    pub interfaces: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Bindings {
    pub schema: u32,
    pub target: String,
    pub host: String,
    pub bindings: Vec<Selection>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub occurrence: Vec<String>,
    pub requirement: String,
    pub interface: String,
    pub chip: String,
    pub offset: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_name: Option<String>,
    pub mode: Mode,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(tag = "direction", rename_all = "snake_case", deny_unknown_fields)]
pub enum Mode {
    Input {},
    Output { safe: bool },
}

#[derive(Debug, Serialize)]
pub struct Review {
    pub schema: u32,
    pub status: ReviewStatus,
    pub target: String,
    pub host: String,
    pub bindings: Vec<ReviewedLine>,
}

/// A review is a snapshot of a selection and inventory. It conveys no authority to use a line.
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewStatus {
    ReviewOnly,
}

#[derive(Debug, Serialize)]
pub struct ReviewedLine {
    pub occurrence: Vec<String>,
    pub requirement: String,
    pub interface: String,
    pub device: String,
    pub chip: String,
    pub offset: u32,
    pub line_name: Option<String>,
    pub mode: Mode,
}

type RequirementKey<'a> = (&'a [String], &'a str);

impl Request {
    pub fn from_json(bytes: &[u8]) -> Result<Self, String> {
        let request: Self = decode(bytes, "GPIO binding review request")?;
        request.validate()?;
        Ok(request)
    }

    pub fn to_json(&self) -> Result<Vec<u8>, String> {
        self.validate()?;
        let bytes = serde_json::to_vec(self).map_err(|error| error.to_string())?;
        require_size(bytes.len(), "GPIO binding review request")?;
        Ok(bytes)
    }

    pub fn validate(&self) -> Result<(), String> {
        require_identity(self.schema, &self.target, &self.host)?;
        if self.requirements.len() > MAX_REQUIREMENTS {
            return Err(format!(
                "A GPIO binding review permits at most {MAX_REQUIREMENTS} requirements."
            ));
        }
        let mut keys = BTreeSet::new();
        let mut text_bytes = self.target.len() + self.host.len();
        for entry in &self.requirements {
            let key = (entry.occurrence.as_slice(), entry.requirement.as_str());
            require_key(key)?;
            if !keys.insert(key) {
                return Err(format!("Duplicate GPIO requirement {}.", describe_key(key)));
            }

            let count = entry.interfaces.len();
            if !(1..=MAX_CANDIDATES).contains(&count) {
                return Err(format!(
                    "GPIO requirement {} needs one to {MAX_CANDIDATES} reachable interfaces.",
                    describe_key(key)
                ));
            }
            let mut interfaces = BTreeSet::new();
            for interface in &entry.interfaces {
                if !valid_origin(interface) || !interfaces.insert(interface) {
                    return Err(format!(
                        "Invalid or repeated reachable interface for GPIO requirement {}.",
                        describe_key(key)
                    ));
                }
            }
            text_bytes += entry.interfaces.iter().map(String::len).sum::<usize>() + key_bytes(key);
            require_size(text_bytes, "GPIO binding review request")?;
        }
        Ok(())
    }
}

impl Bindings {
    pub fn from_json(bytes: &[u8]) -> Result<Self, String> {
        let bindings: Self = decode(bytes, "GPIO binding configuration")?;
        bindings.selections()?;
        Ok(bindings)
    }

    fn selections(&self) -> Result<BTreeMap<RequirementKey<'_>, &Selection>, String> {
        require_identity(self.schema, &self.target, &self.host)?;
        if self.bindings.len() > MAX_REQUIREMENTS {
            return Err(format!(
                "A GPIO binding configuration permits at most {MAX_REQUIREMENTS} selections."
            ));
        }
        let mut selections = BTreeMap::new();
        let mut text_bytes = self.target.len() + self.host.len();
        for selection in &self.bindings {
            let key = (
                selection.occurrence.as_slice(),
                selection.requirement.as_str(),
            );
            require_key(key)?;
            if !valid_origin(&selection.interface)
                || !valid_local_name(&selection.chip)
                || selection
                    .line_name
                    .as_deref()
                    .is_some_and(|name| !valid_local_name(name))
            {
                return Err(format!("Invalid GPIO selection for {}.", describe_key(key)));
            }
            if selections.insert(key, selection).is_some() {
                return Err(format!(
                    "Duplicate GPIO selection for {}.",
                    describe_key(key)
                ));
            }
            text_bytes += key_bytes(key)
                + selection.interface.len()
                + selection.chip.len()
                + selection.line_name.as_ref().map_or(0, String::len);
            require_size(text_bytes, "GPIO binding configuration")?;
        }
        Ok(selections)
    }
}

/// Review every required GPIO line against an explicit selection and one read-only inventory.
/// Direction and the safe output are configured by the operator. The Provider checks direction
/// independently while binding its cold grants.
pub fn review(request: &Request, bindings: &Bindings, chips: &[Chip]) -> Result<Review, String> {
    request.validate()?;
    let mut selections = bindings.selections()?;
    if request.target != bindings.target || request.host != bindings.host {
        return Err("GPIO binding configuration target or Host does not match the request.".into());
    }

    let mut devices = BTreeSet::new();
    for chip in chips {
        if !valid_local_name(&chip.device) || !devices.insert(chip.device.as_str()) {
            return Err("GPIO inventory contains an invalid or repeated chip device.".into());
        }
    }
    let mut endpoints = BTreeSet::new();
    let mut reviewed = Vec::with_capacity(request.requirements.len());
    for needed in &request.requirements {
        let key = (needed.occurrence.as_slice(), needed.requirement.as_str());
        let selection = selections
            .remove(&key)
            .ok_or_else(|| format!("Missing GPIO selection for {}.", describe_key(key)))?;
        if !needed.interfaces.contains(&selection.interface) {
            return Err(format!(
                "GPIO interface {} is not reachable for {}.",
                selection.interface,
                describe_key(key)
            ));
        }
        let (chip, line) = selected_line(chips, selection)
            .map_err(|error| format!("{}: {error}", describe_key(key)))?;
        if !endpoints.insert((chip.device.as_str(), line.offset)) {
            return Err(format!(
                "GPIO line {} offset {} is selected more than once.",
                chip.label, line.offset
            ));
        }
        reviewed.push(ReviewedLine {
            occurrence: needed.occurrence.clone(),
            requirement: needed.requirement.clone(),
            interface: selection.interface.clone(),
            device: chip.device.clone(),
            chip: chip.label.clone(),
            offset: line.offset,
            line_name: line.name.clone(),
            mode: selection.mode,
        });
    }
    if let Some((&key, _)) = selections.first_key_value() {
        return Err(format!(
            "Unexpected GPIO selection for {}.",
            describe_key(key)
        ));
    }
    Ok(Review {
        schema: SCHEMA,
        status: ReviewStatus::ReviewOnly,
        target: request.target.clone(),
        host: request.host.clone(),
        bindings: reviewed,
    })
}

fn selected_line<'a>(
    chips: &'a [Chip],
    selection: &Selection,
) -> Result<(&'a Chip, &'a Line), String> {
    let label = selection.chip.as_str();
    let mut matching = chips.iter().filter(|chip| chip.label == label);
    let chip = matching
        .next()
        .ok_or_else(|| format!("GPIO chip with label {label:?} is missing."))?;
    if matching.next().is_some() {
        return Err(format!("GPIO chip label {label:?} is ambiguous."));
    }
    let offset = selection.offset;
    let identify = || format!("GPIO line at offset {offset} on chip {label:?}");
    let mut matching = chip.lines.iter().filter(|line| line.offset == offset);
    let line = matching
        .next()
        .ok_or_else(|| format!("{} is missing.", identify()))?;
    if matching.next().is_some() {
        return Err(format!("{} is ambiguous in the inventory.", identify()));
    }
    if line
        .name
        .as_deref()
        .is_some_and(|name| !valid_local_name(name))
    {
        return Err(format!(
            "{} has an invalid name in the inventory.",
            identify()
        ));
    }
    if let Some(expected) = &selection.line_name
        && line.name.as_ref() != Some(expected)
    {
        let observed = match &line.name {
            Some(value) => format!("is named {value:?}"),
            None => "has no name".into(),
        };
        return Err(format!("{} {observed}, expected {expected:?}.", identify()));
    }
    if line.used {
        return Err(format!("{} is already in use.", identify()));
    }
    Ok((chip, line))
}

fn require_identity(schema: u32, target: &str, host: &str) -> Result<(), String> {
    if schema != SCHEMA {
        return Err(format!("Unsupported GPIO binding schema {schema}."));
    }
    if !matches!(
        target,
        "armv7-unknown-linux-gnueabihf" | "aarch64-unknown-linux-gnu"
    ) {
        return Err("Choose the supported Raspberry Pi 2B or Jetson Orin GPIO target.".into());
    }
    if !valid_origin(host) {
        return Err("Invalid GPIO binding Host identity.".into());
    }
    Ok(())
}

fn require_key((scope, id): RequirementKey<'_>) -> Result<(), String> {
    if !valid_requirement(scope, id) {
        return Err("Invalid scoped GPIO requirement identity.".into());
    }
    Ok(())
}

fn key_bytes((scope, id): RequirementKey<'_>) -> usize {
    scope.iter().map(String::len).sum::<usize>() + id.len()
}

fn describe_key((scope, id): RequirementKey<'_>) -> String {
    format!("{}/{}", scope.join("/"), id)
}

fn valid_local_name(value: &str) -> bool {
    value.len() <= MAX_LOCAL_NAME_BYTES
        && !value.trim().is_empty()
        && !value.chars().any(char::is_control)
}

fn decode<T: DeserializeOwned>(bytes: &[u8], label: &str) -> Result<T, String> {
    require_size(bytes.len(), label)?;
    serde_json::from_slice(bytes).map_err(|error| format!("Invalid {label}: {error}"))
}

fn require_size(bytes: usize, label: &str) -> Result<(), String> {
    if bytes > INPUT_LIMIT {
        return Err(format!("{label} exceeds its byte limit."));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const REQUEST: &[u8] = br#"{
        "schema": 1, "target": "armv7-unknown-linux-gnueabihf", "host": "computer/cpu",
        "requirements": [
            {"occurrence": ["left", "led"], "requirement": "output",
             "interfaces": ["computer/gpio_a", "computer/gpio_b"]},
            {"occurrence": ["right", "led"], "requirement": "output",
             "interfaces": ["computer/gpio_b"]}
        ]
    }"#;
    const BINDINGS: &[u8] = br#"{
        "schema": 1, "target": "armv7-unknown-linux-gnueabihf", "host": "computer/cpu",
        "bindings": [
            {"occurrence": ["right", "led"], "requirement": "output", "interface": "computer/gpio_b",
             "chip": "pinctrl", "offset": 18, "mode": {"direction": "output", "safe": false}},
            {"occurrence": ["left", "led"], "requirement": "output", "interface": "computer/gpio_a",
             "chip": "pinctrl", "offset": 17, "line_name": "LED_A",
             "mode": {"direction": "output", "safe": false}}
        ]
    }"#;

    fn example() -> (Request, Bindings, Vec<Chip>) {
        (
            Request::from_json(REQUEST).unwrap(),
            Bindings::from_json(BINDINGS).unwrap(),
            vec![Chip {
                device: "gpiochip0".into(),
                label: "pinctrl".into(),
                lines: vec![
                    Line {
                        offset: 17,
                        name: Some("LED_A".into()),
                        used: false,
                    },
                    Line {
                        offset: 18,
                        name: None,
                        used: false,
                    },
                ],
            }],
        )
    }

    #[test]
    fn reviews_exact_repeated_occurrences_in_request_order() {
        let (request, mut bindings, chips) = example();
        // The review reflects operator selection. The cold Provider later checks direction.
        bindings.bindings[0].mode = Mode::Input {};
        let reviewed = review(&request, &bindings, &chips).unwrap();
        let json = serde_json::to_value(&reviewed).unwrap();
        assert_eq!(json["schema"], 1);
        assert_eq!(json["status"], "review_only");
        assert_eq!(json["target"], "armv7-unknown-linux-gnueabihf");
        assert_eq!(json["host"], "computer/cpu");
        let left = &reviewed.bindings[0];
        assert_eq!(left.occurrence, ["left", "led"]);
        assert_eq!(left.requirement, "output");
        assert_eq!(left.interface, "computer/gpio_a");
        assert_eq!(left.chip, "pinctrl");
        assert_eq!(left.device, "gpiochip0");
        assert_eq!(left.offset, 17);
        assert_eq!(left.line_name.as_deref(), Some("LED_A"));
        assert_eq!(left.mode, Mode::Output { safe: false });
        let right = &reviewed.bindings[1];
        assert_eq!(right.occurrence, ["right", "led"]);
        assert_eq!(right.offset, 18);
        assert_eq!(right.mode, Mode::Input {});
        let encoded = request.to_json().unwrap();
        assert_eq!(Request::from_json(&encoded).unwrap().requirements.len(), 2);
    }

    #[test]
    fn rejects_mismatched_source_and_incomplete_or_extra_bindings() {
        let (request, bindings, chips) = example();
        let mut draft = bindings.clone();
        draft.target = "aarch64-unknown-linux-gnu".into();
        assert!(
            review(&request, &draft, &chips)
                .unwrap_err()
                .contains("target")
        );
        draft = bindings.clone();
        draft.host = "computer/spare".into();
        assert!(
            review(&request, &draft, &chips)
                .unwrap_err()
                .contains("Host")
        );
        draft = bindings.clone();
        draft.bindings[0].interface = "computer/gpio_a".into();
        assert!(
            review(&request, &draft, &chips)
                .unwrap_err()
                .contains("not reachable")
        );
        draft = bindings.clone();
        draft.bindings.pop();
        assert!(
            review(&request, &draft, &chips)
                .unwrap_err()
                .contains("Missing")
        );
        draft = bindings.clone();
        let mut extra = draft.bindings[0].clone();
        extra.requirement = "spare".into();
        draft.bindings.push(extra);
        assert!(
            review(&request, &draft, &chips)
                .unwrap_err()
                .contains("Unexpected")
        );
        draft = bindings.clone();
        draft.bindings.push(bindings.bindings[0].clone());
        assert!(
            review(&request, &draft, &chips)
                .unwrap_err()
                .contains("Duplicate")
        );

        let mut invalid_request = request;
        invalid_request.requirements[0].interfaces[1] = "computer/gpio_a".into();
        assert!(invalid_request.validate().unwrap_err().contains("repeated"));
        invalid_request.requirements[0].interfaces.pop();
        invalid_request
            .requirements
            .push(invalid_request.requirements[0].clone());
        assert!(
            invalid_request
                .validate()
                .unwrap_err()
                .contains("Duplicate")
        );
    }

    #[test]
    fn rejects_unavailable_ambiguous_and_shared_lines() {
        let (request, bindings, mut chips) = example();
        assert!(
            review(&request, &bindings, &[])
                .unwrap_err()
                .contains("missing")
        );
        chips[0].lines[0].used = true;
        assert!(
            review(&request, &bindings, &chips)
                .unwrap_err()
                .contains("already in use")
        );
        chips[0].lines[0].used = false;
        let mut draft = bindings.clone();
        draft.bindings[1].line_name = Some("Other".into());
        assert!(
            review(&request, &draft, &chips)
                .unwrap_err()
                .contains("expected")
        );
        draft = bindings.clone();
        draft.bindings[0].offset = 17;
        assert!(
            review(&request, &draft, &chips)
                .unwrap_err()
                .contains("more than once")
        );
        draft.bindings[0].offset = 19;
        assert!(
            review(&request, &draft, &chips)
                .unwrap_err()
                .contains("missing")
        );
        chips.push(Chip {
            device: "gpiochip1".into(),
            label: "pinctrl".into(),
            lines: vec![],
        });
        assert!(
            review(&request, &bindings, &chips)
                .unwrap_err()
                .contains("ambiguous")
        );
        chips.pop();
        chips[0].lines.push(Line {
            offset: 17,
            name: None,
            used: false,
        });
        assert!(
            review(&request, &bindings, &chips)
                .unwrap_err()
                .contains("ambiguous")
        );
    }

    #[test]
    fn schema_is_bounded_and_requires_an_explicit_output_safe_value() {
        let over = vec![b' '; INPUT_LIMIT + 1];
        assert!(
            Request::from_json(&over)
                .unwrap_err()
                .contains("byte limit")
        );
        assert!(
            Bindings::from_json(&over)
                .unwrap_err()
                .contains("byte limit")
        );
        let config = std::str::from_utf8(BINDINGS).unwrap();
        for changed in [
            config.replace(r#""schema": 1"#, r#""schema": 2"#),
            config.replace(
                "armv7-unknown-linux-gnueabihf",
                "aarch64-unknown-linux-musl",
            ),
            config.replace(r#", "safe": false"#, ""),
            config.replace(r#""direction": "output""#, r#""direction": "input""#),
            config.replace(r#""safe": false"#, r#""safe": false, "unexpected": true"#),
        ] {
            assert!(
                Bindings::from_json(changed.as_bytes()).is_err(),
                "{changed}"
            );
        }
        let request = std::str::from_utf8(REQUEST).unwrap();
        for changed in [
            request.replace("computer/gpio_a", "computer.gpio_a"),
            request.replace(r#"["left", "led"]"#, r#"["left/led"]"#),
            request.replace(r#""schema": 1"#, r#""schema": 1, "unexpected": true"#),
        ] {
            assert!(Request::from_json(changed.as_bytes()).is_err(), "{changed}");
        }
    }
}
