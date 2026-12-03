//! The Component mapping supplies a Driver to the captured Host.
use std::fmt::Write as _;

use crate::source::{PortPath, SimulationMapping, SimulationProvider};
use phoxal::model::identity::ObjectId;

pub(super) const DRIVER: &str = include_str!("mapping/driver.rs");

/// Verify mapped fields against the same Rust API in Validate and in generated applications.
pub(super) fn contracts(code: &mut String, ports: &str, mappings: &[SimulationMapping]) {
    writeln!(code, "const _: fn(&{ports}) = |ports| {{").unwrap();
    for mapping in mappings {
        let path = super::rust_field_path(&mapping.port);
        let ty = match &mapping.provider {
            SimulationProvider::Custom => {
                writeln!(code, "let _ = &ports{path};").unwrap();
                continue;
            }
            SimulationProvider::Light {
                continuous: true, ..
            } => "port::ContinuousCommandIn<phoxal::capabilities::light::SetLight>",
            SimulationProvider::Light {
                continuous: false, ..
            } => "port::CommandIn<phoxal::capabilities::light::SetLight>",
            SimulationProvider::VacuumCommand(_) => {
                "port::ContinuousCommandIn<phoxal::capabilities::vacuum::SetVacuum>"
            }
            SimulationProvider::VacuumState(_) => {
                "port::StateOut<phoxal::capabilities::vacuum::GripState>"
            }
            SimulationProvider::ButtonContact(_) => {
                "port::StateOut<phoxal::capabilities::button::ButtonState>"
            }
            SimulationProvider::RotationalActuator(_) => {
                "port::ContinuousCommandIn<phoxal::capabilities::rotation::SetVelocity>"
            }
            SimulationProvider::RotationalEncoder(_) => {
                "port::StateOut<phoxal::capabilities::rotation::EncoderState>"
            }
            SimulationProvider::Battery => "port::StateOut<phoxal::physical::BatteryState>",
            SimulationProvider::RgbCamera(_) => {
                "capabilities::camera::CameraOut<phoxal::capabilities::camera::Rgb>"
            }
            SimulationProvider::DepthCamera(_) => {
                "capabilities::camera::CameraOut<phoxal::capabilities::camera::Depth>"
            }
        };
        writeln!(code, "let _: &phoxal::{ty} = &ports{path};").unwrap();
    }
    code.push_str("};\n");
    for mapping in mappings
        .iter()
        .filter(|mapping| mapping.provider == SimulationProvider::Custom)
    {
        let location = format!(
            "Custom simulation mapping {} must name a leaf port",
            mapping.port
        );
        writeln!(
            code,
            "const _: () = assert!(phoxal::port::endpoint_contract(<{ports} as phoxal::port::Ports>::PORTS, {:?}).is_some(), {location:?});",
            mapping.port.as_str(),
        )
        .unwrap();
    }
}

pub(super) fn source(alias: &str, mappings: &[SimulationMapping], custom: Option<&str>) -> String {
    let mut source = String::new();
    writeln!(
        source,
        "const _: () = assert!(crate::component_mapping::endpoint_count(<{alias}::Ports as phoxal::port::Ports>::PORTS) == {}, \"Every public Driver port needs a simulation provider\");",
        mappings.len(),
    )
    .unwrap();
    contracts(&mut source, &format!("{alias}::Ports"), mappings);
    let mut lights = Vec::new();
    let mut vacuum_commands = Vec::new();
    let mut vacuum_states = Vec::new();
    let mut buttons = Vec::new();
    let mut motors = Vec::new();
    let mut encoders = Vec::new();
    let mut batteries = Vec::new();
    let mut rgb = Vec::new();
    let mut depth = Vec::new();
    let mut custom_paths = Vec::new();
    for mapping in mappings {
        match &mapping.provider {
            SimulationProvider::Custom => custom_paths.push(&mapping.port),
            SimulationProvider::Light {
                targets,
                continuous,
            } => lights.push((&mapping.port, targets, continuous)),
            SimulationProvider::VacuumCommand(target) => {
                vacuum_commands.push((&mapping.port, target))
            }
            SimulationProvider::VacuumState(target) => vacuum_states.push((&mapping.port, target)),
            SimulationProvider::ButtonContact(target) => buttons.push((&mapping.port, target)),
            SimulationProvider::RotationalActuator(target) => motors.push((&mapping.port, target)),
            SimulationProvider::RotationalEncoder(target) => encoders.push((&mapping.port, target)),
            SimulationProvider::Battery => batteries.push(mapping.port.as_str()),
            SimulationProvider::RgbCamera(target) => rgb.push((&mapping.port, target)),
            SimulationProvider::DepthCamera(target) => depth.push((&mapping.port, target)),
        }
    }
    let custom_type = custom.map_or_else(
        || "crate::component_mapping::MappedOnly".to_owned(),
        |alias| format!("{alias}::Simulation"),
    );
    if custom.is_some() {
        let projection = format!("<{custom_type} as phoxal::simulation::Provider>::Ports");
        writeln!(
            source,
            "const _: () = assert!(crate::component_mapping::endpoint_count(<{projection} as phoxal::port::Ports>::PORTS) == {}, \"Declare each Rust simulation port once in component.xml\");\n\
             const _: fn(&{alias}::Ports, &{projection}) = |api, custom| {{\n\
             fn same_port<T>(_: &T, _: &T) {{}}",
            custom_paths.len()
        ).unwrap();
        for port in &custom_paths {
            let fields = super::rust_field_path(port);
            writeln!(
                source,
                "same_port(&api{fields}, &custom{fields}); // custom port {port}"
            )
            .unwrap();
        }
        source.push_str("};\n");
    }
    writeln!(
        source,
        "struct ProviderMapping;\n\
         impl crate::component_mapping::Mapping for ProviderMapping {{\n\
         type Ports = {alias}::Ports;\n\
         type Custom = {custom_type};"
    )
    .unwrap();
    source.push_str("const LIGHTS: &[(&str, &[phoxal::physical::Light], bool)] = &[\n");
    for (port, targets, continuous) in lights {
        write!(source, "({:?}, &[", port.as_str()).unwrap();
        for target in targets {
            write!(
                source,
                "phoxal::physical::Light::binding({:?}),",
                target.as_str()
            )
            .unwrap();
        }
        writeln!(source, "], {continuous}),").unwrap();
    }
    source.push_str("];\n");
    source.push_str("const CUSTOM_PORTS: &[&str] = &[\n");
    for port in custom_paths {
        writeln!(source, "{:?},", port.as_str()).unwrap();
    }
    source.push_str("];\nconst RESERVED: &[(&str, phoxal::driver::ResourceKind)] = &[\n");
    for mapping in mappings {
        let kind = match &mapping.provider {
            SimulationProvider::Light { .. } => "Light",
            SimulationProvider::VacuumCommand(_) => "Vacuum",
            SimulationProvider::RotationalActuator(_) => "RotationalActuation",
            _ => continue,
        };
        for target in mapping.provider.targets() {
            writeln!(
                source,
                "({:?}, phoxal::driver::ResourceKind::{kind}),",
                target.as_str()
            )
            .unwrap();
        }
    }
    source.push_str("];\n");
    bindings(&mut source, "VACUUM_COMMANDS", "Vacuum", vacuum_commands);
    bindings(&mut source, "VACUUM_STATES", "Vacuum", vacuum_states);
    bindings(&mut source, "BUTTONS", "ContactSensor", buttons);
    bindings(&mut source, "MOTORS", "RotationalActuation", motors);
    bindings(&mut source, "ENCODERS", "RotationalEncoder", encoders);
    bindings(&mut source, "RGB", "RgbCamera", rgb);
    bindings(&mut source, "DEPTH", "DepthCamera", depth);
    source.push_str("const BATTERIES: &[(&str, phoxal::physical::BatteryMonitor)] = &[\n");
    for port in batteries {
        writeln!(source, "({port:?}, phoxal::physical::BatteryMonitor::binding(phoxal::physical::BatteryMonitor::RESOURCE_ID)),").unwrap();
    }
    source.push_str("];\n");
    source.push_str(
        "}\n\
         pub(super) fn connected(bindings: crate::system_ports::Bound, ports: &'static [&'static str]) -> phoxal::driver::BoxedEntry {\n\
         phoxal::driver::instance_with(CONFIGURATION_REVISION, RESOURCES, move || Ok(crate::component_mapping::Simulation::<ProviderMapping>::connected(bindings, ports)))\n\
         }\n",
    );
    source
}

fn bindings(source: &mut String, name: &str, handle: &str, targets: Vec<(&PortPath, &ObjectId)>) {
    writeln!(
        source,
        "const {name}: &[(&str, phoxal::physical::{handle})] = &["
    )
    .unwrap();
    for (port, target) in targets {
        writeln!(
            source,
            "({:?}, phoxal::physical::{handle}::binding({:?})),",
            port.as_str(),
            target.as_str(),
        )
        .unwrap();
    }
    source.push_str("];\n");
}
