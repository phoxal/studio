//! Device addresses and names are stable until the authored room or capture changes.
//! Values, tuning and permissions always come from the displayed frame.
use super::{Address, Editor, InstanceId, Mode, Prepared, Purpose, manual};
use crate::{
    run::{self, Equipment},
    source::{Kind, Placement},
};
use phoxal::model::identity::ObjectId;
use std::sync::{Arc, Weak};

pub(crate) struct Object {
    pub id: ObjectId,
    pub name: String,
    pub kind: Kind,
    pub detail: &'static str,
    pub summary: String,
}

pub(super) struct Robot {
    pub label: String,
    pub id: InstanceId,
    pub pair: Option<[Address; 2]>,
    pub cameras: Vec<Arc<crate::viewport::optics::Lens>>,
    pub devices: manual::Devices,
}

#[derive(Default)]
pub(in crate::run_ui) struct Catalog {
    revision: Option<u64>,
    source: Weak<Prepared>,
    objects: Arc<[Object]>,
    robots: Arc<[Robot]>,
}

fn summary(parts: &Equipment, kind: Kind) -> String {
    if !parts.interactive() {
        return match (kind, parts.solids) {
            (Kind::System, _) => "No devices yet".into(),
            (_, 1) => "1 solid".into(),
            (_, count) => format!("{count} solids"),
        };
    }
    let mut list = Vec::new();
    for (count, label) in [
        (parts.actuators, "actuator"),
        (parts.lights, "light"),
        (parts.grippers, "gripper"),
    ] {
        match count {
            0 => (),
            1 => list.push(format!("1 {label}")),
            _ => list.push(format!("{count} {label}s")),
        }
    }
    if parts.cameras {
        list.push("Camera".into());
    }
    if parts.range {
        list.push("Range sensor".into());
    }
    list.join(" · ")
}

impl Catalog {
    fn authored(editor: &mut Editor) -> &Self {
        let catalog = &mut editor.run.inspector.controls;
        if catalog.revision == Some(editor.revision) {
            return catalog;
        }
        let Some((root, graph)) = editor.resolved.as_ref().zip(editor.graph.as_ref()) else {
            *catalog = Self::default();
            return catalog;
        };
        let devices = run::equipment(root);
        let mut objects = Vec::with_capacity(devices.len());
        let local: std::collections::BTreeSet<_> = root
            .root()
            .definition()
            .children()
            .iter()
            .map(|child| &child.id)
            .collect();
        for occurrence in &root.occurrences {
            let [id] = occurrence.path.instances.as_slice() else {
                continue;
            };
            let kind = root.definitions[&occurrence.source].document.kind();
            objects.push(Object {
                id: ObjectId::new(id.as_str()).expect("validated participant"),
                name: graph.scope_name(std::slice::from_ref(id)).into(),
                kind,
                detail: if !local.contains(id) {
                    "From Scene"
                } else if matches!(occurrence.placement, Placement::Free) {
                    "Free"
                } else {
                    "Fixed"
                },
                summary: devices
                    .get(id)
                    .map(|d| summary(d, kind))
                    .unwrap_or_default(),
            });
        }
        *catalog = Self {
            revision: Some(editor.revision),
            objects: objects.into(),
            robots: devices
                .into_iter()
                .filter(|(_, part)| part.interactive())
                .map(|(id, _)| Robot {
                    label: graph.scope_name(std::slice::from_ref(id)).into(),
                    pair: crate::setup::starter::drive_pair(root, id),
                    id: id.clone(),
                    cameras: Vec::new(),
                    devices: Default::default(),
                })
                .collect(),
            ..Default::default()
        };
        catalog
    }

    pub(super) fn for_editor(editor: &mut Editor) -> Arc<[Robot]> {
        if !crate::viewport::runtime(editor) {
            return Self::authored(editor).robots.clone();
        }
        let Some(source) = editor
            .displayed_run()
            .prepared
            .clone()
            .filter(|_| editor.displayed_capture().is_some())
        else {
            return Arc::default();
        };
        let catalog = &mut editor.run.inspector.controls;
        if !catalog.source.ptr_eq(&Arc::downgrade(&source)) {
            *catalog = Self {
                source: Arc::downgrade(&source),
                robots: source
                    .subjects
                    .iter()
                    .map(|id| Robot {
                        label: source.graph.scope_name(std::slice::from_ref(id)).into(),
                        id: id.clone(),
                        pair: crate::setup::starter::drive_pair(&source.root, id),
                        cameras: crate::viewport::optics::lenses(
                            &source.root,
                            &source.graph,
                            std::slice::from_ref(id),
                        ),
                        devices: manual::Devices::for_subject(&source, id),
                    })
                    .collect(),
                ..Default::default()
            };
        }
        catalog.robots.clone()
    }
}

pub(crate) fn objects(editor: &mut Editor) -> Arc<[Object]> {
    Catalog::authored(editor).objects.clone()
}

/// Highlight a single first action when the drive pad can start the room.
pub(in crate::run_ui) fn offers_first_drive(editor: &mut Editor) -> bool {
    if editor.run.state.mode != Mode::Stopped || editor.run.purpose != Purpose::Manual {
        return false;
    }
    let robots = Catalog::authored(editor).robots.clone();
    robots.iter().any(|r| {
        r.pair.is_some() && (robots.len() == 1 || Some(&r.id) == editor.run.subject.as_ref())
    })
}
