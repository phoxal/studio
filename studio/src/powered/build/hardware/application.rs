//! Generate typed resource injection and the internal port graph for a physical System.

use std::{collections::BTreeMap, fmt::Write as _, path::PathBuf, sync::atomic::AtomicBool};

use crate::{
    resources::Scope,
    source::{InterfaceKind, ProgramKind},
};
use phoxal::model::identity::InstanceId;

use super::{
    super::{composition, settings, workspace},
    ConstructorCoverage, FactorySource,
};

const HARDWARE_RUNTIME: &str = include_str!("../composition/hardware_runtime.rs");
const HARDWARE_CONTROLLER: &str = include_str!("../composition/hardware_controller.rs");

impl FactorySource<'_> {
    /// Only fully opted-in Drivers participate in resource injection.
    /// Other workspaces still receive their existing compile-only checks.
    pub(super) fn append_application(
        &self,
        code: &mut String,
        cadences: &mut String,
        providers: &BTreeMap<PathBuf, String>,
        packages: &BTreeMap<PathBuf, (String, workspace::Package)>,
        cancel: &AtomicBool,
    ) -> Result<ConstructorCoverage, String> {
        if self.drivers.is_empty() {
            return Ok(ConstructorCoverage::Skipped(
                "This System has no selected hardware Drivers.".into(),
            ));
        }
        let root_scope = self.occurrence.path.instances.as_slice();
        if let Some((scope, _)) = self
            .drivers
            .iter()
            .find(|(_, path)| !providers.contains_key(*path))
        {
            let local = local_scope(scope, root_scope)?.join("/");
            return Ok(ConstructorCoverage::Skipped(format!(
                "Driver {local} does not declare a hardware Provider in its Cargo manifest."
            )));
        }

        let programs = self.system.integration.programs();
        if self.drivers.len() + programs.count() > phoxal::driver::MAX_DRIVERS {
            return Err("The physical System exceeds the Host application slot limit".into());
        }
        let mut slots = BTreeMap::<Scope, usize>::new();
        let mut port_types = BTreeMap::<Scope, String>::new();
        let mut controller_code = String::new();
        let mut grants = String::new();
        let mut resources = String::new();
        let mut entries = String::new();
        for (scope, manifest) in &self.drivers {
            let occurrence = self
                .root
                .occurrences
                .iter()
                .find(|occurrence| occurrence.path.instances == *scope)
                .ok_or("Physical Driver lost its resolved occurrence")?;
            let document = &self.root.definitions[&occurrence.source].document;
            let driver = document
                .definition()
                .integration()
                .and_then(|integration| integration.driver.as_ref())
                .ok_or("Physical occurrence lost its authored Driver")?;
            let local = local_scope(scope, root_scope)?;
            if let Some(requirement) = driver.hardware_requirements.iter().find(|requirement| {
                !matches!(
                    requirement.kind,
                    InterfaceKind::Gpio | InterfaceKind::Rs485 | InterfaceKind::Usb
                )
            }) {
                return Ok(ConstructorCoverage::Skipped(format!(
                    "Driver {} requires {} for {}. The hardware constructor supports GPIO, RS485 and native USB grants.",
                    local.join("/"),
                    requirement.kind.label(),
                    requirement.id
                )));
            }
            let requirements = driver
                .hardware_requirements
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>();
            for id in &requirements {
                writeln!(grants, "(&{local:?}, {id:?}),").unwrap();
            }
            let entry = &providers[manifest];
            let slot = slots.len();
            slots.insert(scope.clone(), slot);
            port_types.insert(
                scope.clone(),
                format!("<{entry} as phoxal::hardware::Provider>::Ports"),
            );
            writeln!(
                cadences,
                "Cadence::Driver {{ period_ns: <{entry} as phoxal::hardware::Provider>::PERIOD_NS.unwrap_or({}) }},",
                driver.tick_ns
            )
            .unwrap();
            writeln!(
                resources,
                "let resources_{slot} = hardware_runtime::bind_resources::<{entry}>(host, &{local:?}, &{requirements:?})?;"
            )
            .unwrap();
            let selection = self.root.driver_configuration(scope, driver).map_or_else(
                || "None".to_owned(),
                |configuration| {
                    let mut code = format!("Some(({:?}, &[", configuration.type_id);
                    for field in &configuration.values {
                        write!(
                            code,
                            "phoxal::api::ConfigurationValue {{ name: {:?}.into(), value: {:?}, unit: {:?}.into() }},",
                            field.name, field.value, field.unit,
                        )
                        .unwrap();
                    }
                    code.push_str("]))");
                    code
                },
            );
            writeln!(
                entries,
                "network.clock(hardware_runtime::hardware::<{entry}>({:?}, network.bind({slot}), resources_{slot}, {selection}, {:?})),",
                document.digest().as_bytes(),
                local.join("/"),
            )
            .unwrap();
        }

        crate::preparation::check_cancelled(cancel)?;
        let graph = crate::assembly::Graph::build(self.root);
        for program in self.system.integration.programs() {
            let (path, entry) = self.root.program_code(&self.occurrence.source, program)?;
            let (alias, _) = packages
                .get(&path)
                .ok_or("Physical program is missing its checked dependency")?;
            let entry = format!("::{alias}{}", composition::rust_type_path(entry));
            let slot = slots.len();
            let mut scope = root_scope.to_vec();
            scope.push(InstanceId::new(program.id.as_str()).map_err(|error| error.to_string())?);
            if slots.insert(scope.clone(), slot).is_some() {
                return Err(format!("{} overlaps another physical slot", program.id));
            }
            let port_type = format!("<{entry} as phoxal::behavior::Behavior>::Ports");
            if program.kind == ProgramKind::Controller {
                writeln!(
                    controller_code,
                    "hardware_controller::program::<{port_type}>({slot}, &mut ports)?;"
                )
                .unwrap();
            }
            port_types.insert(scope, port_type);
            let settings = settings::resolve(&graph, self.occurrence, program)?;
            let instance = format!("{} {}", program.kind.name(), program.id);
            let owner = &self.root.definitions[&self.occurrence.source].document;
            writeln!(cadences, "Cadence::Program {{ rates_hz: <{entry} as phoxal::behavior::Behavior>::STEPS.iter().map(|step| step.hz).collect() }},").unwrap();
            writeln!(
                entries,
                "network.clock(system_ports::behavior::<{entry}>({:?}, network.bind({slot}), {settings:?}, {instance:?})),",
                owner.digest().as_bytes()
            )
            .unwrap();
        }

        let links = composition::physical_links(self.root, self.occurrence, self.system, &slots)?;
        for (name, scope, path) in
            composition::physical_controller_exports(self.root, self.occurrence, self.system)?
        {
            let slot = slots.get(&scope).ok_or_else(|| {
                format!("Controller export {name} has no physical application slot")
            })?;
            let port_type = &port_types[&scope];
            writeln!(
                controller_code,
                "hardware_controller::export::<{port_type}>({slot}, {name:?}, {path:?}, &mut ports)?;",
                name = name.as_str(),
                path = path.as_str(),
            ).unwrap();
        }
        code.push_str(composition::RUNTIME);
        code.push_str(HARDWARE_RUNTIME);
        code.push_str(HARDWARE_CONTROLLER);
        writeln!(
            code,
            "pub const PHYSICAL_GRANTS: &[(&[&str], &str)] = &[\n{grants}];\n\
             pub fn create_physical_application(host: &mut impl phoxal::hardware::ScopedGrants) -> Result<(phoxal::driver::Application, Vec<hardware_resource_wire::ControllerPort>), String> {{\n\
             {resources}\n\
             let network = system_ports::Network::new(&["
        )
        .unwrap();
        for link in &links {
            writeln!(
                code,
                "(system_ports::Endpoint({}, {:?}), system_ports::Endpoint({}, {:?})),",
                link.from,
                link.output.as_str(),
                link.to,
                link.input.as_str()
            )
            .unwrap();
        }
        writeln!(
            code,
            "], &[], &[]);\n#[allow(unused_mut)] let mut ports = Vec::new();\n{controller_code}\nhardware_controller::install(&network, &mut ports)?;\nlet application = phoxal::driver::Application::from_entries(vec![\n{entries}]).map_err(|error| format!(\"Cannot create the physical application: {{error:?}}\"))?;\nOk((application, ports))\n}}"
        )
        .unwrap();
        Ok(ConstructorCoverage::Included)
    }
}

fn local_scope<'a>(scope: &'a [InstanceId], system: &[InstanceId]) -> Result<Vec<&'a str>, String> {
    let local = scope
        .strip_prefix(system)
        .ok_or("Physical Driver is outside the System")?;
    Ok(local.iter().map(InstanceId::as_str).collect())
}
