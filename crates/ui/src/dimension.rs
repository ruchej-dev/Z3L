//! The dimension tools: the document-free state of a dimension being placed by clicks.
//!
//! A dimension is authored by its own click sequence and written by one `dimension.create`
//! command, so the draft is view state like the ruler and the drawing tool: it holds the points
//! clicked, the hint of the curve a radial tool named, and the live placement the pointer moves.
//! The shape is always derived from the same model records the command will store, so a preview
//! and the committed dimension cannot disagree.
//!
//! Changes when: a dimension kind gains a tool, or its click sequence or placement rule changes.

use model::{
    Anchor, DEFAULT_DIMENSION_OFFSET, DimensionKind, DimensionPlacement, DimensionStyle, LinearArrangement,
    LinearOrientation, Project,
};
use text::Message;
use units::{Degrees, Length};

/// How a linear or ordinate dimension chooses its world direction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DimensionOrientation {
    /// Horizontal or vertical by the dominant span of the measured points.
    #[default]
    Smart,
    /// The world X direction.
    Horizontal,
    /// The world Y direction.
    Vertical,
    /// Along the straight line joining the measured points.
    Aligned,
}

impl DimensionOrientation {
    /// The word the ribbon and the card print.
    pub const fn label(self) -> Message {
        match self {
            Self::Smart => Message::DimensionSmart,
            Self::Horizontal => Message::DimensionHorizontal,
            Self::Vertical => Message::DimensionVertical,
            Self::Aligned => Message::DimensionAligned,
        }
    }
}

/// One of the CAD dimension tools.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DimensionTool {
    /// A single linear dimension.
    Linear(DimensionOrientation),
    /// Several sizes stacked from one base anchor.
    Baseline(DimensionOrientation),
    /// Consecutive linear sizes sharing extension lines.
    Chain(DimensionOrientation),
    /// The angle between two rays meeting at a vertex.
    Angular,
    /// The radius of one circle or arc.
    Radius,
    /// The diameter of one circle or arc.
    Diameter,
    /// The arc length of one circle or arc.
    ArcLength,
    /// An ordinate size from a datum to one point.
    Ordinate(DimensionOrientation),
}

impl DimensionTool {
    /// The tool's name in the ribbon, tool card and status hints.
    pub const fn label(self) -> Message {
        match self {
            Self::Linear(DimensionOrientation::Smart) => Message::ToolDimensionLinear,
            Self::Linear(o) => o.label(),
            Self::Baseline(_) => Message::ToolDimensionBaseline,
            Self::Chain(_) => Message::ToolDimensionChain,
            Self::Angular => Message::ToolDimensionAngular,
            Self::Radius => Message::ToolDimensionRadius,
            Self::Diameter => Message::ToolDiameter,
            Self::ArcLength => Message::ToolDimensionArcLength,
            Self::Ordinate(_) => Message::ToolDimensionOrdinate,
        }
    }

    /// Whether this tool picks one analytic curve instead of points.
    pub const fn is_curve(self) -> bool {
        matches!(self, Self::Radius | Self::Diameter | Self::ArcLength)
    }

    /// Whether the tool stacks several sizes over a growing point list.
    pub const fn is_multi(self) -> bool {
        matches!(self, Self::Baseline(_) | Self::Chain(_))
    }

    /// The number of points a point tool needs before it enters placement, when it is fixed.
    pub const fn required_points(self) -> Option<usize> {
        match self {
            Self::Linear(_) | Self::Ordinate(_) => Some(2),
            Self::Angular => Some(3),
            Self::Baseline(_) | Self::Chain(_) | Self::Radius | Self::Diameter | Self::ArcLength => None,
        }
    }

    /// The orientation the tool records in its kind.
    pub const fn orientation(self) -> DimensionOrientation {
        match self {
            Self::Linear(o) | Self::Baseline(o) | Self::Chain(o) | Self::Ordinate(o) => o,
            Self::Angular | Self::Radius | Self::Diameter | Self::ArcLength => DimensionOrientation::Smart,
        }
    }

    /// The arrangement a linear tool records.
    pub const fn arrangement(self) -> LinearArrangement {
        match self {
            Self::Baseline(_) => LinearArrangement::Baseline,
            Self::Chain(_) => LinearArrangement::Chain,
            _ => LinearArrangement::Single,
        }
    }
}

/// What one click or key did to a live dimension draft.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DimensionEvent {
    /// The click placed a point or a curve and the draft keeps collecting or placing.
    Continue,
    /// The gesture is ready to write one `dimension.create`.
    Commit,
    /// The click cannot extend the draft.
    Ignored,
}

/// A dimension being placed by the pointer, before its one command.
#[derive(Clone, Debug, PartialEq)]
pub struct DimensionDraft {
    tool: DimensionTool,
    points: Vec<[Length; 3]>,
    curve: Option<(model::Id, u32)>,
    cursor: Option<[Length; 3]>,
    placing: bool,
    style: DimensionStyle,
    placement: DimensionPlacement,
}

impl DimensionDraft {
    /// A fresh draft for one tool.
    pub fn new(tool: DimensionTool) -> Self {
        Self {
            tool,
            points: Vec::new(),
            curve: None,
            cursor: None,
            placing: false,
            style: DimensionStyle::default(),
            placement: DimensionPlacement::default(),
        }
    }

    /// The tool this draft runs.
    pub const fn tool(&self) -> DimensionTool {
        self.tool
    }

    /// The style the committed dimension starts with.
    pub const fn style(&self) -> &DimensionStyle {
        &self.style
    }

    /// The live placement the preview shows.
    pub const fn placement(&self) -> &DimensionPlacement {
        &self.placement
    }

    /// The points clicked so far.
    pub fn points(&self) -> &[[Length; 3]] {
        &self.points
    }

    /// The curve the radial tool picked, once picked.
    pub const fn curve(&self) -> Option<(model::Id, u32)> {
        self.curve
    }

    /// Whether the draft is waiting for the placement pointer or key.
    pub const fn is_placing(&self) -> bool {
        self.placing
    }

    /// Clears the points and placement so the tool can place another dimension.
    pub fn reset(&mut self) {
        self.points.clear();
        self.curve = None;
        self.cursor = None;
        self.placing = false;
        self.style = DimensionStyle::default();
        self.placement = DimensionPlacement::default();
    }

    /// Follows the pointer, updating the live placement when the draft is placing.
    pub fn cursor(&mut self, project: &Project, point: [Length; 3]) {
        self.cursor = Some(point);
        if self.placing
            && let Some((kind, anchors)) = self.preview_parts()
            && let Some(placement) = placement_for(project, kind, &anchors, Some(point), self.placement.leader_angle)
        {
            self.placement = placement;
        }
    }

    /// Places one clicked point.
    pub fn click_point(&mut self, project: &Project, point: [Length; 3]) -> DimensionEvent {
        if self.placing {
            self.cursor(project, point);
            return DimensionEvent::Commit;
        }
        if self.tool.is_curve() {
            return DimensionEvent::Ignored;
        }
        self.points.push(point);
        self.cursor = Some(point);
        let ready = self.tool.required_points().is_some_and(|need| self.points.len() >= need);
        if ready {
            self.placing = true;
            if let Some((kind, anchors)) = self.preview_parts()
                && let Some(placement) =
                    placement_for(project, kind, &anchors, Some(point), self.placement.leader_angle)
            {
                self.placement = placement;
            }
            return DimensionEvent::Continue;
        }
        DimensionEvent::Continue
    }

    /// Picks one curve for a radial or arc-length tool.
    pub fn click_curve(&mut self, project: &Project, node: model::Id, curve: u32) -> DimensionEvent {
        if !self.tool.is_curve() || self.placing {
            return DimensionEvent::Ignored;
        }
        let anchor = Anchor::NodeCurve { node, curve };
        let Ok(resolved) = project.resolve_anchor(&anchor) else {
            return DimensionEvent::Ignored;
        };
        let Some(_) = resolved.as_curve() else {
            return DimensionEvent::Ignored;
        };
        self.curve = Some((node, curve));
        self.placing = true;
        if let Some((kind, anchors)) = self.preview_parts()
            && let Some(placement) = placement_for(project, kind, &anchors, self.cursor, self.placement.leader_angle)
        {
            self.placement = placement;
        }
        DimensionEvent::Continue
    }

    /// Applies Enter: commit when the draft has enough geometry, otherwise ignore.
    pub fn enter(&self, project: &Project) -> DimensionEvent {
        if self.draft_create(project).is_ok() { DimensionEvent::Commit } else { DimensionEvent::Ignored }
    }

    /// The kind and ordered anchors of the draft as it stands, including a live cursor point.
    fn preview_parts(&self) -> Option<(DimensionKind, Vec<Anchor>)> {
        let kind = self.kind_for(&self.points)?;
        let anchors = if self.tool.is_curve() {
            let (node, curve) = self.curve?;
            vec![Anchor::NodeCurve { node, curve }]
        } else {
            let mut points = self.points.clone();
            if let Some(cursor) = self.cursor {
                let enough = match self.tool.required_points() {
                    Some(need) => points.len() < need,
                    None => !self.placing && !points.is_empty(),
                };
                if enough && points.last() != Some(&cursor) {
                    points.push(cursor);
                }
            }
            points.into_iter().map(|point| Anchor::Free { point }).collect()
        };
        Some((kind, anchors))
    }

    /// The dimension kind for the clicked points and tool.
    pub fn kind_for(&self, points: &[[Length; 3]]) -> Option<DimensionKind> {
        match self.tool {
            DimensionTool::Linear(o) => Some(DimensionKind::Linear {
                orientation: resolve_orientation(o, points),
                arrangement: LinearArrangement::Single,
            }),
            DimensionTool::Baseline(o) => Some(DimensionKind::Linear {
                orientation: resolve_orientation(o, points),
                arrangement: LinearArrangement::Baseline,
            }),
            DimensionTool::Chain(o) => Some(DimensionKind::Linear {
                orientation: resolve_orientation(o, points),
                arrangement: LinearArrangement::Chain,
            }),
            DimensionTool::Angular => Some(DimensionKind::Angular),
            DimensionTool::Radius => Some(DimensionKind::Radius),
            DimensionTool::Diameter => Some(DimensionKind::Diameter),
            DimensionTool::ArcLength => Some(DimensionKind::ArcLength),
            DimensionTool::Ordinate(o) => Some(DimensionKind::Ordinate { orientation: resolve_orientation(o, points) }),
        }
    }

    /// Builds the model parts a preview or the commit command reads.
    pub fn parts(&self) -> Option<(DimensionKind, Vec<Anchor>, DimensionStyle, DimensionPlacement)> {
        let (kind, anchors) = self.preview_parts()?;
        Some((kind, anchors, self.style.clone(), self.placement.clone()))
    }

    /// Builds the one `dimension.create` command this draft commits.
    pub fn draft_create(&self, project: &Project) -> Result<engine::DimensionCreate, String> {
        if !self.placing && !self.tool.is_multi() {
            return Err(self.tool.label().text(text::Lang::En).to_owned());
        }
        if self.tool.is_multi() && self.points.len() < 2 {
            return Err(Message::DimensionStepNextPoint.text(text::Lang::En).to_owned());
        }
        let (kind, anchors) = self.preview_parts().ok_or_else(|| "the dimension is incomplete".to_owned())?;
        let placement = placement_for(project, kind, &anchors, self.cursor, self.placement.leader_angle)
            .unwrap_or_else(|| self.placement.clone());
        let candidate = model::Dimension::new(
            model::Id::new(1).ok_or_else(|| "invalid preview id".to_owned())?,
            kind,
            anchors.clone(),
            self.style.clone(),
            placement.clone(),
            None,
        );
        candidate.validate().map_err(|error| error.to_string())?;
        for anchor in &anchors {
            project.resolve_anchor(anchor).map_err(|error| error.to_string())?;
        }
        Ok(engine::DimensionCreate { kind, anchors, style: self.style.clone(), placement, value_override: None })
    }
}

/// Resolves a tool's orientation mode against the points it measures.
pub fn resolve_orientation(orientation: DimensionOrientation, points: &[[Length; 3]]) -> LinearOrientation {
    match orientation {
        DimensionOrientation::Horizontal => LinearOrientation::Horizontal,
        DimensionOrientation::Vertical => LinearOrientation::Vertical,
        DimensionOrientation::Aligned => LinearOrientation::Aligned,
        DimensionOrientation::Smart => {
            let (Some(first), Some(last)) = (points.first(), points.last()) else {
                return LinearOrientation::Horizontal;
            };
            let dx = first[0].micrometres().abs_diff(last[0].micrometres());
            let dy = first[1].micrometres().abs_diff(last[1].micrometres());
            if dy > dx { LinearOrientation::Vertical } else { LinearOrientation::Horizontal }
        }
    }
}

/// Computes the live placement of a draft from the pointer point.
pub fn placement_for(
    project: &Project,
    kind: DimensionKind,
    anchors: &[Anchor],
    cursor: Option<[Length; 3]>,
    previous_leader: Degrees,
) -> Option<DimensionPlacement> {
    let mut placement = DimensionPlacement {
        offset: DEFAULT_DIMENSION_OFFSET,
        text_offset: Length::ZERO,
        leader_angle: previous_leader,
    };
    let Some(cursor_point) = cursor else {
        return Some(placement);
    };
    let cursor_mm =
        [cursor_point[0].millimetres_f64(), cursor_point[1].millimetres_f64(), cursor_point[2].millimetres_f64()];
    match kind {
        DimensionKind::Linear { orientation, .. } | DimensionKind::Ordinate { orientation } => {
            let mut points = Vec::new();
            for anchor in anchors {
                let resolved = project.resolve_anchor(anchor).ok()?;
                if let Some(point) = resolved.as_point() {
                    points.push(point.world_mm);
                } else if let Some(edge) = resolved.as_edge() {
                    points.push(edge.start_mm);
                }
            }
            if points.len() < 2 {
                return Some(placement);
            }
            let first = points[0];
            let last = *points.last().unwrap_or(&points[0]);
            let start = if matches!(orientation, LinearOrientation::Aligned) || points.len() <= 2 {
                first
            } else {
                let base = first;
                points.iter().skip(1).fold(base, |far, point| {
                    let a = [point[0] - base[0], point[1] - base[1], point[2] - base[2]];
                    let b = [far[0] - base[0], far[1] - base[1], far[2] - base[2]];
                    if a[0] * a[0] + a[1] * a[1] > b[0] * b[0] + b[1] * b[1] { *point } else { far }
                })
            };
            let _ = last;
            let normal = match orientation {
                LinearOrientation::Horizontal => [0.0, 1.0, 0.0],
                LinearOrientation::Vertical => [1.0, 0.0, 0.0],
                LinearOrientation::Aligned => {
                    let delta = [end_mm(&points).0 - start[0], end_mm(&points).1 - start[1], 0.0];
                    let length = (delta[0] * delta[0] + delta[1] * delta[1]).sqrt();
                    if length > 1e-9 { [delta[1] / length, -delta[0] / length, 0.0] } else { [0.0, 1.0, 0.0] }
                }
            };
            let offset = (cursor_mm[0] - start[0]) * normal[0] + (cursor_mm[1] - start[1]) * normal[1];
            if offset.is_finite() {
                placement.offset = Length::from_millimetres_f64(offset)?;
            }
            Some(placement)
        }
        DimensionKind::Angular => {
            let vertex = project.resolve_anchor(anchors.first()?).ok()?.as_point()?.world_mm;
            let dx = cursor_mm[0] - vertex[0];
            let dy = cursor_mm[1] - vertex[1];
            let radius = (dx * dx + dy * dy).sqrt();
            if radius.is_finite() {
                placement.offset = Length::from_millimetres_f64(radius)?.max_magnitude(DEFAULT_DIMENSION_OFFSET);
            }
            Some(placement)
        }
        DimensionKind::Radius | DimensionKind::Diameter | DimensionKind::ArcLength => {
            let curve = project.resolve_anchor(anchors.first()?).ok()?.as_curve()?;
            let local = curve.placement.inverse().ok()?.transform_point(geom::DVec3::new(
                cursor_mm[0],
                cursor_mm[1],
                cursor_mm[2],
            ));
            if local.x.is_finite() && local.y.is_finite() && (local.x != 0.0 || local.y != 0.0) {
                placement.leader_angle = Degrees::from_radians(local.y.atan2(local.x))?;
            }
            Some(placement)
        }
    }
}

fn end_mm(points: &[[f64; 3]]) -> (f64, f64) {
    let first = points[0];
    let mut far = (first[0], first[1]);
    let mut best = 0.0;
    for point in points.iter().skip(1) {
        let dx = point[0] - first[0];
        let dy = point[1] - first[1];
        let d = dx * dx + dy * dy;
        if d >= best {
            best = d;
            far = (point[0], point[1]);
        }
    }
    far
}

#[allow(dead_code, reason = "the magnitude helper keeps placement offsets readable")]
trait LengthMagnitude {
    fn max_magnitude(self, floor: Length) -> Length;
}

impl LengthMagnitude for Length {
    fn max_magnitude(self, floor: Length) -> Length {
        if self.micrometres().abs() < floor.micrometres().abs() { floor } else { self }
    }
}

/// What a pointer frame of a dimension tool did, for the shell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DimensionAction {
    /// Nothing was committed.
    #[default]
    None,
    /// The click committed the draft and asks for one `dimension.create`.
    Commit,
}
