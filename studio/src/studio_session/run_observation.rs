//! Read-only queries over immutable Studio Run publications.
use std::path::PathBuf;
use std::sync::Arc;

use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
use phoxal::{
    driver::SampleValue,
    model::identity::{InstanceId, ObjectId},
    physical::{CameraFrame, CameraPixels, Validity},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{RunStatus, Session, hex};
use crate::{
    app::Editor,
    assembly::Address,
    run::{Observation, Prepared},
    run_observation::{Diagnostic, Entry, system_power_report},
};

const DIAGNOSTIC_BYTES: usize = 40 * 1024;

#[derive(Deserialize, Serialize)]
pub(crate) enum Query {
    Observe {
        target: String,
    },
    Diagnostics {
        host: Option<String>,
        port: Option<String>,
        from_ns: u64,
        to_ns: u64,
        limit: u16,
    },
    Camera {
        sensor: String,
    },
}

#[derive(Deserialize, Serialize)]
pub(super) struct Request {
    pub entry: PathBuf,
    pub query: Query,
}

pub(super) struct Published {
    session: Session,
    status: RunStatus,
    prepared: Arc<Prepared>,
    observation: Arc<Observation>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Report {
    pub data: Value,
    pub png_bytes: usize,
}

impl Published {
    pub(super) fn read(
        editor: &Editor,
        session: Option<Session>,
        entry: &std::path::Path,
    ) -> Result<Self, String> {
        let session = session
            .filter(|session| session.run_entry() == entry)
            .ok_or("The Studio session changed its open document. Select it again.")?;
        let run = &editor.run;
        let prepared = run
            .state
            .prepared
            .as_ref()
            .filter(|prepared| prepared.root.entry == session.run_entry())
            .cloned()
            .ok_or(
                "Start a simulation in the selected Studio session before reading observations.",
            )?;
        let observation = run
            .state
            .observation
            .clone()
            .ok_or("The Run has not published its first observation.")?;
        let status = RunStatus::from_readout(run.preparing, &run.state);
        Ok(Self {
            session,
            status,
            prepared,
            observation,
        })
    }

    pub(super) fn answer(&self, query: Query) -> Result<(Report, Vec<u8>), String> {
        let (observation, png) = match query {
            Query::Observe { target } => (self.observe(&target)?, Vec::new()),
            Query::Diagnostics {
                host,
                port,
                from_ns,
                to_ns,
                limit,
            } => (
                self.diagnostics(host.as_deref(), port.as_deref(), from_ns, to_ns, limit)?,
                Vec::new(),
            ),
            Query::Camera { sensor } => self.camera(&sensor)?,
        };
        let current = &self.observation;
        Ok((
            Report {
                data: json!({
                    "session": self.session.id,
                    "entry": self.session.entry,
                    "temporary_preview": self.session.preview_world.is_some(),
                    "origin": "simulation",
                    "run": current.identity.run.to_string(),
                    "generation": current.identity.generation.get(),
                    "configuration": hex(current.identity.configuration.as_bytes()),
                    "status": self.status,
                    "tick": current.tick,
                    "time_ns": current.time_ns,
                    "observation": observation,
                }),
                png_bytes: png.len(),
            },
            png,
        ))
    }

    fn observe(&self, target: &str) -> Result<Value, String> {
        let address = address(target)?;
        let current = &self.observation;
        let frame = current
            .trace
            .as_ref()
            .map(|trace| {
                let recent = trace
                    .recent
                    .try_lock()
                    .map_err(|_| "Studio is updating recent observations. Retry.")?;
                Ok::<_, String>(
                    recent
                        .frames
                        .iter()
                        .rev()
                        .find(|frame| frame.time_ns <= current.time_ns)
                        .cloned(),
                )
            })
            .transpose()?
            .flatten();
        let signals = frame
            .as_ref()
            .into_iter()
            .flat_map(|frame| &frame.signals)
            .filter(|signal| signal.entity == target)
            .map(|signal| json!({
                "group": signal.group,
                "label": signal.label,
                "value": signal.reading.as_ref().is_none_or(|reading| reading.validity == Validity::Fresh)
                    .then_some(signal.value),
                "reading": signal.reading,
            }))
            .collect::<Vec<_>>();
        let reading = reading(current, &address);
        let pose = current.poses.get(&address).map(|pose| {
            json!({
                "position_m": pose.position,
                "rotation_xyzw": pose.rotation,
            })
        });
        let system_power = InstanceId::new(address.object.as_str())
            .ok()
            .and_then(|id| {
                let mut scope = address.scope.clone();
                scope.push(id);
                let system = self.prepared.root.system_owner(&scope)?;
                (system.path.instances == scope).then(|| {
                    system_power_report(&self.prepared.powered.plan, &current.powered, &scope)
                })
            });
        if signals.is_empty() && reading.is_none() && pose.is_none() && system_power.is_none() {
            return Err(format!(
                "No observation for {target} in the published Run snapshot."
            ));
        }
        let mut result = json!({
            "target": target,
            "pose": pose,
            "reading": reading,
            "signals_time_ns": frame.as_ref().map(|frame| frame.time_ns),
            "signals": signals,
        });
        if let Some(power) = system_power {
            result["system_power"] = power;
        }
        Ok(result)
    }

    fn diagnostics(
        &self,
        host: Option<&str>,
        port: Option<&str>,
        from_ns: u64,
        to_ns: u64,
        limit: u16,
    ) -> Result<Value, String> {
        if from_ns > to_ns {
            return Err("Start time must be at or before end time.".into());
        }
        if !(1..=100).contains(&limit) {
            return Err("Use a diagnostic limit between 1 and 100.".into());
        }
        let current = &self.observation;
        let trace = current
            .trace
            .as_ref()
            .ok_or("The Run has no recent diagnostic history.")?;
        let (mut entries, evicted, evicted_ports) = {
            let recent = trace
                .recent
                .try_lock()
                .map_err(|_| "Studio is updating recent diagnostics. Retry.")?;
            (
                recent.entries(),
                recent.evicted_entries(),
                recent.evicted_ports(),
            )
        };
        entries.retain(|entry| entry.time_ns <= current.time_ns);
        entries.sort_by_key(|entry| entry.time_ns);
        let oldest = entries.first().map(|entry| entry.time_ns);
        let oldest_port = entries
            .iter()
            .find(|entry| matches!(entry.diagnostic, Some(Diagnostic::PortTransfer(_))))
            .map(|entry| entry.time_ns);
        let mut omitted = 0_u64;
        let mut unknown_gaps = 0_u64;
        entries.retain(|entry| {
            if !(from_ns..=to_ns).contains(&entry.time_ns) {
                return false;
            }
            if let Some(Diagnostic::PortTrafficDropped { count, unknown_gap }) = &entry.diagnostic {
                omitted = omitted.saturating_add(*count);
                unknown_gaps += u64::from(*unknown_gap);
            }
            entry.matches_diagnostics(host, port)
        });
        let matched = entries.len();
        let entries = entries
            .into_iter()
            .skip(matched.saturating_sub(usize::from(limit)))
            .map(|entry| entry.as_ref().clone())
            .collect();
        let entries = within_budget(entries)?;
        Ok(json!({
            "host": host,
            "port": port,
            "matched_entries": matched,
            "truncated": matched > entries.len(),
            "evicted_entries": evicted,
            "evicted_port_entries": evicted_ports,
            "omitted_port_transfers": omitted,
            "unknown_port_capture_gaps": unknown_gaps,
            "oldest_retained_time_ns": oldest,
            "oldest_retained_port_time_ns": oldest_port,
            "driver_log_buffer_evictions": current.powered.dropped_logs.values().copied().fold(0, u64::saturating_add),
            "entries": entries,
        }))
    }

    fn camera(&self, sensor: &str) -> Result<(Value, Vec<u8>), String> {
        let address = address(sensor)?;
        let reading = self
            .observation
            .powered
            .perception
            .get(&address)
            .filter(|reading| reading.validity == Validity::Fresh);
        let Some((reading, SampleValue::Camera(frame))) =
            reading.and_then(|reading| reading.value.as_ref().map(|frame| (reading, frame)))
        else {
            return Err(format!(
                "No fresh camera frame for {sensor} in the published Run snapshot."
            ));
        };
        let (png, format) = encode_camera(frame)?;
        Ok((
            json!({
                "sensor": sensor, "width": frame.width, "height": frame.height, "pixel_format": format,
                "intrinsics_fx_fy_cx_cy_px": frame.intrinsics,
                "sampled_at_ns": reading.sampled_at_ns, "delivered_at_ns": reading.delivered_at_ns,
                "valid_until_ns": reading.valid_until_ns,
            }),
            png,
        ))
    }
}

fn encode_camera(frame: &CameraFrame) -> Result<(Vec<u8>, &'static str), String> {
    if !frame.valid() {
        return Err("The published camera frame is invalid.".into());
    }
    let mut png = Vec::new();
    let encoder = PngEncoder::new(&mut png);
    let (width, height) = (u32::from(frame.width), u32::from(frame.height));
    let format = match &frame.pixels {
        CameraPixels::Rgb(pixels) => {
            encoder
                .write_image(
                    pixels.as_flattened(),
                    width,
                    height,
                    ExtendedColorType::Rgb8,
                )
                .map_err(|error| error.to_string())?;
            "rgb8_srgb"
        }
        CameraPixels::Depth(pixels) => {
            let bytes = pixels
                .iter()
                .flat_map(|value| value.to_ne_bytes())
                .collect::<Vec<_>>();
            encoder
                .write_image(&bytes, width, height, ExtendedColorType::L16)
                .map_err(|error| error.to_string())?;
            "depth_mm_u16_zero_is_no_return"
        }
    };
    Ok((png, format))
}

fn address(target: &str) -> Result<Address, String> {
    let mut segments = target.split('/').collect::<Vec<_>>();
    let object = ObjectId::new(segments.pop().unwrap_or_default())
        .map_err(|_| "Use a case-sensitive occurrence address such as rover/camera/rgb.")?;
    let scope = segments
        .into_iter()
        .map(InstanceId::new)
        .collect::<Result<_, _>>()
        .map_err(|_| "Use a case-sensitive occurrence address such as rover/camera/rgb.")?;
    Ok(Address { scope, object })
}

fn sensor_reading<T>(
    reading: &crate::powered::Reading<T>,
    kind: &str,
    value: Option<Value>,
) -> Value {
    json!({
        "kind": kind, "value": value.filter(|_| reading.validity == Validity::Fresh), "validity": reading.validity,
        "sampled_at_ns": reading.sampled_at_ns, "delivered_at_ns": reading.delivered_at_ns,
        "valid_until_ns": reading.valid_until_ns,
    })
}

fn reading(current: &Observation, address: &Address) -> Option<Value> {
    let powered = &current.powered;
    if let Some(reading) = powered.perception.get(address) {
        let (kind, value) = match reading.value.as_ref() {
            Some(SampleValue::Camera(frame)) => (
                "camera",
                Some(json!({
                    "width": frame.width, "height": frame.height, "intrinsics_fx_fy_cx_cy_px": frame.intrinsics,
                })),
            ),
            Some(value) => ("perception", Some(json!(value))),
            None => ("perception", None),
        };
        return Some(sensor_reading(reading, kind, value));
    }
    if let Some(reading) = powered.encoders.get(address) {
        return Some(sensor_reading(
            reading,
            "encoder",
            reading.value.map(|value| {
                json!({
                    "position": value.position, "velocity": value.velocity
                })
            }),
        ));
    }
    if let Some(reading) = powered.imus.get(address) {
        return Some(sensor_reading(
            reading,
            "imu",
            reading.value.as_ref().map(|value| json!(value)),
        ));
    }
    if let Some(reading) = powered.contacts.get(address) {
        return Some(sensor_reading(
            reading,
            "contact",
            reading.value.map(|value| json!(value)),
        ));
    }
    None
}

fn within_budget(entries: Vec<Entry>) -> Result<Vec<Entry>, String> {
    let mut bytes = 0;
    let mut result = Vec::with_capacity(entries.len());
    for entry in entries.into_iter().rev() {
        let size = serde_json::to_vec(&entry)
            .map_err(|error| error.to_string())?
            .len()
            + 1;
        if bytes + size > DIAGNOSTIC_BYTES {
            break;
        }
        bytes += size;
        result.push(entry);
    }
    result.reverse();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a provisioned managed build and runtime environment"]
    fn recent_run_observes_port_traffic_without_a_persistent_recording() {
        use crate::run::{Prepared, Simulation};
        use phoxal::model::identity::RunGeneration;
        use std::sync::atomic::AtomicBool;

        let entry =
            crate::test_data::path("examples/getting-started/light-strip/blinker/scene.xml");
        let prepared = Prepared::capture(&entry, &AtomicBool::new(false)).unwrap();
        let mut simulation = Simulation::new(prepared.clone(), RunGeneration::INITIAL).unwrap();
        simulation.observe();
        for _ in 0..520 {
            simulation.step().unwrap();
        }
        let observation = Arc::new(simulation.observation());
        assert!(observation.powered.host_faults.is_empty());
        let published = Published {
            session: Session {
                id: uuid::Uuid::new_v4(),
                project: entry.parent().unwrap().into(),
                package: entry.parent().unwrap().into(),
                entry,
                name: "Light strip".into(),
                definition_uid: None,
                definition_version: "0.1.0".into(),
                document_revision: String::new(),
                dirty: false,
                recovery_pending: false,
                run_status: RunStatus::Paused,
                preview_world: None,
            },
            status: RunStatus::Paused,
            prepared,
            observation,
        };
        let port = "strip/blinker/light.set";
        let report = published
            .diagnostics(None, Some(port), 0, u64::MAX, 2)
            .unwrap();
        let entries = report["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 2, "{report}");
        assert_eq!(report["omitted_port_transfers"], 0);
        assert_eq!(report["unknown_port_capture_gaps"], 0);
        for (entry, on) in entries.iter().zip([true, false]) {
            let transfer = &entry["diagnostic"]["PortTransfer"];
            assert_eq!(transfer["delivery"], "Command", "{entry}");
            assert_eq!(transfer["payload"]["on"], on, "{entry}");
            assert_eq!(
                transfer["from"]["Program"]["host"],
                transfer["to"]["Program"]["host"]
            );
        }
        let unmatched = published
            .diagnostics(None, Some("blinker.light.set"), 0, u64::MAX, 2)
            .unwrap();
        assert_eq!(unmatched["matched_entries"], 0);
    }

    #[test]
    fn camera_png_keeps_rgb_and_sixteen_bit_depth_values() {
        let mut frame = CameraFrame {
            width: 3,
            height: 1,
            intrinsics: [2., 2., 1.5, 0.5],
            pixels: CameraPixels::Depth(Arc::from([0, 1939, u16::MAX])),
        };
        let (png, format) = encode_camera(&frame).unwrap();
        assert_eq!(format, "depth_mm_u16_zero_is_no_return");
        let decoded = image::load_from_memory(&png).unwrap().into_luma16();
        assert_eq!(decoded.dimensions(), (3, 1));
        assert_eq!(decoded.as_raw(), &[0, 1939, u16::MAX]);

        frame.pixels = CameraPixels::Rgb(Arc::from([[255, 2, 3], [4, 5, 6], [0, 0, 0]]));
        let (png, format) = encode_camera(&frame).unwrap();
        assert_eq!(format, "rgb8_srgb");
        assert_eq!(
            image::load_from_memory(&png).unwrap().into_rgb8().as_raw(),
            &[255, 2, 3, 4, 5, 6, 0, 0, 0]
        );
        frame.width = 2;
        assert!(encode_camera(&frame).is_err());
    }

    #[test]
    fn diagnostics_keep_the_latest_entries_within_the_reply_budget() {
        let entry = |time_ns, message| Entry {
            time_ns,
            message,
            scope: Vec::new(),
            level: "INFO".into(),
            log: true,
            target_scope: Vec::new(),
            diagnostic: None,
        };
        let result = within_budget(vec![
            entry(1, "x".repeat(DIAGNOSTIC_BYTES)),
            entry(2, "recent".into()),
            entry(3, "latest".into()),
        ])
        .unwrap();
        assert_eq!(
            result.iter().map(|entry| entry.time_ns).collect::<Vec<_>>(),
            [2, 3]
        );
    }
}
