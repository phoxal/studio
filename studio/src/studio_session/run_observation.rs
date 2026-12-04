//! Read-only queries over immutable Studio Run publications.
use std::path::PathBuf;
use std::sync::Arc;

use phoxal::{
    driver::SampleValue,
    model::identity::{InstanceId, ObjectId},
    physical::Validity,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{RunStatus, Session, hex};
use crate::{
    app::Editor,
    assembly::Address,
    resources::Origin,
    run::{Observation, Prepared},
    run_observation::{Diagnostic, Entry, battery_report, camera, system_power_report},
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
            Query::Camera { sensor } => camera::capture(&self.observation, &address(&sensor)?)?,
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
        let battery = battery_report(
            &self.prepared.powered.plan,
            &current.powered,
            &Origin {
                scope: address.scope,
                capability: address.object,
            },
        );
        if signals.is_empty()
            && reading.is_none()
            && pose.is_none()
            && system_power.is_none()
            && battery.is_none()
        {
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
        if let Some(battery) = battery {
            result["battery"] = battery;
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
