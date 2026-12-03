//! Coordinate equality for the straight edges of one ordered sketch contour.

use super::types::CadLength;
use alloc::vec::Vec;
use core::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CadContourAxis {
    Horizontal,
    Vertical,
}

impl CadContourAxis {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "horizontal" => Some(Self::Horizontal),
            "vertical" => Some(Self::Vertical),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Horizontal => "horizontal",
            Self::Vertical => "vertical",
        }
    }

    /// The shared coordinate, indexed in sketch-local [X, Y] order.
    pub const fn coordinate(self) -> usize {
        match self {
            Self::Horizontal => 1,
            Self::Vertical => 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CadContourSegment {
    /// The next segment's start is this segment's end, including at closure.
    /// An omitted coordinate inherits the one authored value in its group.
    pub start: [Option<CadLength>; 2],
    /// A point on a circular arc. An absent point specifies a straight segment.
    pub through: Option<[CadLength; 2]>,
    /// This straight segment shares one of its coordinates with the next start.
    pub axis: Option<CadContourAxis>,
}

impl CadContourSegment {
    pub fn unconstrained(start: [CadLength; 2], through: Option<[CadLength; 2]>) -> Self {
        Self {
            start: start.map(Some),
            through,
            axis: None,
        }
    }
}

/// A closed ordered contour with exactly one authored value per coordinate group.
#[derive(Clone, Debug, PartialEq)]
pub struct CadContour {
    segments: Vec<CadContourSegment>,
    anchors: Vec<[usize; 2]>,
}

impl CadContour {
    pub const MIN_SEGMENTS: usize = 2;
    pub const MAX_SEGMENTS: usize = 64;

    pub fn new(segments: Vec<CadContourSegment>) -> Result<Self, CadContourError> {
        if !(Self::MIN_SEGMENTS..=Self::MAX_SEGMENTS).contains(&segments.len()) {
            return Err(CadContourError::SegmentCount);
        }
        if segments.len() == Self::MIN_SEGMENTS
            && segments.iter().all(|segment| segment.through.is_none())
        {
            return Err(CadContourError::TwoLines);
        }
        if let Some(segment) = segments
            .iter()
            .position(|segment| segment.through.is_some() && segment.axis.is_some())
        {
            return Err(CadContourError::ArcAxis { segment });
        }
        let groups = coordinate_groups(&segments);
        let mut drivers = vec![[None; 2]; segments.len()];
        for (segment, (record, groups)) in segments.iter().zip(&groups).enumerate() {
            for (coordinate, (value, &group)) in record.start.iter().zip(groups).enumerate() {
                if value.is_some()
                    && let Some(previous) = drivers[group][coordinate].replace(segment)
                {
                    return Err(CadContourError::MultipleAnchors {
                        segment,
                        previous,
                        coordinate,
                    });
                }
            }
        }
        let mut anchors = Vec::with_capacity(segments.len());
        for [x, y] in groups {
            let anchor = |segment: usize, coordinate: usize| {
                drivers[segment][coordinate].ok_or(CadContourError::MissingAnchor {
                    segment,
                    coordinate,
                })
            };
            anchors.push([anchor(x, 0)?, anchor(y, 1)?]);
        }
        Ok(Self { segments, anchors })
    }

    pub fn segments(&self) -> &[CadContourSegment] {
        &self.segments
    }

    pub(super) fn line_end_mut(&mut self, index: usize) -> [&mut CadLength; 2] {
        let next = (index + 1) % self.segments.len();
        self.segments[next]
            .start
            .each_mut()
            .map(|coordinate| coordinate.as_mut().expect("independent contour endpoint"))
    }

    /// The authored X and Y vertex indices for a given start.
    pub fn anchors(&self, vertex: usize) -> Option<[usize; 2]> {
        self.anchors.get(vertex).copied()
    }

    /// The complete sketch-local starts and optional arc through points in metres.
    pub fn evaluated_segments(
        &self,
    ) -> impl ExactSizeIterator<Item = ([f64; 2], Option<[f64; 2]>)> + '_ {
        self.segments
            .iter()
            .zip(&self.anchors)
            .map(|(segment, &[x, y])| {
                (
                    [
                        self.anchor_value(x, 0).metres(),
                        self.anchor_value(y, 1).metres(),
                    ],
                    segment
                        .through
                        .as_ref()
                        .map(|point| point.each_ref().map(CadLength::metres)),
                )
            })
    }

    /// Link the line's endpoints along one coordinate, or free a previously linked line.
    /// Detaching keeps the current geometry. Linking preserves an existing formula as the driver.
    pub fn with_line_axis(
        &self,
        index: usize,
        axis: Option<CadContourAxis>,
    ) -> Result<Self, CadContourError> {
        let current = self
            .segments
            .get(index)
            .ok_or(CadContourError::SegmentIndex)?;
        if current.axis == axis {
            return Ok(self.clone());
        }
        if current.through.is_some() {
            return Err(CadContourError::ArcAxis { segment: index });
        }
        let mut segments = self.segments.clone();
        let next = (index + 1) % segments.len();
        segments[index].axis = None;
        if let Some(previous) = current.axis {
            let coordinate = previous.coordinate();
            let groups = coordinate_groups(&segments);
            if groups[index][coordinate] != groups[next][coordinate] {
                let anchor = self.anchors[index][coordinate];
                let detached = if groups[index][coordinate] == groups[anchor][coordinate] {
                    next
                } else {
                    index
                };
                let value = self.anchor_value(anchor, coordinate).metres();
                segments[detached].start[coordinate] = CadLength::literal_metres(value);
            }
        }
        if let Some(axis) = axis {
            // Removal and addition affect different coordinates when changing the constraint.
            let coordinate = axis.coordinate();
            let start = self.anchors[index][coordinate];
            let end = self.anchors[next][coordinate];
            if start != end {
                let start_value = self.anchor_value(start, coordinate);
                let end_value = self.anchor_value(end, coordinate);
                let follower = match (start_value.is_literal(), end_value.is_literal()) {
                    (true, false) => start,
                    (false, false) if start_value.expression() != end_value.expression() => {
                        return Err(CadContourError::ConflictingExpressions {
                            segment: index,
                            coordinate,
                        });
                    }
                    _ => end,
                };
                segments[follower].start[coordinate] = None;
            }
        }
        segments[index].axis = axis;
        Self::new(segments)
    }

    fn anchor_value(&self, vertex: usize, coordinate: usize) -> &CadLength {
        self.segments[vertex].start[coordinate]
            .as_ref()
            .expect("a contour anchor always has an authored coordinate")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CadContourError {
    SegmentCount,
    SegmentIndex,
    TwoLines,
    ArcAxis {
        segment: usize,
    },
    MissingAnchor {
        segment: usize,
        coordinate: usize,
    },
    MultipleAnchors {
        segment: usize,
        previous: usize,
        coordinate: usize,
    },
    ConflictingExpressions {
        segment: usize,
        coordinate: usize,
    },
}

impl CadContourError {
    pub fn segment(self) -> Option<usize> {
        match self {
            Self::SegmentCount | Self::SegmentIndex | Self::TwoLines => None,
            Self::ArcAxis { segment }
            | Self::MissingAnchor { segment, .. }
            | Self::MultipleAnchors { segment, .. }
            | Self::ConflictingExpressions { segment, .. } => Some(segment),
        }
    }

    pub fn field(self) -> Option<&'static str> {
        match self {
            Self::SegmentCount | Self::SegmentIndex | Self::TwoLines => None,
            Self::ArcAxis { .. } => Some("axis"),
            Self::MissingAnchor { coordinate, .. }
            | Self::MultipleAnchors { coordinate, .. }
            | Self::ConflictingExpressions { coordinate, .. } => {
                ["x", "y"].get(coordinate).copied()
            }
        }
    }
}

impl fmt::Display for CadContourError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SegmentCount => write!(
                f,
                "A contour requires {} to {} ordered segments",
                CadContour::MIN_SEGMENTS,
                CadContour::MAX_SEGMENTS,
            ),
            Self::SegmentIndex => f.write_str("Choose a segment in this contour"),
            Self::TwoLines => f.write_str("A two-segment contour requires an arc"),
            Self::ArcAxis { .. } => {
                f.write_str("Only a straight line can share an axis coordinate")
            }
            Self::MissingAnchor { .. } => {
                let field = self.field().unwrap_or("unknown");
                write!(f, "The {field} coordinate group needs one authored value")
            }
            Self::MultipleAnchors { previous, .. } => {
                let field = self.field().unwrap_or("unknown");
                write!(
                    f,
                    "The {field} coordinate is already authored at segment {}",
                    previous + 1,
                )
            }
            Self::ConflictingExpressions { .. } => {
                let field = self.field().unwrap_or("unknown");
                write!(
                    f,
                    "Linking would replace one of two different {field} expressions"
                )
            }
        }
    }
}

impl core::error::Error for CadContourError {}

/// Each group's representative is the lowest vertex index, independent of its authored anchor.
fn coordinate_groups(segments: &[CadContourSegment]) -> Vec<[usize; 2]> {
    let count = segments.len();
    let mut groups = (0..count).map(|index| [index; 2]).collect::<Vec<_>>();
    for (index, segment) in segments.iter().enumerate() {
        let Some(axis) = segment.axis else { continue };
        let coordinate = axis.coordinate();
        let start = representative(&groups, index, coordinate);
        let end = representative(&groups, (index + 1) % count, coordinate);
        groups[start.max(end)][coordinate] = start.min(end);
    }
    for index in 0..count {
        groups[index] =
            std::array::from_fn(|coordinate| representative(&groups, index, coordinate));
    }
    groups
}

fn representative(parents: &[[usize; 2]], mut index: usize, coordinate: usize) -> usize {
    while parents[index][coordinate] != index {
        index = parents[index][coordinate];
    }
    index
}
