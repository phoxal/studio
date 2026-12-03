//! Offline discovery and exact identities for reusable Library definitions.
use clap::{Args, Subcommand};
use phoxal::model::identity::DefinitionUid;
use phoxal_tooling::{
    library::{self, Entry, Index, Release},
    source::{DefinitionVersion, Kind},
};
use serde_json::{Value, json};
use std::{
    io::Write as _,
    path::{Path, PathBuf},
};

use super::DEFAULT_LIBRARY_REPOSITORY;

#[derive(Subcommand)]
pub(super) enum LibraryCommand {
    /// Fetch the latest stable tag or a specific Library release.
    Fetch {
        /// Library Git repository URL or local path.
        #[arg(long, default_value = DEFAULT_LIBRARY_REPOSITORY)]
        repository: String,
        /// Fetch this exact release tag.
        #[arg(long)]
        tag: Option<String>,
        /// Require the tag to resolve to this full commit.
        #[arg(long, requires = "tag")]
        commit: Option<String>,
    },
    /// Search one offline catalog by name, category, tag, path or UID and print JSON.
    #[command(
        after_help = "Uses the newest installed stable release, or the built-in Library with an empty cache. Use --tag and --commit together to query an exact available snapshot."
    )]
    Search {
        /// Case-insensitive keywords. Every word must match.
        #[arg(default_value = "")]
        query: String,
        /// Filter by component, system, scene, or behavior.
        #[arg(long, value_parser = parse_kind)]
        kind: Option<Kind>,
        #[command(flatten)]
        catalog: Catalog,
    },
    /// Inspect one exact definition and its release identity as JSON.
    #[command(
        after_help = "Use the UID and definition version from library search. A Project pin also needs the Library release tag and commit."
    )]
    Inspect {
        /// Definition UID from library search.
        uid: String,
        /// Exact definition version, independent of the Library release tag.
        version: DefinitionVersion,
        #[command(flatten)]
        catalog: Catalog,
    },
}

#[derive(Args)]
pub(super) struct Catalog {
    /// Use a release by its exact tag and commit.
    #[arg(long, requires = "commit")]
    tag: Option<String>,
    /// Full lowercase Git commit of the snapshot.
    #[arg(long, requires = "tag")]
    commit: Option<String>,
    /// Use the Library bundled with this Studio installation.
    #[arg(long, conflicts_with_all = ["tag", "commit"])]
    builtin: bool,
}

impl Catalog {
    fn select(&self) -> Result<(Option<Release>, PathBuf), String> {
        if let Some((tag, commit)) = self.tag.as_deref().zip(self.commit.as_deref()) {
            let release = Release::new(tag, commit)?;
            let source = release.available_source()?;
            return Ok((Some(release), source));
        }
        let selection = if self.builtin {
            phoxal_project::builtin_library_catalog()?
        } else {
            phoxal_project::library_catalog()?
        };
        Ok((selection.release, selection.source))
    }
}

impl LibraryCommand {
    pub(super) fn execute(self) -> Result<(), String> {
        let report = match self {
            Self::Fetch {
                repository,
                tag,
                commit,
            } => {
                let (release, source) =
                    phoxal_project::fetch_library(&repository, tag.as_deref(), commit.as_deref())?;
                release_report(&release, &source)
            }
            Self::Search {
                query,
                kind,
                catalog,
            } => {
                let (release, source) = catalog.select()?;
                let index = Index::scan(&source)?;
                let query = query.to_lowercase();
                let mut matches = index
                    .entries()
                    .filter(|(uid, _, entry)| {
                        kind.is_none_or(|kind| entry.kind == kind)
                            && matches_query(&query, uid, entry, &source)
                    })
                    .collect::<Vec<_>>();
                matches.sort_by(|a, b| (&a.2.name, &a.2.path).cmp(&(&b.2.name, &b.2.path)));
                let definitions = matches
                    .into_iter()
                    .map(|(uid, version, entry)| definition_report(uid, version, entry, &source))
                    .collect::<Vec<_>>();
                json!({
                    "catalog": catalog_report(release.as_ref(), &source),
                    "definitions": definitions,
                })
            }
            Self::Inspect {
                uid,
                version,
                catalog,
            } => {
                let uid = DefinitionUid::new(&uid).map_err(|error| error.to_string())?;
                let (release, source) = catalog.select()?;
                let index = Index::scan(&source)?;
                let entry = index.definition(&uid, &version)?;
                json!({
                    "catalog": catalog_report(release.as_ref(), &source),
                    "definition": definition_report(&uid, &version, entry, &source),
                })
            }
        };
        let mut output = std::io::stdout().lock();
        serde_json::to_writer(&mut output, &report).map_err(|error| error.to_string())?;
        writeln!(output).map_err(|error| error.to_string())
    }
}

fn matches_query(query: &str, uid: &DefinitionUid, entry: &Entry, source: &Path) -> bool {
    if query.trim().is_empty() {
        return true;
    }
    let searchable = format!(
        "{} {} {} {} {}",
        entry.name,
        entry.category,
        entry.tags.join(" "),
        relative_path(entry, source).display(),
        uid
    )
    .to_lowercase();
    query
        .split_whitespace()
        .all(|word| searchable.contains(word))
}

fn parse_kind(value: &str) -> Result<Kind, &'static str> {
    Kind::parse(value)
        .filter(|kind| *kind != Kind::Scenario)
        .ok_or("Expected component, system, scene, or behavior.")
}

fn relative_path<'a>(entry: &'a Entry, source: &Path) -> &'a Path {
    entry
        .path
        .strip_prefix(source)
        .expect("entry under its catalog")
}

fn definition_report(
    uid: &DefinitionUid,
    version: &DefinitionVersion,
    entry: &Entry,
    root: &Path,
) -> Value {
    json!({
        "uid": uid.to_string(),
        "version": version.to_string(),
        "kind": entry.kind.name(),
        "name": entry.name,
        "category": entry.category,
        "tags": entry.tags,
        "path": relative_path(entry, root),
        "source": entry.path,
    })
}

fn catalog_report(release: Option<&Release>, source: &Path) -> Value {
    if let Some(release) = release {
        let mut report = release_report(release, source);
        report["origin"] = if library::bundled_snapshot(source).is_some() {
            json!("builtin")
        } else {
            json!("installed")
        };
        report
    } else {
        json!({
            "origin": "builtin",
            "release": null,
            "commit": null,
            "source": source,
        })
    }
}

pub(super) fn release_report(release: &Release, source: &Path) -> Value {
    json!({
        "release": release.tag(),
        "commit": release.commit(),
        "source": source,
    })
}
