use super::{egui, widgets};
use crate::source::{CadAngle, CadAxis, CadLength, CadSketchPlane, CadSweepOperation};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Extrusion,
    Revolution,
}

impl Kind {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Extrusion => "extrusion",
            Self::Revolution => "revolution",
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
    symmetric: bool,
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
            symmetric: false,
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
                    degrees: angle.radians().to_degrees(),
                }),
            ),
        };
        Self {
            length,
            revolution,
            symmetric: matches!(
                operation,
                CadSweepOperation::Extrude {
                    symmetric: true,
                    ..
                }
            ),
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
        if let Some(revolution) = &mut self.revolution {
            widgets::form::stacked_choice(
                ui,
                "revolution-axis",
                "Axis",
                axis_label(revolution.axis),
                |ui| {
                    for axis in plane.axes() {
                        widgets::form::menu_choice(
                            ui,
                            &mut revolution.axis,
                            axis,
                            axis_label(axis),
                        );
                    }
                },
            );
            dimensions.show_sweep_length(ui);
        } else {
            ui.checkbox(&mut self.symmetric, "Symmetric").on_hover_text(
                "Use the total depth and extrude equally on both sides of the Sketch.",
            );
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
            }
            if dimensions.expression_parameters().is_some() {
                dimensions.show_sweep_length(ui);
            }
        }
    }

    pub(super) fn angle(&self) -> Option<f64> {
        self.revolution
            .as_ref()
            .map(|revolution| revolution.degrees)
    }

    pub(super) fn set_angle(&mut self, degrees: f64) {
        if let Some(revolution) = &mut self.revolution {
            revolution.degrees = degrees;
        }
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
