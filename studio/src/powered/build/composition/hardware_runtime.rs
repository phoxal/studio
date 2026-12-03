// Compiled into hardware applications with resources supplied by their owner.
mod hardware_runtime {
    use crate::system_ports::Bound;
    use phoxal::{
        api::{Api, Configuration, ConfigurationValue, Error},
        driver::{self, BoxedEntry, ConfigurationDescription, Context, Driver},
        hardware::{Ddsm115Drive, GpioInput, GpioOutput, Grants, Provider, ScopedGrants, SerialInput, SerialQuery, UsbDevice},
        port::{Bind, WireCommand},
    };
    use std::collections::BTreeSet;

    struct OccurrenceGrants<'a, T> {
        host: &'a mut T,
        scope: &'a [&'a str],
        pending: BTreeSet<&'a str>,
        failure: Option<String>,
    }

    impl<T: ScopedGrants> OccurrenceGrants<'_, T> {
        fn take<R>(
            &mut self,
            id: &str,
            acquire: impl FnOnce(&mut T, &[&str], &str) -> Result<R, String>,
        ) -> Result<R, String> {
            let result = if self.pending.contains(id) {
                acquire(self.host, self.scope, id)
            } else {
                Err(format!("Unexpected or duplicate hardware requirement {id}."))
            };
            match &result {
                Ok(_) => {
                    self.pending.remove(id);
                }
                Err(error) => {
                    self.failure.get_or_insert_with(|| error.clone());
                }
            }
            result
        }
    }

    impl<T: ScopedGrants> Grants for OccurrenceGrants<'_, T> {
        fn gpio_input(&mut self, id: &str) -> Result<GpioInput, String> {
            self.take(id, ScopedGrants::gpio_input)
        }

        fn gpio_output(&mut self, id: &str) -> Result<GpioOutput, String> {
            self.take(id, ScopedGrants::gpio_output)
        }

        fn serial_input(&mut self, id: &str) -> Result<SerialInput, String> {
            self.take(id, ScopedGrants::serial_input)
        }

        fn serial_query(&mut self, id: &str) -> Result<SerialQuery, String> {
            self.take(id, ScopedGrants::serial_query)
        }

        fn ddsm115_drive(&mut self, id: &str) -> Result<Ddsm115Drive, String> {
            self.take(id, ScopedGrants::ddsm115_drive)
        }

        fn usb_device(&mut self, id: &str) -> Result<UsbDevice, String> {
            self.take(id, ScopedGrants::usb_device)
        }
    }

    pub(super) fn bind_resources<P: Provider>(
        host: &mut impl ScopedGrants,
        scope: &[&str],
        expected: &[&str],
    ) -> Result<P::Resources, String> {
        let mut grants = OccurrenceGrants {
            host,
            scope,
            pending: expected.iter().copied().collect(),
            failure: None,
        };
        let result = P::bind_resources(&mut grants);
        let resources = grants
            .failure
            .map_or(result, Err)
            .map_err(|detail| format!("Hardware resources for {}: {detail}", scope.join("/")))?;
        if let Some(id) = grants.pending.first() {
            return Err(format!(
                "Hardware Driver {} did not bind hardware requirement {id}.",
                scope.join("/")
            ));
        }
        Ok(resources)
    }

    struct ProviderDriver<P> {
        provider: Option<P>,
        bindings: Option<Bound>,
    }

    impl<P> Default for ProviderDriver<P> {
        fn default() -> Self {
            Self {
                provider: None,
                bindings: None,
            }
        }
    }

    impl<P> Api for ProviderDriver<P> {}

    impl<P: Provider> Driver for ProviderDriver<P> {
        fn tick(&mut self, context: &mut Context<'_>) -> Result<(), Error> {
            self.provider.as_mut().ok_or(Error::Unavailable)?
                .tick(core::time::Duration::from_nanos(context.now_ns()))
        }

        fn stage_port(&mut self, command: &WireCommand) -> Result<(), Error> {
            self.bindings
                .as_ref()
                .ok_or(Error::Unavailable)?
                .stage_external::<P::Ports>(command)
        }
    }

    pub(super) fn hardware<P: Provider>(
        revision: [u8; 32],
        bindings: Bound,
        resources: P::Resources,
        selection: Option<(&str, &[ConfigurationValue])>,
        occurrence: &'static str,
    ) -> BoxedEntry {
        let schema = P::Settings::METADATA.as_ref().map(ConfigurationDescription::from);
        let settings = driver::resolve_configuration(schema.as_ref(), selection).and_then(|input| {
            let values = input.as_ref().map_or(&[][..], |input| input.values.as_slice());
            P::Settings::from_values(values).map_err(|error| format!("{error:?}"))
        }).map_err(|detail| format!("Hardware Driver {occurrence} settings: {detail}"));
        // Describe checks captured settings. Boot consumes the owned resources once.
        driver::instance_with_settings(revision, settings, move |settings| {
            let ports = P::Ports::bind_path("", bindings.clone());
            P::new(ports, resources, settings).map(|provider| ProviderDriver {
                provider: Some(provider),
                bindings: Some(bindings),
            }).map_err(|error| format!("Hardware Driver {occurrence} constructor: {error:?}"))
        })
    }
}
