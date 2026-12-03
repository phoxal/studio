//! Review one exact prospective connection without changing the System or loading authored Rust.
use std::{
    collections::BTreeMap,
    fmt::Write as _,
    ops::Range,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use phoxal::port::Direction;
use serde_json::Value;

use crate::{
    resolution::ResolvedRoot,
    source::{Connection, Definition, Edit, Kind, ProgramCode},
};

use super::super::{
    CheckedInputs, cargo_metadata_on, generated_package, lease,
    linux_builder::Builder,
    mapping,
    port_inventory_artifact::{Section, read_section},
    resolved_sdk,
};
use super::{
    CONTRACTS, Dependencies, Owner, ResolvedPort,
    compatibility::{rejected_candidates, unverified},
    connection_identity, endpoint, linked_application_manifest, manifest_in, mapped_endpoint,
    open_contract_builder, rust_field_path,
};

const KIND: &str = "system_pair_review";
const WITNESS_SOURCE: &str = include_str!("semantic_const.rs");
const MAGIC: &[u8] = b"PHXPAIR\x03";

pub(crate) struct PairReview {
    pub decision: PairDecision,
    pub details: Option<PairDetails>,
    /// Pass to the usual reviewed-file admission before an explicit source edit.
    pub inputs: CheckedInputs,
}

pub(crate) struct PairDetails {
    pub wire_schema: String,
    pub output: ContractSource,
    pub input: ContractSource,
}

pub(crate) struct ContractSource {
    pub owner: PathBuf,
    pub manifest: PathBuf,
    pub payload: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
struct MatchingPayloads {
    output: Option<String>,
    input: Option<String>,
    schema: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PairDecision {
    Nominal,
    Structural { revision: u128 },
    Incompatible { reason: PairMismatch },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PairMismatch {
    Protocol,
    WireSchema,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Nominal,
    Structural,
}

impl Phase {
    fn feature(self) -> &'static str {
        match self {
            Self::Nominal => "nominal",
            Self::Structural => "structural",
        }
    }

    fn witness(self) -> &'static str {
        match self {
            Self::Nominal => "connect",
            Self::Structural => "connect_confirmed",
        }
    }
}

/// Determine which Rust contract the proposed pair has. Only the caller can confirm its meaning.
pub(crate) fn review_pair(
    root: &ResolvedRoot,
    connection: &Connection,
    cancel: &AtomicBool,
    progress: &dyn Fn(Option<crate::linux_setup::Stage>),
) -> Result<PairReview, String> {
    root.require_valid()?;
    let document = root.root();
    if document.kind() != Kind::System {
        return Err("Review one connection from its owning System.".into());
    }
    // Use the actual authoring rules for stable IDs, controller boundaries and input ownership.
    document
        .apply(&Edit::SetConnection(connection.clone()))
        .map_err(|error| error.to_string())?;
    let occurrence = root
        .system_owner(&[])
        .ok_or("The System has no resolved owner occurrence.")?;
    let output = endpoint(root, occurrence, &connection.from)?;
    let input = endpoint(root, occurrence, &connection.to)?;
    for (endpoint, direction, name) in [
        (&output, Direction::Output, "output"),
        (&input, Direction::Input, "input"),
    ] {
        if !mapped_endpoint(root, endpoint, direction) {
            return Err(format!(
                "The selected {name} needs a mapped Component {name} at {}.",
                endpoint.port
            ));
        }
    }

    let mut dependencies = Dependencies {
        packages: BTreeMap::new(),
    };
    let from = dependencies.ports(root, &output)?;
    let to = dependencies.ports(root, &input)?;
    let fields = (rust_field_path(&output.port), rust_field_path(&input.port));
    let fan_out = document
        .definition()
        .integration()
        .expect("System has an integration")
        .connections
        .iter()
        .any(|other| other.id != connection.id && other.from == connection.from);
    let mut code = CONTRACTS.to_owned();
    for (endpoint, ports) in [(&output, &from), (&input, &to)] {
        if matches!(endpoint.owner, Owner::Component(_)) {
            let Definition::Assembly(component) =
                root.definitions[endpoint.source].document.definition()
            else {
                unreachable!("resolved Driver belongs to an assembly");
            };
            let map = component
                .simulation_mappings
                .iter()
                .find(|map| map.port == endpoint.port)
                .expect("admitted Driver endpoint has a simulation mapping");
            mapping::contracts(&mut code, ports, std::slice::from_ref(map));
        }
    }
    code.push_str(WITNESS_SOURCE);
    let [nominal_span, structural_span] = [Phase::Nominal, Phase::Structural].map(|phase| {
        pair_witness(
            &mut code,
            phase,
            (&from, &to),
            (&fields.0, &fields.1),
            fan_out,
        )
    });
    writeln!(
        code,
        "#[cfg(feature = {:?})]\nconst PAIR_REVIEW: ReviewRecord = ReviewRecord::new(1, 0);\n\
         #[cfg(feature = {:?})]\nconst PAIR_REVIEW: ReviewRecord = structural_record(\n\
         <{from} as phoxal::port::Ports>::PORTS, {:?},\n\
         <{to} as phoxal::port::Ports>::PORTS, {:?},\n\
         {:?});",
        Phase::Nominal.feature(),
        Phase::Structural.feature(),
        output.port.as_str(),
        input.port.as_str(),
        connection_identity(document, connection),
    )
    .unwrap();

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
    // Cargo release dep-info remains available while rustc emits an actual relocatable object.
    manifest["profile"]["release"]["lto"] = toml_edit::value(false);
    let mut features = toml_edit::Table::new();
    for phase in [Phase::Nominal, Phase::Structural] {
        features.insert(phase.feature(), toml_edit::value(toml_edit::Array::new()));
    }
    manifest["features"] = toml_edit::Item::Table(features);
    let (directory, target) = generated_package(KIND, manifest, &code)?;
    let source = directory
        .join("src/lib.rs")
        .canonicalize()
        .map_err(|error| format!("Cannot access the generated connection review: {error}"))?;
    let (metadata, _) = cargo_metadata_on(&directory, Some(environment.cargo_target()), cancel)?;
    if !metadata.success || metadata.truncated {
        return Err(unverified(&metadata));
    }
    let metadata: Value = serde_json::from_slice(&metadata.stdout)
        .map_err(|error| format!("Cannot read Cargo's connection review metadata: {error}"))?;
    let package = metadata["resolve"]["root"]
        .as_str()
        .ok_or("Cargo did not identify the generated connection review package.")?;
    resolved_sdk(&metadata)?;
    let inputs = CheckedInputs::capture(&metadata)?;

    let cache = crate::bindings::artifact_directory()?.join("software-checks");
    let builder = environment.prepare(&metadata, &cache, cancel)?;
    let compiler = Compiler {
        directory: &directory,
        package,
        target: &target,
        source: &source,
        builder: &builder,
        cache: &cache,
        inputs: &inputs,
        cancel,
    };
    let (decision, matching) = match compiler.compile(Phase::Nominal, nominal_span)? {
        Some(decision) => decision,
        None => compiler
            .compile(Phase::Structural, structural_span)?
            .unwrap_or((
                PairDecision::Incompatible {
                    reason: PairMismatch::Protocol,
                },
                None,
            )),
    };
    if inputs.changed() {
        return Err("Rust inputs changed during connection review. Review this pair again.".into());
    }
    let details = matching
        .map(|matching| {
            Ok::<_, String>(PairDetails {
                wire_schema: matching.schema,
                output: contract_source(root, &output, matching.output)?,
                input: contract_source(root, &input, matching.input)?,
            })
        })
        .transpose()?;
    Ok(PairReview {
        decision,
        details,
        inputs,
    })
}

fn contract_source(
    root: &ResolvedRoot,
    endpoint: &ResolvedPort<'_>,
    payload: Option<String>,
) -> Result<ContractSource, String> {
    let (owner, manifest) = match endpoint.owner {
        Owner::Component(driver) => (
            endpoint.source.to_path_buf(),
            manifest_in(endpoint.source, &driver.manifest)?,
        ),
        Owner::Program(program) => {
            let (manifest, _) = root.program_code(endpoint.source, program)?;
            let owner = match &program.code {
                ProgramCode::Controller(_) => endpoint.source.to_path_buf(),
                ProgramCode::Behavior(_) => root.behavior_sources
                    [&(endpoint.source.to_path_buf(), program.id.clone())]
                    .clone(),
            };
            (owner, manifest)
        }
    };
    Ok(ContractSource {
        owner,
        manifest,
        payload,
    })
}

fn pair_witness(
    code: &mut String,
    phase: Phase,
    (from, to): (&str, &str),
    (from_field, to_field): (&str, &str),
    fan_out: bool,
) -> Range<usize> {
    writeln!(
        code,
        "#[cfg(feature = {:?})]\n#[allow(dead_code)]\nfn review_pair(from: &{from}, to: &{to}) {{",
        phase.feature(),
    )
    .unwrap();
    if fan_out {
        writeln!(code, "    require_fan_out(&from{from_field});").unwrap();
    }
    let start = code.len();
    writeln!(
        code,
        "    {}(&from{from_field}, &to{to_field});",
        phase.witness(),
    )
    .unwrap();
    let span = start..code.len();
    code.push_str("}\n");
    span
}

struct Compiler<'a> {
    directory: &'a Path,
    package: &'a str,
    target: &'a str,
    source: &'a Path,
    builder: &'a Builder,
    cache: &'a Path,
    inputs: &'a CheckedInputs,
    cancel: &'a AtomicBool,
}

impl Compiler<'_> {
    /// Missing is reserved for an exclusively localized Rust type rejection.
    fn compile(
        &self,
        phase: Phase,
        span: Range<usize>,
    ) -> Result<Option<(PairDecision, Option<MatchingPayloads>)>, String> {
        let result = self.builder.object(
            self.directory,
            self.target,
            phase.feature(),
            self.inputs,
            self.cache,
            self.cancel,
        )?;
        let rejected = rejected_candidates(
            &result.output,
            self.package,
            self.target,
            self.source,
            &[span],
            &["E0271", "E0277"],
        )
        .ok_or_else(|| unverified(&result.output))?;
        if !rejected.is_empty() {
            return Ok(None);
        }
        let bytes = read_section(&result.artifact, Section::PairReview)?;
        let decision = read_record(&bytes, phase)?;
        result.compiler_inputs.map_err(|error| {
            format!("Could not verify the compiler inputs for this connection. {error}")
        })?;
        Ok(Some(decision))
    }
}

fn read_record(
    bytes: &[u8],
    phase: Phase,
) -> Result<(PairDecision, Option<MatchingPayloads>), String> {
    let malformed = || "The compiler's connection review record is malformed.".to_owned();
    let (tag, rest) = bytes
        .strip_prefix(MAGIC)
        .and_then(<[u8]>::split_first)
        .ok_or_else(malformed)?;
    let (number, schema) = rest.split_at_checked(16).ok_or_else(malformed)?;
    let revision = u128::from_le_bytes(number.try_into().map_err(|_| malformed())?);
    match (phase, tag, revision, schema) {
        (Phase::Nominal, 1, 0, []) => Ok((PairDecision::Nominal, None)),
        (Phase::Structural, 2, revision, record) => {
            let record = std::str::from_utf8(record).map_err(|_| malformed())?;
            let (output, rest) = record.split_once('\0').ok_or_else(malformed)?;
            let (input, schema) = rest.split_once('\0').ok_or_else(malformed)?;
            if schema.is_empty()
                || [output, input, schema]
                    .into_iter()
                    .any(|field| field.chars().any(char::is_control))
            {
                return Err(malformed());
            }
            Ok((
                PairDecision::Structural { revision },
                Some(MatchingPayloads {
                    output: (!output.is_empty()).then(|| output.to_owned()),
                    input: (!input.is_empty()).then(|| input.to_owned()),
                    schema: schema.to_owned(),
                }),
            ))
        }
        (Phase::Structural, 3, 0, []) => Ok((
            PairDecision::Incompatible {
                reason: PairMismatch::WireSchema,
            },
            None,
        )),
        _ => Err(malformed()),
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, fs::FileTimes};

    use phoxal::model::identity::ObjectId;

    use super::*;
    use crate::source::PortReference;

    const SENDER: &str = r#"
use phoxal::port::CommandOut;
#[phoxal::payload]
pub struct Notice { active: bool }
#[phoxal::ports]
pub struct Ports { pub command: CommandOut<Notice> }
pub struct Sender;
#[phoxal::behavior(ports = Ports)]
impl Sender {
    fn new(_: Self::Ports) -> Self { Self }
}
"#;
    const RECEIVER: &str = r#"
use phoxal::port::{CommandIn, StateIn, StateOut};
#[phoxal::payload]
pub struct Independent { active: bool }
#[phoxal::payload]
pub struct Different { extra: bool }
#[phoxal::ports]
pub struct Ports {
    pub nominal: CommandIn<sender::Notice>,
    pub structural: CommandIn<Independent>,
    pub wrong_shape: CommandIn<Different>,
    pub wrong_family: StateIn<Independent>,
    pub wrong_direction: StateOut<Independent>,
    private: CommandIn<Independent>,
}
pub struct Receiver;
#[phoxal::behavior(ports = Ports)]
impl Receiver {
    fn new(_: Self::Ports) -> Self { Self }
}
"#;

    fn program(directory: &Path, name: &str, entry: &str, uid: &str, code: &str, deps: &str) {
        let folder = directory.join(name);
        fs::create_dir_all(folder.join("src")).unwrap();
        fs::write(
            folder.join("behavior.xml"),
            format!(r#"<behavior schema="1" uid="{uid}" entry="{entry}"/>"#),
        )
        .unwrap();
        let sdk = crate::bindings::sdk_directory().unwrap();
        fs::write(
            folder.join("Cargo.toml"),
            format!(
                "[package]\nname = {name:?}\nversion = \"0.1.0\"\nedition = \"2024\"\n\
                 [dependencies]\nphoxal = {{ path = {}, default-features = false }}\n{deps}",
                toml_edit::value(sdk.to_str().unwrap()),
            ),
        )
        .unwrap();
        fs::write(folder.join("src/lib.rs"), code).unwrap();
    }

    fn connection(id: &str, input: &str) -> Connection {
        Connection {
            id: ObjectId::new(id).unwrap(),
            from: PortReference::parse("sender.command").unwrap(),
            to: PortReference::parse(&format!("receiver.{input}")).unwrap(),
            confirmation: None,
        }
    }

    #[test]
    #[ignore = "requires the managed Linux builder"]
    fn exact_pair_review_qualifies_nominal_structural_and_rejection_paths() {
        let directory = tempfile::tempdir().unwrap();
        let p = directory.path();
        let system = p.join("system.xml");
        let source = r#"<system schema="1" uid="uid://5xznrh2synb5jnc4vguhojdpha">
         <behavior id="sender" path="sender/behavior.xml"/>
         <behavior id="receiver" path="receiver/behavior.xml"/>
         <include id="panel" ownership="owned" path="panel/component.xml"/>
        </system>"#;
        fs::write(&system, source).unwrap();
        program(
            p,
            "sender",
            "Sender",
            "uid://pu77rhstifbcjlqe34qmp6x7ki",
            SENDER,
            "",
        );
        program(
            p,
            "receiver",
            "Receiver",
            "uid://dsvbk5ihrbhklkbnzh6kwi6vbe",
            RECEIVER,
            "sender = {path = \"../sender\"}",
        );
        let panel = p.join("panel");
        program(
            &panel,
            "driver",
            "NotUsed",
            "uid://dz36rb2klrbkvnhjssztsxxdpm",
            r#"
#[phoxal::payload]
pub struct Independent { active: bool }
#[phoxal::ports]
pub struct Light { pub set: phoxal::port::CommandIn<Independent> }
#[phoxal::ports]
pub struct Ports { pub light: Light }
"#,
            "[workspace]",
        );
        fs::write(panel.join("component.xml"), r#"<component schema="1" uid="uid://bra2hgudabeqhfg42yo766b2ji">
            <solid id="body" geometry="box" size="0.1 0.1 0.1"/>
            <light id="lamp" body="body" model="indicator" color="1 0 0" power_w="0.05"/>
            <driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="65536" fuel_per_callback="100000"/>
            <simulation><map_light port="light.set" targets="lamp"/></simulation>
        </component>"#).unwrap();
        let cancel = AtomicBool::new(false);
        let root = crate::resolution::resolve(&system).unwrap();
        let progress = |_| {};
        let review = |input| review_pair(&root, &connection("wire", input), &cancel, &progress);
        assert_eq!(review("nominal").unwrap().decision, PairDecision::Nominal);
        assert_eq!(
            review("wrong_family").unwrap().decision,
            PairDecision::Incompatible {
                reason: PairMismatch::Protocol
            },
        );
        assert_eq!(
            review("wrong_direction").unwrap().decision,
            PairDecision::Incompatible {
                reason: PairMismatch::Protocol
            },
        );
        assert_eq!(
            review("wrong_shape").unwrap().decision,
            PairDecision::Incompatible {
                reason: PairMismatch::WireSchema
            },
        );
        assert!(review("private").is_err());

        let mut mapped = connection("mapped", "structural");
        mapped.to = PortReference::parse("panel.light.set").unwrap();
        let error = review_pair(&root, &mapped, &cancel, &progress)
            .err()
            .unwrap();
        assert!(error.contains("SetLight"), "{error}");

        let initial = review("structural").unwrap();
        let details = initial.details.as_ref().unwrap();
        assert_eq!(details.wire_schema, "Command {active: bool}");
        assert_eq!(
            details.output.payload.as_deref(),
            Some("sender::Notice (sender 0.1.0)")
        );
        assert_eq!(
            details.input.payload.as_deref(),
            Some("receiver::Independent (receiver 0.1.0)")
        );
        assert!(details.output.manifest.ends_with("sender/Cargo.toml"));
        assert!(details.input.manifest.ends_with("receiver/Cargo.toml"));
        let PairDecision::Structural { revision } = initial.decision else {
            panic!("Expected exact structural confirmation");
        };
        let mut confirmed = connection("wire", "structural");
        confirmed.confirmation = Some(revision);
        let document = root
            .root()
            .apply(&Edit::SetConnection(confirmed.clone()))
            .unwrap();
        assert_eq!(fs::read_to_string(&system).unwrap(), source);
        fs::write(&system, document.source()).unwrap();
        let confirmed_root = crate::resolution::resolve(&system).unwrap();
        let check = super::super::check(&confirmed_root, &cancel, &|_| {})
            .unwrap()
            .unwrap();
        assert!(check.success, "{}", check.diagnostics());
        assert!(
            review_pair(
                &confirmed_root,
                &connection("second", "structural"),
                &cancel,
                &progress,
            )
            .err()
            .unwrap()
            .contains("already has a producer")
        );
        assert!(
            review_pair(
                &confirmed_root,
                &connection("second", "nominal"),
                &cancel,
                &progress
            )
            .err()
            .unwrap()
            .contains("FanOut")
        );

        let rust = p.join("receiver/src/lib.rs");
        let modified = fs::metadata(&rust).unwrap().modified().unwrap();
        fs::write(
            &rust,
            RECEIVER.replace(
                "pub struct Independent",
                "/// This contract changed.\npub struct Independent",
            ),
        )
        .unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&rust)
            .unwrap()
            .set_times(FileTimes::new().set_modified(modified))
            .unwrap();
        assert!(initial.inputs.changed());
        let updated = review_pair(&confirmed_root, &confirmed, &cancel, &progress).unwrap();
        let PairDecision::Structural { revision: updated } = updated.decision else {
            panic!("Expected renewed structural confirmation");
        };
        assert_ne!(updated, revision);

        fs::write(p.join("external.txt"), "outside Cargo package").unwrap();
        fs::write(
            &rust,
            RECEIVER.to_owned() + "\nconst _: &str = include_str!(\"../../external.txt\");\n",
        )
        .unwrap();
        let error = review_pair(&confirmed_root, &confirmed, &cancel, &progress)
            .err()
            .unwrap();
        assert!(
            error.contains("external.txt") && error.contains("couldn't read"),
            "{error}"
        );
    }

    #[test]
    fn compiled_review_records_are_exact_and_phase_specific() {
        let mut record = MAGIC.to_vec();
        record.push(2);
        record.extend(u128::MAX.to_le_bytes());
        assert!(read_record(&record, Phase::Structural).is_err());
        record.extend(b"sender::Notice\0receiver::Independent\0Command (active: bool)");
        assert!(read_record(&record, Phase::Nominal).is_err());
        assert_eq!(
            read_record(&record, Phase::Structural).unwrap(),
            (
                PairDecision::Structural {
                    revision: u128::MAX
                },
                Some(MatchingPayloads {
                    output: Some("sender::Notice".into()),
                    input: Some("receiver::Independent".into()),
                    schema: "Command (active: bool)".into(),
                })
            ),
        );
        record.push(0);
        assert!(read_record(&record, Phase::Structural).is_err());
        record.truncate(25);
        record[8] = 3;
        assert!(read_record(&record, Phase::Structural).is_err());
    }
}
