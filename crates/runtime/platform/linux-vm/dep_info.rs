//! Parse the single dependency rule Cargo writes alongside an uplifted artifact.

use std::path::{Path, PathBuf};

pub(crate) const MAX_BYTES: usize = 1024 * 1024;
const MAX_PATHS: usize = 16_384;
const MAX_PATH_BYTES: usize = 4096;

/// Returns the absolute dependency spellings as emitted, including parent components.
pub(crate) fn parse(bytes: &[u8], artifact: &Path) -> Result<Vec<PathBuf>, String> {
    parse_rule(bytes, artifact, None)
}

pub(crate) fn parse_rule(
    bytes: &[u8],
    artifact: &Path,
    directory: Option<&Path>,
) -> Result<Vec<PathBuf>, String> {
    if bytes.len() > MAX_BYTES {
        return Err("Cargo dependency information exceeds 1 MiB.".into());
    }
    let artifact = artifact
        .to_str()
        .filter(|path| {
            path.starts_with('/')
                && path.len() <= MAX_PATH_BYTES
                && !path.chars().any(char::is_control)
        })
        .ok_or("Cargo dependency information needs an absolute UTF-8 artifact path.")?;
    let line = std::str::from_utf8(bytes)
        .map_err(|_| "Cargo dependency information is not UTF-8.")?
        .strip_suffix('\n')
        .filter(|line| !line.chars().any(char::is_control))
        .ok_or("Cargo dependency information must contain one line with a newline terminator.")?;
    let header = format!("{}: ", artifact.replace(' ', "\\ "));
    let dependencies = line
        .strip_prefix(&header)
        .ok_or("Cargo dependency information has no dependency rule for the selected artifact.")?;

    let mut paths = Vec::new();
    let mut path = String::new();
    let mut characters = dependencies.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            ' ' => push_path(&mut paths, std::mem::take(&mut path), directory)?,
            '\\' if characters.peek() == Some(&' ') => {
                characters.next();
                // Cargo only escapes ASCII spaces. A literal backslash followed by a
                // separator and another absolute path has this same spelling.
                if characters.peek() == Some(&'/') {
                    return Err("Cargo dependency information has an ambiguous escaped space before an absolute path.".into());
                }
                path.push(' ');
            }
            character => path.push(character),
        }
    }
    push_path(&mut paths, path, directory)?;
    Ok(paths)
}

fn push_path(
    paths: &mut Vec<PathBuf>,
    path: String,
    directory: Option<&Path>,
) -> Result<(), String> {
    if path.is_empty() || (!path.starts_with('/') && directory.is_none()) {
        return Err("Cargo dependency information contains an empty or relative path.".into());
    }
    if path.len() > MAX_PATH_BYTES || paths.len() >= MAX_PATHS {
        return Err("Cargo dependency information exceeds its path limits.".into());
    }
    let path = PathBuf::from(path);
    paths.push(match directory {
        Some(directory) if path.is_relative() => directory.join(path),
        _ => path,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_actual_cargo_path_spellings() {
        let artifact = Path::new(r"/tmp/output: #team/tool\test.elf");
        let line = r"/tmp/output:\ #team/tool\test.elf: /project/driver/../calibration\ data.txt /project/file#one:two.rs /project/café/axis\mount.rs /project/back\\ slash /project/final\";
        let paths = parse(format!("{line}\n").as_bytes(), artifact).unwrap();
        let spellings = paths
            .iter()
            .map(|path| path.to_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            spellings,
            [
                "/project/driver/../calibration data.txt",
                "/project/file#one:two.rs",
                r"/project/café/axis\mount.rs",
                r"/project/back\ slash",
                r"/project/final\",
            ]
        );
    }

    #[test]
    fn rejects_ambiguous_or_incomplete_dependency_rules() {
        let artifact = Path::new("/output/host");
        for bytes in [
            &b"/output/other: /source\n"[..],
            b"/output/host: /source",
            b"/output/host:\n",
            b"/output/host: /source \n",
            b"/output/host: /source  /other\n",
            b"/output/host: relative/source\n",
            b"/output/host: /source\t/other\n",
            b"/output/host: /source\0\n",
            b"/output/host: /source\xff\n",
            b"/output/host: /source\r\n",
            b"/output/host: /source\n/other: /source\n",
            b"/output/host: /source\\\n /other\n",
            b"/output/host: /source\\ /other\n",
        ] {
            assert!(parse(bytes, artifact).is_err(), "{bytes:?}");
        }
        assert!(parse(b"output/host: /source\n", Path::new("output/host")).is_err());
    }

    #[test]
    fn enforces_byte_path_and_count_limits() {
        let artifact = Path::new("/output/host");
        assert!(parse(&vec![b'a'; MAX_BYTES + 1], artifact).is_err());
        let long_path = format!("/output/host: /{}\n", "a".repeat(MAX_PATH_BYTES));
        assert!(parse(long_path.as_bytes(), artifact).is_err());
        let many_paths = format!("/output/host:{}\n", " /a".repeat(MAX_PATHS + 1));
        assert!(parse(many_paths.as_bytes(), artifact).is_err());
    }
}
