//! Persistent dimensions and exact input anchored to the Sketch viewport.

mod layout;
pub(super) use layout::Geometry;

use super::{
    Profile, egui, profile_fields::Outline, sketch_length_precision, sketch_length_spec, theme,
    valid_dimension, widgets,
};
use crate::ui::{icons::Icon, quantity};
use phoxal::model::identity::ObjectId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Kind {
    Line(usize),
    Arc(usize),
    Width,
    Height,
    Diameter,
    Offset,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Line(_) => "Line length",
            Self::Arc(_) => "Arc radius",
            Self::Width => "Width",
            Self::Height => "Height",
            Self::Diameter => "Diameter",
            Self::Offset => "Offset distance",
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Self::Arc(_) => "R ",
            Self::Diameter => "Ø ",
            Self::Offset => "Offset ",
            _ => "",
        }
    }

    pub(super) fn size_index(self) -> Option<usize> {
        match self {
            Self::Width | Self::Diameter => Some(0),
            Self::Height => Some(1),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Role {
    Driving,
    Measured,
}

impl Role {
    fn description(self) -> &'static str {
        match self {
            Self::Driving => "Driving dimension",
            Self::Measured => "Measured from geometry",
        }
    }
}

pub(super) struct Measurement {
    pub(super) kind: Kind,
    pub(super) metres: f64,
    pub(super) geometry: Geometry,
    pub(super) role: Role,
    pub(super) unavailable: Option<String>,
}

impl Measurement {
    pub(super) fn curve(
        view: &Outline,
        segment: usize,
        [start, end]: [[f64; 2]; 2],
        through: Option<[f64; 2]>,
        unavailable: Option<String>,
    ) -> Option<Self> {
        let (kind, geometry, metres) = if let Some(through) = through {
            let arc = phoxal_geometry::sketch::Arc::from_points(start, through, end).ok()?;
            (
                Kind::Arc(segment),
                Geometry::Radial {
                    center: view.project(arc.center.to_array()),
                    rims: [0.5, 0.18, 0.82, 0.96].map(|fraction| view.project(arc.point(fraction))),
                    diameter: false,
                },
                arc.radius,
            )
        } else {
            let [x, y] = [end[0] - start[0], end[1] - start[1]];
            (
                Kind::Line(segment),
                Geometry::line([view.project(start), view.project(end)]),
                x.hypot(y),
            )
        };
        (metres > 0. && metres.is_finite()).then_some(Self {
            kind,
            geometry,
            metres,
            role: Role::Measured,
            unavailable,
        })
    }
}

pub(super) fn profile(
    shape: &Profile,
    [x, y]: [f64; 2],
    view: &Outline,
    unavailable: impl Fn(usize) -> Option<String>,
) -> Vec<Measurement> {
    let driving = |kind, metres, geometry, index| Measurement {
        kind,
        metres,
        geometry,
        role: Role::Driving,
        unavailable: unavailable(index),
    };
    match shape {
        Profile::Rectangle([width, height]) => {
            let [left, right] = [x - width * 0.5, x + width * 0.5];
            let [bottom, top] = [y - height * 0.5, y + height * 0.5];
            let [upper_left, upper_right, lower_left] =
                [[left, top], [right, top], [left, bottom]].map(|point| view.project(point));
            vec![
                driving(
                    Kind::Width,
                    *width,
                    Geometry::line([upper_left, upper_right]),
                    0,
                ),
                driving(
                    Kind::Height,
                    *height,
                    Geometry::line([lower_left, upper_left]),
                    1,
                ),
            ]
        }
        Profile::Circle(diameter) => {
            let center = view.project([x, y]);
            let radius = view.project([x + diameter * 0.5, y]).distance(center);
            vec![driving(
                Kind::Diameter,
                *diameter,
                Geometry::diameter(center, radius),
                0,
            )]
        }
        Profile::Polygon(polygon) => polygon
            .outline()
            .windows(2)
            .enumerate()
            .filter_map(|(index, edge)| {
                Measurement::curve(
                    view,
                    index,
                    [edge[0], edge[1]],
                    None,
                    Some("Edit the polygon vertices to change this measurement.".into()),
                )
            })
            .collect(),
        Profile::Contour(contour) => contour.viewport_dimensions(view),
    }
}

pub(super) fn driving_length(shape: &mut Profile, kind: Kind) -> Option<(usize, &mut f64)> {
    let slot = kind.size_index()?;
    let value = match (shape, kind) {
        (Profile::Rectangle(size), Kind::Width | Kind::Height) => &mut size[slot],
        (Profile::Circle(diameter), Kind::Diameter) => diameter,
        _ => return None,
    };
    Some((slot, value))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Target {
    pub(super) owner: ObjectId,
    pub(super) cutout: Option<usize>,
    pub(super) kind: Kind,
}

pub(super) struct Entry {
    pub(super) target: Target,
    pub(super) measurement: Measurement,
    pub(super) selected: bool,
}

impl Entry {
    pub(super) fn group(
        owner: &ObjectId,
        cutout: Option<usize>,
        dimensions: impl IntoIterator<Item = Measurement>,
        selected: impl Fn(Kind) -> bool,
    ) -> impl Iterator<Item = Self> {
        dimensions.into_iter().map(move |measurement| Self {
            target: Target {
                owner: owner.clone(),
                cutout,
                kind: measurement.kind,
            },
            selected: selected(measurement.kind),
            measurement,
        })
    }
}

#[derive(Default)]
pub(super) struct Interaction {
    edit: Option<Edit>,
    requested: bool,
}

struct Edit {
    target: Target,
    initial_metres: f64,
    initial: String,
    text: String,
    focus: bool,
    error: Option<String>,
}

impl Interaction {
    pub(super) fn active(&self) -> bool {
        self.edit.is_some()
    }

    pub(super) fn needs_canvas(&self) -> bool {
        self.active() || self.requested
    }

    pub(super) fn changed(&self) -> bool {
        self.edit
            .as_ref()
            .is_some_and(|edit| edit.text != edit.initial)
    }

    pub(super) fn request(&mut self) {
        self.requested = true;
    }

    pub(super) fn cancel(&mut self) -> bool {
        let requested = std::mem::take(&mut self.requested);
        self.edit.take().is_some() || requested
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        (painter, mut occupied, edit_bounds): (&egui::Painter, Vec<egui::Rect>, egui::Rect),
        entries: &mut [Entry],
        show_dimensions: bool,
        selection_active: bool,
        mut apply: impl FnMut(&Target, f64, &egui::Context) -> Result<(), String>,
    ) {
        let bounds = painter.clip_rect();
        let edit_bounds = edit_bounds.intersect(bounds);
        let (unit, factor) = quantity::preferred(ui.ctx(), "m", 1.);
        let requested = std::mem::take(&mut self.requested);
        let mut edit = self.edit.take().filter(|edit| {
            entries.iter().any(|entry| {
                entry.target == edit.target && entry.measurement.metres == edit.initial_metres
            })
        });
        if ui.is_enabled()
            && requested
            && edit.is_none()
            && let Some(entry) = entries
                .iter()
                .find(|entry| entry.selected && entry.measurement.unavailable.is_none())
        {
            edit = Some(Edit::new(entry, ui.ctx(), unit));
        }
        entries.sort_by_key(|entry| {
            (
                !edit
                    .as_ref()
                    .is_some_and(|edit| entry.target == edit.target),
                !entry.selected,
                entry.measurement.role != Role::Driving,
            )
        });
        let circles = entries
            .iter()
            .filter_map(|entry| entry.measurement.geometry.circular_bounds())
            .collect::<Vec<_>>();
        let obstacles = [circles.as_slice(), occupied.as_slice()].concat();
        let mut anchor = None;
        for entry in entries {
            let measurement = &entry.measurement;
            let editing = edit
                .as_ref()
                .is_some_and(|edit| edit.target == entry.target);
            if !show_dimensions && !editing {
                continue;
            }
            let id = widget_id(ui, &entry.target);
            let text = quantity::display_length_with_precision(
                ui.ctx(),
                measurement.metres,
                sketch_length_precision(unit),
            );
            let color = if editing
                || entry.selected
                || !selection_active && measurement.role == Role::Driving
            {
                theme::ACCENT.color()
            } else {
                theme::SECONDARY.color()
            };
            let galley = painter.layout_no_wrap(
                format!("{}{text}", measurement.kind.prefix()),
                crate::ui::typography::semibold(12.),
                color,
            );
            let size = egui::vec2(galley.size().x + 10., 22.);
            let bounds = bounds.shrink(4.);
            let used = occupied.len();
            occupied.extend_from_slice(&circles);
            let layout = measurement
                .geometry
                .place(size, bounds, &occupied, &obstacles);
            occupied.truncate(used);
            let Some(layout) = layout
                .or_else(|| {
                    measurement
                        .geometry
                        .place(size, bounds, &occupied, &obstacles)
                })
                .or_else(|| measurement.geometry.place(size, bounds, &occupied, &[]))
            else {
                continue;
            };
            let label = layout.label();
            occupied.push(label);
            layout.paint(painter, measurement.role, color);
            if editing {
                anchor = Some(label.center());
                layout::label_background(painter, label, true);
                painter.galley(label.center() - galley.size() * 0.5, galley, color);
                continue;
            }
            let enabled = edit.is_none() && measurement.unavailable.is_none() && ui.is_enabled();
            let response = ui.interact(
                label,
                id,
                if enabled {
                    egui::Sense::click()
                } else {
                    egui::Sense::hover()
                },
            );
            let name = measurement.kind.label().to_lowercase();
            let label_text = if measurement.unavailable.is_none() {
                format!("Edit {name}, {text}")
            } else {
                format!("{} · {name}, {text}", measurement.role.description())
            };
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label_text.as_str())
            });
            ui.ctx().accesskit_node_builder(id, |node| {
                node.set_description(measurement.role.description())
            });
            let activate = enabled
                && (response.double_clicked()
                    || (response.clicked() && !response.clicked_by(egui::PointerButton::Primary)));
            layout::label_background(
                painter,
                label,
                (response.hovered() && enabled) || entry.selected,
            );
            painter.galley(label.center() - galley.size() * 0.5, galley, color);
            theme::focus(ui, &response);
            if let Some(reason) = &measurement.unavailable {
                response.on_hover_text(format!(
                    "{}
{reason}",
                    measurement.role.description()
                ));
            } else if enabled {
                response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(format!(
                        "{}
Double-click to edit {name}.",
                        measurement.role.description()
                    ));
            }
            if activate {
                edit = Some(Edit::new(entry, ui.ctx(), unit));
                anchor = Some(label.center());
                ui.ctx().request_repaint();
            }
        }
        let Some(mut edit) = edit else {
            return;
        };
        if !ui.is_enabled() {
            self.edit = Some(edit);
            return;
        }
        let id = widget_id(ui, &edit.target);
        let result = edit.show(
            ui,
            id,
            anchor.unwrap_or_else(|| edit_bounds.center()),
            edit_bounds,
            unit,
            factor,
        );
        match result {
            Action::Apply => {
                let result = if edit.text == edit.initial {
                    Ok(())
                } else {
                    parse(&edit.text, unit, factor)
                        .and_then(|metres| apply(&edit.target, metres, ui.ctx()))
                };
                if let Err(message) = result {
                    edit.error = Some(message);
                    edit.focus = true;
                    self.edit = Some(edit);
                }
                ui.ctx().request_repaint();
            }
            Action::Cancel => ui.ctx().request_repaint(),
            Action::None => self.edit = Some(edit),
        }
    }
}

fn widget_id(ui: &egui::Ui, target: &Target) -> egui::Id {
    ui.make_persistent_id((
        "sketch-annotation",
        &target.owner,
        target.cutout,
        target.kind,
    ))
}

enum Action {
    None,
    Apply,
    Cancel,
}

impl Edit {
    fn new(entry: &Entry, ctx: &egui::Context, unit: &str) -> Self {
        let measurement = &entry.measurement;
        let display = quantity::display_length_with_precision(
            ctx,
            measurement.metres,
            sketch_length_precision(unit),
        );
        let initial = display
            .split_whitespace()
            .next()
            .unwrap_or(&display)
            .to_owned();
        Self {
            target: entry.target.clone(),
            initial_metres: measurement.metres,
            text: initial.clone(),
            initial,
            focus: true,
            error: None,
        }
    }

    fn show(
        &mut self,
        ui: &mut egui::Ui,
        id: egui::Id,
        center: egui::Pos2,
        bounds: egui::Rect,
        unit: &str,
        factor: f64,
    ) -> Action {
        let available = bounds.shrink(8.);
        let width = available.width().min(220.);
        if width < 150. {
            return Action::None;
        }
        let height = if self.error.is_some() { 106. } else { 70. };
        let left = (center.x - width * 0.5).clamp(available.left(), available.right() - width);
        let top = (center.y - 74.).clamp(
            available.top(),
            (available.bottom() - height).max(available.top()),
        );
        let region = egui::Rect::from_min_size(egui::pos2(left, top), egui::vec2(width, height));
        let mut panel = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(region));
        panel.set_clip_rect(bounds);
        egui::Frame::new()
            .fill(theme::CHROME.color())
            .stroke(egui::Stroke::new(1., theme::ACCENT.color()))
            .corner_radius(6)
            .inner_margin(8.)
            .show(&mut panel, |ui| {
                ui.set_width(width - 18.);
                ui.strong(self.target.kind.label());
                let spec = spec(unit, factor);
                let result = ui
                    .horizontal(|ui| {
                        let field = widgets::numeric::show(
                            ui,
                            id.with("value"),
                            self.target.kind.label(),
                            None,
                            &mut self.text,
                            &spec,
                            width - 94.,
                        );
                        if field.changed {
                            self.error = None;
                        }
                        if std::mem::take(&mut self.focus)
                            && let Some(response) = field.response.as_ref()
                        {
                            widgets::tree::select_name(response, &self.text);
                        }
                        let apply = widgets::button::toolbar_icon(
                            ui,
                            Icon::Check,
                            "Apply dimension",
                            "Apply dimension (Enter)",
                            None,
                            true,
                        )
                        .clicked();
                        let cancel = widgets::button::toolbar_icon(
                            ui,
                            Icon::Close,
                            "Cancel dimension",
                            "Cancel dimension (Esc)",
                            None,
                            true,
                        )
                        .clicked();
                        if cancel || field.cancel {
                            Action::Cancel
                        } else if apply || (field.apply && !field.drag_stopped) {
                            Action::Apply
                        } else {
                            Action::None
                        }
                    })
                    .inner;
                if let Some(error) = &self.error {
                    ui.colored_label(theme::ERROR.color(), error);
                }
                result
            })
            .inner
    }
}

fn spec(unit: &str, factor: f64) -> widgets::numeric::Spec<'_> {
    let mut spec = widgets::numeric::Spec::new(unit, 1.);
    sketch_length_spec(&mut spec);
    spec.hard_range = Some(1e-6 / factor..=1e3 / factor);
    spec.show_unit = true;
    spec
}

fn parse(text: &str, unit: &str, factor: f64) -> Result<f64, String> {
    let metres = quantity::parse(text, unit)? * factor;
    if metres <= 0. {
        return Err("Enter a positive length.".into());
    }
    valid_dimension(metres)
        .then_some(metres)
        .ok_or_else(|| "Use a length from 1 µm to 1,000 m.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::Editor,
        construction::open_sketch,
        documents::DocumentSession,
        source::{CadProfile, Definition},
        ui_qualification::{click, context, frame},
    };

    #[test]
    fn a_floating_panel_keeps_the_dimension_at_its_original_position() {
        let ctx = context();
        let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320., 210.));
        let measurement = Measurement {
            kind: Kind::Height,
            metres: 0.010_445,
            geometry: Geometry::line([egui::pos2(94., 150.), egui::pos2(94., 55.)]),
            role: Role::Driving,
            unavailable: None,
        };
        let (unit, _) = quantity::preferred(&ctx, "m", 1.);
        let display = quantity::display_length_with_precision(
            &ctx,
            measurement.metres,
            sketch_length_precision(unit),
        );
        let owner = ObjectId::new("plate").unwrap();
        let mut entries = Entry::group(&owner, None, [measurement], |_| true).collect::<Vec<_>>();
        let mut label_rect = |panel| {
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(canvas),
                    ..Default::default()
                },
                |ui| {
                    crate::ui::annotations::begin(ui.ctx());
                    crate::ui::annotations::protect(ui.ctx(), panel);
                    let painter = ui.painter_at(canvas);
                    Interaction::default().show(
                        ui,
                        (&painter, Vec::new(), canvas),
                        &mut entries,
                        true,
                        true,
                        |_, _, _| unreachable!(),
                    );
                    crate::ui::annotations::finish(ui.ctx());
                },
            );
            let label = output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == display => {
                    Some(text.visual_bounding_rect())
                }
                _ => None,
            });
            output.drop_without_applying_deltas();
            label.expect("the dimension stays in the canvas layer")
        };
        let before = label_rect(egui::Rect::NOTHING);
        assert!(canvas.contains_rect(before));
        assert_eq!(label_rect(before.expand(5.)), before);
    }

    #[test]
    fn inline_offset_dimension_validates_and_replays_at_minimum_size() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("component.xml");
        std::fs::write(&source, r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae">
          <sketch id="layout" plane="xy">
            <profile id="bore"><circle diameter="24 mm"/><cutout><circle diameter="6 mm"/></cutout></profile>
            <offset source="bore" target="bore" target_cutout="1" distance="9 mm"/>
          </sketch>
        </component>"#).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(source).unwrap());
        let original = editor.document().unwrap().digest();
        open_sketch(&mut editor, &ObjectId::new("layout").unwrap());
        let ctx = context();
        let frame = |editor: &mut Editor, events| {
            crate::ui_qualification::frame_size(&ctx, editor, events, egui::vec2(1280., 720.))
        };
        let pointer = |editor: &mut Editor, pos| {
            for pressed in [true, false] {
                frame(
                    editor,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        let key = |editor: &mut Editor, key| {
            frame(
                editor,
                [true, false]
                    .map(|pressed| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                    .to_vec(),
            )
        };
        let draft_sketch = |editor: &Editor| {
            let task = editor.construction.sketch.as_ref().unwrap();
            let super::super::Mode::Sketch(draft) = &task.mode else {
                panic!("expected Sketch");
            };
            draft.authored(task.plane).unwrap()
        };
        let pick_inset = |editor: &mut Editor| {
            frame(editor, vec![]);
            let plane = crate::source::CadSketchPlane::Principal(crate::source::CadPlane::Xy);
            let edge =
                super::super::viewport_plane::project(editor, plane.frame(), [0.003, 0.]).unwrap();
            pointer(editor, edge);
            frame(editor, vec![])
        };
        let initial = draft_sketch(&editor);
        let controls = pick_inset(&mut editor);
        let label = "Edit offset distance, 9 mm";
        assert!(controls.contains_key(label), "{controls:?}");
        key(&mut editor, egui::Key::D);
        let opened = frame(&mut editor, vec![]);
        assert!(opened.contains_key("Apply dimension"), "{opened:?}");
        frame(&mut editor, vec![egui::Event::Text("15 mm".into())]);
        key(&mut editor, egui::Key::Enter);
        let controls = frame(&mut editor, vec![]);
        assert!(
            controls.keys().any(|label| label.contains("collapses")),
            "{controls:?}"
        );
        assert_eq!(draft_sketch(&editor), initial);
        assert_eq!(editor.document().unwrap().digest(), original);
        key(&mut editor, egui::Key::Escape);
        let controls = frame(&mut editor, vec![]);
        pointer(&mut editor, controls["Hide Sketch Palette"]);
        key(&mut editor, egui::Key::D);
        let opened = frame(&mut editor, vec![]);
        assert!(opened.contains_key("Apply dimension"), "{opened:?}");
        assert!(!opened.contains_key("Sketch Palette"), "{opened:?}");
        frame(&mut editor, vec![egui::Event::Text("0.8 cm".into())]);
        key(&mut editor, egui::Key::Enter);
        let resized = draft_sketch(&editor);
        assert!((resized.offsets[0].distance.metres() - 0.008).abs() < 1e-12);
        let CadProfile::Circle { diameter, .. } = &resized.profiles[0].cutouts[0] else {
            panic!("expected a circular cutout");
        };
        assert!((diameter.metres() - 0.008).abs() < 1e-12);
        assert_eq!(resized.profiles[0].exterior, initial.profiles[0].exterior);
        let controls = frame(&mut editor, vec![]);
        assert!(
            controls.contains_key("Edit offset distance, 8 mm"),
            "{controls:?}"
        );
        pointer(&mut editor, controls["Show Sketch Palette"]);
        let controls = frame(&mut editor, vec![]);
        assert!(controls.contains_key("8"), "{controls:?}");
        click(&ctx, &mut editor, "Undo");
        assert_eq!(draft_sketch(&editor), initial);
        click(&ctx, &mut editor, "Redo");
        assert_eq!(draft_sketch(&editor), resized);
        click(&ctx, &mut editor, "Finish Sketch");
        assert_ne!(editor.document().unwrap().digest(), original);
        click(&ctx, &mut editor, "Undo");
        assert_eq!(editor.document().unwrap().digest(), original);
    }

    #[test]
    fn viewport_dimension_validates_units_and_finishes_as_one_undo_action() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Dimension review">
  <cad_parameter name="stock_height" value="40 mm"/>
  <sketch id="layout" plane="xy" offset="0 m"><profile id="profile_1">
    <rectangle width="60 mm" height="stock_height"/>
  </profile></sketch>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(DocumentSession::open(source).unwrap());
        let revision = editor.document().unwrap().digest();
        open_sketch(&mut editor, &ObjectId::new("layout").unwrap());
        let ctx = context();
        let editing = |editor: &Editor| {
            let Some(task) = &editor.construction.sketch else {
                return false;
            };
            matches!(&task.mode, super::super::Mode::Sketch(draft) if draft.editing_dimension())
        };
        let open = |editor: &mut Editor| {
            click(&ctx, editor, "Dimension");
            frame(&ctx, editor, Vec::new());
            assert!(editing(editor), "Dimension should open its viewport editor");
        };
        let key = |editor: &mut Editor, key| {
            frame(
                &ctx,
                editor,
                [true, false]
                    .map(|pressed| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                    .to_vec(),
            );
        };
        let controls = frame(&ctx, &mut editor, Vec::new());
        assert!(controls.contains_key("Finish Sketch"));
        assert!(!controls.contains_key("Save"));
        assert!(!controls.contains_key("Open Simulation"));
        assert!(controls.contains_key("Edit width, 60 mm"));
        assert!(controls.contains_key("Driving dimension · height, 40 mm"));
        click(&ctx, &mut editor, "Show Dimensions");
        assert!(!editor.preferences.sketch_display.dimensions);
        let controls = frame(&ctx, &mut editor, Vec::new());
        assert!(!controls.contains_key("Edit width, 60 mm"));
        click(&ctx, &mut editor, "Show Dimensions");
        assert!(editor.preferences.sketch_display.dimensions);
        assert_eq!(editor.document().unwrap().digest(), revision);
        click(&ctx, &mut editor, "Hide Sketch Palette");
        click(&ctx, &mut editor, "Hide Component Browser");
        assert!(crate::construction::sketch::browser_hidden(&editor));
        assert!(!editor.preferences.structure_collapsed);
        click(&ctx, &mut editor, "Show Sketch Palette");
        assert!(crate::construction::sketch::browser_hidden(&editor));
        click(&ctx, &mut editor, "Show Component Browser");
        assert!(!crate::construction::sketch::browser_hidden(&editor));
        let plane = crate::source::CadSketchPlane::Principal(crate::source::CadPlane::Xy).frame();
        let click_sketch = |editor: &mut Editor, point| {
            let pos = super::super::viewport_plane::project(editor, plane, point).unwrap();
            for pressed in [true, false] {
                frame(
                    &ctx,
                    editor,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        click_sketch(&mut editor, [0., 0.028]);
        key(&mut editor, egui::Key::D);
        let controls = frame(&ctx, &mut editor, Vec::new());
        assert!(controls.contains_key("Select sketch geometry"));
        click_sketch(&mut editor, [0., 0.03]);
        assert!(
            !editing(&editor),
            "blank geometry must leave Dimension waiting"
        );
        assert!(frame(&ctx, &mut editor, Vec::new()).contains_key("Select sketch geometry"));
        click_sketch(&mut editor, [0.01, -0.02]);
        assert!(
            editing(&editor),
            "a rectangle edge must open its width dimension"
        );
        key(&mut editor, egui::Key::Escape);
        assert_eq!(editor.document().unwrap().digest(), revision);
        click_sketch(&mut editor, [0.01, 0.]);
        open(&mut editor);
        assert!(!editor.has_unapplied_editor_draft());
        frame(&ctx, &mut editor, vec![egui::Event::Text("0".into())]);
        key(&mut editor, egui::Key::Enter);
        assert!(
            editing(&editor),
            "Invalid entry should keep the editor open"
        );
        let outside = editor.canvas.right_bottom() - egui::vec2(12., 12.);
        for pressed in [true, false] {
            frame(
                &ctx,
                &mut editor,
                vec![egui::Event::PointerButton {
                    pos: outside,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        assert!(
            editing(&editor),
            "A click on the canvas must retain pending input"
        );
        assert_eq!(editor.document().unwrap().digest(), revision);
        key(&mut editor, egui::Key::Escape);
        assert!(!editing(&editor));
        open(&mut editor);
        frame(&ctx, &mut editor, vec![egui::Event::Text("6.8 cm".into())]);
        key(&mut editor, egui::Key::Enter);
        assert!(!editing(&editor));
        assert_eq!(editor.document().unwrap().digest(), revision);
        click(&ctx, &mut editor, "Finish Sketch");
        let document = editor.document().unwrap();
        let Definition::Assembly(component) = document.definition() else {
            panic!("expected Component")
        };
        let CadProfile::Rectangle { size, .. } = &component.sketches[0].profiles[0].exterior else {
            panic!("expected rectangle");
        };
        assert!((size[0].metres() - 0.068).abs() < 1e-12);
        assert!((size[1].metres() - 0.040).abs() < 1e-12);
        assert_eq!(size[1].expression(), "stock_height");
        click(&ctx, &mut editor, "Undo");
        assert_eq!(editor.document().unwrap().digest(), revision);
    }
}
