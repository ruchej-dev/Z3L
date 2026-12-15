//! The three panel types a maker names, and the frame each one stands in.
//!
//! A panel's local frame is the same for every type: `X` is its length, `Y` its width and `Z` its
//! thickness, and the thickness is the material's number rather than the caller's. What a type
//! decides is which way that frame stands in the product, and which class the part plays — so a
//! caller that says «стойка» gets an upright board without turning a quaternion by hand (X117).
//!
//! The rotations are the ones the fill tool already measured ([`crate::Fill`] and the stance it
//! drives, ADR 0105, ADR 0082). This type is the adapter between the maker's word and that table,
//! so one caller — the typed create, the void fill or a later points-and-contour create — cannot
//! disagree about where a board's zero corner is.

use geom::DQuat;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use text::Message;

use crate::{ClassCode, Fill, Panel, Placement, PlacementError, RectEdge};

/// A standard panel: the upright, the horizontal and the board that stands in the frontal plane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PanelType {
    /// A horizontal board: its length runs along the product's `X`, its width along `Y`, and its
    /// thickness up `Z`.
    #[default]
    Shelf,
    /// An upright board: its length runs up, its width along the product's depth, and its thickness
    /// across the product's `X`.
    Post,
    /// A board in the frontal plane: its length runs up, its width across the product, and its
    /// thickness along the product's depth.
    Wall,
}

impl PanelType {
    /// Every type, in the order the picker and the guide list them.
    pub const ALL: [Self; 3] = [Self::Shelf, Self::Post, Self::Wall];

    /// The word a caller sends and the guide prints.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Shelf => "shelf",
            Self::Post => "post",
            Self::Wall => "wall",
        }
    }

    /// The axis pair the type fills, which is what its class's traits carry.
    pub const fn fill(self) -> Fill {
        match self {
            Self::Shelf => Fill::WidthAndDepth,
            Self::Post => Fill::HeightAndDepth,
            Self::Wall => Fill::WidthAndHeight,
        }
    }

    /// The registry code of the class a part of this type plays.
    ///
    /// `10.11` horizontal, `10.10` upright and `10.12` back panel, the three rows
    /// `docs/domain/classes.md` names for the three fills. A registry that lost one of them answers
    /// `None` rather than a guessed code.
    pub const fn code(self) -> u32 {
        match self {
            Self::Shelf => 101_100,
            Self::Post => 101_000,
            Self::Wall => 101_200,
        }
    }

    /// The class the type plays, or `None` when the registry does not carry its row.
    pub fn class(self) -> Option<ClassCode> {
        ClassCode::from_code(self.code())
    }

    /// The type a class code names, or `None` for a class that is no standard panel type.
    ///
    /// This is the fallback a caller reads when the document's own type is not available (U140):
    /// `10.11` is a shelf, `10.10` a post and `10.12` a wall, and every other class — a door
    /// included — names none.
    pub fn from_class(class: ClassCode) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.code() == class.value())
    }

    /// The type a panel is read as for the words of its ends (U140): the document's own kind,
    /// and the class code only as the fallback when a raw-created or imported panel carries the
    /// default shelf kind.
    pub fn of_panel(panel: &Panel, class: Option<ClassCode>) -> Self {
        let stored = panel.kind();
        if stored != Self::Shelf {
            return stored;
        }
        class.and_then(Self::from_class).unwrap_or(stored)
    }

    /// The maker's word for one rectangle edge of this type (U140).
    ///
    /// The document's own edge id stays the label; this is the hover a maker knows: for a shelf
    /// read from above counter-clockwise from the rear, for a post from the left clockwise, and for
    /// a wall frontally counter-clockwise.
    pub const fn rect_edge_name(self, edge: RectEdge) -> Message {
        match (self, edge) {
            (Self::Shelf, RectEdge::Bottom) => Message::EndRear,
            (Self::Shelf, RectEdge::Right) => Message::EndLeft,
            (Self::Shelf, RectEdge::Top) => Message::EndFront,
            (Self::Shelf, RectEdge::Left) => Message::EndRight,
            (Self::Post, RectEdge::Bottom) => Message::EndRear,
            (Self::Post, RectEdge::Right) => Message::EndTop,
            (Self::Post, RectEdge::Top) => Message::EndFront,
            (Self::Post, RectEdge::Left) => Message::EndBottom,
            (Self::Wall, RectEdge::Bottom) => Message::EndRight,
            (Self::Wall, RectEdge::Right) => Message::EndTop,
            (Self::Wall, RectEdge::Top) => Message::EndLeft,
            (Self::Wall, RectEdge::Left) => Message::EndBottom,
        }
    }

    /// The type whose stance a fill's axis pair names.
    pub const fn from_fill(fill: Fill) -> Self {
        match fill {
            Fill::WidthAndDepth => Self::Shelf,
            Fill::HeightAndDepth => Self::Post,
            Fill::WidthAndHeight => Self::Wall,
        }
    }

    /// The rotation that stands the panel's local frame in the product.
    ///
    /// The length axis never points down: a board is born standing on its base face, which is what
    /// keeps its zero corner at the bottom of the part instead of hanging the part under it (X117).
    pub fn rotation(self) -> DQuat {
        crate::project::fill::stance_rotation(self.fill())
    }

    /// The panel-local frame's stance in the product: a rotation without a translation.
    pub fn stance(self) -> Placement {
        Placement::new(geom::DVec3::ZERO, self.rotation()).unwrap_or(Placement::IDENTITY)
    }

    /// The frame a stored node placement really stands the panel's local geometry in.
    ///
    /// `stored` is what the node carries in the document (translation in the parent frame and the
    /// part's own rotation); composing the type's stance after it turns the panel's local frame —
    /// length `X`, width `Y`, thickness `Z` — into the parent frame (U139).
    pub fn frame_placement(self, stored: Placement) -> Result<Placement, PlacementError> {
        Placement::compose(stored, self.stance())
    }

    /// The node placement that makes `frame` when the type's stance is composed after it.
    ///
    /// This is the write side of [`Self::frame_placement`]: a creation path that measured the
    /// panel-local frame in the parent passes the effective frame here and stores the answer, so the
    /// stance never enters the document's placement (U139).
    pub fn stored_placement(self, frame: Placement) -> Result<Placement, PlacementError> {
        let inverse = Placement::new(geom::DVec3::ZERO, self.rotation().conjugate())?;
        let composed = Placement::compose(frame, inverse)?;
        // A rotation and its negation are the same turn; keep the representative with a positive
        // scalar part so a part born in its own stance stores the identity quaternion exactly.
        let rotation = composed.rotation();
        let rotation = if rotation.w < 0.0 { -rotation } else { rotation };
        // A frame that is the type's stance to the last floating-point bit leaves the identity
        // exactly, so a fresh part compares equal to the identity placement as well as to it in
        // Euler angles.
        let rotation = if rotation.w > 1.0 - 1.0e-12 { geom::DQuat::IDENTITY } else { rotation };
        Placement::new(composed.translation(), rotation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_type_stands_its_length_axis_up_or_level_and_never_down() {
        // The local `X` is the length and `+Z` is up: a shelf lays its length along `+X`, and both
        // upright types stand theirs along `+Z`. No type points its length at `−Z`, which is the
        // bug the typed create exists to prevent (X117, ADR 0082).
        for panel in PanelType::ALL {
            let length = panel.rotation() * geom::DVec3::X;
            let upwards = match panel {
                PanelType::Shelf => (length - geom::DVec3::X).length() < 1.0e-12,
                PanelType::Post | PanelType::Wall => (length - geom::DVec3::Z).length() < 1.0e-12,
            };
            assert!(upwards, "{} turns its length axis to {length:?}", panel.word());
        }
    }

    #[test]
    fn every_type_names_a_class_the_registry_carries_and_the_fill_it_fills() {
        for panel in PanelType::ALL {
            let class = panel.class().expect("the registry carries the type's row");
            assert_eq!(class.value(), panel.code(), "{}", panel.word());
            let traits = class.row().and_then(|row| row.traits()).expect("the row has traits");
            assert_eq!(traits.fill(), Some(panel.fill()), "{} fills its own pair", panel.word());
        }
    }

    #[test]
    fn a_type_serializes_as_its_word() {
        assert_eq!(serde_json::to_value(PanelType::Post).expect("a word"), serde_json::json!("post"));
        assert_eq!(serde_json::from_value::<PanelType>(serde_json::json!("wall")).expect("a type"), PanelType::Wall);
    }

    #[test]
    fn a_frame_stores_the_placement_without_its_stance_and_stands_it_back() {
        // U139: a creation that measured the panel-local frame in the parent stores the node
        // placement without the type's stance, and the type puts it back; a frame built in the
        // type's own stance therefore stores the identity rotation.
        for kind in PanelType::ALL {
            let frame = kind.stance();
            let stored = kind.stored_placement(frame).expect("the stance comes off");
            assert_eq!(stored.rotation(), geom::DQuat::IDENTITY, "{}: a fresh part reads 0/0/0", kind.word());
            assert_eq!(stored.translation(), geom::DVec3::ZERO, "{}: the stance has no translation", kind.word());
            let back = kind.frame_placement(stored).expect("the stance goes back");
            assert!(back.same_transform(frame), "{}: the frame is the one measured", kind.word());
        }
    }

    #[test]
    fn a_type_names_the_fill_and_the_class_it_belongs_to() {
        assert_eq!(PanelType::from_fill(Fill::WidthAndDepth), PanelType::Shelf);
        assert_eq!(PanelType::from_fill(Fill::HeightAndDepth), PanelType::Post);
        assert_eq!(PanelType::from_fill(Fill::WidthAndHeight), PanelType::Wall);
        for kind in PanelType::ALL {
            let class = kind.class().expect("the registry carries the type");
            assert_eq!(PanelType::from_class(class), Some(kind), "{}", kind.word());
        }
        let door = ClassCode::from_code(102_000).expect("a door class");
        assert_eq!(PanelType::from_class(door), None, "a door is no standard type");
    }

    #[test]
    fn a_board_built_with_its_type_and_a_board_turned_in_its_placement_share_the_same_world() {
        // The same board's world vertices, bounds and machining are unchanged from the version that
        // carried the turn in the placement (U139).
        use crate::*;
        use geom::{DQuat, DVec3};
        let at = DVec3::new(100.0, 200.0, 300.0);
        let size = PanelNominalSize::new(
            units::Length::from_millimetres(600).expect("a length"),
            units::Length::from_millimetres(400).expect("a width"),
        )
        .expect("a size");
        let thickness = units::Length::from_millimetres(18).expect("a thickness");
        let root = |id| Container::new(Id::new(id).expect("an id"), "Root", Placement::IDENTITY, Vec::new());
        for kind in PanelType::ALL {
            let mut new_project = Project::new(root(1)).expect("a project");
            let root_id = new_project.root().id();
            let stored = Placement::new(at, DQuat::IDENTITY).expect("a placement");
            let new_id = new_project
                .add_panel_of_kind(root_id, "New", size, None, thickness, stored, kind)
                .expect("the typed panel lands");
            new_project
                .add_cutout(
                    new_id,
                    CutoutShape::Rectangle(
                        PanelRect::new(
                            units::Length::from_millimetres(40).expect("x"),
                            units::Length::from_millimetres(50).expect("y"),
                            units::Length::from_millimetres(120).expect("width"),
                            units::Length::from_millimetres(80).expect("height"),
                        )
                        .expect("a cutout"),
                    ),
                    CutoutDepth::Through,
                    FaceSide::A,
                )
                .expect("the cutout lands");

            let mut old_project = Project::new(root(1)).expect("a project");
            let old_root = old_project.root().id();
            let turned = Placement::new(at, kind.rotation()).expect("the old placement");
            let old_id =
                old_project.add_panel(old_root, "Old", size, None, thickness, turned).expect("the old panel lands");
            old_project
                .add_cutout(
                    old_id,
                    CutoutShape::Rectangle(
                        PanelRect::new(
                            units::Length::from_millimetres(40).expect("x"),
                            units::Length::from_millimetres(50).expect("y"),
                            units::Length::from_millimetres(120).expect("width"),
                            units::Length::from_millimetres(80).expect("height"),
                        )
                        .expect("a cutout"),
                    ),
                    CutoutDepth::Through,
                    FaceSide::A,
                )
                .expect("the cutout lands");

            let new_world = new_project.world_placement(new_id).expect("a world frame");
            let old_world = old_project.world_placement(old_id).expect("a world frame");
            assert!(new_world.same_transform(old_world), "{}: the same world frame", kind.word());
            assert_eq!(
                new_project.world_box(new_id),
                old_project.world_box(old_id),
                "{}: the same world box",
                kind.word()
            );
            let new_panel = new_project.panel(new_id).expect("a panel");
            let old_panel = old_project.panel(old_id).expect("a panel");
            assert_eq!(new_panel.machining(), old_panel.machining(), "{}: machining stays panel-local", kind.word());
            assert_eq!(new_panel.placement().rotation(), DQuat::IDENTITY, "{}: the node reads 0/0/0", kind.word());
            assert_eq!(new_panel.kind(), kind, "{}: the type is stored", kind.word());
        }
    }
    #[test]
    fn each_type_names_its_four_ends_in_the_products_words() {
        let english = |kind: PanelType| -> Vec<&'static str> {
            RectEdge::ALL.into_iter().map(|edge| kind.rect_edge_name(edge).text(text::Lang::En)).collect()
        };
        assert_eq!(english(PanelType::Shelf), vec!["Rear", "Left", "Front", "Right"]);
        assert_eq!(english(PanelType::Post), vec!["Rear", "Top", "Front", "Bottom"]);
        assert_eq!(english(PanelType::Wall), vec!["Right", "Top", "Left", "Bottom"]);
        assert_eq!(PanelType::Post.rect_edge_name(RectEdge::Bottom).text(text::Lang::Ru), "Задний");
        assert_eq!(PanelType::Post.rect_edge_name(RectEdge::Right).text(text::Lang::Ru), "Верхний");
    }

    #[test]
    fn the_class_code_is_the_fallback_when_the_stored_kind_is_the_default_shelf() {
        let panel = crate::fixtures::sample_panel(crate::Id::new(2).expect("id"), "Shelf");
        assert_eq!(PanelType::of_panel(&panel, None), PanelType::Shelf, "no class keeps the stored type");
        let vertical = ClassCode::VERTICAL_PANEL;
        assert_eq!(PanelType::of_panel(&panel, Some(vertical)), PanelType::Post, "the class names a post");
        let wall = ClassCode::BACK_PANEL;
        assert_eq!(PanelType::of_panel(&panel, Some(wall)), PanelType::Wall, "and a wall");
        let door = ClassCode::from_code(102_000).expect("a door class");
        assert_eq!(PanelType::of_panel(&panel, Some(door)), PanelType::Shelf, "a door is no standard type");
        let mut stored_post = panel;
        stored_post.set_kind(PanelType::Post);
        assert_eq!(
            PanelType::of_panel(&stored_post, Some(ClassCode::HORIZONTAL_PANEL)),
            PanelType::Post,
            "the stored kind wins over a fallback class"
        );
    }
}
