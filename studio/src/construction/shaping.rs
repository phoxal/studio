//! Small, independent edits to physical solids. A draft can never replace an
//! authored body until the exact geometry and its collider have been prepared.
mod outline;
use super::{Fields, length_display, next_solid_label, tool_panel};
use crate::{
    app::Editor,
    assets,
    preparation::Job,
    prototype::{self, Action, Axis, Combine, Direction, Outline, Plane, Product, Spec},
    source::{Assembly, Geometry, Solid, SourceDocument},
    ui::{theme, widgets},
};
use bevy_egui::egui;
use phoxal::model::identity::{ObjectId, SourceDigest};
use std::{path::PathBuf, sync::Arc, time::Duration};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shape {
    Extrude,
    Revolve,
    Combine,
    Round,
}
impl Shape {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Extrude => "Extrude",
            Self::Revolve => "Revolve",
            Self::Combine => "Combine",
            Self::Round => "Round edges",
        }
    }
    fn creating(self) -> bool {
        matches!(self, Self::Extrude | Self::Revolve)
    }
    fn allows(self, solid: &Solid) -> bool {
        self == Self::Combine || (self == Self::Round && matches!(solid.geometry, Geometry::Box(_)))
    }
}

pub(crate) fn shape_prerequisite(editor: &Editor, shape: Shape) -> Option<&'static str> {
    let document = editor.document()?;
    let component = prototype::component(&document).ok()?;
    match shape {
        Shape::Combine if component.solids.len() < 2 => {
            Some("Add two overlapping solids to combine them.")
        }
        Shape::Round if !component.solids.iter().any(|s| shape.allows(s)) => {
            Some("Add a box to round its edges.")
        }
        _ => None,
    }
}

pub(crate) fn shaping_active(editor: &Editor) -> bool {
    editor.construction.shaping.is_some()
}

pub(crate) fn shape_preview(editor: &Editor) -> Option<&Product> {
    let task = editor.construction.shaping.as_ref()?;
    (editor.active.as_ref() == Some(&task.owner) && editor.document()?.digest() == task.revision)
        .then_some(task.preview.as_ref()?)
}

/// Frame the result when one exists. If combining fails, show the target and
/// tool together so the person can see the gap or overlap that caused it.
pub(crate) fn shape_targets(editor: &Editor) -> Option<(&ObjectId, Option<&ObjectId>)> {
    let task = editor.construction.shaping.as_ref()?;
    if let Some(product) = shape_preview(editor) {
        return Some((&product.solid.id, None));
    }
    (!task.form.shape.creating()).then_some((&task.form.solid, task.form.tool.as_ref()))
}

pub(crate) fn begin_shape(editor: &mut Editor, shape: Shape) {
    if !editor.editable() || editor.navigation_has_edit() {
        return;
    }
    if let Some(reason) = shape_prerequisite(editor, shape) {
        editor.fail(reason.into());
        return;
    }
    let (Some(document), Some(owner)) = (editor.document(), editor.active.clone()) else {
        return;
    };
    let Ok(component) = prototype::component(&document) else {
        return;
    };
    editor.cancel_viewport_command();
    super::cancel(editor);
    let mut candidates = component
        .solids
        .iter()
        .filter(|solid| shape.allows(solid))
        .collect::<Vec<_>>();
    candidates.sort_by_key(|s| {
        (
            !super::selected(editor, &s.id),
            !matches!(&component.primary, Some(crate::source::Primary::Body(id)) if id == &s.id),
            editor.selected() != Some(&s.id),
        )
    });
    // A freshly created cutter is selected. Keep the chosen pair, but never
    // suggest consuming its primary or connected body if swapping would work.
    if shape == Shape::Combine
        && let [target, tool, ..] = candidates.as_slice()
        && !document.removal_dependencies(&tool.id).is_empty()
        && document.removal_dependencies(&target.id).is_empty()
    {
        candidates.swap(0, 1);
    }
    let mut form = Form::new(shape);
    if let Some(solid) = candidates.first() {
        form.solid = solid.id.clone();
        if let Geometry::Box(extents) = solid.geometry
            && shape == Shape::Round
        {
            form.radius = extents.into_iter().fold(f64::INFINITY, f64::min) / 10.;
        }
    }
    if let Some(solid) = candidates.get(1) {
        form.tool = Some(solid.id.clone());
    }
    editor.construction.shaping = Some(Task {
        owner,
        revision: document.digest(),
        form,
        requested: None,
        pending: None,
        preview: None,
        error: None,
    });
    editor.revision = editor.revision.wrapping_add(1);
}

pub(super) struct Task {
    owner: PathBuf,
    revision: SourceDigest,
    form: Form,
    requested: Option<Spec>,
    pending: Option<Job<Product>>,
    pub(super) preview: Option<Product>,
    error: Option<String>,
}
impl Task {
    pub(super) fn title(&self) -> &'static str {
        self.form.shape.title()
    }
    fn invalidate(&mut self, editor: &mut Editor) {
        self.pending = None;
        self.requested = None;
        self.error = None;
        if self.preview.take().is_some() {
            editor.revision = editor.revision.wrapping_add(1);
        }
    }
    fn update(
        &mut self,
        editor: &mut Editor,
        document: &Arc<SourceDocument>,
        component: &Assembly,
    ) {
        if !self.form.fields.valid {
            self.invalidate(editor);
            return;
        }
        let spec = self.form.spec(document, component);
        if self.requested.as_ref() != Some(&spec) {
            self.invalidate(editor);
            let mut assets = assets::Prepared::new();
            for solid in spec
                .inputs(component)
                .filter(|s| s.geometry.requires_preparation())
            {
                let Some(key) = assets::key(&self.owner, &solid.geometry) else {
                    self.error = Some(format!(
                        "The mesh for {} is missing. Restore the GLB and try again.",
                        document.object_name(&solid.id)
                    ));
                    return;
                };
                let Some(asset) = editor.assets.ready.get(&key) else {
                    self.error = Some(format!(
                        "The mesh for {} is unavailable. Check the import in Problems.",
                        document.object_name(&solid.id)
                    ));
                    return;
                };
                assets.insert(key, asset.clone());
            }
            self.requested = Some(spec.clone());
            let owner = self.owner.clone();
            let document = document.clone();
            self.pending = Some(Job::spawn(move |cancel| {
                spec.prepare(&owner, &document, &assets, &cancel)
            }));
        }
        if let Some(result) = self.pending.as_mut().and_then(Job::poll) {
            self.pending = None;
            match result {
                Ok(product) => {
                    self.preview = Some(product);
                    editor.revision = editor.revision.wrapping_add(1);
                }
                Err(problem) => self.error = Some(problem),
            }
        }
    }
    fn apply(&self, editor: &mut Editor) -> Result<(), String> {
        let product = self.preview.as_ref().ok_or("Wait for a valid preview.")?;
        if editor.active.as_ref() != Some(&self.owner)
            || editor
                .document()
                .is_none_or(|doc| doc.digest() != product.revision)
        {
            return Err("The component changed. Reopen this tool to preview your edit.".into());
        }
        product.check_inputs()?;
        if let Some((key, asset)) = &product.asset {
            super::publish_asset(editor, &self.owner, &key.path, &asset.source)?;
        }
        editor.apply(&product.edits)?;
        if let Some((_, asset)) = &product.asset
            && let Some(key) = assets::key(&self.owner, &product.solid.geometry)
        {
            editor.assets.ready.insert(key, asset.clone());
        }
        crate::workbench::spatial::select_only(editor);
        editor.construction.clear_selection();
        editor.select(product.solid.id.clone());
        Ok(())
    }
}

pub(super) fn show(root: &mut egui::Ui, editor: &mut Editor) {
    let Some(mut task) = editor.construction.shaping.take() else {
        return;
    };
    let Some(document) = editor.document() else {
        return;
    };
    let Ok(component) = prototype::component(&document) else {
        return;
    };
    if editor.active.as_ref() != Some(&task.owner) || document.digest() != task.revision {
        editor.revision = editor.revision.wrapping_add(1);
        editor.fail("The component changed. The shape preview was discarded.".into());
        return;
    }
    let had_feedback = (task.preview.is_some(), task.error.is_some());
    let title = task.title();
    let actions = tool_panel::panel(root, title, tool_panel::Context::None, title, |ui| {
        tool_panel::body(ui, |ui| {
            task.form.controls(ui, editor, &document, component);
            task.update(editor, &document, component);
            if let Some(message) = &task.error {
                ui.colored_label(theme::ERROR.color(), message);
            } else if let Some(product) = &task.preview {
                if product.solid.manual_mass_review {
                    ui.colored_label(
                        theme::WARNING.color(),
                        "Review the manual mass and inertia after applying this change.",
                    );
                } else {
                    let (unit, scale) = crate::ui::quantity::preferred(ui.ctx(), "g", 0.001);
                    ui.weak(format!(
                        "Estimated mass · {} {unit}",
                        crate::ui::quantity::compact_trimmed(
                            product.mass_kg / scale,
                            if unit == "g" { 2 } else { 5 }
                        )
                    ));
                }
            } else if task.pending.is_some() {
                ui.weak("Preparing preview…");
                ui.ctx().request_repaint_after(Duration::from_millis(32));
            }
        });
        tool_panel::actions_with_progress(
            ui,
            task.form.confirmation(),
            task.preview.is_some() && task.error.is_none(),
            "Cancel",
            task.pending
                .as_ref()
                .map(|_| "Checking the shape and its contacts."),
        )
    });
    if actions.cancel {
        editor.revision = editor.revision.wrapping_add(1);
        return;
    }
    if actions.accept {
        match task.apply(editor) {
            Ok(()) => return,
            Err(error) => {
                task.preview = None;
                task.error = Some(error);
                editor.revision = editor.revision.wrapping_add(1);
            }
        }
    }
    let reveal =
        (task.preview.is_some() && !had_feedback.0) || (task.error.is_some() && !had_feedback.1);
    editor.construction.shaping = Some(task);
    if reveal {
        let panel = root
            .data(|d| d.get_temp(egui::Id::new(tool_panel::PANEL_RECT)))
            .unwrap_or(egui::Rect::NOTHING);
        crate::viewport::frame_shape(editor, panel, false);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Profile {
    Rectangle,
    Circle,
    Ramp,
    Polygon,
}

struct Form {
    shape: Shape,
    solid: ObjectId,
    tool: Option<ObjectId>,
    mode: Combine,
    profile: Profile,
    plane: Plane,
    direction: Direction,
    axis: Axis,
    width: f64,
    height: f64,
    radius: f64,
    depth: f64,
    offset: f64,
    angle: f64,
    outline: outline::Drawing,
    fields: Fields,
}
impl Form {
    fn new(shape: Shape) -> Self {
        let turning = shape == Shape::Revolve;
        Self {
            shape,
            solid: super::id("solid"),
            tool: None,
            mode: Combine::Merge,
            profile: Profile::Rectangle,
            plane: Plane::Xy,
            direction: Direction::Forward,
            axis: Axis::Z,
            width: if turning { 0.02 } else { 0.12 },
            height: if turning { 0.012 } else { 0.06 },
            radius: if turning { 0.01 } else { 0.03 },
            depth: 0.02,
            offset: 0.03,
            angle: 360.,
            outline: outline::Drawing::new(turning),
            fields: Fields::default(),
        }
    }
    fn confirmation(&self) -> &'static str {
        match self.shape {
            Shape::Combine => match self.mode {
                Combine::Merge => "Merge solids",
                Combine::Cut => "Apply cut",
                Combine::Intersect => "Intersect solids",
            },
            Shape::Round => "Apply radius",
            _ => "Create solid",
        }
    }
    fn spec(&self, document: &SourceDocument, component: &Assembly) -> Spec {
        let profile = || match self.profile {
            Profile::Rectangle => Outline::Rectangle {
                width_m: self.width,
                height_m: self.height,
            },
            Profile::Circle => Outline::Circle {
                radius_m: self.radius,
            },
            Profile::Ramp => Outline::Polygon {
                points_m: vec![
                    [-self.width / 2., 0.],
                    [self.width / 2., 0.],
                    [self.width / 2., self.height],
                ],
            },
            Profile::Polygon => Outline::Polygon {
                points_m: self.outline.points.clone(),
            },
        };
        let action = match self.shape {
            Shape::Extrude => Action::Extrude {
                profile: profile(),
                plane: self.plane,
                distance_m: self.depth,
                direction: self.direction,
            },
            Shape::Revolve => Action::Revolve {
                profile: profile(),
                axis: self.axis,
                offset_m: self.offset,
                angle_deg: self.angle,
            },
            Shape::Round => Action::RoundEdges {
                radius_m: self.radius,
            },
            Shape::Combine => Action::Combine {
                tool: self
                    .tool
                    .as_ref()
                    .map(ToString::to_string)
                    .unwrap_or_default(),
                mode: self.mode,
            },
        };
        let preferred = match (self.shape, self.profile) {
            (Shape::Revolve, _) => "Revolution",
            (_, Profile::Ramp) => "Ramp",
            _ => "Extrusion",
        };
        Spec {
            solid: self.solid.to_string(),
            name: self
                .shape
                .creating()
                .then(|| next_solid_label(document, &component.solids, Some(preferred))),
            position_m: None,
            action,
        }
    }
}

fn choice<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut T,
    options: &[(T, &str)],
) {
    let selected = options
        .iter()
        .find(|(v, _)| v == value)
        .map_or("Choose", |(_, label)| *label);
    widgets::form::stacked_choice(ui, label, label, selected, |ui| {
        for &(option, name) in options {
            widgets::form::menu_choice(ui, value, option, name);
        }
    });
}

fn solid_choice(
    ui: &mut egui::Ui,
    document: &SourceDocument,
    component: &Assembly,
    label: &str,
    value: &mut ObjectId,
    shape: Shape,
) {
    let caption = ui.label(label);
    widgets::form::wrapping_combo(ui, label, &document.object_name(value), |ui| {
        for solid in component.solids.iter().filter(|solid| shape.allows(solid)) {
            let name = document.object_name(&solid.id);
            widgets::form::menu_choice(ui, value, solid.id.clone(), &name);
        }
    })
    .labelled_by(caption.id);
}

impl Form {
    fn controls(
        &mut self,
        ui: &mut egui::Ui,
        editor: &Editor,
        document: &SourceDocument,
        component: &Assembly,
    ) {
        self.fields.valid = true;
        let display = length_display(editor);
        if !self.shape.creating() {
            if self.shape == Shape::Round {
                let previous = self.solid.clone();
                solid_choice(ui, document, component, "Box", &mut self.solid, self.shape);
                let Some(shortest) = component.solids.iter().find_map(|s| match s.geometry {
                    Geometry::Box(dimensions) if s.id == self.solid => {
                        Some(dimensions.into_iter().fold(f64::INFINITY, f64::min))
                    }
                    _ => None,
                }) else {
                    self.fields.valid = false;
                    return;
                };
                if self.solid != previous {
                    self.radius = shortest / 10.;
                    self.fields = Fields {
                        valid: true,
                        ..Fields::default()
                    };
                }
                self.radius = self.fields.number_with_spec(
                    ui,
                    "round",
                    "Edge radius",
                    self.radius,
                    display,
                    |spec| {
                        spec.hard_range = Some(f64::from_bits(1)..=f64::MAX);
                    },
                );
                let limit = crate::ui::quantity::display_length(ui.ctx(), shortest / 2.);
                if self.radius >= shortest / 2. {
                    self.fields.valid = false;
                    ui.colored_label(
                        theme::ERROR.color(),
                        format!("Use a radius below {limit} for this box."),
                    );
                } else {
                    ui.weak(format!(
                        "Use less than {limit}. This rounds all 12 edges and creates a mesh."
                    ));
                }
            } else {
                self.combine(ui, document, component);
            }
            return;
        }
        let was = self.profile;
        let options = &[
            (Profile::Rectangle, "Rectangle"),
            (Profile::Circle, "Circle"),
            (Profile::Polygon, "Polygon"),
            (Profile::Ramp, "Ramp"),
        ];
        let count = if self.shape == Shape::Extrude { 4 } else { 3 };
        choice(ui, "Profile", &mut self.profile, &options[..count]);
        if was != self.profile {
            self.fields = Fields {
                valid: true,
                ..Fields::default()
            };
            if self.profile == Profile::Ramp {
                self.plane = Plane::Xz;
                self.direction = Direction::Symmetric;
            }
        }
        match self.profile {
            Profile::Circle => {
                self.radius =
                    self.fields
                        .number(ui, "profile-radius", "Radius", self.radius, display, true)
            }
            Profile::Rectangle | Profile::Ramp => {
                let labels = if self.profile == Profile::Ramp {
                    ["Run", "Rise"]
                } else {
                    ["Width", "Height"]
                };
                ui.columns(2, |cols| {
                    self.width = self.fields.number(
                        &mut cols[0],
                        "profile-width",
                        labels[0],
                        self.width,
                        display,
                        true,
                    );
                    self.height = self.fields.number(
                        &mut cols[1],
                        "profile-height",
                        labels[1],
                        self.height,
                        display,
                        true,
                    );
                });
            }
            Profile::Polygon => {
                if !self.outline.show(ui, display) {
                    self.fields.valid = false;
                }
            }
        }
        if self.shape == Shape::Extrude {
            ui.columns(2, |cols| {
                choice(
                    &mut cols[0],
                    "Plane",
                    &mut self.plane,
                    &[(Plane::Xy, "XY"), (Plane::Xz, "XZ"), (Plane::Yz, "YZ")],
                );
                self.depth = self.fields.number(
                    &mut cols[1],
                    "distance",
                    "Depth",
                    self.depth,
                    display,
                    true,
                );
            });
            let (forward, reverse) = match self.plane {
                Plane::Xy => ("Forward (+Z)", "Reverse (−Z)"),
                Plane::Xz => ("Forward (−Y)", "Reverse (+Y)"),
                Plane::Yz => ("Forward (+X)", "Reverse (−X)"),
            };
            choice(
                ui,
                "Direction",
                &mut self.direction,
                &[
                    (Direction::Forward, forward),
                    (Direction::Reverse, reverse),
                    (Direction::Symmetric, "Symmetric"),
                ],
            );
            if self.direction == Direction::Symmetric {
                ui.weak("Half the depth on each side of the plane.");
            }
        } else {
            ui.columns(2, |cols| {
                choice(
                    &mut cols[0],
                    "Axis",
                    &mut self.axis,
                    &[(Axis::X, "X"), (Axis::Y, "Y"), (Axis::Z, "Z")],
                );
                self.angle = self.fields.number_with_spec(
                    &mut cols[1],
                    "angle",
                    "Angle",
                    self.angle,
                    ("deg", 1.),
                    |spec| {
                        let turn = if spec.unit == "rad" {
                            std::f64::consts::TAU
                        } else {
                            360.
                        };
                        spec.hard_range = Some(f64::MIN_POSITIVE..=turn);
                    },
                );
            });
            self.offset = self.fields.number(
                ui,
                "radial-offset",
                "Offset from axis",
                self.offset,
                display,
                false,
            );
            ui.weak("Offset moves the profile away from the axis.");
        }
    }

    fn combine(&mut self, ui: &mut egui::Ui, document: &SourceDocument, component: &Assembly) {
        choice(
            ui,
            "Operation",
            &mut self.mode,
            &[
                (Combine::Merge, "Merge"),
                (Combine::Cut, "Cut"),
                (Combine::Intersect, "Intersect"),
            ],
        );
        let Some(tool) = self.tool.as_mut() else {
            self.fields.valid = false;
            return;
        };
        let previous = self.solid.clone();
        solid_choice(ui, document, component, "Keep", &mut self.solid, self.shape);
        if *tool == self.solid {
            *tool = previous;
        }
        let previous = tool.clone();
        let other = match self.mode {
            Combine::Merge => "Merge into it",
            Combine::Cut => "Cut with",
            Combine::Intersect => "Intersect with",
        };
        solid_choice(ui, document, component, other, tool, self.shape);
        if *tool == self.solid {
            self.solid = previous;
        }
        if widgets::button::action(ui, "Swap solids", widgets::Action::Ordinary, true).clicked() {
            std::mem::swap(tool, &mut self.solid);
        }
        let name = document.object_name(tool);
        let description = match self.mode {
            Combine::Merge => "Join the two volumes.",
            Combine::Cut => "Remove the overlapping volume.",
            Combine::Intersect => "Keep only the overlapping volume.",
        };
        ui.weak(format!(
            "{description} Applying removes “{name}” as a separate solid."
        ));
    }
}

#[cfg(test)]
mod tests;
