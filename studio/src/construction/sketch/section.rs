//! Convert an exact Sketch section into editable profiles, paths and points.
use super::{
    open_path,
    plane_picker::{FaceProfile, outline_profile},
    profile_fields, viewport_plane,
};
use crate::{
    app::Editor,
    assets::{
        PlanarCurve,
        step::{SectionTarget, SketchSection},
    },
    source::{CadLength, Pose, SketchPathSegment, SketchSectionLink},
    ui::theme,
};
use bevy::math::{DQuat, DVec3};
use bevy_egui::egui;
use std::collections::VecDeque;

pub(super) fn link_color(link: &SketchSectionLink) -> egui::Color32 {
    if link.problem.is_some() {
        theme::WARNING.color()
    } else {
        theme::SKETCH_LINK.color()
    }
}

#[derive(Default)]
pub(super) struct Preview {
    pub(super) profiles: Vec<FaceProfile>,
    pub(super) paths: Vec<SectionPath>,
    pub(super) points: Vec<[f64; 2]>,
}

pub(super) struct SectionPath {
    pub(super) start: [CadLength; 2],
    pub(super) segments: Vec<SketchPathSegment>,
}

impl Preview {
    pub(super) fn fits(&self, [profiles, paths, points]: [usize; 3]) -> bool {
        self.profiles.len() <= profiles && self.paths.len() <= paths && self.points.len() <= points
    }

    pub(super) fn from_section(
        result: SketchSection,
        target: SectionTarget,
        plane: Pose,
    ) -> Result<Self, String> {
        let mut profiles = result
            .profiles
            .iter()
            .map(|outline| outline_profile(outline, plane, 0.).map_err(str::to_owned))
            .collect::<Result<Vec<_>, _>>()?;
        let mut paths = Vec::new();
        let mut curves = result.curves;
        while let Some(edge) = curves.pop() {
            let mut chain = VecDeque::from([edge]);
            while !near(chain.front().unwrap().start(), chain.back().unwrap().end()) {
                if let Some(edge) = continue_at(&mut curves, chain.back().unwrap().end())? {
                    chain.push_back(edge);
                } else if let Some(edge) = continue_at(&mut curves, chain.front().unwrap().start())?
                {
                    chain.push_front(edge.reversed());
                } else {
                    break;
                }
            }
            if near(chain.front().unwrap().start(), chain.back().unwrap().end()) {
                profiles.push(outline_profile(&[chain.into()], plane, 0.)?);
            } else {
                paths.push(SectionPath::from_chain(chain, plane)?);
            }
        }
        let points = result
            .points
            .into_iter()
            .map(|point| local(point, plane).map(|p| p.each_ref().map(CadLength::metres)))
            .collect::<Result<Vec<_>, _>>()?;
        if profiles.is_empty() && paths.is_empty() && points.is_empty() {
            return Err(match target {
                SectionTarget::Solid => "The plane does not cut a closed profile in this Solid.",
                SectionTarget::Face => "This face does not intersect the Sketch plane.",
                SectionTarget::Edge => "This edge does not intersect the Sketch plane.",
            }
            .into());
        }
        Ok(Self {
            profiles,
            paths,
            points,
        })
    }

    pub(super) fn paint(
        &self,
        painter: &egui::Painter,
        editor: &Editor,
        plane: Pose,
        stroke: egui::Stroke,
    ) {
        for boundary in self
            .profiles
            .iter()
            .flat_map(|profile| std::iter::once(&profile.exterior).chain(&profile.cutouts))
        {
            super::paint_projected_outline(
                painter,
                editor,
                plane,
                &super::outline(boundary),
                stroke,
            );
        }
        for path in &self.paths {
            let mut start = path.start.each_ref().map(CadLength::metres);
            for segment in &path.segments {
                let end = segment.end.each_ref().map(CadLength::metres);
                let through = segment
                    .through
                    .as_ref()
                    .map(|p| p.each_ref().map(CadLength::metres));
                let points = open_path::outline(start, through, end);
                super::paint_projected_outline(painter, editor, plane, &points, stroke);
                start = end;
            }
        }
        for point in &self.points {
            if let Some(center) = viewport_plane::project(editor, plane, *point) {
                super::paint_reference_point(painter, center, stroke);
            }
        }
    }
}

impl SectionPath {
    fn from_chain(chain: VecDeque<PlanarCurve>, plane: Pose) -> Result<Self, String> {
        let start = local(chain.front().unwrap().start(), plane)?;
        let mut from = start.each_ref().map(CadLength::metres);
        let mut segments = Vec::with_capacity(chain.len());
        for curve in chain {
            let end = local(curve.end(), plane)?;
            let through = match curve {
                PlanarCurve::Arc([_, point, _]) => Some(local(point, plane)?),
                PlanarCurve::Line(_) => None,
            };
            let to = end.each_ref().map(CadLength::metres);
            if !SketchPathSegment::valid_points(
                from,
                through
                    .as_ref()
                    .map(|point| point.each_ref().map(CadLength::metres)),
                to,
            ) {
                return Err("The intersection contains an invalid Sketch segment.".into());
            }
            segments.push(SketchPathSegment { end, through });
            from = to;
        }
        Ok(Self { start, segments })
    }
}

impl PlanarCurve {
    fn start(self) -> [f64; 3] {
        match self {
            Self::Line([start, _]) | Self::Arc([start, _, _]) => start,
        }
    }

    fn end(self) -> [f64; 3] {
        match self {
            Self::Line([_, end]) | Self::Arc([_, _, end]) => end,
        }
    }

    fn reversed(self) -> Self {
        match self {
            Self::Line([start, end]) => Self::Line([end, start]),
            Self::Arc([start, through, end]) => Self::Arc([end, through, start]),
        }
    }
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    DVec3::from_array(a).distance_squared(DVec3::from_array(b)) <= 1e-16
}

fn continue_at(curves: &mut Vec<PlanarCurve>, at: [f64; 3]) -> Result<Option<PlanarCurve>, String> {
    let mut matching = curves.iter().enumerate().filter_map(|(index, curve)| {
        if near(at, curve.start()) {
            Some((index, false))
        } else if near(at, curve.end()) {
            Some((index, true))
        } else {
            None
        }
    });
    let Some((index, reverse)) = matching.next() else {
        return Ok(None);
    };
    if matching.next().is_some() {
        return Err("The intersection has a branching Sketch path.".into());
    }
    let edge = curves.swap_remove(index);
    Ok(Some(if reverse { edge.reversed() } else { edge }))
}

fn local(point: [f64; 3], plane: Pose) -> Result<[CadLength; 2], String> {
    let inverse = DQuat::from_array(plane.rotation).conjugate();
    let point = inverse * (DVec3::from_array(point) - DVec3::from_array(plane.position));
    if point.z.abs() <= 1e-8
        && profile_fields::fits([point.x, point.y])
        && let (Some(x), Some(y)) = (
            CadLength::literal_metres(point.x),
            CadLength::literal_metres(point.y),
        )
    {
        Ok([x, y])
    } else {
        Err("The intersection falls outside the Sketch plane or range.".into())
    }
}
