//! Commit a point move only after its complete Sketch geometry can be resolved.

use super::super::set_dragged_center;
use super::{
    Draft, Outline, Pick, Picked, Point, Profile, ProfileDraft, Selection, egui, theme, validity,
    widgets,
};
use crate::source::{
    CadContour, CadLength, CadPlane, CadProfile, CadSketchPlane, ComponentSketch,
    SketchConstructionLine, SketchPath, SketchPathSegment,
};
use std::collections::BTreeSet;

type Position = [f64; 2];
const DRIVEN: &str = "This endpoint follows a line relationship. Move its reference instead.";
const LOCKED: &str =
    "Both coordinates follow expressions. Edit the expressions to move this point.";
const LOCKED_X: &str = "X follows an expression. Edit the expression to move X.";
const LOCKED_Y: &str = "Y follows an expression. Edit the expression to move Y.";

impl Draft {
    pub(super) fn show_path_vertex(&mut self, ui: &mut egui::Ui, index: usize, vertex: usize) {
        let path = &self.open_paths[index];
        let owner = path.id().clone();
        let joined = self.path_drives_profile(&owner);
        let before = path.vertices().nth(vertex).expect("Selected path vertex");
        ui.push_id(owner, |ui| {
            self.open_paths[index].show_point(ui, vertex, false)
        });
        if joined {
            let requested = self.open_paths[index].replace_vertex(vertex, before);
            if requested != before {
                let pick = Pick::new(
                    Selection::OpenPath(index),
                    Picked::Point(Point::Vertex(vertex)),
                );
                self.drag_notice = match self.move_point(pick, requested) {
                    Ok(notice) => notice.map(str::to_owned),
                    Err(error) => {
                        self.open_paths[index].set_dragged_point(vertex, false, before);
                        Some(error)
                    }
                };
            }
            if let Some(notice) = &self.drag_notice {
                ui.weak(notice);
            }
        }
    }

    pub(super) fn can_drag_point(&self, pick: Pick) -> bool {
        if self.offset_driven(pick) || self.tangent_controls_point(pick) {
            return false;
        }
        match (pick.item, pick.part) {
            (Selection::Point(index), Some(Picked::Whole)) => {
                self.reference_points[index].midpoint.is_none()
            }
            (Selection::Profile(index), Some(Picked::Point(Point::Vertex(_)))) => {
                matches!(
                    self.profiles[index].shape,
                    Profile::Contour(_) | Profile::Polygon(_)
                )
            }
            (Selection::Profile(index), Some(Picked::Point(Point::Arc(_)))) => {
                matches!(self.profiles[index].shape, Profile::Contour(_))
            }
            (Selection::Profile(index), Some(Picked::Point(Point::Center))) => {
                matches!(
                    self.profiles[index].shape,
                    Profile::Rectangle(_) | Profile::Circle(_)
                )
            }
            (Selection::Profile(_), Some(Picked::Cutout(_) | Picked::CutoutPoint { .. })) => true,
            (Selection::OpenPath(_) | Selection::ConstructionLine(_), Some(Picked::Point(_))) => {
                true
            }
            _ => false,
        }
    }

    pub(super) fn move_point(
        &mut self,
        pick: Pick,
        target: Position,
    ) -> Result<Option<&'static str>, String> {
        if matches!(pick.item, Selection::Profile(index) if self.profiles[index].section.is_some())
        {
            return Err("Detach the linked outline before moving its geometry.".into());
        }
        if let Selection::Point(index) = pick.item {
            if self.reference_points[index].midpoint.is_some() {
                return Err("Detach the midpoint before moving this point.".into());
            }
            if self.point_has_symmetry(&self.reference_points[index].id) {
                return self.move_symmetric_point(index, target);
            }
            return self.reference_points[index].move_to(target);
        }
        let (point, cutout) = match pick.part {
            Some(Picked::Point(point)) => (point, None),
            Some(Picked::Cutout(index)) => (Point::Center, Some(index)),
            Some(Picked::CutoutPoint { index, point }) => (point, Some(index)),
            _ => return Ok(None),
        };
        let before = self.authored(CadSketchPlane::Principal(CadPlane::Xy))?;
        if cutout.is_none() && driven_endpoint(&before, pick.item, point) {
            return Err(DRIVEN.into());
        }
        let mut candidate = before.clone();
        let locked = match (pick.item, point) {
            (Selection::Profile(index), point) => {
                move_shape(boundary_mut(&mut candidate, index, cutout), point, target)?
            }
            (Selection::OpenPath(index), point) => {
                move_coordinates(path_point(&mut candidate.open_paths[index], point), target)?
            }
            (Selection::ConstructionLine(index), Point::Vertex(end)) => {
                let line = &mut candidate.construction_lines[index];
                let coordinates = if end == 0 {
                    &mut line.start
                } else {
                    &mut line.end
                };
                move_coordinates(coordinates, target)?
            }
            _ => return Ok(None),
        };
        let notice = match locked {
            [true, true] => return Err(LOCKED.into()),
            [true, false] => Some(LOCKED_X),
            [false, true] => Some(LOCKED_Y),
            [false, false] => None,
        };
        if candidate == before {
            return Ok(notice);
        }
        let neighbors =
            if let (Selection::OpenPath(index), Point::Vertex(vertex)) = (pick.item, point) {
                move_outline_joint(&before, &mut candidate, index, vertex)?
            } else {
                Vec::new()
            };
        let related = candidate.evaluate_line_constraints()?;
        let freedoms = candidate.evaluate_derived_geometry()?;
        validate_moved_geometry(&before, &candidate)?;

        let metres = |coordinates: &[CadLength; 2]| coordinates.each_ref().map(CadLength::metres);
        match (pick.item, point) {
            (Selection::Profile(index), point) => {
                adopt_shape_move(
                    &mut self.profiles[index],
                    cutout,
                    point,
                    boundary_mut(&mut candidate, index, cutout),
                );
            }
            (Selection::OpenPath(index), point) => {
                let position = metres(path_point(&mut candidate.open_paths[index], point));
                let (handle, through) = match point {
                    Point::Vertex(handle) => (handle, false),
                    Point::Arc(handle) => (handle, true),
                    Point::Center => unreachable!("paths have vertices and arc points"),
                };
                self.open_paths[index].set_dragged_point(handle, through, position);
            }
            (Selection::ConstructionLine(index), Point::Vertex(end)) => {
                self.construction_lines[index]
                    .set_dragged_point(end, candidate.construction_lines[index].endpoints()[end]);
            }
            _ => unreachable!("the edited point belongs to the validated Sketch"),
        }
        for (index, vertex) in neighbors {
            let position = metres(path_point(
                &mut candidate.open_paths[index],
                Point::Vertex(vertex),
            ));
            self.open_paths[index].set_dragged_point(vertex, false, position);
        }
        self.apply_line_updates(related);
        self.adopt_derived_geometry(&candidate, freedoms);
        Ok(notice)
    }

    fn hovered_drag_notice(&self, pick: Pick) -> Option<&'static str> {
        if !self.can_drag_point(pick) {
            return None;
        }
        let (point, cutout) = match pick.part? {
            Picked::Point(point) => (point, None),
            Picked::Cutout(index) => (Point::Center, Some(index)),
            Picked::CutoutPoint { index, point } => (point, Some(index)),
            _ => return None,
        };
        let sketch = self
            .authored(CadSketchPlane::Principal(CadPlane::Xy))
            .ok()?;
        if cutout.is_none() && driven_endpoint(&sketch, pick.item, point) {
            return Some(DRIVEN);
        }
        let coordinates = match pick.item {
            Selection::Profile(index) => {
                let profile = sketch.profiles.get(index)?;
                let shape = match cutout {
                    Some(index) => profile.cutouts.get(index)?,
                    None => &profile.exterior,
                };
                profile_coordinates(shape, point)?
            }
            Selection::OpenPath(index) => {
                let path = sketch.open_paths.get(index)?;
                match point {
                    Point::Vertex(0) => &path.start,
                    Point::Vertex(index) => &path.segments.get(index - 1)?.end,
                    Point::Arc(index) => path.segments.get(index)?.through.as_ref()?,
                    Point::Center => return None,
                }
                .each_ref()
            }
            Selection::ConstructionLine(index) => {
                let line = sketch.construction_lines.get(index)?;
                match point {
                    Point::Vertex(0) => &line.start,
                    Point::Vertex(1) => &line.end,
                    _ => return None,
                }
                .each_ref()
            }
            Selection::Point(_) => return None,
        };
        match coordinates.map(|coordinate| !coordinate.is_literal()) {
            [true, true] => Some(LOCKED),
            [true, false] => Some(LOCKED_X),
            [false, true] => Some(LOCKED_Y),
            [false, false] => None,
        }
    }

    pub(super) fn show_drag_notice(&self, ui: &mut egui::Ui, view: &Outline, hover: Option<Pick>) {
        let Some(notice) = self
            .drag_notice
            .as_deref()
            .or_else(|| hover.and_then(|pick| self.hovered_drag_notice(pick)))
        else {
            return;
        };
        let canvas = view.response.rect;
        let width = (canvas.width() - 320.).clamp(220., 460.);
        let bounds = egui::Rect::from_center_size(
            egui::pos2(canvas.center().x, canvas.bottom() - 28.),
            egui::vec2(width, 38.),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(bounds), |ui| {
            widgets::surface::Surface::Floating
                .frame()
                .inner_margin(7.)
                .stroke(egui::Stroke::new(1., theme::WARNING.color()))
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(egui::RichText::new(notice).color(theme::TEXT.color()))
                            .wrap(),
                    );
                });
        });
    }
}

fn move_outline_joint(
    before: &ComponentSketch,
    candidate: &mut ComponentSketch,
    index: usize,
    vertex: usize,
) -> Result<Vec<(usize, usize)>, String> {
    let path = &before.open_paths[index];
    if (vertex != 0 && vertex != path.segments.len()) || !before.path_drives_profile(&path.id) {
        return Ok(Vec::new());
    }
    let endpoints = |path: &SketchPath| {
        [
            &path.start,
            &path.segments.last().expect("Nonempty path").end,
        ]
        .map(|point| point.each_ref().map(CadLength::metres))
    };
    let origin = endpoints(path)[usize::from(vertex != 0)];
    let destination = endpoints(&candidate.open_paths[index])[usize::from(vertex != 0)];
    let coincides = |position: Position| {
        phoxal_geometry::sketch::Point2::from(position).distance(origin.into())
            <= phoxal_geometry::sketch::TOLERANCE
    };
    let at_joint = before
        .open_paths
        .iter()
        .filter(|path| endpoints(path).into_iter().any(coincides))
        .map(|path| &path.id)
        .collect::<BTreeSet<_>>();
    let mut group = BTreeSet::from([&path.id]);
    loop {
        let size = group.len();
        for profile in &before.profiles {
            if profile.source_paths.iter().any(|id| group.contains(id)) {
                group.extend(
                    profile
                        .source_paths
                        .iter()
                        .filter(|id| at_joint.contains(id)),
                );
            }
        }
        if size == group.len() {
            break;
        }
    }
    let mut neighbors = Vec::new();
    for (other, path) in before.open_paths.iter().enumerate() {
        if !group.contains(&path.id) {
            continue;
        }
        for (handle, position) in [0, path.segments.len()].into_iter().zip(endpoints(path)) {
            if (other, handle) == (index, vertex)
                || !coincides(position)
                || (handle == 0 && before.tangent_arcs.iter().any(|arc| arc.target == path.id))
                || before
                    .offsets
                    .iter()
                    .any(|offset| offset.target.owner == path.id)
                || driven_endpoint(before, Selection::OpenPath(other), Point::Vertex(handle))
            {
                continue;
            }
            let coordinates = path_point(&mut candidate.open_paths[other], Point::Vertex(handle));
            move_coordinates(coordinates, destination)?;
            if coordinates.each_ref().map(CadLength::metres) != destination {
                return Err("The joined endpoint follows an expression. Edit its driving value to move the outline.".into());
            }
            neighbors.push((other, handle));
        }
    }
    Ok(neighbors)
}

fn profile_coordinates(shape: &CadProfile, point: Point) -> Option<[&CadLength; 2]> {
    match (shape, point) {
        (
            CadProfile::Rectangle { center, .. } | CadProfile::Circle { center, .. },
            Point::Center,
        ) => Some(center.each_ref()),
        (CadProfile::Polygon(points), Point::Vertex(index)) => Some(points.get(index)?.each_ref()),
        (CadProfile::Contour(contour), Point::Vertex(index)) => {
            let [x, y] = contour.anchors(index)?;
            let segments = contour.segments();
            Some([
                segments[x].start[0].as_ref()?,
                segments[y].start[1].as_ref()?,
            ])
        }
        (CadProfile::Contour(contour), Point::Arc(index)) => {
            Some(contour.segments().get(index)?.through.as_ref()?.each_ref())
        }
        _ => None,
    }
}

fn boundary_mut(
    sketch: &mut ComponentSketch,
    profile: usize,
    cutout: Option<usize>,
) -> &mut CadProfile {
    let profile = &mut sketch.profiles[profile];
    match cutout {
        Some(index) => &mut profile.cutouts[index],
        None => &mut profile.exterior,
    }
}

fn move_shape(shape: &mut CadProfile, point: Point, target: Position) -> Result<[bool; 2], String> {
    match (shape, point) {
        (
            CadProfile::Rectangle { center, .. } | CadProfile::Circle { center, .. },
            Point::Center,
        ) => move_coordinates(center, target),
        (CadProfile::Contour(contour), Point::Arc(_) | Point::Vertex(_)) => {
            move_contour(contour, point, target)
        }
        (CadProfile::Polygon(points), Point::Vertex(index)) => {
            move_coordinates(&mut points[index], target)
        }
        _ => Err("Choose an editable point on this outline.".into()),
    }
}

fn adopt_shape_move(
    profile: &mut ProfileDraft,
    cutout: Option<usize>,
    point: Point,
    source: &CadProfile,
) {
    if let Some(center) = super::super::cutouts::shape_center(source) {
        let center = center.each_ref().map(CadLength::metres);
        if let Some(cutout) = cutout {
            profile.cutouts.set_center(cutout, center);
        } else {
            set_dragged_center(&mut profile.fields, &mut profile.center, center);
        }
        return;
    }
    let shape = match cutout {
        Some(index) => profile.cutouts.shape_mut(index),
        None => &mut profile.shape,
    };
    match (shape, source, point) {
        (Profile::Contour(draft), CadProfile::Contour(contour), _) => {
            draft.adopt_dragged_contour(contour)
        }
        (Profile::Polygon(draft), CadProfile::Polygon(points), Point::Vertex(index)) => {
            draft.set_vertex(index, points[index].each_ref().map(CadLength::metres));
        }
        _ => unreachable!("moving a point preserves its profile kind"),
    }
}

fn path_point(path: &mut SketchPath, point: Point) -> &mut [CadLength; 2] {
    match point {
        Point::Vertex(0) => &mut path.start,
        Point::Vertex(index) => &mut path.segments[index - 1].end,
        Point::Arc(index) => path.segments[index]
            .through
            .as_mut()
            .expect("arc through point"),
        Point::Center => unreachable!("an open path has no center handle"),
    }
}

fn driven_endpoint(sketch: &ComponentSketch, item: Selection, point: Point) -> bool {
    let Point::Vertex(vertex) = point else {
        return false;
    };
    let (owner, vertex_count) = match item {
        Selection::Point(_) => return false,
        Selection::ConstructionLine(index) => (&sketch.construction_lines[index].id, 2),
        Selection::OpenPath(index) => {
            let path = &sketch.open_paths[index];
            (&path.id, path.segments.len() + 1)
        }
        Selection::Profile(index) => {
            let profile = &sketch.profiles[index];
            let count = match &profile.exterior {
                CadProfile::Contour(contour) => contour.segments().len(),
                CadProfile::Polygon(points) => points.len(),
                _ => return false,
            };
            (&profile.id, count)
        }
    };
    sketch.line_constraints.iter().any(|constraint| {
        &constraint.driven.owner == owner && (constraint.driven.edge + 1) % vertex_count == vertex
    })
}

fn move_contour(
    contour: &mut CadContour,
    point: Point,
    target: Position,
) -> Result<[bool; 2], String> {
    let mut segments = contour.segments().to_vec();
    let locked = match point {
        Point::Vertex(index) => {
            let anchors = contour.anchors(index).expect("contour vertex");
            let mut locked = [false; 2];
            for axis in 0..2 {
                let value = segments[anchors[axis]].start[axis]
                    .as_mut()
                    .expect("authored anchor");
                locked[axis] = move_coordinate(value, target[axis])?;
            }
            locked
        }
        Point::Arc(index) => move_coordinates(
            segments[index].through.as_mut().expect("arc through point"),
            target,
        )?,
        Point::Center => unreachable!("a contour has no center handle"),
    };
    *contour = CadContour::new(segments).map_err(|error| error.to_string())?;
    Ok(locked)
}

fn move_coordinates(
    coordinates: &mut [CadLength; 2],
    target: Position,
) -> Result<[bool; 2], String> {
    Ok([
        move_coordinate(&mut coordinates[0], target[0])?,
        move_coordinate(&mut coordinates[1], target[1])?,
    ])
}

fn move_coordinate(coordinate: &mut CadLength, target: f64) -> Result<bool, String> {
    if coordinate.metres() == target {
        return Ok(false);
    }
    if !coordinate.is_literal() {
        return Ok(true);
    }
    *coordinate =
        CadLength::literal_metres(target).ok_or("The point is outside the Sketch limits.")?;
    Ok(false)
}

fn validate_moved_geometry(
    before: &ComponentSketch,
    candidate: &ComponentSketch,
) -> Result<(), String> {
    for (old, profile) in before.profiles.iter().zip(&candidate.profiles) {
        if old != profile {
            validity::validate_region(profile)?;
        }
    }
    for (old, path) in before.open_paths.iter().zip(&candidate.open_paths) {
        if old != path {
            let mut start = path.start.each_ref().map(CadLength::metres);
            for segment in &path.segments {
                let end = segment.end.each_ref().map(CadLength::metres);
                let through = segment
                    .through
                    .as_ref()
                    .map(|point| point.each_ref().map(CadLength::metres));
                if !SketchPathSegment::valid_points(start, through, end) {
                    return Err("This move collapses a path segment or straightens an arc.".into());
                }
                start = end;
            }
        }
    }
    for line in &candidate.construction_lines {
        let [start, end] = line.endpoints();
        if !SketchConstructionLine::has_valid_length(start, end) {
            return Err("Keep the construction line endpoints at least 1 µm apart.".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_cutout_drags_preserve_exterior_and_arc_relationships() {
        use crate::source::{Definition, SourceDocument};

        let document = SourceDocument::parse(
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
  <cad_parameter name="arc_height" value="21 mm"/>
  <sketch id="layout" plane="xy">
    <profile id="plate"><rectangle width="140 mm" height="84 mm"/>
      <cutout><polygon>
        <point x="-52 mm" y="-15 mm"/><point x="-20 mm" y="-15 mm"/>
        <point x="-20 mm" y="14 mm"/><point x="-45 mm" y="18 mm"/>
      </polygon></cutout>
      <cutout><contour>
        <line x="14 mm" y="-15 mm" axis="horizontal"/><line x="48 mm"/>
        <arc x="48 mm" y="8 mm" through_x="31 mm" through_y="arc_height"/>
        <line x="14 mm" y="8 mm"/>
      </contour></cutout>
    </profile>
  </sketch>
</component>"#,
        )
        .unwrap();
        assert!(document.is_valid(), "{:?}", document.issues());
        let Definition::Assembly(component) = document.definition() else {
            panic!("expected a Component")
        };
        let saved = &component.sketches[0];
        let mut draft = Draft::from_source(saved, &component.cad_parameters);
        let pick =
            |index, point| Pick::new(Selection::Profile(0), Picked::CutoutPoint { index, point });
        let polygon = pick(0, Point::Vertex(3));
        let arc = pick(1, Point::Arc(2));
        assert_eq!(draft.hovered_drag_notice(polygon), None);
        assert_eq!(draft.hovered_drag_notice(arc), Some(LOCKED_Y));
        assert_eq!(draft.move_point(polygon, [-0.048, 0.023]), Ok(None));
        let vertex = pick(1, Point::Vertex(1));
        assert_eq!(draft.move_point(vertex, [0.048, -0.02]), Ok(None));
        assert_eq!(
            draft.move_point(arc, [0.039, 0.03]),
            Ok(Some(
                "Y follows an expression. Edit the expression to move Y."
            ))
        );
        let moved = draft.authored(saved.plane).unwrap();
        assert_eq!(moved.profiles[0].exterior, saved.profiles[0].exterior);
        let CadProfile::Polygon(points) = &moved.profiles[0].cutouts[0] else {
            panic!("expected a polygon cutout")
        };
        assert_eq!(points[3].each_ref().map(CadLength::metres), [-0.048, 0.023]);
        let CadProfile::Contour(contour) = &moved.profiles[0].cutouts[1] else {
            panic!("expected a contour cutout")
        };
        let outline = contour.evaluated_segments().collect::<Vec<_>>();
        assert_eq!(outline[0].0[1], -0.02);
        assert_eq!(outline[1].0[1], -0.02);
        let [x, y] = contour.segments()[2].through.as_ref().unwrap();
        assert_eq!(x.metres(), 0.039);
        assert_eq!(y.metres(), 0.021);
        assert_eq!(y.expression(), "arc_height");
        assert!(draft.move_point(polygon, [-0.08, 0.02]).is_err());
        assert!(draft.move_point(arc, [-0.045, 0.021]).is_err());
        assert_eq!(draft.authored(saved.plane).unwrap(), moved);
    }

    #[test]
    fn centered_boundaries_move_independently_and_retain_shared_dimensions() {
        use crate::source::{Definition, SourceDocument};

        let document = SourceDocument::parse(
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
  <cad_parameter name="bore_row" value="0 mm"/>
  <cad_parameter name="bore" value="12 mm"/>
  <sketch id="layout" plane="xy">
    <profile id="plate"><rectangle width="80 mm" height="60 mm"/>
      <cutout><circle x="-20 mm" y="bore_row" diameter="bore"/></cutout>
      <cutout><circle x="20 mm" y="bore_row" diameter="bore"/></cutout>
    </profile>
    <profile id="collar"><circle x="70 mm" diameter="24 mm"/></profile>
    <equal_diameters first="plate" first_cutout="1" second="plate" second_cutout="2"/>
  </sketch>
</component>"#,
        )
        .unwrap();
        assert!(document.is_valid(), "{:?}", document.issues());
        let Definition::Assembly(component) = document.definition() else {
            panic!("expected a Component")
        };
        let saved = &component.sketches[0];
        let mut draft = Draft::from_source(saved, &component.cad_parameters);
        let plate = Pick::new(Selection::Profile(0), Picked::Point(Point::Center));
        let bore = Pick::new(Selection::Profile(0), Picked::Cutout(0));
        let collar = Pick::new(Selection::Profile(1), Picked::Point(Point::Center));
        assert!(draft.can_drag_point(plate));
        assert!(draft.can_drag_point(bore));
        assert!(draft.can_drag_point(collar));
        let context = crate::ui_qualification::context();
        let show_palette = |draft: &mut Draft| {
            let mut output = context.run_ui(egui::RawInput::default(), |ui| {
                draft.show(ui, true, true, |_| false);
            });
            output.textures_delta.clear();
        };
        let move_center = |draft: &mut Draft, pick, target| {
            draft.set_pick(Some(pick), false);
            show_palette(draft);
            let result = draft.move_point(pick, target);
            show_palette(draft);
            result
        };
        assert_eq!(move_center(&mut draft, plate, [0.003, 0.]), Ok(None));
        assert_eq!(move_center(&mut draft, collar, [0.076, 0.01]), Ok(None));
        assert_eq!(
            move_center(&mut draft, bore, [-0.015, 0.005]),
            Ok(Some(
                "Y follows an expression. Edit the expression to move Y."
            ))
        );
        let moved = draft.authored(saved.plane).unwrap();
        let CadProfile::Rectangle { center, .. } = &moved.profiles[0].exterior else {
            panic!("expected a rectangle")
        };
        assert_eq!(center.each_ref().map(CadLength::metres), [0.003, 0.]);
        let CadProfile::Circle { center, diameter } = &moved.profiles[1].exterior else {
            panic!("expected a standalone circle")
        };
        assert_eq!(center.each_ref().map(CadLength::metres), [0.076, 0.01]);
        assert_eq!(diameter.metres(), 0.024);
        let CadProfile::Circle { center, diameter } = &moved.profiles[0].cutouts[0] else {
            panic!("expected a circular cutout")
        };
        assert_eq!(center[0].metres(), -0.015);
        assert_eq!(center[1].metres(), 0.);
        assert!(!center[1].is_literal());
        assert_eq!(diameter.metres(), 0.012);
        assert!(!diameter.is_literal());
        assert_eq!(moved.profiles[0].cutouts[1], saved.profiles[0].cutouts[1]);
        assert_eq!(moved.equal_diameters, saved.equal_diameters);
        assert!(draft.move_point(bore, [0.02, 0.]).is_err());
        assert!(draft.move_point(bore, [0.055, 0.]).is_err());
        assert_eq!(draft.authored(saved.plane).unwrap(), moved);
    }

    #[test]
    fn an_open_path_moves_its_driven_line_only_when_the_candidate_resolves() {
        use crate::source::{Definition, SourceDocument};

        let document = SourceDocument::parse(r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
  <sketch id="paths" plane="xy">
    <open_path id="datum" x="0 mm" y="0 mm"><path_segment end_x="40 mm" end_y="0 mm"/></open_path>
    <construction_line id="guide" x="0 mm" y="30 mm" end_x="35 mm" end_y="30 mm"/>
    <line_constraint kind="parallel" reference="datum" reference_edge="1" driven="guide" driven_edge="1"/>
  </sketch>
</component>"#).unwrap();
        assert!(document.is_valid(), "{:?}", document.issues());
        let Definition::Assembly(component) = document.definition() else {
            panic!("expected a Component")
        };
        let saved = &component.sketches[0];
        let mut draft = Draft::from_source(saved, &[]);
        let point = Pick::new(Selection::OpenPath(0), Picked::Point(Point::Vertex(1)));
        assert_eq!(draft.move_point(point, [0.04, 0.02]), Ok(None));
        let mut moved = draft.authored(saved.plane).unwrap();
        let [start, end] = moved.construction_lines[0].endpoints();
        assert!(end[1] > start[1]);
        assert!(((end[1] - start[1]) / (end[0] - start[0]) - 0.5).abs() < 1e-12);
        assert_eq!(moved.line_constraints, saved.line_constraints);
        moved.evaluate_line_constraints().unwrap();
        assert!(draft.move_point(point, [0., 0.]).is_err());
        assert_eq!(draft.authored(saved.plane).unwrap(), moved);
    }
}
