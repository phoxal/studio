use super::{Fields, egui, theme, widgets};
use crate::source::{
    CadAngle, CadAxis, CadFeatureLength, CadLength, CadSketchPlane, CadSweepOperation,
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
            CadSweepOperation::Revolve { .. } => Self::Revolution,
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
    revolution: Option<Revolution>,
    fields: Fields,
}

struct Revolution {
    axis: CadAxis,
    degrees: f64,
}

impl Draft {
    pub(super) fn new(kind: Kind) -> Self {
        let (length, revolution) = match kind {
            Kind::Extrusion => (0.012, None),
            Kind::Revolution => (
                0.,
                Some(Revolution {
                    axis: CadAxis::X,
                    degrees: 360.,
                }),
            ),
        };
        Self {
            length,
            revolution,
            fields: Fields {
                valid: true,
                ..Fields::default()
            },
        }
    }

    pub(super) fn from_cad(operation: &CadSweepOperation) -> Self {
        let (length, revolution) = match operation {
            CadSweepOperation::Extrude { depth } => (depth.metres(), None),
            CadSweepOperation::Revolve {
                axis,
                offset,
                angle,
            } => (
                offset.metres(),
                Some(Revolution {
                    axis: *axis,
                    degrees: angle.radians().to_degrees(),
                }),
            ),
        };
        Self {
            length,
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

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        plane: CadSketchPlane,
        dimensions: &mut super::Dimensions,
    ) {
        self.fields.valid = true;
        if let Some(revolution) = &mut self.revolution {
            let axes = plane.axes();
            widgets::form::stacked_choice(
                ui,
                "revolution-axis",
                "Axis",
                axis_label(revolution.axis),
                |ui| {
                    for axis in axes {
                        widgets::form::menu_choice(
                            ui,
                            &mut revolution.axis,
                            axis,
                            axis_label(axis),
                        );
                    }
                },
            );
        }
        if self.revolution.is_some() {
            self.length = dimensions.show_sweep_length(ui);
        }
        if let Some(revolution) = &self.revolution {
            let axes = plane.axes();
            let perpendicular = axes[usize::from(axes[0] == revolution.axis)];
            ui.weak(format!(
                "Along {} in the sketch plane.",
                axis_label(perpendicular)
            ));
        } else {
            let valid_depth = CadFeatureLength::ExtrusionDepth.valid_metres(self.length);
            if widgets::button::action(
                ui,
                "Flip direction",
                widgets::Action::Ordinary,
                dimensions.valid(),
            )
            .on_hover_text("Extrude on the other side of the Sketch plane")
            .clicked()
            {
                dimensions.flip_sweep_depth();
                self.length = dimensions.sweep_length().metres();
            }
            if valid_depth {
                ui.weak(if self.length.is_sign_negative() {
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
            return Ok(CadSweepOperation::Extrude { depth: length });
        };
        let angle = match original {
            Some(CadSweepOperation::Revolve { angle, .. })
                if revolution.degrees == angle.radians().to_degrees() =>
            {
                angle.clone()
            }
            _ => CadAngle::literal_degrees(revolution.degrees)
                .ok_or("Use an angle greater than 0° and at most 360°")?,
        };
        Ok(CadSweepOperation::Revolve {
            axis: revolution.axis,
            offset: length,
            angle,
        })
    }
}

fn axis_label(axis: CadAxis) -> &'static str {
    match axis {
        CadAxis::X => "X",
        CadAxis::Y => "Y",
        CadAxis::Z => "Z",
    }
}
