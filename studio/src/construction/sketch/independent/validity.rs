//! Draft validation shared by the Sketch status, Finish Sketch and point dragging.

use super::{Boundary, Draft};
use crate::source::{CadContour, CadContourSegment, CadProfile, SketchProfile};
use phoxal_geometry::sketch::{OutlineError, validate_curves};
use std::sync::Mutex;

impl Draft {
    pub(in crate::construction::sketch) fn constraint_problem(&self) -> Option<&str> {
        self.line_relationship_problem().or_else(|| {
            self.diameter_conflict().then_some(
                "Linked holes must fit inside the profile without overlap. Resize the profile or adjust the holes.",
            )
        })
    }

    pub(in crate::construction::sketch) fn geometry_problem(&self) -> Option<String> {
        if !self.offset_distance_fields.all_valid() {
            return Some("Enter a valid offset distance.".into());
        }
        if let Some(error) = &self.derived_geometry_problem {
            return Some(error.clone());
        }
        if !self.offset_fields.all_valid() || !(-1e3..=1e3).contains(&self.offset) {
            return Some("Correct the offset in Sketch settings.".into());
        }
        for profile in &self.profiles {
            let result = if profile.valid() {
                profile
                    .authored()
                    .and_then(|region| profile.boundary_check.check(region))
            } else {
                Err("Correct the dimensions or coordinates in the Palette.".into())
            };
            if let Err(problem) = result {
                return Some(format!("{}. {problem}", profile.label()));
            }
        }
        if let Some(point) = self
            .reference_points
            .iter()
            .find(|point| !point.coordinates.valid())
        {
            return Some(format!("{}. Correct the point coordinates.", point.label()));
        }
        self.open_paths
            .iter()
            .find(|path| !path.valid())
            .map(|path| format!("{}. Correct the segment coordinates.", path.label()))
            .or_else(|| {
                self.construction_lines
                    .iter()
                    .find(|line| !line.valid())
                    .map(|line| format!("{}. Enter two distinct endpoints.", line.label()))
            })
    }
}

#[derive(Default)]
pub(super) struct BoundaryCheck(Mutex<Option<CheckedRegion>>);

struct CheckedRegion {
    region: SketchProfile,
    result: Result<(), String>,
}

impl BoundaryCheck {
    fn check(&self, region: SketchProfile) -> Result<(), String> {
        let mut cached = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(check) = cached.as_ref()
            && check.region == region
        {
            return check.result.clone();
        }
        let result = validate_region(&region);
        *cached = Some(CheckedRegion {
            region,
            result: result.clone(),
        });
        result
    }
}

pub(super) fn validate_region(profile: &SketchProfile) -> Result<(), String> {
    let outer = checked_boundary(&profile.exterior)?;
    let mut cutouts = Vec::new();
    for cutout in &profile.cutouts {
        let inner = checked_boundary(cutout)?;
        if !outer.contains(&inner) {
            return Err("Keep cutouts inside their profile and clear of its boundary.".into());
        }
        if cutouts.iter().any(|other| !inner.disjoint(other)) {
            return Err("Keep cutouts clear of each other.".into());
        }
        cutouts.push(inner);
    }
    Ok(())
}

fn checked_boundary(profile: &CadProfile) -> Result<Boundary, String> {
    match profile {
        CadProfile::Contour(contour) => validate_curves(contour).map_err(outline_problem)?,
        CadProfile::Polygon(points) => {
            let contour = CadContour::new(
                points
                    .iter()
                    .map(|point| CadContourSegment::unconstrained(point.clone(), None))
                    .collect(),
            )
            .map_err(|error| error.to_string())?;
            validate_curves(&contour).map_err(outline_problem)?;
        }
        _ => {}
    }
    Boundary::new(profile).ok_or_else(|| "The profile boundary is invalid.".into())
}

fn outline_problem(error: OutlineError) -> &'static str {
    match error {
        OutlineError::InvalidSegment => "A profile edge collapses or an arc becomes straight.",
        OutlineError::Intersections => "The profile crosses or overlaps itself.",
        other => other.message(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::CadLength;
    use phoxal::model::identity::ObjectId;

    #[test]
    fn region_validation_rechecks_cutouts_when_geometry_changes() {
        let length = |mm: f64| CadLength::literal_metres(mm * 0.001).unwrap();
        let circle = |x| CadProfile::Circle {
            center: [length(x), length(0.)],
            diameter: length(10.),
        };
        let mut region = SketchProfile {
            id: ObjectId::new("plate").unwrap(),
            exterior: CadProfile::Rectangle {
                center: [length(0.), length(0.)],
                size: [length(60.), length(32.)],
            },
            cutouts: vec![circle(-12.), circle(12.)],
            section: None,
            source_paths: Vec::new(),
        };
        let check = BoundaryCheck::default();
        assert_eq!(check.check(region.clone()), Ok(()));
        region.cutouts[1] = circle(-8.);
        assert_eq!(
            check.check(region.clone()).unwrap_err(),
            "Keep cutouts clear of each other."
        );
        region.cutouts[1] = circle(27.);
        assert_eq!(
            check.check(region.clone()).unwrap_err(),
            "Keep cutouts inside their profile and clear of its boundary."
        );
        region.cutouts[1] = circle(12.);
        assert_eq!(check.check(region), Ok(()));
    }
}
