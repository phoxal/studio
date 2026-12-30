use std::collections::BTreeMap;
use std::sync::Arc;

use crate::format::Diagnostic;
use crate::format::xml::Syntax;
use crate::model::identity::{ObjectId, SourceDigest};

use super::parse;
use super::{
    Assembly, Definition, Geometry, Header, JointKind, Kind, MaterialDefinition, MaterialRef, Solid,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub element: usize,
    pub field: Option<String>,
    pub object: Option<String>,
    pub diagnostic: Diagnostic,
}
#[derive(Clone, Debug)]
pub struct SourceDocument {
    syntax: Syntax,
    header: Header,
    definition: Arc<Definition>,
    materials: BTreeMap<ObjectId, MaterialDefinition>,
    issues: Vec<Issue>,
}
/// Immutable validated source bytes and their typed assembly projection, suitable for capture.
/// This is source validation, not active resource admission or execution authorization.
#[derive(Clone, Debug)]
pub struct ValidatedAssembly {
    document: Arc<SourceDocument>,
}
impl ValidatedAssembly {
    pub fn assembly(&self) -> &Assembly {
        let Definition::Assembly(c) = self.document.definition() else {
            unreachable!()
        };
        c
    }
    pub fn document(&self) -> &SourceDocument {
        &self.document
    }
}
impl SourceDocument {
    pub(super) fn new(
        syntax: Syntax,
        header: Header,
        definition: Definition,
        materials: BTreeMap<ObjectId, MaterialDefinition>,
        issues: Vec<Issue>,
    ) -> Self {
        Self {
            syntax,
            header,
            definition: Arc::new(definition),
            materials,
            issues,
        }
    }

    pub fn parse(source: &str) -> Result<Self, Diagnostic> {
        parse::document(Syntax::parse(source)?)
    }
    pub fn source(&self) -> &str {
        self.syntax.source()
    }
    pub fn syntax(&self) -> &Syntax {
        &self.syntax
    }
    pub fn header(&self) -> &Header {
        &self.header
    }
    pub fn definition(&self) -> &Definition {
        &self.definition
    }
    /// Assemblies can share an immutable definition until a local parameter overrides it.
    pub fn shared_definition(&self) -> Arc<Definition> {
        Arc::clone(&self.definition)
    }
    pub fn materials(&self) -> &BTreeMap<ObjectId, MaterialDefinition> {
        &self.materials
    }
    pub fn material_users(&self, id: &ObjectId) -> Vec<String> {
        self.material_users_excluding(id, None)
    }
    fn material_users_excluding(
        &self,
        id: &ObjectId,
        exclude_solid: Option<&ObjectId>,
    ) -> Vec<String> {
        let elements = self.syntax.elements();
        elements
            .iter()
            .filter_map(|element| {
                let attribute = element.attribute("physical_material")?;
                if attribute.value() != id.as_str() {
                    return None;
                }
                let owner = match element.name() {
                    "solid" => Some(element),
                    "material_region" | "collision_cylinder" => {
                        element.parent().map(|i| &elements[i])
                    }
                    _ => None,
                };
                if exclude_solid.is_some_and(|excluded| {
                    owner
                        .and_then(|e| e.attribute("id"))
                        .is_some_and(|a| a.value() == excluded.as_str())
                }) {
                    return None;
                }
                match element.name() {
                    "environment" => Some("Ground".into()),
                    "solid" => element
                        .attribute("label")
                        .or_else(|| element.attribute("id"))
                        .map(|name| name.value().to_string()),
                    "material_region" | "collision_cylinder" => {
                        let solid = &elements[element.parent()?];
                        let owner = solid.attribute("label").or_else(|| solid.attribute("id"))?;
                        let field = if element.name() == "material_region" {
                            "material"
                        } else {
                            "region"
                        };
                        let region = element.attribute(field)?;
                        Some(alloc::format!("{} / {}", owner.value(), region.value()))
                    }
                    _ => None,
                }
            })
            .collect()
    }
    pub fn material_users_with_solid(
        &self,
        id: &ObjectId,
        solid: &Solid,
        label: &str,
    ) -> Vec<String> {
        let mut users = self.material_users_excluding(id, Some(&solid.id));
        let reference = MaterialRef::Local(id.clone());
        if solid.physical == reference {
            users.push(label.into());
        }
        users.extend(
            solid
                .regions
                .iter()
                .filter(|region| region.physical == reference)
                .map(|region| alloc::format!("{label} / {}", region.material)),
        );
        users.sort();
        users
    }
    pub fn kind(&self) -> Kind {
        self.definition.kind()
    }

    /// An empty Component can still become either an integrated or a composite assembly.
    pub fn can_include_components(&self) -> bool {
        match self.kind() {
            Kind::System | Kind::Scene | Kind::Scenario => true,
            Kind::Component => self
                .syntax
                .elements()
                .iter()
                .filter(|element| element.parent() == Some(0))
                .all(|element| {
                    super::vocabulary::component_composition_record(element.name())
                        && (element.name() != "primary" || element.attribute("body").is_none())
                }),
            Kind::Behavior => false,
        }
    }

    pub fn is_composite_component(&self) -> bool {
        self.kind() == Kind::Component && !self.definition.children().is_empty()
    }

    /// Display labels stay in authored source; stable object identities remain unchanged.
    pub fn object_name(&self, id: &ObjectId) -> String {
        if let Some(label) = self
            .object_element(id.as_str())
            .and_then(|i| self.syntax.elements()[i].attribute("label"))
            .map(|a| a.value())
            .filter(|s| !s.is_empty())
        {
            return label.to_string();
        }
        let generated =
            id.as_str().rsplit('_').next().is_some_and(|tail| {
                tail.len() == 32 && tail.bytes().all(|b| b.is_ascii_hexdigit())
            });
        if !generated {
            return id.to_string();
        }
        if let Definition::Assembly(c) = self.definition() {
            if let Some(s) = c.solids.iter().find(|s| &s.id == id) {
                return match s.geometry {
                    Geometry::Box(_) => "Box",
                    Geometry::Sphere(_) => "Sphere",
                    Geometry::Cylinder { .. } => "Cylinder",
                    Geometry::Capsule { .. } => "Capsule",
                    Geometry::Imported { .. } => "Mesh",
                }
                .into();
            }
            if let Some(j) = c.joints.iter().find(|j| &j.id == id) {
                return match j.kind {
                    JointKind::Fixed => "Fixed Joint",
                    JointKind::Rotational => "Rotational Joint",
                    JointKind::Linear => "Linear Joint",
                }
                .into();
            }
        }
        if self
            .definition
            .integration()
            .is_some_and(|i| i.attachments.iter().any(|a| &a.id == id))
        {
            return "Rigid attachment".into();
        }
        self.definition
            .children()
            .iter()
            .find(|c| c.id.as_str() == id.as_str())
            .and_then(|c| c.label.clone())
            .unwrap_or_else(|| id.to_string())
    }
    pub fn issues(&self) -> &[Issue] {
        &self.issues
    }
    pub fn is_valid(&self) -> bool {
        self.issues.is_empty()
    }
    pub fn digest(&self) -> SourceDigest {
        SourceDigest::capture(self.source().as_bytes())
    }
    /// Returns exactly the authored source, preserving comments and invalid semantic fields.
    pub fn write(&self) -> String {
        self.source().to_string()
    }
    pub fn object_element(&self, id: &str) -> Option<usize> {
        let elements = self.syntax.elements();
        elements.iter().position(|element| {
            element
                .attribute("id")
                .is_some_and(|attribute| attribute.value() == id)
        })
    }
    pub fn issue(&self, element: usize, field: Option<&str>, message: &str) -> Issue {
        issue(&self.syntax, element, field, message)
    }
    pub fn into_validated_assembly(self) -> Result<ValidatedAssembly, Diagnostic> {
        if let Some(issue) = self.issues.first() {
            return Err(issue.diagnostic.clone());
        }
        if !self.kind().is_assembly() {
            return Err(self
                .syntax
                .diagnostic(0, "physical bindings require a Component or System"));
        }
        Ok(ValidatedAssembly {
            document: Arc::new(self),
        })
    }
}
pub(super) fn issue(syntax: &Syntax, element: usize, field: Option<&str>, message: &str) -> Issue {
    let elements = syntax.elements();
    let e = &elements[element];
    let mut diagnostic = syntax.diagnostic(element, message);
    if let Some(a) = field.and_then(|f| e.attribute(f)) {
        let at = a.value_span().start;
        let prefix = &syntax.source()[..at];
        diagnostic.line = prefix.bytes().filter(|b| *b == b'\n').count() + 1;
        diagnostic.column = prefix.rsplit('\n').next().unwrap_or("").chars().count() + 1;
    }
    Issue {
        element,
        field: field.map(ToString::to_string),
        object: e.attribute("id").map(|a| a.value().to_string()),
        diagnostic,
    }
}

#[cfg(test)]
mod tests {
    use super::SourceDocument;
    use crate::source::{Definition, Edit};

    #[test]
    fn physical_capabilities_belong_to_integrated_components() {
        let records = [
            "battery",
            "computing",
            "charge_port",
            "contact_sensor",
            "range_sensor",
            "camera",
            "light",
            "vacuum",
            "imu",
        ];
        let system = r#"<system schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae"/>"#;
        for record in records {
            let body = format!(r#"<{record} id="feature"/>"#);
            let source = system.replace("/>", &format!(">{body}</system>"));
            let document = SourceDocument::parse(&source).unwrap();
            assert_eq!(document.write(), source);
            assert!(
                document.issues().iter().any(|issue| {
                    issue.object.as_deref() == Some("feature")
                        && issue
                            .diagnostic
                            .to_string()
                            .contains("element is illegal in this owner")
                }),
                "{record}: {:?}",
                document.issues()
            );
        }

        let integrated = SourceDocument::parse(
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
            <battery id="pack" capacity_j="100" max_w="10" voltage="5"/>
            <computing id="board" profile="phoxal.virtual.v1"/>
        </component>"#,
        )
        .unwrap();
        assert!(integrated.is_valid(), "{:?}", integrated.issues());
        let Definition::Assembly(component) = integrated.definition() else {
            panic!("expected a Component");
        };
        let composite = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
            <include id="child" ownership="owned" path="child/component.xml"/>
        </component>"#;
        for edit in [
            Edit::SetBattery(component.batteries[0].clone()),
            Edit::SetComputing(component.computing[0].clone()),
        ] {
            assert!(integrated.apply(&edit).unwrap().is_valid());
            for owner in [system, composite] {
                let document = SourceDocument::parse(owner).unwrap();
                assert!(
                    document
                        .apply(&edit)
                        .unwrap_err()
                        .to_string()
                        .contains("Physical capabilities belong to an integrated Component.")
                );
            }
        }
    }

    #[test]
    fn source_round_trips_whitespace_and_comments() {
        let source = "<system schema=\"1\" uid=\"uid://aeaqcaibaeaqcaibaeaqcaibae\" name=\"Draft\">\n  <!-- preserve me -->\n</system>\n";
        let document = SourceDocument::parse(source).expect("well-formed System XML");
        assert_eq!(document.write(), source);
    }
}
