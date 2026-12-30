//! The bundled room is an immutable template. Its upstream identities also bind
//! the starter's human controls, independently of names, locations and labels.
use crate::{
    resolution::ResolvedRoot,
    source::{Edit, Reference, SourceDocument},
};
use phoxal::model::identity::{DefinitionUid, InstanceId, SourceDigest};
use phoxal_tooling::format::xml::Syntax;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

const MANIFEST: &str = include_str!("../../assets/starter/project.xml");
const ROOM: &str = include_str!("../../assets/starter/scenario.xml");
const ROVER: &str = include_str!("../../assets/starter/system.xml");
const FILES: [(&str, &str); 4] = [
    ("scenario.xml", ROOM),
    ("system.xml", ROVER),
    (
        "components/chassis/component.xml",
        include_str!("../../assets/starter/components/chassis/component.xml"),
    ),
    (
        "components/crate/component.xml",
        include_str!("../../assets/starter/components/crate/component.xml"),
    ),
];

fn fresh() -> Result<DefinitionUid, String> {
    DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes()).map_err(|error| error.to_string())
}

/// Publish the room only after the document is ready to use.
pub(crate) fn stage(parent: &Path) -> Result<tempfile::TempDir, String> {
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let staging = tempfile::Builder::new()
        .prefix("room-")
        .tempdir_in(parent)
        .map_err(|e| e.to_string())?;
    let mut ids = BTreeMap::new();
    let mut files = Vec::new();
    for (name, xml) in FILES {
        let template = SourceDocument::parse(xml).map_err(|e| e.to_string())?;
        let uid = fresh()?;
        ids.insert(
            template
                .header()
                .uid
                .clone()
                .ok_or("Missing starter identity.")?,
            uid.clone(),
        );
        files.push((staging.path().join(name), template, uid));
    }
    for (path, template, uid) in files {
        let mut copy = template.customize(&uid).map_err(|e| e.to_string())?;
        for child in template.definition().children() {
            if matches!(child.reference, Reference::Owned(_))
                && let Some(original) = &child.expected_uid
            {
                let mut local = child.clone();
                local.expected_uid =
                    Some(ids.get(original).ok_or("Unknown starter part.")?.clone());
                copy = copy
                    .apply(&Edit::ReplaceInclude(local))
                    .map_err(|e| e.to_string())?;
            }
        }
        fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::write(&path, copy.write()).map_err(|e| e.to_string())?;
    }
    let project = Syntax::parse(MANIFEST)
        .map_err(|e| e.to_string())?
        .set_attribute(0, "uid", fresh()?.as_str())
        .map_err(|e| e.to_string())?;
    fs::write(staging.path().join("project.xml"), project.source()).map_err(|e| e.to_string())?;
    // A source build can start before its Library has been installed.
    // Explain the missing release once, before resolving each dependent part.
    let project = phoxal_tooling::project::Project::open(staging.path())?;
    if let Some(pin) = project.library
        && let Err(error) = pin.release.available_source()
    {
        tracing::warn!(%error, "Missing starter Library");
        return Err(format!(
            "The starter rover needs Phoxal Library {}. The packaged app includes it.\nFor a source build, follow “Build from source” in the Studio README, then choose Open → Open starter room.",
            pin.release.tag()
        ));
    }
    Ok(staging)
}

#[cfg(test)]
pub(crate) fn instantiate(parent: &Path) -> Result<PathBuf, String> {
    Ok(stage(parent)?.keep().join("scenario.xml"))
}

/// Only private rooms generated in this process can participate. An applied
/// design copy stays protected until the room has a successful first save.
pub(crate) struct InitialFiles {
    pub(crate) folder: PathBuf,
    originals: BTreeMap<PathBuf, SourceDigest>,
    pub(crate) retain_until_saved: bool,
}

impl InitialFiles {
    pub(crate) fn record(entry: &Path, retain_until_saved: bool) -> Option<Self> {
        let folder = entry.parent()?.canonicalize().ok()?;
        let originals = Self::snapshot(&folder)?;
        Some(Self {
            folder,
            originals,
            retain_until_saved,
        })
    }

    fn snapshot(folder: &Path) -> Option<BTreeMap<PathBuf, SourceDigest>> {
        if folder.canonicalize().ok()?.as_path() != folder {
            return None;
        }
        let mut files = BTreeMap::new();
        let mut pending = vec![folder.to_owned()];
        while let Some(dir) = pending.pop() {
            for item in fs::read_dir(dir).ok()? {
                let item = item.ok()?;
                let kind = item.file_type().ok()?;
                let path = item.path();
                let relative = path.strip_prefix(folder).ok()?.to_str()?;
                if kind.is_dir()
                    && matches!(
                        relative,
                        ".phoxal"
                            | "components"
                            | "components/chassis"
                            | "components/crate"
                            | "components/camera_target"
                    )
                {
                    pending.push(path);
                } else if kind.is_file()
                    && (matches!(
                        relative,
                        "project.xml"
                            | "component.xml"
                            | "simulation-host.component.xml"
                            | "components/camera_target/component.xml"
                    ) || FILES.iter().any(|(name, _)| relative == *name))
                {
                    if item.metadata().ok()?.len() > 1024 * 1024 {
                        return None;
                    }
                    let contents = fs::read(&path).ok()?;
                    files.insert(path, SourceDigest::capture(&contents));
                } else {
                    // Includes recoveries, journal files, user additions and symlinks.
                    return None;
                }
            }
        }
        Some(files)
    }

    /// Only advance through a sequence of our own checked Library writes.
    /// Reading a changed file again must never make that file disposable.
    pub(crate) fn pinned(
        &mut self,
        project: &phoxal_tooling::project::Project,
        before: SourceDigest,
    ) {
        if let Some(expected) = self.originals.get_mut(&project.manifest)
            && *expected == before
        {
            *expected = project.revision;
        }
    }

    /// The caller holds the package lease. Never delete recursively or sweep
    /// drafts found on disk, even when they look identical to our own.
    pub(crate) fn remove_if_unchanged(self) {
        if self.retain_until_saved || Self::snapshot(&self.folder).as_ref() != Some(&self.originals)
        {
            return;
        }
        for file in self.originals.keys() {
            let _ = fs::remove_file(file);
        }
        for folder in [
            "components/chassis",
            "components/crate",
            "components/camera_target",
            "components",
            ".phoxal",
            "",
        ] {
            let _ = fs::remove_dir(self.folder.join(folder));
        }
    }
}

fn derived_from(doc: &SourceDocument, original: &SourceDocument) -> bool {
    let source = original.header();
    let header = doc.header();
    header.uid == source.uid
        || header.origin.as_ref().is_some_and(|origin| {
            Some(&origin.uid) == source.uid.as_ref() && origin.version == source.version
        })
}

/// Only the authored starter pair has these signed shortcuts. A replaced motor,
/// a changed mounting orientation or an unrelated two-wheel design uses individual controls.
pub(crate) fn drive_pair(
    root: &ResolvedRoot,
    subject: &InstanceId,
) -> Option<[crate::assembly::Address; 2]> {
    use std::sync::LazyLock;
    static ROOM_SOURCE: LazyLock<SourceDocument> =
        LazyLock::new(|| SourceDocument::parse(ROOM).unwrap());
    static DESIGN: LazyLock<SourceDocument> =
        LazyLock::new(|| SourceDocument::parse(ROVER).unwrap());
    if !derived_from(root.root(), &ROOM_SOURCE) {
        return None;
    }
    let rover = root
        .occurrences
        .iter()
        .find(|item| item.path.instances == std::slice::from_ref(subject))?;
    let actual = &root.definitions.get(&rover.source)?.document;
    if !derived_from(actual, &DESIGN) {
        return None;
    }
    let motor = |key: &str, connection: &str| {
        let fit = DESIGN
            .definition()
            .attachments()
            .iter()
            .find(|fit| fit.id.as_str() == connection)?;
        if !actual.definition().attachments().contains(fit) {
            return None;
        }
        let expected = DESIGN
            .definition()
            .children()
            .iter()
            .find(|item| item.id.as_str() == key)?;
        let part = actual
            .definition()
            .children()
            .iter()
            .find(|part| part.id == expected.id && part.pose == expected.pose)?;
        let scope = [subject.clone(), part.id.clone()];
        let joint = root
            .occurrences
            .iter()
            .find(|item| item.path.instances == scope)?;
        if joint.definition.as_str() != "uid://ay63ydpgdvhy5in3z5g2cqyycq" {
            return None;
        }
        Some(crate::assembly::Address {
            scope: scope.into(),
            object: phoxal::model::identity::ObjectId::new("axle").ok()?,
        })
    };
    Some([motor("left", "fit_left")?, motor("right", "fit_right")?])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::Editor, documents::DocumentSession, source::Pose};
    use phoxal_tooling::project::Project;

    #[test]
    fn only_a_connected_starter_offers_the_pair_even_if_the_motors_keep_their_poses() {
        let dir = tempfile::tempdir().unwrap();
        let entry = instantiate(dir.path()).unwrap();
        let path = entry.with_file_name("system.xml");
        let subject = InstanceId::new("rover").unwrap();
        let can_drive = || {
            let root = crate::resolution::resolve(&entry).unwrap();
            root.require_valid().unwrap();
            drive_pair(&root, &subject).is_some()
        };
        let system = fs::read_to_string(&path)
            .unwrap()
            .replace("Left hub motor", "Moteur gauche")
            .replace("Rover", "Explorer");
        fs::write(&path, &system).unwrap();
        assert!(can_drive());
        let detached = system
            .lines()
            .filter(|line| !line.contains("id=\"fit_left\""))
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(&path, detached).unwrap();
        assert!(!can_drive());
    }

    #[test]
    fn placed_design_keeps_its_applied_edits_in_a_separate_pinned_project() {
        let directory = tempfile::tempdir().unwrap();
        let working = directory.path().join("drafts");
        let entry = instantiate(&working).unwrap();
        let design = entry.with_file_name("system.xml");
        let mut editor = Editor::testing(DocumentSession::open_independent(&design).unwrap());
        let mut wheel = editor
            .document()
            .unwrap()
            .definition()
            .children()
            .iter()
            .find(|child| child.id.as_str() == "left")
            .unwrap()
            .clone();
        wheel.label = Some("My motor".into());
        wheel.pose.position[1] += 0.003;
        let mut attachment = editor
            .document()
            .unwrap()
            .definition()
            .integration()
            .unwrap()
            .attachments
            .iter()
            .find(|a| a.id.as_str() == "fit_left")
            .unwrap()
            .clone();
        attachment.frame_a.position[1] = wheel.pose.position[1];
        editor
            .apply(&[
                Edit::ReplaceAttachment(attachment),
                Edit::ReplaceInclude(wheel.clone()),
                Edit::Rename {
                    id: phoxal::model::identity::ObjectId::new(wheel.id.as_str()).unwrap(),
                    label: wheel.label.clone().unwrap(),
                },
            ])
            .unwrap();
        let check_motor = |doc: &SourceDocument| {
            let actual = doc
                .definition()
                .children()
                .iter()
                .find(|child| child.id == wheel.id)
                .unwrap();
            assert_eq!(actual.label, wheel.label);
            assert_eq!(actual.pose, wheel.pose);
        };
        check_motor(&editor.document().unwrap());
        let source = super::super::Origin::selected(&editor).unwrap();
        let mut setup = super::super::create(&working.join("placed"), Some(source)).unwrap();
        check_motor(&crate::resolution::read_source(&setup.package.join("system.xml")).unwrap());
        let original = Project::open(design.parent().unwrap()).unwrap();
        let copied = Project::open(&setup.package).unwrap();
        assert_ne!(original.uid, copied.uid);
        assert_eq!(copied.entry, setup.entry);
        assert_eq!(original.library, copied.library);
        let destination = directory.path().join("saved");
        let plan = setup
            .plan_first_save(&destination, "New setup".into(), false, false)
            .unwrap();
        let saved = plan.commit(&mut setup).unwrap();
        assert!(editor.source_dirty());
        drop((setup, editor));
        fs::remove_dir_all(working).unwrap();
        let root = crate::resolution::resolve(&saved).unwrap();
        root.require_valid().unwrap();
        let design = root
            .definitions
            .values()
            .find(|f| f.document.kind() == crate::source::Kind::System)
            .unwrap();
        check_motor(&design.document);
    }

    #[test]
    fn chassis_is_one_undoable_insertion_even_after_a_save() {
        let folder = tempfile::tempdir().unwrap();
        let mut editor =
            Editor::testing(super::super::create(&folder.path().join("working"), None).unwrap());
        crate::scene_ui::RoomPart::Chassis
            .begin(&mut editor)
            .unwrap();
        crate::construction::accept_placement(&mut editor);
        assert!(editor.error.is_none(), "{:?}", editor.error);
        assert!(editor.back());
        let session = editor.session.as_mut().unwrap();
        let digest = session.root().digest();
        assert_eq!(session.resolve().unwrap().occurrences.len(), 3);
        assert!(session.undo().unwrap());
        assert_eq!(session.resolve().unwrap().occurrences.len(), 1);
        assert!(session.redo().unwrap());
        assert_eq!(session.root().digest(), digest);
        session.save().unwrap();
        assert!(session.undo().unwrap());
        assert_eq!(session.resolve().unwrap().occurrences.len(), 1);
        assert!(session.redo().unwrap());
        let root = session.resolve().unwrap();
        root.require_valid().unwrap();
        assert_eq!(root.occurrences.len(), 3);
    }

    #[test]
    fn empty_room_places_a_box_in_one_recoverable_edit_before_any_user_save() {
        let folder = tempfile::tempdir().unwrap();
        let mut editor =
            Editor::testing(super::super::create(&folder.path().join("working"), None).unwrap());
        let entry = editor.active.clone().unwrap();
        crate::scene_ui::RoomPart::Box.begin(&mut editor).unwrap();
        assert!(editor.construction.placing.take().is_some());
        assert!(!editor.source_dirty());
        crate::scene_ui::cube(&mut editor).unwrap();
        let session = editor.session.as_mut().unwrap();
        let path = session
            .files()
            .keys()
            .find(|path| *path != &entry)
            .unwrap()
            .clone();
        assert!(!path.exists());
        assert_eq!(session.root().definition().children().len(), 1);
        assert!(session.undo().unwrap());
        assert!(session.root().definition().children().is_empty());
        assert!(!session.undo().unwrap());
        assert!(session.redo().unwrap());
        let target = folder.path().join("saved");
        let saved = session
            .plan_first_save(&target, "Box room".into(), false, false)
            .unwrap()
            .commit(session)
            .unwrap();
        std::fs::remove_dir_all(entry.parent().unwrap()).unwrap();
        let room = crate::resolution::resolve(&saved).unwrap();
        room.require_valid().unwrap();
        assert_eq!(
            room.root().definition().children()[0].pose.position,
            [0., 0., 0.5]
        );
    }

    #[test]
    fn first_save_from_a_nested_robot_keeps_the_view_selection_and_return_to_room() {
        use phoxal::model::identity::ObjectId;
        let temp = tempfile::tempdir().unwrap();
        let working = crate::state::state_directory().join("untitled");
        fs::create_dir_all(&working).unwrap();
        let drafts = tempfile::tempdir_in(working).unwrap();
        let entry = instantiate(drafts.path()).unwrap().canonicalize().unwrap();
        let mut editor = Editor::testing(DocumentSession::open_independent(&entry).unwrap());
        let rover = InstanceId::new("rover").unwrap();
        let id = |name| ObjectId::new(name).unwrap();
        editor.view.yaw = 0.17;
        let room_view = editor.view.clone();
        editor.select(id("rover"));
        editor.enter(&rover).unwrap();
        editor.view.distance = 1.12;
        let design_view = editor.view.clone();
        editor
            .apply(&[Edit::RenameRoot("My own rover".into())])
            .unwrap();
        editor.select(id("left"));
        editor.persist_recovery().unwrap();
        assert_eq!(
            crate::state::Recovery::interrupted_drafts(drafts.path())[0]
                .canonicalize()
                .unwrap(),
            entry
        );
        editor.save_work().unwrap();
        let form = editor.new_root.as_ref().unwrap();
        assert!(form.first_save && form.saved_links.is_empty());
        crate::workbench::cancel_native_dialog(&mut editor, "new-root");
        assert!(editor.untitled() && editor.dirty());
        assert_eq!(editor.selected(), Some(&id("left")));
        assert!(editor.view == design_view);
        let occupied = temp.path().join("occupied");
        fs::create_dir(&occupied).unwrap();
        assert!(
            editor
                .first_save(&occupied, "Other".into(), true, false)
                .is_err()
        );
        assert!(editor.untitled() && editor.dirty());
        assert_eq!(editor.document().unwrap().header().name, "My own rover");
        let target = temp.path().join("Learning space");
        editor
            .first_save(&target, "Learning space".into(), true, false)
            .unwrap();
        assert!(!editor.untitled() && !editor.dirty());
        assert!(editor.view == design_view);
        assert_eq!(editor.selected(), Some(&id("left")));
        assert_eq!(editor.document().unwrap().header().name, "My own rover");
        assert_eq!(editor.occurrence, vec![rover]);
        assert!(crate::state::Recovery::interrupted_drafts(drafts.path()).is_empty());
        drop(drafts);
        assert!(editor.back());
        assert!(editor.view == room_view);
        assert_eq!(editor.selected(), Some(&id("rover")));
        assert_eq!(editor.document().unwrap().header().name, "Learning space");
        editor.refresh().unwrap();
        editor.resolved.as_ref().unwrap().require_valid().unwrap();
    }

    #[test]
    fn interrupted_untitled_room_restores_its_edit_after_restart() {
        let temp = tempfile::tempdir().unwrap();
        let entry = instantiate(temp.path()).unwrap().canonicalize().unwrap();
        let mut editor = Editor::testing(DocumentSession::open_independent(&entry).unwrap());
        let mut prop = editor.document().unwrap().definition().children()[1].clone();
        prop.pose.position[1] = -0.43;
        editor.apply(&[Edit::ReplaceInclude(prop.clone())]).unwrap();
        editor.persist_recovery().unwrap();
        drop(editor);
        let draft = crate::state::Recovery::interrupted_drafts(temp.path())
            .pop()
            .unwrap();
        let mut restored = Editor::testing(DocumentSession::open_independent(&draft).unwrap());
        restored.recovery = crate::state::Recovery::load(&entry).unwrap();
        restored.restore_recovery().unwrap();
        assert!(restored.source_dirty());
        assert_eq!(
            restored.document().unwrap().definition().children()[1].pose,
            prop.pose
        );
        assert_eq!(restored.run.state.mode, crate::run::Mode::Stopped);
    }

    #[test]
    fn private_starters_have_independent_identities_and_their_own_offline_save() {
        let directory = tempfile::tempdir().unwrap();
        let working = directory.path().join("drafts");
        let a = instantiate(&working).unwrap();
        let b = instantiate(&working).unwrap();
        let project_a = Project::open(a.parent().unwrap()).unwrap();
        let project_b = Project::open(b.parent().unwrap()).unwrap();
        assert_ne!(project_a.uid, project_b.uid);
        let mut session = DocumentSession::open_independent(&a).unwrap();
        let room = session.resolve().unwrap();
        let other = crate::resolution::resolve(&b).unwrap();
        let robot = InstanceId::new("rover").unwrap();
        assert!(drive_pair(&room, &robot).is_some());
        for (path, _) in FILES {
            let uid = |root: &ResolvedRoot| {
                root.definitions[&root.package.join(path)]
                    .document
                    .header()
                    .uid
                    .clone()
            };
            assert_ne!(uid(&room), uid(&other));
        }
        let mut prop = session.root().definition().children()[1].clone();
        prop.pose = Pose {
            position: [1., -0.5, 0.15],
            ..Default::default()
        };
        session
            .apply(
                &session.entry.clone(),
                &[Edit::ReplaceInclude(prop.clone())],
            )
            .unwrap();
        let destination = directory.path().join("our room");
        let plan = session
            .plan_first_save(&destination, "Our room".into(), false, false)
            .unwrap();
        let saved = plan.commit(&mut session).unwrap();
        drop(session);
        fs::remove_dir_all(working).unwrap();
        let project = Project::open(&destination).unwrap();
        assert_eq!(project.name, "Our room");
        assert_eq!(project.uid, project_a.uid);
        assert_eq!(project.library, project_a.library);
        let root = crate::resolution::resolve(&saved).unwrap();
        root.require_valid().unwrap();
        assert_eq!(root.root().header().uid, room.root().header().uid);
        assert_eq!(root.root().definition().children()[1].pose, prop.pose);
        assert!(drive_pair(&root, &robot).is_some());
        let editor = Editor::testing(DocumentSession::open(&saved).unwrap());
        assert_eq!(editor.run.state.mode, crate::run::Mode::Stopped);
        assert!(!editor.dirty());
    }
}
