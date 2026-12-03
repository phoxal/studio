//! Track inputs that determine native execution identity.
use sha2::{Digest, Sha256};
use std::{fs, io::Write as _, path::Path};

fn hash_sources(path: &Path, hash: &mut Sha256) -> std::io::Result<()> {
    if path.is_dir() {
        let mut entries = fs::read_dir(path)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<std::io::Result<Vec<_>>>()?;
        entries.sort();
        for entry in entries {
            if !entry
                .file_name()
                .unwrap()
                .to_string_lossy()
                .contains("qualification")
                && entry.file_name().unwrap() != "controller.rs"
            {
                hash_sources(&entry, hash)?;
            }
        }
    } else {
        writeln!(
            std::io::stdout(),
            "cargo:rerun-if-changed={}",
            path.display()
        )?;
        let bytes = fs::read(path)?;
        let name = path.to_string_lossy();
        hash.update((name.len() as u64).to_le_bytes());
        hash.update(name.as_bytes());
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    }
    Ok(())
}

fn main() -> std::io::Result<()> {
    writeln!(std::io::stdout(), "cargo:rerun-if-changed=Cargo.toml")?;
    // Watch the directory so a newly added file is detected without declaring a
    // nonexistent file as an input (which would make every build dirty).
    writeln!(std::io::stdout(), "cargo:rerun-if-changed=src")?;
    let tooling = Path::new("../crates/tooling/src");
    writeln!(
        std::io::stdout(),
        "cargo:rerun-if-changed={}",
        tooling.display()
    )?;
    let manifest = fs::read_to_string("Cargo.toml")?
        .parse::<toml_edit::DocumentMut>()
        .expect("valid Studio Cargo manifest");
    assert!(
        !Path::new("src/lib.rs").exists()
            && manifest.get("lib").is_none()
            && manifest["package"]["autolib"].as_bool() == Some(false),
        "The Studio application package must expose only binaries"
    );
    let mut hash = Sha256::new();
    // Presentation, dialog and document-session changes cannot alter execution identity.
    for module in ["assets", "file_io", "powered", "run", "scenario"] {
        let file = format!("src/{module}.rs");
        if Path::new(&file).is_file() {
            hash_sources(Path::new(&file), &mut hash)?;
        }
        let directory = format!("src/{module}");
        if Path::new(&directory).is_dir() {
            hash_sources(Path::new(&directory), &mut hash)?;
        }
    }
    hash_sources(tooling, &mut hash)?;
    for path in [
        "../crates/geometry/Cargo.toml",
        "../crates/geometry/src",
        "../crates/runtime/Cargo.toml",
        "../crates/runtime/src",
        "../crates/runtime/platform/linux-vm",
    ] {
        hash_sources(Path::new(path), &mut hash)?;
    }
    let identity: [u8; 32] = hash.finalize().into();
    fs::write(
        Path::new(&std::env::var_os("OUT_DIR").expect("Cargo output directory"))
            .join("executor_identity.rs"),
        format!("{identity:?}"),
    )
}
