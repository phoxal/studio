//! Resolve public Mount names through the exact authored Component occurrences.

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use crate::{
    model::identity::{InstanceId, ObjectId, SourceDigest},
    source::{Definition, Endpoint, Kind, MountPlacement},
};

use super::{Diagnostic, MAX_DEPTH, Occurrence, ResolvedRoot};

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedMount {
    /// The fully scoped occurrence that owns the Solid.
    pub scope: Vec<InstanceId>,
    pub body: ObjectId,
    /// The local Mount identity after following every explicit export.
    pub id: ObjectId,
    /// The exact owning Component revision that defines both the Mount and its Solid.
    pub revision: SourceDigest,
    pub placement: MountPlacement,
}

impl ResolvedRoot {
    /// Resolve a Mount visible on this exact Component occurrence.
    /// A composite exposes descendant Mounts only through its own direct exports.
    pub fn mount(&self, scope: &[InstanceId], id: &ObjectId) -> Result<ResolvedMount, String> {
        self.mounts(&self.occurrences).resolve(scope, id)
    }

    /// Index one resolved occurrence tree for repeated Mount lookups.
    /// Pass the main tree or one complete passive spawn template tree from this closure.
    pub fn mounts<'a>(&'a self, occurrences: &'a [Occurrence]) -> Mounts<'a> {
        Mounts::new(self, occurrences)
    }
}

/// Lookup of visible Mounts within a single resolved occurrence tree.
pub struct Mounts<'a> {
    root: &'a ResolvedRoot,
    occurrences: BTreeMap<&'a [InstanceId], Option<&'a Occurrence>>,
    revisions: RefCell<BTreeMap<&'a Path, SourceDigest>>,
}

impl<'a> Mounts<'a> {
    fn new(root: &'a ResolvedRoot, occurrences: &'a [Occurrence]) -> Self {
        let mut by_scope = BTreeMap::new();
        for occurrence in occurrences {
            by_scope
                .entry(occurrence.path.instances.as_slice())
                .and_modify(|prior| *prior = None)
                .or_insert(Some(occurrence));
        }
        Self {
            root,
            occurrences: by_scope,
            revisions: RefCell::default(),
        }
    }

    fn occurrence(&self, scope: &[InstanceId]) -> Option<&'a Occurrence> {
        self.occurrences.get(scope).copied().flatten()
    }

    /// Resolve a local Mount or an explicit chain of direct exports at this exact scope.
    pub fn resolve(&self, scope: &[InstanceId], id: &ObjectId) -> Result<ResolvedMount, String> {
        if scope.len() > MAX_DEPTH {
            return Err("The Mount occurrence path is too deep.".into());
        }
        let mut scope = scope.to_vec();
        let mut id = id;
        let mut occurrence = self.occurrence(&scope).ok_or_else(|| {
            format!(
                "Mount {} requires a unique Component occurrence.",
                name(&scope, id)
            )
        })?;
        loop {
            let document = self
                .root
                .definitions
                .get(&occurrence.source)
                .map(|source| &source.document);
            let Some(document) = document.filter(|document| document.kind() == Kind::Component)
            else {
                return Err(format!(
                    "Mount {} requires a Component definition.",
                    name(&scope, id)
                ));
            };
            let Definition::Assembly(assembly) = document.definition() else {
                return Err(format!(
                    "Mount {} requires a Component definition.",
                    name(&scope, id)
                ));
            };
            let mut local = assembly.mounts.iter().filter(|mount| &mount.id == id);
            let mut exports = assembly
                .mount_exports
                .iter()
                .filter(|export| &export.id == id);
            match (local.next(), exports.next()) {
                (Some(mount), None)
                    if local.next().is_none() && !document.is_composite_component() =>
                {
                    let mut bodies = assembly
                        .solids
                        .iter()
                        .filter(|solid| solid.id == mount.body);
                    if bodies.next().is_none() || bodies.next().is_some() {
                        return Err(format!(
                            "Mount {} requires a unique local Solid named {}.",
                            name(&scope, id),
                            mount.body
                        ));
                    }
                    let revision = *self
                        .revisions
                        .borrow_mut()
                        .entry(occurrence.source.as_path())
                        .or_insert_with(|| document.digest());
                    return Ok(ResolvedMount {
                        scope,
                        body: mount.body.clone(),
                        id: mount.id.clone(),
                        revision,
                        placement: mount.placement.clone(),
                    });
                }
                (None, Some(export))
                    if exports.next().is_none() && document.is_composite_component() =>
                {
                    let owner = occurrence;
                    let direct = assembly
                        .integration
                        .children
                        .iter()
                        .filter(|child| child.id == export.child)
                        .count()
                        == 1;
                    scope.push(export.child.clone());
                    let Some(next) = self.occurrence(&scope).filter(|child| {
                        direct
                            && scope.len() <= MAX_DEPTH
                            && child.path.root == owner.path.root
                            && child.declaration.as_ref().is_some_and(|(source, id)| {
                                source == &owner.source && id == &export.child
                            })
                    }) else {
                        scope.pop();
                        return Err(format!(
                            "Mount export {} requires a resolved direct child named {}.",
                            name(&scope, id),
                            export.child,
                        ));
                    };
                    occurrence = next;
                    id = &export.mount;
                }
                (None, None) => {
                    return Err(format!(
                        "No Mount or Mount export named {}.",
                        name(&scope, id)
                    ));
                }
                _ => {
                    return Err(format!(
                        "Mount {} has conflicting or misplaced declarations.",
                        name(&scope, id)
                    ));
                }
            }
        }
    }
}

fn name(scope: &[InstanceId], id: &ObjectId) -> String {
    scope
        .iter()
        .map(InstanceId::as_str)
        .chain([id.as_str()])
        .collect::<Vec<_>>()
        .join("/")
}

pub(super) fn diagnostics(root: &ResolvedRoot) -> Vec<Diagnostic> {
    if !root.definitions.values().any(|source| {
        let Definition::Assembly(assembly) = source.document.definition() else {
            return false;
        };
        !assembly.mount_exports.is_empty()
            || assembly.integration.attachments.iter().any(|attachment| {
                matches!(attachment.a, Endpoint::Mount { .. })
                    || matches!(attachment.b, Endpoint::Mount { .. })
            })
    }) {
        return Vec::new();
    }
    let mut diagnostics = Vec::new();
    let mut reported = BTreeSet::new();
    for occurrences in std::iter::once(&root.occurrences).chain(root.spawn_templates.values()) {
        let mounts = root.mounts(occurrences);
        for occurrence in occurrences {
            let Some(source) = root.definitions.get(&occurrence.source) else {
                continue;
            };
            let Definition::Assembly(assembly) = source.document.definition() else {
                continue;
            };
            let mut check = |object: &ObjectId, field, scope: &[InstanceId], mount: &ObjectId| {
                if let Err(error) = mounts.resolve(scope, mount)
                    && reported.insert((&occurrence.source, object.clone(), field))
                {
                    let element = source.document.object_element(object.as_str()).unwrap_or(0);
                    diagnostics.push(Diagnostic {
                        path: occurrence.source.clone(),
                        issue: source.document.issue(element, Some(field), &error),
                    });
                }
            };
            for export in &assembly.mount_exports {
                check(&export.id, "mount", &occurrence.path.instances, &export.id);
            }
            for attachment in &assembly.integration.attachments {
                for (field, endpoint) in [("a", &attachment.a), ("b", &attachment.b)] {
                    if let Endpoint::Mount { child, mount } = endpoint
                        && assembly.integration.children.iter().any(|c| &c.id == child)
                    {
                        let mut scope = occurrence.path.instances.clone();
                        scope.push(child.clone());
                        check(&attachment.id, field, &scope, mount);
                    }
                }
            }
        }
    }
    diagnostics
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::identity::DefinitionUid;
    use crate::source::Pose;
    use std::{fs, path::PathBuf, time::SystemTime};

    #[test]
    fn mount_exports_follow_exact_direct_children_without_retargeting_repeated_components() {
        struct Scratch(PathBuf);
        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let scratch = Scratch(std::env::temp_dir().join(format!(
            "phoxal-mount-resolution-{}-{}",
            std::process::id(),
            SystemTime::UNIX_EPOCH.elapsed().unwrap().as_nanos(),
        )));
        fs::create_dir(&scratch.0).unwrap();
        let write = |path: &str, tag: &str, key, body: &str| {
            let path = scratch.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let uid = DefinitionUid::from_bytes([key; 16]).unwrap();
            fs::write(
                path,
                format!("<{tag} schema=\"1\" uid=\"{uid}\">{body}</{tag}>\n"),
            )
            .unwrap();
        };
        const ARM_PATH: &str = "carrier/arm/component.xml";
        const HAND: &str = r#"<include id="hand" path="hand/component.xml" ownership="owned"/>"#;
        write(
            "carrier/arm/hand/component.xml",
            "component",
            41,
            r#"
            <solid id="base" geometry="box" size="0.12 0.12 0.02"/>
            <mount id="pin" body="base" position="0.01 0.02 0.03"/>"#,
        );
        write(
            ARM_PATH,
            "component",
            42,
            &format!(
                "{HAND}{}",
                r#"
            <mount_export id="tool" child="hand" mount="pin"/>"#
            ),
        );
        write(
            "carrier/component.xml",
            "component",
            43,
            r#"
            <include id="arm" path="arm/component.xml" ownership="owned"/>
            <mount_export id="end" child="arm" mount="tool"/>"#,
        );
        write(
            "system.xml",
            "system",
            44,
            r#"
            <include id="left" path="carrier/component.xml" ownership="owned"/>
            <include id="right" path="carrier/component.xml" ownership="owned" position="2 0 0"/>"#,
        );

        let path = scratch.0.join("system.xml");
        let resolved = super::super::resolve(&path).unwrap();
        resolved.require_valid().unwrap();
        let id = |value| ObjectId::new(value).unwrap();
        let scope = |path: &str| {
            path.split('/')
                .map(|value| InstanceId::new(value).unwrap())
                .collect::<Vec<_>>()
        };
        for replica in ["left", "right"] {
            let mount = resolved.mount(&scope(replica), &id("end")).unwrap();
            assert_eq!(mount.scope, scope(&format!("{replica}/arm/hand")));
            assert_eq!(mount.body, id("base"));
            assert_eq!(mount.id, id("pin"));
            let leaf = scratch
                .0
                .join("carrier/arm/hand/component.xml")
                .canonicalize()
                .unwrap();
            assert_eq!(
                mount.revision,
                resolved.definitions[&leaf].document.digest()
            );
            assert_eq!(
                mount.placement,
                MountPlacement::Local(Pose {
                    position: [0.01, 0.02, 0.03],
                    ..Pose::default()
                })
            );
        }
        assert!(resolved.mount(&scope("left"), &id("pin")).is_err());
        assert!(resolved.mount(&scope("missing"), &id("end")).is_err());

        let mut ambiguous = resolved.clone();
        let duplicate = ambiguous
            .occurrences
            .iter()
            .find(|occurrence| occurrence.path.instances == scope("left/arm"))
            .unwrap()
            .clone();
        ambiguous.occurrences.push(duplicate);
        assert!(
            ambiguous
                .mount(&scope("left"), &id("end"))
                .unwrap_err()
                .contains("resolved direct child")
        );
        assert!(ambiguous.mount(&scope("right"), &id("end")).is_ok());

        write(ARM_PATH, "component", 42, HAND);
        let stale_export = super::super::resolve(&path).unwrap();
        let issues = stale_export
            .diagnostics
            .iter()
            .filter(|diagnostic| {
                diagnostic.path.ends_with("carrier/component.xml")
                    && diagnostic.issue.object.as_deref() == Some("end")
            })
            .collect::<Vec<_>>();
        let [issue] = issues.as_slice() else {
            panic!("Expected one diagnostic for the broken export");
        };
        assert_eq!(issue.issue.field.as_deref(), Some("mount"));
        assert!(
            issue
                .to_string()
                .contains("No Mount or Mount export named left/arm/tool")
        );
    }
}
