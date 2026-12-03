//! Temporary plot selections for the current free Run and Scenario capture.

use crate::run_observation::{Signal, SignalGroup};
use phoxal::model::identity::{ConfigurationDigest, ExecutionIdentity, RunId};

pub(crate) const MAX_PLOT_PINS: usize = 16;

#[derive(Clone, Copy)]
pub(crate) enum PlotLane {
    Free,
    Scenario,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct SignalKey {
    pub(crate) entity: String,
    pub(crate) group: SignalGroup,
    pub(crate) label: String,
}

impl From<&Signal> for SignalKey {
    fn from(signal: &Signal) -> Self {
        Self {
            entity: signal.entity.clone(),
            group: signal.group,
            label: signal.label.clone(),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Pin {
    pub(crate) key: SignalKey,
    pub(crate) title: String,
}

#[derive(Default)]
pub(crate) struct CapturePins {
    capture: Option<(RunId, ConfigurationDigest)>,
    items: Vec<Pin>,
}

impl CapturePins {
    pub(super) fn for_capture(&mut self, capture: &ExecutionIdentity) -> &mut Self {
        // Reset starts a new trace generation with the same configured Run and signal keys.
        if self.capture.as_ref().is_none_or(|(run, configuration)| {
            *run != capture.run || *configuration != capture.configuration
        }) {
            self.capture = Some((capture.run.clone(), capture.configuration));
            self.items.clear();
        }
        self
    }

    pub(crate) fn items(&self) -> &[Pin] {
        &self.items
    }

    pub(crate) fn add(&mut self, pin: Pin) -> Result<bool, &'static str> {
        if self.items.iter().any(|current| current.key == pin.key) {
            return Ok(false);
        }
        if self.items.len() == MAX_PLOT_PINS {
            return Err("The plot is full. Remove a pinned signal to add another.");
        }
        self.items.push(pin);
        Ok(true)
    }

    pub(crate) fn remove(&mut self, key: &SignalKey) -> bool {
        let before = self.items.len();
        self.items.retain(|pin| pin.key != *key);
        self.items.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis_ui::State;
    use phoxal::model::identity::RunGeneration;

    fn capture(id: &str, config: &[u8]) -> ExecutionIdentity {
        ExecutionIdentity {
            run: RunId::new(id).unwrap(),
            configuration: ConfigurationDigest::capture(config),
            generation: RunGeneration::INITIAL,
        }
    }

    fn pin(entity: &str, group: SignalGroup) -> Pin {
        let signal = Signal {
            entity: entity.into(),
            group,
            label: "Speed (m/s)".into(),
            value: 0.,
            reading: None,
        };
        Pin {
            key: SignalKey::from(&signal),
            title: "Wheel".into(),
        }
    }

    #[test]
    fn pins_persist_through_reset_and_remain_local_to_the_run_and_presentation() {
        let mut state = State::default();
        let free = capture("run_free", b"free world");
        let scenario = capture("run_case", b"scenario case");
        let left = pin("robot/left/wheel", SignalGroup::Motion);
        let right = pin("robot/right/wheel", SignalGroup::Motion);
        assert_eq!(
            state.plot_pins(PlotLane::Free, &free).add(left.clone()),
            Ok(true)
        );
        assert_eq!(
            state
                .plot_pins(PlotLane::Scenario, &scenario)
                .add(right.clone()),
            Ok(true)
        );

        let reset = ExecutionIdentity {
            generation: free.generation.successor().unwrap(),
            ..free.clone()
        };
        let items = state.plot_pins(PlotLane::Free, &reset).items();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].key, left.key);
        assert_eq!(
            state.plot_pins(PlotLane::Scenario, &scenario).items()[0].key,
            right.key
        );

        let replacement = capture("run_next", b"free world");
        assert!(
            state
                .plot_pins(PlotLane::Free, &replacement)
                .items()
                .is_empty()
        );
        assert!(state.plot_pins(PlotLane::Free, &free).items().is_empty());
        assert_eq!(
            state.plot_pins(PlotLane::Scenario, &scenario).items()[0].key,
            right.key
        );
        let other_config = capture("run_case", b"another configuration");
        assert!(
            state
                .plot_pins(PlotLane::Scenario, &other_config)
                .items()
                .is_empty()
        );
    }

    #[test]
    fn pins_deduplicate_exact_series_in_insertion_order_and_bound_storage() {
        let mut pins = CapturePins::default();
        let left = pin("robot/left/wheel", SignalGroup::Motion);
        let right = pin("robot/right/wheel", SignalGroup::Motion);
        let other_group = pin("robot/left/wheel", SignalGroup::Actuation);
        for value in [&left, &right, &other_group] {
            assert_eq!(pins.add(value.clone()), Ok(true));
        }
        assert_eq!(pins.add(left.clone()), Ok(false));
        assert_eq!(pins.items().len(), 3);
        assert_eq!(pins.items()[1].key, right.key);
        assert!(pins.remove(&right.key));
        assert!(!pins.remove(&right.key));
        assert_eq!(pins.items()[1].key, other_group.key);

        for index in 2..MAX_PLOT_PINS {
            assert_eq!(
                pins.add(pin(&format!("robot/wheel_{index}"), SignalGroup::Motion)),
                Ok(true)
            );
        }
        assert_eq!(pins.items().len(), MAX_PLOT_PINS);
        assert_eq!(pins.add(left), Ok(false));
        assert!(pins.add(right).is_err());
    }
}
