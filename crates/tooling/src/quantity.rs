//! Small bounded arithmetic grammar for authored quantities.
use std::collections::BTreeMap;

type ParameterLookup<'a> = dyn FnMut(&str) -> Result<f64, String> + 'a;
#[derive(Clone, Copy)]
struct Value {
    number: f64,
    dimension: i8,
}
struct Parser<'a> {
    text: &'a str,
    position: usize,
    unit: &'a str,
    nodes: usize,
    used_units: bool,
    parameters: Option<&'a mut ParameterLookup<'a>>,
}
impl Parser<'_> {
    fn space(&mut self) {
        while self
            .text
            .as_bytes()
            .get(self.position)
            .is_some_and(u8::is_ascii_whitespace)
        {
            self.position += 1;
        }
    }
    fn expression(&mut self, min: u8, depth: u8) -> Result<Value, String> {
        self.nodes += 1;
        if depth > 16 || self.nodes > 128 {
            return Err("Expression is too complex".into());
        }
        self.space();
        let mut value = match self.text.as_bytes().get(self.position).copied() {
            Some(b'+' | b'-') => {
                let negative = self.text.as_bytes()[self.position] == b'-';
                self.position += 1;
                let mut value = self.expression(5, depth + 1)?;
                if negative {
                    value.number = -value.number;
                }
                value
            }
            Some(b'(') => {
                self.position += 1;
                let value = self.expression(0, depth + 1)?;
                self.space();
                if self.text.as_bytes().get(self.position) != Some(&b')') {
                    return Err("Close the expression with ')'".into());
                }
                self.position += 1;
                value
            }
            _ => self.number()?,
        };
        loop {
            self.space();
            let Some(operation) = self.text.as_bytes().get(self.position).copied() else {
                break;
            };
            let (left, right) = match operation {
                b'+' | b'-' => (1, 2),
                b'*' | b'/' => (3, 4),
                b'^' => (6, 5),
                _ => break,
            };
            if left < min {
                break;
            }
            self.position += 1;
            let other = self.expression(right, depth + 1)?;
            value = match operation {
                b'+' | b'-' => {
                    if value.dimension != other.dimension {
                        return Err("Add or subtract values with matching units".into());
                    }
                    Value {
                        number: if operation == b'+' {
                            value.number + other.number
                        } else {
                            value.number - other.number
                        },
                        dimension: value.dimension,
                    }
                }
                b'*' => Value {
                    number: value.number * other.number,
                    dimension: value.dimension + other.dimension,
                },
                b'/' => {
                    if other.number == 0. {
                        return Err("Cannot divide by zero".into());
                    }
                    Value {
                        number: value.number / other.number,
                        dimension: value.dimension - other.dimension,
                    }
                }
                _ => {
                    if other.dimension != 0
                        || (value.dimension != 0
                            && (other.number.fract() != 0. || other.number.abs() > 8.))
                    {
                        return Err(
                            "Use a dimensionless exponent; unit powers must be small whole numbers"
                                .into(),
                        );
                    }
                    Value {
                        number: value.number.powf(other.number),
                        dimension: if value.dimension == 0 {
                            0
                        } else {
                            value.dimension * other.number as i8
                        },
                    }
                }
            };
            if !value.number.is_finite() || value.dimension.abs() > 8 {
                return Err("Expression must produce a finite value in the field's units".into());
            }
        }
        Ok(value)
    }
    fn number(&mut self) -> Result<Value, String> {
        self.space();
        let start = self.position;
        let mut value = if let Some(parameters) = self.parameters.as_deref_mut()
            && self
                .text
                .as_bytes()
                .get(start)
                .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
        {
            while self
                .text
                .as_bytes()
                .get(self.position)
                .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
            {
                self.position += 1;
            }
            let name = &self.text[start..self.position];
            match name {
                "pi" => std::f64::consts::PI,
                "tau" => std::f64::consts::TAU,
                _ => {
                    let number = parameters(name)?;
                    self.used_units = true;
                    return Ok(Value {
                        number,
                        dimension: 1,
                    });
                }
            }
        } else if self.text[self.position..].starts_with("pi") {
            self.position += 2;
            std::f64::consts::PI
        } else if self.text[self.position..].starts_with("tau") {
            self.position += 3;
            std::f64::consts::TAU
        } else {
            while self
                .text
                .as_bytes()
                .get(self.position)
                .is_some_and(|byte| byte.is_ascii_digit() || *byte == b'.')
            {
                self.position += 1;
            }
            if self
                .text
                .as_bytes()
                .get(self.position)
                .is_some_and(|byte| *byte == b'e' || *byte == b'E')
            {
                self.position += 1;
                if self
                    .text
                    .as_bytes()
                    .get(self.position)
                    .is_some_and(|byte| *byte == b'+' || *byte == b'-')
                {
                    self.position += 1;
                }
                while self
                    .text
                    .as_bytes()
                    .get(self.position)
                    .is_some_and(u8::is_ascii_digit)
                {
                    self.position += 1;
                }
            }
            self.text[start..self.position]
                .parse::<f64>()
                .map_err(|_| "Enter a number or an expression such as 9.81 / 2".to_owned())?
        };
        self.space();
        let mut dimension = 0;
        let units = factors(self.unit);
        for (suffix, factor) in units
            .iter()
            .copied()
            .chain((!self.unit.is_empty()).then_some((self.unit, 1.)))
        {
            if self.text[self.position..].starts_with(suffix) {
                self.position += suffix.len();
                value *= factor;
                dimension = 1;
                self.used_units = true;
                break;
            }
        }
        if !value.is_finite() {
            return Err("Value must be finite".into());
        }
        Ok(Value {
            number: value,
            dimension,
        })
    }
}
/// Evaluate an expression in the caller's displayed unit.
pub fn parse(text: &str, unit: &str) -> Result<f64, String> {
    evaluate(text.trim(), unit, None).map(|value| value.number)
}

/// Evaluate a Solid-local length, defaulting to metres for unitless expressions.
pub fn parse_length(text: &str, parameters: &BTreeMap<String, f64>) -> Result<f64, String> {
    evaluate_length(text, parameters).map(|(number, _)| number)
}

pub(crate) fn evaluate_length(
    text: &str,
    parameters: &BTreeMap<String, f64>,
) -> Result<(f64, bool), String> {
    evaluate_length_with_lookup(text, &mut |name| {
        parameters
            .get(name)
            .copied()
            .ok_or_else(|| format!("Unknown local parameter {name:?}"))
    })
}

pub(crate) fn evaluate_length_with_lookup(
    text: &str,
    parameters: &mut ParameterLookup<'_>,
) -> Result<(f64, bool), String> {
    evaluate(text.trim(), "m", Some(parameters)).map(|value| (value.number, value.dimension == 1))
}

pub(crate) fn is_length_literal(text: &str) -> bool {
    let text = text.trim();
    let atom = text.strip_prefix(['+', '-']).unwrap_or(text).trim_start();
    if !matches!(atom.as_bytes().first(), Some(b'0'..=b'9' | b'.')) {
        return false;
    }
    let mut parser = Parser {
        text: atom,
        position: 0,
        unit: "m",
        nodes: 0,
        used_units: false,
        parameters: None,
    };
    parser.number().is_ok() && parser.position == atom.len()
}

fn evaluate<'a>(
    text: &'a str,
    unit: &'a str,
    parameters: Option<&'a mut ParameterLookup<'a>>,
) -> Result<Value, String> {
    if text.len() > 256 {
        return Err("Keep expressions within 256 characters".into());
    }
    let mut parser = Parser {
        text,
        position: 0,
        unit,
        nodes: 0,
        used_units: false,
        parameters,
    };
    let value = parser.expression(0, 0)?;
    parser.space();
    if parser.position != text.len() {
        return Err(if unit.is_empty() {
            "Use numbers, parentheses and + - * / ^".into()
        } else {
            format!("Enter a value in {unit} or a compatible unit.")
        });
    }
    if (parser.used_units && value.dimension != 1) || (!parser.used_units && value.dimension != 0) {
        return Err(format!("Expression must have the field's units ({unit})"));
    }
    Ok(value)
}

fn factors(unit: &str) -> &'static [(&'static str, f64)] {
    match unit {
        "Wh" => &[("J", 1. / 3600.), ("Wh", 1.), ("kWh", 1000.)],
        "%" => &[("%", 1.)],
        "KiB" => &[("bytes", 1. / 1024.), ("KiB", 1.), ("MiB", 1024.)],
        "s" => &[
            ("ns", 1e-9),
            ("us", 1e-6),
            ("µs", 1e-6),
            ("ms", 1e-3),
            ("s", 1.),
        ],
        "ms" => &[
            ("ns", 1e-6),
            ("us", 1e-3),
            ("µs", 1e-3),
            ("ms", 1.),
            ("s", 1e3),
        ],
        "m" => &[("mm", 0.001), ("cm", 0.01), ("m", 1.)],
        "cm" => &[("mm", 0.1), ("cm", 1.), ("m", 100.)],
        "mm" => &[("mm", 1.), ("cm", 10.), ("m", 1000.)],
        "rad" => &[
            ("deg", std::f64::consts::PI / 180.),
            ("°", std::f64::consts::PI / 180.),
            ("rad", 1.),
        ],
        "deg" => &[("deg", 1.), ("°", 1.), ("rad", 180. / std::f64::consts::PI)],
        "deg/s" => &[
            ("deg/s", 1.),
            ("°/s", 1.),
            ("rad/s", 180. / std::f64::consts::PI),
        ],
        "rad/s" => &[
            ("deg/s", std::f64::consts::PI / 180.),
            ("°/s", std::f64::consts::PI / 180.),
            ("rad/s", 1.),
        ],
        _ => &[],
    }
}
