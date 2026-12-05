//! Numeric and expression views of the same authored sketch dimensions.

use std::collections::BTreeMap;

use super::{CadLength, CadProfile, Fields, Profile, SweepKind, egui, theme, widgets};
use crate::{
    source::{CadFeatureLength, CadParameter, CadSweepOperation},
    ui::quantity,
};

pub(super) struct Dimensions {
    expressions: bool,
    parameters: BTreeMap<String, f64>,
    scalars: Vec<Scalar>,
}

struct Scalar {
    key: &'static str,
    label: &'static str,
    minimum: f64,
    extrusion_depth: bool,
    expression_value: CadLength,
    draft: CadLength,
    text: String,
    fields: Fields,
    error: Option<String>,
}

impl Scalar {
    fn new(key: &'static str, label: &'static str, minimum: f64, original: &CadLength) -> Self {
        Self {
            key,
            label,
            minimum,
            extrusion_depth: false,
            expression_value: original.clone(),
            draft: original.clone(),
            text: original.expression().to_owned(),
            fields: Fields::default(),
            error: None,
        }
    }

    fn switch_view(&mut self) {
        self.fields = Fields::default();
        self.text = self.draft.expression().to_owned();
        self.error = None;
    }

    fn evaluate(&mut self, parameters: &BTreeMap<String, f64>) {
        match CadLength::parse_expression(&self.text, parameters) {
            Ok(value) if self.accepts(value.metres()) => {
                self.expression_value = value.clone();
                self.draft = value;
                self.error = None;
            }
            Ok(_) => {
                self.error = Some(if self.extrusion_depth {
                    "Use a depth magnitude from 1 µm to 1,000 m.".into()
                } else {
                    "Length is outside the supported range.".into()
                })
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn accepts(&self, metres: f64) -> bool {
        if self.extrusion_depth {
            CadFeatureLength::ExtrusionDepth.valid_metres(metres)
        } else {
            (self.minimum..=1e3).contains(&metres)
        }
    }

    fn show(
        &mut self,
        ui: &mut egui::Ui,
        expressions: bool,
        parameters: &BTreeMap<String, f64>,
    ) -> f64 {
        if expressions {
            let id = ui.id().with(self.key);
            if widgets::text_field::labeled_with(ui, self.label, &mut self.text, |edit| edit.id(id))
                .changed()
            {
                self.evaluate(parameters);
            }
            if let Some(error) = &self.error {
                ui.colored_label(theme::ERROR.color(), error);
            } else {
                let (unit, factor) = quantity::preferred(ui.ctx(), "m", 1.);
                ui.weak(format!(
                    "{} {}",
                    quantity::compact(self.draft.metres() / factor, 8),
                    quantity::symbol(unit)
                ));
            }
        } else {
            self.fields.valid = true;
            let (_, factor) = quantity::preferred(ui.ctx(), "m", 1.);
            let previous = self.draft.metres();
            let metres = self.fields.number_with_spec(
                ui,
                self.key,
                self.label,
                previous,
                ("m", 1.),
                |spec| {
                    super::sketch_length_spec(spec);
                    spec.hard_range = Some(self.minimum / factor..=1e3 / factor);
                },
            );
            if let Some(error) = &self.error {
                ui.colored_label(theme::ERROR.color(), error);
            }
            if metres != previous
                && self.fields.valid
                && let Some(value) = CadLength::literal_metres(metres)
            {
                self.error = None;
                self.draft = if self.expression_value.metres() == metres {
                    self.expression_value.clone()
                } else {
                    value
                };
            }
        }
        self.draft.metres()
    }

    fn valid(&self, expressions: bool) -> bool {
        self.error.is_none()
            && self.accepts(self.draft.metres())
            && (expressions || self.fields.all_valid())
    }
}

impl Dimensions {
    pub(super) fn for_profile(profile: &CadProfile, parameters: &[CadParameter]) -> Self {
        let scalars = match profile {
            CadProfile::Rectangle {
                size: [width, height],
                ..
            } => vec![
                Scalar::new("sketch-width", "Width", 1e-6, width),
                Scalar::new("sketch-height", "Height", 1e-6, height),
            ],
            CadProfile::Circle { diameter, .. } => {
                vec![Scalar::new("sketch-diameter", "Diameter", 1e-6, diameter)]
            }
            CadProfile::Polygon(_) | CadProfile::Contour(_) => Vec::new(),
        };
        Self::new(
            scalars,
            crate::construction::cad_parameter_values(parameters, &[]),
        )
    }

    pub(super) fn for_sweep(
        operation: &CadSweepOperation,
        parameters: BTreeMap<String, f64>,
    ) -> Self {
        let (kind, length) = match operation {
            CadSweepOperation::Extrude { depth } => (SweepKind::Extrusion, depth),
            CadSweepOperation::Revolve { offset, .. } => (SweepKind::Revolution, offset),
        };
        let (key, label, minimum) = kind.length_field();
        let mut scalar = Scalar::new(key, label, minimum, length);
        scalar.extrusion_depth = kind == SweepKind::Extrusion;
        Self::new(vec![scalar], parameters)
    }

    fn new(scalars: Vec<Scalar>, parameters: BTreeMap<String, f64>) -> Self {
        Self {
            expressions: false,
            parameters,
            scalars,
        }
    }

    pub(super) fn set_parameters(&mut self, parameters: BTreeMap<String, f64>) {
        if self.parameters == parameters {
            return;
        }
        self.parameters = parameters;
        for scalar in &mut self.scalars {
            if !self.expressions {
                if scalar.draft.is_literal() {
                    continue;
                }
                scalar.text = scalar.draft.expression().to_owned();
            }
            let previous = scalar.draft.metres();
            scalar.evaluate(&self.parameters);
            if scalar.draft.metres() != previous {
                scalar.fields = Fields::default();
            }
        }
    }

    pub(super) fn choose_view(&mut self, ui: &mut egui::Ui) {
        if ui
            .checkbox(&mut self.expressions, "Edit dimension expressions")
            .changed()
        {
            for scalar in &mut self.scalars {
                scalar.switch_view();
                if !scalar.draft.is_literal() {
                    scalar.evaluate(&self.parameters);
                }
            }
        }
        if self.expressions && !self.parameters.is_empty() {
            widgets::dialog::disclosure(
                ui,
                "Available parameters",
                egui::Id::new("sketch-dimension-parameters"),
                false,
                |ui| {
                    let (unit, factor) = quantity::preferred(ui.ctx(), "m", 1.);
                    for (name, metres) in &self.parameters {
                        ui.horizontal(|ui| {
                            ui.monospace(name);
                            ui.weak(format!(
                                "{} {}",
                                quantity::compact(metres / factor, 8),
                                quantity::symbol(unit)
                            ));
                        });
                    }
                },
            );
        }
    }

    pub(super) fn show_profile(&mut self, ui: &mut egui::Ui, profile: &mut Profile) -> bool {
        let show = |ui: &mut egui::Ui, scalar: &mut Scalar| {
            scalar.show(ui, self.expressions, &self.parameters)
        };
        match (self.scalars.as_mut_slice(), profile) {
            ([width, height], Profile::Rectangle(size)) => {
                *size = [show(ui, width), show(ui, height)]
            }
            ([diameter], Profile::Circle(value)) => *value = show(ui, diameter),
            _ => return false,
        }
        true
    }

    pub(super) fn expression_parameters(&self) -> Option<&BTreeMap<String, f64>> {
        self.expressions.then_some(&self.parameters)
    }

    pub(super) fn viewport_unavailable(&self, index: usize) -> Option<String> {
        let scalar = &self.scalars[index];
        if !scalar.draft.is_literal() {
            Some("This dimension uses an expression. Edit it in the Sketch Palette.".into())
        } else if !scalar.valid(self.expressions) {
            Some("Correct the dimension in the Sketch Palette first.".into())
        } else {
            None
        }
    }

    pub(super) fn apply_viewport_length(
        &mut self,
        index: usize,
        metres: f64,
    ) -> Result<(), String> {
        if let Some(reason) = self.viewport_unavailable(index) {
            return Err(reason);
        }
        let scalar = &mut self.scalars[index];
        let value = CadLength::literal_metres(metres)
            .filter(|value| (scalar.minimum..=1e3).contains(&value.metres()))
            .ok_or("Use a length from 1 µm to 1,000 m.")?;
        self.set_length(index, value);
        Ok(())
    }

    pub(super) fn set_length(&mut self, index: usize, value: CadLength) {
        let scalar = &mut self.scalars[index];
        scalar.draft = value.clone();
        scalar.expression_value = value;
        scalar.switch_view();
    }

    pub(super) fn flip_sweep_depth(&mut self) {
        let depth = &self.scalars[0].draft;
        let reversed = if depth.is_literal() {
            CadLength::literal_metres(-depth.metres())
        } else {
            let expression = depth.expression();
            let unwrapped = expression
                .strip_prefix("-(")
                .and_then(|inner| inner.strip_suffix(')'))
                .and_then(|inner| CadLength::parse_expression(inner, &self.parameters).ok())
                .filter(|result| result.metres() == -depth.metres());
            unwrapped.or_else(|| {
                CadLength::parse_expression(&format!("-({expression})"), &self.parameters).ok()
            })
        };
        if let Some(reversed) = reversed.filter(|value| self.scalars[0].accepts(value.metres())) {
            self.set_length(0, reversed);
        }
    }

    pub(super) fn show_sweep_length(&mut self, ui: &mut egui::Ui) -> f64 {
        self.scalars[0].show(ui, self.expressions, &self.parameters)
    }

    pub(super) fn valid(&self) -> bool {
        self.scalars
            .iter()
            .all(|scalar| scalar.valid(self.expressions))
    }

    pub(super) fn set_sweep_length(&mut self, value: CadLength) {
        self.set_length(0, value);
    }

    pub(super) fn sweep_length(&self) -> CadLength {
        self.scalars[0].draft.clone()
    }

    pub(super) fn apply_profile(&self, profile: &mut CadProfile) {
        match (self.scalars.as_slice(), profile) {
            ([width, height], CadProfile::Rectangle { size, .. }) => {
                *size = [width.draft.clone(), height.draft.clone()]
            }
            ([length], CadProfile::Circle { diameter, .. }) => *diameter = length.draft.clone(),
            _ => {}
        }
    }
}
