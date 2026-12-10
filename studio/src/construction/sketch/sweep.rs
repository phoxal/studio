use super::{Fields, egui, theme, widgets};
use crate::source::{
    CadAngle, CadAxis, CadFeatureLength, CadLength, CadRevolutionLine, CadRevolutionReference,
    CadSketchPlane, CadSweepOperation, ComponentSketch, SketchSegmentRef, SourceDocument,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Extrusion,
    Revolution,
}

impl Kind {
    pub(super) fn from_cad(operation: &CadSweepOperation) -> Self {
        match operation {
            CadSweepOperation::Extrude { .. } => Self::Extrusion,
            CadSweepOperation::Revolve { .. } | CadSweepOperation::RevolveAboutLine { .. } => {
                Self::Revolution
            }
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Extrusion => "extrusion",
            Self::Revolution => "revolution",
        }
    }

    pub(in crate::construction) fn edit_label(self) -> &'static str {
        match self {
            Self::Extrusion => "Edit Extrusion…",
            Self::Revolution => "Edit Revolution…",
        }
    }

    pub(super) fn length_field(self) -> (&'static str, &'static str, f64) {
        match self {
            Self::Extrusion => ("extrusion-depth", "Extrusion depth", -1e3),
            Self::Revolution => ("revolution-axis-offset", "Axis offset", -1e3),
        }
    }
}

pub(super) struct Draft {
    pub length: f64,
    symmetric: bool,
    revolution: Option<Revolution>,
    fields: Fields,
}

struct Revolution {
    axis: CadAxis,
    line: Option<CadRevolutionReference>,
    project_axis: bool,
    degrees: f64,
}

#[derive(Clone, PartialEq)]
enum AxisChoice {
    Origin(CadAxis),
    Reference(CadRevolutionReference),
}

impl Draft {
    pub(super) fn new(kind: Kind) -> Self {
        let (length, revolution) = match kind {
            Kind::Extrusion => (0.012, None),
            Kind::Revolution => (
                0.,
                Some(Revolution {
                    axis: CadAxis::X,
                    line: None,
                    project_axis: true,
                    degrees: 360.,
                }),
            ),
        };
        Self {
            length,
            symmetric: false,
            revolution,
            fields: Fields {
                valid: true,
                ..Fields::default()
            },
        }
    }

    pub(super) fn from_cad(operation: &CadSweepOperation) -> Self {
        let (length, revolution) = match operation {
            CadSweepOperation::Extrude { depth, .. } => (depth.metres(), None),
            CadSweepOperation::Revolve {
                axis,
                offset,
                angle,
            } => (
                offset.metres(),
                Some(Revolution {
                    axis: *axis,
                    line: None,
                    project_axis: true,
                    degrees: angle.radians().to_degrees(),
                }),
            ),
            CadSweepOperation::RevolveAboutLine {
                line,
                project_axis,
                angle,
            } => (
                0.,
                Some(Revolution {
                    axis: CadAxis::X,
                    line: Some(line.clone()),
                    project_axis: *project_axis,
                    degrees: angle.radians().to_degrees(),
                }),
            ),
        };
        Self {
            length,
            symmetric: matches!(
                operation,
                CadSweepOperation::Extrude {
                    symmetric: true,
                    ..
                }
            ),
            revolution,
            fields: Fields {
                valid: true,
                ..Fields::default()
            },
        }
    }

    pub(super) fn kind(&self) -> Kind {
        if self.revolution.is_some() {
            Kind::Revolution
        } else {
            Kind::Extrusion
        }
    }

    pub(super) fn change_plane(&mut self, before: CadSketchPlane, after: CadSketchPlane) {
        if let Some(revolution) = &mut self.revolution {
            let index = usize::from(before.axes()[1] == revolution.axis);
            revolution.axis = after.axes()[index];
        }
    }

    pub(super) fn axis_line(&self) -> Option<&CadRevolutionReference> {
        self.revolution.as_ref()?.line.as_ref()
    }

    pub(super) fn choose_line(&mut self, line: Option<CadRevolutionReference>) {
        if let Some(revolution) = &mut self.revolution {
            revolution.line = line;
        }
    }

    pub(super) fn project_axis(&self) -> bool {
        self.revolution
            .as_ref()
            .is_none_or(|revolution| revolution.project_axis)
    }

    pub(super) fn show_axis_projection(&mut self, ui: &mut egui::Ui, profile: &ComponentSketch) {
        if let Some(revolution) = &mut self.revolution
            && revolution
                .line
                .as_ref()
                .is_some_and(|line| line.can_project(profile))
        {
            ui.checkbox(&mut revolution.project_axis, "Project axis")
                .on_hover_text("Project the selected axis onto the profile plane. Turn off to use the line at its original location.");
        }
    }

    pub(super) fn axis_name(
        &self,
        profile: &ComponentSketch,
        sketches: &[ComponentSketch],
        document: &SourceDocument,
    ) -> Option<String> {
        let revolution = self.revolution.as_ref()?;
        Some(match &revolution.line {
            Some(CadRevolutionReference::Sketch(line)) => axis_line_name(profile, sketches, line),
            Some(CadRevolutionReference::Solid(axis)) => format!(
                "{} · {}",
                document.object_name(&axis.solid),
                axis.kind.label()
            ),
            None => format!(
                "{} axis",
                axis_label(origin_axis(revolution.axis, profile.plane))
            ),
        })
    }

    pub(super) fn show_axes(
        &mut self,
        ui: &mut egui::Ui,
        sketch: &ComponentSketch,
        sketches: &[ComponentSketch],
        name: &str,
    ) -> bool {
        let Some(revolution) = &mut self.revolution else {
            return false;
        };
        let current = revolution.line.clone().map_or_else(
            || AxisChoice::Origin(origin_axis(revolution.axis, sketch.plane)),
            AxisChoice::Reference,
        );
        let mut selected = current.clone();
        widgets::form::stacked_choice(ui, "revolution-axis", "Axis reference", name, |ui| {
            for axis in sketch.plane.axes() {
                widgets::form::menu_choice(
                    ui,
                    &mut selected,
                    AxisChoice::Origin(axis),
                    &format!("{} axis", axis_label(axis)),
                );
            }
            for source in std::iter::once(sketch)
                .chain(sketches.iter().filter(|source| source.id != sketch.id))
            {
                let mut lines = sketch.revolution_lines(source).peekable();
                if lines.peek().is_some() {
                    ui.separator();
                }
                for (line, _) in lines {
                    let label = axis_line_name(sketch, sketches, &line);
                    widgets::form::menu_choice(
                        ui,
                        &mut selected,
                        AxisChoice::Reference(CadRevolutionReference::Sketch(line)),
                        &label,
                    );
                }
            }
        });
        if selected == current {
            return false;
        }
        match selected {
            AxisChoice::Origin(axis) => {
                revolution.axis = axis;
                revolution.line = None;
            }
            AxisChoice::Reference(line) => revolution.line = Some(line),
        }
        true
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        plane: CadSketchPlane,
        dimensions: &mut super::Dimensions,
    ) {
        self.fields.valid = true;
        if self.axis_line().is_some() {
            return;
        }
        self.length = dimensions.show_sweep_length(ui);
        if let Some(revolution) = &self.revolution {
            let axes = plane.axes();
            let perpendicular = axes[usize::from(axes[0] == origin_axis(revolution.axis, plane))];
            ui.weak(format!(
                "Along {} in the sketch plane.",
                axis_label(perpendicular)
            ));
        } else {
            let valid_depth = CadFeatureLength::ExtrusionDepth.valid_metres(self.length);
            ui.checkbox(&mut self.symmetric, "Symmetric")
                .on_hover_text("Center the total depth on the Sketch plane.");
            if widgets::button::action(
                ui,
                "Flip direction",
                widgets::Action::Ordinary,
                dimensions.valid() && !self.symmetric,
            )
            .on_hover_text("Extrude on the other side of the Sketch plane")
            .clicked()
            {
                dimensions.flip_sweep_depth();
                self.length = dimensions.sweep_length().metres();
            }
            if valid_depth {
                ui.weak(if self.symmetric {
                    "Equal depth on both sides of the Sketch plane"
                } else if self.length.is_sign_negative() {
                    "Opposite the Sketch normal"
                } else {
                    "Along the Sketch normal"
                });
            } else {
                ui.colored_label(
                    theme::ERROR.color(),
                    "Enter a nonzero depth of at least 1 µm.",
                );
            }
        }
    }

    pub(super) fn angle(&self) -> Option<f64> {
        self.revolution.as_ref().map(|value| value.degrees)
    }

    pub(super) fn set_angle(&mut self, degrees: f64) {
        if let Some(revolution) = &mut self.revolution {
            revolution.degrees = degrees;
            self.fields = Fields {
                valid: true,
                ..Default::default()
            };
        }
    }

    pub(super) fn show_angle(&mut self, ui: &mut egui::Ui) {
        if let Some(revolution) = &mut self.revolution {
            self.fields.valid = true;
            revolution.degrees = self.fields.number_with_spec(
                ui,
                "revolution-angle",
                "Angle",
                revolution.degrees,
                ("deg", 1.),
                |spec| {
                    spec.hard_range = Some(f64::MIN_POSITIVE..=360.);
                    spec.trim_trailing_zeros = true;
                },
            );
        }
    }

    pub(super) fn valid(&self) -> bool {
        self.fields.valid
            && self.fields.all_valid()
            && match self.kind() {
                Kind::Extrusion => CadFeatureLength::ExtrusionDepth.valid_metres(self.length),
                Kind::Revolution => (-1e3..=1e3).contains(&self.length),
            }
            && self
                .revolution
                .as_ref()
                .is_none_or(|revolution| CadAngle::literal_degrees(revolution.degrees).is_some())
    }

    pub(super) fn authored(
        &self,
        length: CadLength,
        original: Option<&CadSweepOperation>,
    ) -> Result<CadSweepOperation, String> {
        let Some(revolution) = &self.revolution else {
            return Ok(CadSweepOperation::Extrude {
                depth: length,
                symmetric: self.symmetric,
            });
        };
        let angle = match original {
            Some(
                CadSweepOperation::Revolve { angle, .. }
                | CadSweepOperation::RevolveAboutLine { angle, .. },
            ) if revolution.degrees == angle.radians().to_degrees() => angle.clone(),
            _ => CadAngle::literal_degrees(revolution.degrees)
                .ok_or("Use an angle greater than 0° and at most 360°")?,
        };
        if let Some(line) = &revolution.line {
            return Ok(CadSweepOperation::RevolveAboutLine {
                line: line.clone(),
                project_axis: revolution.project_axis,
                angle,
            });
        }
        Ok(CadSweepOperation::Revolve {
            axis: revolution.axis,
            offset: length,
            angle,
        })
    }
}

pub(super) fn axis_line_name(
    profile: &ComponentSketch,
    sketches: &[ComponentSketch],
    line: &CadRevolutionLine,
) -> String {
    if let Some(id) = &line.sketch
        && id != &profile.id
    {
        return sketches.iter().find(|source| &source.id == id).map_or_else(
            || format!("{id} · {}", line.segment.owner),
            |source| {
                let name = if source.label.is_empty() {
                    source.id.as_str()
                } else {
                    &source.label
                };
                format!("{name} · {}", axis_segment_name(source, &line.segment))
            },
        );
    }
    axis_segment_name(profile, &line.segment)
}

fn axis_segment_name(sketch: &ComponentSketch, line: &SketchSegmentRef) -> String {
    let owner = &line.owner;
    if let Some(path) = sketch.open_paths.iter().find(|path| path.id == *owner)
        && path.segments.len() > 1
    {
        format!("{owner} · Segment {}", line.edge + 1)
    } else if sketch.profiles.iter().any(|profile| profile.id == *owner) {
        format!("{owner} · Edge {}", line.edge + 1)
    } else {
        owner.to_string()
    }
}

fn origin_axis(axis: CadAxis, plane: CadSketchPlane) -> CadAxis {
    let axes = plane.axes();
    if axes.contains(&axis) { axis } else { axes[0] }
}

fn axis_label(axis: CadAxis) -> &'static str {
    match axis {
        CadAxis::X => "X",
        CadAxis::Y => "Y",
        CadAxis::Z => "Z",
    }
}
