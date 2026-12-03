//! Click-to-draw profiles in the active sketch plane.

mod precision;

use super::{
    CadLength, Contour, Editor, Pose, Profile, construction_line,
    contour::{MAX_SEGMENTS, MIN_SEGMENTS, arc_outline},
    egui,
    profile_fields::{Outline, fits},
    snap, theme, valid_dimension, viewport_plane, widgets,
};
use crate::source::{CadContour, CadContourSegment, SketchConstructionLine, SketchPathSegment};
use bevy::math::DVec2;
use precision::{Input, Placement};

type Point = [f64; 2];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tool {
    Rectangle,
    Circle,
    Line,
    Arc,
    ConstructionLine,
}

impl Tool {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Rectangle => "Rectangle",
            Self::Circle => "Circle",
            Self::Line | Self::ConstructionLine => "Line",
            Self::Arc => "Arc",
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
            Self::Rectangle => {
                painter.rect_stroke(
                    egui::Rect::from_center_size(center, egui::vec2(15., 12.)),
                    1.,
                    stroke,
                    egui::StrokeKind::Inside,
                );
            }
            Self::Circle => {
                painter.circle_stroke(center, 6.8, stroke);
            }
            Self::Line | Self::ConstructionLine => {
                let points = [center + egui::vec2(-6., 6.), center + egui::vec2(6., -6.)];
                painter.line_segment(points, stroke);
                for point in points {
                    painter.circle_filled(point, 1.2, color);
                }
            }
            Self::Arc => {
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

    fn contour(self) -> bool {
        matches!(self, Self::Line | Self::Arc)
    }
}

pub(super) enum Output {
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
}

struct Segment {
    start: [CadLength; 2],
    curve: SketchPathSegment,
    outline: Vec<Point>,
}

#[derive(Clone, Copy)]
struct Candidate {
    point: Point,
    closes: bool,
    snap: Option<snap::Kind>,
    exact: [Option<f64>; 2],
}

impl Candidate {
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
            (Tool::Rectangle, None) => "Click the first rectangle corner.",
            (Tool::Rectangle, Some(_)) => "Pick the opposite corner or enter the size.",
            (Tool::Circle, None) => "Click the circle center.",
            (Tool::Circle, Some(_)) => "Pick the rim or enter the diameter.",
            (Tool::ConstructionLine, None) => "Click the first endpoint.",
            (Tool::ConstructionLine, Some(_)) => {
                "Pick the second endpoint or enter length and angle."
            }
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

    pub(super) fn precision_open(&self) -> bool {
        self.precision_anchor.is_some()
    }

    pub(super) fn clear_precision(&mut self) -> bool {
        let open = self.precision_anchor.take().is_some();
        self.focus_precision = false;
        let cleared = self.draft.as_mut().is_some_and(|draft| draft.input.clear());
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
    ) -> (Option<egui::Rect>, Option<Candidate>) {
        if !self.can_enter_precision() {
            return (None, None);
        }
        let pointer = view.response.hover_pos().filter(|_| ui.is_enabled());
        if !self.precision_open()
            && pointer.is_some()
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Tab))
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

    pub(super) fn canvas<Targets: Iterator<Item = snap::Target>>(
        &mut self,
        ui: &mut egui::Ui,
        view: &Outline,
        (editor, frame, clear): (&Editor, Pose, egui::Rect),
        tool: Tool,
        snap_targets: impl Fn() -> Targets,
        (allow_close, completes_region): (
            bool,
            impl Fn([CadLength; 2], Vec<SketchPathSegment>) -> bool,
        ),
    ) -> Option<Output> {
        self.use_tool(tool);

        let (input_rect, exact) = self.show_precision(ui, view, clear, allow_close);
        if let Some(candidate) = exact {
            let output = self.place(tool, ui.ctx(), None, candidate, completes_region);
            ui.ctx().request_repaint();
            return output;
        }
        let input_allowed = ui.is_enabled();
        let response = &view.response;
        let candidate = |pointer| {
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
                        exact: [None; 2],
                    }
                }
                _ => {
                    let target = view
                        .snapping
                        .then(|| {
                            snap::closest(pointer, snap_targets(), editor.canvas, |point| {
                                view.project(point)
                            })
                        })
                        .flatten();
                    Candidate {
                        point: target.map_or(point, |target| target.point),
                        closes: false,
                        snap: target.map(|target| target.kind),
                        exact: [None; 2],
                    }
                }
            })
        };
        let pointer = (input_allowed && response.enabled())
            .then(|| response.hover_pos().and_then(candidate))
            .flatten();
        let clicked = (input_allowed && response.clicked_by(egui::PointerButton::Primary))
            .then(|| response.interact_pointer_pos().and_then(candidate))
            .flatten();
        if let Some(draft) = &mut self.draft
            && let Some(candidate) = pointer.or(clicked)
        {
            draft.cursor = Some(candidate.point);
        }
        let resolve = |candidate: Option<Candidate>| {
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
            && let Some(kind) = candidate.snap
        {
            kind.paint(view, candidate.point);
        }
        None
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
        let Some(draft) = &mut self.draft else {
            self.draft = Some(Draft {
                tool,
                first: point,
                last: point,
                through: None,
                segments: Vec::new(),
                cursor: None,
                input: Input::new(ctx),
            });
            return Ok(None);
        };
        draft.check(candidate)?;

        match tool {
            Tool::Rectangle => {
                let [x, y] = draft.first;
                let [u, v] = point;
                Ok(Some(Output::Profile {
                    center: [x.midpoint(u), y.midpoint(v)],
                    shape: Profile::Rectangle(draft.rectangle_size(candidate)),
                }))
            }
            Tool::Circle => Ok(Some(Output::Profile {
                center: draft.first,
                shape: Profile::Circle(draft.diameter(candidate)),
            })),
            Tool::ConstructionLine => Ok(Some(Output::ConstructionLine {
                start: draft.first,
                end: point,
            })),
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
    fn placement(&self) -> Placement {
        match self.tool {
            Tool::Rectangle => Placement::Rectangle,
            Tool::Circle => Placement::Circle,
            Tool::Line | Tool::ConstructionLine => Placement::Line,
            Tool::Arc if self.through.is_none() => Placement::ArcThrough,
            Tool::Arc => Placement::ArcEnd,
        }
    }

    fn exact_candidate(
        &self,
        cursor: Option<Point>,
        allow_close: bool,
    ) -> Result<Option<Candidate>, &'static str> {
        let placement = self.placement();
        let exact = self.input.values(placement)?;
        if exact == [None; 2] {
            return Ok(None);
        }
        let point = placement.point(self.last, cursor, exact);
        let closes = allow_close
            && self.ending_segment()
            && distance(point, self.first) <= phoxal_geometry::sketch::TOLERANCE;
        Ok(Some(Candidate {
            point: if closes { self.first } else { point },
            closes,
            snap: None,
            exact,
        }))
    }

    fn rectangle_size(&self, candidate: Candidate) -> [f64; 2] {
        std::array::from_fn(|axis| {
            candidate.exact[axis]
                .unwrap_or_else(|| (candidate.point[axis] - self.first[axis]).abs())
        })
    }

    fn diameter(&self, candidate: Candidate) -> f64 {
        candidate.exact[0].unwrap_or_else(|| 2. * distance(self.first, candidate.point))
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
            Tool::Rectangle
                if !self
                    .rectangle_size(candidate)
                    .into_iter()
                    .all(valid_dimension) =>
            {
                Err("Set a width and height from 1 µm to 1,000 m.")
            }
            Tool::Circle if !valid_dimension(self.diameter(candidate)) => {
                Err("Set a diameter from 1 µm to 1,000 m.")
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
            Tool::Rectangle => {
                let rect = egui::Rect::from_two_pos(first, pointer);
                view.painter
                    .rect_stroke(rect, 0., stroke, egui::StrokeKind::Middle);
                if precise {
                    paint_rectangle_dimensions(view, rect, self.rectangle_size(candidate));
                }
            }
            Tool::Circle => {
                view.painter
                    .circle_stroke(first, first.distance(pointer), stroke);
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
