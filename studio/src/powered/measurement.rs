use super::{Address, BTreeMap, Reading, Validity, VecDeque};
use crate::source::MeasurementModel;
use sha2::{Digest, Sha256};

pub(super) fn model<const N: usize>(
    configuration: &MeasurementModel<N>,
    address: &Address,
    seed: u64,
    sample_index: u64,
    truth: [f64; N],
) -> [f64; N] {
    let noise = configuration
        .noise
        .iter()
        .any(|amplitude| *amplitude > 0.)
        .then(|| {
            let mut hash = Sha256::new();
            hash.update(b"phoxal.measurement.uniform.v1");
            hash.update((N as u64).to_le_bytes());
            hash.update(seed.to_le_bytes());
            hash.update(sample_index.to_le_bytes());
            for part in &address.scope {
                hash.update(part.as_str());
                hash.update([0]);
            }
            hash.update(address.object.as_str());
            hash.finalize()
        });
    std::array::from_fn(|axis| {
        let bias = configuration.bias[axis];
        let amplitude = configuration.noise[axis];
        if bias == 0. && amplitude == 0. {
            return truth[axis];
        }
        let jitter = noise.as_ref().map_or(0., |bytes| {
            let bits = u32::from_le_bytes(bytes[axis * 4..axis * 4 + 4].try_into().unwrap());
            (2. * f64::from(bits) / f64::from(u32::MAX) - 1.) * amplitude
        });
        truth[axis] + bias + jitter
    })
}

pub(super) fn range(
    sensor: &crate::source::PerceptionSensor,
    address: &Address,
    seed: u64,
    sample_index: u64,
    scan: &mut phoxal::physical::RangeScan,
) {
    let accuracy = sensor.range_measurement;
    for (ray, displacement) in scan.returns.iter_mut().enumerate() {
        let Some(distance) = displacement else {
            continue;
        };
        let noise = accuracy.error_m.max(distance.0 * accuracy.error_ratio);
        let [value] = model(
            &MeasurementModel {
                noise: [noise],
                ..MeasurementModel::default()
            },
            address,
            seed,
            sample_index
                .wrapping_mul(phoxal::physical::MAX_SCAN_RAYS as u64)
                .wrapping_add(ray as u64),
            [distance.0],
        );
        let step = accuracy.resolution_m;
        let value = if step > 0. {
            (value / step).round() * step
        } else {
            value
        };
        distance.0 = value.clamp(sensor.min_m, sensor.max_m);
    }
}

pub(super) fn saturate<const N: usize>(mut value: [f64; N], range: Option<[f64; N]>) -> [f64; N] {
    if let Some(range) = range {
        for (value, limit) in value.iter_mut().zip(range) {
            *value = value.clamp(-limit, limit);
        }
    }
    value
}

pub(super) struct Acquisition<T> {
    pub powered: bool,
    pub now_ns: u64,
    pub freshness_ns: u64,
    pub delay_ns: u64,
    /// An outer None means that hardware did not sample on this logical boundary.
    pub sample: Option<Option<T>>,
}

pub(super) type Pending<T> = BTreeMap<Address, VecDeque<Reading<T>>>;

pub(super) fn invalidate_unpowered<T>(
    readings: &mut BTreeMap<Address, Reading<T>>,
    now_ns: u64,
    has_power: impl Fn(&Address) -> bool,
) {
    for (address, reading) in readings {
        if !has_power(address) {
            reading.invalidate(Validity::Unpowered);
            reading.valid_until_ns = reading.valid_until_ns.min(now_ns);
        }
    }
}

fn mark_unpowered<T>(readings: &mut BTreeMap<Address, Reading<T>>, address: Address, now_ns: u64) {
    let reading = readings.entry(address).or_insert(Reading {
        value: None,
        sampled_at_ns: now_ns,
        delivered_at_ns: now_ns,
        valid_until_ns: now_ns,
        validity: Validity::Unpowered,
    });
    reading.value = None;
    reading.validity = Validity::Unpowered;
    reading.valid_until_ns = reading.valid_until_ns.min(now_ns);
}

pub(super) fn retire_unpowered<T>(
    waiting: &mut Pending<T>,
    readings: &mut BTreeMap<Address, Reading<T>>,
    now_ns: u64,
    has_power: impl Fn(&Address) -> bool,
) {
    waiting.retain(|address, queue| {
        if has_power(address) {
            true
        } else {
            if !queue.is_empty() {
                mark_unpowered(readings, address.clone(), now_ns);
            }
            false
        }
    });
}

pub(super) fn update<T>(
    readings: &mut BTreeMap<Address, Reading<T>>,
    waiting: &mut Pending<T>,
    address: Address,
    acquisition: Acquisition<T>,
) -> Result<(), String> {
    let Acquisition {
        powered,
        now_ns,
        freshness_ns,
        delay_ns,
        sample,
    } = acquisition;
    if !powered {
        waiting.remove(&address);
        mark_unpowered(readings, address, now_ns);
        return Ok(());
    }
    if let Some(value) = sample {
        let reading = Reading {
            validity: if value.is_some() {
                Validity::Fresh
            } else {
                Validity::Unavailable
            },
            value,
            sampled_at_ns: now_ns,
            delivered_at_ns: now_ns
                .checked_add(delay_ns)
                .ok_or("Measurement delivery time overflow")?,
            valid_until_ns: now_ns
                .checked_add(freshness_ns)
                .ok_or("Measurement expiry overflow")?,
        };
        if delay_ns == 0 {
            readings.insert(address, reading);
            return Ok(());
        }
        waiting
            .entry(address.clone())
            .or_default()
            .push_back(reading);
    }
    if let Some(queue) = waiting.get_mut(&address)
        && queue
            .front()
            .is_some_and(|reading| reading.delivered_at_ns <= now_ns)
    {
        readings.insert(address, queue.pop_front().unwrap());
    } else if let Some(reading) = readings.get_mut(&address)
        && now_ns >= reading.valid_until_ns
    {
        reading.value = None;
        reading.validity = Validity::Expired;
    }
    Ok(())
}
