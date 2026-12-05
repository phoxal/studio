//! A Component-owned plane with independently editable, stable closed profiles.

mod coincident;
mod dimensions;
mod drag;
mod equal_diameters;
mod line_constraints;
mod profile_fill;
mod regions;
mod removal;
mod selection;
mod validity;
pub(super) use coincident::Coincident;
use phoxal_geometry::sketch::Boundary;
use selection::{Pick, Picked, Selection};

use super::{
    Contour, Dimensions, Fields, Profile, annotation, construction_line, cutouts, drawing,
    edited_length, egui, literal_length, open_path,
    profile_fields::{Outline, Point, PointDrag, fits, outline_distance_sq},
    profile_join, show_center, snap, theme, trim, widgets,
};
use crate::source::{
    CadLength, CadParameter, CadProfile, CadSketchPlane, ComponentSketch, SketchPath,
    SketchPathSegment, SketchProfile,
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
    construction_lines: Vec<construction_line::Draft>,
    open_paths: Vec<open_path::Draft>,
    equal_diameters: Vec<[equal_diameters::Circle; 2]>,
    lines: Box<line_constraints::Relationships>,
    selection: Vec<Pick>,
    point_drag: Option<PointDrag<Pick>>,
    drag_notice: Option<String>,
    viewport_dimension: annotation::Interaction,
    pub(super) region_notice: Option<regions::Notice>,
    removal_notice: Option<&'static str>,
    next_profile: usize,
    next_line: usize,
    next_path: usize,
    parameters: Vec<CadParameter>,
}

struct ProfileDraft {
    id: ObjectId,
    original: Option<SketchProfile>,
    shape: Profile,
    center: [f64; 2],
    fields: Fields,
    dimensions: Dimensions,
    cutouts: cutouts::Cutouts,
    fill: profile_fill::Cache,
    boundary_check: validity::BoundaryCheck,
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
            construction_lines: Vec::new(),
            open_paths: Vec::new(),
            equal_diameters: Vec::new(),
            lines: Box::default(),
            selection: Vec::new(),
            point_drag: None,
            drag_notice: None,
            viewport_dimension: annotation::Interaction::default(),
            removal_notice: None,
            region_notice: None,
            next_profile: 1,
            next_line: 1,
            next_path: 1,
            parameters: parameters.to_vec(),
        }
    }

    pub(super) fn from_source(sketch: &ComponentSketch, parameters: &[CadParameter]) -> Self {
        let mut draft = Self {
            offset: sketch.offset.metres(),
            original_offset: sketch.offset.clone(),
            original: Some(sketch.clone()),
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
        draft
    }

    pub(super) fn id(&self) -> &ObjectId {
        &self.id
    }

    pub(super) fn counts(&self) -> [usize; 3] {
        [
            self.profiles.len(),
            self.open_paths.len(),
            self.construction_lines.len(),
        ]
    }

    pub(super) fn is_empty(&self) -> bool {
        self.profiles.is_empty() && self.construction_lines.is_empty() && self.open_paths.is_empty()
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

    pub(super) fn start_join(&self) -> profile_join::Session {
        let mut session = profile_join::Session::default();
        if let Some(Selection::OpenPath(index)) = self.selected_item()
            && !self.uses_line_constraint(self.open_paths[index].id())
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
            let locked = self.uses_line_constraint(path.id());
            if ui
                .add_enabled(!locked, egui::Checkbox::new(&mut selected, path.label()))
                .on_disabled_hover_text("Remove line relationships before joining this path.")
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
                *distance <= 64. && !self.uses_line_constraint(self.open_paths[*index].id())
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
        // Create the profile before removing any of its inputs.
        self.accept(drawing::Output::Profile {
            shape: Profile::Contour(Contour::from_cad(&contour)),
            center: [0.; 2],
        })?;
        for index in selected.into_iter().rev() {
            self.open_paths.remove(index);
        }
        Ok(())
    }

    pub(super) fn can_trim(&self) -> bool {
        !(self.profiles.is_empty() && self.open_paths.is_empty()) && self.valid()
    }

    pub(super) fn start_trim(&self, linked: impl Fn(&ObjectId) -> bool) -> trim::Session {
        let mut session = trim::Session::with_paths(self.open_paths.len());
        for (index, path) in self.open_paths.iter().enumerate() {
            if !self.uses_line_constraint(path.id())
                && let Ok(path) = path.authored()
            {
                session.open_path(index, path);
            }
        }
        for (index, profile) in self.profiles.iter().enumerate() {
            if let Ok(profile) = profile.authored() {
                session.profile(index, profile, |id| {
                    linked(id) || self.uses_line_constraint(id)
                });
            }
        }
        for line in &self.construction_lines {
            session.guide(line.endpoints);
        }
        session
    }

    pub(super) fn apply_trim(&mut self, edit: trim::Edit) {
        self.region_notice = None;
        let mut remaining = edit.remaining.into_iter();
        match edit.target {
            trim::Target::OpenPath(index) => {
                if let Some(first) = remaining.next() {
                    let id = self.open_paths[index].id().clone();
                    self.open_paths[index] = open_path::Draft::from_source(SketchPath {
                        id,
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
        }
    }

    pub(super) fn accept(&mut self, drawn: drawing::Output) -> Result<(), String> {
        let (shape, center) = match drawn {
            drawing::Output::Profile { shape, center } => (shape, center),
            drawing::Output::ConstructionLine { start, end } => {
                return self.add_line(start, end);
            }
            drawing::Output::OpenPath { start, segments } => {
                return self.add_path(start, segments);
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
        let profile = SketchProfile {
            id: self.allocate_profile_id(),
            exterior: profile.exterior,
            cutouts: profile.cutouts,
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
            equal_diameters: self.authored_diameters(),
            line_constraints: self.lines.constraints.clone(),
        })
    }

    pub(super) fn unchanged(&self, sketch: &ComponentSketch) -> bool {
        self.original.as_ref() == Some(sketch)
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

        if let Some(label) = self.selection_label(item, part) {
            ui.label(egui::RichText::new(label).strong());
        }
        if selecting && self.show_region_actions(ui, item, part, &linked) {
            return;
        }
        self.show_line_constraints(ui, selecting);

        let action = match (item, part) {
            (_, Some(Picked::Point(_) | Picked::Cutout(_) | Picked::CutoutPoint { .. })) => None,
            (Selection::Profile(_), Some(Picked::Segment(_))) => Some("Open at Selected Edge"),
            (Selection::Profile(_), _) => Some("Remove Profile"),
            (Selection::ConstructionLine(_), _) => Some("Remove Line"),
            (Selection::OpenPath(_), Some(Picked::Segment(_))) => Some("Remove Segment"),
            (Selection::OpenPath(_), _) => Some("Remove Path"),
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
        ui.add_space(6.);
        match item {
            Selection::Profile(index) => {
                self.show_diameter_relationship(ui, selecting);
                let topology_locked = self.uses_line_constraint(&self.profiles[index].id);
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
                let profile = &mut self.profiles[index];
                let previous = profile.segment_selection();
                let cutouts = profile.cutouts.len();
                ui.push_id(profile.id.clone(), |ui| {
                    profile.show(ui, part, topology_locked, length_driven)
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
                let path = &mut self.open_paths[index];
                let previous = path.segment();
                ui.push_id(path.id().clone(), |ui| match part {
                    Some(Picked::Point(Point::Vertex(index))) => path.show_point(ui, index, false),
                    Some(Picked::Point(Point::Arc(index))) => path.show_point(ui, index, true),
                    _ => path.show(ui),
                });
                if path.segment() != previous {
                    self.selection[0].part = Some(Picked::Segment(path.segment()));
                    self.reset_selection_feedback();
                }
            }
        }
        self.solve_line_constraints();
    }

    fn selection_label(&self, item: Selection, part: Option<Picked>) -> Option<&'static str> {
        match part {
            Some(Picked::Whole) if matches!(item, Selection::Profile(_)) => {
                Some("Profile selected")
            }
            Some(Picked::Point(Point::Arc(_))) => Some("Arc point selected"),
            Some(Picked::Point(Point::Center)) => Some("Center selected"),
            Some(Picked::Point(Point::Vertex(_))) => Some("Point selected"),
            Some(Picked::Cutout(_)) => Some("Cutout selected"),
            Some(Picked::CutoutPoint {
                point: Point::Arc(_),
                ..
            }) => Some("Cutout arc point selected"),
            Some(Picked::CutoutPoint { .. }) => Some("Cutout vertex selected"),
            Some(Picked::Segment(segment)) => Some(
                if match item {
                    Selection::Profile(index) => {
                        matches!(&self.profiles[index].shape, Profile::Contour(contour) if contour.segment_is_arc(segment))
                    }
                    Selection::OpenPath(index) => self.open_paths[index].is_arc(segment),
                    Selection::ConstructionLine(_) => false,
                } {
                    "Arc selected"
                } else {
                    "Line selected"
                },
            ),
            _ => None,
        }
    }

    fn used_profile(&self, selection: Selection, linked: impl Fn(&ObjectId) -> bool) -> bool {
        matches!(selection, Selection::Profile(index) if linked(&self.profiles[index].id))
    }

    fn reset_selection_feedback(&mut self) {
        self.removal_notice = None;
        self.lines.notice = None;
        self.cancel_dimension();
    }

    fn first_selection(&self) -> Option<Selection> {
        if !self.profiles.is_empty() {
            Some(Selection::Profile(0))
        } else if !self.open_paths.is_empty() {
            Some(Selection::OpenPath(0))
        } else {
            (!self.construction_lines.is_empty()).then_some(Selection::ConstructionLine(0))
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
        self.viewport_dimension.active()
    }

    pub(super) fn unapplied_dimension(&self) -> bool {
        self.viewport_dimension.changed()
    }

    pub(super) fn cancel_dimension(&mut self) -> bool {
        self.viewport_dimension.cancel()
    }

    fn construction_points(&self) -> impl Iterator<Item = [f64; 2]> + Clone + '_ {
        self.construction_lines
            .iter()
            .flat_map(|line| line.endpoints)
    }

    pub(super) fn snap_targets(&self) -> impl Iterator<Item = snap::Target> + '_ {
        self.construction_lines
            .iter()
            .flat_map(|line| snap::segment(line.endpoints[0], None, line.endpoints[1]))
            .chain(
                self.open_paths
                    .iter()
                    .flat_map(open_path::Draft::snap_targets),
            )
            .chain(self.profiles.iter().flat_map(|profile| {
                snap::profile(&profile.shape, profile.center)
                    .into_iter()
                    .chain(profile.cutouts.snap_targets())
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
        let hover = self.viewport_selection(ui, view, !drawing && !self.editing_dimension());
        if display.profiles {
            for profile in &mut self.profiles {
                let exterior = profile.outline();
                profile
                    .fill
                    .paint(view, exterior, profile.cutouts.outlines());
            }
        }
        self.paint_geometry(view, drawing, hover, join);
        let mut occupied = Vec::new();
        if !drawing && display.constraints {
            self.paint_diameter_relationships(view, &mut occupied);
            self.paint_line_constraints(view, &mut occupied);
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
        } else {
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
    fn from_source(profile: SketchProfile, parameters: &[CadParameter]) -> Self {
        Self {
            id: profile.id.clone(),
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
            self.cutouts.show(ui, &self.shape, self.center);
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
            self.cutouts.show(ui, &self.shape, self.center);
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
        })
    }
}
