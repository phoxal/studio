//! Creation of an independent Behavior package attached to the saved System.

use crate::{
    app::{Editor, folder_name},
    source::{Edit, INITIAL_VERSION, Kind, Reference, SCHEMA_VERSION, SourceDocument},
};
use phoxal::model::identity::{DefinitionUid, ObjectId};
use phoxal_tooling::format::xml::escape;
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

const STARTER: &str = r#"#![no_std]

use phoxal::api::Error;

#[phoxal::ports]
pub struct Ports {}

pub struct Starter;

#[phoxal::behavior(ports = Ports)]
impl Starter {
    fn new(_: Self::Ports) -> Self {
        Self
    }

    #[phoxal::step(hz = 1)]
    fn update(&mut self) -> Result<(), Error> {
        Ok(())
    }
}
"#;

pub(crate) fn starter_definition(uid: &DefinitionUid, name: &str) -> Result<String, String> {
    let definition = format!(
        "<behavior schema=\"{SCHEMA_VERSION}\" version=\"{INITIAL_VERSION}\" uid=\"{uid}\" name=\"{}\" entry=\"Starter\"/>\n",
        escape(name),
    );
    let document = SourceDocument::parse(&definition).map_err(|error| error.to_string())?;
    if let Some(issue) = document.issues().first() {
        return Err(issue.diagnostic.to_string());
    }
    Ok(definition)
}

pub(crate) fn starter_rust_files(package: &Path, uid: &DefinitionUid) -> [(PathBuf, Vec<u8>); 2] {
    let manifest =
        phoxal_project::starter_rust_manifest(&format!("phoxal-behavior-{}", uid.token()));
    [
        (package.join("Cargo.toml"), manifest.into_bytes()),
        (package.join("src/lib.rs"), STARTER.as_bytes().to_vec()),
    ]
}

pub(crate) fn seed(
    session: &mut crate::documents::DocumentSession,
    uid: &DefinitionUid,
    name: &str,
    mut files: Vec<(PathBuf, Vec<u8>)>,
) -> Result<(), String> {
    let mut draft = session.clone();
    draft.replace_source(&session.entry, &starter_definition(uid, name)?)?;
    files.extend(starter_rust_files(&session.package, uid));
    let src = session.package.join("src");
    fs::create_dir(&src).map_err(|error| format!("Cannot reserve {}: {error}", src.display()))?;
    if let Err(error) = draft.save_with_new_files(files) {
        if !draft.has_pending_save() {
            let _ = fs::remove_dir(&src);
        }
        return Err(error);
    }
    *session = draft;
    Ok(())
}

fn reserve_directory(path: &Path, created: &mut Vec<PathBuf>) -> Result<(), String> {
    fs::create_dir(path).map_err(|error| format!("Cannot reserve {}: {error}", path.display()))?;
    created.push(path.to_owned());
    Ok(())
}

pub(crate) fn create(editor: &mut Editor, name: &str, open_code: bool) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Enter a Behavior name.".into());
    }
    if editor.untitled() {
        return Err("Save the System before creating a Behavior.".into());
    }
    if editor.recovery.is_some() {
        return Err("Resolve the recovery prompt before creating a Behavior.".into());
    }
    if editor.edit_in_progress() || crate::scenario_ui::visual_active(editor) {
        return Err("Finish the active editing or test task before creating a Behavior.".into());
    }
    let (owner, document) = editor
        .active
        .clone()
        .zip(editor.document())
        .filter(|(_, document)| document.kind() == Kind::System && editor.editable())
        .ok_or("Open an editable System to create a Behavior.")?;
    editor.verify_write_owner()?;
    let parent = owner
        .parent()
        .ok_or("The System has no package directory.")?
        .join("behaviors");
    let create_parent = match fs::symlink_metadata(&parent) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => false,
        Ok(_) => {
            return Err("Use an ordinary behaviors directory inside the System package.".into());
        }
        Err(error) if error.kind() == ErrorKind::NotFound => true,
        Err(error) => return Err(format!("Cannot inspect {}: {error}", parent.display())),
    };

    let slug = folder_name(name);
    let base = ObjectId::new(&slug[..slug.floor_char_boundary(96)])
        .unwrap_or_else(|_| ObjectId::new("behavior").unwrap());
    let mut candidates = std::iter::once(base.clone())
        .chain((2..).map(|suffix| ObjectId::new(format!("{base}-{suffix}")).unwrap()));
    let (id, package) = loop {
        let id = candidates
            .next()
            .expect("a finite package has a free Behavior ID");
        if document.object_element(id.as_str()).is_some() {
            continue;
        }
        let package = parent.join(id.as_str());
        match fs::symlink_metadata(&package) {
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => break (id, package),
            Err(error) => return Err(format!("Cannot inspect {}: {error}", package.display())),
        }
    };

    let uid = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes())
        .map_err(|error| error.to_string())?;
    let definition = starter_definition(&uid, name)?;
    let behavior = package.join(Kind::Behavior.entry());
    let manifest_path = package.join("Cargo.toml");
    let mut session = editor
        .session
        .as_ref()
        .ok_or("The System is closed.")?
        .clone();
    session.apply(
        &owner,
        &[Edit::AddBehavior {
            source: Reference::External(format!("behaviors/{id}/{}", Kind::Behavior.entry())),
            id,
        }],
    )?;
    Editor::prepare_session_save(&mut session)?;

    let mut created = Vec::new();
    let saved = (|| {
        if create_parent {
            reserve_directory(&parent, &mut created)?;
        }
        if parent.canonicalize().ok().as_ref() != Some(&parent) {
            return Err(
                "The behaviors directory changed. Choose an ordinary local directory.".into(),
            );
        }
        reserve_directory(&package, &mut created)?;
        reserve_directory(&package.join("src"), &mut created)?;
        let mut files = vec![(behavior.clone(), definition.into_bytes())];
        files.extend(starter_rust_files(&package, &uid));
        session.save_with_new_files(files)
    })();
    if let Err(error) = saved {
        if !session.has_pending_save() {
            for directory in created.into_iter().rev() {
                if directory.canonicalize().ok().as_ref() == Some(&directory) {
                    let _ = fs::remove_dir(directory);
                }
            }
        }
        return Err(format!("Could not save the Behavior package: {error}"));
    }

    // Only the System edit belongs to Undo. The new Rust package is authored source.
    editor.session = Some(session);
    let follow_up = editor.refresh().and_then(|()| editor.persist_recovery());
    if let Err(error) = follow_up {
        editor.fail(format!(
            "Behavior saved. Studio could not refresh its state: {error}"
        ));
    } else if open_code
        && let Err(error) = crate::code_editor::open(editor, &behavior, &manifest_path)
    {
        editor.fail(format!("Behavior saved. Open Code failed: {error}"));
    }
    Ok(())
}
