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
    definition: Definition,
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
            definition,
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
        if let Definition::Assembly(c) = &self.definition {
            if let Some(s) = c.solids.iter().find(|s| &s.id == id) {
                return match s.geometry {
                    Geometry::Box(_) => "Box",
                    Geometry::Sphere(_) => "Sphere",
                    Geometry::Cylinder { .. } => "Cylinder",
                    Geometry::Capsule { .. } => "Capsule",
                    Geometry::Cad(_) => "CAD Solid",
                    Geometry::Imported { .. } => "Imported Solid",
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
            if c.mounts.iter().any(|mount| &mount.id == id) {
                return "Mount".into();
            }
            if c.mount_exports.iter().any(|export| &export.id == id) {
                return "Mount export".into();
            }
            if c.sketches.iter().any(|sketch| &sketch.id == id) {
                return "Sketch".into();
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
            !element.parent().is_some_and(|parent| {
                super::vocabulary::id_is_owner_scoped(element.name(), elements[parent].name())
            }) && element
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
    let owner = core::iter::successors(e.parent(), |&ancestor| elements[ancestor].parent())
        .find_map(|ancestor| match elements[ancestor].name() {
            "cad" => elements[ancestor].parent(),
            "sketch" if elements[ancestor].parent() == Some(0) => Some(ancestor),
            _ => None,
        })
        .map_or(e, |owner| &elements[owner]);
    Issue {
        element,
        field: field.map(ToString::to_string),
        object: owner.attribute("id").map(|a| a.value().to_string()),
        diagnostic,
    }
}

#[cfg(test)]
mod tests {
    use super::SourceDocument;
    use crate::source::{CadBase, Definition, Edit, Geometry};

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
    fn component_sketch_profiles_have_local_ids_and_validate_under_the_sketch() {
        let source = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
            <sketch id="outline" label="Plate outlines" plane="xy" offset="1 mm + 2 mm">
                <profile id="outline">
                    <rectangle width="40 mm" height="20 mm"/>
                    <cutout><circle diameter="8 mm"/></cutout>
                </profile>
                <profile id="fixture"><circle x="70 mm" diameter="10 mm"/></profile>
            </sketch>
            <sketch id="template" plane="custom" origin="0.01 0 0.02" rotation="0 0 0 1">
                <profile id="outline"><rectangle width="30 mm" height="20 mm"/></profile>
            </sketch>
            <sketch id="blank" plane="yz"/>
        </component>"#;
        let document = SourceDocument::parse(source).unwrap();
        assert!(document.is_valid(), "{:?}", document.issues());
        let Definition::Assembly(assembly) = document.definition() else {
            panic!("expected a Component");
        };
        assert!(assembly.solids.is_empty());
        assert_eq!(assembly.sketches.len(), 3);
        assert_eq!(assembly.sketches[0].offset.metres(), 0.003);
        assert_eq!(assembly.sketches[0].profiles.len(), 2);
        assert_eq!(assembly.sketches[0].profiles[0].cutouts.len(), 1);
        assert!(assembly.sketches[2].profiles.is_empty());
        assert!(document.object_element("fixture").is_none());
        assert_eq!(
            document.object_name(&assembly.sketches[0].id),
            "Plate outlines"
        );
        assert_eq!(document.write(), source);
        for (invalid, message) in [
            (
                source.replace("id=\"fixture\"", "id=\"outline\""),
                "Profile IDs must be unique",
            ),
            (
                source.replace("width=\"40 mm\"", "width=\"solid_width\""),
                "Unknown local parameter",
            ),
            (
                source.replace("<rectangle width=\"40 mm\" height=\"20 mm\"/>", ""),
                "exterior profile before its cutouts",
            ),
        ] {
            let invalid = SourceDocument::parse(&invalid).unwrap();
            assert!(
                invalid.issues().iter().any(|issue| {
                    issue.object.as_deref() == Some("outline")
                        && issue.diagnostic.to_string().contains(message)
                }),
                "{:?}",
                invalid.issues()
            );
        }
        let invalid = source.replace(
            "<sketch id=\"blank\" plane=\"yz\"/>",
            "<include id=\"child\" ownership=\"owned\" path=\"child/component.xml\"/>",
        );
        for invalid in [invalid, source.replace("component", "system")] {
            let invalid = SourceDocument::parse(&invalid).unwrap();
            assert!(
                invalid
                    .issues()
                    .iter()
                    .any(|issue| issue.object.as_deref() == Some("outline"))
            );
            assert!(
                invalid
                    .apply(&Edit::UpsertSketch(assembly.sketches[0].clone()))
                    .is_err()
            );
        }
    }

    #[test]
    fn equal_diameters_require_distinct_circles_with_one_shared_expression() {
        let source = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
            <cad_parameter name="bore" value="8 mm"/>
            <sketch id="layout" plane="xy">
                <profile id="plate">
                    <rectangle width="100 mm" height="50 mm"/>
                    <cutout><circle x="-20 mm" diameter="bore"/></cutout>
                    <cutout><circle x="20 mm" diameter="bore"/></cutout>
                </profile>
                <equal_diameters first="plate" first_cutout="1" second="plate" second_cutout="2"/>
            </sketch>
        </component>"#;
        let document = SourceDocument::parse(source).unwrap();
        assert!(document.is_valid(), "{:?}", document.issues());
        let Definition::Assembly(component) = document.definition() else {
            panic!("expected a Component");
        };
        let mut sketch = component.sketches[0].clone();
        sketch.label = "Matched bores".into();
        let changed = document.apply(&Edit::UpsertSketch(sketch.clone())).unwrap();
        let Definition::Assembly(component) = changed.definition() else {
            panic!("expected a Component");
        };
        assert_eq!(component.sketches, [sketch]);
        let resized = SourceDocument::parse(&changed.source().replace("8 mm", "10 mm")).unwrap();
        let Definition::Assembly(component) = resized.definition() else {
            panic!("expected a Component");
        };
        let sketch = &component.sketches[0];
        for circle in &sketch.equal_diameters[0].0 {
            assert_eq!(sketch.circle_diameter(circle).unwrap().metres(), 0.01);
        }
        for (invalid, message) in [
            (
                source.replace("second_cutout=\"2\"", "second_cutout=\"3\""),
                "circular Sketch boundary",
            ),
            (
                source.replace("second_cutout=\"2\"", "second_cutout=\"1\""),
                "one Equal relationship",
            ),
            (
                source.replace(
                    "x=\"20 mm\" diameter=\"bore\"",
                    "x=\"20 mm\" diameter=\"8 mm\"",
                ),
                "Conflicting Equal relationship",
            ),
        ] {
            let invalid = SourceDocument::parse(&invalid).unwrap();
            assert!(
                invalid
                    .issues()
                    .iter()
                    .any(|issue| issue.diagnostic.to_string().contains(message))
            );
        }
    }

    #[test]
    fn component_sketch_construction_lines_round_trip_without_changing_a_linked_solid() {
        use crate::source::CadLength;

        let source = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
            <cad_parameter name="reach" value="40 mm"/>
            <sketch id="outline" plane="xy">
                <construction_line id="guide" x="0" y="0" end_x="reach" end_y="0"/>
                <profile id="plate"><rectangle width="40 mm" height="20 mm"/></profile>
            </sketch>
            <sketch id="second" plane="xz">
                <construction_line id="guide" x="-1 mm" y="0" end_x="1 mm" end_y="0"/>
            </sketch>
            <solid id="blank" geometry="cad" mass="0.5" inertia="1 1 1 0 0 0"><cad>
                <extrude id="base" sketch="outline" profile="plate" depth="3 mm"/>
            </cad></solid>
        </component>"#;
        let document = SourceDocument::parse(source).unwrap();
        assert!(document.is_valid(), "{:?}", document.issues());
        let Definition::Assembly(before) = document.definition() else {
            panic!("expected a Component");
        };
        let mut sketch = before.sketches[0].clone();
        assert_eq!(
            sketch.construction_lines[0].endpoints(),
            [[0., 0.], [0.04, 0.]]
        );
        assert_eq!(sketch.construction_lines[0].end[0].expression(), "reach");
        assert!(before.sketches[1].profiles.is_empty());
        assert!(document.object_element("guide").is_none());

        sketch.construction_lines[0].end[0] =
            CadLength::parse_expression("reach / 2", &[("reach".into(), 0.04)].into()).unwrap();
        let changed = document.apply(&Edit::UpsertSketch(sketch.clone())).unwrap();
        assert!(changed.source().contains("end_x=\"reach / 2\""));
        let Definition::Assembly(after) = changed.definition() else {
            panic!("expected a Component");
        };
        assert_eq!(after.sketches[0], sketch);
        assert_eq!(after.sketches[1], before.sketches[1]);
        assert_eq!(after.solids, before.solids);
        assert!(!after.solids[0].manual_mass_review);
        assert_eq!(
            changed.apply(&Edit::UpsertSketch(sketch)).unwrap().source(),
            changed.source()
        );

        let error = changed
            .apply(&Edit::SetComponentCadParameter {
                name: "reach".into(),
                expression: "0".into(),
            })
            .unwrap_err();
        assert!(error.message.contains("at least 1 µm"), "{error}");

        for (invalid, expected) in [
            (source.replace("end_x=\"reach\"", "end_x=\"0.0001 mm\""), "at least 1 µm"),
            (source.replace("end_x=\"reach\"", "end_x=\"1001 m\""), "outside the supported range"),
            (source.replace("end_x=\"reach\"", ""), "Required dimension is missing"),
            (source.replace("<profile id=\"plate\">", "<profile id=\"guide\">"), "IDs must be unique"),
            (r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae"><construction_line id="guide" x="0" y="0" end_x="1 mm" end_y="0"/></component>"#.to_owned(), "illegal in this owner"),
        ] {
            let invalid = SourceDocument::parse(&invalid).unwrap();
            assert!(invalid.issues().iter().any(|issue| issue.diagnostic.message.contains(expected)), "{:?}", invalid.issues());
        }
    }

    #[test]
    fn open_sketch_path_round_trips_shared_vertices_and_leaves_sweep_geometry_unchanged() {
        let text = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
            <cad_parameter name="reach" value="40 mm"/>
            <sketch id="outline" plane="xy">
                <profile id="plate"><rectangle width="40 mm" height="20 mm"/></profile>
                <open_path id="path" x="0" y="0">
                    <path_segment end_x="reach" end_y="0"/>
                    <path_segment through_x="50 mm" through_y="10 mm" end_x="40 mm" end_y="20 mm"/>
                </open_path>
            </sketch>
            <solid id="blank" geometry="cad"><cad>
                <extrude id="base" sketch="outline" profile="plate" depth="3 mm"/>
            </cad></solid>
        </component>"#;
        let before = SourceDocument::parse(text).unwrap();
        assert!(before.is_valid(), "{:?}", before.issues());
        let Definition::Assembly(component) = before.definition() else {
            panic!("expected Component");
        };
        let mut sketch = component.sketches[0].clone();
        assert!(before.object_element("path").is_none());
        assert_eq!(
            sketch.open_paths[0].segments[0].end[0].expression(),
            "reach"
        );
        sketch.open_paths[0].segments[1].end[1] =
            crate::source::CadLength::literal_metres(0.025).unwrap();
        let changed = before.apply(&Edit::UpsertSketch(sketch.clone())).unwrap();
        let Definition::Assembly(after) = changed.definition() else {
            panic!("expected Component");
        };
        assert_eq!(after.sketches[0], sketch);
        assert_eq!(after.solids, component.solids);
        assert!(changed.source().contains("end_x=\"reach\""));

        for (invalid, expected) in [
            (
                text.replace("through_y=\"10 mm\"", ""),
                "Required dimension is missing",
            ),
            (
                text.replace("through_x=\"50 mm\"", "through_x=\"40 mm\""),
                "non-collinear",
            ),
            (
                text.replace("id=\"path\"", "id=\"plate\""),
                "IDs must be unique",
            ),
        ] {
            let invalid = SourceDocument::parse(&invalid).unwrap();
            assert!(
                invalid
                    .issues()
                    .iter()
                    .any(|issue| issue.diagnostic.message.contains(expected))
            );
        }
    }

    #[test]
    fn construction_lines_have_their_own_sketch_limit() {
        use crate::source::ComponentSketch;

        let source = |count| {
            let lines = (0..count)
                .map(|index| format!("<construction_line id=\"guide{index}\" x=\"0\" y=\"0\" end_x=\"1 mm\" end_y=\"0\"/>"))
                .collect::<String>();
            format!(
                r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae"><sketch id="outline" plane="xy">{lines}<profile id="plate"><rectangle width="40 mm" height="20 mm"/></profile></sketch></component>"#
            )
        };
        let max = ComponentSketch::MAX_CONSTRUCTION_LINES;
        let valid = SourceDocument::parse(&source(max)).unwrap();
        assert!(valid.is_valid(), "{:?}", valid.issues());
        let overflow = SourceDocument::parse(&source(max + 1)).unwrap();
        let reported = format!("up to {max} construction lines");
        assert!(
            overflow
                .issues()
                .iter()
                .any(|issue| issue.object.as_deref() == Some("outline")
                    && issue.diagnostic.message.contains(&reported))
        );
    }

    #[test]
    fn cad_feature_ids_are_local_and_solid_edits_preserve_feature_order() {
        let source = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="CAD">
            <solid id="plate" geometry="cad"><cad>
                <parameter name="rounding" value="1 mm"/>
                <box id="base" size="0.06 0.03 0.012"/>
                <hole id="bore" center="0 0" diameter="0.004" depth="through"/>
                <chamfer id="rim" feature="base" distance="0.0005">
                    <edge planes="+Z -Y" at="0.01"/>
                </chamfer>
                <fillet id="round" feature="base" radius="rounding / 2">
                    <edge planes="+Z +Y"/>
                    <edge planes="-Z -Y"/>
                </fillet>
                <hole id="bolt" center="0.02 0.005" diameter="0.005" depth="through"/>
                <hole id="recess" center="-0.01 0" diameter="3 * rounding" side="-Z" depth="3 mm"/>
                <mirror id="flipped" feature="bore" plane="yz" offset="2 * rounding"/>
                <linear_pattern id="row" feature="bore" axis="x" count="3" spacing="-8 mm"/>
                <circular_pattern id="ring" feature="bore" axis="z" count="4" center="0.01 0 0" angle="tau rad"/>
                <shell id="hollow" feature="base" open="+Z -Z" thickness="2 * rounding"/>
            </cad></solid>
            <solid id="base" geometry="cad"><cad>
                <box id="base" size="0.06 0.03 0.012"/>
                <hole id="bore" center="0 0" diameter="0.004" depth="through"/>
            </cad></solid>
        </component>"#;
        let document = SourceDocument::parse(source).unwrap();
        assert!(document.issues().is_empty(), "{:?}", document.issues());
        let solid_index = document.object_element("base").unwrap();
        assert_eq!(document.syntax().elements()[solid_index].name(), "solid");
        let Definition::Assembly(model) = document.definition() else {
            panic!("Expected an authored assembly");
        };
        let mut part = model.solids[0].clone();
        let Geometry::Cad(cad) = &mut part.geometry else {
            panic!("Expected a CAD box base");
        };
        let CadBase::Box { size, .. } = &mut cad.base else {
            panic!("Expected a CAD box base");
        };
        size[2] = 0.024;
        let edited = document.apply(&Edit::ReplaceSolid(part.clone())).unwrap();
        let Definition::Assembly(model) = edited.definition() else {
            panic!("Expected an edited assembly");
        };
        assert_eq!(model.solids[0], part);
        let duplicate = source.replace("id=\"bolt\"", "id=\"bore\"");
        let rejected = SourceDocument::parse(&duplicate).unwrap();
        assert!(rejected.issues().iter().any(|issue| {
            issue.object.as_deref() == Some("plate")
                && issue
                    .diagnostic
                    .to_string()
                    .contains("CAD feature IDs must be unique")
        }));
        for (invalid, message) in [
            (
                source.replace("feature=\"base\"", "feature=\"bore\""),
                "must name the CAD base",
            ),
            (source.replace("+Z -Y", "+Z -Z"), "different local axes"),
            (
                source.replace(r#"<edge planes="+Z -Y" at="0.01"/>"#, ""),
                "Select 1 to 64 edges",
            ),
            (
                source.replace("-Z -Y", "+Y +Z"),
                "Select each edge only once",
            ),
            (
                source.replace(
                    r#"<edge planes="+Z -Y" at="0.01"/>"#,
                    &r#"<edge planes="+Z -Y"/>"#.repeat(65),
                ),
                "Select 1 to 64 edges",
            ),
            (
                source.replace("radius=\"rounding / 2\"", "radius=\"0 mm\""),
                "Dimension is outside the supported range",
            ),
            (
                source.replace("open=\"+Z -Z\"", "open=\"+Z +Z\""),
                "Select one or more distinct signed sides",
            ),
            (
                source.replace("feature=\"bore\" plane=", "feature=\"base\" plane="),
                "Choose an earlier hole or Boolean sketch feature",
            ),
            (
                source.replace("count=\"3\"", "count=\"65\""),
                "A pattern requires 2 to 64 occurrences",
            ),
            (
                source.replace("side=\"-Z\"", "side=\"Z\""),
                "Select a signed local side",
            ),
        ] {
            let invalid = SourceDocument::parse(&invalid).unwrap();
            assert!(
                invalid.issues().iter().any(|issue| {
                    issue.object.as_deref() == Some("plate")
                        && issue.diagnostic.to_string().contains(message)
                }),
                "Expected {message:?}: {:?}",
                invalid.issues(),
            );
        }
    }

    #[test]
    fn component_sketch_parameters_round_trip_and_validate_their_units() {
        use crate::model::identity::ObjectId;
        use crate::source::{CadProfile, CadSweepOperation};
        let source = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Sketch">
            <solid id="plate" geometry="cad"><cad>
              <parameter name="depth" value="width / 12"/>
              <extrude id="stock" sketch="outline" profile="main" depth="depth"/>
            </cad></solid>
            <sketch id="outline" plane="xy" offset="2 mm">
              <profile id="main"><rectangle width="usable" height="width / 2"/></profile>
            </sketch>
            <cad_parameter name="width" value="60 mm"/>
            <cad_parameter name="usable" value="width - 8 mm"/>
        </component>"#;
        let document = SourceDocument::parse(source).unwrap();
        assert!(document.issues().is_empty(), "{:?}", document.issues());
        let Definition::Assembly(assembly) = document.definition() else {
            panic!("expected Component")
        };
        let solid = &assembly.solids[0];
        let Geometry::Cad(cad) = &solid.geometry else {
            panic!("expected CAD model")
        };
        let sweep = cad.sweep(&ObjectId::new("stock").unwrap()).unwrap();
        let CadProfile::Rectangle { size, .. } = &sweep.evaluated_sketch().profile else {
            panic!("expected rectangle")
        };
        assert_eq!(size[0].expression(), "usable");
        assert!((size[0].metres() - 0.052).abs() < 1e-12);
        assert_eq!(size[1].metres(), 0.03);
        let CadSweepOperation::Extrude { depth, .. } = &sweep.operation else {
            panic!("expected extrusion")
        };
        assert_eq!(depth.metres(), 0.005);
        assert_eq!(assembly.cad_parameters.len(), 2);
        assert_eq!(cad.parameters.len(), 1);
        let written = document.apply(&Edit::ReplaceSolid(solid.clone())).unwrap();
        let Definition::Assembly(assembly) = written.definition() else {
            panic!("expected Component")
        };
        assert_eq!(&assembly.solids[0], solid);
        assert_eq!(written.source().matches("<sketch id=").count(), 1);

        for (invalid, message) in [
            (
                source.replace("width - 8 mm", "global_width"),
                "Unknown local parameter",
            ),
            (
                source.replace("width - 8 mm", "width * width"),
                "field's units",
            ),
            (
                source.replace("sketch=\"outline\"", "sketch=\"missing\""),
                "Choose a Sketch from this Component",
            ),
            (
                source.replace("width - 8 mm", "usable"),
                "Circular CAD parameter dependency: usable → usable",
            ),
            (
                source.replace("profile=\"main\"", "profile=\"missing\""),
                "has no profile 'missing'",
            ),
            (
                source.replace("parameter name=\"depth\"", "parameter name=\"width\""),
                "cannot shadow a Component CAD parameter",
            ),
            (
                source.replace("<parameter name=\"depth\" value=\"width / 12\"/>", "<sketch id=\"local\" plane=\"xy\"><rectangle width=\"60 mm\" height=\"30 mm\"/></sketch>"),
                "element is illegal in this owner",
            ),
        ] {
            let parsed = SourceDocument::parse(&invalid).unwrap();
            assert!(
                parsed
                    .issues()
                    .iter()
                    .any(|issue| issue.diagnostic.to_string().contains(message)),
                "{:?}",
                parsed.issues()
            );
        }
    }

    #[test]
    fn cad_parameter_dependencies_survive_record_order_and_reject_cycles() {
        use crate::model::identity::ObjectId;
        use crate::source::CadSweepOperation;

        let parameters = [
            r#"<cad_parameter name="plate_width" value="60 mm"/>"#,
            r#"<cad_parameter name="hole_x" value="plate_width / 2 - inset"/>"#,
            r#"<cad_parameter name="inset" value="8 mm"/>"#,
        ];
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            for reversed in [false, true] {
                let shared = order.map(|index| parameters[index]).join("\n");
                let mut local = [
                    r#"<parameter name="depth" value="stock + 3 mm"/>"#,
                    r#"<parameter name="stock" value="hole_x - 20 mm"/>"#,
                ];
                if reversed {
                    local.reverse();
                }
                let local = local.join("\n");
                let source = format!(
                    r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Plate">
                  {shared}
                  <sketch id="layout" plane="xy">
                    <profile id="profile"><rectangle width="plate_width" height="40 mm"/></profile>
                  </sketch>
                  <solid id="plate" geometry="cad"><cad>
                    {local}
                    <extrude id="base" sketch="layout" profile="profile" depth="depth"/>
                  </cad></solid>
                </component>"#
                );
                let document = SourceDocument::parse(&source).unwrap();
                assert!(document.is_valid(), "{:?}", document.issues());
                let changed = document
                    .apply(&Edit::SetComponentCadParameter {
                        name: "inset".into(),
                        expression: "7 mm".into(),
                    })
                    .unwrap();
                let Definition::Assembly(component) = changed.definition() else {
                    panic!("expected Component")
                };
                assert_eq!(
                    component.cad_parameters[0].name,
                    ["plate_width", "hole_x", "inset"][order[0]]
                );
                let Geometry::Cad(cad) = &component.solids[0].geometry else {
                    panic!("expected CAD Solid")
                };
                let CadSweepOperation::Extrude { depth, .. } =
                    &cad.sweep(cad.base.id()).unwrap().operation
                else {
                    panic!("expected extrusion")
                };
                assert!((depth.metres() - 0.006).abs() < 1e-12);
                let cycle = changed
                    .apply(&Edit::SetComponentCadParameter {
                        name: "inset".into(),
                        expression: "hole_x".into(),
                    })
                    .unwrap_err();
                assert!(
                    cycle.message.contains("Circular CAD parameter dependency"),
                    "{cycle}"
                );
                let cycle = changed
                    .apply(&Edit::SetCadParameter {
                        solid: ObjectId::new("plate").unwrap(),
                        name: "stock".into(),
                        expression: "depth".into(),
                    })
                    .unwrap_err();
                assert!(
                    cycle.message.contains("Circular CAD parameter dependency"),
                    "{cycle}"
                );
                assert!(changed.source().contains("name=\"inset\" value=\"7 mm\""));
            }
        }
    }

    #[test]
    fn shared_sketch_changes_update_linked_solids_and_keep_their_binding_frames() {
        use crate::model::identity::ObjectId;
        use crate::source::{CadAxis, CadLength, CadProfile, CadSketchPlane, CadSweepOperation};
        let source = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Shared Sketch">
            <cad_parameter name="width" value="40 mm"/>
            <sketch id="outline" plane="xz" offset="2 mm">
              <profile id="outer"><rectangle width="width" height="20 mm"/></profile>
              <profile id="aux"><circle diameter="6 mm"/></profile>
            </sketch>
            <solid id="plate" geometry="cad" mass="0.5" inertia="1 1 1 0 0 0"><cad>
              <extrude id="base" sketch="outline" profile="outer" depth="width / 4"/>
            </cad></solid>
            <solid id="rotor" geometry="cad" position="0 1 0" mass="0.5" inertia="1 1 1 0 0 0"><cad>
              <revolve id="base" sketch="outline" profile="outer" axis="z" axis_offset="45 mm"
                binding_position="0.25 0 0" binding_rotation="0 0 0 1"/>
            </cad></solid>
            <solid id="idle" geometry="cad" mass="0.5" inertia="1 1 1 0 0 0"><cad>
              <box id="base" size="0.06 0.03 0.012"/>
              <extrude id="later" sketch="outline" profile="aux" depth="6 mm" mode="cut" suppressed="true"/>
            </cad></solid>
        </component>"#;
        let document = SourceDocument::parse(source).unwrap();
        assert!(document.is_valid(), "{:?}", document.issues());
        let Definition::Assembly(before) = document.definition() else {
            panic!("expected Component");
        };
        let parameter = |expression: &str| Edit::SetComponentCadParameter {
            name: "width".into(),
            expression: expression.into(),
        };
        let candidate = document.apply(&parameter("60 mm")).unwrap();
        assert_eq!(candidate.source().matches("<sketch id=").count(), 1);
        let Definition::Assembly(after) = candidate.definition() else {
            panic!("expected Component");
        };
        for (index, solid) in after.solids[..2].iter().enumerate() {
            assert!(solid.manual_mass_review);
            assert_eq!(solid.pose, before.solids[index].pose);
            let Geometry::Cad(cad) = &solid.geometry else {
                panic!("expected CAD");
            };
            let sweep = cad.sweep(cad.base.id()).unwrap();
            let CadProfile::Rectangle { size, .. } = &sweep.evaluated_sketch().profile else {
                panic!("expected rectangle");
            };
            assert_eq!(size[0].metres(), 0.06);
            if let CadSweepOperation::Extrude { depth, .. } = &sweep.operation {
                assert_eq!(depth.metres(), 0.015);
            } else {
                let CadSketchPlane::Custom(frame) = sweep.evaluated_sketch().plane else {
                    panic!("expected bound frame");
                };
                assert_eq!(frame.position, [0.25, 0., 0.]);
                assert_eq!(sweep.evaluated_axis(), Some(CadAxis::Y));
                assert_eq!(sweep.binding.solid_from_component.position, [0.25, 0., 0.]);
            }
        }
        assert_eq!(before.solids[2], after.solids[2]);
        assert!(document.apply(&parameter("-2 mm")).is_err());
        assert!(
            document
                .apply(&Edit::Remove(ObjectId::new("outline").unwrap()))
                .unwrap_err()
                .message
                .contains("idle / later")
        );
        let mut sketch = after.sketches[0].clone();
        sketch.profiles.pop();
        assert!(
            candidate
                .apply(&Edit::UpsertSketch(sketch.clone()))
                .unwrap_err()
                .message
                .contains("profile 'aux'")
        );
        sketch.profiles.push(after.sketches[0].profiles[1].clone());
        sketch.offset = CadLength::literal_metres(0.01).unwrap();
        let candidate = document.apply(&Edit::UpsertSketch(sketch)).unwrap();
        let Definition::Assembly(after) = candidate.definition() else {
            panic!("expected Component");
        };
        assert!(after.solids[0].manual_mass_review && after.solids[1].manual_mass_review);
        assert!(!after.solids[2].manual_mass_review);
        let mut moved = after.solids[1].clone();
        moved.pose.position = [0.7, 0.3, 0.2];
        let moved_geometry = moved.geometry.clone();
        let candidate = candidate.apply(&Edit::ReplaceSolid(moved)).unwrap();
        let Definition::Assembly(after) = candidate.definition() else {
            panic!("expected Component");
        };
        assert_eq!(after.solids[1].geometry, moved_geometry);
    }

    #[test]
    fn a_linked_contour_revolves_without_replacing_its_curves_or_expressions() {
        let source = r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
            <cad_parameter name="rise" value="3 mm"/>
            <sketch id="outline" plane="xy"><profile id="rim"><contour>
                <line x="4 mm" y="0" axis="horizontal"/>
                <line x="12 mm"/>
                <arc x="8 mm" y="5 mm" through_x="5 mm" through_y="rise"/>
            </contour></profile></sketch>
            <solid id="body" geometry="cad"><cad>
                <revolve id="base" sketch="outline" profile="rim" axis="y"/>
            </cad></solid>
        </component>"#;
        let document = SourceDocument::parse(source).unwrap();
        assert!(document.is_valid(), "{:?}", document.issues());
        let Definition::Assembly(assembly) = document.definition() else {
            panic!("expected Component");
        };
        let profile = &assembly.sketches[0].profiles[0];
        let Geometry::Cad(cad) = &assembly.solids[0].geometry else {
            panic!("expected CAD");
        };
        let sweep = cad.sweep(cad.base.id()).unwrap();
        assert_eq!(sweep.evaluated_sketch().profile, profile.exterior);
        let crate::source::CadProfile::Contour(contour) = &sweep.evaluated_sketch().profile else {
            panic!("expected the original contour");
        };
        assert_eq!(
            contour.evaluated_segments().collect::<Vec<_>>(),
            [
                ([0.004, 0.], None),
                ([0.012, 0.], None),
                ([0.008, 0.005], Some([0.005, 0.003])),
            ]
        );
        assert_eq!(
            contour.segments()[2].through.as_ref().unwrap()[1].expression(),
            "rise"
        );
        assert_eq!(document.source(), source);
    }

    #[test]
    fn source_round_trips_whitespace_and_comments() {
        let source = "<system schema=\"1\" uid=\"uid://aeaqcaibaeaqcaibaeaqcaibae\" name=\"Draft\">\n  <!-- preserve me -->\n</system>\n";
        let document = SourceDocument::parse(source).expect("well-formed System XML");
        assert_eq!(document.write(), source);
    }
}
