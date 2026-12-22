//! Document commands for a panel, in the three areas its data divides into.
//!
//! `panel.rs` holds the panel itself — creation, stored outline, name, nominal size, material,
//! thickness and end bevel;
//! `machining.rs` its machining records; `banding.rs` the edge and corner trims of its outline.
//! This module holds no command: it declares the areas and re-exports every id, label, parameter
//! type and spec, so the registry and the UI keep reaching a command through `panel_cmds`.
//!
//! Changes when: a panel command area is added, split or removed.

mod banding;
mod fill;
mod machining;
mod panel;

pub(crate) use banding::{
    BOW_CLEAR, BOW_SET, CORNER_BANDING_CLEAR, CORNER_BANDING_SET, CORNER_CLEAR, CORNER_SET, EDGE_BANDING_CLEAR,
    EDGE_BANDING_SET, EDGE_BANDING_SET_MANY, RING_BANDING_CLEAR, RING_BANDING_SET,
};
pub use banding::{
    BOW_CLEAR_ID, BOW_CLEAR_LABEL, BOW_SET_ID, BOW_SET_LABEL, CORNER_BANDING_CLEAR_ID, CORNER_BANDING_CLEAR_LABEL,
    CORNER_BANDING_SET_ID, CORNER_BANDING_SET_LABEL, CORNER_CLEAR_ID, CORNER_CLEAR_LABEL, CORNER_SET_ID,
    CORNER_SET_LABEL, EDGE_BANDING_CLEAR_ID, EDGE_BANDING_CLEAR_LABEL, EDGE_BANDING_SET_ID, EDGE_BANDING_SET_LABEL,
    EDGE_BANDING_SET_MANY_ID, EDGE_BANDING_SET_MANY_LABEL, EdgeRule, RING_BANDING_CLEAR_ID, RING_BANDING_CLEAR_LABEL,
    RING_BANDING_SET_ID, RING_BANDING_SET_LABEL,
};
pub use banding::{
    PanelBowClear, PanelBowSet, PanelCornerBandingClear, PanelCornerBandingSet, PanelCornerClear, PanelCornerSet,
    PanelEdgeBandingClear, PanelEdgeBandingSet, PanelEdgeBandingSetMany, PanelRingBandingClear, PanelRingBandingSet,
};

pub(crate) use fill::FILL;
pub use fill::{FILL_ID, FILL_LABEL, PanelFill};

pub(crate) use machining::{MACHINING_ADD, MACHINING_MOVE, MACHINING_REMOVE, MACHINING_UPDATE, PANEL_CUTOUT_CUT};
pub use machining::{
    MACHINING_ADD_ID, MACHINING_ADD_LABEL, MACHINING_MOVE_ID, MACHINING_MOVE_LABEL, MACHINING_REMOVE_ID,
    MACHINING_REMOVE_LABEL, MACHINING_UPDATE_ID, MACHINING_UPDATE_LABEL, PANEL_CUTOUT_CUT_ID, PANEL_CUTOUT_CUT_LABEL,
};
pub use machining::{
    PanelCutoutCut, PanelMachiningAdd, PanelMachiningMove, PanelMachiningRemove, PanelMachiningUpdate,
};

pub(crate) use panel::{
    BEND_CLEAR, BEND_SET, BEVEL_CLEAR, BEVEL_SET, BUILD_SET, CONTOUR_CREATE, CREATE, CREATE_STANDARD,
    EDGE_PROFILE_CLEAR, EDGE_PROFILE_SET, MATERIAL_SET, OUTLINE_CONTOUR, OUTLINE_SET, RENAME, RESIZE, THICKNESS_SET,
    TRIM_SET,
};
pub use panel::{
    BEND_CLEAR_ID, BEND_CLEAR_LABEL, BEND_SET_ID, BEND_SET_LABEL, BEVEL_CLEAR_ID, BEVEL_CLEAR_LABEL, BEVEL_SET_ID,
    BEVEL_SET_LABEL, BUILD_SET_ID, BUILD_SET_LABEL, CONTOUR_CREATE_ID, CONTOUR_CREATE_LABEL, CREATE_ID, CREATE_LABEL,
    CREATE_STANDARD_ID, CREATE_STANDARD_LABEL, EDGE_PROFILE_CLEAR_ID, EDGE_PROFILE_CLEAR_LABEL, EDGE_PROFILE_SET_ID,
    EDGE_PROFILE_SET_LABEL, MATERIAL_SET_ID, MATERIAL_SET_LABEL, OUTLINE_CONTOUR_ID, OUTLINE_CONTOUR_LABEL,
    OUTLINE_SET_ID, OUTLINE_SET_LABEL, RENAME_ID, RENAME_LABEL, RESIZE_ID, RESIZE_LABEL, THICKNESS_SET_ID,
    THICKNESS_SET_LABEL, TRIM_SET_ID, TRIM_SET_LABEL, default_panel_board, default_panel_edge, default_panel_finish,
};
pub use panel::{
    PanelBendClear, PanelBendSet, PanelBevelClear, PanelBevelSet, PanelBuildSet, PanelContourCreate, PanelCreate,
    PanelCreateStandard, PanelEdgeProfileClear, PanelEdgeProfileSet, PanelMaterialSet, PanelOutlineSet,
    PanelOutlineToContour, PanelRename, PanelResize, PanelThicknessSet, PanelTrimSet,
};
