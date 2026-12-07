//! Pick and preview an exact parallel copy of Sketch geometry.
use super::{
    Fields, Profile, drawing,
    profile_fields::Outline,
    profile_selection::{innermost, inside_outline},
};
use crate::{
    construction::cad_task,
    source::{CadLength, CadProfile, OffsetGeometry, SketchPath, path_curves},
    ui::theme,
};
use bevy_egui::egui;
use phoxal_geometry::sketch::{Boundary, Curve, Point2, offset_curves, profile_curves};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    Profile(usize, Option<usize>),
    Path(usize),
    Guide(usize),
}

pub(super) struct Output {
    pub source: Source,
    pub edge: Option<usize>,
    pub distance: CadLength,
    pub drawing: drawing::Output,
}

pub(super) struct Target {
    source: Source,
    label: String,
    curves: Vec<Curve>,
    profile: Option<CadProfile>,
}

impl Target {
    pub(super) fn profile(source: Source, label: String, profile: CadProfile) -> Option<Self> {
        Some(Self {
            source,
            label,
            curves: profile_curves(&profile)?,
            profile: Some(profile),
        })
    }

    pub(super) fn path(source: Source, label: String, path: SketchPath) -> Option<Self> {
        Some(Self {
            source,
            label,
            curves: path_curves(&path)?,
            profile: None,
        })
    }

    pub(super) fn guide(source: Source, label: String, endpoints: [[f64; 2]; 2]) -> Option<Self> {
        Some(Self {
            source,
            label,
            curves: vec![Curve::segment(
                endpoints[0].into(),
                None,
                endpoints[1].into(),
            )?],
            profile: None,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Pick {
    target: usize,
    edge: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    OneSide,
    TwoSides,
    Symmetric,
}

pub(super) struct Session {
    targets: Vec<Target>,
    picked: Option<Pick>,
    picking: bool,
    single_curve: bool,
    direction: Direction,
    reverse: bool,
    distance: f64,
    other_distance: f64,
    fields: Fields,
}

impl Session {
    pub(super) fn new(targets: Vec<Target>, selected: Option<(Source, Option<usize>)>) -> Self {
        let picked = selected.and_then(|(source, edge)| {
            let target = targets.iter().position(|target| target.source == source)?;
            let edge = edge.filter(|&edge| edge < targets[target].curves.len());
            Some(Pick { target, edge })
        });
        Self {
            targets,
            picked,
            picking: picked.is_none(),
            single_curve: false,
            direction: Direction::OneSide,
            reverse: false,
            distance: 0.001,
            other_distance: 0.001,
            fields: Fields::default(),
        }
    }

    pub(super) fn panel(
        &mut self,
        ui: &mut egui::Ui,
        counts: [usize; 3],
        error: Option<&str>,
    ) -> cad_task::Actions {
        let mut ready = false;
        cad_task::body(ui, |ui| {
            let target = self.picked.map(|pick| &self.targets[pick.target]);
            let label = target.map_or("Select a line, arc, path, or profile", |target| {
                &target.label
            });
            if cad_task::selection(ui, "Geometry", label, true, self.picking) {
                self.picking = true;
            }
            if let Some(target) = target {
                if target.curves.len() > 1 && self.picked.is_some_and(|pick| pick.edge.is_some()) {
                    ui.checkbox(&mut self.single_curve, "Offset only the picked edge");
                }
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.direction, Direction::OneSide, "One side");
                    ui.selectable_value(&mut self.direction, Direction::TwoSides, "Two sides");
                    ui.selectable_value(&mut self.direction, Direction::Symmetric, "Symmetric");
                });
                self.fields.valid = true;
                let first = if self.direction == Direction::TwoSides {
                    "First distance"
                } else {
                    "Distance"
                };
                self.distance = super::sketch_size(
                    ui,
                    &mut self.fields,
                    "offset-distance",
                    first,
                    self.distance,
                );
                if self.direction == Direction::TwoSides {
                    self.other_distance = super::sketch_size(
                        ui,
                        &mut self.fields,
                        "offset-other-distance",
                        "Other distance",
                        self.other_distance,
                    );
                }
                if self.direction != Direction::Symmetric {
                    let axis = if self.single_curve || target.profile.is_none() {
                        "Switch side"
                    } else if self.direction == Direction::OneSide {
                        "Offset inward"
                    } else {
                        "Offset inward first"
                    };
                    ui.checkbox(&mut self.reverse, axis);
                }
                if !self.picking {
                    match self.outputs(counts) {
                        Ok(_) => ready = true,
                        Err(reason) => {
                            ui.colored_label(theme::WARNING.color(), reason);
                        }
                    }
                }
            }
            if self.picking {
                ui.weak("Pick the geometry directly in the viewport.");
            }
            if let Some(error) = error {
                ui.colored_label(theme::ERROR.color(), error);
            }
        });
        let mut actions = cad_task::actions(ui, "Add Offset", ready);
        actions.accept |= ready
            && !ui.ctx().egui_wants_keyboard_input()
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        actions
    }

    pub(super) fn outputs(&self, counts: [usize; 3]) -> Result<Vec<Output>, String> {
        let target = self
            .picked
            .map(|pick| &self.targets[pick.target])
            .ok_or("Select Sketch geometry.")?;
        if self.picking || !self.fields.valid {
            return Err("Select geometry and enter a valid distance.".into());
        }
        let (curves, closed) = self.geometry().ok_or("Select Sketch geometry.")?;
        let added = if self.direction == Direction::OneSide {
            1
        } else {
            2
        };
        let remaining = match target.source {
            Source::Guide(_) => counts[2],
            _ if closed => counts[0],
            _ => counts[1],
        };
        if remaining < added {
            return Err("Remove unused Sketch geometry to make room for the offset.".into());
        }
        let edge = self
            .picked
            .and_then(|pick| pick.edge)
            .filter(|_| self.single_curve && target.curves.len() > 1);
        self.parallels(curves, closed)?
            .into_iter()
            .map(|(distance, parallel)| {
                Ok(Output {
                    source: target.source,
                    edge,
                    distance: super::literal_length(distance)?,
                    drawing: output(&parallel, closed, target)?,
                })
            })
            .collect()
    }

    pub(super) fn canvas(&mut self, view: &Outline, pointer: Option<egui::Pos2>, clicked: bool) {
        if self.picking
            && let Some(pick) = pointer.and_then(|pointer| self.hit(view, pointer))
        {
            if clicked {
                self.single_curve &= pick.edge.is_some();
                self.picked = Some(pick);
                self.picking = false;
            } else {
                let target = &self.targets[pick.target];
                paint(view, &target.curves, theme::ACCENT.color(), 2.);
            }
        }
        if !self.picking
            && let Some((curves, closed)) = self.geometry()
        {
            let accent = theme::ACCENT.color();
            paint(view, curves, accent.gamma_multiply(0.7), 1.5);
            if self.fields.valid
                && let Ok(parallels) = self.parallels(curves, closed)
            {
                for (_, parallel) in parallels {
                    paint(view, &parallel, accent, 2.5);
                }
            }
        }
    }

    fn geometry(&self) -> Option<(&[Curve], bool)> {
        let picked = self.picked?;
        let target = &self.targets[picked.target];
        if self.single_curve
            && target.curves.len() > 1
            && let Some(edge) = picked.edge
        {
            Some((&target.curves[edge..=edge], false))
        } else {
            Some((&target.curves, target.profile.is_some()))
        }
    }

    fn parallels(&self, curves: &[Curve], closed: bool) -> Result<Vec<(f64, Vec<Curve>)>, String> {
        let sign = if closed && oriented_area(curves) > 0. {
            -1.
        } else {
            1.
        };
        let sign = if self.reverse && self.direction != Direction::Symmetric {
            -sign
        } else {
            sign
        };
        let first = self.distance * sign;
        let second = match self.direction {
            Direction::OneSide => None,
            Direction::TwoSides => Some(-self.other_distance * sign),
            Direction::Symmetric => Some(-first),
        };
        std::iter::once(first)
            .chain(second)
            .map(|distance| {
                offset_curves(curves, closed, distance)
                    .map(|curves| (distance, curves))
                    .map_err(|error| error.message().into())
            })
            .collect()
    }

    fn hit(&self, view: &Outline, pointer: egui::Pos2) -> Option<Pick> {
        let point = Point2::from(view.unproject(pointer));
        let edge = self
            .targets
            .iter()
            .enumerate()
            .flat_map(|(target, geometry)| {
                geometry
                    .curves
                    .iter()
                    .enumerate()
                    .map(move |(edge, curve)| {
                        let closest = curve.point(curve.closest(point)).to_array();
                        (
                            Pick {
                                target,
                                edge: Some(edge),
                            },
                            view.project(closest).distance_sq(pointer),
                        )
                    })
            })
            .filter(|&(_, distance)| distance < 8_f32.powi(2))
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(pick, _)| pick);
        edge.or_else(|| {
            let candidates = self
                .targets
                .iter()
                .enumerate()
                .filter_map(|(index, target)| {
                    let profile = target.profile.as_ref()?;
                    let outline = super::outline(profile);
                    let boundary = Boundary::new(profile)?;
                    inside_outline(&outline, point.to_array()).then_some((index, boundary))
                })
                .collect::<Vec<_>>();
            let (indices, boundaries): (Vec<_>, Vec<_>) = candidates.into_iter().unzip();
            Some(Pick {
                target: indices[innermost(&boundaries)?],
                edge: None,
            })
        })
    }
}

fn oriented_area(curves: &[Curve]) -> f64 {
    let origin = curves[0].point(0.);
    curves
        .iter()
        .map(|curve| {
            let chord = (curve.point(0.) - origin).perp_dot(curve.point(1.) - origin);
            match curve {
                Curve::Line { .. } => chord,
                Curve::Circular { radius, sweep, .. } => {
                    chord + radius * radius * (sweep - sweep.sin())
                }
            }
        })
        .sum()
}

fn paint(view: &Outline, curves: &[Curve], color: egui::Color32, width: f32) {
    for curve in curves {
        view.painter.add(egui::Shape::line(
            curve
                .outline(0. ..=1.)
                .map(|point| view.project(point.to_array()))
                .collect(),
            egui::Stroke::new(width, color),
        ));
    }
}

fn output(curves: &[Curve], closed: bool, target: &Target) -> Result<drawing::Output, String> {
    let geometry = match (closed, target.profile.as_ref(), target.source) {
        (true, Some(profile), _) => OffsetGeometry::profile(profile, curves)?,
        (_, _, Source::Guide(_)) => OffsetGeometry::guide(curves)?,
        _ => OffsetGeometry::path(curves)?,
    };
    let metres = |point: &[CadLength; 2]| point.each_ref().map(CadLength::metres);
    Ok(match geometry {
        OffsetGeometry::Line(start, end) => drawing::Output::ConstructionLine {
            start: metres(&start),
            end: metres(&end),
        },
        OffsetGeometry::Path(start, segments) => drawing::Output::OpenPath { start, segments },
        OffsetGeometry::Profile(profile) => drawing::Output::Profile {
            center: super::cutouts::shape_center(&profile).map_or([0.; 2], metres),
            shape: Profile::from_cad(&profile),
        },
    })
}
