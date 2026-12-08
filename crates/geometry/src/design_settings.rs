//! Resolve authored operating settings against the initial mechanical configuration.

use crate::assembly::{Body, Graph};
use phoxal::model::identity::InstanceId;
use phoxal_tooling::source::{CollisionCylinder, DesignSetting, Endpoint, Geometry};

/// Resolve a design-linked length in metres for the given System occurrence.
pub fn resolve(
    graph: &Graph,
    scope: &[InstanceId],
    setting: &DesignSetting,
) -> Result<f64, String> {
    match setting {
        DesignSetting::CadParameter { solid, name } => {
            let body = included_solid(graph, scope, solid)?;
            let Geometry::Cad(cad) = &body.solid.geometry else {
                return Err(format!("Solid {} has no CAD geometry.", body.address));
            };
            let parameter = cad
                .parameters
                .iter()
                .find(|parameter| parameter.name == *name)
                .or_else(|| {
                    graph
                        .assembly(&body.address.scope)?
                        .cad_parameters
                        .iter()
                        .find(|parameter| parameter.name == *name)
                })
                .ok_or_else(|| format!("Solid {} has no CAD parameter {name}.", body.address))?;
            let metres = parameter.value.metres();
            if !metres.is_finite() {
                return Err(format!(
                    "CAD parameter {name} on Solid {} must be finite.",
                    body.address
                ));
            }
            Ok(metres)
        }
        DesignSetting::CylinderRadius { solid, region } => {
            let body = included_solid(graph, scope, solid)?;
            let radius = if let Some(name) = region {
                collision_cylinder(body, name)?.radius
            } else {
                body.solid
                    .geometry
                    .solid_cylinder()
                    .map(|(radius, _)| radius)
                    .ok_or_else(|| {
                        format!(
                            "Choose a solid cylinder or a named collision cylinder on {}.",
                            body.address
                        )
                    })?
            };
            if !radius.is_finite() || radius <= 0. {
                return Err(format!(
                    "Cylinder radius on Solid {} must be positive and finite.",
                    body.address
                ));
            }
            Ok(radius)
        }
        DesignSetting::OriginDistance { a, b } => {
            let a = included_solid(graph, scope, a)?;
            let b = included_solid(graph, scope, b)?;
            distance(a.pose.position, b.pose.position)
        }
        DesignSetting::CylinderCenterDistance {
            a,
            a_region,
            b,
            b_region,
        } => {
            let a = included_solid(graph, scope, a)?;
            let b = included_solid(graph, scope, b)?;
            distance(cylinder_center(a, a_region)?, cylinder_center(b, b_region)?)
        }
    }
}

fn distance([ax, ay, az]: [f64; 3], [bx, by, bz]: [f64; 3]) -> Result<f64, String> {
    let metres = (ax - bx).hypot(ay - by).hypot(az - bz);
    if !metres.is_finite() {
        return Err("The distance between the selected points must be finite.".into());
    }
    Ok(metres)
}

fn collision_cylinder(body: &Body, name: &str) -> Result<CollisionCylinder, String> {
    body.solid
        .collision_cylinders()
        .find_map(|(region, cylinder)| (region == name).then_some(cylinder))
        .ok_or_else(|| {
            format!(
                "Solid {} has no collision cylinder named {name:?}.",
                body.address
            )
        })
}

fn cylinder_center(body: &Body, name: &str) -> Result<[f64; 3], String> {
    let cylinder = collision_cylinder(body, name)?;
    let z = cylinder.min_z.midpoint(cylinder.max_z);
    Ok(crate::mechanics::point(body.pose, [0., 0., z]))
}

fn included_solid<'a>(
    graph: &'a Graph,
    scope: &[InstanceId],
    endpoint: &Endpoint,
) -> Result<&'a Body, String> {
    if endpoint.child().is_none() {
        return Err("Design settings require an included Solid.".into());
    }
    let interface = graph.endpoint(scope, endpoint)?;
    Ok(&graph.bodies[&interface.body])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn named_cylinders_use_solid_local_dimensions_and_resolved_placement() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        fs::copy(
            crate::test_data::path(
                "library/components/motion-and-mechanics/ddsm115/assets/wheel.glb",
            ),
            root.join("wheel.glb"),
        )
        .unwrap();
        fs::write(
            root.join("component.xml"),
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Wheel">
<solid id="wheel" geometry="glb" asset="wheel.glb" scale="0.001" collider="cylinders" mass="0.52" inertia="0.00052 0.00052 0.00087 0 0 0">
  <collision_cylinder region="Shoulder" radius="0.046" min_z="0" max_z="0.022"/>
  <collision_cylinder region="Tread &amp; rim" radius="0.05035" min_z="0.022" max_z="0.051"/>
</solid>
</component>"#,
        )
        .unwrap();
        let system = root.join("system.xml");
        fs::write(
            &system,
            r#"<system schema="1" uid="uid://ambqgaydambqgaydambqgaydam" name="Drive">
<include id="left" ownership="owned" path="component.xml" position="0 0.15 0" rotation="-0.707106781187 0 0 0.707106781187"/>
<include id="right" ownership="owned" path="component.xml" position="0 -0.15 0" rotation="0.707106781187 0 0 0.707106781187"/>
<primary child="left"/>
</system>"#,
        )
        .unwrap();
        let resolved = phoxal_tooling::resolution::resolve(system).unwrap();
        assert!(
            resolved.diagnostics.is_empty(),
            "{:?}",
            resolved.diagnostics
        );
        let graph = Graph::build_for_exchange(&resolved);
        graph.require_valid().unwrap();
        let a = Endpoint::parse("left.solid:wheel").unwrap();
        let b = Endpoint::parse("right.solid:wheel").unwrap();
        let measurement = |setting| resolve(&graph, &[], &setting);
        let region = "Tread & rim".to_owned();
        assert_eq!(
            measurement(DesignSetting::CylinderRadius {
                solid: a.clone(),
                region: Some(region.clone()),
            }),
            Ok(0.05035),
        );
        assert!(
            (measurement(DesignSetting::CylinderCenterDistance {
                a: a.clone(),
                a_region: region,
                b,
                b_region: "Shoulder".into(),
            })
            .unwrap()
                - 0.3475)
                .abs()
                < 1e-12
        );
        assert!(
            measurement(DesignSetting::CylinderRadius {
                solid: a,
                region: Some("Removed tread".into()),
            })
            .unwrap_err()
            .contains("left/wheel has no collision cylinder named \"Removed tread\"")
        );
    }
}
