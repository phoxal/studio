//! Group Scene placements through the same transaction used for in-context Components.
use super::*;
use phoxal_tooling::source::{AnchorTarget, Endpoint, SceneReference};
use std::collections::BTreeSet;

impl DocumentSession {
    /// Wrap selected Scene Components in a local composite without writing files or
    /// changing the included definitions. Attachments are authored in the composite.
    pub fn create_scene_assembly(
        &mut self,
        owner: &Path,
        name: &str,
        uid: DefinitionUid,
        assembly_id: InstanceId,
        participants: &BTreeSet<InstanceId>,
    ) -> Result<ResolvedRoot, String> {
        if owner != self.entry || participants.is_empty() {
            return Err("Select one or more Component participants in the Scene.".into());
        }
        let Definition::Scene(scene) = self.root().definition() else {
            return Err("Open the Scene in Design to assemble its participants.".into());
        };
        let includes = scene
            .occurrences
            .iter()
            .filter(|child| participants.contains(&child.id))
            .collect::<Vec<_>>();
        if includes.len() != participants.len() {
            return Err("The selected participants are no longer in the Scene.".into());
        }
        let mut fixed = includes
            .iter()
            .filter(|child| matches!(child.placement, Placement::Fixed(_)));
        let anchor = fixed.next().copied();
        if fixed.next().is_some() {
            return Err("An assembly can keep one Scene anchor. Unfix the other selected participants first.".into());
        }
        self.require_unused_scene_placements(owner, participants)?;

        let root = self.clone().resolve()?;
        root.require_valid()?;
        let (mut candidate, draft) = self.begin_component_draft(owner, name, uid, assembly_id)?;
        let folder = draft
            .path
            .parent()
            .ok_or("The assembly has no source folder.")?;
        let mut additions = Vec::new();
        for child in &includes {
            let scope = std::slice::from_ref(&child.id);
            let occurrence = root
                .occurrences
                .iter()
                .find(|occurrence| occurrence.path.instances == scope)
                .ok_or("A selected participant could not be resolved.")?;
            if root.definitions[&occurrence.source].document.kind() != Kind::Component {
                return Err(
                    "Select Components to assemble. A System keeps its own root assembly.".into(),
                );
            }
            let mut placed = (*child).clone();
            placed.placement = Placement::Free;
            placed.reference = match &child.reference {
                Reference::Owned(_) => {
                    Reference::Owned(crate::reuse::relative(folder, &occurrence.source)?)
                }
                Reference::External(_) => {
                    Reference::External(crate::reuse::relative(folder, &occurrence.source)?)
                }
                Reference::Library(alias) => Reference::Library(alias.clone()),
            };
            if child.package_entry.is_some() {
                let entry = root
                    .occurrence_package_entry(scope)
                    .ok_or("The selected Component's linked package could not be resolved.")?;
                placed.package_entry = Some(crate::reuse::relative(folder, &entry)?);
            }
            additions.push(Edit::AddInclude(placed));
        }

        // The composite starts at the Scene origin. The existing relative placements
        // therefore describe the same physical poses after the path gains a parent.
        let primary = anchor.unwrap_or(includes[0]);
        additions.push(Edit::SetPrimary(Primary::Child(primary.id.clone())));
        candidate.apply(&draft.path, &additions)?;

        let parent = &candidate.files[owner].document;
        let mut grouped = parent
            .definition()
            .children()
            .iter()
            .find(|child| child.id == draft.occurrence)
            .cloned()
            .ok_or("The new assembly placement is unavailable.")?;
        if let Some(fixed) = anchor {
            grouped.placement = transferred_anchor(fixed)?;
        }
        let mut replacements = vec![Edit::ReplaceInclude(grouped)];
        for child in includes {
            let id = ObjectId::new(child.id.as_str()).map_err(|error| error.to_string())?;
            replacements.push(Edit::Remove(id));
        }
        candidate
            .files
            .get_mut(owner)
            .expect("checked Scene")
            .document = Arc::new(super::super::apply_edits(parent, &replacements)?);
        candidate.resolve()?.require_valid()?;
        self.finish_component_draft(&draft, &candidate, None)
    }

    fn require_unused_scene_placements(
        &self,
        scene: &Path,
        participants: &BTreeSet<InstanceId>,
    ) -> Result<(), String> {
        let project = self
            .project
            .as_ref()
            .map(super::super::ProjectSession::current)
            .transpose()?;
        let paths = self
            .files
            .keys()
            .chain(project.iter().flat_map(|project| &project.definitions))
            .collect::<BTreeSet<_>>();
        for path in paths {
            let document = self
                .files
                .get(path)
                .map(|state| Ok(state.document.clone()))
                .unwrap_or_else(|| resolution::read_source(path))?;
            let Definition::Scenario(scenario) = document.definition() else {
                continue;
            };
            let Some(template) = scenario.template.as_ref() else {
                continue;
            };
            let SceneReference::Local(relative) = &template.reference else {
                continue;
            };
            let Some(folder) = path.parent() else {
                continue;
            };
            if folder.join(relative).canonicalize().ok().as_deref() == Some(scene)
                && (scenario
                    .overrides
                    .iter()
                    .any(|placement| participants.contains(&placement.occurrence))
                    || scenario
                        .connections
                        .iter()
                        .any(|connection| participants.contains(&connection.controller.owner)))
            {
                return Err(format!(
                    "{} uses these participant paths. Remove their Scenario placement overrides or connections first.",
                    document.header().name
                ));
            }
        }
        Ok(())
    }
}

fn transferred_anchor(child: &Include) -> Result<Placement, String> {
    let Placement::Fixed(mut anchor) = child.placement.clone() else {
        return Ok(Placement::Free);
    };
    anchor.endpoint = match anchor.endpoint {
        AnchorTarget::Primary => AnchorTarget::Primary,
        AnchorTarget::Body(Endpoint::Solid(solid)) => AnchorTarget::Body(Endpoint::Body {
            path: vec![child.id.clone()],
            solid,
        }),
        AnchorTarget::Body(Endpoint::Body { mut path, solid }) => {
            path.insert(0, child.id.clone());
            AnchorTarget::Body(Endpoint::Body { path, solid })
        }
        AnchorTarget::Body(Endpoint::Mount { .. }) => {
            return Err("A Scene anchor requires a Solid endpoint.".into());
        }
    };
    Ok(Placement::Fixed(anchor))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn uid(byte: u8) -> DefinitionUid {
        DefinitionUid::from_bytes([byte; 16]).unwrap()
    }

    fn id(name: &str) -> InstanceId {
        InstanceId::new(name).unwrap()
    }

    #[test]
    fn scene_assembly_preserves_the_anchor_and_staged_components_through_undo_and_save() {
        let directory = tempfile::tempdir().unwrap();
        let owner = directory
            .path()
            .canonicalize()
            .unwrap()
            .join("bench.scene.xml");
        let motor_path = owner.with_file_name("motor.xml");
        let motor = format!(
            r#"<component schema="1" uid="{}" name="Motor"><solid id="case" geometry="box" size="1 1 1"/><primary body="case"/></component>"#,
            uid(21),
        );
        let bench = format!(
            r#"<scene schema="1" uid="{}" name="Bench"><environment gravity="0 0 0" ground="false"/><include id="motor" path="motor.xml" ownership="owned" position="1 2 3" placement="fixed"><anchor endpoint="solid:case"/></include></scene>"#,
            uid(22),
        );
        fs::write(&motor_path, &motor).unwrap();
        fs::write(&owner, &bench).unwrap();

        let mut session = DocumentSession::open(&owner).unwrap();
        let (draft, support) = session
            .begin_component_draft(&owner, "Support", uid(23), id("support"))
            .unwrap();
        session
            .finish_component_draft(&support, &draft, None)
            .unwrap();

        let group = id("bench-assembly");
        let view = session
            .create_scene_assembly(
                &owner,
                "Bench assembly",
                uid(24),
                group.clone(),
                &BTreeSet::from([id("motor"), id("support")]),
            )
            .unwrap();
        let grouped = &session.root().definition().children()[0];
        let Placement::Fixed(anchor) = &grouped.placement else {
            panic!("The new assembly must retain the Scene anchor.");
        };
        assert_eq!(
            anchor.endpoint,
            AnchorTarget::Body(Endpoint::Body {
                path: vec![id("motor")],
                solid: ObjectId::new("case").unwrap(),
            })
        );
        let nested = |child: &str| {
            view.occurrences
                .iter()
                .find(|occurrence| occurrence.path.instances == [group.clone(), id(child)])
                .unwrap()
        };
        assert_eq!(nested("motor").source, motor_path);
        assert_eq!(nested("motor").pose.position, [1., 2., 3.]);
        assert_eq!(nested("support").source, support.path);
        assert!(!support.path.exists());
        assert_eq!(fs::read_to_string(&owner).unwrap(), bench);

        assert!(session.undo().unwrap());
        assert_eq!(session.root().definition().children().len(), 2);
        assert!(session.redo().unwrap());
        assert_eq!(session.root().definition().children().len(), 1);
        session.save().unwrap();
        assert_eq!(fs::read_to_string(&motor_path).unwrap(), motor);
        assert!(support.path.is_file());
        let reopened = DocumentSession::open(&owner).unwrap().resolve().unwrap();
        assert!(
            reopened
                .occurrences
                .iter()
                .any(|occurrence| { occurrence.path.instances == [group.clone(), id("support")] })
        );
    }
}
