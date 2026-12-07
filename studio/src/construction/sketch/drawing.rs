//! Click-to-draw profiles in the active sketch plane.

mod precision;

use super::{
    CadLength, Contour, Editor, Polygon, Pose, Profile, construction_line,
    contour::{MAX_SEGMENTS, MIN_SEGMENTS, arc_outline},
    egui,
    independent::{self, TangentStart},
    profile_fields::{Outline, fits},
    snap, theme, valid_dimension, viewport_plane, widgets,
};
use crate::source::{CadContour, CadContourSegment, SketchConstructionLine, SketchPathSegment};
use bevy::math::DVec2;
use phoxal::model::identity::ObjectId;
use phoxal_geometry::sketch::Curve;
use precision::{Input, Placement};

type Point = [f64; 2];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tool {
    Rectangle,
    CenterRectangle,
    ThreePointRectangle,
    Circle,
    DiameterCircle,
    ThreePointCircle,
    Line,
    MidpointLine,
    Arc,
    CenterArc,
    TangentArc,
    ConstructionLine,
    Point,
}

impl Tool {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Rectangle | Self::CenterRectangle | Self::ThreePointRectangle => "Rectangle",
            Self::Circle | Self::DiameterCircle | Self::ThreePointCircle => "Circle",
            Self::Line | Self::MidpointLine | Self::ConstructionLine => "Line",
            Self::Arc | Self::CenterArc | Self::TangentArc => "Arc",
            Self::Point => "Point",
        }
    }

    pub(super) fn paint_icon(
        self,
        painter: &egui::Painter,
        center: egui::Pos2,
        color: egui::Color32,
    ) {
        let stroke = egui::Stroke::new(1.6, color);
        match self {
            Self::Point => super::paint_reference_point(painter, center, stroke),
            Self::Rectangle | Self::CenterRectangle | Self::ThreePointRectangle => {
                painter.rect_stroke(
                    egui::Rect::from_center_size(center, egui::vec2(15., 12.)),
                    1.,
                    stroke,
                    egui::StrokeKind::Inside,
                );
            }
            Self::Circle | Self::DiameterCircle | Self::ThreePointCircle => {
                painter.circle_stroke(center, 6.8, stroke);
            }
            Self::Line | Self::MidpointLine | Self::ConstructionLine => {
                let points = [center + egui::vec2(-6., 6.), center + egui::vec2(6., -6.)];
                painter.line_segment(points, stroke);
                for point in points {
                    painter.circle_filled(point, 1.2, color);
                }
            }
            Self::Arc | Self::CenterArc | Self::TangentArc => {
                let points = (0..=10)
                    .map(|step| {
                        let angle = std::f32::consts::PI * step as f32 / 10.;
                        center + egui::vec2(angle.cos() * 7., 3.5 - angle.sin() * 8.5)
                    })
                    .collect::<Vec<_>>();
                painter.circle_filled(points[0], 1.2, color);
                painter.circle_filled(points[10], 1.2, color);
                painter.add(egui::Shape::line(points, stroke));
            }
        }
    }

    pub(super) fn variants(self) -> &'static [(Self, &'static str)] {
        match self {
            Self::Line | Self::MidpointLine => {
                &[(Self::Line, "Endpoints"), (Self::MidpointLine, "Midpoint")]
            }
            Self::Arc | Self::CenterArc | Self::TangentArc => &[
                (Self::Arc, "Three-point"),
                (Self::CenterArc, "Center point"),
                (Self::TangentArc, "Tangent"),
            ],
            Self::Rectangle | Self::CenterRectangle | Self::ThreePointRectangle => &[
                (Self::Rectangle, "Two-point"),
                (Self::CenterRectangle, "Center"),
                (Self::ThreePointRectangle, "Three-point"),
            ],
            Self::Circle | Self::DiameterCircle | Self::ThreePointCircle => &[
                (Self::Circle, "Center and diameter"),
                (Self::DiameterCircle, "Two-point"),
                (Self::ThreePointCircle, "Three-point"),
            ],
            _ => &[],
        }
    }

    pub(super) fn same_group(self, other: Self) -> bool {
        self.label() == other.label()
    }

    fn contour(self) -> bool {
        matches!(self, Self::Line | Self::Arc)
    }

    pub(super) fn available(self, draft: &super::independent::Draft) -> bool {
        match self {
            Self::ConstructionLine => draft.can_add_line(),
            Self::Point => draft.can_add_point(),
            Self::Line | Self::Arc => draft.can_add() || draft.can_add_path(),
            Self::MidpointLine | Self::CenterArc | Self::TangentArc => draft.can_add_path(),
            _ => draft.can_add(),
        }
    }
}

pub(super) enum Output {
    Point(Point, Option<crate::source::SketchSegmentRef>),
    Profile {
        shape: Profile,
        center: Point,
    },
    ConstructionLine {
        start: Point,
        end: Point,
    },
    OpenPath {
        start: [CadLength; 2],
        segments: Vec<SketchPathSegment>,
    },
    TangentArc {
        source: ObjectId,
        at_start: bool,
        start: [CadLength; 2],
        segment: SketchPathSegment,
    },
}

#[derive(Default)]
pub(super) struct Drawing {
    draft: Option<Draft>,
    problem: Option<&'static str>,
    precision_anchor: Option<egui::Pos2>,
    focus_precision: bool,
}

struct Draft {
    tool: Tool,
    first: Point,
    last: Point,
    through: Option<Point>,
    segments: Vec<Segment>,
    cursor: Option<Point>,
    input: Input,
    tangent: Option<TangentStart>,
}

struct Segment {
    start: [CadLength; 2],
    curve: SketchPathSegment,
    outline: Vec<Point>,
}

#[derive(Clone, Copy)]
struct Candidate<'a> {
    point: Point,
    closes: bool,
    snap: Option<snap::Kind>,
    midpoint: Option<(&'a ObjectId, usize)>,
    exact: [Option<f64>; 2],
}

impl Candidate<'_> {
    fn precise(self) -> bool {
        self.exact.into_iter().any(|value| value.is_some())
    }
}

impl Drawing {
    pub(super) fn unfinished(&self) -> bool {
        self.draft.is_some()
    }

    pub(super) fn has_open_geometry(&self) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|draft| !draft.segments.is_empty())
    }

    pub(super) fn cancel(&mut self) -> bool {
        self.problem = None;
        self.precision_anchor = None;
        self.focus_precision = false;
        self.draft.take().is_some()
    }

    pub(super) fn problem(&self) -> Option<&'static str> {
        self.problem
    }

    pub(super) fn can_finish_open(&self) -> bool {
        self.draft.as_ref().is_some_and(|draft| {
            draft.tool.contour()
                && !draft.segments.is_empty()
                && draft.through.is_none()
                && !draft.input.entered()
        })
    }

    pub(super) fn finish_open(&mut self) -> Option<Output> {
        if !self.can_finish_open() {
            return None;
        }
        let draft = self.draft.take()?;
        self.problem = None;
        Some(Output::OpenPath {
            start: draft.segments[0].start.clone(),
            segments: draft
                .segments
                .into_iter()
                .map(|segment| segment.curve)
                .collect(),
        })
    }

    pub(super) fn hint(&self, tool: Tool) -> &'static str {
        let draft = self
            .draft
            .as_ref()
            .filter(|draft| draft.tool == tool || draft.tool.contour() && tool.contour());
        match (tool, draft) {
            (Tool::Point, _) => "Click to place points. Press Return to finish.",
            (Tool::Rectangle, None) => "Click the first rectangle corner.",
            (Tool::CenterRectangle, None) => "Click the rectangle center.",
            (Tool::Rectangle | Tool::CenterRectangle, Some(_)) => {
                "Pick a corner or enter the size."
            }
            (Tool::Circle, None) => "Click the circle center.",
            (Tool::Circle, Some(_)) => "Pick the rim or enter the diameter.",
            (Tool::DiameterCircle, None) => "Click the first point on the diameter.",
            (Tool::DiameterCircle, Some(_)) => "Pick the opposite point or enter the diameter.",
            (Tool::ThreePointRectangle, None) => "Click the first rectangle corner.",
            (Tool::ThreePointRectangle, Some(draft)) if draft.through.is_none() => {
                "Pick the other end of the first side."
            }
            (Tool::ThreePointRectangle, Some(_)) => "Pick the side and height of the rectangle.",
            (Tool::ThreePointCircle, None) => "Click the first point on the circumference.",
            (Tool::ThreePointCircle, Some(draft)) if draft.through.is_none() => {
                "Pick a second point on the circumference."
            }
            (Tool::ThreePointCircle, Some(_)) => "Pick the third point on the circumference.",
            (Tool::ConstructionLine, None) => "Click the first endpoint.",
            (Tool::ConstructionLine, Some(_)) => {
                "Pick the second endpoint or enter length and angle."
            }
            (Tool::MidpointLine, None) => "Click the midpoint of the line.",
            (Tool::MidpointLine, Some(_)) => "Pick an end or enter the full length and angle.",
            (Tool::CenterArc, None) => "Click the arc center.",
            (Tool::CenterArc, Some(draft)) if draft.through.is_none() => {
                "Pick the start of the arc to set the radius."
            }
            (Tool::CenterArc, Some(_)) => "Pick the end direction of the arc.",
            (Tool::TangentArc, None) => "Pick an endpoint of a path or construction line.",
            (Tool::TangentArc, Some(_)) => "Pick the arc end or enter its radius and sweep.",
            (Tool::Line | Tool::Arc, None) => "Click the start of the outline.",
            (Tool::Line | Tool::Arc, Some(draft)) if draft.segments.len() == MAX_SEGMENTS => {
                "Choose Finish Open Path to keep this path."
            }
            (Tool::Arc, Some(draft)) if draft.tool != tool || draft.through.is_none() => {
                "Pick the through point or enter its coordinates."
            }
            (Tool::Line, Some(_)) => "Pick the next point or enter length and angle.",
            (Tool::Arc, Some(_)) => "Pick the endpoint or enter its coordinates.",
        }
    }

    pub(super) fn can_enter_precision(&self) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|draft| draft.segments.len() < MAX_SEGMENTS)
    }

    pub(super) fn request_precision(&mut self) {
        self.focus_precision = true;
    }

    pub(super) fn point_precision(&mut self, ctx: &egui::Context) {
        self.draft = Some(Draft::new(Tool::Point, ctx, [0.; 2]));
        self.request_precision();
    }

    pub(super) fn precision_open(&self) -> bool {
        self.precision_anchor.is_some()
    }

    pub(super) fn clear_precision(&mut self) -> bool {
        let open = self.precision_anchor.take().is_some();
        self.focus_precision = false;
        let cleared = if self
            .draft
            .as_ref()
            .is_some_and(|draft| draft.tool == Tool::Point)
        {
            self.draft.take().is_some()
        } else {
            self.draft.as_mut().is_some_and(|draft| draft.input.clear())
        };
        if open || cleared {
            self.problem = None;
        }
        open || cleared
    }

    fn show_precision(
        &mut self,
        ui: &mut egui::Ui,
        view: &Outline,
        clear: egui::Rect,
        allow_close: bool,
    ) -> (Option<egui::Rect>, Option<Candidate<'static>>) {
        if !self.can_enter_precision() {
            return (None, None);
        }
        let pointer = view.response.hover_pos().filter(|_| ui.is_enabled());
        if !self.precision_open()
            && pointer.is_some()
            && crate::construction::cad_canvas::take_dimension_tab(ui, false).is_some()
        {
            self.request_precision();
        }
        let draft = self.draft.as_mut().expect("pending drawing step");
        if self.focus_precision {
            self.precision_anchor.get_or_insert_with(|| {
                pointer.unwrap_or_else(|| view.project(draft.cursor.unwrap_or(draft.last)))
            });
            ui.ctx().request_repaint();
        }
        let Some(anchor) = self.precision_anchor else {
            if let Some(pointer) = pointer {
                precision::paint_shortcut(&view.painter, clear, pointer);
            }
            return (None, None);
        };
        let Some(region) = precision::input_region(clear, anchor) else {
            return (None, None);
        };
        let mut cancel = false;
        let mut exact = None;
        let region = crate::ui::panels::anchored(
            ui.ctx(),
            egui::Id::new("sketch-exact-input"),
            region,
            ui.is_enabled(),
            |ui| {
                let focus = ui.is_visible() && std::mem::take(&mut self.focus_precision);
                ui.horizontal(|ui| {
                    ui.strong("Exact input");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        cancel = widgets::button::toolbar_icon(
                            ui,
                            crate::ui::icons::Icon::Close,
                            "Close exact input",
                            "Close exact input (Esc)",
                            None,
                            true,
                        )
                        .clicked();
                    });
                });
                let placement = draft.placement();
                let fields = draft
                    .input
                    .show(ui, placement, draft.last, draft.cursor, focus);
                cancel |= fields.cancel;
                if fields.changed {
                    self.problem = None;
                }
                let candidate =
                    draft
                        .exact_candidate(draft.cursor, allow_close)
                        .and_then(|candidate| {
                            if let Some(candidate) = candidate {
                                draft.check(candidate)?;
                            }
                            Ok(candidate)
                        });
                if let Err(problem) = candidate {
                    ui.colored_label(theme::ERROR.color(), problem);
                }
                let action = placement.action(draft.tool == Tool::ConstructionLine);
                let ready = matches!(candidate, Ok(Some(_)));
                let clicked = widgets::button::action(ui, action, widgets::Action::Primary, ready)
                    .on_hover_text("Place using these values (Enter)")
                    .clicked();
                if clicked || fields.submit && ui.is_enabled() {
                    exact = candidate.ok().flatten();
                }
            },
        );
        if cancel {
            self.clear_precision();
            ui.ctx().request_repaint();
            return (Some(region), None);
        }
        (Some(region), exact)
    }

    fn use_tool(&mut self, tool: Tool) {
        if let Some(draft) = &mut self.draft
            && draft.tool != tool
        {
            if draft.tool.contour() && tool.contour() {
                draft.tool = tool;
                draft.through = None;
                draft.cursor = None;
                self.clear_precision();
                self.problem = None;
            } else {
                self.cancel();
            }
        }
    }

    pub(super) fn canvas<'a>(
        &mut self,
        ui: &mut egui::Ui,
        view: &Outline,
        (editor, frame, clear): (&Editor, Pose, egui::Rect),
        tool: Tool,
        sketch: &'a independent::Draft,
    ) -> Option<Output> {
        self.use_tool(tool);
        if tool == Tool::TangentArc && self.draft.is_none() {
            self.pick_tangent_start(ui, view, sketch);
            return None;
        }
        let allow_close = sketch.can_add();
        let completes_region = |start, segments| sketch.completes_region(start, segments);
        if tool == Tool::Point
            && self.draft.is_none()
            && let Some(pointer) = view.response.hover_pos().filter(|_| ui.is_enabled())
        {
            if crate::construction::cad_canvas::take_dimension_tab(ui, false).is_some() {
                self.point_precision(ui.ctx());
                if let Some(draft) = &mut self.draft {
                    draft.last = view.unproject(pointer);
                    draft.cursor = Some(draft.last);
                }
            } else {
                precision::paint_shortcut(&view.painter, clear, pointer);
            }
        }

        let (input_rect, exact) = self.show_precision(ui, view, clear, allow_close);
        if let Some(candidate) = exact {
            let output = self.place(tool, ui.ctx(), None, candidate, completes_region);
            ui.ctx().request_repaint();
            return output;
        }
        let input_allowed = ui.is_enabled();
        let response = &view.response;
        let candidate = |pointer, bypass_snap: bool| {
            if !editor.canvas.contains(pointer) || input_rect.is_some_and(|r| r.contains(pointer)) {
                return None;
            }
            let point = viewport_plane::unproject(editor, frame, pointer)?;
            Some(match &self.draft {
                Some(draft)
                    if allow_close
                        && draft.ending_segment()
                        && editor.canvas.contains(view.project(draft.first))
                        && view.project(draft.first).distance(pointer) <= snap::PICK_RADIUS =>
                {
                    Candidate {
                        point: draft.first,
                        closes: true,
                        snap: None,
                        midpoint: None,
                        exact: [None; 2],
                    }
                }
                _ => {
                    let snapping = view.snapping && (tool != Tool::Point || !bypass_snap);
                    let target = snapping
                        .then(|| {
                            snap::closest(pointer, sketch.snap_targets(), editor.canvas, |point| {
                                view.project(point)
                            })
                        })
                        .flatten()
                        .or_else(|| {
                            if tool != Tool::Point
                                || !snapping
                                || !editor.preferences.sketch_display.grid
                            {
                                return None;
                            }
                            let spacing = view.grid_spacing()?;
                            let grid =
                                point.map(|coordinate| (coordinate / spacing).round() * spacing);
                            let at = view.project(grid);
                            (editor.canvas.contains(at)
                                && at.distance(pointer) <= snap::PICK_RADIUS)
                                .then_some(snap::Target {
                                    point: grid,
                                    kind: snap::Kind::Grid,
                                    midpoint: None,
                                })
                        });
                    let midpoint = target
                        .and_then(|target| target.midpoint)
                        .filter(|_| tool == Tool::Point);
                    Candidate {
                        point: target.map_or(point, |target| target.point),
                        closes: false,
                        snap: target.map(|target| {
                            if midpoint.is_some() {
                                snap::Kind::LinkedMidpoint
                            } else {
                                target.kind
                            }
                        }),
                        midpoint,
                        exact: [None; 2],
                    }
                }
            })
        };
        let pointer = (input_allowed && response.enabled())
            .then(|| {
                let alt = ui.input(|input| input.modifiers.alt);
                response.hover_pos().and_then(|pos| candidate(pos, alt))
            })
            .flatten();
        let clicked = (input_allowed && response.clicked_by(egui::PointerButton::Primary))
            .then(|| {
                let alt = crate::ui::click_modifiers(ui.ctx(), response).alt;
                response
                    .interact_pointer_pos()
                    .and_then(|pos| candidate(pos, alt))
            })
            .flatten();
        if let Some(draft) = &mut self.draft
            && let Some(candidate) = pointer.or(clicked)
        {
            draft.cursor = Some(candidate.point);
        }
        let resolve = |candidate: Option<Candidate<'a>>| {
            if let Some(draft) = &self.draft {
                return draft
                    .exact_candidate(
                        candidate.map(|candidate| candidate.point).or(draft.cursor),
                        allow_close,
                    )
                    .map(|exact| exact.or(candidate));
            }
            Ok(candidate)
        };
        let hover = resolve(pointer).ok().flatten();
        if response.enabled() && clicked.is_some() {
            match resolve(clicked) {
                Ok(Some(candidate)) => {
                    if let Some(output) = self.place(
                        tool,
                        view.painter.ctx(),
                        Some(view),
                        candidate,
                        completes_region,
                    ) {
                        return Some(output);
                    }
                }
                Err(problem) => self.problem = Some(problem),
                Ok(None) => {}
            }
        }
        if let Some(draft) = &self.draft {
            // Recapture on a click, since it may advance to the next drawing step.
            let hover = if response.clicked() { None } else { hover };
            draft.paint(view, hover);
        }
        if !response.clicked()
            && let Some(candidate) = hover
        {
            if let Some(kind) = candidate.snap {
                kind.paint(view, candidate.point);
            } else if tool == Tool::Point {
                super::paint_reference_point(
                    &view.painter,
                    view.project(candidate.point),
                    egui::Stroke::new(1.6, theme::ACCENT.color()),
                );
            }
        }
        None
    }

    fn pick_tangent_start(&mut self, ui: &egui::Ui, view: &Outline, sketch: &independent::Draft) {
        if !ui.is_enabled() || view.response.dragged() {
            return;
        }
        let click = view.response.clicked_by(egui::PointerButton::Primary);
        let pointer = if click {
            view.response.interact_pointer_pos()
        } else {
            view.response.hover_pos()
        };
        let target = pointer.and_then(|pointer| sketch.tangent_start(view, pointer));
        if let Some(target) = target {
            snap::Kind::Endpoint.paint(view, target.point);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            if click {
                let mut draft = Draft::new(Tool::TangentArc, ui.ctx(), target.point);
                draft.tangent = Some(target);
                self.draft = Some(draft);
                self.problem = None;
            }
        } else if click {
            self.problem = Some("Pick an endpoint of a path or construction line.");
        }
    }

    fn place(
        &mut self,
        tool: Tool,
        ctx: &egui::Context,
        view: Option<&Outline>,
        candidate: Candidate,
        completes_region: impl Fn([CadLength; 2], Vec<SketchPathSegment>) -> bool,
    ) -> Option<Output> {
        match self.click(tool, ctx, view, candidate) {
            Ok(Some(output)) => {
                self.cancel();
                Some(output)
            }
            Ok(None) => {
                self.clear_precision();
                self.problem = None;
                if (candidate.snap.is_some() || candidate.precise())
                    && self.can_finish_open()
                    && let Some(draft) = &self.draft
                    && completes_region(
                        draft.segments[0].start.clone(),
                        draft
                            .segments
                            .iter()
                            .map(|segment| segment.curve.clone())
                            .collect(),
                    )
                {
                    self.finish_open()
                } else {
                    None
                }
            }
            Err(problem) => {
                self.problem = Some(problem);
                None
            }
        }
    }

    fn click(
        &mut self,
        tool: Tool,
        ctx: &egui::Context,
        view: Option<&Outline>,
        candidate: Candidate,
    ) -> Result<Option<Output>, &'static str> {
        let Candidate { point, closes, .. } = candidate;
        if !fits(point) {
            return Err("Keep sketch coordinates within ±1,000 m.");
        }
        if tool == Tool::Point {
            let midpoint =
                candidate
                    .midpoint
                    .map(|(owner, edge)| crate::source::SketchSegmentRef {
                        owner: owner.clone(),
                        edge,
                    });
            return Ok(Some(Output::Point(point, midpoint)));
        }
        let Some(draft) = &mut self.draft else {
            self.draft = Some(Draft::new(tool, ctx, point));
            return Ok(None);
        };
        draft.check(candidate)?;

        match tool {
            Tool::Point => unreachable!("point placement completes in one step"),
            Tool::Rectangle | Tool::CenterRectangle => Ok(Some(Output::Profile {
                center: draft.profile_center(candidate),
                shape: Profile::Rectangle(draft.measures(candidate)),
            })),
            Tool::Circle | Tool::DiameterCircle => Ok(Some(Output::Profile {
                center: draft.profile_center(candidate),
                shape: Profile::Circle(draft.measures(candidate)[0]),
            })),
            Tool::ConstructionLine => Ok(Some(Output::ConstructionLine {
                start: draft.first,
                end: point,
            })),
            Tool::MidpointLine => {
                let start = draft.opposite_endpoint(point);
                Ok(Some(open_segment(start, None, point)?))
            }
            Tool::ThreePointRectangle | Tool::ThreePointCircle | Tool::CenterArc
                if draft.through.is_none() =>
            {
                draft.through = Some(point);
                draft.cursor = None;
                draft.input.clear();
                Ok(None)
            }
            Tool::ThreePointRectangle => Ok(Some(Output::Profile {
                center: [0.; 2],
                shape: Profile::Polygon(Polygon::from_coords(draft.rotated_rectangle(point)?)),
            })),
            Tool::ThreePointCircle => {
                let (center, diameter) = draft.circumcircle(point)?;
                Ok(Some(Output::Profile {
                    center,
                    shape: Profile::Circle(diameter),
                }))
            }
            Tool::CenterArc => {
                let [start, through, end] = draft.center_arc(point)?;
                Ok(Some(open_segment(start, Some(through), end)?))
            }
            Tool::TangentArc => {
                let target = draft.tangent.as_ref().expect("Selected tangent endpoint");
                let through =
                    draft.tangent_through(point, view.filter(|_| !candidate.precise()))?;
                Ok(Some(Output::TangentArc {
                    source: target.source.clone(),
                    at_start: target.at_start,
                    start: cad_point(target.point)?,
                    segment: SketchPathSegment {
                        through: Some(cad_point(through)?),
                        end: cad_point(point)?,
                    },
                }))
            }
            Tool::Arc if draft.through.is_none() => {
                draft.through = Some(point);
                draft.cursor = None;
                draft.input.clear();
                Ok(None)
            }
            Tool::Line | Tool::Arc => {
                let outline = draft.segment(view, candidate)?;
                let start = cad_point(draft.last)?;
                let curve = SketchPathSegment {
                    end: cad_point(point)?,
                    through: draft.through.map(cad_point).transpose()?,
                };
                if closes {
                    let contour = CadContour::new(
                        draft
                            .segments
                            .iter()
                            .map(|segment| {
                                CadContourSegment::unconstrained(
                                    segment.start.clone(),
                                    segment.curve.through.clone(),
                                )
                            })
                            .chain(std::iter::once(CadContourSegment::unconstrained(
                                start,
                                curve.through,
                            )))
                            .collect(),
                    )
                    .map_err(|_| "Could not close this outline.")?;
                    phoxal_geometry::sketch::validate_curves(&contour)
                        .map_err(|error| error.message())?;
                    return Ok(Some(Output::Profile {
                        shape: Profile::Contour(Contour::from_cad(&contour)),
                        center: [0.; 2],
                    }));
                }
                draft.segments.push(Segment {
                    start,
                    curve,
                    outline,
                });
                draft.last = point;
                draft.through = None;
                draft.cursor = None;
                draft.input.clear();
                Ok(None)
            }
        }
    }
}

impl Draft {
    fn new(tool: Tool, ctx: &egui::Context, point: Point) -> Self {
        Self {
            tool,
            first: point,
            last: point,
            through: None,
            segments: Vec::new(),
            cursor: None,
            input: Input::new(ctx),
            tangent: None,
        }
    }

    fn placement(&self) -> Placement {
        match self.tool {
            Tool::Rectangle => Placement::Rectangle,
            Tool::CenterRectangle => Placement::CenterRectangle,
            Tool::Circle => Placement::Circle,
            Tool::DiameterCircle => Placement::DiameterCircle,
            Tool::ThreePointRectangle | Tool::ThreePointCircle if self.through.is_none() => {
                Placement::SecondPoint
            }
            Tool::ThreePointRectangle => Placement::ThirdPoint("Place Rectangle"),
            Tool::ThreePointCircle => Placement::ThirdPoint("Place Circle"),
            Tool::Line | Tool::ConstructionLine => Placement::Line,
            Tool::MidpointLine => Placement::MidpointLine,
            Tool::CenterArc if self.through.is_none() => Placement::SecondPoint,
            Tool::CenterArc => Placement::ArcEnd,
            Tool::TangentArc => Placement::TangentArc(
                self.tangent
                    .as_ref()
                    .expect("Selected tangent endpoint")
                    .direction,
            ),
            Tool::Arc if self.through.is_none() => Placement::ArcThrough,
            Tool::Arc => Placement::ArcEnd,
            Tool::Point => Placement::Point,
        }
    }

    fn exact_candidate(
        &self,
        cursor: Option<Point>,
        allow_close: bool,
    ) -> Result<Option<Candidate<'static>>, &'static str> {
        let placement = self.placement();
        let exact = self.input.values(placement)?;
        if exact == [None; 2] {
            return Ok(None);
        }
        if self.tool == Tool::TangentArc
            && exact[1].is_some_and(|sweep| sweep == 0. || sweep.abs() >= std::f64::consts::TAU)
        {
            return Err("Use a nonzero sweep under 360°.");
        }
        let point = placement.point(self.last, cursor, exact);
        let closes = allow_close
            && self.ending_segment()
            && distance(point, self.first) <= phoxal_geometry::sketch::TOLERANCE;
        Ok(Some(Candidate {
            point: if closes { self.first } else { point },
            closes,
            snap: None,
            midpoint: None,
            exact,
        }))
    }

    fn profile_center(&self, candidate: Candidate) -> Point {
        match self.tool {
            Tool::CenterRectangle | Tool::Circle => self.first,
            _ => std::array::from_fn(|axis| self.first[axis].midpoint(candidate.point[axis])),
        }
    }

    fn measures(&self, candidate: Candidate) -> [f64; 2] {
        let pointer_values = self.placement().measured(self.first, candidate.point);
        std::array::from_fn(|axis| candidate.exact[axis].unwrap_or(pointer_values[axis]))
    }

    fn rotated_rectangle(&self, point: Point) -> Result<[Point; 4], &'static str> {
        let start = DVec2::from(self.first);
        let end = DVec2::from(self.through.ok_or("Choose the end of the first side.")?);
        let side = end - start;
        if !valid_dimension(side.length()) {
            return Err("Set a side length from 1 µm to 1,000 m.");
        }
        let normal = side.normalize().perp();
        let height = (DVec2::from(point) - start).dot(normal);
        if !valid_dimension(height.abs()) {
            return Err("Set a height from 1 µm to 1,000 m.");
        }
        let rise = height * normal;
        let points = [start, end, end + rise, start + rise].map(|point| point.to_array());
        points
            .iter()
            .copied()
            .all(fits)
            .then_some(points)
            .ok_or("Keep sketch coordinates within ±1,000 m.")
    }

    fn circumcircle(&self, point: Point) -> Result<(Point, f64), &'static str> {
        let through = self.through.ok_or("Choose a second point on the circle.")?;
        let circle = phoxal_geometry::sketch::Arc::from_points(self.first, through, point)
            .map_err(|_| "Choose three distinct points that are not on a straight line.")?;
        let center = circle.center.to_array();
        let diameter = 2. * circle.radius;
        (fits(center) && valid_dimension(diameter))
            .then_some((center, diameter))
            .ok_or("Set a circle within the supported Sketch range.")
    }

    fn opposite_endpoint(&self, end: Point) -> Point {
        std::array::from_fn(|axis| self.first[axis] + (self.first[axis] - end[axis]))
    }

    fn center_arc(&self, point: Point) -> Result<[Point; 3], &'static str> {
        let center = DVec2::from(self.first);
        let start = self.through.ok_or("Set the radius of the arc.")?;
        let radial = DVec2::from(start) - center;
        let direction = (DVec2::from(point) - center)
            .try_normalize()
            .ok_or("Pick an end direction away from the center.")?;
        let initial = radial.normalize();
        let sweep = initial.perp_dot(direction).atan2(initial.dot(direction));
        let through = (center + DVec2::from_angle(sweep / 2.).rotate(radial)).to_array();
        let end = (center + radial.length() * direction).to_array();
        (fits(through) && fits(end) && SketchPathSegment::valid_points(start, Some(through), end))
            .then_some([start, through, end])
            .ok_or("Choose an end direction distinct from the arc start.")
    }

    fn check(&self, candidate: Candidate) -> Result<(), &'static str> {
        let point = candidate.point;
        if !fits(point) {
            return Err("Keep sketch coordinates within ±1,000 m.");
        }
        if self.tool.contour() && self.segments.len() == MAX_SEGMENTS {
            return Err("Finish the 64-segment path before drawing another.");
        }
        match self.tool {
            Tool::Rectangle | Tool::CenterRectangle
                if !self.measures(candidate).into_iter().all(valid_dimension) =>
            {
                Err("Set a width and height from 1 µm to 1,000 m.")
            }
            Tool::Circle | Tool::DiameterCircle
                if !valid_dimension(self.measures(candidate)[0]) =>
            {
                Err("Set a diameter from 1 µm to 1,000 m.")
            }
            Tool::ThreePointRectangle | Tool::ThreePointCircle | Tool::CenterArc
                if self.through.is_none() =>
            {
                if valid_dimension(distance(self.first, point)) {
                    Ok(())
                } else {
                    Err("Keep the first two points at least 1 µm apart.")
                }
            }
            Tool::ThreePointRectangle => self.rotated_rectangle(point).map(|_| ()),
            Tool::ThreePointCircle => self.circumcircle(point).map(|_| ()),
            Tool::CenterArc => self.center_arc(point).map(|_| ()),
            Tool::TangentArc => self.tangent_through(point, None).map(|_| ()),
            Tool::MidpointLine
                if !fits(self.opposite_endpoint(point))
                    || !valid_dimension(2. * distance(self.first, point)) =>
            {
                Err("Choose an end that keeps the full line within the Sketch limits.")
            }
            Tool::ConstructionLine
                if !SketchConstructionLine::has_valid_length(self.first, point) =>
            {
                Err("Keep the endpoints at least 1 µm apart.")
            }
            Tool::Arc if self.through.is_none() => {
                if self.last == point {
                    Err("Choose a through point distinct from the arc start.")
                } else {
                    Ok(())
                }
            }
            Tool::Line if !SketchPathSegment::valid_points(self.last, None, point) => {
                Err("Keep the endpoints at least 1 µm apart.")
            }
            Tool::Arc if !SketchPathSegment::valid_points(self.last, self.through, point) => {
                Err("Use distinct endpoints and a non-collinear arc.")
            }
            _ => Ok(()),
        }
    }

    fn tangent_through(&self, end: Point, view: Option<&Outline>) -> Result<Point, &'static str> {
        let start = self.tangent.as_ref().ok_or("Pick an endpoint first.")?;
        if let Some(view) = view {
            let origin = view.project(start.point);
            let along = (phoxal_geometry::sketch::Point2::from(start.point)
                + distance(start.point, end) * start.direction)
                .to_array();
            let tangent = (view.project(along) - origin).normalized();
            let chord = view.project(end) - origin;
            if (tangent.x * chord.y - tangent.y * chord.x).abs() <= 0.5 {
                return Err("Move the arc end away from the tangent line.");
            }
        }
        let through = Curve::tangent_arc(start.point.into(), start.direction, end.into())
            .ok_or("Move the arc end away from the tangent line.")?
            .point(0.5)
            .to_array();
        (fits(through) && SketchPathSegment::valid_points(start.point, Some(through), end))
            .then_some(through)
            .ok_or("Keep the entire arc within the Sketch limits.")
    }

    fn ending_segment(&self) -> bool {
        self.tool == Tool::Line || self.tool == Tool::Arc && self.through.is_some()
    }

    fn segment(
        &self,
        view: Option<&Outline>,
        candidate: Candidate,
    ) -> Result<Vec<Point>, &'static str> {
        let count = self.segments.len() + 1;
        if count > MAX_SEGMENTS {
            return Err("Finish the 64-segment path before drawing another.");
        }
        if candidate.closes
            && (count < MIN_SEGMENTS
                || count == MIN_SEGMENTS
                    && self.through.is_none()
                    && self
                        .segments
                        .iter()
                        .all(|segment| segment.curve.through.is_none()))
        {
            return Err("Close with at least three lines or with two segments including an arc.");
        }
        if self.last == candidate.point {
            return Err("Choose an endpoint distinct from the segment start.");
        }
        let Some(through) = self.through else {
            return Ok(vec![self.last, candidate.point]);
        };
        if let Some(view) = view.filter(|_| !candidate.precise()) {
            let start = view.project(self.last);
            let chord = view.project(candidate.point) - start;
            let offset = view.project(through) - start;
            let area = (chord.x * offset.y - chord.y * offset.x).abs();
            // A straight screen gesture can gain a tiny curvature during ray conversion.
            if area <= 0.5 * chord.length() {
                return Err("Choose an endpoint off the line through the first two points.");
            }
        }
        arc_outline(self.last, through, candidate.point)
    }

    fn paint(&self, view: &Outline, hover: Option<Candidate>) {
        if self.tool == Tool::Point {
            return;
        }
        let accent = theme::ACCENT.color();
        for segment in &self.segments {
            paint_line(view, &segment.outline, accent);
        }
        let first = view.project(self.first);
        if hover.is_some_and(|candidate| candidate.closes) {
            view.painter
                .circle_stroke(first, snap::PICK_RADIUS, egui::Stroke::new(1.5, accent));
        }
        view.painter.circle_filled(first, 3.5, accent);
        if self.last != self.first {
            view.painter
                .circle_filled(view.project(self.last), 3., accent);
        }
        if let Some(through) = self.through {
            view.painter
                .circle_stroke(view.project(through), 4., egui::Stroke::new(1.5, accent));
        }

        let Some(candidate) = hover.filter(|candidate| fits(candidate.point)) else {
            return;
        };
        let precise = candidate.precise();
        let preview = if precise {
            accent
        } else {
            accent.gamma_multiply(0.8)
        };
        let stroke = egui::Stroke::new(if precise { 2. } else { 1.5 }, preview);
        let pointer = view.project(candidate.point);
        match self.tool {
            Tool::Point => unreachable!("point previews use the reference marker"),
            Tool::Rectangle | Tool::CenterRectangle => {
                let opposite = if self.tool == Tool::CenterRectangle {
                    first + (first - pointer)
                } else {
                    first
                };
                let rect = egui::Rect::from_two_pos(opposite, pointer);
                view.painter
                    .rect_stroke(rect, 0., stroke, egui::StrokeKind::Middle);
                if precise {
                    paint_rectangle_dimensions(view, rect, self.measures(candidate));
                }
            }
            Tool::Circle | Tool::DiameterCircle => {
                let center = view.project(self.profile_center(candidate));
                view.painter
                    .circle_stroke(center, center.distance(pointer), stroke);
            }
            Tool::ThreePointRectangle | Tool::ThreePointCircle | Tool::CenterArc
                if self.through.is_none() =>
            {
                view.painter.line_segment([first, pointer], stroke);
            }
            Tool::ThreePointRectangle => {
                if let Ok(points) = self.rotated_rectangle(candidate.point) {
                    let points = points.map(|point| view.project(point));
                    view.painter
                        .add(egui::Shape::closed_line(points.to_vec(), stroke));
                }
            }
            Tool::ThreePointCircle => {
                if let Ok((center, _)) = self.circumcircle(candidate.point) {
                    let center = view.project(center);
                    view.painter
                        .circle_stroke(center, center.distance(pointer), stroke);
                }
            }
            Tool::CenterArc => {
                if let Ok([start, through, end]) = self.center_arc(candidate.point)
                    && let Ok(outline) = arc_outline(start, through, end)
                {
                    paint_line(view, &outline, preview);
                }
            }
            Tool::TangentArc => {
                if let Ok(through) =
                    self.tangent_through(candidate.point, (!candidate.precise()).then_some(view))
                    && let Ok(outline) = arc_outline(self.first, through, candidate.point)
                {
                    paint_line(view, &outline, preview);
                } else {
                    view.painter.line_segment(
                        [first, pointer],
                        egui::Stroke::new(stroke.width, theme::ERROR.color()),
                    );
                }
            }
            Tool::MidpointLine => {
                view.painter.line_segment(
                    [
                        view.project(self.opposite_endpoint(candidate.point)),
                        pointer,
                    ],
                    stroke,
                );
            }
            Tool::ConstructionLine => {
                construction_line::paint(&view.painter, [first, pointer], stroke)
            }
            Tool::Arc if self.through.is_none() => {
                view.painter
                    .line_segment([view.project(self.last), pointer], stroke);
            }
            Tool::Line | Tool::Arc => {
                let (outline, color) = match self.segment(Some(view), candidate) {
                    Ok(outline) => (outline, preview),
                    Err(_) => (
                        std::iter::once(self.last)
                            .chain(self.through)
                            .chain(std::iter::once(candidate.point))
                            .collect(),
                        theme::ERROR.color(),
                    ),
                };
                paint_line(view, &outline, color);
            }
        }
    }
}

fn open_segment(start: Point, through: Option<Point>, end: Point) -> Result<Output, &'static str> {
    Ok(Output::OpenPath {
        start: cad_point(start)?,
        segments: vec![SketchPathSegment {
            through: through.map(cad_point).transpose()?,
            end: cad_point(end)?,
        }],
    })
}

fn paint_rectangle_dimensions(view: &Outline, rect: egui::Rect, [width, height]: [f64; 2]) {
    let bounds = view.painter.clip_rect();
    let width_y = if rect.top() - 22. >= bounds.top() {
        rect.top() - 13.
    } else {
        rect.bottom() + 13.
    };
    let height_x = if rect.right() + 72. <= bounds.right() {
        rect.right() + 38.
    } else if rect.left() - 72. >= bounds.left() {
        rect.left() - 38.
    } else {
        rect.right() - 38.
    };
    paint_length(view, egui::pos2(rect.center().x, width_y), width);
    paint_length(view, egui::pos2(height_x, rect.center().y), height);
}

fn paint_length(view: &Outline, point: egui::Pos2, metres: f64) {
    if view
        .painter
        .clip_rect()
        .shrink2(egui::vec2(34., 9.))
        .contains(point)
    {
        let ctx = view.painter.ctx();
        let (unit, _) = crate::ui::quantity::preferred(ctx, "m", 1.);
        view.painter.text(
            point,
            egui::Align2::CENTER_CENTER,
            crate::ui::quantity::display_length_with_precision(
                ctx,
                metres,
                super::sketch_length_precision(unit),
            ),
            egui::FontId::proportional(13.),
            theme::ACCENT.color(),
        );
    }
}

fn paint_line(view: &Outline, points: &[Point], color: egui::Color32) {
    view.painter.add(egui::Shape::line(
        points.iter().map(|&point| view.project(point)).collect(),
        egui::Stroke::new(1.5, color),
    ));
}

fn cad_point([x, y]: Point) -> Result<[CadLength; 2], &'static str> {
    let length = |value| CadLength::literal_metres(value).ok_or("Use valid sketch coordinates.");
    Ok([length(x)?, length(y)?])
}

fn distance(a: Point, b: Point) -> f64 {
    DVec2::from_array(a).distance(DVec2::from_array(b))
}
