//! The ribbon's map: five tabs, their groups, and the tools inside them.
//!
//! The map is data (`plan/notes/U68.md` holds the approved one). A tab is a noun that names the
//! domain — *Sketch, Model, Furniture, Scene, View* — a group is one operation class under it, a tool
//! is one command and a variant is one input method of that command; [`super::list`] draws them as
//! the list a cell opens, and each row is one [`Method`]. Every level
//! carries a namespaced id: `sketch`, `sketch.create`, `sketch.create.line`,
//! `sketch.create.circle.three-points`, so a saved layout, a settings value or an agent never depends
//! on a position in the table.
//!
//! The table holds order, words, artwork and ids — never behaviour. What a tool *does* is
//! [`ToolKind`], a small enum the renderer matches once; whether it can run right now is decided
//! against the [`super::RibbonContext`] at draw time. A tool whose command does not exist yet is
//! *planned*: it stays in the table so the map reads whole, and both it and a group of only planned
//! tools are skipped, so a tab with nothing live is not drawn.
//!
//! Every row is a constant, so the ribbon allocates nothing to read the map.

use engine::{ContourOp, PrimitiveKind};
use text::Message;

use crate::dimension::{DimensionOrientation, DimensionTool};
use crate::draw::DrawTool;
use crate::icons::{self, Icon};
use crate::panel_points::PanelPoints;

/// What a click on a tool runs.
///
/// This is the only code a row carries: the map says where a tool sits and what it is called, this
/// says what happens. The data of an action — an extrusion's height, the selected path, the circle a
/// primitive is built around — is not stored here; the renderer reads it from the ribbon state and
/// the context when the button is drawn, so a row is one constant for every document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolKind {
    /// Starts one drawing method.
    Draw(DrawTool),
    /// Starts one drawing method whose closed figure is the profile of a solid body.
    ///
    /// The box and cylinder cells carry the sketch's own rectangle and circle methods, so a body is
    /// drawn by every method the sketch offers and built on Z afterwards (ADR 0138).
    Body(DrawTool),
    /// Closes the running chain into a ring.
    CloseDraft,
    /// Drops the running chain; the document never changed.
    CancelDraft,
    /// Turns the selected drawing into bodies: a closed path becomes one body in place, and a
    /// drawing of several rings becomes one body per ring, in one command and one undo entry
    /// (X100). The height is the session's typed default.
    Extrude,
    /// Arms the area pull on the selected drawing: the pointer names one area of it and a click
    /// stores that area as a body, leaving the drawing where it is (G4, ADR 0205).
    AreaPull,
    /// Opens the card that creates a product frame.
    Product,
    /// Draws the product frame's reserved box exactly as a body cell draws a solid's profile: the same
    /// rectangle methods, the same plates, the same preview. The finished figure fixes the frame's base
    /// and the height is pulled from it; the pull dispatches `product.create` (N19, ADR 0101).
    ProductBox(DrawTool),
    /// Draws the product frame's base outline as a closed ring, then pulls its height.
    ProductContour,
    /// Arms the free-outline tool whose closed ring becomes one panel cut to it.
    PanelContour,
    /// Arms the by-points tool: the first three clicks fix the plane and the method says what the
    /// figure becomes — a standard rectangle on the third click, or a ring the maker finishes (U126).
    PanelPoints(PanelPoints),
    /// Arms the drill: the first click names the hole's centre and the second a point along its axis,
    /// and the card names the two bores (K10, ADR 0272).
    Drilling,
    /// Arms the empty-space tool with the build the workspace holds: the class, whose `fill` trait
    /// picks the size pair, and the mode, which says whether the part takes the largest rectangle
    /// that fits or the whole section.
    ///
    /// The class and the mode are not the cell's (U123): one Panel cell serves every part a void
    /// can be filled with, and what the next click makes is chosen on the part — in the tool card
    /// before the click and in the node's context menu after it.
    Fill,
    /// Creates an assembly at the scene root.
    Assembly,
    /// Draws a primitive's placement: the circle the shape is built around.
    ///
    /// The sphere cell carries the sketch's own circle methods, so a sphere is drawn around its
    /// centre by every method a circle offers and its centre and radius become its parameters
    /// (ADR 0139).
    Primitive {
        /// Which primitive the drawn figure builds.
        kind: PrimitiveKind,
        /// Which circle method draws the figure.
        tool: DrawTool,
    },
    /// Creates a camera at the scene root.
    Camera,
    /// Creates a light at the scene root.
    Light,
    /// Frames the whole scene.
    FrameAll,
    /// Switches between perspective and orthographic.
    Projection,
    /// Turns one snap kind on or off: the View tab's Snaps group, one cell per kind (U116).
    Snap(model::SnapKind),
    /// Turns every snap kind on, or every kind off: the set's master switch (U116).
    SnapAll,
    /// Switches the snap mode between the point itself (3D) and its foot on the plane (2.5D).
    ///
    /// The cell draws the reading in force, as the projection cell draws the camera's, so a maker
    /// reads the mode off the glyph and switches it with one press (U119).
    SnapMode,
    /// Turns the ground shadow of the active view on or off (U107).
    Shadows,
    /// Turns the tiling grid of the active view on or off: the picture's own repeat drawn over a
    /// decorated board, so its scale and its seam are read before a render (Y16).
    DecorGrid,
    /// Creates one profile linear member at the creation target: a 40 × 20 mm section swept 600 mm
    /// along a straight guide, editable on the object card afterwards (N42, X169).
    Profile,
    /// Arms the sweep tool: the default flame-like teardrop is placed on the work plane by the
    /// pointer, its angle is edited on the tool card and Enter or a click commits it in one undo
    /// entry (F1, ADR 0353).
    Sweep,
    /// Arms the loft mode: closed section drawings are collected in click order and Enter or ✓
    /// commits one lofted body in one undo entry (F2, ADR 0360).
    Loft,
    /// Creates one automatic plinth across every floor-standing product's facade lower edges: a
    /// 100 mm panel plinth, or the profile kind chosen on the card (N43, ADR 0355).
    Plinth,
    /// Arms one contour boolean over the selected closed rings: the operation the ✓ will store, with
    /// the base ring and every further picked ring as its operands (G3, ADR 0194).
    ContourBoolean(ContourOp),
    /// Arms one body boolean over the selected constructive body: the ✓ appends a step of this
    /// operation to the target's history and leaves the tool body in the tree (W1).
    ///
    /// The cell shares the membership rule's words and artwork with the contour boolean of the same
    /// name, because it is the same operation on a solid instead of on its profile — and the two are
    /// told apart by the tab they sit on, the Model tab's cells and the Sketch tab's.
    BodyBoolean(ContourOp),
    /// Arms the ruler: two clicks measure a length and write nothing (ADR 0118).
    Measure,
    /// Applies or removes the machining of the drilling lines a person picked, or of the whole open
    /// product when nothing is selected: K3's two buttons of the common panel (U131).
    ///
    /// The line stands through both: removing takes the cylinders and the derived holes away and
    /// leaves every line and its numbers for the next pass.
    DrillingMachining {
        /// Whether the press applies the machining; `false` removes it.
        apply: bool,
    },
    /// Arms the contact-plane pick on the selected node (U214): the next click on the object's own
    /// surface writes its local contact point and outward normal through `node.contact_plane.set`.
    ContactPlane,
    /// Arms the host-face pick on the selected node (U214): the next click on an opposing allowed
    /// host face attaches the item through `node.contact.place` in one undo entry.
    ContactPlace,
    /// Clears the selected node's contact plane through `node.contact_plane.clear` (U214).
    ContactClear,
    /// Detaches the selected node from its contact host through `node.contact.detach` (U214).
    ContactDetach,
    /// Arms the explicit mate sequence: pick a source plane, then a target plane (U217).
    ContactMate,
    /// Arms the standalone array tool on the selected source or existing array controller (U222).
    Array,
    /// Arms one CAD dimension tool (Z2).
    Dimension(DimensionTool),
}

/// One input method of a tool: what U67 draws as the tool's list.
///
/// The method a cell runs today is [`ToolSpec::run`]; this list holds the others, so the map says
/// "a circle can also be drawn through three points" without repeating the primary row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VariantSpec {
    /// The namespaced id, `tab.group.tool.variant`.
    pub id: &'static str,
    /// The name the list draws.
    pub label: Message,
    /// The artwork, or `None` while the method is planned.
    pub icon: Option<Icon>,
    /// What picking the method runs, or `None` while its command does not exist.
    pub run: Option<ToolKind>,
}

/// One row of a tool's method list, the tool's own method first.
///
/// The list is derived, not stored twice: the tool contributes its own row and each
/// [`VariantSpec`] contributes one more, so the map stays the single description of a tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Method {
    /// The namespaced id: the tool's own id for its first method, a variant id for the rest.
    pub id: &'static str,
    /// The name the list draws.
    pub label: Message,
    /// The artwork, or `None` while the method is planned or has none of its own.
    pub icon: Option<Icon>,
    /// The shortcut label, when a key names this method.
    pub shortcut: Option<&'static str>,
    /// What picking the method runs, or `None` while it is planned.
    pub run: Option<ToolKind>,
}

impl Method {
    /// Whether the method can run today.
    pub const fn is_live(&self) -> bool {
        self.run.is_some()
    }
}

/// The Panel cell's second method: a plain board drawn on the work plane and sized in the card.
///
/// The first method fills the niche the pointer is in, which asks for a void; this one draws a
/// board where there is none. The row is planned: the drawing intent that cuts a rectangle panel is
/// not in the tree yet, so the cell draws one method and no caret until it lands.
const PANEL_RECTANGLE: &[VariantSpec] = &[VariantSpec {
    id: "furniture.panels.panel.rectangle",
    label: Message::PanelMethodRectangle,
    icon: Some(icons::contour::RECTANGLE),
    run: None,
}];

/// The by-points cell's second method: as many points as the maker wants, finished by the card.
///
/// The first method is the cell's own — three points and the board is built — and this one keeps
/// taking points until the maker says it is done, which is the only way a count above four ever
/// reaches the document (U126, ADR 0239).
const PANEL_POINTS_RING: &[VariantSpec] = &[VariantSpec {
    id: "furniture.panels.points.ring",
    label: Message::PanelPointsMany,
    icon: Some(icons::contour::POLYLINE),
    run: Some(ToolKind::PanelPoints(PanelPoints::Ring)),
}];

/// The Extrude cell's second method: pull one area of the drawing out as its own body.
///
/// A cell is one press. The first press turns the whole drawing into bodies — a path into one, a
/// drawing of several rings into one per ring — and a maker who wants one face of a drawing the
/// rings leave chooses this row: the pointer then names the area and the drawing stays put
/// (G4, ADR 0205, ADR 0220).
const EXTRUDE_AREA: &[VariantSpec] = &[VariantSpec {
    id: "model.create.extrude.area",
    label: Message::ExtrudeMethodArea,
    icon: Some(icons::bodies::PULL_AREA),
    run: Some(ToolKind::AreaPull),
}];

/// One tool: one cell of a group's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolSpec {
    /// The namespaced id, `tab.group.tool`.
    pub id: &'static str,
    /// The name the hint and the accessible label carry.
    pub label: Message,
    /// The artwork, or `None` while the tool is planned.
    pub icon: Option<Icon>,
    /// The method a click runs today, or `None` while the tool is planned.
    pub run: Option<ToolKind>,
    /// The name of the tool's own method, when its list names methods rather than repeating the
    /// tool: a circle's first row is «Centre and radius», an arc's is «Through 2 points».
    pub method: Option<Message>,
    /// The tool's other input methods, drawn as a list from U67 on.
    pub variants: &'static [VariantSpec],
}

impl ToolSpec {
    /// The key that runs this cell, from the inventory's one table (U96).
    ///
    /// A cell is a method, so its key is filed under its own id: the map draws the words and the
    /// inventory says which key runs it, and neither keeps a second copy of the other.
    pub fn key(&self) -> Option<&'static str> {
        crate::inventory::key_label(self.id)
    }

    /// Whether the tool can run anything today, which is whether it is drawn at all.
    pub fn is_live(&self) -> bool {
        self.run.is_some() || self.variants.iter().any(|variant| variant.run.is_some())
    }

    /// The method a click on the cell runs today.
    pub fn primary(&self) -> Option<ToolKind> {
        self.run.or_else(|| self.variants.iter().find_map(|variant| variant.run))
    }

    /// The tool's own method, the first row of its list.
    pub fn default_method(&'static self) -> Method {
        Method {
            id: self.id,
            label: self.method.unwrap_or(self.label),
            icon: self.icon,
            shortcut: self.key(),
            run: self.run,
        }
    }

    /// Every input method in list order: the tool's own first, then its variants.
    pub fn methods(&'static self) -> impl Iterator<Item = Method> {
        std::iter::once(self.default_method()).chain(self.variants.iter().map(|variant| Method {
            id: variant.id,
            label: variant.label,
            icon: variant.icon,
            shortcut: crate::inventory::key_label(variant.id),
            run: variant.run,
        }))
    }

    /// The methods that can run today, in list order.
    pub fn live_methods(&'static self) -> impl Iterator<Item = Method> {
        self.methods().filter(Method::is_live)
    }

    /// Whether a click on the cell opens a list instead of running the tool.
    ///
    /// One method is no choice: a tool that only knows one way to be built runs on the click and
    /// draws no caret.
    pub fn has_list(&'static self) -> bool {
        self.methods().count() > 1
    }

    /// The index of the method the workspace pinned, or the first method.
    ///
    /// A pinned id this build does not know — a setting written by a newer one, or a method that
    /// moved — falls back to the first method instead of leaving the tool unusable.
    pub fn pinned_index(&'static self, pinned: &std::collections::BTreeMap<String, String>) -> usize {
        let Some(pinned) = pinned.get(self.id) else { return 0 };
        self.methods().position(|method| method.id == pinned.as_str()).unwrap_or(0)
    }
}

/// The method id the map gives the drawing tool `tool`, which is where its key lives (U96).
///
/// The map already ties a tool to its method through [`ToolSpec::run`] and its variants; this is the
/// same tie read in the other direction, so the shell can ask for one tool's key without walking the
/// whole map every frame. A test holds the two together.
pub const fn method_id(tool: DrawTool) -> &'static str {
    match tool {
        DrawTool::Line => "sketch.create.line",
        DrawTool::LineByAngle => "sketch.create.line.angle",
        DrawTool::Polyline => "sketch.create.polyline",
        DrawTool::Arc => "sketch.create.arc",
        DrawTool::ArcFromCenter => "sketch.create.arc.centre",
        DrawTool::ArcByRadius => "sketch.create.arc.start-end-radius",
        DrawTool::Rectangle => "sketch.create.rectangle",
        DrawTool::RectangleFromCenter => "sketch.create.rectangle.centre",
        DrawTool::RectangleFromCenterDirected => "sketch.create.rectangle.centre-directed",
        DrawTool::RectangleTilted => "sketch.create.rectangle.edge",
        DrawTool::Circle => "sketch.create.circle",
        DrawTool::CircleDiameter => "sketch.create.circle.diameter",
        DrawTool::CircleThreePoints => "sketch.create.circle.three-points",
        DrawTool::CircleTangent => "sketch.create.circle.tangent",
        DrawTool::Sphere => "model.primitives.sphere",
        DrawTool::SphereDiameter => "model.primitives.sphere.diameter",
        DrawTool::SphereThreePoints => "model.primitives.sphere.three-points",
        DrawTool::Cone => "model.primitives.cone",
        DrawTool::ConeDiameter => "model.primitives.cone.diameter",
        DrawTool::ConeThreePoints => "model.primitives.cone.three-points",
        DrawTool::RegularPolygon => "sketch.create.polygon",
        DrawTool::PolygonApothem => "sketch.create.polygon.apothem",
        DrawTool::PolygonByEdge => "sketch.create.polygon.edge",
    }
}

/// The drawing tool a method id starts, if the method draws.
///
/// The shell walks the drawing tools, so this is the inverse of [`method_id`] over the same ten: a
/// method that does something else returns `None` and a key that names it is not a drawing key.
pub fn drawing_method(id: &str) -> Option<DrawTool> {
    crate::toolbars::CONTOUR_TOOLS.into_iter().find(|tool| method_id(*tool) == id)
}

/// The words a tool or one of its variants prints, by its id.
///
/// The Settings page walks the key table and asks this for every id that is not a command and not a
/// shell action, so a key never describes a method in words of its own (U96).
pub fn words(id: &str) -> Option<Message> {
    for tab in tabs() {
        for group in tab.groups {
            for tool in group.tools {
                if tool.id == id {
                    return Some(tool.label);
                }
                if let Some(variant) = tool.variants.iter().find(|variant| variant.id == id) {
                    return Some(variant.label);
                }
            }
        }
    }
    None
}

/// One captioned group inside a tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupSpec {
    /// The namespaced id, `tab.group`.
    pub id: &'static str,
    /// The caption under the group's row, drawn in capitals.
    pub label: Message,
    /// The group's tools in drawing order.
    pub tools: &'static [ToolSpec],
}

impl GroupSpec {
    /// Whether the group draws anything: a group of only planned tools is not drawn.
    pub fn is_live(&self) -> bool {
        self.tools.iter().any(ToolSpec::is_live)
    }

    /// The number of tool cells the group's row takes: one per live tool.
    ///
    /// A tool with more than one method also asks for the caret column beside its cell, so the drawn
    /// row is wider than this count by one caret per listed tool (X36).
    pub fn columns(&self) -> usize {
        self.tools.iter().filter(|tool| tool.is_live()).count()
    }

    /// The live tools of the group, in drawing order.
    pub fn live_tools(&'static self) -> impl Iterator<Item = &'static ToolSpec> {
        self.tools.iter().filter(|tool| tool.is_live())
    }
}

/// One tab of the ribbon: the surface a domain's tools belong to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabSpec {
    /// The namespaced id, `tab`.
    pub id: &'static str,
    /// The name drawn on the tab button.
    pub label: Message,
    /// The groups in row order.
    pub groups: &'static [GroupSpec],
}

impl TabSpec {
    /// Whether the tab is drawn at all: a tab with no live group is not.
    pub fn is_drawn(&'static self) -> bool {
        self.groups.iter().any(GroupSpec::is_live)
    }

    /// The number of tool cells the tab's body takes, one per live tool of its groups.
    ///
    /// A split cell adds its caret column beside its cell, so this is the pitch the row keeps and not
    /// its drawn width (X36).
    pub fn columns(&'static self) -> usize {
        self.live_groups().map(GroupSpec::columns).sum()
    }

    /// The groups the body draws, in order; a group of only planned tools is skipped.
    pub fn live_groups(&'static self) -> impl Iterator<Item = &'static GroupSpec> {
        self.groups.iter().filter(|group| group.is_live())
    }
}

/// Every tab, in ribbon order.
pub static TABS: [TabSpec; 5] = [
    TabSpec { id: "sketch", label: Message::RibbonSketch, groups: &SKETCH },
    TabSpec { id: "model", label: Message::RibbonModel, groups: &MODEL },
    TabSpec { id: "furniture", label: Message::RibbonFurniture, groups: &FURNITURE },
    TabSpec { id: "scene", label: Message::RibbonScene, groups: &SCENE },
    TabSpec { id: "view", label: Message::RibbonView, groups: &VIEW },
];

/// Every tab, in ribbon order.
pub fn tabs() -> &'static [TabSpec] {
    &TABS
}

/// The tab with `id`, or `None` when no such tab exists.
pub fn tab(id: &str) -> Option<&'static TabSpec> {
    TABS.iter().find(|tab| tab.id == id)
}

/// The first tab that draws a body, which is where a fresh ribbon opens and where a ribbon falls
/// back to when its own tab has nothing live.
pub fn fallback_tab() -> Option<&'static TabSpec> {
    TABS.iter().find(|tab| tab.is_drawn())
}

/// The tool with `id`, or `None` when the map does not declare it.
pub fn tool(id: &str) -> Option<&'static ToolSpec> {
    for tab in tabs() {
        for group in tab.groups {
            for tool in group.tools {
                if tool.id == id {
                    return Some(tool);
                }
            }
        }
    }
    None
}

// ── The map ─────────────────────────────────────────────────────────────────

const SKETCH: [GroupSpec; 6] = [
    GroupSpec {
        id: "sketch.create",
        label: Message::GroupCreate,
        tools: &[
            ToolSpec {
                id: "sketch.create.line",
                label: Message::ToolLine,
                icon: Some(icons::contour::LINE),
                run: Some(ToolKind::Draw(DrawTool::Line)),
                method: Some(Message::ToolLineTwoPoints),
                variants: &[VariantSpec {
                    id: "sketch.create.line.angle",
                    label: Message::ToolLineAngle,
                    icon: Some(icons::contour::LINE_ANGLE),
                    run: Some(ToolKind::Draw(DrawTool::LineByAngle)),
                }],
            },
            ToolSpec {
                id: "sketch.create.polyline",
                label: Message::ToolPolyline,
                icon: Some(icons::contour::POLYLINE),
                run: Some(ToolKind::Draw(DrawTool::Polyline)),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "sketch.create.rectangle",
                label: Message::ToolRectangle,
                icon: Some(icons::contour::RECTANGLE),
                run: Some(ToolKind::Draw(DrawTool::Rectangle)),
                method: Some(Message::ToolRectangleFromCorner),
                variants: &[
                    VariantSpec {
                        id: "sketch.create.rectangle.centre",
                        label: Message::ToolRectangleFromCentre,
                        icon: Some(icons::contour::RECTANGLE_CENTRE),
                        run: Some(ToolKind::Draw(DrawTool::RectangleFromCenter)),
                    },
                    VariantSpec {
                        id: "sketch.create.rectangle.centre-directed",
                        label: Message::ToolRectangleFromCentreDirected,
                        icon: Some(icons::contour::RECTANGLE_CENTRE_DIRECTED),
                        run: Some(ToolKind::Draw(DrawTool::RectangleFromCenterDirected)),
                    },
                    VariantSpec {
                        id: "sketch.create.rectangle.edge",
                        label: Message::ToolRectangleFromEdge,
                        icon: Some(icons::contour::RECTANGLE_EDGE),
                        run: Some(ToolKind::Draw(DrawTool::RectangleTilted)),
                    },
                ],
            },
            ToolSpec {
                id: "sketch.create.circle",
                label: Message::ToolCircle,
                icon: Some(icons::contour::CIRCLE),
                run: Some(ToolKind::Draw(DrawTool::Circle)),
                method: Some(Message::ToolCircleCentreRadius),
                variants: &[
                    VariantSpec {
                        id: "sketch.create.circle.diameter",
                        label: Message::ToolCircleCentreDiameter,
                        icon: Some(icons::contour::CIRCLE_DIAMETER),
                        run: Some(ToolKind::Draw(DrawTool::CircleDiameter)),
                    },
                    VariantSpec {
                        id: "sketch.create.circle.three-points",
                        label: Message::ToolCircleThreePoints,
                        icon: Some(icons::contour::CIRCLE_THREE_POINTS),
                        run: Some(ToolKind::Draw(DrawTool::CircleThreePoints)),
                    },
                    VariantSpec {
                        id: "sketch.create.circle.tangent",
                        label: Message::ToolCircleTangent,
                        icon: Some(icons::contour::CIRCLE_TANGENT),
                        run: Some(ToolKind::Draw(DrawTool::CircleTangent)),
                    },
                ],
            },
            ToolSpec {
                id: "sketch.create.arc",
                label: Message::ToolArc,
                icon: Some(icons::contour::ARC),
                run: Some(ToolKind::Draw(DrawTool::Arc)),
                method: Some(Message::ToolArcThreePoints),
                variants: &[
                    VariantSpec {
                        id: "sketch.create.arc.centre",
                        label: Message::ToolArcFromCentre,
                        icon: Some(icons::contour::ARC_CENTRE),
                        run: Some(ToolKind::Draw(DrawTool::ArcFromCenter)),
                    },
                    VariantSpec {
                        id: "sketch.create.arc.start-end-radius",
                        label: Message::ToolArcStartEndRadius,
                        icon: Some(icons::contour::ARC_RADIUS),
                        run: Some(ToolKind::Draw(DrawTool::ArcByRadius)),
                    },
                ],
            },
            ToolSpec {
                id: "sketch.create.polygon",
                label: Message::ToolRegularPolygon,
                icon: Some(icons::contour::POLYGON),
                run: Some(ToolKind::Draw(DrawTool::RegularPolygon)),
                method: Some(Message::ToolPolygonRadius),
                variants: &[
                    VariantSpec {
                        id: "sketch.create.polygon.apothem",
                        label: Message::ToolPolygonApothem,
                        icon: Some(icons::contour::POLYGON_APOTHEM),
                        run: Some(ToolKind::Draw(DrawTool::PolygonApothem)),
                    },
                    VariantSpec {
                        id: "sketch.create.polygon.edge",
                        label: Message::ToolPolygonEdge,
                        icon: Some(icons::contour::POLYGON_EDGE),
                        run: Some(ToolKind::Draw(DrawTool::PolygonByEdge)),
                    },
                ],
            },
        ],
    },
    GroupSpec {
        id: "sketch.modify",
        label: Message::GroupModify,
        tools: &[
            planned("sketch.modify.trim", Message::ToolTrim),
            planned("sketch.modify.extend", Message::ToolExtend),
            ToolSpec {
                id: "sketch.modify.offset",
                label: Message::ToolOffset,
                icon: None,
                run: None,
                method: None,
                variants: &[
                    VariantSpec {
                        id: "sketch.modify.offset.distance",
                        label: Message::ToolOffsetDistance,
                        icon: None,
                        run: None,
                    },
                    VariantSpec {
                        id: "sketch.modify.offset.through",
                        label: Message::ToolOffsetThrough,
                        icon: None,
                        run: None,
                    },
                ],
            },
            ToolSpec {
                id: "sketch.modify.fillet",
                label: Message::ToolFillet,
                icon: None,
                run: None,
                method: None,
                variants: &[
                    VariantSpec {
                        id: "sketch.modify.fillet.radius",
                        label: Message::ToolFilletRadius,
                        icon: None,
                        run: None,
                    },
                    VariantSpec {
                        id: "sketch.modify.fillet.two-lines",
                        label: Message::ToolFilletTwoLines,
                        icon: None,
                        run: None,
                    },
                ],
            },
            ToolSpec {
                id: "sketch.modify.chamfer",
                label: Message::ToolChamfer,
                icon: None,
                run: None,
                method: None,
                variants: &[
                    VariantSpec {
                        id: "sketch.modify.chamfer.distance",
                        label: Message::ToolChamferDistance,
                        icon: None,
                        run: None,
                    },
                    VariantSpec {
                        id: "sketch.modify.chamfer.two-lines",
                        label: Message::ToolChamferTwoLines,
                        icon: None,
                        run: None,
                    },
                ],
            },
            planned("sketch.modify.break", Message::ToolBreak),
        ],
    },
    GroupSpec {
        id: "sketch.construction",
        label: Message::GroupConstruction,
        tools: &[
            planned("sketch.construction.horizontal", Message::ToolConstructionHorizontal),
            planned("sketch.construction.vertical", Message::ToolConstructionVertical),
            planned("sketch.construction.parallel", Message::ToolConstructionParallel),
            planned("sketch.construction.angle", Message::ToolConstructionAngle),
        ],
    },
    GroupSpec {
        id: "sketch.measure",
        label: Message::GroupMeasure,
        tools: &[ToolSpec {
            id: "sketch.measure.length",
            label: Message::ToolMeasure,
            icon: Some(icons::contour::MEASURE),
            run: Some(ToolKind::Measure),
            method: Some(Message::ToolMeasureLength),
            variants: &[],
        }],
    },
    GroupSpec {
        id: "sketch.booleans",
        label: Message::GroupContourBooleans,
        tools: &[
            ToolSpec {
                id: "sketch.booleans.union",
                label: Message::ToolUnion,
                icon: Some(icons::contour::BOOLEAN_UNION),
                run: Some(ToolKind::ContourBoolean(ContourOp::Union)),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "sketch.booleans.subtract",
                label: Message::ToolSubtract,
                icon: Some(icons::contour::BOOLEAN_SUBTRACT),
                run: Some(ToolKind::ContourBoolean(ContourOp::Subtract)),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "sketch.booleans.intersect",
                label: Message::ToolIntersect,
                icon: Some(icons::contour::BOOLEAN_INTERSECT),
                run: Some(ToolKind::ContourBoolean(ContourOp::Intersect)),
                method: None,
                variants: &[],
            },
        ],
    },
    GroupSpec {
        id: "sketch.draft",
        label: Message::GroupDraft,
        tools: &[
            ToolSpec {
                id: "sketch.draft.close",
                label: Message::Close,
                icon: Some(icons::contour::CLOSE),
                run: Some(ToolKind::CloseDraft),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "sketch.draft.cancel",
                label: Message::Cancel,
                icon: Some(icons::contour::CANCEL),
                run: Some(ToolKind::CancelDraft),
                method: None,
                variants: &[],
            },
        ],
    },
];

const MODEL: [GroupSpec; 6] = [
    GroupSpec {
        id: "model.primitives",
        label: Message::GroupPrimitives,
        tools: &[
            ToolSpec {
                id: "model.primitives.cuboid",
                label: Message::ToolBox,
                icon: Some(icons::primitives::CUBOID),
                run: Some(ToolKind::Body(DrawTool::Rectangle)),
                method: Some(Message::ToolRectangleFromCorner),
                variants: &[
                    VariantSpec {
                        id: "model.primitives.cuboid.centre",
                        label: Message::ToolRectangleFromCentre,
                        icon: Some(icons::contour::RECTANGLE_CENTRE),
                        run: Some(ToolKind::Body(DrawTool::RectangleFromCenter)),
                    },
                    VariantSpec {
                        id: "model.primitives.cuboid.centre-directed",
                        label: Message::ToolRectangleFromCentreDirected,
                        icon: Some(icons::contour::RECTANGLE_CENTRE_DIRECTED),
                        run: Some(ToolKind::Body(DrawTool::RectangleFromCenterDirected)),
                    },
                    VariantSpec {
                        id: "model.primitives.cuboid.edge",
                        label: Message::ToolRectangleFromEdge,
                        icon: Some(icons::contour::RECTANGLE_EDGE),
                        run: Some(ToolKind::Body(DrawTool::RectangleTilted)),
                    },
                ],
            },
            ToolSpec {
                id: "model.primitives.cylinder",
                label: Message::ToolCylinder,
                icon: Some(icons::primitives::CYLINDER),
                run: Some(ToolKind::Body(DrawTool::Circle)),
                method: Some(Message::ToolCircleCentreRadius),
                variants: &[
                    VariantSpec {
                        id: "model.primitives.cylinder.diameter",
                        label: Message::ToolCircleCentreDiameter,
                        icon: Some(icons::contour::CIRCLE_DIAMETER),
                        run: Some(ToolKind::Body(DrawTool::CircleDiameter)),
                    },
                    VariantSpec {
                        id: "model.primitives.cylinder.three-points",
                        label: Message::ToolCircleThreePoints,
                        icon: Some(icons::contour::CIRCLE_THREE_POINTS),
                        run: Some(ToolKind::Body(DrawTool::CircleThreePoints)),
                    },
                    VariantSpec {
                        id: "model.primitives.cylinder.tangent",
                        label: Message::ToolCircleTangent,
                        icon: Some(icons::contour::CIRCLE_TANGENT),
                        run: Some(ToolKind::Body(DrawTool::CircleTangent)),
                    },
                ],
            },
            ToolSpec {
                id: "model.primitives.sphere",
                label: Message::ToolSphere,
                icon: Some(icons::primitives::SPHERE),
                run: Some(ToolKind::Primitive { kind: PrimitiveKind::Sphere, tool: DrawTool::Sphere }),
                method: Some(Message::ToolCentreRadius),
                variants: &[
                    VariantSpec {
                        id: "model.primitives.sphere.diameter",
                        label: Message::ToolCentreDiameter,
                        icon: Some(icons::contour::CIRCLE_DIAMETER),
                        run: Some(ToolKind::Primitive { kind: PrimitiveKind::Sphere, tool: DrawTool::SphereDiameter }),
                    },
                    VariantSpec {
                        id: "model.primitives.sphere.three-points",
                        label: Message::ToolThreePoints,
                        icon: Some(icons::contour::CIRCLE_THREE_POINTS),
                        run: Some(ToolKind::Primitive {
                            kind: PrimitiveKind::Sphere,
                            tool: DrawTool::SphereThreePoints,
                        }),
                    },
                ],
            },
            ToolSpec {
                id: "model.primitives.cone",
                label: Message::ToolCone,
                icon: Some(icons::primitives::CONE),
                run: Some(ToolKind::Primitive { kind: PrimitiveKind::Cone, tool: DrawTool::Cone }),
                method: Some(Message::ToolCentreRadius),
                variants: &[
                    VariantSpec {
                        id: "model.primitives.cone.diameter",
                        label: Message::ToolCentreDiameter,
                        icon: Some(icons::contour::CIRCLE_DIAMETER),
                        run: Some(ToolKind::Primitive { kind: PrimitiveKind::Cone, tool: DrawTool::ConeDiameter }),
                    },
                    VariantSpec {
                        id: "model.primitives.cone.three-points",
                        label: Message::ToolThreePoints,
                        icon: Some(icons::contour::CIRCLE_THREE_POINTS),
                        run: Some(ToolKind::Primitive { kind: PrimitiveKind::Cone, tool: DrawTool::ConeThreePoints }),
                    },
                ],
            },
            planned("model.primitives.pyramid", Message::ToolPyramid),
        ],
    },
    GroupSpec {
        id: "model.create",
        label: Message::GroupCreate,
        tools: &[
            ToolSpec {
                id: "model.create.profile",
                label: Message::ToolProfile,
                icon: Some(icons::bodies::PROFILE),
                run: Some(ToolKind::Profile),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "model.create.extrude",
                label: Message::ToolExtrude,
                icon: Some(icons::bodies::EXTRUDE),
                run: Some(ToolKind::Extrude),
                method: Some(Message::ExtrudeMethodWhole),
                variants: EXTRUDE_AREA,
            },
            planned("model.create.revolve", Message::ToolRevolve),
            ToolSpec {
                id: "model.create.loft",
                label: Message::ToolLoft,
                icon: Some(icons::bodies::LOFT),
                run: Some(ToolKind::Loft),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "model.create.sweep",
                label: Message::ToolSweep,
                icon: Some(icons::bodies::SWEEP),
                run: Some(ToolKind::Sweep),
                method: None,
                variants: &[],
            },
        ],
    },
    GroupSpec {
        id: "model.booleans",
        label: Message::GroupBooleans,
        tools: &[
            ToolSpec {
                id: "model.booleans.union",
                label: Message::ToolUnion,
                icon: Some(icons::contour::BOOLEAN_UNION),
                run: Some(ToolKind::BodyBoolean(ContourOp::Union)),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "model.booleans.subtract",
                label: Message::ToolSubtract,
                icon: Some(icons::contour::BOOLEAN_SUBTRACT),
                run: Some(ToolKind::BodyBoolean(ContourOp::Subtract)),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "model.booleans.intersect",
                label: Message::ToolIntersect,
                icon: Some(icons::contour::BOOLEAN_INTERSECT),
                run: Some(ToolKind::BodyBoolean(ContourOp::Intersect)),
                method: None,
                variants: &[],
            },
        ],
    },
    GroupSpec {
        id: "model.faces",
        label: Message::GroupFaces,
        tools: &[
            planned("model.faces.chamfer", Message::ToolChamfer),
            planned("model.faces.fillet", Message::ToolFillet),
            planned("model.faces.shell", Message::ToolShell),
            planned("model.faces.offset", Message::ToolOffsetFace),
            planned("model.faces.delete", Message::ToolDeleteFace),
        ],
    },
    GroupSpec {
        id: "model.bodies",
        label: Message::GroupBodies,
        tools: &[
            planned("model.bodies.join", Message::ToolJoin),
            planned("model.bodies.split", Message::ToolSplit),
            planned("model.bodies.scale", Message::ToolScale),
            planned("model.bodies.mirror", Message::ToolMirror),
        ],
    },
    GroupSpec {
        id: "model.arrays",
        label: Message::GroupArrays,
        tools: &[ToolSpec {
            id: "model.arrays.array",
            label: Message::ToolArray,
            icon: Some(icons::bodies::ARRAY),
            run: Some(ToolKind::Array),
            method: None,
            variants: &[],
        }],
    },
];

const FURNITURE: [GroupSpec; 7] = [
    GroupSpec {
        id: "furniture.product",
        label: Message::GroupProduct,
        tools: &[ToolSpec {
            id: "furniture.product.frame",
            label: Message::ToolProductFrame,
            icon: Some(icons::scene::PRODUCT),
            run: Some(ToolKind::Product),
            method: None,
            // The card is the numeric method and the drawn box the pointer method; the split cell
            // runs whichever the workspace pinned (U74, ADR 0101). The drawn method carries the
            // sketch's own rectangle tool, so the frame's base is drawn by the tool a solid uses.
            variants: &[
                VariantSpec {
                    id: "furniture.product.frame.draw",
                    label: Message::ToolProductFrameDraw,
                    icon: Some(icons::scene::PRODUCT),
                    run: Some(ToolKind::ProductBox(DrawTool::Rectangle)),
                },
                VariantSpec {
                    id: "furniture.product.frame.contour",
                    label: Message::ToolProductFrameContour,
                    icon: Some(icons::scene::PRODUCT),
                    run: Some(ToolKind::ProductContour),
                },
            ],
        }],
    },
    GroupSpec {
        id: "furniture.panels",
        label: Message::GroupPanels,
        tools: &[
            // One cell makes a panel, and what the panel becomes is chosen on the part (U123): a
            // post, a shelf, a wall or the overlay wall are one gesture with a different class, and
            // the largest fit or the niche's shape is a property of the part, not a second cell
            // (ADR 0239, which supersedes ADR 0110).
            ToolSpec {
                id: "furniture.panels.panel",
                label: Message::ToolPanel,
                icon: Some(icons::scene::BOARD),
                run: Some(ToolKind::Fill),
                method: Some(Message::PanelMethodFillNiche),
                variants: PANEL_RECTANGLE,
            },
            // A bent panel is built by ends: four snapped points fix the two ends and the bulge,
            // and the bend itself edits on the panel card like any other panel operation (U220).
            ToolSpec {
                id: "furniture.panels.bent",
                label: Message::ToolBentPanel,
                icon: Some(icons::scene::BENT),
                run: Some(ToolKind::PanelPoints(PanelPoints::Bent)),
                method: Some(Message::PanelPointsBent),
                variants: &[],
            },
            // The panel is drawn, not typed: a board outside a niche has no section to fill, so its
            // outline comes from the pointer and the close cuts it (ADR 0114).
            ToolSpec {
                id: "furniture.panels.contour",
                label: Message::ToolContourPanel,
                icon: Some(icons::scene::PANEL),
                run: Some(ToolKind::PanelContour),
                method: None,
                variants: &[],
            },
            // A board named by points in space, with the first three fixing its plane: the three
            // clicks that build a standard rectangle, and the ring the maker closes himself
            // (U126). The plane is drawn by the clicks and not chosen before them, which is what
            // neither the fill nor the contour cell can do.
            ToolSpec {
                id: "furniture.panels.points",
                label: Message::ToolPanelPoints,
                icon: Some(icons::scene::POINTS),
                run: Some(ToolKind::PanelPoints(PanelPoints::Three)),
                method: Some(Message::PanelPointsThree),
                variants: PANEL_POINTS_RING,
            },
            // K3's plinth: one press builds the 100 mm panel plinth along every floor-standing
            // product's facade lower edges; the card changes its kind (N43, ADR 0355).
            ToolSpec {
                id: "furniture.panels.plinth",
                label: Message::ToolPlinth,
                icon: Some(icons::scene::PLINTH),
                run: Some(ToolKind::Plinth),
                method: None,
                variants: &[],
            },
        ],
    },
    GroupSpec {
        id: "furniture.machining",
        label: Message::GroupMachining,
        tools: &[
            // A drilling is authored the way K3 authors one: a click at the mouth and a click along
            // the axis, and the card names the bore each panel receives (K10, ADR 0272). The other
            // three cells are planned, and the group is drawn because this one runs.
            ToolSpec {
                id: "furniture.machining.drill",
                label: Message::ToolDrill,
                icon: Some(icons::scene::DRILL),
                run: Some(ToolKind::Drilling),
                method: None,
                variants: &[],
            },
            // K3's two buttons of the common panel sit beside the drill that authors a line: with a
            // selection they act on its lines and with none on the whole open product, and each is
            // one undo entry (U131, ADR 0274). «Сверлить» reuses the drill's own drawing because it
            // is the same act; «Удалить сверловку» carries the struck one, so the pair reads as a
            // switch and neither is mistaken for the other.
            ToolSpec {
                id: "furniture.machining.apply",
                label: Message::CmdApplyDrilling,
                icon: Some(icons::scene::DRILL),
                run: Some(ToolKind::DrillingMachining { apply: true }),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "furniture.machining.remove",
                label: Message::CmdRemoveDrilling,
                icon: Some(icons::scene::DRILL_OFF),
                run: Some(ToolKind::DrillingMachining { apply: false }),
                method: None,
                variants: &[],
            },
            planned("furniture.machining.groove", Message::ToolGroove),
            planned("furniture.machining.edgeband", Message::ToolEdgeband),
            planned("furniture.machining.hinge-hole", Message::ToolHingeHole),
        ],
    },
    GroupSpec {
        id: "furniture.contact",
        label: Message::GroupContact,
        tools: &[
            // Authoring a contact surface is an external tool rather than an inspector section
            // (U214): the plane pick names the asset's own face, the place cell names an opposing
            // host face, and clearing or detaching are the two ways off the contact.
            ToolSpec {
                id: "furniture.contact.plane",
                label: Message::CmdSetContactPlane,
                icon: Some(icons::scene::CONTACT_PLANE),
                run: Some(ToolKind::ContactPlane),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "furniture.contact.place",
                label: Message::CmdPlaceOnContact,
                icon: Some(icons::scene::CONTACT_PLACE),
                run: Some(ToolKind::ContactPlace),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "furniture.contact.mate",
                label: Message::ToolMateContact,
                icon: Some(icons::scene::CONTACT_MATE),
                run: Some(ToolKind::ContactMate),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "furniture.contact.detach",
                label: Message::CmdDetachContact,
                icon: Some(icons::scene::CONTACT_DETACH),
                run: Some(ToolKind::ContactDetach),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "furniture.contact.clear",
                label: Message::CmdClearContactPlane,
                icon: Some(icons::scene::CONTACT_CLEAR),
                run: Some(ToolKind::ContactClear),
                method: None,
                variants: &[],
            },
        ],
    },
    GroupSpec {
        id: "furniture.fasteners",
        label: Message::GroupFasteners,
        tools: &[
            planned("furniture.fasteners.confirmat", Message::ToolConfirmat),
            planned("furniture.fasteners.cam", Message::ToolCam),
            planned("furniture.fasteners.dowel", Message::ToolDowel),
            planned("furniture.fasteners.minifix", Message::ToolMinifix),
            planned("furniture.fasteners.shelf-pin", Message::ToolShelfPin),
        ],
    },
    GroupSpec {
        id: "furniture.hardware",
        label: Message::GroupHardware,
        tools: &[
            planned("furniture.hardware.hinge", Message::ToolHinge),
            planned("furniture.hardware.runner", Message::ToolRunner),
            planned("furniture.hardware.handle", Message::ToolHandle),
            planned("furniture.hardware.foot", Message::ToolFoot),
        ],
    },
    GroupSpec {
        id: "furniture.checks",
        label: Message::GroupChecks,
        tools: &[
            planned("furniture.checks.collisions", Message::ToolCollisions),
            planned("furniture.checks.parts-list", Message::ToolPartsList),
            planned("furniture.checks.cut-list", Message::ToolCutList),
        ],
    },
];

const SCENE: [GroupSpec; 4] = [
    GroupSpec {
        id: "scene.objects",
        label: Message::GroupObjects,
        tools: &[
            ToolSpec {
                id: "scene.objects.camera",
                label: Message::ToolCamera,
                icon: Some(icons::scene::CAMERA),
                run: Some(ToolKind::Camera),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "scene.objects.light",
                label: Message::ToolLight,
                icon: Some(icons::scene::LIGHT),
                run: Some(ToolKind::Light),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "scene.objects.assembly",
                label: Message::ToolAssembly,
                icon: Some(icons::scene::ASSEMBLY),
                run: Some(ToolKind::Assembly),
                method: None,
                variants: &[],
            },
            planned("scene.objects.group", Message::ToolGroupNode),
        ],
    },
    GroupSpec {
        id: "scene.views",
        label: Message::GroupViews,
        tools: &[
            planned("scene.views.named", Message::ToolNamedView),
            planned("scene.views.standard", Message::ToolStandardView),
        ],
    },
    GroupSpec {
        id: "scene.materials",
        label: Message::GroupMaterials,
        tools: &[
            planned("scene.materials.catalogue", Message::ToolMaterialCatalogue),
            planned("scene.materials.assign", Message::ToolAssignMaterial),
        ],
    },
    GroupSpec {
        id: "scene.dimensions",
        label: Message::GroupDimensions,
        tools: &[
            ToolSpec {
                id: "scene.dimensions.linear",
                label: Message::ToolDimensionLinear,
                icon: Some(icons::contour::DIMENSION_LINEAR),
                run: Some(ToolKind::Dimension(DimensionTool::Linear(DimensionOrientation::Smart))),
                method: Some(Message::DimensionSmart),
                variants: &[
                    VariantSpec {
                        id: "scene.dimensions.linear.horizontal",
                        label: Message::ToolDimensionHorizontal,
                        icon: Some(icons::contour::DIMENSION_LINEAR),
                        run: Some(ToolKind::Dimension(DimensionTool::Linear(DimensionOrientation::Horizontal))),
                    },
                    VariantSpec {
                        id: "scene.dimensions.linear.vertical",
                        label: Message::ToolDimensionVertical,
                        icon: Some(icons::contour::DIMENSION_LINEAR),
                        run: Some(ToolKind::Dimension(DimensionTool::Linear(DimensionOrientation::Vertical))),
                    },
                    VariantSpec {
                        id: "scene.dimensions.linear.aligned",
                        label: Message::ToolDimensionAligned,
                        icon: Some(icons::contour::DIMENSION_LINEAR),
                        run: Some(ToolKind::Dimension(DimensionTool::Linear(DimensionOrientation::Aligned))),
                    },
                ],
            },
            ToolSpec {
                id: "scene.dimensions.baseline",
                label: Message::ToolDimensionBaseline,
                icon: Some(icons::contour::DIMENSION_BASELINE),
                run: Some(ToolKind::Dimension(DimensionTool::Baseline(DimensionOrientation::Smart))),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "scene.dimensions.chain",
                label: Message::ToolDimensionChain,
                icon: Some(icons::contour::DIMENSION_CHAIN),
                run: Some(ToolKind::Dimension(DimensionTool::Chain(DimensionOrientation::Smart))),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "scene.dimensions.angular",
                label: Message::ToolDimensionAngular,
                icon: Some(icons::contour::DIMENSION_ANGULAR),
                run: Some(ToolKind::Dimension(DimensionTool::Angular)),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "scene.dimensions.radius",
                label: Message::ToolDimensionRadius,
                icon: Some(icons::contour::DIMENSION_RADIUS),
                run: Some(ToolKind::Dimension(DimensionTool::Radius)),
                method: Some(Message::ToolDimensionRadius),
                variants: &[VariantSpec {
                    id: "scene.dimensions.radius.diameter",
                    label: Message::ToolDiameter,
                    icon: Some(icons::contour::DIMENSION_DIAMETER),
                    run: Some(ToolKind::Dimension(DimensionTool::Diameter)),
                }],
            },
            ToolSpec {
                id: "scene.dimensions.arc-length",
                label: Message::ToolDimensionArcLength,
                icon: Some(icons::contour::DIMENSION_ANGULAR),
                run: Some(ToolKind::Dimension(DimensionTool::ArcLength)),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "scene.dimensions.ordinate",
                label: Message::ToolDimensionOrdinate,
                icon: Some(icons::contour::DIMENSION_LINEAR),
                run: Some(ToolKind::Dimension(DimensionTool::Ordinate(DimensionOrientation::Smart))),
                method: None,
                variants: &[],
            },
        ],
    },
];

const VIEW: [GroupSpec; 5] = [
    GroupSpec {
        id: "view.projection",
        label: Message::GroupProjection,
        tools: &[
            ToolSpec {
                id: "view.projection.toggle",
                label: Message::ToolProjection,
                icon: Some(icons::view::ORTHOGRAPHIC),
                run: Some(ToolKind::Projection),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "view.projection.frame-all",
                label: Message::ToolFrameAll,
                icon: Some(icons::view::FRAME_ALL),
                run: Some(ToolKind::FrameAll),
                method: None,
                variants: &[],
            },
        ],
    },
    GroupSpec {
        id: "view.display",
        label: Message::GroupDisplay,
        tools: &[
            planned("view.display.style", Message::ToolStyle),
            planned("view.display.contours", Message::ToolContours),
            // The shadow is a view mode: its switch sits in this group beside the intensity field
            // the group draws, and one cell of a split may draw it while its neighbour does not
            // (U107).
            ToolSpec {
                id: "view.display.shadows",
                label: Message::ToolShadows,
                icon: Some(icons::view::SHADOWS),
                run: Some(ToolKind::Shadows),
                method: None,
                variants: &[],
            },
            // The tiling grid sits beside the shadow switch: both are display modes of one view and
            // neither changes the document (Y16).
            ToolSpec {
                id: "view.display.decor_grid",
                label: Message::ToolDecorGrid,
                icon: Some(icons::view::DECOR_GRID),
                run: Some(ToolKind::DecorGrid),
                method: None,
                variants: &[],
            },
            planned("view.display.section", Message::ToolSection),
        ],
    },
    GroupSpec {
        id: "view.layout",
        label: Message::GroupLayout,
        tools: &[
            planned("view.layout.one", Message::ToolLayoutOne),
            planned("view.layout.two", Message::ToolLayoutTwo),
            planned("view.layout.four", Message::ToolLayoutFour),
            planned("view.layout.maximize", Message::ToolMaximize),
        ],
    },
    GroupSpec {
        id: "view.navigation",
        label: Message::GroupNavigation,
        tools: &[
            planned("view.navigation.orbit", Message::ToolOrbit),
            planned("view.navigation.pan", Message::ToolPan),
            planned("view.navigation.zoom", Message::ToolZoom),
        ],
    },
    // One cell per kind, in the resolver's own order: a corner, a crossing, a middle, a centre, a
    // perpendicular, a tangent, an edge, a face, a world axis and the grid. The set is the one the
    // pointer resolver answers with, so a cell cannot offer a snap the resolver does not have
    // (U116). The mode cell after the master switch says how every kind below reads a corner above
    // the plane, and its glyph is the mode in force (U119).
    GroupSpec {
        id: "view.snaps",
        label: Message::GroupSnaps,
        tools: &[
            ToolSpec {
                id: "view.snaps.all",
                label: Message::SnapAll,
                icon: Some(icons::view::SNAP_ALL),
                run: Some(ToolKind::SnapAll),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "view.snaps.mode",
                label: Message::SnapMode,
                icon: Some(icons::view::SNAP_SPACE),
                run: Some(ToolKind::SnapMode),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "view.snaps.vertex",
                label: Message::SnapVertex,
                icon: Some(icons::view::SNAP_VERTEX),
                run: Some(ToolKind::Snap(model::SnapKind::Vertex)),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "view.snaps.intersection",
                label: Message::SnapIntersection,
                icon: Some(icons::view::SNAP_INTERSECTION),
                run: Some(ToolKind::Snap(model::SnapKind::Intersection)),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "view.snaps.midpoint",
                label: Message::SnapMidpoint,
                icon: Some(icons::view::SNAP_MIDPOINT),
                run: Some(ToolKind::Snap(model::SnapKind::Midpoint)),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "view.snaps.centre",
                label: Message::SnapCentre,
                icon: Some(icons::view::SNAP_CENTRE),
                run: Some(ToolKind::Snap(model::SnapKind::Centre)),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "view.snaps.perpendicular",
                label: Message::SnapPerpendicular,
                icon: Some(icons::view::SNAP_PERPENDICULAR),
                run: Some(ToolKind::Snap(model::SnapKind::Perpendicular)),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "view.snaps.tangent",
                label: Message::SnapTangent,
                icon: Some(icons::view::SNAP_TANGENT),
                run: Some(ToolKind::Snap(model::SnapKind::Tangent)),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "view.snaps.edge",
                label: Message::SnapEdge,
                icon: Some(icons::view::SNAP_EDGE),
                run: Some(ToolKind::Snap(model::SnapKind::Edge)),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "view.snaps.face",
                label: Message::SnapFace,
                icon: Some(icons::view::SNAP_FACE),
                run: Some(ToolKind::Snap(model::SnapKind::Face)),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "view.snaps.axis",
                label: Message::SnapAxis,
                icon: Some(icons::view::SNAP_AXIS),
                run: Some(ToolKind::Snap(model::SnapKind::Axis)),
                method: None,
                variants: &[],
            },
            ToolSpec {
                id: "view.snaps.grid",
                // The grid keeps the cell and the key it always had; its word is the kind's.
                label: Message::SnapGrid,
                icon: Some(icons::view::GRID_SNAP),
                run: Some(ToolKind::Snap(model::SnapKind::Grid)),
                method: None,
                variants: &[],
            },
        ],
    },
];

/// A tool whose command does not exist yet: it holds its place and its name in the map.
const fn planned(id: &'static str, label: Message) -> ToolSpec {
    ToolSpec { id, label, icon: None, run: None, method: None, variants: &[] }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::collections::HashSet;

    use super::*;

    /// Every tool of the map, live or planned, with the group it sits in.
    fn every_tool() -> Vec<(&'static GroupSpec, &'static ToolSpec)> {
        let mut tools = Vec::new();
        for tab in tabs() {
            for group in tab.groups {
                for tool in group.tools {
                    tools.push((group, tool));
                }
            }
        }
        tools
    }

    #[test]
    fn the_box_cell_and_the_box_command_are_one_word() {
        // The cell arms the rectangle gesture (ADR 0138), so its own id is a method and not a
        // command; a caller that cannot draw still needs the shape by the word the button prints, so
        // the registry names it with the cell's own message (X105).
        let box_cell = every_tool()
            .into_iter()
            .find(|(_, tool)| tool.id == "model.primitives.cuboid")
            .map(|(_, tool)| tool)
            .expect("the box cell");
        let command = engine::CommandRegistry::new()
            .get(engine::object_cmds::OBJECT_CUBOID_CREATE_ID)
            .expect("the box command is registered");
        assert_eq!(command.label(), box_cell.label, "the button and the registry print two words");
        assert_eq!(box_cell.label.text(text::Lang::En), "Box");
    }

    #[test]
    fn the_cylinder_cell_and_the_cylinder_command_are_one_word() {
        // The cylinder cell draws the constructive profile (ADR 0138), and the parameter alias
        // command carries the cell's own word so command_list finds the same shape the cell prints.
        let cylinder_cell = every_tool()
            .into_iter()
            .find(|(_, tool)| tool.id == "model.primitives.cylinder")
            .map(|(_, tool)| tool)
            .expect("the cylinder cell");
        let command = engine::CommandRegistry::new()
            .get(engine::object_cmds::OBJECT_CYLINDER_CREATE_ID)
            .expect("the cylinder command is registered");
        assert_eq!(command.label(), cylinder_cell.label, "the button and the registry print two words");
        assert_eq!(cylinder_cell.label.text(text::Lang::En), "Cylinder");
    }

    #[test]
    fn the_five_tabs_are_the_approved_nouns_in_order() {
        let names = tabs().iter().map(|tab| tab.label.text(text::Lang::En)).collect::<Vec<_>>();
        assert_eq!(names, ["Sketch", "Model", "Furniture", "Scene", "View"]);
        assert_eq!(tabs()[0].id, "sketch");
        assert_eq!(tab("furniture").map(|tab| tab.id), Some("furniture"));
        assert_eq!(tab("hardware"), None, "hardware is a group of furniture, not a tab");
        assert_eq!(fallback_tab().map(|tab| tab.id), Some("sketch"), "a fresh ribbon opens on the first drawn tab");
    }

    #[test]
    fn every_id_is_unique_and_namespaced_by_its_parent() {
        let mut seen = HashSet::new();
        for tab in tabs() {
            assert!(seen.insert(tab.id), "{} is declared twice", tab.id);
            assert!(!tab.id.contains('.'), "a tab id is one word: {}", tab.id);
            for group in tab.groups {
                assert!(
                    group.id.starts_with(tab.id) && group.id.contains('.'),
                    "{} does not sit in {}",
                    group.id,
                    tab.id
                );
                assert!(seen.insert(group.id), "{} is declared twice", group.id);
                for tool in group.tools {
                    let id = tool.id;
                    assert!(id.starts_with(group.id), "{id} does not sit in {}", group.id);
                    assert!(seen.insert(id), "{id} is declared twice");
                }
                for tool in group.tools {
                    for variant in tool.variants {
                        assert!(variant.id.starts_with(tool.id), "{} does not sit in {}", variant.id, tool.id);
                        assert!(seen.insert(variant.id), "{} is declared twice", variant.id);
                    }
                }
            }
        }
    }

    #[test]
    fn every_tool_is_either_live_or_planned_and_a_group_of_only_planned_tools_is_skipped() {
        let (mut live, mut planned_tools) = (0, 0);
        for (_, tool) in every_tool() {
            if tool.is_live() {
                live += 1;
                assert!(tool.primary().is_some(), "{} is live but runs nothing", tool.id);
                assert!(tool.icon.is_some(), "{} is live and has no artwork", tool.id);
            } else {
                planned_tools += 1;
                assert!(tool.primary().is_none());
            }
        }
        assert!(planned_tools > 0, "the map keeps room for the tools that are not built yet");
        assert!(live > 0, "the ribbon draws at least one live tool");
        for tab in tabs() {
            for group in tab.groups {
                assert_eq!(group.is_live(), group.columns() > 0, "{} is live exactly when it draws a cell", group.id);
                if !group.is_live() {
                    assert_eq!(group.live_tools().count(), 0, "{} is not live but counts a tool", group.id);
                }
            }
        }
        // A tab is drawn exactly when it owns a live group, so a planned-only tab cannot show.
        for tab in tabs() {
            assert_eq!(tab.is_drawn(), tab.live_groups().count() > 0, "{} disagrees with its groups", tab.id);
            if tab.is_drawn() {
                assert!(tab.columns() > 0);
            }
        }
    }

    #[test]
    fn every_live_row_of_the_approved_map_is_on_the_ribbon_today() {
        // The map is the contract: a tab, its groups and the tools the build can run.
        let drawn = |id: &str| tab(id).is_some_and(TabSpec::is_drawn);
        let live = |tab_id: &str| {
            let tab = tab(tab_id).expect("the tab exists");
            let mut ids = tab.live_groups().flat_map(GroupSpec::live_tools).map(|tool| tool.id).collect::<Vec<_>>();
            ids.sort_unstable();
            ids
        };
        assert!(drawn("sketch") && drawn("model") && drawn("furniture") && drawn("scene") && drawn("view"));
        assert_eq!(
            live("sketch"),
            [
                "sketch.booleans.intersect",
                "sketch.booleans.subtract",
                "sketch.booleans.union",
                "sketch.create.arc",
                "sketch.create.circle",
                "sketch.create.line",
                "sketch.create.polygon",
                "sketch.create.polyline",
                "sketch.create.rectangle",
                "sketch.draft.cancel",
                "sketch.draft.close",
                "sketch.measure.length",
            ]
        );
        assert_eq!(
            live("model"),
            [
                "model.arrays.array",
                "model.booleans.intersect",
                "model.booleans.subtract",
                "model.booleans.union",
                "model.create.extrude",
                "model.create.loft",
                "model.create.profile",
                "model.create.sweep",
                "model.primitives.cone",
                "model.primitives.cuboid",
                "model.primitives.cylinder",
                "model.primitives.sphere",
            ]
        );
        // Three live cells: the panel (which fills a niche and, from its own task, draws a board),
        // the contour board, and the by-points board with both its methods (U123, U126).
        assert_eq!(
            live("furniture"),
            [
                "furniture.contact.clear",
                "furniture.contact.detach",
                "furniture.contact.mate",
                "furniture.contact.place",
                "furniture.contact.plane",
                "furniture.machining.apply",
                "furniture.machining.drill",
                "furniture.machining.remove",
                "furniture.panels.bent",
                "furniture.panels.contour",
                "furniture.panels.panel",
                "furniture.panels.plinth",
                "furniture.panels.points",
                "furniture.product.frame",
            ],
            "the post, shelf, wall and niche cells retired (U123); the drill runs from K10"
        );
        assert_eq!(
            live("scene"),
            [
                "scene.dimensions.angular",
                "scene.dimensions.arc-length",
                "scene.dimensions.baseline",
                "scene.dimensions.chain",
                "scene.dimensions.linear",
                "scene.dimensions.ordinate",
                "scene.dimensions.radius",
                "scene.objects.assembly",
                "scene.objects.camera",
                "scene.objects.light",
            ]
        );
        assert_eq!(
            live("view"),
            [
                "view.display.decor_grid",
                "view.display.shadows",
                "view.projection.frame-all",
                "view.projection.toggle",
                "view.snaps.all",
                "view.snaps.axis",
                "view.snaps.centre",
                "view.snaps.edge",
                "view.snaps.face",
                "view.snaps.grid",
                "view.snaps.intersection",
                "view.snaps.midpoint",
                "view.snaps.mode",
                "view.snaps.perpendicular",
                "view.snaps.tangent",
                "view.snaps.vertex",
            ]
        );
    }

    #[test]
    fn every_drawing_tool_names_the_method_the_map_gives_it() {
        // The key of a drawing tool is filed under the method id the tool draws, so the two maps —
        // the tool's kind and the method's id — must name the same pair (U96). The tie is read from
        // the map first, so a method a cell's list starts and no key owns — the line by its angle is
        // one — is held to the same table (X53).
        for (_, spec) in every_tool() {
            for method in spec.methods() {
                if let Some(ToolKind::Draw(tool)) = method.run {
                    assert_eq!(method_id(tool), method.id, "`{}` answers another id", method.id);
                }
            }
        }
        for tool in crate::toolbars::CONTOUR_TOOLS {
            let id = method_id(tool);
            let method = every_tool()
                .into_iter()
                .flat_map(|(_, tool)| tool.methods())
                .find(|method| method.id == id)
                .unwrap_or_else(|| panic!("`{id}` is no method of the map"));
            assert_eq!(method.run, Some(ToolKind::Draw(tool)), "`{id}` does not draw the tool it is filed under");
            assert_eq!(drawing_method(id), Some(tool), "`{id}` answers no drawing tool");
            assert!(method.shortcut.is_some(), "`{id}` has no key in the inventory's table");
        }
    }

    #[test]
    fn the_snaps_group_holds_one_cell_per_kind_in_the_resolvers_order() {
        // The ten cells are the resolver's ten kinds, in its priority order, so a cell cannot offer a
        // snap the pointer does not answer with (U116). The grid keeps the cell and the key it has
        // had since U91.
        let view = tab("view").expect("the view tab");
        let snaps = view.groups.iter().find(|group| group.id == "view.snaps").expect("the snaps group");
        assert_eq!(snaps.label.text(text::Lang::En), "Snaps");
        assert_eq!(snaps.label.text(text::Lang::Ru), "Привязки");
        let tools = snaps.tools.iter().map(|tool| (tool.id, tool.run, tool.key())).collect::<Vec<_>>();
        // The master switch, then the mode every kind below reads a corner by, then the kinds.
        let mut expected = vec![
            ("view.snaps.all", Some(ToolKind::SnapAll), None),
            ("view.snaps.mode", Some(ToolKind::SnapMode), None),
        ];
        expected.extend(model::SnapKind::ALL.into_iter().map(|kind| {
            let id = match kind {
                model::SnapKind::Vertex => "view.snaps.vertex",
                model::SnapKind::Intersection => "view.snaps.intersection",
                model::SnapKind::Midpoint => "view.snaps.midpoint",
                model::SnapKind::Centre => "view.snaps.centre",
                model::SnapKind::Perpendicular => "view.snaps.perpendicular",
                model::SnapKind::Tangent => "view.snaps.tangent",
                model::SnapKind::Edge => "view.snaps.edge",
                model::SnapKind::Face => "view.snaps.face",
                model::SnapKind::Axis => "view.snaps.axis",
                model::SnapKind::Grid => "view.snaps.grid",
            };
            let key = (kind == model::SnapKind::Grid).then_some("G");
            (id, Some(ToolKind::Snap(kind)), key)
        }));
        assert_eq!(tools, expected, "the master switch, the mode, then the ten kinds corner to grid");
        let display = view.groups.iter().find(|group| group.id == "view.display").expect("the display group");
        assert!(
            display.tools.iter().all(|tool| !matches!(tool.run, Some(ToolKind::Snap(_)))),
            "a snap cell belongs to the Snaps group and not to Display"
        );
        // The Display group holds the shadow's switch and no number: the intensity is a workspace
        // value and its one control is the slider in Settings › View (U110).
        let shadows = display.tools.iter().find(|tool| tool.id == "view.display.shadows").expect("the shadow cell");
        assert_eq!(shadows.run, Some(ToolKind::Shadows));
        assert_eq!(shadows.icon, Some(icons::view::SHADOWS));
        // The tiling grid is the second display mode beside the shadow's, and no number comes with
        // it: its step is the board's own picture (Y16).
        let grid = display.tools.iter().find(|tool| tool.id == "view.display.decor_grid").expect("the grid cell");
        assert_eq!(grid.run, Some(ToolKind::DecorGrid));
        assert_eq!(grid.icon, Some(icons::view::DECOR_GRID));
        assert_eq!(display.columns(), 2, "the two display switches are the group's cells");
    }

    #[test]
    fn the_model_tab_offers_a_box_and_names_no_cube() {
        // The one solid primitive is a box with three independent sides; the cube, its edge and its
        // message left the ribbon with schema 23 (ADR 0101).
        let model = tab("model").expect("the model tab");
        for tool in model.live_groups().flat_map(GroupSpec::live_tools) {
            let label = tool.label.text(text::Lang::En);
            assert!(!tool.id.contains("cube"), "{} is still a cube cell", tool.id);
            assert!(!label.contains("Cube"), "{} still says cube", tool.id);
        }
        let box_tool = model
            .live_groups()
            .flat_map(GroupSpec::live_tools)
            .find(|tool| tool.run == Some(ToolKind::Body(DrawTool::Rectangle)))
            .expect("the box cell");
        assert_eq!(box_tool.id, "model.primitives.cuboid");
        assert_eq!(box_tool.label.text(text::Lang::En), "Box");
        assert_eq!(box_tool.icon, Some(icons::primitives::CUBOID));
        // The box and the cylinder are drawn, not placed: each cell lists the sketch's methods of
        // its own figure, so a body learns the whole grammar the sketch already had (ADR 0138).
        let methods: Vec<_> = box_tool.methods().map(|method| method.run).collect();
        assert_eq!(
            methods,
            vec![
                Some(ToolKind::Body(DrawTool::Rectangle)),
                Some(ToolKind::Body(DrawTool::RectangleFromCenter)),
                Some(ToolKind::Body(DrawTool::RectangleFromCenterDirected)),
                Some(ToolKind::Body(DrawTool::RectangleTilted)),
            ],
            "every rectangle method drives the box"
        );
        let cylinder = model
            .live_groups()
            .flat_map(GroupSpec::live_tools)
            .find(|tool| tool.id == "model.primitives.cylinder")
            .expect("the cylinder cell");
        let methods: Vec<_> = cylinder.methods().map(|method| method.run).collect();
        assert_eq!(
            methods,
            vec![
                Some(ToolKind::Body(DrawTool::Circle)),
                Some(ToolKind::Body(DrawTool::CircleDiameter)),
                Some(ToolKind::Body(DrawTool::CircleThreePoints)),
                Some(ToolKind::Body(DrawTool::CircleTangent)),
            ],
            "every circle method draws the cylinder's rim"
        );
    }

    #[test]
    fn the_sphere_cell_draws_its_three_rounds() {
        // The sphere is drawn, not placed by one click: its cell carries the circle methods, and each
        // method is one stage table entry with the plates of the circle it is built around (ADR 0139).
        let sphere = tab("model")
            .expect("the model tab")
            .live_groups()
            .flat_map(GroupSpec::live_tools)
            .find(|tool| tool.id == "model.primitives.sphere")
            .expect("the sphere cell");
        assert_eq!(sphere.label.text(text::Lang::En), "Sphere");
        assert_eq!(sphere.icon, Some(icons::primitives::SPHERE), "the cell keeps the sphere's own glyph");
        let methods = sphere.methods().map(|method| (method.id, method.label, method.run)).collect::<Vec<_>>();
        assert_eq!(
            methods,
            vec![
                (
                    "model.primitives.sphere",
                    Message::ToolCentreRadius,
                    Some(ToolKind::Primitive { kind: PrimitiveKind::Sphere, tool: DrawTool::Sphere })
                ),
                (
                    "model.primitives.sphere.diameter",
                    Message::ToolCentreDiameter,
                    Some(ToolKind::Primitive { kind: PrimitiveKind::Sphere, tool: DrawTool::SphereDiameter })
                ),
                (
                    "model.primitives.sphere.three-points",
                    Message::ToolThreePoints,
                    Some(ToolKind::Primitive { kind: PrimitiveKind::Sphere, tool: DrawTool::SphereThreePoints })
                ),
            ],
            "the centre, the diameter and three points draw the same ball"
        );
        assert_eq!(
            (methods[0].1.text(text::Lang::En), methods[1].1.text(text::Lang::En)),
            ("Centre and radius", "Centre and diameter")
        );
        assert_eq!(methods[2].1.text(text::Lang::En), "Through 3 points");
        for (id, _, run) in methods {
            let Some(ToolKind::Primitive { tool, .. }) = run else {
                panic!("`{id}` places a primitive");
            };
            assert_eq!(method_id(tool), id, "`{id}` answers another id");
        }
        for method in sphere.methods() {
            assert!(method.icon.is_some(), "`{}` draws its own glyph", method.id);
        }
    }

    #[test]
    fn the_frame_cell_offers_the_card_and_the_two_drawn_methods() {
        let frame = tab("furniture")
            .expect("furniture")
            .live_groups()
            .flat_map(GroupSpec::live_tools)
            .find(|tool| tool.id == "furniture.product.frame")
            .expect("the frame cell");
        let methods: Vec<_> = frame.methods().map(|method| (method.id, method.run)).collect();
        assert_eq!(
            methods,
            vec![
                ("furniture.product.frame", Some(ToolKind::Product)),
                ("furniture.product.frame.draw", Some(ToolKind::ProductBox(DrawTool::Rectangle))),
                ("furniture.product.frame.contour", Some(ToolKind::ProductContour)),
            ],
            "the card is the tool's own method, the drawn box its second and the drawn outline its third (ADR 0101, ADR 0159)"
        );
        let drawn = frame.variants.first().expect("the drawn box");
        assert_eq!(drawn.label.text(text::Lang::En), "Frame by drawing");
        let contour = frame.variants.get(1).expect("the drawn outline");
        assert_eq!(contour.label.text(text::Lang::En), "Frame from contour");
        assert!(
            frame.variants.iter().all(|variant| variant.run.is_some()),
            "the split cell only offers a method that runs"
        );
    }

    #[test]
    fn every_tool_kind_appears_exactly_once() {
        let kinds = [
            ToolKind::CloseDraft,
            ToolKind::CancelDraft,
            ToolKind::Extrude,
            ToolKind::Profile,
            ToolKind::Sweep,
            ToolKind::Loft,
            ToolKind::Plinth,
            ToolKind::AreaPull,
            ToolKind::Product,
            ToolKind::ProductBox(DrawTool::Rectangle),
            ToolKind::ProductContour,
            ToolKind::PanelContour,
            ToolKind::PanelPoints(PanelPoints::Three),
            ToolKind::PanelPoints(PanelPoints::Ring),
            ToolKind::PanelPoints(PanelPoints::Bent),
            ToolKind::Fill,
            ToolKind::Assembly,
            ToolKind::Camera,
            ToolKind::Light,
            ToolKind::FrameAll,
            ToolKind::Projection,
            ToolKind::SnapAll,
            ToolKind::SnapMode,
            ToolKind::Snap(model::SnapKind::Vertex),
            ToolKind::Snap(model::SnapKind::Intersection),
            ToolKind::Snap(model::SnapKind::Midpoint),
            ToolKind::Snap(model::SnapKind::Centre),
            ToolKind::Snap(model::SnapKind::Perpendicular),
            ToolKind::Snap(model::SnapKind::Tangent),
            ToolKind::Snap(model::SnapKind::Edge),
            ToolKind::Snap(model::SnapKind::Face),
            ToolKind::Snap(model::SnapKind::Axis),
            ToolKind::Snap(model::SnapKind::Grid),
            ToolKind::Shadows,
            ToolKind::DecorGrid,
            ToolKind::Measure,
            ToolKind::Drilling,
            ToolKind::DrillingMachining { apply: true },
            ToolKind::DrillingMachining { apply: false },
            ToolKind::ContactPlane,
            ToolKind::ContactPlace,
            ToolKind::ContactDetach,
            ToolKind::ContactClear,
            ToolKind::ContactMate,
            ToolKind::ContourBoolean(engine::ContourOp::Union),
            ToolKind::ContourBoolean(engine::ContourOp::Subtract),
            ToolKind::ContourBoolean(engine::ContourOp::Intersect),
            ToolKind::BodyBoolean(engine::ContourOp::Union),
            ToolKind::BodyBoolean(engine::ContourOp::Subtract),
            ToolKind::BodyBoolean(engine::ContourOp::Intersect),
            ToolKind::Array,
            ToolKind::Dimension(DimensionTool::Linear(DimensionOrientation::Smart)),
            ToolKind::Dimension(DimensionTool::Linear(DimensionOrientation::Horizontal)),
            ToolKind::Dimension(DimensionTool::Linear(DimensionOrientation::Vertical)),
            ToolKind::Dimension(DimensionTool::Linear(DimensionOrientation::Aligned)),
            ToolKind::Dimension(DimensionTool::Baseline(DimensionOrientation::Smart)),
            ToolKind::Dimension(DimensionTool::Chain(DimensionOrientation::Smart)),
            ToolKind::Dimension(DimensionTool::Angular),
            ToolKind::Dimension(DimensionTool::Radius),
            ToolKind::Dimension(DimensionTool::Diameter),
            ToolKind::Dimension(DimensionTool::ArcLength),
            ToolKind::Dimension(DimensionTool::Ordinate(DimensionOrientation::Smart)),
            ToolKind::Primitive { kind: PrimitiveKind::Sphere, tool: DrawTool::Sphere },
            ToolKind::Primitive { kind: PrimitiveKind::Sphere, tool: DrawTool::SphereDiameter },
            ToolKind::Primitive { kind: PrimitiveKind::Sphere, tool: DrawTool::SphereThreePoints },
            ToolKind::Primitive { kind: PrimitiveKind::Cone, tool: DrawTool::Cone },
            ToolKind::Primitive { kind: PrimitiveKind::Cone, tool: DrawTool::ConeDiameter },
            ToolKind::Primitive { kind: PrimitiveKind::Cone, tool: DrawTool::ConeThreePoints },
            ToolKind::Body(DrawTool::Rectangle),
            ToolKind::Body(DrawTool::RectangleFromCenter),
            ToolKind::Body(DrawTool::RectangleFromCenterDirected),
            ToolKind::Body(DrawTool::RectangleTilted),
            ToolKind::Body(DrawTool::Circle),
            ToolKind::Body(DrawTool::CircleDiameter),
            ToolKind::Body(DrawTool::CircleThreePoints),
            ToolKind::Body(DrawTool::CircleTangent),
            ToolKind::Draw(DrawTool::Line),
            ToolKind::Draw(DrawTool::LineByAngle),
            ToolKind::Draw(DrawTool::Polyline),
            ToolKind::Draw(DrawTool::Arc),
            ToolKind::Draw(DrawTool::ArcFromCenter),
            ToolKind::Draw(DrawTool::ArcByRadius),
            ToolKind::Draw(DrawTool::Rectangle),
            ToolKind::Draw(DrawTool::RectangleFromCenter),
            ToolKind::Draw(DrawTool::RectangleFromCenterDirected),
            ToolKind::Draw(DrawTool::Circle),
            ToolKind::Draw(DrawTool::CircleDiameter),
            ToolKind::Draw(DrawTool::CircleThreePoints),
            ToolKind::Draw(DrawTool::CircleTangent),
            ToolKind::Draw(DrawTool::RegularPolygon),
            ToolKind::Draw(DrawTool::PolygonApothem),
            ToolKind::Draw(DrawTool::PolygonByEdge),
            ToolKind::Draw(DrawTool::RectangleTilted),
        ];
        let mut seen = Vec::new();
        for (_, tool) in every_tool() {
            if let Some(kind) = tool.run {
                seen.push((tool.id, kind));
            }
            for variant in tool.variants {
                if let Some(kind) = variant.run {
                    seen.push((variant.id, kind));
                }
            }
        }
        for kind in kinds {
            let holders = seen.iter().filter(|(_, held)| *held == kind).map(|(id, _)| *id).collect::<Vec<_>>();
            assert_eq!(holders.len(), 1, "{kind:?} is reachable from {holders:?}");
        }
        assert_eq!(seen.len(), kinds.len(), "a tool runs a kind the list does not name: {seen:?}");
    }

    #[test]
    fn the_row_is_counted_from_the_spec() {
        let sketch = tab("sketch").expect("sketch");
        // Six creation tools, the ruler, the draft pair and the three contour booleans.
        assert_eq!(sketch.columns(), 12);
        // The planned groups draw nothing, so the Model tab is the four primitives, the profile
        // member, the extrusion, the loft, the sweep, the array tool and the three body booleans
        // (W1, N42, F1, F2, U222).
        assert_eq!(tab("model").expect("model").columns(), 12);
        // The Products group's one cell, the Panels group's five live ones (U123, U126, N43, U218),
        // the machining group's three (K10, U131) and the contact group's five (U214, U217).
        assert_eq!(tab("furniture").expect("furniture").columns(), 14);
        assert_eq!(tab("scene").expect("scene").columns(), 10);
        // The View tab's four cells beside the groups are the projection pair and the two display
        // switches: the Snaps group of twelve cells is the second row.
        assert_eq!(tab("view").expect("view").columns(), 16);
        let widest = tabs().iter().map(TabSpec::columns).max().unwrap_or(0);
        assert_eq!(widest, 16, "the View tab's Snaps row is the widest row of the map");
        for tab in tabs() {
            assert!(tab.columns() <= widest);
        }
        // The View tab's widest row is the Snaps group's twelve cells — the master switch, the mode
        // and the ten kinds — and its four other cells, the projection pair and the two display
        // switches, join it on that row.
        assert_eq!(tab("view").expect("view").columns(), model::SnapKind::ALL.len() + 6);
    }

    #[test]
    fn a_row_counts_its_live_tools_and_nothing_else() {
        for group in tabs().iter().flat_map(|tab| tab.groups) {
            assert_eq!(group.columns(), group.live_tools().count(), "{} counts more than its tools", group.id);
            assert!(group.columns() <= group.tools.len(), "{} counts a cell it does not hold", group.id);
        }
    }
}
