// Compiled into captured Host applications in conjunction with the authored API.
mod component_mapping {
    extern crate alloc;

    use self::alloc::vec::Vec;
    use crate::system_ports::Bound;
    use core::marker::PhantomData;
    use core::time::Duration;
    use phoxal::{
        api::{Api, Configuration, ConfigurationMetadata, Error},
        capabilities::{
            button::ButtonState,
            camera::{CameraOut, Depth, Rgb},
            light::SetLight,
            rotation::{EncoderState, SetVelocity},
            vacuum::{GripState, SetVacuum},
        },
        driver::{Context, Driver, ResourceKind},
        physical::{
            BatteryMonitor, BatteryState, ContactSensor, DepthCamera, Light, Measurement, RgbCamera,
            RotationalActuation, RotationalEncoder, Vacuum, Validity,
        },
        port::{
            Bind, Command, CommandIn, ContinuousCommandIn, Contract, NamedPort, PortRead, PortSample, Ports, StateOut,
            WireCommand,
        },
        simulation::Provider,
    };

    pub(super) trait Mapping {
        type Ports: Bind + Ports;
        type Custom: Provider;
        const CUSTOM_PORTS: &'static [&'static str];
        const RESERVED: &'static [(&'static str, ResourceKind)];
        const LIGHTS: &'static [(&'static str, &'static [Light], bool)];
        const VACUUM_COMMANDS: &'static [(&'static str, Vacuum)];
        const VACUUM_STATES: &'static [(&'static str, Vacuum)];
        const BUTTONS: &'static [(&'static str, ContactSensor)];
        const MOTORS: &'static [(&'static str, RotationalActuation)];
        const ENCODERS: &'static [(&'static str, RotationalEncoder)];
        const BATTERIES: &'static [(&'static str, BatteryMonitor)];
        const RGB: &'static [(&'static str, RgbCamera)];
        const DEPTH: &'static [(&'static str, DepthCamera)];
    }

    #[phoxal::ports]
    pub(super) struct NoPorts {}

    pub(super) struct MappedOnly;

    impl Provider for MappedOnly {
        type Ports = NoPorts;
        type Settings = ();

        fn new(_: NoPorts, _: ()) -> Result<Self, Error> {
            Ok(Self)
        }

        fn tick(&mut self, _: &mut Context<'_>) -> Result<(), Error> {
            Ok(())
        }
    }

    pub(super) const fn endpoint_count(ports: &[NamedPort]) -> usize {
        let mut count = 0;
        let mut index = 0;
        while index < ports.len() {
            count += match ports[index].contract {
                Contract::Endpoint(_) => 1,
                Contract::Group(children) => endpoint_count(children),
            };
            index += 1;
        }
        count
    }

    struct LightInput {
        targets: &'static [Light],
        input: LightCommand,
        effect: Option<(bool, Duration)>,
    }

    enum LightCommand {
        Discrete(CommandIn<SetLight>),
        Continuous(ContinuousCommandIn<SetLight>),
    }

    impl LightInput {
        fn tick(&mut self, context: &mut Context<'_>) -> Result<(), Error> {
            let now = Duration::from_nanos(context.now_ns());
            let mut apply = |command: Command<SetLight>| {
                let until = command.light_effect_until();
                if until > now {
                    self.effect = Some((command.value.on, until));
                }
            };
            match &mut self.input {
                LightCommand::Discrete(input) => {
                    while let Some(command) = input.try_recv_command()? {
                        apply(command);
                    }
                }
                LightCommand::Continuous(input) => {
                    if let Some(command) = input.latest()? {
                        apply(command);
                    }
                }
            }
            self.effect = self.effect.filter(|&(_, until)| until > now);
            for target in self.targets {
                match self.effect {
                    Some((on, until)) => target.set_until(context, on, until)?,
                    None => target.set(context, false)?,
                }
            }
            Ok(())
        }
    }

    struct SensorOutput<R, P> {
        target: R,
        port: P,
        last_sample: Option<u64>,
    }

    impl<R: Copy, P: Bind> SensorOutput<R, P> {
        fn bind_all(targets: &[(&str, R)], bindings: &Bound, connected: &[&str]) -> Vec<Self> {
            targets
                .iter()
                .filter(|(path, _)| connected.contains(path))
                .map(|&(path, target)| Self {
                    target,
                    port: P::bind_path(path, bindings.clone()),
                    last_sample: None,
                })
                .collect()
        }

        fn publish<M>(
            &mut self,
            measurement: Measurement<M>,
            publish: impl FnOnce(&mut P, Measurement<M>) -> Result<(), Error>,
        ) -> Result<(), Error> {
            let sampled_at = measurement.sampled_at_ns;
            if measurement.validity == Validity::Fresh && self.last_sample != Some(sampled_at) {
                publish(&mut self.port, measurement)?;
                self.last_sample = Some(sampled_at);
            }
            Ok(())
        }
    }

    pub(super) struct Simulation<T: Mapping> {
        lights: Vec<LightInput>,
        vacuum_commands: Vec<(Vacuum, ContinuousCommandIn<SetVacuum>)>,
        vacuum_states: Vec<SensorOutput<Vacuum, StateOut<GripState>>>,
        buttons: Vec<SensorOutput<ContactSensor, StateOut<ButtonState>>>,
        motors: Vec<(RotationalActuation, ContinuousCommandIn<SetVelocity>)>,
        encoders: Vec<SensorOutput<RotationalEncoder, StateOut<EncoderState>>>,
        batteries: Vec<SensorOutput<BatteryMonitor, StateOut<BatteryState>>>,
        rgb: Vec<SensorOutput<RgbCamera, CameraOut<Rgb>>>,
        depth: Vec<SensorOutput<DepthCamera, CameraOut<Depth>>>,
        bindings: Option<Bound>,
        custom: Option<T::Custom>,
        custom_settings: Option<<T::Custom as Provider>::Settings>,
        mapping: PhantomData<T>,
    }

    impl<T: Mapping> Default for Simulation<T> {
        fn default() -> Self {
            Self {
                lights: Vec::new(),
                vacuum_commands: Vec::new(),
                vacuum_states: Vec::new(),
                buttons: Vec::new(),
                motors: Vec::new(),
                encoders: Vec::new(),
                batteries: Vec::new(),
                rgb: Vec::new(),
                depth: Vec::new(),
                bindings: None,
                custom: None,
                custom_settings: None,
                mapping: PhantomData,
            }
        }
    }

    impl<T: Mapping> Simulation<T> {
        pub(super) fn connected(bindings: Bound, ports: &[&str]) -> Self {
            let mut simulation = Self::default();
            simulation.lights = T::LIGHTS
                .iter()
                .map(|&(path, targets, continuous)| LightInput {
                    targets,
                    input: if continuous {
                        LightCommand::Continuous(ContinuousCommandIn::bind_path(path, bindings.clone()))
                    } else {
                        LightCommand::Discrete(CommandIn::bind_path(path, bindings.clone()))
                    },
                    effect: None,
                })
                .collect();
            simulation.vacuum_commands.extend(
                T::VACUUM_COMMANDS
                    .iter()
                    .filter(|(path, _)| ports.contains(path))
                    .map(|&(path, target)| (target, ContinuousCommandIn::bind_path(path, bindings.clone()))),
            );
            simulation.vacuum_states = SensorOutput::bind_all(T::VACUUM_STATES, &bindings, ports);
            simulation.buttons = SensorOutput::bind_all(T::BUTTONS, &bindings, ports);
            simulation.motors.extend(
                T::MOTORS
                    .iter()
                    .filter(|(port, _)| ports.contains(port))
                    .map(|&(path, target)| (target, ContinuousCommandIn::bind_path(path, bindings.clone()))),
            );
            simulation.encoders = SensorOutput::bind_all(T::ENCODERS, &bindings, ports);
            simulation.batteries = SensorOutput::bind_all(T::BATTERIES, &bindings, ports);
            simulation.rgb = SensorOutput::bind_all(T::RGB, &bindings, ports);
            simulation.depth = SensorOutput::bind_all(T::DEPTH, &bindings, ports);
            simulation.bindings = Some(bindings);
            simulation
        }
    }

    impl<T: Mapping> Api for Simulation<T> {
        fn configuration() -> Option<&'static ConfigurationMetadata> {
            <T::Custom as Provider>::Settings::METADATA.as_ref()
        }

        fn configure(&mut self, values: &[f64]) -> Result<(), Error> {
            self.custom_settings = Some(<T::Custom as Provider>::Settings::from_values(values)?);
            Ok(())
        }
    }

    impl<T: Mapping> Driver for Simulation<T> {
        fn initialize(&mut self, context: &mut Context<'_>) -> Result<(), Error> {
            let settings = match self.custom_settings.take() {
                Some(settings) => settings,
                None => <T::Custom as Provider>::Settings::from_values(&[])?,
            };
            let bindings = self.bindings.as_ref().ok_or(Error::Unavailable)?;
            let ports = <T::Custom as Provider>::Ports::bind_path("", bindings.restrict(T::CUSTOM_PORTS));
            let mut custom = T::Custom::new(ports, settings)?;
            context.with_reserved_actuators(T::RESERVED, |context| custom.initialize(context))?;
            self.custom = Some(custom);
            Ok(())
        }

        fn stage_port(&mut self, command: &WireCommand) -> Result<(), Error> {
            self.bindings
                .as_ref()
                .ok_or(Error::Authority)?
                .stage_external::<T::Ports>(command)
        }

        fn read_port(&mut self, request: &PortRead) -> Result<Option<PortSample>, Error> {
            self.bindings
                .as_ref()
                .ok_or(Error::Authority)?
                .read_external::<T::Ports>(request)
        }

        fn tick(&mut self, context: &mut Context<'_>) -> Result<(), Error> {
            let custom = self.custom.as_mut().ok_or(Error::Unavailable)?;
            context.with_reserved_actuators(T::RESERVED, |context| custom.tick(context))?;
            for vacuum in &mut self.vacuum_states {
                vacuum.publish(vacuum.target.read(context), |port, measurement| {
                    port.publish_measurement(measurement, |state| state)
                })?;
            }
            for button in &mut self.buttons {
                button.publish(button.target.read(context), |port, measurement| {
                    port.publish_measurement(measurement, |pressed| ButtonState { pressed })
                })?;
            }
            for encoder in &mut self.encoders {
                encoder.publish(encoder.target.sample(context), |port, measurement| {
                    port.publish_measurement(measurement, |state| state)
                })?;
            }
            for battery in &mut self.batteries {
                battery.publish(battery.target.read(context), |port, measurement| {
                    port.publish_measurement(measurement, |state| state)
                })?;
            }
            for camera in &mut self.rgb {
                camera.publish(camera.target.read(context), |port, measurement| {
                    port.publish_measurement(measurement)
                })?;
            }
            for camera in &mut self.depth {
                camera.publish(camera.target.read(context), |port, measurement| {
                    port.publish_measurement(measurement)
                })?;
            }
            for (motor, input) in &mut self.motors {
                if let Some(command) = input.latest()? {
                    motor.request_velocity_until(
                        context,
                        command.value.velocity,
                        command.valid_until(),
                    )?;
                }
            }
            for light in &mut self.lights {
                light.tick(context)?;
            }
            for (vacuum, input) in &mut self.vacuum_commands {
                if let Some(command) = input.latest()? {
                    vacuum.set_until(context, command.value.engaged, command.valid_until())?;
                }
            }
            Ok(())
        }
    }
}
