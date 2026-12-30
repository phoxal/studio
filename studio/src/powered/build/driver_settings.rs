//! Discover occurrence settings from the Driver selected by the authored environment.

use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use phoxal::{
    driver::{ConfigurationDescription, ConfigurationField},
    model::identity::InstanceId,
};

use crate::{file_io::FileStamp, resolution::ResolvedRoot, source::Definition};

use super::{
    CheckedInputs, LinuxReadiness, ProgramBindings, cargo_metadata_on, generated_package, hardware,
    lease, linked_application_manifest,
    linux_environment::{self, CheckEnvironment, Profile},
    port_inventory_artifact::{Section, read_section},
    read_manifest, resolved_sdk, workspace,
};

const HEADER: &[u8] = b"PHXSET\x01";
const SETTINGS_SOURCE: &str = include_str!("driver_settings_const.rs");
const INVALID: &str = "The compiled Driver settings are malformed.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Mode(Selection);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Selection {
    Simulation,
    Hardware(Profile),
}

impl Mode {
    pub(crate) fn resolve(
        root: &ResolvedRoot,
        source: &Path,
        occurrence: &[InstanceId],
    ) -> Result<Self, String> {
        let (_, manifest) = driver_manifest(root, source)?;
        let document = &root.definitions[source].document;
        if !matches!(document.definition(), Definition::Assembly(component) if component.simulation_mappings.is_empty())
            || manifest
                .with_file_name("simulation")
                .join("Cargo.toml")
                .is_file()
            || !workspace::declared(&read_manifest(&manifest)?)
        {
            return Ok(Self(Selection::Simulation));
        }
        let target = (0..=occurrence.len())
            .rev()
            .find_map(|length| root.system_host(&occurrence[..length]))
            .and_then(|host| hardware::host_computing(root, host).ok())
            .and_then(|computing| computing.target.as_ref())
            .ok_or("Choose a physical target for the System’s Host under Hardware in Wiring, then open Driver settings again.")?;
        Ok(Self(Selection::Hardware(Profile::select(Some(target))?)))
    }

    pub(crate) fn readiness(self) -> Result<LinuxReadiness, String> {
        match self.0 {
            Selection::Simulation => linux_environment::simulation_readiness(Profile::Virtual),
            Selection::Hardware(profile) => linux_environment::hardware_check_readiness(profile),
        }
    }

    pub(crate) fn read(
        self,
        root: &ResolvedRoot,
        source: &Path,
        cancel: &AtomicBool,
    ) -> Result<Option<ConfigurationDescription>, String> {
        match self.0 {
            Selection::Simulation => super::describe_component_driver(root, source, cancel)
                .map(|metadata| metadata.configuration),
            Selection::Hardware(profile) => read_hardware(root, source, profile, cancel),
        }
    }

    pub(crate) fn reading_label(self) -> &'static str {
        match self.0 {
            Selection::Simulation => "Reading Driver settings…",
            Selection::Hardware(_) => "Reading hardware Driver settings…",
        }
    }
}

fn driver_manifest(root: &ResolvedRoot, source: &Path) -> Result<(PathBuf, PathBuf), String> {
    let driver = root
        .definitions
        .get(source)
        .and_then(|entry| entry.document.definition().integration())
        .and_then(|integration| integration.driver.as_ref())
        .ok_or("The selected Component has no Driver.")?;
    let owner = source
        .parent()
        .ok_or("The Component has no source folder.")?;
    let authored = owner.join(&driver.manifest);
    let manifest = authored
        .canonicalize()
        .map_err(|error| format!("Cannot open the Driver manifest: {error}"))?;
    if !manifest.starts_with(owner) || !manifest.is_file() {
        return Err(
            "The Driver manifest must be an ordinary file inside the Component folder.".into(),
        );
    }
    Ok((authored, manifest))
}

fn read_hardware(
    root: &ResolvedRoot,
    source: &Path,
    profile: Profile,
    cancel: &AtomicBool,
) -> Result<Option<ConfigurationDescription>, String> {
    let environment = CheckEnvironment::open(profile)?;
    let _lease = lease(cancel)?;
    let (authored, manifest) = driver_manifest(root, source)?;
    let stamp = |path| FileStamp::read(path).ok_or("The Driver source or manifest is unavailable.");
    let component_stamp = stamp(source)?;
    let manifest_stamp = stamp(&manifest)?;
    let (layout, _) = workspace::layout(&manifest, cancel)?;
    let entry = layout.provider_entry()?.ok_or(
        "Declare the hardware Provider in the hardware Cargo.toml before reading its settings.",
    )?;
    let mut code = layout
        .provider_assertion("driver_api", "driver_hardware")?
        .expect("validated hardware Provider entry");
    code.push_str(SETTINGS_SOURCE);
    code.push_str(&format!(
        "\nconst SETTINGS: Record = Record::read(<<::driver_hardware{entry} as phoxal::hardware::Provider>::Settings as phoxal::api::Configuration>::METADATA);\n\
        #[used]\n\
        #[unsafe(link_section = \".phox_settings\")]\n\
        static SETTINGS_BYTES: [u8; SETTINGS.len] = SETTINGS.bytes();\n",
    ));

    let mut wrapper = linked_application_manifest(
        "driver_settings",
        [
            ("driver_api", manifest.as_path(), Some(&layout.api)),
            (
                "driver_hardware",
                manifest.as_path(),
                Some(&layout.hardware),
            ),
        ],
        &ProgramBindings::for_source(source),
    )?;
    wrapper["dependencies"]["phoxal"]["features"] =
        toml_edit::value(toml_edit::Array::from_iter(["std"]));
    wrapper["profile"]["release"]["lto"] = toml_edit::value(false);
    let (directory, library) = generated_package("driver_settings", wrapper, &code)?;
    let (output, _) = cargo_metadata_on(&directory, Some(environment.cargo_target()), cancel)?;
    if !output.success || output.truncated {
        return Err(format!(
            "Couldn’t resolve the hardware Driver’s Rust inputs.\n{}",
            output.diagnostics()
        ));
    }
    let metadata = serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("Invalid hardware Driver Cargo metadata: {error}"))?;
    resolved_sdk(&metadata)?;
    let complete = hardware::locked_metadata(&directory, None, cancel)?;
    let inputs = CheckedInputs::capture_hardware(&complete, &directory, cancel)?;
    let cache = crate::bindings::artifact_directory()?.join("driver-settings");
    let builder = environment.prepare(&metadata, &cache, cancel)?;
    let built = builder.object(&directory, &library, "", &inputs, &cache, cancel)?;
    if !built.output.success {
        return Err(built.output.diagnostics());
    }
    if cancel.load(Ordering::Acquire) {
        return Err("Reading Driver settings was cancelled.".into());
    }
    if authored.canonicalize().ok().as_deref() != Some(&manifest)
        || component_stamp != stamp(source)?
        || manifest_stamp != stamp(&manifest)?
        || inputs.changed()
    {
        return Err("The Driver or a local dependency changed. Open Driver settings again.".into());
    }
    let bytes = read_section(&built.artifact, Section::DriverSettings)?;
    decode(&bytes).ok_or_else(|| INVALID.into())
}

fn decode(bytes: &[u8]) -> Option<Option<ConfigurationDescription>> {
    let mut input = bytes.strip_prefix(HEADER)?;
    let count = usize::from(*input.split_off_first()?);
    if count == 0 && input.is_empty() {
        return Some(None);
    }
    if !(1..=8).contains(&count) {
        return None;
    }
    let id = string(&mut input, 192)?;
    let mut fields = Vec::with_capacity(count);
    for _ in 0..count {
        fields.push(ConfigurationField {
            name: string(&mut input, 64)?,
            unit: string(&mut input, 32)?,
            min: number(&mut input)?,
            max: number(&mut input)?,
            default: number(&mut input)?,
        });
    }
    let description = ConfigurationDescription { id, fields };
    (input.is_empty() && description.validate().is_ok()).then_some(Some(description))
}

fn number(input: &mut &[u8]) -> Option<f64> {
    let (value, remaining) = input.split_first_chunk()?;
    *input = remaining;
    Some(f64::from_le_bytes(*value))
}

fn string(input: &mut &[u8], maximum: usize) -> Option<String> {
    let size = usize::from(*input.split_off_first()?);
    if !(1..=maximum).contains(&size) {
        return None;
    }
    std::str::from_utf8(input.split_off(..size)?)
        .ok()
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use phoxal::api::{ConfigurationField, ConfigurationMetadata};

    use super::{HEADER, decode};

    include!("driver_settings_const.rs");

    #[test]
    fn compiler_record_preserves_typed_defaults_and_rejects_bad_boundaries() {
        const SETTINGS: Record = Record::read(Some(ConfigurationMetadata {
            id: "bench::Settings",
            fields: &[
                ConfigurationField {
                    name: "offset",
                    unit: "m",
                    min: -2.0,
                    max: 2.0,
                    default: 0.125,
                },
                ConfigurationField {
                    name: "timeout",
                    unit: "s",
                    min: 0.0,
                    max: 3.0,
                    default: 0.5,
                },
            ],
        }));
        let bytes = SETTINGS.bytes::<{ SETTINGS.len }>();
        let description = decode(&bytes).unwrap().unwrap();
        assert_eq!(description.id, "bench::Settings");
        assert_eq!(description.fields[0].name, "offset");
        assert_eq!(description.fields[0].min, -2.0);
        assert_eq!(description.fields[0].default, 0.125);
        assert_eq!(description.fields[1].unit, "s");
        assert_eq!(description.fields[1].max, 3.0);
        assert_eq!(description.fields[1].default, 0.5);
        assert!(decode(&bytes[..bytes.len() - 1]).is_none());
        assert!(decode(&[bytes.as_slice(), &[1]].concat()).is_none());
        assert_eq!(bytes[..HEADER.len()], *HEADER);

        const EMPTY: Record = Record::read(None);
        assert!(decode(&EMPTY.bytes::<{ EMPTY.len }>()).unwrap().is_none());
    }
}
