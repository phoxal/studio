//! A Component-owned plane with independently editable, stable closed profiles.

mod coincident;
mod dimensions;
mod drag;
mod equal_diameters;
mod line_constraints;
mod offsets;
mod point_symmetry;
mod points;
mod profile_fill;
mod regions;
mod removal;
mod selection;
mod tangent_arcs;
pub(super) use tangent_arcs::TangentStart;
mod validity;
pub(super) use coincident::Coincident;
use phoxal_geometry::sketch::Boundary;
pub(super) use point_symmetry::PointSymmetry;
use selection::{Pick, Picked, Selection};

use super::{
    Contour, Dimensions, Fields, Profile, annotation, construction_line, cutouts, drawing,
    edited_length, egui, literal_length, offset, open_path,
    profile_fields::{Outline, Point, PointDrag, fits, outline_distance_sq},
    profile_join, show_center, snap, theme, trim, widgets,
};
use crate::source::{
    Assembly, CadLength, CadParameter, CadProfile, CadSketchPlane, ComponentSketch, Pose,
    SketchPath, SketchPathSegment, SketchProfile, SketchSectionLink, SolidSection,
};
use crate::state::SketchDisplay;
use phoxal::model::identity::ObjectId;

pub(super) struct Draft {
    id: ObjectId,
    original: Option<ComponentSketch>,
    pub(super) face_reference: Option<crate::source::SketchFaceReference>,
    label: String,
    original_offset: CadLength,
    pub(super) offset: f64,
    offset_fields: Fields,
    profiles: Vec<ProfileDraft>,
    section_frame: Option<Pose>,
    construction_lines: Vec<construction_line::Draft>,
    open_paths: Vec<open_path::Draft>,
    reference_points: Vec<points::ReferencePoint>,
    point_symmetries: Vec<crate::source::SketchPointSymmetry>,
    point_freedoms: Option<usize>,
    point_symmetry_notice: Option<String>,
    equal_diameters: Vec<[equal_diameters::Circle; 2]>,
    lines: Box<line_constraints::Relationships>,
    offsets: Vec<crate::source::SketchOffset>,
    tangent_arcs: Vec<crate::source::SketchTangentArc>,
    derived_geometry_problem: Option<String>,
    offset_distance_fields: Fields,
    selection: Vec<Pick>,
    point_drag: Option<PointDrag<Pick>>,
    drag_notice: Option<String>,
    pub(super) selecting_dimension: bool,
    viewport_dimension: annotation::Interaction,
    pub(super) region_notice: Option<regions::Notice>,
    removal_notice: Option<&'static str>,
    next_profile: usize,
    next_line: usize,
    next_path: usize,
    next_point: usize,
    parameters: Vec<CadParameter>,
}

struct ProfileDraft {
    id: ObjectId,
    original: Option<SketchProfile>,
    source_paths: Vec<ObjectId>,
    section: Option<SketchSectionLink>,
    shape: Profile,
    center: [f64; 2],
    fields: Fields,
    dimensions: Dimensions,
    cutouts: cutouts::Cutouts,
    fill: profile_fill::Cache,
    boundary_check: validity::BoundaryCheck,
}

pub(super) enum SectionLinkAction {
    Replace { profile: ObjectId, face: bool },
    Detach,
}

impl Draft {
    pub(super) fn new(id: ObjectId, label: String, parameters: &[CadParameter]) -> Self {
        Self {
            id,
            original: None,
            face_reference: None,
            label,
            original_offset: CadLength::literal_metres(0.).unwrap(),
            offset: 0.,
            offset_fields: Fields::default(),
            profiles: Vec::new(),
            section_frame: None,
            construction_lines: Vec::new(),
            open_paths: Vec::new(),
            reference_points: Vec::new(),
            point_symmetries: Vec::new(),
            point_freedoms: None,
            point_symmetry_notice: None,
            equal_diameters: Vec::new(),
            lines: Box::default(),
            offsets: Vec::new(),
            tangent_arcs: Vec::new(),
            derived_geometry_problem: None,
            offset_distance_fields: Fields::default(),
            selection: Vec::new(),
            point_drag: None,
            drag_notice: None,
            selecting_dimension: false,
            viewport_dimension: annotation::Interaction::default(),
            removal_notice: None,
            region_notice: None,
            next_profile: 1,
            next_line: 1,
            next_path: 1,
            next_point: 1,
            parameters: parameters.to_vec(),
        }
    }

    pub(super) fn from_source(sketch: &ComponentSketch, parameters: &[CadParameter]) -> Self {
        let mut draft = Self {
            offset: sketch.offset.metres(),
            original_offset: sketch.offset.clone(),
            original: Some(sketch.clone()),
            offsets: sketch.offsets.clone(),
            tangent_arcs: sketch.tangent_arcs.clone(),
            face_reference: sketch.face_reference.clone(),
            lines: Box::new(line_constraints::Relationships::from_source(
                &sketch.line_constraints,
            )),
            profiles: sketch
                .profiles
                .iter()
                .cloned()
                .map(|profile| ProfileDraft::from_source(profile, parameters))
                .collect(),
            construction_lines: sketch
                .construction_lines
                .iter()
                .map(construction_line::Draft::from_source)
                .collect(),
            open_paths: sketch
                .open_paths
                .iter()
                .cloned()
                .map(open_path::Draft::from_source)
                .collect(),
            reference_points: sketch
                .points
                .iter()
                .map(points::ReferencePoint::from_source)
                .collect(),
            point_symmetries: sketch.point_symmetries.clone(),
            next_point: next_number(sketch.points.iter().map(|point| &point.id), "point_"),
            next_profile: next_number(
                sketch.profiles.iter().map(|profile| &profile.id),
                "profile_",
            ),
            next_line: next_number(
                sketch.construction_lines.iter().map(|line| &line.id),
                "line_",
            ),
            next_path: next_number(sketch.open_paths.iter().map(|path| &path.id), "path_"),
            ..Self::new(sketch.id.clone(), sketch.label.clone(), parameters)
        };
        draft.restore_diameters(&sketch.equal_diameters);
        if !draft.point_symmetries.is_empty() {
            draft.point_freedoms = sketch.clone().solve_point_symmetries(None).ok();
        }
        draft
    }

    pub(super) fn id(&self) -> &ObjectId {
        &self.id
    }

    pub(super) fn counts(&self) -> [usize; 3] {
        [
            self.profiles.len(),
            self.open_paths
                .iter()
                .filter(|path| !self.path_drives_profile(path.id()))
                .count(),
            self.construction_lines.len(),
        ]
    }

    pub(super) fn is_empty(&self) -> bool {
        self.profiles.is_empty()
            && self.construction_lines.is_empty()
            && self.open_paths.is_empty()
            && self.reference_points.is_empty()
    }

    pub(super) fn can_add(&self) -> bool {
        self.profiles.len() < ComponentSketch::MAX_PROFILES
    }

    pub(super) fn can_add_line(&self) -> bool {
        self.construction_lines.len() < ComponentSketch::MAX_CONSTRUCTION_LINES
    }

    pub(super) fn can_add_path(&self) -> bool {
        self.open_paths.len() < ComponentSketch::MAX_OPEN_PATHS
    }

    pub(super) fn has_open_paths(&self) -> bool {
        !self.open_paths.is_empty()
    }

    pub(super) fn can_offset(&self) -> bool {
        self.valid()
            && ((!self.profiles.is_empty() && (self.can_add() || self.can_add_path()))
                || (self.has_open_paths() && self.can_add_path())
                || (!self.construction_lines.is_empty() && self.can_add_line()))
    }

    pub(super) fn offset_capacity(&self) -> [usize; 3] {
        [
            ComponentSketch::MAX_PROFILES - self.profiles.len(),
            ComponentSketch::MAX_OPEN_PATHS - self.open_paths.len(),
            ComponentSketch::MAX_CONSTRUCTION_LINES - self.construction_lines.len(),
        ]
    }

    pub(super) fn section_capacity(&self) -> [usize; 3] {
        [
            ComponentSketch::MAX_PROFILES - self.profiles.len(),
            ComponentSketch::MAX_OPEN_PATHS - self.open_paths.len(),
            ComponentSketch::MAX_POINTS - self.reference_points.len(),
        ]
    }

    pub(super) fn add_section(
        &mut self,
        preview: super::section::Preview,
        mut link: Option<SketchSectionLink>,
    ) {
        for profile in preview.profiles {
            self.add_profile(profile, link.take());
        }
        for path in preview.paths {
            self.push_path(path.start, path.segments);
        }
        for point in preview.points {
            self.add_point(point, None)
                .expect("the section fits the Sketch point capacity");
        }
    }

    pub(super) fn refresh_sections(&mut self, frame: Pose, component: &Assembly) {
        if self.section_frame == Some(frame) {
            return;
        }
        self.section_frame = Some(frame);
        let mut linked = false;
        for profile in &mut self.profiles {
            let Some(link) = &mut profile.section else {
                continue;
            };
            linked = true;
            let result = component
                .solids
                .iter()
                .find(|solid| solid.id == link.solid)
                .ok_or("The source Solid is missing.")
                .and_then(|solid| link.resolve(&solid.geometry, solid.pose, frame));
            link.problem = result.as_ref().err().map(|message| (*message).to_owned());
            if let Ok(section) = result {
                profile.adopt_exterior(section.exterior, &self.parameters);
                profile.cutouts = cutouts::Cutouts::from_cad(&section.cutouts);
                if let Some(original) = &mut profile.original {
                    original.cutouts = section.cutouts;
                }
            }
        }
        if linked {
            self.refresh_derived_geometry();
        }
    }

    pub(super) fn replace_section(
        &mut self,
        plane: CadSketchPlane,
        id: &ObjectId,
        source: &SketchSectionLink,
        section: &SolidSection,
    ) -> Result<(), String> {
        let mut candidate = self.authored_geometry(plane)?;
        let index = candidate
            .profiles
            .iter()
            .position(|profile| &profile.id == id && profile.section.is_some())
            .ok_or("The linked outline is no longer available.")?;
        let profile = &mut candidate.profiles[index];
        profile.exterior = section.exterior.clone();
        profile.cutouts.clone_from(&section.cutouts);
        profile.section = Some(source.clone());
        let freedoms = candidate.evaluate_derived_geometry()?;
        for profile in &candidate.profiles {
            validity::validate_region(profile)?;
        }
        self.profiles[index] =
            ProfileDraft::from_source(candidate.profiles[index].clone(), &self.parameters);
        self.adopt_derived_geometry(&candidate, freedoms);
        self.focus(Some(Selection::Profile(index)));
        Ok(())
    }

    pub(super) fn show_section_link(
        &mut self,
        ui: &mut egui::Ui,
        name: impl Fn(&ObjectId) -> String,
    ) -> Option<SectionLinkAction> {
        let selected = match self.selected_item() {
            Some(Selection::Profile(index)) if self.selection.len() == 1 => Some(index),
            _ => None,
        };
        if let Some(index) = selected
            && let Some(link) = &self.profiles[index].section
        {
            let source = name(&link.solid);
            let face = link.face.is_some();
            let (kind, action) = if face {
                ("Projection", "Detach Projection")
            } else {
                ("Intersection", "Detach Intersection")
            };
            if let Some(problem) = &link.problem {
                ui.colored_label(
                    theme::WARNING.color(),
                    format!("{kind} link to {source} unavailable"),
                );
                ui.weak(problem);
            } else {
                let text = match link.face {
                    Some(face) => format!(
                        "Linked to {source} · {}",
                        match face {
                            crate::source::SketchProjectedFace::Side(side) => side.name(),
                            crate::source::SketchProjectedFace::ExtrusionStart => "Extrusion start",
                            crate::source::SketchProjectedFace::ExtrusionEnd => "Extrusion end",
                        }
                    ),
                    None => format!("Linked to {source}"),
                };
                ui.colored_label(theme::SKETCH_LINK.color(), text);
            }
            let (replace, detach) = ui
                .horizontal_wrapped(|ui| {
                    let replace = widgets::button::action(
                        ui,
                        "Replace Source…",
                        widgets::Action::Ordinary,
                        true,
                    )
                    .on_hover_text("Pick new source geometry and retain this profile’s links.")
                    .clicked();
                    let detach =
                        widgets::button::action(ui, action, widgets::Action::Ordinary, true)
                            .on_hover_text("Keep the current outline as editable Sketch geometry.")
                            .clicked();
                    (replace, detach)
                })
                .inner;
            if replace {
                return Some(SectionLinkAction::Replace {
                    profile: self.profiles[index].id.clone(),
                    face,
                });
            }
            if detach {
                self.profiles[index].section = None;
                return Some(SectionLinkAction::Detach);
            }
        } else if self.profiles.iter().any(|profile| {
            profile
                .section
                .as_ref()
                .is_some_and(|link| link.problem.is_some())
        }) {
            ui.colored_label(theme::WARNING.color(), "A linked outline needs attention.");
            ui.weak("Select its outline to replace the source or detach.");
        }
        None
    }

    pub(super) fn start_offset(&self) -> offset::Session {
        use offset::{Source, Target};

        let mut targets = Vec::new();
        for (index, draft) in self.profiles.iter().enumerate() {
            if let Ok(profile) = draft.authored() {
                let label = draft.label();
                targets.extend(Target::profile(
                    Source::Profile(index, None),
                    label.clone(),
                    profile.exterior,
                ));
                for (cutout, boundary) in profile.cutouts.into_iter().enumerate() {
                    targets.extend(Target::profile(
                        Source::Profile(index, Some(cutout)),
                        format!("{label} · Cutout {}", cutout + 1),
                        boundary,
                    ));
                }
            }
        }
        for (index, draft) in self.open_paths.iter().enumerate() {
            if let Ok(path) = draft.authored() {
                targets.extend(Target::path(Source::Path(index), draft.label(), path));
            }
        }
        for (index, line) in self.construction_lines.iter().enumerate() {
            targets.extend(Target::guide(
                Source::Guide(index),
                line.label(),
                line.endpoints,
            ));
        }
        let selected = match self.selection.as_slice() {
            [
                Pick {
                    item: Selection::Profile(index),
                    part: Some(Picked::Cutout(cutout)),
                },
            ] => Some((Source::Profile(*index, Some(*cutout)), None)),
            [
                Pick {
                    item: Selection::Profile(index),
                    part: Some(Picked::Whole),
                },
            ] => Some((Source::Profile(*index, None), None)),
            [
                Pick {
                    item: Selection::Profile(index),
                    part: Some(Picked::Segment(edge)),
                },
            ] => Some((Source::Profile(*index, None), Some(*edge))),
            [
                Pick {
                    item: Selection::OpenPath(index),
                    part: Some(Picked::Segment(edge)),
                },
            ] => Some((Source::Path(*index), Some(*edge))),
            [
                Pick {
                    item: Selection::ConstructionLine(index),
                    part: Some(Picked::Whole),
                },
            ] => Some((Source::Guide(*index), None)),
            _ => None,
        };
        offset::Session::new(targets, selected)
    }

    pub(super) fn start_join(&self) -> profile_join::Session {
        let mut session = profile_join::Session::default();
        if let Some(Selection::OpenPath(index)) = self.selected_item()
            && !self.path_drives_profile(self.open_paths[index].id())
        {
            session.toggle(index, |index| self.open_paths[index].authored());
        }
        session
    }

    pub(super) fn show_join(&self, ui: &mut egui::Ui, session: &mut profile_join::Session) {
        session.show_status(ui);
        ui.separator();
        for (index, path) in self.open_paths.iter().enumerate() {
            let mut selected = session.contains(index);
            let locked = self.path_drives_profile(path.id());
            if ui
                .add_enabled(!locked, egui::Checkbox::new(&mut selected, path.label()))
                .on_disabled_hover_text("This path already belongs to a closed profile.")
                .changed()
            {
                session.toggle(index, |index| self.open_paths[index].authored());
            }
        }
    }

    pub(super) fn pick_path(
        &self,
        view: &Outline,
        pointer: egui::Pos2,
        session: &mut profile_join::Session,
    ) {
        if let Some((index, _, _)) = self
            .path_hits(view, pointer)
            .filter(|(index, _, distance)| {
                *distance <= 64. && !self.path_drives_profile(self.open_paths[*index].id())
            })
            .min_by(|(_, _, a), (_, _, b)| a.total_cmp(b))
        {
            session.toggle(index, |index| self.open_paths[index].authored());
        }
    }

    pub(super) fn apply_join(&mut self, session: profile_join::Session) -> Result<(), String> {
        let Some((contour, selected)) = session.take() else {
            return Err("Select paths that form one closed outline.".into());
        };
        self.commit_path_profile(&contour, selected.into_iter().collect())
            .map(|_| ())
    }

    pub(super) fn can_edit_curve(&self, tool: trim::Tool) -> bool {
        (self.has_open_paths() || (tool == trim::Tool::Trim && !self.profiles.is_empty()))
            && self.valid()
    }

    pub(super) fn start_trim(&self, linked: impl Fn(&ObjectId) -> bool) -> trim::Session {
        let mut session = trim::Session::with_paths(self.open_paths.len());
        for (index, path) in self.open_paths.iter().enumerate() {
            if let Ok(path) = path.authored() {
                let protection = (self.uses_offset(&path.id)
                    || self.uses_tangent_arc(&path.id)
                    || self.path_drives_profile(&path.id))
                .then_some(trim::Protection::Relationship);
                let owner = path.id.clone();
                session.open_path(index, path, protection);
                self.protect_referenced_segments(
                    &mut session,
                    trim::Target::OpenPath(index),
                    &owner,
                );
            }
        }
        for (index, profile) in self.profiles.iter().enumerate() {
            if let Ok(profile) = profile.authored() {
                let protection = if profile.section.is_some() {
                    Some(trim::Protection::Section)
                } else if linked(&profile.id) {
                    Some(trim::Protection::LinkedFeature)
                } else if self.uses_diameter_relation(&profile.id) || self.uses_offset(&profile.id)
                {
                    Some(trim::Protection::Relationship)
                } else {
                    None
                };
                let owner = profile.id.clone();
                session.profile(index, profile, protection);
                self.protect_referenced_segments(
                    &mut session,
                    trim::Target::Profile(index),
                    &owner,
                );
            }
        }
        for line in &self.construction_lines {
            session.guide(line.endpoints);
        }
        session
    }

    pub(super) fn apply_trim(&mut self, edit: trim::Edit) {
        self.region_notice = None;
        let owner = match edit.target {
            trim::Target::OpenPath(index) => self.open_paths[index].id().clone(),
            trim::Target::Profile(index) => self.profiles[index].id.clone(),
        };
        let mut remapped = std::collections::BTreeMap::new();
        let mut record = |id: &ObjectId, segments: Vec<Option<usize>>| {
            remapped.extend(
                segments
                    .into_iter()
                    .enumerate()
                    .filter_map(|(edge, original)| {
                        Some((
                            original?,
                            crate::source::SketchSegmentRef {
                                owner: id.clone(),
                                edge,
                            },
                        ))
                    }),
            );
        };
        let mut remaining = edit.remaining.into_iter();
        match edit.target {
            trim::Target::OpenPath(index) => {
                if let Some(first) = remaining.next() {
                    record(&owner, first.original_segments);
                    self.open_paths[index] = open_path::Draft::from_source(SketchPath {
                        id: owner.clone(),
                        start: first.start,
                        segments: first.segments,
                    });
                    self.focus(Some(Selection::OpenPath(index)));
                } else {
                    self.open_paths.remove(index);
                    self.focus(self.first_selection());
                }
            }
            trim::Target::Profile(index) => {
                self.profiles.remove(index);
                self.prune_diameters();
                self.focus(self.first_selection());
            }
        }
        for path in remaining {
            self.push_path(path.start, path.segments);
            let path_id = self.open_paths.last().expect("added a path").id();
            record(path_id, path.original_segments);
        }
        for reference in self
            .lines
            .constraints
            .iter_mut()
            .flat_map(|constraint| [&mut constraint.reference, &mut constraint.driven])
            .chain(self.point_symmetries.iter_mut().filter_map(
                |relation| match &mut relation.axis {
                    crate::source::SketchSymmetryAxis::Segment(line) => Some(line),
                    _ => None,
                },
            ))
            .chain(
                self.reference_points
                    .iter_mut()
                    .filter_map(|point| point.midpoint.as_mut()),
            )
            .filter(|reference| reference.owner == owner)
        {
            *reference = remapped
                .get(&reference.edge)
                .expect("the edited boundary preserves every related segment")
                .clone();
        }
    }

    pub(super) fn accept(&mut self, drawn: drawing::Output) -> Result<(), String> {
        let (shape, center) = match drawn {
            drawing::Output::Profile { shape, center } => (shape, center),
            drawing::Output::ConstructionLine { start, end } => {
                return self.add_line(start, end);
            }
            drawing::Output::Point(position, midpoint) => {
                return self.add_point(position, midpoint);
            }
            drawing::Output::OpenPath { start, segments } => {
                return self.add_path(start, segments);
            }
            drawing::Output::TangentArc {
                source,
                at_start,
                start,
                segment,
            } => {
                self.add_path(start, vec![segment])?;
                self.tangent_arcs.push(crate::source::SketchTangentArc {
                    source,
                    at_start,
                    target: self
                        .open_paths
                        .last()
                        .expect("New tangent arc")
                        .id()
                        .clone(),
                });
                return Ok(());
            }
        };
        if !self.can_add() {
            return Err("This Sketch already has the maximum number of profiles.".into());
        }
        let dimensions = Dimensions::for_profile(&shape.authored(None)?, &self.parameters);
        let id = self.allocate_profile_id();
        self.focus(Some(Selection::Profile(self.profiles.len())));
        self.profiles.push(ProfileDraft {
            id,
            original: None,
            source_paths: Vec::new(),
            section: None,
            shape,
            dimensions,
            center,
            fields: Fields::default(),
            cutouts: cutouts::Cutouts::default(),
            fill: profile_fill::Cache::default(),
            boundary_check: validity::BoundaryCheck::default(),
        });
        Ok(())
    }

    pub(super) fn add_face_profile(&mut self, profile: super::plane_picker::FaceProfile) {
        self.add_profile(profile, None);
    }

    fn add_profile(
        &mut self,
        profile: super::plane_picker::FaceProfile,
        section: Option<SketchSectionLink>,
    ) {
        let profile = SketchProfile {
            id: self.allocate_profile_id(),
            exterior: profile.exterior,
            cutouts: profile.cutouts,
            section,
            source_paths: Vec::new(),
        };
        self.focus(Some(Selection::Profile(self.profiles.len())));
        self.profiles
            .push(ProfileDraft::from_source(profile, &self.parameters));
    }

    fn allocate_profile_id(&mut self) -> ObjectId {
        loop {
            let number = self.next_profile;
            self.next_profile = number.checked_add(1).unwrap_or(1);
            let id = ObjectId::new(format!("profile_{number}")).unwrap();
            if !self.contains(&id) {
                return id;
            }
        }
    }

    fn add_line(&mut self, start: [f64; 2], end: [f64; 2]) -> Result<(), String> {
        if !self.can_add_line() {
            return Err("This Sketch already has 64 construction lines.".into());
        }
        let id = loop {
            let number = self.next_line;
            self.next_line = number.checked_add(1).unwrap_or(1);
            let id = ObjectId::new(format!("line_{number}")).unwrap();
            if !self.contains(&id) {
                break id;
            }
        };
        self.focus(Some(Selection::ConstructionLine(
            self.construction_lines.len(),
        )));
        self.construction_lines
            .push(construction_line::Draft::new(id, start, end));
        Ok(())
    }

    fn contains(&self, id: &ObjectId) -> bool {
        self.profiles.iter().any(|profile| &profile.id == id)
            || self.construction_lines.iter().any(|line| &line.id == id)
            || self.open_paths.iter().any(|path| path.id() == id)
            || self.reference_points.iter().any(|point| &point.id == id)
    }

    fn add_path(
        &mut self,
        start: [CadLength; 2],
        segments: Vec<SketchPathSegment>,
    ) -> Result<(), String> {
        if !self.can_add_path() {
            return Err("This Sketch already has 64 open paths.".into());
        }
        self.push_path(start, segments);
        Ok(())
    }

    fn push_path(&mut self, start: [CadLength; 2], segments: Vec<SketchPathSegment>) {
        let id = loop {
            let number = self.next_path;
            self.next_path = number.checked_add(1).unwrap_or(1);
            let id = ObjectId::new(format!("path_{number}")).unwrap();
            if !self.contains(&id) {
                break id;
            }
        };
        let path = SketchPath {
            id,
            start,
            segments,
        };
        self.focus(Some(Selection::OpenPath(self.open_paths.len())));
        self.open_paths.push(open_path::Draft::from_source(path));
    }

    pub(super) fn valid(&self) -> bool {
        self.constraint_problem().is_none() && self.geometry_problem().is_none()
    }

    pub(super) fn authored(&self, plane: CadSketchPlane) -> Result<ComponentSketch, String> {
        let mut sketch = self.authored_geometry(plane)?;
        sketch.evaluate_derived_geometry()?;
        Ok(sketch)
    }

    fn authored_geometry(&self, plane: CadSketchPlane) -> Result<ComponentSketch, String> {
        Ok(ComponentSketch {
            id: self.id.clone(),
            label: self.label.clone(),
            plane,
            face_reference: self.face_reference.clone(),
            offset: edited_length(self.offset, &self.original_offset)?,
            profiles: self
                .profiles
                .iter()
                .map(ProfileDraft::authored)
                .collect::<Result<Vec<_>, _>>()?,
            construction_lines: self
                .construction_lines
                .iter()
                .map(construction_line::Draft::authored)
                .collect::<Result<Vec<_>, _>>()?,
            open_paths: self
                .open_paths
                .iter()
                .map(open_path::Draft::authored)
                .collect::<Result<Vec<_>, _>>()?,
            points: self
                .reference_points
                .iter()
                .map(points::ReferencePoint::authored)
                .collect::<Result<_, _>>()?,
            point_symmetries: self.point_symmetries.clone(),
            equal_diameters: self.authored_diameters(),
            line_constraints: self.lines.constraints.clone(),
            offsets: self.offsets.clone(),
            tangent_arcs: self.tangent_arcs.clone(),
        })
    }

    pub(super) fn unchanged(&self, sketch: &ComponentSketch) -> bool {
        self.original.as_ref() == Some(sketch)
    }

    pub(super) fn restore_history(&mut self, sketch: &ComponentSketch) {
        let mut restored = Self::from_source(sketch, &self.parameters);
        restored.original = self.original.take();
        *self = restored;
    }

    pub(super) fn changed(&self, plane: CadSketchPlane) -> bool {
        let Some(original) = &self.original else {
            return true;
        };
        plane != original.plane
            || self.face_reference != original.face_reference
            || self.offset != original.offset.metres()
            || self.profiles.len() != original.profiles.len()
            || self.construction_lines.len() != original.construction_lines.len()
            || self.open_paths.len() != original.open_paths.len()
            || self.reference_points.len() != original.points.len()
            || !self
                .authored(plane)
                .is_ok_and(|sketch| self.unchanged(&sketch))
    }

    pub(super) fn show_offset(&mut self, ui: &mut egui::Ui) {
        self.offset_fields.valid = true;
        let (_, factor) = crate::ui::quantity::preferred(ui.ctx(), "m", 1.);
        self.offset = self.offset_fields.number_with_spec(
            ui,
            "component-sketch-offset",
            "Sketch offset",
            self.offset,
            ("m", 1.),
            |spec| {
                super::sketch_length_spec(spec);
                spec.hard_range = Some(-1e3 / factor..=1e3 / factor);
            },
        );
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        show_geometry: bool,
        selecting: bool,
        linked: impl Fn(&ObjectId) -> bool,
    ) {
        if !show_geometry || self.is_empty() {
            return;
        }

        if self.selection.len() > 1 {
            ui.label(
                egui::RichText::new(format!("{} items selected", self.selection.len())).strong(),
            );
            ui.weak("Cmd/Ctrl-click to toggle items.");
            self.show_diameter_relationship(ui, selecting);
            self.show_line_constraints(ui, selecting);
            let edit = self.plan_removal(&self.selection, &linked);
            if widgets::button::action(
                ui,
                "Remove Selection",
                widgets::Action::Ordinary,
                selecting && edit.is_ok(),
            )
            .clicked()
                && let Ok(edit) = edit
            {
                self.apply_removals(edit);
                return;
            }
            if let Err(notice) = edit {
                ui.weak(notice);
            }
            return;
        }

        let previous = self.selected_item();
        let mut item = previous;
        let current = match item {
            Some(Selection::Profile(index)) => self.profiles[index].label(),
            Some(Selection::ConstructionLine(index)) => self.construction_lines[index].label(),
            Some(Selection::OpenPath(index)) => self.open_paths[index].label(),
            Some(Selection::Point(index)) => self.reference_points[index].label(),
            None => "Choose geometry".into(),
        };
        widgets::form::stacked_choice(
            ui,
            "component-sketch-profile",
            "Sketch geometry",
            &current,
            |ui| {
                for (index, profile) in self.profiles.iter().enumerate() {
                    widgets::form::menu_choice(
                        ui,
                        &mut item,
                        Some(Selection::Profile(index)),
                        &profile.label(),
                    );
                }
                for (index, path) in self.open_paths.iter().enumerate() {
                    widgets::form::menu_choice(
                        ui,
                        &mut item,
                        Some(Selection::OpenPath(index)),
                        &path.label(),
                    );
                }
                for (index, line) in self.construction_lines.iter().enumerate() {
                    widgets::form::menu_choice(
                        ui,
                        &mut item,
                        Some(Selection::ConstructionLine(index)),
                        &line.label(),
                    );
                }
                for (index, point) in self.reference_points.iter().enumerate() {
                    widgets::form::menu_choice(
                        ui,
                        &mut item,
                        Some(Selection::Point(index)),
                        &point.label(),
                    );
                }
            },
        );
        if item != previous {
            self.region_notice = None;
            self.focus(item);
        }
        let Some(Pick { item, part }) = self.primary() else {
            if selecting {
                ui.weak("Click geometry to select it. Cmd/Ctrl-click to select more.");
            }
            return;
        };

        if !matches!(item, Selection::Point(_)) {
            ui.label(egui::RichText::new(self.selection_label(item, part)).strong());
        }
        let intersection =
            matches!(item, Selection::Profile(index) if self.profiles[index].section.is_some());
        if self.offset_driven(Pick { item, part }) || self.is_tangent_arc(item) {
            return;
        }
        if !intersection && selecting && self.show_region_actions(ui, item, part, &linked) {
            return;
        }
        if !intersection {
            self.show_line_constraints(ui, selecting);
        }

        let action = match (item, part) {
            (_, Some(Picked::Point(_) | Picked::Cutout(_) | Picked::CutoutPoint { .. })) => None,
            (Selection::Profile(_), Some(Picked::Segment(_))) => Some("Open at Selected Edge"),
            (Selection::Profile(_), _) => Some("Remove Profile"),
            (Selection::ConstructionLine(_), _) => Some("Remove Line"),
            (Selection::OpenPath(_), Some(Picked::Segment(_))) => Some("Remove Segment"),
            (Selection::OpenPath(_), _) => Some("Remove Path"),
            (Selection::Point(_), _) => Some("Remove Point"),
        };
        let mut unavailable = None;
        if let Some(action) = action {
            let edit =
                self.plan_removal(&[Pick::new(item, part.unwrap_or(Picked::Whole))], &linked);
            unavailable = edit.as_ref().err().copied();
            if widgets::button::action(
                ui,
                action,
                widgets::Action::Ordinary,
                selecting && edit.is_ok(),
            )
            .clicked()
                && let Ok(edit) = edit
            {
                self.apply_removals(edit);
                return;
            }
        }

        if let Some(notice) = self.removal_notice {
            ui.colored_label(theme::WARNING.color(), notice);
        } else if let Some(reason) = unavailable {
            ui.weak(reason);
        }
        if intersection {
            return;
        }
        ui.add_space(6.);
        match item {
            Selection::Profile(index) => {
                self.show_diameter_relationship(ui, selecting);
                let topology_locked = self.retains_topology(&self.profiles[index].id);
                let length_driven =
                    self.profiles[index]
                        .segment_selection()
                        .is_some_and(|(segment, _)| {
                            self.driven_length(&self.profiles[index].id, segment)
                        });
                let circle = self
                    .circle_from_pick(Pick { item, part })
                    .and_then(|circle| {
                        let (diameter, _) = self.circle(&circle)?;
                        Some((circle, diameter))
                    });
                let lock_cutout_order = self.uses_offset_cutout(&self.profiles[index].id);
                let driven_cutouts = self.driven_cutouts(&self.profiles[index].id);
                let profile = &mut self.profiles[index];
                let previous = profile.segment_selection();
                let cutouts = profile.cutouts.len();
                ui.push_id(profile.id.clone(), |ui| {
                    profile.show(
                        ui,
                        part,
                        topology_locked,
                        length_driven,
                        lock_cutout_order,
                        &driven_cutouts,
                    )
                });
                if cutouts != profile.cutouts.len() {
                    self.focus(Some(item));
                    self.region_notice = None;
                } else if let Some((segment, _)) = profile.segment_selection()
                    && profile.segment_selection() != previous
                {
                    self.selection[0].part = Some(match profile.shape {
                        Profile::Polygon(_) => Picked::Point(Point::Vertex(segment)),
                        _ => Picked::Segment(segment),
                    });
                    self.reset_selection_feedback();
                } else if matches!(part, Some(Picked::Cutout(_))) {
                    self.selection[0].part = Some(Picked::Cutout(profile.cutouts.selected()));
                }
                if let Some((circle, previous)) = circle {
                    self.update_linked_diameter(&circle, &previous);
                }
                self.prune_diameters();
            }
            Selection::ConstructionLine(index) => {
                let line = &mut self.construction_lines[index];
                ui.push_id(line.id.clone(), |ui| line.show(ui));
            }
            Selection::OpenPath(index) => {
                if let Some(Picked::Point(Point::Vertex(vertex))) = part {
                    self.show_path_vertex(ui, index, vertex);
                    return;
                }
                let joined = self.path_drives_profile(self.open_paths[index].id());
                let path = &mut self.open_paths[index];
                let previous = path.segment();
                ui.push_id(path.id().clone(), |ui| match part {
                    Some(Picked::Point(Point::Arc(index))) => path.show_point(ui, index, true),
                    _ if !joined => path.show(ui),
                    _ => {
                        ui.weak("Select a vertex in the viewport to edit its coordinates.");
                    }
                });
                if path.segment() != previous {
                    self.selection[0].part = Some(Picked::Segment(path.segment()));
                    self.reset_selection_feedback();
                }
            }
            Selection::Point(_) => {}
        }
        self.solve_line_constraints();
    }

    fn selection_label(&self, item: Selection, part: Option<Picked>) -> &'static str {
        match part {
            None | Some(Picked::Whole) => match item {
                Selection::Profile(_) => "Profile selected",
                Selection::ConstructionLine(_) => "Construction line selected",
                Selection::OpenPath(_) => "Path selected",
                Selection::Point(_) => "Point selected",
            },
            Some(Picked::Point(Point::Arc(_))) => "Arc point selected",
            Some(Picked::Point(Point::Center)) => "Center selected",
            Some(Picked::Point(Point::Vertex(_))) => "Point selected",
            Some(Picked::Cutout(_)) => "Cutout selected",
            Some(Picked::CutoutPoint {
                point: Point::Arc(_),
                ..
            }) => "Cutout arc point selected",
            Some(Picked::CutoutPoint { .. }) => "Cutout vertex selected",
            Some(Picked::Segment(segment)) => {
                if match item {
                    Selection::Profile(index) => {
                        matches!(&self.profiles[index].shape, Profile::Contour(contour) if contour.segment_is_arc(segment))
                    }
                    Selection::OpenPath(index) => self.open_paths[index].is_arc(segment),
                    Selection::ConstructionLine(_) | Selection::Point(_) => false,
                } {
                    "Arc selected"
                } else {
                    "Line selected"
                }
            }
        }
    }

    fn used_profile(&self, selection: Selection, linked: impl Fn(&ObjectId) -> bool) -> bool {
        matches!(selection, Selection::Profile(index) if linked(&self.profiles[index].id))
    }

    fn reset_selection_feedback(&mut self) {
        self.removal_notice = None;
        self.lines.notice = None;
        self.point_symmetry_notice = None;
        self.offset_distance_fields = Fields::default();
        self.cancel_dimension();
    }

    fn first_selection(&self) -> Option<Selection> {
        if !self.profiles.is_empty() {
            Some(Selection::Profile(0))
        } else if !self.open_paths.is_empty() {
            Some(Selection::OpenPath(0))
        } else {
            (!self.construction_lines.is_empty())
                .then_some(Selection::ConstructionLine(0))
                .or_else(|| (!self.reference_points.is_empty()).then_some(Selection::Point(0)))
        }
    }

    pub(super) fn selected_contour(&mut self) -> Option<&mut Contour> {
        let Pick {
            item: Selection::Profile(index),
            part: Some(Picked::Segment(_)),
        } = self.primary()?
        else {
            return None;
        };
        if self.offset_driven(self.primary()?) {
            return None;
        }
        match &mut self.profiles[index].shape {
            Profile::Contour(contour) if contour.has_selected_line() => Some(contour),
            _ => None,
        }
    }

    pub(super) fn dismiss_selection(&mut self) -> bool {
        if self.selection.iter().any(|pick| pick.part.is_some()) {
            self.focus(None);
            return true;
        }
        false
    }

    pub(super) fn selection_count(&self) -> usize {
        self.selection.len()
    }

    pub(super) fn editing_dimension(&self) -> bool {
        self.viewport_dimension.needs_canvas()
    }

    pub(super) fn unapplied_dimension(&self) -> bool {
        self.viewport_dimension.changed()
    }

    pub(super) fn cancel_dimension(&mut self) -> bool {
        std::mem::take(&mut self.selecting_dimension) | self.viewport_dimension.cancel()
    }

    fn construction_points(&self) -> impl Iterator<Item = [f64; 2]> + Clone + '_ {
        self.construction_lines
            .iter()
            .flat_map(|line| line.endpoints)
    }

    pub(super) fn snap_targets(&self) -> impl Iterator<Item = snap::Target<'_>> + '_ {
        self.construction_lines
            .iter()
            .flat_map(|line| {
                snap::segment(
                    line.endpoints[0],
                    None,
                    line.endpoints[1],
                    Some((&line.id, 0)),
                )
            })
            .chain(
                self.open_paths
                    .iter()
                    .flat_map(open_path::Draft::snap_targets),
            )
            .chain(self.profiles.iter().flat_map(|profile| {
                profile
                    .source_paths
                    .is_empty()
                    .then(|| snap::profile(&profile.shape, profile.center, Some(&profile.id)))
                    .into_iter()
                    .flatten()
                    .chain(profile.cutouts.snap_targets())
            }))
            .chain(self.reference_points.iter().map(|point| snap::Target {
                point: point.coordinates.position,
                kind: snap::Kind::Point,
                midpoint: None,
            }))
    }

    pub(super) fn points(&self, include_guides: bool) -> impl Iterator<Item = [f64; 2]> + '_ {
        let guides_only = self.profiles.is_empty() && self.open_paths.is_empty();
        self.profiles
            .iter()
            .flat_map(ProfileDraft::outline)
            .chain(
                self.open_paths
                    .iter()
                    .flat_map(open_path::Draft::outlines)
                    .flatten(),
            )
            .chain(
                (include_guides || guides_only)
                    .then(|| self.construction_points())
                    .into_iter()
                    .flatten(),
            )
            .chain(
                self.reference_points
                    .iter()
                    .map(|point| point.coordinates.position),
            )
    }

    pub(super) fn canvas(
        &mut self,
        ui: &mut egui::Ui,
        view: &mut Outline,
        drawing: bool,
        join: Option<&profile_join::Session>,
        display: SketchDisplay,
        label_editor_bounds: egui::Rect,
    ) {
        let hover = self.viewport_selection(
            ui,
            view,
            !drawing && !self.editing_dimension(),
            display.points,
        );
        if display.profiles {
            let dark = theme::is_dark();
            for (index, profile) in self.profiles.iter_mut().enumerate() {
                let region = Pick::new(Selection::Profile(index), Picked::Whole);
                let selected = !drawing && self.selection.contains(&region);
                let hovered = !drawing && hover == Some(region);
                let opacity = match (dark, selected, hovered) {
                    (true, true, _) => 0.43,
                    (true, false, true) => 0.34,
                    (true, false, false) => 0.26,
                    (false, true, _) => 0.30,
                    (false, false, true) => 0.24,
                    (false, false, false) => 0.17,
                };
                let exterior = profile.outline();
                profile.fill.paint(
                    view,
                    exterior,
                    profile.cutouts.outlines(),
                    profile
                        .section_color()
                        .unwrap_or_else(|| theme::ACCENT.color())
                        .gamma_multiply(opacity),
                );
            }
        }
        self.paint_geometry(view, drawing, hover, join, display.points);
        let mut occupied = Vec::new();
        if !drawing && display.constraints {
            self.paint_diameter_relationships(view, &mut occupied);
            self.paint_line_constraints(view, &mut occupied);
            self.paint_point_midpoints(view, &mut occupied);
            self.paint_point_symmetries(view, &mut occupied);
            for profile in &self.profiles {
                if let Profile::Contour(contour) = &profile.shape {
                    contour.paint_constraints(view, |bounds| occupied.push(bounds));
                }
            }
        }
        if !drawing && (display.dimensions || self.viewport_dimension.needs_canvas()) {
            self.show_viewport_dimensions(
                ui,
                view,
                display.dimensions,
                occupied,
                label_editor_bounds,
            );
        } else if drawing || !self.selecting_dimension {
            self.cancel_dimension();
        }
        self.show_drag_notice(ui, view, hover);
    }

    fn path_hits<'a>(
        &'a self,
        view: &'a Outline,
        pointer: egui::Pos2,
    ) -> impl Iterator<Item = (usize, usize, f32)> + 'a {
        self.open_paths
            .iter()
            .enumerate()
            .filter_map(move |(index, path)| {
                let (segment, distance) = path.nearest_segment(view, pointer)?;
                Some((index, segment, distance))
            })
    }
}

fn next_number<'a>(ids: impl Iterator<Item = &'a ObjectId>, prefix: &str) -> usize {
    ids.filter_map(|id| id.as_str().strip_prefix(prefix)?.parse::<usize>().ok())
        .max()
        .and_then(|number| number.checked_add(1))
        .unwrap_or(1)
}

fn draw_outline(view: &Outline, outline: &[[f64; 2]], stroke: egui::Stroke) {
    if outline.len() >= 2 {
        view.painter.add(egui::Shape::line(
            outline.iter().map(|&point| view.project(point)).collect(),
            stroke,
        ));
    }
}

impl ProfileDraft {
    fn section_color(&self) -> Option<egui::Color32> {
        self.section.as_ref().map(super::section::link_color)
    }

    fn from_source(profile: SketchProfile, parameters: &[CadParameter]) -> Self {
        Self {
            id: profile.id.clone(),
            source_paths: profile.source_paths.clone(),
            section: profile.section.clone(),
            dimensions: Dimensions::for_profile(&profile.exterior, parameters),
            shape: Profile::from_cad(&profile.exterior),
            center: cutouts::shape_center(&profile.exterior)
                .map_or([0.; 2], |point| point.each_ref().map(CadLength::metres)),
            fields: Fields::default(),
            cutouts: cutouts::Cutouts::from_cad(&profile.cutouts),
            fill: profile_fill::Cache::default(),
            boundary_check: validity::BoundaryCheck::default(),
            original: Some(profile),
        }
    }

    fn adopt_exterior(&mut self, exterior: CadProfile, parameters: &[CadParameter]) {
        self.shape = Profile::from_cad(&exterior);
        self.center = cutouts::shape_center(&exterior)
            .map_or([0.; 2], |point| point.each_ref().map(CadLength::metres));
        self.dimensions = Dimensions::for_profile(&exterior, parameters);
        if let Some(original) = &mut self.original {
            original.exterior = exterior;
        }
    }

    fn outline(&self) -> Vec<[f64; 2]> {
        cutouts::outline(&self.shape, self.center)
    }

    fn segment_selection(&self) -> Option<(usize, usize)> {
        match &self.shape {
            Profile::Contour(contour) => Some(contour.segment_selection()),
            Profile::Polygon(polygon) => Some(polygon.vertex_selection()),
            _ => None,
        }
    }

    fn label(&self) -> String {
        self.id
            .as_str()
            .strip_prefix("profile_")
            .and_then(|number| number.parse::<usize>().ok())
            .map_or_else(
                || format!("{} · {}", self.id, self.shape.kind().label()),
                |number| format!("Profile {number} · {}", self.shape.kind().label()),
            )
    }

    fn show(
        &mut self,
        ui: &mut egui::Ui,
        part: Option<Picked>,
        topology_locked: bool,
        length_driven: bool,
        lock_cutout_order: bool,
        driven_cutouts: &[usize],
    ) {
        if let Some(Picked::CutoutPoint { index, point }) = part {
            Self::show_parameters(ui, &mut self.dimensions);
            self.cutouts
                .show_point(ui, index, point, self.dimensions.expression_parameters());
            return;
        }
        if let Some(Picked::Point(point)) = part
            && let Profile::Contour(contour) = &mut self.shape
        {
            self.fields.valid = true;
            Self::show_parameters(ui, &mut self.dimensions);
            contour.show_point(
                ui,
                self.dimensions.expression_parameters(),
                matches!(point, Point::Arc(_)),
            );
            return;
        }
        if matches!(part, Some(Picked::Cutout(_))) {
            self.cutouts.show(
                ui,
                &self.shape,
                self.center,
                lock_cutout_order,
                driven_cutouts,
            );
            return;
        }
        if !self.source_paths.is_empty() {
            ui.weak("Select a boundary curve in the viewport to edit the outline.");
            self.cutouts.show(
                ui,
                &self.shape,
                self.center,
                lock_cutout_order,
                driven_cutouts,
            );
            return;
        }
        if matches!(self.shape, Profile::Contour(_))
            && !matches!(part, Some(Picked::Segment(_) | Picked::Point(_)))
        {
            widgets::dialog::disclosure(
                ui,
                "Contour details",
                ui.id().with("exterior"),
                false,
                |ui| {
                    self.show_exterior(ui, topology_locked, length_driven);
                },
            );
        } else {
            self.show_exterior(ui, topology_locked, length_driven);
        }
        if !matches!(part, Some(Picked::Segment(_))) {
            ui.separator();
            self.cutouts.show(
                ui,
                &self.shape,
                self.center,
                lock_cutout_order,
                driven_cutouts,
            );
        }
        if !self.valid() {
            ui.colored_label(
                theme::ERROR.color(),
                "Check the profile dimensions and cutouts.",
            );
        }
    }

    fn show_exterior(&mut self, ui: &mut egui::Ui, topology_locked: bool, length_driven: bool) {
        if !matches!(self.shape, Profile::Contour(_)) {
            super::PaletteTarget::Dimensions.reveal(ui);
        }
        self.fields.valid = true;
        if matches!(self.shape, Profile::Rectangle(_) | Profile::Circle(_)) {
            show_center(ui, &mut self.fields, &mut self.center);
        }
        Self::show_parameters(ui, &mut self.dimensions);
        if !self.dimensions.show_profile(ui, &mut self.shape) {
            self.shape.show_fields(
                ui,
                &mut self.fields,
                self.dimensions.expression_parameters(),
                topology_locked,
                length_driven,
            );
        }
    }

    fn show_parameters(ui: &mut egui::Ui, dimensions: &mut Dimensions) {
        let expressions = ui.id().with("profile-parameters");
        widgets::dialog::disclosure(ui, "Parameters", expressions, false, |ui| {
            dimensions.choose_view(ui);
        });
    }

    fn valid(&self) -> bool {
        self.fields.all_valid()
            && self.dimensions.valid()
            && fits(self.center)
            && self.shape.valid()
            && self.cutouts.valid()
    }

    fn authored(&self) -> Result<SketchProfile, String> {
        let original = self.original.as_ref();
        let mut exterior = self
            .shape
            .authored(original.map(|profile| &profile.exterior))?;
        self.dimensions.apply_profile(&mut exterior);
        let original_center = original.and_then(|profile| cutouts::shape_center(&profile.exterior));
        if let CadProfile::Rectangle { center, .. } | CadProfile::Circle { center, .. } =
            &mut exterior
        {
            let [x, y] = self.center;
            *center = if let Some([before_x, before_y]) = original_center {
                [edited_length(x, before_x)?, edited_length(y, before_y)?]
            } else {
                [literal_length(x)?, literal_length(y)?]
            };
        }
        Ok(SketchProfile {
            id: self.id.clone(),
            exterior,
            cutouts: self.cutouts.authored()?,
            section: self.section.clone(),
            source_paths: self.source_paths.clone(),
        })
    }
}
