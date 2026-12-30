//! Frequently used devices for the robot editor.
//! Match the installed release by identity. The normal Library placement path still
//! checks the selected source and Project before preview, confirmation and save.
use super::*;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Device {
    Motor,
    Camera,
}

impl Device {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Motor => "DDSM115",
            Self::Camera => "D435",
        }
    }

    fn uid(self) -> &'static str {
        match self {
            Self::Motor => "uid://ay63ydpgdvhy5in3z5g2cqyycq",
            Self::Camera => "uid://mdeldhfnzrd2jorvvybgifscti",
        }
    }
}

pub(crate) struct Choice {
    pub device: Device,
    project: Arc<Project>,
    pin: LibraryPin,
    source: PathBuf,
    revision: SourceDigest,
}

impl Choice {
    pub(crate) fn preview(
        &self,
        editor: &mut Editor,
        face: Option<crate::assembly_ui::Contact>,
    ) -> Result<(), String> {
        if editor
            .session
            .as_ref()
            .and_then(|session| session.project_manifest())
            != Some(&self.project.manifest)
            || editor.active.as_deref().and_then(project::directory)
                != self.project.manifest.parent()
            || editor
                .document()
                .is_none_or(|doc| !doc.can_include_components())
        {
            return Err("The robot changed. Choose the part again.".into());
        }
        crate::assembly_ui::dismiss_clean_occurrence(editor);
        crate::assembly_ui::place_library_definition(
            editor,
            self.source.clone(),
            Some(&self.pin),
            &self.project,
            self.revision,
        )?;
        use crate::assembly_ui::Face;
        let (preferred, other) = match (self.device, face) {
            (_, Some(face)) => (face, None),
            (Device::Motor, None) => (Face::Right.into(), Some(Face::Left)),
            (Device::Camera, None) => (Face::Top.into(), None),
        };
        preferred.preview(editor, self.device.label(), other);
        Ok(())
    }
}

type Choices = Arc<[Choice]>;

pub(crate) fn choices(ctx: &egui::Context, editor: &Editor) -> Option<Choices> {
    let path = editor.session.as_ref()?.project_manifest()?;
    let revision = editor.resolved.as_ref()?.project_manifests.get(path);
    let id = egui::Id::new(("device-choices", path, revision));
    if let Some(snapshot) = ctx.data(|d| d.get_temp::<Option<Choices>>(id)) {
        return snapshot;
    }
    let snapshot = discover_devices(path);
    ctx.data_mut(|d| d.insert_temp(id, snapshot.clone()));
    snapshot
}

fn discover_devices(manifest: &Path) -> Option<Choices> {
    let project = Arc::new(Project::open(manifest).ok()?);
    let (source, release) = if let Some(library) = &project.library {
        (
            library.release.available_source().ok()?,
            library.release.clone(),
        )
    } else {
        let catalog = crate::documents::library_catalog().ok()?;
        (catalog.source, catalog.release?)
    };
    let index = phoxal_tooling::library::Index::scan(&source).ok()?;
    let choices: Choices = [Device::Motor, Device::Camera]
        .into_iter()
        .filter_map(|device| {
            let uid = DefinitionUid::new(device.uid()).ok()?;
            let (_, entry) = index.by_uid(&uid).ok()?;
            if entry.kind != Kind::Component {
                return None;
            }
            let doc = crate::resolution::read_source(&entry.path).ok()?;
            Some(Choice {
                device,
                project: project.clone(),
                pin: LibraryPin {
                    uid,
                    release: release.clone(),
                },
                source: entry.path.clone(),
                revision: doc.digest(),
            })
        })
        .collect();
    (!choices.is_empty()).then_some(choices)
}
