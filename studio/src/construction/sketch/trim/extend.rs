use super::{CadLength, Curve, Edit, MIN_SPAN, Pick, Session, Target, make_path, metres};
use std::f64::consts::TAU;

impl Session {
    pub(super) fn extend(
        &self,
        index: usize,
        segment: usize,
        parameter: f64,
    ) -> Result<(Pick, Edit), &'static str> {
        let boundary = &self.boundaries[index];
        let Some(target @ Target::OpenPath(_)) = boundary.target else {
            return Err("Extend needs an open line or arc.");
        };
        if boundary.protected.is_some() || boundary.related_segments.contains(&segment) {
            return Err("Remove the Sketch relationship before extending this path.");
        }
        let at_start = match (segment == 0, segment + 1 == boundary.edges.len()) {
            (true, true) => parameter <= 0.5,
            (true, false) => true,
            (false, true) => false,
            (false, false) => return Err("Choose an end segment of this path."),
        };
        let edge = &boundary.edges[segment];
        let (start, authored) = edge
            .authored
            .as_ref()
            .expect("an authored path has segments");
        let endpoint = if at_start { start } else { &authored.end };
        if !endpoint.iter().all(CadLength::is_literal) {
            return Err("The endpoint follows an expression. Edit the expression to move it.");
        }
        let curve = continuation(edge.curve, at_start);
        let mut cuts = Vec::new();
        for (other_index, other) in self.boundaries.iter().enumerate() {
            for (other_segment, cutter) in other.edges.iter().enumerate() {
                if (index, segment) != (other_index, other_segment) {
                    curve
                        .intersections(cutter.curve, &mut cuts)
                        .map_err(|_| "Overlapping curves make this extension ambiguous.")?;
                }
            }
        }
        let next = cuts
            .into_iter()
            .filter(|cut| curve.span_length(&(0.0..=*cut)) >= MIN_SPAN)
            .min_by(f64::total_cmp)
            .ok_or("This end does not reach another Sketch curve.")?;
        let [x, y] = curve.point(next).to_array().map(CadLength::literal_metres);
        let point = x
            .zip(y)
            .map(|(x, y)| [x, y])
            .ok_or("The intersection is outside the Sketch limits.")?;
        let mut pieces = boundary
            .edges
            .iter()
            .enumerate()
            .map(|(index, edge)| edge.whole(index))
            .collect::<Result<Vec<_>, _>>()?;
        let ((start, authored), original) = &mut pieces[segment];
        *original = None;
        if at_start {
            *start = point;
        } else {
            authored.end = point;
        }
        Curve::segment(
            metres(start),
            authored.through.as_ref().map(metres),
            metres(&authored.end),
        )
        .ok_or("The extended curve would collapse or close on itself.")?;
        let edit = Edit {
            target,
            remaining: vec![make_path(pieces)?],
        };
        let preview = Pick {
            index,
            segment,
            curve,
            span: 0.0..=next,
        };
        Ok((preview, edit))
    }
}

fn continuation(curve: Curve, at_start: bool) -> Curve {
    match curve {
        Curve::Line { start, end } => {
            let (anchor, previous) = if at_start { (start, end) } else { (end, start) };
            // The diagonal of the full authored Sketch range is shorter than this ray.
            const MAX_REACH: f64 = 3_000.;
            Curve::Line {
                start: anchor,
                end: anchor + (anchor - previous).normalize() * MAX_REACH,
            }
        }
        Curve::Circular {
            center,
            radius,
            start_angle,
            sweep,
        } => {
            let (start_angle, sign) = if at_start {
                (start_angle, -sweep.signum())
            } else {
                (start_angle + sweep, sweep.signum())
            };
            Curve::Circular {
                center,
                radius,
                start_angle,
                sweep: (TAU - sweep.abs()) * sign,
            }
        }
    }
}
