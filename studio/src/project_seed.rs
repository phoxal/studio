//! Publish a Project manifest and its first authored definition as one save.

use crate::{
    behavior_package::{starter_definition, starter_rust_files},
    documents::DocumentSession,
    source::{Kind, SCHEMA_VERSION},
};
use phoxal::model::identity::DefinitionUid;
use phoxal_tooling::{format::xml::escape, project::MANIFEST};
use std::{fs, io::ErrorKind, path::Path};

fn require_new_path(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err(format!(
            "Project creation requires a new path at {}.",
            path.display()
        )),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("Cannot inspect {}: {error}", path.display())),
    }
}

pub(crate) fn save(session: &mut DocumentSession, kind: Kind, name: &str) -> Result<(), String> {
    let entry = kind.entry();
    if session.root().kind() != kind
        || session.entry != session.package.join(entry)
        || session.files()[&session.entry].baseline_source().is_some()
    {
        return Err("Create a Project from its new root definition.".into());
    }
    let package = &session.package;
    if package.canonicalize().ok().as_ref() != Some(package) {
        return Err("The Project directory changed. Choose an ordinary local directory.".into());
    }
    require_new_path(&session.entry)?;
    let manifest = package.join(MANIFEST);
    require_new_path(&manifest)?;
    let root = session.root().header();
    let uid = root
        .uid
        .as_ref()
        .ok_or("The Project definition needs a UID.")?;
    let project_uid = loop {
        let candidate = DefinitionUid::from_bytes(*uuid::Uuid::new_v4().as_bytes())
            .map_err(|error| error.to_string())?;
        if &candidate != uid {
            break candidate;
        }
    };
    let manifest_text = format!(
        "<project schema=\"{SCHEMA_VERSION}\" uid=\"{project_uid}\" name=\"{}\" entry=\"{entry}\">\n  <definition path=\"{entry}\"/>\n</project>\n",
        escape(name),
    );
    let mut files = vec![(manifest, manifest_text.into_bytes())];
    let mut draft = session.clone();
    let created_src = if kind == Kind::Behavior {
        require_new_path(&package.join("Cargo.toml"))?;
        let definition = starter_definition(uid, &root.name)?;
        draft.replace_source(&session.entry, &definition)?;
        files.extend(starter_rust_files(package, uid));
        let src = package.join("src");
        fs::create_dir(&src)
            .map_err(|error| format!("Cannot reserve {}: {error}", src.display()))?;
        Some(src)
    } else {
        None
    };
    if let Err(error) = draft.save_with_new_files(files) {
        if let Some(src) = created_src
            && !draft.has_pending_save()
            && src.canonicalize().ok().as_ref() == Some(&src)
        {
            let _ = fs::remove_dir(src);
        }
        return Err(format!("Could not save the Project: {error}"));
    }
    *session = draft;
    Ok(())
}
