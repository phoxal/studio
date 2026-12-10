//! Create the System-owned Controller package and leave its attachment in document history.
use super::*;
use std::fs;

const ENTRY: &str = "SystemController";
const STARTER: &str = r#"#![no_std]

use phoxal::api::Error;

#[phoxal::ports]
pub struct PublicPorts {
    // Declare commands, state, and events visible to callers of this System.
}

#[phoxal::ports]
pub struct Ports {
    pub public: PublicPorts,
    // Add ports for connections to Behaviors and Components here.
}

pub struct SystemController;

#[phoxal::behavior(ports = Ports)]
impl SystemController {
    fn new(_: Self::Ports) -> Self {
        Self
    }

    #[phoxal::step(hz = 1)]
    fn update(&mut self) -> Result<(), Error> {
        Ok(())
    }
}
"#;

impl DocumentSession {
    pub fn add_rust_controller(&mut self) -> Result<PathBuf, String> {
        let owner = self.entry.clone();
        let document = self.root();
        let id = (1..)
            .map(|n| {
                if n == 1 {
                    "control".to_owned()
                } else {
                    format!("control{n}")
                }
            })
            .find(|id| document.object_element(id).is_none())
            .unwrap();
        let edit = Edit::AddControllerProgram {
            id: ObjectId::new(id).map_err(|e| e.to_string())?,
            entry: ENTRY.into(),
        };
        let next = self.preview_checked(&owner, &[edit], |_| Ok(()))?;
        let uid = document
            .header()
            .uid
            .as_ref()
            .ok_or("The System needs a UID.")?;
        let name = format!("phoxal-controller-{}", uid.token());
        let manifest =
            rust_manifest(&owner, &next).ok_or("Cannot locate the Controller package.")?;
        let package = manifest.parent().unwrap();
        let src = package.join("src");
        let lib = src.join("lib.rs");
        match fs::create_dir(package) {
            Ok(()) => {
                let files = [
                    save::FileChange {
                        path: manifest.clone(),
                        before: None,
                        after: starter_rust_manifest(&name).into_bytes(),
                    },
                    save::FileChange {
                        path: lib.clone(),
                        before: None,
                        after: STARTER.as_bytes().to_vec(),
                    },
                ];
                let mut created = vec![package.to_owned()];
                let published = save::reserve_directory(&src, &mut created).and_then(|()| {
                    save::transaction_checked(self.journal_owner(), &files, || {
                        if src.canonicalize().ok().as_ref() != Some(&src) {
                            return Err(
                                "The Controller folder has changed. Reopen the System.".into()
                            );
                        }
                        Ok(())
                    })
                });
                if let Err(error) = published {
                    if !self.has_pending_save() {
                        for directory in created.into_iter().rev() {
                            if directory.canonicalize().ok().as_ref() == Some(&directory) {
                                let _ = fs::remove_dir(directory);
                            }
                        }
                    }
                    return Err(error);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                // Undo detaches the Controller. Reattaching keeps edits to its Rust source.
                let owned = manifest.canonicalize().ok().as_ref() == Some(&manifest)
                    && lib.canonicalize().ok().as_ref() == Some(&lib)
                    && lib.is_file()
                    && resolution::read_text(&manifest, MAX_SOURCE_BYTES)
                        .ok()
                        .and_then(|text| text.parse::<toml_edit::DocumentMut>().ok())
                        .is_some_and(|doc| {
                            doc.get("package")
                                .and_then(|p| p.get("name"))
                                .and_then(|v| v.as_str())
                                == Some(name.as_str())
                        });
                if !owned {
                    return Err(format!(
                        "The controller folder already contains other files. Move or rename it before adding a new Controller: {}",
                        package.display()
                    ));
                }
            }
            Err(e) => return Err(format!("Cannot create the Controller folder: {e}")),
        }
        self.commit(&owner, Arc::new(next));
        Ok(manifest)
    }
}
