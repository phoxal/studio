//! Display conversion is independent from canonical source values and document-owned drafts.
pub fn compact(value: f64, decimals: usize) -> String {
    // Render numerical residue as zero without changing the exact authored value.
    let value = if value.abs() < 1e-12 { 0. } else { value };
    if value != 0. && (value.abs() < 1e-9 || value.abs() >= 1e9) {
        format!("{value:.3e}")
    } else {
        let digits = if value != 0. && value.abs() < 10f64.powi(-(decimals as i32)) {
            decimals
                .max((-value.abs().log10()).ceil() as usize + 1)
                .min(10)
        } else {
            decimals
        };
        format!("{value:.digits$}")
    }
}

pub(crate) fn compact_trimmed(value: f64, decimals: usize) -> String {
    trim_fraction(compact(value, decimals))
}

fn trim_fraction(mut formatted: String) -> String {
    let exponent = formatted.find('e').unwrap_or(formatted.len());
    let mantissa = &formatted[..exponent];
    if mantissa.contains('.') {
        let digits = mantissa.trim_end_matches('0').trim_end_matches('.').len();
        formatted.replace_range(digits..exponent, "");
    }
    formatted
}

/// Design uses the configured decimal places in millimetres and degrees, with comparable
/// physical resolution in other display units.
pub(crate) fn geometry_decimals(ctx: &bevy_egui::egui::Context, unit: &str) -> Option<usize> {
    let extra = match unit {
        "mm" | "deg" | "°" => 0,
        "cm" => 1,
        "m" => 3,
        "rad" => 2,
        _ => return None,
    };
    let decimals = ctx
        .data(|data| data.get_temp::<usize>(bevy_egui::egui::Id::new("display-decimals")))
        .unwrap_or(3)
        .min(8);
    Some(decimals + extra)
}

/// Coordinates omit sub-resolution residue in their resting presentation.
pub(crate) fn coordinate(value: f64, decimals: usize) -> String {
    if value.abs() >= 1e9 {
        return compact_trimmed(value, decimals);
    }
    let text = trim_fraction(format!("{value:.decimals$}"));
    if text == "-0" { "0".into() } else { text }
}

pub(crate) fn display_length(ctx: &bevy_egui::egui::Context, metres: f64) -> String {
    display_length_with_precision(ctx, metres, 8)
}

pub(crate) fn display_length_with_precision(
    ctx: &bevy_egui::egui::Context,
    metres: f64,
    decimals: usize,
) -> String {
    let (unit, factor) = preferred(ctx, "m", 1.);
    let value = metres / factor;
    let formatted = compact_trimmed(value, decimals);
    if formatted == "0" && value != 0. {
        format!("{value:e} {unit}")
    } else {
        format!("{formatted} {unit}")
    }
}

pub fn file_size(bytes: u64) -> String {
    for (unit, factor) in [("GB", 1_000_000_000), ("MB", 1_000_000), ("KB", 1000)] {
        if bytes >= factor {
            return format!("{:.1} {unit}", bytes as f64 / factor as f64);
        }
    }
    format!("{bytes} B")
}

/// Preserve the recorded nanoseconds and pad only when the view needs aligned readouts.
pub(crate) fn simulation_seconds(ns: u64, min_decimals: usize) -> String {
    decimal_duration(ns, 1_000_000_000, 9, min_decimals)
}

pub(crate) fn milliseconds(ns: u64) -> String {
    decimal_duration(ns, 1_000_000, 6, 0)
}

fn decimal_duration(ns: u64, unit_ns: u64, precision: usize, min_decimals: usize) -> String {
    let whole = ns / unit_ns;
    let fraction = format!("{:0precision$}", ns % unit_ns);
    let decimals = fraction
        .trim_end_matches('0')
        .len()
        .max(min_decimals.min(precision));
    if decimals == 0 {
        whole.to_string()
    } else {
        format!("{whole}.{}", &fraction[..decimals])
    }
}

/// Display conversion only. All callers retain their canonical domain values.
pub fn preferred<'a>(ctx: &bevy_egui::egui::Context, unit: &'a str, factor: f64) -> (&'a str, f64) {
    if matches!(unit, "kg" | "g") {
        use crate::state::MassUnit;
        let preference = ctx
            .data(|d| d.get_temp::<MassUnit>(bevy_egui::egui::Id::new("display-mass-unit")))
            .unwrap_or_default();
        return match (preference, unit) {
            (MassUnit::Grams, "kg") => ("g", factor * 0.001),
            (MassUnit::Kilograms, "g") => ("kg", factor * 1000.),
            _ => (unit, factor),
        };
    }
    if let Some(source) = match unit {
        "m" => Some(1.),
        "cm" => Some(0.01),
        "mm" => Some(0.001),
        _ => None,
    } {
        let length =
            ctx.data(|d| d.get_temp::<String>(bevy_egui::egui::Id::new("display-length-unit")));
        if let Some((target, scale)) = match length.as_deref() {
            Some("m") => Some(("m", 1.)),
            Some("cm") => Some(("cm", 0.01)),
            Some("mm") => Some(("mm", 0.001)),
            _ => None,
        } {
            return (target, factor * scale / source);
        }
    }
    let radians = ctx
        .data(|d| d.get_temp::<String>(bevy_egui::egui::Id::new("display-angle-unit")))
        .as_deref()
        == Some("rad");
    let degree = std::f64::consts::PI / 180.;
    match (unit, radians) {
        ("rad", false) => ("deg", factor * degree),
        ("rad/s", false) => ("deg/s", factor * degree),
        ("rad/s²", false) => ("deg/s²", factor * degree),
        ("N m s/rad", false) => ("N m s/deg", factor / degree),
        ("deg" | "°", true) => ("rad", factor / degree),
        ("deg/s", true) => ("rad/s", factor / degree),
        _ => (unit, factor),
    }
}
pub fn symbol(unit: &str) -> &str {
    match unit {
        "deg" => "°",
        "deg/s" => "°/s",
        "deg/s²" => "°/s²",
        "N m s/deg" => "N m s/°",
        _ => unit,
    }
}
pub use phoxal_tooling::quantity::parse;
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn angle_preferences_convert_coordinates_rates_and_damping_without_changing_si() {
        let ctx = bevy_egui::egui::Context::default();
        for (unit, canonical, display) in [
            ("rad", std::f64::consts::PI, 180.),
            ("rad/s", std::f64::consts::FRAC_PI_2, 90.),
            ("N m s/rad", 180. / std::f64::consts::PI, 1.),
        ] {
            let (_, factor) = preferred(&ctx, unit, 1.);
            assert!((canonical / factor - display).abs() < 1e-12);
            assert!((display * factor - canonical).abs() < 1e-12);
        }
        assert!((parse("90 deg/s", "rad/s").unwrap() - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        ctx.data_mut(|d| {
            d.insert_temp(
                bevy_egui::egui::Id::new("display-angle-unit"),
                "rad".to_owned(),
            )
        });
        assert_eq!(preferred(&ctx, "rad", 1.), ("rad", 1.));
        let (unit, factor) = preferred(&ctx, "deg", 1.);
        assert_eq!(unit, "rad");
        assert!((180. / factor - std::f64::consts::PI).abs() < 1e-12);
    }
    #[test]
    fn preferred_length_handles_each_callers_canonical_scale() {
        let ctx = bevy_egui::egui::Context::default();
        for (display, metres) in [("m", 1.), ("cm", 0.01), ("mm", 0.001)] {
            ctx.data_mut(|d| {
                d.insert_temp(
                    bevy_egui::egui::Id::new("display-length-unit"),
                    display.to_owned(),
                )
            });
            for (unit, source, factor) in [("m", 1., 1.), ("mm", 0.001, 1.), ("mm", 0.001, 0.001)] {
                let (shown, scale) = preferred(&ctx, unit, factor);
                assert_eq!(shown, display);
                assert!((scale - factor * metres / source).abs() < 1e-12);
                let canonical = 0.123456789012345;
                assert!(((canonical / scale) * scale - canonical).abs() < 1e-15);
            }
            assert_eq!(
                preferred(&ctx, "m/s", 1.),
                ("m/s", 1.),
                "Linear velocity retains its separately labeled SI unit"
            );
        }
    }

    #[test]
    fn engineering_display_suppresses_residue_without_scientific_millimetres() {
        assert_eq!(compact(1.225e-16, 2), "0.00");
        assert_eq!(compact(-1.225e-16, 2), "0.00");
        assert_eq!(compact(0.005, 2), "0.0050");
        assert_eq!(compact(0.000125, 2), "0.00013");
        assert_eq!(compact(5., 2), "5.00");
        assert_eq!(compact_trimmed(100., 0), "100");
        assert_eq!(compact_trimmed(100., 3), "100");
        assert_eq!(compact_trimmed(0.001, 3), "0.001");
        assert_eq!(compact_trimmed(1e-10, 3), "1e-10");
        let exact = 0.005123456789012345;
        let mut text = exact.to_string();
        let original = text.clone();
        let ctx = bevy_egui::egui::Context::default();
        crate::ui::install(&ctx);
        ctx.run_ui(Default::default(), |ui| {
            crate::ui::widgets::numeric::show(
                ui,
                ui.id().with("precision"),
                "Position",
                None,
                &mut text,
                &crate::ui::widgets::numeric::Spec::new("m", 0.001),
                160.,
            );
        })
        .drop_without_applying_deltas();
        assert_eq!(
            text, original,
            "display formatting cannot replace exact input"
        );
        assert_eq!(text.parse::<f64>().unwrap(), exact);
    }

    #[test]
    fn design_coordinates_hide_sub_resolution_offsets_until_focused() {
        use bevy_egui::egui;

        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        assert_eq!(geometry_decimals(&ctx, "mm"), Some(3));
        assert_eq!(geometry_decimals(&ctx, "m"), Some(6));
        assert_eq!(geometry_decimals(&ctx, "rad"), Some(5));
        assert_eq!(geometry_decimals(&ctx, "kg"), None);
        assert_eq!(coordinate(-0.00049, 3), "0");
        assert_eq!(coordinate(-0.00051, 3), "-0.001");
        assert_eq!(coordinate(0.0082573852, 6), "0.008257");
        assert_eq!(compact_trimmed(0.0000034, 3), "0.0000034");

        ctx.data_mut(|data| data.insert_temp(egui::Id::new("display-decimals"), 7usize));
        assert_eq!(geometry_decimals(&ctx, "mm"), Some(7));
        assert_eq!(geometry_decimals(&ctx, "m"), Some(10));
        assert_eq!(coordinate(-0.0000034, 7), "-0.0000034");
        ctx.data_mut(|data| data.insert_temp(egui::Id::new("display-decimals"), 3usize));

        let id = egui::Id::new("exact-coordinate");
        let exact = "-0.0000034";
        let mut text = exact.to_owned();
        let mut spec = crate::ui::widgets::numeric::Spec::for_geometry(&ctx, "mm", 1.);
        spec.round_coordinate = true;
        let mut frame = |expected| {
            let output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    ..Default::default()
                },
                |ui| {
                    let edit = crate::ui::widgets::numeric::show(
                        ui,
                        id,
                        "Position X",
                        None,
                        &mut text,
                        &spec,
                        150.,
                    );
                    assert!(!edit.changed);
                },
            );
            assert!(output.shapes.iter().any(|entry| {
                matches!(&entry.shape, egui::Shape::Text(text) if text.galley.text() == expected)
            }), "expected visible value {expected}");
            output.drop_without_applying_deltas();
            assert_eq!(text, exact);
        };
        frame("0");
        ctx.memory_mut(|memory| memory.request_focus(id));
        frame(exact);
        ctx.memory_mut(|memory| memory.surrender_focus(id));
        frame("0");
    }

    #[test]
    fn arithmetic_entry_preserves_dimensions_precedence_and_bounded_work() {
        assert_eq!(parse("9.81 / 2", "m/s²").unwrap(), 4.905);
        assert_eq!(parse("1 MiB", "KiB").unwrap(), 1024.);
        assert_eq!(parse("65536 bytes", "KiB").unwrap(), 64.);
        assert!(parse("1 ms", "KiB").is_err());
        assert_eq!(parse("(2 + 3) * 4^2", "").unwrap(), 80.);
        assert_eq!(parse("-2^2", "").unwrap(), -4.);
        assert_eq!(parse("2 cm + 3 mm", "mm").unwrap(), 23.);
        assert_eq!(
            parse("180 deg / 2", "rad").unwrap(),
            std::f64::consts::FRAC_PI_2
        );
        assert_eq!(parse("pi / 2", "rad").unwrap(), std::f64::consts::FRAC_PI_2);
        assert_eq!(parse("1e-12 * 2", "m").unwrap(), 2e-12);
        for (text, unit) in [
            ("1 / 0", "m"),
            ("1e308 * 1e308", "m"),
            ("2 rad", "m"),
            ("2 cm + 3", "m"),
            ("1 m * 2 m", "m"),
            ("2 m / 2 m", "m"),
            ("NaN", ""),
            ("((((((((((((((((((((1))))))))))))))))))))", ""),
        ] {
            assert!(parse(text, unit).is_err(), "{text} {unit}");
        }
    }
}
