//! Fetch and publish a complete Git Library snapshot without executing repository code.
use phoxal_tooling::library::{Index, Release, cache_directory, tag_version};
use phoxal_tooling::project::{self, Project};
use std::{
    fs,
    io::Write as _,
    path::{Component, Path, PathBuf},
    process::Command,
};

const MAX_ENTRIES: usize = 16_384;
const MAX_BYTES: u64 = 512 * 1024 * 1024;

/// Install the Project's exact snapshot and verify each referenced definition.
pub fn fetch_project_library(
    project: &Project,
    repository: &str,
) -> Result<Option<(Release, PathBuf)>, String> {
    let installed = project
        .library
        .as_ref()
        .map(|library| {
            fetch_library(
                repository,
                Some(library.release.tag()),
                Some(library.release.commit()),
            )
        })
        .transpose()?;
    project.validate_library()?;
    if project::revision(&project.manifest)? != project.revision {
        return Err("The Project manifest changed while fetching its Library snapshot. Run project fetch again.".into());
    }
    Ok(installed)
}

fn git() -> Command {
    let mut command = Command::new("git");
    command
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ALLOW_PROTOCOL", "https:ssh:file")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
    command
}

fn output(command: &mut Command) -> Result<Vec<u8>, String> {
    let result = command
        .output()
        .map_err(|error| format!("Could not run Git. {error}"))?;
    if result.status.success() {
        Ok(result.stdout)
    } else {
        let detail = String::from_utf8_lossy(&result.stderr);
        Err(format!("Library Git command failed. {}", detail.trim()))
    }
}

fn latest(repository: &str) -> Result<String, String> {
    let tags = output(git().args(["ls-remote", "--refs", "--tags", "--", repository]))?;
    let tags = std::str::from_utf8(&tags).map_err(|error| error.to_string())?;
    tags.lines()
        .filter_map(|line| line.split_once("\t")?.1.strip_prefix("refs/tags/"))
        .filter_map(|tag| {
            let version = tag_version(tag)?;
            version.pre.is_empty().then_some((version, tag))
        })
        .max()
        .map(|(_, tag)| tag.to_owned())
        .ok_or("The Library repository has no published stable release tag.".into())
}

/// Install a release in the shared cache and return its exact commit and source directory.
pub fn fetch_library(
    repository: &str,
    tag: Option<&str>,
    expected_commit: Option<&str>,
) -> Result<(Release, PathBuf), String> {
    let cache = cache_directory();
    if let Some(commit) = expected_commit {
        let pinned = Release::new(
            tag.ok_or("An exact Library commit requires its tag.")?,
            commit,
        )?;
        if let Ok(source) = pinned.cached_source() {
            return Ok((pinned, source));
        }
    }
    let tag = tag.map_or_else(|| latest(repository), |tag| Ok(tag.to_owned()))?;
    if tag_version(&tag).is_none() {
        return Err("Expected a Library tag such as v1.2.3.".into());
    }
    fs::create_dir_all(&cache).map_err(|error| error.to_string())?;
    let cache = cache.canonicalize().map_err(|error| error.to_string())?;
    let tag_directory = cache.join(&tag);
    fs::create_dir_all(&tag_directory).map_err(|error| error.to_string())?;
    if tag_directory
        .canonicalize()
        .map_err(|error| error.to_string())?
        != tag_directory
    {
        return Err("The Library cache tag directory must be a local directory.".into());
    }
    let staged = tempfile::tempdir_in(&tag_directory).map_err(|error| error.to_string())?;
    let bare = staged.path().join("git");
    output(git().args(["init", "--bare", "--quiet"]).arg(&bare))?;
    let repository_git = || {
        let mut command = git();
        command.arg("--git-dir").arg(&bare);
        command
    };
    let reference = format!("refs/tags/{tag}");
    output(repository_git().args([
        "fetch",
        "--quiet",
        "--depth=1",
        "--no-tags",
        "--",
        repository,
        &reference,
    ]))?;
    let commit = output(repository_git().args(["rev-parse", "--verify", "FETCH_HEAD^{commit}"]))?;
    let commit = std::str::from_utf8(&commit)
        .map_err(|error| error.to_string())?
        .trim();
    let release = Release::new(&tag, commit)?;
    if expected_commit.is_some_and(|expected| expected != commit) {
        return Err(format!(
            "Library {tag} points to {commit}. Expected {}.",
            expected_commit.unwrap()
        ));
    }
    if let Ok(source) = release.cached_source() {
        return Ok((release, source));
    }

    let incoming = staged.path().join("snapshot");
    let source = incoming.join("source");
    fs::create_dir_all(&source).map_err(|error| error.to_string())?;
    let tree = output(repository_git().args(["ls-tree", "-r", "-l", "-z", commit]))?;
    let mut size = 0;
    for (index, entry) in tree
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
        .enumerate()
    {
        if index >= MAX_ENTRIES {
            return Err("Library snapshot exceeds its file limit.".into());
        }
        let entry = std::str::from_utf8(entry).map_err(|_| "Library paths must use UTF-8.")?;
        let (fields, name) = entry
            .split_once('\t')
            .ok_or("Invalid Library Git tree entry.")?;
        let fields = fields.split_ascii_whitespace().collect::<Vec<_>>();
        let [mode @ ("100644" | "100755"), "blob", object, bytes] = fields.as_slice() else {
            return Err(format!("Library path {name} must be an ordinary file."));
        };
        let bytes = bytes
            .parse::<u64>()
            .map_err(|_| "Invalid Library blob size.")?;
        size += bytes;
        if size > MAX_BYTES {
            return Err("Library snapshot exceeds its byte limit.".into());
        }
        let path = Path::new(name);
        if name.contains('\\') || name.chars().any(char::is_control)
            || !path.components().all(|part| matches!(part, Component::Normal(value) if !value.eq_ignore_ascii_case(".git")))
        {
            return Err(format!("Invalid Library path {name}."));
        }
        let destination = source.join(path);
        fs::create_dir_all(
            destination
                .parent()
                .ok_or("Library file has no directory.")?,
        )
        .map_err(|error| error.to_string())?;
        let data = output(repository_git().args(["cat-file", "blob", object]))?;
        if data.len() as u64 != bytes {
            return Err("Git returned an inconsistent Library file.".into());
        }
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&destination)
            .and_then(|mut file| file.write_all(&data))
            .map_err(|error| format!("{}: {error}", destination.display()))?;
        #[cfg(unix)]
        if *mode == "100755" {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&destination, fs::Permissions::from_mode(0o755))
                .map_err(|error| error.to_string())?;
        }
    }
    Index::scan(&source)?;
    let target = release.directory(&cache);
    if let Err(error) = fs::rename(&incoming, target) {
        let source = release
            .cached_source()
            .map_err(|_| format!("Could not install Library snapshot. {error}"))?;
        return Ok((release, source));
    }
    let source = release.cached_source()?;
    Ok((release, source))
}
